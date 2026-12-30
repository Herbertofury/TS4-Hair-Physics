// Detached WARP verification only. This never executes in the game add-on.
#include <d3d11.h>
#include <d3dcompiler.h>
#include <wrl/client.h>
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <cstdint>
#ifdef THP_TEST_RUST_ABI
#include "../../../include/hair/deform_abi.h"
#endif
using Microsoft::WRL::ComPtr;
#define VERIFY(x) do { if(!(x)){std::fprintf(stderr,"fixture failure at line %d\n",__LINE__);return __LINE__;} }while(0)
#define OK(x) VERIFY(SUCCEEDED(x))
extern "C" __declspec(dllexport) int verify_warp(const void *code,size_t bytes) {
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> context;
    D3D_FEATURE_LEVEL level{};
    OK(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&device,&level,&context));
    VERIFY(level>=D3D_FEATURE_LEVEL_11_0);
    ComPtr<ID3D11VertexShader> vs;
    OK(device->CreateVertexShader(code,bytes,nullptr,&vs));
    ComPtr<ID3DBlob> gs;
    OK(D3DReadFileToBlob(L"post_skin.cso",&gs));
    D3D11_INPUT_ELEMENT_DESC layout[]={
        {"POSITION",0,DXGI_FORMAT_R16G16B16A16_SNORM,0,0,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"NORMAL",0,DXGI_FORMAT_R8G8B8A8_UNORM,0,8,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"TEXCOORD",0,DXGI_FORMAT_R16G16_SNORM,0,12,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"TEXCOORD",1,DXGI_FORMAT_R16G16_SNORM,0,16,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"COLOR",1,DXGI_FORMAT_R8G8B8A8_UNORM,0,20,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"BLENDINDICES",0,DXGI_FORMAT_R8G8B8A8_UINT,0,24,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"BLENDWEIGHT",0,DXGI_FORMAT_R8G8B8A8_UNORM,0,28,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"TANGENT",0,DXGI_FORMAT_R8G8B8A8_UNORM,0,32,D3D11_INPUT_PER_VERTEX_DATA,0}
    };
    ComPtr<ID3D11InputLayout> ia;
    OK(device->CreateInputLayout(layout,8,code,bytes,&ia));
    D3D11_SO_DECLARATION_ENTRY fields[]={
        {0,"TEXCOORD",0,0,3,0},{0,"TEXCOORD",1,0,3,0},{0,"TEXCOORD",2,0,4,0},
        {0,"TEXCOORD",3,0,4,0},{0,"TEXCOORD",6,0,4,0},{0,"TEXCOORD",7,0,4,0},
        {0,"COLOR",0,0,4,0},{0,"SV_POSITION",0,0,4,0}
    };
    ComPtr<ID3D11GeometryShader> pass,deform;
    const UINT stride=120;
    OK(device->CreateGeometryShaderWithStreamOutput(code,bytes,fields,8,&stride,1,D3D11_SO_NO_RASTERIZED_STREAM,nullptr,&pass));
    OK(device->CreateGeometryShaderWithStreamOutput(gs->GetBufferPointer(),gs->GetBufferSize(),fields,8,&stride,1,D3D11_SO_NO_RASTERIZED_STREAM,nullptr,&deform));
    auto make=[&](UINT n,UINT bind,const void *data,ComPtr<ID3D11Buffer> &b){
        D3D11_BUFFER_DESC desc{};
        desc.ByteWidth=n;
        desc.Usage=bind?D3D11_USAGE_DEFAULT:D3D11_USAGE_STAGING;
        desc.BindFlags=bind;
        desc.CPUAccessFlags=bind?0:D3D11_CPU_ACCESS_READ;
        D3D11_SUBRESOURCE_DATA sub{data,0,0};
        return device->CreateBuffer(&desc,data?&sub:nullptr,&b);
    };
    struct Vertex {int16_t pos[4]; uint32_t normal; int16_t uv[4]; uint32_t color,joints,weights,tangent;};
    static_assert(sizeof(Vertex)==36);
    Vertex vertices[4]{};
    for(unsigned i=0;i<4;++i) {
        auto &v=vertices[i];
        v.pos[0]=(i&1)?4096:-4096;v.pos[1]=(i&2)?4096:-4096;
        v.normal=0x00ff8080;v.uv[0]=int16_t(i*4096);v.uv[2]=-8192;
        v.color=0xff000000;v.joints=0x00000100;v.weights=0x000055aa;v.tangent=0x808080ff;
    }
    const UINT triangles[]={0,1,2,2,1,3};
    ComPtr<ID3D11Buffer> vb,ib,so,read,corners,delta;
    OK(make(sizeof(vertices),D3D11_BIND_VERTEX_BUFFER,vertices,vb));
    OK(make(sizeof(triangles),D3D11_BIND_INDEX_BUFFER,triangles,ib));
    OK(make(sizeof(triangles),D3D11_BIND_SHADER_RESOURCE,triangles,corners));
    OK(make(stride*6,D3D11_BIND_STREAM_OUTPUT,nullptr,so));
    OK(make(stride*6,0,nullptr,read));
    float change[4][12]{};
    OK(make(sizeof(change),D3D11_BIND_SHADER_RESOURCE,change,delta));
    D3D11_SHADER_RESOURCE_VIEW_DESC desc{};
    desc.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;
    desc.Format=DXGI_FORMAT_R32_UINT;desc.Buffer.NumElements=6;
    ComPtr<ID3D11ShaderResourceView> ids,deltas;
    OK(device->CreateShaderResourceView(corners.Get(),&desc,&ids));
    desc.Format=DXGI_FORMAT_R32G32B32A32_FLOAT;desc.Buffer.NumElements=12;
    OK(device->CreateShaderResourceView(delta.Get(),&desc,&deltas));
    ID3D11ShaderResourceView *resources[]={ids.Get(),deltas.Get()};
    context->GSSetShaderResources(0,2,resources);
    UINT offset=0,vertex_stride=36;
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    context->IASetInputLayout(ia.Get());
    context->IASetVertexBuffers(0,1,vb.GetAddressOf(),&vertex_stride,&offset);
    context->IASetIndexBuffer(ib.Get(),DXGI_FORMAT_R32_UINT,0);
    context->VSSetShader(vs.Get(),nullptr,0);
    float cb0[756]{},cb1[]={32767,1,1,32767},cb2[72]{},cb5[52]{};
    for(int i=0;i<4;++i) cb0[5*i]=cb0[16+5*i]=cb2[4+5*i]=1;
    for(int i=0;i<3;++i) cb0[32+5*i]=cb0[44+5*i]=1;
    cb0[44+3]=0.375f; // nontrivial joint contribution
    cb0[754]=cb0[755]=1;
    cb2[2]=5;cb2[3]=1;
    ComPtr<ID3D11Buffer> a,b,c,h;
    OK(make(sizeof(cb0),D3D11_BIND_CONSTANT_BUFFER,cb0,a));
    OK(make(sizeof(cb1),D3D11_BIND_CONSTANT_BUFFER,cb1,b));
    OK(make(sizeof(cb2),D3D11_BIND_CONSTANT_BUFFER,cb2,c));
    OK(make(sizeof(cb5),D3D11_BIND_CONSTANT_BUFFER,cb5,h));
    ID3D11Buffer *constants[]={a.Get(),b.Get(),c.Get(),nullptr,nullptr,h.Get()};
    context->VSSetConstantBuffers(0,6,constants);
    context->GSSetConstantBuffers(2,1,c.GetAddressOf());
    using Capture=std::array<std::array<float,30>,6>;
    auto run=[&](ID3D11GeometryShader *shader,Capture &out){
        context->GSSetShader(shader,nullptr,0);
        context->SOSetTargets(1,so.GetAddressOf(),&offset);
        context->DrawIndexed(6,0,0);
        context->SOSetTargets(0,nullptr,nullptr);
        context->CopyResource(read.Get(),so.Get());
        D3D11_MAPPED_SUBRESOURCE mapped{};
        auto hr=context->Map(read.Get(),0,D3D11_MAP_READ,0,&mapped);
        if(SUCCEEDED(hr)){std::memcpy(out.data(),mapped.pData,sizeof(out));context->Unmap(read.Get(),0);}
        return hr;
    };
    Capture direct{},off{},on{};
    OK(run(pass.Get(),direct));
    OK(run(deform.Get(),off));
    VERIFY(!std::memcmp(&direct,&off,sizeof(off)));
