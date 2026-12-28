//! Antigravity, the little that can be read: `~/.gemini/antigravity` (every OS; no variable that moves it is known).
//!
//! Checked on a Windows machine on 2026-12-25; the format is documented nowhere.
//! - `conversations/<id>.pb` is encrypted. It is never opened: its name and its time are all that is used.
//! - `brain/<id>/<artifact>.md` are the documents the agent wrote for the user (`task.md`, plans, walkthroughs), each
//!   with an `<artifact>.md.metadata.json` of `{artifactType, summary, updatedAt, version}`. A conversation without
//!   such documents has an empty folder or none.
//! - No prompt, reply, token count, model or working folder is recorded in the clear: the timeline is made of the
//!   documents' summaries, there is no usage and the cost shows "—".
//! - `installation_id`, `mcp_config.json`, `implicit/`, `code_tracker/` and the editor's `state.vscdb` (sign-in data
//!   may be in it) are not read either.
//! - Running: a process called `antigravity` runs and the conversation was written to since the first one started. No
//!   folder ties a conversation to one of the editor's processes, so a session has no pid. The name of the process on
//!   macOS was not checked; where it differs, conversations are only listed as ended.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::common::{file_stamp, files_in, read_head, text_at, time_ms};
use super::{Archived, Live, Proc, ProcessTable, Provider, Reader, Source};
use crate::transcript::Stats;

pub const ID: &str = "antigravity";
/// A conversation written to within this time counts as working.
const BUSY_MS: u64 = 60_000;
/// A conversation may be written a little before its process reports its start time.
const START_SLACK_MS: u64 = 5_000;
/// The start of a document, where its heading is.
const DOCUMENT_HEAD: u64 = 64 << 10;
/// Largest metadata file read. They are a few hundred bytes.
const MAX_METADATA: u64 = 1 << 20;
const METADATA: &str = ".md.metadata.json";
const TASK: &str = "task.md";

fn conversation(dir: &Path, id: &str) -> PathBuf {
    dir.join("conversations").join(format!("{id}.pb"))
}

/// The files of a conversation's documents that are read: the documents and their metadata.
fn documents(brain: &Path) -> Vec<(PathBuf, String)> {
    let mut files = files_in(brain, ".md");
    files.extend(files_in(brain, METADATA));
    files
}

/// Size and latest change of a conversation's documents.
fn documents_stamp(brain: &Path) -> (u64, u64) {
    documents(brain)
        .iter()
        .filter_map(|(path, _)| file_stamp(path))
        .fold((0, 0), |(size, latest), (bytes, modified)| (size + bytes, latest.max(modified)))
}

/// The first `# ` heading of a document.
fn heading(path: &Path) -> Option<String> {
    let head = read_head(path, DOCUMENT_HEAD)?;
    String::from_utf8_lossy(&head)
        .lines()
        .filter_map(|line| line.strip_prefix("# "))
        .map(str::trim)
        .find(|title| !title.is_empty())
        .map(str::to_string)
}

/// The heading of the task list, or of the first other document that has one.
fn title(brain: &Path) -> Option<String> {
    let mut files = files_in(brain, ".md");
    files.sort_by_key(|(_, name)| name != TASK);
    files.iter().find_map(|(path, _)| heading(path))
}

/// `(updatedAt, summary)` of every document, oldest first.
fn summaries(brain: &Path) -> Vec<(Option<u64>, String)> {
    let mut found: Vec<(Option<u64>, String)> = files_in(brain, METADATA)
        .iter()
        .filter_map(|(path, _)| {
            let record: serde_json::Value = serde_json::from_slice(&read_head(path, MAX_METADATA)?).ok()?;
            let at = record.get("updatedAt").and_then(time_ms);
            Some((at, text_at(&record, &["summary"]).unwrap_or_default().to_string()))
        })
        .collect();
    found.sort_by_key(|(at, _)| *at);
    found
}

/// Reads the documents of one conversation, again from scratch whenever one of them changed.
struct BrainReader {
    conversation: PathBuf,
    brain: PathBuf,
    stamp: Option<(u64, u64)>,
    /// The latest time the documents state themselves.
    updated: Option<u64>,
}

impl BrainReader {
    fn new(dir: &Path, id: &str) -> Self {
        BrainReader {
            conversation: conversation(dir, id),
            brain: dir.join("brain").join(id),
            stamp: None,
            updated: None,
        }
    }

