//! The numbers behind the session detail page, derived from one session's [`Stats`].

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::pricing::{CostParts, PriceRow, Usage, cost_parts, cost_usd, price_row};
use crate::transcript::{ACTIVITY_BUCKET_MS, Compaction, ContextMark, Failure, Stats, ToolCall};

/// Buckets of the activity chart: the latest six hours.
pub const ACTIVITY_BUCKETS: usize = 72;
const MAX_TOOLS: usize = 60;
const MAX_FILES: usize = 200;
const HOUR_MS: u64 = 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUse {
    pub model: String,
    pub usage: Usage,
    /// `None` for a model without a known price.
    pub cost: Option<f64>,
    /// The price list line the estimate uses.
    pub price: Option<PriceRow>,
}

/// The turn that is running, or the last one when the session is idle.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnNow {
    /// 0 before the first prompt.
    pub number: u32,
    pub started_at: Option<u64>,
    /// Set once Claude Code recorded the turn's end, with how long it took.
    pub finished_at: Option<u64>,
    pub duration_ms: Option<u64>,
    pub tool_calls: u32,
    /// Tools the turn is still waiting for, oldest call first.
    pub running: Vec<String>,
    pub last_tool: Option<ToolCall>,
}

/// Context size in one bucket of the charts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextBucket {
    pub at: u64,
    /// Size at the end of the bucket; a quiet bucket repeats the one before.
    pub tokens: u64,
    /// Largest size seen in the bucket, which is the size right before a compaction.
    pub peak: u64,
    pub compactions: u32,
}

/// How fast the session spends, estimated at API list prices.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CostPace {
    /// Estimated cost of the latest 60 minutes.
    pub last_hour: f64,
    /// Estimated cost per hour over the 5-minute intervals that had any activity.
    pub per_active_hour: Option<f64>,
    /// Estimated cost since local midnight.
    pub today: f64,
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

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityBucket {
    /// Start of the bucket, Unix milliseconds.
    pub at: u64,
    pub tokens: u64,
    pub output: u64,
    /// Estimated cost of the bucket; usage of a model without a known price adds nothing.
    pub cost: f64,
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
    pub turn: TurnNow,
    /// Context size per bucket, over the same buckets as `activity`.
    pub context: Vec<ContextBucket>,
    pub context_window: u64,
    /// The latest compactions, oldest first, and how many there were in all.
    pub compactions: Vec<Compaction>,
    pub compaction_count: u32,
    /// The latest failed tool calls, newest first.
    pub failures: Vec<Failure>,
    pub pace: CostPace,
}

/// `day_start` is when the local day began, for the cost of today.
pub(crate) fn session_stats(stats: &Stats, now: u64, day_start: u64) -> SessionStats {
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
                price: price_row(model),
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
        turn: TurnNow {
            number: stats.turns,
            started_at: stats.turn_log.started_at,
            finished_at: stats.turn_log.finished_at,
            duration_ms: stats.turn_log.duration_ms,
            tool_calls: stats.turn_log.tools,
            running: stats.running_tools(),
            last_tool: stats.turn_log.last_tool.clone(),
        },
        context: context_series(&stats.context_log, chart_window(&stats.activity, now, ACTIVITY_BUCKETS)),
        context_window: stats.context_window(),
        compactions: stats.compactions.iter().copied().collect(),
        compaction_count: stats.compaction_count,
        failures: stats.failures.iter().rev().cloned().collect(),
        pace: cost_pace(&stats.activity, now, day_start),
    }
}

/// The buckets the charts cover: from the first activity (at most `buckets` back) up to the bucket `now` is in.
fn chart_window(activity: &BTreeMap<u64, HashMap<String, Usage>>, now: u64, buckets: usize) -> Option<(u64, u64)> {
    let first = activity.keys().next().copied()?;
    let end = now - now % ACTIVITY_BUCKET_MS;
    let oldest = end.saturating_sub(buckets.saturating_sub(1) as u64 * ACTIVITY_BUCKET_MS);
    Some((first.max(oldest).min(end), end))
}

