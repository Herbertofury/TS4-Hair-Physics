#include "guide_gpu.hpp"
#include "step_cs.h"
#include "small_cs.h"
#include "medium_cs.h"
#include "follow_cs.h"
#include "condition_cs.h"
#include "repeat_cs.h"
#include "basis_cs.h"
#include "certify_cs.h"
#include "audit_cs.h"
#include "interpolate_cs.h"
#include "seal_cs.h"
#include <cmath>
#include <cstring>
#include <vector>
namespace ts4hp::gpu {
namespace {
using SRV=ID3D11ShaderResourceView;
using UAV=ID3D11UnorderedAccessView;
using CB=ID3D11Buffer;
using CS=ID3D11ComputeShader;
struct Buffer {
    ComPtr<CB> data;
    ComPtr<SRV> read;
    ComPtr<UAV> write;
    bool make(ID3D11Device *d,UINT n,DXGI_FORMAT fmt,const void *initial=nullptr,bool writable=false){
        D3D11_BUFFER_DESC b{};
        const UINT stride=fmt==DXGI_FORMAT_R32_UINT?4:fmt==DXGI_FORMAT_R32G32_UINT?8:16;
        b.ByteWidth=n*stride;
        b.Usage=initial?D3D11_USAGE_IMMUTABLE:D3D11_USAGE_DEFAULT;
        b.BindFlags=D3D11_BIND_SHADER_RESOURCE;
        if(writable)b.BindFlags|=D3D11_BIND_UNORDERED_ACCESS;
        D3D11_SUBRESOURCE_DATA src{initial,0,0};
        if(FAILED(d->CreateBuffer(&b,initial?&src:nullptr,&data)))return false;
        D3D11_SHADER_RESOURCE_VIEW_DESC v{};v.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;
        v.Format=fmt;v.Buffer.NumElements=n;
        if(FAILED(d->CreateShaderResourceView(data.Get(),&v,&read)))return false;
        if(!writable)return true;
        D3D11_UNORDERED_ACCESS_VIEW_DESC u{};u.ViewDimension=D3D11_UAV_DIMENSION_BUFFER;
        u.Format=fmt;u.Buffer.NumElements=n;
        return SUCCEEDED(d->CreateUnorderedAccessView(data.Get(),&u,&write));
    }
};
struct Constants {u32 v,n,g,reset;GuideConfig config;u32 triangles,count,pad[2];};
static_assert(sizeof(Constants)==64);
bool constant(ID3D11Device *d,u32 bytes,CB **out){
    D3D11_BUFFER_DESC b{};b.ByteWidth=bytes;b.BindFlags=D3D11_BIND_CONSTANT_BUFFER;
    return SUCCEEDED(d->CreateBuffer(&b,nullptr,out));
}
bool view(SRV *s,ID3D11Device *d,DXGI_FORMAT fmt,u32 count){
    if(!s)return false;
    D3D11_SHADER_RESOURCE_VIEW_DESC desc{};s->GetDesc(&desc);
    ComPtr<ID3D11Device> device;s->GetDevice(&device);
    return device.Get()==d && desc.Format==fmt && desc.ViewDimension==D3D11_SRV_DIMENSION_BUFFER &&
           !desc.Buffer.FirstElement && desc.Buffer.NumElements>=count;
}
bool empty(ID3D11DeviceContext1 *c){
    if(c->GetType()!=D3D11_DEVICE_CONTEXT_IMMEDIATE)return true;
    ComPtr<CS> cs;ComPtr<ID3D11Predicate> predicate;BOOL condition{};
    c->GetPredication(&predicate,&condition);c->CSGetShader(&cs,nullptr,nullptr);
    if(cs||predicate)return false;
    for(UINT i=0;i<8;++i){
        ComPtr<SRV> srv;c->CSGetShaderResources(i,1,&srv);if(srv)return false;
        if(i<3){ComPtr<CB> cb;c->CSGetConstantBuffers(i,1,&cb);if(cb)return false;}
        if(i<2){ComPtr<UAV> uav;c->CSGetUnorderedAccessViews(i,1,&uav);if(uav)return false;}
    }
    return true;
}
}
struct GuideGpu::Impl {
    ComPtr<ID3D11Device> d;
    ComPtr<ID3D11DeviceContext1> ctx;
    ComPtr<CS> solve,follow,condition,repeat,basis,certify,interpolate,audit,seal;
    Buffer corners,node,guide,bind,offsets,pairs,links,capsules,proposal[2],changes,interior,temporaryNodes,temporaryPositions;
    struct Page {Buffer nodes,position,status;ComPtr<CB> stamp;} pages[2];
    ComPtr<CB> config;
    u64 owner{},topology{},palette{};
    u32 passes{},capacity{},current{},solve_groups{};
    bool repair{},suspended=true;
    // Compare all capsule endpoints and radii on a paused presentation.
    float last_capsules[64*16]{};
    u64 sim{},hair{};
    Stamp prior{};
    Constants params{};
};
GuideGpu::GuideGpu()=default;
GuideGpu::~GuideGpu()=default;
bool GuideGpu::prepare(ID3D11DeviceContext1 *context,u64 owner,u64 topology,u64 palette,
                       u32 passes,const GuideMesh &m,u32 capacity){
    if(impl_ || !context || !owner || !topology || !palette || !(passes&(16u|64u)) || (passes&~127u) ||
        !capacity || capacity>64 || !m.vertices || m.vertices>250000 || !m.triangles || m.triangles>500000 ||
        !m.chains || m.chains>2048 || m.nodes<2*m.chains || m.nodes>4096 ||
        !m.indices || !m.node_vertex || !m.guide4 || !m.binding4)return false;
    auto p=std::make_unique<Impl>();
    p->ctx=context;context->GetDevice(&p->d);
    auto *d=p->d.Get();
    if(!d || d->GetFeatureLevel()<D3D_FEATURE_LEVEL_11_0)return false;
    p->owner=owner;p->topology=topology;p->palette=palette;p->passes=passes;p->capacity=capacity;
    p->params={m.vertices,m.nodes,m.chains,0,{},m.triangles,0,{}};
    u32 offset=0,longest=0;
    for(u32 i=0;i<m.chains;++i){
        auto g=m.guide4+4*i;
        if(g[0]!=offset || g[1]<2 || g[1]>128 || g[2]>6 || g[3] || offset+g[1]>m.nodes)return false;
        for(u32 j=0;j<g[1];++j){
            const auto v=m.node_vertex[offset+j];
            if(v>=m.vertices || (!j && m.binding4[v*4+3]!=0))return false;
        }
        offset+=g[1];if(g[1]>longest)longest=g[1];
    }
    if(offset!=m.nodes)return false;
    std::vector<u32> offsets(m.vertices+1),pairs(6*m.triangles),visited(m.vertices);
    for(u32 i=0;i<m.vertices;++i){
        const auto b=m.binding4+i*4;
        float weights[2];std::memcpy(weights,b+2,8);
        if(b[0]>=m.nodes||b[1]>=m.nodes)return false;
        for(float w:weights)if(!(w>=0 && w<=1))return false;
        if(m.links){
            const auto j=m.links[i];
            if(j>=m.vertices || visited[j]++ || std::memcmp(b,m.binding4+4*j,16))return false;
        }
    }
    for(u32 i=0;i<3*m.triangles;++i){
        const auto v=m.indices[i];if(v>=m.vertices)return false;
        ++offsets[v+1];
    }
    for(u32 i=0;i<m.vertices;++i)offsets[i+1]+=offsets[i];
    auto cursor=offsets;
    for(u32 i=0;i<3*m.triangles;i+=3)for(u32 j=0;j<3;++j){
        const u32 dest=2*cursor[m.indices[i+j]]++;
        pairs[dest]=m.indices[i+(j+1)%3];
        pairs[dest+1]=m.indices[i+(j+2)%3];
    }
    constexpr auto u=DXGI_FORMAT_R32_UINT,f=DXGI_FORMAT_R32G32B32A32_FLOAT,q=DXGI_FORMAT_R32G32B32A32_UINT;
    if(!p->corners.make(d,m.triangles*3,u,m.indices) || !p->node.make(d,m.nodes,u,m.node_vertex) ||
       !p->guide.make(d,m.chains,q,m.guide4) || !p->bind.make(d,m.vertices,q,m.binding4) ||
       !p->pairs.make(d,3*m.triangles,DXGI_FORMAT_R32G32_UINT,pairs.data()) ||
       !p->offsets.make(d,m.vertices+1,u,offsets.data()) || !p->capsules.make(d,capacity*4,f) ||
       !p->interior.make(d,m.vertices,f,nullptr,true) ||
       !p->temporaryNodes.make(d,m.nodes*3,f,nullptr,true) ||
       !p->temporaryPositions.make(d,m.vertices*2,f,nullptr,true) ||
       !p->changes.make(d,m.vertices*3,f,nullptr,true) || !constant(d,sizeof(Constants),&p->config))return false;
    p->repair=m.links!=nullptr;
    if(p->repair && !p->links.make(d,m.vertices,u,m.links))return false;
    for(auto &b:p->proposal)if(!b.make(d,m.vertices*3,f,nullptr,true))return false;
    for(auto &b:p->pages){
        if(!b.nodes.make(d,m.nodes*3,f,nullptr,true)||!b.position.make(d,m.vertices*2,f,nullptr,true)||
           !b.status.make(d,21,u,nullptr,true)||!constant(d,sizeof(Stamp),&b.stamp))return false;
    }
#define BUILD(field,name) if(FAILED(d->CreateComputeShader(name,sizeof(name),nullptr,&p->field)))return false
    const u32 group_size=longest>32?16:64;
    p->solve_groups=(m.chains+group_size-1)/group_size;
    if(longest<=32){BUILD(solve,small_cs);}
    else if(longest<=48){BUILD(solve,medium_cs);}
    else{BUILD(solve,step_cs);}
    BUILD(follow,follow_cs);BUILD(condition,condition_cs);BUILD(repeat,repeat_cs);BUILD(basis,basis_cs);
    BUILD(interpolate,interpolate_cs);
    BUILD(certify,certify_cs);BUILD(audit,audit_cs);BUILD(seal,seal_cs);
#undef BUILD
    impl_=std::move(p);
    return true;
}
bool GuideGpu::step_configured(const Output &pose,GuideFrame input,u64 sim,u64 hair,float wet,
                               ReadControls reader,Correction &packet) noexcept {
    packet={};
    if(!impl_)return false;
    auto &b=*impl_;
    const bool reset=b.suspended;
    b.suspended=true;
    float values[8]{};
    if(!sim || !hair || !reader || (b.sim && (sim!=b.sim || hair!=b.hair)) ||
       reader(sim,hair,wet,input.options.max_displacement,values)!=1)return false;
    static_assert(sizeof(GuideConfig)==sizeof(values));
    const float elapsed=input.options.dt;
    std::memcpy(&input.options,values,sizeof(values));
    input.options.dt=elapsed;
    input.reset|=reset;
    if(!step(pose,input,packet))return false;
    b.sim=sim;b.hair=hair;b.suspended=false;
    return true;
}
bool GuideGpu::step(const Output &pose,const GuideFrame &input,Correction &packet) noexcept {
    packet={};
    if(!impl_ || !input.complete_colliders || !input.all_passes_verified || !input.empty_compute_slots)return false;
    auto &b=*impl_;
    auto *c=b.ctx.Get();auto *d=b.d.Get();
    const auto &s=input.stamp;
    auto &p=b.params;
    if(pose.context!=c || pose.owner!=s.owner || pose.topology!=s.topology ||
       pose.palette!=s.palette || pose.tick!=s.tick ||
       s.owner!=b.owner || s.topology!=b.topology || s.palette!=b.palette || s.passes!=b.passes ||
       !s.tick || !s.contact || !s.pose || !s.frame || !s.group || !s.draw ||
       s.vertices!=p.v || s.vertices!=pose.vertices || s.pose!=pose.pose_generation ||
       s.draw!=pose.draw || s.frame!=pose.frame || !input.capsules || !input.count || input.count>b.capacity ||
       !view(pose.pose,d,DXGI_FORMAT_R32G32B32A32_FLOAT,p.v) ||
       !view(pose.axes,d,DXGI_FORMAT_R32G32B32A32_FLOAT,p.v*2) ||
       !view(pose.guard,d,DXGI_FORMAT_R32_UINT,16) || !empty(c) || FAILED(d->GetDeviceRemovedReason()))return false;
    const float elapsed=input.options.dt;
    const bool held=elapsed==0.f;
    if(held){
        if(input.reset || !b.prior.tick || s.frame<=b.prior.frame || s.tick!=b.prior.tick ||
           s.pose!=b.prior.pose || s.contact!=b.prior.contact || input.count!=p.count ||
           !(input.options.max_displacement>0 && input.options.max_displacement<=1000))return false;
        for(u32 i=0;i<p.count;++i){
            const auto *prev=b.last_capsules+16*i;
            const auto *now=input.capsules+16*i;
            for(u32 k=0;k<8;++k){
                if(k%4==3){if(now[k]!=prev[k] || now[k+8]!=0)return false;}
                else if(now[k]!=prev[k+8] || now[k+8]!=now[k])return false;
            }
        }
    }else if(!(elapsed>=.001f && elapsed<=1.f/15) || s.tick<=b.prior.tick ||
             (!input.reset && (!b.prior.tick || s.tick!=b.prior.tick+1)))return false;
    if(s.draw<=b.prior.draw || s.frame<b.prior.frame ||
       s.group<=b.prior.group || s.pose<b.prior.pose || s.contact<b.prior.contact)return false;
    auto &old=b.pages[b.current];
    auto &next=b.pages[b.current^1];
    u32 steps=1;
    if(!input.reset)while(steps<8 && elapsed>float(steps)/120.f)++steps;
    p.config=input.options;
    p.config.dt=input.reset?1.f/120:elapsed/float(steps);
    p.count=input.count;p.reset=input.reset?1:0;
    const UINT clear[4]{};
    c->ClearUnorderedAccessViewUint(next.status.write.Get(),clear);
    c->UpdateSubresource(next.stamp.Get(),0,nullptr,&s,0,0);
    const D3D11_BOX region{0,0,0,input.count*64,1,1};
    // No allocations on the recording thread. Both adjacent slices evaluate
    // their common endpoint identically, including the authored endpoint.
    float sliced[64*16];
    auto bind_capsules=[&](u32 first,u32 last){
        if(steps==1 || (first==0 && last==steps)){
            c->UpdateSubresource1(b.capsules.data.Get(),0,&region,input.capsules,0,0,0);
            return;
        }
        for(u32 i=0;i<p.count;++i){
            auto *dst=sliced+i*16;
            auto *src=input.capsules+i*16;
            for(u32 j=0;j<8;++j){
                auto sample=[&](u32 at){
                    if(!at)return src[j];
                    if(at==steps)return src[j+8];
                    return float((double(src[j])*(steps-at)+double(src[j+8])*at)/steps);
                };
                dst[j]=j%4==3?src[j]:sample(first);
                dst[j+8]=j%4==3?src[j+8]:sample(last);
            }
        }
        c->UpdateSubresource1(b.capsules.data.Get(),0,&region,sliced,0,0,0);
    };
    CB *constants[]={b.config.Get(),next.stamp.Get(),old.stamp.Get()};
    c->CSSetConstantBuffers(0,3,constants);
    auto run=[&](CS *shader,u32 groups,UAV *target,const std::array<SRV*,8> &src){
        UAV *targets[]={target,next.status.write.Get()};
        c->CSSetShaderResources(0,8,src.data());
        c->CSSetUnorderedAccessViews(0,2,targets,nullptr);
        c->CSSetShader(shader,nullptr,0);
        c->Dispatch(groups,1,1);
        UAV *none[2]{};
        c->CSSetUnorderedAccessViews(0,2,none,nullptr);
    };
    const auto groups=[](u32 n){return (n+63)/64;};
    Buffer *beforeNodes=&old.nodes,*beforePosition=&old.position;
    for(u32 step=1;step<=steps;++step){
        const bool temporary=((steps-step)&1)!=0;
        Buffer &nodes=temporary?b.temporaryNodes:next.nodes;
        Buffer &positions=temporary?b.temporaryPositions:next.position;
        bind_capsules(step-1,step);
        auto *points=pose.pose;
        if(step!=steps){
            p.pad[0]=step;p.pad[1]=steps;
            c->UpdateSubresource(b.config.Get(),0,nullptr,&p,0,0);
            run(b.interpolate.Get(),groups(p.v),b.interior.write.Get(),
                {pose.pose,old.position.read.Get()});
            points=b.interior.read.Get();
        }
        p.pad[0]=0;p.pad[1]=0;
        c->UpdateSubresource(b.config.Get(),0,nullptr,&p,0,0);
        if(held)c->CopyResource(nodes.data.Get(),old.nodes.data.Get());
        else run(b.solve.Get(),b.solve_groups,nodes.write.Get(),
            {points,b.node.read.Get(),b.guide.read.Get(),beforeNodes->read.Get(),b.capsules.read.Get()});
        std::array<SRV*,8> surface={points,nodes.read.Get(),b.bind.read.Get(),
            b.offsets.read.Get(),b.pairs.read.Get(),pose.axes,nullptr,b.links.read.Get()};
        run(b.follow.Get(),groups(p.v),b.proposal[0].write.Get(),surface);
        if(b.repair)for(u32 i=0;i<4;++i){
            surface[6]=b.proposal[i%2].read.Get();
            run(i?b.repeat.Get():b.condition.Get(),groups(p.v),b.proposal[1-i%2].write.Get(),surface);
        }
        surface[6]=b.proposal[0].read.Get();
        run(b.basis.Get(),groups(p.v),b.changes.write.Get(),surface);
        run(b.certify.Get(),groups(p.v+p.triangles),nullptr,
            {points,b.changes.read.Get(),beforePosition->read.Get(),b.corners.read.Get(),b.capsules.read.Get()});
        run(b.audit.Get(),groups(p.v>p.n?p.v:p.n),positions.write.Get(),
            {points,b.changes.read.Get(),pose.guard,old.status.read.Get(),b.bind.read.Get(),nodes.read.Get(),old.position.read.Get()});
        beforeNodes=&nodes;
        beforePosition=&positions;
    }
    if(steps>1){
        // Check the displayed endpoint sweep too. Never publish an
        // intermediate packet or clear a failed substep's status.
        bind_capsules(0,steps);
        run(b.certify.Get(),groups(p.v+p.triangles),nullptr,
            {pose.pose,b.changes.read.Get(),old.position.read.Get(),b.corners.read.Get(),b.capsules.read.Get()});
    }
    run(b.seal.Get(),1,nullptr,{});
    CB *none[3]{};
    c->CSSetConstantBuffers(0,3,none);
    c->CSSetShader(nullptr,nullptr,0);
    if(FAILED(d->GetDeviceRemovedReason()))return false;
    std::memcpy(b.last_capsules,input.capsules,input.count*64);
    b.current^=1;
    b.prior=s;
    packet={b.changes.read.Get(),next.status.read.Get(),next.stamp.Get(),s};
    return true;
}
} // namespace ts4hp::gpu
