# Rust-first performance and no-hitch execution design

**Checked 2026-12-30 UTC.** The owner wants the mod to improve the experience, not impose a visible penalty for dynamic hair. Dynamic simulation adds work. A net game acceleration claim requires a measured reduction of existing game work that outweighs the extra hair work. A faster isolated solver is necessary, not sufficient. No current-game runtime/visual results are available yet.

## 1. Adopt Rust now; benchmark Blood as a challenger

The primary code is a dependency-free, pinned Rust 1.101.0 library and native C ABI. The C++20 original remains a reference oracle and baseline, not the planned production backend. Language is neither a speed guarantee nor a reason to delete a functioning comparison. Choose the winner by equal simulation steps, output trajectories, accepted/collision semantics, warm and cold costs, memory, and actual p95/p99 game frame times.

| Candidate | Evidence and constraints | Decision |
|---|---|---|
| Rust 1.101.0 | Official stable distribution; solver/classifier/FFI work natively, ownership and immutable cached geometry support exact lifetimes. The initial direct Rust translation was slower than C++ in this specific workload; the optimized Rust variant now wins median vs the original C++ prototype. See measurements below. | Production candidate, not an actual installed game DLL. |
| Blood 0.0.26 | [Dec28 tagged release](https://github.com/anomalyco/blood/releases/tag/v0.0.26), exact commit `5e39bf1df33b6f948a10ad29dc8060682bf0233d`, publicly labeled early pre-alpha. [Windows bootstrap](https://github.com/anomalyco/blood/blob/v0.0.26/docs/windows-bootstrap.md) documents x64 bootstrap/new-program CI, Clang16+, lld-link, VS build tools/SDK; no exact latest Windows hair/native-plugin ABI proof. Windows ZIP SHA-256 `99ce754484151e748bb0a02d67c5e2889c25ba56f1b1a805a28bc4d96d3f3cbb`. [FFI](https://github.com/anomalyco/blood/blob/v0.0.26/docs/guide/ffi.md) describes C layout, exported calls, trap semantics and thread enter/leave requirements. | High-priority experimental challenger in an isolated core, no default game loading until matched correctness and real Windows DLL gates. |
| C++20 | Existing tested reference, native Direct3D/extension headers commonly C++; no justification to assume compiler language alone confers speed. Read-only reference and small ABI integration fixtures remain. | Retain reference; Rust native host/FFI preferred. A thin audited public SDK bridge only if needed, not a competing engine. |

Why not declare Blood the winner: actual [cloth sparse-kernel contributor result](https://github.com/anomalyco/blood/issues/3840) on Blood0.0.22 and Ryzen9950X reports indexed f64x4 gather 10–25% slower than scalar FMA for typical 7-entry sparse rows, roughly 22% saved for 32-entry rows; not hair and not latest. [Dec29 matched kernel report](https://github.com/anomalyco/blood/issues/11686) Blood0.0.26 vs Rust1.100.1 M5 Max with checked overflow and checksum parity, 21 interleaved ABBA samples, shows some Blood wins and some losses: perm_fsm 1.184 vs 0.680 ns, breed_math 5.699 vs 13.096 ns, roofline 0.845 vs 0.723 ns, router 1.718 vs 3.586 ns. Tiny trap-firewalled C ABI calls reported 15–59ns. Not the same workload/Windows/hardware. [Official Blood benchmark repo](https://github.com/anomalyco/blood-benchmarks) also does not establish a universal advantage. Batch whole guide/range updates across ABI boundaries, never make one FFI call per vertex.

Blood pre-1.0 correctness and bootstrap changes require pinned versions, deterministic fresh seed reruns rather than trusting a failed-case skip cache, exact C ABI/POD buffer layout with checked trapping and unload/thread life. No language migration solely on synthetic headline ratios.

## 2. Actual matched portable measurements (not game FPS)

Environment: shared Linux cloud Intel Xeon Platinum 8573C; Rust 1.101.0 release opt-level3 thin LTO codegen-units1; GCC14.2 -O3 -DNDEBUG original C++ reference. Both implemented equivalent bounded XPBD work on 16 guides per virtual Sim, 8 nodes each, 60Hz outer step with 120Hz internal substeps, 20 warmup/120 timed frames, no collisions, sequential execution, same root movement/inertia. Three alternating run pairs before and after optimization. Raw per-run results adjacent in `solver-benchmark-runs.json`. The median of each run's median is aggregated below.

| Virtual Sims | Original C++ median (ms) prior pair | Direct Rust median (ms) | Original C++ median (ms) later pair | Optimized Rust median (ms) | Optimized Rust p95 / p99 (ms), median of run quantiles |
|---:|---:|---:|---:|---:|---:|
| 1 | 0.0667 | 0.0979 | 0.0667 | 0.0509 | 0.0803 / 0.9777 |
| 8 | 0.6013 | 0.8929 | 0.5845 | 0.4296 | 2.2398 / 3.3177 |
| 20 | 1.6737 | 2.9304 | 1.5266 | 1.1542 | 3.6947 / 3.9816 |
| 40 | 3.8525 | 6.7748 | 3.8970 | 2.5325 | 5.0868 / 5.7940 |

The direct Rust translation initially lost; optimized Rust's 40-Sim median is ~35.0% lower than the adjacent **original C++ implementation** and ~62.6% lower than the earlier direct Rust median. This is an algorithm/implementation improvement, not a pure compiler-language win. A separate C++ squared-norm-only experiment also improved medians; a future equally optimized immutable-cache C++ or Blood comparator is required to establish a language claim. Cloud tail variance is material (one optimized 20-Sim run p99 41.862ms) and does not meet a native no-hitch gate.

Optimization: immutable validated rest geometry and cached stretch/bend targets, no repeated rest distance evaluation every iteration, bounded internal squared norm (validated coordinates within 1e6, differences fit f32) with robust public norm retained. No change to constraint count, time step, iterations, root pin, original geometry, or transactional rejection. Exact collision/trajectory comparison from 600 frames, four positions/frame and two modes (with/without sphere, 4,800 total samples) against original C++: max ~2.683e-6 units no collision and ~5.456e-7 collision; no bit-equivalence claimed. Tracked parity test tolerates <1e-4 for these exact fixtures; extreme geometry, game content and rendered parity remain separate gates.

Local Rust tests passed for mobility/classification, solver, finite/invalid/transactional behavior, fixed roots, sphere/segment contact, no warm reallocations and C ABI. Independent C++ test host linked against the Rust .so also passed. The project still has no actual game parser/draw hook, renderer integration or game benchmark.

## 3. Make the game path non-blocking, not merely a fast solver

- **No render-thread I/O.** Index CASP/GEOM once when packages change; use content-addressed per-mesh, LOD, swatch/hat/rig/morph profile cache. Do all file scanning, guide inference, collision proxy prep and allocation on workers as bounded jobs. Never poll the entire Mods folder or all Sims every frame. Reuse existing validated asset identities and cache metadata; preserve originals.
- **No animation rework.** Bind guides in verified post-skinning/local space using the existing native pose; do not decode CLIP or redo all body skinning every frame if the renderer provides the correct pose. Geometry and textures remain exact. Update only proven flexible hair regions, preserve accessories and source shader/pass/alpha paths. Rigid/short/static, paused, disabled, invisible and unqualified meshes do not dispatch.
- **No waiting for simulation.** A persistent worker pool handles disjoint per-Sim guide state, fixed ordered constraint steps, bounded backlog latest-generation-only, no thread creation or lock contention on each draw. Render uses last complete compatible result or unchanged original geometry if stale/missing, not a synchronous readback/decompression/map or forced flush. Explicit generation keys for outfit, LOD, Sim, zone, morph and device. Publish immutable, generation-matched buffers; discard obsolete jobs. Transition smoothly under load.
- **Adaptive budget, not visual culling.** Full-quality nearby active/CAS hairstyle; lower *extra simulation update rate* for distant/invisible Sims with interpolation and re-anchor on reappearance, hysteresis, sleep/rest converged hair. Keep native mesh LOD and texture quality unchanged. Do not mark unsupported static as animated. Collisions and rigid details need priority for visible hair.
- **CPU first; GPU only where proven.** Sparse guides and immutable SoA constraints are cheap at low counts; use persistent workers with independent guide batches. DX11 SM5 compute optional only for a verified native renderer path; persistent GPU buffers/UAVs, directly consume output without readback where possible, correct D3D11 immediate-context ownership and state restore. Never claim an independent DX11 async compute queue. CPU path for unsupported hardware.
- **Native DLL adapter is not a loader hijack.** Use a vetted supported ReShade API when compatible; avoid competing d3d11 proxies or unverified global detours. Existing TS4-Accelerator and Apex hooks remain intact. Existing decoded External-CAS formats/rig tests are useful input oracle, not live rendering proof. Audit GPL provenance before source reuse.

Sources: [D3D11 compute](https://learn.microsoft.com/en-us/windows/win32/direct3d11/direct3d-11-advanced-stages-compute-shader), [D3D11 thread/device context rules](https://learn.microsoft.com/en-us/windows/win32/direct3d11/overviews-direct3d-11-render-multi-thread-intro), [dynamic upload resources](https://learn.microsoft.com/en-us/windows/win32/direct3d11/how-to--use-dynamic-resources), [TressFX guide simulation shader](https://github.com/GPUOpen-Effects/TressFX/blob/master/src/Shaders/TressFXSimulation.hlsl), [Macklin small steps](https://mmacklin.com/smallsteps.pdf).

## 4. Net acceleration opportunities and strict claims

Sway Hair author [documentation](https://marsiellia-cc.github.io/sway-hair.html) states parallel/off-frame motion and adaptive update rate under crowd load, not numeric FPS. Aim to improve on its actual performance at the same visible quality; never claim it lacks the collision and alpha features it already documents.

Existing Sims 4 performance work illustrates possible **separate** improvements:
- [Faster Tuning Loading 1.0.1](https://www.patreon.com/HNRYMods/posts/faster-tuning-171078209) [official distributor](https://www.curseforge.com/sims4/mods/faster-tuning-loading/files/9031523) author reports 29k tuning files ~52→24 seconds on their config, caches duplicate tuning work with invalidation; warm later launch, not total startup or hair/CAS FPS.
- [Simulation Flow Unleashed 3.1](https://www.curseforge.com/sims4/mods/simulation-flow-unleashed-a-reworked-simulation/files/10236365) uses bounded scheduling with separate validation; not renderer FPS and may overlap other simulation mods.
- [Lot51 Core 1.43.1](https://lot51.cc/mods/core-library/releases/1.43.1) creator reports 2-second pie-menu benefit from JIT injection, not whole-game speed.
- [EA mod update and startup-list guidance](https://help.ea.com/en/articles/the-sims/the-sims-4/mods-and-the-sims-4-game-updates/) distinguishes existing mod scanning/loading behavior.
- TS4-Accelerator existing package loading experiment can be evaluated separately and in paired combinations; do not duplicate or overwrite its hooks or imply compatibility before testing. Coordinated shared cache or existing resource-identity handoff only after its ABI and real behavior qualify.

### Provisional release gates (targets, not achieved)

On target Windows 11 DX11 with i9-13900K/RTX4090/64GB and at least a lower-end CPU/GPU:
- 60/120/144 FPS frame budgets 16.67/8.33/6.94ms. Additional render-thread hook target p95 ≤0.15ms, p99 ≤0.4ms; GPU incremental target p95 ≤0.25ms, p99 ≤0.5ms, separately measured. No CPU/GPU blocking waits on draw.
- Compare identical copied saves, same CC, settings, camera/poses, resolution, patches, weather, simulation speed and visible hair quality. At least five interleaved matched runs: vanilla, candidate off, candidate on, Sway separately, existing Accelerator independently and with candidate. Test one/eight/twenty/forty visible Sims; large CAS CC catalog, rapid outfit/occult switches, fresh/warm load, live crowded lot, teleport, device reset, 30+ min memory stability. No actual private data in public repository.
- Record raw [PresentMon](https://github.com/GameTechDev/PresentMon/blob/main/README-ConsoleApplication.md) ETW CPU/GPU/display frame data, p50/p95/p99, 1% lows, dropped frames and >50ms hitch counts, per-stage worker/memory/queue details. GPU queries use delayed non-blocking GetData, reject disjoint [timestamp](https://learn.microsoft.com/en-us/windows/win32/api/d3d11/ns-d3d11-d3d11_query_data_timestamp_disjoint) samples, avoid gratuitous Flush.
- No net FPS regression, no unexpected hitch spikes, no memory drift, no visual/material/pose/rig fidelity loss, original file hashes unchanged, rollback tested. If measured overhead is below noise, report bounded overhead rather than a faster game. Claim acceleration only where measured improvement outweighs hair work at the same accepted visual result.

## 5. Blood implementation gate

1. Pin and checksum official compiler for Windows and Linux, prove independent C ABI on actual Windows .dll with multithreaded caller, trap firewall, caller-owned bounded packed buffers, destruction/unwind and exact symbol exports.
2. Implement same tested XPBD, collision and classifier numerical contract, preserve all pass/fail semantics and exact guides, 4,800 tracked trajectory comparisons and adversarial fixtures. Match C++/Rust optimized algorithm and norm, flags, and complete outputs, no reduced work.
3. Benchmark repeated ABBA paired samples on controlled native hardware plus actual rendered Sims workload; retain raw distributions and cold/warm behavior. Include initialization, interop, worker dispatch, hot loop, graphics handoff and memory.
4. Promote only if the independently measured verified implementation wins at comparable quality and stable p95/p99. Otherwise retain Rust; no hardcoded language allegiance.
