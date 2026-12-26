#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "$0")" && pwd)"
BUILD_DIR="$DIR/.build"
RESULTS_DIR="$DIR/results"
mkdir -p "$BUILD_DIR" "$RESULTS_DIR"

echo "==> 1. Building font corpus manifest from local system fonts"
python3 "$DIR/build_manifest.py" --out "$RESULTS_DIR/manifest.tsv"

echo "==> 2. Compiling corpus_bench.c (FreeType + HarfBuzz)"
gcc -O2 -Wall -Wextra "$DIR/corpus_bench.c" -o "$BUILD_DIR/corpus_bench" \
    $(pkg-config --cflags --libs freetype2 harfbuzz) -lm

echo "==> 3. Running 6-metric FreeType corpus sweep"
if [[ -n "${CLEARSTEM_LD_LIBRARY_PATH:-}" ]]; then
    LD_LIBRARY_PATH="$CLEARSTEM_LD_LIBRARY_PATH" \
    "$BUILD_DIR/corpus_bench" \
        "$RESULTS_DIR/manifest.tsv" \
        "$RESULTS_DIR/corpus_summary.csv" \
        "$RESULTS_DIR/corpus_ppem.csv"
else
    "$BUILD_DIR/corpus_bench" \
        "$RESULTS_DIR/manifest.tsv" \
        "$RESULTS_DIR/corpus_summary.csv" \
        "$RESULTS_DIR/corpus_ppem.csv"
fi

echo "==> 4. Rendering summary charts"
python3 "$DIR/plot_corpus.py" --summary "$RESULTS_DIR/corpus_summary.csv" --out-dir "$RESULTS_DIR"
echo "==> Done. Results written to $RESULTS_DIR"
