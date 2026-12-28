//! Recently ended sessions: Claude Code's from `history.jsonl`, the other tools' from their session files.
//!
//! `history.jsonl` holds one line per prompt: `{"display", "timestamp" (ms), "project" (cwd), "sessionId"}`.
//! Lines without a session id (older Claude Code versions) or with broken JSON are skipped.
//! The title is the last `{"type":"ai-title","aiTitle":…}` record of the transcript, read from its tail only.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use crate::monitor::{EndedDetail, read_ended};
use crate::providers::{self, Live, Provider, Source, session_key};
use crate::transcript::Stats;

/// Longest prompt text returned per row, in chars.
const PROMPT_CHARS: usize = 200;
/// Bytes read from the end of a transcript to find its title; transcripts reach hundreds of MB.
const TITLE_TAIL: u64 = 256 * 1024;
/// A transcript that was not found is looked for again after this long (each lookup stats every project folder).
const MISSING_RECHECK: Duration = Duration::from_secs(60);
/// Session files looked at per tool other than Claude Code, newest first. Each is read as a whole, once.
const FILES_PER_TOOL: usize = 40;
/// An ended session's detail is kept this long, so going back and forth between sessions reads each file once.
const DETAIL_KEEP: Duration = Duration::from_secs(300);
/// Details kept at once; each holds at most a few hundred timeline events.
const DETAILS_KEPT: usize = 4;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentSession {
    /// The agent CLI the session belongs to (`claude`, `codex`, …).
    pub agent: String,
    /// `<agent>:<session id>`.
    pub key: String,
    pub session_id: String,
    /// The session's cwd as written in the history.
    pub project: String,
    /// Last path segment of `project`, or the tool's name when no folder is known.
    pub name: String,
    /// The latest prompt, or the latest one matching the query; clipped.
    pub prompt: String,
    /// Unix ms of the latest prompt.
    pub at: u64,
    pub prompts: u32,
    pub title: Option<String>,
    /// `false` when the transcript file is gone, so the session cannot be resumed.
    pub transcript: bool,
    /// The command that continues the session, for tools that have one.
    pub resume_command: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(default)]
    display: Option<String>,
    #[serde(default)]
    timestamp: Option<u64>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    session_id: Option<String>,
}

#[derive(Debug, Clone)]
struct Prompt {
    at: u64,
    text: String,
    lower: String,
}

#[derive(Debug, Clone)]
struct Group {
    session_id: String,
    project: String,
    project_lower: String,
    /// Latest prompt time.
    at: u64,
    /// In file order.
    prompts: Vec<Prompt>,
}

/// Groups history lines by session, newest session first (by its latest prompt).
fn group(bytes: &[u8]) -> Vec<Group> {
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<Group> = Vec::new();
    for raw in bytes.split(|&b| b == b'\n') {
        let raw = raw.trim_ascii();
        if raw.is_empty() {
            continue;
        }
        let Ok(line) = serde_json::from_slice::<Line>(raw) else { continue };
        let Some(session_id) = line.session_id.filter(|id| !id.is_empty()) else {
            continue;
        };
        let at = line.timestamp.unwrap_or(0);
        let text = line.display.unwrap_or_default();
        let prompt = Prompt {
            at,
            lower: text.to_lowercase(),
            text,
        };
        let slot = *index.entry(session_id.clone()).or_insert_with(|| {
            groups.push(Group {
                session_id,
                project: String::new(),
                project_lower: String::new(),
                at: 0,
                prompts: Vec::new(),
            });
            groups.len() - 1
        });
        let group = &mut groups[slot];
        if at >= group.at || group.prompts.is_empty() {
            group.at = group.at.max(at);
            if let Some(project) = line.project.filter(|p| !p.is_empty()) {
                group.project_lower = project.to_lowercase();
                group.project = project;
            }
        }
        group.prompts.push(prompt);
    }
    groups.sort_by_key(|group| Reverse(group.at));
    groups
}

