#pragma once
#include <cstdint>

namespace ts4hp {
// ReShade v6.9.1 D3D11DeviceContext::{UpdateSubresource,UpdateSubresource1}
// represents no destination box as (0, UINT64_MAX) on both paths. Derive
// length only from the live resource whose generation is already verified.
constexpr uint64_t upload_length(uint64_t extent,uint64_t offset,uint64_t bytes,uint32_t kind) {
    if(!extent || offset || extent>1048576 || kind<1 || kind>3) return 0;
    if(bytes==extent || (kind!=1 && bytes==UINT64_MAX)) return extent;
    return 0;
}
struct Recording {
    uint64_t batch=0, sampled=0;
    bool closing=false, sealed=false;
    void close() noexcept { closing=true; }
    // D3D11 emits secondary(new list, recorder) on successful Finish,
    // secondary(immediate, list) on Execute. Do not pair via draw order.
    bool seal(Recording &recorder) noexcept {
        if(sealed || closing || !recorder.closing || recorder.sealed || !recorder.batch) return false;
        batch=recorder.batch;
        sampled=recorder.sampled;
        sealed=true;
        recorder={};
        return true;
    }
};
struct Submission {
    uint64_t batch=0,sampled=0;
    bool started=false;
    void accept(const Recording &r) noexcept {
        *this={};
        if(r.sealed && r.batch) { batch=r.batch;sampled=r.sampled; }
    }
    void begin() noexcept {
        if(started) *this={};
        else started=batch!=0;
    }
    uint64_t finish() noexcept {
        const auto result=started && sampled ? batch:0;
        *this={};
        return result;
    }
};
}
