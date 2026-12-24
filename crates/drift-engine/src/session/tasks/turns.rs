//! How many turns a call lets its worker take, counted across the times it wakes.

use super::Workers;

/// The most turns a call may set.
pub const MAX_TURNS: u32 = 1_000;

impl Workers {
    /// Lets the worker in `session_id` take `turns` turns; none is as many as it needs.
    pub(crate) fn allow_turns(&self, session_id: &str, turns: Option<u32>) {
        let mut allowed = self.turns.lock().unwrap();
        match turns {
            Some(turns) => allowed.insert(session_id.into(), turns),
            None => allowed.remove(session_id),
        };
    }

    /// Whether the turn `session_id` takes next is its last.
    pub(crate) fn on_last_turn(&self, session_id: &str) -> bool {
        self.turns
            .lock()
            .unwrap()
            .get(session_id)
            .is_some_and(|turns| *turns <= 1)
    }

    pub(crate) fn spend_turn(&self, session_id: &str) {
        if let Some(turns) = self.turns.lock().unwrap().get_mut(session_id) {
            *turns = turns.saturating_sub(1);
        }
    }
}
