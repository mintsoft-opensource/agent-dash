//! What is worth a desktop notification. The app's refresh loop hands every snapshot and, now and then, the usage
//! overview to a [`Watcher`]; it compares them with what it saw before and returns the notices. Deciding here rather
//! than in the page keeps notifications going while the window is hidden in the tray.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::Session;
use crate::limits::{AgentLimit, LimitWindow};
use crate::usage::Overview;

pub const MIN_BUSY_SECONDS: [u32; 5] = [10, 30, 60, 120, 300];
pub const ERROR_STREAKS: [u32; 3] = [3, 5, 10];
/// Minutes a working session may write nothing before it counts as quiet.
pub const QUIET_MINUTES: [u32; 4] = [2, 5, 10, 20];
pub const DEFAULT_QUIET_MINUTES: u32 = 5;
/// The least for a CLI that records when it waits for input: when that one is quiet, a command is running long.
const QUIET_RECORDED_MINUTES: u32 = 10;
/// Two snapshots further apart than this had the computer asleep in between.
const SLEPT_MS: u64 = 60_000;
/// How long a limit is still listed after its window ended without a newer report.
pub const LIMIT_KEPT_MS: u64 = 7 * 86_400_000;
pub const WARN_PERCENTS: [u32; 3] = [50, 75, 90];
/// The largest amount of money a setting takes, in US dollars.
pub const MAX_MONEY: f64 = 1_000_000.0;

/// A budget for one agent CLI. 0 means none for that period.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentBudget {
    pub daily: f64,
    pub monthly: f64,
}

/// The notification and budget settings. The page edits them and hands them over; [`NotifyPrefs::checked`] is the
/// check that counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NotifyPrefs {
    pub notify_waiting: bool,
    pub notify_finished: bool,
    /// The latest tool results of a session failed `error_streak` times in a row.
    pub notify_errors: bool,
    /// A running session's estimated cost passed `cost_threshold`.
    pub notify_cost: bool,
    /// A budget reached its warning level or ran out.
    pub notify_budget: bool,
    /// A working session wrote nothing for `quiet_minutes`.
    pub notify_quiet: bool,
    /// A plan limit a CLI reports reached the budget warning level or is used up.
    pub notify_limit: bool,
    pub quiet_minutes: u32,
    /// Seconds a turn must have worked before its end is worth a notice.
    pub min_busy_sec: u32,
    pub error_streak: u32,
    /// US dollars per session.
    pub cost_threshold: f64,
    pub quiet_hours: bool,
    /// Local time, `HH:MM`.
    pub quiet_from: String,
    pub quiet_to: String,
    /// US dollars; 0 means no budget.
    pub budget_daily: f64,
    pub budget_monthly: f64,
    /// Percent of a budget from which it counts as a warning.
    pub budget_warn_percent: u32,
    /// By agent id.
    pub agent_budgets: BTreeMap<String, AgentBudget>,
}

impl Default for NotifyPrefs {
    fn default() -> Self {
        NotifyPrefs {
            notify_waiting: true,
            notify_finished: true,
            notify_errors: false,
            notify_cost: false,
            notify_budget: true,
            notify_quiet: true,
            notify_limit: true,
            quiet_minutes: DEFAULT_QUIET_MINUTES,
            min_busy_sec: 30,
            error_streak: 3,
            cost_threshold: 20.0,
            quiet_hours: false,
            quiet_from: "22:00".into(),
            quiet_to: "08:00".into(),
            budget_daily: 0.0,
            budget_monthly: 0.0,
            budget_warn_percent: 75,
            agent_budgets: BTreeMap::new(),
        }
    }
}

fn money(value: f64, name: &str) -> Result<f64, String> {
    if value.is_finite() && (0.0..=MAX_MONEY).contains(&value) {
        Ok((value * 100.0).round() / 100.0)
    } else {
        Err(format!("{name} must be between $0 and ${MAX_MONEY}"))
    }
}

impl NotifyPrefs {
    /// The settings with amounts rounded to cents, or what is wrong with them. `agents` are the ids a budget may name;
    /// a budget of 0 for both periods is dropped.
    pub fn checked(mut self, agents: &[&str]) -> Result<NotifyPrefs, String> {
        if !MIN_BUSY_SECONDS.contains(&self.min_busy_sec) {
            return Err(format!("{} seconds is not one of the choices", self.min_busy_sec));
        }
        if !ERROR_STREAKS.contains(&self.error_streak) {
            return Err(format!("{} failures in a row is not one of the choices", self.error_streak));
        }
        if !QUIET_MINUTES.contains(&self.quiet_minutes) {
            return Err(format!("{} minutes is not one of the choices", self.quiet_minutes));
        }
        if !WARN_PERCENTS.contains(&self.budget_warn_percent) {
            return Err(format!("{}% is not one of the choices", self.budget_warn_percent));
        }
        for time in [&self.quiet_from, &self.quiet_to] {
            if minutes_of(time).is_none() {
                return Err(format!("{time} is not a time of day (HH:MM)"));
            }
        }
        self.cost_threshold = money(self.cost_threshold, "The cost per session")?;
        self.budget_daily = money(self.budget_daily, "The daily budget")?;
        self.budget_monthly = money(self.budget_monthly, "The monthly budget")?;
        let mut budgets = BTreeMap::new();
        for (agent, budget) in std::mem::take(&mut self.agent_budgets) {
            if !agents.contains(&agent.as_str()) {
                return Err(format!("{agent} is not an agent this app reads"));
            }
            let budget = AgentBudget {
                daily: money(budget.daily, "A daily budget")?,
                monthly: money(budget.monthly, "A monthly budget")?,
            };
            if budget.daily > 0.0 || budget.monthly > 0.0 {
                budgets.insert(agent, budget);
            }
        }
        self.agent_budgets = budgets;
        Ok(self)
    }
}

/// Reads kept settings; settings that no longer pass the check (written by another version) start over from the
/// defaults instead of failing the whole preferences file.
pub fn read_notify<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<NotifyPrefs, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value::<NotifyPrefs>(value)
        .ok()
        .and_then(|prefs| prefs.checked(&crate::providers::ids()).ok())
        .unwrap_or_default())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeKind {
    Waiting,
    Finished,
    Errors,
    Cost,
    Budget,
    Quiet,
    Limit,
}

