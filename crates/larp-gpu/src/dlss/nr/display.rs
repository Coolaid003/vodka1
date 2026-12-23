//! Optional global HDR10 display adjustment after scene exposure and NGX.
//! The presenter serializes submits before the FG
//! HUD-less copy and the real frame's copy on the same graphics queue.
use super::*;
use crate::barriers;

const PQ: DXGI_FORMAT = DXGI_FORMAT(24);
const COMMON: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COMMON;

struct Renderer {
    // Only the private list/fence machinery is used. No NGX session or
    // profiles are prepared. This queue has its own descriptor ring.
    queue: State,
    pass: Pass,
    target: Option<([u32; 2], Arc<HostTexture>)>,
    retry: Option<Instant>,
}

#[derive(Default)]
struct Screen {
    renderer: Option<Renderer>,
    failed: bool,
    last: Option<(u64, u64, [u32; 2])>,
    missed: u64,
}

static SCREEN: Mutex<Screen> = Mutex::new(Screen {
    renderer: None,
    failed: false,
    last: None,
    missed: 0,
});
static LIVE: AtomicBool = AtomicBool::new(false);

pub(super) fn enabled(bits: u64, extra: u64, hdr: bool, format: DXGI_FORMAT) -> bool {
    let strength = 100 + ((extra >> 48) as i8) as i32;
    hdr && format == PQ
        && matches!(bits as u32 >> 30, 1 | 2)
        && strength > 0
        && ((bits & !(3u64 << 30)) != 0 || (extra & 0xffff_ffff_ffff) != 0)
}

impl Renderer {
    fn new(host: &Host) -> Result<Self, String> {
        if !usable(&host.device, PQ, true, false) {
            return Err("missing R10G10B10A2 load/store support".into());
        }
        let pass = Pass::with_entry(&host.device, windows::core::s!("display_hdr10"))?;
        let queue = State::new(host).ok_or("no display fence")?;
        Ok(Self {
            queue,
            pass,
            target: None,
            retry: None,
        })
    }

    fn draw(
        &mut self,
        host: &Host,
        shown: &HostTexture,
        size: [u32; 2],
        bits: u64,
        extra: u64,
        range: (f32, u32),
    ) -> Result<Arc<HostTexture>, String> {
        // SAFETY: the caller holds the picture for the duration of recording.
        let d = unsafe { shown.texture.GetDesc() };
        let kind = picture(d.Format, true).ok_or("unsupported HDR surface")?;
        if !valid_surface(&d, size, PQ, kind)
            || !matches!(shown.layout_of(0), Some(layout) if layout != barriers::LAYOUT_UNDEFINED)
            || shown.rest().is_some_and(|s| s != COMMON.0 as u32)
        {
            return Err("unreadable HDR scene".into());
        }
        let next = self.queue.sent + 1;
        if !slot_available(next, self.queue.reap()) {
            return Err("display descriptor ring busy".into());
        }
        if !self.target.as_ref().is_some_and(|(s, _)| *s == size) {
            // Earlier graphics submissions own their references. Avoid
            // holding a second 4K surface across a failed resize.
            self.target = None;
            if self.retry.is_some_and(|deadline| Instant::now() < deadline) {
                return Err("display allocation cooling down".into());
            }
            self.retry = Some(Instant::now() + Duration::from_secs(2));
            if pressured(crate::cardmem::pressure_level(), crate::cardmem::figures()) {
                return Err("display allocation paused for VRAM pressure".into());
            }
            let dst = texture(
                host,
                size,
                PQ,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                COMMON,
            )?;
            tracing::debug!(
                target_bytes = timing::texture_bytes(&host.device, &dst),
                "HDR grade: active texture"
            );
            self.target = Some((size, Arc::new(HostTexture::own(dst, COMMON.0 as u32))));
            self.retry = None;
        }
        let out = self.target.as_ref().unwrap().1.clone();
        if out.texture.as_raw() == shown.texture.as_raw() {
            return Err("would overwrite display input".into());
        }
        let slot = (next % u64::from(VIEW_RING)) as u32 * VIEWS_PER_FRAME;
        let params = Constants {
            src: size,
            mode: 1,
            hdr: 1,
            work: [bits as u32 & 0x3fff_ffff, extra as u32],
            color: (bits >> 32) as u32, // upper three grade controls
            line: (extra >> 32) as u32,
            view: bits as u32 >> 30,
            white: range.0,
            zoom: range.1,
            ..Default::default()
        };
        let (read, restore) = barriers::bracket(shown, barriers::ACCESS_SHADER_RESOURCE);
        let pass = &self.pass;
        let mut sample = self.queue.timer.as_mut().map(timing::Timer::sample).unwrap_or_default();
        // SAFETY: the slot retired before reuse. Both images are pinned until
        // the list's own fence signals. Restore both states before any FG work.
        if !self.queue.run(host, |list| unsafe {
            sample.mark(list);
            barriers::record_textures(list, &read);
            list.ResourceBarrier(&[transition(&out.texture, COMMON, OUTPUT_REST)]);
            pass.dispatch(
                list,
                slot,
                [Some((&shown.texture, kind.view)), None, None],
                (&out.texture, PQ),
                &params,
                size, None,
            );
            list.ResourceBarrier(&[transition(&out.texture, OUTPUT_REST, COMMON)]);
            barriers::record_textures(list, &restore);
            sample.finish(list, None);
        }) {
            return Err("display command recording failed".into());
        }
        if let Some(timer) = &mut self.queue.timer {
            timer.submitted_grade(next, &sample);
        }
        self.queue
            .retire(Box::new((Held(Some(shown.texture.clone())), out.clone(), sample)));
        Ok(out)
    }
}

