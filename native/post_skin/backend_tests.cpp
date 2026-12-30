// Detached WARP device tests only. Resource readback and queries never ship
// in the draw backend. Exercise deferred restoration using subsequent commands.
#include "dx11_backend.hpp"
#include <d3dcompiler.h>
#include <cmath>
#include <cstdio>
#include <limits>
#include <initializer_list>
#include <cstring>
using namespace ts4hp::dx11;
#define CHECK(x) do { if(!(x)) {std::fprintf(stderr,"failure %d: %s\n",__LINE__,#x);return false;} } while(false)
#define OK(x) CHECK(SUCCEEDED(x))

constexpr char fixture[]=R"hlsl(
struct V {
 float3 n:TEXCOORD0; float3 uv:TEXCOORD1; float4 t:TEXCOORD2; float4 eye:TEXCOORD3;
 float4 nm:TEXCOORD6; float4 tangent:TEXCOORD7; float4 color:COLOR0; float4 clip:SV_Position;
};
V vs(float4 p:POSITION, uint instance:SV_InstanceID) {
 V v;
 v.n=float3(0,0,1); v.uv=float3(0.5,0.25,1); v.t=0;
 v.eye=float4(2,0,0,0); v.nm=1; v.tangent=float4(1,0,0,-1);
 v.color=float4(0,instance,0,1);v.clip=p;return v;
}
V worldVS(float4 p:POSITION, uint instance:SV_InstanceID) {
 V v=vs(p,instance);
 v.clip=float4(32*p.x+20*p.y-.4,8*p.z+.8,.5,1);
 v.n=float3(1,0,0); v.eye=float4(-p.xyz,0);v.tangent=float4(0,0,1,-1);
 return v;
}
float4 ps(V v):SV_Target {return float4(v.eye.x,v.color.y,v.n.y,v.tangent.z);}
Buffer<float> a:register(t0);Buffer<float> b:register(t1);
cbuffer prior:register(b2){float4 marker;};
[maxvertexcount(3)] void checkGS(triangle V input[3],inout TriangleStream<V> outputStream){
 [unroll]for(uint i=0;i<3;++i){
  V v=input[i];v.eye.x=a[0];v.color.y=b[0];v.n.y=marker.x;v.tangent.z=1;
  v.clip.y+=0.625;outputStream.Append(v);
 }
}
)hlsl";

