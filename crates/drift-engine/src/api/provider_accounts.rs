//! A provider's accounts: sign-ins and API keys used in order, each renamed, marked cyber verified or Fast mode only,
//! moved or signed out on its own.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;

use super::error::ApiError;
use super::providers::{credentials_changed, credentials_error};
use crate::Engine;
use crate::llm::Credential;
use crate::llm::credentials::Account;
pub use drift_types::api::providers::{AccountChangeBody, AccountOrderBody, ProviderAccount};

pub(super) fn account_shown(engine: &Engine, account: Account) -> ProviderAccount {
    let signed_in = matches!(engine.credentials.account(&account.key), Some(Credential::OAuth { .. }));

    ProviderAccount {
        limits: engine.limits.get(&account.key),
        id: account.key,
        label: account.label,
        signed_in,
        cyber_verified: account.cyber_verified,
        fast_only: account.fast_only,
    }
}

#[utoipa::path(put, path = "/providers/{id}/accounts", operation_id = "reorderProviderAccounts", request_body = AccountOrderBody, responses((status = 204), (status = 400)))]
pub(super) async fn reorder(
    State(engine): State<Arc<Engine>>,
    Path(id): Path<String>,
    Json(body): Json<AccountOrderBody>,
) -> Result<StatusCode, ApiError> {
    let reordered = engine
        .credentials
        .reorder_accounts(&id, &body.order)
        .map_err(credentials_error)?;
    if !reordered {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid",
            "name every account once",
        ));
    }

    credentials_changed(&engine, &id);
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(patch, path = "/providers/{id}/accounts/{account}", operation_id = "changeProviderAccount", request_body = AccountChangeBody, responses((status = 204), (status = 400), (status = 404)))]
pub(super) async fn change(
    State(engine): State<Arc<Engine>>,
    Path((id, account)): Path<(String, String)>,
    Json(body): Json<AccountChangeBody>,
) -> Result<StatusCode, ApiError> {
    let credentials = &engine.credentials;
    if !credentials.accounts(&id).iter().any(|listed| listed.key == account) {
        return Err(ApiError::not_found("account"));
    }
    // Only Anthropic grants its program to an account; OpenAI's Daybreak is a model the user picks.
    if body.cyber_verified.is_some() && id != "anthropic" {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid",
            "only Anthropic accounts can be cyber verified",
        ));
    }

    let api_key = matches!(credentials.account(&account), Some(Credential::ApiKey { .. }));
    if body.fast_only.is_some() && !(id == "anthropic" && api_key) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid",
            "only Anthropic API keys can be kept for Fast mode",
        ));
    }

    if let Some(label) = &body.label {
        credentials
            .rename_account(&id, &account, label)
            .map_err(credentials_error)?;
    }
    if let Some(verified) = body.cyber_verified {
        credentials
            .set_cyber_verified(&id, &account, verified)
            .map_err(credentials_error)?;
    }
    if let Some(fast_only) = body.fast_only {
        credentials
            .set_fast_only(&id, &account, fast_only)
            .map_err(credentials_error)?;
    }

    engine.hub.publish(crate::event::Event::CatalogUpdated {});
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/providers/{id}/accounts/{account}", operation_id = "removeProviderAccount", responses((status = 204), (status = 404)))]
pub(super) async fn remove(
    State(engine): State<Arc<Engine>>,
    Path((id, account)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    if !engine
        .credentials
        .remove_account(&id, &account)
        .map_err(credentials_error)?
    {
        return Err(ApiError::not_found("account"));
    }

    credentials_changed(&engine, &id);
    Ok(StatusCode::NO_CONTENT)
}
