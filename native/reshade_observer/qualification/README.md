# Draw qualification and detached post-skin test

R4 is an opt-in ReShade 6.9.1 API 21 observation add-on. It returns false for all cancelable graphics calls. Run it alone through the reversible QA host. It does not attach to a game automatically, replace draws, consume user profiles or install any game files.

Build with CMake on Windows x64 using `native/reshade_observer/qualification` as source, e.g. `cmake -S native/reshade_observer/qualification -B "$Build" -G "Visual Studio 17 2022" -A x64`, then `cmake --build "$Build" --config Release --parallel 1` and `ctest --test-dir "$Build" -C Release --output-on-failure`. Run `python -B native/reshade_observer/qualification/test_match_uploads.py` to verify negative controls.

## Evidence interpretation

* `TS4HP_R4_HEALTH` reports presentations, indexed recording calls, submitted samples and constant-buffer provenance. A shader registration is independent of its use in a draw.
* `TS4HP_R4` includes the presentation ordinal plus one at recording time, deferred flag, draw arguments, shader SHA-256, exact layout match, index, vertex and VS constant buffer bindings. Each buffer reports generation, last observed update, width, offset, total bytes and provenance. Provenance 1 is initial data, 2 immediate CPU update, 3 deferred CPU update, 4 Map and 5 copy. A zero indicates unknown. Only full CPU-provided initial or update data is inspected. The observer never reads write-only mapped memory and never reads back game resources.
* The diagnostic filters by blend semantics, an exact matching vertex shader or 36-byte stride. None establishes identity. At most 768 samples are logged. The 2048-entry direct sampling table cools each slot for 1200 presents. A 64 MiB cumulative budget bounds index digest and candidate vertex-mask work, with at most one final 1 MiB buffer beyond the threshold. Table collisions, contention, partial updates, maps and unavailable inputs can leave data missing.
* `submitted_pose` concerns a CPU payload at recording time only. Deferred submission order, execution, actual joint ownership, object association and all passes require separate evidence. A sample can never authorize mutation. `match_uploads.py LOG PRIVATE_RECEIPTS_DIR SOURCE_JSON` compares complete uploads against local EA and CC evidence. It rejects duplicate and unrelated signatures, partial or instanced draws and mismatched extents. Its strongest result is a static candidate.
* Sway 1.0 beta's local native file contains seven structurally valid DXBC shader containers, five pixel and two geometry stages. One geometry input includes primitive ID. The supplied archive contains compiled code and no loose native or HLSL source. These observations motivated a separately authored geometry-stage test. They do not establish how the other mod uses its shaders, and no Sway files are dependencies.

## Detached WARP fixture

`post_skin.hlsl` consumes a verified triangle-list corner map and per-vertex world-space corrections downstream of the original skinning stage. It projects the additional displacement as a direction, updates the camera-minus-position vector, and accepts explicit normal and tangent corrections. It requires the actual stage contract, all corners, current world-to-clip matrix, matching camera conventions, verified finite deformations and exclusive geometry-stage ownership. The observer does not load this stage.

The Windows test supplies the currently installed VS924 and VS978 through the existing External CAS library in memory. It compares captured D3D11 WARP stream output with a zero correction and with shared-vertex corrections. It uses a synthetic two-joint fixture and fixture-only proof flags. Stream readback and synchronization are confined to this detached test. No original shaders or graphics resources are distributed.

The following commands assume explicit paths for the existing External CAS debug dependency directory and matching Rust library, current TS4 shader file, Windows SDK FXC and unused private evidence path. Use the toolchain matching the existing library.

```powershell
$Source = "native/reshade_observer/qualification"
$Core = (Resolve-Path "rust/target/release/ts4_hair_physics.dll").Path
cmake -S $Source -B $Build "-DTHP_DEFORM_IMPORT_LIBRARY=$Core.lib"
cmake --build $Build --config Release --target warp_fixture --parallel 1
& $Fxc /T gs_5_0 /E main /WX /Ges /Fo "$Build/Release/post_skin.cso" "$Source/post_skin.hlsl"
rustc +1.99.0 --edition=2021 --cfg warp_test --extern "external_cas_shader=$Rlib" -L "dependency=$Deps" -L "native=$Build/Release" "$Source/stage_metadata.rs" -o "$Build/Release/test_stages.exe"
& "$Source/verify_warp.ps1" -Release "$Build/Release" -Precomp $Precomp -Core $Core -Evidence $Receipt
```

Only the R4 add-on is a test-host input. Keep WARP DLLs, helper executables, private receipts, local game files and diagnostics out of any playable package.

