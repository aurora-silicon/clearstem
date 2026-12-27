#!/usr/bin/env bash
set -euo pipefail

# Experimental Clearstem Auto-Smooth / PGOC FreeType installer for Fedora & Fedora Atomic (Aurora/Kinoite/Silverblue).
#
# Layers BOTH shipping Clearstem 0004 (default shipping presets remain 100% intact)
# AND experimental 0005 (unified automatic Font Smoothing + PGOC/Hydraulic, OFF by default)
# onto Fedora's matching FreeType SRPM.
#
# Usage:
#   ./install-fedora-pgoc.sh [--build-only [dir]] [--ostree] [--enable-auto]
#   ./install-fedora-pgoc.sh --rollback

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
PATCH_0004="$ROOT/patches/freetype2/0004-clearstem-stem-darkening-and-gamma.patch"
PATCH_0005="$ROOT/experiments/pgoc/patches/freetype2/0005-experimental-pgoc-optical-compensation.patch"

BUILD_ONLY=0
BUILD_ONLY_DIR=""
USE_OSTREE=0
ROLLBACK=0
ENABLE_AUTO=0

if [[ -f /run/ostree-booted ]]; then
  USE_OSTREE=1
fi

usage() {
  cat <<'EOF'
Usage: ./experiments/pgoc/fedora/install-fedora-pgoc.sh [options]

Experimental FreeType 0004+0005 installer for Fedora Workstation and Fedora Atomic / Aurora.
Shipping presets (coretext, oled, accurate, retina, stock) are completely preserved;
experimental optical-compensation is OFF by default until activated via `clearstem smooth on`.

Options:
  --build-only [dir]   Build patched FreeType RPMs into dir (default: ./clearstem-pgoc-rpms) without installing
  --ostree             Force rpm-ostree override replace/reset workflow (auto-detected on Aurora/Atomic)
  --enable-auto        After installing, activate `clearstem smooth on` (otherwise keep current preset)
  --rollback           Revert FreeType to Fedora repo stock (dnf reinstall / rpm-ostree override reset)
                       and roll Clearstem runtime preset back to `coretext` (or `stock` if not installed)
  -h, --help           Show this help
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --build-only)
      BUILD_ONLY=1
      if [[ -n "${2:-}" && "$2" != -* ]]; then
        BUILD_ONLY_DIR="$2"
        shift 2
      else
        shift
      fi
      ;;
    --ostree)
      USE_OSTREE=1
      shift
      ;;
    --enable-auto)
      ENABLE_AUTO=1
      shift
      ;;
    --rollback)
      ROLLBACK=1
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

