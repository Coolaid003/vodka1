//! The display planes of a present, drawn into the window's back buffer.
//!
//! The title hands the display one or two planes with each present
//! (`frame_end`): its back buffer, and, where its video settings ask for a
//! user interface of its own size (its Series S preset does), a second
//! back buffer that its HUD phase draws the whole interface into: start
//! screen, menus, map, HUD (`pass_rphase_hud_postfx_q`; with one plane it
//! draws the interface into a target of its own and lays that over its
//! back buffer itself). Each plane covers the whole screen (the placement
//! it passes is the constant 0, 0, 1, 1) whatever its size, and the
//! console's display lays them over each other.
//!
//! The window's back buffer has the first plane's resolution. Later planes
//! are sampled over the full buffer and blended in the order the title
//! gives them, so a 4K interface scales to a 1080p scene. The interface is
//! premultiplied by its alpha when drawn into its cleared target, so the
//! composition uses blend factors one and one minus source alpha.
//!
//! Not read in the title: the blend its own one-plane path uses for the
//! same picture, and the order under an HDR output mode, where `frame_end`
//! gives the interface first (the layer reports no such mode).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const SOURCE: &str = concat!(include_str!("transfer.hlsl"), r#"
Texture2D<float4> plane : register(t0);
SamplerState stretch : register(s0);
cbuffer Params : register(b0) {
    float paper_white_nits;
    uint flags;
    float reduction;
};
struct Corner {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
};
Corner corner(uint i : SV_VertexID) {
    Corner c;
    c.uv = float2(float(i & 1), float(i >> 1)) * 2.0;
    c.at = float4(c.uv.x * 2.0 - 1.0, 1.0 - c.uv.y * 2.0, 0.0, 1.0);
    return c;
}
float4 correct_scene(Corner c) : SV_Target {
    float4 col = plane.Sample(stretch, c.uv);
    if (reduction > 0.0) {
        bool hdr = (flags & 1u) != 0u;
        bool srgb_view = (flags & 4u) != 0u;
        float3 rgb = hdr ? pq_to_nits(col.rgb) : (srgb_view ? col.rgb : srgb_to_linear(col.rgb));
        // Only neutralise the excess shared by red and green. Limit the
        // blue lift to 30% of its light so saturated yellows stay yellow.
        float lift = reduction * clamp(min(rgb.r, rgb.g) - rgb.b, 0.0, 0.30 * rgb.b);
        // Subtract the added luminance in BT.2020 or BT.709, respectively.
        rgb += lift * (float3(0.0, 0.0, 1.0) - (hdr ? 0.0593 : 0.0722));
        if (lift > 0.0 || srgb_view)
            col.rgb = hdr ? nits_to_pq(rgb) : linear_to_srgb(rgb);
    }
    return col;
}
float4 texel(Corner c) : SV_Target {
    float4 col = plane.Sample(stretch, c.uv);
    // flags & 2: SDR UI plane over HDR10 PQ back buffer (un-premultiply before sRGB->PQ, then re-premultiply)
    if ((flags & 2u) != 0u) {
        float alpha = saturate(col.a);
        float3 straight = col.rgb / max(alpha, 1e-4);
        float3 lin709 = pow(saturate(straight), 2.2);
        float3 lin2020 = float3(
            0.6274039 * lin709.r + 0.3292830 * lin709.g + 0.0433131 * lin709.b,
            0.0690973 * lin709.r + 0.9195404 * lin709.g + 0.0113623 * lin709.b,
            0.0163914 * lin709.r + 0.0880133 * lin709.g + 0.8955953 * lin709.b
        );
        col.rgb = nits_to_pq(lin2020 * paper_white_nits) * alpha;
        col.a = alpha;
    }
    return col;
}
"#);

/// Views of planes, in a heap of ours used as a ring: a view lasts until
/// its list has run, and a present records one for each plane it draws.
const VIEWS: u32 = 64;

