use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::config::config_dir;
use crate::pricing::Usage;
use crate::registry::{Entry, read_registry, started_in_time};
use crate::stats::{SessionStats, session_stats};
use crate::subagents::{AgentMeta, Subagent, SubagentState, parse_meta, subagent_state};
use crate::transcript::{Event, MAIN, Stats, Tail};

pub const AGENT_CLAUDE: &str = "claude";
const LOOKUP_EVERY: Duration = Duration::from_secs(10);
/// Bytes read per transcript per refresh, so a huge first read does not hold the monitor for long.
const READ_BUDGET: u64 = 32 << 20;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// The agent CLI the session belongs to. Only Claude Code is read for now.
    pub agent: &'static str,
    pub pid: u32,
    pub session_id: String,
    pub name: String,
    pub title: Option<String>,
    pub cwd: String,
    pub branch: Option<String>,
    pub status: String,
    pub status_since: Option<u64>,
    pub started_at: Option<u64>,
    pub version: Option<String>,
    pub kind: Option<String>,
    pub entrypoint: Option<String>,
    pub model: Option<String>,
    pub usage: Usage,
    pub cost: Option<f64>,
    pub cost_partial: bool,
    /// Estimated tokens in the context window after the latest reply; `None` until one was read.
    pub context_tokens: Option<u64>,
    pub context_window: u64,
    pub last_activity: Option<u64>,
    pub prompts: u32,
    pub tools: u32,
    pub tool_errors: u32,
    /// How many of the latest tool results in a row were errors.
    pub error_streak: u32,
    pub subagents: usize,
    /// Part of `usage` and `cost` that came from subagent transcripts.
    pub subagent_usage: Usage,
    pub subagent_cost: Option<f64>,
    pub subagent_cost_partial: bool,
    pub permission_mode: Option<String>,
    pub effort: Option<String>,
    pub away_summary: Option<String>,
    pub last_prompt: Option<String>,
    pub transcript: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub at: u64,
    pub config_dir: Option<String>,
    pub found: bool,
    pub sessions: Vec<Session>,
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

struct Tracker {
    main: Option<Tail>,
    /// Sorted, so that a message repeated in two subagent files is always counted for the same one.
    subagents: BTreeMap<PathBuf, SubTracker>,
    next_owner: u32,
    stats: Stats,
    looked_up: Option<Instant>,
}

impl Tracker {
    fn new() -> Self {
        Tracker {
            main: None,
            subagents: BTreeMap::new(),
            next_owner: MAIN + 1,
            stats: Stats::default(),
            looked_up: None,
        }
    }

