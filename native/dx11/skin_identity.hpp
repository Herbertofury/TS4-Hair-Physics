#pragma once
#include <array>
#include <cstdint>
#include <cstddef>

namespace ts4hp::capture {
// Compare the ordered, nonzero bone influences across a palette permutation.
// First-use ordinals remove only palette numbering. Retain lane order,
// weights and all repeated-bone relationships. A match is necessary but
// does not identify the live skeleton, provider or Sim.
inline bool skin_pattern(const unsigned char *vertices, size_t bytes,
    unsigned char *out, size_t capacity, size_t &length) noexcept {
    length=0;
    if(!vertices || !out || !bytes || bytes%36 || bytes/36>capacity/8)return false;
    std::array<unsigned char,60> labels{};
    unsigned char next=1;
    for(size_t start=0;start<bytes;start+=36){
        unsigned sum=0;
        for(unsigned lane=0;lane<4;++lane){
            const auto joint=vertices[start+20+lane];
            const auto weight=vertices[start+24+lane];
            sum+=weight;
            if(weight && joint>=labels.size())return false;
            if(weight && labels[joint]==0)labels[joint]=next++;
            *out++=weight?labels[joint]:0;
            *out++=weight;
        }
        if(sum<250 || sum>260)return false;
    }
    length=bytes/36*8;
    return true;
}
}