/// What the planes are drawn with: the heap of their views, the root
/// signature, and a pipeline for each back buffer format and pass kind
/// (`None`: the host refused).
struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    made: Mutex<Vec<(i32, PassKind, Option<ID3D12PipelineState>)>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| match Pass::new(device) {
        Ok(pass) => Some(pass),
        Err(e) => {
            tracing::warn!(error = %e, "present planes: nothing to draw them with, only the first is shown, if it has the window's size");
            None
        }
    })
    .as_ref()
}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: 3,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        // SAFETY: the description points at the live parameter, range and
        // sampler; the blob's bytes are used before it is dropped; plain
        // heap creation and queries.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            Ok(Pass {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                made: Mutex::default(),
            })
        }
    }

    /// Pipeline for the target format and the layer being drawn.
    fn pipeline(&self, device: &ID3D12Device, format: DXGI_FORMAT, kind: PassKind) -> Option<ID3D12PipelineState> {
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, pipeline)) = made.iter().find(|m| (m.0, m.1) == (format.0, kind)) {
            return pipeline.clone();
        }
        let pipeline = match self.make(device, format, kind) {
            Ok(pipeline) => Some(pipeline),
            Err(e) => {
                tracing::warn!(error = %e, format = format.0, ?kind, "present planes: no pipeline to draw one, it is not shown");
                None
            }
        };
        made.push((format.0, kind, pipeline.clone()));
        pipeline
    }

    fn make(&self, device: &ID3D12Device, format: DXGI_FORMAT, kind: PassKind) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let vs = crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1"))?;
        // The regular scene and UI shaders contain no correction math or branch.
        let entry = if kind == PassKind::Corrected { s!("correct_scene") } else { s!("texel") };
        let ps = crate::host::compile(SOURCE, entry, s!("ps_5_1"))?;
        let blend = kind == PassKind::Overlay;
        let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() };
        let mut blending = D3D12_BLEND_DESC::default();
        blending.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: blend.into(),
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ONE,
            DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
        targets[0] = format;
        // SAFETY: the description points at live data through the call.
        unsafe {
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                VS: code(&vs[..]),
                PS: code(&ps[..]),
                BlendState: blending,
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: targets,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            device.CreateGraphicsPipelineState(&desc)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PassKind {
    Scene,
    Overlay,
    Corrected,
}

impl Layer {
    fn kind(&self) -> PassKind {
        match self {
            Self::Scene => PassKind::Scene,
            Self::Overlay => PassKind::Overlay,
            Self::Corrected(_) => PassKind::Corrected,
        }
    }
}

pub(crate) enum Layer {
    Scene,
    Overlay,
    Corrected(f32),
}

/// The part of the swap-chain buffer whose aspect matches the full-monitor
/// client area. The rest is cleared to black on every present.
pub(crate) fn aspect_viewport_for(buf: [u32; 2], client: [u32; 2]) -> Option<D3D12_VIEWPORT> {
    if buf.contains(&0) || client.contains(&0) {
        return None;
    }
    let buf_ar = buf[0] as f32 / buf[1] as f32;
    let client_ar = client[0] as f32 / client[1] as f32;
    if (client_ar - buf_ar).abs() / buf_ar <= 0.01 {
        return None;
    }
    let (bw, bh) = (buf[0] as f32, buf[1] as f32);
    let (x, y, w, h) = if client_ar < buf_ar {
        let h = bh * (client_ar / buf_ar);
        (0.0, (bh - h) * 0.5, bw, h)
    } else {
        let w = bw * (buf_ar / client_ar);
        ((bw - w) * 0.5, 0.0, w, bh)
    };
    Some(D3D12_VIEWPORT { TopLeftX: x, TopLeftY: y, Width: w, Height: h, MinDepth: 0.0, MaxDepth: 1.0 })
}

/// Where a picture of `picture` pixels sits in a back buffer of `buffer`
/// pixels shown in the monitor's `client` area, in buffer pixels. A buffer
/// of the picture's own size keeps [`aspect_viewport_for`]. Otherwise the
/// buffer is the monitor's client area (see [`buffer_size_for`]): the
/// picture keeps its aspect, is drawn at its own size where it fits and is
/// centred; the rest stays black. `None` when the picture's aspect matches
/// the client area: the whole buffer.
pub(crate) fn picture_viewport_for(picture: [u32; 2], buffer: [u32; 2], client: [u32; 2]) -> Option<D3D12_VIEWPORT> {
    if picture == buffer {
        return aspect_viewport_for(buffer, client);
    }
    if picture.contains(&0) || buffer.contains(&0) || client.contains(&0) {
        return None;
    }
    let (pw, ph) = (picture[0] as f32, picture[1] as f32);
    let (bw, bh) = (buffer[0] as f32, buffer[1] as f32);
    let picture_ar = pw / ph;
    let client_ar = client[0] as f32 / client[1] as f32;
    if (client_ar - picture_ar).abs() / picture_ar <= 0.01 {
        return None;
    }
    let scale = (bw / pw).min(bh / ph);
    let (w, h) = (pw * scale, ph * scale);
    Some(D3D12_VIEWPORT {
        TopLeftX: (bw - w) * 0.5,
        TopLeftY: (bh - h) * 0.5,
        Width: w,
        Height: h,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    })
}

/// [`picture_viewport_for`] with the client area the shown window has now.
pub(crate) fn picture_viewport(picture: [u32; 2], buffer: [u32; 2]) -> Option<D3D12_VIEWPORT> {
    crate::host::shown_client_size().and_then(|client| picture_viewport_for(picture, buffer, client))
}

/// The picture's rectangle in a back buffer of `buffer` pixels as whole pixels, position and size.
pub(crate) fn picture_area(viewport: Option<D3D12_VIEWPORT>, buffer: [u32; 2]) -> ([u32; 2], [u32; 2]) {
    let Some(vp) = viewport else { return ([0, 0], buffer) };
    let base = [vp.TopLeftX.round() as u32, vp.TopLeftY.round() as u32];
    let size = [vp.Width.round() as u32, vp.Height.round() as u32];
    (base, [size[0].min(buffer[0].saturating_sub(base[0])), size[1].min(buffer[1].saturating_sub(base[1]))])
}

/// The back buffer's size for a `picture`: the monitor's client area when
/// it differs in aspect from the picture (full-monitor letterbox, where the
/// DXGI stretch would otherwise scale the buffer), else the picture's size.
pub(crate) fn buffer_size_for(picture: [u32; 2], client: Option<[u32; 2]>) -> [u32; 2] {
    client.filter(|client| aspect_viewport_for(picture, *client).is_some()).unwrap_or(picture)
}

/// The size of a texture or swap-chain buffer.
fn resource_size(resource: &ID3D12Resource) -> [u32; 2] {
    // SAFETY: a live resource.
    let desc = unsafe { resource.GetDesc() };
    [desc.Width as u32, desc.Height]
}

/// Maps a point of the monitor's `client` area to the picture's UV. `picture`
/// is the title's picture size and `buffer` the back buffer's size.
pub(crate) fn client_to_picture_uv(point: [f32; 2], client: [u32; 2], picture: [u32; 2], buffer: [u32; 2]) -> [f32; 2] {
    let Some(vp) = picture_viewport_for(picture, buffer, client) else {
        return [
            (point[0] / client[0].max(1) as f32).clamp(0.0, 1.0),
            (point[1] / client[1].max(1) as f32).clamp(0.0, 1.0),
        ];
    };
    let scale_x = client[0] as f32 / buffer[0] as f32;
    let scale_y = client[1] as f32 / buffer[1] as f32;
    let left = vp.TopLeftX * scale_x;
    let top = vp.TopLeftY * scale_y;
    let width = vp.Width * scale_x;
    let height = vp.Height * scale_y;
    [((point[0] - left) / width).clamp(0.0, 1.0), ((point[1] - top) / height).clamp(0.0, 1.0)]
}

/// Records into `list`, a list of the layer's own, the draw of `plane`
/// over the picture's rectangle of `back` (all of `back` when the picture
/// fills it): `back` a render target of its own size and `format`, `size`
/// the picture's size, `plane` readable by pixel shaders and viewed as
/// `viewed`; blended over what `back` holds (`blend`) or in place of it.
/// The draw sets the list's descriptor heap, root signature, pipeline,
/// target, viewport, scissor and topology and puts none of them back.
/// False if nothing was drawn.
pub(crate) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    size: [u32; 2],
    format: DXGI_FORMAT,
    plane: &ID3D12Resource,
    viewed: DXGI_FORMAT,
    layer: Layer,
) -> bool {
    let buffer = resource_size(back);
    record_to_viewport(
        host,
        list,
        host.rtv(0, Some(back), None),
        buffer,
        format,
        plane,
        viewed,
        layer,
        picture_viewport(size, buffer),
    )
}