    fn refresh(&mut self, projects: &Path, session_id: &str) {
        if self.main.is_none() && self.looked_up.is_none_or(|at| at.elapsed() >= LOOKUP_EVERY) {
            self.looked_up = Some(Instant::now());
            self.main = find_transcript(projects, session_id).map(Tail::new);
        }
        let Some(main) = self.main.as_mut() else { return };
        let stats = &mut self.stats;
        let mut result = main.read_new(READ_BUDGET, |line| stats.ingest(line, MAIN));
        if let Ok(true) = result {
            *stats = Stats::default();
            self.subagents.clear();
            result = main.read_new(READ_BUDGET, |line| stats.ingest(line, MAIN));
        }
        if result.is_err() {
            *self = Tracker {
                looked_up: self.looked_up,
                ..Tracker::new()
            };
            return;
        }
        let Some(main) = self.main.as_ref() else { return };
        let stats = &mut self.stats;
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
            if let Ok(true) = sub.tail.read_new(READ_BUDGET, |line| stats.ingest(line, owner)) {
                stats.forget(owner);
                let _ = sub.tail.read_new(READ_BUDGET, |line| stats.ingest(line, owner));
            }
            sub.refresh_meta();
        }
    }

    fn subagents(&self, now: u64) -> Vec<Subagent> {
        let mut list: Vec<Subagent> = self
            .subagents
            .iter()
            .map(|(path, sub)| {
                let share = self.stats.share(sub.owner);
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
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

pub(crate) fn find_transcript(projects: &Path, session_id: &str) -> Option<PathBuf> {
    let file = format!("{session_id}.jsonl");
    fs::read_dir(projects)
        .ok()?
        .flatten()
        .map(|dir| dir.path().join(&file))
        .find(|path| path.is_file())
}

pub struct Monitor {
    dir: Option<PathBuf>,
    system: System,
    trackers: HashMap<String, Tracker>,
    cwd: HashMap<String, PathBuf>,
    /// Every project folder seen while the app runs, so its trash stays reachable after the session ends.
    seen_projects: HashSet<PathBuf>,
}

impl Default for Monitor {
    fn default() -> Self {
        Monitor::new(config_dir())
    }
}

impl Monitor {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Monitor {
            dir,
            system: System::new(),
            trackers: HashMap::new(),
            cwd: HashMap::new(),
            seen_projects: HashSet::new(),
        }
    }

    pub fn snapshot(&mut self) -> Snapshot {
        let at = now_ms();
        let Some(dir) = self.dir.clone() else {
            return Snapshot {
                at,
                config_dir: None,
                found: false,
                sessions: Vec::new(),
            };
        };
        let found = dir.join("sessions").is_dir() || dir.join("projects").is_dir();
        let entries = self.live(read_registry(&dir));
        let projects = dir.join("projects");
        let ids: HashSet<String> = entries.iter().map(|entry| entry.session_id.clone()).collect();
        self.trackers.retain(|id, _| ids.contains(id));
        self.cwd = entries
            .iter()
            .map(|entry| (entry.session_id.clone(), PathBuf::from(&entry.cwd)))
            .filter(|(_, cwd)| cwd.has_root())
            .collect();
        self.seen_projects.extend(self.cwd.values().cloned());
        let mut sessions: Vec<Session> = entries
            .into_iter()
            .map(|entry| {
                let tracker = self.trackers.entry(entry.session_id.clone()).or_insert_with(Tracker::new);
                tracker.refresh(&projects, &entry.session_id);
                session_view(entry, tracker)
            })
            .collect();
        sessions.sort_by_key(|session| (session.started_at, session.pid));
        Snapshot {
            at,
            config_dir: Some(dir.to_string_lossy().into_owned()),
            found,
            sessions,
        }
    }

    pub fn timeline(&self, session_id: &str) -> Option<Vec<Event>> {
        Some(self.trackers.get(session_id)?.stats.events.iter().cloned().collect())
    }

    /// The session's subagents, running ones first. Their usage adds up to the session's `subagent_usage`.
    pub fn subagents(&self, session_id: &str) -> Option<Vec<Subagent>> {
        Some(self.trackers.get(session_id)?.subagents(now_ms()))
    }

    /// Token, model, tool, file, turn and activity breakdown for the detail page.
    pub fn stats(&self, session_id: &str) -> Option<SessionStats> {
        let now = now_ms();
        Some(session_stats(
            &self.trackers.get(session_id)?.stats,
            now,
            crate::usage::local_day_start(now),
        ))
    }

    /// Ids of the sessions of the latest snapshot.
    pub fn session_ids(&self) -> HashSet<String> {
        self.trackers.keys().cloned().collect()
    }

    pub fn config_dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    pub fn project_dirs(&self) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = self.seen_projects.iter().cloned().collect();
        dirs.sort();
        dirs.dedup();
        dirs
    }

    pub fn cwd(&self, session_id: &str) -> Option<&Path> {
        self.cwd.get(session_id).map(PathBuf::as_path)
    }

    fn live(&mut self, entries: Vec<Entry>) -> Vec<Entry> {
        let pids: Vec<Pid> = entries.iter().map(|entry| Pid::from_u32(entry.pid)).collect();
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, ProcessRefreshKind::nothing());
        let mut seen = HashSet::new();
        entries
            .into_iter()
            .filter(|entry| {
                self.system
                    .process(Pid::from_u32(entry.pid))
                    .is_some_and(|process| started_in_time(process.start_time(), entry.started_at))
            })
            .filter(|entry| seen.insert(entry.session_id.clone()))
            .collect()
    }
}