/// The latest prompt (ties: later in the file) among those accepted by `keep`.
fn latest(prompts: &[Prompt], keep: impl Fn(&Prompt) -> bool) -> Option<&Prompt> {
    prompts
        .iter()
        .filter(|p| keep(p))
        .fold(None, |best: Option<&Prompt>, p| match best {
            Some(b) if b.at > p.at => Some(b),
            _ => Some(p),
        })
}

/// Clips to at most `max` chars, always on a char boundary.
fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => text[..end].to_string(),
        None => text.to_string(),
    }
}

fn last_segment(project: &str) -> String {
    project
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(project)
        .to_string()
}

/// Rows without title/transcript, newest first; `running` excluded; `query` matches project or any prompt.
fn select(groups: &[Group], running: &HashSet<String>, query: &str, limit: usize) -> Vec<RecentSession> {
    let query = query.trim().to_lowercase();
    groups
        .iter()
        .filter(|g| !running.contains(&g.session_id))
        .filter_map(|g| {
            let prompt = if query.is_empty() {
                latest(&g.prompts, |_| true)
            } else {
                let matching = latest(&g.prompts, |p| p.lower.contains(&query));
                if matching.is_none() && !g.project_lower.contains(&query) {
                    return None;
                }
                matching.or_else(|| latest(&g.prompts, |_| true))
            };
            Some(RecentSession {
                agent: providers::claude::ID.to_string(),
                key: session_key(providers::claude::ID, &g.session_id),
                resume_command: Some(format!("claude --resume {}", g.session_id)),
                session_id: g.session_id.clone(),
                project: g.project.clone(),
                name: last_segment(&g.project),
                prompt: prompt.map(|p| clip(&p.text, PROMPT_CHARS)).unwrap_or_default(),
                at: g.at,
                prompts: g.prompts.len().min(u32::MAX as usize) as u32,
                title: None,
                transcript: false,
            })
        })
        .take(limit)
        .collect()
}

/// Title from the tail of a transcript. `partial` = the tail starts mid-file, so its first line is dropped.
fn title_from_tail(tail: &[u8], partial: bool) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Record {
        #[serde(rename = "type")]
        kind: Option<String>,
        ai_title: Option<String>,
    }
    let mut lines: Vec<&[u8]> = tail.split(|&b| b == b'\n').collect();
    if partial && !lines.is_empty() {
        lines.remove(0);
    }
    lines
        .into_iter()
        .rev()
        .filter(|l| memchr::memmem::find(l, b"ai-title").is_some())
        .find_map(|l| {
            let record: Record = serde_json::from_slice(l.trim_ascii()).ok()?;
            (record.kind.as_deref() == Some("ai-title"))
                .then_some(record.ai_title)
                .flatten()
                .filter(|t| !t.trim().is_empty())
        })
}

fn read_title(path: &Path, len: u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let start = len.saturating_sub(TITLE_TAIL);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::with_capacity((len - start) as usize);
    file.take(TITLE_TAIL).read_to_end(&mut tail).ok()?;
    title_from_tail(&tail, start > 0)
}

type Stamp = (u64, Option<SystemTime>);

fn stamp(meta: &fs::Metadata) -> Stamp {
    (meta.len(), meta.modified().ok())
}

#[derive(Default)]
pub struct Recent {
    history: Option<(PathBuf, Stamp, Vec<Group>)>,
    /// session id → (transcript path, stamp, title)
    titles: HashMap<String, (PathBuf, Stamp, Option<String>)>,
    /// session id → when its transcript was last looked for and not found.
    missing: HashMap<String, Instant>,
    /// The other tools, besides Claude Code.
    providers: Vec<Box<dyn Provider>>,
    /// Session key → size and time of the file a row was made from, and the row (`None`: nothing worth listing).
    foreign: HashMap<String, (u64, u64, Option<RecentSession>)>,
    /// Details read lately, newest last.
    details: Vec<(String, Instant, EndedDetail)>,
}

impl Recent {
    /// Claude Code's sessions only.
    pub fn new() -> Self {
        Recent::default()
    }

