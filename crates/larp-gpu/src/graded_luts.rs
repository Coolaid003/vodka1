//! Graded consumes a previous completed Composite's private 3D textures.
//! No wait for this frame, host readback or descriptor reuse across heaps.
use crate::{
    descriptor::View,
    host::{HostList, transition},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering::Relaxed},
};
use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R16G16B16A16_FLOAT};

type Cubes = [Option<ID3D12Resource>; 4];
static LATEST: Mutex<Option<Arc<Snapshot>>> = Mutex::new(None);
static SPARE: Mutex<Vec<Cubes>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Snapshot {
    pub cubes: Cubes,
    pub blend: [f32; 2],
    pub words: [u32; 8],
    frame: u64,
    hdr: bool,
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        if let Ok(mut pool) = SPARE.try_lock() {
            if pool.len() < 2 {
                pool.push(std::mem::take(&mut self.cubes));
            }
        }
        LIVE.fetch_sub(1, Relaxed);
    }
}

pub(crate) struct Pending(Arc<Snapshot>);
impl Pending {
    // Only called from read_backs after completion. A reset of an unsubmitted
    // list drops the pending snapshot without publishing it.
    pub(crate) fn land(self) {
        if let Ok(mut latest) = LATEST.try_lock() {
            if latest.as_ref().is_none_or(|old| old.frame < self.0.frame) {
                if latest.is_none() {
                    tracing::info!(frame=self.0.frame, hdr=self.0.hdr, blend=?self.0.blend,
                        "Graded: first completed Composite LUT snapshot");
                }
                *latest = Some(self.0);
            }
        }
    }
}

pub(crate) fn latest() -> Option<Arc<Snapshot>> {
    let current = LATEST.try_lock().ok()?.clone()?;
    (current.hdr == crate::hdr::hdr_active()
        && crate::queue::presented().saturating_sub(current.frame) <= 30)
        .then_some(current)
}

pub(crate) fn due() -> bool {
    crate::queue::presented() >= NEXT.load(Relaxed)
}

fn source(addr: u64, n: u64) -> Option<ID3D12Resource> {
    let view = crate::descriptor::view(addr)?;
    let View::Shader(r, desc) = crate::descriptor::host::placed_texture(&view).unwrap_or(view)
    else {
        return None;
    };
    if desc.is_some_and(|d| {
        d[1] != D3D12_SRV_DIMENSION_TEXTURE3D.0 as u32 || d[4] != 0 || !matches!(d[0], 0 | 10)
    }) {
        return None;
    }
    let held = crate::resource::held_texture(r)?;
    if crate::resource::alias_of(held.get()).is_some() {
        return None;
    }
    let copy = crate::resource::host_copy_made(held.get())?;
    // SAFETY: the host copy holds a live resource.
    let d = unsafe { copy.texture.GetDesc() };
    (d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D
        && d.Width == n
        && d.Height as u64 == n
        && d.DepthOrArraySize as u64 == n
        && d.Format == DXGI_FORMAT_R16G16B16A16_FLOAT
        && d.MipLevels == 1
        && d.SampleDesc.Count == 1)
        .then(|| copy.texture.clone())
}

fn target(src: &ID3D12Resource) -> Option<ID3D12Resource> {
    let host = crate::host::host()?;
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: new independent default heap texture with exactly the source dimensions.
    unsafe {
        let mut d = src.GetDesc();
        d.Alignment = 0;
        d.Layout = D3D12_TEXTURE_LAYOUT_UNKNOWN;
        d.Flags = D3D12_RESOURCE_FLAG_NONE;
        host.device
            .CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &d,
                D3D12_RESOURCE_STATE_GENERIC_READ,
                None,
                &mut made,
            )
            .ok()?;
    }
    made.inspect(|t| crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, t))
}

pub(crate) fn record(list: &HostList, table: u64, words: [u32; 8], hints: &[u32]) {
    let frame = crate::queue::presented();
    if NEXT
        .fetch_update(Relaxed, Relaxed, |next| {
            (frame >= next).then_some(frame + 2)
        })
        .is_err()
    {
        return;
    }
    if LIVE
        .fetch_update(Relaxed, Relaxed, |n| (n < 6).then_some(n + 1))
        .is_err()
    {
        return;
    }
    let mut snapshot = Snapshot {
        frame,
        hdr: crate::hdr::hdr_active(),
        words,
        blend: [0.; 2],
        cubes: SPARE
            .try_lock()
            .ok()
            .and_then(|mut p| p.pop())
            .unwrap_or_default(),
    };
    // Only the common unmasked full-bias first blend has a known weight.
    let extra = hints.first() == Some(&1) && hints.get(8) == Some(&1f32.to_bits());
    let src = [
        table.checked_add(0x240).and_then(|addr| source(addr, 33)),
        table.checked_add(0x3e0).and_then(|addr| source(addr, 64)),
        extra.then(|| source(table.checked_add(0x300)?, 33)).flatten(),
        // The second extra weight is unknown and stays zero. Do not let
        // an unused binding affect the history key or incur a GPU copy.
        None,
    ];
    for (i, (slot, input)) in snapshot.cubes.iter_mut().zip(&src).enumerate() {
        if let Some(input) = input {
            if slot.is_none() {
                *slot = target(input);
            }
        } else {
            *slot = None;
        }
        if i < 2 && slot.is_none() {
            return;
        }
    }
    if snapshot.cubes[2].is_some() {
        snapshot.blend[0] = 1.;
    }
    let retained = Arc::new(snapshot);
    list.hold(Box::new(retained.clone()));
    for (slot, input) in retained.cubes.iter().zip(&src) {
        let (Some(dst), Some(input)) = (slot, input) else {
            continue;
        };
        list.keep(input);
        let read = D3D12_RESOURCE_STATE_GENERIC_READ;
        let write = D3D12_RESOURCE_STATE_COPY_DEST;
        // SAFETY: Composite SRVs use GENERIC_READ including COPY_SOURCE.
        // Destinations are private, fixed-size, retained through retirement.
        unsafe {
            list.list.ResourceBarrier(&[transition(dst, read, write)]);
            list.list.CopyResource(dst, input);
            list.list.ResourceBarrier(&[transition(dst, write, read)]);
        }
    }
    list.queue_graded(Pending(retained));
}
