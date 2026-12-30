// TS4HP original post-skin stage. Only for the verified VS924/978 ABI,
// triangle lists, no existing geometry stage, one exact indexed instance.
// Caller must validate every index and finite world-space displacement first.
struct SkinOutput {
    float3 normal : TEXCOORD0;
    float3 mainUV : TEXCOORD1;
    float4 secondary : TEXCOORD2;
    float4 eye : TEXCOORD3;
    float4 normalUV : TEXCOORD6;
    float4 tangent : TEXCOORD7;
    float4 color : COLOR0;
    float4 clip : SV_Position;
};
cbuffer RenderSystem : register(b2) {
    float4 camera;
    row_major float4x4 worldToClip;
};
Buffer<uint> corners : register(t0);
Buffer<float4> deltas : register(t1); // world position, normal and tangent deltas per vertex

[maxvertexcount(3)]
void main(triangle SkinOutput src[3], uint primitive : SV_PrimitiveID,
          inout TriangleStream<SkinOutput> outputStream) {
    [unroll] for (uint i = 0; i < 3; ++i) {
        SkinOutput v = src[i];
        uint offset = 3 * corners[3 * primitive + i];
        float3 d = deltas[offset].xyz;
        if (any(d != 0)) {
            v.clip += mul(worldToClip, float4(d, 0));
            v.eye.xyz -= d;
        }
        float3 dn = deltas[offset + 1].xyz;
        float3 dt = deltas[offset + 2].xyz;
        if (any(dn != 0)) v.normal += dn;
        if (any(dt != 0)) v.tangent.xyz += dt;
        outputStream.Append(v);
    }
    outputStream.RestartStrip();
}
