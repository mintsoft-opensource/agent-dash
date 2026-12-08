//! Goose: one SQLite database, `sessions/sessions.db` in Goose's data folder: `$GOOSE_PATH_ROOT/data` when that is
//! set, else `%APPDATA%\Block\goose\data` on Windows and `$XDG_DATA_HOME/goose` or `~/.local/share/goose` on macOS
//! and Linux (Goose picks the XDG layout on macOS too).
//!
//! - `sessions(id, name, description, session_type, working_dir, created_at, updated_at, input_tokens,
//!   accumulated_input_tokens, accumulated_output_tokens, accumulated_cache_read_tokens,
//!   accumulated_cache_write_tokens, model_config_json, parent_session_id, …)`: the `accumulated_*` columns are the
//!   session's running totals, `input_tokens` the last request's prompt.
//! - `messages(id, message_id, session_id, role, content_json, created_timestamp, metadata_json)`, `content_json` a
//!   list of `{type: text | toolRequest | toolResponse | thinking | …}` items, `created_timestamp` in seconds (or
//!   milliseconds), `metadata_json.userVisible` false for messages only the agent sees.
//! - `usage_ledger(id, session_id, created_timestamp, model, input_tokens, output_tokens, cache_read_tokens,
//!   cache_write_tokens, …)`: one row per request, in newer versions only.
//!
//! Verified in upstream source (block/goose): `crates/goose/src/config/paths.rs` (folders, `GOOSE_PATH_ROOT`; the
//! layout comes from `etcetera::choose_app_strategy`, which is `Windows` on Windows and `Xdg` elsewhere),
//! `crates/goose/src/session/session_manager.rs` (`sessions.db`, every table and column, the ledger, `updated_at`
//! written by `datetime('now')`), `session/import_formats/*.rs` (content item shapes, and `input_tokens` counting the
//! cache reads and writes: `emits_cache_token_breakdown`), `crates/goose-cli/src/cli.rs`
//! (`goose session --resume --session-id <id>`). ccusage's goose adapter reads the same columns.
//!
//! Usage comes from the ledger, request by request, with what the running totals hold beyond it (usage from before
//! the ledger existed) added as one running total. Goose records no pid and no status: a session counts as running
//! when a `goose` process sits in its folder and the session changed since the process started, and the status is
//! read off the last message, so it is inferred.

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::Value;

use super::common::text_at;
use super::sqlite::{self, Rows, SessionRow, SqliteReader, columns, number, query, text};
use super::{Archived, Live, ProcessTable, Provider, Reader, Source, home};
use crate::pricing::Usage;
use crate::transcript::{Stats, summarize_input};

pub const ID: &str = "goose";
/// Tools whose `path` argument names a file they change.
const EDIT_TOOLS: &[&str] = &["developer__text_editor", "text_editor", "write", "edit"];

/// `column` when the table has it, else `NULL`: Goose adds columns between versions.
fn pick(cols: &[String], column: &str) -> String {
    if cols.iter().any(|name| name == column) {
        column.to_string()
    } else {
        "NULL".to_string()
    }
}

fn has(cols: &[String], wanted: &[&str]) -> bool {
    wanted.iter().all(|column| cols.iter().any(|name| name == column))
}

/// `$.model_name` of the model configuration, read in SQL so nothing else of it is deserialized.
fn model_name(cols: &[String]) -> String {
    if has(cols, &["model_config_json"]) {
        "CASE WHEN json_valid(model_config_json) THEN json_extract(model_config_json, '$.model_name') END".to_string()
    } else {
        "NULL".to_string()
    }
}

/// Token counts as Goose keeps them, input including the cache.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Tokens {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
}

impl Tokens {
    fn usage(self) -> Usage {
        Usage {
            input: self.input.saturating_sub(self.cache_read + self.cache_write),
            output: self.output,
            cache_read: self.cache_read,
            cache_write_5m: self.cache_write,
            ..Usage::default()
        }
    }

