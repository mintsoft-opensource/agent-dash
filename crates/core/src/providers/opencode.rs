//! opencode: one SQLite database, `opencode.db`, in opencode's data folder `$XDG_DATA_HOME/opencode`, else
//! `~/.local/share/opencode` on every OS (Windows included: `%USERPROFILE%\.local\share\opencode`). `$OPENCODE_DB`
//! names another database, absolute or relative to the data folder.
//!
//! The database holds sessions in two shapes, and a database migrated by a newer opencode holds both:
//! - v1 (released opencode): `session(id, parent_id, directory, title, version, time_created, time_updated)`,
//!   `message(id, session_id, time_created, data)` with `data = {role, time{created, completed}, modelID, path{cwd},
//!   tokens{input, output, reasoning, cache{read, write}}, finish, error}` and `part(id, message_id, session_id,
//!   data)` with `data = {type: text | tool | reasoning | step-finish | …, text, callID, tool, state{status, input}}`.
//! - v2: `session_v2(…, time_busy, time_idle)`, `session_message(id, session_id, type, seq, time_created, data)` with
//!   `type` one of `user`, `assistant`, `compaction`, `idle`, `shell`, … and `session_part(message_id, session_id,
//!   ordinal, data)`, where newer versions move an assistant message's `content[]` to.
//!   The v2 import copies v1 sessions under the same id and leaves the v1 rows: a session in both is read from v2.
//!
//! Verified in upstream source (sst/opencode): `packages/cli/src/database-path.ts` (file name, `OPENCODE_DB`),
//! `packages/util/src/global-roots.ts` (XDG data folder on every OS), `packages/core/src/session/sql.ts` (v2 tables),
//! `packages/core/src/database/v1-migration.bun.ts` (v1 tables and columns, v1 → v2 import),
//! `packages/schema/src/v1/session.ts` and `session-message.ts` (record shapes), `token-usage.ts` (`input` excludes
//! the cache: the total is input + output + reasoning + cache read + cache write),
//! `packages/core/src/session/projector.ts` (a v2 session runs while `time_busy > coalesce(time_idle, -1)`),
//! `packages/cli/src/commands/commands.ts` (`--session <id>` continues a session). ccusage's opencode adapter reads
//! the same tables the same way.
//!
//! opencode records no pid. A session counts as running when an `opencode` process sits in the session's folder and
//! the session changed since the process started. A v2 session's status is recorded (`busy` / `idle`); a v1
//! session's is inferred from its last messages. Reasoning tokens are billed as output and counted there.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use rusqlite::Connection;
use serde_json::Value;

use super::common::{number_at, text_at, time_ms};
use super::sqlite::{self, Rows, SessionRow, SqliteReader, columns, number, query, text};
use super::{Archived, Live, ProcessTable, Provider, Reader, Source, home};
use crate::pricing::Usage;
use crate::transcript::{Stats, summarize_input};

pub const ID: &str = "opencode";
/// Tools whose `filePath` argument names a file they change.
const EDIT_TOOLS: &[&str] = &["edit", "write", "multiedit"];

/// `column` when the table has it, else `NULL`: tools add and drop columns between versions.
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

