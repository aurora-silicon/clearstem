#!/usr/bin/env python3
"""Deterministic, pure-Python 6x10 (1x) and 12x20 (2x Retina) pixel-grid TTF generator.

Builds two self-contained, public-domain TrueType outline fonts matching Erik's
Unbroken Font metrics (upem=1000, ascender=800, descender=-200, advance=600):
  1. fixtures/SyntheticPixel6x10.ttf
       - 100 FUnits per design pixel -> exact 6x10 integer pixel grid at 10 ppem
         (and exact 2x/3x integer scaling at 20/30 ppem).
       - 100% on-curve vertices, 100% horizontal/vertical edges, CW outer contours
         and CCW inner hole contours (true TrueType winding).
  2. fixtures/SyntheticPixel12x20Retina.ttf
       - 50 FUnits per Retina pixel -> exact 12x20 integer pixel grid at 20 ppem
         (10pt @ 2x HiDPI), with 2px stems and 1px Retina bevel details.

Zero third-party dependencies (standard library only). Byte-for-byte deterministic.
"""

import hashlib
import math
import os
import struct
import sys

BASE_DIR = os.path.dirname(os.path.abspath(__file__))
FIXTURES_DIR = os.path.join(BASE_DIR, "fixtures")

# 5x9 bitmaps placed inside a 6x10 cell (columns 1..5, rows y=-2..+7; baseline y=0).
# Row index 0 in each tuple is top (y=7), row index 6 is baseline (y=1? Wait:
# let's make 9 rows: index 0 = y=7 (top of cap), index 6 = y=1? No:
# y=7 -> row 0 (top), y=6 -> row 1, y=5 -> row 2, y=4 -> row 3,
# y=3 -> row 4, y=2 -> row 5, y=1 -> row 6, y=0 -> row 7 (baseline pixel [0,1]),
# y=-1 -> row 8, y=-2 -> row 9 (descender bottom [-2,-1]).
# Wait: Unbroken 'H' occupies y in [0, 7] (7 pixels tall: pixel rows y=0..6!).
# Let's match Unbroken's EXACT 7-row cap height (pixel rows y=0..6, i.e. y in [0..700])
# and 2-row descender (pixel rows y=-2..-1, i.e. y in [-200..0]), total 9 rows + 1px top gap = 10px!
# Each string list has 9 rows of 5 chars:
#   row 0 -> pixel y=6 (top of cap, y=[600..700])
#   row 6 -> pixel y=0 (baseline, y=[0..100])
#   row 7 -> pixel y=-1 (descender, y=[-100..0])
#   row 8 -> pixel y=-2 (descender bottom, y=[-200..-100])
# Columns 0..4 map to pixel x=1..5 (x=[100..600]), leaving column x=0 as 1px left bearing (matching Unbroken!).

