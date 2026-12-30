// Detached numerical regression. Blocking readback lives only in this WARP test.
#include "../guide_gpu.hpp"
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <vector>

namespace {
using namespace ts4hp::gpu;
using Buffer = ID3D11Buffer;
using View = ID3D11ShaderResourceView;

#define REQUIRE(x) do { if (!(x)) { std::fprintf(stderr, "guide timing failed line %d: %s\n", __LINE__, #x); throw __LINE__; } } while(false)

constexpr u32 nodes = 6, chains = 2, count = nodes*chains*2;
constexpr float lengths[chains] = {.2f, .4f};
constexpr float width = .03f;
constexpr u32 ticksPerSecond = 720, duration = 4;
using Positions = std::array<float, count*4>;
using Deltas = std::array<float, count*12>;
using Capsule = std::array<float, 16>;
constexpr Capsule clear = {-.05f,.4f,0,.006f, .05f,.4f,0,0, -.05f,.4f,0,0, .05f,.4f,0,0};
struct Frame { Positions native{}, realized{}; };
struct Stream {
    ComPtr<Buffer> data;
    ComPtr<View> view;
    void create(ID3D11Device *device, UINT size, bool integers=false) {
        D3D11_BUFFER_DESC desc{};
        desc.ByteWidth = size*(integers?4u:16u);
        desc.BindFlags = D3D11_BIND_SHADER_RESOURCE;
        REQUIRE(SUCCEEDED(device->CreateBuffer(&desc,nullptr,&data)));
        D3D11_SHADER_RESOURCE_VIEW_DESC srv{};
        srv.ViewDimension = D3D11_SRV_DIMENSION_BUFFER;
        srv.Format = integers ? DXGI_FORMAT_R32_UINT : DXGI_FORMAT_R32G32B32A32_FLOAT;
        srv.Buffer.NumElements = size;
        REQUIRE(SUCCEEDED(device->CreateShaderResourceView(data.Get(), &srv, &view)));
    }
};

template<class T>
struct Probe {
    ComPtr<Buffer> host;
    void fetch(ID3D11DeviceContext1 *c, View *view, T &values) {
        ComPtr<ID3D11Resource> resource;
        view->GetResource(&resource);
        if (!host) {
            ComPtr<ID3D11Device> device;
            c->GetDevice(&device);
            D3D11_BUFFER_DESC b{};
            b.ByteWidth=static_cast<UINT>(sizeof(T));
            b.Usage=D3D11_USAGE_STAGING;
            b.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
            REQUIRE(SUCCEEDED(device->CreateBuffer(&b,nullptr,&host)));
        }
        c->CopyResource(host.Get(),resource.Get());
        D3D11_MAPPED_SUBRESOURCE r{};
        REQUIRE(SUCCEEDED(c->Map(host.Get(),0,D3D11_MAP_READ,0,&r)));
        std::memcpy(&values,r.pData,sizeof(T));
        c->Unmap(host.Get(),0);
    }
};

struct Rig {
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext1> c;
    ComPtr<Buffer> camera;
    Stream pose, guard, axes;
    Probe<std::array<u32,21>> status;
    Probe<Deltas> changes;
    GuideGpu solver;
    u32 serial=0,draw=0;
    Rig() {
        ComPtr<ID3D11DeviceContext> immediate;
        REQUIRE(SUCCEEDED(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,
            D3D11_SDK_VERSION,&device,nullptr,&immediate)));
        REQUIRE(SUCCEEDED(immediate.As(&c)));
        pose.create(device.Get(),count);
        axes.create(device.Get(),2*count);
        guard.create(device.Get(),16,true);
        D3D11_BUFFER_DESC b{};
        b.ByteWidth=64;
        b.BindFlags=D3D11_BIND_CONSTANT_BUFFER;
        REQUIRE(SUCCEEDED(device->CreateBuffer(&b,nullptr,&camera)));
        // Two separate vertical ribbons with six exact tie-to-tip samples.
        std::array<u32,chains*nodes> vertex{};
        std::array<u32,4*chains> guides{};
        std::array<u32,4*count> binding{};
        std::array<float,8*count> basis{};
        std::vector<u32> idx;
        for (u32 strand=0; strand<chains; ++strand) {
            guides[4*strand]=strand*nodes;
            guides[4*strand+1]=nodes;
            guides[4*strand+2]=2; // actual ponytail solver, not braid
            for (u32 i=0;i<nodes;++i) {
                const u32 node=strand*nodes+i, v=node*2;
                vertex[node]=v;
                for (u32 p=v;p<v+2;++p) {
                    basis[p*8]=1; basis[p*8+5]=1;
                    binding[p*4]=binding[p*4+1]=node;
                    binding[p*4+3]=i?0x3f800000u:0;
                }
                if (i+1<nodes) idx.insert(idx.end(),{v,v+2,v+1,v+1,v+2,v+3});
            }
        }
        c->UpdateSubresource(axes.data.Get(),0,nullptr,basis.data(),0,0);
        GuideMesh mesh{count,static_cast<u32>(idx.size()/3),chains*nodes,chains,
            idx.data(),vertex.data(),guides.data(),binding.data(),nullptr};
        REQUIRE(solver.prepare(c.Get(),17,18,19,72,mesh,1));
    }

