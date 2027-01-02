//! Codex CLI: `sessions/YYYY/MM/DD/rollout-<time>-<thread id>.jsonl` under `$CODEX_HOME` (`~/.codex`), one
//! `{timestamp, type, payload}` record per line. Files older than a week are compressed to `.jsonl.zst`.
//!
//! Codex keeps no registry of running sessions. A thread counts as running while its writer holds
//! `thread-writer-locks/<thread id>.lock` (only the file names are read; opening a lock would break the writer), or
//! while a `codex` process sits in the thread's folder and the rollout was written since that process started. The
//! background daemon (`codex app-server`, seen with 0.173 on macOS) is no such process: it stays for weeks.
//! Newer versions also write a `token_usage_record` per response. Its running total is that of the `token_count` next to
//! it (0.154 to 0.166, compared on macOS), so it is not read: counting both would count twice.
//! The `token_count` records also carry the plan limits (`rate_limits`: percent used, window length, reset time; the reset
//! time of one window wobbles by seconds between records). Seen on macOS: one weekly window. The second window and
//! `rate_limit_reached_type` are known from upstream `codex-rs/protocol/src/protocol.rs` only.
//! Whether Codex waits for an approval is not in the rollout, so the status is `busy` or `idle`, and inferred.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use super::common::{JsonlReader, LineParser, dirs_in, file_stamp, files_in, first_line, iso_ms, modified_ms};
use super::process::{START_SLACK_MS, match_sessions};
use super::{Archived, Candidate, Live, Proc, ProcessTable, Provider, Reader, Source, match_running, tool_dir};
use crate::extensions::{self, Extension, Kind, Scope};
use crate::limits::{LimitReport, LimitWindow, keep_latest};
use crate::pricing::{Usage, tiered_model};
use crate::transcript::{Stats, lenient, summarize_input};

pub const ID: &str = "codex";
const LIST_EVERY: Duration = Duration::from_secs(10);
/// The first record (`session_meta`) carries the base instructions, so it is long.
const HEAD_BYTES: u64 = 4 << 20;
const ROLLOUT: &str = ".jsonl";
const COMPRESSED: &str = ".jsonl.zst";
/// Length of a thread id (a UUID) at the end of a rollout's file name.
const ID_CHARS: usize = 36;

#[derive(Deserialize)]
struct Record {
    timestamp: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    payload: Option<Payload>,
}

/// The fields read from any payload. Account ids (`creator_user_id`, `creator_account_id`) are not among them.
#[derive(Deserialize, Default)]
struct Payload {
    #[serde(default, rename = "type", deserialize_with = "lenient")]
    kind: Option<String>,
    // session_meta
    #[serde(default, deserialize_with = "lenient")]
    id: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    cwd: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    timestamp: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    cli_version: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    agent_nickname: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    agent_role: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    git: Option<Git>,
    // turn_context
    #[serde(default, deserialize_with = "lenient")]
    model: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    effort: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    approval_policy: Option<String>,
    // event_msg
    #[serde(default, deserialize_with = "lenient")]
    info: Option<TokenInfo>,
    #[serde(default, deserialize_with = "lenient")]
    rate_limits: Option<RateLimits>,
    #[serde(default, deserialize_with = "lenient")]
    duration_ms: Option<u64>,
    #[serde(default, deserialize_with = "lenient")]
    item: Option<Item>,
    // response_item
    #[serde(default, deserialize_with = "lenient")]
    role: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    content: Option<Vec<Part>>,
    #[serde(default, deserialize_with = "lenient")]
    name: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    call_id: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    input: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    arguments: Option<String>,
}

#[derive(Deserialize)]
struct Git {
    branch: Option<String>,
}

#[derive(Deserialize)]
struct Part {
    #[serde(rename = "type")]
    kind: Option<String>,
    text: Option<String>,
}

#[derive(Deserialize)]
struct TokenInfo {
    total_token_usage: Option<TokenUsage>,
    last_token_usage: Option<TokenUsage>,
    model_context_window: Option<u64>,
}

#[derive(Deserialize, Clone, Copy)]
struct TokenUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
}

impl TokenUsage {
    /// `input_tokens` includes the cached ones and `output_tokens` the reasoning ones.
    fn usage(&self) -> Usage {
        Usage {
            input: self.input_tokens.saturating_sub(self.cached_input_tokens),
            output: self.output_tokens,
            cache_read: self.cached_input_tokens.min(self.input_tokens),
            ..Usage::default()
        }
    }
}

/// `RateLimitSnapshot` of upstream `codex-rs/protocol/src/protocol.rs`. The plan's name and the credits next to these
/// say something about the account and are not read.
#[derive(Deserialize)]
struct RateLimits {
    #[serde(default, deserialize_with = "lenient")]
    limit_id: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    limit_name: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    primary: Option<RateWindow>,
    #[serde(default, deserialize_with = "lenient")]
    secondary: Option<RateWindow>,
    #[serde(default, deserialize_with = "lenient")]
    rate_limit_reached_type: Option<String>,
}

#[derive(Deserialize)]
struct RateWindow {
    used_percent: f64,
    #[serde(default, deserialize_with = "lenient")]
    window_minutes: Option<u32>,
    /// Unix seconds.
    #[serde(default, deserialize_with = "lenient")]
    resets_at: Option<u64>,
}

