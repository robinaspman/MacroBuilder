//! Config system for mc-rpc (adapted from atom/src/config.js)
//!
//! Schema-driven configuration with scoped properties and reactive updates.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A configuration value with schema
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigValue {
    pub value: serde_json::Value,
    pub scope: Option<String>,
}

/// Config schema for a setting
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigSchema {
    pub type_: String,
    pub default: Option<serde_json::Value>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub enum_values: Option<Vec<serde_json::Value>>,
    pub description: Option<String>,
}

impl ConfigSchema {
    pub fn integer(default: i64) -> Self {
        Self {
            type_: "integer".into(),
            default: Some(serde_json::json!(default)),
            minimum: None,
            maximum: None,
            enum_values: None,
            description: None,
        }
    }

    pub fn string(default: &str) -> Self {
        Self {
            type_: "string".into(),
            default: Some(serde_json::json!(default)),
            minimum: None,
            maximum: None,
            enum_values: None,
            description: None,
        }
    }

    pub fn boolean(default: bool) -> Self {
        Self {
            type_: "boolean".into(),
            default: Some(serde_json::json!(default)),
            minimum: None,
            maximum: None,
            enum_values: None,
            description: None,
        }
    }

    pub fn array<T: Into<serde_json::Value>>(default: Vec<T>) -> Self {
        let values: Vec<serde_json::Value> = default.into_iter().map(|v| v.into()).collect();
        Self {
            type_: "array".into(),
            default: Some(serde_json::json!(values)),
            minimum: None,
            maximum: None,
            enum_values: None,
            description: None,
        }
    }

    pub fn with_description(mut self, desc: &str) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn with_minimum(mut self, min: f64) -> Self {
        self.minimum = Some(min);
        self
    }

    pub fn with_maximum(mut self, max: f64) -> Self {
        self.maximum = Some(max);
        self
    }

    pub fn with_enum(mut self, values: Vec<serde_json::Value>) -> Self {
        self.enum_values = Some(values);
        self
    }
}

/// Config change event
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigChange {
    pub key: String,
    pub old_value: Option<serde_json::Value>,
    pub new_value: Option<serde_json::Value>,
}

/// Config change callback type
pub type ConfigCallback = Box<dyn Fn(&ConfigChange) + Send + Sync>;

/// Configuration system with schema validation and reactive updates
pub struct Config {
    schemas: HashMap<String, ConfigSchema>,
    values: HashMap<String, serde_json::Value>,
    observers: HashMap<String, Vec<ConfigCallback>>,
}

impl Config {
    pub fn new() -> Self {
        Self {
            schemas: HashMap::new(),
            values: HashMap::new(),
            observers: HashMap::new(),
        }
    }

    /// Register a schema for a key
    pub fn set_schema(&mut self, key: &str, schema: ConfigSchema) {
        self.schemas.insert(key.into(), schema.clone());

        // Set default if not already set
        if let Some(default) = schema.default {
            if !self.values.contains_key(key) {
                self.values.insert(key.into(), default);
            }
        }
    }

    /// Get a value (with default from schema)
    pub fn get(&self, key: &str) -> Option<&serde_json::Value> {
        self.values.get(key)
    }

    /// Get a value with default fallback
    pub fn get_or(&self, key: &str, default: serde_json::Value) -> serde_json::Value {
        self.values.get(key).cloned().unwrap_or(default)
    }

    /// Set a value (with schema coercion)
    pub fn set(&mut self, key: &str, value: serde_json::Value) -> Result<(), String> {
        // Validate against schema if exists
        if let Some(schema) = self.schemas.get(key) {
            let coerced = self.coerce(value, schema)?;

            let old_value = self.values.get(key).cloned();
            self.values.insert(key.into(), coerced.clone());

            // Notify observers
            let change = ConfigChange {
                key: key.into(),
                old_value,
                new_value: Some(coerced),
            };
            self.notify_observers(key, &change);

            Ok(())
        } else {
            self.values.insert(key.into(), value);
            Ok(())
        }
    }