    void pan(float angle) {
        float a=std::cos(angle),b=std::sin(angle);
        const float view[]={a,-b,0,angle,b,a,0,-angle,0,0,1,2,0,0,0,1};
        c->UpdateSubresource(camera.Get(),0,nullptr,view,0,0);
        Buffer *slot=camera.Get();
        c->VSSetConstantBuffers(0,1,&slot);
    }

    enum class Expect { clean, reject, crossing, changedHeldPose };
    Frame sample(float elapsed,float shift,bool reset,float gravity=9.81f,
                 const Capsule &caps=clear,Expect expect=Expect::clean,u32 increment=1) {
        const u32 tick=serial+increment;
        Frame f;
        for(u32 i=0;i<count;++i) {
            const u32 strand=i/(nodes*2), row=(i/2)%nodes;
            f.native[i*4]=shift;
            f.native[i*4+1]=.1f*float(strand)+width*float(i%2);
            f.native[i*4+2]=-lengths[strand]*float(row)/float(nodes-1);
            f.native[i*4+3]=1;
        }
        GuideFrame req{};
        req.options.dt=elapsed;
        req.options.gravity=gravity;
        req.reset=reset;
        req.complete_colliders=req.all_passes_verified=req.empty_compute_slots=true;
        req.capsules=caps.data(); req.count=1;
        ++draw;
        req.stamp={17,tick,draw,tick,18,19,draw,tick,draw,count,72};
        u32 data[16]={0,draw,0,count};
        std::memcpy(data+4,&req.stamp,48);
        c->UpdateSubresource(pose.data.Get(),0,nullptr,f.native.data(),0,0);
        c->UpdateSubresource(guard.data.Get(),0,nullptr,data,0,0);
        Output input{pose.view.Get(),guard.view.Get(),count,0,draw,draw,tick,axes.view.Get(),c.Get(),17,18,19,tick};
        Correction packet{};
        bool ok=solver.step(input,req,packet);
        if (expect==Expect::reject) {
            REQUIRE(!ok && !packet.guard && !packet.deltas && !packet.expected);
            return f;
        }
        REQUIRE(ok && packet.guard && packet.deltas && packet.expected);
        REQUIRE(std::memcmp(&req.stamp,&packet.stamp,sizeof(Stamp))==0);
        std::array<u32,21> words{};
        status.fetch(c.Get(),packet.guard,words);
        serial=tick;
        if (expect==Expect::crossing || expect==Expect::changedHeldPose) {
            // Fully clear endpoints. Only a swept face interior intersects.
            REQUIRE(words[0] == (expect==Expect::crossing ? 1u<<20 : 1u<<30));
            REQUIRE(std::all_of(words.begin()+1,words.end(),[](u32 w){return !w;}));
            return f;
        }
        if (words[0]) std::fprintf(stderr,"tick=%u dt=%.10g status=%08x\n",tick,elapsed,words[0]);
        REQUIRE(!words[0] && !std::memcmp(words.data()+1,&req.stamp,sizeof(Stamp)));
        Deltas d{};
        changes.fetch(c.Get(),packet.deltas,d);
        f.realized=f.native;
        for(u32 i=0;i<count;++i) {
            const u32 row=(i/2)%nodes;
            for(u32 j=0;j<12;++j) {
                const float value=d[12*i+j];
                REQUIRE(std::isfinite(value));
                if (!row || reset || j%4==3) REQUIRE(value==0);
                if(j<3) {
                    if(i%2) REQUIRE(value==d[12*(i-1)+j]);
                    f.realized[4*i+j]+=value;
                }
            }
            if (row) {
                float l2=0;
                for (u32 j=0;j<3;++j) {
                    const float dx=f.realized[4*i+j]-f.realized[4*(i-2)+j];
                    l2+=dx*dx;
                }
                const float expected=lengths[i/(2*nodes)]/float(nodes-1);
                REQUIRE(std::abs(std::sqrt(l2)-expected) <= .05f*expected);
            }
        }
        Correction duplicate{};
        REQUIRE(!solver.step(input,req,duplicate) && !duplicate.guard && !duplicate.deltas);
        return f;
    }

