#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
: "${FONTS:?font folder}" "${REF:?pinned PR 10 checkout}" "${LD_LIBRARY_PATH:?local builds}"
tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
export CLEARSTEM_TEST_FONT="$FONTS/InterVariable.ttf"
(
    export HOME="$tmp" XDG_CONFIG_HOME="$tmp/.config" XDG_CURRENT_DESKTOP=KDE
    mkdir -p "$tmp/bin" "$XDG_CONFIG_HOME"/{gtk-4.0,fontconfig/conf.d,hypr}
    ln -s /usr/bin/true "$tmp/bin/systemctl"
    ln -s /usr/bin/true "$tmp/bin/hyprctl"
    export PATH="$tmp/bin:$PATH"
    echo '[General]' > "$XDG_CONFIG_HOME/kdeglobals"
    echo 'gtk-font-name=Custom 12' > "$XDG_CONFIG_HOME/gtk-4.0/settings.ini"
    echo '<fontconfig/>' > "$XDG_CONFIG_HOME/fontconfig/conf.d/60-clearstem.conf"
    touch "$XDG_CONFIG_HOME/hypr/hyprland.lua"
    sha256sum "$XDG_CONFIG_HOME"/{kdeglobals,gtk-4.0/settings.ini,fontconfig/conf.d/60-clearstem.conf} > "$tmp/original"
    ../../scripts/setup-desktop.sh --desktop kde --preset macos
    sha256sum -c "$tmp/original"
    grep -qx CLEARSTEM_SMOOTHING=1 "$XDG_CONFIG_HOME/environment.d/10-clearstem.conf"
    for v in -1 3 nan 2.01 0.0123 '1;false'; do
        if ../../bin/clearstem preset macos "$v" 2>/dev/null; then exit 1; fi
    done
    ../../bin/clearstem preset macos 0.5
    . "$XDG_CONFIG_HOME/plasma-workspace/env/10-clearstem.sh"
    [[ $CLEARSTEM_MODE == macos && $CLEARSTEM_SMOOTHING == 0.5 && $CLEARSTEM_DARKEN == 0 && $CLEARSTEM_GTK_GAMMA == 0 ]]
    grep -q 'CLEARSTEM_SMOOTHING", "0.5"' "$XDG_CONFIG_HOME/hypr/hyprland.lua"
    ../../bin/clearstem preset coretext
    grep -qx CLEARSTEM_MODE=coretext "$XDG_CONFIG_HOME/environment.d/10-clearstem.conf"
)
unset CLEARSTEM_MODE CLEARSTEM_DARKEN CLEARSTEM_CAIRO_GAMMA CLEARSTEM_GTK_GAMMA CLEARSTEM_FT_GAMMA
unset FREETYPE_PROPERTIES CAIRO_MACOS_GAMMA FREETYPE_MACOS_DARKEN FREETYPE_MACOS_GAMMA
cc -Wall -O2 verify.c -L"${LD_LIBRARY_PATH%%:*}" -l:libfreetype.so.6 $(pkg-config --cflags --libs freetype2) -lm -o "$tmp/verify"
for v in 0 0.5 1 2; do
    CLEARSTEM_MODE=macos CLEARSTEM_SMOOTHING=$v "$tmp/verify" "$CLEARSTEM_TEST_FONT" \
        "$FONTS/SourceSerif4-Regular.otf" "$REF"/research/pixel-aligned-fonts/fixtures/*.ttf
done
../../tests/run_all.sh --strict
cargo test --manifest-path ../../rust/clearstem/Cargo.toml --all-features
