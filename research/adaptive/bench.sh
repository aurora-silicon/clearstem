#!/bin/bash
set -eu
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
cc -Wall -O2 bench.c $(pkg-config --cflags --libs cairo-ft) -lm -o "$tmp/bench"
unset CLEARSTEM_CAIRO_GAMMA CLEARSTEM_GTK_GAMMA FREETYPE_PROPERTIES CLEARSTEM_DARKEN
export CLEARSTEM_SMOOTHING=1
for run in {1..9}; do
    for colors in 1 5; do
        for mode in stock coretext macos; do
            off=1
            if [[ $mode == coretext ]]; then off=0; fi
            CLEARSTEM_MODE="$mode" FREETYPE_PROPERTIES="truetype:no-stem-darkening=$off" \
                "$tmp/bench" "$FONTS/InterVariable.ttf" "$colors"
        done
    done
done >"$tmp/samples"
python3 - "$tmp/samples" >results/bench.csv <<'PY'
import csv, statistics, sys
from collections import defaultdict
groups=defaultdict(list)
for mode, colors, *values in csv.reader(open(sys.argv[1])):
    groups[mode,colors].append(list(map(float,values)))
print("mode,colors,first_pass_us_per_glyph,warm_us_per_glyph,live_heap_delta_KiB")
for key,rows in groups.items():
    assert len(rows)==9
    print(*key,*map(statistics.median,zip(*rows)),sep=',')
PY
cc -O2 -Wall masks.c -L"${LD_LIBRARY_PATH%%:*}" -l:libfreetype.so.6 $(pkg-config --cflags --libs freetype2) -lm -o "$tmp/masks"
CLEARSTEM_MODE=macos "$tmp/masks" "$FONTS/InterVariable.ttf" > "$tmp/micro"
python3 - "$tmp/micro" >results/masks.csv <<'PY'
import csv, statistics, sys
from collections import defaultdict
groups=defaultdict(list)
for mode, colors, entries, nbytes, *values in csv.reader(open(sys.argv[1])):
    groups[mode,colors,entries,nbytes].append(list(map(float,values)))
print("model,colors,masks,A8_bytes,fill_us_per_request,read_us_per_request")
for key,rows in groups.items():
    assert len(rows)==10
    print(*key,*(round(statistics.median(x),4) for x in zip(*rows)),sep=',')
PY
