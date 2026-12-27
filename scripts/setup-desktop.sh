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
  --preset <coretext|oled|accurate|retina|stock|balanced|macos>   Initial Clearstem preset (default: coretext)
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
  echo "==> Installing Fontconfig profile (~/.config/fontconfig/conf.d/60-clearstem.conf)"
  mkdir -p "$HOME/.config/fontconfig/conf.d"
  cp "$ROOT/fontconfig/60-clearstem.conf" "$HOME/.config/fontconfig/conf.d/60-clearstem.conf"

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

# Generate canonical QFont::toString() descriptions for Qt6/Qt5 and verify
# round-trip QFont::fromString() + resolved QFontInfo weight (never manually
# construct a 14-field string, which Qt6 parses as legacy Qt5 and clamps
# weight=400 to weight=900 / Black).
#
# Args: <qt_major: 6|5> <group|key|family|pt>...
# Stdout lines: <group>|<key>|<serialized>|<resolved_desc>|<resolved_weight>
serialize_kde_fonts() {
  local qt_major="$1"
  shift
  local specs=("$@")
  local tmpdir=""
  tmpdir="$(mktemp -d)"

  # 1. Preferred: compile a tiny helper against the host Qt6Gui / Qt5Gui so we
  #    invoke the exact installed QFont::toString() AND verify QFontInfo::weight().
  local cxx="" pkg="Qt${qt_major}Gui"
  if command -v c++ >/dev/null 2>&1; then
    cxx="c++"
  elif command -v g++ >/dev/null 2>&1; then
    cxx="g++"
  elif command -v clang++ >/dev/null 2>&1; then
    cxx="clang++"
  fi

  if [[ -n "$cxx" ]] && command -v pkg-config >/dev/null 2>&1 && pkg-config --exists "$pkg" 2>/dev/null; then
    cat >"$tmpdir/qfont_ser.cpp" <<'CPP'
#include <QGuiApplication>
#include <QFont>
#include <QFontInfo>
#include <QStringList>
#include <iostream>

int main(int argc, char **argv) {
    QGuiApplication app(argc, argv);
    for (int i = 1; i < argc; ++i) {
        QStringList parts = QString::fromUtf8(argv[i]).split('|');
        if (parts.size() != 4)
            return 2;
        const QString &group = parts[0];
        const QString &key   = parts[1];
        const QString &fam   = parts[2];
        const int pt         = parts[3].toInt();

        QFont f(fam, pt, QFont::Normal);
        const QString serialized = f.toString();

        QFont rt;
        if (!rt.fromString(serialized) || rt.weight() != QFont::Normal) {
            std::cerr << "QFont round-trip verification failed for "
                      << fam.toStdString() << " " << pt << "pt\n";
            return 3;
        }
        QFontInfo fi(rt);
        std::cout << group.toStdString() << "|"
                  << key.toStdString() << "|"
                  << serialized.toStdString() << "|"
                  << fi.family().toStdString() << " "
                  << fi.styleName().toStdString()
                  << " (weight=" << fi.weight() << ", Qt " << qVersion() << ")|"
                  << fi.weight() << "\n";
    }
    return 0;
}
CPP
    local cflags libs
    cflags="$(pkg-config --cflags "$pkg" 2>/dev/null || true)"
    libs="$(pkg-config --libs "$pkg" 2>/dev/null || true)"
    # shellcheck disable=SC2086
    if "$cxx" -std=c++17 -fPIC "$tmpdir/qfont_ser.cpp" -o "$tmpdir/qfont_ser" $cflags $libs 2>/dev/null; then
      local out=""
      if out="$(QT_QPA_PLATFORM=offscreen "$tmpdir/qfont_ser" "${specs[@]}" 2>/dev/null)" && [[ -n "$out" ]]; then
        rm -rf "$tmpdir"
        printf '%s\n' "$out"
        return 0
      fi
    fi
  fi

  # 2. Fallback: Python Qt bindings (PyQt6/PySide6 for Qt6; PyQt5/PySide2 for Qt5)
  if command -v python3 >/dev/null 2>&1; then
    local out=""
    if out="$(QT_QPA_PLATFORM=offscreen python3 - "$qt_major" "${specs[@]}" 2>/dev/null <<'PY'
import sys

qt_major = sys.argv[1]
specs = sys.argv[2:]
mods = (
    [("PyQt6.QtGui", True), ("PySide6.QtGui", True)]
    if qt_major == "6"
    else [("PyQt5.QtGui", False), ("PySide2.QtGui", False)]
)
QtGui = None
is_qt6 = False
for mod_name, m_qt6 in mods:
    try:
        QtGui = __import__(mod_name, fromlist=["QGuiApplication", "QFont", "QFontInfo"])
        is_qt6 = m_qt6
        break
    except ImportError:
        continue

if QtGui is None:
    sys.exit(1)

app = QtGui.QGuiApplication([])
normal = QtGui.QFont.Weight.Normal if is_qt6 else QtGui.QFont.Normal
for spec in specs:
    group, key, fam, pt_s = spec.split("|", 3)
    f = QtGui.QFont(fam, int(pt_s), normal)
    ser = f.toString()
    rt = QtGui.QFont()
    if not rt.fromString(ser) or rt.weight() != normal:
        sys.exit(3)
    fi = QtGui.QFontInfo(rt)
    rw = int(fi.weight())
    print(f"{group}|{key}|{ser}|{fi.family()} {fi.styleName()} (weight={rw}, PyQt/PySide)|{rw}")
PY
    )" && [[ -n "$out" ]]; then
      rm -rf "$tmpdir"
      printf '%s\n' "$out"
      return 0
    fi
  fi

  # 3. Fallback: qml6 / qml runtime (ships with Plasma via qt6-declarative / qt5-declarative)
  local qml_bin=""
  if [[ "$qt_major" == "6" ]] && command -v qml6 >/dev/null 2>&1; then
    qml_bin="qml6"
  elif [[ "$qt_major" == "5" ]] && command -v qml >/dev/null 2>&1; then
    qml_bin="qml"
  fi
  if [[ -n "$qml_bin" ]]; then
    local qml_import="import QtQuick"
    [[ "$qt_major" == "5" ]] && qml_import="import QtQuick 2.15"
    {
      echo "$qml_import"
      echo "QtObject {"
      echo "  Component.onCompleted: {"
      local spec group key fam pt
      for spec in "${specs[@]}"; do
        IFS='|' read -r group key fam pt <<<"$spec"
        printf '    console.log("CLEARSTEM_QFONT|%s|%s|" + Qt.font({family: "%s", pointSize: %s, weight: Font.Normal}).toString());\n' \
          "$group" "$key" "$fam" "$pt"
      done
      echo "    Qt.quit();"
      echo "  }"
      echo "}"
    } >"$tmpdir/qfont_ser.qml"

    local qml_raw="" qml_parsed=""
    if qml_raw="$(QT_QPA_PLATFORM=offscreen "$qml_bin" "$tmpdir/qfont_ser.qml" 2>&1)"; then
      qml_parsed="$(python3 - "$qml_raw" "${#specs[@]}" <<'PY'
import re, sys
raw, expected = sys.argv[1], int(sys.argv[2])
out = []
for line in raw.splitlines():
    m = re.search(r"CLEARSTEM_QFONT\|([^|]+)\|([^|]+)\|QFont\((.+)\)$", line.strip())
    if m:
        group, key, ser = m.group(1), m.group(2), m.group(3)
        out.append(f"{group}|{key}|{ser}|QFont::toString() via QML (Normal)|")
if len(out) == expected:
    print("\n".join(out))
PY
      )"
      if [[ -n "$qml_parsed" ]]; then
        rm -rf "$tmpdir"
        printf '%s\n' "$qml_parsed"
        return 0
      fi
    fi
  fi

  rm -rf "$tmpdir"

  # 4. Last-resort cross-version fallback: canonical 10-field Qt5 format
  #    with legacy weight=50 (Normal). Both Qt5 (weight=50) and Qt6
  #    (fromLegacyWeight(50) -> weight=400 Regular) parse this safely.
  local spec group key fam pt
  for spec in "${specs[@]}"; do
    IFS='|' read -r group key fam pt <<<"$spec"
    printf '%s|%s|%s,%s,-1,5,50,0,0,0,0,0|fallback 10-field Regular (unverified)|\n' \
      "$group" "$key" "$fam" "$pt"
  done
}

