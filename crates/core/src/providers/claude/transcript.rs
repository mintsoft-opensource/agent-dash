//! Claude Code's transcript records: `projects/<folder>/<session>.jsonl` and its `subagents/*.jsonl`.

use serde::Deserialize;

use crate::pricing::Usage;
use crate::transcript::{CONTEXT_WINDOW, MAIN, Stats, lenient, parse_timestamp, summarize_input};

/// Tools whose `file_path` (or `notebook_path`) names a file the session changed.
const EDIT_TOOLS: &[&str] = &["Edit", "Write", "MultiEdit", "NotebookEdit"];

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
    #[serde(default, rename = "durationMs", deserialize_with = "lenient")]
    duration_ms: Option<u64>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct CompactMetadata {
    #[serde(default, rename = "preTokens", deserialize_with = "lenient")]
    pre_tokens: Option<u64>,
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
    /// Of a `tool_use` block.
    #[serde(default, deserialize_with = "lenient")]
    id: Option<String>,
    /// Of a `tool_result` block: the `id` of the call it answers.
    #[serde(default, deserialize_with = "lenient")]
    tool_use_id: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    is_error: Option<bool>,
}

#[derive(Deserialize)]
pub(crate) struct RawUsage {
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

    pub(crate) fn usage(&self) -> Usage {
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

impl Stats {
    /// Reads one line of a Claude Code transcript. `owner` is [`MAIN`] for the session's own file; only that file
    /// feeds the timeline.
    pub fn ingest(&mut self, raw: &[u8], owner: u32) {
        let Ok(line) = serde_json::from_slice::<Line>(raw) else {
            return;
        };
        let main = owner == MAIN;
        let at = line.timestamp.as_deref().and_then(parse_timestamp);
        let kind = line.kind.as_deref().unwrap_or_default();
        self.touch_owner(owner, at);
        if main && let Some(branch) = line.git_branch.filter(|branch| !branch.is_empty() && branch != "HEAD") {
            self.branch = Some(branch);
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
                self.user(line.message, at, line.is_meta == Some(true))
            }
            "permission-mode" if main && line.permission_mode.is_some() => self.permission_mode = line.permission_mode,
            "last-prompt" if main => {
                if let Some(prompt) = line
                    .last_prompt
                    .as_deref()
                    .map(crate::transcript::clip)
                    .filter(|prompt| !prompt.is_empty())
                {
                    self.last_prompt = Some(prompt);
                }
            }
            "system" if main && line.subtype.as_deref() == Some("away_summary") => {
                if let Some(summary) = line
                    .content
                    .as_deref()
                    .map(crate::transcript::clip)
                    .filter(|summary| !summary.is_empty())
                {
                    self.away_summary = Some(summary);
                }
            }
            "ai-title" if main => self.title = line.ai_title.filter(|title| !title.trim().is_empty()),
            "system" if main && line.subtype.as_deref() == Some("compact_boundary") => {
                let before = line.compact_metadata.as_ref().and_then(|meta| meta.pre_tokens);
                let after = line.compact_metadata.and_then(|meta| meta.post_tokens);
                self.compacted(at, before, after);
            }
            "system" if main && line.subtype.as_deref() == Some("turn_duration") && line.is_sidechain != Some(true) => {
                if let Some(duration) = line.duration_ms {
                    self.turn_done(at, Some(duration));
                }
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
            self.count(id, owner, &model, raw.usage(), at);
            if timeline {
                let context = raw.context();
                self.set_context(context, None, at);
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
                    if let Some(text) = block.text.as_deref() {
                        self.reply(at, text);
                    }
                }
                Some("tool_use") => {
                    let name = block.name.unwrap_or_else(|| "tool".into());
                    let detail = block.input.as_ref().and_then(summarize_input);
                    let edited = block
                        .input
                        .as_ref()
                        .filter(|_| EDIT_TOOLS.contains(&name.as_str()))
                        .and_then(edited_file);
                    self.tool_call(at, block.id, &name, detail.as_deref(), edited);
                }
                _ => {}
            }
        }
    }

    fn user(&mut self, message: Option<Message>, at: Option<u64>, meta: bool) {
        let text = match message.and_then(|message| message.content) {
            Some(Content::Text(text)) => text,
            Some(Content::Blocks(blocks)) => {
                let mut results = false;
                for block in blocks.iter().filter(|block| block.kind.as_deref() == Some("tool_result")) {
                    results = true;
                    self.tool_result(block.tool_use_id.as_deref(), block.is_error == Some(true), at);
                }
                if results {
                    return;
                }
                blocks.into_iter().filter_map(|block| block.text).collect::<Vec<_>>().join(" ")
            }
            None => return,
        };
        if !meta {
            self.prompt(at, &text);
        }
    }
}

fn edited_file(input: &serde_json::Map<String, serde_json::Value>) -> Option<&str> {
    ["file_path", "notebook_path"]
        .iter()
        .find_map(|key| input.get(*key)?.as_str().map(str::trim).filter(|path| !path.is_empty()))
}

fn is_1m_model(model: &str) -> bool {
    model.contains("[1m]")
}
