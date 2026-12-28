//! The process table the providers share. Most agent CLIs keep no registry of running sessions, so a session counts
//! as running when a process of the tool sits in the session's folder.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// How long a listing of every process name is reused. Listing is cheap next to reading a command line or a
/// working folder, which needs one more system call per process and is only done for candidates.
const LIST_EVERY: Duration = Duration::from_secs(10);
/// Runtimes a CLI may be started through: its own name is then only in the command line.
const RUNTIMES: &[&str] = &["node", "bun", "deno", "python", "python3", "pythonw"];
/// Options of a runtime that are followed by their value, which is then not the script (`node -r ./hook.js cli.js`).
const VALUE_OPTIONS: &[&str] = &["-r", "--require", "--import", "--loader", "--experimental-loader"];
/// Options of a runtime that are followed by the code to run: there is no script (`node -e …`, `python -c …`).
const CODE_OPTIONS: &[&str] = &["-e", "--eval", "-p", "--print", "-c"];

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
    /// The candidates looked at so far, by pid and start time.
    details: HashMap<(u32, u64), Details>,
}

struct Details {
    /// Command line: lowercase, one argument per line.
    cmd: String,
    cwd: Option<PathBuf>,
    parent: Option<u32>,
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
    /// `python`, …) that runs it ([`runs_tool`]): the runtime's script is the file `tool` (`/usr/local/bin/qwen`,
    /// `pi.js`) or lies in one of `packages`, the folders the tool is installed as (`@qwen-code/qwen-code`). The
    /// tool's name anywhere else in a command line says nothing: `node ~/src/gemini/node_modules/.bin/next` is not
    /// Gemini CLI, and `/home/pi/…` is any process of a user called `pi`.
    /// Each comes with its working folder when the system lets it be read.
    ///
    /// A tool that starts itself again (`node codex.js` runs the native `codex`, Gemini CLI relaunches with more
    /// memory) is one process here: the outer one, whose tree holds the other.
    pub fn of_tool(&mut self, tool: &str, packages: &[&str]) -> Vec<Proc> {
        self.of_tool_with(tool, packages, |_| true)
    }

    /// [`Self::of_tool`], for the processes whose command line (lowercase, one argument per line) passes `keep`.
    pub fn of_tool_with(&mut self, tool: &str, packages: &[&str], keep: impl Fn(&str) -> bool) -> Vec<Proc> {
        self.list();
        let candidates: Vec<(u32, u64, bool)> = self
            .names
            .iter()
            .filter_map(|(pid, (name, started))| {
                let direct = name == tool;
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
                let details = Details {
                    cmd,
                    cwd: process.cwd().map(Path::to_path_buf),
                    parent: process.parent().map(Pid::as_u32),
                };
                self.details.insert((pid.as_u32(), process.start_time()), details);
            }
        }
        let found: Vec<(Proc, Option<u32>)> = candidates
            .into_iter()
            .filter_map(|(pid, started, direct)| {
                let Details { cmd, cwd, parent } = self.details.get(&(pid, started))?;
                let process = Proc {
                    pid,
                    started,
                    cwd: cwd.clone(),
                };
                ((direct || runs_tool(cmd, tool, packages)) && keep(cmd)).then_some((process, *parent))
            })
            .collect();
        let mut found = outermost(found);
        found.sort_by_key(|process| (process.started, process.pid));
        found
    }
}

/// Leaves out every process whose parent is in the list too.
fn outermost(found: Vec<(Proc, Option<u32>)>) -> Vec<Proc> {
    let pids: HashSet<u32> = found.iter().map(|(process, _)| process.pid).collect();
    found
        .into_iter()
        .filter(|(process, parent)| parent.is_none_or(|parent| parent == process.pid || !pids.contains(&parent)))
        .map(|(process, _)| process)
        .collect()
}

