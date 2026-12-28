#!/usr/bin/env python3
"""Generate a Shottr-inspired macOS AppIcon.icns for Inkcap with zero third-party deps.

Design:
- Deep indigo -> royal blue -> glowing cyan diagonal gradient macOS HIG squircle
- Soft downward ambient shadow + crisp luminous glass rim + subtle upper-left sheen
- Clean bold white lowercase 'i' glyph centered with soft elevation shadow
"""

import math
import pathlib
import struct
import subprocess
import sys
import tempfile
import typing
import zlib


def clamp(v: float, lo: float = 0.0, hi: float = 1.0) -> float:
    return lo if v < lo else (hi if v > hi else v)


def smoothstep(edge0: float, edge1: float, x: float) -> float:
    t = clamp((x - edge0) / max(1e-6, edge1 - edge0))
    return t * t * (3.0 - 2.0 * t)


def lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def sd_rounded_box(px: float, py: float, cx: float, cy: float, hx: float, hy: float, r: float) -> float:
    qx = abs(px - cx) - hx + r
    qy = abs(py - cy) - hy + r
    ox = max(qx, 0.0)
    oy = max(qy, 0.0)
    return math.hypot(ox, oy) + min(max(qx, qy), 0.0) - r


def sd_squircle(px: float, py: float, cx: float, cy: float, half: float, p: float = 4.4) -> float:
    nx = max(1e-7, abs(px - cx) / half)
    ny = max(1e-7, abs(py - cy) / half)
    norm = (nx ** p + ny ** p) ** (1.0 / p)
    return (norm - 1.0) * half


def write_png_rgba(path: pathlib.Path, size: int, raw: bytes) -> None:
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    stride = size * 4
    rows = bytearray((stride + 1) * size)
    for y in range(size):
        dst = y * (stride + 1)
        src = y * stride
        rows[dst] = 0
        rows[dst + 1 : dst + 1 + stride] = raw[src : src + stride]

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    idat = zlib.compress(bytes(rows), level=6)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b"")
    path.write_bytes(png)


