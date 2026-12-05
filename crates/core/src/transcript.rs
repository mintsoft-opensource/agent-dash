use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use crate::pricing::{Usage, cost_usd};

pub const MAX_EVENTS: usize = 400;
/// Context window of a model without the 1M-token option.
pub const CONTEXT_WINDOW: u64 = 200_000;
pub const CONTEXT_WINDOW_1M: u64 = 1_000_000;
/// Owner number of the session's own transcript. Subagent transcripts get 1, 2, … from the monitor.
pub const MAIN: u32 = 0;
const MAX_TEXT: usize = 280;
const SUMMARY_KEYS: &[&str] = &[
    "description",
    "command",
    "file_path",
    "path",
    "pattern",
    "url",
    "query",
    "prompt",
    "skill",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    Prompt,
    Reply,
    Tool,
    Compact,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub at: Option<u64>,
    pub kind: EventKind,
    pub text: String,
}

pub struct Tail {
    path: PathBuf,
    offset: u64,
    pending: Vec<u8>,
}

impl Tail {
    pub fn new(path: PathBuf) -> Self {
        Tail {
            path,
            offset: 0,
            pending: Vec::new(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Feeds complete lines written since the last call, at most `max_bytes` per call so a huge file is caught up over
    /// several calls. Returns `true` without reading if the file shrank: the caller must drop what it built and call again.
    pub fn read_new(&mut self, max_bytes: u64, mut on_line: impl FnMut(&[u8])) -> io::Result<bool> {
        let len = fs::metadata(&self.path)?.len();
        if len < self.offset {
            self.offset = 0;
            self.pending.clear();
            return Ok(true);
        }
        if len == self.offset {
            return Ok(false);
        }
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut reader = BufReader::with_capacity(1 << 20, file.take((len - self.offset).min(max_bytes.max(1))));
        let mut line = std::mem::take(&mut self.pending);
        let result = loop {
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => break Ok(false),
                Ok(read) => {
                    self.offset += read as u64;
                    if line.last() == Some(&b'\n') {
                        on_line(&line);
                        line.clear();
                    }
                }
                Err(error) => break Err(error),
            }
        };
        self.pending = line;
        result
    }

    #[cfg(test)]
    fn caught_up(&self) -> bool {
        fs::metadata(&self.path).is_ok_and(|meta| meta.len() <= self.offset)
    }
}

/// Reads an optional field without failing the whole record when its type is not the expected one.
pub(crate) fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned>(deserializer: D) -> Result<Option<T>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<String>,
    #[serde(rename = "gitBranch")]
    git_branch: Option<String>,
    #[serde(rename = "aiTitle")]
    ai_title: Option<String>,
    #[serde(rename = "isMeta")]
    is_meta: Option<bool>,
    #[serde(rename = "isSidechain")]
    is_sidechain: Option<bool>,
    subtype: Option<String>,
    #[serde(default, rename = "requestedModel", deserialize_with = "lenient")]
    requested_model: Option<String>,
    #[serde(default, rename = "compactMetadata", deserialize_with = "lenient")]
    compact_metadata: Option<CompactMetadata>,
    #[serde(default, rename = "permissionMode", deserialize_with = "lenient")]
    permission_mode: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    effort: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    content: Option<String>,
    #[serde(default, rename = "lastPrompt", deserialize_with = "lenient")]
    last_prompt: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct CompactMetadata {
    #[serde(default, rename = "postTokens", deserialize_with = "lenient")]
    post_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    usage: Option<RawUsage>,
    content: Option<Content>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Blocks(Vec<Block>),
}

#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: Option<String>,
    text: Option<String>,
    name: Option<String>,
    input: Option<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Deserialize)]
struct RawUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
    cache_creation: Option<CacheCreation>,
}

#[derive(Deserialize)]
struct CacheCreation {
    #[serde(default)]
    ephemeral_5m_input_tokens: u64,
    #[serde(default)]
    ephemeral_1h_input_tokens: u64,
}

