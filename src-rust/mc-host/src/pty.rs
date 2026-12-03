//! A program in its own pseudo-terminal: what an editor or a coding agent needs to draw full-screen
//! (pipes are not a terminal: vim, Helix or an agent's TUI refuse or print garbage over them).
//!
//! The child gets the PTY's slave side as its stdin, stdout and stderr, its own session (so it is
//! the PTY's controlling process and gets SIGWINCH on resize) and its own process group (so closing
//! the pane ends everything it started). The parent keeps the master side: a reader thread turns
//! the child's output into chunks on a channel, writes go straight to the master.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{bail, Context};

/// The most a single read hands over; the parser takes it in one go.
const READ_CHUNK: usize = 16 * 1024;

pub struct Pty {
    master: File,
    child: Child,
    output: Receiver<Vec<u8>>,
    /// Keys and pastes go to a writer thread: a program that stops reading (busy, or a huge paste)
    /// fills the PTY and blocks that thread, never the IDE drawing every other pane.
    input: Sender<Vec<u8>>,
    write_error: Arc<Mutex<Option<String>>>,
    exit: Option<i32>,
}

fn winsize(rows: u16, cols: u16) -> libc::winsize {
    libc::winsize { ws_row: rows.max(1), ws_col: cols.max(1), ws_xpixel: 0, ws_ypixel: 0 }
}

fn set_cloexec(fd: i32) {
    // SAFETY: fcntl on a descriptor this process owns; a failure only leaves it inheritable.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }
}

