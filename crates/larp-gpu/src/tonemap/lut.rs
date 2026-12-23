//! One AgX HDR reference cube per device. Each shader-visible view heap
//! reserves its own immutable descriptor after the upload succeeds.
use crate::host::{Host, transition};
use crate::hostmem::Pool;
use anyhow::{Context, Result, ensure};
use std::sync::OnceLock;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R16G16B16A16_UNORM, DXGI_SAMPLE_DESC};

const EDGE: u32 = 57;
const ROW: u32 = (EDGE * 8).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
const BYTES: usize = (ROW * EDGE * EDGE) as usize;

// Red changes fastest. DXGI exposes RGBA16, with a 256-byte pitch alignment.
// Zero padding also makes the upload deterministic. Readback padding is undefined.
fn texels() -> Vec<u8> {
    const CUBE: &[u8; 57 * 57 * 57 * 6] =
        include_bytes!("../../../../scripts/native-hdr/vendor/agx/AgX_Rec2100-HLG_p3_lim.rgb16");
    let mut bytes = vec![0; BYTES];
    for (row, rgb) in bytes
        .chunks_exact_mut(ROW as usize)
        .zip(CUBE.chunks_exact(EDGE as usize * 6))
    {
        for (pixel, triple) in row.chunks_exact_mut(8).zip(rgb.chunks_exact(6)) {
            pixel[..6].copy_from_slice(triple);
        }
    }
    bytes
}

static TEXTURE: OnceLock<ID3D12Resource> = OnceLock::new();
static FIRST_SRV: OnceLock<u32> = OnceLock::new();

pub(crate) fn neural_cube() -> Option<&'static ID3D12Resource> {
    TEXTURE.get()
}

pub(super) fn available() -> bool {
    TEXTURE.get().is_some()
}

pub(crate) fn prewarm(host: &Host) {
    if !super::loaded_for_session() {
        return;
    }
    let bytes = texels();
    match upload(host, &bytes) {
        Ok(texture) => {
            let _ = TEXTURE.set(texture);
            tracing::info!(bytes = bytes.len(), "Native HDR: AgX LUT uploaded");
        }
        Err(error) => tracing::warn!(%error, "Native HDR: AgX LUT unavailable"),
    }
}

fn index(base: u32, dynamic: u32) -> Option<u32> {
    // Sampler heaps have no dynamic slots. Never truncate to the 21-bit
    // index carried by Composite, even on adapters with larger heaps.
    let slot = base.checked_add(dynamic.checked_sub(1)?)?;
    (slot < (1 << 21)).then_some(slot)
}

pub(crate) fn view(base: u32, dynamic: u32) -> Option<(u32, &'static ID3D12Resource)> {
    Some((index(base, dynamic)?, TEXTURE.get()?))
}

pub(crate) fn published(slot: u32) {
    FIRST_SRV.get_or_init(|| {
        tracing::info!(slot, "Native HDR: LUT 3D SRV ready");
        slot
    });
}

/// UI availability only. Draws use the index in their own HostHeap.
pub(super) fn slot() -> Option<u32> {
    FIRST_SRV.get().copied()
}

fn location(resource: &ID3D12Resource, buffer: bool) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: borrowed COM pointer. Both resources live through execution.
        pResource: unsafe { std::mem::transmute_copy(resource) },
        Type: if buffer {
            D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT
        } else {
            D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX
        },
        Anonymous: if buffer {
            D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: DXGI_FORMAT_R16G16B16A16_UNORM,
                        Width: EDGE,
                        Height: EDGE,
                        Depth: EDGE,
                        RowPitch: ROW,
                    },
                },
            }
        } else {
            D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: 0,
            }
        },
    }
}

fn upload(host: &Host, bytes: &[u8]) -> Result<ID3D12Resource> {
    ensure!(bytes.len() == BYTES, "invalid AgX LUT footprint");
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D,
        Width: u64::from(EDGE),
        Height: EDGE,
        DepthOrArraySize: EDGE as u16,
        MipLevels: 1,
        Format: DXGI_FORMAT_R16G16B16A16_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    };
    let mut texture: Option<ID3D12Resource> = None;
    let copy = D3D12_RESOURCE_STATE_COPY_DEST;
    // SAFETY: the single-mip texture matches the validated upload footprint.
    unsafe {
        host.device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            copy,
            None,
            &mut texture,
        )?;
    }
    let texture = texture.context("no 3D texture")?;
    crate::hostmem::committed(Pool::Textures, &heap, &texture);
    let (src, mapped) = host
        .upload_buffer(Pool::Upload, bytes.len() as u64)
        .context("no upload buffer")?;
    let list = host.new_list()?;
    list.note_gpu_work();
    // SAFETY: padded 512-byte rows already meet D3D12 alignment. The entire
    // 3D volume is one subresource. Host::execute waits before we drop src.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped, bytes.len());
        src.Unmap(0, None);
        list.list.CopyTextureRegion(
            &location(&texture, false),
            0,
            0,
            0,
            &location(&src, true),
            None,
        );
        list.list.ResourceBarrier(&[transition(
            &texture,
            copy,
            D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
        )]);
    }
    list.close();
    host.execute(&[&list]);
    list.release();
    Ok(texture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_preserves_rgb_and_pads_rows() {
        let rgb = include_bytes!(
            "../../../../scripts/native-hdr/vendor/agx/AgX_Rec2100-HLG_p3_lim.rgb16"
        );
        let bytes = texels();
        assert_eq!(ROW, 512);
        assert_eq!(bytes.len(), 512 * 57 * 57);
        for (src, row) in rgb.chunks_exact(57 * 6).zip(bytes.chunks_exact(512)) {
            for (triple, pixel) in src.chunks_exact(6).zip(row.chunks_exact(8)) {
                assert_eq!(triple, &pixel[..6]);
            }
            assert!(row[57 * 8..].iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn lut_heap_bounds() {
        assert_eq!(index(606_783, 131_072), Some(737_854));
        assert_eq!(index(2048, 0), None);
        assert_eq!(index(1_703_935, 131_072), Some(1_835_006));
        assert_eq!(index((1 << 21) - 2, 3), None);
        assert_eq!(index(u32::MAX, 131_072), None);
    }

    #[test]
    #[ignore = "uses local D3D12 without a window or game"]
    fn agx_roundtrip() -> Result<()> {
        let bytes = texels();
        let host = crate::host::host().context("no D3D12 device")?;
        let tex = upload(host, &bytes)?;
        let out = host
            .read_back_buffer(Pool::ReadBack, bytes.len() as u64)
            .context("no readback")?;
        let list = host.new_list()?;
        list.note_gpu_work();
        // SAFETY: the texture is idle after the upload and the matching
        // footprint fills the readback buffer. All objects survive execution.
        unsafe {
            list.list.ResourceBarrier(&[transition(
                &tex,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
            list.list.CopyTextureRegion(
                &location(&out, true),
                0,
                0,
                0,
                &location(&tex, false),
                None,
            );
        }
        list.close();
        host.execute(&[&list]);
        list.release();
        // SAFETY: the synchronous copy finished and fills the entire readback buffer.
        unsafe {
            let mut ptr = std::ptr::null_mut();
            out.Map(0, None, Some(&mut ptr))?;
            let read = std::slice::from_raw_parts(ptr.cast::<u8>(), bytes.len());
            let matches = read
                .chunks_exact(ROW as usize)
                .zip(bytes.chunks_exact(ROW as usize))
                .all(|(a, b)| a[..EDGE as usize * 8] == b[..EDGE as usize * 8]);
            out.Unmap(0, None);
            assert!(matches);
        }
        Ok(())
    }
}