    /// Claude Code's sessions and those of `providers`.
    pub fn with_providers(providers: Vec<Box<dyn Provider>>) -> Self {
        Recent {
            providers,
            ..Recent::default()
        }
    }

    /// Ended sessions of every tool that is on, newest first. `running` holds session keys, `hidden` the ids of the
    /// tools that are switched off.
    pub fn list_all(
        &mut self,
        config_dir: Option<&Path>,
        running: &HashSet<String>,
        hidden: &HashSet<String>,
        query: &str,
        limit: usize,
    ) -> Vec<RecentSession> {
        let claude = providers::claude::ID;
        let mut rows = match config_dir.filter(|_| !hidden.contains(claude)) {
            Some(dir) => {
                let prefix = format!("{claude}:");
                let ids: HashSet<String> = running
                    .iter()
                    .filter_map(|key| key.strip_prefix(&prefix))
                    .map(str::to_string)
                    .collect();
                self.list(dir, &ids, query, limit)
            }
            None => Vec::new(),
        };
        rows.extend(self.others(running, hidden, query));
        rows.sort_by_key(|row| Reverse(row.at));
        rows.truncate(limit);
        rows
    }

    /// Rows for the newest session files of the other tools. A file is read once and again only when it changed.
    fn others(&mut self, running: &HashSet<String>, hidden: &HashSet<String>, query: &str) -> Vec<RecentSession> {
        let query = query.trim().to_lowercase();
        let mut rows = Vec::new();
        let mut listed = HashSet::new();
        for provider in &self.providers {
            let agent = provider.id();
            if hidden.contains(agent) || !provider.found() {
                continue;
            }
            let mut archive = provider.archive();
            archive.sort_by_key(|item| Reverse(item.modified));
            let mut seen = HashSet::new();
            archive.retain(|item| seen.insert(item.session_id.clone()));
            for item in archive.into_iter().take(FILES_PER_TOOL) {
                let key = session_key(agent, &item.session_id);
                listed.insert(key.clone());
                // A running session is not listed here, and its file changes all the time: do not read it again and again.
                if running.contains(&key) {
                    continue;
                }
                let fresh = matches!(self.foreign.get(&key), Some((size, modified, _)) if (*size, *modified) == (item.size, item.modified));
                if !fresh {
                    let mut stats = Stats::default();
                    let read = provider
                        .open_archived(&item)
                        .is_some_and(|mut reader| reader.refresh(u64::MAX, &mut stats).is_ok());
                    let row = (read && (provider.opaque() || stats.prompts > 0 || !stats.usage().is_empty())).then(|| {
                        let project = stats.cwd.clone().unwrap_or_default();
                        RecentSession {
                            agent: agent.to_string(),
                            key: key.clone(),
                            resume_command: provider.resume_command(&item.session_id),
                            session_id: item.session_id.clone(),
                            name: providers::session_name(agent, &project),
                            project,
                            prompt: clip(stats.last_prompt.as_deref().unwrap_or_default(), PROMPT_CHARS),
                            at: stats.last_activity.unwrap_or(item.modified),
                            prompts: stats.prompts,
                            title: stats.title.clone(),
                            transcript: true,
                        }
                    });
                    self.foreign.insert(key.clone(), (item.size, item.modified, row));
                }
                let Some((_, _, Some(row))) = self.foreign.get(&key) else {
                    continue;
                };
                let matches = query.is_empty()
                    || [Some(&row.project), Some(&row.prompt), row.title.as_ref()]
                        .into_iter()
                        .flatten()
                        .any(|text| text.to_lowercase().contains(&query));
                if matches {
                    rows.push(row.clone());
                }
            }
        }
        self.foreign.retain(|key, _| listed.contains(key));
        rows
    }

    /// The folder of an ended session of any tool, by session key, if it is an absolute path.
    pub fn project_of(&mut self, config_dir: Option<&Path>, key: &str) -> Option<PathBuf> {
        let (agent, session_id) = key.split_once(':')?;
        if agent == providers::claude::ID {
            return self.project(config_dir?, session_id);
        }
        let (_, _, row) = self.foreign.get(key)?;
        let path = PathBuf::from(&row.as_ref()?.project);
        path.is_absolute().then_some(path)
    }

