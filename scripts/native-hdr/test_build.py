"""Offline regression checks for the native HDR shader builder."""
import hashlib
from pathlib import Path
import runpy
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent
SHADERS = ROOT / "vendor/hdr-larp/src/hdr_shaders"
BUILD = runpy.run_path(str(ROOT / "build.py"))


class NativeHdrTests(unittest.TestCase):
    def test_pinned_inputs(self):
        for name in BUILD["PINS"]:
            with self.subTest(name=name):
                BUILD["read_pinned"](SHADERS, name)

    def test_only_line_endings_get_the_crlf_hint(self):
        name = "test35.hlsl"
        data = (SHADERS / name).read_bytes().replace(b"\n", b"\r\n")
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp).resolve()
            (directory / name).write_bytes(data)
            with self.assertRaisesRegex(ValueError, "CRLF"):
                BUILD["read_pinned"](directory, name)
            (directory / name).write_bytes(data + b"// edit")
            with self.assertRaisesRegex(ValueError, "Unexpected HDR-LARP source"):
                BUILD["read_pinned"](directory, name)

    def test_packed_agx(self):
        table = (ROOT / "vendor/agx/AgX_Rec2100-HLG_p3_lim.rgb16").read_bytes()
        self.assertEqual(len(table), 57**3 * 6)
        self.assertEqual(hashlib.sha256(table).hexdigest(), BUILD["AGX_PIN"])

    def test_permutations(self):
        variants = BUILD["VARIANTS"]
        self.assertEqual(len(set(variants.values())), 14)
        for variant in variants:
            with self.subTest(variant=variant):
                code = BUILD["prepare"](SHADERS, variant)
                self.assertEqual(code.count(BUILD["CONFIG"]), 1)
                if variant in ("pq", "ui"):
                    self.assertNotIn(BUILD["AGX"], code)
                    if variant == "pq":
                        self.assertIn("native_mode >= 8.0f", code)
                    continue
                self.assertEqual(code.count(BUILD["AGX"]), 1)
                self.assertIn("native_mode == 9.0f || native_mode == 11.0f", code)
                self.assertIn("native_mode == 8.0f || native_mode == 10.0f", code)
                self.assertIn("agx_display(mixed, white, peak)", code)
                self.assertIn("rdx_tonemap_psychov35(mixed, peak / white)", code)
                self.assertIn("active_hdr && (tone < 1.0f || color < 1.0f)", code)
                # Full-strength Rockstar and SDR retain the pinned LUT2 lookup.
                raw = (SHADERS / f"7c649c422f6208e4_renodx_{variant}.pixel.hlsl").read_text(
                    encoding="utf-8-sig"
                )
                lookup = next(line for line in raw.splitlines() if "_3404 = heap_tex3d" in line)
                self.assertIn(lookup, code)


if __name__ == "__main__":
    unittest.main()
