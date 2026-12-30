#include "hair/abi.h"
#include "hair/solver.hpp"
#include <array>
#include <cmath>
#include <memory>
#include <span>
#include <thread>
#include <vector>

struct thp_guide {
    hair::Guide guide;
    std::thread::id owner = std::this_thread::get_id();
};
namespace {
bool finite(thp_vec3 v) noexcept {
    return std::isfinite(v.x) && std::isfinite(v.y) && std::isfinite(v.z);
}
hair::Vec3 convert(thp_vec3 v) noexcept { return {v.x,v.y,v.z}; }
bool owned(const thp_guide* g) noexcept {
    return g && g->owner == std::this_thread::get_id();
}
}
extern "C" {
uint32_t thp_abi_version(void) { return THP_ABI_VERSION; }
thp_result thp_guide_create(const thp_vec3* rest, size_t count, thp_guide** output) {
    if (!output) return THP_INVALID;
    *output=nullptr;
    if (!rest || count<2 || count>THP_MAX_GUIDE_POINTS) return THP_INVALID;
    try {
        std::vector<hair::Vec3> points;
        points.reserve(count);
        for (size_t i=0;i<count;++i) {
            if (!finite(rest[i])) return THP_INVALID;
            points.push_back(convert(rest[i]));
        }
        auto g=std::make_unique<thp_guide>();
        if (!hair::initialize(g->guide, points)) return THP_INVALID;
        *output=g.release();
        return THP_OK;
    } catch (...) { return THP_FALLBACK; }
}
thp_result thp_guide_step(thp_guide* g, thp_vec3 root, thp_vec3 acceleration,
                          const thp_sphere* colliders, size_t collider_count) {
    if (!owned(g) || !finite(root) || !finite(acceleration) ||
        collider_count>THP_MAX_COLLIDERS || (collider_count && !colliders)) return THP_INVALID;
    std::array<hair::Sphere, THP_MAX_COLLIDERS> local{};
    for (size_t i=0;i<collider_count;++i) {
        if (!finite(colliders[i].center) || !std::isfinite(colliders[i].radius) ||
            colliders[i].radius < 0) return THP_INVALID;
        local[i]={convert(colliders[i].center),colliders[i].radius};
    }
    try {
        return hair::step(g->guide, convert(root), convert(acceleration),
                          std::span<const hair::Sphere>(local.data(),collider_count),hair::Config{})
               ? THP_OK : THP_FALLBACK;
    } catch (...) { return THP_FALLBACK; }
}
thp_result thp_guide_copy_positions(const thp_guide* g, thp_vec3* output, size_t count) {
    if (!owned(g) || !output || count!=g->guide.position.size()) return THP_INVALID;
    for (size_t i=0;i<count;++i) {
        const auto &p=g->guide.position[i];
        output[i]={p.x,p.y,p.z};
    }
    return THP_OK;
}
void thp_guide_destroy(thp_guide* g) {
    // Lifetime contract: only owning thread may destroy. Cross-thread calls
    // deliberately leave the handle intact for its owner to clean up.
    if (owned(g)) delete g;
}
}
