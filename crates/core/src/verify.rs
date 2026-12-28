//! Checks the providers against the real data of a machine, for reports from systems the app was not developed on.
//!
//! A [`Report`] holds the provider's id, counts and yes/no values, never a name, path, title, id or text out of a
//! session, so its lines can be posted as they are.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::Path;

use crate::providers::{Archived, Provider, Source, session_key};
use crate::transcript::Stats;

/// Files looked at to pick the one that is opened: the newest ones, of which the largest says the most.
const NEWEST: usize = 10;
/// A larger file is opened only when no other is there.
const LARGE: u64 = 64 << 20;

/// What reading one session file gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Check {
    /// Complete lines of a JSONL file. `None` for the other formats, whose records are not counted.
    pub records: Option<usize>,
    /// Records of a kind the reader does not know. `None` when the provider lists no kinds.
    pub unknown: Option<usize>,
    /// Lines that are no JSON, or one for a file that could not be read at all.
    pub failed: usize,
    /// Records tokens were counted from.
    pub with_tokens: usize,
    pub prompts: usize,
    pub tools: usize,
    /// Entries of the timeline.
    pub events: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The tool's data folder is not on this machine.
    NotFound,
    /// The tool is there and has no session file.
    Empty,
    /// Part of the file could not be parsed.
    ParseErrors,
    /// The file was read and nothing in it was recognised: the format is probably another one.
    NothingRead,
    Ok,
}

impl Verdict {
    pub fn text(self) -> &'static str {
        match self {
            Verdict::NotFound => "not found",
            Verdict::Empty => "empty",
            Verdict::ParseErrors => "parse errors",
            Verdict::NothingRead => "nothing read",
            Verdict::Ok => "ok",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub agent: &'static str,
    /// The data folder exists, whether or not it holds what the provider looks for.
    pub folder: bool,
    pub found: bool,
    pub files: usize,
    /// Sessions on disk that do not run.
    pub ended: usize,
    pub running: usize,
    pub check: Option<Check>,
    pub verdict: Verdict,
}

impl Report {
    /// The report on one line. Numbers and fixed words only.
    pub fn line(&self) -> String {
        let yes = |value: bool| if value { "yes" } else { "no" };
        let mut line = format!(
            "{:<11} {:<12} folder={} found={} files={} ended={} running={}",
            self.agent,
            self.verdict.text(),
            yes(self.folder),
            yes(self.found),
            self.files,
            self.ended,
            self.running
        );
        if let Some(check) = &self.check {
            let count = |value: Option<usize>| value.map_or("-".to_string(), |value| value.to_string());
            line += &format!(
                " | one file: records={} unknown={} failed={} with_tokens={} prompts={} tools={} events={}",
                count(check.records),
                count(check.unknown),
                check.failed,
                check.with_tokens,
                check.prompts,
                check.tools,
                check.events
            );
        }
        line
    }
}

/// What a report comes to. `opaque`: the tool's conversations cannot be read ([`Provider::opaque`]), so one that
/// shows nothing is no sign of a changed format. Unknown kinds of records are none either: readers skip them.
pub fn verdict(found: bool, files: usize, check: Option<&Check>, opaque: bool) -> Verdict {
    match check {
        _ if !found => Verdict::NotFound,
        _ if files == 0 => Verdict::Empty,
        None => Verdict::ParseErrors,
        Some(check) if check.failed > 0 => Verdict::ParseErrors,
        Some(check) if !opaque && check.with_tokens + check.prompts + check.tools + check.events == 0 => Verdict::NothingRead,
        Some(_) => Verdict::Ok,
    }
}

/// Looks at one provider and opens one of its session files. `running` holds the keys of the sessions that run.
pub fn check(provider: &dyn Provider, running: &HashSet<String>) -> Report {
    let agent = provider.id();
    let found = provider.found();
    let files = if found { provider.archive() } else { Vec::new() };
    let prefix = session_key(agent, "");
    let ended: HashSet<&str> = files
        .iter()
        .map(|item| item.session_id.as_str())
        .filter(|id| !running.contains(&session_key(agent, id)))
        .collect();
    let check = sample(&files).map(|item| read(provider, item));
    Report {
        agent,
        folder: provider.data_dir().is_some_and(|dir| dir.is_dir()),
        found,
        files: files.len(),
        ended: ended.len(),
        running: running.iter().filter(|key| key.starts_with(&prefix)).count(),
        verdict: verdict(found, files.len(), check.as_ref(), provider.opaque()),
        check,
    }
}

/// The largest of the newest files, passing over huge ones if there is another.
fn sample(files: &[Archived]) -> Option<&Archived> {
    let mut newest: Vec<&Archived> = files.iter().collect();
    newest.sort_by_key(|item| std::cmp::Reverse(item.modified));
    newest.truncate(NEWEST);
    newest
        .iter()
        .copied()
        .filter(|item| item.size <= LARGE)
        .max_by_key(|item| item.size)
        .or_else(|| newest.into_iter().min_by_key(|item| item.size))
}

fn read(provider: &dyn Provider, item: &Archived) -> Check {
    let mut check = Check::default();
    let mut stats = Stats::default();
    let opened = provider
        .open_archived(item)
        .is_some_and(|mut reader| reader.refresh(u64::MAX, &mut stats).is_ok());
    check.failed = usize::from(!opened);
    check.with_tokens = stats.requests.values().map(|count| *count as usize).sum();
    (check.prompts, check.tools, check.events) = (stats.prompts as usize, stats.tools as usize, stats.events.len());
    if let Source::Jsonl(path) = &item.source
        && path.extension().is_some_and(|extension| extension == "jsonl")
        && scan(path, provider.record_kinds(), &mut check).is_err()
    {
        check.failed += 1;
    }
    check
}

/// Counts the lines of a JSONL file. The last one is left out while its line break is missing: it is being written.
fn scan(path: &Path, kinds: Option<(&str, &[&str])>, check: &mut Check) -> io::Result<()> {
    let mut lines = BufReader::with_capacity(1 << 20, File::open(path)?);
    let mut line = Vec::new();
    let (mut records, mut unknown) = (0, 0);
    while lines.read_until(b'\n', &mut line)? > 0 && line.last() == Some(&b'\n') {
        if !line.trim_ascii().is_empty() {
            records += 1;
            match serde_json::from_slice::<serde_json::Value>(&line) {
                Ok(record) => {
                    let known = kinds.is_none_or(|(field, known)| {
                        record
                            .get(field)
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|kind| known.contains(&kind))
                    });
                    unknown += usize::from(!known);
                }
                Err(_) => check.failed += 1,
            }
        }
        line.clear();
    }
    check.records = Some(records);
    check.unknown = kinds.map(|_| unknown);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;
    use crate::providers::antigravity::Antigravity;
    use crate::providers::codex::Codex;