/// The context size in every bucket of `window`. A bucket without a reply repeats the size before it.
pub(crate) fn context_series(log: &BTreeMap<u64, ContextMark>, window: Option<(u64, u64)>) -> Vec<ContextBucket> {
    let Some((start, end)) = window else {
        return Vec::new();
    };
    let mut carried = log.range(..start).next_back().map_or(0, |(_, mark)| mark.tokens);
    (start..=end)
        .step_by(ACTIVITY_BUCKET_MS as usize)
        .map(|at| match log.get(&at) {
            Some(mark) => {
                carried = mark.tokens;
                ContextBucket {
                    at,
                    tokens: mark.tokens,
                    peak: mark.peak,
                    compactions: mark.compactions,
                }
            }
            None => ContextBucket {
                at,
                tokens: carried,
                peak: carried,
                compactions: 0,
            },
        })
        .collect()
}

/// Spending of the latest hour, of today, and per hour of activity. Usage of a model without a known price adds nothing.
pub(crate) fn cost_pace(activity: &BTreeMap<u64, HashMap<String, Usage>>, now: u64, day_start: u64) -> CostPace {
    let (mut pace, mut total, mut active) = (CostPace::default(), 0.0, 0u32);
    for (&at, models) in activity {
        let cost: f64 = models.iter().map(|(model, usage)| cost_usd(model, usage).unwrap_or(0.0)).sum();
        total += cost;
        active += u32::from(models.values().any(|usage| !usage.is_empty()));
        if at + HOUR_MS > now {
            pace.last_hour += cost;
        }
        if at >= day_start {
            pace.today += cost;
        }
    }
    let per_hour = (HOUR_MS / ACTIVITY_BUCKET_MS) as f64;
    pace.per_active_hour = (active > 0).then(|| total * per_hour / f64::from(active));
    pace
}

