// Standalone cs_5_1 specialization. Derived from the local native HDR pack.
// test35.hlsl: keep the exact face fit, omit diagnostics and optional conditioning.
// HDR-LARP Composite grading adapted from sov87/hdr-larp under GPL-3.0-or-later.
/*
 * Copyright (C) 2026 Carlos Lopez
 * SPDX-License-Identifier: MIT
 *
 * Offline experimental observer response and target-volume fit.
 * Input/output: extended linear BT.709, D65, reference-white-relative units.
 * Target: BT.709 for mode zero, otherwise BT.2020; output stays BT.709.
 * Input/output adaptation anchors are linear BT.709 signals, not fixed grays.
 * Source selection is retained for argument compatibility; transport is
 * already BT.709 and is converted directly without source-gamut contraction.
 *
 * Optional human-boundary conditioning consumes the original cone excursion.
 * It moves the boundary color along exposure using the local A/C speed trade,
 * then applies finite cone response and the Mean-A2 angular midpoint.
 * Enabled compensation floors unsupported input components after conditioning.
 * Disabled compensation trusts inputs and parameters, without repair or guards.
 * Undefined conditioning trades return quiet NaN.
 * Zero cones use the finite response's exact zero limit, not a signed policy.
 *
 * Default target fitting uses adaptation-relative Contrast Trade with exact
 * face contact (power zero denotes the infinite-power limit).
 * Zero power selects exact fitting. No Yf pivot is introduced.
 * None bypasses target fitting; RGB Clip independently clamps target channels.
 * gamut_fill selects exact faces instead of the rounded fit.
 * No exposure shift or contact search
 * is used by the public path. Legacy envelope functions remain diagnostic.
 * Containment assumes valid response parameters and an interior mean;
 * monotonicity of the fitted exposure trajectory is not guaranteed.
 * Only RGB Clip clamps channels. Zero cones have a nonwhite high-exposure limit.
 * Conditioning's zero-boundary interior guard is numerical, not physiology.
 */
static const int PSYCHO35_SOURCE_BOUNDARY_NONE = 0;
static const int PSYCHO35_SOURCE_BOUNDARY_BT709 = 1;
static const int PSYCHO35_SOURCE_BOUNDARY_BT2020 = 2;
static const int PSYCHO35_SOURCE_BOUNDARY_AP1 = 3;

// Explicit transport data: BT.709/BT.2020 D65 and the Stockman-CVRL
// two-degree XYZ fit. Keep the observer basis paired with the boundary data.
static const float3x3 PSYCHO35_BT709_TO_XYZ = float3x3(
    .4123907993f, .3575843394f, .1804807884f,
    .2126390059f, .7151686788f, .0721923154f,
    .0193308187f, .1191947798f, .9505321522f);
static const float3x3 PSYCHO35_XYZ_TO_BT709 = float3x3(
    3.2409699419f, -1.5373831776f, -.4986107603f,
    -.9692436363f, 1.8759675015f, .0415550574f,
    .0556300797f, -.2039769589f, 1.0569715142f);
static const float3x3 PSYCHO35_XYZ_TO_BT2020 = float3x3(
    1.7166511880f, -.3556707838f, -.2533662814f,
    -.6666843518f, 1.6164812366f, .0157685458f,
    .0176398574f, -.0427706133f, .9421031212f);
static const float3x3 PSYCHO35_XYZ_TO_LMS = float3x3(
    .2670502842655792f, .8471990148492798f, -.03470416612462053f,
    -.38706882411220156f, 1.165429935890458f, .10302286696614202f,
    .026727793989083093f, -.02729131667566509f, .5333267257603284f);
static const float3x3 PSYCHO35_LMS_TO_XYZ = transpose(float3x3(
                                                cross(PSYCHO35_XYZ_TO_LMS[1], PSYCHO35_XYZ_TO_LMS[2]),
                                                cross(PSYCHO35_XYZ_TO_LMS[2], PSYCHO35_XYZ_TO_LMS[0]),
                                                cross(PSYCHO35_XYZ_TO_LMS[0], PSYCHO35_XYZ_TO_LMS[1])))
                                            / dot(PSYCHO35_XYZ_TO_LMS[0], cross(PSYCHO35_XYZ_TO_LMS[1], PSYCHO35_XYZ_TO_LMS[2]));
