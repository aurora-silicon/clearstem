#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")" && pwd)"
BUILD_DIR="$ROOT_DIR/.build"
RES_DIR="$ROOT_DIR/results"
FT_CLEARSTEM="/home/dj/.t3/scratch/2026-12-25-hm-i-want-a-safari-4dc47dd4/clearstem-v2-work/ft-build"

mkdir -p "$BUILD_DIR" "$RES_DIR" "$BUILD_DIR/dumps_widgets" "$BUILD_DIR/dumps_quick"

cmake -S "$ROOT_DIR" -B "$BUILD_DIR" -DCMAKE_BUILD_TYPE=Release >/dev/null
cmake --build "$BUILD_DIR" -j"$(nproc)" >/dev/null

# Clean isolated environment helper: strip user's Clearstem/Qt overrides
CLEAN_ENV=(
    env
    -u CLEARSTEM_DARKEN
    -u FREETYPE_MACOS_DARKEN
    -u CLEARSTEM_FT_GAMMA
    -u FREETYPE_MACOS_GAMMA
    -u CLEARSTEM_CAIRO_GAMMA
    -u CLEARSTEM_GTK_GAMMA
    -u QT_QPA_PLATFORMTHEME
    -u QML_DISABLE_DISTANCEFIELD
    -u QSG_DISTANCEFIELD_ANTIALIASING
)

# Temporary fontconfig profiles for deterministic A8 (grayscale) and A32 (RGB LCD)
cat > "$BUILD_DIR/fc_gray.conf" << 'EOF'
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <include ignore_missing="no">/etc/fonts/fonts.conf</include>
  <match target="font">
    <edit name="antialias" mode="assign"><bool>true</bool></edit>
    <edit name="rgba" mode="assign"><const>none</const></edit>
    <edit name="lcdfilter" mode="assign"><const>lcdnone</const></edit>
    <edit name="autohint" mode="assign"><bool>false</bool></edit>
  </match>
</fontconfig>
EOF

cat > "$BUILD_DIR/fc_rgb.conf" << 'EOF'
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <include ignore_missing="no">/etc/fonts/fonts.conf</include>
  <match target="font">
    <edit name="antialias" mode="assign"><bool>true</bool></edit>
    <edit name="rgba" mode="assign"><const>rgb</const></edit>
    <edit name="lcdfilter" mode="assign"><const>lcddefault</const></edit>
    <edit name="autohint" mode="assign"><bool>false</bool></edit>
  </match>
</fontconfig>
EOF

FT_PROPS_STOCK="truetype:no-stem-darkening=1 cff:no-stem-darkening=1 autofitter:no-stem-darkening=1"
FT_PROPS_CLEARSTEM="truetype:no-stem-darkening=0 cff:no-stem-darkening=0 autofitter:no-stem-darkening=1"
FT_PROPS_CLEARSTEM_AF="truetype:no-stem-darkening=0 cff:no-stem-darkening=0 autofitter:no-stem-darkening=0"

echo "[1/3] Querying platform FontSmoothingGamma and FT properties..."
{
    "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=offscreen LD_LIBRARY_PATH="$FT_CLEARSTEM" \
        FREETYPE_PROPERTIES="$FT_PROPS_STOCK" \
        "$BUILD_DIR/probe_qt6_widgets" --query-platform --header
    "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=wayland LD_LIBRARY_PATH="$FT_CLEARSTEM" \
        FREETYPE_PROPERTIES="$FT_PROPS_STOCK" \
        "$BUILD_DIR/probe_qt6_widgets" --query-platform
    xvfb-run -a -s "-screen 0 1280x720x24" \
        "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=xcb LD_LIBRARY_PATH="$FT_CLEARSTEM" \
        FREETYPE_PROPERTIES="$FT_PROPS_STOCK" \
        "$BUILD_DIR/probe_qt6_widgets" --query-platform
    "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=offscreen LD_LIBRARY_PATH="$FT_CLEARSTEM" \
        FREETYPE_PROPERTIES="$FT_PROPS_CLEARSTEM" \
        "$BUILD_DIR/probe_qt6_widgets" --query-platform
    "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=wayland LD_LIBRARY_PATH="$FT_CLEARSTEM" \
        FREETYPE_PROPERTIES="$FT_PROPS_CLEARSTEM" \
        "$BUILD_DIR/probe_qt6_widgets" --query-platform
    xvfb-run -a -s "-screen 0 1280x720x24" \
        "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=xcb LD_LIBRARY_PATH="$FT_CLEARSTEM" \
        FREETYPE_PROPERTIES="$FT_PROPS_CLEARSTEM" \
        "$BUILD_DIR/probe_qt6_widgets" --query-platform
    "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=offscreen LD_LIBRARY_PATH="$FT_CLEARSTEM" \
        FREETYPE_PROPERTIES="$FT_PROPS_CLEARSTEM_AF" \
        "$BUILD_DIR/probe_qt6_widgets" --query-platform
} > "$RES_DIR/qt6_platform_gamma.csv"

