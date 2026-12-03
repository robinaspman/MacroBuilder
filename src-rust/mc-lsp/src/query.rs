//! One question to a language server, from the command line: references, the definition, or the call hierarchy
//! of the symbol at FILE:LINE:COL (`macrobuilder refs|def|calls`). From the Architect's map of an editor's
//! navigation (VSCode 1.109's references-view: find references, call hierarchy; MIT upstream, rebuilt lean).
//!
//! The server is started for the question and stopped after it: std only (a reader thread, timeouts), so a
//! server that hangs can't hang the command. It waits for the server to finish indexing first (rust-analyzer
//! reports it through `$/progress`), then asks once.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use serde_json::{json, Value};

/// The language server for a file, by its extension: (program, args, language id).
pub fn server_for(path: &Path) -> anyhow::Result<(&'static str, &'static [&'static str], &'static str)> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let pick: &[(&str, &[&str], &str)] = match ext.as_str() {
        "rs" => &[("rust-analyzer", &[], "rust")],
        "py" => &[("pyright-langserver", &["--stdio"], "python"), ("pylsp", &[], "python")],
        "ts" | "tsx" | "js" | "jsx" | "mjs" => &[("typescript-language-server", &["--stdio"], "typescript")],
        "go" => &[("gopls", &[], "go")],
        "c" | "h" | "cc" | "cpp" | "hpp" => &[("clangd", &[], "cpp")],
        _ => &[],
    };
    for (program, args, lang) in pick {
        if which(program) {
            return Ok((program, args, lang));
        }
    }
    match pick.first() {
        Some((program, _, _)) => bail!("no language server for .{ext}: install {program}"),
        None => bail!("no language server known for .{ext} files"),
    }
}

fn which(program: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
        .unwrap_or(false)
}

pub fn file_uri(path: &Path) -> String {
    format!("file://{}", path.display())
}

fn uri_path(uri: &str) -> PathBuf {
    PathBuf::from(uri.strip_prefix("file://").unwrap_or(uri).replace("%20", " "))
}

struct Server {
    child: Child,
    stdin: ChildStdin,
    messages: Receiver<Value>,
    next_id: u64,
}

