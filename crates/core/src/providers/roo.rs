//! Roo Code CLI (`roo`, `@roo-code/cli`): one folder per task, `tasks/<task id>/`, below the global storage of its
//! VS Code stand-in, `~/.vscode-mock/global-storage` (the same on Windows, macOS and Linux; there is no variable). In
//! it, two documents rewritten as a whole:
//! - `history_item.json`, `{id, parentTaskId?, ts, task, tokensIn, tokensOut, cacheWrites, cacheReads, totalCost,
//!   workspace, mode, status}`, the task's totals;
//! - `ui_messages.json`, the timeline: `[{ts, type: "say" | "ask", say?, ask?, text?, partial?, contextCondense?}]`.
//!
//! Verified in upstream source (RooCodeInc/Roo-Code): `apps/cli/src/lib/task-history/index.ts` (the storage folder),
//! `apps/cli/src/index.ts` (`--session-id <id>` resumes a task), `apps/cli/package.json` and `apps/cli/install.sh`
//! (the `roo` command), `packages/types/src/history.ts` (history item), `packages/types/src/message.ts` (message
//! kinds; asks that leave the task idle and asks that need the user), `src/core/task-persistence/` (file names), and,
//! fetched upstream, `packages/vscode-shim/src/utils/paths.ts` (`~/.vscode-mock/global-storage`),
//! `packages/core/src/message-utils/consolidateTokenUsage.ts` (each finished `api_req_started` holds the request's
//! `tokensIn, tokensOut, cacheWrites, cacheReads`, and `tokensIn` includes the cache, so it is subtracted) and
//! `src/core/task/Task.ts`. Nothing rests on third-party parsers.
//!
//! Tokens are read per request from the timeline, at the request's time; the history item's totals are used, at the
//! task's last time, only when the timeline has none. Roo records no model name with a task (only the name of a
//! provider profile), so usage is booked under `unknown` and shows no cost; `totalCost` is not used. Roo keeps no
//! record of what runs (`status` — `active`, `completed`, `delegated` — tells how a task stands with its subtasks,
//! not whether a process runs it, and top-level tasks may have none): a task runs when a `roo` process sits in
//! its folder and its timeline was written since the process started. The status is read off the latest messages,
//! so it is inferred: the asks Roo itself calls interactive (a question, a tool, a command, an MCP call) wait for the
//! user, though the CLI approves tools on its own unless started with `--require-approval`.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::common::{Head, MAX_DOC, Sessions, dirs_in, file_stamp, number_at, text_at, time_ms};
use super::{Archived, Live, Proc, ProcessTable, Provider, Reader, Source, home};
use crate::pricing::Usage;
use crate::transcript::Stats;

pub const ID: &str = "roo";
const ITEM: &str = "history_item.json";
const MESSAGES: &str = "ui_messages.json";
/// A history item is a few KB; one far larger is not one.
const MAX_ITEM: u64 = 4 << 20;
/// Roo writes no model name: what usage is booked under.
const MODEL: &str = "unknown";
/// Tools that change the file at `path`.
const EDIT_TOOLS: &[&str] = &["editedExistingFile", "appliedDiff", "newFileCreated"];
/// Asks after which the task is idle (`idleAsks` and `resumableAsks` upstream).
const IDLE_ASKS: &[&str] = &[
    "completion_result",
    "api_req_failed",
    "resume_completed_task",
    "mistake_limit_reached",
    "auto_approval_max_req_reached",
    "resume_task",
];
/// Asks that need the user (`interactiveAsks` upstream).
const WAITING_ASKS: &[&str] = &["followup", "command", "tool", "use_mcp_server"];