fn session_view(entry: Entry, tracker: &Tracker) -> Session {
    let stats = &tracker.stats;
    let (cost, cost_partial) = stats.cost();
    let subagents = stats.subagents_share();
    let name = entry.name.clone().unwrap_or_else(|| folder_name(&entry.cwd));
    Session {
        agent: AGENT_CLAUDE,
        pid: entry.pid,
        name,
        title: stats.title.clone(),
        branch: stats.branch.clone(),
        status: entry.status.unwrap_or_else(|| "unknown".into()),
        status_since: entry.status_updated_at,
        started_at: entry.started_at,
        version: entry.version,
        kind: entry.kind,
        entrypoint: entry.entrypoint,
        model: stats.model.clone(),
        usage: stats.usage(),
        cost,
        cost_partial,
        context_tokens: stats.context_tokens,
        context_window: stats.context_window(),
        last_activity: stats.last_activity,
        prompts: stats.prompts,
        tools: stats.tools,
        tool_errors: stats.tool_errors,
        error_streak: stats.error_streak,
        subagents: tracker.subagents.len(),
        subagent_usage: subagents.usage,
        subagent_cost: subagents.cost,
        subagent_cost_partial: subagents.cost_partial,
        permission_mode: stats.permission_mode.clone(),
        effort: stats.effort.clone(),
        away_summary: stats.away_summary.clone(),
        last_prompt: stats.last_prompt.clone(),
        transcript: tracker.main.is_some(),
        session_id: entry.session_id,
        cwd: entry.cwd,
    }
}

