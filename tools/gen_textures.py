#!/usr/bin/env python3
"""生成 4 个物品的 16×16 占位贴图（纯 Python，不依赖 PIL）。

用法: python3 tools/gen_textures.py
输出: assets/starguide/textures/item/{chart,star_dust,hint_scroll,skip_scroll}.png
"""
from __future__ import annotations

import os
import struct
import zlib

W = H = 16
OUT = "assets/starguide/textures/item"

# 调色板：字符 -> (r, g, b, a)
PAL = {
    ".": (0, 0, 0, 0),
    "p": (236, 220, 178, 255),   # 羊皮纸
    "d": (168, 140, 90, 255),    # 纸边/描边
    "G": (255, 208, 90, 255),    # 金星
    "g": (255, 214, 120, 255),   # 星屑
    "W": (255, 255, 240, 255),   # 高光
    "y": (232, 190, 90, 255),    # 暗金
    "b": (120, 200, 255, 255),   # 蓝色符号
}

ART = {
    "chart": [
        "................",
        "....dddddddd....",
        "...dppppppppd...",
        "...dppppppppd...",
        "...dppppppppd...",
        "...dppppGpppd...",
        "...dpppGGGppd...",
        "...dpGGGGGGGd...",
        "...dpppGGGppd...",
        "...dppppGpppd...",
        "...dppppppppd...",
        "...dppppppppd...",
        "...dppppppppd...",
        "...dddddddddd...",
        "................",
        "................",
    ],
    "star_dust": [
        "................",
        "................",
        "................",
        "......g.........",
        ".....gGg....y...",
        "....gGWGg..yGy..",
        ".....gGg....y...",
        "......g.........",
        "...y.....gGg....",
        "..yGy...gGWGg...",
        "...y.....gGg....",
        "......g.........",
        ".....gGg........",
        "......g.........",
        "................",
        "................",
    ],
    "hint_scroll": [
        "................",
        "..dddddddddddd..",
        ".dppppppppppppd.",
        ".dp..bbbbb...pd.",
        ".dp.bb...bb..pd.",
        ".dp.....bb...pd.",
        ".dp....bb....pd.",
        ".dp...bb.....pd.",
        ".dp...bb.....pd.",
        ".dp..........pd.",
        ".dp...bb.....pd.",
        ".dp..........pd.",
        ".dppppppppppppd.",
        "..dddddddddddd..",
        "................",
        "................",
    ],
    "skip_scroll": [
        "................",
        "..dddddddddddd..",
        ".dppppppppppppd.",
        ".dp.bb.....bb.pd",
        ".dp..bb.....bbpd",
        ".dp...bb.....bbd",
        ".dp....bb....bbd",
        ".dp.....bb...bbd",
        ".dp......bb..bbd",
        ".dp.......bb.bbd",
        ".dp........bbbbd",
        ".dp.........bbbd",
        ".dppppppppppppd.",
        "..dddddddddddd..",
        "................",
        "................",
    ],
}


def chunk(tag: bytes, data: bytes) -> bytes:
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)


def write_png(path: str, rows: list[str]) -> None:
    if len(rows) != H:
        raise SystemExit(f"{path}: need {H} rows, got {len(rows)}")
    raw = bytearray()
    for y, row in enumerate(rows):
        if len(row) != W:
            raise SystemExit(f"{path}: row {y} has {len(row)} chars, need {W}: {row!r}")
        raw.append(0)  # filter: none
        for ch in row:
            if ch not in PAL:
                raise SystemExit(f"{path}: unknown palette char {ch!r}")
            raw.extend(PAL[ch])
    ihdr = struct.pack(">IIBBBBB", W, H, 8, 6, 0, 0, 0)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b"")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)


def main() -> int:
    for name, rows in ART.items():
        p = f"{OUT}/{name}.png"
        write_png(p, rows)
        print("wrote", p, os.path.getsize(p), "bytes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