fn read_item(path: &Path) -> Option<Value> {
    let (size, _) = file_stamp(path)?;
    if size > MAX_ITEM {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// The tokens of one request or of the task: the input count includes the cache reads and writes.
fn usage_of(value: &Value, input: &str, output: &str) -> Usage {
    let read = number_at(value, &["cacheReads"]).unwrap_or(0);
    let written = number_at(value, &["cacheWrites"]).unwrap_or(0);
    Usage {
        input: number_at(value, &[input]).unwrap_or(0).saturating_sub(read + written),
        output: number_at(value, &[output]).unwrap_or(0),
        cache_read: read,
        cache_write_5m: written,
        ..Usage::default()
    }
}

/// Puts a task's history item and timeline into `sink`.
fn parse(item: Option<&Value>, messages: &[u8], sink: &mut Stats) {
    if let Some(item) = item {
        if let Some(cwd) = text_at(item, &["workspace"]) {
            sink.cwd = Some(cwd.to_string());
        }
        sink.touch(item.get("ts").and_then(time_ms));
    }
    let messages = match serde_json::from_slice::<Value>(messages) {
        Ok(Value::Array(messages)) => messages,
        _ => Vec::new(),
    };
    let mut counted = false;
    let mut turn_started: Option<Option<u64>> = None;
    // The tool call that runs: from its ask to the next request.
    let mut open_tool: Option<String> = None;
    for (index, message) in messages.iter().enumerate() {
        let at = message.get("ts").and_then(time_ms);
        sink.touch(at);
        let partial = message.get("partial").and_then(Value::as_bool) == Some(true);
        let text = text_at(message, &["text"]).unwrap_or_default();
        match (
            text_at(message, &["type"]).unwrap_or_default(),
            text_at(message, &["say"]),
            text_at(message, &["ask"]),
        ) {
            ("say", Some("text"), _) if index == 0 => {
                sink.prompt(at, text);
                turn_started = Some(at);
                sink.set_status("busy", at);
            }
            ("say", Some("user_feedback"), _) => {
                sink.prompt(at, text);
                turn_started = Some(at);
                sink.set_status("busy", at);
            }
            ("say", Some("text" | "completion_result"), _) => {
                if !partial {
                    sink.reply(at, text);
                }
                sink.set_status("busy", at);
            }
            ("say", Some("api_req_started"), _) => {
                if let Some(id) = open_tool.take() {
                    sink.tool_result(Some(&id), false, at);
                }
                if let Ok(request) = serde_json::from_str::<Value>(text)
                    && request.get("tokensIn").is_some()
                {
                    counted = true;
                    let key = at.map_or_else(|| format!("request:{index}"), |at| at.to_string());
                    sink.add_usage(&key, MODEL, usage_of(&request, "tokensIn", "tokensOut"), at);
                    if let Some(tokens) = number_at(&request, &["tokensIn"]) {
                        sink.set_context(tokens, None, at);
                    }
                }
                sink.set_status("busy", at);
            }
            ("say", Some("error" | "diff_error" | "rooignore_error"), _) => {
                if let Some(id) = open_tool.take() {
                    sink.tool_result(Some(&id), true, at);
                }
            }
            ("say", Some("condense_context"), _) => {
                if let Some(condense) = message.get("contextCondense") {
                    sink.compacted(
                        at,
                        number_at(condense, &["prevContextTokens"]),
                        number_at(condense, &["newContextTokens"]),
                    );
                }
            }
            ("ask", _, Some(ask)) => {
                if !partial && matches!(ask, "tool" | "command" | "use_mcp_server") && open_tool.is_none() {
                    let id = at.map_or_else(|| format!("tool:{index}"), |at| at.to_string());
                    let call = serde_json::from_str::<Value>(text).ok();
                    let (name, detail) = match ask {
                        "command" => ("execute_command", Some(text)),
                        "tool" => (
                            call.as_ref().and_then(|call| text_at(call, &["tool"])).unwrap_or("tool"),
                            call.as_ref().and_then(|call| text_at(call, &["path"])),
                        ),
                        _ => ("use_mcp_server", call.as_ref().and_then(|call| text_at(call, &["toolName"]))),
                    };
                    let edited = detail.filter(|_| EDIT_TOOLS.contains(&name));
                    sink.tool_call(at, Some(id.clone()), name, detail, edited);
                    open_tool = Some(id);
                }
                if IDLE_ASKS.contains(&ask) {
                    if let Some(started) = turn_started.take() {
                        sink.turn_done(at, at.zip(started).map(|(end, start)| end.saturating_sub(start)));
                    }
                    sink.set_status("idle", at);
                } else if WAITING_ASKS.contains(&ask) && !partial {
                    sink.set_status("waiting", at);
                } else {
                    sink.set_status("busy", at);
                }
            }
            _ => {}
        }
    }
    if !counted && let Some(item) = item {
        let total = usage_of(item, "tokensIn", "tokensOut");
        if !total.is_empty() {
            sink.set_cumulative(MODEL, total, item.get("ts").and_then(time_ms));
        }
    }
}

/// Size and time of the history item (if there is one) and of the timeline.
type Stamp = (Option<(u64, u64)>, (u64, u64));

/// Reads a task's history item and timeline again whenever either changed.
struct RooReader {
    item: PathBuf,
    messages: PathBuf,
    stamp: Option<Stamp>,
}

impl RooReader {
    fn of(messages: &Path) -> Option<Box<dyn Reader>> {
        Some(Box::new(RooReader {
            item: messages.parent()?.join(ITEM),
            messages: messages.to_path_buf(),
            stamp: None,
        }))
    }
}

impl Reader for RooReader {
    fn refresh(&mut self, _budget: u64, sink: &mut Stats) -> io::Result<()> {
        let messages = file_stamp(&self.messages).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let stamp = (file_stamp(&self.item), messages);
        if self.stamp == Some(stamp) {
            return Ok(());
        }
        if messages.0 > MAX_DOC {
            return Err(io::Error::other("session document is too large"));
        }
        let bytes = std::fs::read(&self.messages)?;
        *sink = Stats::default();
        parse(read_item(&self.item).as_ref(), &bytes, sink);
        self.stamp = Some(stamp);
        Ok(())
    }
}

/// The task of a timeline, from the history item next to it.
fn read_head(messages: &Path) -> Option<Head> {
    let folder = messages.parent()?;
    let item = read_item(&folder.join(ITEM))?;
    Some(Head {
        session_id: text_at(&item, &["id"])
            .map(str::to_string)
            .or_else(|| Some(folder.file_name()?.to_string_lossy().into_owned()))?,
        cwd: text_at(&item, &["workspace"])?.to_string(),
        started_at: None,
        version: None,
        name: None,
    })
}

/// The timeline of every task folder that has one.
fn timelines(tasks: &Path) -> Vec<PathBuf> {
    dirs_in(tasks)
        .into_iter()
        .map(|(folder, _)| folder.join(MESSAGES))
        .filter(|path| path.is_file())
        .collect()
}

pub struct Roo {
    /// The global storage folder, which holds `tasks/`.
    dir: Option<PathBuf>,
    sessions: Sessions,
}

impl Roo {
    pub fn new() -> Self {
        Roo::at(home().map(|home| home.join(".vscode-mock").join("global-storage")))
    }

    /// `dir` is the global storage folder, which holds `tasks/`.
    pub fn at(dir: Option<PathBuf>) -> Self {
        Roo {
            dir,
            sessions: Sessions::default(),
        }
    }

    fn tasks(&self) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join("tasks"))
    }

    fn running(&mut self, processes: &[Proc]) -> Vec<Live> {
        let Some(tasks) = self.tasks() else { return Vec::new() };
        self.sessions.running(processes, || timelines(&tasks), read_head, Source::JsonDoc)
    }
}

