#!/usr/bin/env bash
set -euo pipefail

# Experimental Clearstem Auto-Smooth / PGOC FreeType installer & rollback for Arch Linux.
#
# Builds and installs `freetype2-clearstem-pgoc` (0001..0004 shipping Clearstem +
# 0005 experimental unified Auto-Smooth / PGOC, OFF by default).
# All shipping presets (`coretext`, `oled`, `accurate`, `retina`, `stock`) remain intact.
#
# Usage:
#   ./install-arch-pgoc.sh [--build-only] [--enable-auto]
#   ./install-arch-pgoc.sh --rollback

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
PKGDIR="$ROOT/experiments/pgoc/arch/freetype2-clearstem-pgoc"

BUILD_ONLY=0
ENABLE_AUTO=0
ROLLBACK=0

usage() {
  cat <<'EOF'
Usage: ./experiments/pgoc/arch/install-arch-pgoc.sh [options]

Options:
  --build-only    Build freetype2-clearstem-pgoc package without installing (makepkg -s)
  --enable-auto   Activate `clearstem smooth on` after installing
  --rollback      Restore freetype2-clearstem (or stock freetype2) and roll back to `clearstem preset coretext`
  -h, --help      Show this help
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --build-only)  BUILD_ONLY=1; shift ;;
    --enable-auto) ENABLE_AUTO=1; shift ;;
    --rollback)    ROLLBACK=1; shift ;;
    -h|--help)     usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage >&2; exit 1 ;;
  esac
done

if [[ "$ROLLBACK" -eq 1 ]]; then
  echo "==> Rolling back experimental freetype2-clearstem-pgoc"
  if pacman -Si freetype2-clearstem >/dev/null 2>&1; then
    sudo pacman -S --needed freetype2-clearstem
  elif [[ -d "$ROOT/arch/freetype2-clearstem" ]]; then
    echo "    Rebuilding shipping freetype2-clearstem from $ROOT/arch/freetype2-clearstem"
    (cd "$ROOT/arch/freetype2-clearstem" && makepkg -si --noconfirm)
  else
    sudo pacman -S freetype2
  fi
  if command -v clearstem >/dev/null 2>&1; then
    clearstem preset coretext || clearstem preset stock
  elif [[ -x "$ROOT/bin/clearstem" ]]; then
    "$ROOT/bin/clearstem" preset coretext || "$ROOT/bin/clearstem" preset stock
  fi
  echo "Rollback complete."
  exit 0
fi

cd "$PKGDIR"
if [[ "$BUILD_ONLY" -eq 1 ]]; then
  echo "==> Building freetype2-clearstem-pgoc (build-only)"
  makepkg -sf
else
  echo "==> Building and installing freetype2-clearstem-pgoc"
  makepkg -sfi
fi

if [[ "$ENABLE_AUTO" -eq 1 && "$BUILD_ONLY" -eq 0 ]]; then
  "$ROOT/bin/clearstem" smooth on
else
  echo "Package ready (optical-compensation is OFF by default; shipping presets intact)."
  echo "Enable anytime:  clearstem smooth on     # or: clearstem preset pgoc-auto"
  echo "Rollback preset: clearstem preset coretext"
  echo "Rollback pkg:    $0 --rollback"
fi