/// Why a session may need the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Attention {
    /// It waits for input or an approval.
    Input,
    /// It works but has written nothing for a while: it may wait for an approval its CLI does not record, or a command
    /// may be stuck.
    Quiet,
}

/// The silence in ms after which a working session is quiet. `inferred`: its CLI does not record when it waits.
pub fn quiet_limit(minutes: u32, inferred: bool) -> u64 {
    let minutes = if inferred { minutes } else { minutes.max(QUIET_RECORDED_MINUTES) };
    u64::from(minutes) * 60_000
}

/// Whether a session with this status needs the user at `at`. `last` is its latest activity, when that is known.
pub fn attention(status: &str, last: Option<u64>, at: u64, quiet_limit: u64) -> Option<Attention> {
    match status {
        "waiting" => Some(Attention::Input),
        "busy" if last.is_some_and(|last| at.saturating_sub(last) >= quiet_limit) => Some(Attention::Quiet),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub kind: NoticeKind,
    /// The key of the session the notice is about; empty for a budget.
    pub key: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Busy,
    Waiting,
    Idle,
    Other,
}

fn tone(status: &str) -> Tone {
    match status {
        "busy" => Tone::Busy,
        "waiting" => Tone::Waiting,
        "idle" => Tone::Idle,
        _ => Tone::Other,
    }
}

#[derive(Debug, Clone, Copy)]
struct Watch {
    tone: Tone,
    /// When the current turn started working; kept while it waits for input, cleared when it goes idle.
    busy_since: Option<u64>,
    error_streak: u32,
    cost: f64,
    /// The numbers come from a transcript that was read to its end. What rises before that is only being read.
    settled: bool,
    quiet: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Ok,
    Warn,
    Crit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Period {
    Today,
    Month,
}

/// One budget that is set, with what was spent against it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetLine {
    /// The agent the budget is for; `None` for everything.
    pub agent: Option<String>,
    pub period: Period,
    /// The local day (`2026-12-24`) or month (`2026-12`) the spending belongs to, so a new one starts over.
    pub key: String,
    pub spent: f64,
    pub limit: f64,
    /// `spent / limit`: 1 is all of it.
    pub ratio: f64,
    pub level: Level,
    /// "Today's est. $12.30 of $50.00 budget (25%)", with the agent's name first for one of its own.
    pub text: String,
}

/// `Warn` from the warning percentage of a budget, `Crit` once it is used up. No budget is always `Ok`.
pub fn budget_level(spent: f64, limit: f64, warn_percent: u32) -> Level {
    if limit.is_nan() || limit <= 0.0 {
        Level::Ok
    } else if spent >= limit {
        Level::Crit
    } else if spent >= limit * f64::from(warn_percent) / 100.0 {
        Level::Warn
    } else {
        Level::Ok
    }
}

fn period_name(period: Period) -> &'static str {
    match period {
        Period::Today => "Today's",
        Period::Month => "This month's",
    }
}

/// One line per budget that is set: everything first, then the agents in name order. `day` is the local day,
/// `YYYY-MM-DD`.
pub fn budget_lines(overview: &Overview, prefs: &NotifyPrefs, day: &str) -> Vec<BudgetLine> {
    let month = day.get(..7).unwrap_or(day);
    let mut lines = Vec::new();
    let mut push = |agent: Option<&str>, period: Period, spent: Option<f64>, limit: f64| {
        if limit.is_nan() || limit <= 0.0 {
            return;
        }
        let spent = spent.unwrap_or(0.0);
        let ratio = spent / limit;
        let owner = agent.map_or(String::new(), |id| format!("{}: ", crate::providers::label(id)));
        lines.push(BudgetLine {
            agent: agent.map(str::to_string),
            period,
            key: if period == Period::Today { day } else { month }.to_string(),
            spent,
            limit,
            ratio,
            level: budget_level(spent, limit, prefs.budget_warn_percent),
            text: format!(
                "{owner}{} est. {} of {} budget ({}%)",
                period_name(period),
                usd(spent),
                usd(limit),
                (ratio * 100.0).round()
            ),
        });
    };
    push(None, Period::Today, overview.today.cost, prefs.budget_daily);
    push(None, Period::Month, overview.calendar_month.cost, prefs.budget_monthly);
    for (agent, budget) in &prefs.agent_budgets {
        let spend = overview.agents.iter().find(|spend| spend.agent == *agent);
        push(Some(agent), Period::Today, spend.and_then(|spend| spend.today.cost), budget.daily);
        push(
            Some(agent),
            Period::Month,
            spend.and_then(|spend| spend.calendar_month.cost),
            budget.monthly,
        );
    }
    lines
}

pub fn worst_level(lines: &[BudgetLine]) -> Level {
    lines.iter().map(|line| line.level).max().unwrap_or(Level::Ok)
}

/// Which of the two windows of a limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LimitSlot {
    Primary,
    Secondary,
}

/// One window of a plan limit as a CLI last reported it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitLine {
    pub agent: String,
    /// The tool's id for the limit.
    pub id: String,
    pub slot: LimitSlot,
    /// "weekly", "5-hour".
    pub window: String,
    pub window_minutes: Option<u32>,
    /// `None` once the window started over and nothing newer was reported.
    pub used_percent: Option<f64>,
    pub resets_at: Option<u64>,
    pub reported_at: u64,
    pub level: Level,
    /// "Codex CLI weekly limit", with the limit's name when it is not the tool's main one.
    pub label: String,
    /// "Codex CLI weekly limit: 43% used".
    pub text: String,
}

/// "weekly", "5-hour", "3-day"; "usage" when the length is not known.
pub fn window_name(minutes: Option<u32>) -> String {
    match minutes {
        None | Some(0) => "usage".into(),
        Some(1440) => "daily".into(),
        Some(10_080) => "weekly".into(),
        Some(minutes) if minutes % 1440 == 0 => format!("{}-day", minutes / 1440),
        Some(minutes) if minutes % 60 == 0 => format!("{}-hour", minutes / 60),
        Some(minutes) => format!("{minutes}-minute"),
    }
}