static const float3x3 PSYCHO35_BT709_TO_LMS_MAT = mul(PSYCHO35_XYZ_TO_LMS, PSYCHO35_BT709_TO_XYZ);
static const float3x3 PSYCHO35_LMS_TO_BT709_MAT = mul(PSYCHO35_XYZ_TO_BT709, PSYCHO35_LMS_TO_XYZ);
static const float3x3 PSYCHO35_LMS_TO_BT2020_MAT = mul(PSYCHO35_XYZ_TO_BT2020, PSYCHO35_LMS_TO_XYZ);
static const float3 PSYCHO35_YF_WEIGHTS = float3(.68990272f, .34832189f, 0.f);
static const float3 PSYCHO35_MB_WEIGHTS = float3(.68990272f, .34832189f, .0371597069161f);
static const float3 PSYCHO35_D65_WHITE_LMS = mul(PSYCHO35_BT709_TO_LMS_MAT, 1.f.xxx);
static const float PSYCHO35_D65_WHITE_YF = dot(PSYCHO35_YF_WEIGHTS, PSYCHO35_D65_WHITE_LMS);
static const float3 PSYCHO35_D65_ALPHA = PSYCHO35_YF_WEIGHTS * PSYCHO35_D65_WHITE_LMS / PSYCHO35_D65_WHITE_YF;
static const float2 PSYCHO35_MB_WHITE = (PSYCHO35_D65_WHITE_LMS * PSYCHO35_MB_WEIGHTS).xz / PSYCHO35_D65_WHITE_YF;

struct Psycho35Reference {
  float3 source_ratio;
  float3 log_source_ratio;
  float3 anchor_power;
  float3 input_exponent;
  float response_power;
  float response_compression;
  float peak;
  int target;
  float source_log_radius;
};

struct Psycho35Sample {
  float mean;
  float mean_derivative;
  float headroom;
  float3 residual;
  float3 derivative;
  bool midpoint;
};

// Exact mean on equal-component vectors; reused by reference and public path.
float psycho35_Mean(float3 v) {
  return v.x + ((v.y - v.x) + (v.z - v.x)) / 3.f;
}

// Diagnostic: direct evaluation, with the near-zero approximation disabled.
// Small x may round away in 1+x; retained temporarily for comparison.
float psycho35_Log1p(float x) {
  return log(1.f + x);
}

float3 psycho35_TargetResidual(float3 normalized_lms, int target) {
  float3 physical_lms = normalized_lms * PSYCHO35_D65_WHITE_LMS;
  return target == 0 ? mul(PSYCHO35_LMS_TO_BT709_MAT, physical_lms)
                     : mul(PSYCHO35_LMS_TO_BT2020_MAT, physical_lms);
}

// Log-domain evaluation of the SAME finite response for look-ahead and output.
// log_tail is log(1-u^h), not a subtraction from rounded u.
void psycho35_ResponseLogs(float log_q, float k, float n, float h,
                           out float log_u, out float log_tail, out float log_deficit) {
  float latent = log(k) - psycho35_Log1p(-k) + n * log_q;
  float correction = psycho35_Log1p(exp(-abs(latent)));
  log_u = (min(latent, 0.f) - correction) / h;
  log_tail = -max(latent, 0.f) - correction;
  // In this tail, 1-u = (1-u^h)/h to float precision. Keeping its
  // logarithm preserves direction even when u and its deficit underflow.
  log_deficit = latent > 20.f ? log_tail - log(h)
                            : log(abs(log_u) < .01f
                                      ? -log_u * (1.f + log_u * (.5f + log_u * (1.f / 6.f + log_u / 24.f)))
                                      : 1.f - exp(log_u));
}

