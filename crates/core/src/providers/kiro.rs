//! Kiro CLI: `sessions/cli/<id>.jsonl` under `$KIRO_HOME` or `~/.kiro` (every OS), one `{version, kind, data}`
//! event per line, with a companion `<id>.json` `{session_id, cwd, created_at, updated_at, title?, session_state}`.
//!
//! Kiro CLI is closed source and its predecessor (Amazon Q Developer CLI, `aws/amazon-q-developer-cli`) kept its
//! conversations in `data.sqlite3`, not here. So the file format rests on a third-party parser only: CodeBurn
//! (`src/providers/kiro.ts` and its tests, `docs/providers/kiro.md`). Nothing was checked on a machine with Kiro.
//! - `kind`: `Prompt` (`data.content[{kind: "text", data}]`, `data.meta.timestamp` in seconds), `AssistantMessage`
//!   (`data.content[]` of `{kind: "text", data}` and `{kind: "toolUse", data: {toolUseId, name, input}}`),
//!   `ToolResults` (`data.results{<toolUseId>: …}`), `Clear`. Other kinds are ignored.
//! - Kiro bills in credits (`session_state.conversation_metadata.user_turn_metadatas[].metering_usage`) and records
//!   no tokens, so no usage is reported and the cost shows "—". The model is `session_state.rts_model_state
//!   .model_info.model_id` (often `auto`).
//! - Whether a tool result failed is not known from the evidence: results never count as failures.
//! - Kiro keeps no record of what runs: a session counts as running when a `kiro-cli` process sits in the session's
//!   `cwd` and the file was written since it started. The status is inferred from the last event.
//! - Resume: `kiro-cli chat --resume-id <id>` is from the official docs (kiro.dev/docs/cli/chat/session-management).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::common::{Head, JsonlReader, LineParser, MAX_DOC, Sessions, file_stamp, files_in, modified_ms, text_at, time_ms};
use super::{Archived, Live, Proc, ProcessTable, Provider, Reader, Source};
use crate::transcript::{Stats, summarize_input};

pub const ID: &str = "kiro";

#[derive(Default)]
pub(crate) struct KiroParser {
    /// Time of the latest prompt: the only time the events carry.
    at: Option<u64>,
}

/// The `data` of `{kind: "text", data}` items of a content list, joined by a space.
fn texts(content: Option<&Value>) -> String {
    let texts: Vec<&str> = items(content)
        .filter(|item| text_at(item, &["kind"]) == Some("text"))
        .filter_map(|item| item.get("data")?.as_str())
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .collect();
    texts.join(" ")
}

fn items(content: Option<&Value>) -> impl Iterator<Item = &Value> {
    content.and_then(Value::as_array).into_iter().flatten()
}

impl LineParser for KiroParser {
    fn line(&mut self, raw: &[u8], sink: &mut Stats) {
        let Ok(event) = serde_json::from_slice::<Value>(raw) else { return };
        let Some(data) = event.get("data").filter(|data| data.is_object()) else {
            return;
        };
        let content = data.get("content");
        match text_at(&event, &["kind"]).unwrap_or_default() {
            "Prompt" => {
                let at = data.get("meta").and_then(|meta| meta.get("timestamp")).and_then(time_ms);
                self.at = at.or(self.at);
                sink.touch(at);
                let prompt = texts(content);
                if !prompt.is_empty() {
                    sink.prompt(self.at, &prompt);
                    sink.set_status("busy", self.at);
                }
            }
            "AssistantMessage" => {
                sink.reply(self.at, &texts(content));
                let mut called = false;
                for item in items(content).filter(|item| text_at(item, &["kind"]) == Some("toolUse")) {
                    let Some(tool) = item.get("data") else { continue };
                    called = true;
                    let name = text_at(tool, &["name"]).unwrap_or("tool");
                    let detail = tool.get("input").and_then(Value::as_object).and_then(summarize_input);
                    let id = text_at(tool, &["toolUseId"]).map(str::to_string);
                    sink.tool_call(self.at, id, name, detail.as_deref(), None);
                }
                if called {
                    sink.set_status("busy", self.at);
                } else {
                    sink.turn_done(self.at, None);
                    sink.set_status("idle", self.at);
                }
            }
            "ToolResults" => {
                for id in data
                    .get("results")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                    .map(|(id, _)| id)
                {
                    sink.tool_result(Some(id), false, self.at);
                }
                sink.set_status("busy", self.at);
            }
            _ => {}
        }
    }
}