def render_master_1024() -> bytes:
    size = 1024
    buf = bytearray(size * size * 4)
    cx = 512.0
    cy = 512.0
    half = 412.0  # Apple HIG 824x824 icon body inside 1024 canvas

    # Lowercase 'i' geometry in 1024 space
    dot_cx, dot_cy, dot_r = 512.0, 316.0, 62.0
    stem_cx, stem_cy, stem_hx, stem_hy, stem_r = 512.0, 578.0, 56.0, 166.0, 34.0

    for y in range(size):
        py = y + 0.5
        row_off = y * size * 4
        for x in range(size):
            px = x + 0.5

            # 1. Main squircle signed distance
            d_sq = sd_squircle(px, py, cx, cy, half, 4.4)
            body_a = clamp(0.5 - d_sq / 1.4)

            # 2. Ambient drop shadow beneath squircle
            d_sh = sd_squircle(px, py, cx, cy + 20.0, half, 4.4)
            sh_a = (1.0 - smoothstep(-10.0, 56.0, d_sh)) * 0.34 if body_a < 1.0 else 0.0

            if body_a <= 0.0 and sh_a <= 0.002:
                continue

            # Start with shadow color (deep slate indigo)
            out_r, out_g, out_b, out_a = 10.0, 16.0, 36.0, sh_a

            if body_a > 0.0:
                # Diagonal gradient: #1E1B4B -> #2563EB -> #06B6D4
                tx = clamp((px - (cx - half)) / (2.0 * half))
                ty = clamp((py - (cy - half)) / (2.0 * half))
                t = clamp(tx * 0.58 + ty * 0.42)
                if t < 0.52:
                    u = t / 0.52
                    br = lerp(30.0, 37.0, u)
                    bg = lerp(27.0, 99.0, u)
                    bb = lerp(75.0, 235.0, u)
                else:
                    u = (t - 0.52) / 0.48
                    br = lerp(37.0, 6.0, u)
                    bg = lerp(99.0, 182.0, u)
                    bb = lerp(235.0, 212.0, u)

                # Soft upper-left radial specular glow
                gx = (px - 310.0) / 560.0
                gy = (py - 250.0) / 520.0
                glow = math.exp(-(gx * gx + gy * gy) * 2.1) * 0.24
                br = lerp(br, 186.0, glow)
                bg = lerp(bg, 238.0, glow)
                bb = lerp(bb, 255.0, glow)

                # Subtle lower-right dark vignette for richness
                vx = (px - 760.0) / 480.0
                vy = (py - 800.0) / 460.0
                vig = math.exp(-(vx * vx + vy * vy) * 2.2) * 0.20
                br *= 1.0 - vig
                bg *= 1.0 - vig
                bb *= 1.0 - vig

                # Crisp luminous inner rim bevel
                if -12.0 < d_sq <= 0.0:
                    rim = (1.0 - smoothstep(-10.0, -0.8, d_sq)) * 0.0
                    rim_line = math.exp(-((d_sq + 2.6) ** 2) / 3.2)
                    top_bias = clamp(1.18 - ty * 0.72)
                    rim = rim_line * 0.36 * top_bias
                    br = lerp(br, 255.0, rim)
                    bg = lerp(bg, 255.0, rim)
                    bb = lerp(bb, 255.0, rim)

                # Lowercase 'i' glyph + soft elevation shadow
                d_dot = math.hypot(px - dot_cx, py - dot_cy) - dot_r
                d_stem = sd_rounded_box(px, py, stem_cx, stem_cy, stem_hx, stem_hy, stem_r)
                d_i = min(d_dot, d_stem)

                d_dot_s = math.hypot(px - dot_cx, py - (dot_cy + 14.0)) - dot_r
                d_stem_s = sd_rounded_box(px, py, stem_cx, stem_cy + 14.0, stem_hx, stem_hy, stem_r)
                d_is = min(d_dot_s, d_stem_s)
                i_sh = (1.0 - smoothstep(-2.0, 32.0, d_is)) * 0.24
                if i_sh > 0.0:
                    br *= 1.0 - i_sh
                    bg *= 1.0 - i_sh
                    bb *= 1.0 - i_sh

                i_a = clamp(0.5 - d_i / 1.4)
                if i_a > 0.0:
                    # Slight vertical tint on white glyph for subtle 3D feel
                    gt = clamp((py - 250.0) / 500.0)
                    gr = lerp(255.0, 236.0, gt * 0.55)
                    gg = lerp(255.0, 248.0, gt * 0.55)
                    gb = 255.0
                    br = lerp(br, gr, i_a)
                    bg = lerp(bg, gg, i_a)
                    bb = lerp(bb, gb, i_a)

                # Composite body over shadow (source-over)
                inv_body = 1.0 - body_a
                new_a = body_a + out_a * inv_body
                if new_a > 0.0:
                    out_r = (br * body_a + out_r * out_a * inv_body) / new_a
                    out_g = (bg * body_a + out_g * out_a * inv_body) / new_a
                    out_b = (bb * body_a + out_b * out_a * inv_body) / new_a
                    out_a = new_a

            i = row_off + x * 4
            buf[i] = int(clamp(out_r, 0.0, 255.0) + 0.5)
            buf[i + 1] = int(clamp(out_g, 0.0, 255.0) + 0.5)
            buf[i + 2] = int(clamp(out_b, 0.0, 255.0) + 0.5)
            buf[i + 3] = int(clamp(out_a * 255.0, 0.0, 255.0) + 0.5)

    return bytes(buf)


def build_icns(out_icns: pathlib.Path, preview_png: typing.Optional[pathlib.Path] = None) -> None:
    raw = render_master_1024()
    with tempfile.TemporaryDirectory() as tmp:
        tmp_dir = pathlib.Path(tmp)
        master = tmp_dir / "master-1024.png"
        write_png_rgba(master, 1024, raw)
        if preview_png is not None:
            preview_png.parent.mkdir(parents=True, exist_ok=True)
            preview_png.write_bytes(master.read_bytes())

        iconset = tmp_dir / "AppIcon.iconset"
        iconset.mkdir()
        specs = [
            ("icon_16x16.png", 16),
            ("icon_16x16@2x.png", 32),
            ("icon_32x32.png", 32),
            ("icon_32x32@2x.png", 64),
            ("icon_128x128.png", 128),
            ("icon_128x128@2x.png", 256),
            ("icon_256x256.png", 256),
            ("icon_256x256@2x.png", 512),
            ("icon_512x512.png", 512),
            ("icon_512x512@2x.png", 1024),
        ]
        for name, px in specs:
            dst = iconset / name
            if px == 1024:
                dst.write_bytes(master.read_bytes())
            else:
                subprocess.run(
                    ["sips", "-z", str(px), str(px), str(master), "--out", str(dst)],
                    check=True,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )

        out_icns.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            ["iconutil", "-c", "icns", str(iconset), "-o", str(out_icns)],
            check=True,
        )


def main() -> None:
    if len(sys.argv) < 2:
        print("Usage: gen_icns.py <output.icns> [preview-1024.png]", file=sys.stderr)
        sys.exit(2)
    out_icns = pathlib.Path(sys.argv[1])
    preview = pathlib.Path(sys.argv[2]) if len(sys.argv) >= 3 else None
    build_icns(out_icns, preview)
    print(f"Generated {out_icns}")


if __name__ == "__main__":
    main()
