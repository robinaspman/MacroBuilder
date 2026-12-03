// macrobuilder (MacroBuilder, the IDE built for Claude; formerly macrocoder-ide) — Main entry point
//
// VS Code workbench + Helix editing engine, fully wired.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};
use std::{collections::{HashMap, HashSet}, hash::{Hash, Hasher}};

use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyModifiers,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::prelude::*;
use serde::Deserialize;

use mc_ai::{AiConfig, AiVimOptimizer, OllamaProvider};
use mc_commands::{register_editor_commands, CommandRegistry};
use mc_editor::{
    ai_completion::AiCompletion,
    AgentEditCommand, KeymapMode, Selection, SessionRecorder,
};
use mc_rpc::{BusEvent, BusFrame, PersonaEnvelope};
use mc_proxy::{ProxyDispatcher, ProxyRequest, ProxyResponse};
use mc_lsp::{DiagnosticSeverity, LspClient, LspManager, Position};
use crate::layout::{FocusedPart, WorkbenchLayout};
use crate::safe_io::{
    read_text_bounded, validate_child_program, validate_child_program_path, write_text_atomic_bounded, MAX_SESSION_BYTES,
    MAX_SMALL_STATE_BYTES, MAX_TEXT_PREVIEW_BYTES,
};
use crate::parts::editor_area::{DiagnosticOverlay, DiagnosticSeverityTone};
use crate::parts::panel::PanelTab;
use crate::parts::sidebar::SidebarView;

static IDE_PLUGIN_COMMANDS: OnceLock<std::collections::HashMap<String, IdePluginCommand>> =
    OnceLock::new();

#[derive(Debug, Clone, Deserialize)]
struct IdePluginCommand {
    id: String,
    description: String,
    action: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(skip)]
    source_dir: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct IdePluginManifest {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    commands: Vec<IdePluginCommand>,
}

