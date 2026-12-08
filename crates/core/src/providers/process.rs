//! The process table the providers share. Most agent CLIs keep no registry of running sessions, so a session counts
//! as running when a process of the tool sits in the session's folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// How long a listing of every process name is reused. Listing is cheap next to reading a command line or a
/// working folder, which needs one more system call per process and is only done for candidates.
const LIST_EVERY: Duration = Duration::from_secs(10);
/// Runtimes a CLI may be started through: its own name is then only in the command line.
const RUNTIMES: &[&str] = &["node", "bun", "deno", "python", "python3", "pythonw"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    /// Start time in Unix seconds.
    pub started: u64,
    pub cwd: Option<PathBuf>,
}

pub struct ProcessTable {
    system: System,
    listed: Option<Instant>,
    /// Pid → executable name (lowercase, without `.exe`) and start time, from the latest listing.
    names: HashMap<u32, (String, u64)>,
    /// Command line (lowercase, joined) and working folder of the candidates looked at so far, by pid and start time.
    details: HashMap<(u32, u64), (String, Option<PathBuf>)>,
}

impl Default for ProcessTable {
    fn default() -> Self {
        ProcessTable {
            system: System::new(),
            listed: None,
            names: HashMap::new(),
            details: HashMap::new(),
        }
    }
}

fn exe_name(name: &str) -> String {
    let name = name.to_lowercase();
    name.strip_suffix(".exe").map(str::to_string).unwrap_or(name)
}

impl ProcessTable {
    /// Whether the process `pid` runs and started no later than five seconds after `started_at_ms`: an older record
    /// with the pid of a newer process belongs to a session that ended.
    pub fn alive(&mut self, pid: u32, started_at_ms: Option<u64>) -> bool {
        let pid = Pid::from_u32(pid);
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, ProcessRefreshKind::nothing());
        self.system
            .process(pid)
            .is_some_and(|process| started_in_time(process.start_time(), started_at_ms))
    }

    fn list(&mut self) {
        if self.listed.is_some_and(|at| at.elapsed() < LIST_EVERY) {
            return;
        }
        self.listed = Some(Instant::now());
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        self.names = self
            .system
            .processes()
            .iter()
            .map(|(pid, process)| (pid.as_u32(), (exe_name(&process.name().to_string_lossy()), process.start_time())))
            .collect();
        let names = &self.names;
        self.details
            .retain(|(pid, started), _| names.get(pid).is_some_and(|(_, start)| start == started));
    }

    /// Running processes of a tool: those whose executable is called `tool`, and those of a script runtime (`node`,
    /// `python`, …) whose command line names `tool` as a path segment or a script (`…/qwen-code/cli.js`, `qwen`).
    /// Each comes with its working folder when the system lets it be read.
    pub fn of_tool(&mut self, tool: &str, markers: &[&str]) -> Vec<Proc> {
        self.find(tool, markers, |cmd| {
            names_tool(cmd, tool) || markers.iter().any(|marker| names_tool(cmd, marker))
        })
    }

    /// Like [`ProcessTable::of_tool`], for a tool whose name is too short to look for in every folder of a command
    /// line (`pi`, `cn`: `/home/pi/…` is any process of a user called `pi`). A runtime's process counts only when
    /// its script is called `tool` (`/usr/local/bin/pi`, `pi.js`) or has a folder named like one of `markers`
    /// (`…/pi-coding-agent/dist/cli.js`).
    pub fn of_short_tool(&mut self, tool: &str, markers: &[&str]) -> Vec<Proc> {
        self.find(tool, markers, |cmd| {
            runs_script(cmd, tool) || markers.iter().any(|marker| names_tool(cmd, marker))
        })
    }

    fn find(&mut self, tool: &str, markers: &[&str], runs: impl Fn(&str) -> bool) -> Vec<Proc> {
        self.list();
        let candidates: Vec<(u32, u64, bool)> = self
            .names
            .iter()
            .filter_map(|(pid, (name, started))| {
                let direct = name == tool || markers.contains(&name.as_str());
                (direct || RUNTIMES.contains(&name.as_str())).then_some((*pid, *started, direct))
            })
            .collect();
        let unknown: Vec<Pid> = candidates
            .iter()
            .filter(|(pid, started, _)| !self.details.contains_key(&(*pid, *started)))
            .map(|(pid, _, _)| Pid::from_u32(*pid))
            .collect();
        if !unknown.is_empty() {
            self.system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&unknown),
                false,
                ProcessRefreshKind::nothing()
                    .with_cmd(UpdateKind::OnlyIfNotSet)
                    .with_cwd(UpdateKind::OnlyIfNotSet),
            );
            for pid in unknown {
                let Some(process) = self.system.process(pid) else { continue };
                let cmd = process
                    .cmd()
                    .iter()
                    .map(|arg| arg.to_string_lossy().to_lowercase())
                    .collect::<Vec<_>>()
                    .join("\n");
                self.details
                    .insert((pid.as_u32(), process.start_time()), (cmd, process.cwd().map(Path::to_path_buf)));
            }
        }
        let mut found: Vec<Proc> = candidates
            .into_iter()
            .filter_map(|(pid, started, direct)| {
                let (cmd, cwd) = self.details.get(&(pid, started))?;
                (direct || runs(cmd)).then(|| Proc {
                    pid,
                    started,
                    cwd: cwd.clone(),
                })
            })
            .collect();
        found.sort_by_key(|process| (process.started, process.pid));
        found
    }
}

