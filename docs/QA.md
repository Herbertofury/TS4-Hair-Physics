# Hair physics QA and release acceptance

Evidence baseline: 2026-12-30 UTC. This is a test contract, not a claim of completed game integration. The latest PC patch documented by EA's [December 16 patch notes](https://www.ea.com/games/the-sims/the-sims-4/news/update-12-16-2026) and [official update index](https://www.ea.com/games/the-sims/the-sims-4/news) at this check is **1.130.87.1020**. Confirm the installed executable, game-reported version and renderer before native testing; if EA releases a newer patch, record it and rerun native gates. Patch 1.130.84.1020 is a different target. Windows x64 / DirectX 11 is the first native target. No Mac, console, DX9 or other build claims without corresponding evidence.

## 1. Evidence classes

| Class | Establishes | Does not establish |
|---|---|---|
| Synthetic CPU fixtures | Math, state isolation, deterministic reset, profile construction, fallback | TS4 draw discovery, hair selection, flags, visibility, LOD or appearance |
| Native Windows/D3D11 harness using synthetic assets | Device integration, resource and command-state restoration, ABI/loader/load-unload behavior and graphics timing in that harness | That TS4 uses the tested layouts or that the addon integrates with TS4 |
| Native TS4 DX11 run | Exact patch, actual hair/Sim identity, pose integration, observable behavior, performance, recoverability | Untested patches, hairs, packs, body mods or devices |
| Public competitor demonstration | Developer-reported feature behavior and benchmark hypotheses | Independent measurement, source rights, compatibility or equivalence |

Do not promote an offline/harness pass into a native pass. Evidence must include build SHA, file SHA-256, platform, date, settings, expected result, actual result and artifacts. Each gate remains **NOT RUN**, **PASS**, **FAIL**, **SUPPORTED FALLBACK**, or **BLOCKED** until its evidence is recorded. A static fallback is not an animation pass.

## 2. Deterministic offline fixtures

Create only original synthetic geometry; no EA, third-party CC, or competitor-derived mesh or texture needs to ship in the repository. Store vertices, triangles, attachment indices, authored root positions and expected classifications as versioned fixtures. Use fixed seed, fixed units (metres or explicitly documented normalized head radius R), fixed timestep, scripted pose timeline, known mesh IDs and bounded tolerances. Never derive expected output from the function under test.

| ID | Fixture / stimulus | Acceptance |
|---|---|---|
| F01 | Rooted straight strand, no motion at rest, then gravity | Root anchored, tip settles below root; no growth, NaN, drift |
| F02 | Curled strand / braided clump in moving head frame | Rest-shape/tether orientation preserved; curls not straightened by solver |
| F03 | Two independent ponytail islands sharing a scalp | Independent motions; no spanning constraint joining different tails |
| F04 | Alpha cards with coincident duplicated UV/normal seam positions | Seam copies receive consistent geometric displacement; original UVs, seam identity, indices/layout unchanged |
| F05 | Cap, short cropped hair, bun, painted scalp and hair fused to head | Legitimate near-scalp/ambiguous geometry remains still; no scalp displacement |
| F06 | Hair with separate rigid bow, bead, clip or hat island | Non-hair static or explicitly rigid attachment; no bending rigid components |
| F07 | Mixed hair/accessory/material with ambiguous geometry; misleading two-tone texture | Never infer root weighting blindly from diffuse color, alpha or head bone weights; native fallback or supported bounded tip-only profile |
| F08 | Neck, shoulder and raised-arm proxy collisions; head scaled wider/taller | No sustained penetration under scripted moderate motion; no runaway force when starting in overlap |
| F09 | Identical geometry bound to two Sims, opposite head turns and separate outfits | No state bleed; interleaved execution equivalent to separate execution |
| F10 | Outfit/form/LOD transition, resource ID reused, deactivation/reactivation | Stale tasks discarded, old resources never mutated, new attachment state resets or validated remaps |
| F11 | 15/30/60/120/144-Hz render schedules over same fixed-step pose | Equivalent root and materially equivalent trajectory within tolerance, no FPS-dependent stiffness |
| F12 | Pause, load, teleport, abrupt 180-degree turn, dt spike, suspend/resume | Reset/re-anchor or bounded recovery; no explosion or interpolation through stale pose |
| F13 | Invalid mesh (empty/truncated), NaNs/Inf, zero-length edges, invalid indices, huge counts, disconnected/non-manifold geometry, unknown format | Reject or safe deterministic fallback, no crash, OOB access/allocation or writes to original data |
| F14 | One, 10, 30 generated Sims plus high-poly specimen; constrained scheduling | Reuse immutable profiles, independent state, bounded caches/scratch, fair graceful degradation, no queue growth |
| F15 | Native hook absent, unsupported signature, duplicate loader, lost device, late task completion | Original render path continues; detach/disable no dangling callback or altered state |
| F16 | Dry/wet optional state if implemented; exaggerated wind/head acceleration | Clamp forces, settings-off resets vanilla, no accidental skin/non-hair wetting |