impl Server {
    fn start(program: &str, args: &[&str], root: &Path) -> anyhow::Result<Self> {
        let mut child = Command::new(program)
            .args(args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("starting {program}"))?;
        let stdin = child.stdin.take().context("no stdin")?;
        let stdout = child.stdout.take().context("no stdout")?;
        let (send, messages) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut length = 0usize;
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 {
                        return; // the server is gone
                    }
                    let header = header.trim();
                    if header.is_empty() {
                        break;
                    }
                    if let Some(n) = header.strip_prefix("Content-Length:") {
                        length = n.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; length];
                if reader.read_exact(&mut body).is_err() {
                    return;
                }
                if let Ok(value) = serde_json::from_slice::<Value>(&body) {
                    if send.send(value).is_err() {
                        return;
                    }
                }
            }
        });
        Ok(Self { child, stdin, messages, next_id: 1 })
    }

    fn send(&mut self, value: Value) -> anyhow::Result<()> {
        let body = value.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
        self.stdin.flush()?;
        Ok(())
    }

    /// A request and its answer. "Content modified" (-32801) and "server cancelled" (-32802) mean the server was
    /// still loading the workspace (rust-analyzer right after start): asked again until the deadline.
    fn request(&mut self, method: &str, params: Value, deadline: Instant) -> anyhow::Result<Value> {
        loop {
            let id = self.next_id;
            self.next_id += 1;
            self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params.clone() }))?;
            let answer = loop {
                let message = self.next(deadline)?;
                if message.get("id") == Some(&json!(id)) && message.get("method").is_none() {
                    break message;
                }
                self.answer_server_request(&message)?;
            };
            let Some(err) = answer.get("error") else {
                return Ok(answer.get("result").cloned().unwrap_or(Value::Null));
            };
            let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
            if matches!(code, -32801 | -32802) && Instant::now() + Duration::from_millis(500) < deadline {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            bail!("{method}: {}", err.get("message").and_then(Value::as_str).unwrap_or("error"));
        }
    }

    /// The server asking us something (workDoneProgress/create, configuration …): answered with nothing, so it
    /// goes on.
    fn answer_server_request(&mut self, message: &Value) -> anyhow::Result<()> {
        if let (Some(id), Some(method)) = (message.get("id"), message.get("method").and_then(Value::as_str)) {
            let result = if method == "workspace/configuration" { json!([]) } else { Value::Null };
            self.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }))?;
        }
        Ok(())
    }

    fn next(&mut self, deadline: Instant) -> anyhow::Result<Value> {
        let left = deadline.saturating_duration_since(Instant::now());
        match self.messages.recv_timeout(left) {
            Ok(message) => Ok(message),
            Err(RecvTimeoutError::Timeout) => bail!("the language server took too long"),
            Err(RecvTimeoutError::Disconnected) => bail!("the language server stopped"),
        }
    }

    /// Wait until the server's indexing progress ends (rust-analyzer), or a short quiet spell for servers that
    /// report none.
    fn wait_ready(&mut self, deadline: Instant) -> anyhow::Result<()> {
        let mut indexing = false;
        let quiet = Duration::from_millis(1500);
        loop {
            let wait = if indexing { deadline.saturating_duration_since(Instant::now()) } else { quiet };
            match self.messages.recv_timeout(wait) {
                Ok(message) => {
                    self.answer_server_request(&message)?;
                    if message.get("method").and_then(Value::as_str) == Some("$/progress") {
                        let token = message["params"]["token"].to_string();
                        let kind = message["params"]["value"]["kind"].as_str().unwrap_or("");
                        if token.contains("Indexing") || token.contains("indexing") {
                            match kind {
                                "begin" | "report" => indexing = true,
                                "end" => return Ok(()),
                                _ => {}
                            }
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) if !indexing => return Ok(()),
                Err(RecvTimeoutError::Timeout) => bail!("the language server is still indexing (try again)"),
                Err(RecvTimeoutError::Disconnected) => bail!("the language server stopped"),
            }
            if Instant::now() >= deadline {
                bail!("the language server took too long");
            }
        }
    }

    fn stop(mut self) {
        let deadline = Instant::now() + Duration::from_secs(3);
        let _ = self.request("shutdown", Value::Null, deadline);
        let _ = self.send(json!({ "jsonrpc": "2.0", "method": "exit" }));
        std::thread::sleep(Duration::from_millis(100));
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One hit: a place in a file, with that line's text.
fn place(uri: &str, range: &Value, root: &Path) -> Value {
    let path = uri_path(uri);
    let line = range["start"]["line"].as_u64().unwrap_or(0) as usize;
    let col = range["start"]["character"].as_u64().unwrap_or(0) as usize;
    let text = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| t.lines().nth(line).map(|l| l.trim().chars().take(160).collect::<String>()))
        .unwrap_or_default();
    let shown = path.strip_prefix(root).map(|p| p.display().to_string()).unwrap_or_else(|_| path.display().to_string());
    json!({ "file": shown, "line": line + 1, "col": col + 1, "text": text })
}

fn start_and_initialize(program: &str, args: &[&str], root: &Path, deadline: Instant) -> anyhow::Result<Server> {
    let mut server = Server::start(program, args, root)?;
    // Code actions come back only to a client that says it takes them as literals (rust-analyzer sent none
    // before this, 2026-12-03); their edits may be filled in later (resolve).
    let kinds = ["", "quickfix", "refactor", "refactor.extract", "refactor.inline", "refactor.rewrite", "source",
                 "source.organizeImports"];
    let caps = json!({ "window": { "workDoneProgress": true },
                       "workspace": { "workspaceEdit": { "documentChanges": true } },
                       "textDocument": { "callHierarchy": {}, "references": {}, "definition": {}, "rename": {},
                                         "formatting": {},
                                         "codeAction": { "codeActionLiteralSupport": { "codeActionKind": { "valueSet": kinds } },
                                                         "resolveSupport": { "properties": ["edit"] },
                                                         "dataSupport": true } } });
    server.request("initialize", json!({ "processId": std::process::id(), "rootUri": file_uri(root),
                                          "capabilities": caps }), deadline)?;
    server.send(json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }))?;
    Ok(server)
}

/// Open FILE in the server with its text as it is now (closed first when it was open: the keeper outlives edits).
fn open_now(server: &mut Server, file: &Path, lang: &str, opened: &mut std::collections::HashSet<PathBuf>) -> anyhow::Result<()> {
    let uri = file_uri(file);
    if !opened.insert(file.to_path_buf()) {
        server.send(json!({ "jsonrpc": "2.0", "method": "textDocument/didClose",
                            "params": { "textDocument": { "uri": uri } } }))?;
    }
    let text = std::fs::read_to_string(file)?;
    server.send(json!({ "jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
        "textDocument": { "uri": uri, "languageId": lang, "version": 1, "text": text } } }))
}

