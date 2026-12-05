//! The numbers behind the session detail page, derived from one session's [`Stats`].

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::pricing::{CostParts, Usage, cost_parts};
use crate::transcript::{ACTIVITY_BUCKET_MS, Stats};

/// Buckets of the activity chart: the latest six hours.
pub const ACTIVITY_BUCKETS: usize = 72;
const MAX_TOOLS: usize = 60;
const MAX_FILES: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUse {
    pub model: String,
    pub usage: Usage,
    /// `None` for a model without a known price.
    pub cost: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolUse {
    pub name: String,
    pub calls: u32,
    pub errors: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileUse {
    pub path: String,
    pub edits: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnStats {
    pub turns: u32,
    /// Turns Claude Code wrote a `turn_duration` for; the average and the longest are over these.
    pub timed: u32,
    pub average_ms: Option<u64>,
    pub longest_ms: Option<u64>,
    pub total_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityBucket {
    /// Start of the bucket, Unix milliseconds.
    pub at: u64,
    pub tokens: u64,
    pub output: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStats {
    pub usage: Usage,
    /// Estimated cost by token kind, at API list prices.
    pub cost: CostParts,
    pub cost_partial: bool,
    /// Subagents included, largest first.
    pub models: Vec<ModelUse>,
    /// Main-chain tool calls, most used first.
    pub tools: Vec<ToolUse>,
    pub tool_calls: u32,
    pub tool_errors: u32,
    /// Files named by Edit, Write, MultiEdit and NotebookEdit calls, most edited first.
    pub files: Vec<FileUse>,
    pub files_total: usize,
    pub edits: u32,
    pub turns: TurnStats,
    pub bucket_ms: u64,
    pub activity: Vec<ActivityBucket>,
}

pub(crate) fn session_stats(stats: &Stats, now: u64) -> SessionStats {
    let mut by_model: HashMap<&str, Usage> = HashMap::new();
    for account in stats.accounts.values() {
        for (model, usage) in &account.by_model {
            by_model.entry(model.as_str()).or_default().add(usage);
        }
    }
    let (mut cost, mut cost_partial) = (CostParts::default(), false);
    let mut models: Vec<ModelUse> = by_model
        .into_iter()
        .filter(|(_, usage)| !usage.is_empty())
        .map(|(model, usage)| {
            let parts = cost_parts(model, &usage);
            match &parts {
                Some(parts) => cost.add(parts),
                None => cost_partial = true,
            }
            ModelUse {
                model: model.to_string(),
                usage,
                cost: parts.map(|parts| parts.total()),
            }
        })
        .collect();
    models.sort_by(|a, b| b.usage.total().cmp(&a.usage.total()).then_with(|| a.model.cmp(&b.model)));

    let mut tools: Vec<ToolUse> = stats
        .tool_use
        .iter()
        .map(|(name, count)| ToolUse {
            name: name.clone(),
            calls: count.calls,
            errors: count.errors,
        })
        .collect();
    tools.sort_by(|a, b| b.calls.cmp(&a.calls).then_with(|| a.name.cmp(&b.name)));
    tools.truncate(MAX_TOOLS);

    let mut files: Vec<FileUse> = stats
        .files
        .iter()
        .map(|(path, edits)| FileUse {
            path: path.clone(),
            edits: *edits,
        })
        .collect();
    files.sort_by(|a, b| b.edits.cmp(&a.edits).then_with(|| a.path.cmp(&b.path)));
    let files_total = files.len();
    files.truncate(MAX_FILES);

    let time = stats.turn_time;
    SessionStats {
        usage: stats.usage(),
        cost,
        cost_partial,
        models,
        tools,
        tool_calls: stats.tools,
        tool_errors: stats.tool_errors,
        files,
        files_total,
        edits: stats.files.values().sum(),
        turns: TurnStats {
            turns: stats.turns,
            timed: time.timed,
            average_ms: (time.timed > 0).then(|| time.total_ms / u64::from(time.timed)),
            longest_ms: (time.timed > 0).then_some(time.longest_ms),
            total_ms: time.total_ms,
        },
        bucket_ms: ACTIVITY_BUCKET_MS,
        activity: activity_series(&stats.activity, now, ACTIVITY_BUCKETS),
    }
}

/// One entry per bucket without gaps, from the first activity (at most `buckets` back) up to the bucket `now` is in.
pub(crate) fn activity_series(activity: &BTreeMap<u64, Usage>, now: u64, buckets: usize) -> Vec<ActivityBucket> {
    let Some(first) = activity.keys().next().copied() else {
        return Vec::new();
    };
    let end = now - now % ACTIVITY_BUCKET_MS;
    let oldest = end.saturating_sub(buckets.saturating_sub(1) as u64 * ACTIVITY_BUCKET_MS);
    let start = first.max(oldest).min(end);
    (start..=end)
        .step_by(ACTIVITY_BUCKET_MS as usize)
        .map(|at| {
            let usage = activity.get(&at).copied().unwrap_or_default();
            ActivityBucket {
                at,
                tokens: usage.total(),
                output: usage.output,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::{MAIN, parse_timestamp};

    fn reply(id: &str, at: &str, model: &str, output: u64, blocks: &str) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"{at}","message":{{"id":"{id}","model":"{model}","usage":{{"input_tokens":10,"output_tokens":{output},"cache_read_input_tokens":1000}},"content":[{blocks}]}}}}"#
        )
    }

    fn call(id: &str, name: &str, input: &str) -> String {
        format!(r#"{{"type":"tool_use","id":"{id}","name":"{name}","input":{input}}}"#)
    }

    #[test]
    fn derives_the_detail_page_numbers() {
        let mut stats = Stats::default();
        let lines = [
            r#"{"type":"user","timestamp":"2026-12-05T09:00:00Z","message":{"content":"go"}}"#.to_string(),
            reply(
                "m1",
                "2026-12-05T09:01:00Z",
                "claude-opus-5-5",
                100,
                &[
                    call("t1", "Edit", r#"{"file_path":"/repo/src/a.rs"}"#),
                    call("t2", "Edit", r#"{"file_path":"/repo/src/a.rs"}"#),
                    call("t3", "Write", r#"{"file_path":"/repo/b.md"}"#),
                    call("t4", "Bash", r#"{"command":"make"}"#),
                    call("t5", "NotebookEdit", r#"{"notebook_path":"/repo/n.ipynb"}"#),
                    call("t6", "Read", r#"{"file_path":"/repo/only-read.rs"}"#),
                ]
                .join(","),
            ),
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t4","is_error":true},{"type":"tool_result","tool_use_id":"t1"}]}}"#.to_string(),
            r#"{"type":"system","subtype":"turn_duration","durationMs":60000,"timestamp":"2026-12-05T09:02:00Z"}"#.to_string(),
            r#"{"type":"user","timestamp":"2026-12-05T09:20:00Z","message":{"content":"more"}}"#.to_string(),
            reply("m2", "2026-12-05T09:21:00Z", "mystery-1", 50, r#"{"type":"text","text":"ok"}"#),
            r#"{"type":"system","subtype":"turn_duration","durationMs":180000,"timestamp":"2026-12-05T09:23:00Z"}"#.to_string(),
        ];
        lines.iter().for_each(|line| stats.ingest(line.as_bytes(), MAIN));
        stats.ingest(reply("s1", "2026-12-05T09:21:30Z", "claude-opus-5-5", 5, "").as_bytes(), 1);

        let now = parse_timestamp("2026-12-05T09:31:00Z").unwrap();
        let view = session_stats(&stats, now);

        assert_eq!(view.usage, stats.usage());
        assert_eq!(
            view.models.iter().map(|model| model.model.as_str()).collect::<Vec<_>>(),
            ["claude-opus-5-5", "mystery-1"]
        );
        assert_eq!(
            (view.models[0].usage.output, view.models[1].cost),
            (105, None),
            "subagent usage joins its model"
        );
        assert!(view.cost_partial);
        assert!((view.cost.total() - stats.cost().0.unwrap()).abs() < 1e-9);
        assert!(view.cost.output > 0.0 && view.cost.cache_read > 0.0 && view.cost.cache_write == 0.0);

        let tools: Vec<_> = view
            .tools
            .iter()
            .map(|tool| (tool.name.as_str(), tool.calls, tool.errors))
            .collect();
        assert_eq!(
            tools,
            [
                ("Edit", 2, 0),
                ("Bash", 1, 1),
                ("NotebookEdit", 1, 0),
                ("Read", 1, 0),
                ("Write", 1, 0)
            ]
        );
        assert_eq!((view.tool_calls, view.tool_errors), (6, 1));

        let files: Vec<_> = view.files.iter().map(|file| (file.path.as_str(), file.edits)).collect();
        assert_eq!(files, [("/repo/src/a.rs", 2), ("/repo/b.md", 1), ("/repo/n.ipynb", 1)]);
        assert_eq!((view.files_total, view.edits), (3, 4));

        assert_eq!(
            view.turns,
            TurnStats {
                turns: 2,
                timed: 2,
                average_ms: Some(120_000),
                longest_ms: Some(180_000),
                total_ms: 240_000,
            }
        );

        let tokens: Vec<u64> = view.activity.iter().map(|bucket| bucket.tokens).collect();
        assert_eq!(
            tokens,
            [1110, 0, 0, 0, 2075, 0, 0],
            "09:00 to 09:30 in five-minute steps, gaps as zero"
        );
        assert_eq!(view.activity[4].output, 55);
        assert_eq!(view.activity[0].at, parse_timestamp("2026-12-05T09:00:00Z").unwrap());
        assert_eq!(view.bucket_ms, 300_000);
    }

    #[test]
    fn an_empty_session_has_empty_stats() {
        let view = session_stats(&Stats::default(), 1_800_000_000_000);
        assert!(view.models.is_empty() && view.tools.is_empty() && view.files.is_empty() && view.activity.is_empty());
        assert_eq!(view.turns, TurnStats::default());
        assert!(!view.cost_partial);
    }

    #[test]
    fn keeps_only_the_latest_buckets_of_a_long_session() {
        let hour = 12 * ACTIVITY_BUCKET_MS;
        let now = 500 * hour + 1234;
        let usage = Usage {
            output: 7,
            ..Usage::default()
        };
        let activity = BTreeMap::from([
            (now - now % ACTIVITY_BUCKET_MS - 30 * hour, usage),
            (now - now % ACTIVITY_BUCKET_MS - hour, usage),
        ]);
        let series = activity_series(&activity, now, ACTIVITY_BUCKETS);
        assert_eq!(series.len(), ACTIVITY_BUCKETS);
        assert_eq!(series.last().unwrap().at, now - now % ACTIVITY_BUCKET_MS);
        assert_eq!(
            series.iter().map(|bucket| bucket.tokens).sum::<u64>(),
            7,
            "the bucket from 30 hours ago is out"
        );
        assert_eq!(series[ACTIVITY_BUCKETS - 13].tokens, 7);
    }
}
