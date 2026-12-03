//! mc-editor::snippets — VSCode-style snippet variables

use std::collections::HashMap;

/// Snippet variable resolver (VSCode-style).
pub struct SnippetVars {
    vars: HashMap<String, String>,
    time: std::time::SystemTime,
}

impl SnippetVars {
    pub fn new() -> Self {
        let mut vars = HashMap::new();
        vars.insert("RANDOM".to_string(), "0000".to_string());
        vars.insert("RANDOM_HEX".to_string(), "0000".to_string());
        vars.insert("CLIPBOARD".to_string(), "".to_string());
        vars.insert("CURRENT_YEAR".to_string(), current_year());
        vars.insert("CURRENT_DATE".to_string(), current_date());
        vars.insert("CURRENT_TIME".to_string(), current_time());
        vars.insert("CURRENT_DAY_SHORT".to_string(), current_day_short());
        vars.insert("CURRENT_MONTH_SHORT".to_string(), current_month_short());
        Self {
            vars,
            time: std::time::SystemTime::now(),
        }
    }

    pub fn set(&mut self, key: &str, value: &str) {
        self.vars.insert(key.to_string(), value.to_string());
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.vars.get(key).map(|s| s.as_str())
    }

    pub fn resolve(&self, text: &str) -> String {
        let mut result = text.to_string();
        for (key, value) in &self.vars {
            let pattern = format!("${}", key);
            result = result.replace(&pattern, value);
        }

        // TM_CURRENT_LINE
        result = result.replace("$TM_CURRENT_LINE", "$CURRENT_LINE");
        // TM_LINE_INDEX
        result = result.replace("$TM_LINE_INDEX", "0");
        // TM_FILENAME_BASE
        result.replace("$TM_FILENAME_BASE", "file")
    }

    pub fn update_time(&mut self) {
        let now = std::time::SystemTime::now();
        if now
            .duration_since(self.time)
            .map(|d| d.as_secs() > 60)
            .unwrap_or(false)
        {
            self.set("CURRENT_YEAR", &current_year());
            self.set("CURRENT_DATE", &current_date());
            self.set("CURRENT_TIME", &current_time());
            self.time = now;
        }
    }
}

impl Default for SnippetVars {
    fn default() -> Self {
        Self::new()
    }
}

fn current_year() -> String {
    format!(
        "{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
            .unwrap_or(0)
            / 31557600
            + 1970
    )
}

fn current_date() -> String {
    "2024-01-01".to_string()
}

fn current_time() -> String {
    "00:00:00".to_string()
}

fn current_day_short() -> String {
    "Mon".to_string()
}

fn current_month_short() -> String {
    "Jan".to_string()
}
