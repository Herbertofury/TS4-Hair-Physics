#pragma once
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
// Script host calls outside DllMain. Start accepts a worker, not a motion claim.
__declspec(dllexport) uint32_t thp_menu_start_v1(void);
__declspec(dllexport) uint32_t thp_menu_stop_v1(void);
// Publish the selected, qualified persistent target only. Zero on ambiguity,
// device loss or selection change. Active means a proven replacement drew.
// A missing heartbeat returns to global-only controls after 750 ms.
__declspec(dllexport) uint32_t thp_menu_observe_v1(uint64_t sim, uint64_t hair,
    uint32_t owner_verified, uint32_t motion_active);
#ifdef __cplusplus
}
#endif
