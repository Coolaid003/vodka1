"""Reproduce the packed AgX reference data from Blender v5.0.0, offline."""
import argparse
import hashlib
from pathlib import Path
import struct

SOURCE = "4422eb9a8d3ecc16836d241287b171758e2f2db202934d9ff51865543dd360c0"
OUTPUT = Path(__file__).with_name("AgX_Rec2100-HLG_p3_lim.rgb16")


def pack(path):
    raw = path.read_bytes()
    if hashlib.sha256(raw).hexdigest() != SOURCE:
        raise ValueError("Expected Blender v5.0.0 AgX_Rec2100-HLG_p3_lim.cube with LF")
    data = bytearray()
    for line in raw.decode("ascii").splitlines():
        if line.startswith(("#", "TITLE", "LUT_3D_SIZE")) or not line.strip():
            continue
        data += struct.pack("<3H", *(round(float(x) * 65535) for x in line.split()))
    if len(data) != 57**3 * 6:
        raise ValueError("Expected 57 cubed RGB entries")
    return data


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("cube", type=Path)
    cli.add_argument("--check", action="store_true")
    args = cli.parse_args()
    packed = pack(args.cube)
    if args.check:
        if OUTPUT.read_bytes() != packed:
            raise SystemExit("AgX table mismatch")
    else:
        OUTPUT.write_bytes(packed)
    print(hashlib.sha256(packed).hexdigest())
