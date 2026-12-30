#include "history_bridge.hpp"
#include "async_pose.hpp"
#include <cstdio>
#include <memory>
namespace ts4hp::capture {
using namespace history;
namespace {
struct Lane {
    std::atomic<void*> key{};
    std::atomic<unsigned> status{};
    ComPtr<ID3D11DeviceContext1> recorder;
    ComPtr<ID3D11DeviceContext> immediate;
    ComPtr<ID3D11Device> device;
    AsyncPose queue;
    Domain domain{};
    std::atomic<u64> last_read{};
    std::atomic_bool ready{};
    std::unique_ptr<Payload> data;
    HistoricalPose result{};
    std::atomic<u64> cooldown[512]{};
};
Lane lanes[4];
std::atomic<u64> queued{},invalid{},issued{},collected{},stale{};
u64 tick(){return GetTickCount64()/16+1;}
Lane *lookup(void *context,bool claim){
    for(auto &l:lanes){
        if(l.key.load()==context)return &l;
        void *empty=nullptr;
        if(!claim || !l.key.compare_exchange_strong(empty,context))continue;
        auto *c=static_cast<ID3D11DeviceContext*>(context);
        if(c->GetType()!=D3D11_DEVICE_CONTEXT_DEFERRED ||
           FAILED(c->QueryInterface(IID_PPV_ARGS(&l.recorder)))){
            l.status=3;return nullptr;
        }
        c->GetDevice(&l.device);
        if(!l.device || (l.device->GetCreationFlags()&D3D11_CREATE_DEVICE_SINGLETHREADED)){
            l.status=3;return nullptr;
        }
        l.device->GetImmediateContext(&l.immediate);
        const auto lane=u64(&l-lanes)+1;
        l.domain={lane,lane,1};
        l.status.store(1,std::memory_order_release);
        return &l;
    }
    return nullptr;
}
ID3D11Buffer *buffer(u64 id){return reinterpret_cast<ID3D11Buffer*>(id);}
ExtraRange extra(const Part &p){return {buffer(p.address),p.revision,p.offset,p.bytes};}
struct Hex {
    char text[65]{};
    explicit Hex(const Digests::Digest &d){
        constexpr char alphabet[]="0123456789abcdef";
        for(size_t i=0;i<32;++i){text[2*i]=alphabet[d[i]>>4];text[2*i+1]=alphabet[d[i]&15];}
    }
};
}
bool record(void *context,const Request &r) noexcept {
    if(!context || queued.load()>=256 || !r.cb || !r.ib.address || !r.vb.address ||
       !r.index_count || !r.index_width || r.count!=192)return false;
    auto *l=lookup(context,true);
    if(!l || l->status.load(std::memory_order_acquire)!=2)return false;
    const auto time=tick();
    const auto hash=(r.index_count^(r.ib.address>>4)^(r.vb.address>>12)^r.shader)%std::size(l->cooldown);
    if(time<l->cooldown[hash].load())return false;
    Source proof{l->domain,time,r.batch,r.draw,r.creation,r.revision,r.mapped,r.unmapped,r.bound,
        0,r.first,r.count,r.shader,static_cast<D3D11_MAP>(r.mode),0,r.ordinal,r.index_count,r.index_width,r.morph_stride};
    Geometry g{buffer(r.ib.address),buffer(r.vb.address),r.ib.revision,r.vb.revision,
        r.ib.offset,r.ib.bytes,r.vb.offset,r.vb.bytes,extra(r.morph),extra(r.cb1),extra(r.cb4)};
    auto result=l->queue.record(l->recorder.Get(),buffer(r.cb),proof,&g);
    if(result==Result::ok){++queued;l->cooldown[hash]=time+(r.shader==5634?3600:240);return true;}
    if(result==Result::invalid){++invalid;l->cooldown[hash]=time+120;}
    return false;
}
void seal(void *context,u64 batch,void *list) noexcept {
    auto *l=lookup(context,false);
    if(!l || l->status.load()!=2)return;
    if(!list || l->queue.seal(l->recorder.Get(),batch,static_cast<ID3D11CommandList*>(list))!=Result::ok)
        l->queue.abandon(batch);
}
void executed(void *immediate,void *list,u64 batch,u64 serial) noexcept {
    auto time=tick();
    for(auto &l:lanes){
        if(l.status.load()!=2 || l.immediate.Get()!=immediate)continue;
        auto *c=l.immediate.Get();
        if(batch && list && serial){
            auto rc=l.queue.after_execute(c,static_cast<ID3D11CommandList*>(list),batch,serial,time,l.domain);
            if(rc==Result::ok)++issued;
            else if(rc==Result::busy)l.queue.abandon(batch);
        }
        if(l.ready.load() || l.last_read.exchange(time)==time)continue;
        auto result=l.queue.try_read(c,time,l.domain,l.result,*l.data);
        if(result==Result::ok){++collected;l.ready.store(true,std::memory_order_release);}
        else if(result==Result::stale)++stale;
    }
}
void service(void(*log)(const char*),bool stopping) noexcept {
    static unsigned ticks=0;
    for(auto &l:lanes){
        if(l.status.load()==1 && !stopping){
            l.data.reset(new(std::nothrow) Payload);
            const bool ok=l.data && l.queue.prepare(true,l.recorder.Get(),l.immediate.Get(),l.domain,45,true);
            l.status.store(ok?2:3,std::memory_order_release);
            log(ok?"THP_HISTORY_READY":"THP_HISTORY_UNSUPPORTED");
        }
        if(l.ready.load(std::memory_order_acquire)){
            Digests d{};
            const auto &r=l.result;
            const auto &s=r.source;
            if(fingerprint(r,*l.data,d)){
                char line[1024]{};
                std::snprintf(line,sizeof(line),
                    "THP_HISTORY ordinal=%llu batch=%llu exec=%llu lane=%llu delay_ticks16=%llu vs=%u count=%u width=%u cb_offset=%u cb_owner=%llu mode=%u cb_sha=%s ib_bytes=%u index_sha=%s vb_bytes=%u vertex_sha=%s morph_stride=%u morph_bytes=%u morph_sha=%s cb1_bytes=%u cb1_sha=%s cb4_bytes=%u cb4_sha=%s current=0 identity_unqualified=1",
                    s.ordinal,s.batch,r.execution,s.domain.context,r.read_frame-s.frame,s.shader,s.index_count,s.index_width,
                    s.first_constant*16,s.buffer_generation,unsigned(s.mode),Hex(d.constants).text,
                    r.index_bytes,Hex(d.indices).text,r.vertex_bytes,Hex(d.vertices).text,s.morph_stride,r.morph_bytes,
                    Hex(d.morph).text,r.cb1_bytes,Hex(d.cb1).text,r.cb4_bytes,Hex(d.cb4).text);
                log(line);
            }
            l.ready.store(false,std::memory_order_release);
        }
        if(stopping && l.status.exchange(3)==2)l.queue.retire();
    }
    if(stopping || ++ticks%80==0){
        char line[256]{};
        std::snprintf(line,sizeof(line),"THP_HISTORY_STATUS queued=%llu executed=%llu collected=%llu invalid=%llu stale=%llu",
            queued.load(),issued.load(),collected.load(),invalid.load(),stale.load());
        log(line);
    }
}
} // namespace ts4hp::capture
