// mc-workbench — VS Code-style workbench interface
//
// Layout (mirrors VS Code's Parts enum):
// ┌───────────────────────────────────────────────────────────────┐
// │ TitleBar (macOS: window controls)                             │
// ├────────┬──────────────────────────┬───────────────────────────┤
// │ Activity│ Sidebar                 │ EditorArea                │
// │  Bar    │  Explorer, Search,      │  Tab bar + Editor views   │
// │  ■■■    │  Git, Agents            │  Helix Buffer backend     │
// │  ■■■    │                         │                           │
// ├────────┴──────────────────────────┼───────────────────────────┤
// │ Command Palette (QuickInput)      │                           │
// ├───────────────────────────────────┴───────────────────────────┤
// │ Panel (Terminal, Output, Problems)                            │
// ├───────────────────────────────────────────────────────────────┤
// │ StatusBar                                                     │
// └───────────────────────────────────────────────────────────────┘

pub mod hosting;
pub mod ide_runtime;
pub mod v90_operational_panels;
pub mod layout;
pub mod parts;
pub mod concept_panel;
pub mod v80_panels;
pub mod project_memory;
pub mod safe_io;

pub use layout::{FocusedPart, WorkbenchLayout};

pub use concept_panel::{concept_panel_from_json, panel_from_overlay, WorkbenchConceptPanel};

pub use ide_runtime::{run_ide_from_env, run_ide_with_args};
