//! Cline CLI: one folder per session, `<sessions>/<id>/`, under `$CLINE_SESSION_DATA_DIR`, else
//! `$CLINE_DATA_DIR/sessions`, else `$CLINE_DIR/data/sessions`, else `~/.cline/data/sessions` (the same place on
//! Windows, macOS and Linux: the home folder is `%USERPROFILE%` or `$HOME`). In it:
//! - `<id>.json`, the manifest `{version, session_id, source, pid, started_at, ended_at?, status, provider, model,
//!   cwd, workspace_root, prompt?, metadata{title?}, messages_path}`, rewritten whenever the status changes;
//! - `<id>.messages.json`, the document `{version, updated_at, sessionId, messages[]}` rewritten as a whole, each
//!   message `{id, role, content[], ts, modelInfo{id, provider}, metrics{inputTokens, outputTokens,
//!   cacheReadTokens, cacheWriteTokens, cost}}` with Anthropic-shaped blocks `text`, `thinking`, `tool_use`,
//!   `tool_result{tool_use_id, is_error}`.
//!
//! Verified in upstream source (cline/cline, `sdk/packages`): `shared/src/storage/paths.ts` (folders and variables),
//! `core/src/services/session-artifacts.ts` (file names), `core/src/session/models/session-manifest.ts` (manifest),
//! `shared/src/session/records.ts` (statuses), `core/src/runtime/host/local-runtime-host.ts` (`updateStatus` writes
//! the status into the manifest: `running` while a turn runs, `pending` while work is queued, `idle` between turns,
//! then `completed` / `failed` / `cancelled`), `core/docs/messages-contract-v1.md` (messages), and
//! `llms/src/providers/ai-sdk.ts` (`inputTokens` includes the cache reads and writes, so they are subtracted).
//! `sessions.db` (in `data/db/`) holds the same rows as the manifests; it is not needed and not read.
//!
//! Cline records its pid and status, so a session runs while its status is not final and its pid is alive. Whether
//! Cline waits for a tool approval is not recorded: the status is `busy` or `idle`, never `waiting`.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use super::common::{MAX_DOC, dirs_in, file_stamp, iso_ms, number_at, text_at, time_ms};
use super::{Archived, Live, ProcessTable, Provider, Reader, Source, home};
use crate::pricing::Usage;
use crate::transcript::{Stats, lenient, summarize_input};

pub const ID: &str = "cline";
const LIST_EVERY: Duration = Duration::from_secs(10);
/// A manifest is a few KB; one far larger is not one.
const MAX_MANIFEST: u64 = 4 << 20;
/// Tools whose `path` argument names a file they change.
const EDIT_TOOLS: &[&str] = &["editor"];

/// The fields of a manifest that are shown. Everything else (the metadata of the hub, of forks, of the client) is
/// not deserialized.
#[derive(Debug, Clone, Default, Deserialize)]
struct Manifest {
    #[serde(default, deserialize_with = "lenient")]
    session_id: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    source: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pid: Option<u32>,
    #[serde(default, deserialize_with = "lenient")]
    started_at: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    status: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    model: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    cwd: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    metadata: Option<Metadata>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Metadata {
    #[serde(default, deserialize_with = "lenient")]
    title: Option<String>,
}

impl Manifest {
    fn title(&self) -> Option<String> {
        let title = self.metadata.as_ref()?.title.as_deref()?.trim();
        (!title.is_empty()).then(|| title.to_string())
    }

