// Blender 5.0 OCIO: Linear Rec.709 -> AgX - HDR 1000 nits -> Rec.2100 PQ.
// The cube is HLG encoded. Return linear AP1 in nits for the shared PQ pass.
float3 agx_log_grid(float3 scene709)
{
    // Linear Rec.709 to FilmLight E-Gamut, including the OCIO white adaptation.
    float3 eg = mul(float3x3(
        .55937110, .30478334, .13584556,
        .07622071, .78797180, .13580747,
        .06552671, .16454676, .76992650), scene709);
    return 56.0 * saturate((log2(max(eg, 1e-8)) + 12.47393) / 25.0);
}

// Tetrahedral interpolation as specified in config.ocio. Sorting the axes
// selects the four vertices, including the boundary at grid coordinate 56.
float3 agx_sample(Texture3D<float4> cube, float3 grid)
{
    int3 base = min(int3(grid), 55);
    float3 f = grid - float3(base);
    int3 a = int3(1,0,0), b = int3(0,1,0), c = int3(0,0,1);
    if (f.y > f.x) { f.xy = f.yx; int3 t = a; a = b; b = t; }
    if (f.z > f.y) { f.yz = f.zy; int3 t = b; b = c; c = t; }
    if (f.y > f.x) { f.xy = f.yx; int3 t = a; a = b; b = t; }
    return cube.Load(int4(base, 0)).rgb * (1.0 - f.x)
         + cube.Load(int4(base + a, 0)).rgb * (f.x - f.y)
         + cube.Load(int4(base + a + b, 0)).rgb * (f.y - f.z)
         + cube.Load(int4(base + 1, 0)).rgb * f.z;
}

float3 agx_linear_nits(float3 hlg)
{
    const float a = .17883277;
    const float b = 1.0 - 4.0 * a;
    const float c = .5 - a * log(4.0 * a);
    float3 rgb = lerp(hlg * hlg / 3.0, (exp((hlg - c) / a) + b) / 12.0, step(.5, hlg));
    float y = dot(rgb, float3(.2627, .6780, .0593));
    return rgb * (1000.0 * pow(max(y, 0.0), .2));
}

// Display adaptation is separate from the reference transform. At the
// default scene slider (203), 18% gray stays at Blender's ~18.1 nits.
// Compress only when the scaled reference would exceed the chosen peak.
float3 agx_fit(float3 rgb, float scale, float peak)
{
    rgb *= scale;
    float reference = scale * 1000.0;
    float m = max(max(rgb.r, rgb.g), rgb.b);
    float knee = 0.5 * peak;
    if (peak < reference && m > knee) {
        float d = m - knee;
        float fitted = knee + d / (1.0 + d * (rcp(peak - knee) - rcp(reference - knee)));
        rgb *= min(fitted, peak) / m;
    }
    return rgb;
}

float3 agx_display(float3 scene709, float white, float peak)
{
    Texture3D<float4> cube = ResourceDescriptorHeap[native_flags >> 11u];
    float3 rgb = agx_linear_nits(agx_sample(cube, agx_log_grid(scene709)));
    // The packed Blender cube maps 18% gray to 18.10242 nits. Align this
    // single anchor before the existing peak fit. Do not re-expose the input.
    float referenceWhite = native_mode == 11.0f ? (18.10242f / 0.18f) : 203.0f;
    rgb = agx_fit(rgb, white / referenceWhite, peak);
    if (rdx_flare > 0.001) {
        float y = dot(rgb, float3(.2627, .6780, .0593));
        rgb *= y / (y + rdx_flare * .005 * white);
    }
    return mul(renodx::color::BT2020_TO_AP1_MAT, rgb);
}