GLYPHS_6X10 = {
    " ": [
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
    ],
    "A": [
        ".###.",
        "#...#",
        "#...#",
        "#####",
        "#...#",
        "#...#",
        "#...#",
        ".....",
        ".....",
    ],
    "B": [
        "####.",
        "#...#",
        "#...#",
        "####.",
        "#...#",
        "#...#",
        "####.",
        ".....",
        ".....",
    ],
    "C": [
        ".###.",
        "#...#",
        "#....",
        "#....",
        "#....",
        "#...#",
        ".###.",
        ".....",
        ".....",
    ],
    "D": [
        "####.",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        "####.",
        ".....",
        ".....",
    ],
    "E": [
        "#####",
        "#....",
        "#....",
        "####.",
        "#....",
        "#....",
        "#####",
        ".....",
        ".....",
    ],
    "F": [
        "#####",
        "#....",
        "#....",
        "####.",
        "#....",
        "#....",
        "#....",
        ".....",
        ".....",
    ],
    "G": [
        ".###.",
        "#...#",
        "#....",
        "#..##",
        "#...#",
        "#...#",
        ".###.",
        ".....",
        ".....",
    ],
    "H": [
        "#...#",
        "#...#",
        "#...#",
        "#####",
        "#...#",
        "#...#",
        "#...#",
        ".....",
        ".....",
    ],
    "I": [
        ".###.",
        "..#..",
        "..#..",
        "..#..",
        "..#..",
        "..#..",
        ".###.",
        ".....",
        ".....",
    ],
    "J": [
        "..###",
        "...#.",
        "...#.",
        "...#.",
        "#..#.",
        "#..#.",
        ".##..",
        ".....",
        ".....",
    ],
    "K": [
        "#...#",
        "#..#.",
        "#.#..",
        "##...",
        "#.#..",
        "#..#.",
        "#...#",
        ".....",
        ".....",
    ],
    "L": [
        "#....",
        "#....",
        "#....",
        "#....",
        "#....",
        "#....",
        "#####",
        ".....",
        ".....",
    ],
    "M": [
        "#...#",
        "##.##",
        "#.#.#",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        ".....",
        ".....",
    ],
    "N": [
        "#...#",
        "##..#",
        "#.#.#",
        "#..##",
        "#...#",
        "#...#",
        "#...#",
        ".....",
        ".....",
    ],
    "O": [
        ".###.",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        ".###.",
        ".....",
        ".....",
    ],
    "P": [
        "####.",
        "#...#",
        "#...#",
        "####.",
        "#....",
        "#....",
        "#....",
        ".....",
        ".....",
    ],
    "Q": [
        ".###.",
        "#...#",
        "#...#",
        "#...#",
        "#.#.#",
        "#..#.",
        ".##.#",
        ".....",
        ".....",
    ],
    "R": [
        "####.",
        "#...#",
        "#...#",
        "####.",
        "#.#..",
        "#..#.",
        "#...#",
        ".....",
        ".....",
    ],
    "S": [
        ".####",
        "#....",
        "#....",
        ".###.",
        "....#",
        "....#",
        "####.",
        ".....",
        ".....",
    ],
    "T": [
        "#####",
        "..#..",
        "..#..",
        "..#..",
        "..#..",
        "..#..",
        "..#..",
        ".....",
        ".....",
    ],
    "U": [
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        ".###.",
        ".....",
        ".....",
    ],
    "V": [
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        ".#.#.",
        ".#.#.",
        "..#..",
        ".....",
        ".....",
    ],
    "W": [
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        "#.#.#",
        "##.##",
        "#...#",
        ".....",
        ".....",
    ],
    "X": [
        "#...#",
        "#...#",
        ".#.#.",
        "..#..",
        ".#.#.",
        "#...#",
        "#...#",
        ".....",
        ".....",
    ],
    "Y": [
        "#...#",
        "#...#",
        ".#.#.",
        "..#..",
        "..#..",
        "..#..",
        "..#..",
        ".....",
        ".....",
    ],
    "Z": [
        "#####",
        "....#",
        "...#.",
        "..#..",
        ".#...",
        "#....",
        "#####",
        ".....",
        ".....",
    ],
    "a": [
        ".....",
        ".....",
        ".###.",
        "....#",
        ".####",
        "#...#",
        ".####",
        ".....",
        ".....",
    ],
    "b": [
        "#....",
        "#....",
        "####.",
        "#...#",
        "#...#",
        "#...#",
        "####.",
        ".....",
        ".....",
    ],
    "c": [
        ".....",
        ".....",
        ".####",
        "#....",
        "#....",
        "#....",
        ".####",
        ".....",
        ".....",
    ],
    "d": [
        "....#",
        "....#",
        ".####",
        "#...#",
        "#...#",
        "#...#",
        ".####",
        ".....",
        ".....",
    ],
    "e": [
        ".....",
        ".....",
        ".###.",
        "#...#",
        "#####",
        "#....",
        ".####",
        ".....",
        ".....",
    ],
    "f": [
        "..###",
        ".#...",
        "####.",
        ".#...",
        ".#...",
        ".#...",
        ".#...",
        ".....",
        ".....",
    ],
    "g": [
        ".....",
        ".....",
        ".####",
        "#...#",
        "#...#",
        ".####",
        "....#",
        ".###.",
        ".....",
    ],
    "h": [
        "#....",
        "#....",
        "####.",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        ".....",
        ".....",
    ],
    "i": [
        "..#..",
        ".....",
        ".##..",
        "..#..",
        "..#..",
        "..#..",
        ".###.",
        ".....",
        ".....",
    ],
    "j": [
        "...#.",
        ".....",
        "..##.",
        "...#.",
        "...#.",
        "...#.",
        "#..#.",
        ".##..",
        ".....",
    ],
    "k": [
        "#....",
        "#....",
        "#..#.",
        "#.#..",
        "##...",
        "#.#..",
        "#..#.",
        ".....",
        ".....",
    ],
    "l": [
        ".##..",
        "..#..",
        "..#..",
        "..#..",
        "..#..",
        "..#..",
        ".###.",
        ".....",
        ".....",
    ],
    "m": [
        ".....",
        ".....",
        "##.#.",
        "#.#.#",
        "#.#.#",
        "#...#",
        "#...#",
        ".....",
        ".....",
    ],
    "n": [
        ".....",
        ".....",
        "####.",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        ".....",
        ".....",
    ],
    "o": [
        ".....",
        ".....",
        ".###.",
        "#...#",
        "#...#",
        "#...#",
        ".###.",
        ".....",
        ".....",
    ],
    "p": [
        ".....",
        ".....",
        "####.",
        "#...#",
        "#...#",
        "####.",
        "#....",
        "#....",
        ".....",
    ],
    "q": [
        ".....",
        ".....",
        ".####",
        "#...#",
        "#...#",
        ".####",
        "....#",
        "....#",
        ".....",
    ],
    "r": [
        ".....",
        ".....",
        "#.##.",
        "##..#",
        "#....",
        "#....",
        "#....",
        ".....",
        ".....",
    ],
    "s": [
        ".....",
        ".....",
        ".####",
        "#....",
        ".###.",
        "....#",
        "####.",
        ".....",
        ".....",
    ],
    "t": [
        ".#...",
        ".#...",
        "####.",
        ".#...",
        ".#...",
        ".#...",
        "..###",
        ".....",
        ".....",
    ],
    "u": [
        ".....",
        ".....",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        ".####",
        ".....",
        ".....",
    ],
    "v": [
        ".....",
        ".....",
        "#...#",
        "#...#",
        ".#.#.",
        ".#.#.",
        "..#..",
        ".....",
        ".....",
    ],
    "w": [
        ".....",
        ".....",
        "#...#",
        "#...#",
        "#.#.#",
        "#.#.#",
        ".#.#.",
        ".....",
        ".....",
    ],
    "x": [
        ".....",
        ".....",
        "#...#",
        ".#.#.",
        "..#..",
        ".#.#.",
        "#...#",
        ".....",
        ".....",
    ],
    "y": [
        ".....",
        ".....",
        "#...#",
        "#...#",
        "#...#",
        ".####",
        "....#",
        ".###.",
        ".....",
    ],
    "z": [
        ".....",
        ".....",
        "#####",
        "...#.",
        "..#..",
        ".#...",
        "#####",
        ".....",
        ".....",
    ],
    "0": [
        ".###.",
        "#..##",
        "#.#.#",
        "#.#.#",
        "##..#",
        "#...#",
        ".###.",
        ".....",
        ".....",
    ],
    "1": [
        "..#..",
        ".##..",
        "..#..",
        "..#..",
        "..#..",
        "..#..",
        ".###.",
        ".....",
        ".....",
    ],
    "2": [
        ".###.",
        "#...#",
        "....#",
        "..##.",
        ".#...",
        "#....",
        "#####",
        ".....",
        ".....",
    ],
    "3": [
        "####.",
        "....#",
        "....#",
        ".###.",
        "....#",
        "....#",
        "####.",
        ".....",
        ".....",
    ],
    "4": [
        "...#.",
        "..##.",
        ".#.#.",
        "#..#.",
        "#####",
        "...#.",
        "...#.",
        ".....",
        ".....",
    ],
    "5": [
        "#####",
        "#....",
        "####.",
        "....#",
        "....#",
        "#...#",
        ".###.",
        ".....",
        ".....",
    ],
    "6": [
        ".###.",
        "#....",
        "####.",
        "#...#",
        "#...#",
        "#...#",
        ".###.",
        ".....",
        ".....",
    ],
    "7": [
        "#####",
        "....#",
        "...#.",
        "..#..",
        ".#...",
        ".#...",
        ".#...",
        ".....",
        ".....",
    ],
    "8": [
        ".###.",
        "#...#",
        "#...#",
        ".###.",
        "#...#",
        "#...#",
        ".###.",
        ".....",
        ".....",
    ],
    "9": [
        ".###.",
        "#...#",
        "#...#",
        ".####",
        "....#",
        "....#",
        ".###.",
        ".....",
        ".....",
    ],
    "!": [
        "..#..",
        "..#..",
        "..#..",
        "..#..",
        "..#..",
        ".....",
        "..#..",
        ".....",
        ".....",
    ],
    ".": [
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
        "..#..",
        ".....",
        ".....",
    ],
    ",": [
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
        "..#..",
        ".#...",
        ".....",
    ],
    ":": [
        ".....",
        ".....",
        "..#..",
        ".....",
        ".....",
        "..#..",
        ".....",
        ".....",
        ".....",
    ],
    ";": [
        ".....",
        ".....",
        "..#..",
        ".....",
        ".....",
        "..#..",
        ".#...",
        ".....",
        ".....",
    ],
    "-": [
        ".....",
        ".....",
        ".....",
        "#####",
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
    ],
    "_": [
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
        ".....",
        "#####",
        ".....",
    ],
    "+": [
        ".....",
        "..#..",
        "..#..",
        "#####",
        "..#..",
        "..#..",
        ".....",
        ".....",
        ".....",
    ],
    "=": [
        ".....",
        ".....",
        "#####",
        ".....",
        "#####",
        ".....",
        ".....",
        ".....",
        ".....",
    ],
    "/": [
        "....#",
        "...#.",
        "...#.",
        "..#..",
        ".#...",
        ".#...",
        "#....",
        ".....",
        ".....",
    ],
    "(": [
        "...#.",
        "..#..",
        ".#...",
        ".#...",
        ".#...",
        "..#..",
        "...#.",
        ".....",
        ".....",
    ],
    ")": [
        ".#...",
        "..#..",
        "...#.",
        "...#.",
        "...#.",
        "..#..",
        ".#...",
        ".....",
        ".....",
    ],
    "[": [
        ".###.",
        ".#...",
        ".#...",
        ".#...",
        ".#...",
        ".#...",
        ".###.",
        ".....",
        ".....",
    ],
    "]": [
        ".###.",
        "...#.",
        "...#.",
        "...#.",
        "...#.",
        "...#.",
        ".###.",
        ".....",
        ".....",
    ],
    "{": [
        "..##.",
        ".#...",
        ".#...",
        "#....",
        ".#...",
        ".#...",
        "..##.",
        ".....",
        ".....",
    ],
    "}": [
        ".##..",
        "...#.",
        "...#.",
        "....#",
        "...#.",
        "...#.",
        ".##..",
        ".....",
        ".....",
    ],
    "<": [
        "...#.",
        "..#..",
        ".#...",
        "#....",
        ".#...",
        "..#..",
        "...#.",
        ".....",
        ".....",
    ],
    ">": [
        ".#...",
        "..#..",
        "...#.",
        "....#",
        "...#.",
        "..#..",
        ".#...",
        ".....",
        ".....",
    ],
}


