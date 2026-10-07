//! Required, fail-closed MIR-control v2 capability in the existing wire crate.

mod codec;
mod model;
mod validate;

pub use codec::{decode, encode};
pub use model::*;
