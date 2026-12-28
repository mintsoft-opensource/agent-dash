//! One provider per agent CLI. A provider knows where its tool keeps sessions, which of them run, how to turn the
//! tool's records into [`Stats`], and where the tool's skills and agents live. Everything here only reads.

use std::io;
use std::path::PathBuf;

use serde::Serialize;

use crate::extensions::Extension;
use crate::transcript::Stats;

pub mod aider;
pub mod amp;
pub mod antigravity;
pub mod claude;
pub mod cline;
pub mod codex;
mod common;
pub mod continue_cli;
pub mod copilot;
#[cfg(feature = "sqlite")]
pub mod crush;
pub mod cursor;
pub mod droid;
pub mod gemini;
#[cfg(feature = "sqlite")]
pub mod goose;
pub mod kiro;
#[cfg(feature = "sqlite")]
pub mod opencode;
pub mod pi;
mod process;
pub mod qwen;
pub mod roo;
#[cfg(feature = "sqlite")]
mod sqlite;

pub use claude::subagents::{Subagent, SubagentState};
pub(crate) use common::folder_name;
pub use process::{Candidate, Proc, ProcessTable, match_running, match_sessions};

/// Where a session's records are.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// A file that grows by one JSON record per line.
    Jsonl(PathBuf),
    /// A JSON document rewritten as a whole.
    JsonDoc(PathBuf),
    /// Rows of an SQLite database that belong to the session `id`.
    Sqlite { db: PathBuf, id: String },
    /// Nothing to read: the session is only listed.
    None,
}

impl Source {
    /// The file the records are in.
    pub fn path(&self) -> Option<&std::path::Path> {
        match self {
            Source::Jsonl(path) | Source::JsonDoc(path) => Some(path),
            Source::Sqlite { db, .. } => Some(db),
            Source::None => None,
        }
    }
}

/// A session that runs now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    pub session_id: String,
    pub pid: Option<u32>,
    pub cwd: String,
    pub name: Option<String>,
    /// Unix ms.
    pub started_at: Option<u64>,
    /// The status the tool itself recorded. `None` when the tool keeps none: the monitor then takes what the
    /// transcript suggests and marks it as inferred.
    pub status: Option<String>,
    pub status_since: Option<u64>,
    pub version: Option<String>,
    pub kind: Option<String>,
    pub entrypoint: Option<String>,
    pub source: Source,
}

/// A session on disk, running or not: what the usage index and the list of ended sessions are built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archived {
    pub session_id: String,
    pub source: Source,
    /// When the file was last written, Unix ms, and its size: together they tell whether it must be read again.
    pub modified: u64,
    pub size: u64,
}

/// Reads one session's records into [`Stats`], a little more with every call.
pub trait Reader: Send {
    /// Reads what was written since the last call, at most about `budget` bytes of it. A reader whose source was
    /// rewritten or shrank starts `sink` over. An error drops the reader; the monitor opens a new one later.
    fn refresh(&mut self, budget: u64, sink: &mut Stats) -> io::Result<()>;

    /// The session's subagents, for tools that keep them in files of their own.
    fn subagents(&self, _stats: &Stats, _now: u64) -> Vec<Subagent> {
        Vec::new()
    }

    fn subagent_count(&self) -> usize {
        0
    }

    /// `false` while a long file is still being read in parts, or was dropped after an error: the totals are then too
    /// low, and their rise is not something that happened.
    fn caught_up(&self) -> bool {
        true
    }

    /// `false` while the session's records have not been found yet.
    fn has_transcript(&self) -> bool {
        true
    }
}

/// What the app shows about a provider, whether or not its tool is installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub id: &'static str,
    /// The tool's data folder exists on this machine.
    pub found: bool,
    /// Where the tool keeps its data, whether or not the folder exists.
    pub data_dir: Option<String>,
    /// Switched on in the settings. A provider that is off is not read at all.
    pub enabled: bool,
    /// Running sessions in the latest snapshot.
    pub sessions: usize,
}

pub trait Provider: Send {
    /// `claude`, `codex`, `qwen`, …: the `agent` of the provider's sessions.
    fn id(&self) -> &'static str;

    /// The tool's data folder, from its environment variable or its default place.
    fn data_dir(&self) -> Option<PathBuf>;

    fn found(&self) -> bool {
        self.data_dir().is_some_and(|dir| dir.is_dir())
    }

    /// The sessions that run now. Called for every snapshot, so it must stay cheap: directory listings, the
    /// shared process table, and file heads that are cached.
    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live>;

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>>;

    /// Every session on disk. Lists names and sizes; reads no session content.
    fn archive(&self) -> Vec<Archived> {
        Vec::new()
    }

