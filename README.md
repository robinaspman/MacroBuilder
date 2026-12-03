# MacroBuilder (MB): the IDE built for Claude

APIPlanner's IDE. It was MacroCoder-IDE until 2026-12-03, when the two were split:

| | MacroCoder (`modules/macrocoder`) | MacroBuilder (`modules/macrobuilder`, this module) |
|---|---|---|
| is | the **orchestrator**: deterministic codebase handling | the **IDE**: where a person and Claude write the code |
| does | lanes, scheduling, zips, exact ops, tests in a throwaway copy, preimage-checked merges | editor, workbench, hosted agents and editors, AI edits with an undo, docking other IDEs |
| code | `terminal/`, `backend/`, `src/` | `src-rust/` (its own Rust workspace), `claude/` |
| runs as | `macrocoder` | `macrobuilder` (`macrocoder-ide` and `macrocoder ide` still work) |

MacroCoder's unified binary still links MacroBuilder's workbench (`mc-workbench`), so `macrocoder ide` opens the
same IDE; MacroBuilder also builds on its own (`./macrobuilder`, which builds `src-rust` the first time).

## Built for Claude

- **Claude edits with its own tools, and MacroBuilder follows.** `api-p ide claude install` adds two Claude Code
  hooks (`claude/hooks/journal.py`, the project's `.claude/settings.json`; `--scope user` for every session).
  Before an Edit/Write/MultiEdit/NotebookEdit the file is kept aside; after it, the edit goes into MacroBuilder's
  journal with an undo record in MacroBuilder's own format. The IDE opens each edit at its lines, marked as that
  Claude session's (`claude:35def25c`), and `macrobuilder undo ID` or `Ctrl-\ u` takes it back (refused when the file
  changed since). Standard library only, a few milliseconds a call, never in Claude's way (any problem: skipped).
  `api-p ide claude status|remove` show and take them out.
- **History and undo with no build:** `api-p ide claude history [FILE] [claude:SESSION8]`, `show ID` (the diff
  from before the edit to now), `undo ID` and `rollback claude:SESSION8 [--dry-run]` (a whole session's edits, newest
  first, stopping at the first one someone built on) read and write the same journal and undo records, with the
  same file locks, as `macrobuilder history|undo`.
- **Build Bundles (`api-p ide bundle`):** named steps of MacroBuilder vim edits (real Vim, headless, no Rust build)
  and CLILinker commands, with `{param}` slots, all or none, every edit journaled with an undo. `bundle link NAME`
  makes it the CLILinker command `bb-NAME` (`cl bb-NAME --run --set file=…`), so Claude, Codex or any model runs
  it; `bundle from-cl REF NAME` takes a CLILinker command in as a step. Stored in
  `~/.local/share/macrobuilder/build-bundles/` (`BUILD_BUNDLES_DIR`); code: `backend/.../build_bundles.py`.
- **An add-on, not a home for the code (`mb` = `macrobuilder attach|import|export|detach|overlay|at|suggest|keys`):**
  `mb attach` puts the v-cli layer (one code per folder, file, structure, group: its CLI address and Vim keys) over
  the whole project, `mb import PATH::Name` over only what a task needs (Claude and programmers side by side);
  `mb export` / `mb detach` take it away and never touch the code. Nothing is edited by hand: suggestions (edit or
  prompt) are agreed (applied through vim, hash-checked, undoable) or nayed with a reason. `bb` / `buildb` run Build
  Bundles, which can run other bundles as layers.
- **Ruled by its agents, not by the user (2026-12-03).** The code editor *is* the suggestion box: a person edits a
  draft and suggests it (`mb suggest edit|prompt|file`, `--attach FILE` carries up to 8 code files along); only an
  AI agent (Claude Code, Codex … detected by their own environment markers, never by `--by`) agrees or says nay.
  This is the split from VS Code and Atom: no manual edits at all. An edit keeps the file as posted and its proposal, so when an agent
  changed the file meanwhile `agree` merges it three ways (`git merge-file`) and applies only a clean merge;
  `mb suggest next` is the reviewing agent's queue.
