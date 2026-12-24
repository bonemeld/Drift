//! What the data folder holds.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Bytes, where they are, and how many threads they hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    /// The database's file.
    pub path: String,
    /// The database with its log, and the folders.
    pub total: i64,
    /// What messages take, estimated from a sample.
    pub messages: i64,
    /// What images take, estimated from a sample.
    pub images: i64,
    pub undo: i64,
    pub output: i64,
    /// Free inside the database, reused before it grows; compacting gives it back to the disk.
    pub free: i64,
    pub threads: i64,
    pub subagent_threads: i64,
    pub archived_threads: i64,
}