    /// A reader for an archived session, used once from the start to the end of the file.
    fn open_archived(&self, _archived: &Archived) -> Option<Box<dyn Reader>> {
        None
    }

    /// The skills and agents the tool loads: the user's and those of `project_dirs`.
    fn extensions(&self, _project_dirs: &[PathBuf]) -> Vec<Extension> {
        Vec::new()
    }

    /// The tool's conversations cannot be read, only told apart: a session is one even when nothing was asked in it
    /// as far as its records say.
    fn opaque(&self) -> bool {
        false
    }

    /// The field that names the kind of a record in the tool's JSONL files, and the kinds the reader knows, those it
    /// skips on purpose included. Only [`crate::verify`] asks: a kind outside the list hints at a changed format.
    fn record_kinds(&self) -> Option<(&'static str, &'static [&'static str])> {
        None
    }

    /// The command that continues a session, where the tool has one.
    fn resume_command(&self, _session_id: &str) -> Option<String> {
        None
    }
}

/// Every provider the app knows, Claude Code first. `claude_dir` is the Claude Code folder chosen in the settings.
pub fn all(claude_dir: Option<PathBuf>) -> Vec<Box<dyn Provider>> {
    let mut list: Vec<Box<dyn Provider>> = vec![Box::new(claude::Claude::new(claude_dir))];
    list.extend(others());
    list
}

/// Every provider but Claude Code's: what the usage index and the list of ended sessions read besides Claude Code.
/// The order is the one the app lists them in. The three that read a database exist only with `sqlite`.
pub fn others() -> Vec<Box<dyn Provider>> {
    let mut list: Vec<Box<dyn Provider>> = vec![
        Box::new(codex::Codex::new()),
        Box::new(qwen::Qwen::new()),
        Box::new(gemini::Gemini::new()),
        Box::new(antigravity::Antigravity::new()),
        Box::new(cline::Cline::new()),
    ];
    #[cfg(feature = "sqlite")]
    {
        list.push(Box::new(opencode::Opencode::new()));
        list.push(Box::new(goose::Goose::new()));
        list.push(Box::new(crush::Crush::new()));
    }
    list.extend([
        Box::new(copilot::Copilot::new()) as Box<dyn Provider>,
        Box::new(droid::Droid::new()),
        Box::new(pi::Pi::new()),
        Box::new(roo::Roo::new()),
        Box::new(continue_cli::Continue::new()),
        Box::new(amp::Amp::new()),
        Box::new(kiro::Kiro::new()),
        Box::new(cursor::Cursor::new()),
        Box::new(aider::Aider::new()),
    ]);
    list
}

/// Ids of every provider, in the order the app lists them.
pub fn ids() -> Vec<&'static str> {
    all(None).iter().map(|provider| provider.id()).collect()
}

/// The product name of an agent CLI, as `ui/lib/agents.ts` writes it; an id the app has no name for is returned as it is.
pub fn label(id: &str) -> &str {
    match id {
        "claude" => "Claude Code",
        "codex" => "Codex CLI",
        "qwen" => "Qwen Code",
        "gemini" => "Gemini CLI",
        "antigravity" => "Antigravity",
        "cline" => "Cline CLI",
        "copilot" => "Copilot CLI",
        "droid" => "Factory Droid",
        "roo" => "Roo Code CLI",
        "continue" => "Continue CLI",
        "kiro" => "Kiro CLI",
        "cursor" => "Cursor CLI",
        "goose" => "Goose",
        "crush" => "Crush",
        "opencode" => "opencode",
        "pi" => "pi",
        "amp" => "Amp",
        "aider" => "Aider",
        other => other,
    }
}

/// The name of a session its tool gave none: that of its folder, or the tool's when no folder is known.
pub(crate) fn session_name(agent: &str, cwd: &str) -> String {
    if cwd.is_empty() {
        return label(agent).to_string();
    }
    folder_name(cwd)
}

/// The key of a session across providers: `claude:<session id>`.
pub fn session_key(provider: &str, session_id: &str) -> String {
    format!("{provider}:{session_id}")
}

/// The user's home folder.
pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// A tool's data folder: the folder its environment variable names, or `fallback` below the home folder.
pub(crate) fn tool_dir(variable: &str, fallback: &[&str]) -> Option<PathBuf> {
    match std::env::var_os(variable).map(PathBuf::from).filter(|path| path.is_absolute()) {
        Some(dir) => Some(dir),
        None => {
            let mut dir = home()?;
            dir.extend(fallback);
            Some(dir)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn labels_match_the_page() {
        let page = include_str!("../../../../ui/lib/agents.ts");
        for id in super::ids() {
            let entry = format!("{{ id: '{id}', label: '{}'", super::label(id));
            assert!(page.contains(&entry), "{id}: ui/lib/agents.ts has no `{entry}`");
        }
    }
}
