# Native HDR shaders

Advanced HDR is off by default. The game uses its usual shader set until you enable **F10 → HDR → Advanced HDR** and restart. Switching this setting off also takes effect on restart. Enable Windows HDR and in-game HDR to see the result. Neural rendering has separate controls.

## Comparing looks

The pack starts with **Original** and **Game LUT** at 100%. This keeps the game's LUT2 tone curve and original lookup coordinates with the pack's brightness, peak and HUD handling. For an original-shader baseline, switch Advanced HDR off and restart.

- **Simple** links edits to the tone and color contributions of the game's grading. **Intermediate** and **Advanced** let you adjust each separately. Switching levels preserves both values. Simple displays Custom when they differ.
- At **0%** on both sliders the mapper receives the scene before the game's LUT1 grade. At **100%** it receives the graded scene. Equal settings blend linearly. Unequal settings combine luminance and chromaticity before tone mapping. The Original mapper still uses LUT2 at 0%.
- **Psycho HDR-LARP**, **Psycho RenoDX**, **AgX Reference** and **AgX Matched** replace LUT2. AgX Matched aligns middle gray with Psycho. Start with both sliders at 0% to see each curve by itself. Compare faces, dark interiors, sky gradients and bright reflections. Keep final color grading off for this comparison.
- For the [Blender AgX reference](vendor/agx/README.md), use Scene paper white 203 nits, Peak brightness 1000 nits and Flare 0% (Intermediate or Advanced). Middle gray (0.18) maps to about 18.1 nits. Scene brightness scales the reference. If the selected peak is lower than the scaled reference peak, highlights roll off above half the selected peak. Higher peaks leave the reference unchanged. The shader returns linear AP1 in nits for the existing PQ pass.
- A missing AgX texture binding falls back to Original for that draw. Check the log and verify that the pack loaded before comparing results.

## Build on Windows

Native Windows builds embed 12 Composite variants plus the UI and PQ shaders in the executable. Keep the usual `shader-replace` folder with it. Install Python 3.10+ and the Windows SDK DXC compiler. Cargo runs the builder automatically on a native Windows build. Set `PYTHON` or `DXC` to select specific executables. The builder verifies the [vendored HDR-LARP sources](vendor/hdr-larp/README.md) and validates the shader bindings before embedding them. The release packager includes shader credits in `licenses/D3D12MA-NOTICES.txt` for compatibility with the updater.

### Developer overrides

For a standalone shader build, run this from the repository root with a fresh output directory. An optional first argument can point to an unmodified HDR-LARP v1.3.0 snapshot.

```powershell
$out = Join-Path (Split-Path $PWD.Path -Parent) 'hdr-output'
python -I -B scripts/native-hdr/build.py $out
```

Check the 14 hashes in `manifest.json`. To try these shaders, put `native-hdr/agx-v1/` beside the `shader-replace` folder, enable Advanced HDR (`hdr_advanced = on`) and start with `VODKA_HDR_NATIVE=1`. The runtime checks all 14 files before applying the override. If one fails, it falls back to the embedded pack when available. Cross builds on non-Windows hosts have no embedded pack.

With a custom replacement directory, you also need both `hdr_advanced = on` and `VODKA_HDR_NATIVE=1`. Setting `VODKA_HDR_NATIVE=0` disables the pack for this process. A change to the active shader set affects the replacement cache identity and may require a pipeline warm-up.

## Verification

Run `python -I -B scripts/native-hdr/test_build.py` for the offline source checks. Keep pinned sources at LF. A CRLF-only mismatch is reported separately and still fails the build. On a non-Windows host, pass an explicit `--dxc /path/to/dxc` to the standalone command for shader validation.

Test Prepare and Play with both states after a restart. Warm the replacement cache again after a pack change. Check SDR, HDR, HUD, pause and focus effects, plus motion with and without neural rendering.

## Sources

- [HDR-LARP](https://github.com/sov87/hdr-larp/tree/587eceb27d4555a4dbd755d2cdf35b19f595cb35) by sov87, GPL-3.0-or-later. The builder adapts the Composite, UI and PQ bindings and adds independent grading controls. See its [third-party notices](https://github.com/sov87/hdr-larp/blob/587eceb27d4555a4dbd755d2cdf35b19f595cb35/THIRD_PARTY_NOTICES.txt) for RenoDX and other credits.
- The variant mapping follows DropItLikeItsHot and larp-frontier. The neural rendering code credits RenoDX-DLSS5-Generic in `crates/larp-gpu/src/dlss/nr/renodx.hlsli`.