bool shader(const char *entry,const char *profile,ComPtr<ID3DBlob> &out){
    ComPtr<ID3DBlob> errors;
    auto hr=D3DCompile(fixture,sizeof(fixture)-1,nullptr,nullptr,nullptr,entry,profile,
        D3DCOMPILE_ENABLE_STRICTNESS|D3DCOMPILE_WARNINGS_ARE_ERRORS,0,&out,&errors);
    if(errors) std::fprintf(stderr,"%s",static_cast<char *>(errors->GetBufferPointer()));
    return SUCCEEDED(hr);
}
using Bridge=uint32_t(*)(void *,decltype(&thp_dx11_upload_v1),decltype(&thp_dx11_issue_v1),u64,u64,u64);
bool run(bool deferred,bool instanced,Bridge bridge=nullptr,const float *points=nullptr,const u32 *map=nullptr){
    ComPtr<ID3D11Device> dev;
    ComPtr<ID3D11DeviceContext> immediate,ctx;
    D3D_FEATURE_LEVEL level{};
    OK(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&dev,&level,&immediate));
    if(deferred){OK(dev->CreateDeferredContext(0,&ctx));}
    else ctx=immediate;
    ComPtr<ID3DBlob> vs_blob,ps_blob,gs_blob;
    CHECK(shader(bridge?"worldVS":"vs","vs_5_0",vs_blob));
    CHECK(shader("ps","ps_5_0",ps_blob));
    CHECK(shader("checkGS","gs_5_0",gs_blob));
    ComPtr<ID3D11VertexShader> vs;
    ComPtr<ID3D11PixelShader> ps;
    ComPtr<ID3D11GeometryShader> marker;
    ComPtr<ID3D11InputLayout> ia;
    OK(dev->CreateVertexShader(vs_blob->GetBufferPointer(),vs_blob->GetBufferSize(),nullptr,&vs));
    OK(dev->CreatePixelShader(ps_blob->GetBufferPointer(),ps_blob->GetBufferSize(),nullptr,&ps));
    OK(dev->CreateGeometryShader(gs_blob->GetBufferPointer(),gs_blob->GetBufferSize(),nullptr,&marker));
    D3D11_INPUT_ELEMENT_DESC element{"POSITION",0,DXGI_FORMAT_R32G32B32A32_FLOAT,0,0,D3D11_INPUT_PER_VERTEX_DATA,0};
    OK(dev->CreateInputLayout(&element,1,vs_blob->GetBufferPointer(),vs_blob->GetBufferSize(),&ia));
    auto buffer=[&](const void *data,UINT bytes,UINT bind,ComPtr<ID3D11Buffer> &buf) {
        D3D11_BUFFER_DESC desc{};desc.ByteWidth=bytes;desc.BindFlags=bind;desc.Usage=D3D11_USAGE_IMMUTABLE;
        D3D11_SUBRESOURCE_DATA src{data,0,0};
        return dev->CreateBuffer(&desc,&src,&buf);
    };
    float vertices[5][9]={{},{},{-.8f,-.25f,.5f,1},{-.2f,-.25f,.5f,1},{-.5f,.25f,.5f,1}};
    uint16_t indices[]={0,0,0,0,0,1,2};
    float render[72]{};for(int i=0;i<4;++i)render[4+5*i]=1;
    if(bridge){
        CHECK(points && map);
        for(unsigned i=0;i<4;++i){
            std::memcpy(vertices[i+1],points+3*i,12);
            vertices[i+1][3]=1;
        }
        for(unsigned i=0;i<6;++i){
            CHECK(map[i]<4);
            indices[i+1]=static_cast<uint16_t>(map[i]);
        }
        const float projection[]={32,20,0,-.4f,0,0,8,.8f,0,0,0,.5f,0,0,0,1};
        std::memcpy(render+4,projection,sizeof(projection));
    }
    const float old[4]={.375f,.625f,0,0};
    ComPtr<ID3D11Buffer> vb,ib,cb,prior;
    OK(buffer(vertices,sizeof(vertices),D3D11_BIND_VERTEX_BUFFER,vb));
    OK(buffer(indices,sizeof(indices),D3D11_BIND_INDEX_BUFFER,ib));
    OK(buffer(render,sizeof(render),D3D11_BIND_CONSTANT_BUFFER,cb));
    OK(buffer(old,sizeof(old),D3D11_BIND_CONSTANT_BUFFER,prior));
    ComPtr<ID3D11ShaderResourceView> before[2];
    for(unsigned i=0;i<2;++i){
        float value=.125f*(i+1);
        ComPtr<ID3D11Buffer> b;
        OK(buffer(&value,sizeof(value),D3D11_BIND_SHADER_RESOURCE,b));
        D3D11_SHADER_RESOURCE_VIEW_DESC desc{};
        desc.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;desc.Format=DXGI_FORMAT_R32_FLOAT;
        desc.Buffer.NumElements=1;
        OK(dev->CreateShaderResourceView(b.Get(),&desc,&before[i]));
    }
    ComPtr<ID3D11Texture2D> rt,read;
    D3D11_TEXTURE2D_DESC tex{};
    tex.Width=64;tex.Height=64;tex.MipLevels=tex.ArraySize=tex.SampleDesc.Count=1;
    tex.BindFlags=D3D11_BIND_RENDER_TARGET;tex.Format=DXGI_FORMAT_R32G32B32A32_FLOAT;
    OK(dev->CreateTexture2D(&tex,nullptr,&rt));
    tex.Usage=D3D11_USAGE_STAGING;tex.BindFlags=0;tex.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    OK(dev->CreateTexture2D(&tex,nullptr,&read));
    ComPtr<ID3D11RenderTargetView> view;
    OK(dev->CreateRenderTargetView(rt.Get(),nullptr,&view));
    D3D11_RASTERIZER_DESC raster{};
    raster.FillMode=D3D11_FILL_SOLID;raster.CullMode=D3D11_CULL_NONE;raster.DepthClipEnable=TRUE;
    ComPtr<ID3D11RasterizerState> rs;OK(dev->CreateRasterizerState(&raster,&rs));
    D3D11_VIEWPORT viewport{0,0,64,64,0,1};
    ctx->RSSetViewports(1,&viewport);ctx->RSSetState(rs.Get());
    ctx->OMSetRenderTargets(1,view.GetAddressOf(),nullptr);
    const float clear[4]{};ctx->ClearRenderTargetView(view.Get(),clear);
    UINT stride=36,offset=36;
    ctx->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ctx->IASetInputLayout(ia.Get());
    ctx->IASetVertexBuffers(0,1,vb.GetAddressOf(),&stride,&offset);
    ctx->IASetIndexBuffer(ib.Get(),DXGI_FORMAT_R16_UINT,2);
    ctx->VSSetShader(vs.Get(),nullptr,0);
    ctx->PSSetShader(ps.Get(),nullptr,0);
    ctx->VSSetConstantBuffers(2,1,cb.GetAddressOf());
    ctx->GSSetConstantBuffers(2,1,prior.GetAddressOf());
    ID3D11ShaderResourceView *old_views[]={before[0].Get(),before[1].Get()};
    ctx->GSSetShaderResources(0,2,old_views);
    Recording r{};
    const UINT start=instanced?7:0;
    r.context=ctx.Get();
    r.mesh={vb.Get(),ib.Get(),ia.Get(),vs.Get(),ps.Get(),DXGI_FORMAT_R16_UINT,36,2,4,1,2,3,4,
            {3,1,3,1,start,instanced}};
    // Legacy synthetic-control ABI. Installed CAS cases below instead use
    // the exact game bytecode and the independent External CAS reader.
    std::memcpy(r.mesh.vs_hash.data(),ts4hp::vs924,65);
    r.mesh.vs_bytes=3268;r.mesh.shader_generation=5;r.mesh.pass_generation=4;
    r.vs_cb2=cb.Get();r.gs_srv[0]=old_views[0];r.gs_srv[1]=old_views[1];r.gs_cb2=prior.Get();
    r.topology=D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;r.stride=stride;
    r.serial=11;r.context_generation=12;r.draw_token=13;r.complete=r.whole_constants=r.no_stream_output=true;
    if(bridge){
        r.context_generation=3;
        r.mesh.range={6,1,0,0,0,false};
        r.mesh.vertex_generation=r.mesh.index_generation=1;
        r.mesh.topology_generation=6;r.mesh.device_generation=7;
        Lane lane(ctx.Get(),r.context_generation);
        Stream stream(lane);
        CHECK(stream.prepare(dev.Get(),r.mesh,map,6));
        Ticket ticket(stream,r,r.draw_token);
        ComPtr<ID3D11Query> counter;
        D3D11_QUERY_DESC query{D3D11_QUERY_PIPELINE_STATISTICS,0};
        OK(dev->CreateQuery(&query,&counter));
        immediate->Begin(counter.Get());
        CHECK(bridge(&ticket,thp_dx11_upload_v1,thp_dx11_issue_v1,
            reinterpret_cast<u64>(vb.Get()),reinterpret_cast<u64>(ib.Get()),reinterpret_cast<u64>(vs.Get()))==1);
        if(deferred){
            ComPtr<ID3D11CommandList> list;
            OK(ctx->FinishCommandList(FALSE,&list));
            immediate->ExecuteCommandList(list.Get(),FALSE);
        }
        immediate->End(counter.Get());
        immediate->CopyResource(read.Get(),rt.Get());
        D3D11_MAPPED_SUBRESOURCE pixels{};
        OK(immediate->Map(read.Get(),0,D3D11_MAP_READ,0,&pixels));
        unsigned moved=0,shaded=0;
        for(unsigned y=0;y<64;++y){
            const auto *values=reinterpret_cast<const float *>(static_cast<const uint8_t *>(pixels.pData)+pixels.RowPitch*y);
            for(unsigned x=0;x<64;++x) {
                moved+=values[4*x]<-1e-6f;
                shaded+=std::abs(values[4*x+2])>1e-6f;
            }
        }
        immediate->Unmap(read.Get(),0);
        D3D11_QUERY_DATA_PIPELINE_STATISTICS stats{};
        HRESULT status=S_FALSE;
        for(unsigned i=0;i<1000 && status==S_FALSE;++i)
            status=immediate->GetData(counter.Get(),&stats,sizeof(stats),0);
        std::printf("Rust hand contact -> Packet::issue -> DX11 %s: IA=%llu GS=%llu moved=%u reoriented=%u\n",
            deferred?"deferred":"immediate",stats.IAPrimitives,stats.GSInvocations,moved,shaded);
        CHECK(status==S_OK && stats.IAPrimitives==2 && stats.GSInvocations==2 && stats.GSPrimitives==2 && moved && shaded);
        immediate->ClearState();
        return true;
    }
    const u32 corners[]={1,2,3},invalid[]={1,2,4};
    Lane lane(ctx.Get(),r.context_generation);
    Stream stream(lane);
    CHECK(!stream.prepare(dev.Get(),r.mesh,invalid,3));
    CHECK(!stream.prepare(dev.Get(),r.mesh,corners,2));
    auto bad=r.mesh;bad.range.first=4;
    CHECK(!stream.prepare(dev.Get(),bad,corners,3));
    bad=r.mesh;bad.range.instances=2;
    CHECK(!stream.prepare(dev.Get(),bad,corners,3));
    CHECK(stream.prepare(dev.Get(),r.mesh,corners,3));
    ComPtr<ID3D11Query> q;
    D3D11_QUERY_DESC query{D3D11_QUERY_PIPELINE_STATISTICS,0};OK(dev->CreateQuery(&query,&q));
    immediate->Begin(q.Get());
    float deltas[4][12]{};
    for(int k=1;k<4;++k){deltas[k][0]=1;deltas[k][5]=.25f;deltas[k][10]=.75f;}
    auto reject=[&](Recording copy){
        Ticket ticket(stream,copy,13);
        return !thp_dx11_upload_v1(&ticket,13,&deltas[0][0],4);
    };
    auto invalid_state=r;invalid_state.invalidate();CHECK(reject(invalid_state));
    invalid_state=r;invalid_state.whole_constants=false;CHECK(reject(invalid_state));
    invalid_state=r;invalid_state.gs=marker.Get();CHECK(reject(invalid_state));
    invalid_state=r;invalid_state.mesh.vertex_generation++;CHECK(reject(invalid_state));
    invalid_state=r;invalid_state.context_generation++;CHECK(reject(invalid_state));
    invalid_state=r;invalid_state.stride=32;CHECK(reject(invalid_state));
    invalid_state=r;invalid_state.no_stream_output=false;CHECK(reject(invalid_state));
    CHECK(!thp_dx11_upload_v1(nullptr,13,&deltas[0][0],4));
    {
        r.draw_token=12;
        Ticket failed(stream,r,12);
        auto upload=[&](){return thp_dx11_upload_v1(&failed,12,&deltas[0][0],4);};
        CHECK(!thp_dx11_upload_v1(&failed,11,&deltas[0][0],4));
        CHECK(!thp_dx11_upload_v1(&failed,12,&deltas[0][0],3));
        deltas[2][11]=1;CHECK(!upload());deltas[2][11]=0;
        deltas[0][0]=std::numeric_limits<float>::infinity();CHECK(!upload());deltas[0][0]=0;
        const auto token=upload();CHECK(token);
        ++r.serial;
        CHECK(!thp_dx11_issue_v1(&failed,12,token,3,1,3,1,start));
    }
    {
        r.draw_token=13;
        Ticket t(stream,r,13);
        const auto token=thp_dx11_upload_v1(&t,13,&deltas[0][0],4);
        CHECK(token && reject(r));
        CHECK(!thp_dx11_issue_v1(&t,13,token-1,3,1,3,1,start));
        CHECK(!thp_dx11_issue_v1(&t,14,token,3,1,3,1,start));
        CHECK(!thp_dx11_issue_v1(&t,13,token,6,1,3,1,start));
        CHECK(!thp_dx11_issue_v1(&t,13,token,3,2,3,1,start));
        CHECK(!thp_dx11_issue_v1(&t,13,token,3,1,0,1,start));
        CHECK(!thp_dx11_issue_v1(&t,13,token,3,1,3,-1,start));
        CHECK(!thp_dx11_issue_v1(&t,13,token,3,1,3,1,start+1));
        if(!deferred) {
            ctx->GSSetShader(marker.Get(),nullptr,0);
            CHECK(!thp_dx11_issue_v1(&t,13,token,3,1,3,1,start));
            ctx->GSSetShader(nullptr,nullptr,0);
        }
        CHECK(thp_dx11_issue_v1(&t,13,token,3,1,3,1,start)==1);
        CHECK(!thp_dx11_issue_v1(&t,13,token,3,1,3,1,start));
    }
    CHECK(!stream.disabled() && reject(r));
    {
        Stream replacement(lane);
        CHECK(replacement.prepare(dev.Get(),r.mesh,corners,3));
        r.draw_token=11;
        Ticket stale(replacement,r,11);
        CHECK(!thp_dx11_upload_v1(&stale,11,&deltas[0][0],4));
    }
    // First control draws unmodified geometry, proving no GS leaked. The
    // second control consumes all three previously occupied GS slots.
    if(instanced)ctx->DrawIndexedInstanced(3,1,3,1,start);
    else ctx->DrawIndexed(3,3,1);
    ctx->GSSetShader(marker.Get(),nullptr,0);
    ctx->DrawIndexed(3,3,1);
    if(deferred){
        ComPtr<ID3D11CommandList> list;
        OK(ctx->FinishCommandList(FALSE,&list));
        immediate->ExecuteCommandList(list.Get(),FALSE);
    }
    immediate->End(q.Get());
    immediate->CopyResource(read.Get(),rt.Get());
    D3D11_MAPPED_SUBRESOURCE mapped{};
    OK(immediate->Map(read.Get(),0,D3D11_MAP_READ,0,&mapped));
    auto pixel=[&](unsigned x,unsigned y) {
        return reinterpret_cast<const float *>(static_cast<const uint8_t *>(mapped.pData)+mapped.RowPitch*y)+4*x;
    };
    auto *moved=pixel(48,32), *normal=pixel(16,32), *restored=pixel(16,12);
    bool pixels=moved[0]==1 && moved[1]==normal[1] && moved[2]==.25f && moved[3]==.75f &&
        normal[0]==2 && normal[2]==0 && normal[3]==0 && restored[0]==.125f &&
        restored[1]==.25f && restored[2]==.375f && restored[3]==1;
    if(!pixels) for(auto p:{moved,normal,restored}) std::printf("pixel %.5f %.5f %.5f %.5f\n",p[0],p[1],p[2],p[3]);
    immediate->Unmap(read.Get(),0);
    CHECK(pixels);
    D3D11_QUERY_DATA_PIPELINE_STATISTICS stats{};
    HRESULT status=S_FALSE;
    for(int i=0;i<1000 && status==S_FALSE;++i)status=immediate->GetData(q.Get(),&stats,sizeof(stats),0);
    CHECK(status==S_OK && stats.IAPrimitives==3 && stats.GSInvocations==2 && stats.GSPrimitives==2);
    std::printf("%s %s PASS: exactly one replacement plus two controls; first=3 base=1 start=%u; GS SRV0/1 and CB2 restored\n",
        deferred?"deferred":"immediate",instanced?"DrawIndexedInstanced":"DrawIndexed",start);
    immediate->ClearState();
    return true;
}
#if defined(THP_CAS_WARP)
#include "dx11_backend_cas_tests.hpp"
#elif defined(THP_RUST_WARP)
extern "C" __declspec(dllexport) uint32_t thp_rust_warp(uint32_t deferred,Bridge bridge,const float *points,const u32 *map){
    return bridge && run(deferred!=0,false,bridge,points,map);
}
#else
int main(){
    for(bool deferred:{false,true})for(bool instanced:{false,true})if(!run(deferred,instanced))return 1;
    return 0;
}
#endif