impl RawUsage {
    /// Tokens the model read for this message: what the conversation occupies in the context window.
    fn context(&self) -> u64 {
        let split = self
            .cache_creation
            .as_ref()
            .map_or(0, |split| split.ephemeral_5m_input_tokens + split.ephemeral_1h_input_tokens);
        self.input_tokens + self.cache_read_input_tokens + self.cache_creation_input_tokens.max(split)
    }

    fn usage(&self) -> Usage {
        let (write_5m, write_1h) = match &self.cache_creation {
            Some(split) if split.ephemeral_5m_input_tokens + split.ephemeral_1h_input_tokens > 0 => {
                (split.ephemeral_5m_input_tokens, split.ephemeral_1h_input_tokens)
            }
            _ => (self.cache_creation_input_tokens, 0),
        };
        Usage {
            input: self.input_tokens,
            output: self.output_tokens,
            cache_read: self.cache_read_input_tokens,
            cache_write_5m: write_5m,
            cache_write_1h: write_1h,
        }
    }
}

struct Counted {
    owner: u32,
    model: String,
    usage: Usage,
}

/// Usage of one transcript file of the session.
#[derive(Default)]
struct Account {
    by_model: HashMap<String, Usage>,
    model: Option<String>,
    last_activity: Option<u64>,
}

/// What one transcript file (the session's own or a subagent's) added to the session.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Share {
    pub usage: Usage,
    pub cost: Option<f64>,
    pub cost_partial: bool,
    pub model: Option<String>,
    pub last_activity: Option<u64>,
}

fn price(by_model: &HashMap<String, Usage>, total: &mut Option<f64>, partial: &mut bool) {
    for (model, usage) in by_model {
        match cost_usd(model, usage) {
            Some(cost) => *total.get_or_insert(0.0) += cost,
            None => *partial |= !usage.is_empty(),
        }
    }
}

/// Aggregates one session's transcripts. Claude Code writes one record per content block and repeats the
/// message's usage on each, so usage is keyed by message id and the last copy wins. A message that shows up in
/// two files (a forked subagent repeats its parent's) stays with the file that reported it first.
#[derive(Default)]
pub struct Stats {
    messages: HashMap<String, Counted>,
    accounts: HashMap<u32, Account>,
    pub model: Option<String>,
    pub title: Option<String>,
    pub branch: Option<String>,
    pub last_activity: Option<u64>,
    pub prompts: u32,
    pub tools: u32,
    /// Context size after the latest main-chain reply, or right after a compaction. An estimate from reported usage.
    pub context_tokens: Option<u64>,
    extended_context: bool,
    pub permission_mode: Option<String>,
    pub effort: Option<String>,
    /// The latest "while you were away" recap Claude Code wrote into the transcript.
    pub away_summary: Option<String>,
    pub last_prompt: Option<String>,
    pub events: VecDeque<Event>,
}

impl Stats {
    pub fn usage(&self) -> Usage {
        let mut total = Usage::default();
        for account in self.accounts.values() {
            account.by_model.values().for_each(|usage| total.add(usage));
        }
        total
    }

    /// Estimated cost and whether some usage came from a model without a known price.
    pub fn cost(&self) -> (Option<f64>, bool) {
        let (mut total, mut partial) = (None, false);
        for account in self.accounts.values() {
            price(&account.by_model, &mut total, &mut partial);
        }
        (total, partial)
    }

    /// Usage, estimated cost, latest model and last activity of one file of the session.
    pub fn share(&self, owner: u32) -> Share {
        let Some(account) = self.accounts.get(&owner) else {
            return Share::default();
        };
        let mut share = Share {
            model: account.model.clone(),
            last_activity: account.last_activity,
            ..Share::default()
        };
        account.by_model.values().for_each(|usage| share.usage.add(usage));
        price(&account.by_model, &mut share.cost, &mut share.cost_partial);
        share
    }

    /// Everything the subagent files added: the session total minus the session's own transcript.
    pub fn subagents_share(&self) -> Share {
        let mut share = Share::default();
        for account in self
            .accounts
            .iter()
            .filter(|(owner, _)| **owner != MAIN)
            .map(|(_, account)| account)
        {
            account.by_model.values().for_each(|usage| share.usage.add(usage));
            price(&account.by_model, &mut share.cost, &mut share.cost_partial);
        }
        share
    }

