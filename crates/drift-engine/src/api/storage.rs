//! What Drift keeps on disk, and taking some of it back.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use super::error::ApiError;
use crate::Engine;
use crate::storage::{Storage, StorageError};

impl From<StorageError> for ApiError {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::Running => Self::new(StatusCode::CONFLICT, "running", error.to_string()),
            StorageError::Database(error) => error.into(),
        }
    }
}

#[utoipa::path(get, path = "/storage", operation_id = "getStorage", responses((status = 200, body = Storage)))]
pub(super) async fn read(State(engine): State<Arc<Engine>>) -> Result<Json<Storage>, ApiError> {
    Ok(Json(engine.storage()?))
}

/// Removes undo history, images and shell output nothing needs, as Drift does every few hours, and says what is left.
#[utoipa::path(post, path = "/storage/clean", operation_id = "cleanStorage", responses((status = 200, body = Storage)))]
pub(super) async fn clean(State(engine): State<Arc<Engine>>) -> Result<Json<Storage>, ApiError> {
    engine.clean_up().await;
    Ok(Json(engine.storage()?))
}

/// Gives the database's free pages back to the disk, and says what is left.
#[utoipa::path(post, path = "/storage/compact", operation_id = "compactStorage", responses((status = 200, body = Storage), (status = 409, body = super::error::ErrorBody)))]
pub(super) async fn compact(State(engine): State<Arc<Engine>>) -> Result<Json<Storage>, ApiError> {
    Ok(Json(engine.compact_storage()?))
}