### Initial engineering thresholds (planned, not measured)

These numeric thresholds are proposed release targets, not physics constants or existing benchmark results. Publish revisions and rationale *before* measuring a changed build.

- Anchor lock: maximum root displacement error <= 0.25 mm in metre-normalized fixtures (or <= 0.25% R when actual scale unverified). Capture R. Preserve unmodified non-hair data bit-for-bit.
- Fixed-step determinism: repeated same executable/seed fixture produces identical selected profile/index/hash and trajectory within 1e-5 normalized units. Cross CPU/GPU/architecture comparisons use explicit float tolerance. Different render schedules at equal simulation time: <= 1% R RMS tip-position difference after resampling, except discontinuities tested separately.
- Ordinary stretch: >= 99% of edges with nonzero rest length within +/- 5%, no ordinary edge beyond +/- 10%; separately report pre-existing degenerate topology. Curved guide rest-bend error <= 15 degrees after settling.
- Collision: for initially non-intersecting fixtures, no sustained supported-proxy penetration > 2 mm (or > 2% R), defined across two consecutive simulation samples. Starting overlap settles rather than explodes; report residual and settle time.
- Rigid accessory pairwise distance relative error <= 0.5% where separated and supported, or explicit native fallback. Seam position split <= 1e-5 normalized units at welded/coincident positions.
- Numerical: zero non-finite positions, normals, velocities or solver outputs. Bound velocity and displacement; after teleport/reset, stale generation must not apply. Fail closed if bounds, indices, frame/generation or anchors are invalid.
- Resources: 1,000 create/destroy/rebind cycles; zero leaked mod-owned buffers/COM references, callbacks, outstanding jobs, altered original state or growing scratch. Verify generation fences after disable/re-enable. Reject oversize fixtures before allocation.
- No sustained I/O on render/game thread. Instrument calls for zero blocking GPU readback, synchronous package parse, blocking worker wait, per-frame log/asset scan or mutation of game-owned GPU buffers. Mod-owned upload buffers; restore native bindings/state after modified draw.
- If fixture cannot be expressed in current code API, mark NOT RUN or missing implementation and retain it as unresolved.

## 3. Actual TS4 native compatibility matrix

Record OS build, graphics driver, GPU, CPU, RAM, exact game version/executable hash, backend, loader/addon version, resolution, quality options, FPS limit/VSync, save snapshot, packs, mod manifest and scenario ID. Primary user rig: i9-13900K, RTX 4090, 64 GB RAM. A different machine/build is separate compatibility evidence. Keep 60 Hz and 144 Hz recordings if practical; test owned game and legally obtained content only.

### Isolation and test assets