- **The desktop suggestion editor (`macrobuilder desktop`, `desktop/`):** a Tauri shell with a FRust-style
  Rust→WebAssembly UI (`desktop/ui`, plain `cdylib`, no bindgen): open a file, edit the draft, see the live line and
  word diff (computed in the WASM), suggest. The shell only reads files inside the project and posts through `mb`;
  it has no write, agree or nay command and strips agent markers, so it is always a person's. Built by
  `desktop/scripts/build.py` into `~/.cache/mb-desktop-target` (its own small workspaces: the IDE and the engine
  never rebuild for it).
- **Version control, conflicts, find and replace (Rust: `mc-host/src/vcs.rs`, `search.rs`):** `mb git
  status|diff|stage|unstage|commit|log|blame|branch|switch|stash|conflicts|resolve`, `mb find`, `mb replace`.
  Conflict resolution and replace land through vim (journaled, undoable). Rebuilt from the Architect's map of an
  editor's git and search features (`~/Downloads/Architect-VSCode-1.109-*.md`; MIT upstream). No push/reset/force.
- **A hosted Claude Code gets its own guide.** Sharing the guide (`Ctrl-\`) with Claude Code tells it to keep its
  own tools; vim (`macrobuilder vim --batch`) is for what vim does better: one change across many files, all or
  none, one undo id. Every other agent edits through vim, as before.
- **MCP tools named for it:** `mb_view`, `mb_vim_edit`, `mb_vim_batch`, `mb_undo` (the `mide_*` names stay).
- **A skill:** `claude/skills/macrobuilder/SKILL.md` (`/macrobuilder`).

## Docking other IDEs

MacroBuilder also docks any IDE into APIPlanner and puts APIPlanner's MCP server into every IDE that speaks MCP, so
flows, maps, boards and the rest are available inside the IDE.

## Vibe coding: the AIs write the code, with vim

MacroBuilder is first a vibe-coding IDE. The person steers; the AIs edit the code, and they edit
it with vim: normal-mode keys and Ex commands, a language every model already knows, which says
what changes (`ciw`, `dap`, `:%s/a/b/g`) instead of retyping files.

```
macrobuilder ai-guide                         # what an AI reads once
macrobuilder view FILE --line 40              # numbered lines + the file's hash
macrobuilder vim FILE --expect HASH --normal '40Gciwcount<Esc>' --ex '%s/\<sum\>/acc/g'
macrobuilder vim FILE --append 12 -  < new_function.rs
macrobuilder vim FILE --change 5-9 'fn a() {}'   # lines replaced; --steps FILE|- for JSON steps
```

Real Vim (or Neovim) runs headless on a copy of the file, so every motion, text object, register,
count and Ex command means exactly what it means in vim (no user config, no auto-indent: the same
steps give the same result everywhere). The copy replaces the file atomically, only when every step
worked; `--expect` refuses an edit when the file changed since the AI read it; the JSON answer has
the changed lines numbered and the next hash. Every edit goes into a journal
(`~/.local/state/macrocoder-ide/ai-edits.jsonl`) and MacroBuilder follows it live: the file opens
at the changed lines, marked in that agent's color, and the output panel says who changed what.

`--create` makes a new file (and its folders); `--batch FILE|-` edits several files as one change
(all land or none); every change answers with an undo id (`macrobuilder undo ID`, refused when
the files changed since; the person undoes the AIs' last edit with `Ctrl-\\ u`); `view --find TEXT`
lists matching lines. Keys start at line 1, column 1, and recorded macros (`qa…q@a`), visual mode,
registers, marks and `.` work as in vim (tested against real Vim, technique by technique).

**When something goes wrong, nothing is written, and the answer says which step and why.** A search
or motion that finds nothing stops the edit there (vim would otherwise skip it and run the next keys
in the wrong place); a misspelled key name (`<Ecs>`) is refused with the right one; append/change
need the hash of the view their line numbers came from. `warnings` flag edits that landed but look
wrong: brackets that no longer balance the way they did, a JSON file that stopped parsing, steps that
changed nothing. `--check CMD` runs tests, a build or a linter right after the edit and undoes it when
that fails, with the last lines of its output: "it compiles" or "here is what broke", in one call.
`outline FILE` lists where things are defined (numbered), `history` the latest AI edits with undo ids.

Over APIPlanner's MCP server the same is `mide_view` (with `find`/`outline`), `mide_vim_edit` and
`mide_vim_batch` (with `check: test|build|lint`, the project's own commands) and `mide_undo` (with
`history`); approved code folders only; also in Active Mode's flow tools.

## Send-ups: IDEs sent up to the cloud to build

One or several IDEs go up to one or several Hetzner servers and work on one or several features (or
the project itself), round after round, each on its own branch, all of them editing through vim.

* **An agent is obligatory** in every slot: Claude Code, Codex, OpenCode or `auto`. A slot without one
  is a *box* with a reason in words (`"test: why"`, also build, review, doctor).
* **MacroBuilder, when sent up, is always the orchestrator**: one per server orchestrates every slot
  there (MacroCoder's `code.orchestrate`), keeps agents off each other's files, and every edit goes
  through its vim engine (locked per file, atomic across files, journaled, undoable). With `--no-mide`
  each slot is its own mission and APIPlanner coordinates them through their cards.
* **APIPlanner says what is necessary for what**: each slot's mission carries its work, its branch,
  who shares the server, how to edit with vim, the project's own test/build/lint commands, the
  definition of done (DONE / BLOCKED each round), and the credentials it needs, by name only.
* **Mission tasks**: planned through MCP with a board, every slot gets a card its agent claims.

```
api-p ide sendup plan --project "MacroCrawler Website" --feature "…" --feature "… @codex" \
                      --feature "test: why no agent" --coder claude-code --servers 2 --max-hours 3
api-p ide sendup send su_… --approve     # a person: servers are created and paid for
api-p ide sendup status su_… · stop su_… · pull su_…   # pull fetches every slot's branch home
```

`plan` creates nothing and prices the servers (Hetzner's list, through the hetzner-cloud
connection). `send` builds the send-up image once per server (the platform image plus git, Vim and
the agent CLIs) and starts the missions through `cloud_missions` (scanned module, locked-down
containers, limits). `pull` fetches the branches into the project as `sendup-<id>/<slot>` without
touching the working tree; servers are destroyed by a person after it (`api-p hosting destroy`).

## Other IDEs inside MacroBuilder

Any number of terminal IDEs run inside MacroBuilder, each in its own pseudo-terminal pane (crate
`mc-host`): editors (Neovim, Vim, Helix, Kakoune, Micro, Emacs, nano), coding agents (Claude Code,
Codex CLI, OpenCode, Gemini CLI, Aider), lazygit, a shell. Editors open the file being edited at the
cursor's line (it is saved first, and reloaded when they're done); agents open the project. Graphical
IDEs (VS Code, Cursor, Windsurf, Kiro, Zed) can't draw inside a terminal: "Open in …" opens the same
file at the same line in them.

| Keys | |
|---|---|
| `Ctrl-\` | show the hosted IDEs and give them the keyboard (a shell when none runs) |
| `Ctrl-\` then `n` / `Esc` | back to MacroBuilder |
| `Ctrl-\` then `]` `[` `1`–`9` | next, previous, that one |
| `Ctrl-\` then `t` | tabs or tiled side by side |
| `Ctrl-\` then `v` | vibe split on/off: the code the AIs edit on the left, the agents on the right |
| `Ctrl-\` then `g` | paste the vim-editing guide into the agent's input (you send it) |
| `Ctrl-\` then `x` / `p` / `q` | close it · command palette · quit |
| `Ctrl-Alt-v` | Neovim (or Vim) inside, on this file at this line |

Every other key goes to the hosted program exactly as a terminal sends it (application cursor keys,
Alt as Esc, function keys, bracketed paste). The host answers the questions programs ask their
terminal at startup (device attributes, cursor position, colors), keeps 2000 lines of scrollback,
and closing a pane ends every process its program started. The palette has "Host: …" and
"Open in …" for each program installed here.

```
macrobuilder --host claude-code src/     # start with an agent hosted
macrobuilder hosts [--json]             # what can run inside, what opens in its own window
macrobuilder selftest                   # PTY, typing, reading, resizing, closing: JSON
api-p ide launch macrobuilder --host codex --project ~/code/app
api-p ide mide-hosts · api-p ide mide-selftest
```

Tests: `cargo test -p mc-host -p mc-workbench` (real shells, Vim and Helix in real PTYs; AI vim
edits), and `mc-workbench/tests/e2e_tmux.sh` drives the real program in tmux as a person would.

## IDEPlanner: Active Mode and Agent Mode

MacroBuilder doesn't have to be on for IDEPlanner. Each owner (within what a white-label owner offers) decides:

- **Off**, unless an IDE is installed and IDEPlanner may engage itself (`api-p ide policy auto`, the
  default): then it is partly engaged, and the first IDE dropped in or installed switches Active Mode on.
- **Active Mode** (`api-p ide mode active`): drop an IDE into a view; it docks and gets the flows and maps
  over MCP (`api-p mcp --tools flows`). No agents, no MacroBuilder needed.
- **Agent Mode** (`api-p ide mode agent`): flows and agents connected; a docked IDE gets every APIPlanner
  tool. MacroBuilder optional.

A white-label owner narrows the modes in its module settings (`"ide-planner": {"enabled": true, "modes":
["active"]}`); the IDEPlanner section (`/ide-planner`) shows wherever a mode is offered.

## Installing IDEs

Each IDE installs from its official installer or its GitHub releases into APIPlanner's own folder (no
root), with a launcher in `~/.local/bin` when that name is free; published checksums are verified.

| IDE | Official installer | GitHub |
|---|---|---|
| VS Code | Microsoft's tarball | VSCodium's releases |
| Cursor | Cursor's AppImage | — |
| Windsurf | Windsurf's tarball (sha256) | — |
| Zed | zed.dev/install.sh | Zed's releases |
| JetBrains | JetBrains Toolbox (sha256) | — |
| OpenCode | opencode.ai/install (~/.opencode/bin) | OpenCode's releases |

`api-p ide install-flow IDE` saves the install as an APIPlanner flow to review, change and run; an AI
writes one for any other IDE (`--url … --kind tar|appimage|script --binary NAME`). Installed IDEs show on
the rail at the right of every view: one click opens (or switches to) one and docks it.

## Docking

Drag a program's window (Cursor, VS Code, a terminal, anything) over an APIPlanner view: a blue square
shows around the view. Let go and the window docks on the right side of the view; it follows the browser
when it moves or resizes. Drag it away to undock (or press Undock).

- A program that speaks MCP (Cursor, VS Code, Windsurf, Claude Desktop, Zed, OpenCode) gets APIPlanner's MCP
  server added to its own MCP settings when it docks: the flows and maps are synced into it.
- A program without MCP still docks, like a browser window.
- A terminal program (OpenCode, MacroBuilder) opens in a terminal window in the project folder, and
  that window docks.
- A link or web app dragged from a browser docks as a browser window inside the page.

How: a web page can't take in another program's window, so the local runtime does the docking
(`backend/src/apiplanner_api/ide_planner.py`). The page reports where its view and dock panel are on the
screen; a watcher sees a window being moved over the view (`wmctrl`, `xdotool`) and, on release, places
it over the dock panel, kept above the browser. This needs X11 (Linux). On Wayland, macOS and Windows,
links and web apps dock; program windows would need a desktop shell around APIPlanner.

## Commands

```
api-p ide status
api-p ide mode off|active|agent
api-p ide policy auto|manual|off
api-p ide on | off             # MacroBuilder (optional)
api-p ide ides                 # installed IDEs, how they install, MCP, synced
api-p ide install cursor [--source installer|github]
api-p ide install-flow vscode  # the install as an APIPlanner flow
api-p ide uninstall cursor
api-p ide sync cursor          # APIPlanner's MCP server into one IDE
api-p ide sync-all             # into every installed IDE that speaks MCP
api-p ide windows              # program windows on this screen
api-p ide dock 0x05a0000b      # dock a window (or a link: api-p ide dock https://…)
api-p ide undock
api-p ide launch cursor --project ~/code/app   # start (or switch to) an IDE and dock it
```

HTTP: `/v1/ide-planner` (owner for changes; local installs only).
