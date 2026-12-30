// This fixture uses detached WARP only. Staging and readback are test-only.
#include "contract.hpp"
#include <d3d11.h>
#include <d3dcompiler.h>
#include <wrl/client.h>
#include <array>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>
using Microsoft::WRL::ComPtr;
using namespace ts4hp::cas;
#define CHECK(x) do {if(!(x)){std::fprintf(stderr,"fixture failed line %d: %s\n",__LINE__,#x);return __LINE__;}} while(false)
#define DX(x) CHECK(SUCCEEDED(x))

struct Vertex {
    int16_t pos[4]; uint8_t normal[4]; int16_t uv[4];
    uint8_t joints[4],weights[4],tangent[4],color[4];
};
struct Morph { int16_t pos[4]; uint8_t normal[4],color[4]; };
static_assert(sizeof(Vertex)==36 && sizeof(Morph)==16);
using Buffer=ComPtr<ID3D11Buffer>;
using Matrix=std::array<float,16>;
extern "C" __declspec(dllexport) int verify(unsigned id,const void *code,size_t bytes,const char *hash) {
    CHECK(ts4hp::observed_stage(bytes,hash)==id);
    const bool shadow=id==900||id==931,scaled=id==658;
    const bool visible=!shadow&&!scaled, tangent=id==933||id==992;
    const Matrix world={0,-1,0,2,1,0,0,3,0,0,1,4,0,0,0,1};
    const Matrix inverse={0,1,0,-3,-1,0,0,2,0,0,1,-4,0,0,0,1};
    const Matrix project={2,0,0,1,0,3,0,-1,0,0,0.5f,0,0.25f,0,0.5f,1};
    const Matrix light={1,0.25f,0,1,-0.5f,1,0,2,0,0,0.5f,0,0,0.25f,0,1};
    float cb0[768]{},cb1[]={32767,1,1,32767},cb2[72]{},cb4[52]{},cb5[52]{};
    std::memcpy(cb0,scaled?project.data():world.data(),64);
    if(scaled)cb0[16]=1.25f;
    if(visible)for(unsigned r=0;r<4;++r)for(unsigned c=0;c<4;++c)
        for(unsigned k=0;k<4;++k)cb0[16+4*r+c]+=project[4*r+k]*world[4*k+c];
    unsigned palette=scaled?20:shadow?16:32;
    for(unsigned i=0;i<3;++i)cb0[palette+5*i]=cb0[palette+12+5*i]=1;
    cb0[palette+15]=0.375f;
    if(visible)for(unsigned i=752;i<760;++i)cb0[i]=0.125f*float(i-751);
    cb2[2]=5;cb2[3]=1;
    std::memcpy(cb2+4,project.data(),64);cb2[36]=0.5f;cb2[37]=0.25f;cb2[38]=1;
    std::memcpy(cb4+32,light.data(),64);
    cb5[32]=0.5f;cb5[33]=0.125f;cb5[34]=0.75f;cb5[48]=0.25f;cb5[49]=0.5f;
    Constants qualified{{cb0,768},{cb2,72},{cb4,52},{cb5,52},
                        {world.data(),16},{inverse.data(),16},41,41};
    CHECK(qualify(bytes,hash,qualified)==id);
    CHECK(!qualify(bytes+1,hash,qualified));
    auto bad=qualified; bad.pose_token=0;
    CHECK(!qualify(bytes,hash,bad));
    bad=qualified;
    if(scaled)bad.matched_token=42;
    else bad.light.count=31;
    CHECK(!qualify(bytes,hash,bad));
    if(scaled){bad=qualified;bad.inverse={world.data(),16};CHECK(!qualify(bytes,hash,bad));}
    if(visible){
        cb2[4]+=0.5f;CHECK(!qualify(bytes,hash,qualified));cb2[4]-=0.5f;
        bad=qualified;bad.sky={};CHECK(!qualify(bytes,hash,bad));
    }
    ComPtr<ID3D11Device> d;
    ComPtr<ID3D11DeviceContext> ctx;
    D3D_FEATURE_LEVEL level{};
    DX(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&d,&level,&ctx));
    CHECK(level>=D3D_FEATURE_LEVEL_11_0);
    ComPtr<ID3D11VertexShader> vs;
    DX(d->CreateVertexShader(code,bytes,nullptr,&vs));
    ComPtr<ID3DBlob> gs;
    auto path=L"cas_"+std::to_wstring(id)+L".cso";
    DX(D3DReadFileToBlob(path.c_str(),&gs));
    const D3D11_INPUT_ELEMENT_DESC ia[]={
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
    DX(d->CreateInputLayout(ia,11,code,bytes,&layout));
    std::vector<D3D11_SO_DECLARATION_ENTRY> fields;
    UINT stride=0;
    auto append=[&](const char *semantic,UINT index,BYTE count){
        fields.push_back({0,semantic,index,0,count,0});
        stride+=4u*count;
    };
    if(visible){
        for(UINT i=0;i<=4;++i)append("TEXCOORD",i,i<2?3:4);
        if(id!=902)append("TEXCOORD",6,4);
        if(tangent)append("TEXCOORD",7,4);
        append("COLOR",0,4);
    }else if(scaled){append("TEXCOORD",0,2);append("TEXCOORD",1,4);}
    append("SV_POSITION",0,4);
    auto stream=[&](const void *shader,size_t len,ComPtr<ID3D11GeometryShader> &out){
        return d->CreateGeometryShaderWithStreamOutput(shader,len,fields.data(),UINT(fields.size()),
            &stride,1,D3D11_SO_NO_RASTERIZED_STREAM,nullptr,&out);
    };
    ComPtr<ID3D11GeometryShader> direct,replacement;
    DX(stream(code,bytes,direct));
    DX(stream(gs->GetBufferPointer(),gs->GetBufferSize(),replacement));
    auto make=[&](UINT n,UINT bind,const void *data,Buffer &out){
        D3D11_BUFFER_DESC desc{};
        desc.ByteWidth=n;desc.Usage=bind?D3D11_USAGE_DEFAULT:D3D11_USAGE_STAGING;
        desc.BindFlags=bind;desc.CPUAccessFlags=bind?0:D3D11_CPU_ACCESS_READ;
        D3D11_SUBRESOURCE_DATA sub{data,0,0};
        return d->CreateBuffer(&desc,data?&sub:nullptr,&out);
    };
    Vertex base[4]{},moved[4]{};
    Morph morph[4]{},movedMorph[4]{};
    float delta[4][12]{};
    for(unsigned i=0;i<4;++i) {
        auto &v=base[i];
        v.pos[0]=(i&1)?4096:-4096;
        v.pos[1]=(i&2)?4096:-4096;
        v.normal[0]=255;v.normal[1]=127;v.normal[2]=127;
        v.tangent[0]=128;v.tangent[1]=255;v.tangent[2]=v.tangent[3]=128;
        v.uv[0]=int16_t(i*4096);v.uv[2]=-8192;
        v.joints[1]=1;v.weights[0]=170;v.weights[1]=85;
        v.color[1]=231;v.color[2]=123;v.color[3]=177;
        auto &m=morph[i];
        m.pos[0]=1024;m.pos[1]=-2048;m.pos[2]=512;
        m.normal[0]=m.normal[1]=m.normal[2]=128;
        m.color[0]=255;m.color[3]=128;
        moved[i]=v;
        movedMorph[i]=m;
        if(i==0)continue; // pinned vertex
        // Independent second VS invocation with displaced source coordinates.
        // World rotation maps local +X to +Y and local +Y to -X.
        // Move POSITION1. VS658 also uses base POSITION0.x as an authored
        // TEXCOORD1.y, which a post-skin correction must leave unchanged.
        movedMorph[i].pos[0]+=int16_t(i*256);
        movedMorph[i].pos[1]-=512;
        movedMorph[i].pos[2]+=1024;
        delta[i][0]=0.0625f;delta[i][1]=float(i)/32;delta[i][2]=0.125f;
        moved[i].normal[0]=127;moved[i].normal[1]=255;
        delta[i][4]=-1;delta[i][5]=-1;
        moved[i].tangent[1]=128;moved[i].tangent[2]=255;
        delta[i][8]=1;delta[i][10]=1;
    }
    const UINT indices[]={0,1,2,2,1,3};
    Buffer vb,referenceVB,vb1,referenceVB1,ib,so,read,corner,changes;
    DX(make(sizeof(base),D3D11_BIND_VERTEX_BUFFER,base,vb));
    DX(make(sizeof(moved),D3D11_BIND_VERTEX_BUFFER,moved,referenceVB));
    DX(make(sizeof(morph),D3D11_BIND_VERTEX_BUFFER,morph,vb1));
    DX(make(sizeof(movedMorph),D3D11_BIND_VERTEX_BUFFER,movedMorph,referenceVB1));
    DX(make(sizeof(indices),D3D11_BIND_INDEX_BUFFER,indices,ib));
    DX(make(stride*6,D3D11_BIND_STREAM_OUTPUT,nullptr,so));
    DX(make(stride*6,0,nullptr,read));
    DX(make(sizeof(indices),D3D11_BIND_SHADER_RESOURCE,indices,corner));
    const float zero[4][12]{};
    DX(make(sizeof(zero),D3D11_BIND_SHADER_RESOURCE,zero,changes));
    D3D11_SHADER_RESOURCE_VIEW_DESC desc{};
    desc.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;
    desc.Format=DXGI_FORMAT_R32_UINT;desc.Buffer.NumElements=6;
    ComPtr<ID3D11ShaderResourceView> ids,deltas;
    DX(d->CreateShaderResourceView(corner.Get(),&desc,&ids));
    desc.Format=DXGI_FORMAT_R32G32B32A32_FLOAT;desc.Buffer.NumElements=12;
    DX(d->CreateShaderResourceView(changes.Get(),&desc,&deltas));
    ID3D11ShaderResourceView *resources[]={ids.Get(),deltas.Get()};
    ctx->GSSetShaderResources(0,2,resources);
    Buffer cb[6];
    DX(make(sizeof(cb0),4,cb0,cb[0]));
    DX(make(sizeof(cb1),4,cb1,cb[1]));
    DX(make(sizeof(cb2),4,cb2,cb[2]));
    DX(make(sizeof(inverse),4,inverse.data(),cb[3]));
    DX(make(sizeof(cb4),4,cb4,cb[4]));
    DX(make(sizeof(cb5),4,cb5,cb[5]));
    ID3D11Buffer *constants[]={cb[0].Get(),cb[1].Get(),cb[2].Get(),cb[3].Get(),cb[4].Get(),cb[5].Get()};
    ctx->VSSetConstantBuffers(0,6,constants);
    ctx->GSSetConstantBuffers(0,6,constants);
    ctx->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ctx->IASetInputLayout(layout.Get());
    ctx->IASetIndexBuffer(ib.Get(),DXGI_FORMAT_R32_UINT,0);
    ctx->VSSetShader(vs.Get(),nullptr,0);
    // Poison every destination before each draw. A missing or partial GS
    // submission cannot pass by reusing output from the reference draw.
    const std::vector<uint32_t> poison(stride*6/4,0x7fc00000u);
    auto run=[&](ID3D11GeometryShader *shader,ID3D11Buffer *verts,std::vector<float> &result){
        UINT strides[]={36,16},offs[]={0,0};
        ID3D11Buffer *inputs[]={verts,verts==referenceVB.Get()?referenceVB1.Get():vb1.Get()};
        ctx->IASetVertexBuffers(0,2,inputs,strides,offs);
        ctx->GSSetShader(shader,nullptr,0);
        ctx->UpdateSubresource(so.Get(),0,nullptr,poison.data(),0,0);
        ctx->SOSetTargets(1,so.GetAddressOf(),offs);
        ctx->DrawIndexed(6,0,0);
        ctx->SOSetTargets(0,nullptr,nullptr);
        ctx->CopyResource(read.Get(),so.Get());
        D3D11_MAPPED_SUBRESOURCE mapped{};
        auto hr=ctx->Map(read.Get(),0,D3D11_MAP_READ,0,&mapped);
        if(SUCCEEDED(hr)){
            result.resize(stride*6/4);
            std::memcpy(result.data(),mapped.pData,stride*6);
            ctx->Unmap(read.Get(),0);
        }
        return hr;
    };
    std::vector<float> native,off,on,expected;
    DX(run(direct.Get(),vb.Get(),native));
    DX(run(replacement.Get(),vb.Get(),off));
    CHECK(!std::memcmp(native.data(),off.data(),stride*6));
    DX(run(direct.Get(),referenceVB.Get(),expected));
    ctx->UpdateSubresource(changes.Get(),0,nullptr,delta,0,0);
    DX(run(replacement.Get(),vb.Get(),on));
    float peak=0;
    unsigned changed=0;
    CHECK(!std::memcmp(native.data(),on.data(),stride));
    for(size_t i=0;i<on.size();++i) {
        CHECK(std::isfinite(on[i]) && std::isfinite(expected[i]) && std::isfinite(native[i]));
        const float error=std::abs(on[i]-expected[i]);
        if(error>2e-6f){
            std::fprintf(stderr,"VS%u component %zu expected %.9g got %.9g\n",id,i,expected[i],on[i]);
            return __LINE__;
        }
        if(native[i]!=expected[i])++changed;
        const size_t component=i%(stride/4);
        // UVs, authored tags, eye.w, material data, fog RGB and tangent.w
        // remain bit-identical even when the other fields move.
        const bool preserved=scaled?component<6:visible&&(
            (component>=3 && component<10) || component==13 ||
            (id!=902 && component>=18 && component<22) ||
            (tangent && component==25) ||
            (component>=stride/4-8 && component<stride/4-5));
        if(preserved)CHECK(!std::memcmp(&on[i],&native[i],sizeof(float)));
        peak=std::max(peak,error);
    }
    CHECK(changed>=15);
    std::printf("VS%u zero_exact=%u bytes changed=%u compared=%zu max_error=%.9g\n",
                id,stride*6,changed,on.size(),peak);
    ctx->ClearState();
    return 0;
}
