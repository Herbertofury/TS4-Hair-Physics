#pragma once
#include <windows.h>
#include <bcrypt.h>
#include <array>
#include <atomic>
#include <cstdint>
#include <cstring>
#include <mutex>
#include <cstdio>
#include "../sdk/reshade.hpp"
namespace thp_candidate {
using namespace reshade::api;
struct Signature { const char* fixture; uint64_t bytes; uint32_t count; uint8_t width; std::array<uint8_t,32> sha; uint64_t vertex_bytes;uint32_t vertices;uint32_t stride;std::array<uint8_t,32> vertex_sha; };
// Generated from exact authored GEOM raw index bytes, never inferred by count alone.
#include "fixture_signatures.inc"
struct Match { uint64_t handle=0,generation=0;device* owner=nullptr;size_t fixture=0;bool valid=false,reported=false,pair_reported=false,is_vertex=false; };
static constexpr uint64_t max_initial_bytes=1024*1024;
static constexpr uint32_t max_initial_hashes=128;
static constexpr uint64_t max_hash_bytes=32ull*1024*1024;
static std::array<Match,128> matches{};
static std::mutex mutex;
static std::atomic<uint32_t> hash_attempts{0};
static std::atomic<uint64_t> hashed_bytes{0};
static std::atomic<uint64_t> next_generation{1};
// Any missed potential mutation or exhausted record capacity invalidates all future
// identity claims. Never recover by guessing that an update did not affect us.
static std::atomic<bool> evidence_lost{false};
inline bool dx11(device* d) noexcept {return d && d->get_api()==device_api::d3d11;}
inline void init(device* d,const resource_desc& desc,const subresource_data* initial,resource_usage,resource res) noexcept {
 if(!dx11(d)||!res.handle||evidence_lost.load()||desc.type!=resource_type::buffer||(desc.flags&resource_flags::immutable)!=resource_flags::immutable||(desc.flags&(resource_flags::shared|resource_flags::shared_nt_handle|resource_flags::sparse_binding|resource_flags::dynamic))!=resource_flags::none||!initial||!initial->data||!desc.buffer.size||desc.buffer.size>max_initial_bytes||(desc.usage & (resource_usage::unordered_access | resource_usage::stream_output))!=resource_usage::undefined)return;
 const bool index=(desc.usage&resource_usage::index_buffer)==resource_usage::index_buffer;const bool vertex=(desc.usage&resource_usage::vertex_buffer)==resource_usage::vertex_buffer;if(index==vertex)return;
 bool candidate=false;for(const auto& s:signatures)if((vertex?s.vertex_bytes:s.bytes)==desc.buffer.size){candidate=true;break;}
 if(!candidate)return; if(hash_attempts.fetch_add(1)>=max_initial_hashes||hashed_bytes.fetch_add(desc.buffer.size)>max_hash_bytes-desc.buffer.size){evidence_lost.store(true);return;}
 std::array<uint8_t,32> digest{};
 // The public init_resource callback guarantees pointer lifetime for this call.
 // Only exact nominated index extent; no retained pointers or GPU mapping.
 if(BCryptHash(BCRYPT_SHA256_ALG_HANDLE,nullptr,0,static_cast<PUCHAR>(initial->data),static_cast<ULONG>(desc.buffer.size),digest.data(),static_cast<ULONG>(digest.size()))<0){evidence_lost.store(true);return;}
 size_t idx=signatures.size();for(size_t i=0;i<signatures.size();++i)if((vertex?signatures[i].vertex_bytes:signatures[i].bytes)==desc.buffer.size&&(vertex?signatures[i].vertex_sha:signatures[i].sha)==digest){if(idx!=signatures.size()){evidence_lost.store(true);return;}idx=i;}
 if(idx==signatures.size())return;
 std::unique_lock<std::mutex> lock(mutex,std::try_to_lock);if(!lock.owns_lock()){evidence_lost.store(true);return;}
 Match* slot=nullptr;for(auto& m:matches){if(m.valid&&m.owner==d&&m.handle==res.handle){evidence_lost.store(true);return;}if(!m.valid&&!slot)slot=&m;}
 if(!slot){evidence_lost.store(true);return;} const auto gen=next_generation.fetch_add(1);if(!gen){evidence_lost.store(true);return;}
 *slot={res.handle,gen,d,idx,true,false,false,vertex};
}
inline void invalidate(device* d,resource res) noexcept {
 if(!dx11(d)||!res.handle||evidence_lost.load())return;
 std::unique_lock<std::mutex> lock(mutex,std::try_to_lock);if(!lock.owns_lock()){evidence_lost.store(true);return;}
 for(auto& m:matches)if(m.valid&&m.owner==d&&m.handle==res.handle)m.valid=false;
}
inline void destroy(device* d,resource r) noexcept{invalidate(d,r);}
inline void device_destroy(device* d) noexcept{if(!dx11(d))return;std::unique_lock<std::mutex> lock(mutex,std::try_to_lock);if(!lock.owns_lock()){evidence_lost.store(true);return;}for(auto& m:matches)if(m.owner==d)m.valid=false;}
inline void map(device* d,resource r,uint64_t,uint64_t,map_access,void**) noexcept{invalidate(d,r);}
inline void unmap(device* d,resource r) noexcept{invalidate(d,r);}
inline bool update(device* d,const void*,resource dest,uint64_t,uint64_t) noexcept{invalidate(d,dest);return false;}
inline bool update_cmd(command_list* c,const void*,resource dest,uint64_t,uint64_t) noexcept{if(c)invalidate(c->get_device(),dest);return false;}
inline bool copy(command_list* c,resource,resource dest) noexcept{if(c)invalidate(c->get_device(),dest);return false;}
inline bool copy_region(command_list* c,resource,uint64_t,resource dest,uint64_t,uint64_t) noexcept{if(c)invalidate(c->get_device(),dest);return false;}
inline bool copy_texture(command_list* c,resource,uint32_t,const subresource_box*,resource dest,uint64_t,uint32_t,uint32_t) noexcept{if(c)invalidate(c->get_device(),dest);return false;}
inline bool query_copy(command_list* c,query_heap,query_type,uint32_t,uint32_t,resource dest,uint64_t,uint32_t) noexcept{if(c)invalidate(c->get_device(),dest);return false;}
inline uint64_t capture_bound_generation(device* d,resource r) noexcept{if(!dx11(d)||!r.handle||evidence_lost.load())return 0;std::unique_lock<std::mutex> lock(mutex,std::try_to_lock);if(!lock.owns_lock()){evidence_lost.store(true);return 0;}for(const auto& m:matches)if(m.valid&&m.owner==d&&m.handle==r.handle)return m.generation;return 0;}
inline void observe_draw(device* d,uint64_t index,uint64_t bound_generation,uint64_t offset,uint32_t width,uint32_t count,uint32_t first,int32_t base,uint32_t instances,uint64_t pipeline) noexcept{
 if(!dx11(d)||evidence_lost.load()||!pipeline||!bound_generation||offset!=0||first!=0||base!=0||instances!=1)return;
 const char* fixture=nullptr;uint64_t gen=0;bool same=false;
 {std::unique_lock<std::mutex> lock(mutex,std::try_to_lock);if(!lock.owns_lock()){evidence_lost.store(true);return;}
  for(auto& m:matches)if(m.valid&&!m.is_vertex&&!m.reported&&m.owner==d&&m.handle==index&&m.generation==bound_generation){const auto& s=signatures[m.fixture];if(s.width!=width||s.count!=count||s.bytes!=uint64_t(width)*count)return;if(evidence_lost.load())return;fixture=s.fixture;gen=m.generation;m.reported=true;same=true;break;}}
 if(same){char text[256]{};std::snprintf(text,sizeof(text),"TS4HP_OBSERVER_INITIAL_INDEX_BYTES_EXACT fixture=%s resource_generation=%llu count=%u width=%u hair_identity_unqualified=1",fixture,static_cast<unsigned long long>(gen),count,width);reshade::log::message(reshade::log::level::info,text);}
}
inline void observe_pair(device* d,uint64_t index,uint64_t index_generation,uint64_t vertex,uint64_t vertex_generation,uint64_t vertex_offset,uint32_t vertex_stride,uint32_t index_width,uint32_t count) noexcept {
 if(!dx11(d)||evidence_lost.load()||!index_generation||!vertex_generation||vertex_offset!=0||!vertex_stride)return;
 const char* fixture=nullptr;uint64_t vi=0,ii=0;
 {std::unique_lock<std::mutex> lock(mutex,std::try_to_lock);if(!lock.owns_lock()){evidence_lost.store(true);return;}
  Match* a=nullptr;Match* b=nullptr;for(auto& m:matches)if(m.valid&&m.owner==d){if(!m.is_vertex&&m.handle==index&&m.generation==index_generation)a=&m;else if(m.is_vertex&&m.handle==vertex&&m.generation==vertex_generation)b=&m;}
  if(!a||!b||a->pair_reported||a->fixture!=b->fixture)return;const auto& s=signatures[a->fixture];if(s.stride!=vertex_stride||s.count!=count||s.width!=index_width||s.vertices*uint64_t(s.stride)!=s.vertex_bytes||evidence_lost.load())return;
  fixture=s.fixture;vi=b->generation;ii=a->generation;a->pair_reported=true;}
 if(fixture){char text[256]{};std::snprintf(text,sizeof(text),"TS4HP_OBSERVER_INITIAL_VERTEX_INDEX_PAIR_BYTES_EXACT fixture=%s index_generation=%llu vertex_generation=%llu vertex_stride=%u hair_identity_unqualified=1",fixture,static_cast<unsigned long long>(ii),static_cast<unsigned long long>(vi),vertex_stride);reshade::log::message(reshade::log::level::info,text);}
}
}
