//! One settings snapshot per present. Never hold this lock around NGX calls.
use super::{Map, Mutex, held};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tuning {
    style: u32,
    intensity: f32,
    local_structure: f32,
    local_tone: f32,
    skin_structure: f32,
    auto_mask: bool,
    ui_correction: bool,
}

impl Tuning {
    const FIRST: Self = Self {
        style: 0,
        intensity: 1.0,
        local_structure: 1.0,
        local_tone: 1.0,
        skin_structure: 1.0,
        auto_mask: true,
        ui_correction: false,
    };

    /// Sent at creation and again at every evaluation.
    pub(super) fn set(self, map: &Map) {
        map.set_f32(c"DLSSNR.Intensity", self.intensity);
        map.set_u32(c"DLSSNR.Style", self.style);
        map.set_f32(c"DLSSNR.LocalStructureStrength", self.local_structure);
        map.set_f32(c"DLSSNR.LocalToneStrength", self.local_tone);
        map.set_f32(c"DLSSNR.SkinStructureStrength", self.skin_structure);
        map.set_u32(c"DLSSNR.UseAutoMask", u32::from(self.auto_mask));
        map.set_u32(c"DLSSNR.UICorrection", u32::from(self.ui_correction));
    }
}

pub(super) const MAX_PASSES: usize = 4;

#[derive(Clone, Copy)]
struct Settings {
    controls: [Tuning; MAX_PASSES],
    count: usize,
    linked: bool,
}

impl Settings {
    const DEFAULT: Self = Self {
        controls: [Tuning::FIRST; MAX_PASSES],
        count: 1,
        linked: true,
    };

    fn edit(&mut self, key: &str, value: Option<f64>) {
        let value = value.filter(|v| v.is_finite());
        match key {
            "neural_rendering_passes" => {
                self.count = (value.unwrap_or(1.) as usize).clamp(1, MAX_PASSES);
                return;
            }
            "nr_link_passes" => {
                self.linked = value.is_none_or(|v| v >= 0.5);
                return;
            }
            _ => {}
        }
        let Some((prefix, key)) = key.split_once('_') else {
            return;
        };
        let index = match prefix {
            "nr" => 0,
            "nr2" => 1,
            "nr3" => 2,
            "nr4" => 3,
            _ => return,
        };
        let t = &mut self.controls[index];
        let default = Self::DEFAULT.controls[index];
        let strength = |default| value.map_or(default, |v| v.clamp(0.0, 2.0) as f32);
        let flag = |default| value.map_or(default, |v| v >= 0.5);
        match key {
            "style" => t.style = value.map_or(default.style, |v| v.round().clamp(0.0, 2.0) as u32),
            "intensity" => t.intensity = strength(default.intensity).min(1.0),
            "local_tone" => t.local_tone = strength(default.local_tone),
            "structure" => t.local_structure = strength(default.local_structure),
            "skin" => {
                t.skin_structure = value.map_or(default.skin_structure, |v| {
                    if v < 0.0 { -1.0 } else { v.min(1.0) as f32 }
                })
            }
            "auto_mask" => t.auto_mask = flag(default.auto_mask),
            "ui_correction" => t.ui_correction = flag(default.ui_correction),
            _ => {}
        }
    }

    fn active(self, limited: bool) -> (Chain, bool) {
        let count = if limited { 1 } else { self.count };
        // Inactive edits must not invalidate the running model's history.
        let mut passes = [self.controls[0]; MAX_PASSES];
        if !self.linked {
            passes[..count].copy_from_slice(&self.controls[..count]);
        }
        (Chain { passes, count }, limited && self.count > 1)
    }
}

static SETTINGS: Mutex<Settings> = Mutex::new(Settings::DEFAULT);
/// Restore just this control on reset. Editing an inactive second pass
/// preserves the first pass's history.
pub fn ask_tuning(key: &str, value: Option<f64>) {
    held(&SETTINGS).edit(key, value);
}

/// The effective settings also identify the histories that are safe to reuse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Chain {
    pub(super) passes: [Tuning; MAX_PASSES],
    count: usize,
}