def bitmap_to_contours(filled_pixels: set[tuple[int, int]], unit: int) -> list[list[tuple[int, int]]]:
    """Trace exact CW-outer / CCW-hole orthogonal polygon contours from filled pixels.

    Each pixel (px, py) occupies [px*unit, (px+1)*unit] x [py*unit, (py+1)*unit]
    in Y-up font coordinates. Adjacent pixels merge cleanly with zero overlapping
    edges. Collinear vertices are simplified so every contour is minimal.
    """
    if not filled_pixels:
        return []

    # Build directed boundary edges in clockwise order around filled region (Y-up):
    #   Top:    (x, y+1) -> (x+1, y+1)
    #   Right:  (x+1, y+1) -> (x+1, y)
    #   Bottom: (x+1, y) -> (x, y)
    #   Left:   (x, y) -> (x, y+1)
    outgoing: dict[tuple[int, int], list[tuple[int, int]]] = {}

    def add_edge(a: tuple[int, int], b: tuple[int, int]) -> None:
        outgoing.setdefault(a, []).append(b)

    for px, py in sorted(filled_pixels):
        if (px, py + 1) not in filled_pixels:
            add_edge((px, py + 1), (px + 1, py + 1))
        if (px + 1, py) not in filled_pixels:
            add_edge((px + 1, py + 1), (px + 1, py))
        if (px, py - 1) not in filled_pixels:
            add_edge((px + 1, py), (px, py))
        if (px - 1, py) not in filled_pixels:
            add_edge((px, py), (px, py + 1))

    # Trace closed loops; at 4-way saddle vertices (2 outgoing edges), take the
    # right-most turn relative to incoming direction so loops never self-intersect.
    def right_turn_rank(in_dx: int, in_dy: int, out_dx: int, out_dy: int) -> int:
        # Cross product in Y-up: in x out = in_dx*out_dy - in_dy*out_dx
        # Right turn has cross < 0 (preferred: keeps filled pixels on right).
        cross = in_dx * out_dy - in_dy * out_dx
        if cross < 0:
            return 0  # right turn
        if cross == 0:
            return 1  # straight
        return 2  # left turn

    contours: list[list[tuple[int, int]]] = []
    for start in sorted(outgoing.keys()):
        while outgoing.get(start):
            nxt = outgoing[start].pop(0)
            loop = [start]
            prev = start
            cur = nxt
            while cur != start:
                loop.append(cur)
                cands = outgoing[cur]
                if len(cands) == 1:
                    chosen = cands.pop(0)
                else:
                    in_dx = cur[0] - prev[0]
                    in_dy = cur[1] - prev[1]
                    cands.sort(key=lambda pt: right_turn_rank(in_dx, in_dy, pt[0] - cur[0], pt[1] - cur[1]))
                    chosen = cands.pop(0)
                prev = cur
                cur = chosen

            # Simplify collinear consecutive points
            simplified: list[tuple[int, int]] = []
            n = len(loop)
            for i in range(n):
                p0 = loop[(i - 1) % n]
                p1 = loop[i]
                p2 = loop[(i + 1) % n]
                d1x, d1y = p1[0] - p0[0], p1[1] - p0[1]
                d2x, d2y = p2[0] - p1[0], p2[1] - p1[1]
                if d1x * d2y != d1y * d2x:
                    simplified.append((p1[0] * unit, p1[1] * unit))
            if len(simplified) >= 3:
                contours.append(simplified)

    return contours


