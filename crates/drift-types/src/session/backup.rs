//! Conversations written to a file and read back.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::session::{MessageWithParts, Session, Todo};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub format: String,
    pub version: u32,
    pub exported_at: i64,
    /// Each conversation before its subagents.
    pub sessions: Vec<SessionBackup>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionBackup {
    pub session: Session,
    pub messages: Vec<MessageWithParts>,
    #[serde(default)]
    pub todos: Vec<Todo>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    pub imported: Vec<String>,
    /// Already here, so left as they are.
    pub skipped: Vec<String>,
}
