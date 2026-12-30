#pragma once
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif

/* Worker-side static profile only. The host authenticates the current
 * provider, original resources, bound stream ranges and asset association.
 * No handle or view conveys Sim, draw, pose, or collider ownership.
 * Inputs are immutable and borrowed only during prepare. All SHA-256 values
 * are raw 32-byte digests, pinned independently of the submitted buffers. */
typedef struct thp_profile_span_v1 {
    const void *data;
    size_t bytes;
} thp_profile_span_v1;

typedef struct thp_profile_asset_v1 {
    uint32_t kind, group;
    uint64_t instance;
    thp_profile_span_v1 payload;
    uint8_t sha256[32];
} thp_profile_asset_v1;

enum {
    THP_PROFILE_WINNERS = 1,       /* unique winning providers */
    THP_PROFILE_RIG = 2,           /* exact applicable native bind rig */
    THP_PROFILE_SCALP = 4,         /* verified same-bind scalp surface */
    THP_PROFILE_REGIONS = 8,       /* confirmed material/region semantics */
    THP_PROFILE_LAYOUT = 16,       /* exact CAS 11-field 36+16 declaration */
    THP_PROFILE_WHOLE_DRAW = 32,   /* full ordered VB0 + IB, base zero */
    THP_PROFILE_REQUIRED = 63,
    THP_PROFILE_DIRECT = 64        /* independently resolved provider outside EA catalog */
};
typedef struct thp_profile_input_v1 {
    uint32_t abi_bytes, evidence, lod, ib_width;
    thp_profile_asset_v1 casp, geom, rig, scalp;
    thp_profile_span_v1 vb0, ib;
    /* Empty only for a verified separate hair mesh. Otherwise one byte per
       vertex: 0 verified hair, 1 rigid, 2 protected other. */
    thp_profile_span_v1 regions;
    /* Default path requires versioned EA catalog, game + content pins.
       For independently resolved direct assets use 63|64, empty catalog,
       and supply the winning provider's content pin. Never retry a failed
       lookup with DIRECT. */
    thp_profile_span_v1 catalog;
    uint8_t game_sha256[32], content_sha256[32];
} thp_profile_input_v1;

typedef struct thp_profile_layout_v1 {
    uint32_t vertices, triangles, nodes, chains;
    const uint32_t *indices, *node_vertex, *guide4, *binding4, *links;
    /* Two little-endian words per vertex: exact VB0 joints, weights. */
    const uint32_t *skin2;
    uint64_t casp_instance, geom_instance, used_palette;
    uint32_t lod, max_nodes;
    uint32_t bone_hashes[60];  /* active CB0 slot -> GEOM bone hash */
    uint8_t palette[256];      /* original GEOM slot -> CB0 slot, 255 unused */
    uint32_t geom_group, casp_group;
    uint8_t geom_sha256[32], rig_sha256[32], scalp_sha256[32];
} thp_profile_layout_v1;

/* Status: 0 OK, 1 invalid arguments, 2 incomplete evidence, 3 pin mismatch,
 * 4 resource decoding, 5 asset association, 6 topology, 7 palette/weight,
 * 8 profile/guide coverage, 9 capacity, 10 stale handle, 11 internal.
 * No output is changed on failure. Input/output ranges must not overlap.
 * The caller keeps the handle alive throughout all reads and GPU upload.
 * Serialize release against view and use of all returned pointers. */
uint32_t thp_profile_prepare_v1(const thp_profile_input_v1 *input, uint64_t *handle);
uint32_t thp_profile_view_v1(uint64_t handle, thp_profile_layout_v1 *out);
uint32_t thp_profile_origin_v1(uint64_t handle, uint8_t origin[96]);
uint32_t thp_profile_release_v1(uint64_t handle);

#ifdef __cplusplus
}
#if INTPTR_MAX == INT64_MAX
static_assert(sizeof(thp_profile_input_v1) == 400, "profile input ABI");
static_assert(sizeof(thp_profile_layout_v1) == 696, "profile output ABI");
#endif
#endif