    /// Coerce value to the correct type based on schema
    fn coerce(
        &self,
        value: serde_json::Value,
        schema: &ConfigSchema,
    ) -> Result<serde_json::Value, String> {
        match schema.type_.as_str() {
            "integer" => match value {
                serde_json::Value::Number(n) => Ok(serde_json::json!(n.as_i64().unwrap_or(0))),
                serde_json::Value::String(s) => s
                    .parse::<i64>()
                    .map(|i| serde_json::json!(i))
                    .map_err(|e| e.to_string()),
                _ => Ok(serde_json::json!(0)),
            },
            "boolean" => match value {
                serde_json::Value::Bool(b) => Ok(serde_json::json!(b)),
                serde_json::Value::String(s) => Ok(serde_json::json!(s == "true")),
                _ => Ok(serde_json::json!(false)),
            },
            "string" => Ok(serde_json::json!(value.as_str().unwrap_or(""))),
            "array" | "object" => Ok(value),
            _ => Ok(value),
        }
    }

    /// Observe changes to a key
    pub fn observe(&mut self, key: &str, callback: ConfigCallback) {
        self.observers
            .entry(key.into())
            .or_default()
            .push(callback);
    }

    fn notify_observers(&self, key: &str, change: &ConfigChange) {
        if let Some(callbacks) = self.observers.get(key) {
            for callback in callbacks {
                callback(change);
            }
        }
    }

    /// Get all keys with their values
    pub fn all(&self) -> &HashMap<String, serde_json::Value> {
        &self.values
    }

    /// Check if a key exists
    pub fn has(&self, key: &str) -> bool {
        self.values.contains_key(key) || self.schemas.contains_key(key)
    }

    /// Delete a key
    pub fn delete(&mut self, key: &str) -> Option<serde_json::Value> {
        self.schemas.remove(key);
        self.values.remove(key)
    }

    /// Register standard editor settings
    pub fn register_defaults(&mut self) {
        self.set_schema(
            "editor.fontSize",
            ConfigSchema::integer(14)
                .with_description("Editor font size")
                .with_minimum(1.0),
        );
        self.set_schema(
            "editor.fontFamily",
            ConfigSchema::string("monospace").with_description("Editor font family"),
        );
        self.set_schema(
            "editor.tabSize",
            ConfigSchema::integer(4)
                .with_description("Number of spaces per tab")
                .with_minimum(1.0),
        );
        self.set_schema(
            "editor.insertSpaces",
            ConfigSchema::boolean(true).with_description("Insert spaces instead of tabs"),
        );
        self.set_schema(
            "editor.lineNumbers",
            ConfigSchema::boolean(true).with_description("Show line numbers"),
        );
        self.set_schema(
            "editor.wordWrap",
            ConfigSchema::boolean(false).with_description("Enable word wrap"),
        );
        self.set_schema(
            "editor.autoIndent",
            ConfigSchema::boolean(true).with_description("Auto indent on new lines"),
        );

        self.set_schema(
            "ui.theme",
            ConfigSchema::string("dark").with_description("UI theme"),
        );
        self.set_schema(
            "ui.showSidebar",
            ConfigSchema::boolean(true).with_description("Show sidebar"),
        );
        self.set_schema(
            "ui.showStatusbar",
            ConfigSchema::boolean(true).with_description("Show status bar"),
        );
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_config_schema()  -> Result<(), Box<dyn std::error::Error>> {
        let schema = ConfigSchema::integer(4)
            .with_minimum(1.0)
            .with_description("Tab size");
        assert_eq!(schema.type_, "integer");
    
        Ok(())}

    #[test]
    fn test_config_set_get()  -> Result<(), Box<dyn std::error::Error>> {
        let mut config = Config::new();
        config.set("test", serde_json::json!("value"))?;
        assert_eq!(config.get("test"), Some(&serde_json::json!("value")));
    
        Ok(())}

    #[test]
    fn test_config_coercion()  -> Result<(), Box<dyn std::error::Error>> {
        let mut config = Config::new();
        config.set_schema("num", ConfigSchema::integer(0));
        config.set("num", serde_json::json!("42"))?;
        assert_eq!(config.get("num"), Some(&serde_json::json!(42)));
    
        Ok(())}

    #[test]
    fn test_config_observer()  -> Result<(), Box<dyn std::error::Error>> {
        let mut config = Config::new();
        let called = std::sync::Arc::new(std::sync::Mutex::new(false));
        let called_clone = called.clone();

        config.observe(
            "test",
            Box::new(move |_| {
                *called_clone.lock().map_err(|_| "mutex poisoned")? = true;
            }),
        );

        config.set("test", serde_json::json!("value"))?;
        assert!(*called.lock().map_err(|_| "mutex poisoned")?);
    
        Ok(())}
}
