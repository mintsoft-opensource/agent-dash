//! Factory Droid (`droid`): one JSONL file per session, `sessions/<folder>/<session id>.jsonl` under `$FACTORY_DIR`,
//! else `~/.factory` (the same on Windows, macOS and Linux: the home folder is `%USERPROFILE%` or `$HOME`), and next
//! to it `<session id>.settings.json`, rewritten as a whole.
//!
//! Droid is closed source: everything here rests on third-party parsers only, codeburn (`src/providers/droid.ts`,
//! `tests/providers/droid.test.ts`, `docs/providers/droid.md`) and ccusage (`rust/adapters/droid`). From them: the
//! folder and `$FACTORY_DIR` (codeburn), the first record `{type: "session_start", id, title, cwd}`, records
//! `{type: "message", id, timestamp, message{role, content[] of text / tool_use{name, input}}}`, user texts that
//! start with `<system-reminder>` being no prompt, the tool names (`Execute`, `Edit`, `Create`, `AskUser`, …), and
//! the settings `{model, providerLock, tokenUsage{inputTokens, outputTokens, cacheCreationTokens, cacheReadTokens,
//! thinkingTokens}}`, a running total of the session in which the input does not include the cache and the output
//! does not include the thinking (both parsers price the thinking as output, so it is added to it here). Not
//! confirmed by either parser and read only when present: the ids of tool calls and the Anthropic-shaped results
//! `tool_result{tool_use_id, is_error}` in user messages.
//!
//! Tokens exist only as the session's total: whatever the total grew by since it was last read lands at the
//! session's latest record. The model is the settings' `model`, as written (`custom:…` models have no list price).
//! Droid keeps no record of what runs: a session runs when a `droid` process sits in its folder and its file was
//! written since the process started. The status is read off the latest records, so it is inferred; it is
//! `waiting` only while an `AskUser` call has no result. No resume command is offered: none could be verified.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::common::{Head, JsonlReader, LineParser, Sessions, dirs_in, file_stamp, files_in, first_record, iso_ms, number_at, text_at};
use super::{Archived, Live, Proc, ProcessTable, Provider, Reader, Source};
use crate::pricing::Usage;
use crate::transcript::{Stats, summarize_input};

pub const ID: &str = "droid";
const HEAD_BYTES: u64 = 1 << 20;
/// A settings file is a few KB; one far larger is not one.
const MAX_SETTINGS: u64 = 4 << 20;
/// Tools whose `file_path` argument names a file they change.
const EDIT_TOOLS: &[&str] = &["Edit", "MultiEdit", "Create"];
/// The tool that puts a question to the user.
const ASK: &str = "AskUser";

#[derive(Default)]
pub(crate) struct DroidParser {
    /// When the turn that runs started; `None` between turns.
    turn_started: Option<Option<u64>>,
    /// Calls of the latest reply that wait for a result, and whether one of them asks the user.
    open: Vec<String>,
    asks: bool,
}

impl DroidParser {
    fn user(&mut self, blocks: &[Value], at: Option<u64>, sink: &mut Stats) {
        let mut texts = Vec::new();
        for block in blocks {
            match text_at(block, &["type"]).unwrap_or_default() {
                "text" => texts.extend(text_at(block, &["text"]).filter(|text| !text.starts_with("<system-reminder>"))),
                "tool_result" => {
                    let id = text_at(block, &["tool_use_id"]);
                    let failed = block.get("is_error").and_then(Value::as_bool) == Some(true);
                    sink.tool_result(id, failed, at);
                    self.open.retain(|open| Some(open.as_str()) != id);
                    if self.open.is_empty() {
                        self.asks = false;
                    }
                }
                _ => {}
            }
        }
        let prompt = texts.join(" ");
        if !prompt.trim().is_empty() {
            sink.prompt(at, &prompt);
            self.turn_started = Some(at);
            self.open.clear();
            self.asks = false;
        }
        sink.set_status(if self.asks { "waiting" } else { "busy" }, at);
    }

