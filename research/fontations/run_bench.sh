#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "$0")" && pwd)"
CORPUS_DIR="$(cd "$DIR/../font-corpus" && pwd)"
BUILD_DIR="$DIR/.build"
RESULTS_DIR="$DIR/results"
FT_LD="${CLEARSTEM_LD_LIBRARY_PATH:-/home/dj/.t3/scratch/2026-12-25-hm-i-want-a-safari-4dc47dd4/clearstem-v2-work/ft-build}"

mkdir -p "$BUILD_DIR" "$RESULTS_DIR"

echo "==> 1. Compiling C helpers (HarfBuzz glyph dumper + FreeType isolation helper)"
gcc -O2 -Wall -Wextra "$DIR/tools/dump_shaped_glyphs.c" -o "$BUILD_DIR/dump_shaped_glyphs" \
    $(pkg-config --cflags --libs freetype2 harfbuzz) -lm
gcc -O2 -Wall -Wextra "$DIR/tools/ft_iso_helper.c" -o "$BUILD_DIR/ft_iso_helper" \
    $(pkg-config --cflags --libs freetype2) -lm

echo "==> 2. Emitting exact HarfBuzz-shaped glyph IDs for the 69-face manifest"
LD_LIBRARY_PATH="$FT_LD" "$BUILD_DIR/dump_shaped_glyphs" \
    "$CORPUS_DIR/results/manifest.tsv" \
    "$RESULTS_DIR/shaped_glyphs.tsv"

echo "==> 3. Running Skrifa glyph-cache, subpixel-phase & scratch unit tests and building release binary (offline)"
(cd "$DIR/harness" && cargo test --offline && cargo build --release --offline)
BIN="$DIR/harness/target/release/fontations-bench"

echo "==> 4. Running 69-face Skrifa benchmark (4 canonical modes + safeguarded scratch)"
"$BIN" bench \
    "$RESULTS_DIR/shaped_glyphs.tsv" \
    "$RESULTS_DIR/skrifa_summary.csv" \
    "$RESULTS_DIR/skrifa_ppem.csv" \
    "$RESULTS_DIR/skrifa_safeguard_summary.csv"

echo "==> 4b. Running 69-face reusable-scratch latency & bit-exact equivalence benchmark"
"$BIN" bench-scratch \
    "$RESULTS_DIR/shaped_glyphs.tsv" \
    "$RESULTS_DIR/skrifa_scratch_bench.csv"

if [ -f "$RESULTS_DIR/heldout_manifest.tsv" ]; then
    echo "==> 4c. Running 25-face strictly disjoint held-out unseen font validation"
    LD_LIBRARY_PATH="$FT_LD" "$BUILD_DIR/dump_shaped_glyphs" \
        "$RESULTS_DIR/heldout_manifest.tsv" \
        "$RESULTS_DIR/heldout_shaped_glyphs.tsv"
    "$BIN" heldout \
        "$RESULTS_DIR/heldout_shaped_glyphs.tsv" \
        "$RESULTS_DIR/heldout_validation.csv"
fi

echo "==> 5. Running Scaler vs Rasterizer vs SkMaskGamma isolation experiment"
"$BIN" isolate \
    "$RESULTS_DIR/shaped_glyphs.tsv" \
    "$BUILD_DIR/ft_iso_helper" \
    "$FT_LD" \
    "$RESULTS_DIR/scaler_vs_rasterizer.csv"

echo "==> 6. Running Variable wght / CFF2 / Color / Tricky font edge-case verification"
"$BIN" edge-cases \
    "$RESULTS_DIR/shaped_glyphs.tsv" \
    "$RESULTS_DIR/edge_cases.csv"

echo "==> 7. Rendering same-font pixel comparison grid PNG"
"$BIN" render-grid \
    "$RESULTS_DIR/shaped_glyphs.tsv" \
    "$BUILD_DIR/ft_iso_helper" \
    "$FT_LD" \
    "$RESULTS_DIR/same_font_pixel_grid.png"

echo "==> 8. Merging FreeType + Skrifa CSVs and rendering engine comparison chart"
python3 "$DIR/plot_results.py" \
    --ft-summary "$CORPUS_DIR/results/corpus_summary.csv" \
    --skrifa-summary "$RESULTS_DIR/skrifa_summary.csv" \
    --safeguard-summary "$RESULTS_DIR/skrifa_safeguard_summary.csv" \
    --out-combined "$RESULTS_DIR/combined_comparison.csv" \
    --out-chart "$RESULTS_DIR/engine_comparison_chart.png"

echo "==> Done. All results written to $RESULTS_DIR"