struct LspRuntime {
    manager: LspManager,
    opened_docs: HashSet<PathBuf>,
    last_hashes: HashMap<PathBuf, u64>,
    last_pull: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StandaloneArrowTap { Left, Right }

struct SessionRuntime {
    recorder: SessionRecorder,
    per_buffer_last_revision: HashMap<String, usize>,
    lane_edits: HashMap<u64, u64>,
    bus_frames: Vec<BusFrame>,
    bus_lamport: u64,
    ai_requests: u64,
    ai_ready: u64,
    diagnostics_events: u64,
    bus_channel_counts: HashMap<String, u64>,
    bus_persona_counts: HashMap<String, u64>,
    max_bus_lamport_gap: u64,
    session_path: PathBuf,
    started_at: Instant,
    edit_count: u64,
    last_flush: Instant,
    replay_cursor: usize,
    replay_playing: bool,
    replay_direction: isize,
    replay_last_tick: Instant,
    last_arrow_tap: Option<(StandaloneArrowTap, Instant)>,
}

struct InlineAiRequest {
    prefix: String,
    context: mc_editor::ai_actions::AiContext,
    replace_range: (usize, usize),
}

struct InlineAiResponse {
    suggestions: Vec<AiCompletion>,
    replace_range: (usize, usize),
}

struct AsyncInlineAiRuntime {
    req_tx: Sender<InlineAiRequest>,
    resp_rx: Receiver<InlineAiResponse>,
}

impl AsyncInlineAiRuntime {
    fn new(config: AiConfig) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<InlineAiRequest>();
        let (resp_tx, resp_rx) = mpsc::channel::<InlineAiResponse>();
        thread::spawn(move || {
            let provider = OllamaProvider::new(config);
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok();
            while let Ok(req) = req_rx.recv() {
                let suggestions = if let Some(rt) = &runtime {
                    rt.block_on(mc_ai::AsyncAiProvider::complete_async(
                        &provider,
                        &req.prefix,
                        &req.context,
                    ))
                } else {
                    mc_ai::complete_async_blocking(&provider, &req.prefix, &req.context)
                };
                if resp_tx
                    .send(InlineAiResponse {
                        suggestions,
                        replace_range: req.replace_range,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self { req_tx, resp_rx }
    }

    fn request(&self, req: InlineAiRequest) -> anyhow::Result<()> {
        self.req_tx
            .send(req)
            .map_err(|e| anyhow::anyhow!("async inline request failed: {}", e))
    }

    fn poll(&self) -> Option<InlineAiResponse> {
        match self.resp_rx.try_recv() {
            Ok(v) => Some(v),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => None,
        }
    }
}

impl SessionRuntime {
    fn new() -> Self {
        let mut dir = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(".legacy_external_agent_workflow")
            .join("ide")
            .join("sessions");
        if std::fs::create_dir_all(&dir).is_err() {
            dir = std::env::temp_dir().join("macrocoder-ide-sessions");
            if std::fs::create_dir_all(&dir).is_err() {
                dir = std::env::temp_dir();
            }
        }
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let session_path = dir.join(format!("live-{}.json", ts));
        Self {
            recorder: SessionRecorder::new(),
            per_buffer_last_revision: HashMap::new(),
            lane_edits: HashMap::new(),
            bus_frames: Vec::new(),
            bus_lamport: 1,
            ai_requests: 0,
            ai_ready: 0,
            diagnostics_events: 0,
            bus_channel_counts: HashMap::new(),
            bus_persona_counts: HashMap::new(),
            max_bus_lamport_gap: 0,
            session_path,
            started_at: Instant::now(),
            edit_count: 0,
            last_flush: Instant::now(),
            replay_cursor: 0,
            replay_playing: false,
            replay_direction: 1,
            replay_last_tick: Instant::now(),
            last_arrow_tap: None,
        }
    }

    fn capture_active_edit(&mut self, wb: &WorkbenchLayout, label: &str) {
        let Some(tab) = wb.editor_area.tabs.get(wb.editor_area.active_tab) else {
            return;
        };
        let key = tab
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| format!("untitled:{}", tab.title));
        let rev = tab.buffer.history.current_revision();
        let last = self.per_buffer_last_revision.get(&key).copied().unwrap_or(0);
        if rev == 0 || rev <= last {
            return;
        }
        let Some(txn) = tab.buffer.history.current_transaction().cloned() else {
            return;
        };
        self.recorder
            .append(label, txn, Some(tab.buffer.selection.clone()));
        self.per_buffer_last_revision.insert(key, rev);
        self.edit_count = self.edit_count.saturating_add(1);
        let len = self.recorder.records().len();
        self.replay_cursor = len.saturating_sub(1);
        self.flush_if_due(true);
    }

    fn flush_if_due(&mut self, force: bool) {
        if !force && self.last_flush.elapsed() < Duration::from_millis(750) {
            return;
        }
        let json = match self.recorder.to_json() {
            Ok(value) => value,
            Err(_) => return,
        };
        if write_text_atomic_bounded(&self.session_path, &json, MAX_SESSION_BYTES).is_ok() {
            self.last_flush = Instant::now();
        }
    }

    fn session_seconds(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    fn replay_step(&mut self, delta: isize) {
        let len = self.recorder.records().len();
        if len == 0 {
            self.replay_cursor = 0;
            return;
        }
        let current = self.replay_cursor as isize;
        let max = (len - 1) as isize;
        self.replay_cursor = (current + delta).clamp(0, max) as usize;
    }

    fn toggle_replay_playback(&mut self) {
        self.replay_playing = !self.replay_playing;
        self.replay_last_tick = Instant::now();
    }

    fn set_replay_direction(&mut self, dir: isize) {
        self.replay_direction = if dir >= 0 { 1 } else { -1 };
    }

    fn replay_tick(&mut self) {
        if !self.replay_playing {
            return;
        }
        if self.replay_last_tick.elapsed() < Duration::from_millis(120) {
            return;
        }
        let before = self.replay_cursor;
        self.replay_step(self.replay_direction);
        self.replay_last_tick = Instant::now();
        if self.replay_cursor == before {
            self.replay_playing = false;
        }
    }

    fn replay_jump_start(&mut self) {
        self.replay_cursor = 0;
    }

    fn replay_jump_end(&mut self) {
        let len = self.recorder.records().len();
        self.replay_cursor = len.saturating_sub(1);
    }

    fn replay_page(&mut self, forward: bool) {
        let step = 10isize;
        self.replay_step(if forward { step } else { -step });
    }

    fn replay_percent(&self) -> usize {
        self.recorder.timeline_percent(self.replay_cursor)
    }

    fn record_lane_edit(&mut self, agent_id: u64) {
        *self.lane_edits.entry(agent_id).or_insert(0) += 1;
    }

    fn lane_edit_count(&self, agent_id: u64) -> u64 {
        self.lane_edits.get(&agent_id).copied().unwrap_or(0)
    }

    fn push_bus_event(&mut self, source: impl Into<String>, event: BusEvent) {
        let channel = event.channel_name().to_string();
        let persona_id = event.persona().agent_id.clone();
        let frame = BusFrame {
            lamport: self.bus_lamport,
            source: source.into(),
            event,
        };
        let next = self.bus_lamport.saturating_add(1);
        let gap = next.saturating_sub(frame.lamport);
        self.max_bus_lamport_gap = self.max_bus_lamport_gap.max(gap);
        self.bus_lamport = next;
        *self.bus_channel_counts.entry(channel).or_insert(0) += 1;
        *self.bus_persona_counts.entry(persona_id).or_insert(0) += 1;
        self.bus_frames.push(frame);
        if self.bus_frames.len() > 256 {
            let drain = self.bus_frames.len() - 256;
            self.bus_frames.drain(0..drain);
        }
    }

    fn bus_frame_count(&self) -> usize {
        self.bus_frames.len()
    }

    fn bus_channels_sorted(&self) -> Vec<(String, u64)> {
        let mut counts = self
            .bus_channel_counts
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect::<Vec<_>>();
        counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        counts
    }

    fn bus_personas_sorted(&self) -> Vec<(String, u64)> {
        let mut counts = self
            .bus_persona_counts
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect::<Vec<_>>();
        counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        counts
    }

    fn mark_ai_request(&mut self) {
        self.ai_requests = self.ai_requests.saturating_add(1);
    }

    fn mark_ai_ready(&mut self) {
        self.ai_ready = self.ai_ready.saturating_add(1);
    }

    fn mark_diagnostics_event(&mut self) {
        self.diagnostics_events = self.diagnostics_events.saturating_add(1);
    }
}

impl LspRuntime {
    fn new() -> Self {
        let mut manager = LspManager::new();
        manager.register("rust", LspClient::new("rust-analyzer", "rust-analyzer"));
        manager.register("python", LspClient::new("pyright", "pyright"));
        Self {
            manager,
            opened_docs: HashSet::new(),
            last_hashes: HashMap::new(),
            last_pull: Instant::now(),
        }
    }
}

pub fn run_ide_from_env() -> anyhow::Result<()> {
    run_ide_with_args(std::env::args().skip(1))
}

pub fn run_ide_with_args<I, S>(args: I) -> anyhow::Result<()>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut cli_args: Vec<String> = args.into_iter().map(Into::into).collect();
    // Non-interactive subcommands: what APIPlanner and the AIs call (no screen taken over).
    match cli_args.first().map(String::as_str) {
        Some("--version" | "version") => {
            println!("macrobuilder {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        // Help without a terminal: it used to open the IDE screen and fail off a tty ("No such device or address").
        Some("--help" | "-h" | "help") => {
            println!(
                "macrobuilder {}: the IDE built for Claude\n\n  macrobuilder [--host PROGRAM] [DIR]   the IDE\n  \
                 macrobuilder vim FILE --steps -|JSON [--expect H] [--check CMD] [--dry-run] · vim --batch -\n  \
                 macrobuilder view FILE [--line N|--find T] · outline FILE · history [--file F] · undo ID\n  \
                 macrobuilder git status|diff|stage [--untracked]|commit [--amend] [--signoff]|abort|log|blame|branch|switch|stash [staged]|conflicts|resolve\n  \
                 macrobuilder find TEXT [--in GLOB] · replace FROM TO [--in GLOB] [--dry-run]\n  \
                 macrobuilder refs|def FILE LINE COL · calls FILE LINE COL [--in|--out] · rename FILE LINE COL NEW\n  \
                 macrobuilder format FILE · actions FILE LINE [COL] · action FILE LINE COL N\n  \
                 macrobuilder hosts · selftest · ai-guide · version\n\nWithout a build: api-p ide bundle vim|run, \
                 api-p ide claude history|undo (same journal and undo records).",
                env!("CARGO_PKG_VERSION")
            );
            return Ok(());
        }
        Some("hosts") => {
            let report = crate::hosting::hosts_report();
            if cli_args.iter().any(|a| a == "--json") {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                for p in mc_host::available() {
                    let how = if p.hosted { "inside" } else { "own window" };
                    println!("{:<12} {:<12} {:<7} {:<10} {}", p.program.id, p.program.name,
                        format!("{:?}", p.program.kind).to_lowercase(), how,
                        p.path.as_deref().unwrap_or("-"));
                }
            }
            return Ok(());
        }
        Some("vim") => std::process::exit(crate::hosting::vim_cli(&cli_args[1..])),
        Some("view") => std::process::exit(crate::hosting::view_cli(&cli_args[1..])),
        Some("undo") => std::process::exit(crate::hosting::undo_cli(&cli_args[1..])),
        Some("git") => std::process::exit(crate::hosting::git_cli(&cli_args[1..])),
        Some(verb @ ("find" | "replace")) => std::process::exit(crate::hosting::search_cli(verb, &cli_args[1..])),
        Some(verb @ ("refs" | "def" | "calls")) => std::process::exit(crate::hosting::nav_cli(verb, &cli_args[1..])),
        Some("lsp-keep") => std::process::exit(crate::hosting::lsp_keep_cli(&cli_args[1..])),
        Some(verb @ ("rename" | "format" | "actions" | "action")) => {
            std::process::exit(crate::hosting::server_edit_cli(verb, &cli_args[1..]))
        }
        Some("outline") => std::process::exit(crate::hosting::outline_cli(&cli_args[1..])),
        Some("history") => std::process::exit(crate::hosting::history_cli(&cli_args[1..])),
        Some("ai-guide") => {
            print!("{}", crate::hosting::AI_GUIDE);
            return Ok(());
        }
        Some("selftest") => {
            let report = crate::hosting::selftest();
            println!("{}", serde_json::to_string_pretty(&report)?);
            if report["ok"] != true {
                std::process::exit(1);
            }
            return Ok(());
        }
        _ => {}
    }
    // `--host PROGRAM`: start with that program hosted and holding the keyboard.
    let mut host_at_start: Option<String> = None;
    if let Some(at) = cli_args.iter().position(|a| a == "--host") {
        cli_args.remove(at);
        if at < cli_args.len() {
            host_at_start = Some(cli_args.remove(at));
        } else {
            anyhow::bail!("--host needs a program (macrobuilder hosts lists them)");
        }
    }
    if cli_args.first().map(|a| a.as_str()) == Some("serve")
        || cli_args.first().map(|a| a.as_str()) == Some("--serve")
    {
        let addr = cli_args
            .get(1)
            .cloned()
            .unwrap_or_else(|| "127.0.0.1:7878".to_string());
        return run_ide_daemon(&addr);
    }

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    // Build registries
    let mut command_registry = CommandRegistry::new();
    register_editor_commands(&mut command_registry);
    register_workbench_commands(&mut command_registry);
    crate::hosting::register_host_commands(&mut command_registry);
    let plugin_commands = load_plugin_commands();
    register_plugin_commands(&mut command_registry, &plugin_commands);
    let plugin_registry_ready = IDE_PLUGIN_COMMANDS.set(plugin_commands).is_ok();

    let mut wb = WorkbenchLayout::new(command_registry);
    if !plugin_registry_ready {
        push_output(&mut wb, "[Plugin] registry already initialized; preserving existing command set".to_string());
    }
    let mut lsp = LspRuntime::new();
    let mut session = SessionRuntime::new();
    let inline_ai = AsyncInlineAiRuntime::new(AiConfig::default());
    match lsp.manager.start_all() {
        Ok(_) => wb
            .panel
            .output_lines
            .push("[LSP] language servers started".to_string()),
        Err(err) => wb
            .panel
            .output_lines
            .push(format!("[LSP] startup warning: {}", err)),
    }
    if let Some(plugins) = IDE_PLUGIN_COMMANDS.get() {
        wb.panel.output_lines.push(format!(
            "[Info] Loaded {} IDE plugin commands",
            plugins.len()
        ));
    }

    // Load files from cwd
    if let Ok(cwd) = std::env::current_dir() {
        load_directory(&mut wb, &cwd);
    }
    for arg in cli_args {
        if arg == "serve" || arg == "--serve" {
            continue;
        }
        let path = std::path::PathBuf::from(&arg);
        if path.is_file() {
            if let Err(err) = wb.open_file(path.clone()) {
                push_output(&mut wb, format!("[workbench] failed to open {}: {}", path.display(), err));
            }
        }
    }

    if let Some(program) = host_at_start {
        // A first draw sizes the editor area, so the program starts at the size it will have.
        terminal.draw(|frame| wb.render(frame))?;
        match wb.open_host(&program) {
            Ok(line) => push_output(&mut wb, format!("[hosts] {line}")),
            Err(err) => push_output(&mut wb, format!("[hosts] {err}")),
        }
    }
    let result = run_event_loop(&mut terminal, &mut wb, &mut lsp, &mut session, &inline_ai);
    wb.hosts.close_all();
    session.flush_if_due(true);
    lsp.manager.stop_all();

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    result
}

fn run_ide_daemon(addr: &str) -> anyhow::Result<()> {
    let listener = TcpListener::bind(addr)?;
    let dispatcher = Arc::new(Mutex::new(ProxyDispatcher::new()));
    log::info!("macrobuilder daemon listening on {}", addr);

    for stream in listener.incoming() {
        let stream = stream?;
        let dispatcher = Arc::clone(&dispatcher);
        std::thread::spawn(move || {
            if let Err(err) = handle_daemon_client(stream, dispatcher) {
                log::error!("daemon client error: {}", err);
            }
        });
    }
    Ok(())
}

fn handle_daemon_client(
    mut stream: TcpStream,
    dispatcher: Arc<Mutex<ProxyDispatcher>>,
) -> anyhow::Result<()> {
    loop {
        let mut len_buf = [0u8; 4];
        if stream.read_exact(&mut len_buf).is_err() {
            return Ok(());
        }
        let len = u32::from_le_bytes(len_buf) as usize;
        if len == 0 {
            continue;
        }

        let mut payload = vec![0u8; len];
        if stream.read_exact(&mut payload).is_err() {
            return Ok(());
        }

        let request: ProxyRequest = match bincode::deserialize(&payload) {
            Ok(req) => req,
            Err(err) => {
                let response = ProxyResponse::Error(format!("invalid request: {}", err));
                write_daemon_response(&mut stream, &response)?;
                continue;
            }
        };

        let response = {
            let mut d = dispatcher
                .lock()
                .map_err(|e| anyhow::anyhow!("dispatcher lock poisoned: {}", e))?;
            d.handle_request(request)
        };
        write_daemon_response(&mut stream, &response)?;
    }
}

fn write_daemon_response(stream: &mut TcpStream, response: &ProxyResponse) -> anyhow::Result<()> {
    let data = bincode::serialize(response)?;
    let len = (data.len() as u32).to_le_bytes();
    stream.write_all(&len)?;
    stream.write_all(&data)?;
    stream.flush()?;
    Ok(())
}

fn run_event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    wb: &mut WorkbenchLayout,
    lsp: &mut LspRuntime,
    session: &mut SessionRuntime,
    inline_ai: &AsyncInlineAiRuntime,
) -> anyhow::Result<()> {
    let mut host_chord = false;
    loop {
        wb.hosts.pump_all();
        wb.settle_hosts();
        wb.follow_ai_edits();
        sync_active_buffer_lsp(wb, lsp, session);
        refresh_arena_panel(wb, session);
        refresh_agents_sidebar(wb, session);
        refresh_statusbar_hud(wb, session);
        poll_async_inline_ai(wb, inline_ai, session);
        session.replay_tick();
        refresh_replay_panel(wb, session);
        terminal.draw(|frame| wb.render(frame))?;
        // A hosted program is drawn as fast as it prints; the editor alone can idle longer.
        let tick = if wb.host_view { 15 } else { 50 };
        if !event::poll(Duration::from_millis(tick))? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };

        // QuickInput (command palette / search) gets all keys
        if wb.quickinput.visible {
            handle_quickinput_key(key, wb, session);
            if wb.should_quit {
                return Ok(());
            }
            continue;
        }

        // A hosted IDE has the keyboard: everything goes to it, except the Ctrl-\ chord.
        if wb.focused == FocusedPart::Host {
            if crate::hosting::handle_host_key(key, wb, &mut host_chord) == crate::hosting::HostKey::Quit {
                return Ok(());
            }
            continue;
        }

        // Sidebar gets directional/navigation keys while focused
        if wb.focused == FocusedPart::Sidebar && handle_sidebar_key(key, wb) {
            continue;
        }

        // v182 layout arrows: Left/Right focus panes, double Left hides the IDE,
        // double Right shows it. legacy H/L layout chords are intentionally removed
        // from the layout surface.
        if key.modifiers.is_empty() {
            match key.code {
                KeyCode::Left => {
                    if standalone_double_arrow(session, StandaloneArrowTap::Left) {
                        wb.collapse_ide_inward();
                        push_output(wb, "[layout] double Left Arrow hid MacroBuilder".to_string());
                    } else {
                        wb.focus_macrocoder_terminal();
                        push_output(wb, "[layout] Left Arrow focus -> MacroCoder Terminal".to_string());
                    }
                    continue;
                }
                KeyCode::Right => {
                    if standalone_double_arrow(session, StandaloneArrowTap::Right) {
                        wb.expand_ide_outward();
                        push_output(wb, "[layout] double Right Arrow showed MacroBuilder".to_string());
                    } else {
                        wb.focus_macrocoder_ide();
                        push_output(wb, "[layout] Right Arrow focus -> MacroBuilder".to_string());
                    }
                    continue;
                }
                _ => {}
            }
        }

        // Global Ctrl shortcuts (override keymap)
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('q') => {
                    wb.should_quit = true;
                }
                KeyCode::Char('\\') | KeyCode::Char('4') => {
                    wb.focus_hosts();
                    continue;
                }
                KeyCode::Char('p') => {
                    wb.toggle_command_palette();
                    continue;
                }
                KeyCode::Char('e') => {
                    wb.focused = FocusedPart::Sidebar;
                    continue;
                }
                KeyCode::Char('v') if key.modifiers.contains(KeyModifiers::ALT) => {
                    // Vim inside MacroBuilder, on this file at this line (Neovim when installed).
                    let program = if mc_host::find("nvim").and_then(|p| p.resolve()).is_some() { "nvim" } else { "vim" };
                    match wb.open_host(program) {
                        Ok(line) => push_output(wb, format!("[hosts] {line}")),
                        Err(err) => push_output(wb, format!("[hosts] {err}")),
                    }
                    continue;
                }
                KeyCode::Char('/') | KeyCode::Char('f') => {
                    wb.open_search();
                    continue;
                }
                KeyCode::Char('b') => {
                    wb.toggle_sidebar();
                    continue;
                }
                KeyCode::Char('j') => {
                    wb.toggle_panel();
                    continue;
                }
                KeyCode::Char('w') => {
                    wb.split_horizontal();
                    continue;
                }
                KeyCode::Char('s') => {
                    if let Err(e) = wb.save_active_buffer() {
                        wb.panel
                            .output_lines
                            .push(format!("[Error] Save failed: {}", e));
                    }
                    continue;
                }
                KeyCode::Tab => {
                    wb.next_sidebar_view();
                    continue;
                }
                KeyCode::Char('L') if key.modifiers.contains(KeyModifiers::SHIFT) => {
                    if let Err(err) = run_lsp_probe(wb, lsp, session) {
                        push_output(wb, format!("[LSP] probe failed: {}", err));
                    }
                    continue;
                }
                KeyCode::Char('m') => {
                    wb.panel_visible = true;
                    wb.panel.active_tab = PanelTab::Problems;
                    continue;
                }
                KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::SHIFT) => {
                    wb.enable_arena_mode(4);
                    continue;
                }
                KeyCode::Char('a') => {
                    wb.arena_mode = !wb.arena_mode;
                    continue;
                }
                KeyCode::Char('.') if wb.panel.active_tab == PanelTab::Replay => {
                    session.set_replay_direction(1);
                    session.toggle_replay_playback();
                    continue;
                }
                KeyCode::Char(',') if wb.panel.active_tab == PanelTab::Replay => {
                    session.set_replay_direction(-1);
                    session.toggle_replay_playback();
                    continue;
                }
                KeyCode::Char('r') => {
                    wb.panel_visible = true;
                    wb.panel.active_tab = PanelTab::Replay;
                    continue;
                }
                KeyCode::Char(']') if wb.arena_mode => {
                    wb.cycle_arena_lane(true);
                    continue;
                }
                KeyCode::Char('[') if wb.arena_mode => {
                    wb.cycle_arena_lane(false);
                    continue;
                }
                KeyCode::Left if wb.panel.active_tab == PanelTab::Replay => {
                    session.replay_step(-1);
                    continue;
                }
                KeyCode::Right if wb.panel.active_tab == PanelTab::Replay => {
                    session.replay_step(1);
                    continue;
                }
                KeyCode::Home if wb.panel.active_tab == PanelTab::Replay => {
                    session.replay_jump_start();
                    continue;
                }
                KeyCode::End if wb.panel.active_tab == PanelTab::Replay => {
                    session.replay_jump_end();
                    continue;
                }
                KeyCode::PageUp if wb.panel.active_tab == PanelTab::Replay => {
                    session.replay_page(false);
                    continue;
                }
                KeyCode::PageDown if wb.panel.active_tab == PanelTab::Replay => {
                    session.replay_page(true);
                    continue;
                }
                KeyCode::Char(' ') => {
                    if let Err(err) = request_async_inline_completion(wb, inline_ai, session) {
                        push_output(wb, format!("[AI] inline completion request skipped: {}", err));
                    }
                    continue;
                }
                _ => {}
            }
        }

        if wb.should_quit {
            return Ok(());
        }

        // Keymap lookup
        let command = wb.keymaps.get_mut(&wb.mode).and_then(|km| km.lookup(key));

        if let Some(cmd) = command {
            execute_keymap_command(wb, &cmd);
            session.capture_active_edit(wb, &format!("keymap:{}", cmd));
            tag_active_line_with_agent_lane(wb, session);
        } else if wb.is_inline_visible() {
            match key.code {
                KeyCode::Tab | KeyCode::Enter => {
                    if wb.accept_inline_completion() {
                        session.capture_active_edit(wb, "inline:accept");
                        tag_active_line_with_agent_lane(wb, session);
                    } else {
                        push_output(wb, "[AI] no inline completion to accept".to_string());
                    }
                }
                KeyCode::Down => {
                    wb.cycle_inline_completion(true);
                }
                KeyCode::Up => {
                    wb.cycle_inline_completion(false);
                }
                KeyCode::Esc => {
                    wb.inline.cancel();
                }
                _ => {}
            }
        } else if wb.mode == KeymapMode::Insert {
            // In insert mode, typed chars go to buffer
            if let KeyCode::Char(c) = key.code {
                if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT {
                    handle_insert_char(wb, c);
                    session.capture_active_edit(wb, &format!("insert:{}", c));
                    tag_active_line_with_agent_lane(wb, session);
                }
            }
        }
    }
}

fn refresh_statusbar_hud(wb: &mut WorkbenchLayout, session: &SessionRuntime) {
    wb.statusbar.arena_mode = wb.arena_mode;
    wb.statusbar.replay_cursor = session.replay_cursor;
    wb.statusbar.replay_total = session.recorder.records().len();
    wb.statusbar.bus_frames = session.bus_frame_count();
}

fn sync_active_buffer_lsp(wb: &mut WorkbenchLayout, lsp: &mut LspRuntime, session: &mut SessionRuntime) {
    let Some(active) = wb.editor_area.active_buffer() else {
        return;
    };
    let Some(path) = active.path.clone() else {
        return;
    };
    let language = language_to_lsp_id(
        wb.editor_area
            .tabs
            .get(wb.editor_area.active_tab)
            .map(|t| t.language)
            .unwrap_or(mc_editor::Language::Unknown),
    );
    let Some(language) = language else {
        return;
    };
    let text = active.text();
    let hash = stable_hash(&text);

    if !lsp.opened_docs.contains(&path) {
        if lsp.manager.open_document(language, &path, &text).is_ok() {
            lsp.opened_docs.insert(path.clone());
            lsp.last_hashes.insert(path.clone(), hash);
            refresh_diagnostics_ui(wb, lsp, language, &path, session);
        }
        return;
    }

    let last = lsp.last_hashes.get(&path).copied().unwrap_or(0);
    if last != hash {
        if lsp.manager.did_change_document(language, &path, &text).is_ok() {
            lsp.last_hashes.insert(path.clone(), hash);
            // Trigger a lightweight request so diagnostics notifications are consumed.
            if let Some(client) = lsp.manager.get_mut(language) {
                drop(client.completions(&path, Position { line: 0, character: 0 }));
            }
            lsp.last_pull = Instant::now();
            refresh_diagnostics_ui(wb, lsp, language, &path, session);
        }
    } else {
        if lsp.last_pull.elapsed() >= Duration::from_millis(1500) {
            if let Some(client) = lsp.manager.get_mut(language) {
                drop(client.completions(&path, Position { line: 0, character: 0 }));
            }
            lsp.last_pull = Instant::now();
        }
        refresh_diagnostics_ui(wb, lsp, language, &path, session);
    }
}

fn run_lsp_probe(
    wb: &mut WorkbenchLayout,
    lsp: &mut LspRuntime,
    session: &mut SessionRuntime,
) -> anyhow::Result<()> {
    let tab = wb
        .editor_area
        .tabs
        .get(wb.editor_area.active_tab)
        .ok_or_else(|| anyhow::anyhow!("no active tab"))?;
    let path = tab
        .path
        .clone()
        .ok_or_else(|| anyhow::anyhow!("active buffer has no file path"))?;
    let Some(language) = language_to_lsp_id(tab.language) else {
        anyhow::bail!("no LSP mapped for this language");
    };
    let sel = tab.buffer.selection.primary();
    let line = tab.buffer.doc.char_to_line(sel.cursor()) as u32;
    let col = (sel.cursor() - tab.buffer.doc.line_to_char(line as usize)) as u32;

    let (completions, hover, definition, diagnostics) = {
        let client = lsp
            .manager
            .get_mut(language)
            .ok_or_else(|| anyhow::anyhow!("missing LSP client {}", language))?;
        let completions = client.completions(&path, Position { line, character: col });
        let hover = client.hover(&path, Position { line, character: col });
        let definition = client.definition(&path, Position { line, character: col });
        let diagnostics = client.diagnostics(&path).len();
        (completions, hover, definition, diagnostics)
    };
    refresh_diagnostics_ui(wb, lsp, language, &path, session);

    push_output(
        wb,
        format!(
            "[LSP] {}:{}:{} comps={} hover={} def={} diags={}",
            path.display(),
            line + 1,
            col + 1,
            completions.len(),
            hover.as_ref().map(|s| !s.is_empty()).unwrap_or(false),
            definition.is_some(),
            diagnostics
        ),
    );
    Ok(())
}

fn language_to_lsp_id(language: mc_editor::Language) -> Option<&'static str> {
    match language {
        mc_editor::Language::Rust => Some("rust"),
        mc_editor::Language::Python => Some("python"),
        _ => None,
    }
}