    /// Drops what one file added, before it is read again from the start.
    pub fn forget(&mut self, owner: u32) {
        self.messages.retain(|_, counted| counted.owner != owner);
        self.accounts.remove(&owner);
    }

    /// 200k tokens, or 1M once the session asked for a `[1m]` model or was seen above 200k.
    pub fn context_window(&self) -> u64 {
        context_window(self.context_tokens.unwrap_or(0), self.extended_context)
    }

    /// Reads one transcript line. `owner` is [`MAIN`] for the session's own file; only that file feeds the timeline.
    pub fn ingest(&mut self, raw: &[u8], owner: u32) {
        let Ok(line) = serde_json::from_slice::<Line>(raw) else {
            return;
        };
        let main = owner == MAIN;
        let at = line.timestamp.as_deref().and_then(parse_timestamp);
        let kind = line.kind.as_deref().unwrap_or_default();
        if let Some(at) = at {
            let account = self.accounts.entry(owner).or_default();
            account.last_activity = Some(account.last_activity.map_or(at, |last| last.max(at)));
        }
        if main {
            if let Some(at) = at {
                self.last_activity = Some(self.last_activity.map_or(at, |last| last.max(at)));
            }
            if let Some(branch) = line.git_branch.filter(|branch| !branch.is_empty() && branch != "HEAD") {
                self.branch = Some(branch);
            }
        }
        match kind {
            "assistant" => {
                let timeline = main && line.is_sidechain != Some(true);
                if timeline && line.requested_model.as_deref().is_some_and(is_1m_model) {
                    self.extended_context = true;
                }
                if timeline && line.effort.is_some() {
                    self.effort = line.effort;
                }
                self.assistant(line.message, at, owner, timeline)
            }
            "user" if main && line.is_sidechain != Some(true) => {
                if line.permission_mode.is_some() {
                    self.permission_mode = line.permission_mode;
                }
                if line.is_meta != Some(true) {
                    self.user(line.message, at)
                }
            }
            "permission-mode" if main && line.permission_mode.is_some() => self.permission_mode = line.permission_mode,
            "last-prompt" if main => {
                if let Some(prompt) = line.last_prompt.as_deref().map(clip).filter(|prompt| !prompt.is_empty()) {
                    self.last_prompt = Some(prompt);
                }
            }
            "system" if main && line.subtype.as_deref() == Some("away_summary") => {
                if let Some(summary) = line.content.as_deref().map(clip).filter(|summary| !summary.is_empty()) {
                    self.away_summary = Some(summary);
                }
            }
            "ai-title" if main => self.title = line.ai_title.filter(|title| !title.trim().is_empty()),
            "system" if main && line.subtype.as_deref() == Some("compact_boundary") => {
                self.context_tokens = line.compact_metadata.and_then(|meta| meta.post_tokens);
                self.push(Event {
                    at,
                    kind: EventKind::Compact,
                    text: "Conversation compacted".into(),
                })
            }
            _ => {}
        }
    }

    fn assistant(&mut self, message: Option<Message>, at: Option<u64>, owner: u32, timeline: bool) {
        let Some(message) = message else { return };
        let model = message.model.unwrap_or_default();
        if let (Some(id), Some(raw)) = (message.id, message.usage)
            && !model.is_empty()
            && model != "<synthetic>"
        {
            let usage = raw.usage();
            if self.messages.get(&id).is_none_or(|counted| counted.owner == owner) {
                let counted = Counted {
                    owner,
                    model: model.clone(),
                    usage,
                };
                let account = self.accounts.entry(owner).or_default();
                if let Some(old) = self.messages.insert(id, counted) {
                    account.by_model.entry(old.model).or_default().sub(&old.usage);
                }
                account.by_model.entry(model.clone()).or_default().add(&usage);
                account.model = Some(model.clone());
            }
            if timeline {
                let context = raw.context();
                self.context_tokens = Some(context);
                self.extended_context |= context > CONTEXT_WINDOW || is_1m_model(&model);
                self.model = Some(model);
            }
        }
        if !timeline {
            return;
        }
        let Some(Content::Blocks(blocks)) = message.content else { return };
        for block in blocks {
            match block.kind.as_deref() {
                Some("text") => {
                    if let Some(text) = block.text.as_deref().map(clip).filter(|text| !text.is_empty()) {
                        self.push(Event {
                            at,
                            kind: EventKind::Reply,
                            text,
                        });
                    }
                }
                Some("tool_use") => {
                    self.tools += 1;
                    let name = block.name.unwrap_or_else(|| "tool".into());
                    let detail = block.input.as_ref().and_then(summarize_input);
                    let text = detail.map_or_else(|| name.clone(), |detail| clip(&format!("{name} · {detail}")));
                    self.push(Event {
                        at,
                        kind: EventKind::Tool,
                        text,
                    });
                }
                _ => {}
            }
        }
    }