fn folder_name(cwd: &str) -> String {
    cwd.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(cwd)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assistant_line(id: &str, model: &str, usage: &str, block: &str) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"2026-12-05T09:00:05Z","message":{{"id":"{id}","model":"{model}",{usage},"content":[{block}]}}}}"#
        )
    }

    #[test]
    fn names_sessions_after_their_folder() {
        assert_eq!(folder_name("D:\\workspace\\agent-dash"), "agent-dash");
        assert_eq!(folder_name("/Users/me/code/app/"), "app");
        assert_eq!(folder_name("/"), "/");
    }

    #[test]
    fn reads_a_live_session_end_to_end() {
        let root = std::env::temp_dir().join(format!("agent-dash-monitor-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let project = root.join("projects").join("-tmp-demo");
        fs::create_dir_all(root.join("sessions")).unwrap();
        fs::create_dir_all(project.join("s-1").join("subagents")).unwrap();
        let pid = std::process::id();
        let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
        fs::write(
            root.join("sessions").join(format!("{pid}.json")),
            format!(
                r#"{{"pid":{pid},"sessionId":"s-1","cwd":"/tmp/demo","startedAt":{now_ms},"status":"busy","statusUpdatedAt":{now_ms}}}"#
            ),
        )
        .unwrap();
        fs::write(
            root.join("sessions").join("999999999.json"),
            r#"{"pid":999999999,"sessionId":"dead","cwd":"/x"}"#,
        )
        .unwrap();
        fs::write(root.join("sessions").join("123.key"), "secret").unwrap();
        let usage = r#""usage":{"input_tokens":10,"output_tokens":20}"#;
        fs::write(
            project.join("s-1.jsonl"),
            format!(
                "{}\n{}\n",
                r#"{"type":"user","timestamp":"2026-12-05T09:00:00Z","message":{"content":"hello"}}"#,
                assistant_line("m1", "claude-opus-5-5", usage, r#"{"type":"text","text":"hi"}"#)
            ),
        )
        .unwrap();
        let subagents = project.join("s-1").join("subagents");
        fs::write(
            subagents.join("agent-a.jsonl"),
            format!("{}\n", assistant_line("m2", "claude-haiku-5-5", usage, "")),
        )
        .unwrap();
        fs::write(
            subagents.join("agent-a.meta.json"),
            r#"{"agentType":"Explore","description":"Find the parser","model":"haiku","finished":true}"#,
        )
        .unwrap();
        // A forked subagent repeats a message of its sibling; no meta.json for this one.
        fs::write(
            subagents.join("agent-b.jsonl"),
            format!(
                "{}\n{}\n",
                assistant_line("m2", "claude-haiku-5-5", usage, ""),
                assistant_line("m9", "claude-sonnet-5-5", r#""usage":{"input_tokens":1,"output_tokens":7}"#, "")
            ),
        )
        .unwrap();

        let mut monitor = Monitor::new(Some(root.clone()));
        let snapshot = monitor.snapshot();
        assert!(snapshot.found);
        assert_eq!(snapshot.sessions.len(), 1, "dead pid must be dropped");
        let session = &snapshot.sessions[0];
        assert_eq!(session.name, "demo");
        assert_eq!(session.status, "busy");
        assert_eq!(session.usage.output, 47, "m1 + m2 + m9; the repeated m2 counts once");
        assert_eq!(session.prompts, 1);
        assert_eq!(session.subagents, 2);
        assert_eq!(session.last_prompt.as_deref(), Some("hello"));
        let subs = monitor.subagents("s-1").unwrap();
        let mut sum = Usage::default();
        subs.iter().for_each(|sub| sum.add(&sub.usage));
        assert_eq!(
            sum, session.subagent_usage,
            "the subagent rows add up to the session's subagent total"
        );
        assert_eq!(session.subagent_usage.output, 27);
        let cost_sum: f64 = subs.iter().filter_map(|sub| sub.cost).sum();
        assert!((cost_sum - session.subagent_cost.unwrap()).abs() < 1e-12);
        let a = subs.iter().find(|sub| sub.id == "agent-a").unwrap();
        assert_eq!(
            (a.agent_type.as_deref(), a.description.as_deref()),
            (Some("Explore"), Some("Find the parser"))
        );
        assert_eq!((a.model.as_deref(), a.state), (Some("claude-haiku-5-5"), SubagentState::Finished));
        assert_eq!(a.usage.output, 20);
        let b = subs.iter().find(|sub| sub.id == "agent-b").unwrap();
        assert_eq!(
            (b.agent_type.as_deref(), b.usage.output),
            (None, 7),
            "no meta.json: the id is all there is"
        );
        assert_eq!(b.model.as_deref(), Some("claude-sonnet-5-5"));
        assert!(session.transcript && session.cost.is_some());
        assert_eq!((session.context_tokens, session.context_window), (Some(10), 200_000));
        assert_eq!(monitor.timeline("s-1").unwrap().len(), 2);
        assert_eq!(monitor.cwd("s-1"), Some(Path::new("/tmp/demo")));

        let mut file = fs::OpenOptions::new().append(true).open(project.join("s-1.jsonl")).unwrap();
        std::io::Write::write_all(
            &mut file,
            format!("{}\n", assistant_line("m3", "claude-opus-5-5", usage, "")).as_bytes(),
        )
        .unwrap();
        assert_eq!(monitor.snapshot().sessions[0].usage.output, 67);

        fs::remove_file(root.join("sessions").join(format!("{pid}.json"))).unwrap();
        assert!(monitor.snapshot().sessions.is_empty());
        assert!(monitor.timeline("s-1").is_none());
        assert!(monitor.subagents("s-1").is_none());
        fs::remove_dir_all(&root).unwrap();
    }
}
