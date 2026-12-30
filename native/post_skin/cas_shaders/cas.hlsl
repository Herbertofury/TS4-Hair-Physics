// Compile with /DVS_REF=<verified source VS ordinal> /T gs_5_0 /E main.
// The host must run contract.hpp's transform check with the current bound ranges.
// Same indexed triangle-list corner map and three-float4 packet as post_skin.hlsl.
#if VS_REF == 902 || VS_REF == 967 || VS_REF == 992 || VS_REF == 933
#define VISIBLE 1
#elif VS_REF == 900 || VS_REF == 931
#define SHADOW 1
#elif VS_REF == 658
#define SCALED 1
#else
#error Unqualified vertex program
#endif

struct Vertex {
#if VISIBLE
    float3 normal : TEXCOORD0;
    float3 uv : TEXCOORD1;
    float4 secondary : TEXCOORD2;
    float4 eye : TEXCOORD3;
    float4 shadow : TEXCOORD4;
#if VS_REF != 902
    float4 material : TEXCOORD6;
#endif
#if VS_REF == 992 || VS_REF == 933
    float4 tangent : TEXCOORD7;
#endif
    float4 color : COLOR0;
#elif SCALED
    float2 uv : TEXCOORD0;
    float4 tag : TEXCOORD1;
#endif
    float4 clip : SV_Position;
};
#if VISIBLE
cbuffer Render : register(b2) {
    row_major float4x4 worldToClip : packoffset(c1);
    float4 depthBasis : packoffset(c9);
};
cbuffer Sky : register(b5) { float4 fog : packoffset(c12); };
#endif
#if VISIBLE || SHADOW
cbuffer Light : register(b4) { row_major float4x4 worldToShadow : packoffset(c8); };
#endif
#if SCALED
cbuffer Object : register(b0) {
    row_major float4x4 projected : packoffset(c0);
    float4 objectScale : packoffset(c4);
};
cbuffer QualifiedInverse : register(b3) { row_major float4x4 worldToObject; };
#endif
Buffer<uint> corners : register(t0);
Buffer<float4> deltas : register(t1);
#ifdef THP_GPU_PACKET
Buffer<uint> groupStatus : register(t2);
cbuffer CurrentGroup : register(b6){uint4 expected[5];};
bool groupAccepted(){
    if(groupStatus[0]!=0 || !any(expected[0].xy) || !any(expected[0].zw) ||
        !any(expected[4].xy) || expected[4].z==0)return false;
    [unroll]for(uint i=0;i<20;++i)
        if(groupStatus[i+1]!=expected[i/4][i%4])return false;
    const uint stageBit=VS_REF==658?1:VS_REF==900?2:VS_REF==902?4:
        VS_REF==931?8:VS_REF==933?16:VS_REF==967?32:64;
    return (expected[4].w&stageBit)!=0;
}
#endif

[maxvertexcount(3)]
void main(triangle Vertex src[3], uint primitive : SV_PrimitiveID,
          inout TriangleStream<Vertex> result) {
#ifdef THP_GPU_PACKET
    if(!groupAccepted()){
        [unroll]for(uint j=0;j<3;++j)result.Append(src[j]);
        result.RestartStrip();
        return;
    }
#endif
    [unroll] for (uint i=0;i<3;++i) {
        Vertex v = src[i];
        uint start = 3 * corners[3 * primitive + i];
        float3 d = deltas[start].xyz;
        if (any(d != 0)) {
#if VISIBLE
            float4 clipDelta = mul(worldToClip, float4(d, 0));
            v.clip += clipDelta;
            v.eye.xyz -= d;
            v.shadow.xyz += mul(worldToShadow, float4(d,0)).xyz;
            // These vertex programs copy clip.w into TEXCOORD4.w.
            v.shadow.w += clipDelta.w;
            v.color.w += dot(d, depthBasis.xyz) * fog.x;
#elif SHADOW
            v.clip += mul(worldToShadow, float4(d,0));
#elif SCALED
            float3 localDelta = mul(worldToObject,float4(d,0)).xyz;
            v.clip += mul(projected,float4(localDelta * objectScale.x,0));
#endif
        }
#if VISIBLE
        float3 dn = deltas[start + 1].xyz;
        if (any(dn != 0)) v.normal += dn;
#if VS_REF == 992 || VS_REF == 933
        float3 dt = deltas[start + 2].xyz;
        if (any(dt != 0)) v.tangent.xyz += dt;
#endif
#endif
        result.Append(v);
    }
    result.RestartStrip();
}
