#include "current_pose.hpp"
#include "../post_skin/stage_catalog.hpp"
#include "current_skin_bytecode.hpp"
#include "current_seal_bytecode.hpp"
#include "current_validate_bytecode.hpp"
#include "current_publish_bytecode.hpp"
#include <cstring>
namespace ts4hp::gpu {
namespace {
bool owner(ID3D11DeviceChild *child,ID3D11Device *device){
    if(!child||!device)return false;
    ComPtr<ID3D11Device> d;
    child->GetDevice(&d);
    return d.Get()==device;
}
bool layout_ok(const D3D11_INPUT_ELEMENT_DESC *e,u32 n){
    if(!e||n!=11)return false;
    const char *names[]={"POSITION","NORMAL","TEXCOORD","TEXCOORD","BLENDINDICES","BLENDWEIGHT","TANGENT","COLOR","POSITION","NORMAL","COLOR"};
    constexpr u32 idx[]={0,0,0,1,0,0,0,1,1,1,0};
    constexpr DXGI_FORMAT fmt[]={DXGI_FORMAT_R16G16B16A16_SNORM,DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_R16G16_SNORM,DXGI_FORMAT_R16G16_SNORM,DXGI_FORMAT_R8G8B8A8_UINT,
        DXGI_FORMAT_R8G8B8A8_UNORM,DXGI_FORMAT_R8G8B8A8_UNORM,DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_R16G16B16A16_SNORM,DXGI_FORMAT_R8G8B8A8_UNORM,DXGI_FORMAT_R8G8B8A8_UNORM};
    constexpr u32 offset[]={0,8,12,16,20,24,28,32,0,8,12};
    for(u32 i=0;i<n;++i) {
        if(!e[i].SemanticName||_stricmp(e[i].SemanticName,names[i])||e[i].SemanticIndex!=idx[i]||
            e[i].Format!=fmt[i]||e[i].AlignedByteOffset!=offset[i]||e[i].InputSlot!=UINT(i>=8)||
            e[i].InputSlotClass!=D3D11_INPUT_PER_VERTEX_DATA||e[i].InstanceDataStepRate)return false;
    }
    return true;
}
bool same(const Contract &a,const Contract &b){
    return a.context==b.context && a.layout==b.layout && a.vs==b.vs &&
        a.device_generation==b.device_generation && a.context_generation==b.context_generation &&
        a.owner==b.owner && a.topology==b.topology && a.palette==b.palette &&
        a.stage_generation==b.stage_generation && a.bytes==b.bytes && a.hash==b.hash;
}
bool same(const Input &a,const Input &b){
    return a.buffer==b.buffer && a.generation && a.generation==b.generation &&
        a.revision && a.revision==b.revision && a.offset==b.offset && a.bytes==b.bytes && a.ranged==b.ranged &&
        a.transition==b.transition && a.bind==b.bind;
}
bool confirmed_range(const Input &b,u64 serial) noexcept {
    return !b.ranged || (b.transition && b.transition<b.bind && b.bind<=serial);
}
bool valid(const Input &r,ID3D11Device *d,UINT role,UINT bytes){
    if(!owner(r.buffer,d) || r.bytes!=bytes || r.offset%4)return false;
    D3D11_BUFFER_DESC b{};r.buffer->GetDesc(&b);
    if(b.BindFlags!=role || b.MiscFlags || u64(r.offset)+bytes>b.ByteWidth)return false;
    if(role==D3D11_BIND_VERTEX_BUFFER)return !r.ranged;
    if(r.ranged)return !((r.offset|r.bytes)%256) && r.bytes<=65536;
    return !r.offset && b.ByteWidth==r.bytes;
}
bool immediate_matches(const Frame &r,bool axes=false){
    auto *c=r.contract.context;
    ComPtr<ID3D11InputLayout> ia;ComPtr<ID3D11VertexShader> vs;
    ComPtr<ID3D11ComputeShader> cs;ComPtr<ID3D11Predicate> pred;
    BOOL inverse{};
    c->GetPredication(&pred,&inverse);c->IAGetInputLayout(&ia);
    c->VSGetShader(&vs,nullptr,nullptr);c->CSGetShader(&cs,nullptr,nullptr);
    if(pred||cs||ia.Get()!=r.contract.layout||vs.Get()!=r.contract.vs)return false;
    for(UINT i=0;i<4;++i){
        ComPtr<ID3D11ShaderResourceView> srv;c->CSGetShaderResources(i,1,&srv);
        if(srv)return false;
        if(i<3){ComPtr<ID3D11Buffer> cb;c->CSGetConstantBuffers(i,1,&cb);if(cb)return false;}
        if(i<2 || (axes && i==2)){
            ComPtr<ID3D11UnorderedAccessView> uav;c->CSGetUnorderedAccessViews(i,1,&uav);
            if(uav)return false;
        }
        if(i>=2)continue;
        const auto &input=i?r.morph:r.base;
        ComPtr<ID3D11Buffer> vb;UINT stride{},offset{};
        c->IAGetVertexBuffers(i,1,&vb,&stride,&offset);
        if(vb.Get()!=input.buffer||stride!=(i?16u:36u)||offset!=input.offset)return false;
        const auto &slot=i?r.scales:r.object;
        ComPtr<ID3D11Buffer> cb;UINT first{},count{};
        c->VSGetConstantBuffers1(i,1,&cb,&first,&count);
        if(cb.Get()!=slot.buffer||first!=slot.offset/16||count!=(slot.ranged?slot.bytes/16:4096))return false;
    }
    return true;
}
bool make_input(ID3D11Device *d,UINT size,DXGI_FORMAT format,UINT elements,const void *data,
               ID3D11Buffer **out,ID3D11ShaderResourceView **srv){
    D3D11_BUFFER_DESC b{};b.ByteWidth=size;b.BindFlags=D3D11_BIND_SHADER_RESOURCE;
    b.Usage=data?D3D11_USAGE_IMMUTABLE:D3D11_USAGE_DEFAULT;
    if(!data)b.MiscFlags=D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS;
    D3D11_SUBRESOURCE_DATA src{data,0,0};
    if(FAILED(d->CreateBuffer(&b,data?&src:nullptr,out)))return false;
    D3D11_SHADER_RESOURCE_VIEW_DESC v{};v.Format=format;
    if(data){v.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;v.Buffer.NumElements=elements;}
    else {v.ViewDimension=D3D11_SRV_DIMENSION_BUFFEREX;v.BufferEx.NumElements=size/4;v.BufferEx.Flags=D3D11_BUFFEREX_SRV_FLAG_RAW;}
    return SUCCEEDED(d->CreateShaderResourceView(*out,&v,srv));
}
bool make_output(ID3D11Device *d,UINT bytes,UINT elements,DXGI_FORMAT format,
                 ID3D11UnorderedAccessView **uav,ID3D11ShaderResourceView **srv){
    D3D11_BUFFER_DESC b{};b.ByteWidth=bytes;b.BindFlags=D3D11_BIND_SHADER_RESOURCE|D3D11_BIND_UNORDERED_ACCESS;
    ComPtr<ID3D11Buffer> buf;
    if(FAILED(d->CreateBuffer(&b,nullptr,&buf)))return false;
    D3D11_SHADER_RESOURCE_VIEW_DESC v{};v.Format=format;
    v.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;v.Buffer.NumElements=elements;
    D3D11_UNORDERED_ACCESS_VIEW_DESC u{};u.Format=format;
    u.ViewDimension=D3D11_UAV_DIMENSION_BUFFER;u.Buffer.NumElements=elements;
    return SUCCEEDED(d->CreateUnorderedAccessView(buf.Get(),&u,uav)) &&
           SUCCEEDED(d->CreateShaderResourceView(buf.Get(),&v,srv));
}
}
bool CurrentPose::prepare(const Contract &key,const D3D11_INPUT_ELEMENT_DESC *ia,u32 elements,
    const Skin *skin,u32 vertices,const u32 *roots,u32 nroots,u32 companion_stage) noexcept {
    if(device_ || !key.context || !key.device_generation || !key.context_generation ||
        !key.owner || !key.topology || !key.palette || !key.stage_generation ||
        !layout_ok(ia,elements) || !skin || !vertices || vertices>250000 ||
        !roots || !nroots || nroots>vertices)return false;
    const UINT vs=observed_stage(key.bytes,key.hash.data());
    // VS931 does not consume normals or tangents itself. Only the
    // independently matched 992 stream gives the shared axes meaning.
    if(companion_stage && (vs!=931 || companion_stage!=992))return false;
    switch(vs){
    case 900:case 931:palette_start_=4;row_count_=184;break;
    case 902:palette_start_=8;row_count_=188;break;
    case 933:case 967:palette_start_=8;row_count_=189;break;
    case 992:palette_start_=8;row_count_=190;break;
    default:return false;
    }
    for(u32 i=0;i<nroots;++i)if(roots[i]>=vertices)return false;
    u64 mask=0;
    for(u32 i=0;i<vertices;++i){
        UINT sum=0;
        for(unsigned k=0;k<4;++k){
            const UINT joint=(skin[i].joints>>(k*8))&255,weight=(skin[i].weights>>(k*8))&255;
            if(joint>=60)return false;
            if(weight)mask|=u64{1}<<joint;
            sum+=weight;
        }
        if(sum<250||sum>260)return false;
    }
    ComPtr<ID3D11Device> d;
    key.context->GetDevice(&d);
    D3D11_FEATURE_DATA_D3D11_OPTIONS opts{};
    D3D11_FEATURE_DATA_THREADING threading{};
    if(!owner(key.vs,d.Get()) || !owner(key.layout,d.Get()) ||
       d->GetFeatureLevel()<D3D_FEATURE_LEVEL_11_0 || FAILED(d->GetDeviceRemovedReason()) ||
       FAILED(d->CheckFeatureSupport(D3D11_FEATURE_D3D11_OPTIONS,&opts,sizeof(opts))) ||
       !opts.ConstantBufferOffsetting ||
       FAILED(d->CheckFeatureSupport(D3D11_FEATURE_THREADING,&threading,sizeof(threading))))return false;
    emulated_=key.context->GetType()==D3D11_DEVICE_CONTEXT_DEFERRED && !threading.DriverCommandLists;
    ComPtr<ID3D11ComputeShader> first,second;
    if(FAILED(d->CreateComputeShader(current_skin,sizeof(current_skin),nullptr,&first)) ||
       FAILED(d->CreateComputeShader(current_seal,sizeof(current_seal),nullptr,&second)))return false;
    ComPtr<ID3D11Buffer> data[4],params;
    ComPtr<ID3D11ShaderResourceView> in[4],out[3];
    ComPtr<ID3D11UnorderedAccessView> uav[3];
    D3D11_BUFFER_DESC cb{};cb.ByteWidth=96;cb.BindFlags=D3D11_BIND_CONSTANT_BUFFER;
    const UINT n=vertices+nroots+180;
    if(FAILED(d->CreateBuffer(&cb,nullptr,&params)) ||
       !make_input(d.Get(),vertices*36,DXGI_FORMAT_R32_TYPELESS,0,nullptr,&data[0],&in[0]) ||
       !make_input(d.Get(),vertices*16,DXGI_FORMAT_R32_TYPELESS,0,nullptr,&data[1],&in[1]) ||
       !make_input(d.Get(),vertices*8,DXGI_FORMAT_R32G32_UINT,vertices,skin,&data[2],&in[2]) ||
       !make_input(d.Get(),nroots*4,DXGI_FORMAT_R32_UINT,nroots,roots,&data[3],&in[3]) ||
       !make_output(d.Get(),n*16,n,DXGI_FORMAT_R32G32B32A32_FLOAT,&uav[0],&out[0]) ||
       !make_output(d.Get(),64,16,DXGI_FORMAT_R32_UINT,&uav[1],&out[1]))return false;
    if((vs==933 || vs==992 || companion_stage==992) &&
       !make_output(d.Get(),32*vertices,2*vertices,DXGI_FORMAT_R32G32B32A32_FLOAT,&uav[2],&out[2]))return false;
    device_.Swap(d);shader_.Swap(first);finalize_.Swap(second);constants_.Swap(params);
    for(int i=0;i<4;++i){data_[i].Swap(data[i]);inputs_[i].Swap(in[i]);}
    for(int i=0;i<3;++i){outputs_[i].Swap(out[i]);targets_[i].Swap(uav[i]);}
    key_=key;used_=mask;vertices_=vertices;roots_=nroots;
    return true;
}
bool CurrentPose::dispatch(const Frame &r,const Frame &q,Output &out) noexcept {
    out={};
    if(disabled_||!device_||!r.complete||!q.complete||!r.compute_slots_empty||!q.compute_slots_empty||
       !r.unpredicated||!q.unpredicated||!same(key_,r.contract)||!same(key_,q.contract)||
       !r.frame || !r.pose || r.frame<last_frame_ || r.pose<last_pose_ ||
       r.draw<=last_draw_ || r.serial<=last_serial_ || r.frame!=q.frame || r.draw!=q.draw ||
       r.pose!=q.pose || r.serial!=q.serial || r.tick!=q.tick ||
       !same(r.base,q.base)||!same(r.morph,q.morph)||!same(r.object,q.object)||!same(r.scales,q.scales)||
       r.base.buffer==r.morph.buffer || r.object.buffer==r.scales.buffer ||
       !valid(r.base,device_.Get(),D3D11_BIND_VERTEX_BUFFER,vertices_*36)||
       !valid(r.morph,device_.Get(),D3D11_BIND_VERTEX_BUFFER,vertices_*16)||
       !valid(r.object,device_.Get(),D3D11_BIND_CONSTANT_BUFFER,r.object.ranged?3072:row_count_*16)||
       !valid(r.scales,device_.Get(),D3D11_BIND_CONSTANT_BUFFER,r.scales.ranged?256:16)||
       FAILED(device_->GetDeviceRemovedReason()))return false;
    auto *c=key_.context;
    if(emulated_ && (!confirmed_range(r.object,r.serial) || !confirmed_range(r.scales,r.serial)))return false;
    const bool axes=targets_[2].Get()!=nullptr;
    if(c->GetType()==D3D11_DEVICE_CONTEXT_IMMEDIATE && !immediate_matches(r,axes))return false;
    last_draw_=r.draw;last_serial_=r.serial;last_frame_=r.frame;last_pose_=r.pose;
    for(UINT i=0;i<2;++i){
        const auto &stream=i?r.morph:r.base;
        const D3D11_BOX copy{stream.offset,0,0,stream.offset+stream.bytes,1,1};
        c->CopySubresourceRegion1(data_[i].Get(),0,0,0,0,stream.buffer,0,&copy,0);
    }
    const u32 packet[]={vertices_,roots_,palette_start_,row_count_,u32(used_),u32(used_>>32),u32(r.draw),u32(r.draw>>32),
        u32(key_.owner),u32(key_.owner>>32),u32(r.tick),u32(r.tick>>32),
        u32(r.frame),u32(r.frame>>32),u32(r.pose),u32(r.pose>>32),
        u32(key_.topology),u32(key_.topology>>32),u32(key_.palette),u32(key_.palette>>32),u32(axes),0,0,0};
    c->UpdateSubresource(constants_.Get(),0,nullptr,packet,0,0);
    for(UINT i=0;i<2;++i){
        const auto &b=i?r.scales:r.object;
        const UINT first=b.offset/16,count=b.bytes/16;
        if(b.ranged)c->CSSetConstantBuffers1(i,1,&b.buffer,&first,&count);
        else c->CSSetConstantBuffers(i,1,&b.buffer);
    }
    c->CSSetConstantBuffers(2,1,constants_.GetAddressOf());
    ID3D11ShaderResourceView *inputs[]={inputs_[0].Get(),inputs_[1].Get(),inputs_[2].Get(),inputs_[3].Get()};
    ID3D11UnorderedAccessView *targets[]={targets_[0].Get(),targets_[1].Get(),targets_[2].Get()};
    const UINT clear[4]{};
    c->ClearUnorderedAccessViewUint(targets[1],clear);
    c->CSSetShaderResources(0,4,inputs);
    c->CSSetUnorderedAccessViews(0,axes?3:2,targets,nullptr);
    c->CSSetShader(shader_.Get(),nullptr,0);
    const UINT groups=(vertices_+roots_+180+63)/64;
    c->Dispatch(groups,1,1);
    c->CSSetShader(finalize_.Get(),nullptr,0);
    c->Dispatch(groups,1,1);
    ID3D11ShaderResourceView *none_in[4]{};
    ID3D11UnorderedAccessView *none_out[3]{};
    ID3D11Buffer *none_cb[3]{};
    c->CSSetShader(nullptr,nullptr,0);
    c->CSSetUnorderedAccessViews(0,axes?3:2,none_out,nullptr);
    c->CSSetShaderResources(0,4,none_in);
    c->CSSetConstantBuffers(0,3,none_cb);
    if(FAILED(device_->GetDeviceRemovedReason())){disabled_=true;return false;}
    submitted_=r;
    out={outputs_[0].Get(),outputs_[1].Get(),vertices_,roots_,r.draw,r.frame,r.pose,outputs_[2].Get(),
         key_.context,key_.owner,key_.topology,key_.palette,r.tick};
    return true;
}
bool CurrentPose::prepare_correction(u32 required) noexcept {
    if(!device_ || disabled_ || validate_ || !required || (required&~127u))return false;
    const u32 id=observed_stage(key_.bytes,key_.hash.data());
    const u32 bit=id==900?2:id==902?4:id==931?8:id==933?16:id==967?32:id==992?64:0;
    if(!(required&bit))return false;
    auto *d=device_.Get();
    ComPtr<ID3D11ComputeShader> check,publish;
    if(FAILED(d->CreateComputeShader(current_validate,sizeof(current_validate),nullptr,&check)) ||
       FAILED(d->CreateComputeShader(current_publish,sizeof(current_publish),nullptr,&publish)))return false;
    const UINT rows=4*vertices_+180;
    D3D11_BUFFER_DESC b{};b.ByteWidth=16*rows;b.BindFlags=D3D11_BIND_SHADER_RESOURCE;
    ComPtr<ID3D11Buffer> packet,params;
    if(FAILED(d->CreateBuffer(&b,nullptr,&packet)))return false;
    D3D11_SHADER_RESOURCE_VIEW_DESC v{};v.Format=DXGI_FORMAT_R32G32B32A32_FLOAT;
    v.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;v.Buffer.NumElements=rows;
    ComPtr<ID3D11ShaderResourceView> input,out[2];
    ComPtr<ID3D11UnorderedAccessView> uav[2];
    b.ByteWidth=sizeof(Stamp);b.BindFlags=D3D11_BIND_CONSTANT_BUFFER;
    if(FAILED(d->CreateShaderResourceView(packet.Get(),&v,&input)) ||
       FAILED(d->CreateBuffer(&b,nullptr,&params)) ||
       !make_output(d,48*vertices_,3*vertices_,DXGI_FORMAT_R32G32B32A32_FLOAT,&uav[0],&out[0]) ||
       !make_output(d,84,21,DXGI_FORMAT_R32_UINT,&uav[1],&out[1]))return false;
    residual_.Swap(packet);stamp_.Swap(params);input_delta_.Swap(input);
    validate_.Swap(check);publish_.Swap(publish);
    required_=required;
    for(unsigned i=0;i<2;++i){corrected_views_[i].Swap(out[i]);corrected_uav_[i].Swap(uav[i]);}
    return true;
}
bool CurrentPose::correct(const Frame &r,const Stamp &expected,const Residual &solver,Correction &out) noexcept {
    out={};
    if(disabled_ || !validate_ || !solver.source || !solver.palette || !solver.changes ||
       !expected.contact || !expected.group || expected.passes!=required_ ||
       std::memcmp(&expected,&solver.certificate,sizeof(Stamp))!=0 || !same(key_,r.contract) ||
       !r.complete || !r.unpredicated || !r.compute_slots_empty || r.draw!=last_draw_ || r.draw<=corrected_ ||
       r.frame!=last_frame_ || r.pose!=last_pose_ || r.serial!=last_serial_ ||
       !r.tick || r.tick!=submitted_.tick || !same(r.base,submitted_.base) || !same(r.morph,submitted_.morph) ||
       !same(r.object,submitted_.object) || !same(r.scales,submitted_.scales) ||
       expected.draw!=r.draw || expected.tick!=r.tick || expected.frame!=r.frame ||
       expected.pose!=r.pose || expected.owner!=key_.owner || expected.topology!=key_.topology ||
       expected.palette!=key_.palette || expected.vertices!=vertices_)return false;
    auto *c=key_.context;
    if(c->GetType()==D3D11_DEVICE_CONTEXT_IMMEDIATE && !immediate_matches(r))return false;
    corrected_=r.draw;
    c->UpdateSubresource(stamp_.Get(),0,nullptr,&expected,0,0);
    auto send=[&](u32 first,u32 count,const float *data){
        D3D11_BOX box{first*16,0,0,(first+count)*16,1,1};
        c->UpdateSubresource1(residual_.Get(),0,&box,data,0,0,0);
    };
    send(0,vertices_,solver.source);
    send(vertices_,180,solver.palette);
    send(vertices_+180,vertices_*3,solver.changes);
    const UINT clear[4]{};
    ID3D11ShaderResourceView *read[]={outputs_[0].Get(),outputs_[1].Get(),input_delta_.Get(),inputs_[3].Get()};
    ID3D11UnorderedAccessView *write[]={corrected_uav_[0].Get(),corrected_uav_[1].Get()};
    c->ClearUnorderedAccessViewUint(write[1],clear);
    c->CSSetConstantBuffers(0,1,stamp_.GetAddressOf());
    c->CSSetShaderResources(0,4,read);
    c->CSSetUnorderedAccessViews(0,2,write,nullptr);
    c->CSSetShader(validate_.Get(),nullptr,0);
    c->Dispatch(((vertices_>180?vertices_:180)+63)/64,1,1);
    c->CSSetShader(publish_.Get(),nullptr,0);
    c->Dispatch(((vertices_*3>20?vertices_*3:20)+63)/64,1,1);
    ID3D11ShaderResourceView *empty_read[4]{};
    ID3D11UnorderedAccessView *empty_write[2]{};
    ID3D11Buffer *none=nullptr;
    c->CSSetShader(nullptr,nullptr,0);
    c->CSSetUnorderedAccessViews(0,2,empty_write,nullptr);
    c->CSSetShaderResources(0,4,empty_read);
    c->CSSetConstantBuffers(0,1,&none);
    if(FAILED(device_->GetDeviceRemovedReason())){disabled_=true;return false;}
    out={corrected_views_[0].Get(),corrected_views_[1].Get(),stamp_.Get(),expected};
    return true;
}
} // namespace ts4hp::gpu
