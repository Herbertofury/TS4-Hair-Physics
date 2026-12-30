#include "../current_pose.hpp"
#include "consumer.hpp"
#include "../../post_skin/stage_catalog.hpp"
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <initializer_list>
using namespace ts4hp::gpu;
using Buffer=ComPtr<ID3D11Buffer>;
#define CHECK(t) do{if(!(t)){std::fprintf(stderr,"VS%u failed line %d: %s\n",stage,__LINE__,#t);return false;}}while(false)
#define DX(t) CHECK(SUCCEEDED(t))

static bool run(unsigned stage,const void *code,size_t size,const char *hash,bool deferred){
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
    ComPtr<ID3D11InputLayout> layout;
    ComPtr<ID3D11VertexShader> vs;
    DX(device->CreateVertexShader(code,size,nullptr,&vs));
    DX(device->CreateInputLayout(elements,11,code,size,&layout));
    Contract key{c.Get(),layout.Get(),vs.Get(),1,2,3,4,5,6,static_cast<u32>(size)};
    std::memcpy(key.hash.data(),hash,65);
    Skin influences[]={{256,0x55AA},{256,0x55AA},{256,0x55AA}};
    const u32 roots[]={0,2};
    CurrentPose pipeline;
    if(stage==658){
        CHECK(!pipeline.prepare(key,elements,11,influences,3,roots,2));
        std::puts("VS658 no world transform: rejected");
        return true;
    }
    auto unknown=key;unknown.hash[0]='z';
    CHECK(!pipeline.prepare(unknown,elements,11,influences,3,roots,2));
    elements[4].AlignedByteOffset=24;
    CHECK(!pipeline.prepare(key,elements,11,influences,3,roots,2));
    elements[4].AlignedByteOffset=20;
    CHECK(pipeline.prepare(key,elements,11,influences,3,roots,2));
    auto make=[&](UINT bytes,UINT role,const void *data,Buffer &out,bool dynamic=false){
        D3D11_BUFFER_DESC desc{};desc.ByteWidth=bytes;desc.BindFlags=role;
        desc.Usage=dynamic?D3D11_USAGE_DYNAMIC:role?D3D11_USAGE_DEFAULT:D3D11_USAGE_STAGING;
        desc.CPUAccessFlags=dynamic?D3D11_CPU_ACCESS_WRITE:role?0:D3D11_CPU_ACCESS_READ;
        D3D11_SUBRESOURCE_DATA src{data,0,0};
        return device->CreateBuffer(&desc,data?&src:nullptr,&out);
    };
    struct Vertex {int16_t xyz[4]; u32 normal,uv0,uv1,joints,weights,tangent,color;};
    struct Morph {int16_t xyz[4];u32 normal,color;};
    static_assert(sizeof(Vertex)==36 && sizeof(Morph)==16);
    Vertex base[4]{};
    Morph morph[4]{};
    for(UINT i=1;i<4;++i){
        auto &v=base[i];v.xyz[0]=i==1?-4096:i==2?4096:0;
        v.xyz[1]=i==3?4096:-4096;v.xyz[2]=1024;
        v.joints=256;v.weights=0x55AA;v.normal=0x00ff7f7f;v.tangent=0x808080ff;
        morph[i].xyz[0]=1024;morph[i].xyz[1]=2048;morph[i].xyz[2]=-256;
        morph[i].normal=0x00808080;
    }
    const bool axes=stage==933||stage==992;
    if(axes){
        base[2].normal=0x00e28429;base[2].tangent=0x80b4eb67;
        morph[2].normal=0x00899075;
    }
    Buffer vb0,vb1,object,scale,render,light,sky;
    DX(make(sizeof(base),1,base,vb0));DX(make(sizeof(morph),1,morph,vb1));
    DX(make(65536,4,nullptr,object,true));
    const float scales[]={32767,1,1,32767};
    float cb2[72]{},cb4[52]{},cb5[52]{};
    for(UINT j=0;j<4;++j)cb2[4+5*j]=cb4[32+5*j]=1;
    DX(make(16,4,scales,scale));DX(make(sizeof(cb2),4,cb2,render));
    DX(make(sizeof(cb4),4,cb4,light));DX(make(sizeof(cb5),4,cb5,sky));
    // Identity projection makes the original VS clip position an independent
    // reference for the world point. Capture both emitted basis axes too.
    D3D11_SO_DECLARATION_ENTRY fields[]={{0,"SV_POSITION",0,0,4,0},
        {0,"TEXCOORD",0,0,3,0},{0,"TEXCOORD",7,0,4,0}};
    const UINT step=axes?44:16;
    ComPtr<ID3D11GeometryShader> pass;
    DX(device->CreateGeometryShaderWithStreamOutput(code,size,fields,axes?3:1,&step,1,
        D3D11_SO_NO_RASTERIZED_STREAM,nullptr,&pass));
    Buffer so;
    DX(make(step*3,D3D11_BIND_STREAM_OUTPUT,nullptr,so));
    const unsigned cases=axes?7:5;
    Buffer worlds[7],guards[7],references[7],basis[7];
    Buffer outputs[7],result,params;
    DX(make(48,D3D11_BIND_UNORDERED_ACCESS,nullptr,result));
    DX(make(16,D3D11_BIND_CONSTANT_BUFFER,nullptr,params));
    D3D11_UNORDERED_ACCESS_VIEW_DESC u{};
    u.Format=DXGI_FORMAT_R32G32B32A32_FLOAT;u.ViewDimension=D3D11_UAV_DIMENSION_BUFFER;
    u.Buffer.NumElements=3;
    ComPtr<ID3D11UnorderedAccessView> sink;
    ComPtr<ID3D11ComputeShader> consumer;
    DX(device->CreateUnorderedAccessView(result.Get(),&u,&sink));
    DX(device->CreateComputeShader(consume_pose,sizeof(consume_pose),nullptr,&consumer));
    constexpr UINT floats=(3+2+180)*4;
    Frame f{key,{vb0.Get(),11,1,36,108,false},{vb1.Get(),12,1,16,48,false},
            {object.Get(),13,1,256,3072,true},{scale.Get(),14,1,0,16,false},
            9,31,0x100000001ull,71,true,true,true};
    const UINT strides[]={36,16},offsets[]={36,16};
    ID3D11Buffer *vbs[]={vb0.Get(),vb1.Get()};
    c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    c->IASetInputLayout(layout.Get());c->IASetVertexBuffers(0,2,vbs,strides,offsets);
    c->VSSetShader(vs.Get(),nullptr,0);
    c->VSSetConstantBuffers(1,1,scale.GetAddressOf());
    c->VSSetConstantBuffers(2,1,render.GetAddressOf());
    c->VSSetConstantBuffers(4,1,light.GetAddressOf());
    c->VSSetConstantBuffers(5,1,sky.GetAddressOf());
    D3D11_MAPPED_SUBRESOURCE mapping{};
    DX(c->Map(object.Get(),0,D3D11_MAP_WRITE_DISCARD,0,&mapping));
    std::memset(mapping.pData,0xff,256);c->Unmap(object.Get(),0);
    const bool shadow=stage==900||stage==931;
    D3D11_FEATURE_DATA_THREADING threading{};
    DX(device->CheckFeatureSupport(D3D11_FEATURE_THREADING,&threading,sizeof(threading)));
    const unsigned palette=shadow?16:32;
    const float identity[16]={1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1};
    for(UINT i=0;i<cases;++i){
        DX(make(4*floats,0,nullptr,worlds[i]));
        DX(make(64,0,nullptr,guards[i]));
        DX(make(step*3,0,nullptr,references[i]));
        if(axes)DX(make(96,0,nullptr,basis[i]));
        DX(make(48,0,nullptr,outputs[i]));
        float rows[768]{};
        std::memcpy(rows,identity,64);
        rows[0]=0;rows[1]=-1;rows[4]=1;rows[5]=0;rows[3]=.125f;rows[7]=.25f;
        if(!shadow)std::memcpy(rows+16,rows,64);
        std::memcpy(rows+palette,identity,48);std::memcpy(rows+palette+12,identity,48);
        rows[palette+15]=.375f*(i+1);
        if(axes && i==1) {
            rows[palette+17]=1.75f;rows[palette+22]=1.5f;
            rows[palette+18]=-.25f;
        }
        if(i==5 || i==6){
            base[1].normal=i==5?0x007f7f7f:0x00ff7f7f;
            c->UpdateSubresource(vb0.Get(),0,nullptr,base,0,0);++f.base.revision;
        }
        if(i==6){
            rows[palette+10]=rows[palette+22]=0;
            rows[palette+8]=rows[palette+20]=1;
        }
        if(i==2)rows[palette+1]=std::numeric_limits<float>::quiet_NaN();
        if(i==3){base[3].weights=255;c->UpdateSubresource(vb0.Get(),0,nullptr,base,0,0);++f.base.revision;}
        if(i==4){base[3].weights=0x55AA;c->UpdateSubresource(vb0.Get(),0,nullptr,base,0,0);++f.base.revision;}
        f.object.offset=256+3072*i;f.object.revision=i+1;
        DX(c->Map(object.Get(),0,D3D11_MAP_WRITE_NO_OVERWRITE,0,&mapping));
        std::memcpy(static_cast<unsigned char*>(mapping.pData)+f.object.offset,rows,sizeof(rows));
        c->Unmap(object.Get(),0);
        UINT first=f.object.offset/16,n=192;
        // Explicitly transition the fixture-owned VS slot on WARP. An
        // emulated list can elide same-buffer range-only rebinding.
        ID3D11Buffer *clear=nullptr;
        c->VSSetConstantBuffers(0,1,&clear);
        c->VSSetConstantBuffers1(0,1,object.GetAddressOf(),&first,&n);
        f.object.transition=f.serial-2;f.object.bind=f.serial-1;
        Output out{};
        auto stale=f;++stale.object.revision;CHECK(!pipeline.dispatch(f,stale,out));
        stale=f;stale.complete=false;CHECK(!pipeline.dispatch(stale,stale,out));
        stale=f;stale.compute_slots_empty=false;CHECK(!pipeline.dispatch(stale,stale,out));
        stale=f;stale.object.offset=65536;CHECK(!pipeline.dispatch(stale,stale,out));
        stale=f;++stale.contract.owner;CHECK(!pipeline.dispatch(stale,stale,out));
        if(deferred && !threading.DriverCommandLists) {
            stale=f;stale.object.transition=0;CHECK(!pipeline.dispatch(stale,stale,out));
        }
        if(!deferred){
            stale=f;stale.object.offset+=256;CHECK(!pipeline.dispatch(stale,stale,out));
            stale=f;c->CSSetConstantBuffers(2,1,scale.GetAddressOf());
            CHECK(!pipeline.dispatch(stale,stale,out));ID3D11Buffer *none=nullptr;c->CSSetConstantBuffers(2,1,&none);
            if(axes){
                c->CSSetUnorderedAccessViews(2,1,sink.GetAddressOf(),nullptr);
                CHECK(!pipeline.dispatch(f,f,out));
                ID3D11UnorderedAccessView *clearUAV=nullptr;
                c->CSSetUnorderedAccessViews(2,1,&clearUAV,nullptr);
            }
        }
        CHECK(pipeline.dispatch(f,f,out));
        CHECK(out.frame==f.frame && out.draw==f.draw && out.pose_generation==f.pose && out.vertices==3 && out.roots==2);
        CHECK((out.axes!=nullptr)==axes);
        if(axes){
            ComPtr<ID3D11Resource> dataAxes;
            out.axes->GetResource(&dataAxes);c->CopyResource(basis[i].Get(),dataAxes.Get());
        }
        UINT expected[]={UINT(f.draw),UINT(f.draw>>32),3,0};
        c->UpdateSubresource(params.Get(),0,nullptr,expected,0,0);
        c->CSSetShader(consumer.Get(),nullptr,0);
        c->CSSetConstantBuffers(0,1,params.GetAddressOf());
        ID3D11ShaderResourceView *inputs[]={out.pose,out.guard};
        c->CSSetShaderResources(0,2,inputs);
        c->CSSetUnorderedAccessViews(0,1,sink.GetAddressOf(),nullptr);
        c->Dispatch(1,1,1);
        c->CSSetShader(nullptr,nullptr,0);
        c->CSSetConstantBuffers(0,1,&clear);
        ID3D11ShaderResourceView *empty[2]{};
        ID3D11UnorderedAccessView *none=nullptr;
        c->CSSetShaderResources(0,2,empty);
        c->CSSetUnorderedAccessViews(0,1,&none,nullptr);
        c->CopyResource(outputs[i].Get(),result.Get());
        ComPtr<ID3D11Resource> data,status;
        out.pose->GetResource(&data);out.guard->GetResource(&status);
        c->CopyResource(worlds[i].Get(),data.Get());c->CopyResource(guards[i].Get(),status.Get());
        CHECK(!pipeline.dispatch(f,f,out) && !out.pose && !out.guard && !out.axes);
        if(i!=2 && i!=3 && i<5){
            c->GSSetShader(pass.Get(),nullptr,0);
            UINT zero=0;
            c->SOSetTargets(1,so.GetAddressOf(),&zero);c->Draw(3,0);
            c->SOSetTargets(0,nullptr,nullptr);
            c->GSSetShader(nullptr,nullptr,0);c->CopyResource(references[i].Get(),so.Get());
        }
        ++f.frame;++f.pose;++f.draw;f.serial+=3;
    }
    if(deferred){
        ComPtr<ID3D11CommandList> list;DX(c->FinishCommandList(FALSE,&list));
        immediate->ExecuteCommandList(list.Get(),FALSE);
    }
    auto read=[&](ID3D11Buffer *b,void *dst,size_t len){
        D3D11_MAPPED_SUBRESOURCE m{};
        auto hr=immediate->Map(b,0,D3D11_MAP_READ,0,&m);
        if(SUCCEEDED(hr)){std::memcpy(dst,m.pData,len);immediate->Unmap(b,0);}
        return hr;
    };
    float error=0,axis_error=0;
    for(UINT i=0;i<cases;++i){
        float points[floats]{},ref[33]{},directions[24]{};
        if(axes)DX(read(basis[i].Get(),directions,sizeof(directions)));
        UINT status[4]{};
        DX(read(worlds[i].Get(),points,sizeof(points)));
        DX(read(guards[i].Get(),status,sizeof(status)));
        float actual[12]{},nativeValue[]={42,-13,0,1};
        DX(read(outputs[i].Get(),actual,sizeof(actual)));
        CHECK(!std::memcmp(actual+4,nativeValue,16) && !std::memcmp(actual+8,nativeValue,16));
        if(i==2 || i==3 || i>=5){
            CHECK(!std::memcmp(actual,nativeValue,16));
            CHECK(status[0] && !status[1] && !status[2] && !status[3]);
            for(float value:points)CHECK(value==0);
            for(float value:directions)CHECK(value==0);
            if(i==5)CHECK(status[0]&256);
            if(i==6)CHECK(status[0]&512);
            continue;
        }
        CHECK(status[0]==0 && status[1]==i+1 && status[2]==1 && status[3]==3);
        CHECK(!std::memcmp(actual,points,16));
        DX(read(references[i].Get(),ref,step*3));
        for(UINT k=0;k<12;++k){
            auto original=ref[(k/4)*(step/4)+k%4];
            float diff=std::abs(points[k]-original);
            if(!(diff<2e-6f))std::fprintf(stderr,"i=%u k=%u world=%g actual=%g\n",i,k,points[k],original);
            CHECK(diff<2e-6f);
            if(diff>error)error=diff;
        }
        if(axes)for(unsigned v=0;v<3;++v){
            CHECK(directions[8*v+3]==0 && directions[8*v+7]==0);
            for(unsigned a=0;a<2;++a)for(unsigned k=0;k<3;++k){
                const auto value=directions[8*v+4*a+k],original=ref[11*v+4+3*a+k];
                const auto diff=std::abs(value-original);
                if(!(diff<2e-6f))std::fprintf(stderr,"frame=%u vertex=%u axis=%u k=%u world=%g actual=%g\n",i,v,a,k,value,original);
                CHECK(diff<2e-6f);
                if(diff>axis_error)axis_error=diff;
            }
        }
        CHECK(!std::memcmp(points+12,points,16) && !std::memcmp(points+16,points+8,16));
        CHECK(points[20+1]==-1 && points[20+3]==.125f);
        CHECK(points[32+7]==.25f+.375f*(i+1));
        CHECK(std::abs(points[1]-(-.5f+.125f+.25f+.125f*(i+1)))<2e-6f);
        for(UINT k=44;k<floats;++k)CHECK(points[k]==0);
    }
    immediate->ClearState();
    if(axes)std::printf("VS%u %s normal/tangent PASS xyz=54 w_zero=18 invalid_axes=2 max_error=%g\n",
        stage,deferred?"deferred":"immediate",axis_error);
    std::printf("VS%u %s same-list world/root/palette PASS references=3 invalid_neutral=2 max_error=%g\n",
        stage,deferred?"deferred":"immediate",error);
    return true;
}
extern "C" __declspec(dllexport) int verify(unsigned id,const void *code,size_t bytes,const char *hash){
    return run(id,code,bytes,hash,false) && (id==658||run(id,code,bytes,hash,true))?0:1;
}
