//! Sparse DEBUG measurements, adapted from somacoder's VODKA #272.
//! Only one outstanding sample per queue owner. Like descriptors, the timestamp
//! heap and readback stay leased until the *recording* retires, even inline.

use super::{Host, Job, METER_FORMAT, PROXY_REST, transition, tuning::MAX_PASSES};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Acquire},
};
use windows::Win32::Graphics::Direct3D12::*;

// Start, one pair per NGX evaluation, resolve end and list tail.
const fn nr_stamps(passes: usize) -> usize {
    2 * passes + 3
}
const STAMPS: usize = nr_stamps(MAX_PASSES);
// Copy the 1x1 FP16 meter after timing, on the next aligned texture footprint.
const EV_OFFSET: usize = 512;
const _: () = assert!(STAMPS * size_of::<u64>() <= EV_OFFSET);

fn due(frame: u64, debug: bool) -> bool {
    debug && frame.is_multiple_of(300)
}

#[derive(Debug, Default, PartialEq)]
struct Costs {
    proxy_us: f64,
    model_us: [f64; MAX_PASSES],
    barriers_us: f64,
    resolve_us: f64,
    tail_us: f64,
    total_us: f64,
}

fn elapsed(ticks: &[u64], hz: u64) -> Option<f64> {
    if hz == 0 || !ticks.is_sorted() || ticks.first() == ticks.last() {
        return None;
    }
    Some((ticks.last()? - ticks.first()?) as f64 * 1_000_000.0 / hz as f64)
}

fn costs(ticks: &[u64], hz: u64, passes: usize) -> Option<Costs> {
    if !(1..=MAX_PASSES).contains(&passes) || ticks.len() != nr_stamps(passes) {
        return None;
    }
    let mut result = Costs {
        total_us: elapsed(ticks, hz)?,
        ..Costs::default()
    };
    let us = |i: usize| (ticks[i + 1] - ticks[i]) as f64 * 1_000_000.0 / hz as f64;
    result.proxy_us = us(0);
    for i in 0..passes {
        result.model_us[i] = us(2 * i + 1);
        if i + 1 < passes {
            result.barriers_us += us(2 * i + 2);
        }
    }
    result.resolve_us = us(2 * passes);
    result.tail_us = us(2 * passes + 1);
    Some(result)
}

/// Live committed resource sizes, independent of process residency and NGX.
/// The D3D12 allocation query also counts tiling and alignment (not just pixels).
pub(super) fn texture_bytes(device: &ID3D12Device, texture: &ID3D12Resource) -> u64 {
    // SAFETY: immutable queries against a live resource created on this device.
    unsafe { device.GetResourceAllocationInfo(0, &[texture.GetDesc()]).SizeInBytes }
}

pub(super) fn log_textures(device: &ID3D12Device, profile: &super::Profile) {
    let Some(t) = &profile.textures else { return };
    let bytes = |resource| texture_bytes(device, resource);
    let resolve_bytes = bytes(&t.resolved.texture);
    let proxy_bytes = bytes(&t.proxy);
    let meter_bytes = t.exposure.iter().map(bytes).sum::<u64>();
    let outputs_bytes = profile.features.iter().take(2).map(|f| bytes(&f.output)).sum::<u64>();
    tracing::info!(
        passes = profile.features.len(),
        outputs = profile.features.len().min(2),
        resolve_bytes, proxy_bytes, meter_bytes, outputs_bytes,
        total_bytes = resolve_bytes + proxy_bytes + meter_bytes + outputs_bytes,
        "DLSS neural rendering: active textures excluding NGX internal memory"
    );
}

struct Queries {
    heap: ID3D12QueryHeap,
    readback: ID3D12Resource,
}

pub(super) struct Timer {
    queries: Arc<Queries>,
    hz: u64,
    frame: u64,
    pending: Option<Report>,
}

struct Report {
    serial: u64,
    stage: &'static str,
    passes: usize, // zero for the separate display grade
    metered: bool,
    receipt: Option<Arc<AtomicBool>>,
}

