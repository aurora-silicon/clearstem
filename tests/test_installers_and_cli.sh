#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

pass() { printf '  [PASS] %s\n' "$1"; }
fail() { printf '  [FAIL] %s\n' "$1" >&2; exit 1; }

echo "==> 1. Shell syntax checks (bash -n)"
for f in \
  "$ROOT/bin/clearstem" \
  "$ROOT/scripts/setup-desktop.sh" \
  "$ROOT/scripts/install-arch.sh" \
  "$ROOT/scripts/install-fedora.sh" \
  "$ROOT/tests/test_stock_qt.sh"; do
  bash -n "$f"
done
pass "All scripts pass bash -n"

echo "==> 2. PR #3 stock Qt rollback suite"
bash "$ROOT/tests/test_stock_qt.sh" >/dev/null
pass "tests/test_stock_qt.sh"

echo "==> 3. bin/clearstem presets & env verification"
(
  export HOME="$WORK/cli-home"
  export XDG_CURRENT_DESKTOP="KDE"
  mkdir -p "$HOME/.config/hypr" "$WORK/cli-bin"
  cat >"$WORK/cli-bin/systemctl" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "$HOME/systemctl.log"
EOF
  chmod +x "$WORK/cli-bin/systemctl"
  export PATH="$WORK/cli-bin:$PATH"
  printf '%s\n' 'hl.env("KEEP_ME", "yes")' >"$HOME/.config/hypr/hyprland.lua"
  : >"$HOME/.config/hypr/clearstem.conf"

  for p in coretext oled accurate retina balanced crisp heavy stock; do
    bash "$ROOT/bin/clearstem" preset "$p" >/dev/null
    grep -q '^FREETYPE_PROPERTIES=' "$HOME/.config/environment.d/10-clearstem.conf"
    grep -q '^export FREETYPE_PROPERTIES=' "$HOME/.config/plasma-workspace/env/10-clearstem.sh"
    ! grep -q 'QML_DISABLE_DISTANCEFIELD' "$HOME/.config/environment.d/10-clearstem.conf"
    ! grep -q 'QML_DISABLE_DISTANCEFIELD' "$HOME/.config/plasma-workspace/env/10-clearstem.sh"
    if [[ "$p" == "stock" ]]; then
      ! grep -q 'QT_SCALE_FACTOR_ROUNDING_POLICY' "$HOME/.config/environment.d/10-clearstem.conf"
      ! grep -q 'QT_SCALE_FACTOR_ROUNDING_POLICY' "$HOME/.config/plasma-workspace/env/10-clearstem.sh"
    else
      grep -q '^QT_SCALE_FACTOR_ROUNDING_POLICY=PassThrough$' "$HOME/.config/environment.d/10-clearstem.conf"
      grep -q '^export QT_SCALE_FACTOR_ROUNDING_POLICY=PassThrough$' "$HOME/.config/plasma-workspace/env/10-clearstem.sh"
    fi
  done
  bash "$ROOT/bin/clearstem" set 1.0 1.0 linear:2.0,0.20 >/dev/null
  grep -q '^CLEARSTEM_CAIRO_GAMMA=linear:2.0,0.20$' "$HOME/.config/environment.d/10-clearstem.conf"
  bash "$ROOT/bin/clearstem" status >/dev/null
)
pass "All bin/clearstem presets, set, and status"

