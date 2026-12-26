#!/usr/bin/env bash
set -euo pipefail

# Clearstem Arch Linux installer (GNOME, KDE Plasma, Hyprland, Sway, Niri, Omarchy; x86_64 & aarch64)
# Options:
#   --no-gtk4                                                 Skip building gtk4-clearstem (FreeType + Cairo only)
#   --desktop <auto|gnome|kde|hyprland|all>                   Target desktop environment (default: auto)
#   --preset <coretext|oled|accurate|retina|stock|balanced>   Initial Clearstem preset (default: coretext)
#   --keep-fonts                                              Skip changing UI font families

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

WITH_GTK4=1
KEEP_FONTS=0
SETUP_ARGS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-gtk4)
      WITH_GTK4=0
      shift
      ;;
    --desktop|--preset)
      SETUP_ARGS+=("$1" "${2:-}")
      shift 2
      ;;
    --keep-fonts)
      KEEP_FONTS=1
      SETUP_ARGS+=("$1")
      shift
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

if [[ "$KEEP_FONTS" -eq 1 ]]; then
  echo "==> Installing build dependencies (--keep-fonts: skipping Clearstem font packages)"
  sudo pacman -S --needed --noconfirm base-devel meson ninja git harfbuzz
else
  echo "==> Installing open-source font stack (Inter, Source Serif 4, GeistMono)"
  sudo pacman -S --needed --noconfirm base-devel meson ninja git harfbuzz \
    inter-font adobe-source-serif-fonts otf-geist-mono-nerd
fi

echo "==> Building & installing freetype2-clearstem"
cp -r "$ROOT/arch/freetype2-clearstem" "$WORK/freetype2-clearstem"
(cd "$WORK/freetype2-clearstem" && makepkg -sf --noconfirm)
sudo pacman -U --noconfirm --ask=4 "$WORK"/freetype2-clearstem/freetype2-clearstem-*.pkg.tar.*

echo "==> Building & installing cairo-clearstem"
cp -r "$ROOT/arch/cairo-clearstem" "$WORK/cairo-clearstem"
(cd "$WORK/cairo-clearstem" && makepkg -sf --noconfirm)
sudo pacman -U --noconfirm --ask=4 "$WORK"/cairo-clearstem/cairo-clearstem-*.pkg.tar.*

if [[ "$WITH_GTK4" -eq 1 ]]; then
  echo "==> Building & installing gtk4-clearstem (GSK GPU linear-light & perceptual text)"
  cp -r "$ROOT/arch/gtk4-clearstem" "$WORK/gtk4-clearstem"
  (cd "$WORK/gtk4-clearstem" && makepkg -sf --noconfirm)
  sudo pacman -U --noconfirm --ask=4 "$WORK"/gtk4-clearstem/gtk4-clearstem-*.pkg.tar.*
fi

bash "$ROOT/scripts/setup-desktop.sh" "${SETUP_ARGS[@]}"

echo "Run 'clearstem status' or 'clearstem preset <coretext|oled|accurate|retina|stock>' anytime."
