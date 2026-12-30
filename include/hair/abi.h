#ifndef TS4_HAIR_ABI_H
#define TS4_HAIR_ABI_H
#include <stddef.h>
#include <stdint.h>
#ifdef _WIN32
# ifdef THP_BUILD_DLL
#  define THP_API __declspec(dllexport)
# else
#  define THP_API __declspec(dllimport)
# endif
#else
# define THP_API __attribute__((visibility("default")))
#endif
#ifdef __cplusplus
extern "C" {
#endif
/* Portable synthetic solver adapter, not a game hook. Handles are single-owner,
   use/destroy on the creating thread. Pointers must reference caller-owned valid
   memory for the stated count. No memory is allocated/freed by another module. */
typedef struct thp_guide thp_guide;
typedef struct thp_vec3 { float x, y, z; } thp_vec3;
typedef struct thp_sphere { thp_vec3 center; float radius; } thp_sphere;
enum { THP_ABI_VERSION = 1, THP_MAX_GUIDE_POINTS = 128, THP_MAX_COLLIDERS = 64 };
typedef enum thp_result { THP_OK=0, THP_INVALID=1, THP_FALLBACK=2 } thp_result;
THP_API uint32_t thp_abi_version(void);
THP_API thp_result thp_guide_create(const thp_vec3* rest, size_t count, thp_guide** output);
THP_API thp_result thp_guide_step(thp_guide* guide, thp_vec3 root, thp_vec3 acceleration,
                                 const thp_sphere* colliders, size_t collider_count);
THP_API thp_result thp_guide_copy_positions(const thp_guide* guide, thp_vec3* output, size_t count);
THP_API void thp_guide_destroy(thp_guide* guide);
#ifdef __cplusplus
}
#endif
#endif
