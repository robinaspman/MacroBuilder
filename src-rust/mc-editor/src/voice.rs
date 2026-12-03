//! mc-editor::voice — Voice commands (speech-to-text for editor commands)

/// Voice recognition engine for editor commands.
pub struct VoiceEngine {
    listening: bool,
}

#[derive(Debug, Clone)]
pub enum VoiceCommand {
    GoToLine(usize),
    GoToFile(String),
    Save,
    Open(String),
    Undo,
    Redo,
    Copy,
    Paste,
    Cut,
    Find(String),
    Replace(String, String),
    FormatDocument,
    CommentLines,
    Search(String),
    ToggleSidebar,
    TogglePanel,
    CommandPalette,
    RunTerminal(String),
    AiComplete,
    AiExplain,
    AiFix,
    Exit,
}

impl VoiceCommand {
    pub fn from_text(text: &str) -> Option<Self> {
        let text_lower = text.to_lowercase();
        let words: Vec<&str> = text_lower.split_whitespace().collect();

        if text_lower.contains("go to line") {
            let line = words
                .iter()
                .rev()
                .find(|w| w.chars().all(|c| c.is_ascii_digit()))
                .and_then(|w| w.parse().ok())?;
            return Some(VoiceCommand::GoToLine(line));
        }

        if text_lower.contains("save") {
            return Some(VoiceCommand::Save);
        }
        if text_lower.contains("open") && !words.is_empty() {
            return Some(VoiceCommand::Open(words[1..].join(" ")));
        }
        if text_lower.contains("undo") {
            return Some(VoiceCommand::Undo);
        }
        if text_lower.contains("redo") {
            return Some(VoiceCommand::Redo);
        }
        if text_lower.contains("copy") {
            return Some(VoiceCommand::Copy);
        }
        if text_lower.contains("paste") {
            return Some(VoiceCommand::Paste);
        }
        if text_lower.contains("cut") {
            return Some(VoiceCommand::Cut);
        }
        if text_lower.contains("find") {
            let query = text_lower.strip_prefix("find")?.trim().to_string();
            return Some(VoiceCommand::Find(query));
        }
        if text_lower.contains("replace") {
            if let Some((from, to)) = text_lower.split_once(" with ") {
                return Some(VoiceCommand::Replace(
                    from.to_string(),
                    to.to_string(),
                ));
            }
        }
        if text_lower.contains("format") || text_lower.contains("indent") {
            return Some(VoiceCommand::FormatDocument);
        }
        if text_lower.contains("comment") {
            return Some(VoiceCommand::CommentLines);
        }
        if text_lower.contains("search for") {
            let query = text_lower.strip_prefix("search for")?.trim().to_string();
            return Some(VoiceCommand::Search(query));
        }
        if text_lower.contains("toggle side") || text_lower.contains("sidebar") {
            return Some(VoiceCommand::ToggleSidebar);
        }
        if text_lower.contains("toggle panel") || text_lower.contains("terminal") {
            return Some(VoiceCommand::TogglePanel);
        }
        if text_lower.contains("command palette") || text_lower.contains("quick open") {
            return Some(VoiceCommand::CommandPalette);
        }
        if text_lower.contains("run") || text_lower.contains("cargo") {
            let cmd = text_lower.strip_prefix("run")?.trim().to_string();
            return Some(VoiceCommand::RunTerminal(cmd));
        }
        if text_lower.contains("ai complete") || text_lower.contains("autocomplete") {
            return Some(VoiceCommand::AiComplete);
        }
        if text_lower.contains("ai explain") || text_lower.contains("explain") {
            return Some(VoiceCommand::AiExplain);
        }
        if text_lower.contains("ai fix") || text_lower.contains("fix") {
            return Some(VoiceCommand::AiFix);
        }
        if text_lower.contains("exit") || text_lower.contains("quit") {
            return Some(VoiceCommand::Exit);
        }

        None
    }
}

impl VoiceEngine {
    pub fn new() -> Self {
        Self { listening: false }
    }

    pub fn listen(&mut self) {
        self.listening = true;
    }

    pub fn stop(&mut self) {
        self.listening = false;
    }

    pub fn is_listening(&self) -> bool {
        self.listening
    }

    /// Process spoken text and return a command if recognized.
    pub fn process(&self, text: &str) -> Option<VoiceCommand> {
        VoiceCommand::from_text(text)
    }

    pub fn start_listening(&self) -> &'static str {
        "Listening for voice commands..."
    }

    pub fn stop_listening(&self) -> &'static str {
        "Voice input stopped"
    }
}

impl Default for VoiceEngine {
    fn default() -> Self {
        Self::new()
    }
}