/// Every session of the database, v2 first; a v1 session that was imported into v2 is listed once.
fn sessions(connection: &Connection) -> Vec<SessionRow> {
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    for (table, messages, v2) in [("session_v2", "session_message", true), ("session", "message", false)] {
        let cols = columns(connection, table);
        if !has(&cols, &["id", "directory", "time_updated"]) {
            continue;
        }
        let count = if has(&columns(connection, messages), &["session_id"]) {
            format!("(SELECT COUNT(*) FROM {messages} WHERE {messages}.session_id = s.id)")
        } else {
            "0".to_string()
        };
        let sql = format!(
            "SELECT s.id, s.directory, {}, {}, {}, s.time_updated, {count}, {}, {}, {} FROM {table} s",
            pick(&cols, "title"),
            pick(&cols, "version"),
            pick(&cols, "time_created"),
            pick(&cols, "parent_id"),
            pick(&cols, "time_busy"),
            pick(&cols, "time_idle"),
        );
        let found = query(connection, &sql, &[], |row| {
            let busy = number(row, 8);
            let idle = number(row, 9);
            Some(SessionRow {
                id: text(row, 0)?,
                cwd: text(row, 1).unwrap_or_default(),
                title: text(row, 2).filter(|title| !title.trim().is_empty()),
                version: text(row, 3),
                created: sqlite::time(row, 4),
                updated: sqlite::time(row, 5).unwrap_or(0),
                size: number(row, 6).unwrap_or(0),
                child: text(row, 7).is_some_and(|parent| !parent.is_empty()),
                status: match (v2, busy) {
                    (true, Some(busy)) if idle.is_none_or(|idle| busy > idle) => Some("busy"),
                    (true, _) if busy.is_some() || idle.is_some() => Some("idle"),
                    _ => None,
                },
            })
        });
        for row in found {
            if seen.insert(row.id.clone()) {
                rows.push(row);
            }
        }
    }
    rows
}

/// The usage of an assistant message or a compaction: `input` excludes the cache, reasoning is billed as output.
fn usage(tokens: Option<&Value>) -> Option<Usage> {
    let tokens = tokens?;
    let number = |path: &[&str]| number_at(tokens, path).unwrap_or(0);
    let usage = Usage {
        input: number(&["input"]),
        output: number(&["output"]) + number(&["reasoning"]),
        cache_read: number(&["cache", "read"]),
        cache_write_5m: number(&["cache", "write"]),
        ..Usage::default()
    };
    (!usage.is_empty()).then_some(usage)
}

/// Remembers when the running turn started, to time it when it ends.
#[derive(Default)]
struct Turn(Option<Option<u64>>);

impl Turn {
    fn start(&mut self, at: Option<u64>, sink: &mut Stats) {
        self.0 = Some(at);
        sink.set_status("busy", at);
    }

    fn end(&mut self, at: Option<u64>, sink: &mut Stats) {
        if let Some(started) = self.0.take() {
            sink.turn_done(at, at.zip(started).map(|(end, start)| end.saturating_sub(start)));
        }
        sink.set_status("idle", at);
    }
}

/// A tool call with its state `{status, input, …}`: a result is recorded once the call completed or failed.
fn tool(sink: &mut Stats, at: Option<u64>, id: Option<&str>, name: &str, state: Option<&Value>) {
    let input = state.and_then(|state| state.get("input")).and_then(Value::as_object);
    let file = input.and_then(|input| input.get("filePath")?.as_str());
    let detail = input.and_then(summarize_input).or_else(|| file.map(str::to_string));
    let edited = file.filter(|_| EDIT_TOOLS.contains(&name));
    sink.tool_call(at, id.map(str::to_string), name, detail.as_deref(), edited);
    match state.and_then(|state| text_at(state, &["status"])) {
        Some("completed") => sink.tool_result(id, false, at),
        Some("error") => sink.tool_result(id, true, at),
        _ => {}
    }
}

/// Text parts that the user wrote: not the ones opencode adds itself.
fn typed_text(parts: &[Value]) -> String {
    let texts: Vec<&str> = parts
        .iter()
        .filter(|part| text_at(part, &["type"]) == Some("text"))
        .filter(|part| part.get("synthetic").and_then(Value::as_bool) != Some(true))
        .filter(|part| part.get("ignored").and_then(Value::as_bool) != Some(true))
        .filter_map(|part| text_at(part, &["text"]))
        .filter(|text| !text.trim().is_empty())
        .collect();
    texts.join(" ")
}

