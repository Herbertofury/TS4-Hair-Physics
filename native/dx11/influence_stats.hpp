#pragma once
#include <array>
#include <algorithm>
#include <cstdint>
#include <cstddef>
#include "async_pose.hpp"
#include <bcrypt.h>

namespace ts4hp::capture {
// Worker-side comparisons explain differences. Unordered matches never
// authorize reordering vertices, changing weights or replacing a draw.
struct InfluenceSummary {
    using Hash=history::Digests::Digest;
    Hash ordered{},sorted_rows{},sorted_lanes{},labels{};
    uint32_t count[4]{},joints{},low=1020,high=0;
};
struct InfluenceScratch {
    using Row=std::array<unsigned char,4>;
    static constexpr size_t max_rows=history::Payload::vb_max/36;
    std::array<Row,max_rows> weights{},labels{};
    bool calculate(const unsigned char *pattern,size_t size,InfluenceSummary &out) noexcept {
        if(!pattern || !size || size%8 || size/8>max_rows)return false;
        const auto n=size/8;
        InfluenceSummary stats{};
        auto hash=[&](Row *data, InfluenceSummary::Hash &dest) {
            return BCryptHash(BCRYPT_SHA256_ALG_HANDLE,nullptr,0,
                reinterpret_cast<PUCHAR>(data),static_cast<ULONG>(4*n),dest.data(),32)>=0;
        };
        for(size_t i=0;i<n;++i){
            uint32_t sum=0,active=0;
            for(size_t k=0;k<4;++k){
                auto &j=labels[i][k];auto &w=weights[i][k];
                j=pattern[i*8+k*2];w=pattern[i*8+k*2+1];
                if((j==0)!=(w==0) || j>60)return false;
                stats.joints=std::max(stats.joints,uint32_t(j));
                sum+=w;active+=w!=0;
            }
            if(active==0)return false;
            ++stats.count[active-1];stats.low=std::min(stats.low,sum);stats.high=std::max(stats.high,sum);
        }
        if(!hash(weights.data(),stats.ordered)||!hash(labels.data(),stats.labels))return false;
        for(size_t i=0;i<n;++i){
            labels[i]=weights[i];
            std::sort(labels[i].begin(),labels[i].end());
        }
        if(!hash(labels.data(),stats.sorted_lanes))return false;
        std::sort(weights.begin(),weights.begin()+n);
        if(!hash(weights.data(),stats.sorted_rows))return false;
        out=stats;
        return true;
    }
};
}
