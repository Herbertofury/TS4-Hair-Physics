# Fixed-step physics replay and independent-guide worker lane

## Actual scope

`rust/src/replay.rs` adds an offline deterministic replay and a bounded persistent worker lane for **independent guides**. Game-native pose capture, exact resolved resource/rig/material identity, all-pass rendering and cross-guide constraints are not established by these tests. Do not use this lane for coupled guide-guide/contact systems unless an equivalent partition is qualified. It does not modify any CC, game file, save, graphics setting or native hook.

- The producer records every admitted fixed step in one qualified coordinate space; each guide has a full `HairIdentity` and guide ordinal. Frame roster and tick order are exact. Collider sets are immutable and reused by guides instead of reconstructed per guide.
- `ParallelReplay` owns disjoint solver and capsule scratch state per guide. Workers persist, use bounded one-slot command/reply channels and never create threads per step. `submit` only admits one exact next frame; `Busy` keeps the caller-owned input intact. It does not silently consume or replace backlog. Worker count is bounded by requested count, available parallelism and guide count; all guides remain in the workload.
- `try_complete` is nonblocking, `wait_complete`/construction/destruction/state snapshots belong only to the simulation/QA owner, never the render thread. A failed guide remains on its transactional prior solver state and the report records its rejection; real adapter must preserve original appearance for that guide. No partial success is a gameplay claim.
- `HPREPL01` little-endian fixture stores capture provenance, full guide identity/rest geometry, fixed ordered tick inputs, roots and acceleration, shared sphere and swept capsule endpoints, complete incumbent solver/projection configuration, exact f32 bit patterns. The caller must independently qualify source capture and store/verify its whole file SHA-256. Reader validates schema, length, identity, fixed dt/tick sequence, limits and trailing data. Resource limits reject whole fixture, never truncate. New style/contact options require a new schema, not a silent default.
- Existing native frame publication frequency is not permission to drop admitted physics time. If the actual adapter produces more steps than the worker can immediately execute, preserve all accepted inputs and report backlog and original-frame fallback. Any settled-state skip requires proven invariance and timely wake; not implemented here.

## Portable verification and benchmark

```sh
cargo test --manifest-path rust/Cargo.toml --locked --all-targets
cargo build --manifest-path rust/Cargo.toml --locked --release --all-targets
rust/target/release/replay_benchmark.exe --workers 4 --pairs 5
rust/target/release/replay_benchmark.exe --workers 4 --pairs 5 --capsule
rust/target/release/replay_benchmark.exe --workers 4 --pairs 5 --capture PATH_TO_VERIFIED_PRIVATE_HPREPL01
```

The default fixture is explicitly synthetic. Actual live game capture must be a separately verified task-owned input (never an edited game resource/save) before `--capture` can support a gameplay comparison. A caller-supplied capture digest does not prove that a live game supplied the data. Capture writer should create a new task-owned file, publish after complete flush/hash verification, and retain original data read-only.

Every benchmark first verifies complete untimed per-frame guide positions/previous positions and reports across sequential and persistent-worker paths. Paired timed runs alternate order, execute the same entire tick count, preserve the same collider/solver configuration and report every rejection/projection count. Report p50/p95/p99 CPU frame work and actual worker count; a win on larger workloads does not justify choosing parallel on smaller ones. Mixed concurrent workload results are correctness diagnostics only. No synthetic time is a Sims FPS or visual result. Real game benchmark needs same exact mods, hardware/settings, scene, camera, body/cloth contact and renderer fidelity; capture, render, frame presentation, upload, save/reopen and recovery are measured separately.
