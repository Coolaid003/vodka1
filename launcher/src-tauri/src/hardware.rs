use serde::Serialize;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub gpu: Option<String>,
    pub vendor_id: Option<u32>,
    vram_bytes: Option<usize>,
    logical_cores: usize,
    pub os: String,
    pub arch: String,
}

#[cfg(windows)]
pub fn detect() -> Hardware {
    use windows::{
        Wdk::System::SystemServices::RtlGetVersion,
        Win32::{
            Graphics::Dxgi::{
                CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
                DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory6,
            },
            System::SystemInformation::OSVERSIONINFOW,
        },
        core::Interface,
    };

    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    let adapter = unsafe {
        CreateDXGIFactory1::<IDXGIFactory1>()
            .ok()
            .and_then(|factory| {
                let preferred = factory.cast::<IDXGIFactory6>().ok();
                (0..)
                    .map_while(|index| {
                        preferred
                            .as_ref()
                            .map_or_else(
                                || factory.EnumAdapters1(index),
                                |factory| {
                                    factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                                        index,
                                        DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                                    )
                                },
                            )
                            .ok()
                    })
                    .filter_map(|adapter| adapter.GetDesc1().ok())
                    .find(|desc| desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0
                        && (desc.DedicatedVideoMemory > 0 || matches!(desc.VendorId, 0x10de | 0x1002 | 0x8086)))
            })
    };
    let os = if unsafe { RtlGetVersion(&mut version) }.is_ok() {
        let name = if version.dwBuildNumber >= 22000 {
            "Windows 11"
        } else {
            "Windows"
        };
        format!(
            "{name} · {}.{}.{}",
            version.dwMajorVersion, version.dwMinorVersion, version.dwBuildNumber
        )
    } else {
        "Windows".into()
    };
    Hardware {
        gpu: adapter.as_ref().map(|desc| {
            String::from_utf16_lossy(&desc.Description)
                .trim_end_matches('\0')
                .to_owned()
        }),
        vendor_id: adapter.as_ref().map(|desc| desc.VendorId),
        vram_bytes: adapter.map(|desc| desc.DedicatedVideoMemory),
        logical_cores: std::thread::available_parallelism().map_or(1, usize::from),
        os,
        arch: std::env::consts::ARCH.to_owned(),
    }
}

#[cfg(not(windows))]
pub fn detect() -> Hardware {
    let os = std::env::consts::OS.to_owned();
    let arch = std::env::consts::ARCH.to_owned();
    let logical_cores = std::thread::available_parallelism().map_or(1, usize::from);

    // Prefer fastfetch (rich JSON), fall back to /sys/class/drm scanning.
    let (gpu, vendor_id, vram_bytes) = fastfetch_gpu().unwrap_or_else(|| sysfs_gpu());

    Hardware {
        gpu,
        vendor_id,
        vram_bytes,
        logical_cores,
        os,
        arch,
    }
}

/// Query `fastfetch -j` for GPU info. Returns Ok when fastfetch succeeded.
#[cfg(not(windows))]
fn fastfetch_gpu() -> Option<(Option<String>, Option<u32>, Option<usize>)> {
    let output = std::process::Command::new("fastfetch")
        .args(["-j", "-l", "none"])
        .stdout(std::process::Stdio::piped())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let entries: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).ok()?;
    let gpus = entries
        .iter()
        .find(|e| e["type"] == "GPU")?["result"]
        .as_array()?;
    if gpus.is_empty() {
        return None;
    }
    // Prefer the first discrete GPU, fall back to the first GPU.
    let gpu = gpus.iter().find(|g| g["type"] == "Discrete")
        .or_else(|| gpus.first())?;

    let name = gpu["name"].as_str().map(|s| s.to_owned());
    let vendor = match gpu["vendor"].as_str() {
        Some("NVIDIA") => Some(0x10de),
        Some("AMD") => Some(0x1002),
        Some("Intel") => Some(0x8086),
        _ => None,
    };
    let vram = gpu["memory"]["dedicated"]["total"]
        .as_u64()
        .map(|v| v as usize);
    Some((name, vendor, vram))
}

/// Scan `/sys/class/drm/card*/device/` for GPU vendor and name.
/// No external dependencies — works on any Linux with sysfs.
#[cfg(not(windows))]
fn sysfs_gpu() -> (Option<String>, Option<u32>, Option<usize>) {
    let cards = match std::fs::read_dir("/sys/class/drm") {
        Ok(rd) => rd,
        Err(_) => return (None, None, None),
    };

    let mut best: Option<(String, u32, Option<usize>)> = None;

    for entry in cards.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        // Skip virtual/display-only cards (card0 is usually iGPU, card1+ is dGPU)
        let is_card = name.starts_with("card") && !name.starts_with("card-");
        if !is_card {
            continue;
        }
        let vendor_path = format!("/sys/class/drm/{name}/device/vendor");
        let vendor_str = match std::fs::read_to_string(&vendor_path) {
            Ok(s) => s.trim().to_owned(),
            Err(_) => continue,
        };
        // Format: "0x10de" (NVIDIA), "0x1002" (AMD), "0x8086" (Intel)
        let vendor_id = match u32::from_str_radix(vendor_str.trim_start_matches("0x"), 16) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let label = std::fs::read_to_string(format!("/sys/class/drm/{name}/device/label"))
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let vram = std::fs::read_to_string(format!("/sys/class/drm/{name}/device/mem_info_vram_total"))
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok());

        // Prefer discrete GPUs: NVIDIA > AMD > Intel, highest VRAM wins.
        let score = match vendor_id {
            0x10de => 3,
            0x1002 => 2,
            _ => 1,
        };
        let cur_score = match best {
            Some((_, v, _)) => match v {
                0x10de => 3,
                0x1002 => 2,
                _ => 1,
            },
            None => 0,
        };
        if score > cur_score
            || (score == cur_score
                && best.as_ref().and_then(|(_, _, v)| *v).unwrap_or(0) < vram.unwrap_or(0))
        {
            let name = label.unwrap_or_else(|| format!("GPU (0x{vendor_id:04x})"));
            best = Some((name, vendor_id, vram));
        }
    }

    match best {
        Some((name, vendor, vram)) => (Some(name), Some(vendor), vram),
        None => (None, None, None),
    }
}
