//! Crush: one SQLite database per project, `<project>/.crush/crush.db` (the project's `data_directory`). The
//! projects are listed in `projects.json` (`{projects: [{path, data_dir, last_accessed}]}`) in Crush's global data
//! folder: `$CRUSH_GLOBAL_DATA`, else `$XDG_DATA_HOME/crush`, else `%LOCALAPPDATA%\crush` on Windows and
//! `~/.local/share/crush` on macOS and Linux.
//!
//! - `sessions(id, parent_session_id, title, message_count, prompt_tokens, completion_tokens, cost, updated_at,
//!   created_at, …)`, times in Unix seconds;
//! - `messages(id, session_id, role, parts, model, provider, created_at, updated_at, finished_at, …)`, `parts` a list
//!   of `{type, data}`: `text{text, hidden}`, `reasoning`, `tool_call{id, name, input, finished}`,
//!   `tool_result{tool_call_id, name, is_error}`, `finish{reason, time}`, `shell_command{command, exit_code}`, ….
//!
//! Verified in upstream source (charmbracelet/crush): `internal/config/load.go` (`GlobalConfigData`: the global data
//! folder per OS), `internal/projects/projects.go` (`projects.json` next to it), `internal/config/config.go` and
//! `load.go` (data directory `.crush`, made absolute), `internal/db/connect.go` (`crush.db`), `internal/db/migrations`
//! (tables), `internal/message/message.go` and `content.go` (parts, finish reasons, roles), `internal/agent/agent.go`
//! (`updateSessionTokenCounters`), `internal/cmd/root.go` (`crush --session <id>`).
//!
//! No usage is reported. Despite their names, `prompt_tokens` and `completion_tokens` of a session hold the size of
//! the last request (`updateSessionTokenCounters` sets them, it does not add), and messages carry no tokens; only the
//! cost in dollars accumulates, and a tool's own cost is never used. The last request's size is shown as the context.
//!
//! Crush records no pid and no status: a session counts as running when a `crush` process sits in the project's folder
//! and the session changed since the process started, and the status is read off the last message, so it is inferred.

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;

use super::common::{file_stamp, text_at};
use super::sqlite::{self, Rows, SessionRow, SqliteReader, columns, number, query, text};
use super::{Archived, Live, ProcessTable, Provider, Reader, Source, home};
use crate::transcript::{Stats, lenient, summarize_input};

pub const ID: &str = "crush";
/// `projects.json` is a few KB; one far larger is not one.
const MAX_PROJECTS: u64 = 4 << 20;
/// Tools whose `file_path` argument names a file they change.
const EDIT_TOOLS: &[&str] = &["edit", "multiedit", "write"];

/// The fields of a project that are read; `last_accessed` and anything newer are not.
#[derive(Debug, Clone, Default, Deserialize)]
struct Project {
    #[serde(default, deserialize_with = "lenient")]
    path: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    data_dir: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ProjectList {
    #[serde(default, deserialize_with = "lenient")]
    projects: Option<Vec<Value>>,
}

/// `(project folder, database)` of every project.
type Projects = Vec<(String, PathBuf)>;

/// `(project folder, database)` of every project in `projects.json`.
fn projects(file: &Path) -> Projects {
    let Some((size, _)) = file_stamp(file) else { return Vec::new() };
    if size > MAX_PROJECTS {
        return Vec::new();
    }
    let Ok(bytes) = std::fs::read(file) else { return Vec::new() };
    let Ok(list) = serde_json::from_slice::<ProjectList>(&bytes) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for project in list.projects.unwrap_or_default() {
        let Ok(project) = serde_json::from_value::<Project>(project) else {
            continue;
        };
        let Some(path) = project.path.filter(|path| !path.is_empty()) else {
            continue;
        };
        let data = match project.data_dir.filter(|dir| !dir.is_empty()).map(PathBuf::from) {
            Some(dir) if dir.is_absolute() => dir,
            Some(dir) => Path::new(&path).join(dir),
            None => Path::new(&path).join(".crush"),
        };
        let db = data.join("crush.db");
        if !found.iter().any(|(_, known)| *known == db) {
            found.push((path, db));
        }
    }
    found
}

fn pick(cols: &[String], column: &str) -> String {
    if cols.iter().any(|name| name == column) {
        column.to_string()
    } else {
        "NULL".to_string()
    }
}

/// Every session of a project's database; the project's folder is the sessions' folder.
fn sessions(connection: &Connection, cwd: &str) -> Vec<SessionRow> {
    let cols = columns(connection, "sessions");
    if !["id", "updated_at"].iter().all(|column| cols.iter().any(|name| name == column)) {
        return Vec::new();
    }
    let sql = format!(
        "SELECT id, {}, {}, updated_at, {}, {} FROM sessions",
        pick(&cols, "title"),
        pick(&cols, "created_at"),
        pick(&cols, "message_count"),
        pick(&cols, "parent_session_id"),
    );
    query(connection, &sql, &[], |row| {
        Some(SessionRow {
            id: text(row, 0)?,
            cwd: cwd.to_string(),
            title: text(row, 1).filter(|title| !title.trim().is_empty()),
            version: None,
            created: sqlite::time(row, 2),
            updated: sqlite::time(row, 3).unwrap_or(0),
            size: number(row, 4).unwrap_or(0),
            child: text(row, 5).is_some_and(|parent| !parent.is_empty()),
            status: None,
        })
    })
}

/// The parts of a message as `(type, data)`; `None` when the message is not a list of parts.
fn parts(raw: &str) -> Option<Vec<(String, Value)>> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) else {
        return None;
    };
    let parts = items
        .into_iter()
        .filter_map(|mut item| {
            let kind = text_at(&item, &["type"])?.to_string();
            Some((kind, item.get_mut("data").map(Value::take).unwrap_or(Value::Null)))
        })
        .collect();
    Some(parts)
}

