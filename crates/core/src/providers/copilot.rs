//! GitHub Copilot CLI: `session-state/<session id>/events.jsonl` and `workspace.yaml` under `$COPILOT_HOME` or
//! `~/.copilot` (the same on every OS). One `{type, id, timestamp, parentId, agentId?, data}` event per line.
//!
//! The CLI is closed source. The event names and the `data` fields read here come from the public, generated
//! schema of the Copilot SDK (`github/copilot-sdk`, `nodejs/src/generated/session-events.ts`): `session.start`
//! (`sessionId`, `startTime`, `selectedModel`, `reasoningEffort`, `copilotVersion`, `context.cwd`, `context.branch`),
//! `session.resume`, `session.model_change` (`newModel`), `user.message` (`content`), `assistant.message`
//! (`content`, `toolRequests[]{toolCallId, name, arguments}`), `assistant.turn_end`, `tool.execution_complete`
//! (`toolCallId`, `success`), `permission.requested` / `permission.completed`, `abort`, `session.error`,
//! `session.compaction_complete` (`success`, `preCompactionTokens`, `postCompactionTokens`) and `session.shutdown`
//! (`modelMetrics[model].usage{inputTokens, outputTokens, cacheReadTokens, cacheWriteTokens}`, `currentTokens`,
//! `usageAccountingWatermarks`). Events the schema marks ephemeral (`assistant.usage`, `session.idle`, …) are never
//! written, so there are no per-request tokens in the file. Only from the third-party parsers (ccusage, codeburn):
//! that `inputTokens` includes the cache reads and writes and `outputTokens` the reasoning; that a shutdown's
//! totals grow across resumes (each shutdown counts here as what it adds to the one before, and a smaller total
//! starts a new count); the `session.usage_record` receipts (`data.usage{model, …, accounting{sourceSessionId,
//! sequence}}`), which, once a session has one, its later shutdowns already include; and the `cwd` key of
//! `workspace.yaml`. `session-store.db` is not read.
//!
//! Tokens therefore arrive when a run of the CLI ends (or with each receipt) and land at that event's time. Copilot
//! bills premium requests, not tokens: a model without a list price shows no cost. Copilot keeps no record of
//! what runs: a session runs when a `copilot` process sits in its folder and its events were written since the
//! process started. The status is read off the latest events, so it is inferred.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::common::{Head, JsonlReader, LineParser, Sessions, dirs_in, file_stamp, first_record, iso_ms, number_at, read_head, text_at};
use super::{Archived, Live, Proc, ProcessTable, Provider, Reader, Source, folder_name, home};
use crate::extensions::{self, Extension, Scope};
use crate::pricing::Usage;
use crate::transcript::{Stats, summarize_input};

pub const ID: &str = "copilot";
const HEAD_BYTES: u64 = 1 << 20;
const YAML_BYTES: u64 = 64 << 10;

/// Tokens of one `usage` object. The input count includes the cache reads and writes.
fn usage_of(usage: &Value) -> Usage {
    let read = number_at(usage, &["cacheReadTokens"]).unwrap_or(0);
    let write = number_at(usage, &["cacheWriteTokens"]).unwrap_or(0);
    Usage {
        input: number_at(usage, &["inputTokens"])
            .unwrap_or(0)
            .saturating_sub(read.saturating_add(write)),
        output: number_at(usage, &["outputTokens"]).unwrap_or(0),
        cache_read: read,
        cache_write_5m: write,
        ..Usage::default()
    }
}

/// The model id the price list knows: without Copilot's `-1m` / `-1m-internal` marks, and with the dots of a
/// Claude version written as dashes (`claude-sonnet-4.6` → `claude-sonnet-4-6`).
fn model_name(raw: &str) -> String {
    let name = raw.trim();
    let name = name.strip_suffix("-internal").unwrap_or(name);
    let name = name.strip_suffix("-1m").unwrap_or(name);
    if name.starts_with("claude-") {
        name.replace('.', "-")
    } else {
        name.to_string()
    }
}

