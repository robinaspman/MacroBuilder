//! Concept overlay bridge for MacroBuilder.
//!
//! This module is intentionally small and dependency-light. It mirrors the
//! backend `MissionConceptEnvelope` shape enough for the IDE to render useful
//! decorations, diagnostics, status badges, and panels without importing the
//! whole MacroCoder backend.
//!
//! Security rules:
//! - Strings are bounded and control characters are stripped before display.
//! - Secret-looking values are redacted before diagnostics/tooltips are created.
//! - Critical/high risk envelopes always surface an approval diagnostic.

use serde::{Deserialize, Serialize};

const MAX_TEXT: usize = 8_192;
const MAX_LABEL: usize = 160;
const MAX_ITEMS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdeConceptRisk {
    Info,
    Low,
    Medium,
    High,
    Critical,
}

impl IdeConceptRisk {
    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "critical" => Self::Critical,
            "high" => Self::High,
            "medium" => Self::Medium,
            "low" => Self::Low,
            _ => Self::Info,
        }
    }

    pub fn severity(self) -> ConceptDiagnosticSeverity {
        match self {
            Self::Critical => ConceptDiagnosticSeverity::Error,
            Self::High => ConceptDiagnosticSeverity::Warning,
            Self::Medium => ConceptDiagnosticSeverity::Information,
            Self::Low | Self::Info => ConceptDiagnosticSeverity::Hint,
        }
    }

    pub fn requires_attention(self) -> bool {
        matches!(self, Self::High | Self::Critical)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConceptDiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeSpan {
    pub file: Option<String>,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeConceptDecoration {
    pub label: String,
    pub color_hint: String,
    pub tooltip: String,
    pub risk: IdeConceptRisk,
    pub span: Option<IdeSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptDiagnostic {
    pub code: String,
    pub severity: ConceptDiagnosticSeverity,
    pub message: String,
    pub source: String,
    pub span: Option<IdeSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptStatusBadge {
    pub title: String,
    pub detail: String,
    pub risk: IdeConceptRisk,
    pub approval_required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptPanelSection {
    pub title: String,
    pub lines: Vec<String>,
    pub risk: IdeConceptRisk,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptOverlayView {
    pub status: ConceptStatusBadge,
    pub decorations: Vec<IdeConceptDecoration>,
    pub diagnostics: Vec<ConceptDiagnostic>,
    pub panel_sections: Vec<ConceptPanelSection>,
    pub command_hints: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionConceptEnvelopeForIde {
    pub version: Option<String>,
    pub goal: String,
    pub primary_role: String,
    pub dominant_archetype: String,
    pub fractal_scope: String,
    #[serde(default)]
    pub city_zones: Vec<String>,
    pub risk: String,
    #[serde(default)]
    pub approval_required: bool,
    #[serde(default)]
    pub recommended_agents: Vec<IdeAgentRecommendation>,
    #[serde(default)]
    pub recommended_model: Option<IdeModelRecommendation>,
    #[serde(default)]
    pub ide_decorations: Vec<IdeRawDecoration>,
    #[serde(default)]
    pub security_notes: Vec<String>,
    #[serde(default)]
    pub terminal_actions: Vec<IdeTerminalAction>,
    #[serde(default)]
    pub external_ai_safe_context: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeAgentRecommendation {
    pub role: String,
    pub reason: String,
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    #[serde(default)]
    pub read_only_first: bool,
    #[serde(default)]
    pub max_parallel: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeModelRecommendation {
    pub route: String,
    pub reason: String,
    #[serde(default)]
    pub allow_external_ai: bool,
    #[serde(default)]
    pub context_firewall_level: String,
    #[serde(default)]
    pub max_context_bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeRawDecoration {
    pub label: String,
    #[serde(default)]
    pub color_hint: String,
    pub tooltip: String,
    pub risk: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeTerminalAction {
    pub command_hint: String,
    pub reason: String,
    pub risk: String,
}

pub fn overlay_from_json(input: &str) -> anyhow::Result<ConceptOverlayView> {
    let bounded = clean(input, MAX_TEXT * 4);
    let envelope: MissionConceptEnvelopeForIde = serde_json::from_str(&bounded)?;
    Ok(overlay_from_envelope(&envelope))
}

pub fn overlay_from_envelope(envelope: &MissionConceptEnvelopeForIde) -> ConceptOverlayView {
    let risk = IdeConceptRisk::from_str_lossy(&envelope.risk);
    let approval_required = envelope.approval_required || risk.requires_attention();

    let mut decorations = Vec::new();
    for raw in envelope.ide_decorations.iter().take(MAX_ITEMS) {
        decorations.push(IdeConceptDecoration {
            label: clean(&raw.label, MAX_LABEL),
            color_hint: clean(&raw.color_hint, MAX_LABEL),
            tooltip: redact(&clean(&raw.tooltip, MAX_TEXT)),
            risk: IdeConceptRisk::from_str_lossy(&raw.risk),
            span: None,
        });
    }

    if decorations.is_empty() {
        decorations.push(IdeConceptDecoration {
            label: clean(&envelope.primary_role, MAX_LABEL),
            color_hint: color_for(risk).to_string(),
            tooltip: format!(
                "{} / {} / {}",
                clean(&envelope.primary_role, MAX_LABEL),
                clean(&envelope.dominant_archetype, MAX_LABEL),
                clean(&envelope.fractal_scope, MAX_LABEL)
            ),
            risk,
            span: None,
        });
    }

    let mut diagnostics = Vec::new();
    if approval_required {
        diagnostics.push(ConceptDiagnostic {
            code: "MC-CONCEPT-APPROVAL".to_string(),
            severity: risk.severity(),
            message: "Concept envelope requires approval before mutation/live execution".to_string(),
            source: "macrocoder-concept-runtime".to_string(),
            span: None,
        });
    }
    for note in envelope.security_notes.iter().take(MAX_ITEMS) {
        diagnostics.push(ConceptDiagnostic {
            code: "MC-CONCEPT-SECURITY".to_string(),
            severity: ConceptDiagnosticSeverity::Warning,
            message: redact(&clean(note, MAX_TEXT)),
            source: "macrocoder-security".to_string(),
            span: None,
        });
    }

    let mut panel_sections = vec![
        ConceptPanelSection {
            title: "Route".to_string(),
            risk,
            lines: vec![
                format!("Ruler: {}", clean(&envelope.primary_role, MAX_LABEL)),
                format!("Archetype: {}", clean(&envelope.dominant_archetype, MAX_LABEL)),
                format!("Fractal: {}", clean(&envelope.fractal_scope, MAX_LABEL)),
                format!("Code City: {}", envelope.city_zones.iter().take(12).map(|z| clean(z, MAX_LABEL)).collect::<Vec<_>>().join(", ")),
            ],
        },
        ConceptPanelSection {
            title: "Agents".to_string(),
            risk,
            lines: envelope
                .recommended_agents
                .iter()
                .take(12)
                .map(|a| format!("{} — {}", clean(&a.role, MAX_LABEL), redact(&clean(&a.reason, MAX_TEXT))))
                .collect(),
        },
    ];

    if let Some(model) = &envelope.recommended_model {
        panel_sections.push(ConceptPanelSection {
            title: "Model Route".to_string(),
            risk,
            lines: vec![
                format!("Route: {}", clean(&model.route, MAX_LABEL)),
                format!("Firewall: {}", clean(&model.context_firewall_level, MAX_LABEL)),
                format!("External AI allowed: {}", model.allow_external_ai),
                format!("Reason: {}", redact(&clean(&model.reason, MAX_TEXT))),
            ],
        });
    }

    let command_hints = envelope
        .terminal_actions
        .iter()
        .take(MAX_ITEMS)
        .map(|a| clean(&a.command_hint, MAX_LABEL))
        .collect();

    ConceptOverlayView {
        status: ConceptStatusBadge {
            title: format!("{} / {}", clean(&envelope.primary_role, 64), clean(&envelope.dominant_archetype, 64)),
            detail: format!("{} risk · {} scope", clean(&envelope.risk, 64), clean(&envelope.fractal_scope, 64)),
            risk,
            approval_required,
        },
        decorations,
        diagnostics,
        panel_sections,
        command_hints,
    }
}

fn color_for(risk: IdeConceptRisk) -> &'static str {
    match risk {
        IdeConceptRisk::Critical => "red",
        IdeConceptRisk::High => "orange",
        IdeConceptRisk::Medium => "yellow",
        IdeConceptRisk::Low => "blue",
        IdeConceptRisk::Info => "gray",
    }
}

fn clean(input: &str, max: usize) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        if out.len() >= max { break; }
        if ch == '\n' || ch == '\t' || !ch.is_control() { out.push(ch); }
    }
    out.trim().to_string()
}

fn redact(input: &str) -> String {
    let mut out = Vec::new();
    for token in input.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        let looks_secret = lower.contains("token")
            || lower.contains("secret")
            || lower.contains("password")
            || lower.starts_with("sk-")
            || lower.starts_with("ghp_")
            || lower.starts_with("xox")
            || token.len() > 48 && token.chars().any(|c| c.is_ascii_digit());
        out.push(if looks_secret { "[REDACTED]" } else { token });
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_risk_envelope_creates_approval_diagnostic() {
        let envelope = MissionConceptEnvelopeForIde {
            version: Some("test".into()),
            goal: "deploy server".into(),
            primary_role: "rook_pipeline".into(),
            dominant_archetype: "delta".into(),
            fractal_scope: "server".into(),
            city_zones: vec!["police".into(), "court".into()],
            risk: "high".into(),
            approval_required: false,
            recommended_agents: vec![],
            recommended_model: None,
            ide_decorations: vec![],
            security_notes: vec!["token sk-secret must not leak".into()],
            terminal_actions: vec![],
            external_ai_safe_context: None,
        };
        let overlay = overlay_from_envelope(&envelope);
        assert!(overlay.status.approval_required);
        assert!(overlay.diagnostics.iter().any(|d| d.code == "MC-CONCEPT-APPROVAL"));
        assert!(overlay.diagnostics.iter().any(|d| d.message.contains("[REDACTED]")));
    }
}
