use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

pub struct Db(Mutex<Connection>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub key: String,
    pub title: String,
    pub media: String,
    pub position: f64,
    pub duration: f64,
    pub completed: bool,
    pub updated_at: i64,
}

#[derive(Serialize)]
pub struct LibraryItem {
    pub id: String,
    pub status: String,
}

impl Db {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let mut conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA busy_timeout=3000;",
        )?;
        let tx = conn.transaction()?;
        let version = tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?;
        if version < 1 {
            tx.execute_batch(include_str!("../migrations/001_local.sql"))?;
        }
        tx.commit()?;
        Ok(Self(Mutex::new(conn)))
    }

    pub fn resume(&self, key: &str) -> rusqlite::Result<f64> {
        let db = self.0.lock().unwrap();
        db.query_row(
            "SELECT position FROM history WHERE key=?1 AND completed=0",
            [key],
            |row| row.get(0),
        )
        .optional()
        .map(|v| v.unwrap_or(0.0))
    }

    pub fn save(&self, item: &History) -> rusqlite::Result<()> {
        self.0.lock().unwrap().execute(
            "INSERT INTO history(key,title,media,position,duration,completed,updated_at) VALUES(?1,?2,?3,?4,?5,?6,unixepoch())
            ON CONFLICT(key) DO UPDATE SET title=excluded.title,media=excluded.media,position=excluded.position,
            duration=excluded.duration,completed=excluded.completed,updated_at=excluded.updated_at",
            params![item.key,item.title,item.media,item.position,item.duration,item.completed],
        )?;
        Ok(())
    }

    pub fn history(&self) -> rusqlite::Result<Vec<History>> {
        let db = self.0.lock().unwrap();
        let mut st = db.prepare("SELECT key,title,media,position,duration,completed,updated_at FROM history ORDER BY updated_at DESC LIMIT 200")?;
        let rows = st.query_map([], |r| {
            Ok(History {
                key: r.get(0)?,
                title: r.get(1)?,
                media: r.get(2)?,
                position: r.get(3)?,
                duration: r.get(4)?,
                completed: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        rows.collect()
    }

    pub fn forget(&self, key: String) -> rusqlite::Result<()> {
        self.0
            .lock()
            .unwrap()
            .execute("DELETE FROM history WHERE key=?1", [key])?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> rusqlite::Result<Option<String>> {
        self.0
            .lock()
            .unwrap()
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |row| {
                row.get(0)
            })
            .optional()
    }

    pub fn set(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.0.lock().unwrap().execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [key,value])?;
        Ok(())
    }

    pub fn library(&self) -> rusqlite::Result<Vec<LibraryItem>> {
        let db = self.0.lock().unwrap();
        let mut st = db.prepare("SELECT id,status FROM library ORDER BY added_at DESC")?;
        let rows = st.query_map([], |r| {
            Ok(LibraryItem {
                id: r.get(0)?,
                status: r.get(1)?,
            })
        })?;
        rows.collect()
    }

    pub fn set_library(&self, id: String, status: Option<String>) -> rusqlite::Result<()> {
        let db = self.0.lock().unwrap();
        if let Some(status) = status {
            db.execute("INSERT INTO library(id,status) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET status=excluded.status", params![id,status])?;
        } else {
            db.execute("DELETE FROM library WHERE id=?1", [id])?;
        }
        Ok(())
    }

    pub fn cached(&self, server: &str) -> rusqlite::Result<Option<(String, String)>> {
        self.0
            .lock()
            .unwrap()
            .query_row(
                "SELECT etag,body FROM catalog_cache WHERE server=?1",
                [server],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
    }

    pub fn cache(&self, server: &str, etag: &str, body: &str) -> rusqlite::Result<()> {
        self.0.lock().unwrap().execute("INSERT INTO catalog_cache(server,etag,body) VALUES(?1,?2,?3) ON CONFLICT(server) DO UPDATE SET etag=excluded.etag,body=excluded.body", [server,etag,body])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_progress_library_integrity() {
        let path =
            std::env::temp_dir().join(format!("engawa-test-{}.sqlite3", uuid::Uuid::new_v4()));
        let db = Db::open(&path).unwrap();
        let mut item = History {
            key: "ep-1".into(),
            title: "Test".into(),
            media: "file".into(),
            position: 42.0,
            duration: 120.0,
            completed: false,
            updated_at: 0,
        };
        db.save(&item).unwrap();
        db.set_library("a".into(), Some("planned".into())).unwrap();
        assert!(db.set_library("b".into(), Some("invalid".into())).is_err());
        drop(db);
        let db = Db::open(&path).unwrap();
        assert_eq!(db.resume("ep-1").unwrap(), 42.0);
        assert_eq!(db.history().unwrap().len(), 1);
        assert_eq!(db.library().unwrap()[0].status, "planned");
        item.completed = true;
        db.save(&item).unwrap();
        assert_eq!(db.resume("ep-1").unwrap(), 0.0);
        let ok: String =
            db.0.lock()
                .unwrap()
                .query_row("PRAGMA integrity_check", [], |r| r.get(0))
                .unwrap();
        assert_eq!(ok, "ok");
        drop(db);
        std::fs::remove_file(path).unwrap();
    }
}
