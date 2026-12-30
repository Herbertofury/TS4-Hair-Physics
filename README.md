# TS4 Hair Physics

**Research and development · not an installable Sims 4 mod yet**

An independent native hair-motion engine for The Sims 4. The goal is to animate existing EA and custom-content hairstyles automatically in Create-a-Sim and Live Mode, without converting every hairstyle, editing packages, replacing the entire Sim rig, or compromising the native visual style.

## Design target

- Preserve original GEOM topology, textures, alpha cards, materials, shaders, morphs, outfit/occult identity, and existing skeletal animation.
- Build conservative per-mesh mobility profiles automatically, then simulate sparse per-Sim guides with scalp anchors, bend/stretch constraints, inertia, damping and collision.
- Distinguish solid Maxis Match clumps, alpha hair cards, ponytails, braids, curls, short rigid styles, hats and ornaments. Unsupported or ambiguous hair stays unmodified, with a visible reason.
- Start with an opt-in published renderer API on Windows DX11. A native game adapter must prove exact draw/asset/instance identity and the installed patch before it can modify a draw. No competing d3d11 proxy, persistent game install changes, forced DX9/11 switches or speculative hooks.
- Profile at equivalent visual results. Only reduce *additional simulation* for distant/offscreen Sims, never remove native detail or ordinary hair.

The December 27, 2026 [Sway Hair 1.0 beta](https://marsiellia-cc.github.io/sway-hair.html) is the relevant functional baseline. It already demonstrates conversion-free EA and CC hair motion; our research focuses on improvements in root inference, accessory preservation, alpha-card handling, collision, LOD transitions, diagnostics and per-Sim scalability. Sway is a black-box comparison, not a source dependency.

## Current evidence and next step

This initial private repository includes independently authored, portable CPU solver and geometry-classification experiments, tests using synthetic fixtures, and the source-linked research and release gates. **No live Sims 4 hair rendering, native game adapter, DLL installation, or game FPS improvement is claimed.** All gameplay/CC compatibility remains unqualified until tested against a real current build.

- [Research and comparison matrix](docs/RESEARCH.md)
- [Integration design and reusable owner projects](docs/INTEGRATION.md)
- [Execution roadmap](docs/ROADMAP.md)
- [Validation and release gates](docs/QA.md)
- [Actual portable core tests and exploratory benchmark](docs/PORTABLE-CORE-EVIDENCE.md)
- [Agent execution rules](AGENTS.md)

## Build the portable prototype

Requires a C++20 compiler and CMake 3.20+ (or the direct compiler command below). No game installation, EA binaries, ReShade binaries, or external dependency is needed to compile the synthetic core.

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

No proprietary meshes, textures, licensed creator assets, closed binaries, game source files, or bundled user mod packages are stored in this repository. Source documents link to their authors. Third-party code must meet its actual license and attribution terms before adoption; algorithms and public interfaces can guide independent implementations. Initial project code stays private while ownership/licensing decisions are made.
