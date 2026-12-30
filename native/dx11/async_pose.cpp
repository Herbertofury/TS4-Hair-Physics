#include "async_pose.hpp"
#include <bcrypt.h>

namespace ts4hp::history {
namespace {
struct Guard {
    std::atomic_flag &flag;
    bool held;
    explicit Guard(std::atomic_flag &f) noexcept:flag(f),held(!f.test_and_set(std::memory_order_acquire)){}
    ~Guard(){if(held)flag.clear(std::memory_order_release);}
};
bool on_device(ID3D11DeviceChild *object,ID3D11Device *device) noexcept {
    if(!object||!device)return false;
    ComPtr<ID3D11Device> owner;
    object->GetDevice(&owner);
    return owner.Get()==device;
}
bool earlier(const Source &a,const Source &b) noexcept {
    return a.batch<b.batch || (a.batch==b.batch && a.draw<b.draw);
}
bool valid_range(const Source &s,ID3D11Buffer *source) noexcept {
    if(!s.batch || !s.frame || !s.draw || !s.revision ||
       !s.mapped || !s.bound || s.mapped>=s.unmapped || s.unmapped>=s.draw ||
       s.bound>=s.draw || s.bound==s.mapped || s.bound==s.unmapped ||
       (s.mode!=D3D11_MAP_WRITE_DISCARD && s.mode!=D3D11_MAP_WRITE_NO_OVERWRITE) || s.slot || s.first_constant%16 ||
       s.constant_count!=Payload::cb_size/16)return false;
    D3D11_BUFFER_DESC desc{};
    source->GetDesc(&desc);
    return desc.BindFlags==D3D11_BIND_CONSTANT_BUFFER &&
        desc.Usage==D3D11_USAGE_DYNAMIC && desc.CPUAccessFlags==D3D11_CPU_ACCESS_WRITE &&
        !desc.MiscFlags && (u64(s.first_constant)+s.constant_count)*16<=desc.ByteWidth;
}
}
bool Domain::same(const Domain &b) const noexcept {
    return device && context && scene && device==b.device && context==b.context && scene==b.scene;
}
void AsyncPose::Slot::clear() noexcept {
    list.Reset();source={};execution=submitted=0;state=State::free;discarded=false;
}
bool AsyncPose::prepare(bool enabled,ID3D11DeviceContext1 *deferred,ID3D11DeviceContext *immediate,
                        Domain domain,u64 max_age,bool geometry) noexcept {
    Guard lock(gate_);
    if(!lock.held || !enabled || disabled_ || device_ || !deferred || !immediate || !domain.same(domain) ||
       !max_age || max_age==UINT64_MAX || deferred->GetType()!=D3D11_DEVICE_CONTEXT_DEFERRED ||
       immediate->GetType()!=D3D11_DEVICE_CONTEXT_IMMEDIATE)return false;
    ComPtr<ID3D11Device> d;
    immediate->GetDevice(&d);
    D3D11_FEATURE_DATA_D3D11_OPTIONS options{};
    if(!on_device(deferred,d.Get()) || FAILED(d->GetDeviceRemovedReason()) ||
       FAILED(d->CheckFeatureSupport(D3D11_FEATURE_D3D11_OPTIONS,&options,sizeof(options))) ||
       !options.ConstantBufferOffsetting)return false;
    std::array<Slot,capacity> prepared{};
    constexpr UINT sizes[]={Payload::cb_size,Payload::ib_max,Payload::vb_max,Payload::morph_max,Payload::extra_max,Payload::extra_max};
    for(auto &entry:prepared)for(unsigned i=0;i<(geometry?6u:1u);++i){
        auto &slot=entry.channels[i];
        D3D11_BUFFER_DESC b{};
        b.ByteWidth=sizes[i];
        b.Usage=D3D11_USAGE_DEFAULT;
        if(FAILED(d->CreateBuffer(&b,nullptr,&slot.intermediate)))return false;
        b.Usage=D3D11_USAGE_STAGING;
        b.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
        if(FAILED(d->CreateBuffer(&b,nullptr,&slot.staging)))return false;
    }
    geometry_=geometry;slots_.swap(prepared);
    device_=d;deferred_=deferred;immediate_=immediate;domain_=domain;age_=max_age;
    return true;
}
Result AsyncPose::record(ID3D11DeviceContext1 *c,ID3D11Buffer *source,const Source &s,const Geometry *g) noexcept {
    Guard lock(gate_);if(!lock.held)return Result::busy;
    if(disabled_)return Result::disabled;
    if(!device_)return Result::off;
    if(c!=deferred_.Get() || !on_device(source,device_.Get()) || !valid_range(s,source))return Result::invalid;
    if(!domain_.same(s.domain)|| s.frame<record_frame_ || s.batch<batch_ ||
       (s.batch==batch_ && (sealed_ || s.draw<=draw_)))return Result::stale;
    if(s.batch!=batch_ && batch_ && !sealed_)return Result::unsubmitted;
    Slot *free=nullptr;
    for(auto &v:slots_)if(v.state==State::free){free=&v;break;}
    if(!free)return Result::full;
    if(g){
        if(!geometry_)return Result::unsupported;
        if(!g->index_bytes || g->index_bytes>Payload::ib_max ||
           !g->vertex_bytes || g->vertex_bytes>Payload::vb_max ||
           !on_device(g->indices,device_.Get()) || !on_device(g->vertices,device_.Get()))return Result::invalid;
        D3D11_BUFFER_DESC ib{},vb{};
        g->indices->GetDesc(&ib);g->vertices->GetDesc(&vb);
        if(ib.BindFlags!=D3D11_BIND_INDEX_BUFFER || vb.BindFlags!=D3D11_BIND_VERTEX_BUFFER ||
           ib.MiscFlags || vb.MiscFlags || u64(g->index_offset)+g->index_bytes>ib.ByteWidth ||
           u64(g->vertex_offset)+g->vertex_bytes>vb.ByteWidth)return Result::invalid;
    }
    const ExtraRange extra[]={g?g->morph:ExtraRange{},g?g->cb1:ExtraRange{},g?g->cb4:ExtraRange{}};
    for(unsigned i=0;i<3;++i){
        const auto &a=extra[i];
        if(!a.buffer && !a.bytes && !a.offset && !a.revision)continue;
        if(!a.bytes || a.bytes>(i?Payload::extra_max:Payload::morph_max) ||
           !on_device(a.buffer,device_.Get()))return Result::invalid;
        D3D11_BUFFER_DESC d{};a.buffer->GetDesc(&d);
        if(d.BindFlags!=UINT(i?D3D11_BIND_CONSTANT_BUFFER:D3D11_BIND_VERTEX_BUFFER) ||
           d.MiscFlags || u64(a.offset)+a.bytes>d.ByteWidth || (i && ((a.offset|a.bytes)%16)))return Result::invalid;
    }
    const UINT begin=s.first_constant*16;
    D3D11_BOX box{begin,0,0,begin+Payload::cb_size,1,1};
    // A replay of the same command list can overwrite this scratch buffer,
    // never a previously submitted staging snapshot.
    c->CopySubresourceRegion1(free->channels[0].intermediate.Get(),0,0,0,0,source,0,&box,0);
    if(g){
        D3D11_BOX ib{g->index_offset,0,0,g->index_offset+g->index_bytes,1,1};
        D3D11_BOX vb{g->vertex_offset,0,0,g->vertex_offset+g->vertex_bytes,1,1};
        c->CopySubresourceRegion1(free->channels[1].intermediate.Get(),0,0,0,0,g->indices,0,&ib,0);
        c->CopySubresourceRegion1(free->channels[2].intermediate.Get(),0,0,0,0,g->vertices,0,&vb,0);
    }
    free->index_bytes=g?g->index_bytes:0;free->vertex_bytes=g?g->vertex_bytes:0;
    free->index_revision=g?g->index_revision:0;free->vertex_revision=g?g->vertex_revision:0;
    for(unsigned i=0;i<3;++i)if(extra[i].buffer){
        const auto &a=extra[i];
        D3D11_BOX range{a.offset,0,0,a.offset+a.bytes,1,1};
        c->CopySubresourceRegion1(free->channels[i+3].intermediate.Get(),0,0,0,0,a.buffer,0,&range,0);
    }
    free->morph_bytes=extra[0].bytes;free->cb1_bytes=extra[1].bytes;free->cb4_bytes=extra[2].bytes;
    free->morph_revision=extra[0].revision;free->cb1_revision=extra[1].revision;free->cb4_revision=extra[2].revision;
    free->source=s;free->state=State::recording;
    batch_=s.batch;record_frame_=s.frame;draw_=s.draw;sealed_=false;
    return Result::ok;
}
Result AsyncPose::seal(ID3D11DeviceContext1 *c,u64 batch,ID3D11CommandList *list) noexcept {
    Guard lock(gate_);if(!lock.held)return Result::busy;
    if(disabled_)return Result::disabled;
    if(!device_)return Result::off;
    if(c!=deferred_.Get() || !on_device(list,device_.Get()))return Result::invalid;
    if(!batch || batch!=batch_) return Result::stale;
    if(sealed_)return Result::replay;
    for(auto &s:slots_) if(s.list.Get()==list)return Result::wrong_list;
    bool found=false;
    for(auto &s:slots_)if(s.state==State::recording && s.source.batch==batch){
        s.list=list;s.state=State::sealed;found=true;
    }
    sealed_=true;
    return found?Result::ok:Result::no_data;
}
void AsyncPose::remove(u64 batch) noexcept {
    for(auto &s:slots_) if(s.state!=State::free && s.source.batch==batch){
        if(s.state==State::submitted)s.discarded=true;
        else s.clear();
    }
    if(batch==batch_)sealed_=true;
}
Result AsyncPose::after_execute(ID3D11DeviceContext *c,ID3D11CommandList *list,u64 batch,
                               u64 execution,u64 frame,Domain current) noexcept {
    Guard lock(gate_);if(!lock.held)return Result::busy;
    if(disabled_)return Result::disabled;
    if(!device_)return Result::off;
    if(c!=immediate_.Get() || !list || !batch || !execution || !frame)return Result::invalid;
    if(execution<=execution_)return Result::replay;
    bool found=false;
    for(auto &s:slots_)if(s.source.batch==batch){
        if(s.state==State::submitted)return Result::replay;
        if(s.state!=State::sealed)return Result::unsubmitted;
        if(s.list.Get()!=list)return Result::wrong_list;
        const auto origin=s.source.frame;
        if(batch<=submitted_batch_ || !domain_.same(current) || frame<frame_ || frame<origin || frame-origin>age_){
            remove(batch);return Result::stale;
        }
        found=true;
    }
    if(!found)return Result::no_data;
    if(FAILED(device_->GetDeviceRemovedReason())){disabled_=true;return Result::disabled;}
    for(auto &s:slots_)if(s.source.batch==batch){
        // Called synchronously after the real Submit, on its immediate lane.
        const UINT sizes[]={Payload::cb_size,s.index_bytes,s.vertex_bytes,s.morph_bytes,s.cb1_bytes,s.cb4_bytes};
        for(unsigned i=0;i<6;++i)if(sizes[i]){
            const D3D11_BOX box{0,0,0,sizes[i],1,1};
            c->CopySubresourceRegion(s.channels[i].staging.Get(),0,0,0,0,s.channels[i].intermediate.Get(),0,&box);
        }
        s.execution=execution;s.submitted=frame;s.state=State::submitted;s.list.Reset();
    }
    frame_=frame;execution_=execution;submitted_batch_=batch;
    return Result::ok;
}
Result AsyncPose::try_read(ID3D11DeviceContext *c,u64 frame,Domain current,HistoricalPose &out,Payload &bytes) noexcept {
    Guard lock(gate_);if(!lock.held)return Result::busy;
    if(disabled_)return Result::disabled;
    if(!device_)return Result::off;
    if(c!=immediate_.Get() || !frame)return Result::invalid;
    if(frame<frame_)return Result::stale;
    frame_=frame;
    Slot *candidate=nullptr;
    for(auto &s:slots_){
        if(s.state==State::free)continue;
        if(!domain_.same(current) || (frame>=s.source.frame && frame-s.source.frame>age_)){
            if(s.state==State::submitted)s.discarded=true;
            else {if(s.source.batch==batch_)sealed_=true;s.clear();continue;}
        }
        if(s.state==State::submitted && (!candidate || earlier(s.source,candidate->source)))candidate=&s;
    }
    if(!candidate)return Result::no_data;
    auto &s=*candidate;
    if(frame<=s.submitted || delivery_==frame)return Result::pending;
    delivery_=frame;
    // Each enabled channel is tried once. Do not expose a partial snapshot.
    const UINT sizes[]={Payload::cb_size,s.index_bytes,s.vertex_bytes,s.morph_bytes,s.cb1_bytes,s.cb4_bytes};
    D3D11_MAPPED_SUBRESOURCE mapped[6]{};
    auto release=[&](){
        for(unsigned i=0;i<6;++i)if(mapped[i].pData)c->Unmap(s.channels[i].staging.Get(),0);
    };
    for(unsigned i=0;i<6;++i)if(sizes[i]){
        auto hr=c->Map(s.channels[i].staging.Get(),0,D3D11_MAP_READ,D3D11_MAP_FLAG_DO_NOT_WAIT,&mapped[i]);
        if(FAILED(hr)||!mapped[i].pData){
            if(SUCCEEDED(hr))c->Unmap(s.channels[i].staging.Get(),0);
            mapped[i].pData=nullptr;
            release();
            if(hr==DXGI_ERROR_WAS_STILL_DRAWING)return Result::pending;
            disabled_=true;
            return Result::disabled;
        }
    }
    if(s.discarded){release();s.clear();return Result::stale;}
    HistoricalPose history{s.source,s.execution,s.submitted,frame,{}};
    history.index_bytes=s.index_bytes;history.vertex_bytes=s.vertex_bytes;
    history.index_revision=s.index_revision;history.vertex_revision=s.vertex_revision;
    history.morph_bytes=s.morph_bytes;history.cb1_bytes=s.cb1_bytes;history.cb4_bytes=s.cb4_bytes;
    history.morph_revision=s.morph_revision;history.cb1_revision=s.cb1_revision;history.cb4_revision=s.cb4_revision;
    unsigned char *ptrs[]={bytes.constants.data(),bytes.indices.data(),bytes.vertices.data(),
                           bytes.morph.data(),bytes.cb1.data(),bytes.cb4.data()};
    for(unsigned i=0;i<6;++i)if(sizes[i])std::memcpy(ptrs[i],mapped[i].pData,sizes[i]);
    release();
    history.decoded=s.source.buffer_generation && decode(s.source.shader,bytes.constants.data(),
        sizeof(ObjectPose),s.source.used_joints,history.value);
    s.clear();
    out=history;
    return Result::ok;
}
Result AsyncPose::abandon(u64 batch) noexcept {
    Guard lock(gate_);if(!lock.held)return Result::busy;
    if(!batch || batch>batch_)return Result::invalid;
    remove(batch);return Result::ok;
}
Result AsyncPose::retire() noexcept {
    Guard lock(gate_);if(!lock.held)return Result::busy;
    disabled_=true;
    for(auto &s:slots_){s.clear();for(auto &a:s.channels){a.intermediate.Reset();a.staging.Reset();}}
    deferred_.Reset();immediate_.Reset();device_.Reset();
    return Result::ok;
}
bool fingerprint(const HistoricalPose &sample,const Payload &bytes,Digests &out) noexcept {
    if(!sample.execution || sample.read_frame<=sample.submitted_frame ||
        sample.index_bytes>Payload::ib_max || sample.vertex_bytes>Payload::vb_max ||
        sample.morph_bytes>Payload::morph_max || sample.cb1_bytes>Payload::extra_max ||
        sample.cb4_bytes>Payload::extra_max)return false;
    Digests result{};
    auto sha=[](const void *p,u32 size,Digests::Digest &hash){
        return !size || BCryptHash(BCRYPT_SHA256_ALG_HANDLE,nullptr,0,(PUCHAR)p,size,hash.data(),32)>=0;
    };
    if(!sha(bytes.constants.data(),Payload::cb_size,result.constants) ||
       !sha(bytes.indices.data(),sample.index_bytes,result.indices) ||
       !sha(bytes.vertices.data(),sample.vertex_bytes,result.vertices) ||
       !sha(bytes.morph.data(),sample.morph_bytes,result.morph) ||
       !sha(bytes.cb1.data(),sample.cb1_bytes,result.cb1) ||
       !sha(bytes.cb4.data(),sample.cb4_bytes,result.cb4))return false;
    out=result;return true;
}
} // namespace ts4hp::history