impl RateLimits {
    /// `None` when neither window says anything.
    fn report(self, at: u64) -> Option<LimitReport> {
        let window = |window: RateWindow| LimitWindow {
            used_percent: window.used_percent.max(0.0),
            window_minutes: window.window_minutes.filter(|minutes| *minutes > 0),
            resets_at: window.resets_at.map(|seconds| seconds.saturating_mul(1000)),
        };
        let (primary, secondary) = (self.primary.map(window), self.secondary.map(window));
        (primary.is_some() || secondary.is_some()).then(|| LimitReport {
            id: self.limit_id.filter(|id| !id.is_empty()).unwrap_or_else(|| ID.to_string()),
            name: self.limit_name.filter(|name| !name.is_empty()),
            at,
            primary,
            secondary,
            reached: self.rate_limit_reached_type.is_some(),
        })
    }
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: Option<String>,
    exit_code: Option<i64>,
    status: Option<String>,
}

#[derive(Default)]
pub(crate) struct CodexParser {
    model: Option<String>,
    /// Tool calls without their output yet.
    open_calls: u32,
    /// A command of the call that is open failed; its output record says nothing about that.
    failed: bool,
}

impl LineParser for CodexParser {
    fn line(&mut self, raw: &[u8], sink: &mut Stats) {
        let Ok(record) = serde_json::from_slice::<Record>(raw) else {
            return;
        };
        let at = record.timestamp.as_deref().and_then(iso_ms);
        let payload = record.payload.unwrap_or_default();
        sink.touch(at);
        match (
            record.kind.as_deref().unwrap_or_default(),
            payload.kind.as_deref().unwrap_or_default(),
        ) {
            ("session_meta", _) => {
                if let Some(cwd) = payload.cwd.filter(|cwd| !cwd.is_empty()) {
                    sink.cwd = Some(cwd);
                }
                if let Some(branch) = payload.git.and_then(|git| git.branch).filter(|branch| !branch.is_empty()) {
                    sink.branch = Some(branch);
                }
            }
            ("turn_context", _) => {
                if let Some(model) = payload.model.filter(|model| !model.is_empty()) {
                    sink.model = Some(model.clone());
                    self.model = Some(model);
                }
                if payload.effort.is_some() {
                    sink.effort = payload.effort;
                }
                if payload.approval_policy.is_some() {
                    sink.permission_mode = payload.approval_policy;
                }
            }
            ("event_msg", "task_started") => sink.set_status("busy", at),
            ("event_msg", "task_complete") => {
                sink.turn_done(at, payload.duration_ms);
                sink.set_status("idle", at);
            }
            ("event_msg", "turn_aborted") => {
                sink.turn_done(at, None);
                sink.set_status("idle", at);
            }
            ("event_msg", "token_count") => {
                if let Some(report) = payload.rate_limits.zip(at).and_then(|(limits, at)| limits.report(at)) {
                    keep_latest(&mut sink.limits, report);
                }
                // Some `token_count` records only carry rate limits: `info` is null.
                let Some(info) = payload.info else { return };
                let model = self.model.as_deref().unwrap_or("unknown");
                let request = info.last_token_usage.map_or(0, |last| last.input_tokens);
                if let Some(total) = info.total_token_usage {
                    sink.set_cumulative(&tiered_model(model, request), total.usage(), at);
                }
                if info.last_token_usage.is_some() {
                    sink.set_context(request, info.model_context_window, at);
                }
            }
            ("event_msg", "item_completed") => {
                let failed = payload.item.is_some_and(|item| {
                    matches!(item.kind.as_deref(), Some("CommandExecution" | "FileChange"))
                        && (item.exit_code.is_some_and(|code| code != 0) || item.status.as_deref() == Some("failed"))
                });
                if failed && self.open_calls > 0 {
                    self.failed = true;
                } else if failed {
                    sink.tool_result(None, true, at);
                }
            }
            ("response_item", "message") => {
                let texts = payload
                    .content
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|part| match part.kind.as_deref() {
                        Some("input_text" | "output_text") => part.text,
                        _ => None,
                    });
                match payload.role.as_deref() {
                    Some("user") => {
                        let prompt = texts.filter(|text| !is_markup(text)).collect::<Vec<_>>().join(" ");
                        sink.prompt(at, &prompt);
                    }
                    Some("assistant") => texts.for_each(|text| sink.reply(at, &text)),
                    _ => {}
                }
            }
            ("response_item", "custom_tool_call") => {
                self.open_calls += 1;
                let detail = payload
                    .input
                    .as_deref()
                    .and_then(|input| input.lines().find(|line| !line.trim().is_empty()));
                sink.tool_call(at, payload.call_id, payload.name.as_deref().unwrap_or("tool"), detail, None);
            }
            ("response_item", "function_call") => {
                self.open_calls += 1;
                let arguments = payload
                    .arguments
                    .as_deref()
                    .and_then(|text| serde_json::from_str::<serde_json::Map<String, Value>>(text).ok());
                let detail = arguments.as_ref().and_then(call_summary);
                sink.tool_call(
                    at,
                    payload.call_id,
                    payload.name.as_deref().unwrap_or("tool"),
                    detail.as_deref(),
                    None,
                );
            }
            ("response_item", "custom_tool_call_output" | "function_call_output") => {
                self.open_calls = self.open_calls.saturating_sub(1);
                sink.tool_result(payload.call_id.as_deref(), std::mem::take(&mut self.failed), at);
            }
            _ => {}
        }
    }
}

/// What Codex writes in place of an image it could not open (`protocol/src/models.rs`).
const UNREADABLE_IMAGE: &str = "Codex could not read the local image at ";

/// A text block Codex itself puts into the user's turn (`<environment_context>…`, `<image …>`, `</image>`, the note
/// about an image it could not read), not a prompt.
fn is_markup(text: &str) -> bool {
    let text = text.trim();
    let tag =
        text.starts_with('<') && text.ends_with('>') && text[1..].starts_with(|first: char| first.is_ascii_alphabetic() || first == '/');
    tag || text.starts_with(UNREADABLE_IMAGE)
}