    fn add(&mut self, other: Tokens) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }

    fn beyond(self, counted: Tokens) -> Tokens {
        Tokens {
            input: self.input.saturating_sub(counted.input),
            output: self.output.saturating_sub(counted.output),
            cache_read: self.cache_read.saturating_sub(counted.cache_read),
            cache_write: self.cache_write.saturating_sub(counted.cache_write),
        }
    }

    /// Four columns from `first` on.
    fn read(row: &rusqlite::Row, first: usize) -> Tokens {
        let at = |offset: usize| number(row, first + offset).unwrap_or(0);
        Tokens {
            input: at(0),
            output: at(1),
            cache_read: at(2),
            cache_write: at(3),
        }
    }
}

/// Every session of the database.
fn sessions(connection: &Connection) -> Vec<SessionRow> {
    let cols = columns(connection, "sessions");
    if !has(&cols, &["id", "working_dir"]) {
        return Vec::new();
    }
    let messages = has(&columns(connection, "messages"), &["session_id", "created_timestamp"]);
    let (count, last) = if messages {
        (
            "(SELECT COUNT(*) FROM messages m WHERE m.session_id = s.id)",
            "(SELECT MAX(created_timestamp) FROM messages m WHERE m.session_id = s.id)",
        )
    } else {
        ("0", "NULL")
    };
    let sql = format!(
        "SELECT s.id, s.working_dir, {}, {}, {}, {}, {count}, {last}, {}, {} FROM sessions s",
        pick(&cols, "name"),
        pick(&cols, "description"),
        pick(&cols, "created_at"),
        pick(&cols, "updated_at"),
        pick(&cols, "parent_session_id"),
        pick(&cols, "session_type"),
    );
    query(connection, &sql, &[], |row| {
        let title = [text(row, 2), text(row, 3)]
            .into_iter()
            .flatten()
            .find(|title| !title.trim().is_empty());
        let updated = sqlite::time(row, 5).max(sqlite::time(row, 7)).unwrap_or(0);
        Some(SessionRow {
            id: text(row, 0)?,
            cwd: text(row, 1).unwrap_or_default(),
            title,
            version: None,
            created: sqlite::time(row, 4),
            updated,
            size: number(row, 6).unwrap_or(0),
            child: text(row, 8).is_some_and(|parent| !parent.is_empty()) || text(row, 9).as_deref() == Some("sub_agent"),
            status: None,
        })
    })
}

/// The usage of a session: the ledger's rows, then what the running totals hold beyond them.
fn load_usage(connection: &Connection, id: &str, cols: &[String], sink: &mut Stats) {
    let sql = format!(
        "SELECT {}, {}, {}, {}, {}, {}, {} FROM sessions WHERE id = ?1",
        model_name(cols),
        pick(cols, "updated_at"),
        pick(cols, "input_tokens"),
        pick(cols, "accumulated_input_tokens"),
        pick(cols, "accumulated_output_tokens"),
        pick(cols, "accumulated_cache_read_tokens"),
        pick(cols, "accumulated_cache_write_tokens"),
    );
    let Some((model, updated, prompt, totals)) = query(connection, &sql, &[&id], |row| {
        Some((text(row, 0), sqlite::time(row, 1), number(row, 2), Tokens::read(row, 3)))
    })
    .into_iter()
    .next() else {
        return;
    };
    let model = model.unwrap_or_else(|| "unknown".to_string());
    let mut counted = Tokens::default();
    let ledger = columns(connection, "usage_ledger");
    if has(&ledger, &["id", "session_id"]) {
        let sql = format!(
            "SELECT id, {}, {}, {}, {}, {}, {} FROM usage_ledger WHERE session_id = ?1 ORDER BY id",
            pick(&ledger, "created_timestamp"),
            pick(&ledger, "model"),
            pick(&ledger, "input_tokens"),
            pick(&ledger, "output_tokens"),
            pick(&ledger, "cache_read_tokens"),
            pick(&ledger, "cache_write_tokens"),
        );
        for (row_id, at, row_model, tokens) in query(connection, &sql, &[&id], |row| {
            Some((text(row, 0)?, sqlite::time(row, 1), text(row, 2), Tokens::read(row, 3)))
        }) {
            counted.add(tokens);
            let usage = tokens.usage();
            if !usage.is_empty() {
                sink.add_usage(&format!("ledger-{row_id}"), row_model.as_deref().unwrap_or(&model), usage, at);
            }
        }
    }
    let rest = totals.beyond(counted).usage();
    if !rest.is_empty() {
        sink.set_cumulative(&model, rest, updated);
    }
    if let Some(prompt) = prompt.filter(|prompt| *prompt > 0) {
        sink.set_context(prompt, None, updated);
    }
}