/// See [`ProcessTable::alive`].
pub(crate) fn started_in_time(process_start_secs: u64, started_at_ms: Option<u64>) -> bool {
    started_at_ms.is_none_or(|ms| process_start_secs <= ms / 1000 + 5)
}

/// Whether a lowercase command line (one argument per line) runs `tool`: an argument is `tool`, ends in a path
/// segment `tool` (optionally `.js`, `.cmd`, …), or has a folder called `tool` in its path.
pub(crate) fn names_tool(cmd: &str, tool: &str) -> bool {
    cmd.lines().skip(1).any(|arg| {
        arg.split(['/', '\\']).any(|segment| {
            segment == tool
                || segment
                    .strip_prefix(tool)
                    .is_some_and(|rest| rest.starts_with('.') && !rest[1..].contains('.'))
        })
    })
}

/// Whether the script a runtime runs (its first argument that is not an option) is the file `tool`, optionally with
/// one extension (`pi`, `pi.js`, `pi.cmd`). Folders in its path do not count.
pub(crate) fn runs_script(cmd: &str, tool: &str) -> bool {
    cmd.lines()
        .skip(1)
        .find(|arg| !arg.starts_with('-'))
        .and_then(|script| script.rsplit(['/', '\\']).next())
        .is_some_and(|file| {
            file == tool
                || file
                    .strip_prefix(tool)
                    .is_some_and(|rest| rest.starts_with('.') && !rest[1..].contains('.'))
        })
}

/// A path as a key for comparing folders: no trailing separator, `/` separators, and no case on Windows.
pub(crate) fn folder_key(path: &str) -> String {
    let mut key = path.trim().replace('\\', "/");
    while key.len() > 1 && key.ends_with('/') {
        key.pop();
    }
    if let Some(rest) = key.strip_prefix("//?/") {
        key = rest.to_string();
    }
    if cfg!(windows) || key.as_bytes().get(1) == Some(&b':') {
        key = key.to_lowercase();
    }
    key
}

/// A session file that may belong to a running process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub cwd: String,
    /// When the file was last written, Unix ms.
    pub modified: u64,
}

/// Pairs processes with session files by folder. A folder with `n` processes gets its `n` most recently written
/// files; the newest file goes to the process that started last. Returns `(candidate index, pid)`, in candidate order.
pub fn match_sessions(procs: &[Proc], candidates: &[Candidate]) -> Vec<(usize, u32)> {
    let mut by_folder: HashMap<String, Vec<&Proc>> = HashMap::new();
    for process in procs {
        if let Some(cwd) = &process.cwd {
            by_folder.entry(folder_key(&cwd.to_string_lossy())).or_default().push(process);
        }
    }
    let mut matched = Vec::new();
    for (folder, mut processes) in by_folder {
        processes.sort_by_key(|process| std::cmp::Reverse((process.started, process.pid)));
        let mut files: Vec<usize> = (0..candidates.len())
            .filter(|index| folder_key(&candidates[*index].cwd) == folder)
            .collect();
        files.sort_by_key(|index| (std::cmp::Reverse(candidates[*index].modified), *index));
        matched.extend(files.into_iter().zip(processes).map(|(index, process)| (index, process.pid)));
    }
    matched.sort_unstable();
    matched
}

/// A file may be written a little before the process that owns it reports its start time.
const START_SLACK_MS: u64 = 5_000;

