//! macrobuilder (MacroBuilder, the IDE built for Claude; formerly macrocoder-ide) — Main entry point
//!
//! Thin wrapper around the shared IDE runtime.

fn main() -> anyhow::Result<()> {
    mc_workbench::run_ide_from_env()
}