/// One question to a running, ready server.
fn question(server: &mut Server, root: &Path, file: &Path, line: usize, col: usize, what: &str, deadline: Instant)
    -> anyhow::Result<Vec<Value>> {
    if what == "format" {
        let params = json!({ "textDocument": { "uri": file_uri(file) },
                             "options": { "tabSize": 4, "insertSpaces": true } });
        let edits = server.request("textDocument/formatting", params, deadline)?;
        return Ok(vec![json!({ "file": file, "edits": if edits.is_null() { json!([]) } else { edits } })]);
    }
    if what == "actions" || what.starts_with("action:") {
        let range = json!({ "start": { "line": line.saturating_sub(1), "character": col.saturating_sub(1) },
                            "end": { "line": line.saturating_sub(1), "character": col.saturating_sub(1) } });
        let params = json!({ "textDocument": { "uri": file_uri(file) }, "range": range,
                             "context": { "diagnostics": [] } });
        let found = server.request("textDocument/codeAction", params, deadline)?;
        let list: Vec<Value> = found.as_array().cloned().unwrap_or_default();
        if what == "actions" {
            return Ok(list.iter().enumerate()
                .map(|(i, a)| json!({ "n": i + 1, "title": a["title"], "kind": a["kind"],
                                      "preferred": a.get("isPreferred").cloned().unwrap_or(json!(false)) }))
                .collect());
        }
        let n: usize = what["action:".len()..].parse().context("action:N, N from `actions`")?;
        let mut chosen = list.get(n.wrapping_sub(1)).cloned().context("no such action (see `actions`)")?;
        if chosen.get("edit").is_none() && chosen.get("data").is_some() {
            chosen = server.request("codeAction/resolve", chosen, deadline)?; // rust-analyzer fills the edit lazily
        }
        let Some(edit) = chosen.get("edit") else {
            bail!("action {n} runs a server command and has no edit to land through MacroBuilder");
        };
        return Ok(workspace_edits(edit));
    }
    if let Some(new_name) = what.strip_prefix("rename:") {
        let params = json!({ "textDocument": { "uri": file_uri(file) },
                             "position": { "line": line.saturating_sub(1), "character": col.saturating_sub(1) },
                             "newName": new_name });
        let edit = server.request("textDocument/rename", params, deadline)?;
        return Ok(workspace_edits(&edit));
    }
    let uri = file_uri(file);
    let at = json!({ "textDocument": { "uri": uri }, "position": { "line": line.saturating_sub(1),
                                                                     "character": col.saturating_sub(1) } });
    Ok(match what {
        "refs" => {
            let mut params = at.clone();
            params["context"] = json!({ "includeDeclaration": false });
            let found = server.request("textDocument/references", params, deadline)?;
            found.as_array().into_iter().flatten()
                .map(|l| place(l["uri"].as_str().unwrap_or(""), &l["range"], root)).collect()
        }
        "def" => {
            let found = server.request("textDocument/definition", at, deadline)?;
            let list = if found.is_array() { found.as_array().cloned().unwrap_or_default() } else { vec![found] };
            list.iter().filter(|l| !l.is_null())
                .map(|l| {
                    let uri = l.get("uri").or_else(|| l.get("targetUri")).and_then(Value::as_str).unwrap_or("");
                    let range = l.get("range").or_else(|| l.get("targetSelectionRange")).cloned().unwrap_or(Value::Null);
                    place(uri, &range, root)
                })
                .collect()
        }
        "calls-in" | "calls-out" => {
            let items = server.request("textDocument/prepareCallHierarchy", at, deadline)?;
            let Some(item) = items.as_array().and_then(|a| a.first()).cloned() else {
                bail!("no function at that place");
            };
            let method = if what == "calls-in" { "callHierarchy/incomingCalls" } else { "callHierarchy/outgoingCalls" };
            let calls = server.request(method, json!({ "item": item }), deadline)?;
            let key = if what == "calls-in" { "from" } else { "to" };
            calls.as_array().into_iter().flatten()
                .map(|c| {
                    let mut hit = place(c[key]["uri"].as_str().unwrap_or(""), &c[key]["selectionRange"], root);
                    hit["name"] = c[key]["name"].clone();
                    hit
                })
                .collect()
        }
        other => bail!("ask {other}? refs, def, calls-in, calls-out, rename:NEW, format, actions, action:N"),
    })
}