    fn assistant(&mut self, blocks: &[Value], at: Option<u64>, sink: &mut Stats) {
        let mut called = false;
        for block in blocks {
            match text_at(block, &["type"]).unwrap_or_default() {
                "text" => sink.reply(at, text_at(block, &["text"]).unwrap_or_default()),
                "tool_use" => {
                    called = true;
                    let name = text_at(block, &["name"]).unwrap_or("tool");
                    let input = block.get("input").and_then(Value::as_object);
                    let detail = input.and_then(summarize_input);
                    let edited = input
                        .filter(|_| EDIT_TOOLS.contains(&name))
                        .and_then(|input| input.get("file_path")?.as_str());
                    let id = text_at(block, &["id"]).map(str::to_string);
                    if let Some(id) = &id {
                        self.open.push(id.clone());
                    }
                    self.asks |= name == ASK;
                    sink.tool_call(at, id, name, detail.as_deref(), edited);
                }
                _ => {}
            }
        }
        if called {
            self.turn_started.get_or_insert(at);
            sink.set_status(if self.asks { "waiting" } else { "busy" }, at);
        } else {
            if let Some(started) = self.turn_started.take() {
                sink.turn_done(at, at.zip(started).map(|(end, start)| end.saturating_sub(start)));
            }
            self.open.clear();
            self.asks = false;
            sink.set_status("idle", at);
        }
    }
}