/// The parts of every message of a session, by message id, in order.
fn parts_of(connection: &Connection, table: &str, order: &str, id: &str) -> HashMap<String, Vec<Value>> {
    let cols = columns(connection, table);
    if !has(&cols, &["message_id", "session_id", "data"]) {
        return HashMap::new();
    }
    let sql = format!(
        "SELECT message_id, data FROM {table} WHERE session_id = ?1 ORDER BY message_id, {}",
        pick(&cols, order)
    );
    let mut parts: HashMap<String, Vec<Value>> = HashMap::new();
    for (message, data) in query(connection, &sql, &[&id], |row| Some((text(row, 0)?, text(row, 1)?))) {
        if let Ok(part) = serde_json::from_str::<Value>(&data) {
            parts.entry(message).or_default().push(part);
        }
    }
    parts
}

fn session_info(connection: &Connection, table: &str, id: &str, sink: &mut Stats) {
    let cols = columns(connection, table);
    let sql = format!("SELECT directory, {} FROM {table} WHERE id = ?1", pick(&cols, "title"));
    if let Some((cwd, title)) = query(connection, &sql, &[&id], |row| Some((text(row, 0), text(row, 1))))
        .into_iter()
        .next()
    {
        sink.cwd = cwd.filter(|cwd| !cwd.is_empty());
        sink.title = title.filter(|title| !title.trim().is_empty());
    }
}

/// A session kept in the v1 tables.
fn load_v1(connection: &Connection, id: &str, sink: &mut Stats) {
    session_info(connection, "session", id, sink);
    let mut parts = parts_of(connection, "part", "id", id);
    let mut turn = Turn::default();
    let sql = "SELECT id, data, time_created FROM message WHERE session_id = ?1 ORDER BY time_created, id";
    for (message_id, data, created) in query(connection, sql, &[&id], |row| {
        Some((text(row, 0)?, text(row, 1)?, sqlite::time(row, 2)))
    }) {
        let Ok(message) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        let at = message
            .get("time")
            .and_then(|time| time.get("created"))
            .and_then(time_ms)
            .or(created);
        sink.touch(at);
        let parts = parts.remove(&message_id).unwrap_or_default();
        match text_at(&message, &["role"]) {
            Some("user") => {
                let prompt = typed_text(&parts);
                if !prompt.is_empty() {
                    sink.prompt(at, &prompt);
                    turn.start(at, sink);
                }
            }
            Some("assistant") => {
                if let Some(cwd) = text_at(&message, &["path", "cwd"]) {
                    sink.cwd = Some(cwd.to_string());
                }
                let model = text_at(&message, &["modelID"]).unwrap_or("unknown");
                if let Some(usage) = usage(message.get("tokens")) {
                    sink.set_context(usage.input + usage.cache_read + usage.cache_write_5m, None, at);
                    sink.add_usage(&message_id, model, usage, at);
                }
                if message.get("summary").and_then(Value::as_bool) == Some(true) {
                    sink.compacted(at, None, None);
                }
                let mut running = false;
                for part in &parts {
                    match text_at(part, &["type"]) {
                        Some("text") if part.get("synthetic").and_then(Value::as_bool) != Some(true) => {
                            if let Some(text) = text_at(part, &["text"]) {
                                sink.reply(at, text);
                            }
                        }
                        Some("tool") => {
                            let state = part.get("state");
                            running |= matches!(state.and_then(|state| text_at(state, &["status"])), Some("pending" | "running"));
                            let name = text_at(part, &["tool"]).unwrap_or("tool");
                            tool(sink, at, text_at(part, &["callID"]), name, state);
                        }
                        _ => {}
                    }
                }
                let done = message.get("time").and_then(|time| time.get("completed")).and_then(time_ms);
                let more = text_at(&message, &["finish"]) == Some("tool-calls");
                match done {
                    Some(end) if !running && (!more || message.get("error").is_some()) => turn.end(Some(end), sink),
                    _ => sink.set_status("busy", at),
                }
            }
            _ => {}
        }
    }
}

