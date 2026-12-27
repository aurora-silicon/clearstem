#!/usr/bin/env bash
# Build a self-contained, checksummed Clearstem experimental desktop evaluation bundle
# and standalone shareable visual study archive.
#
# Usage:
#   ./build-experimental-release.sh [--out-dir DIR] [--version VER] [--check]
#
# Outputs:
#   <out-dir>/clearstem-auto-experimental-<ver>.tar.gz
#   <out-dir>/clearstem-auto-experimental-<ver>.tar.gz.sha256
#   <out-dir>/clearstem-blind-study-v1.html
#   <out-dir>/clearstem-blind-study-v1.html.sha256

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../../.." && pwd)"
OUT_DIR="${REPO_ROOT}/experiments/pgoc/release/dist"
VERSION="v0.1-exp"
CHECK_ONLY=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --out-dir) OUT_DIR="$2"; shift 2 ;;
    --version) VERSION="$2"; shift 2 ;;
    --check)   CHECK_ONLY=1; shift ;;
    -h|--help)
      sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) echo "Unknown argument: $1" >&2; exit 2 ;;
  esac
done

REQUIRED_FILES=(
  "bin/clearstem"
  "experiments/pgoc/patches/freetype2/0005-experimental-pgoc-optical-compensation.patch"
  "experiments/pgoc/patches/skia/0001-experimental-skia-fontations-optical-compensation.patch"
  "experiments/pgoc/arch/install-arch-pgoc.sh"
  "experiments/pgoc/arch/freetype2-clearstem-pgoc/PKGBUILD"
  "experiments/pgoc/fedora/install-fedora-pgoc.sh"
  "experiments/pgoc/eval_study/blind_study.html"
  "experiments/pgoc/eval_study/analyze_study.py"
  "experiments/pgoc/eval_study/key_sealed.json"
  "experiments/pgoc/eval_study/README.md"
  "experiments/pgoc/BROWSER_COVERAGE.md"
  "experiments/pgoc/LINEAR_HDR_ARCHITECTURE.md"
  "experiments/pgoc/PATENT_CLEARANCE_DOSSIER.md"
  "experiments/pgoc/MAINTAINER_NOTES.md"
  "experiments/pgoc/README.md"
)

missing=0
for rel in "${REQUIRED_FILES[@]}"; do
  if [[ ! -f "${REPO_ROOT}/${rel}" ]]; then
    echo "MISSING required release artifact: ${rel}" >&2
    missing=1
  fi
done
if [[ "${missing}" -ne 0 ]]; then
  exit 1
fi

# Verify blind_study.html contains zero leaked method identifiers
python3 - "${REPO_ROOT}/experiments/pgoc/eval_study/blind_study.html" << 'PY'
import sys
txt = open(sys.argv[1], "r", encoding="utf-8").read().lower()
for bad in ("unified_auto", "pgoc_035", "coretext", "stock"):
    assert bad not in txt, f"Blinding violation: found {bad!r} in blind_study.html"
PY

mkdir -p "${OUT_DIR}"
BUNDLE_NAME="clearstem-auto-experimental-${VERSION}"
STAGE="$(mktemp -d)"
trap 'rm -rf "${STAGE}"' EXIT

ROOT="${STAGE}/${BUNDLE_NAME}"
mkdir -p "${ROOT}"/{bin,patches/freetype2,patches/skia,arch/freetype2-clearstem-pgoc,fedora,study,docs}

cp "${REPO_ROOT}/bin/clearstem" "${ROOT}/bin/clearstem"
chmod +x "${ROOT}/bin/clearstem"

cp "${REPO_ROOT}/experiments/pgoc/patches/freetype2/0005-experimental-pgoc-optical-compensation.patch" \
   "${ROOT}/patches/freetype2/"
cp "${REPO_ROOT}/experiments/pgoc/patches/skia/0001-experimental-skia-fontations-optical-compensation.patch" \
   "${ROOT}/patches/skia/"

cp "${REPO_ROOT}/experiments/pgoc/arch/install-arch-pgoc.sh" "${ROOT}/arch/"
chmod +x "${ROOT}/arch/install-arch-pgoc.sh"
cp "${REPO_ROOT}/experiments/pgoc/arch/freetype2-clearstem-pgoc/PKGBUILD" \
   "${ROOT}/arch/freetype2-clearstem-pgoc/"

cp "${REPO_ROOT}/experiments/pgoc/fedora/install-fedora-pgoc.sh" "${ROOT}/fedora/"
chmod +x "${ROOT}/fedora/install-fedora-pgoc.sh"

cp "${REPO_ROOT}/experiments/pgoc/eval_study/blind_study.html" \
   "${ROOT}/study/clearstem-blind-study-v1.html"
cp "${REPO_ROOT}/experiments/pgoc/eval_study/analyze_study.py" \
   "${REPO_ROOT}/experiments/pgoc/eval_study/key_sealed.json" \
   "${REPO_ROOT}/experiments/pgoc/eval_study/README.md" \
   "${ROOT}/study/"

