//! The index search reads: every run of three characters in what conversations say. It holds no text of its own, only
//! which parts have which runs, so a match is checked against the part. Only finished messages are in it, added a few
//! at a time.
//!
//! It is made beside the numbered schema rather than in it, as nothing but search needs it: an older Drift on the
//! same data ignores it, and what that one adds is indexed here later.

use rusqlite::{Connection, OptionalExtension};

use super::Store;
use super::sessions::transaction;

/// Messages read and indexed at once.
const BATCH: usize = 200;

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS spoken(
        id INTEGER PRIMARY KEY,
        part_id TEXT NOT NULL UNIQUE,
        session_id TEXT NOT NULL
    ) STRICT;
    CREATE TABLE IF NOT EXISTS spoken_upto(
        session_id TEXT PRIMARY KEY REFERENCES session(id) ON DELETE CASCADE,
        message_id TEXT NOT NULL
    ) STRICT, WITHOUT ROWID;
    CREATE VIRTUAL TABLE IF NOT EXISTS spoken_runs USING fts5(
        text, content = '', contentless_delete = 1, detail = none, tokenize = 'trigram'
    );
    CREATE TRIGGER IF NOT EXISTS spoken_gone AFTER DELETE ON part BEGIN
        DELETE FROM spoken_runs WHERE rowid = (SELECT id FROM spoken WHERE part_id = old.id);
        DELETE FROM spoken WHERE part_id = old.id;
    END;";

pub(super) fn prepare(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)
}

/// The query for parts with every run of three characters `needle` has; none when it is shorter than one.
pub(super) fn runs(needle: &str) -> Option<String> {
    let characters: Vec<char> = needle.chars().collect();
    let mut runs: Vec<String> = characters
        .windows(3)
        .map(|run| format!("\"{}\"", run.iter().collect::<String>().replace('"', "\"\"")))
        .collect();
    runs.sort();
    runs.dedup();
    (!runs.is_empty()).then(|| runs.join(" AND "))
}

/// The conversation to index next, the one that changed last, and the message it is indexed up to. One whose next
/// message is still being written waits for it.
fn behind(conn: &Connection) -> rusqlite::Result<Option<(String, String)>> {
    conn.prepare_cached(
        "SELECT session.id, COALESCE(spoken_upto.message_id, '') AS upto
         FROM session LEFT JOIN spoken_upto ON spoken_upto.session_id = session.id
         WHERE session.visibility = 'sibling'
           AND (SELECT status FROM message
                WHERE message.session_id = session.id AND message.id > COALESCE(spoken_upto.message_id, '')
                ORDER BY message.id LIMIT 1) <> 'streaming'
         ORDER BY session.updated_at DESC LIMIT 1",
    )?
    .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))
    .optional()
}

/// The finished messages of `session` after `upto`, oldest first, up to one still being written.
fn whole(conn: &Connection, session: &str, upto: &str) -> rusqlite::Result<Vec<String>> {
    let mut messages = Vec::new();
    let mut statement = conn.prepare_cached(
        "SELECT id, status FROM message WHERE session_id = ?1 AND id > ?2 ORDER BY id LIMIT ?3",
    )?;
    let mut rows = statement.query((session, upto, BATCH))?;
    while let Some(row) = rows.next()? {
        if row.get_ref(1)?.as_str()? == "streaming" {
            break;
        }
        messages.push(row.get(0)?);
    }
    Ok(messages)
}

/// What `messages` say, by part.
fn said(conn: &Connection, messages: &[String]) -> rusqlite::Result<Vec<(String, String)>> {
    let mut parts = conn.prepare_cached("SELECT id, json FROM part WHERE message_id = ?1 ORDER BY id")?;
    let mut said = Vec::new();
    for message in messages {
        let mut rows = parts.query([message])?;
        while let Some(row) = rows.next()? {
            if let Some(text) = super::search::part_text(row.get_ref(1)?.as_str()?) {
                said.push((row.get(0)?, text));
            }
        }
    }
    Ok(said)
}

impl Store {
    /// Indexes the next few messages of the conversation that changed last; false when all are.
    pub fn index_spoken(&self) -> rusqlite::Result<bool> {
        let (session, last, said) = {
            let conn = self.read();
            let Some((session, upto)) = behind(&conn)? else {
                return Ok(false);
            };
            let messages = whole(&conn, &session, &upto)?;
            let said = said(&conn, &messages)?;
            let Some(last) = messages.into_iter().last() else {
                return Ok(false);
            };
            (session, last, said)
        };
        transaction(&self.lock(), |conn| {
            // A conversation or a part deleted since it was read is left out, as its delete has already been and gone.
            let mut add = conn.prepare_cached(
                "INSERT OR IGNORE INTO spoken(part_id, session_id) SELECT id, session_id FROM part WHERE id = ?1",
            )?;
            let mut index = conn.prepare_cached("INSERT INTO spoken_runs(rowid, text) VALUES(?1, ?2)")?;
            for (part, text) in &said {
                if add.execute([part])? > 0 {
                    index.execute((conn.last_insert_rowid(), text))?;
                }
            }
            conn.prepare_cached(
                "INSERT INTO spoken_upto(session_id, message_id) SELECT id, ?2 FROM session WHERE id = ?1
                 ON CONFLICT(session_id) DO UPDATE SET message_id = ?2",
            )?
            .execute((&session, &last))?;
            Ok(())
        })?;
        Ok(true)
    }
}