fn window_ms(minutes: Option<u32>) -> Option<u64> {
    minutes.map(|minutes| u64::from(minutes) * 60_000)
}

/// One line per window of the limits the CLIs reported. A window that ended says so instead of its old percentage, and
/// is left out [`LIMIT_KEPT_MS`] later.
pub fn limit_lines(limits: &[AgentLimit], prefs: &NotifyPrefs, now: u64) -> Vec<LimitLine> {
    let line = |limit: &AgentLimit, slot: LimitSlot, window: &LimitWindow| {
        let report = &limit.report;
        let ends = window
            .resets_at
            .or_else(|| window_ms(window.window_minutes).map(|length| report.at + length));
        if ends.is_some_and(|ends| now > ends + LIMIT_KEPT_MS) {
            return None;
        }
        let used = ends.is_none_or(|ends| now < ends).then_some(window.used_percent);
        let level = match used {
            None => Level::Ok,
            // Which window ran out is not said: it is the one that is full, or both when none is.
            Some(used) if report.reached && (used >= 99.0 || !any_full(limit)) => Level::Crit,
            Some(used) => budget_level(used, 100.0, prefs.budget_warn_percent),
        };
        let name = window_name(window.window_minutes);
        let which = if report.id == limit.agent {
            String::new()
        } else {
            format!(" ({})", report.name.as_ref().unwrap_or(&report.id))
        };
        let label = format!("{}{which} {name} limit", crate::providers::label(&limit.agent));
        Some(LimitLine {
            agent: limit.agent.clone(),
            id: report.id.clone(),
            slot,
            text: match used {
                Some(used) => format!("{label}: {}% used", used.round()),
                None => format!("{label}: reset since the last report"),
            },
            label,
            window: name,
            window_minutes: window.window_minutes,
            used_percent: used,
            resets_at: window.resets_at,
            reported_at: report.at,
            level,
        })
    };
    limits
        .iter()
        .flat_map(|limit| {
            [
                (LimitSlot::Primary, &limit.report.primary),
                (LimitSlot::Secondary, &limit.report.secondary),
            ]
            .into_iter()
            .filter_map(move |(slot, window)| line(limit, slot, window.as_ref()?))
        })
        .collect()
}

fn any_full(limit: &AgentLimit) -> bool {
    [limit.report.primary, limit.report.secondary]
        .iter()
        .flatten()
        .any(|window| window.used_percent >= 99.0)
}

/// Whether two reset times belong to different windows. Codex works the time out anew for each report, so it wobbles by
/// seconds within one window.
fn new_window(before: Option<u64>, after: Option<u64>, minutes: Option<u32>) -> bool {
    match (before, after) {
        (Some(before), Some(after)) => after > before + window_ms(minutes).unwrap_or(7_200_000) / 2,
        _ => false,
    }
}

/// A limit's window: the agent, the limit's id and the slot.
type LimitId = (String, String, LimitSlot);

/// A budget: the agent it is for (`None` for everything) and its period.
type BudgetId = (Option<String>, Period);

/// Remembers what the last snapshot and the last budgets looked like. The first look only records, so a session that
/// was already waiting, or a budget already passed, when the app started stays quiet.
#[derive(Default)]
pub struct Watcher {
    sessions: Option<HashMap<String, Watch>>,
    budgets: Option<HashMap<BudgetId, (String, Level)>>,
    limits: Option<HashMap<LimitId, (Option<u64>, Level)>>,
    /// When the last snapshot was taken.
    seen_at: u64,
}

fn describe(session: &Session) -> String {
    session.title.clone().unwrap_or_else(|| short_path(&session.cwd))
}

impl Watcher {
    pub fn new() -> Self {
        Watcher::default()
    }

    /// Notices for what changed since the last snapshot, whether or not their kind is switched on.
    pub fn sessions(&mut self, sessions: &[Session], at: u64, prefs: &NotifyPrefs) -> Vec<Notice> {
        let min_busy = u64::from(prefs.min_busy_sec) * 1000;
        let cost_threshold = if prefs.notify_cost { prefs.cost_threshold } else { 0.0 };
        let slept = at.saturating_sub(std::mem::replace(&mut self.seen_at, at)) > SLEPT_MS;
        let mut next = HashMap::with_capacity(sessions.len());
        let mut notices = Vec::new();
        for session in sessions {
            let tone = tone(&session.status);
            let before = self.sessions.as_ref().and_then(|seen| seen.get(&session.key)).copied();
            let settled = before.filter(|watch| watch.settled);
            if session.catching_up && session.status_inferred {
                // A status read off half a transcript is as provisional as its totals: look again when it is read.
                next.extend(settled.map(|watch| (session.key.clone(), watch)));
                continue;
            }
            let cost = session.cost.unwrap_or(0.0);
            let mut busy_since = before.and_then(|watch| watch.busy_since);
            match tone {
                Tone::Busy if busy_since.is_none() => {
                    busy_since = Some(if before.is_some() {
                        at
                    } else {
                        at.min(session.status_since.unwrap_or(at))
                    });
                }
                Tone::Idle => busy_since = None,
                _ => {}
            }
            if self.sessions.is_some() {
                let mut push = |kind, title: String, body: String| {
                    notices.push(Notice {
                        kind,
                        key: session.key.clone(),
                        title,
                        body,
                    })
                };
                let was = before.map(|watch| watch.tone);
                if tone == Tone::Waiting && was != Some(Tone::Waiting) {
                    push(NoticeKind::Waiting, format!("{} needs your input", session.name), describe(session));
                } else if let (
                    Tone::Idle,
                    Some(Watch {
                        tone: Tone::Busy,
                        busy_since: Some(since),
                        ..
                    }),
                ) = (tone, before)
                    && at.saturating_sub(since) >= min_busy
                {
                    push(
                        NoticeKind::Finished,
                        format!("{} finished", session.name),
                        format!("{} · worked {}", describe(session), duration((at - since) / 1000)),
                    );
                }
                if let (Some(Attention::Quiet), Some(since)) = (session.attention, session.quiet_since)
                    && settled.is_some_and(|seen| !seen.quiet)
                    && !slept
                {
                    let minutes = at.saturating_sub(since) / 60_000;
                    if session.status_inferred {
                        push(
                            NoticeKind::Quiet,
                            format!("{} may be waiting for you", session.name),
                            format!("{} · no activity for {minutes} min", describe(session)),
                        );
                    } else {
                        push(
                            NoticeKind::Quiet,
                            format!("{} has been quiet for {minutes} min", session.name),
                            describe(session),
                        );
                    }
                }
                if let Some(seen) = settled.filter(|_| !session.catching_up)
                    && session.error_streak >= prefs.error_streak
                    && seen.error_streak < prefs.error_streak
                {
                    push(
                        NoticeKind::Errors,
                        format!("{}: {} tool calls failed in a row", session.name, session.error_streak),
                        describe(session),
                    );
                }
                if cost_threshold > 0.0
                    && let Some(seen) = settled.filter(|_| !session.catching_up)
                    && seen.cost < cost_threshold
                    && cost >= cost_threshold
                {
                    let partial = if session.cost_partial { "≥" } else { "" };
                    push(
                        NoticeKind::Cost,
                        format!("{} passed est. {}", session.name, usd(cost_threshold)),
                        format!("{} · est. {partial}{} at API prices", describe(session), usd(cost)),
                    );
                }
            }
            // While it is read (again), the last complete numbers stay the ones to compare with.
            let (error_streak, cost) = match settled {
                Some(seen) if session.catching_up => (seen.error_streak, seen.cost),
                _ => (session.error_streak, cost),
            };
            next.insert(
                session.key.clone(),
                Watch {
                    tone,
                    busy_since,
                    error_streak,
                    cost,
                    settled: settled.is_some() || !session.catching_up,
                    quiet: session.attention == Some(Attention::Quiet),
                },
            );
        }
        self.sessions = Some(next);
        notices
    }