    fn groups(&mut self, config_dir: &Path) -> &[Group] {
        let path = config_dir.join("history.jsonl");
        let Ok(meta) = fs::metadata(&path) else {
            self.history = None;
            return &[];
        };
        let current = stamp(&meta);
        let fresh = matches!(&self.history, Some((p, s, _)) if *p == path && *s == current);
        if !fresh {
            let groups = fs::read(&path).map(|bytes| group(&bytes)).unwrap_or_default();
            self.history = Some((path, current, groups));
        }
        self.history.as_ref().map(|(_, _, g)| g.as_slice()).unwrap_or(&[])
    }

    /// Recently active sessions, newest first, excluding `running`. Titles are read only for the returned rows.
    pub fn list(&mut self, config_dir: &Path, running: &HashSet<String>, query: &str, limit: usize) -> Vec<RecentSession> {
        let mut rows = select(self.groups(config_dir), running, query, limit);
        let projects = config_dir.join("projects");
        let mut dirs: Option<Vec<PathBuf>> = None;
        for row in &mut rows {
            let file = format!("{}.jsonl", row.session_id);
            let cached = self.titles.get(&row.session_id).and_then(|(path, s, title)| {
                let meta = fs::metadata(path).ok()?;
                Some((path.clone(), *s == stamp(&meta), stamp(&meta), title.clone()))
            });
            let (path, meta_stamp) = match cached {
                Some((_, true, _, title)) => {
                    row.transcript = true;
                    row.title = title;
                    continue;
                }
                Some((path, false, s, _)) => (path, s),
                None => {
                    if self.missing.get(&row.session_id).is_some_and(|at| at.elapsed() < MISSING_RECHECK) {
                        continue;
                    }
                    let dirs = dirs.get_or_insert_with(|| {
                        fs::read_dir(&projects)
                            .map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
                            .unwrap_or_default()
                    });
                    let Some((path, meta)) = dirs.iter().find_map(|d| {
                        let path = d.join(&file);
                        let meta = fs::metadata(&path).ok().filter(|m| m.is_file())?;
                        Some((path, meta))
                    }) else {
                        self.titles.remove(&row.session_id);
                        self.missing.insert(row.session_id.clone(), Instant::now());
                        continue;
                    };
                    (path, stamp(&meta))
                }
            };
            self.missing.remove(&row.session_id);
            let title = read_title(&path, meta_stamp.0);
            row.transcript = true;
            row.title = title.clone();
            self.titles.insert(row.session_id.clone(), (path, meta_stamp, title));
        }
        rows
    }

    /// Everything the detail page shows about an ended session, read from its file to the end. The key must be one the
    /// list of ended sessions holds, so only sessions the app listed are read; agents in `hidden` are not read.
    pub fn detail(&mut self, config_dir: Option<&Path>, key: &str, hidden: &HashSet<String>) -> Result<EndedDetail, String> {
        match self.lookup(config_dir, key, hidden)? {
            Lookup::Kept(detail) => Ok(detail),
            Lookup::Read(pending) => {
                let detail = pending.read()?;
                self.keep(key, &detail);
                Ok(detail)
            }
        }
    }

