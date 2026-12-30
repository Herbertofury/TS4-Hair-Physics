#include "observer_api.h"
#include "../post_skin/pose_contract.hpp"
#include <windows.h>
#include <d3d11_1.h>
#include <d3dcompiler.h>
#include <wrl/client.h>
#include <filesystem>
#include <fstream>
#include <cstdio>
#include <string>
using Microsoft::WRL::ComPtr;
#define CHECK(t) do{if(!(t)){std::fprintf(stderr,"test failed %d %s\n",__LINE__,#t);return 1;}}while(false)
#ifdef THP_INSTALLED_STAGE
extern "C" __declspec(dllexport) int thp_test_stage_v1(const void *bytes,size_t length){
#else
int main(){
#endif
    wchar_t path[MAX_PATH]{};
    GetModuleFileNameW(nullptr,path,MAX_PATH);
    auto log=std::filesystem::path(path).parent_path()/
        (L"TS4HairPhysics-"+std::to_wstring(GetCurrentProcessId())+L"-"+std::to_wstring(GetTickCount64())+L".log");
    ComPtr<ID3D11Device> d;
    ComPtr<ID3D11DeviceContext> a,b;
    CHECK(SUCCEEDED(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&d,nullptr,&a)));
    CHECK(SUCCEEDED(d->CreateDeferredContext(0,&b)));
#ifdef THP_HISTORY
    ComPtr<ID3D11Buffer> ring,lighting;
    D3D11_BUFFER_DESC prior{};
    prior.ByteWidth=65536;prior.Usage=D3D11_USAGE_DYNAMIC;
    prior.BindFlags=D3D11_BIND_CONSTANT_BUFFER;prior.CPUAccessFlags=D3D11_CPU_ACCESS_WRITE;
    CHECK(SUCCEEDED(d->CreateBuffer(&prior,nullptr,&ring)));
    CHECK(SUCCEEDED(d->CreateBuffer(&prior,nullptr,&lighting)));
#endif
    auto started=thp_dx11_start_v1(log.c_str());
    if(!started){
        std::ifstream f(log);
        std::fprintf(stderr,"start failed status=%u\n",thp_dx11_status_v1());
        for(std::string line;std::getline(f,line);)std::puts(line.c_str());
        return 1;
    }
    CHECK(thp_dx11_status_v1()==1 && !thp_dx11_start_v1(nullptr));
    ComPtr<ID3D11VertexShader> vs;
    ComPtr<ID3D11InputLayout> layout;
#ifdef THP_INSTALLED_STAGE
    const D3D11_INPUT_ELEMENT_DESC elements[]={
        {"POSITION",0,DXGI_FORMAT_R16G16B16A16_SNORM,0,0,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"NORMAL",0,DXGI_FORMAT_R8G8B8A8_UNORM,0,8,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"TEXCOORD",0,DXGI_FORMAT_R16G16_SNORM,0,12,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"TEXCOORD",1,DXGI_FORMAT_R16G16_SNORM,0,16,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"COLOR",1,DXGI_FORMAT_R8G8B8A8_UNORM,0,20,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"BLENDINDICES",0,DXGI_FORMAT_R8G8B8A8_UINT,0,24,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"BLENDWEIGHT",0,DXGI_FORMAT_R8G8B8A8_UNORM,0,28,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"TANGENT",0,DXGI_FORMAT_R8G8B8A8_UNORM,0,32,D3D11_INPUT_PER_VERTEX_DATA,0}
    };
    CHECK(SUCCEEDED(d->CreateVertexShader(bytes,length,nullptr,&vs)));
    CHECK(SUCCEEDED(d->CreateInputLayout(elements,8,bytes,length,&layout)));
#else
    constexpr char shader[]="float4 main(float4 p:POSITION):SV_Position{return p;}";
    ComPtr<ID3DBlob> code;
    CHECK(SUCCEEDED(D3DCompile(shader,sizeof(shader)-1,nullptr,nullptr,nullptr,"main","vs_5_0",0,0,&code,nullptr)));
    CHECK(SUCCEEDED(d->CreateVertexShader(code->GetBufferPointer(),code->GetBufferSize(),nullptr,&vs)));
    D3D11_INPUT_ELEMENT_DESC e{"POSITION",0,DXGI_FORMAT_R32G32B32A32_FLOAT,0,0,D3D11_INPUT_PER_VERTEX_DATA,0};
    CHECK(SUCCEEDED(d->CreateInputLayout(&e,1,code->GetBufferPointer(),code->GetBufferSize(),&layout)));
#endif
    auto make=[&](const void *data,UINT bytes,UINT flags,ComPtr<ID3D11Buffer>&result){
        D3D11_BUFFER_DESC desc{};desc.ByteWidth=bytes;desc.BindFlags=flags;
        D3D11_SUBRESOURCE_DATA sub{data,0,0};
        return d->CreateBuffer(&desc,data?&sub:nullptr,&result);
    };
    float points[3][9]={{-.5f,-.5f,.5f,1},{.5f,-.5f,.5f,1},{0,.5f,.5f,1}};
#ifdef THP_INSTALLED_STAGE
    std::memset(points,0,sizeof(points));
    const int16_t xyz[3][4]={{-4096,-4096,0,0},{4096,-4096,0,0},{0,4096,0,0}};
    for(unsigned i=0;i<3;++i)std::memcpy(points[i],xyz[i],8);
    const float scales[]={32767,1,1,32767};
    float render[72]{},sky[52]{};
    render[2]=5;
    for(unsigned i=0;i<4;++i)render[4+5*i]=1;
    ComPtr<ID3D11Buffer> cb1,cb2,cb5;
    CHECK(SUCCEEDED(make(scales,sizeof(scales),D3D11_BIND_CONSTANT_BUFFER,cb1)));
    CHECK(SUCCEEDED(make(render,sizeof(render),D3D11_BIND_CONSTANT_BUFFER,cb2)));
    CHECK(SUCCEEDED(make(sky,sizeof(sky),D3D11_BIND_CONSTANT_BUFFER,cb5)));
#endif
    for(auto &p:points)reinterpret_cast<unsigned char*>(p)[28]=255;
    uint16_t indices[66]={0,1,2,0,1,2};
    ComPtr<ID3D11Buffer> vb,ib,cb;
    CHECK(SUCCEEDED(make(points,sizeof(points),D3D11_BIND_VERTEX_BUFFER,vb)));
    CHECK(SUCCEEDED(make(indices,sizeof(indices),D3D11_BIND_INDEX_BUFFER,ib)));
    CHECK(SUCCEEDED(make(nullptr,sizeof(ts4hp::ObjectPose),D3D11_BIND_CONSTANT_BUFFER,cb)));
    ComPtr<ID3D11Buffer> range_cb,writable;
    ComPtr<ID3D11DeviceContext1> b1;
    CHECK(SUCCEEDED(b.As(&b1)));
    constexpr UINT offset_vec=16,len_vec=192;
    unsigned char range_data[16*(offset_vec+len_vec)]{};
    CHECK(SUCCEEDED(make(nullptr,sizeof(range_data),D3D11_BIND_CONSTANT_BUFFER,range_cb)));
    D3D11_BUFFER_DESC dyn{};
    dyn.ByteWidth=sizeof(ts4hp::ObjectPose);dyn.Usage=D3D11_USAGE_DYNAMIC;
    dyn.BindFlags=D3D11_BIND_CONSTANT_BUFFER;dyn.CPUAccessFlags=D3D11_CPU_ACCESS_WRITE;
    CHECK(SUCCEEDED(d->CreateBuffer(&dyn,nullptr,&writable)));
    ts4hp::ObjectPose pose{};
    pose.world[0]=pose.world[5]=pose.world[10]=pose.world[15]=1;
    pose.clip=pose.world;
    pose.skin[0][0]=pose.skin[0][5]=pose.skin[0][10]=1;
    D3D11_QUERY_DESC query{D3D11_QUERY_PIPELINE_STATISTICS,0};ComPtr<ID3D11Query> q;
    CHECK(SUCCEEDED(d->CreateQuery(&query,&q)));
    a->Begin(q.Get());
    for(auto *c:{a.Get(),b.Get()}){
        c->ClearState();
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->IASetInputLayout(layout.Get());
        UINT stride=36,offset=0;
        c->IASetVertexBuffers(0,1,vb.GetAddressOf(),&stride,&offset);
        c->IASetIndexBuffer(ib.Get(),DXGI_FORMAT_R16_UINT,0);
        c->VSSetShader(vs.Get(),nullptr,0);
#ifdef THP_INSTALLED_STAGE
        c->VSSetConstantBuffers(1,1,cb1.GetAddressOf());
        c->VSSetConstantBuffers(2,1,cb2.GetAddressOf());
        c->VSSetConstantBuffers(5,1,cb5.GetAddressOf());
        pose.skin[0][3]=c==a.Get()?0.f:.25f;
#endif
        if(c==a.Get()){
            c->UpdateSubresource(cb.Get(),0,nullptr,&pose,0,0);
            c->VSSetConstantBuffers(0,1,cb.GetAddressOf());
            c->DrawIndexed(3,0,0);
            D3D11_MAPPED_SUBRESOURCE map{};
            CHECK(SUCCEEDED(c->Map(writable.Get(),0,D3D11_MAP_WRITE_DISCARD,0,&map)));
            std::memcpy(map.pData,&pose,sizeof(pose));
            c->Unmap(writable.Get(),0);
            c->VSSetConstantBuffers(0,1,writable.GetAddressOf());
            c->DrawIndexed(3,0,0);
        } else {
            std::memcpy(range_data+16*offset_vec,&pose,sizeof(pose));
            b1->UpdateSubresource1(range_cb.Get(),0,nullptr,range_data,0,0,0);
            b1->VSSetConstantBuffers1(0,1,range_cb.GetAddressOf(),&offset_vec,&len_vec);
            b1->DrawIndexedInstanced(6,1,0,0,7);
        }
    }
    ComPtr<ID3D11CommandList> list;
    CHECK(SUCCEEDED(b->FinishCommandList(FALSE,&list)));
    a->ExecuteCommandList(list.Get(),TRUE);
    a->End(q.Get());
    D3D11_QUERY_DATA_PIPELINE_STATISTICS counts{};
    HRESULT result=S_FALSE;
    for(unsigned i=0;i<10000 && result==S_FALSE;++i)result=a->GetData(q.Get(),&counts,sizeof(counts),0);
    CHECK(result==S_OK && counts.IAPrimitives==4);
#ifdef THP_HISTORY
    // Detached test only. Give the history worker a service interval to
    // prepare owned resources, then use a fresh real deferred command list.
    // The ring was already alive before the observer attached.
    for(unsigned pass=0;pass<3;++pass){
        b->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        b->IASetInputLayout(layout.Get());
        UINT stride=36,offset=0;
        b->IASetVertexBuffers(0,1,vb.GetAddressOf(),&stride,&offset);
        b->IASetIndexBuffer(ib.Get(),DXGI_FORMAT_R16_UINT,0);
        b->VSSetShader(vs.Get(),nullptr,0);
        D3D11_MAPPED_SUBRESOURCE mapped{};
        CHECK(SUCCEEDED(b->Map(ring.Get(),0,D3D11_MAP_WRITE_DISCARD,0,&mapped)));
        std::memset(mapped.pData,0,256);
        b->Unmap(ring.Get(),0);
        CHECK(SUCCEEDED(b->Map(ring.Get(),0,D3D11_MAP_WRITE_NO_OVERWRITE,0,&mapped)));
        std::memset(static_cast<unsigned char*>(mapped.pData)+256,0x11,3072);
        b->Unmap(ring.Get(),0);
        CHECK(SUCCEEDED(b->Map(lighting.Get(),0,D3D11_MAP_WRITE_DISCARD,0,&mapped)));
        std::memset(mapped.pData,0,256);
        b->Unmap(lighting.Get(),0);
        b1->VSSetConstantBuffers1(0,1,ring.GetAddressOf(),&offset_vec,&len_vec);
        b->DrawIndexed(3,0,0);
        ComPtr<ID3D11CommandList> batch;
        CHECK(SUCCEEDED(b->FinishCommandList(FALSE,&batch)));
        a->ExecuteCommandList(batch.Get(),FALSE);
        a->Flush();
        Sleep(140);
    }
#endif
    CHECK(thp_dx11_stop_v1()==1 && thp_dx11_status_v1()==2);
    std::ifstream f(log);
    std::string text;
    for(std::string line;std::getline(f,line);){std::puts(line.c_str());text+=line;}
#ifdef THP_HISTORY
    CHECK(text.find("THP_HISTORY_READY")!=std::string::npos);
    CHECK(text.find("cb_created=0 retained_map=")!=std::string::npos);
    CHECK(text.find("retained_map=0 ")==std::string::npos);
    CHECK(text.find("bind_after_unmap=1 current=0")!=std::string::npos);
    CHECK(text.find("THP_HISTORY ordinal=")!=std::string::npos);
    CHECK(text.find("cb_sha=496d96796059ec6e4bd9860e286812bcd11e1cffc23b8eeb4cc0b6b60b612aaa")!=std::string::npos);
    CHECK(text.find("THP_HISTORY_STATUS queued=1 executed=1 collected=1")!=std::string::npos);
#else
    CHECK(text.find("indexed=3 deferred=1 filtered=3 finish=1 executed=1 updates=2 maps=1")!=std::string::npos);
    CHECK(text.find("whole=2 ranged=1 invalid_range=0 updates1=1 unmapped=1 map_types=0,0,0,1,0")!=std::string::npos);
#endif
    CHECK(text.find("ranged=1 offset=256 bytes=3072 range_valid=1 source=0..3328")!=std::string::npos);
    CHECK(text.find("map_type=4 mask=1 pose_candidate=0")!=std::string::npos);
    CHECK(text.find("THP_EXECUTED")!=std::string::npos);
    CHECK(text.find("deferred=1 count=6 instances=1 first=0 base=0 start=7")!=std::string::npos);
    CHECK(text.find("identity_unqualified=1")!=std::string::npos);
#ifdef THP_INSTALLED_STAGE
    CHECK(text.find("pose=2 loss=0")!=std::string::npos);
    const auto first=text.find(" skin=");
    const auto second=text.rfind(" skin=");
    CHECK(first!=std::string::npos && second!=std::string::npos);
    CHECK(text.substr(first+6,64)!=text.substr(second+6,64));
#endif
    std::puts("Direct WARP: four native triangles, exact ranged upload and opaque WRITE_DISCARD PASS");
    return 0;
}
