#!/usr/bin/env bash
set -euo pipefail

# Clearstem Arch Linux / Omarchy installer (x86_64 & aarch64)
# Pass --no-gtk4 to skip building gtk4-clearstem (FreeType + Cairo only).
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

WITH_GTK4=1
for arg in "$@"; do
  [[ "$arg" == "--no-gtk4" ]] && WITH_GTK4=0
done

echo "==> Installing open-source Apple-like font stack (Inter, Source Serif 4, GeistMono)"
sudo pacman -S --needed --noconfirm base-devel meson ninja git harfbuzz \
  inter-font adobe-source-serif-fonts otf-geist-mono-nerd

echo "==> Building & installing freetype2-clearstem"
cp -r "$ROOT/arch/freetype2-clearstem" "$WORK/freetype2-clearstem"
(cd "$WORK/freetype2-clearstem" && makepkg -sf --noconfirm)
sudo pacman -U --noconfirm --ask=4 "$WORK"/freetype2-clearstem/freetype2-clearstem-*.pkg.tar.*

echo "==> Building & installing cairo-clearstem"
cp -r "$ROOT/arch/cairo-clearstem" "$WORK/cairo-clearstem"
(cd "$WORK/cairo-clearstem" && makepkg -sf --noconfirm)
sudo pacman -U --noconfirm --ask=4 "$WORK"/cairo-clearstem/cairo-clearstem-*.pkg.tar.*

if [[ "$WITH_GTK4" -eq 1 ]]; then
  echo "==> Building & installing gtk4-clearstem (GSK GPU linear-light text)"
  cp -r "$ROOT/arch/gtk4-clearstem" "$WORK/gtk4-clearstem"
  (cd "$WORK/gtk4-clearstem" && makepkg -sf --noconfirm)
  sudo pacman -U --noconfirm --ask=4 "$WORK"/gtk4-clearstem/gtk4-clearstem-*.pkg.tar.*
fi

echo "==> Installing Fontconfig profile (~/.config/fontconfig/conf.d/60-clearstem.conf)"
mkdir -p "$HOME/.config/fontconfig/conf.d"
cp "$ROOT/fontconfig/60-clearstem.conf" "$HOME/.config/fontconfig/conf.d/60-clearstem.conf"
fc-cache -f

echo "==> Configuring GTK4 / GTK3 / GSettings for hintless subpixel positioning"
mkdir -p "$HOME/.config/gtk-4.0" "$HOME/.config/gtk-3.0"
cat >"$HOME/.config/gtk-4.0/settings.ini" <<'EOF'
[Settings]
gtk-font-name=Inter 11
gtk-xft-antialias=1
gtk-xft-hinting=0
gtk-xft-hintstyle=hintnone
gtk-xft-rgba=none
gtk-hint-font-metrics=0
gtk-font-rendering=manual
EOF

cat >"$HOME/.config/gtk-3.0/settings.ini" <<'EOF'
[Settings]
gtk-font-name=Inter 11
gtk-xft-antialias=1
gtk-xft-hinting=0
gtk-xft-hintstyle=hintnone
gtk-xft-rgba=none
EOF

if command -v gsettings >/dev/null 2>&1; then
  gsettings set org.gnome.desktop.interface font-name 'Inter 11' || true
  gsettings set org.gnome.desktop.interface document-font-name 'Inter 11' || true
  gsettings set org.gnome.desktop.interface monospace-font-name 'GeistMono Nerd Font 10.5' || true
  gsettings set org.gnome.desktop.interface font-antialiasing 'grayscale' || true
  gsettings set org.gnome.desktop.interface font-hinting 'none' || true
  gsettings set org.gnome.desktop.interface font-rendering 'manual' || true
fi

if command -v omarchy >/dev/null 2>&1; then
  echo "==> Setting Omarchy monospace font to GeistMono Nerd Font"
  omarchy font set "GeistMono Nerd Font" || true
fi

echo "==> Installing clearstem CLI to ~/.local/bin/clearstem"
mkdir -p "$HOME/.local/bin"
install -Dm755 "$ROOT/bin/clearstem" "$HOME/.local/bin/clearstem"
"$HOME/.local/bin/clearstem" preset balanced

if command -v omarchy-restart-shell >/dev/null 2>&1; then
  echo "==> Restarting Omarchy Quickshell with native FreeType QML rendering"
  omarchy-restart-shell || true
fi

echo ""
echo "Clearstem installed! Restart open apps (or re-login) to pick up the new libraries."
echo "Run 'clearstem status' or 'clearstem preset <balanced|crisp|heavy|stock>' anytime."
