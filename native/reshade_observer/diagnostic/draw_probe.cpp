// R3. Observe actual D3D11 bindings at DrawIndexed, never substitute a draw.
// Only metadata is retained. Counts choose samples, never identity.
#include <d3d11_1.h>
#include "../candidate/identity_candidate.hpp"
#include <algorithm>

using namespace reshade;
using namespace reshade::api;
namespace {
namespace r2 = thp_candidate;
std::atomic_uint64_t frames{}, draws{}, hits{}, missed{}, layouts{}, shaders{};
std::atomic_uint32_t samples{}, frame_budget{};
std::atomic_bool lost_logged{};
std::atomic_uint64_t ages[43]{};
constexpr size_t general = r2::signatures.size()+2;
static_assert(general < 43);
struct Meta {
    device *owner{};
    uint64_t key{}, epoch{};
    char description[768]{};
};
Meta records[4096]{};
std::atomic_flag gate = ATOMIC_FLAG_INIT;
std::atomic_uint64_t epoch{1};
struct Guard {
    bool ok = !gate.test_and_set(std::memory_order_acquire);
    ~Guard() { if (ok) gate.clear(std::memory_order_release); }
};
size_t slot(uint64_t key) { return ((key >> 4) ^ (key >> 16)) % std::size(records); }
template<size_t N, typename... Args>
void append(char (&dest)[N], const char *fmt, Args... args) {
    const auto n = std::strlen(dest);
    if (n+1 < N) std::snprintf(dest+n,N-n,fmt,args...);
}
void pipeline_init(device *d,pipeline_layout,uint32_t n,const pipeline_subobject *objects,pipeline p) noexcept {
    if (!r2::dx11(d) || !p.handle || !objects || n>32) return;
    Meta m{d,p.handle,epoch.load()};
    for (uint32_t i=0;i<n;++i) {
        const auto &o=objects[i];
        if (!o.data || !o.count) continue;
        if (o.type==pipeline_subobject_type::input_layout && o.count<=32) {
            ++layouts;
            const auto *elements=static_cast<const input_element *>(o.data);
            append(m.description,"n%u",o.count);
            for(uint32_t j=0;j<o.count;++j) {
                const auto &e=elements[j];
                append(m.description,"/%.18s%u:%u@%u+%u*%u",e.semantic?e.semantic:"?",e.semantic_index,
                    static_cast<unsigned>(e.format),e.buffer_binding,e.offset,e.instance_step_rate);
            }
        } else if ((o.type==pipeline_subobject_type::vertex_shader || o.type==pipeline_subobject_type::pixel_shader) && o.count==1) {
            ++shaders;
            const auto &s=*static_cast<const shader_desc *>(o.data);
            if (!s.code || s.code_size<20 || std::memcmp(s.code,"DXBC",4)!=0) continue;
            // DXBC container identifier for telemetry only. No shader body retained.
            append(m.description,"%zu:",s.code_size);
            for(size_t j=4;j<20;++j) append(m.description,"%02x",unsigned(static_cast<const uint8_t *>(s.code)[j]));
        }
    }
    Guard lock;
    if (!lock.ok) {++epoch; ++missed; return;}
    records[slot(p.handle)] = m;
}
void pipeline_destroy(device *d,pipeline p) noexcept {
    if (!r2::dx11(d) || !p.handle) return;
    Guard lock;
    if (!lock.ok) {++epoch; ++missed; return;}
    auto &m=records[slot(p.handle)];
    if (m.owner==d && m.key==p.handle) m={};
}
template<class T,size_t N> void describe(char (&line)[N],device *d,const char *name,T *obj) {
    if (!obj) { append(line," %s=-",name); return; }
    const auto key=reinterpret_cast<uint64_t>(obj);
    {
        Guard lock;
        const auto &m=records[slot(key)];
        append(line," %s=%s",name, lock.ok && m.owner==d && m.key==key && m.epoch==epoch.load()?m.description:"?");
    }
    obj->Release();
}
bool draw_probe(command_list *list,uint32_t count,uint32_t instances,uint32_t first,int32_t base,uint32_t first_instance) noexcept {
    if (!list || !count || !instances || samples.load()>=384) return false;
    ++draws;
    if(count<900 || count%3) return false;
    size_t category=general;
    for (size_t i=0;i<r2::signatures.size();++i)
        if (count==r2::signatures[i].count) {category=i;break;}
    if(count==2724) category=general-1; // Known non-hair control, count alone is ambiguous.
    if(count==4371) category=general-2; // Duplicated source.
    if(category!=general) ++hits;
    const uint64_t frame=frames.load()+1;
    auto last=ages[category].load();
    if ((last && frame-last<(category==general?240u:90u)) || frame_budget.load()>=2) return false;
    device *d=list->get_device();
    if(!r2::dx11(d) || !ages[category].compare_exchange_strong(last,frame)) return false;
    auto *context=reinterpret_cast<ID3D11DeviceContext *>(list->get_native());
    if (!context || context->GetType()!=D3D11_DEVICE_CONTEXT_IMMEDIATE || frame_budget.fetch_add(1)>=2 || samples.fetch_add(1)>=384) return false;
    char line[2048]{};
    append(line,"TS4HP_R3 frame=%llu count=%u first=%u base=%d instances=%u start=%u group=%zu unqualified=1",
        frame,count,first,base,instances,first_instance,category);
    ID3D11InputLayout *ia=nullptr;
    ID3D11VertexShader *vs=nullptr;
    ID3D11PixelShader *ps=nullptr;
    context->IAGetInputLayout(&ia);
    context->VSGetShader(&vs,nullptr,nullptr);
    context->PSGetShader(&ps,nullptr,nullptr);
    const bool pipeline_bound = vs && ia;
    describe(line,d,"ia",ia);describe(line,d,"vs",vs);describe(line,d,"ps",ps);
    ID3D11Buffer *ib=nullptr;
    DXGI_FORMAT fmt{};
    UINT offset{};
    context->IAGetIndexBuffer(&ib,&fmt,&offset);
    if(ib) {
        D3D11_BUFFER_DESC b{};
        ib->GetDesc(&b);
        const auto width=fmt==DXGI_FORMAT_R16_UINT?2u:fmt==DXGI_FORMAT_R32_UINT?4u:0u;
        append(line," ib=%u+%u/%u:%u",width,offset,b.ByteWidth,unsigned(b.Usage));
        const auto key=reinterpret_cast<uint64_t>(ib);
        const auto gen=r2::capture_bound_generation(d,resource{key});
        if(pipeline_bound && first_instance==0) r2::observe_draw(d,key,gen,offset,width,count,first,base,instances,1);
        ID3D11Buffer *vertices[32]{};
        UINT stride[32]{}, offsets[32]{};
        context->IAGetVertexBuffers(0,32,vertices,stride,offsets);
        for(unsigned i=0;i<32;++i) if (auto *v=vertices[i]) {
            v->GetDesc(&b);
            append(line," v%u=%u+%u/%u:%u",i,stride[i],offsets[i],b.ByteWidth,unsigned(b.Usage));
            if (gen && pipeline_bound && !first_instance && !first && !offset && !base && instances==1) {
                const auto vk=reinterpret_cast<uint64_t>(v);
                r2::observe_pair(d,key,gen,vk,r2::capture_bound_generation(d,resource{vk}),offsets[i],stride[i],width,count);
            }
            v->Release();
        }
        ib->Release();
    }
    constexpr UINT slots=D3D11_COMMONSHADER_CONSTANT_BUFFER_API_SLOT_COUNT;
    ID3D11Buffer *cb[slots]{};
    UINT begin[slots]{}, length[slots]{};
    ID3D11DeviceContext1 *c1=nullptr;
    if(SUCCEEDED(context->QueryInterface(IID_PPV_ARGS(&c1)))) {
        c1->VSGetConstantBuffers1(0,slots,cb,begin,length);
        c1->Release();
    } else context->VSGetConstantBuffers(0,slots,cb);
    for (UINT i=0;i<slots;++i) if(cb[i]) {
        D3D11_BUFFER_DESC b{};cb[i]->GetDesc(&b);
        append(line," b%u=%u:%u@%u+%u",i,b.ByteWidth,unsigned(b.Usage),begin[i],length[i]);
        cb[i]->Release();
    }
    log::message(log::level::info,line);
    return false;
}
void present_probe(command_queue *q,swapchain *,const rect *,const rect *,uint32_t,const rect *) noexcept {
    if (!q || !r2::dx11(q->get_device())) return;
    frame_budget=0;
    const auto f=++frames;
    if (r2::evidence_lost.load() && !lost_logged.exchange(true))
        log::message(log::level::info,"TS4HP_OBSERVER_INDEX_EVIDENCE_LOST_FALLBACK_ONLY");
    if (f!=1 && f%600) return;
    char line[512]{};
    append(line,"TS4HP_R3_HEALTH present=%llu indexed=%llu count_hits=%llu samples=%u layouts=%llu shaders=%llu missed_metadata=%llu r2_hashes=%u r2_lost=%d",
        f,draws.load(),hits.load(),samples.load(),layouts.load(),shaders.load(),missed.load(),r2::hash_attempts.load(),int(r2::evidence_lost.load()));
    log::message(log::level::info,line);
}
void device_destroyed(device *d) noexcept { ++epoch; r2::device_destroy(d); }
template<bool Enable> void events() {
    #define EVENT(e,f) if constexpr(Enable) register_event<addon_event::e>(f); else unregister_event<addon_event::e>(f)
    EVENT(init_pipeline,pipeline_init);
    EVENT(destroy_pipeline,pipeline_destroy);
    EVENT(init_resource,r2::init);
    EVENT(destroy_resource,r2::destroy);
    EVENT(destroy_device,device_destroyed);
    EVENT(map_buffer_region,r2::map);
    EVENT(unmap_buffer_region,r2::unmap);
    EVENT(update_buffer_region,r2::update);
    EVENT(update_buffer_region_command,r2::update_cmd);
    EVENT(copy_resource,r2::copy);
    EVENT(copy_buffer_region,r2::copy_region);
    EVENT(copy_texture_to_buffer,r2::copy_texture);
    EVENT(copy_query_heap_results,r2::query_copy);
    EVENT(draw_indexed,draw_probe);
    EVENT(present,present_probe);
    #undef EVENT
}
}
extern "C" __declspec(dllexport) const char *NAME="TS4 Hair Physics - Draw Diagnostic R3";
extern "C" __declspec(dllexport) const char *DESCRIPTION="Bounded D3D11 metadata observations only, native rendering unchanged.";
extern "C" __declspec(dllexport) bool AddonInit(HMODULE addon,HMODULE host) noexcept {
    if (!addon || !host || !register_addon(addon,host)) return false;
    events<true>();
    log::message(log::level::info,"TS4HP_R3_REGISTERED_API21_OBSERVER_ONLY");
    return true;
}
extern "C" __declspec(dllexport) void AddonUninit(HMODULE addon,HMODULE host) noexcept {
    events<false>();
    unregister_addon(addon,host);
}
