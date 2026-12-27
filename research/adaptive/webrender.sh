#!/bin/bash
# Build the real Firefox glyph rasterizer in a disposable Cargo workspace.
set -euo pipefail
cd "$(dirname "$0")"
: "${FIREFOX_SRC:?Unpatched Firefox 162.0.2 source root}" "${FONTS:?font directory}" "${LD_LIBRARY_PATH:?patched library directory}"
tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
mkdir -p "$tmp/gfx/wr" "$tmp/probe/src"
cp -r "$FIREFOX_SRC"/gfx/wr/{peek-poke,webrender_api,wr_malloc_size_of,wr_glyph_rasterizer} "$tmp/gfx/wr/"
patch -d "$tmp" -Np1 < ../../patches/firefox/0001-clearstem-webrender.patch
cat > "$tmp/Cargo.toml" <<'TOML'
[workspace]
members = ["probe"]
resolver = "2"
[workspace.dependencies]
glean = "64"
gleam = "0.15"
TOML
cat > "$tmp/probe/Cargo.toml" <<'TOML'
[package]
name = "wr_probe"
version = "0.1.0"
edition = "2021"
[dependencies]
api = { package = "webrender_api", path = "../gfx/wr/webrender_api" }
wr_glyph_rasterizer = { path = "../gfx/wr/wr_glyph_rasterizer" }
TOML
cp webrender.rs "$tmp/probe/src/main.rs"
export CARGO_TARGET_DIR="$tmp/target"
cargo build --manifest-path "$tmp/Cargo.toml" -p wr_probe
unset CLEARSTEM_DARKEN CLEARSTEM_FT_GAMMA FREETYPE_MACOS_GAMMA FREETYPE_MACOS_DARKEN
export CLEARSTEM_SMOOTHING=1
echo 'mode,ppem,gamma,foreground,cache_gray,advance,alpha_sum' > "$tmp/wr.csv"
for mode in stock coretext macos; do
    off=1
    if [[ $mode == coretext ]]; then off=0; fi
    CLEARSTEM_MODE="$mode" FREETYPE_PROPERTIES="truetype:no-stem-darkening=$off" \
        "$tmp/target/debug/wr_probe" "$FONTS/InterVariable.ttf" >> "$tmp/wr.csv"
done
python3 - "$tmp/wr.csv" <<'PY'
import csv, sys
rows = list(csv.DictReader(open(sys.argv[1])))
assert len(rows) == 54
for size in ('14','24.5','64'):
    group = [r for r in rows if r['ppem']==size]
    assert len({r['advance'] for r in group})==1
    def values(mode, gamma, field='alpha_sum'):
        return [int(r[field]) for r in group if r['mode']==mode and r['gamma']==gamma]
    assert len(set(values('stock','-1')))==1
    assert values('macos','-1','cache_gray')==[0,137,255]
    for mode in ('coretext','macos'):
        ink = values(mode,'-1')
        assert ink==values(mode,'180')
        if mode=='macos' and size=='64':
            assert ink[0]==ink[1]==ink[2]
        else:
            assert ink[0]<ink[1]<ink[2]
PY
cp "$tmp/wr.csv" results/webrender.csv