impl LineParser for DroidParser {
    fn line(&mut self, raw: &[u8], sink: &mut Stats) {
        let Ok(record) = serde_json::from_slice::<Value>(raw) else { return };
        let at = text_at(&record, &["timestamp"]).and_then(iso_ms);
        sink.touch(at);
        match text_at(&record, &["type"]).unwrap_or_default() {
            "session_start" => {
                if let Some(cwd) = text_at(&record, &["cwd"]) {
                    sink.cwd = Some(cwd.to_string());
                }
                if let Some(title) = text_at(&record, &["title"]).map(str::trim).filter(|title| !title.is_empty()) {
                    sink.title = Some(title.to_string());
                }
            }
            "message" => {
                let Some(message) = record.get("message") else { return };
                let blocks = message.get("content").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
                match text_at(message, &["role"]).unwrap_or_default() {
                    "user" => self.user(blocks, at, sink),
                    "assistant" => self.assistant(blocks, at, sink),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

/// The session's model and running total from its settings, if they hold any tokens.
fn read_settings(path: &Path) -> Option<(String, Usage)> {
    let (size, _) = file_stamp(path)?;
    if size > MAX_SETTINGS {
        return None;
    }
    let settings: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let tokens = settings.get("tokenUsage")?;
    let usage = Usage {
        input: number_at(tokens, &["inputTokens"]).unwrap_or(0),
        output: number_at(tokens, &["outputTokens"])
            .unwrap_or(0)
            .saturating_add(number_at(tokens, &["thinkingTokens"]).unwrap_or(0)),
        cache_read: number_at(tokens, &["cacheReadTokens"]).unwrap_or(0),
        cache_write_5m: number_at(tokens, &["cacheCreationTokens"]).unwrap_or(0),
        ..Usage::default()
    };
    let model = text_at(&settings, &["model"]).map(str::trim).filter(|model| !model.is_empty());
    (!usage.is_empty()).then(|| (model.unwrap_or("unknown").to_string(), usage))
}

/// The settings next to a session file.
fn settings_of(transcript: &Path) -> Option<PathBuf> {
    let stem = transcript.file_stem()?.to_string_lossy();
    Some(transcript.with_file_name(format!("{stem}.settings.json")))
}

/// Follows a session file and books what the total in its settings grew by at the session's latest record.
struct DroidReader {
    lines: JsonlReader<DroidParser>,
    settings: Option<PathBuf>,
    total: Option<(String, Usage)>,
}

impl DroidReader {
    fn of(transcript: &Path) -> Box<dyn Reader> {
        Box::new(DroidReader {
            lines: JsonlReader::new(transcript.to_path_buf()),
            settings: settings_of(transcript),
            total: None,
        })
    }
}

impl Reader for DroidReader {
    fn refresh(&mut self, budget: u64, sink: &mut Stats) -> io::Result<()> {
        self.lines.refresh(budget, sink)?;
        // The settings file is a few hundred bytes and is rewritten in place, often with the same size within one
        // timestamp tick, so it is read again on every refresh instead of trusting its size and modified time.
        self.total = self.settings.as_deref().and_then(read_settings);
        // Booked again after the transcript was read from the start, which also starts `sink` over.
        if let Some((model, total)) = &self.total {
            sink.set_cumulative(model, *total, sink.last_activity);
        }
        Ok(())
    }
}

fn read_head(path: &Path) -> Option<Head> {
    let record = first_record(path, HEAD_BYTES).filter(|record| text_at(record, &["type"]) == Some("session_start"))?;
    Some(Head {
        session_id: path.file_stem()?.to_string_lossy().into_owned(),
        cwd: text_at(&record, &["cwd"])?.to_string(),
        started_at: None,
        version: None,
        name: text_at(&record, &["title"]).map(str::to_string),
    })
}

/// Every session file below `sessions/`.
fn transcripts(sessions: &Path) -> Vec<PathBuf> {
    dirs_in(sessions)
        .into_iter()
        .flat_map(|(folder, _)| files_in(&folder, ".jsonl"))
        .map(|(path, _)| path)
        .collect()
}

pub struct Droid {
    /// The folder that holds the session folders.
    dir: Option<PathBuf>,
    sessions: Sessions,
}

impl Droid {
    pub fn new() -> Self {
        Droid::at(super::tool_dir("FACTORY_DIR", &[".factory"]).map(|dir| dir.join("sessions")))
    }

    /// `dir` is the folder that holds the session folders.
    pub fn at(dir: Option<PathBuf>) -> Self {
        Droid {
            dir,
            sessions: Sessions::default(),
        }
    }

    fn running(&mut self, processes: &[Proc]) -> Vec<Live> {
        let Some(dir) = self.dir.clone() else { return Vec::new() };
        self.sessions.running(processes, || transcripts(&dir), read_head, Source::Jsonl)
    }
}

impl Default for Droid {
    fn default() -> Self {
        Droid::new()
    }
}

impl Provider for Droid {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        if self.dir.as_ref().is_none_or(|dir| !dir.is_dir()) {
            return Vec::new();
        }
        let processes = procs.of_tool("droid", &["@factory/cli"]);
        self.running(&processes)
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &live.source else { return None };
        Some(DroidReader::of(path))
    }

    /// A session's stamp is its transcript's: the settings are rewritten with each request, which also appends to
    /// the transcript.
    fn archive(&self) -> Vec<Archived> {
        let Some(dir) = &self.dir else { return Vec::new() };
        transcripts(dir)
            .into_iter()
            .filter_map(|path| {
                let (size, modified) = file_stamp(&path)?;
                Some(Archived {
                    session_id: path.file_stem()?.to_string_lossy().into_owned(),
                    source: Source::Jsonl(path),
                    modified,
                    size,
                })
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &archived.source else { return None };
        Some(DroidReader::of(path))
    }

    fn record_kinds(&self) -> Option<(&'static str, &'static [&'static str])> {
        Some(("type", &["session_start", "message"]))
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::StreamReader;
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    /// A synthetic session: field names from the third-party parsers and their fixtures, every value made up.
    const SESSION: &[&str] = &[
        r#"{"type":"session_start","id":"s-1","title":"Fix the build","cwd":"/tmp/demo"}"#,
        r#"{"type":"message","id":"u1","timestamp":"2026-12-05T09:00:00.000Z","message":{"role":"user","content":[{"type":"text","text":"<system-reminder>x</system-reminder>"},{"type":"text","text":"fix the build"}]}}"#,
        r#"{"type":"message","id":"a1","timestamp":"2026-12-05T09:00:03.000Z","message":{"role":"assistant","content":[{"type":"thinking","thinking":"look first"},{"type":"tool_use","id":"c1","name":"Edit","input":{"file_path":"src/a.rs"}},{"type":"tool_use","id":"c2","name":"Execute","input":{"command":"cargo build"}}]}}"#,
        r#"{"type":"message","id":"u2","timestamp":"2026-12-05T09:00:04.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"c1","content":"ok"},{"type":"tool_result","tool_use_id":"c2","content":"error[E0308]","is_error":true}]}}"#,
        r#"{"type":"message","id":"a2","timestamp":"2026-12-05T09:00:09.000Z","message":{"role":"assistant","content":[{"type":"text","text":"The build fails on a type error."}]}}"#,
        r#"{"type":"something_new","id":"x1","data":[1]}"#,
        r#"{"type":"message","id":"x2","message":{"role":"brand_new_role","content":"not a list"}}"#,
        "{ not json",
    ];

    const SETTINGS: &str = r#"{"model":"claude-sonnet-4-6","providerLock":"anthropic","providerLockTimestamp":"2026-12-05T09:00:00.000Z",
        "tokenUsage":{"inputTokens":300,"outputTokens":40,"cacheCreationTokens":100,"cacheReadTokens":600,"thinkingTokens":10},"brand_new":{}}"#;

    fn parse(lines: &[&str]) -> Stats {
        read(&mut StreamReader::<DroidParser>::of(&lines.join("\n")))
    }

    #[test]
    fn reads_the_timeline_and_its_tool_results() {
        let stats = parse(SESSION);
        assert!(stats.usage().is_empty(), "the transcript holds no tokens");
        assert_eq!((stats.prompts, stats.turns, stats.tools, stats.tool_errors), (1, 1, 2, 1));
        assert_eq!(stats.status_hint, Some("idle"));
        assert_eq!(
            (stats.cwd.as_deref(), stats.title.as_deref(), stats.last_prompt.as_deref()),
            (Some("/tmp/demo"), Some("Fix the build"), Some("fix the build"))
        );
        let events: Vec<_> = stats.events.iter().map(|event| (event.text.as_str(), event.error)).collect();
        assert_eq!(
            events,
            [
                ("fix the build", false),
                ("Edit · src/a.rs", false),
                ("Execute · cargo build", true),
                ("The build fails on a type error.", false),
                ("Turn finished", false)
            ]
        );
        assert_eq!(stats.events.back().and_then(|event| event.duration_ms), Some(9000));

        let asking = [
            SESSION[1],
            r#"{"type":"message","id":"a3","timestamp":"2026-12-05T09:01:00.000Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"q1","name":"AskUser","input":{"question":"Which crate?"}}]}}"#,
        ];
        assert_eq!(parse(&asking).status_hint, Some("waiting"));
        assert_eq!(parse(&SESSION[..3]).status_hint, Some("busy"), "tools run");
    }

    #[test]
    fn books_the_settings_total_and_what_it_grows_by() {
        let dir = temp("droid");
        let cwd = dir.join("project");
        let folder = dir.join("-tmp-demo");
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(&cwd).unwrap();
        let start = format!(
            r#"{{"type":"session_start","id":"s-1","title":"Fix the build","cwd":{}}}"#,
            serde_json::json!(cwd.to_string_lossy())
        );
        let lines: Vec<&str> = std::iter::once(start.as_str()).chain(SESSION[1..].iter().copied()).collect();
        let transcript = folder.join("s-1.jsonl");
        fs::write(&transcript, lines.join("\n") + "\n").unwrap();
        fs::write(folder.join("s-1.settings.json"), SETTINGS).unwrap();
        fs::write(folder.join("s-2.jsonl"), "{ not json\n").unwrap();

        let mut droid = Droid::at(Some(dir.clone()));
        assert!(droid.found());
        let mut archive = droid.archive();
        archive.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        let ids: Vec<_> = archive.iter().map(|item| item.session_id.as_str()).collect();
        assert_eq!(ids, ["s-1", "s-2"], "the settings are not a session");
        let mut reader = droid.open_archived(&archive[0]).unwrap();
        let mut stats = read(reader.as_mut());
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.output, usage.cache_read, usage.cache_write_5m),
            (300, 50, 600, 100),
            "the thinking is billed as output"
        );
        assert_eq!(stats.model.as_deref(), Some("claude-sonnet-4-6"));
        assert!(stats.cost().0.is_some_and(|cost| cost < 1.0));

        fs::write(
            folder.join("s-1.settings.json"),
            SETTINGS.replace(r#""inputTokens":300"#, r#""inputTokens":500"#),
        )
        .unwrap();
        reader.refresh(u64::MAX, &mut stats).unwrap();
        assert_eq!(stats.usage().input, 500, "a grown total adds what it grew by");
        reader.refresh(u64::MAX, &mut stats).unwrap();
        assert_eq!(stats.usage().input, 500, "an unchanged total adds nothing");
        assert_eq!(read(droid.open_archived(&archive[1]).unwrap().as_mut()).usage(), Usage::default());

        let process = Proc {
            pid: 42,
            started: 1,
            cwd: Some(cwd.clone()),
        };
        let lives = droid.running(&[process]);
        assert_eq!(lives.len(), 1);
        assert_eq!(
            (
                lives[0].session_id.as_str(),
                lives[0].pid,
                lives[0].status.as_deref(),
                lives[0].name.as_deref()
            ),
            ("s-1", Some(42), None, Some("Fix the build"))
        );
        assert!(droid.running(&[]).is_empty());
        assert_eq!(droid.resume_command("s-1"), None);
        assert!(Droid::at(None).archive().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
