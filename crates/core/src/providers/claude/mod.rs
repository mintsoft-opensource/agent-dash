//! Claude Code: `sessions/<pid>.json` says what runs, `projects/*/<session>.jsonl` holds the transcript and
//! `projects/*/<session>/subagents/*.jsonl` the subagents' own transcripts.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::common::{dirs_in, file_stamp, files_in};
use super::{Archived, Live, ProcessTable, Provider, Reader, Source};
use crate::extensions::{self, Extension};
use crate::transcript::{MAIN, Stats, Tail};

pub(crate) mod registry;
pub(crate) mod subagents;
mod transcript;

pub(crate) use transcript::RawUsage;

use registry::read_registry;
use subagents::{AgentMeta, Subagent, SubagentState, parse_meta, subagent_state};

pub const ID: &str = "claude";
const LOOKUP_EVERY: Duration = Duration::from_secs(10);

pub struct Claude {
    dir: Option<PathBuf>,
}

impl Claude {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Claude { dir }
    }
}

impl Provider for Claude {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    fn found(&self) -> bool {
        self.dir
            .as_ref()
            .is_some_and(|dir| dir.join("sessions").is_dir() || dir.join("projects").is_dir())
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        let Some(dir) = &self.dir else { return Vec::new() };
        let mut seen = HashSet::new();
        read_registry(dir)
            .into_iter()
            .filter(|entry| procs.alive(entry.pid, entry.started_at))
            .filter(|entry| seen.insert(entry.session_id.clone()))
            .map(|entry| Live {
                session_id: entry.session_id,
                pid: Some(entry.pid),
                cwd: entry.cwd,
                name: entry.name,
                started_at: entry.started_at,
                status: Some(entry.status.unwrap_or_else(|| "unknown".into())),
                status_since: entry.status_updated_at,
                version: entry.version,
                kind: entry.kind,
                entrypoint: entry.entrypoint,
                // The transcript's folder name cannot be told from the cwd, so the reader looks the file up.
                source: Source::None,
            })
            .collect()
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let projects = self.dir.as_ref()?.join("projects");
        Some(Box::new(ClaudeReader::new(projects, live.session_id.clone())))
    }

