//! The design system: the tokens and movements every view is built from. Nothing outside it names a colour, a
//! face or a duration of its own.

pub mod color;
pub mod control;
pub mod motion;
mod scale;
pub mod syntax;
pub mod type_;

pub use scale::*;
