// Standalone observer for an explicitly opted-in in-process mod.
// SDK C vtables give the typed method addresses. No TS4 layouts are used.
#define CINTERFACE
#define D3D11_NO_HELPERS
#define COBJMACROS
#include <windows.h>
#include <d3d11_1.h>
#include <bcrypt.h>
#include <MinHook.h>
#include "observer_api.h"
#include "history_bridge.hpp"
#include "../post_skin/stage_catalog.hpp"
#include <atomic>
#include <algorithm>
#include <cstdio>
#include <filesystem>
#include <string>
#include <vector>
namespace {
namespace fs=std::filesystem;
using u64=uint64_t;
using u32=uint32_t;
using C=ID3D11DeviceContext;
using C1=ID3D11DeviceContext1;
using D=ID3D11Device;
using B=ID3D11Buffer;
using R=ID3D11Resource;
using List=ID3D11CommandList;
using Vs=ID3D11VertexShader;
thread_local bool replaying=false;
std::atomic_uint phase{},line_count{};
std::atomic_uint64_t whole{},ranged{},invalid_range{},unmapped{},updates1{},map_types[5]{};
std::atomic_uint64_t seq{1},draws{},deferred{},batches{},executed{},uploads{},maps{},filtered{},accepted{},loss{},hash_budget{};
HANDLE output=INVALID_HANDLE_VALUE,done=nullptr,worker=nullptr;
struct Line {std::atomic_bool ready{}; char value[768]{};};
Line lines[1024];
template<class... T> void report(const char *format,T... args) noexcept {
    if(output==INVALID_HANDLE_VALUE||line_count.load()>=std::size(lines))return;
    auto i=line_count++;
    if(i>=std::size(lines))return;
    auto &line=lines[i];
    std::snprintf(line.value,sizeof(line.value),format,args...);
    line.ready.store(true,std::memory_order_release);
}
void write_line(const char *str){
    DWORD n{};
    WriteFile(output,str,static_cast<DWORD>(std::strlen(str)),&n,nullptr);
    WriteFile(output,"\r\n",2,&n,nullptr);
}
DWORD WINAPI drain(void*){
    size_t i=0;
    for(unsigned tick=0;;++tick){
#ifdef THP_HISTORY
        const bool finish=WaitForSingleObject(done,25)!=WAIT_TIMEOUT;
        replaying=true;
        ts4hp::capture::service(write_line,finish);
        replaying=false;
#else
        const bool finish=WaitForSingleObject(done,250)!=WAIT_TIMEOUT;
#endif
        while(i<std::size(lines)&&lines[i].ready.load(std::memory_order_acquire)){
            write_line(lines[i++].value);
        }
        if(finish||tick%8==0) {
            char s[512]{};
            std::snprintf(s,sizeof(s),"THP_HEALTH status=%u indexed=%llu deferred=%llu filtered=%llu finish=%llu executed=%llu updates=%llu maps=%llu pose=%llu loss=%llu whole=%llu ranged=%llu invalid_range=%llu updates1=%llu unmapped=%llu map_types=%llu,%llu,%llu,%llu,%llu",
                phase.load(),draws.load(),deferred.load(),filtered.load(),batches.load(),executed.load(),uploads.load(),maps.load(),accepted.load(),loss.load(),whole.load(),ranged.load(),invalid_range.load(),updates1.load(),unmapped.load(),
                map_types[0].load(),map_types[1].load(),map_types[2].load(),map_types[3].load(),map_types[4].load());
            write_line(s);
        }
        if(finish)break;
    }
    FlushFileBuffers(output);
    CloseHandle(output);
    return 0;
}
struct Digest {char text[65]{};};
Digest sha(const void *p,size_t size) {
    Digest digest{};
    if(!p||!size||size>128*1024*1024)return digest;
    UCHAR raw[32]{};
    if(BCryptHash(BCRYPT_SHA256_ALG_HANDLE,nullptr,0,(PUCHAR)p,static_cast<ULONG>(size),raw,32)<0)return digest;
    constexpr char hex[]="0123456789abcdef";
    for(int i=0;i<32;++i){digest.text[2*i]=hex[raw[i]>>4];digest.text[2*i+1]=hex[raw[i]&15];}
    return digest;
}
struct Handle {
    HANDLE h=INVALID_HANDLE_VALUE;
    ~Handle(){if(h && h!=INVALID_HANDLE_VALUE) CloseHandle(h);}
};
struct View {
    void *ptr{};
    ~View(){if(ptr)UnmapViewOfFile(ptr);}
};
bool pinned(HANDLE file,const char *hash){
    LARGE_INTEGER size{};
    if(!GetFileSizeEx(file,&size)||size.QuadPart<=0||size.QuadPart>128*1024*1024)return false;
    Handle map{CreateFileMappingW(file,nullptr,PAGE_READONLY,0,0,nullptr)};
    if(!map.h)return false;
    View bytes{MapViewOfFile(map.h,FILE_MAP_READ,0,0,0)};
    return _stricmp(sha(bytes.ptr,static_cast<size_t>(size.QuadPart)).text,hash)==0;
}
bool game_ok(){
#ifdef THP_WARP_TEST
    return true;
#else
    wchar_t path[MAX_PATH]{};
    if(!GetModuleFileNameW(nullptr,path,MAX_PATH)||_wcsicmp(fs::path(path).filename().c_str(),L"TS4_x64.exe"))return false;
    Handle file{CreateFileW(path,GENERIC_READ,FILE_SHARE_READ,nullptr,OPEN_EXISTING,FILE_ATTRIBUTE_NORMAL,nullptr)};
    return pinned(file.h,"78222AEEE942128060CF769986AD7EBD607BF626CE14FEDA03C586EE51E7A44F");
#endif
}
bool open_output(const wchar_t *arg,HMODULE self){
    if(!arg)return true;
    wchar_t path[MAX_PATH]{};
    auto n=GetModuleFileNameW(self,path,MAX_PATH);
    if(!n || n>=MAX_PATH)return false;
    const fs::path log(arg);
#ifdef THP_WARP_TEST
    const auto dir=fs::path(path).parent_path();
#else
    const auto bin=fs::path(path).parent_path();
    const auto mods=bin.parent_path().parent_path();
    if(bin.filename()!=L"Native"||bin.parent_path().filename()!=L"TS4HairPhysics"||mods.filename()!=L"Mods")return false;
    const auto dir=mods.parent_path()/L"TS4HairPhysics";
#endif
    if(!log.is_absolute() || _wcsicmp(log.parent_path().c_str(),dir.c_str())!=0)return false;
    const auto name=log.filename().wstring();
    const auto prefix=L"TS4HairPhysics-"+std::to_wstring(GetCurrentProcessId())+L"-";
    if(name.rfind(prefix,0)!=0 || name.size()<=prefix.size()+4 || name.size()>prefix.size()+24 ||
       name.substr(name.size()-4)!=L".log" || name.find_first_not_of(L"0123456789",prefix.size())!=name.size()-4)return false;
    for(auto d=dir;d!=d.root_path();d=d.parent_path()){
        const auto attrs=GetFileAttributesW(d.c_str());
        if(attrs==INVALID_FILE_ATTRIBUTES||!(attrs&FILE_ATTRIBUTE_DIRECTORY)||(attrs&FILE_ATTRIBUTE_REPARSE_POINT))return false;
    }
    output=CreateFileW(arg,GENERIC_WRITE,FILE_SHARE_READ,nullptr,CREATE_NEW,FILE_FLAG_OPEN_REPARSE_POINT,nullptr);
    return output!=INVALID_HANDLE_VALUE;
}
struct Buffer {
    u64 id{},generation{},mask{};
    u32 size{},role{},usage{},kind{};
    Digest hash{};
    u64 lifetime{},owner{},unmap{};
    u32 left{},right{},mode{},slot{UINT32_MAX};
};
template<class T,size_t N> struct Cache {
    struct Slot {std::atomic_flag lock=ATOMIC_FLAG_INIT;std::atomic_bool lost{};T data{};};
    Slot entries[N]{};
    template<class F> void visit(u64 id,F fn){
        if(!id)return;
        auto &e=entries[((id>>4)^(id>>16)^(id>>24))%N];
        if(e.lock.test_and_set(std::memory_order_acquire)){e.lost=true;++loss;return;}
        if(e.lost.exchange(false))e.data={};
        fn(e.data);
        e.lock.clear(std::memory_order_release);
    }
    T get(u64 id){
        T value{};
        visit(id,[&](T &r){if(r.id==id)value=r;});
        return value;
    }
    void put(T value){visit(value.id,[&](T &r){r=value;});}
};
struct Stage {u64 id{};u32 ref{};Digest hash{};u32 bytes{};};
struct Layout {u64 id{},serial{};char text[476]{};};
Cache<Layout,2048> layouts;
struct Batch {u64 id{},serial{},samples{},events{},historical{};};
Cache<Buffer,32768> buffers;
Cache<Stage,8192> stages;
Cache<Batch,1024> lists;
struct ConstantBinding {
    u64 id{},lifetime{},offset{},length{};
    bool ranged{},valid{};u64 serial{};
};
constexpr size_t max_upload=1024*1024;
struct CpuRange {
    std::atomic_flag busy=ATOMIC_FLAG_INIT;
    u64 revision{};
    unsigned char data[max_upload];
};
CpuRange payloads[16];
struct Context {
    u64 captured{};
#ifdef THP_HISTORY
    // Retain only current binding references, never mapped source pointers.
    static constexpr unsigned rings=4;
    B *bound[6+rings]{};
    // A successful map starts a new recording-local reference interval,
    // including rings created before script startup. This token intentionally
    // has a separate namespace from creation, draw and actor generations.
    u64 ring_map[rings]{};
    unsigned next_ring{};
    void mapped_ring(B *buffer,u64 revision){
        // Intervening writes for scales or light constants must not evict
        // a live object slice. Bounded eviction only loses diagnostics.
        unsigned i=0;
        while(i<rings && bound[6+i]!=buffer)++i;
        if(i==rings)i=next_ring++%rings;
        retain(6+i,buffer);
        ring_map[i]=revision;
    }
    u64 scope(const Buffer &b) const {
        if(!bound[0] || !b.generation || b.generation>=b.unmap || b.unmap>=cb.serial)return 0;
        for(unsigned i=0;i<rings;++i)
            if(bound[6+i]==bound[0] && ring_map[i]==b.generation)return ring_map[i];
        return 0;
    }
    void retire_rings(){
        for(unsigned i=0;i<rings;++i){ring_map[i]=0;retain(6+i,nullptr);}
        next_ring=0;
    }
    void retain(unsigned i,B *b){
        if(bound[i]==b)return;
        if(b)ID3D11Buffer_AddRef(b);
        if(bound[i])ID3D11Buffer_Release(bound[i]);
        bound[i]=b;
    }
    void release(){retire_rings();for(unsigned i=0;i<6;++i)retain(i,nullptr);}
#else
    void retain(unsigned,B*){}
    void release(){}
#endif
    std::atomic_uintptr_t key{};
    u64 batch{},sampled{},events{},vs{},vb{},ib{};
    u32 width{},stride{},vo{},io{};
    ConstantBinding cb{},cb1{},cb4{};
    u64 morph{},layout{}; u32 morph_stride{},morph_offset{};
    void reset(){release();captured=0;batch=sampled=events=vs=vb=ib=0;stride=vo=io=width=0;cb=cb1=cb4={};morph=layout=0;morph_stride=morph_offset=0;}
};
Context contexts[128]{};
Context *state(C *ctx){
    const auto key=reinterpret_cast<uintptr_t>(ctx);
    size_t slot=(key>>6)%std::size(contexts);
    for(unsigned i=0;i<16;++i){
        auto &s=contexts[(slot+i)%std::size(contexts)];
        uintptr_t empty=0;
        if(s.key.load()==key || s.key.compare_exchange_strong(empty,key))return &s;
    }
    ++loss;return nullptr;
}
void remember(B *buf,const D3D11_BUFFER_DESC &desc,const void *data,u32 kind,C *ctx=nullptr,
              UINT left=0,UINT right=0,UINT mode=0){
    const u64 key=reinterpret_cast<u64>(buf);
    Buffer b{key,seq++,0,desc.ByteWidth,desc.BindFlags,UINT(desc.Usage),kind,{}};
    b.owner=reinterpret_cast<u64>(ctx);
    b.lifetime=kind==1?b.generation:buffers.get(key).lifetime;
#ifdef THP_HISTORY
    if(kind==4 && desc.BindFlags==D3D11_BIND_CONSTANT_BUFFER && desc.ByteWidth==65536 &&
       (mode==D3D11_MAP_WRITE_DISCARD || mode==D3D11_MAP_WRITE_NO_OVERWRITE)){
        if(auto *s=state(ctx)){
            s->mapped_ring(buf,b.generation);
        }
    }
#endif
    b.mode=mode;
    b.left=left;b.right=right?right:b.size;
    if(data && !left && b.right==b.size && b.size<=max_upload) {
        if(b.role==D3D11_BIND_INDEX_BUFFER && b.size>=120 && hash_budget.fetch_add(b.size)<96ull*1024*1024)
            b.hash=sha(data,b.size);
        if(b.role==D3D11_BIND_VERTEX_BUFFER && b.size%36==0 && hash_budget.fetch_add(b.size)<96ull*1024*1024) {
            auto *p=static_cast<const uint8_t*>(data);
            bool valid=true;
            for(size_t i=0;i<b.size && valid;i+=36)for(unsigned k=0;k<4;++k)if(p[i+28+k]){
                auto joint=p[i+24+k];
                if(joint>=60){valid=false;break;}
                b.mask|=u64{1}<<joint;
            }
            if(!valid)b.mask=0;
        }
    }
    if(data && b.role==D3D11_BIND_CONSTANT_BUFFER && b.right<=b.size && b.right>=left &&
        b.right-left>=sizeof(ts4hp::ObjectPose) && b.right-left<=max_upload){
        b.slot=static_cast<UINT>(uploads++%std::size(payloads));
        auto &p=payloads[b.slot];
        if(!p.busy.test_and_set(std::memory_order_acquire)){
            std::memcpy(p.data,data,b.right-left);
            p.revision=b.generation;
            p.busy.clear(std::memory_order_release);
        }else ++loss;
    }
    buffers.put(b);
}
void cpu(C *ctx,R *dst,UINT sub,const D3D11_BOX *box,const void *p,u32 kind,UINT mode=0){
    if(!dst || sub)return;
    D3D11_RESOURCE_DIMENSION type{};
    ID3D11Resource_GetType(dst,&type);
    if(type!=D3D11_RESOURCE_DIMENSION_BUFFER)return;
    auto *buf=reinterpret_cast<B*>(dst);
    D3D11_BUFFER_DESC desc{};
    ID3D11Buffer_GetDesc(buf,&desc);
    if(kind==4 && desc.BindFlags==D3D11_BIND_CONSTANT_BUFFER){
        ++maps;
        if(mode>=1 && mode<=5)++map_types[mode-1];
    }
    if(box && (box->left>=box->right || box->right>desc.ByteWidth ||
            box->top || box->bottom!=1 || box->front || box->back!=1))p=nullptr;
    remember(buf,desc,p,kind,ctx,box?box->left:0,box?box->right:0,mode);
}
void end_map(C *c,R *dst,UINT sub){
    if(!dst || sub)return;
    const auto key=reinterpret_cast<u64>(dst);
    buffers.visit(key,[&](Buffer &b){
        if(b.id!=key || b.kind!=4 || b.owner!=reinterpret_cast<u64>(c))return;
        b.kind=5;b.unmap=seq++;
        if(b.role==D3D11_BIND_CONSTANT_BUFFER)++unmapped;
    });
}
void constants(C *c,UINT first,UINT n,B *const *buf,const UINT *starts,const UINT *lengths){
    if(!n||first>4)return;
    auto *s=state(c);if(!s)return;
    auto bind=[&](UINT slot,ConstantBinding &r){
    if(first>slot || slot-first>=n)return;
    r={};
    const auto i=slot-first;
    s->retain(slot==0?0:slot==1?4:5,buf?buf[i]:nullptr);
    r.serial=seq++;
    if(!buf||!buf[i])return;
    r.id=reinterpret_cast<u64>(buf[i]);
    D3D11_BUFFER_DESC desc{};
    ID3D11Buffer_GetDesc(buf[i],&desc);
    auto b=buffers.get(r.id);
    r.lifetime=b.lifetime;
    r.ranged=starts||lengths;
    if(!slot){if(r.ranged)++ranged;else ++whole;}
    // D3D11.1 first/count are measured in 16-byte shader constants.
    r.offset=starts?u64(starts[i])*16:0;
    r.length=lengths?u64(lengths[i])*16:std::min<u64>(desc.ByteWidth,65536);
    r.valid=desc.BindFlags==D3D11_BIND_CONSTANT_BUFFER && r.length && r.length<=65536 &&
        r.offset+r.length<=desc.ByteWidth && (!r.ranged || (starts && lengths &&
        (starts[i]%16==0) && (lengths[i]%16==0)));
    if(!r.valid)++invalid_range;
    };
    bind(0,s->cb);bind(1,s->cb1);bind(4,s->cb4);
}
bool resolve(C *c,const ConstantBinding &binding,const Buffer &b,u32 stage,u64 mask,ts4hp::ObjectPose &pose){
    if(!binding.valid || !binding.lifetime || binding.lifetime!=b.lifetime ||
       !stage || !mask || b.role!=D3D11_BIND_CONSTANT_BUFFER || b.id!=binding.id ||
       (b.kind!=1 && b.kind!=2 && b.kind!=3) || (b.kind!=1 && b.owner!=reinterpret_cast<u64>(c)) ||
       binding.length<sizeof(pose) || binding.offset<b.left || binding.offset+sizeof(pose)>b.right ||
       b.slot>=std::size(payloads))return false;
    auto &p=payloads[b.slot];
    if(p.busy.test_and_set(std::memory_order_acquire)){++loss;return false;}
    bool ok=p.revision==b.generation && ts4hp::decode(stage,p.data+(binding.offset-b.left),sizeof(pose),mask,pose);
    p.busy.clear(std::memory_order_release);
    return ok;
}
std::atomic_uint64_t seen[4096]{};
void draw(C *ctx,u32 count,u32 instances,u32 first,int base,u32 start){
    const auto number=++draws;
    auto *s=state(ctx);
    if(!s)return;
    const bool def=ID3D11DeviceContext_GetType(ctx)==D3D11_DEVICE_CONTEXT_DEFERRED;
    if(def)++deferred;
    if(!s->batch)s->batch=seq++;
    ++s->events;
    if(s->stride!=36 || !s->vs || !count || !s->vb || !s->ib)return;
    ++filtered;
    auto ib=buffers.get(s->ib),vb=buffers.get(s->vb),cb=buffers.get(s->cb.id);
    auto vs=stages.get(s->vs);
#ifdef THP_HISTORY
    if(worker && def && instances==1 && !base && !start && s->width && s->cb.valid && s->cb.ranged &&
       s->cb.length==3072 && cb.kind==5 && cb.owner==reinterpret_cast<u64>(ctx) && cb.unmap &&
       (cb.mode==D3D11_MAP_WRITE_NO_OVERWRITE || cb.mode==D3D11_MAP_WRITE_DISCARD) &&
       s->bound[0] && s->bound[1] && s->bound[2]){
        using namespace ts4hp::capture;
        auto part=[&](unsigned i,u64 revision,u64 offset,u64 length){
            Part p{};
            if(!s->bound[i])return p;
            D3D11_BUFFER_DESC desc{};
            ID3D11Buffer_GetDesc(s->bound[i],&desc);
            if(offset>=desc.ByteWidth || length>desc.ByteWidth-offset)return p;
            return Part{reinterpret_cast<u64>(s->bound[i]),revision,UINT(offset),length?UINT(length):UINT(desc.ByteWidth-offset)};
        };
        Request r{};
        const auto layout=layouts.get(s->layout);
        constexpr char cas[]=
            "POSITION0:13@0+0:0:0,NORMAL0:28@0+8:0:0,TEXCOORD0:37@0+12:0:0,TEXCOORD1:37@0+16:0:0,"
            "BLENDINDICES0:30@0+20:0:0,BLENDWEIGHT0:28@0+24:0:0,TANGENT0:28@0+28:0:0,COLOR1:28@0+32:0:0,"
            "POSITION1:13@1+0:0:0,NORMAL1:28@1+8:0:0,COLOR0:28@1+12:0:0,";
        r.cas_layout=layout.serial && s->morph_stride==16 && !std::strcmp(layout.text,cas);
        r.shader_size=vs.bytes;
        std::memcpy(r.shader_digest,vs.hash.text,sizeof(r.shader_digest));
        r.batch=s->batch;r.ordinal=number;r.draw=seq++;
        r.creation=s->cb.lifetime;r.revision=cb.generation;
        r.map_scope=s->scope(cb);
        r.mapped=cb.generation;r.unmapped=cb.unmap;r.bound=s->cb.serial;
        r.first=UINT(s->cb.offset/16);r.count=UINT(s->cb.length/16);r.shader=vs.ref;r.mode=cb.mode;
        r.index_count=count;r.index_width=s->width;r.morph_stride=s->morph_stride;r.cb=s->cb.id;
        r.ib=part(1,ib.generation,s->io+u64(first)*s->width,u64(count)*s->width);
        r.vb=part(2,vb.generation,s->vo,0);
        if(s->morph_stride)r.morph=part(3,buffers.get(s->morph).generation,s->morph_offset,0);
        if(s->cb1.valid)r.cb1=part(4,buffers.get(s->cb1.id).generation,s->cb1.offset,s->cb1.length);
        if(s->cb4.valid)r.cb4=part(5,buffers.get(s->cb4.id).generation,s->cb4.offset,s->cb4.length);
        replaying=true;
        if(ts4hp::capture::record(ctx,r))++s->captured;
        replaying=false;
    }
#endif
    auto &last=seen[((s->ib>>4)^count^(s->vb>>8)^(s->vs>>12)^s->cb.offset^(cb.kind<<4))%std::size(seen)];
    auto prev=last.load();
    if((prev && number-prev<5000000) || !last.compare_exchange_strong(prev,number))return;
    ++s->sampled;
    Digest world{},skin{};
    ts4hp::ObjectPose candidate{};
    const bool decoded=resolve(ctx,s->cb,cb,vs.ref,vb.mask,candidate);
    if(decoded){
        world=sha(candidate.world.data(),64);skin=sha(candidate.skin.data(),2880);++accepted;
    }
    const auto ia=layouts.get(s->layout);
    const auto extra=buffers.get(s->morph);
    report("THP_BIND ordinal=%llu layout=%llu elements=%s morph=%llu:%u+%u/%u:%u cb1=%llu+%llu:%d cb4=%llu+%llu:%d",
        number,ia.serial,ia.text,extra.generation,s->morph_stride,s->morph_offset,extra.size,extra.kind,
        s->cb1.offset,s->cb1.length,int(s->cb1.valid),s->cb4.offset,s->cb4.length,int(s->cb4.valid));
    report("THP_DRAW ordinal=%llu batch=%llu deferred=%d count=%u instances=%u first=%u base=%d start=%u vs=%u sha=%s ib=%llu:%u+%u/%u:%u index_sha=%s vb=%llu:%u+%u/%u:%u cb=%llu:%u:%u cb_owner=%llu ranged=%d offset=%llu bytes=%llu range_valid=%d source=%u..%u map_type=%u mask=%llx pose_candidate=%d world=%s skin=%s identity_unqualified=1",
        number,s->batch,int(def),count,instances,first,base,start,vs.ref,vs.hash.text,
        ib.generation,s->width,s->io,ib.size,ib.kind,ib.hash.text,vb.generation,s->stride,s->vo,vb.size,vb.kind,
        cb.generation,cb.size,cb.kind,s->cb.lifetime,int(s->cb.ranged),s->cb.offset,s->cb.length,int(s->cb.valid),
        cb.left,cb.right,cb.mode,vb.mask,int(decoded),world.text,skin.text);
}
bool observing(){return !replaying && phase.load()==1;}
HRESULT STDMETHODCALLTYPE create_layout(D *d,const D3D11_INPUT_ELEMENT_DESC *e,UINT n,const void *bytes,SIZE_T length,ID3D11InputLayout **out);
template<int Lane> struct Call {
    static void STDMETHODCALLTYPE layout(C *c,ID3D11InputLayout *ia){
        if(observing())if(auto *s=state(c))s->layout=reinterpret_cast<u64>(ia);
        original.IASetInputLayout(c,ia);
    }
    static inline ID3D11DeviceContextVtbl original{};
    static inline ID3D11DeviceContext1Vtbl extended{};
    static void STDMETHODCALLTYPE cb1(C1 *ctx,UINT first,UINT n,B *const *buf,const UINT *offsets,const UINT *lengths) {
        if(observing())constants(reinterpret_cast<C *>(ctx),first,n,buf,offsets,lengths);
        const auto prior=replaying;replaying=true;
        extended.VSSetConstantBuffers1(ctx,first,n,buf,offsets,lengths);
        replaying=prior;
    }
    static void STDMETHODCALLTYPE update1(C1 *ctx,R *dst,UINT sub,const D3D11_BOX *box,const void *src,UINT pitch,UINT depth,UINT flags) {
        if(observing()){++updates1;cpu(reinterpret_cast<C *>(ctx),dst,sub,box,src,3);}
        const auto prior=replaying;replaying=true;
        extended.UpdateSubresource1(ctx,dst,sub,box,src,pitch,depth,flags);
        replaying=prior;
    }
    static void STDMETHODCALLTYPE unmap(C *ctx,R *dst,UINT sub) {
        if(observing())end_map(ctx,dst,sub);
        original.Unmap(ctx,dst,sub);
    }
    static void STDMETHODCALLTYPE copy(C *ctx,R *dst,R *src) {
        if(observing())cpu(ctx,dst,0,nullptr,nullptr,6);
        original.CopyResource(ctx,dst,src);
    }
    static void STDMETHODCALLTYPE region(C *ctx,R *dst,UINT sub,UINT x,UINT y,UINT z,R *src,UINT srcsub,const D3D11_BOX *box) {
        if(observing())cpu(ctx,dst,sub,nullptr,nullptr,6);
        original.CopySubresourceRegion(ctx,dst,sub,x,y,z,src,srcsub,box);
    }
    static void STDMETHODCALLTYPE region1(C1 *ctx,R *dst,UINT sub,UINT x,UINT y,UINT z,R *src,UINT srcsub,const D3D11_BOX *box,UINT flags) {
        if(observing())cpu(reinterpret_cast<C*>(ctx),dst,sub,nullptr,nullptr,6);
        extended.CopySubresourceRegion1(ctx,dst,sub,x,y,z,src,srcsub,box,flags);
    }
    static void STDMETHODCALLTYPE indexed(C *ctx,UINT n,UINT first,INT base) {
        if(observing())draw(ctx,n,1,first,base,0);
        original.DrawIndexed(ctx,n,first,base);
    }
    static void STDMETHODCALLTYPE instanced(C *ctx,UINT n,UINT instances,UINT first,INT base,UINT start) {
        if(observing())draw(ctx,n,instances,first,base,start);
        original.DrawIndexedInstanced(ctx,n,instances,first,base,start);
    }
    static void STDMETHODCALLTYPE vb(C *ctx,UINT first,UINT n,B *const *v,const UINT *strides,const UINT *offsets) {
        if(observing() && first<=1 && n)if(auto *s=state(ctx)){
            if(n>1-first){
                const auto i=1-first;
                s->retain(3,v?v[i]:nullptr);
                s->morph=v?reinterpret_cast<u64>(v[i]):0;
                s->morph_stride=strides?strides[i]:0;
                s->morph_offset=offsets?offsets[i]:0;
            }
            if(!first){
            s->retain(2,v?v[0]:nullptr);
            s->vb=v?reinterpret_cast<u64>(v[0]):0;s->stride=strides?strides[0]:0;s->vo=offsets?offsets[0]:0;
        }
        }
        original.IASetVertexBuffers(ctx,first,n,v,strides,offsets);
    }
    static void STDMETHODCALLTYPE ib(C *ctx,B *buf,DXGI_FORMAT format,UINT offset) {
        if(observing())if(auto *s=state(ctx)){
            s->retain(1,buf);
            s->ib=reinterpret_cast<u64>(buf);s->io=offset;s->width=format==DXGI_FORMAT_R16_UINT?2:format==DXGI_FORMAT_R32_UINT?4:0;
        }
        original.IASetIndexBuffer(ctx,buf,format,offset);
    }
    static void STDMETHODCALLTYPE vs(C *ctx,Vs *shader,ID3D11ClassInstance *const *instances,UINT n) {
        if(observing())if(auto *s=state(ctx))s->vs=reinterpret_cast<u64>(shader);
        original.VSSetShader(ctx,shader,instances,n);
    }
    static void STDMETHODCALLTYPE cb(C *ctx,UINT first,UINT n,B *const *buf) {
        if(observing())constants(ctx,first,n,buf,nullptr,nullptr);
        original.VSSetConstantBuffers(ctx,first,n,buf);
    }
    static void STDMETHODCALLTYPE update(C *ctx,R *dst,UINT sub,const D3D11_BOX *box,const void *src,UINT pitch,UINT depth) {
        if(observing())cpu(ctx,dst,sub,box,src,2);
        original.UpdateSubresource(ctx,dst,sub,box,src,pitch,depth);
    }
    static HRESULT STDMETHODCALLTYPE map(C *ctx,R *dst,UINT sub,D3D11_MAP mode,UINT flags,D3D11_MAPPED_SUBRESOURCE *mapped) {
        auto hr=original.Map(ctx,dst,sub,mode,flags,mapped);
        if(observing() && SUCCEEDED(hr))cpu(ctx,dst,sub,nullptr,nullptr,4,UINT(mode));
        return hr;
    }
    static void STDMETHODCALLTYPE clear(C *ctx) {
        if(observing())if(auto *s=state(ctx)){
            s->release();s->vs=s->vb=s->ib=s->layout=s->morph=0;s->cb=s->cb1=s->cb4={};s->stride=s->morph_stride=0;
        }
        original.ClearState(ctx);
    }
    static HRESULT STDMETHODCALLTYPE finish(C *ctx,BOOL restore,List **list){
        auto hr=original.FinishCommandList(ctx,restore,list);
        if(observing())if(auto *s=state(ctx)){
            if(SUCCEEDED(hr)&&list&&*list){
                ++batches;
                lists.put({reinterpret_cast<u64>(*list),s->batch,s->sampled,s->events,s->captured});
            }
#ifdef THP_HISTORY
            s->retire_rings();
            if(s->captured)ts4hp::capture::seal(ctx,s->batch,SUCCEEDED(hr)&&list?*list:nullptr);
#endif
            s->captured=0;
            if(!restore || FAILED(hr))s->reset();
            else {s->batch=s->events=s->sampled=0;}
        }
        return hr;
    }
    static void STDMETHODCALLTYPE execute(C *ctx,List *list,BOOL restore){
        const bool active=observing();
        const auto batch=active?lists.get(reinterpret_cast<u64>(list)):Batch{};
        const auto prior=replaying;
        replaying=true;
        original.ExecuteCommandList(ctx,list,restore);
#ifdef THP_HISTORY
        if(active && worker)ts4hp::capture::executed(ctx,list,batch.historical?batch.serial:0,batch.historical?seq++:0);
#endif
        replaying=prior;
        if(active){
            if(batch.serial){
                ++executed;
                if(batch.samples)report("THP_EXECUTED batch=%llu indexed=%llu samples=%llu restore=%d",
                    batch.serial,batch.events,batch.samples,int(restore));
            }
            if(!restore)if(auto *s=state(ctx))s->reset();
        }
    }
};
ID3D11DeviceVtbl methods{};
HRESULT STDMETHODCALLTYPE create_layout(D *d,const D3D11_INPUT_ELEMENT_DESC *e,UINT n,const void *bytes,SIZE_T length,ID3D11InputLayout **out){
    auto hr=methods.CreateInputLayout(d,e,n,bytes,length,out);
    if(observing() && SUCCEEDED(hr) && out && *out && e && n<=32){
        Layout desc{reinterpret_cast<u64>(*out),seq++,{}};
        for(UINT i=0;i<n;++i){
            auto &a=e[i];
            auto k=std::strlen(desc.text);
            auto size=sizeof(desc.text)-k;
            int written=std::snprintf(desc.text+k,size,"%.16s%u:%u@%u+%u:%u:%u,",
                a.SemanticName?a.SemanticName:"?",a.SemanticIndex,UINT(a.Format),a.InputSlot,
                a.AlignedByteOffset,UINT(a.InputSlotClass),a.InstanceDataStepRate);
            if(written<0||size_t(written)>=size){desc.text[0]=0;break;}
        }
        layouts.put(desc);
    }
    return hr;
}
HRESULT STDMETHODCALLTYPE buffer(D *d,const D3D11_BUFFER_DESC *desc,const D3D11_SUBRESOURCE_DATA *data,B **out) {
    auto hr=methods.CreateBuffer(d,desc,data,out);
    if(observing() && SUCCEEDED(hr) && desc && out && *out)remember(*out,*desc,data?data->pSysMem:nullptr,1);
    return hr;
}
HRESULT STDMETHODCALLTYPE vertex_shader(D *d,const void *bytes,SIZE_T n,ID3D11ClassLinkage *link,Vs **out) {
    auto hr=methods.CreateVertexShader(d,bytes,n,link,out);
    if(observing() && SUCCEEDED(hr) && out && *out && n<=65536) {
        auto hash=sha(bytes,n);
        stages.put({reinterpret_cast<u64>(*out),ts4hp::observed_stage(n,hash.text),hash,static_cast<u32>(n)});
    }
    return hr;
}
struct Device {
    D *d{}; C *immediate{},*deferred_ctx{};
    ~Device(){
        if(deferred_ctx)ID3D11DeviceContext_Release(deferred_ctx);
        if(immediate)ID3D11DeviceContext_Release(immediate);
        if(d)ID3D11Device_Release(d);
    }
};
struct Plan {
    struct Method {void *target{},*callback{};void **original{};const char *name{};};
    Method items[48]{};
    size_t n{};
    HMODULE module{};
    const unsigned char *image{};
    template<class F> bool add(F target,F callback,F &original,const char *name){
        auto *entry=reinterpret_cast<unsigned char *>(target);
        MEMORY_BASIC_INFORMATION info{};
        if(!entry || !VirtualQuery(entry,&info,sizeof(info)) || info.Type!=MEM_IMAGE ||
            info.AllocationBase!=module || info.State!=MEM_COMMIT || (info.Protect&PAGE_GUARD) ||
            !(info.Protect&(PAGE_EXECUTE_READ|PAGE_EXECUTE_WRITECOPY|PAGE_EXECUTE_READWRITE)) ||
            reinterpret_cast<uintptr_t>(entry)+16>reinterpret_cast<uintptr_t>(info.BaseAddress)+info.RegionSize ||
            std::memcmp(entry,image+(reinterpret_cast<uintptr_t>(entry)-reinterpret_cast<uintptr_t>(module)),16)){
            report("THP_REJECT target=%s native_entry_mismatch",name);return false;
        }
        for(size_t i=0;i<n;++i)if(items[i].target==entry){
            if(std::strcmp(items[i].name,name)==0)return true;
            report("THP_REJECT target=%s alias=%s",name,items[i].name);return false;
        }
        items[n++]={entry,reinterpret_cast<void*>(callback),reinterpret_cast<void**>(&original),name};
        return true;
    }
    template<int L> bool context(C *c){
        using A=Call<L>;
#define ADD(method,fn) if(!add(c->lpVtbl->method,A::fn,A::original.method,#method))return false
        ADD(DrawIndexed,indexed);ADD(DrawIndexedInstanced,instanced);
        ADD(IASetInputLayout,layout);ADD(IASetVertexBuffers,vb);ADD(IASetIndexBuffer,ib);
        ADD(VSSetShader,vs);ADD(VSSetConstantBuffers,cb);
        ADD(UpdateSubresource,update);ADD(Map,map);ADD(Unmap,unmap);ADD(ClearState,clear);
        ADD(CopyResource,copy);ADD(CopySubresourceRegion,region);
        if constexpr(L==1){ADD(FinishCommandList,finish);}
        else{ADD(ExecuteCommandList,execute);}
#undef ADD
        C1 *v1=nullptr;
        if(FAILED(ID3D11DeviceContext_QueryInterface(c,IID_ID3D11DeviceContext1,reinterpret_cast<void**>(&v1))))return false;
        const bool ok=reinterpret_cast<C *>(v1)==c &&
            add(v1->lpVtbl->VSSetConstantBuffers1,A::cb1,A::extended.VSSetConstantBuffers1,"VSSetConstantBuffers1") &&
            add(v1->lpVtbl->UpdateSubresource1,A::update1,A::extended.UpdateSubresource1,"UpdateSubresource1") &&
            add(v1->lpVtbl->CopySubresourceRegion1,A::region1,A::extended.CopySubresourceRegion1,"CopySubresourceRegion1");
        ID3D11DeviceContext1_Release(v1);
        return ok;
    }
    bool start(){
        if(MH_Initialize()!=MH_OK)return false;
        for(size_t i=0;i<n;++i){
            auto &m=items[i];
            auto result=MH_CreateHook(m.target,m.callback,m.original);
            if(result!=MH_OK || MH_QueueEnableHook(m.target)!=MH_OK){
                report("THP_REJECT target=%s setup=%d",m.name,int(result));
                MH_Uninitialize();return false;
            }
        }
        if(MH_ApplyQueued()!=MH_OK){
            // Keep any reachable callbacks and trampolines resident. They
            // only forward while this observer is inactive.
            MH_DisableHook(MH_ALL_HOOKS);
            return false;
        }
        report("THP_DIRECT_READY methods=%zu draw_mutation=0",n);
        return true;
    }
};
bool start(){
    const auto system=GetModuleHandleW(L"d3d11.dll");
    wchar_t path[MAX_PATH]{},base[MAX_PATH]{};
    if(!system||!GetSystemDirectoryW(base,MAX_PATH)||!GetModuleFileNameW(system,path,MAX_PATH)||
       _wcsicmp((fs::path(base)/L"d3d11.dll").c_str(),path)!=0)return false;
    Handle file{CreateFileW(path,GENERIC_READ,FILE_SHARE_READ,nullptr,OPEN_EXISTING,FILE_ATTRIBUTE_NORMAL,nullptr)};
    if(!pinned(file.h,"B3356285337EA7AF22E867016E57B1E6C0D5A8341F97336278E0DDECA7F5E801"))return false;
    Handle mapping{CreateFileMappingW(file.h,nullptr,PAGE_READONLY|SEC_IMAGE_NO_EXECUTE,0,0,nullptr)};
    if(!mapping.h)return false;
    View image{MapViewOfFile(mapping.h,FILE_MAP_READ,0,0,0)};
    if(!image.ptr)return false;
    Device probe;
#ifdef THP_WARP_TEST
    constexpr auto driver=D3D_DRIVER_TYPE_WARP;
#else
    constexpr auto driver=D3D_DRIVER_TYPE_HARDWARE;
#endif
    D3D_FEATURE_LEVEL feature{};
    if(FAILED(D3D11CreateDevice(nullptr,driver,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&probe.d,&feature,&probe.immediate))||
       feature<D3D_FEATURE_LEVEL_11_0||FAILED(ID3D11Device_CreateDeferredContext(probe.d,0,&probe.deferred_ctx)))return false;
    Plan p{};
    p.module=system;p.image=static_cast<unsigned char*>(image.ptr);
    return p.add(probe.d->lpVtbl->CreateInputLayout,create_layout,methods.CreateInputLayout,"CreateInputLayout")&&
        p.add(probe.d->lpVtbl->CreateBuffer,buffer,methods.CreateBuffer,"CreateBuffer")&&
        p.add(probe.d->lpVtbl->CreateVertexShader,vertex_shader,methods.CreateVertexShader,"CreateVertexShader")&&
        p.context<0>(probe.immediate)&&p.context<1>(probe.deferred_ctx)&&p.start();
}
std::atomic_flag started=ATOMIC_FLAG_INIT;
void finish_log(){
    if(worker){
        SetEvent(done);
        WaitForSingleObject(worker,INFINITE);
        CloseHandle(worker);worker=nullptr;
    } else if(output!=INVALID_HANDLE_VALUE)CloseHandle(output);
    if(done){CloseHandle(done);done=nullptr;}
}
}
extern "C" uint32_t thp_dx11_start_v1(const wchar_t *path){
    if(started.test_and_set())return 0;
    try{
        HMODULE self{};
        if(game_ok() && GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS|GET_MODULE_HANDLE_EX_FLAG_PIN,
                reinterpret_cast<LPCWSTR>(thp_dx11_start_v1),&self) && open_output(path,self)){
            if(output!=INVALID_HANDLE_VALUE){
                done=CreateEventW(nullptr,TRUE,FALSE,nullptr);
                if(done)worker=CreateThread(nullptr,0,drain,nullptr,0,nullptr);
            }
            if((output==INVALID_HANDLE_VALUE || worker) && start()){phase.store(1);return 1;}
        }
    }catch(...){}
    phase.store(3);finish_log();return 0;
}
extern "C" uint32_t thp_dx11_status_v1(){return phase.load();}
extern "C" uint32_t thp_dx11_stop_v1(){
    unsigned expected=1;
    if(!phase.compare_exchange_strong(expected,2))return 0;
    finish_log();
    return 1;
}

