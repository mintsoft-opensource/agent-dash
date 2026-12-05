//! Pieces the providers share: readers for the two file shapes, time parsing and small file helpers.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::Value;

use super::{Candidate, Live, Proc, Reader, Source, match_running};
use crate::transcript::{Stats, Tail, parse_timestamp};

/// How long a listing of a tool's session files is reused.
const LIST_EVERY: Duration = Duration::from_secs(10);
/// A session file may be written a little before its process reports its start time.
const START_SLACK_MS: u64 = 5_000;

/// Largest JSON document read as a whole. Session documents are a few MB; anything far beyond is not one.
pub(crate) const MAX_DOC: u64 = 256 << 20;

/// Turns the lines of one session file into [`Stats`]. A parser keeps what it must remember between lines (the
/// current model, the last running total); it is created anew when the file is read again from the start.
pub(crate) trait LineParser: Send + Default {
    fn line(&mut self, raw: &[u8], sink: &mut Stats);
}

/// Follows a file that grows by one JSON record per line.
pub(crate) struct JsonlReader<P: LineParser> {
    tail: Tail,
    parser: P,
}

impl<P: LineParser> JsonlReader<P> {
    pub(crate) fn new(path: PathBuf) -> Self {
        JsonlReader {
            tail: Tail::new(path),
            parser: P::default(),
        }
    }
}

impl<P: LineParser> Reader for JsonlReader<P> {
    fn refresh(&mut self, budget: u64, sink: &mut Stats) -> io::Result<()> {
        let parser = &mut self.parser;
        if self.tail.read_new(budget, |line| parser.line(line, sink))? {
            *sink = Stats::default();
            self.parser = P::default();
            let parser = &mut self.parser;
            self.tail.read_new(budget, |line| parser.line(line, sink))?;
        }
        Ok(())
    }
}

/// Reads a document that its tool rewrites as a whole: parsed again from scratch whenever its size or time changes.
pub(crate) struct DocReader {
    path: PathBuf,
    stamp: Option<(u64, u64)>,
    parse: fn(&[u8], &mut Stats),
}

impl DocReader {
    pub(crate) fn new(path: PathBuf, parse: fn(&[u8], &mut Stats)) -> Self {
        DocReader { path, stamp: None, parse }
    }
}

impl Reader for DocReader {
    fn refresh(&mut self, _budget: u64, sink: &mut Stats) -> io::Result<()> {
        let meta = fs::metadata(&self.path)?;
        let stamp = (meta.len(), modified_ms(&meta));
        if self.stamp == Some(stamp) {
            return Ok(());
        }
        if meta.len() > MAX_DOC {
            return Err(io::Error::other("session document is too large"));
        }
        let bytes = fs::read(&self.path)?;
        *sink = Stats::default();
        (self.parse)(&bytes, sink);
        self.stamp = Some(stamp);
        Ok(())
    }
}

/// Feeds a stream of JSONL text to a parser, once, line by line: for archives that are stored compressed. Only one
/// line is held in memory at a time.
pub(crate) struct StreamReader<P: LineParser> {
    stream: Option<Box<dyn Read + Send>>,
    parser: P,
}

impl<P: LineParser> StreamReader<P> {
    pub(crate) fn new(stream: Box<dyn Read + Send>) -> Self {
        StreamReader {
            stream: Some(stream),
            parser: P::default(),
        }
    }

    /// For text that is in memory already.
    #[cfg(test)]
    pub(crate) fn of(text: &str) -> Self {
        StreamReader::new(Box::new(io::Cursor::new(text.as_bytes().to_vec())))
    }
}

impl<P: LineParser> Reader for StreamReader<P> {
    fn refresh(&mut self, _budget: u64, sink: &mut Stats) -> io::Result<()> {
        let Some(stream) = self.stream.take() else { return Ok(()) };
        let mut lines = io::BufReader::with_capacity(1 << 20, stream);
        let mut line = Vec::new();
        loop {
            line.clear();
            if io::BufRead::read_until(&mut lines, b'\n', &mut line)? == 0 {
                return Ok(());
            }
            let text = line.strip_suffix(b"\n").unwrap_or(&line);
            if !text.is_empty() {
                self.parser.line(text, sink);
            }
        }
    }
}

/// What the start of a session file says about the session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Head {
    pub(crate) session_id: String,
    pub(crate) cwd: String,
    /// Unix ms.
    pub(crate) started_at: Option<u64>,
    pub(crate) version: Option<String>,
    pub(crate) name: Option<String>,
}

