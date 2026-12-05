use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Target {
    Terminal,
    Folder,
}

pub fn open(target: Target, dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("{} is not a folder on this machine", dir.display()));
    }
    let candidates = match target {
        Target::Folder => folder_commands(dir),
        Target::Terminal => terminal_commands(dir),
    };
    let mut last = None;
    for mut command in candidates {
        match command
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => last = Some(error),
            Err(error) => return Err(error.to_string()),
        }
    }
    Err(last.map_or_else(
        || "no way to open this on this system".into(),
        |error| format!("no terminal found ({error})"),
    ))
}

fn command(program: &str, args: &[&std::ffi::OsStr]) -> Command {
    let mut command = Command::new(program);
    command.args(args);
    command
}

#[cfg(target_os = "macos")]
fn folder_commands(dir: &Path) -> Vec<Command> {
    vec![command("open", &[dir.as_os_str()])]
}

#[cfg(target_os = "macos")]
fn terminal_commands(dir: &Path) -> Vec<Command> {
    vec![command("open", &["-a".as_ref(), "Terminal".as_ref(), dir.as_os_str()])]
}

#[cfg(windows)]
fn folder_commands(dir: &Path) -> Vec<Command> {
    vec![command("explorer", &[dir.as_os_str()])]
}

#[cfg(windows)]
fn terminal_commands(dir: &Path) -> Vec<Command> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let mut console = command("cmd.exe", &["/K".as_ref()]);
    console.creation_flags(CREATE_NEW_CONSOLE);
    vec![command("wt.exe", &["-d".as_ref(), dir.as_os_str()]), console]
}

#[cfg(all(unix, not(target_os = "macos")))]
fn folder_commands(dir: &Path) -> Vec<Command> {
    vec![command("xdg-open", &[dir.as_os_str()])]
}

#[cfg(all(unix, not(target_os = "macos")))]
fn terminal_commands(_dir: &Path) -> Vec<Command> {
    let preferred = std::env::var("TERMINAL")
        .ok()
        .filter(|value| !value.trim().is_empty() && !value.contains(char::is_whitespace));
    preferred
        .into_iter()
        .chain(
            [
                "x-terminal-emulator",
                "gnome-terminal",
                "konsole",
                "xfce4-terminal",
                "kitty",
                "alacritty",
                "wezterm",
                "xterm",
            ]
            .map(String::from),
        )
        .map(|program| Command::new(program))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_missing_folders() {
        let missing = std::env::temp_dir().join("agent-gui-definitely-missing-folder");
        assert!(open(Target::Folder, &missing).is_err());
    }

    #[test]
    fn has_a_command_for_every_target() {
        let dir = std::env::temp_dir();
        assert!(!folder_commands(&dir).is_empty());
        assert!(!terminal_commands(&dir).is_empty());
    }
}
