#define THP_POSE_CONSUMER
#include "../current_pose.hlsl"
Buffer<float4> positions:register(t0);
Buffer<uint> valid:register(t1);
cbuffer Expected:register(b0) {uint2 expected;uint count;uint unused;}
RWBuffer<float4> result:register(u0);
[numthreads(1,1,1)]
void main(){
    float4 nativeValue=float4(42,-13,0,1);
    result[0]=thp_pose_valid(valid,expected,count)?positions[0]:nativeValue;
    result[1]=thp_pose_valid(valid,expected+uint2(0,1),count)?positions[0]:nativeValue;
    result[2]=thp_pose_valid(valid,expected,count+1)?positions[0]:nativeValue;
}
