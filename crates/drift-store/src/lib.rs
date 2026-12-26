//! One SQLite database, one writer, and readers beside it. Schema changes are numbered migrations.

mod admission;
mod blobs;
mod connections;
mod import;
mod instructions;
mod mcp;
mod messages;
pub use messages::Summarised;
mod migrations;
mod parts;
mod processes;
mod queued;
mod reads;
mod search;
mod sessions;
mod settings;
mod spoken;
mod staged;
pub(crate) mod tasks;
mod todos;
mod tree;
mod turn_claims;
mod usage;

pub use admission::{Admission, Admit, Admitted, Handover, Pick};
pub use connections::blocking;
pub use import::ImportCheckpoints;
pub use instructions::{Instruction, Value as InstructionValue};
pub use mcp::{Given, Renamed};
pub use parts::EditCall;
pub use processes::RunningProcess;
pub use queued::QueuedPrompt;
pub use search::SearchHit;
pub use sessions::{NewSession, Purge, SessionFilter};
pub use staged::StagedReplacement;
pub use tasks::{Launch, NewTask};
pub use turn_claims::TurnClaim;

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use connections::Readers;

pub use drift_types::workspace::{RemovedWorkspace, Workspace};
use rusqlite::{Connection, OptionalExtension};

const DATABASE_FILE: &str = "drift.db";
/// Memory-map the database so hot reads skip the syscall per page.
const MMAP_SIZE_BYTES: i64 = 134_217_728;
/// How long a write waits on another connection before failing.
const BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const WORKSPACE_COLUMNS: &str = "id, path, name, icon, last_used";
/// The setting holding the workspaces' ids in the order the user put them in.
const WORKSPACE_ORDER: &str = "workspace_order";

pub struct Store {
    conn: Mutex<Connection>,
    readers: Readers,
    /// Open text and reasoning parts for transcript reads between disk checkpoints.
    streaming: Mutex<std::collections::HashMap<String, drift_types::session::PartRow>>,
}

impl Store {
    fn new(conn: Connection, readers: Readers) -> Self {
        Self {
            conn: Mutex::new(conn),
            readers,
            streaming: Mutex::default(),
        }
    }
}

pub fn open(dir: &Path) -> rusqlite::Result<Store> {
    std::fs::create_dir_all(dir).ok();
    open_file(&dir.join(DATABASE_FILE))
}

/// A store that lives in memory and goes with the process: no readers, so every read is on the writer.
pub fn open_in_memory() -> rusqlite::Result<Store> {
    let conn = Connection::open_in_memory()?;
    conn.pragma_update(None, "foreign_keys", true)?;
    migrations::apply(&conn)?;
    spoken::prepare(&conn)?;

    Ok(Store::new(conn, Readers::none()))
}

pub fn open_file(file: &Path) -> rusqlite::Result<Store> {
    let conn = Connection::open(file)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "mmap_size", MMAP_SIZE_BYTES)?;
    migrations::apply(&conn)?;
    spoken::prepare(&conn)?;
    let readers = Readers::open(file)?;

    Ok(Store::new(conn, readers))
}