/// Remembers when the running turn started, to time it when it ends.
#[derive(Default)]
struct Turn(Option<Option<u64>>);

/// Everything the database holds about one session.
fn load(connection: &Connection, id: &str, sink: &mut Stats) {
    let cols = columns(connection, "sessions");
    let sql = format!(
        "SELECT working_dir, {}, {} FROM sessions WHERE id = ?1",
        pick(&cols, "name"),
        pick(&cols, "description")
    );
    if let Some((cwd, name, description)) = query(connection, &sql, &[&id], |row| Some((text(row, 0), text(row, 1), text(row, 2))))
        .into_iter()
        .next()
    {
        sink.cwd = cwd.filter(|cwd| !cwd.is_empty());
        sink.title = name.into_iter().chain(description).find(|title| !title.trim().is_empty());
    }
    let mcols = columns(connection, "messages");
    if has(&mcols, &["session_id", "role", "content_json"]) {
        let sql = format!(
            "SELECT role, content_json, {}, {} FROM messages WHERE session_id = ?1 ORDER BY {}, id",
            pick(&mcols, "created_timestamp"),
            pick(&mcols, "metadata_json"),
            pick(&mcols, "created_timestamp"),
        );
        let mut turn = Turn::default();
        for (role, content, at, metadata) in query(connection, &sql, &[&id], |row| {
            Some((text(row, 0)?, text(row, 1)?, sqlite::time(row, 2), text(row, 3)))
        }) {
            message(&role, &content, at, metadata.as_deref(), &mut turn, sink);
        }
    }
    load_usage(connection, id, &cols, sink);
}

/// One message: `content` is its `content_json`.
fn message(role: &str, content: &str, at: Option<u64>, metadata: Option<&str>, turn: &mut Turn, sink: &mut Stats) {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(content) else {
        return;
    };
    let hidden = metadata
        .and_then(|metadata| serde_json::from_str::<Value>(metadata).ok())
        .and_then(|metadata| metadata.get("userVisible")?.as_bool())
        == Some(false);
    sink.touch(at);
    let mut texts = Vec::new();
    let mut called = false;
    for item in &items {
        match text_at(item, &["type"]) {
            Some("text") => {
                if let Some(text) = text_at(item, &["text"]).filter(|text| !text.trim().is_empty()) {
                    texts.push(text);
                }
            }
            Some("toolRequest") => {
                called = true;
                let call = item.get("toolCall");
                let value = call.and_then(|call| call.get("value"));
                let name = value.and_then(|value| text_at(value, &["name"])).unwrap_or("tool");
                let args = value.and_then(|value| value.get("arguments")).and_then(Value::as_object);
                let edited = args
                    .filter(|_| EDIT_TOOLS.contains(&name))
                    .and_then(|args| args.get("path")?.as_str());
                let id = text_at(item, &["id"]);
                sink.tool_call(at, id.map(str::to_string), name, args.and_then(summarize_input).as_deref(), edited);
                if call.and_then(|call| text_at(call, &["status"])) == Some("error") {
                    sink.tool_result(id, true, at);
                }
            }
            Some("toolResponse") => {
                let result = item.get("toolResult");
                let failed = result.is_some_and(|result| {
                    text_at(result, &["status"]) == Some("error")
                        || result.get("value").and_then(|value| value.get("isError")).and_then(Value::as_bool) == Some(true)
                });
                sink.tool_result(text_at(item, &["id"]), failed, at);
                sink.set_status("busy", at);
            }
            _ => {}
        }
    }
    let text = texts.join(" ");
    match role {
        "user" if !text.is_empty() && !hidden => {
            sink.prompt(at, &text);
            turn.0 = Some(at);
            sink.set_status("busy", at);
        }
        "assistant" => {
            if !text.is_empty() && !hidden {
                sink.reply(at, &text);
            }
            if called {
                sink.set_status("busy", at);
            } else if !text.is_empty() {
                if let Some(started) = turn.0.take() {
                    sink.turn_done(at, at.zip(started).map(|(end, start)| end.saturating_sub(start)));
                }
                sink.set_status("idle", at);
            }
        }
        _ => {}
    }
}

