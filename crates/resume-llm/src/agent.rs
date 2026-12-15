//! The agents gliide runs, and one [`Llm`] over whichever the user chose.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::{AntigravityCli, Call, ClaudeCli, CodexCli, Llm, LlmError, Schema, Structured, cli};

/// An agent CLI gliide can run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    #[default]
    Claude,
    Codex,
    Antigravity,
}

impl AgentKind {
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Antigravity];

    /// Its binary's name.
    pub const fn bin(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "agy",
        }
    }

    /// Its product's name, for messages: "Claude Code", "Codex", "Antigravity".
    pub const fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
        }
    }

    /// The model calls run on unless the user picks another.
    pub const fn default_model(self) -> &'static str {
        match self {
            Self::Claude => ClaudeCli::DEFAULT_MODEL,
            Self::Codex => CodexCli::DEFAULT_MODEL,
            Self::Antigravity => AntigravityCli::DEFAULT_MODEL,
        }
    }

    /// Its binary: the usual install locations on this OS, else whatever the login shell or `where.exe` finds.
    pub async fn find(self) -> Option<PathBuf> {
        cli::find(self.bin()).await
    }

    /// A [`Command`] for running `bin` headless: unwraps npm `.cmd` shims and sets `CREATE_NO_WINDOW` on Windows.
    pub fn command(bin: &Path) -> Command {
        cli::command(bin)
    }

    /// `PATH` with `bin`'s folder first, so an nvm install's `node` resolves.
    pub fn path_with(bin: &Path) -> OsString {
        cli::path_with(bin)
    }
}

impl std::str::FromStr for AgentKind {
    type Err = String;

    /// `claude`, `codex` or `antigravity`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|a| a.to_string() == s)
            .ok_or_else(|| format!("unknown agent {s:?}; one of claude, codex, antigravity"))
    }
}

impl std::fmt::Display for AgentKind {
    /// `claude`, `codex` or `antigravity`, as [`FromStr`](std::str::FromStr) reads it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        })
    }
}

/// Where a call runs: an agent and the `--model` alias, slug or name it's asked for.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Route {
    pub agent: AgentKind,
    pub model: String,
}

impl Route {
    /// `agent` with its default model.
    pub fn default_for(agent: AgentKind) -> Self {
        Self {
            agent,
            model: agent.default_model().to_owned(),
        }
    }
}

impl std::fmt::Display for Route {
    /// `claude:sonnet`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.agent, self.model)
    }
}

impl std::str::FromStr for Route {
    type Err = String;

    /// `agent:model` (`codex:gpt-6-luna`), or `agent` alone for its default model. The model is everything after the
    /// first colon, so a model name may hold colons of its own.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (agent, model) = s.split_once(':').unwrap_or((s, ""));
        let agent: AgentKind = agent.trim().parse()?;
        let model = model.trim();
        Ok(if model.is_empty() {
            Self::default_for(agent)
        } else {
            Self {
                agent,
                model: model.to_owned(),
            }
        })
    }
}

/// The agent the user runs, as one [`Llm`].
#[derive(Clone, Debug)]
pub enum Agent {
    Claude(ClaudeCli),
    Codex(CodexCli),
    Antigravity(AntigravityCli),
}

impl Agent {
    /// `kind`'s provider for its binary at `bin`.
    pub fn new(kind: AgentKind, bin: impl Into<PathBuf>) -> Self {
        match kind {
            AgentKind::Claude => Self::Claude(ClaudeCli::new(bin)),
            AgentKind::Codex => Self::Codex(CodexCli::new(bin)),
            AgentKind::Antigravity => Self::Antigravity(AntigravityCli::new(bin)),
        }
    }

    /// `kind`'s provider for the binary [`AgentKind::find`] finds.
    pub async fn discover(kind: AgentKind) -> Result<Self, LlmError> {
        kind.find()
            .await
            .map(|bin| Self::new(kind, bin))
            .ok_or(LlmError::NotFound(kind))
    }

    pub fn kind(&self) -> AgentKind {
        match self {
            Self::Claude(_) => AgentKind::Claude,
            Self::Codex(_) => AgentKind::Codex,
            Self::Antigravity(_) => AgentKind::Antigravity,
        }
    }

    pub fn bin(&self) -> &Path {
        match self {
            Self::Claude(a) => a.bin(),
            Self::Codex(a) => a.bin(),
            Self::Antigravity(a) => a.bin(),
        }
    }

    /// Time allowed per turn; a repair is a second turn with its own allowance.
    pub fn with_timeout(self, timeout: Duration) -> Self {
        match self {
            Self::Claude(a) => Self::Claude(a.with_timeout(timeout)),
            Self::Codex(a) => Self::Codex(a.with_timeout(timeout)),
            Self::Antigravity(a) => Self::Antigravity(a.with_timeout(timeout)),
        }
    }
}

impl Llm for Agent {
    async fn structured(&self, call: Call<'_>, schema: &Schema) -> Result<Structured, LlmError> {
        match self {
            Self::Claude(a) => a.structured(call, schema).await,
            Self::Codex(a) => a.structured(call, schema).await,
            Self::Antigravity(a) => a.structured(call, schema).await,
        }
    }
}