impl Default for Roo {
    fn default() -> Self {
        Roo::new()
    }
}

impl Provider for Roo {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        if self.tasks().is_none_or(|tasks| !tasks.is_dir()) {
            return Vec::new();
        }
        let processes = procs.of_short_tool("roo", &["@roo-code"]);
        self.running(&processes)
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::JsonDoc(path) = &live.source else { return None };
        RooReader::of(path)
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(tasks) = self.tasks() else { return Vec::new() };
        timelines(&tasks)
            .into_iter()
            .filter_map(|path| {
                let (size, modified) = file_stamp(&path)?;
                Some(Archived {
                    session_id: path.parent()?.file_name()?.to_string_lossy().into_owned(),
                    source: Source::JsonDoc(path),
                    modified,
                    size,
                })
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::JsonDoc(path) = &archived.source else { return None };
        RooReader::of(path)
    }

    /// `roo --session-id <id>`: "Resume a specific task by session ID" (`apps/cli/src/index.ts`), in the task's
    /// workspace.
    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("roo --session-id {session_id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    const AT: u64 = 1_796_461_200_000;

    /// A synthetic timeline: every field name is from the upstream types, every value is made up.
    fn timeline(rest: &[&str]) -> String {
        let mut messages = vec![
            r#"{"ts": 1796461200000, "type": "say", "say": "text", "text": "fix the build"}"#.to_string(),
            r#"{"ts": 1796461201000, "type": "say", "say": "api_req_started", "text": "{\"apiProtocol\":\"anthropic\",\"tokensIn\":1000,\"tokensOut\":50,\"cacheWrites\":100,\"cacheReads\":600,\"cost\":9.9}"}"#.to_string(),
            r#"{"ts": 1796461202000, "type": "say", "say": "reasoning", "text": "look first"}"#.to_string(),
            r#"{"ts": 1796461203000, "type": "ask", "ask": "tool", "text": "{\"tool\":\"appliedDiff\",\"path\":\"src/a.rs\",\"diff\":\"…\"}"}"#.to_string(),
            r#"{"ts": 1796461204000, "type": "say", "say": "api_req_started", "text": "{\"apiProtocol\":\"anthropic\",\"tokensIn\":1200,\"tokensOut\":20,\"cacheWrites\":0,\"cacheReads\":1100}"}"#.to_string(),
            r#"{"ts": 1796461205000, "type": "ask", "ask": "command", "text": "cargo build"}"#.to_string(),
            r#"{"ts": 1796461206000, "type": "say", "say": "command_output", "text": "error[E0308]"}"#.to_string(),
            r#"{"ts": 1796461206500, "type": "say", "say": "error", "text": "The command failed."}"#.to_string(),
        ];
        messages.extend(rest.iter().map(|line| line.to_string()));
        format!("[{}]", messages.join(","))
    }

    const DONE: &[&str] = &[
        r#"{"ts": 1796461208000, "type": "say", "say": "api_req_started", "text": "{\"apiProtocol\":\"anthropic\"}"}"#,
        r#"{"ts": 1796461209000, "type": "say", "say": "completion_result", "text": "The build fails on a type error."}"#,
        r#"{"ts": 1796461209500, "type": "ask", "ask": "completion_result", "text": ""}"#,
        r#"{"ts": 1796461209600, "type": "say", "say": "something_new", "text": "x"}"#,
        r#"{"ts": "soon", "type": 5}"#,
    ];

    fn item(cwd: &str) -> Value {
        serde_json::json!({
            "id": "t-1", "number": 1, "ts": AT + 9_500, "task": "fix the build", "tokensIn": 2200, "tokensOut": 70,
            "cacheWrites": 100, "cacheReads": 1700, "totalCost": 99.0, "size": 1, "workspace": cwd, "mode": "code",
            "status": "active", "brand_new_field": [1]
        })
    }

    fn parse_text(item: Option<&Value>, text: &str) -> Stats {
        let mut stats = Stats::default();
        parse(item, text.as_bytes(), &mut stats);
        stats
    }

    #[test]
    fn counts_each_request_without_the_cache_in_the_input() {
        let stats = parse_text(Some(&item("/tmp/demo")), &timeline(DONE));
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.output, usage.cache_read, usage.cache_write_5m),
            (300 + 100, 70, 1700, 100),
            "the input count includes the cache; a request without counts adds nothing"
        );
        assert_eq!(stats.context_tokens, Some(1200));
        assert_eq!((stats.prompts, stats.turns, stats.tools, stats.tool_errors), (1, 1, 2, 1));
        assert_eq!(stats.status_hint, Some("idle"), "a completion ends the task");
        assert_eq!((stats.cwd.as_deref(), stats.model.as_deref()), (Some("/tmp/demo"), Some("unknown")));
        assert_eq!(stats.cost(), (None, true), "no model name, so no cost; totalCost is not used");
        let events: Vec<_> = stats.events.iter().map(|event| (event.text.as_str(), event.error)).collect();
        assert_eq!(
            events,
            [
                ("fix the build", false),
                ("appliedDiff · src/a.rs", false),
                ("execute_command · cargo build", true),
                ("The build fails on a type error.", false),
                ("Turn finished", false)
            ]
        );
        assert_eq!(stats.events.back().and_then(|event| event.duration_ms), Some(9500));
    }

