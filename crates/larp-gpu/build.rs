//! Builds the D3D12 Memory Allocator shim and the embedded native HDR pack.

fn native_hdr() {
    // Cross builds retain the external-pack option without requiring a
    // Windows SDK or Python on a non-Windows build host.
    println!("cargo:rustc-check-cfg=cfg(native_hdr_embedded)");
    if !cfg!(windows) || std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=../../scripts/native-hdr");
    println!("cargo:rerun-if-env-changed=DXC");
    println!("cargo:rerun-if-env-changed=PYTHON");
    let status = std::process::Command::new(std::env::var_os("PYTHON").unwrap_or_else(|| "python".into()))
        .args(["-I", "-B", "../../scripts/native-hdr/build.py", "--cargo"])
        .arg(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"))
        .status()
        .expect("native HDR shaders require Python 3.10+ (set PYTHON to python.exe)");
    assert!(status.success(), "native HDR shader build failed ({status})");
    println!("cargo:rustc-cfg=native_hdr_embedded");
}

fn main() {
    native_hdr();
    println!("cargo:rerun-if-changed=d3d12ma");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        // Avoid MSVC 17.10+ constexpr std::mutex ABI break (0xc0000005 in MSVCP140.dll!_Mtx_lock
        // on machines with Visual C++ Redistributable < 14.40).
        .define("_DISABLE_CONSTEXPR_MUTEX_CONSTRUCTOR", None)
        .include("d3d12ma")
        .file("d3d12ma/D3D12MemAlloc.cpp")
        .file("d3d12ma/shim.cpp")
        .warnings(false);
    // The shim catches what its counts throw (`d3d12ma/shim.cpp`); without
    // `/EHsc` MSVC catches it but runs no destructor on the way, so a lock
    // taken by a guard stays taken. GCC and Clang unwind by default.
    // (LarpCity PR #5691.)
    if build.get_compiler().is_like_msvc() {
        build.flag("/EHsc");
    }
    build.compile("larp_d3d12ma");
    // Keep MSVC's SEH in plain C, separate from the C++ shim's /EHsc.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
        && std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64")
    {
        cc::Build::new().file("d3d12ma/seh_guard.c").compile("larp_seh_guard");
    }
    // MinGW needs libuuid.a for D3D12MA's IID_IUnknown (PR #356).
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        println!("cargo:rustc-link-lib=uuid");
    }
}
