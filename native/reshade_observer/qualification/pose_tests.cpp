#include "pose_contract.hpp"
#include <limits>
#include "recording.hpp"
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
    static_assert(upload_length(3024,0,UINT64_MAX,2)==3024);
    static_assert(upload_length(3024,0,UINT64_MAX,3)==3024);
    static_assert(upload_length(3024,0,3024,1)==3024);
    static_assert(!upload_length(3024,0,UINT64_MAX,1));
    static_assert(!upload_length(3024,4,UINT64_MAX,2));
    static_assert(!upload_length(3024,0,3023,3));
    static_assert(!upload_length(3024,0,3024,4));
    static_assert(!upload_length(1048577,0,UINT64_MAX,3));
    Recording recorder{42,1},list{};
    if(list.seal(recorder))return 5;
    recorder.close();
    if(!list.seal(recorder)||recorder.batch||!list.sealed)return 6;
    Submission queue;
    queue.accept(list); if(queue.finish())return 7;
    queue.accept(list); queue.begin(); if(queue.finish()!=42||queue.finish()!=0)return 8;
    queue.accept(list); queue.begin(); queue.begin(); if(queue.finish())return 9;
    queue.accept(recorder); queue.begin(); if(queue.finish())return 10;
    queue.accept(list); queue.begin(); if(queue.finish()!=42)return 11;
    return 0;
}
