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

/// Whether a link is a plain `https://` address the system browser may be asked to open.
pub fn is_web_link(url: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| {
        !rest.is_empty()
            && !rest.starts_with('/')
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-._~/#?=&%+:@".contains(&byte))
    })
}

/// Opens one of the app's own links in the default browser.
pub fn open_link(url: &str) -> Result<(), String> {
    if !is_web_link(url) {
        return Err(format!("{url} is not a web link"));
    }
    let (program, args) = link_command(url);
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Could not open the browser ({error}). The address is {url}"))
}

#[cfg(target_os = "macos")]
fn link_command(url: &str) -> (&'static str, Vec<&str>) {
    ("open", vec![url])
}

#[cfg(windows)]
fn link_command(url: &str) -> (&'static str, Vec<&str>) {
    ("rundll32", vec!["url.dll,FileProtocolHandler", url])
}

#[cfg(all(unix, not(target_os = "macos")))]
fn link_command(url: &str) -> (&'static str, Vec<&str>) {
    ("xdg-open", vec![url])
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
    // Windows Terminal splits its command line at `;`, also inside an argument: a folder with one in its name would open
    // the wrong place and run what follows. The console gets the folder as its working directory instead.
    if dir.to_string_lossy().contains(';') {
        return vec![console];
    }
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
        .map(Command::new)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_missing_folders() {
        let missing = std::env::temp_dir().join("agent-dash-definitely-missing-folder");
        assert!(open(Target::Folder, &missing).is_err());
    }

    #[test]
    fn opens_only_plain_https_links() {
        assert!(is_web_link("https://github.com/mintsoft-opensource/agent-dash/releases"));
        assert!(is_web_link("https://example.com/a?b=c#d"));
        for bad in [
            "http://example.com",
            "https://",
            "https:///etc/passwd",
            "file:///etc/passwd",
            "https://example.com/a b",
            "https://example.com/\"x",
            "https://example.com/;rm",
            r"C:\Windows\System32\calc.exe",
        ] {
            assert!(!is_web_link(bad), "{bad}");
            assert!(open_link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn has_a_command_for_every_target() {
        let dir = std::env::temp_dir();
        assert!(!folder_commands(&dir).is_empty());
        assert!(!terminal_commands(&dir).is_empty());
    }
}
