//! Reading another tool's SQLite database without touching it.
//!
//! The database is opened read-only. A database in WAL mode needs its `-shm` file to be read consistently, and
//! SQLite creates that file when it is missing, even for a read-only connection. So the database is opened with
//! `mode=ro` only while its `-shm` already exists (the tool has it open); otherwise with `immutable=1`, which reads
//! the main file alone and creates nothing. Every query is its own short transaction: no statement is kept open.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, Row};

use super::common::{file_stamp, iso_ms, time_ms};
use super::{Candidate, Live, Proc, Reader, Source, match_running};
use crate::transcript::Stats;

/// How long a query waits for the tool's own write lock before giving up; the next refresh tries again.
const BUSY: Duration = Duration::from_millis(150);

/// Size and time of a database and of its write-ahead log.
type Stamp = (u64, u64, u64, u64);

/// `file:` URI of a database. `?`, `#` and `%` in the path are escaped, a Windows drive gets its leading slash.
fn uri(db: &Path, immutable: bool) -> String {
    let plain = db.to_string_lossy();
    let mut path = String::new();
    for ch in plain.strip_prefix("\\\\?\\").unwrap_or(&plain).chars() {
        match ch {
            '\\' => path.push('/'),
            '?' => path.push_str("%3f"),
            '#' => path.push_str("%23"),
            '%' => path.push_str("%25"),
            other => path.push(other),
        }
    }
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    format!("file:{path}?{}", if immutable { "immutable=1" } else { "mode=ro" })
}

fn sidecar(db: &Path, suffix: &str) -> PathBuf {
    let mut name = db.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Opens `db` for reading only, or `None` when it is not there or not a database.
pub(crate) fn open(db: &Path) -> Option<Connection> {
    if !db.is_file() {
        return None;
    }
    let live = sidecar(db, "-shm").is_file();
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(uri(db, !live), flags).ok()?;
    connection.busy_timeout(BUSY).ok()?;
    Some(connection)
}

/// Size and time of the database and of its write-ahead log: when neither changed, nothing new can be read.
pub(crate) fn stamp(db: &Path) -> Option<Stamp> {
    let (size, modified) = file_stamp(db)?;
    let (wal_size, wal_modified) = file_stamp(&sidecar(db, "-wal")).unwrap_or_default();
    Some((size, modified, wal_size, wal_modified))
}

/// The names of a table's columns, lowercase; empty when there is no such table. Tools change their schema between
/// versions, so a provider asks before it selects.
pub(crate) fn columns(connection: &Connection, table: &str) -> Vec<String> {
    let table: String = table.chars().filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_').collect();
    query(connection, &format!("SELECT name FROM pragma_table_info('{table}')"), &[], |row| {
        text(row, 0)
    })
    .into_iter()
    .map(|name| name.to_lowercase())
    .collect()
}

/// Runs a query and maps its rows; rows `map` returns `None` for are skipped. Any error gives what was read so far.
pub(crate) fn query<T>(connection: &Connection, sql: &str, params: &[&dyn rusqlite::ToSql], map: impl Fn(&Row) -> Option<T>) -> Vec<T> {
    let Ok(mut statement) = connection.prepare(sql) else {
        return Vec::new();
    };
    let Ok(mut rows) = statement.query(params) else { return Vec::new() };
    let mut found = Vec::new();
    while let Ok(Some(row)) = rows.next() {
        if let Some(item) = map(row) {
            found.push(item);
        }
    }
    found
}

/// A column as text, whatever type the tool stored: text, a number, or a blob that is UTF-8.
pub(crate) fn text(row: &Row, column: usize) -> Option<String> {
    match row.get::<_, Value>(column).ok()? {
        Value::Text(text) => Some(text),
        Value::Integer(number) => Some(number.to_string()),
        Value::Real(number) => Some(number.to_string()),
        Value::Blob(bytes) => String::from_utf8(bytes).ok(),
        Value::Null => None,
    }
}

/// A column as a non-negative whole number; a number stored as text or as a float counts too.
pub(crate) fn number(row: &Row, column: usize) -> Option<u64> {
    match row.get::<_, Value>(column).ok()? {
        Value::Integer(number) => u64::try_from(number).ok(),
        Value::Real(number) => (number >= 0.0).then_some(number as u64),
        Value::Text(text) => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|number| *number >= 0.0)
            .map(|number| number as u64),
        _ => None,
    }
}

