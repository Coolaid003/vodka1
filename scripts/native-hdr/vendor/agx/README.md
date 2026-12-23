# AgX HDR reference data

The reference view is **AgX - HDR 1000 nits** from [Blender 5.0.0, config.ocio](https://github.com/blender/blender/blob/v5.0.0/release/datafiles/colormanagement/config.ocio). The configuration credits [Troy Sobotka](https://github.com/sobotka/AgX) for the original AgX and [Zijun Eary Zhou, Mark Faderbauer and Sakari Kapanen](https://github.com/EaryChow/AgX) for further development. See [Blender #142758](https://projects.blender.org/blender/blender/pulls/142758) and [Blender's license and third-party notices](https://github.com/blender/blender/blob/v5.0.0/release/license/license.md). Blender © 2011–2025 Blender Foundation, GPL-3.0-or-later.

Vodka's `pack.py` converts the [original .cube file](https://raw.githubusercontent.com/blender/blender/v5.0.0/release/datafiles/colormanagement/luts/AgX_Rec2100-HLG_p3_lim.cube) to little-endian RGB UNORM16, red index fastest. The 57³ grid and HLG encoding are unchanged. The renderer expands the table to RGBA16 UNORM on upload. The shader implements the log shaper, tetrahedral lookup, HLG decoding and separate display adaptation. No download is needed at build or run time.

| File | SHA-256 |
| --- | --- |
| AgX_Rec2100-HLG_p3_lim.cube (LF) | `4422eb9a8d3ecc16836d241287b171758e2f2db202934d9ff51865543dd360c0` |
| AgX_Rec2100-HLG_p3_lim.rgb16 | `467fe6352c9702e0e5d3f881da06e48fccc5787352114e7e91e531c30fbfa01c` |

To check the conversion, run the following command in this directory with the original file. Omit `--check` to regenerate the packed table.

```sh
python -I -B pack.py AgX_Rec2100-HLG_p3_lim.cube --check
```
