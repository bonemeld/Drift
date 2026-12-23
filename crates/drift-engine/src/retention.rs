//! What the user put away goes for good after seven days: archived conversations, and removed workspaces with
//! every conversation in them.

use std::time::Duration;

use crate::event::Event;
use crate::store::Purge;
use crate::{Engine, WorkspacePurge, id};

/// How long something put away can still be brought back.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How deleting a conversation went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deletion {
    Deleted,
    /// It was to go only while archived, and was restored.
    Active,
    Missing,
    /// Its turn did not stop, so it is kept.
    Busy,
}

impl Engine {
    /// Deletes a conversation for good, its turn stopped first; `archived` deletes it only while it is archived.
    pub async fn delete_session(&self, id: &str, archived: bool) -> rusqlite::Result<Deletion> {
        let Some(session) = self.store.session(id)? else {
            return Ok(Deletion::Missing);
        };
        if archived && session.archived_at.is_none() {
            return Ok(Deletion::Active);
        }

        // The turn has stopped before its rows go, so it never writes into a session that is gone.
        let rows = async { Ok(self.delete_rows(id, archived)) };
        let Ok(deleted) = self.exclusively(id, rows).await else {
            return Ok(Deletion::Busy);
        };
        let deleted = deleted?;
        if deleted != Deletion::Deleted {
            return Ok(deleted);
        }
        self.stop_warming(id);
        self.processes.stop_session(id);
        self.browsers.stop_session(id);
        self.permissions.forget_session(id);
        self.questions.forget_session(id);
        self.hub.publish(Event::SessionDeleted { session_id: id.into() });
        if let Some(name) = session.worktree {
            self.retire_worktree(&session.workspace_id, &name).await;
        }

        Ok(Deletion::Deleted)
    }

    fn delete_rows(&self, id: &str, archived: bool) -> rusqlite::Result<Deletion> {
        if !archived {
            return Ok(match self.store.delete_session(id)? {
                true => Deletion::Deleted,
                false => Deletion::Missing,
            });
        }
        Ok(match self.store.purge_archived(id)? {
            Purge::Deleted => Deletion::Deleted,
            Purge::Active => Deletion::Active,
            Purge::Missing => Deletion::Missing,
        })
    }

    /// Deletes what was put away longer ago than it is kept. What is in use again or still busy stays for next time.
    pub(crate) async fn purge_expired(&self) -> rusqlite::Result<()> {
        let before = id::now_ms() - KEPT.as_millis() as i64;
        for session in self.store.archived_before(before)? {
            self.delete_session(&session, true).await?;
        }
        for workspace in self.store.removed_before(before)? {
            if matches!(self.purge_removed_workspace(&workspace)?, WorkspacePurge::Purged(_)) {
                self.store.forget_workspace(&workspace)?;
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::types::Visibility;
    use crate::store::NewSession;

    #[tokio::test]
    async fn only_what_was_put_away_a_week_ago_goes() {
        let folder = crate::platform::temp::test_run().join(format!("drift-kept-{}", crate::random_hex(4)));
        let options = crate::Options {
            file_credentials: true,
            ..Default::default()
        };
        let engine = Engine::open_with(&folder, options).unwrap();
        let store = &engine.store;
        let workspace = |name: &str| {
            store
                .add_workspace(&folder.join(name).to_string_lossy(), name, "")
                .unwrap()
                .id
        };
        let session = |workspace: &str| {
            let new = NewSession {
                workspace_id: workspace,
                parent_id: None,
                visibility: Visibility::Sibling,
                title: "",
                agent: "build",
                model: None,
            };
            store.create_session(new).unwrap().id
        };
        let age = |table: &str, column: &str, id: &str, days: i64| {
            let at = id::now_ms() - days * 24 * 60 * 60 * 1000;
            let sql = format!("UPDATE {table} SET {column} = ?2 WHERE id = ?1");
            store.lock().execute(&sql, (id, at)).unwrap();
        };

        let (open, gone, recent) = (workspace("open"), workspace("gone"), workspace("recent"));
        let (kept, old, new) = (session(&open), session(&open), session(&open));
        age("session", "archived_at", &old, 8);
        age("session", "archived_at", &new, 6);
        let (in_gone, in_recent) = (session(&gone), session(&recent));
        age("workspace", "removed_at", &gone, 8);
        age("workspace", "removed_at", &recent, 6);

        engine.purge_expired().await.unwrap();

        let left = |id: &str| store.session(id).unwrap().is_some();
        assert!(left(&kept) && left(&new) && left(&in_recent));
        assert!(!left(&old) && !left(&in_gone));
        assert!(store.workspace(&gone).unwrap().is_none());
        assert!(store.workspace(&recent).unwrap().is_some());
    }
}
