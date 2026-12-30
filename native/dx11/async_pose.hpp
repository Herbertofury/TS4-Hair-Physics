#pragma once
#include "../post_skin/pose_contract.hpp"
#include <d3d11_1.h>
#include <wrl/client.h>
#include <atomic>
#include <array>
#include <cstdint>

namespace ts4hp::history {
using u64=uint64_t;
using u32=uint32_t;
using Microsoft::WRL::ComPtr;

// A domain is an observation epoch, not a claimed actor or hair identity.
// Retire the queue on context or device loss. Bump scene on owner changes.
struct Domain {
    u64 device{},context{},scene{};
    bool same(const Domain &b) const noexcept;
};

// Produced by the authoritative recorder for slot 0 while the buffer is
// bound. Map and unmap must be observed in that recording.
// Tokens and frame ordinals start at one. No pointer retained in receipts.
struct Source {
    Domain domain{};
    u64 frame{},batch{},draw{},buffer_generation{},revision{};
    u64 mapped{},unmapped{},bound{};
    u32 slot{},first_constant{},constant_count{},shader{};
    D3D11_MAP mode{};
    u64 used_joints{};
    u64 ordinal{};
    u32 index_count{},index_width{},morph_stride{};
    u32 shader_size{},cas_layout{};
    char shader_digest[65]{};
    u64 map_scope{};

};
struct HistoricalPose {
    Source source{};
    u64 execution{},submitted_frame{},read_frame{};
    ObjectPose value{};
    bool decoded{};
    u32 index_bytes{},vertex_bytes{},morph_bytes{},cb1_bytes{},cb4_bytes{};
    u64 index_revision{},vertex_revision{},morph_revision{},cb1_revision{},cb4_revision{};
};
struct ExtraRange {ID3D11Buffer *buffer{};u64 revision{};u32 offset{},bytes{};};
struct Geometry {
    ID3D11Buffer *indices{}, *vertices{};
    u64 index_revision{},vertex_revision{};
    u32 index_offset{},index_bytes{},vertex_offset{},vertex_bytes{};
    ExtraRange morph{},cb1{},cb4{};
};
// Caller preallocates outside render callbacks. Private volatile storage.
// Compute hashes on a worker. Do not persist original bytes.
struct Payload {
    static constexpr u32 cb_size=3072,ib_max=131072,vb_max=1048576,morph_max=524288,extra_max=65536;
    std::array<unsigned char,cb_size> constants;
    std::array<unsigned char,ib_max> indices;
    std::array<unsigned char,vb_max> vertices;
    std::array<unsigned char,morph_max> morph;
    std::array<unsigned char,extra_max> cb1,cb4;
};
struct Digests {
    using Digest=std::array<unsigned char,32>;
    Digest constants{},indices{},vertices{},morph{},cb1{},cb4{};
};
bool fingerprint(const HistoricalPose &sample,const Payload &bytes,Digests &out) noexcept;
enum class Result {
    ok, off, busy, full, invalid, stale, unsubmitted, wrong_list, replay,
    pending, no_data, unsupported, malformed, disabled
};

// Explicitly opt in for private historical diagnostics. No shader bindings,
// original writes, calls to ExecuteCommandList, or current-pose credentials.
// Use exactly one queue per exclusive deferred recording lane. Each callback
// makes one nonwaiting acquisition attempt. Retire missed batches explicitly.
class AsyncPose {
public:
    static constexpr size_t capacity=4;
    AsyncPose()=default;
    AsyncPose(const AsyncPose&)=delete;
    AsyncPose& operator=(const AsyncPose&)=delete;
    bool prepare(bool opt_in,ID3D11DeviceContext1 *deferred,ID3D11DeviceContext *immediate,
                 Domain domain,u64 max_age_frames,bool geometry=false) noexcept;
    Result record(ID3D11DeviceContext1 *deferred,ID3D11Buffer *slot0,const Source &proof,const Geometry *geometry=nullptr) noexcept;
    Result seal(ID3D11DeviceContext1 *deferred,u64 batch,ID3D11CommandList *list) noexcept;
    Result after_execute(ID3D11DeviceContext *immediate,ID3D11CommandList *list,u64 batch,
                         u64 execution,u64 frame,Domain current) noexcept;
    Result try_read(ID3D11DeviceContext *immediate,u64 frame,Domain current,HistoricalPose &out,Payload &bytes) noexcept;
    Result abandon(u64 batch) noexcept;
    Result retire() noexcept;
private:
    enum class State {free,recording,sealed,submitted};
    struct Channel {ComPtr<ID3D11Buffer> intermediate,staging;};
    struct Slot {
        Channel channels[6];
        u32 index_bytes{},vertex_bytes{},morph_bytes{},cb1_bytes{},cb4_bytes{};
        u64 index_revision{},vertex_revision{},morph_revision{},cb1_revision{},cb4_revision{};
        ComPtr<ID3D11CommandList> list;
        Source source{};
        u64 execution{},submitted{};
        State state=State::free;
        bool discarded{};
        void clear() noexcept;
    };
    void remove(u64 batch) noexcept;
    std::array<Slot,capacity> slots_{};
    std::atomic_flag gate_=ATOMIC_FLAG_INIT;
    ComPtr<ID3D11Device> device_;
    ComPtr<ID3D11DeviceContext1> deferred_;
    ComPtr<ID3D11DeviceContext> immediate_;
    Domain domain_{};
    u64 age_{},batch_{},draw_{},record_frame_{},execution_{},delivery_{},frame_{},submitted_batch_{};
    bool sealed_{},disabled_{},geometry_{};
};
} // namespace ts4hp::history
