//! mc-agent-host — Agent process isolation (reimplemented from VS Code's extension host)
//!
//! VS Code runs extensions in a separate process. Your agents ARE your extensions.
//! Each agent runs in isolation. Crash of agent 3 doesn't affect agents 1, 2, 4-8.
//! Agent communicates with editor via typed RPC (Lapce pattern).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use mc_editor::{AgentCommandPolicy, AgentEditCommand, Buffer, EditResult};

/// Configuration for an AI agent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    pub name: String,
    pub model: String,
    pub worktree: PathBuf,
    pub max_tokens: usize,
    #[serde(default)]
    pub command_policy: AgentCommandPolicy,
}

/// Status of an agent process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentStatus {
    Idle,
    Running,
    Crashed,
    Stopped,
}

/// A single agent running in isolation.
pub struct AgentProcess {
    pub id: u64,
    pub config: AgentConfig,
    pub status: AgentStatus,
    command_buffer: Vec<String>,
    child: Option<Child>,
}

impl AgentProcess {
    pub fn new(id: u64, config: AgentConfig) -> Self {
        Self {
            id,
            config,
            status: AgentStatus::Idle,
            command_buffer: Vec::new(),
            child: None,
            
        }
    }

    /// Start the agent process.
    pub fn start(&mut self) -> anyhow::Result<()> {
        log::info!("Starting agent {} ({})", self.id, self.config.name);

        // For now a placeholder process (no shell: nothing here is ever parsed as a command line).
        // In production this would be a WASM module or actual agent binary
        let mut child = Command::new("echo")
            .arg(format!("Agent {} started", self.id))
            .stdin(Stdio::null())
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("LC_ALL", "C")
            .env("NO_COLOR", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        // spawn() succeeding is the proof it started. A process that already ended is a failure only when its
        // status says so: the placeholder echo often finishes before this check, and "exited at all" made
        // start() fail or pass by timing.
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                anyhow::bail!("agent process exited at once: {status}");
            }
        }

        self.child = Some(child);
        self.status = AgentStatus::Running;
        Ok(())
    }

    /// Stop the agent.
    pub fn stop(&mut self) {
        log::info!("Stopping agent {}", self.id);
        self.end_child();
        self.status = AgentStatus::Stopped;
    }

    /// End and reap the agent's process: it was left running (or a zombie) when an agent stopped or restarted.
    fn end_child(&mut self) {
        if let Some(mut child) = self.child.take() {
            if matches!(child.try_wait(), Ok(None)) {
                if let Err(err) = child.kill() {
                    log::warn!("Agent {}: could not end its process: {}", self.id, err);
                }
            }
            if let Err(err) = child.wait() {
                log::warn!("Agent {}: could not reap its process: {}", self.id, err);
            }
        }
    }

    /// Mark the agent as crashed.
    pub fn crash(&mut self, reason: &str) {
        log::error!("Agent {} crashed: {}", self.id, reason);
        self.status = AgentStatus::Crashed;
    }

    /// Restart a crashed agent.
    pub fn restart(&mut self) -> anyhow::Result<()> {
        if self.status == AgentStatus::Crashed {
            log::info!("Restarting agent {}", self.id);
            self.command_buffer.clear();
            self.end_child();
            self.status = AgentStatus::Idle;
            self.start()?;
        }
        Ok(())
    }

    /// Queue a command for the agent.
    pub fn queue_command(&mut self, cmd: String) {
        self.command_buffer.push(cmd);
    }

    /// Get and clear the command buffer.
    pub fn drain_commands(&mut self) -> Vec<String> {
        std::mem::take(&mut self.command_buffer)
    }

    /// Execute an agent edit command with per-agent capability checks.
    pub fn dispatch_edit_command<F>(
        &self,
        buffer: &mut Buffer,
        command: &AgentEditCommand,
        dispatch: &F,
    ) -> EditResult
    where
        F: Fn(&str) -> anyhow::Result<serde_json::Value>,
    {
        if self.status != AgentStatus::Running {
            return EditResult::err("agent is not running");
        }
        command.execute_with_policy_and_dispatch(buffer, &self.config.command_policy, dispatch)
    }
}

