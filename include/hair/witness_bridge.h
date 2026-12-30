#pragma once
#include "render_witness.h"
#include "profile_bridge.h"
#ifdef __cplusplus
extern "C" {
#endif
/* Worker-only x64 ABI. Every span length is in bytes. Never pass GPU
 * addresses. Inputs remain immutable, aligned and readable until return.
 * Use complete inventories at one closed native sample boundary, before
 * dispatch. A delayed readback, log, cached client or partial census is
 * inadmissible. All IDs and pins must come from the indicated authorities.
 * This verifier cannot establish the honesty of a caller or acquire poses. */
typedef struct ThpWitnessSample {
    uint64_t epoch, scene, lot, frame, tick, device, zone, revision, mode;
} ThpWitnessSample; /* mode = 1 CAS or 2 Live. Advance epoch on discontinuity. */

typedef struct ThpWitnessSource {
    thp_profile_asset_v1 casp, geom, rig, scalp;
    uint64_t material, material_revision, morph_revision, topology, lod;
} ThpWitnessSource;
typedef struct ThpWitnessClient {
    uint64_t sim, actor, form;
    uint32_t category, index;
    thp_profile_span_v1 parts; /* uint64_t[] displayed client part instances */
} ThpWitnessClient;
typedef struct ThpWitnessJoint {
    uint32_t slot, bone_hash;
    float rows[12]; /* three independent posed rows in CB0 space */
} ThpWitnessJoint;
typedef struct ThpWitnessActor {
    ThpWitnessSample sample;
    ThpRenderStamp stamp;
    uint64_t source; /* zero-based source index */
    float world[16];
    thp_profile_span_v1 positions, joints, commands;
    /* Independent world float3[] in GEOM order, ThpWitnessJoint[] with one
       record per used slot and ThpRenderPass[] from the native command owner.
       Never derive these three arrays from the decoded draw. */
} ThpWitnessActor;
typedef struct ThpWitnessElement {
    char semantic[16]; /* zero padded ASCII */
    uint32_t index, format, offset, slot, per_instance, step_rate;
} ThpWitnessElement;
typedef struct ThpWitnessConstants {
    uint64_t handle, lifetime, revision, context, offset;
    thp_profile_span_v1 data; /* exact bound slice, offset in bytes */
} ThpWitnessConstants;
typedef struct ThpWitnessDraw {
    ThpWitnessSample sample;
    ThpRenderPass pass; /* observed separately from actor commands */
    uint64_t source, pose, phase; /* 1 = current authoritative recording */
    uint32_t first_index, base_vertex, first_instance, instances;
    uint32_t ib_width, vb_stride, morph_stride, shader_bytes;
    uint32_t ib_offset, vb_offset, morph_offset, reserved;
    uint8_t shader_sha256[32]; /* pinned from the exact shader creation */
    thp_profile_span_v1 layout, ib, vb, morph;
    ThpWitnessConstants cb0, cb1, cb4;
} ThpWitnessDraw;
typedef struct ThpWitnessScene {
    uint32_t abi_bytes, version; /* sizeof, 1 */
    ThpWitnessSample sample, client_sample;
    uint64_t selected_owner, expected_clients, expected_actors, expected_draws, dropped;
    uint8_t game_sha256[32], content_sha256[32], catalog_sha256[32];
    thp_profile_span_v1 catalog, sources, clients, actors, draws;
} ThpWitnessScene;
/* Returns 1 only for a complete and current match. A valid disjoint output
 * is set to null on rejection. Do not overlap output with any input.
 * Release via thp_render_witness_drop_v1, including on invalidation.
 * Serialize preparation and retirement against live use. A newer frame
 * retires earlier bridge-issued tickets. Never retry stale evidence. */
uint32_t thp_render_witness_prepare_v1(const ThpWitnessScene*,ThpRenderWitness** out);
/* Nonblocking. Report the resolved byte offset and exact byte length
 * for the current VS constant slot (0, 1 or 4), including whole bindings. */
uint32_t thp_render_witness_buffer_v1(const ThpRenderWitness*,uint64_t ordinal,
    uint32_t slot,uint64_t handle,uint64_t lifetime,uint64_t revision,
    uint64_t offset,uint64_t bytes);
#ifdef __cplusplus
}
#if INTPTR_MAX == INT64_MAX
static_assert(sizeof(ThpWitnessSample)==72 && sizeof(ThpWitnessSource)==296,"source ABI");
static_assert(sizeof(ThpWitnessClient)==48 && sizeof(ThpWitnessActor)==344,"actor ABI");
static_assert(sizeof(ThpWitnessElement)==40 && sizeof(ThpWitnessJoint)==56,"layout ABI");
static_assert(sizeof(ThpWitnessConstants)==56 && sizeof(ThpWitnessDraw)==536,"draw ABI");
static_assert(sizeof(ThpWitnessScene)==368,"scene ABI");
#endif
#endif