pub(crate) fn present(
    host: &Host,
    shown: &HostTexture,
    size: [u32; 2],
    format: DXGI_FORMAT,
) -> Option<Arc<HostTexture>> {
    if !crate::tonemap::loaded_for_session() {
        return None;
    }
    let bits = crate::hdr::grade();
    let extra = crate::hdr::grade_extra();
    if !enabled(bits, extra, crate::hdr::hdr_active(), format) {
        if LIVE.load(Relaxed) {
            let mut screen = held(&SCREEN);
            if screen.last.take().is_some() {
                tracing::info!(missed = screen.missed, "HDR grade: passthrough");
            }
            if screen
                .renderer
                .as_mut()
                .is_none_or(|r| r.queue.reap() == r.queue.sent)
            {
                // Keep the compiled pipeline for F10 toggles. Free the large
                // surface. A downstream consumer holds its own reference.
                if let Some(r) = &mut screen.renderer {
                    r.target = None;
                    r.retry = None;
                }
                screen.failed = false;
                screen.missed = 0;
                LIVE.store(false, Relaxed);
            }
        }
        return None;
    }
    let mut screen = held(&SCREEN);
    if screen.failed {
        return None;
    }
    LIVE.store(true, Relaxed);
    if screen.renderer.is_none() {
        match Renderer::new(host) {
            Ok(r) => screen.renderer = Some(r),
            Err(reason) => {
                screen.failed = true;
                tracing::warn!(%reason,"HDR grade: unavailable, using original scene");
                return None;
            }
        }
    }
    let (white, peak) = crate::tonemap::grade_range();
    let renderer = screen.renderer.as_mut().unwrap();
    match renderer.draw(host, shown, size, bits, extra, (white, peak)) {
        Ok(out) => {
            let serial = renderer.queue.sent;
            if screen.last != Some((bits, extra, size)) || serial % 600 == 0 {
                let steps = [0, 8, 16, 32, 40, 48].map(|i| (bits >> i) as i8);
                tracing::info!(
                    ?size,
                    mode = bits as u32 >> 30,
                    ?steps,
                    extended_steps = ?[0, 8, 16, 24, 32, 40, 48].map(|s| (extra >> s) as i8),
                    white, peak,
                    serial,
                    missed = screen.missed,
                    "HDR grade: submitted"
                );
                screen.last = Some((bits, extra, size));
            }
            Some(out)
        }
        Err(reason) => {
            screen.missed += 1;
            if screen.missed == 1 || screen.missed % 600 == 0 {
                tracing::warn!(%reason,missed=screen.missed,"HDR grade: frame bypassed");
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const LEFT: u64 = 29 | (30 << 5) | (31 << 15) | (6 << 25);
    #[test]
    fn display_off_and_neutral_bypass_pq_and_sdr() {
        let on = 1 << 30;
        assert!(!enabled(LEFT, 0, true, PQ));
        assert!(!enabled(on, 0, true, PQ));
        for fine in [1u64 << 32, 255u64 << 40, 1u64 << 48] {
            assert!(enabled(on | fine, 0, true, PQ));
            assert!(enabled((2 << 30) | fine, 0, true, PQ));
            assert!(!enabled(fine, 0, true, PQ));
            assert!(!enabled(on | fine, 156u64 << 48, true, PQ));
        }
        assert!(!enabled(LEFT | on, 10, false, PQ));
        assert!(!enabled(LEFT | on, 10, true, PROXY_FORMAT));
        assert!(enabled(LEFT | on, 0, true, PQ));
        assert!(enabled(LEFT | (2 << 30), 0, true, PQ));
        assert!(enabled(on, 10, true, PQ));
        assert!(!enabled(0, 10, true, PQ));
        let zero_strength = 156u64 << 48;
        assert!(!enabled(LEFT | on, 10 | zero_strength, true, PQ));
        assert!(!enabled(on, 206u64 << 48, true, PQ));
        assert!(enabled(LEFT | on, 206u64 << 48, true, PQ));
    }
}
