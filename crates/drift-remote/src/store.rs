//! What Remote Access keeps in the engine's database, in the tables 2.6 made, so devices linked to it stay linked.

use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::Serialize;

const DEVICE_TABLE: &str = "CREATE TABLE IF NOT EXISTS remote_device(
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    method TEXT NOT NULL CHECK(method IN ('link', 'password', 'app')),
    created_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL
) STRICT;";

/// A browser or app signed in to Remote Access. Only the SHA-256 of its session token is stored.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDevice {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub token_hash: String,
    pub method: String,
    pub created_at: i64,
    pub last_seen_at: i64,
}

/// A table made before the Drift app existed refuses the devices it links; it gets the wider check.
fn allow_app_devices(database: &Connection) -> rusqlite::Result<()> {
    let made: String = database.query_row(
        "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'remote_device'",
        [],
        |row| row.get(0),
    )?;
    if made.contains("'app'") {
        return Ok(());
    }

    database.execute_batch(&format!(
        "BEGIN;
        ALTER TABLE remote_device RENAME TO remote_device_old;
        {DEVICE_TABLE}
        INSERT INTO remote_device SELECT id, name, token_hash, method, created_at, last_seen_at FROM remote_device_old;
        DROP TABLE remote_device_old;
        COMMIT;"
    ))
}

pub(crate) struct Store(Arc<drift_engine::store::Store>);

impl Store {
    pub(crate) fn new(database: Arc<drift_engine::store::Store>) -> rusqlite::Result<Self> {
        database.lock().execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS app_setting(
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            ) STRICT;
            CREATE TABLE IF NOT EXISTS remote_access(
                id INTEGER PRIMARY KEY CHECK(id = 1),
                enabled INTEGER NOT NULL CHECK(enabled IN (0, 1)),
                token TEXT NOT NULL
            ) STRICT;
            {DEVICE_TABLE}"
        ))?;
        allow_app_devices(&database.lock())?;

        Ok(Self(database))
    }

    pub(crate) fn enabled(&self) -> rusqlite::Result<bool> {
        let enabled = self
            .0
            .lock()
            .query_row("SELECT enabled FROM remote_access WHERE id = 1", [], |row| {
                row.get::<_, i64>(0)
            })
            .optional()?;

        Ok(enabled == Some(1))
    }

    /// `token` is a retired column that has no default.
    pub(crate) fn save_enabled(&self, enabled: bool) -> rusqlite::Result<()> {
        self.0.lock().execute(
            "INSERT INTO remote_access(id, enabled, token) VALUES(1, ?1, '')
             ON CONFLICT(id) DO UPDATE SET enabled = ?1",
            [i64::from(enabled)],
        )?;

        Ok(())
    }

    pub(crate) fn app_setting(&self, key: &str) -> rusqlite::Result<Option<String>> {
        self.0
            .lock()
            .query_row("SELECT value FROM app_setting WHERE key = ?1", [key], |row| row.get(0))
            .optional()
    }

    pub(crate) fn save_app_setting(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.0.lock().execute(
            "INSERT INTO app_setting(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;

        Ok(())
    }

    pub(crate) fn delete_app_setting(&self, key: &str) -> rusqlite::Result<()> {
        self.0.lock().execute("DELETE FROM app_setting WHERE key = ?1", [key])?;

        Ok(())
    }

    pub(crate) fn remote_devices(&self) -> rusqlite::Result<Vec<RemoteDevice>> {
        let connection = self.0.lock();
        let mut statement = connection.prepare_cached(
            "SELECT id, name, token_hash, method, created_at, last_seen_at
             FROM remote_device ORDER BY created_at",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(RemoteDevice {
                id: row.get(0)?,
                name: row.get(1)?,
                token_hash: row.get(2)?,
                method: row.get(3)?,
                created_at: row.get(4)?,
                last_seen_at: row.get(5)?,
            })
        })?;

        rows.collect()
    }

    pub(crate) fn insert_remote_device(&self, device: &RemoteDevice) -> rusqlite::Result<()> {
        self.0.lock().execute(
            "INSERT INTO remote_device(id, name, token_hash, method, created_at, last_seen_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                device.id,
                device.name,
                device.token_hash,
                device.method,
                device.created_at,
                device.last_seen_at
            ],
        )?;

        Ok(())
    }

    pub(crate) fn touch_remote_device(&self, id: &str, at: i64) -> rusqlite::Result<()> {
        self.0.lock().execute(
            "UPDATE remote_device SET last_seen_at = ?2 WHERE id = ?1",
            params![id, at],
        )?;

        Ok(())
    }

    /// Deletes one device, every device when id is None, or every device signed in with method.
    pub(crate) fn delete_remote_devices(&self, id: Option<&str>, method: Option<&str>) -> rusqlite::Result<()> {
        self.0.lock().execute(
            "DELETE FROM remote_device WHERE (?1 IS NULL OR id = ?1) AND (?2 IS NULL OR method = ?2)",
            params![id, method],
        )?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_from_before_the_app_keeps_its_devices_and_takes_the_apps() {
        let database = Arc::new(drift_engine::store::open_in_memory().unwrap());
        let old = DEVICE_TABLE.replace(", 'app'", "");
        database.lock().execute_batch(&old).unwrap();
        let device = |id: &str, method: &str| RemoteDevice {
            id: id.into(),
            name: id.into(),
            token_hash: id.into(),
            method: method.into(),
            created_at: 1,
            last_seen_at: 1,
        };
        database
            .lock()
            .execute(
                "INSERT INTO remote_device VALUES('old', 'old', 'old', 'link', 1, 1)",
                [],
            )
            .unwrap();

        let store = Store::new(database).unwrap();
        store.insert_remote_device(&device("new", "app")).unwrap();
        assert_eq!(
            store.remote_devices().unwrap(),
            [device("old", "link"), device("new", "app")]
        );
    }
}