if [[ "$ROLLBACK" -eq 1 ]]; then
  echo "==> Rolling back experimental Clearstem PGOC FreeType package"
  ARCH="$(uname -m)"
  if [[ "$USE_OSTREE" -eq 1 ]]; then
    echo "    Detected Fedora Atomic / Aurora (rpm-ostree)"
    RESET_PKGS=()
    for pkg in freetype freetype-devel; do
      if rpm -q "${pkg}.${ARCH}" >/dev/null 2>&1; then
        RESET_PKGS+=("$pkg")
      fi
    done
    [[ ${#RESET_PKGS[@]} -gt 0 ]] || RESET_PKGS=(freetype)
    sudo rpm-ostree override reset "${RESET_PKGS[@]}"
    echo "    Reboot to complete rpm-ostree rollback."
  else
    REINSTALL_PKGS=()
    for pkg in freetype freetype-devel; do
      if rpm -q "${pkg}.${ARCH}" >/dev/null 2>&1; then
        REINSTALL_PKGS+=("${pkg}.${ARCH}")
      fi
    done
    [[ ${#REINSTALL_PKGS[@]} -gt 0 ]] || REINSTALL_PKGS=(freetype)
    sudo dnf reinstall -y "${REINSTALL_PKGS[@]}"
  fi
  if command -v clearstem >/dev/null 2>&1; then
    clearstem preset coretext || clearstem preset stock
  elif [[ -x "$ROOT/bin/clearstem" ]]; then
    "$ROOT/bin/clearstem" preset coretext || "$ROOT/bin/clearstem" preset stock
  fi
  echo "Rollback complete."
  exit 0
fi

for f in "$PATCH_0004" "$PATCH_0005"; do
  if [[ ! -f "$f" ]]; then
    echo "Error: required patch missing: $f" >&2
    exit 1
  fi
done

if [[ "$BUILD_ONLY" -eq 1 ]]; then
  BUILD_ONLY_DIR="${BUILD_ONLY_DIR:-$PWD/clearstem-pgoc-rpms}"
  mkdir -p -- "$BUILD_ONLY_DIR"
  BUILD_ONLY_DIR="$(cd -- "$BUILD_ONLY_DIR" && pwd)"
fi

# On Fedora Atomic / Aurora, rpmbuild cannot install builddeps onto the immutable host directly;
# guide users cleanly if rpmbuild/dnf-plugins-core are not present (e.g. run --build-only in distrobox/toolbox).
if [[ "$USE_OSTREE" -eq 1 ]] && ! command -v rpmbuild >/dev/null 2>&1; then
  cat >&2 <<'EOF'
Detected Fedora Atomic / Aurora without host rpmbuild.
Recommended clean workflow on Aurora / Kinoite / Silverblue:
  1. Inside a Fedora toolbox/distrobox matching your Fedora release:
       ./experiments/pgoc/fedora/install-fedora-pgoc.sh --build-only ~/clearstem-pgoc-rpms
  2. Back on the Aurora host:
       sudo rpm-ostree override replace ~/clearstem-pgoc-rpms/freetype-*.rpm
       systemctl reboot
  3. After reboot, enable experimental automatic smoothing:
       clearstem smooth on        # or: clearstem preset pgoc-auto
  4. Instant rollback anytime:
       ./experiments/pgoc/fedora/install-fedora-pgoc.sh --rollback
EOF
  exit 2
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

if [[ "$USE_OSTREE" -eq 0 ]]; then
  echo "==> Installing RPM build tools (dnf4 & dnf5 compatible)"
  sudo dnf install -y rpm-build rpmdevtools 'dnf-command(download)' 'dnf-command(builddep)' patch git python3
fi

inject_patch_into_spec() {
  local spec="$1"
  local patch_name="$2"
  python3 - "$spec" "$patch_name" <<'PY'
import re, sys

spec_path, patch_name = sys.argv[1], sys.argv[2]
lines = open(spec_path, "r", encoding="utf-8").read().splitlines()

max_num = 9000
last_patch_idx = None
last_source_idx = None
for i, line in enumerate(lines):
    if re.match(r"^\s*%prep\b", line):
        break
    m = re.match(r"^\s*Patch(\d+)\s*:", line, re.IGNORECASE)
    if m:
        max_num = max(max_num, int(m.group(1)))
        last_patch_idx = i
    elif re.match(r"^\s*Patch\s*:", line, re.IGNORECASE):
        last_patch_idx = i
    elif re.match(r"^\s*Source\d*\s*:", line, re.IGNORECASE):
        last_source_idx = i

patch_num = max_num + 1
insert_at = last_patch_idx if last_patch_idx is not None else last_source_idx
if insert_at is None:
    raise SystemExit(f"Could not find Patch/Source header in {spec_path}")

lines.insert(insert_at + 1, f"Patch{patch_num}: {patch_name}")

has_autoapply = any(
    re.match(r"^\s*%autopatch\b", l)
    or (re.match(r"^\s*%autosetup\b", l) and not re.search(r"(^|\s)-N(\s|$)", l))
    for l in lines
)
if not has_autoapply:
    prep_idx = None
    last_apply_idx = None
    for i, line in enumerate(lines):
        if re.match(r"^\s*%prep\b", line):
            prep_idx = i
        elif prep_idx is not None and re.match(r"^\s*%(build|install|check|files)\b", line):
            break
        elif prep_idx is not None and re.match(r"^\s*%(patch\d*|autosetup|setup)\b", line):
            last_apply_idx = i
    if last_apply_idx is None:
        raise SystemExit(f"Could not find %setup/%patch in %prep of {spec_path}")
    lines.insert(last_apply_idx + 1, f"%patch -P {patch_num} -p1")

open(spec_path, "w", encoding="utf-8").write("\n".join(lines) + "\n")
print(f"    Injected Patch{patch_num}: {patch_name} into {spec_path}")
PY
}

TOPDIR="$WORK/rpmbuild-freetype"
mkdir -p "$TOPDIR"/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS}

echo "==> Downloading matching Fedora FreeType SRPM"
INSTALLED_SRPM="$(rpm -q --qf '%{SOURCERPM}\n' freetype 2>/dev/null | head -n 1 | sed 's/\.src\.rpm$//' || true)"
if [[ -n "$INSTALLED_SRPM" && "$INSTALLED_SRPM" != "(none)" ]]; then
  (cd "$TOPDIR/SRPMS" && dnf download --source "$INSTALLED_SRPM") || \
    (cd "$TOPDIR/SRPMS" && dnf download --source freetype)
else
  (cd "$TOPDIR/SRPMS" && dnf download --source freetype)
fi

SRPMS=("$TOPDIR"/SRPMS/*.src.rpm)
SRPM="${SRPMS[0]}"
[[ -f "$SRPM" ]] || { echo "Error: failed to download freetype SRPM" >&2; exit 1; }

if [[ "$USE_OSTREE" -eq 0 ]]; then
  echo "==> Installing FreeType build dependencies"
  sudo dnf builddep -y "$SRPM"
fi

echo "==> Unpacking $SRPM and injecting 0004 (Clearstem) + 0005 (experimental Auto-Smooth / PGOC)"
rpm --define "_topdir $TOPDIR" -ivh "$SRPM" >/dev/null
cp "$PATCH_0004" "$TOPDIR/SOURCES/$(basename "$PATCH_0004")"
cp "$PATCH_0005" "$TOPDIR/SOURCES/$(basename "$PATCH_0005")"

SPECS=("$TOPDIR"/SPECS/*.spec)
SPEC="${SPECS[0]}"
[[ -f "$SPEC" ]] || { echo "Error: no .spec found in $SRPM" >&2; exit 1; }

inject_patch_into_spec "$SPEC" "$(basename "$PATCH_0004")"
inject_patch_into_spec "$SPEC" "$(basename "$PATCH_0005")"

echo "==> Building patched FreeType RPMs (--without ftinspect)"
rpmbuild --define "_topdir $TOPDIR" -bb --nocheck --without ftinspect "$SPEC"

ARCH="$(uname -m)"
RPMS=()
for rpm_file in "$TOPDIR"/RPMS/"$ARCH"/*.rpm "$TOPDIR"/RPMS/noarch/*.rpm; do
  [[ -f "$rpm_file" ]] || continue
  rpm_name="$(rpm -qp --qf '%{NAME}' "$rpm_file" 2>/dev/null || true)"
  case "$rpm_name" in
    *-debuginfo|*-debugsource) continue ;;
  esac
  RPMS+=("$rpm_file")
done

# Sanity check: verify the freshly built freetype RPM actually contains 0005 (`optical-compensation`)
FT_MAIN_RPM=""
for rpm_file in "${RPMS[@]}"; do
  if [[ "$(rpm -qp --qf '%{NAME}' "$rpm_file" 2>/dev/null || true)" == "freetype" ]]; then
    FT_MAIN_RPM="$rpm_file"
    break
  fi
done
if [[ -n "$FT_MAIN_RPM" ]] && command -v rpm2cpio >/dev/null 2>&1 && command -v cpio >/dev/null 2>&1; then
  VERIFY_DIR="$WORK/verify-rpm"
  mkdir -p "$VERIFY_DIR"
  (cd "$VERIFY_DIR" && rpm2cpio "$FT_MAIN_RPM" | cpio -idm --quiet 2>/dev/null)
  FT_SO="$(find "$VERIFY_DIR" -name 'libfreetype.so.6.*' -type f | head -n 1 || true)"
  if [[ -n "$FT_SO" ]] && ! grep -qa "optical-compensation" "$FT_SO"; then
    echo "Error: built $FT_MAIN_RPM is missing 0005 optical-compensation symbols!" >&2
    exit 1
  fi
  echo "==> Verified 0005 optical-compensation symbols in $(basename "$FT_MAIN_RPM")"
fi

if [[ "$BUILD_ONLY" -eq 1 ]]; then
  cp "${RPMS[@]}" "$BUILD_ONLY_DIR/"
  echo "Build complete. Experimental FreeType RPMs saved under $BUILD_ONLY_DIR/:"
  ls -1 "$BUILD_ONLY_DIR"/*.rpm
  echo ""
  echo "Install on Fedora Workstation: sudo dnf reinstall -y $BUILD_ONLY_DIR/freetype-*.rpm"
  echo "Install on Aurora / Atomic:    sudo rpm-ostree override replace $BUILD_ONLY_DIR/freetype-*.rpm && systemctl reboot"
  exit 0
fi

if [[ "$ARCH" == "x86_64" ]] && rpm -q freetype.i686 >/dev/null 2>&1; then
  echo "Note: 32-bit freetype.i686 is installed; it stays on stock Fedora FreeType (EVR matches, safe)."
fi

# Filter to currently installed subpackages (preserves multilib parity)
MATCHED_RPMS=()
for rpm_file in "${RPMS[@]}"; do
  rpm_name="$(rpm -qp --qf '%{NAME}' "$rpm_file" 2>/dev/null || true)"
  if rpm -q "${rpm_name}.${ARCH}" >/dev/null 2>&1 || rpm -q "${rpm_name}.noarch" >/dev/null 2>&1; then
    MATCHED_RPMS+=("$rpm_file")
  fi
done
[[ ${#MATCHED_RPMS[@]} -gt 0 ]] || { echo "Error: no matching installed freetype RPMs found" >&2; exit 1; }

if [[ "$USE_OSTREE" -eq 1 ]]; then
  echo "==> Applying rpm-ostree override replace: ${MATCHED_RPMS[*]##*/}"
  sudo rpm-ostree override replace "${MATCHED_RPMS[@]}"
  echo "Override staged. Reboot to activate, then run 'clearstem smooth on'."
else
  echo "==> Installing patched FreeType RPMs via dnf: ${MATCHED_RPMS[*]##*/}"
  sudo dnf reinstall -y "${MATCHED_RPMS[@]}" || sudo dnf upgrade -y "${MATCHED_RPMS[@]}"
fi

if [[ "$ENABLE_AUTO" -eq 1 ]]; then
  "$ROOT/bin/clearstem" smooth on
  if [[ "$USE_OSTREE" -eq 1 ]]; then
    echo "Note: reboot to boot into the staged rpm-ostree deployment so optical-compensation=auto takes effect."
  fi
else
  echo "Installed with optical-compensation OFF by default (shipping presets intact)."
  echo "Enable anytime:  $ROOT/bin/clearstem smooth on"
  echo "Rollback preset: $ROOT/bin/clearstem preset coretext"
  echo "Rollback pkg:    $0 --rollback"
fi