impl Store {
    /// The writer. Hold the guard for the whole unit of work and no longer.
    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        connections::acquire(&self.conn)
    }

    /// A reader, for work that only reads: it sees every committed write and never waits on the writer.
    /// An in-memory store has no readers and reads on the writer.
    pub fn read(&self) -> MutexGuard<'_, Connection> {
        self.readers.take().unwrap_or_else(|| self.lock())
    }

    pub fn workspace(&self, id: &str) -> rusqlite::Result<Option<Workspace>> {
        self.read()
            .prepare_cached(&format!("SELECT {WORKSPACE_COLUMNS} FROM workspace WHERE id = ?1"))?
            .query_row([id], map_workspace)
            .optional()
    }

    /// The sidebar's workspaces in the order the user put them in; those it does not name come first, last used first.
    pub fn workspaces(&self) -> rusqlite::Result<Vec<Workspace>> {
        let order: Vec<String> = self.setting(WORKSPACE_ORDER)?.unwrap_or_default();
        let conn = self.read();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {WORKSPACE_COLUMNS} FROM workspace WHERE removed_at IS NULL ORDER BY last_used DESC"
        ))?;
        let mut listed = stmt
            .query_map([], map_workspace)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        listed.sort_by_key(|workspace| order.iter().position(|id| *id == workspace.id).map_or(0, |at| at + 1));

        Ok(listed)
    }

    pub fn order_workspaces(&self, order: &[String]) -> rusqlite::Result<()> {
        self.set_setting(WORKSPACE_ORDER, &order)
    }

    /// Workspaces taken off the sidebar and not yet purged, most recently removed first.
    pub fn removed_workspaces(&self) -> rusqlite::Result<Vec<RemovedWorkspace>> {
        let conn = self.read();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {WORKSPACE_COLUMNS}, removed_at FROM workspace WHERE removed_at IS NOT NULL ORDER BY removed_at DESC"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(RemovedWorkspace {
                workspace: map_workspace(row)?,
                removed_at: row.get(5)?,
            })
        })?;

        rows.collect()
    }

    /// Adds a directory, or restores and touches the row that already holds it.
    pub fn add_workspace(&self, path: &str, name: &str, icon: &str) -> rusqlite::Result<Workspace> {
        let conn = self.lock();
        let existing = conn
            .prepare_cached(
                "SELECT id, path FROM workspace
                 WHERE LOWER(REPLACE(path, '\\', '/')) = LOWER(REPLACE(?1, '\\', '/'))
                 ORDER BY (removed_at IS NULL) DESC, last_used DESC",
            )?
            .query_map([path], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .find(|(_, kept)| same_folder(kept, path))
            .map(|(id, _)| id);

        let id = match existing {
            Some(id) => {
                conn.prepare_cached("UPDATE workspace SET removed_at = NULL, last_used = ?2 WHERE id = ?1")?
                    .execute((&id, now()))?;
                id
            }
            None => {
                let id = new_id();
                conn.prepare_cached(
                    "INSERT INTO workspace(id, path, name, icon, last_used) VALUES(?1, ?2, ?3, ?4, ?5)",
                )?
                .execute((&id, path, name, icon, now()))?;
                id
            }
        };

        let workspace = conn
            .prepare_cached(&format!("SELECT {WORKSPACE_COLUMNS} FROM workspace WHERE id = ?1"))?
            .query_row([&id], map_workspace)?;

        Ok(workspace)
    }
}

/// A workspace's new name, icon or folder; what is left out stays.
#[derive(Default)]
pub struct WorkspaceEdit<'a> {
    pub path: Option<&'a str>,
    pub name: Option<&'a str>,
    pub icon: Option<&'a str>,
}

impl Store {
    /// Renames, re-icons or re-points a workspace; pointing it at a folder another row holds takes that row's
    /// conversations and drops the row. `None` when there is no such workspace.
    pub fn edit_workspace(&self, id: &str, edit: WorkspaceEdit) -> rusqlite::Result<Option<Workspace>> {
        sessions::transaction(&self.lock(), |conn| {
            let Some(mut workspace) = conn
                .prepare_cached(&format!("SELECT {WORKSPACE_COLUMNS} FROM workspace WHERE id = ?1"))?
                .query_row([id], map_workspace)
                .optional()?
            else {
                return Ok(None);
            };
            if let Some(path) = edit.path {
                let clashes = conn
                    .prepare_cached(
                        "SELECT id, path FROM workspace
                         WHERE id <> ?1 AND LOWER(REPLACE(path, '\\', '/')) = LOWER(REPLACE(?2, '\\', '/'))",
                    )?
                    .query_map((id, path), |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                for (clash, _) in clashes.iter().filter(|(_, kept)| same_folder(kept, path)) {
                    conn.execute(
                        "UPDATE session SET workspace_id = ?2 WHERE workspace_id = ?1",
                        (clash, id),
                    )?;
                    conn.execute("DELETE FROM workspace WHERE id = ?1", [clash])?;
                }
                workspace.path = path.into();
            }
            if let Some(name) = edit.name {
                workspace.name = name.into();
            }
            if let Some(icon) = edit.icon {
                workspace.icon = icon.into();
            }
            conn.prepare_cached("UPDATE workspace SET path = ?2, name = ?3, icon = ?4 WHERE id = ?1")?
                .execute((id, &workspace.path, &workspace.name, &workspace.icon))?;
            Ok(Some(workspace))
        })
    }

    /// Takes a workspace off the sidebar; its conversations stay until the purge seven days on, and adding its
    /// folder again brings it back. `false` when there is no such workspace.
    pub fn remove_workspace(&self, id: &str) -> rusqlite::Result<bool> {
        let removed = self
            .lock()
            .prepare_cached("UPDATE workspace SET removed_at = ?2 WHERE id = ?1 AND removed_at IS NULL")?
            .execute((id, now()))?;
        Ok(removed > 0)
    }
}

/// Paths that differ only by case name one folder on Windows, elsewhere only when the disk says they are one folder.
fn same_folder(kept: &str, path: &str) -> bool {
    if cfg!(windows) || kept.replace('\\', "/") == path.replace('\\', "/") {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(a), Ok(b)) = (std::fs::metadata(kept), std::fs::metadata(path)) {
            return (a.dev(), a.ino()) == (b.dev(), b.ino());
        }
    }
    false
}

