// Display adjustment for the game's HDR10 presentation.
float display_delta(uint word, uint shift) {
    return float(((word >> shift) + 128u) & 255u) - 128.0;
}

float3 grade_with_percentages(float3 rgb, uint low, uint upper) {
    if ((low | upper) == 0) return rgb;
    // Match hdr::grade_edit. Apply the percentage as a linear gain at
    // full weight and keep the original exposure falloff in the midtones.
    float shadows = log2(1.0 + display_delta(low, 0) * 0.01);
    float contrast = display_delta(low, 8) * 0.01;
    float black = display_delta(low, 16) * 0.01;
    float saturation = display_delta(upper, 0) * 0.01;
    float gamut = display_delta(upper, 8) * 0.01;
    float highlights = log2(1.0 + display_delta(upper, 16) * 0.01);

    float y = max(dot(rgb, LUMA), 0.0);
    // Pivot contrast at 1% of reference white. Bound the change at the
    // dark end and fade both controls away before reaching midtones.
    float x = log2(max(y, 1e-7) * 100.0);
    float slope = x * rsqrt(1.0 + 0.25 * x * x);
    float ev = (shadows + contrast * slope) * (1.0 - smoothstep(0.0, 4.0, x));

    rgb += (rgb - y) * saturation;
    if (gamut > 0.0) {
        // Distance from neutral towards the BT.709 primary boundary.
        // A soft knee at 80% reduces chroma along the same hue direction.
        float distance = y - min(rgb.r, min(rgb.g, rgb.b));
        float knee = 0.8 * y;
        if (distance > knee) {
            float d = distance - knee;
            float room = y - knee;
            float target = knee + room * d / max(room + d, 1e-8);
            rgb = lerp(rgb, y + (rgb - y) * (target / max(distance, 1e-8)), gamut);
        }
    }
    // Change highlight exposure, without adding a second tone mapper.
    float high = smoothstep(0.5, 2.0, y);
    if (highlights > 0.0) {
        float peak = max(rgb.r, max(rgb.g, rgb.b)) * g_white / max(float(g_zoom), 1.0);
        high *= 1.0 - smoothstep(0.25, 1.0, peak);
    }
    float gain = exp2(ev + highlights * high);
    // Only the explicit black control raises zero, fading to zero at one nit.
    float toe = saturate(1.0 - y * gain * g_white);
    return rgb * gain + black * toe * toe / max(g_white, 1.0);
}

// Grade the already display-referred scene, retaining the game's LUT.
// Values refer to the linear reference white, independent of HUD brightness.
float3 display_adjust(float3 c, uint tone, uint color) {
    float y = max(dot(c, LUMA), 0.0);
    if (y <= 0.0) return c;
    float exposure = 1.0 + 0.01 * display_delta(tone, 0);
    float contrast = 0.009 * display_delta(tone, 8);
    float brightContrast = 0.008 * display_delta(tone, 16);
    float brightSat = 0.02 * display_delta(tone, 24);
    float blowout = 0.01 * display_delta(color, 0);
    float flare = 0.01 * display_delta(color, 8);
    float white = max(g_white, 1.0);
    float peak = max(float(g_zoom) / white, 1.0);
    float gain = exposure;
    // A bounded log slope keeps the pivot at diffuse grey. The highlight
    // slope starts flat at paper white and does not touch darker colours.
    if (contrast != 0.0 || brightContrast != 0.0) {
        float x = log2(max(y, 1e-8));
        float g = x - log2(0.18);
        float h = max(x, 0.0);
        float mid = g * rsqrt(1.0 + 0.09 * g * g);
        float high = h * h * rsqrt((1.0 + h*h) * (1.0 + 0.1*h*h));
        gain *= exp2(contrast * mid + brightContrast * high);
    }
    if (flare > 0.0) {
        // Compensate veiling glare without subtracting a hard black level.
        float knee = flare * flare * (1.0 - smoothstep(0.0, 0.18, y)) / white;
        gain *= y / max(y + knee, 1e-10);
    }
    if (gain > 1.0) {
        // Keep existing bright light. Only the added light rolls off.
        float channel = nr_peak(bt709_to_bt2020(c));
        float room = max(peak - channel, 0.0);
        float extra = channel * (gain - 1.0);
        gain = 1.0 + (gain - 1.0) * room / max(room + extra, 1e-8);
    }
    c *= gain;
    if (brightSat != 0.0 || blowout != 0.0) {
        float light = y * gain;
        float vibrance = 1.0 + brightSat * smoothstep(0.5, 2.0, light);
        float bleach = blowout * smoothstep(0.25, 1.0, light / peak);
        float saturation = vibrance * (1.0 - bleach);
        if (saturation > 1.0) {
            // Bound additional saturation by the available BT.2020 channels.
            float3 wide = bt709_to_bt2020(c);
            float lo = min(wide.r, min(wide.g, wide.b));
            float hi = nr_peak(wide);
            float room = min(max(lo, 0.0) / max(light-lo, 1e-8),
                             max(peak-hi, 0.0) / max(hi-light, 1e-8));
            saturation = min(saturation, 1.0 + room);
        }
        c += (c - light) * (saturation - 1.0);
    }
    return c;
}

// Graded and Final input copy. The real output is graded separately
// after the model delta has been applied to the ungraded source.
float3 grade_for_model(float3 rgb) {
    float strength = saturate(1.0 + 0.01 * display_delta(g_line, 16));
    float3 adjusted = grade_with_percentages(rgb, g_grade_low, g_color);
    if ((g_grade_extra | (g_line & 65535u)) != 0)
        adjusted = display_adjust(adjusted, g_grade_extra, g_line);
    return lerp(rgb, adjusted, strength);
}

// Input and output are PQ BT.2020. Grade controls use g_work_w and g_color.
// A straight copy on the right avoids a PQ round trip for the control.
[numthreads(8, 8, 1)]
void display_hdr10(uint3 tid : SV_DispatchThreadID) {
    if (tid.x >= g_src_w || tid.y >= g_src_h) return;
    float4 src = g_src.Load(int3(tid.xy, 0));
    float strength = saturate(1.0 + 0.01 * display_delta(g_line, 16));
    uint extra = g_work_h | (g_line & 65535u);
    if ((g_work_w == 0 && g_color == 0 && extra == 0) || strength == 0.0 || (g_view == 2 && tid.x >= g_src_w / 2)) {
        g_dst[tid.xy] = src;
        return;
    }
    float3 rgb = decode(src.rgb);
    float3 outRGB = grade_with_percentages(rgb, g_work_w, g_color);
    [branch] if (extra != 0) outRGB = display_adjust(outRGB, g_work_h, g_line);
    if (strength < 1.0) outRGB = lerp(rgb, outRGB, strength);
    g_dst[tid.xy] = all(outRGB == rgb) ? src : float4(encode(finite_or_zero(outRGB)), src.a);
}