echo "[2/3] Running Qt6 Widgets / QPainter raster probe (A8 + A32, stock + clearstem + clearstem_af)..."
{
    "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=offscreen FONTCONFIG_FILE="$BUILD_DIR/fc_gray.conf" \
        LD_LIBRARY_PATH="$FT_CLEARSTEM" FREETYPE_PROPERTIES="$FT_PROPS_STOCK" \
        "$BUILD_DIR/probe_qt6_widgets" --ft-mode=stock --mask-mode=A8 \
        --dump-dir="$BUILD_DIR/dumps_widgets" --header
    "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=offscreen FONTCONFIG_FILE="$BUILD_DIR/fc_gray.conf" \
        LD_LIBRARY_PATH="$FT_CLEARSTEM" FREETYPE_PROPERTIES="$FT_PROPS_CLEARSTEM" \
        "$BUILD_DIR/probe_qt6_widgets" --ft-mode=clearstem --mask-mode=A8 \
        --dump-dir="$BUILD_DIR/dumps_widgets"
    "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=offscreen FONTCONFIG_FILE="$BUILD_DIR/fc_gray.conf" \
        LD_LIBRARY_PATH="$FT_CLEARSTEM" FREETYPE_PROPERTIES="$FT_PROPS_CLEARSTEM_AF" \
        "$BUILD_DIR/probe_qt6_widgets" --ft-mode=clearstem_af --mask-mode=A8 \
        --dump-dir="$BUILD_DIR/dumps_widgets"
    "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=offscreen QT_NO_FT_CACHE=1 FONTCONFIG_FILE="$BUILD_DIR/fc_rgb.conf" \
        LD_LIBRARY_PATH="$FT_CLEARSTEM" FREETYPE_PROPERTIES="$FT_PROPS_STOCK" \
        "$BUILD_DIR/probe_qt6_widgets" --ft-mode=stock --mask-mode=A32 \
        --dump-dir="$BUILD_DIR/dumps_widgets"
    "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=offscreen QT_NO_FT_CACHE=1 FONTCONFIG_FILE="$BUILD_DIR/fc_rgb.conf" \
        LD_LIBRARY_PATH="$FT_CLEARSTEM" FREETYPE_PROPERTIES="$FT_PROPS_CLEARSTEM" \
        "$BUILD_DIR/probe_qt6_widgets" --ft-mode=clearstem --mask-mode=A32 \
        --dump-dir="$BUILD_DIR/dumps_widgets"
} > "$BUILD_DIR/qt6_widgets_raw.csv"

echo "[3/3] Running Qt6 Quick offscreen QRhi probe (QtRendering SDF vs NativeRendering)..."
{
    xvfb-run -a -s "-screen 0 1280x720x24" \
        "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=xcb FONTCONFIG_FILE="$BUILD_DIR/fc_gray.conf" \
        LD_LIBRARY_PATH="$FT_CLEARSTEM" FREETYPE_PROPERTIES="$FT_PROPS_STOCK" \
        "$BUILD_DIR/probe_qt6_quick" --ft-mode=stock \
        --dump-dir="$BUILD_DIR/dumps_quick" --header
    xvfb-run -a -s "-screen 0 1280x720x24" \
        "${CLEAN_ENV[@]}" QT_QPA_PLATFORM=xcb FONTCONFIG_FILE="$BUILD_DIR/fc_gray.conf" \
        LD_LIBRARY_PATH="$FT_CLEARSTEM" FREETYPE_PROPERTIES="$FT_PROPS_CLEARSTEM" \
        "$BUILD_DIR/probe_qt6_quick" --ft-mode=clearstem \
        --dump-dir="$BUILD_DIR/dumps_quick"
} > "$BUILD_DIR/qt6_quick_raw.csv"

echo "Raw probes completed."
wc -l "$RES_DIR/qt6_platform_gamma.csv" "$BUILD_DIR/qt6_widgets_raw.csv" "$BUILD_DIR/qt6_quick_raw.csv"
