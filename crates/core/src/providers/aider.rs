//! Aider, list only and running sessions only. Aider keeps no session store: it appends what is said to
//! `.aider.chat.history.md` in the git root of the folder it runs in, or in that folder outside a repository
//! (`aider/args.py`, `--chat-history-file`). The file has no session id and no structured tokens.
//!
//! Verified in upstream source (`Aider-AI/aider`):
//! - Every start appends `# aider chat started at <local time>` (`aider/io.py`, `InputOutput.__init__`).
//! - A prompt is written as `#### <line>`, one such line per line of the input, after a blank line
//!   (`aider/io.py`, `user_input`). Replies are plain text, tool output and answered questions are `> ` lines.
//! - The console command is `aider` (`pyproject.toml`, `[project.scripts]`); it may also run as `python -m aider`.
//! - `~/.aider` holds Aider's caches and install records (`aider/main.py`, `aider/models.py`); it only tells whether
//!   Aider is installed and nothing in it is read (it may hold `oauth-keys.env`).
//!
//! For every running `aider` process whose folder (or that folder's git root) has the history file, there is one
//! session whose id is the process's folder. Only the end of the file is read, at most [`TAIL_BYTES`]: the prompts
//! after the last start line and whether a reply followed the last of them. The status is inferred from that; a
//! question Aider asks is only written once answered, so "waiting" is never reported. Token lines in the markdown are
//! not parsed, ended sessions are not listed, and there is no resume command.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::common::{file_stamp, folder_name};
use super::process::folder_key;
use super::{Live, Proc, ProcessTable, Provider, Reader, Source};
use crate::transcript::Stats;

pub const ID: &str = "aider";
const HISTORY: &str = ".aider.chat.history.md";
const STARTED: &str = "# aider chat started at ";
const PROMPT: &str = "#### ";
/// The most of a history file that is read: it grows for as long as the project is worked on with Aider.
const TAIL_BYTES: u64 = 256 << 10;

/// The history file of a folder: in the folder itself, or in the git root above it.
fn history_file(cwd: &Path) -> Option<PathBuf> {
    let here = cwd.join(HISTORY);
    if here.is_file() {
        return Some(here);
    }
    let root = cwd.ancestors().find(|dir| dir.join(".git").exists())?;
    Some(root.join(HISTORY)).filter(|path| path.is_file())
}

/// The last `max` bytes of a file, from the first whole line in them.
fn tail(path: &Path, max: u64) -> io::Result<String> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let from = len.saturating_sub(max);
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.take(max).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok(match (from > 0, text.find('\n')) {
        (true, Some(end)) => text[end + 1..].to_string(),
        (true, None) => String::new(),
        (false, _) => text,
    })
}

/// What the end of a history file says: the prompts of the latest run, and whether the model still works on the last.
fn parse(text: &str, sink: &mut Stats, at: Option<u64>) {
    let run = text.rfind(&format!("\n{STARTED}")).map_or(text, |start| &text[start + 1..]);
    let mut prompts: Vec<String> = Vec::new();
    let mut in_prompt = false;
    let mut answered = true;
    for line in run.lines() {
        let line = line.trim_end();
        if let Some(text) = line.strip_prefix(PROMPT).or_else(|| (line == "####").then_some("")) {
            let text = text.trim();
            match (in_prompt, prompts.last_mut()) {
                (true, Some(last)) => {
                    last.push(' ');
                    last.push_str(text);
                }
                _ => prompts.push(text.to_string()),
            }
            in_prompt = true;
            answered = false;
        } else {
            in_prompt = false;
            if !line.is_empty() && !line.starts_with('>') && !line.starts_with(STARTED) {
                answered = true;
            }
        }
    }
    prompts.retain(|prompt| !prompt.trim().is_empty() && prompt.trim() != "<blank>");
    for prompt in &prompts {
        sink.prompt(None, prompt.trim());
    }
    sink.touch(at);
    // A command (`/add`, `/run`, …) is answered by tool output alone.
    let working = !answered && prompts.last().is_some_and(|last| !last.starts_with('/'));
    sink.set_status(if working { "busy" } else { "idle" }, at);
}

/// Reads the end of a history file again whenever it changed.
struct AiderReader {
    path: PathBuf,
    cwd: String,
    stamp: Option<(u64, u64)>,
}

impl Reader for AiderReader {
    fn refresh(&mut self, _budget: u64, sink: &mut Stats) -> io::Result<()> {
        let stamp = file_stamp(&self.path).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        if self.stamp == Some(stamp) {
            return Ok(());
        }
        let text = tail(&self.path, TAIL_BYTES)?;
        *sink = Stats::default();
        sink.cwd = Some(self.cwd.clone());
        parse(&text, sink, Some(stamp.1));
        self.stamp = Some(stamp);
        Ok(())
    }
}

/// One session per folder that a running Aider works in and that has a history file.
fn running(processes: &[Proc]) -> Vec<Live> {
    let mut lives: Vec<Live> = Vec::new();
    for process in processes {
        let Some(cwd) = &process.cwd else { continue };
        if history_file(cwd).is_none() {
            continue;
        }
        let cwd = cwd.to_string_lossy().into_owned();
        if lives.iter().any(|live| folder_key(&live.cwd) == folder_key(&cwd)) {
            continue;
        }
        lives.push(Live {
            session_id: cwd.clone(),
            pid: Some(process.pid),
            name: Some(folder_name(&cwd)),
            started_at: Some(process.started * 1000),
            cwd,
            status: None,
            status_since: None,
            version: None,
            kind: None,
            entrypoint: None,
            source: Source::None,
        });
    }
    lives
}

