// Longest permitted guides and more than one thread group. Same full
// winding and contact checks as the private fixture run, no asset files.
#include <cstdint>
#include <cstdio>
#include <vector>
using u32=uint32_t;
extern "C" int check_mesh(u32,u32,u32,u32,u32,const float*,const u32*,const u32*,const u32*,const u32*,const u32*);
int main(){
    constexpr u32 n=128,chains=17;
    std::vector<float> positions;
    std::vector<u32> indices,nodes,guides,bindings,links;
    for(u32 i=0;i<chains;++i){
        guides.insert(guides.end(),{n*i,n,2,0});
        for(u32 j=0;j<n;++j){
            const u32 node=n*i+j,v=2*node;
            for(u32 k=0;k<2;++k){
                positions.insert(positions.end(),{.02f*i,.005f*k,1.5f-.0025f*j,1.f});
                links.push_back(v+k);
                bindings.insert(bindings.end(),{node,node,0,j?0x3f800000u:0u});
            }
            nodes.push_back(v);
            if(j)indices.insert(indices.end(),{v-2,v-1,v,v,v-1,v+1});
        }
    }
    auto run=[&]{return check_mesh(12,n*chains*2,(n-1)*2*chains,n*chains,chains,positions.data(),
        indices.data(),nodes.data(),guides.data(),bindings.data(),links.data());};
    if(run())return 1;
    std::puts("128 nodes x 17 guides complete");
    return 0;
}
