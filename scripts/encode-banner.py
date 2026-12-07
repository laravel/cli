#!/usr/bin/env python3
"""Pack the banner animation's shell preview into src/style/banner.bin, the frames `laravel new` plays.

    python3 scripts/encode-banner.py laravel-banner.sh

The preview carries one gzipped shell script per cell shape, each printing its frames with
`printf`. This keeps only what the CLI needs: each cell's character and whether it's dim.

Layout, zlib-compressed: a drawing count, then per drawing its row count, column count, cell
shape (height ÷ width, in thousandths, little-endian u16), and frame count, then each frame as
rows × columns kinds followed by rows × columns codes. A kind's low bit marks a dim cell and its
next bit a braille cell, whose code is its dot pattern; any other cell's code is its Latin-1 byte.
Each frame after a drawing's first is stored XORed with the one before, so the cells that don't
change between frames are zeros, which compress far better.
"""

import base64
import gzip
import re
import struct
import sys
import zlib
from pathlib import Path

PREFIX = "\\033[90m│\\033[0m  "
TOKEN = re.compile(r"\\033\[(\d*)m|\\033\[K|(.)")


def drawings(preview):
    """(rows, shape, script) for each drawing the preview's `blob` and shape table carry."""
    shapes = dict(
        (int(rows), float(shape))
        for rows, shape in re.findall(r"(?:^|\")(\d+) (\d\.\d+)(?:\"|$)", preview, re.M)
    )
    for rows, data in re.findall(r"^  (\d+)\) cat <<'B64'\n(.*?)\nB64$", preview, re.M | re.S):
        yield int(rows), shapes[int(rows)], gzip.decompress(base64.b64decode(data)).decode()


def frames(script):
    """Each frame's rows, as lists of (kind, code) cells."""
    for body in re.findall(r"^f\d+\(\) \{ printf '%b\\n' \\\n(.*?)\n\}$", script, re.M | re.S):
        rows = []
        for line in body.split("\n"):
            text = re.fullmatch(r"  '(.*)'(?: \\)?", line).group(1)
            assert text.startswith(PREFIX), text
            cells, dim = [], False
            for match in TOKEN.finditer(text[len(PREFIX):]):
                code, char = match.groups()
                if char is None:
                    dim = code == "2" if code is not None else dim
                elif 0x2800 <= ord(char) <= 0x28FF:
                    cells.append((2 | dim, ord(char) - 0x2800))
                else:
                    cells.append((0 if char == " " else int(dim), char.encode("latin-1")[0]))
            rows.append(cells)
        yield rows


def main():
    preview = Path(sys.argv[1]).read_text()
    out = bytearray()
    packed = list(drawings(preview))
    out.append(len(packed))
    for _, shape, script in packed:
        all_frames = list(frames(script))
        height = len(all_frames[0])
        width = max(len(row) for frame in all_frames for row in frame)
        out += struct.pack("<BBHB", height, width, round(shape * 1000), len(all_frames))
        previous = bytes(height * width * 2)
        for frame in all_frames:
            assert len(frame) == height
            padded = [row + [(0, 0x20)] * (width - len(row)) for row in frame]
            cells = bytes(kind for row in padded for kind, _ in row) + bytes(code for row in padded for _, code in row)
            out += bytes(cell ^ before for cell, before in zip(cells, previous))
            previous = cells
    target = Path(__file__).resolve().parent.parent / "src" / "style" / "banner.bin"
    target.write_bytes(zlib.compress(bytes(out), 9))
    print(f"{target}: {len(packed)} drawings, {len(out)} bytes, {target.stat().st_size} compressed")


if __name__ == "__main__":
    main()
