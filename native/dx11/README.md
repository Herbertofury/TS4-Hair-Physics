# TS4HairPhysics direct diagnostic

This x64 DLL starts on an explicit call from the mod script inside the supported game process. It has no graphics proxy, external controller, key hook or presentation interception. The optional tool window and persistent settings link directly into the same DLL with `THP_MENU=ON`.

## Build

Use an existing verified MinHook v1.3.4 directory. The shared Apex NativeOverlay source directory is compatible. CMake compares all consumed files against the pinned manifest. Redistribute the full notice in MINHOOK-LICENSE.txt with any distributed binary.

```powershell
cargo rustc --manifest-path rust/Cargo.toml --release --locked --lib -- "--remap-path-prefix=$HOME=/local" "--remap-path-prefix=$pwd=/src"
cmake -S native/dx11 -B $Build -G 'Visual Studio 17 2022' -A x64 "-DTHP_MINHOOK=$MinHook" -DTHP_MENU=ON
cmake --build $Build --config Release --parallel 1
ctest --test-dir $Build -C Release --output-on-failure
```

The script loads only TS4HairPhysics.dll. The standalone WARP executable is a separate test build. The optional `direct_stage_test` verification DLL is also test-only. Build its `installed_stage.rs` runner against the existing External CAS shader reader using the matching Rust compiler and library search paths. Pass the explicit installed PRECOMP path and stage 924 or 978. The reader keeps original shader code in memory. Each test device verifies unchanged triangle counts and command-list execution without duplicate observation. The installed-stage fixtures also require distinct skin fingerprints after actual CPU pose updates.

## Ownership and evidence

* Startup checks the exact supported game image and locally qualified Microsoft system D3D11 implementation. It compares SDK-named method entries from an owned probe device with the unmodified system image before using the existing Apex MinHook technology. Unsupported OS or game file hashes keep observation off.
* Optional logging accepts only a new ordinary `TS4HairPhysics-<pid>-<time_ns>.log` under the owned profile directory. Pass null for no log. A dedicated writer drains bounded sample storage. Stop disables observation and closes the writer. The module and pass-through callbacks remain resident until normal process shutdown.
* `THP_DRAW` reports draw arguments, observed vertex shader digest, buffer identity candidates, CPU-supplied index digest, joint occupancy candidate and context-local world and skin fingerprints when the known stage and corresponding upload are available. `THP_EXECUTED` associates a sampled recording with its command-list execution. A deferred recording alone does not establish submission. No GPU resources are read back.
* For VS slot 0, explicit D3D11.1 ranges are reported in bytes, converting the first and count fields from 16-byte shader constants. Only a fully covered, current 3024-byte pose in a CPU-supplied payload can produce a pose fingerprint. The log distinguishes initial, original API update, extended API update, active Map, paired Unmap and copy as provenance codes 1 through 6. Map types use the SDK order of read, write, read/write, write-discard, write-no-overwrite. The observer never reads mapped memory.
* Bounded tables can miss data through collisions, resource creation before module load, unobserved APIs or address reuse. All diagnostic calls forward the native draw unchanged. Vertex stride and fingerprints do not identify a hairstyle, Sim, form, rig or pass. The independent post-skin backend remains gated by those proofs.

This project adapts the owner's Apex NativeOverlay system-target validation and lifecycle approach. It does not link the overlay, its proxy, input or presentation code. The MinHook revision and source hashes are in UPSTREAM.json. The independent pose contract in `../post_skin/pose_contract.hpp` derives from the verified External CAS installed-shader metadata reader.

