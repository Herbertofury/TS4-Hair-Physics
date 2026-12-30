#pragma once
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

#define THP_SETTINGS_VERSION 1u
typedef struct ThpSettings {
    uint32_t size, version, enabled, preset; /* 0 calm, 1 natural, 2 flowing, 3 bold */
    float strength, stiffness, damping, bounce, inertia, gravity, wetness;
    uint32_t wetness_enabled;
} ThpSettings;

/* Caller owns output. get/preset initialize the entire V1 struct. set checks
 * size/version and ranges. All functions return 1 success, 0 failure.
 * Strength, inertia and gravity [0,2], stiffness/damping [0.1,2],
 * bounce and manual wetness floor [0,1]. Booleans are 0 or 1.
 * Use verified persistent IDs only. A zero ID means unrestricted. Resolution
 * order: pair, Sim, style, global. The global off switch disables all scopes.
 * Reset (0,0) clears all overrides. Open/save are worker-only disk operations.
 * Do not perform them in DllMain or a draw callback. */
uint32_t thp_settings_get(uint64_t sim, uint64_t hair, ThpSettings* out);
uint32_t thp_settings_set(uint64_t sim, uint64_t hair, const ThpSettings* value);
uint32_t thp_settings_reset(uint64_t sim, uint64_t hair);
uint32_t thp_settings_preset(uint32_t preset, ThpSettings* out);
/* Atomic effective snapshot for one verified Sim and style. Eight floats
 * in GuideConfig order. On a zero return discard the output and reset. */
uint32_t thp_settings_guide_v1(uint64_t sim, uint64_t hair, float wetness,
                               float max_displacement, float* destination);
uint32_t thp_settings_open(void);
uint32_t thp_settings_save(void);
#ifdef __cplusplus
}
static_assert(sizeof(ThpSettings) == 48, "ThpSettings ABI V1");
#endif
