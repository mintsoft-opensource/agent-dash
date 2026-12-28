//! The app's own small JSON files (preferences, window place). They live in the app data folder, never in Claude Code's.

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// `None` for a missing, unreadable or malformed file, so a broken file falls back to defaults instead of failing.
pub fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Writes through a temporary file and a rename. Refuses a path inside `keep_out` (the Claude Code folder).
pub fn write<T: Serialize>(path: &Path, value: &T, keep_out: Option<&Path>) -> io::Result<()> {
    if keep_out.is_some_and(|dir| inside(path, dir)) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "refusing to write inside the Claude Code folder",
        ));
    }
    let Some(parent) = path.parent() else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "path has no parent folder"));
    };
    fs::create_dir_all(parent)?;
    let temp = path.with_extension("tmp");
    let mut file = fs::File::create(&temp)?;
    file.write_all(&serde_json::to_vec_pretty(value).map_err(io::Error::other)?)?;
    // On disk before the rename, or a power cut could leave the new name with nothing in it.
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, path)
}

/// Size of a file in bytes; 0 when it does not exist.
pub fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |meta| meta.len())
}

/// Whether `path` is `dir` or below it. Compares resolved paths when they exist and normalized ones otherwise.
pub fn inside(path: &Path, dir: &Path) -> bool {
    // Links are resolved on the longest part of the path that exists (so /var and /private/var compare equal on
    // macOS); the rest, which may hold `..`, is then folded lexically.
    let resolve = |path: &Path| {
        let existing = path
            .ancestors()
            .find(|ancestor| !ancestor.as_os_str().is_empty() && ancestor.exists());
        let resolved = match existing {
            Some(existing) => {
                let rest = path.strip_prefix(existing).unwrap_or(Path::new(""));
                fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf()).join(rest)
            }
            None => path.to_path_buf(),
        };
        normalize(&resolved)
    };
    resolve(path).starts_with(resolve(dir))
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("agent-dash-store-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn round_trips_and_survives_a_broken_file() {
        let dir = temp("round-trip");
        let file = dir.join("nested").join("prefs.json");
        assert_eq!(read::<Vec<u32>>(&file), None);
        write(&file, &vec![1, 2, 3], None).unwrap();
        assert_eq!(read::<Vec<u32>>(&file), Some(vec![1, 2, 3]));
        assert!(size(&file) > 0 && size(&dir.join("missing")) == 0);
        fs::write(&file, b"{ not json").unwrap();
        assert_eq!(read::<Vec<u32>>(&file), None);
        assert!(!file.with_extension("tmp").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_to_write_inside_the_claude_folder() {
        let dir = temp("keep-out");
        let claude = dir.join(".claude");
        fs::create_dir_all(&claude).unwrap();
        let error = write(&claude.join("deep").join("x.json"), &1, Some(&claude)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(!claude.join("deep").exists());
        assert!(inside(&claude.join("a").join("..").join("b.json"), &claude));
        assert!(inside(&claude, &claude));
        assert!(!inside(&dir.join(".claude-other").join("x.json"), &claude));
        write(&dir.join("app").join("x.json"), &1, Some(&claude)).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