/// Whether a snapshot's totals include receipts: a positive `usageAccountingWatermarks` entry.
fn watermarked(data: &Value) -> bool {
    data.get("usageAccountingWatermarks")
        .and_then(Value::as_object)
        .is_some_and(|marks| marks.values().any(|mark| mark.as_u64().is_some_and(|mark| mark > 0)))
}

#[derive(Default)]
pub(crate) struct CopilotParser {
    session_id: Option<String>,
    /// The latest shutdown totals counted, by the model name as logged.
    totals: HashMap<String, Usage>,
    /// A receipt or a watermark was seen: later shutdown totals include the receipts and no longer count.
    receipts: bool,
    /// When the turn that runs started; `None` between turns.
    turn_started: Option<Option<u64>>,
    /// The latest reply asked for tools.
    called: bool,
}

impl CopilotParser {
    fn end_turn(&mut self, at: Option<u64>, sink: &mut Stats) {
        if let Some(started) = self.turn_started.take() {
            let duration = at.zip(started).map(|(end, start)| end.saturating_sub(start));
            sink.turn_done(at, duration);
        }
        self.called = false;
        sink.set_status("idle", at);
    }

    fn shutdown(&mut self, data: &Value, key: &str, at: Option<u64>, sink: &mut Stats) {
        if self.receipts || watermarked(data) {
            self.receipts = true;
            return;
        }
        let Some(models) = data.get("modelMetrics").and_then(Value::as_object) else {
            return;
        };
        for (logged, metric) in models {
            let Some(usage) = metric.get("usage") else { continue };
            let total = usage_of(usage);
            let before = self.totals.insert(logged.clone(), total).unwrap_or_default();
            let grew = total.input >= before.input
                && total.output >= before.output
                && total.cache_read >= before.cache_read
                && total.cache_write_5m >= before.cache_write_5m;
            let mut added = total;
            if grew {
                added.sub(&before);
            }
            if !added.is_empty() {
                sink.add_usage(&format!("shutdown:{key}:{logged}"), &model_name(logged), added, at);
            }
        }
        if let Some(tokens) = number_at(data, &["currentTokens"]) {
            sink.set_context(tokens, None, at);
        }
    }

    fn receipt(&mut self, record: &Value, at: Option<u64>, sink: &mut Stats) {
        let Some(usage) = record.get("data").and_then(|data| data.get("usage")) else {
            return;
        };
        let Some(model) = text_at(usage, &["model"]) else { return };
        let source = text_at(usage, &["accounting", "sourceSessionId"]);
        if let (Some(source), Some(mine)) = (source, self.session_id.as_deref())
            && source != mine
        {
            // Stored with the session it belongs to as well.
            return;
        }
        self.receipts = true;
        let sequence = number_at(usage, &["accounting", "sequence"]).filter(|sequence| *sequence > 0);
        let key = match (source, sequence) {
            (Some(source), Some(sequence)) => format!("receipt:{source}:{sequence}"),
            _ => format!(
                "receipt:{}",
                text_at(record, &["id"]).map_or_else(|| format!("{at:?}"), str::to_string)
            ),
        };
        sink.add_usage(&key, &model_name(model), usage_of(usage), at);
    }
}

