#include "../guide_gpu.hpp"
#include "../../post_skin/cas_shaders/contract.hpp"
#include <d3dcompiler.h>
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

using namespace ts4hp::gpu;
using Buffer=ComPtr<ID3D11Buffer>;
using Geo=ComPtr<ID3D11GeometryShader>;
struct Program{UINT id;const void *bytes;size_t len;const char *digest;};
struct Pass {
    ComPtr<ID3D11InputLayout> ia;
    ComPtr<ID3D11VertexShader> vs;
    Geo original,corrected;
    Buffer obj,stream;
    UINT stride{};
    std::array<Buffer,15> receipts{};
};
#define CHECK(x) do{if(!(x)){std::fprintf(stderr,"residual failed line=%d deferred=%d: %s\n",__LINE__,int(deferred),#x);return false;}}while(false)
#define DX(x) CHECK(SUCCEEDED(x))
using Toggle=u32(*)(u32);
static bool run(const Program *programs,const float *points,const UINT *corners,const float *changes,
                u64 tick,u64 pose,u64 contact,u64 owner,u64 topology,bool deferred,GuideGpu::ReadControls reader,Toggle toggle){
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> immediate,context;
    ComPtr<ID3D11DeviceContext1> c;
    DX(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&device,nullptr,&immediate));
    if(deferred){DX(device->CreateDeferredContext(0,&context));}else context=immediate;
    DX(context.As(&c));
    D3D11_INPUT_ELEMENT_DESC elements[]={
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

    auto make=[&](UINT size,UINT role,const void *data,Buffer &buf) {
        D3D11_BUFFER_DESC b{};b.BindFlags=role;b.ByteWidth=size;
        if(!role){b.Usage=D3D11_USAGE_STAGING;b.CPUAccessFlags=D3D11_CPU_ACCESS_READ;}
        D3D11_SUBRESOURCE_DATA src{data,0,0};
        return device->CreateBuffer(&b,data?&src:nullptr,&buf);
    };
    const float identity[16]={1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1};
    const float scales[]={32767,1,1,32767};
    float render[72]{},light[52]{},sky[52]{};
    std::memcpy(render+4,identity,64);std::memcpy(light+32,identity,64);
    Buffer cb[6];
    DX(make(16,4,scales,cb[1]));DX(make(288,4,render,cb[2]));
    DX(make(64,4,identity,cb[3]));DX(make(208,4,light,cb[4]));DX(make(208,4,sky,cb[5]));
    Pass passes[7];
    for(unsigned i=0;i<7;++i){
        auto &p=passes[i];const auto &s=programs[i];const auto id=s.id;
        const bool scaled=id==658, shadow=id==900||id==931;
        const bool visible=!scaled&&!shadow;
        float obj[768]{};
        std::memcpy(obj,identity,64);
        if(scaled)obj[16]=1;
        if(visible)std::memcpy(obj+16,identity,64);
        std::memcpy(obj+(scaled?20:shadow?16:32),identity,48);
        ts4hp::cas::Constants constants{{obj,768},{render,72},{light,52},{sky,52},{identity,16},{identity,16},pose,pose};
        CHECK(ts4hp::cas::qualify(s.len,s.digest,constants)==id);
        DX(make(sizeof(obj),4,obj,p.obj));
        DX(device->CreateVertexShader(s.bytes,s.len,nullptr,&p.vs));
        DX(device->CreateInputLayout(elements,11,s.bytes,s.len,&p.ia));
        std::vector<D3D11_SO_DECLARATION_ENTRY> fields;
        auto add=[&](const char *semantic,UINT index,BYTE count){
            fields.push_back({0,semantic,index,0,count,0});p.stride+=count*4;
        };
        if(visible){
            for(UINT k=0;k<5;++k)add("TEXCOORD",k,k<2?3:4);
            if(id!=902)add("TEXCOORD",6,4);
            if(id==933||id==992)add("TEXCOORD",7,4);
            add("COLOR",0,4);
        }else if(scaled){add("TEXCOORD",0,2);add("TEXCOORD",1,4);}
        add("SV_POSITION",0,4);
        auto shader=[&](const void *data,size_t size,Geo &gs){
            return device->CreateGeometryShaderWithStreamOutput(data,size,fields.data(),UINT(fields.size()),&p.stride,1,D3D11_SO_NO_RASTERIZED_STREAM,nullptr,&gs);
        };
        ComPtr<ID3DBlob> compiled;
        auto path=L"guarded_"+std::to_wstring(id)+L".cso";
        DX(D3DReadFileToBlob(path.c_str(),&compiled));
        DX(shader(s.bytes,s.len,p.original));DX(shader(compiled->GetBufferPointer(),compiled->GetBufferSize(),p.corrected));
        DX(make(p.stride*6,D3D11_BIND_STREAM_OUTPUT,nullptr,p.stream));
        for(auto &dest:p.receipts)DX(make(p.stride*6,0,nullptr,dest));
    }
    struct Vertex{int16_t p[4];UINT normal,uv0,uv1,joints,weights,tangent,color;};
    struct Morph{int16_t p[4];UINT normal,color;};
    static_assert(sizeof(Vertex)==36 && sizeof(Morph)==16);
    Vertex base[4]{};Morph morph[4]{};Skin skin[4]{};
    for(unsigned i=0;i<4;++i){
        for(unsigned k=0;k<3;++k){
            morph[i].p[k]=64;base[i].p[k]=int16_t(points[4*i+k]*8192)-64;
        }
        base[i].normal=0x007f7fff;base[i].tangent=0x00ff8080;base[i].weights=255;
        morph[i].normal=0x00808080;skin[i].weights=255;
    }
    Buffer vb,extra,ib,ids;
    DX(make(sizeof(base),1,base,vb));DX(make(sizeof(morph),1,morph,extra));
    DX(make(24,2,corners,ib));DX(make(24,8,corners,ids));
    D3D11_SHADER_RESOURCE_VIEW_DESC desc{};desc.Format=DXGI_FORMAT_R32_UINT;
    desc.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;desc.Buffer.NumElements=6;
    ComPtr<ID3D11ShaderResourceView> indices;
    DX(device->CreateShaderResourceView(ids.Get(),&desc,&indices));
    ID3D11Buffer *buffers[]={vb.Get(),extra.Get()};
    const UINT strides[]={36,16},offsets[]={0,0};
    c->IASetIndexBuffer(ib.Get(),DXGI_FORMAT_R32_UINT,0);
    c->IASetVertexBuffers(0,2,buffers,strides,offsets);
    c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    auto bind=[&](Pass &p){
        c->VSSetShader(p.vs.Get(),nullptr,0);c->IASetInputLayout(p.ia.Get());
        ID3D11Buffer *bs[]={p.obj.Get(),cb[1].Get(),cb[2].Get(),cb[3].Get(),cb[4].Get(),cb[5].Get()};
        ID3D11Buffer *clear=nullptr;
        c->VSSetConstantBuffers(0,1,&clear);
        const UINT first=0,len=192;
        c->VSSetConstantBuffers1(0,1,bs,&first,&len);
        c->VSSetConstantBuffers(1,5,bs+1);c->GSSetConstantBuffers(0,6,bs);
    };
    auto draw=[&](Pass &p,unsigned n,const Correction *group,ID3D11Buffer *expected){
        bind(p);
        if(group){
            ID3D11ShaderResourceView *resources[]={indices.Get(),group->deltas,group->guard};
            c->GSSetShaderResources(0,3,resources);
            c->GSSetConstantBuffers(6,1,&expected);
        }
        c->GSSetShader(group?p.corrected.Get():p.original.Get(),nullptr,0);
        std::vector<UINT> poison(6*p.stride/4,0x7fc00000);
        c->UpdateSubresource(p.stream.Get(),0,nullptr,poison.data(),0,0);
        c->SOSetTargets(1,p.stream.GetAddressOf(),offsets);
        c->DrawIndexed(6,0,0);
        c->SOSetTargets(0,nullptr,nullptr);c->GSSetShader(nullptr,nullptr,0);
        ID3D11ShaderResourceView *unbound[3]{};ID3D11Buffer *none=nullptr;
        c->GSSetShaderResources(0,3,unbound);c->GSSetConstantBuffers(6,1,&none);
        c->CopyResource(p.receipts[n].Get(),p.stream.Get());
    };
    for(auto &p:passes)draw(p,0,nullptr,nullptr);
    auto &visible=passes[2];CHECK(programs[2].id==902);
    Contract key{c.Get(),visible.ia.Get(),visible.vs.Get(),1,2,owner,topology,7,8,UINT(programs[2].len)};
    std::memcpy(key.hash.data(),programs[2].digest,65);
    CurrentPose gpu;
    const UINT root=0;
    CHECK(gpu.prepare(key,elements,11,skin,4,&root,1));
    CHECK(!gpu.prepare_correction(3) && gpu.prepare_correction(127));
    Frame f{key,{vb.Get(),1,1,0,144},{extra.Get(),2,1,0,64},
      {visible.obj.Get(),3,1,0,3072,true,10,11},{cb[1].Get(),4,1,0,16},1,pose,41,12,true,true,true,tick};
    Buffer stale;
    DX(make(sizeof(Stamp),4,nullptr,stale));
    Buffer errors[8];
    for(UINT n=1;n<=8;++n){
        if(n==8){
            // Change only the joint number of a zero-weight influence.
            // Original stage output stays identical, identity must fail.
            base[2].joints=256;
            c->UpdateSubresource(vb.Get(),0,nullptr,base,0,0);
            ++f.base.revision;
        }
        bind(visible);
        Output poseView{};CHECK(gpu.dispatch(f,f,poseView));
        Stamp expected{owner,tick,f.frame,pose,topology,7,f.draw,contact,50+n,4,127};
        float native[16]{},palette[720]{},corrections[48]{};
        std::memcpy(native,points,64);std::memcpy(palette,identity,48);
        std::memcpy(corrections,changes,sizeof(corrections));
        if(n==2)native[0]+=.01f; // current root mismatch
        if(n==3)native[8]+=.01f; // moving strand mismatch
        if(n==4)palette[3]+=.01f; // same vertex skin, stale palette
        if(n==5)corrections[0]=.02f; // nonzero pinned delta
        Residual solver{expected,native,palette,corrections};
        Correction group{};
        auto wrong=solver;++wrong.certificate.tick;CHECK(!gpu.correct(f,expected,wrong,group) && !group.guard);
        wrong=solver;++wrong.certificate.owner;CHECK(!gpu.correct(f,expected,wrong,group));
        wrong=solver;wrong.certificate.passes=1;CHECK(!gpu.correct(f,expected,wrong,group));
        CHECK(!gpu.correct(f,wrong.certificate,wrong,group));
        wrong=solver;++wrong.certificate.contact;CHECK(!gpu.correct(f,expected,wrong,group));
        CHECK(gpu.correct(f,expected,solver,group));
        ID3D11Buffer *stamp=group.expected;
        if(n==6 || n==7){
            if(n==6)++expected.tick;else ++expected.owner;
            c->UpdateSubresource(stale.Get(),0,nullptr,&expected,0,0);stamp=stale.Get();
        }
        DX(make(84,0,nullptr,errors[n-1]));
        ComPtr<ID3D11Resource> gate;group.guard->GetResource(&gate);
        c->CopyResource(errors[n-1].Get(),gate.Get());
        for(auto &p:passes)draw(p,n,&group,stamp);
        CHECK(!gpu.correct(f,solver.certificate,solver,group));
        ++f.draw;++f.frame;f.serial+=3;f.object.bind+=3;f.object.transition+=3;
    }
    // Independent of the CPU residual path. Advance one guide from
    // current base+morph streams, process a native cross-pass group and
    // collide a capsule on the third step. No readback until execution.
    auto &primary=passes[6];CHECK(programs[6].id==992);
    Contract mainKey{c.Get(),primary.ia.Get(),primary.vs.Get(),1,2,owner,topology,7,9,UINT(programs[6].len)};
    std::memcpy(mainKey.hash.data(),programs[6].digest,65);
    CurrentPose current;CHECK(current.prepare(mainKey,elements,11,skin,4,&root,1));
    auto &shadowProducer=passes[3];CHECK(programs[3].id==931);
    auto shadowKey=mainKey;
    shadowKey.layout=shadowProducer.ia.Get();
    shadowKey.vs=shadowProducer.vs.Get();
    shadowKey.bytes=UINT(programs[3].len);
    std::memcpy(shadowKey.hash.data(),programs[3].digest,65);
    CurrentPose paired;
    CHECK(!paired.prepare(mainKey,elements,11,skin,4,&root,1,992));
    CHECK(!paired.prepare(shadowKey,elements,11,skin,4,&root,1,933));
    CHECK(paired.prepare(shadowKey,elements,11,skin,4,&root,1,992));
    Buffer capturedAxes[6][2],capturedPose[6][2],pairedFlags[6];
    const UINT chain[]={0,1,2}, guide[]={0,3,2,0};
    constexpr UINT one=0x3f800000;
    const UINT weights[]={0,0,0,0,1,1,0,one,2,2,0,one,2,2,0,one};
    GuideGpu dynamic;
    CHECK(dynamic.prepare(c.Get(),owner,topology,7,127,{4,2,3,1,corners,chain,guide,weights,nullptr},1));
    float capsule[]={-.5f,1,0,.01f,.5f,1,0,0,-.5f,1,0,0,.5f,1,0,0};
    GuideFrame step{};
    step.options.gravity=0;
    step.capsules=capsule;step.count=1;
    step.complete_colliders=step.all_passes_verified=step.empty_compute_slots=true;
    Buffer flags[6],movedDelta,handDelta;DX(make(192,0,nullptr,handDelta));DX(make(192,0,nullptr,movedDelta));
    base[2].joints=0;
    f.contract=mainKey;f.object.buffer=primary.obj.Get();
    for(UINT k=0;k<6;++k){
        if(k==1)for(auto &v:base)v.p[0]+=8;
        c->UpdateSubresource(vb.Get(),0,nullptr,base,0,0);
        ++f.base.revision;++f.frame;++f.pose;++f.draw;++f.tick;
        f.serial+=4;f.object.bind+=4;f.object.transition+=4;
        if(k==1)for(auto &pass:passes)draw(pass,9,nullptr,nullptr);
        bind(primary);
        Output live{};CHECK(current.dispatch(f,f,live)&&live.axes);
        auto sf=f;sf.contract=shadowKey;sf.object.buffer=shadowProducer.obj.Get();
        bind(shadowProducer);
        Output companion{};CHECK(paired.dispatch(sf,sf,companion)&&companion.axes);
        for(unsigned j=0;j<2;++j){
            auto &output=j?companion:live;
            ComPtr<ID3D11Resource> axesView,poseView;
            output.axes->GetResource(&axesView);
            output.pose->GetResource(&poseView);
            DX(make(128,0,nullptr,capturedAxes[k][j]));
            DX(make(185*16,0,nullptr,capturedPose[k][j]));
            c->CopyResource(capturedAxes[k][j].Get(),axesView.Get());
            c->CopyResource(capturedPose[k][j].Get(),poseView.Get());
        }
        ComPtr<ID3D11Resource> statusView;
        companion.guard->GetResource(&statusView);
        DX(make(64,0,nullptr,pairedFlags[k]));
        c->CopyResource(pairedFlags[k].Get(),statusView.Get());
        bind(primary);
        step.stamp={owner,f.tick,f.frame,f.pose,topology,7,f.draw,contact+k,100+k,4,127};
        step.reset=false; // First tick and resume must rebase automatically.
        capsule[9]=capsule[13]=k==2?-1.f:1.f;
        if(k>=4){
            const float start=-.015f,end=k==4?start:-.005f;
            const float hand[]={start,-.01f,points[10],.01f,start,.08f,points[10],0,
                                end,-.01f,points[10],0,end,.08f,points[10],0};
            std::memcpy(capsule,hand,sizeof(hand));
        }
        Correction applied{};
        auto invalid=step;invalid.stamp.owner++;
        CHECK(!dynamic.step(live,invalid,applied)&&!applied.guard);
        if(!k){
            CHECK(!dynamic.step_configured(live,step,owner,0,0,reader,applied));
            CHECK(!dynamic.step_configured(live,step,owner,23,NAN,reader,applied));
        }
        if(k==4){
            CHECK(toggle(0)==1);
            CHECK(!dynamic.step_configured(live,step,owner,23,0,reader,applied)&&!applied.guard);
            CHECK(toggle(1)==1);
        }
        CHECK(dynamic.step_configured(live,step,owner,23,0,reader,applied));
        ComPtr<ID3D11Resource> guard;applied.guard->GetResource(&guard);
        DX(make(84,0,nullptr,flags[k]));
        c->CopyResource(flags[k].Get(),guard.Get());
        if(k==1||k==5){
            ComPtr<ID3D11Resource> delta;applied.deltas->GetResource(&delta);
            c->CopyResource(k==1?movedDelta.Get():handDelta.Get(),delta.Get());
        }
        if(k)for(auto &pass:passes)draw(pass,9+k,&applied,applied.expected);
    }
    if(deferred){
        ComPtr<ID3D11CommandList> list;DX(c->FinishCommandList(FALSE,&list));immediate->ExecuteCommandList(list.Get(),FALSE);
    }
    auto read=[&](Buffer &b,void *data,size_t size){
        D3D11_MAPPED_SUBRESOURCE m{};
        auto hr=immediate->Map(b.Get(),0,D3D11_MAP_READ,0,&m);
        if(SUCCEEDED(hr)){std::memcpy(data,m.pData,size);immediate->Unmap(b.Get(),0);}
        return hr;
    };
    for(unsigned n=0;n<8;++n){
        UINT err{};DX(read(errors[n],&err,4));
        if((err!=0)!=((n>=1 && n<=4)||n==7))std::fprintf(stderr,"test %u gate=%u\n",n+1,err);
        CHECK((err!=0)==((n>=1 && n<=4)||n==7));
    }
    for(unsigned p=0;p<7;++p){
        const auto id=programs[p].id;
        auto &pass=passes[p];auto words=pass.stride/4;
        std::vector<float> ref(words*6),values(words*6);
        DX(read(pass.receipts[0],ref.data(),6*pass.stride));
        for(float x:ref)CHECK(std::isfinite(x));
        for(unsigned n=1;n<=8;++n){
            DX(read(pass.receipts[n],values.data(),6*pass.stride));
            if(n!=1){CHECK(!std::memcmp(ref.data(),values.data(),6*pass.stride));continue;}
            unsigned changed=0;
            for(unsigned i=0;i<6;++i){
                auto *d=changes+12*corners[i];
                const auto pos=(i+1)*words-4;
                for(unsigned k=0;k<3;++k) {
                    CHECK(std::abs(values[pos+k]-(ref[pos+k]+d[k]))<1e-6f);
                    if(values[pos+k]!=ref[pos+k])++changed;
                }
                if(!corners[i])CHECK(!std::memcmp(&values[i*words],&ref[i*words],pass.stride));
                if(id==902||id==933||id==967||id==992) {
                    for(unsigned k=0;k<3;++k){
                        const UINT baseIndex=i*words+k;
                        CHECK(values[baseIndex]==ref[baseIndex]+d[4+k]);
                        CHECK(values[baseIndex+10]==ref[baseIndex+10]-d[k]);
                        if(id==933||id==992)CHECK(values[baseIndex+22]==ref[baseIndex+22]+d[8+k]);
                    }
                }
            }
            CHECK(changed>0);
        }
        std::printf("VS%u %s Rust contact -> guarded GS PASS valid=1 native_exact=7 bytes_per_pass=%u\n",
            id,deferred?"deferred":"immediate",6*pass.stride);
    }
    for(UINT k=0;k<6;++k){
        float axes[2][32]{},positions[2][185*4]{};
        UINT valid[16]{};
        DX(read(pairedFlags[k],valid,64));
        CHECK(valid[0]==0 && valid[3]==4);
        for(UINT j=0;j<2;++j){
            DX(read(capturedAxes[k][j],axes[j],128));
            DX(read(capturedPose[k][j],positions[j],185*16));
        }
        CHECK(!std::memcmp(axes[0],axes[1],128));
        CHECK(!std::memcmp(positions[0],positions[1],185*16));
    }
    std::printf("VS931/992 %s paired basis and pose byte-exact ticks=6\n",deferred?"deferred":"immediate");
    float motion[48]{};
    DX(read(movedDelta,motion,sizeof(motion)));
    for(UINT i=0;i<6;++i){
        UINT bits{};DX(read(flags[i],&bits,4));
        if(i<2||i>=4){if(bits)std::fprintf(stderr,"phase=%u error=%x\n",i,bits);CHECK(bits==0);}
        if(i==2)CHECK(bits&(1u<<20));
        if(i==3)CHECK(bits&(1u<<25));
    }
    CHECK(motion[0]==0 && motion[24]<-1e-5f);
    float push[48]{};
    DX(read(handDelta,push,sizeof(push)));
    const float gap=8.f/8192+push[24]-.005f;
    CHECK(push[0]==0 && push[24]>0 && gap>0 && gap<.0002f);
    for(auto &p:passes){
        const UINT n=p.stride/4;
        std::vector<float> a(6*n),b(6*n);
        DX(read(p.receipts[9],a.data(),6*p.stride));
        DX(read(p.receipts[10],b.data(),6*p.stride));
        for(unsigned i=0;i<6;++i){
            const auto j=(i+1)*n-4;
            for(unsigned k=0;k<3;++k)
                CHECK(std::abs(b[j+k]-(a[j+k]+motion[corners[i]*12+k]))<1e-6f);
            if(!corners[i])CHECK(!std::memcmp(&a[i*n],&b[i*n],p.stride));
        }
        for(unsigned k=11;k<=13;++k){
            DX(read(p.receipts[k],b.data(),6*p.stride));
            CHECK(!std::memcmp(a.data(),b.data(),6*p.stride));
        }
        DX(read(p.receipts[14],b.data(),6*p.stride));
        for(unsigned i=0;i<6;++i){
            const auto j=(i+1)*n-4;
            for(unsigned k=0;k<3;++k)
                CHECK(std::abs(b[j+k]-(a[j+k]+push[corners[i]*12+k]))<1e-6f);
            if(!corners[i])CHECK(!std::memcmp(&a[i*n],&b[i*n],p.stride));
        }
    }
    std::printf("Capsule moves tip %g m, clear gap %g m, native reset and fixed roots across all passes\n",push[24],gap);
    std::printf("Current pose -> GPU guides -> 7 guarded passes %s PASS tip=%g collision_and_prior_native=14\n",
                deferred?"deferred":"immediate",motion[24]);
    immediate->ClearState();
    return true;
}
extern "C" __declspec(dllexport) int verify_residual(const Program *programs,const float *points,const UINT *corners,
    const float *changes,u64 tick,u64 pose,u64 contact,u64 owner,u64 topology,GuideGpu::ReadControls reader,Toggle toggle){
    return run(programs,points,corners,changes,tick,pose,contact,owner,topology,false,reader,toggle)&&
        run(programs,points,corners,changes,tick,pose,contact,owner,topology,true,reader,toggle)?0:1;
}
