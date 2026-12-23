//! Optional native HDR-LARP 1.3.0 path. Constants carried by the game's
//! pixel draws, following larp-frontier / DropItLikeItsHot. No ReShade.
//! Windows builds embed the shader pack. Other hosts can supply it separately.
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
};

pub(crate) mod lut;

const ROCKSTAR: u32 = 1;
const PSYCHO: u32 = 8;
const AGX: u32 = 9;
const PSYCHO_RENO: u32 = 10;
const AGX_MATCHED: u32 = 11;

pub(crate) const COMPOSITES: [&str; 12] = [
    "7c649c422f6208e4",
    "6318f669e4f17d65",
    "21da915f3071c7a5",
    "5970ee6dbc47ec61",
    "bfd618d6a92d6fbd",
    "04162eaed327d750",
    "0d516ef9c316e80e",
    "edc1d860ca8cdb6f",
    "be9c4e3519c1360a",
    "31d25b75128c30a0",
    "7e423c68e6346a24",
    "7a5b7c591df68abf",
];
// The rebuilt PS_BlitHDRACES in the 0.8.1 title shader set.
pub(crate) const PQ: &str = "76cf21306691cd0c";
pub(crate) const UI: &str = "6cf64d35bc433830";
pub(crate) fn hashes() -> impl Iterator<Item = &'static str> {
    COMPOSITES.into_iter().chain([PQ, UI])
}
pub(crate) const DWORDS: u32 = 8;
static ADVANCED: AtomicBool = AtomicBool::new(false);
static PACK: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
static SEEN: AtomicU32 = AtomicU32::new(0);

/// Read from the title profile before shader_replace::open. F10 edits
/// affect the next process only, never the active replacement set.
pub fn set_advanced(enabled: bool) {
    ADVANCED.store(enabled, Relaxed);
}

pub fn loaded_for_session() -> bool {
    PACK.load(Relaxed)
}

fn select_pack(enabled: bool, bundled: bool, override_value: Option<&str>) -> bool {
    enabled && override_value.map_or(bundled, |value| value == "1")
}

pub(crate) fn requested(bundled: bool) -> bool {
    let force = std::env::var("VODKA_HDR_NATIVE").ok();
    select_pack(ADVANCED.load(Relaxed), bundled, force.as_deref())
}

pub(crate) fn loaded() {
    PACK.store(true, Relaxed);
}

pub(crate) fn role(hash: &str) -> Option<u8> {
    if !PACK.load(Relaxed) {
        return None;
    }
    match hash {
        PQ => Some(2),
        UI => Some(4),
        _ if COMPOSITES.contains(&hash) => Some(1),
        _ => None,
    }
}

