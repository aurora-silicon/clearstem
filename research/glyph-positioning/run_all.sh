#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BUILD_DIR="$DIR/.build"
mkdir -p "$BUILD_DIR" "$DIR/results"

FT_LIB="${CLEARSTEM_FT_LIB:-/home/dj/.t3/scratch/2026-12-25-hm-i-want-a-safari-4dc47dd4/clearstem-v2-work/ft-build}"
MANIFEST="${CLEARSTEM_MANIFEST:-$DIR/../font-corpus/results/manifest.tsv}"

echo "[1/5] Building and running 69-face FreeType/HarfBuzz positioning corpus benchmark..."
gcc -O2 -Wall -Wextra "$DIR/src/positioning_corpus_bench.c" -o "$BUILD_DIR/positioning_corpus_bench" \
    $(pkg-config --cflags --libs freetype2 harfbuzz) -lm
FREETYPE_PROPERTIES="" LD_LIBRARY_PATH="$FT_LIB" \
    "$BUILD_DIR/positioning_corpus_bench" "$MANIFEST" "$DIR/results"

echo "[2/5] Building and running live Pango 1.58.2 + Cairo 1.18.6 + GTK4 probe..."
gcc -O2 -Wall -Wextra "$DIR/src/probe_pango_gtk4.c" -o "$BUILD_DIR/probe_pango_gtk4" \
    $(pkg-config --cflags --libs gtk4 pangocairo pangoft2 fontconfig harfbuzz freetype2) -lm
FREETYPE_PROPERTIES="" "$BUILD_DIR/probe_pango_gtk4" \
    "$DIR/results/live_pango_gtk4_probe.csv" "$DIR/results/cairo_extent_clip_bug.csv"

echo "[3/5] Building and running live Qt 6 probe..."
g++ -O2 -fPIC -std=c++17 -Wall -Wextra "$DIR/src/probe_qt6.cpp" -o "$BUILD_DIR/probe_qt6" \
    $(pkg-config --cflags --libs Qt6Gui Qt6Core harfbuzz freetype2) -lm
FREETYPE_PROPERTIES="" QT_QPA_PLATFORM=offscreen "$BUILD_DIR/probe_qt6" \
    "$DIR/results/live_qt6_probe.csv"

echo "[4/5] Running live headless Chromium probe..."
python3 "$DIR/src/probe_chromium.py" "$DIR/results/live_chromium_probe.csv"

echo "[5/5] Generating charts..."
python3 "$DIR/plot_positioning.py"
echo "All positioning benchmarks and charts completed in $DIR/results"
