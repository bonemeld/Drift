//! Changes to MCP servers.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct EnabledBody {
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct RenameBody {
    pub to: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct SignInPage {
    /// Open this in the browser; when the browser comes back, the server connects signed in.
    pub url: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct SavedValue {
    pub value: String,
}