impl LineParser for CopilotParser {
    fn line(&mut self, raw: &[u8], sink: &mut Stats) {
        let Ok(record) = serde_json::from_slice::<Value>(raw) else { return };
        let at = text_at(&record, &["timestamp"]).and_then(iso_ms);
        let kind = text_at(&record, &["type"]).unwrap_or_default();
        if kind == "session.usage_record" {
            self.receipt(&record, at, sink);
            return;
        }
        // Events of subagents: their usage is in the shutdown totals, their steps are not the session's.
        if record.get("agentId").is_some_and(|agent| !agent.is_null()) {
            return;
        }
        sink.touch(at);
        let empty = Value::Null;
        let data = record.get("data").unwrap_or(&empty);
        match kind {
            "session.start" | "session.resume" => {
                if let Some(id) = text_at(data, &["sessionId"]) {
                    self.session_id = Some(id.to_string());
                }
                if let Some(cwd) = text_at(data, &["context", "cwd"]) {
                    sink.cwd = Some(cwd.to_string());
                }
                if let Some(branch) = text_at(data, &["context", "branch"]) {
                    sink.branch = Some(branch.to_string());
                }
                if let Some(model) = text_at(data, &["selectedModel"]) {
                    sink.model = Some(model_name(model));
                }
                if let Some(effort) = text_at(data, &["reasoningEffort"]) {
                    sink.effort = Some(effort.to_string());
                }
            }
            "session.model_change" => {
                if let Some(model) = text_at(data, &["newModel"]) {
                    sink.model = Some(model_name(model));
                }
            }
            "user.message" => {
                if let Some(text) = text_at(data, &["content"]) {
                    sink.prompt(at, text);
                    self.turn_started = Some(at);
                    self.called = false;
                    sink.set_status("busy", at);
                }
            }
            "assistant.turn_start" => sink.set_status("busy", at),
            "assistant.message" => {
                if let Some(text) = text_at(data, &["content"]) {
                    sink.reply(at, text);
                }
                let requests = data.get("toolRequests").and_then(Value::as_array);
                self.called = false;
                for request in requests.into_iter().flatten() {
                    self.called = true;
                    let name = text_at(request, &["name"]).unwrap_or("tool");
                    let detail = request.get("arguments").and_then(Value::as_object).and_then(summarize_input);
                    let id = text_at(request, &["toolCallId"]).map(str::to_string);
                    sink.tool_call(at, id, name, detail.as_deref(), None);
                }
                if self.called {
                    self.turn_started.get_or_insert(at);
                }
                sink.set_status("busy", at);
            }
            "tool.execution_complete" => {
                let failed = data.get("success").and_then(Value::as_bool) == Some(false);
                sink.tool_result(text_at(data, &["toolCallId"]), failed, at);
                sink.set_status("busy", at);
            }
            "permission.requested" => sink.set_status("waiting", at),
            "permission.completed" => sink.set_status("busy", at),
            "assistant.turn_end" => {
                if self.called {
                    sink.set_status("busy", at);
                } else {
                    self.end_turn(at, sink);
                }
            }
            "abort" | "session.error" => self.end_turn(at, sink),
            "session.compaction_complete" => {
                if data.get("success").and_then(Value::as_bool) == Some(true) {
                    sink.compacted(
                        at,
                        number_at(data, &["preCompactionTokens"]),
                        number_at(data, &["postCompactionTokens"]),
                    );
                }
            }
            "session.usage_checkpoint" => {
                if watermarked(data) {
                    self.receipts = true;
                }
            }
            "session.shutdown" => {
                let key = text_at(&record, &["id"]).map_or_else(|| format!("{at:?}"), str::to_string);
                self.shutdown(data, &key, at, sink);
                self.end_turn(at, sink);
            }
            _ => {}
        }
    }
}

/// The value of a top-level `key: value` line of a small YAML file, plain or quoted.
fn yaml_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let value = line.strip_prefix(key)?.strip_prefix(':')?.trim();
        let value = if let Some(inner) = value.strip_prefix('"').and_then(|value| value.strip_suffix('"')) {
            let mut out = String::new();
            let mut chars = inner.chars();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    match chars.next() {
                        Some('\\') => out.push('\\'),
                        Some('"') => out.push('"'),
                        Some(other) => {
                            out.push('\\');
                            out.push(other);
                        }
                        None => out.push('\\'),
                    }
                } else {
                    out.push(c);
                }
            }
            out
        } else if let Some(inner) = value.strip_prefix('\'').and_then(|value| value.strip_suffix('\'')) {
            inner.replace("''", "'")
        } else {
            value.split(" #").next().unwrap_or(value).trim().to_string()
        };
        (!value.is_empty()).then_some(value)
    })
}

