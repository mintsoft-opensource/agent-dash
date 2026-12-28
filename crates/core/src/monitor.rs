use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::config::config_dir;
use crate::extensions::{self, Extension};
use crate::notify::{Attention, DEFAULT_QUIET_MINUTES, attention, quiet_limit};
use crate::pricing::Usage;
use crate::providers::{self, Live, ProcessTable, Provider, ProviderInfo, Reader, Subagent, session_key};
use crate::stats::{SessionStats, session_stats};
use crate::transcript::{Event, Stats};

/// Bytes read per transcript per refresh, so a huge first read does not hold the monitor for long.
const READ_BUDGET: u64 = 32 << 20;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// The agent CLI the session belongs to: the id of its provider (`claude`, `codex`, `qwen`, …).
    pub agent: &'static str,
    /// `<agent>:<session id>`: what the app's commands take, since two tools may use the same id.
    pub key: String,
    /// `None` for a tool that keeps no pid when no process could be told to be the session's.
    pub pid: Option<u32>,
    pub session_id: String,
    pub name: String,
    pub title: Option<String>,
    pub cwd: String,
    pub branch: Option<String>,
    pub status: String,
    /// The tool keeps no status: this one is read off the transcript and may be wrong.
    pub status_inferred: bool,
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
    /// The command that continues the session in a terminal, for tools that have one.
    pub resume_command: Option<String>,
    /// A long transcript is still being read in parts, so the totals above are not what the session has used yet.
    pub catching_up: bool,
    /// Why the session may need the user now.
    pub attention: Option<Attention>,
    /// On a quiet session: when it last did something.
    pub quiet_since: Option<u64>,
    /// The tool call the turn has waited for the longest.
    pub running_tool: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub at: u64,
    /// The Claude Code folder.
    pub config_dir: Option<String>,
    /// Some provider that is switched on has its data folder on this machine.
    pub found: bool,
    /// Every provider the app knows, found or not, in display order.
    pub providers: Vec<ProviderInfo>,
    pub sessions: Vec<Session>,
}

struct Tracker {
    reader: Option<Box<dyn Reader>>,
    stats: Stats,
}