    /// The first half of [`Recent::detail`]: a detail read lately, or the session's reader, still unread. Reading a
    /// whole transcript takes a while, so a caller that shares this `Recent` reads the [`Pending`] without holding it,
    /// then hands the result to [`Recent::keep`].
    pub fn lookup(&mut self, config_dir: Option<&Path>, key: &str, hidden: &HashSet<String>) -> Result<Lookup, String> {
        self.details.retain(|(_, at, _)| at.elapsed() < DETAIL_KEEP);
        if let Some((_, _, detail)) = self.details.iter().find(|(kept, _, _)| kept == key) {
            return Ok(Lookup::Kept(detail.clone()));
        }
        let gone = || "That session is not in the list of ended sessions any more.".to_string();
        let (agent, session_id) = key.split_once(':').ok_or_else(gone)?;
        if hidden.contains(agent) {
            return Err(gone());
        }
        let live = |cwd: String| Live {
            session_id: session_id.to_string(),
            pid: None,
            cwd,
            name: None,
            started_at: None,
            status: None,
            status_since: None,
            version: None,
            kind: None,
            entrypoint: None,
            source: Source::None,
        };
        let pending = if agent == providers::claude::ID {
            let dir = config_dir.ok_or_else(gone)?;
            let project = self
                .groups(dir)
                .iter()
                .find(|g| g.session_id == session_id)
                .ok_or_else(gone)?
                .project
                .clone();
            let claude = providers::claude::Claude::new(Some(dir.to_path_buf()));
            let reader = claude.open(&live(project.clone())).ok_or_else(gone)?;
            Pending {
                agent: claude.id(),
                live: live(project),
                reader,
                resume: claude.resume_command(session_id),
            }
        } else {
            if !matches!(self.foreign.get(key), Some((_, _, Some(_)))) {
                return Err(gone());
            }
            let provider = self.providers.iter().find(|p| p.id() == agent).ok_or_else(gone)?;
            let item = provider
                .archive()
                .into_iter()
                .filter(|item| item.session_id == session_id)
                .max_by_key(|item| item.modified)
                .ok_or_else(gone)?;
            let reader = provider.open_archived(&item).ok_or_else(gone)?;
            Pending {
                agent: provider.id(),
                live: live(String::new()),
                reader,
                resume: provider.resume_command(session_id),
            }
        };
        Ok(Lookup::Read(pending))
    }

    /// Keeps a detail read from a [`Pending`] for a few minutes.
    pub fn keep(&mut self, key: &str, detail: &EndedDetail) {
        self.details.retain(|(kept, _, _)| kept != key);
        if self.details.len() >= DETAILS_KEPT {
            self.details.remove(0);
        }
        self.details.push((key.to_string(), Instant::now(), detail.clone()));
    }

    /// The session's cwd, if it is an absolute path.
    pub fn project(&mut self, config_dir: &Path, session_id: &str) -> Option<PathBuf> {
        let group = self.groups(config_dir).iter().find(|g| g.session_id == session_id)?;
        let path = PathBuf::from(&group.project);
        path.is_absolute().then_some(path)
    }
}

/// What [`Recent::lookup`] found. Returned once per request and taken apart at once, so its size does not matter.
#[allow(clippy::large_enum_variant)]
pub enum Lookup {
    Kept(EndedDetail),
    Read(Pending),
}

/// An ended session's reader, opened and not read yet.
pub struct Pending {
    agent: &'static str,
    live: Live,
    reader: Box<dyn crate::providers::Reader>,
    resume: Option<String>,
}

