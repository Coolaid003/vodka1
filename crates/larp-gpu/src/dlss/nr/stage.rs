//! Match the stage to a dispatch, independently of subsequent F10 edits.
//! Never load a driver, wait for a fence or create a feature in a title list.
use super::*;
use crate::dlssfg::NrInputs;
use crate::host::HostList;

// One atomic snapshot. Layout is shared with shader.hlsl.
const DEFAULTS: u32 = (50 << 4) | (50 << 11);
static EXPERIMENT: AtomicU32 = AtomicU32::new(DEFAULTS);

pub fn ask_experiment(mapping: u32, high: bool, compression: u32, lift: u32,
                      reconstruction: u32, black: u32) {
    let bits = mapping.min(1) | (reconstruction.min(2) << 2)
        | (compression.min(100) << 4) | (lift.min(100) << 11)
        | (black.min(100) << 18)
        | (u32::from(high) << 26);
    EXPERIMENT.store(bits, Relaxed);
}

// 0 Scene, 1 Graded, 2 Final image. SDR and HDR share this selection.
static INPUT: AtomicU32 = AtomicU32::new(1);
pub(crate) fn graded_requested() -> bool {
    INPUT.load(Relaxed) == 1 && super::epoch() != 0
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Normalization {
    Sdr = 0,
    BoundedRatio = 11,
    BoundedRatioBt2020 = 12,
    Direct = 13,
}

impl Normalization {
    #[cfg(test)]
    pub(super) fn metered(self) -> bool {
        self != Self::Sdr
    }
}

pub fn ask_stage(value: Option<f64>) {
    INPUT.store((value.unwrap_or(1.) as u32).min(2), Relaxed);
}
pub(crate) fn after_requested() -> bool {
    INPUT.load(Relaxed) != 2
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Processing {
    pub stage: &'static str,
    pub normalization: Normalization,
    pub high: bool,
    pub input: u32,
    pub lut_mask: u32,
    experiment: u32,
    scene: [u32; 6],
    grade: [u64; 2],
}
impl Processing {
    // Include only active settings in the history key. Changes to inactive
    // sliders must not reset Auto metering.
    fn new(
        stage: &'static str,
        hdr: bool,
    ) -> Self {
        Self {
            stage,
            normalization: if hdr { Normalization::BoundedRatio } else { Normalization::Sdr },
            high: false,
            input: 0,
            lut_mask: 0,
            experiment: 0,
            scene: [0; 6],
            grade: [0; 2],
        }
    }

    pub(super) fn current(stage: &'static str, hdr: bool) -> Self {
        let mut cfg = Self::from_bits(stage, hdr, EXPERIMENT.load(Relaxed));
        cfg.input = if stage == "Present" { 2 } else { INPUT.load(Relaxed) };
        if hdr && cfg.input != 0 {
            cfg.scene = crate::tonemap::neural_scene_key();
            if crate::tonemap::loaded_for_session() {
                let bits = crate::hdr::grade();
                let extra = crate::hdr::grade_extra();
                if bits as u32 >> 30 == 1 && display::enabled(bits, extra, true, DXGI_FORMAT(24)) {
                    cfg.grade = [bits, extra];
                }
            }
        }
        cfg
    }

    fn from_bits(stage: &'static str, hdr: bool, mut bits: u32) -> Self {
        if !hdr {
            return Self::new(stage, false);
        }
        // Only Custom consumes the saved sliders. Preserve its INI values
        // without leaking them into Display, including the history key.
        if bits & 3 != 1 {
            bits = (bits & !(0x1f_ffff << 4)) | (100 << 18);
        }
        bits &= !(1 << 25);
        let mut cfg = Self::new(stage, true);
        cfg.normalization = match (bits >> 2) & 3 {
            1 => Normalization::BoundedRatioBt2020,
            2 => Normalization::Direct,
            _ => cfg.normalization,
        };
        cfg.high = bits & (1 << 26) != 0;
        cfg.experiment = bits;
        cfg
    }


    pub(super) fn meter(self) -> bool {
        self.input != 2 && self.stage != "Present"
    }

    pub(super) fn constants(self, mut c: Constants) -> Constants {
        c.experiment = self.experiment;
        c.model_input = self.input;
        c.lut_mask = self.lut_mask;
        if self.input != 0 && self.normalization != Normalization::Sdr {
            let (white, peak) = crate::tonemap::grade_range();
            let [bits, extra] = self.grade;
            c.white = white;
            c.zoom = peak;
            c.grade_low = bits as u32 & 0x3fff_ffff;
            c.color = (bits >> 32) as u32;
            c.grade_extra = extra as u32;
            c.line = (extra >> 32) as u32;
        }
        c
    }
}

#[derive(Clone)]
pub(crate) struct Inline {
    receipt: Arc<AtomicBool>,
    pub(super) size: [u32; 2],
    pub(super) kind: Picture,
    pub(super) active: Option<Active>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Block {
    Presenter,
}

// Retry only the CPU handoff. Never resubmit GPU commands or wait holding the lock.
const HANDOFF_LIMIT: Duration = Duration::from_micros(500);

fn handoff<T>(
    mut claim: impl FnMut() -> Result<T, Block>,
    expired: impl Fn() -> bool,
) -> Result<T, Block> {
    loop {
        let blocked = match claim() {
            Ok(value) => return Ok(value),
            Err(reason) => reason,
        };
        if expired() {
            return Err(blocked);
        }
        for _ in 0..8 {
            std::hint::spin_loop();
        }
    }
}

fn claim_presenter() -> Result<MutexGuard<'static, Presenter>, Block> {
    STATE.try_lock().map_err(|_| Block::Presenter)
}

impl Inline {
    pub(crate) fn submitted(&self) {
        self.receipt
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

// HostList::hold releases a slot only after execution or abandonment. No
// inference about completion from the CPU frame number or present fence.
#[derive(Default)]
pub(super) struct Slots {
    holds: [Arc<()>; VIEW_RING as usize],
    pub ready: bool,
    pub last: u64,
    pub previous: Option<Arc<AtomicBool>>,
}
impl Slots {
    pub fn busy(&self) -> bool {
        self.holds.iter().any(|h| Arc::strong_count(h) > 1)
    }
    fn follows(&self, serial: u64) -> bool {
        self.last.checked_add(1) == Some(serial)
            && self
                .previous
                .as_ref()
                .is_some_and(|token| token.load(std::sync::atomic::Ordering::Acquire))
    }
    fn take(&self) -> Option<(usize, Arc<()>)> {
        self.holds
            .iter()
            .enumerate()
            .find(|(_, h)| Arc::strong_count(h) == 1)
            .map(|(i, h)| (i, h.clone()))
    }
}

fn linear_picture(desc: &D3D12_RESOURCE_DESC, size: [u32; 2], hdr: bool) -> Option<Picture> {
    // RGBA16_FLOAT (also behind a typeless view), RGBA32_FLOAT or R11G11B10_FLOAT.
    let view = match desc.Format.0 {
        9 | 10 => DXGI_FORMAT(10),
        2 | 26 => desc.Format,
        _ => return None,
    };
    let kind = Picture {
        hdr,
        view,
        srgb_view: false,
        store: view,
    };
    ((desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0) != 0
        && valid_surface(desc, size, view, kind))
    .then_some(kind)
}

pub(crate) fn inline(
    list: &HostList,
    state: &mut crate::draw::State,
    src: &ID3D12Resource,
    size: [u32; 2],
    hdr: bool,
    rr: bool,
    activation: u64,
    inputs: &NrInputs,
) -> Option<Inline> {
    // SAFETY: the live output of this dispatch, retained by the title list.
    let desc = unsafe { src.GetDesc() };
    let Some(kind) = linear_picture(&desc, size, hdr).filter(|_| !list.compute) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                ?size,
                format = desc.Format.0,
                flags = desc.Flags.0,
                compute = list.compute,
                hdr,
                "DLSS neural rendering: unsupported inline output or queue, using Present"
            );
        }
        return None;
    };
    let mut stamp = Inline {
        size,
        kind,
        active: None,
        receipt: Arc::default(),
    };
    let mut attempt = || -> Option<()> {
        let host = crate::host::host()?;
        let start = Instant::now();
        let mut guard = handoff(claim_presenter, || start.elapsed() >= HANDOFF_LIMIT).ok()?;
        let s = guard.state.as_mut().filter(|s| s.inline.ready)?;
        if s.epoch != activation
            || epoch() != activation
            || PAUSE.load(Relaxed) != 0
            || CLOSED.load(Relaxed)
            || GIVEN_UP.get().is_some()
        {
            return None;
        }
        if !s
            .profile
            .made_for
            .is_some_and(|m| m.picture == kind && m.size == size)
        {
            return None;
        }
        if pressured(crate::cardmem::pressure_level(), crate::cardmem::figures()) {
            return None;
        }
        if !runtime::check(host).is_ok_and(|e| !e.blocked()) {
            return None;
        }
        let (index, lease) = s.inline.take()?;
        s.gap |= !s.inline.follows(inputs.serial);
        s.inline.last = inputs.serial;
        s.inline.previous = Some(stamp.receipt.clone());
        let stage = if rr { "After RR" } else { "After SR" };
        list.hold(Box::new(lease));
        crate::cardzones::own(list, "layer: NR after DLSS");
        let route = Source::Inline {
            list,
            src,
            index,
            stage,
        };
        let applied = live::record(host, s, inputs, route).is_some();
        state.after_foreign(list);
        if !applied {
            return None;
        }
        stamp.active = Some(s.active(stage));
        Some(())
    };
    let _ = attempt();
    Some(stamp)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn experiment_is_inert_in_sdr_and_inactive_controls_do_not_reset_history() {
        let options = |bits| Processing::from_bits("After RR", true, bits);
        let all = DEFAULTS | 1 | 8 | (1 << 26);
        let sdr = Processing::from_bits("Present", false, all);
        assert_eq!(sdr, Processing::new("Present", false));
        assert!(!sdr.meter() && !sdr.high);
        let reno = options(DEFAULTS);
        assert!(reno.meter());
        for input in [0] {
            let baseline = options(DEFAULTS | input);
            assert_eq!(baseline, options(input | (100 << 11) | (100 << 4)));
            assert_eq!(baseline.experiment >> 18 & 127, 100);
            assert_eq!(baseline.experiment >> 11 & 127, 0);
        }
        assert_eq!(reno, options((100 << 18) | (1 << 25)));
        assert_eq!(reno.normalization, Normalization::BoundedRatio);
        let mut game = options(all);
        assert!(game.meter());
        game.input = 2;
        assert!(!game.meter() && game.high);
        assert_eq!(game.normalization, Normalization::Direct);
        assert_eq!(options(DEFAULTS | 1).experiment, 1 | (50 << 4) | (50 << 11));
        assert_ne!(options(DEFAULTS | 1), options(1 | (100 << 18)));
        assert_eq!(options(DEFAULTS | 4).normalization, Normalization::BoundedRatioBt2020);
        assert_eq!(options(DEFAULTS | 1).constants(Constants::default()).experiment,
                   DEFAULTS | 1);
    }

    #[test]
    fn model_input_is_shared_but_hdr_reconstruction_stays_out_of_sdr() {
        for hdr in [false, true] {
            for input in 0..=2 {
                let mut path = Processing::from_bits(if input == 2 { "Present" } else { "After SR" },
                    hdr, DEFAULTS | 1 | (1 << 26));
                path.input = input;
                assert_eq!(path.meter(), input != 2);
                assert_eq!(path.high, hdr);
                if !hdr { assert_eq!(path.experiment, 0); }
                let c = path.constants(Constants::default());
                assert_eq!(c.model_input, input);
                assert_eq!(c.experiment != 0, hdr);
            }
        }
    }

    #[test]
    fn default_reconstruction_depends_only_on_hdr() {
        for stage in ["Present", "After RR", "After SR"] {
            assert!(!Processing::new(stage, false).normalization.metered());
            assert_eq!(Processing::new(stage, true).normalization, Normalization::BoundedRatio);
        }
    }

    #[test]
    fn handoff_retries_only_until_admitted_or_out_of_time() {
        let mut attempts = [Err(Block::Presenter), Err(Block::Presenter), Ok(7)].into_iter();
        assert_eq!(handoff(|| attempts.next().unwrap(), || false), Ok(7));
        let mut attempts = [Err(Block::Presenter), Ok(8)].into_iter();
        assert_eq!(
            handoff(|| attempts.next().unwrap(), || true),
            Err(Block::Presenter)
        );
        assert_eq!(attempts.next(), Some(Ok(8)));
        assert_eq!(handoff(|| Ok(9), || panic!("fast path")), Ok(9));
    }

    #[test]
    fn title_slots_wait_for_reset() {
        let slots = Slots::default();
        let mut held = Vec::new();
        for i in 0..VIEW_RING as usize {
            let (at, t) = slots.take().unwrap();
            assert_eq!(at, i);
            held.push(t);
        }
        assert!(slots.take().is_none() && slots.busy());
        held.remove(0);
        assert_eq!(slots.take().unwrap().0, 0);
        drop(held);
        assert!(!slots.busy());
    }
    #[test]
    fn discarded_recording_does_not_advance_history() {
        let token = Arc::<AtomicBool>::default();
        let slots = Slots {
            last: 4,
            previous: Some(token.clone()),
            ..Default::default()
        };
        assert!(!slots.follows(5));
        token.store(true, std::sync::atomic::Ordering::Release);
        assert!(slots.follows(5));
        assert!(!slots.follows(6));
    }
    #[test]
    fn linear_requires_live_full_extent_uav() {
        let mut desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 3840,
            Height: 2160,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT(10),
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..Default::default()
        };
        let size = [3840, 2160];
        assert!(linear_picture(&desc, size, true).is_some());
        assert!(linear_picture(&desc, size, false).is_some());
        assert!(linear_picture(&desc, [1920, 1080], true).is_none());
        desc.Format = DXGI_FORMAT(24);
        assert!(linear_picture(&desc, size, true).is_none());
    }
}
