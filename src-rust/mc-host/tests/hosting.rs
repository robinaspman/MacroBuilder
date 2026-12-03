//! Real programs in real PTYs: what MacroBuilder does when it hosts another IDE.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use mc_host::{render, HostLayout, HostManager, HostedSession};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

/// Pump until the screen satisfies ``done`` (or fail after a while, with the screen in the message).
fn until(session: &mut HostedSession, what: &str, done: impl Fn(&str) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        session.pump_wait(Duration::from_millis(100));
        if done(&session.text()) {
            return;
        }
    }
    panic!("waited for {what}; the screen shows:\n{}", session.text());
}

fn wait_exit(session: &mut HostedSession) -> i32 {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        session.pump();
        if let Some(code) = session.exit_code() {
            return code;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the program didn't exit; screen:\n{}", session.text());
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mc-host-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn installed(id: &str) -> bool {
    let found = mc_host::find(id).and_then(|p| p.resolve()).is_some();
    if !found {
        eprintln!("skipped: {id} isn't installed here");
    }
    found
}

fn type_text(session: &mut HostedSession, text: &str) {
    session.write(text.as_bytes()).unwrap();
}

#[test]
fn a_hosted_shell_runs_commands_and_knows_its_size() {
    let mut hosts = HostManager::new();
    let dir = scratch("shell");
    hosts.open("shell", None, None, Some(&dir), 10, 40).unwrap();
    let shell = hosts.active_mut().unwrap();
    type_text(shell, "printf 'mc-%s\\n' hosted; stty size\r");
    until(shell, "the command's output", |t| t.contains("mc-hosted") && t.contains("10 40"));

    // A resize reaches the program (SIGWINCH, and stty sees the new size).
    shell.resize(7, 33);
    type_text(shell, "clear; stty size\r");
    until(shell, "the new size", |t| t.contains("7 33"));
    assert!(shell.text().contains("7 33"));

    type_text(shell, "exit 3\r");
    assert_eq!(wait_exit(shell), 3);
}

#[test]
fn closing_a_pane_ends_everything_the_program_started() {
    let mut hosts = HostManager::new();
    hosts.open("shell", None, None, None, 10, 60).unwrap();
    let shell = hosts.active_mut().unwrap();
    type_text(shell, "sleep 300 & echo bg=$!\r");
    // The echoed command line says `bg=$!` too: the pid is the `bg=` followed by digits.
    let pid_of = |t: &str| {
        t.split("bg=").skip(1).find_map(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<i32>().ok()
        })
    };
    until(shell, "the background job's pid", |t| pid_of(t).is_some());
    let pid = pid_of(&shell.text()).unwrap();
    let info = hosts.close_active().unwrap();
    assert_eq!(info.program, "shell");
    assert!(hosts.is_empty());
    // SIGHUP to the process group took the background job too (a shell's `&` stays in its group).
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut gone = false;
    while Instant::now() < deadline && !gone {
        gone = unsafe { libc::kill(pid, 0) } != 0;
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(gone, "background job {pid} survived the closed pane");
}

#[test]
fn keys_reach_the_program_as_a_terminal_sends_them() {
    let mut hosts = HostManager::new();
    hosts.open("shell", None, None, None, 8, 60).unwrap();
    let shell = hosts.active_mut().unwrap();
    // `cat -v` shows control bytes: Up arrow (cursor mode), Ctrl-A, Alt-x.
    type_text(shell, "stty -echo; cat -v\r");
    std::thread::sleep(Duration::from_millis(200));
    shell.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)).unwrap();
    shell.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)).unwrap();
    shell.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT)).unwrap();
    shell.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    until(shell, "cat -v echoing the keys", |t| t.contains("^[[A^A^[x"));
    shell.key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)).unwrap();
}