cp "${REPO_ROOT}/experiments/pgoc/README.md" \
   "${REPO_ROOT}/experiments/pgoc/BROWSER_COVERAGE.md" \
   "${REPO_ROOT}/experiments/pgoc/LINEAR_HDR_ARCHITECTURE.md" \
   "${REPO_ROOT}/experiments/pgoc/PATENT_CLEARANCE_DOSSIER.md" \
   "${REPO_ROOT}/experiments/pgoc/MAINTAINER_NOTES.md" \
   "${ROOT}/docs/"

GIT_SHA="$(git -C "${REPO_ROOT}" rev-parse --short HEAD 2>/dev/null || echo unknown)"
cat > "${ROOT}/QUICKSTART.md" << EOF
# Clearstem Experimental Auto Font Smoothing (${VERSION}, commit ${GIT_SHA})

> **Experimental Release:** Opt-in evaluation bundle for Clearstem's frozen sRGB Auto Font Smoothing candidate (\`smooth:optical-compensation=auto\`). Shipping presets (\`coretext\`, \`oled\`, \`accurate\`, \`retina\`, \`stock\`) remain untouched.

## 1. Quick Desktop Evaluation (Arch / Omarchy)

\`\`\`bash
# Install patched FreeType 2.15.0 alongside clean rollback
./arch/install-arch-pgoc.sh

# Enable Auto Font Smoothing (clears legacy Clearstem gamma vars automatically)
./bin/clearstem auto

# Clean instant rollback to stock FreeType
./arch/install-arch-pgoc.sh --rollback
\`\`\`

## 2. Quick Desktop Evaluation (Fedora / Aurora / Silverblue)

\`\`\`bash
./fedora/install-fedora-pgoc.sh
./bin/clearstem auto

# Clean rollback
./fedora/install-fedora-pgoc.sh --rollback
\`\`\`

## 3. Standalone Blind Visual Study (No Installation Required)

Open \`study/clearstem-blind-study-v1.html\` directly in any desktop browser (offline, zero backend, zero leaked method names). On completion, download your anonymized JSON or click **Copy GitHub Feedback Markdown** to share results.

## 4. Browser & Engine Coverage

- **Live-verified with patched FreeType \`0005\`:** GTK4/Pango, Qt6, Kitty, WebKitGTK 6.0, Mozilla Firefox 162.0.2.
- **Live-verified with Skia + Fontations patch (\`patches/skia/0001-experimental-skia-fontations-optical-compensation.patch\`):** Upstream Skia \`SkTypeface_Fontations\` + \`SkCanvas\` build.
- **Unbuilt stock Chromium/Electron binaries:** Require building Chromium with the verified Skia patch; prebuilt stock Chromium ignores \`FREETYPE_PROPERTIES\`. See \`docs/BROWSER_COVERAGE.md\`.
EOF

(
  cd "${ROOT}"
  find . -type f ! -name SHA256SUMS | sort | xargs sha256sum > SHA256SUMS
)

TARBALL="${OUT_DIR}/${BUNDLE_NAME}.tar.gz"
STUDY_STANDALONE="${OUT_DIR}/clearstem-blind-study-v1.html"

tar -C "${STAGE}" --sort=name --owner=0 --group=0 --numeric-owner -czf "${TARBALL}" "${BUNDLE_NAME}"
cp "${ROOT}/study/clearstem-blind-study-v1.html" "${STUDY_STANDALONE}"

(
  cd "${OUT_DIR}"
  sha256sum "$(basename "${TARBALL}")" > "$(basename "${TARBALL}").sha256"
  sha256sum "$(basename "${STUDY_STANDALONE}")" > "$(basename "${STUDY_STANDALONE}").sha256"
)

# Self-verify extracted archive checksums
VERIFY_DIR="$(mktemp -d)"
trap 'rm -rf "${STAGE}" "${VERIFY_DIR}"' EXIT
tar -C "${VERIFY_DIR}" -xzf "${TARBALL}"
(cd "${VERIFY_DIR}/${BUNDLE_NAME}" && sha256sum -c SHA256SUMS >/dev/null)
(cd "${OUT_DIR}" && sha256sum -c "$(basename "${TARBALL}").sha256" >/dev/null)
(cd "${OUT_DIR}" && sha256sum -c "$(basename "${STUDY_STANDALONE}").sha256" >/dev/null)

echo "Built & verified experimental release bundle:"
ls -lh "${TARBALL}" "${TARBALL}.sha256" "${STUDY_STANDALONE}" "${STUDY_STANDALONE}.sha256"

if [[ "${CHECK_ONLY}" -eq 1 ]]; then
  rm -rf "${OUT_DIR}"
  echo "Check mode complete (cleaned temporary dist output)."
fi
