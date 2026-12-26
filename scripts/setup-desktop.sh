#!/usr/bin/env bash
set -euo pipefail

# Clearstem desktop configurator (GNOME, KDE Plasma, Hyprland, Sway, Niri, X11)
# Configures Fontconfig, GTK3/GTK4, GNOME GSettings, KDE Plasma, and session env
# non-destructively (preserves existing GTK/KDE themes and non-font settings).

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DESKTOP="auto"
PRESET="coretext"
KEEP_FONTS=0

usage() {
  cat <<'EOF'
Usage: ./scripts/setup-desktop.sh [options]

Options:
  --desktop <auto|gnome|kde|hyprland|all>                   Target desktop environment (default: auto)
  --preset <coretext|oled|accurate|retina|stock|balanced>   Initial Clearstem preset (default: coretext)
  --keep-fonts                                              Skip changing UI font families (apply AA/hinting/env only)
  -h, --help                                                Show this help
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --desktop)
      DESKTOP="${2:-auto}"
      shift 2
      ;;
    --preset)
      PRESET="${2:-coretext}"
      shift 2
      ;;
    --keep-fonts)
      KEEP_FONTS=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

# Non-destructive INI updater: preserves user's theme, icons, dark-mode, etc.
update_ini_settings() {
  local file="$1"
  shift
  mkdir -p "$(dirname "$file")"
  python3 - "$file" "$@" <<'PY'
import os, re, sys

path = sys.argv[1]
pairs = [arg.split("=", 1) for arg in sys.argv[2:]]

if os.path.exists(path):
    lines = open(path, "r", encoding="utf-8").read().splitlines()
else:
    lines = ["[Settings]"]

# Locate [Settings] section boundaries
start = None
end = len(lines)
for i, line in enumerate(lines):
    s = line.strip()
    if s == "[Settings]":
        start = i
    elif start is not None and s.startswith("[") and s.endswith("]"):
        end = i
        break

if start is None:
    if lines and lines[-1].strip():
        lines.append("")
    lines.append("[Settings]")
    start = len(lines) - 1
    end = len(lines)

section = lines[start + 1 : end]
for key, val in pairs:
    pat = re.compile(rf"^\s*{re.escape(key)}\s*=")
    replaced = False
    for idx, line in enumerate(section):
        if pat.match(line):
            section[idx] = f"{key}={val}"
            replaced = True
            break
    if not replaced:
        section.append(f"{key}={val}")

out = lines[: start + 1] + section + lines[end:]
open(path, "w", encoding="utf-8").write("\n".join(out).rstrip() + "\n")
PY
}

