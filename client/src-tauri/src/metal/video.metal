#include <metal_stdlib>
using namespace metal;

struct Vertex {
    float4 position [[position]];
    float2 uv;
};

vertex Vertex videoVertex(uint id [[vertex_id]]) {
    float2 p = float2((id << 1) & 2, id & 2);
    return {float4(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0), p};
}

// VideoToolbox 直接输出 NV12。按图像的 YCbCr 矩阵还原非线性 R'G'B'，不再做一次 gamma 转换。
fragment float4 videoFragment(Vertex v [[stage_in]],
                              texture2d<float> luma [[texture(0)]],
                              texture2d<float> chroma [[texture(1)]],
                              constant float4 &matrix [[buffer(0)]],
                              constant float4 &crop [[buffer(1)]]) {
    constexpr sampler linearClamp(coord::normalized, address::clamp_to_edge, filter::linear);
    float2 uv = crop.xy + v.uv * crop.zw;
    float black = matrix.z == 219.0 ? 16.0 : 0.0;
    float y = (luma.sample(linearClamp, uv).r * 255.0 - black) / matrix.z;
    float2 cbcr = (chroma.sample(linearClamp, uv).rg * 255.0 - 128.0) / matrix.w;
    float kr = matrix.x, kb = matrix.y;
    float r = y + (2.0 - 2.0 * kr) * cbcr.y;
    float b = y + (2.0 - 2.0 * kb) * cbcr.x;
    float g = (y - kr * r - kb * b) / (1.0 - kr - kb);
    return float4(r, g, b, 1.0);
}
