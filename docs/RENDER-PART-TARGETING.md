# Targeting hair in a rendered scene

## What the supplied mods do

Local static inspection of Sway 1.0 beta recovered a part-grouping loop
that compares twelve floating point values within 0.002 of a seed.
The producing routine copies the first 48 bytes of the object block.
A separate routine uses the script's Sim list, relative distance and prior
wearer history. A body part and its wearer are different decisions. The
comparison tolerance applies to all twelve components, including rotation.
It does not describe a uniform distance in world space.

The supplied RTBP 2.3.2 build matches an ordered eleven-element input
layout. The matched PDB and native call sites show a primary deferred
context creating simulation entries indexed by the first vertex buffer.
Other contexts can apply those results. Its script messages and Sim
registry are separate. We found no exact actor association in that
lookup. A per-buffer cache aliases repeated instances, especially across
different morph streams. Context creation order also varies.

## Direct implementation

The observer retains the 64 KiB constant ring on a successful write
map. A scope is reported only for the same retained object and context,
matching map revision, completed unmap and subsequent range bind.
End of recording or clear retires that scope. This lets us track a
specific mapping even when the game created its buffer before startup.
It does not reconstruct a missed creation or certify a current pose.

Only a successful historical decoder and a valid influence stream can
produce a part observation. The worker compares all twelve world values
exactly, normalizing signed zero. It compares sorted distinct active
bone matrix rows across differently numbered palettes. Padding slots
are excluded. Duplicate matrices count once. Equal best matches are
reported as ambiguous. The last 64 observations on the worker are the
search window. Only samples on the same device in the same short time
bucket participate. A bucket cannot establish a frame boundary.

The separate pass report requires identical index, base vertex, morph,
weight, world, active transform set and posed-position digests. It records
the bucket separation explicitly. Even exact agreement across passes
does not establish the selected CASP, actor, outfit or current ownership.
The reports cannot enable a replacement draw. Only private receipts
contain per-sample information. No reference code or assets are packaged.

## Fourth isolated New Game run

Build f58913a on 1.130.87.1020 started the observation DLL and menu worker
through the standalone script. The EA launch and Apex API supplied the
process and CAS state. The application issued no physics replacement.
This build produced 257 observations, including 232 decoded parts, 95
links across different index streams and 22 tied observations. A link
can be a single shared transform. It is a lead for further comparison.

* The long loose black style yielded six 9,702-index samples matching
  topology and ordered weights. Three VS992/VS931 pairs agreed on the
  complete base and morph stream digests, world and joint-set digests,
  and posed point digest. Each visible observation shared 15 distinct
  matrix values with a 9,456-index draw. Its own shadow pass shared 17.
  The second mesh has no confirmed body-region assignment.
* Another 36 hair index candidates matched first-use joint labels and
  active lane counts. Ordered weights, sorted lanes and sorted rows all
  differed from the catalog. These cases remain excluded.
* Across the six matching hair samples only the shadow pass retained
  the mapped object. Buffer creation was unobserved for all six. No
  identified Sim or live frame can be recovered from this trace.
* Four loose-hair turns and the two turns of the verified single high
  ponytail were recorded. A separate side-view selection showed twin
  tails from behind. The tied styles have video controls only. The
  47-second loose clip and the two tied clips are private and physics-off.
* Exit to Home and normal shutdown completed without saving. Three
  sidecar files were withdrawn, 116 generated files moved out, and
  586 original hashes including 22 save and backup hashes verified.
  The game recreated one manifest with matching content.

The subsequent source revision retains up to four interleaved object
rings per recording, reports whether binding followed unmap, and reserves
the 256 capture slots atomically before submission. These changes need
a fresh game run. The extra sample above exposed a race between contexts.
A local WARP regression applies a separate lighting update before binding
the original object range to exercise one plausible cause of lost scopes.
