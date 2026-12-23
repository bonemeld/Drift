//! How much of the database each kind of content takes, and giving its free pages back to the disk.

use rusqlite::Connection;

/// Rows read in each stretch of a table, and how many stretches are spread across it.
const STRETCH_ROWS: i64 = 200;
const STRETCHES: i64 = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Threads {
    pub total: i64,
    /// Spawned by tasks, so not in the sidebar.
    pub subagent: i64,
    pub archived: i64,
}

/// Bytes of messages and images, estimated from a sample so a large database answers at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Usage {
    pub messages: i64,
    pub images: i64,
    /// Pages already free in the file, reused before it grows.
    pub free: i64,
    pub threads: Threads,
}

fn scalar(connection: &Connection, sql: &str) -> rusqlite::Result<i64> {
    let value = connection.query_row(sql, [], |row| row.get::<_, Option<i64>>(0))?;
    Ok(value.unwrap_or(0))
}

/// A table's rows times the mean size of `column` in stretches spread across it.
fn estimated(connection: &Connection, table: &str, column: &str) -> rusqlite::Result<i64> {
    let last = scalar(connection, &format!("SELECT MAX(rowid) FROM {table}"))?;
    let stride = (last / STRETCHES).max(1);
    let sql = format!(
        "SELECT COALESCE(SUM(LENGTH(CAST({column} AS BLOB))), 0), COUNT(*)
         FROM (SELECT {column} FROM {table} WHERE rowid >= ?1 LIMIT ?2)"
    );
    let mut stretch = connection.prepare(&sql)?;
    let (mut bytes, mut rows) = (0i64, 0i64);
    for at in 0..STRETCHES {
        let read = |row: &rusqlite::Row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?));
        let (held, counted) = stretch.query_row((at * stride, STRETCH_ROWS), read)?;
        bytes += held;
        rows += counted;
    }
    let count = scalar(connection, &format!("SELECT COUNT(*) FROM {table}"))?;
    Ok(match rows {
        0 => 0,
        rows => (count as f64 * bytes as f64 / rows as f64) as i64,
    })
}

impl super::Store {
    pub fn usage(&self) -> rusqlite::Result<Usage> {
        let connection = self.read();
        let count = |wanted: &str| scalar(&connection, &format!("SELECT COUNT(*) FROM session WHERE {wanted}"));
        Ok(Usage {
            messages: estimated(&connection, "part", "json")?,
            images: estimated(&connection, "blob", "data")?,
            free: scalar(&connection, "PRAGMA freelist_count")? * scalar(&connection, "PRAGMA page_size")?,
            threads: Threads {
                total: count("1")?,
                subagent: count("visibility = 'hidden'")?,
                archived: count("archived_at IS NOT NULL")?,
            },
        })
    }

    /// Rewrites the file without its free pages. Everything that writes waits for it.
    pub fn compact(&self) -> rusqlite::Result<()> {
        let connection = self.lock();
        connection.execute_batch("VACUUM")?;
        // The log now holds the whole file again; one still being read only shrinks later.
        let _ = connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use drift_types::session::{Part, Role, Visibility};

    use crate::NewSession;

    #[test]
    fn content_is_sized_threads_are_counted_and_compacting_leaves_no_free_pages() {
        let dir = drift_base::platform::temp::test_run().join(format!("store-usage-{}", drift_base::random_hex(4)));
        let store = crate::open(&dir).unwrap();
        let empty = store.usage().unwrap();
        assert_eq!((empty.messages, empty.images, empty.threads.total), (0, 0, 0));

        let new = |visibility, parent_id| NewSession {
            workspace_id: "w",
            parent_id,
            visibility,
            title: "",
            agent: "build",
            model: None,
        };
        let parent = store.create_session(new(Visibility::Sibling, None)).unwrap();
        store
            .create_session(new(Visibility::Hidden, Some(&parent.id)))
            .unwrap();
        let archived = store.create_session(new(Visibility::Sibling, None)).unwrap();
        store.set_session_archived(&archived.id, true).unwrap();
        let message = store.create_message(&parent.id, Role::User, None).unwrap();
        let text = "x".repeat(400_000);
        store.add_part(&message.id, &parent.id, Part::Text { text }).unwrap();

        let usage = store.usage().unwrap();
        assert!((400_000..401_000).contains(&usage.messages), "{}", usage.messages);
        let threads = usage.threads;
        assert_eq!((threads.total, threads.subagent, threads.archived), (3, 1, 1));

        store.lock().execute("DELETE FROM part", []).unwrap();
        assert!(store.usage().unwrap().free > 0);
        store.compact().unwrap();
        assert_eq!(store.usage().unwrap().free, 0);
    }
}
