#!/usr/bin/env python3
"""Generate a spec-compliant Windows .ico from a 1024px RGBA PNG source.

- Sizes < 256 (16, 24, 32, 48, 64, 128): uncompressed 32-bit BGRA DIB + 1bpp AND mask
  (required for full NSIS MUI_ICON, Explorer, and legacy Win32 compatibility).
- Size 256: PNG-compressed frame (standard Vista+ ICO entry).
Works with Pillow if installed, otherwise uses macOS `sips` + stdlib PNG decoder.
"""
import os
import struct
import subprocess
import sys
import tempfile
import zlib

SIZES = [16, 24, 32, 48, 64, 128, 256]


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def decode_rgba_png(png_bytes: bytes) -> tuple[int, int, bytes]:
    if png_bytes[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("Not a valid PNG")
    pos = 8
    w = h = 0
    bit_depth = color_type = 0
    idat = bytearray()
    while pos < len(png_bytes):
        length, ctype = struct.unpack(">I4s", png_bytes[pos : pos + 8])
        data = png_bytes[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            w, h, bit_depth, color_type, _, _, interlace = struct.unpack(">IIBBBBB", data)
            if bit_depth != 8 or interlace != 0 or color_type not in (2, 6):
                raise ValueError(
                    f"Unsupported PNG format: bit_depth={bit_depth}, color_type={color_type}, interlace={interlace}"
                )
        elif ctype == b"IDAT":
            idat.extend(data)
        elif ctype == b"IEND":
            break

    bpp = 4 if color_type == 6 else 3
    stride = w * bpp
    raw = zlib.decompress(bytes(idat))
    out = bytearray(w * h * 4)
    prev_row = bytearray(stride)
    cur_row = bytearray(stride)
    in_pos = 0

    for y in range(h):
        flt = raw[in_pos]
        in_pos += 1
        row_data = raw[in_pos : in_pos + stride]
        in_pos += stride

        if flt == 0:
            cur_row[:] = row_data
        elif flt == 1:
            for i in range(stride):
                left = cur_row[i - bpp] if i >= bpp else 0
                cur_row[i] = (row_data[i] + left) & 0xFF
        elif flt == 2:
            for i in range(stride):
                cur_row[i] = (row_data[i] + prev_row[i]) & 0xFF
        elif flt == 3:
            for i in range(stride):
                left = cur_row[i - bpp] if i >= bpp else 0
                up = prev_row[i]
                cur_row[i] = (row_data[i] + ((left + up) >> 1)) & 0xFF
        elif flt == 4:
            for i in range(stride):
                left = cur_row[i - bpp] if i >= bpp else 0
                up = prev_row[i]
                ul = prev_row[i - bpp] if i >= bpp else 0
                cur_row[i] = (row_data[i] + _paeth(left, up, ul)) & 0xFF
        else:
            raise ValueError(f"Unsupported PNG filter type: {flt}")

        dst_off = y * w * 4
        if bpp == 4:
            out[dst_off : dst_off + w * 4] = cur_row
        else:
            for x in range(w):
                si = x * 3
                di = dst_off + x * 4
                out[di] = cur_row[si]
                out[di + 1] = cur_row[si + 1]
                out[di + 2] = cur_row[si + 2]
                out[di + 3] = 255
        prev_row, cur_row = cur_row, prev_row

    return w, h, bytes(out)


def rgba_to_ico_dib(w: int, h: int, rgba: bytes) -> bytes:
    """Build a 32bpp bottom-up BGRA DIB with 1bpp AND mask for ICO entries < 256px."""
    mask_stride = ((w + 31) // 32) * 4
    xor_size = w * h * 4
    and_size = mask_stride * h

    header = struct.pack(
        "<IIIHHIIIIII",
        40,              # biSize
        w,               # biWidth
        h * 2,           # biHeight (XOR + AND heights combined)
        1,               # biPlanes
        32,              # biBitCount
        0,               # biCompression (BI_RGB)
        xor_size + and_size,  # biSizeImage
        0, 0, 0, 0,
    )
    xor_buf = bytearray(xor_size)
    and_buf = bytearray(and_size)

    for y in range(h):
        src_y = h - 1 - y  # bottom-up DIB
        for x in range(w):
            si = (src_y * w + x) * 4
            r, g, b, a = rgba[si], rgba[si + 1], rgba[si + 2], rgba[si + 3]
            di = (y * w + x) * 4
            xor_buf[di] = b
            xor_buf[di + 1] = g
            xor_buf[di + 2] = r
            xor_buf[di + 3] = a
            if a == 0:
                byte_idx = y * mask_stride + (x >> 3)
                bit = 7 - (x & 7)
                and_buf[byte_idx] |= 1 << bit

    return header + bytes(xor_buf) + bytes(and_buf)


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
    ico_payloads: list[tuple[int, bytes]] = []
    for sz, png in frames:
        if sz >= 256:
            ico_payloads.append((sz, png))
        else:
            w, h, rgba = decode_rgba_png(png)
            if w != sz or h != sz:
                raise ValueError(f"Expected {sz}x{sz}, got {w}x{h}")
            ico_payloads.append((sz, rgba_to_ico_dib(w, h, rgba)))

    header = struct.pack("<HHH", 0, 1, len(ico_payloads))
    offset = 6 + 16 * len(ico_payloads)
    entries = bytearray()
    payload = bytearray()
    for sz, data in ico_payloads:
        dim = 0 if sz >= 256 else sz
        entries += struct.pack(
            "<BBBBHHII",
            dim,        # width
            dim,        # height
            0,          # color count
            0,          # reserved
            1,          # planes
            32,         # bit count
            len(data),  # bytes in resource
            offset,     # offset
        )
        payload += data
        offset += len(data)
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