/// See [`ProcessTable::alive`].
pub(crate) fn started_in_time(process_start_secs: u64, started_at_ms: Option<u64>) -> bool {
    started_at_ms.is_none_or(|ms| process_start_secs <= ms / 1000 + 5)
}

/// The script a runtime runs, from its lowercase command line (one argument per line, the runtime first): the first
/// argument that is neither an option nor the value of one. `python -m aider.main` runs the package `aider`, and
/// `bun run x` and `deno run x` run `x`. Code given on the command line is no script.
fn script(cmd: &str) -> Option<&str> {
    let mut args = cmd.lines();
    let runtime = args.next()?.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut subcommand = runtime.starts_with("bun") || runtime.starts_with("deno");
    while let Some(arg) = args.next() {
        match arg {
            "--" => return args.next(),
            "-m" => return args.next().and_then(|module| module.split('.').next()),
            _ if CODE_OPTIONS.contains(&arg) => return None,
            _ if VALUE_OPTIONS.contains(&arg) => {
                args.next();
            }
            _ if arg.starts_with('-') => {}
            "run" if subcommand => subcommand = false,
            _ => return Some(arg),
        }
    }
    None
}

/// Whether a runtime with this lowercase command line (one argument per line) runs `tool`: its script ([`script`])
/// is the file `tool`, optionally with one extension (`qwen`, `qwen.js`, `aider.exe`), or lies in one of
/// `packages`, each a run of whole folders of the script's path (`@google/gemini-cli`). The other arguments and
/// the other folders of the path do not count.
pub(crate) fn runs_tool(cmd: &str, tool: &str, packages: &[&str]) -> bool {
    let Some(script) = script(cmd) else { return false };
    let path: Vec<&str> = script.split(['/', '\\']).collect();
    let named = path.last().is_some_and(|file| {
        *file == tool
            || file
                .strip_prefix(tool)
                .is_some_and(|rest| rest.starts_with('.') && !rest[1..].contains('.'))
    });
    named
        || packages.iter().any(|package| {
            let folders: Vec<&str> = package.split('/').collect();
            path.windows(folders.len()).any(|run| run == folders)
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
pub(crate) const START_SLACK_MS: u64 = 5_000;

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
    fn a_tool_that_starts_itself_again_is_one_process() {
        let found = vec![
            (process(10, 100, "/work/app"), Some(1)),
            (process(11, 101, "/work/app"), Some(10)),
            (process(12, 150, "/work/app"), Some(99)),
        ];
        let pids: Vec<u32> = outermost(found).iter().map(|process| process.pid).collect();
        assert_eq!(pids, [10, 12]);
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
    fn finds_a_tool_as_the_script_a_runtime_runs() {
        const GEMINI: &[&str] = &["@google/gemini-cli"];
        assert!(runs_tool("node\n/usr/local/bin/qwen", "qwen", &[]));
        assert!(runs_tool("node\n--no-warnings\nc:\\npm\\pi.js\n--session\nx", "pi", &[]));
        assert!(runs_tool("python\nc:\\tools\\aider.exe", "aider", &[]));
        assert!(runs_tool(
            "c:\\program files\\nodejs\\node.exe\n/opt/homebrew/bin/gemini\n--yolo",
            "gemini",
            GEMINI
        ));
        // The script is told from the runtime's own options and their values.
        assert!(runs_tool(
            "node\n-r\n/work/hook.js\n--max-old-space-size=4096\n/usr/local/bin/gemini",
            "gemini",
            GEMINI
        ));
        assert!(runs_tool("node\n--\n/usr/local/bin/gemini", "gemini", GEMINI));
        assert!(runs_tool("python3\n-m\naider", "aider", &[]));
        assert!(runs_tool("python\n-u\n-m\naider.main\n--model\nx", "aider", &[]));
        assert!(runs_tool("bun\nrun\n/home/me/.bun/bin/cn", "cn", &[]));
        assert!(runs_tool("/usr/bin/deno\nrun\n-A\n/work/pi.ts", "pi", &[]));

        assert!(
            !runs_tool("node\n/work/qwen-notes/server.js", "qwen", &[]),
            "a folder that only starts with the name"
        );
        assert!(!runs_tool("node\n/work/app/qwen.config.test.js", "qwen", &[]));
        assert!(!runs_tool("node\n/work/pi.config.test.js", "pi", &[]));
        assert!(
            !runs_tool("node\n/home/pi/app/server.js", "pi", &[]),
            "a folder called like the tool"
        );
        assert!(!runs_tool("node\n/work/app.js\npi", "pi", &[]), "an argument after the script");
        assert!(
            !runs_tool("node\n-r\n/usr/local/bin/gemini\n/work/app.js", "gemini", GEMINI),
            "the value of an option"
        );
        assert!(
            !runs_tool("node\n-e\nrequire('/x/@google/gemini-cli/y')\ngemini", "gemini", GEMINI),
            "code, no script"
        );
        assert!(!runs_tool("python\n-m\npip\ninstall\naider", "aider", &[]));
        assert!(!runs_tool("node\nrun\ngemini", "gemini", GEMINI), "only bun and deno have a `run`");
        assert!(!runs_tool("qwen", "qwen", &[]), "the first entry is the runtime itself");
        assert!(!runs_tool("node", "node", &[]));
        assert!(!runs_tool("", "qwen", &[]), "a command line that could not be read");
    }

    #[test]
    fn finds_a_tool_by_the_package_its_script_lies_in() {
        const GEMINI: &[&str] = &["@google/gemini-cli"];
        assert!(runs_tool(
            "node\nc:\\users\\me\\appdata\\roaming\\npm\\node_modules\\@qwen-code\\qwen-code\\cli-entry.js",
            "qwen",
            &["@qwen-code/qwen-code"]
        ));
        assert!(runs_tool(
            "node\n--no-warnings\n/usr/local/lib/node_modules/@google/gemini-cli/bundle/main.js\n--yolo",
            "gemini",
            GEMINI
        ));
        assert!(runs_tool(
            "node\n/usr/lib/node_modules/@github/copilot/npm-loader.js",
            "copilot",
            &["@github/copilot"]
        ));
        assert!(runs_tool(
            "node\n/home/me/.npm/_npx/1a2b/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js",
            "pi",
            &["@earendil-works/pi-coding-agent", "@mariozechner/pi-coding-agent"]
        ));
        assert!(runs_tool(
            "node\n/usr/lib/node_modules/opencode-ai/bin/launch.js",
            "opencode",
            &["node_modules/opencode-ai"]
        ));

        // The tool's name, or part of its package, somewhere in the path of another program.
        assert!(!runs_tool(
            "node\n/home/me/src/gemini/node_modules/.bin/next\ndev",
            "gemini",
            GEMINI
        ));
        assert!(!runs_tool("node\n/home/me/src/gemini-cli/scripts/build.js", "gemini", GEMINI));
        assert!(!runs_tool("node\n/work/node_modules/@google/genai/dist/index.js", "gemini", GEMINI));
        assert!(!runs_tool("node\n/work/@google/gemini-cli-core/index.js", "gemini", GEMINI));
        assert!(!runs_tool(
            "node\n/work/opencode-ai/scripts/build.js",
            "opencode",
            &["node_modules/opencode-ai"]
        ));
        // The package as an argument of another program: npm installing it is not the tool running.
        assert!(!runs_tool(
            "node\n/usr/lib/node_modules/npm/bin/npm-cli.js\ninstall\n-g\n@google/gemini-cli",
            "gemini",
            GEMINI
        ));
        assert!(!runs_tool(
            "node\n/work/app/server.js\n--config\n/usr/lib/node_modules/@google/gemini-cli/package.json",
            "gemini",
            GEMINI
        ));
    }
}
