use std::path::PathBuf;

pub fn config_dir() -> Option<PathBuf> {
    #[allow(deprecated)]
    let home = std::env::home_dir();
    resolve(std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from), home)
}

pub(crate) fn resolve(env: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    env.filter(|path| !path.as_os_str().is_empty())
        .or_else(|| home.map(|home| home.join(".claude")))
}

#[cfg(test)]
mod tests {
    use super::*;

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
