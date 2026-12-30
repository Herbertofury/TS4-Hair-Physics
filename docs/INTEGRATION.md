# Native integration contract — automatic hair physics

**Status: design / integration gates, not game support.** This component may run
synthetic harnesses on a native Windows device, but neither a successful DLL
build, an external renderer, nor a successful add-on registration proves hair
animation in The Sims 4. No current installed game, running process, actual
render ownership, current patch shader family, or native coexistence is
qualified by this document. No changes to Apex, Accelerator, External-CAS,
the game installation, saves, or mods were made in this audit.

## 1. Reuse evidence without importing unqualified behavior

Read-only audit of these user repositories (main as observed, GitHub source
links; versioned evidence and file hashes below):

| Repo / evidence | Reusable* | Not established |
| --- | --- | --- |
| [TD1-Occult-Hybrid-Apex overlay build/installation](https://github.com/Herbertofury/TD1-Occult-Hybrid-Apex/blob/main/NativeOverlay/README_BUILD_AND_INSTALL.txt), [CMake](https://github.com/Herbertofury/TD1-Occult-Hybrid-Apex/blob/main/NativeOverlay/CMakeLists.txt), [source recovery](https://github.com/Herbertofury/TD1-Occult-Hybrid-Apex/blob/main/SOURCE_RECOVERY_STATUS.md) | x64 DX11 loader compatibility checks, render/UI versus game-thread separation, passive hidden mode. Its existing D3D11 proxy owns the native entrypoint and its overlay is UI-only. | Hair identification, deformation, or safe coexistence with another competing proxy. Actual proxy C++ main source is not mirrored: `NativeOverlay/Source/TD1ApexD3D11Proxy.cpp`, 51,297 bytes, recovered SHA-256 `3d9a7b28dead101cb9f480384c611904a3bd55614099507929a8742361fcfbac`. Do not recreate/assume that code. |
| [Apex native bridge](https://github.com/Herbertofury/TD1-Occult-Hybrid-Apex/blob/main/Source/TD1OccultNativeBridge.c), [DX11 import verifier](https://github.com/Herbertofury/TD1-Occult-Hybrid-Apex/blob/main/NativeOverlay/verify_ts4_dx11_imports.py) | Small C ABI and explicit importer checks; wrapper covers `D3D11CreateDevice` and `D3D11CreateDeviceAndSwapChain` according to the overlay README. | Bridge is occult policy, not a mesh API. An import match is not runtime proof. |
| [TS4-Accelerator runtime](https://github.com/Herbertofury/TS4-Accelerator/blob/main/runtime/src/dllmain.cpp), [native boundaries](https://github.com/Herbertofury/TS4-Accelerator/blob/main/wiki/Native-Loading-Boundaries.md), [runtime audit](https://github.com/Herbertofury/TS4-Accelerator/blob/main/docs/RUNTIME_AUDIT_2026_10_11.md), [test README](https://github.com/Herbertofury/TS4-Accelerator/blob/main/runtime/tests/README.md) | Explicit observation/activation separation, checked provenance and bounds, ownership-scoped fallback, native readiness-handshake pattern. | Resource/path redirection and synthetic launcher/host tests are not a hair/render adapter. No need to use its injector, modify its runtime or claim current-game qualification. |
| [External-CAS assets](https://github.com/Herbertofury/External-CAS/tree/main/native/assets), [character](https://github.com/Herbertofury/External-CAS/tree/main/native/character), [animation](https://github.com/Herbertofury/External-CAS/tree/main/native/animation) | Read-only DBPF, CASP, GEOM, RIG, GPU vertex interpretation and version-aware binding/deformation. Exact source identity and palette are mandatory. | These are external tools, not authoritative live visible-Sim identity, selected GEOM/palette, morph or post-skin pose events. |
| [External-CAS bridge](https://github.com/Herbertofury/External-CAS/tree/main/bridge), [link controller boundary](https://github.com/Herbertofury/External-CAS/blob/main/native/link/README.md) | Game-thread selection/identity, revision tickets, bounded queue and stale observation rejection. | Selection is not all rendered Sims. Actual native game writes are unqualified and explicitly disabled; no qualified all-Sim, explicit occult-form or render-pose read contract provided. |
| [External-CAS DX11 render research](https://github.com/Herbertofury/External-CAS/blob/main/docs/engine/SIMSKIN_DX11_20261112.md), [original vertex contracts](https://github.com/Herbertofury/External-CAS/blob/main/docs/engine/ORIGINAL_VERTEX_CONTRACTS_20261112.md) | Exact locally observed shader metadata, input declaration packing and scale, per-stage resources, ordered passes, offscreen GPU comparison method. | No current-game hair renderer qualification, no skin-family-only shortcut, no inherited render state assumptions. |

*Reuse architecture/interfaces after license and compatibility review. Do not
copy unlicensed assets, proprietary shader bytes, private resource captures or
disassembly. External-CAS format ports include GPL-3.0-or-later source and
attribution; see [THIRD_PARTY_NOTICES.md](https://github.com/Herbertofury/External-CAS/blob/main/native/THIRD_PARTY_NOTICES.md).
A built artifact must fulfill applicable notices/source obligations or use an
independently implemented, compatible parser/explicit external interface.

### Precise historical evidence, not a permission list

External-CAS documented TS4 **1.129.39.1030** on 2026-11-12, PRECOMP SHA-256
`62ffab0f85c3af8ace5a375c968216d1ada2b1c9c2d18f32aa4b25d250a0b101`. A
controlled offscreen D3D12/D3D11On12 fixture on an RTX 4090 executed original
SimSkinCAS VS924/PS3051 for 256 pixels and a shared-depth 512-pixel fixture at
maximum absolute error `7.450580596923828e-09`. Both evidence records have
`game_contacted: false`, and native GEOM packing, material construction,
renderer selection and complete CAS rendering remain unqualified:
[original-stage receipt](https://github.com/Herbertofury/External-CAS/blob/main/native/render/evidence/original-stage-qualification.json),
[shared-depth receipt](https://github.com/Herbertofury/External-CAS/blob/main/native/render/evidence/shared-depth-qualification.json).
The existing [on12 geometry adapter](https://github.com/Herbertofury/External-CAS/blob/main/native/render/src/on12/geometry.rs)
implements a 36-byte packed vertex contract and a bounded 60-entry palette for
the selected SimSkin stages; it is not a universal TS4 GEOM or hair decoder.
The vanilla game renderer need not use this exact layout. SimGlass/simglassCAS
are separately identified families, and hair alpha/translucency/permutation
selection remains unqualified. Do not adapt the external [preview WGSL](https://github.com/Herbertofury/External-CAS/blob/main/native/app/src/viewport.wgsl)
as if it were the original render stage; its normalization/material behavior
differs from the specific source shader contract.

[Animation validation](https://github.com/Herbertofury/External-CAS/blob/main/native/animation/VALIDATION.md)
records 14 Windows tests, a 165-bone rig, four locally installed CLIPs, 11,592
decoded records and 42,648 numeric components matching a float32 decoder;
11,880 sampled palette components agreed within 1.431e-6. Forty-seven control
channels, events and IK were not applied. This establishes a numerical
external pipeline, not native pose timing or in-game bone/shader selection.

## 2. Read-only identity pipeline — no guessing

The adapter should qualify a render instance before the existing standalone
hair core gets any data.

1. **Asset inventory.** In a user-selected read-only installation/profile,
   enumerate DBPF and resources by full type/group/instance (TGI), provider,
   resolved override precedence and content hash. Follow verified CASP LOD
   links and body-part semantics (hair, not filename/texture/mesh bounding box
   guesses), using [CASP](https://github.com/Herbertofury/External-CAS/blob/main/native/assets/src/casp.rs),
   [GEOM](https://github.com/Herbertofury/External-CAS/blob/main/native/assets/src/geom.rs),
   [RIG](https://github.com/Herbertofury/External-CAS/blob/main/native/assets/src/rig.rs)
   and [selection](https://github.com/Herbertofury/External-CAS/blob/main/native/character/src/selection.rs)
   as reviewed format/validation references. Resolve a specific mesh group,
   source vertex/index identity, raw weights and bone palette; every used bone
   must resolve uniquely. Retain UVs, normals, tangents, seams/stitch metadata,
   authored weights, original bytes/stride and indices; only position and any
   explicitly qualified corresponding normal/tangent representation may vary.
   Refuse missing, corrupt, ambiguous/duplicate, out-of-range or unsupported
   data. No edits to package resources or source meshes.
2. **Optional semantic context.** An explicitly loaded, read-only game-thread
   bridge can report the current session, save lineage (opaque/local),
   neighborhood/world, household, Sim identity, outfit/form/part revisions.
   [Existing read adapter](https://github.com/Herbertofury/External-CAS/blob/main/bridge/external_cas_bridge/sims4_read_adapter.py)
   uses selected Sim reads; [game-thread dispatcher](https://github.com/Herbertofury/External-CAS/blob/main/bridge/external_cas_bridge/game_thread.py)
   limits work, but cannot preempt a slow game getter. Model its revision and
   identity checks, not an assumption of full world coverage. No default
   network service, polling, write capability or import-time connection.
   Only publish immutable observations at qualified lifecycle edges. A selected
   Sim cannot establish which draw belongs to it, or the identity of nearby
   Sims. A new explicit per-render-instance attribution contract is required.
3. **Draw observation.** Track creation/destruction and generations of device,
   context, mesh resources, input layout and pipeline. Record individual draws
   (ranges/base vertex/instance count), relevant resource binds, constant data
   available in an explicitly supported CPU-visible path, stage hashes,
   LOD and pass identities. Correlate the qualified asset record to the exact
   actual render-instance mesh/pose and material state. Shader hash alone,
   shared mesh pointer alone, draw order, name, screenshot appearance or
   raw object address is insufficient identification. Fingerprints of packed
   vertices/indices must cover the relevant draw range and byte interpretation;
   a hash coincidence or shared buffer across Sims is not unique attribution.
   Treat GPU-only/opaque buffers as unavailable, rather than mapping or
   synchronously reading back game buffers to infer them.
4. **Qualification.** The exact installed build must have allowlisted,
   independently observed shader stage/layout/slot/coordinate/pose contracts
   and complete pass coverage for this hair instance. If the game uses packed
   pre-skin vertices, skinning occurs later, so transform any permissible
   displacement using the verified space/palette, not world delta added to local
   positions. If a qualified post-skin stream or dedicated shader deformation
   seam exists, use that documented exact representation, preserving the
   original input/output signature. Do not assume that every GEOM has a
   separate post-skin buffer. If there is none, remain static.
5. **Per-instance dynamics.** Key state by session, mesh/provider/revision,
   opaque actor instance and generation, device generation, LOD and form.
   Immutable mesh topology may be shared; dynamics may not. Pin roots/scalp
   from verified geometry/rig semantics, and simulate only the identified
   render hair. Use bounded fixed steps, finite checks, deterministic limits,
   and local motion/collision inputs whose coordinate frame is proven. No new
   skeleton bones, rig edits, global game memory writes, save changes, or
   clip/event changes. Unsupported assets and poses retain their original static
   rendering. Coverage counters distinguish supported, deferred, unsupported,
   and ambiguous instead of silently claiming all hair works.

## 3. Patch fingerprint and enable policy

Use a local, versioned allowlist signed/hashed with its evidence manifest.
The condition to *animate* is stricter than the condition to load/observe.
Default on a clean install is off or explicitly diagnostic.

- Record actual game version from the installed executable, x64 PE type, exact
  executable SHA-256 and actual loaded version of any game DLL/API provider on
  which the observed identity/pose contract relies (including the simulation
  DLL where applicable). Record the exact installed `Shaders_DX11.precomp`
  hash, relevant DXBC/pipeline signatures/layout/slots/strides and decoder
  semantics, expected adapter feature level, loader/API/architecture, and
  verified mod/overlay version combination. Do not ship historical shader
  hashes as automatic current-device approval.
- A local user-mod inventory can change independently of the game patch:
  bind each approved hair asset record to package content and override
  resolution, not the game build alone. Revalidate after content/revision/load
  changes.
- Require a complete, schema-known manifest with a match for *every*
  activation dependency plus a runtime ownership/context/pose handshake.
  An unsupported API, invalid fingerprint, absent proof, mismatched loaded
  module, stale instance, unknown pass or changed resource generation selects
  original rendering. No loose wildcard, guessed offsets, memory/proc scanning,
  fallback signatures, silent downgrade, or unverified auto-enable after updates.
  Hash/PE metadata is identity evidence, not by itself proof of safe hooks.
- Reset/invalidate in-memory proof and disable at device reset, process/world
  transition, hot package change, adapter disconnect or conflict. Resume only
  on fresh positive qualification. Cap/rate-limit local diagnostics and state
  budget; an unavailable proof must not cause a frame hitch or endless scan.

## 4. Single graphics owner — ReShade add-on or explicit host seam

Proposed integration route: a separate opt-in native module, for example a
ReShade x64 add-on loaded by an **already-compatible** full-add-on-support
ReShade host, or by a future explicitly agreed adapter exported by the existing
graphics owner. This is not a new proxy and not proof these hosts coexist with
Apex. ReShade registration is only a loading seam; it does not supply semantic
hair identification. Never install or chain another equivalent `d3d11.dll`
or `dxgi.dll`, change existing Apex or ReShade load order, replace system DLLs,
patch EA binaries, inject a loader, or take over another project's hooks.

Primary API references: [ReShade add-on reference](https://github.com/crosire/reshade/blob/main/REFERENCE.md),
[event declarations](https://github.com/crosire/reshade/blob/main/include/reshade_events.hpp),
[D3D11 event implementation](https://github.com/crosire/reshade/blob/main/source/d3d11/d3d11_device_context.cpp),
[official add-on release/support distinction](https://reshade.me/forum/releases/7749-5-0).
Before a build, pin the exact host release/SDK/API compatibility, verify add-on
support through registration and reject unsupported hosts. No automatic host
installation, proxy replacement, unsafe fallback or attempt to bypass restrictions.
Scope is local single-player gameplay only.

Staged implementation:
- **Hostless**: compile a portable deterministic core and native test DLL.
- **Observer**: register only supported resource lifetime/binding/draw events;
  track enough immutable state to prove attribution and state ownership.
  Never suppress, replay or modify a draw during observation.
- **Qualified draw seam**: only after offline and native capture proof, opt in
  to one audited deformation path. Use an extension-owned vertex stream or
  equivalent verified deformation input, on the same device/context that owns
  the original draw. If implementing draw replacement, execute exactly one
  equivalent original draw with unchanged arguments, qualified stream and all
  other state, then restore changed bindings, and only then report it as handled
  to the host. A failed *preflight* returns original unchanged; after executing
  a replacement, never also execute the original. Prevent callback recursion
  using a scoped per-context guard. Avoid cancellation/replay until rollback,
  failure, draw ordering and state restoration are demonstrably qualified.
- **Apex/other graphics mods**: inventory owners before enabling. If a
  compatible existing host cannot safely expose a single audited draw seam,
  remain hostless/observe-only rather than replacing it. Apex's Present UI,
  Accelerator's package routing and External-CAS's independent renderer may be
  entirely unrelated to this seam. Test original existing features separately
  against a baseline before coexistence approval.

## 5. ABI, lifetime, shared devices and frame cost

Use the actual versioned C ABI in this project's public header as the source of
truth; the following are integration requirements, not extra already-implemented
export names:

- fixed-width POD fields with size/version, explicit capabilities and status,
  byte lengths/counts/strides and overflow-checked dimensions; explicit storage
  alignment and coordinate/units; x64 calling convention and test against
  independent native callers. Caller owns read-only input arrays and output
  storage. Do not retain borrowed pointers after calls or throw exceptions,
  allocate/free across DLLs or pass compiler-specific STL/Rust types/COM wrapper
  objects through the portable core ABI.
- One owner of simulation handles and lifetime; opaque generation-safe IDs,
  create/reset/destroy with immediate fail-closed invalidation. Thread and
  reentrancy behavior must be documented and stress-tested. Publish immutable
  snapshots from producer/game thread to render adapter via bounded buffers;
  no blocking on the render or game thread, no unbounded callback work. If
  asynchronous computation is late, preserve a valid frame-consistent snapshot
  or skip animation, not wait.
- Treat a device/context/resource lifetime tuple as authoritative; pointers and
  handles may be recycled. Never pass resources from an independent preview
  device/D3D11On12 context into the game's native context. D3D11 context calls
  require ownership/thread serialization ([Microsoft device/context guidance](https://learn.microsoft.com/en-us/windows/win32/direct3d11/overviews-direct3d-11-devices-intro)).
  Deferred lists and command execution may be on different threads/times:
  unsupported recording/replay modes remain unchanged. Track each actual
  context independently, retain only permitted host references, release owned
  resources on device generation change, and never release borrowed objects.
- No normal-frame GPU readback, `Flush`, synchronous fence waits, repeated
  compilation, package IO, heap allocation or unbounded lock/queue. Prepare
  immutable metadata before render, cache validated layouts, reuse buffers
  with explicit in-flight lifetime. Use checked dynamic streaming appropriate
  to D3D11 and actual ownership ([Microsoft dynamic resources](https://learn.microsoft.com/en-us/windows/win32/direct3d11/how-to--use-dynamic-resources));
  never map or overwrite the original's live buffer. If a ring/budget is full,
  skip the complete affected instance's animation for that logical frame.
  Device loss/resize must release/recreate extension-owned resources without
  retaining game back-buffer refs. Teardown unregisters callbacks and drains
  owned work safely outside loader lock.

## 6. Multipass coherence, CAS and Live Mode

A Sim may render in color, depth/prepass, shadow, alpha/transparent stages,
reflection, preview, thumbnails, and multiple cameras. An identical source
mesh can be used by several characters/outfits and passes. Collect verified
per-frame instance and pass relationships in capture mode before modifying
anything. Compute or publish one immutable displacement snapshot per
logical simulation step/actor/LOD, then reuse the same geometry in all
qualified passes. Multiple draws and swapchains must not advance physics
clock repeatedly. Preserve original shader permutations/materials, draw
ordering, depth, blending, alpha, resource binds, stencil, culling and
topology. If coverage cannot be proven for a whole hair representation, do
not animate it; partial color-only motion can produce detached shadows,
clipped transparent layers or seams. Do not treat unqualified shader or
a second technique as a shadow equivalent (the historical SimShadow VS925
is not a geometric pass). Add explicit cases for layered alpha cards,
crossed ribbons, flat opaque styles, seams, long hairstyles and braids.

CAS selection, CAS preview/galleries and live play do not share a proven
material/pose clock:
- CAS: qualify its actual instance identity, active/preview LOD, rig,
  pose/morph and distinct selected shader families. Hair change, outfit,
  gender/age/frame changes, occult form switch, morph and selection change
  invalidate physics; reset before applying fresh pose. Confirm original
  scalp attachment and no drift on preview/idle/turntable. Other CAS
  panels, face, body and clothing must be unchanged.
- Live: track independently qualified visible instances, not just selected
  Sim. Movement, head turns, walking/running, crouch, sleep, camera distance,
  LOD transitions, loading, teleports, travel, outfit/form changes,
  paused time and resumes require bounded discontinuity handling. Reinitialize
  from the authoritative fresh pose or decline animation; preserve simulation
  clock semantics across pause/time speeds. Unsupported children, cats,
  dogs, forms, hats, accessories or complex meshes remain unchanged and are
  reported; never classify them by visual similarity.

## 7. Native verification gates and evidence receipts

Perform only in a disposable Windows 11 DX11 game profile, with copied or
read-only authorized mods and fresh independent saves. Never delete or alter
the user's main mods, Apex, Accelerator, installed game files or original
assets. Record hashes of inputs and copies beforehand and verify afterward.
No game installation or testing occurred during this documentation task.
Before presenting a native release, require:

| Gate | Proof |
| --- | --- |
| G0 implementation/ABI | Build x64 Release with pinned toolchain/SDK, export/import inspection, independent loader and schema/ABI negative controls; deterministic solver, malformed geometry/pose and bounds tests; two actors same mesh independent, fixed-step, pinned roots, no NaN, budget and reset tests. |
| G1 native offscreen DX11 | Actual Windows GPU host, test own buffers and real draw; enabled animation visibly changes only intended fixture, off/static no-op pixel/geometry match, untouched non-hair geometry and alpha/depth; multi-pass equivalence and exact draw count; unknown input/foreign device/ambiguous identity passes unchanged; context/lost-device/resize/reentrant/teardown tests. WARP separate from hardware, never call a cross-build native execution. |
| G2 installed patch qualification | Actual installed executable/module/PRECOMP hashes and observed host, loader, semantic identity, mesh binding, pose-space and shader/pass map on the exact game build. Demonstrate correct and wrong-ID/unknown-pass matches in observe-only mode with no game changes; qualifying list and failure reasons per asset/scene. |
| G3 actual gameplay | Launch the real current TS4 with isolated profile, compare feature off/on paired camera/pose captures in CAS and Live Mode. At least short, long, braided, Maxis-style, custom opaque and alpha-card hair, multiple identical hair on different Sims, LOD/camera boundaries, hair/outfit/form switches, pauses and teleport/load resets. Unsupported families remain static; verify actor and geometry identity, animated tips, root/scalp attachment, matching color/depth/shadow/alpha, no body/clothes/UI displacement. |
| G4 performance and stability | Same world/save/mods, hardware (record exact CPU/GPU/driver/resolution, game patch and host), fixed camera/inputs/settings, sufficient warm-up and repeat runs with disabled/observe/enabled baselines. Report median/p95/p99 CPU+GPU frame time, 1% lows, CAS/profile load and scene transitions, per-step solver time, uploads, callback/alloc/skip counts and resident memory; no hidden stalls, unbounded queues or steady memory growth over a 30-minute stress session. Establish acceptance budget before benchmark (proposed: p99 total overhead at most 0.5 ms or 3% versus off, measured appropriately). If missed, optimize, do not silently cull assets to pass. |
| G5 coexistence/rollback | Apex overlay hidden+visible, Accelerator standard profile routing, approved ReShade effects/add-ons, CAS/Live repeated transitions. Test each qualified combination against its own baseline, no duplicate proxies. Disable/unload/restart and uninstall only extension-owned files; original game, mods/profile, other hooks, saves and hashes remain unchanged. Unknown build or deliberate fingerprint/identity mismatch disables safely by default. |

Store a redacted receipt for each gate/fixture with timestamp, exact binary hash,
build and platform, fixture hashes, actual test method, pass/fail/skip/unsupported
status, measurable observations and artifact links. Never put proprietary game
bytecode, private CC, save contents, full filesystem paths or Sim names into
public evidence. Maintain a coverage matrix by renderer, mode, game build,
ReShade/host, shader family, asset category and pass; unrun is **unverified**, not
supported. Distribution may identify a portable/synthetic test build, but
"works in current Sims 4", "automatic animation for all hair", native speed or
full-release compatibility require actual G2–G5 evidence for the claimed scope.
A successful build or fixture is no substitute.
