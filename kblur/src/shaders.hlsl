cbuffer Frame : register(b0) {
    float2 viewport;
    float2 sprite;
    float2 origin;
    float strength;
};
StructuredBuffer<float4> stamps : register(t0);
Texture2D image : register(t0);
SamplerState bilinear : register(s0);

struct Quad {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
    nointerpolation float weight : TEXCOORD1;
};

// One pixel of margin keeps the edges soft at sub-pixel positions.
Quad stamp_vs(uint vertex : SV_VertexID, uint instance : SV_InstanceID) {
    float4 s = stamps[instance];
    float2 local = float2(vertex & 1, vertex >> 1) * (sprite + 2) - 1;
    float2 ndc = (s.xy + local - origin) / viewport * 2 - 1;
    Quad q;
    q.position = float4(ndc.x, -ndc.y, 0, 1);
    q.uv = local / sprite;
    q.weight = s.z;
    return q;
}

float4 stamp_ps(Quad q) : SV_Target {
    return image.Sample(bilinear, q.uv) * q.weight;
}

float4 resolve_vs(uint vertex : SV_VertexID) : SV_Position {
    return float4(vertex == 1 ? 3 : -1, vertex == 2 ? -3 : 1, 0, 1);
}

float4 resolve_ps(float4 position : SV_Position) : SV_Target {
    float4 sum = image.Load(int3(position.xy - origin, 0));
    if (sum.a < 1e-4) return 0;
    float alpha = strength * (1 - exp(-1.5 * sum.a));
    float noise = frac(52.9829189 * frac(dot(position.xy, float2(0.06711056, 0.00583715)))) - 0.5;
    return saturate(float4(sum.rgb / sum.a, 1) * alpha + noise / 255);
}