detect_desktops() {
  local found=()
  local xdg="${XDG_CURRENT_DESKTOP:-}"

  if [[ "$DESKTOP" != "auto" ]]; then
    if [[ "$DESKTOP" == "all" ]]; then
      echo "gnome kde hyprland"
    else
      echo "$DESKTOP"
    fi
    return
  fi

  if [[ "$xdg" == *GNOME* ]] || command -v gnome-shell >/dev/null 2>&1; then
    found+=("gnome")
  fi
  if [[ "$xdg" == *KDE* ]] || command -v plasmashell >/dev/null 2>&1 || [[ -f "$HOME/.config/kdeglobals" ]]; then
    found+=("kde")
  fi
  if [[ "$xdg" == *Hyprland* ]] || [[ -f "$HOME/.config/hypr/hyprland.lua" ]] || [[ -f "$HOME/.config/hypr/clearstem.conf" ]]; then
    found+=("hyprland")
  fi

  if [[ ${#found[@]} -eq 0 ]]; then
    echo "generic"
  else
    echo "${found[*]}"
  fi
}

configure_fontconfig() {
  mkdir -p "$HOME/.config/fontconfig/conf.d"
  if [[ "$KEEP_FONTS" -eq 1 ]]; then
    echo "==> Installing rendering-only Fontconfig profile (--keep-fonts; preserving aliases & fallback order)"
    cp "$ROOT/fontconfig/60-clearstem-rendering-only.conf" "$HOME/.config/fontconfig/conf.d/60-clearstem.conf"
  else
    echo "==> Installing Fontconfig profile (~/.config/fontconfig/conf.d/60-clearstem.conf)"
    cp "$ROOT/fontconfig/60-clearstem.conf" "$HOME/.config/fontconfig/conf.d/60-clearstem.conf"
  fi

  # If KDE System Settings previously wrote hinting/subpixel RGB rules into
  # ~/.config/fontconfig/fonts.conf (which Fontconfig loads AFTER conf.d),
  # align those keys to hintnone + grayscale AA so Clearstem isn't overridden.
  local user_fc="$HOME/.config/fontconfig/fonts.conf"
  if [[ -f "$user_fc" ]] && grep -qE 'hintslight|hintmedium|hintfull|<const>(v?rgb|v?bgr)</const>' "$user_fc"; then
    [[ -f "${user_fc}.pre-clearstem.bak" ]] || cp "$user_fc" "${user_fc}.pre-clearstem.bak"
    python3 - "$user_fc" <<'PY'
import re, sys
path = sys.argv[1]
s = open(path, "r", encoding="utf-8").read()
s = re.sub(r"<const>hint(slight|medium|full)</const>", "<const>hintnone</const>", s)
s = re.sub(r"<const>(v?rgb|v?bgr)</const>", "<const>none</const>", s)
s = re.sub(
    r'(<edit\b[^>]*\bname="hinting"[^>]*>\s*<bool>)true(</bool>\s*</edit>)',
    r"\1false\2",
    s,
)
open(path, "w", encoding="utf-8").write(s)
PY
    echo "    Updated ~/.config/fontconfig/fonts.conf to hintnone/grayscale (backup saved as fonts.conf.pre-clearstem.bak)"
  fi

  fc-cache -f
}

configure_gtk() {
  echo "==> Configuring GTK4 / GTK3 for hintless subpixel positioning (preserving existing theme)"
  local gtk4_args=(
    "gtk-xft-antialias=1"
    "gtk-xft-hinting=0"
    "gtk-xft-hintstyle=hintnone"
    "gtk-xft-rgba=none"
    "gtk-hint-font-metrics=0"
    "gtk-font-rendering=manual"
  )
  local gtk3_args=(
    "gtk-xft-antialias=1"
    "gtk-xft-hinting=0"
    "gtk-xft-hintstyle=hintnone"
    "gtk-xft-rgba=none"
  )
  if [[ "$KEEP_FONTS" -eq 0 ]]; then
    gtk4_args=("gtk-font-name=Inter 11" "${gtk4_args[@]}")
    gtk3_args=("gtk-font-name=Inter 11" "${gtk3_args[@]}")
  fi

  update_ini_settings "$HOME/.config/gtk-4.0/settings.ini" "${gtk4_args[@]}"
  update_ini_settings "$HOME/.config/gtk-3.0/settings.ini" "${gtk3_args[@]}"
}

configure_gnome() {
  command -v gsettings >/dev/null 2>&1 || return 0
  local keys
  keys="$(gsettings list-keys org.gnome.desktop.interface 2>/dev/null || true)"
  [[ -n "$keys" ]] || return 0

  echo "==> Configuring GNOME (GSettings org.gnome.desktop.interface)"
  if [[ "$KEEP_FONTS" -eq 0 ]]; then
    gsettings set org.gnome.desktop.interface font-name 'Inter 11' || true
    gsettings set org.gnome.desktop.interface document-font-name 'Inter 11' || true
    gsettings set org.gnome.desktop.interface monospace-font-name 'GeistMono Nerd Font 10.5' || true
  fi
  gsettings set org.gnome.desktop.interface font-antialiasing 'grayscale' || true
  gsettings set org.gnome.desktop.interface font-hinting 'none' || true
  if grep -qx 'font-rendering' <<<"$keys"; then
    gsettings set org.gnome.desktop.interface font-rendering 'manual' || true
  fi
}

configure_kde() {
  local kwrite=""
  local qt_weight="400"
  local qt_suffix=",0,0,0,0,0,0,0,0,0"
  if command -v kwriteconfig6 >/dev/null 2>&1; then
    kwrite="kwriteconfig6"
  elif command -v kwriteconfig5 >/dev/null 2>&1; then
    kwrite="kwriteconfig5"
    qt_weight="50"
    qt_suffix=",0,0,0,0"
  fi

  echo "==> Configuring KDE Plasma (kdeglobals, kcmfonts, plasma-workspace/env)"
  if [[ -n "$kwrite" ]]; then
    if [[ "$KEEP_FONTS" -eq 0 ]]; then
      "$kwrite" --file kdeglobals --group General --key font "Inter,10,-1,5,${qt_weight}${qt_suffix}" || true
      "$kwrite" --file kdeglobals --group General --key fixed "GeistMono Nerd Font,10,-1,5,${qt_weight}${qt_suffix}" || true
      "$kwrite" --file kdeglobals --group General --key menuFont "Inter,10,-1,5,${qt_weight}${qt_suffix}" || true
      "$kwrite" --file kdeglobals --group General --key toolBarFont "Inter,10,-1,5,${qt_weight}${qt_suffix}" || true
      "$kwrite" --file kdeglobals --group General --key smallestReadableFont "Inter,8,-1,5,${qt_weight}${qt_suffix}" || true
      "$kwrite" --file kdeglobals --group WM --key activeFont "Inter,10,-1,5,${qt_weight}${qt_suffix}" || true
    fi
    "$kwrite" --file kcmfonts --group General --key dontChangeDPI true || true
  fi

  # Ensure plasma-workspace/env exists so `clearstem preset` writes 10-clearstem.sh
  mkdir -p "$HOME/.config/plasma-workspace/env"
}

configure_omarchy_hyprland() {
  if command -v omarchy >/dev/null 2>&1 && [[ "$KEEP_FONTS" -eq 0 ]]; then
    echo "==> Setting Omarchy monospace font to GeistMono Nerd Font"
    omarchy font set "GeistMono Nerd Font" || true
  fi
}

TARGETS="$(detect_desktops)"
echo "==> Detected desktop target(s): $TARGETS"

configure_fontconfig
configure_gtk

for target in $TARGETS; do
  case "$target" in
    gnome)
      configure_gnome
      ;;
    kde)
      configure_kde
      ;;
    hyprland)
      configure_gnome
      configure_omarchy_hyprland
      ;;
    generic)
      configure_gnome
      ;;
  esac
done

echo "==> Installing clearstem CLI to ~/.local/bin/clearstem"
mkdir -p "$HOME/.local/bin"
install -Dm755 "$ROOT/bin/clearstem" "$HOME/.local/bin/clearstem"
"$HOME/.local/bin/clearstem" preset "$PRESET"

if [[ " $TARGETS " == *" hyprland "* ]] && command -v omarchy-restart-shell >/dev/null 2>&1; then
  echo "==> Restarting Omarchy Quickshell with native FreeType QML rendering"
  omarchy-restart-shell || true
fi

echo ""
echo "Clearstem desktop setup complete ($TARGETS, preset=$PRESET)."
echo "Log out and back in (or restart open apps) for all windows and the shell to apply changes."
