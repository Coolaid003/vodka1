//! In-game controls saved in settings.ini. Launcher profiles do not own
//! these values and must preserve them on a profile switch or reset.
use super::{Choice, HDR_MAPPER_PEAKS, HDR_PAPER_WHITES, Page, SWITCH, Setting, Target, When, ZERO_TO_100, c};

const HDR_MAPPERS: &[Choice] = &[
    c("native", 1.),
    c("psychov35", 8.),
    c("psycho_reno", 10.),
    c("agx", 9.),
    c("agx_matched", 11.),
];
// Keep the percent suffix for controls that store whole percentage points.
macro_rules! grade_percentages {
    ($($percent:literal),+ $(,)?) => {
        &[$(c(concat!(stringify!($percent), "%"), $percent as f64)),+]
    };
}

// A shared hundredth grid for the numeric DLSS 5 sliders and exposure.
// Skin puts Auto one tick to the left of zero.
macro_rules! levels {
    ($($n:literal),+ $(,)?) => {
        &[c("auto", -1.0), $(c(stringify!($n), $n as f64)),+]
    };
}
const LEVELS: &[Choice] = levels![
    0.00, 0.01, 0.02, 0.03, 0.04, 0.05, 0.06, 0.07, 0.08, 0.09, 0.10, 0.11, 0.12, 0.13, 0.14,
    0.15, 0.16, 0.17, 0.18, 0.19, 0.20, 0.21, 0.22, 0.23, 0.24, 0.25, 0.26, 0.27, 0.28, 0.29,
    0.30, 0.31, 0.32, 0.33, 0.34, 0.35, 0.36, 0.37, 0.38, 0.39, 0.40, 0.41, 0.42, 0.43, 0.44,
    0.45, 0.46, 0.47, 0.48, 0.49, 0.50, 0.51, 0.52, 0.53, 0.54, 0.55, 0.56, 0.57, 0.58, 0.59,
    0.60, 0.61, 0.62, 0.63, 0.64, 0.65, 0.66, 0.67, 0.68, 0.69, 0.70, 0.71, 0.72, 0.73, 0.74,
    0.75, 0.76, 0.77, 0.78, 0.79, 0.80, 0.81, 0.82, 0.83, 0.84, 0.85, 0.86, 0.87, 0.88, 0.89,
    0.90, 0.91, 0.92, 0.93, 0.94, 0.95, 0.96, 0.97, 0.98, 0.99, 1.00, 1.01, 1.02, 1.03, 1.04,
    1.05, 1.06, 1.07, 1.08, 1.09, 1.10, 1.11, 1.12, 1.13, 1.14, 1.15, 1.16, 1.17, 1.18, 1.19,
    1.20, 1.21, 1.22, 1.23, 1.24, 1.25, 1.26, 1.27, 1.28, 1.29, 1.30, 1.31, 1.32, 1.33, 1.34,
    1.35, 1.36, 1.37, 1.38, 1.39, 1.40, 1.41, 1.42, 1.43, 1.44, 1.45, 1.46, 1.47, 1.48, 1.49,
    1.50, 1.51, 1.52, 1.53, 1.54, 1.55, 1.56, 1.57, 1.58, 1.59, 1.60, 1.61, 1.62, 1.63, 1.64,
    1.65, 1.66, 1.67, 1.68, 1.69, 1.70, 1.71, 1.72, 1.73, 1.74, 1.75, 1.76, 1.77, 1.78, 1.79,
    1.80, 1.81, 1.82, 1.83, 1.84, 1.85, 1.86, 1.87, 1.88, 1.89, 1.90, 1.91, 1.92, 1.93, 1.94,
    1.95, 1.96, 1.97, 1.98, 1.99, 2.00,
];
const NR_STRENGTH: &[Choice] = LEVELS.split_at(1).1;
const NR_UNIT: &[Choice] = NR_STRENGTH.split_at(101).0;
const NR_SKIN: &[Choice] = LEVELS.split_at(102).0;
const GRADE_EXPOSURE: &[Choice] = NR_STRENGTH.split_at(50).1;
const GRADE_BLACK: &[Choice] = numbers![0.00, 0.01, 0.02, 0.03, 0.04, 0.05, 0.06, 0.07, 0.08, 0.09, 0.10];
// One choice per percentage point. Keep the percent sign in the profile.
const GRADE_SATURATION: &[Choice] = grade_percentages![
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19,
    20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39,
    40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59,
    60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79,
    80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99,
    100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119,
    120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139,
    140, 141, 142, 143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159,
    160, 161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173, 174, 175, 176, 177, 178, 179,
    180, 181, 182, 183, 184, 185, 186, 187, 188, 189, 190, 191, 192, 193, 194, 195, 196, 197, 198, 199,
    200,
];
const GRADE_CONTRAST: &[Choice] = GRADE_SATURATION.split_at(141).0.split_at(60).1; // 60..=140
const HDR_PERCENT: &[Choice] = GRADE_SATURATION.split_at(101).0; // 0..=100
const GRADE_SHADOWS: &[Choice] = GRADE_SATURATION.split_at(50).1; // 50..=200
const GRADE_HIGHLIGHTS: &[Choice] = GRADE_SATURATION.split_at(142).0.split_at(71).1; // 71..=141

