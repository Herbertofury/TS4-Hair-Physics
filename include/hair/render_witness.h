#pragma once
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
/* A non-dereferenceable opaque handle issued by the Rust scene verifier.
 * Never construct one from a stamp. Release on actor, scene or device change.
 * No query authorizes a replacement by itself. Contact, pose, command state
 * and exactly-once submission gates remain mandatory. */
typedef struct ThpRenderWitness ThpRenderWitness;
typedef struct ThpRenderStamp {
    uint64_t owner_stamp, sim, hair, actor, zone, revision, outfit, form;
    uint64_t geom, lod, frame, tick, pose, topology, palette, device;
    uint64_t actor_generation, contact, stage_mask;
} ThpRenderStamp;
typedef struct ThpRenderPass {
    uint64_t ordinal, stage, vs, vs_generation, vb, vb_generation;
    uint64_t ib, ib_generation, morph, morph_generation;
    uint64_t context, command_list, execution, pass_generation, vertices, indices;
} ThpRenderPass;
/* hair/geom = exact CASP/GEOM instance IDs. outfit = category<<32 | index.
 * Stage bits in GPU order 658,900,902,931,933,967,992. 658 cannot pass.
 * context identifies the command-list recording context lifetime.
 * All IA offsets, first index, base vertex and first instance must be zero.
 * Input structs must remain readable, aligned and stable throughout each call.
 * Queries return 1 only on exact match. Every other result preserves native. */
uint32_t thp_render_witness_check_v1(const ThpRenderWitness*, const ThpRenderStamp*);
/* Each digest points to exactly 32 stable readable bytes. */
uint32_t thp_render_witness_origin_v1(const ThpRenderWitness*, const uint8_t origin[96]);
uint32_t thp_render_witness_asset_v1(const ThpRenderWitness*, const ThpRenderStamp*,
    uint32_t geom_group, uint32_t casp_group, const uint8_t *geom_sha256,
    const uint8_t *rig_sha256, const uint8_t *scalp_sha256);
uint32_t thp_render_witness_pass_v1(const ThpRenderWitness*, const ThpRenderStamp*, const ThpRenderPass*);
/* Worker only. Do not release while a submission is in progress. */
void thp_render_witness_drop_v1(ThpRenderWitness*);
#ifdef __cplusplus
}
static_assert(sizeof(ThpRenderStamp)==152, "render stamp ABI");
static_assert(sizeof(ThpRenderPass)==128, "render pass ABI");
#endif
