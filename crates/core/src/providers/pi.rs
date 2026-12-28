//! pi (`@earendil-works/pi-coding-agent`): one JSONL file per session, `sessions/--<cwd>--/<time>_<session id>.jsonl`
//! below the agent folder `$PI_CODING_AGENT_DIR`, else `~/.pi/agent` (the same on Windows, macOS and Linux: the home
//! folder is `%USERPROFILE%` or `$HOME`). `$PI_CODING_AGENT_SESSION_DIR` moves the sessions to a folder of their own,
//! where the files lie flat; both layouts are listed.
//!
//! Verified in upstream source (badlogic/pi-mono, `packages/coding-agent`): `docs/session-format.md` and
//! `src/core/session-manager.ts` (the header `{type: "session", version, id, timestamp, cwd}`, entries
//! `{type, id, parentId, timestamp}`: `message`, `model_change{modelId}`, `thinking_level_change{thinkingLevel}`,
//! `usage{model, usage}`, `compaction{tokensBefore}`, `session_info{name}`; the file name), `docs/message-types.md`
//! (`user{content}`, `assistant{content[] of text / thinking / toolCall{id, name, arguments}, model, usage{input,
//! output, cacheRead, cacheWrite, cacheWrite1h?}, stopReason}`, `toolResult{toolCallId, isError}`), `src/config.ts`
//! (folders and variables), `src/core/cache-stats.ts` (the prompt is `input + cacheRead + cacheWrite`, so `input` is
//! the non-cached part already and `cacheWrite1h` a subset of `cacheWrite`), `docs/cli.md` (`--session <id>`) and
//! `package.json` (the `pi` command, also built as a standalone `pi` binary). Nothing rests on third-party parsers.
//!
//! Every reply carries its usage, so tokens land at the reply's time. The usage of compaction and branch summaries
//! and the nested usage of tool results name no model; they are not counted. pi keeps no record of what runs: a
//! session runs when a `pi` process sits in its folder and the file was written since the process started. The
//! status is read off the latest entries, so it is inferred; pi asks for no approvals, so it is never `waiting`.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::common::{Head, JsonlReader, LineParser, Sessions, dirs_in, file_stamp, files_in, first_record, iso_ms, number_at, text_at};
use super::{Archived, Live, ProcessTable, Provider, Reader, Source};
use crate::pricing::Usage;
use crate::transcript::{Stats, summarize_input};

pub const ID: &str = "pi";
const HEAD_BYTES: u64 = 1 << 20;
/// Tools whose `path` argument names a file they change.
const EDIT_TOOLS: &[&str] = &["write", "edit"];

/// Tokens of one `usage` object: `input` is already the part that was not cached.
fn usage_of(usage: &Value) -> Usage {
    let written = number_at(usage, &["cacheWrite"]).unwrap_or(0);
    let hour = number_at(usage, &["cacheWrite1h"]).unwrap_or(0).min(written);
    Usage {
        input: number_at(usage, &["input"]).unwrap_or(0),
        output: number_at(usage, &["output"]).unwrap_or(0),
        cache_read: number_at(usage, &["cacheRead"]).unwrap_or(0),
        cache_write_5m: written - hour,
        cache_write_1h: hour,
    }
}

/// The text of a user message: a string or a list of `{type: "text", text}` parts.
fn user_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter(|part| text_at(part, &["type"]) == Some("text"))
            .filter_map(|part| text_at(part, &["text"]))
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

#[derive(Default)]
pub(crate) struct PiParser {
    /// When the turn that runs started; `None` between turns.
    turn_started: Option<Option<u64>>,
}

impl PiParser {
    fn end_turn(&mut self, at: Option<u64>, sink: &mut Stats) {
        if let Some(started) = self.turn_started.take() {
            sink.turn_done(at, at.zip(started).map(|(end, start)| end.saturating_sub(start)));
        }
        sink.set_status("idle", at);
    }

