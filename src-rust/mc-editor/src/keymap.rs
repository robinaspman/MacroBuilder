//! mc-editor::keymap — Keymap system (ported from helix-term/src/keymap.rs)
//!
//! KeyTrieNode-based keymaps with mode support and chord sequences.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::HashMap;

/// A single key binding.
#[derive(Debug, Clone)]
pub struct KeyBinding {
    pub keys: Vec<KeyEvent>,
    pub command: String,
    pub description: String,
}

/// A key trie node — supports multi-key sequences like "gg", "ciw".
#[derive(Debug, Clone)]
pub struct KeyTrieNode {
    pub name: String,
    pub children: HashMap<KeyEvent, KeyTrie>,
    pub is_sticky: bool,
}

/// What a key maps to.
#[derive(Debug, Clone)]
pub enum KeyTrie {
    Command(String),
    Node(KeyTrieNode),
    Sequence(Vec<String>),
}

impl KeyTrieNode {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            children: HashMap::new(),
            is_sticky: false,
        }
    }

    pub fn insert(&mut self, key: KeyEvent, trie: KeyTrie) {
        self.children.insert(key, trie);
    }

    pub fn get(&self, key: &KeyEvent) -> Option<&KeyTrie> {
        self.children.get(key)
    }
}

/// Editor mode (Helix-style + Block).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Normal,
    Insert,
    Select,
    Block,
}

impl Mode {
    pub fn is_visual(&self) -> bool {
        matches!(self, Mode::Select | Mode::Block)
    }
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Mode::Normal => f.write_str("NORMAL"),
            Mode::Insert => f.write_str("INSERT"),
            Mode::Select => f.write_str("VISUAL"),
            Mode::Block => f.write_str("VISUAL BLOCK"),
        }
    }
}

/// A keymap for a specific mode.
#[derive(Debug, Clone)]
pub struct Keymap {
    pub root: KeyTrieNode,
    pending: Vec<KeyEvent>,
}

impl Keymap {
    pub fn new(root: KeyTrieNode) -> Self {
        Self {
            root,
            pending: Vec::new(),
        }
    }

    /// Look up a key press. Returns the command if complete, or None if waiting for more keys.
    pub fn lookup(&mut self, key: KeyEvent) -> Option<String> {
        self.pending.push(key);

        // Walk the trie
        let mut node = &self.root;
        for (i, k) in self.pending.iter().enumerate() {
            match node.get(k) {
                Some(KeyTrie::Command(cmd)) => {
                    let result = cmd.clone();
                    self.pending.clear();
                    return Some(result);
                }
                Some(KeyTrie::Sequence(cmds)) => {
                    let result = match cmds.first() {
                        Some(command) if !command.trim().is_empty() => command.clone(),
                        _ => {
                            self.pending.clear();
                            return None;
                        }
                    };
                    self.pending.clear();
                    return Some(result);
                }
                Some(KeyTrie::Node(n)) => {
                    if i == self.pending.len() - 1 {
                        // Still pending — waiting for next key
                        return None;
                    }
                    node = n;
                }
                None => {
                    self.pending.clear();
                    return None;
                }
            }
        }
        None
    }

    /// Reset pending state.
    pub fn reset(&mut self) {
        self.pending.clear();
    }

    /// Check if we're in a pending multi-key state.
    pub fn is_pending(&self) -> bool {
        !self.pending.is_empty()
    }
}

