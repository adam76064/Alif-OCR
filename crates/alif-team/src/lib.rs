//! Several people on one book: who may change what, and what is told to whom.
//!
//! The rules live in one place, [`Room`], which knows neither the network nor the kind of storage. The leader's app
//! runs it for people on the same network or online, and a small service on Cloudflare runs the very same code. That
//! is why this crate must also build for WebAssembly.

mod room;
mod words;

pub use room::{Done, Out, Room, Store, To, AWAY, IDLE};
pub use words::*;