// State::retiring drops the lease after its own fence. A title list uses
// HostList::hold instead. Reset without submission also drops that lease,
// so require a positive dispatch receipt before mapping an inline sample.
fn take_ready<T>(queries: &mut Arc<T>, pending: &mut Option<Report>) -> Option<Report> {
    pending.as_ref()?;
    Arc::get_mut(queries)?;
    pending.take().filter(|r| r.receipt.as_ref().is_none_or(|sent| sent.load(Acquire)))
}

#[derive(Default)]
pub(super) struct Sample {
    queries: Option<Arc<Queries>>,
    count: usize,
}

impl Timer {
    pub(super) fn new(host: &Host) -> Option<Self> {
        if !tracing::enabled!(tracing::Level::DEBUG) {
            return None;
        }
        let hz = host.graphics_timestamp_frequency()?;
        let desc = D3D12_QUERY_HEAP_DESC {
            Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
            Count: STAMPS as u32,
            NodeMask: 0,
        };
        let mut heap = None;
        // SAFETY: a fixed-size timestamp heap owned by the NR or display session.
        unsafe { host.device.CreateQueryHeap(&desc, &mut heap) }.ok()?;
        Some(Self {
            queries: Arc::new(Queries {
                heap: heap?,
                readback: host.read_back_buffer(
                    crate::hostmem::Pool::ReadBack,
                    (EV_OFFSET + 256) as u64,
                )?,
            }),
            hz,
            frame: 0,
            pending: None,
        })
    }

    pub(super) fn sample(&mut self) -> Sample {
        let due = due(self.frame, tracing::enabled!(tracing::Level::DEBUG));
        self.frame = self.frame.wrapping_add(1);
        if due && self.pending.is_none() && Arc::get_mut(&mut self.queries).is_some() {
            Sample { queries: Some(self.queries.clone()), count: 0 }
        } else {
            Sample::default()
        }
    }

    pub(super) fn submitted_nr(
        &mut self,
        serial: u64,
        job: &Job,
        receipt: Option<&Arc<AtomicBool>>,
    ) {
        if job.sample.count == nr_stamps(job.evaluated_pass) {
            self.pending = Some(Report {
                serial,
                stage: job.processing.stage,
                passes: job.evaluated_pass,
                metered: job.processing.meter(),
                receipt: receipt.cloned(),
            });
        }
    }

    pub(super) fn submitted_grade(&mut self, serial: u64, sample: &Sample) {
        if sample.count == 2 {
            self.pending = Some(Report {
                serial,
                stage: "HDR grade",
                passes: 0,
                metered: false,
                receipt: None,
            });
        }
    }

    pub(super) fn reap(&mut self) {
        let Some(Report { serial, stage, passes, metered, .. }) =
            take_ready(&mut self.queries, &mut self.pending)
        else {
            return;
        };
        let queries = &self.queries;
        let count = if passes == 0 { 2 } else { nr_stamps(passes) };
        let range = D3D12_RANGE {
            Begin: 0,
            End: if metered { EV_OFFSET + 2 } else { count * size_of::<u64>() },
        };
        let mut data = std::ptr::null_mut();
        let mut ticks = [0u64; STAMPS];
        // SAFETY: only the populated prefix and optional FP16 EV have been
        // resolved. Both are in range and the list has retired.
        let exposure_ev = unsafe {
            if queries.readback.Map(0, Some(&range), Some(&mut data)).is_err() || data.is_null() {
                return;
            }
            std::ptr::copy_nonoverlapping(data.cast::<u8>(), ticks.as_mut_ptr().cast(), count * 8);
            let ev = metered.then(|| {
                crate::primitive::half_to_f32(data.cast::<u8>().add(EV_OFFSET).cast::<u16>().read_unaligned())
            });
            queries.readback.Unmap(0, Some(&D3D12_RANGE::default()));
            ev
        };
        let ticks = &ticks[..count];
        if passes == 0 {
            if let Some(gpu_grade_us) = elapsed(ticks, self.hz) {
                tracing::debug!(serial, gpu_grade_us, "HDR grade: GPU timing");
            }
        } else if let Some(t) = costs(ticks, self.hz, passes) {
            let model = &t.model_us[..passes];
            tracing::debug!(
                serial, stage, passes, ?exposure_ev,
                gpu_eval_us = model.iter().sum::<f64>(),
                gpu_pass_us = t.total_us,
                gpu_model_us = ?model,
                gpu_meter_and_encode_us = t.proxy_us,
                gpu_barriers_us = t.barriers_us,
                gpu_resolve_us = t.resolve_us,
                gpu_restore_and_copy_us = t.tail_us,
                "DLSS neural rendering: GPU timing"
            );
        }
    }
}

