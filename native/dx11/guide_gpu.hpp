#pragma once
#include "current_pose.hpp"
#include <memory>
namespace ts4hp::gpu {
struct GuideMesh {
    u32 vertices{},triangles{},nodes{},chains{};
    const u32 *indices{}, *node_vertex{}, *guide4{}, *binding4{}, *links{};
};
struct GuideConfig {
    // Verified elapsed seconds between consecutive pose samples.
    float dt=1.f/120,gravity=9.81f,inertia=1,damping=1;
    float strength=1,stiffness=1,wetness=0,max_displacement=.1f;
};
struct GuideFrame {
    Stamp stamp{};
    GuideConfig options{};
    // Four float4 rows per capsule. Previous A plus radius, previous B
    // plus clearance, current A and B. World space, corresponding tick.
    // Tick is the consecutive source observation ordinal. Do not derive dt
    // from camera motion, pass count or the wall clock. For elapsed times
    // above 1/120 s the host must certify linear native motion and capsule
    // paths, or split at known samples. A camera-only refresh uses dt=0,
    // the same tick, pose and contacts, and a new frame and draw token.
    const float *capsules{};
    u32 count{};
    bool reset{},complete_colliders{},all_passes_verified{},empty_compute_slots{};
};
class GuideGpu {
public:
    GuideGpu();
    ~GuideGpu();
    GuideGpu(const GuideGpu&)=delete;
    GuideGpu& operator=(const GuideGpu&)=delete;
    // Provision on a worker before recording. Owner and topology identify
    // one resolved actor instance and mesh generation, never a COM pointer.
    bool prepare(ID3D11DeviceContext1 *context,u64 owner,u64 topology,u64 palette,
                 u32 passes,const GuideMesh &mesh,u32 capsule_capacity);
    // Caller verifies the current actor, tick and clip before this call.
    // Reserve CS b0..2, t0..7 and u0..1 and consume on this exact lane.
    // One recording per tick, then reuse the immutable packet across passes.
    // The returned Correction is invalid after another dispatch. No CPU
    // readback. The GS must check its GPU status for every invocation.
    // Match thp_settings_guide_v1. Menu IDs are distinct from the render token.
    using ReadControls=u32(*)(u64,u64,float,float,float*);
    bool step_configured(const Output &pose,GuideFrame input,u64 sim,u64 hair,float wet,
                         ReadControls reader,Correction &packet) noexcept;
    bool step(const Output &pose,const GuideFrame &input,Correction &packet) noexcept;
private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
};
}
