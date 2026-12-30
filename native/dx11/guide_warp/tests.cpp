#include "../engine_api.hpp"
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <vector>

using namespace ts4hp::gpu;
using SRV=ID3D11ShaderResourceView;
using CB=ID3D11Buffer;
namespace {
struct Stream {
    ComPtr<CB> data;
    ComPtr<SRV> srv;
    bool make(ID3D11Device *d,UINT n,bool words=false){
        D3D11_BUFFER_DESC b{};b.ByteWidth=n*(words?4:16);b.BindFlags=D3D11_BIND_SHADER_RESOURCE;
        D3D11_SHADER_RESOURCE_VIEW_DESC v{};v.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;
        v.Format=words?DXGI_FORMAT_R32_UINT:DXGI_FORMAT_R32G32B32A32_FLOAT;
        v.Buffer.NumElements=n;
        return SUCCEEDED(d->CreateBuffer(&b,nullptr,&data)) &&
               SUCCEEDED(d->CreateShaderResourceView(data.Get(),&v,&srv));
    }
};
struct Readback {
    ComPtr<CB> storage;
    bool get(ID3D11DeviceContext *c,SRV *srv,void *dest,u32 bytes){
        ComPtr<ID3D11Resource> resource;srv->GetResource(&resource);
        if(!storage){
            D3D11_BUFFER_DESC b{};b.ByteWidth=bytes;b.Usage=D3D11_USAGE_STAGING;
            b.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
            ComPtr<ID3D11Device> d;c->GetDevice(&d);
            if(FAILED(d->CreateBuffer(&b,nullptr,&storage)))return false;
        }
        c->CopyResource(storage.Get(),resource.Get());
        D3D11_MAPPED_SUBRESOURCE read{};
        if(FAILED(c->Map(storage.Get(),0,D3D11_MAP_READ,0,&read)))return false;
        std::memcpy(dest,read.pData,bytes);c->Unmap(storage.Get(),0);
        return true;
    }
};
// The caller holds the exact file and loader references for this entire call.
// Reject forwarded exports or tables from a different loaded image.
bool in_image(HMODULE image,const void *p){
    MEMORY_BASIC_INFORMATION info{};
    return p && VirtualQuery(p,&info,sizeof(info))==sizeof(info) &&
        info.Type==MEM_IMAGE && info.State==MEM_COMMIT && info.AllocationBase==image;
}
const ts4hp::EngineApi *verified_api(HMODULE image,void *getter){
    if(!image || !in_image(image,getter) ||
       reinterpret_cast<void*>(GetProcAddress(image,"thp_engine_v1"))!=getter)return nullptr;
    auto get=reinterpret_cast<ts4hp::GetEngine>(getter);
    constexpr u32 size=sizeof(ts4hp::EngineApi);
    if(get(size-1)!=nullptr || get(size+1)!=nullptr)return nullptr;
    auto api=get(size);
    if(!in_image(image,api) || api->bytes!=size || api->version!=1 ||
       !in_image(image,reinterpret_cast<const void*>(api->create_guides)) ||
       !in_image(image,reinterpret_cast<const void*>(api->step_guides)) ||
       !in_image(image,reinterpret_cast<const void*>(api->destroy_guides)))return nullptr;
    return api;
}
struct Solver {
    const ts4hp::EngineApi *api;
    std::unique_ptr<GuideGpu> local;
    void *handle{};
    u32 accepted{},declined{};
    explicit Solver(const ts4hp::EngineApi *engine):api(engine){}
    ~Solver(){if(handle)api->destroy_guides(handle);}
    bool prepare(ID3D11DeviceContext1 *context,const GuideMesh &mesh){
        if(api){
            handle=api->create_guides(context,17,18,19,72,&mesh,1);
            return handle!=nullptr;
        }
        local=std::make_unique<GuideGpu>();
        return local->prepare(context,17,18,19,72,mesh,1);
    }
    bool step(const Output &input,const GuideFrame &request,Correction &out){
        const u32 rc=api ? api->step_guides(handle,&input,&request,&out)
                         : u32(local->step(input,request,out));
        if(rc>1)throw rc;
        if(rc)++accepted;else ++declined;
        return rc==1;
    }
};
#define CHECK(x) do{if(!(x)){std::fprintf(stderr,"case %u failure line %d: %s\n",ordinal,__LINE__,#x);return __LINE__;}}while(false)
int run_case(const ts4hp::EngineApi *api,u32 ordinal,u32 vertices,u32 triangles,u32 nodes,u32 chains,
    const float *positions,const u32 *indices,const u32 *vertex,const u32 *guide,const u32 *binding,const u32 *links)try{
    ComPtr<ID3D11Device> device;ComPtr<ID3D11DeviceContext> immediate;
    CHECK(SUCCEEDED(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,
        D3D11_SDK_VERSION,&device,nullptr,&immediate)));
    ComPtr<ID3D11DeviceContext1> c;
    CHECK(SUCCEEDED(immediate.As(&c)));
    GuideMesh mesh{vertices,triangles,nodes,chains,indices,vertex,guide,binding,links};
    Solver solver(api);
    CHECK(solver.prepare(c.Get(),mesh));
    Stream pose,guard,axes;
    CHECK(pose.make(device.Get(),vertices)&&guard.make(device.Get(),16,true)&&axes.make(device.Get(),2*vertices));
    std::vector<float> basis(vertices*8),native(positions,positions+4*vertices),deltas(vertices*12);
    for(u32 i=0;i<vertices;++i){basis[i*8]=1;basis[i*8+5]=1;}
    c->UpdateSubresource(axes.data.Get(),0,nullptr,basis.data(),0,0);
    Readback status,readback;
    float capsule[]={-.5f,0,0,.01f,.5f,0,0,0,-.5f,0,0,0,.5f,0,0,0};
    GuideFrame request{};
    request.complete_colliders=request.all_passes_verified=request.empty_compute_slots=true;
    request.options.gravity=0;
    request.count=1;request.capsules=capsule;
    float peak=0,residual=0;
    u32 max_moved=0;
    for(u32 t=0;t<=240;++t){
        const auto tick=t+1;
        request.reset=t==0;
        request.stamp={17,tick,tick,tick,18,19,tick,tick,tick,vertices,72};
        const float time=std::min(float(t)/12.f,1.f);
        const float dx=.01f*time*time*(3-2*time);
        for(u32 i=0;i<vertices;++i)native[i*4]=positions[i*4]+dx;
        u32 data[16]={0,tick,0,vertices};
        std::memcpy(data+4,&request.stamp,48);
        c->UpdateSubresource(pose.data.Get(),0,nullptr,native.data(),0,0);
        c->UpdateSubresource(guard.data.Get(),0,nullptr,data,0,0);
        Output input{pose.srv.Get(),guard.srv.Get(),vertices,0,tick,tick,tick,axes.srv.Get(),c.Get(),17,18,19,tick};
        Correction out;
        if(!t){
            auto wrong=input;wrong.context=nullptr;
            CHECK(!solver.step(wrong,request,out));
            wrong=input;++wrong.tick;CHECK(!solver.step(wrong,request,out));
            wrong=input;++wrong.palette;CHECK(!solver.step(wrong,request,out));
            wrong=input;++wrong.topology;CHECK(!solver.step(wrong,request,out));
            wrong=input;++wrong.owner;CHECK(!solver.step(wrong,request,out));
        }
        CHECK(solver.step(input,request,out));
        CHECK(out.guard && out.deltas && out.expected && !std::memcmp(&out.stamp,&request.stamp,sizeof(Stamp)));
        Correction other;
        CHECK(!solver.step(input,request,other)&&!other.guard);
        u32 words[21]{};
        CHECK(status.get(c.Get(),out.guard,words,sizeof(words)));
        if(words[0])std::fprintf(stderr,"ordinal=%u step=%u error=0x%x\n",ordinal,t,words[0]);
        CHECK(!words[0]&&!std::memcmp(words+1,&request.stamp,80));
        CHECK(readback.get(c.Get(),out.deltas,deltas.data(),vertices*48));
        u32 moved=0;
        float max_delta=0;
        for(u32 i=0;i<vertices;++i){
            auto *v=&deltas[12*i];
            for(u32 j=0;j<12;++j){
                CHECK(std::isfinite(v[j]));
                if(!binding[4*i+3]||!t||j%4==3)CHECK(v[j]==0);
                CHECK(v[j]==deltas[links[i]*12+j]||j>=3);
            }
            moved+=v[0]!=0||v[1]!=0||v[2]!=0;
            max_delta=std::max(max_delta,std::sqrt(v[0]*v[0]+v[1]*v[1]+v[2]*v[2]));
        }
        max_moved=std::max(max_moved,moved);
        peak=std::max(peak,max_delta);residual=max_delta;
    }
    CHECK(solver.accepted==241 && solver.declined==246);
    std::printf("GUIDE_PATH ordinal=%u mode=%s accepted=%u declined=%u\n",
                ordinal,api?"engine_v1":"standalone",solver.accepted,solver.declined);
    std::printf("GUIDE ordinal=%u peak=%.9g residual=%.9g max_moved=%u\n",ordinal,peak,residual,max_moved);
    std::fflush(stdout);
    CHECK(max_moved>0 && peak>0 && peak<=.02f && residual<=std::min(.001f,peak*.1f));
    // Repeat the onset with 1/8192 m position packing and gravity.
    // Narrow alpha cards can become zero-width along an indexed edge.
    std::vector<std::array<u32,2>> collapsed;
    for(u32 i=0;i<vertices;++i)for(u32 j=0;j<3;++j)
        native[4*i+j]=std::nearbyint(positions[4*i+j]*8192.f)/8192.f;
    for(u32 i=0;i<triangles;++i)for(u32 j=0;j<3;++j){
        auto a=indices[3*i+j],b=indices[3*i+(j+1)%3];
        if(native[4*a]==native[4*b] && native[4*a+1]==native[4*b+1] && native[4*a+2]==native[4*b+2])
            collapsed.push_back({a,b});
    }
    request.options.gravity=9.81f;
    u32 moving=0;
    for(u32 t=0;t<4;++t){
        const u32 tick=242+t;
        request.reset=!t;
        request.stamp={17,tick,tick,tick,18,19,tick,tick,tick,vertices,72};
        for(u32 i=0;i<vertices;++i)native[4*i]=std::nearbyint(positions[4*i]*8192.f)/8192.f+.00075f*t;
        u32 data[16]={0,tick,0,vertices};
        std::memcpy(data+4,&request.stamp,48);
        c->UpdateSubresource(pose.data.Get(),0,nullptr,native.data(),0,0);
        c->UpdateSubresource(guard.data.Get(),0,nullptr,data,0,0);
        Output p{pose.srv.Get(),guard.srv.Get(),vertices,0,tick,tick,tick,axes.srv.Get(),c.Get(),17,18,19,tick};
        Correction result;
        CHECK(solver.step(p,request,result));
        u32 words[21]{};
        CHECK(status.get(c.Get(),result.guard,words,sizeof(words)));
        if(words[0])std::fprintf(stderr,"packed ordinal=%u step=%u error=0x%x\n",ordinal,t,words[0]);
        CHECK(!words[0]&&!std::memcmp(words+1,&request.stamp,80));
        CHECK(readback.get(c.Get(),result.deltas,deltas.data(),vertices*48));
        for(const auto &edge:collapsed)for(u32 j=0;j<3;++j)
            CHECK(deltas[edge[0]*12+j]==deltas[edge[1]*12+j]);
        for(u32 i=0;i<vertices;++i){
            const auto *v=&deltas[12*i];
            if(v[0] || v[1] || v[2]){CHECK(t && binding[4*i+3]);++moving;}
        }
    }
    CHECK(moving);
    // Same simulation tick with a new camera frame. No elapsed time,
    // no extra impulse. The complete residual must survive bit for bit.
    request.options.dt=0;
    request.stamp={17,245,246,245,18,19,246,245,246,vertices,72};
    Output hold{pose.srv.Get(),guard.srv.Get(),vertices,0,246,246,245,axes.srv.Get(),c.Get(),17,18,19,245};
    u32 holdGate[16]={0,246,0,vertices};
    std::memcpy(holdGate+4,&request.stamp,48);
    c->UpdateSubresource(guard.data.Get(),0,nullptr,holdGate,0,0);
    Correction stable;
    auto stale=request;
    ++stale.stamp.contact;
    CHECK(!solver.step(hold,stale,stable));
    capsule[8]+=.01f;
    CHECK(!solver.step(hold,request,stable));
    capsule[8]=capsule[0];
    CHECK(solver.step(hold,request,stable));
    u32 frozen[21]{};
    CHECK(status.get(c.Get(),stable.guard,frozen,sizeof(frozen)));
    CHECK(!frozen[0]&&!std::memcmp(frozen+1,&request.stamp,80));
    std::vector<float> paused(deltas.size());
    CHECK(readback.get(c.Get(),stable.deltas,paused.data(),vertices*48));
    CHECK(!std::memcmp(paused.data(),deltas.data(),vertices*48));
    ++hold.draw;++hold.frame;
    ++request.stamp.draw;++request.stamp.group;++request.stamp.frame;
    ++holdGate[1];std::memcpy(holdGate+4,&request.stamp,48);
    c->UpdateSubresource(guard.data.Get(),0,nullptr,holdGate,0,0);
    native[0]+=.0001f;
    c->UpdateSubresource(pose.data.Get(),0,nullptr,native.data(),0,0);
    CHECK(solver.step(hold,request,stable));
    CHECK(status.get(c.Get(),stable.guard,frozen,sizeof(frozen)));
    CHECK((frozen[0]&(1u<<30))!=0);
    for(u32 k=1;k<21;++k)CHECK(frozen[k]==0);
    std::printf("HELD ordinal=%u same_tick=exact stale_pose=native changed_contact=refused\n",ordinal);
    std::printf("PACKED ordinal=%u collapsed=%zu steps=4 moving=%u\n",ordinal,collapsed.size(),moving);
    std::fflush(stdout);
    return 0;
}catch(...){return -1;}
}
// Keep the existing standalone export for the capacity test.
extern "C" __declspec(dllexport) int check_mesh(u32 ordinal,u32 vertices,u32 triangles,u32 nodes,u32 chains,
    const float *positions,const u32 *indices,const u32 *vertex,const u32 *guide,const u32 *binding,const u32 *links){
    return run_case(nullptr,ordinal,vertices,triangles,nodes,chains,positions,indices,vertex,guide,binding,links);
}
extern "C" __declspec(dllexport) int check_mesh_engine_v1(HMODULE image,void *getter,
    u32 ordinal,u32 vertices,u32 triangles,u32 nodes,u32 chains,const float *positions,
    const u32 *indices,const u32 *vertex,const u32 *guide,const u32 *binding,const u32 *links)try{
    const auto *api=verified_api(image,getter);
    CHECK(api!=nullptr);
    return run_case(api,ordinal,vertices,triangles,nodes,chains,positions,indices,vertex,guide,binding,links);
}catch(...){return -1;}
extern "C" __declspec(dllexport) int get_profile_callbacks_v1(HMODULE image,void *getter,void **out){
    if(!out)return 1;
    const auto *api=verified_api(image,getter);
    if(!api)return 2;
    void *items[]={reinterpret_cast<void*>(api->prepare_profile),reinterpret_cast<void*>(api->view_profile),
                   reinterpret_cast<void*>(api->release_profile)};
    for(auto *p:items)if(!in_image(image,p))return 3;
    std::memcpy(out,items,sizeof(items));
    return 0;
}
extern "C" int check_pair(const ts4hp::EngineApi*,const thp_profile_input_v1*,const float*,
                         const void*,size_t,const char*,const void*,size_t,const char*);
