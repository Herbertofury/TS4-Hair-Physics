// Detached WARP qualification of the public packaged API. No game calls.
// The actor is a controlled rig with identity joints. The source geometry,
// quantizer and exact influences define its expected independent positions.
#include "../engine_api.hpp"
#include "../../../include/hair/witness_bridge.h"
#include <bcrypt.h>
#include <d3dcompiler.h>
#include <atomic>
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <vector>
namespace {
using namespace ts4hp;
using namespace ts4hp::gpu;
using Buffer=ComPtr<ID3D11Buffer>;
using Float3=std::array<float,3>;
constexpr UINT width=96;
struct Vertex {
    int16_t p[4];
    u32 normal;
    int16_t uv[4];
    u32 joints,weights,tangent,color;
};
struct Morph {int16_t p[4];u32 normal,color;};
static_assert(sizeof(Vertex)==36 && sizeof(Morph)==16);
template<class T> thp_profile_span_v1 span(const std::vector<T> &v){return {v.data(),v.size()*sizeof(T)};}
template<class T> thp_profile_span_v1 one(const T &v){return {&v,sizeof(v)};}
template<class T> u64 handle(T *v){return reinterpret_cast<u64>(v);}
struct Lifetime {
    const EngineApi *api;
    u64 profile{};
    ThpRenderWitness *witness{};
    void *session{};
    ~Lifetime(){
        if(session)api->destroy(session);
        if(witness)api->drop_witness(witness);
        if(profile)api->release_profile(profile);
    }
};
bool hash_data(const void *p,size_t size,uint8_t *digest) {
    return p && size && size<=UINT32_MAX &&
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE,nullptr,0,(PUCHAR)p,UINT(size),digest,32)>=0;
}
const float identity[16]={1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1};
struct Face {
    u32 ids[3]{},x{},y{};
    double area{};
};
bool shares(const Face &f,u32 i){return i==f.ids[0]||i==f.ids[1]||i==f.ids[2];}
// Select independently observable triangle corners at real chain endpoints.
// Camera transforms affect only the projection, never the simulation inputs.
Face select_face(const thp_profile_layout_v1 &model,const std::vector<Float3>&points,
                 bool tip,const Face *exclude){
    std::vector<unsigned char> wanted(model.vertices);
    for(u32 j=0;j<model.chains;++j){
        const u32 *g=model.guide4+j*4;
        u32 endpoint=model.node_vertex[g[0]+(tip?g[1]-1:0)];
        if(bool(model.binding4[4*endpoint+3])==tip)wanted[endpoint]=1;
    }
    Face best{};double score=0;
    for(u32 i=0;i<model.triangles;++i){
        const u32 *t=model.indices+3*i;
        if(exclude && (shares(*exclude,t[0])||shares(*exclude,t[1])||shares(*exclude,t[2])))continue;
        for(u32 k=0;k<3;++k)if(wanted[t[k]]){
            const u32 a=t[k],b=t[(k+1)%3],c=t[(k+2)%3];
            for(u32 x=0;x<3;++x){
                const u32 y=(x+1)%3;
                double area=double(points[b][x]-points[a][x])*(points[c][y]-points[a][y])-
                    double(points[c][x]-points[a][x])*(points[b][y]-points[a][y]);
                float mobility{};
                std::memcpy(&mobility,model.binding4+4*a+3,sizeof(mobility));
                const double candidate=std::abs(area)*(tip?mobility*mobility:1.f);
                if(candidate>score){best={{a,b,c},x,y,area};score=candidate;}
            }
        }
    }
    return best;
}
void camera(const Face &face,const std::vector<Float3> &p,float *project){
    const auto &a=p[face.ids[0]],&b=p[face.ids[1]],&c=p[face.ids[2]];
    const auto x=face.x,y=face.y;
    const double scale=1.6/face.area;
    project[x]=float(scale*(c[y]-a[y]));project[y]=float(scale*(a[x]-c[x]));
    project[4+x]=float(scale*(a[y]-b[y]));project[4+y]=float(scale*(b[x]-a[x]));
    project[3]=-.8f-project[x]*a[x]-project[y]*a[y];
    project[7]=-.8f-project[4+x]*a[x]-project[4+y]*a[y];
    project[11]=.5f;project[15]=1;
}
// The synthetic material emits barycentrics and the actual VS/GS eye vector.
// Only a triangle with all three tagged corners can pass this fragment gate.
constexpr char ps_source[]=R"shader(
struct Result {float4 tags:SV_Target0; float4 eye:SV_Target1;};
Result main(float3 normal:TEXCOORD0,float3 uv:TEXCOORD1,float4 uv1:TEXCOORD2,float4 eye:TEXCOORD3) {
    float3 weight=float3(uv.xy,uv1.x);
    if(!all(isfinite(normal)) || any(weight<.08) || abs(dot(weight,1.0.xxx)-1)>.001 ||
       (uv1.y>.001 && uv1.y<.999))discard;
    Result r;r.tags=float4(weight,uv1.y);r.eye=float4(eye.xyz,1);return r;
}
)shader";
struct Target {
    ComPtr<ID3D11Texture2D> texture,staging;
    ComPtr<ID3D11RenderTargetView> view;
    bool make(ID3D11Device *d) {
        D3D11_TEXTURE2D_DESC desc{};
        desc.Width=desc.Height=width;desc.MipLevels=desc.ArraySize=desc.SampleDesc.Count=1;
        desc.Format=DXGI_FORMAT_R32G32B32A32_FLOAT;desc.BindFlags=D3D11_BIND_RENDER_TARGET;
        if(FAILED(d->CreateTexture2D(&desc,nullptr,&texture)) ||
           FAILED(d->CreateRenderTargetView(texture.Get(),nullptr,&view)))return false;
        desc.Usage=D3D11_USAGE_STAGING;desc.BindFlags=0;desc.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
        return SUCCEEDED(d->CreateTexture2D(&desc,nullptr,&staging));
    }
};
// Solve the exact affine interpolation at the first vertex from the
// interior samples. Camera is at world origin and projection is affine.
bool read_corner(ID3D11DeviceContext *c,Target (&targets)[2],bool tip,Float3 &value){
    D3D11_MAPPED_SUBRESOURCE mapped[2]{};
    for(unsigned i=0;i<2;++i){
        c->CopyResource(targets[i].staging.Get(),targets[i].texture.Get());
        if(FAILED(c->Map(targets[i].staging.Get(),0,D3D11_MAP_READ,0,&mapped[i]))){
            if(i)c->Unmap(targets[0].staging.Get(),0);
            return false;
        }
    }
    double matrix[3][6]{};
    unsigned observed=0;
    for(UINT y=0;y<width;++y){
        auto row=[&](unsigned i){
            return reinterpret_cast<const float*>(static_cast<const uint8_t*>(mapped[i].pData)+y*mapped[i].RowPitch);
        };
        auto *tag=row(0),*eye=row(1);
        for(UINT x=0;x<width;++x,tag+=4,eye+=4){
            if(!eye[3] || (tag[3]>.5f)!=tip)continue;
            ++observed;
            const double lo=1./65535.;
            double v[6]={(tag[0]-lo)/(1-lo),(tag[1]-lo)/(1-lo),(tag[2]-lo)/(1-lo),-eye[0],-eye[1],-eye[2]};
            for(int i=0;i<3;++i)for(int j=0;j<6;++j)matrix[i][j]+=v[i]*v[j];
        }
    }
    for(auto &target:targets)c->Unmap(target.staging.Get(),0);
    if(observed<32){std::fprintf(stderr,"scene pixels=%u tip=%u\n",observed,unsigned(tip));return false;}
    for(int i=0;i<3;++i){
        const auto diagonal=matrix[i][i];if(!(diagonal>1.e-5))return false;
        for(auto &v:matrix[i])v/=diagonal;
        for(int k=0;k<3;++k)if(k!=i){
            const double scale=matrix[k][i];
            for(int j=0;j<6;++j)matrix[k][j]-=scale*matrix[i][j];
        }
    }
    for(int i=0;i<3;++i){value[i]=float(matrix[0][3+i]);if(!std::isfinite(value[i]))return false;}
    return true;
}
float distance(const Float3 &a,const Float3 &b){
    float d=0;for(int i=0;i<3;++i){const auto v=a[i]-b[i];d+=v*v;}return std::sqrt(d);
}
constexpr D3D11_INPUT_ELEMENT_DESC fields[]={
        {"POSITION",0,DXGI_FORMAT_R16G16B16A16_SNORM,0,0,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"NORMAL",0,DXGI_FORMAT_R8G8B8A8_UNORM,0,8,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"TEXCOORD",0,DXGI_FORMAT_R16G16_SNORM,0,12,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"TEXCOORD",1,DXGI_FORMAT_R16G16_SNORM,0,16,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"BLENDINDICES",0,DXGI_FORMAT_R8G8B8A8_UINT,0,20,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"BLENDWEIGHT",0,DXGI_FORMAT_R8G8B8A8_UNORM,0,24,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"TANGENT",0,DXGI_FORMAT_R8G8B8A8_UNORM,0,28,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"COLOR",1,DXGI_FORMAT_R8G8B8A8_UNORM,0,32,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"POSITION",1,DXGI_FORMAT_R16G16B16A16_SNORM,1,0,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"NORMAL",1,DXGI_FORMAT_R8G8B8A8_UNORM,1,8,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"COLOR",0,DXGI_FORMAT_R8G8B8A8_UNORM,1,12,D3D11_INPUT_PER_VERTEX_DATA,0}
    };