impl Pty {
    /// Start ``program`` with ``args`` in a new PTY of ``rows`` x ``cols``. ``env`` is added to (and
    /// overrides) the inherited environment: the hosted program is the user's own tool, run as if
    /// they had started it in their terminal.
    pub fn spawn(
        program: &Path,
        args: &[String],
        cwd: Option<&Path>,
        env: &[(String, String)],
        rows: u16,
        cols: u16,
    ) -> anyhow::Result<Pty> {
        let mut master_fd: libc::c_int = -1;
        let mut slave_fd: libc::c_int = -1;
        let size = winsize(rows, cols);
        // SAFETY: openpty fills two descriptors we then own; the name and termios pointers may be null.
        let rc = unsafe {
            libc::openpty(&mut master_fd, &mut slave_fd, std::ptr::null_mut(), std::ptr::null(), &size)
        };
        if rc != 0 {
            bail!("openpty failed: {}", std::io::Error::last_os_error());
        }
        // SAFETY: both descriptors were just returned by openpty and nothing else owns them.
        let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master_fd), OwnedFd::from_raw_fd(slave_fd)) };
        set_cloexec(master.as_raw_fd());
        set_cloexec(slave.as_raw_fd());

        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave.try_clone()?))
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env_remove("NO_COLOR");
        for (key, value) in env {
            command.env(key, value);
        }
        if let Some(dir) = cwd {
            command.current_dir(dir);
        }
        // SAFETY: only async-signal-safe calls between fork and exec: a new session, then the PTY
        // (already on fd 0) becomes its controlling terminal.
        unsafe {
            use std::os::unix::process::CommandExt;
            command.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn().with_context(|| format!("starting {}", program.display()))?;
        drop(slave); // the child holds its copies; ours would keep the PTY open after it exits

        let master = File::from(master);
        let mut reader = master.try_clone().context("cloning the PTY for reading")?;
        let mut writer = master.try_clone().context("cloning the PTY for writing")?;
        let (input, keys) = mpsc::channel::<Vec<u8>>();
        let write_error = Arc::new(Mutex::new(None));
        let failed = Arc::clone(&write_error);
        std::thread::Builder::new()
            .name(format!("mc-host-write-{}", child.id()))
            .spawn(move || {
                for bytes in keys {
                    if let Err(err) = writer.write_all(&bytes).and_then(|()| writer.flush()) {
                        if let Ok(mut slot) = failed.lock() {
                            *slot = Some(err.to_string());
                        }
                        break;
                    }
                }
            })
            .context("starting the PTY writer")?;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name(format!("mc-host-read-{}", child.id()))
            .spawn(move || {
                let mut buf = vec![0u8; READ_CHUNK];
                loop {
                    match reader.read(&mut buf) {
                        // EIO once the child side closes: the program exited.
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if tx.send(buf[..n].to_vec()).is_err() {
                                break; // the pane is gone
                            }
                        }
                    }
                }
            })
            .context("starting the PTY reader")?;
        Ok(Pty { master, child, output: rx, input, write_error, exit: None })
    }

    /// Everything the program printed since the last call (never blocks).
    pub fn drain(&self) -> Vec<u8> {
        let mut out = Vec::new();
        while let Ok(chunk) = self.output.try_recv() {
            out.extend_from_slice(&chunk);
        }
        out
    }

    /// Wait up to ``timeout`` for the next output (tests and scripted drivers).
    pub fn wait_output(&self, timeout: Duration) -> Vec<u8> {
        let mut out = match self.output.recv_timeout(timeout) {
            Ok(chunk) => chunk,
            Err(_) => return Vec::new(),
        };
        out.extend(self.drain());
        out
    }

    /// Queue bytes for the program (never blocks). An earlier write that failed is reported here.
    pub fn write(&mut self, bytes: &[u8]) -> anyhow::Result<()> {
        if let Some(err) = self.write_error.lock().ok().and_then(|slot| slot.clone()) {
            bail!("the program's terminal stopped taking input: {err}");
        }
        self.input
            .send(bytes.to_vec())
            .map_err(|_| anyhow::anyhow!("the program's terminal is closed"))
    }

    /// Tell the PTY (and so the program, by SIGWINCH) its new size.
    pub fn resize(&self, rows: u16, cols: u16) -> anyhow::Result<()> {
        let size = winsize(rows, cols);
        // SAFETY: TIOCSWINSZ on our own master descriptor with a valid winsize.
        let rc = unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ as _, &size) };
        if rc != 0 {
            bail!("resizing the PTY failed: {}", std::io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The exit code once the program has ended (signals count as 128 + signal), else None.
    pub fn exit_code(&mut self) -> Option<i32> {
        if self.exit.is_none() {
            if let Ok(Some(status)) = self.child.try_wait() {
                use std::os::unix::process::ExitStatusExt;
                self.exit = Some(status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)));
            }
        }
        self.exit
    }

    /// Every process in this PTY's session: the program and all it started, in any process group
    /// (an interactive shell gives each background job a group of its own).
    fn session_members(&self) -> Vec<libc::pid_t> {
        let session = self.child.id() as libc::pid_t;
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return vec![session];
        };
        let mut members = Vec::new();
        for entry in entries.flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<libc::pid_t>().ok()) else {
                continue;
            };
            // /proc/PID/stat: "pid (comm) state ppid pgrp session …"; comm may hold spaces and ')'.
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
            let Some(after) = stat.rfind(')').map(|i| &stat[i + 1..]) else { continue };
            if after.split_whitespace().nth(3).and_then(|s| s.parse::<libc::pid_t>().ok()) == Some(session) {
                members.push(pid);
            }
        }
        if members.is_empty() {
            members.push(session);
        }
        members
    }

    fn signal_session(&self, signal: libc::c_int) -> usize {
        let members = self.session_members();
        for pid in &members {
            // SAFETY: signalling processes of the session this PTY's child leads (setsid: sid == pid).
            unsafe {
                libc::kill(*pid, signal);
            }
        }
        members.len()
    }

    /// End the program and everything it started: SIGHUP to every process of its session (what a
    /// terminal closing does), SIGKILL to whatever is still there after ``grace``.
    pub fn close(&mut self, grace: Duration) {
        if self.exit_code().is_some() && self.session_members() == [self.child.id() as libc::pid_t] {
            return;
        }
        self.signal_session(libc::SIGHUP);
        let deadline = Instant::now() + grace;
        while Instant::now() < deadline {
            // The program may be gone while a job it started lingers: wait for the whole session.
            let program_done = self.exit_code().is_some();
            if program_done && self.session_members() == [self.child.id() as libc::pid_t] {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.signal_session(libc::SIGKILL);
        if self.exit.is_none() {
            if let Ok(status) = self.child.wait() {
                use std::os::unix::process::ExitStatusExt;
                self.exit = Some(status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)));
            }
        }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.close(Duration::from_millis(300));
    }
}
