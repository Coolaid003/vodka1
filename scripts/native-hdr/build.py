"""Build the 14 native HDR pixel shaders offline from pinned HDR-LARP inputs."""
# SPDX-License-Identifier: GPL-3.0-or-later
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import struct
import subprocess
import tempfile

# sov87/hdr-larp v1.3.0 (GPL-3.0-or-later), test35 and helpers:
# RenoDX (MIT), Copyright (c) 2026 Carlos Lopez. See THIRD_PARTY_NOTICES.txt.
REVISION = "587eceb27d4555a4dbd755d2cdf35b19f595cb35"
PINS = {
    "886e627be0526323_renodx.pixel.hlsl": "d3acb767959e9bb4f5b65d58ce598ad98302a97c6536dbe42cbdcfcc3f4cfe72",
    "6c948c6e56430fb7_renodx.pixel.hlsl": "ebdd2130e4ee1b82980c0a3dbb09a808fd36f296b7a0d13d940ed9313dae1ef9",
    "7c649c422f6208e4_renodx_dm.pixel.hlsl": "d23ea5a3b7a5e2522ff7e3961db644efdf48c73ca2ec439d11c1484fb6f1e44e",
    "7c649c422f6208e4_renodx_mlut_dm.pixel.hlsl": "a020fa1ad1d23b6bdf9f2c918157efb299d6886f399e6631612bc977b422c603",
    "7c649c422f6208e4_renodx_mlut_nmb.pixel.hlsl": "b359a35ffdc095defd7c3bbf5750cf05682343a4368fb992748ffd2784fc114e",
    "7c649c422f6208e4_renodx_mlut_nmbdm.pixel.hlsl": "3f168332f1ddd112101be4d30555ea900f674966aace182e448e9a7b70d03acc",
    "7c649c422f6208e4_renodx_mlut.pixel.hlsl": "8c08c8d75c4e72481a7c5c06fba8a4e1773461465c512b20f7d4515d37d4f07d",
    "7c649c422f6208e4_renodx_nmb.pixel.hlsl": "22892710a88df12aaa412e1af320323248a2e2e3d9055b32a00286df280c8680",
    "7c649c422f6208e4_renodx_nmbdm.pixel.hlsl": "f5aa98a3185a27ef4982600621d2a4e661d38cdd0ddf82d001663b5fe0cc564d",
    "7c649c422f6208e4_renodx_noise_dm.pixel.hlsl": "bbcf91819be8c20bc6f6c9c55d09b6a044b051b384426e7b3a262b0ae5c07a82",
    "7c649c422f6208e4_renodx_noise_nmb.pixel.hlsl": "f9fa9ae12f2fbd82af3a33d131265caaf4c22c1588f6a8edea205a991319aa52",
    "7c649c422f6208e4_renodx_noise_nmbdm.pixel.hlsl": "3799cd90596b8ea4bfebb56da71dcc972e2923d5728db3d132a7b3dedfdb2776",
    "7c649c422f6208e4_renodx_noise.pixel.hlsl": "9dc3a5552b86a670be6449fe0701225547f9e465bf55cc100ae5cffcbcac84d7",
    "7c649c422f6208e4_renodx_plain.pixel.hlsl": "f0503c5ab90d455e686a5d9775572e4dc3a1badd8f218a52a016780f84090c8f",
    "math.hlsl": "fb4c282c2baf8bf75c5de895c1a6fb7f5798b978cb537cc5032a7a764680e673",
    "test35.hlsl": "e9ddfb600d06bea5f3913b35c8fa1d6a94a16607e4823b1b820bc41483b3ac34",
    "color/gamut.hlsl": "4030044bf73e6e46cc927248f7e5b76e3f3d92336318b72adb5ed2875bc204ae",
    "color/macleod_boynton.hlsl": "c1b89facaa91ff6662746b0a12f1403f961ce116ee94279604a27e35a61c49e0",
    "color/rgb.hlsl": "babbb614ede608d8250f15b1444e4e617a46fe7d048d7711f7a406f51e29d83c",
    "math/constants.hlsl": "96ff24c68515fcda1e95c203f7b9be06ec8057179bb145a4d0f03c7619820fe2",
    "math/cross.hlsl": "b81755c7964cb8447283d2ac33376333062b4d39d635296b4272f5198fd8e08d",
    "math/select.hlsl": "c1f28149a9708fa06ce137c7634221a7a2ce3f6ebcc46a1f386408eea2a3d6c2",
    "math/sign.hlsl": "54841f0f2efe9a818ca32d2462e03139a7fcc86a398350559271e15523d60e92",
}