#define NEED(x) do{if(!(x)){std::fprintf(stderr,"scene step=%u line=%d failed %s\n",step,__LINE__,#x);return __LINE__;}}while(false)
#define DXSC(x) NEED(SUCCEEDED(x))
}
static int run_scene(const ts4hp::EngineApi* api,const thp_profile_input_v1* input,
    const float* xyz,const void* vs992,size_t bytes,const char* digest,
    const void *vs931,size_t shadow_bytes,const char *shadow_digest,bool pair)try{
    u32 step=0;
    NEED(api && input && input->catalog.data && input->ib_width==2 && xyz && vs992 &&
         api->bytes==sizeof(*api) && api->version==1 && observed_stage(bytes,digest)==992);
    NEED(!pair || (vs931 && shadow_digest && observed_stage(shadow_bytes,shadow_digest)==931));
    const u32 passes=pair?2u:1u,mask=pair?72u:64u;
    Lifetime life{api};
    NEED(api->prepare_profile(input,&life.profile)==0 && life.profile);
    thp_profile_layout_v1 model{};
    NEED(api->view_profile(life.profile,&model)==0 && model.vertices && model.chains && model.skin2);
    std::vector<Vertex> vb(model.vertices);
    std::vector<Morph> morph(model.vertices);
    std::vector<Float3> bind(model.vertices),actor_points(model.vertices);
    for(u32 i=0;i<model.vertices;++i){
        auto &v=vb[i];
        v.normal=0x007f7fff;v.tangent=0x00ff8080;v.color=0xff000000;
        morph[i].normal=0x00808080;
        for(auto &coord:v.uv)coord=-32767;
        v.joints=model.skin2[2*i];v.weights=model.skin2[2*i+1];
        auto weight=[&](unsigned k){return float((v.weights>>(k*8))&255)/255.f;};
        const float total=weight(1)+weight(0)+weight(2)+weight(3);
        for(u32 k=0;k<3;++k){
            const float scaled=std::nearbyint(xyz[3*i+k]*8192.f);
            NEED(std::isfinite(scaled) && scaled>=-32767 && scaled<=32767);
            v.p[k]=static_cast<int16_t>(scaled);
            bind[i][k]=((scaled/32767.f)*32767.f/8192.f)*total+0.f;
        }
    }
    const Face tip=select_face(model,bind,true,nullptr);
    const Face root=select_face(model,bind,false,&tip);
    NEED(std::abs(root.area)>1.e-10 && std::abs(tip.area)>1.e-10);
    for(unsigned k=0;k<3;++k){
        vb[root.ids[k]].uv[k]=32767;
        vb[tip.ids[k]].uv[k]=32767;
        vb[tip.ids[k]].uv[3]=32767;
    }
    ComPtr<ID3D11Device> d;ComPtr<ID3D11DeviceContext> immediate;ComPtr<ID3D11DeviceContext1> c;
    DXSC(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&d,nullptr,&immediate));
    DXSC(immediate.As(&c));
    ComPtr<ID3D11VertexShader> vs;ComPtr<ID3D11InputLayout> ia;
    DXSC(d->CreateVertexShader(vs992,bytes,nullptr,&vs));
    DXSC(d->CreateInputLayout(fields,11,vs992,bytes,&ia));
    ComPtr<ID3D11PixelShader> ps;ComPtr<ID3DBlob> shader,error;
    auto compiled=D3DCompile(ps_source,sizeof(ps_source)-1,nullptr,nullptr,nullptr,"main","ps_5_0",
        D3DCOMPILE_ENABLE_STRICTNESS|D3DCOMPILE_WARNINGS_ARE_ERRORS,0,&shader,&error);
    if(error)std::fprintf(stderr,"%s",static_cast<const char*>(error->GetBufferPointer()));
    DXSC(compiled);DXSC(d->CreatePixelShader(shader->GetBufferPointer(),shader->GetBufferSize(),nullptr,&ps));
    auto make=[&](const void *data,size_t n,UINT flags,Buffer &buf){
        D3D11_BUFFER_DESC b{};b.ByteWidth=UINT(n);b.BindFlags=flags;
        D3D11_SUBRESOURCE_DATA sub{data,0,0};
        return d->CreateBuffer(&b,data?&sub:nullptr,&buf);
    };
    Buffer v,m,ib,obj,scales,render,light,sky,shadow_object;
    ComPtr<ID3D11DeviceContext1> shadow,visible;
    ComPtr<ID3D11VertexShader> shadow_vs;
    ComPtr<ID3D11InputLayout> shadow_ia;
    ComPtr<ID3D11PixelShader> shadow_ps;
    ComPtr<ID3D11Query> shadow_stats;
    Target shadow_target;
    float shadow_constants[736]{};
    if(pair){
        ComPtr<ID3D11DeviceContext> first,second;
        DXSC(d->CreateDeferredContext(0,&first));DXSC(d->CreateDeferredContext(0,&second));
        DXSC(first.As(&shadow));DXSC(second.As(&visible));NEED(shadow.Get()!=visible.Get());
        DXSC(d->CreateVertexShader(vs931,shadow_bytes,nullptr,&shadow_vs));
        DXSC(d->CreateInputLayout(fields,11,vs931,shadow_bytes,&shadow_ia));
        DXSC(make(nullptr,sizeof(shadow_constants),4,shadow_object));
        for(UINT i=0;i<60;++i)std::memcpy(shadow_constants+16+12*i,identity,48);
        const char ps931[]="float4 main(float4 p:SV_Position):SV_Target{return float4(p.xyz,1);}";
        ComPtr<ID3DBlob> code;
        DXSC(D3DCompile(ps931,sizeof(ps931)-1,nullptr,nullptr,nullptr,"main","ps_5_0",
             D3DCOMPILE_ENABLE_STRICTNESS|D3DCOMPILE_WARNINGS_ARE_ERRORS,0,&code,nullptr));
        DXSC(d->CreatePixelShader(code->GetBufferPointer(),code->GetBufferSize(),nullptr,&shadow_ps));
        NEED(shadow_target.make(d.Get()));
    }else visible=c;
    DXSC(make(vb.data(),span(vb).bytes,D3D11_BIND_VERTEX_BUFFER,v));
    DXSC(make(morph.data(),span(morph).bytes,D3D11_BIND_VERTEX_BUFFER,m));
    DXSC(make(input->ib.data,input->ib.bytes,D3D11_BIND_INDEX_BUFFER,ib));
    float cb0[760]{},cb1[]={32767,1,1,32767},cb2[72]{},cb4[52]{},cb5[52]{};
    std::memcpy(cb4+32,identity,64);
    for(UINT i=0;i<60;++i)std::memcpy(cb0+32+12*i,identity,48);
    std::vector<ThpWitnessJoint> joints;
    for(u32 i=0;i<60;++i)if(model.used_palette&(u64{1}<<i)){
        ThpWitnessJoint j{i,model.bone_hashes[i],{}};std::memcpy(j.rows,identity,48);joints.push_back(j);
    }
    DXSC(make(nullptr,sizeof(cb0),4,obj));DXSC(make(cb1,sizeof(cb1),4,scales));
    DXSC(make(nullptr,sizeof(cb2),4,render));DXSC(make(cb4,sizeof(cb4),4,light));DXSC(make(cb5,sizeof(cb5),4,sky));
    ID3D11Buffer *constants[]={obj.Get(),scales.Get(),render.Get(),nullptr,light.Get(),sky.Get()};
    c->VSSetConstantBuffers(0,6,constants);
    c->VSSetShader(vs.Get(),nullptr,0);c->PSSetShader(ps.Get(),nullptr,0);
    const UINT strides[]={36,16},offsets[]={0,0};
    ID3D11Buffer *streams[]={v.Get(),m.Get()};
    c->IASetInputLayout(ia.Get());c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    c->IASetVertexBuffers(0,2,streams,strides,offsets);c->IASetIndexBuffer(ib.Get(),DXGI_FORMAT_R16_UINT,0);
    Target targets[2];NEED(targets[0].make(d.Get()) && targets[1].make(d.Get()));
    ID3D11RenderTargetView *rt[]={targets[0].view.Get(),targets[1].view.Get()};
    c->OMSetRenderTargets(2,rt,nullptr);
    const D3D11_VIEWPORT viewport{0,0,float(width),float(width),0,1};
    c->RSSetViewports(1,&viewport);
    D3D11_RASTERIZER_DESC desc{};desc.FillMode=D3D11_FILL_SOLID;desc.CullMode=D3D11_CULL_NONE;desc.DepthClipEnable=TRUE;
    ComPtr<ID3D11RasterizerState> rs;DXSC(d->CreateRasterizerState(&desc,&rs));c->RSSetState(rs.Get());
    const float clear[4]{};
    auto clear_targets=[&](){for(auto *view:rt)c->ClearRenderTargetView(view,clear);};
    ComPtr<ID3D11Query> stats;
    D3D11_QUERY_DESC qd{D3D11_QUERY_PIPELINE_STATISTICS,0};DXSC(d->CreateQuery(&qd,&stats));
    if(pair)DXSC(d->CreateQuery(&qd,&shadow_stats));
    // Both lists have their own complete recording state. The immediate
    // context renders only the independent native reference and executes
    // the two reserved lists in the verified order.
    auto bind_lane=[&](ID3D11DeviceContext1 *lane,bool producer){
        lane->ClearState();
        ID3D11Buffer *cb[]={producer?shadow_object.Get():obj.Get(),scales.Get(),render.Get(),nullptr,light.Get(),sky.Get()};
        lane->VSSetConstantBuffers(0,6,cb);
        lane->VSSetShader(producer?shadow_vs.Get():vs.Get(),nullptr,0);
        lane->PSSetShader(producer?shadow_ps.Get():ps.Get(),nullptr,0);
        lane->IASetInputLayout(producer?shadow_ia.Get():ia.Get());
        lane->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        lane->IASetVertexBuffers(0,2,streams,strides,offsets);lane->IASetIndexBuffer(ib.Get(),DXGI_FORMAT_R16_UINT,0);
        lane->RSSetViewports(1,&viewport);lane->RSSetState(rs.Get());
        lane->OMSetRenderTargets(producer?1u:2u,producer?shadow_target.view.GetAddressOf():rt,nullptr);
        if(producer)lane->ClearRenderTargetView(shadow_target.view.Get(),clear);
        else for(auto *view:rt)lane->ClearRenderTargetView(view,clear);
    };
    std::vector<ThpWitnessElement> elems;
    for(const auto &f:fields){
        ThpWitnessElement e{};std::memcpy(e.semantic,f.SemanticName,std::strlen(f.SemanticName));
        e.index=f.SemanticIndex;e.format=f.Format;e.slot=f.InputSlot;e.offset=f.AlignedByteOffset;
        elems.push_back(e);
    }
    static std::atomic<u64> next{100};
    const u64 epoch=next++;
    ThpRenderStamp stamp{epoch,81,model.casp_instance,82,83,1,0,0,model.geom_instance,model.lod,1,1,1,84,85,86,87,1,mask};
    Contract primary{c.Get(),ia.Get(),vs.Get(),86,88,epoch,84,85,89,UINT(bytes)};
    std::memcpy(primary.hash.data(),digest,65);
    EnginePass group[2]{};auto &pass=group[passes-1];
    auto &r=pass.state;auto &mesh=r.mesh;
    r.context=visible.Get();r.context_generation=88;r.topology=D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;r.stride=36;
    r.complete=r.no_stream_output=r.gpu_slots_verified=r.whole_constants=true;
    mesh={v.Get(),ib.Get(),ia.Get(),vs.Get(),ps.Get(),DXGI_FORMAT_R16_UINT,0,0,model.vertices,
          10,11,84,86,{model.triangles*3,1,0,0,0,false}};
    mesh.vs_hash=primary.hash;mesh.vs_bytes=UINT(bytes);mesh.shader_generation=89;mesh.pass_generation=90;
    mesh.morph=m.Get();mesh.morph_generation=12;mesh.morph_stride=16;
    mesh.owner_token=epoch;mesh.palette_generation=85;mesh.required_passes=mask;
    if(pair){
        auto &p=group[0].state;
        p=r;p.context=shadow.Get();p.context_generation=188;
        p.mesh.layout=shadow_ia.Get();p.mesh.vs=shadow_vs.Get();p.mesh.ps=shadow_ps.Get();
        p.mesh.shader_generation=189;p.mesh.pass_generation=190;
        p.mesh.vs_bytes=UINT(shadow_bytes);
        std::memcpy(p.mesh.vs_hash.data(),shadow_digest,65);
        primary={shadow.Get(),p.mesh.layout,p.mesh.vs,86,188,epoch,84,85,189,UINT(shadow_bytes),p.mesh.vs_hash};
    }
    ThpWitnessScene scene{};
    scene.abi_bytes=sizeof(scene);scene.version=1;scene.selected_owner=epoch;
    scene.expected_clients=scene.expected_actors=1;scene.expected_draws=passes;
    std::memcpy(scene.game_sha256,input->game_sha256,32);
    std::memcpy(scene.content_sha256,input->content_sha256,32);
    scene.catalog=input->catalog;NEED(hash_data(scene.catalog.data,scene.catalog.bytes,scene.catalog_sha256));
    ThpWitnessSource source{input->casp,input->geom,input->rig,input->scalp,91,1,1,84,model.lod};
    const u64 part=input->casp.instance;
    ThpWitnessClient client{81,82,0,0,0,one(part)};
    ThpWitnessActor actor{};
    ThpRenderPass commands[2]{};
    auto &planned=commands[passes-1];
    actor.commands={commands,sizeof(commands[0])*passes};actor.joints=span(joints);actor.positions=span(actor_points);
    ThpWitnessDraw observations[2]{};auto &draw=observations[passes-1];
    draw.phase=1;draw.instances=1;draw.ib_width=2;draw.vb_stride=36;draw.morph_stride=16;
    draw.shader_bytes=UINT(bytes);NEED(hash_data(vs992,bytes,draw.shader_sha256));
    draw.layout=span(elems);draw.ib=input->ib;draw.vb=span(vb);draw.morph=span(morph);
    scene.sources=one(source);scene.clients=one(client);scene.actors=one(actor);scene.draws={observations,sizeof(observations[0])*passes};
    const float capsule[]={-1,0,-4,.01f,1,0,-4,0,-1,0,-4,0,1,0,-4,0};
    float tip_motion=0,root_motion=0,reference_error=0;
    Float3 beforePause{};
    for(step=1;step<=6;++step){
        const bool is_tip=step!=3;
        const u64 tick=step-(step>=5?1u:0u);
        const auto &face=is_tip?tip:root;
        const u64 frame=step+u64(pair),firstExec=(step-1)*passes+1,visibleExec=firstExec+passes-1;
        // Exercise both record orders. In the CAS trace, visible commands
        // arrived first even though the shadow list executed first.
        const bool visibleFirst=pair && step!=1;
        const u64 ordinal=visibleFirst?visibleExec:firstExec;
        const u64 last=visibleFirst?firstExec:visibleExec;
        stamp.frame=frame;stamp.tick=stamp.pose=stamp.contact=tick;
        const float dx=.00075f*float(step==5?3:step-1);
        std::memcpy(actor.world,identity,64);actor.world[3]=dx;
        for(u32 i=0;i<model.vertices;++i){
            actor_points[i]=bind[i];actor_points[i][0]+=dx;
        }
        std::memcpy(cb0,identity,64);cb0[3]=dx;
        std::memset(cb2,0,sizeof(cb2));camera(face,actor_points,cb2+4);
        if(step==5)cb2[7]+=.04f; // camera-only presentation
        for(UINT i=0;i<4;++i)for(UINT j=0;j<4;++j){
            double sum=0;
            for(UINT k=0;k<4;++k)sum+=double(cb2[4+4*i+k])*cb0[4*k+j];
            cb0[16+4*i+j]=float(sum);
        }
        if(pair){
            std::memcpy(shadow_constants,actor.world,64);
            std::memcpy(cb4+32,cb2+4,64);
            c->UpdateSubresource(shadow_object.Get(),0,nullptr,shadow_constants,0,0);
            c->UpdateSubresource(light.Get(),0,nullptr,cb4,0,0);
        }
        c->UpdateSubresource(obj.Get(),0,nullptr,cb0,0,0);
        c->UpdateSubresource(render.Get(),0,nullptr,cb2,0,0);
        clear_targets();c->DrawIndexed(model.triangles*3,0,0);
        Float3 native{};NEED(read_corner(c.Get(),targets,is_tip,native));
        const auto native_error=distance(native,actor_points[face.ids[0]]);
        reference_error=std::max(reference_error,native_error);
        if(native_error>1.e-5f)std::fprintf(stderr,"ref=%g,%g,%g actor=%g,%g,%g\n",native[0],native[1],native[2],
            actor_points[face.ids[0]][0],actor_points[face.ids[0]][1],actor_points[face.ids[0]][2]);
        NEED(native_error<1.e-5f);
        scene.sample=scene.client_sample=actor.sample=draw.sample={epoch,1,1,frame,tick,86,83,1,1};
        actor.stamp=stamp;
        planned={last,992,handle(vs.Get()),89,handle(v.Get()),10,handle(ib.Get()),11,handle(m.Get()),12,
                 88,last,visibleExec,90,model.vertices,model.triangles*3};
        draw.pass={last,992,handle(mesh.vs),mesh.shader_generation,handle(mesh.vertices),mesh.vertex_generation,
            handle(mesh.indices),mesh.index_generation,handle(mesh.morph),mesh.morph_generation,
            r.context_generation,last,visibleExec,mesh.pass_generation,mesh.vertex_count,mesh.range.count};
        draw.pose=tick;
        draw.cb0={handle(obj.Get()),20,step,88,0,one(cb0)};
        draw.cb1={handle(scales.Get()),21,1,88,0,one(cb1)};
        draw.cb4={handle(light.Get()),24,pair?step:1u,88,0,one(cb4)};
        pass.command_list=last;pass.execution=visibleExec;
        r.pose_token=tick;r.draw_token=r.serial=last;
        r.expected_group={epoch,tick,frame,tick,84,85,ordinal,tick,step,model.vertices,mask};
        for(u32 i=0;i<6;++i)if(constants[i])
            r.pass.source[i]={constants[i],20+i,(i==0||i==2||(pair&&i==4))?step:1u,0,0};
        cas::Constants values{{cb0,760},{cb2,72},{cb4,52},{cb5,52},{},{},tick,0};
        NEED(api->capture_pass(&pass,&values)==1);
        if(pair){
            bind_lane(shadow.Get(),true);
            bind_lane(visible.Get(),false);
            auto &s=group[0].state;
            s.draw_token=s.serial=ordinal;s.pose_token=tick;
            s.expected_group=r.expected_group;
            s.pass.source=r.pass.source;
            s.pass.source[0]={shadow_object.Get(),120,step,0,0};
            group[0].command_list=ordinal;group[0].execution=firstExec;
            auto transform=values;transform.object={shadow_constants,736};
            NEED(api->capture_pass(&group[0],&transform)==1);
            commands[0]={ordinal,931,handle(shadow_vs.Get()),189,handle(v.Get()),10,handle(ib.Get()),11,
                handle(m.Get()),12,188,ordinal,firstExec,190,model.vertices,model.triangles*3};
            auto &depth=observations[0];depth=draw;
            depth.pass={ordinal,931,handle(s.mesh.vs),s.mesh.shader_generation,
                handle(s.mesh.vertices),s.mesh.vertex_generation,handle(s.mesh.indices),s.mesh.index_generation,
                handle(s.mesh.morph),s.mesh.morph_generation,s.context_generation,ordinal,firstExec,
                s.mesh.pass_generation,s.mesh.vertex_count,s.mesh.range.count};
            depth.shader_bytes=UINT(shadow_bytes);
            NEED(hash_data(vs931,shadow_bytes,depth.shader_sha256));
            depth.cb0={handle(shadow_object.Get()),120,step,188,0,one(shadow_constants)};
            depth.cb1.context=depth.cb4.context=188;
        }
        EngineUpdate u{};
        u.identity=stamp;u.passes=group;u.count=passes;
        Input object=pair?Input{shadow_object.Get(),120,step,0,sizeof(shadow_constants)}
                         :Input{obj.Get(),20,step,0,sizeof(cb0)};
        u.live={primary,{v.Get(),10,1,0,model.vertices*36},{m.Get(),12,1,0,model.vertices*16},
            object,{scales.Get(),21,1,0,sizeof(cb1)},frame,tick,ordinal,ordinal,true,true,true,tick};
        u.qualified=u.live;
        u.guides.stamp=r.expected_group;u.guides.count=1;u.guides.capsules=capsule;u.guides.reset=step==1;
        u.guides.options.dt=step==5?0.f:step==6?1.f/60:1.f/120;
        u.guides.complete_colliders=u.guides.all_passes_verified=u.guides.empty_compute_slots=true;
        if(!life.session){
            EngineSetup setup{life.profile,stamp,primary,fields,11,passes,1,group};
            life.session=api->create(&setup);NEED(life.session);
        }
        if(pair && step==1){
            // A distinct earlier closed census attests a genuinely inverted
            // reservation. Its witness, commands and draws all agree. Only
            // the engine's execution-order gate should reject this request.
            auto reversed=scene;
            auto subject=actor;
            ThpWitnessDraw obs[]={observations[0],observations[1]};
            ThpRenderPass plan[]={commands[0],commands[1]};
            EnginePass bad_group[]={group[0],group[1]};
            auto invalid=u;
            reversed.sample.frame=reversed.client_sample.frame=subject.sample.frame=subject.stamp.frame=1;
            invalid.identity.frame=invalid.guides.stamp.frame=invalid.live.frame=invalid.qualified.frame=1;
            invalid.passes=bad_group;
            for(u32 i=0;i<2;++i){
                obs[i].sample.frame=1;
                obs[i].pass.execution=plan[i].execution=bad_group[i].execution=2-i;
                bad_group[i].state.expected_group.frame=1;
            }
            subject.commands=one(plan);
            reversed.actors=one(subject);reversed.draws=one(obs);
            NEED(api->prepare_witness(&reversed,&life.witness)==1 && life.witness);
            invalid.witness=life.witness;
            NEED(!api->begin(life.session,&invalid));
            NEED(!api->issue(life.session,bad_group,life.witness));
            api->drop_witness(life.witness);life.witness=nullptr;
        }
        ThpRenderWitness *bad=nullptr;
        ++planned.ordinal;NEED(!api->prepare_witness(&scene,&bad) && !bad);--planned.ordinal;
        NEED(api->prepare_witness(&scene,&life.witness)==1 && life.witness);
        u.witness=life.witness;
        auto invalid=u;invalid.witness=nullptr;NEED(!api->begin(life.session,&invalid));
        invalid=u;++invalid.identity.actor;NEED(!api->begin(life.session,&invalid));
        if(pair){
            invalid=u;invalid.count=1;NEED(!api->begin(life.session,&invalid));
            EnginePass swapped[]={group[0],group[1]};
            std::swap(swapped[0].execution,swapped[1].execution);
            invalid=u;invalid.passes=swapped;NEED(!api->begin(life.session,&invalid));
        }
        NEED(api->begin(life.session,&u)==1);
        NEED(!api->begin(life.session,&u));
        if(!pair){clear_targets();c->Begin(stats.Get());}
        ComPtr<ID3D11CommandList> lists[2];
        for(u32 recorded=0;recorded<passes;++recorded){
            const u32 i=visibleFirst?1-recorded:recorded;
            const auto &live=group[i];
            auto stale=live;++stale.state.pose_token;
            NEED(!api->issue(life.session,&stale,life.witness));
            stale=live;++stale.execution;NEED(!api->issue(life.session,&stale,life.witness));
            NEED(!api->issue(life.session,&live,nullptr));
            NEED(api->issue(life.session,&live,life.witness)==1);
            NEED(!api->issue(life.session,&live,life.witness));
            if(pair)DXSC(live.state.context->FinishCommandList(FALSE,&lists[i]));
        }
        if(pair){
            NEED(lists[0] && lists[1] && lists[0].Get()!=lists[1].Get() && group[0].execution<pass.execution);
            c->Begin(shadow_stats.Get());
            c->ExecuteCommandList(lists[0].Get(),TRUE);
            c->End(shadow_stats.Get());
            c->Begin(stats.Get());
            c->ExecuteCommandList(lists[1].Get(),TRUE);
        }
        c->End(stats.Get());
        Float3 actual{};NEED(read_corner(c.Get(),targets,is_tip,actual));
        D3D11_QUERY_DATA_PIPELINE_STATISTICS count{},depth_count{};
        NEED(c->GetData(stats.Get(),&count,sizeof(count),0)==S_OK);
        NEED(count.IAPrimitives==model.triangles && count.GSInvocations==model.triangles &&
             count.GSPrimitives==model.triangles);
        if(pair){
            NEED(c->GetData(shadow_stats.Get(),&depth_count,sizeof(depth_count),0)==S_OK);
            NEED(depth_count.IAPrimitives==model.triangles && depth_count.GSInvocations==model.triangles &&
                 depth_count.GSPrimitives==model.triangles && depth_count.PSInvocations>0);
            std::printf("ENGINE_PAIR_STEP frame=%u recorded=%u first=931 second=992 shadow_IA=%llu shadow_GS=%llu visible_IA=%llu visible_GS=%llu\n",
                step,visibleFirst?992u:931u,depth_count.IAPrimitives,depth_count.GSPrimitives,count.IAPrimitives,count.GSPrimitives);
        }
        const float offset=distance(actual,native);
        if(step==4)beforePause=actual;
        if(step==5)NEED(distance(beforePause,actual)<1.e-5f && offset>1.e-5f);
        if(step==6)NEED(offset>1.e-5f);
        if(step==1)NEED(offset<1.e-6f);
        else if(is_tip)tip_motion=std::max(tip_motion,offset);
        else root_motion=offset;
        std::printf("ENGINE_STEP frame=%u vertex=%u tip=%u IA=%llu GS=%llu displacement=%.9g native_error=%.9g\n",
            step,face.ids[0],unsigned(is_tip),count.IAPrimitives,count.GSPrimitives,offset,native_error);
        api->drop_witness(life.witness);life.witness=nullptr;
    }
    NEED(tip_motion>1.e-5f && root_motion<1.e-5f && tip_motion>5*root_motion);
    if(pair)std::printf("ENGINE_PAIR vertices=%u triangles=%u frames=6 ticks=5 producer=931 consumer=992 lists=12 reversed_rejected=1 tip=%.9g root=%.9g native_error=%.9g PASS\n",
        model.vertices,model.triangles,tip_motion,root_motion,reference_error);
    std::printf("ENGINE_SCENE vertices=%u triangles=%u frames=6 ticks=5 tip=%.9g root=%.9g native_error=%.9g PASS\n",
        model.vertices,model.triangles,tip_motion,root_motion,reference_error);
    NEED(std::fflush(stdout)==0);
    c->ClearState();
    return 0;
}catch(...){return -1;}

extern "C" int check_scene(const ts4hp::EngineApi* api,const thp_profile_input_v1* input,
    const float* xyz,const void* vs992,size_t bytes,const char* digest){
    return run_scene(api,input,xyz,vs992,bytes,digest,nullptr,0,nullptr,false);
}

extern "C" __declspec(dllexport) int check_pair(const ts4hp::EngineApi* api,const thp_profile_input_v1* input,
    const float* xyz,const void* vs992,size_t bytes,const char* digest,
    const void* vs931,size_t shadow_bytes,const char *shadow_digest){
    return run_scene(api,input,xyz,vs992,bytes,digest,vs931,shadow_bytes,shadow_digest,true);
}
