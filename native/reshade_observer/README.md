# Supported ReShade DX11 observer

Clean-room observer using official ReShade 6.9.1 API 21, with exact SDK source checksums in `SDK-SOURCE.json`. This is a standalone optional x64 add-on for an existing supported full-add-on ReShade host. It is **not** a graphics proxy, loader, or actual hair deformation adapter. No Sway proprietary binary or implementation is reused.

```powershell
cmake -S native/reshade_observer -B out/reshade-observer -G "Visual Studio 17 2022" -A x64
cmake --build out/reshade-observer --config Release --parallel 1
```

Result: `out/reshade-observer/Release/ts4hp_reshade_observer.addon64`. Do not replace existing host proxies; use the official existing host's add-on mechanism under supported installation and rollback custody. Never load in a protected/unsupported runtime. No game launch or installation is performed by CMake.

Actual acceptance log markers: `TS4HP_OBSERVER_API21_HOST_REGISTRATION_OK_DRAW_MUTATION_DISABLED`, `TS4HP_OBSERVER_API21_ACTUAL_DX11_DEVICE_OBSERVED_NO_DEFORMATION`, `TS4HP_OBSERVER_ACTUAL_INDEXED_DRAW_BINDINGS_OBSERVED`, `TS4HP_OBSERVER_ACTUAL_DX11_PRESENT_OBSERVED_NO_DEFORMATION`. The observer records anonymous draw arguments and aggregate counters only; both draw callbacks return false unconditionally. It never maps/readbacks a buffer, changes graphics state, issues another draw, or writes game files. Try-lock contention drops observations rather than delaying game draws. Binding observations do not establish hair selection or safe deformation.

Full deformation gate: prove exact active Sim/mesh/rig/material/outfit/occult/LOD/pose/topology/device identities, mapped position/normal contract and evaluated vertex order, authoritative skin/morph coordinate space, every required hair pass, exclusive ownership and body-physics interop, then prove exact original-vs-replacement rendered outcomes and performance. `rust/src/native_draw.rs` provides the host-side transactional contract, but it is not activated by this observer. A generic indexed draw is not a hair draw and must never qualify it.