impl Drop for AgentProcess {
    fn drop(&mut self) {
        self.end_child();
    }
}

/// Manages all agent processes with process isolation.
pub struct AgentHost {
    agents: HashMap<u64, AgentProcess>,
    next_id: u64,
}

impl AgentHost {
    pub fn new() -> Self {
        Self {
            agents: HashMap::new(),
            next_id: 1,
        }
    }

    /// Spawn a new agent in isolation.
    pub fn spawn(&mut self, config: AgentConfig) -> u64 {
        match self.try_spawn(config) {
            Ok(id) => id,
            Err(err) => {
                let id = self.next_id;
                self.next_id += 1;
                let fallback_config = AgentConfig {
                    name: "failed-agent".to_string(),
                    model: "unavailable".to_string(),
                    worktree: PathBuf::new(),
                    max_tokens: 0,
                    command_policy: AgentCommandPolicy::default(),
                };
                let mut agent = AgentProcess::new(id, fallback_config);
                agent.crash(&format!("agent start failed: {}", err));
                self.agents.insert(id, agent);
                log::warn!("Spawned crashed fallback agent {} after start failure: {}", id, err);
                id
            }
        }
    }

    /// Fallible spawn variant for callers that want startup errors surfaced.
    pub fn try_spawn(&mut self, config: AgentConfig) -> anyhow::Result<u64> {
        let id = self.next_id;
        self.next_id += 1;
        let mut agent = AgentProcess::new(id, config);
        agent.start()?;
        self.agents.insert(id, agent);
        log::info!("Spawned agent {} (total: {})", id, self.agents.len());
        Ok(id)
    }

    /// Get an agent by ID.
    pub fn get(&self, id: u64) -> Option<&AgentProcess> {
        self.agents.get(&id)
    }

    /// Get a mutable reference to an agent.
    pub fn get_mut(&mut self, id: u64) -> Option<&mut AgentProcess> {
        self.agents.get_mut(&id)
    }

    /// Stop and remove an agent.
    pub fn kill(&mut self, id: u64) -> bool {
        if let Some(agent) = self.agents.get_mut(&id) {
            agent.stop();
            self.agents.remove(&id);
            log::info!("Killed agent {} (remaining: {})", id, self.agents.len());
            true
        } else {
            false
        }
    }

    /// Restart a crashed agent. Crashes don't affect other agents.
    pub fn recover(&mut self, id: u64) -> anyhow::Result<()> {
        if let Some(agent) = self.agents.get_mut(&id) {
            agent.restart()
        } else {
            Err(anyhow::anyhow!("Agent {} not found", id))
        }
    }

    /// Get all agent IDs.
    pub fn agent_ids(&self) -> Vec<u64> {
        self.agents.keys().copied().collect()
    }

    /// Get count of agents by status.
    pub fn count_by_status(&self, status: AgentStatus) -> usize {
        self.agents.values().filter(|a| a.status == status).count()
    }

    /// Stop all agents.
    pub fn stop_all(&mut self) {
        for agent in self.agents.values_mut() {
            agent.stop();
        }
    }

    /// Get the number of agents.
    pub fn len(&self) -> usize {
        self.agents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }
}

impl Default for AgentHost {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn test_config(name: &str) -> AgentConfig {
        AgentConfig {
            name: name.to_string(),
            model: "test-model".to_string(),
            worktree: PathBuf::from("/tmp/test"),
            max_tokens: 4096,
            command_policy: AgentCommandPolicy::permissive(),
        }
    }

    #[test]
    fn test_spawn_agents()  -> Result<(), Box<dyn std::error::Error>> {
        let mut host = AgentHost::new();
        assert!(host.is_empty());

        let id1 = host.spawn(test_config("agent-1"));
        let id2 = host.spawn(test_config("agent-2"));
        assert_eq!(host.len(), 2);
        assert_ne!(id1, id2);

        assert_eq!(host.count_by_status(AgentStatus::Running), 2);
    
        Ok(())}

