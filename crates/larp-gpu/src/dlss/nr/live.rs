//! Prepare and record the model chain for a single frame.
use super::*;
use crate::dlssfg::NrInputs;

pub(super) fn prepare(
    host: &Host,
    s: &mut State,
    size: [u32; 2],
    kind: Picture,
    stage: &'static str,
) -> bool {
    let profile = &mut s.profile;
    let scale = profile.resolution.update(scale(), Instant::now());
    let (chain, limited, count) = Chain::live(
        profile.requested_count, profile.limited, crate::overlay::advisor::vram::allows_neural_stacking(host.adapter_memory()),
    );
    profile.requested_count = count;
    profile.limited = limited;
    let processing = Processing::current(stage, kind.hdr);
    // A late edit must not feed ungraded linear data into Final image.
    if processing.input == 2 && stage != "Present" {
        return false;
    }
    let made = Made {
        size,
        work: work_size(size, scale),
        proxy: processing.proxy_format(),
        picture: kind,
    };
    match prepare_one(
        host,
        s,
        Request {
            made,
            chain,
            processing,
        },
    ) {
        Ok(ready) => ready,
        Err(reason) => {
            give_up(reason);
            false
        }
    }
}

pub(super) fn record(
    host: &Host,
    s: &mut State,
    inputs: &NrInputs,
    source: Source<'_>,
) -> Option<Arc<HostTexture>> {
    let (src, index, stage) = match source {
        Source::Present(shown) => (
            &shown.texture,
            ((s.sent + 1) % u64::from(VIEW_RING)) as usize,
            "Present",
        ),
        Source::Inline {
            src, index, stage, ..
        } => (src, index, stage),
    };
    let pass = s.pass.clone()?;
    let p = &mut s.profile;
    let mut job = Job::from_profile(p, stage, inputs.reset || s.gap)?;
    if let Some(timer) = &mut s.timer {
        job.sample = timer.sample();
    }
    job.reset_meter |= s.gap;
    let now = Instant::now();
    let delta = p.last_recorded.replace(now).map_or(1.0 / 60.0, |last| {
        now.saturating_duration_since(last).as_secs_f32().min(0.1)
    });
    let Made {
        size,
        picture: kind,
        ..
    } = job.made;
    let common = Constants {
        frame_seconds: delta,
        src: size,
        src_srgb: u32::from(kind.srgb_view),
        white: crate::hdr::scene_paper_white(),
        hdr: if matches!(source, Source::Inline { .. }) {
            if kind.hdr { 2 } else { 3 }
        } else {
            u32::from(kind.hdr)
        },
        ..Constants::default()
    };
    let mut record = |list: &ID3D12GraphicsCommandList| {
        job.sample.mark(list);
        let mut eval = |read: &[_], unread: &[_]| {
            crate::barriers::record_textures(list, read);
            job.record(
                list,
                &pass,
                index as u32 * VIEWS_PER_FRAME,
                src,
                inputs,
                common,
            );
            crate::barriers::record_textures(list, unread);
        };
        match source {
            Source::Present(shown) => {
                let (a, b) =
                    crate::barriers::bracket(shown, crate::barriers::ACCESS_SHADER_RESOURCE);
                eval(&a, &b);
            }
            Source::Inline { .. } => {
                let [a, b] = crate::barriers::around(
                    src,
                    [0; 6],
                    crate::barriers::LAYOUT_UNORDERED_ACCESS,
                    crate::barriers::ACCESS_SHADER_RESOURCE,
                );
                eval(&[a], &[b]);
                if !job.ok() {
                    return;
                }
                let resolved = &job.textures.resolved.texture;
                // SAFETY: matching extents and copy-compatible formats.
                unsafe {
                    // Only a fully resolved frame replaces the title UAV. Leave
                    // its original UAV layout for sharpening and the game.
                    let [dest, back] = crate::barriers::around(
                        src,
                        [0; 6],
                        crate::barriers::LAYOUT_UNORDERED_ACCESS,
                        crate::barriers::ACCESS_COPY_DEST,
                    );
                    crate::barriers::record_textures(list, &[dest]);
                    list.ResourceBarrier(&[transition(
                        resolved,
                        D3D12_RESOURCE_STATE_COMMON,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    )]);
                    list.CopyResource(src, resolved);
                    list.ResourceBarrier(&[transition(
                        resolved,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                        D3D12_RESOURCE_STATE_COMMON,
                    )]);
                    crate::barriers::record_textures(list, &[back]);
                }
            }
        }
        if job.ok() {
            let meter = job.processing.meter()
                .then(|| &job.textures.exposure[job.meter_index ^ 1]);
            job.sample.finish(list, meter);
        }
    };
    let ran = match source {
        Source::Present(_) => s.run(host, record),
        Source::Inline { list, .. } => {
            record(&list.list);
            true
        }
    };
    job.finish(s, ran, inputs);
    s.gap = !ran || !job.ok();
    let result = if s.gap {
        s.inline.ready = false;
        None
    } else {
        Some(job.textures.resolved.clone())
    };
    if !s.gap && let Some(timer) = &mut s.timer {
        // Inline::submitted is the positive receipt for the exact recording.
        // A dropped list without it cannot produce a valid sample.
        match source {
            Source::Present(_) => timer.submitted_nr(inputs.serial, &job, None),
            Source::Inline { .. } => {
                if let Some(receipt) = &s.inline.previous {
                    timer.submitted_nr(inputs.serial, &job, Some(receipt));
                }
            }
        }
    }
    let resources = Box::new((job, pass));
    match source {
        Source::Present(_) => s.retire(resources),
        Source::Inline { list, .. } => list.hold(resources),
    }
    result
}