fn stable_hash(text: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn refresh_diagnostics_ui(
    wb: &mut WorkbenchLayout,
    lsp: &mut LspRuntime,
    language: &str,
    path: &Path,
    session: &mut SessionRuntime,
) {
    let Some(client) = lsp.manager.get_mut(language) else {
        return;
    };
    let diagnostics = client.diagnostics(path);

    let mut by_line: HashMap<usize, (u8, u8)> = HashMap::new();
    let mut problems = Vec::new();
    let mut overlays = Vec::new();
    for d in diagnostics {
        let line = d.range.start.line as usize;
        let entry = by_line.entry(line).or_insert((0, 0));
        match d.severity {
            DiagnosticSeverity::Error => entry.0 = entry.0.saturating_add(1),
            DiagnosticSeverity::Warning => entry.1 = entry.1.saturating_add(1),
            _ => {}
        }

        let sev = match d.severity {
            DiagnosticSeverity::Error => "E",
            DiagnosticSeverity::Warning => "W",
            DiagnosticSeverity::Information => "I",
            DiagnosticSeverity::Hint => "H",
        };
        let source = d.source.clone().unwrap_or_else(|| "lsp".to_string());
        problems.push(format!(
            "{} {}:{}:{} [{}] {}",
            sev,
            path.display(),
            d.range.start.line + 1,
            d.range.start.character + 1,
            source,
            d.message
        ));
        overlays.push(DiagnosticOverlay {
            line,
            start_col: d.range.start.character as usize,
            end_col: d.range.end.character as usize,
            severity: match d.severity {
                DiagnosticSeverity::Error => DiagnosticSeverityTone::Error,
                DiagnosticSeverity::Warning => DiagnosticSeverityTone::Warning,
                DiagnosticSeverity::Information => DiagnosticSeverityTone::Info,
                DiagnosticSeverity::Hint => DiagnosticSeverityTone::Hint,
            },
            message: d.message.clone(),
        });
    }

    let mut diag_counts = by_line
        .into_iter()
        .map(|(line, (e, w))| (line, e, w))
        .collect::<Vec<_>>();
    diag_counts.sort_by_key(|(line, _, _)| *line);
    wb.gutter.update_diagnostics(diag_counts);

    if problems.is_empty() {
        wb.panel.problems_lines = vec!["No problems detected.".to_string()];
    } else {
        wb.panel.problems_lines = problems;
    }
    wb.editor_area.set_diagnostic_overlays(overlays);
    let persona = PersonaEnvelope::root("lsp", "diagnostics");
    session.mark_diagnostics_event();
    session.push_bus_event(
        "mc-workbench",
        BusEvent::McDiag {
            persona,
            severity: if diagnostics.is_empty() {
                "info".to_string()
            } else {
                "warning".to_string()
            },
            message: format!("{} diagnostics for {}", diagnostics.len(), path.display()),
            file: Some(path.display().to_string()),
            line: diagnostics.first().map(|d| d.range.start.line),
            character: diagnostics.first().map(|d| d.range.start.character),
        },
    );
}

fn refresh_arena_panel(wb: &mut WorkbenchLayout, session: &SessionRuntime) {
    if wb.panel.active_tab != PanelTab::Arena {
        return;
    }
    let lanes = wb.editor_area.agent_lanes();
    let mut lines = vec![
        format!("Session edits: {}", session.edit_count),
        format!("Session uptime: {}s", session.session_seconds()),
        format!("Recorder file: {}", session.session_path.display()),
        format!("Agent lanes: {}", lanes.len()),
        format!("Bus frames: {}", session.bus_frame_count()),
        format!("Bus lamport max-gap: {}", session.max_bus_lamport_gap),
        format!("AI requests/ready: {}/{}", session.ai_requests, session.ai_ready),
        format!("Diagnostic events: {}", session.diagnostics_events),
    ];
    let channels = session.bus_channels_sorted();
    if channels.is_empty() {
        lines.push("Bus channels: none".to_string());
    } else {
        lines.push("Bus channels:".to_string());
        for (name, count) in channels.into_iter().take(5) {
            lines.push(format!("  {}={}", name, count));
        }
    }
    if lanes.is_empty() {
        lines.push("No agent lanes registered yet.".to_string());
    } else {
        let max_edits = lanes
            .iter()
            .map(|(id, _)| session.lane_edit_count(*id))
            .max()
            .unwrap_or(1)
            .max(1);
        for (id, [r, g, b]) in lanes {
            let edits = session.lane_edit_count(id);
            let tint = format!(
                "#{:02X}{:02X}{:02X}",
                (r.clamp(0.0, 1.0) * 255.0) as u8,
                (g.clamp(0.0, 1.0) * 255.0) as u8,
                (b.clamp(0.0, 1.0) * 255.0) as u8
            );
            let width = ((edits * 18) / max_edits).max(1) as usize;
            let bar = "#".repeat(width.min(18));
            lines.push(format!("agent#{} lane {} edits={} [{}]", id, tint, edits, bar));
        }
    }
    let personas = session.bus_personas_sorted();
    if !personas.is_empty() {
        lines.push("Top personas:".to_string());
        for (persona, count) in personas.into_iter().take(4) {
            lines.push(format!("  {}={}", persona, count));
        }
    }
    wb.panel.arena_lines = lines;
}

fn refresh_agents_sidebar(wb: &mut WorkbenchLayout, session: &SessionRuntime) {
    let lanes = wb.editor_area.agent_lanes();
    let mut lines = vec![
        format!("Arena: {}", if wb.arena_mode { "on" } else { "off" }),
        format!("Session edits: {}", session.edit_count),
        format!("Replay: {}/{}", session.replay_cursor + 1, session.recorder.records().len().max(1)),
        format!("Bus frames: {}", session.bus_frame_count()),
        format!("Bus gap max: {}", session.max_bus_lamport_gap),
        format!("AI requests/ready: {}/{}", session.ai_requests, session.ai_ready),
        format!("Diagnostic events: {}", session.diagnostics_events),
    ];
    for (name, count) in session.bus_channels_sorted().into_iter().take(3) {
        lines.push(format!("bus:{}={}", name, count));
    }
    for (persona, count) in session.bus_personas_sorted().into_iter().take(2) {
        lines.push(format!("persona:{}={}", persona, count));
    }
    if lanes.is_empty() {
        lines.push("No active lanes".to_string());
    } else {
        for (id, [r, g, b]) in lanes {
            let edits = session.lane_edit_count(id);
            lines.push(format!(
                "lane#{id} edits={edits} tint=#{:02X}{:02X}{:02X}",
                (r.clamp(0.0, 1.0) * 255.0) as u8,
                (g.clamp(0.0, 1.0) * 255.0) as u8,
                (b.clamp(0.0, 1.0) * 255.0) as u8
            ));
        }
    }
    wb.sidebar.set_agent_status_lines(lines);
}

fn request_async_inline_completion(
    wb: &mut WorkbenchLayout,
    inline_ai: &AsyncInlineAiRuntime,
    session: &mut SessionRuntime,
) -> anyhow::Result<()> {
    let Some(buf) = wb.editor_area.active_buffer() else {
        anyhow::bail!("no active buffer");
    };
    let cursor = buf.selection.primary().cursor();
    let line_idx = buf.doc.char_to_line(cursor);
    let line_start = buf.doc.line_to_char(line_idx);
    let prefix = buf.doc.slice(line_start..cursor).to_string();
    if prefix.trim().len() < 2 {
        anyhow::bail!("prefix too short");
    }
    let filename = buf
        .path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "untitled".to_string());
    let context = mc_ai::build_editor_context(
        &filename,
        "rust",
        line_idx,
        cursor - line_start,
        None,
        vec![],
    );
    inline_ai.request(InlineAiRequest {
        prefix,
        context,
        replace_range: (line_start, cursor),
    })?;
    session.mark_ai_request();
    push_output(
        wb,
        "[AI] queued async inline completion request".to_string(),
    );
    Ok(())
}

