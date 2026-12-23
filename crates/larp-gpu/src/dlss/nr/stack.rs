//! Model lifetimes, memory admission and recording for one to four passes.
use super::*;
use crate::dlssfg::NrInputs;

pub(super) struct Profile {
    pub made_for: Option<Made>,
    pub(super) textures: Option<Textures>,
    pub(super) last_recorded: Option<Instant>,
    pub features: Vec<Feature>,
    pub resolution: Resolution,
    pub limited: bool,
    pub(super) requested_count: usize,
    pub last_tuning: Option<Chain>,
    pub processing: Option<Processing>,
    pub(super) meter_index: usize,
    pub(super) gap: bool,
    pub(super) failures: u32,
    pub(super) requested: Option<(Chain, Processing)>,
}

impl Profile {
    pub fn new(scale: f32) -> Self {
        Self {
            made_for: None,
            textures: None,
            last_recorded: None,
            features: Vec::with_capacity(tuning::MAX_PASSES),
            resolution: Resolution::new(scale),
            limited: false,
            requested_count: 1,
            last_tuning: None,
            processing: None,
            meter_index: 0,
            gap: true,
            failures: 0,
            requested: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Request {
    pub(super) made: Made,
    pub(super) chain: Chain,
    pub(super) processing: Processing,
}

pub(super) fn target(host: &Host, made: Made) -> Result<Arc<HostTexture>, String> {
    let t = texture(
        host,
        made.size,
        made.picture.store,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_COMMON,
    )?;
    Ok(Arc::new(HostTexture::own(
        t,
        D3D12_RESOURCE_STATE_COMMON.0 as u32,
    )))
}

pub(super) fn create_textures(host: &Host, made: Made) -> Result<Textures, String> {
    let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    let meter = || texture(host, [1, 1], METER_FORMAT, uav, PROXY_REST);
    Ok(Textures {
        exposure: [meter()?, meter()?],
        proxy: texture(host, made.work, made.proxy, uav, PROXY_REST)?,
        resolved: target(host, made)?,
    })
}

pub(super) fn prepare_one(host: &Host, s: &mut State, r: Request) -> Result<bool, String> {
    let in_use = s.inline.busy();
    let Request {
        made,
        chain,
        processing,
    } = r;
    let Made {
        size,
        work,
        picture: kind,
        proxy: format,
    } = made;
    if s.profile.made_for != Some(made) {
        if !usable(&host.device, format, true, true) {
            return Err(format!("unsupported NR proxy format {}", format.0));
        }
        if s.profile.made_for.is_some() {
            if in_use {
                return Ok(false);
            }
            s.retire_made();
        }
        if s.reap() < s.retired_at {
            return Ok(false);
        }
        if !fits_budget(
            crate::cardmem::fresh_figures(),
            size,
            work,
            kind.store,
            format,
        ) {
            pause(MEMORY);
            return Ok(false);
        }
        let textures = create_textures(host, made)?;
        s.profile.textures = Some(textures);
        s.profile.made_for = Some(made);
    }
    let count = s.profile.features.len();
    if count > chain.count() {
        if in_use {
            return Ok(false);
        }
        while s.profile.features.len() > chain.count() {
            s.retire_last();
        }
    }
    let finished = s.reap();
    if s.profile.features.iter().any(|f| f.made_at > finished) {
        return Ok(false);
    }
    if count < chain.count() {
        if finished < s.retired_at {
            return Ok(false);
        }
        let t = chain.passes[count];
        let needs_room = match count {
            0 => false, // fits_budget already admitted the first output
            1 => !fits_additional(crate::cardmem::fresh_figures(), work, format),
            // The remaining passes reuse outputs. Still require headroom
            // below the normal target for the model's private allocations.
            _ => !crate::cardmem::fresh_figures().is_some_and(|m| m.used < m.target()),
        };
        let result = if needs_room {
            Err("insufficient GPU memory for additional pass".to_owned())
        } else {
            s.make_feature(host, made, t)
        };
        if let Err(why) = result {
            if count > 0 && why != runtime::UPDATE {
                s.limit_to_first(&why);
            } else {
                return Err(why);
            }
        }
        return Ok(false);
    }
    if s.profile.requested.is_none_or(|(old, _)| old.count() != chain.count()) {
        timing::log_textures(&host.device, &s.profile);
    }
    s.profile.requested = Some((chain, processing));
    Ok(true)
}

pub(super) struct Job {
    snapshot: Option<Arc<crate::graded_luts::Snapshot>>,
    pub(super) made: Made,
    pub(super) textures: Textures,
    pub(super) reset_meter: bool,
    pub(super) features: [Option<Feature>; tuning::MAX_PASSES],
    pub(super) tuning: Chain,
    pub(super) processing: Processing,
    pub(super) changed: bool,
    pub(super) reset: bool,
    pub(super) meter_index: usize,
    pub(super) result: Option<u32>,
    pub(super) evaluated_pass: usize,
    pub(super) sample: timing::Sample,
}

impl Job {
    pub(super) fn from_profile(p: &Profile, stage: &'static str, gap: bool) -> Option<Self> {
        let (tuning, mut processing) = p.requested?;
        processing.stage = stage;
        let snapshot = if processing.input == 1 { crate::graded_luts::latest() } else { None };
        if let Some(s) = &snapshot {
            for (i, cube) in s.cubes.iter().enumerate() {
                if cube.is_some() { processing.lut_mask |= 1 << i; }
            }
            if crate::tonemap::lut::neural_cube().is_some() { processing.lut_mask |= 16; }
        }
        let changed = p.last_tuning != Some(tuning) || p.processing != Some(processing);
        if p.made_for?.proxy != processing.proxy_format() || tuning.count() != p.features.len() {
            return None;
        }
        Some(Self {
            snapshot,
            made: p.made_for?,
            textures: p.textures.clone()?,
            reset_meter: p.gap || changed,
            features: std::array::from_fn(|i| p.features.get(i).cloned()),
            tuning,
            processing,
            changed,
            reset: gap || p.gap || changed,
            meter_index: p.meter_index,
            result: None,
            evaluated_pass: 1,
            sample: timing::Sample::default(),
        })
    }

    pub(super) fn ok(&self) -> bool {
        self.result.is_some_and(succeeded)
    }

    pub(super) fn record(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        pass: &Pass,
        base: u32,
        src: &ID3D12Resource,
        inputs: &NrInputs,
        common: Constants,
    ) {
        let Made {
            size,
            work,
            picture: kind,
            proxy: format,
        } = self.made;
        let processing = self.processing;
        let frame = Frame {
            inputs,
            size: work,
            reset: self.reset,
        };
        let mut constants = processing.constants(Constants {
            work,
            same_size: u32::from(size == work),
            normalization: processing.normalization as u32,
            reset: u32::from(frame.reset),
            ..common
        });
        if let Some(scene) = &self.snapshot {
            constants.scene = scene.words;
            constants.blend = scene.blend;
        }
        let picture_view = Some((src, kind.view));
        let slot = base;
        let textures = &self.textures;
        let (proxy, resolved) = (&textures.proxy, &textures.resolved.texture);
        let meter_index = self.meter_index;
        let first = self.features[0].as_ref().unwrap();
        let tuning = self.tuning;
        // SAFETY: One list, distinct descriptors and outputs. The caller
        // brackets src for reading and retains this Job until retirement.
        let mut gain = None;
        unsafe {
            if processing.meter() {
                let prev = &textures.exposure[meter_index];
                let next = &textures.exposure[meter_index ^ 1];
                list.ResourceBarrier(&[transition(next, PROXY_REST, OUTPUT_REST)]);
                pass.dispatch(
                    list,
                    slot + 2 * VIEW_STRIDE,
                    [picture_view, Some((prev, METER_FORMAT)), None],
                    (next, METER_FORMAT),
                    &Constants {
                        mode: 2,
                        reset: if self.reset_meter { 2 } else { constants.reset },
                        ..constants
                    },
                    [1, 1], None,
                );
                list.ResourceBarrier(&[transition(next, OUTPUT_REST, PROXY_REST)]);
                gain = Some((next, METER_FORMAT));
            }
            list.ResourceBarrier(&[transition(
                proxy,
                PROXY_REST,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            )]);
            pass.dispatch(
                list,
                slot,
                [picture_view, gain, None],
                (proxy, format),
                &constants,
                work, self.snapshot.as_deref(),
            );
            list.ResourceBarrier(&[transition(
                proxy,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                PROXY_REST,
            )]);
        }
        let mut evaluated_pass = 1;
        let mut model = &first.output;
        self.sample.mark(list);
        let mut evaluated = first.inner.evaluate(list, |map| {
            set_evaluation(map, &frame, tuning.passes[0], proxy, model)
        });
        self.sample.mark(list);
        // Each instance owns an independent temporal history. Alternate outputs
        // so each pass reads the previous result and writes a separate texture.
        for i in 1..tuning.count() {
            if !succeeded(evaluated) {
                break;
            }
            let next = self.features[i].as_ref().unwrap();
            // SAFETY: previous output is live and back in UAV state after each iteration.
            unsafe { list.ResourceBarrier(&[transition(model, OUTPUT_REST, PROXY_REST)]) };
            evaluated_pass = i + 1;
            self.sample.mark(list);
            evaluated = next.inner.evaluate(list, |map| {
                set_evaluation(map, &frame, tuning.passes[i], model, &next.output)
            });
            self.sample.mark(list);
            // SAFETY: the matching transition after the last read by this pass.
            unsafe { list.ResourceBarrier(&[transition(model, PROXY_REST, OUTPUT_REST)]) };
            model = &next.output;
        }
        self.result = Some(evaluated);
        self.evaluated_pass = evaluated_pass;
        let ok = succeeded(evaluated);
        // SAFETY: as above. NGX's evaluation set state of its own on the
        // list: the dispatch sets everything it uses again.
        unsafe {
            if ok {
                let read_back = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
                list.ResourceBarrier(&[
                    transition(model, OUTPUT_REST, read_back),
                    transition(resolved, D3D12_RESOURCE_STATE_COMMON, OUTPUT_REST),
                ]);
                pass.dispatch(
                    list,
                    slot + VIEW_STRIDE,
                    [
                        picture_view,
                        Some((proxy, format)),
                        Some((model, format)),
                    ],
                    (resolved, kind.store),
                    &Constants {
                        mode: 1,
                        ..constants
                    },
                    size, None,
                );
                list.ResourceBarrier(&[
                    transition(model, read_back, OUTPUT_REST),
                    transition(resolved, OUTPUT_REST, D3D12_RESOURCE_STATE_COMMON),
                ]);
                self.sample.mark(list);
            } else {
                // A refused evaluation may already have recorded UAV
                // writes. Never read that output or race its next use.
                crate::host::order_uav_inputs(list, std::iter::once(model));
            }
        }
    }

    pub(super) fn finish(&mut self, s: &mut State, ran: bool, inputs: &NrInputs) {
        let ok = self.ok() && ran;
        let p = &mut s.profile;
        p.gap = !ok;
        if ok {
            if self.processing.meter() {
                p.meter_index ^= 1;
            }
            if self.changed {
                let frame = Frame {
                    inputs,
                    size: self.made.work,
                    reset: self.reset,
                };
                tracing::info!(serial=inputs.serial,passes=self.evaluated_pass,
                    proxy_format=self.made.proxy.0,
                    input=match self.processing.input {
                        1 if self.processing.lut_mask & 3 == 3 => "Graded",
                        1 => "Scene (waiting for LUTs)",
                        2 => "Final image",
                        _ => "Scene",
                    },
                    tuning=?self.tuning,processing=?self.processing,model=?self.made.work,
                    picture=format_args!("{}x{} format {}",self.made.size[0],self.made.size[1],self.made.picture.view.0),
                    depth=?frame_region(&frame,false),motion_vectors=?frame_region(&frame,true),
                    "DLSS neural rendering: the first frame was evaluated for these settings");
            }
            p.last_tuning = Some(self.tuning);
            p.processing = Some(self.processing);
            p.failures = 0;
            return;
        }
        p.failures += 1;
        if p.failures == 1 {
            tracing::warn!(pass=self.evaluated_pass,result=?self.result,ran,
            "DLSS neural rendering: evaluation not applied");
        }
        if self.result == Some(runtime::OUT_OF_DATE) {
            give_up(runtime::UPDATE.into());
        } else if p.failures >= GIVE_UP_AFTER {
            give_up(format!(
                "NGX refused {GIVE_UP_AFTER} consecutive frames ({:?})",
                self.result
            ));
        } else if self.evaluated_pass > 1 {
            s.limit_to_first("NGX refused an additional evaluation");
        }
    }
}