pub struct Goose {
    data: Option<PathBuf>,
    rows: Rows,
}

impl Goose {
    pub fn new() -> Self {
        let root = std::env::var_os("GOOSE_PATH_ROOT")
            .map(PathBuf::from)
            .filter(|root| root.is_absolute());
        let data = match root {
            Some(root) => Some(root.join("data")),
            None if cfg!(windows) => std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .or_else(|| home().map(|home| home.join("AppData").join("Roaming")))
                .map(|dir| dir.join("Block").join("goose").join("data")),
            None => std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .or_else(|| home().map(|home| home.join(".local").join("share")))
                .map(|dir| dir.join("goose")),
        };
        Goose::at(data)
    }

    pub fn at(data: Option<PathBuf>) -> Self {
        Goose {
            data,
            rows: Rows::default(),
        }
    }

    fn db(&self) -> Option<PathBuf> {
        Some(self.data.as_ref()?.join("sessions").join("sessions.db"))
    }

    fn reader(db: &Path, id: &str) -> Box<dyn Reader> {
        Box::new(SqliteReader::new(db.to_path_buf(), id.to_string(), load))
    }
}

impl Default for Goose {
    fn default() -> Self {
        Goose::new()
    }
}

impl Provider for Goose {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.data.clone()
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        let Some(db) = self.db() else { return Vec::new() };
        let processes = procs.of_tool("goose", &[]);
        if processes.is_empty() {
            return Vec::new();
        }
        let rows: Vec<(PathBuf, SessionRow)> = self.rows.of(&db, sessions).into_iter().map(|row| (db.clone(), row)).collect();
        sqlite::running(&processes, &rows)
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::Sqlite { db, id } = &live.source else { return None };
        Some(Goose::reader(db, id))
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(db) = self.db() else { return Vec::new() };
        let Some(connection) = sqlite::open(&db) else { return Vec::new() };
        sessions(&connection)
            .into_iter()
            .map(|row| Archived {
                session_id: row.id.clone(),
                source: Source::Sqlite {
                    db: db.clone(),
                    id: row.id,
                },
                modified: row.updated,
                size: row.size,
            })
            .collect()
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::Sqlite { db, id } = &archived.source else { return None };
        Some(Goose::reader(db, id))
    }

    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("goose session --resume --session-id {session_id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Proc;
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    /// The tables of `session_manager.rs` (`CREATE TABLE IF NOT EXISTS sessions / messages / usage_ledger`).
    const SCHEMA: &str = "
        CREATE TABLE sessions (id TEXT PRIMARY KEY, name TEXT NOT NULL DEFAULT '', description TEXT NOT NULL DEFAULT '',
            user_set_name BOOLEAN DEFAULT FALSE, session_type TEXT NOT NULL DEFAULT 'user', working_dir TEXT NOT NULL,
            created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP, updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
            extension_data TEXT DEFAULT '{}', total_tokens INTEGER, input_tokens INTEGER, output_tokens INTEGER,
            cache_read_tokens INTEGER, cache_write_tokens INTEGER, accumulated_total_tokens INTEGER,
            accumulated_input_tokens INTEGER, accumulated_output_tokens INTEGER, accumulated_cache_read_tokens INTEGER,
            accumulated_cache_write_tokens INTEGER, accumulated_cost REAL, schedule_id TEXT, recipe_json TEXT,
            user_recipe_values_json TEXT, provider_name TEXT, model_config_json TEXT, goose_mode TEXT NOT NULL DEFAULT 'auto',
            archived_at TIMESTAMP, project_id TEXT, parent_session_id TEXT, system_prompt_override TEXT,
            system_prompt_extras_json TEXT, container_id TEXT);
        CREATE TABLE messages (id INTEGER PRIMARY KEY AUTOINCREMENT, message_id TEXT,
            session_id TEXT NOT NULL REFERENCES sessions(id), role TEXT NOT NULL, content_json TEXT NOT NULL,
            created_timestamp INTEGER NOT NULL, timestamp TIMESTAMP DEFAULT CURRENT_TIMESTAMP, tokens INTEGER,
            metadata_json TEXT);
        CREATE TABLE usage_ledger (id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, created_timestamp INTEGER NOT NULL,
            model TEXT, input_tokens INTEGER, output_tokens INTEGER, total_tokens INTEGER, cache_read_tokens INTEGER,
            cache_write_tokens INTEGER, cost REAL, cost_source TEXT, is_compaction INTEGER DEFAULT 0);";

    const T0: u64 = 1_796_461_200_000;

    /// A session: a prompt, a shell call that fails, a reply. Two requests in the ledger, and running totals that
    /// also hold usage from before the ledger. Every column name is real, every value made up.
    const ROWS: &str = r#"
        INSERT INTO sessions (id, name, working_dir, created_at, updated_at, input_tokens, accumulated_total_tokens,
            accumulated_input_tokens, accumulated_output_tokens, accumulated_cache_read_tokens,
            accumulated_cache_write_tokens, accumulated_cost, model_config_json, provider_name)
            VALUES ('20261205_1', 'Fix the build', '/tmp/demo', '2026-12-05 09:00:00', '2026-12-05 09:00:09', 900,
            2000, 1700, 300, 500, 100, 9.5,
            '{"model_name":"claude-sonnet-4-6","context_limit":200000,"api_key":"never-read"}', 'anthropic');
        INSERT INTO sessions (id, name, working_dir, created_at, updated_at, session_type, parent_session_id, model_config_json)
            VALUES ('20261205_2', 'Subagent', '/tmp/demo', '2026-12-05 09:00:01', '2026-12-05 09:00:02', 'sub_agent', '20261205_1', '{ broken');
        INSERT INTO messages (message_id, session_id, role, content_json, created_timestamp, metadata_json) VALUES
            ('m1', '20261205_1', 'user', '[{"type":"text","text":"fix it"}]', 1796461200, '{"userVisible":true,"agentVisible":true}'),
            ('m2', '20261205_1', 'assistant', '[{"type":"thinking","thinking":"hm"},{"type":"toolRequest","id":"c1","toolCall":{"status":"success","value":{"name":"developer__shell","arguments":{"command":"cargo build"}}}}]', 1796461203, NULL),
            ('m3', '20261205_1', 'user', '[{"type":"toolResponse","id":"c1","toolResult":{"status":"success","value":{"content":[{"type":"text","text":"error"}],"isError":true}}}]', 1796461205, NULL),
            ('m4', '20261205_1', 'assistant', '[{"type":"text","text":"The build fails."},{"type":"brandNew","x":1}]', 1796461209, NULL),
            ('m5', '20261205_1', 'user', '[{"type":"text","text":"summary the agent keeps"}]', 1796461209, '{"userVisible":false}'),
            ('m6', '20261205_1', 'assistant', '{ not json', 1796461209, NULL);
        INSERT INTO usage_ledger (session_id, created_timestamp, model, input_tokens, output_tokens, total_tokens,
            cache_read_tokens, cache_write_tokens, cost, cost_source) VALUES
            ('20261205_1', 1796461203, 'claude-sonnet-4-6', 600, 100, 700, 200, 50, 1.0, 'estimated'),
            ('20261205_1', 1796461209, NULL, 700, 100, 800, 300, 50, 1.0, 'estimated');"#;

    fn database(dir: &Path) -> PathBuf {
        let sessions = dir.join("sessions");
        fs::create_dir_all(&sessions).unwrap();
        let db = sessions.join("sessions.db");
        let writer = Connection::open(&db).unwrap();
        writer.execute_batch(SCHEMA).unwrap();
        writer.execute_batch(ROWS).unwrap();
        db
    }

    fn names(dir: &Path) -> Vec<std::ffi::OsString> {
        let mut names: Vec<_> = fs::read_dir(dir).unwrap().flatten().map(|entry| entry.file_name()).collect();
        names.sort();
        names
    }

    #[test]
    fn adds_the_ledger_and_what_the_totals_hold_beyond_it() {
        let dir = temp("goose");
        let db = database(&dir);
        let before = names(&db.parent().unwrap().to_path_buf());
        let goose = Goose::at(Some(dir.clone()));
        assert!(goose.found());
        let archive = goose.archive();
        let listed: Vec<_> = archive
            .iter()
            .map(|item| (item.session_id.as_str(), item.modified, item.size))
            .collect();
        assert_eq!(listed, [("20261205_1", T0 + 9000, 6), ("20261205_2", T0 + 2000, 0)]);

        let stats = read(goose.open_archived(&archive[0]).unwrap().as_mut());
        let usage = stats.usage();
        // Ledger: (600 - 200 - 50) + (700 - 300 - 50) = 700 non-cached input. Totals beyond the ledger: input
        // 1700 - 1300 = 400 of which 0 cache read and 0 cache write.
        assert_eq!(
            (usage.input, usage.output, usage.cache_read, usage.cache_write_5m),
            (1100, 300, 500, 100),
            "cache is taken out of the input; the totals add only what the ledger lacks"
        );
        assert_eq!(
            stats.model.as_deref(),
            Some("claude-sonnet-4-6"),
            "the model name and nothing else of its config"
        );
        assert!(stats.cost().0.is_some());
        assert_eq!((stats.prompts, stats.turns, stats.tools, stats.tool_errors), (1, 1, 1, 1));
        assert_eq!(stats.status_hint, Some("idle"), "a reply without a tool call ends the turn");
        assert_eq!(
            (stats.cwd.as_deref(), stats.title.as_deref()),
            (Some("/tmp/demo"), Some("Fix the build"))
        );
        assert_eq!(stats.context_tokens, Some(900));
        let events: Vec<_> = stats.events.iter().map(|event| (event.text.as_str(), event.error)).collect();
        assert_eq!(
            events,
            [
                ("fix it", false),
                ("developer__shell · cargo build", true),
                ("The build fails.", false),
                ("Turn finished", false)
            ],
            "a message only the agent sees is not a prompt"
        );
        assert_eq!(
            goose.resume_command("20261205_1").as_deref(),
            Some("goose session --resume --session-id 20261205_1")
        );
        assert_eq!(names(db.parent().unwrap()), before, "reading created no journal, -wal or -shm");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn counts_the_running_totals_of_a_database_without_a_ledger() {
        let dir = temp("goose-old");
        let db = database(&dir);
        {
            let writer = Connection::open(&db).unwrap();
            writer.execute_batch("DROP TABLE usage_ledger;").unwrap();
        }
        let stats = read(Goose::reader(&db, "20261205_1").as_mut());
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.output, usage.cache_read, usage.cache_write_5m),
            (1100, 300, 500, 100)
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn finds_the_running_session_of_a_goose_process_and_leaves_subagents_out() {
        let dir = temp("goose-live");
        let db = database(&dir);
        let mut rows = Rows::default();
        let found = rows.of(&db, sessions);
        assert_eq!(found.len(), 2);
        assert!(found[1].child, "a subagent session is never the running one");
        let process = Proc {
            pid: 7,
            started: T0 / 1000,
            cwd: Some(PathBuf::from("/tmp/demo")),
        };
        let found: Vec<_> = found.into_iter().map(|row| (db.clone(), row)).collect();
        let lives = sqlite::running(&[process], &found);
        assert_eq!(lives.len(), 1);
        assert_eq!(
            (lives[0].session_id.as_str(), lives[0].pid, lives[0].status.as_deref()),
            ("20261205_1", Some(7), None),
            "Goose records no status: the reader infers it"
        );
        assert!(Goose::at(None).archive().is_empty());
        assert!(Goose::at(Some(dir.join("missing"))).archive().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
