#include "dx11_backend.hpp"
#include "ts4hp_post_skin.hpp"
#include <cmath>
#include <limits>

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
bool valid_mesh(ID3D11Device *d,const Mesh &m,const u32 *corners,size_t n) noexcept {
    const auto &r=m.range;
    const u32 width=m.format==DXGI_FORMAT_R16_UINT?2:m.format==DXGI_FORMAT_R32_UINT?4:0;
    if(!d || !corners || !n || n!=r.count || n%3 || n>UINT32_MAX/4 ||
       r.instances!=1 || (r.start && !r.instanced) || !width || m.index_offset%width ||
       !m.vertex_generation || !m.index_generation || !m.topology_generation || !m.device_generation ||
       !m.vertex_count || m.vertex_count>250000 || m.vertices==m.indices ||
       !owner(m.vertices,d) || !owner(m.indices,d) || !owner(m.layout,d) ||
       !owner(m.vs,d) || !owner(m.ps,d)) return false;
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
    if(SUCCEEDED(c->QueryInterface(IID_PPV_ARGS(&c1)))) {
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
        vs.Get()==m.vs && ps.Get()==m.ps && vs_cb.Get()==r.vs_cb2 && !gs &&
        t0.Get()==r.gs_srv[0] && t1.Get()==r.gs_srv[1] && gs_cb.Get()==r.gs_cb2;
}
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
        device_generation==m.device_generation && range.same(m.range);
}
bool Recording::same(const Recording &r) const noexcept {
    return context==r.context && mesh.same(r.mesh) && vs_cb2==r.vs_cb2 && gs==r.gs &&
        gs_srv[0]==r.gs_srv[0] && gs_srv[1]==r.gs_srv[1] && gs_cb2==r.gs_cb2 &&
        topology==r.topology && stride==r.stride && serial==r.serial &&
        context_generation==r.context_generation && draw_token==r.draw_token &&
        complete==r.complete && whole_constants==r.whole_constants && no_stream_output==r.no_stream_output;
}
bool Stream::prepare(ID3D11Device *device,const Mesh &mesh,const uint32_t *corners,size_t count) noexcept {
    if(device_ || !valid_mesh(device,mesh,corners,count) ||
       device->GetFeatureLevel()<D3D_FEATURE_LEVEL_11_0 || FAILED(device->GetDeviceRemovedReason()))return false;
    ComPtr<ID3D11GeometryShader> shader;
    if(FAILED(device->CreateGeometryShader(ts4hp_post_skin,sizeof(ts4hp_post_skin),nullptr,&shader)))return false;
    D3D11_BUFFER_DESC b{};
    b.Usage=D3D11_USAGE_IMMUTABLE;
    b.BindFlags=D3D11_BIND_SHADER_RESOURCE;
    b.ByteWidth=UINT(count*4);
    D3D11_SUBRESOURCE_DATA data{corners,0,0};
    ComPtr<ID3D11Buffer> map,delta;
    if(FAILED(device->CreateBuffer(&b,&data,&map)))return false;
    b.Usage=D3D11_USAGE_DEFAULT;
    b.ByteWidth=mesh.vertex_count*bytes_per_vertex;
    if(FAILED(device->CreateBuffer(&b,nullptr,&delta)))return false;
    D3D11_SHADER_RESOURCE_VIEW_DESC v{};
    v.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;
    v.Format=DXGI_FORMAT_R32_UINT;
    v.Buffer.NumElements=static_cast<UINT>(count);
    ComPtr<ID3D11ShaderResourceView> ids,updates;
    if(FAILED(device->CreateShaderResourceView(map.Get(),&v,&ids)))return false;
    v.Format=DXGI_FORMAT_R32G32B32A32_FLOAT;
    v.Buffer.NumElements=mesh.vertex_count*3;
    if(FAILED(device->CreateShaderResourceView(delta.Get(),&v,&updates)))return false;
    device_=device;mesh_=mesh;shader_.Swap(shader);deltas_.Swap(delta);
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
       !r.complete || !r.whole_constants || !r.no_stream_output || !r.serial || !r.context_generation ||
       !r.context || r.gs || r.topology!=D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST || r.stride!=stride ||
       s.lane_.context_!=r.context || s.lane_.generation_!=r.context_generation ||
       s.lane_.disabled_ || s.lane_.active_!=token_ ||
       !s.device_ || s.disabled_ || s.active_!=token_ || !s.mesh_.same(r.mesh) || !r.same(live_) ||
       !owner(r.context,s.device_.Get()) || !cb_valid(r.vs_cb2,s.device_.Get()))return false;
    if(r.gs_cb2 && !owner(r.gs_cb2,s.device_.Get()))return false;
    for(auto *view:r.gs_srv)
        if(view && (!owner(view,s.device_.Get()) || view==s.views_[0].Get() || view==s.views_[1].Get()))return false;
    return SUCCEEDED(s.device_->GetDeviceRemovedReason());
}
u64 Ticket::upload(u64 draw,const float *deltas,size_t n) noexcept {
    if(token_ || !deltas || n!=saved_.mesh.vertex_count || !current(draw) ||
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
    if(!token || token!=token_ || !current(draw) || !saved_.mesh.range.same(args))return 0;
    auto *c=saved_.context;
    const bool immediate=c->GetType()==D3D11_DEVICE_CONTEXT_IMMEDIATE;
    if(immediate && !verify_immediate(saved_))return 0;
    consumed_=true;
    ID3D11ShaderResourceView *resources[]={stream_.views_[0].Get(),stream_.views_[1].Get()};
    c->GSSetShaderResources(0,2,resources);
    c->GSSetConstantBuffers(2,1,&saved_.vs_cb2);
    c->GSSetShader(stream_.shader_.Get(),nullptr,0);
    if(args.instanced) c->DrawIndexedInstanced(args.count,args.instances,args.first,args.base,args.start);
    else c->DrawIndexed(args.count,args.first,args.base);
    c->GSSetShader(nullptr,nullptr,0);
    c->GSSetShaderResources(0,2,saved_.gs_srv);
    c->GSSetConstantBuffers(2,1,&saved_.gs_cb2);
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

