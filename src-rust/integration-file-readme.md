# MacroCoder IDE — Integration File Index

Every file in the MacroCoder IDE, what it does, and which editor it was built from.

---

## mc-services (VS Code DI)

| File                     | What                                                                                                      | Source                                             |
| ------------------------ | --------------------------------------------------------------------------------------------------------- | -------------------------------------------------- |
| `mc-services/src/lib.rs` | Service Registry, Service trait hierarchy (FileService, CommandService, LanguageService), MockFileService | VS Code `instantiation.ts`, `serviceCollection.ts` |

## mc-commands (VS Code Command Pattern)

| File                     | What                                                                | Source                |
| ------------------------ | ------------------------------------------------------------------- | --------------------- |
| `mc-commands/src/lib.rs` | CommandRegistry (ID → handler + metadata), built-in editor commands | VS Code `commands.ts` |

## mc-editor (Helix Core)

| File                           | What                                                                                 | Source                                                                 |
| ------------------------------ | ------------------------------------------------------------------------------------ | ---------------------------------------------------------------------- |
| `mc-editor/src/lib.rs`         | Module declarations + re-exports                                                     | — (original)                                                           |
| `mc-editor/src/buffer.rs`      | Ropey-backed document buffer with undo/redo, insert, delete, backspace               | Helix `helix-core` + ropey crate                                       |
| `mc-editor/src/transaction.rs` | Composable, invertible edit operations (ChangeSet, Operation, Transaction)           | Helix `helix-core/src/transaction.rs`                                  |
| `mc-editor/src/selection.rs`   | Multi-cursor selections (Range, Selection) with map-through-changes                  | Helix `helix-core/src/selection.rs`                                    |
| `mc-editor/src/history.rs`     | Undo/redo revision tree with parent tracking                                         | Helix `helix-core/src/history.rs`                                      |
| `mc-editor/src/movement.rs`    | Cursor movement primitives (horizontal, vertical, word, line, paragraph)             | Helix `helix-core/src/movement.rs`                                     |
| `mc-editor/src/textobject.rs`  | Structural text objects (word, paragraph, pair-surround)                             | Helix `helix-core/src/textobject.rs`                                   |
| `mc-editor/src/vim_api.rs`     | 4-level AgentEditCommand API (Transaction → Structural → Vim → EditorCommand)        | Helix `helix-term/src/commands.rs` (MappableCommand) + original design |
| `mc-editor/src/view.rs`        | View state (scroll position, JumpList, viewport tracking)                            | Helix `helix-view/src/view.rs`                                         |
| `mc-editor/src/tree.rs`        | Split view tree (horizontal/vertical splits, focus management)                       | Helix `helix-view/src/tree.rs`                                         |
| `mc-editor/src/keymap.rs`      | KeyTrieNode keymap system with mode bindings (Normal/Insert/Select), default keymaps | Helix `helix-term/src/keymap.rs`                                       |
| `mc-editor/src/registers.rs`   | Named registers (a-z), system clipboard (+/\*), black hole (\_), default register    | Helix `helix-view/src/register.rs`                                     |
| `mc-editor/src/gutter.rs`      | Line numbers (absolute/relative), diff marks, fold markers                           | Helix `helix-view/src/gutter.rs`                                       |
| `mc-editor/src/search.rs`      | Incremental regex search with forward/backward, match highlighting                   | Helix `helix-core/src/search.rs`                                       |
| `mc-editor/src/auto_pairs.rs`  | Auto-close () [] {} '' "" with skip-on-close, backspace-pair-delete                  | Helix `helix-core/src/auto_pairs.rs`                                   |
| `mc-editor/src/theme.rs`       | Named style system with 40+ theme keys, cursor/mode/diff/search styles               | Helix `helix-view/src/theme.rs`                                        |

## mc-lsp (Helix LSP)

| File                | What                                                                | Source                          |
| ------------------- | ------------------------------------------------------------------- | ------------------------------- |
| `mc-lsp/src/lib.rs` | LSP client, LspManager, diagnostics, completions, definition, hover | Helix `helix-lsp/src/client.rs` |

## mc-rpc (Lapce RPC)

