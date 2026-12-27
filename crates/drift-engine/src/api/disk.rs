//! This computer's disk, for a client that may be on another one: a file to preview, and folders to pick from.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;

use super::error::ApiError;
use crate::Engine;
use crate::tool::canonical;
use drift_types::api::{Folders, PageStill};

#[derive(Deserialize, utoipa::IntoParams)]
pub(super) struct FileAt {
    /// The file's whole path.
    pub path: String,
    /// The most bytes the client takes; a larger file is refused with `too_large`.
    pub limit: u64,
}

/// A file's bytes as they are. A paired device reads only what is in a workspace: elsewhere are saved secrets, which
/// it may use but never see.
#[utoipa::path(get, path = "/file", operation_id = "readFile", params(FileAt), responses((status = 200, body = [u8], content_type = "application/octet-stream"), (status = 400), (status = 403), (status = 404), (status = 413)))]
pub(super) async fn file(
    State(engine): State<Arc<Engine>>,
    Query(at): Query<FileAt>,
    remote: Option<Extension<super::Remote>>,
) -> Result<Response, ApiError> {
    let path = canonical(&local(&at.path)?);
    if remote.is_some() && !in_workspace(&engine, &path)? {
        return Err(elsewhere());
    }
    let missing = |_| ApiError::not_found("file");
    let found = tokio::fs::metadata(&path).await.map_err(missing)?;
    if !found.is_file() {
        return Err(ApiError::not_found("file"));
    }
    if found.len() > at.limit {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            format!("the file is {} bytes", found.len()),
        ));
    }
    let bytes = tokio::fs::read(&path).await.map_err(missing)?;

    // Never a type a browser would run, since the page is on the engine's own origin.
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Deserialize, utoipa::IntoParams)]
pub(super) struct PageAt {
    /// The HTML file's whole path.
    pub path: String,
    /// How wide the page is laid out, and the device pixels to each of its own.
    pub width: f64,
    pub scale: f64,
}

/// An HTML file drawn as a page. It runs no scripts and reaches no network, and shows a paired device only what
/// `/file` would.
#[utoipa::path(get, path = "/file/page", operation_id = "drawPage", params(PageAt), responses((status = 200, body = PageStill), (status = 400), (status = 403), (status = 404), (status = 500)))]
pub(super) async fn page(
    State(engine): State<Arc<Engine>>,
    Query(at): Query<PageAt>,
    remote: Option<Extension<super::Remote>>,
) -> Result<Json<PageStill>, ApiError> {
    let path = canonical(&local(&at.path)?);
    let remote = remote.is_some();
    if remote && !in_workspace(&engine, &path)? {
        return Err(elsewhere());
    }
    let html = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm"));
    if !html || !path.is_file() {
        return Err(ApiError::not_found("page"));
    }
    let asked = engine.clone();
    let allowed = Arc::new(move |path: &Path| {
        let path = canonical(&local(&path.to_string_lossy()).ok()?);
        (!remote || in_workspace(&asked, &path).unwrap_or(false)).then_some(path)
    });
    let size = (at.width.clamp(320.0, 2000.0).round(), at.scale.clamp(1.0, 3.0));

    engine
        .draw_page(path, size, allowed)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "page", error))
}

#[derive(Deserialize, utoipa::IntoParams)]
pub(super) struct FolderAt {
    /// The folder's whole path; the user's own folder without one.
    pub path: Option<String>,
}

/// The folders in a folder, by name, hidden ones left out.
#[utoipa::path(get, path = "/folders", operation_id = "listFolders", params(FolderAt), responses((status = 200, body = Folders), (status = 400), (status = 404)))]
pub(super) async fn folders(Query(at): Query<FolderAt>) -> Result<Json<Folders>, ApiError> {
    let path = match at.path.filter(|path| !path.is_empty()) {
        Some(path) => local(&path)?,
        None => std::env::home_dir().ok_or_else(|| ApiError::not_found("folder"))?,
    };
    let listed = tokio::task::spawn_blocking(move || list(&path))
        .await
        .map_err(|error| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "folder", error.to_string()))?;

    listed.map(Json).ok_or_else(|| ApiError::not_found("folder"))
}

fn elsewhere() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "local_only",
        "only files in a workspace are shown away from the computer Drift runs on",
    )
}

/// Whether `path` is in a workspace, and not in the folders Drift keeps its own data and settings in.
fn in_workspace(engine: &Engine, path: &Path) -> Result<bool, ApiError> {
    let own = [Some(engine.data_dir.clone()), crate::config::plugins::config_dir().ok()];
    if own.iter().flatten().any(|folder| path.starts_with(canonical(folder))) {
        return Ok(false);
    }
    let workspaces = engine.store.workspaces()?;

    Ok(workspaces
        .iter()
        .any(|workspace| path.starts_with(canonical(Path::new(&workspace.path)))))
}

/// `path` when it is whole and on this computer: opening a share would sign this user in to whoever named it.
fn local(path: &str) -> Result<PathBuf, ApiError> {
    let shared = path.starts_with(['\\', '/']) && path[1..].starts_with(['\\', '/']);
    let path = PathBuf::from(path);
    match path.is_absolute() && !shared {
        true => Ok(path),
        false => Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "path",
            "the path must be a whole one on this computer",
        )),
    }
}

fn list(path: &Path) -> Option<Folders> {
    let mut folders: Vec<String> = std::fs::read_dir(path)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir() && !hidden(entry))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    folders.sort_by_key(|name| name.to_lowercase());

    Some(Folders {
        path: path.to_string_lossy().into_owned(),
        parent: path.parent().map(|parent| parent.to_string_lossy().into_owned()),
        folders,
        roots: roots(),
    })
}

fn hidden(entry: &std::fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        /// `FILE_ATTRIBUTE_HIDDEN`.
        const HIDDEN: u32 = 0x2;
        if entry
            .metadata()
            .is_ok_and(|found| found.file_attributes() & HIDDEN != 0)
        {
            return true;
        }
    }
    entry.file_name().to_string_lossy().starts_with('.')
}

/// Where a path can start: each drive, or the one root.
fn roots() -> Vec<String> {
    match cfg!(windows) {
        true => ('A'..='Z')
            .map(|letter| format!("{letter}:\\"))
            .filter(|drive| Path::new(drive).exists())
            .collect(),
        false => vec!["/".into()],
    }
}