def rows_to_pixels(rows: list[str], retina_2x: bool = False) -> set[tuple[int, int]]:
    """Convert 9x5 pattern rows to pixel coordinate set.

    Standard 6x10: x in [1..5], y in [-2..6] (1px = 100 FUnits).
    Retina 12x20:  2x upscaled into x in [2..11], y in [-4..13] (1px = 50 FUnits),
                   preserving exact 2px stems on a 12x20 pixel grid plus genuine
                   1px Retina corner bevels on convex outer corners / diagonal steps
                   so the true design grid is 20 cells/em (exact at 20 ppem, off-grid
                   at 10 ppem — matching Unbroken-Retina-Regular.ttf).
    """
    base: set[tuple[int, int]] = set()
    for r_idx, row in enumerate(rows):
        py = 6 - r_idx  # row 0 -> y=6, row 6 -> y=0, row 8 -> y=-2
        for c_idx, ch in enumerate(row):
            if ch == "#":
                px = 1 + c_idx  # col 0 -> x=1 (1px left side bearing)
                base.add((px, py))

    if not retina_2x:
        return base

    pixels: set[tuple[int, int]] = set()
    for px, py in base:
        pixels.add((2 * px, 2 * py))
        pixels.add((2 * px + 1, 2 * py))
        pixels.add((2 * px, 2 * py + 1))
        pixels.add((2 * px + 1, 2 * py + 1))

    # Add genuine 1px Retina inner diagonal fillets wherever two pixels touch
    # diagonally without sharing an orthogonal neighbor (e.g. A, K, V, W, X, Z, /, o)
    for px, py in sorted(base):
        # Diagonal NE neighbor (px+1, py+1) with empty N and E
        if (px + 1, py + 1) in base and (px, py + 1) not in base and (px + 1, py) not in base:
            pixels.add((2 * px + 2, 2 * py + 1))
            pixels.add((2 * px + 1, 2 * py + 2))
        # Diagonal NW neighbor (px-1, py+1) with empty N and W
        if (px - 1, py + 1) in base and (px, py + 1) not in base and (px - 1, py) not in base:
            pixels.add((2 * px - 1, 2 * py + 1))
            pixels.add((2 * px, 2 * py + 2))
    return pixels