    fn user(&mut self, message: Option<Message>, at: Option<u64>) {
        let text = match message.and_then(|message| message.content) {
            Some(Content::Text(text)) => text,
            Some(Content::Blocks(blocks)) => {
                if blocks.iter().any(|block| block.kind.as_deref() == Some("tool_result")) {
                    return;
                }
                blocks.into_iter().filter_map(|block| block.text).collect::<Vec<_>>().join(" ")
            }
            None => return,
        };
        let text = clip(&text);
        if text.is_empty() {
            return;
        }
        self.prompts += 1;
        self.last_prompt = Some(text.clone());
        self.push(Event {
            at,
            kind: EventKind::Prompt,
            text,
        });
    }

    fn push(&mut self, event: Event) {
        if self.events.len() == MAX_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }
}

fn is_1m_model(model: &str) -> bool {
    model.contains("[1m]")
}

pub(crate) fn context_window(tokens: u64, extended: bool) -> u64 {
    if extended || tokens > CONTEXT_WINDOW {
        CONTEXT_WINDOW_1M
    } else {
        CONTEXT_WINDOW
    }
}

fn summarize_input(input: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    SUMMARY_KEYS.iter().find_map(|key| {
        input
            .get(*key)?
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    })
}

fn clip(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= MAX_TEXT {
        return flat;
    }
    let mut cut: String = flat.chars().take(MAX_TEXT - 1).collect();
    cut.push('…');
    cut
}