/// Build default normal mode keymap.
pub fn default_normal_keymap() -> Keymap {
    let mut root = KeyTrieNode::new("Normal");

    // Single-key commands
    let single_keys = [
        ('h', "move_char_left"),
        ('j', "move_line_down"),
        ('k', "move_line_up"),
        ('l', "move_char_right"),
        ('w', "move_next_word_start"),
        ('b', "move_prev_word_start"),
        ('e', "move_next_word_end"),
        ('0', "goto_line_start"),
        ('$', "goto_line_end"),
        ('i', "enter_insert_mode"),
        ('a', "append_after"),
        ('o', "open_below"),
        ('O', "open_above"),
        ('v', "enter_select_mode"),
        (':', "enter_command_mode"),
        ('u', "undo"),
        ('U', "redo"),
        ('x', "delete_selection"),
        ('d', "delete_word"),
        ('y', "yank"),
        ('p', "paste_after"),
        ('P', "paste_before"),
        ('/', "search"),
        ('n', "search_next"),
        ('N', "search_prev"),
        ('g', "goto_mode"), // enters sub-trie
        (']', "next_view"),
        ('[', "prev_view"),
        ('J', "join_lines"),
    ];

    for (ch, cmd) in single_keys {
        root.insert(
            KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
            KeyTrie::Command(cmd.to_string()),
        );
    }

    // Ctrl keys
    root.insert(
        KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL),
        KeyTrie::Command("window_mode".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
        KeyTrie::Command("toggle_panel".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL),
        KeyTrie::Command("command_palette".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL),
        KeyTrie::Command("toggle_sidebar".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL),
        KeyTrie::Command("quit".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char('h'), KeyModifiers::CONTROL),
        KeyTrie::Command("macrocoder_focus_terminal".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL),
        KeyTrie::Command("macrocoder_focus_ide".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char('h'), KeyModifiers::CONTROL | KeyModifiers::ALT),
        KeyTrie::Command("macrocoder_collapse_ide_inward".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL | KeyModifiers::ALT),
        KeyTrie::Command("macrocoder_expand_ide_outward".into()),
    );


    // MacroCoder factory repair lane (<Space> f ...): AI-first Vim workbench controls.
    // These are command ids/aliases, not raw shell/editor injection.
    let mut leader = KeyTrieNode::new("leader");
    let mut factory = KeyTrieNode::new("factory");
    for (ch, cmd) in [
        ('i', "factory.problem.ingest"),
        ('c', "factory.problem.classify"),
        ('r', "factory.problem.route_to_ide"),
        ('y', "factory.file.copy_to_ide"),
        ('m', "factory.file.move_to_ide"),
        ('o', "factory.file.open_in_place"),
        ('b', "factory.vim.open_batch"),
        ('a', "factory.vim.apply_patch"),
        ('s', "factory.vim.save_batch"),
        ('t', "factory.pipeline.return_to_terminal"),
        ('v', "factory.pipeline.verify_terminal"),
        ('u', "factory.pipeline.rollback_ide_patch"),
    ] {
        factory.insert(
            KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
            KeyTrie::Command(cmd.to_string()),
        );
    }
    leader.insert(
        KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE),
        KeyTrie::Node(factory),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE),
        KeyTrie::Node(leader),
    );



    // MacroCoder v157 patch/plugin/deeplearn lane (<Space> p ... and <Space> d ...).
    // These keys call stable command ids for AI/API dispatch and are not raw shell execution.
    let mut patch = KeyTrieNode::new("patch-methods");
    for (ch, cmd) in [
        ('n', "ide.patch.nvim.api_buffer_apply"),
        ('h', "ide.patch.nvim.headless_rpc"),
        ('q', "ide.patch.quickfix.cdo_cfdo"),
        ('r', "ide.patch.range.replace"),
        ('d', "ide.patch.diff_bay.preview"),
        ('e', "ide.patch.ex_script.apply"),
        ('m', "ide.patch.macro.normal_mode"),
        ('c', "ide.plugin.catalog"),
        ('o', "ide.plugin.recommend"),
        ('i', "ide.plugin.download.request"),
    ] {
        patch.insert(
            KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
            KeyTrie::Command(cmd.to_string()),
        );
    }
    let mut deeplearn = KeyTrieNode::new("deeplearn");
    deeplearn.insert(
        KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE),
        KeyTrie::Command("ide.deeplearn.keybinding.event".to_string()),
    );
    if let Some(KeyTrie::Node(leader_node)) = root.children.get_mut(&KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)) {
        leader_node.insert(
            KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE),
            KeyTrie::Node(patch),
        );
        leader_node.insert(
            KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE),
            KeyTrie::Node(deeplearn),
        );
    }

    // MacroCoder v158 memory-isolation lane (<Space> m ... and <Space> v g).
    // These are command ids for isolation/sandbox decisions, not direct memory or shell access.
    let mut memory = KeyTrieNode::new("memory-isolation");
    for (ch, cmd) in [
        ('i', "ide.memory.isolation.surface"),
        ('r', "ide.memory.boundary.redact"),
        ('d', "ide.memory.boundary.drop_transient"),
    ] {
        memory.insert(
            KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
            KeyTrie::Command(cmd.to_string()),
        );
    }
    let mut vim_guard = KeyTrieNode::new("vim-guard");
    vim_guard.insert(
        KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE),
        KeyTrie::Command("ide.vim.guard.command".to_string()),
    );
    if let Some(KeyTrie::Node(leader_node)) = root.children.get_mut(&KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)) {
        leader_node.insert(
            KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE),
            KeyTrie::Node(memory),
        );
        leader_node.insert(
            KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE),
            KeyTrie::Node(vim_guard),
        );
    }

    // Escape
    root.insert(
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        KeyTrie::Command("normal_mode".into()),
    );

    Keymap::new(root)
}

/// Build default insert mode keymap.
pub fn default_insert_keymap() -> Keymap {
    let mut root = KeyTrieNode::new("Insert");

    root.insert(
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        KeyTrie::Command("normal_mode".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
        KeyTrie::Command("backspace".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        KeyTrie::Command("insert_newline".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
        KeyTrie::Command("insert_tab".into()),
    );

    Keymap::new(root)
}

/// Build default select mode keymap.
pub fn default_select_keymap() -> Keymap {
    let mut root = KeyTrieNode::new("Select");

    root.insert(
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        KeyTrie::Command("normal_mode".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE),
        KeyTrie::Command("delete_selection".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE),
        KeyTrie::Command("yank".into()),
    );
    root.insert(
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE),
        KeyTrie::Command("change_selection".into()),
    );

    // Movement keys work in select mode too
    for (ch, cmd) in [
        ('h', "move_char_left"),
        ('j', "move_line_down"),
        ('k', "move_line_up"),
        ('l', "move_char_right"),
    ] {
        root.insert(
            KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
            KeyTrie::Command(cmd.to_string()),
        );
    }

    Keymap::new(root)
}