impl Store {
    /// Workspaces removed before `before` whose folder no listed workspace has.
    pub fn removed_before(&self, before: i64) -> rusqlite::Result<Vec<String>> {
        self.read()
            .prepare_cached(
                "SELECT id FROM workspace gone WHERE removed_at < ?1 AND NOT EXISTS (
                     SELECT 1 FROM workspace WHERE removed_at IS NULL
                     AND LOWER(REPLACE(path, '\\', '/')) = LOWER(REPLACE(gone.path, '\\', '/')))",
            )?
            .query_map([before], |row| row.get(0))?
            .collect()
    }

    /// Drops a removed workspace itself, once its conversations are gone.
    pub fn forget_workspace(&self, id: &str) -> rusqlite::Result<bool> {
        let dropped = self
            .lock()
            .prepare_cached("DELETE FROM workspace WHERE id = ?1 AND removed_at IS NOT NULL")?
            .execute([id])?;
        Ok(dropped > 0)
    }

    /// The workspace's conversations, archived and subagents included; `None` when it is not a removed workspace.
    pub fn removed_workspace_sessions(&self, id: &str) -> rusqlite::Result<Option<Vec<String>>> {
        let conn = self.read();
        let removed: Option<bool> = conn
            .prepare_cached("SELECT removed_at IS NOT NULL FROM workspace WHERE id = ?1")?
            .query_row([id], |row| row.get(0))
            .optional()?;
        if removed != Some(true) {
            return Ok(None);
        }

        let ids = conn
            .prepare_cached("SELECT id FROM session WHERE workspace_id = ?1")?
            .query_map([id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;

        Ok(Some(ids))
    }

    /// Deletes every conversation of a removed workspace in one write; `None`, deleting nothing, once it is in use again.
    pub fn purge_removed_workspace(&self, id: &str) -> rusqlite::Result<Option<usize>> {
        sessions::transaction(&self.lock(), |conn| {
            let removed: Option<bool> = conn
                .prepare_cached("SELECT removed_at IS NOT NULL FROM workspace WHERE id = ?1")?
                .query_row([id], |row| row.get(0))
                .optional()?;
            if removed != Some(true) {
                return Ok(None);
            }
            Ok(Some(
                conn.prepare_cached("DELETE FROM session WHERE workspace_id = ?1")?
                    .execute([id])?,
            ))
        })
    }
}

fn map_workspace(row: &rusqlite::Row) -> rusqlite::Result<Workspace> {
    Ok(Workspace {
        id: row.get(0)?,
        path: row.get(1)?,
        name: row.get(2)?,
        icon: row.get(3)?,
        last_used: row.get(4)?,
    })
}

fn now() -> i64 {
    drift_base::id::now_ms()
}

fn new_id() -> String {
    drift_base::random_hex(12)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn store() -> Store {
        open_in_memory().unwrap()
    }

    #[test]
    fn add_then_list() {
        let store = store();
        let added = store.add_workspace("C:/repo", "repo", "").unwrap();
        assert_eq!(added.path, "C:/repo");
        assert_eq!(added.id.len(), 24);
        assert_eq!(store.workspaces().unwrap(), vec![added]);
    }

    #[test]
    fn same_directory_with_different_casing_or_slashes_is_one_workspace() {
        let store = store();
        let first = store.add_workspace("C:/Repo", "repo", "").unwrap();
        let second = store.add_workspace("C:\\Repo", "other", "").unwrap();
        let cased = store.add_workspace("c:/repo", "cased", "").unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(
            first.id == cased.id,
            cfg!(windows),
            "casing folds on Windows, and elsewhere only for one folder on disk"
        );
    }

    #[test]
    fn editing_a_workspace_onto_another_folder_takes_its_conversations() {
        let store = store();
        let kept = store.add_workspace("C:/one", "one", "").unwrap();
        let other = store.add_workspace("C:/two", "two", "").unwrap();
        let session = store
            .create_session(sessions::NewSession {
                workspace_id: &other.id,
                parent_id: None,
                visibility: drift_types::session::Visibility::Sibling,
                title: "",
                agent: "build",
                model: None,
            })
            .unwrap();
        let edit = WorkspaceEdit {
            path: Some("C:\\two"),
            name: Some("renamed"),
            ..Default::default()
        };
        let edited = store.edit_workspace(&kept.id, edit).unwrap().unwrap();
        assert_eq!((edited.path.as_str(), edited.name.as_str()), ("C:\\two", "renamed"));
        assert_eq!(store.workspaces().unwrap(), vec![edited]);
        assert_eq!(store.session(&session.id).unwrap().unwrap().workspace_id, kept.id);
        assert!(
            store
                .edit_workspace("missing", WorkspaceEdit::default())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn workspaces_keep_the_users_order_with_new_ones_above() {
        let store = store();
        let add = |name: &str| store.add_workspace(&format!("C:/{name}"), name, "").unwrap().id;
        let (a, b, c) = (add("a"), add("b"), add("c"));
        store.order_workspaces(&[c.clone(), a.clone(), b.clone()]).unwrap();
        let new = add("new");
        store.add_workspace("C:/b", "b", "").unwrap();
        let listed: Vec<String> = store.workspaces().unwrap().into_iter().map(|one| one.id).collect();
        assert_eq!(listed, [new, c, a, b], "using one again does not move it");
    }

    #[test]
    fn a_removed_workspace_leaves_the_list_and_comes_back_when_added_again() {
        let store = store();
        let added = store.add_workspace("C:/repo", "repo", "").unwrap();
        assert!(store.remove_workspace(&added.id).unwrap());
        assert!(!store.remove_workspace(&added.id).unwrap(), "already removed");
        assert!(store.workspaces().unwrap().is_empty());
        let removed = store.removed_workspaces().unwrap();
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].workspace, added);
        assert!(removed[0].removed_at > 0);
        assert_eq!(store.add_workspace("C:/repo", "again", "").unwrap().id, added.id);
        assert!(store.removed_workspaces().unwrap().is_empty());
    }

    #[test]
    fn migrations_are_idempotent() {
        let conn = Connection::open_in_memory().unwrap();
        migrations::apply(&conn).unwrap();
        migrations::apply(&conn).unwrap();
        let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
        assert_eq!(version, migrations::LATEST);
    }

    #[test]
    fn a_schema_this_build_does_not_know_is_refused() {
        for version in [migrations::LATEST + 1, -1] {
            let conn = Connection::open_in_memory().unwrap();
            conn.pragma_update(None, "user_version", version).unwrap();
            let refused = migrations::apply(&conn).unwrap_err().to_string();
            assert!(refused.contains("does not know"), "{version}: {refused}");
        }
    }

    #[test]
    fn widening_the_ending_check_keeps_the_endings_already_stored() {
        let conn = Connection::open_in_memory().unwrap();
        let widening = migrations::MIGRATIONS
            .iter()
            .position(|sql| sql.contains("RENAME COLUMN ended TO ending"))
            .unwrap();
        for (index, sql) in migrations::MIGRATIONS.iter().take(widening).enumerate() {
            conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", index + 1))
                .unwrap();
        }
        conn.execute_batch("PRAGMA foreign_keys = OFF; INSERT INTO message(id, session_id, role, status, usage_json, cost, created_at, summary, ending) VALUES('m', 's', 'assistant', 'done', '{}', 0, 0, 0, 'length');").unwrap();
        migrations::apply(&conn).unwrap();
        let kept: String = conn
            .query_row("SELECT ending FROM message WHERE id = 'm'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, "length");
        conn.execute_batch("UPDATE message SET ending = 'limit' WHERE id = 'm';")
            .unwrap();
        assert!(
            conn.execute_batch("UPDATE message SET ending = 'other' WHERE id = 'm';")
                .is_err(),
            "the check still holds"
        );
    }
}
