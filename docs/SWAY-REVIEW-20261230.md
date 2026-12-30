# Sway Hair follow-through — native qualification and regression review

Reviewed upstream revision `38e2e44e25f1b9de72da31ec9c667835af5b7778` on 30 December 2026 UTC. This is a review checkpoint, not an installable mod or a new native activation claim. The [official Sway known issues](https://marsiellia-cc.github.io/sway-hair.html#known) are tracked in [the complete parity ledger](SWAY-PARITY.md); the inspected official beta archive contained compiled binaries, not original source ([receipt](SWAY-BASELINE-RECEIPT.md)). The independent engine remains the implementation target.

## Current native evidence, not just portable tests

The [standalone CAS receipt](DIRECT-CAS-EVIDENCE.md) supersedes the older statement that no adapter has run in a game process. The diagnostic script and DLL ran from a marked disposable test profile on 1.130.87.1020 DX11. Across the recorded isolated sessions the observations included 171 deferred samples; 256 collected samples with 49 short-hair index matches; 16 historical topology/weight matches for VS992 and VS931, and 14 mismatching alternate-style weight records. There were **zero current actor authorizations and zero replacement draws**. Independent offline checks exercised 36,220 mobile vertices, 522 guides and 125,280 updates across seven EA style controls and five eligible CC samples. Detached WARP ran installed shader fixtures with explicit negative controls; neither offline motion nor software rendering counts as live activation.

| Sway issue | Verified progress on current repo | Remaining native closure |
|---|---|---|
| K01 Shoulder braids/clothing clipping | Continuous capsule and full mesh contact checks; detached software-rendered capsule displacement | Current, morphed clothing and body surfaces; fast turn and arm contact on actual assets |
| K02 Very subtle short cuts | Scale-aware tip policy; offline pixie measured 0.043 mm peak relative to driven rest | Matched in-game motion, scalp and silhouette controls |
| K03 Delayed wetness portrait | Portable coalesced revision gate | Qualified real HUD portrait invalidation, no outfit/mood mutation |
| K04 Painted hair darkens skin | Portable exact hair-mask gate | Real alpha/skin/material shader pass with untouched nonhair pixels |
| K05 Lake/fountain uncertainty | Portable per-actor source and verified weather clock state | Real lake/fountain/immersion/source mapping and dry negative controls |
| K06 Body physics coexistence | Native observation in isolated profile; explicit ownership gate | Combined body physics/Apex/Accelerator/renderer qualification and actual contact |

FAQ/feature gates remain open: hats and mixed head meshes; age/species/occult rigs; alpha, normals and draw ordering; rigid accessories and thin layered hair; all material/LOD/form variants; real automatic motion in Live Mode and CAS; wetness, settings persistence, compatible body-motion combinations; performance and safe rollback. All six native known-issue rows are open. This checkpoint does not reduce any original acceptance requirement.

## Critical native dependency

`include/hair/witness_bridge.h`, `rust/src/witness_bridge.rs`, `native/dx11/engine.cpp` already define the required current owner, pose, resource, pass and execution witness. Neither the native observer nor the partial external CAS Python outfit snapshot establishes a current native render-object association. Matching index/weight data cannot distinguish identical hairstyles on different Sims, nor supply exact current pose, morph and collider state.

The next owner-side producer must carry an authoritative, lifetime-bound client actor token (including an unsaved CAS subject distinct from persistent SimInfo), exact selected CASP/GEOM/LOD/rig/form and current render-instance token, joint rows and posed positions, resource generations and complete reserved pass order. It must supply this before recording or submitting the first draw. D3D11 deferred command-list objects exist after `FinishCommandList` and execute later: use explicit producer-reserved serials, bind once to a retained actual list on Finish, verify one matching execution, distinguish reservation from evidence of execution, retire on cancellation, replay, device or generation change. Never infer ownership from portrait selection, CPU/GPU readback, old pose, index counts or COM pointer reuse. No replacement unless all prerequisites qualify.

First test the producer contract with two identical-appearance actors, unsaved CAS vs saved actor, outfit/form change, pointer reuse, out-of-order execution, dropped list, duplicate execute and device reset. Native proof then needs the actual same-frame actor/object association, negative owner controls, all required passes and matched OFF/ON visual motion on the exact disposable profile. Use actual garment contact, wet/portrait and body-physics cases, and matched frame-time/VRAM/CPU/GPU traces before any release. This is a concrete interface requirement, not a speculative game address.

SDK: [FinishCommandList](https://learn.microsoft.com/en-us/windows/win32/api/d3d11/nf-d3d11-id3d11devicecontext-finishcommandlist), [ExecuteCommandList](https://learn.microsoft.com/en-us/windows/win32/api/d3d11/nf-d3d11-id3d11devicecontext-executecommandlist).

## New portable regression fixes

- K05: previously a verified dry action was blocked by any active contact, even when exact weather evidence says rain is sheltered. Preserve the rain contact for re-exposure and permit drying only if all remaining contacts are sheltered rain; immersion always blocks; unverified or exposed rain still blocks. `dry_action_respects_verified_shelter_but_not_immersion` reproduces the failure and verifies the correct state transitions.
- K06/F08/P07: previously a late worker could publish a different instance to an existing current mailbox, evicting a valid frame and forcing native fallback. A mailbox is now created with its authoritative immutable instance generation and cannot be repopulated by foreign jobs; old jobs can only reach their old mailbox. `delayed_worker_cannot_replace_other_instance_frame` verifies wrong-first, delayed, duplicate tick, and new generation after returning to the same style. Read remains nonblocking. The independent original C ABI is unchanged. This fixes a portable state handoff bug, not a demonstrated game hitch or FPS gain.

## Additional collision regression to close

A current guide point projection can accept unchanged endpoints while a segment crosses a thin posed surface. The full mesh certificate rejects subsequent unsafe deformations, so this is an avoidable fallback rather than evidence of live clipping. Test the segment interior and deterministic combined posed-surface/capsule correction, respecting root pins, total correction and budget, then retain full mesh certification. Verify clear cases bit-exact, swept shoulders, thin solids/two-sided garment, root conflict, capsule pushing toward garment, rollback and matched performance before promoting this path.

## Validation of the first two independent regression fixes

- Exact pinned pre-fix tests each failed (`Accepted` for foreign mailbox publication and `DryBlockedByContact` after verified shelter). After the changes, 62/62 focused module tests passed. Full Rust all-targets (`-D warnings`, Rust 1.101.0, locked/offline) passed 167 library tests plus one binary test. Five prior opt-in game/local fixture tests remain ignored, not passed. A baseline settings test initially needed its expected `rust/target` parent created when using a custom target directory; after creating only that directory it passed unchanged.
- Release build passed. Independent C++ ABI host passed on Linux; matched 4,800-sample trajectory gate passed (max deviations 2.68292676e-06 and 5.456091e-07 for modes 0/1). No live renderer or game timing was exercised in this review.
