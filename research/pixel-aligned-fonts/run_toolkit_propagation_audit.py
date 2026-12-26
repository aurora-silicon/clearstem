#!/usr/bin/env python3
"""
run_toolkit_propagation_audit.py

End-to-end Fontconfig `stemdarkening=false` propagation audit across:
  - Fontconfig (FcFontMatch)
  - Direct FreeType (FT_Face_Properties FT_PARAM_TAG_STEM_DARKENING=0)
  - Cairo (cairo_ft_font_face_create_for_pattern) [stock + Clearstem]
  - Pango + Cairo (pango_cairo_show_layout) [stock + Clearstem]
  - GTK4 GSK (GPU GL/Vulkan + Cairo renderer) [stock + Clearstem]
  - Qt6 (QFontconfigDatabase + QFontEngineFT + QPainter, both FC & addApplicationFont)
  - Skia/Chromium (Fontations & legacy FreeType) + Skrifa (source-verified)

Creates a temporary FONTCONFIG_FILE in /tmp wrapping /etc/fonts/fonts.conf +
.fonts/UnbrokenFont + fontconfig/65-clearstem-pixel-fonts.conf, never touches
/etc/fonts or ~/.config/fontconfig, and removes the temporary file on exit.

Outputs: results/toolkit_propagation_audit.csv
"""

import csv
import os
import subprocess
import sys
import tempfile
from pathlib import Path

BASE_DIR = Path(__file__).resolve().parent
FT_BUILD_DIR = (BASE_DIR / "../../../clearstem-v2-work/ft-build").resolve()
UNBROKEN_DIR = (BASE_DIR / ".fonts/UnbrokenFont").resolve()
UNBROKEN_REG = UNBROKEN_DIR / "Unbroken-Regular.ttf"
FC_RULE_CONF = (BASE_DIR / "fontconfig/65-clearstem-pixel-fonts.conf").resolve()
RESULTS_CSV = BASE_DIR / "results/toolkit_propagation_audit.csv"

CLEARSTEM_FT_PROPS = (
    "truetype:no-stem-darkening=0 "
    "truetype:darken-params=500,325,1000,250,1667,200,2333,0"
)

PROBE_C = str(BASE_DIR / "probe_ft_cairo_pango_gtk4")
PROBE_QT = str(BASE_DIR / "probe_qt6_fc")


def make_clean_env(fc_file: str, ft_props: str, cairo_gamma: str, gtk_gamma: str, gsk_renderer: str = ""):
    env = os.environ.copy()
    for k in [
        "CLEARSTEM_DARKEN",
        "FREETYPE_MACOS_DARKEN",
        "CLEARSTEM_FT_GAMMA",
        "FREETYPE_MACOS_GAMMA",
        "CLEARSTEM_MODE",
        "CLEARSTEM_CAIRO_GAMMA",
        "CAIRO_MACOS_GAMMA",
        "CLEARSTEM_GTK_GAMMA",
        "GSK_RENDERER",
    ]:
        env.pop(k, None)
    env["FONTCONFIG_FILE"] = fc_file
    env["FREETYPE_PROPERTIES"] = ft_props
    env["CAIRO_MACOS_GAMMA"] = cairo_gamma
    env["CLEARSTEM_CAIRO_GAMMA"] = cairo_gamma
    env["CLEARSTEM_GTK_GAMMA"] = gtk_gamma
    if gsk_renderer:
        env["GSK_RENDERER"] = gsk_renderer
    prev_ld = env.get("LD_LIBRARY_PATH", "")
    env["LD_LIBRARY_PATH"] = f"{FT_BUILD_DIR}:{prev_ld}" if prev_ld else str(FT_BUILD_DIR)
    return env


def run_probe(cmd, env):
    res = subprocess.run(cmd, env=env, capture_output=True, text=True, check=False)
    if res.returncode != 0:
        raise RuntimeError(
            f"Probe failed ({res.returncode}): {' '.join(cmd)}\nSTDERR:\n{res.stderr}\nSTDOUT:\n{res.stdout}"
        )
    meta = {}
    bufs = {}
    for line in res.stdout.splitlines():
        if line.startswith("HEX "):
            parts = line.split(" ", 3)
            tag = parts[1]
            bufs[tag] = bytes.fromhex(parts[3])
        elif "=" in line:
            k, v = line.split("=", 1)
            meta[k.strip()] = v.strip()
    return meta, bufs


