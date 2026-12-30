#pragma once
#include <d3d11_1.h>
#include <wrl/client.h>
#include <cstddef>
#include <cstdint>
#include <array>
#include "cas_shaders/contract.hpp"
#include "../dx11/current_pose.hpp"

namespace ts4hp::dx11 {
using u32 = uint32_t;
using u64 = uint64_t;
using Microsoft::WRL::ComPtr;

// The qualifying adapter owns all native references through the callback.
// A range is either DrawIndexed or a single-instance DrawIndexedInstanced.
struct Range {
    u32 count{}, instances{}, first{};
    int32_t base{};
    u32 start{};
    bool instanced{};
    bool same(const Range &r) const noexcept;
};
struct Mesh {
    ID3D11Buffer *vertices{}, *indices{};
    ID3D11InputLayout *layout{};
    ID3D11VertexShader *vs{};
    ID3D11PixelShader *ps{};
    DXGI_FORMAT format{};
    u32 vertex_offset{}, index_offset{}, vertex_count{};
    u64 vertex_generation{}, index_generation{}, topology_generation{}, device_generation{};
    Range range{};
    // Capture this digest and size from the exact CreateVertexShader event.
    // A missing receipt is never interpreted as the legacy VS924 path.
    std::array<char,65> vs_hash{};
    u32 vs_bytes{};
    u64 shader_generation{},pass_generation{};
    ID3D11Buffer *morph{};
    u64 morph_generation{};
    u32 morph_offset{},morph_stride{};
    // Nonzero together selects the gated GPU-only path. Owner pins the
    // resolved instance, not a Sim selection, mesh digest or buffer address.
    u64 owner_token{},palette_generation{};
    u32 required_passes{};
    u32 stage() const noexcept;
    bool same(const Mesh &m) const noexcept;
};

struct Constant {
    ID3D11Buffer *buffer{};
    u64 lifetime{},revision{};
    // Both zero denotes a whole-buffer binding, otherwise D3D11.1 units.
    u32 first{},count{};
    bool same(const Constant &v) const noexcept;
};
struct Pass {
    using Bindings=std::array<Constant,6>;
    Bindings source{},prior{};
    // Copy the verified submission-time transform values. No caller-owned
    // slice pointer survives qualification. Retire on any rebind or update.
    bool capture(const Mesh &mesh,u64 draw,const cas::Constants &c) noexcept;
    bool valid(const Mesh &mesh,u64 draw,u64 pose,ID3D11Device *d) const noexcept;
    bool same(const Pass &p) const noexcept;
private:
    friend class Ticket;
    Bindings pinned_{};
    Mesh owner_{};
    u64 draw_{},pass_{},shader_{},pose_{};
    u32 program_{};
    std::array<float,16> inverse_{};
};

// Supplied by the recording owner. Deferred contexts cannot be reconstructed
// using immediate-context getters. Advance serial on every bind/mutation and
// invalidate the record on unknown command state, list reset or lifetime loss.
// Legacy controls require whole CB2. CAS uses explicit source/prior ranges.
struct Recording {
    ID3D11DeviceContext *context{};
    Mesh mesh{};
    ID3D11Buffer *vs_cb2{};
    ID3D11GeometryShader *gs{};
    ID3D11ShaderResourceView *gs_srv[3]{};
    ID3D11Buffer *gs_cb2{};
    D3D11_PRIMITIVE_TOPOLOGY topology{};
    u32 stride{};
    u64 serial{}, context_generation{}, draw_token{};
    bool complete{}, whole_constants{}, no_stream_output{};
    Pass pass{};
    u64 pose_token{};
    // Independent live receipt produced after validating all pass bindings.
    // The group source draw ordinal may differ from this pass's draw token.
    gpu::Stamp expected_group{};
    Constant gs_cb6{};
    bool gpu_slots_verified{}; // GS t2/b6 known; no outstanding UAV writers
    bool same(const Recording &r) const noexcept;
    void invalidate() noexcept { *this={}; }
};

// One lane per live context generation. Keep this object across list resets
// and stream replacement. Its monotonic sequence retires stale tickets.
class Lane {
public:
    Lane(ID3D11DeviceContext *context,u64 generation) noexcept:
        context_(context),generation_(generation) {}
    Lane(const Lane&)=delete;
    Lane &operator=(const Lane&)=delete;
private:
    friend class Ticket;
    ID3D11DeviceContext *const context_;
    const u64 generation_;
    u64 last_{}, active_{};
    bool disabled_{};
};

// Create once per exact mesh/pass and exclusive recording lane, outside draw.
// corners are the qualified absolute vertex indices after applying BaseVertex.
// Their order is local to this range, i.e. starts at its first triangle.
class Stream {
public:
    explicit Stream(Lane &lane) noexcept:lane_(lane){}
    Stream(const Stream&)=delete;
    Stream &operator=(const Stream&)=delete;
    bool prepare(ID3D11Device *device,const Mesh &mesh,const uint32_t *corners,
                 size_t count) noexcept;
    bool disabled() const noexcept { return disabled_; }
private:
    friend class Ticket;
    Mesh mesh_{};
    ComPtr<ID3D11Device> device_;
    ComPtr<ID3D11GeometryShader> shader_;
    ComPtr<ID3D11Buffer> deltas_;
    ComPtr<ID3D11Buffer> inverse_;
    ComPtr<ID3D11Buffer> expected_;
    ComPtr<ID3D11ShaderResourceView> views_[2];
    Lane &lane_;
    u64 active_{};
    gpu::Stamp last_group_{};
    bool disabled_{};
};

// Use only inside the original host draw callback, on that context's thread.
// The caller must first validate the exact shader/palette, corner ordering,
// pose, coverage of all passes, immutable resource generations and collision
// proof. This class never infers those facts from graphics bindings.
class Ticket {
public:
    Ticket(Stream &stream,const Recording &recording,u64 expected_draw) noexcept;
    Ticket(Stream&,Recording&&,u64)=delete;
    Ticket(const Ticket&)=delete;
    Ticket &operator=(const Ticket&)=delete;
    ~Ticket();
    bool instanced() const noexcept {return saved_.mesh.range.instanced;}
    u64 upload(u64 draw,const float *deltas,size_t vertices) noexcept;
    u32 issue(u64 draw,u64 stream,Range range) noexcept;
    // Same-command-lane only, after complete group preflight. No call
    // to upload(). The producer owns the views until the call returns.
    // 0 = not issued, 1 = issued/restored, 2 = issued/disable. Even a
    // shader-side fallback is issued once and must NEVER be replayed.
    bool ready_gpu(u64 draw) const noexcept;
    u32 issue_gpu(u64 draw,Range range,const gpu::Correction &packet) noexcept;
private:
    bool current(u64 draw) const noexcept;
    u32 submit(Range range,const gpu::Correction *packet) noexcept;
    Stream &stream_;
    const Recording &live_;
    const Recording saved_;
    const DWORD thread_;
    u64 expected_{}, token_{};
    bool consumed_{};
};
}
extern "C" uint64_t thp_dx11_upload_v1(void *ticket,uint64_t draw_token,const float *deltas,size_t vertex_count);
extern "C" uint32_t thp_dx11_issue_v1(void *ticket,uint64_t draw_token,uint64_t stream_token,
    uint32_t count,uint32_t instances,uint32_t first,int32_t base,uint32_t start);