# Match the title hashes from DropItLikeItsHot's emit/by_hash/no_vignette.rs
# to HDR-LARP build_renodx_shader.py's variant order and feature tuples.
# 76cf is the rebuilt PS_BlitHDRACES (see DropItLikeItsHot shader_replace.rs).
VARIANTS = {
    "plain": "7c649c422f6208e4",
    "dm": "bfd618d6a92d6fbd",
    "nmb": "6318f669e4f17d65",
    "nmbdm": "04162eaed327d750",
    "noise": "21da915f3071c7a5",
    "noise_dm": "0d516ef9c316e80e",
    "noise_nmb": "5970ee6dbc47ec61",
    "noise_nmbdm": "edc1d860ca8cdb6f",
    "mlut": "be9c4e3519c1360a",
    "mlut_dm": "7e423c68e6346a24",
    "mlut_nmb": "31d25b75128c30a0",
    "mlut_nmbdm": "7a5b7c591df68abf",
    "pq": "76cf21306691cd0c",
    "ui": "6cf64d35bc433830",
}
HELPERS = {k for k in PINS if not k.endswith(".pixel.hlsl")}
CONFIG = "hdr-native-config.hlsli"
AGX = "hdr-native-agx.hlsli"
AGX_PIN = "467fe6352c9702e0e5d3f881da06e48fccc5787352114e7e91e531c30fbfa01c"


def check_plain(path):
    for item in [path, *path.parents]:
        info = item.lstat()
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValueError(f"Unexpected link: {item}")


def read_pinned(source_dir, name):
    path = source_dir / name
    check_plain(path)
    raw = path.read_bytes()
    if hashlib.sha256(raw).hexdigest() != PINS[name]:
        if hashlib.sha256(raw.replace(b"\r\n", b"\n")).hexdigest() == PINS[name]:
            raise ValueError(f"CRLF in {name}: check out a fresh worktree with LF line endings")
        raise ValueError(f"Unexpected HDR-LARP source revision: {name}")
    text = raw.decode("utf-8-sig")
    for inc in re.findall(r"^\s*#\s*include\s*(.*)$", text, re.M):
        found = re.fullmatch(r'"([^"]+)"', inc.strip())
        if not found or os.path.normpath(Path(name).parent / found[1]).replace("\\", "/") not in HELPERS:
            raise ValueError(f"Unexpected include: {name}: {inc}")
    return text


def prepare(source_dir, variant):
    final = {"pq": "6c948c6e56430fb7_renodx", "ui": "886e627be0526323_renodx"}
    composite = variant not in final
    name = final.get(variant, f"7c649c422f6208e4_renodx_{variant}") + ".pixel.hlsl"
    text = read_pinned(source_dir, name)
    if composite:
        # MLUTs also sample grain. The four optional paths must agree with
        # the targeted permutation, even if upstream filenames ever change.
        flags = ("dm" in variant, "nmb" in variant, "mlut" in variant,
                 "noise" in variant or "mlut" in variant)
        markers = ("float2 rdx_dm_uv =", "float4 rdx_nmb =", "ml_masks[", "float4 rdx_ncfg = CB4(96)")
        if flags != tuple(marker in text for marker in markers):
            raise ValueError(f"Wrong composite permutation: {variant}")
        # All twelve permutations share the same QuasiLog decode and LUT2
        # sampler. Keep the title's exact lookup on full strength and in SDR.
        begin = text.index("        int rdx_tm = (int)round(rdx_tone_map_type);")
        end = text.index("        _3412 = asuint(rdx_out.x);", begin)
        original = text[text.index("            uint rdx_lut_slot =", begin):
                        text.index("            rdx_out = _3404.xyz;", begin)]
        if "_3404 = heap_tex3d(rdx_lut_slot).SampleLevel(_13," not in original:
            raise ValueError(f"Unexpected LUT2 lookup: {variant}")
        active = """        float3 rdx_out;
        bool active_hdr = rdx_flags > 0.5f && rdx_is_hdr;
        float3 scene = float3(asfloat(_3087), asfloat(_3086), asfloat(_3088));
        float3 graded = 0.18f * exp2(float3(_232, _233, _234)) - 0.00310505204834044f;
        float tone = saturate(rdx_color_grade_strength);
        float color = native_color_strength();
        float3 mixed = mix_scene_grade(scene, graded, tone, color);
        float peak = max(rdx_peak_nits, 100.0f);
        float white = clamp(rdx_game_nits, 50.0f, peak);
        [branch] if (active_hdr && (native_mode == 9.0f || native_mode == 11.0f))
        {
            rdx_out = agx_display(mixed, white, peak);
        }
        else if (active_hdr && (native_mode == 8.0f || native_mode == 10.0f))
        {
            rdx_out = rdx_tonemap_psychov35(mixed, peak / white) * white;
        }
        else
        {
            [branch] if (active_hdr && (tone < 1.0f || color < 1.0f))
            {
                float3 encoded = log2(max(mixed + 0.00310505204834044f, 0.0f) + 1e-7f)
                               * (1.0f / 14.0f) + 0.59508669376373291f;
                uint slot = min(_9.Load(((_499 + 992u) >> 5u) << 2u), 999999u);
                rdx_out = heap_tex3d(slot).SampleLevel(_13, encoded * _3374 + _3376, 0.0f).rgb;
            }
            else
            {
""" + original + """                rdx_out = _3404.xyz;
            }
            if (active_hdr)
            {
                float3 norm = rdx_apply_user_grading(rdx_sanitize(rdx_out) / 203.0f, peak / white);
                rdx_out = rdx_clamp_ap1_gamut(norm, peak / white) * white;
            }
        }
"""
        text = text[:begin] + active + text[end:]
        # Drop unreachable legacy mapper implementations in generated source.
        text = text[:text.index("// 1. RenoDRT rational shoulder")] + text[text.index("float3 rdx_apply_user_grading"):]
    elif variant == "pq":
        # Both custom mappers preserve signed AP1 until the BT.2020 transform.
        text = text.replace("((int)round(rdx_tone_map_type) == 7)", "(native_mode >= 8.0f)")
    header = f'#define NATIVE_COMPOSITE {int(composite)}\n#include "{CONFIG}"'
    if composite:
        header += f'\n#include "{AGX}"'
    text, count = re.subn(r"cbuffer RenoDXConfig : register\(b13, space50\)\s*\{[^}]+\};", header, text)
    if count != 1:
        raise ValueError(f"Missing or duplicate config: {variant}")
    return text