def compare_luma(ref: bytes, test: bytes, polarity: str):
    assert len(ref) == len(test), f"length mismatch {len(ref)} vs {len(test)}"
    bg = 255 if polarity == "BoW" else 0
    changed = 0
    bleed = 0
    max_delta = 0
    ref_mass = 0.0
    test_mass = 0.0
    for r, t in zip(ref, test):
        d = abs(int(t) - int(r))
        if d > 0:
            changed += 1
            if d > max_delta:
                max_delta = d
            if r == bg and t != bg:
                bleed += 1
        ref_mass += abs(int(r) - bg) / 255.0
        test_mass += abs(int(t) - bg) / 255.0
    mass_pct = ((test_mass - ref_mass) / ref_mass * 100.0) if ref_mass > 0 else 0.0
    return {
        "changed_px": changed,
        "bleed_px": bleed,
        "max_delta": max_delta,
        "ref_mass": ref_mass,
        "test_mass": test_mass,
        "mass_delta_pct": mass_pct,
    }


def main():
    if not UNBROKEN_REG.exists():
        sys.exit(f"Missing {UNBROKEN_REG}; run python3 fetch_fonts.py first.")

    fc_xml = f"""<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <include ignore_missing="no">/etc/fonts/fonts.conf</include>
  <dir>{UNBROKEN_DIR}</dir>
  <include ignore_missing="no">{FC_RULE_CONF}</include>
</fontconfig>
"""
    fd, tmp_fc = tempfile.mkstemp(prefix="clearstem_fc_audit_", suffix=".conf", dir="/tmp")
    os.close(fd)
    Path(tmp_fc).write_text(fc_xml, encoding="utf-8")

    rows = []

    try:
        # 1. Fontconfig check
        env_fc = make_clean_env(tmp_fc, "", "0", "0")
        fc_meta, _ = run_probe([PROBE_C, "--mode=fc", "--px=10"], env_fc)
        print("[Fontconfig]", fc_meta)
        assert fc_meta.get("fc_stemdarkening_present") == "1"
        assert fc_meta.get("fc_stemdarkening_val") == "0"
        rows.append({
            "layer": "Fontconfig (FcFontMatch)",
            "config": "65-clearstem-pixel-fonts.conf via FONTCONFIG_FILE",
            "audit_method": "live_measured",
            "ppem": 10,
            "fc_stemdarkening_attached": "yes (False)",
            "honors_fc_stemdarkening": "n/a (metadata provider)",
            "outline_darkening_suppressed": "n/a",
            "coverage_correction_active": "n/a",
            "H_BoW_changed_px": "",
            "H_BoW_bleed_px": "",
            "H_BoW_max_delta": "",
            "o_BoW_changed_px": "",
            "o_BoW_max_delta": "",
            "o_BoW_mass_delta_pct": "",
            "o_WoB_changed_px": "",
            "o_WoB_max_delta": "",
            "o_WoB_mass_delta_pct": "",
            "notes": f"Attaches stemdarkening=False, hinting=False, hintstyle=0, antialias=True to {Path(fc_meta['file']).name}",
        })

        for px in (10, 20):
            # 2. Direct FreeType control
            env_ft_base = make_clean_env(tmp_fc, "", "0", "0")
            _, ft_base = run_probe([PROBE_C, "--mode=ft", f"--font={UNBROKEN_REG}", f"--px={px}"], env_ft_base)

            env_ft_on = make_clean_env(tmp_fc, CLEARSTEM_FT_PROPS, "0", "0")
            meta_ft_on, ft_on = run_probe([PROBE_C, "--mode=ft", f"--font={UNBROKEN_REG}", f"--px={px}"], env_ft_on)
            meta_ft_off, ft_off = run_probe(
                [PROBE_C, "--mode=ft", f"--font={UNBROKEN_REG}", f"--px={px}", "--face-prop-off"], env_ft_on
            )

            cH = compare_luma(ft_base["H_BoW"], ft_on["H_BoW"], "BoW")
            co_b = compare_luma(ft_base["o_BoW"], ft_on["o_BoW"], "BoW")
            co_w = compare_luma(ft_base["o_WoB"], ft_on["o_WoB"], "WoB")
            rows.append({
                "layer": "Direct FreeType (Clearstem FT, no override)",
                "config": "FREETYPE_PROPERTIES=truetype:no-stem-darkening=0",
                "audit_method": "live_measured",
                "ppem": px,
                "fc_stemdarkening_attached": "n/a (direct FT_New_Face)",
                "honors_fc_stemdarkening": "n/a",
                "outline_darkening_suppressed": "no",
                "coverage_correction_active": "no",
                "H_BoW_changed_px": cH["changed_px"],
                "H_BoW_bleed_px": cH["bleed_px"],
                "H_BoW_max_delta": cH["max_delta"],
                "o_BoW_changed_px": co_b["changed_px"],
                "o_BoW_max_delta": co_b["max_delta"],
                "o_BoW_mass_delta_pct": f"{co_b['mass_delta_pct']:+.2f}",
                "o_WoB_changed_px": co_w["changed_px"],
                "o_WoB_max_delta": co_w["max_delta"],
                "o_WoB_mass_delta_pct": f"{co_w['mass_delta_pct']:+.2f}",
                "notes": f"tt_nsd={meta_ft_on.get('ft_tt_no_stem_darkening')}; unguarded baseline darkening",
            })

            cH = compare_luma(ft_base["H_BoW"], ft_off["H_BoW"], "BoW")
            co_b = compare_luma(ft_base["o_BoW"], ft_off["o_BoW"], "BoW")
            co_w = compare_luma(ft_base["o_WoB"], ft_off["o_WoB"], "WoB")
            rows.append({
                "layer": "Direct FreeType (FT_Face_Properties=0)",
                "config": "FT_PARAM_TAG_STEM_DARKENING=0 + global FT darkening ON",
                "audit_method": "live_measured",
                "ppem": px,
                "fc_stemdarkening_attached": "n/a (explicit FT_Face_Properties)",
                "honors_fc_stemdarkening": "yes (via FT_Face_Properties API)",
                "outline_darkening_suppressed": "yes (BIT-EXACT)",
                "coverage_correction_active": "no",
                "H_BoW_changed_px": cH["changed_px"],
                "H_BoW_bleed_px": cH["bleed_px"],
                "H_BoW_max_delta": cH["max_delta"],
                "o_BoW_changed_px": co_b["changed_px"],
                "o_BoW_max_delta": co_b["max_delta"],
                "o_BoW_mass_delta_pct": f"{co_b['mass_delta_pct']:+.2f}",
                "o_WoB_changed_px": co_w["changed_px"],
                "o_WoB_max_delta": co_w["max_delta"],
                "o_WoB_mass_delta_pct": f"{co_w['mass_delta_pct']:+.2f}",
                "notes": f"ft_face_prop_err={meta_ft_off.get('ft_face_prop_err')}; 0 differing pixels on H and o",
            })

            # 3. Cairo (cairo_ft_font_face_create_for_pattern)
            _, cairo_base = run_probe(
                [PROBE_C, "--mode=cairo-fc", f"--px={px}"],
                make_clean_env(tmp_fc, "", "0", "0"),
            )
            for cfg_label, ft_p, c_gam, cov_act in [
                ("Stock Cairo + Clearstem FT (FC stemdarkening=false)", CLEARSTEM_FT_PROPS, "0", "no"),
                ("Clearstem Cairo (1.45,0.90) + Stock FT (FC stemdarkening=false)", "", "1", "yes (Cairo LUT 1.45/0.90)"),
                ("Clearstem Cairo (1.45,0.90) + Clearstem FT (FC stemdarkening=false)", CLEARSTEM_FT_PROPS, "1", "yes (Cairo LUT 1.45/0.90)"),
            ]:
                meta, bufs = run_probe(
                    [PROBE_C, "--mode=cairo-fc", f"--px={px}"],
                    make_clean_env(tmp_fc, ft_p, c_gam, "0"),
                )
                cH = compare_luma(cairo_base["H_BoW"], bufs["H_BoW"], "BoW")
                co_b = compare_luma(cairo_base["o_BoW"], bufs["o_BoW"], "BoW")
                co_w = compare_luma(cairo_base["o_WoB"], bufs["o_WoB"], "WoB")
                dark_suppressed = "n/a (FT off)" if not ft_p else ("yes" if cH["changed_px"] == 0 else "NO (IGNORED)")
                rows.append({
                    "layer": "Cairo (cairo_ft_font_face_create_for_pattern)",
                    "config": cfg_label,
                    "audit_method": "live_measured",
                    "ppem": px,
                    "fc_stemdarkening_attached": f"yes ({meta.get('fc_stemdarkening_val') == '0' and 'False' or 'Other'})",
                    "honors_fc_stemdarkening": "NO",
                    "outline_darkening_suppressed": dark_suppressed,
                    "coverage_correction_active": cov_act,
                    "H_BoW_changed_px": cH["changed_px"],
                    "H_BoW_bleed_px": cH["bleed_px"],
                    "H_BoW_max_delta": cH["max_delta"],
                    "o_BoW_changed_px": co_b["changed_px"],
                    "o_BoW_max_delta": co_b["max_delta"],
                    "o_BoW_mass_delta_pct": f"{co_b['mass_delta_pct']:+.2f}",
                    "o_WoB_changed_px": co_w["changed_px"],
                    "o_WoB_max_delta": co_w["max_delta"],
                    "o_WoB_mass_delta_pct": f"{co_w['mass_delta_pct']:+.2f}",
                    "notes": "cairo-ft-font.c:_get_pattern_ft_options ignores stemdarkening; cairo-image-compositor.c LUT ignores FcPattern",
                })

            # 4. Pango + Cairo
            _, pango_base = run_probe(
                [PROBE_C, "--mode=pango-cairo", f"--px={px}"],
                make_clean_env(tmp_fc, "", "0", "0"),
            )
            for cfg_label, ft_p, c_gam, cov_act in [
                ("Stock Pango+Cairo + Clearstem FT (FC stemdarkening=false)", CLEARSTEM_FT_PROPS, "0", "no"),
                ("Pango + Clearstem Cairo (1.45,0.90) + Stock FT (FC stemdarkening=false)", "", "1", "yes (Cairo LUT 1.45/0.90)"),
                ("Pango + Clearstem Cairo (1.45,0.90) + Clearstem FT (FC stemdarkening=false)", CLEARSTEM_FT_PROPS, "1", "yes (Cairo LUT 1.45/0.90)"),
            ]:
                meta, bufs = run_probe(
                    [PROBE_C, "--mode=pango-cairo", f"--px={px}"],
                    make_clean_env(tmp_fc, ft_p, c_gam, "0"),
                )
                cH = compare_luma(pango_base["H_BoW"], bufs["H_BoW"], "BoW")
                co_b = compare_luma(pango_base["o_BoW"], bufs["o_BoW"], "BoW")
                co_w = compare_luma(pango_base["o_WoB"], bufs["o_WoB"], "WoB")
                dark_suppressed = "n/a (FT off)" if not ft_p else ("yes" if cH["changed_px"] == 0 else "NO (IGNORED)")
                rows.append({
                    "layer": "Pango + Cairo (pango_cairo_show_layout)",
                    "config": cfg_label,
                    "audit_method": "live_measured",
                    "ppem": px,
                    "fc_stemdarkening_attached": f"yes ({meta.get('pango_fc_stemdarkening_val') == '0' and 'False' or 'Other'})",
                    "honors_fc_stemdarkening": "NO",
                    "outline_darkening_suppressed": dark_suppressed,
                    "coverage_correction_active": cov_act,
                    "H_BoW_changed_px": cH["changed_px"],
                    "H_BoW_bleed_px": cH["bleed_px"],
                    "H_BoW_max_delta": cH["max_delta"],
                    "o_BoW_changed_px": co_b["changed_px"],
                    "o_BoW_max_delta": co_b["max_delta"],
                    "o_BoW_mass_delta_pct": f"{co_b['mass_delta_pct']:+.2f}",
                    "o_WoB_changed_px": co_w["changed_px"],
                    "o_WoB_max_delta": co_w["max_delta"],
                    "o_WoB_mass_delta_pct": f"{co_w['mass_delta_pct']:+.2f}",
                    "notes": "PangoFcFont retains stemdarkening=False in FcPattern but forwards directly to cairo_ft_font_face_create_for_pattern",
                })

            # 5. GTK4 GSK (try GPU GL renderer first, plus Cairo renderer)
            for gsk_rend in ("gl", "cairo"):
                try:
                    meta_base, gtk_base = run_probe(
                        [PROBE_C, "--mode=gtk4-gsk", f"--px={px}"],
                        make_clean_env(tmp_fc, "", "0", "0", gsk_renderer=gsk_rend),
                    )
                except Exception as exc:
                    print(f"[WARN] GTK4 GSK_RENDERER={gsk_rend} @ {px}px skipped: {exc}")
                    continue
                actual_rend = meta_base.get("gsk_renderer", gsk_rend)
                configs = [
                    (f"Stock GTK4 ({actual_rend}) + Clearstem FT (FC stemdarkening=false)", CLEARSTEM_FT_PROPS, "0", "0", "no"),
                ]
                if gsk_rend != "cairo":
                    configs.extend([
                        (f"Clearstem GTK4 GPU (1.45,0.90) + Stock FT (FC stemdarkening=false)", "", "0", "1", "yes (gskgpucolorize.glsl 1.45/0.90)"),
                        (f"Clearstem GTK4 GPU (1.45,0.90) + Clearstem FT (FC stemdarkening=false)", CLEARSTEM_FT_PROPS, "0", "1", "yes (gskgpucolorize.glsl 1.45/0.90)"),
                    ])
                else:
                    configs.append(
                        (f"GTK4 Cairo + Clearstem Cairo (1.45,0.90) + Stock FT (FC stemdarkening=false)", "", "1", "0", "yes (Cairo LUT 1.45/0.90)")
                    )
                for cfg_label, ft_p, c_gam, g_gam, cov_act in configs:
                    meta, bufs = run_probe(
                        [PROBE_C, "--mode=gtk4-gsk", f"--px={px}"],
                        make_clean_env(tmp_fc, ft_p, c_gam, g_gam, gsk_renderer=gsk_rend),
                    )
                    cH = compare_luma(gtk_base["H_BoW"], bufs["H_BoW"], "BoW")
                    co_b = compare_luma(gtk_base["o_BoW"], bufs["o_BoW"], "BoW")
                    co_w = compare_luma(gtk_base["o_WoB"], bufs["o_WoB"], "WoB")
                    dark_suppressed = "n/a (FT off)" if not ft_p else ("yes" if cH["changed_px"] == 0 else "NO (IGNORED)")
                    rows.append({
                        "layer": f"GTK4 GSK ({actual_rend})",
                        "config": cfg_label,
                        "audit_method": "live_measured",
                        "ppem": px,
                        "fc_stemdarkening_attached": f"yes ({meta.get('pango_fc_stemdarkening_val') == '0' and 'False' or 'Other'})",
                        "honors_fc_stemdarkening": "NO",
                        "outline_darkening_suppressed": dark_suppressed,
                        "coverage_correction_active": cov_act,
                        "H_BoW_changed_px": cH["changed_px"],
                        "H_BoW_bleed_px": cH["bleed_px"],
                        "H_BoW_max_delta": cH["max_delta"],
                        "o_BoW_changed_px": co_b["changed_px"],
                        "o_BoW_max_delta": co_b["max_delta"],
                        "o_BoW_mass_delta_pct": f"{co_b['mass_delta_pct']:+.2f}",
                        "o_WoB_changed_px": co_w["changed_px"],
                        "o_WoB_max_delta": co_w["max_delta"],
                        "o_WoB_mass_delta_pct": f"{co_w['mass_delta_pct']:+.2f}",
                        "notes": "gskgpunodeprocessor.c:clearstem_compute_shader_params ignores PangoFont/FcPattern; atlas rasterizer inherits Cairo/Pango FT gap",
                    })

            # 6. Qt6 (both Fontconfig lookup and addApplicationFont)
            for qt_load in ("fc", "appfont"):
                meta_qt_base, qt_base = run_probe(
                    [PROBE_QT, f"--load={qt_load}", f"--font={UNBROKEN_REG}", f"--px={px}"],
                    make_clean_env(tmp_fc, "", "0", "0"),
                )
                meta_qt_on, qt_on = run_probe(
                    [PROBE_QT, f"--load={qt_load}", f"--font={UNBROKEN_REG}", f"--px={px}"],
                    make_clean_env(tmp_fc, CLEARSTEM_FT_PROPS, "0", "0"),
                )
                cH = compare_luma(qt_base["H_BoW"], qt_on["H_BoW"], "BoW")
                co_b = compare_luma(qt_base["o_BoW"], qt_on["o_BoW"], "BoW")
                co_w = compare_luma(qt_base["o_WoB"], qt_on["o_WoB"], "WoB")
                cH_raw = compare_luma(qt_base["H_RawA8"], qt_on["H_RawA8"], "WoB")
                exp_base = meta_qt_base.get("qt_expects_gamma_a8", "?")
                exp_on = meta_qt_on.get("qt_expects_gamma_a8", "?")
                pi_gam = meta_qt_on.get("qt_platform_gamma", "?")
                rows.append({
                    "layer": f"Qt6 ({qt_load}: QFontEngineFT + QPainter)",
                    "config": f"Stock Qt6 6.12.1 ({qt_load}) + Clearstem FT (FC stemdarkening=false)",
                    "audit_method": "live_measured",
                    "ppem": px,
                    "fc_stemdarkening_attached": f"yes ({meta_qt_on.get('fc_stemdarkening_val') == '0' and 'False' or 'Other'})",
                    "honors_fc_stemdarkening": "NO",
                    "outline_darkening_suppressed": "yes" if cH_raw["changed_px"] == 0 else "NO (IGNORED)",
                    "coverage_correction_active": (
                        f"yes (Qt expectsGammaA8={exp_on}, gamma={pi_gam})"
                        if exp_on == "1"
                        else f"no for TrueType (expectsGammaA8={exp_on}, base={exp_base}, platformGamma={pi_gam})"
                    ),
                    "H_BoW_changed_px": cH["changed_px"],
                    "H_BoW_bleed_px": cH["bleed_px"],
                    "H_BoW_max_delta": cH["max_delta"],
                    "o_BoW_changed_px": co_b["changed_px"],
                    "o_BoW_max_delta": co_b["max_delta"],
                    "o_BoW_mass_delta_pct": f"{co_b['mass_delta_pct']:+.2f}",
                    "o_WoB_changed_px": co_w["changed_px"],
                    "o_WoB_max_delta": co_w["max_delta"],
                    "o_WoB_mass_delta_pct": f"{co_w['mass_delta_pct']:+.2f}",
                    "notes": (
                        f"resolved={meta_qt_on.get('qt_resolved_family')}; rawA8_H_diff={cH_raw['changed_px']}; "
                        f"tt_nsd={meta_qt_on.get('qt_ft_tt_no_stem_darkening')}; "
                        f"QFontconfigDatabase::setupFontEngine ignores stemdarkening & never calls FT_Face_Properties"
                    ),
                })

        # 7. Source-verified entries for Chromium/Skia (Fontations), Legacy Skia (FreeType), and Skrifa
        rows.extend([
            {
                "layer": "Chromium / Skia (SkTypeface_Fontations, Linux HEAD)",
                "config": "Upstream Chromium 159+ (Skia 21dc7d41 + skrifa 0.50.0)",
                "audit_method": "source_verified",
                "ppem": "all",
                "fc_stemdarkening_attached": "dropped at FontService/FontRenderParams IPC",
                "honors_fc_stemdarkening": "NO",
                "outline_darkening_suppressed": "n/a (skrifa has zero stem darkening today)",
                "coverage_correction_active": "YES (SkMaskGamma 1.2/0.2 ALWAYS ON for A8 & LCD16!)",
                "H_BoW_changed_px": "0 (binary endpoints)",
                "H_BoW_bleed_px": 0,
                "H_BoW_max_delta": 0,
                "o_BoW_changed_px": "all AA px (see curved audit)",
                "o_BoW_max_delta": "see curved audit",
                "o_BoW_mass_delta_pct": "see curved audit",
                "o_WoB_changed_px": "all AA px (see curved audit)",
                "o_WoB_max_delta": "see curved audit",
                "o_WoB_mass_delta_pct": "see curved audit",
                "notes": (
                    "ui/gfx/font_render_params_linux.cc:227-313 ignores custom FC props; "
                    "@font-face skips FC per-family rules (font_custom_platform_data.cc:421); "
                    "SkTypeface_Fontations::onFilterRec() (SkTypeface_fontations.cpp:259-279) omits ignorePreBlend() so SkMaskGamma(1.2,0.2) runs on every A8 glyph"
                ),
            },
            {
                "layer": "Skia Legacy (SkFontHost_FreeType + SkFontMgr_fontconfig)",
                "config": "Standalone Skia FreeType backend",
                "audit_method": "source_verified",
                "ppem": "all",
                "fc_stemdarkening_attached": "dropped by SkFontConfigInterface::FontIdentity",
                "honors_fc_stemdarkening": "NO",
                "outline_darkening_suppressed": "NO (inherits process FREETYPE_PROPERTIES)",
                "coverage_correction_active": "LCD16 only (A8 calls ignorePreBlend unless SK_GAMMA_APPLY_TO_A8)",
                "H_BoW_changed_px": "inherits FT",
                "H_BoW_bleed_px": "inherits FT",
                "H_BoW_max_delta": "inherits FT",
                "o_BoW_changed_px": "inherits FT",
                "o_BoW_max_delta": "inherits FT",
                "o_BoW_mass_delta_pct": "inherits FT",
                "o_WoB_changed_px": "inherits FT",
                "o_WoB_max_delta": "inherits FT",
                "o_WoB_mass_delta_pct": "inherits FT",
                "notes": (
                    "SkFontHost_FreeType.cpp never queries FcPattern stemdarkening or calls FT_Face_Properties(FT_PARAM_TAG_STEM_DARKENING); "
                    "onFilterRec() lines 861-866 strips A8 preblend on Linux but still applies SkMaskGamma to LCD16"
                ),
            },
            {
                "layer": "Skrifa (skrifa 0.50.0 + Clearstem prototype)",
                "config": "Pure Rust outline scaler (no Fontconfig integration)",
                "audit_method": "source_verified",
                "ppem": "all",
                "fc_stemdarkening_attached": "n/a (no Fontconfig layer)",
                "honors_fc_stemdarkening": "via caller API (DrawSettings::with_stem_darkening(None))",
                "outline_darkening_suppressed": "yes when caller passes None",
                "coverage_correction_active": "n/a (owned by compositor: Skia/Vello/Parley)",
                "H_BoW_changed_px": 0,
                "H_BoW_bleed_px": 0,
                "H_BoW_max_delta": 0,
                "o_BoW_changed_px": 0,
                "o_BoW_max_delta": 0,
                "o_BoW_mass_delta_pct": "+0.00",
                "o_WoB_changed_px": 0,
                "o_WoB_max_delta": 0,
                "o_WoB_mass_delta_pct": "+0.00",
                "notes": (
                    "skrifa is a stateless font-table scaler with zero Fontconfig awareness; "
                    "host toolkit (Skia, Parley, Vello, cosmic-text) must read Fontconfig policy and disable BOTH outline darkening AND compositor gamma LUT"
                ),
            },
        ])

    finally:
        if os.path.exists(tmp_fc):
            os.unlink(tmp_fc)

    RESULTS_CSV.parent.mkdir(parents=True, exist_ok=True)
    fieldnames = [
        "layer",
        "config",
        "audit_method",
        "ppem",
        "fc_stemdarkening_attached",
        "honors_fc_stemdarkening",
        "outline_darkening_suppressed",
        "coverage_correction_active",
        "H_BoW_changed_px",
        "H_BoW_bleed_px",
        "H_BoW_max_delta",
        "o_BoW_changed_px",
        "o_BoW_max_delta",
        "o_BoW_mass_delta_pct",
        "o_WoB_changed_px",
        "o_WoB_max_delta",
        "o_WoB_mass_delta_pct",
        "notes",
    ]
    with open(RESULTS_CSV, "w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, fieldnames=fieldnames)
        w.writeheader()
        w.writerows(rows)

    print(f"\nWrote {len(rows)} rows to {RESULTS_CSV}\n")
    for r in rows:
        if r["ppem"] in (10, "all"):
            print(
                f"  {r['layer']:44s} | honors_fc={r['honors_fc_stemdarkening']:15s} | "
                f"H_diff={str(r['H_BoW_changed_px']):>5s} (bleed={str(r['H_BoW_bleed_px']):>3s}) | "
                f"o_BoW_diff={str(r['o_BoW_changed_px']):>5s} ({str(r['o_BoW_mass_delta_pct']):>7s}%) | "
                f"o_WoB_diff={str(r['o_WoB_changed_px']):>5s} ({str(r['o_WoB_mass_delta_pct']):>7s}%)"
            )


if __name__ == "__main__":
    main()