fn poll_async_inline_ai(
    wb: &mut WorkbenchLayout,
    inline_ai: &AsyncInlineAiRuntime,
    session: &mut SessionRuntime,
) {
    while let Some(resp) = inline_ai.poll() {
        if resp.suggestions.is_empty() {
            continue;
        }
        let suggestions = resp
            .suggestions
            .into_iter()
            .map(|c| mc_editor::inline::InlineSuggestion {
                text: c.insert_text,
                label: c.label,
                detail: Some(c.detail),
                source: mc_editor::inline::InlineSource::AI,
                confidence: c.confidence,
                replace_range: Some(resp.replace_range),
            })
            .collect::<Vec<_>>();
        wb.inline.show(suggestions, resp.replace_range);
        session.mark_ai_ready();
        push_output(wb, "[AI] inline completion ready".to_string());
    }
}

fn refresh_replay_panel(wb: &mut WorkbenchLayout, session: &SessionRuntime) {
    if wb.panel.active_tab != PanelTab::Replay {
        return;
    }
    let records = session.recorder.records();
    if records.is_empty() {
        wb.panel.replay_lines = vec!["No replay timeline yet.".to_string()];
        return;
    }

    let cursor = session.replay_cursor.min(records.len().saturating_sub(1));
    let current = &records[cursor];
    let start = cursor.saturating_sub(6);
    let end = (cursor + 6).min(records.len().saturating_sub(1));
    let timeline_width = 32usize;
    let filled = (session.replay_percent() * timeline_width) / 100;
    let mut timeline = String::with_capacity(timeline_width + 16);
    timeline.push('[');
    for i in 0..timeline_width {
        timeline.push(if i < filled { '=' } else { '-' });
    }
    timeline.push(']');
    let cursor_pos = ((cursor * timeline_width) / records.len().max(1)).min(timeline_width.saturating_sub(1));
    let mut scrub = String::with_capacity(timeline_width + 2);
    scrub.push('[');
    for idx in 0..timeline_width {
        scrub.push(if idx == cursor_pos { '^' } else { ' ' });
    }
    scrub.push(']');

    let mut lines = vec![
        format!("Replay cursor: {}/{}", cursor + 1, records.len()),
        format!("Timeline {} {}%", timeline, session.replay_percent()),
        format!(
            "Playback: {} dir={}",
            if session.replay_playing { "running" } else { "paused" },
            if session.replay_direction > 0 { "forward" } else { "reverse" }
        ),
        format!("Scrubber {}", scrub),
        "Ctrl+Left/Right step, PgUp/PgDn jump, Home/End bounds; Ctrl+. play, Ctrl+, reverse-play.".to_string(),
        format!(
            "Current: {} (ops={})",
            current.label,
            current.transaction.changes().changes().len()
        ),
    ];
    if let Some(sel) = &current.selection_after {
        let p = sel.primary();
        lines.push(format!(
            "Selection: anchor={} head={} span={}..{}",
            p.anchor,
            p.head,
            p.from(),
            p.to()
        ));
    }
    for (idx, rec) in records.iter().enumerate().take(end + 1).skip(start) {
        let marker = if idx == cursor { ">" } else { " " };
        lines.push(format!("{} {:04} {} @{}", marker, idx + 1, rec.label, rec.ts_ms));
    }
    wb.panel.replay_lines = lines;
}

