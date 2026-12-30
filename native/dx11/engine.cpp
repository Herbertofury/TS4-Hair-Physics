#include "engine_api.hpp"
#include "../../include/hair/witness_bridge.h"
#include "../../include/hair/settings.h"
#include <array>
#include <cstring>
#include <memory>
#include <vector>
#include <atomic>
#include <cmath>

namespace ts4hp {
namespace {
using gpu::u32;
using gpu::u64;
void *create_guides(ID3D11DeviceContext1 *context,u64 owner,u64 topology,u64 palette,
                    u32 passes,const gpu::GuideMesh *mesh,u32 capacity) noexcept try {
    if(!mesh)return nullptr;
    auto item=std::make_unique<gpu::GuideGpu>();
    if(!item->prepare(context,owner,topology,palette,passes,*mesh,capacity))return nullptr;
    return item.release();
}catch(...){return nullptr;}
u32 step_guides(void *handle,const gpu::Output *pose,const gpu::GuideFrame *request,
                gpu::Correction *result) noexcept {
    if(!result)return 0;
    *result={};
    return handle && pose && request &&
        static_cast<gpu::GuideGpu*>(handle)->step(*pose,*request,*result);
}
void destroy_guides(void *handle) noexcept {delete static_cast<gpu::GuideGpu*>(handle);}
constexpr u32 max_passes=32;
u32 stage_bit(u32 stage) noexcept {
    switch(stage){
    case 900:return 2; case 902:return 4; case 931:return 8;
    case 933:return 16;case 967:return 32;case 992:return 64;
    default:return 0;
    }
}
bool stable(const ThpRenderStamp &a,const ThpRenderStamp &b) noexcept {
    return a.owner_stamp==b.owner_stamp && a.actor==b.actor && a.sim==b.sim &&
        a.hair==b.hair && a.zone==b.zone && a.outfit==b.outfit && a.form==b.form &&
        a.geom==b.geom && a.lod==b.lod && a.topology==b.topology &&
        a.palette==b.palette && a.device==b.device &&
        a.actor_generation==b.actor_generation && a.stage_mask==b.stage_mask;
}
ThpRenderPass describe(const EnginePass &p) noexcept {
    const auto &r=p.state;
    const auto &m=r.mesh;
    return {r.draw_token,m.stage(),reinterpret_cast<u64>(m.vs),m.shader_generation,
        reinterpret_cast<u64>(m.vertices),m.vertex_generation,
        reinterpret_cast<u64>(m.indices),m.index_generation,
        reinterpret_cast<u64>(m.morph),m.morph_generation,
        r.context_generation,p.command_list,p.execution,m.pass_generation,m.vertex_count,m.range.count};
}
bool verified_constants(const ThpRenderWitness *witness,const dx11::Recording &r) noexcept {
    for(unsigned slot:{0u,1u,4u}){
        const auto &c=r.pass.source[slot];
        if(!c.buffer || !c.lifetime || !c.revision)return false;
        D3D11_BUFFER_DESC desc{};c.buffer->GetDesc(&desc);
        const u64 offset=u64(c.first)*16,bytes=c.count?u64(c.count)*16:desc.ByteWidth;
        if(desc.BindFlags!=D3D11_BIND_CONSTANT_BUFFER || !bytes || offset+bytes>desc.ByteWidth ||
           (c.count && ((c.count|c.first)%16)) ||
           !thp_render_witness_buffer_v1(witness,r.draw_token,slot,reinterpret_cast<u64>(c.buffer),
                                         c.lifetime,c.revision,offset,bytes))return false;
    }
    return true;
}
bool match(const gpu::Stamp &s,const ThpRenderStamp &a) noexcept {
    return s.owner==a.owner_stamp && s.tick==a.tick && s.frame==a.frame &&
        s.pose==a.pose && s.topology==a.topology && s.palette==a.palette &&
        s.contact==a.contact && s.passes==a.stage_mask && s.draw && s.group;
}
struct Slot {
    std::unique_ptr<dx11::Lane> lane;
    std::unique_ptr<dx11::Stream> stream;
    dx11::Mesh mesh{};
    ID3D11DeviceContext *context{};
    u64 context_generation{};
    EnginePass reserved{};
};
struct Session {
    gpu::CurrentPose decoder;
    gpu::GuideGpu motion;
    gpu::Contract primary{};
    ThpRenderStamp identity{};
    u32 geom_group{},casp_group{};
    std::array<uint8_t,96> origin{};
    std::array<uint8_t,32> geom_hash{},rig_hash{},scalp_hash{};
    std::array<Slot,max_passes> slots{};
    gpu::Correction packet{};
    u32 count{},pending{};
    const ThpRenderWitness *witness{};
    bool disabled{};
    std::atomic_flag busy=ATOMIC_FLAG_INIT;
    bool advance(const EngineUpdate&) noexcept;
    u32 issue(const EnginePass&,const ThpRenderWitness*) noexcept;
};
struct Access {
    Session *s;
    explicit Access(void *h):s(static_cast<Session*>(h)){
        if(s && s->busy.test_and_set(std::memory_order_acquire))s=nullptr;
    }
    ~Access(){if(s)s->busy.clear(std::memory_order_release);}
};
void *create(const EngineSetup *request) noexcept try {
    if(!request || !request->passes || !request->count || request->count>max_passes ||
       !request->primary.context || !request->layout || request->elements!=11)return nullptr;
    const auto &a=request->identity;
    const auto &key=request->primary;
    if(!a.actor || !a.sim || !a.zone || !a.actor_generation || !a.stage_mask ||
       (a.stage_mask&~126ull) || a.owner_stamp!=key.owner || a.device!=key.device_generation ||
       a.topology!=key.topology || a.palette!=key.palette)return nullptr;
    thp_profile_layout_v1 model{};
    if(thp_profile_view_v1(request->profile,&model) || model.casp_instance!=a.hair ||
       model.geom_instance!=a.geom || model.lod!=a.lod || !model.used_palette ||
       !model.skin2 || !model.chains || !model.node_vertex || !model.guide4)return nullptr;
    auto s=std::make_unique<Session>();
    if(thp_profile_origin_v1(request->profile,s->origin.data()))return nullptr;
    s->identity=a;s->primary=key;s->count=request->count;
    s->geom_group=model.geom_group;s->casp_group=model.casp_group;
    std::memcpy(s->geom_hash.data(),model.geom_sha256,32);
    std::memcpy(s->rig_hash.data(),model.rig_sha256,32);
    std::memcpy(s->scalp_hash.data(),model.scalp_sha256,32);
    gpu::ComPtr<ID3D11Device> device;
    key.context->GetDevice(&device);
    if(!device)return nullptr;
    u32 mask=0,companion=0;bool found=false;
    for(u32 i=0;i<s->count;++i){
        auto &slot=s->slots[i];
        auto &r=request->passes[i].state;
        auto &m=r.mesh;
        auto stage=m.stage();
        if(!r.context || !r.context_generation || !stage_bit(stage) ||
           m.vertex_count!=model.vertices || m.range.count!=3*model.triangles ||
           m.range.first || m.range.base || m.range.start || m.range.instances!=1 ||
           m.vertex_offset || m.index_offset || m.morph_offset ||
           m.owner_token!=key.owner || m.palette_generation!=key.palette ||
           m.required_passes!=a.stage_mask || m.device_generation!=a.device ||
           m.topology_generation!=a.topology)return nullptr;
        gpu::ComPtr<ID3D11Device> lane_device;
        r.context->GetDevice(&lane_device);
        if(lane_device.Get()!=device.Get())return nullptr;
        for(u32 j=0;j<i;++j)if(s->slots[j].mesh.pass_generation==m.pass_generation)return nullptr;
        if(r.context==key.context && r.context_generation==key.context_generation && m.vs==key.vs &&
           m.layout==key.layout && m.shader_generation==key.stage_generation && m.vs_hash==key.hash &&
           m.vs_bytes==key.bytes){
            if(stage==931 && a.stage_mask==72 && s->count==2)companion=992;
            else if(stage!=933 && stage!=992)return nullptr;
            found=true;
        }
        slot.context=r.context;slot.context_generation=r.context_generation;slot.mesh=m;
        slot.lane=std::make_unique<dx11::Lane>(r.context,r.context_generation);
        slot.stream=std::make_unique<dx11::Stream>(*slot.lane);
        if(!slot.stream->prepare(device.Get(),m,model.indices,m.range.count))return nullptr;
        mask|=stage_bit(stage);
    }
    if(!found || mask!=a.stage_mask)return nullptr;
    std::vector<gpu::Skin> skin(model.vertices);
    for(u32 i=0;i<model.vertices;++i)skin[i]={model.skin2[2*i],model.skin2[2*i+1]};
    std::vector<u32> roots(model.chains);
    for(u32 i=0;i<model.chains;++i){
        const u32 first=model.guide4[4*i];if(first>=model.nodes)return nullptr;
        roots[i]=model.node_vertex[first];
    }
    gpu::GuideMesh guides{model.vertices,model.triangles,model.nodes,model.chains,model.indices,
                          model.node_vertex,model.guide4,model.binding4,model.links};
    if(!s->decoder.prepare(key,request->layout,request->elements,skin.data(),model.vertices,roots.data(),model.chains,companion) ||
       !s->motion.prepare(key.context,key.owner,key.topology,key.palette,mask,guides,request->capsule_capacity))return nullptr;
    return s.release();
}catch(...){return nullptr;}
bool Session::advance(const EngineUpdate &u) noexcept {
    const auto &s=u.identity;
    const auto &g=u.guides;
    const auto &f=u.live;
    if(disabled || pending || !u.passes || u.count!=count || !u.witness ||
       !stable(identity,s) || identity.revision>s.revision || !match(g.stamp,s) ||
       !g.complete_colliders || !g.all_passes_verified || !g.empty_compute_slots ||
       !g.count || !g.capsules || !std::isfinite(u.wetness) || u.wetness<0 || u.wetness>1 ||
       f.tick!=s.tick || f.frame!=s.frame || f.pose!=s.pose || f.draw!=g.stamp.draw ||
       f.contract.context!=primary.context ||
       !thp_render_witness_origin_v1(u.witness,origin.data()) ||
       !thp_render_witness_asset_v1(u.witness,&s,geom_group,casp_group,
           geom_hash.data(),rig_hash.data(),scalp_hash.data()))return false;
    u32 mask=0;
    u64 first_execution=0,first_list=0;
    for(u32 i=0;i<count;++i){
        const auto &p=u.passes[i];
        const auto &r=p.state;
        auto &slot=slots[i];
        const auto d=describe(p);
        const u32 bit=stage_bit(r.mesh.stage());
        if(!bit || (mask&bit) || slot.context!=r.context || slot.context_generation!=r.context_generation ||
           !slot.mesh.same(r.mesh) || std::memcmp(&r.expected_group,&g.stamp,sizeof(g.stamp)) ||
           !thp_render_witness_pass_v1(u.witness,&s,&d) || !verified_constants(u.witness,r) ||
           !dx11::Ticket(*slot.stream,r,r.draw_token).ready_gpu(r.draw_token))return false;
        mask|=bit;
        if(d.ordinal==f.draw){
            auto &scale=r.pass.source[1];
            if(scale.buffer!=f.scales.buffer || scale.lifetime!=f.scales.generation ||
               scale.revision!=f.scales.revision || u64(scale.first)*16!=f.scales.offset ||
               (f.scales.ranged ? u64(scale.count)*16!=f.scales.bytes : scale.count!=0))return false;
            auto &cb=r.pass.source[0];
            if(first_execution || r.context!=primary.context ||
               r.context_generation!=primary.context_generation || r.mesh.vs!=primary.vs ||
               r.mesh.layout!=primary.layout || r.serial!=f.serial ||
               r.mesh.shader_generation!=primary.stage_generation ||
               r.mesh.vertices!=f.base.buffer || r.mesh.vertex_generation!=f.base.generation ||
               r.mesh.morph!=f.morph.buffer || r.mesh.morph_generation!=f.morph.generation ||
               f.base.offset || f.morph.offset || cb.buffer!=f.object.buffer ||
               cb.lifetime!=f.object.generation || cb.revision!=f.object.revision ||
               (f.object.ranged ? (!cb.count || u64(cb.first)*16!=f.object.offset ||
                                   u64(cb.count)*16!=f.object.bytes) : cb.first||cb.count))return false;
            first_execution=d.execution;
            first_list=d.command_list;
        }
    }
    if(!first_execution || mask!=s.stage_mask)return false;
    // The command producer must reserve execution order before recording.
    // Only the first execution can produce motion. This can differ from
    // recording order on the two native deferred contexts.
    for(u32 i=0;i<count;++i){
        const auto &p=u.passes[i];
        if(p.execution<first_execution ||
           (p.execution==first_execution && (p.command_list!=first_list ||
             p.state.context!=primary.context || p.state.serial<f.serial)))return false;
    }
    gpu::Output view{};
    packet={};
    if(!decoder.dispatch(f,u.qualified,view) ||
       !motion.step_configured(view,g,s.sim,s.hair,u.wetness,thp_settings_guide_v1,packet))return false;
    for(u32 i=0;i<count;++i)slots[i].reserved=u.passes[i];
    identity=s;
    witness=u.witness;
    pending=mask;
    return true;
}
u32 Session::issue(const EnginePass &live,const ThpRenderWitness *proof) noexcept {
    if(disabled || !pending || !proof || proof!=witness)return 0;
    const auto &r=live.state;
    const auto bit=stage_bit(r.mesh.stage());
    if(!(pending&bit))return 0;
    for(u32 i=0;i<count;++i){
        auto &slot=slots[i];
        if(!slot.mesh.same(r.mesh))continue;
        const auto pass=describe(live);
        if(!slot.reserved.state.same(r) || live.command_list!=slot.reserved.command_list ||
           live.execution!=slot.reserved.execution ||
           !thp_render_witness_pass_v1(proof,&identity,&pass))return 0;
        dx11::Ticket ticket(*slot.stream,r,r.draw_token);
        const u32 result=ticket.issue_gpu(r.draw_token,r.mesh.range,packet);
        if(result!=1)disabled=true;
        pending&=~bit;
        if(!pending){packet={};witness=nullptr;}
        return result;
    }
    return 0;
}
u32 begin(void *handle,const EngineUpdate *u) noexcept {
    Access entry(handle);
    return entry.s && u && entry.s->advance(*u);
}
u32 issue(void *handle,const EnginePass *p,const ThpRenderWitness *w) noexcept {
    Access entry(handle);
    return entry.s && p ? entry.s->issue(*p,w) : 0;
}
void destroy(void *handle) noexcept {delete static_cast<Session*>(handle);}
u32 capture_pass(EnginePass *p,const cas::Constants *constants) noexcept {
    if(!p || !constants || !p->state.pose_token || p->state.pose_token!=constants->pose_token)return 0;
    auto &r=p->state;
    return r.pass.capture(r.mesh,r.draw_token,*constants);
}
const EngineApi api{sizeof(EngineApi),1,create_guides,step_guides,destroy_guides,
    thp_profile_prepare_v1,thp_profile_view_v1,thp_profile_release_v1,create,begin,issue,destroy,
    thp_render_witness_prepare_v1,thp_render_witness_drop_v1,capture_pass};
}
}
extern "C" const ts4hp::EngineApi *thp_engine_v1(uint32_t bytes) noexcept {
    return bytes==sizeof(ts4hp::EngineApi)?&ts4hp::api:nullptr;
}
