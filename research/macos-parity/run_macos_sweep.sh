#!/usr/bin/env bash
# macOS CoreGraphics / CoreText Empirical Optical Dilation Characterization Runner
#
# Safely sweeps AppleFontSmoothing levels 0, 1, 2, 3 in fresh child processes
# (because CoreGraphics caches AppleFontSmoothing per-process at startup),
# always restoring the user's original AppleFontSmoothing preference via trap.
#
# Usage:
#   ./run_macos_sweep.sh [--font-dir /path/to/corpus_fonts] [--include-system-fonts] [--out-dir /path/to/out]

set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "ERROR: run_macos_sweep.sh must be executed on macOS (Darwin). Detected: $(uname -s)" >&2
    exit 1
fi

DIR="$(cd "$(dirname "$0")" && pwd)"
BUILD_DIR="$DIR/.build"
FONT_DIR=""
OUT_DIR=""
INCLUDE_SYSTEM_FONTS=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --font-dir)
            FONT_DIR="${2:?missing path after --font-dir}"
            shift 2
            ;;
        --out-dir)
            OUT_DIR="${2:?missing path after --out-dir}"
            shift 2
            ;;
        --include-system-fonts)
            INCLUDE_SYSTEM_FONTS=1
            shift
            ;;
        -h|--help)
            sed -n '2,10p' "$0"
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 1
            ;;
    esac
done

ARCH="$(uname -m)"
OS_PRODUCT="$(sw_vers -productVersion)"
OS_BUILD="$(sw_vers -buildVersion)"

if [[ -z "$OUT_DIR" ]]; then
    OUT_DIR="$DIR/results/macos_${OS_BUILD}_${ARCH}"
fi

mkdir -p "$BUILD_DIR" "$OUT_DIR"

echo "==> Host: macOS ${OS_PRODUCT} (${OS_BUILD}) on ${ARCH}"
echo "==> Output directory: ${OUT_DIR}"

# ---------------------------------------------------------------------------
# 1. Compile macos_dilation_sweep.m (strict -Wall -Wextra)
# ---------------------------------------------------------------------------
BIN="$BUILD_DIR/macos_dilation_sweep"
echo "==> Compiling macos_dilation_sweep.m ..."
clang -O2 -Wall -Wextra \
    -framework CoreText \
    -framework CoreGraphics \
    -framework Foundation \
    -framework CoreFoundation \
    "$DIR/macos_dilation_sweep.m" -o "$BIN"

# ---------------------------------------------------------------------------
# 2. Discover fonts (exact Linux corpus binaries if supplied, else/plus macOS system fonts)
# ---------------------------------------------------------------------------
FONT_ARGS=()
RESOLVED_PATHS=()

add_font_if_exists() {
    local id="$1"
    local style="$2"
    local script="$3"
    local path="$4"
    local idx="${5:-0}"
    local wght="${6:-0}"
    if [[ -f "$path" ]]; then
        FONT_ARGS+=(--font "${id}:${style}:${script}:${path}:${idx}:${wght}")
        RESOLVED_PATHS+=("$path")
        return 0
    fi
    return 1
}

find_in_font_dir() {
    local name="$1"
    if [[ -n "$FONT_DIR" && -d "$FONT_DIR" ]]; then
        if [[ -f "$FONT_DIR/$name" ]]; then
            echo "$FONT_DIR/$name"
            return 0
        fi
        local found
        found="$(find "$FONT_DIR" -maxdepth 3 -type f -name "$name" 2>/dev/null | head -n 1 || true)"
        if [[ -n "$found" ]]; then
            echo "$found"
            return 0
        fi
    fi
    return 1
}