pub(crate) fn fail(hash: &str) {
    if !FAILED.swap(true, Relaxed) {
        tracing::warn!(
            hash,
            "Native HDR: incomplete shader path, mapper disabled for this session"
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Settings {
    mode: u32,
    peak: u32,
    white: u32,
    tone: u32,
    color: u32,
    flare: u32,
}

const DEFAULT: Settings = Settings {
    mode: ROCKSTAR,
    peak: 0,
    white: 203,
    tone: 100,
    color: 100,
    flare: 0,
};
static SETTINGS: Mutex<Settings> = Mutex::new(DEFAULT);

impl Settings {
    fn edit(&mut self, key: &str, value: Option<f64>) {
        let v = |default: u32| {
            value
                .filter(|x| x.is_finite())
                .map_or(default, |x| x.round() as u32)
        };
        match key {
            "hdr_mapper" => {
                self.mode = match v(DEFAULT.mode) {
                    m @ (ROCKSTAR | PSYCHO | AGX | PSYCHO_RENO | AGX_MATCHED) => m,
                    _ => DEFAULT.mode,
                }
            }
            "hdr_scene_nits" => self.white = v(DEFAULT.white).clamp(80, 500),
            "hdr_mapper_peak" => {
                self.peak = match v(0) {
                    n @ 400..=4000 => n,
                    _ => 0,
                }
            }
            "hdr_lut_tone" => self.tone = v(DEFAULT.tone).min(100),
            "hdr_lut_color" => self.color = v(DEFAULT.color).min(100),
            "hdr_mapper_flare" => self.flare = v(0).min(100),
            _ => {}
        }
    }

    fn words(self, panel: f32, heap: u32, ui: f32, flags: u32) -> [u32; 8] {
        let peak = if self.peak != 0 {
            self.peak as f32
        } else if panel.is_finite() && panel > 0.0 {
            panel.clamp(80., 10000.)
        } else {
            1000.
        };
        // Bits 0..3 retain the post effects and paired HUD/PQ controls.
        // 4..10 hold the color percentage. 11..31 are local to the draw heap.
        [
            (self.mode as f32).to_bits(),
            peak.to_bits(),
            (self.white as f32).min(peak).to_bits(),
            heap,
            (self.tone as f32 / 100.).to_bits(),
            (self.flare as f32 / 100.).to_bits(),
            ui.to_bits(),
            flags | (self.color << 4),
        ]
    }
}

pub fn ask(key: &str, value: Option<f64>) {
    SETTINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .edit(key, value);
}

/// Publish a joint Simple edit or its rollback in one frame snapshot.
pub fn ask_lut(tone: f64, color: f64) {
    let mut cfg = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    cfg.edit("hdr_lut_tone", Some(tone));
    cfg.edit("hdr_lut_color", Some(color));
}

pub fn status() -> String {
    if !PACK.load(Relaxed) {
        return "Native HDR pack unavailable. Check the build and launcher log.".into();
    }
    if FAILED.load(Relaxed) {
        return "Native HDR unavailable. See launcher.log.".into();
    }
    if !crate::hdr::hdr_active() {
        return "Waiting for HDR10 output.".into();
    }
    if SEEN.load(Relaxed) & 3 != 3 {
        return "Waiting for the scene and HDR output passes.".into();
    }
    let cfg = *SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(cfg.mode, AGX | AGX_MATCHED) && (!lut::available() || lut::slot().is_none()) {
        return "AgX unavailable. Using Rockstar. Check the LUT upload in the log.".into();
    }
    "Native HDR ready. Output grading is a separate final adjustment.".into()
}

// Stage 1 = Composite, 2 = PQ, 4 = SDR UI over the HDR scene.
// Snapshot the menu once per game frame token. GPU execution is asynchronous.
#[derive(Default)]
struct Frame {
    stamp: Option<u64>,
    params: [u32; 8],
    last: Option<[u32; 8]>,
}
static FRAME: Mutex<Frame> = Mutex::new(Frame {
    stamp: None,
    params: [0; 8],
    last: None,
});

// Bind only on the heap associated with this draw. The scene controls are
// frame-latched, but a descriptor from another heap can never be reused.
fn for_heap(mut params: [u32; 8], slot: Option<u32>) -> [u32; 8] {
    if [AGX, AGX_MATCHED].iter().any(|&mode| params[0] == (mode as f32).to_bits()) {
        if let Some(i) = slot.filter(|&i| i < 1 << 21) {
            params[7] |= i << 11;
        } else {
            // Never sample an unbound descriptor, including on an unrelated heap.
            params[0] = (ROCKSTAR as f32).to_bits();
        }
    }
    params
}

/// Match the scene controls latched for this frame, including a manual peak.
/// The neural input meter has its own normalization and is unaffected.
pub(crate) fn grade_range() -> (f32, u32) {
    let p = FRAME.lock().unwrap_or_else(|e| e.into_inner()).params;
    if p[0] == 0 {
        return (
            crate::hdr::scene_paper_white(),
            crate::hdr::display_info().map_or(1000, |v| v[1].round() as u32),
        );
    }
    (f32::from_bits(p[2]), f32::from_bits(p[1]).round() as u32)
}

/// Exclude volatile descriptor indices when keying the model history.
pub(crate) fn neural_scene_key() -> [u32; 6] {
    let p = FRAME.lock().unwrap_or_else(|e| e.into_inner()).params;
    [p[0], p[1], p[2], p[4], p[5], p[7] & 0x7ff]
}

pub(crate) fn constants(role: u8, hash: &str, lut_slot: Option<u32>) -> [u32; 8] {
    let mut frame = FRAME.lock().unwrap_or_else(|e| e.into_inner());
    let stamp = crate::frame::current();
    let seen = SEEN.fetch_or(role as u32, Relaxed);
    if seen & role as u32 == 0 {
        tracing::info!(hash, role, "Native HDR: pixel pass bound");
    }
    if frame.stamp != Some(stamp) {
        let mut cfg = *SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
        if seen & 3 != 3 || FAILED.load(Relaxed) || !crate::hdr::hdr_active() {
            cfg.mode = 0;
        }
        let strips = crate::shader_cache::postfx_asked();
        // Switch to the matching UI inverse and PQ black floor together,
        // only after observing the actual single-plane UI replacement.
        let flags = u32::from(strips.gradient)
            | (u32::from(strips.vignette) << 2)
            | (u32::from(seen & 7 == 7) << 3);
        let panel = if cfg.mode != 0 && cfg.peak == 0 {
            crate::hdr::display_info().map_or(1000., |p| p[1])
        } else {
            1000.
        };
        let words = cfg.words(
            panel,
            larp_shader::emit::heap_view_slot(),
            crate::hdr::paper_white(),
            flags,
        );
        if frame.last != Some(words) {
            tracing::info!(
                ?cfg,
                peak = f32::from_bits(words[1]),
                flags,
                "Native HDR: latched"
            );
            frame.last = Some(words);
        }
        frame.stamp = Some(stamp);
        frame.params = words;
    }
    let slot = lut_slot.filter(|_| lut::available());
    for_heap(frame.params, slot)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn advanced_hdr_requires_explicit_opt_in() {
        for bundled in [false, true] {
            for value in [None, Some("0"), Some("1")] {
                assert!(!select_pack(false, bundled, value));
            }
            assert!(select_pack(true, bundled, Some("1")));
            assert!(!select_pack(true, bundled, Some("0")));
            assert_eq!(select_pack(true, bundled, None), bundled);
        }
    }

    #[test]
    fn only_agx_uses_a_local_descriptor() {
        for mode in [0, ROCKSTAR, PSYCHO, AGX, PSYCHO_RENO, AGX_MATCHED] {
            let cfg = Settings {
                mode,
                color: 73,
                ..DEFAULT
            };
            let words = cfg.words(1000., 33, 150., 13);
            for slot in [0, 606783, 2097151] {
                let w = for_heap(words, Some(slot));
                assert_eq!(w[0], words[0]);
                assert_eq!(
                    w[7],
                    13 | (73 << 4) | if matches!(mode, AGX | AGX_MATCHED) { slot << 11 } else { 0 }
                );
            }
            for bad in [None, Some(2097152)] {
                let w = for_heap(words, bad);
                let fallback = if matches!(mode, AGX | AGX_MATCHED) { ROCKSTAR } else { mode };
                assert_eq!(w[0], (fallback as f32).to_bits());
                assert_eq!(w[1..], words[1..]);
            }
        }
    }

    #[test]
    fn lut_sliders_and_flags_are_independent() {
        for tone in 0..=100 {
            for color in 0..=100 {
                let mut cfg = DEFAULT;
                cfg.edit("hdr_lut_tone", Some(tone as f64));
                cfg.edit("hdr_lut_color", Some(color as f64));
                let words = cfg.words(1000., 33, 150., 13);
                assert_eq!(f32::from_bits(words[4]), tone as f32 / 100.);
                assert_eq!(words[7], 13 | color << 4);
                cfg.edit("hdr_lut_tone", None);
                cfg.edit("hdr_lut_color", None);
                assert_eq!(cfg, DEFAULT);
            }
        }
    }

    #[test]
    fn defaults_and_invalid_modes_use_rockstar() {
        let mut cfg = DEFAULT;
        for mode in [0, 1, 2, 3, 4, 5, 6, 7, 12] {
            cfg.edit("hdr_mapper", Some(mode as f64));
            assert_eq!(cfg, DEFAULT);
        }
        let p = cfg.words(1020., 606783, 203., 5);
        assert_eq!(
            p,
            [
                1f32.to_bits(),
                1020f32.to_bits(),
                203f32.to_bits(),
                606783,
                1f32.to_bits(),
                0,
                203f32.to_bits(),
                5 | 100 << 4
            ]
        );
        cfg.edit("hdr_mapper", Some(9.));
        cfg.edit("hdr_mapper_peak", Some(800.));
        cfg.edit("hdr_scene_nits", Some(180.));
        assert_eq!(
            cfg.words(1020., 1, 150., 0)[..3],
            [9f32.to_bits(), 800f32.to_bits(), 180f32.to_bits()]
        );
    }
}
