//! Cursor CLI (`cursor-agent`), list only: `projects/<project>/agent-transcripts/<uuid>/<uuid>.jsonl` under
//! `~/.cursor` (every OS; Cursor documents no variable that moves it). One `{role, message: {content[]}}` record per
//! line, `content` being `{type: "text", text}` and `{type: "tool_use", name, input}` blocks, plus `{type:
//! "turn_ended"}` lines.
//!
//! Cursor is closed source. The format rests on a third-party parser only: CodeBurn
//! (`src/providers/cursor-agent.ts`, its tests and `docs/providers/cursor-agent.md`), and the layout on a Cursor forum
//! post. Nothing was checked on a machine with `cursor-agent`.
//! - No tokens are recorded anywhere, so no usage is reported and the cost shows "—".
//! - Records carry no time. A prompt starts with `<timestamp>Thursday, Sep 3, 2026, 6:52 AM (UTC-7)</timestamp>`
//!   (minute precision); everything up to the next prompt is placed at that time. The question itself is inside
//!   `<user_query>…</user_query>`; user records without one (context Cursor adds) are not prompts.
//! - Records name no working folder (`<project>` is a lossy slug of it), so no session is ever reported as running.
//! - Tool calls carry no id and their results are not recorded: no call is ever marked as failed.
//! - The Cursor IDE's agent writes transcripts into the same folder, and telling them apart needs the IDE's own
//!   database: they are listed here as well. `chats/**/store.db` (it holds a `blobEncryptionKey`) and the legacy
//!   `.txt` transcripts are never read.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::common::{JsonlReader, LineParser, dirs_in, file_stamp, files_in, text_at};
use super::{Archived, Live, ProcessTable, Provider, Reader, Source};
use crate::transcript::{Stats, summarize_input};

pub const ID: &str = "cursor";
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The text between the first `open` and the `close` after it.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)?;
    Some(&text[start..start + end])
}

/// The time of a prompt's `<timestamp>` tag: a local minute and its offset, `Thursday, Sep 3, 2026, 6:52 AM (UTC-7)`.
fn prompt_time(text: &str) -> Option<u64> {
    let tag = between(text, "<timestamp>", "</timestamp>")?;
    let (stamp, zone) = tag.trim().rsplit_once(" (UTC")?;
    let zone = zone.strip_suffix(')')?;
    let offset_minutes: i64 = match zone.chars().next() {
        None => 0,
        Some(sign @ ('+' | '-')) => {
            let (hours, minutes) = zone[1..].split_once(':').unwrap_or((&zone[1..], "0"));
            let minutes = hours.parse::<i64>().ok()? * 60 + minutes.parse::<i64>().ok()?;
            if sign == '-' { -minutes } else { minutes }
        }
        Some(_) => return None,
    };
    let mut parts = stamp.rsplit(", ");
    let (clock, year, month_day) = (parts.next()?, parts.next()?, parts.next()?);
    let (month, day) = month_day.split_once(' ')?;
    let month = MONTHS.iter().position(|name| *name == month)? as u32 + 1;
    let (time, half) = clock.split_once(' ')?;
    let (hour, minute) = time.split_once(':')?;
    let hour: u32 = hour.parse().ok().filter(|hour| (1..=12).contains(hour))?;
    let hour = match half {
        "AM" => hour % 12,
        "PM" => hour % 12 + 12,
        _ => return None,
    };
    let local = chrono::NaiveDate::from_ymd_opt(year.parse().ok()?, month, day.parse().ok()?)?
        .and_hms_opt(hour, minute.parse().ok()?, 0)?
        .and_utc()
        .timestamp_millis();
    u64::try_from(local - offset_minutes * 60_000).ok()
}

/// The texts of the `text` blocks of a record, joined by a space.
fn texts(record: &Value) -> String {
    let texts: Vec<&str> = blocks(record)
        .filter(|block| text_at(block, &["type"]) == Some("text"))
        .filter_map(|block| block.get("text")?.as_str())
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .collect();
    texts.join(" ")
}