pub struct Aider {
    dir: Option<PathBuf>,
}

impl Aider {
    pub fn new() -> Self {
        Aider::at(super::home().map(|home| home.join(".aider")))
    }

    pub fn at(dir: Option<PathBuf>) -> Self {
        Aider { dir }
    }
}

impl Default for Aider {
    fn default() -> Self {
        Aider::new()
    }
}

impl Provider for Aider {
    fn id(&self) -> &'static str {
        ID
    }

    /// Aider's own folder: it says Aider is installed. Sessions are not in it.
    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        running(&procs.of_tool("aider", &[]))
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let path = history_file(Path::new(&live.cwd))?;
        Some(Box::new(AiderReader {
            path,
            cwd: live.cwd.clone(),
            stamp: None,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    /// A synthetic history in the format `aider/io.py` writes; the content is made up.
    const HISTORY_TEXT: &str = "
# aider chat started at 2026-12-04 10:00:00

#### old question

Old answer.

# aider chat started at 2026-12-05 09:00:00

> Aider v0.86.0
> Main model: some-model

#### /add a.txt

> Added a.txt to the chat

#### fix the bug
#### in a.txt

Fixed it.

> Tokens: 2.1k sent, 120 received. Cost: $0.01 message, $0.01 session.
> Applied edit to a.txt

####

#### and add a test
";

    fn stats(text: &str) -> Stats {
        let mut stats = Stats::default();
        parse(text, &mut stats, Some(1_796_461_200_000));
        stats
    }

    #[test]
    fn counts_the_prompts_of_the_latest_run_and_sees_the_model_working() {
        let stats = stats(HISTORY_TEXT);
        let prompts: Vec<_> = stats.events.iter().map(|event| event.text.as_str()).collect();
        assert_eq!(
            prompts,
            ["/add a.txt", "fix the bug in a.txt", "and add a test"],
            "lines of one input are one prompt; blank input is not a prompt"
        );
        assert_eq!(stats.prompts, 3);
        assert_eq!(stats.status_hint, Some("busy"), "no reply after the last prompt yet");
        assert_eq!(stats.last_activity, Some(1_796_461_200_000));
        assert!(stats.usage().is_empty(), "token lines are not read");
        assert_eq!(stats.cost(), (None, false));
    }

    #[test]
    fn is_idle_after_a_reply_a_command_or_a_fresh_start() {
        assert_eq!(stats(&format!("{HISTORY_TEXT}\nDone.\n")).status_hint, Some("idle"));
        assert_eq!(stats("\n#### /run ls  \n\n> a.txt  \n").status_hint, Some("idle"));
        let fresh = stats("\n# aider chat started at 2026-12-05 09:00:00\n\n> Aider v0.86.0  \n");
        assert_eq!((fresh.prompts, fresh.status_hint), (0, Some("idle")));
        assert_eq!(stats("").prompts, 0);
        assert_eq!(stats("\u{0}\u{1} ####x\n#### \n").prompts, 0);
    }

    #[test]
    fn reads_only_the_end_of_a_long_history() {
        let dir = temp("aider-tail");
        let path = dir.join(HISTORY);
        let long = format!("{}{HISTORY_TEXT}", "#### early prompt\n\nanswer\n".repeat(20_000));
        fs::write(&path, &long).unwrap();
        let text = tail(&path, 4096).unwrap();
        assert!(text.len() < 4096 && long.ends_with(&text));
        assert!(
            text.starts_with('#') || text.starts_with('\n') || text.starts_with('a'),
            "starts at a whole line"
        );
        assert_eq!(tail(&path, 1 << 30).unwrap(), long);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn makes_one_session_per_folder_of_a_running_aider_with_a_history() {
        let dir = temp("aider");
        let repo = dir.join("repo");
        let nested = repo.join("src");
        let bare = dir.join("bare");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(&bare).unwrap();
        fs::write(repo.join(HISTORY), HISTORY_TEXT).unwrap();
        let process = |pid, cwd: &Path| Proc {
            pid,
            started: 1_796_461_200,
            cwd: Some(cwd.to_path_buf()),
        };
        let lives = running(&[
            process(1, &repo),
            process(2, &repo),
            process(3, &nested),
            process(4, &bare),
            Proc {
                pid: 5,
                started: 1,
                cwd: None,
            },
        ]);
        let found: Vec<_> = lives.iter().map(|live| (live.pid, live.name.as_deref())).collect();
        assert_eq!(
            found,
            [(Some(1), Some("repo")), (Some(3), Some("src"))],
            "one per folder; a subfolder uses the history of its git root; no history, no session"
        );
        let live = &lives[0];
        assert_eq!(live.session_id, repo.to_string_lossy());
        assert_eq!((live.started_at, live.status.as_deref()), (Some(1_796_461_200_000), None));
        assert_eq!(live.source, Source::None);

        let aider = Aider::at(Some(dir.join(".aider")));
        assert!(!aider.found());
        let mut reader = aider.open(&lives[1]).unwrap();
        let stats = read(reader.as_mut());
        assert_eq!((stats.prompts, stats.cwd.as_deref()), (3, Some(&*nested.to_string_lossy())));
        assert!(aider.archive().is_empty() && aider.resume_command(&live.session_id).is_none());
        fs::remove_file(repo.join(HISTORY)).unwrap();
        assert!(reader.refresh(u64::MAX, &mut Stats::default()).is_err());
        assert!(aider.open(&lives[0]).is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}