    fn message(&mut self, record: &Value, message: &Value, at: Option<u64>, sink: &mut Stats) {
        match text_at(message, &["role"]).unwrap_or_default() {
            "user" => {
                let prompt = user_text(message.get("content"));
                if !prompt.trim().is_empty() {
                    sink.prompt(at, &prompt);
                    self.turn_started = Some(at);
                    sink.set_status("busy", at);
                }
            }
            "assistant" => {
                for block in message.get("content").and_then(Value::as_array).into_iter().flatten() {
                    match text_at(block, &["type"]).unwrap_or_default() {
                        "text" => sink.reply(at, text_at(block, &["text"]).unwrap_or_default()),
                        "toolCall" => {
                            let name = text_at(block, &["name"]).unwrap_or("tool");
                            let args = block.get("arguments").and_then(Value::as_object);
                            let detail = args.and_then(summarize_input);
                            let edited = args
                                .filter(|_| EDIT_TOOLS.contains(&name))
                                .and_then(|args| args.get("path")?.as_str());
                            sink.tool_call(at, text_at(block, &["id"]).map(str::to_string), name, detail.as_deref(), edited);
                        }
                        _ => {}
                    }
                }
                let model = text_at(message, &["model"]);
                if let Some(usage) = message.get("usage").filter(|usage| usage.is_object()) {
                    let usage = usage_of(usage);
                    let key = text_at(record, &["id"]).map_or_else(|| format!("{at:?}"), str::to_string);
                    sink.add_usage(&key, model.unwrap_or("unknown"), usage, at);
                    sink.set_context(
                        usage.input + usage.cache_read + usage.cache_write_5m + usage.cache_write_1h,
                        None,
                        at,
                    );
                } else if let Some(model) = model {
                    sink.model = Some(model.to_string());
                }
                if let Some(level) = text_at(message, &["thinkingLevel"]) {
                    sink.effort = Some(level.to_string());
                }
                match text_at(message, &["stopReason"]).unwrap_or_default() {
                    "stop" | "length" | "error" | "aborted" => self.end_turn(at, sink),
                    _ => {
                        // `toolUse`, `deferred`, or a reason added later: the session goes on.
                        self.turn_started.get_or_insert(at);
                        sink.set_status("busy", at);
                    }
                }
            }
            "toolResult" => {
                let failed = message.get("isError").and_then(Value::as_bool) == Some(true);
                sink.tool_result(text_at(message, &["toolCallId"]), failed, at);
                sink.set_status("busy", at);
            }
            _ => {}
        }
    }
}

impl LineParser for PiParser {
    fn line(&mut self, raw: &[u8], sink: &mut Stats) {
        let Ok(record) = serde_json::from_slice::<Value>(raw) else { return };
        let at = text_at(&record, &["timestamp"]).and_then(iso_ms);
        sink.touch(at);
        match text_at(&record, &["type"]).unwrap_or_default() {
            "session" => {
                if let Some(cwd) = text_at(&record, &["cwd"]) {
                    sink.cwd = Some(cwd.to_string());
                }
            }
            "message" => {
                if let Some(message) = record.get("message") {
                    self.message(&record, message, at, sink);
                }
            }
            "model_change" => {
                if let Some(model) = text_at(&record, &["modelId"]) {
                    sink.model = Some(model.to_string());
                }
            }
            "thinking_level_change" => {
                if let Some(level) = text_at(&record, &["thinkingLevel"]) {
                    sink.effort = Some(level.to_string());
                }
            }
            "usage" => {
                // Usage outside the conversation (cache warming, extensions): counted, but not the session's model.
                if let (Some(model), Some(usage)) = (text_at(&record, &["model"]), record.get("usage")) {
                    let current = sink.model.take();
                    let key = text_at(&record, &["id"]).map_or_else(|| format!("usage:{at:?}"), str::to_string);
                    sink.add_usage(&key, model, usage_of(usage), at);
                    sink.model = current.or_else(|| sink.model.take());
                }
            }
            "compaction" => sink.compacted(at, number_at(&record, &["tokensBefore"]), None),
            "session_info" => {
                if let Some(name) = text_at(&record, &["name"]).map(str::trim).filter(|name| !name.is_empty()) {
                    sink.title = Some(name.to_string());
                }
            }
            _ => {}
        }
    }
}

