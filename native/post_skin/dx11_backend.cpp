#include "dx11_backend.hpp"
#include "ts4hp_post_skin.hpp"
#include <cmath>
#include <limits>
#include <cstring>
#include "guarded_658.hpp"
#include "guarded_900.hpp"
#include "guarded_902.hpp"
#include "guarded_931.hpp"
#include "guarded_933.hpp"
#include "guarded_967.hpp"
#include "guarded_992.hpp"
#include "cas_658.hpp"
#include "cas_900.hpp"
#include "cas_902.hpp"
#include "cas_931.hpp"
#include "cas_933.hpp"
#include "cas_967.hpp"
#include "cas_992.hpp"

namespace ts4hp::dx11 {
namespace {
constexpr UINT stride=36;
constexpr UINT bytes_per_vertex=12*sizeof(float);
bool owner(ID3D11DeviceChild *obj,ID3D11Device *expected) noexcept {
    if(!obj || !expected) return false;
    ComPtr<ID3D11Device> actual;
    obj->GetDevice(&actual);
    return actual.Get()==expected;
}
u32 stage_bit(u32 id) noexcept {
    switch(id){
        case 658:return 1;case 900:return 2;case 902:return 4;
        case 931:return 8;case 933:return 16;case 967:return 32;
        case 992:return 64;default:return 0;
    }
}
bool same_stamp(const gpu::Stamp &a,const gpu::Stamp &b) noexcept {
    static_assert(sizeof(gpu::Stamp)==80);
    return std::memcmp(&a,&b,sizeof(a))==0;
}
bool gpu_mode(const Mesh &m) noexcept {
    return m.required_passes && !(m.required_passes&~127u) && m.owner_token &&
        m.palette_generation && (stage_bit(m.stage())&m.required_passes);
}
bool valid_group(const Recording &r,const gpu::Stamp &prior) noexcept {
    const auto &s=r.expected_group;
    const auto &m=r.mesh;
    return gpu_mode(m) && r.gpu_slots_verified && s.owner==m.owner_token &&
        s.topology==m.topology_generation && s.palette==m.palette_generation &&
        s.vertices==m.vertex_count && s.pose==r.pose_token && s.passes==m.required_passes &&
        (s.tick>prior.tick || (s.tick && s.tick==prior.tick && s.frame>prior.frame &&
                                s.pose==prior.pose && s.contact==prior.contact)) &&
        s.frame && s.frame>=prior.frame && s.pose>=prior.pose &&
        s.contact && s.contact>=prior.contact && s.group>prior.group && s.draw>prior.draw;
}
bool input_view(ID3D11Device *d,ID3D11ShaderResourceView *view,DXGI_FORMAT format,
                u32 count,u32 bytes) noexcept {
    if(!owner(view,d))return false;
    D3D11_SHADER_RESOURCE_VIEW_DESC v{};view->GetDesc(&v);
    if(v.ViewDimension!=D3D11_SRV_DIMENSION_BUFFER || v.Format!=format ||
       v.Buffer.FirstElement || v.Buffer.NumElements!=count)return false;
    ComPtr<ID3D11Resource> src;view->GetResource(&src);
    ComPtr<ID3D11Buffer> buffer;
    if(!src || FAILED(src.As(&buffer)))return false;
    D3D11_BUFFER_DESC desc{};buffer->GetDesc(&desc);
    return desc.ByteWidth==bytes && desc.Usage==D3D11_USAGE_DEFAULT &&
        desc.BindFlags==(D3D11_BIND_SHADER_RESOURCE|D3D11_BIND_UNORDERED_ACCESS) &&
        !desc.MiscFlags && !desc.CPUAccessFlags;
}
bool valid_packet(const gpu::Correction &packet,const Recording &r,ID3D11Device *d) noexcept {
    const u32 n=r.mesh.vertex_count;
    if(!same_stamp(packet.stamp,r.expected_group) ||
       !input_view(d,packet.deltas,DXGI_FORMAT_R32G32B32A32_FLOAT,n*3,n*48) ||
       !input_view(d,packet.guard,DXGI_FORMAT_R32_UINT,21,84) ||
       !owner(packet.expected,d))return false;
    D3D11_BUFFER_DESC desc{};packet.expected->GetDesc(&desc);
    if(desc.ByteWidth!=sizeof(gpu::Stamp) || desc.BindFlags!=D3D11_BIND_CONSTANT_BUFFER ||
       desc.Usage!=D3D11_USAGE_DEFAULT || desc.CPUAccessFlags || desc.MiscFlags)return false;
    for(auto *old:r.gs_srv)if(old==packet.guard || old==packet.deltas)return false;
    return true;
}
bool legacy(u32 stage) noexcept {return stage==924 || stage==978;}
bool visible(u32 stage) noexcept {return stage==902||stage==933||stage==967||stage==992;}
bool supported(u32 stage) noexcept {return legacy(stage)||visible(stage)||stage==658||stage==900||stage==931;}
bool uses_vs(u32 stage,u32 slot) noexcept {
    return slot==0 || (slot==4 && stage!=658) || ((slot==2 || slot==5) && visible(stage));
}
bool uses_gs(u32 stage,u32 slot) noexcept {
    if(stage==658)return slot==0||slot==3;
    return slot==4 || (visible(stage) && (slot==2 || slot==5));
}
bool slice_ok(const Constant &b,ID3D11Device *d,size_t expected=0) noexcept {
    if(!b.buffer)return !expected && !b.lifetime && !b.revision && !b.first && !b.count;
    if(!b.lifetime||!b.revision||!owner(b.buffer,d))return false;
    D3D11_BUFFER_DESC desc{};
    b.buffer->GetDesc(&desc);
    if(desc.BindFlags!=D3D11_BIND_CONSTANT_BUFFER)return false;
    if(!b.count)return !b.first && desc.ByteWidth<=65536 && (!expected || desc.ByteWidth==expected);
    return b.count<=4096 && !(b.first%16) && !(b.count%16) &&
        16ull*(u64(b.first)+b.count)<=desc.ByteWidth && (!expected || b.count*16==expected);
}
bool bound(ID3D11DeviceContext1 *c,bool vertex,u32 slot,const Constant &v) noexcept {
    ComPtr<ID3D11Buffer> actual;
    UINT first{},count{};
    if(vertex)c->VSGetConstantBuffers1(slot,1,&actual,&first,&count);
    else c->GSGetConstantBuffers1(slot,1,&actual,&first,&count);
    return actual.Get()==v.buffer && (!actual || (first==v.first && count==(v.count?v.count:4096)));
}
void set_gs(ID3D11DeviceContext1 *c,u32 slot,const Constant &v) noexcept {
    if(v.count){
        // A distinct null bind also covers command-list emulation when only
        // the range changes while both passes reference the same buffer.
        ID3D11Buffer *none=nullptr;
        c->GSSetConstantBuffers(slot,1,&none);
        c->GSSetConstantBuffers1(slot,1,&v.buffer,&v.first,&v.count);
    }else c->GSSetConstantBuffers(slot,1,&v.buffer);
}
struct Program {const void *bytes{};size_t length{};};
Program select_guarded(u32 stage) noexcept {
    switch(stage){
#define GUARDED(id) case id:return {ts4hp_guarded_##id,sizeof(ts4hp_guarded_##id)}
        GUARDED(658);GUARDED(900);GUARDED(902);GUARDED(931);GUARDED(933);GUARDED(967);GUARDED(992);
#undef GUARDED
        default:return {};
    }
}
Program select_stage(u32 stage) noexcept {
    switch(stage){
#define VARIANT(id) case id:return {ts4hp_cas_##id,sizeof(ts4hp_cas_##id)}
        VARIANT(658);VARIANT(900);VARIANT(902);VARIANT(931);VARIANT(933);VARIANT(967);VARIANT(992);
#undef VARIANT
        case 924:case 978:return {ts4hp_post_skin,sizeof(ts4hp_post_skin)};
        default:return {};
    }
}
bool valid_mesh(ID3D11Device *d,const Mesh &m,const u32 *corners,size_t n) noexcept {
    const auto &r=m.range;
    const u32 width=m.format==DXGI_FORMAT_R16_UINT?2:m.format==DXGI_FORMAT_R32_UINT?4:0;
    auto stage=m.stage();
    if((m.owner_token || m.required_passes || m.palette_generation) && !gpu_mode(m))return false;
    if(!supported(stage)||!m.shader_generation||!m.pass_generation)return false;
    if(!d || !corners || !n || n!=r.count || n%3 || n>UINT32_MAX/4 ||
       r.instances!=1 || (r.start && !r.instanced) || !width || m.index_offset%width ||
       !m.vertex_generation || !m.index_generation || !m.topology_generation || !m.device_generation ||
       !m.vertex_count || m.vertex_count>250000 || m.vertices==m.indices ||
       !owner(m.vertices,d) || !owner(m.indices,d) || !owner(m.layout,d) ||
       !owner(m.vs,d) || (m.ps?!owner(m.ps,d):(stage!=900&&stage!=931))) return false;
    if(!legacy(stage)){
        if(!owner(m.morph,d) || m.morph_stride!=16 || !m.morph_generation ||
           m.morph==m.vertices || m.morph==m.indices)return false;
        D3D11_BUFFER_DESC desc{};m.morph->GetDesc(&desc);
        if(!(desc.BindFlags&D3D11_BIND_VERTEX_BUFFER) ||
           u64(m.morph_offset)+u64(m.morph_stride)*m.vertex_count>desc.ByteWidth)return false;
    } else if(m.morph)return false;
    D3D11_BUFFER_DESC vb{},ib{};
    m.vertices->GetDesc(&vb);m.indices->GetDesc(&ib);
    if(!(vb.BindFlags&D3D11_BIND_VERTEX_BUFFER) || !(ib.BindFlags&D3D11_BIND_INDEX_BUFFER) ||
        u64(m.vertex_offset)+u64(m.vertex_count)*stride>vb.ByteWidth ||
        u64(m.index_offset)+(u64(r.first)+r.count)*width>ib.ByteWidth) return false;
    for(size_t i=0;i<n;++i) {
        const auto raw=int64_t(corners[i])-r.base;
        if(corners[i]>=m.vertex_count || raw<0 || raw>(width==2?UINT16_MAX:UINT32_MAX)) return false;
    }
    return true;
}
bool cb_valid(ID3D11Buffer *buffer,ID3D11Device *d) noexcept {
    if(!owner(buffer,d))return false;
    D3D11_BUFFER_DESC desc{};
    buffer->GetDesc(&desc);
    return (desc.BindFlags&D3D11_BIND_CONSTANT_BUFFER) && desc.ByteWidth==288;
}
// Getter references are released here. Never call these on deferred contexts.
bool verify_immediate(const Recording &r) noexcept {
    auto *c=r.context;
    ComPtr<ID3D11Buffer> vb,ib,vs_cb,gs_cb;
    ComPtr<ID3D11VertexShader> vs;
    ComPtr<ID3D11PixelShader> ps;
    ComPtr<ID3D11InputLayout> layout;
    ComPtr<ID3D11GeometryShader> gs;
    ComPtr<ID3D11ShaderResourceView> t0,t1;
    D3D11_PRIMITIVE_TOPOLOGY topo{};
    DXGI_FORMAT fmt{};
    UINT step{},vo{},io{};
    c->IAGetVertexBuffers(0,1,&vb,&step,&vo);
    c->IAGetIndexBuffer(&ib,&fmt,&io);
    c->IAGetInputLayout(&layout);
    c->IAGetPrimitiveTopology(&topo);
    c->VSGetShader(&vs,nullptr,nullptr);c->PSGetShader(&ps,nullptr,nullptr);
    c->GSGetShader(&gs,nullptr,nullptr);
    c->GSGetShaderResources(0,1,&t0);c->GSGetShaderResources(1,1,&t1);
    ComPtr<ID3D11DeviceContext1> c1;
    const auto stage=r.mesh.stage();
    if(!legacy(stage)){
        if(FAILED(c->QueryInterface(IID_PPV_ARGS(&c1))))return false;
        if(gpu_mode(r.mesh)){
            ComPtr<ID3D11ShaderResourceView> t2;
            c->GSGetShaderResources(2,1,&t2);
            if(t2.Get()!=r.gs_srv[2] || !bound(c1.Get(),false,6,r.gs_cb6))return false;
            ComPtr<ID3D11Predicate> pred;BOOL condition{};
            c->GetPredication(&pred,&condition);
            if(pred)return false;
        }
        ComPtr<ID3D11Buffer> extra;UINT bytes{},offset{};
        c->IAGetVertexBuffers(1,1,&extra,&bytes,&offset);
        if(extra.Get()!=r.mesh.morph || bytes!=r.mesh.morph_stride || offset!=r.mesh.morph_offset)return false;
        for(u32 i=0;i<6;++i){
            if((uses_vs(stage,i) || (i==1 && r.pass.source[1].buffer)) &&
               !bound(c1.Get(),true,i,r.pass.source[i]))return false;
            if(uses_gs(stage,i) && !bound(c1.Get(),false,i,r.pass.prior[i]))return false;
        }
    }else if(SUCCEEDED(c->QueryInterface(IID_PPV_ARGS(&c1)))) {
        UINT vfirst{},vlen{},gfirst{},glen{};
        c1->VSGetConstantBuffers1(2,1,&vs_cb,&vfirst,&vlen);
        c1->GSGetConstantBuffers1(2,1,&gs_cb,&gfirst,&glen);
        if(vfirst || vlen!=D3D11_REQ_CONSTANT_BUFFER_ELEMENT_COUNT ||
            (gs_cb && (gfirst || glen!=D3D11_REQ_CONSTANT_BUFFER_ELEMENT_COUNT)))return false;
    } else {
        c->VSGetConstantBuffers(2,1,&vs_cb);c->GSGetConstantBuffers(2,1,&gs_cb);
    }
    {
        ID3D11Buffer *targets[D3D11_SO_BUFFER_SLOT_COUNT]{};
        c->SOGetTargets(D3D11_SO_BUFFER_SLOT_COUNT,targets);
        bool bound=false;
        for(auto *p:targets) if(p) {bound=true; p->Release();}
        if(bound)return false;
    }
    const auto &m=r.mesh;
    return vb.Get()==m.vertices && ib.Get()==m.indices && vo==m.vertex_offset && io==m.index_offset &&
        step==r.stride && fmt==m.format && topo==r.topology && layout.Get()==m.layout &&
        vs.Get()==m.vs && ps.Get()==m.ps && (!legacy(stage)||vs_cb.Get()==r.vs_cb2) && !gs &&
        t0.Get()==r.gs_srv[0] && t1.Get()==r.gs_srv[1] && (!legacy(stage)||gs_cb.Get()==r.gs_cb2);
}
}
u32 Mesh::stage() const noexcept {
    return observed_stage(vs_bytes,vs_hash.data());
}
bool Constant::same(const Constant &v)const noexcept {
    return buffer==v.buffer && lifetime==v.lifetime && revision==v.revision &&
        first==v.first && count==v.count;
}
bool Pass::capture(const Mesh &mesh,u64 draw,const cas::Constants &c) noexcept {
    draw_=0;
    const auto id=cas::qualify(mesh.vs_bytes,mesh.vs_hash.data(),c);
    if(!draw || !id || !mesh.pass_generation || !mesh.shader_generation || !mesh.vs)return false;
    ComPtr<ID3D11Device> d;mesh.vs->GetDevice(&d);
    const size_t sizes[]={c.object.count*4,0,c.render.count*4,0,c.light.count*4,c.sky.count*4};
    for(u32 i=0;i<6;++i){
        if(uses_vs(id,i) && (!sizes[i] || !slice_ok(source[i],d.Get(),sizes[i])))return false;
        if(uses_gs(id,i) && !slice_ok(prior[i],d.Get()))return false;
    }
    if(id==658)std::memcpy(inverse_.data(),c.inverse.data,sizeof(inverse_));
    pinned_=source;owner_=mesh;program_=id;pose_=c.pose_token;
    draw_=draw;pass_=mesh.pass_generation;shader_=mesh.shader_generation;
    return true;
}
bool Pass::valid(const Mesh &m,u64 draw,u64 pose,ID3D11Device *d) const noexcept {
    if(!draw || draw!=draw_ || !pose_ || pose!=pose_ || !owner_.same(m) || program_!=m.stage() || pass_!=m.pass_generation ||
       shader_!=m.shader_generation)return false;
    for(u32 i=0;i<6;++i) {
        if(!source[i].same(pinned_[i]))return false;
        if(uses_gs(program_,i) && !slice_ok(prior[i],d))return false;
    }
    return true;
}
bool Pass::same(const Pass &p) const noexcept {
    if(draw_!=p.draw_ || pass_!=p.pass_ || shader_!=p.shader_ || pose_!=p.pose_ || !owner_.same(p.owner_) ||
       program_!=p.program_ || inverse_!=p.inverse_)return false;
    for(u32 i=0;i<6;++i)
        if(!source[i].same(p.source[i]) || !prior[i].same(p.prior[i]) || !pinned_[i].same(p.pinned_[i]))return false;
    return true;
}
bool Range::same(const Range &r) const noexcept {
    return count==r.count && instances==r.instances && first==r.first && base==r.base &&
        start==r.start && instanced==r.instanced;
}
bool Mesh::same(const Mesh &m) const noexcept {
    return vertices==m.vertices && indices==m.indices && layout==m.layout && vs==m.vs && ps==m.ps &&
        format==m.format && vertex_offset==m.vertex_offset && index_offset==m.index_offset &&
        vertex_count==m.vertex_count && vertex_generation==m.vertex_generation &&
        index_generation==m.index_generation && topology_generation==m.topology_generation &&
        device_generation==m.device_generation && range.same(m.range) && vs_hash==m.vs_hash &&
        vs_bytes==m.vs_bytes && shader_generation==m.shader_generation && pass_generation==m.pass_generation &&
        morph==m.morph && morph_generation==m.morph_generation && morph_offset==m.morph_offset && morph_stride==m.morph_stride &&
        owner_token==m.owner_token && palette_generation==m.palette_generation && required_passes==m.required_passes;
}
bool Recording::same(const Recording &r) const noexcept {
    return context==r.context && mesh.same(r.mesh) && vs_cb2==r.vs_cb2 && gs==r.gs &&
        gs_srv[0]==r.gs_srv[0] && gs_srv[1]==r.gs_srv[1] && gs_cb2==r.gs_cb2 &&
        topology==r.topology && stride==r.stride && serial==r.serial &&
        context_generation==r.context_generation && draw_token==r.draw_token &&
        gs_srv[2]==r.gs_srv[2] && gs_cb6.same(r.gs_cb6) && gpu_slots_verified==r.gpu_slots_verified &&
        same_stamp(expected_group,r.expected_group) && pose_token==r.pose_token && pass.same(r.pass) && complete==r.complete && whole_constants==r.whole_constants && no_stream_output==r.no_stream_output;
}
bool Stream::prepare(ID3D11Device *device,const Mesh &mesh,const uint32_t *corners,size_t count) noexcept {
    if(device_ || !valid_mesh(device,mesh,corners,count) ||
       device->GetFeatureLevel()<D3D_FEATURE_LEVEL_11_0 || FAILED(device->GetDeviceRemovedReason()))return false;
    ComPtr<ID3D11GeometryShader> shader;
    const bool guarded=gpu_mode(mesh);
    const auto program=guarded?select_guarded(mesh.stage()):select_stage(mesh.stage());
    if(!program.bytes || FAILED(device->CreateGeometryShader(program.bytes,program.length,nullptr,&shader)))return false;
    ComPtr<ID3D11Buffer> inverse,expected;
    if(guarded){
        D3D11_BUFFER_DESC cb{};cb.ByteWidth=sizeof(gpu::Stamp);cb.BindFlags=D3D11_BIND_CONSTANT_BUFFER;
        if(FAILED(device->CreateBuffer(&cb,nullptr,&expected)))return false;
    }
    if(mesh.stage()==658){
        D3D11_BUFFER_DESC cb{};cb.ByteWidth=64;cb.BindFlags=D3D11_BIND_CONSTANT_BUFFER;
        if(FAILED(device->CreateBuffer(&cb,nullptr,&inverse)))return false;
    }
    D3D11_BUFFER_DESC b{};
    b.Usage=D3D11_USAGE_IMMUTABLE;
    b.BindFlags=D3D11_BIND_SHADER_RESOURCE;
    b.ByteWidth=UINT(count*4);
    D3D11_SUBRESOURCE_DATA data{corners,0,0};
    ComPtr<ID3D11Buffer> map,delta;
    if(FAILED(device->CreateBuffer(&b,&data,&map)))return false;
    b.Usage=D3D11_USAGE_DEFAULT;
    b.ByteWidth=mesh.vertex_count*bytes_per_vertex;
    if(!guarded && FAILED(device->CreateBuffer(&b,nullptr,&delta)))return false;
    D3D11_SHADER_RESOURCE_VIEW_DESC v{};
    v.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;
    v.Format=DXGI_FORMAT_R32_UINT;
    v.Buffer.NumElements=static_cast<UINT>(count);
    ComPtr<ID3D11ShaderResourceView> ids,updates;
    if(FAILED(device->CreateShaderResourceView(map.Get(),&v,&ids)))return false;
    v.Format=DXGI_FORMAT_R32G32B32A32_FLOAT;
    v.Buffer.NumElements=mesh.vertex_count*3;
    if(!guarded && FAILED(device->CreateShaderResourceView(delta.Get(),&v,&updates)))return false;
    expected_.Swap(expected);
    inverse_.Swap(inverse);device_=device;mesh_=mesh;shader_.Swap(shader);deltas_.Swap(delta);
    views_[0].Swap(ids);views_[1].Swap(updates);
    return true;
}
Ticket::Ticket(Stream &stream,const Recording &r,u64 expected) noexcept:
    stream_(stream),live_(r),saved_(r),thread_(GetCurrentThreadId()),expected_(expected) {}
Ticket::~Ticket(){
    if(token_ && stream_.active_==token_){
        stream_.active_=0;
        stream_.lane_.active_=0;
    }
}
bool Ticket::current(u64 draw) const noexcept {
    const auto &s=stream_;
    const auto &r=saved_;
    if(consumed_ || thread_!=GetCurrentThreadId() || !draw || draw!=expected_ || draw!=r.draw_token ||
       !r.complete || (legacy(r.mesh.stage()) && !r.whole_constants) || !r.no_stream_output || !r.serial || !r.context_generation ||
       !r.context || r.gs || r.topology!=D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST || r.stride!=stride ||
       s.lane_.context_!=r.context || s.lane_.generation_!=r.context_generation ||
       s.lane_.disabled_ || s.lane_.active_!=token_ ||
       !s.device_ || s.disabled_ || s.active_!=token_ || !s.mesh_.same(r.mesh) || !r.same(live_) ||
       !owner(r.context,s.device_.Get()))return false;
    if(legacy(r.mesh.stage())){
        if(!cb_valid(r.vs_cb2,s.device_.Get()))return false;
    }else if(!r.pass.valid(r.mesh,draw,r.pose_token,s.device_.Get()) || r.vs_cb2 || r.gs_cb2)return false;
    if(s.expected_ && (!valid_group(r,s.last_group_) || !slice_ok(r.gs_cb6,s.device_.Get()) ||
         r.gs_cb6.buffer==s.expected_.Get()))return false;
    if(r.gs_cb2 && !owner(r.gs_cb2,s.device_.Get()))return false;
    for(auto *view:r.gs_srv)
        if(view && (!owner(view,s.device_.Get()) || view==s.views_[0].Get() || view==s.views_[1].Get()))return false;
    return SUCCEEDED(s.device_->GetDeviceRemovedReason());
}
u64 Ticket::upload(u64 draw,const float *deltas,size_t n) noexcept {
    if(stream_.expected_ || token_ || !deltas || n!=saved_.mesh.vertex_count || !current(draw) ||
       draw<=stream_.lane_.last_)return 0;
    for(size_t i=0;i<n*12;++i)
        if(!std::isfinite(deltas[i]) || (i%4==3 && deltas[i]!=0))return 0;
    // Only application-owned default memory. The runtime owns the source
    // snapshot after UpdateSubresource returns, including deferred recording.
    stream_.lane_.last_=draw;
    token_=stream_.active_=stream_.lane_.active_=reinterpret_cast<u64>(stream_.deltas_.Get());
    saved_.context->UpdateSubresource(stream_.deltas_.Get(),0,nullptr,deltas,0,0);
    return token_;
}
u32 Ticket::issue(u64 draw,u64 token,Range args) noexcept {
    if(stream_.expected_ || !token || token!=token_ || !current(draw) || !saved_.mesh.range.same(args))return 0;
    return submit(args,nullptr);
}
bool Ticket::ready_gpu(u64 draw) const noexcept {
    return stream_.expected_ && !token_ && current(draw) && draw>stream_.lane_.last_;
}
u32 Ticket::issue_gpu(u64 draw,Range args,const gpu::Correction &packet) noexcept {
    if(!stream_.expected_ || token_ || !current(draw) || draw<=stream_.lane_.last_ ||
       !saved_.mesh.range.same(args) || !valid_packet(packet,saved_,stream_.device_.Get()) ||
       packet.expected==stream_.expected_.Get())return 0;
    return submit(args,&packet);
}
u32 Ticket::submit(Range args,const gpu::Correction *packet) noexcept {
    auto *c=saved_.context;
    const bool immediate=c->GetType()==D3D11_DEVICE_CONTEXT_IMMEDIATE;
    if(immediate && !verify_immediate(saved_))return 0;
    const auto id=saved_.mesh.stage();
    ComPtr<ID3D11DeviceContext1> c1;
    if(!legacy(id) && FAILED(c->QueryInterface(IID_PPV_ARGS(&c1))))return 0;
    consumed_=true;
    if(packet){
        stream_.lane_.last_=saved_.draw_token;
        token_=stream_.active_=stream_.lane_.active_=reinterpret_cast<u64>(packet->deltas);
        stream_.last_group_=saved_.expected_group;
        // Never use the producer's own expected buffer as evidence. The
        // native owner supplies this independent reservation for the pass.
        c->UpdateSubresource(stream_.expected_.Get(),0,nullptr,&saved_.expected_group,0,0);
        c->GSSetConstantBuffers(6,1,stream_.expected_.GetAddressOf());
    }
    ID3D11ShaderResourceView *resources[]={stream_.views_[0].Get(),
        packet?packet->deltas:stream_.views_[1].Get(),packet?packet->guard:nullptr};
    c->GSSetShaderResources(0,packet?3:2,resources);
    if(legacy(id))c->GSSetConstantBuffers(2,1,&saved_.vs_cb2);
    else for(u32 i=0;i<6;++i)if(uses_gs(id,i)){
        if(i==3){
            c->UpdateSubresource(stream_.inverse_.Get(),0,nullptr,saved_.pass.inverse_.data(),0,0);
            c->GSSetConstantBuffers(3,1,stream_.inverse_.GetAddressOf());
        }else set_gs(c1.Get(),i,saved_.pass.source[i]);
    }
    c->GSSetShader(stream_.shader_.Get(),nullptr,0);
    if(args.instanced) c->DrawIndexedInstanced(args.count,args.instances,args.first,args.base,args.start);
    else c->DrawIndexed(args.count,args.first,args.base);
    c->GSSetShader(nullptr,nullptr,0);
    c->GSSetShaderResources(0,packet?3:2,saved_.gs_srv);
    if(packet)set_gs(c1.Get(),6,saved_.gs_cb6);
    if(legacy(id))c->GSSetConstantBuffers(2,1,&saved_.gs_cb2);
    else for(u32 i=0;i<6;++i)if(uses_gs(id,i))set_gs(c1.Get(),i,saved_.pass.prior[i]);
    if(FAILED(stream_.device_->GetDeviceRemovedReason()) || (immediate && !verify_immediate(saved_))){
        stream_.disabled_=stream_.lane_.disabled_=true;
        return 2;
    }
    return 1;
}
}
extern "C" uint64_t thp_dx11_upload_v1(void *ticket,uint64_t draw_token,const float *deltas,size_t n){
    return ticket?static_cast<ts4hp::dx11::Ticket *>(ticket)->upload(draw_token,deltas,n):0;
}
extern "C" uint32_t thp_dx11_issue_v1(void *ticket,uint64_t draw,uint64_t token,uint32_t count,
        uint32_t instances,uint32_t first,int32_t base,uint32_t start){
    if(!ticket)return 0;
    auto *t=static_cast<ts4hp::dx11::Ticket *>(ticket);
    return t->issue(draw,token,{count,instances,first,base,start,t->instanced()});
}