const fn hdr_map(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    choices: &'static [Choice],
    default: &'static str,
) -> Setting {
    Setting {
        key, page: Page::Picture, label, about, target: Target::HdrMap { default },
        choices, when: When::Now, env: None,
    }
}

const fn hdr_grade(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    choices: &'static [Choice],
    default: &'static str,
) -> Setting {
    Setting {
        key, page: Page::Picture, label, about, target: Target::HdrGrade { default },
        choices, when: When::Now, env: None,
    }
}

const NR_STYLES: &[Choice] = &[
    Choice { text: "standard", value: 0.0 },
    Choice { text: "natural", value: 1.0 },
    Choice { text: "cinematic", value: 2.0 },
];
const NR_PASSES_HELP: &str = "Each additional pass refines the previous result and requires more GPU time and memory. Start with one for motion clarity.";
const NR_STYLE_HELP: &str = "Choose the rendering style for this pass. Standard uses style 0, natural 1 and cinematic 2.";
const NR_INTENSITY_HELP: &str = "Overall strength of the neural rendering effect for this pass.";
const NR_TONE_HELP: &str = "Strength of local tone adjustments. Check the transition between lit and shaded areas.";
const NR_STRUCTURE_HELP: &str = "Strength of local detail processing. Check fine textures and edges in motion.";
const NR_SKIN_HELP: &str = "Strength of skin detail processing. Auto lets the model choose. Compare faces in the same light.";
const NR_MASK_HELP: &str = "Ask the model to generate its own mask for this pass.";
const NR_UI_HELP: &str = "Request interface correction for this pass. Check text and HUD edges after a change.";

const fn nr_tuning(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    choices: &'static [Choice],
    default: &'static str,
) -> Setting {
    Setting {
        key,
        page: Page::Picture,
        label,
        about,
        target: Target::NeuralRenderingTuning { key, default },
        choices,
        when: When::Now,
        env: None,
    }
}