    fn started_ms(&self) -> Option<u64> {
        self.started_at.as_deref().and_then(iso_ms)
    }
}

fn read_manifest(path: &Path) -> Option<Manifest> {
    let (size, _) = file_stamp(path)?;
    if size > MAX_MANIFEST {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// The status the app shows for a status Cline recorded, or `None` once the session is over.
fn live_status(status: &str) -> Option<&'static str> {
    match status {
        "running" | "pending" => Some("busy"),
        "idle" => Some("idle"),
        _ => None,
    }
}

/// The files of the session in folder `dir`: its manifest and its messages.
fn files_of(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let id = dir.file_name()?.to_string_lossy().into_owned();
    Some((dir.join(format!("{id}.json")), dir.join(format!("{id}.messages.json"))))
}

/// Puts a session's manifest and messages into `sink`.
fn parse(manifest: Option<&Manifest>, messages: &[u8], sink: &mut Stats) {
    if let Some(manifest) = manifest {
        sink.cwd = manifest.cwd.clone().filter(|cwd| !cwd.is_empty());
        sink.title = manifest.title();
        if let Some(model) = manifest.model.as_deref().filter(|model| !model.is_empty()) {
            sink.model = Some(model.to_string());
        }
        sink.touch(manifest.started_ms());
    }
    let Ok(document) = serde_json::from_slice::<Value>(messages) else {
        return;
    };
    let mut turn_started: Option<Option<u64>> = None;
    for message in document.get("messages").and_then(Value::as_array).into_iter().flatten() {
        let at = message.get("ts").and_then(time_ms);
        sink.touch(at);
        let blocks = message.get("content").and_then(Value::as_array);
        match text_at(message, &["role"]).unwrap_or_default() {
            "user" => {
                let mut texts = Vec::new();
                let mut results = false;
                for block in blocks.into_iter().flatten() {
                    match text_at(block, &["type"]).unwrap_or_default() {
                        "text" => texts.extend(text_at(block, &["text"])),
                        "tool_result" => {
                            results = true;
                            let failed = block.get("is_error").and_then(Value::as_bool) == Some(true);
                            sink.tool_result(text_at(block, &["tool_use_id"]), failed, at);
                        }
                        _ => {}
                    }
                }
                // Text next to tool results is what Cline adds to them, not a prompt.
                let prompt = texts.join(" ");
                if !results && !prompt.trim().is_empty() {
                    sink.prompt(at, &prompt);
                    turn_started = Some(at);
                }
                sink.set_status("busy", at);
            }
            "assistant" => {
                let model = text_at(message, &["modelInfo", "id"]).unwrap_or("unknown");
                let mut called = false;
                for block in blocks.into_iter().flatten() {
                    match text_at(block, &["type"]).unwrap_or_default() {
                        "text" => sink.reply(at, text_at(block, &["text"]).unwrap_or_default()),
                        "tool_use" => {
                            called = true;
                            let name = text_at(block, &["name"]).unwrap_or("tool");
                            let input = block.get("input").and_then(Value::as_object);
                            let detail = input.and_then(summarize_input);
                            let edited = input
                                .filter(|_| EDIT_TOOLS.contains(&name))
                                .and_then(|input| input.get("path")?.as_str());
                            sink.tool_call(at, text_at(block, &["id"]).map(str::to_string), name, detail.as_deref(), edited);
                        }
                        _ => {}
                    }
                }
                if let Some(metrics) = message.get("metrics") {
                    // `inputTokens` is the whole prompt, cache reads and writes included.
                    let prompt = number_at(metrics, &["inputTokens"]).unwrap_or(0);
                    let read = number_at(metrics, &["cacheReadTokens"]).unwrap_or(0);
                    let written = number_at(metrics, &["cacheWriteTokens"]).unwrap_or(0);
                    let usage = Usage {
                        input: prompt.saturating_sub(read + written),
                        output: number_at(metrics, &["outputTokens"]).unwrap_or(0),
                        cache_read: read,
                        cache_write_5m: written,
                        ..Usage::default()
                    };
                    let key = text_at(message, &["id"]).map_or_else(|| format!("{at:?}"), str::to_string);
                    sink.add_usage(&key, model, usage, at);
                    sink.set_context(prompt, None, at);
                }
                if called {
                    turn_started.get_or_insert(at);
                    sink.set_status("busy", at);
                } else if message.get("metrics").is_some() {
                    // Only the last message of a turn carries its metrics.
                    if let Some(started) = turn_started.take() {
                        sink.turn_done(at, at.zip(started).map(|(end, start)| end.saturating_sub(start)));
                    }
                    sink.set_status("idle", at);
                }
            }
            _ => {}
        }
    }
}

/// Size and time of the manifest (if there is one) and of the messages.
type Stamp = (Option<(u64, u64)>, (u64, u64));

/// Reads a session's manifest and messages again whenever either changed.
struct ClineReader {
    manifest: PathBuf,
    messages: PathBuf,
    stamp: Option<Stamp>,
}

impl Reader for ClineReader {
    fn refresh(&mut self, _budget: u64, sink: &mut Stats) -> io::Result<()> {
        let messages = file_stamp(&self.messages).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let stamp = (file_stamp(&self.manifest), messages);
        if self.stamp == Some(stamp) {
            return Ok(());
        }
        if messages.0 > MAX_DOC {
            return Err(io::Error::other("session document is too large"));
        }
        let bytes = std::fs::read(&self.messages)?;
        *sink = Stats::default();
        parse(read_manifest(&self.manifest).as_ref(), &bytes, sink);
        self.stamp = Some(stamp);
        Ok(())
    }
}

pub struct Cline {
    dir: Option<PathBuf>,
    listed: Option<Instant>,
    folders: Vec<PathBuf>,
    /// Manifests already read, by path, with the size and time of the file then.
    manifests: HashMap<PathBuf, ((u64, u64), Option<Manifest>)>,
}

impl Cline {
    pub fn new() -> Self {
        let variable = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|dir| dir.is_absolute());
        let dir = variable("CLINE_SESSION_DATA_DIR")
            .or_else(|| variable("CLINE_DATA_DIR").map(|dir| dir.join("sessions")))
            .or_else(|| variable("CLINE_DIR").map(|dir| dir.join("data").join("sessions")))
            .or_else(|| home().map(|home| home.join(".cline").join("data").join("sessions")));
        Cline::at(dir)
    }

    /// `dir` is the folder that holds one folder per session.
    pub fn at(dir: Option<PathBuf>) -> Self {
        Cline {
            dir,
            listed: None,
            folders: Vec::new(),
            manifests: HashMap::new(),
        }
    }

    /// A manifest, read again only when its file changed.
    fn manifest(&mut self, path: &Path) -> Option<Manifest> {
        let stamp = file_stamp(path)?;
        if let Some((seen, manifest)) = self.manifests.get(path)
            && *seen == stamp
        {
            return manifest.clone();
        }
        let manifest = read_manifest(path);
        self.manifests.insert(path.to_path_buf(), (stamp, manifest.clone()));
        manifest
    }

    fn reader(&self, messages: &Path) -> Option<Box<dyn Reader>> {
        let dir = messages.parent()?;
        let (manifest, _) = files_of(dir)?;
        Some(Box::new(ClineReader {
            manifest,
            messages: messages.to_path_buf(),
            stamp: None,
        }))
    }
}

impl Default for Cline {
    fn default() -> Self {
        Cline::new()
    }
}

impl Provider for Cline {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        let Some(dir) = self.dir.clone() else { return Vec::new() };
        if self.listed.is_none_or(|at| at.elapsed() >= LIST_EVERY) {
            self.listed = Some(Instant::now());
            self.folders = dirs_in(&dir).into_iter().map(|(path, _)| path).collect();
            let folders = &self.folders;
            self.manifests
                .retain(|path, _| path.parent().is_some_and(|parent| folders.iter().any(|folder| folder == parent)));
        }
        let mut lives = Vec::new();
        for folder in self.folders.clone() {
            let Some((manifest_path, messages)) = files_of(&folder) else {
                continue;
            };
            let Some(manifest) = self.manifest(&manifest_path) else { continue };
            let Some(status) = manifest.status.as_deref().and_then(live_status) else {
                continue;
            };
            let started_at = manifest.started_ms();
            let Some(pid) = manifest.pid.filter(|pid| *pid > 0) else { continue };
            if !procs.alive(pid, started_at) {
                continue;
            }
            let session_id = manifest.session_id.clone().unwrap_or_else(|| {
                folder
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
            lives.push(Live {
                session_id,
                pid: Some(pid),
                cwd: manifest.cwd.clone().unwrap_or_default(),
                name: manifest.title(),
                started_at,
                status: Some(status.to_string()),
                status_since: None,
                version: None,
                kind: None,
                entrypoint: manifest.source.clone(),
                source: Source::JsonDoc(messages),
            });
        }
        lives
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::JsonDoc(path) = &live.source else { return None };
        self.reader(path)
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(dir) = &self.dir else { return Vec::new() };
        dirs_in(dir)
            .into_iter()
            .filter_map(|(folder, id)| {
                let (_, messages) = files_of(&folder)?;
                let (size, modified) = file_stamp(&messages)?;
                Some(Archived {
                    session_id: id,
                    source: Source::JsonDoc(messages),
                    modified,
                    size,
                })
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::JsonDoc(path) = &archived.source else { return None };
        self.reader(path)
    }

    /// `cline --id <session id>`: "Resume an existing session by ID" (`apps/cli/src/commands/program.ts`).
    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("cline --id {session_id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    /// A synthetic session: every field name is real, every value is made up.
    const MESSAGES: &str = r#"{
        "version": 1, "updated_at": "2026-12-05T09:00:09.000Z", "agent": "lead", "sessionId": "s-1",
        "messages": [
            {"id": "m1", "role": "user", "ts": 1796461200000, "content": [{"type": "text", "text": "fix the build"}]},
            {"id": "m2", "role": "assistant", "ts": 1796461203000, "modelInfo": {"id": "claude-sonnet-4-6", "provider": "anthropic"},
             "content": [{"type": "thinking", "thinking": "look first"},
                         {"type": "tool_use", "id": "c1", "name": "editor", "input": {"command": "create", "path": "/tmp/demo/a.rs"}},
                         {"type": "tool_use", "id": "c2", "name": "run_commands", "input": {"commands": ["cargo build"]}}]},
            {"id": "m3", "role": "user", "ts": 1796461204000, "content": [
                {"type": "tool_result", "tool_use_id": "c1", "content": "ok", "is_error": false},
                {"type": "tool_result", "tool_use_id": "c2", "content": "error[E0308]", "is_error": true},
                {"type": "text", "text": "<environment_details>…</environment_details>"}]},
            {"id": "m4", "role": "assistant", "ts": 1796461209000, "modelInfo": {"id": "claude-sonnet-4-6", "provider": "anthropic"},
             "metrics": {"inputTokens": 1000, "outputTokens": 50, "cacheReadTokens": 600, "cacheWriteTokens": 100, "cost": 9.99},
             "content": [{"type": "text", "text": "The build fails on a type error."}]},
            {"id": "m5", "role": "brand_new_role", "content": "not a list"},
            {"id": "m6", "role": "assistant", "content": [{"type": "something_new", "data": 1}]}
        ],
        "system_prompt": "…"
    }"#;

    fn manifest(status: &str, pid: u32, started_at: &str) -> String {
        serde_json::json!({
            "version": 1, "session_id": "s-1", "source": "cli", "pid": pid, "started_at": started_at, "status": status,
            "interactive": true, "provider": "anthropic", "model": "claude-sonnet-4-6", "cwd": "/tmp/demo",
            "workspace_root": "/tmp/demo", "enable_tools": true, "enable_spawn": false, "enable_teams": false,
            "metadata": {"title": "Fix the build", "hubCapabilityOwnerClientId": "client-1", "fork": {"forkedAt": 5}},
            "messages_path": "/tmp/elsewhere/s-1.messages.json", "brand_new_field": [1, 2]
        })
        .to_string()
    }

    fn session(dir: &Path, status: &str, pid: u32, started_at: &str) -> PathBuf {
        let folder = dir.join("s-1");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("s-1.json"), manifest(status, pid, started_at)).unwrap();
        fs::write(folder.join("s-1.messages.json"), MESSAGES).unwrap();
        folder
    }

    #[test]
    fn counts_the_tokens_of_each_turn_without_the_cache_in_the_input() {
        let manifest: Manifest = serde_json::from_str(&manifest("idle", 1, "2026-12-05T09:00:00.000Z")).unwrap();
        let mut stats = Stats::default();
        parse(Some(&manifest), MESSAGES.as_bytes(), &mut stats);
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.cache_read, usage.cache_write_5m, usage.output),
            (300, 600, 100, 50),
            "the input count includes the cache reads and writes"
        );
        assert_eq!(stats.context_tokens, Some(1000));
        assert_eq!((stats.prompts, stats.turns, stats.tools, stats.tool_errors), (1, 1, 2, 1));
        assert_eq!(
            stats.status_hint,
            Some("idle"),
            "a reply with the turn's metrics and no tool call ends the turn"
        );
        assert_eq!(
            (stats.cwd.as_deref(), stats.title.as_deref(), stats.model.as_deref()),
            (Some("/tmp/demo"), Some("Fix the build"), Some("claude-sonnet-4-6"))
        );
        let events: Vec<_> = stats.events.iter().map(|event| (event.text.as_str(), event.error)).collect();
        assert_eq!(
            events,
            [
                ("fix the build", false),
                ("editor · create", false),
                ("run_commands", true),
                ("The build fails on a type error.", false),
                ("Turn finished", false)
            ],
            "thinking is not a reply and text next to tool results is not a prompt"
        );
        assert_eq!(stats.events.back().and_then(|event| event.duration_ms), Some(9000));
        assert!(stats.cost().0.is_some_and(|cost| cost < 1.0), "the tool's own cost is not used");
    }

