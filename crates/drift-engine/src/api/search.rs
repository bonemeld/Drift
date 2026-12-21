use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use utoipa::IntoParams;

use super::error::ApiError;
use crate::Engine;
use crate::store::SearchHit;

#[derive(Deserialize, IntoParams)]
pub(super) struct SearchQuery {
    pub query: String,
    /// One workspace; left out, every workspace on the sidebar.
    pub workspace: Option<String>,
}

/// Conversations whose title holds the query, ranked, then those whose text does, newest first, each with the
/// message that matched. Subagents' conversations are reached through their parent and left out.
#[utoipa::path(get, path = "/search", operation_id = "searchSessions", params(SearchQuery), responses((status = 200, body = Vec<SearchHit>)))]
pub(super) async fn search(
    State(engine): State<Arc<Engine>>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Vec<SearchHit>>, ApiError> {
    let found = tokio::task::spawn_blocking(move || engine.store.search(&query.query, query.workspace.as_deref()))
        .await
        .map_err(|error| {
            ApiError::new(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "search",
                error.to_string(),
            )
        })??;
    Ok(Json(found))
}
