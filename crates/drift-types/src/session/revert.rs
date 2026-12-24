//! What undoing a turn did.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::session::Session;

/// The session after an undo or redo, and the files it left alone.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Undone {
    pub session: Session,
    /// Changed by someone else since the session last wrote them.
    pub kept: Vec<String>,
    /// Seen changing while a command ran, which does not show who changed them.
    pub unattributed: Vec<String>,
    /// Written by a call with no undo record (an imported conversation's older or unmatched edits); left as they are.
    pub unrecorded: Vec<String>,
}
