//! The rows in F10. The game definitions own the values and how they apply.
use std::borrow::Cow;

use larp_game::settings::Setting;
use crate::settings::definitions;

use crate::modules::gameinput::mnk;

use super::controls::Id;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Graphics,
    Display,
    Hdr,
    Controls,
    KeyBindings,
    Advanced,
    Dlss,
}

impl Tab {
    pub(super) const ALL: [Tab; 7] = [
        Self::Graphics, Self::Display, Self::Hdr, Self::Controls,
        Self::KeyBindings, Self::Advanced, Self::Dlss,
    ];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Graphics => "Graphics",
            Self::Display => "Display",
            Self::Hdr => "HDR",
            Self::Controls => "Controls",
            Self::KeyBindings => "Key bindings",
            Self::Advanced => "Advanced",
            Self::Dlss => "DLSS 5",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Option(&'static str),
    Control(Id),
}

pub(super) struct Group {
    pub title: &'static str,
    pub note: Option<&'static str>,
    pub major: bool,
    pub items: &'static [Item],
}

const fn group(title: &'static str, items: &'static [Item]) -> Group {
    Group { title, items, note: None, major: false }
}

pub(super) fn groups(tab: Tab) -> &'static [Group] {
    match tab {
        Tab::Graphics => &[IMAGE, SMOOTHNESS, DETAIL, EFFECTS],
        Tab::Display => &[SCREEN, BRIGHTNESS, CAMERA, OVERLAYS],
        Tab::Hdr => &[HDR_OUTPUT, HDR_MAP, TUNING, HDR_GRADE, HDR_LIGHT, HDR_CONTRAST, HDR_COLOR],
        Tab::Controls => CONTROLS,
        Tab::KeyBindings => BINDINGS,
        Tab::Advanced => &[RENDERING, OVERRIDES, SHADOWS, LIGHTING, WATER, TEXTURES, WORLD],
        Tab::Dlss => &[NEURAL, FIRST, SECOND, THIRD, FOURTH],
    }
}

const TUNING: Group = group("DLSS 5", &[
    Item::Option("nr_input_mapping"),
    Item::Option("nr_precision"),
    Item::Option("nr_highlight_compression"),
    Item::Option("nr_shadow_lift"),
    Item::Option("nr_reconstruction"),
    Item::Option("nr_black_protection"),
]);

macro_rules! pass {
    ($title:literal, $pass:literal) => {
        group($title, &[
            Item::Option(concat!($pass, "style")),
            Item::Option(concat!($pass, "intensity")),
            Item::Option(concat!($pass, "local_tone")),
            Item::Option(concat!($pass, "structure")),
            Item::Option(concat!($pass, "skin")),
            Item::Option(concat!($pass, "auto_mask")),
            Item::Option(concat!($pass, "ui_correction")),
        ])
    };
}

const FIRST: Group = pass!("First pass", "nr_");
const SECOND: Group = pass!("Second pass", "nr2_");
const THIRD: Group = pass!("Third pass", "nr3_");
const FOURTH: Group = pass!("Fourth pass", "nr4_");

const OVERRIDES: Group = Group {
    title: "Engine overrides",
    note: Some("Console settings that were never tested on PC. Some do nothing, and some can break the picture."),
    major: true,
    items: &[],
};

const CONTROLS: &[Group] = &[
    group("Mouse", &[
        Item::Control(Id::AimSensitivity),
        Item::Control(Id::StickSensitivity),
        Item::Control(Id::InvertY),
        Item::Control(Id::WheelWeaponSwitch),
    ]),
    group("Keyboard", &[
        Item::Control(Id::SprintMode),
        Item::Control(Id::NativeActions),
        Item::Control(Id::AutoPadLayout),
        Item::Control(Id::PromptStyle),
    ]),
    group("Driving", &[Item::Control(Id::KeyboardDriving), Item::Control(Id::VehicleAutoCenter)]),
    group("Aircraft", &[Item::Control(Id::AircraftBumperYaw), Item::Control(Id::AircraftTenkeyless)]),
    CONTROLLER,
];

// Resolve names at compile time so rearranging mnk::CONTROLS cannot move a binding to the wrong group.
const fn bind(key: &str) -> Item {
    let mut i = 0;
    while i < mnk::CONTROLS.len() {
        let candidate = mnk::CONTROLS[i].key.as_bytes();
        if candidate.len() == key.len() {
            let mut j = 0;
            while j < key.len() && candidate[j] == key.as_bytes()[j] {
                j += 1;
            }
            if j == key.len() {
                return Item::Control(Id::Bind(i));
            }
        }
        i += 1;
    }
    panic!("unknown binding")
}

const BINDINGS: &[Group] = &[
    group("On foot", &[
        bind("MoveUp"), bind("MoveDown"), bind("MoveLeft"), bind("MoveRight"),
        bind("A"), bind("X"), bind("LS"), bind("RS"), bind("Dive"), bind("Sprint"),
    ]),
    group("Combat", &[
        bind("RT"), bind("LT"), bind("B"), bind("LB"), bind("RB"),
        bind("QuickThrow"), bind("SwitchShoulder"), bind("Focus"),
    ]),
    group("Vehicles", &[
        bind("Y"), bind("Handbrake"), bind("Horn"), bind("Headlights"), bind("VehicleAim"),
    ]),
    group("Aircraft", &[
        bind("AircraftYawLeft"), bind("AircraftYawRight"), bind("AircraftPitchForward"),
        bind("AircraftPitchBack"), bind("AircraftGear"), bind("AircraftRollLeft"),
        bind("AircraftRollRight"), bind("AircraftFire"),
    ]),
    group("Phone and menus", &[
        bind("DpadRight"), bind("DpadUp"), bind("View"), bind("Menu"), bind("DpadDown"), bind("DpadLeft"),
    ]),
    group("Minigames", &[
        bind("RightStickMouse"), bind("LookUp"), bind("LookDown"), bind("LookLeft"), bind("LookRight"),
    ]),
    group("Defaults", &[Item::Control(Id::ResetDefaults)]),
];