/// The session folder's events: `cwd` from `workspace.yaml`, else from the `session.start` event.
fn read_session_head(events: &Path) -> Option<Head> {
    let folder = events.parent()?;
    let session_id = folder.file_name()?.to_string_lossy().into_owned();
    let start = first_record(events, HEAD_BYTES).filter(|record| text_at(record, &["type"]) == Some("session.start"));
    let data = start.as_ref().and_then(|record| record.get("data"));
    let yaml = read_head(&folder.join("workspace.yaml"), YAML_BYTES).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let cwd = yaml
        .as_deref()
        .and_then(|text| yaml_value(text, "cwd"))
        .or_else(|| data.and_then(|data| text_at(data, &["context", "cwd"])).map(str::to_string))?;
    Some(Head {
        session_id,
        cwd,
        started_at: data
            .and_then(|data| text_at(data, &["startTime"]))
            .or_else(|| start.as_ref().and_then(|record| text_at(record, &["timestamp"])))
            .and_then(iso_ms),
        version: data.and_then(|data| text_at(data, &["copilotVersion"])).map(str::to_string),
        name: None,
    })
}

/// Every `events.jsonl` below `session-state/`.
fn event_files(state: &Path) -> Vec<PathBuf> {
    dirs_in(state)
        .into_iter()
        .map(|(dir, _)| dir.join("events.jsonl"))
        .filter(|path| path.is_file())
        .collect()
}

pub struct Copilot {
    dir: Option<PathBuf>,
    /// `~/.agents`, whose skills the CLI loads unless `$COPILOT_HOME` is set.
    shared: Option<PathBuf>,
    sessions: Sessions,
}

impl Copilot {
    pub fn new() -> Self {
        let custom = std::env::var_os("COPILOT_HOME").is_some_and(|dir| PathBuf::from(dir).is_absolute());
        Copilot {
            dir: super::tool_dir("COPILOT_HOME", &[".copilot"]),
            shared: if custom { None } else { home().map(|home| home.join(".agents")) },
            sessions: Sessions::default(),
        }
    }

    pub fn at(dir: Option<PathBuf>) -> Self {
        Copilot {
            dir,
            shared: None,
            sessions: Sessions::default(),
        }
    }

    fn state(&self) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join("session-state"))
    }

    fn running(&mut self, processes: &[Proc]) -> Vec<Live> {
        let Some(state) = self.state() else { return Vec::new() };
        self.sessions
            .running(processes, || event_files(&state), read_session_head, Source::Jsonl)
    }
}

impl Default for Copilot {
    fn default() -> Self {
        Copilot::new()
    }
}

