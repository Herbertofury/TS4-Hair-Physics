# Current-pose GPU guide path

This path is exercised on D3D11.1 WARP. The installed game has only run
the separate observation bundle. No replacement is enabled in that bundle.

## Data flow

1. Prepare guide indices, style IDs, triangle adjacency, seam links and
   vertex weights once for an independently qualified instance. Reject
   unsupported counts before allocating. Allocate two history pages.
2. Decode the current base and morph streams, scale and object range on
   the recording lane. VS933 and VS992 also supply the normal and tangent
   basis. A pose is consumed on its own context, owner, topology, palette,
   frame, pose generation and tick.
3. Read the effective per-Sim and style settings in one nonblocking read.
   Global disable wins over the editable local override. Missing controls
   or a disabled scope suspend the configured path. On resume the next
   accepted step initializes the new rest pose without a velocity impulse.
4. Advance the guides by one fixed 1/120 second step. Preserve moving pins.
   Estimate the ponytail angular response from the current chain moments.
   Project contacts against moving capsules. Reconstruct followers and
   resist triangle inversion with linked seam copies. Only an unchanged
   first correction sweep permits the remaining sweeps to copy their input.
5. Verify the swept indexed surface and individual vertices, including
   unreferenced ones. Reject blocked or unresolved intervals. Audit pose
   and history stamps, finite terms, roots and displacement bounds before
   publishing the group. A rejected history requires a verified reset.
6. The guarded geometry shaders compare a separate expected group with
   the GPU result. A mismatched group returns the native attributes.
   The backend consumes a guarded packet through a single-use draw ticket
   and restores the prior geometry shader resources and constant ranges.

## Verification boundaries

The private fixture harness streams the same seven EA and five CC source
samples as the CPU regression test. Each uses one neutral initialization
and 240 updates, zero gravity, a controlled 10 mm translation and a separated
capsule. It compares displacement bounds, settling, root immobility and
seam agreement. Peak GPU offsets were 12.024, 11.016 and 11.098 mm on
the three ponytails, 0.0057 mm on the pixie, 6.075 and 6.059 mm on loose
hair, and 2.787 mm on the braid. These values describe this one drive.

The installed shader harness uses separate controlled geometry on both
immediate and deferred contexts. It verifies a common moving tip across
seven stages and unchanged roots. A translating capsule pushed the tip
4.073 mm with a 0.050 mm gap. A crossing through the pinned region and
the ensuing invalid history produced native output. Global disable and
resume exercised the Rust settings interface. The drawing backend tests
separately exercise accepted, invalid and stale packets and state restoration.
Readback for assertions occurs in detached tests only.

Five Hyperfine runs per configuration, after one warmup, measured median
end-to-end fixture times of 11.333 s before specialization, 12.654 s
with shader size selection and 11.547 s after avoiding redundant correction
work. The source fixture and reported per-mesh peaks, residuals and maximum
moved counts matched. This includes asset loading, WARP and readback.
No speed gain or game frame pacing claim follows from these measurements.

The host still needs authoritative current actor and resource evidence,
all-pass scheduling across native lists, a clock and reset policy, complete
posed colliders including clothing and hands, and a qualified deployment.
The tests do not establish those facts. No current draw may use a delayed
sample, a guessed actor or an incomplete collider set.