configure_kde() {
  local kwrite=""
  local qt_major="6"
  if command -v kwriteconfig6 >/dev/null 2>&1; then
    kwrite="kwriteconfig6"
    qt_major="6"
  elif command -v kwriteconfig5 >/dev/null 2>&1; then
    kwrite="kwriteconfig5"
    qt_major="5"
  fi

  echo "==> Configuring KDE Plasma (kdeglobals, kcmfonts, plasma-workspace/env)"
  if [[ -n "$kwrite" ]]; then
    if [[ "$KEEP_FONTS" -eq 0 ]]; then
      local font_specs=(
        "General|font|Inter|10"
        "General|fixed|GeistMono Nerd Font|10"
        "General|menuFont|Inter|10"
        "General|toolBarFont|Inter|10"
        "General|smallestReadableFont|Inter|8"
        "WM|activeFont|Inter|10"
      )
      local expected_weight="400"
      [[ "$qt_major" == "5" ]] && expected_weight="50"
      local group key ser resolved resolved_weight
      while IFS='|' read -r group key ser resolved resolved_weight; do
        [[ -n "$key" && -n "$ser" ]] || continue
        "$kwrite" --file kdeglobals --group "$group" --key "$key" "$ser" || true
        if [[ "$key" == "font" || "$key" == "fixed" ]]; then
          echo "    kdeglobals [$group] $key -> $resolved"
        fi
        if [[ -n "$resolved_weight" && "$resolved_weight" != "$expected_weight" ]]; then
          echo "    WARNING: kdeglobals [$group] $key resolved to weight=${resolved_weight} instead of Regular (${expected_weight}): ${resolved}" >&2
        fi
      done < <(serialize_kde_fonts "$qt_major" "${font_specs[@]}")
    elif [[ -f "$HOME/.config/kdeglobals" ]] && grep -qE ',-1,5,400,0,0,0,0,0,0,0,0,0$' "$HOME/.config/kdeglobals"; then
      echo "    WARNING: ~/.config/kdeglobals contains a legacy 14-field weight=400 font entry" >&2
      echo "             that Qt6 misparses as weight=900 (Black). Re-run without --keep-fonts" >&2
      echo "             or re-save fonts in KDE System Settings to fix it." >&2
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

# Opting into the experiment must never replace the user's own aliases,
# families, or desktop font sizes. Existing presets retain their setup.
if [[ "$PRESET" == macos ]]; then
  install -Dm755 "$ROOT/bin/clearstem" "$HOME/.local/bin/clearstem"
  exec "$HOME/.local/bin/clearstem" preset macos
fi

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