/// [`record`] with the draw's target and viewport given: `size` is the
/// target's size (the scissor), `viewport` the rectangle drawn into, `None`
/// for all of it. A draw over a viewport clears the target first (unless
/// blended), so the bars stay black.
#[allow(clippy::too_many_arguments)]
fn record_to_viewport(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    target: D3D12_CPU_DESCRIPTOR_HANDLE,
    size: [u32; 2],
    format: DXGI_FORMAT,
    plane: &ID3D12Resource,
    viewed: DXGI_FORMAT,
    layer: Layer,
    viewport: Option<D3D12_VIEWPORT>,
) -> bool {
    let Some(pass) = pass(&host.device) else { return false };
    let Some(pipeline) = pass.pipeline(&host.device, format, layer.kind()) else { return false };
    draw(
        pass,
        &host.device,
        list,
        &pipeline,
        target,
        size,
        plane,
        viewed,
        layer,
        crate::hdr::hdr_active(),
        viewport,
    );
    true
}

fn draw(
    pass: &Pass,
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    pipeline: &ID3D12PipelineState,
    target: D3D12_CPU_DESCRIPTOR_HANDLE,
    size: [u32; 2],
    plane: &ID3D12Resource,
    viewed: DXGI_FORMAT,
    layer: Layer,
    hdr: bool,
    viewport: Option<D3D12_VIEWPORT>,
) {
    let slot = pass.next.fetch_add(1, Ordering::Relaxed) % VIEWS;
    let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: viewed,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let cpu = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + (slot * pass.step) as usize };
    let gpu = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) };
    // SAFETY: an open list; a slot of our heap; live resources and objects
    // (the pass's own live as long as the process).
    unsafe {
        device.CreateShaderResourceView(plane, Some(&view), cpu);
        crate::shows::wrote(cpu, Some(plane), "as a pass's view of a plane");
        list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        list.SetGraphicsRootSignature(&pass.root);
        list.SetPipelineState(pipeline);
        list.SetGraphicsRootDescriptorTable(0, gpu);
        let blend = matches!(layer, Layer::Overlay);
        let mut flags: u32 = if hdr && blend {
            2
        } else if hdr {
            1
        } else {
            0
        };
        let reduction = if let Layer::Corrected(strength) = layer {
            if matches!(
                viewed,
                DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
            ) {
                flags |= 4;
            }
            strength
        } else {
            0.0
        };
        let constants = [
            crate::hdr::paper_white().to_bits(),
            flags,
            reduction.to_bits(),
        ];
        list.SetGraphicsRoot32BitConstants(1, constants.len() as u32, constants.as_ptr().cast(), 0);
        list.OMSetRenderTargets(1, Some(&target), false, None);
        let should_clear = viewport.is_some();
        let viewport = viewport.unwrap_or(D3D12_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: size[0] as f32,
            Height: size[1] as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        });
        if !matches!(layer, Layer::Overlay) && should_clear {
            list.ClearRenderTargetView(target, &[0.0, 0.0, 0.0, 1.0], None);
        }
        list.RSSetViewports(&[viewport]);
        list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: size[0] as i32, bottom: size[1] as i32 }]);
        list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
        list.DrawInstanced(3, 1, 0, 0);
    }
}

