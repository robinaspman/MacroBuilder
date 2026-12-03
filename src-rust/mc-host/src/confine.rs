//! Confinement for the vim that runs an AI's steps: it may write only inside its private work folder.
//!
//! An AI can send any Ex command, and vim can write any file (`:w! ~/.bashrc`, `writefile()`,
//! `:redir`, `:saveas`). Vim's own `:sandbox` would stop that but also stops text changes, and its
//! options can be switched back by the steps themselves. So the kernel enforces it: Linux Landlock
//! (5.13+, unprivileged) is applied to the vim process before it starts, allowing every kind of write
//! only beneath the work folder; reading stays allowed everywhere. Shell commands are refused by vim's
//! restricted mode (`-Z`) on top, so nothing the steps say can run a program either.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

// Landlock ABI v1 (Linux 5.13): the write-kind rights. Read and execute stay unhandled, so allowed.
const ACCESS_FS_WRITE_FILE: u64 = 1 << 1;
const ACCESS_FS_REMOVE_DIR: u64 = 1 << 4;
const ACCESS_FS_REMOVE_FILE: u64 = 1 << 5;
const ACCESS_FS_MAKE_CHAR: u64 = 1 << 6;
const ACCESS_FS_MAKE_DIR: u64 = 1 << 7;
const ACCESS_FS_MAKE_REG: u64 = 1 << 8;
const ACCESS_FS_MAKE_SOCK: u64 = 1 << 9;
const ACCESS_FS_MAKE_FIFO: u64 = 1 << 10;
const ACCESS_FS_MAKE_BLOCK: u64 = 1 << 11;
const ACCESS_FS_MAKE_SYM: u64 = 1 << 12;
const WRITES: u64 = ACCESS_FS_WRITE_FILE
    | ACCESS_FS_REMOVE_DIR
    | ACCESS_FS_REMOVE_FILE
    | ACCESS_FS_MAKE_CHAR
    | ACCESS_FS_MAKE_DIR
    | ACCESS_FS_MAKE_REG
    | ACCESS_FS_MAKE_SOCK
    | ACCESS_FS_MAKE_FIFO
    | ACCESS_FS_MAKE_BLOCK
    | ACCESS_FS_MAKE_SYM;
const RULE_PATH_BENEATH: libc::c_int = 1;
const CREATE_RULESET_VERSION: libc::c_uint = 1;

// The same numbers on x86_64 and aarch64 (the generic syscall table).
const SYS_CREATE_RULESET: libc::c_long = 444;
const SYS_ADD_RULE: libc::c_long = 445;
const SYS_RESTRICT_SELF: libc::c_long = 446;

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
}

#[repr(C, packed)]
struct PathBeneathAttr {
    allowed_access: u64,
    parent_fd: i32,
}

/// Does this kernel offer Landlock? (Asked once per edit; a cheap syscall.)
pub fn available() -> bool {
    // SAFETY: the version query takes no attributes (null, size 0) and returns the ABI version or -1.
    let abi = unsafe { libc::syscall(SYS_CREATE_RULESET, std::ptr::null::<RulesetAttr>(), 0usize, CREATE_RULESET_VERSION) };
    abi >= 1
}

/// What the child does between fork and exec: lock itself to writing beneath ``work`` only.
/// Returns a closure for `CommandExt::pre_exec` (only async-signal-safe calls inside).
pub fn writes_only_beneath(work: &Path) -> std::io::Result<impl FnMut() -> std::io::Result<()> + Send + Sync + 'static> {
    let path = CString::new(work.as_os_str().as_bytes()).map_err(|_| std::io::Error::other("a NUL in the work folder's path"))?;
    Ok(move || {
        // SAFETY: plain syscalls on memory owned by this closure; every descriptor opened is closed.
        unsafe {
            let attr = RulesetAttr { handled_access_fs: WRITES };
            let ruleset = libc::syscall(SYS_CREATE_RULESET, &attr as *const RulesetAttr, std::mem::size_of::<RulesetAttr>(), 0) as libc::c_int;
            if ruleset < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let dir = libc::open(path.as_ptr(), libc::O_PATH | libc::O_CLOEXEC);
            if dir < 0 {
                let err = std::io::Error::last_os_error();
                libc::close(ruleset);
                return Err(err);
            }
            let rule = PathBeneathAttr { allowed_access: WRITES, parent_fd: dir };
            let added = libc::syscall(SYS_ADD_RULE, ruleset, RULE_PATH_BENEATH, &rule as *const PathBeneathAttr, 0);
            libc::close(dir);
            if added < 0 {
                let err = std::io::Error::last_os_error();
                libc::close(ruleset);
                return Err(err);
            }
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) < 0 {
                let err = std::io::Error::last_os_error();
                libc::close(ruleset);
                return Err(err);
            }
            let restricted = libc::syscall(SYS_RESTRICT_SELF, ruleset, 0);
            libc::close(ruleset);
            if restricted < 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(())
    })
}
