#pragma once
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
// 1 accepted, 0 detached. Exactly one start per game process.
__declspec(dllexport) uint32_t thp_dx11_start_v1(const wchar_t *log_path);
// 0 detached, 1 observing, 2 stopped, 3 unsupported or failed.
__declspec(dllexport) uint32_t thp_dx11_status_v1(void);
__declspec(dllexport) uint32_t thp_dx11_stop_v1(void);
#ifdef __cplusplus
}
#endif