fn tag_active_line_with_agent_lane(wb: &mut WorkbenchLayout, session: &mut SessionRuntime) {
    let lane_ids = wb.editor_area.agent_lane_ids();
    if lane_ids.is_empty() {
        return;
    }
    let Some(buf) = wb.editor_area.active_buffer() else {
        return;
    };
    let cursor = buf.selection.primary().cursor();
    let line = buf.doc.char_to_line(cursor);
    let lane_idx = (session.edit_count as usize).saturating_sub(1) % lane_ids.len();
    let agent_id = lane_ids[lane_idx];
    wb.editor_area.mark_agent_edit(agent_id, line, line);
    session.record_lane_edit(agent_id);
    let file = wb
        .editor_area
        .tabs
        .get(wb.editor_area.active_tab)
        .and_then(|t| t.path.as_ref())
        .map(|p| p.display().to_string());
    let persona = PersonaEnvelope::root(format!("agent-{}", agent_id), "lane");
    session.push_bus_event(
        "mc-workbench",
        BusEvent::McEdit {
            persona,
            command: serde_json::json!({
                "type": "lane_tag",
                "agent_id": agent_id,
                "line": line
            }),
            file,
        },
    );
}

// ── Keymap Command Dispatcher ───────────────────────────────


fn execute_factory_command(wb: &mut WorkbenchLayout, id: &str, args: &[serde_json::Value]) {
    match id {
        "factory.problem.ingest" => {
            wb.panel_visible = true;
            wb.panel.active_tab = PanelTab::Problems;
            push_output(wb, "[factory] terminal problem ingested into IDE repair lane (bounded/redacted input only)".to_string());
        }
        "factory.problem.classify" => {
            wb.panel_visible = true;
            wb.panel.active_tab = PanelTab::Problems;
            push_output(wb, "[factory] diagnostic classified; multi-file problems can route to the Vim repair bench".to_string());
        }
        "factory.problem.route_to_ide" => {
            wb.expand_ide_outward();
            wb.focus_macrocoder_ide();
            wb.panel_visible = true;
            wb.panel.active_tab = PanelTab::Problems;
            push_output(wb, "[factory] routed terminal failure to MacroBuilder right-side repair bench".to_string());
        }
        "factory.file.copy_to_ide" => {
            wb.expand_ide_outward();
            wb.focus_macrocoder_ide();
            let path = args.first().and_then(|v| v.as_str()).unwrap_or("affected file batch");
            push_output(wb, format!("[factory] copy-to-IDE-scratch requested for {}", path));
        }
        "factory.file.move_to_ide" => {
            wb.expand_ide_outward();
            wb.focus_macrocoder_ide();
            push_output(wb, "[factory] move-to-IDE-owned requested; requires snapshot + rollback approval".to_string());
        }
        "factory.file.open_in_place" => {
            wb.expand_ide_outward();
            wb.focus_macrocoder_ide();
            if let Err(err) = open_selected_sidebar_file(wb) {
                push_output(wb, format!("[factory] open-in-place failed: {}", err));
            }
            push_output(wb, "[factory] open-in-place requested for approved workspace file".to_string());
        }
        "factory.vim.open_batch" => {
            wb.expand_ide_outward();
            wb.focus_macrocoder_ide();
            wb.panel_visible = true;
            wb.panel.active_tab = PanelTab::Problems;
            push_output(wb, "[factory] Vim repair batch opened; AI should use bounded command ids, not raw keystrokes".to_string());
        }
        "factory.vim.apply_patch" => {
            wb.focus_macrocoder_ide();
            push_output(wb, "[factory] apply-patch requested; dispatcher must require diff preview and approval".to_string());
        }
        "factory.vim.save_batch" => {
            if let Err(err) = save_active_file(wb) {
                push_output(wb, format!("[factory] save-batch failed: {}", err));
            }
            push_output(wb, "[factory] save-batch requested after approved diff".to_string());
        }
        "factory.pipeline.return_to_terminal" => {
            wb.focus_macrocoder_terminal();
            push_output(wb, "[factory] returned to originating build terminal with IDE state preserved".to_string());
        }
        "factory.pipeline.verify_terminal" => {
            wb.focus_macrocoder_terminal();
            push_output(wb, "[factory] verify requested in originating terminal/cloud runner; approved command required".to_string());
        }
        "factory.pipeline.rollback_ide_patch" => {
            wb.focus_macrocoder_ide();
            push_output(wb, "[factory] rollback requested; restore snapshots and close repair buffers".to_string());
        }
        _ => {
            push_output(wb, format!("[factory] unknown factory command ignored: {}", id));
        }
    }
}

fn execute_keymap_command(wb: &mut WorkbenchLayout, cmd: &str) {
    if cmd.starts_with("factory.") {
        execute_factory_command(wb, cmd, &[]);
        return;
    }
    match cmd {
        // Mode transitions
        "normal_mode" | "enter_command_mode" => {
            wb.mode = KeymapMode::Normal;
            if let Some(km) = wb.keymaps.get_mut(&wb.mode) { km.reset() }
        }
        "enter_insert_mode" => {
            wb.mode = KeymapMode::Insert;
        }
        "append_after" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                let pos = buf.selection.primary().cursor();
                if pos < buf.char_count() {
                    buf.selection = Selection::point(pos + 1);
                }
            }
            wb.mode = KeymapMode::Insert;
        }
        "enter_select_mode" => {
            wb.mode = KeymapMode::Select;
        }

        // Movement
        "move_char_left" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimMoveBackward(1).execute(buf);
            }
        }
        "move_char_right" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimMoveForward(1).execute(buf);
            }
        }
        "move_line_down" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                let p = buf.selection.primary();
                let m = mc_editor::movement::move_vertically(
                    buf.doc.slice(..),
                    p,
                    mc_editor::movement::Direction::Forward,
                    1,
                    mc_editor::movement::Movement::Move,
                );
                buf.selection = Selection::point(m.head);
            }
        }
        "move_line_up" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                let p = buf.selection.primary();
                let m = mc_editor::movement::move_vertically(
                    buf.doc.slice(..),
                    p,
                    mc_editor::movement::Direction::Backward,
                    1,
                    mc_editor::movement::Movement::Move,
                );
                buf.selection = Selection::point(m.head);
            }
        }
        "move_next_word_start" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                let p = buf.selection.primary();
                let m = mc_editor::movement::move_next_word_start(buf.doc.slice(..), p, 1);
                buf.selection = Selection::point(m.head);
            }
        }
        "move_prev_word_start" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                let p = buf.selection.primary();
                let m = mc_editor::movement::move_prev_word_start(buf.doc.slice(..), p, 1);
                buf.selection = Selection::point(m.head);
            }
        }
        "goto_line_start" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimMoveLineStart.execute(buf);
            }
        }
        "goto_line_end" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimMoveLineEnd.execute(buf);
            }
        }
        "goto_mode" => {
            // gg = doc start (simplified — always goes to start)
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimMoveDocStart.execute(buf);
            }
        }

        // Editing
        "undo" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimUndo.execute(buf);
            }
        }
        "redo" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimRedo.execute(buf);
            }
        }
        "delete_selection" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimDeleteSelection.execute(buf);
            }
        }
        "delete_word" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimDeleteWord.execute(buf);
            }
        }
        "change_selection" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimDeleteSelection.execute(buf);
            }
            wb.mode = KeymapMode::Insert;
        }
        "join_lines" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimJoinLines.execute(buf);
            }
        }
        "open_below" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimNewLineBelow.execute(buf);
            }
            wb.mode = KeymapMode::Insert;
        }
        "open_above" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimNewLineAbove.execute(buf);
            }
            wb.mode = KeymapMode::Insert;
        }

        // Yank / Paste (Registers)
        "yank" => {
            wb.yank_selection();
        }
        "paste_after" => {
            wb.paste_after();
        }
        "paste_before" => {
            wb.paste_after();
        } // simplified

        // Search
        "search" => {
            wb.open_search();
        }
        "search_next" => {
            wb.search_next();
        }
        "search_prev" => {
            wb.search_prev();
        }

        // Window
        "window_mode" => {
            wb.split_horizontal();
        }
        "next_view" => {
            wb.editor_area.next_tab();
        }
        "prev_view" => {
            wb.editor_area.prev_tab();
        }

        // Workbench
        "toggle_sidebar" => {
            wb.toggle_sidebar();
        }
        "toggle_panel" => {
            wb.toggle_panel();
        }
        "macrocoder_focus_terminal" => {
            wb.focus_macrocoder_terminal();
            push_output(wb, "[layout] focus requested -> MacroCoder Terminal".to_string());
        }
        "macrocoder_focus_ide" => {
            wb.focus_macrocoder_ide();
            push_output(wb, "[layout] focus -> MacroBuilder right side".to_string());
        }
        "macrocoder_collapse_ide_inward" => {
            wb.collapse_ide_inward();
            push_output(wb, "[layout] MacroBuilder collapsed inward toward MacroCoder Terminal".to_string());
        }
        "macrocoder_expand_ide_outward" => {
            wb.expand_ide_outward();
            push_output(wb, "[layout] MacroBuilder expanded outward on the right".to_string());
        }
        "command_palette" => {
            wb.toggle_command_palette();
        }
        "quit" => {
            wb.should_quit = true;
        }

        // Insert mode
        "backspace" => {
            if wb.mode == KeymapMode::Insert {
                if let Some(buf) = wb.editor_area.active_buffer_mut() {
                    buf.backspace();
                }
            }
        }
        "insert_newline" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimNewLineBelow.execute(buf);
            }
        }
        "insert_tab" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                buf.insert("    ");
                let pos = buf.selection.primary().cursor();
                buf.selection = Selection::point(pos + 4);
            }
        }

        _ => {
            log::debug!("Unhandled keymap command: {}", cmd);
        }
    }
}