def encode_simple_glyph(contours: list[list[tuple[int, int]]]) -> tuple[bytes, int, int, int, int]:
    """Encode a TrueType simple glyph (`glyf` record) with 100% on-curve points."""
    if not contours:
        return b"", 0, 0, 0, 0

    all_pts = [pt for c in contours for pt in c]
    xmin = min(p[0] for p in all_pts)
    ymin = min(p[1] for p in all_pts)
    xmax = max(p[0] for p in all_pts)
    ymax = max(p[1] for p in all_pts)

    end_pts = []
    idx = -1
    for c in contours:
        idx += len(c)
        end_pts.append(idx)

    # Header: numberOfContours, xMin, yMin, xMax, yMax
    out = bytearray(struct.pack(">hhhhh", len(contours), xmin, ymin, xmax, ymax))
    for ep in end_pts:
        out.extend(struct.pack(">H", ep))
    # instructionLength = 0 (no hinting bytecode)
    out.extend(struct.pack(">H", 0))

    # Flags: bit 0 = ON_CURVE (1), using 16-bit signed deltas (simple & unambiguous)
    flags = bytes([0x01] * len(all_pts))
    out.extend(flags)

    # X deltas (int16)
    prev_x = 0
    for x, _ in all_pts:
        out.extend(struct.pack(">h", x - prev_x))
        prev_x = x

    # Y deltas (int16)
    prev_y = 0
    for _, y in all_pts:
        out.extend(struct.pack(">h", y - prev_y))
        prev_y = y

    # Pad to 4-byte alignment
    while len(out) % 4 != 0:
        out.append(0)

    return bytes(out), xmin, ymin, xmax, ymax


