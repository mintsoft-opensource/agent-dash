//! Gemini CLI: `tmp/<project>/chats/session-<time>-<id>.jsonl` under `~/.gemini` (`$GEMINI_CLI_HOME` replaces the
//! home folder). The first line is `{sessionId, projectHash, startTime, lastUpdated, kind}`; after it come messages
//! `{id, timestamp, type, content, toolCalls?, tokens?, model?}` and the edits `{$set}`, `{$patch}`, `{$rewindTo}`.
//! Older versions wrote one JSON document per session (`tmp/<hash>/chats/*.json`) with the messages in a list.
//!
//! The file is not a plain log: a message is appended again when it changes (the last copy counts), a rewind takes
//! messages back, a `$set` may replace them all. So the file is read as a whole whenever it changed.
//! The project folder is not in the file; `projects.json` maps folders to the `<project>` names.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::common::{
    DocReader, Head, Sessions, dirs_in, file_stamp, files_in, first_record, iso_ms, number_at, part_texts, read_head as read_head_bytes,
    text_at,
};
use super::{Archived, Live, ProcessTable, Provider, Reader, Source, folder_name};
use crate::extensions::{self, Extension, Scope};
use crate::pricing::{Usage, tiered_model};
use crate::transcript::{Stats, summarize_input};

pub const ID: &str = "gemini";
const HEAD_BYTES: u64 = 64 << 10;
const EDIT_TOOLS: &[&str] = &["write_file", "replace", "edit"];
/// Tool call states that are over. Any other state (scheduled, executing, waiting for approval) is still open.
const CLOSED: &[&str] = &["success", "error", "cancelled"];

/// The messages of a session after every edit in the file was applied, in order.
#[derive(Default)]
struct Conversation {
    order: Vec<String>,
    messages: HashMap<String, Value>,
    title: Option<String>,
}

impl Conversation {
    fn put(&mut self, message: Value) {
        let Some(id) = text_at(&message, &["id"]).map(str::to_string) else {
            return;
        };
        if self.messages.insert(id.clone(), message).is_none() {
            self.order.push(id);
        }
    }

    fn remove(&mut self, id: &str) {
        if self.messages.remove(id).is_some() {
            self.order.retain(|kept| kept != id);
        }
    }

    fn replace_all(&mut self, messages: &[Value]) {
        self.order.clear();
        self.messages.clear();
        messages.iter().cloned().for_each(|message| self.put(message));
    }

    /// Takes back the message `id` and everything after it. An id that is not there takes back everything.
    fn rewind(&mut self, id: &str) {
        let from = self.order.iter().position(|kept| kept == id).unwrap_or(0);
        for gone in self.order.split_off(from) {
            self.messages.remove(&gone);
        }
    }

    fn patch(&mut self, patch: &Value) {
        let mut updates: Vec<&Value> = patch.get("updates").and_then(Value::as_array).into_iter().flatten().collect();
        if patch.get("id").is_some() {
            updates.push(patch);
        }
        for update in updates {
            let target = text_at(update, &["id"]).and_then(|id| self.messages.get_mut(id));
            if let (Some(target), Some(content)) = (target, update.get("content")) {
                target["content"] = content.clone();
            }
        }
        for id in patch
            .get("removeIds")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            self.remove(id);
        }
        if let Some(wanted) = patch.get("orderIds").and_then(Value::as_array) {
            let mut order: Vec<String> = wanted
                .iter()
                .filter_map(Value::as_str)
                .filter(|id| self.messages.contains_key(*id))
                .map(str::to_string)
                .collect();
            order.dedup();
            let rest: Vec<String> = self.order.iter().filter(|id| !order.contains(id)).cloned().collect();
            order.extend(rest);
            self.order = order;
        }
    }

    fn record(&mut self, record: &Value) {
        if let Some(id) = record.get("$rewindTo").and_then(Value::as_str) {
            self.rewind(id);
        } else if let Some(set) = record.get("$set") {
            self.meta(set);
        } else if let Some(patch) = record.get("$patch") {
            self.patch(patch);
        } else if record.get("id").is_some_and(Value::is_string) {
            self.put(record.clone());
        } else {
            self.meta(record);
        }
    }

    /// Session fields: the first line, a `$set`, or the whole document of an older version.
    fn meta(&mut self, fields: &Value) {
        if let Some(summary) = text_at(fields, &["summary"]) {
            self.title = Some(summary.to_string());
        }
        if let Some(messages) = fields.get("messages").and_then(Value::as_array) {
            self.replace_all(messages);
        }
    }
}

