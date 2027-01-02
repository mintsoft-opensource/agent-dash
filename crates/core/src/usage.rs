//! Usage index over every transcript: incremental, cached outside the Claude Code folder.
//!
//! Usage is bucketed by (15-minute UTC slot, session, cwd, model, source), so local days, hours and weeks can be built for any
//! time zone afterwards. A message is counted once: Claude Code writes one record per content block and repeats the usage on
//! each (always contiguously), so the last copy wins; a message another file already reported (a forked subagent repeats its
//! parent's) stays with the file that reported it first. Costs are estimates at API prices.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use chrono::{Datelike, NaiveDate, Offset, TimeZone};
use memchr::memmem;
use serde::{Deserialize, Serialize};

use crate::limits::{AgentLimit, LimitReport, keep_latest};
use crate::pricing::{Usage, base_model, cost_usd, price_row};
use crate::providers::claude::RawUsage;
use crate::providers::{Archived, Provider, Reader};
use crate::transcript::{Stats, lenient, parse_timestamp};

/// Bump when the cache layout or the meaning of its contents changes: an older cache is then dropped and rebuilt.
const VERSION: u32 = 2;
const SLOT_MS: u64 = 15 * 60 * 1000;
const HOUR_MS: u64 = 60 * 60 * 1000;
const DAY_MS: u64 = 24 * HOUR_MS;
const BLOCK_MS: u64 = 5 * HOUR_MS;
/// `NaiveDate::num_days_from_ce` of 1970-01-01.
const EPOCH_CE: i32 = 719_163;
/// Longest range a report or export accepts, in days.
const MAX_RANGE: i32 = 36_600;
const TOP_SESSIONS: usize = 20;
/// Sessions of other tools read again for a cache without plan limits.
const REREAD: usize = 5;
/// Bytes `update` reads per call of `ingest`.
const CHUNK: u64 = 64 << 20;
const SOURCE: &str = "claude";
const UNKNOWN: &str = "(unknown)";
/// Subagent type Claude Code uses when an `Agent` call names none.
const DEFAULT_AGENT: &str = "general-purpose";

/// A moment on the local clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    /// Days since 1970-01-01 in local time.
    pub day: i32,
    /// 0 = Monday.
    pub weekday: u8,
    pub hour: u8,
}

impl LocalTime {
    /// From milliseconds since 1970-01-01 00:00 of the local clock (UTC milliseconds plus the zone's offset).
    pub fn from_local_ms(ms: i64) -> LocalTime {
        let day_ms = DAY_MS as i64;
        let day = ms.div_euclid(day_ms);
        LocalTime {
            day: day as i32,
            // 1970-01-01 was a Thursday.
            weekday: (day + 3).rem_euclid(7) as u8,
            hour: (ms.rem_euclid(day_ms) / HOUR_MS as i64) as u8,
        }
    }
}

/// The local time of a UTC millisecond timestamp, in the system's time zone.
pub fn local_time(ms: u64) -> LocalTime {
    let ms = ms as i64;
    let offset = chrono::Local
        .timestamp_millis_opt(ms)
        .earliest()
        .map_or(0, |at| at.offset().fix().local_minus_utc());
    LocalTime::from_local_ms(ms + i64::from(offset) * 1000)
}

/// The UTC millisecond timestamp at which the day of `ms` began on a clock `offset_secs` ahead of UTC.
pub fn day_start(ms: u64, offset_secs: i32) -> u64 {
    let offset = i64::from(offset_secs) * 1000;
    let local = ms as i64 + offset;
    (local - local.rem_euclid(DAY_MS as i64) - offset).max(0) as u64
}

/// When the local day of `ms` began, in the system's time zone.
pub fn local_day_start(ms: u64) -> u64 {
    day_start_in(&chrono::Local, ms)
}

/// Midnight has the offset that held at midnight, which is not the one of `ms` on the day the clocks change.
fn day_start_in<Tz: TimeZone>(zone: &Tz, ms: u64) -> u64 {
    let Some(at) = zone.timestamp_millis_opt(ms as i64).earliest() else {
        return day_start(ms, 0);
    };
    let midnight = at.date_naive().and_time(chrono::NaiveTime::MIN);
    match zone.from_local_datetime(&midnight).earliest() {
        Some(start) => start.timestamp_millis().max(0) as u64,
        // The clocks jump over midnight itself.
        None => day_start(ms, at.offset().fix().local_minus_utc()),
    }
}

/// Turns a UTC millisecond timestamp into local time. The app passes [`local_time`]; tests pass a fixed offset.
pub type Zone<'a> = &'a dyn Fn(u64) -> LocalTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolKind {
    Skill,
    Agent,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grouping {
    #[default]
    Day,
    Week,
    Month,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Csv,
    Json,
}

/// Local days, inclusive, as `YYYY-MM-DD`, and optional filters. A filter holds a name as the report shows it: the
/// agent id (`claude`, `codex`, …), the project's cwd, or the model id, with `(unknown)` for a missing cwd or model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    pub from: String,
    pub to: String,
    pub group: Grouping,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub usage: Usage,
    pub cost: Option<f64>,
    /// Some usage came from a model without a known price.
    pub cost_partial: bool,
    pub messages: u64,
}

/// A 5-hour usage block.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub start: u64,
    pub end: u64,
    pub last_at: u64,
    pub usage: Usage,
    pub cost: Option<f64>,
    pub cost_partial: bool,
    pub burn_per_hour: Option<f64>,
    pub projected: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub today: Totals,
    /// The last 7 local days, today included.
    pub week: Totals,
    /// The last 30 local days, today included.
    pub month: Totals,
    /// Month to date.
    pub calendar_month: Totals,
    /// The current 5-hour block of every agent CLI that has one, most expensive first.
    pub blocks: Vec<AgentBlock>,
    /// The estimated cost per hour of `blocks` together.
    pub burn_per_hour: Option<f64>,
    pub first_at: Option<u64>,
    pub files: usize,
    pub messages: u64,
    /// Today and month to date of every agent CLI with usage this month, most expensive first: what a budget for one
    /// tool is checked against.
    pub agents: Vec<AgentSpend>,
    /// The latest plan limits the tools reported. The page gets them measured, from `notify::limit_lines`.
    #[serde(skip)]
    pub limits: Vec<AgentLimit>,
}

/// The 5-hour block of one agent CLI: plans count each tool on its own.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentBlock {
    pub agent: String,
    #[serde(flatten)]
    pub block: Block,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSpend {
    pub agent: String,
    pub today: Totals,
    pub calendar_month: Totals,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Period {
    /// `2026-12-05`, `2026-W49` (ISO week) or `2026-12`.
    pub label: String,
    /// First and last local day of the period inside the range.
    pub start: i32,
    pub end: i32,
    pub usage: Usage,
    pub cost: Option<f64>,
    pub cost_partial: bool,
    pub messages: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub name: String,
    pub usage: Usage,
    pub cost: Option<f64>,
    pub cost_partial: bool,
    pub messages: u64,
    pub last_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUse {
    /// The agent CLI the session belongs to (`claude`, `codex`, …).
    pub agent: String,
    pub session_id: String,
    /// The command that continues the session, for tools that have one.
    pub resume_command: Option<String>,
    /// The cwd of the session's latest message.
    pub project: String,
    pub usage: Usage,
    pub cost: Option<f64>,
    pub cost_partial: bool,
    pub messages: u64,
    pub first_at: u64,
    pub last_at: u64,
}

/// Indexed `[weekday 0 = Monday][local hour]`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Heatmap {
    pub cost: [[f64; 24]; 7],
    pub tokens: [[u64; 24]; 7],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub from: String,
    pub to: String,
    pub group: Grouping,
    pub total: Totals,
    pub series: Vec<Period>,
    /// By cwd.
    pub projects: Vec<Group>,
    pub models: Vec<Group>,
    /// By agent CLI.
    pub sources: Vec<Group>,
    /// The most expensive sessions, at most [`TOP_SESSIONS`].
    pub sessions: Vec<SessionUse>,
    /// Every session in the range, before `sessions` was cut.
    pub session_count: usize,
    pub heatmap: Heatmap,
    /// The same filters over the days just before the range, as many as it has.
    pub previous: Comparison,
}

/// The range before a report's, for "12% more than the 7 days before".
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub from: String,
    pub to: String,
    pub total: Totals,
    /// The range's cost over the previous one's, minus 1: 0.12 is 12% more. `None` when either cost is unknown or the
    /// previous one is 0, since a share of nothing means nothing.
    pub cost_change: Option<f64>,
    /// The same for all tokens.
    pub token_change: Option<f64>,
}