#ifdef THP_TEST_RUST_ABI
    // Synthetic fixture keys and proof bits exist only in this detached test.
    // Check stale-pose and missing-contact guards before the valid transaction.
    thp_deform_vec3_v1 root[4]{},solved[4]{},out[4]{};
    thp_binding_v1 binding[4]{};
    for(unsigned i=0;i<4;++i) {
        const auto &v=off[i==3?5:i];
        root[i]=solved[i]={v[26],v[27],v[28]};
        binding[i]={i,i,0.0f,i<2?0.0f:1.0f,i<2?1u:0u};
    }
    solved[2].x+=0.125f;
    solved[3].y-=0.25f;
    const uint32_t pins[]={0,1};
    auto plan=thp_deform_plan_create_v2(binding,4,pins,2,0.3f);
    VERIFY(plan!=0);
    thp_pose_key_v1 key{1,2,3,4,5,6,7,8,9,10,11,0};
    auto stale=key; ++stale.pose_generation;
    auto apply=[&](thp_pose_key_v1 source,unsigned contact){
        return thp_deform_apply_v1(plan,key,source,31,contact,root,4,root,solved,4,out,4);
    };
    VERIFY(apply(stale,1)==2 && apply(key,0)==4 && apply(key,1)==0);
    VERIFY(thp_deform_plan_release_v1(plan)==1);
    for(unsigned i=0;i<4;++i) {
        change[i][0]=out[i].x-root[i].x;
        change[i][1]=out[i].y-root[i].y;
        change[i][2]=out[i].z-root[i].z;
    }
    VERIFY(change[2][0]==0.125f && change[3][1]==-0.25f);
    std::puts("Rust V2 roots, stale pose, missing contact and displacement to GS PASS");
#else
    change[2][0]=0.125f;
    change[3][1]=-0.25f;
#endif
    context->UpdateSubresource(delta.Get(),0,nullptr,change,0,0);
    OK(run(deform.Get(),on));
    for(unsigned i=0;i<6;++i){
        const unsigned k=triangles[i];
        VERIFY(std::abs(off[i][26]-((k&1?0.5f:-0.5f)+0.125f))<1e-5f);
        VERIFY(std::abs(off[i][10]+off[i][26])<1e-5f);
        for(unsigned j=0;j<30;++j) {
            float expected=off[i][j];
            if(j>=26 && j<29) expected+=change[k][j-26];
            if(j>=10 && j<13) expected-=change[k][j-10];
            VERIFY(std::isfinite(expected) && std::abs(expected-on[i][j])<1e-6f);
        }
    }
    context->ClearState();
    std::puts("WARP: direct=zero (720 bytes), 6 corners x 30 components, two-joint, shared vertex and post-skin delta PASS");
    return 0;
}
