# TS4 Hair Physics

**Rust-first research and development · not an installable Sims 4 mod yet**

An independent native hair-motion engine for The Sims 4. The goal is to animate existing EA and custom-content hairstyles automatically in Create-a-Sim and Live Mode, without converting every hairstyle, editing packages, replacing the entire Sim rig, or compromising the native visual style.

## Direct DX11 diagnostic

The standalone Windows test build loads from its own script and DLL. It does
not need ReShade, RTBP, or another rendering proxy. Apex coordinates QA.
The script currently requires a marked disposable test profile.
Ctrl+Shift+H opens the modeless control panel when the game owns focus.
It exposes presets, strength, stiffness, damping, free swing, inertia,
gravity and wetness. The underlying solver consumes one settings snapshot per
update. Per-Sim and per-style controls require verified owners.

The detached backend has moved a contact-driven fixture. The game diagnostic
only observes draw submissions. It cannot animate unverified hair.
See [native diagnostics](native/dx11/README.md) and
[qualification evidence](docs/RUNTIME-QUALIFICATION.md).

## Design target

- Preserve original GEOM topology, textures, alpha cards, materials, shaders, morphs, outfit/occult identity, and existing skeletal animation.
- Build conservative per-mesh mobility profiles automatically, then simulate sparse per-Sim guides with scalp anchors, bend/stretch constraints, inertia, damping and collision.
- Distinguish solid Maxis Match clumps, alpha hair cards, ponytails, braids, curls, short rigid styles, hats and ornaments. Unsupported or ambiguous hair stays unmodified, with a visible reason.
- Start with an opt-in published renderer API on Windows DX11. A native game adapter must prove exact draw/asset/instance identity and the installed patch before it can modify a draw. No competing d3d11 proxy, persistent game install changes, forced DX9/11 switches or speculative hooks.
- Profile at equivalent visual results. Only reduce *additional simulation* for distant/offscreen Sims, never remove native detail or ordinary hair.

The December 27, 2026 [Sway Hair 1.0 beta](https://marsiellia-cc.github.io/sway-hair.html) is the relevant functional baseline. It already demonstrates conversion-free EA and CC hair motion; our research focuses on improvements in root inference, accessory preservation, alpha-card handling, collision, LOD transitions, diagnostics and per-Sim scalability. Sway is a black-box comparison, not a source dependency.

## Current evidence and next step

The primary implementation is now a dependency-free Rust core (solver, geometry classifier and portable native C ABI). The original independently authored C++20 prototype is retained only as a reproducible numerics and performance reference. Source-linked research, synthetic tests and release gates remain in the repository. **No live Sims 4 hair rendering, native game adapter, DLL installation, or game FPS improvement is claimed.** All gameplay/CC compatibility remains unqualified until tested against a real current build.

- [Research and comparison matrix](docs/RESEARCH.md)
- [Integration design and reusable owner projects](docs/INTEGRATION.md)
- [Execution roadmap](docs/ROADMAP.md)
- [Validation and release gates](docs/QA.md)
- [Actual original portable core tests](docs/PORTABLE-CORE-EVIDENCE.md)
- [Rust comparison, Blood decision and hitch-free runtime plan](docs/PERFORMANCE-RESEARCH.md)
- [Sway Hair known-issue and feature parity ledger](docs/SWAY-PARITY.md)
- [New portable regression evidence](docs/SWAY-PROTOTYPE-EVIDENCE.md)
- [Official distribution inspection receipt](docs/SWAY-BASELINE-RECEIPT.md)
- [Agent execution rules](AGENTS.md)

## Build the portable prototype

Rust 1.101.0 pinned for development/CI; no dependencies. No game installation, EA binaries, ReShade binaries or external dependency is needed to compile the synthetic core.

```sh
cargo test --manifest-path rust/Cargo.toml --locked --all-targets
cargo build --manifest-path rust/Cargo.toml --locked --release
cargo run --manifest-path rust/Cargo.toml --locked --release --bin benchmark
```

The original C++20 reference remains reproducible with CMake 3.20+ (not the planned production engine):

```sh
cmake -S . -B build
cmake --build build --config Release
ctest --test-dir build -C Release --output-on-failure
```

On Linux without CMake:

```sh
c++ -std=c++20 -O2 -Wall -Wextra -pedantic -Iinclude tests/core_tests.cpp -o /tmp/ts4-hair-tests
/tmp/ts4-hair-tests
```

## Content boundaries

No proprietary meshes, textures, licensed creator assets, closed binaries, game source files, or bundled user mod packages are stored in this repository. Source documents link to their authors. Third-party code must meet its actual license and attribution terms before adoption; algorithms and public interfaces can guide independent implementations. Public visibility is not a third-party asset license; project code licensing is a separate owner decision. No creator files or proprietary game bytes may enter version history.
