//! Reading another tool's SQLite database without touching it.
//!
//! The database is opened read-only, in the way that creates no file next to it. Which way that is depends on how
//! the database keeps its transactions, which its header tells ([`journal`]):
//! - a rollback journal: `mode=ro`. A query holds the database's shared lock while it runs, so a transaction the
//!   tool is committing is never read half written, and nothing is created.
//! - a write-ahead log whose `-wal` and `-shm` are both there (the tool has the database open): `mode=ro`, which
//!   reads what is committed to the log through the `-shm` that exists.
//! - a write-ahead log with either file missing: `immutable=1`, which reads the main file alone and takes no lock.
//!   With `mode=ro` SQLite creates the missing `-shm` and `-wal` even for a read-only connection and leaves them
//!   behind (measured: the test below fails with it). The price is paid when a `-wal` lies there without its
//!   `-shm` (a database copied without it): what is committed to that log and not yet moved into the main file is
//!   not read until the tool opens the database again.
//!
//! Every query is its own short transaction: no statement is kept open.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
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

/// The prefix of a Windows path that names a network share in its long form: `\\?\UNC\server\share\…`.
const VERBATIM_UNC: &str = "\\\\?\\UNC\\";

/// `file:` URI of a database, with an empty authority: `file:///home/me/data.db`, `file:///C:/x/data.db` for a
/// Windows drive and `file:////server/share/data.db` for a Windows network share. The long form of a Windows path
/// (`\\?\C:\…`, `\\?\UNC\server\share\…`) is written as the short one, and what a URI gives a meaning (`%`, `?`, `#`)
/// and spaces are percent-encoded.
fn uri(db: &Path, immutable: bool) -> String {
    let plain = db.to_string_lossy();
    let (share, rest) = match plain.get(..VERBATIM_UNC.len()) {
        Some(prefix) if prefix.eq_ignore_ascii_case(VERBATIM_UNC) => (true, &plain[VERBATIM_UNC.len()..]),
        _ => (false, plain.strip_prefix("\\\\?\\").unwrap_or(&plain)),
    };
    let drive = rest.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && rest.as_bytes().get(1) == Some(&b':');
    // Elsewhere a backslash is a character of a file's name.
    let windows = cfg!(windows) || share || drive || rest.starts_with("\\\\");
    let mut path = String::from(if share { "//" } else { "" });
    for ch in rest.chars() {
        match ch {
            '\\' if windows => path.push('/'),
            '%' => path.push_str("%25"),
            '?' => path.push_str("%3F"),
            '#' => path.push_str("%23"),
            ' ' => path.push_str("%20"),
            other => path.push(other),
        }
    }
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    format!("file://{path}?{}", if immutable { "immutable=1" } else { "mode=ro" })
}

/// How a database keeps its transactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Journal {
    Rollback,
    Wal,
}

/// Read from the header of the database: after the 16 bytes `SQLite format 3\0` and the page size, bytes 18 and 19
/// are the write and read version of the file format, both 1 with a rollback journal and 2 with a write-ahead log.
/// `None` for an empty file, for one that is no database and for a version this does not know.
fn journal(db: &Path) -> Option<Journal> {
    let mut header = [0u8; 20];
    File::open(db).ok()?.read_exact(&mut header).ok()?;
    if !header.starts_with(b"SQLite format 3\0") {
        return None;
    }
    match (header[18], header[19]) {
        (1, 1) => Some(Journal::Rollback),
        (1 | 2, 1 | 2) => Some(Journal::Wal),
        _ => None,
    }
}

