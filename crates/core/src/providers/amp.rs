//! Amp: one JSON document per thread, `threads/T-<id>.json` under `$AMP_DATA_DIR` (a comma-separated list, the first
//! folder counts) or `~/.local/share/amp` on every OS. A thread is `{id, messages[], usageLedger?.events[]}`.
//!
//! Amp is closed source. Everything here rests on third-party parsers only: ccusage (`rust/adapters/amp`, paths and
//! field names) and CodeBurn (`src/providers/amp.ts`, `docs/providers/amp.md`), both written against real thread
//! files. Nothing was checked on a machine with Amp installed.
//! - Usage: when the thread has a ledger, each `usageLedger.events[]` entry `{id, timestamp, model, tokens{input,
//!   output, total}, toMessageId}` is one call; its cache tokens are on the message it billed
//!   (`messages[].messageId` → `usage.cacheCreationInputTokens` / `cacheReadInputTokens`). Without a ledger every
//!   assistant message's `usage{model, timestamp, inputTokens, outputTokens, cacheCreationInputTokens,
//!   cacheReadInputTokens, totalTokens}` is one call. `inputTokens` / `tokens.input` exclude the cache, and what
//!   `total` holds beyond input, output and cache counts as output, as both parsers do. `credits` is never read.
//! - The thread file carries no working folder (both parsers say so), and Amp keeps the thread on its server as
//!   well. So no thread is ever reported as running: Amp threads only appear as ended sessions with their usage,
//!   their prompts and the replies' text. Tool calls are not read: neither parser knows their shape.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::common::{DocReader, file_stamp, files_in, number_at, text_at, time_ms};
use super::{Archived, Live, ProcessTable, Provider, Reader, Source};
use crate::pricing::Usage;
use crate::transcript::Stats;

pub const ID: &str = "amp";

/// The text of a message: a string, or the `text` of its blocks.
fn message_text(message: &Value) -> String {
    match message.get("content") {
        Some(Value::String(text)) => text.trim().to_string(),
        Some(Value::Array(blocks)) => {
            let texts: Vec<&str> = blocks
                .iter()
                .filter_map(|block| block.get("text")?.as_str())
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .collect();
            texts.join(" ")
        }
        _ => String::new(),
    }
}

fn is_assistant(message: &Value) -> bool {
    text_at(message, &["role"]) == Some("assistant")
}

/// One counted call: what `total` holds beyond the four counts is output the record does not name otherwise.
fn usage(input: u64, output: u64, cache_write: u64, cache_read: u64, total: u64) -> Option<Usage> {
    let named = input + output + cache_write + cache_read;
    let usage = Usage {
        input,
        output: output + total.saturating_sub(named),
        cache_read,
        cache_write_5m: cache_write,
        ..Usage::default()
    };
    (!usage.is_empty()).then_some(usage)
}

/// Counts one call; its context is everything it sent.
fn count_call(key: &str, model: &str, usage: Usage, at: Option<u64>, sink: &mut Stats) {
    sink.touch(at);
    sink.add_usage(key, model, usage, at);
    sink.set_context(usage.input + usage.cache_read + usage.cache_write_5m, None, at);
}