/// A WorkspaceEdit as [{file, edits: [{range, newText}]}]: its `changes` map or its `documentChanges` list.
pub fn workspace_edits(edit: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(changes) = edit.get("changes").and_then(Value::as_object) {
        for (uri, edits) in changes {
            out.push(json!({ "file": uri_path(uri), "edits": edits }));
        }
    }
    for change in edit.get("documentChanges").and_then(Value::as_array).into_iter().flatten() {
        if let (Some(uri), Some(edits)) = (change["textDocument"]["uri"].as_str(), change.get("edits")) {
            out.push(json!({ "file": uri_path(uri), "edits": edits }));
        }
    }
    out
}

/// TEXT with LSP text edits applied (ranges in UTF-16 units, as the protocol counts them; applied last first).
pub fn apply_text_edits(text: &str, edits: &[Value]) -> anyhow::Result<String> {
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let offset = |pos: &Value| -> anyhow::Result<usize> {
        let line = pos["line"].as_u64().context("an edit without a line")? as usize;
        let unit = pos["character"].as_u64().unwrap_or(0) as usize;
        let Some(&start) = starts.get(line) else { return Ok(text.len()) };
        let end = starts.get(line + 1).map_or(text.len(), |n| n.saturating_sub(1));
        let (mut units, mut at) = (0usize, start);
        for ch in text[start..end].chars() {
            if units >= unit {
                break;
            }
            units += ch.len_utf16();
            at += ch.len_utf8();
        }
        Ok(at)
    };
    let mut spans = Vec::new();
    for edit in edits {
        let (from, to) = (offset(&edit["range"]["start"])?, offset(&edit["range"]["end"])?);
        if to < from {
            bail!("an edit ends before it starts");
        }
        spans.push((from, to, edit["newText"].as_str().unwrap_or("").to_string()));
    }
    spans.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = text.to_string();
    let mut floor = usize::MAX;
    for (from, to, new) in spans {
        if to > floor {
            bail!("the server's edits overlap");
        }
        out.replace_range(from..to, &new);
        floor = from;
    }
    Ok(out)
}

/// The answer's shape, whichever way it was asked.
fn answer(what: &str, program: &str, hits: Vec<Value>, started: Instant, kept: bool) -> Value {
    json!({ "ok": true, "what": what, "server": program, "kept": kept, "found": hits.len(), "hits": hits,
            "seconds": (started.elapsed().as_millis() as f64 / 1000.0) })
}

/// One question with a server started for it and stopped after (slow on big workspaces: it indexes every time).
pub fn ask_once(file: &Path, line: usize, col: usize, what: &str, timeout: Duration) -> anyhow::Result<Value> {
    let file = std::fs::canonicalize(file).with_context(|| format!("{}", file.display()))?;
    let (program, args, lang) = server_for(&file)?;
    let root = project_root(&file);
    let (deadline, started) = (Instant::now() + timeout, Instant::now());
    let mut server = start_and_initialize(program, args, &root, deadline)?;
    let outcome = (|| -> anyhow::Result<Value> {
        open_now(&mut server, &file, lang, &mut Default::default())?;
        server.wait_ready(deadline)?;
        let hits = question(&mut server, &root, &file, line, col, what, deadline)?;
        Ok(answer(what, program, hits, started, false))
    })();
    server.stop();
    outcome
}

// ---- the keeper: one server per project, kept while it is asked ------------------------------------------
// A one-shot question on MacroBuilder's own workspace took 130 s (rust-analyzer indexing it every time,
// 2026-12-03). The keeper indexes once; later questions take well under a second. It stops after 20 idle minutes.

const KEEPER_IDLE: Duration = Duration::from_secs(20 * 60);

fn fnv(text: &str) -> String {
    let mut value: u64 = 0xcbf29ce484222325;
    for byte in text.bytes() {
        value = (value ^ byte as u64).wrapping_mul(0x100000001b3);
    }
    format!("{value:016x}")
}

/// Where the keeper of ROOT's PROGRAM listens (and its pid file beside it).
pub fn keeper_socket(root: &Path, program: &str) -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(format!("macrobuilder-lsp-{program}-{}.sock", &fnv(&root.display().to_string())[..12]))
}