    fn refresh_at(&mut self, now: u64, sink: &mut Stats) -> io::Result<()> {
        let (_, written) = file_stamp(&self.conversation).ok_or(io::ErrorKind::NotFound)?;
        let stamp = documents_stamp(&self.brain);
        if self.stamp != Some(stamp) {
            // The status goes on through a changed document: only its records are read again.
            let (hint, since) = (sink.status_hint, sink.status_since);
            *sink = Stats::default();
            (sink.status_hint, sink.status_since) = (hint, since);
            sink.title = title(&self.brain);
            self.updated = None;
            for (at, summary) in summaries(&self.brain) {
                self.updated = self.updated.max(at);
                sink.reply(at, &summary);
            }
            self.stamp = Some(stamp);
        }
        sink.last_activity = self.updated.or(Some(written));
        let busy = now <= written + BUSY_MS;
        sink.set_status(if busy { "busy" } else { "idle" }, Some(written));
        Ok(())
    }
}

impl Reader for BrainReader {
    fn refresh(&mut self, _budget: u64, sink: &mut Stats) -> io::Result<()> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64);
        self.refresh_at(now, sink)
    }
}

pub struct Antigravity {
    dir: Option<PathBuf>,
}

impl Antigravity {
    pub fn new() -> Self {
        Antigravity::at(super::home().map(|home| home.join(".gemini").join("antigravity")))
    }

    pub fn at(dir: Option<PathBuf>) -> Self {
        Antigravity { dir }
    }

    /// Every conversation: `(id, time of its last write)`. Only names and times are looked at.
    fn conversations(&self) -> Vec<(String, u64)> {
        let Some(dir) = &self.dir else { return Vec::new() };
        files_in(&dir.join("conversations"), ".pb")
            .into_iter()
            .filter_map(|(path, name)| {
                let (_, modified) = file_stamp(&path)?;
                Some((name.strip_suffix(".pb")?.to_string(), modified))
            })
            .collect()
    }

    /// The conversations written to since the first of `editor`, the editor's processes, started.
    fn running(&self, editor: &[Proc]) -> Vec<Live> {
        let Some(started) = editor.iter().map(|process| process.started * 1000).min() else {
            return Vec::new();
        };
        self.conversations()
            .into_iter()
            .filter(|(_, modified)| modified + START_SLACK_MS >= started)
            .map(|(session_id, _)| Live {
                session_id,
                pid: None,
                cwd: String::new(),
                name: None,
                started_at: None,
                status: None,
                status_since: None,
                version: None,
                kind: None,
                entrypoint: None,
                source: Source::None,
            })
            .collect()
    }

    fn reader(&self, id: &str) -> Option<Box<dyn Reader>> {
        Some(Box::new(BrainReader::new(self.dir.as_ref()?, id)))
    }
}

impl Default for Antigravity {
    fn default() -> Self {
        Antigravity::new()
    }
}

impl Provider for Antigravity {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    fn found(&self) -> bool {
        self.dir.as_ref().is_some_and(|dir| dir.join("conversations").is_dir())
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        self.running(&procs.of_tool(ID, &[]))
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        self.reader(&live.session_id)
    }

