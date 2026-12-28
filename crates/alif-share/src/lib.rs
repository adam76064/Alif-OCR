//! Brings the copies of a shared book together: the keeper on the leader's computer, the ways to reach a keeper, and
//! the work that goes on beside each copy.

pub mod cloud;
mod host;
mod invitation;
mod keeper;
mod pipe;
mod session;

pub use host::{Host, HostKind};
pub use invitation::{code_of, Invitation, Place};
pub use pipe::find;
pub use session::{Event, Fail, First, Session, Standing, View, Way};

use std::future::Future;
use std::sync::OnceLock;
use tokio::runtime::Runtime;

/// What all network work runs on, beside the window.
pub fn runtime() -> &'static Runtime {
    static ONE: OnceLock<Runtime> = OnceLock::new();
    ONE.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .thread_name("alif-share")
            .enable_all()
            .build()
            .expect("the system gives threads")
    })
}

/// Waits for network work. It has a thread of its own, as the commands of the window run where nothing may wait.
pub fn wait<T: Send>(work: impl Future<Output = T> + Send) -> T {
    std::thread::scope(|s| s.spawn(|| runtime().block_on(work)).join()).unwrap_or_else(|e| std::panic::resume_unwind(e))
}

/// A secret that cannot be guessed, as text.
pub fn secret() -> String {
    use base64::Engine;
    let mut bytes = [0; 24];
    getrandom::fill(&mut bytes).expect("the system gives random numbers");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// What a computer is known by to others.
pub fn key() -> [u8; 32] {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("the system gives random numbers");
    bytes
}

/// A code of six digits that people can read to each other.
pub fn code() -> String {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).expect("the system gives random numbers");
    format!("{:06}", u64::from_le_bytes(bytes) % 1_000_000)
}
