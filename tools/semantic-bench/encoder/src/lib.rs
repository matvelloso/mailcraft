//! Verified offline CPU encoder shared by the native client and the benchmark.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
mod model;
mod weights;
pub use model::{DIM, Encoder, dot, manifest};