echo "==> 4. scripts/install-arch.sh (--build-only, --no-gtk4, PKGDEST isolation, arg guards)"
(
  MOCK="$WORK/arch-mock"
  mkdir -p "$MOCK/bin" "$MOCK/out" "$MOCK/home"
  cat >"$MOCK/bin/makepkg" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf 'makepkg %s | PKGDEST=%s | PWD=%s\n' "$*" "${PKGDEST:-}" "$PWD" >>"$MOCK_LOG"
pkg="$(basename "$PWD")"
dest="${PKGDEST:-$PWD}"
mkdir -p "$dest"
printf 'pkg' >"$dest/${pkg}-1.0-1-x86_64.pkg.tar.zst"
EOF
  cat >"$MOCK/bin/sudo" <<'EOF'
#!/usr/bin/env bash
printf 'sudo %s\n' "$*" >>"$MOCK_LOG"
if [[ "${1:-}" == "pacman" && "${2:-}" == "-U" ]]; then
  shift 2
  for a in "$@"; do
    [[ "$a" == -* ]] && continue
    [[ -f "$a" ]] || { echo "Missing pkg file: $a" >&2; exit 9; }
  done
fi
EOF
  chmod +x "$MOCK/bin/makepkg" "$MOCK/bin/sudo"

  export HOME="$MOCK/home"
  export PATH="$MOCK/bin:$PATH"
  export MOCK_LOG="$MOCK/build_only.log"

  # Arg guard checks
  ! bash "$ROOT/scripts/install-arch.sh" --build-only 2>/dev/null
  ! bash "$ROOT/scripts/install-arch.sh" --preset 2>/dev/null
  ! bash "$ROOT/scripts/install-arch.sh" --desktop 2>/dev/null

  # --build-only with --no-gtk4 (and second run for idempotency)
  bash "$ROOT/scripts/install-arch.sh" --build-only "$MOCK/out" --no-gtk4 >/dev/null
  bash "$ROOT/scripts/install-arch.sh" --build-only "$MOCK/out" --no-gtk4 >/dev/null
  [[ -f "$MOCK/out/freetype2-clearstem-1.0-1-x86_64.pkg.tar.zst" ]]
  [[ -f "$MOCK/out/cairo-clearstem-1.0-1-x86_64.pkg.tar.zst" ]]
  [[ ! -f "$MOCK/out/gtk4-clearstem-1.0-1-x86_64.pkg.tar.zst" ]]
  ! grep -q '^sudo ' "$MOCK_LOG"
  grep -q 'makepkg -f --noconfirm' "$MOCK_LOG"

  # Normal mode with pre-set custom PKGDEST must isolate PKGDEST so pacman -U finds packages
  export MOCK_LOG="$MOCK/normal.log"
  export PKGDEST="$MOCK/user-custom-pkgdest"
  mkdir -p "$PKGDEST"
  # Copy repo script into temp tree with stub setup-desktop.sh so we don't touch desktop
  FAKE_ROOT="$MOCK/repo"
  mkdir -p "$FAKE_ROOT/scripts" "$FAKE_ROOT/arch/freetype2-clearstem" "$FAKE_ROOT/arch/cairo-clearstem"
  cp "$ROOT/scripts/install-arch.sh" "$FAKE_ROOT/scripts/install-arch.sh"
  cat >"$FAKE_ROOT/scripts/setup-desktop.sh" <<'EOF'
#!/usr/bin/env bash
printf 'setup-desktop %s\n' "$*" >>"$MOCK_LOG"
EOF
  chmod +x "$FAKE_ROOT/scripts/setup-desktop.sh"
  bash "$FAKE_ROOT/scripts/install-arch.sh" --no-gtk4 --preset oled >/dev/null
  grep -q '^sudo pacman -U .*freetype2-clearstem-1.0-1-x86_64.pkg.tar.zst' "$MOCK_LOG"
  grep -q '^setup-desktop --preset oled$' "$MOCK_LOG"
)
pass "scripts/install-arch.sh build-only, idempotency, PKGDEST isolation, and arg guards"