// Public diagnostic reference stage, also used by constraint and RGB entry.
// Derivatives are with respect to input stops on a fixed branch/chart.
Psycho35Sample psycho35_ReferenceAt(Psycho35Reference reference, float exposure_stops) {
  Psycho35Sample resp;
  float3 response, deficit, response_derivative;
  [unroll] for (int i = 0; i < 3; ++i) {
    if (reference.source_ratio[i] == 0.f) {
      response[i] = 0.f;
      deficit[i] = 1.f;
      response_derivative[i] = 0.f;
    } else {
      float log_u, log_tail, log_deficit;
      psycho35_ResponseLogs(reference.log_source_ratio[i] + exposure_stops * log(2.f),
                  reference.anchor_power[i], reference.input_exponent[i],
                  reference.response_compression, log_u, log_tail, log_deficit);
      response[i] = exp(log_u);
      deficit[i] = exp(log_deficit);
      response_derivative[i] = log(2.f) * reference.input_exponent[i] / reference.response_compression * exp(log_u + log_tail);
    }
  }
  float response_mean = psycho35_Mean(response);
  float mean_derivative = psycho35_Mean(response_derivative);
  float3 response_residual = response_mean > .5f ? psycho35_Mean(deficit) - deficit : response - response_mean;
  float3 residual_derivative = response_derivative - mean_derivative;
  // Normalize before squaring: length(v) can underflow even when v itself
  // is representable. Keep tiny tail residuals on the same angular chart.
  float residual_scale = max(abs(response_residual.x), max(abs(response_residual.y), abs(response_residual.z)));
  float3 scaled_residual = residual_scale > 0.f ? response_residual / residual_scale : 0.f;
  float scaled_radius = length(scaled_residual);
  float radius = residual_scale * scaled_radius;
  float3 direction = scaled_radius > 0.f ? scaled_residual / scaled_radius : 0.f;
  float radius_derivative = dot(direction, residual_derivative);
  // Carry C * e' rather than e'. The final residual derivative needs this
  // product only, so there is no reason to divide by a vanishing C.
  float3 radius_times_direction_derivative = residual_derivative - direction * radius_derivative;
  float3 source = reference.source_ratio - psycho35_Mean(reference.source_ratio);
  float source_radius = length(source);
  // Exact neutral/zero-radius limits retain the unrotated response. There is
  // no exposure-dependent threshold switching off a nondegenerate midpoint.
  resp.midpoint = source_radius > 0.f && radius > 0.f;
  if (resp.midpoint) {
    float3 midpoint_direction = source / source_radius + direction;
    float midpoint_length = length(midpoint_direction);
    if (midpoint_length > 0.f) {
      direction = midpoint_direction / midpoint_length;
      radius_times_direction_derivative = (radius_times_direction_derivative
                   - direction * dot(direction, radius_times_direction_derivative)) / midpoint_length;
    } else {
      resp.midpoint = false;
    }
  }
  resp.mean = reference.peak * response_mean;
  resp.mean_derivative = reference.peak * mean_derivative;
  resp.headroom = reference.peak * psycho35_Mean(deficit);
  resp.residual = reference.peak * radius * direction;
  resp.derivative = reference.peak * (radius_derivative * direction + radius_times_direction_derivative);
  return resp;
}
float3 psychotm_test35(
    float3 bt709_linear_input,
    float peak_value = 1000.f / 203.f,
    float exposure = 1.f,
    float highlights = 1.f,
    float shadows = 1.f,
    float contrast = 1.f,
    float purity_scale = 1.f,
    float bleaching_intensity = 1.f,     // Reserved compatibility argument.
    float clip_point = 100.f,            // Reserved compatibility argument.
    float hue_restore = 1.f,             // Reserved compatibility argument.
    float encoded_response_power = 1.f,  // Reserved compatibility argument.
    int white_curve_mode = 0,            // Reserved compatibility argument.
    float cone_response_exponent = 1.f,
    float3 current_adaptive_state_bt709 = 0.18f,
    float3 current_background_state_bt709 = 0.18f,
    float gamut_compression = 1.f,
    int gamut_compression_mode = 0,
    float adaptive_normalization = 1.f,  // Reserved compatibility argument.
    float compression = 1.f,
    int source_boundary = PSYCHO35_SOURCE_BOUNDARY_BT709,
    bool human_gamut_conditioning = false,
    bool gamut_fill = false,
    int fit_mode = 2,  // 0: none, 1: RGB clip, 2: A exact, 3: A smooth, 4: contrast trade.
    float fit_power = 0.f) {  // Zero selects exact fitting; positive values set smooth-fit power.
  // The public signal is extended BT.709 regardless of source metadata.
  // Do not round-trip through a bounded RGB gamut or change its excursion.
  float3 input_lms = mul(PSYCHO35_BT709_TO_LMS_MAT, bt709_linear_input * exposure);
  float3 anchor_in = mul(PSYCHO35_BT709_TO_LMS_MAT, current_adaptive_state_bt709);
  float3 anchor_out = all(current_background_state_bt709 == current_adaptive_state_bt709)
                          ? anchor_in
                          : mul(PSYCHO35_BT709_TO_LMS_MAT, current_background_state_bt709);
  if (highlights != 1.f || shadows != 1.f) {
    float input_yf = dot(PSYCHO35_YF_WEIGHTS, input_lms);
    float anchor_yf = dot(PSYCHO35_YF_WEIGHTS, anchor_in);
    float graded_y = input_yf;
    if (highlights != 1.f) {
      float ratio = graded_y / anchor_yf;
      float blend = graded_y > anchor_yf ? saturate(log2(ratio) / log2(1.f / anchor_yf)) : 0.f;
      blend = blend * blend * blend * (blend * (blend * 6.f - 15.f) + 10.f);
      float shaped = pow(ratio, abs(highlights - 1.f));
      graded_y = highlights > 1.f ? graded_y * lerp(1.f, shaped, blend)
                                  : graded_y / lerp(1.f, shaped, blend);
    }
    if (shadows != 1.f) {
      float ratio = graded_y / anchor_yf;
      float blend = graded_y > anchor_yf * exp2(-4.f) ? saturate(log2(ratio) / -4.f) : 1.f;
      blend = blend * blend * blend * (blend * (blend * 6.f - 15.f) + 10.f);
      float anchor_squared = anchor_yf * anchor_yf;
      float target_y;
      if (shadows > 1.f) {
        target_y = graded_y * (1.f - anchor_squared) + anchor_squared * anchor_yf * pow(ratio, 2.f - shadows);
      } else {
        float gain = 1.f + anchor_squared;
        float toe = gain * pow(ratio, 1.f - shadows) / (2.f * anchor_squared);
        if (ratio >= 0.f && toe < 1.f) {
          // The original darkening factor is 1 - 0.5 / toe. Match its
          // value and slope at toe == 1 and keep a positive slope to black.
          target_y = graded_y * gain * (.25f + .25f * toe * toe);
        } else {
          target_y = graded_y * gain - anchor_squared * anchor_yf * pow(ratio, shadows);
        }
      }
      graded_y = lerp(graded_y, target_y, blend);
    }
    if (input_yf != 0.f) input_lms *= graded_y / input_yf;
  }
  // Purity grading retains adaptation-relative physiological Yf. It is a
  // user control, not an implicit source-boundary contraction.
  float3 source_ratio = input_lms / anchor_in;
  if (purity_scale != contrast) {
    float neutral_ratio = dot(PSYCHO35_YF_WEIGHTS, input_lms) / dot(PSYCHO35_YF_WEIGHTS, anchor_in);
    float3 purity_direction = source_ratio - neutral_ratio;
    float purity_amount = purity_scale / contrast;
    // Purity extrapolation must not turn a valid cone input negative before
    // the logarithmic response. Bound the common amount, not individual cones;
    // this retains the grading ray and its adaptation-relative weighted mean.
    // Originally unsupported inputs still follow the conditioning policy below.
    if (all(source_ratio >= 0.f) && neutral_ratio > 0.f && purity_amount > 1.f) {
      [unroll] for (int cone = 0; cone < 3; ++cone) {
        if (purity_direction[cone] < 0.f) {
          purity_amount = min(purity_amount, neutral_ratio / -purity_direction[cone]);
        }
      }
      // The exact limiting cone is zero; max removes cancellation roundoff only.
      source_ratio = max(neutral_ratio + purity_amount * purity_direction, 0.f);
    } else {
      source_ratio = neutral_ratio + purity_amount * purity_direction;
    }
  }
  Psycho35Reference reference;
  reference.response_power = contrast * cone_response_exponent;
  float3 anchor_target = gamut_compression_mode == 0
                             ? mul(PSYCHO35_LMS_TO_BT709_MAT, anchor_in)
                             : mul(PSYCHO35_LMS_TO_BT2020_MAT, anchor_in);
  float neutral_yf_limit = peak_value * dot(PSYCHO35_YF_WEIGHTS, anchor_in)
                           / max(anchor_target.x, max(anchor_target.y, anchor_target.z));
  // Automatic compression retains the existing 3.7-log10 simultaneous-range
  // engineering setting, split equally above and below adaptation.
  reference.response_compression = compression == 0.f
                                       ? max(1.85f / log10(neutral_yf_limit / dot(PSYCHO35_YF_WEIGHTS, anchor_out)), 1.f)
                                       : compression;
  reference.peak = peak_value;
  reference.target = gamut_compression_mode;
  reference.anchor_power = pow(anchor_out / (PSYCHO35_D65_WHITE_LMS * reference.peak), reference.response_compression);
  reference.input_exponent = reference.response_power * reference.response_compression / (1.f - reference.anchor_power);
  if (all(source_ratio == 0.f)) return 0.f;
  // Numerical exposure factorization only: q = drive * reference.source_ratio.
  // This neither substitutes Yf nor repairs negative cones (their logs fail).
  float drive = max(abs(source_ratio.x), max(abs(source_ratio.y), abs(source_ratio.z)));
  reference.source_ratio = source_ratio / drive;
  // Zero is handled analytically in reference/tail evaluation, without log(0).
  reference.log_source_ratio = log(float3(reference.source_ratio.x != 0.f ? reference.source_ratio.x : 1.f,
                                          reference.source_ratio.y != 0.f ? reference.source_ratio.y : 1.f,
                                          reference.source_ratio.z != 0.f ? reference.source_ratio.z : 1.f));
  float source_radius = length(reference.source_ratio - psycho35_Mean(reference.source_ratio));
  reference.source_log_radius = source_radius > 0.f ? log2(source_radius) : -1e30f;
  float exposure_stops = log2(drive);
  Psycho35Sample actual = psycho35_ReferenceAt(reference, exposure_stops);
  if (gamut_compression == 0.f || fit_mode == 0) {
    return actual.mean + psycho35_TargetResidual(actual.residual, 0);
  }
  // Exact neutral responses require no target contraction.
  if (all(actual.residual == 0.f)) return actual.mean.xxx;
  float3 target_displacement = psycho35_TargetResidual(actual.residual, reference.target);
    // Reciprocal maximum pressure, computed as minimum face support.
    // No logarithms, exponentials, or powers are needed for the exact fit.
    float scale = 1.f;
    [unroll] for (int channel = 0; channel < 3; ++channel) {
      if (target_displacement[channel] > 0.f) {
        scale = min(scale, actual.headroom / target_displacement[channel]);
      } else if (target_displacement[channel] < 0.f) {
        scale = min(scale, actual.mean / -target_displacement[channel]);
      }
    }
    scale = lerp(1.f, scale, gamut_compression);
    return actual.mean + psycho35_TargetResidual(actual.residual * scale, 0);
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


float3 nr_original(float3 rgb, float peak, float flare)
{
    float3 c = max(rgb, 0.0);
    float y = dot(c, float3(.27222872,.67408168,.05368952));
    if (flare > .001 && y > 1e-6) c *= y / (y + flare * .005);
    y = min(peak, dot(c, float3(.27222872,.67408168,.05368952)));
    float high = nr_peak(c);
    if (high > peak && high > y + 1e-6)
        c = lerp(y.xxx, c, saturate((peak - y) / (high - y)));
    return mul(float3x3(
        1.7050509927,-.6217921207,-.0832588720,
        -.1302564175,1.1408047366,-.0105483191,
        -.0240033568,-.1289689761,1.1529723329), min(c, peak));
}

float3 graded_input(float3 exposed)
{
    float mode = g_hdr == 3 ? 0.0 : asfloat(g_scene0.x);
    float peak = max(asfloat(g_scene0.y), 100.0);
    float white = clamp(asfloat(g_scene0.z), 50.0, peak);
    float flare = mode > 0.0 ? saturate(asfloat(g_scene1.y)) : 0;
    float tone = mode > 0.0 ? saturate(asfloat(g_scene1.x)) : 1;
    float color = mode > 0.0 ? saturate(float((g_scene1.w >> 4u) & 127u) / 100.0) : 1;
    float3 mixed = exposed;
    if ((g_lut_mask & 1u) != 0 && (tone > 0 || color > 0)) {
        float3 uv = .06926407665 * log2(max(exposed + .003105052048, 1e-7)) + .592205286026;
        float3 v = g_lut1.SampleLevel(g_linear, saturate(uv), 0).rgb;
        if ((g_lut_mask & 4u) != 0 && g_blend.x > 0)
            v = lerp(v, g_extra.SampleLevel(g_linear, (saturate(v)*32+.5)/33., 0).rgb, saturate(g_blend.x));
        if ((g_lut_mask & 8u) != 0 && g_blend.y > 0)
            v = lerp(v, g_extra2.SampleLevel(g_linear, (saturate(v)*32+.5)/33., 0).rgb, saturate(g_blend.y));
        float3 graded = .18 * exp2(14.0 * (v - .41837731004)) - .003105052048;
        mixed = mix_scene_grade(exposed, graded, tone, color);
    }
    [branch] if ((mode == 9.0 || mode == 11.0) && (g_lut_mask & 16u) != 0) {
        float3 rgb = agx_linear_nits(agx_sample(g_agx, agx_log_grid(mixed)));
        float reference = mode == 11.0 ? (18.10242 / .18) : 203.0;
        rgb = agx_fit(rgb, white / reference, peak);
        float y = dot(rgb, float3(.2627, .6780, .0593));
        if (flare > .001) rgb *= y / (y + flare * .005 * white);
        return bt2020_to_bt709(rgb / white);
    }
    [branch] if (mode == 8.0 || mode == 10.0) {
        float contrast = mode == 8.0 ? 1.25 : 1.0;
        float3 rgb = psychotm_test35(mixed, peak / white, 1., 1., mode == 8.0 ? .5 : 1.,
            contrast, contrast, 1., 100., 1., 1., 0, 1., .18.xxx, .18.xxx,
            1., mode == 8.0 ? 1 : 0, 1., 1., 1, false, false, 2, 0.);
        float y = dot(rgb, float3(.2126,.7152,.0722));
        if (flare > .001 && y > 1e-6) rgb *= y / (y + .005 * flare);
        return all(isfinite(rgb)) ? rgb : mixed;
    }
    if ((g_lut_mask & 2u) == 0) return mixed;
    float3 uv2 = log2(max(mixed + .003105052048, 0) + 1e-7) / 14. + .595086693764;
    uint w, h, d;
    g_lut2.GetDimensions(w,h,d);
    float3 uv = (saturate(uv2) * (float(w) - 1.) + .5) / max(float(w), 1.);
    float3 outColor = g_lut2.SampleLevel(g_linear, uv, 0).rgb;
    // Normal SDR LUT2 already produces linear display RGB. A stale HDR
    // LUT on a mode switch would clip even mid-gray. Probe the white node,
    // rather than guessing units from the current pixel's brightness.
    if (g_hdr == 3 || mode == 0.) {
        float3 reference = g_lut2.Load(int4(int(w)-1, int(h)-1, int(d)-1, 0)).rgb;
        if (nr_peak(reference) <= 8.0) return outColor;
        // Stock HDR has no advanced mapper controls. LUT2 is AP1 nits.
        return nr_original(outColor / 203., max(1., nr_peak(reference) / 203.), 0.);
    }
    return nr_original(outColor / 203., peak / white, flare);
}