def check_dxil(code, variant):
    # Same PSV0 records as Vodka's shader_replace::bindings. Reject promoted
    # or packed table layouts, extra resources and embedded root signatures.
    def word(at):
        return struct.unpack_from("<I", code, at)[0]

    if code[:4] != b"DXBC" or word(24) != len(code):
        raise ValueError(f"Bad shader container: {variant}")
    parts = {}
    for idx in range(word(28)):
        at = word(32 + 4 * idx)
        tag = code[at:at+4]
        parts[tag] = at + 8
    if b"RTS0" in parts or word(parts[b"DXIL"]) != 0x66:
        raise ValueError(f"Expected ps_6_6 without a root signature: {variant}")
    # OSG1 entries carry semantic index, D3D_NAME_TARGET, FLOAT32,
    # output register and component mask. PQ always has just one RTV.
    osg = parts[b"OSG1"]
    targets = 1
    if word(osg) != targets:
        raise ValueError(f"Unexpected output count: {variant}")
    for i in range(targets):
        entry = osg + word(osg + 4) + 32 * i
        if struct.unpack_from("<4IB", code, entry + 8) != (i, 64, 3, i, 15):
            raise ValueError(f"Expected float4 SV_Target{i}: {variant}")
    psv = parts[b"PSV0"]
    start = psv + 4 + word(psv)
    count, stride = struct.unpack_from("<II", code, start)
    # kind, register space, first and last register. 1=sampler, 2=CBV, 4=raw SRV.
    expected = {(2, 0, 0, 0), (2, 50, 13, 13), (4, 1, 252, 252), (4, 1, 253, 253), (1, 0, 0, 0)}
    if variant == "ui":
        expected.remove((4, 1, 253, 253))
    if variant not in ("pq", "ui"):
        expected.update({(1, 0, 1, 1), (1, 0, 2, 2)})
    if stride < 16 or count != len(expected):
        raise ValueError(f"Unexpected PSV0 table: {variant}, {count} x {stride}")
    actual = {struct.unpack_from("<4I", code, start + 8 + i * stride) for i in range(count)}
    if actual != expected:
        raise ValueError(f"Unexpected resources: {variant}: {actual ^ expected}")


PACK = Path("native-hdr/agx-v1")


