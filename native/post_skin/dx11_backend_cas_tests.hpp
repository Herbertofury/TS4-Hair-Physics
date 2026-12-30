// Called only by the detached installed-PRECOMP runner.
#include <bcrypt.h>
constexpr char markers[]=R"hlsl(
cbuffer p0:register(b0){float4 a;}
cbuffer p2:register(b2){float4 b;}
cbuffer p3:register(b3){float4 c;}
cbuffer p4:register(b4){float4 d;}
cbuffer p5:register(b5){float4 e;}
float4 base(float4 p:POSITION):SV_Position{return p;}
float4 paint(float4 p:SV_Position):SV_Target{return float4(1,0,0,1);}
struct M { float4 position:SV_Position; float4 color:COLOR; };
[maxvertexcount(3)]
void marker(triangle float4 src[3]:SV_Position, inout TriangleStream<M> dst){
 [unroll]for(uint i=0;i<3;++i) {
   M o;o.position=float4(i==0?-.75:i==1?-.25:-.5,i==2?.25:-.25,.5,1);
   o.color=float4(a.x,b.x,c.x,d.x+e.x);
   dst.Append(o);
 }
}
float4 check(M input):SV_Target{return input.color;}
)hlsl";
static bool check_stage(unsigned stage,const void *code,size_t size,const char *hash,bool deferred){
    CHECK(ts4hp::observed_stage(size,hash)==stage);
    unsigned char digest[32]{};
    CHECK(BCryptHash(BCRYPT_SHA256_ALG_HANDLE,nullptr,0,(PUCHAR)code,static_cast<ULONG>(size),digest,32)>=0);
    const char alphabet[]="0123456789abcdef";
    for(unsigned i=0;i<32;++i) CHECK(hash[2*i]==alphabet[digest[i]>>4] && hash[2*i+1]==alphabet[digest[i]&15]);
    ComPtr<ID3D11Device> dev;
    ComPtr<ID3D11DeviceContext> immediate,ctx;
    ComPtr<ID3D11DeviceContext1> c;
    OK(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&dev,nullptr,&immediate));
    if(deferred){OK(dev->CreateDeferredContext(0,&ctx));}else ctx=immediate;
    OK(ctx.As(&c));
    ComPtr<ID3D11VertexShader> vs,base;
    ComPtr<ID3D11PixelShader> paint,check;
    ComPtr<ID3D11GeometryShader> marker;
    OK(dev->CreateVertexShader(code,size,nullptr,&vs));
    auto compile=[](const char *entry,const char *profile,ComPtr<ID3DBlob> &blob){
        ComPtr<ID3DBlob> err;
        auto hr=D3DCompile(markers,sizeof(markers)-1,nullptr,nullptr,nullptr,entry,profile,
            D3DCOMPILE_ENABLE_STRICTNESS|D3DCOMPILE_WARNINGS_ARE_ERRORS,0,&blob,&err);
        if(err)std::fprintf(stderr,"%s",static_cast<const char*>(err->GetBufferPointer()));
        return hr;
    };
    ComPtr<ID3DBlob> b0,b1,b2,b3;
    OK(compile("base","vs_5_0",b0));OK(compile("marker","gs_5_0",b1));
    OK(compile("paint","ps_5_0",b2));OK(compile("check","ps_5_0",b3));
    OK(dev->CreateVertexShader(b0->GetBufferPointer(),b0->GetBufferSize(),nullptr,&base));
    OK(dev->CreateGeometryShader(b1->GetBufferPointer(),b1->GetBufferSize(),nullptr,&marker));
    OK(dev->CreatePixelShader(b2->GetBufferPointer(),b2->GetBufferSize(),nullptr,&paint));
    OK(dev->CreatePixelShader(b3->GetBufferPointer(),b3->GetBufferSize(),nullptr,&check));
    const D3D11_INPUT_ELEMENT_DESC declaration[]={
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
    OK(dev->CreateInputLayout(declaration,11,code,size,&layout));
    struct Vertex {int16_t p[4];uint32_t normal,uv0,uv1,joints,weights,tangent,color;};
    struct Morph {int16_t p[4];uint32_t normal,color;};
    static_assert(sizeof(Vertex)==36&&sizeof(Morph)==16);
    Vertex vertices[3]={{{-6144,-2048,4096,0}},{{-2048,-2048,4096,0}},{{-4096,2048,4096,0}}};
    Morph morph[3]{};
    for(unsigned i=0;i<3;++i){
        vertices[i].weights=255;vertices[i].normal=0x00ff7f7f;
        vertices[i].tangent=0x808080ff;morph[i].normal=0x00808080;
    }
    auto make=[&](const void *data,unsigned bytes,unsigned bind,ComPtr<ID3D11Buffer> &out){
        D3D11_BUFFER_DESC desc{};desc.ByteWidth=bytes;desc.BindFlags=bind;
        D3D11_SUBRESOURCE_DATA src{data,0,0};return dev->CreateBuffer(&desc,&src,&out);
    };
    const u32 corners[]={0,1,2};
    ComPtr<ID3D11Buffer> vb,vb1,ib;
    OK(make(vertices,sizeof(vertices),D3D11_BIND_VERTEX_BUFFER,vb));
    OK(make(morph,sizeof(morph),D3D11_BIND_VERTEX_BUFFER,vb1));
    OK(make(corners,sizeof(corners),D3D11_BIND_INDEX_BUFFER,ib));
    c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    c->IASetInputLayout(layout.Get());
    ID3D11Buffer *streams[]={vb.Get(),vb1.Get()};
    const UINT strides[]={36,16},offsets[]={0,0};
    c->IASetVertexBuffers(0,2,streams,strides,offsets);
    c->IASetIndexBuffer(ib.Get(),DXGI_FORMAT_R32_UINT,0);
    c->VSSetShader(vs.Get(),nullptr,0);c->PSSetShader(paint.Get(),nullptr,0);
    Recording r{};
    r.context=ctx.Get();r.serial=11;r.context_generation=12;r.draw_token=13;r.complete=r.no_stream_output=true;
    r.topology=D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;r.stride=36;
    r.mesh={vb.Get(),ib.Get(),layout.Get(),vs.Get(),paint.Get(),DXGI_FORMAT_R32_UINT,0,0,3,1,2,3,4,{3,1,0,0,0,false}};
    auto &mesh=r.mesh;
    std::memcpy(mesh.vs_hash.data(),hash,65);mesh.vs_bytes=static_cast<u32>(size);
    mesh.shader_generation=5;mesh.pass_generation=6;mesh.morph=vb1.Get();mesh.morph_generation=7;mesh.morph_stride=16;
    const bool scaled=stage==658,shadow=stage==900||stage==931;
    const unsigned palette=scaled?20:shadow?16:32;
    float identity[16]={},buf0[832]{},buf2[192]{},buf4[128]{},buf5[128]{};
    for(u32 i=0;i<4;++i)identity[5*i]=1;
    auto *obj=buf0+64;
    std::memcpy(obj,identity,64);
    if(scaled)obj[16]=1;
    else if(!shadow)std::memcpy(obj+16,identity,64);
    for(u32 i=0;i<3;++i)obj[palette+5*i]=1;
    std::memcpy(buf2+68,identity,64);
    std::memcpy(buf4+96,identity,64);
    buf2[66]=5;buf2[67]=1;buf2[100]=.125f;buf5[112]=1;
    const float scales[]={32767,1,1,32767};
    const float *values[]={buf0,scales,buf2,nullptr,buf4,buf5};
    const UINT lengths[]={192,1,32,0,16,16};
    ComPtr<ID3D11Buffer> source[6],prior[6];
    const UINT first=16,span=16;
    for(u32 i=0;i<6;++i){
        if(i!=3){
            OK(make(values[i],(lengths[i]+(i==1?0:first))*16,4,source[i]));
            if(i==1)c->VSSetConstantBuffers(i,1,source[i].GetAddressOf());
            else {
                c->VSSetConstantBuffers1(i,1,source[i].GetAddressOf(),&first,&lengths[i]);
                r.pass.source[i]={source[i].Get(),10+i,20+i,first,lengths[i]};
            }
        }
        if(i!=1){
            float sentinel[128]{};sentinel[64]=float(i+1)/16;
            OK(make(sentinel,sizeof(sentinel),4,prior[i]));
            c->GSSetConstantBuffers1(i,1,prior[i].GetAddressOf(),&first,&span);
            r.pass.prior[i]={prior[i].Get(),30+i,40+i,first,span};
        }
    }
    ts4hp::cas::Constants transform{{obj,768},{buf2+64,128},{buf4+64,64},{buf5+64,64},
                                      {identity,16},{identity,16},51,51};
    auto bad=transform;
    if(scaled)bad.matched_token++;
    else if(shadow)bad.light.count=16;
    else bad.sky={};
    CHECK(!r.pass.capture(mesh,13,bad));
    if(!scaled&&!shadow){
        buf2[68]=2;CHECK(!r.pass.capture(mesh,13,transform));buf2[68]=1;
    }
    auto wrong=r.pass;wrong.source[0].count=16;
    CHECK(!wrong.capture(mesh,13,transform));
    CHECK(r.pass.capture(mesh,13,transform));
    r.pose_token=transform.pose_token;
    Lane lane(ctx.Get(),12);Stream stream(lane);
    auto invalid=mesh;invalid.vs_hash[0]='z';
    CHECK(!stream.prepare(dev.Get(),invalid,corners,3));
    invalid=mesh;invalid.morph_stride=12;
    CHECK(!stream.prepare(dev.Get(),invalid,corners,3));
    CHECK(stream.prepare(dev.Get(),mesh,corners,3));
    ComPtr<ID3D11Texture2D> rt,read;
    D3D11_TEXTURE2D_DESC tex{};tex.Width=64;tex.Height=64;tex.MipLevels=tex.ArraySize=tex.SampleDesc.Count=1;
    tex.BindFlags=D3D11_BIND_RENDER_TARGET;tex.Format=DXGI_FORMAT_R32G32B32A32_FLOAT;
    OK(dev->CreateTexture2D(&tex,nullptr,&rt));
    tex.Usage=D3D11_USAGE_STAGING;tex.BindFlags=0;tex.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    OK(dev->CreateTexture2D(&tex,nullptr,&read));
    ComPtr<ID3D11RenderTargetView> view;OK(dev->CreateRenderTargetView(rt.Get(),nullptr,&view));
    D3D11_RASTERIZER_DESC raster{};raster.FillMode=D3D11_FILL_SOLID;raster.CullMode=D3D11_CULL_NONE;raster.DepthClipEnable=TRUE;
    ComPtr<ID3D11RasterizerState> rs;OK(dev->CreateRasterizerState(&raster,&rs));
    D3D11_VIEWPORT viewport{0,0,64,64,0,1};
    c->RSSetViewports(1,&viewport);c->RSSetState(rs.Get());c->OMSetRenderTargets(1,view.GetAddressOf(),nullptr);
    const float clear[4]{};c->ClearRenderTargetView(view.Get(),clear);
    float deltas[3][12]{};for(auto &delta:deltas)delta[0]=1;
    ComPtr<ID3D11Query> q;D3D11_QUERY_DESC query{D3D11_QUERY_PIPELINE_STATISTICS,0};
    OK(dev->CreateQuery(&query,&q));immediate->Begin(q.Get());
    auto stale=r;++stale.pass.source[0].revision;
    Ticket wrong_ticket(stream,stale,13);
    CHECK(!wrong_ticket.upload(13,&deltas[0][0],3));
    auto old_pose=r;++old_pose.pose_token;
    Ticket moved_ticket(stream,old_pose,13);
    CHECK(!moved_ticket.upload(13,&deltas[0][0],3));
    Ticket ticket(stream,r,13);
    const auto token=ticket.upload(13,&deltas[0][0],3);CHECK(token);
    ++r.pass.prior[4].first;CHECK(!ticket.issue(13,token,mesh.range));--r.pass.prior[4].first;
    ++mesh.pass_generation;CHECK(!ticket.issue(13,token,mesh.range));--mesh.pass_generation;
    if(!deferred){
        const UINT zero=0;
        c->VSSetConstantBuffers1(0,1,source[0].GetAddressOf(),&zero,&lengths[0]);
        CHECK(!ticket.issue(13,token,mesh.range));
        c->VSSetConstantBuffers1(0,1,source[0].GetAddressOf(),&first,&lengths[0]);
    }
    CHECK(ticket.issue(13,token,mesh.range)==1);
    CHECK(!ticket.issue(13,token,mesh.range));
    c->VSSetShader(base.Get(),nullptr,0);
    c->PSSetShader(check.Get(),nullptr,0);
    c->GSSetShader(marker.Get(),nullptr,0);
    c->DrawIndexed(3,0,0);
    if(deferred){
        ComPtr<ID3D11CommandList> list;
        OK(c->FinishCommandList(FALSE,&list));immediate->ExecuteCommandList(list.Get(),FALSE);
    }
    immediate->End(q.Get());immediate->CopyResource(read.Get(),rt.Get());
    D3D11_MAPPED_SUBRESOURCE pixels{};OK(immediate->Map(read.Get(),0,D3D11_MAP_READ,0,&pixels));
    const auto *row=reinterpret_cast<const float*>(static_cast<const uint8_t*>(pixels.pData)+32*pixels.RowPitch);
    const auto *destination=row+4*48,*restored=row+4*16;
    const bool valid=destination[0]==1 && destination[3]==1 && restored[0]==1.f/16 &&
        restored[1]==3.f/16 && restored[2]==4.f/16 && restored[3]==11.f/16;
    if(!valid)std::fprintf(stderr,"VS%u deferred=%d moved=%g/%g restored=%g,%g,%g,%g\n",
        stage,int(deferred),destination[0],destination[3],restored[0],restored[1],restored[2],restored[3]);
    immediate->Unmap(read.Get(),0);CHECK(valid);
    D3D11_QUERY_DATA_PIPELINE_STATISTICS stats{};
    HRESULT status=S_FALSE;
    for(unsigned i=0;i<1000 && status==S_FALSE;++i)status=immediate->GetData(q.Get(),&stats,sizeof(stats),0);
    CHECK(status==S_OK && stats.IAPrimitives==2 && stats.GSInvocations==2 && stats.GSPrimitives==2);
    immediate->ClearState();
    std::printf("VS%u %s displaced=1 restored=b0,b2,b3,b4,b5 issued=1 controls=1 PASS\n",
        stage,deferred?"deferred":"immediate");
    return true;
}
extern "C" __declspec(dllexport) int verify(unsigned id,const void *code,size_t bytes,const char *hash){
    return check_stage(id,code,bytes,hash,false) && check_stage(id,code,bytes,hash,true)?0:1;
}
