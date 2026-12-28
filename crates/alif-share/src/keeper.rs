//! The storage of the keeper on the leader's computer: a table in the leader's own book, so that it is copied and
//! kept with it.

use alif_team::Store;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub struct Keeper {
    db: Connection,
}

impl Keeper {
    pub fn open(book: &Path) -> Result<Self> {
        let db = Connection::open(book)?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS room (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID")?;
        Ok(Self { db })
    }

    pub fn begin(&self) -> Result<()> {
        Ok(self.db.execute_batch("BEGIN IMMEDIATE")?)
    }

    pub fn end(&self, keep: bool) -> Result<()> {
        Ok(self.db.execute_batch(if keep { "COMMIT" } else { "ROLLBACK" })?)
    }

    /// Forgets the team that was here.
    pub fn clear(book: &Path) -> Result<()> {
        let keeper = Self::open(book)?;
        keeper.db.execute_batch("DROP TABLE room")?;
        Ok(())
    }
}

impl Store for Keeper {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        let mut q = self.db.prepare_cached("SELECT value FROM room WHERE key = ?1").map_err(|e| e.to_string())?;
        q.query_row([key], |r| r.get(0)).optional().map_err(|e| e.to_string())
    }

    fn put(&mut self, key: &str, value: &str) -> Result<(), String> {
        let query = "INSERT INTO room VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value";
        let mut q = self.db.prepare_cached(query).map_err(|e| e.to_string())?;
        q.execute(params![key, value]).map(drop).map_err(|e| e.to_string())
    }

    fn list(&self, start: &str) -> Result<Vec<String>, String> {
        let list = || -> rusqlite::Result<Vec<String>> {
            let query = "SELECT value FROM room WHERE key >= ?1 AND key < ?1 || char(1114111) ORDER BY key";
            self.db.prepare_cached(query)?.query_map([start], |r| r.get(0))?.collect()
        };
        list().map_err(|e| e.to_string())
    }
}