// ── Insert Mode Character Handler ───────────────────────────

fn handle_insert_char(wb: &mut WorkbenchLayout, c: char) {
    if let Some(buf) = wb.editor_area.active_buffer_mut() {
        // Auto-pairs: handle opening brackets
        if wb.auto_pairs.is_open(c) {
            if let Some(txn) = wb.auto_pairs.handle_open(&buf.doc, &buf.selection, c) {
                buf.apply_transaction(&txn);
                return;
            }
        }
        // Auto-pairs: handle closing brackets (skip-over)
        if wb.auto_pairs.is_close(c) {
            if let Some(txn) = wb.auto_pairs.handle_close(&buf.doc, &buf.selection, c) {
                buf.apply_transaction(&txn);
                return;
            }
        }
        // Normal insert
        buf.insert(&c.to_string());
        let pos = buf.selection.primary().cursor();
        buf.selection = Selection::point(pos + 1);
    }
}

// ── QuickInput Handler ──────────────────────────────────────

fn standalone_double_arrow(session: &mut SessionRuntime, tap: StandaloneArrowTap) -> bool {
    const DOUBLE_ARROW_WINDOW: Duration = Duration::from_millis(450);
    let now = Instant::now();
    let is_double = matches!(session.last_arrow_tap, Some((prev, when)) if prev == tap && now.duration_since(when) <= DOUBLE_ARROW_WINDOW);
    session.last_arrow_tap = Some((tap, now));
    is_double
}

fn handle_quickinput_key(key: KeyEvent, wb: &mut WorkbenchLayout, session: &mut SessionRuntime) {
    match key.code {
        KeyCode::Esc => {
            wb.quickinput.visible = false;
            wb.quickinput.prompt = None;
            wb.focused = if wb.host_view { FocusedPart::Host } else { FocusedPart::Editor };
        }
        KeyCode::Up => {
            wb.quickinput.select_prev();
        }
        KeyCode::Down => {
            wb.quickinput.select_next();
        }
        KeyCode::Enter => {
            if wb.quickinput.is_search() {
                wb.execute_search();
            } else {
                let query = wb.quickinput.query.trim().to_ascii_lowercase();
                if matches!(query.as_str(), "macrocoder" | "macrocoder terminal" | "terminal") {
                    request_terminal_switch_from_ide(wb);
                    return;
                }
                let selected_id = wb.quickinput.selected_id().map(|s| s.to_string());
                if let Some(id) = selected_id {
                    execute_command_by_id(wb, &id, &[]);
                    session.capture_active_edit(wb, &format!("palette:{}", id));
                    tag_active_line_with_agent_lane(wb, session);
                }
                wb.quickinput.visible = false;
                wb.quickinput.prompt = None;
                // A command that handed the keyboard to a hosted IDE keeps it there.
                if wb.focused != FocusedPart::Host {
                    wb.focused = if wb.host_view { FocusedPart::Host } else { FocusedPart::Editor };
                }
            }
        }
        KeyCode::Backspace => {
            wb.quickinput.query.pop();
            if !wb.quickinput.is_search() {
                wb.quickinput.update_completions(&wb.command_registry);
            }
        }
        KeyCode::Char(c) => {
            wb.quickinput.query.push(c);
            if !wb.quickinput.is_search() {
                wb.quickinput.update_completions(&wb.command_registry);
            }
        }
        _ => {}
    }
}

fn request_terminal_switch_from_ide(wb: &mut WorkbenchLayout) {
    if let Ok(path) = std::env::var("MACROCODER_SWITCH_SENTINEL") {
        if let Err(err) = write_text_atomic_bounded(Path::new(&path), "terminal", MAX_SMALL_STATE_BYTES) {
            push_output(wb, format!("[layout] switch sentinel write failed: {}", err));
        }
    }
    wb.quickinput.visible = false;
    wb.quickinput.prompt = None;
    wb.focus_macrocoder_terminal();
    push_output(wb, "[layout] requested switch from MacroCoder IDE to MacroCoder Terminal".to_string());
    wb.should_quit = true;
}

// ── Command Execution ───────────────────────────────────────

fn execute_command_by_id(wb: &mut WorkbenchLayout, id: &str, args: &[serde_json::Value]) {
    if crate::hosting::execute_host_command(wb, id) {
        return;
    }
    if id.starts_with("factory.") {
        execute_factory_command(wb, id, args);
        return;
    }
    match id {
        "workbench.action.toggleSidebar" => {
            wb.toggle_sidebar();
        }
        "workbench.action.togglePanel" => {
            wb.toggle_panel();
        }
        "macrocoder.layout.focus_terminal" => {
            wb.focus_macrocoder_terminal();
        }
        "macrocoder.layout.focus_ide" => {
            wb.focus_macrocoder_ide();
        }
        "macrocoder.layout.ide.collapse_left" => {
            wb.collapse_ide_inward();
        }
        "macrocoder.layout.ide.expand_right" => {
            wb.expand_ide_outward();
        }
        "workbench.action.quit" => {
            wb.should_quit = true;
        }
        "workbench.action.showProblems" => {
            wb.panel_visible = true;
            wb.panel.active_tab = PanelTab::Problems;
        }
        "workbench.action.showReplay" => {
            wb.panel_visible = true;
            wb.panel.active_tab = PanelTab::Replay;
        }
        "workbench.action.enableArena" => {
            wb.enable_arena_mode(4);
        }
        "workbench.action.disableArena" => {
            wb.arena_mode = false;
        }
        "workbench.action.toggleArena" => {
            wb.arena_mode = !wb.arena_mode;
        }
        "workbench.action.nextArenaLane" => {
            wb.cycle_arena_lane(true);
        }
        "workbench.action.prevArenaLane" => {
            wb.cycle_arena_lane(false);
        }
        "workbench.action.openReplayControls" => {
            wb.panel_visible = true;
            wb.panel.active_tab = PanelTab::Replay;
        }
        "workbench.action.openFile" => {
            if let Err(err) = open_selected_sidebar_file(wb) {
                push_output(wb, format!("[workbench] open file failed: {}", err));
            }
        }
        "workbench.action.saveFile" => {
            if let Err(err) = save_active_file(wb) {
                push_output(wb, format!("[workbench] save file failed: {}", err));
            }
        }
        "editor.action.formatDocument" => {
            if let Err(err) = format_active_buffer(wb) {
                push_output(wb, format!("[editor] format failed: {}", err));
            }
        }
        "editor.action.selectWord" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::SelectWord.execute(buf);
            }
        }
        "editor.action.selectAll" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::SelectAll.execute(buf);
            }
        }
        "editor.action.undo" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimUndo.execute(buf);
            }
        }
        "editor.action.redo" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::VimRedo.execute(buf);
            }
        }
        "editor.action.deleteSelection" => {
            if let Some(buf) = wb.editor_area.active_buffer_mut() {
                AgentEditCommand::DeleteSelection.execute(buf);
            }
        }
        "terminal.action.run" => {
            let cmd = args
                .first()
                .and_then(|v| v.as_str())
                .unwrap_or("cargo check");
            wb.run_terminal_command(cmd);
        }
        _ => {
            if let Some(plugin_cmd) = IDE_PLUGIN_COMMANDS.get().and_then(|m| m.get(id)) {
                execute_plugin_command(wb, plugin_cmd);
            } else {
                log::warn!("Unknown command: {}", id);
            }
        }
    }
}

fn handle_sidebar_key(key: KeyEvent, wb: &mut WorkbenchLayout) -> bool {
    match key.code {
        KeyCode::Esc => {
            wb.focused = FocusedPart::Editor;
            true
        }
        KeyCode::Up => {
            wb.sidebar.select_prev();
            true
        }
        KeyCode::Down => {
            wb.sidebar.select_next();
            true
        }
        KeyCode::Right | KeyCode::Left => {
            if wb.sidebar.view == SidebarView::Explorer {
                wb.sidebar.toggle_expand();
            }
            true
        }
        KeyCode::Enter => {
            if wb.sidebar.view == SidebarView::Explorer {
                if let Err(err) = open_selected_sidebar_file(wb) {
                    push_output(wb, format!("[workbench] explorer open failed: {}", err));
                }
            }
            true
        }
        KeyCode::Tab => {
            wb.sidebar.next_view();
            true
        }
        _ => false,
    }
}

fn open_selected_sidebar_file(wb: &mut WorkbenchLayout) -> anyhow::Result<()> {
    let selected = wb.sidebar.selected_file().map(|p| p.to_path_buf());
    let Some(path) = selected else {
        push_output(wb, "[workbench] no selected file in explorer".to_string());
        return Ok(());
    };

    if path.is_dir() {
        wb.sidebar.toggle_expand();
        return Ok(());
    }

    wb.open_file(path.clone())?;
    wb.focused = FocusedPart::Editor;
    push_output(wb, format!("[workbench] opened {}", path.display()));
    Ok(())
}

fn save_active_file(wb: &mut WorkbenchLayout) -> anyhow::Result<()> {
    let mut saved_path = None;
    if let Some(buf) = wb.editor_area.active_buffer_mut() {
        let path = if let Some(path) = buf.path.clone() {
            path
        } else {
            let cwd = std::env::current_dir()?;
            let out_dir = cwd.join(".legacy_external_agent_workflow").join("ide");
            std::fs::create_dir_all(&out_dir)?;
            let generated = out_dir.join("untitled.md");
            buf.path = Some(generated.clone());
            generated
        };

        write_text_atomic_bounded(&path, &buf.text(), MAX_TEXT_PREVIEW_BYTES)?;
        buf.modified = false;
        saved_path = Some(path);
    }

    if let Some(path) = saved_path {
        push_output(wb, format!("[workbench] saved {}", path.display()));
    }
    Ok(())
}

fn format_active_buffer(wb: &mut WorkbenchLayout) -> anyhow::Result<()> {
    let mut changed = false;
    if let Some(buf) = wb.editor_area.active_buffer_mut() {
        let original = buf.text();
        let formatted_lines: Vec<String> = original
            .lines()
            .map(|line| line.trim_end().to_string())
            .collect();
        let mut formatted = formatted_lines.join("\n");
        if original.ends_with('\n') {
            formatted.push('\n');
        }

        if formatted != original {
            buf.doc = ropey::Rope::from_str(&formatted);
            let new_len = buf.doc.len_chars();
            let cursor = buf.selection.primary().cursor().min(new_len);
            buf.selection = Selection::point(cursor);
            buf.modified = true;
            changed = true;
        }
    }

    if changed {
        push_output(wb, "[workbench] formatted active document".to_string());
    } else {
        push_output(wb, "[workbench] format no-op".to_string());
    }
    Ok(())
}

