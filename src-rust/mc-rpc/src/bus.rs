//! Typed cross-component bus for LEGACY_EXTERNAL_AGENT_WORKFLOW, LegacyExternalTerminal and MacroCoder IDE.

use serde::{Deserialize, Serialize};

/// Persona metadata attached to every bus event.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersonaEnvelope {
    pub agent_id: String,
    pub role: String,
    pub parent_id: Option<String>,
    pub tree_path: Vec<String>,
}

impl PersonaEnvelope {
    pub fn root(agent_id: impl Into<String>, role: impl Into<String>) -> Self {
        let agent_id = agent_id.into();
        Self {
            tree_path: vec![agent_id.clone()],
            agent_id,
            role: role.into(),
            parent_id: None,
        }
    }
}

impl Default for PersonaEnvelope {
    fn default() -> Self {
        Self::root("unknown", "agent")
    }
}

/// Typed bus event channels.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "channel", content = "payload", rename_all = "camelCase")]
pub enum BusEvent {
    LegacyExternalAgentWorkflowVoice {
        persona: PersonaEnvelope,
        transcript: String,
        session: Option<String>,
    },
    LegacyExternalTerminalPlan {
        persona: PersonaEnvelope,
        plan: String,
        context: Option<serde_json::Value>,
    },
    McEdit {
        persona: PersonaEnvelope,
        command: serde_json::Value,
        file: Option<String>,
    },
    McDiag {
        persona: PersonaEnvelope,
        severity: String,
        message: String,
        file: Option<String>,
        line: Option<u32>,
        character: Option<u32>,
    },
}

impl BusEvent {
    pub fn channel_name(&self) -> &'static str {
        match self {
            BusEvent::LegacyExternalAgentWorkflowVoice { .. } => "legacy_external_agent_workflowVoice",
            BusEvent::LegacyExternalTerminalPlan { .. } => "legacy_external_terminalPlan",
            BusEvent::McEdit { .. } => "mcEdit",
            BusEvent::McDiag { .. } => "mcDiag",
        }
    }

    pub fn persona(&self) -> &PersonaEnvelope {
        match self {
            BusEvent::LegacyExternalAgentWorkflowVoice { persona, .. }
            | BusEvent::LegacyExternalTerminalPlan { persona, .. }
            | BusEvent::McEdit { persona, .. }
            | BusEvent::McDiag { persona, .. } => persona,
        }
    }
}

/// Framed bus payload with lamport ordering.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BusFrame {
    pub lamport: u64,
    pub source: String,
    pub event: BusEvent,
}

#[cfg(test)]
mod tests {
    use super::{BusEvent, PersonaEnvelope};

    #[test]
    fn bus_event_helpers_expose_channel_and_persona() {
        let persona = PersonaEnvelope::root("agent-2", "reviewer");
        let event = BusEvent::McDiag {
            persona: persona.clone(),
            severity: "warning".to_string(),
            message: "unused var".to_string(),
            file: Some("src/main.rs".to_string()),
            line: Some(3),
            character: Some(9),
        };
        assert_eq!(event.channel_name(), "mcDiag");
        assert_eq!(event.persona(), &persona);
    }
}
