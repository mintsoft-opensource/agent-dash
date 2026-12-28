//! Qwen Code: `projects/<folder>/chats/<session id>.jsonl` under `$QWEN_RUNTIME_DIR`, `$QWEN_HOME` or `~/.qwen`,
//! one `{uuid, sessionId, timestamp, type, subtype?, cwd, version, gitBranch, model, message.parts[]}` record per line.
//!
//! Qwen Code keeps no record of what runs: a session counts as running when a `qwen` process sits in the session's
//! folder and the file was written since the process started. The status is read off the last record, so it is
//! inferred: a prompt or a tool result means the model works, a reply that calls a tool means the tool runs (or
//! waits for approval, which the file does not tell apart), a reply of text alone ends the turn.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::common::{
    Head, JsonlReader, LineParser, Sessions, dirs_in, file_stamp, files_in, first_record, iso_ms, number_at, part_texts, text_at,
};
use super::{Archived, Live, ProcessTable, Provider, Reader, Source, folder_name, home};
use crate::extensions::{self, Extension, Scope};
use crate::pricing::Usage;
use crate::transcript::{Stats, summarize_input};

pub const ID: &str = "qwen";
const HEAD_BYTES: u64 = 1 << 20;
/// Tools whose `file_path` argument names a file they change.
const EDIT_TOOLS: &[&str] = &["write_file", "edit", "replace"];

#[derive(Default)]
pub(crate) struct QwenParser {
    /// When the turn that is running started; `None` between turns.
    turn_started: Option<Option<u64>>,
}

impl QwenParser {
    fn end_turn(&mut self, at: Option<u64>, sink: &mut Stats) {
        if let Some(started) = self.turn_started.take() {
            let duration = at.zip(started).map(|(end, start)| end.saturating_sub(start));
            sink.turn_done(at, duration);
        }
        sink.set_status("idle", at);
    }
}

impl LineParser for QwenParser {
    fn line(&mut self, raw: &[u8], sink: &mut Stats) {
        let Ok(record) = serde_json::from_slice::<Value>(raw) else { return };
        let at = text_at(&record, &["timestamp"]).and_then(iso_ms);
        sink.touch(at);
        if let Some(cwd) = text_at(&record, &["cwd"]) {
            sink.cwd = Some(cwd.to_string());
        }
        if let Some(branch) = text_at(&record, &["gitBranch"]) {
            sink.branch = Some(branch.to_string());
        }
        let parts = record.get("message").and_then(|message| message.get("parts"));
        match text_at(&record, &["type"]).unwrap_or_default() {
            "user" => {
                let prompt = part_texts(parts);
                if !prompt.is_empty() {
                    sink.prompt(at, &prompt);
                    self.turn_started = Some(at);
                    sink.set_status("busy", at);
                }
            }
            "assistant" => {
                let model = text_at(&record, &["model"]).unwrap_or("unknown");
                if let Some(usage) = record.get("usageMetadata") {
                    // The prompt count includes the cached tokens and the candidates count the thoughts.
                    let prompt = number_at(usage, &["promptTokenCount"]).unwrap_or(0);
                    let cached = number_at(usage, &["cachedContentTokenCount"]).unwrap_or(0).min(prompt);
                    let usage = Usage {
                        input: prompt - cached,
                        output: number_at(usage, &["candidatesTokenCount"]).unwrap_or(0),
                        cache_read: cached,
                        ..Usage::default()
                    };
                    let key = text_at(&record, &["uuid"]).map(str::to_string).unwrap_or_else(|| format!("{at:?}"));
                    sink.add_usage(&key, model, usage, at);
                    sink.set_context(prompt, number_at(&record, &["contextWindowSize"]), at);
                }
                let mut called = false;
                for part in parts.and_then(Value::as_array).into_iter().flatten() {
                    if let Some(call) = part.get("functionCall") {
                        called = true;
                        let name = text_at(call, &["name"]).unwrap_or("tool");
                        let args = call.get("args").and_then(Value::as_object);
                        let detail = args.and_then(summarize_input);
                        let edited = args
                            .filter(|_| EDIT_TOOLS.contains(&name))
                            .and_then(|args| args.get("file_path")?.as_str());
                        sink.tool_call(at, text_at(call, &["id"]).map(str::to_string), name, detail.as_deref(), edited);
                    } else if part.get("thought").and_then(Value::as_bool) != Some(true)
                        && let Some(text) = part.get("text").and_then(Value::as_str)
                    {
                        sink.reply(at, text);
                    }
                }
                if called {
                    self.turn_started.get_or_insert(at);
                    sink.set_status("busy", at);
                } else {
                    self.end_turn(at, sink);
                }
            }
            "tool_result" => {
                let result = record.get("toolCallResult");
                let failed =
                    result.is_some_and(|result| text_at(result, &["status"]) == Some("error") || text_at(result, &["errorType"]).is_some());
                sink.tool_result(result.and_then(|result| text_at(result, &["callId"])), failed, at);
                sink.set_status("busy", at);
            }
            "system" => match text_at(&record, &["subtype"]).unwrap_or_default() {
                "custom_title" => {
                    if let Some(title) = text_at(&record, &["systemPayload", "customTitle"]) {
                        sink.title = Some(title.to_string());
                    }
                }
                "turn_result" => self.end_turn(at, sink),
                // `ui_telemetry` repeats the usage of the reply before it; everything else is not about the turn.
                _ => {}
            },
            _ => {}
        }
    }
}

