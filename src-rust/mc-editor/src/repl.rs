//! mc-editor::repl — Eval REPL for quick code execution

use std::collections::HashMap;

/// A REPL session for evaluating expressions.
pub struct ReplSession {
    history: Vec<ReplEntry>,
    variables: HashMap<String, String>,
    lang: ReplLang,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplLang {
    Rust,
    Python,
    JavaScript,
    Shell,
}

impl ReplLang {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Python => "Python",
            Self::JavaScript => "JavaScript",
            Self::Shell => "Shell",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ReplEntry {
    pub input: String,
    pub output: String,
    pub error: Option<String>,
    pub lang: ReplLang,
}

impl ReplSession {
    pub fn new(lang: ReplLang) -> Self {
        Self {
            history: Vec::new(),
            variables: HashMap::new(),
            lang,
        }
    }

    pub fn eval(&mut self, input: &str) -> ReplEntry {
        let output = self.execute(input);
        let entry = ReplEntry {
            input: input.to_string(),
            output: output.0,
            error: output.1,
            lang: self.lang,
        };
        self.history.push(entry.clone());
        entry
    }

    fn execute(&mut self, input: &str) -> (String, Option<String>) {
        let input = input.trim();

        // Handle variable assignment
        if let Some(eq_pos) = input.find('=') {
            let var_name = input[..eq_pos].trim().to_string();
            let var_value = input[eq_pos + 1..].trim().to_string();
            if !var_name.is_empty() && var_name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                let display = format!("{} = {}", var_name, var_value);
                self.variables.insert(var_name, var_value);
                return (display, None);
            }
        }

        // Handle print/println
        if input.starts_with("print") || input.starts_with("println") {
            let content = input
                .strip_prefix("print")
                .and_then(|s| s.strip_prefix("ln"))
                .and_then(|s| s.strip_prefix('('))
                .and_then(|s| s.strip_suffix(')'))
                .map(|s| s.trim())
                .unwrap_or("");

            let resolved = self.resolve_vars(content);
            return (resolved, None);
        }

        // Handle let bindings
        if let Some(rest) = input.strip_prefix("let ") {
            if let Some(eq_pos) = rest.find('=') {
                let var_name = rest[..eq_pos].trim().trim_start_matches("mut ").to_string();
                let var_value = rest[eq_pos + 1..].trim().to_string();
                if !var_name.is_empty() {
                    let display = format!("{} = {}", var_name, var_value);
                    self.variables.insert(var_name, var_value);
                    return (display, None);
                }
            }
        }

        // Handle expressions with variables
        let resolved = self.resolve_vars(input);
        (format!("=> {}", resolved), None)
    }

    fn resolve_vars(&self, input: &str) -> String {
        let mut result = input.to_string();
        for (name, value) in &self.variables {
            result = result.replace(name, value);
        }
        result
    }

    pub fn history(&self) -> &[ReplEntry] {
        &self.history
    }

    pub fn clear(&mut self) {
        self.history.clear();
        self.variables.clear();
    }

    pub fn variables(&self) -> &HashMap<String, String> {
        &self.variables
    }

    pub fn set_variable(&mut self, name: &str, value: &str) {
        self.variables.insert(name.to_string(), value.to_string());
    }

    pub fn get_variable(&self, name: &str) -> Option<&str> {
        self.variables.get(name).map(|s| s.as_str())
    }
}

impl Default for ReplSession {
    fn default() -> Self {
        Self::new(ReplLang::Rust)
    }
}