extern "C" int check_scene(const ts4hp::EngineApi*,const thp_profile_input_v1*,const float*,
                          const void*,size_t,const char*);
extern "C" __declspec(dllexport) int check_packaged_scene_v1(HMODULE image,void *getter,
    const thp_profile_input_v1 *input,const float *xyz,const void *vs,size_t length)try{
    const auto *api=verified_api(image,getter);
    if(!api || !xyz || !input || !vs || (length!=4024 && length!=4024+1756) ||
       !in_image(image,reinterpret_cast<const void*>(api->prepare_witness)) ||
       !in_image(image,reinterpret_cast<const void*>(api->drop_witness)) ||
       !in_image(image,reinterpret_cast<const void*>(api->capture_pass)) ||
       !in_image(image,reinterpret_cast<const void*>(api->create)) ||
       !in_image(image,reinterpret_cast<const void*>(api->begin)) ||
       !in_image(image,reinterpret_cast<const void*>(api->issue)) ||
       !in_image(image,reinterpret_cast<const void*>(api->destroy)))return -2;
    if(length==4024+1756){
        const auto *shadow=static_cast<const unsigned char*>(vs)+4024;
        return check_pair(api,input,xyz,vs,4024,
            "06a508314174ad6051889e3150172df250c2b874d257bba0fe0737d7992e85e0",shadow,1756,
            "730aa2d7b0ae6ce5e3f35c412f79b216606fd0024112a3bbf521584fe08025d4");
    }
    return check_scene(api,input,xyz,vs,length,"06a508314174ad6051889e3150172df250c2b874d257bba0fe0737d7992e85e0");
}catch(...){return -1;}