#[cfg(all(test, windows))]
#[test]
fn color_filter_and_overlay_shader_compiles() {
    use windows::core::s;
    crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1")).unwrap();
    crate::host::compile(SOURCE, s!("texel"), s!("ps_5_1")).unwrap();
    crate::host::compile(SOURCE, s!("correct_scene"), s!("ps_5_1")).unwrap();
}

#[cfg(all(test, windows))]
mod tests;
#[cfg(test)]
mod aspect_tests {
    use super::{aspect_viewport_for, buffer_size_for, client_to_picture_uv, picture_area, picture_viewport_for};

    #[test]
    fn picture_area_is_the_drawn_rectangle_and_stays_in_the_buffer() {
        let area = |picture, buffer| picture_area(picture_viewport_for(picture, buffer, buffer), buffer);
        assert_eq!(area([2560, 1440], [3440, 1440]), ([440, 0], [2560, 1440]));
        assert_eq!(area([1920, 1200], [2560, 1440]), ([128, 0], [2304, 1440]));
        assert_eq!(area([2560, 1440], [2560, 1440]), ([0, 0], [2560, 1440]));
        for width in 1000..1100 {
            let (base, size) = area([width, 700], [1921, 1081]);
            assert!(base[0] + size[0] <= 1921 && base[1] + size[1] <= 1081);
        }
    }

