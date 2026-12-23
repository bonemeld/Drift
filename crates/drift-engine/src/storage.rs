//! What Drift keeps on this disk: the database, and the folders of undo history and shell output beside it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::Engine;
use crate::store::blocking;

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

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    #[error("a thread is running; compact once it finishes")]
    Running,
}

fn file_bytes(path: &Path) -> i64 {
    std::fs::metadata(path).map_or(0, |meta| meta.len() as i64)
}

fn folder_bytes(path: &Path) -> i64 {
    let Ok(entries) = std::fs::read_dir(path) else { return 0 };
    let sizes = entries.flatten().map(|entry| match entry.file_type() {
        Ok(kind) if kind.is_dir() => folder_bytes(&entry.path()),
        _ => entry.metadata().map_or(0, |meta| meta.len() as i64),
    });
    sizes.sum()
}

impl Engine {
    pub fn storage(&self) -> Result<Storage, StorageError> {
        blocking(|| {
            let database = self.data_dir.join("drift.db");
            let log = PathBuf::from(format!("{}-wal", database.display()));
            let [undo, output] = ["snapshots", "tool-output"].map(|folder| folder_bytes(&self.data_dir.join(folder)));
            let usage = self.store.usage()?;
            Ok(Storage {
                total: file_bytes(&database) + file_bytes(&log) + undo + output,
                path: database.display().to_string(),
                messages: usage.messages,
                images: usage.images,
                undo,
                output,
                free: usage.free,
                threads: usage.threads.total,
                subagent_threads: usage.threads.subagent,
                archived_threads: usage.threads.archived,
            })
        })
    }

    /// Gives the database's free pages back to the disk; refused while a thread runs, which would wait for it.
    pub fn compact_storage(&self) -> Result<Storage, StorageError> {
        if self.turns.any_running() {
            return Err(StorageError::Running);
        }
        blocking(|| self.store.compact())?;
        self.storage()
    }
}