/// The fields read from a session's `<id>.json`. Anything else in it (account or profile fields included) is not
/// deserialized.
#[derive(Deserialize, Default, Clone)]
struct Meta {
    session_id: Option<Value>,
    cwd: Option<Value>,
    created_at: Option<Value>,
    updated_at: Option<Value>,
    title: Option<Value>,
    session_state: Option<State>,
}

#[derive(Deserialize, Default, Clone)]
struct State {
    rts_model_state: Option<ModelState>,
}

#[derive(Deserialize, Default, Clone)]
struct ModelState {
    model_info: Option<ModelInfo>,
}

#[derive(Deserialize, Default, Clone)]
struct ModelInfo {
    model_id: Option<Value>,
}

/// The fields of `Meta` without the session state, for a file whose state has an unexpected shape.
#[derive(Deserialize)]
struct Basic {
    session_id: Option<Value>,
    cwd: Option<Value>,
    created_at: Option<Value>,
    updated_at: Option<Value>,
    title: Option<Value>,
}

fn text(value: Option<&Value>) -> Option<String> {
    value?.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string)
}

impl Meta {
    fn read(path: &Path) -> Option<Meta> {
        fs::metadata(path).ok().filter(|meta| meta.is_file() && meta.len() <= MAX_DOC)?;
        let bytes = fs::read(path).ok()?;
        serde_json::from_slice::<Meta>(&bytes).ok().or_else(|| {
            let basic: Basic = serde_json::from_slice(&bytes).ok()?;
            Some(Meta {
                session_id: basic.session_id,
                cwd: basic.cwd,
                created_at: basic.created_at,
                updated_at: basic.updated_at,
                title: basic.title,
                session_state: None,
            })
        })
    }

    fn model(&self) -> Option<String> {
        let info = self.session_state.as_ref()?.rts_model_state.as_ref()?.model_info.as_ref()?;
        text(info.model_id.as_ref())
    }
}

/// The companion document of a session file.
fn meta_path(path: &Path) -> PathBuf {
    path.with_extension("json")
}

fn read_head(path: &Path) -> Option<Head> {
    let meta = Meta::read(&meta_path(path))?;
    Some(Head {
        session_id: text(meta.session_id.as_ref()).or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()))?,
        cwd: text(meta.cwd.as_ref())?,
        started_at: meta.created_at.as_ref().and_then(time_ms),
        version: None,
        name: text(meta.title.as_ref()),
    })
}

/// The events of a session and what its companion document adds: folder, title, model, last change.
struct KiroReader {
    inner: JsonlReader<KiroParser>,
    meta_path: PathBuf,
    meta_stamp: Option<u64>,
    meta: Meta,
}

impl KiroReader {
    fn new(path: &Path) -> Self {
        KiroReader {
            inner: JsonlReader::new(path.to_path_buf()),
            meta_path: meta_path(path),
            meta_stamp: None,
            meta: Meta::default(),
        }
    }
}

impl Reader for KiroReader {
    fn refresh(&mut self, budget: u64, sink: &mut Stats) -> io::Result<()> {
        self.inner.refresh(budget, sink)?;
        let stamp = fs::metadata(&self.meta_path).ok().map(|meta| modified_ms(&meta));
        if stamp != self.meta_stamp {
            self.meta_stamp = stamp;
            self.meta = Meta::read(&self.meta_path).unwrap_or_default();
        }
        if let Some(cwd) = text(self.meta.cwd.as_ref()) {
            sink.cwd = Some(cwd);
        }
        if let Some(title) = text(self.meta.title.as_ref()) {
            sink.title = Some(title);
        }
        if let Some(model) = self.meta.model() {
            sink.model = Some(model);
        }
        sink.touch(self.meta.updated_at.as_ref().and_then(time_ms));
        Ok(())
    }
}