    #[test]
    fn full_monitor_buffer_is_the_monitor_when_the_picture_aspect_differs() {
        let monitor = [3440, 1440];
        assert_eq!(buffer_size_for([2560, 1440], Some(monitor)), monitor);
        assert_eq!(buffer_size_for([3440, 1440], Some(monitor)), [3440, 1440]);
        assert_eq!(buffer_size_for([2560, 1440], None), [2560, 1440]);
        assert_eq!(buffer_size_for([2560, 1440], Some([2560, 1440])), [2560, 1440]);
    }

    #[test]
    fn picture_is_drawn_at_its_size_and_centred_in_a_monitor_buffer() {
        assert!(picture_viewport_for([3440, 1440], [3440, 1440], [3440, 1440]).is_none());
        let vp = picture_viewport_for([2560, 1440], [3440, 1440], [3440, 1440]).unwrap();
        assert_eq!((vp.TopLeftX, vp.TopLeftY), (440.0, 0.0));
        assert_eq!((vp.Width, vp.Height), (2560.0, 1440.0));
        // A picture of another aspect in the same monitor is still centred.
        let pillar = picture_viewport_for([1280, 720], [3440, 1440], [3440, 1440]).unwrap();
        assert_eq!((pillar.Width, pillar.Height), (2560.0, 1440.0));
        assert_eq!(pillar.TopLeftX, 440.0);
    }

    #[test]
    fn aspect_viewport_matches_the_monitor_and_ignores_one_percent_differences() {
        assert!(aspect_viewport_for([2560, 1440], [2560, 1440]).is_none());
        assert!(aspect_viewport_for([2560, 1440], [2560, 1450]).is_none());
        assert!(aspect_viewport_for([100, 100], [101, 100]).is_none());
        let pillar = aspect_viewport_for([2560, 1600], [2560, 1440]).unwrap();
        assert_eq!((pillar.TopLeftX, pillar.TopLeftY), (128.0, 0.0));
        assert_eq!((pillar.Width, pillar.Height), (2304.0, 1600.0));
        let letterbox = aspect_viewport_for([2560, 1440], [2560, 1600]).unwrap();
        assert_eq!((letterbox.TopLeftX, letterbox.TopLeftY), (0.0, 72.0));
        assert_eq!((letterbox.Width, letterbox.Height), (2560.0, 1296.0));
    }

    #[test]
    fn client_mouse_points_map_through_the_picture_and_clamp_in_bars() {
        let buffer = [2560, 1600];
        let client = [2560, 1440];
        assert_eq!(client_to_picture_uv([128.0, 0.0], client, buffer, buffer), [0.0, 0.0]);
        assert_eq!(client_to_picture_uv([2432.0, 1440.0], client, buffer, buffer), [1.0, 1.0]);
        assert_eq!(client_to_picture_uv([0.0, 720.0], client, buffer, buffer), [0.0, 0.5]);
        assert_eq!(client_to_picture_uv([2560.0, 720.0], client, buffer, buffer), [1.0, 0.5]);
    }

    #[test]
    fn monitor_buffer_mouse_points_map_to_the_centred_picture() {
        let client = [3440, 1440];
        let picture = [2560, 1440];
        // The picture covers x 440..3000 of the monitor.
        assert_eq!(client_to_picture_uv([440.0, 720.0], client, picture, client), [0.0, 0.5]);
        assert_eq!(client_to_picture_uv([1720.0, 720.0], client, picture, client), [0.5, 0.5]);
        assert_eq!(client_to_picture_uv([3000.0, 0.0], client, picture, client), [1.0, 0.0]);
        // Bars clamp to the picture's edges.
        assert_eq!(client_to_picture_uv([100.0, 720.0], client, picture, client), [0.0, 0.5]);
        assert_eq!(client_to_picture_uv([3400.0, 720.0], client, picture, client), [1.0, 0.5]);
    }
}
