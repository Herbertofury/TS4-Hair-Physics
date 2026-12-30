#pragma once
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstring>

namespace ts4hp::capture {
// Worker-side association of parts, never a Sim identifier. Input is the
// verified ranged CAS object block, after stage and vertex validation.
// A shared world transform can describe an entire preview room. Also
// compare distinct, active bone transforms independently of palette order.
struct PartPose {
    using Rows=std::array<float,12>;
    Rows world{};
    std::array<Rows,60> bones{};
    unsigned distinct{};
    bool load(const unsigned char *block,size_t bytes,unsigned stage,uint64_t active) noexcept {
        distinct=0;
        if(!block || bytes!=3072 || !active || active>>60)return false;
        unsigned first{};
        switch(stage){
        case 900:case 931:first=64;break;
        case 902:case 933:case 967:case 992:first=128;break;
        default:return false;
        }
        auto read=[](Rows &row,const unsigned char *p){
            std::memcpy(row.data(),p,48);
            for(float &x:row){
                if(!std::isfinite(x))return false;
                if(x==0)x=0.f;
            }
            return true;
        };
        if(!read(world,block))return false;
        for(unsigned i=0;i<60;++i)if((active>>i)&1){
            if(!read(bones[distinct],block+first+48*i)){distinct=0;return false;}
            ++distinct;
        }
        auto end=bones.begin()+distinct;
        std::sort(bones.begin(),end);
        distinct=unsigned(std::unique(bones.begin(),end)-bones.begin());
        return true;
    }
    unsigned common(const PartPose &other) const noexcept {
        if(world!=other.world)return 0;
        unsigned i=0,j=0,n=0;
        while(i<distinct && j<other.distinct){
            if(bones[i]<other.bones[j])++i;
            else if(other.bones[j]<bones[i])++j;
            else {++n;++i;++j;}
        }
        return n;
    }
};
class PartWindow {
    struct Record {const void *device{};uint64_t bucket{},ordinal{};PartPose pose{};};
    std::array<Record,64> records{};
    unsigned cursor{};
public:
    struct Links {
        uint64_t peer{};
        unsigned common{},equal_world{},ties{};
    };
    // A bounded diagnostic sample. A bucket is not a presentation fence.
    // Keep tied peers ambiguous, never select by arrival order.
    Links observe(const void *device,uint64_t bucket,uint64_t ordinal,const PartPose &pose) noexcept {
        Links out{};
        if(!device || !bucket || !ordinal || !pose.distinct)return out;
        for(const auto &r:records){
            if(r.device!=device || r.bucket!=bucket || r.ordinal==ordinal || r.pose.world!=pose.world)continue;
            ++out.equal_world;
            auto n=pose.common(r.pose);
            if(n>out.common){out.peer=r.ordinal;out.common=n;out.ties=1;}
            else if(n && n==out.common){++out.ties;out.peer=0;}
        }
        records[cursor++%records.size()]={device,bucket,ordinal,pose};
        return out;
    }
};
}