| File                | What                                                         | Source                       |
| ------------------- | ------------------------------------------------------------ | ---------------------------- |
| `mc-rpc/src/lib.rs` | RpcMessage, RequestId, RpcError, RpcCounter, stdio_transport | Lapce `lapce-rpc/src/lib.rs` |

## mc-proxy (Lapce Proxy)

| File                  | What                                                                                                            | Source                              |
| --------------------- | --------------------------------------------------------------------------------------------------------------- | ----------------------------------- |
| `mc-proxy/src/lib.rs` | ProxyDispatcher (buffer management, file ops), ProxyClient (WebSocket), BufferId, TermId, ProxyRequest/Response | Lapce `lapce-proxy/src/dispatch.rs` |

## mc-agent-host (VS Code Extension Host)

| File                       | What                                                                                | Source                                 |
| -------------------------- | ----------------------------------------------------------------------------------- | -------------------------------------- |
| `mc-agent-host/src/lib.rs` | AgentHost (process isolation), AgentProcess (spawn/stop/crash/recover), AgentConfig | VS Code `extensionHostMain.ts` concept |

## mc-tui (Original)

| File                | What                                                             | Source                                                    |
| ------------------- | ---------------------------------------------------------------- | --------------------------------------------------------- |
| `mc-tui/src/lib.rs` | EditorView (visible lines, cursor position, scroll, status line) | Original, inspired by Helix `helix-term/src/ui/editor.rs` |

## mc-workbench (VS Code Workbench + Helix Integration)

| File                                     | What                                                                                                                      | Source                                                      |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| `mc-workbench/src/lib.rs`                | Module declarations                                                                                                       | —                                                           |
| `mc-workbench/src/layout.rs`             | WorkbenchLayout: 7-part VS Code layout + Helix components (registers, search, keymaps, theme, gutter, autopairs)          | VS Code `layout.ts`                                         |
| `mc-workbench/src/main.rs`               | Entry point: terminal setup, event loop, KeyTrie dispatch, insert-char with autopairs, search, registers, command palette | VS Code `workbench.ts` + Helix `main.rs`                    |
| `mc-workbench/src/parts/activity_bar.rs` | ActivityBar: Explorer/Search/Git/Agents icons                                                                             | VS Code `activitybar/part`                                  |
| `mc-workbench/src/parts/sidebar.rs`      | Sidebar: Explorer file list, Search, Git, Agents views                                                                    | VS Code `sidebar/part`                                      |
| `mc-workbench/src/parts/editor_area.rs`  | EditorArea: tab bar + buffer rendering with gutter, search highlights, cursor styles per mode                             | VS Code `editor/part` + Helix `helix-term/src/ui/editor.rs` |
| `mc-workbench/src/parts/panel.rs`        | Panel: Terminal, Output, Problems tabs                                                                                    | VS Code `panel/part`                                        |
| `mc-workbench/src/parts/statusbar.rs`    | StatusBar: mode indicator, cursor pos, encoding, language, search match count                                             | VS Code `statusbar/part` + Helix `statusline.rs`            |
| `mc-workbench/src/parts/quickinput.rs`   | QuickInput: Command Palette (Ctrl+P) + Search (Ctrl+/)                                                                    | VS Code `quickinput/service`                                |

---

## Summary by Source Editor

| Editor       | Lines Ported | What We Took                                                                                                                                                 |
| ------------ | ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **Helix**    | ~4,500 lines | Editing engine (buffer, transaction, selection, history, movement, textobject), keymap system, registers, gutter, search, autopairs, theme, view/tree splits |
| **VS Code**  | ~800 lines   | Service registry pattern, command registry pattern, workbench layout (7 parts), extension host concept for agent isolation                                   |
| **Lapce**    | ~300 lines   | RPC protocol (messages, errors, stdio transport), proxy dispatcher (buffer management, client-server split)                                                  |
| **Original** | ~2,500 lines | 4-level AgentEditCommand API, TUI rendering, workbench integration, wiring layer                                                                             |

## Dependency Crates (not copied, used as-is)