/// Message content as text: a string, one `{text}` part, or a list of parts.
fn content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.trim().to_string(),
        Some(Value::Object(_)) => text_at(content.unwrap_or(&Value::Null), &["text"]).unwrap_or_default().to_string(),
        Some(Value::Array(parts)) => {
            let texts: Vec<&str> = parts.iter().filter_map(|part| part.as_str()).collect();
            if texts.is_empty() { part_texts(content) } else { texts.join(" ") }
        }
        _ => String::new(),
    }
}

/// Reads a session file, new or old, into `sink`.
fn parse(bytes: &[u8], sink: &mut Stats) {
    let mut conversation = Conversation::default();
    match serde_json::from_slice::<Value>(bytes) {
        // One document: the old format, or a session of a single line.
        Ok(document) => conversation.record(&document),
        Err(_) => bytes
            .split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
            .for_each(|record| conversation.record(&record)),
    }
    sink.title = conversation.title.take();
    let mut turn_started: Option<Option<u64>> = None;
    for id in &conversation.order {
        let Some(message) = conversation.messages.get(id) else { continue };
        let at = text_at(message, &["timestamp"]).and_then(iso_ms);
        sink.touch(at);
        match text_at(message, &["type"]).unwrap_or_default() {
            "user" => {
                let prompt = content_text(message.get("content"));
                if !prompt.is_empty() {
                    sink.prompt(at, &prompt);
                    turn_started = Some(at);
                    sink.set_status("busy", at);
                }
            }
            "gemini" => {
                if let Some(tokens) = message.get("tokens").filter(|tokens| tokens.is_object()) {
                    let count = |key: &str| number_at(tokens, &[key]).unwrap_or(0);
                    // `input` includes the cached tokens; thoughts are billed as output and are not in `output`.
                    let request = count("input") + count("tool");
                    let cached = count("cached").min(request);
                    let usage = Usage {
                        input: request - cached,
                        output: count("output") + count("thoughts"),
                        cache_read: cached,
                        ..Usage::default()
                    };
                    let model = text_at(message, &["model"]).unwrap_or("unknown");
                    sink.add_usage(id, &tiered_model(model, request), usage, at);
                    sink.set_context(request, None, at);
                }
                let mut open = false;
                let mut waiting = false;
                let calls = message.get("toolCalls").and_then(Value::as_array);
                for call in calls.into_iter().flatten() {
                    let name = text_at(call, &["name"]).unwrap_or("tool");
                    let args = call.get("args").and_then(Value::as_object);
                    let detail = args.and_then(summarize_input);
                    let edited = args
                        .filter(|_| EDIT_TOOLS.contains(&name))
                        .and_then(|args| args.get("file_path")?.as_str());
                    let called = text_at(call, &["timestamp"]).and_then(iso_ms).or(at);
                    let call_id = text_at(call, &["id"]);
                    sink.tool_call(called, call_id.map(str::to_string), name, detail.as_deref(), edited);
                    match text_at(call, &["status"]).unwrap_or_default() {
                        status if CLOSED.contains(&status) => sink.tool_result(call_id, status == "error", at),
                        status => {
                            open = true;
                            waiting |= status.contains("approval");
                        }
                    }
                }
                sink.reply(at, &content_text(message.get("content")));
                if waiting {
                    sink.set_status("waiting", at);
                } else if open || calls.is_some_and(|calls| !calls.is_empty()) {
                    // The tools ran; the model goes on with their results.
                    turn_started.get_or_insert(at);
                    sink.set_status("busy", at);
                } else {
                    if let Some(started) = turn_started.take() {
                        sink.turn_done(at, at.zip(started).map(|(end, start)| end.saturating_sub(start)));
                    }
                    sink.set_status("idle", at);
                }
            }
            "error" => {
                turn_started = None;
                sink.set_status("idle", at);
            }
            _ => {}
        }
    }
}

