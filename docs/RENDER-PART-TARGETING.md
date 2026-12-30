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