    /// Notices for budgets whose level rose since the last look. A new day or month starts again from `Ok`. While
    /// notifications are `muted` a rise is held back, not forgotten: the first look after that reports it.
    pub fn budgets(&mut self, lines: &[BudgetLine], muted: bool) -> Vec<Notice> {
        let mut next = HashMap::new();
        let mut notices = Vec::new();
        for line in lines {
            let id = (line.agent.clone(), line.period);
            // A budget seen for the first time (at start, or just set) is only recorded, like the first snapshot.
            let previous = self.budgets.as_ref().and_then(|seen| match seen.get(&id) {
                Some((key, level)) if *key == line.key => Some(*level),
                Some(_) => Some(Level::Ok),
                None => None,
            });
            if let Some(previous) = previous
                && line.level > previous
            {
                if muted {
                    next.insert(id, (line.key.clone(), previous));
                    continue;
                }
                let owner = line
                    .agent
                    .as_deref()
                    .map_or(String::new(), |id| format!("{} · ", crate::providers::label(id)));
                let name = period_name(line.period);
                notices.push(Notice {
                    kind: NoticeKind::Budget,
                    key: String::new(),
                    title: if line.level == Level::Crit {
                        format!("{owner}{name} budget is used up")
                    } else {
                        format!("{owner}{name} budget is at {}%", (line.ratio * 100.0).round())
                    },
                    body: format!("{} · estimate at API prices", line.text),
                });
            }
            next.insert(id, (line.key.clone(), line.level));
        }
        self.budgets = Some(next);
        notices
    }

    /// Notices for plan limits whose level rose since the last look, by the same rules as [`Watcher::budgets`]. A new
    /// window starts again from `Ok`.
    pub fn limits(&mut self, lines: &[LimitLine], muted: bool) -> Vec<Notice> {
        let mut next = HashMap::new();
        let mut notices = Vec::new();
        for line in lines {
            let id = (line.agent.clone(), line.id.clone(), line.slot);
            let seen = self.limits.as_ref().and_then(|seen| seen.get(&id)).copied();
            let fresh = seen.is_some_and(|(resets_at, _)| new_window(resets_at, line.resets_at, line.window_minutes));
            let previous = seen.map(|(_, level)| if fresh { Level::Ok } else { level });
            // Within one window the first reset time stays the one to compare with, so small steps do not add up.
            let resets_at = seen.and_then(|(resets_at, _)| resets_at).filter(|_| !fresh).or(line.resets_at);
            if let (Some(previous), Some(used)) = (previous, line.used_percent)
                && line.level > previous
            {
                if muted {
                    next.insert(id, (resets_at, previous));
                    continue;
                }
                let label = &line.label;
                let resets = line
                    .resets_at
                    .map_or(String::new(), |at| format!("Resets {} · ", local_day_time(at)));
                notices.push(Notice {
                    kind: NoticeKind::Limit,
                    key: String::new(),
                    title: if line.level == Level::Crit {
                        format!("{label} is used up")
                    } else {
                        format!("{label} is at {}%", used.round())
                    },
                    body: format!("{resets}as {} last reported", crate::providers::label(&line.agent)),
                });
            }
            next.insert(id, (resets_at, line.level));
        }
        self.limits = Some(next);
        notices
    }
}

/// The notices whose kind is switched on.
pub fn wanted(notices: Vec<Notice>, prefs: &NotifyPrefs) -> Vec<Notice> {
    notices
        .into_iter()
        .filter(|notice| match notice.kind {
            NoticeKind::Waiting => prefs.notify_waiting,
            NoticeKind::Finished => prefs.notify_finished,
            NoticeKind::Errors => prefs.notify_errors,
            NoticeKind::Cost => prefs.notify_cost,
            NoticeKind::Budget => prefs.notify_budget,
            NoticeKind::Quiet => prefs.notify_quiet,
            NoticeKind::Limit => prefs.notify_limit,
        })
        .collect()
}