struct GeminiReader {
    inner: DocReader,
    cwd: Option<String>,
}

impl Reader for GeminiReader {
    fn refresh(&mut self, budget: u64, sink: &mut Stats) -> io::Result<()> {
        self.inner.refresh(budget, sink)?;
        if sink.cwd.is_none() {
            sink.cwd.clone_from(&self.cwd);
        }
        Ok(())
    }
}

/// Session files below `tmp/`: `(path, the project name its folder carries)`.
fn chats(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for (project, name) in dirs_in(&dir.join("tmp")) {
        for suffix in [".jsonl", ".json"] {
            found.extend(
                files_in(&project.join("chats"), suffix)
                    .into_iter()
                    .map(|(path, _)| (path, name.clone())),
            );
        }
    }
    found
}

/// Project name → folder, from `projects.json`: `{"projects": {"<folder>": "<name>"}}`.
fn projects(dir: &Path) -> HashMap<String, String> {
    let registry: Option<Value> = fs::read(dir.join("projects.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    registry
        .as_ref()
        .and_then(|registry| registry.get("projects")?.as_object())
        .into_iter()
        .flatten()
        .filter_map(|(folder, name)| Some((name.as_str()?.to_string(), folder.clone())))
        .collect()
}

/// What a session file says about itself. `None` for the file of a subagent: it belongs to another session.
fn read_head(path: &Path, cwd: Option<&String>) -> Option<Head> {
    let record = first_record(path, HEAD_BYTES)?;
    if text_at(&record, &["kind"]) == Some("subagent") {
        return None;
    }
    Some(Head {
        session_id: text_at(&record, &["sessionId"])?.to_string(),
        cwd: cwd.cloned().unwrap_or_default(),
        started_at: text_at(&record, &["startTime"]).and_then(iso_ms),
        version: None,
        name: None,
    })
}

/// The value of the first `"sessionId"` in the start of a file: works for a line of the new format and for the
/// document of the old one, which may be cut off here.
fn session_id(head: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(head);
    let rest = &text[text.find("\"sessionId\"")? + "\"sessionId\"".len()..];
    let value = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let id = &value[..value.find('"')?];
    (!id.is_empty() && !id.contains('\\')).then(|| id.to_string())
}

fn project_of(path: &Path) -> Option<String> {
    Some(path.parent()?.parent()?.file_name()?.to_string_lossy().into_owned())
}

pub struct Gemini {
    dir: Option<PathBuf>,
    sessions: Sessions,
    /// Session ids read from the start of the files; an id does not change once written.
    ids: RefCell<HashMap<PathBuf, String>>,
}

impl Gemini {
    pub fn new() -> Self {
        let home = std::env::var_os("GEMINI_CLI_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute());
        Gemini::at(home.or_else(super::home).map(|home| home.join(".gemini")))
    }

    pub fn at(dir: Option<PathBuf>) -> Self {
        Gemini {
            dir,
            sessions: Sessions::default(),
            ids: RefCell::default(),
        }
    }

    fn reader(&self, path: &Path) -> Box<dyn Reader> {
        let folders = self.dir.as_deref().map(projects).unwrap_or_default();
        Box::new(GeminiReader {
            inner: DocReader::new(path.to_path_buf(), parse),
            cwd: project_of(path).and_then(|project| folders.get(&project).cloned()),
        })
    }
}

impl Default for Gemini {
    fn default() -> Self {
        Gemini::new()
    }
}

impl Provider for Gemini {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    /// `~/.gemini` also exists for Antigravity alone, which the app does not read.
    fn found(&self) -> bool {
        self.dir
            .as_ref()
            .is_some_and(|dir| dir.join("tmp").is_dir() || dir.join("projects.json").is_file())
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        let Some(dir) = self.dir.clone() else { return Vec::new() };
        let processes = procs.of_tool("gemini", &["@google/gemini-cli"]);
        if processes.is_empty() {
            return Vec::new();
        }
        let folders = projects(&dir);
        let read = |path: &Path| read_head(path, project_of(path).and_then(|project| folders.get(&project)));
        let list = || chats(&dir).into_iter().map(|(path, _)| path).collect();
        self.sessions.running(&processes, list, read, Source::JsonDoc)
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::JsonDoc(path) = &live.source else { return None };
        Some(self.reader(path))
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(dir) = &self.dir else { return Vec::new() };
        chats(dir)
            .into_iter()
            .filter_map(|(path, _)| {
                let (size, modified) = file_stamp(&path)?;
                // The full session id is at the start of the file; the file name only has its first characters.
                let known = self.ids.borrow().get(&path).cloned();
                let session_id = known
                    .or_else(|| {
                        let id = session_id(&read_head_bytes(&path, HEAD_BYTES)?)?;
                        self.ids.borrow_mut().insert(path.clone(), id.clone());
                        Some(id)
                    })
                    .unwrap_or_else(|| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default());
                Some(Archived {
                    session_id,
                    source: Source::JsonDoc(path),
                    modified,
                    size,
                })
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::JsonDoc(path) = &archived.source else { return None };
        Some(self.reader(path))
    }

    fn extensions(&self, project_dirs: &[PathBuf]) -> Vec<Extension> {
        let mut items = Vec::new();
        if let Some(dir) = &self.dir {
            items.extend(extensions::read_only(dir, ID, Scope::User, "user"));
            if let Some(shared) = dir.parent().map(|home| home.join(".agents")) {
                items.extend(extensions::read_only(&shared, ID, Scope::User, "shared"));
            }
        }
        for project in project_dirs {
            let owner = folder_name(&project.to_string_lossy());
            for folder in [".gemini", ".agents"] {
                items.extend(extensions::read_only(&project.join(folder), ID, Scope::Project, &owner));
            }
        }
        items
    }

    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("gemini --resume {session_id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::testing::{read, temp};
    use super::*;

    const ID_1: &str = "11111111-2222-3333-4444-555555555555";

    /// The synthetic session of the spec: every field name is real, every value is made up.
    const SESSION: &[&str] = &[
        r#"{"sessionId":"11111111-2222-3333-4444-555555555555","projectHash":"demo","startTime":"2026-12-05T09:00:00.000Z","lastUpdated":"2026-12-05T09:00:00.000Z","kind":"main"}"#,
        r#"{"id":"m1","timestamp":"2026-12-05T09:00:00.000Z","type":"user","content":[{"text":"hello"}]}"#,
        r#"{"id":"m2","timestamp":"2026-12-05T09:00:05.000Z","type":"gemini","content":"","model":"gemini-3-flash-preview","tokens":{"input":100,"output":20,"cached":40,"thoughts":5,"tool":0,"total":125},"toolCalls":[{"id":"c1","name":"run_shell_command","args":{"command":"ls"},"status":"success","timestamp":"2026-12-05T09:00:04.000Z"}]}"#,
        r#"{"$set":{"summary":"Demo"}}"#,
    ];

    fn stats(lines: &[&str]) -> Stats {
        let mut sink = Stats::default();
        parse(lines.join("\n").as_bytes(), &mut sink);
        sink
    }

    #[test]
    fn reads_messages_tokens_tools_and_the_summary() {
        let stats = stats(SESSION);
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.cache_read, usage.output),
            (60, 40, 25),
            "thoughts are billed as output"
        );
        assert_eq!((stats.prompts, stats.tools, stats.tool_errors), (1, 1, 0));
        assert_eq!(
            (stats.title.as_deref(), stats.model.as_deref()),
            (Some("Demo"), Some("gemini-3-flash-preview"))
        );
        assert_eq!(stats.status_hint, Some("busy"), "the model goes on after its tools");
        assert_eq!(stats.context_tokens, Some(100));
        let cost = (60.0 * 0.50 + 40.0 * 0.05 + 25.0 * 3.0) / 1e6;
        assert!((stats.cost().0.unwrap() - cost).abs() < 1e-12);
        let events: Vec<_> = stats.events.iter().map(|event| event.text.as_str()).collect();
        assert_eq!(events, ["hello", "run_shell_command · ls"]);
    }

    #[test]
    fn the_last_copy_of_a_message_counts_and_a_rewind_takes_messages_back() {
        let more = [
            // m2 again, grown: it replaces the first copy, it is not added to it.
            r#"{"id":"m2","timestamp":"2026-12-05T09:00:06.000Z","type":"gemini","content":"","model":"gemini-3-flash-preview","tokens":{"input":200,"output":30,"cached":40,"thoughts":0,"tool":0,"total":230},"toolCalls":[{"id":"c1","name":"run_shell_command","args":{"command":"ls"},"status":"error"}]}"#,
            r#"{"id":"m3","timestamp":"2026-12-05T09:00:09.000Z","type":"gemini","content":[{"text":"It failed."}],"model":"gemini-3-flash-preview","tokens":{"input":300,"output":10,"cached":0,"total":310}}"#,
            r#"{"id":"m4","timestamp":"2026-12-05T09:01:00.000Z","type":"user","content":"and now?"}"#,
            r#"{"id":"m5","timestamp":"2026-12-05T09:01:05.000Z","type":"gemini","content":"More.","model":"gemini-3-flash-preview","tokens":{"input":1000,"output":1000,"cached":0,"total":2000}}"#,
        ];
        let lines: Vec<&str> = SESSION.iter().chain(more.iter()).copied().collect();
        let all = stats(&lines);
        assert_eq!(
            (all.usage().input, all.usage().output, all.prompts),
            (160 + 300 + 1000, 30 + 10 + 1000, 2)
        );
        assert_eq!((all.tools, all.tool_errors, all.status_hint), (1, 1, Some("idle")));
        let done: Vec<_> = all
            .events
            .iter()
            .filter(|event| event.text == "Turn finished")
            .map(|event| event.duration_ms)
            .collect();
        assert_eq!(done, [Some(9000), Some(5000)]);

        let rewound: Vec<&str> = lines
            .iter()
            .copied()
            .chain([
                r#"{"$rewindTo":"m4"}"#,
                r#"{"$patch":{"id":"m3","content":"It failed, sorry."}}"#,
                r#"{"$patch":{"removeIds":["m1"]}}"#,
                r#"{"mystery":true}"#,
                "{broken",
            ])
            .collect();
        let after = stats(&rewound);
        assert_eq!((after.usage().input, after.usage().output, after.prompts), (160 + 300, 40, 0));
        assert!(
            after.events.iter().any(|event| event.text == "It failed, sorry."),
            "a patch changes the text of a message"
        );
        assert!(!after.events.iter().any(|event| event.text == "It failed."));
        assert_eq!(
            stats(&[lines.as_slice(), &[r#"{"$rewindTo":"gone"}"#]].concat()).usage().input,
            0,
            "an unknown id takes back everything"
        );
    }

    #[test]
    fn prices_a_long_request_at_the_long_context_rate_and_waits_for_an_approval() {
        let lines = [
            r#"{"id":"m1","timestamp":"2026-12-05T09:00:00.000Z","type":"user","content":"big"}"#,
            r#"{"id":"m2","timestamp":"2026-12-05T09:00:05.000Z","type":"gemini","content":"","model":"gemini-3.1-pro-preview","tokens":{"input":250000,"output":100,"cached":0,"total":250100},"toolCalls":[{"id":"c1","name":"write_file","args":{"file_path":"a.txt"},"status":"awaiting_approval"}]}"#,
        ];
        let stats = stats(&lines);
        assert!((stats.cost().0.unwrap() - (250_000.0 * 4.0 + 100.0 * 18.0) / 1e6).abs() < 1e-9);
        assert_eq!(
            (stats.status_hint, stats.running_tools()),
            (Some("waiting"), vec!["write_file".to_string()])
        );
        assert_eq!(stats.model.as_deref(), Some("gemini-3.1-pro-preview"));
    }

    #[test]
    fn reads_the_one_document_format_of_older_versions() {
        let document = r#"{"sessionId":"old-1","projectHash":"abc","startTime":"2025-06-01T09:00:00.000Z","lastUpdated":"2025-06-01T09:01:00.000Z","summary":"Old one",
            "messages":[{"id":"a","timestamp":"2025-06-01T09:00:00.000Z","type":"user","content":"hi"},
                        {"id":"b","timestamp":"2025-06-01T09:00:02.000Z","type":"gemini","content":"hello","model":"gemini-2.5-pro","tokens":{"input":10,"output":2,"cached":0,"total":12}}]}"#;
        let mut sink = Stats::default();
        parse(document.as_bytes(), &mut sink);
        assert_eq!((sink.prompts, sink.usage().input, sink.title.as_deref()), (1, 10, Some("Old one")));
        assert_eq!(sink.cost(), (None, true), "a model without a known price");
    }

    #[test]
    fn finds_sessions_and_their_folders_below_a_gemini_home() {
        let dir = temp("gemini-home");
        let chats = dir.join("tmp").join("demo").join("chats");
        fs::create_dir_all(&chats).unwrap();
        let session = chats.join("session-2026-12-05T09-00-11111111.jsonl");
        fs::write(&session, SESSION.join("\n") + "\n").unwrap();
        fs::write(
            chats.join("session-2026-12-05T09-01-22222222.jsonl"),
            "{\"sessionId\":\"sub-1\",\"kind\":\"subagent\"}\n",
        )
        .unwrap();
        let old = dir.join("tmp").join("0f0f0f").join("chats");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("session-old.json"), r#"{"sessionId":"old-1","messages":[]}"#).unwrap();
        fs::write(dir.join("projects.json"), r#"{"projects":{"/tmp/demo":"demo","/tmp/other":7}}"#).unwrap();
        fs::create_dir_all(dir.join("skills").join("docs")).unwrap();
        fs::write(dir.join("skills").join("docs").join("SKILL.md"), "---\nname: docs\n---\n").unwrap();

        let gemini = Gemini::at(Some(dir.clone()));
        assert!(gemini.found());
        assert!(
            !Gemini::at(Some(dir.join("tmp"))).found(),
            "a folder without sessions or a project list"
        );
        let mut ids: Vec<String> = gemini.archive().into_iter().map(|item| item.session_id).collect();
        ids.sort();
        assert_eq!(ids, [ID_1, "old-1", "sub-1"], "the id comes from the file, not from its name");
        let archived = gemini.archive().into_iter().find(|item| item.session_id == ID_1).unwrap();
        let stats = read(gemini.open_archived(&archived).unwrap().as_mut());
        assert_eq!(
            (stats.cwd.as_deref(), stats.usage().output),
            (Some("/tmp/demo"), 25),
            "the folder comes from projects.json"
        );

        let folders = projects(&dir);
        let head = read_head(&session, folders.get("demo")).unwrap();
        assert_eq!(
            (head.session_id.as_str(), head.cwd.as_str(), head.started_at),
            (ID_1, "/tmp/demo", Some(1_796_461_200_000))
        );
        assert!(
            read_head(&chats.join("session-2026-12-05T09-01-22222222.jsonl"), None).is_none(),
            "a subagent's file is not a session"
        );
        assert_eq!(
            session_id(br#"{ "projectHash": "x", "sessionId" : "abc-1", "mess"#).as_deref(),
            Some("abc-1")
        );
        assert_eq!(session_id(b"{}"), None);
        assert_eq!(
            gemini.resume_command(ID_1).as_deref(),
            Some("gemini --resume 11111111-2222-3333-4444-555555555555")
        );
        let skills: Vec<_> = gemini
            .extensions(&[])
            .into_iter()
            .filter(|item| item.path.starts_with(&*dir.to_string_lossy()))
            .collect();
        assert_eq!((skills.len(), skills[0].agent.as_str()), (1, "gemini"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