    #[test]
    fn test_agent_crash_isolation()  -> Result<(), Box<dyn std::error::Error>> {
        let mut host = AgentHost::new();
        let id1 = host.spawn(test_config("agent-1"));
        let id2 = host.spawn(test_config("agent-2"));
        let id3 = host.spawn(test_config("agent-3"));

        // Agent 2 crashes
        host.get_mut(id2).ok_or("missing mutable agent")?.crash("segfault");
        assert_eq!(host.count_by_status(AgentStatus::Crashed), 1);
        assert_eq!(host.count_by_status(AgentStatus::Running), 2);

        // Other agents are unaffected
        assert_eq!(host.get(id1).ok_or("missing agent")?.status, AgentStatus::Running);
        assert_eq!(host.get(id3).ok_or("missing agent")?.status, AgentStatus::Running);
    
        Ok(())}

    #[test]
    fn test_agent_recover()  -> Result<(), Box<dyn std::error::Error>> {
        let mut host = AgentHost::new();
        let id = host.spawn(test_config("agent-1"));
        host.get_mut(id).ok_or("missing mutable agent")?.crash("error");
        assert_eq!(host.get(id).ok_or("missing agent")?.status, AgentStatus::Crashed);

        host.recover(id)?;
        assert_eq!(host.get(id).ok_or("missing agent")?.status, AgentStatus::Running);
    
        Ok(())}

    #[test]
    fn test_command_buffer()  -> Result<(), Box<dyn std::error::Error>> {
        let mut host = AgentHost::new();
        let id = host.spawn(test_config("agent-1"));

        host.get_mut(id).ok_or("missing mutable agent")?.queue_command("cmd1".into());
        host.get_mut(id).ok_or("missing mutable agent")?.queue_command("cmd2".into());

        let cmds = host.get_mut(id).ok_or("missing mutable agent")?.drain_commands();
        assert_eq!(cmds, vec!["cmd1", "cmd2"]);

        let cmds = host.get_mut(id).ok_or("missing mutable agent")?.drain_commands();
        assert!(cmds.is_empty());
    
        Ok(())}

    #[test]
    fn test_kill_agent()  -> Result<(), Box<dyn std::error::Error>> {
        let mut host = AgentHost::new();
        let id1 = host.spawn(test_config("agent-1"));
        let _id2 = host.spawn(test_config("agent-2"));
        assert_eq!(host.len(), 2);

        host.kill(id1);
        assert_eq!(host.len(), 1);
        assert!(host.get(id1).is_none());
    
        Ok(())}

    #[test]
    fn test_stop_all()  -> Result<(), Box<dyn std::error::Error>> {
        let mut host = AgentHost::new();
        host.spawn(test_config("agent-1"));
        host.spawn(test_config("agent-2"));
        host.spawn(test_config("agent-3"));

        host.stop_all();
        assert_eq!(host.count_by_status(AgentStatus::Stopped), 3);
    
        Ok(())}

    #[test]
    fn test_dispatch_respects_policy()  -> Result<(), Box<dyn std::error::Error>> {
        let mut host = AgentHost::new();
        let mut cfg = test_config("policy-agent");
        cfg.command_policy = AgentCommandPolicy {
            allow_transaction: true,
            allow_structural: true,
            allow_vim: false,
            allow_editor_commands: true,
            allowed_editor_commands: Vec::new(),
        };
        let id = host.spawn(cfg);
        let agent = host.get(id).ok_or("missing agent")?;
        let mut buf = Buffer::new("hello");

        let blocked = agent.dispatch_edit_command(
            &mut buf,
            &AgentEditCommand::VimInsert(" world".to_string()),
            &|_| Ok(serde_json::Value::Null),
        );
        assert!(!blocked.success);
        assert_eq!(buf.text(), "hello");
    
        Ok(())}
}
