# HDR-LARP shader sources

This directory contains the HLSL subset of [sov87/hdr-larp v1.3.0](https://github.com/sov87/hdr-larp/tree/587eceb27d4555a4dbd755d2cdf35b19f595cb35), revision `587eceb27d4555a4dbd755d2cdf35b19f595cb35`. The native HDR builder uses 12 Composite variants, the UI and PQ shaders, and nine Psycho v3.5 and color/math source files.

The 23 shader inputs, [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt) are byte-for-byte copies. The builder verifies each shader against its SHA-256 pin before adapting bindings and LUT selection in a separate build directory. Keep the line endings as LF. When updating, review the upstream changes, licensing and notices before updating the pins.

HDR-LARP is distributed under GPL-3.0-or-later. Upstream credits the larp and [DropItLikeItsHot](https://github.com/RicerBoy/DropItLikeItsHot) contributors for the Composite replacement base and interface. The original shader comments describe its derivation from translated code. The upstream notices also cover components outside this subset. This build uses HLSL directly and requires no ReShade installation.

## RenoDX shader license

The [RenoDX](https://github.com/clshortfuse/renodx) Psycho v3.5 shader (`test35.hlsl`) and its color and math helpers are under the MIT License.

Copyright (c) 2026 Carlos Lopez
Copyright (c) 2023-2026 Carlos Lopez (clshortfuse) and RenoDX Contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