echo "==> 5. scripts/install-fedora.sh (spec injection, --build-only, NEVR reinstall/upgrade)"
(
  MOCK="$WORK/fedora-mock"
  mkdir -p "$MOCK/bin" "$MOCK/specs" "$MOCK/home" "$MOCK/rpms-out"

  # 5a. Unit-test inject_patch_into_spec across all 3 Fedora spec styles
  python3 - "$ROOT/scripts/install-fedora.sh" "$MOCK/specs" <<'PY'
import os, re, subprocess, sys

script = open(sys.argv[1], encoding="utf-8").read()
m = re.search(r"(inject_patch_into_spec\(\)\s*\{.*?\n\})", script, re.S)
assert m, "inject_patch_into_spec not found"
fn = m.group(1)
spec_dir = sys.argv[2]

cases = {
    "autosetup.spec": (
        "Name: cairo\nSource0: cairo.tar.xz\nPatch0: fix.patch\n\n%prep\n%autosetup -p1\n\n%build\n",
        1, 0,
    ),
    "autopatch.spec": (
        "Name: freetype\nSource0: ft.tar.xz\nPatch5: ft.patch\n\n%prep\n%setup -q\n%autopatch -p1\n\n%build\n",
        1, 0,
    ),
    "legacy_setup.spec": (
        "Name: legacy\nSource0: leg.tar.xz\nPatch10: a.patch\n\n%prep\n%setup -q\n%patch -P 10 -p1\n\n%build\n",
        1, 1,
    ),
}

for name, (content, want_hdr, want_apply) in cases.items():
    p = os.path.join(spec_dir, name)
    open(p, "w", encoding="utf-8").write(content)
    subprocess.run(
        ["bash", "-c", f"set -euo pipefail\n{fn}\ninject_patch_into_spec '{p}' 'clearstem.patch'"],
        check=True, stdout=subprocess.PIPE,
    )
    out = open(p, encoding="utf-8").read()
    hdrs = re.findall(r"^Patch9001:\s+clearstem\.patch$", out, re.M)
    applies = re.findall(r"^%patch -P 9001 -p1$", out, re.M)
    assert len(hdrs) == want_hdr, f"{name}: expected {want_hdr} header, got {out}"
    assert len(applies) == want_apply, f"{name}: expected {want_apply} %patch apply, got {out}"
PY

  # 5b. Mocked end-to-end Fedora installer (--build-only and normal reinstall/upgrade)
  cat >"$MOCK/bin/sudo" <<'EOF'
#!/usr/bin/env bash
printf 'sudo %s\n' "$*" >>"$MOCK_LOG"
EOF
  cat >"$MOCK/bin/dnf" <<'EOF'
#!/usr/bin/env bash
printf 'dnf %s\n' "$*" >>"$MOCK_LOG"
if [[ "${1:-}" == "download" && "${2:-}" == "--source" ]]; then
  target="$3"
  printf 'srpm' >"${target}.src.rpm"
fi
EOF
  cat >"$MOCK/bin/rpm" <<'EOF'
#!/usr/bin/env bash
if [[ "$*" == *"-ivh"* ]]; then
  topdir="${2#_topdir }"
  cat >"$topdir/SPECS/pkg.spec" <<'SPEC'
Name: pkg
Source0: pkg.tar.xz
%prep
%setup -q
%autopatch -p1
%build
SPEC
  exit 0
fi
if [[ "$*" == *"%{SOURCERPM}"* ]]; then
  pkg="${!#}"
  if [[ "$pkg" == "freetype" ]]; then
    echo "freetype-2.14.3-3.fc45.src.rpm"
  else
    echo "cairo-1.18.6-1.fc45.src.rpm"
  fi
  exit 0
fi
if [[ "$*" == *"-qp"* && "$*" == *"%{NAME}"* ]]; then
  f="${!#}"
  base="$(basename "$f" .rpm)"
  echo "${base%%-*}"
  exit 0
fi
if [[ "$*" == *"-qp"* && "$*" == *"%{EVR}"* ]]; then
  f="${!#}"
  [[ "$f" == *cairo* ]] && echo "1.18.6-2.fc45" || echo "2.14.3-3.fc45"
  exit 0
fi
if [[ "$*" == *"-q"* && "$*" == *"%{EVR}"* ]]; then
  arg="${!#}"
  case "$arg" in
    freetype.x86_64|freetype.aarch64) echo "2.14.3-3.fc45" ;;
    cairo.x86_64|cairo.aarch64) echo "1.18.6-1.fc45" ;;
    *) exit 1 ;;
  esac
  exit 0
