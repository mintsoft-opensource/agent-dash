use std::path::{Path, PathBuf};

pub fn config_dir() -> Option<PathBuf> {
    #[allow(deprecated)]
    let home = std::env::home_dir();
    resolve(std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from), home)
}

pub(crate) fn resolve(env: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    env.filter(|path| !path.as_os_str().is_empty())
        .or_else(|| home.map(|home| home.join(".claude")))
}

/// Checks a folder the user picked as the Claude Code folder: absolute, a directory, and it looks like one.
pub fn validate_config_dir(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("The folder must be an absolute path.".into());
    }
    if !path.is_dir() {
        return Err(format!("{} is not a folder.", path.display()));
    }
    if !path.join("projects").is_dir() && !path.join("sessions").is_dir() {
        return Err(format!(
            "{} has no projects or sessions folder, so it is not a Claude Code folder.",
            path.display()
        ));
    }
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_folders_that_look_like_claude_code() {
        let dir = std::env::temp_dir().join(format!("agent-dash-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("good").join("projects")).unwrap();
        std::fs::create_dir_all(dir.join("empty")).unwrap();
        std::fs::write(dir.join("file"), b"x").unwrap();
        assert_eq!(validate_config_dir(&dir.join("good")), Ok(dir.join("good")));
        assert!(
            validate_config_dir(&dir.join("empty"))
                .unwrap_err()
                .contains("not a Claude Code folder")
        );
        assert!(validate_config_dir(&dir.join("file")).unwrap_err().contains("is not a folder"));
        assert!(validate_config_dir(Path::new("relative/dir")).unwrap_err().contains("absolute"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prefers_the_environment_override() {
        let home = Some(PathBuf::from("/home/u"));
        assert_eq!(
            resolve(Some(PathBuf::from("/custom")), home.clone()),
            Some(PathBuf::from("/custom"))
        );
        assert_eq!(
            resolve(Some(PathBuf::new()), home.clone()),
            Some(PathBuf::from("/home/u").join(".claude"))
        );
        assert_eq!(resolve(None, home), Some(PathBuf::from("/home/u").join(".claude")));
        assert_eq!(resolve(None, None), None);
    }
}