    fn extensions(&self, project_dirs: &[PathBuf]) -> Vec<Extension> {
        self.dir.as_ref().map(|dir| extensions::list(dir, project_dirs)).unwrap_or_default()
    }

    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("claude --resume {session_id}"))
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(dir) = &self.dir else { return Vec::new() };
        dirs_in(&dir.join("projects"))
            .iter()
            .flat_map(|(project, _)| files_in(project, ".jsonl"))
            .filter_map(|(path, name)| {
                let (size, modified) = file_stamp(&path)?;
                Some(Archived {
                    session_id: name.strip_suffix(".jsonl")?.to_string(),
                    source: Source::Jsonl(path),
                    modified,
                    size,
                })
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let projects = self.dir.as_ref()?.join("projects");
        Some(Box::new(ClaudeReader::new(projects, archived.session_id.clone())))
    }

    fn record_kinds(&self) -> Option<(&'static str, &'static [&'static str])> {
        Some((
            "type",
            &[
                "assistant",
                "user",
                "system",
                "ai-title",
                "last-prompt",
                "permission-mode",
                "attachment",
                "queue-operation",
                "mode",
                "summary",
                "file-history-snapshot",
                "file-history-delta",
            ],
        ))
    }
}

struct SubTracker {
    /// Owner number of this file in the session's `Stats`.
    owner: u32,
    tail: Tail,
    meta: Option<AgentMeta>,
    meta_read: Option<Instant>,
}

impl SubTracker {
    /// `meta.json` is rewritten when the subagent finishes, so it is read again now and then until it says so.
    fn refresh_meta(&mut self) {
        let finished = self.meta.as_ref().is_some_and(|meta| meta.finished == Some(true));
        if finished || self.meta_read.is_some_and(|at| at.elapsed() < LOOKUP_EVERY) {
            return;
        }
        self.meta_read = Some(Instant::now());
        if let Some(meta) = fs::read(self.tail.path().with_extension("meta.json"))
            .ok()
            .and_then(|bytes| parse_meta(&bytes))
        {
            self.meta = Some(meta);
        }
    }
}

struct ClaudeReader {
    projects: PathBuf,
    session_id: String,
    main: Option<Tail>,
    /// Sorted, so that a message repeated in two subagent files is always counted for the same one.
    subagents: BTreeMap<PathBuf, SubTracker>,
    next_owner: u32,
    looked_up: Option<Instant>,
    /// The transcript could not be read any more and is to be found again.
    lost: bool,
}

impl ClaudeReader {
    fn new(projects: PathBuf, session_id: String) -> Self {
        ClaudeReader {
            projects,
            session_id,
            main: None,
            subagents: BTreeMap::new(),
            next_owner: MAIN + 1,
            looked_up: None,
            lost: false,
        }
    }

    /// Forgets the transcript and what was read from it; the file is looked for again after a while.
    fn reset(&mut self, sink: &mut Stats) {
        self.main = None;
        self.lost = true;
        self.subagents.clear();
        self.next_owner = MAIN + 1;
        *sink = Stats::default();
    }
}

impl Reader for ClaudeReader {
    fn refresh(&mut self, budget: u64, stats: &mut Stats) -> io::Result<()> {
        if self.main.is_none() && self.looked_up.is_none_or(|at| at.elapsed() >= LOOKUP_EVERY) {
            self.looked_up = Some(Instant::now());
            self.main = find_transcript(&self.projects, &self.session_id).map(Tail::new);
        }
        let Some(main) = self.main.as_mut() else { return Ok(()) };
        let mut result = main.read_new(budget, |line| stats.ingest(line, MAIN));
        if let Ok(true) = result {
            *stats = Stats::default();
            self.subagents.clear();
            result = main.read_new(budget, |line| stats.ingest(line, MAIN));
        }
        if result.is_err() {
            self.reset(stats);
            return Ok(());
        }
        self.lost = false;
        let folder = main.path().with_extension("").join("subagents");
        if let Ok(entries) = fs::read_dir(folder) {
            for path in entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
            {
                if !self.subagents.contains_key(&path) {
                    let owner = self.next_owner;
                    self.next_owner += 1;
                    self.subagents.insert(
                        path.clone(),
                        SubTracker {
                            owner,
                            tail: Tail::new(path),
                            meta: None,
                            meta_read: None,
                        },
                    );
                }
            }
        }
        for sub in self.subagents.values_mut() {
            let owner = sub.owner;
            if let Ok(true) = sub.tail.read_new(budget, |line| stats.ingest(line, owner)) {
                stats.forget(owner);
                let _ = sub.tail.read_new(budget, |line| stats.ingest(line, owner));
            }
            sub.refresh_meta();
        }
        Ok(())
    }

    fn caught_up(&self) -> bool {
        let tails = self.main.iter().chain(self.subagents.values().map(|sub| &sub.tail));
        !self.lost && !tails.into_iter().any(Tail::behind)
    }

    fn subagents(&self, stats: &Stats, now: u64) -> Vec<Subagent> {
        let mut list: Vec<Subagent> = self
            .subagents
            .iter()
            .map(|(path, sub)| {
                let share = stats.share(sub.owner);
                let meta = sub.meta.clone().unwrap_or_default();
                Subagent {
                    id: path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default(),
                    agent_type: meta.agent_type,
                    description: meta.description,
                    model: share.model.or(meta.model),
                    usage: share.usage,
                    cost: share.cost,
                    cost_partial: share.cost_partial,
                    state: subagent_state(meta.finished, share.last_activity, now),
                    last_activity: share.last_activity,
                }
            })
            .collect();
        list.sort_by_key(|sub| (sub.state != SubagentState::Running, std::cmp::Reverse(sub.last_activity)));
        list
    }

    fn subagent_count(&self) -> usize {
        self.subagents.len()
    }

    fn has_transcript(&self) -> bool {
        self.main.is_some()
    }
}

pub(crate) fn find_transcript(projects: &Path, session_id: &str) -> Option<PathBuf> {
    let file = format!("{session_id}.jsonl");
    fs::read_dir(projects)
        .ok()?
        .flatten()
        .map(|dir| dir.path().join(&file))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::super::common::testing::{read, temp};
    use super::*;

    #[test]
    fn lists_transcripts_without_the_subagents_files() {
        let dir = temp("claude-archive");
        let project = dir.join("projects").join("-tmp-demo");
        fs::create_dir_all(project.join("s-1").join("subagents")).unwrap();
        let line = r#"{"type":"user","timestamp":"2026-12-05T09:00:00Z","message":{"content":"hello"}}"#;
        fs::write(project.join("s-1.jsonl"), format!("{line}\n")).unwrap();
        fs::write(project.join("s-1").join("subagents").join("a-1.jsonl"), "{}\n").unwrap();
        let claude = Claude::new(Some(dir.clone()));
        let archive = claude.archive();
        assert_eq!(archive.iter().map(|item| item.session_id.as_str()).collect::<Vec<_>>(), ["s-1"]);
        assert_eq!(read(claude.open_archived(&archive[0]).unwrap().as_mut()).prompts, 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
