//! The design system: the tokens and movements every view is built from. Nothing outside it names a colour, a
//! face or a duration of its own.

pub mod color;
pub mod control;
mod cut;
pub mod motion;
mod scale;
mod shimmer;
pub mod syntax;
pub mod type_;

pub use cut::Cut;
pub use scale::*;
pub use shimmer::{shimmer, shimmer_in};
