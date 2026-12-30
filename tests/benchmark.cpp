#include "hair/solver.hpp"
#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <vector>
int main(){
    using namespace hair;
    std::puts("Synthetic CPU solver only; milliseconds per sequential virtual scene update; not Sims 4 FPS.");
    for(int sims : {1,8,20,40}){
        constexpr int guides_per_sim=16,nodes_per_guide=8;
        std::vector<Guide> guides(static_cast<size_t>(sims*guides_per_sim));
        for(size_t i=0;i<guides.size();++i){
            std::vector<Vec3> p;
            for(int k=0;k<nodes_per_guide;++k)p.push_back({float(i%16)*.025f,0,-.06f*k});
            if(!initialize(guides[i],p))return 1;
        }
        Config cfg;cfg.dt=1.0f/60.0f;
        std::vector<double> ms;ms.reserve(120);
        for(int n=0;n<140;++n){
            const auto start=std::chrono::steady_clock::now();
            for(size_t i=0;i<guides.size();++i){
                const Vec3 root=guides[i].rest.front()+Vec3{.04f*std::sin(float(n)*.03f),0,0};
                if(!step(guides[i],root,{2,0,0},{},cfg))return 2;
            }
            const auto end=std::chrono::steady_clock::now();
            if(n>=20)ms.push_back(std::chrono::duration<double,std::milli>(end-start).count());
        }
        std::sort(ms.begin(),ms.end());
        auto quantile=[&](double q){return ms[size_t(std::ceil(q*ms.size()))-1];};
        std::printf("%d virtual Sims, %zu guides, median %.4f ms p95 %.4f ms p99 %.4f ms\n",sims,guides.size(),quantile(.5),quantile(.95),quantile(.99));
    }
}