/// The session id of a file called `<time>_<session id>.jsonl`.
fn id_of(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let (_, id) = stem.split_once('_')?;
    (!id.is_empty()).then(|| id.to_string())
}

fn read_head(path: &Path) -> Option<Head> {
    let record = first_record(path, HEAD_BYTES).filter(|record| text_at(record, &["type"]) == Some("session"))?;
    Some(Head {
        session_id: text_at(&record, &["id"]).map(str::to_string).or_else(|| id_of(path))?,
        cwd: text_at(&record, &["cwd"])?.to_string(),
        started_at: text_at(&record, &["timestamp"]).and_then(iso_ms),
        version: None,
        name: None,
    })
}

/// Every session file: in the folder of each working folder, and flat in a folder of `$PI_CODING_AGENT_SESSION_DIR`.
fn session_files(sessions: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = files_in(sessions, ".jsonl").into_iter().map(|(path, _)| path).collect();
    for (folder, _) in dirs_in(sessions) {
        files.extend(files_in(&folder, ".jsonl").into_iter().map(|(path, _)| path));
    }
    files
}

pub struct Pi {
    /// The folder that holds the sessions.
    dir: Option<PathBuf>,
    sessions: Sessions,
}

impl Pi {
    pub fn new() -> Self {
        let own = std::env::var_os("PI_CODING_AGENT_SESSION_DIR")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute());
        Pi::at(own.or_else(|| super::tool_dir("PI_CODING_AGENT_DIR", &[".pi", "agent"]).map(|dir| dir.join("sessions"))))
    }

    /// `dir` is the folder that holds the sessions.
    pub fn at(dir: Option<PathBuf>) -> Self {
        Pi {
            dir,
            sessions: Sessions::default(),
        }
    }
}

impl Default for Pi {
    fn default() -> Self {
        Pi::new()
    }
}

