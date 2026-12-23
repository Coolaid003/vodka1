// Display colour math below and the Stable meter, area filter and linear
// resampling in shader.hlsl are adapted from RenoDX-DLSS5-Generic v8.5dev
// https://github.com/Yukikaze20170315/RenoDX-DLSS5-Generic/tree/9bb6c0fec57ecb28c77938f3feb8155433396d93/shaders
// v6_common.hlsli, codec_math.hlsli, v6_encode.cs_5_1.hlsl,
// v6_autoscale.cs_5_1.hlsl and ../dlssnr.hpp (PlanFrameScale).
//
// MIT License
//
// Copyright (c) 2025 Carlos Lopez Jr.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

float nr_peak(float3 c) {
    return max(c.r, max(c.g, c.b));
}

float display_toe(float m) {
    return m + 0.014 * m / (m + 0.001);
}

float display_shoulder(float t) {
    return t > 0.75 ? 0.75 + 0.25 * (1.0 - exp(-5.770780 * (t - 0.75))) : t;
}

// Bounded Ratio, full strength, chroma clamp 1 stop, style guard off.
// Both inputs to the ratio have already been decoded from sRGB.
float3 display_resolve(float3 src, float3 proxy, float3 neural, float3 weights, float trust) {
    float3 stops = log2(max(neural, 1.0 / 1024.0) / max(proxy, 1.0 / 1024.0));
    float luma = dot(stops, weights);
    float3 chroma = clamp(stops - luma, -1.0, 1.0);
    return src * exp2(trust * (clamp(luma, -2.0, 2.0) + chroma));
}

uint stable_bin(float m) {
    float stops = clamp(log2(max(m, 5.96046448e-8)), -24.0, 24.0);
    return min((uint)floor((stops + 24.0) * (256.0 / 48.0)), 255u);
}