/// The session files of a tool that keeps no record of what runs. A session counts as running when a process of
/// the tool sits in the session's folder and the file was written since that process started.
#[derive(Default)]
pub(crate) struct Sessions {
    listed: Option<Instant>,
    files: Vec<PathBuf>,
    /// Heads already read, by path and the file's time then.
    heads: HashMap<PathBuf, (u64, Option<Head>)>,
}

impl Sessions {
    /// The head of a file, read again only when the file changed and the last try found nothing: a head, once
    /// written, does not change.
    pub(crate) fn head(&mut self, path: &Path, read: impl FnOnce(&Path) -> Option<Head>) -> Option<Head> {
        let modified = fs::metadata(path).map(|meta| modified_ms(&meta)).ok()?;
        match self.heads.get(path) {
            Some((at, head)) if *at == modified || head.is_some() => head.clone(),
            _ => {
                let head = read(path);
                self.heads.insert(path.to_path_buf(), (modified, head.clone()));
                head
            }
        }
    }

    /// The sessions that run now. `list` names every session file (asked every ten seconds at most), `read` reads
    /// the head of one, `source` says how the file is read.
    pub(crate) fn running(
        &mut self,
        processes: &[Proc],
        list: impl FnOnce() -> Vec<PathBuf>,
        read: impl Fn(&Path) -> Option<Head>,
        source: impl Fn(PathBuf) -> Source,
    ) -> Vec<Live> {
        let Some(earliest) = processes.iter().map(|process| process.started * 1000).min() else {
            return Vec::new();
        };
        if self.listed.is_none_or(|at| at.elapsed() >= LIST_EVERY) {
            self.listed = Some(Instant::now());
            self.files = list();
            let files = &self.files;
            self.heads.retain(|path, _| files.contains(path));
        }
        let mut open: Vec<(Head, PathBuf, u64)> = Vec::new();
        for path in self.files.clone() {
            let Some((_, modified)) = file_stamp(&path) else { continue };
            if modified + START_SLACK_MS < earliest {
                continue;
            }
            if let Some(head) = self.head(&path, &read) {
                open.push((head, path, modified));
            }
        }
        let candidates: Vec<Candidate> = open
            .iter()
            .map(|(head, _, modified)| Candidate {
                cwd: head.cwd.clone(),
                modified: *modified,
            })
            .collect();
        match_running(processes, &candidates)
            .into_iter()
            .map(|(index, pid)| {
                let (head, path, _) = open[index].clone();
                Live {
                    session_id: head.session_id,
                    pid: Some(pid),
                    cwd: head.cwd,
                    name: head.name,
                    started_at: head.started_at,
                    status: None,
                    status_since: None,
                    version: head.version,
                    kind: None,
                    entrypoint: None,
                    source: source(path),
                }
            })
            .collect()
    }
}

/// The first complete line of a file as JSON, if it ends within `max` bytes.
pub(crate) fn first_record(path: &Path, max: u64) -> Option<Value> {
    serde_json::from_slice(&first_line(path, max)?).ok()
}

/// The texts of `{"text": …}` parts in a list, joined by a space: how several tools store what was said.
pub(crate) fn part_texts(parts: Option<&Value>) -> String {
    let texts: Vec<&str> = parts
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|part| part.get("text")?.as_str())
        .filter(|text| !text.trim().is_empty())
        .collect();
    texts.join(" ")
}

pub(crate) fn modified_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// Size and time of a file, or `None` when it is not a file.
pub(crate) fn file_stamp(path: &Path) -> Option<(u64, u64)> {
    let meta = fs::metadata(path).ok().filter(|meta| meta.is_file())?;
    Some((meta.len(), modified_ms(&meta)))
}

/// The first `max` bytes of a file.
pub(crate) fn read_head(path: &Path, max: u64) -> Option<Vec<u8>> {
    let mut head = Vec::new();
    File::open(path).ok()?.take(max).read_to_end(&mut head).ok()?;
    Some(head)
}

/// The first complete line of a file, if it ends within `max` bytes.
pub(crate) fn first_line(path: &Path, max: u64) -> Option<Vec<u8>> {
    let mut head = read_head(path, max)?;
    let end = head.iter().position(|byte| *byte == b'\n')?;
    head.truncate(end);
    Some(head)
}

/// Files directly in `dir` whose name ends with `suffix`, as `(path, file name)`. Names starting with a dot are skipped.
pub(crate) fn files_in(dir: &Path, suffix: &str) -> Vec<(PathBuf, String)> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<(PathBuf, String)> = entries
        .flatten()
        .map(|entry| (entry.path(), entry.file_name().to_string_lossy().into_owned()))
        .filter(|(_, name)| name.ends_with(suffix) && !name.starts_with('.'))
        .collect();
    files.sort();
    files
}