/// A session kept in the v2 tables.
fn load_v2(connection: &Connection, id: &str, sink: &mut Stats) {
    session_info(connection, "session_v2", id, sink);
    let cols = columns(connection, "session_message");
    if !has(&cols, &["id", "session_id", "type", "data"]) {
        return;
    }
    let mut parts = parts_of(connection, "session_part", "ordinal", id);
    let sql = format!(
        "SELECT id, type, data, {} FROM session_message WHERE session_id = ?1 ORDER BY {}",
        pick(&cols, "time_created"),
        if has(&cols, &["seq"]) { "seq" } else { "rowid" }
    );
    let mut turn = Turn::default();
    for (message_id, kind, data, created) in query(connection, &sql, &[&id], |row| {
        Some((text(row, 0)?, text(row, 1)?, text(row, 2)?, sqlite::time(row, 3)))
    }) {
        let Ok(message) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        let at = message
            .get("time")
            .and_then(|time| time.get("created"))
            .and_then(time_ms)
            .or(created);
        sink.touch(at);
        match kind.as_str() {
            "user" => {
                if let Some(prompt) = text_at(&message, &["text"]) {
                    sink.prompt(at, prompt);
                    turn.start(at, sink);
                }
            }
            "assistant" => {
                let model = text_at(&message, &["model", "id"])
                    .or_else(|| text_at(&message, &["modelID"]))
                    .unwrap_or("unknown");
                if let Some(usage) = usage(message.get("tokens")) {
                    sink.set_context(usage.input + usage.cache_read + usage.cache_write_5m, None, at);
                    sink.add_usage(&message_id, model, usage, at);
                }
                let content = message
                    .get("content")
                    .and_then(Value::as_array)
                    .filter(|content| !content.is_empty());
                let moved = parts.remove(&message_id).unwrap_or_default();
                for part in content.map_or(moved.as_slice(), Vec::as_slice) {
                    match text_at(part, &["type"]) {
                        Some("text") => {
                            if let Some(text) = text_at(part, &["text"]) {
                                sink.reply(at, text);
                            }
                        }
                        Some("tool") => {
                            let name = text_at(part, &["name"]).unwrap_or("tool");
                            tool(sink, at, text_at(part, &["id"]), name, part.get("state"));
                        }
                        _ => {}
                    }
                }
                sink.set_status("busy", at);
            }
            "shell" => {
                let call = text_at(&message, &["shellID"]).map(str::to_string);
                sink.tool_call(at, call.clone(), "shell", text_at(&message, &["command"]), None);
                if let Some(exit) = message.get("exit").and_then(Value::as_i64) {
                    sink.tool_result(call.as_deref(), exit != 0, at);
                }
            }
            "compaction" => {
                let model = text_at(&message, &["model", "id"]).unwrap_or("unknown");
                if let Some(usage) = usage(message.get("tokens")) {
                    sink.add_usage(&message_id, model, usage, at);
                }
                if text_at(&message, &["status"]) == Some("completed") {
                    sink.compacted(at, None, None);
                }
            }
            "idle" => turn.end(at, sink),
            _ => {}
        }
    }
}

/// Everything the database holds about one session.
fn load(connection: &Connection, id: &str, sink: &mut Stats) {
    let in_v2 = has(&columns(connection, "session_v2"), &["id"])
        && !query(connection, "SELECT 1 FROM session_v2 WHERE id = ?1", &[&id], |_| Some(())).is_empty();
    if in_v2 {
        load_v2(connection, id, sink)
    } else {
        load_v1(connection, id, sink)
    }
}

pub struct Opencode {
    data: Option<PathBuf>,
    db: Option<PathBuf>,
    rows: Rows,
}

