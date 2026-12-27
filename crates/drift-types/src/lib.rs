//! The plain data every layer of Drift speaks. It holds shapes and their conversions, never behaviour that needs
//! more than them, so the store, the model adapters, the engine and every client share one vocabulary, a client
//! built for a browser included.

pub mod alert;
pub mod api;
pub mod browser;
pub mod catalog;
pub mod config;
pub mod event;
pub mod imagegen;
pub mod lsp;
pub mod mcp;
pub mod media;
pub mod permission;
pub mod plugin;
pub mod process;
pub mod question;
pub mod remote;
pub mod session;
pub mod storage;
pub mod task;
pub mod turn;
pub mod usage;
pub mod voice;
pub mod websearch;
pub mod workspace;
