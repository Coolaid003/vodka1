// Replaces RenoDXConfig from sov87/hdr-larp 1.3.0. Adapted from its
// compute_shader_data(), apply_preset() and per-stage bindings (GPL-3.0-or-later).
// Eight root constants, packed identically for all stages. The mode is
// offset by one so that zero always means Off, not Vanilla+.
cbuffer RenoDXConfig : register(b13, space50)
{
    float native_mode;
    float rdx_peak_nits;
    float rdx_game_nits;
    uint  rdx_heap_view_slot;
    float rdx_color_grade_strength;
    float rdx_flare;
    float native_hud_nits;
    uint  native_flags;
};

#define rdx_tone_map_type (native_mode - 1.0f)
#define rdx_flags (native_mode > 0.5f ? 1.0f : 0.0f)
#if NATIVE_COMPOSITE
// The composite uses UI nits as screen-gradient strength. Keep the game's
// selection when comparing curves. Vodka's requested strips are independent.
// Keep user-requested gradient, overlay and vignette strips even when Off.
#define rdx_ui_nits 1.0f
#define rdx_ui_flags (float(native_flags & 7u))

// The two controls interpolate the same pre-LUT2 scene signal. Equal
// weights take the exact old lerp, including signed wide-gamut channels.
float native_color_strength()
{
    return float((native_flags >> 4u) & 127u) / 100.0f;
}

float3 mix_scene_grade(float3 neutral, float3 graded, float tone, float color)
{
    // Tone and color may be divided by 100 on different devices. Their
    // resolution is 1%, so allow for the last rounding bit on either side.
    if (abs(tone - color) < 0.0001f) return lerp(neutral, graded, tone);
    const float3 weights = float3(0.2126f, 0.7152f, 0.0722f);
    float3 donor = lerp(neutral, graded, color);
    float target = max(dot(lerp(neutral, graded, tone), weights), 0.0f);
    float y = dot(donor, weights);
    // Fade undefined chromaticity near black. Bound only the ratio, never
    // individual negative RGB components of a valid wide-gamut color.
    float3 chroma = (donor - y) / max(y, 1e-5f);
    float limit = max(abs(chroma.r), max(abs(chroma.g), abs(chroma.b)));
    chroma *= 16.0f / max(16.0f, limit);
    return target * (1.0f + chroma * smoothstep(0.0f, 1e-5f, y));
}
#else
// Only neutralize black/contrast if the HUD inverse is synchronized too.
#define rdx_ui_nits native_hud_nits
#define rdx_ui_flags (float((native_flags >> 3u) & 1u))
#endif

#define rdx_exposure 1.0f
#define rdx_highlights 1.0f
#define rdx_shadows (native_mode == 8.0f ? 0.5f : 1.0f)
#define rdx_contrast (native_mode == 8.0f ? 1.25f : 1.0f)
#define rdx_saturation (native_mode == 8.0f ? 1.25f : 1.0f)
#define rdx_highlight_saturation 1.0f
#define rdx_blowout 0.0f
#define rdx_hue_correction (native_mode == 3.0f ? 0.80f : 0.75f)
#define rdx_vignette_strength 1.0f
#define rdx_white_clip 0.0f
#define rdx_shoulder_start 0.0f
#define rdx_psychov_cone_response_exponent 1.0f
#define rdx_psychov_adaptive_anchor 0.18f
#define rdx_psychov_background_anchor 0.18f
#define rdx_psychov_gamut_compression 1.0f
// Mode 10 takes the test35 defaults, including BT.709 gamut compression.
#define rdx_psychov_target_gamut (native_mode == 10.0f ? 0.0f : 1.0f)
#define rdx_psychov_compression 1.0f
#define rdx_psychov_human_gamut_conditioning 0.0f
#define rdx_psychov_gamut_fill 0.0f
#define rdx_psychov_fit_mode 2.0f
#define rdx_psychov_fit_power 0.0f