def table_checksum(data: bytes) -> int:
    padded = data + b"\x00" * ((4 - len(data) % 4) % 4)
    total = 0
    for i in range(0, len(padded), 4):
        total = (total + struct.unpack(">I", padded[i : i + 4])[0]) & 0xFFFFFFFF
    return total


def build_name_table(family: str, subfamily: str, ps_name: str, full_name: str) -> bytes:
    records = [
        (0, "Public Domain / CC0 — Clearstem pixel-aligned outline regression fixture"),
        (1, family),
        (2, subfamily),
        (3, f"Clearstem:{ps_name}:1.000"),
        (4, full_name),
        (5, "Version 1.000"),
        (6, ps_name),
    ]
    entries = []
    str_data = bytearray()
    for name_id, text in records:
        # Platform 3 (Windows), Encoding 1 (Unicode BMP), Language 0x0409 (en-US)
        enc = text.encode("utf-16-be")
        entries.append((3, 1, 0x0409, name_id, len(enc), len(str_data)))
        str_data.extend(enc)
    entries.sort()
    header = struct.pack(">HHH", 0, len(entries), 6 + len(entries) * 12)
    recs = b"".join(struct.pack(">HHHHHH", *e) for e in entries)
    return header + recs + bytes(str_data)


def build_cmap_format4(char_to_gid: dict[int, int]) -> bytes:
    # Build contiguous segments for format 4
    codes = sorted(char_to_gid.keys())
    segs: list[tuple[int, int, int]] = []  # (start, end, delta)
    for cp in codes:
        gid = char_to_gid[cp]
        delta = (gid - cp) & 0xFFFF
        if segs and cp == segs[-1][1] + 1 and delta == segs[-1][2]:
            s0, _, d0 = segs[-1]
            segs[-1] = (s0, cp, d0)
        else:
            segs.append((cp, cp, delta))
    segs.append((0xFFFF, 0xFFFF, 1))

    seg_count = len(segs)
    seg_count_x2 = seg_count * 2
    search_range = 2 * (1 << int(math.floor(math.log2(seg_count))))
    entry_selector = int(math.floor(math.log2(seg_count)))
    range_shift = seg_count_x2 - search_range

    end_codes = b"".join(struct.pack(">H", s[1]) for s in segs)
    start_codes = b"".join(struct.pack(">H", s[0]) for s in segs)
    id_deltas = b"".join(struct.pack(">H", s[2]) for s in segs)
    id_range_offsets = b"".join(struct.pack(">H", 0) for _ in segs)

    subtable = (
        struct.pack(">HHHHHHH", 4, 14 + 2 + 8 * seg_count, 0, seg_count_x2, search_range, entry_selector, range_shift)
        + end_codes
        + struct.pack(">H", 0)
        + start_codes
        + id_deltas
        + id_range_offsets
    )
    # cmap header: version=0, numTables=1, platform=3, encoding=1, offset=12
    return struct.pack(">HH", 0, 1) + struct.pack(">HHI", 3, 1, 12) + subtable