fn execute_plugin_command(wb: &mut WorkbenchLayout, cmd: &IdePluginCommand) {
    let result = match cmd.action.as_str() {
        "spawn_vim" => host_or_spawn(wb, "vim", &cmd.args),
        "spawn_nvim" => host_or_spawn(wb, "nvim", &cmd.args),
        "spawn_helix" => host_or_spawn(wb, "hx", &cmd.args),
        "open_voice_note" => open_voice_note_in_editor(wb),
        "ai_repair_with_vim" => {
            let open_result = open_voice_note_in_editor(wb);
            if let Err(err) = open_result {
                push_output(
                    wb,
                    format!("[Plugin:{}] voice note prep failed: {}", cmd.id, err),
                );
            }
            spawn_editor_command(wb, "vim", &cmd.args)
        }
        "ai_repair_with_nvim" => {
            let open_result = open_voice_note_in_editor(wb);
            if let Err(err) = open_result {
                push_output(
                    wb,
                    format!("[Plugin:{}] voice note prep failed: {}", cmd.id, err),
                );
            }
            spawn_editor_command(wb, "nvim", &cmd.args)
        }
        "ai_repair_with_nvim_rpc" => run_nvim_rpc_repair(wb),
        "pipe_json" => run_plugin_pipe_command(wb, cmd),
        other => Err(anyhow::anyhow!("unsupported plugin action: {}", other)),
    };

    match result {
        Ok(msg) => push_output(wb, format!("[Plugin:{}] {}", cmd.id, msg)),
        Err(err) => push_output(wb, format!("[Plugin:{}] error: {}", cmd.id, err)),
    }
}

fn run_plugin_pipe_command(wb: &mut WorkbenchLayout, cmd: &IdePluginCommand) -> anyhow::Result<String> {
    let mut raw_args = cmd.args.iter();
    let program = raw_args
        .next()
        .ok_or_else(|| anyhow::anyhow!("pipe_json requires program path as the first argument"))?;
    let program = resolve_plugin_arg_path(cmd, program);
    let extra_args = raw_args
        .cloned()
        .map(|arg| resolve_plugin_arg_path(cmd, &arg))
        .collect::<Vec<_>>();

    let payload = collect_plugin_payload(wb, cmd);
    validate_child_program_path(&program)?;
    validate_external_args(&extra_args.iter().map(|p| p.display().to_string()).collect::<Vec<_>>())?;
    let mut child = std::process::Command::new(&program)
        .args(extra_args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("LC_ALL", "C")
        .env("NO_COLOR", "1")
        .spawn()?;

    if let Some(stdin) = child.stdin.as_mut() {
        let bytes = serialize_plugin_payload_bounded(&payload)?;
        stdin.write_all(&bytes)?;
        stdin.flush()?;
    }

    let output = child.wait_with_output()?;
    if !output.status.success() {
        let stderr = utf8_or_escaped_v64(&output.stderr);
        anyhow::bail!("plugin pipe failed: {}", stderr.trim());
    }

    let stdout = utf8_or_escaped_v64(&output.stdout).trim().to_string();
    if stdout.is_empty() {
        return Ok("plugin pipe completed (no output)".to_string());
    }

    if let Ok(response) = serde_json::from_str::<serde_json::Value>(&stdout) {
        if let Some(command) = response.get("command").and_then(|v| v.as_str()) {
            execute_command_by_id(wb, command, &[]);
        }
        if let Some(run) = response.get("terminal").and_then(|v| v.as_str()) {
            wb.run_terminal_command(run);
        }
        if let Some(message) = response.get("message").and_then(|v| v.as_str()) {
            return Ok(message.to_string());
        }
        return Ok(format!("plugin response: {}", response));
    }

    Ok(stdout)
}

const MAX_PLUGIN_PAYLOAD_BYTES: usize = 512 * 1024;
const MAX_PLUGIN_OUTPUT_BYTES: usize = 128 * 1024;
const MAX_EXTERNAL_ARG_COUNT: usize = 64;
const MAX_EXTERNAL_ARG_BYTES: usize = 1024;

fn utf8_or_escaped_v64(bytes: &[u8]) -> String {
    let limited = if bytes.len() > MAX_PLUGIN_OUTPUT_BYTES {
        &bytes[..MAX_PLUGIN_OUTPUT_BYTES]
    } else {
        bytes
    };
    let mut rendered = match std::str::from_utf8(limited) {
        Ok(value) => value.to_string(),
        Err(_) => limited
            .iter()
            .flat_map(|byte| std::ascii::escape_default(*byte))
            .map(char::from)
            .collect(),
    };
    if bytes.len() > MAX_PLUGIN_OUTPUT_BYTES {
        rendered.push_str("\n[truncated]");
    }
    rendered
}

fn serialize_plugin_payload_bounded(payload: &serde_json::Value) -> anyhow::Result<Vec<u8>> {
    let bytes = serde_json::to_vec(payload)?;
    if bytes.len() > MAX_PLUGIN_PAYLOAD_BYTES {
        anyhow::bail!("plugin payload exceeds maximum size");
    }
    Ok(bytes)
}

fn validate_external_args(args: &[String]) -> anyhow::Result<()> {
    if args.len() > MAX_EXTERNAL_ARG_COUNT {
        anyhow::bail!("too many external command arguments");
    }
    for arg in args {
        if arg.len() > MAX_EXTERNAL_ARG_BYTES
            || arg.as_bytes().contains(&0)
            || arg.chars().any(|ch| matches!(ch, '\u{1b}' | '\n' | '\r'))
        {
            anyhow::bail!("unsafe external command argument rejected");
        }
    }
    Ok(())
}

fn path_to_utf8_v64<'a>(path: &'a Path, label: &str) -> anyhow::Result<&'a str> {
    path.to_str()
        .ok_or_else(|| anyhow::anyhow!("{} path is not valid UTF-8", label))
}

fn collect_plugin_payload(wb: &WorkbenchLayout, cmd: &IdePluginCommand) -> serde_json::Value {
    let active = wb.editor_area.active_buffer();
    serde_json::json!({
        "plugin": {
            "id": cmd.id,
            "action": cmd.action,
            "args": cmd.args,
        },
        "workspace": {
            "cwd": std::env::current_dir().ok().map(|p| p.display().to_string()),
            "sidebar_view": format!("{:?}", wb.sidebar.view),
            "mode": format!("{:?}", wb.mode),
        },
        "active_buffer": active.map(|b| serde_json::json!({
            "path": b.path.as_ref().map(|p| p.display().to_string()),
            "char_count": b.char_count(),
            "line_count": b.line_count(),
            "selection": {
                "anchor": b.selection.primary().anchor,
                "head": b.selection.primary().head,
            },
            "preview": b.text().chars().take(8000).collect::<String>(),
        })),
    })
}

fn resolve_plugin_arg_path(cmd: &IdePluginCommand, arg: &str) -> PathBuf {
    let candidate = PathBuf::from(arg);
    if candidate.is_absolute() {
        return candidate;
    }
    if let Some(source) = &cmd.source_dir {
        let from_manifest = source.join(arg);
        if from_manifest.exists() {
            return from_manifest;
        }
    }
    candidate
}

fn run_nvim_rpc_repair(wb: &mut WorkbenchLayout) -> anyhow::Result<String> {
    let Some(active) = wb.editor_area.active_buffer() else {
        return Err(anyhow::anyhow!("no active buffer for nvim rpc repair"));
    };
    let target_path = active.path.clone().ok_or_else(|| {
        anyhow::anyhow!("active buffer has no path; save file first before nvim rpc repair")
    })?;
    let cwd = std::env::current_dir()?;
    let cwd_str = path_to_utf8_v64(&cwd, "current working directory")?;
    let target_path_str = path_to_utf8_v64(&target_path, "active buffer")?;
    let mut bridge = mc_nvim::NvimBridge::start(Some(cwd_str))?;
    bridge.edit_file(target_path_str)?;
    let context = mc_ai::build_editor_context(
        target_path_str,
        "rust",
        0,
        0,
        None,
        Vec::new(),
    );
    let provider = OllamaProvider::new(AiConfig::default());
    let optimizer = AiVimOptimizer::new(&provider, 2).with_async_provider(&provider);
    let diagnostics = vec![(
        target_path_str.to_string(),
        1_u64,
        1_u64,
        "Run AI repair loop over active file".to_string(),
    )];
    let logs = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt.block_on(optimizer.run_async(&mut bridge, &context, &diagnostics))?,
        Err(_) => optimizer.run(&mut bridge, &context, &diagnostics)?,
    };
    bridge.shutdown();
    Ok(format!(
        "nvim rpc repair completed for {} ({})",
        target_path.display(),
        logs.join("; ")
    ))
}

fn open_voice_note_in_editor(wb: &mut WorkbenchLayout) -> anyhow::Result<String> {
    let note_path = std::env::current_dir()?
        .join(".legacy_external_agent_workflow")
        .join("voice")
        .join("ide-voice-note.md");
    if let Some(parent) = note_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if !note_path.exists() {
        write_text_atomic_bounded(
            &note_path,
            "# IDE Voice Repair Note\n\nDescribe what the AI changed and what should be fixed.\n",
            MAX_SMALL_STATE_BYTES,
        )?;
    }
    wb.open_file(note_path.clone())?;
    Ok(format!("opened {}", note_path.display()))
}

/// A plugin's editor inside MacroBuilder (plain arguments only); its own terminal window when
/// it can't be hosted here.
fn host_or_spawn(wb: &mut WorkbenchLayout, program: &str, args: &[String]) -> anyhow::Result<String> {
    if args.is_empty() {
        match wb.open_host(program) {
            Ok(line) => return Ok(line),
            Err(err) => push_output(wb, format!("[hosts] {err}; opening it in its own terminal")),
        }
    }
    spawn_editor_command(wb, program, args)
}

fn spawn_editor_command(
    wb: &WorkbenchLayout,
    editor_program: &str,
    args: &[String],
) -> anyhow::Result<String> {
    let target = active_or_scratch_path(wb)?;
    let mut editor_args: Vec<String> = args.to_vec();
    editor_args.push(target.display().to_string());
    validate_external_args(&editor_args)?;
    spawn_in_external_terminal(editor_program, &editor_args)?;
    Ok(format!(
        "spawned {} for {}",
        editor_program,
        target.display()
    ))
}

