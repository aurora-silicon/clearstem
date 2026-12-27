#!/bin/bash
set -eu
cd "$(dirname "$0")"
: "${REF:?PR 10 worktree}" "${FONTS:?reference fonts}" "${LD_LIBRARY_PATH:?patched library directory}"
test "$(git -C "$REF" rev-parse HEAD)" = 665d9617a8fe39a45bb3f88b6c6b6891e17d3aa9
export MEASURE=$(mktemp)
trap 'rm "$MEASURE"' EXIT
cc -O2 -Wall -I"$REF/research/macos-parity" measure.c -L"${LD_LIBRARY_PATH%%:*}" -l:libfreetype.so.6 $(pkg-config --cflags --libs harfbuzz freetype2) -lm -o "$MEASURE"
CLEARSTEM_MODE=macos CLEARSTEM_SMOOTHING=1 python3 compare.py
