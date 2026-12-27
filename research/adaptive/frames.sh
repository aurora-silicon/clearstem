#!/bin/bash
set -eu
cd "$(dirname "$0")"
exe=$(mktemp)
trap 'rm "$exe"' EXIT
cc -O2 frames.c $(pkg-config --cflags --libs gtk4) -o "$exe"
unset CLEARSTEM_CAIRO_GAMMA CLEARSTEM_GTK_GAMMA FREETYPE_PROPERTIES CLEARSTEM_DARKEN
export GDK_BACKEND=wayland CLEARSTEM_SMOOTHING=1
echo 'mode,polarity,output,renderer,scale,presentations,mean_interval_ms,intervals_over_25ms' > results/frames.csv
for mode in stock coretext macos; do
    for theme in light dark; do
        off=1
        if [[ $mode = coretext ]]; then off=0; fi
        CLEARSTEM_MODE="$mode" FREETYPE_PROPERTIES="truetype:no-stem-darkening=$off" \
            timeout 10 "$exe" "$theme" >> results/frames.csv
    done
done
