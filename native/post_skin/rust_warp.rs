//! Detached integration test. Compile with rustc --test from the native
//! verification script. No test-only hooks are needed in production Rust.
#[path = "../../rust/src/lib.rs"]
mod production;
use instance::fixture::Fixture;
use native_draw::{Decision, DrawTransaction};
use post_skin::{Scratch, Submit, Upload};
pub use production::*;
use runtime::FrameMailbox;
use solver::Vec3;
use std::ffi::c_void;

type Bridge = unsafe extern "C" fn(*mut c_void, Upload, Submit, u64, u64, u64) -> u32;
#[link(name = "dx11_rust_fixture")]
extern "C" {
    fn thp_rust_warp(deferred: u32, bridge: Bridge, points: *const f32, indices: *const u32)
        -> u32;
}
unsafe extern "C" fn issue(
    handle: *mut c_void,
    upload: Upload,
    submit: Submit,
    vertex: u64,
    index: u64,
    stage: u64,
) -> u32 {
    std::panic::catch_unwind(|| {
        let mut fixture = Fixture::new();
        fixture.draw.original_vertex.handle = vertex;
        fixture.draw.original_index.handle = index;
        fixture.draw.pipeline.handle = stage;
        fixture.draw.stride = 36;
        let mut actor = fixture.instance();
        let input = fixture.input();
        let draw = input.draw;
        let proof = input.proof;
        let tick = input.tick;
        actor.step(input).unwrap();
        let mailbox = FrameMailbox::new(draw.hair);
        actor.publish_worker(&mailbox);
        let mut scratch = Scratch::new(4).unwrap();
        let packet = scratch
            .prepare(
                &actor,
                draw,
                tick,
                &[Vec3::new(1., 0., 0.); 4],
                &[Vec3::new(0., 0., 1.); 4],
            )
            .unwrap();
        assert_eq!(packet.changes()[0].position, [0.; 4]);
        assert!(packet.changes().iter().any(|v| v.position[0] > 0.));
        let mut tx = DrawTransaction::default();
        let mut run = |obs, auth| unsafe {
            packet.issue(
                &mut tx, obs, auth, &mailbox, tick, handle, 13, upload, submit,
            )
        };
        let mut stale = draw;
        stale.pose_generation += 1;
        assert!(!run(stale, proof).suppress_original());
        assert!(!run(draw, Default::default()).suppress_original());
        assert_eq!(run(draw, proof), Decision::Handled);
        assert!(!run(draw, proof).suppress_original());
        1
    })
    .unwrap_or(0)
}
#[test]
fn real_packet_warp() {
    let f = Fixture::new();
    assert_eq!(std::mem::size_of::<Vec3>(), 12);
    assert_eq!(f.triangles.len(), 2);
    for deferred in 0..=1 {
        assert_eq!(
            unsafe {
                thp_rust_warp(
                    deferred,
                    issue,
                    f.vertices.as_ptr().cast(),
                    f.triangles.as_ptr().cast(),
                )
            },
            1
        );
    }
}