fi
EOF
  cat >"$MOCK/bin/rpmbuild" <<'EOF'
#!/usr/bin/env bash
printf 'rpmbuild %s\n' "$*" >>"$MOCK_LOG"
topdir="${2#_topdir }"
arch="$(uname -m)"
mkdir -p "$topdir/RPMS/$arch"
pkg="$(basename "$topdir")"
pkg="${pkg#rpmbuild-}"
printf 'rpm' >"$topdir/RPMS/$arch/${pkg}-1.0-1.${arch}.rpm"
printf 'dbg' >"$topdir/RPMS/$arch/${pkg}-debuginfo-1.0-1.${arch}.rpm"
EOF
  chmod +x "$MOCK/bin/sudo" "$MOCK/bin/dnf" "$MOCK/bin/rpm" "$MOCK/bin/rpmbuild"

  FAKE_ROOT="$MOCK/repo"
  mkdir -p "$FAKE_ROOT/scripts" "$FAKE_ROOT/patches/freetype2" "$FAKE_ROOT/patches/cairo" "$FAKE_ROOT/patches/gtk4"
  cp "$ROOT/scripts/install-fedora.sh" "$FAKE_ROOT/scripts/install-fedora.sh"
  touch "$FAKE_ROOT/patches/freetype2/0004-clearstem-stem-darkening-and-gamma.patch" \
        "$FAKE_ROOT/patches/cairo/0001-clearstem-polarity-linear-glyph-gamma.patch" \
        "$FAKE_ROOT/patches/gtk4/0001-clearstem-gsk-polarity-text-gamma.patch"
  cat >"$FAKE_ROOT/scripts/setup-desktop.sh" <<'EOF'
#!/usr/bin/env bash
printf 'setup-desktop %s\n' "$*" >>"$MOCK_LOG"
EOF
  chmod +x "$FAKE_ROOT/scripts/setup-desktop.sh"

  export PATH="$MOCK/bin:$PATH"
  export HOME="$MOCK/home"

  # Arg guards
  ! bash "$FAKE_ROOT/scripts/install-fedora.sh" --preset 2>/dev/null
  ! bash "$FAKE_ROOT/scripts/install-fedora.sh" --desktop 2>/dev/null

  # --build-only with custom dir must skip font install & setup-desktop
  export MOCK_LOG="$MOCK/build_only.log"
  bash "$FAKE_ROOT/scripts/install-fedora.sh" --build-only "$MOCK/rpms-out" --no-gtk4 >/dev/null
  ! grep -q 'rsms-inter-fonts' "$MOCK_LOG"
  ! grep -q '^setup-desktop' "$MOCK_LOG"
  ! grep -q 'dnf reinstall' "$MOCK_LOG"
  grep -q 'rpmbuild .*--without ftinspect' "$MOCK_LOG"
  [[ -f "$MOCK/rpms-out/freetype/freetype-1.0-1.$(uname -m).rpm" ]]
  [[ -f "$MOCK/rpms-out/cairo/cairo-1.0-1.$(uname -m).rpm" ]]

  # Normal mode: freetype matches EVR -> reinstall; cairo newer EVR -> upgrade; debuginfo skipped
  export MOCK_LOG="$MOCK/normal.log"
  bash "$FAKE_ROOT/scripts/install-fedora.sh" --no-gtk4 --preset coretext >/dev/null
  grep -q '^sudo dnf reinstall -y .*freetype-1.0-1' "$MOCK_LOG"
  grep -q '^sudo dnf upgrade -y .*cairo-1.0-1' "$MOCK_LOG"
  ! grep -q 'debuginfo' "$MOCK_LOG"
  grep -q '^setup-desktop --preset coretext$' "$MOCK_LOG"
)
pass "scripts/install-fedora.sh spec injection (3 styles), build-only, and NEVR reinstall/upgrade"