fn sidecar(db: &Path, suffix: &str) -> PathBuf {
    let mut name = db.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Whether `db` is opened with `immutable=1` (the main file alone, no locks) and not with `mode=ro`: see the module
/// doc. A file whose header tells nothing is opened the way that can create nothing.
fn immutable(db: &Path) -> bool {
    match journal(db) {
        Some(Journal::Rollback) => false,
        Some(Journal::Wal) => !(sidecar(db, "-wal").is_file() && sidecar(db, "-shm").is_file()),
        None => true,
    }
}

/// Opens `db` for reading only, or `None` when it is not there, not a database, or cannot be read right now: the
/// tool holds its write lock for longer than [`BUSY`], or left a journal that only a writer can roll back. Told
/// here, once, so that a query that finds nothing means there is nothing.
pub(crate) fn open(db: &Path) -> Option<Connection> {
    if !db.is_file() {
        return None;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(uri(db, immutable(db)), flags).ok()?;
    connection.busy_timeout(BUSY).ok()?;
    connection
        .query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get::<_, i64>(0))
        .ok()?;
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

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// The rows of the table `t`, or `None` when the database cannot be opened.
    fn count(db: &Path) -> Option<u64> {
        let connection = open(db)?;
        query(&connection, "SELECT count(*) FROM t", &[], |row| number(row, 0))
            .first()
            .copied()
    }

    #[test]
    fn builds_file_uris() {
        assert_eq!(uri(Path::new("/home/me/data.db"), true), "file:///home/me/data.db?immutable=1");
        assert_eq!(
            uri(Path::new("C:\\Users\\me\\a b\\data.db"), false),
            "file:///C:/Users/me/a%20b/data.db?mode=ro"
        );
        assert_eq!(uri(Path::new("\\\\?\\C:\\x"), false), "file:///C:/x?mode=ro");
        assert_eq!(
            uri(Path::new("\\\\?\\C:\\x\\50%#1?.db"), true),
            "file:///C:/x/50%25%231%3F.db?immutable=1"
        );
        // A network share, in its short and in its long form: four slashes, or SQLite takes the server for a URI
        // authority and refuses it.
        assert_eq!(uri(Path::new("\\\\srv\\share\\x.db"), false), "file:////srv/share/x.db?mode=ro");
        assert_eq!(
            uri(Path::new("\\\\?\\UNC\\srv\\share\\x.db"), false),
            "file:////srv/share/x.db?mode=ro"
        );
        assert_eq!(
            uri(Path::new("\\\\?\\unc\\srv\\my share\\a#b.db"), true),
            "file:////srv/my%20share/a%23b.db?immutable=1"
        );
        if !cfg!(windows) {
            assert_eq!(uri(Path::new("/data/a\\b.db"), true), "file:///data/a\\b.db?immutable=1");
        }
    }

    #[test]
    fn reads_a_rollback_journal_database_under_its_lock() {
        let dir = temp("sqlite-rollback");
        let db = dir.join("r.db");
        let writer = Connection::open(&db).unwrap();
        writer.execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1);").unwrap();
        assert_eq!(journal(&db), Some(Journal::Rollback));
        assert!(!immutable(&db), "opened with mode=ro");
        let before = names(&dir);
        assert_eq!(count(&db), Some(1));
        assert_eq!(names(&dir), before, "no journal appeared");

        // While the tool holds its write lock the database is not read: better than read half written, and
        // better than a query that finds nothing.
        writer.execute_batch("BEGIN EXCLUSIVE; INSERT INTO t VALUES (2);").unwrap();
        assert!(open(&db).is_none());
        writer.execute_batch("COMMIT;").unwrap();
        assert_eq!(count(&db), Some(2));
        assert_eq!(names(&dir), before);
        drop(writer);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_a_write_ahead_log_database_without_creating_files() {
        let dir = temp("sqlite-wal");
        let live = dir.join("live");
        fs::create_dir_all(&live).unwrap();
        let db = live.join("w.db");
        let writer = Connection::open(&db).unwrap();
        let mode: String = writer.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0)).unwrap();
        assert_eq!(mode, "wal");
        // The first row is moved into the main file, the second stays in the log.
        writer.execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1);").unwrap();
        writer.execute_batch("PRAGMA wal_checkpoint(FULL);").unwrap();
        writer
            .execute_batch("PRAGMA wal_autocheckpoint=0; INSERT INTO t VALUES (2);")
            .unwrap();
        assert_eq!(journal(&db), Some(Journal::Wal));

        // The tool has it open: `-wal` and `-shm` are there, and what is committed to the log is read.
        let before = names(&live);
        assert_eq!(before, ["w.db", "w.db-shm", "w.db-wal"]);
        assert!(!immutable(&db), "opened with mode=ro");
        assert_eq!(count(&db), Some(2));
        assert_eq!(names(&live), before);

        // A file is missing: SQLite would create it, so the main file is read alone. With the log but without its
        // `-shm` that leaves out the row that is only in the log.
        for (wal, shm) in [(true, false), (false, true), (false, false)] {
            let copy = dir.join(format!("copy-{wal}-{shm}"));
            fs::create_dir_all(&copy).unwrap();
            let db_copy = copy.join("w.db");
            fs::copy(&db, &db_copy).unwrap();
            if wal {
                fs::copy(sidecar(&db, "-wal"), sidecar(&db_copy, "-wal")).unwrap();
            }
            if shm {
                fs::write(sidecar(&db_copy, "-shm"), b"").unwrap();
            }
            let before = names(&copy);
            assert!(immutable(&db_copy), "wal {wal}, shm {shm}");
            assert_eq!(count(&db_copy), Some(1), "wal {wal}, shm {shm}");
            assert_eq!(names(&copy), before, "no -wal or -shm appeared (wal {wal}, shm {shm})");
        }

        // Closed by the tool: the log is gone and everything is in the main file.
        drop(writer);
        assert_eq!(names(&live), ["w.db"]);
        assert_eq!(count(&db), Some(2));
        assert_eq!(names(&live), ["w.db"]);
        fs::remove_dir_all(&dir).unwrap();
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
        let before = names(&dir);
        assert!(open(&db.canonicalize().unwrap()).is_some(), "the long form of a Windows path");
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
        assert_eq!(names(&dir), before, "no journal, -wal or -shm appeared");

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
        fs::write(dir.join("text.db"), "not a database, though long enough for a header").unwrap();
        assert_eq!(journal(&dir.join("text.db")), None);
        assert!(open(&dir.join("text.db")).is_none());
        fs::write(dir.join("empty.db"), "").unwrap();
        assert_eq!(journal(&dir.join("empty.db")), None);
        assert!(open(&dir.join("empty.db")).is_some_and(|connection| columns(&connection, "sessions").is_empty()));
        fs::remove_dir_all(&dir).unwrap();
    }
}