    void negative_controls() {
        constexpr float dt=1.f/30;
        sample(dt,0,true,0);
        for(u32 t=1;t<=20;++t) {
            pan(.1f*float(t));
            const Frame held=sample(0,0,false,0,clear,Expect::clean,0);
            REQUIRE(held.native==held.realized);
        }
        sample(dt,0,false,0,clear,Expect::reject,2);
        for(float invalid:{0.f,1.f/2000,1.f/14,std::numeric_limits<float>::quiet_NaN()})
            sample(invalid,0,false,0,clear,Expect::reject);
        REQUIRE(sample(dt,0,false,0).realized[0]==0);
        // Pause in the middle of a swing. The existing solved pose must
        // remain visible without advancing or zeroing it when cameras pan.
        const Frame moving=sample(dt,.005f,false,0);
        REQUIRE(moving.native!=moving.realized);
        pan(-.75f);
        REQUIRE(sample(0,.005f,false,0,clear,Expect::clean,0).realized==moving.realized);
        sample(0,.005f,false,0,clear,Expect::reject,1);
        sample(0,.005f,true,0,clear,Expect::reject,0);
        sample(0,.005f,false,0,Capsule{},Expect::reject,0);
        sample(0,.0051f,false,0,clear,Expect::changedHeldPose,0);
        constexpr Capsule crossing={-.03f,.017f,-.009f,.001f, -.03f,.018f,-.009f,0,
                                     .03f,.017f,-.009f,0,  .03f,.018f,-.009f,0};
        auto before=crossing;
        std::copy_n(before.begin(),8,before.begin()+8);
        before[11]=0;
        sample(dt,0,true,0,before);
        sample(dt,0,false,0,crossing,Expect::crossing);
        const Frame reset=sample(dt,.5f,true,0,clear,Expect::clean,3);
        REQUIRE(reset.native==reset.realized);
        REQUIRE(sample(dt,.5f,false,0).realized==reset.native);
        std::puts("CONTROLS camera_hold=20 swing_hold=1 stale_hold=4 duplicate=clean invalid_dt=4 gap=1 swept_face_blocked=1 reset_recovered=1");
    }
};