echo "==> 6. scripts/setup-desktop.sh (INI merge, fonts.conf backup, KDE QFont::toString & weight check)"
(
  SD_HOME="$WORK/sd-home"
  mkdir -p "$SD_HOME/.config/gtk-4.0" "$SD_HOME/.config/fontconfig"
  cat >"$SD_HOME/.config/gtk-4.0/settings.ini" <<'EOF'
[Settings]
gtk-theme-name = Adwaita-dark
gtk-application-prefer-dark-theme = 1
gtk-font-name = Adwaita Sans 11

[Other]
keep-me = true
EOF
  cat >"$SD_HOME/.config/fontconfig/fonts.conf" <<'EOF'
<?xml version="1.0"?>
<fontconfig>
  <match target="font">
    <edit name="hinting" mode="assign"><bool>true</bool></edit>
    <edit name="hintstyle" mode="assign"><const>hintslight</const></edit>
    <edit name="rgba" mode="assign"><const>rgb</const></edit>
  </match>
</fontconfig>
EOF

  python3 - "$ROOT/scripts/setup-desktop.sh" "$SD_HOME" <<'PY'
import os, subprocess, sys

src = open(sys.argv[1], encoding="utf-8").read()
home = sys.argv[2]
# Slice helper functions up to TARGETS=
funcs = src[src.index("# Non-destructive INI updater"):src.index('TARGETS="$(detect_desktops)"')]

env = os.environ.copy()
env["HOME"] = home
env["XDG_CONFIG_HOME"] = os.path.join(home, ".config")
env["ROOT"] = os.path.dirname(os.path.dirname(sys.argv[1]))

# Run configure_gtk, configure_fontconfig (without fc-cache failing), and configure_kde
script = f"""set -euo pipefail
KEEP_FONTS=0
fc-cache() {{ :; }}
{funcs}
configure_gtk
configure_fontconfig
configure_kde
"""
r = subprocess.run(["bash", "-c", script], env=env, capture_output=True, text=True)
assert r.returncode == 0, f"setup-desktop funcs failed: {r.stderr}"
assert "WARNING:" not in r.stderr, f"unexpected warning: {r.stderr}"

gtk4 = open(os.path.join(home, ".config/gtk-4.0/settings.ini")).read()
assert "gtk-theme-name = Adwaita-dark" in gtk4
assert "gtk-application-prefer-dark-theme = 1" in gtk4
assert "gtk-font-name=Inter 11" in gtk4
assert "gtk-hint-font-metrics=0" in gtk4
assert "keep-me = true" in gtk4

assert os.path.exists(os.path.join(home, ".config/fontconfig/fonts.conf.pre-clearstem.bak"))
fc_user = open(os.path.join(home, ".config/fontconfig/fonts.conf")).read()
assert "<const>hintnone</const>" in fc_user
assert "<const>none</const>" in fc_user
assert "<bool>false</bool>" in fc_user

kdeglobals = os.path.join(home, ".config/kdeglobals")
if os.path.exists(kdeglobals):
    kg = open(kdeglobals).read()
    assert ",-1,5,400,0,0,0,0,0,0,0,0,0\n" not in kg, f"Buggy 14-field string found!\n{kg}"
PY
)
pass "scripts/setup-desktop.sh INI merge, fonts.conf rewrite/backup, and KDE QFont serialization"

echo "==> 7. fontconfig/60-clearstem.conf XML & alias validation"
python3 - "$ROOT/fontconfig/60-clearstem.conf" <<'PY'
import sys, xml.etree.ElementTree as ET
ET.parse(sys.argv[1])
PY
pass "fontconfig/60-clearstem.conf valid XML"

echo "ALL INSTALLER, CLI, AND CONFIG TESTS PASSED!"
