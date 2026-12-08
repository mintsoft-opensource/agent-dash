//! Continue CLI (`cn`, `@continuedev/cli`): one JSON document per session, `sessions/<session id>.json` under
//! `$CONTINUE_GLOBAL_DIR`, else `~/.continue` (the same on Windows, macOS and Linux: the home folder is
//! `%USERPROFILE%` or `$HOME`), rewritten as a whole whenever the history or the usage changes. `sessions.json` next
//! to them is an index and not a session.
//!
//! Verified in upstream source (continuedev/continue): `extensions/cli/src/session.ts` (folder, file name, the
//! document `{sessionId, title, workspaceDirectory, history[], usage{promptTokens, completionTokens,
//! promptTokensDetails{cachedTokens, cacheWriteTokens}, totalCost}}`, a running total that every request adds to),
//! `core/util/paths.ts` (`$CONTINUE_GLOBAL_DIR`), `core/index.d.ts` (`ChatHistoryItem{message{role, content,
//! toolCalls?}, toolCallStates[]{toolCallId, toolCall{function{name, arguments}}, status, parsedArgs}}`, the tool
//! statuses), `extensions/cli/src/stream/streamChatResponse.helpers.ts` and
//! `packages/openai-adapters/src/apis/Anthropic.ts` (fetched upstream: only the Anthropic adapter fills the cache
//! counts, and there `promptTokens` is the input without them; other providers report no cache split, so their
//! cached input is counted as input), and `extensions/cli/package.json` (the `cn` command). Nothing rests on
//! third-party parsers.
//!
//! The history has no times, so the session's events carry none, and its usage is a total for the whole session:
//! it lands at the document's last write. The CLI records no model name (`chatModelTitle`, a display title, is
//! written by the editor extensions only), so usage is booked under that title or `unknown` and its cost usually
//! shows "—"; `totalCost` is not used. Continue keeps no record of what runs: a session runs when a `cn` process sits
//! in its folder and the document was written since the process started. The status is read off the last history
//! item, so it is inferred: `waiting` only while an `AskQuestion` call (a question to the user) is open; a tool
//! awaiting approval stays `generated`, which also marks a call about to run, so it counts as `busy`. There is no command that resumes a given session (`--resume` takes the latest one,
//! `--fork <id>` starts a new one), so none is offered.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::common::{Head, MAX_DOC, Sessions, file_stamp, files_in, number_at, text_at};
use super::{Archived, Live, ProcessTable, Provider, Reader, Source};
use crate::pricing::Usage;
use crate::transcript::{Stats, summarize_input};

pub const ID: &str = "continue";
/// The title of a session that has not been named yet.
const UNTITLED: &str = "Untitled Session";
/// The index of the sessions, in the same folder.
const INDEX: &str = "sessions.json";
/// Tools whose `file_path` argument names a file they change.
const EDIT_TOOLS: &[&str] = &["Write", "Edit", "MultiEdit"];
/// The tool that puts a question to the user and waits for the answer (`extensions/cli/src/tools/askQuestion.ts`).
const ASK: &str = "AskQuestion";

