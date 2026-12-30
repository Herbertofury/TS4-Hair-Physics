# FSMP replay source comparison (2026-12-30 UTC)

Primary author sources: [official FSMP replay wiki](https://github.com/DaymareOn/hdtSMP64/wiki/12-%E2%80%90-Benchmarking-SMP-physics-with-smp_replay), [developer benchmark analysis](https://github.com/DaymareOn/hdtSMP64/wiki/Dev-%E2%80%90-Benchmark-Analysis), and [`benchmarksuite` exact source commit](https://github.com/DaymareOn/hdtSMP64/tree/0fa71120cbb4af860f24ebfcb3c24ff9225e8dce). Author wiki explicitly says replay is not in released/RC builds; source exists on the unmerged branch. Current `dev` tree 30e86530ec6dade4e923c2b2381fe54c53105174 instead has a trace recorder and trace tests. No Skyrim hook, GPL implementation or asset copied into this independent Rust project.

Actual pinned branch source files inspected (raw bytes):

| File | SHA-256 | Bytes |
|---|---|---:|
| src/Replay/hdtReplayFormat.h | C46828E82022E2AF6C8739539D4C48614A836A7254299CED1F81C82E95A21566 | 33096 |
| src/Replay/hdtReplayCapture.cpp | 384D90C37C3102EDF02C2A48C0B1CDC180AA64CA870B1B008B1D58E203B403E8 | 12887 |
| tests/benchmark/replayRunner.cpp | F0E08CEDD02220E2B6BE079621F36987008961431B4DCCB1292AF2D493588134 | 5312 |
| tests/benchmark/main.cpp | 731BE69FDB1A72A3D076CEDC4E2067B4019A910CEFB2785E184147C56BF12807 | 10398 |
| tests/benchmark/tests/test_replay_pipeline.cpp | A07735C9E11E165C6DE43C2D85C43AE367B03C59418701841EF1D553E9B3245E | 4743 |

FSMP's authored v3 format captures system introduction/removal events, ordered bone transforms, optional observed end-state output, build time and thread-count/source metadata. The live capture buffers and enforces explicit frame/byte recording budget; offline runner replays read/solve/write separately, optionally emits a second instrumented pprof pass, and compares golden outputs in an independent mode. It does not conflate offline processor timings with the game's own scene graph/render cost. Source tests include adding/removing systems, full collision pipeline and bounded read-format checks.

Our new `HPREPL01` portable fixed-roster lane already records exact complete per-guide fixed-step inputs including moving collider endpoints, validates byte format/extent and preserves every admitted step. It compares the same reference solver and parallel worker lane at every tick, not only at the end. It reports exact rejected/collision work and phase timings for the complete portable worker operation. Unlike FSMP's coupled scene, this lane admits only independent guides and requires exact float-state equality.

Next explicit gaps (not hidden in a replay claim):

1. Runtime adapter must produce an actual qualified capture with source/build digest, game draw/rig/geometry identities, original evaluated pose and full collision evidence. Save only task-owned QA data, not original game assets. Capture creation must never allocate/copy heavy buffers or block in the frame-critical callback: preallocate, communicate explicit stop/backpressure, and publish only a complete file with external SHA-256.
2. For nonstatic actor/outfit/occult/topology lifecycle, version a session sequence of independent fixed-roster segments with exact add/remove/re-anchor events; no stale solver state across generations. Do not reinterpret existing v1 files. Capture optional actual end-state outputs and native accepted/fallback results for replay-vs-live golden checks, rather than confusing two offline implementations with real game parity.
3. Separate actual live construction/geometry/cache/equip timings from per-tick simulation and native deformation/upload/render/present timings. Instrument separate profiling pass for root-cause hot paths; never use instrumented times as headline or treat offline state copies as game I/O. Evaluate Tracy/ETW on actual supported native adapter only if measurement overhead and resource use are bounded.
4. Style/contact/coupled-guide schema updates and golden scene events should retain explicit versioned input fidelity. The package-independent replay is ready for a genuine captured source but no such qualified game capture is yet claimed.
