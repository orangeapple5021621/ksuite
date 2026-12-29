// Draws the wallpaper in one go: every point of the screen looks up which point of the
// picture has moved there.

cbuffer Screen : register(b0) {
    float2 scale;       // the part of the picture that this screen shows
    float2 corner;
    float detail;       // which of the picture's sizes fits the screen
};

cbuffer Moment : register(b1) {
    float4 cycles;      // how far each of the four streams has come, -0.5 to 0.5
    float2 turn;        // which of the two streams in each half is seen
    float swing;        // how far the shaking parts are from their place now
    float stream;       // how far the streaming parts get
    float noise_scale;
};

Texture2D picture : register(t0);
Texture2D<float2> shake_mask : register(t1);
Texture2D<float2> flow_mask : register(t2);
Texture2D<float> noise : register(t3);
SamplerState smooth : register(s0);
SamplerState repeated : register(s1);

struct Point {
    float4 at : SV_Position;
    float2 spot : TEXCOORD;
};

Point place(float2 corner_at : POSITION) {
    Point result;
    result.at = float4(corner_at.x * 2 - 1, 1 - corner_at.y * 2, 0, 1);
    result.spot = corner_at * scale + corner;
    return result;
}

float2 direction(Texture2D<float2> mask, float2 spot) {
    return (mask.SampleLevel(smooth, spot, 0) - 0.498) * 2;
}

float3 shaken(float2 spot) {
    return picture.SampleLevel(smooth, spot + swing * direction(shake_mask, spot), detail).rgb;
}

float4 colour(Point from) : SV_Target {
    float2 spot = from.spot;
    float3 still = shaken(spot);
    float2 way = direction(flow_mask, spot);
    float amount = length(way);
    [branch] if (amount < 0.002) return float4(still, 1);
    way *= stream;
    float3 one = lerp(shaken(spot + way * cycles.x), shaken(spot + way * cycles.y), turn.x);
    float3 two = lerp(shaken(spot + way * cycles.z), shaken(spot + way * cycles.w), turn.y);
    float side = smoothstep(0.2, 0.8, noise.SampleLevel(repeated, spot * noise_scale, 0));
    return float4(lerp(still, lerp(one, two, side), amount), 1);
}