constexpr u32 tip(u32 strand) {return 8*(strand*nodes+nodes-1);}
float lag(const Frame &frame,u32 strand) {
    const u32 i=tip(strand);
    return frame.realized[i]-frame.native[i];
}
using Trace=std::vector<Frame>;
Trace capture(Rig &rig,u32 hz) {
    REQUIRE(ticksPerSecond%hz==0);
    Trace frames;
    frames.reserve(duration*hz+1);
    // All rates hit the same stop at 1/6 s. Translation per submitted
    // interval is exactly representable at 30,60,120 and 144 Hz.
    for(u32 i=0;i<=duration*hz;++i) {
        const u32 tick=i*(ticksPerSecond/hz);
        const float shift=float(std::min(tick,120u))/8192.f;
        frames.push_back(rig.sample(1.f/float(hz),shift,i==0));
    }
    return frames;
}
double period(const Trace &frames,u32 hz,u32 strand) {
    double first=-1;
    for(u32 i=1;i<=duration*hz;++i) {
        const double prev=lag(frames[i-1],strand), now=lag(frames[i],strand);
        if(prev<0 && now>=0) {
            const double t=(double(i-1)-prev/(now-prev))/hz;
            if(first>=0) return t-first;
            first=t;
        }
    }
    return 0;
}
void compare(const Trace &ref,const Trace &trace,u32 hz) {
    std::array<double,chains> periods{};
    for(u32 strand=0;strand<chains;++strand) {
        double sum=0,maximum=0,peak=0,residual=0;
        u32 samples=0;
        for(u32 i=0;i<=duration*hz;++i) {
            const u32 lo=i*120/hz,hi=std::min(lo+1,duration*120);
            const double t=double(i*120%hz)/hz;
            for(u32 v=2*strand*nodes;v<2*(strand+1)*nodes;++v) {
                double error2=0;
                for(u32 j=0;j<3;++j) {
                    const u32 p=v*4+j;
                    const double native=(1-t)*ref[lo].native[p]+t*ref[hi].native[p];
                    const double solved=(1-t)*ref[lo].realized[p]+t*ref[hi].realized[p];
                    REQUIRE(std::abs(trace[i].native[p]-native)<1e-7);
                    const double e=trace[i].realized[p]-solved;
                    error2+=e*e;
                }
                maximum=std::max(maximum,std::sqrt(error2));
                sum+=error2;
                ++samples;
            }
            const double displacement=std::abs(double(lag(trace[i],strand)));
            peak=std::max(peak,displacement);
            if(i>=hz*(duration-1)) residual=std::max(residual,displacement);
        }
        const double rms=std::sqrt(sum/samples);
        const double measured=period(trace,hz,strand);
        periods[strand]=measured;
        // The small-angle line pendulum period is a scale check. Distributed
        // stiffness and damping shift it; compare phase against 120 Hz too.
        const double ideal=6.283185307179586*std::sqrt((2./3.)*lengths[strand]/9.81);
        std::printf("MULTIRATE hz=%u length_m=%.2f frames=%zu samples=%u rms_m=%.10g max_m=%.10g period_s=%.8g ideal_s=%.8g peak_m=%.8g settled_m=%.8g\n",
            hz,lengths[strand],trace.size(),samples,rms,maximum,measured,ideal,peak,residual);
        std::fflush(stdout);
        REQUIRE(lag(trace[hz/6],strand)<-.002f);
        REQUIRE(peak>.005 && peak<.05 && residual<.001);
        REQUIRE(std::abs(measured-ideal)<.2*ideal);
        REQUIRE(std::abs(measured-period(ref,120,strand))<.03);
        REQUIRE(rms<=(hz==144?.001:.00001));
        REQUIRE(maximum<=(hz==144?.002:.00005));
    }
    REQUIRE(periods[1]/periods[0]>1.2 && periods[1]/periods[0]<1.7);
}
}
int main() try {
    Rig rig;
    rig.negative_controls();
    const Trace ref=capture(rig,120);
    compare(ref,ref,120);
    for(u32 hz:{30u,60u,144u}) compare(ref,capture(rig,hz),hz);
    REQUIRE(SUCCEEDED(rig.device->GetDeviceRemovedReason()));
    return 0;
} catch(...) {return 1;}