/// Parses `YYYY-MM-DDTHH:MM:SS(.fff)Z` into Unix milliseconds.
pub(crate) fn parse_timestamp(value: &str) -> Option<u64> {
    let bytes = value.as_bytes();
    if bytes.len() < 20 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let number = |range: std::ops::Range<usize>| value.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    let rest = &value[19..];
    let millis = match rest.strip_prefix('.') {
        Some(fraction) => {
            let digits: String = fraction.chars().take_while(char::is_ascii_digit).collect();
            if digits.is_empty() {
                return None;
            }
            format!("{digits:0<3}")[..3].parse::<i64>().ok()?
        }
        None => 0,
    };
    if !rest.ends_with('Z') || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (y, m) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(((days * 24 + hour) * 60 + minute) * 60 * 1000 + second * 1000 + millis).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn assistant(id: &str, model: &str, output: u64, block: &str) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"2026-12-05T09:25:39.258Z","gitBranch":"main","message":{{"id":"{id}","model":"{model}","usage":{{"input_tokens":2,"output_tokens":{output},"cache_read_input_tokens":100,"cache_creation_input_tokens":40,"cache_creation":{{"ephemeral_5m_input_tokens":0,"ephemeral_1h_input_tokens":40}}}},"content":[{block}]}}}}"#
        )
    }

    #[test]
    fn parses_timestamps() {
        assert_eq!(parse_timestamp("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_timestamp("2026-12-05T09:25:39.258Z"), Some(1_796_462_739_258));
        assert_eq!(parse_timestamp("2024-02-29T12:00:00.5Z"), Some(1_709_208_000_500));
        assert_eq!(parse_timestamp("2026-12-05 09:25:39Z"), None);
        assert_eq!(parse_timestamp("garbage"), None);
    }

    #[test]
    fn counts_each_message_once() {
        let mut stats = Stats::default();
        stats.ingest(
            assistant("m1", "claude-opus-5-5", 441, r#"{"type":"thinking","thinking":""}"#).as_bytes(),
            MAIN,
        );
        stats.ingest(
            assistant(
                "m1",
                "claude-opus-5-5",
                441,
                r#"{"type":"tool_use","name":"Bash","input":{"command":"ls -la","description":"List files"}}"#,
            )
            .as_bytes(),
            MAIN,
        );
        stats.ingest(
            assistant("m2", "claude-opus-5-5", 10, r#"{"type":"text","text":"Done.\n\nAll good"}"#).as_bytes(),
            MAIN,
        );
        let usage = stats.usage();
        assert_eq!(usage.output, 451);
        assert_eq!(usage.input, 4);
        assert_eq!(usage.cache_read, 200);
        assert_eq!(usage.cache_write_1h, 80);
        assert_eq!(usage.cache_write_5m, 0);
        assert_eq!(stats.tools, 1);
        assert_eq!(stats.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(stats.branch.as_deref(), Some("main"));
        let texts: Vec<_> = stats.events.iter().map(|event| (event.kind, event.text.as_str())).collect();
        assert_eq!(
            texts,
            vec![(EventKind::Tool, "Bash · List files"), (EventKind::Reply, "Done. All good")]
        );
        assert!(stats.cost().0.unwrap() > 0.0);
    }

    #[test]
    fn records_prompts_titles_and_compactions_but_skips_meta_and_tool_results() {
        let mut stats = Stats::default();
        let lines = [
            r#"{"type":"user","timestamp":"2026-12-05T09:00:00Z","message":{"role":"user","content":"Fix   the login bug"}}"#,
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"hidden"}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"x","content":"secret output"}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"and add a test"}]}}"#,
            r#"{"type":"ai-title","aiTitle":"Login bug fix","sessionId":"s"}"#,
            r#"{"type":"system","subtype":"compact_boundary","timestamp":"2026-12-05T10:00:00Z"}"#,
            r#"{"type":"attachment","attachment":{"type":"user"}}"#,
            "not json",
        ];
        lines.iter().for_each(|line| stats.ingest(line.as_bytes(), MAIN));
        assert_eq!(stats.prompts, 2);
        assert_eq!(stats.title.as_deref(), Some("Login bug fix"));
        let kinds: Vec<_> = stats.events.iter().map(|event| event.kind).collect();
        assert_eq!(kinds, vec![EventKind::Prompt, EventKind::Prompt, EventKind::Compact]);
        assert_eq!(stats.events[0].text, "Fix the login bug");
        assert_eq!(stats.last_activity, parse_timestamp("2026-12-05T10:00:00Z"));
        assert!(
            !stats
                .events
                .iter()
                .any(|event| event.text.contains("secret") || event.text.contains("hidden"))
        );
    }

    fn main_reply(id: &str, input: u64, cache_read: u64, cache_write: u64, extra: &str) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"2026-12-05T09:25:39Z"{extra},"message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":{input},"output_tokens":900,"cache_read_input_tokens":{cache_read},"cache_creation_input_tokens":{cache_write}}},"content":[{{"type":"text","text":"ok"}}]}}}}"#
        )
    }

    #[test]
    fn tracks_the_context_size_across_a_compaction() {
        let mut stats = Stats::default();
        assert_eq!((stats.context_tokens, stats.context_window()), (None, CONTEXT_WINDOW));
        stats.ingest(main_reply("m1", 10, 40_000, 2_000, "").as_bytes(), MAIN);
        assert_eq!(stats.context_tokens, Some(42_010));
        stats.ingest(main_reply("m2", 12, 150_000, 8_000, "").as_bytes(), MAIN);
        stats.ingest(main_reply("m2", 12, 150_000, 8_000, "").as_bytes(), MAIN);
        assert_eq!(
            stats.context_tokens,
            Some(158_012),
            "a repeated record of the same message changes nothing"
        );
        assert_eq!(stats.context_window(), CONTEXT_WINDOW);
        stats.ingest(main_reply("side", 5, 900_000, 0, r#","isSidechain":true"#).as_bytes(), MAIN);
        stats.ingest(main_reply("sub", 5, 900_000, 0, "").as_bytes(), 1);
        assert_eq!(stats.context_tokens, Some(158_012), "sidechain and subagent replies do not count");
        stats.ingest(
            br#"{"type":"system","subtype":"compact_boundary","timestamp":"2026-12-05T10:00:00Z","compactMetadata":{"trigger":"auto","preTokens":158012,"postTokens":21000}}"#, MAIN,
        );
        assert_eq!(stats.context_tokens, Some(21_000), "a compaction resets the gauge to what was kept");
        stats.ingest(main_reply("m3", 8, 20_000, 3_500, "").as_bytes(), MAIN);
        assert_eq!(stats.context_tokens, Some(23_508));
        assert_eq!(stats.context_window(), CONTEXT_WINDOW);
        stats.ingest(
            br#"{"type":"system","subtype":"compact_boundary","compactMetadata":"unreadable"}"#,
            MAIN,
        );
        assert_eq!(
            stats.context_tokens, None,
            "without postTokens the size is unknown until the next reply"
        );
    }

    #[test]
    fn widens_the_context_window_for_1m_sessions() {
        assert_eq!(context_window(150_000, false), CONTEXT_WINDOW);
        assert_eq!(context_window(200_001, false), CONTEXT_WINDOW_1M);
        assert_eq!(context_window(10, true), CONTEXT_WINDOW_1M);
        let mut asked = Stats::default();
        asked.ingest(
            main_reply("m1", 10, 5_000, 0, r#","requestedModel":"claude-opus-5-5[1m]""#).as_bytes(),
            MAIN,
        );
        assert_eq!(asked.context_window(), CONTEXT_WINDOW_1M);
        let mut grew = Stats::default();
        grew.ingest(main_reply("m1", 10, 320_000, 0, "").as_bytes(), MAIN);
        grew.ingest(
            br#"{"type":"system","subtype":"compact_boundary","compactMetadata":{"postTokens":30000}}"#,
            MAIN,
        );
        assert_eq!((grew.context_tokens, grew.context_window()), (Some(30_000), CONTEXT_WINDOW_1M));
        let mut odd = Stats::default();
        odd.ingest(main_reply("m1", 10, 5_000, 0, r#","requestedModel":{"id":7}"#).as_bytes(), MAIN);
        assert_eq!(odd.context_tokens, Some(5_010), "an unexpected field type does not drop the record");
    }

    #[test]
    fn reads_mode_effort_and_the_recap() {
        let mut stats = Stats::default();
        let reply = main_reply("m1", 1, 2, 3, r#","effort":"high""#);
        let lines = [
            r#"{"type":"permission-mode","permissionMode":"default","sessionId":"s"}"#,
            r#"{"type":"user","permissionMode":"bypassPermissions","message":{"role":"user","content":"ship it"}}"#,
            reply.as_str(),
            r#"{"type":"system","subtype":"away_summary","content":"You were   fixing the login bug.","isMeta":true}"#,
            r#"{"type":"system","subtype":"away_summary","content":["not","text"]}"#,
            r#"{"type":"last-prompt","lastPrompt":"ship it now","leafUuid":"u","sessionId":"s"}"#,
            r#"{"type":"last-prompt","leafUuid":"u","sessionId":"s"}"#,
        ];
        lines.iter().for_each(|line| stats.ingest(line.as_bytes(), MAIN));
        assert_eq!(stats.permission_mode.as_deref(), Some("bypassPermissions"));
        assert_eq!(stats.effort.as_deref(), Some("high"));
        assert_eq!(stats.away_summary.as_deref(), Some("You were fixing the login bug."));
        assert_eq!(stats.last_prompt.as_deref(), Some("ship it now"));
        stats.ingest(main_reply("m2", 1, 2, 3, r#","effort":{"level":3}"#).as_bytes(), MAIN);
        assert_eq!(stats.effort.as_deref(), Some("high"), "an unreadable effort keeps the last one");
        assert_eq!(stats.usage().output, 1800);
    }

    #[test]
    fn keeps_a_repeated_message_with_the_file_that_reported_it_first() {
        let mut stats = Stats::default();
        stats.ingest(assistant("m1", "claude-opus-5-5", 5, "").as_bytes(), MAIN);
        stats.ingest(assistant("a1", "claude-haiku-5-5", 7, "").as_bytes(), 1);
        stats.ingest(assistant("a1", "claude-haiku-5-5", 7, "").as_bytes(), 2);
        stats.ingest(assistant("b1", "claude-sonnet-5-5", 11, "").as_bytes(), 2);
        assert_eq!(
            (
                stats.share(MAIN).usage.output,
                stats.share(1).usage.output,
                stats.share(2).usage.output
            ),
            (5, 7, 11)
        );
        assert_eq!(stats.usage().output, 23);
        let subagents = stats.subagents_share();
        assert_eq!(subagents.usage.output, 18);
        let apart = stats.share(1).cost.unwrap() + stats.share(2).cost.unwrap();
        assert!((subagents.cost.unwrap() - apart).abs() < 1e-12);
        assert_eq!(stats.share(2).model.as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(stats.share(2).last_activity, parse_timestamp("2026-12-05T09:25:39.258Z"));
        assert_eq!(stats.share(9), Share::default());
        stats.forget(1);
        assert_eq!(stats.usage().output, 16);
        stats.ingest(assistant("a1", "claude-haiku-5-5", 7, "").as_bytes(), 2);
        assert_eq!(
            stats.share(2).usage.output,
            18,
            "a forgotten file frees its messages for the next reader"
        );
    }

    #[test]
    fn subagent_usage_counts_without_touching_the_timeline() {
        let mut stats = Stats::default();
        stats.ingest(
            assistant("a1", "claude-haiku-5-5", 7, r#"{"type":"text","text":"sub reply"}"#).as_bytes(),
            1,
        );
        assert_eq!(stats.usage().output, 7);
        assert!(stats.events.is_empty());
        assert_eq!(stats.model, None);
    }

    #[test]
    fn unknown_models_make_the_cost_partial() {
        let mut stats = Stats::default();
        stats.ingest(
            assistant("x", "some-future-model", 5, r#"{"type":"text","text":"hi"}"#).as_bytes(),
            MAIN,
        );
        assert_eq!(stats.cost(), (None, true));
        stats.ingest(
            assistant("y", "claude-sonnet-5-5", 5, r#"{"type":"text","text":"hi"}"#).as_bytes(),
            MAIN,
        );
        let (cost, partial) = stats.cost();
        assert!(cost.is_some() && partial);
    }

    #[test]
    fn clips_long_text() {
        let long = "word ".repeat(200);
        let clipped = clip(&long);
        assert_eq!(clipped.chars().count(), MAX_TEXT);
        assert!(clipped.ends_with('…'));
    }

    #[test]
    fn tails_only_complete_new_lines() {
        let dir = std::env::temp_dir().join(format!("agent-gui-tail-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.jsonl");
        fs::write(&path, "one\ntw").unwrap();
        let mut tail = Tail::new(path.clone());
        let mut seen: Vec<String> = Vec::new();
        let read = |tail: &mut Tail, seen: &mut Vec<String>, budget: u64| {
            tail.read_new(budget, |line| seen.push(String::from_utf8_lossy(line).trim().to_string()))
                .unwrap()
        };
        assert!(!read(&mut tail, &mut seen, u64::MAX));
        assert_eq!(seen, vec!["one"]);
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"o\nthree\n")
            .unwrap();
        read(&mut tail, &mut seen, 4);
        assert_eq!(seen, vec!["one", "two"], "a small budget stops early");
        assert!(!tail.caught_up());
        read(&mut tail, &mut seen, u64::MAX);
        assert_eq!(seen, vec!["one", "two", "three"]);
        assert!(tail.caught_up());
        fs::write(&path, "new\n").unwrap();
        assert!(
            read(&mut tail, &mut seen, u64::MAX),
            "a shrunk file reports a reset without reading"
        );
        assert_eq!(seen.len(), 3);
        assert!(!read(&mut tail, &mut seen, u64::MAX));
        assert_eq!(seen.last().map(String::as_str), Some("new"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