fn call_summary(arguments: &serde_json::Map<String, Value>) -> Option<String> {
    summarize_input(arguments).or_else(|| {
        ["task_name", "message", "cmd", "name"].iter().find_map(|key| {
            arguments
                .get(*key)?
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_string)
        })
    })
}

/// What the first record of a rollout says about the thread.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Head {
    id: String,
    cwd: String,
    started_at: Option<u64>,
    version: Option<String>,
    /// Set for a thread another thread spawned.
    nickname: Option<String>,
}

fn read_head(path: &Path) -> Option<Head> {
    let record: Record = serde_json::from_slice(&first_line(path, HEAD_BYTES)?).ok()?;
    let payload = record.payload.filter(|_| record.kind.as_deref() == Some("session_meta"))?;
    Some(Head {
        id: payload.id.filter(|id| !id.is_empty())?,
        cwd: payload.cwd.unwrap_or_default(),
        started_at: payload.timestamp.as_deref().and_then(iso_ms),
        version: payload.cli_version,
        nickname: payload.agent_nickname.or(payload.agent_role).filter(|name| !name.is_empty()),
    })
}

/// The thread id a rollout's file name ends with: `rollout-<time>-<id>.jsonl[.zst]`.
fn thread_id(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(COMPRESSED).or_else(|| name.strip_suffix(ROLLOUT))?;
    let id = stem.get(stem.len().checked_sub(ID_CHARS)?..)?;
    (stem.starts_with("rollout-") && id.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-')).then_some(id)
}

/// Every rollout below `sessions/`, as `(thread id, path, compressed)`.
fn rollouts(home: &Path) -> Vec<(String, PathBuf, bool)> {
    let mut found = Vec::new();
    for (year, _) in dirs_in(&home.join("sessions")) {
        for (month, _) in dirs_in(&year) {
            for (day, _) in dirs_in(&month) {
                for (path, name) in files_in(&day, "") {
                    if let Some(id) = thread_id(&name) {
                        found.push((id.to_string(), path, name.ends_with(COMPRESSED)));
                    }
                }
            }
        }
    }
    found
}

/// `codex app-server` (the daemon Codex keeps running in the background, and what an editor starts) and
/// `codex mcp-server` sit in some folder for weeks without a session of their own there. The command line is
/// lowercase, one argument per line.
fn is_server(cmd: &str) -> bool {
    cmd.lines().skip(1).any(|arg| matches!(arg, "app-server" | "mcp-server"))
}

/// The threads that run now, as `(path, pid)`: those with a writer lock, then those a process without one must be
/// writing. Each process is used once, so an older thread of the folder does not come up next to the one it writes.
/// `threads` are the rollouts written since a process started; a subagent's rollout belongs to its parent's process.
fn running(processes: &[Proc], threads: &[Thread]) -> Vec<(usize, Option<u32>)> {
    let pick = |locked: bool| -> (Vec<usize>, Vec<Candidate>) {
        threads
            .iter()
            .enumerate()
            .filter(|(_, thread)| thread.locked == locked && (locked || thread.head.nickname.is_none()))
            .map(|(index, thread)| {
                let candidate = Candidate {
                    cwd: thread.head.cwd.clone(),
                    modified: thread.modified,
                };
                (index, candidate)
            })
            .unzip()
    };
    let (locked, candidates) = pick(true);
    // A subagent has a lock as well: its parent is the one the process is named for.
    let own: Vec<usize> = (0..locked.len())
        .filter(|at| threads[locked[*at]].head.nickname.is_none())
        .collect();
    let own_candidates: Vec<Candidate> = own.iter().map(|at| candidates[*at].clone()).collect();
    let claimed: HashMap<usize, u32> = match_sessions(processes, &own_candidates)
        .into_iter()
        .map(|(at, pid)| (locked[own[at]], pid))
        .collect();
    let mut found: Vec<(usize, Option<u32>)> = locked.iter().map(|index| (*index, claimed.get(index).copied())).collect();
    let taken: HashSet<u32> = claimed.into_values().collect();
    let free: Vec<Proc> = processes.iter().filter(|process| !taken.contains(&process.pid)).cloned().collect();
    let (open, candidates) = pick(false);
    found.extend(match_running(&free, &candidates).into_iter().map(|(at, pid)| (open[at], Some(pid))));
    found
}

struct Thread {
    head: Head,
    path: PathBuf,
    modified: u64,
    locked: bool,
}

/// Thread ids that have a writer: the `<id>.lock` names in `thread-writer-locks/`. The files are never opened.
fn locked(home: &Path) -> Vec<String> {
    files_in(&home.join("thread-writer-locks"), ".lock")
        .into_iter()
        .filter_map(|(_, name)| name.strip_suffix(".lock").map(str::to_string))
        .collect()
}

/// Thread names from `session_index.jsonl`: `{"id", "thread_name", "updated_at"}` per line, the last line of an id wins.
fn titles(home: &Path) -> HashMap<String, String> {
    #[derive(Deserialize)]
    struct Entry {
        id: Option<String>,
        thread_name: Option<String>,
    }
    let Ok(bytes) = fs::read(home.join("session_index.jsonl")) else {
        return HashMap::new();
    };
    bytes
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Entry>(line).ok())
        .filter_map(|entry| Some((entry.id?, entry.thread_name.filter(|name| !name.trim().is_empty())?)))
        .collect()
}

