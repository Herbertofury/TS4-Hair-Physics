# Portable Sway known-issue improvement pass

30 December 2026 UTC. Rust 1.101.0, no external dependencies. This is independent implementation and regression coverage, not an installable mod or a native bug-fix claim. The official Sway beta was inspected as a distribution (see [receipt](SWAY-BASELINE-RECEIPT.md)); it did not contain the original source. No upstream binaries, signatures, scripts or assets are bundled.

## Modules and behavior

- `capsule.rs`, `pipeline.rs`, `solver.rs`: continuous conservative moving-capsule collision checks, bounded scratch/iterations, atomic commit or unchanged fallback; a pinned root is never ejected. Extreme motion or unresolvable intersection can revert to the original native draw. Real cloth/body geometry still needs a qualified adapter.
- `runtime.rs`: explicit identity/ownership activation gate, generation-tagged mailbox, nonblocking visible-frame readout, significance cadence and restrained scale-aware short-tip motion. Callbacks must be bounded; real game scheduling, wall-time deadline enforcement and renderer hooks remain separate work.
- `rigid.rs`: verified rigid transform preserves accessory shape and refuses ambiguous or inaccurate transforms.
- `cards.rs`: coherent attenuation of offsets to preserve geometry, bounded strain, conservative uncertainty checks, no material/UV/index mutation. This is not proof of actual alpha shading or adjacent-card self-contact.
- `material.rs`: hair-only validated wet material decision, exact actor and contact identity, independent verified water events, bounded drying and coalesced portrait invalidation. No skin darkening on an uncertain fused mask; no guessed lake/fountain event IDs or actual HUD refresh calls.

## Reproduction

```sh
RUSTFLAGS='-D warnings' cargo test --manifest-path rust/Cargo.toml --locked --offline --all-targets
RUSTFLAGS='-D warnings' cargo test --manifest-path rust/Cargo.toml --locked --offline --release --all-targets
```

The prior C++ reference remains untouched. The existing matched trajectory gate compared 4,800 synthetic samples against the new Rust solver: maximum absolute deviations mode 0 `2.68292676e-06`, mode 1 `5.456091e-07` (both within the existing acceptance tolerance). This confirms unchanged reference-path numerical behavior, not the speed or visual quality of the new optional collision/material pipeline. The old C ABI remains the original spherical guide path; the new projected Rust path requires explicit adapter integration.

## Native acceptance still required

[Complete parity matrix and exact scenarios](SWAY-PARITY.md). Test the current game build with EA and CC hairstyles, clothing/morph/occult/LOD transitions, hats, alpha cards, ornaments, rain/pool controls, lake and fountain separately, and portraits without triggering outfit/mood changes. Qualify body-physics combinations individually. Record same-scene before/after captures and p95/p99 frame times; no gameplay or FPS improvement claims until real tests pass. Preserve the original render on an unsupported case and report the reason rather than compromising game stability.