impl Sample {
    pub(super) fn mark(&mut self, list: &ID3D12GraphicsCommandList) {
        let Some(q) = &self.queries else { return };
        assert!(self.count < STAMPS);
        // SAFETY: this recording has exclusive use of the query indices.
        unsafe { list.EndQuery(&q.heap, D3D12_QUERY_TYPE_TIMESTAMP, self.count as u32) };
        self.count += 1;
    }

    pub(super) fn finish(&mut self, list: &ID3D12GraphicsCommandList, meter: Option<&ID3D12Resource>) {
        self.mark(list);
        let Some(q) = &self.queries else { return };
        // SAFETY: only consecutive EndQuery entries from this list are resolved.
        // The extra copy, if any, uses the single subresource of a 1x1 RGBA16F
        // meter at rest. The borrowed pointers outlive this command list.
        unsafe {
            list.ResolveQueryData(&q.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, self.count as u32, &q.readback, 0);
            let Some(meter) = meter else { return };
            let src = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(meter),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let dst = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&q.readback),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: EV_OFFSET as u64,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: METER_FORMAT, Width: 1, Height: 1, Depth: 1, RowPitch: 256,
                        },
                    },
                },
            };
            list.ResourceBarrier(&[transition(meter, PROXY_REST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
            list.ResourceBarrier(&[transition(meter, D3D12_RESOURCE_STATE_COPY_SOURCE, PROXY_REST)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_debug_measurements_only() {
        assert_eq!(
            (0..1200).filter(|i| due(*i, true)).collect::<Vec<_>>(),
            [0, 300, 600, 900]
        );
        assert!(!(0..1200).any(|i| due(i, false)));
    }

    #[test]
    fn inline_samples_need_retirement_and_submission() {
        let mut queries = Arc::new(());
        let sent = Arc::new(AtomicBool::new(false));
        let report = || Some(Report {
            serial: 8, stage: "After SR", passes: 1, metered: true,
            receipt: Some(sent.clone()),
        });
        let mut pending = report();
        let lease = queries.clone();
        assert!(take_ready(&mut queries, &mut pending).is_none());
        assert!(pending.is_some());
        drop(lease);
        assert!(take_ready(&mut queries, &mut pending).is_none());
        assert!(pending.is_none()); // reset without submission
        pending = report();
        let lease = queries.clone();
        sent.store(true, std::sync::atomic::Ordering::Release);
        assert!(take_ready(&mut queries, &mut pending).is_none());
        drop(lease);
        assert_eq!(take_ready(&mut queries, &mut pending).unwrap().serial, 8);
        assert!(take_ready(&mut queries, &mut pending).is_none());
    }

    #[test]
    fn partition_a_whole_frame_without_counting_a_barrier_as_model_work() {
        for passes in 1..=MAX_PASSES {
            let ticks: Vec<u64> = (0..nr_stamps(passes) as u64).map(|i| i * i).collect();
            let t = costs(&ticks, 1_000_000, passes).unwrap();
            assert_eq!(t.proxy_us, 1.0);
            assert_eq!(t.resolve_us, (4 * passes + 1) as f64);
            assert_eq!(t.tail_us, (4 * passes + 3) as f64);
            assert_eq!(t.barriers_us == 0., passes == 1);
            assert_eq!(t.model_us[0], 3.0);
            assert_eq!(t.model_us[passes - 1], (4 * passes - 1) as f64);
            assert_eq!(t.total_us, t.proxy_us + t.model_us.iter().sum::<f64>()
                + t.barriers_us + t.resolve_us + t.tail_us);
            assert!(costs(&ticks, 1_000_000, passes + 1).is_none());
        }
        assert_eq!(elapsed(&[10, 15], 2_000_000), Some(2.5));
        assert_eq!(elapsed(&[10, 10], 1), None);
        assert_eq!(elapsed(&[2, 1], 1), None);
        assert_eq!(elapsed(&[1, 5], 0), None);
    }
}
