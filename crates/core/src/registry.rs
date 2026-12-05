use std::fs;
use std::path::Path;

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub pid: u32,
    pub session_id: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub started_at: Option<u64>,
    #[serde(default)]
    pub status_updated_at: Option<u64>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub entrypoint: Option<String>,
}

pub fn read_registry(config_dir: &Path) -> Vec<Entry> {
    let Ok(entries) = fs::read_dir(config_dir.join("sessions")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| parse_entry(&fs::read(entry.path()).ok()?))
        .collect()
}

pub(crate) fn parse_entry(bytes: &[u8]) -> Option<Entry> {
    serde_json::from_slice::<Entry>(bytes)
        .ok()
        .filter(|entry| entry.pid > 0 && !entry.session_id.is_empty())
}

pub(crate) fn started_in_time(process_start_secs: u64, started_at_ms: Option<u64>) -> bool {
    started_at_ms.is_none_or(|ms| process_start_secs <= ms / 1000 + 5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_registry_entry_and_ignores_unknown_fields() {
        let json = br#"{"pid":14244,"sessionId":"13d8","cwd":"D:\\workspace","startedAt":1796462518315,"procStart":"1344","version":"2.1.337","peerFeatures":["x"],"kind":"interactive","entrypoint":"cli","name":"opensource-72","status":"busy","statusUpdatedAt":1796462726034}"#;
        let entry = parse_entry(json).unwrap();
        assert_eq!(entry.pid, 14244);
        assert_eq!(entry.cwd, "D:\\workspace");
        assert_eq!(entry.status.as_deref(), Some("busy"));
        assert_eq!(entry.status_updated_at, Some(1796462726034));
    }

    #[test]
    fn rejects_incomplete_entries() {
        assert!(parse_entry(br#"{"pid":0,"sessionId":"a"}"#).is_none());
        assert!(parse_entry(br#"{"pid":5,"sessionId":""}"#).is_none());
        assert!(parse_entry(b"not json").is_none());
        assert!(parse_entry(br#"{"pid":5,"sessionId":"a"}"#).is_some());
    }

    #[test]
    fn spots_a_reused_pid() {
        assert!(started_in_time(1_000, Some(1_000_500)));
        assert!(started_in_time(1_004, Some(1_000_000)));
        assert!(!started_in_time(2_000, Some(1_000_000)));
        assert!(started_in_time(2_000, None));
    }
}
