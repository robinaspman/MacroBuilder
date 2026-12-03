//! Workbench-facing concept panel adapter.
//!
//! It consumes the backend/terminal concept envelope JSON through `mc-editor`'s
//! overlay bridge and turns it into sidebar/panel/statusbar-friendly data.

use mc_editor::concept_overlay::{overlay_from_json, ConceptDiagnosticSeverity, ConceptOverlayView};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchConceptPanel {
    pub status_title: String,
    pub status_detail: String,
    pub needs_approval: bool,
    pub severity: String,
    pub sidebar_rows: Vec<String>,
    pub problem_rows: Vec<String>,
    pub command_hints: Vec<String>,
}

pub fn concept_panel_from_json(input: &str) -> anyhow::Result<WorkbenchConceptPanel> {
    let overlay = overlay_from_json(input)?;
    Ok(panel_from_overlay(&overlay))
}

pub fn panel_from_overlay(overlay: &ConceptOverlayView) -> WorkbenchConceptPanel {
    let mut sidebar_rows = Vec::new();
    for section in overlay.panel_sections.iter().take(16) {
        sidebar_rows.push(format!("## {}", section.title));
        for line in section.lines.iter().take(12) {
            sidebar_rows.push(line.clone());
        }
    }

    let problem_rows = overlay
        .diagnostics
        .iter()
        .take(64)
        .map(|d| format!("{:?}: {}", d.severity, d.message))
        .collect::<Vec<_>>();

    let severity = overlay
        .diagnostics
        .iter()
        .map(|d| d.severity)
        .fold(ConceptDiagnosticSeverity::Hint, max_severity);

    WorkbenchConceptPanel {
        status_title: overlay.status.title.clone(),
        status_detail: overlay.status.detail.clone(),
        needs_approval: overlay.status.approval_required,
        severity: format!("{:?}", severity),
        sidebar_rows,
        problem_rows,
        command_hints: overlay.command_hints.clone(),
    }
}

fn max_severity(a: ConceptDiagnosticSeverity, b: ConceptDiagnosticSeverity) -> ConceptDiagnosticSeverity {
    use ConceptDiagnosticSeverity::*;
    match (a, b) {
        (Error, _) | (_, Error) => Error,
        (Warning, _) | (_, Warning) => Warning,
        (Information, _) | (_, Information) => Information,
        _ => Hint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_surfaces_approval()  -> Result<(), Box<dyn std::error::Error>> {
        let json = r#"{
            "goal":"deploy MacroCoder",
            "primaryRole":"rook_pipeline",
            "dominantArchetype":"delta",
            "fractalScope":"server",
            "cityZones":["police","court"],
            "risk":"high",
            "approvalRequired":true,
            "securityNotes":["requires approval"]
        }"#;
        let panel = concept_panel_from_json(json)?;
        assert!(panel.needs_approval);
        assert!(panel.problem_rows.iter().any(|r| r.contains("requires approval")));
    
        Ok(())}
}
