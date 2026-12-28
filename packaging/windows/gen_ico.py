#!/usr/bin/env python3
"""Generate a multi-resolution PNG-in-ICO Windows icon from a 1024px PNG source.

Works with Pillow when installed, or falls back to macOS `sips` + stdlib struct packing.
"""
import os
import struct
import subprocess
import sys
import tempfile

SIZES = [16, 24, 32, 48, 64, 128, 256]


def resize_pngs(src_png: str, tmpdir: str) -> list[tuple[int, bytes]]:
    frames: list[tuple[int, bytes]] = []
    try:
        from PIL import Image  # type: ignore

        img = Image.open(src_png).convert("RGBA")
        for sz in SIZES:
            out_path = os.path.join(tmpdir, f"icon_{sz}.png")
            img.resize((sz, sz), Image.Resampling.LANCZOS).save(out_path, format="PNG")
            with open(out_path, "rb") as f:
                frames.append((sz, f.read()))
        return frames
    except ImportError:
        pass

    for sz in SIZES:
        out_path = os.path.join(tmpdir, f"icon_{sz}.png")
        subprocess.run(
            ["sips", "-z", str(sz), str(sz), src_png, "--out", out_path],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        with open(out_path, "rb") as f:
            frames.append((sz, f.read()))
    return frames


def write_ico(frames: list[tuple[int, bytes]], dst_ico: str) -> None:
    os.makedirs(os.path.dirname(os.path.abspath(dst_ico)), exist_ok=True)
    header = struct.pack("<HHH", 0, 1, len(frames))
    offset = 6 + 16 * len(frames)
    entries = bytearray()
    payload = bytearray()
    for sz, png in frames:
        dim = 0 if sz >= 256 else sz
        entries += struct.pack(
            "<BBBBHHII",
            dim,       # width
            dim,       # height
            0,         # color count
            0,         # reserved
            1,         # planes
            32,        # bit count
            len(png),  # bytes in resource
            offset,    # offset
        )
        payload += png
        offset += len(png)
    with open(dst_ico, "wb") as f:
        f.write(header)
        f.write(entries)
        f.write(payload)


def main() -> None:
    if len(sys.argv) != 3:
        print("Usage: gen_ico.py <src_1024.png> <dst.ico>", file=sys.stderr)
        sys.exit(2)
    src_png, dst_ico = sys.argv[1], sys.argv[2]
    with tempfile.TemporaryDirectory() as tmpdir:
        frames = resize_pngs(src_png, tmpdir)
        write_ico(frames, dst_ico)
    print(f"Wrote {dst_ico} ({len(frames)} sizes, {os.path.getsize(dst_ico)} bytes)")


if __name__ == "__main__":
    main()
