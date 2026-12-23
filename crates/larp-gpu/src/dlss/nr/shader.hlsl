// DLSS 5 neural rendering's own passes (`crate::dlss::nr`), compiled on demand
// like the sharpener's (`cs_5_1`).
//
// The model sees bounded sRGB in RGBA8 or, optionally for HDR, RGBA16F.
// Meter Scene and Graded before mapping. Final is already exposed. Prepare the
// proxy from PQ BT.2020 (Present) or linear BT.709 (After Upscaling).
// HDR reconstruction transfers the model's edits back onto the full-size source.
// Each extra pass reads the preceding output directly.
// SDR uses the final model output directly. See
// renodx.hlsli for the RenoDX adaptations and MIT notice.

cbuffer Params : register(b0) {
    uint g_mode;       // 0 encode, 1 resolve, 2 meter
    uint g_hdr;        // 0 SDR, 1 PQ BT.2020, 2 linear HDR, 3 linear SDR before Composite
    uint g_src_srgb;   // the picture's view decodes sRGB itself
    uint g_same_size;  // the model works at the picture's size
    uint g_src_w;
    uint g_src_h;
    uint g_work_w;
    uint g_work_h;
    float g_white;     // HDR10: the nits that are 1.0 (paper white)
    float g_frame_seconds; // stable meter time step
    uint g_normalization;  // 0 SDR, 11 Bounded Ratio, 12 BT.2020, 13 Direct
    uint g_reset;      // Stable: 1 cut, 2 discard history
    uint g_color;      // upper HDR grade controls only
    uint g_view;       // HDR grade preview mode
    uint g_line;       // packed HDR grade controls
    uint g_zoom;       // display peak in nits
    uint g_experiment; // mapping:2, reconstruction:2, then 3 x 7-bit percentages
    uint g_grade_low;
    uint g_grade_extra;
    uint g_input;
    uint4 g_scene0;
    uint4 g_scene1;
    float2 g_blend;
    uint g_lut_mask;
    uint g_reserved;
};

Texture2D<float4> g_src : register(t0);   // the title's picture
Texture2D<float4> g_proxy : register(t1); // resolve: what the model was shown.
Texture2D<float4> g_model : register(t2); // resolve: what the model gave
RWTexture2D<float4> g_dst : register(u0); // encode: the proxy. resolve: the picture
SamplerState g_linear : register(s0);
Texture3D<float4> g_lut1 : register(t3);
Texture3D<float4> g_lut2 : register(t4);
Texture3D<float4> g_extra : register(t5);
Texture3D<float4> g_extra2 : register(t6);
Texture3D<float4> g_agx : register(t7);
float3 graded_input(float3 exposed);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

float3 grade_for_model(float3 rgb);

float3 finite_or_zero(float3 v) {
    return float3(isfinite(v.x) ? v.x : 0.0, isfinite(v.y) ? v.y : 0.0, isfinite(v.z) ? v.z : 0.0);
}

float3 srgb_to_linear(float3 v) {
    v = saturate(v);
    return lerp(v / 12.92, pow((v + 0.055) / 1.055, 2.4), step(0.04045, v));
}

float3 linear_to_srgb(float3 v) {
    v = saturate(v);
    return lerp(v * 12.92, 1.055 * pow(max(v, 1e-8), 1.0 / 2.4) - 0.055, step(0.0031308, v));
}

// SMPTE ST 2084.
static const float PQ_M1 = 0.1593017578125;
static const float PQ_M2 = 78.84375;
static const float PQ_C1 = 0.8359375;
static const float PQ_C2 = 18.8515625;
static const float PQ_C3 = 18.6875;

float3 pq_to_nits(float3 e) {
    float3 p = pow(saturate(e), 1.0 / PQ_M2);
    return 10000.0 * pow(max(p - PQ_C1, 0.0) / max(PQ_C2 - PQ_C3 * p, 1e-6), 1.0 / PQ_M1);
}

float3 nits_to_pq(float3 nits) {
    float3 y = pow(saturate(nits / 10000.0), PQ_M1);
    return pow((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y), PQ_M2);
}

float3 bt2020_to_bt709(float3 c) {
    return float3(
        dot(c, float3(1.6604910, -0.5876411, -0.0728499)),
        dot(c, float3(-0.1245505, 1.1328999, -0.0083494)),
        dot(c, float3(-0.0181508, -0.1005789, 1.1187297)));
}

float3 bt709_to_bt2020(float3 c) {
    return float3(
        dot(c, float3(0.6274040, 0.3292820, 0.0433136)),
        dot(c, float3(0.0690970, 0.9195400, 0.0113612)),
        dot(c, float3(0.0163916, 0.0880132, 0.8955950)));
}