if [[ -n "$FONT_DIR" ]]; then
    echo "==> Scanning --font-dir: $FONT_DIR"
    p="$(find_in_font_dir 'InterVariable.ttf' || true)"
    [[ -n "$p" ]] && add_font_if_exists "inter_var" "var_sans" "latin" "$p" 0 "sweep"

    p="$(find_in_font_dir 'IBMPlexSans-Variable-GoogleFonts.ttf' || true)"
    [[ -n "$p" ]] && add_font_if_exists "ibm_plex_var" "var_sans" "latin" "$p" 0 "sweep"

    p="$(find_in_font_dir 'NotoSans-Regular.ttf' || true)"
    [[ -n "$p" ]] && add_font_if_exists "noto_sans_reg" "sans_reg" "latin" "$p" 0 "0"

    p="$(find_in_font_dir 'NotoSans-Bold.ttf' || true)"
    [[ -n "$p" ]] && add_font_if_exists "noto_sans_bold" "sans_bold" "latin" "$p" 0 "0"

    p="$(find_in_font_dir 'NotoSerif-Regular.ttf' || true)"
    [[ -n "$p" ]] && add_font_if_exists "noto_serif_reg" "serif" "latin" "$p" 0 "0"

    p="$(find_in_font_dir 'JetBrainsMonoNerdFont-Regular.ttf' || find_in_font_dir 'JetBrainsMono-Regular.ttf' || true)"
    [[ -n "$p" ]] && add_font_if_exists "jetbrains_mono" "mono" "latin" "$p" 0 "0"

    p="$(find_in_font_dir 'NotoSansCJK-Regular.ttc' || true)"
    [[ -n "$p" ]] && add_font_if_exists "noto_cjk_jp" "cjk" "cjk" "$p" 0 "0"

    p="$(find_in_font_dir 'NotoSansArabic-Regular.ttf' || true)"
    [[ -n "$p" ]] && add_font_if_exists "noto_arabic" "arabic" "arabic" "$p" 0 "0"
fi

# Also check repo-local IBM Plex fonts if present
REPO_PLEX="$DIR/../ibm-plex/.fonts/IBMPlexSans-Variable-GoogleFonts.ttf"
if [[ -f "$REPO_PLEX" ]] && ! printf '%s\n' "${RESOLVED_PATHS[@]:-}" | grep -Fqx "$REPO_PLEX"; then
    add_font_if_exists "ibm_plex_var" "var_sans" "latin" "$REPO_PLEX" 0 "sweep"
fi

