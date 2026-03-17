
use rusqlite::{Connection, params};
use std::sync::Arc;
use tokio::sync::Mutex;



/// Thread-safe handle to the SQLite database.
#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

impl Db {
    pub fn open(path: &str) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS aliases (
                user_id  TEXT NOT NULL,
                name     TEXT NOT NULL,
                PRIMARY KEY (user_id, name)
            );
            CREATE TABLE IF NOT EXISTS active_alias (
                user_id TEXT PRIMARY KEY,
                name    TEXT         -- NULL means 'no alias active'
            );",
        )?;
        Ok(Self(Arc::new(Mutex::new(conn))))
    }

    pub async fn register_alias(&self, user_id: &str, name: &str) -> anyhow::Result<()> {
        let conn = self.0.lock().await;
        conn.execute(
            "INSERT OR IGNORE INTO aliases (user_id, name) VALUES (?1, ?2)",
            params![user_id, name],
        )?;
        Ok(())
    }

    pub async fn delete_alias(&self, user_id: &str, name: &str) -> anyhow::Result<bool> {
        let conn = self.0.lock().await;
        let rows = conn.execute(
            "DELETE FROM aliases WHERE user_id = ?1 AND name = ?2",
            params![user_id, name],
        )?;
        // If the deleted alias was active, clear it
        if rows > 0 {
            conn.execute(
                "UPDATE active_alias SET name = NULL WHERE user_id = ?1 AND name = ?2",
                params![user_id, name],
            )?;
        }
        Ok(rows > 0)
    }

    pub async fn list_aliases(&self, user_id: &str) -> anyhow::Result<Vec<String>> {
        let conn = self.0.lock().await;
        let mut stmt = conn.prepare(
            "SELECT name FROM aliases WHERE user_id = ?1 ORDER BY name",
        )?;
        let names = stmt
            .query_map(params![user_id], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        Ok(names)
    }

    /// Returns `true` if the alias exists for the user.
    pub async fn alias_exists(&self, user_id: &str, name: &str) -> anyhow::Result<bool> {
        let conn = self.0.lock().await;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM aliases WHERE user_id = ?1 AND name = ?2",
            params![user_id, name],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    /// Set active alias (`None` clears it).
    pub async fn set_active_alias(&self, user_id: &str, name: Option<&str>) -> anyhow::Result<()> {
        let conn = self.0.lock().await;
        conn.execute(
            "INSERT INTO active_alias (user_id, name) VALUES (?1, ?2)
             ON CONFLICT(user_id) DO UPDATE SET name = excluded.name",
            params![user_id, name],
        )?;
        Ok(())
    }

    /// Returns the active alias name, or `None` if the user has none set.
    pub async fn get_active_alias(&self, user_id: &str) -> anyhow::Result<Option<String>> {
        let conn = self.0.lock().await;
        let result = conn.query_row(
            "SELECT name FROM active_alias WHERE user_id = ?1",
            params![user_id],
            |row| row.get::<_, Option<String>>(0),
        );
        match result {
            Ok(name) => Ok(name),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}
