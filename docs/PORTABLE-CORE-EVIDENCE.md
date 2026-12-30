# Portable core verification — 2026-12-30 UTC

Status: synthetic prototype evidence only; no Sims 4 engine or asset tested.

## Locally executed

Compiler: Debian GCC 14.2.0 C++20, Linux cloud environment. Warnings enabled and treated as errors; no dependencies.

- `c++ -std=c++20 -O2 -Wall -Wextra -Wpedantic -Werror -Iinclude tests/core_tests.cpp -o /tmp/ts4-hair-tests && /tmp/ts4-hair-tests` — **PASS**: rooted mesh mobility, detached island static, rigid pin, unchanged input, untrusted/malformed/capped input fallback; solver idle, exact root, bounded segment length during motion, isolated guide instance, invalid-state transaction, explicit reset, one sphere collision.
- `c++ -std=c++20 -O2 -Wall -Wextra -Wpedantic -Werror -fPIC -shared -DTHP_BUILD_DLL -Iinclude src/portable_adapter.cpp -o /tmp/libhair_portable.so && c++ -std=c++20 -O2 -Wall -Wextra -Wpedantic -Werror -Iinclude tests/abi_tests.cpp -L/tmp -lhair_portable -Wl,-rpath,/tmp -pthread -o /tmp/ts4-hair-abi-tests && /tmp/ts4-hair-abi-tests` — **PASS**: shared-library C ABI version, controlled lifetime, independent handles, pinned root, wrong output size, NaN and wrong-thread rejection. Linux shared-library proof is not Windows game DLL qualification.
- Independent solver/classifier smoke and ASan/UBSan checks passed with platform LeakSanitizer disabled (cloud restriction). Independent allocation instrumentation counted zero allocations in 2,000 warmed solver steps; this is not an entire mod or renderer claim.

## Exploratory CPU microbenchmark

`c++ -std=c++20 -O2 -Wall -Wextra -Wpedantic -Werror -Iinclude tests/benchmark.cpp -o /tmp/ts4-hair-bench && /tmp/ts4-hair-bench`

No collisions in this benchmark, 16 guides per virtual Sim, 8 nodes/guide, sequential CPU updates; 60Hz simulated frame interval, internal 120Hz substeps, default iterations, 20 warm-ups, 120 measured frames. Shared cloud Intel Xeon Platinum 8573C CPU; no comparison to Sway or the game. Measurements are wall-clock, milliseconds per whole virtual scene update. Actual renderer, GPU uploads, classification, asset loading, collision, game draw submission and OS scheduling are not modeled.

| Virtual Sims | Guides | Median ms | p95 ms | p99 ms |
|---:|---:|---:|---:|---:|
| 1 | 16 | 0.0631 | 0.1675 | 1.5658 |
| 8 | 128 | 0.5863 | 2.2583 | 2.7574 |
| 20 | 320 | 1.6120 | 4.2454 | 5.6198 |
| 40 | 640 | 3.8985 | 6.0749 | 10.1816 |

High p95/p99 tails demonstrate why LOD, budgeted work and asynchronous updates matter. No RTX4090/13900K or Windows performance claim is made. These are starting numbers, not a release gate pass.

## Unimplemented and unqualified

- No actual CASP or GEOM asset parsing in this portable project yet; classifier accepts trusted synthetic semantic and scalp-distance input.
- No automatic guide generation or mesh deformation in the game, no current-build hooks or draw identity, no GPU compute, dynamic swept capsule collision, full transported orientation/twist, hair self-contact, or rigid ornament transforms.
- No native ReShade add-on, game DLL loading, rendered hair screenshots, gameplay tests, compatibility matrix, or binary release. C ABI is a standalone synthetic host seam only.

Follow the roadmap, research dossier and mandatory real-game acceptance gates.