/// Folders directly in `dir`, as `(path, folder name)`.
pub(crate) fn dirs_in(dir: &Path) -> Vec<(PathBuf, String)> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut dirs: Vec<(PathBuf, String)> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| (entry.path(), entry.file_name().to_string_lossy().into_owned()))
        .filter(|(_, name)| !name.starts_with('.'))
        .collect();
    dirs.sort();
    dirs
}

/// A time as tools write it: an RFC 3339 text, or a number of seconds or milliseconds since 1970.
#[cfg_attr(not(test), allow(dead_code, reason = "for the providers whose tools store times as numbers"))]
pub(crate) fn time_ms(value: &Value) -> Option<u64> {
    match value {
        Value::String(text) => iso_ms(text),
        Value::Number(number) => {
            let number = number.as_f64().filter(|number| *number > 0.0)?;
            // Anything below this is seconds: as milliseconds it would be a date in early 1973.
            Some(if number < 100_000_000_000.0 {
                (number * 1000.0) as u64
            } else {
                number as u64
            })
        }
        _ => None,
    }
}

/// An RFC 3339 time (`…Z` or with an offset) in Unix milliseconds.
pub(crate) fn iso_ms(text: &str) -> Option<u64> {
    parse_timestamp(text).or_else(|| {
        chrono::DateTime::parse_from_rfc3339(text.trim())
            .ok()
            .and_then(|time| u64::try_from(time.timestamp_millis()).ok())
    })
}

/// The text at a path of object keys, e.g. `text_at(&record, &["message", "model"])`.
pub(crate) fn text_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter()
        .try_fold(value, |value, key| value.get(*key))?
        .as_str()
        .filter(|text| !text.is_empty())
}

/// A non-negative whole number at a path of object keys; numbers written as floats count too.
pub(crate) fn number_at(value: &Value, path: &[&str]) -> Option<u64> {
    let found = path.iter().try_fold(value, |value, key| value.get(*key))?;
    found
        .as_u64()
        .or_else(|| found.as_f64().filter(|number| *number >= 0.0).map(|number| number as u64))
}

/// Last segment of a folder path: the name a session without one is shown under.
pub(crate) fn folder_name(cwd: &str) -> String {
    cwd.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(cwd)
        .to_string()
}

#[cfg(test)]
pub(crate) mod testing {
    use std::fs;
    use std::path::PathBuf;

    use super::super::Reader;
    use crate::transcript::Stats;