// The picture's value as linear light: SDR in [0, 1], HDR10 in BT.709
// with the paper white at 1 (below zero outside BT.709).
float3 decode(float3 c) {
    if (g_hdr >= 2) return finite_or_zero(c);
    if (g_hdr != 0) {
        return finite_or_zero(bt2020_to_bt709(pq_to_nits(c)) / max(g_white, 1.0));
    }
    return g_src_srgb != 0 ? saturate(c) : srgb_to_linear(c);
}

// The inverse of `decode`, in what the picture stores.
float3 encode(float3 lin) {
    if (g_hdr >= 2) return clamp(lin, -65504.0, 65504.0);
    if (g_hdr != 0) {
        return nits_to_pq(max(bt709_to_bt2020(lin), 0.0) * max(g_white, 1.0));
    }
    return linear_to_srgb(lin);
}

// Linear light into the proxy's range: one scalar on the peak channel, so
// no hue moves and no channel clips.
float3 to_proxy(float3 lin) {
    lin = max(lin, 0.0);
    if (g_hdr == 0) {
        return saturate(lin);
    }
    float m = max(lin.r, max(lin.g, lin.b));
    float t = display_toe(m);
    lin *= t / max(m, 1e-6);
    return t > 0.75 ? lin * (display_shoulder(t) / t) : lin;
}

float4 load_src(int2 at) {
    int2 q = clamp(at, int2(0, 0), int2((int)g_src_w - 1, (int)g_src_h - 1));
    return g_src.Load(int3(q, 0));
}

// Stable + cuts. One 8x8 group, one lane per lattice column.
groupshared uint stable_histogram[256];
groupshared uint stable_valid;
groupshared uint stable_shoulder;

// Work in gain EV: the negative of Generic's log2 divisor. Only reduce
// exposure if the shoulder fraction and the interpolated median warrant it.
float stable_target() {
    float fraction = (float)stable_shoulder / max(stable_valid, 1u);
    float weight = smoothstep(-6.0, -4.0, log2(max(fraction, 1e-6)));
    float target = 0.0;
    if (weight > 0.0) {
        uint rank = (stable_valid - 1u) / 2u;
        [loop] for (uint bin = 0; bin < 256; ++bin) {
            uint count = stable_histogram[bin];
            if (count > rank) {
                float within = ((float)rank + 0.5) / (float)count;
                float median = -24.0 + ((float)bin + within) * (48.0 / 256.0);
                target = weight * min(log2(0.30) - median, 0.0);
                break;
            }
            rank -= count;
        }
    }
    return target;
}

