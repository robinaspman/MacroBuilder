# Helix & Lapce Research for MacroCoder IDE

## Sources

- **Helix** (MPL-2.0): 103K lines, 12 crates
- **Lapce** (Apache-2.0): 68K lines, 4 crates

## What's Been Integrated

### From Helix → mc-editor

- `transaction.rs` — ChangeSet + Transaction (composable edits, undo-friendly)
- `selection.rs` — Multi-cursor selections
- `movement.rs` — Cursor movement primitives
- `textobject.rs` — Structural text objects (word, function, block)
- `history.rs` — Undo/redo tree

### From Lapce → mc-rpc/mc-terminal/mc-proxy

- **mc-rpc**: RPC protocol + types (TerminalProfile, BufferId, FileNodeItem, DAP types) ✅
- **mc-terminal**: Simplified PTY-based terminal emulator ✅
- **mc-proxy**: Enhanced proxy with file ops, LSP, terminal, search

### From Atom → mc-rpc (NEW)

- **notification.rs**: Toast-style alerts (fatal, error, warning, info, success)
- **config.rs**: Schema-driven config with type coercion and reactive observers
- **disposable.rs**: Disposable pattern for subscription cleanup
- **Command Palette**: Fuzzy command search (concept from atom-select-list)

## Key Takeaways

### Text Editing (Helix)

- Transaction + ChangeSet = best programmatic edit API in Rust
- AI agents call `Transaction::change()` for edits

### Remote IDE (Lapce)

- Proxy on server, client anywhere — matches Hetzner use case
- alacritty_terminal embedded for terminal support
- Client-proxy split over JSON-RPC

### Config & Notifications (Atom)

- Schema-driven settings with type coercion
- Observable config changes (observe/onDidChange)
- Notification types: fatal, error, warning, info, success

### What to Extract

| From  | File                          | Target Crate | Status        |
| ----- | ----------------------------- | ------------ | ------------- |
| Helix | helix-core/src/transaction.rs | mc-editor    | ✅ Ported     |
| Helix | helix-core/src/selection.rs   | mc-editor    | ✅ Ported     |
| Lapce | lapce-rpc/                    | mc-rpc       | ✅ Ported     |
| Lapce | lapce-proxy/src/terminal.rs   | mc-terminal  | ✅ Simplified |
| Lapce | lapce-proxy/src/proxy.rs      | mc-proxy     | ✅ Expanded   |
| Atom  | src/notification.js           | mc-rpc       | ✅ Ported     |
| Atom  | src/config.js                 | mc-rpc       | ✅ Ported     |
| Atom  | event-kit                     | mc-rpc       | ✅ Ported     |

## Architecture Decision

- **mc-editor**: Helix-based text engine (TUI-compatible)
- **mc-proxy**: Lapce-style backend for remote operations
- **mc-rpc**: JSON-RPC between editor and proxy + Atom-style config/notifications
- **mc-terminal**: Simplified PTY-based terminal emulator
- **mc-workbench**: Editor UI components