    /// `size` is that of the documents, the part that is read.
    fn archive(&self) -> Vec<Archived> {
        let Some(dir) = &self.dir else { return Vec::new() };
        self.conversations()
            .into_iter()
            .map(|(session_id, written)| {
                let (size, changed) = documents_stamp(&dir.join("brain").join(&session_id));
                Archived {
                    session_id,
                    source: Source::None,
                    modified: written.max(changed),
                    size,
                }
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        self.reader(&archived.session_id)
    }

    fn opaque(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::super::common::testing::{read, temp};
    use super::*;

    const PLANNED: &str = "11111111-2222-3333-4444-555555555555";
    const BARE: &str = "66666666-7777-8888-9999-000000000000";
    const FIRST: u64 = 1_796_461_200_000;
    const LATER: u64 = FIRST + 60_000;

    fn write_at(path: &Path, text: &str, at: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_millis(at)).unwrap();
    }

    /// Two conversations: one with a plan and a task list, one without any document. Every value is made up.
    fn home(name: &str) -> PathBuf {
        let dir = temp(name);
        write_at(&dir.join("conversations").join(format!("{PLANNED}.pb")), "encrypted", FIRST);
        write_at(&dir.join("conversations").join(format!("{BARE}.pb")), "encrypted", FIRST);
        let brain = dir.join("brain").join(PLANNED);
        write_at(&brain.join("implementation_plan.md"), "# The plan\n", FIRST);
        write_at(
            &brain.join("implementation_plan.md.metadata.json"),
            r#"{"artifactType":"ARTIFACT_TYPE_IMPLEMENTATION_PLAN","summary":"Plan the parser","updatedAt":"2026-12-05T09:00:00.123456Z","version":"1","new":{}}"#,
            FIRST,
        );
        write_at(&brain.join("task.md"), "intro\n\n#  Fix the parser \n# Second\n", LATER);
        write_at(
            &brain.join("task.md.metadata.json"),
            r#"{"artifactType":"ARTIFACT_TYPE_TASK","summary":"Parser fixed","updatedAt":"2026-12-05T09:01:00Z","version":"3"}"#,
            LATER,
        );
        write_at(&brain.join("broken.md.metadata.json"), "{ not json", FIRST);
        dir
    }

    fn item(antigravity: &Antigravity, id: &str) -> Archived {
        antigravity.archive().into_iter().find(|item| item.session_id == id).unwrap()
    }

    #[test]
    fn lists_every_conversation_and_reads_titles_and_summaries() {
        let dir = home("antigravity-list");
        let antigravity = Antigravity::at(Some(dir.clone()));
        assert!(antigravity.found() && antigravity.opaque());
        assert_eq!(antigravity.archive().len(), 2);

        let planned = item(&antigravity, PLANNED);
        assert_eq!(
            planned.modified, LATER,
            "a document written after the conversation counts as a change"
        );
        assert_eq!(planned.source, Source::None, "the encrypted file is not offered for reading");
        let stats = read(antigravity.open_archived(&planned).unwrap().as_mut());
        assert_eq!(
            stats.title.as_deref(),
            Some("Fix the parser"),
            "task.md goes before the other documents"
        );
        assert_eq!(stats.last_activity, Some(LATER));
        let events: Vec<_> = stats.events.iter().map(|event| (event.at, event.text.as_str())).collect();
        assert_eq!(events, [(Some(FIRST + 123), "Plan the parser"), (Some(LATER), "Parser fixed")]);
        assert_eq!(
            (stats.prompts, stats.tools, stats.usage().is_empty(), stats.cost()),
            (0, 0, true, (None, false))
        );

        let bare = item(&antigravity, BARE);
        assert_eq!(bare.size, 0, "nothing of it is read");
        let stats = read(antigravity.open_archived(&bare).unwrap().as_mut());
        assert_eq!((stats.title, stats.last_activity), (None, Some(FIRST)), "its time is the file's");
        assert!(antigravity.resume_command(BARE).is_none());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn takes_the_title_of_another_document_without_a_task_list() {
        let dir = home("antigravity-title");
        fs::remove_file(dir.join("brain").join(PLANNED).join("task.md")).unwrap();
        let antigravity = Antigravity::at(Some(dir.clone()));
        let stats = read(antigravity.open_archived(&item(&antigravity, PLANNED)).unwrap().as_mut());
        assert_eq!(stats.title.as_deref(), Some("The plan"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn runs_what_was_written_since_the_editor_started() {
        let dir = home("antigravity-running");
        write_at(
            &dir.join("conversations").join(format!("{BARE}.pb")),
            "encrypted",
            FIRST - 3_600_000,
        );
        let antigravity = Antigravity::at(Some(dir.clone()));
        let editor = |started| Proc {
            pid: 7,
            started,
            cwd: None,
        };
        let first = FIRST / 1000;
        let lives = antigravity.running(&[editor(first + 500), editor(first - 60)]);
        assert_eq!(lives.len(), 1, "the other conversation is older than the first process");
        assert_eq!(
            (
                lives[0].session_id.as_str(),
                lives[0].pid,
                lives[0].status.as_deref(),
                lives[0].cwd.as_str()
            ),
            (PLANNED, None, None, "")
        );
        assert!(antigravity.running(&[]).is_empty());
        assert!(antigravity.running(&[editor(first + 500)]).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn estimates_the_status_from_the_last_write_and_follows_changes() {
        let dir = home("antigravity-status");
        let mut reader = BrainReader::new(&dir, PLANNED);
        let mut stats = Stats::default();
        reader.refresh_at(FIRST + BUSY_MS, &mut stats).unwrap();
        assert_eq!((stats.status_hint, stats.status_since), (Some("busy"), Some(FIRST)));
        let conversation = dir.join("conversations").join(format!("{PLANNED}.pb"));
        write_at(&conversation, "encrypted", FIRST + 30_000);
        reader.refresh_at(FIRST + 31_000, &mut stats).unwrap();
        assert_eq!(stats.status_since, Some(FIRST), "still the same stretch of work");
        reader.refresh_at(FIRST + 30_001 + BUSY_MS, &mut stats).unwrap();
        assert_eq!((stats.status_hint, stats.status_since), (Some("idle"), Some(FIRST + 30_000)));
        assert_eq!(stats.events.len(), 2, "documents are not added twice");
        fs::remove_file(&conversation).unwrap();
        assert!(reader.refresh_at(LATER, &mut stats).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn is_not_found_in_a_gemini_folder_without_conversations() {
        let dir = temp("antigravity-none");
        assert!(!Antigravity::at(Some(dir.clone())).found());
        assert!(!Antigravity::at(None).found());
        fs::remove_dir_all(&dir).unwrap();
    }
}