def build_ttf(
    out_path: str,
    family: str,
    ps_name: str,
    unit: int,
    retina_2x: bool,
) -> str:
    upem = 1000
    ascender = 800
    descender = -200
    advance = 600

    # Glyph 0 = .notdef (5x7 hollow box on exact pixel grid)
    notdef_rows = [
        "#####",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        "#...#",
        "#####",
        ".....",
        ".....",
    ]
    glyph_order: list[tuple[int | None, list[str]]] = [(None, notdef_rows)]
    for ch in sorted(GLYPHS_6X10.keys(), key=ord):
        glyph_order.append((ord(ch), GLYPHS_6X10[ch]))

    glyf_data = bytearray()
    loca_offsets: list[int] = []
    hmtx_entries: list[tuple[int, int]] = []
    char_to_gid: dict[int, int] = {}

    font_xmin, font_ymin, font_xmax, font_ymax = 32767, 32767, -32768, -32768
    max_pts = 0
    max_contours = 0

    for gid, (cp, rows) in enumerate(glyph_order):
        if cp is not None:
            char_to_gid[cp] = gid
        pix = rows_to_pixels(rows, retina_2x=retina_2x)
        contours = bitmap_to_contours(pix, unit=unit)
        rec, xmin, ymin, xmax, ymax = encode_simple_glyph(contours)
        loca_offsets.append(len(glyf_data))
        glyf_data.extend(rec)
        lsb = xmin if rec else 0
        hmtx_entries.append((advance, lsb))
        if rec:
            font_xmin = min(font_xmin, xmin)
            font_ymin = min(font_ymin, ymin)
            font_xmax = max(font_xmax, xmax)
            font_ymax = max(font_ymax, ymax)
            max_pts = max(max_pts, sum(len(c) for c in contours))
            max_contours = max(max_contours, len(contours))

    loca_offsets.append(len(glyf_data))
    num_glyphs = len(glyph_order)

    # Assemble tables
    loca_table = b"".join(struct.pack(">I", off) for off in loca_offsets)
    hmtx_table = b"".join(struct.pack(">Hh", adv, lsb) for adv, lsb in hmtx_entries)
    cmap_table = build_cmap_format4(char_to_gid)
    name_table = build_name_table(family, "Regular", ps_name, f"{family} Regular")

    # head (54 bytes, fixed timestamps = 0 for byte-for-byte determinism)
    head_table = bytearray(
        struct.pack(
            ">IIIIHHQQhhhhHHhhh",
            0x00010000,  # version 1.0
            0x00010000,  # fontRevision 1.0
            0,           # checkSumAdjustment (filled below)
            0x5F0F3CF5,  # magicNumber
            0x000B,      # flags
            upem,
            0,           # created
            0,           # modified
            font_xmin,
            font_ymin,
            font_xmax,
            font_ymax,
            0,           # macStyle
            8,           # lowestRecPPEM
            2,           # fontDirectionHint
            1,           # indexToLocFormat = long (32-bit)
            0,           # glyphDataFormat
        )
    )

    # hhea (36 bytes: 4 + 16*2)
    hhea_table = struct.pack(
        ">IhhhHhhhhhhhhhhhH",
        0x00010000,
        ascender,
        descender,
        0,           # lineGap
        advance,     # advanceWidthMax
        font_xmin,   # minLeftSideBearing
        advance - font_xmax,  # minRightSideBearing
        font_xmax,   # xMaxExtent
        1, 0, 0,     # caretSlopeRise, Run, Offset
        0, 0, 0, 0,  # reserved
        0,           # metricDataFormat
        num_glyphs,
    )

    # maxp version 1.0 (32 bytes)
    maxp_table = struct.pack(
        ">IHHHHHHHHHHHHHH",
        0x00010000,
        num_glyphs,
        max_pts,
        max_contours,
        0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0,
    )

    # OS/2 version 4 (96 bytes)
    panose = bytes([2, 0, 5, 9, 0, 0, 0, 0, 0, 0])  # monospaced
    os2_table = (
        struct.pack(
            ">HhHHhhhhhhhhhhh",
            4,           # version
            advance,     # xAvgCharWidth
            400,         # usWeightClass (Regular)
            5,           # usWidthClass (Medium)
            0,           # fsType (installable)
            600, 600, 0, 100,  # subscript
            600, 600, 0, 400,  # superscript
            100, 300,          # strikeout
        )
        + struct.pack(">h", 0)  # sFamilyClass
        + panose
        + struct.pack(">IIII", 1, 0, 0, 0)  # ulUnicodeRange (Basic Latin)
        + b"CLST"                           # achVendID
        + struct.pack(
            ">HHHhhhHHIIhhHHH",
            0x0040,      # fsSelection (REGULAR)
            0x0020,      # usFirstCharIndex
            0x007E,      # usLastCharIndex
            ascender,
            descender,
            0,           # sTypoLineGap
            ascender,    # usWinAscent
            -descender,  # usWinDescent
            1, 0,        # ulCodePageRange
            500,         # sxHeight
            700,         # sCapHeight
            0,           # usDefaultChar
            0x0020,      # usBreakChar
            0,           # usMaxContext
        )
    )

    # post version 3.0 (no glyph names, 32 bytes)
    post_table = struct.pack(
        ">IIhhIIIII",
        0x00030000,
        0,       # italicAngle
        -100,    # underlinePosition
        100,     # underlineThickness
        1,       # isFixedPitch = True
        0, 0, 0, 0,
    )

    # gasp version 1 (1 range: all sizes grayscale + symmetric)
    gasp_table = struct.pack(">HHHH", 1, 1, 0xFFFF, 0x000F)

    tables = {
        "OS/2": os2_table,
        "cmap": cmap_table,
        "gasp": gasp_table,
        "glyf": bytes(glyf_data),
        "head": bytes(head_table),
        "hhea": hhea_table,
        "hmtx": hmtx_table,
        "loca": loca_table,
        "maxp": maxp_table,
        "name": name_table,
        "post": post_table,
    }

    sorted_tags = sorted(tables.keys())
    num_tables = len(sorted_tags)
    entry_sel = int(math.floor(math.log2(num_tables)))
    search_rng = (1 << entry_sel) * 16
    rng_shift = num_tables * 16 - search_rng

    offset = 12 + num_tables * 16
    directory = bytearray(struct.pack(">IHHHH", 0x00010000, num_tables, search_rng, entry_sel, rng_shift))
    body = bytearray()
    head_offset = 0

    for tag in sorted_tags:
        tdata = tables[tag]
        if tag == "head":
            head_offset = offset
        csum = table_checksum(tdata)
        directory.extend(tag.encode("ascii"))
        directory.extend(struct.pack(">III", csum, offset, len(tdata)))
        body.extend(tdata)
        pad = (4 - len(tdata) % 4) % 4
        body.extend(b"\x00" * pad)
        offset += len(tdata) + pad

    font_bytes = bytearray(directory + body)
    total_csum = table_checksum(bytes(font_bytes))
    adj = (0xB1B0AFBA - total_csum) & 0xFFFFFFFF
    struct.pack_into(">I", font_bytes, head_offset + 8, adj)

    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    with open(out_path, "wb") as f:
        f.write(font_bytes)

    digest = hashlib.sha256(font_bytes).hexdigest()
    print(f"Generated {os.path.relpath(out_path, BASE_DIR):40s} ({len(font_bytes):5d} B, glyphs={num_glyphs}, sha256={digest[:16]}...)")
    return digest


def main() -> int:
    os.makedirs(FIXTURES_DIR, exist_ok=True)
    build_ttf(
        os.path.join(FIXTURES_DIR, "SyntheticPixel6x10.ttf"),
        family="Synthetic Pixel 6x10",
        ps_name="SyntheticPixel6x10-Regular",
        unit=100,
        retina_2x=False,
    )
    build_ttf(
        os.path.join(FIXTURES_DIR, "SyntheticPixel12x20Retina.ttf"),
        family="Synthetic Pixel 12x20 Retina",
        ps_name="SyntheticPixel12x20Retina-Regular",
        unit=50,
        retina_2x=True,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