impl Tracker {
    fn refresh(&mut self, provider: &dyn Provider, live: &Live) {
        if self.reader.is_none() {
            self.reader = provider.open(live);
        }
        let Some(reader) = self.reader.as_mut() else { return };
        if reader.refresh(READ_BUDGET, &mut self.stats).is_err() {
            self.reader = None;
            self.stats = Stats::default();
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

pub struct Monitor {
    dir: Option<PathBuf>,
    providers: Vec<Box<dyn Provider>>,
    /// Ids of the providers switched off in the settings.
    disabled: HashSet<String>,
    /// See [`Monitor::set_quiet_minutes`].
    quiet_minutes: u32,
    procs: ProcessTable,
    /// By session key.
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
    /// A monitor over every known provider. `dir` is the Claude Code folder.
    pub fn new(dir: Option<PathBuf>) -> Self {
        Monitor::with_providers(dir.clone(), providers::all(dir))
    }

    pub fn with_providers(dir: Option<PathBuf>, providers: Vec<Box<dyn Provider>>) -> Self {
        Monitor {
            dir,
            providers,
            disabled: HashSet::new(),
            quiet_minutes: DEFAULT_QUIET_MINUTES,
            procs: ProcessTable::default(),
            trackers: HashMap::new(),
            cwd: HashMap::new(),
            seen_projects: HashSet::new(),
        }
    }

    /// Switches providers off by id. A provider that is off is neither listed as found nor read.
    pub fn set_disabled(&mut self, ids: impl IntoIterator<Item = String>) {
        self.disabled = ids.into_iter().collect();
    }

    /// How long a working session may write nothing before it counts as quiet.
    pub fn set_quiet_minutes(&mut self, minutes: u32) {
        self.quiet_minutes = minutes;
    }

    pub fn snapshot(&mut self) -> Snapshot {
        let at = now_ms();
        let mut sessions = Vec::new();
        let mut infos = Vec::new();
        let mut cwd = HashMap::new();
        let mut keys = HashSet::new();
        for provider in &mut self.providers {
            let id = provider.id();
            let (found, enabled) = (provider.found(), !self.disabled.contains(id));
            let lives = if found && enabled {
                provider.discover(&mut self.procs)
            } else {
                Vec::new()
            };
            let mut count = 0;
            for live in lives {
                let key = session_key(id, &live.session_id);
                if !keys.insert(key.clone()) {
                    continue;
                }
                count += 1;
                let tracker = self.trackers.entry(key.clone()).or_insert_with(|| Tracker {
                    reader: None,
                    stats: Stats::default(),
                });
                tracker.refresh(provider.as_ref(), &live);
                let place = PathBuf::from(&live.cwd);
                if place.has_root() {
                    cwd.insert(key.clone(), place);
                }
                let resume = provider.resume_command(&live.session_id);
                let mut session = session_view(id, key, live, &tracker.stats, tracker.reader.as_deref(), resume);
                watch_activity(&mut session, &tracker.stats, provider.opaque(), at, self.quiet_minutes);
                sessions.push(session);
            }
            infos.push(ProviderInfo {
                id,
                found,
                data_dir: provider.data_dir().map(|dir| dir.to_string_lossy().into_owned()),
                enabled,
                sessions: count,
            });
        }
        self.trackers.retain(|key, _| keys.contains(key));
        self.seen_projects.extend(cwd.values().cloned());
        self.cwd = cwd;
        sessions.sort_by(|a, b| (a.started_at, a.pid, &a.key).cmp(&(b.started_at, b.pid, &b.key)));
        Snapshot {
            at,
            config_dir: self.dir.as_ref().map(|dir| dir.to_string_lossy().into_owned()),
            found: infos.iter().any(|info| info.found && info.enabled),
            providers: infos,
            sessions,
        }
    }

    pub fn timeline(&self, key: &str) -> Option<Vec<Event>> {
        Some(self.trackers.get(key)?.stats.events.iter().cloned().collect())
    }

    /// The session's subagents, running ones first. Their usage adds up to the session's `subagent_usage`.
    pub fn subagents(&self, key: &str) -> Option<Vec<Subagent>> {
        let tracker = self.trackers.get(key)?;
        Some(
            tracker
                .reader
                .as_ref()
                .map(|reader| reader.subagents(&tracker.stats, now_ms()))
                .unwrap_or_default(),
        )
    }

    /// Token, model, tool, file, turn and activity breakdown for the detail page.
    pub fn stats(&self, key: &str) -> Option<SessionStats> {
        let now = now_ms();
        Some(session_stats(
            &self.trackers.get(key)?.stats,
            now,
            crate::usage::local_day_start(now),
        ))
    }

    /// Keys of the sessions of the latest snapshot.
    pub fn session_keys(&self) -> HashSet<String> {
        self.trackers.keys().cloned().collect()
    }

    /// The Claude Code folder.
    pub fn config_dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    pub fn project_dirs(&self) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = self.seen_projects.iter().cloned().collect();
        dirs.sort();
        dirs.dedup();
        dirs
    }

    pub fn cwd(&self, key: &str) -> Option<&Path> {
        self.cwd.get(key).map(PathBuf::as_path)
    }

    /// Ids of the providers that are switched off.
    pub fn disabled(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.disabled.iter().cloned().collect();
        ids.sort();
        ids
    }

    /// The skills and agents of every provider that is on and found. Something several tools load (a skill in the
    /// shared `~/.agents/skills`, or links to it) is listed once, with every tool that uses it.
    pub fn extensions(&self) -> Vec<Extension> {
        self.extension_sources().list()
    }

    /// What the list of skills and agents is read from. Reading hundreds of skill files takes a while, so a caller
    /// that shares the monitor takes this and lists after it let go of the monitor.
    pub fn extension_sources(&self) -> ExtensionSources {
        ExtensionSources {
            claude_dir: self.dir.clone(),
            agents: self
                .providers
                .iter()
                .map(|provider| provider.id())
                .filter(|id| !self.disabled.contains(*id))
                .collect(),
            projects: self.project_dirs(),
        }
    }
}

/// The folders the skills and agents of every tool that is on are read from. See [`Monitor::extension_sources`].
pub struct ExtensionSources {
    claude_dir: Option<PathBuf>,
    agents: Vec<&'static str>,
    projects: Vec<PathBuf>,
}

impl ExtensionSources {
    pub fn list(&self) -> Vec<Extension> {
        let lists = providers::all(self.claude_dir.clone())
            .iter()
            .filter(|provider| self.agents.contains(&provider.id()) && provider.found())
            .map(|provider| (provider.id(), provider.extensions(&self.projects)))
            .collect();
        extensions::merge(lists)
    }
}

fn session_view(
    agent: &'static str,
    key: String,
    live: Live,
    stats: &Stats,
    reader: Option<&dyn Reader>,
    resume_command: Option<String>,
) -> Session {
    let (cost, cost_partial) = stats.cost();
    let subagents = stats.subagents_share();
    let name = live.name.clone().unwrap_or_else(|| providers::session_name(agent, &live.cwd));
    let status_inferred = live.status.is_none();
    let status_since = if status_inferred { stats.status_since } else { live.status_since };
    Session {
        agent,
        key,
        pid: live.pid,
        name,
        title: stats.title.clone(),
        branch: stats.branch.clone(),
        status: live.status.unwrap_or_else(|| stats.status_hint.unwrap_or("unknown").to_string()),
        status_inferred,
        status_since,
        started_at: live.started_at,
        version: live.version,
        kind: live.kind,
        entrypoint: live.entrypoint,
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
        subagents: reader.map_or(0, |reader| reader.subagent_count()),
        subagent_usage: subagents.usage,
        subagent_cost: subagents.cost,
        subagent_cost_partial: subagents.cost_partial,
        permission_mode: stats.permission_mode.clone(),
        effort: stats.effort.clone(),
        away_summary: stats.away_summary.clone(),
        last_prompt: stats.last_prompt.clone(),
        transcript: reader.is_some_and(|reader| reader.has_transcript()),
        catching_up: reader.is_none_or(|reader| !reader.caught_up()),
        resume_command,
        attention: None,
        quiet_since: None,
        running_tool: stats.running_tools().into_iter().next(),
        session_id: live.session_id,
        cwd: live.cwd,
    }
}

/// Tells whether a running session needs the user: it asked for input, or it is working and went quiet. Without a
/// transcript that was read to its end there is nothing to say how long ago it last did something.
fn watch_activity(session: &mut Session, stats: &Stats, opaque: bool, at: u64, quiet_minutes: u32) {
    let readable = session.transcript && !session.catching_up && !opaque;
    let last = stats
        .latest_activity()
        .filter(|_| readable)
        .map(|last| last.max(session.status_since.unwrap_or(0)));
    session.attention = attention(&session.status, last, at, quiet_limit(quiet_minutes, session.status_inferred));
    session.quiet_since = last.filter(|_| session.attention == Some(Attention::Quiet));
}

/// Everything the detail page shows about a session that ended: read once, from the start of its file to the end.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndedDetail {
    /// `status` is `ended`; there is no pid.
    pub session: Session,
    pub stats: SessionStats,
    pub subagents: Vec<Subagent>,
    pub timeline: Vec<Event>,
}

/// Reads an ended session to the end. `live.cwd` may be empty: the transcript's own cwd is taken then.
pub(crate) fn read_ended(
    agent: &'static str,
    mut live: Live,
    mut reader: Box<dyn Reader>,
    resume_command: Option<String>,
) -> std::io::Result<(EndedDetail, bool)> {
    let mut stats = Stats::default();
    reader.refresh(u64::MAX, &mut stats)?;
    let found = reader.has_transcript();
    if live.cwd.is_empty() {
        live.cwd = stats.cwd.clone().unwrap_or_default();
    }
    live.pid = None;
    live.status = Some(ENDED.to_string());
    live.status_since = stats.last_activity;
    let now = now_ms();
    let key = session_key(agent, &live.session_id);
    let subagents = reader.subagents(&stats, now);
    let timeline = stats.events.iter().cloned().collect();
    let detail_stats = session_stats(&stats, now, crate::usage::local_day_start(now));
    let detail = EndedDetail {
        session: session_view(agent, key, live, &stats, Some(reader.as_ref()), resume_command),
        stats: detail_stats,
        subagents,
        timeline,
    };
    Ok((detail, found))
}

/// The status of a session read by [`read_ended`].
pub const ENDED: &str = "ended";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{SubagentState, folder_name};
    use std::fs;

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
    fn a_session_whose_subagent_works_is_not_quiet() {
        let minute = 60_000;
        let at = 60 * minute;
        let mut stats = Stats::default();
        stats.touch(Some(at - 30 * minute));
        let look = |stats: &Stats, change: &dyn Fn(&mut Session)| {
            let mut session = Session {
                status: "busy".into(),
                status_since: Some(at - 40 * minute),
                transcript: true,
                ..Session::default()
            };
            change(&mut session);
            watch_activity(&mut session, stats, false, at, 5);
            (session.attention, session.quiet_since)
        };
        assert_eq!(look(&stats, &|_| ()), (Some(Attention::Quiet), Some(at - 30 * minute)));
        assert_eq!(
            look(&stats, &|session| session.status_since = Some(at - minute)),
            (None, None),
            "it only just started to work"
        );
        assert_eq!(look(&stats, &|session| session.catching_up = true), (None, None));
        assert_eq!(look(&stats, &|session| session.transcript = false), (None, None));
        stats.touch_owner(1, Some(at - minute));
        assert_eq!(look(&stats, &|_| ()), (None, None));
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

        // Only Claude Code: the other providers would read the real folders of the machine the test runs on.
        let claude = crate::providers::claude::Claude::new(Some(root.clone()));
        let mut monitor = Monitor::with_providers(Some(root.clone()), vec![Box::new(claude)]);
        let snapshot = monitor.snapshot();
        assert!(snapshot.found);
        assert_eq!(snapshot.sessions.len(), 1, "dead pid must be dropped");
        let session = &snapshot.sessions[0];
        assert_eq!(session.name, "demo");
        assert_eq!(
            (session.agent, session.key.as_str(), session.pid),
            ("claude", "claude:s-1", Some(pid))
        );
        assert_eq!((session.status.as_str(), session.status_inferred), ("busy", false));
        assert_eq!(session.resume_command.as_deref(), Some("claude --resume s-1"));
        let claude = &snapshot.providers[0];
        assert_eq!(
            (claude.id, claude.found, claude.enabled, claude.sessions),
            ("claude", true, true, 1)
        );
        assert_eq!(session.usage.output, 47, "m1 + m2 + m9; the repeated m2 counts once");
        assert_eq!(session.prompts, 1);
        assert_eq!(session.subagents, 2);
        assert_eq!(session.last_prompt.as_deref(), Some("hello"));
        let subs = monitor.subagents("claude:s-1").unwrap();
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
        assert_eq!(monitor.timeline("claude:s-1").unwrap().len(), 2);
        assert_eq!(monitor.cwd("claude:s-1"), Some(Path::new("/tmp/demo")));

        let mut file = fs::OpenOptions::new().append(true).open(project.join("s-1.jsonl")).unwrap();
        std::io::Write::write_all(
            &mut file,
            format!("{}\n", assistant_line("m3", "claude-opus-5-5", usage, "")).as_bytes(),
        )
        .unwrap();
        assert_eq!(monitor.snapshot().sessions[0].usage.output, 67);

        monitor.set_disabled(["claude".to_string()]);
        let off = monitor.snapshot();
        assert!(off.sessions.is_empty() && !off.found, "a provider that is switched off is not read");
        assert_eq!((off.providers[0].enabled, off.providers[0].found), (false, true));
        assert!(monitor.timeline("claude:s-1").is_none());
        monitor.set_disabled([]);
        assert_eq!(monitor.snapshot().sessions[0].usage.output, 67);

        fs::remove_file(root.join("sessions").join(format!("{pid}.json"))).unwrap();
        assert!(monitor.snapshot().sessions.is_empty());
        assert!(monitor.timeline("claude:s-1").is_none());
        assert!(monitor.subagents("claude:s-1").is_none());
        fs::remove_dir_all(&root).unwrap();
    }
}
