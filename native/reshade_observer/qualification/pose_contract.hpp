#pragma once
#include <array>
#include <cmath>
#include <cstdint>
#include <cstring>
namespace ts4hp {
// External CAS inspect_vertex, same installed PRECOMP digest as its reviewed
// ORIGINAL_VERTEX_CONTRACTS_20261112.md. Both stages share prep 31, 2 and 3.
constexpr char vs924[]="0c09f08016b8b2fd008624108d6c7b986e9ed798542b6ab89d08247d220a7b1e";
constexpr char vs978[]="b71b3fb76adcae370667f73c6886cc5dc43b4a0b9022e87d5dd3bf09c518c8c4";
constexpr unsigned stage_id(size_t bytes,const char *hex) {
    if (!hex) return 0;
    const auto *expected=bytes==3268?vs924:bytes==3256?vs978:nullptr;
    if (!expected) return 0;
    for (size_t i=0;i<64;++i) if(hex[i]!=expected[i]) return 0;
    return hex[64]?0:bytes==3268?924:978;
}
struct ObjectPose {
    std::array<float,16> world,clip;
    std::array<std::array<float,12>,60> skin;
    std::array<float,4> normal_uv;
};
static_assert(sizeof(ObjectPose)==3024);
// Only use the rows referenced by validated packed vertices. Unused registers
// may have unspecified values. No guessed joint indices or identity fallback.
inline bool decode(unsigned shader,const void *data,size_t extent,uint64_t used,ObjectPose &out) {
    if((shader!=924 && shader!=978)||!data||extent!=sizeof(ObjectPose)||!used||(used>>60)) return false;
    ObjectPose temp{};
    const auto *raw=static_cast<const uint8_t *>(data);
    std::memcpy(temp.world.data(),raw,64);
    std::memcpy(temp.clip.data(),raw+64,64);
    std::memcpy(temp.normal_uv.data(),raw+3008,16);
    for(auto x:temp.world) if(!std::isfinite(x)) return false;
    for(auto x:temp.clip) if(!std::isfinite(x)) return false;
    for(auto x:temp.normal_uv) if(!std::isfinite(x)) return false;
    if(temp.world[15]!=1.0f || temp.world[12]!=0 || temp.world[13]!=0 || temp.world[14]!=0) return false;
    for(unsigned i=0;i<60;++i) if(used&(uint64_t{1}<<i)) {
        auto &m=temp.skin[i];
        std::memcpy(m.data(),raw+128+i*48,48);
        for(auto x:m) if(!std::isfinite(x)) return false;
        for(unsigned row=0;row<3;++row)
            if(m[4*row]==0 && m[4*row+1]==0 && m[4*row+2]==0) return false;
    }
    out=temp;
    return true;
}
} // namespace ts4hp
