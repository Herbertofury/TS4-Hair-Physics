// Clean-room ReShade public SDK v6.9.1/API21 observer. This module never
// suppresses, replays, modifies, uploads, or reads back a game draw/resource.
// It is an opt-in supported host add-on, not a competing graphics proxy.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include "../sdk/reshade.hpp"
#include "identity_candidate.hpp"
#include <array>
#include <atomic>
#include <cstdint>
#include <mutex>
#include <unordered_map>
#include <cstdio>
#include <cstring>
using namespace reshade;
using namespace reshade::api;
namespace {
struct VertexBinding { uint64_t resource=0,offset=0; uint32_t stride=0;uint64_t generation=0; };
struct ContextState {
 std::array<VertexBinding,32> vertices{}; // D3D11 vertex input slot count, observer only
 uint64_t index=0,index_offset=0,pipeline=0,index_generation=0;uint32_t index_size=0;
 bool binding_known=false;
};
std::mutex contexts_mutex;
std::unordered_map<command_list*,ContextState> contexts;
std::atomic<uint64_t> devices{0},created_contexts{0},retired_contexts{0},buffers{0},pipelines{0},binds{0},indexed{0},draws{0},bound_indexed{0},presented{0},busy{0},invalid{0};
std::atomic<bool> active{false},first_device_logged{false},first_bound_logged{false},first_present_logged{false},loss_logged{false};
bool dx11(device* d) noexcept{return d&&d->get_api()==device_api::d3d11;}
bool dx11(command_list* c) noexcept{return c&&dx11(c->get_device());}
void log_once(std::atomic<bool>& flag,const char* text) noexcept{if(!flag.exchange(true,std::memory_order_relaxed))log::message(log::level::info,text);}
void on_init_device(device* d) noexcept{if(!dx11(d))return;devices.fetch_add(1,std::memory_order_relaxed);log_once(first_device_logged,"TS4HP_OBSERVER_API21_ACTUAL_DX11_DEVICE_OBSERVED_NO_DEFORMATION");}
void on_init(command_list* c) noexcept{
 if(!dx11(c))return;try{std::lock_guard<std::mutex> lock(contexts_mutex);if(!contexts.emplace(c,ContextState{}).second){invalid.fetch_add(1,std::memory_order_relaxed);return;}created_contexts.fetch_add(1,std::memory_order_relaxed);}catch(...){invalid.fetch_add(1,std::memory_order_relaxed);thp_candidate::evidence_lost.store(true);}
}
void on_destroy(command_list* c) noexcept{if(!c)return;try{std::lock_guard<std::mutex> lock(contexts_mutex);if(contexts.erase(c))retired_contexts.fetch_add(1,std::memory_order_relaxed);}catch(...){invalid.fetch_add(1,std::memory_order_relaxed);thp_candidate::evidence_lost.store(true);}}
template<class F> void with_context(command_list* c,F fn) noexcept{
 if(!c||!active.load(std::memory_order_relaxed))return;
 try{std::unique_lock<std::mutex> lock(contexts_mutex,std::try_to_lock);if(!lock.owns_lock()){busy.fetch_add(1,std::memory_order_relaxed);thp_candidate::evidence_lost.store(true);return;}auto it=contexts.find(c);if(it==contexts.end())return;fn(it->second);}catch(...){invalid.fetch_add(1,std::memory_order_relaxed);thp_candidate::evidence_lost.store(true);}
}
void on_reset(command_list* c) noexcept{with_context(c,[](ContextState& s){s=ContextState{};});}
void on_resource(device* d,const resource_desc& desc,const subresource_data* initial,resource_usage usage,resource r) noexcept{thp_candidate::init(d,desc,initial,usage,r);if(dx11(d)&&desc.type==resource_type::buffer)buffers.fetch_add(1,std::memory_order_relaxed);}
void on_bind_pipeline(command_list* c,pipeline_stage stages,pipeline p) noexcept{
 if((stages&pipeline_stage::vertex_shader)!=pipeline_stage::vertex_shader)return;
 with_context(c,[&](ContextState& s){s.pipeline=p.handle;pipelines.fetch_add(1,std::memory_order_relaxed);});
}
void on_bind_vertex(command_list* c,uint32_t first,uint32_t count,const resource* b,const uint64_t* offsets,const uint32_t* strides) noexcept{
 with_context(c,[&](ContextState& s){if(first>32||count>32-first||(!b&&count)||(!offsets&&count)||(!strides&&count)){s.binding_known=false;invalid.fetch_add(1,std::memory_order_relaxed);thp_candidate::evidence_lost.store(true);return;}for(uint32_t i=0;i<count;++i)s.vertices[first+i]={b[i].handle,offsets[i],strides[i],thp_candidate::capture_bound_generation(c->get_device(),b[i])};s.binding_known=true;binds.fetch_add(1,std::memory_order_relaxed);});
}
void on_bind_index(command_list* c,resource b,uint64_t offset,uint32_t size) noexcept{with_context(c,[&](ContextState& s){s.index=b.handle;s.index_offset=offset;s.index_size=size;s.index_generation=thp_candidate::capture_bound_generation(c->get_device(),b);});}
bool on_draw(command_list* c,uint32_t,uint32_t,uint32_t,uint32_t) noexcept{with_context(c,[](ContextState&){draws.fetch_add(1,std::memory_order_relaxed);});return false;}
bool on_indexed(command_list* c,uint32_t count,uint32_t instances,uint32_t first,int32_t base,uint32_t first_instance) noexcept{
 bool report=false;uint32_t stride=0,size=0;
 with_context(c,[&](ContextState& s){indexed.fetch_add(1,std::memory_order_relaxed);if(!s.binding_known||!s.pipeline||!s.index||!(s.index_size==2||s.index_size==4)||!count||!instances)return;for(const auto& v:s.vertices)if(v.resource&&v.stride){stride=v.stride;break;}if(!stride)return;thp_candidate::observe_draw(c->get_device(),s.index,s.index_generation,s.index_offset,s.index_size,count,first,base,instances,s.pipeline);if(s.index_offset==0&&first==0&&base==0&&instances==1)for(const auto& v:s.vertices)if(v.resource&&v.generation)thp_candidate::observe_pair(c->get_device(),s.index,s.index_generation,v.resource,v.generation,v.offset,v.stride,s.index_size,count);size=s.index_size;bound_indexed.fetch_add(1,std::memory_order_relaxed);report=!first_bound_logged.exchange(true,std::memory_order_relaxed);});
 if(report){char line[256]{};std::snprintf(line,sizeof(line),"TS4HP_OBSERVER_ACTUAL_INDEXED_DRAW_BINDINGS_OBSERVED index_count=%u instances=%u first_index=%u base_vertex=%d first_instance=%u first_bound_stride=%u index_size=%u hair_identity_unqualified=1 native_draw_unchanged=1",count,instances,first,base,first_instance,stride,size);log::message(log::level::info,line);}
 return false;
}
void on_present(command_queue* q,swapchain*,const rect*,const rect*,uint32_t,const rect*) noexcept{if(!q||!dx11(q->get_device()))return;presented.fetch_add(1,std::memory_order_relaxed);if(thp_candidate::evidence_lost.load())log_once(loss_logged,"TS4HP_OBSERVER_INDEX_EVIDENCE_LOST_FALLBACK_ONLY");log_once(first_present_logged,"TS4HP_OBSERVER_ACTUAL_DX11_PRESENT_OBSERVED_NO_DEFORMATION");}
}
// C ABI for a qualified same-host QA caller; no remote access, pipe or injection.
struct ObserverSnapshot {uint32_t size,version;uint64_t devices,created_contexts,retired_contexts,buffers,pipelines,binds,indexed,draws,bound_indexed,presented,busy,invalid;};
extern "C" __declspec(dllexport) bool thp_observer_snapshot(ObserverSnapshot* out,uint32_t size) noexcept{
 if(!out||size!=sizeof(ObserverSnapshot)||!active.load(std::memory_order_relaxed))return false;
 ObserverSnapshot result{sizeof(ObserverSnapshot),1,devices.load(),created_contexts.load(),retired_contexts.load(),buffers.load(),pipelines.load(),binds.load(),indexed.load(),draws.load(),bound_indexed.load(),presented.load(),busy.load(),invalid.load()};std::memcpy(out,&result,sizeof(result));return true;
}
extern "C" __declspec(dllexport) const char* NAME="TS4 Hair Physics - Supported DX11 Identity Diagnostic R2";
extern "C" __declspec(dllexport) const char* DESCRIPTION="Observer only. Actual hair/pose/deformation not enabled until exact native draw evidence is qualified.";
// Official 6.9.1 addon_manager.cpp calls these externally after module loading,
// passing the existing host module. No DllMain registration, loader search or hook.
extern "C" __declspec(dllexport) bool AddonInit(HMODULE addon,HMODULE host) noexcept{
 if(!addon||!host||active.load()||!register_addon(addon,host))return false;
 active.store(true);
 register_event<addon_event::copy_texture_to_buffer>(thp_candidate::copy_texture);register_event<addon_event::copy_query_heap_results>(thp_candidate::query_copy);register_event<addon_event::destroy_device>(thp_candidate::device_destroy);register_event<addon_event::destroy_resource>(thp_candidate::destroy);register_event<addon_event::map_buffer_region>(thp_candidate::map);register_event<addon_event::unmap_buffer_region>(thp_candidate::unmap);register_event<addon_event::update_buffer_region>(thp_candidate::update);register_event<addon_event::update_buffer_region_command>(thp_candidate::update_cmd);register_event<addon_event::copy_resource>(thp_candidate::copy);register_event<addon_event::copy_buffer_region>(thp_candidate::copy_region);
 register_event<addon_event::init_device>(on_init_device);register_event<addon_event::init_command_list>(on_init);register_event<addon_event::destroy_command_list>(on_destroy);
 register_event<addon_event::reset_command_list>(on_reset);register_event<addon_event::init_resource>(on_resource);register_event<addon_event::bind_pipeline>(on_bind_pipeline);
 register_event<addon_event::bind_vertex_buffers>(on_bind_vertex);register_event<addon_event::bind_index_buffer>(on_bind_index);register_event<addon_event::draw>(on_draw);register_event<addon_event::draw_indexed>(on_indexed);register_event<addon_event::present>(on_present);
 log::message(log::level::info,"TS4HP_OBSERVER_API21_HOST_REGISTRATION_OK_DRAW_MUTATION_DISABLED");return true;
}
extern "C" __declspec(dllexport) void AddonUninit(HMODULE addon,HMODULE host) noexcept{
 if(!active.exchange(false))return;
 unregister_event<addon_event::present>(on_present);unregister_event<addon_event::draw_indexed>(on_indexed);unregister_event<addon_event::draw>(on_draw);
 unregister_event<addon_event::bind_index_buffer>(on_bind_index);unregister_event<addon_event::bind_vertex_buffers>(on_bind_vertex);unregister_event<addon_event::bind_pipeline>(on_bind_pipeline);
 unregister_event<addon_event::init_resource>(on_resource);unregister_event<addon_event::reset_command_list>(on_reset);unregister_event<addon_event::destroy_command_list>(on_destroy);unregister_event<addon_event::init_command_list>(on_init);unregister_event<addon_event::init_device>(on_init_device);
 unregister_event<addon_event::copy_buffer_region>(thp_candidate::copy_region);unregister_event<addon_event::copy_resource>(thp_candidate::copy);unregister_event<addon_event::update_buffer_region_command>(thp_candidate::update_cmd);unregister_event<addon_event::update_buffer_region>(thp_candidate::update);unregister_event<addon_event::unmap_buffer_region>(thp_candidate::unmap);unregister_event<addon_event::map_buffer_region>(thp_candidate::map);unregister_event<addon_event::destroy_resource>(thp_candidate::destroy);unregister_event<addon_event::destroy_device>(thp_candidate::device_destroy);unregister_event<addon_event::copy_query_heap_results>(thp_candidate::query_copy);unregister_event<addon_event::copy_texture_to_buffer>(thp_candidate::copy_texture);
 {std::lock_guard<std::mutex> lock(contexts_mutex);contexts.clear();}
 unregister_addon(addon,host);
}