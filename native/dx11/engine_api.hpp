#pragma once
#include "guide_gpu.hpp"
#include "../post_skin/dx11_backend.hpp"
#include "../../include/hair/profile_bridge.h"
#include "../../include/hair/render_witness.h"
struct ThpWitnessScene;

namespace ts4hp {
// x64 MSVC host API, same SDK and header revision on both sides. Views
// are immutable and valid only for the duration of the call, except the
// owner-held COM bindings, which live through submission and retirement.
struct EnginePass {
    dx11::Recording state{};
    uint64_t command_list{},execution{};
};
struct EngineSetup {
    uint64_t profile{};
    ThpRenderStamp identity{};
    gpu::Contract primary{};
    const D3D11_INPUT_ELEMENT_DESC *layout{};
    uint32_t elements{},count{},capsule_capacity{};
    const EnginePass *passes{};
};
struct EngineUpdate {
    const ThpRenderWitness *witness{};
    ThpRenderStamp identity{};
    const EnginePass *passes{};
    uint32_t count{};
    gpu::Frame live{},qualified{};
    gpu::GuideFrame guides{};
    float wetness{};
};
struct EngineApi {
    uint32_t bytes,version;
    // Low-level simulation only. A compute result cannot issue a draw.
    void *(*create_guides)(ID3D11DeviceContext1*,uint64_t,uint64_t,uint64_t,uint32_t,
                           const gpu::GuideMesh*,uint32_t) noexcept;
    uint32_t (*step_guides)(void*,const gpu::Output*,const gpu::GuideFrame*,gpu::Correction*) noexcept;
    void (*destroy_guides)(void*) noexcept;
    decltype(&thp_profile_prepare_v1) prepare_profile;
    decltype(&thp_profile_view_v1) view_profile;
    decltype(&thp_profile_release_v1) release_profile;
    // Provision from an immutable worker profile. On the owning lane,
    // preflight the entire group before submitting its first draw. Do not
    // reuse buffers until all lists have completed in the reserved order.
    void *(*create)(const EngineSetup*) noexcept;
    uint32_t (*begin)(void*,const EngineUpdate*) noexcept;
    // 0 = no submission, call original. 1 = submitted once, 2 = submitted
    // once with failed restoration. Never replay a submitted draw.
    uint32_t (*issue)(void*,const EnginePass*,const ThpRenderWitness*) noexcept;
    void (*destroy)(void*) noexcept;
    uint32_t (*prepare_witness)(const ThpWitnessScene*,ThpRenderWitness**);
    decltype(&thp_render_witness_drop_v1) drop_witness;
    uint32_t (*capture_pass)(EnginePass*,const cas::Constants*) noexcept;
};
static_assert(sizeof(EngineApi)==112);
using GetEngine=const EngineApi *(*)(uint32_t);
}
extern "C"
#ifdef THP_ENGINE
__declspec(dllexport)
#endif
const ts4hp::EngineApi *thp_engine_v1(uint32_t bytes) noexcept;
