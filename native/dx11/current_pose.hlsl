// GPU-side consumer contract. Call only with the draw token supplied by
// CurrentPose::dispatch. A mismatch must take the original native path.
#ifdef THP_POSE_CONSUMER
bool thp_pose_valid(Buffer<uint> status,uint2 draw,uint vertices) {
    return any(draw!=0) && status[0]==0 && status[1]==draw.x && status[2]==draw.y && status[3]==vertices;
}
#else
cbuffer Original : register(b0) { float4 rows[192]; };
cbuffer Decode : register(b1) { float4 scale; };
cbuffer Packet : register(b2) {
    uint vertices, roots, paletteBase, logicalRows;
    uint2 usedMask, token;
    uint4 ownerTick,framePose,topologyPalette;
    uint hasAxes;
};
ByteAddressBuffer baseStream : register(t0);
ByteAddressBuffer morphStream : register(t1);
Buffer<uint2> expected : register(t2);
Buffer<uint> rootVertex : register(t3);
RWBuffer<float4> pose : register(u0);
RWBuffer<uint> status : register(u1);
RWBuffer<float4> axes : register(u2);

// Inspect exponent bits explicitly, including on dynamic cbuffer indices.
bool4 finite_bits(float4 x) {return (asuint(x)&0x7f800000u)!=0x7f800000u;}
bool finite_bits(float x) {return (asuint(x)&0x7f800000u)!=0x7f800000u;}
void reject(uint bit) { InterlockedOr(status[0],bit); }
bool validRow(float4 v) {
    float length2=dot(v.xyz,v.xyz);
    return all(finite_bits(v)) && finite_bits(length2) && length2>1e-12;
}
bool validBasis(float3 n,float3 t) {
    float3 c=cross(n,t);
    float n2=dot(n,n),t2=dot(t,t),area=dot(c,c);
    return finite_bits(n2) && finite_bits(t2) && finite_bits(area) &&
           n2>1e-12 && t2>1e-12 && area>n2*t2*1e-12;
}
float3 direction(float3 v) {
    return float3(dot(rows[0].xyz,v),dot(rows[1].xyz,v),dot(rows[2].xyz,v));
}
float3 unpackPosition(uint2 v) {
    int3 s=int3(asint(v.x<<16)>>16,asint(v.x)>>16,asint(v.y<<16)>>16);
    return max(float3(s)/32767.0,-1.0)*scale.x/8192.0;
}
uint4 unpackBytes(uint w) {return (w>>uint4(0,8,16,24))&255;}
bool used(uint j) {return (usedMask[j>>5] & (1u<<(j&31)))!=0;}
float4 worldRow(float4 r,uint id) {
    uint k=paletteBase+3*id;
    float4 outRow=r.x*rows[k]+r.y*rows[k+1]+r.z*rows[k+2];
    outRow.w+=r.w;
    return outRow;
}
[numthreads(64,1,1)]
void skin(uint3 lane:SV_DispatchThreadID) {
    uint i=lane.x;
    uint start=vertices+roots;
    if(i==0) {
        if(any(scale!=float4(32767,1,1,32767)) || any(rows[3]!=float4(0,0,0,1)) ||
           !validRow(rows[0]) || !validRow(rows[1]) || !validRow(rows[2]))reject(1);
        float det=dot(rows[0].xyz,cross(rows[1].xyz,rows[2].xyz));
        if(!finite_bits(det)||abs(det)<=1e-12)reject(1);
    }
    if(i<logicalRows && (i<paletteBase || i>=paletteBase+180) && !all(finite_bits(rows[i])))reject(2);
    if(i<60) {
        [unroll]for(uint axis=0;axis<3;++axis) {
            float4 v=0;
            if(used(i)){
                v=worldRow(rows[axis],i);
                if(!validRow(v))reject(4);
            }
            pose[start+3*i+axis]=v;
        }
    }
    if(i>=start)return;
    uint vertex=i;
    if(i>=vertices)vertex=rootVertex[i-vertices];
    if(vertex>=vertices){reject(8);return;}
    uint offset=vertex*36;
    uint2 packed=baseStream.Load2(offset+20);
    uint4 j=unpackBytes(packed.x);
    uint4 w=unpackBytes(packed.y);
    uint sum=w.x+w.y+w.z+w.w;
    if(any(j>=60) || sum<250 || sum>260 || any(packed!=expected[vertex])){reject(16);return;}
    float3 p=unpackPosition(baseStream.Load2(offset))+unpackPosition(morphStream.Load2(vertex*16));
    float4 weights=float4(w)/255.0;
    float4 local=float4(0,0,0,1);
    bool outputBasis=hasAxes!=0 && i<vertices;
    float3 normal=0,tangent=0;
    if(outputBasis){
        normal=float3(unpackBytes(baseStream.Load(offset+8)).xyz)/255.0+
               float3(unpackBytes(morphStream.Load(vertex*16+8)).xyz)/255.0-1.0;
        tangent=float3(unpackBytes(baseStream.Load(offset+28)).xyz)/255.0*(255.0/127.0)-128.0/127.0;
        if(!validBasis(normal,tangent)){reject(256);return;}
        normal=normalize(normal);
    }
    float3 localNormal=0,localTangent=0;
    [unroll]for(uint axis=0;axis<3;++axis) {
        float4 a=rows[paletteBase+3*j.x+axis], b=rows[paletteBase+3*j.y+axis];
        float4 c=rows[paletteBase+3*j.z+axis], d=rows[paletteBase+3*j.w+axis];
        if(!all(finite_bits(a)) || !all(finite_bits(b)) || !all(finite_bits(c)) || !all(finite_bits(d)) ||
            (w.x && !validRow(a)) || (w.y && !validRow(b)) ||
            (w.z && !validRow(c)) || (w.w && !validRow(d)))reject(32);
        precise float4 blended=b*weights.y+a*weights.x+c*weights.z+d*weights.w;
        if(!validRow(blended))reject(64);
        local[axis]=dot(blended,float4(p,1));
        if(outputBasis){
            // Only normal rows use inverse-length compensation. Retain
            // the vertex shader's unnormalized world-space magnitudes.
            localNormal[axis]=dot(blended.xyz,normal)/length(blended.xyz);
            localTangent[axis]=dot(blended.xyz,tangent);
        }
    }
    float4 worldPosition=float4(dot(rows[0],local),dot(rows[1],local),dot(rows[2],local),1);
    if(!all(finite_bits(worldPosition)))reject(128);
    pose[i]=worldPosition;
    if(outputBasis){
        float3 n=direction(localNormal),t=direction(localTangent);
        if(!validBasis(n,t))reject(512);
        axes[2*i]=float4(n,0);
        axes[2*i+1]=float4(t,0);
    }
}
// A separate dispatch provides the global ordering boundary. Never publish
// a partially valid mesh, including when the bad vertex is not a root.
[numthreads(64,1,1)]
void seal(uint3 lane:SV_DispatchThreadID) {
    uint i=lane.x;
    bool valid=status[0]==0;
    if(i<vertices+roots+180 && !valid)pose[i]=0;
    if(hasAxes!=0 && i<vertices && !valid){
        axes[2*i]=0;
        axes[2*i+1]=0;
    }
    if(i==0){
        status[1]=valid?token.x:0;
        status[2]=valid?token.y:0;
        status[3]=valid?vertices:0;
        [unroll]for(uint k=0;k<4;++k){
            status[4+k]=valid?ownerTick[k]:0;
            status[8+k]=valid?framePose[k]:0;
            status[12+k]=valid?topologyPalette[k]:0;
        }
    }
}
#endif
