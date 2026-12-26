#!/usr/bin/env bash
set -euo pipefail

# Reproducibly renders docs/modes-comparison.png (same font 'Inter', 4 Clearstem modes + 4x zoom).
# Optionally set CLEARSTEM_LD_LIBRARY_PATH to test locally built libraries before installing.

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_PNG="${1:-$ROOT/docs/modes-comparison.png}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

cc -O2 -Wall -Wextra "$ROOT/tests/render_mode_sample.c" -o "$WORK/render_mode_sample" \
  $(pkg-config --cflags --libs pangocairo cairo freetype2)

run_mode() {
  if [[ -n "${CLEARSTEM_LD_LIBRARY_PATH:-}" ]]; then
    LD_LIBRARY_PATH="$CLEARSTEM_LD_LIBRARY_PATH${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" "$@"
  else
    "$@"
  fi
}

run_mode env FREETYPE_PROPERTIES="truetype:no-stem-darkening=1" \
  CLEARSTEM_MODE=stock CLEARSTEM_CAIRO_GAMMA= CLEARSTEM_DARKEN= \
  "$WORK/render_mode_sample" "$WORK/stock.png" \
  "1. Stock Linux (stock)" "Naive sRGB blending · No stem darkening"

run_mode env FREETYPE_PROPERTIES="truetype:no-stem-darkening=1" \
  CLEARSTEM_MODE=accurate CLEARSTEM_CAIRO_GAMMA= CLEARSTEM_DARKEN= \
  "$WORK/render_mode_sample" "$WORK/accurate.png" \
  "2. Physically Accurate (accurate)" "IEC 61966-2-1 linear-light (contrast 0.0) · No darkening"

run_mode env FREETYPE_PROPERTIES="truetype:no-stem-darkening=0" \
  CLEARSTEM_MODE=coretext CLEARSTEM_CAIRO_GAMMA= CLEARSTEM_DARKEN= \
  "$WORK/render_mode_sample" "$WORK/coretext.png" \
  "3. CoreText-like (coretext)" "Linear gamma 1.8 + contrast 0.25 + TT stem darkening"

run_mode env FREETYPE_PROPERTIES="truetype:no-stem-darkening=0" \
  CLEARSTEM_MODE=oled CLEARSTEM_CAIRO_GAMMA= CLEARSTEM_DARKEN= \
  "$WORK/render_mode_sample" "$WORK/oled.png" \
  "4. OLED Perceptual (oled)" "Perceptual 1.45 dark / 0.90 light anti-bloom + darkening"

mkdir -p "$(dirname "$OUT_PNG")"
run_mode "$WORK/render_mode_sample" --stitch "$OUT_PNG" \
  "$WORK/stock.png" "$WORK/accurate.png" "$WORK/coretext.png" "$WORK/oled.png"