pub struct Kiro {
    dir: Option<PathBuf>,
    sessions: Sessions,
}

impl Kiro {
    pub fn new() -> Self {
        Kiro::at(super::tool_dir("KIRO_HOME", &[".kiro"]))
    }

    pub fn at(dir: Option<PathBuf>) -> Self {
        Kiro {
            dir,
            sessions: Sessions::default(),
        }
    }

    fn sessions_dir(&self) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join("sessions").join("cli"))
    }

    fn files(&self) -> Vec<PathBuf> {
        self.sessions_dir()
            .map(|dir| files_in(&dir, ".jsonl").into_iter().map(|(path, _)| path).collect())
            .unwrap_or_default()
    }

    /// The sessions that `processes` of Kiro CLI run.
    fn running(&mut self, processes: &[Proc]) -> Vec<Live> {
        let files = self.files();
        self.sessions.running(processes, || files, read_head, Source::Jsonl)
    }
}

impl Default for Kiro {
    fn default() -> Self {
        Kiro::new()
    }
}

impl Provider for Kiro {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    /// `~/.kiro` also belongs to the Kiro IDE; only the CLI's session folder counts.
    fn found(&self) -> bool {
        self.sessions_dir().is_some_and(|dir| dir.is_dir())
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        if self.dir.is_none() {
            return Vec::new();
        }
        let processes = procs.of_tool("kiro-cli", &[]);
        self.running(&processes)
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &live.source else { return None };
        Some(Box::new(KiroReader::new(path)))
    }

    fn archive(&self) -> Vec<Archived> {
        self.files()
            .into_iter()
            .filter_map(|path| {
                let (size, modified) = file_stamp(&path)?;
                // The companion document changes too (titles, credits), but adds nothing the usage index counts.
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
        Some(Box::new(KiroReader::new(path)))
    }

    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("kiro-cli chat --resume-id {session_id}"))
    }

