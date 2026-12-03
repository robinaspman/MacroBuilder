//! mc-commands — Command Registry (reimplemented from VS Code's command pattern)
//!
//! VS Code's ICommandRegistry is clean — ID → handler + metadata.
//! Your AI agents call commands by ID. The command registry is the API
//! surface between "what the agent wants to do" and "how the editor does it."

use anyhow::Result;
use serde_json::Value;
use std::collections::HashMap;

pub mod concept_commands;

// ─── Command Definition ────────────────────────────────────────────

pub struct Command {
    pub id: &'static str,
    pub handler: fn(&[Value]) -> Result<Value>,
    pub description: &'static str,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Command")
            .field("id", &self.id)
            .field("description", &self.description)
            .finish()
    }
}

// ─── Command Registry ──────────────────────────────────────────────

#[derive(Debug)]
pub struct CommandRegistry {
    commands: HashMap<String, Command>,
}

impl CommandRegistry {
    pub fn new() -> Self {
        Self {
            commands: HashMap::new(),
        }
    }

    pub fn register(&mut self, cmd: Command) {
        log::debug!("Registering command: {} — {}", cmd.id, cmd.description);
        self.commands.insert(cmd.id.to_string(), cmd);
    }

    pub fn execute(&self, id: &str, args: &[Value]) -> Result<Value> {
        match self.commands.get(id) {
            Some(cmd) => (cmd.handler)(args),
            None => Err(anyhow::anyhow!("Command not found: {}", id)),
        }
    }

    pub fn has(&self, id: &str) -> bool {
        self.commands.contains_key(id)
    }

    pub fn list(&self) -> Vec<(&str, &str)> {
        self.commands
            .values()
            .map(|c| (c.id, c.description))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}

impl Default for CommandRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// ─── Built-in Editor Commands ──────────────────────────────────────

/// Register the standard set of editor commands.
/// These map to Helix-style editing operations exposed as VS Code-style command IDs.
pub fn register_editor_commands(registry: &mut CommandRegistry) {
    registry.register(Command {
        id: "editor.action.formatDocument",
        handler: |_args| {
            // Placeholder — Phase 2 wires in mc-editor
            Ok(Value::String("format requested".into()))
        },
        description: "Format the current document",
    });

    registry.register(Command {
        id: "editor.action.commentLine",
        handler: |_args| Ok(Value::String("comment toggled".into())),
        description: "Toggle line comment",
    });

    registry.register(Command {
        id: "editor.action.goToDefinition",
        handler: |_args| Ok(Value::String("go to definition requested".into())),
        description: "Go to definition",
    });

    registry.register(Command {
        id: "editor.action.rename",
        handler: |_args| Ok(Value::String("rename requested".into())),
        description: "Rename symbol",
    });

    registry.register(Command {
        id: "editor.action.selectAll",
        handler: |_args| Ok(Value::String("select all".into())),
        description: "Select all text",
    });

    registry.register(Command {
        id: "editor.action.undo",
        handler: |_args| Ok(Value::String("undo".into())),
        description: "Undo last edit",
    });

    registry.register(Command {
        id: "editor.action.redo",
        handler: |_args| Ok(Value::String("redo".into())),
        description: "Redo last undone edit",
    });

    concept_commands::register_concept_commands(registry);
}

// ─── Tests ─────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_registry_create_and_execute()  -> Result<(), Box<dyn std::error::Error>> {
        let mut registry = CommandRegistry::new();

        registry.register(Command {
            id: "test.hello",
            handler: |args| {
                let name = args.first().and_then(|v| v.as_str()).unwrap_or("world");
                Ok(Value::String(format!("hello {}", name)))
            },
            description: "Say hello",
        });

        let result = registry
            .execute("test.hello", &[Value::String("agent".into())])?;
        assert_eq!(result, Value::String("hello agent".into()));
    
        Ok(())}

    #[test]
    fn test_registry_missing_command()  -> Result<(), Box<dyn std::error::Error>> {
        let registry = CommandRegistry::new();
        let result = registry.execute("nonexistent", &[]);
        assert!(result.is_err());
    
        Ok(())}

    #[test]
    fn test_registry_has_and_list()  -> Result<(), Box<dyn std::error::Error>> {
        let mut registry = CommandRegistry::new();
        register_editor_commands(&mut registry);

        assert!(registry.has("editor.action.formatDocument"));
        assert!(registry.has("editor.action.undo"));
        assert!(!registry.has("nonexistent.command"));

        let cmds = registry.list();
        assert!(cmds.len() >= 7);
    
        Ok(())}

    #[test]
    fn test_builtin_commands_execute()  -> Result<(), Box<dyn std::error::Error>> {
        let mut registry = CommandRegistry::new();
        register_editor_commands(&mut registry);

        let result = registry
            .execute("editor.action.formatDocument", &[])?;
        assert_eq!(result, Value::String("format requested".into()));

        let result = registry.execute("editor.action.undo", &[])?;
        assert_eq!(result, Value::String("undo".into()));
    
        Ok(())}
}
