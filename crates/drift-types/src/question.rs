//! Questions the model asks the user.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Option_ {
    pub label: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Question {
    pub question: String,
    /// Short label shown as the card title.
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub options: Vec<Option_>,
    #[serde(default)]
    pub multiple: bool,
    /// Whether the user may type an answer that is not one of the options.
    #[serde(default = "default_true")]
    pub custom: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = QuestionRequest)]
pub struct Request {
    pub id: String,
    pub session_id: String,
    pub message_id: String,
    pub call_id: String,
    pub questions: Vec<Question>,
    pub created_at: i64,
    /// The turn went on without waiting; the answer arrives as its own prompt.
    #[serde(rename = "async", default)]
    pub is_async: bool,
    /// The session's Stop count when asked; a Stop since keeps the answer from starting a turn.
    #[serde(skip)]
    pub generation: i64,
}

fn default_true() -> bool {
    true
}
