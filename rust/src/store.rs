use std::path::Path;
use std::time::Duration;

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Params};

use crate::Error;

// The statements are the Go engine's, byte for byte: SQLite keeps their text in the file.
const SCHEMA: [&str; 15] = [
    "PRAGMA journal_mode=WAL",
    "PRAGMA synchronous=FULL",
    "PRAGMA foreign_keys=ON",
    "CREATE TABLE IF NOT EXISTS definitions(name TEXT,version INTEGER,spec TEXT NOT NULL,PRIMARY KEY(name,version))",
    "CREATE TABLE IF NOT EXISTS runs(id TEXT PRIMARY KEY,name TEXT,version INTEGER,queue TEXT,state TEXT,step INTEGER DEFAULT 0,attempt INTEGER DEFAULT 0,due INTEGER DEFAULT 0,token TEXT DEFAULT '',value TEXT,FOREIGN KEY(name,version) REFERENCES definitions)",
    "CREATE TABLE IF NOT EXISTS start_requests(run TEXT PRIMARY KEY REFERENCES runs, digest TEXT NOT NULL)",
    "CREATE INDEX IF NOT EXISTS runnable_due ON runs(queue,due,id) WHERE state IN ('ready','timer','leased','pending','join_ready')",
    "CREATE INDEX IF NOT EXISTS by_state ON runs(state,id)",
    "DROP INDEX IF EXISTS ready",
    "CREATE TABLE IF NOT EXISTS events(seq INTEGER PRIMARY KEY,run TEXT REFERENCES runs,at INTEGER,kind TEXT,step INTEGER,data TEXT)",
    "CREATE INDEX IF NOT EXISTS timeline ON events(run,seq)",
    "CREATE TABLE IF NOT EXISTS attrs(run TEXT REFERENCES runs,k TEXT,v TEXT,PRIMARY KEY(run,k))",
    "CREATE INDEX IF NOT EXISTS lookup ON attrs(k,v,run)",
    "CREATE TABLE IF NOT EXISTS signals(run TEXT REFERENCES runs,id TEXT,name TEXT,value TEXT,used INTEGER DEFAULT 0,PRIMARY KEY(run,id))",
    "CREATE INDEX IF NOT EXISTS inbox ON signals(run,name,used)",
];
const CHILDREN: &str = "CREATE TABLE IF NOT EXISTS children(parent TEXT REFERENCES runs, step INTEGER, pos INTEGER, child TEXT UNIQUE REFERENCES runs, PRIMARY KEY(parent,step,pos))";

/// One connection to a workflow database. A `Store` is not shared between threads.
pub struct Store {
    db: Connection,
}

/// A row as the Go engine reads it: every column as bytes, NULL as empty.
pub(crate) type Row = Vec<Vec<u8>>;

pub(crate) fn text(column: &[u8]) -> String {
    String::from_utf8_lossy(column).into_owned()
}

pub(crate) fn number(column: &[u8]) -> i64 {
    text(column).parse().unwrap_or(0)
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Store, Error> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let store = Store {
            db: Connection::open_with_flags(path, flags)?,
        };
        store.db.busy_timeout(Duration::from_millis(5000))?;
        for statement in SCHEMA.iter().chain([&CHILDREN]) {
            store.query(statement, [])?;
        }
        Ok(store)
    }

    pub(crate) fn query(&self, sql: &str, params: impl Params) -> Result<Vec<Row>, Error> {
        let mut statement = self.db.prepare(sql)?;
        let columns = statement.column_count();
        let mut rows = statement.query(params)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let mut line = Vec::with_capacity(columns);
            for i in 0..columns {
                line.push(match row.get_ref(i)? {
                    ValueRef::Null => Vec::new(),
                    ValueRef::Integer(n) => n.to_string().into_bytes(),
                    ValueRef::Real(x) => x.to_string().into_bytes(),
                    ValueRef::Text(b) | ValueRef::Blob(b) => b.to_vec(),
                });
            }
            out.push(line);
        }
        Ok(out)
    }

    /// Runs `work` in one write transaction, which is rolled back unless it is committed.
    pub(crate) fn transaction<T>(&self, work: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        self.query("BEGIN IMMEDIATE", [])?;
        let result = work().and_then(|value| {
            self.query("COMMIT", [])?;
            Ok(value)
        });
        if result.is_err() {
            // The first error is the one to report.
            let _ = self.query("ROLLBACK", []);
        }
        result
    }
}