impl Provider for Pi {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        let Some(dir) = self.dir.clone().filter(|dir| dir.is_dir()) else {
            return Vec::new();
        };
        let processes = procs.of_tool("pi", &["@earendil-works/pi-coding-agent", "@mariozechner/pi-coding-agent"]);
        self.sessions.running(&processes, || session_files(&dir), read_head, Source::Jsonl)
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &live.source else { return None };
        Some(Box::new(JsonlReader::<PiParser>::new(path.clone())))
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(dir) = &self.dir else { return Vec::new() };
        session_files(dir)
            .into_iter()
            .filter_map(|path| {
                let (size, modified) = file_stamp(&path)?;
                Some(Archived {
                    session_id: id_of(&path)?,
                    source: Source::Jsonl(path),
                    modified,
                    size,
                })
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &archived.source else { return None };
        Some(Box::new(JsonlReader::<PiParser>::new(path.clone())))
    }

    /// `pi --session <id>`: "Opens a session by file path or full/partial ID, and resumes it in its working
    /// directory" (`packages/coding-agent/docs/cli.md`).
    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("pi --session {session_id}"))
    }

    fn record_kinds(&self) -> Option<(&'static str, &'static [&'static str])> {
        Some((
            "type",
            &[
                "session",
                "message",
                "model_change",
                "thinking_level_change",
                "usage",
                "compaction",
                "session_info",
            ],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Proc;
    use super::super::common::StreamReader;
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    /// A synthetic session: every field name is from the format documents, every value is made up.
    const SESSION: &[&str] = &[
        r#"{"type":"session","version":3,"id":"s-1","timestamp":"2026-12-05T09:00:00.000Z","cwd":"/tmp/demo"}"#,
        r#"{"type":"message","id":"a0","parentId":null,"timestamp":"2026-12-05T09:00:00.500Z","message":{"role":"system","content":"","sections":{"preamble":"…"},"timestamp":1796461200500}}"#,
        r#"{"type":"message","id":"a1","parentId":"a0","timestamp":"2026-12-05T09:00:01.000Z","message":{"role":"user","content":"fix the build","timestamp":1796461201000}}"#,
        r#"{"type":"message","id":"a2","parentId":"a1","timestamp":"2026-12-05T09:00:03.000Z","message":{"role":"assistant","content":[{"type":"thinking","thinking":"look first"},{"type":"toolCall","id":"c1","name":"edit","arguments":{"path":"src/a.rs","oldText":"x","newText":"y"}},{"type":"toolCall","id":"c2","name":"bash","arguments":{"command":"cargo build"}}],"api":"anthropic-messages","provider":"anthropic","model":"claude-sonnet-4-6","thinkingLevel":"high","usage":{"input":300,"output":50,"cacheRead":600,"cacheWrite":100,"cacheWrite1h":40,"totalTokens":1050,"cost":{"input":9,"output":9,"cacheRead":9,"cacheWrite":9,"total":36}},"stopReason":"toolUse","timestamp":1796461203000}}"#,
        r#"{"type":"message","id":"a3","parentId":"a2","timestamp":"2026-12-05T09:00:04.000Z","message":{"role":"toolResult","toolCallId":"c1","toolName":"edit","content":[{"type":"text","text":"ok"}],"isError":false,"timestamp":1796461204000}}"#,
        r#"{"type":"message","id":"a4","parentId":"a3","timestamp":"2026-12-05T09:00:05.000Z","message":{"role":"toolResult","toolCallId":"c2","toolName":"bash","content":[{"type":"text","text":"error[E0308]"}],"isError":true,"timestamp":1796461205000}}"#,
    ];

    const REST: &[&str] = &[
        r#"{"type":"message","id":"a5","parentId":"a4","timestamp":"2026-12-05T09:00:09.000Z","message":{"role":"assistant","content":[{"type":"text","text":"The build fails on a type error."}],"model":"claude-sonnet-4-6","usage":{"input":20,"output":10,"cacheRead":1000,"cacheWrite":0,"totalTokens":1030},"stopReason":"stop","timestamp":1796461209000}}"#,
        r#"{"type":"usage","id":"u1","parentId":"a5","timestamp":"2026-12-05T09:00:10.000Z","kind":"cache_warm","provider":"anthropic","model":"claude-haiku-4-5","usage":{"input":0,"output":0,"cacheRead":5000,"cacheWrite":0,"totalTokens":5000}}"#,
        r#"{"type":"session_info","id":"i1","parentId":"u1","timestamp":"2026-12-05T09:00:11.000Z","name":"Fix the build"}"#,
        r#"{"type":"something_new","id":"x1","timestamp":"2026-12-05T09:00:12.000Z","data":{"anything":[1]}}"#,
        r#"{"type":"message","id":"x2","timestamp":"2026-12-05T09:00:12.500Z","message":{"role":"brand_new_role","content":5}}"#,
        "{ not json",
        r#"{"type":"compaction","id":"k1","parentId":"i1","timestamp":"2026-12-05T09:00:13.000Z","summary":"…","firstKeptEntryId":"a5","tokensBefore":1030}"#,
    ];

    fn parse(lines: &[&str]) -> Stats {
        read(&mut StreamReader::<PiParser>::of(&lines.join("\n")))
    }

    #[test]
    fn counts_the_usage_of_each_reply_with_the_cache_apart() {
        let stats = parse(SESSION);
        let usage = stats.usage();
        assert_eq!(
            (
                usage.input,
                usage.output,
                usage.cache_read,
                usage.cache_write_5m,
                usage.cache_write_1h
            ),
            (300, 50, 600, 60, 40),
            "the input is the non-cached part already; the one-hour writes are part of the writes"
        );
        assert_eq!(stats.context_tokens, Some(1000));
        assert_eq!((stats.prompts, stats.tools, stats.tool_errors), (1, 2, 1));
        assert_eq!(stats.status_hint, Some("busy"), "a tool result is followed by the model");
        assert_eq!(
            (stats.cwd.as_deref(), stats.model.as_deref(), stats.effort.as_deref()),
            (Some("/tmp/demo"), Some("claude-sonnet-4-6"), Some("high"))
        );
        let events: Vec<_> = stats.events.iter().map(|event| (event.text.as_str(), event.error)).collect();
        assert_eq!(
            events,
            [("fix the build", false), ("edit · src/a.rs", false), ("bash · cargo build", true)],
            "the system message and the thinking are not shown"
        );
        assert!(stats.cost().0.is_some_and(|cost| cost < 1.0), "the tool's own cost is not used");
    }

    #[test]
    fn ends_the_turn_at_a_stop_and_tolerates_what_it_does_not_know() {
        let lines: Vec<&str> = SESSION.iter().chain(REST).copied().collect();
        let stats = parse(&lines);
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.output, usage.cache_read),
            (320, 60, 6600),
            "usage entries count too"
        );
        assert_eq!(
            stats.model.as_deref(),
            Some("claude-sonnet-4-6"),
            "cache warming does not change the model"
        );
        assert_eq!((stats.status_hint, stats.title.as_deref()), (Some("idle"), Some("Fix the build")));
        let done: Vec<_> = stats
            .events
            .iter()
            .filter(|event| event.text == "Turn finished")
            .map(|event| event.duration_ms)
            .collect();
        assert_eq!(done, [Some(8000)], "timed from the prompt");
        assert_eq!(stats.context_tokens, None, "a compaction leaves the size open");
        assert!(stats.running_tools().is_empty());

        let next = [
            r#"{"type":"message","id":"b1","timestamp":"2026-12-05T09:05:00.000Z","message":{"role":"user","content":[{"type":"text","text":"again"},{"type":"image","data":"…","mimeType":"image/png"}]}}"#,
        ];
        let lines: Vec<&str> = lines.iter().chain(next.iter()).copied().collect();
        let stats = parse(&lines);
        assert_eq!((stats.status_hint, stats.last_prompt.as_deref()), (Some("busy"), Some("again")));
    }

    #[test]
    fn lists_sessions_in_both_layouts_and_finds_the_running_one() {
        let dir = temp("pi");
        let cwd = dir.join("project");
        let folder = dir.join("--tmp-demo--");
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(&cwd).unwrap();
        let header = format!(
            r#"{{"type":"session","version":3,"id":"s-1","timestamp":"2026-12-05T09:00:00.000Z","cwd":{}}}"#,
            serde_json::json!(cwd.to_string_lossy())
        );
        let body: Vec<&str> = std::iter::once(header.as_str()).chain(SESSION[1..].iter().copied()).collect();
        fs::write(folder.join("2026-12-05T09-00-00-000Z_s-1.jsonl"), body.join("\n") + "\n").unwrap();
        fs::write(dir.join("2026-12-05T08-00-00-000Z_s-0.jsonl"), SESSION[0].to_string() + "\n").unwrap();
        fs::write(folder.join("notes.txt"), "x").unwrap();

        let mut pi = Pi::at(Some(dir.clone()));
        assert!(pi.found());
        let mut archive = pi.archive();
        archive.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        let ids: Vec<_> = archive.iter().map(|item| item.session_id.as_str()).collect();
        assert_eq!(ids, ["s-0", "s-1"]);
        assert_eq!(read(pi.open_archived(&archive[1]).unwrap().as_mut()).tools, 2);

        let process = Proc {
            pid: 42,
            started: 1,
            cwd: Some(cwd.clone()),
        };
        let lives = pi.sessions.running(&[process], || session_files(&dir), read_head, Source::Jsonl);
        assert_eq!(lives.len(), 1);
        assert_eq!(
            (lives[0].session_id.as_str(), lives[0].pid, lives[0].status.as_deref()),
            ("s-1", Some(42), None)
        );
        assert_eq!(lives[0].started_at, Some(1_796_461_200_000));
        assert!(pi.discover(&mut ProcessTable::default()).is_empty(), "no pi process runs here");
        assert_eq!(pi.resume_command("s-1").as_deref(), Some("pi --session s-1"));
        assert_eq!(id_of(Path::new("2026-12-05T09-00-00-000Z_my_id.jsonl")).as_deref(), Some("my_id"));
        assert_eq!(id_of(Path::new("no-id.jsonl")), None);
        assert!(Pi::at(None).archive().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