/// Minutes since midnight of an `HH:MM` time.
pub fn minutes_of(time: &str) -> Option<u32> {
    let (hours, minutes) = time.split_once(':')?;
    if hours.len() != 2 || minutes.len() != 2 {
        return None;
    }
    let (hours, minutes): (u32, u32) = (hours.parse().ok()?, minutes.parse().ok()?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

/// Whether a time of day (minutes since local midnight) falls in the quiet hours, which may run past midnight.
pub fn in_quiet_hours(minutes: u32, from: &str, to: &str) -> bool {
    match (minutes_of(from), minutes_of(to)) {
        (Some(start), Some(end)) if start != end => {
            if start < end {
                (start..end).contains(&minutes)
            } else {
                minutes >= start || minutes < end
            }
        }
        _ => false,
    }
}

/// The local day (`2026-12-24`) and the minutes since local midnight of a Unix ms time, in the system's time zone.
pub fn local_clock(ms: u64) -> (String, u32) {
    use chrono::{TimeZone, Timelike};
    match chrono::Local.timestamp_millis_opt(ms as i64).single() {
        Some(at) => (at.format("%Y-%m-%d").to_string(), at.hour() * 60 + at.minute()),
        None => ("1970-01-01".into(), 0),
    }
}

/// "Tue 09:12" in the system's time zone.
fn local_day_time(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms as i64)
        .single()
        .map_or("later".into(), |at| at.format("%a %H:%M").to_string())
}

/// Whether notifications are held back right now: paused until `paused_until` (Unix ms), or in the quiet hours.
pub fn muted(prefs: &NotifyPrefs, now: u64, local_minutes: u32, paused_until: u64) -> bool {
    paused_until > now || (prefs.quiet_hours && in_quiet_hours(local_minutes, &prefs.quiet_from, &prefs.quiet_to))
}

fn usd(value: f64) -> String {
    let digits = if value < 1.0 { 3 } else { 2 };
    format!("${value:.digits$}")
}

fn duration(seconds: u64) -> String {
    let (days, hours, minutes, rest) = (seconds / 86_400, seconds % 86_400 / 3600, seconds % 3600 / 60, seconds % 60);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else if minutes > 0 {
        format!("{minutes}m {rest}s")
    } else {
        format!("{rest}s")
    }
}

/// `~` for the user's home folder at the start of a path.
fn short_path(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    for prefix in ["/users/", "/home/"] {
        if lower.starts_with(prefix)
            && let Some(end) = path[prefix.len()..].find('/')
        {
            return format!("~{}", &path[prefix.len() + end..]);
        }
    }
    let bytes = path.as_bytes();
    if bytes.len() > 9
        && bytes[1] == b':'
        && lower[2..].starts_with("\\users\\")
        && let Some(end) = path[9..].find('\\')
    {
        return format!("~{}", &path[9 + end..]);
    }
    path.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::{AgentLimit, LimitReport, LimitWindow};
    use crate::usage::{AgentSpend, Totals};

    fn session(key: &str, status: &str) -> Session {
        Session {
            key: key.into(),
            name: "alpha".into(),
            cwd: "C:\\Users\\me\\work\\alpha".into(),
            status: status.into(),
            ..Session::default()
        }
    }

    fn kinds(notices: &[Notice]) -> Vec<NoticeKind> {
        notices.iter().map(|notice| notice.kind).collect()
    }

    #[test]
    fn stays_quiet_on_the_first_snapshot_and_reports_changes_after() {
        let prefs = NotifyPrefs::default();
        let mut watcher = Watcher::new();
        assert!(
            watcher.sessions(&[session("claude:a", "waiting")], 0, &prefs).is_empty(),
            "already waiting at start"
        );
        assert!(watcher.sessions(&[session("claude:a", "busy")], 1000, &prefs).is_empty());
        let notices = watcher.sessions(&[session("claude:a", "waiting")], 2000, &prefs);
        assert_eq!(kinds(&notices), [NoticeKind::Waiting]);
        assert_eq!(notices[0].key, "claude:a");
        assert_eq!(notices[0].title, "alpha needs your input");
        assert_eq!(notices[0].body, "~\\work\\alpha");
    }

    #[test]
    fn reports_a_finished_turn_only_after_it_worked_long_enough() {
        let prefs = NotifyPrefs::default();
        let mut watcher = Watcher::new();
        watcher.sessions(&[session("k", "idle")], 0, &prefs);
        watcher.sessions(&[session("k", "busy")], 1000, &prefs);
        assert!(
            watcher.sessions(&[session("k", "idle")], 20_000, &prefs).is_empty(),
            "19 s is too short"
        );
        watcher.sessions(&[session("k", "busy")], 30_000, &prefs);
        // Waiting in between keeps the start of the turn.
        assert_eq!(
            kinds(&watcher.sessions(&[session("k", "waiting")], 40_000, &prefs)),
            [NoticeKind::Waiting]
        );
        watcher.sessions(&[session("k", "busy")], 50_000, &prefs);
        let notices = watcher.sessions(&[session("k", "idle")], 95_000, &prefs);
        assert_eq!(kinds(&notices), [NoticeKind::Finished]);
        assert_eq!(notices[0].body, "~\\work\\alpha · worked 1m 5s");
    }

    #[test]
    fn reports_failures_and_cost_once_when_they_cross_the_line() {
        let prefs = NotifyPrefs {
            notify_cost: true,
            cost_threshold: 5.0,
            ..NotifyPrefs::default()
        };
        let mut watcher = Watcher::new();
        let with = |streak: u32, cost: f64| Session {
            error_streak: streak,
            cost: Some(cost),
            ..session("k", "busy")
        };
        watcher.sessions(&[with(0, 1.0)], 0, &prefs);
        let notices = watcher.sessions(&[with(3, 6.0)], 1, &prefs);
        assert_eq!(kinds(&notices), [NoticeKind::Errors, NoticeKind::Cost]);
        assert_eq!(notices[1].title, "alpha passed est. $5.00");
        assert!(watcher.sessions(&[with(4, 7.0)], 2, &prefs).is_empty(), "once per crossing");

        let off = NotifyPrefs::default();
        let mut watcher = Watcher::new();
        watcher.sessions(&[with(0, 1.0)], 0, &off);
        assert_eq!(
            kinds(&watcher.sessions(&[with(0, 9.0)], 1, &off)),
            [],
            "cost notices are off by default"
        );
    }

    #[test]
    fn a_transcript_that_is_still_being_read_reports_no_failures_or_cost() {
        let prefs = NotifyPrefs {
            notify_cost: true,
            cost_threshold: 5.0,
            ..NotifyPrefs::default()
        };
        let with = |streak: u32, cost: f64, catching_up: bool| Session {
            error_streak: streak,
            cost: Some(cost),
            catching_up,
            ..session("k", "busy")
        };
        let mut watcher = Watcher::new();
        watcher.sessions(&[with(0, 1.0, true)], 0, &prefs);
        assert!(watcher.sessions(&[with(3, 6.0, true)], 1, &prefs).is_empty(), "read further");
        assert!(watcher.sessions(&[with(3, 9.0, false)], 2, &prefs).is_empty(), "read to the end");
        assert!(watcher.sessions(&[with(0, 9.5, false)], 3, &prefs).is_empty());
        assert_eq!(
            kinds(&watcher.sessions(&[with(3, 10.0, false)], 4, &prefs)),
            [NoticeKind::Errors],
            "a streak that happens now"
        );
        // The file is lost and read again from the start.
        assert!(watcher.sessions(&[with(0, 0.0, true)], 5, &prefs).is_empty());
        assert!(watcher.sessions(&[with(3, 10.0, false)], 6, &prefs).is_empty(), "nothing new");
        // Its recorded status is known all the same.
        let mut waiting = with(0, 0.0, true);
        waiting.status = "waiting".into();
        assert_eq!(kinds(&watcher.sessions(&[waiting], 7, &prefs)), [NoticeKind::Waiting]);

        // A tool without a recorded status: the status of half a file says nothing.
        let inferred = |status: &str, catching_up| Session {
            status_inferred: true,
            catching_up,
            ..session("k", status)
        };
        let mut watcher = Watcher::new();
        watcher.sessions(&[inferred("busy", true)], 0, &prefs);
        assert!(watcher.sessions(&[inferred("idle", false)], 90_000, &prefs).is_empty());
    }

    #[test]
    fn a_session_that_appears_with_old_failures_is_only_recorded() {
        let prefs = NotifyPrefs::default();
        let mut watcher = Watcher::new();
        watcher.sessions(&[], 0, &prefs);
        let failed = Session {
            error_streak: 5,
            ..session("k", "idle")
        };
        assert!(watcher.sessions(&[failed], 1, &prefs).is_empty());
    }

    #[test]
    fn a_budget_passed_in_quiet_hours_is_reported_when_they_end() {
        let prefs = NotifyPrefs {
            budget_monthly: 10.0,
            ..NotifyPrefs::default()
        };
        let lines = |spent: f64, day: &str| budget_lines(&overview(spent, spent, &[]), &prefs, day);
        let mut watcher = Watcher::new();
        assert!(watcher.budgets(&lines(1.0, "2026-12-24"), true).is_empty());
        assert!(watcher.budgets(&lines(11.0, "2026-12-24"), true).is_empty(), "held back");
        let notices = watcher.budgets(&lines(11.0, "2026-12-25"), false);
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].title, "This month's budget is used up");
        assert!(watcher.budgets(&lines(12.0, "2026-12-25"), false).is_empty(), "once");
    }

    #[test]
    fn keeps_only_the_kinds_that_are_switched_on() {
        let notice = |kind| Notice {
            kind,
            key: String::new(),
            title: String::new(),
            body: String::new(),
        };
        let all = vec![
            notice(NoticeKind::Waiting),
            notice(NoticeKind::Finished),
            notice(NoticeKind::Errors),
        ];
        let prefs = NotifyPrefs {
            notify_finished: false,
            ..NotifyPrefs::default()
        };
        assert_eq!(kinds(&wanted(all, &prefs)), [NoticeKind::Waiting]);
    }

    fn overview(today: f64, month: f64, agents: &[(&str, f64, f64)]) -> Overview {
        let totals = |cost: f64| Totals {
            cost: Some(cost),
            ..Totals::default()
        };
        Overview {
            today: totals(today),
            calendar_month: totals(month),
            agents: agents
                .iter()
                .map(|(agent, today, month)| AgentSpend {
                    agent: agent.to_string(),
                    today: totals(*today),
                    calendar_month: totals(*month),
                })
                .collect(),
            ..Overview::default()
        }
    }

    #[test]
    fn lists_the_budgets_that_are_set_with_their_levels() {
        let mut prefs = NotifyPrefs {
            budget_daily: 10.0,
            ..NotifyPrefs::default()
        };
        prefs
            .agent_budgets
            .insert("codex".into(), AgentBudget { daily: 0.0, monthly: 20.0 });
        let lines = budget_lines(&overview(8.0, 50.0, &[("codex", 1.0, 25.0)]), &prefs, "2026-12-24");
        assert_eq!(lines.len(), 2, "no monthly budget overall, no daily one for codex");
        assert_eq!(
            (lines[0].agent.as_deref(), lines[0].period, lines[0].level),
            (None, Period::Today, Level::Warn)
        );
        assert_eq!(lines[0].text, "Today's est. $8.00 of $10.00 budget (80%)");
        assert_eq!(
            (lines[1].agent.as_deref(), lines[1].key.as_str(), lines[1].level),
            (Some("codex"), "2026-12", Level::Crit)
        );
        assert_eq!(lines[1].text, "Codex CLI: This month's est. $25.00 of $20.00 budget (125%)");
        assert_eq!(worst_level(&lines), Level::Crit);

        let unused = budget_lines(&overview(0.0, 0.0, &[]), &prefs, "2026-12-24");
        assert_eq!(unused[1].spent, 0.0, "a tool without usage this month has spent nothing");
        assert_eq!(budget_level(5.0, 0.0, 75), Level::Ok);
    }

    #[test]
    fn reports_a_budget_when_its_level_rises_and_again_on_a_new_day() {
        let prefs = NotifyPrefs {
            budget_daily: 10.0,
            ..NotifyPrefs::default()
        };
        let mut watcher = Watcher::new();
        let look =
            |watcher: &mut Watcher, spent: f64, day: &str| watcher.budgets(&budget_lines(&overview(spent, spent, &[]), &prefs, day), false);
        assert!(
            look(&mut watcher, 9.0, "2026-12-24").is_empty(),
            "already at the warning level at start"
        );
        let notices = look(&mut watcher, 10.0, "2026-12-24");
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].title, "Today's budget is used up");
        assert!(look(&mut watcher, 11.0, "2026-12-24").is_empty());
        let next_day = look(&mut watcher, 8.0, "2026-12-25");
        assert_eq!(next_day[0].title, "Today's budget is at 80%");

        let mut added = prefs.clone();
        added.agent_budgets.insert("codex".into(), AgentBudget { daily: 1.0, monthly: 0.0 });
        let over = budget_lines(&overview(8.0, 8.0, &[("codex", 5.0, 5.0)]), &added, "2026-12-25");
        assert!(
            watcher.budgets(&over, false).is_empty(),
            "a budget set when it is already passed is not reported"
        );
    }

    #[test]
    fn checks_settings_and_rounds_money() {
        let mut prefs = NotifyPrefs {
            budget_daily: 1.234,
            ..NotifyPrefs::default()
        };
        prefs.agent_budgets.insert("codex".into(), AgentBudget { daily: 0.0, monthly: 0.0 });
        let checked = prefs.clone().checked(&["claude", "codex"]).unwrap();
        assert_eq!(checked.budget_daily, 1.23);
        assert!(checked.agent_budgets.is_empty(), "an empty budget is dropped");

        let bad = |patch: fn(&mut NotifyPrefs)| {
            let mut prefs = NotifyPrefs::default();
            patch(&mut prefs);
            prefs.checked(&["claude"]).is_err()
        };
        assert!(bad(|p| p.min_busy_sec = 7));
        assert!(bad(|p| p.error_streak = 4));
        assert!(bad(|p| p.budget_warn_percent = 80));
        assert!(bad(|p| p.quiet_from = "25:00".into()));
        assert!(bad(|p| p.budget_monthly = -1.0));
        assert!(bad(|p| p.cost_threshold = f64::NAN));
        assert!(bad(|p| {
            p.agent_budgets.insert("nope".into(), AgentBudget { daily: 1.0, monthly: 0.0 });
        }));
        let parsed: NotifyPrefs = serde_json::from_str(r#"{"notifyErrors":true}"#).unwrap();
        assert!(parsed.notify_errors && parsed.notify_waiting, "missing fields keep their defaults");
    }

    #[test]
    fn quiet_hours_may_run_past_midnight() {
        assert!(in_quiet_hours(23 * 60, "22:00", "08:00"));
        assert!(in_quiet_hours(7 * 60 + 59, "22:00", "08:00"));
        assert!(!in_quiet_hours(8 * 60, "22:00", "08:00"));
        assert!(in_quiet_hours(13 * 60, "12:00", "14:00"));
        assert!(!in_quiet_hours(13 * 60, "12:00", "12:00"), "the same time twice is no quiet hours");
        assert_eq!(minutes_of("7:00"), None);
        let prefs = NotifyPrefs {
            quiet_hours: true,
            ..NotifyPrefs::default()
        };
        assert!(muted(&prefs, 0, 23 * 60, 0));
        assert!(!muted(&prefs, 0, 12 * 60, 0));
        assert!(muted(&NotifyPrefs::default(), 10, 12 * 60, 11), "paused");
    }

    #[test]
    fn shortens_home_folders() {
        assert_eq!(short_path("/Users/me/work"), "~/work");
        assert_eq!(short_path("/home/me/work"), "~/work");
        assert_eq!(short_path("C:\\Users\\me\\work"), "~\\work");
        assert_eq!(short_path("D:\\work"), "D:\\work");
        assert_eq!(duration(3 * 3600 + 120), "3h 2m");
        assert_eq!(usd(0.5), "$0.500");
    }

    #[test]
    fn a_working_session_without_activity_is_quiet() {
        let limit = quiet_limit(5, true);
        assert_eq!(attention("busy", Some(1000), 1000 + limit, limit), Some(Attention::Quiet));
        assert_eq!(attention("busy", Some(1001), 1000 + limit, limit), None);
        assert_eq!(attention("busy", None, u64::MAX, limit), None, "nothing to measure from");
        assert_eq!(attention("idle", Some(0), u64::MAX, limit), None);
        assert_eq!(attention("ended", Some(0), u64::MAX, limit), None);
        assert_eq!(attention("waiting", None, 0, limit), Some(Attention::Input));
        assert_eq!(quiet_limit(2, true), 2 * 60_000);
        assert_eq!(quiet_limit(2, false), 10 * 60_000, "a CLI that says when it waits gets more time");
        assert_eq!(quiet_limit(20, false), 20 * 60_000);
    }

    #[test]
    fn reports_a_session_that_went_quiet_once_until_it_moves_again() {
        let prefs = NotifyPrefs::default();
        let with = |since: Option<u64>| Session {
            attention: since.map(|_| Attention::Quiet),
            quiet_since: since,
            status_inferred: true,
            ..session("k", "busy")
        };
        let minute = 60_000;
        let mut watcher = Watcher::new();
        assert!(
            watcher.sessions(&[with(Some(0))], 5 * minute, &prefs).is_empty(),
            "already quiet at start"
        );
        watcher.sessions(&[with(None)], 5 * minute + 1000, &prefs);
        let notices = watcher.sessions(&[with(Some(minute))], 6 * minute, &prefs);
        assert_eq!(kinds(&notices), [NoticeKind::Quiet]);
        assert_eq!(notices[0].title, "alpha may be waiting for you");
        assert_eq!(notices[0].body, "~\\work\\alpha · no activity for 5 min");
        assert!(
            watcher.sessions(&[with(Some(minute))], 6 * minute + 1000, &prefs).is_empty(),
            "once"
        );
        watcher.sessions(&[with(None)], 6 * minute + 2000, &prefs);
        assert!(
            watcher.sessions(&[with(Some(minute))], 20 * minute, &prefs).is_empty(),
            "the computer slept between the two looks"
        );
        watcher.sessions(&[with(None)], 20 * minute + 1000, &prefs);
        let recorded = Session {
            status_inferred: false,
            ..with(Some(10 * minute))
        };
        let notices = watcher.sessions(&[recorded], 20 * minute + 2000, &prefs);
        assert_eq!(notices[0].title, "alpha has been quiet for 10 min");
        let off = NotifyPrefs {
            notify_quiet: false,
            ..NotifyPrefs::default()
        };
        assert!(wanted(notices, &off).is_empty());
    }

    #[test]
    fn a_quiet_session_found_while_it_is_read_is_only_recorded() {
        let prefs = NotifyPrefs::default();
        let mut watcher = Watcher::new();
        let reading = Session {
            catching_up: true,
            ..session("k", "busy")
        };
        watcher.sessions(&[reading], 1000, &prefs);
        let quiet = Session {
            attention: Some(Attention::Quiet),
            quiet_since: Some(0),
            ..session("k", "busy")
        };
        assert!(watcher.sessions(&[quiet], 2000, &prefs).is_empty());
    }

    const HOUR: u64 = 3_600_000;
    const WEEK_MINUTES: u32 = 10_080;

    fn report(used: f64, resets_at: u64) -> AgentLimit {
        AgentLimit {
            agent: "codex".into(),
            report: LimitReport {
                id: "codex".into(),
                name: None,
                at: HOUR,
                primary: Some(LimitWindow {
                    used_percent: used,
                    window_minutes: Some(WEEK_MINUTES),
                    resets_at: Some(resets_at),
                }),
                secondary: None,
                reached: false,
            },
        }
    }

    #[test]
    fn lists_the_limits_a_cli_reported() {
        let prefs = NotifyPrefs::default();
        let line = &limit_lines(&[report(43.4, 50 * HOUR)], &prefs, 2 * HOUR)[0];
        assert_eq!(
            (line.window.as_str(), line.used_percent, line.level),
            ("weekly", Some(43.4), Level::Ok)
        );
        assert_eq!(line.text, "Codex CLI weekly limit: 43% used");
        assert_eq!((line.reported_at, line.resets_at), (HOUR, Some(50 * HOUR)));

        assert_eq!(limit_lines(&[report(75.0, 50 * HOUR)], &prefs, 2 * HOUR)[0].level, Level::Warn);
        assert_eq!(limit_lines(&[report(120.0, 50 * HOUR)], &prefs, 2 * HOUR)[0].level, Level::Crit);
        let mut reached = report(99.0, 50 * HOUR);
        reached.report.reached = true;
        assert_eq!(limit_lines(&[reached.clone()], &prefs, 2 * HOUR)[0].level, Level::Crit);

        let over = &limit_lines(&[reached], &prefs, 50 * HOUR)[0];
        assert_eq!(
            (over.used_percent, over.level),
            (None, Level::Ok),
            "reset, and nothing newer is known"
        );
        assert_eq!(over.text, "Codex CLI weekly limit: reset since the last report");
        assert!(
            limit_lines(&[report(99.0, 50 * HOUR)], &prefs, 50 * HOUR + LIMIT_KEPT_MS + 1).is_empty(),
            "a tool that is not used any more"
        );

        let mut other = report(1.0, 50 * HOUR);
        other.report.id = "extra".into();
        assert_eq!(
            limit_lines(&[other.clone()], &prefs, 2 * HOUR)[0].text,
            "Codex CLI (extra) weekly limit: 1% used"
        );
        other.report.name = Some("Extra pool".into());
        assert_eq!(
            limit_lines(&[other], &prefs, 2 * HOUR)[0].text,
            "Codex CLI (Extra pool) weekly limit: 1% used"
        );
    }

    #[test]
    fn a_window_without_a_reset_time_runs_out_by_its_length() {
        let mut limit = report(60.0, 0);
        limit.report.primary = Some(LimitWindow {
            used_percent: 60.0,
            window_minutes: Some(300),
            resets_at: None,
        });
        let prefs = NotifyPrefs::default();
        assert_eq!(limit_lines(&[limit.clone()], &prefs, 5 * HOUR)[0].used_percent, Some(60.0));
        assert_eq!(limit_lines(&[limit], &prefs, 6 * HOUR)[0].used_percent, None);
    }

    #[test]
    fn names_limit_windows() {
        assert_eq!(window_name(Some(300)), "5-hour");
        assert_eq!(window_name(Some(WEEK_MINUTES)), "weekly");
        assert_eq!(window_name(Some(1440)), "daily");
        assert_eq!(window_name(Some(4320)), "3-day");
        assert_eq!(window_name(Some(90)), "90-minute");
        assert_eq!(window_name(None), "usage");
    }

    #[test]
    fn reports_a_limit_when_its_level_rises_and_again_in_a_new_window() {
        let prefs = NotifyPrefs::default();
        let mut watcher = Watcher::new();
        let look = |watcher: &mut Watcher, used: f64, resets_at: u64, muted: bool| {
            watcher.limits(&limit_lines(&[report(used, resets_at)], &prefs, 2 * HOUR), muted)
        };
        assert!(look(&mut watcher, 80.0, 50 * HOUR, false).is_empty(), "already passed at start");
        assert!(
            look(&mut watcher, 81.0, 50 * HOUR + 9000, false).is_empty(),
            "the reset time wobbles by seconds between reports"
        );
        assert!(look(&mut watcher, 100.0, 50 * HOUR, true).is_empty(), "held back");
        let notices = look(&mut watcher, 100.0, 50 * HOUR, false);
        assert_eq!(kinds(&notices), [NoticeKind::Limit]);
        assert_eq!(notices[0].title, "Codex CLI weekly limit is used up");
        assert!(notices[0].body.starts_with("Resets "), "{}", notices[0].body);
        assert!(notices[0].body.ends_with(" · as Codex CLI last reported"), "{}", notices[0].body);
        assert!(look(&mut watcher, 100.0, 50 * HOUR, false).is_empty(), "once");
        assert!(look(&mut watcher, 2.0, 218 * HOUR, false).is_empty(), "a new window");
        assert_eq!(
            look(&mut watcher, 76.0, 218 * HOUR, false)[0].title,
            "Codex CLI weekly limit is at 76%"
        );
        assert_eq!(
            look(&mut watcher, 90.0, 386 * HOUR, false)[0].title,
            "Codex CLI weekly limit is at 90%",
            "the next window is as high when it is first seen"
        );
    }

    #[test]
    fn settings_from_before_quiet_sessions_get_the_defaults() {
        let prefs: NotifyPrefs = serde_json::from_str(r#"{"notifyWaiting":false}"#).unwrap();
        assert!(prefs.notify_quiet && prefs.notify_limit && prefs.quiet_minutes == 5);
        let odd = NotifyPrefs {
            quiet_minutes: 7,
            ..NotifyPrefs::default()
        };
        assert!(odd.checked(&[]).is_err());
    }
}
