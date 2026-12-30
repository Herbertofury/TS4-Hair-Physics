#include "history_bridge.hpp"
#include "async_pose.hpp"
#include "sample_window.hpp"
#include "skin_identity.hpp"
#include "pose_parts.hpp"
#include "influence_stats.hpp"
#include <bcrypt.h>
#include <cstdio>
#include <memory>
#include <cstring>
#ifdef THP_CAPTURED_POSE
#include "../../include/hair/captured_pose.h"
#endif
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

};
Lane lanes[4];
SampleWindow window;
CaptureBudget budget;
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
    if(!window.due(time,r.ib.address,r.vb.address,r.index_count,r.shader))return false;
    Source proof{l->domain,time,r.batch,r.draw,r.creation,r.revision,r.mapped,r.unmapped,r.bound,
        0,r.first,r.count,r.shader,static_cast<D3D11_MAP>(r.mode),0,r.ordinal,r.index_count,r.index_width,r.morph_stride};
    proof.map_scope=r.map_scope;
    proof.shader_size=r.shader_size;
    proof.cas_layout=r.cas_layout;
    std::memcpy(proof.shader_digest,r.shader_digest,sizeof(proof.shader_digest));
    Geometry g{buffer(r.ib.address),buffer(r.vb.address),r.ib.revision,r.vb.revision,
        r.ib.offset,r.ib.bytes,r.vb.offset,r.vb.bytes,extra(r.morph),extra(r.cb1),extra(r.cb4)};
    if(!budget.reserve())return false;
    auto result=l->queue.record(l->recorder.Get(),buffer(r.cb),proof,&g);
    if(result==Result::ok){++queued;window.sampled(time,r.ib.address,r.vb.address,r.index_count,r.shader);return true;}
    budget.cancel();
    if(result==Result::invalid){++invalid;window.sampled(time,r.ib.address,r.vb.address,r.index_count,r.shader);}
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
    // One service thread owns this scratch. No allocation or hashing in draw.
    static std::array<unsigned char,Payload::vb_max/36*8> skin_scratch{};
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
                char reference[256]{};
                std::snprintf(reference,sizeof(reference),
                    "THP_SCOPE ordinal=%llu batch=%llu exec=%llu cb_created=%llu retained_map=%llu bind_after_unmap=%u current=0",
                    s.ordinal,s.batch,r.execution,s.buffer_generation,s.map_scope,unsigned(s.bound>s.unmapped));
                log(reference);
                size_t length=0;
                Digests::Digest weights{};
                const bool exact=s.cas_layout && skin_pattern(l.data->vertices.data(),r.vertex_bytes,
                    skin_scratch.data(),skin_scratch.size(),length) &&
                    BCryptHash(BCRYPT_SHA256_ALG_HANDLE,nullptr,0,skin_scratch.data(),
                        static_cast<ULONG>(length),weights.data(),32)>=0;
                char line[1280]{};
                static InfluenceScratch influence_scratch;
                InfluenceSummary stats;
                if(exact && influence_scratch.calculate(skin_scratch.data(),length,stats)){
                    std::snprintf(line,sizeof(line),
                        "THP_WEIGHTS ordinal=%llu batch=%llu exec=%llu joints=%u active=%u,%u,%u,%u sums=%u..%u ordered=%s sorted_rows=%s sorted_lanes=%s labels=%s",
                        s.ordinal,s.batch,r.execution,stats.joints,stats.count[0],stats.count[1],stats.count[2],stats.count[3],
                        stats.low,stats.high,Hex(stats.ordered).text,Hex(stats.sorted_rows).text,Hex(stats.sorted_lanes).text,Hex(stats.labels).text);
                    log(line);
                }
#ifdef THP_CAPTURED_POSE
                if(s.cas_layout && s.shader_size && r.vertex_bytes%36==0 && r.morph_bytes/16==r.vertex_bytes/36){
                    const auto &p=*l.data;
                    thp_captured_input_v1 input{s.shader,r.vertex_bytes/36,p.vertices.data(),p.morph.data(),
                        p.constants.data(),p.cb1.data(),p.cb4.data(),r.vertex_bytes,r.morph_bytes,
                        Payload::cb_size,r.cb1_bytes,r.cb4_bytes,s.shader_digest,s.shader_size,s.cas_layout};
                    thp_captured_stats_v1 result{};
                    const auto code=thp_captured_pose_v1(&input,&result);
                    std::snprintf(line,sizeof(line),
                        "THP_POSE ordinal=%llu batch=%llu exec=%llu rc=%u vs=%u vertices=%u palette=%llx digest=%llx current=0",
                        s.ordinal,s.batch,r.execution,code,result.stage,result.vertex_count,result.used_palette,result.digest);
                    log(line);
                    PartPose pose;
                    if(!code && exact && pose.load(p.constants.data(),Payload::cb_size,result.stage,result.used_palette)){
                        // Keep only compact diagnostics across sparse sampling
                        // windows. Never export the original pose or source data.
                        auto digest=[](void *v,ULONG bytes){
                            Digests::Digest out{};
                            if(BCryptHash(BCRYPT_SHA256_ALG_HANDLE,nullptr,0,
                               static_cast<PUCHAR>(v),bytes,out.data(),32)<0)out={};
                            return Hex(out);
                        };
                        const auto world=digest(pose.world.data(),48);
                        const auto joints=digest(pose.bones.data(),48*pose.distinct);
                        static PartWindow parts;
                        const auto links=parts.observe(l.device.Get(),s.frame,s.ordinal,pose);
                        std::snprintf(line,sizeof(line),
                            "THP_PART ordinal=%llu bucket=%llu transforms=%u same_world=%u peer=%llu shared=%u ties=%u world=%s joints=%s current=0 identity_unqualified=1",
                            s.ordinal,s.frame,pose.distinct,links.equal_world,links.peer,links.common,links.ties,world.text,joints.text);
                        log(line);
                    }
                }
#endif
                std::snprintf(line,sizeof(line),
                    "THP_HISTORY ordinal=%llu batch=%llu exec=%llu lane=%llu delay_ticks16=%llu vs=%u count=%u width=%u cb_offset=%u cb_owner=%llu mode=%u cb_sha=%s ib_bytes=%u index_sha=%s vb_bytes=%u vertex_sha=%s morph_stride=%u morph_bytes=%u morph_sha=%s cb1_bytes=%u cb1_sha=%s cb4_bytes=%u cb4_sha=%s current=0 identity_unqualified=1 weight_pattern=%s",
                    s.ordinal,s.batch,r.execution,s.domain.context,r.read_frame-s.frame,s.shader,s.index_count,s.index_width,
                    s.first_constant*16,s.buffer_generation,unsigned(s.mode),Hex(d.constants).text,
                    r.index_bytes,Hex(d.indices).text,r.vertex_bytes,Hex(d.vertices).text,s.morph_stride,r.morph_bytes,
                    Hex(d.morph).text,r.cb1_bytes,Hex(d.cb1).text,r.cb4_bytes,Hex(d.cb4).text,exact?Hex(weights).text:"unknown");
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
