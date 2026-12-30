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
pub mod deform;
pub mod deform_abi;
pub mod native_draw;
pub mod profile;
pub mod replay;
pub mod contact;
pub mod guide_builder;
pub mod mesh_contact;
pub mod posed_surface;
pub mod instance;

pub mod post_skin;
pub mod skin;
pub mod captured_pose;
pub mod settings;
pub mod motion;
pub mod live_catalog;
pub mod ownership;
pub mod tie;
pub mod strands;
pub mod seams;
#[cfg(test)]
pub mod mesh_motion_test;
#[cfg(test)]
mod gpu_stream_test;
pub mod profile_bridge;
pub mod render_witness;
pub mod witness_bridge;
