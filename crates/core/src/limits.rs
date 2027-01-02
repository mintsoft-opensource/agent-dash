//! The plan limits a CLI reports about itself (so far only Codex CLI does): how much of a rolling window is used and
//! when it starts over. They are what the tool last wrote down, never something the app asks a server for.

use serde::{Deserialize, Serialize};

/// Limits kept per session file and per tool.
pub const MAX_LIMITS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindow {
    /// Can be above 100.
    pub used_percent: f64,
    pub window_minutes: Option<u32>,
    /// Unix ms.
    pub resets_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitReport {
    /// The tool's id for the limit; a plan can have several.
    pub id: String,
    pub name: Option<String>,
    /// When the tool wrote it, Unix ms.
    pub at: u64,
    pub primary: Option<LimitWindow>,
    pub secondary: Option<LimitWindow>,
    /// The tool said that the limit is used up.
    pub reached: bool,
}

/// A report with the agent CLI it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentLimit {
    pub agent: String,
    pub report: LimitReport,
}

/// Keeps the latest report per limit id, newest first, at most [`MAX_LIMITS`].
pub fn keep_latest(limits: &mut Vec<LimitReport>, report: LimitReport) {
    match limits.iter_mut().find(|kept| kept.id == report.id) {
        Some(kept) if kept.at > report.at => return,
        Some(kept) => *kept = report,
        None => limits.push(report),
    }
    limits.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
    limits.truncate(MAX_LIMITS);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(id: &str, at: u64) -> LimitReport {
        LimitReport {
            id: id.into(),
            name: None,
            at,
            primary: None,
            secondary: None,
            reached: false,
        }
    }

    #[test]
    fn keeps_the_latest_report_of_each_limit() {
        let mut limits = Vec::new();
        for (id, at) in [("a", 5), ("b", 6), ("a", 4), ("a", 7), ("c", 1), ("d", 2), ("e", 3)] {
            keep_latest(&mut limits, report(id, at));
        }
        let kept: Vec<(&str, u64)> = limits.iter().map(|limit| (limit.id.as_str(), limit.at)).collect();
        assert_eq!(kept, [("a", 7), ("b", 6), ("e", 3), ("d", 2)]);
    }
}
