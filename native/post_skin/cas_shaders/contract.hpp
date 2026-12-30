#pragma once
#include "../stage_catalog.hpp"
#include <algorithm>
#include <cmath>
#include <cstdint>

namespace ts4hp::cas {
// Logical floats at the beginning of a proven current constant-buffer slice.
// Ownership of these slices and vertex correspondence is checked by the caller.
struct Slice {
    const float *data{};
    size_t count{};
    bool valid(size_t logical) const noexcept {
        return data && (count==logical || count==((logical+63u)&~size_t(63)));
    }
    bool finite(size_t first,size_t length) const noexcept {
        if(!data || first>count || length>count-first) return false;
        for(size_t i=0;i<length;++i) if(!std::isfinite(data[first+i]))return false;
        return true;
    }
};
struct Constants {
    Slice object,render,light,sky;
    // Only the same-pose, same-palette, same-mesh companion pass can supply
    // the missing VS658 world transform. Zero IDs and null slices fail closed.
    Slice matched_world,inverse;
    uint64_t pose_token{},matched_token{};
};
inline bool affine(const float *m) noexcept {
    if(m[12]!=0||m[13]!=0||m[14]!=0||m[15]!=1)return false;
    const double det=double(m[0])*(double(m[5])*m[10]-double(m[6])*m[9])
        -double(m[1])*(double(m[4])*m[10]-double(m[6])*m[8])
        +double(m[2])*(double(m[4])*m[9]-double(m[5])*m[8]);
    return std::isfinite(det) && std::abs(det)>1e-12;
}
inline bool composition(const float *left,const float *right,const float *expected) noexcept {
    for(unsigned r=0;r<4;++r)for(unsigned c=0;c<4;++c) {
        double p=0;
        for(unsigned k=0;k<4;++k)p+=double(left[4*r+k])*right[4*k+c];
        const double target=expected?expected[4*r+c]:double(r==c);
        if(!std::isfinite(p)||std::abs(p-target)>2e-6*std::max(1.0,std::abs(target)))return false;
    }
    return true;
}
inline bool nonzero_rows(const float *matrix,unsigned rows) noexcept {
    for(unsigned r=0;r<rows;++r) {
        const float *p=matrix+4*r;
        if(!p[0]&&!p[1]&&!p[2]&&!p[3])return false;
    }
    return true;
}
// Return the only permitted shader ordinal, or zero to preserve the native draw.
// This only verifies transformations. Material, generation, draw range and
// solver/contact gates must all pass independently.
inline unsigned qualify(size_t bytes,const char *hash,const Constants &c) noexcept {
    const unsigned vs=observed_stage(bytes,hash);
    const auto &o=c.object;
    if(!c.pose_token || !o.finite(0,16)) return 0;
    if(vs==658) {
        return o.valid(740) && o.finite(16,1) && o.data[16]!=0 &&
            nonzero_rows(o.data,4) && c.pose_token==c.matched_token &&
            c.matched_world.count==16 && c.inverse.count==16 &&
            c.matched_world.finite(0,16) && c.inverse.finite(0,16) &&
            affine(c.matched_world.data) && affine(c.inverse.data) &&
            composition(c.matched_world.data,c.inverse.data,nullptr) &&
            composition(c.inverse.data,c.matched_world.data,nullptr) ? vs : 0;
    }
    if(!affine(o.data)||!c.light.valid(52))return 0;
    const bool shadow=vs==900||vs==931;
    if(!c.light.finite(32,shadow?16:12)||!nonzero_rows(c.light.data+32,shadow?4:3))return 0;
    if(shadow)return o.valid(736)?vs:0;
    if(vs!=902&&vs!=967&&vs!=933&&vs!=992)return 0;
    if(!o.valid(vs==902?752:vs==992?760:756)||!o.finite(16,16)||
       !c.render.valid(72)||!c.render.finite(4,16)||!c.render.finite(36,3)||
       !c.sky.valid(52)||!c.sky.finite(48,2)||!nonzero_rows(c.render.data+4,4))return 0;
    return composition(c.render.data+4,o.data,o.data+16)?vs:0;
}
} // namespace ts4hp::cas
