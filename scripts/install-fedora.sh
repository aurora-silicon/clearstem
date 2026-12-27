#!/usr/bin/env bash
set -euo pipefail

# Clearstem Fedora installer (GNOME, KDE Plasma, Hyprland, Sway, Niri, generic Wayland; x86_64 & aarch64)
# Rebuilds Fedora's matching SRPMs for freetype, cairo, and gtk4 with the Clearstem patches applied.
#
# Options:
#   --no-gtk4                                                 Skip building gtk4 (FreeType + Cairo only)
#   --desktop <auto|gnome|kde|hyprland|all>                   Target desktop environment (default: auto)
#   --preset <coretext|oled|accurate|retina|stock|balanced>   Initial Clearstem preset (default: coretext)
#   --keep-fonts                                              Skip installing/changing UI font families
#   --build-only                                              Build patched RPMs into ./clearstem-rpms without installing

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

WITH_GTK4=1
KEEP_FONTS=0
BUILD_ONLY=0
BUILD_ONLY_DIR=""
SETUP_ARGS=()

usage() {
  cat <<'EOF'
Usage: ./scripts/install-fedora.sh [options]

Options:
  --no-gtk4                                                 Skip building gtk4 (FreeType + Cairo only)
  --desktop <auto|gnome|kde|hyprland|all>                   Target desktop environment (default: auto)
  --preset <coretext|oled|accurate|retina|stock|balanced>   Initial Clearstem preset (default: coretext)
  --keep-fonts                                              Skip installing/changing UI font families
  --build-only [dir]                                        Build RPMs into dir (default: ./clearstem-rpms) without installing
  -h, --help                                                Show this help
EOF
}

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
      KEEP_FONTS=1
      SETUP_ARGS+=("$1")
      shift
      ;;
    --build-only)
      BUILD_ONLY=1
      if [[ -n "${2:-}" && "$2" != -* ]]; then
        BUILD_ONLY_DIR="$2"
        shift 2
      else
        shift
      fi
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

if [[ "$BUILD_ONLY" -eq 1 ]]; then
  BUILD_ONLY_DIR="${BUILD_ONLY_DIR:-$PWD/clearstem-rpms}"
  mkdir -p -- "$BUILD_ONLY_DIR"
  BUILD_ONLY_DIR="$(cd -- "$BUILD_ONLY_DIR" && pwd)"
fi

echo "==> Installing RPM build tools"
sudo dnf install -y rpm-build rpmdevtools dnf-plugins-core patch git

if [[ "$KEEP_FONTS" -eq 0 && "$BUILD_ONLY" -eq 0 ]]; then
  echo "==> Installing open-source font stack (Inter, Source Serif)"
  sudo dnf install -y --skip-unavailable rsms-inter-fonts adobe-source-serif-pro-fonts || true
fi

inject_patch_into_spec() {
  local spec="$1"
  local patch_name="$2"
  python3 - "$spec" "$patch_name" <<'PY'
import re, sys

spec_path, patch_name = sys.argv[1], sys.argv[2]
lines = open(spec_path, "r", encoding="utf-8").read().splitlines()

# Find highest PatchN number and the last Patch/Source line in the preamble.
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
insert_at = (last_patch_idx if last_patch_idx is not None else last_source_idx)
if insert_at is None:
    raise SystemExit(f"Could not find Patch/Source header in {spec_path}")

lines.insert(insert_at + 1, f"Patch{patch_num}: {patch_name}")

# %autosetup and %autopatch apply all PatchN automatically; for legacy %setup specs,
# inject %patch explicitly so we never double-apply the patch.
has_autoapply = any(re.match(r"^\s*%(autosetup|autopatch)\b", l) for l in lines)
if not has_autoapply:
    prep_idx = None
    last_apply_idx = None
    for i, line in enumerate(lines):
        if re.match(r"^\s*%prep\b", line):
            prep_idx = i
        elif prep_idx is not None and re.match(r"^\s*%(build|install|check|files)\b", line):
            break
        elif prep_idx is not None and re.match(r"^\s*%(patch\d*|setup)\b", line):
            last_apply_idx = i
    if last_apply_idx is None:
        raise SystemExit(f"Could not find %setup/%patch in %prep of {spec_path}")
    lines.insert(last_apply_idx + 1, f"%patch -P {patch_num} -p1")

open(spec_path, "w", encoding="utf-8").write("\n".join(lines) + "\n")
print(f"    Injected Patch{patch_num}: {patch_name} into {spec_path}")
PY
}