/// `now / before - 1`, or `None` when there is nothing to compare with.
fn change(now: Option<f64>, before: Option<f64>) -> Option<f64> {
    match (now, before) {
        (Some(now), Some(before)) if before > 0.0 && now.is_finite() && before.is_finite() => Some(now / before - 1.0),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolUses {
    pub kind: ToolKind,
    pub name: String,
    /// Calls by the model and commands typed by the user.
    pub count: u32,
    /// How many of `count` the user typed as a slash command.
    pub typed: u32,
    pub last_used: u64,
}

/// A transcript with bytes the index has not read yet.
#[derive(Debug, Clone)]
pub struct Pending {
    /// Bytes left to read.
    pub bytes: u64,
    path: PathBuf,
    key: String,
    session: String,
    /// Set for a session of another tool: the provider's place in the index and the session's file.
    foreign: Option<(usize, Archived)>,
}

/// A session file of another tool, open and ready to be read without holding the index. See [`UsageIndex::reader`].
pub struct ForeignRead(Option<Box<dyn Reader>>);

impl ForeignRead {
    /// Reads the file from start to end; `None` when it cannot be read.
    pub fn read(self) -> Option<Stats> {
        let mut stats = Stats::default();
        self.0?.refresh(u64::MAX, &mut stats).ok()?;
        Some(stats)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ingested {
    pub bytes: u64,
    /// The file is read up to its end (a partial last line stays for later).
    pub done: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    slot: u32,
    session: u32,
    cwd: u32,
    model: u32,
    source: u32,
}

impl Key {
    fn at(&self) -> u64 {
        u64::from(self.slot) * SLOT_MS
    }

    fn to_disk(self) -> [u32; 5] {
        [self.slot, self.session, self.cwd, self.model, self.source]
    }

    fn from_disk([slot, session, cwd, model, source]: [u32; 5]) -> Key {
        Key {
            slot,
            session,
            cwd,
            model,
            source,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Cell {
    usage: Usage,
    messages: u32,
    first: u64,
    last: u64,
}

/// The message a file reported last, so a later copy of it (possibly read in the next call) replaces its usage.
#[derive(Debug, Clone, Copy)]
struct Last {
    id: u64,
    key: Key,
    usage: Usage,
}

#[derive(Debug, Clone, Default)]
struct FileState {
    /// End of the last complete line read.
    offset: u64,
    /// File size when it was last read to its end.
    size: u64,
    last: Option<Last>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ToolKey {
    kind: ToolKind,
    name: u32,
    slot: u32,
}

#[derive(Debug, Clone, Copy, Default)]
struct ToolCell {
    count: u32,
    last: u64,
}

#[derive(Default)]
struct Strings {
    list: Vec<String>,
    ids: HashMap<String, u32>,
}

impl Strings {
    fn from_list(list: Vec<String>) -> Strings {
        let ids = list.iter().enumerate().map(|(id, text)| (text.clone(), id as u32)).collect();
        Strings { list, ids }
    }

    fn id(&mut self, text: &str) -> u32 {
        if let Some(id) = self.ids.get(text) {
            return *id;
        }
        let id = self.list.len() as u32;
        self.list.push(text.to_string());
        self.ids.insert(text.to_string(), id);
        id
    }

    fn get(&self, id: u32) -> &str {
        self.list.get(id as usize).map_or("", String::as_str)
    }
}

fn usage_to_disk(usage: &Usage) -> [u64; 5] {
    [
        usage.input,
        usage.output,
        usage.cache_read,
        usage.cache_write_5m,
        usage.cache_write_1h,
    ]
}

fn usage_from_disk([input, output, cache_read, cache_write_5m, cache_write_1h]: [u64; 5]) -> Usage {
    Usage {
        input,
        output,
        cache_read,
        cache_write_5m,
        cache_write_1h,
    }
}

#[derive(Serialize, Deserialize)]
struct Disk {
    version: u32,
    root: String,
    strings: Vec<String>,
    files: Vec<DiskFile>,
    cells: Vec<DiskCell>,
    tools: Vec<DiskTool>,
    seen: Vec<u64>,
    #[serde(default)]
    foreign: Vec<DiskForeign>,
    /// Plan limits by source; missing in a cache written before they were read.
    #[serde(default)]
    limits: Option<HashMap<String, Vec<LimitReport>>>,
}

/// A session of another tool: `<source>:<session id>`, the size and time of its file when it was read, its cells.
#[derive(Serialize, Deserialize)]
struct DiskForeign(String, u64, u64, Vec<DiskCell>);

/// What one session file of another tool added. Such a file is read as a whole whenever it changed, and what it
/// said before is replaced; a file that is gone keeps what it said.
#[derive(Debug, Clone, Default)]
struct Foreign {
    size: u64,
    modified: u64,
    cells: Vec<(Key, Cell)>,
}

#[derive(Serialize, Deserialize)]
struct DiskFile {
    path: String,
    offset: u64,
    size: u64,
    last: Option<(u64, [u32; 5], [u64; 5])>,
}

/// Key, usage, messages, first and last activity.
#[derive(Serialize, Deserialize)]
struct DiskCell([u32; 5], [u64; 5], u32, u64, u64);

/// Kind, name, slot, count, last use.
#[derive(Serialize, Deserialize)]
struct DiskTool(ToolKind, u32, u32, u32, u64);

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    cwd: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    usage: Option<RawUsage>,
}

/// A line of `history.jsonl`: one prompt as the user typed it.
#[derive(Deserialize)]
struct PromptLine {
    #[serde(default, deserialize_with = "lenient")]
    display: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    timestamp: Option<u64>,
}

/// The name in a prompt that is a slash command: `deploy` of `/deploy now`. A path like `/home/me` is none.
fn slash_command(prompt: &str) -> Option<&str> {
    let name = prompt.trim_start().strip_prefix('/')?.split_whitespace().next()?;
    let typed_right_after = prompt.trim_start()[1..].starts_with(name);
    (typed_right_after && !name.contains(['/', '\\'])).then_some(name)
}

/// Slash commands in the prompt history from `since` to `now`: how often and when last. It holds built-in commands too;
/// the caller matches names against what is installed. Transcripts are no source for these: a skill started this way
/// leaves no `Skill` call there.
fn typed_commands(history: &[u8], since: u64, now: u64) -> HashMap<String, ToolCell> {
    let mut typed: HashMap<String, ToolCell> = HashMap::new();
    for raw in history.split(|&byte| byte == b'\n') {
        if !raw.contains(&b'/') {
            continue;
        }
        let Ok(line) = serde_json::from_slice::<PromptLine>(raw) else {
            continue;
        };
        let (Some(prompt), Some(at)) = (line.display, line.timestamp) else {
            continue;
        };
        if !(since..=now).contains(&at) {
            continue;
        }
        if let Some(name) = slash_command(&prompt) {
            let cell = typed.entry(name.to_string()).or_default();
            cell.count += 1;
            cell.last = cell.last.max(at);
        }
    }
    typed
}

#[derive(Deserialize)]
struct ToolLine {
    message: Option<ToolMessage>,
}

#[derive(Deserialize)]
struct ToolMessage {
    #[serde(default, deserialize_with = "lenient")]
    content: Option<Vec<ToolBlock>>,
}

#[derive(Deserialize)]
struct ToolBlock {
    #[serde(rename = "type", default, deserialize_with = "lenient")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    name: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    input: Option<ToolInput>,
}

#[derive(Default, Deserialize)]
struct ToolInput {
    #[serde(default, deserialize_with = "lenient")]
    skill: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    subagent_type: Option<String>,
}

/// FNV-1a: stable across builds, so message-id hashes can be persisted.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Usage, message count and activity span of a set of cells, kept per model so it can be priced.
#[derive(Default)]
struct Acc {
    by_model: HashMap<u32, Usage>,
    messages: u64,
    first: Option<u64>,
    last: Option<u64>,
}

impl Acc {
    fn add(&mut self, key: &Key, cell: &Cell) {
        self.by_model.entry(key.model).or_default().add(&cell.usage);
        self.messages += u64::from(cell.messages);
        self.first = Some(self.first.map_or(cell.first, |first| first.min(cell.first)));
        self.last = Some(self.last.map_or(cell.last, |last| last.max(cell.last)));
    }

    fn priced(&self, strings: &Strings) -> (Usage, Option<f64>, bool) {
        let (mut usage, mut cost, mut partial) = (Usage::default(), None, false);
        for (model, part) in &self.by_model {
            usage.add(part);
            match cost_usd(strings.get(*model), part) {
                Some(value) => *cost.get_or_insert(0.0) += value,
                None => partial |= !part.is_empty(),
            }
        }
        (usage, cost, partial)
    }

    fn totals(&self, strings: &Strings) -> Totals {
        let (usage, cost, cost_partial) = self.priced(strings);
        Totals {
            usage,
            cost,
            cost_partial,
            messages: self.messages,
        }
    }

    fn group(&self, name: String, strings: &Strings) -> Group {
        let (usage, cost, cost_partial) = self.priced(strings);
        Group {
            name,
            usage,
            cost,
            cost_partial,
            messages: self.messages,
            last_at: self.last,
        }
    }
}

/// Most expensive first, then most tokens.
fn by_cost(a: (Option<f64>, &Usage), b: (Option<f64>, &Usage)) -> std::cmp::Ordering {
    b.0.unwrap_or(-1.0)
        .total_cmp(&a.0.unwrap_or(-1.0))
        .then(b.1.total().cmp(&a.1.total()))
}

fn date_of(day: i32) -> NaiveDate {
    NaiveDate::from_num_days_from_ce_opt(day + EPOCH_CE).unwrap_or_default()
}

fn day_of(date: NaiveDate) -> i32 {
    date.num_days_from_ce() - EPOCH_CE
}

fn parse_day(text: &str) -> Result<i32, String> {
    let date = NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| format!("Invalid date: {text}"))?;
    if !(1970..=9999).contains(&date.year()) {
        return Err(format!("Date out of range: {text}"));
    }
    Ok(day_of(date))
}

fn range(query: &Query) -> Result<(i32, i32), String> {
    let (from, to) = (parse_day(&query.from)?, parse_day(&query.to)?);
    if from > to {
        return Err(format!("{} is after {}", query.from, query.to));
    }
    if to - from > MAX_RANGE {
        return Err("The range is too long".into());
    }
    Ok((from, to))
}

/// Label, first and last day of every period overlapping `from..=to`, clipped to the range.
fn periods(from: i32, to: i32, group: Grouping) -> Vec<(String, i32, i32)> {
    let mut out = Vec::new();
    let mut day = from;
    while day <= to {
        let date = date_of(day);
        let (label, next) = match group {
            Grouping::Day => (date.format("%Y-%m-%d").to_string(), day + 1),
            Grouping::Week => {
                let week = date.iso_week();
                let monday = day - date.weekday().num_days_from_monday() as i32;
                (format!("{:04}-W{:02}", week.year(), week.week()), monday + 7)
            }
            Grouping::Month => {
                let (year, month) = if date.month() == 12 {
                    (date.year() + 1, 1)
                } else {
                    (date.year(), date.month() + 1)
                };
                let next = NaiveDate::from_ymd_opt(year, month, 1).map_or(to + 1, day_of);
                (format!("{:04}-{:02}", date.year(), date.month()), next)
            }
        };
        out.push((label, day, (next - 1).min(to)));
        day = next;
    }
    out
}

/// A text column of the CSV export. A spreadsheet runs a cell that starts with `=`, `+`, `-`, `@`, a tab or a
/// carriage return as a formula, and a folder or a model can be called anything, so such a text gets a `'` in front
/// (the sheet then shows it as text). The number columns are written by the export itself and do not come through
/// here.
fn csv_field(text: &str) -> String {
    let text = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{text}")
    } else {
        text.to_string()
    };
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    }
}

/// `path` with its longest existing ancestor resolved (links, `..`, letter case), so two spellings compare equal.
fn resolved(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut base = path.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = base.canonicalize() {
            return rest.iter().rev().fold(real, |acc, part| acc.join(part));
        }
        match (base.parent(), base.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                base = parent;
            }
            _ => return path.clone(),
        }
    }
}

fn is_inside(path: &Path, dir: &Path) -> bool {
    let (path, dir) = (resolved(path), resolved(dir));
    if cfg!(windows) {
        let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
        lower(&path).starts_with(lower(&dir))
    } else {
        path.starts_with(dir)
    }
}

/// Name, path and whether it is a directory, of every entry of `dir`.
fn entries(dir: &Path) -> Vec<(String, PathBuf, bool)> {
    let Ok(read) = fs::read_dir(dir) else { return Vec::new() };
    read.flatten()
        .filter_map(|entry| {
            Some((
                entry.file_name().into_string().ok()?,
                entry.path(),
                entry.file_type().ok()?.is_dir(),
            ))
        })
        .collect()
}

/// Writes an exported report to a path the user picked.
pub fn write_export(path: &Path, text: &str) -> io::Result<()> {
    fs::write(path, text)
}

/// Incremental usage index over every transcript under `<config>/projects`, and over the session files of the other
/// agent CLIs the index was opened with.
pub struct UsageIndex {
    root: PathBuf,
    cache: PathBuf,
    /// The other tools, besides Claude Code.
    providers: Vec<Box<dyn Provider>>,
    /// Sources switched off in the settings: neither read nor reported.
    hidden: HashSet<String>,
    /// By `<source>:<session id>`.
    foreign: HashMap<String, Foreign>,
    strings: Strings,
    cells: HashMap<Key, Cell>,
    tools: HashMap<ToolKey, ToolCell>,
    /// Hashes of every message id counted so far.
    seen: HashSet<u64>,
    /// Keyed by the path below `<config>/projects`, with `/` separators.
    files: HashMap<String, FileState>,
    /// The latest plan limits by source, whatever session they were read from.
    limits: HashMap<String, Vec<LimitReport>>,
    dirty: bool,
}

impl UsageIndex {
    /// Opens the index of Claude Code alone, cached at `cache`, which must lie outside `config_dir`. A missing, corrupt
    /// or older cache starts empty.
    pub fn open(config_dir: &Path, cache: PathBuf) -> Result<UsageIndex, String> {
        UsageIndex::open_with(config_dir, cache, Vec::new())
    }

    /// Like [`UsageIndex::open`], and also indexes the sessions of `providers`.
    pub fn open_with(config_dir: &Path, cache: PathBuf, providers: Vec<Box<dyn Provider>>) -> Result<UsageIndex, String> {
        if is_inside(&cache, config_dir) {
            return Err(format!("The usage cache must not be inside {}", config_dir.display()));
        }
        let mut index = UsageIndex {
            root: config_dir.to_path_buf(),
            cache,
            providers,
            hidden: HashSet::new(),
            foreign: HashMap::new(),
            strings: Strings::default(),
            cells: HashMap::new(),
            tools: HashMap::new(),
            seen: HashSet::new(),
            files: HashMap::new(),
            limits: HashMap::new(),
            dirty: false,
        };
        if let Some(disk) = fs::read(&index.cache)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Disk>(&bytes).ok())
        {
            index.load(disk);
        }
        Ok(index)
    }

    pub fn cache_path(&self) -> &Path {
        &self.cache
    }

    /// Indexed files.
    pub fn files(&self) -> usize {
        self.files.len() + self.foreign.len()
    }

    /// Indexed files of the sources that are switched on: the number the overview shows.
    fn shown_files(&self) -> usize {
        let claude = if self.hidden.contains(SOURCE) { 0 } else { self.files.len() };
        let shown = |key: &&String| key.split_once(':').is_none_or(|(source, _)| !self.hidden.contains(source));
        claude + self.foreign.keys().filter(shown).count()
    }

    /// Switches sources off by id (`claude`, `codex`, …): their files are not read and their usage is not reported.
    /// What was indexed before stays in the cache, so switching a source on again costs nothing.
    pub fn set_hidden(&mut self, ids: impl IntoIterator<Item = String>) {
        self.hidden = ids.into_iter().collect();
    }

    /// The command that continues a session of `source`.
    fn resume_command(&self, source: &str, session_id: &str) -> Option<String> {
        if source == SOURCE {
            return Some(format!("claude --resume {session_id}"));
        }
        self.providers
            .iter()
            .find(|provider| provider.id() == source)?
            .resume_command(session_id)
    }

    /// Every bucket of usage that is reported: Claude Code's and the other tools', without the hidden sources.
    fn each(&self) -> impl Iterator<Item = (&Key, &Cell)> {
        let hidden: HashSet<u32> = self
            .hidden
            .iter()
            .filter_map(|source| self.strings.ids.get(source).copied())
            .collect();
        let foreign = self
            .foreign
            .values()
            .flat_map(|file| file.cells.iter().map(|(key, cell)| (key, cell)));
        self.cells
            .iter()
            .chain(foreign)
            .filter(move |(key, _)| !hidden.contains(&key.source))
    }

    fn reset(&mut self) {
        self.strings = Strings::default();
        self.foreign.clear();
        self.cells.clear();
        self.tools.clear();
        self.seen.clear();
        self.files.clear();
        self.limits.clear();
    }

    fn load(&mut self, disk: Disk) {
        let known = |id: u32| (id as usize) < disk.strings.len();
        let valid = disk.version == VERSION
            && disk.root == self.root.to_string_lossy()
            && disk.cells.iter().all(|cell| cell.0.iter().skip(1).all(|id| known(*id)))
            && disk
                .foreign
                .iter()
                .all(|file| file.3.iter().all(|cell| cell.0.iter().skip(1).all(|id| known(*id))))
            && disk.tools.iter().all(|tool| known(tool.1))
            && disk
                .files
                .iter()
                .all(|file| file.last.is_none_or(|last| last.1.iter().skip(1).all(|id| known(*id))));
        if !valid {
            return;
        }
        let cell = |DiskCell(key, usage, messages, first, last): DiskCell| {
            let cell = Cell {
                usage: usage_from_disk(usage),
                messages,
                first,
                last,
            };
            (Key::from_disk(key), cell)
        };
        self.strings = Strings::from_list(disk.strings);
        self.cells = disk.cells.into_iter().map(cell).collect();
        self.foreign = disk
            .foreign
            .into_iter()
            .map(|DiskForeign(key, size, modified, cells)| {
                let cells = cells.into_iter().map(cell).collect();
                (key, Foreign { size, modified, cells })
            })
            .collect();
        match disk.limits {
            Some(limits) => self.limits = limits,
            None => self.reread_latest(),
        }
        self.tools = disk
            .tools
            .into_iter()
            .map(|DiskTool(kind, name, slot, count, last)| (ToolKey { kind, name, slot }, ToolCell { count, last }))
            .collect();
        self.seen = disk.seen.into_iter().collect();
        self.files = disk
            .files
            .into_iter()
            .map(|file| {
                let last = file.last.map(|(id, key, usage)| Last {
                    id,
                    key: Key::from_disk(key),
                    usage: usage_from_disk(usage),
                });
                let state = FileState {
                    offset: file.offset,
                    size: file.size,
                    last,
                };
                (file.path, state)
            })
            .collect();
    }

    /// A cache from before plan limits were read: takes the latest sessions of the other tools as changed, so that
    /// their limits show without waiting for the tool to be used again.
    fn reread_latest(&mut self) {
        let mut latest: Vec<(&String, &mut Foreign)> = self.foreign.iter_mut().collect();
        latest.sort_by_key(|(_, file)| std::cmp::Reverse(file.modified));
        for (_, file) in latest.into_iter().take(REREAD) {
            file.size = 0;
        }
    }

    fn disk(&self) -> Disk {
        let mut files: Vec<DiskFile> = self
            .files
            .iter()
            .map(|(path, state)| DiskFile {
                path: path.clone(),
                offset: state.offset,
                size: state.size,
                last: state.last.map(|last| (last.id, last.key.to_disk(), usage_to_disk(&last.usage))),
            })
            .collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let cell = |(key, cell): (&Key, &Cell)| DiskCell(key.to_disk(), usage_to_disk(&cell.usage), cell.messages, cell.first, cell.last);
        let mut foreign: Vec<DiskForeign> = self
            .foreign
            .iter()
            .map(|(key, file)| {
                let cells = file.cells.iter().map(|(key, value)| cell((key, value))).collect();
                DiskForeign(key.clone(), file.size, file.modified, cells)
            })
            .collect();
        foreign.sort_by(|a, b| a.0.cmp(&b.0));
        Disk {
            version: VERSION,
            root: self.root.to_string_lossy().into_owned(),
            strings: self.strings.list.clone(),
            files,
            foreign,
            cells: self.cells.iter().map(cell).collect(),
            tools: self
                .tools
                .iter()
                .map(|(key, cell)| DiskTool(key.kind, key.name, key.slot, cell.count, cell.last))
                .collect(),
            seen: self.seen.iter().copied().collect(),
            limits: Some(self.limits.clone()),
        }
    }

    /// Every transcript (sessions and their subagents) with its key, session id and size, the session's own file first.
    fn walk(&self) -> Vec<(String, PathBuf, String, u64)> {
        let mut found = Vec::new();
        for (folder, folder_path, is_dir) in entries(&self.root.join("projects")) {
            if !is_dir {
                continue;
            }
            for (name, path, is_dir) in entries(&folder_path) {
                if is_dir {
                    for (file, path, is_dir) in entries(&path.join("subagents")) {
                        if !is_dir && file.ends_with(".jsonl") {
                            found.push((format!("{folder}/{name}/subagents/{file}"), path, name.clone()));
                        }
                    }
                } else if let Some(session) = name.strip_suffix(".jsonl") {
                    found.push((format!("{folder}/{name}"), path, session.to_string()));
                }
            }
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
        // The directory listing can lag behind a file that is being written, so ask the file itself.
        found
            .into_iter()
            .filter_map(|(key, path, session)| {
                let len = fs::metadata(&path).ok()?.len();
                Some((key, path, session, len))
            })
            .collect()
    }

    /// Files whose size changed since they were indexed. Reads no file content.
    pub fn scan(&self) -> Vec<Pending> {
        let walked = if self.hidden.contains(SOURCE) { Vec::new() } else { self.walk() };
        let mut pending: Vec<Pending> = walked
            .into_iter()
            .filter_map(|(key, path, session, len)| {
                let (offset, size) = self.files.get(&key).map_or((0, 0), |state| (state.offset, state.size));
                (len != size).then(|| Pending {
                    bytes: if len >= offset { len - offset } else { len },
                    path,
                    key,
                    session,
                    foreign: None,
                })
            })
            .collect();
        pending.extend(self.scan_foreign());
        pending
    }

    /// Session files of the other tools that are new or were written to since they were read.
    fn scan_foreign(&self) -> Vec<Pending> {
        let mut pending = Vec::new();
        for (place, provider) in self.providers.iter().enumerate() {
            let source = provider.id();
            if self.hidden.contains(source) || !provider.found() {
                continue;
            }
            // A session with two files (Codex keeps a compressed copy for a while) counts once: the newer file.
            let mut latest: HashMap<String, Archived> = HashMap::new();
            for item in provider.archive() {
                match latest.get(&item.session_id) {
                    Some(kept) if kept.modified >= item.modified => {}
                    _ => {
                        latest.insert(item.session_id.clone(), item);
                    }
                }
            }
            let mut items: Vec<Archived> = latest.into_values().collect();
            items.sort_by(|a, b| a.session_id.cmp(&b.session_id));
            for item in items {
                let key = format!("{source}:{}", item.session_id);
                let known = self.foreign.get(&key);
                if known.is_some_and(|file| file.size == item.size && file.modified == item.modified) {
                    continue;
                }
                pending.push(Pending {
                    bytes: item.size,
                    path: item.source.path().map(Path::to_path_buf).unwrap_or_default(),
                    key,
                    session: item.session_id.clone(),
                    foreign: Some((place, item)),
                });
            }
        }
        pending
    }

    /// Opens a session file of another tool, or `None` for a transcript of Claude Code, which [`Self::ingest`] reads in
    /// parts. Such a file is read as a whole and may take seconds, so whoever shares the index lets go of it meanwhile
    /// and hands the result to [`Self::ingest_foreign`].
    pub fn reader(&self, pending: &Pending) -> Option<ForeignRead> {
        let (place, item) = pending.foreign.as_ref()?;
        Some(ForeignRead(
            self.providers.get(*place).and_then(|provider| provider.open_archived(item)),
        ))
    }

    /// Replaces what a session of another tool added before with what was read now. A file that could not be read keeps
    /// its place, so it is not tried again until it changes.
    pub fn ingest_foreign(&mut self, pending: &Pending, read: Option<Stats>) -> Ingested {
        let Some((place, item)) = &pending.foreign else {
            return Ingested { bytes: 0, done: true };
        };
        let source = self.providers.get(*place).map(|provider| provider.id()).unwrap_or(SOURCE);
        let cells = match read {
            Some(stats) => {
                for report in &stats.limits {
                    keep_latest(self.limits.entry(source.to_string()).or_default(), report.clone());
                }
                self.foreign_cells(source, &item.session_id, &stats, item.modified)
            }
            None => self.foreign.remove(&pending.key).map(|file| file.cells).unwrap_or_default(),
        };
        let file = Foreign {
            size: item.size,
            modified: item.modified,
            cells,
        };
        self.foreign.insert(pending.key.clone(), file);
        self.dirty = true;
        Ingested {
            bytes: item.size,
            done: true,
        }
    }

    /// The usage of one session as index cells: one per 15-minute slot and model.
    fn foreign_cells(&mut self, source: &str, session_id: &str, stats: &Stats, modified: u64) -> Vec<(Key, Cell)> {
        let (session, source) = (self.strings.id(session_id), self.strings.id(source));
        let cwd = self.strings.id(stats.cwd.as_deref().unwrap_or_default());
        let mut cells: HashMap<Key, Cell> = HashMap::new();
        let mut timed: HashMap<&str, Usage> = HashMap::new();
        let strings = &mut self.strings;
        let mut add = |at: u64, model: &str, usage: &Usage, messages: u32| {
            let key = Key {
                slot: (at / SLOT_MS) as u32,
                session,
                cwd,
                model: strings.id(model),
                source,
            };
            let cell = cells.entry(key).or_insert(Cell {
                first: at,
                last: at,
                ..Cell::default()
            });
            cell.usage.add(usage);
            cell.messages += messages;
            cell.first = cell.first.min(at);
            cell.last = cell.last.max(at);
        };
        for (bucket, models) in &stats.activity {
            let mut requests = stats.requests.get(bucket).copied().unwrap_or(0);
            let mut models: Vec<(&String, &Usage)> = models.iter().filter(|(_, usage)| !usage.is_empty()).collect();
            models.sort_by(|a, b| a.0.cmp(b.0));
            for (model, usage) in models {
                add(*bucket, model, usage, std::mem::take(&mut requests));
                timed.entry(model.as_str()).or_default().add(usage);
            }
        }
        // Usage a tool reports without a time (a session total) counts for when the file was last written.
        let mut totals: Vec<(String, Usage)> = stats.usage_by_model().into_iter().collect();
        totals.sort_by(|a, b| a.0.cmp(&b.0));
        for (model, mut rest) in totals {
            if let Some(timed) = timed.get(model.as_str()) {
                rest.sub(timed);
            }
            if !rest.is_empty() {
                add(modified, &model, &rest, 1);
            }
        }
        let mut cells: Vec<(Key, Cell)> = cells.into_iter().collect();
        cells.sort_by_key(|(key, _)| key.to_disk());
        cells
    }

    /// Reads about `max_bytes` of the file's new bytes (at least one line). Only complete lines are consumed.
    pub fn ingest(&mut self, pending: &Pending, max_bytes: u64) -> io::Result<Ingested> {
        if let Some(reader) = self.reader(pending) {
            return Ok(self.ingest_foreign(pending, reader.read()));
        }
        let mut state = self.files.remove(&pending.key).unwrap_or_default();
        match self.read(pending, &mut state, max_bytes) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.dirty = true;
                Ok(Ingested { bytes: 0, done: true })
            }
            result => {
                self.files.insert(pending.key.clone(), state);
                self.dirty |= result.is_ok();
                result
            }
        }
    }

    fn read(&mut self, pending: &Pending, state: &mut FileState, max_bytes: u64) -> io::Result<Ingested> {
        let len = fs::metadata(&pending.path)?.len();
        if len < state.offset {
            // Rewritten or truncated: read again from the start; messages already counted are skipped.
            state.offset = 0;
            state.last = None;
        }
        let mut file = File::open(&pending.path)?;
        file.seek(SeekFrom::Start(state.offset))?;
        let mut reader = BufReader::with_capacity(1 << 20, file.take(len - state.offset));
        let session = self.strings.id(&pending.session);
        let (mut line, mut read, mut done) = (Vec::new(), 0, false);
        loop {
            line.clear();
            let count = reader.read_until(b'\n', &mut line)? as u64;
            read += count;
            if count == 0 || line.last() != Some(&b'\n') {
                done = true;
                break;
            }
            state.offset += count;
            self.line(&line, session, state);
            if read >= max_bytes {
                break;
            }
        }
        done |= state.offset == len;
        if done {
            state.size = len;
        }
        Ok(Ingested { bytes: read, done })
    }

    fn line(&mut self, raw: &[u8], session: u32, state: &mut FileState) {
        if memmem::find(raw, b"\"assistant\"").is_none() {
            return;
        }
        let Ok(line) = serde_json::from_slice::<Line>(raw) else { return };
        let at = line.timestamp.as_deref().and_then(parse_timestamp);
        let (Some("assistant"), Some(message), Some(at)) = (line.kind.as_deref(), line.message, at) else {
            return;
        };
        let (Some(id), Some(model), Some(raw_usage)) = (message.id, message.model, message.usage) else {
            return;
        };
        if model.is_empty() || model == "<synthetic>" {
            return;
        }
        let usage = raw_usage.usage();
        let id = hash(id.as_bytes());
        match state.last.as_mut() {
            Some(last) if last.id == id => {
                let cell = self.cells.entry(last.key).or_default();
                cell.usage.sub(&last.usage);
                cell.usage.add(&usage);
                cell.last = cell.last.max(at);
                last.usage = usage;
            }
            _ => {
                if !self.seen.insert(id) {
                    return;
                }
                let key = Key {
                    slot: (at / SLOT_MS) as u32,
                    session,
                    cwd: self.strings.id(line.cwd.as_deref().unwrap_or_default()),
                    model: self.strings.id(&model),
                    source: self.strings.id(SOURCE),
                };
                let cell = self.cells.entry(key).or_insert(Cell {
                    first: at,
                    last: at,
                    ..Cell::default()
                });
                cell.usage.add(&usage);
                cell.messages += 1;
                cell.first = cell.first.min(at);
                cell.last = cell.last.max(at);
                state.last = Some(Last { id, key, usage });
            }
        }
        self.tool_calls(raw, at);
    }

    /// Counts `Skill` and `Agent` (formerly `Task`) calls of a record already counted.
    fn tool_calls(&mut self, raw: &[u8], at: u64) {
        if memmem::find(raw, b"\"tool_use\"").is_none()
            || ![b"\"Skill\"".as_slice(), b"\"Agent\"", b"\"Task\""]
                .iter()
                .any(|name| memmem::find(raw, name).is_some())
        {
            return;
        }
        let Ok(line) = serde_json::from_slice::<ToolLine>(raw) else {
            return;
        };
        for block in line.message.and_then(|message| message.content).unwrap_or_default() {
            if block.kind.as_deref() != Some("tool_use") {
                continue;
            }
            let input = block.input.unwrap_or_default();
            let (kind, name) = match block.name.as_deref() {
                Some("Skill") => match input.skill.filter(|skill| !skill.is_empty()) {
                    Some(skill) => (ToolKind::Skill, skill),
                    None => continue,
                },
                Some("Agent" | "Task") => (
                    ToolKind::Agent,
                    input
                        .subagent_type
                        .filter(|kind| !kind.is_empty())
                        .unwrap_or_else(|| DEFAULT_AGENT.into()),
                ),
                _ => continue,
            };
            let key = ToolKey {
                kind,
                name: self.strings.id(&name),
                slot: (at / SLOT_MS) as u32,
            };
            let cell = self.tools.entry(key).or_default();
            cell.count += 1;
            cell.last = cell.last.max(at);
        }
    }

    /// Writes the cache atomically (temp file + rename). Does nothing when nothing changed since the last save.
    pub fn save(&mut self) -> io::Result<()> {
        let projects = self.root.join("projects");
        let before = self.files.len();
        self.files.retain(|key, _| projects.join(key).exists());
        self.dirty |= self.files.len() != before;
        if !self.dirty {
            return Ok(());
        }
        if let Some(parent) = self.cache.parent() {
            fs::create_dir_all(parent)?;
        }
        let temp = self.cache.with_extension("tmp");
        let mut out = BufWriter::new(File::create(&temp)?);
        serde_json::to_writer(&mut out, &self.disk()).map_err(io::Error::other)?;
        out.flush()?;
        out.into_inner().map_err(|error| error.into_error())?.sync_all()?;
        fs::rename(&temp, &self.cache)?;
        self.dirty = false;
        Ok(())
    }

    /// Scans, reads every new byte and saves. Returns the bytes read. A file that fails to read is skipped and its error
    /// returned after the rest is indexed and saved.
    pub fn update(&mut self) -> io::Result<u64> {
        let (mut total, mut failed) = (0, None);
        for pending in self.scan() {
            loop {
                match self.ingest(&pending, CHUNK) {
                    Ok(step) => {
                        total += step.bytes;
                        if step.done {
                            break;
                        }
                    }
                    Err(error) => {
                        failed.get_or_insert(error);
                        break;
                    }
                }
            }
        }
        self.save()?;
        failed.map_or(Ok(total), Err)
    }

    /// Forgets everything and deletes the cache file.
    pub fn clear(&mut self) -> io::Result<()> {
        self.reset();
        self.dirty = false;
        match fs::remove_file(&self.cache) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    pub fn overview(&self, now: u64, zone: Zone) -> Overview {
        let today = zone(now).day;
        let today_date = date_of(today);
        let month_start = today_date.with_day(1).map_or(today, day_of);
        let (mut day, mut week, mut month, mut calendar, mut all) =
            (Acc::default(), Acc::default(), Acc::default(), Acc::default(), Acc::default());
        let mut agents: HashMap<u32, (Acc, Acc)> = HashMap::new();
        for (key, cell) in self.each() {
            all.add(key, cell);
            let local = zone(key.at()).day;
            if local > today {
                continue;
            }
            if local == today {
                day.add(key, cell);
            }
            if local > today - 7 {
                week.add(key, cell);
            }
            if local > today - 30 {
                month.add(key, cell);
            }
            if local >= month_start {
                calendar.add(key, cell);
                let agent = agents.entry(key.source).or_default();
                agent.1.add(key, cell);
                if local == today {
                    agent.0.add(key, cell);
                }
            }
        }
        let mut agents: Vec<AgentSpend> = agents
            .into_iter()
            .map(|(source, (today, month))| AgentSpend {
                agent: self.name(source, SOURCE).to_string(),
                today: today.totals(&self.strings),
                calendar_month: month.totals(&self.strings),
            })
            .collect();
        agents.sort_by(|a, b| {
            by_cost(
                (a.calendar_month.cost, &a.calendar_month.usage),
                (b.calendar_month.cost, &b.calendar_month.usage),
            )
            .then_with(|| a.agent.cmp(&b.agent))
        });
        let blocks = self.blocks(now);
        let burn = |sum: Option<f64>, one: &AgentBlock| match (sum, one.block.burn_per_hour) {
            (Some(sum), Some(burn)) => Some(sum + burn),
            (sum, burn) => sum.or(burn),
        };
        let mut limits: Vec<AgentLimit> = self
            .limits
            .iter()
            .filter(|(source, _)| !self.hidden.contains(*source))
            .flat_map(|(source, reports)| {
                reports.iter().map(|report| AgentLimit {
                    agent: source.clone(),
                    report: report.clone(),
                })
            })
            .collect();
        limits.sort_by(|a, b| (&a.agent, &a.report.id).cmp(&(&b.agent, &b.report.id)));
        Overview {
            today: day.totals(&self.strings),
            week: week.totals(&self.strings),
            month: month.totals(&self.strings),
            calendar_month: calendar.totals(&self.strings),
            burn_per_hour: blocks.iter().fold(None, burn),
            blocks,
            first_at: all.first,
            files: self.shown_files(),
            messages: all.messages,
            agents,
            limits,
        }
    }

    /// The 5-hour block of every tool containing `now`: blocks start at the first activity floored to the hour and last 5 hours; the next
    /// one starts with the first activity after that.
    fn blocks(&self, now: u64) -> Vec<AgentBlock> {
        let mut sources: HashMap<u32, Vec<(&Key, &Cell)>> = HashMap::new();
        for (key, cell) in self.each().filter(|(key, _)| key.at() <= now) {
            sources.entry(key.source).or_default().push((key, cell));
        }
        let mut blocks: Vec<AgentBlock> = sources
            .into_iter()
            .filter_map(|(source, cells)| {
                Some(AgentBlock {
                    agent: self.name(source, SOURCE).to_string(),
                    block: self.block(cells, now)?,
                })
            })
            .collect();
        blocks.sort_by(|a, b| by_cost((a.block.cost, &a.block.usage), (b.block.cost, &b.block.usage)).then_with(|| a.agent.cmp(&b.agent)));
        blocks
    }

    fn block(&self, mut cells: Vec<(&Key, &Cell)>, now: u64) -> Option<Block> {
        cells.sort_by_key(|(key, _)| key.slot);
        let mut current: Option<(u64, Acc)> = None;
        for (key, cell) in cells {
            match current.as_mut() {
                Some((start, acc)) if key.at() < *start + BLOCK_MS => acc.add(key, cell),
                _ => {
                    let mut acc = Acc::default();
                    acc.add(key, cell);
                    current = Some((key.at() - key.at() % HOUR_MS, acc));
                }
            }
        }
        let (start, acc) = current?;
        let end = start + BLOCK_MS;
        if now >= end {
            return None;
        }
        let first = acc.first?;
        let (usage, cost, cost_partial) = acc.priced(&self.strings);
        let elapsed = now.saturating_sub(first);
        let burn_per_hour = cost
            .filter(|_| elapsed >= 60_000)
            .map(|cost| cost / (elapsed as f64 / HOUR_MS as f64));
        let projected = burn_per_hour
            .zip(cost)
            .map(|(burn, cost)| cost + burn * ((end - now) as f64 / HOUR_MS as f64));
        Some(Block {
            start,
            end,
            last_at: acc.last.unwrap_or(first),
            usage,
            cost,
            cost_partial,
            burn_per_hour,
            projected,
        })
    }

    pub fn report(&self, query: &Query, zone: Zone) -> Result<Report, String> {
        let (from, to) = range(query)?;
        let periods = periods(from, to, query.group);
        let mut series: Vec<Acc> = periods.iter().map(|_| Acc::default()).collect();
        let mut total = Acc::default();
        let (mut projects, mut models, mut sources) = (HashMap::new(), HashMap::new(), HashMap::new());
        // (Source, session) → usage, and the time and cwd of its latest cell.
        let mut sessions: HashMap<(u32, u32), (Acc, u64, u32)> = HashMap::new();
        let mut heatmap = Heatmap {
            cost: [[0.0; 24]; 7],
            tokens: [[0; 24]; 7],
        };
        let before = (from - (to - from + 1), from - 1);
        let mut previous = Acc::default();
        for (key, cell) in self.each() {
            let local = zone(key.at());
            if !self.matches(query, key) {
                continue;
            }
            if (before.0..=before.1).contains(&local.day) {
                previous.add(key, cell);
                continue;
            }
            if !(from..=to).contains(&local.day) {
                continue;
            }
            total.add(key, cell);
            let period = periods.partition_point(|(_, start, _)| *start <= local.day) - 1;
            series[period].add(key, cell);
            projects.entry(key.cwd).or_insert_with(Acc::default).add(key, cell);
            models.entry(key.model).or_insert_with(Acc::default).add(key, cell);
            sources.entry(key.source).or_insert_with(Acc::default).add(key, cell);
            let session = sessions
                .entry((key.source, key.session))
                .or_insert_with(|| (Acc::default(), 0, key.cwd));
            session.0.add(key, cell);
            if cell.last >= session.1 {
                (session.1, session.2) = (cell.last, key.cwd);
            }
            let (weekday, hour) = (usize::from(local.weekday % 7), usize::from(local.hour % 24));
            heatmap.tokens[weekday][hour] += cell.usage.total();
            heatmap.cost[weekday][hour] += cost_usd(self.strings.get(key.model), &cell.usage).unwrap_or(0.0);
        }
        let strings = &self.strings;
        let groups = |map: HashMap<u32, Acc>, unknown: &str| {
            let mut groups: Vec<Group> = map
                .into_iter()
                .map(|(id, acc)| {
                    let name = Some(strings.get(id)).filter(|name| !name.is_empty()).unwrap_or(unknown);
                    acc.group(name.to_string(), strings)
                })
                .collect();
            groups.sort_by(|a, b| by_cost((a.cost, &a.usage), (b.cost, &b.usage)).then_with(|| a.name.cmp(&b.name)));
            groups
        };
        let mut top: Vec<SessionUse> = sessions
            .into_iter()
            .map(|((source, id), (acc, _, cwd))| {
                let (usage, cost, cost_partial) = acc.priced(strings);
                let (agent, session_id) = (strings.get(source), strings.get(id));
                SessionUse {
                    agent: agent.to_string(),
                    resume_command: self.resume_command(agent, session_id),
                    session_id: session_id.to_string(),
                    project: Some(strings.get(cwd)).filter(|cwd| !cwd.is_empty()).unwrap_or(UNKNOWN).to_string(),
                    usage,
                    cost,
                    cost_partial,
                    messages: acc.messages,
                    first_at: acc.first.unwrap_or_default(),
                    last_at: acc.last.unwrap_or_default(),
                }
            })
            .collect();
        top.sort_by(|a, b| by_cost((a.cost, &a.usage), (b.cost, &b.usage)).then_with(|| a.session_id.cmp(&b.session_id)));
        let session_count = top.len();
        top.truncate(TOP_SESSIONS);
        let (total, previous) = (total.totals(strings), previous.totals(strings));
        Ok(Report {
            from: query.from.clone(),
            to: query.to.clone(),
            group: query.group,
            total: total.clone(),
            series: periods
                .into_iter()
                .zip(series)
                .map(|((label, start, end), acc)| {
                    let totals = acc.totals(strings);
                    Period {
                        label,
                        start,
                        end,
                        usage: totals.usage,
                        cost: totals.cost,
                        cost_partial: totals.cost_partial,
                        messages: totals.messages,
                    }
                })
                .collect(),
            projects: groups(projects, UNKNOWN),
            models: groups(models, UNKNOWN),
            sources: groups(sources, SOURCE),
            sessions: top,
            session_count,
            heatmap,
            previous: Comparison {
                from: date_of(before.0).format("%Y-%m-%d").to_string(),
                to: date_of(before.1).format("%Y-%m-%d").to_string(),
                cost_change: change(total.cost, previous.cost),
                token_change: change(Some(total.usage.total() as f64), Some(previous.usage.total() as f64)),
                total: previous,
            },
        })
    }

    /// The name a report shows for a string id: `unknown` for an empty one.
    fn name<'a>(&'a self, id: u32, unknown: &'a str) -> &'a str {
        Some(self.strings.get(id)).filter(|name| !name.is_empty()).unwrap_or(unknown)
    }

    /// Whether a bucket passes the query's agent, project and model filters.
    fn matches(&self, query: &Query, key: &Key) -> bool {
        let pass = |filter: &Option<String>, id: u32, unknown: &str| filter.as_deref().is_none_or(|want| self.name(id, unknown) == want);
        pass(&query.agent, key.source, SOURCE) && pass(&query.project, key.cwd, UNKNOWN) && pass(&query.model, key.model, UNKNOWN)
    }

    /// One row per local day × agent × project × model in the range, after the query's filters. `query.group` is ignored.
    pub fn export(&self, query: &Query, format: ExportFormat, zone: Zone) -> Result<String, String> {
        let (from, to) = range(query)?;
        let mut rows: BTreeMap<(i32, u32, u32, u32), (Usage, u64)> = BTreeMap::new();
        for (key, cell) in self.each() {
            let day = zone(key.at()).day;
            if (from..=to).contains(&day) && self.matches(query, key) {
                let row = rows.entry((day, key.source, key.cwd, key.model)).or_default();
                row.0.add(&cell.usage);
                row.1 += u64::from(cell.messages);
            }
        }
        let mut rows: Vec<ExportRow> = rows
            .into_iter()
            .map(|((day, source, cwd, model), (usage, messages))| {
                let model = self.strings.get(model);
                ExportRow {
                    date: date_of(day).format("%Y-%m-%d").to_string(),
                    project: self.name(cwd, UNKNOWN).to_string(),
                    model: model.to_string(),
                    agent: self.name(source, SOURCE).to_string(),
                    input: usage.input,
                    output: usage.output,
                    cache_read: usage.cache_read,
                    cache_write_5m: usage.cache_write_5m,
                    cache_write_1h: usage.cache_write_1h,
                    total_tokens: usage.total(),
                    estimated_cost_usd: cost_usd(model, &usage),
                    messages,
                }
            })
            .collect();
        rows.sort_by(|a, b| (&a.date, &a.agent, &a.project, &a.model).cmp(&(&b.date, &b.agent, &b.project, &b.model)));
        match format {
            ExportFormat::Json => serde_json::to_string_pretty(&rows).map_err(|error| error.to_string()),
            ExportFormat::Csv => {
                let mut out = String::from(
                    "date,project,model,input,output,cacheRead,cacheWrite5m,cacheWrite1h,totalTokens,estimatedCostUsd,messages,agent\n",
                );
                for row in rows {
                    let cost = row.estimated_cost_usd.map(|cost| format!("{cost:.6}")).unwrap_or_default();
                    out.push_str(&format!(
                        "{},{},{},{},{},{},{},{},{},{},{},{}\n",
                        row.date,
                        csv_field(&row.project),
                        csv_field(&row.model),
                        row.input,
                        row.output,
                        row.cache_read,
                        row.cache_write_5m,
                        row.cache_write_1h,
                        row.total_tokens,
                        cost,
                        row.messages,
                        csv_field(&row.agent)
                    ));
                }
                Ok(out)
            }
        }
    }

    /// Models in the index that have tokens but no price, most tokens first.
    pub fn unpriced_models(&self) -> Vec<String> {
        let mut tokens: HashMap<&str, u64> = HashMap::new();
        for (key, cell) in self.each() {
            let model = base_model(self.strings.get(key.model));
            if !model.is_empty() && !cell.usage.is_empty() {
                *tokens.entry(model).or_default() += cell.usage.total();
            }
        }
        let mut models: Vec<(&str, u64)> = tokens.into_iter().filter(|(model, _)| price_row(model).is_none()).collect();
        models.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        models.into_iter().map(|(model, _)| model.to_string()).collect()
    }

    /// Skills and subagent types used in the last `days` days, most used first: called by the model, or typed by the
    /// user as a slash command.
    pub fn tool_uses(&self, now: u64, days: u32) -> Vec<ToolUses> {
        let since = now.saturating_sub(u64::from(days) * DAY_MS);
        let mut totals: HashMap<(ToolKind, u32), ToolCell> = HashMap::new();
        for (key, cell) in &self.tools {
            if cell.last < since || key.slot as u64 * SLOT_MS > now {
                continue;
            }
            let total = totals.entry((key.kind, key.name)).or_default();
            total.count += cell.count;
            total.last = total.last.max(cell.last);
        }
        let mut uses: Vec<ToolUses> = totals
            .into_iter()
            .map(|((kind, name), cell)| ToolUses {
                kind,
                name: self.strings.get(name).to_string(),
                count: cell.count,
                typed: 0,
                last_used: cell.last,
            })
            .collect();
        // A missing history means nothing was typed. A tool that is off is not read.
        let history = match self.hidden.contains(SOURCE) {
            true => Vec::new(),
            false => fs::read(self.root.join("history.jsonl")).unwrap_or_default(),
        };
        for (name, cell) in typed_commands(&history, since, now) {
            match uses.iter_mut().find(|uses| uses.kind == ToolKind::Skill && uses.name == name) {
                Some(uses) => {
                    uses.count += cell.count;
                    uses.typed = cell.count;
                    uses.last_used = uses.last_used.max(cell.last);
                }
                None => uses.push(ToolUses {
                    kind: ToolKind::Skill,
                    name,
                    count: cell.count,
                    typed: cell.count,
                    last_used: cell.last,
                }),
            }
        }
        uses.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then(b.last_used.cmp(&a.last_used))
                .then_with(|| a.name.cmp(&b.name))
        });
        uses
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportRow {
    date: String,
    project: String,
    model: String,
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write_5m: u64,
    cache_write_1h: u64,
    total_tokens: u64,
    estimated_cost_usd: Option<f64>,
    messages: u64,
    /// Last, so the columns of earlier exports keep their places.
    agent: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const OPUS: &str = "claude-opus-5-5";

    /// A zone one hour ahead of UTC that moves to two hours at 01:00 UTC on 2026-03-29, like central Europe.
    #[derive(Clone)]
    struct SpringForward;

    impl TimeZone for SpringForward {
        type Offset = chrono::FixedOffset;
        fn from_offset(_: &chrono::FixedOffset) -> Self {
            SpringForward
        }
        fn offset_from_local_date(&self, date: &NaiveDate) -> chrono::LocalResult<chrono::FixedOffset> {
            self.offset_from_local_datetime(&date.and_time(chrono::NaiveTime::MIN))
        }
        fn offset_from_local_datetime(&self, local: &chrono::NaiveDateTime) -> chrono::LocalResult<chrono::FixedOffset> {
            chrono::LocalResult::Single(self.offset_from_utc_datetime(&(*local - chrono::TimeDelta::hours(1))))
        }
        fn offset_from_utc_date(&self, date: &NaiveDate) -> chrono::FixedOffset {
            self.offset_from_utc_datetime(&date.and_time(chrono::NaiveTime::MIN))
        }
        fn offset_from_utc_datetime(&self, utc: &chrono::NaiveDateTime) -> chrono::FixedOffset {
            let change = NaiveDate::from_ymd_opt(2026, 3, 29).unwrap().and_hms_opt(1, 0, 0).unwrap();
            chrono::FixedOffset::east_opt(if *utc < change { 3600 } else { 7200 }).unwrap()
        }
    }

    #[test]
    fn the_day_the_clocks_change_starts_at_its_own_midnight() {
        let at = |text| parse_timestamp(text).unwrap();
        assert_eq!(day_start_in(&SpringForward, at("2026-03-29T12:00:00Z")), at("2026-03-28T23:00:00Z"));
        assert_eq!(day_start_in(&SpringForward, at("2026-03-30T12:00:00Z")), at("2026-03-29T22:00:00Z"));
    }

    #[test]
    fn finds_the_start_of_a_local_day() {
        let midnight = 20_000 * DAY_MS;
        assert_eq!(day_start(midnight + 3 * HOUR_MS, 0), midnight);
        assert_eq!(day_start(midnight, 0), midnight);
        assert_eq!(
            day_start(midnight + 3 * HOUR_MS, 9 * 3600),
            midnight - 9 * HOUR_MS,
            "03:00 UTC is noon at UTC+9"
        );
        assert_eq!(
            day_start(midnight + 16 * HOUR_MS, 9 * 3600),
            midnight + 15 * HOUR_MS,
            "16:00 UTC is already the next day"
        );
        assert_eq!(
            day_start(midnight + 3 * HOUR_MS, -5 * 3600),
            midnight - 19 * HOUR_MS,
            "03:00 UTC is the evening before at UTC-5"
        );
    }

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Temp {
            let dir = std::env::temp_dir().join(format!("agent-dash-usage-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("claude").join("projects")).unwrap();
            Temp(dir)
        }

        fn config(&self) -> PathBuf {
            self.0.join("claude")
        }

        fn cache(&self) -> PathBuf {
            self.0.join("cache").join("usage.json")
        }

        fn index(&self) -> UsageIndex {
            UsageIndex::open(&self.config(), self.cache()).unwrap()
        }

        fn session(&self, project: &str, session: &str) -> PathBuf {
            let dir = self.config().join("projects").join(project);
            fs::create_dir_all(&dir).unwrap();
            dir.join(format!("{session}.jsonl"))
        }

        fn subagent(&self, project: &str, session: &str, agent: &str) -> PathBuf {
            let dir = self.config().join("projects").join(project).join(session).join("subagents");
            fs::create_dir_all(&dir).unwrap();
            dir.join(format!("agent-{agent}.jsonl"))
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn record(id: &str, at: &str, cwd: &str, model: &str, input: u64, output: u64) -> String {
        let usage = json!({"input_tokens": input, "output_tokens": output, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0});
        let message = json!({"id": id, "model": model, "usage": usage, "content": [{"type": "text", "text": "hi"}]});
        format!(
            "{}\n",
            json!({"type": "assistant", "timestamp": at, "cwd": cwd, "message": message})
        )
    }

    fn tool(id: &str, at: &str, name: &str, input: Value) -> String {
        let usage = json!({"input_tokens": 1, "output_tokens": 1});
        let content = json!([{"type": "tool_use", "id": "toolu_1", "name": name, "input": input}]);
        let message = json!({"id": id, "model": OPUS, "usage": usage, "content": content});
        format!(
            "{}\n",
            json!({"type": "assistant", "timestamp": at, "cwd": "D:\\x", "message": message})
        )
    }

    fn write(path: &Path, lines: &[String]) {
        fs::write(path, lines.concat()).unwrap();
    }

    fn append(path: &Path, text: &str) {
        use std::io::Write as _;
        fs::OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }

    fn ms(text: &str) -> u64 {
        parse_timestamp(text).unwrap()
    }

    fn fixed(hours: i64) -> impl Fn(u64) -> LocalTime {
        move |ms| LocalTime::from_local_ms(ms as i64 + hours * HOUR_MS as i64)
    }

    fn query(from: &str, to: &str, group: Grouping) -> Query {
        Query {
            from: from.into(),
            to: to.into(),
            group,
            ..Query::default()
        }
    }

    fn total(index: &UsageIndex) -> Totals {
        index
            .report(&query("2020-01-01", "2030-12-31", Grouping::Month), &fixed(0))
            .unwrap()
            .total
    }

    #[test]
    fn counts_a_message_once_and_the_last_copy_wins() {
        let temp = Temp::new("last-copy");
        let path = temp.session("p", "s1");
        write(
            &path,
            &[
                record("m1", "2026-12-05T09:00:00.000Z", "D:\\x", OPUS, 10, 1),
                record("m1", "2026-12-05T09:00:01.000Z", "D:\\x", OPUS, 10, 1),
                record("m1", "2026-12-05T09:00:02.000Z", "D:\\x", OPUS, 10, 5),
                record("m2", "2026-12-05T09:01:00.000Z", "D:\\x", OPUS, 3, 2),
                record("m3", "2026-12-05T09:02:00.000Z", "D:\\x", "<synthetic>", 0, 0),
            ],
        );
        let mut index = temp.index();
        index.update().unwrap();
        let totals = total(&index);
        assert_eq!(totals.messages, 2);
        assert_eq!((totals.usage.input, totals.usage.output), (13, 7));
        assert!(totals.cost.unwrap() > 0.0 && !totals.cost_partial);

        // The same, read one line per call: the last copy still wins across reads.
        let other = Temp::new("last-copy-lines");
        fs::copy(&path, other.session("p", "s1")).unwrap();
        let mut index = other.index();
        for pending in index.scan() {
            while !index.ingest(&pending, 1).unwrap().done {}
        }
        assert_eq!(total(&index), totals);
    }

    #[test]
    fn counts_a_message_repeated_by_a_subagent_once() {
        let temp = Temp::new("cross-file");
        write(
            &temp.session("p", "s1"),
            &[record("m1", "2026-12-05T09:00:00Z", "D:\\x", OPUS, 10, 1)],
        );
        write(
            &temp.subagent("p", "s1", "a1"),
            &[
                record("m1", "2026-12-05T09:00:00Z", "D:\\x", OPUS, 10, 1),
                record("m2", "2026-12-05T09:05:00Z", "D:\\x", OPUS, 20, 2),
            ],
        );
        let mut index = temp.index();
        index.update().unwrap();
        assert_eq!(index.files(), 2);
        let report = index.report(&query("2026-12-05", "2026-12-05", Grouping::Day), &fixed(0)).unwrap();
        assert_eq!(report.total.messages, 2);
        assert_eq!(report.total.usage.input, 30);
        assert_eq!(report.sessions.len(), 1);
        assert_eq!(report.sessions[0].session_id, "s1");
        assert_eq!(report.sources[0].name, "claude");
    }

    #[test]
    fn reads_only_new_bytes() {
        let temp = Temp::new("incremental");
        let path = temp.session("p", "s1");
        write(&path, &[record("m1", "2026-12-05T09:00:00Z", "D:\\x", OPUS, 10, 1)]);
        let mut index = temp.index();
        assert_eq!(index.update().unwrap(), fs::metadata(&path).unwrap().len());
        assert_eq!(index.update().unwrap(), 0);
        assert!(index.scan().is_empty());
        let more = record("m2", "2026-12-05T09:10:00Z", "D:\\x", OPUS, 5, 1);
        append(&path, &more);
        assert_eq!(index.scan()[0].bytes, more.len() as u64);
        assert_eq!(index.update().unwrap(), more.len() as u64);
        assert_eq!(index.update().unwrap(), 0);
        assert_eq!(total(&index).messages, 2);
    }

    #[test]
    fn leaves_a_partial_last_line_for_later() {
        let temp = Temp::new("partial");
        let path = temp.session("p", "s1");
        let second = record("m2", "2026-12-05T09:10:00Z", "D:\\x", OPUS, 5, 1);
        let (head, tail) = second.split_at(40);
        write(
            &path,
            &[record("m1", "2026-12-05T09:00:00Z", "D:\\x", OPUS, 10, 1), head.to_string()],
        );
        let mut index = temp.index();
        index.update().unwrap();
        assert_eq!(total(&index).messages, 1);
        assert_eq!(index.update().unwrap(), 0);
        append(&path, tail);
        index.update().unwrap();
        assert_eq!(total(&index).messages, 2);
        assert_eq!(total(&index).usage.input, 15);
    }

    #[test]
    fn round_trips_through_the_cache() {
        let temp = Temp::new("cache");
        write(
            &temp.session("p", "s1"),
            &[
                record("m1", "2026-12-05T09:00:00Z", "D:\\x", OPUS, 10, 1),
                tool("m2", "2026-12-05T09:01:00Z", "Skill", json!({"skill": "review"})),
            ],
        );
        let mut index = temp.index();
        index.update().unwrap();
        let q = query("2026-12-01", "2026-12-31", Grouping::Week);
        let before = index.report(&q, &fixed(9)).unwrap();
        let tools = index.tool_uses(ms("2026-12-06T00:00:00Z"), 7);
        assert!(temp.cache().exists());
        drop(index);
        let mut index = temp.index();
        assert_eq!(index.files(), 1);
        assert_eq!(index.update().unwrap(), 0);
        assert_eq!(index.report(&q, &fixed(9)).unwrap(), before);
        assert_eq!(index.tool_uses(ms("2026-12-06T00:00:00Z"), 7), tools);

        index.clear().unwrap();
        assert!(!temp.cache().exists());
        assert_eq!(index.files(), 0);
        assert!(index.update().unwrap() > 0);
        assert_eq!(index.report(&q, &fixed(9)).unwrap(), before);
    }

    #[test]
    fn refuses_a_cache_inside_the_config_dir_and_ignores_a_corrupt_one() {
        let temp = Temp::new("refuse");
        assert!(UsageIndex::open(&temp.config(), temp.config().join("cache").join("usage.json")).is_err());
        assert!(UsageIndex::open(&temp.config(), temp.config().join("projects").join("..").join("u.json")).is_err());
        fs::create_dir_all(temp.cache().parent().unwrap()).unwrap();
        fs::write(temp.cache(), "{not json").unwrap();
        assert_eq!(temp.index().files(), 0);
        fs::write(temp.cache(), r#"{"version":999}"#).unwrap();
        assert_eq!(temp.index().files(), 0);
    }

    #[test]
    fn does_not_double_count_a_shrunk_file() {
        let temp = Temp::new("shrink");
        let path = temp.session("p", "s1");
        write(
            &path,
            &[
                record("m1", "2026-12-05T09:00:00Z", "D:\\x", OPUS, 10, 1),
                record("m2", "2026-12-05T09:10:00Z", "D:\\x", OPUS, 5, 1),
            ],
        );
        let mut index = temp.index();
        index.update().unwrap();
        write(&path, &[record("m1", "2026-12-05T09:00:00Z", "D:\\x", OPUS, 10, 1)]);
        index.update().unwrap();
        assert_eq!(total(&index).messages, 2);
        append(&path, &record("m3", "2026-12-05T09:20:00Z", "D:\\x", OPUS, 1, 1));
        index.update().unwrap();
        assert_eq!(total(&index).messages, 3);
        assert_eq!(total(&index).usage.input, 16);
    }

    #[test]
    fn drops_deleted_files_but_keeps_their_usage() {
        let temp = Temp::new("deleted");
        let path = temp.session("p", "s1");
        write(&path, &[record("m1", "2026-12-05T09:00:00Z", "D:\\x", OPUS, 10, 1)]);
        let mut index = temp.index();
        index.update().unwrap();
        fs::remove_file(&path).unwrap();
        index.update().unwrap();
        assert_eq!(index.files(), 0);
        assert_eq!(total(&index).messages, 1);
    }

    /// A Codex home with one rollout whose running total is `input` (400 of it cached) and 50 output tokens.
    fn codex_home(temp: &Temp, input: u64) -> (PathBuf, PathBuf) {
        let home = temp.0.join("codex");
        let day = home.join("sessions").join("2026").join("12").join("05");
        fs::create_dir_all(&day).unwrap();
        let rollout = day.join("rollout-2026-12-05T09-00-00-01a00000-0000-7000-8000-000000000001.jsonl");
        let lines = [
            json!({"timestamp": "2026-12-05T09:00:00.000Z", "type": "session_meta", "payload": {"id": "01a00000-0000-7000-8000-000000000001", "cwd": "/tmp/demo"}}),
            json!({"timestamp": "2026-12-05T09:00:01.000Z", "type": "turn_context", "payload": {"model": "gpt-6-astra"}}),
            json!({"timestamp": "2026-12-05T09:00:03.000Z", "type": "event_msg", "payload": {"type": "token_count", "info": {
                "total_token_usage": {"input_tokens": 1000, "cached_input_tokens": 400, "output_tokens": 50},
                "last_token_usage": {"input_tokens": 1000, "cached_input_tokens": 400, "output_tokens": 50}}}}),
            json!({"timestamp": "2026-12-05T09:20:00.000Z", "type": "event_msg", "payload": {"type": "token_count", "info": {
                "total_token_usage": {"input_tokens": input, "cached_input_tokens": 400, "output_tokens": 50},
                "last_token_usage": {"input_tokens": input - 1000, "cached_input_tokens": 0, "output_tokens": 0}}}}),
        ];
        fs::write(&rollout, lines.iter().map(|line| format!("{line}\n")).collect::<String>()).unwrap();
        (home, rollout)
    }

    fn with_codex(temp: &Temp, home: &Path) -> UsageIndex {
        let codex = crate::providers::codex::Codex::at(Some(home.to_path_buf()));
        UsageIndex::open_with(&temp.config(), temp.cache(), vec![Box::new(codex)]).unwrap()
    }

    #[test]
    fn indexes_the_sessions_of_another_tool_and_replaces_them_when_they_change() {
        let temp = Temp::new("foreign");
        write(
            &temp.session("p", "s1"),
            &[record("m1", "2026-12-05T09:00:00Z", "D:\\x", OPUS, 10, 1)],
        );
        let (home, rollout) = codex_home(&temp, 3000);
        let mut index = with_codex(&temp, &home);
        assert_eq!(index.scan().len(), 2);
        index.update().unwrap();
        assert!(index.scan().is_empty(), "nothing changed since the files were read");
        let report = index.report(&query("2026-12-01", "2026-12-31", Grouping::Day), &fixed(0)).unwrap();
        let codex = report.sources.iter().find(|source| source.name == "codex").unwrap();
        let session = report.sessions.iter().find(|session| session.agent == "codex").unwrap();
        assert_eq!(
            session.resume_command.as_deref(),
            Some("codex resume 01a00000-0000-7000-8000-000000000001")
        );
        assert_eq!(
            report
                .sessions
                .iter()
                .find(|session| session.agent == "claude")
                .unwrap()
                .resume_command
                .as_deref(),
            Some("claude --resume s1")
        );
        assert_eq!((codex.usage.input, codex.usage.cache_read, codex.usage.output), (2600, 400, 50));
        assert_eq!(codex.messages, 2, "one per running total that added something");
        assert!((codex.cost.unwrap() - (2600.0 * 10.0 + 400.0 + 50.0 * 50.0) / 1e6).abs() < 1e-9);
        assert_eq!(report.sources.len(), 2);
        assert_eq!(report.total.usage.input, 2610);
        assert!(report.projects.iter().any(|project| project.name == "/tmp/demo"));
        assert_eq!(index.files(), 2);
        assert_eq!(
            index.overview(ms("2026-12-05T12:00:00Z"), &fixed(0)).files,
            2,
            "the other tool's file counts too"
        );
        index.set_hidden(["codex".to_string()]);
        assert_eq!(
            index.overview(ms("2026-12-05T12:00:00Z"), &fixed(0)).files,
            1,
            "a tool that is off is not counted"
        );
        index.set_hidden([]);
        let only_codex = Query {
            agent: Some("codex".into()),
            ..query("2026-12-01", "2026-12-31", Grouping::Day)
        };
        let filtered = index.report(&only_codex, &fixed(0)).unwrap();
        assert_eq!(filtered.total.usage.input, 2600);
        assert_eq!(filtered.sources.len(), 1);
        assert!(filtered.sessions.iter().all(|session| session.agent == "codex"));
        let csv = index.export(&only_codex, ExportFormat::Csv, &fixed(0)).unwrap();
        assert!(csv.lines().skip(1).all(|line| line.ends_with(",codex")), "{csv}");

        // The session went on: its file is read again as a whole and what it said before is replaced.
        codex_home(&temp, 5000);
        assert_eq!(index.scan().len(), 1);
        index.update().unwrap();
        assert_eq!(total(&index).usage.input, 4610);

        // The cache keeps the other tool's sessions, and a deleted file keeps its usage.
        drop(index);
        let mut index = with_codex(&temp, &home);
        assert!(index.scan().is_empty());
        fs::remove_file(&rollout).unwrap();
        index.update().unwrap();
        assert_eq!(total(&index).usage.input, 4610);

        // A source that is switched off is neither read nor reported.
        index.set_hidden(["codex".to_string()]);
        assert_eq!(total(&index).usage.input, 10);
        codex_home(&temp, 9000);
        assert!(index.scan().is_empty());
        index.set_hidden(["claude".to_string()]);
        assert_eq!(total(&index).usage.input, 4600);
        index.set_hidden([]);
        index.update().unwrap();
        assert_eq!(total(&index).usage.input, 8610);
    }

    /// Adds a record with plan limits to the rollout of [`codex_home`].
    fn add_limit(rollout: &Path, at: &str, used: f64) {
        let line = json!({"timestamp": at, "type": "event_msg", "payload": {"type": "token_count", "info": null,
            "rate_limits": {"limit_id": "codex", "primary": {"used_percent": used, "window_minutes": 10080, "resets_at": 1796800000}}}});
        fs::write(rollout, format!("{}{line}\n", fs::read_to_string(rollout).unwrap())).unwrap();
    }

    fn used(index: &UsageIndex) -> Vec<(String, f64)> {
        let limits = index.overview(ms("2026-12-05T12:00:00Z"), &fixed(0)).limits;
        limits
            .into_iter()
            .map(|limit| (limit.agent, limit.report.primary.unwrap().used_percent))
            .collect()
    }

    #[test]
    fn keeps_the_latest_plan_limits_of_a_tool() {
        let temp = Temp::new("limits");
        let (home, rollout) = codex_home(&temp, 3000);
        add_limit(&rollout, "2026-12-05T09:21:00Z", 40.0);
        // Read after the first one, but older.
        let older = rollout.with_file_name("rollout-2026-12-05T08-00-00-01a00000-0000-7000-8000-000000000002.jsonl");
        fs::write(&older, "").unwrap();
        add_limit(&older, "2026-12-05T08:21:00Z", 90.0);
        let mut index = with_codex(&temp, &home);
        index.update().unwrap();
        assert_eq!(used(&index), [("codex".to_string(), 40.0)]);
        index.set_hidden(["codex".to_string()]);
        assert!(used(&index).is_empty(), "a tool that is off");
        drop(index);
        let index = with_codex(&temp, &home);
        assert_eq!(used(&index), [("codex".to_string(), 40.0)], "kept in the cache");
        assert!(index.scan().is_empty());

        // A cache of a version that did not know limits.
        let mut cache: Value = serde_json::from_slice(&fs::read(temp.cache()).unwrap()).unwrap();
        cache.as_object_mut().unwrap().remove("limits").unwrap();
        fs::write(temp.cache(), cache.to_string()).unwrap();
        let mut index = with_codex(&temp, &home);
        assert!(used(&index).is_empty());
        let before = total(&index);
        index.update().unwrap();
        assert_eq!(used(&index), [("codex".to_string(), 40.0)], "the latest sessions are read again");
        assert_eq!(total(&index), before, "without counting their usage twice");
    }

    #[test]
    fn every_tool_has_its_own_five_hour_block() {
        let temp = Temp::new("agent-blocks");
        write(
            &temp.session("p", "s1"),
            &[record("m1", "2026-12-05T11:30:00Z", "D:\\x", OPUS, 1_000_000, 0)],
        );
        let (home, _) = codex_home(&temp, 3000);
        let mut index = with_codex(&temp, &home);
        index.update().unwrap();
        let overview = index.overview(ms("2026-12-05T12:30:00Z"), &fixed(0));
        let starts: Vec<(&str, u64)> = overview.blocks.iter().map(|one| (one.agent.as_str(), one.block.start)).collect();
        assert_eq!(
            starts,
            [("claude", ms("2026-12-05T11:00:00Z")), ("codex", ms("2026-12-05T09:00:00Z"))],
            "Codex activity does not start Claude Code's block"
        );
        let sum: f64 = overview.blocks.iter().filter_map(|one| one.block.burn_per_hour).sum();
        assert!(sum > 0.0 && (overview.burn_per_hour.unwrap() - sum).abs() < 1e-9);
        assert_eq!(index.overview(ms("2026-12-06T12:30:00Z"), &fixed(0)).burn_per_hour, None);
    }

    #[test]
    fn overview_uses_local_days() {
        let temp = Temp::new("overview");
        write(
            &temp.session("p", "s1"),
            &[
                // With +9h: 12-06 00:30 (today), 12-05 23:00, 12-01 01:00, 11-29 09:00, 10-01.
                record("m1", "2026-12-05T15:30:00Z", "D:\\x", OPUS, 1, 0),
                record("m2", "2026-12-05T14:00:00Z", "D:\\x", OPUS, 2, 0),
                record("m3", "2026-11-30T16:00:00Z", "D:\\x", OPUS, 4, 0),
                record("m4", "2026-11-29T00:00:00Z", "D:\\x", OPUS, 8, 0),
                record("m5", "2026-10-01T00:00:00Z", "D:\\x", "mystery-model", 16, 0),
            ],
        );
        let mut index = temp.index();
        index.update().unwrap();
        let now = ms("2026-12-05T16:00:00Z");
        let overview = index.overview(now, &fixed(9));
        assert_eq!(overview.today.usage.input, 1);
        assert_eq!(overview.week.usage.input, 1 + 2 + 4);
        assert_eq!(overview.month.usage.input, 1 + 2 + 4 + 8);
        assert_eq!(overview.calendar_month.usage.input, 1 + 2 + 4);
        assert_eq!(overview.messages, 5);
        assert_eq!(overview.files, 1);
        assert_eq!(overview.first_at, Some(ms("2026-10-01T00:00:00Z")));
        assert_eq!(overview.agents.len(), 1, "one agent with usage this month");
        let claude = &overview.agents[0];
        assert_eq!(claude.agent, "claude");
        assert_eq!((claude.today.usage.input, claude.calendar_month.usage.input), (1, 1 + 2 + 4));
        assert!(!overview.month.cost_partial);

        let utc = index.overview(now, &fixed(0));
        assert_eq!(utc.today.usage.input, 1 + 2);
        assert_eq!(utc.calendar_month.usage.input, 1 + 2);
        let all = index
            .report(&query("2026-10-01", "2026-12-31", Grouping::Month), &fixed(0))
            .unwrap();
        assert!(all.total.cost_partial);
        assert_eq!(all.models.last().unwrap().name, "mystery-model");
    }

    #[test]
    fn series_cover_the_whole_range() {
        let temp = Temp::new("series");
        write(
            &temp.session("p", "s1"),
            &[
                record("m1", "2026-12-02T10:00:00Z", "D:\\x", OPUS, 1, 0),
                record("m2", "2026-12-04T10:00:00Z", "D:\\x", OPUS, 2, 0),
                record("m3", "2027-01-02T10:00:00Z", "D:\\x", OPUS, 4, 0),
            ],
        );
        let mut index = temp.index();
        index.update().unwrap();
        let zone = fixed(0);

        let days = index.report(&query("2026-12-01", "2026-12-05", Grouping::Day), &zone).unwrap();
        let labels: Vec<&str> = days.series.iter().map(|period| period.label.as_str()).collect();
        assert_eq!(labels, ["2026-12-01", "2026-12-02", "2026-12-03", "2026-12-04", "2026-12-05"]);
        let inputs: Vec<u64> = days.series.iter().map(|period| period.usage.input).collect();
        assert_eq!(inputs, [0, 1, 0, 2, 0]);
        assert_eq!(days.series[0].cost, None);
        assert_eq!(days.total.messages, 2);

        let weeks = index.report(&query("2026-11-25", "2026-12-10", Grouping::Week), &zone).unwrap();
        let labels: Vec<&str> = weeks.series.iter().map(|period| period.label.as_str()).collect();
        assert_eq!(labels, ["2026-W48", "2026-W49", "2026-W50"]);
        let monday = day_of(NaiveDate::from_ymd_opt(2026, 11, 30).unwrap());
        assert_eq!((weeks.series[1].start, weeks.series[1].end), (monday, monday + 6));
        assert_eq!(weeks.series[0].start, parse_day("2026-11-25").unwrap());
        assert_eq!(weeks.series[2].end, parse_day("2026-12-10").unwrap());
        assert_eq!(weeks.series.iter().map(|period| period.messages).collect::<Vec<_>>(), [0, 2, 0]);

        let months = index.report(&query("2026-11-15", "2027-01-10", Grouping::Month), &zone).unwrap();
        let labels: Vec<&str> = months.series.iter().map(|period| period.label.as_str()).collect();
        assert_eq!(labels, ["2026-11", "2026-12", "2027-01"]);
        assert_eq!(months.series.iter().map(|period| period.usage.input).collect::<Vec<_>>(), [0, 3, 4]);

        assert!(index.report(&query("2026-12-05", "2026-12-01", Grouping::Day), &zone).is_err());
        assert!(index.report(&query("2026-13-01", "2026-12-01", Grouping::Day), &zone).is_err());
        assert!(index.report(&query("1900-01-01", "2026-12-01", Grouping::Day), &zone).is_err());
    }

    #[test]
    fn heatmap_uses_local_weekday_and_hour() {
        let temp = Temp::new("heatmap");
        write(
            &temp.session("p", "s1"),
            &[record("m1", "2026-12-05T09:30:00Z", "D:\\x", OPUS, 1000, 100)],
        );
        let mut index = temp.index();
        index.update().unwrap();
        // 2026-12-05 is a Saturday; +9h puts it at 18:30.
        let report = index.report(&query("2026-12-05", "2026-12-05", Grouping::Day), &fixed(9)).unwrap();
        assert_eq!(report.heatmap.tokens[5][18], 1100);
        assert!(report.heatmap.cost[5][18] > 0.0);
        assert_eq!(report.heatmap.tokens.iter().flatten().sum::<u64>(), 1100);
    }

    #[test]
    fn five_hour_blocks() {
        let temp = Temp::new("blocks");
        write(
            &temp.session("p", "s1"),
            &[
                record("m1", "2026-12-05T10:20:00Z", "D:\\x", OPUS, 1_000_000, 0),
                record("m2", "2026-12-05T11:00:00Z", "D:\\x", OPUS, 1_000_000, 0),
                record("m3", "2026-12-05T15:10:00Z", "D:\\x", OPUS, 1_000_000, 0),
            ],
        );
        let mut index = temp.index();
        index.update().unwrap();
        let unit = cost_usd(
            OPUS,
            &Usage {
                input: 1_000_000,
                ..Usage::default()
            },
        )
        .unwrap();

        let first = index.overview(ms("2026-12-05T14:00:00Z"), &fixed(0)).blocks.remove(0).block;
        assert_eq!((first.start, first.end), (ms("2026-12-05T10:00:00Z"), ms("2026-12-05T15:00:00Z")));
        assert_eq!(first.usage.input, 2_000_000);
        assert_eq!(first.last_at, ms("2026-12-05T11:00:00Z"));

        let now = ms("2026-12-05T16:20:00Z");
        let block = index.overview(now, &fixed(0)).blocks.remove(0).block;
        assert_eq!((block.start, block.end), (ms("2026-12-05T15:00:00Z"), ms("2026-12-05T20:00:00Z")));
        assert!((block.cost.unwrap() - unit).abs() < 1e-9);
        let burn = unit / (70.0 / 60.0);
        assert!((block.burn_per_hour.unwrap() - burn).abs() < 1e-9);
        assert!((block.projected.unwrap() - (unit + burn * 220.0 / 60.0)).abs() < 1e-9);

        let fresh = index.overview(ms("2026-12-05T15:10:30Z"), &fixed(0)).blocks.remove(0).block;
        assert_eq!((fresh.burn_per_hour, fresh.projected), (None, None));
        assert!(index.overview(ms("2026-12-05T20:00:00Z"), &fixed(0)).blocks.is_empty());
        assert!(index.overview(ms("2026-12-05T09:00:00Z"), &fixed(0)).blocks.is_empty());
    }

    #[test]
    fn counts_skill_and_agent_calls() {
        let temp = Temp::new("tools");
        let main = temp.session("p", "s1");
        write(
            &main,
            &[
                tool("t1", "2026-12-04T10:00:00Z", "Skill", json!({"skill": "review"})),
                tool("t2", "2026-12-02T10:00:00Z", "Skill", json!({"skill": "review"})),
                tool("t3", "2026-11-25T10:00:00Z", "Agent", json!({"subagent_type": "explore"})),
                tool("t4", "2026-12-05T08:00:00Z", "Task", json!({"subagent_type": "planner"})),
                tool("t5", "2026-12-05T08:30:00Z", "Agent", json!({"description": "x"})),
                tool("t6", "2026-12-05T08:40:00Z", "Bash", json!({"command": "ls"})),
            ],
        );
        // A forked subagent repeats its parent's message: not a second call.
        write(
            &temp.subagent("p", "s1", "a1"),
            &[tool("t1", "2026-12-04T10:00:00Z", "Skill", json!({"skill": "review"}))],
        );
        let mut index = temp.index();
        index.update().unwrap();
        let now = ms("2026-12-05T12:00:00Z");
        let week = index.tool_uses(now, 7);
        assert_eq!(
            week[0],
            ToolUses {
                kind: ToolKind::Skill,
                name: "review".into(),
                count: 2,
                typed: 0,
                last_used: ms("2026-12-04T10:00:00Z")
            }
        );
        let names: Vec<&str> = week.iter().map(|uses| uses.name.as_str()).collect();
        assert_eq!(names, ["review", "general-purpose", "planner"]);
        assert!(week[1..].iter().all(|uses| uses.kind == ToolKind::Agent && uses.count == 1));
        let month = index.tool_uses(now, 30);
        assert!(month.iter().any(|uses| uses.name == "explore"));
        assert_eq!(serde_json::to_value(&week[0]).unwrap()["kind"], "skill");
        assert_eq!(serde_json::to_value(&week[0]).unwrap()["lastUsed"], ms("2026-12-04T10:00:00Z"));
    }

    #[test]
    fn tells_slash_commands_from_paths() {
        assert_eq!(slash_command("/deploy now"), Some("deploy"));
        assert_eq!(slash_command("  /ops:deploy\nsecond line"), Some("ops:deploy"));
        for prompt in ["", "/", "/ deploy", "deploy", "see /deploy", "/home/me/app", "// comment", "/c\\x"] {
            assert_eq!(slash_command(prompt), None, "{prompt:?}");
        }
    }

    #[test]
    fn adds_skills_typed_as_slash_commands() {
        let temp = Temp::new("typed");
        write(
            &temp.session("p", "s1"),
            &[tool("t1", "2026-12-04T10:00:00Z", "Skill", json!({"skill": "review"}))],
        );
        let prompt = |at: &str, text: &str| {
            let line = json!({"display": text, "timestamp": ms(at), "project": "/home/me/app", "sessionId": "s1"});
            format!("{line}\n")
        };
        let mut index = temp.index();
        index.update().unwrap();
        let now = ms("2026-12-05T12:00:00Z");
        assert_eq!(index.tool_uses(now, 7).len(), 1, "no history file");
        write(
            &temp.config().join("history.jsonl"),
            &[
                prompt("2026-11-01T10:00:00Z", "/review"),
                prompt("2026-12-05T10:00:00Z", "/review the diff"),
                "{\"display\":\"/broken\n".into(),
                "{\"display\":\"/no-time\"}\n".into(),
                prompt("2026-12-03T10:00:00Z", "/ops:deploy"),
                prompt("2026-12-03T11:00:00Z", "  /ops:deploy again"),
                prompt("2026-12-03T12:00:00Z", "/home/me/app is broken"),
                prompt("2026-12-03T13:00:00Z", "run /review please"),
            ],
        );
        let uses = index.tool_uses(now, 7);
        let of = |name: &str| {
            let uses = uses.iter().find(|uses| uses.name == name).unwrap();
            (uses.kind, uses.count, uses.typed, uses.last_used)
        };
        assert_eq!(uses.len(), 2);
        assert_eq!(of("review"), (ToolKind::Skill, 2, 1, ms("2026-12-05T10:00:00Z")));
        assert_eq!(of("ops:deploy"), (ToolKind::Skill, 2, 2, ms("2026-12-03T11:00:00Z")));
        index.set_hidden([SOURCE.to_string()]);
        assert!(index.tool_uses(now, 7).iter().all(|uses| uses.typed == 0), "switched off: not read");
    }

    #[test]
    fn lists_models_without_a_price_by_tokens() {
        let temp = Temp::new("unpriced");
        write(
            &temp.session("p", "s1"),
            &[
                record("m1", "2026-12-05T09:00:00Z", "D:\\x", OPUS, 900, 1),
                record("m2", "2026-12-05T09:01:00Z", "D:\\x", "mystery-a", 10, 1),
                record("m3", "2026-12-05T09:02:00Z", "D:\\x", "mystery-b", 20, 1),
                record("m4", "2026-12-05T09:03:00Z", "D:\\x", "mystery-c", 0, 0),
            ],
        );
        let mut index = temp.index();
        index.update().unwrap();
        assert_eq!(index.unpriced_models(), ["mystery-b", "mystery-a"]);
    }

    #[test]
    fn exports_csv_and_json() {
        let temp = Temp::new("export");
        let cwd = "D:\\a,\"b\"\nc";
        write(
            &temp.session("p", "s1"),
            &[
                record("m1", "2026-12-05T09:00:00Z", cwd, OPUS, 10, 1),
                record("m2", "2026-12-05T10:00:00Z", cwd, OPUS, 5, 1),
                record("m3", "2026-12-04T09:00:00Z", "D:\\plain", "mystery-model", 1, 1),
            ],
        );
        let mut index = temp.index();
        index.update().unwrap();
        let q = query("2026-12-01", "2026-12-31", Grouping::Day);
        let csv = index.export(&q, ExportFormat::Csv, &fixed(0)).unwrap();
        assert!(csv.starts_with("date,project,model,"));
        assert!(csv.contains("2026-12-04,D:\\plain,mystery-model,1,1,0,0,0,2,,1,claude\n"));
        assert!(csv.contains(&format!("2026-12-05,\"D:\\a,\"\"b\"\"\nc\",{OPUS},15,2,0,0,0,17,")));

        let json = index.export(&q, ExportFormat::Json, &fixed(0)).unwrap();
        let rows: Vec<Value> = serde_json::from_str(&json).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["project"], cwd);
        assert_eq!(rows[1]["input"], 15);
        assert_eq!(rows[1]["messages"], 2);
        assert!(rows[0]["estimatedCostUsd"].is_null());

        let file = temp.0.join("out.csv");
        write_export(&file, &csv).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), csv);
        assert!(matches!(serde_json::from_str::<ExportFormat>("\"csv\""), Ok(ExportFormat::Csv)));
    }

    #[test]
    fn compares_a_range_with_the_same_number_of_days_before_it() {
        let temp = Temp::new("previous");
        write(
            &temp.session("p", "s1"),
            &[
                // Before the 7 days of the previous range: counted nowhere.
                record("m0", "2026-11-20T09:00:00Z", "D:\\a", OPUS, 1000, 0),
                // The previous range, 2026-11-24 ..= 2026-11-30.
                record("m1", "2026-11-24T09:00:00Z", "D:\\a", OPUS, 100, 0),
                record("m2", "2026-11-30T23:00:00Z", "D:\\b", OPUS, 100, 0),
                // The range itself.
                record("m3", "2026-12-01T09:00:00Z", "D:\\a", OPUS, 300, 0),
                record("m4", "2026-12-07T09:00:00Z", "D:\\a", OPUS, 0, 0),
            ],
        );
        let mut index = temp.index();
        index.update().unwrap();
        let report = index.report(&query("2026-12-01", "2026-12-07", Grouping::Day), &fixed(0)).unwrap();
        let previous = &report.previous;
        assert_eq!((previous.from.as_str(), previous.to.as_str()), ("2026-11-24", "2026-11-30"));
        assert_eq!((report.total.usage.input, previous.total.usage.input), (300, 200));
        assert!(
            (previous.token_change.unwrap() - 0.5).abs() < 1e-9,
            "300 tokens against 200 is 50% more"
        );
        assert!(
            (previous.cost_change.unwrap() - 0.5).abs() < 1e-9,
            "one model, so the cost changes as the tokens do"
        );
        assert!(
            report
                .series
                .iter()
                .all(|period| period.start >= day_of(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()))
        );

        let filtered = Query {
            project: Some("D:\\a".into()),
            ..query("2026-12-01", "2026-12-07", Grouping::Day)
        };
        let filtered = index.report(&filtered, &fixed(0)).unwrap();
        assert_eq!(filtered.previous.total.usage.input, 100, "the previous range follows the filters");

        let empty = index.report(&query("2026-11-01", "2026-11-03", Grouping::Day), &fixed(0)).unwrap();
        assert_eq!(
            (empty.previous.cost_change, empty.previous.token_change),
            (None, None),
            "nothing before to compare with"
        );
        assert_eq!(change(Some(1.0), Some(0.0)), None);
        assert_eq!(change(None, Some(2.0)), None);
    }

    #[test]
    fn filters_a_report_by_project_model_and_agent() {
        let temp = Temp::new("filters");
        write(
            &temp.session("p", "s1"),
            &[
                record("m1", "2026-12-05T09:00:00Z", "D:\\a", OPUS, 100, 0),
                record("m2", "2026-12-05T09:05:00Z", "D:\\b", "mystery-b", 50, 0),
            ],
        );
        write(
            &temp.session("p", "s2"),
            &[record("m3", "2026-12-05T10:00:00Z", "D:\\a", OPUS, 10, 0)],
        );
        let mut index = temp.index();
        index.update().unwrap();
        let base = query("2026-12-01", "2026-12-31", Grouping::Day);
        let with = |patch: fn(&mut Query)| {
            let mut q = base.clone();
            patch(&mut q);
            index.report(&q, &fixed(0)).unwrap()
        };
        let all = with(|_| {});
        let a = with(|q| q.project = Some("D:\\a".into()));
        let b = with(|q| q.project = Some("D:\\b".into()));
        assert_eq!((a.total.usage.input, b.total.usage.input), (110, 50));
        assert_eq!(
            a.total.usage.input + b.total.usage.input,
            all.total.usage.input,
            "the filtered parts add up to the whole"
        );
        assert_eq!((a.projects.len(), a.models.len(), a.session_count), (1, 1, 2));
        assert_eq!(a.models[0].name, OPUS);

        let mystery = with(|q| q.model = Some("mystery-b".into()));
        assert_eq!((mystery.total.usage.input, mystery.session_count), (50, 1));
        assert_eq!(mystery.sessions[0].session_id, "s1");
        let both = with(|q| {
            q.project = Some("D:\\a".into());
            q.model = Some("mystery-b".into());
        });
        assert_eq!(both.total.messages, 0);
        assert_eq!(with(|q| q.agent = Some("claude".into())).total, all.total);
        assert_eq!(with(|q| q.agent = Some("codex".into())).total.messages, 0);

        let only_b = Query {
            project: Some("D:\\b".into()),
            ..base.clone()
        };
        let csv = index.export(&only_b, ExportFormat::Csv, &fixed(0)).unwrap();
        assert_eq!(csv.lines().count(), 2, "{csv}");
        assert!(csv.contains("D:\\b,mystery-b,"));
        let parsed: Query = serde_json::from_value(json!({"from": "2026-12-01", "to": "2026-12-31", "group": "day"})).unwrap();
        assert_eq!(parsed, base, "a query without filters still reads");
    }

    #[test]
    fn keeps_exported_text_from_running_as_a_formula() {
        assert_eq!(csv_field("=1+1"), "'=1+1");
        assert_eq!(csv_field("+1"), "'+1");
        assert_eq!(csv_field("-2+3"), "'-2+3");
        assert_eq!(csv_field("@SUM(A1)"), "'@SUM(A1)");
        assert_eq!(csv_field("\t=1"), "'\t=1");
        assert_eq!(csv_field("\r=1"), "\"'\r=1\"");
        assert_eq!(
            csv_field("=HYPERLINK(\"http://x\",\"y\")"),
            "\"'=HYPERLINK(\"\"http://x\"\",\"\"y\"\")\""
        );
        // Only the first character makes a formula.
        assert_eq!(csv_field("D:\\work\\a=b"), "D:\\work\\a=b");
        assert_eq!(csv_field("/home/me/-x"), "/home/me/-x");
        assert_eq!(csv_field("claude-opus-4-8"), "claude-opus-4-8");
        assert_eq!(csv_field(""), "");

        // In an export the folder and the model are guarded; the numbers, which the export writes itself, are not.
        let temp = Temp::new("formula");
        write(
            &temp.session("p", "s1"),
            &[record("m1", "2026-12-05T09:00:00Z", "=cmd|' /C calc'!A0", "@model", 10, 1)],
        );
        let mut index = temp.index();
        index.update().unwrap();
        let q = query("2026-12-01", "2026-12-31", Grouping::Day);
        let csv = index.export(&q, ExportFormat::Csv, &fixed(0)).unwrap();
        assert!(
            csv.ends_with("\n2026-12-05,'=cmd|' /C calc'!A0,'@model,10,1,0,0,0,11,,1,claude\n"),
            "{csv}"
        );
        let json = index.export(&q, ExportFormat::Json, &fixed(0)).unwrap();
        let rows: Vec<Value> = serde_json::from_str(&json).unwrap();
        assert_eq!(rows[0]["project"], "=cmd|' /C calc'!A0", "JSON is data, not a sheet");
    }

    #[test]
    fn lists_the_most_expensive_sessions() {
        let temp = Temp::new("sessions");
        for n in 1..=22u64 {
            let at = format!("2026-12-05T{:02}:00:00Z", n % 24);
            write(
                &temp.session("p", &format!("s{n:02}")),
                &[record(&format!("m{n}"), &at, &format!("D:\\p{n}"), OPUS, n * 1000, 0)],
            );
        }
        let mut index = temp.index();
        index.update().unwrap();
        let report = index.report(&query("2026-12-05", "2026-12-05", Grouping::Day), &fixed(0)).unwrap();
        assert_eq!(report.sessions.len(), 20);
        assert_eq!(report.session_count, 22);
        let ids: Vec<&str> = report.sessions.iter().take(3).map(|session| session.session_id.as_str()).collect();
        assert_eq!(ids, ["s22", "s21", "s20"]);
        assert_eq!(report.sessions[0].project, "D:\\p22");
        assert_eq!(report.sessions[0].first_at, ms("2026-12-05T22:00:00Z"));
        assert_eq!(report.projects[0].name, "D:\\p22");
        assert_eq!(report.projects.len(), 22);
        let value = serde_json::to_value(&report).unwrap();
        assert!(value["sessions"][0]["sessionId"].is_string());
        assert!(value["heatmap"]["cost"][5].is_array());
    }

    #[test]
    fn local_time_parts() {
        assert_eq!(
            LocalTime::from_local_ms(0),
            LocalTime {
                day: 0,
                weekday: 3,
                hour: 0
            }
        );
        assert_eq!(
            LocalTime::from_local_ms(-1),
            LocalTime {
                day: -1,
                weekday: 2,
                hour: 23
            }
        );
        let saturday = fixed(0)(ms("2026-12-05T09:30:00Z"));
        assert_eq!((saturday.weekday, saturday.hour), (5, 9));
        let now = ms("2026-12-05T12:00:00Z");
        assert!((local_time(now).day - fixed(0)(now).day).abs() <= 1);
    }
}