| Crate       | From            | Purpose                                        |
| ----------- | --------------- | ---------------------------------------------- |
| `ropey`     | Helix           | Text buffer (rope data structure)              |
| `crossterm` | Helix/Lapce     | Terminal I/O                                   |
| `ratatui`   | Original choice | TUI rendering (instead of Helix's tui-rs fork) |
| `smallvec`  | Helix           | Inline-allocated vectors for selections        |
| `regex`     | —               | Search engine regex support                    |

---

## New Integrations (Helix + Lapce + Atom)

### Created Files

#### mc-rpc crate (new modules)

| File                         | What                                                                           | Source                             |
| ---------------------------- | ------------------------------------------------------------------------------ | ---------------------------------- |
| `mc-rpc/src/terminal.rs`     | Terminal types (TermId, TerminalProfile)                                       | Lapce `lapce-rpc/src/terminal.rs`  |
| `mc-rpc/src/file.rs`         | File types (FileNodeItem, PathObject, LineCol)                                 | Lapce `lapce-rpc/src/file.rs`      |
| `mc-rpc/src/buffer.rs`       | Buffer types (BufferId)                                                        | Lapce `lapce-rpc/src/buffer.rs`    |
| `mc-rpc/src/dap.rs`          | DAP types (DapId, ThreadId, SourceBreakpoint, RunDebugConfig, Variable, Scope) | Lapce `lapce-rpc/src/dap_types.rs` |
| `mc-rpc/src/notification.rs` | Notification system (Notification, NotificationType, NotificationManager)      | Atom `src/notification.js`         |
| `mc-rpc/src/config.rs`       | Config system (Config, ConfigSchema, ConfigChange)                             | Atom `src/config.js`               |
| `mc-rpc/src/disposable.rs`   | Disposable pattern (Disposable, CompositeDisposable, CallbackDisposable)       | Atom `event-kit`                   |

#### mc-terminal crate (new)

| File                     | What                        | Source                              |
| ------------------------ | --------------------------- | ----------------------------------- |
| `mc-terminal/Cargo.toml` | Package definition          | —                                   |
| `mc-terminal/src/lib.rs` | PTY-based terminal emulator | Lapce `lapce-proxy/src/terminal.rs` |

#### Research

| File          | What                                          | Source |
| ------------- | --------------------------------------------- | ------ |
| `RESEARCH.md` | Architecture decisions and integration status | —      |

### Edited Files

#### Root workspace

| File                   | Change                                 | Source |
| ---------------------- | -------------------------------------- | ------ |
| `Cargo.toml`           | Added mc-terminal to workspace members | —      |
| `mc-editor/Cargo.toml` | Added regex dependency                 | —      |

#### mc-rpc crate

| File                | Change                              | Source |
| ------------------- | ----------------------------------- | ------ |
| `mc-rpc/Cargo.toml` | Added chrono dependency             | —      |
| `mc-rpc/src/lib.rs` | Added module exports and re-exports | —      |

#### mc-proxy crate

| File                  | Change                                                          | Source                           |
| --------------------- | --------------------------------------------------------------- | -------------------------------- |
| `mc-proxy/src/lib.rs` | Expanded ProxyRequest/ProxyResponse with Lapce-style operations | Lapce `lapce-proxy/src/proxy.rs` |

### New Capabilities Added

#### mc-rpc new features

- **Notifications**: fatal, error, warning, info, success with dismissable queue
- **Config**: Schema-driven settings with type coercion, observe callbacks, defaults (fontSize, tabSize, theme, etc.)
- **Disposable**: Resource cleanup pattern for subscriptions
- **Terminal**: TermId, TerminalProfile for terminal sessions
- **File**: FileNodeItem, PathObject, LineCol for file explorer
- **DAP**: Debug adapter protocol types for debugging

#### mc-proxy expanded operations

- **File ops**: ReadDir, CreateFile, CreateDirectory, RenamePath, TrashPath
- **LSP**: GetHover, GetReferences, GetCodeActions
- **Terminal**: TerminalWrite, TerminalResize
- **Search**: GlobalSearch with case_sensitive/whole_word/is_regex

### Updated Source Summary

| Editor        | Lines Added             | Key Contributions                                        |
| ------------- | ----------------------- | -------------------------------------------------------- |
| **Helix**     | ~0 (already integrated) | Transaction/ChangeSet editing engine                     |
| **Lapce**     | ~400 lines              | Proxy architecture, RPC types, terminal                  |
| **Atom**      | ~500 lines              | Config system, notifications, disposable pattern         |
| **New Total** | ~900 lines              | Terminal emulator, expanded proxy, config, notifications |
