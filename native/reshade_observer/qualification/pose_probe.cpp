// R4 observes public CPU submissions. Deferred recording does not prove execution.
#include <d3d11.h>
#include "../sdk/reshade.hpp"
#include <bcrypt.h>
#include "pose_contract.hpp"
#include "recording.hpp"
#include <atomic>
#include <cstdio>
#include <new>
using namespace reshade;
using namespace reshade::api;
namespace {
using u64=uint64_t;
using u32=uint32_t;
struct Digest { char value[65]{}; };
Digest sha(const void *p,size_t n) {
    Digest out;
    if(!p || !n || n>1024*1024) return out;
    UCHAR result[32]{};
    if(BCryptHash(BCRYPT_SHA256_ALG_HANDLE,nullptr,0,(PUCHAR)p,static_cast<ULONG>(n),result,32)<0) return out;
    constexpr char hex[]="0123456789abcdef";
    for(size_t i=0;i<32;++i) { out.value[2*i]=hex[result[i]>>4]; out.value[2*i+1]=hex[result[i]&15]; }
    return out;
}
std::atomic_uint64_t epoch{1},generation{1},frame{},indexed{},skinned{},created{},mapped{},uploads{},dropped{},matched{},sha_bytes{};
bool dx11(device *d) { return d && d->get_api()==device_api::d3d11; }
struct Key { device *d{};u64 id{},epoch{},gen{}; };
struct Buffer : Key {
    u64 bytes{},mask{},updated{};
    u32 role{},flags{},kind{};
    Digest digest{};
};
struct Stage : Key {
    u32 ref{},bytes{};
    bool blend{},packed{};
    Digest digest{};
};
template<class T,size_t N> struct Table {
    struct Row { std::atomic_flag busy=ATOMIC_FLAG_INIT; std::atomic_bool invalid{}; T data{}; };
    Row rows[N]{};
    template<class F> void visit(u64 id,F fn) {
        if(!id) return;
        auto &row=rows[((id>>4)^(id>>16)^(id>>24))%N];
        if(row.busy.test_and_set(std::memory_order_acquire)){ row.invalid=true;++dropped;return; }
        if(row.invalid.exchange(false)) row.data={};
        fn(row.data);
        row.busy.clear(std::memory_order_release);
    }
    T lookup(device *d,u64 id) {
        T out{};
        visit(id,[&](T &v){ if(v.d==d && v.id==id && v.epoch==epoch.load()) out=v; });
        return out;
    }
    void erase(device *d,u64 id) {
        visit(id,[&](T &v){ if(v.d==d && v.id==id) v={}; });
    }
};
Table<Buffer,32768> buffers;
Table<Stage,16384> stages;
constexpr u32 ib_role=1,vb_role=2,cb_role=3;
struct Cb : Key { ts4hp::ObjectPose value{}; };
Table<Cb,256> constants;
void record(Buffer &b,const void *data,u64 offset,u64 size,u32 kind) {
    b.kind=kind;b.updated=generation++;b.digest={};b.mask=0;
    size=ts4hp::upload_length(b.bytes,offset,size,kind);
    if(!data || !size) return;
    if(b.role==ib_role && size>=300 && sha_bytes.fetch_add(size)<64ull*1024*1024)
        b.digest=sha(data,size);
    if(b.role==vb_role && size%36==0 && size>=360 && sha_bytes.fetch_add(size)<64ull*1024*1024) {
        const auto *p=static_cast<const uint8_t *>(data);
        for(size_t i=0;i<size;i+=36) for(unsigned j=0;j<4;++j) if(p[i+28+j]) {
            if (p[i+24+j]>=60) { b.mask=0;return; }
            b.mask |= uint64_t{1}<<p[i+24+j];
        }
    }
    if(b.role==cb_role && size==sizeof(ts4hp::ObjectPose)) {
        ++uploads;
        constants.visit(b.id,[&](Cb &v){
            static_cast<Key &>(v)={b.d,b.id,b.epoch,b.updated};
            std::memcpy(&v.value,data,sizeof(v.value));
        });
    }
}
void init(device *d,const resource_desc &desc,const subresource_data *data,resource_usage,resource r) noexcept {
    if(!dx11(d)||desc.type!=resource_type::buffer || !desc.buffer.size) return;
    const bool ib=(desc.usage&resource_usage::index_buffer)!=resource_usage::undefined;
    const bool vb=(desc.usage&resource_usage::vertex_buffer)!=resource_usage::undefined;
    const bool cb=(desc.usage&resource_usage::constant_buffer)!=resource_usage::undefined;
    if(int(ib)+int(vb)+int(cb)!=1) return;
    Buffer b{};
    static_cast<Key &>(b)={d,r.handle,epoch.load(),generation++};
    b.bytes=desc.buffer.size;b.role=ib?ib_role:vb?vb_role:cb_role;b.flags=static_cast<u32>(desc.flags);
    if(cb && b.bytes==sizeof(ts4hp::ObjectPose)) ++created;
    if(data && data->data) record(b,data->data,0,b.bytes,1);
    buffers.visit(r.handle,[&](Buffer &v){v=b;});
}
void destroy(device *d,resource r) noexcept {buffers.erase(d,r.handle);}
void device_end(device *) noexcept { ++epoch; }
void upload(device *d,resource r,const void *p,u64 start,u64 n,u32 kind) {
    const auto b=buffers.lookup(d,r.handle);
    if(!b.gen) return;
    if(kind==4 && b.role==cb_role && b.bytes==sizeof(ts4hp::ObjectPose)) ++mapped;
    auto next=b; record(next,p,start,n,kind);
    buffers.visit(r.handle,[&](Buffer &v){
        if(v.gen==b.gen && v.updated==b.updated) v=next;
        else if(v.gen==b.gen) v={};
    });
}
void map_buffer(device *d,resource r,u64,u64,map_access,void **) noexcept {upload(d,r,nullptr,0,0,4);}
bool update(device *d,const void *p,resource r,u64 offset,u64 size) noexcept {upload(d,r,p,offset,size,2);return false;}
bool update_cmd(command_list *c,const void *p,resource r,u64 offset,u64 size) noexcept {if(c)upload(c->get_device(),r,p,offset,size,3);return false;}
bool copy_all(command_list *c,resource,resource dst) noexcept {if(c)upload(c->get_device(),dst,nullptr,0,0,5);return false;}
bool copy_part(command_list *c,resource,u64,resource dst,u64,u64) noexcept {return copy_all(c,{},dst);}
void pipeline_start(device *d,pipeline_layout,u32 count,const pipeline_subobject *objects,pipeline p) noexcept {
    if(!dx11(d) || !objects || !p.handle || count>32) return;
    Stage s{};
    static_cast<Key &>(s)={d,p.handle,epoch.load(),generation++};
    for(u32 i=0;i<count;++i){
        const auto &o=objects[i];
        if(!o.count || !o.data) continue;
        if(o.type==pipeline_subobject_type::input_layout && o.count<=32){
            const auto *e=static_cast<const input_element *>(o.data);
            constexpr const char *names[]={"POSITION","NORMAL","TEXCOORD","TEXCOORD","COLOR","BLENDINDICES","BLENDWEIGHT","TANGENT"};
            constexpr u32 idx[]={0,0,0,1,1,0,0,0}, fmt[]={13,28,37,37,28,30,28,28}, off[]={0,8,12,16,20,24,28,32};
            s.packed=o.count==8;
            for(u32 k=0;k<o.count;++k) {
                const auto &a=e[k];
                if(a.semantic && !_stricmp(a.semantic,"BLENDINDICES")) s.blend=true;
                if(k>=8 || !a.semantic || _stricmp(a.semantic,names[k]) || a.semantic_index!=idx[k] ||
                    static_cast<u32>(a.format)!=fmt[k] || a.offset!=off[k] || a.buffer_binding || a.instance_step_rate) s.packed=false;
            }
        } else if(o.type==pipeline_subobject_type::vertex_shader && o.count==1){
            const auto &v=*static_cast<const shader_desc *>(o.data);
            if(v.code_size>0 && v.code_size<=65536) {
                s.bytes=static_cast<u32>(v.code_size);
                s.digest=sha(v.code,v.code_size);
                s.ref=ts4hp::stage_id(v.code_size,s.digest.value);
                if(s.ref) ++matched;
            }
        }
    }
    if(s.bytes||s.blend) stages.visit(p.handle,[&](Stage &v){v=s;});
    else stages.erase(d,p.handle);
}
void pipeline_end(device *d,pipeline p) noexcept {stages.erase(d,p.handle);}
struct Binding {u64 id{},gen{},offset{}; u32 width{};};
struct __declspec(uuid("50404950-799F-4B54-B322-993213BA125C")) Context {
    ts4hp::Recording recording{};
    ts4hp::Submission submission{};
    Stage vs{},ia{};
    Binding ib{},vb{},cb{};
};
Context *state(command_list *c) {return c?c->get_private_data<Context>():nullptr;}
void begin_list(command_list *c) noexcept {
    if(!c||!dx11(c->get_device())||state(c)) return;
    try {c->create_private_data<Context>();} catch(...) {++dropped;}
}
void reset_list(command_list *c) noexcept {if(auto *s=state(c)) *s={};}
std::atomic_uint64_t batches{1},completed{},trace_lines{};
void close_list(command_list *c) noexcept {
    if(auto *s=state(c)) s->recording.close();
}
void secondary(command_list *parent,command_list *child) noexcept {
    auto *dst=state(parent); auto *src=state(child);
    if(!dst)return;
    dst->submission={};
    if(!src || src==dst || parent->get_device()!=child->get_device())return;
    if(src->recording.closing){
        if(!dst->recording.seal(src->recording)) src->recording={};
        return;
    }
    if(!src->recording.sealed)return;
    auto *context=reinterpret_cast<ID3D11DeviceContext *>(parent->get_native());
    if(context && context->GetType()==D3D11_DEVICE_CONTEXT_IMMEDIATE)
        dst->submission.accept(src->recording);
}
void execute_begin(command_queue *,command_list *c) noexcept {
    if(auto *s=state(c))s->submission.begin();
}
void execute_end(command_queue *,command_list *c) noexcept {
    auto *s=state(c); if(!s)return;
    const auto batch=s->submission.finish();
    // RestoreContextState is not in the callback. Require fresh bindings.
    *s={};
    if(!batch)return;
    ++completed;
    if(trace_lines++>=1536)return;
    char line[160]{};
    std::snprintf(line,sizeof(line),"TS4HP_R4_EXEC batch=%llu present_next=%llu",batch,frame.load()+1);
    log::message(log::level::info,line);
}
void end_list(command_list *c) noexcept {if(state(c))c->destroy_private_data<Context>();}
void bind_stage(command_list *c,pipeline_stage mask,pipeline p) noexcept {
    auto *s=state(c); if(!s)return;
    if((mask&pipeline_stage::vertex_shader)==pipeline_stage::vertex_shader) s->vs=stages.lookup(c->get_device(),p.handle);
    if((mask&pipeline_stage::input_assembler)==pipeline_stage::input_assembler) s->ia=stages.lookup(c->get_device(),p.handle);
}
Binding capture(command_list *c,resource r,u64 offset,u32 width) {
    return {r.handle,buffers.lookup(c->get_device(),r.handle).gen,offset,width};
}
void bind_ib(command_list *c,resource r,u64 offset,u32 size) noexcept {
    if(auto *s=state(c)) s->ib=capture(c,r,offset,size);
}
void bind_vb(command_list *c,u32 first,u32 n,const resource *b,const u64 *offsets,const u32 *strides) noexcept {
    if(!first && n) if(auto *s=state(c)) s->vb=b&&offsets&&strides?capture(c,b[0],offsets[0],strides[0]):Binding{};
}
void descriptors(command_list *c,shader_stage mask,pipeline_layout,u32,const descriptor_table_update &u) noexcept {
    if((mask&shader_stage::vertex)!=shader_stage::vertex || u.type!=descriptor_type::constant_buffer || u.binding || !u.count) return;
    auto *s=state(c); if(!s)return; s->cb={};
    if(!u.descriptors || u.array_offset) return;
    const auto &range=*static_cast<const buffer_range *>(u.descriptors);
    s->cb=capture(c,range.buffer,range.offset,range.size==UINT64_MAX?UINT32_MAX:static_cast<u32>(range.size));
}
std::atomic_uint64_t seen[2048]{},samples{},deferred{},poses{};
bool observe(command_list *c,u32 count,u32 instances,u32 first,int32_t base,u32 start) noexcept {
    ++indexed;
    auto *s=state(c);
    if(!s || !count || !instances || !(s->ia.blend || s->vs.ref || s->vb.width==36)) return false;
    ++skinned;
    if(samples.load()>=768) return false;
    const auto f=frame.load()+1;
    const u64 sig=(s->ib.gen*2654435761u ^ count ^ (s->vs.gen<<5) ^ s->vb.gen);
    auto &last=seen[sig%std::size(seen)];
    auto prev=last.load();
    if((prev && f-prev<1200) || !last.compare_exchange_strong(prev,f)) return false;
    if(samples++>=768)return false;
    auto *d=c->get_device();
    const auto buf=[&](Binding b) {
        auto v=buffers.lookup(d,b.id);return v.gen==b.gen?v:Buffer{};
    };
    auto ib=buf(s->ib),vb=buf(s->vb),cb=buf(s->cb);
    auto *native=reinterpret_cast<ID3D11DeviceContext *>(c->get_native());
    const bool def=native && native->GetType()==D3D11_DEVICE_CONTEXT_DEFERRED;
    if(def){
        ++deferred;
        if(!s->recording.batch)s->recording.batch=batches++;
        ++s->recording.sampled;
    }
    const bool valid_stage=s->vs.gen && stages.lookup(d,s->vs.id).gen==s->vs.gen;
    const bool valid_layout=s->ia.gen && stages.lookup(d,s->ia.id).gen==s->ia.gen;
    bool cpu=false;
    Digest world{},skin{};
    if(valid_stage && valid_layout && s->vs.ref && s->ia.packed && s->vb.width==36 && !s->vb.offset &&
        vb.role==vb_role && vb.mask && cb.role==cb_role && cb.bytes==3024 && cb.updated && !s->cb.offset && s->cb.width>=3024) {
        const auto capture_cb=constants.lookup(d,cb.id);
        ts4hp::ObjectPose pose{};
        if(capture_cb.gen==cb.updated && ts4hp::decode(s->vs.ref,&capture_cb.value,3024,vb.mask,pose)) {
            cpu=true; ++poses;
            world=sha(pose.world.data(),64);skin=sha(pose.skin.data(),2880);
        }
    }
    char line[1024]{};
    std::snprintf(line,sizeof(line),"TS4HP_R4 f=%llu def=%d count=%u first=%u base=%d inst=%u start=%u vs=%u sha=%s blend=%d packed=%d ib=%llu:%llu:%u+%llu/%llu:%u index_sha=%s vb=%llu:%llu:%u+%llu/%llu:%u cb=%llu:%llu:%u+%llu/%llu:%u mask=%llx submitted_pose=%d world=%s skin=%s identity_unqualified=1 batch=%llu",
        f,int(def),count,first,base,instances,start,valid_stage?s->vs.ref:0,valid_stage?s->vs.digest.value:"?",
        int(valid_layout&&s->ia.blend),int(valid_layout&&s->ia.packed),
        ib.gen,ib.updated,s->ib.width,s->ib.offset,ib.bytes,ib.kind,ib.digest.value,vb.gen,vb.updated,s->vb.width,s->vb.offset,vb.bytes,vb.kind,
        cb.gen,cb.updated,s->cb.width,s->cb.offset,cb.bytes,cb.kind,vb.mask,int(cpu),world.value,skin.value,s->recording.batch);
    log::message(log::level::info,line);
    return false;
}
void on_present(command_queue *q,swapchain *,const rect *,const rect *,u32,const rect *) noexcept {
    if(!q||!dx11(q->get_device()))return;
    const auto f=++frame;
    if(f!=1 && f%600)return;
    char line[512]{};
    std::snprintf(line,sizeof(line),"TS4HP_R4_HEALTH frame=%llu indexed=%llu filtered=%llu samples=%llu deferred_samples=%llu stage_matches=%llu cb_created=%llu cb_maps=%llu cb_uploads=%llu pose_samples=%llu missed=%llu submitted_batches=%llu",
        f,indexed.load(),skinned.load(),samples.load(),deferred.load(),matched.load(),created.load(),mapped.load(),uploads.load(),poses.load(),dropped.load(),completed.load());
    log::message(log::level::info,line);
}
template<bool Enable> void events(){
#define EVENT(e,f) if constexpr(Enable)register_event<addon_event::e>(f);else unregister_event<addon_event::e>(f)
    EVENT(init_command_list,begin_list);
    EVENT(reset_command_list,reset_list);
    EVENT(close_command_list,close_list);
    EVENT(execute_secondary_command_list,secondary);
    EVENT(execute_command_list,execute_begin);
    EVENT(finish_execute_command_list,execute_end);
    EVENT(destroy_command_list,end_list);
    EVENT(init_resource,init);
    EVENT(destroy_resource,destroy);
    EVENT(destroy_device,device_end);
    EVENT(map_buffer_region,map_buffer);
    EVENT(update_buffer_region,update);
    EVENT(update_buffer_region_command,update_cmd);
    EVENT(copy_resource,copy_all);
    EVENT(copy_buffer_region,copy_part);
    EVENT(init_pipeline,pipeline_start);
    EVENT(destroy_pipeline,pipeline_end);
    EVENT(bind_pipeline,bind_stage);
    EVENT(bind_vertex_buffers,bind_vb);
    EVENT(bind_index_buffer,bind_ib);
    EVENT(push_descriptors,descriptors);
    EVENT(draw_indexed,observe);
    EVENT(present,on_present);
#undef EVENT
}
}
extern "C" __declspec(dllexport) const char *NAME="TS4 Hair Physics - Pose Diagnostic R4";
extern "C" __declspec(dllexport) const char *DESCRIPTION="CPU upload records only, no draw changes.";
extern "C" __declspec(dllexport) bool AddonInit(HMODULE addon,HMODULE host) noexcept {
    if(!addon || !host || !register_addon(addon,host))return false;
    events<true>();
    log::message(log::level::info,"TS4HP_R4_REGISTERED_API21_OBSERVER_ONLY REV=2");
    return true;
}
extern "C" __declspec(dllexport) void AddonUninit(HMODULE addon,HMODULE host) noexcept {
    events<false>();
    unregister_addon(addon,host);
}