/// Everything a project's database holds about one session.
fn load(connection: &Connection, id: &str, sink: &mut Stats) {
    let cols = columns(connection, "sessions");
    let sql = format!(
        "SELECT {}, {}, {} FROM sessions WHERE id = ?1",
        pick(&cols, "title"),
        pick(&cols, "prompt_tokens"),
        pick(&cols, "completion_tokens")
    );
    let mut context = None;
    if let Some((title, prompt, completion)) = query(connection, &sql, &[&id], |row| Some((text(row, 0), number(row, 1), number(row, 2))))
        .into_iter()
        .next()
    {
        sink.title = title.filter(|title| !title.trim().is_empty());
        context = Some(prompt.unwrap_or(0) + completion.unwrap_or(0)).filter(|tokens| *tokens > 0);
    }
    let mcols = columns(connection, "messages");
    if !["session_id", "role", "parts"]
        .iter()
        .all(|column| mcols.iter().any(|name| name == column))
    {
        return;
    }
    let sql = format!(
        "SELECT role, parts, {}, {} FROM messages WHERE session_id = ?1 ORDER BY {}, rowid",
        pick(&mcols, "model"),
        pick(&mcols, "created_at"),
        pick(&mcols, "created_at"),
    );
    let mut turn: Option<Option<u64>> = None;
    let mut last = None;
    for (role, raw, model, at) in query(connection, &sql, &[&id], |row| {
        Some((text(row, 0)?, text(row, 1)?, text(row, 2), sqlite::time(row, 3)))
    }) {
        let Some(parts) = parts(&raw) else { continue };
        sink.touch(at);
        last = at.or(last);
        if let Some(model) = model.filter(|model| !model.is_empty()) {
            sink.model = Some(model);
        }
        let mut texts = Vec::new();
        let mut finish = None;
        for (kind, data) in parts {
            match kind.as_str() {
                "text" if data.get("hidden").and_then(Value::as_bool) != Some(true) => {
                    if let Some(text) = text_at(&data, &["text"]).filter(|text| !text.trim().is_empty()) {
                        texts.push(text.to_string());
                    }
                }
                "tool_call" => {
                    let name = text_at(&data, &["name"]).unwrap_or("tool");
                    let input = text_at(&data, &["input"]).and_then(|input| serde_json::from_str::<Value>(input).ok());
                    let args = input.as_ref().and_then(Value::as_object);
                    let edited = args
                        .filter(|_| EDIT_TOOLS.contains(&name))
                        .and_then(|args| args.get("file_path")?.as_str());
                    let detail = args.and_then(summarize_input);
                    sink.tool_call(at, text_at(&data, &["id"]).map(str::to_string), name, detail.as_deref(), edited);
                }
                "tool_result" => {
                    let failed = data.get("is_error").and_then(Value::as_bool) == Some(true);
                    sink.tool_result(text_at(&data, &["tool_call_id"]), failed, at);
                    sink.set_status("busy", at);
                }
                "shell_command" => {
                    sink.tool_call(at, None, "shell", text_at(&data, &["command"]), None);
                    let exit = data.get("exit_code").and_then(Value::as_i64).unwrap_or(0);
                    sink.tool_result(None, exit != 0, at);
                }
                "finish" => finish = Some(text_at(&data, &["reason"]).unwrap_or("unknown").to_string()),
                _ => {}
            }
        }
        let text = texts.join(" ");
        match role.as_str() {
            "user" if !text.is_empty() => {
                sink.prompt(at, &text);
                turn = Some(at);
                sink.set_status("busy", at);
            }
            "assistant" => {
                if !text.is_empty() {
                    sink.reply(at, &text);
                }
                match finish.as_deref() {
                    // No finish part yet: the reply is streaming. `tool_use`: the tools run, then the model again.
                    None | Some("tool_use") => sink.set_status("busy", at),
                    Some(_) => {
                        if let Some(started) = turn.take() {
                            sink.turn_done(at, at.zip(started).map(|(end, start)| end.saturating_sub(start)));
                        }
                        sink.set_status("idle", at);
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(tokens) = context {
        sink.set_context(tokens, None, last);
    }
}

pub struct Crush {
    data: Option<PathBuf>,
    rows: Rows,
    /// `projects.json` as read last, with its size and time then.
    projects: Option<((u64, u64), Projects)>,
}

impl Crush {
    pub fn new() -> Self {
        let absolute = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|dir| dir.is_absolute());
        let data = absolute("CRUSH_GLOBAL_DATA")
            .or_else(|| absolute("XDG_DATA_HOME").map(|dir| dir.join("crush")))
            .or_else(|| {
                if cfg!(windows) {
                    absolute("LOCALAPPDATA")
                        .or_else(|| home().map(|home| home.join("AppData").join("Local")))
                        .map(|dir| dir.join("crush"))
                } else {
                    home().map(|home| home.join(".local").join("share").join("crush"))
                }
            });
        Crush::at(data)
    }

    pub fn at(data: Option<PathBuf>) -> Self {
        Crush {
            data,
            rows: Rows::default(),
            projects: None,
        }
    }

    fn projects_file(&self) -> Option<PathBuf> {
        Some(self.data.as_ref()?.join("projects.json"))
    }

    /// The projects, read again only when `projects.json` changed.
    fn cached_projects(&mut self) -> Projects {
        let Some(file) = self.projects_file() else { return Vec::new() };
        let Some(stamp) = file_stamp(&file) else {
            self.projects = None;
            return Vec::new();
        };
        match &self.projects {
            Some((seen, list)) if *seen == stamp => list.clone(),
            _ => {
                let list = projects(&file);
                self.projects = Some((stamp, list.clone()));
                list
            }
        }
    }

    fn reader(db: &Path, id: &str) -> Box<dyn Reader> {
        Box::new(SqliteReader::new(db.to_path_buf(), id.to_string(), load))
    }
}

impl Default for Crush {
    fn default() -> Self {
        Crush::new()
    }
}

impl Provider for Crush {
    fn id(&self) -> &'static str {
        ID
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.data.clone()
    }

    fn discover(&mut self, procs: &mut ProcessTable) -> Vec<Live> {
        let processes = procs.of_tool("crush", &["@charmland/crush"]);
        if processes.is_empty() {
            return Vec::new();
        }
        let projects = self.cached_projects();
        let mut rows = Vec::new();
        for (cwd, db) in &projects {
            rows.extend(
                self.rows
                    .of(db, |connection| sessions(connection, cwd))
                    .into_iter()
                    .map(|row| (db.clone(), row)),
            );
        }
        let dbs: Vec<PathBuf> = projects.into_iter().map(|(_, db)| db).collect();
        self.rows.keep(&dbs);
        sqlite::running(&processes, &rows)
    }

    fn open(&self, live: &Live) -> Option<Box<dyn Reader>> {
        let Source::Sqlite { db, id } = &live.source else { return None };
        Some(Crush::reader(db, id))
    }

    fn archive(&self) -> Vec<Archived> {
        let Some(file) = self.projects_file() else { return Vec::new() };
        let mut found = Vec::new();
        for (cwd, db) in projects(&file) {
            let Some(connection) = sqlite::open(&db) else { continue };
            found.extend(sessions(&connection, &cwd).into_iter().map(|row| Archived {
                session_id: row.id.clone(),
                source: Source::Sqlite {
                    db: db.clone(),
                    id: row.id,
                },
                modified: row.updated,
                size: row.size,
            }));
        }
        found
    }

    fn open_archived(&self, archived: &Archived) -> Option<Box<dyn Reader>> {
        let Source::Sqlite { db, id } = &archived.source else { return None };
        Some(Crush::reader(db, id))
    }

    fn resume_command(&self, session_id: &str) -> Option<String> {
        Some(format!("crush --session {session_id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Proc;
    use super::super::common::testing::{read, temp};
    use super::*;
    use std::fs;

    /// The tables as `internal/db/migrations` leave them (every `Up` applied), triggers left out.
    const SCHEMA: &str = "
        CREATE TABLE sessions (id TEXT PRIMARY KEY, parent_session_id TEXT, title TEXT NOT NULL,
            message_count INTEGER NOT NULL DEFAULT 0 CHECK (message_count >= 0),
            prompt_tokens INTEGER NOT NULL DEFAULT 0 CHECK (prompt_tokens >= 0),
            completion_tokens INTEGER NOT NULL DEFAULT 0 CHECK (completion_tokens >= 0),
            cost REAL NOT NULL DEFAULT 0.0 CHECK (cost >= 0.0), updated_at INTEGER NOT NULL, created_at INTEGER NOT NULL,
            summary_message_id TEXT, todos TEXT, channel TEXT);
        CREATE TABLE messages (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, role TEXT NOT NULL,
            parts TEXT NOT NULL default '[]', model TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
            finished_at INTEGER, provider TEXT, is_summary_message INTEGER DEFAULT 0 NOT NULL, prism_model_id TEXT,
            prism_model_name TEXT, prism_hypercredit_savings REAL, prism_dollar_savings REAL, model_name TEXT,
            prism_model_effort_id TEXT, prism_model_effort_name TEXT);";

    const T0: u64 = 1_796_461_200_000;

    /// A session: a prompt, an edit that fails, a reply that ends the turn. Every name is real, every value made up.
    const ROWS: &str = r#"
        INSERT INTO sessions (id, parent_session_id, title, message_count, prompt_tokens, completion_tokens, cost, updated_at, created_at)
            VALUES ('s-1', NULL, 'Fix the build', 4, 12000, 300, 0.42, 1796461209, 1796461200),
                   ('s-task', 's-1', 'Agent task', 0, 0, 0, 0, 1796461202, 1796461201);
        INSERT INTO messages (id, session_id, role, parts, model, provider, created_at, updated_at, finished_at) VALUES
            ('m1', 's-1', 'user', '[{"type":"text","data":{"text":"fix it"}},{"type":"text","data":{"text":"go on","hidden":true}}]', NULL, NULL, 1796461200, 1796461200, NULL),
            ('m2', 's-1', 'assistant', '[{"type":"reasoning","data":{"thinking":"hm"}},{"type":"tool_call","data":{"id":"c1","name":"edit","input":"{\"file_path\":\"/tmp/demo/a.go\",\"old_string\":\"x\"}","finished":true}},{"type":"finish","data":{"reason":"tool_use","time":1796461203}}]', 'claude-sonnet-4-6', 'anthropic', 1796461202, 1796461203, 1796461203),
            ('m3', 's-1', 'tool', '[{"type":"tool_result","data":{"tool_call_id":"c1","name":"edit","content":"no match","is_error":true}}]', NULL, NULL, 1796461204, 1796461204, NULL),
            ('m4', 's-1', 'assistant', '[{"type":"text","data":{"text":"The text was not found."}},{"type":"brand_new","data":{}},{"type":"finish","data":{"reason":"end_turn","time":1796461209}}]', 'claude-sonnet-4-6', 'anthropic', 1796461208, 1796461209, 1796461209),
            ('m5', 's-1', 'assistant', 'not json', NULL, NULL, 1796461209, 1796461209, NULL);"#;

    /// A global data folder with `projects.json` naming one project, whose database is filled.
    fn setup(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = temp(name);
        let global = dir.join("global");
        let project = dir.join("demo");
        let data = project.join(".crush");
        fs::create_dir_all(&global).unwrap();
        fs::create_dir_all(&data).unwrap();
        let list = serde_json::json!({"projects": [
            {"path": project.to_string_lossy(), "data_dir": data.to_string_lossy(), "last_accessed": "2026-12-05T09:00:00Z"},
            {"path": dir.join("gone").to_string_lossy(), "data_dir": ".crush"},
            {"path": 7},
        ]});
        fs::write(global.join("projects.json"), list.to_string()).unwrap();
        let db = data.join("crush.db");
        let writer = Connection::open(&db).unwrap();
        writer.execute_batch(SCHEMA).unwrap();
        writer.execute_batch(ROWS).unwrap();
        (dir, global, project)
    }

    fn names(dir: &Path) -> Vec<std::ffi::OsString> {
        let mut names: Vec<_> = fs::read_dir(dir).unwrap().flatten().map(|entry| entry.file_name()).collect();
        names.sort();
        names
    }

    #[test]
    fn reads_a_session_timeline_and_reports_no_usage_crush_does_not_count() {
        let (dir, global, project) = setup("crush");
        let data = project.join(".crush");
        let before = names(&data);
        let crush = Crush::at(Some(global.clone()));
        assert!(crush.found());
        let archive = crush.archive();
        let listed: Vec<_> = archive
            .iter()
            .map(|item| (item.session_id.as_str(), item.modified, item.size))
            .collect();
        assert_eq!(
            listed,
            [("s-1", T0 + 9000, 4), ("s-task", T0 + 2000, 0)],
            "the missing project is skipped"
        );

        let stats = read(crush.open_archived(&archive[0]).unwrap().as_mut());
        assert!(
            stats.usage().is_empty(),
            "the session's token columns hold the last request, not a total"
        );
        assert_eq!(stats.cost(), (None, false));
        assert_eq!(stats.context_tokens, Some(12_300));
        assert_eq!(stats.model.as_deref(), Some("claude-sonnet-4-6"));
        assert_eq!((stats.prompts, stats.turns, stats.tools, stats.tool_errors), (1, 1, 1, 1));
        assert_eq!(
            stats.last_prompt.as_deref(),
            Some("fix it"),
            "a hidden continuation is not part of the prompt"
        );
        assert_eq!(stats.status_hint, Some("idle"));
        assert_eq!(stats.title.as_deref(), Some("Fix the build"));
        let events: Vec<_> = stats.events.iter().map(|event| (event.text.as_str(), event.error)).collect();
        assert_eq!(
            events,
            [
                ("fix it", false),
                ("edit · /tmp/demo/a.go", true),
                ("The text was not found.", false),
                ("Turn finished", false)
            ]
        );
        assert_eq!(crush.resume_command("s-1").as_deref(), Some("crush --session s-1"));
        assert_eq!(names(&data), before, "reading created no journal, -wal or -shm");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stays_busy_while_a_reply_streams_or_its_tools_run() {
        let (dir, _, project) = setup("crush-busy");
        let db = project.join(".crush").join("crush.db");
        {
            let writer = Connection::open(&db).unwrap();
            writer.execute_batch("DELETE FROM messages WHERE id IN ('m4', 'm5');").unwrap();
        }
        assert_eq!(
            read(Crush::reader(&db, "s-1").as_mut()).status_hint,
            Some("busy"),
            "a tool result is followed by the model"
        );
        {
            let writer = Connection::open(&db).unwrap();
            writer
                .execute_batch(
                    r#"INSERT INTO messages (id, session_id, role, parts, created_at, updated_at)
                       VALUES ('m6', 's-1', 'assistant', '[{"type":"text","data":{"text":"Looking"}}]', 1796461210, 1796461210);"#,
                )
                .unwrap();
        }
        let stats = read(Crush::reader(&db, "s-1").as_mut());
        assert_eq!(
            (stats.status_hint, stats.turns),
            (Some("busy"), 1),
            "a reply without a finish part is still streaming"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn finds_the_running_session_of_a_crush_process_in_its_project() {
        let (dir, global, project) = setup("crush-live");
        let mut crush = Crush::at(Some(global.clone()));
        let projects = crush.cached_projects();
        assert_eq!(projects.len(), 2, "both named projects, the malformed entry skipped");
        let db = project.join(".crush").join("crush.db");
        let cwd = project.to_string_lossy().into_owned();
        let rows: Vec<_> = crush
            .rows
            .of(&db, |connection| sessions(connection, &cwd))
            .into_iter()
            .map(|row| (db.clone(), row))
            .collect();
        let process = Proc {
            pid: 9,
            started: T0 / 1000,
            cwd: Some(project.clone()),
        };
        let lives = sqlite::running(&[process], &rows);
        assert_eq!(lives.len(), 1, "the agent task of the session is not a running session of its own");
        assert_eq!(
            (
                lives[0].session_id.as_str(),
                lives[0].pid,
                lives[0].cwd.as_str(),
                lives[0].status.as_deref()
            ),
            ("s-1", Some(9), cwd.as_str(), None)
        );
        assert!(Crush::at(Some(dir.join("nothing"))).archive().is_empty());
        assert!(Crush::at(None).archive().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