#[test]
fn vim_hosted_inside_edits_the_file_at_the_line_and_hands_it_back() {
    if !installed("vim") {
        return;
    }
    let dir = scratch("vim");
    let file = dir.join("notes.txt");
    std::fs::write(&file, "line one\nline two\nline three\n").unwrap();
    let mut hosts = HostManager::new();
    hosts.open("vim", Some(&file), Some(2), Some(&dir), 12, 60).unwrap();
    let vim = hosts.active_mut().unwrap();
    until(vim, "vim showing the file", |t| t.contains("line two"));
    // Opened at line 2: `I` inserts at its start; then save and quit, as a person would.
    type_text(vim, "Ihosted \x1b:wq\r");
    assert_eq!(wait_exit(vim), 0);
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text, "line one\nhosted line two\nline three\n");
    // MacroBuilder learns which file to reload.
    assert_eq!(hosts.take_finished_files(), vec![file.clone()]);
}

#[test]
fn helix_starts_inside_and_shows_its_editor() {
    if !installed("helix") {
        return;
    }
    let dir = scratch("helix");
    let file = dir.join("main.rs");
    std::fs::write(&file, "fn main() {\n    println!(\"hi\");\n}\n").unwrap();
    let mut hosts = HostManager::new();
    hosts.open("hx", Some(&file), Some(2), Some(&dir), 14, 70).unwrap();
    let helix = hosts.active_mut().unwrap();
    until(helix, "Helix drawing the file and its mode line", |t| t.contains("println") && t.contains("NOR"));
    // Helix 25.07 drops the first key it reads after starting, in any terminal (tmux too): a
    // harmless Esc goes first, as a person's first key would be lost the same way.
    // How long Helix keeps dropping keys depends on how fast it starts: retry as a person would.
    for _ in 0..5 {
        type_text(helix, "\x1b");
        std::thread::sleep(Duration::from_millis(300));
        type_text(helix, ":q!\r");
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && helix.exit_code().is_none() {
            helix.pump_wait(Duration::from_millis(50));
        }
        if helix.exit_code().is_some() {
            break;
        }
    }
    assert_eq!(wait_exit(helix), 0);
}

#[test]
fn several_programs_tile_side_by_side_and_each_gets_its_pane_size() {
    let mut hosts = HostManager::new();
    for _ in 0..3 {
        hosts.open("shell", None, None, None, 10, 40).unwrap();
    }
    assert_eq!(hosts.len(), 3);
    hosts.prev();
    assert_eq!(hosts.active_index(), 1);
    assert_eq!(hosts.toggle_layout(), HostLayout::Tiled);
    let area = Rect::new(0, 0, 120, 30);
    let mut buf = Buffer::empty(area);
    let cursor = render::draw_hosts(&mut hosts, area, &mut buf, true);
    // Three columns of 40, each with a 1-cell frame: the programs were told 28x38.
    for session in hosts.sessions() {
        assert_eq!(session.size(), (28, 38));
    }
    let top: String = (0..120).map(|x| buf[(x, 0)].symbol().to_string()).collect();
    assert_eq!(top.matches("Shell").count(), 3, "three framed panes: {top}");
    assert!(top.contains('▶'), "the focused pane is marked");
    let cursor = cursor.expect("the focused pane shows its cursor");
    assert!((40..80).contains(&cursor.x), "the cursor is in the middle pane: {cursor:?}");

    hosts.toggle_layout();
    let mut buf = Buffer::empty(area);
    render::draw_hosts(&mut hosts, area, &mut buf, false);
    let tabs: String = (0..120).map(|x| buf[(x, 0)].symbol().to_string()).collect();
    assert!(tabs.contains(" 1 Shell") && tabs.contains(" 3 Shell"), "{tabs}");
    assert_eq!(hosts.active().unwrap().size(), (27, 118));
}

#[test]
fn graphical_ides_are_driven_not_hosted() {
    let mut hosts = HostManager::new();
    let err = hosts.open("vscode", Some(Path::new("/tmp/x.rs")), Some(3), None, 10, 40).unwrap_err();
    assert!(err.to_string().contains("graphical IDE"), "{err}");
    let err = hosts.open("no-such-ide", None, None, None, 10, 40).unwrap_err();
    assert!(err.to_string().contains("known: shell, nvim, vim"), "{err}");
}