/// The text of a message: a string or a list of `{type: "text", text}` parts.
fn text_of(content: Option<&Value>) -> String {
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

/// The session's running total. `promptTokens` is the input without the cache where a cache count is given.
fn usage_of(usage: &Value) -> Usage {
    Usage {
        input: number_at(usage, &["promptTokens"]).unwrap_or(0),
        output: number_at(usage, &["completionTokens"]).unwrap_or(0),
        cache_read: number_at(usage, &["promptTokensDetails", "cachedTokens"]).unwrap_or(0),
        cache_write_5m: number_at(usage, &["promptTokensDetails", "cacheWriteTokens"]).unwrap_or(0),
        ..Usage::default()
    }
}

/// Puts a session document, last written at `modified`, into `sink`.
fn parse(bytes: &[u8], modified: Option<u64>, sink: &mut Stats) {
    let Ok(document) = serde_json::from_slice::<Value>(bytes) else {
        return;
    };
    sink.touch(modified);
    if let Some(cwd) = text_at(&document, &["workspaceDirectory"]) {
        sink.cwd = Some(cwd.to_string());
    }
    sink.title = text_at(&document, &["title"])
        .map(str::trim)
        .filter(|title| !title.is_empty() && *title != UNTITLED)
        .map(str::to_string);
    let mut busy = false;
    let mut asks = false;
    let mut turn_open = false;
    for item in document.get("history").and_then(Value::as_array).into_iter().flatten() {
        let Some(message) = item.get("message") else { continue };
        match text_at(message, &["role"]).unwrap_or_default() {
            "user" => {
                asks = false;
                let prompt = text_of(message.get("content"));
                if !prompt.trim().is_empty() {
                    sink.prompt(None, &prompt);
                    turn_open = true;
                }
                busy = true;
            }
            "assistant" => {
                let text = text_of(message.get("content"));
                sink.reply(None, &text);
                let states = item.get("toolCallStates").and_then(Value::as_array);
                let mut called = false;
                let mut open = false;
                asks = false;
                for state in states.into_iter().flatten() {
                    called = true;
                    let id = text_at(state, &["toolCallId"]);
                    let name = text_at(state, &["toolCall", "function", "name"]).unwrap_or("tool");
                    let args = state.get("parsedArgs").and_then(Value::as_object);
                    let detail = args.and_then(summarize_input);
                    let edited = args
                        .filter(|_| EDIT_TOOLS.contains(&name))
                        .and_then(|args| args.get("file_path")?.as_str());
                    sink.tool_call(None, id.map(str::to_string), name, detail.as_deref(), edited);
                    match text_at(state, &["status"]).unwrap_or_default() {
                        "done" => sink.tool_result(id, false, None),
                        "errored" | "canceled" => sink.tool_result(id, true, None),
                        // `generating`, `generated` (about to run or awaiting approval, which is not told apart),
                        // `calling`: the call is open.
                        _ => {
                            open = true;
                            asks |= name == ASK;
                        }
                    }
                }
                // A reply that called tools is followed by the model again, unless a tool still runs.
                busy = called || open;
                if !busy && turn_open {
                    sink.turn_done(None, None);
                    turn_open = false;
                }
            }
            "tool" => {
                busy = true;
                asks = false;
            }
            _ => {}
        }
    }
    if !document.get("history").and_then(Value::as_array).is_none_or(Vec::is_empty) {
        let status = match (asks, busy) {
            (true, _) => "waiting",
            (false, true) => "busy",
            (false, false) => "idle",
        };
        sink.set_status(status, modified);
    }
    if let Some(usage) = document.get("usage").filter(|usage| usage.is_object()) {
        let model = text_at(&document, &["chatModelTitle"]).unwrap_or("unknown");
        sink.set_cumulative(model, usage_of(usage), modified);
    }
}

/// Reads a session document again whenever its size or time changes.
struct ContinueReader {
    path: PathBuf,
    stamp: Option<(u64, u64)>,
}

impl Reader for ContinueReader {
    fn refresh(&mut self, _budget: u64, sink: &mut Stats) -> io::Result<()> {
        let stamp = file_stamp(&self.path).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        if self.stamp == Some(stamp) {
            return Ok(());
        }
        if stamp.0 > MAX_DOC {
            return Err(io::Error::other("session document is too large"));
        }
        let bytes = std::fs::read(&self.path)?;
        *sink = Stats::default();
        parse(&bytes, Some(stamp.1).filter(|at| *at > 0), sink);
        self.stamp = Some(stamp);
        Ok(())
    }
}

/// The id and folder of a session document. The document is read as a whole: its folder sits before the history,
/// but a JSON document cannot be cut short; the result is kept until the file is found.
fn read_head(path: &Path) -> Option<Head> {
    let (size, _) = file_stamp(path)?;
    if size > MAX_DOC {
        return None;
    }
    let document: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    Some(Head {
        session_id: text_at(&document, &["sessionId"])
            .map(str::to_string)
            .or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()))?,
        cwd: text_at(&document, &["workspaceDirectory"])?.to_string(),
        started_at: None,
        version: None,
        name: text_at(&document, &["title"])
            .filter(|title| *title != UNTITLED)
            .map(str::to_string),
    })
}