# Add macOS system fonts if requested or if no corpus fonts were discovered
if [[ "$INCLUDE_SYSTEM_FONTS" -eq 1 || ${#FONT_ARGS[@]} -eq 0 ]]; then
    echo "==> Including macOS system fonts"
    add_font_if_exists "sf_pro_var" "var_sans" "latin" "/System/Library/Fonts/SFNS.ttf" 0 "sweep" || true
    add_font_if_exists "helvetica_neue_reg" "sans_reg" "latin" "/System/Library/Fonts/HelveticaNeue.ttc" 0 "0" || true
    add_font_if_exists "helvetica_neue_bold" "sans_bold" "latin" "/System/Library/Fonts/HelveticaNeue.ttc" 1 "0" || true
    add_font_if_exists "georgia_reg" "serif" "latin" "/System/Library/Fonts/Supplemental/Georgia.ttf" 0 "0" \
        || add_font_if_exists "times_reg" "serif" "latin" "/System/Library/Fonts/Times.ttc" 0 "0" || true
    add_font_if_exists "sf_mono_var" "mono" "latin" "/System/Library/Fonts/SFNSMono.ttf" 0 "400" \
        || add_font_if_exists "menlo_reg" "mono" "latin" "/System/Library/Fonts/Menlo.ttc" 0 "0" || true
    add_font_if_exists "hiragino_cjk" "cjk" "cjk" "/System/Library/Fonts/Hiragino Sans GB.ttc" 0 "0" \
        || add_font_if_exists "pingfang_cjk" "cjk" "cjk" "/System/Library/Fonts/PingFang.ttc" 0 "0" || true
    add_font_if_exists "sf_arabic" "arabic" "arabic" "/System/Library/Fonts/SFArabic.ttf" 0 "0" \
        || add_font_if_exists "geeza_arabic" "arabic" "arabic" "/System/Library/Fonts/GeezaPro.ttc" 0 "0" || true
fi

if [[ ${#FONT_ARGS[@]} -eq 0 ]]; then
    echo "ERROR: No fonts found. Pass --font-dir <dir> or ensure macOS system fonts exist." >&2
    exit 2
fi

# Record host & font SHA-256 manifest
{
    echo "# macOS CoreGraphics Dilation Sweep Host Manifest"
    echo "date_utc=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "os_product=$(sw_vers -productVersion)"
    echo "os_build=$(sw_vers -buildVersion)"
    echo "arch=${ARCH}"
    echo "orig_apple_font_smoothing=$(defaults -currentHost read -globalDomain AppleFontSmoothing 2>/dev/null || echo unset)"
    echo ""
    echo "# Font SHA-256 checksums"
    for p in "${RESOLVED_PATHS[@]}"; do
        shasum -a 256 "$p"
    done
} > "$OUT_DIR/host_manifest.txt"

echo "==> Recorded host manifest with ${#RESOLVED_PATHS[@]} font files -> $OUT_DIR/host_manifest.txt"

# ---------------------------------------------------------------------------
# 3. Save user's AppleFontSmoothing preference & guarantee restore via trap
# ---------------------------------------------------------------------------
ORIG_SMOOTHING_SET=0
ORIG_SMOOTHING_VAL=""
if ORIG_SMOOTHING_VAL="$(defaults -currentHost read -globalDomain AppleFontSmoothing 2>/dev/null)"; then
    ORIG_SMOOTHING_SET=1
    echo "==> Saved existing AppleFontSmoothing=${ORIG_SMOOTHING_VAL}"
else
    echo "==> Saved existing AppleFontSmoothing=(unset)"
fi

restore_prefs() {
    local rc=$?
    if [[ "$ORIG_SMOOTHING_SET" -eq 1 ]]; then
        if [[ "$ORIG_SMOOTHING_VAL" =~ ^-?[0-9]+$ ]]; then
            defaults -currentHost write -globalDomain AppleFontSmoothing -int "$ORIG_SMOOTHING_VAL" 2>/dev/null || true
        else
            defaults -currentHost write -globalDomain AppleFontSmoothing "$ORIG_SMOOTHING_VAL" 2>/dev/null || true
        fi
        echo "==> Restored AppleFontSmoothing=${ORIG_SMOOTHING_VAL}"
    else
        defaults -currentHost delete -globalDomain AppleFontSmoothing 2>/dev/null || true
        echo "==> Restored AppleFontSmoothing to unset"
    fi
    return "$rc"
}
trap restore_prefs EXIT INT TERM HUP

# ---------------------------------------------------------------------------
# 4. Sweep AppleFontSmoothing levels 0, 1, 2, 3 (fresh child process per level)
# ---------------------------------------------------------------------------
for level in 0 1 2 3; do
    echo ""
    echo "==> [Level ${level}/3] Setting AppleFontSmoothing=${level} and launching fresh process ..."
    defaults -currentHost write -globalDomain AppleFontSmoothing -int "$level"
    # Give cfprefsd a brief moment to flush preference cache before spawning child
    killall -HUP cfprefsd 2>/dev/null || true

    if [[ "$level" -gt 0 ]]; then
        "$BIN" \
            --out-dir "$OUT_DIR" \
            --level "$level" \
            --append \
            "${FONT_ARGS[@]}"
    else
        "$BIN" \
            --out-dir "$OUT_DIR" \
            --level "$level" \
            "${FONT_ARGS[@]}"
    fi
done

# ---------------------------------------------------------------------------
# 5. Run Python analysis & model fitting if available
# ---------------------------------------------------------------------------
if command -v python3 >/dev/null 2>&1 && [[ -f "$DIR/analyze_macos_dilation.py" ]]; then
    echo ""
    echo "==> Running analyze_macos_dilation.py ..."
    BASELINE_CSV="$DIR/results/clearstem_dilation_baseline.csv"
    if [[ -f "$BASELINE_CSV" ]]; then
        python3 "$DIR/analyze_macos_dilation.py" \
            --macos-dir "$OUT_DIR" \
            --baseline "$BASELINE_CSV" \
            --out-dir "$OUT_DIR" || echo "WARNING: analyze_macos_dilation.py exited non-zero (CSV data is intact)"
    else
        python3 "$DIR/analyze_macos_dilation.py" \
            --macos-dir "$OUT_DIR" \
            --out-dir "$OUT_DIR" || echo "WARNING: analyze_macos_dilation.py exited non-zero (CSV data is intact)"
    fi
fi

echo ""
echo "==> Complete! Results in: ${OUT_DIR}"