/// One entry per bucket without gaps, from the first activity (at most `buckets` back) up to the bucket `now` is in.
pub(crate) fn activity_series(activity: &BTreeMap<u64, HashMap<String, Usage>>, now: u64, buckets: usize) -> Vec<ActivityBucket> {
    let Some((start, end)) = chart_window(activity, now, buckets) else {
        return Vec::new();
    };
    (start..=end)
        .step_by(ACTIVITY_BUCKET_MS as usize)
        .map(|at| {
            let mut bucket = ActivityBucket {
                at,
                tokens: 0,
                output: 0,
                cost: 0.0,
            };
            for (model, usage) in activity.get(&at).into_iter().flatten() {
                bucket.tokens += usage.total();
                bucket.output += usage.output;
                bucket.cost += cost_usd(model, usage).unwrap_or(0.0);
            }
            bucket
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::{CONTEXT_WINDOW, MAIN, parse_timestamp};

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
        let view = session_stats(&stats, now, parse_timestamp("2026-12-05T09:15:00Z").unwrap());

        assert_eq!(
            (view.turn.number, view.turn.started_at, view.turn.tool_calls),
            (2, parse_timestamp("2026-12-05T09:20:00Z"), 0)
        );
        assert_eq!(
            (view.turn.finished_at, view.turn.duration_ms),
            (parse_timestamp("2026-12-05T09:23:00Z"), Some(180_000))
        );
        assert!(view.turn.running.is_empty() && view.turn.last_tool.is_none());
        assert_eq!(
            view.failures
                .iter()
                .map(|failure| (failure.tool.as_str(), failure.turn))
                .collect::<Vec<_>>(),
            [("Bash", 1)]
        );
        assert_eq!(
            view.context.iter().map(|bucket| bucket.tokens).collect::<Vec<_>>(),
            [1010; 7],
            "the context size is carried through the quiet buckets"
        );
        assert_eq!((view.context_window, view.compaction_count), (CONTEXT_WINDOW, 0));
        assert!(view.models[0].price.is_some() && view.models[1].price.is_none());
        assert!(
            (view.pace.today - view.activity[4].cost).abs() < 1e-9,
            "only the bucket after the day began counts as today"
        );
        assert!((view.pace.last_hour - view.cost.total()).abs() < 1e-9);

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
        assert!(view.activity[0].cost > 0.0 && view.activity[1].cost == 0.0);
        let charted: f64 = view.activity.iter().map(|bucket| bucket.cost).sum();
        assert!(
            (charted - view.cost.total()).abs() < 1e-9,
            "priced usage of every bucket adds up to the session's estimate"
        );
        assert_eq!(view.activity[0].at, parse_timestamp("2026-12-05T09:00:00Z").unwrap());
        assert_eq!(view.bucket_ms, 300_000);
    }

    #[test]
    fn an_empty_session_has_empty_stats() {
        let view = session_stats(&Stats::default(), 1_800_000_000_000, 0);
        assert!(view.context.is_empty() && view.compactions.is_empty() && view.failures.is_empty());
        assert_eq!((view.turn, view.pace), (TurnNow::default(), CostPace::default()));
        assert!(view.models.is_empty() && view.tools.is_empty() && view.files.is_empty() && view.activity.is_empty());
        assert_eq!(view.turns, TurnStats::default());
        assert!(!view.cost_partial);
    }

    #[test]
    fn carries_the_context_size_through_quiet_buckets() {
        let bucket = ACTIVITY_BUCKET_MS;
        let mark = |tokens, peak, compactions| ContextMark { tokens, peak, compactions };
        let log = BTreeMap::from([(10 * bucket, mark(50_000, 60_000, 0)), (13 * bucket, mark(20_000, 180_000, 1))]);
        let series = context_series(&log, Some((12 * bucket, 15 * bucket)));
        let view: Vec<_> = series
            .iter()
            .map(|point| (point.at / bucket, point.tokens, point.peak, point.compactions))
            .collect();
        assert_eq!(
            view,
            [
                (12, 50_000, 50_000, 0),
                (13, 20_000, 180_000, 1),
                (14, 20_000, 20_000, 0),
                (15, 20_000, 20_000, 0)
            ]
        );
        assert!(context_series(&log, None).is_empty());
    }

    #[test]
    fn paces_the_cost_by_hour_day_and_activity() {
        let bucket = ACTIVITY_BUCKET_MS;
        let now = 1000 * bucket + 60_000;
        let end = now - now % bucket;
        let spend = |millions: u64| {
            let usage = Usage {
                output: millions * 1_000_000,
                ..Usage::default()
            };
            HashMap::from([("claude-opus-5-5".to_string(), usage)])
        };
        let unit = cost_usd("claude-opus-5-5", &spend(1)["claude-opus-5-5"]).unwrap();
        let activity = BTreeMap::from([
            (end - 30 * bucket, spend(1)),
            (end - 12 * bucket, spend(4)),
            (end - 11 * bucket, spend(2)),
            (end, spend(1)),
        ]);
        let pace = cost_pace(&activity, now, end - 12 * bucket);
        assert!(
            (pace.last_hour - 3.0 * unit).abs() < 1e-9,
            "the bucket that began an hour ago or earlier is out"
        );
        assert!((pace.today - 7.0 * unit).abs() < 1e-9);
        assert!(
            (pace.per_active_hour.unwrap() - 24.0 * unit).abs() < 1e-9,
            "8 units over 4 active buckets of 5 minutes"
        );
        assert_eq!(cost_pace(&BTreeMap::new(), now, 0), CostPace::default());
    }

    #[test]
    fn keeps_only_the_latest_buckets_of_a_long_session() {
        let hour = 12 * ACTIVITY_BUCKET_MS;
        let now = 500 * hour + 1234;
        let usage = Usage {
            output: 7,
            ..Usage::default()
        };
        let models = HashMap::from([("claude-opus-5-5".to_string(), usage)]);
        let activity = BTreeMap::from([
            (now - now % ACTIVITY_BUCKET_MS - 30 * hour, models.clone()),
            (now - now % ACTIVITY_BUCKET_MS - hour, models),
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