impl Provider for Copilot {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        if self.state().is_none_or(|state| !state.is_dir()) {
            return Vec::new();
        }
        let processes = procs.of_tool("copilot", &["@github/copilot"]);
        self.running(&processes)
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &live.source else { return None };
        Some(Box::new(JsonlReader::<CopilotParser>::new(path.clone())))
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(state) = self.state() else { return Vec::new() };
        event_files(&state)
            .into_iter()
            .filter_map(|path| {
                let (size, modified) = file_stamp(&path)?;
                Some(Archived {
                    session_id: path.parent()?.file_name()?.to_string_lossy().into_owned(),
                    source: Source::Jsonl(path),
                    modified,
                    size,
                })
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &archived.source else { return None };
        Some(Box::new(JsonlReader::<CopilotParser>::new(path.clone())))
    }

    /// `~/.copilot/skills` and `~/.copilot/agents`, `~/.agents/skills`, and a project's `.github/skills` and
    /// `.github/agents` (Copilot CLI changelog).
    fn extensions(&self, project_dirs: &[PathBuf]) -> Vec<Extension> {
        let mut items = Vec::new();
        if let Some(dir) = &self.dir {
            items.extend(extensions::read_only(dir, ID, Scope::User, "user"));
        }
        if let Some(shared) = &self.shared {
            items.extend(extensions::read_only(shared, ID, Scope::User, "shared"));
        }
        for project in project_dirs {
            let owner = folder_name(&project.to_string_lossy());
            items.extend(extensions::read_only(&project.join(".github"), ID, Scope::Project, &owner));
        }
        items
    }

    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("copilot --resume {session_id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::StreamReader;
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    /// Field names from the SDK schema and the third-party fixtures; every value is made up.
    const EVENTS: &[&str] = &[
        r#"{"type":"session.start","id":"e1","timestamp":"2026-12-05T09:00:00.000Z","parentId":null,"data":{"sessionId":"s-1","version":1,"producer":"copilot-agent","copilotVersion":"1.0.90","startTime":"2026-12-05T09:00:00.000Z","selectedModel":"claude-sonnet-4.6","reasoningEffort":"high","context":{"cwd":"/tmp/demo","branch":"main"}}}"#,
        r#"{"type":"user.message","id":"e2","timestamp":"2026-12-05T09:00:01.000Z","parentId":"e1","data":{"content":"hello"}}"#,
        r#"{"type":"assistant.turn_start","id":"e3","timestamp":"2026-12-05T09:00:02.000Z","parentId":"e2","data":{"turnId":"0"}}"#,
        r#"{"type":"assistant.message","id":"e4","timestamp":"2026-12-05T09:00:03.000Z","parentId":"e3","data":{"messageId":"m1","content":"","toolRequests":[{"toolCallId":"c1","name":"bash","arguments":{"command":"ls"}}]}}"#,
        r#"{"type":"permission.requested","id":"e5","timestamp":"2026-12-05T09:00:03.500Z","parentId":"e4","data":{"requestId":"p1","permissionRequest":{"kind":"shell"}}}"#,
    ];

    const REST: &[&str] = &[
        r#"{"type":"permission.completed","id":"e6","timestamp":"2026-12-05T09:00:04.000Z","parentId":"e5","data":{"requestId":"p1","result":{"kind":"approved"}}}"#,
        r#"{"type":"tool.execution_complete","id":"e7","timestamp":"2026-12-05T09:00:05.000Z","parentId":"e6","data":{"toolCallId":"c1","success":false,"error":{"message":"exit 1"}}}"#,
        r#"{"type":"assistant.turn_end","id":"e8","timestamp":"2026-12-05T09:00:05.100Z","parentId":"e7","data":{"turnId":"0"}}"#,
        r#"{"type":"tool.execution_start","id":"x1","timestamp":"2026-12-05T09:00:05.200Z","parentId":"e8","agentId":"a1","data":{"toolCallId":"c9","toolName":"view"}}"#,
        r#"{"type":"assistant.message","id":"e9","timestamp":"2026-12-05T09:00:06.000Z","parentId":"e8","data":{"messageId":"m2","content":"The command failed."}}"#,
        r#"{"type":"assistant.turn_end","id":"e10","timestamp":"2026-12-05T09:00:06.100Z","parentId":"e9","data":{"turnId":"1"}}"#,
        r#"{"type":"something.new","id":"x2","timestamp":"2026-12-05T09:00:06.200Z","data":{"anything":[1]}}"#,
        "{ not json",
        r#"{"type":"session.shutdown","id":"e11","timestamp":"2026-12-05T09:10:00.000Z","data":{"shutdownType":"routine","sessionStartTime":1796461200000,"totalApiDurationMs":3000,"codeChanges":{},"currentTokens":1200,"modelMetrics":{"claude-sonnet-4.6-1m":{"requests":{"count":2,"cost":1},"usage":{"inputTokens":1000,"outputTokens":50,"cacheReadTokens":600,"cacheWriteTokens":100,"reasoningTokens":10}}}}}"#,
    ];

    fn parse(lines: &[&str]) -> Stats {
        read(&mut StreamReader::<CopilotParser>::of(&lines.join("\n")))
    }

    #[test]
    fn waits_for_a_permission_and_counts_tokens_only_at_the_shutdown() {
        let stats = parse(EVENTS);
        assert_eq!(stats.status_hint, Some("waiting"), "a permission request waits for the user");
        assert!(stats.usage().is_empty(), "no tokens before the shutdown");
        assert_eq!((stats.cwd.as_deref(), stats.branch.as_deref()), (Some("/tmp/demo"), Some("main")));
        assert_eq!(
            (stats.model.as_deref(), stats.effort.as_deref()),
            (Some("claude-sonnet-4-6"), Some("high"))
        );

        let lines: Vec<&str> = EVENTS.iter().chain(REST).copied().collect();
        let stats = parse(&lines);
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.cache_read, usage.cache_write_5m, usage.output),
            (300, 600, 100, 50),
            "the cache is taken out of the input"
        );
        assert_eq!(stats.model.as_deref(), Some("claude-sonnet-4-6"), "the -1m mark and the dots go");
        assert!(stats.cost().0.is_some(), "a listed model has a price");
        assert_eq!((stats.prompts, stats.turns, stats.tools, stats.tool_errors), (1, 1, 1, 1));
        assert_eq!(stats.status_hint, Some("idle"));
        assert_eq!(stats.context_tokens, Some(1200));
        let done: Vec<_> = stats.events.iter().filter(|event| event.text == "Turn finished").collect();
        assert_eq!(done.len(), 1, "the turn ends at the reply without tools, not at the shutdown again");
        let events: Vec<_> = stats.events.iter().map(|event| (event.text.as_str(), event.error)).collect();
        assert!(events.contains(&("bash · ls", true)));
        assert!(!events.iter().any(|(text, _)| text.contains("view")), "subagent steps are left out");
    }