1. Prepare disposable local game-user directory or test profile and save. Verify expected packs loaded; never save real user slot in missing-content setup. Copy only selected CC into scratch. If user-authorized read-only mount/symlink is essential, never write, clean, migrate or delete through it, and remove only temporary mount/symlink afterward. Hash protected file inventory before/after. Never package privately obtained CC, game files, saves or third-party binaries with deliverables.
2. Record controlled fixtures and provenance for: EA Maxis loose/long straight, CC Maxis Match, dense Alpha cards, ponytails, dual tails, braids, curly/afro, bob, cropped hair, bun, space buns, painted scalp, clips/beads/bows, hat with separate hat-cut hair LOD, fused hat/hair, unusually high-poly CC, historical rigged animated hair. Include asymmetric/facial accessories and layered accessory hairs where possible.
3. Cover infant, toddler, child, teen, adult, elder, both body-frame variants, body presets/morph extremes, head/face sliders and alternate occult forms where present. Human/vampire normal/dark, mermaid land/swim, spellcaster, alien disguise, werewolf, fairy and other available forms. Unsupported class must stay native. Unavailable packs/ages NOT RUN, not false negatives.
4. At least 5 EA + 10 distinct CC meshes across categories for initial compatibility; target 30 QA meshes before broad beta claim. Swatches sharing a mesh do not count as distinct mesh coverage. Report exact tested count; never infer all CC support from a sample. Owner CC remains private.

### In-game scenarios

| Gate | Scripted operation | Expected evidence |
|---|---|---|
| N01 | Cold launch fresh profile; addon on supported DX11 patch | Native loader/frame handshake, no crash; correct version/backend |
| N02 | CAS idle, slow/fast rotation, zoom, facial/body sliders | Roots follow skull, loose lengths respond. Camera-only movement doesn't act as head movement |
| N03 | Live walking, running, stop/start, turn/lean, sit, dance, raised arms | Root attachment, lag, settling, shoulder/chest/arm collision, style-appropriate motion |
| N04 | CAS-to-Live, Live-to-CAS, outfit, swatches, hats, hair replacement, occult form and frame switch | No stale hair, no unrelated geometry effects; original shader/material/morph preserved |
| N05 | Camera distance sweep through actual LOD0-3 where present | No sudden jump; hidden LOD stays hidden; validated change or smooth reset; note absent LODs |
| N06 | Same hair on different Sims with different poses; 1/10/30 visible Sims | No state cross-talk; bounded budget and graceful degradation |
| N07 | Pause/resume, 1x/3x, loading-screen, teleport, alt-tab, resize/minimize/restore, resource/device recreation | No duplicated physics time or corruption/crash; reseed/fade-in or exact static fallback |
| N08 | Alpha close-up, thick braids at shoulder, hats/accessories; body physics/ReShade coexistence | No unrelated visual change, no bent supported rigid attachments, uncertain profile native; record exact mod/load order |
| N09 | Disabled while moving, plugin absent, unsupported patch, malformed/unknown geometry, missing identity, overloaded worker | Vanilla draw, reason visible if appropriate, no stale displaced vertex, crash or indefinite wait |
| N10 | Optional wet hair: rain/swim/dry; optional gust; disable | Supported hair only changes, wet/dry resets on switch, no skin darkening/other material change |
| N11 | Save test slot, quit, remove only project addon, reopen save | Expected hair/outfits/occults intact, native behavior restored, no required addon dependency |
| N12 | 60-minute soak, busy lot, repeated CAS/Live transitions | No crash, leak, growing jobs, error spam or stalled frame; memory/perf after warm-up |

Capture actual matched camera/lighting poses and short video/GIF for each tested phenotype and transition. No synthetic visuals passed off as native capture. Include frame IDs and native trace showing actual CASP/GEOM identity or verified equivalent. Adjacent frames of nondeterministic game are not pixel-equality evidence: hold deterministic reference pose/settings where possible. Mask changed pixels by hair region; if pose cannot be held constant, label qualitative comparison and report numerical telemetry separately.

## 4. Frame-time A/B protocol

