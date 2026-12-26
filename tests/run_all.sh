#!/usr/bin/env bash
set -euo pipefail

# Build and run the full Clearstem v2 test & benchmark suite.
# Optionally set CLEARSTEM_LD_LIBRARY_PATH to test locally built libraries
# before installing them system-wide.

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

if [[ -n "${CLEARSTEM_LD_LIBRARY_PATH:-}" ]]; then
  export LD_LIBRARY_PATH="${CLEARSTEM_LD_LIBRARY_PATH}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi

echo "==> Compiling test suite"
cc -O2 -Wall -Wextra "$DIR/test_freetype.c" $(pkg-config --cflags --libs freetype2) -o "$OUT/test_freetype"
cc -O2 -Wall -Wextra "$DIR/test_coverage_parity.c" $(pkg-config --cflags --libs cairo) -lm -o "$OUT/test_coverage_parity"
cc -O2 -Wall -Wextra "$DIR/test_gtk4_gsk.c" $(pkg-config --cflags --libs gtk4 pangocairo) -lm -o "$OUT/test_gtk4_gsk"
cc -O2 -Wall -Wextra "$DIR/bench_clearstem.c" $(pkg-config --cflags --libs freetype2 cairo pangocairo gtk4) -lm -o "$OUT/bench_clearstem"

echo ""
echo "==> Running test_freetype"
"$OUT/test_freetype"

echo ""
echo "==> Running test_coverage_parity"
"$OUT/test_coverage_parity"

echo ""
echo "==> Running test_gtk4_gsk"
"$OUT/test_gtk4_gsk"

if [[ "${1:-}" == "--bench" ]]; then
  echo ""
  echo "==> Running bench_clearstem"
  "$OUT/bench_clearstem"
fi
