#pragma once
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct thp_binding_v1 { uint32_t guide_a, guide_b; float blend, mobility; uint32_t rigid; } thp_binding_v1;
typedef struct thp_pose_key_v1 {
    uint64_t sim, mesh, rig, material, outfit, occult_form;
    uint64_t lot_generation, device_generation, instance_generation, pose_generation, topology_generation;
    uint32_t lod;
} thp_pose_key_v1;
typedef struct thp_deform_vec3_v1 {float x,y,z;} thp_deform_vec3_v1;
/* Creation/recurring application/release must occur on the same worker thread.
 * The adapter must qualify bindings for the first call. The first successful
 * apply binds the plan to every key field except pose_generation, plus the
 * guide count. Create a fresh plan for a different owner or guide layout.
 * Original buffers are read-only. Output must be distinct and valid.
 * Proof bits: 1 patch, 2 renderer, 4 hair draw, 8 pose/morph, 16 ownership,
 * 32 body physics present, 64 body physics interop verified.
 * Result: 0 applied, 1 unverified, 2 stale, 3 invalid, 4 contact fallback,
 * 5 displacement bound exceeded. Output unchanged for any nonzero result. */
uint64_t thp_deform_plan_create_v1(const thp_binding_v1 *bindings, size_t count, float max_displacement);
/* Multi-chain plan requires every exact pinned guide index in ascending order, starting at zero. */
uint64_t thp_deform_plan_create_v2(const thp_binding_v1 *bindings, size_t count, const uint32_t *pinned_guides, size_t pin_count, float max_displacement);
uint32_t thp_deform_plan_release_v1(uint64_t plan);
uint32_t thp_deform_apply_v1(uint64_t plan, thp_pose_key_v1 native_key, thp_pose_key_v1 solved_key,
    uint32_t proof_bits, uint32_t contact_accepted, const thp_deform_vec3_v1 *vertices, size_t vertex_count,
    const thp_deform_vec3_v1 *native_guides, const thp_deform_vec3_v1 *solved_guides, size_t guide_count,
    thp_deform_vec3_v1 *out, size_t out_count);
#ifdef __cplusplus
}
#endif