    #[test]
    fn tolerates_a_broken_document_and_a_manifest_of_unexpected_types() {
        let mut stats = Stats::default();
        parse(None, b"{ not json", &mut stats);
        assert_eq!((stats.prompts, stats.usage().output), (0, 0));
        let odd: Manifest = serde_json::from_str(r#"{"pid": "seven", "status": 3, "metadata": "none", "cwd": "/x"}"#).unwrap();
        assert_eq!(
            (odd.pid, odd.status.as_deref(), odd.title(), odd.cwd.as_deref()),
            (None, None, None, Some("/x"))
        );
        let running = r#"{"messages": [{"id": "a", "role": "assistant", "ts": "2026-12-05T09:00:00Z",
            "content": [{"type": "tool_use", "id": "c9", "name": "read_files", "input": {"files": []}}]}]}"#;
        let mut stats = Stats::default();
        parse(None, running.as_bytes(), &mut stats);
        assert_eq!(
            (stats.status_hint, stats.running_tools()),
            (Some("busy"), vec!["read_files".to_string()])
        );
        assert_eq!(stats.last_activity, Some(1_796_461_200_000));
    }

    #[test]
    fn a_session_runs_while_its_status_is_open_and_its_pid_alive() {
        let dir = temp("cline");
        let now = chrono::Utc::now().to_rfc3339();
        let folder = session(&dir, "running", std::process::id(), &now);
        fs::create_dir_all(dir.join("empty")).unwrap();
        let mut cline = Cline::at(Some(dir.clone()));
        let mut procs = ProcessTable::default();
        let lives = cline.discover(&mut procs);
        assert_eq!(lives.len(), 1);
        let live = &lives[0];
        assert_eq!(
            (live.session_id.as_str(), live.pid, live.status.as_deref(), live.cwd.as_str()),
            ("s-1", Some(std::process::id()), Some("busy"), "/tmp/demo")
        );
        assert_eq!(
            (live.name.as_deref(), live.entrypoint.as_deref()),
            (Some("Fix the build"), Some("cli"))
        );
        assert_eq!(
            live.source,
            Source::JsonDoc(folder.join("s-1.messages.json")),
            "the canonical file, not messages_path"
        );
        let stats = read(cline.open(live).unwrap().as_mut());
        assert_eq!((stats.usage().output, stats.title.as_deref()), (50, Some("Fix the build")));

        let check = |status: &str, pid: u32, started: &str| {
            fs::write(folder.join("s-1.json"), manifest(status, pid, started)).unwrap();
            let mut cline = Cline::at(Some(dir.clone()));
            cline
                .discover(&mut ProcessTable::default())
                .into_iter()
                .map(|live| live.status)
                .collect::<Vec<_>>()
        };
        assert_eq!(check("idle", std::process::id(), &now), [Some("idle".to_string())]);
        assert_eq!(check("pending", std::process::id(), &now), [Some("busy".to_string())]);
        assert!(check("completed", std::process::id(), &now).is_empty(), "a final status");
        assert!(check("brand_new", std::process::id(), &now).is_empty(), "an unknown status");
        assert!(
            check("running", std::process::id(), "2001-01-01T00:00:00Z").is_empty(),
            "the pid belongs to a process that started after the session"
        );
        assert!(check("running", 0, &now).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lists_every_session_folder_with_its_messages() {
        let dir = temp("cline-archive");
        session(&dir, "completed", 1, "2026-12-05T09:00:00Z");
        fs::create_dir_all(dir.join("no-messages")).unwrap();
        fs::write(dir.join("sessions.index.json"), "{}").unwrap();
        let cline = Cline::at(Some(dir.clone()));
        assert!(cline.found());
        let archive = cline.archive();
        assert_eq!(archive.len(), 1);
        assert_eq!(archive[0].session_id, "s-1");
        assert_eq!(archive[0].size, MESSAGES.len() as u64);
        let mut reader = cline.open_archived(&archive[0]).unwrap();
        let stats = read(reader.as_mut());
        assert_eq!((stats.usage().input, stats.turns), (300, 1));
        let mut again = Stats::default();
        reader.refresh(0, &mut again).unwrap();
        assert_eq!(again.prompts, 0, "unchanged files are not read again");
        assert_eq!(cline.resume_command("s-1").as_deref(), Some("cline --id s-1"));
        assert!(Cline::at(None).archive().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