/// Every session document in `dir`.
fn documents(dir: &Path) -> Vec<PathBuf> {
    files_in(dir, ".json")
        .into_iter()
        .filter(|(_, name)| name != INDEX)
        .map(|(path, _)| path)
        .collect()
}

pub struct Continue {
    /// The folder that holds the session documents.
    dir: Option<PathBuf>,
    sessions: Sessions,
}

impl Continue {
    pub fn new() -> Self {
        Continue::at(super::tool_dir("CONTINUE_GLOBAL_DIR", &[".continue"]).map(|dir| dir.join("sessions")))
    }

    /// `dir` is the folder that holds the session documents.
    pub fn at(dir: Option<PathBuf>) -> Self {
        Continue {
            dir,
            sessions: Sessions::default(),
        }
    }

    fn running(&mut self, processes: &[super::Proc]) -> Vec<Live> {
        let Some(dir) = self.dir.clone() else { return Vec::new() };
        self.sessions.running(processes, || documents(&dir), read_head, Source::JsonDoc)
    }
}

impl Default for Continue {
    fn default() -> Self {
        Continue::new()
    }
}

impl Provider for Continue {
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
        let processes = procs.of_tool("cn", &["@continuedev/cli"]);
        self.running(&processes)
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::JsonDoc(path) = &live.source else { return None };
        Some(Box::new(ContinueReader {
            path: path.clone(),
            stamp: None,
        }))
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(dir) = &self.dir else { return Vec::new() };
        documents(dir)
            .into_iter()
            .filter_map(|path| {
                let (size, modified) = file_stamp(&path)?;
                Some(Archived {
                    session_id: path.file_stem()?.to_string_lossy().into_owned(),
                    source: Source::JsonDoc(path),
                    modified,
                    size,
                })
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::JsonDoc(path) = &archived.source else { return None };
        Some(Box::new(ContinueReader {
            path: path.clone(),
            stamp: None,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Proc;
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    const AT: u64 = 1_796_461_200_000;

    /// A synthetic session: every field name is from the upstream types, every value is made up.
    fn document(cwd: &str, last: &str) -> String {
        format!(
            r#"{{"sessionId": "s-1", "title": "Fix the build", "workspaceDirectory": {cwd},
            "history": [
                {{"message": {{"role": "user", "content": "fix the build"}}, "contextItems": [], "editorState": "fix the build"}},
                {{"message": {{"role": "assistant", "content": "", "toolCalls": [{{"id": "c1", "type": "function", "function": {{"name": "Edit", "arguments": "{{}}"}}}}],
                    "usage": {{"promptTokens": 1, "completionTokens": 1}}}}, "contextItems": [],
                  "toolCallStates": [
                    {{"toolCallId": "c1", "toolCall": {{"id": "c1", "type": "function", "function": {{"name": "Edit", "arguments": "{{}}"}}}}, "status": "done", "parsedArgs": {{"file_path": "src/a.rs"}}}},
                    {{"toolCallId": "c2", "toolCall": {{"id": "c2", "type": "function", "function": {{"name": "Bash", "arguments": "{{}}"}}}}, "status": "errored", "parsedArgs": {{"command": "cargo build"}}}}
                  ]}},
                {{"message": {{"role": "tool", "content": "ok", "toolCallId": "c1"}}, "contextItems": []}},
                {{"message": {{"role": "tool", "content": "error[E0308]", "toolCallId": "c2"}}, "contextItems": []}},
                {last},
                {{"message": {{"role": "brand_new_role", "content": 5}}, "something_new": true}}
            ],
            "usage": {{"totalCost": 99.0, "promptTokens": 300, "completionTokens": 50,
                      "promptTokensDetails": {{"cachedTokens": 600, "cacheWriteTokens": 100}}}},
            "chatModelTitle": "claude-sonnet-4-6"}}"#
        )
    }

    const REPLY: &str = r#"{"message": {"role": "assistant", "content": [{"type": "text", "text": "The build fails on a type error."}]}, "contextItems": []}"#;
    const CALLING: &str = r#"{"message": {"role": "assistant", "content": "", "toolCalls": []}, "contextItems": [], "toolCallStates": [{"toolCallId": "c3", "toolCall": {"function": {"name": "Bash"}}, "status": "calling", "parsedArgs": {"command": "cargo test"}}]}"#;

    fn parse_text(text: &str) -> Stats {
        let mut stats = Stats::default();
        parse(text.as_bytes(), Some(AT), &mut stats);
        stats
    }

    #[test]
    fn books_the_session_total_at_the_last_write() {
        let stats = parse_text(&document(r#""/tmp/demo""#, REPLY));
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.output, usage.cache_read, usage.cache_write_5m),
            (300, 50, 600, 100),
            "the session total, not the per-message copies"
        );
        assert!(stats.cost().0.is_some_and(|cost| cost < 1.0), "the tool's own cost is not used");
        assert_eq!(stats.last_activity, Some(AT));
        assert_eq!((stats.prompts, stats.turns, stats.tools, stats.tool_errors), (1, 1, 2, 1));
        assert_eq!(stats.status_hint, Some("idle"), "a reply without tool calls ends the turn");
        assert_eq!(
            (stats.cwd.as_deref(), stats.title.as_deref()),
            (Some("/tmp/demo"), Some("Fix the build"))
        );
        let events: Vec<_> = stats.events.iter().map(|event| (event.text.as_str(), event.error)).collect();
        assert_eq!(
            events,
            [
                ("fix the build", false),
                ("Edit · src/a.rs", false),
                ("Bash · cargo build", true),
                ("The build fails on a type error.", false),
                ("Turn finished", false)
            ]
        );
    }

    #[test]
    fn a_running_tool_keeps_the_session_busy_and_odd_documents_are_tolerated() {
        let stats = parse_text(&document(r#""/tmp/demo""#, CALLING));
        assert_eq!((stats.status_hint, stats.running_tools()), (Some("busy"), vec!["Bash".to_string()]));
        let asking = CALLING.replace(r#""name": "Bash""#, r#""name": "AskQuestion""#);
        assert_eq!(
            parse_text(&document(r#""/tmp/demo""#, &asking)).status_hint,
            Some("waiting"),
            "an open question to the user"
        );
        let stats = parse_text(r#"{"sessionId": "s-2", "title": "Untitled Session", "history": "none", "usage": {"promptTokens": 5}}"#);
        assert_eq!((stats.title.as_deref(), stats.status_hint, stats.usage().input), (None, None, 5));
        assert_eq!(stats.model.as_deref(), Some("unknown"), "the CLI records no model");
        assert_eq!(stats.cost(), (None, true));
        let stats = parse_text("{ not json");
        assert_eq!((stats.prompts, stats.last_activity), (0, None));
    }

    #[test]
    fn lists_the_documents_and_finds_the_running_one() {
        let dir = temp("continue");
        let cwd = dir.join("project");
        fs::create_dir_all(&cwd).unwrap();
        let text = document(&serde_json::json!(cwd.to_string_lossy()).to_string(), REPLY);
        fs::write(dir.join("s-1.json"), &text).unwrap();
        fs::write(dir.join(INDEX), r#"[{"sessionId": "s-1"}]"#).unwrap();
        fs::write(dir.join("notes.txt"), "x").unwrap();

        let mut cn = Continue::at(Some(dir.clone()));
        assert!(cn.found());
        let archive = cn.archive();
        assert_eq!(archive.len(), 1, "the index is not a session");
        assert_eq!((archive[0].session_id.as_str(), archive[0].size), ("s-1", text.len() as u64));
        let mut reader = cn.open_archived(&archive[0]).unwrap();
        let stats = read(reader.as_mut());
        assert_eq!((stats.usage().output, stats.tools), (50, 2));
        let mut again = Stats::default();
        reader.refresh(0, &mut again).unwrap();
        assert_eq!(again.prompts, 0, "an unchanged document is not read again");

        let process = Proc {
            pid: 42,
            started: 1,
            cwd: Some(cwd.clone()),
        };
        let lives = cn.running(&[process]);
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
        assert_eq!(lives[0].source, Source::JsonDoc(dir.join("s-1.json")));
        assert!(cn.running(&[]).is_empty());
        assert_eq!(cn.resume_command("s-1"), None);
        assert!(Continue::at(None).archive().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