void stable_meter(uint lane) {
    [unroll] for (uint i = 0; i < 4; ++i) stable_histogram[lane + 64 * i] = 0;
    if (lane == 0) {
        stable_valid = 0;
        stable_shoulder = 0;
    }
    GroupMemoryBarrierWithGroupSync();
    [loop] for (uint row = 0; row < 36; ++row) {
        uint2 at = ((2u * uint2(lane, row) + 1u) * uint2(g_src_w, g_src_h)) / uint2(128, 72);
        float3 src = g_src.Load(int3(at, 0)).rgb;
        float m = nr_peak(decode(src));
        if (all(isfinite(src)) && m > 0.0) {
            InterlockedAdd(stable_histogram[stable_bin(m)], 1u);
            InterlockedAdd(stable_valid, 1u);
            if (m > 0.75) InterlockedAdd(stable_shoulder, 1u);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (lane != 0) return;

    // FP16 history: x = EV, y = gain. The integer part
    // nearest z is a Stable tag + tracking/pending bits. Keep the rounding
    // error too, or a slow release at high FPS can be smaller than half
    // an EV texel step and stall indefinitely. w ages the last Reset.
    float4 h = g_proxy.Load(int3(0, 0, 0));
    float tag = round(h.z);
    bool valid = g_reset != 2 && tag >= 4.0 && tag <= 7.0 && h.y > 0.0 && all(isfinite(h));
    uint flags = valid ? (uint)(tag - 4.0) : 0u;
    float prior = valid ? h.x + (h.z - tag) / 16.0 : 0.0;
    float dt = g_frame_seconds > 0.0 ? g_frame_seconds : 1.0 / 60.0;
    float age = valid ? min(h.w + dt, 0.25) : 0.25;
    bool snap = !valid || (flags & 2u) != 0 || (g_reset != 0 && age >= 0.25);
    bool tracking = (flags & 1u) != 0;
    uint floor_bin = valid ? stable_bin(exp2(-prior) / 1024.0) : 0u;
    uint lit = 0;
    [loop] for (uint bin = floor_bin + 1; bin < 256; ++bin) lit += stable_histogram[bin];

    float ev = stable_target();
    if (lit < 36) {
        // Hold through a fade. Re-prime on the first readable frame.
        if (valid) ev = prior;
        flags = (tracking ? 1u : 0u) | (snap ? 2u : 0u);
    } else if (snap) {
        flags = 0;
    } else {
        float error = ev - prior;
        tracking = abs(error) > (tracking ? 0.02 : 0.15);
        float step_seconds = min(dt, 0.1);
        ev = prior + (tracking ? clamp(error, -4.0 * step_seconds, 0.5 * step_seconds) : 0.0);
        flags = tracking ? 1u : 0u;
    }
    float rounded = f16tof32(f32tof16(ev));
    g_dst[uint2(0, 0)] = float4(rounded, exp2(ev), 4.0 + flags + (ev - rounded) * 16.0,
                                g_reset != 0 ? 0.0 : age);
}

// Display downsamples signed linear light before the curve. Measure
// overlap in integer multiples of 1/work per axis so neighbouring pixels
// share an exact boundary, including at fractional scales such as 67%.
float3 display_area(uint2 tid) {
    uint2 src = uint2(g_src_w, g_src_h);
    uint2 work = uint2(g_work_w, g_work_h);
    uint2 lo = tid * src;
    uint2 hi = lo + src;
    uint2 first = lo / work;
    uint2 end = (hi + work - 1u) / work;
    float3 sum = 0.0;
    [loop] for (uint y = first.y; y < end.y; ++y) {
        [loop] for (uint x = first.x; x < end.x; ++x) {
            uint2 p = uint2(x, y) * work;
            uint2 w = min(p + work, hi) - max(p, lo);
            sum += decode(g_src.Load(int3(x, y, 0)).rgb) * float(w.x * w.y);
        }
    }
    return sum / float(src.x * src.y);
}

// Rational shoulder with unit slope at the knee. At 50%, p=1 maps to
// 0.85 and p=2 to 0.94375. Preserve channel ratios, even above white.
float3 neural_input(float3 src, float gain) {
    uint mapping = g_experiment & 3u;
    float3 rgb = max(src * gain, 0.0);
    bool graded = g_input == 1u && (g_lut_mask & 3u) == 3u;
    [branch] if (graded) {
        float3 mapped = graded_input(rgb);
        if (all(isfinite(mapped))) rgb = mapped;
    }
    if ((graded || g_input == 2u) && (g_grade_low | g_color | g_grade_extra | g_line) != 0u)
        rgb = grade_for_model(rgb);
    rgb = max(rgb, 0.0);
    if (g_hdr == 3u) return graded ? saturate(rgb) : to_proxy(rgb);
    float p = nr_peak(rgb);
    float lift = float((g_experiment >> 11) & 127u) * 0.01;
    if (lift > 0.0 && p > 0.0) {
        float amount = lift * (1.0 - smoothstep(0.02, 0.10, p));
        rgb *= lerp(p, display_toe(p), amount) / max(p, 1e-8);
    }
    if (mapping == 0u) return to_proxy(rgb);
    float compression = float((g_experiment >> 4) & 127u) * 0.01;
    float width = 0.60 * compression;
    float knee = 1.0 - width;
    p = nr_peak(rgb);
    if (p <= knee) return rgb;
    float outPeak = 1.0 - width * width / max(p - knee + width, 1e-8);
    return rgb * (outPeak / max(p, 1e-8));
}

void encode_pass(uint2 tid) {
    if (tid.x >= g_work_w || tid.y >= g_work_h) {
        return;
    }
    if (g_hdr != 0) {
        float gain = 1.0;
        [branch] if (g_input != 2u)
            gain = g_proxy.Load(int3(0, 0, 0)).y;
        float3 src;
        [branch] if (g_same_size != 0) src = decode(g_src.Load(int3(tid, 0)).rgb);
        else src = display_area(tid);
        float3 proxy = neural_input(src, gain);
        g_dst[tid] = float4(linear_to_srgb(proxy), 1.0);
        return;
    }
    // Four taps across the pixel's footprint in the picture, averaged in
    // the proxy's linear light; at the same size all four are the pixel.
    float2 span = float2((float)g_src_w / (float)g_work_w, (float)g_src_h / (float)g_work_h);
    float2 centre = (float2(tid) + 0.5) * span;
    float3 sum = float3(0.0, 0.0, 0.0);
    [unroll] for (int i = 0; i < 4; ++i) {
        float2 offset = float2((i & 1) != 0 ? 0.25 : -0.25, (i & 2) != 0 ? 0.25 : -0.25) * span;
        int2 at = int2(floor(centre + offset));
        sum += saturate(decode(load_src(at).rgb));
    }
    g_dst[tid] = float4(linear_to_srgb(sum * 0.25), 1.0);
}

// Keep an invalid sample detectable by resolve instead of saturating it.
float3 display_texel(Texture2D<float4> tex, int2 at) {
    float3 v = tex.Load(int3(at, 0)).rgb;
    return all(isfinite(v)) ? srgb_to_linear(v) : v;
}

// Decode each tap before interpolating.
float3 display_sample(Texture2D<float4> tex, uint2 tid) {
    float2 pos = (float2(tid) + 0.5) * float2(g_work_w, g_work_h)
                 / float2(g_src_w, g_src_h) - 0.5;
    int2 limit = int2(g_work_w, g_work_h) - 1;
    int2 a = clamp(int2(floor(pos)), int2(0, 0), limit);
    int2 b = min(a + 1, limit);
    float2 f = saturate(pos - float2(a));
    return lerp(lerp(display_texel(tex, a), display_texel(tex, int2(b.x, a.y)), f.x),
                lerp(display_texel(tex, int2(a.x, b.y)), display_texel(tex, b), f.x), f.y);
}

float3 resolve_output(float3 rgb) {
    rgb = finite_or_zero(rgb);
    return encode(rgb);
}

// Invert y=x+a*x/(x+.001) only in the shadow protection interval.
// The full lift applies below .02, above the .015625 trust cutoff.
float undo_toe(float y, float a) {
    float b = 0.001 + a - y;
    return 0.5 * (sqrt(b*b + 0.004*y) - b);
}

float protection_peak(float y) {
    float lift = float((g_experiment >> 11) & 127u) * 0.01;
    if (lift == 0.0 || y >= 0.05) return y;
    bool reno = (g_experiment & 3u) == 0u;
    if (reno) y = undo_toe(y, 0.014);
    y = undo_toe(y, 0.014 * lift);
    return reno ? display_toe(y) : y;
}

void resolve_pass(uint2 tid) {
    if (tid.x >= g_src_w || tid.y >= g_src_h) {
        return;
    }
    float4 source = g_src.Load(int3(tid, 0));
    float3 original = decode(source.rgb);
    float3 shown;
    float3 given;
    if (g_hdr != 0) {
        [branch] if (g_same_size != 0) {
            shown = display_texel(g_proxy, tid);
            given = display_texel(g_model, tid);
        } else {
            shown = display_sample(g_proxy, tid);
            given = display_sample(g_model, tid);
        }
        float alpha = isfinite(source.a) ? source.a : 1.0;
        if (all(given == shown) || !all(isfinite(given)) || !all(isfinite(shown))) {
            g_dst[tid] = float4(finite_or_zero(source.rgb), alpha);
            return;
        }
        // SDR inline must return linear light for the later game Composite.
        // Transfer only the model edit, independent of HDR settings.
        if (g_hdr == 3u) {
            float3 scale = (given + 0.05) / (shown + 0.05);
            g_dst[tid] = float4(resolve_output((max(original, 0.0) + 0.05) * scale - 0.05
                + min(original, 0.0)), alpha);
            return;
        }
        uint method = (g_experiment >> 2) & 3u;
        float protection = float((g_experiment >> 18) & 127u) * 0.01;
        float trust = lerp(1.0, smoothstep(1.0 / 1024.0, 1.0 / 64.0, protection_peak(nr_peak(shown))), protection);
        float3 result;
        [branch] if (method == 1u) {
            float3 wide = display_resolve(bt709_to_bt2020(original), bt709_to_bt2020(shown),
                bt709_to_bt2020(given), float3(0.2627, 0.6780, 0.0593), trust);
            result = bt2020_to_bt709(wide);
        } else if (method == 2u) {
            // Direct per-channel transfer on HDR. A zero channel has no
            // measurable ratio, so use the same floor on both sides.
            float3 ratio = max(given, 1.0 / 1024.0) / max(shown, 1.0 / 1024.0);
            result = original * lerp(1.0, ratio, trust);
        } else {
            result = display_resolve(original, shown, given,
                float3(0.212639, 0.715169, 0.072192), trust);
        }
        if (trust <= 0.0 || !all(isfinite(result))) {
            g_dst[tid] = source;
            return;
        }
        float peak = nr_peak(abs(result));
        if (peak > 65504.0) result *= 65504.0 / peak;
        bool copy = all(result == original);
        g_dst[tid] = float4(copy ? finite_or_zero(source.rgb) : resolve_output(result), alpha);
        return;
    }
    // SDR Present: no HDR ratio, grading, metering or shadow protection.
    [branch] if (g_same_size != 0) {
        given = g_model.Load(int3(tid, 0)).rgb;
        g_dst[tid] = all(isfinite(given)) ? float4(given, source.a) : source;
    } else {
        given = display_sample(g_model, tid);
        g_dst[tid] = all(isfinite(given)) ? float4(linear_to_srgb(given), source.a) : source;
    }
}

[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    if (g_mode == 2) {
        stable_meter(tid.x + 8 * tid.y);
    } else if (g_mode == 0) {
        encode_pass(tid.xy);
    } else {
        resolve_pass(tid.xy);
    }
}