/// Reads a thread document into `sink`.
fn parse(bytes: &[u8], sink: &mut Stats) {
    let Ok(thread) = serde_json::from_slice::<Value>(bytes) else {
        return;
    };
    let messages: Vec<&Value> = thread
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|message| message.is_object())
        .collect();
    for message in &messages {
        let at = message.get("timestamp").and_then(time_ms);
        sink.touch(at);
        let text = message_text(message);
        match text_at(message, &["role"]).unwrap_or_default() {
            "user" if !text.is_empty() => sink.prompt(at, &text),
            "assistant" => sink.reply(at, &text),
            _ => {}
        }
    }

    if let Some(events) = thread.get("usageLedger").and_then(|ledger| ledger.get("events")?.as_array()) {
        // Cache tokens of every assistant message, by its number.
        let cache: HashMap<u64, (u64, u64)> = messages
            .iter()
            .filter(|message| is_assistant(message))
            .filter_map(|message| {
                let usage = message.get("usage")?;
                let count = |key: &str| number_at(usage, &[key]).unwrap_or(0);
                Some((
                    number_at(message, &["messageId"])?,
                    (count("cacheCreationInputTokens"), count("cacheReadInputTokens")),
                ))
            })
            .collect();
        for (index, event) in events.iter().enumerate() {
            let (Some(tokens), Some(model)) = (event.get("tokens"), text_at(event, &["model"])) else {
                continue;
            };
            let count = |key: &str| number_at(tokens, &[key]).unwrap_or(0);
            let (cache_write, cache_read) = number_at(event, &["toMessageId"])
                .and_then(|id| cache.get(&id).copied())
                .unwrap_or_default();
            let Some(usage) = usage(count("input"), count("output"), cache_write, cache_read, count("total")) else {
                continue;
            };
            let at = event.get("timestamp").and_then(time_ms);
            let key = text_at(event, &["id"]).map_or_else(|| format!("event:{index}"), str::to_string);
            count_call(&key, model, usage, at, sink);
        }
        return;
    }

    for (index, message) in messages.iter().enumerate().filter(|(_, message)| is_assistant(message)) {
        let Some(record) = message.get("usage").filter(|usage| usage.is_object()) else {
            continue;
        };
        let Some(model) = text_at(record, &["model"]).or_else(|| text_at(message, &["model"])) else {
            continue;
        };
        let count = |key: &str| number_at(record, &[key]).unwrap_or(0);
        let Some(usage) = usage(
            count("inputTokens"),
            count("outputTokens"),
            count("cacheCreationInputTokens"),
            count("cacheReadInputTokens"),
            count("totalTokens"),
        ) else {
            continue;
        };
        let at = record
            .get("timestamp")
            .and_then(time_ms)
            .or_else(|| message.get("timestamp").and_then(time_ms));
        let key = number_at(message, &["messageId"]).map_or_else(|| format!("index:{index}"), |id| format!("message:{id}"));
        count_call(&key, model, usage, at, sink);
    }
}

pub struct Amp {
    dir: Option<PathBuf>,
}

impl Amp {
    pub fn new() -> Self {
        let listed = std::env::var("AMP_DATA_DIR")
            .ok()
            .and_then(|list| list.split(',').map(|dir| PathBuf::from(dir.trim())).find(|dir| dir.is_absolute()));
        Amp::at(listed.or_else(|| super::home().map(|home| home.join(".local").join("share").join("amp"))))
    }

    pub fn at(dir: Option<PathBuf>) -> Self {
        Amp { dir }
    }

    fn reader(path: &Path) -> Box<dyn Reader> {
        Box::new(DocReader::new(path.to_path_buf(), parse))
    }
}

impl Default for Amp {
    fn default() -> Self {
        Amp::new()
    }
}