fn read_head(path: &Path) -> Option<Head> {
    let record = first_record(path, HEAD_BYTES)?;
    Some(Head {
        session_id: text_at(&record, &["sessionId"])?.to_string(),
        cwd: text_at(&record, &["cwd"])?.to_string(),
        started_at: text_at(&record, &["timestamp"]).and_then(iso_ms),
        version: text_at(&record, &["version"]).map(str::to_string),
        name: None,
    })
}

/// Every chat file below `projects/`.
fn chats(projects: &Path) -> Vec<PathBuf> {
    dirs_in(projects)
        .into_iter()
        .flat_map(|(project, _)| files_in(&project.join("chats"), ".jsonl"))
        .map(|(path, _)| path)
        .collect()
}

pub struct Qwen {
    home: Option<PathBuf>,
    /// Where the session files are: the runtime folder when one is set, the home folder otherwise.
    runtime: Option<PathBuf>,
    sessions: Sessions,
}

impl Qwen {
    pub fn new() -> Self {
        let home = super::tool_dir("QWEN_HOME", &[".qwen"]);
        let runtime = std::env::var_os("QWEN_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute());
        Qwen::at(home.clone(), runtime.or(home))
    }

    pub fn at(home: Option<PathBuf>, runtime: Option<PathBuf>) -> Self {
        Qwen {
            home,
            runtime,
            sessions: Sessions::default(),
        }
    }

    fn projects(&self) -> Option<PathBuf> {
        Some(self.runtime.as_ref()?.join("projects"))
    }
}

impl Default for Qwen {
    fn default() -> Self {
        Qwen::new()
    }
}

impl Provider for Qwen {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.home.clone()
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        let Some(projects) = self.projects() else { return Vec::new() };
        let processes = procs.of_tool("qwen", &["@qwen-code/qwen-code"]);
        self.sessions.running(&processes, || chats(&projects), read_head, Source::Jsonl)
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &live.source else { return None };
        Some(Box::new(JsonlReader::<QwenParser>::new(path.clone())))
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(projects) = self.projects() else { return Vec::new() };
        chats(&projects)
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
        Some(Box::new(JsonlReader::<QwenParser>::new(path.clone())))
    }