impl Pending {
    /// Reads the whole session. A session whose records are gone is an error, not an empty session.
    pub fn read(self) -> Result<EndedDetail, String> {
        let failed = |error: String| format!("The session could not be read: {error}");
        let (detail, found) = read_ended(self.agent, self.live, self.reader, self.resume).map_err(|error| failed(error.to_string()))?;
        if !found {
            return Err(failed("its file is gone".to_string()));
        }
        Ok(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HISTORY: &str = concat!(
        r#"{"display":"old line without id","timestamp":1,"project":"D:\\x"}"#,
        "\n",
        r#"{"display":"first A","pastedContents":{},"timestamp":10,"project":"D:\\work\\alpha","sessionId":"a"}"#,
        "\n",
        "{broken json\n",
        r#"{"display":"first B","timestamp":20,"project":"/home/me/beta/","sessionId":"b"}"#,
        "\n",
        r#"{"display":"Second A needle","timestamp":30,"project":"D:\\work\\alpha","sessionId":"a","extra":true}"#,
        "\n",
        r#"{"display":"third A","timestamp":40,"project":"D:\\work\\alpha","sessionId":"a"}"#,
        "\n",
        r#"{"display":"","timestamp":50,"project":"/tmp/gamma","sessionId":""}"#,
        "\n",
    );

    #[test]
    fn groups_by_session_newest_first() {
        let groups = group(HISTORY.as_bytes());
        assert_eq!(groups.iter().map(|g| g.session_id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(groups[0].prompts.len(), 3);
        assert_eq!(groups[0].at, 40);
        assert_eq!(groups[1].prompts.len(), 1);
        assert_eq!(groups[1].project, "/home/me/beta/");
    }

    #[test]
    fn select_all_gives_latest_prompt_and_name() {
        let rows = select(&group(HISTORY.as_bytes()), &HashSet::new(), "  ", 10);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].prompt.as_str(), rows[0].name.as_str(), rows[0].prompts, rows[0].at),
            ("third A", "alpha", 3, 40)
        );
        assert_eq!(rows[1].name, "beta");
    }

    #[test]
    fn query_matches_older_prompts_and_project() {
        let groups = group(HISTORY.as_bytes());
        let rows = select(&groups, &HashSet::new(), " NEEDLE ", 10);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].prompt.as_str(), rows[0].at), ("Second A needle", 40));

        let rows = select(&groups, &HashSet::new(), "first", 10);
        assert_eq!(rows.iter().map(|r| r.prompt.as_str()).collect::<Vec<_>>(), ["first A", "first B"]);

        let rows = select(&groups, &HashSet::new(), "Beta", 10);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].prompt, "first B");

        assert!(select(&groups, &HashSet::new(), "nothing here", 10).is_empty());
    }

    #[test]
    fn running_excluded_and_limit() {
        let groups = group(HISTORY.as_bytes());
        let running = HashSet::from(["a".to_string()]);
        let rows = select(&groups, &running, "", 10);
        assert_eq!(rows.iter().map(|r| r.session_id.as_str()).collect::<Vec<_>>(), ["b"]);
        assert_eq!(select(&groups, &HashSet::new(), "", 1).len(), 1);
    }

    #[test]
    fn clip_on_char_boundary() {
        assert_eq!(clip("한글테스트", 3), "한글테");
        assert_eq!(clip("abc", 3), "abc");
        assert_eq!(clip("ab", 5), "ab");
        assert_eq!(clip("", 5), "");
    }

    #[test]
    fn title_from_tail_cases() {
        let tail = concat!(
            r#"title","aiTitle":"cut off"}"#,
            "\n",
            r#"{"type":"ai-title","aiTitle":"First"}"#,
            "\n",
            r#"{"type":"user","message":"mentions ai-title"}"#,
            "\n",
            r#"{"type":"ai-title","aiTitle":"Last"}"#,
            "\n",
            r#"{"type":"assistant"}"#,
            "\n"
        );
        assert_eq!(title_from_tail(tail.as_bytes(), true).as_deref(), Some("Last"));
        let only_partial = concat!(r#"{"type":"ai-title","aiTitle":"Partial"}"#, "\n", r#"{"type":"user"}"#);
        assert_eq!(title_from_tail(only_partial.as_bytes(), true), None);
        assert_eq!(title_from_tail(only_partial.as_bytes(), false).as_deref(), Some("Partial"));
        assert_eq!(title_from_tail(b"{\"type\":\"user\"}\n", false), None);
    }

    #[test]
    fn last_segment_of_paths() {
        assert_eq!(last_segment("D:\\work\\alpha"), "alpha");
        assert_eq!(last_segment("/home/me/beta/"), "beta");
        assert_eq!(last_segment("plain"), "plain");
    }

    #[test]
    fn end_to_end_with_temp_dir() {
        let dir = std::env::temp_dir().join(format!("agent-dash-recent-{}-end_to_end_with_temp_dir", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let project_dir = dir.join("projects").join("D--work-alpha");
        fs::create_dir_all(&project_dir).unwrap();
        fs::create_dir_all(dir.join("projects").join("not-a-match")).unwrap();
        fs::write(dir.join("history.jsonl"), HISTORY).unwrap();
        let transcript = format!("{}\n{}\n", r#"{"type":"ai-title","aiTitle":"Alpha work"}"#, r#"{"type":"user"}"#);
        fs::write(project_dir.join("a.jsonl"), transcript).unwrap();

        let mut recent = Recent::new();
        let rows = recent.list(&dir, &HashSet::new(), "", 10);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].session_id.as_str(), rows[0].transcript, rows[0].title.as_deref()),
            ("a", true, Some("Alpha work"))
        );
        assert_eq!(
            (rows[1].session_id.as_str(), rows[1].transcript, rows[1].title.as_deref()),
            ("b", false, None)
        );

        // cached path is reused and re-read when the file changes
        fs::write(project_dir.join("a.jsonl"), r#"{"type":"ai-title","aiTitle":"Renamed title"}"#).unwrap();
        let rows = recent.list(&dir, &HashSet::new(), "alpha", 10);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title.as_deref(), Some("Renamed title"));

        assert_eq!(
            recent.project(&dir, "a"),
            Some(PathBuf::from("D:\\work\\alpha")).filter(|p| p.is_absolute())
        );
        assert_eq!(recent.project(&dir, "missing"), None);

        let usage = r#""usage":{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}"#;
        let reply = format!(
            r#"{{"type":"assistant","timestamp":"2026-12-05T09:00:05Z","cwd":"D:\\work\\alpha","message":{{"id":"m1","model":"claude-opus-5-5",{usage},"content":[{{"type":"text","text":"done"}}]}}}}"#
        );
        fs::write(
            project_dir.join("a.jsonl"),
            format!(
                "{reply}
"
            ),
        )
        .unwrap();
        let detail = recent.detail(Some(&dir), "claude:a", &HashSet::new()).unwrap();
        assert_eq!(
            (detail.session.status.as_str(), detail.session.cwd.as_str()),
            (crate::ENDED, "D:\\work\\alpha")
        );
        assert_eq!((detail.stats.usage.input, detail.stats.usage.output), (10, 5));
        assert_eq!(detail.session.resume_command.as_deref(), Some("claude --resume a"));
        assert!(
            recent.detail(Some(&dir), "claude:missing", &HashSet::new()).is_err(),
            "not in the history"
        );
        assert!(recent.detail(None, "claude:b", &HashSet::new()).is_err(), "no Claude Code folder");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lists_the_ended_sessions_of_other_tools_next_to_claude_codes() {
        let dir = std::env::temp_dir().join(format!("agent-dash-recent-{}-other-tools", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let claude = dir.join("claude");
        fs::create_dir_all(claude.join("projects")).unwrap();
        fs::write(claude.join("history.jsonl"), HISTORY).unwrap();
        let id = "01a00000-0000-7000-8000-000000000001";
        let home = dir.join("codex");
        let day = home.join("sessions").join("2026").join("12").join("05");
        fs::create_dir_all(&day).unwrap();
        let folder = std::env::temp_dir().to_string_lossy().replace('\\', "/");
        let lines = [
            format!(r#"{{"timestamp":"2026-12-05T09:00:00.000Z","type":"session_meta","payload":{{"id":"{id}","cwd":"{folder}"}}}}"#),
            r#"{"timestamp":"2026-12-05T09:00:01.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"find the needle"}]}}"#.to_string(),
        ];
        fs::write(day.join(format!("rollout-2026-12-05T09-00-00-{id}.jsonl")), lines.join("\n") + "\n").unwrap();
        // A file nothing was asked in is not a session worth listing.
        let empty = "01a00000-0000-7000-8000-000000000002";
        fs::write(day.join(format!("rollout-2026-12-05T10-00-00-{empty}.jsonl")), "{}\n").unwrap();
        fs::write(
            home.join("session_index.jsonl"),
            format!("{{\"id\":\"{id}\",\"thread_name\":\"Needle hunt\"}}\n"),
        )
        .unwrap();

        let codex = providers::codex::Codex::at(Some(home));
        let mut recent = Recent::with_providers(vec![Box::new(codex)]);
        let none = HashSet::new();
        let rows = recent.list_all(Some(&claude), &none, &none, "", 10);
        let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(
            keys,
            [format!("codex:{id}").as_str(), "claude:a", "claude:b"],
            "newest first, across tools"
        );
        let row = &rows[0];
        assert_eq!(
            (row.agent.as_str(), row.prompt.as_str(), row.prompts, row.title.as_deref()),
            ("codex", "find the needle", 1, Some("Needle hunt"))
        );
        assert_eq!(row.resume_command.as_deref(), Some(format!("codex resume {id}").as_str()));
        assert_eq!(rows[1].resume_command.as_deref(), Some("claude --resume a"));
        assert_eq!(
            recent.project_of(Some(&claude), &row.key),
            Some(std::env::temp_dir()).filter(|path| path.is_absolute())
        );
        assert_eq!(recent.project_of(Some(&claude), "codex:unknown"), None);

        let detail = recent.detail(Some(&claude), &row.key, &HashSet::new()).unwrap();
        assert_eq!(
            (detail.session.status.as_str(), detail.session.pid, detail.session.prompts),
            (crate::ENDED, None, 1)
        );
        assert_eq!(detail.session.key, row.key);
        assert_eq!(detail.session.cwd, folder, "the cwd comes from the session file");
        assert_eq!(
            detail.session.resume_command.as_deref(),
            Some(format!("codex resume {id}").as_str())
        );
        assert!(
            recent.detail(Some(&claude), "codex:unknown", &HashSet::new()).is_err(),
            "only listed sessions are read"
        );
        assert!(
            recent.detail(Some(&claude), &format!("codex:{empty}"), &HashSet::new()).is_err(),
            "a file that was not listed"
        );
        assert!(recent.detail(Some(&claude), "no-colon", &HashSet::new()).is_err());

        assert_eq!(
            recent.list_all(Some(&claude), &none, &none, "NEEDLE", 10).len(),
            2,
            "the Codex prompt and Claude's"
        );
        let running: HashSet<String> = [format!("codex:{id}"), "claude:a".to_string()].into();
        let rows = recent.list_all(Some(&claude), &running, &none, "", 10);
        assert_eq!(rows.iter().map(|row| row.key.as_str()).collect::<Vec<_>>(), ["claude:b"]);
        let hidden: HashSet<String> = ["codex".to_string()].into();
        assert_eq!(recent.list_all(Some(&claude), &none, &hidden, "", 10).len(), 2);
        let hidden: HashSet<String> = ["claude".to_string()].into();
        assert_eq!(recent.list_all(Some(&claude), &none, &hidden, "", 10).len(), 1);
        assert_eq!(recent.list_all(None, &none, &none, "", 10).len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lists_sessions_whose_conversation_cannot_be_read() {
        let dir = std::env::temp_dir().join(format!("agent-dash-recent-{}-opaque", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("conversations")).unwrap();
        fs::write(dir.join("conversations").join("c-1.pb"), "encrypted").unwrap();
        let antigravity = providers::antigravity::Antigravity::at(Some(dir.clone()));
        let mut recent = Recent::with_providers(vec![Box::new(antigravity)]);
        let none = HashSet::new();
        let rows = recent.list_all(None, &none, &none, "", 10);
        assert_eq!(
            rows.len(),
            1,
            "nothing was asked as far as its files say, and it is a session all the same"
        );
        assert_eq!(
            (rows[0].key.as_str(), rows[0].name.as_str(), rows[0].project.as_str()),
            ("antigravity:c-1", "Antigravity", ""),
            "named after its tool: no folder is known"
        );
        assert!(rows[0].resume_command.is_none());
        let detail = recent.detail(None, "antigravity:c-1", &none).unwrap();
        assert_eq!((detail.session.name.as_str(), detail.session.cost), ("Antigravity", None));
        fs::remove_dir_all(&dir).unwrap();
    }
}