impl Provider for Amp {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    /// A thread names no folder, so a running `amp` cannot be paired with one: Amp threads are never live.
    fn discover(&mut self, _procs: &mut ProcessTable) -> Vec<Live> {
        Vec::new()
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::JsonDoc(path) = &live.source else { return None };
        Some(Amp::reader(path))
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(dir) = &self.dir else { return Vec::new() };
        files_in(&dir.join("threads"), ".json")
            .into_iter()
            .filter_map(|(path, name)| {
                let (size, modified) = file_stamp(&path)?;
                Some(Archived {
                    session_id: name.strip_suffix(".json")?.to_string(),
                    source: Source::JsonDoc(path),
                    modified,
                    size,
                })
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::JsonDoc(path) = &archived.source else { return None };
        Some(Amp::reader(path))
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    /// A thread with a ledger. Every field name is from the third-party parsers, every value is made up.
    const LEDGER: &str = r#"{"id":"T-1","created":1796461200000,"messages":[
        {"role":"user","messageId":0,"content":[{"type":"text","text":"hello"}]},
        {"role":"assistant","messageId":1,"content":[{"type":"text","text":"hi there"},{"type":"thinking","thinking":"x"}],"usage":{"model":"claude-sonnet-4-6","inputTokens":100,"outputTokens":20,"cacheCreationInputTokens":10,"cacheReadInputTokens":40,"totalTokens":170,"timestamp":"2026-12-05T09:00:05Z"}},
        {"role":"user","messageId":2,"content":"again"},
        {"role":"assistant","messageId":3,"content":[{"type":"text","text":"done"}],"usage":{"model":"claude-sonnet-4-6","inputTokens":5,"outputTokens":7,"cacheReadInputTokens":160,"totalTokens":172}}
    ],"usageLedger":{"events":[
        {"id":"e1","timestamp":"2026-12-05T09:00:05Z","model":"claude-sonnet-4-6","tokens":{"input":100,"output":20,"total":170},"toMessageId":1,"credits":3.5},
        {"id":"e2","timestamp":"2026-12-05T09:01:00Z","model":"claude-sonnet-4-6","tokens":{"input":5,"output":7,"total":175},"toMessageId":3},
        {"id":"e3","timestamp":"2026-12-05T09:01:01Z","tokens":{"input":9}},
        {"id":"e4","timestamp":"2026-12-05T09:01:02Z","model":"m","tokens":{}}
    ]},"somethingNew":{"x":[1]}}"#;

    fn parsed(text: &str) -> Stats {
        let mut stats = Stats::default();
        parse(text.as_bytes(), &mut stats);
        stats
    }

    #[test]
    fn counts_the_ledger_with_the_cache_of_the_billed_message() {
        let stats = parsed(LEDGER);
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.output, usage.cache_read, usage.cache_write_5m),
            (105, 30, 200, 10),
            "the remainder of a total beyond the named counts is output; events without a model are skipped"
        );
        assert_eq!(stats.model.as_deref(), Some("claude-sonnet-4-6"));
        assert_eq!(stats.prompts, 2);
        assert_eq!(stats.context_tokens, Some(165));
        assert_eq!(stats.last_activity, Some(1_796_461_260_000));
        let replies: Vec<_> = stats.events.iter().map(|event| event.text.as_str()).collect();
        assert_eq!(replies, ["hello", "hi there", "again", "done"]);
        assert!(stats.cost().0.is_some(), "a model with a list price has a cost");
    }

    #[test]
    fn counts_the_messages_of_a_thread_without_a_ledger() {
        let thread = r#"{"id":"T-2","messages":[
            {"role":"user","content":"go"},
            {"role":"assistant","messageId":1,"model":"claude-sonnet-4-6","usage":{"inputTokens":100,"outputTokens":20,"cacheReadInputTokens":40,"totalTokens":160,"timestamp":"2026-12-05T09:00:05Z"}},
            {"role":"assistant","messageId":2,"usage":{"inputTokens":1}},
            {"role":"assistant","messageId":3,"usage":"broken"},
            {"role":"user","usage":{"model":"m","inputTokens":999}},
            "not a message"
        ]}"#;
        let usage = parsed(thread).usage();
        assert_eq!((usage.input, usage.output, usage.cache_read), (100, 20, 40));
    }

    #[test]
    fn tolerates_broken_documents() {
        for text in ["", "{ not json", "[]", r#"{"messages":5,"usageLedger":{"events":{}}}"#] {
            let stats = parsed(text);
            assert_eq!((stats.prompts, stats.usage().input), (0, 0), "{text}");
        }
    }

    #[test]
    fn lists_threads_as_ended_sessions_only() {
        let dir = temp("amp");
        let threads = dir.join("threads");
        fs::create_dir_all(&threads).unwrap();
        fs::write(threads.join("T-1.json"), LEDGER).unwrap();
        fs::write(threads.join("notes.txt"), "x").unwrap();
        let mut amp = Amp::at(Some(dir.clone()));
        assert!(amp.found());
        let archive = amp.archive();
        assert_eq!(archive.len(), 1);
        assert_eq!(archive[0].session_id, "T-1");
        assert_eq!(archive[0].size, LEDGER.len() as u64);
        let stats = read(amp.open_archived(&archive[0]).unwrap().as_mut());
        assert_eq!(stats.usage().input, 105);
        assert!(amp.discover(&mut ProcessTable::default()).is_empty(), "a thread names no folder");
        assert!(amp.resume_command("T-1").is_none());
        assert!(Amp::at(None).archive().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
