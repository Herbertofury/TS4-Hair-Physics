# TS4HairPhysics direct diagnostic

This x64 DLL starts on an explicit call from the mod script inside the supported game process. It has no graphics proxy, external controller, key hook or presentation interception. The optional tool window and persistent settings link directly into the same DLL with `THP_MENU=ON`.

The packaged engine exposes a versioned x64 function table. The QA script
verifies the table size before starting observation. Observation mode
does not manufacture a renderer owner or issue replacement draws.

## Build

Use an existing verified MinHook v1.3.4 directory. The shared Apex NativeOverlay source directory is compatible. CMake compares all consumed files against the pinned manifest. Redistribute the full notice in MINHOOK-LICENSE.txt with any distributed binary.

```powershell
cargo rustc --manifest-path rust/Cargo.toml --release --locked --lib -- "--remap-path-prefix=$HOME=/local" "--remap-path-prefix=$pwd=/src"
cmake -S native/dx11 -B $Build -G 'Visual Studio 17 2022' -A x64 "-DTHP_MINHOOK=$MinHook" "-DTHP_FXC=$Fxc" -DTHP_MENU=ON -DTHP_HISTORY=ON -DTHP_ENGINE=ON
cmake --build $Build --config Release --parallel 1
ctest --test-dir $Build -C Release --output-on-failure
```

The script loads only TS4HairPhysics.dll. The standalone WARP executable is a separate test build. The optional `direct_stage_test` verification DLL is also test-only. Build its `installed_stage.rs` runner against the existing External CAS shader reader using the matching Rust compiler and library search paths. Pass the explicit installed PRECOMP path and stage 924 or 978. The reader keeps original shader code in memory. Each test device verifies unchanged triangle counts and command-list execution without duplicate observation. The installed-stage fixtures also require distinct skin fingerprints after actual CPU pose updates.

## Packaged engine

The worker prepares each profile from the resolved CASP, GEOM, rig, scalp
and exact indexed streams. The renderer holds one session per instance.
The independent native producer must supply a complete current scene,
client roster, sampled actor positions, joint rows, commands, shader
and constant-buffer evidence through the interface in
[engine_api.hpp](engine_api.hpp). Stage and resource revisions are checked
before dispatch. The producer reserves execution order and keeps resources
and the witness valid through the last pass. The primary must execute before its consumers.
VS933 and VS992 can produce motion directly. The VS931 shadow pass can
also produce motion for a matched VS992 consumer when the complete
index, base and morph streams, world transform and active joints agree.
This pair requires both command reservations before simulation starts.
Order is determined by list execution, even if the consumer is recorded
first. Other shadow producers and VS658 remain unqualified.

The return codes for issuing a draw are 0 for untouched, 1 for submitted
and 2 for submitted with a restoration error. Only 0 permits the original
draw. An invalid packet on the GPU passes through the original attributes
during that single submission. The producer must serialize retirement,
discard a session after unsuccessful issuance and recreate it on owner,
outfit, form, device, profile or topology changes. Profile creation and
scene verification allocate worker memory. Never run them in a draw callback.

The game-side observation path still lacks an independent current actor and
command producer. Historical copies and script outfit observations cannot
supply that evidence. The detached package test loads the actual pinned DLL,
uses the installed VS992 and optional VS931 in memory and compares measured root and tip pixels
with a control on the D3D11 software device. It uses a synthetic actor and
camera, tagged fixture UVs, and a separated capsule. It cannot qualify game
ownership, visuals or gameplay timing.

## Ownership and evidence

* Startup checks the exact supported game image and locally qualified Microsoft system D3D11 implementation. It compares SDK-named method entries from an owned probe device with the unmodified system image before using the existing Apex MinHook technology. Unsupported OS or game file hashes keep observation off.
* Optional logging accepts only a new ordinary `TS4HairPhysics-<pid>-<time_ns>.log` under the owned profile directory. Pass null for no log. A dedicated writer drains bounded sample storage. Stop disables observation and closes the writer. The module and pass-through callbacks remain resident until normal process shutdown.
* `THP_DRAW` reports draw arguments, observed vertex shader digest, buffer identity candidates, CPU-supplied index digest, joint occupancy candidate and context-local world and skin fingerprints when the known stage and corresponding upload are available. `THP_EXECUTED` associates a sampled recording with its command-list execution. A deferred recording alone does not establish submission. GPU history capture is off by default.
* For VS slot 0, explicit D3D11.1 ranges are reported in bytes, converting the first and count fields from 16-byte shader constants. Only a fully covered, current 3024-byte pose in a CPU-supplied payload can produce a pose fingerprint. The log distinguishes initial, original API update, extended API update, active Map, paired Unmap and copy as provenance codes 1 through 6. Map types use the SDK order of read, write, read/write, write-discard, write-no-overwrite. The observer never reads mapped memory.
* Bounded tables can miss data through collisions, resource creation before module load, unobserved APIs or address reuse. All diagnostic calls forward the native draw unchanged. Vertex stride and fingerprints do not identify a hairstyle, Sim, form, rig or pass. The independent post-skin backend remains gated by those proofs.

This project adapts the owner's Apex NativeOverlay system-target validation and lifecycle approach. It does not link the overlay, its proxy, input or presentation code. The MinHook revision and source hashes are in UPSTREAM.json. The independent pose contract in `../post_skin/pose_contract.hpp` derives from the verified External CAS installed-shader metadata reader.

## Optional historical diagnostics

For isolated QA, `-DTHP_HISTORY=ON` plus an explicit private log enables historical fingerprints. The queue captures a single 3072-byte VS slot-0 range and bounded IB, VB0, morph VB and optional CB1/CB4 slices. Each deferred recording copies into owned scratch. A successful Finish pins the returned list until its matching execution, retirement or expiry. Only after execution is the scratch copied into separate staging. A later immediate-context service makes at most one `D3D11_MAP_FLAG_DO_NOT_WAIT` attempt per channel per lane per service tick. Busy staging remains owned until retired. Hashing and logging run on the worker. No raw mesh or constant-buffer bytes go to the log.

`THP_HISTORY` always reports `current=0 identity_unqualified=1`. Its delay is in 16 ms clock buckets. It neither establishes a presentation nor qualifies input for a current-pose draw. A zero owner generation means the creation was unobserved. Missing optional streams have zero bytes. Up to four recording contexts, four in-flight draws per context and 256 sampled requests bound this diagnostic. The collector can miss events under contention or when the quota is reached.

The dedicated `async_pose_warp` CMake project verifies exact mapped-write ranges and all six channels on an owned test device. The integrated `history_tests` CTest target additionally verifies the full direct callback chain. Test-only event waits and frame pacing never run in the game DLL.

