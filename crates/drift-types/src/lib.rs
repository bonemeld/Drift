//! The plain data every layer of Drift speaks. It holds shapes and their conversions, never behaviour, so the
//! store, the model adapters and the engine above them share one vocabulary without depending on each other.

pub mod mcp;
pub mod session;
pub mod task;
pub mod turn;