/// `macrobuilder lsp-keep FILE`: start FILE's project's server, index once, answer questions on the socket.
#[cfg(unix)]
pub fn keep(file: &Path) -> anyhow::Result<()> {
    use std::os::unix::net::UnixListener;

    let file = std::fs::canonicalize(file)?;
    let (program, args, lang) = server_for(&file)?;
    let root = project_root(&file);
    let socket = keeper_socket(&root, program);
    let pid_file = socket.with_extension("pid");
    std::fs::write(&pid_file, std::process::id().to_string())?;
    let result = (|| -> anyhow::Result<()> {
        let mut server = start_and_initialize(program, args, &root, Instant::now() + Duration::from_secs(120))?;
        let mut opened = std::collections::HashSet::new();
        open_now(&mut server, &file, lang, &mut opened)?;
        server.wait_ready(Instant::now() + Duration::from_secs(30 * 60))?;
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket)?;
        listener.set_nonblocking(true)?;
        let mut last = Instant::now();
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    last = Instant::now();
                    stream.set_nonblocking(false)?;
                    let _ = serve_one(&mut server, &root, lang, program, &mut opened, stream);
                    if server.child.try_wait()?.is_some() {
                        bail!("the language server stopped");
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    if last.elapsed() > KEEPER_IDLE {
                        break;
                    }
                    // answer what the server asks meanwhile (progress, configuration), then a short nap
                    while let Ok(message) = server.messages.try_recv() {
                        server.answer_server_request(&message)?;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(err) => return Err(err.into()),
            }
        }
        server.stop();
        Ok(())
    })();
    let _ = std::fs::remove_file(&socket);
    let _ = std::fs::remove_file(&pid_file);
    result
}

#[cfg(unix)]
fn serve_one(server: &mut Server, root: &Path, lang: &str, program: &str,
             opened: &mut std::collections::HashSet<PathBuf>, stream: std::os::unix::net::UnixStream) -> anyhow::Result<()> {
    let started = Instant::now();
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let ask: Value = serde_json::from_str(&line)?;
    let file = PathBuf::from(ask["file"].as_str().unwrap_or(""));
    let what = ask["what"].as_str().unwrap_or("refs");
    let reply = (|| -> anyhow::Result<Value> {
        open_now(server, &file, lang, opened)?;
        let hits = question(server, root, &file, ask["line"].as_u64().unwrap_or(1) as usize,
                            ask["col"].as_u64().unwrap_or(1) as usize, what, Instant::now() + Duration::from_secs(120))?;
        Ok(answer(what, program, hits, started, true))
    })()
    .unwrap_or_else(|err| json!({ "ok": false, "error": err.to_string() }));
    let mut out = stream;
    writeln!(out, "{reply}")?;
    Ok(())
}

/// Ask about the symbol at FILE:LINE:COL (1-based): `refs`, `def`, `calls-in` or `calls-out`. Through the
/// project's keeper (started when there is none: the first question waits for it to index, up to TIMEOUT);
/// `MACROBUILDER_LSP_ONESHOT=1` asks a server started for the question instead.
#[cfg(unix)]
pub fn ask(file: &Path, line: usize, col: usize, what: &str, timeout: Duration) -> anyhow::Result<Value> {
    use std::os::unix::net::UnixStream;

    if std::env::var_os("MACROBUILDER_LSP_ONESHOT").is_some() {
        return ask_once(file, line, col, what, timeout);
    }
    let file = std::fs::canonicalize(file).with_context(|| format!("{}", file.display()))?;
    let (program, _, _) = server_for(&file)?;
    let root = project_root(&file);
    let socket = keeper_socket(&root, program);
    let pid_file = socket.with_extension("pid");
    let started = Instant::now();
    let alive = |pid_file: &Path| {
        std::fs::read_to_string(pid_file).ok().and_then(|p| p.trim().parse::<u32>().ok())
            .is_some_and(|pid| Path::new(&format!("/proc/{pid}")).exists())
    };
    if UnixStream::connect(&socket).is_err() && !alive(&pid_file) {
        let exe = std::env::current_exe()?;
        let mut keeper = Command::new(exe);
        keeper.arg("lsp-keep").arg(&file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        {
            use std::os::unix::process::CommandExt;
            keeper.process_group(0); // its own group: it outlives this command
        }
        keeper.spawn().context("starting the language server keeper")?;
    }
    let deadline = started + timeout;
    let stream = loop {
        match UnixStream::connect(&socket) {
            Ok(stream) => break stream,
            Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(250)),
            Err(_) => bail!(
                "the language server is still indexing this project ({} s so far): ask again shortly",
                started.elapsed().as_secs()
            ),
        }
    };
    stream.set_read_timeout(Some(deadline.saturating_duration_since(Instant::now()).max(Duration::from_secs(5))))?;
    let mut out = stream.try_clone()?;
    writeln!(out, "{}", json!({ "file": file, "line": line, "col": col, "what": what }))?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    let mut value: Value = serde_json::from_str(&reply).context("the keeper's answer")?;
    if value["ok"] == false {
        bail!("{}", value["error"].as_str().unwrap_or("the keeper failed"));
    }
    value["seconds"] = json!(started.elapsed().as_millis() as f64 / 1000.0);
    Ok(value)
}