pub(super) const SETTINGS: &[Setting] = &[
    Setting {
        key: "hdr_advanced",
        page: Page::Picture,
        label: "Advanced HDR",
        about: "Load additional tone mappers, LUTs and grading controls. Leave off to keep the original shaders.",
        target: Target::HdrAdvanced,
        choices: SWITCH,
        when: When::Start("the shader set is selected before pipeline preparation"),
        env: None,
    },
    Setting {
        key: "hdr_controls",
        page: Page::Picture,
        label: "HDR settings mode",
        about: "Choose which controls to show in F10. Hidden settings still apply.",
        target: Target::HdrControls,
        choices: &[c("simple", 0.0), c("intermediate", 1.0), c("advanced", 2.0)],
        when: When::Now,
        env: None,
    },
    hdr_map("hdr_mapper", "HDR tone mapper",
        "Choose Original, a Psycho v3.5 preset or an AgX HDR reference level.", HDR_MAPPERS, "native"),
    hdr_map("hdr_scene_nits", "HDR scene white",
        "Reference brightness for the scene. AgX matches its reference at 203 nits and a 1000-nit peak.", HDR_PAPER_WHITES, "203"),
    hdr_map("hdr_lut_tone", "Game LUT tone",
        "How much of the game's light and dark grading to apply. 100% keeps the game's tone.", HDR_PERCENT, "100%"),
    hdr_map("hdr_lut_color", "Game LUT color",
        "How much of the game's color grading to apply. 100% keeps the game's colors.", HDR_PERCENT, "100%"),
    hdr_map("hdr_mapper_peak", "HDR peak brightness",
        "Highlight limit for scene tone mapping in nits. Auto uses the display peak.", HDR_MAPPER_PEAKS, "auto"),
    hdr_map("hdr_mapper_flare", "HDR flare",
        "Adjust the shadow floor within the scene mapper before HDR output grading.", HDR_PERCENT, "0%"),
    hdr_grade("hdr_grade", "HDR output grading",
        "Adjust the final HDR10 output with or without neural rendering.", SWITCH, "off"),
    hdr_grade("hdr_grade_strength", "HDR grading strength",
        "Blend the graded picture with the original. 0 keeps the original and 100 applies the full grade.", ZERO_TO_100, "100"),
    hdr_grade("hdr_grade_exposure", "HDR exposure",
        "Multiply the brightness of the whole picture. 1.00 leaves exposure unchanged.", GRADE_EXPOSURE, "1.00"),
    hdr_grade("hdr_grade_shadows", "HDR shadow exposure",
        "Adjust shadow brightness. 100% keeps shadows unchanged.", GRADE_SHADOWS, "100%"),
    hdr_grade("hdr_grade_contrast", "HDR shadow contrast",
        "Adjust contrast in dark areas. 100% keeps the original contrast.", GRADE_CONTRAST, "100%"),
    hdr_grade("hdr_grade_black", "HDR black lift",
        "Raise black by up to 0.10 nits. Zero leaves black unchanged.", GRADE_BLACK, "0.00"),
    hdr_grade("hdr_grade_saturation", "HDR saturation",
        "Adjust color intensity. 0% gives grayscale and 100% keeps the original saturation.", GRADE_SATURATION, "100%"),
    hdr_grade("hdr_grade_gamut", "HDR gamut compression",
        "Compress wide colors toward the BT.709 gamut. Zero preserves the full gamut.", HDR_PERCENT, "0%"),
    hdr_grade("hdr_grade_highlights", "HDR highlight exposure",
        "Adjust highlight brightness. 100% keeps highlights unchanged.", GRADE_HIGHLIGHTS, "100%"),
    hdr_grade("hdr_grade_global_contrast", "HDR global contrast",
        "Adjust contrast across the whole picture. 50 keeps the original contrast.", ZERO_TO_100, "50"),
    hdr_grade("hdr_grade_highlight_contrast", "HDR highlight contrast",
        "Adjust contrast in bright areas. 50 keeps the original contrast.", ZERO_TO_100, "50"),
    hdr_grade("hdr_grade_highlight_saturation", "HDR highlight saturation",
        "Adjust color intensity in bright areas. 50 keeps the original saturation.", ZERO_TO_100, "50"),
    hdr_grade("hdr_grade_blowout", "HDR highlight blowout",
        "Fade the brightest colors toward white. Zero keeps their color.", ZERO_TO_100, "0"),
    hdr_grade("hdr_grade_flare", "HDR flare compensation",
        "Deepen shadows close to black. Zero leaves them unchanged.", ZERO_TO_100, "0"),
    nr_tuning("neural_rendering_passes", "Rendering passes", NR_PASSES_HELP, numbers![1, 2, 3, 4], "1"),
    nr_tuning("nr_link_passes", "Use pass 1 for all",
        "Keep all passes in sync with the first. Turn off to restore separate settings for each pass.", SWITCH, "on"),
    nr_tuning(
        "nr_model_input",
        "Model input",
        "Scene uses the upscaled scene. Graded includes tone mapping and color grading. Final image includes post effects such as bloom. Shared by SDR and HDR.",
        &[c("scene", 0.), c("graded", 1.), c("final", 2.)],
        "graded",
    ),
    nr_tuning("nr_input_mapping", "Input mapping",
        "Display (RenoDX) uses the original Display curve. Custom unlocks three sliders.",
        &[c("reno", 0.), c("custom", 1.)], "reno"),
    nr_tuning("nr_precision", "Precision",
        "High uses FP16 for model input and output and requires more video memory.",
        &[c("standard", 0.), c("high", 1.)], "standard"),
    nr_tuning("nr_highlight_compression", "Highlight compression",
        "Compress highlights before neural rendering. Compare bright lamps and clouds.", HDR_PERCENT, "50%"),
    nr_tuning("nr_shadow_lift", "Shadow lift",
        "Raise dark tones on the model input. Check shadow detail and noise.", HDR_PERCENT, "50%"),
    nr_tuning("nr_reconstruction", "Reconstruction",
        "Bounded Ratio limits brightness and color changes in BT.709 or BT.2020. Direct transfers per-channel changes without these limits.",
        &[c("reno", 0.), c("bt2020", 1.), c("direct", 2.)], "reno"),
    nr_tuning("nr_black_protection", "Black protection",
        "Reduce the model's influence near black to preserve deep shadows.", HDR_PERCENT, "0%"),
    nr_tuning("nr_style", "Pass 1 - Style", NR_STYLE_HELP, NR_STYLES, "standard"),
    nr_tuning("nr_intensity", "Pass 1 - Intensity", NR_INTENSITY_HELP, NR_UNIT, "1.00"),
    nr_tuning("nr_local_tone", "Pass 1 - Local tone", NR_TONE_HELP, NR_STRENGTH, "1.00"),
    nr_tuning("nr_structure", "Pass 1 - Local structure", NR_STRUCTURE_HELP, NR_STRENGTH, "1.00"),
    nr_tuning("nr_skin", "Pass 1 - Skin structure", NR_SKIN_HELP, NR_SKIN, "1.00"),
    nr_tuning("nr_auto_mask", "Pass 1 - Auto mask", NR_MASK_HELP, SWITCH, "on"),
    nr_tuning("nr_ui_correction", "Pass 1 - UI correction", NR_UI_HELP, SWITCH, "off"),
    nr_tuning("nr2_style", "Pass 2 - Style", NR_STYLE_HELP, NR_STYLES, "standard"),
    nr_tuning("nr2_intensity", "Pass 2 - Intensity", NR_INTENSITY_HELP, NR_UNIT, "1.00"),
    nr_tuning("nr2_local_tone", "Pass 2 - Local tone", NR_TONE_HELP, NR_STRENGTH, "1.00"),
    nr_tuning("nr2_structure", "Pass 2 - Local structure", NR_STRUCTURE_HELP, NR_STRENGTH, "1.00"),
    nr_tuning("nr2_skin", "Pass 2 - Skin structure", NR_SKIN_HELP, NR_SKIN, "1.00"),
    nr_tuning("nr2_auto_mask", "Pass 2 - Auto mask", NR_MASK_HELP, SWITCH, "on"),
    nr_tuning("nr2_ui_correction", "Pass 2 - UI correction", NR_UI_HELP, SWITCH, "off"),
    nr_tuning("nr3_style", "Pass 3 - Style", NR_STYLE_HELP, NR_STYLES, "standard"),
    nr_tuning("nr3_intensity", "Pass 3 - Intensity", NR_INTENSITY_HELP, NR_UNIT, "1.00"),
    nr_tuning("nr3_local_tone", "Pass 3 - Local tone", NR_TONE_HELP, NR_STRENGTH, "1.00"),
    nr_tuning("nr3_structure", "Pass 3 - Local structure", NR_STRUCTURE_HELP, NR_STRENGTH, "1.00"),
    nr_tuning("nr3_skin", "Pass 3 - Skin structure", NR_SKIN_HELP, NR_SKIN, "1.00"),
    nr_tuning("nr3_auto_mask", "Pass 3 - Auto mask", NR_MASK_HELP, SWITCH, "on"),
    nr_tuning("nr3_ui_correction", "Pass 3 - UI correction", NR_UI_HELP, SWITCH, "off"),
    nr_tuning("nr4_style", "Pass 4 - Style", NR_STYLE_HELP, NR_STYLES, "standard"),
    nr_tuning("nr4_intensity", "Pass 4 - Intensity", NR_INTENSITY_HELP, NR_UNIT, "1.00"),
    nr_tuning("nr4_local_tone", "Pass 4 - Local tone", NR_TONE_HELP, NR_STRENGTH, "1.00"),
    nr_tuning("nr4_structure", "Pass 4 - Local structure", NR_STRUCTURE_HELP, NR_STRENGTH, "1.00"),
    nr_tuning("nr4_skin", "Pass 4 - Skin structure", NR_SKIN_HELP, NR_SKIN, "1.00"),
    nr_tuning("nr4_auto_mask", "Pass 4 - Auto mask", NR_MASK_HELP, SWITCH, "on"),
    nr_tuning("nr4_ui_correction", "Pass 4 - UI correction", NR_UI_HELP, SWITCH, "off"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neural_rendering_controls_match_the_pass_defaults() {
        for (key, expected) in [
            ("neural_rendering_passes", 1.0),
            ("nr_model_input", 1.0),
            ("nr_link_passes", 1.0),
            ("nr_style", 0.0), ("nr2_style", 0.0),
            ("nr_intensity", 1.0), ("nr2_intensity", 1.0),
            ("nr_local_tone", 1.0), ("nr2_local_tone", 1.0),
            ("nr_structure", 1.0), ("nr2_structure", 1.0),
            ("nr_skin", 1.0), ("nr2_skin", 1.0),
            ("nr_auto_mask", 1.0), ("nr2_auto_mask", 1.0),
            ("nr_ui_correction", 0.0), ("nr2_ui_correction", 0.0),
        ] {
            let def = SETTINGS.iter().find(|s| s.key == key).expect(key);
            let default = def.target.layer_default().expect(key);
            assert_eq!(def.target, Target::NeuralRenderingTuning { key, default });
            assert_eq!(def.page, Page::Picture);
            assert!(!def.target.in_block() && def.env.is_none());
            assert_eq!(def.when, When::Now);
            assert!(def.choices.contains(&c(default, expected)), "{key}");
        }
    }

    #[test]
    fn passes_share_domains_and_start_with_the_same_defaults() {
        let setting = |key: &str| SETTINGS.iter().find(|s| s.key == key).expect(key);
        for suffix in ["style", "intensity", "local_tone", "structure", "skin", "auto_mask", "ui_correction"] {
            let extra = setting(&format!("nr2_{suffix}"));
            let first = setting(&format!("nr_{suffix}"));
            assert_eq!(first.choices, extra.choices);
            assert_eq!(first.target.layer_default(), extra.target.layer_default());
            for pass in [3, 4] {
                let def = setting(&format!("nr{pass}_{suffix}"));
                assert_eq!(def.choices, extra.choices);
                assert_eq!(def.target.layer_default(), extra.target.layer_default());
            }
        }
    }
}