    fn record_kinds(&self) -> Option<(&'static str, &'static [&'static str])> {
        Some(("kind", &["Prompt", "AssistantMessage", "ToolResults", "Clear"]))
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::StreamReader;
    use super::super::common::testing::{read, temp};
    use super::*;

    /// A synthetic session. Field names are those of CodeBurn's parser and fixtures, values are made up.
    const EVENTS: &[&str] = &[
        r#"{"version":"1","kind":"Prompt","data":{"message_id":"m1","content":[{"kind":"text","data":"read the file"}],"meta":{"timestamp":1796461200}}}"#,
        r#"{"version":"1","kind":"AssistantMessage","data":{"message_id":"m2","content":[{"kind":"text","data":"Reading it."},{"kind":"toolUse","data":{"toolUseId":"t1","name":"read","input":{"path":"a.txt"}}}]}}"#,
        r#"{"version":"1","kind":"ToolResults","data":{"message_id":"m3","content":[{"kind":"text","data":"file contents"}],"results":{"t1":{"output":"ok"}}}}"#,
    ];

    const META: &str = r#"{"session_id":"s-1","cwd":"/tmp/demo","created_at":"2026-12-05T09:00:00Z","updated_at":"2026-12-05T09:01:00Z","title":"Read a file","profile_arn":"arn:SECRET","user_id":"SECRET","session_state":{"rts_model_state":{"model_info":{"model_id":"claude-sonnet-4-6"}},"conversation_metadata":{"user_turn_metadatas":[{"end_timestamp":"2026-12-05T09:01:00Z","metering_usage":[{"value":0.5,"unit":"credit"}]}]}}}"#;

    fn parse(lines: &[&str]) -> Stats {
        read(&mut StreamReader::<KiroParser>::of(&lines.join("\n")))
    }

    #[test]
    fn reads_prompts_replies_and_tool_calls_without_usage() {
        let stats = parse(EVENTS);
        assert_eq!((stats.prompts, stats.tools, stats.tool_errors), (1, 1, 0));
        assert_eq!(stats.status_hint, Some("busy"), "a tool result is followed by the model");
        assert!(stats.running_tools().is_empty(), "the result closed the call");
        assert!(stats.usage().is_empty(), "credits are not tokens");
        assert_eq!(stats.cost(), (None, false));
        let events: Vec<_> = stats.events.iter().map(|event| (event.at, event.text.as_str())).collect();
        let at = Some(1_796_461_200_000);
        assert_eq!(events, [(at, "read the file"), (at, "Reading it."), (at, "read · a.txt")]);
    }

    #[test]
    fn ends_the_turn_at_a_reply_without_tools_and_ignores_what_it_does_not_know() {
        let more = [
            r#"{"version":"1","kind":"AssistantMessage","data":{"message_id":"m4","content":[{"kind":"text","data":"Done."}]}}"#,
            r#"{"version":"1","kind":"Clear","data":{}}"#,
            r#"{"version":"2","kind":"SomethingNew","data":{"x":1}}"#,
            r#"{"version":"1","kind":"Prompt","data":"not an object"}"#,
            r#"{"version":"1","kind":"AssistantMessage","data":{"content":[{"kind":"toolUse"}]}}"#,
            "{ not json",
        ];
        let lines: Vec<&str> = EVENTS.iter().chain(&more[..4]).copied().collect();
        let stats = parse(&lines);
        assert_eq!((stats.status_hint, stats.turns, stats.prompts), (Some("idle"), 1, 1));
        assert!(stats.events.iter().any(|event| event.text == "Turn finished"));
        let lines: Vec<&str> = EVENTS.iter().chain(&more[..]).copied().collect();
        assert_eq!(parse(&lines).tools, 1, "a tool use without data is not a call");
    }

    #[test]
    fn lists_sessions_finds_the_running_one_and_never_reads_account_fields() {
        let dir = temp("kiro");
        let cli = dir.join("sessions").join("cli");
        fs::create_dir_all(&cli).unwrap();
        let path = cli.join("s-1.jsonl");
        fs::write(&path, EVENTS.join("\n") + "\n").unwrap();
        fs::write(cli.join("s-1.json"), META).unwrap();
        fs::write(cli.join("s-2.jsonl"), EVENTS.join("\n") + "\n").unwrap();
        fs::write(
            cli.join("s-2.json"),
            r#"{"session_id":"s-2","cwd":"/tmp/other","session_state":"odd"}"#,
        )
        .unwrap();

        let mut kiro = Kiro::at(Some(dir.clone()));
        assert!(kiro.found());
        let archive = kiro.archive();
        let ids: Vec<_> = archive.iter().map(|item| item.session_id.as_str()).collect();
        assert_eq!(ids, ["s-1", "s-2"], "the companion documents are not sessions");

        let stats = read(kiro.open_archived(&archive[0]).unwrap().as_mut());
        assert_eq!(
            (stats.cwd.as_deref(), stats.title.as_deref(), stats.model.as_deref()),
            (Some("/tmp/demo"), Some("Read a file"), Some("claude-sonnet-4-6"))
        );
        assert_eq!(stats.last_activity, Some(1_796_461_260_000), "the document's last change counts");
        assert!(stats.usage().is_empty());
        let seen = format!("{:?} {:?} {:?}", stats.events, stats.title, read_head(&path));
        assert!(!seen.contains("SECRET"));
        assert_eq!(
            read_head(&cli.join("s-2.jsonl")).unwrap().cwd,
            "/tmp/other",
            "a state of another shape"
        );

        let process = Proc {
            pid: 42,
            started: 1,
            cwd: Some(PathBuf::from("/tmp/demo")),
        };
        let lives = kiro.running(&[process]);
        assert_eq!(lives.len(), 1);
        assert_eq!(
            (
                lives[0].session_id.as_str(),
                lives[0].pid,
                lives[0].name.as_deref(),
                lives[0].status.as_deref()
            ),
            ("s-1", Some(42), Some("Read a file"), None)
        );
        assert_eq!(lives[0].started_at, Some(1_796_461_200_000));
        assert!(kiro.running(&[]).is_empty());
        assert_eq!(kiro.resume_command("s-1").as_deref(), Some("kiro-cli chat --resume-id s-1"));
        assert!(Kiro::at(None).archive().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
