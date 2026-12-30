#pragma once
#include <d3d11_1.h>
#include <wrl/client.h>
#include <cstddef>
#include <cstdint>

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
    bool same(const Mesh &m) const noexcept;
};

// Supplied by the recording owner. Deferred contexts cannot be reconstructed
// using immediate-context getters. Advance serial on every bind/mutation and
// invalidate the record on unknown command state, list reset or lifetime loss.
// CB2 must be a whole buffer. Ranged constant bindings are unsupported.
struct Recording {
    ID3D11DeviceContext *context{};
    Mesh mesh{};
    ID3D11Buffer *vs_cb2{};
    ID3D11GeometryShader *gs{};
    ID3D11ShaderResourceView *gs_srv[2]{};
    ID3D11Buffer *gs_cb2{};
    D3D11_PRIMITIVE_TOPOLOGY topology{};
    u32 stride{};
    u64 serial{}, context_generation{}, draw_token{};
    bool complete{}, whole_constants{}, no_stream_output{};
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
    ComPtr<ID3D11ShaderResourceView> views_[2];
    Lane &lane_;
    u64 active_{};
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
private:
    bool current(u64 draw) const noexcept;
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