    #[test]
    fn waits_for_an_answer_and_falls_back_to_the_task_totals() {
        let question = [r#"{"ts": 1796461208000, "type": "ask", "ask": "followup", "text": "{\"question\":\"Which crate?\"}"}"#];
        let stats = parse_text(None, &timeline(&question));
        assert_eq!(stats.status_hint, Some("waiting"));
        let streaming = [r#"{"ts": 1796461208000, "type": "ask", "ask": "followup", "text": "Which", "partial": true}"#];
        assert_eq!(parse_text(None, &timeline(&streaming)).status_hint, Some("busy"));

        let stats = parse_text(Some(&item("/tmp/demo")), "[]");
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.output, usage.cache_read),
            (400, 70, 1700),
            "the history item's totals when the timeline has none"
        );
        assert_eq!(stats.last_activity, Some(AT + 9_500));
        let stats = parse_text(Some(&item("/tmp/demo")), "{ not json");
        assert_eq!(
            (stats.prompts, stats.usage().input),
            (0, 400),
            "a broken timeline leaves the totals"
        );
    }

    #[test]
    fn lists_tasks_and_finds_the_running_one() {
        let dir = temp("roo");
        let cwd = dir.join("project");
        let task = dir.join("tasks").join("t-1");
        fs::create_dir_all(&task).unwrap();
        fs::create_dir_all(&cwd).unwrap();
        fs::create_dir_all(dir.join("tasks").join("no-timeline")).unwrap();
        fs::write(dir.join("tasks").join("_index.json"), "{}").unwrap();
        fs::write(task.join(ITEM), item(&cwd.to_string_lossy()).to_string()).unwrap();
        fs::write(task.join(MESSAGES), timeline(DONE)).unwrap();
        fs::write(task.join("api_conversation_history.json"), "[]").unwrap();

        let mut roo = Roo::at(Some(dir.clone()));
        assert!(roo.found());
        let archive = roo.archive();
        assert_eq!(archive.len(), 1);
        assert_eq!(archive[0].session_id, "t-1");
        let mut reader = roo.open_archived(&archive[0]).unwrap();
        let stats = read(reader.as_mut());
        assert_eq!((stats.usage().output, stats.cwd.as_deref()), (70, Some(&*cwd.to_string_lossy())));
        let mut again = Stats::default();
        reader.refresh(0, &mut again).unwrap();
        assert_eq!(again.prompts, 0, "unchanged files are not read again");

        let process = Proc {
            pid: 42,
            started: 1,
            cwd: Some(cwd.clone()),
        };
        let lives = roo.running(&[process]);
        assert_eq!(lives.len(), 1);
        assert_eq!(
            (lives[0].session_id.as_str(), lives[0].pid, lives[0].status.as_deref()),
            ("t-1", Some(42), None)
        );
        assert_eq!(lives[0].source, Source::JsonDoc(task.join(MESSAGES)));
        assert!(roo.running(&[]).is_empty());
        assert_eq!(roo.resume_command("t-1").as_deref(), Some("roo --session-id t-1"));
        assert!(Roo::at(None).archive().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
