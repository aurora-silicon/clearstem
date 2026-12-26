#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "$0")" && pwd)"
FONTS_DIR="${1:-$DIR/.fonts}"
RESULTS_DIR="$DIR/results"
mkdir -p "$FONTS_DIR" "$RESULTS_DIR"

echo "==> 1. Fetching, verifying, and surgically patching IBM Plex Sans TTFs"
python3 "$DIR/fetch_and_patch.py" --out-dir "$FONTS_DIR"

echo "==> 2. Compiling plex_sweep.c"
gcc -O2 -Wall -Wextra "$DIR/plex_sweep.c" -o "$FONTS_DIR/plex_sweep" \
    $(pkg-config --cflags --libs freetype2 cairo) -lm

echo "==> 3. Running 6-32 ppem FreeType sweep"
if [[ -n "${CLEARSTEM_LD_LIBRARY_PATH:-}" ]]; then
    LD_LIBRARY_PATH="$CLEARSTEM_LD_LIBRARY_PATH" \
    "$FONTS_DIR/plex_sweep" \
        "$FONTS_DIR/IBMPlexSans-Regular-v2.0.0.ttf" \
        "$FONTS_DIR/IBMPlexSans-Regular-v2.0.0-gasp000f.ttf" \
        "$FONTS_DIR/IBMPlexSans-Regular-1.3.6.ttf" \
        "$FONTS_DIR/IBMPlexSans-Regular-1.3.6-gasp000f.ttf" \
        "$RESULTS_DIR/sweep_v2.0.0.csv" \
        "$RESULTS_DIR/sweep_1.3.6.csv" \
        "$RESULTS_DIR/plex_sweep_comparison.png" \
        "$RESULTS_DIR/normalized_ink_chart.png"
else
    "$FONTS_DIR/plex_sweep" \
        "$FONTS_DIR/IBMPlexSans-Regular-v2.0.0.ttf" \
        "$FONTS_DIR/IBMPlexSans-Regular-v2.0.0-gasp000f.ttf" \
        "$FONTS_DIR/IBMPlexSans-Regular-1.3.6.ttf" \
        "$FONTS_DIR/IBMPlexSans-Regular-1.3.6-gasp000f.ttf" \
        "$RESULTS_DIR/sweep_v2.0.0.csv" \
        "$RESULTS_DIR/sweep_1.3.6.csv" \
        "$RESULTS_DIR/plex_sweep_comparison.png" \
        "$RESULTS_DIR/normalized_ink_chart.png"
fi

echo "==> Done. Results in $RESULTS_DIR"