    #[test]
    fn counts_what_each_shutdown_adds_and_stops_at_receipts() {
        let lines = [
            r#"{"type":"session.start","id":"s","timestamp":"2026-12-05T09:00:00.000Z","data":{"sessionId":"s-2"}}"#,
            r#"{"type":"session.shutdown","id":"d1","timestamp":"2026-12-05T09:10:00.000Z","data":{"modelMetrics":{"gpt-6-luna":{"usage":{"inputTokens":500,"outputTokens":40,"cacheReadTokens":300,"cacheWriteTokens":0}}}}}"#,
            r#"{"type":"session.resume","id":"r","timestamp":"2026-12-05T10:00:00.000Z","data":{"resumeTime":"2026-12-05T10:00:00.000Z","eventCount":3}}"#,
            r#"{"type":"session.shutdown","id":"d2","timestamp":"2026-12-05T10:10:00.000Z","data":{"modelMetrics":{"gpt-6-luna":{"usage":{"inputTokens":700,"outputTokens":60,"cacheReadTokens":400,"cacheWriteTokens":0}}}}}"#,
            r#"{"type":"session.usage_record","id":"u1","timestamp":"2026-12-05T11:00:00.000Z","data":{"usage":{"model":"gpt-6-luna","inputTokens":250,"outputTokens":30,"cacheReadTokens":200,"cacheWriteTokens":0,"accounting":{"sourceSessionId":"s-2","sequence":1}}}}"#,
            r#"{"type":"session.usage_record","id":"u2","timestamp":"2026-12-05T11:00:01.000Z","data":{"usage":{"model":"gpt-6-luna","inputTokens":999,"outputTokens":9,"accounting":{"sourceSessionId":"someone-else","sequence":1}}}}"#,
            r#"{"type":"session.shutdown","id":"d3","timestamp":"2026-12-05T11:10:00.000Z","data":{"usageAccountingWatermarks":{"s-2":1},"modelMetrics":{"gpt-6-luna":{"usage":{"inputTokens":950,"outputTokens":90,"cacheReadTokens":600,"cacheWriteTokens":0}}}}}"#,
        ];
        let usage = parse(&lines).usage();
        assert_eq!(
            (usage.input, usage.cache_read, usage.output),
            (300 + 50, 600, 90),
            "two shutdown legs plus one receipt; the receipt of another session and the covered shutdown do not count"
        );
        let reset = [
            r#"{"type":"session.shutdown","id":"d1","timestamp":"2026-12-05T09:10:00.000Z","data":{"modelMetrics":{"m":{"usage":{"inputTokens":500,"outputTokens":40,"cacheReadTokens":0,"cacheWriteTokens":0}}}}}"#,
            r#"{"type":"session.shutdown","id":"d2","timestamp":"2026-12-05T10:10:00.000Z","data":{"modelMetrics":{"m":{"usage":{"inputTokens":100,"outputTokens":10,"cacheReadTokens":0,"cacheWriteTokens":0}}}}}"#,
        ];
        let usage = parse(&reset).usage();
        assert_eq!((usage.input, usage.output), (600, 50), "a smaller total starts a new count");
        let stats = parse(&reset);
        assert_eq!(stats.cost(), (None, true), "a model without a list price has no cost");
    }

