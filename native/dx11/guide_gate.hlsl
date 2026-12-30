// All checks precede publication. Command order supplies the global barriers.
cbuffer Options : register(b0) {
    uint4 dims; float4 drive; float4 tune; uint4 geometry;
};
cbuffer Request : register(b1) {uint4 stamp[5];};
cbuffer Prior : register(b2) {uint4 last[5];};
Buffer<float4> position : register(t0);
Buffer<float4> delta : register(t1);
Buffer<uint> poseStatus : register(t2);
Buffer<uint> priorStatus : register(t3);
Buffer<uint4> binding : register(t4);
Buffer<float4> state : register(t5);
Buffer<float4> oldSurface : register(t6);
RWBuffer<float4> realized : register(u0);
RWBuffer<uint> status : register(u1);
bool finite4(float4 v){return all((asuint(v)&0x7f800000u)!=0x7f800000u);}
void reject(uint reason){InterlockedOr(status[0],reason);}

// Interior samples of an independently verified linear pose interval.
// The previous page contains realized vertices followed by native points.
// Always interpolate from the interval endpoints, never from another estimate.
[numthreads(64,1,1)]
void interpolatePose(uint3 threadID:SV_DispatchThreadID){
    uint i=threadID.x;
    if(i>=dims.x)return;
    float4 a=delta[dims.x+i], b=position[i];
    precise float3 p=lerp(a.xyz,b.xyz,float(geometry.z)/float(geometry.w));
    if(!finite4(a)||!finite4(b)||!finite4(float4(p,1))||a.w!=1||b.w!=1)reject(1u<<29);
    realized[i]=float4(p,1);
}

[numthreads(64,1,1)]
void audit(uint3 threadID:SV_DispatchThreadID){
    uint i=threadID.x;
    if(i==0){
        if(poseStatus[0]!=0 || any(uint2(poseStatus[1],poseStatus[2])!=stamp[3].xy)
            || poseStatus[3]!=dims.x || stamp[4].z!=dims.x)reject(1u<<24);
        [unroll]for(uint j=0;j<12;++j)
            if(poseStatus[j+4]!=stamp[j/4][j%4])reject(1u<<24);
        if(!dims.w){
            if(priorStatus[0])reject(1u<<25);
            [unroll]for(uint k=0;k<20;++k)
                if(priorStatus[k+1]!=last[k/4][k%4])reject(1u<<25);
        }
    }
    if(i<dims.y){
        float4 p=state[3*i],q=state[3*i+1],v=state[3*i+2];
        if(!finite4(p)||!finite4(q)||!finite4(v)||p.w!=1||q.w!=1||v.w!=0||
           length(p.xyz-q.xyz)>tune.w)reject(1u<<26);
    }
    if(i<dims.x){
        float4 p=position[i],d=delta[3*i];
        if(!finite4(p)||p.w!=1||!finite4(p+d)||length(d.xyz)>tune.w)reject(1u<<27);
        bool fixedVertex=asfloat(binding[i].w)==0 || dims.w!=0;
        [unroll]for(uint r=0;r<3;++r){
            float4 x=delta[3*i+r];
            if(!finite4(x)||x.w!=0||(fixedVertex&&any(x!=0)))reject(1u<<28);
        }
        if(drive.x==0 && (any(asuint(oldSurface[dims.x+i])!=asuint(p)) ||
                           any(asuint(oldSurface[i])!=asuint(p+d))))reject(1u<<30);
        realized[i]=p+d;
        realized[dims.x+i]=p;
    }
}

[numthreads(32,1,1)]
void sealFrame(uint i:SV_GroupIndex){
    if(i<20)status[i+1]=status[0]==0?stamp[i/4][i%4]:0;
}