/// The session files that belong to running processes: [`match_sessions`] over the files written since a process
/// in their folder started. A file last written before that is an older session of the same folder.
pub fn match_running(procs: &[Proc], candidates: &[Candidate]) -> Vec<(usize, u32)> {
    let folders: Vec<(String, u64)> = procs
        .iter()
        .filter_map(|process| Some((folder_key(&process.cwd.as_ref()?.to_string_lossy()), process.started * 1000)))
        .collect();
    let fresh: Vec<usize> = (0..candidates.len())
        .filter(|index| {
            let (folder, modified) = (folder_key(&candidates[*index].cwd), candidates[*index].modified);
            folders
                .iter()
                .any(|(place, started)| *place == folder && modified + START_SLACK_MS >= *started)
        })
        .collect();
    let subset: Vec<Candidate> = fresh.iter().map(|index| candidates[*index].clone()).collect();
    match_sessions(procs, &subset)
        .into_iter()
        .map(|(index, pid)| (fresh[index], pid))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, started: u64, cwd: &str) -> Proc {
        Proc {
            pid,
            started,
            cwd: Some(PathBuf::from(cwd)),
        }
    }

    fn file(cwd: &str, modified: u64) -> Candidate {
        Candidate { cwd: cwd.into(), modified }
    }

    #[test]
    fn spots_a_reused_pid() {
        assert!(started_in_time(1_000, Some(1_000_500)));
        assert!(started_in_time(1_004, Some(1_000_000)));
        assert!(!started_in_time(2_000, Some(1_000_000)));
        assert!(started_in_time(2_000, None));
    }

    #[test]
    fn gives_two_processes_in_one_folder_the_two_latest_files() {
        let procs = [
            process(10, 100, "/work/app"),
            process(11, 200, "/work/app"),
            process(12, 150, "/work/other"),
        ];
        let files = [
            file("/work/app", 1_000),
            file("/work/app", 3_000),
            file("/work/app", 2_000),
            file("/work/other/", 500),
            file("/work/none", 9_000),
        ];
        // The newest file goes to the process that started last; the oldest file of the folder has no process.
        assert_eq!(match_sessions(&procs, &files), vec![(1, 11), (2, 10), (3, 12)]);
        assert_eq!(match_sessions(&[], &files), vec![]);
        assert_eq!(match_sessions(&procs, &[]), vec![]);
    }

    #[test]
    fn leaves_out_files_written_before_the_process_started() {
        // Process 10 started at second 100 = 100_000 ms. The file from 90_000 ms is an older session.
        let procs = [process(10, 100, "/work/app")];
        let files = [file("/work/app", 90_000), file("/work/app", 250_000), file("/work/app", 96_000)];
        assert_eq!(match_running(&procs, &files), vec![(1, 10)]);
        assert_eq!(
            match_running(&procs, &files[..1]),
            vec![],
            "an old file alone is not the running session"
        );
        assert_eq!(
            match_running(&procs, &files[2..]),
            vec![(0, 10)],
            "written just before the recorded start"
        );
    }

    #[test]
    fn ignores_processes_without_a_readable_folder() {
        let hidden = Proc {
            pid: 7,
            started: 1,
            cwd: None,
        };
        assert_eq!(match_sessions(&[hidden], &[file("/work/app", 1)]), vec![]);
    }

    #[test]
    fn compares_folders_without_separators_or_windows_case() {
        assert_eq!(folder_key("D:\\Work\\App\\"), "d:/work/app");
        assert_eq!(folder_key("\\\\?\\D:\\Work\\App"), "d:/work/app");
        assert_eq!(folder_key("/"), "/");
        if !cfg!(windows) {
            assert_eq!(folder_key("/Work/App/"), "/Work/App");
        }
        let procs = [process(1, 1, "D:\\Work\\App")];
        assert_eq!(match_sessions(&procs, &[file("d:/work/app/", 5)]), vec![(0, 1)]);
    }

    #[test]
    fn finds_a_tool_in_the_command_line_of_a_runtime() {
        assert!(names_tool(
            "node\nc:\\users\\me\\appdata\\roaming\\npm\\node_modules\\@qwen-code\\qwen-code\\cli.js",
            "qwen-code"
        ));
        assert!(names_tool("node\n/usr/local/bin/qwen", "qwen"));
        assert!(names_tool(
            "node\n/usr/local/lib/node_modules/@google/gemini-cli/dist/index.js\n--yolo",
            "gemini-cli"
        ));
        assert!(names_tool("python\nc:\\tools\\aider.exe", "aider"));
        assert!(
            !names_tool("node\n/work/qwen-notes/server.js", "qwen"),
            "a folder that only starts with the name"
        );
        assert!(!names_tool("node\n/work/app/qwen.config.test.js", "qwen"));
        assert!(!names_tool("qwen", "qwen"), "the first entry is the runtime itself");
    }

    #[test]
    fn finds_a_short_tool_name_only_as_the_script_a_runtime_runs() {
        assert!(runs_script("node\n/usr/local/bin/pi", "pi"));
        assert!(runs_script("node\n--no-warnings\nc:\\npm\\pi.js\n--session\nx", "pi"));
        assert!(!runs_script("node\n/home/pi/app/server.js", "pi"), "a folder called like the tool");
        assert!(!runs_script("node\n/work/app.js\npi", "pi"), "an argument after the script");
        assert!(!runs_script("node\n/work/pi.config.test.js", "pi"));
        assert!(!runs_script("pi", "pi"));
    }
}