def build(source_dir, target, dxc):
    target.mkdir()
    src = target / "src"
    staging = target / "incomplete"
    src.mkdir()
    staging.mkdir()
    for helper in sorted(HELPERS):
        dst = src / helper
        dst.parent.mkdir(exist_ok=True)
        dst.write_bytes(read_pinned(source_dir, helper).encode("utf-8"))
    config = Path(__file__).with_name(CONFIG).read_bytes()
    (src / CONFIG).write_bytes(config)
    agx = Path(__file__).with_name(AGX).read_bytes()
    (src / AGX).write_bytes(agx)
    cube = Path(__file__).parent / "vendor/agx/AgX_Rec2100-HLG_p3_lim.rgb16"
    check_plain(cube)
    if hashlib.sha256(cube.read_bytes()).hexdigest() != AGX_PIN:
        raise ValueError("Unexpected packed AgX cube")
    digests = {}
    for variant, key in VARIANTS.items():
        shader = src / (key + ".pixel.hlsl")
        text = prepare(source_dir, variant)
        shader.write_bytes(text.encode("utf-8"))
        result = staging / (key + ".pixel.dxil")
        subprocess.run([str(dxc), "-nologo", "-T", "ps_6_6", "-E", "main",
                        "-HV", "2021", "-enable-16bit-types", "-O3", "-Qstrip_reflect",
                        str(shader), "-Fo", str(result)], cwd=src, check=True)
        code = result.read_bytes()
        check_dxil(code, variant)
        digests[result.name] = hashlib.sha256(code).hexdigest()
        print(variant, key, len(code), "bytes, PSV0 OK", flush=True)
    manifest = {"hdr-larp": REVISION, "config_sha256": hashlib.sha256(config).hexdigest(),
                "agx_sha256": hashlib.sha256(agx).hexdigest(), "cube_sha256": AGX_PIN,
                "variants": VARIANTS, "dxil_sha256": digests}
    (target / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    (target / "native-hdr").mkdir()
    staging.rename(target / PACK)


def cargo_build(source_dir, out, dxc):
    # OUT_DIR is unique to this crate and profile. Publish only a complete,
    # validated set. No generated source or DXIL belongs in the checkout.
    check_plain(out)
    dest = out / PACK
    dest.mkdir(parents=True, exist_ok=True)
    check_plain(dest)
    with tempfile.TemporaryDirectory(dir=out) as temp:
        staged = Path(temp) / "build"
        build(source_dir, staged, dxc)
        entries = []
        for key in VARIANTS.values():
            name = f"{key}.pixel.dxil"
            (staged / PACK / name).replace(dest / name)
            entries.append(f'    ("{key}", include_bytes!("{PACK.as_posix()}/{name}")),')
        index = staged / "native_hdr.rs"
        index.write_text("&[\n" + "\n".join(entries) + "\n]\n", encoding="ascii")
        index.replace(out / index.name)
        (staged / "manifest.json").replace(out / "manifest.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    vendor = Path(__file__).parent / "vendor/hdr-larp"
    parser.add_argument("snapshot", type=Path, nargs="?", default=vendor, help="Override pinned source directory")
    parser.add_argument("output", type=Path, help="New output directory outside the repository")
    parser.add_argument("--cargo", action="store_true", help="Build embedded shaders in Cargo's OUT_DIR")
    parser.add_argument("--dxc", default=os.environ.get("DXC"), help="Windows SDK dxc.exe")
    args = parser.parse_args()
    if os.name != "nt" and (args.cargo or not args.dxc):
        parser.error("Non-Windows validation requires standalone --dxc")
    source_dir = args.snapshot.absolute() / "src/hdr_shaders"
    check_plain(source_dir)
    if args.dxc:
        path = shutil.which(args.dxc)
    else:
        kits = Path(r"C:\Program Files (x86)\Windows Kits\10\bin")
        path = max(kits.glob("*/x64/dxc.exe"), default=None) or shutil.which("dxc")
    if not path or Path(path).name.lower() != ("dxc.exe" if os.name == "nt" else "dxc"):
        parser.error("Set DXC or pass --dxc with an absolute path to Windows SDK dxc.exe")
    dxc = Path(path).absolute()
    if args.cargo:
        if args.snapshot != vendor or not os.environ.get("OUT_DIR") or args.output != Path(os.environ["OUT_DIR"]):
            parser.error("--cargo requires the vendored snapshot and OUT_DIR")
        cargo_build(source_dir, args.output, dxc)
        return
    target = args.output.absolute()
    if ".." in target.parts or target.exists() or not target.parent.is_dir():
        parser.error("Choose a new directory under an existing parent")
    check_plain(target.parent)
    if any((d / ".larp-root").is_file() for d in target.parents):
        parser.error("Use an output directory outside the source tree")
    build(source_dir, target, dxc)


if __name__ == "__main__":
    main()