    /// An empty folder of its own for one test.
    pub(crate) fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("agent-dash-provider-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Everything a reader has to say about its source right now.
    pub(crate) fn read(reader: &mut dyn Reader) -> Stats {
        let mut stats = Stats::default();
        reader.refresh(u64::MAX, &mut stats).unwrap();
        stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Count(u32);

    impl LineParser for Count {
        fn line(&mut self, _raw: &[u8], sink: &mut Stats) {
            self.0 += 1;
            sink.prompt(None, &format!("line {}", self.0));
        }
    }

    #[test]
    fn reads_times_as_text_seconds_or_milliseconds() {
        assert_eq!(time_ms(&serde_json::json!("2026-12-05T09:00:00.000Z")), Some(1_796_461_200_000));
        assert_eq!(time_ms(&serde_json::json!("2026-12-05T09:00:00Z")), Some(1_796_461_200_000));
        assert_eq!(time_ms(&serde_json::json!("2026-12-05T18:00:00+09:00")), Some(1_796_461_200_000));
        assert_eq!(time_ms(&serde_json::json!(1_796_461_200_000u64)), Some(1_796_461_200_000));
        assert_eq!(time_ms(&serde_json::json!(1_796_461_200)), Some(1_796_461_200_000));
        assert_eq!(time_ms(&serde_json::json!(1_796_461_200.5)), Some(1_796_461_200_500));
        assert_eq!(time_ms(&serde_json::json!("yesterday")), None);
        assert_eq!(time_ms(&serde_json::json!(null)), None);
        assert_eq!(time_ms(&serde_json::json!(-5)), None);
    }

    #[test]
    fn finds_the_running_sessions_among_a_tools_files() {
        let dir = testing::temp("sessions");
        let cwd = dir.join("project");
        fs::create_dir_all(&cwd).unwrap();
        let file = |name: &str, cwd: &Path| {
            let path = dir.join(name);
            fs::write(
                &path,
                serde_json::json!({"sessionId": name, "cwd": cwd.to_string_lossy()}).to_string() + "\n",
            )
            .unwrap();
            path
        };
        let (mine, other) = (file("mine.jsonl", &cwd), file("other.jsonl", &dir));
        let read = |path: &Path| {
            let record = first_record(path, 4096)?;
            Some(Head {
                session_id: text_at(&record, &["sessionId"])?.to_string(),
                cwd: text_at(&record, &["cwd"])?.to_string(),
                ..Head::default()
            })
        };
        let process = |pid, started| Proc {
            pid,
            started,
            cwd: Some(cwd.clone()),
        };
        let mut sessions = Sessions::default();
        let list = || vec![mine.clone(), other.clone(), dir.join("gone.jsonl")];
        let lives = sessions.running(&[process(7, 1)], list, read, Source::Jsonl);
        assert_eq!(lives.len(), 1, "only the file of the folder a process sits in");
        assert_eq!(
            (lives[0].session_id.as_str(), lives[0].pid, lives[0].status.as_deref()),
            ("mine.jsonl", Some(7), None)
        );
        assert_eq!(lives[0].source, Source::Jsonl(mine.clone()));
        let later = u64::MAX / 2000;
        assert!(
            sessions.running(&[process(7, later)], list, read, Source::Jsonl).is_empty(),
            "written before the process started"
        );
        assert!(sessions.running(&[], list, read, Source::Jsonl).is_empty());
        assert_eq!(
            part_texts(Some(
                &serde_json::json!([{"text": "a"}, {"thought": true}, {"text": " "}, {"text": "b"}])
            )),
            "a b"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_values_by_path_and_names_folders() {
        let record = serde_json::json!({"message": {"model": "m", "empty": "", "usage": {"input": 12, "ratio": 2.9}}});
        assert_eq!(text_at(&record, &["message", "model"]), Some("m"));
        assert_eq!(text_at(&record, &["message", "empty"]), None);
        assert_eq!(text_at(&record, &["message", "missing", "deeper"]), None);
        assert_eq!(number_at(&record, &["message", "usage", "input"]), Some(12));
        assert_eq!(number_at(&record, &["message", "usage", "ratio"]), Some(2));
        assert_eq!(number_at(&record, &["message", "model"]), None);
        assert_eq!(folder_name("D:\\work\\app\\"), "app");
        assert_eq!(folder_name("/"), "/");
    }

    #[test]
    fn starts_over_when_a_line_file_shrinks_or_a_document_changes() {
        let dir = testing::temp("common");
        let lines = dir.join("session.jsonl");
        fs::write(&lines, "{}\n{}\n{\"partial\":").unwrap();
        let mut reader = JsonlReader::<Count>::new(lines.clone());
        let mut stats = Stats::default();
        reader.refresh(u64::MAX, &mut stats).unwrap();
        assert_eq!(stats.prompts, 2, "the unfinished last line waits");
        fs::write(&lines, "{}\n").unwrap();
        reader.refresh(u64::MAX, &mut stats).unwrap();
        assert_eq!(
            (stats.prompts, stats.last_prompt.as_deref()),
            (1, Some("line 1")),
            "a shorter file is read again from the start"
        );

        let doc = dir.join("session.json");
        fs::write(&doc, "one").unwrap();
        let mut reader = DocReader::new(doc.clone(), |bytes, sink| sink.prompt(None, &String::from_utf8_lossy(bytes)));
        let mut stats = Stats::default();
        reader.refresh(0, &mut stats).unwrap();
        reader.refresh(0, &mut stats).unwrap();
        assert_eq!(stats.prompts, 1, "an unchanged document is not parsed again");
        fs::write(&doc, "second").unwrap();
        reader.refresh(0, &mut stats).unwrap();
        assert_eq!((stats.prompts, stats.last_prompt.as_deref()), (1, Some("second")));
        fs::remove_file(&doc).unwrap();
        assert!(reader.refresh(0, &mut stats).is_err());

        let mut stream = StreamReader::<Count>::of("{}\n{}\n\n{}");
        assert_eq!(testing::read(&mut stream).prompts, 3);
        let mut stats = Stats::default();
        stream.refresh(0, &mut stats).unwrap();
        assert_eq!(stats.prompts, 0, "a stream is read once");
        assert_eq!(first_line(&lines, 64).as_deref(), Some(b"{}".as_slice()));
        assert_eq!(files_in(&dir, ".jsonl").len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