build_and_install_srpm() {
  local pkg="$1"
  local patch_src="$2"
  shift 2
  local extra_rpmbuild_args=("$@")
  local patch_name
  patch_name="$(basename "$patch_src")"
  local topdir="$WORK/rpmbuild-$pkg"

  echo "==> Downloading SRPM for $pkg"
  mkdir -p "$topdir"/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS}
  # Prefer the exact installed source NEVR to preserve multilib (.i686) parity and
  # ensure `dnf reinstall` matches the installed version; fall back to repo latest.
  local installed_srpm=""
  installed_srpm="$(rpm -q --qf '%{SOURCERPM}\n' "$pkg" 2>/dev/null | head -n 1 | sed 's/\.src\.rpm$//' || true)"
  if [[ -n "$installed_srpm" && "$installed_srpm" != "(none)" ]]; then
    (cd "$topdir/SRPMS" && dnf download --source "$installed_srpm") || \
      (cd "$topdir/SRPMS" && dnf download --source "$pkg")
  else
    (cd "$topdir/SRPMS" && dnf download --source "$pkg")
  fi

  local srpms=("$topdir"/SRPMS/*.src.rpm)
  if [[ ! -f "${srpms[0]}" ]]; then
    echo "Error: failed to download SRPM for $pkg" >&2
    exit 1
  fi
  local srpm="${srpms[0]}"

  echo "==> Installing build dependencies for $pkg"
  sudo dnf builddep -y "$srpm"

  echo "==> Unpacking $srpm and injecting $patch_name"
  rpm --define "_topdir $topdir" -ivh "$srpm" >/dev/null
  cp "$patch_src" "$topdir/SOURCES/$patch_name"

  local specs=("$topdir"/SPECS/*.spec)
  if [[ ! -f "${specs[0]}" ]]; then
    echo "Error: no .spec file found in $srpm" >&2
    exit 1
  fi
  local spec="${specs[0]}"
  inject_patch_into_spec "$spec" "$patch_name"

  echo "==> Building patched $pkg RPMs (this may take a few minutes)"
  rpmbuild --define "_topdir $topdir" -bb --nocheck ${extra_rpmbuild_args[@]+"${extra_rpmbuild_args[@]}"} "$spec"

  if [[ "$BUILD_ONLY" -eq 1 ]]; then
    mkdir -p "$BUILD_ONLY_DIR/$pkg"
    cp "$topdir"/RPMS/*/*.rpm "$BUILD_ONLY_DIR/$pkg/"
    echo "    Saved built RPMs to $BUILD_ONLY_DIR/$pkg/"
    return
  fi

  # Reinstall or upgrade only the subpackages currently installed on this system
  # (skipping debuginfo/debugsource) to preserve exact NEVR parity with multilib (.i686).
  local arch
  arch="$(uname -m)"
  local to_reinstall=()
  local to_upgrade=()
  local rpm_file rpm_name rpm_nevr inst_nevr
  for rpm_file in "$topdir"/RPMS/"$arch"/*.rpm "$topdir"/RPMS/noarch/*.rpm; do
    [[ -f "$rpm_file" ]] || continue
    rpm_name="$(rpm -qp --qf '%{NAME}' "$rpm_file" 2>/dev/null || true)"
    case "$rpm_name" in
      *-debuginfo|*-debugsource) continue ;;
    esac
    rpm_nevr="$(rpm -qp --qf '%{EVR}' "$rpm_file" 2>/dev/null || true)"
    inst_nevr="$(rpm -q --qf '%{EVR}' "${rpm_name}.${arch}" 2>/dev/null || rpm -q --qf '%{EVR}' "${rpm_name}.noarch" 2>/dev/null || true)"
    [[ -n "$inst_nevr" ]] || continue
    if [[ "$rpm_nevr" == "$inst_nevr" ]]; then
      to_reinstall+=("$rpm_file")
    else
      to_upgrade+=("$rpm_file")
    fi
  done

  if [[ ${#to_reinstall[@]} -eq 0 && ${#to_upgrade[@]} -eq 0 ]]; then
    echo "Error: no matching installed RPMs found for $pkg" >&2
    exit 1
  fi

  if [[ ${#to_reinstall[@]} -gt 0 ]]; then
    echo "==> Reinstalling patched $pkg packages: ${to_reinstall[*]##*/}"
    sudo dnf reinstall -y "${to_reinstall[@]}"
  fi
  if [[ ${#to_upgrade[@]} -gt 0 ]]; then
    echo "==> Upgrading to patched $pkg packages: ${to_upgrade[*]##*/}"
    sudo dnf upgrade -y "${to_upgrade[@]}"
  fi
}

# Skip optional Qt6 ftinspect demo (hits GCC 16 -isystem /usr/include cstdlib bug on Fedora 45+)
build_and_install_srpm "freetype" "$ROOT/patches/freetype2/0004-clearstem-stem-darkening-and-gamma.patch" --without ftinspect
build_and_install_srpm "cairo" "$ROOT/patches/cairo/0001-clearstem-polarity-linear-glyph-gamma.patch"

if [[ "$WITH_GTK4" -eq 1 ]]; then
  build_and_install_srpm "gtk4" "$ROOT/patches/gtk4/0001-clearstem-gsk-polarity-text-gamma.patch"
fi

if [[ "$BUILD_ONLY" -eq 0 ]]; then
  bash "$ROOT/scripts/setup-desktop.sh" "${SETUP_ARGS[@]}"
  echo "Run 'clearstem status' or 'clearstem preset <coretext|oled|accurate|retina|stock>' anytime."
  echo "Note: on compositors not started by systemd (e.g. tema), source ~/.config/environment.d/10-clearstem.conf before launch."
else
  echo "Build complete. Patched RPMs saved under $BUILD_ONLY_DIR/."
fi