pub(super) struct Words {
    pub label: &'static str,
    pub about: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind { Stepper, Switch, Slider, Fixed }

struct Entry {
    words: Words,
    kind: Kind,
    visible: fn(&dyn Fn(&str) -> f64) -> bool,
    descending: bool,
}

const fn row(label: &'static str, about: &'static str) -> Entry {
    Entry { words: Words { label, about }, kind: Kind::Stepper, visible: |_| true, descending: false }
}

const fn grade_slider(label: &'static str, about: &'static str) -> Entry {
    row(label, about).slider().when(|v| v("hdr") > 0.0 && v("hdr_grade") > 0.0)
}

impl Entry {
    const fn when(mut self, visible: fn(&dyn Fn(&str) -> f64) -> bool) -> Self {
        self.visible = visible;
        self
    }

    const fn slider(mut self) -> Self {
        self.kind = Kind::Slider;
        self
    }

    const fn reverse(mut self) -> Self {
        self.descending = true;
        self
    }
}

// Keep each key in one place, both for the ordered group and for lookup by key.
macro_rules! options {
    ($($group:ident($title:literal) { $($key:literal => $row:expr,)+ })+) => {
        $(const $group: Group = group($title, &[$(Item::Option($key)),+]);)+

        fn entry(key: &str) -> Option<Entry> {
            match key {
                $($($key => Some(const { $row }),)+)+
                _ => None,
            }
        }
    };
}

options! {
    IMAGE("Image quality") {
        "upscaler" => row("Upscaling",
            "Rebuilds a sharp image from fewer pixels. TAAU is the game's own upscaler. DLSS needs an RTX GPU."),
        "upscaler_mode" => row("Upscaling mode",
            "Lower modes render fewer pixels for more FPS. Native renders at full resolution.")
            .when(|v| v("upscaler") > 0.0),
        "upscaler_sharpening" => row("Sharpness",
            "Raise it for crisper detail. Too high adds bright halos around edges.")
            .slider().when(|v| v("upscaler") > 0.0),
        "upscaler_sharpener" => row("Sharpening filter",
            "RCAS and NIS work with DLSS and FSR. CAS needs DLSS.")
            .when(|v| v("upscaler") > 0.0 && v("upscaler_sharpening") > 0.0),
        "ray_reconstruction" => row("Ray Reconstruction",
            "Uses DLSS to clean up noise in ray-traced reflections and shadows. Uses more VRAM."),
    }
    SMOOTHNESS("Smoothness and response") {
        "frame_generation" => row("Frame generation",
            "Adds frames for smoother motion. Needs DLSS, FSR or XeSS upscaling. It adds input delay, so turn it on \
             when the game already runs at 40 FPS or more."),
        "frame_generator" => row("Frame generation type",
            "DLSS works on RTX 40 and 50. On RTX 20 and 30 it needs Unlock frame generation or DLSS INT8 in the \
             launcher. FSR and XeSS give 2x on NVIDIA and AMD GPUs. XeSS applies after a restart.")
            .when(|v| v("frame_generation") > 0.0),
        "reflex" => row("NVIDIA Reflex",
            "Makes the game react faster to your input. Boost also keeps the GPU clock high, which uses more power."),
        "frame_warp" => row("Reflex Frame Warp",
            "Experimental. Shifts each frame to your latest aim. Needs an RTX GPU and an upscaler. Works with DLSS \
             frame generation or with frame generation off."),
        "frame_pacing" => row("Smooth frame pacing",
            "Keeps frames evenly spaced when the game runs below the frame rate limit. May add a little input delay."),
    }
    DETAIL("Detail") {
        "texture_detail" => row("Texture quality",
            "Lower this first if you run out of VRAM. Each step down halves the resolution of streamed textures.")
            .reverse(),
        "texture_sharpness" => row("Texture sharpness",
            "Sharp keeps fine texture detail when upscaling. Choose Soft if metal grating or fabric shimmers. Applies \
             after a restart.")
            .reverse(),
        "anisotropic_filtering" => row("16x anisotropic filtering",
            "Keeps roads, floors and walls sharp when seen at a low angle. Off uses the game's own, lower levels. Applies \
             after a restart, which prepares some shaders again."),
        "full_reflections" => row("Full-detail reflections",
            "Reflections in water and glass look sharper. Costs some FPS. Applies after a restart."),
        "draw_scale" => row("Draw distance",
            "How far away objects and grass keep their detail. Below 100%, the game also hides more small objects.")
            .slider(),
        "crowd_density" => row("Pedestrian density", "Fewer pedestrians take load off the CPU in busy areas.").slider(),
        "traffic_density" => row("Traffic density",
            "Fewer moving and parked vehicles take load off the CPU in busy areas.").slider(),
    }
    EFFECTS("Effects") {
        "motion_blur" => row("Motion blur", "Blurs fast movement."),
        "depth_of_field" => row("Depth of field", "Blurs whatever is outside the camera's focus, mostly in cutscenes."),
        "color_filter" => row("Colour filter",
            "Reduces the yellow cast in the picture. 0% leaves it unchanged; 100% gives the strongest correction.").slider(),
        "vignette" => row("Vignette", "Darkens the corners of the screen."),
        "aim_vignette" => row("Aim and speed vignette", "Darkens the corners while you aim or drive fast."),
        "dark_edges" => row("Dark screen edges",
            "Darkens the borders of the picture. If the edges look blocky with this off, turn it back on."),
        "heat_haze" => row("Heat haze", "Shimmer above hot roads and engines."),
        "rain_fix" => row("Rain fix",
            "Brings back missing rain in free roam. Missions and cutscenes keep their own rain."),
    }
    NEURAL("Neural rendering") {
        "neural_rendering" => row("Enable DLSS 5",
            "DLSS 5 lighting for RTX GPUs. Needs Windows and an upscaler. Uses a lot of GPU power and VRAM. \
             Download the runtimes on the launcher's System page first."),
        "neural_rendering_scale" => row("Neural Rendering resolution",
            "Sets model resolution for all passes from 25% to 100% in 1% steps. Lower values reduce GPU work and fine detail.")
            .slider().when(|v| v("neural_rendering") > 0.0),
        "neural_rendering_passes" => row("Rendering passes",
            "Each additional pass refines the previous result and adds GPU time and memory. Start with one for motion clarity."),
        "nr_link_passes" => row("Use pass 1 for all",
            "Keep all passes in sync with the first. Turn off to restore separate settings for each pass.")
            .when(|v| v("neural_rendering_passes") > 1.0),
        "nr_model_input" => row("Model input",
            "Scene uses the upscaled scene. Graded includes tone mapping and color grading. Final image includes post effects such as bloom. Shared by SDR and HDR.")
            .when(|v| v("neural_rendering") > 0.0),
    }
    SCREEN("Screen") {
        "display_mode" => row("Display mode", "Alt+Enter switches between them while you play."),
        "resolution" => row("Resolution",
            "The game sets this once when it starts. Change it in the launcher before you play."),
        "frame_rate" => row("Frame rate limit",
            "A steady lower limit can feel smoother than a higher frame rate that jumps around."),
    }
    BRIGHTNESS("SDR brightness") {
        "gamma" => row("Gamma", "Higher values look darker.").slider().when(|v| v("hdr") == 0.0),
    }
    HDR_OUTPUT("HDR output") {
        "hdr" => row("HDR", "Turn on HDR in the Windows display settings first."),
        "hdr_peak_brightness" => row("Game peak brightness",
            "Set the game's highlight limit to your display's peak in nits.")
            .slider().when(|v| v("hdr") > 0.0),
        "hdr_brightness" => row("Picture brightness", "Scene brightness on the game's scale from 0 to 100. The default is 50.")
            .slider().when(|v| v("hdr") > 0.0),
        "hdr_paper_white" => row("HUD brightness", "White level for the HUD, menus and overlays in nits.")
            .slider().when(|v| v("hdr") > 0.0),
        "hdr_black_level" => row("Black level", "Lower it for deeper blacks. Raise it if dark areas lose detail.")
            .slider().when(|v| v("hdr") > 0.0),
    }
    HDR_MAP("Scene tone mapping") {
        "hdr_advanced" => row("Advanced HDR",
            "Restart to switch between the original shaders and the advanced HDR controls. After enabling, adjust tone mapping and grading live.")
            .when(|v| v("hdr") > 0.0),
        "hdr_controls" => row("Settings mode",
            "Simple links LUT edits. Intermediate shows separate tone and color sliders plus more grading controls. Advanced shows all. Changing this setting keeps your picture.")
            .when(|v| v("hdr") > 0.0),
        "hdr_mapper" => row("Tone mapper",
            "Original uses the game's curve. Psycho offers HDR-LARP and RenoDX defaults. AgX Matched aligns 18% gray with Psycho. Reference keeps Blender's scale at 203 nits.")
            .when(|v| v("hdr") > 0.0),
        "hdr_scene_nits" => row("Scene paper white",
            "Adjust scene brightness independently of the HUD. AgX Reference matches Blender at 203 nits and a 1000-nit peak.")
            .slider().when(|v| v("hdr") > 0.0 && v("hdr_mapper") > 0.0),
        "hdr_lut_tone" => row("Game LUT tone",
            "Blend only the brightness change from the game's first LUT. Color casts use LUT color. Try a photo mode filter. Normal gameplay can show very little change.")
            .slider().when(|v| v("hdr") > 0.0),
        "hdr_lut_color" => row("Game LUT color",
            "Adjust color grading while keeping the tone blend. 0% removes the game's tint and 100% keeps it.")
            .slider().when(|v| v("hdr") > 0.0 && v("hdr_controls") > 0.0),
        "hdr_mapper_peak" => row("Peak brightness",
            "Highlight limit for the scene curve in nits. Auto uses the display peak.")
            .slider().when(|v| v("hdr") > 0.0 && v("hdr_mapper") > 0.0),
        "hdr_mapper_flare" => row("Flare",
            "Adjust shadows within the scene curve. Output grading runs afterwards.")
            .slider().when(|v| v("hdr") > 0.0 && v("hdr_mapper") > 0.0),
    }
    HDR_GRADE("Color grading") {
        "hdr_grade" => row("Grading",
            "Adjust the final HDR image after tone mapping. Turn off to skip the extra processing.")
            .when(|v| v("hdr") > 0.0),
        "hdr_grade_strength" => grade_slider("Strength", "Blend the grade with the original picture. 0% shows the original and 100% applies all adjustments."),
    }
    HDR_LIGHT("Light") {
        "hdr_grade_exposure" => grade_slider("Exposure", "Scale the brightness of the whole picture. 100% keeps the original brightness."),
        "hdr_grade_shadows" => grade_slider("Shadows", "Raise to reveal detail in dark areas. Lower for deeper shadows. 100% is neutral."),
        "hdr_grade_highlights" => grade_slider("Highlights", "Raise for brighter highlights. Lower to soften bright lights and reflections. 100% is neutral."),
        "hdr_grade_black" => grade_slider("Black lift", "Raise black in 0.01 nit steps. The effect fades to zero at 1 nit. Check unlit areas, not midtones."),
        "hdr_grade_flare" => grade_slider("Flare compensation", "Deepen shadows near black to reduce haze. Lower this if dark details disappear. Zero leaves shadows unchanged."),
    }
    HDR_CONTRAST("Contrast") {
        "hdr_grade_global_contrast" => grade_slider("Global contrast", "Increase the difference between light and dark areas. 50 keeps the original contrast."),
        "hdr_grade_contrast" => grade_slider("Shadow contrast", "Adjust contrast in dark areas. 100% keeps the original contrast."),
        "hdr_grade_highlight_contrast" => grade_slider("Highlight contrast", "Adjust contrast within bright areas such as clouds and reflections. 50 keeps the original contrast."),
    }
    HDR_COLOR("Color") {
        "hdr_grade_saturation" => grade_slider("Saturation", "Adjust color intensity. 0% gives grayscale and 100% keeps the original saturation."),
        "hdr_grade_highlight_saturation" => grade_slider("Highlight saturation", "Adjust color intensity in bright areas. 50 keeps the original saturation."),
        "hdr_grade_blowout" => grade_slider("Highlight blowout", "Fade the brightest colors toward white. Zero keeps their color."),
        "hdr_grade_gamut" => grade_slider("Gamut compression", "Bring wide colors closer to BT.709. Zero keeps the full HDR gamut."),
    }
    CAMERA("Camera") {
        "first_person" => row("First-person view",
            "Shows your character's view on foot and in vehicles. F7 switches views while you play. \
             Requires game version 1.0.2.1."),
        "first_person_fov" => row("First-person field of view",
            "How wide the view is, measured horizontally at 16:9. Zoom still works.")
            .slider().when(|v| v("first_person") > 0.0),
    }
    OVERLAYS("Overlays") {
        "panel_scale" => row("Performance overlay size",
            "Size of the performance overlay. Large sizes shrink to fit your screen.").slider(),
        "panel_key" => row("Performance overlay key",
            "Cycle the performance overlay between Off, Simple and Full. Choose Off to disable the shortcut."),
        "panel_position" => row("Performance overlay position",
            "Choose which corner of the screen shows the performance overlay."),
        "menu_scale" => row("Settings menu size",
            "Resize the F10 menu and its text. The menu stays centered.").slider(),
        "overlay_opacity" => row("Overlay opacity",
            "Lower values show more of the game behind the performance overlay, settings and notices. Text stays solid.").slider(),
        "perf_alerts" => row("Performance alerts",
            "Auto warns you when VRAM, memory or shader compilation lowers your FPS. \
             Always shows what is holding your FPS back at the top of the screen."),
    }
    CONTROLLER("Controller") {
        "left_stick_sensitivity" => row("Left stick sensitivity",
            "Below 100% also reduces movement speed and steering at full tilt.").slider(),
        "left_stick_curve" => row("Left stick response", "Quadratic gives finer control near the center of the stick."),
        "right_stick_sensitivity" => row("Right stick sensitivity",
            "Below 100% also lowers the top turn speed.").slider(),
        "right_stick_curve" => row("Right stick response",
            "Quadratic gives finer control near the center of the stick."),
    }
    RENDERING("Rendering") {
        "scaling_mode" => row("Render scale", "Render resolution when upscaling is TAAU.")
            .slider().when(|v| v("upscaler") == 0.0),
        "taa" => row("Temporal anti-aliasing",
            "Smooths jagged edges by blending several frames. Set to 0 to turn it off."),
        "motion_blur_limit" => row("Motion blur limit", "The longest streak the blur can make.")
            .when(|v| v("motion_blur") > 0.0),
        "motion_blur_scale" => row("Motion blur strength", "How strong the blur is.")
            .when(|v| v("motion_blur") > 0.0),
        "frame_warp_reach" => row("Frame Warp reach",
            "The most Frame Warp can turn the view in one frame. Above 1.9° the screen edges can blur.")
            .when(|v| v("frame_warp") > 0.0),
        "sync_interval" => row("Sync interval",
            "How many display refreshes each frame lasts. Only sets the frame rate when the game's limit is zero."),
    }
    SHADOWS("Shadows and ray tracing") {
        "directional_shadow_quality" => row("Sun shadows", "Quality of the sun's shadows."),
        "local_shadow_quality" => row("Local light shadows", "Quality of shadows cast by nearby lights."),
        "rt_directional_shadows" => row("Ray-traced sun shadows", "Quality of ray-traced shadows cast by the sun."),
        "rt_local_shadows" => row("Ray-traced local shadows", "Quality of ray-traced shadows cast by nearby lights."),
        "rt_lod_light_shadows" => row("Ray-traced distant lights",
            "Uses ray tracing for shadows cast by distant lights."),
        "rt_dynamic_shadows" => row("Ray-traced moving shadows", "Uses ray tracing for shadows of moving objects."),
        "bvh_quality" => row("Ray-tracing detail",
            "Quality of the structures the game uses to trace rays through the scene."),
        "directional_screen_space_shadow_quality" => row("On-screen sun shadows",
            "Quality of sun shadows calculated from what is visible on screen."),
        "world_height_shadow_quality" => row("Terrain shadows",
            "Quality of shadows calculated from the height of the terrain."),
        "shadow_alpha_shadow_quality" => row("See-through shadows", "Quality of shadows cast by see-through surfaces."),
        "shadow_alpha_tinted_shadows" => row("Tinted shadows", "Lets see-through surfaces tint their shadows."),
        "shadow_grass_shadows" => row("Grass shadows", "Quality of shadows cast by grass."),
        "shadow_long_shadows" => row("Long shadows", "Lets objects cast long shadows."),
        "shadow_particle_shadows" => row("Particle shadows", "Lets particles cast shadows."),
        "shadow_soft_shadows" => row("Soft shadows", "Quality of the soft edges of shadows."),
    }
    LIGHTING("Lighting and fog") {
        "global_illumination_quality" => row("Global illumination", "Quality of light that bounces off surfaces."),
        "volumetrics_quality" => row("Fog and light shafts", "Quality of effects such as fog and shafts of light."),
        "lighting_quality" => row("Lighting", "Quality of the lighting in the scene."),
        "volumetrics_lighting_quality" => row("Fog lighting",
            "Quality of the lighting in fog and other effects in the air."),
        "volumetrics_raymarch_resolution_unclamped" => row("Uncapped fog resolution",
            "Removes the resolution limit when tracing light through fog and similar effects."),
        "alpha_transmission" => row("Light through thin surfaces",
            "Quality of light passing through leaves, cloth and other thin surfaces."),
        "subsurface_scatter_quality" => row("Light under the skin",
            "Quality of light scattered just below surfaces such as skin."),
        "lens_flares_screen_res_div_exponent" => row("Lens flare resolution",
            "Resolution of lens flares as a fraction of the screen size.").reverse(),
        "timecycle_quality" => row("Time of day",
            "Quality of lighting and other effects that change with the time of day."),
    }
    WATER("Water and reflections") {
        "water_quality" => row("Water", "Quality of the water in the scene."),
        "reflection_quality" => row("Reflections", "Quality of reflections."),
        "mirror_quality" => row("Mirrors", "Quality of reflections in mirrors."),
        "water_lighting_quality" => row("Water lighting", "Quality of the lighting on water."),
        "water_reflection_res_x" => row("Water reflection width", "Width of the reflection on water, in pixels."),
        "water_reflection_res_y" => row("Water reflection height", "Height of the reflection on water, in pixels."),
        "water_reflection_ssr" => row("On-screen reflections on water",
            "Uses what is visible on screen to draw reflections on water."),
        "water_simulation_quality" => row("Water movement", "Quality of the water simulation."),
        "water_surface_wave_sim_quality" => row("Surface waves", "Quality of waves on the surface of the water."),
        "water_tessellation_quality" => row("Water surface detail",
            "How finely the game divides the water surface into shapes."),
        "ssro_sample_count" => row("Reflection and shading samples",
            "How many samples the game takes from the screen for reflections and shading where light is blocked."),
    }
    TEXTURES("Textures and distance") {
        "grass_lod" => row("Grass distance", "How far away grass keeps its detail.").slider(),
        "lod_scale" => row("Object distance", "How far away objects keep their detail.").slider(),
        "tex_lod_scale_global" => row("Texture distance", "How far away textures keep their detail.").slider(),
        "tex_lod_scale_mat_high" => row("High-detail material distance",
            "How far away textures on high-detail materials keep their detail.").slider(),
        "tex_lod_scale_mat_med" => row("Medium-detail material distance",
            "How far away textures on medium-detail materials keep their detail.").slider(),
        "tex_lod_scale_mat_low" => row("Low-detail material distance",
            "How far away textures on low-detail materials keep their detail.").slider(),
        "tex_lod_scale_buildings" => row("Building texture distance",
            "How far away building textures keep their detail.").slider(),
        "tex_lod_scale_objects" => row("Object texture distance",
            "How far away object textures keep their detail.").slider(),
        "tex_lod_scale_hd" => row("Detailed model texture distance",
            "How far away textures on high-detail models keep their detail.").slider(),
        "tex_lod_scale_orphan_hd" => row("Standalone model texture distance",
            "How far away textures keep their detail on high-detail models without a parent model.").slider(),
        "tex_lod_scale_lod" => row("Distant model textures",
            "How far away textures on distant models keep their detail.").slider(),
        "tex_lod_scale_slod1" => row("Far model textures, level 1",
            "How far away textures keep their detail on the first level of far models.").slider(),
        "tex_lod_scale_slod2" => row("Far model textures, level 2",
            "How far away textures keep their detail on the second level of far models.").slider(),
        "tex_lod_scale_slod3" => row("Far model textures, level 3",
            "How far away textures keep their detail on the third level of far models.").slider(),
        "tex_lod_scale_slod4" => row("Far model textures, level 4",
            "How far away textures keep their detail on the fourth level of far models.").slider(),
        "texture_quality" => row("Engine texture quality",
            "No part of the game is known to read this texture quality setting."),
        "texture_streaming_quality" => row("Texture streaming",
            "Quality of texture loading as you move through the world."),
        "max_tex_upgrades_per_frame" => row("Texture upgrades per frame",
            "How many textures can switch to a higher level of detail in one frame."),
        "manual_mip_bias" => row("Texture detail bias",
            "Negative values sharpen textures and positive values soften them.").reverse(),
        "decoration_resolution_shift" => row("Decoration texture resolution",
            "Resolution of decoration textures as a fraction of their full size.").reverse(),
        "small_cull_threshold" => row("Small object cutoff",
            "Objects smaller than this are hidden, so lower values keep more objects visible.").reverse(),
        "imposter_quality" => row("Distant stand-ins", "Quality of the flat images that stand in for distant objects."),
        "sharpen_intensity" => row("Engine sharpening",
            "No part of the game is known to read this extra sharpening strength.").slider(),
    }
    WORLD("World, vehicles and people") {
        "particle_quality" => row("Particles", "Quality of particles such as smoke, sparks and dust."),
        "tree_quality" => row("Trees", "Quality of the trees in the scene."),
        "vehicle_hd_count" => row("High-detail vehicles",
            "How many vehicles can appear in high detail at once.").slider(),
        "vehicle_lod_bias" => row("Vehicle detail bias", "Adjusts the level of detail the game chooses for vehicles."),
        "vehicle_max_texture_quality" => row("Vehicle texture limit", "Highest texture quality allowed for vehicles."),
        "damage_models_enabled" => row("Damage models", "Shows damage to vehicles and objects."),
        "ped_max_texture_quality" => row("Character texture limit", "Highest texture quality allowed for people."),
        "ped_prop_max_texture_quality" => row("Accessory texture limit",
            "Highest texture quality allowed for people's accessories."),
        "weapon_max_texture_quality" => row("Weapon texture limit", "Highest texture quality allowed for weapons."),
        "hair_gpu_memory_budget" => row("Hair memory budget", "How much GPU memory the game sets aside for hair."),
        "hair_simulation_quality" => row("Hair movement", "Quality of the hair simulation."),
        "fur_display_quality" => row("Fur", "Quality of the fur the game draws."),
        "tree_tessellation_enabled" => row("Extra tree geometry",
            "Divides tree surfaces into smaller shapes for finer detail."),
        "tessellation" => row("Surface detail", "How finely the game divides surfaces into smaller shapes."),
        "pom_quality" => row("Surface depth", "Quality of the depth effect that makes flat textures look uneven."),
        "decal_quality" => row("Decals", "Quality of markings applied to surfaces."),
        "deepsurface_quality" => row("Snow, mud and sand",
            "Quality of surfaces that change shape, such as snow, mud and sand."),
        "map_msaa" => row("Smooth map edges", "Uses multiple samples per pixel to smooth edges on the map."),
        "vrs_enabled" => row("Variable-rate shading",
            "Lets the GPU shade different parts of the picture at different levels of detail."),
        "async_compute_enabled" => row("Asynchronous compute",
            "Lets the game send calculations to a separate GPU queue."),
        "transfer_queues_enabled" => row("Transfer queues", "Lets the game use separate queues for data transfers."),
        "desired_fps" => row("Desired frame rate",
            "No part of the game is known to read this second frame rate setting."),
        "graphics_quality_preset" => row("Engine graphics preset",
            "No part of the game is known to read this graphics preset number."),
    }
}

pub(super) fn words(key: &str) -> Words {
    if let Some(e) = entry(key) {
        return e.words;
    }
    match definitions().find(|s| s.key == key) {
        Some(s) => Words { label: s.label, about: s.about },
        None => Words { label: "", about: "" },
    }
}

pub(super) fn choice(key: &str, text: &'static str) -> Cow<'static, str> {
    Cow::Borrowed(match (key, text) {
        ("hdr_grade_strength", _) => return format!("{text}%").into(),
        ("hdr_grade_exposure", _) => {
            let Ok(number) = text.parse::<f64>() else { return text.into() };
            return format!("{:.0}%", 100.0 * number).into();
        }
        ("hdr_mapper", "native") => "Original",
        ("hdr_mapper", "psychov35") => "Psycho HDR-LARP",
        ("hdr_mapper", "psycho_reno") => "Psycho RenoDX",
        ("hdr_mapper", "agx") => "AgX Reference",
        ("hdr_mapper", "agx_matched") => "AgX Matched",
        ("hdr_mapper_peak", "auto") => "Auto",
        ("hdr_scene_nits" | "hdr_mapper_peak", _) => return format!("{text} nits").into(),
        ("hdr_controls", "simple") => "Simple",
        ("hdr_controls", "intermediate") => "Intermediate",
        ("hdr_controls", "advanced") => "Advanced",
        ("nr_input_mapping", "reno") => "Display (RenoDX)",
        ("nr_input_mapping", "custom") => "Custom",
        ("nr_precision", "standard") => "Standard (8-bit)",
        ("nr_precision", "high") => "High (FP16)",
        ("nr_reconstruction", "reno") => "Bounded Ratio",
        ("nr_reconstruction", "bt2020") => "Bounded Ratio (BT.2020)",
        ("nr_reconstruction", "direct") => "Direct",
        ("nr_model_input", "scene") => "Scene",
        ("nr_model_input", "graded") => "Graded",
        ("nr_model_input", "final") => "Final image",
        ("nr_style" | "nr2_style" | "nr3_style" | "nr4_style", "standard") => "Standard",
        ("nr_style" | "nr2_style" | "nr3_style" | "nr4_style", "natural") => "Natural",
        ("nr_style" | "nr2_style" | "nr3_style" | "nr4_style", "cinematic") => "Cinematic",
        ("panel_key", "pageup") => "Page Up",
        ("panel_key", "pagedown") => "Page Down",
        ("panel_key", "scrolllock") => "Scroll Lock",
        ("panel_key", "printscreen") => "Print Screen",
        ("panel_key", name) => {
            let mut label = name.to_owned();
            label[..1].make_ascii_uppercase();
            return label.into();
        }
        ("panel_position", "top-left") => "Top left",
        ("panel_position", "top-right") => "Top right",
        ("panel_position", "bottom-left") => "Bottom left",
        ("panel_position", "bottom-right") => "Bottom right",
        ("upscaler", "off") => "TAAU",
        ("upscaler_sharpening", "1") => "1.0",
        ("texture_detail", "1 level down") => "Half",
        ("texture_detail", "2 levels down") => "Quarter",
        ("decoration_resolution_shift" | "lens_flares_screen_res_div_exponent", shift) => match shift {
            "0" => "Full",
            "1" => "Half",
            "2" => "Quarter",
            "3" => "1/8",
            "4" => "1/16",
            _ => shift,
        },
        ("resolution", _) => return text.replace('x', "×").into(),
        ("hdr_peak_brightness" | "hdr_paper_white" | "hdr_grade_black", _) => return format!("{text} nits").into(),
        ("first_person_fov" | "frame_warp_reach", _) => return format!("{text}°").into(),
        (_, "dlss") => "DLSS",
        (_, "fsr") => "FSR",
        (_, "xess") => "XeSS",
        (_, "rcas") => "RCAS",
        (_, "cas") => "CAS",
        (_, "nis") => "NIS",
        (_, "off") => "Off",
        (_, "on") => "On",
        (_, "boost") => "Boost",
        (_, "full") => "Full",
        ("texture_sharpness", "sharp") => "Sharp",
        ("texture_sharpness", "soft") => "Soft",
        (_, "native") => "Native",
        (_, "ultra quality") => "Ultra quality",
        (_, "quality") => "Quality",
        (_, "balanced") => "Balanced",
        (_, "performance") => "Performance",
        (_, "ultra performance") => "Ultra performance",
        (_, "borderless") => "Borderless",
        (_, "windowed") => "Windowed",
        (_, "linear") => "Linear",
        (_, "quadratic") => "Quadratic",
        (_, "auto") => "Auto",
        (_, "always") => "Always",
        (_, "low") => "Low",
        (_, "medium") => "Medium",
        (_, "high") => "High",
        (_, "ultra") => "Ultra",
        _ => text,
    })
}

pub(super) fn kind(def: &Setting) -> Kind {
    match def.choices {
        _ if matches!(def.key, "nr_highlight_compression" | "nr_shadow_lift" | "nr_black_protection") => Kind::Slider,
        _ if def.key == "resolution" => Kind::Fixed,
        [a, b] if (a.text, b.text) == ("off", "on") => Kind::Switch,
        _ if matches!(def.target, larp_game::settings::Target::NeuralRenderingTuning { .. })
            && (def.key.ends_with("_intensity")
                || def.key.ends_with("_local_tone") || def.key.ends_with("_structure")
                || def.key.ends_with("_skin")) => Kind::Slider,
        _ => entry(def.key).map_or(Kind::Stepper, |e| e.kind),
    }
}

pub(super) fn order(def: &Setting) -> Vec<usize> {
    let mut indices: Vec<_> = (0..def.choices.len()).collect();
    // Identifiers follow launcher order, not numeric magnitude.
    if matches!(def.key, "panel_key" | "hdr_mapper") {
        return indices;
    }
    indices.sort_unstable_by(|&a, &b| def.choices[a].value.total_cmp(&def.choices[b].value));
    if entry(def.key).is_some_and(|e| e.descending) {
        indices.reverse();
    }
    // The game encodes full resolution as zero, before all the fractions.
    if def.key == "scaling_mode" {
        indices.rotate_left(1);
    }
    indices
}

pub(super) fn relevant(key: &str, value: &dyn Fn(&str) -> f64) -> bool {
    // Only show controls that can affect the selected processing path.
    for (prefix, pass) in [("nr2_", 2.0), ("nr3_", 3.0), ("nr4_", 4.0)] {
        if key.starts_with(prefix) {
            return value("neural_rendering_passes") >= pass && value("nr_link_passes") == 0.0;
        }
    }
    if TUNING.items.iter().any(|item| matches!(item, Item::Option(k) if *k == key)) {
        return value("hdr") > 0.0 && value("neural_rendering") > 0.0 && match key {
            "nr_highlight_compression" | "nr_shadow_lift" | "nr_black_protection" => value("nr_input_mapping") == 1.0,
            _ => true,
        };
    }
    let level = match key {
        "hdr_mapper_flare" | "hdr_grade_exposure" | "hdr_grade_shadows" | "hdr_grade_highlights"
        | "hdr_grade_contrast" => 1.0,
        "hdr_grade_black" | "hdr_grade_flare" | "hdr_grade_highlight_contrast"
        | "hdr_grade_highlight_saturation" | "hdr_grade_blowout" | "hdr_grade_gamut" => 2.0,
        _ => 0.0,
    };
    entry(key).is_none_or(|e| (e.visible)(value))
        && (level == 0.0 || value("hdr_controls") >= level)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::controls;

    #[test]
    fn every_setting_and_control_is_present_with_short_distinct_copy() {
        let mut expected: Vec<_> = definitions()
            .filter(|s| (!s.at_launch() && !s.ini_only()) || s.key == "resolution")
            .map(|s| Item::Option(s.key))
            .collect();
        expected.extend([
            Id::AimSensitivity, Id::StickSensitivity, Id::InvertY, Id::SprintMode, Id::KeyboardDriving,
            Id::VehicleAutoCenter, Id::NativeActions, Id::AircraftBumperYaw, Id::AircraftTenkeyless,
            Id::WheelWeaponSwitch, Id::AutoPadLayout,
            Id::PromptStyle, Id::ResetDefaults,
        ].map(Item::Control));
        expected.extend((0..mnk::CONTROLS.len()).map(|i| Item::Control(Id::Bind(i))));

        for tab in Tab::ALL {
            let mut labels = std::collections::HashSet::new();
            for &item in groups(tab).iter().flat_map(|g| g.items) {
                let at = expected.iter().position(|&i| i == item)
                    .unwrap_or_else(|| panic!("unknown or repeated row {item:?} in {tab:?}"));
                expected.swap_remove(at);
                let (label, about) = match item {
                    Item::Option(key) => {
                        let w = words(key);
                        (w.label, w.about)
                    }
                    Item::Control(id) => controls::words(id),
                };
                assert!((1..=34).contains(&label.chars().count()), "{tab:?}: {label}");
                assert!((1..=200).contains(&about.chars().count()), "{label}: {about}");
                assert!(labels.insert(label), "duplicate {label} in {tab:?}");
            }
        }
        assert!(expected.is_empty(), "missing rows: {expected:?}");
    }

    #[test]
    fn numeric_neural_sliders_cover_every_hundredth_in_all_passes() {
        for def in definitions().filter(|d| matches!(d.target, larp_game::settings::Target::NeuralRenderingTuning { .. })) {
            let high = match def.key.split_once('_').unwrap().1 {
                "intensity" | "skin" => 100,
                "local_tone" | "structure" => 200,
                _ => continue,
            };
            assert!(matches!(kind(def), Kind::Slider), "{}", def.key);
            let skip = usize::from(def.key.ends_with("_skin"));
            let values = &def.choices[skip..];
            assert_eq!(values.len(), high + 1);
            for (i, c) in values.iter().enumerate() {
                assert_eq!(c.value, i as f64 / 100.0);
            }
        }
    }

    #[test]
    fn only_active_unlinked_passes_have_separate_controls() {
        for count in 1..=4 {
            for linked in [false, true] {
                let shown = |key| relevant(key, &|name| match name {
                    "neural_rendering_passes" => count as f64,
                    "nr_link_passes" => u8::from(linked) as f64,
                    _ => panic!("unexpected key {name}"),
                });
                assert_eq!(shown("nr_link_passes"), count > 1);
                for (pass, group) in [FIRST, SECOND, THIRD, FOURTH].iter().enumerate() {
                    for &item in group.items {
                        let Item::Option(key) = item else { panic!() };
                        assert_eq!(shown(key), pass == 0 || (!linked && pass < count), "{key}");
                    }
                }
            }
        }
        assert_eq!(choice("nr4_style", "natural"), "Natural");
    }

    #[test]
    fn controls_match_the_actual_ranges() {
        for def in definitions() {
            if let [off, on] = def.choices && (off.text, on.text) == ("off", "on") {
                assert_eq!(kind(def), Kind::Switch, "{}", def.key);
            } else if def.choices.iter().all(|c| c.text.ends_with('%')) {
                assert_eq!(kind(def), Kind::Slider, "{}", def.key);
            }
        }
        let control = |key: &str| kind(definitions().find(|s| s.key == key).unwrap());
        assert_eq!(control("resolution"), Kind::Fixed);
        assert_eq!(control("rt_directional_shadows"), Kind::Stepper);
        assert_eq!(control("first_person_fov"), Kind::Slider);
        assert_eq!(choice("upscaler", "off"), "TAAU");
        assert_eq!(choice("hdr_paper_white", "150"), "150 nits");
        assert_eq!(choice("first_person_fov", "90"), "90°");
    }

    #[test]
    fn all_choices_are_reachable_and_right_increases_detail() {
        for def in definitions() {
            let mut indices = order(def);
            indices.sort_unstable();
            assert_eq!(indices, (0..def.choices.len()).collect::<Vec<_>>(), "{}", def.key);
        }
        let steps = |key: &str| {
            let def = definitions().find(|s| s.key == key).unwrap();
            order(def).into_iter().map(|i| choice(key, def.choices[i].text)).collect::<Vec<_>>()
        };
        assert_eq!(steps("texture_detail"), ["Quarter", "Half", "Full"]);
        assert_eq!(steps("texture_sharpness"), ["Off", "Soft", "Sharp"]);
        assert_eq!(steps("upscaler_mode"), [
            "Ultra performance", "Performance", "Balanced", "Quality", "Ultra quality", "Native",
        ]);
        let scales: Vec<Cow<'static, str>> = (25..=100).map(|n| format!("{n}%").into()).collect();
        assert_eq!(steps("neural_rendering_scale"), scales);
        assert_eq!(steps("nr_model_input"), ["Scene", "Graded", "Final image"]);
        assert_eq!(steps("nr_input_mapping"), ["Display (RenoDX)", "Custom"]);
        assert_eq!(steps("nr_reconstruction"), ["Bounded Ratio", "Bounded Ratio (BT.2020)", "Direct"]);
        assert_eq!(steps("panel_key"), [
            "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F11", "F12", "Insert",
            "Home", "End", "Page Up", "Page Down", "Pause", "Scroll Lock", "Print Screen", "Off",
        ]);
        assert_eq!(steps("perf_alerts"), ["Off", "Auto", "Always"]);
        assert_eq!(steps("display_mode"), ["Windowed", "Borderless"]);
        assert_eq!(steps("hdr_mapper"), ["Original", "Psycho HDR-LARP", "Psycho RenoDX", "AgX Reference", "AgX Matched"]);
        assert_eq!(steps("hdr_mapper_peak")[0], "Auto");
        assert_eq!(choice("hdr_mapper_peak", "1020"), "1020 nits");
        assert_eq!(choice("hdr_scene_nits", "203"), "203 nits");
        assert_eq!(steps("hdr_grade"), ["Off", "On"]);
        assert_eq!(steps("hdr_controls"), ["Simple", "Intermediate", "Advanced"]);
        let scales = steps("scaling_mode");
        assert_eq!(scales[0], "1/2");
        assert_eq!(scales.last().unwrap(), "1/1");
    }

    #[test]
    fn neural_hdr_controls_follow_the_active_path() {
        let visible = |key, hdr, nr, input| relevant(key, &|name| match name {
            "hdr" => hdr,
            "neural_rendering" => nr,
            "nr_input_mapping" => input,
            _ => panic!("unexpected dependency {name}"),
        });
        for hdr in [0., 1.] {
            assert!(visible("nr_model_input", hdr, 1., 0.));
            assert!(!visible("nr_model_input", hdr, 0., 0.));
        }
        for item in TUNING.items {
            let Item::Option(key) = item else { panic!() };
            assert!(!visible(key, 0., 1., 1.));
            assert!(!visible(key, 1., 0., 1.));
        }
        for input in [0., 1.] {
            let shown = |key| visible(key, 1., 1., input);
            for key in ["nr_highlight_compression", "nr_shadow_lift", "nr_black_protection"] {
                assert_eq!(shown(key), input == 1., "{key}");
            }
        }
    }

    #[test]
    fn lut_controls_show_one_slider_in_simple_and_two_otherwise() {
        for hdr in [0, 1] {
            for level in 0..=2 {
                let shown = |key| relevant(key, &|name| match name {
                    "hdr" => hdr as f64,
                    "hdr_controls" => level as f64,
                    "hdr_mapper" => 1.,
                    _ => panic!("unexpected key {name}"),
                });
                assert_eq!(shown("hdr_mapper_flare"), hdr == 1 && level > 0);
                assert_eq!(shown("hdr_lut_tone"), hdr == 1);
                assert_eq!(shown("hdr_lut_color"), hdr == 1 && level > 0);
            }
        }
    }

    #[test]
    fn visibility_follows_effective_values() {
        for (key, parent, shown_when_on) in [
            ("upscaler_mode", "upscaler", true),
            ("upscaler_sharpening", "upscaler", true),
            ("scaling_mode", "upscaler", false),
            ("frame_generator", "frame_generation", true),
            ("gamma", "hdr", false),
            ("hdr_peak_brightness", "hdr", true),
            ("hdr_brightness", "hdr", true),
            ("hdr_black_level", "hdr", true),
            ("hdr_paper_white", "hdr", true),
            ("hdr_advanced", "hdr", true),
            ("hdr_mapper", "hdr", true),
            ("hdr_grade", "hdr", true),
            ("first_person_fov", "first_person", true),
            ("motion_blur_limit", "motion_blur", true),
            ("motion_blur_scale", "motion_blur", true),
            ("frame_warp_reach", "frame_warp", true),
        ] {
            for value in [0.0, 1.0] {
                let shown = relevant(key, &|read| {
                    assert_eq!(read, parent, "{key}");
                    value
                });
                assert_eq!(shown, (value > 0.0) == shown_when_on, "{key} with {parent} = {value}");
            }
        }
        for upscaler in [0.0, 1.0, 2.0, 3.0] {
            for strength in [0.0, 0.1] {
                let shown = relevant("upscaler_sharpener", &|key| match key {
                    "upscaler" => upscaler,
                    "upscaler_sharpening" => strength,
                    _ => panic!("unexpected dependency {key}"),
                });
                assert_eq!(shown, upscaler > 0.0 && strength > 0.0);
            }
        }
    }
}