fn active_or_scratch_path(wb: &WorkbenchLayout) -> anyhow::Result<PathBuf> {
    if let Some(buf) = wb.editor_area.active_buffer() {
        if let Some(path) = &buf.path {
            return Ok(path.clone());
        }
        let scratch_dir = std::env::current_dir()?.join(".legacy_external_agent_workflow").join("ide");
        std::fs::create_dir_all(&scratch_dir)?;
        let scratch_file = scratch_dir.join("unsaved-buffer.rs");
        write_text_atomic_bounded(&scratch_file, &buf.text(), MAX_TEXT_PREVIEW_BYTES)?;
        return Ok(scratch_file);
    }
    Err(anyhow::anyhow!(
        "no active buffer available for external editor spawn"
    ))
}

fn spawn_in_external_terminal(program: &str, args: &[String]) -> anyhow::Result<()> {
    validate_child_program(program)?;
    validate_external_args(args)?;
    let mut attempts = Vec::new();

    if let Ok(term) = std::env::var("TERMINAL") {
        if validate_child_program(&term).is_ok() {
            let mut cmd = std::process::Command::new(&term);
            cmd.arg("-e").arg(program).args(args);
            cmd.stdin(std::process::Stdio::null())
                .env_clear()
                .env("PATH", "/usr/local/bin:/usr/bin:/bin")
                .env("LC_ALL", "C")
                .env("NO_COLOR", "1");
            match cmd.spawn() {
                Ok(_) => return Ok(()),
                Err(err) => attempts.push(format!("{}: {}", term, err)),
            }
        }
    }

    let candidates: [(&str, &[&str]); 3] = [
        ("x-terminal-emulator", &["-e"]),
        ("gnome-terminal", &["--"]),
        ("konsole", &["-e"]),
    ];
    for (term, prefix) in candidates {
        let mut cmd = std::process::Command::new(term);
        cmd.args(prefix).arg(program).args(args)
            .stdin(std::process::Stdio::null())
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("LC_ALL", "C")
            .env("NO_COLOR", "1");
        match cmd.spawn() {
            Ok(_) => return Ok(()),
            Err(err) => attempts.push(format!("{}: {}", term, err)),
        }
    }

    Err(anyhow::anyhow!(
        "failed to spawn terminal for {} ({})",
        program,
        attempts.join("; ")
    ))
}

fn push_output(wb: &mut WorkbenchLayout, msg: String) {
    wb.panel.output_lines.push(msg);
    if wb.panel.output_lines.len() > 120 {
        let drain_count = wb.panel.output_lines.len() - 120;
        wb.panel.output_lines.drain(0..drain_count);
    }
}

// ── Registration ────────────────────────────────────────────

fn register_workbench_commands(registry: &mut CommandRegistry) {
    use mc_commands::Command;
    registry.register(Command {
        id: "workbench.action.toggleSidebar",
        handler: |_| Ok(serde_json::Value::String("toggled sidebar".into())),
        description: "Toggle Sidebar Visibility",
    });
    registry.register(Command {
        id: "workbench.action.togglePanel",
        handler: |_| Ok(serde_json::Value::String("toggled panel".into())),
        description: "Toggle Panel Visibility",
    });
    registry.register(Command {
        id: "macrocoder.layout.focus_terminal",
        handler: |_| Ok(serde_json::Value::String("focus terminal".into())),
        description: "Focus MacroCoder Terminal while preserving IDE state",
    });
    registry.register(Command {
        id: "macrocoder.layout.focus_ide",
        handler: |_| Ok(serde_json::Value::String("focus ide".into())),
        description: "Focus MacroCoder IDE on the right side",
    });
    registry.register(Command {
        id: "macrocoder.layout.ide.collapse_left",
        handler: |_| Ok(serde_json::Value::String("collapse ide inward".into())),
        description: "Collapse MacroCoder IDE inward toward Terminal",
    });
    registry.register(Command {
        id: "macrocoder.layout.ide.expand_right",
        handler: |_| Ok(serde_json::Value::String("expand ide outward".into())),
        description: "Expand MacroCoder IDE outward on the right",
    });

    for (id, description) in [
        ("factory.problem.ingest", "Ingest terminal build problem into IDE factory lane"),
        ("factory.problem.classify", "Classify terminal problem for IDE factory routing"),
        ("factory.problem.route_to_ide", "Route multi-file problem to MacroCoder IDE repair bench"),
        ("factory.file.copy_to_ide", "Copy affected files to IDE scratch lane"),
        ("factory.file.move_to_ide", "Move affected files to IDE ownership with snapshot"),
        ("factory.file.open_in_place", "Open approved workspace files in IDE"),
        ("factory.vim.open_batch", "Open affected files as Vim repair batch"),
        ("factory.vim.apply_patch", "Apply approved AI patch through Vim"),
        ("factory.vim.save_batch", "Save Vim repair batch"),
        ("factory.pipeline.return_to_terminal", "Return to originating build terminal"),
        ("factory.pipeline.verify_terminal", "Verify repair in originating terminal"),
        ("factory.pipeline.rollback_ide_patch", "Rollback IDE factory patch"),
    ] {
        registry.register(Command {
            id,
            handler: |_| Ok(serde_json::Value::String("factory command accepted".into())),
            description,
        });
    }
    registry.register(Command {
        id: "workbench.action.quit",
        handler: |_| Ok(serde_json::Value::String("quit".into())),
        description: "Quit MacroCoder IDE",
    });
    registry.register(Command {
        id: "workbench.action.showProblems",
        handler: |_| Ok(serde_json::Value::String("show problems".into())),
        description: "Show Problems Panel",
    });
    registry.register(Command {
        id: "workbench.action.showReplay",
        handler: |_| Ok(serde_json::Value::String("show replay".into())),
        description: "Show Replay Timeline",
    });
    registry.register(Command {
        id: "workbench.action.enableArena",
        handler: |_| Ok(serde_json::Value::String("enable arena".into())),
        description: "Enable Arena Layout",
    });
    registry.register(Command {
        id: "workbench.action.disableArena",
        handler: |_| Ok(serde_json::Value::String("disable arena".into())),
        description: "Disable Arena Layout",
    });
    registry.register(Command {
        id: "workbench.action.toggleArena",
        handler: |_| Ok(serde_json::Value::String("toggle arena".into())),
        description: "Toggle Arena Layout",
    });
    registry.register(Command {
        id: "workbench.action.nextArenaLane",
        handler: |_| Ok(serde_json::Value::String("next arena lane".into())),
        description: "Cycle To Next Arena Lane",
    });
    registry.register(Command {
        id: "workbench.action.prevArenaLane",
        handler: |_| Ok(serde_json::Value::String("prev arena lane".into())),
        description: "Cycle To Previous Arena Lane",
    });
    registry.register(Command {
        id: "workbench.action.openFile",
        handler: |_| Ok(serde_json::Value::String("open file".into())),
        description: "Open File",
    });
    registry.register(Command {
        id: "workbench.action.saveFile",
        handler: |_| Ok(serde_json::Value::String("save file".into())),
        description: "Save File",
    });
    registry.register(Command {
        id: "workbench.action.openReplayControls",
        handler: |_| Ok(serde_json::Value::String("open replay controls".into())),
        description: "Open Replay Controls",
    });
    registry.register(Command {
        id: "editor.action.selectWord",
        handler: |_| Ok(serde_json::Value::String("select word".into())),
        description: "Select Word Under Cursor",
    });
    registry.register(Command {
        id: "editor.action.deleteSelection",
        handler: |_| Ok(serde_json::Value::String("delete selection".into())),
        description: "Delete Selection",
    });
    registry.register(Command {
        id: "terminal.action.run",
        handler: |_args| Ok(serde_json::Value::String("Running...".into())),
        description: "Run Terminal Command",
    });
}

fn load_plugin_commands() -> std::collections::HashMap<String, IdePluginCommand> {
    let mut commands = std::collections::HashMap::new();
    for root in plugin_roots() {
        for manifest in discover_manifests(&root) {
            match read_plugin_manifest(&manifest) {
                Ok(parsed) => {
                    log::info!(
                        "Loaded IDE plugin {} from {} ({})",
                        parsed.name,
                        manifest.display(),
                        parsed.description
                    );
                    for mut cmd in parsed.commands {
                        cmd.source_dir = manifest.parent().map(|p| p.to_path_buf());
                        commands.insert(cmd.id.clone(), cmd);
                    }
                }
                Err(err) => {
                    log::warn!("Failed to load plugin {}: {}", manifest.display(), err);
                }
            }
        }
    }
    commands
}

fn plugin_roots() -> Vec<PathBuf> {
    let mut roots = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("plugins")];
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.join(".legacy_external_agent_workflow").join("ide").join("plugins"));
    }
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".macrocoder").join("ide").join("plugins"));
    }
    roots
}

fn discover_manifests(root: &Path) -> Vec<PathBuf> {
    let mut manifests = Vec::new();
    if !root.exists() {
        return manifests;
    }
    if root.join("plugin.toml").is_file() {
        manifests.push(root.join("plugin.toml"));
    }
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let candidate = path.join("plugin.toml");
                if candidate.is_file() {
                    manifests.push(candidate);
                }
            }
        }
    }
    manifests
}

fn read_plugin_manifest(path: &Path) -> anyhow::Result<IdePluginManifest> {
    let content = read_text_bounded(path, MAX_SMALL_STATE_BYTES)?;
    let parsed: IdePluginManifest = toml::from_str(&content)?;
    Ok(parsed)
}

fn register_plugin_commands(
    registry: &mut CommandRegistry,
    commands: &std::collections::HashMap<String, IdePluginCommand>,
) {
    use mc_commands::Command;
    for cmd in commands.values() {
        let leaked_id: &'static str = Box::leak(cmd.id.clone().into_boxed_str());
        let leaked_desc: &'static str = Box::leak(cmd.description.clone().into_boxed_str());
        registry.register(Command {
            id: leaked_id,
            handler: plugin_command_placeholder,
            description: leaked_desc,
        });
    }
}

fn plugin_command_placeholder(_args: &[serde_json::Value]) -> anyhow::Result<serde_json::Value> {
    Err(anyhow::anyhow!(
        "plugin command must be executed via workbench dispatch"
    ))
}

fn load_directory(wb: &mut WorkbenchLayout, dir: &std::path::Path) {
    wb.sidebar.scan_directory(dir);
}
