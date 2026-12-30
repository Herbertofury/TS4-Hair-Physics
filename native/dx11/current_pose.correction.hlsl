// Complete the GPU comparison before any pass can consume the result.
// Packet rows: native world points, 180 world palette rows, then Rust deltas.
cbuffer Expected : register(b0) { uint4 stamp[5]; };
Buffer<float4> current : register(t0);
Buffer<uint> poseStatus : register(t1);
Buffer<float4> packet : register(t2);
Buffer<uint> rootVertex : register(t3);
RWBuffer<float4> sealedDeltas : register(u0);
RWBuffer<uint> gate : register(u1);
void reject(uint bit){InterlockedOr(gate[0],bit);}
bool valid(float4 v){return all((asuint(v)&0x7f800000u)!=0x7f800000u);}

[numthreads(64,1,1)]
void validate(uint3 threadID:SV_DispatchThreadID) {
    uint i=threadID.x;
    uint n=stamp[4].z;
    uint roots;
    rootVertex.GetDimensions(roots);
    if(i==0){
        if(poseStatus[0]!=0 || poseStatus[1]!=stamp[3].x || poseStatus[2]!=stamp[3].y || poseStatus[3]!=n)reject(1);
        [unroll]for(uint k=0;k<12;++k)if(poseStatus[4+k]!=stamp[k/4][k%4])reject(2);
    }
    if(i<180){
        float4 m=packet[n+i];
        if(!valid(m)||any(m!=current[n+roots+i]))reject(4);
    }
    if(i<n){
        float4 p=packet[i];
        if(!valid(p)||p.w!=1||any(p!=current[i]))reject(8);
        [unroll]for(uint k=0;k<3;++k){
            float4 d=packet[n+180+3*i+k];
            if(!valid(d)||d.w!=0)reject(16);
        }
    }
    if(i<roots){
        uint v=rootVertex[i];
        if(v>=n){reject(32);return;}
        if(any(current[n+i]!=packet[v]))reject(32);
        [unroll]for(uint k=0;k<3;++k)
            if(any(packet[n+180+3*v+k]!=0))reject(64);
    }
}
[numthreads(64,1,1)]
void publish(uint3 threadID:SV_DispatchThreadID) {
    uint i=threadID.x;
    uint n=stamp[4].z;
    bool ok=gate[0]==0;
    if(i<3*n)sealedDeltas[i]=ok?packet[n+180+i]:0;
    if(i<20)gate[i+1]=ok?stamp[i/4][i%4]:0;
}
