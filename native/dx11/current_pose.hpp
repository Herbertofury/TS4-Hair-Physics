#pragma once
#include <d3d11_1.h>
#include <wrl/client.h>
#include <array>
#include <cstdint>

namespace ts4hp::gpu {
using u32=uint32_t;
using u64=uint64_t;
using Microsoft::WRL::ComPtr;

// These lanes come from resolved GEOM weights remapped into the verified
// current draw palette, in submitted vertex order. Never derive from history.
struct Skin {u32 joints{},weights{};};
struct Contract {
    ID3D11DeviceContext1 *context{};
    ID3D11InputLayout *layout{};
    ID3D11VertexShader *vs{};
    u64 device_generation{},context_generation{},owner{},topology{},palette{},stage_generation{};
    u32 bytes{};
    std::array<char,65> hash{};
};
struct Input {
    ID3D11Buffer *buffer{};
    u64 generation{},revision{};
    u32 offset{},bytes{}; // bytes for both IA and constant data
    bool ranged{};        // explicit VSSetConstantBuffers1 range
    // For deferred ranged bindings on an emulated list, track the last
    // observed reset/unbind (or transition away from this buffer) and
    // the subsequent bind. Clear transition on an unproven range change.
    u64 transition{},bind{};
};
struct Frame {
    Contract contract{};
    Input base{},morph{},object{},scales{};
    u64 frame{},pose{},draw{},serial{};
    // Deferred: the recorder has observed every relevant command since
    // reset, including predication and CS state. No stale snapshots allowed.
    // CS, b0..2, t0..3 and u0..1 (also u2 when preparing shading axes) must be empty.
    // Unbind prior result SRVs
    // in every consumer stage before reuse. Draw IDs must be unique lane-wide.
    bool complete{},compute_slots_empty{},unpredicated{};
    u64 tick{}; // physics clock, distinct from frame and draw
};
struct Output {
    // Borrowed until the next dispatch. Consume in order in the SAME list.
    // tPose = Buffer<float4>: vertices, roots, then 60 x 3 world rows.
    // tGuard = Buffer<uint>: error bits, draw.lo, draw.hi, vertex count.
    // Consumer MUST refuse deltas unless all four guard words match.
    ID3D11ShaderResourceView *pose{},*guard{};
    u32 vertices{},roots{};
    u64 draw{},frame{},pose_generation{};
    // VS933/992, or the verified VS931 producer of a VS992 pair.
    // Buffer<float4> at [2*i] = world normal and [2*i+1]
    // = world tangent, both w=0. Same current draw guard as pose.
    ID3D11ShaderResourceView *axes{};
    ID3D11DeviceContext1 *context{};
    u64 owner{},topology{},palette{},tick{};
};
struct Stamp {
    u64 owner{},tick{},frame{},pose{},topology{},palette{},draw{},contact{},group{};
    u32 vertices{},passes{}; // bits in order 658,900,902,931,933,967,992
};
static_assert(sizeof(Stamp)==80);
struct Residual {
    Stamp certificate{};
    // Borrow only a successful packet, after Rust's full-pass preflight,
    // full-mesh contact certification and exact actor/pose verification.
    const float *source{}; // one float4 per native vertex, w=1
    const float *palette{}; // 180 float4 world rows; inactive rows zero
    const float *changes{}; // three padded float4s per vertex
};
struct Correction {
    // Bind only within this immutable, prevalidated group before reuse.
    // Guarded cas.hlsl consumes deltas (t1), guard (t2) and the CURRENT
    // independent expected group (b6). No draw is authorized by this view.
    ID3D11ShaderResourceView *deltas{},*guard{};
    ID3D11Buffer *expected{};
    Stamp stamp{};
};
class CurrentPose {
public:
    CurrentPose()=default;
    CurrentPose(const CurrentPose&)=delete;
    CurrentPose &operator=(const CurrentPose&)=delete;
    bool prepare(const Contract&,const D3D11_INPUT_ELEMENT_DESC*,u32 elements,
                 const Skin*,u32 vertices,const u32 *root_indices,u32 roots,u32 companion_stage=0) noexcept;
    // True means enqueued, not that the GPU accepted the data. A false
    // return clears Output. Neither path takes ownership of a draw.
    bool dispatch(const Frame &live,const Frame &qualified,Output&) noexcept;
    // Required CAS variants are established before the first pass, from
    // the same full-pass inventory used by the Rust Packet::passes gate.
    bool prepare_correction(u32 required_mask) noexcept;
    bool correct(const Frame &live,const Stamp &expected,const Residual &solver,Correction&) noexcept;
private:
    Contract key_{};
    ComPtr<ID3D11Device> device_;
    ComPtr<ID3D11ComputeShader> shader_,finalize_;
    ComPtr<ID3D11Buffer> data_[4],constants_;
    ComPtr<ID3D11ShaderResourceView> inputs_[4],outputs_[3];
    ComPtr<ID3D11UnorderedAccessView> targets_[3];
    u32 vertices_{},roots_{},palette_start_{},row_count_{};
    u64 used_{},last_draw_{},last_frame_{},last_pose_{},last_serial_{};
    bool disabled_{},emulated_{};
    Frame submitted_{};
    u64 corrected_{};
    u32 required_{};
    ComPtr<ID3D11ComputeShader> validate_,publish_;
    ComPtr<ID3D11Buffer> residual_,stamp_;
    ComPtr<ID3D11ShaderResourceView> input_delta_,corrected_views_[2];
    ComPtr<ID3D11UnorderedAccessView> corrected_uav_[2];
};
} // namespace ts4hp::gpu
