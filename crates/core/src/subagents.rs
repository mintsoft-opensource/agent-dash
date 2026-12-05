use serde::{Deserialize, Serialize};

use crate::pricing::Usage;
use crate::transcript::lenient;

/// A subagent without a `finished` flag counts as running while its transcript moved this recently.
const RUNNING_WINDOW_MS: u64 = 10 * 60 * 1000;
const MAX_DESCRIPTION: usize = 200;

/// `subagents/agent-<id>.meta.json`, written by Claude Code next to each subagent transcript.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub(crate) struct AgentMeta {
    #[serde(default, rename = "agentType", deserialize_with = "lenient")]
    pub agent_type: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub finished: Option<bool>,
}

pub(crate) fn parse_meta(bytes: &[u8]) -> Option<AgentMeta> {
    let mut meta: AgentMeta = serde_json::from_slice(bytes).ok()?;
    meta.description = meta.description.map(|text| {
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat.chars().count() > MAX_DESCRIPTION {
            flat.chars().take(MAX_DESCRIPTION - 1).chain(['…']).collect()
        } else {
            flat
        }
    });
    Some(meta)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SubagentState {
    Running,
    Finished,
    /// No `finished` flag and a quiet transcript: interrupted, or a teammate that never reports finishing.
    Unknown,
}

pub(crate) fn subagent_state(finished: Option<bool>, last_activity: Option<u64>, now: u64) -> SubagentState {
    if finished == Some(true) {
        SubagentState::Finished
    } else if last_activity.is_some_and(|at| now.saturating_sub(at) <= RUNNING_WINDOW_MS) {
        SubagentState::Running
    } else {
        SubagentState::Unknown
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Subagent {
    /// File stem of the transcript, e.g. `agent-a1b2c3`. Shown when there is no `meta.json`.
    pub id: String,
    pub agent_type: Option<String>,
    pub description: Option<String>,
    pub model: Option<String>,
    pub usage: Usage,
    pub cost: Option<f64>,
    pub cost_partial: bool,
    pub state: SubagentState,
    pub last_activity: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_meta_and_ignores_unknown_or_odd_fields() {
        let meta = parse_meta(
            br#"{"agentType":"general-purpose","description":"Research   the\nformat","model":"claude-opus-5-5","finished":true,"spawnDepth":1,"requestShape":{"x":1}}"#,
        )
        .unwrap();
        assert_eq!(meta.agent_type.as_deref(), Some("general-purpose"));
        assert_eq!(meta.description.as_deref(), Some("Research the format"));
        assert_eq!(meta.finished, Some(true));
        let odd = parse_meta(br#"{"agentType":7,"finished":"yes","model":null}"#).unwrap();
        assert_eq!(odd, AgentMeta::default());
        assert!(parse_meta(b"not json").is_none());
        let long = parse_meta(format!(r#"{{"description":"{}"}}"#, "word ".repeat(100)).as_bytes()).unwrap();
        assert_eq!(long.description.unwrap().chars().count(), MAX_DESCRIPTION);
    }

    #[test]
    fn tells_running_from_finished() {
        let now = 10_000_000;
        assert_eq!(subagent_state(Some(true), Some(now), now), SubagentState::Finished);
        assert_eq!(subagent_state(None, Some(now - 5_000), now), SubagentState::Running);
        assert_eq!(subagent_state(Some(false), Some(now - 5_000), now), SubagentState::Running);
        assert_eq!(subagent_state(None, Some(now - RUNNING_WINDOW_MS - 1), now), SubagentState::Unknown);
        assert_eq!(subagent_state(None, None, now), SubagentState::Unknown);
    }
}