Use a verified Windows build of [PresentMon](https://github.com/GameTechDev/PresentMon) or equivalent native present-event trace and keep raw CSV. Record CPU/GPU timestamp data, private working set and VRAM; avoid overlay/recording overhead during timed runs or keep it identical across arms. Report GPU busy time, FPS, p50/p95/p99 frame times, 1% low, 50/100/250 ms stall buckets, solver rate, CPU submission time, memory, fallback count and queue depth.

- **A0 stock:** no new hair addon; stock game + identical fixture save/configuration. If existing host normally present, record actual baseline.
- **A1 installed-disabled:** same native wrapper/ReShade host and addon loaded, effect disabled. Controls loader, classification and hooks.
- **B installed-enabled:** candidate build and settings pinned, matched camera/movement/assets/visual pipeline.
- **C comparator:** Sway Hair 1.0 beta separately installed only for authorized controlled baseline, never active concurrently with candidate.

Cold/startup and warm/stable tests are different. Warm each arm >= 30 seconds, capture >= 60 seconds per repeated scenario, 5 paired runs in balanced order (ABBA/BAAB); retain individual runs and paired median, not fastest run. Include one uncapped scene to expose cost and 60/144 Hz capped scene to expose missed refresh/stutters. Test low baseline load, heavy Alpha, multi-Sim and overload scenes. Separate cold CAS catalog/load and warmed render steady state. First-time preprocessing must not block game/render thread; record time until interactive, stall counts and trace against matched stock/disabled baseline.

### Proposed release performance gates (not measured)

| Metric | Target |
|---|---|
| A1 vs A0 warmed | Paired median p95 delta <= 0.25 ms; no repeated new stalls attributable to addon |
| B one visible Sim vs A1 | p95 delta <= 1.0 ms AND <= 3% baseline p95 where feasible; report both. No silent waiver: improve budget or explicitly revise target with evidence |
| B 10 visible Sims | p95 delta <= 1.5 ms and <= 5%; report active update count/rate and fallback distribution |
| B 30 visible Sims / stress | p95 delta <= 2.0 ms and <= 8% with documented adaptive quality; no growing backlog/freeze, publish degraded/static counts |
| p99 and spikes | No repeatable candidate-only stalls > 50 ms; zero candidate-induced > 100 ms. Report baseline spikes and all runs |
| Cold CAS/load to interactive | Median increase <= 3% or 100 ms (whichever smaller after repeated matched runs); separately attribute first preprocessing. No repeated candidate-only > 100 ms hitch |
| Memory | Initial mod-owned solver+profile+upload <= 256 MiB RAM and <= 128 MiB VRAM in 30-Sim stress; cap/degrade gracefully. Stable within 5% after warmup during 60-min loop; distinguish engine/driver caches/mod-owned counters |
| Numerical/fallback | Zero NaN, native resource corruption, unrelated alterations or root drift beyond threshold; disabled/native fallback no persistent deformation |

Measure every target under stated conditions before claiming performance. Treat regression as open; don't hide it behind means. A faster build that clips, stretches, lowers visual settings, removes classes, or silently skips work does not meet zero-loss acceptance. Report adaptive update-rate changes and static fallback.

## 5. Sway Hair benchmark and honest differentiation

Primary comparator: [Sway Hair 1.0 beta creator page](https://marsiellia-cc.github.io/sway-hair.html), [public announcement](https://www.patreon.com/marsiellia/posts/marsiellia-sway-179514033), [author terms](https://marsiellia-cc.github.io/terms.html). Author reports Windows DX11 with ReShade 6.9.1+ full addon support, automatic CAS/Live movement for EA/CC Maxis Match and Alpha, shoulder/clothes/arm collision, hats, presets, optional wet hair. Near-skull hair anchored; infants/toddlers/pets excluded; integrated clips/beads bend, alpha cards intersect, thick hair may clip clothing; body-physics compatibility untested. Physics reportedly runs off-frame and updates less often in crowds, but no controlled frame-time result published. These are **reported features/limitations**, not measurements.

Only use original author-approved distribution as a separate comparator on a disposable native profile; don't inspect/decompile proprietary binary, bundle, alter, or reuse code, art or outputs. No external communication, download or install unless authorized. Record exact file hash, build and supported patch; if unavailable/mismatched comparator NOT RUN. ReShade and public addon API are separate open-source components. No affiliation implied.

Compare A1/B/C on same sampled hairs, poses, host/optional wet setting and motion strengths; no simultaneous duplicate deformation. Use published C claims only as exploratory tests until observed. Assess inertia, anchors/rigid detail, shape, collisions, card seams, hats, LODs, occult/state change, hot toggle, update rates and native frame timing. Claim "better than Sway" only for a named measured case and metric with uncertainty, tradeoffs and losses; unsupported groups remain in denominator.

OpenTS3 [developer demo](https://www.reddit.com/r/Sims3/comments/1xqoe0l/this_got_flagged_for_mature_content_on_tumblr_so/) describes automatic mobility using existing TS3 recolor data plus scalp distance, with distance-only fallback. [OpenTS3](https://opents3.com/about/) reports private source and no public download. Conceptual prior art, not TS4 proof or code source. Don't claim identical TS3 root-channel semantics exist in TS4.

## 6. Coverage and release receipt

One row per distinct hair mesh identity × LOD × supported Sim category × scenario. Record local resource identity, name/creator if authorized, style, game/renderer version, classifier confidence, result, fallback reason, visual/trace IDs, notes. Deduplicate mesh IDs across swatches; keep private owner CC inventory private.

Suggested status fields: DYNAMIC_PASS, RIGID_EXPECTED, BOUNDED_PROFILE_PASS, FALLBACK_SAFE, FAIL, NOT_RUN, BLOCKED. Intended-rigid is correct native behavior, not dynamic pass. Separate requested/tested coverage for hair families, LODs, age, frame/form, mode and budget tier.

- Inventory N distinct discovered meshes (discovery failures counted): animated pass X, intended rigid Y, native fallback Z, failure F, unsupported/missing identity U, not tested T. Report denominators, avoid double counting; no 100% animation if fallback exists.
- Automatic supported appearance rate = dynamic + bounded passes among tested eligible dynamic meshes; separately report safe fallback and unclassified/unsupported. Sample coverage is not universal proof.
- Publish hardware-specific metrics with per-run rows, actual patch, quality settings, version/date/raw CSV. Adaptive crowd budget claims must state effective update frequency and number of active/degraded/fallback Sims.

## 7. Fail-safe / rollback requirements

- Failed profile, resource mismatch, unknown patch/layout, missing/stale worker result, disabled setting, memory pressure, invalid numbers or absent loader emits original native render. Never suppress native draw or substitute another Sim's buffers. Mod-owned resources only; reset generations during switch. Optional wet-hair companion must not make save loading depend on project files.
- Automatic bounded recovery; one diagnostic per distinct failure reason rather than frame spam. Master bypass and per-hair safe exclude. No restart needed where safely supported; no live-unload claim unless tested.
- Verify copies: snapshot hashes and inventory before test installation; rollback removes only project-owned files and temporary mounts, preserves separately installed mods, ReShade presets, original executable. Reopen test save, confirm vanilla hair without candidate. Unknown files remain untouched. Never wipe user Mods, saves, game cache or entire ReShade install.
- Keep rollback manifest of owned/original paths, build hashes, steps, after-state and cleanup result. Never save test changes into original user slot.
- Offline-only source/harness = experimental preview; do not claim native TS4 working, all hair supported, or faster than Sway until exact-patch native gates and receipts support it.

## 8. Current actual results ledger

At creation only published prior art and official patch number are evidenced here. No local game execution, image capture, performance measurement or native compatibility verdict was performed for this document.

| Gate | Actual / status | Evidence |
|---|---|---|
| EA official current published patch | 1.130.87.1020 PC, Dec 16 2026 | EA patch notes above |
| Local installed patch / DX11 | NOT RUN | Requires verified environment |
| Offline deterministic fixtures F01-F16 | NOT RUN in this QA document | Record harness receipts independently |
| Native Windows D3D11 synthetic harness | NOT RUN | Attach build/log/trace |
| Native TS4 N01-N12 | NOT RUN | Requires current game + disposable save/Mods |
| A0/A1/B/C paired timing | NOT RUN | Raw traces required; no speed claim |
| Hair coverage and rollback | NOT RUN | Record asset identities and manifest hashes |

Update ledger as verified tests land. Preserve failures and incomplete scope, not marketing claims.