fn blocks(record: &Value) -> impl Iterator<Item = &Value> {
    record
        .get("message")
        .and_then(|message| message.get("content"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

#[derive(Default)]
pub(crate) struct CursorParser {
    /// Time of the latest prompt that had one.
    at: Option<u64>,
}

impl LineParser for CursorParser {
    fn line(&mut self, raw: &[u8], sink: &mut Stats) {
        let Ok(record) = serde_json::from_slice::<Value>(raw) else { return };
        if text_at(&record, &["type"]) == Some("turn_ended") {
            sink.turn_done(self.at, None);
            return;
        }
        match text_at(&record, &["role"]).unwrap_or_default() {
            "user" => {
                let text = texts(&record);
                self.at = prompt_time(&text).or(self.at);
                sink.touch(self.at);
                if let Some(query) = between(&text, "<user_query>", "</user_query>").map(str::trim) {
                    sink.prompt(self.at, query);
                }
            }
            "assistant" => {
                sink.reply(self.at, &texts(&record));
                for block in blocks(&record).filter(|block| text_at(block, &["type"]) == Some("tool_use")) {
                    let name = text_at(block, &["name"]).unwrap_or("tool");
                    let detail = block.get("input").and_then(Value::as_object).and_then(summarize_input);
                    sink.tool_call(self.at, None, name, detail.as_deref(), None);
                }
            }
            _ => {}
        }
    }
}

pub struct Cursor {
    dir: Option<PathBuf>,
}

impl Cursor {
    pub fn new() -> Self {
        Cursor::at(super::home().map(|home| home.join(".cursor")))
    }

    pub fn at(dir: Option<PathBuf>) -> Self {
        Cursor { dir }
    }

    /// Every transcript: `(session id, path)`. The id is the transcript's name, which Cursor makes the chat's UUID.
    fn transcripts(&self) -> Vec<(String, PathBuf)> {
        let Some(dir) = &self.dir else { return Vec::new() };
        let mut found = Vec::new();
        for (project, _) in dirs_in(&dir.join("projects")) {
            for (chat, chat_name) in dirs_in(&project.join("agent-transcripts")) {
                for (path, name) in files_in(&chat, ".jsonl") {
                    let stem = name.strip_suffix(".jsonl").unwrap_or(&name);
                    let id = if stem == chat_name {
                        stem.to_string()
                    } else {
                        format!("{chat_name}/{stem}")
                    };
                    found.push((id, path));
                }
            }
        }
        found
    }
}

impl Default for Cursor {
    fn default() -> Self {
        Cursor::new()
    }
}

fn reader(path: &Path) -> Box<dyn Reader> {
    Box::new(JsonlReader::<CursorParser>::new(path.to_path_buf()))
}

impl Provider for Cursor {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    /// `~/.cursor` also belongs to the Cursor IDE; only the transcripts' folder counts.
    fn found(&self) -> bool {
        self.dir.as_ref().is_some_and(|dir| dir.join("projects").is_dir())
    }

    /// A transcript names no folder, so a running `cursor-agent` cannot be paired with one.
    fn discover(&mut self, _procs: &mut ProcessTable) -> Vec<Live> {
        Vec::new()
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &live.source else { return None };
        Some(reader(path))
    }

    fn archive(&self) -> Vec<Archived> {
        self.transcripts()
            .into_iter()
            .filter_map(|(session_id, path)| {
                let (size, modified) = file_stamp(&path)?;
                Some(Archived {
                    session_id,
                    source: Source::Jsonl(path),
                    modified,
                    size,
                })
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::Jsonl(path) = &archived.source else { return None };
        Some(reader(path))
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::StreamReader;
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    const CHAT: &str = "11111111-2222-3333-4444-555555555555";

    /// A synthetic transcript. Field names are those of CodeBurn's parser and fixtures, values are made up.
    const LINES: &[&str] = &[
        r#"{"role":"user","message":{"content":[{"type":"text","text":"<user_info>\nOS Version: linux\n</user_info>"}]}}"#,
        r#"{"role":"user","message":{"content":[{"type":"text","text":"<timestamp>Saturday, Dec 5, 2026, 6:00 PM (UTC+9)</timestamp>\n<user_query>\nfix the build\n</user_query>"}]}}"#,
        r#"{"role":"assistant","message":{"content":[{"type":"text","text":"Looking."},{"type":"tool_use","name":"Shell","input":{"command":"npm run build"}}]}}"#,
        r#"{"role":"assistant","message":{"content":[{"type":"text","text":"Build fixed."}]}}"#,
        r#"{"type":"turn_ended"}"#,
    ];

    fn parse(lines: &[&str]) -> Stats {
        read(&mut StreamReader::<CursorParser>::of(&lines.join("\n")))
    }

    #[test]
    fn reads_prompts_replies_and_tool_calls_at_the_time_of_their_prompt() {
        let stats = parse(LINES);
        assert_eq!((stats.prompts, stats.tools, stats.tool_errors, stats.turns), (1, 1, 0, 1));
        assert!(stats.usage().is_empty(), "transcripts record no tokens");
        assert_eq!(stats.cost(), (None, false));
        assert_eq!(stats.status_hint, None, "list only: no status");
        let at = Some(1_796_461_200_000);
        let events: Vec<_> = stats.events.iter().map(|event| (event.at, event.text.as_str())).collect();
        assert_eq!(
            events,
            [
                (at, "fix the build"),
                (at, "Looking."),
                (at, "Shell · npm run build"),
                (at, "Build fixed."),
                (at, "Turn finished")
            ]
        );
        assert_eq!(stats.last_activity, at);
    }

    #[test]
    fn reads_prompt_times_in_any_offset_and_ignores_what_it_does_not_know() {
        assert_eq!(
            prompt_time("<timestamp>Saturday, Dec 5, 2026, 12:00 AM (UTC)</timestamp>"),
            Some(1_796_428_800_000)
        );
        assert_eq!(
            prompt_time("<timestamp>Friday, Dec 4, 2026, 11:30 PM (UTC-0:30)</timestamp>"),
            Some(1_796_428_800_000)
        );
        assert_eq!(
            prompt_time("<timestamp>Saturday, Dec 5, 2026, 5:30 AM (UTC+5:30)</timestamp>"),
            Some(1_796_428_800_000)
        );
        for bad in [
            "",
            "<timestamp>yesterday</timestamp>",
            "<timestamp>Saturday, Foo 5, 2026, 6:00 PM (UTC)</timestamp>",
            "<timestamp>Saturday, Dec 5, 2026, 13:00 PM (UTC)</timestamp>",
            "<timestamp>Saturday, Dec 5, 2026, 6:00 XM (UTC)</timestamp>",
        ] {
            assert_eq!(prompt_time(bad), None, "{bad}");
        }
        let odd = [
            r#"{"role":"user","message":{"content":"plain"}}"#,
            r#"{"role":"assistant","message":{"content":[{"type":"tool_use"},{"type":"image"}]}}"#,
            r#"{"role":"system","something":"new"}"#,
            "{ not json",
        ];
        let stats = parse(&odd);
        assert_eq!((stats.prompts, stats.tools), (0, 1));
    }

    #[test]
    fn lists_transcripts_but_never_a_running_session() {
        let dir = temp("cursor");
        let chat = dir.join("projects").join("-tmp-demo").join("agent-transcripts").join(CHAT);
        fs::create_dir_all(chat.join("subagents")).unwrap();
        fs::write(chat.join(format!("{CHAT}.jsonl")), LINES.join("\n") + "\n").unwrap();
        fs::write(chat.join("subagents").join("sub.jsonl"), "{}\n").unwrap();
        fs::write(chat.join("legacy.txt"), "user: hi\n").unwrap();
        let chats = dir.join("chats").join("abc").join("agent");
        fs::create_dir_all(&chats).unwrap();
        fs::write(chats.join("store.db"), "not read").unwrap();

        let mut cursor = Cursor::at(Some(dir.clone()));
        assert!(cursor.found());
        let archive = cursor.archive();
        assert_eq!(archive.len(), 1, "neither subagents, legacy text nor the chat store");
        assert_eq!(archive[0].session_id, CHAT);
        let stats = read(cursor.open_archived(&archive[0]).unwrap().as_mut());
        assert_eq!(stats.last_prompt.as_deref(), Some("fix the build"));
        assert!(cursor.discover(&mut ProcessTable::default()).is_empty());
        assert!(cursor.resume_command(CHAT).is_none());
        assert!(!Cursor::at(Some(dir.join("none"))).found());
        fs::remove_dir_all(&dir).unwrap();
    }
}
