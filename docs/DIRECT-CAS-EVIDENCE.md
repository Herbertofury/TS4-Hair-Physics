# Standalone CAS evidence

Windows x64, game 1.130.87.1020, DX11. The three-file QA bundle ran from
the marked test Mods directory without a graphics proxy. The game profile
contained 21 registered baseline artifacts. New Game only, no household
load with the additional files. The EA launcher and Apex API supplied
process and room evidence. Video was scoped to the verified game window.

## What happened in the game

| Revision | Observation | Result |
|---|---|---|
| 100ac07 | Long male and female EA braids, long loose female hair, side and back views | 171 deferred draw samples linked to submissions. No full CPU index uploads. The script mishandled a scalar after DLL start and did not start the menu. |
| 6650c7b | Second isolated New Game, control worker and historical copies | The script confirmed native status 1 and the menu worker. All 256 queued samples were collected. Of these, 49 matched one short style by whole index digest and vertex extent. The limit was reached before the switch to long hair. |
| 8c60ddb | Coalesced sampling, palette-independent influence comparison and CPU reconstruction of previously submitted poses | 16 matching topology and weight records across the long wavy style's VS992 and VS931 draws. The alternate style matched topology on 14 records but failed the influence comparison. No replacement draw was issued. |

The short, long and braided videos are controls with physics off. A 3D turn
moves the Sim's hair with the original skinning. Independent motion must
be demonstrated by the same controlled turn with an activated build.
Worker startup does not establish that the user opened or exercised the panel.

## What the adapter knows

The actual CAS vertex layout had 11 input fields. Slot 0 has stride 36 with
indices at byte 20, weights at 24, tangent at 28 and color at 32. Slot 1 has
stride 16 for the morph position, normal and color. The observed pose
resource has 65,536 bytes with 3,072-byte D3D11.1 ranges. The geometry
originated in copies and the constant-buffer maps were write-only. The
diagnostic does not read mapped writes. It records selected copies into
its own resources, correlates each deferred list with execution and uses
nonblocking reads on subsequent ticks. A pose digest is a record of past
work. It is never a current-pose authorization.

The read-only EA inventory covered 269 configured packages, 112,554 CAS
parts and 105,844 geometry records. 16,592 hair-linked geometries yielded
12,866 unambiguous index candidates under the configured precedence rules.
Six EP01 BobShaggy links were unresolved. This inventory is separate from
entitlement, visibility, daily CC and active rig qualification.

## What remains open

* No authoritative mapping ties the unsaved CAS actor, current outfit and
  exact rig to a render instance. The Apex UI owner fields, where available,
  lack that render-object link. A selected portrait or proximity is insufficient.
* The current submission needs its own transform, pose and collider evidence
  across all passes. The detached tests use a controlled recording owner.
  The seven installed-stage tests on WARP cover immediate and deferred
  single-submission and restoration. They do not establish game activation.
* The alternative style's changed weights need an explanation before use.
  The live driver keeps native rendering on ambiguity. It must not assign
  a fallback Sim, change the input asset, or reuse a delayed pose.
* Still required are validated in-game motion, actual clothing and hand
  contact, coordinated wetness events, per-owner menu behavior, full library
  and comparative frame pacing, release installation and uninstall proof.

Private manifests, logs and recordings stay with the local project. Source
and diagnostics are development checkpoints only.
