#!/usr/bin/env bash
set -euo pipefail

# Clearstem Arch Linux installer (GNOME, KDE Plasma, Hyprland, Sway, Niri, Omarchy; x86_64 & aarch64)
# Options:
#   --no-gtk4                                                 Skip building gtk4-clearstem (FreeType + Cairo only)
#   --desktop <auto|gnome|kde|hyprland|all>                   Target desktop environment (default: auto)
#   --preset <coretext|oled|accurate|retina|stock|balanced>   Initial Clearstem preset (default: coretext)
#   --keep-fonts                                              Skip changing UI font families
#   --build-only <dir>                                        Write packages to dir without installing or configuring anything

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

WITH_GTK4=1
BUILD_ONLY_DIR=
SETUP_ARGS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-gtk4)
      WITH_GTK4=0
      shift
      ;;
    --desktop|--preset)
      if [[ -z "${2:-}" || "$2" == --* ]]; then
        echo "Usage: $0 $1 <value>" >&2
        exit 1
      fi
      SETUP_ARGS+=("$1" "$2")
      shift 2
      ;;
    --keep-fonts)
      SETUP_ARGS+=("$1")
      shift
      ;;
    --build-only)
      if [[ -z "${2:-}" || "$2" == --* ]]; then
        echo "Usage: $0 --build-only <dir>" >&2
        exit 1
      fi
      BUILD_ONLY_DIR="$2"
      shift 2
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

if [[ -n "$BUILD_ONLY_DIR" ]]; then
  mkdir -p -- "$BUILD_ONLY_DIR"
  PKGDEST="$(cd -- "$BUILD_ONLY_DIR" && pwd)"
  export PKGDEST
else
  echo "==> Installing open-source font stack (Inter, Source Serif 4, GeistMono)"
  sudo pacman -S --needed --noconfirm base-devel meson ninja git harfbuzz \
    inter-font adobe-source-serif-fonts otf-geist-mono-nerd
fi

packages=(freetype2-clearstem cairo-clearstem)
if [[ "$WITH_GTK4" -eq 1 ]]; then
  packages+=(gtk4-clearstem)
fi
for package in "${packages[@]}"; do
  cp -r "$ROOT/arch/$package" "$WORK/$package"
  if [[ -n "$BUILD_ONLY_DIR" ]]; then
    echo "==> Building $package"
    (cd "$WORK/$package" && makepkg -f --noconfirm)
  else
    echo "==> Building & installing $package"
    (cd "$WORK/$package" && PKGDEST="$WORK/$package" makepkg -sf --noconfirm)
    sudo pacman -U --noconfirm --ask=4 "$WORK/$package/$package"-*.pkg.tar.*
  fi
done

if [[ -n "$BUILD_ONLY_DIR" ]]; then
  echo "Packages written to $PKGDEST"
  exit 0
fi

bash "$ROOT/scripts/setup-desktop.sh" "${SETUP_ARGS[@]}"

echo "Run 'clearstem status' or 'clearstem preset <coretext|oled|accurate|retina|stock>' anytime."
