#pragma once
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif

/* Worker-only historical diagnostics. Supply a single already submitted
 * sample, including the exact bound byte ranges. No data is retained.
 * layout_verified must be 1 only after verifying the complete 11-element
 * 36+16 CAS IA declaration, per-vertex slots and aligned capture ranges.
 * shader_sha256 points to 64 readable lowercase hex characters.
 * All referenced buffers must be readable, immutable and disjoint from out.
 * No returned field qualifies live identity, a rig, or rendering. */
typedef struct thp_captured_input_v1 {
    uint32_t stage, vertex_count;
    const void *vb0, *vb1, *cb0, *cb1, *cb4;
    size_t vb0_bytes, vb1_bytes, cb0_bytes, cb1_bytes, cb4_bytes;
    const char *shader_sha256;
    size_t shader_bytes;
    uint32_t layout_verified;
} thp_captured_input_v1;

typedef struct thp_captured_stats_v1 {
    uint32_t stage, vertex_count;
    uint64_t used_palette, digest;
    float minimum[3], maximum[3];
} thp_captured_stats_v1;

/* Digest: FNV-1a-64 on ordered world xyz float32 little-endian bytes.
 * Used for diagnostic correlation only. No source-identity guarantee.
 * 0 success, 1 pointer, 2 layout, 3 shader, 4 extent, 5 constants,
 * 6 palette, 7 weights, 8 basis, 9 position, 10 internal error.
 * A rejected call leaves the entire output unchanged. */
uint32_t thp_captured_pose_v1(const thp_captured_input_v1 *input, thp_captured_stats_v1 *out);

#ifdef __cplusplus
}
#if INTPTR_MAX == INT64_MAX
static_assert(sizeof(thp_captured_input_v1) == 112, "capture input ABI");
static_assert(sizeof(thp_captured_stats_v1) == 48, "capture stats ABI");
#endif
#endif
