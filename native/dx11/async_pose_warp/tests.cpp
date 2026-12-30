#include <cstring>
#include "../skin_identity.hpp"
#include "../pose_parts.hpp"
#include "../sample_window.hpp"
#include "../async_pose.hpp"
#include "../history_bridge.hpp"
#include "../influence_stats.hpp"
#include <string>
#include <dxgi1_2.h>
#include <cstdio>
#include <memory>
#include <vector>
using namespace ts4hp::history;
#define TEST(t) do {if(!(t)){std::fprintf(stderr,"line %d: %s\n",__LINE__,#t);return 1;}}while(false)
#define OK(x) TEST(SUCCEEDED(x))
// Only the isolated fixture schedules a frame boundary after GPU work.
bool next_frame(ID3D11Device *d){
    ComPtr<IDXGIDevice2> q;
    if(FAILED(d->QueryInterface(IID_PPV_ARGS(&q))))return false;
    HANDLE event=CreateEventW(nullptr,FALSE,FALSE,nullptr);
    if(!event)return false;
    bool ok=SUCCEEDED(q->EnqueueSetEvent(event)) && WaitForSingleObject(event,4000)==WAIT_OBJECT_0;
    CloseHandle(event);
    return ok;
}
int main(){
    {
        using ts4hp::capture::skin_pattern;
        unsigned char v[72]{},a[16]{},b[16]{};
        size_t len=0;
        v[20]=v[56]=7;v[21]=3;v[24]=200;v[25]=55;v[60]=255;
        TEST(skin_pattern(v,72,a,16,len)&&len==16);
        v[20]=v[56]=12;v[21]=9;v[22]=255;
        TEST(skin_pattern(v,72,b,16,len)&&std::memcmp(a,b,len)==0);
        v[56]=9;
        TEST(skin_pattern(v,72,b,16,len)&&std::memcmp(a,b,len)!=0);
        auto scratch=std::make_unique<ts4hp::capture::InfluenceScratch>();
        ts4hp::capture::InfluenceSummary x,y;
        TEST(scratch->calculate(a,16,x)&&scratch->calculate(b,16,y));
        TEST(x.joints==2 && x.count[0]==1 && x.count[1]==1 && x.low==255 && x.high==255);
        TEST(x.labels!=y.labels && x.ordered==y.ordered && x.sorted_lanes==y.sorted_lanes);
        v[56]=61;
        TEST(!skin_pattern(v,72,b,16,len)&&!len);
        TEST(!skin_pattern(v,71,b,16,len)&&!len);
        TEST(!skin_pattern(v,72,b,15,len)&&!len);
    }
    {
        using namespace ts4hp::capture;
        PartWindow parts;
        PartPose a,b,c;
        float block[768]{};
        block[0]=block[5]=block[10]=block[15]=1;
        auto bytes=reinterpret_cast<const unsigned char*>(block);
        // Two distinct matrices plus a duplicate. Ignore padding and
        // renumbered palette slots across visible and shadow draws.
        block[32]=1;block[44]=2;block[56]=1;
        TEST(a.load(bytes,sizeof(block),992,7)&&a.distinct==2);
        block[16]=2;block[28]=1;block[32]=0;
        TEST(b.load(bytes,sizeof(block),931,3)&&b.distinct==2);
        TEST(a.common(b)==2);
        TEST(!parts.observe(&a,1,100,a).peer);
        TEST(!parts.observe(&b,1,101,b).peer);
        TEST(!parts.observe(&a,2,102,b).peer);
        auto pair=parts.observe(&a,1,103,b);
        TEST(pair.peer==100&&pair.common==2&&pair.ties==1);
        auto ambiguous=parts.observe(&a,1,104,a);
        TEST(!ambiguous.peer&&ambiguous.ties==2);
        block[3]=0.0001f;
        TEST(c.load(bytes,sizeof(block),931,3)&&!a.common(c));
        TEST(!parts.observe(&a,1,105,c).equal_world);
        block[3]=-0.f;block[16]=5;
        TEST(c.load(bytes,sizeof(block),931,3)&&a.common(c)==1);
        block[16]=NAN;
        TEST(!c.load(bytes,sizeof(block),931,3)&&!c.distinct);
        TEST(!c.load(bytes,sizeof(block),658,3));
        TEST(!c.load(bytes,3040,931,3));
        TEST(!c.load(bytes,sizeof(block),931,1ull<<60));
    }
    ts4hp::capture::CaptureBudget quota;
    for(unsigned k=0;k<256;++k)TEST(quota.reserve());
    TEST(!quota.reserve());
    quota.cancel();
    TEST(quota.reserve());
    TEST(!quota.reserve());
    ts4hp::capture::SampleWindow sampling;
    unsigned first=0,second=0;
    for(unsigned t=1;t<12000;++t){
        for(unsigned lane=0;lane<4;++lane){
            if(sampling.due(t,10,20,3510,992)){
                ++first;sampling.sampled(t,10,20,3510,992);
            }
            if(t>=10000 && sampling.due(t,12,22,9636,992)){
                ++second;sampling.sampled(t,12,22,9636,992);
            }
        }
    }
    TEST(first==6 && second==3);

    ComPtr<ID3D11Device> d;
    ComPtr<ID3D11DeviceContext> a,b;
    ComPtr<ID3D11DeviceContext1> c;
    OK(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&d,nullptr,&a));
    OK(d->CreateDeferredContext(0,&b));
    OK(b.As(&c));
    D3D11_FEATURE_DATA_D3D11_OPTIONS features{};
    OK(d->CheckFeatureSupport(D3D11_FEATURE_D3D11_OPTIONS,&features,sizeof(features)));
    TEST(features.ConstantBufferOffsetting && features.MapNoOverwriteOnDynamicConstantBuffer);
    AsyncPose queue;
    Domain domain{1,2,3};
    TEST(!queue.prepare(false,c.Get(),a.Get(),domain,12,true));
    TEST(queue.prepare(true,c.Get(),a.Get(),domain,12,true));
    ComPtr<ID3D11Buffer> cb;
    D3D11_BUFFER_DESC desc{};
    desc.Usage=D3D11_USAGE_DYNAMIC;desc.ByteWidth=65536;
    desc.CPUAccessFlags=D3D11_CPU_ACCESS_WRITE;desc.BindFlags=D3D11_BIND_CONSTANT_BUFFER;
    OK(d->CreateBuffer(&desc,nullptr,&cb));
    const UINT shape[]={17376,58932,19644,16,208};
    const UINT roles[]={D3D11_BIND_INDEX_BUFFER,D3D11_BIND_VERTEX_BUFFER,D3D11_BIND_VERTEX_BUFFER,
        D3D11_BIND_CONSTANT_BUFFER,D3D11_BIND_CONSTANT_BUFFER};
    ComPtr<ID3D11Buffer> original[5],source[5];
    std::vector<unsigned char> raw[5];
    for(unsigned i=0;i<5;++i){
        raw[i].resize(shape[i]);
        for(unsigned j=0;j<shape[i];++j) raw[i][j]=static_cast<unsigned char>((i+1)*13+j%79);
        D3D11_BUFFER_DESC def{};def.ByteWidth=shape[i];def.BindFlags=roles[i];
        D3D11_SUBRESOURCE_DATA init{raw[i].data(),0,0};
        OK(d->CreateBuffer(&def,&init,&source[i]));
        OK(d->CreateBuffer(&def,nullptr,&original[i]));
        c->CopyResource(original[i].Get(),source[i].Get());
    }
    Geometry g{original[0].Get(),original[1].Get(),893680,893743,0,17376,0,58932};
    g.morph={original[2].Get(),13,0,19644};
    g.cb1={original[3].Get(),14,0,16};g.cb4={original[4].Get(),15,0,208};
    ID3D11Buffer *streams[]={original[1].Get(),original[2].Get()};
    const UINT strides[]={36,12},starts[]={0,0};
    c->IASetVertexBuffers(0,2,streams,strides,starts);
    c->IASetIndexBuffer(original[0].Get(),DXGI_FORMAT_R16_UINT,0);
    c->VSSetConstantBuffers(1,1,original[3].GetAddressOf());
    c->VSSetConstantBuffers(4,1,original[4].GetAddressOf());
    D3D11_MAPPED_SUBRESOURCE map{};
    OK(c->Map(cb.Get(),0,D3D11_MAP_WRITE_DISCARD,0,&map));
    std::memset(map.pData,0,256);
    c->Unmap(cb.Get(),0);
    Source s{domain,100,893966,14,0,893938,11,12,13,0,16,192,0,D3D11_MAP_WRITE_NO_OVERWRITE,0};
    auto bytes=std::make_unique<Payload>();
    HistoricalPose out{};
    Source neg=s;neg.first_constant=4096;
    TEST(queue.record(c.Get(),cb.Get(),neg,&g)==Result::invalid);
    neg=s;neg.unmapped=0;TEST(queue.record(c.Get(),cb.Get(),neg,&g)==Result::invalid);
    neg=s;neg.slot=1;TEST(queue.record(c.Get(),cb.Get(),neg,&g)==Result::invalid);
    Geometry bad=g;bad.morph.offset=32;TEST(queue.record(c.Get(),cb.Get(),s,&bad)==Result::invalid);
    auto write=[&](unsigned i){
        s.first_constant=16+192*i;
        D3D11_MAPPED_SUBRESOURCE v{};
        if(FAILED(c->Map(cb.Get(),0,s.mode,0,&v)))return false;
        std::memset(static_cast<unsigned char *>(v.pData)+16*s.first_constant,0x11+i,3072);
        c->Unmap(cb.Get(),0);
        c->VSSetConstantBuffers1(0,1,cb.GetAddressOf(),&s.first_constant,&s.constant_count);
        return true;
    };
    for(unsigned i=0;i<4;++i){
        TEST(write(i));
        TEST(queue.record(c.Get(),cb.Get(),s,&g)==Result::ok);
        TEST(queue.record(c.Get(),cb.Get(),s,&g)==Result::stale);
        s.mapped+=4;s.unmapped+=4;s.bound+=4;s.draw+=4;++s.revision;
    }
    TEST(queue.record(c.Get(),cb.Get(),s,&g)==Result::full);
    TEST(queue.try_read(a.Get(),100,domain,out,*bytes)==Result::no_data);
    ComPtr<ID3D11CommandList> l,other;
    OK(c->FinishCommandList(FALSE,&l));
    OK(c->FinishCommandList(FALSE,&other));
    TEST(queue.after_execute(a.Get(),l.Get(),s.batch,1,100,domain)==Result::unsubmitted);
    TEST(queue.seal(c.Get(),s.batch,l.Get())==Result::ok);
    TEST(queue.after_execute(a.Get(),other.Get(),s.batch,1,100,domain)==Result::wrong_list);
    a->ExecuteCommandList(l.Get(),FALSE);
    TEST(queue.after_execute(a.Get(),l.Get(),s.batch,1,100,domain)==Result::ok);
    TEST(queue.try_read(a.Get(),100,domain,out,*bytes)==Result::pending);
    a->ExecuteCommandList(l.Get(),FALSE);
    TEST(queue.after_execute(a.Get(),l.Get(),s.batch,2,100,domain)==Result::replay);
    TEST(next_frame(d.Get()));
    for(unsigned i=0;i<3;++i){
        TEST(queue.try_read(a.Get(),101+i,domain,out,*bytes)==Result::ok);
        TEST(!out.decoded && out.source.first_constant==16+192*i && out.source.frame==100);
        TEST(out.read_frame==101+i && out.submitted_frame==100 && out.execution==1);
        for(auto v:bytes->constants)TEST(v==0x11+i);
        const unsigned char *data[]={bytes->indices.data(),bytes->vertices.data(),bytes->morph.data(),bytes->cb1.data(),bytes->cb4.data()};
        for(unsigned j=0;j<5;++j)TEST(!std::memcmp(raw[j].data(),data[j],shape[j]));
        Digests digest{};TEST(fingerprint(out,*bytes,digest));
        TEST(digest.indices!=digest.vertices && digest.cb1!=digest.cb4);
        std::printf("PASS offset=%u/65536: exact 3072-byte range, IB/VB0/VB1/CB1/CB4 parity, age=%u\n",out.source.first_constant*16,i+1);
    }
    TEST(queue.try_read(a.Get(),113,domain,out,*bytes)==Result::stale);
    TEST(out.read_frame==103);
    TEST(queue.retire()==Result::ok);
    TEST(queue.record(c.Get(),cb.Get(),s,&g)==Result::disabled);
    namespace history=ts4hp::capture;
    history::Request job{};
    job.batch=11;job.ordinal=19;job.draw=21;job.revision=12;
    job.mapped=13;job.unmapped=14;job.bound=15;
    job.first=16;job.count=192;job.shader=5634;job.mode=5;job.index_count=8688;job.index_width=2;
    job.morph_stride=12;job.cb=reinterpret_cast<uint64_t>(cb.Get());
    job.ib={reinterpret_cast<uint64_t>(original[0].Get()),1,0,shape[0]};
    job.vb={reinterpret_cast<uint64_t>(original[1].Get()),2,0,shape[1]};
    job.morph={reinterpret_cast<uint64_t>(original[2].Get()),3,0,shape[2]};
    job.cb1={reinterpret_cast<uint64_t>(original[3].Get()),4,0,shape[3]};
    job.cb4={reinterpret_cast<uint64_t>(original[4].Get()),5,0,shape[4]};
    static std::string lines;
    auto emit=[](const char *str){lines+=str;std::puts(str);};
    TEST(!history::record(c.Get(),job));
    history::service(emit,false);
    OK(c->Map(cb.Get(),0,D3D11_MAP_WRITE_DISCARD,0,&map));
    std::memset(map.pData,0,256);
    c->Unmap(cb.Get(),0);
    TEST(write(0));
    TEST(history::record(c.Get(),job));
    ComPtr<ID3D11CommandList> fresh;
    OK(c->FinishCommandList(FALSE,&fresh));
    history::seal(c.Get(),job.batch,fresh.Get());
    a->ExecuteCommandList(fresh.Get(),FALSE);
    history::executed(a.Get(),fresh.Get(),job.batch,22);
    TEST(next_frame(d.Get()));
    Sleep(35); // Detached fixture only. Advance the wall-clock service bucket.
    history::executed(a.Get(),nullptr,0,0);
    history::service(emit,true);
    TEST(lines.find("THP_HISTORY ordinal=19 batch=11 exec=22")!=std::string::npos);
    TEST(lines.find("current=0 identity_unqualified=1")!=std::string::npos);
    std::puts("PASS bounded capacity, duplicate submission, wrong list, stale data, teardown");
    return 0;
}
