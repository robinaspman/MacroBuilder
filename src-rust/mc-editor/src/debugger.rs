//! mc-editor::debugger — Eval-based debugger for expressions

/// A breakpoint in the debugger.
#[derive(Debug, Clone)]
pub struct Breakpoint {
    pub id: usize,
    pub file: String,
    pub line: usize,
    pub condition: Option<String>,
    pub hit_count: usize,
}

impl Breakpoint {
    pub fn new(id: usize, file: &str, line: usize) -> Self {
        Self {
            id,
            file: file.to_string(),
            line,
            condition: None,
            hit_count: 0,
        }
    }

    pub fn with_condition(mut self, cond: &str) -> Self {
        self.condition = Some(cond.to_string());
        self
    }
}

/// A stack frame in the debugger.
#[derive(Debug, Clone)]
pub struct StackFrame {
    pub function: String,
    pub file: String,
    pub line: usize,
    pub col: usize,
    pub locals: Vec<(String, String)>,
}

/// Evaluation result.
#[derive(Debug, Clone)]
pub struct EvalResult {
    pub value: String,
    pub type_info: Option<String>,
    pub error: Option<String>,
}

impl EvalResult {
    pub fn ok(value: &str, type_info: &str) -> Self {
        Self {
            value: value.to_string(),
            type_info: Some(type_info.to_string()),
            error: None,
        }
    }

    pub fn err(msg: &str) -> Self {
        Self {
            value: String::new(),
            type_info: None,
            error: Some(msg.to_string()),
        }
    }
}

/// Debug session state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugState {
    None,
    Running,
    Paused,
    Stopped,
}

/// Eval debugger (statement-based, not full DAP).
pub struct Debugger {
    breakpoints: Vec<Breakpoint>,
    frames: Vec<StackFrame>,
    state: DebugState,
    current_frame: usize,
    eval_history: Vec<EvalResult>,
}

impl Debugger {
    pub fn new() -> Self {
        Self {
            breakpoints: Vec::new(),
            frames: Vec::new(),
            state: DebugState::None,
            current_frame: 0,
            eval_history: Vec::new(),
        }
    }

    pub fn set_breakpoint(&mut self, file: &str, line: usize) -> usize {
        let id = self.breakpoints.len();
        self.breakpoints.push(Breakpoint::new(id, file, line));
        id
    }

    pub fn remove_breakpoint(&mut self, id: usize) -> bool {
        if let Some(pos) = self.breakpoints.iter().position(|b| b.id == id) {
            self.breakpoints.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn breakpoints(&self) -> &[Breakpoint] {
        &self.breakpoints
    }

    pub fn toggle_breakpoint(&mut self, file: &str, line: usize) -> Option<usize> {
        if let Some(bp) = self
            .breakpoints
            .iter()
            .find(|b| b.file == file && b.line == line)
        {
            self.remove_breakpoint(bp.id);
            None
        } else {
            Some(self.set_breakpoint(file, line))
        }
    }

    pub fn run(&mut self) {
        self.state = DebugState::Running;
    }

    pub fn pause(&mut self) {
        self.state = DebugState::Paused;
    }

    pub fn stop(&mut self) {
        self.state = DebugState::Stopped;
    }

    pub fn state(&self) -> DebugState {
        self.state
    }

    pub fn step(&mut self) {
        self.current_frame = self.current_frame.saturating_add(1);
    }

    pub fn step_out(&mut self) {
        self.current_frame = self.current_frame.saturating_sub(1);
    }

    pub fn continue_run(&mut self) {
        self.state = DebugState::Running;
    }

    pub fn eval(&mut self, expr: &str) -> EvalResult {
        // Simplified eval for common expressions
        let result = eval_expression(expr);
        self.eval_history.push(result.clone());
        result
    }

    pub fn print(&mut self, expr: &str) -> EvalResult {
        let result = Self::eval_static(expr);
        self.eval_history.push(result.clone());
        result
    }

    fn eval_static(expr: &str) -> EvalResult {
        // Handle common print expressions
        let expr = expr.trim();

        if expr.starts_with("print(") || expr.starts_with("println(") {
            let content = expr
                .strip_prefix("print")
                .and_then(|s| s.strip_prefix("ln"))
                .and_then(|s| s.strip_prefix('('))
                .and_then(|s| s.strip_suffix(')'))
                .map(|s| s.trim())
                .unwrap_or("");
            EvalResult::ok(&format!("\"{}\"", content), "&str")
        } else if expr.starts_with("dump(") {
            EvalResult::ok("(...)", "()")
        } else if expr.contains(".") {
            if let Some((_, field)) = expr.split_once('.') {
                if !field.contains('.') {
                    EvalResult::ok("<value>", field)
                } else {
                    EvalResult::ok("<complex>", "type")
                }
            } else {
                EvalResult::ok("<complex>", "type")
            }
        } else {
            EvalResult::ok("<unknown>", "?")
        }
    }

    pub fn backtrace(&self) -> Vec<StackFrame> {
        self.frames.clone()
    }

    pub fn history(&self) -> &[EvalResult] {
        &self.eval_history
    }

    pub fn clear_history(&mut self) {
        self.eval_history.clear();
    }
}

fn eval_expression(expr: &str) -> EvalResult {
    Debugger::eval_static(expr)
}

impl Default for Debugger {
    fn default() -> Self {
        Self::new()
    }
}