/// A column as a time in Unix ms: seconds or milliseconds since 1970, an RFC 3339 text, or SQLite's own
/// `YYYY-MM-DD HH:MM:SS` (UTC, what `CURRENT_TIMESTAMP` and `datetime('now')` write).
pub(crate) fn time(row: &Row, column: usize) -> Option<u64> {
    match row.get::<_, Value>(column).ok()? {
        Value::Integer(number) => time_ms(&serde_json::Value::from(number)),
        Value::Real(number) => time_ms(&serde_json::Value::from(number)),
        Value::Text(text) => {
            let text = text.trim();
            iso_ms(text).or_else(|| {
                let utc = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f").ok()?;
                u64::try_from(utc.and_utc().timestamp_millis()).ok()
            })
        }
        _ => None,
    }
}

/// What a database says about one session: enough to list it and to tell whether it runs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct SessionRow {
    pub(crate) id: String,
    pub(crate) cwd: String,
    pub(crate) title: Option<String>,
    pub(crate) version: Option<String>,
    /// Unix ms.
    pub(crate) created: Option<u64>,
    /// When the session last changed, Unix ms.
    pub(crate) updated: u64,
    /// A number that grows with the session's content, such as its message count: with `updated` it tells the
    /// usage index whether the session must be read again.
    pub(crate) size: u64,
    /// A session started by another one (a subagent, a title generator): listed, never the running session of a
    /// process.
    pub(crate) child: bool,
    /// The status the tool recorded, if it records one.
    pub(crate) status: Option<&'static str>,
}

/// The session rows of databases, read again only when a database or its log changed.
#[derive(Default)]
pub(crate) struct Rows {
    cache: HashMap<PathBuf, (Stamp, Vec<SessionRow>)>,
}

impl Rows {
    /// The rows of `db`, from `read` when the database changed since the last call.
    pub(crate) fn of(&mut self, db: &Path, read: impl FnOnce(&Connection) -> Vec<SessionRow>) -> Vec<SessionRow> {
        let Some(stamp) = stamp(db) else {
            self.cache.remove(db);
            return Vec::new();
        };
        if let Some((seen, rows)) = self.cache.get(db)
            && *seen == stamp
        {
            return rows.clone();
        }
        // A database that cannot be opened right now keeps what was read before.
        let Some(connection) = open(db) else {
            return self.cache.get(db).map(|(_, rows)| rows.clone()).unwrap_or_default();
        };
        let rows = read(&connection);
        self.cache.insert(db.to_path_buf(), (stamp, rows.clone()));
        rows
    }

    /// Forgets the databases that are no longer listed.
    pub(crate) fn keep(&mut self, dbs: &[PathBuf]) {
        self.cache.retain(|db, _| dbs.contains(db));
    }
}

/// The sessions of `rows` that run now: a process of the tool sits in the session's folder and the session changed
/// since the process started ([`match_running`]). Sessions started by other sessions are left out.
pub(crate) fn running(processes: &[Proc], rows: &[(PathBuf, SessionRow)]) -> Vec<Live> {
    if processes.is_empty() {
        return Vec::new();
    }
    let open: Vec<&(PathBuf, SessionRow)> = rows.iter().filter(|(_, row)| !row.child && !row.cwd.is_empty()).collect();
    let candidates: Vec<Candidate> = open
        .iter()
        .map(|(_, row)| Candidate {
            cwd: row.cwd.clone(),
            modified: row.updated,
        })
        .collect();
    match_running(processes, &candidates)
        .into_iter()
        .filter_map(|(index, pid)| {
            let (db, row) = open.get(index)?;
            Some(Live {
                session_id: row.id.clone(),
                pid: Some(pid),
                cwd: row.cwd.clone(),
                name: row.title.clone(),
                started_at: row.created,
                status: row.status.map(str::to_string),
                status_since: None,
                version: row.version.clone(),
                kind: None,
                entrypoint: None,
                source: Source::Sqlite {
                    db: db.clone(),
                    id: row.id.clone(),
                },
            })
        })
        .collect()
}

/// Reads one session out of a database: `load` runs again from scratch whenever the database or its log changed.
pub(crate) struct SqliteReader<F: Fn(&Connection, &str, &mut Stats) + Send> {
    db: PathBuf,
    id: String,
    stamp: Option<(u64, u64, u64, u64)>,
    load: F,
}

