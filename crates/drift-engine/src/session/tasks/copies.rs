//! What becomes of a worktree made for a worker, once the worker ends.

use std::path::Path;

use crate::Engine;

impl Engine {
    /// Removes the worker's own worktree when nothing came of it; else says where its work is. `None` for a worker
    /// without one of its own.
    pub(super) async fn settle_copy(&self, session_id: &str) -> Option<String> {
        let session = self.store.session(session_id).ok().flatten()?;
        let name = session.worktree.as_deref()?;
        let parent = self.store.session(session.parent_id.as_deref()?).ok().flatten()?;
        if parent.worktree.as_deref() == Some(name) {
            return None;
        }
        let workspace = self.store.workspace(&session.workspace_id).ok().flatten()?;
        let listed = self.worktrees(&workspace).await.ok()?;
        let copy = listed.into_iter().find(|listed| listed.name == name)?;
        if copy.merged && copy.changes == 0 && self.remove_worktree(&workspace, name, false).await.is_ok() {
            return Some("It left nothing in its worktree, so that was removed.".into());
        }
        let directory = self
            .worktree_directory(&workspace, name)
            .unwrap_or_else(|| Path::new(&copy.path).to_path_buf());
        let uncommitted = match copy.changes {
            0 => String::new(),
            changes => format!(", {changes} change(s) of it uncommitted"),
        };

        Some(format!(
            "Its work is in worktree `{name}` at {}, on branch {}{uncommitted}. None of it is in this folder: \
             merge what you want from it, then remove it with worktree_remove.",
            directory.display(),
            copy.branch.as_deref().unwrap_or("(none)")
        ))
    }
}