impl Opencode {
    pub fn new() -> Self {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| home().map(|home| home.join(".local").join("share")))
            .map(|dir| dir.join("opencode"));
        let named = std::env::var_os("OPENCODE_DB")
            .map(PathBuf::from)
            .filter(|name| !name.as_os_str().is_empty() && name.as_os_str() != ":memory:");
        let db = match named {
            Some(path) if path.is_absolute() => Some(path),
            Some(name) => data.as_ref().map(|data| data.join(name)),
            None => data.as_ref().map(|data| data.join("opencode.db")),
        };
        Opencode::at(data, db)
    }

    pub fn at(data: Option<PathBuf>, db: Option<PathBuf>) -> Self {
        Opencode {
            data,
            db,
            rows: Rows::default(),
        }
    }

    fn reader(db: &std::path::Path, id: &str) -> Box<dyn Reader> {
        Box::new(SqliteReader::new(db.to_path_buf(), id.to_string(), load))
    }
}

impl Default for Opencode {
    fn default() -> Self {
        Opencode::new()
    }
}

impl Provider for Opencode {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.data.clone()
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        let Some(db) = self.db.clone() else { return Vec::new() };
        let processes = procs.of_tool("opencode", &["node_modules/opencode-ai"]);
        if processes.is_empty() {
            return Vec::new();
        }
        let rows: Vec<(PathBuf, SessionRow)> = self.rows.of(&db, sessions).into_iter().map(|row| (db.clone(), row)).collect();
        sqlite::running(&processes, &rows)
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::Sqlite { db, id } = &live.source else { return None };
        Some(Opencode::reader(db, id))
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(db) = &self.db else { return Vec::new() };
        let Some(connection) = sqlite::open(db) else { return Vec::new() };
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
        Some(Opencode::reader(db, id))
    }

    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("opencode --session {session_id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Proc;
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;
    use std::path::Path;

    /// The v1 tables as released opencode creates them (`session.sql.ts`), cut to the columns that matter here.
    const V1: &str = "
        CREATE TABLE session (id text PRIMARY KEY, project_id text NOT NULL, parent_id text, slug text NOT NULL,
            directory text NOT NULL, title text NOT NULL, version text NOT NULL, share_url text,
            time_created integer NOT NULL, time_updated integer NOT NULL, time_compacting integer, time_archived integer);
        CREATE TABLE message (id text PRIMARY KEY, session_id text NOT NULL, time_created integer NOT NULL,
            time_updated integer NOT NULL, data text NOT NULL);
        CREATE TABLE part (id text PRIMARY KEY, message_id text NOT NULL, session_id text NOT NULL,
            time_created integer NOT NULL, time_updated integer NOT NULL, data text NOT NULL);";

    /// The v2 tables of `packages/core/src/database/schema.gen.ts`, foreign keys left out.
    const V2: &str = "
        CREATE TABLE session_v2 (id text PRIMARY KEY, project_id text NOT NULL, workspace_id text, parent_id text,
            fork_session_id text, fork_boundary text, slug text NOT NULL, directory text NOT NULL, path text, title text,
            version text NOT NULL, share_url text, cost real DEFAULT 0 NOT NULL, tokens_input integer DEFAULT 0 NOT NULL,
            tokens_output integer DEFAULT 0 NOT NULL, tokens_reasoning integer DEFAULT 0 NOT NULL,
            tokens_cache_read integer DEFAULT 0 NOT NULL, tokens_cache_write integer DEFAULT 0 NOT NULL, agent text,
            model text, time_created integer NOT NULL, time_updated integer NOT NULL, time_busy integer, time_idle integer,
            time_viewed integer, idle_outcome text, time_compacting integer, time_archived integer, time_suspended integer,
            resume_attempts integer DEFAULT 0 NOT NULL);
        CREATE TABLE session_message (id text PRIMARY KEY, session_id text NOT NULL, type text NOT NULL,
            seq integer NOT NULL, time_created integer NOT NULL, time_updated integer NOT NULL, data text NOT NULL);
        CREATE TABLE session_part (message_id text NOT NULL, session_id text NOT NULL, ordinal integer NOT NULL,
            type text NOT NULL, call_id text, time_created integer NOT NULL, time_updated integer NOT NULL,
            data text NOT NULL, PRIMARY KEY (message_id, ordinal));";

    const T0: u64 = 1_796_461_200_000;

    /// A v1 session: a prompt, a step that calls a tool that fails, and a step that ends the turn. Every field name is
    /// real, every value made up.
    const V1_ROWS: &str = r#"
        INSERT INTO session VALUES ('ses_1', 'p', NULL, 'calm-otter', '/tmp/demo', 'Fix the build', '1.14.0', NULL,
            1796461200000, 1796461209000, NULL, NULL);
        INSERT INTO session VALUES ('ses_child', 'p', 'ses_1', 'sub', '/tmp/demo', 'Subtask', '1.14.0', NULL,
            1796461201000, 1796461202000, NULL, NULL);
        INSERT INTO message VALUES ('msg_1', 'ses_1', 1796461200000, 1796461200000,
            '{"role":"user","time":{"created":1796461200000},"agent":"build","model":{"providerID":"p","modelID":"m"}}');
        INSERT INTO part VALUES ('prt_1', 'msg_1', 'ses_1', 1796461200000, 1796461200000, '{"type":"text","text":"fix it"}');
        INSERT INTO part VALUES ('prt_2', 'msg_1', 'ses_1', 1796461200000, 1796461200000,
            '{"type":"text","text":"<file contents>","synthetic":true}');
        INSERT INTO message VALUES ('msg_2', 'ses_1', 1796461203000, 1796461205000,
            '{"role":"assistant","time":{"created":1796461203000,"completed":1796461205000},"modelID":"claude-sonnet-4-6","providerID":"anthropic","path":{"cwd":"/tmp/demo","root":"/tmp/demo"},"cost":0.01,"tokens":{"input":100,"output":20,"reasoning":5,"cache":{"read":40,"write":10}},"finish":"tool-calls"}');
        INSERT INTO part VALUES ('prt_3', 'msg_2', 'ses_1', 1796461203000, 1796461205000,
            '{"type":"tool","callID":"c1","tool":"edit","state":{"status":"error","input":{"filePath":"/tmp/demo/a.rs"},"error":"denied","time":{"start":1,"end":2}}}');
        INSERT INTO part VALUES ('prt_4', 'msg_2', 'ses_1', 1796461203000, 1796461205000, '{"type":"step-finish","tokens":{"input":100}}');
        INSERT INTO part VALUES ('prt_5', 'msg_2', 'ses_1', 1796461203000, 1796461205000, '{"type":"brand-new","x":[1]}');
        INSERT INTO part VALUES ('prt_6', 'msg_2', 'ses_1', 1796461203000, 1796461205000, '{ not json');
        INSERT INTO message VALUES ('msg_3', 'ses_1', 1796461206000, 1796461209000,
            '{"role":"assistant","time":{"created":1796461206000,"completed":1796461209000},"modelID":"claude-sonnet-4-6","providerID":"anthropic","path":{"cwd":"/tmp/demo","root":"/tmp/demo"},"tokens":{"input":30,"output":10,"reasoning":0,"cache":{"read":150,"write":0}},"finish":"stop","account":{"email":"never@read"}}');
        INSERT INTO part VALUES ('prt_7', 'msg_3', 'ses_1', 1796461206000, 1796461209000, '{"type":"text","text":"Could not edit."}');
        INSERT INTO message VALUES ('msg_4', 'ses_1', 1796461209500, 1796461209500, 'not json at all');"#;

    fn database(dir: &Path, schema: &str, rows: &str) -> PathBuf {
        let db = dir.join("opencode.db");
        let writer = Connection::open(&db).unwrap();
        writer.execute_batch(schema).unwrap();
        writer.execute_batch(rows).unwrap();
        db
    }

    fn names(dir: &Path) -> Vec<std::ffi::OsString> {
        let mut names: Vec<_> = fs::read_dir(dir).unwrap().flatten().map(|entry| entry.file_name()).collect();
        names.sort();
        names
    }

    #[test]
    fn reads_a_v1_session_with_its_usage_a_failed_tool_and_the_end_of_its_turn() {
        let dir = temp("opencode-v1");
        let db = database(&dir, V1, V1_ROWS);
        let before = names(&dir);
        let opencode = Opencode::at(Some(dir.clone()), Some(db.clone()));
        let archive = opencode.archive();
        let listed: Vec<_> = archive
            .iter()
            .map(|item| (item.session_id.as_str(), item.modified, item.size))
            .collect();
        assert_eq!(
            listed,
            [("ses_1", T0 + 9000, 4), ("ses_child", T0 + 2000, 0)],
            "each session has its own stamp"
        );

        let stats = read(opencode.open_archived(&archive[0]).unwrap().as_mut());
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.output, usage.cache_read, usage.cache_write_5m),
            (130, 35, 190, 10),
            "input excludes the cache, reasoning counts as output, the step-finish copy is not counted"
        );
        assert_eq!((stats.prompts, stats.turns, stats.tools, stats.tool_errors), (1, 1, 1, 1));
        assert_eq!(
            stats.last_prompt.as_deref(),
            Some("fix it"),
            "text opencode added is not the prompt"
        );
        assert_eq!(
            stats.status_hint,
            Some("idle"),
            "a finished step without more tool calls ends the turn"
        );
        assert_eq!(
            (stats.cwd.as_deref(), stats.title.as_deref()),
            (Some("/tmp/demo"), Some("Fix the build"))
        );
        assert_eq!(stats.context_tokens, Some(180));
        assert!(stats.cost().0.is_some(), "priced from tokens and model, not from the recorded cost");
        let events: Vec<_> = stats.events.iter().map(|event| (event.text.as_str(), event.error)).collect();
        assert_eq!(
            events,
            [
                ("fix it", false),
                ("edit · /tmp/demo/a.rs", true),
                ("Could not edit.", false),
                ("Turn finished", false)
            ]
        );
        assert_eq!(names(&dir), before, "reading created no journal, -wal or -shm");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn keeps_a_v1_session_busy_while_a_step_asks_for_more_tools() {
        let dir = temp("opencode-busy");
        let rows = V1_ROWS.replace(r#""finish":"stop""#, r#""finish":"tool-calls""#);
        let db = database(&dir, V1, &rows);
        let stats = read(Opencode::reader(&db, "ses_1").as_mut());
        assert_eq!((stats.status_hint, stats.turns), (Some("busy"), 1));
        assert!(!stats.events.iter().any(|event| event.text == "Turn finished"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prefers_the_v2_copy_of_a_session_and_reads_its_recorded_status() {
        let dir = temp("opencode-v2");
        let v2_rows = r#"
            INSERT INTO session_v2 (id, project_id, slug, directory, title, version, time_created, time_updated, time_busy, time_idle)
                VALUES ('ses_1', 'p', 'calm-otter', '/tmp/demo', 'Fix the build', '2.0.1', 1796461200000, 1796461300000, 1796461290000, 1796461209000);
            INSERT INTO session_message VALUES ('msg_a', 'ses_1', 'user', 1, 1796461280000, 1796461280000,
                '{"time":{"created":1796461280000},"text":"and the tests","files":[],"agents":[]}');
            INSERT INTO session_message VALUES ('msg_b', 'ses_1', 'assistant', 2, 1796461282000, 1796461290000,
                '{"time":{"created":1796461282000,"completed":1796461290000},"agent":"build","model":{"id":"claude-sonnet-4-6","providerID":"anthropic"},"content":[],"tokens":{"input":50,"output":5,"reasoning":1,"cache":{"read":100,"write":0}},"cost":0.5}');
            INSERT INTO session_part VALUES ('msg_b', 'ses_1', 0, 'tool', 'c9', 1796461282000, 1796461290000,
                '{"type":"tool","id":"c9","name":"bash","state":{"status":"completed","input":{"command":"cargo test"},"content":[{"type":"text","text":"ok"}]},"time":{"created":1796461282000}}');
            INSERT INTO session_part VALUES ('msg_b', 'ses_1', 1, 'text', NULL, 1796461282000, 1796461290000,
                '{"type":"text","text":"Tests pass."}');
            INSERT INTO session_message VALUES ('msg_c', 'ses_1', 'shell', 3, 1796461291000, 1796461291000,
                '{"time":{"created":1796461291000},"shellID":"sh1","command":"make","status":"exited","exit":2}');
            INSERT INTO session_message VALUES ('msg_d', 'ses_1', 'idle', 4, 1796461295000, 1796461295000,
                '{"time":{"created":1796461295000},"outcome":"succeeded"}');
            INSERT INTO session_message VALUES ('msg_e', 'ses_1', 'something-new', 5, 1796461296000, 1796461296000, '{}');"#;
        let db = database(&dir, &format!("{V1}{V2}"), &format!("{V1_ROWS}{v2_rows}"));
        let before = names(&dir);
        let connection = sqlite::open(&db).unwrap();
        let rows = sessions(&connection);
        drop(connection);
        let listed: Vec<_> = rows
            .iter()
            .map(|row| (row.id.as_str(), row.version.as_deref(), row.status))
            .collect();
        assert_eq!(
            listed,
            [("ses_1", Some("2.0.1"), Some("busy")), ("ses_child", Some("1.14.0"), None)],
            "the v1 copy of an imported session is not listed again"
        );

        let stats = read(Opencode::reader(&db, "ses_1").as_mut());
        let usage = stats.usage();
        assert_eq!(
            (usage.input, usage.output, usage.cache_read),
            (50, 6, 100),
            "only the v2 messages count"
        );
        assert_eq!(
            (stats.prompts, stats.tools, stats.tool_errors),
            (1, 2, 1),
            "the shell command exited with 2"
        );
        assert_eq!(stats.status_hint, Some("idle"));
        let events: Vec<_> = stats.events.iter().map(|event| event.text.as_str()).collect();
        assert_eq!(
            events,
            ["and the tests", "bash · cargo test", "Tests pass.", "shell · make", "Turn finished"],
            "content moved to session_part is read in order"
        );

        // A process of opencode in the session's folder, started before the session last changed, runs it; the
        // subtask in the same folder is never the running session.
        let process = Proc {
            pid: 42,
            started: (T0 + 1000) / 1000,
            cwd: Some(PathBuf::from("/tmp/demo")),
        };
        let rows: Vec<_> = rows.into_iter().map(|row| (db.clone(), row)).collect();
        let lives = sqlite::running(std::slice::from_ref(&process), &rows);
        assert_eq!(lives.len(), 1);
        assert_eq!(
            (
                lives[0].session_id.as_str(),
                lives[0].pid,
                lives[0].status.as_deref(),
                lives[0].name.as_deref()
            ),
            ("ses_1", Some(42), Some("busy"), Some("Fix the build"))
        );
        assert_eq!(
            lives[0].source,
            Source::Sqlite {
                db: db.clone(),
                id: "ses_1".into()
            }
        );
        let late = Proc {
            started: (T0 + 400_000) / 1000,
            ..process
        };
        assert!(
            sqlite::running(&[late], &rows).is_empty(),
            "the session last changed before the process started"
        );
        let opencode = Opencode::at(Some(dir.clone()), Some(db.clone()));
        assert_eq!(opencode.resume_command("ses_1").as_deref(), Some("opencode --session ses_1"));
        assert_eq!(names(&dir), before, "reading created no journal, -wal or -shm");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lists_nothing_without_a_database() {
        let dir = temp("opencode-none");
        let opencode = Opencode::at(Some(dir.clone()), Some(dir.join("opencode.db")));
        assert!(opencode.archive().is_empty());
        assert!(Opencode::at(None, None).archive().is_empty());
        let mut rows = Rows::default();
        assert!(rows.of(&dir.join("opencode.db"), sessions).is_empty());
        assert!(dir.read_dir().unwrap().next().is_none(), "no database was created");
        fs::remove_dir_all(&dir).unwrap();
    }
}