    const RUNNING: &str = "01a00000-0000-7000-8000-000000000001";
    const ENDED: &str = "01a00000-0000-7000-8000-000000000002";

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("agent-dash-verify-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn rollout(home: &Path, id: &str, lines: &[&str]) {
        let day = home.join("sessions").join("2026").join("12").join("05");
        fs::create_dir_all(&day).unwrap();
        fs::write(day.join(format!("rollout-2026-12-05T09-00-00-{id}.jsonl")), lines.join("\n")).unwrap();
    }

    #[test]
    fn judges_what_was_found_and_read() {
        let read = Check {
            events: 3,
            ..Check::default()
        };
        assert_eq!(verdict(false, 0, None, false), Verdict::NotFound);
        assert_eq!(verdict(true, 0, None, false), Verdict::Empty);
        assert_eq!(verdict(true, 2, Some(&read), false), Verdict::Ok);
        assert_eq!(verdict(true, 2, Some(&Check { failed: 1, ..read }), false), Verdict::ParseErrors);
        assert_eq!(verdict(true, 2, Some(&Check::default()), false), Verdict::NothingRead);
        assert_eq!(verdict(true, 2, None, false), Verdict::ParseErrors, "no reader for a listed file");
        assert_eq!(
            verdict(true, 2, Some(&Check::default()), true),
            Verdict::Ok,
            "a conversation that cannot be read has nothing to show"
        );
        let unknown = Check { unknown: Some(9), ..read };
        assert_eq!(
            verdict(true, 2, Some(&unknown), false),
            Verdict::Ok,
            "unknown kinds are ignored by design"
        );
    }

    #[test]
    fn counts_the_records_of_one_file_without_quoting_it() {
        let home = temp("codex");
        rollout(&home, RUNNING, &["{}", ""]);
        rollout(
            &home,
            ENDED,
            &[
                r#"{"timestamp":"2026-12-05T09:00:00.000Z","type":"session_meta","payload":{"id":"01a00000-0000-7000-8000-000000000002","cwd":"/secret/place"}}"#,
                r#"{"timestamp":"2026-12-05T09:00:01.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"private words"}]}}"#,
                r#"{"timestamp":"2026-12-05T09:00:02.000Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":10,"cached_input_tokens":0,"output_tokens":5,"total_tokens":15}}}}"#,
                r#"{"timestamp":"2026-12-05T09:00:03.000Z","type":"brand_new_kind","payload":{}}"#,
                "{ private broken line",
                r#"{"the last line":"is still being wri"#,
            ],
        );
        let codex = Codex::at(Some(home.clone()));
        let running = HashSet::from([format!("codex:{RUNNING}")]);
        let report = check(&codex, &running);
        assert_eq!((report.folder, report.found, report.files), (true, true, 2));
        assert_eq!((report.ended, report.running), (1, 1));
        let seen = report.check.unwrap();
        assert_eq!((seen.records, seen.unknown, seen.failed), (Some(5), Some(1), 1));
        assert_eq!((seen.with_tokens, seen.prompts), (1, 1));
        assert_eq!(report.verdict, Verdict::ParseErrors);
        let line = report.line();
        assert!(
            line.contains("codex") && line.contains("parse errors") && line.contains("unknown=1"),
            "{line}"
        );
        for hidden in ["secret", "private", "brand_new_kind", ENDED, &*home.to_string_lossy()] {
            assert!(!line.contains(hidden), "{hidden} in {line}");
        }
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn reports_a_tool_that_is_missing_and_one_that_cannot_be_read() {
        let dir = temp("missing");
        let report = check(&Codex::at(Some(dir.join("none"))), &HashSet::new());
        assert_eq!((report.folder, report.verdict, report.check), (false, Verdict::NotFound, None));
        assert!(report.line().contains("not found"));

        fs::create_dir_all(dir.join("conversations")).unwrap();
        fs::write(dir.join("conversations").join("c-1.pb"), "encrypted").unwrap();
        let report = check(&Antigravity::at(Some(dir.clone())), &HashSet::new());
        assert_eq!((report.files, report.verdict), (1, Verdict::Ok));
        assert_eq!(report.check.unwrap().records, None);
        fs::remove_dir_all(&dir).unwrap();
    }
}