#[derive(Default)]
struct Listing {
    at: Option<Instant>,
    /// Uncompressed rollouts by thread id.
    plain: HashMap<String, PathBuf>,
    titles: HashMap<String, String>,
    index_stamp: Option<(u64, u64)>,
}

pub struct Codex {
    home: Option<PathBuf>,
    listing: Listing,
    /// First records already read, by path and file time.
    heads: HashMap<PathBuf, (u64, Option<Head>)>,
}

impl Codex {
    pub fn new() -> Self {
        Codex::at(tool_dir("CODEX_HOME", &[".codex"]))
    }

    pub fn at(home: Option<PathBuf>) -> Self {
        Codex {
            home,
            listing: Listing::default(),
            heads: HashMap::new(),
        }
    }

    fn list(&mut self, home: &Path) {
        if self.listing.at.is_some_and(|at| at.elapsed() < LIST_EVERY) {
            return;
        }
        self.listing.at = Some(Instant::now());
        self.listing.plain = rollouts(home)
            .into_iter()
            .filter(|(_, _, compressed)| !compressed)
            .map(|(id, path, _)| (id, path))
            .collect();
        let stamp = file_stamp(&home.join("session_index.jsonl"));
        if stamp != self.listing.index_stamp {
            self.listing.index_stamp = stamp;
            self.listing.titles = titles(home);
        }
        let plain: HashSet<&PathBuf> = self.listing.plain.values().collect();
        self.heads.retain(|path, _| plain.contains(path));
    }

    fn head(&mut self, path: &Path) -> Option<Head> {
        let modified = fs::metadata(path).map(|meta| modified_ms(&meta)).ok()?;
        match self.heads.get(path) {
            // A head that could not be read is tried again once the file changed: it may have been half written.
            Some((at, head)) if *at == modified || head.is_some() => head.clone(),
            _ => {
                let head = read_head(path);
                self.heads.insert(path.to_path_buf(), (modified, head.clone()));
                head
            }
        }
    }

    fn live(&self, head: Head, path: &Path, pid: Option<u32>) -> Live {
        Live {
            session_id: head.id,
            pid,
            cwd: head.cwd,
            name: head.nickname,
            started_at: head.started_at,
            status: None,
            status_since: None,
            version: head.version,
            kind: None,
            entrypoint: None,
            source: Source::Jsonl(path.to_path_buf()),
        }
    }
}

impl Default for Codex {
    fn default() -> Self {
        Codex::new()
    }
}

struct CodexReader<R: Reader> {
    inner: R,
    title: Option<String>,
}

impl<R: Reader> Reader for CodexReader<R> {
    fn refresh(&mut self, budget: u64, sink: &mut Stats) -> io::Result<()> {
        self.inner.refresh(budget, sink)?;
        if sink.title.is_none() {
            sink.title.clone_from(&self.title);
        }
        Ok(())
    }
}

impl Provider for Codex {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.home.clone()
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        let Some(home) = self.home.clone() else { return Vec::new() };
        let all = procs.of_tool("codex", &["@openai/codex"]);
        // A lock left behind by a crash has no process to go with it. A server may hold a real one, so it counts here.
        let Some(earliest) = all.iter().map(|process| process.started * 1000).min() else {
            return Vec::new();
        };
        let processes = procs.of_tool_with("codex", &["@openai/codex"], |cmd| !is_server(cmd));
        let since = processes.iter().map(|process| process.started * 1000).min();
        self.list(&home);
        let locks: HashSet<String> = locked(&home).into_iter().collect();
        let mut threads: Vec<Thread> = Vec::new();
        for (id, path) in self.listing.plain.clone() {
            let locked = locks.contains(&id);
            // A lock is enough next to a session's process: a thread just resumed has written nothing yet. With only a
            // server left it may be stale, so the rollout must be newer than the server.
            let after = match (locked, since) {
                (true, Some(_)) => 0,
                (true, None) => earliest,
                (false, Some(since)) => since,
                (false, None) => continue,
            };
            // There may be thousands of rollouts: only the ones that can be running are opened.
            let Some((_, modified)) = file_stamp(&path).filter(|(_, modified)| modified + START_SLACK_MS >= after) else {
                continue;
            };
            if let Some(head) = self.head(&path) {
                threads.push(Thread {
                    head,
                    path,
                    modified,
                    locked,
                });
            }
        }
        threads.sort_by(|a, b| a.path.cmp(&b.path));
        running(&processes, &threads)
            .into_iter()
            .map(|(index, pid)| self.live(threads[index].head.clone(), &threads[index].path, pid))
            .collect()
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &live.source else { return None };
        Some(Box::new(CodexReader {
            inner: JsonlReader::<CodexParser>::new(path.clone()),
            title: self.listing.titles.get(&live.session_id).cloned(),
        }))
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(home) = &self.home else { return Vec::new() };
        rollouts(home)
            .into_iter()
            .filter_map(|(id, path, _)| {
                let (size, modified) = file_stamp(&path)?;
                Some(Archived {
                    session_id: id,
                    source: Source::Jsonl(path),
                    modified,
                    size,
                })
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &archived.source else { return None };
        let title = self.home.as_ref().and_then(|home| titles(home).remove(&archived.session_id));
        if path.to_string_lossy().ends_with(COMPRESSED) {
            let inner = super::common::StreamReader::<CodexParser>::new(decompressed(path)?);
            return Some(Box::new(CodexReader { inner, title }));
        }
        Some(Box::new(CodexReader {
            inner: JsonlReader::<CodexParser>::new(path.clone()),
            title,
        }))
    }

    fn extensions(&self, project_dirs: &[PathBuf]) -> Vec<Extension> {
        let Some(home) = &self.home else { return Vec::new() };
        let mut items = extensions::read_only(home, ID, Scope::User, "user");
        items.extend(toml_agents(&home.join("agents"), Scope::User, "user"));
        if let Some(shared) = super::home().map(|home| home.join(".agents")) {
            items.extend(extensions::read_only(&shared, ID, Scope::User, "shared"));
        }
        for project in project_dirs {
            let owner = super::folder_name(&project.to_string_lossy());
            for folder in [".codex", ".agents"] {
                items.extend(extensions::read_only(&project.join(folder), ID, Scope::Project, &owner));
            }
            items.extend(toml_agents(&project.join(".codex").join("agents"), Scope::Project, &owner));
        }
        items
    }

    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("codex resume {session_id}"))
    }

    fn record_kinds(&self) -> Option<(&'static str, &'static [&'static str])> {
        Some((
            "type",
            &[
                "session_meta",
                "turn_context",
                "event_msg",
                "response_item",
                "compacted",
                "world_state",
                "token_usage_record",
            ],
        ))
    }
}