    #[test]
    fn reads_the_folder_from_workspace_yaml() {
        assert_eq!(yaml_value("id: x\ncwd: /tmp/demo\n", "cwd").as_deref(), Some("/tmp/demo"));
        assert_eq!(yaml_value("cwd: \"C:\\\\work\\\\app\"\n", "cwd").as_deref(), Some("C:\\work\\app"));
        assert_eq!(yaml_value("cwd: 'it''s'\n", "cwd").as_deref(), Some("it's"));
        assert_eq!(yaml_value("  cwd: nested\ncwdx: no\n", "cwd"), None);
        assert_eq!(model_name("claude-opus-4.7-1m-internal"), "claude-opus-4-7");
        assert_eq!(model_name("gpt-6.1-sol"), "gpt-6.1-sol");
    }

    #[test]
    fn lists_sessions_and_finds_the_running_one() {
        let dir = temp("copilot");
        let cwd = dir.join("project");
        let session = dir.join("session-state").join("s-1");
        fs::create_dir_all(&session).unwrap();
        fs::create_dir_all(&cwd).unwrap();
        fs::create_dir_all(dir.join("session-state").join("empty")).unwrap();
        fs::write(session.join("events.jsonl"), EVENTS.join("\n") + "\n").unwrap();
        fs::write(
            session.join("workspace.yaml"),
            format!("id: s-1\ncwd: '{}'\nsummary: x\n", cwd.to_string_lossy()),
        )
        .unwrap();

        let mut copilot = Copilot::at(Some(dir.clone()));
        assert!(copilot.found());
        let archive = copilot.archive();
        assert_eq!(archive.len(), 1);
        assert_eq!(archive[0].session_id, "s-1");
        assert_eq!(read(copilot.open_archived(&archive[0]).unwrap().as_mut()).prompts, 1);
        let process = Proc {
            pid: 42,
            started: 1,
            cwd: Some(cwd.clone()),
        };
        let lives = copilot.running(&[process]);
        assert_eq!(lives.len(), 1);
        assert_eq!(
            (lives[0].session_id.as_str(), lives[0].pid, lives[0].status.as_deref()),
            ("s-1", Some(42), None)
        );
        assert_eq!(
            (lives[0].started_at, lives[0].version.as_deref()),
            (Some(1_796_461_200_000), Some("1.0.90"))
        );
        assert!(copilot.running(&[]).is_empty());
        assert_eq!(copilot.resume_command("s-1").as_deref(), Some("copilot --resume s-1"));
        assert!(Copilot::at(None).archive().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