    fn extensions(&self, project_dirs: &[PathBuf]) -> Vec<Extension> {
        let mut items = Vec::new();
        if let Some(home) = &self.home {
            items.extend(extensions::read_only(home, ID, Scope::User, "user"));
        }
        if let Some(shared) = home().map(|home| home.join(".agents")) {
            items.extend(extensions::read_only(&shared, ID, Scope::User, "shared"));
        }
        for project in project_dirs {
            let owner = folder_name(&project.to_string_lossy());
            items.extend(extensions::read_only(&project.join(".qwen"), ID, Scope::Project, &owner));
        }
        items
    }

    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("qwen --resume {session_id}"))
    }

    fn record_kinds(&self) -> Option<(&'static str, &'static [&'static str])> {
        Some(("type", &["user", "assistant", "tool_result", "system"]))
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::StreamReader;
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    /// The synthetic chat of the spec: every field name is real, every value is made up.
    const CHAT: &[&str] = &[
        r#"{"uuid":"u1","parentUuid":null,"sessionId":"s-1","timestamp":"2026-12-05T09:00:00.000Z","type":"user","cwd":"/tmp/demo","version":"0.14.0","gitBranch":"main","message":{"role":"user","parts":[{"text":"hello"}]}}"#,
        r#"{"uuid":"u2","parentUuid":"u1","sessionId":"s-1","timestamp":"2026-12-05T09:00:03.000Z","type":"assistant","cwd":"/tmp/demo","version":"0.14.0","model":"coder-model","message":{"role":"model","parts":[{"text":"planning","thought":true},{"functionCall":{"id":"c1","name":"write_file","args":{"file_path":"a.txt"}}}]},"usageMetadata":{"promptTokenCount":100,"candidatesTokenCount":20,"thoughtsTokenCount":5,"cachedContentTokenCount":40,"totalTokenCount":120},"contextWindowSize":1000000}"#,
        r#"{"uuid":"t1","parentUuid":"u2","sessionId":"s-1","timestamp":"2026-12-05T09:00:03.100Z","type":"system","subtype":"ui_telemetry","cwd":"/tmp/demo","systemPayload":{"uiEvent":{"input_token_count":100,"output_token_count":20}}}"#,
        r#"{"uuid":"u3","parentUuid":"u2","sessionId":"s-1","timestamp":"2026-12-05T09:00:04.000Z","type":"tool_result","cwd":"/tmp/demo","version":"0.14.0","message":{"role":"user","parts":[{"functionResponse":{"id":"c1","name":"write_file","response":{"error":"denied"}}}]},"toolCallResult":{"callId":"c1","status":"error","errorType":"execution_denied"}}"#,
    ];

    fn parse(lines: &[&str]) -> Stats {
        read(&mut StreamReader::<QwenParser>::of(&lines.join("\n")))
    }

    #[test]
    fn adds_up_the_usage_of_every_reply_and_flags_a_denied_tool() {
        let stats = parse(CHAT);
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.cache_read, usage.output),
            (60, 40, 20),
            "the telemetry copy is not counted"
        );
        assert_eq!((stats.prompts, stats.turns, stats.tools, stats.tool_errors), (1, 1, 1, 1));
        assert_eq!(stats.status_hint, Some("busy"), "a tool result is followed by the model");
        assert_eq!((stats.context_tokens, stats.context_window()), (Some(100), 1_000_000));
        assert_eq!((stats.cwd.as_deref(), stats.branch.as_deref()), (Some("/tmp/demo"), Some("main")));
        assert_eq!(stats.model.as_deref(), Some("coder-model"));
        assert_eq!(stats.cost(), (None, true), "an alias without a price list has no cost");
        let events: Vec<_> = stats.events.iter().map(|event| (event.text.as_str(), event.error)).collect();
        assert_eq!(events, [("hello", false), ("write_file · a.txt", true)], "thoughts are not replies");
    }

    #[test]
    fn ends_the_turn_at_a_reply_without_a_tool_call_and_ignores_what_it_does_not_know() {
        let more = [
            r#"{"uuid":"u4","sessionId":"s-1","timestamp":"2026-12-05T09:00:09.000Z","type":"assistant","model":"coder-model","message":{"role":"model","parts":[{"text":"Could not write the file."}]},"usageMetadata":{"promptTokenCount":150,"candidatesTokenCount":10,"cachedContentTokenCount":100,"totalTokenCount":160}}"#,
            r#"{"uuid":"x1","sessionId":"s-1","timestamp":"2026-12-05T09:00:09.500Z","type":"system","subtype":"something_new","systemPayload":{"anything":[1,2]}}"#,
            r#"{"uuid":"x2","sessionId":"s-1","timestamp":"2026-12-05T09:00:09.600Z","type":"system","subtype":"custom_title","systemPayload":{"customTitle":"Demo chat","titleSource":"auto"}}"#,
            r#"{"uuid":"x3","sessionId":"s-1","timestamp":"2026-12-05T09:00:09.700Z","type":"system","subtype":"turn_result"}"#,
            r#"{"uuid":"x4","sessionId":"s-1","timestamp":"2026-12-05T09:00:09.800Z","type":"brand_new_type","payload":{}}"#,
            "{ not json",
        ];
        let lines: Vec<&str> = CHAT.iter().chain(more.iter()).copied().collect();
        let stats = parse(&lines);
        let usage = stats.usage();
        assert_eq!((usage.input, usage.cache_read, usage.output), (110, 140, 30));
        assert_eq!((stats.status_hint, stats.title.as_deref()), (Some("idle"), Some("Demo chat")));
        let done: Vec<_> = stats
            .events
            .iter()
            .filter(|event| event.text == "Turn finished")
            .map(|event| event.duration_ms)
            .collect();
        assert_eq!(done, [Some(9000)], "the turn ends once, timed from its prompt");
        assert_eq!(stats.error_streak, 1);
        assert!(stats.running_tools().is_empty());

        let next = [
            r#"{"uuid":"u9","sessionId":"s-1","timestamp":"2026-12-05T09:05:00.000Z","type":"user","message":{"role":"user","parts":[{"text":"again"}]}}"#,
        ];
        let lines: Vec<&str> = lines.iter().chain(next.iter()).copied().collect();
        assert_eq!(parse(&lines).status_hint, Some("busy"));
    }

    #[test]
    fn lists_chats_and_skills_from_a_qwen_home() {
        let home = temp("qwen-home");
        let chats = home.join("projects").join("-tmp-demo").join("chats");
        fs::create_dir_all(&chats).unwrap();
        fs::write(chats.join("s-1.jsonl"), CHAT.join("\n") + "\n").unwrap();
        fs::write(chats.join("s-1.title.json"), "{}").unwrap();
        fs::create_dir_all(home.join("projects").join("empty")).unwrap();
        fs::create_dir_all(home.join("skills").join("pdf")).unwrap();
        fs::write(
            home.join("skills").join("pdf").join("SKILL.md"),
            "---\nname: pdf\ndescription: Reads PDFs\n---\n",
        )
        .unwrap();

        let qwen = Qwen::at(Some(home.clone()), Some(home.clone()));
        assert!(qwen.found());
        let archive = qwen.archive();
        assert_eq!(archive.len(), 1, "only the chat itself, not its title file");
        assert_eq!(archive[0].session_id, "s-1");
        let stats = read(qwen.open_archived(&archive[0]).unwrap().as_mut());
        assert_eq!(stats.usage().output, 20);
        let head = read_head(&chats.join("s-1.jsonl")).unwrap();
        assert_eq!(
            (head.session_id.as_str(), head.cwd.as_str(), head.version.as_deref()),
            ("s-1", "/tmp/demo", Some("0.14.0"))
        );
        assert_eq!(head.started_at, Some(1_796_461_200_000));
        assert_eq!(qwen.resume_command("s-1").as_deref(), Some("qwen --resume s-1"));
        let skills: Vec<_> = qwen
            .extensions(&[])
            .into_iter()
            .filter(|item| item.path.starts_with(&*home.to_string_lossy()))
            .collect();
        assert_eq!(skills.len(), 1);
        assert_eq!(
            (skills[0].name.as_str(), skills[0].agent.as_str(), skills[0].removable),
            ("pdf", "qwen", false)
        );
        assert!(Qwen::at(None, None).archive().is_empty());
        fs::remove_dir_all(&home).unwrap();
    }
}