/// The text of a compressed rollout (one zstd frame), decompressed as it is read. `None` when the file does not
/// start like a zstd frame.
#[cfg(feature = "zstd")]
fn decompressed(path: &Path) -> Option<Box<dyn io::Read + Send>> {
    let file = fs::File::open(path).ok()?;
    let decoder = ruzstd::decoding::StreamingDecoder::new(io::BufReader::with_capacity(1 << 20, file)).ok()?;
    Some(Box::new(decoder))
}

#[cfg(not(feature = "zstd"))]
fn decompressed(_path: &Path) -> Option<Box<dyn io::Read + Send>> {
    None
}

/// Custom agents: `agents/<file>.toml` with `name` and `description` at the top level.
fn toml_agents(dir: &Path, scope: Scope, owner: &str) -> Vec<Extension> {
    files_in(dir, ".toml")
        .into_iter()
        .map(|(path, file)| {
            let text = fs::read_to_string(&path).unwrap_or_default();
            let name = toml_string(&text, "name").unwrap_or_else(|| file.trim_end_matches(".toml").to_string());
            extensions::entry(ID, Kind::Agent, &path, name, toml_string(&text, "description"), scope, owner)
        })
        .collect()
}

/// A top-level `key = "text"` of a TOML file. Tables and multi-line strings are left alone.
fn toml_string(text: &str, key: &str) -> Option<String> {
    text.lines()
        .take_while(|line| !line.trim_start().starts_with('['))
        .find_map(|line| {
            let value = line.trim().strip_prefix(key)?.trim_start().strip_prefix('=')?.trim();
            let value = value.strip_prefix('"')?.split('"').next()?;
            (!value.is_empty()).then(|| value.to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::super::common::testing::{read, temp};
    use super::*;

    const ID_1: &str = "01a00000-0000-7000-8000-000000000001";

    /// The synthetic rollout of the spec: every field name is real, every value is made up.
    fn rollout() -> String {
        [
            r#"{"timestamp":"2026-12-05T09:00:00.000Z","ordinal":0,"type":"session_meta","payload":{"id":"01a00000-0000-7000-8000-000000000001","session_id":"01a00000-0000-7000-8000-000000000001","timestamp":"2026-12-05T09:00:00.000Z","cwd":"/tmp/demo","originator":"codex-tui","cli_version":"0.169.0","source":"cli","model_provider":"openai","creator_user_id":"user-SECRET","creator_account_id":"acct-SECRET","git":{"branch":"main"}}}"#,
            r#"{"timestamp":"2026-12-05T09:00:01.000Z","ordinal":1,"type":"event_msg","payload":{"type":"task_started","turn_id":"t1","started_at":1796461201,"model_context_window":258400}}"#,
            r#"{"timestamp":"2026-12-05T09:00:01.100Z","ordinal":2,"type":"turn_context","payload":{"turn_id":"t1","cwd":"/tmp/demo","model":"gpt-6-astra","approval_policy":"on-request"}}"#,
            r#"{"timestamp":"2026-12-05T09:00:01.200Z","ordinal":3,"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>\n  <cwd>/tmp/demo</cwd>\n</environment_context>"},{"type":"input_text","text":"<image name=[Image #1]>"},{"type":"input_text","text":"Codex could not read the local image at `/tmp/a.png`: not found"},{"type":"input_text","text":"</image>"},{"type":"input_text","text":"list the files"}]}}"#,
            r#"{"timestamp":"2026-12-05T09:00:02.000Z","ordinal":4,"type":"response_item","payload":{"type":"custom_tool_call","status":"completed","call_id":"c1","name":"exec","input":"ls"}}"#,
            r#"{"timestamp":"2026-12-05T09:00:03.000Z","ordinal":5,"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"cache_write_input_tokens":0,"output_tokens":50,"reasoning_output_tokens":10,"total_tokens":1050},"last_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"cache_write_input_tokens":0,"output_tokens":50,"reasoning_output_tokens":10,"total_tokens":1050},"model_context_window":258400}}}"#,
            r#"{"timestamp":"2026-12-05T09:00:04.000Z","ordinal":6,"type":"event_msg","payload":{"type":"task_complete","turn_id":"t1","last_agent_message":"done","duration_ms":3000}}"#,
        ]
        .join("\n")
            + "\n"
    }

    fn parse(text: &str) -> Stats {
        read(&mut super::super::common::StreamReader::<CodexParser>::of(text))
    }

    #[test]
    fn reads_the_rollout_of_one_turn() {
        let stats = parse(&rollout());
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.cache_read, usage.output),
            (600, 400, 50),
            "cached input is not counted twice"
        );
        assert_eq!((stats.turns, stats.prompts, stats.tools), (1, 1, 1));
        assert_eq!(
            stats.last_prompt.as_deref(),
            Some("list the files"),
            "the environment block is not a prompt"
        );
        assert_eq!(stats.status_hint, Some("idle"), "task_complete ends the turn");
        assert_eq!(stats.model.as_deref(), Some("gpt-6-astra"));
        assert_eq!((stats.context_tokens, stats.context_window()), (Some(1000), 258_400));
        assert_eq!((stats.cwd.as_deref(), stats.branch.as_deref()), (Some("/tmp/demo"), Some("main")));
        assert_eq!(stats.permission_mode.as_deref(), Some("on-request"));
        assert_eq!(stats.events.back().map(|event| event.duration_ms), Some(Some(3000)));
        let (cost, partial) = stats.cost();
        assert!(!partial);
        assert!((cost.unwrap() - (600.0 * 10.0 + 400.0 * 1.0 + 50.0 * 50.0) / 1e6).abs() < 1e-12);
    }

    #[test]
    fn keeps_the_latest_running_total_and_skips_empty_token_counts() {
        let more = [
            r#"{"timestamp":"2026-12-05T09:05:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"t2"}}"#,
            r#"{"timestamp":"2026-12-05T09:05:01.000Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":3}}}}"#,
            r#"{"timestamp":"2026-12-05T09:05:02.000Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":301000,"cached_input_tokens":400,"output_tokens":150},"last_token_usage":{"input_tokens":300000,"cached_input_tokens":0,"output_tokens":100}}}}"#,
            r#"{"timestamp":"2026-12-05T09:05:02.500Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":301000,"cached_input_tokens":400,"output_tokens":150},"last_token_usage":{"input_tokens":300000,"cached_input_tokens":0,"output_tokens":100}}}}"#,
            r#"{"type":"mystery","payload":{"type":"nobody_knows","value":[1,2,3]}}"#,
            r#"{"timestamp":"2026-12-05T09:05:03.000Z","type":"response_item","payload":{"type":"function_call","name":"spawn_agent","namespace":"collaboration","call_id":"c2","arguments":"{\"task_name\":\"review\",\"message\":\"look\"}"}}"#,
            "not json at all",
        ]
        .join("\n");
        let stats = parse(&(rollout() + &more + "\n"));
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.cache_read, usage.output),
            (300_600, 400, 150),
            "the total replaces the one before; a repeated total adds nothing"
        );
        assert_eq!(stats.status_hint, Some("busy"), "a turn that started and did not end");
        assert_eq!(
            stats.running_tools(),
            vec!["spawn_agent"],
            "the first turn's call got no output but that turn ended"
        );
        // The request above 272K input tokens is priced at the long-context rate, the first one at the base rate.
        let long = (300_000.0 * 20.0 + 100.0 * 75.0) / 1e6;
        let base = (600.0 * 10.0 + 400.0 * 1.0 + 50.0 * 50.0) / 1e6;
        assert!((stats.cost().0.unwrap() - (long + base)).abs() < 1e-9);
        assert_eq!(
            stats.model.as_deref(),
            Some("gpt-6-astra"),
            "the session's model carries no tier mark"
        );
        assert_eq!(stats.events.back().map(|event| event.text.as_str()), Some("spawn_agent · review"));
    }

    #[test]
    fn counts_a_running_total_that_started_again_as_new() {
        // The rollout's total stands at 1000 input (400 of it cached) and 50 output. A thread taken up without its
        // earlier count reports its first request as the total again.
        let more = [
            r#"{"timestamp":"2026-12-05T09:10:00.000Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":300,"cached_input_tokens":100,"output_tokens":20},"last_token_usage":{"input_tokens":300,"cached_input_tokens":100,"output_tokens":20}}}}"#,
            r#"{"timestamp":"2026-12-05T09:11:00.000Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":700,"cached_input_tokens":300,"output_tokens":60},"last_token_usage":{"input_tokens":400,"cached_input_tokens":200,"output_tokens":40}}}}"#,
        ]
        .join("\n");
        let stats = parse(&(rollout() + &more + "\n"));
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.cache_read, usage.output),
            (600 + 200 + 200, 400 + 100 + 200, 50 + 20 + 40),
            "the lower total is new usage, not a total that shrank to nothing"
        );
    }

    #[test]
    fn flags_a_call_whose_command_failed() {
        let lines = [
            r#"{"timestamp":"2026-12-05T09:00:01.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"build it"}]}}"#,
            r#"{"timestamp":"2026-12-05T09:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"c1","name":"exec","input":"\nmake all\n"}}"#,
            r#"{"timestamp":"2026-12-05T09:00:03.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution","id":"i1","command":["make","all"],"exit_code":2,"status":"failed"}}}"#,
            r#"{"timestamp":"2026-12-05T09:00:04.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"c1","output":[{"type":"input_text","text":"error"}]}}"#,
            r#"{"timestamp":"2026-12-05T09:00:05.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"c2","name":"exec","input":"ls"}}"#,
            r#"{"timestamp":"2026-12-05T09:00:06.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution","id":"i2","exit_code":0,"status":"completed"}}}"#,
            r#"{"timestamp":"2026-12-05T09:00:07.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"c2","output":"ok"}}"#,
            r#"{"timestamp":"2026-12-05T09:00:08.000Z","type":"response_item","payload":{"type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"It does not build."}]}}"#,
        ]
        .join("\n");
        let stats = parse(&lines);
        assert_eq!((stats.tools, stats.tool_errors, stats.error_streak), (2, 1, 0));
        let flagged: Vec<_> = stats.events.iter().map(|event| (event.text.as_str(), event.error)).collect();
        assert_eq!(
            flagged,
            vec![
                ("build it", false),
                ("exec · make all", true),
                ("exec · ls", false),
                ("It does not build.", false)
            ]
        );
        assert!(stats.running_tools().is_empty());
    }

    #[test]
    fn reads_a_line_of_five_megabytes() {
        let big = format!(
            r#"{{"timestamp":"2026-12-05T09:00:02.500Z","type":"response_item","payload":{{"type":"custom_tool_call_output","call_id":"c1","output":[{{"type":"input_image","image_url":"data:image/png;base64,{}"}}]}}}}"#,
            "A".repeat(5 << 20)
        );
        let dir = temp("codex-big");
        let path = dir.join("rollout-2026-12-05T09-00-00-01a00000-0000-7000-8000-000000000001.jsonl");
        fs::write(&path, format!("{}{big}\n", rollout())).unwrap();
        let mut reader = JsonlReader::<CodexParser>::new(path);
        let mut stats = Stats::default();
        // Small budgets: the long line arrives over several calls and is parsed once it is whole.
        for _ in 0..12 {
            reader.refresh(1 << 20, &mut stats).unwrap();
        }
        assert_eq!((stats.tools, stats.usage().output), (1, 50));
        assert!(stats.running_tools().is_empty(), "the output inside the long line closed the call");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn never_reads_account_ids() {
        let dir = temp("codex-ids");
        let path = dir.join(format!("rollout-2026-12-05T09-00-00-{ID_1}.jsonl"));
        fs::write(&path, rollout()).unwrap();
        let head = read_head(&path).unwrap();
        assert_eq!(
            (head.id.as_str(), head.cwd.as_str(), head.version.as_deref()),
            (ID_1, "/tmp/demo", Some("0.169.0"))
        );
        assert!(!format!("{head:?}").contains("SECRET"));
        let stats = parse(&rollout());
        let seen = format!("{:?} {:?} {:?} {:?}", stats.events, stats.cwd, stats.title, stats.last_prompt);
        assert!(!seen.contains("SECRET"));
        fs::remove_dir_all(&dir).unwrap();
    }

    fn thread(id: &str, cwd: &str, modified: u64, locked: bool, nickname: Option<&str>) -> Thread {
        Thread {
            head: Head {
                id: id.into(),
                cwd: cwd.into(),
                nickname: nickname.map(str::to_string),
                ..Head::default()
            },
            path: PathBuf::from(id),
            modified,
            locked,
        }
    }

    #[test]
    fn a_process_runs_one_thread_and_it_is_the_parent() {
        let process = Proc {
            pid: 7,
            started: 1,
            cwd: Some(PathBuf::from("/work/app")),
        };
        let processes = [process];
        // The thread the process wrote before (`/new`) has no lock any more.
        let threads = [
            thread("before", "/work/app", 9_000, false, None),
            thread("now", "/work/app", 8_000, true, None),
        ];
        assert_eq!(running(&processes, &threads), [(1, Some(7))]);

        // The subagent writes while its parent waits for it.
        let threads = [
            thread("parent", "/work/app", 8_000, false, None),
            thread("child", "/work/app", 9_000, false, Some("scout")),
        ];
        assert_eq!(running(&processes, &threads), [(0, Some(7))]);

        // A thread that a server writes has a lock and no process of its own.
        assert_eq!(running(&[], &[thread("remote", "/work/app", 9_000, true, None)]), [(0, None)]);
    }

    #[test]
    fn a_background_server_is_not_a_session() {
        assert!(is_server("/opt/codex/bin/codex\napp-server\ndaemon\npid-update-loop"));
        assert!(is_server("codex\n-c\nmodel=x\nmcp-server"));
        assert!(!is_server("codex\nresume\n01a0"));
        assert!(!is_server("/opt/app-server/codex"));
    }

    #[test]
    fn lists_rollouts_locks_titles_and_agents_from_a_codex_home() {
        let home = temp("codex-home");
        let day = home.join("sessions").join("2026").join("12").join("05");
        fs::create_dir_all(&day).unwrap();
        let plain = day.join(format!("rollout-2026-12-05T09-00-00-{ID_1}.jsonl"));
        fs::write(&plain, rollout()).unwrap();
        let old = "01a00000-0000-7000-8000-000000000002";
        fs::write(day.join(format!("rollout-2026-11-01T09-00-00-{old}.jsonl.zst")), b"not zstd").unwrap();
        fs::write(day.join("notes.txt"), "x").unwrap();
        fs::create_dir_all(home.join("thread-writer-locks")).unwrap();
        fs::write(home.join("thread-writer-locks").join(format!("{ID_1}.lock")), "").unwrap();
        fs::write(home.join("thread-writer-locks").join(".coordination.lock"), "").unwrap();
        fs::write(
            home.join("session_index.jsonl"),
            format!("{{\"id\":\"{ID_1}\",\"thread_name\":\"Old name\",\"updated_at\":\"2026-12-05T09:00:00Z\"}}\n{{\"id\":\"{ID_1}\",\"thread_name\":\"List the files\"}}\nbroken\n"),
        )
        .unwrap();
        fs::create_dir_all(home.join("agents")).unwrap();
        fs::write(
            home.join("agents").join("reviewer.toml"),
            "name = \"reviewer\"\ndescription = \"Reviews a diff\"\nmodel = \"gpt-6-astra\"\n[mcp]\nname = \"inner\"\n",
        )
        .unwrap();
        fs::create_dir_all(home.join("skills").join("pdf")).unwrap();
        fs::write(home.join("skills").join("pdf").join("SKILL.md"), "---\nname: pdf\n---\n").unwrap();

        assert_eq!(
            locked(&home),
            vec![ID_1.to_string()],
            "lock names only, and not the coordination lock"
        );
        assert_eq!(titles(&home).get(ID_1).map(String::as_str), Some("List the files"));
        let mut codex = Codex::at(Some(home.clone()));
        assert!(codex.found());
        let archive = codex.archive();
        assert_eq!(archive.len(), 2);
        let recent = archive.iter().find(|item| item.session_id == ID_1).unwrap();
        let stats = read(codex.open_archived(recent).unwrap().as_mut());
        assert_eq!((stats.title.as_deref(), stats.usage().output), (Some("List the files"), 50));
        let compressed = archive.iter().find(|item| item.session_id == old).unwrap();
        assert!(codex.open_archived(compressed).is_none(), "a file that is not zstd is skipped");

        codex.list(&home);
        let head = codex.head(&plain).unwrap();
        let live = codex.live(head, &plain, None);
        assert_eq!(
            (live.session_id.as_str(), live.cwd.as_str(), live.status.as_deref()),
            (ID_1, "/tmp/demo", None)
        );
        assert_eq!(live.started_at, Some(1_796_461_200_000));
        let stats = read(codex.open(&live).unwrap().as_mut());
        assert_eq!(stats.title.as_deref(), Some("List the files"));
        assert_eq!(
            codex.resume_command(ID_1).as_deref(),
            Some("codex resume 01a00000-0000-7000-8000-000000000001")
        );

        let items: Vec<_> = codex
            .extensions(&[])
            .into_iter()
            .filter(|item| item.path.starts_with(&*home.to_string_lossy()))
            .collect();
        let names: Vec<_> = items
            .iter()
            .map(|item| (item.name.as_str(), item.kind, item.removable, item.agent.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![("pdf", Kind::Skill, false, "codex"), ("reviewer", Kind::Agent, false, "codex")]
        );
        assert_eq!(items[1].description.as_deref(), Some("Reviews a diff"));
        assert_eq!(thread_id("rollout-x.jsonl"), None);
        assert!(Codex::at(None).archive().is_empty());
        fs::remove_dir_all(&home).unwrap();
    }

    #[cfg(feature = "zstd")]
    #[test]
    fn reads_a_compressed_rollout() {
        use ruzstd::encoding::{CompressionLevel, compress_to_vec};
        let home = temp("codex-zst");
        let day = home.join("sessions").join("2026").join("11").join("01");
        fs::create_dir_all(&day).unwrap();
        let path = day.join(format!("rollout-2026-11-01T09-00-00-{ID_1}.jsonl.zst"));
        fs::write(&path, compress_to_vec(rollout().as_bytes(), CompressionLevel::Fastest)).unwrap();
        let codex = Codex::at(Some(home.clone()));
        let archive = codex.archive();
        let stats = read(codex.open_archived(&archive[0]).unwrap().as_mut());
        assert_eq!(
            (stats.usage().input, stats.prompts, stats.cwd.as_deref()),
            (600, 1, Some("/tmp/demo"))
        );
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn keeps_the_latest_plan_limits() {
        let line = |at: &str, limits: &str| {
            format!(r#"{{"timestamp":"{at}","type":"event_msg","payload":{{"type":"token_count","info":null,"rate_limits":{limits}}}}}"#)
        };
        let text = [
            line(
                "2026-12-05T09:00:00Z",
                r#"{"limit_id":"codex","limit_name":null,"primary":{"used_percent":3.5,"window_minutes":10080,"resets_at":1796800000},"secondary":null,"credits":{"balance":"9"},"plan_type":"x","rate_limit_reached_type":null}"#,
            ),
            line(
                "2026-12-05T09:10:00Z",
                r#"{"limit_id":"codex","primary":{"used_percent":120.0,"window_minutes":300,"resets_at":1796800009},"secondary":{"used_percent":8,"window_minutes":10080,"resets_at":null},"rate_limit_reached_type":"rate_limit_reached"}"#,
            ),
            line("2026-12-05T09:05:00Z", r#"{"limit_id":"codex","primary":{"used_percent":1.0}}"#),
            line("2026-12-05T09:11:00Z", r#"{"limit_id":"codex","primary":null}"#),
            line("2026-12-05T09:12:00Z", r#"{"limit_id":"codex","primary":{"used_percent":"odd"}}"#),
            r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":77.0}}}}"#.to_string(),
        ]
        .join("\n");
        let stats = parse(&(text + "\n"));
        assert_eq!(stats.limits.len(), 1);
        let limit = &stats.limits[0];
        assert_eq!((limit.id.as_str(), limit.at), ("codex", iso_ms("2026-12-05T09:10:00Z").unwrap()));
        assert!(limit.reached);
        let primary = limit.primary.unwrap();
        assert_eq!(
            (primary.used_percent, primary.window_minutes, primary.resets_at),
            (120.0, Some(300), Some(1_796_800_009_000))
        );
        assert_eq!(limit.secondary.unwrap().used_percent, 8.0);
    }

    #[test]
    fn reads_limits_next_to_token_totals() {
        let more = r#"{"timestamp":"2026-12-05T09:20:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":2000,"cached_input_tokens":400,"output_tokens":60}},"rate_limits":{"primary":{"used_percent":12.0,"window_minutes":10080,"resets_at":1796800000}}}}"#;
        let stats = parse(&(rollout() + more + "\n"));
        assert_eq!(stats.usage().output, 60);
        assert_eq!(stats.limits[0].id, "codex", "a record without an id is the main limit");
    }
}