impl<F: Fn(&Connection, &str, &mut Stats) + Send> SqliteReader<F> {
    /// `load(connection, session id, sink)` fills `sink` with everything the database holds about the session.
    pub(crate) fn new(db: PathBuf, id: String, load: F) -> Self {
        SqliteReader { db, id, stamp: None, load }
    }
}

impl<F: Fn(&Connection, &str, &mut Stats) + Send> Reader for SqliteReader<F> {
    fn refresh(&mut self, _budget: u64, sink: &mut Stats) -> std::io::Result<()> {
        let stamp = stamp(&self.db).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
        if self.stamp == Some(stamp) {
            return Ok(());
        }
        // A database that is busy right now is read at the next refresh.
        let Some(connection) = open(&self.db) else { return Ok(()) };
        let mut fresh = Stats::default();
        (self.load)(&connection, &self.id, &mut fresh);
        *sink = fresh;
        self.stamp = Some(stamp);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::testing::temp;
    use super::*;
    use std::fs;

    #[test]
    fn builds_file_uris() {
        assert_eq!(uri(Path::new("/home/me/data.db"), true), "file:/home/me/data.db?immutable=1");
        assert_eq!(
            uri(Path::new("C:\\Users\\me\\a b\\data.db"), false),
            "file:/C:/Users/me/a b/data.db?mode=ro"
        );
        assert_eq!(
            uri(Path::new("\\\\?\\C:\\x\\50%#1?.db"), true),
            "file:/C:/x/50%25%231%3f.db?immutable=1"
        );
    }

    #[test]
    fn reads_a_database_without_creating_files_next_to_it() {
        let dir = temp("sqlite");
        let db = dir.join("sessions #1.db");
        {
            let writer = Connection::open(&db).unwrap();
            writer
                .execute_batch(
                    "CREATE TABLE sessions (id TEXT, tokens INTEGER, cost REAL, note BLOB);
                     INSERT INTO sessions VALUES ('s-1', 120, 0.5, x'6f6b'), ('s-2', '7', -1.0, NULL);",
                )
                .unwrap();
        }
        let before: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.file_name()).collect();
        let connection = open(&db).unwrap();
        assert_eq!(columns(&connection, "sessions"), ["id", "tokens", "cost", "note"]);
        assert!(columns(&connection, "nothing; DROP TABLE sessions").is_empty());
        let rows = query(
            &connection,
            "SELECT id, tokens, cost, note FROM sessions WHERE id = ?1",
            &[&"s-1"],
            |row| Some((text(row, 0)?, number(row, 1)?, text(row, 2)?, text(row, 3))),
        );
        assert_eq!(rows, [("s-1".to_string(), 120, "0.5".to_string(), Some("ok".to_string()))]);
        let loose = query(&connection, "SELECT tokens, cost FROM sessions WHERE id = 's-2'", &[], |row| {
            Some((number(row, 0), number(row, 1)))
        });
        assert_eq!(loose, [(Some(7), None)], "a number kept as text is read, a negative one is not");
        assert!(query(&connection, "SELECT missing FROM sessions", &[], |row| text(row, 0)).is_empty());
        assert!(
            connection.execute("INSERT INTO sessions (id) VALUES ('x')", []).is_err(),
            "the connection cannot write"
        );
        drop(connection);
        let after: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(before, after, "no journal, -wal or -shm appeared");

        let mut reader = SqliteReader::new(db.clone(), "s-1".into(), |connection: &Connection, id: &str, sink: &mut Stats| {
            for tokens in query(connection, "SELECT tokens FROM sessions WHERE id = ?1", &[&id], |row| {
                number(row, 0)
            }) {
                sink.prompt(None, &format!("{tokens} tokens"));
            }
        });
        let mut stats = Stats::default();
        reader.refresh(0, &mut stats).unwrap();
        reader.refresh(0, &mut stats).unwrap();
        assert_eq!(
            (stats.prompts, stats.last_prompt.as_deref()),
            (1, Some("120 tokens")),
            "an unchanged database is not read again"
        );
        assert!(open(&dir.join("missing.db")).is_none());
        fs::write(dir.join("text.db"), "not a database").unwrap();
        let broken = open(&dir.join("text.db"));
        assert!(broken.is_none_or(|connection| columns(&connection, "sessions").is_empty()));
        fs::remove_dir_all(&dir).unwrap();
    }
}
