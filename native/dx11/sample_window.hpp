#pragma once
#include <cstdint>
#include <array>
#include <atomic>

namespace ts4hp::capture {
// Prevent repeated draws of a stationary outfit from exhausting diagnostics.
// Only throttle observations, never physics, graphics or collision work.
class SampleWindow {
    struct Row {
        std::atomic_flag busy=ATOMIC_FLAG_INIT;
        uint64_t index{},vertex{},eligible{};
        uint32_t count{},stage{},samples{};
    };
    std::array<Row,1024> rows_{};
public:
    bool due(uint64_t now,uint64_t ib,uint64_t vb,uint32_t count,uint32_t stage) noexcept {
        auto &r=rows_[((ib>>4)^(vb>>9)^count^stage)%rows_.size()];
        if(r.busy.test_and_set(std::memory_order_acquire))return false;
        const bool same=r.index==ib&&r.vertex==vb&&r.stage==stage&&r.count==count;
        const bool yes=!same||now>=r.eligible;
        if(yes){
            if(!same){r.samples=0;r.index=ib;r.vertex=vb;r.stage=stage;r.count=count;}
            // Brief reservation until the producer knows whether a slot was free.
            r.eligible=now+1;
        }
        r.busy.clear(std::memory_order_release);
        return yes;
    }
    void sampled(uint64_t now,uint64_t ib,uint64_t vb,uint32_t count,uint32_t stage) noexcept {
        auto &r=rows_[((ib>>4)^(vb>>9)^count^stage)%rows_.size()];
        if(r.busy.test_and_set(std::memory_order_acquire))return;
        if(r.index==ib&&r.vertex==vb&&r.stage==stage&&r.count==count){
            ++r.samples;
            // Quick paired snapshots, then sparse refresh. The story silhouette
            // is retained as a negative control, never promoted to a live style.
            r.eligible=now+(stage==5634?7500:r.samples==1?32:r.samples==2?625:3750);
        }
        r.busy.clear(std::memory_order_release);
    }
};
}