/// The folder a server should open: the nearest one with a project manifest (the outermost Cargo workspace for
/// Rust), else the git root, else the file's folder.
pub fn project_root(file: &Path) -> PathBuf {
    let mut best = None;
    for dir in file.ancestors().skip(1) {
        let manifest = ["Cargo.toml", "pyproject.toml", "package.json", "go.mod", "compile_commands.json"]
            .iter()
            .any(|m| dir.join(m).is_file());
        if manifest {
            best = Some(dir.to_path_buf());
            if !dir.join("Cargo.toml").is_file() {
                break; // only Rust looks further up, for the workspace
            }
        }
        if dir.join(".git").exists() {
            break;
        }
    }
    best.unwrap_or_else(|| file.parent().unwrap_or(Path::new("/")).to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_edits_count_utf16_and_apply_last_first() {
        let text = "let é = old;\nold + old\n";
        let edit = |l: u64, a: u64, b: u64, t: &str| json!({ "range": { "start": { "line": l, "character": a },
                                                                          "end": { "line": l, "character": b } },
                                                               "newText": t });
        // "é" is 1 UTF-16 unit and 2 bytes: "old" on line 0 starts at unit 8
        let out = apply_text_edits(text, &[edit(0, 8, 11, "new"), edit(1, 0, 3, "new"), edit(1, 6, 9, "new")]).unwrap();
        assert_eq!(out, "let é = new;\nnew + new\n");
        assert!(apply_text_edits(text, &[edit(1, 0, 5, "x"), edit(1, 2, 4, "y")]).is_err(), "overlapping edits");
        let ws = json!({ "documentChanges": [{ "textDocument": { "uri": "file:///p/a.rs" }, "edits": [edit(0, 0, 1, "x")] }] });
        assert_eq!(workspace_edits(&ws)[0]["file"], "/p/a.rs");
    }

    #[test]
    fn servers_and_roots() {
        assert!(server_for(Path::new("a.unknownext")).is_err());
        let dir = std::env::temp_dir().join(format!("mc-lsp-query-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("ws/crate/src")).unwrap();
        std::fs::write(dir.join("ws/Cargo.toml"), "[workspace]\n").unwrap();
        std::fs::write(dir.join("ws/crate/Cargo.toml"), "[package]\n").unwrap();
        assert_eq!(project_root(&dir.join("ws/crate/src/lib.rs")), dir.join("ws"), "the outermost Cargo workspace");
        assert_eq!(uri_path("file:///a%20b/c.rs"), PathBuf::from("/a b/c.rs"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A real rust-analyzer, when installed: references and incoming calls in a tiny crate.
    #[test]
    fn references_and_calls_through_rust_analyzer() {
        if !which("rust-analyzer") || !which("cargo") {
            return;
        }
        let dir = std::env::temp_dir().join(format!("mc-lsp-ra-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
        std::fs::write(dir.join("src/lib.rs"),
            "pub fn price() -> u32 { 1 }\npub fn total() -> u32 { price() + price() }\npub fn other() -> u32 { price() }\n").unwrap();
        let file = dir.join("src/lib.rs");
        let refs = ask_once(&file, 1, 8, "refs", Duration::from_secs(90)).unwrap();
        assert_eq!(refs["found"], 3, "{refs}");
        let calls = ask_once(&file, 1, 8, "calls-in", Duration::from_secs(90)).unwrap();
        let names: Vec<&str> = calls["hits"].as_array().unwrap().iter().filter_map(|h| h["name"].as_str()).collect();
        assert!(names.contains(&"total") && names.contains(&"other"), "{calls}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
