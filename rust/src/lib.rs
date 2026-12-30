//! Portable production-candidate Rust core. Actual game integration is not yet qualified.
#![deny(unsafe_op_in_unsafe_fn)]
pub mod solver;
pub mod classifier;
pub mod abi;

pub mod runtime;
pub mod cards;
pub mod rigid;
pub mod capsule;
pub mod pipeline;
pub mod material;
