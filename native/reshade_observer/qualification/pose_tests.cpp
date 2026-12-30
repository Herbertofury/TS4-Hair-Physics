#include "pose_contract.hpp"
#include <limits>
int main() {
    using namespace ts4hp;
    static_assert(stage_id(3268,vs924)==924 && stage_id(3256,vs978)==978);
    static_assert(!stage_id(3268,vs978) && !stage_id(3256,vs924) && !stage_id(0,nullptr));
    ObjectPose s{},out{};
    s.world[0]=s.world[5]=s.world[10]=s.world[15]=1;
    s.skin[59][0]=s.skin[59][5]=s.skin[59][10]=1;
    s.skin[59][7]=42;
    s.skin[0][4]=std::numeric_limits<float>::quiet_NaN();
    constexpr uint64_t mask=uint64_t{1}<<59;
    if(!decode(924,&s,3024,mask,out) || out.skin[59][7]!=42 || out.skin[0][4]!=0) return 1;
    if(decode(978,&s,3024,mask|1,out) || decode(0,&s,3024,mask,out))return 2;
    if(decode(924,&s,3023,mask,out) || decode(924,&s,3024,0,out) || decode(924,&s,3024,mask*2,out)) return 3;
    if(decode(924,nullptr,3024,mask,out) || out.skin[59][7]!=42) return 4;
    return 0;
}