impl Chain {
    // Only suppress retries for the chain the driver actually rejected.
    pub(super) fn live(last: usize, limited: bool, allow_stacking: bool) -> (Self, bool, usize) {
        let settings = *held(&SETTINGS);
        let (chain, blocked) = settings.active(!allow_stacking || (limited && last == settings.count));
        (chain, blocked, settings.count)
    }

    pub(super) fn count(self) -> usize {
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn histories_follow_only_active_edits_and_reset_to_pass_defaults() {
        let mut s = Settings::DEFAULT;
        s.edit("nr_link_passes", Some(0.));
        let (single, _) = s.active(false);
        assert_eq!(single.count(), 1);
        s.edit("nr2_local_tone", Some(0.3));
        assert_eq!(s.active(false), (single, false));
        s.edit("neural_rendering_passes", Some(2.0));
        let (two, _) = s.active(false);
        assert_eq!(two.count(), 2);
        assert_eq!(two.passes[1].local_tone, 0.3);
        assert_ne!(two, single);
        assert_eq!(s.active(true), (single, true));
        s.edit("nr2_local_tone", None);
        assert_eq!(s.active(false).0.passes[1], Tuning::FIRST);
        assert_ne!(s.active(false).0, two);
        s.edit("neural_rendering_passes", None);
        assert_eq!(s.active(true), (single, false));
    }

    #[test]
    fn linked_passes_follow_first_and_retain_custom_values() {
        let mut s = Settings::DEFAULT;
        let original = s.active(false);
        s.edit("nr3_style", Some(2.));
        s.edit("nr4_intensity", Some(0.3));
        s.edit("nr_link_passes", Some(1.));
        assert_eq!(s.active(false), original);
        s.edit("neural_rendering_passes", Some(4.));
        s.edit("nr_structure", Some(1.2));
        let linked = s.active(false).0;
        assert_eq!(linked.count(), 4);
        assert!(
            linked
                .passes
                .iter()
                .all(|v| v.local_structure == 1.2 && *v == linked.passes[0])
        );
        assert_eq!(s.active(true).0.count(), 1);
        s.edit("nr_link_passes", Some(0.));
        let custom = s.active(false).0;
        assert_eq!(custom.passes[2].style, 2);
        assert_eq!(custom.passes[3].intensity, 0.3);
        s.edit("neural_rendering_passes", Some(3.));
        let three = s.active(false);
        s.edit("nr4_intensity", Some(2.0));
        assert_eq!(s.active(false), three);
        assert_eq!(three.0.count(), 3);
    }

    #[test]
    fn controls_are_independent_bounded_and_finite() {
        let mut s = Settings::DEFAULT;
        for (key, value) in [
            ("nr_style", 2.0),
            ("nr_intensity", 99.0),
            ("nr_local_tone", 1.0),
            ("nr_structure", -1.0),
            ("nr_skin", 0.8),
            ("nr_auto_mask", 0.0),
            ("nr_ui_correction", 0.0),
        ] {
            s.edit(key, Some(value));
        }
        assert_eq!(
            s.controls[0],
            Tuning {
                style: 2,
                intensity: 1.0,
                local_tone: 1.0,
                local_structure: 0.0,
                skin_structure: 0.8,
                auto_mask: false,
                ui_correction: false,
            }
        );
        assert_eq!(s.controls[1], Tuning::FIRST);
        s.edit("nr2_skin", Some(-1.0));
        assert_eq!(s.controls[1].skin_structure, -1.0);
        s.edit("nr2_skin", None);
        s.edit("nr2_ui_correction", Some(1.0));
        assert_eq!(s.controls[1].skin_structure, 1.0);
        assert!(s.controls[1].ui_correction);
        s.edit("nr_intensity", Some(f64::NAN));
        s.edit("nr_skin", None);
        assert_eq!(s.controls[0].intensity, 1.0);
        assert_eq!(s.controls[0].skin_structure, 1.0);
    }
}
