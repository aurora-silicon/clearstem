#!/usr/bin/env python3
"""
macOS CoreGraphics / CoreText Optical Dilation Analysis & Model-Fitting Suite.

Zero external scientific dependencies (uses only Python stdlib + pycairo):
  - Loads macOS sweep CSVs (dilation_sweep.csv, stem_hv_sweep.csv,
    context_comparison.csv, subpixel_sweep.csv) and/or Linux Clearstem baseline CSVs.
  - Fits 4 nested candidate models for D = f(ppem, weight, geometry, level):
      Model 1: Pure size-only isotropic        D(ppem, level)
      Model 2: Size + anisotropic H/V          D_x(ppem, level), D_y(ppem, level)
      Model 3: Size + anisotropic + weight     D(ppem, weight, level)
      Model 4: Size + aniso + weight + geom    D(ppem, weight, stem_width, style, counter, level)
  - Reports R^2, RMSE (px), MAE (px), delta-RMSE, and nested F-test + exact p-value.
  - Fits closest equivalent 4-knot Clearstem darkening-parameters curve per macOS level.
  - Generates pycairo comparison charts (including --baseline-only verification mode).
"""

import argparse
import csv
import json
import math
import os
import statistics
import sys
from collections import defaultdict

import cairo


# ============================================================================
# Pure-Python Linear Algebra, OLS, and Nested F-Test (zero numpy/scipy)
# ============================================================================

def solve_linear_system(A, b):
    """Gaussian elimination with partial pivoting on small square matrix A x = b."""
    n = len(b)
    M = [row[:] + [b[i]] for i, row in enumerate(A)]
    for col in range(n):
        piv = col
        max_v = abs(M[col][col])
        for r in range(col + 1, n):
            v = abs(M[r][col])
            if v > max_v:
                max_v = v
                piv = r
        if max_v < 1e-14:
            continue
        if piv != col:
            M[col], M[piv] = M[piv], M[col]
        diag = M[col][col]
        for j in range(col, n + 1):
            M[col][j] /= diag
        for r in range(n):
            if r == col:
                continue
            f = M[r][col]
            if f == 0.0:
                continue
            for j in range(col, n + 1):
                M[r][j] -= f * M[col][j]
    return [M[i][n] for i in range(n)]


def ols_fit(X, y, ridge=1e-10):
    """Ordinary least squares with tiny Tikhonov ridge for rank safety."""
    n = len(y)
    if n == 0:
        return [], [], 0.0, 0.0, 0.0, 0.0
    p = len(X[0])
    XtX = [[0.0] * p for _ in range(p)]
    Xty = [0.0] * p
    for row, yi in zip(X, y):
        for i in range(p):
            xi = row[i]
            if xi == 0.0:
                continue
            Xty[i] += xi * yi
            for j in range(i, p):
                XtX[i][j] += xi * row[j]
    for i in range(p):
        for j in range(i):
            XtX[i][j] = XtX[j][i]
        if i > 0:
            XtX[i][i] += ridge
    beta = solve_linear_system(XtX, Xty)

    y_mean = sum(y) / n
    rss = 0.0
    tss = 0.0
    abs_err = 0.0
    preds = []
    for row, yi in zip(X, y):
        yh = sum(b * xi for b, xi in zip(beta, row))
        preds.append(yh)
        e = yi - yh
        rss += e * e
        tss += (yi - y_mean) ** 2
        abs_err += abs(e)
    r2 = 1.0 - (rss / tss) if tss > 1e-15 else 1.0
    rmse = math.sqrt(rss / n)
    mae = abs_err / n
    return beta, preds, rss, r2, rmse, mae


def _betacf(a, b, x):
    """Lentz's continued fraction for regularized incomplete beta I_x(a, b)."""
    max_iter = 200
    eps = 3.0e-12
    fpmin = 1.0e-300
    qab = a + b
    qap = a + 1.0
    qam = a - 1.0
    c = 1.0
    d = 1.0 - qab * x / qap
    if abs(d) < fpmin:
        d = fpmin
    d = 1.0 / d
    h = d
    for m in range(1, max_iter + 1):
        m2 = 2 * m
        aa = m * (b - m) * x / ((qam + m2) * (a + m2))
        d = 1.0 + aa * d
        if abs(d) < fpmin:
            d = fpmin
        c = 1.0 + aa / c
        if abs(c) < fpmin:
            c = fpmin
        d = 1.0 / d
        h *= d * c
        aa = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2))
        d = 1.0 + aa * d
        if abs(d) < fpmin:
            d = fpmin
        c = 1.0 + aa / c
        if abs(c) < fpmin:
            c = fpmin
        d = 1.0 / d
        delta = d * c
        h *= delta
        if abs(delta - 1.0) < eps:
            break
    return h


def betainc(a, b, x):
    """Regularized incomplete beta function I_x(a, b)."""
    if x <= 0.0:
        return 0.0
    if x >= 1.0:
        return 1.0
    ln_bt = (math.lgamma(a + b) - math.lgamma(a) - math.lgamma(b)
             + a * math.log(x) + b * math.log(1.0 - x))
    bt = math.exp(ln_bt)
    if x < (a + 1.0) / (a + b + 2.0):
        return bt * _betacf(a, b, x) / a
    return 1.0 - bt * _betacf(b, a, 1.0 - x) / b


def f_test_nested(rss1, p1, rss2, p2, n):
    """Compute nested F-statistic and upper-tail p-value comparing Model 1 (p1) vs Model 2 (p2)."""
    df1 = p2 - p1
    df2 = n - p2
    if df1 <= 0 or df2 <= 0 or rss2 <= 1e-18:
        return 0.0, 1.0
    num = max(0.0, (rss1 - rss2) / df1)
    den = rss2 / df2
    F = num / den
    if F <= 0.0:
        return 0.0, 1.0
    x = df2 / (df2 + df1 * F)
    pval = betainc(0.5 * df2, 0.5 * df1, x)
    return F, pval


# ============================================================================
# Feature Builders for Nested Models 1..4
# ============================================================================

def size_basis(ppem):
    """Smooth piecewise + rational size basis spanning 6..64 ppem (7 terms)."""
    p = float(ppem)
    return [
        1.0,
        1.0 / p,
        1.0 / (p * p),
        math.log(p),
        p / 32.0,
        max(0.0, (p - 16.0) / 32.0),
        max(0.0, (p - 28.0) / 32.0),
    ]


def build_model_matrix(samples, model_id):
    """
    samples: list of dicts with keys:
      ppem, is_h (0 or 1), wght, w_base, style, counter_norm, n_contours, y
    Returns (X, y, p_count).
    """
    X = []
    y = []
    for s in samples:
        p = float(s["ppem"])
        sb = size_basis(p)
        is_h = float(s["is_h"])
        wn = (float(s["wght"]) - 400.0) / 300.0
        wb = float(s["w_base"])
        st = s.get("style", "")
        is_serif = 1.0 if st == "serif" else 0.0
        is_mono = 1.0 if st == "mono" else 0.0
        c_norm = float(s.get("counter_norm", 0.0))

        if model_id == 1:
            # Pure size-only isotropic: D(ppem)
            row = sb
        elif model_id == 2:
            # Size + anisotropic H/V: separate H and V size curves
            row = sb + [is_h * v for v in sb]
        elif model_id == 3:
            # Size + anisotropic + weight taper (including wght*ppem interaction!)
            w_terms = [
                wn,
                wn * wn,
                wn * (p / 32.0),
                wn / p,
                is_h * wn,
                is_h * wn * (p / 32.0),
            ]
            row = sb + [is_h * v for v in sb] + w_terms
        else:
            # Model 4: Size + anisotropic + weight + local geometry / counter space
            w_terms = [
                wn,
                wn * wn,
                wn * (p / 32.0),
                wn / p,
                is_h * wn,
                is_h * wn * (p / 32.0),
            ]
            g_terms = [
                wb,
                1.0 / (wb + 0.35),
                is_serif,
                is_mono,
                c_norm,
                is_h * wb,
            ]
            row = sb + [is_h * v for v in sb] + w_terms + g_terms

        X.append(row)
        y.append(float(s["y"]))
    return X, y, (len(X[0]) if X else 0)


def fit_four_models(samples):
    """Fit Models 1..4 on the same sample set and return metrics + nested F-tests."""
    n = len(samples)
    if n < 30:
        return None
    results = []
    for mid, label in [
        (1, "Model 1: Size-only isotropic"),
        (2, "Model 2: Size + Anisotropic H/V"),
        (3, "Model 3: Size + Aniso + Weight"),
        (4, "Model 4: Size + Aniso + Weight + Geometry"),
    ]:
        X, y, p = build_model_matrix(samples, mid)
        beta, preds, rss, r2, rmse, mae = ols_fit(X, y)
        res = {
            "model_id": mid,
            "label": label,
            "n": n,
            "p": p,
            "rss": rss,
            "r2": r2,
            "rmse": rmse,
            "mae": mae,
            "delta_rmse": 0.0,
            "F_vs_prev": 0.0,
            "p_vs_prev": 1.0,
        }
        if results:
            prev = results[-1]
            res["delta_rmse"] = rmse - prev["rmse"]
            F, pv = f_test_nested(prev["rss"], prev["p"], rss, p, n)
            res["F_vs_prev"] = F
            res["p_vs_prev"] = pv
        results.append(res)
    return results


def eval_clearstem_curve(params, ppem, wght):
    """Evaluate Clearstem 4-knot darkening curve in px (sx)."""
    x1, y1, x2, y2, x3, y3, x4, y4 = params
    w = max(100.0, min(900.0, float(wght)))
    stem = 40.0 + (w * 35.0) / 400.0
    sc = stem * float(ppem)
    if sc < x1:
        ym = y1
    elif sc < x2:
        ym = y1 + (y2 - y1) * (sc - x1) / max(1.0, x2 - x1)
    elif sc < x3:
        ym = y2 + (y3 - y2) * (sc - x2) / max(1.0, x3 - x2)
    elif sc < x4:
        ym = y3 + (y4 - y3) * (sc - x3) / max(1.0, x4 - x3)
    else:
        ym = y4
    return max(0.0, min(1.0, ym / 1000.0))


def fit_clearstem_equivalent_curve(samples):
    """
    Fit closest Clearstem 4-knot curve [500, y1, 1000, y2, 1667, y3, x4, 0] + hv_ratio
    via coordinate search (for direct mapping of macOS levels 1..3 -> darkening-parameters).
    """
    if not samples:
        return None
    best_x4 = 2333
    best_y = [325, 250, 200]
    best_hv = 0.67

    def loss(y1, y2, y3, x4, hv):
        params = [500, y1, 1000, y2, 1667, y3, x4, 0]
        s2 = 0.0
        for s in samples:
            pred = eval_clearstem_curve(params, s["ppem"], s["wght"])
            if s["is_h"]:
                pred *= hv
            d = s["y"] - pred
            s2 += d * d
        return s2

    best_l = loss(best_y[0], best_y[1], best_y[2], best_x4, best_hv)
    # Coarse-to-fine coordinate search
    for step_y, step_x4, step_hv in [(40, 400, 0.15), (15, 150, 0.05), (5, 50, 0.02)]:
        improved = True
        while improved:
            improved = False
            for idx in range(3):
                for delta in (-step_y, step_y):
                    cand = best_y[:]
                    cand[idx] = max(0, min(500, cand[idx] + delta))
                    l = loss(cand[0], cand[1], cand[2], best_x4, best_hv)
                    if l < best_l - 1e-9:
                        best_l, best_y, improved = l, cand, True
            for delta in (-step_x4, step_x4):
                cx4 = max(1700, min(12000, best_x4 + delta))
                l = loss(best_y[0], best_y[1], best_y[2], cx4, best_hv)
                if l < best_l - 1e-9:
                    best_l, best_x4, improved = l, cx4, True
            for delta in (-step_hv, step_hv):
                chv = max(0.0, min(1.5, best_hv + delta))
                l = loss(best_y[0], best_y[1], best_y[2], best_x4, chv)
                if l < best_l - 1e-9:
                    best_l, best_hv, improved = l, chv, True

    rmse = math.sqrt(best_l / len(samples))
    return {
        "params": [500, best_y[0], 1000, best_y[1], 1667, best_y[2], best_x4, 0],
        "hv_ratio": best_hv,
        "rmse": rmse,
    }


# ============================================================================
# Pycairo Plotting Helpers
# ============================================================================

def draw_panel_box(cr, x, y, w, h, title, subtitle=""):
    cr.set_source_rgb(0.985, 0.988, 0.994)
    cr.rectangle(x, y, w, h)
    cr.fill()
    cr.set_source_rgb(0.84, 0.86, 0.90)
    cr.set_line_width(1.0)
    cr.rectangle(x, y, w, h)
    cr.stroke()

    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(13.0)
    cr.set_source_rgb(0.10, 0.12, 0.16)
    cr.move_to(x, y - 22 if subtitle else y - 10)
    cr.show_text(title)
    if subtitle:
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.5)
        cr.set_source_rgb(0.36, 0.40, 0.46)
        cr.move_to(x, y - 7)
        cr.show_text(subtitle)


def draw_axes_grid(cr, x, y, w, h, x_ticks, y_ticks, xmin, xmax, ymin, ymax, xlabel, ylabel):
    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
    cr.set_font_size(10.0)
    for xv in x_ticks:
        tx = x + (xv - xmin) / (xmax - xmin) * w
        cr.set_source_rgb(0.90, 0.91, 0.94)
        cr.set_line_width(1.0)
        cr.move_to(tx, y)
        cr.line_to(tx, y + h)
        cr.stroke()
        cr.set_source_rgb(0.30, 0.33, 0.38)
        lbl = f"{xv:g}"
        ext = cr.text_extents(lbl)
        cr.move_to(tx - ext.width / 2.0, y + h + 15)
        cr.show_text(lbl)

    for yv in y_ticks:
        ty = y + h - (yv - ymin) / (ymax - ymin) * h
        cr.set_source_rgb(0.90, 0.91, 0.94)
        cr.set_line_width(1.0)
        cr.move_to(x, ty)
        cr.line_to(x + w, ty)
        cr.stroke()
        cr.set_source_rgb(0.30, 0.33, 0.38)
        lbl = f"{yv:.2f}" if ymax <= 1.2 else f"{yv:g}"
        ext = cr.text_extents(lbl)
        cr.move_to(x - ext.width - 7, ty + 3.5)
        cr.show_text(lbl)

    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(10.5)
    cr.set_source_rgb(0.20, 0.22, 0.26)
    ext_x = cr.text_extents(xlabel)
    cr.move_to(x + (w - ext_x.width) / 2.0, y + h + 32)
    cr.show_text(xlabel)

    cr.save()
    cr.translate(x - 42, y + h / 2.0)
    cr.rotate(-math.pi / 2.0)
    ext_y = cr.text_extents(ylabel)
    cr.move_to(-ext_y.width / 2.0, 0)
    cr.show_text(ylabel)
    cr.restore()


def plot_polyline(cr, pts, x, y, w, h, xmin, xmax, ymin, ymax, color, width=2.2, dash=None, markers=False):
    if not pts:
        return
    cr.save()
    cr.set_source_rgb(*color)
    cr.set_line_width(width)
    if dash:
        cr.set_dash(dash)
    started = False
    for px, py in pts:
        sx = x + (px - xmin) / (xmax - xmin) * w
        sy = y + h - (max(ymin, min(ymax, py)) - ymin) / (ymax - ymin) * h
        if not started:
            cr.move_to(sx, sy)
            started = True
        else:
            cr.line_to(sx, sy)
    cr.stroke()
    if markers:
        cr.set_dash([])
        for px, py in pts:
            sx = x + (px - xmin) / (xmax - xmin) * w
            sy = y + h - (max(ymin, min(ymax, py)) - ymin) / (ymax - ymin) * h
            cr.arc(sx, sy, 2.6, 0, 2 * math.pi)
            cr.fill()
    cr.restore()


# ============================================================================
# Chart 1: Clearstem Linux Baseline Dashboard (results/clearstem_dilation_curves.png)
# ============================================================================

def render_baseline_chart(dil_rows, sub_rows, out_png):
    W, H = 1480, 960
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, W, H)
    cr = cairo.Context(surf)
    cr.set_source_rgb(1, 1, 1)
    cr.paint()

    # Main Title
    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(19.0)
    cr.set_source_rgb(0.08, 0.10, 0.14)
    cr.move_to(48, 36)
    cr.show_text("Clearstem Linux Baseline — Optical Stem Dilation & Subpixel Characterization (6–64 ppem, wght 100–900)")
    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
    cr.set_font_size(11.5)
    cr.set_source_rgb(0.35, 0.38, 0.44)
    cr.move_to(48, 56)
    cr.show_text("Canonical frozen Clearstem curve [500,325, 1000,250, 1667,200, 2333,0], sy = 2/3 sx — FreeType 2.15.0 hintless baseline ready for 1:1 macOS overlay")

    # Panel coordinates (2x2)
    pw, ph = 635, 345
    p1 = (72, 112)
    p2 = (792, 112)
    p3 = (72, 558)
    p4 = (792, 558)

    # ---- Panel A: Delta w_v (solid) & Delta h_h (dashed) vs ppem across strengths ----
    draw_panel_box(cr, p1[0], p1[1], pw, ph,
                   "A. Vertical (Δw_v, solid) & Horizontal (Δh_h, dashed) Dilation vs. Size",
                   "Inter Variable (wght=400) across Clearstem strengths 0.5× (light), 1.0× (default), 1.5× (strong)")
    draw_axes_grid(cr, p1[0], p1[1], pw, ph,
                   [6, 10, 14, 18, 22, 26, 32, 40, 48, 56, 64],
                   [0.0, 0.10, 0.20, 0.30, 0.40, 0.50],
                   6, 64, 0.0, 0.52, "Rasterization Size (ppem)", "Measured Stem Dilation (px)")

    preset_colors = {
        "light":   (0.18, 0.65, 0.42),
        "default": (0.06, 0.42, 0.88),
        "strong":  (0.84, 0.22, 0.20),
    }
    for pname in ("light", "default", "strong"):
        sub = sorted(
            [r for r in dil_rows if r["font_id"] == "inter_var" and r["wght"] == "400" and r["preset"] == pname],
            key=lambda r: int(r["ppem"])
        )
        pts_v = [(int(r["ppem"]), float(r["delta_wv_px"])) for r in sub]
        pts_h = [(int(r["ppem"]), float(r["delta_hh_px"])) for r in sub]
        plot_polyline(cr, pts_v, p1[0], p1[1], pw, ph, 6, 64, 0.0, 0.52, preset_colors[pname], 2.4, None, True)
        plot_polyline(cr, pts_h, p1[0], p1[1], pw, ph, 6, 64, 0.0, 0.52, preset_colors[pname], 1.8, [6.0, 4.0], False)

    # Legend inside Panel A
    lx, ly = p1[0] + pw - 210, p1[1] + 20
    for idx, (pname, lbl) in enumerate([("strong", "Strong (1.5×)"), ("default", "Default (1.0×)"), ("light", "Light (0.5×)")]):
        cr.set_source_rgb(*preset_colors[pname])
        cr.set_line_width(2.5)
        cr.move_to(lx, ly + idx * 18)
        cr.line_to(lx + 24, ly + idx * 18)
        cr.stroke()
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.5)
        cr.set_source_rgb(0.15, 0.17, 0.22)
        cr.move_to(lx + 32, ly + idx * 18 + 3.5)
        cr.show_text(lbl)
    cr.set_source_rgb(0.35, 0.38, 0.44)
    cr.set_font_size(9.5)
    cr.move_to(lx, ly + 60)
    cr.show_text("Solid = Δw_v (vertical stems)")
    cr.move_to(lx, ly + 74)
    cr.show_text("Dashed = Δh_h (horizontal bars)")

    # ---- Panel B: Weight Taper (Inter Variable wght 100..900, default 1.0x) ----
    draw_panel_box(cr, p2[0], p2[1], pw, ph,
                   "B. Weight-Adaptive Taper across wght 100–900 (Inter Variable)",
                   "Measured Δw_v (px) at Clearstem default (1.0×); heavier weights taper earlier via scaled_stem = stem(wght) × ppem")
    draw_axes_grid(cr, p2[0], p2[1], pw, ph,
                   [6, 10, 14, 18, 22, 26, 32, 40, 48, 56, 64],
                   [0.0, 0.10, 0.20, 0.30, 0.35],
                   6, 64, 0.0, 0.36, "Rasterization Size (ppem)", "Vertical Stem Dilation Δw_v (px)")

    wght_palette = [
        (100, (0.10, 0.68, 0.72)),
        (200, (0.12, 0.56, 0.80)),
        (300, (0.08, 0.44, 0.86)),
        (400, (0.18, 0.30, 0.82)),
        (500, (0.45, 0.24, 0.78)),
        (600, (0.68, 0.22, 0.66)),
        (700, (0.82, 0.20, 0.42)),
        (800, (0.88, 0.30, 0.18)),
        (900, (0.76, 0.16, 0.12)),
    ]
    for w, col in wght_palette:
        sub = sorted(
            [r for r in dil_rows if r["font_id"] == "inter_var" and int(r["wght"]) == w and r["preset"] == "default"],
            key=lambda r: int(r["ppem"])
        )
        pts = [(int(r["ppem"]), float(r["delta_wv_px"])) for r in sub]
        lw = 2.6 if w in (100, 400, 900) else 1.5
        plot_polyline(cr, pts, p2[0], p2[1], pw, ph, 6, 64, 0.0, 0.36, col, lw, None, False)

    # Legend inside Panel B (2 columns)
    lx, ly = p2[0] + pw - 205, p2[1] + 20
    for idx, (w, col) in enumerate(wght_palette):
        cx = lx + (idx // 5) * 98
        cy = ly + (idx % 5) * 17
        cr.set_source_rgb(*col)
        cr.set_line_width(2.5)
        cr.move_to(cx, cy)
        cr.line_to(cx + 18, cy)
        cr.stroke()
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.0)
        cr.set_source_rgb(0.15, 0.17, 0.22)
        cr.move_to(cx + 24, cy + 3.5)
        cr.show_text(f"wght {w}")

    # ---- Panel C: Style Comparison at 14 ppem (Δw_v vs Δh_h + H/V Ratio) ----
    draw_panel_box(cr, p3[0], p3[1], pw, ph,
                   "C. Style & Classification Dilation at 14 ppem (Clearstem 1.0×)",
                   "Measured Δw_v (blue), Δh_h (teal), and anisotropy ratio Δh_h/Δw_v across Sans, Bold, Serif, Mono")
    style_items = [
        ("inter_var", "200", "Inter Var 200"),
        ("inter_var", "400", "Inter Var 400"),
        ("inter_var", "700", "Inter Var 700"),
        ("noto_sans_reg", "400", "Noto Sans Reg"),
        ("noto_sans_bold", "700", "Noto Sans Bold"),
        ("noto_serif_reg", "400", "Noto Serif Reg"),
        ("jetbrains_mono", "400", "JetBrains Mono"),
    ]
    lookup = {(r["font_id"], r["wght"], int(r["ppem"]), r["preset"]): r for r in dil_rows}
    ymax_c = 0.34
    draw_axes_grid(cr, p3[0], p3[1], pw, ph, [], [0.0, 0.10, 0.20, 0.30], 0, 1, 0.0, ymax_c, "", "Measured Dilation (px)")

    n_items = len(style_items)
    slot_w = pw / n_items
    for idx, (fid, w, lbl) in enumerate(style_items):
        r = lookup.get((fid, w, 14, "default"))
        if not r:
            continue
        dwv = float(r["delta_wv_px"])
        dhh = float(r["delta_hh_px"])
        hvr = float(r["hv_ratio"])
        cx = p3[0] + idx * slot_w + slot_w * 0.18
        bw = slot_w * 0.28

        hv_h = (dwv / ymax_c) * ph
        cr.set_source_rgb(0.06, 0.42, 0.88)
        cr.rectangle(cx, p3[1] + ph - hv_h, bw, hv_h)
        cr.fill()

        hh_h = (dhh / ymax_c) * ph
        cr.set_source_rgb(0.12, 0.66, 0.56)
        cr.rectangle(cx + bw + 4, p3[1] + ph - hh_h, bw, hh_h)
        cr.fill()

        # Value annotations
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
        cr.set_font_size(9.0)
        cr.set_source_rgb(0.18, 0.20, 0.25)
        cr.move_to(cx - 2, p3[1] + ph - max(hv_h, hh_h) - 8)
        cr.show_text(f"r={hvr:.2f}")

        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(9.5)
        ext = cr.text_extents(lbl)
        cr.move_to(p3[0] + (idx + 0.5) * slot_w - ext.width / 2.0, p3[1] + ph + 16)
        cr.show_text(lbl)

    # Legend Panel C
    cr.set_source_rgb(0.06, 0.42, 0.88)
    cr.rectangle(p3[0] + pw - 190, p3[1] + 14, 12, 10)
    cr.fill()
    cr.set_source_rgb(0.15, 0.17, 0.22)
    cr.set_font_size(10.0)
    cr.move_to(p3[0] + pw - 172, p3[1] + 23)
    cr.show_text("Δw_v (vertical stems)")
    cr.set_source_rgb(0.12, 0.66, 0.56)
    cr.rectangle(p3[0] + pw - 190, p3[1] + 32, 12, 10)
    cr.fill()
    cr.set_source_rgb(0.15, 0.17, 0.22)
    cr.move_to(p3[0] + pw - 172, p3[1] + 41)
    cr.show_text("Δh_h (horizontal bars)")

    # ---- Panel D: Fractional Glyph Origin Contrast Energy across 16 phases at 14 ppem ----
    draw_panel_box(cr, p4[0], p4[1], pw, ph,
                   "D. Fractional Origin Contrast Energy E = Sum(a^2)/Sum(a) at 14 ppem",
                   "Inter Variable (wght=400, avg over I,H,n,e,o) across 16 phases dx in [0, 15/16] px")
    draw_axes_grid(cr, p4[0], p4[1], pw, ph,
                   [0.0, 0.25, 0.50, 0.75, 1.0],
                   [0.55, 0.60, 0.65, 0.70, 0.75, 0.80, 0.85],
                   0.0, 1.0, 0.54, 0.86, "Fractional Horizontal Origin dx (px)", "Contrast Energy E")

    sub_specs = [
        ("default", "unquantized", (0.06, 0.42, 0.88), None,       "Clearstem 1.0× (unquantized, 16 phases)"),
        ("default", "quant_4",     (0.12, 0.66, 0.56), [6.0, 4.0], "Clearstem 1.0× (1/4 px quantized, 4 buckets)"),
        ("off",     "unquantized", (0.82, 0.24, 0.22), None,       "Hintless 0.0× (unquantized, 16 phases)"),
        ("off",     "integer",     (0.50, 0.52, 0.58), [3.0, 3.0], "Hintless 0.0× (integer snapped, 1 bucket)"),
    ]
    for idx, (pr, pm, col, dash, lbl) in enumerate(sub_specs):
        by_dx = defaultdict(list)
        for r in sub_rows:
            if r["font_id"] == "inter_var" and int(r["ppem"]) == 14 and r["preset"] == pr and r["pos_mode"] == pm:
                by_dx[float(r["dx"])].append(float(r["energy"]))
        pts = sorted((dx, sum(vs) / len(vs)) for dx, vs in by_dx.items())
        if pts:
            pts.append((1.0, pts[0][1]))
        plot_polyline(cr, pts, p4[0], p4[1], pw, ph, 0.0, 1.0, 0.54, 0.86, col, 2.2, dash, False)

        # Legend
        ly_i = p4[1] + ph - 74 + idx * 17
        cr.save()
        cr.set_source_rgb(*col)
        cr.set_line_width(2.2)
        if dash:
            cr.set_dash(dash)
        cr.move_to(p4[0] + 18, ly_i)
        cr.line_to(p4[0] + 44, ly_i)
        cr.stroke()
        cr.restore()
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.0)
        cr.set_source_rgb(0.15, 0.17, 0.22)
        cr.move_to(p4[0] + 52, ly_i + 3.5)
        cr.show_text(lbl)

    surf.write_to_png(out_png)
    print(f"Wrote baseline chart -> {out_png}")


# ============================================================================
# Chart 2 & 3: macOS vs Clearstem Overlay + Subpixel Quantization
# ============================================================================

def render_macos_comparison_charts(mac_dil, mac_ctx, mac_sub, base_dil, model_fits, out_dir):
    # ---- Chart A: macOS vs Clearstem 2x2 Overlay ----
    W, H = 1480, 960
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, W, H)
    cr = cairo.Context(surf)
    cr.set_source_rgb(1, 1, 1)
    cr.paint()

    os_build = mac_dil[0]["os_build"] if mac_dil else "unknown"
    arch = mac_dil[0]["arch"] if mac_dil else "unknown"

    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(19.0)
    cr.set_source_rgb(0.08, 0.10, 0.14)
    cr.move_to(48, 36)
    cr.show_text(f"macOS CoreGraphics ({os_build}, {arch}) vs. Clearstem Linux — Empirical Optical Dilation Overlay")
    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
    cr.set_font_size(11.5)
    cr.set_source_rgb(0.35, 0.38, 0.44)
    cr.move_to(48, 56)
    cr.show_text("Measured in kCGColorSpaceLinearSRGB (pure geometric coverage with RGB smoothing active) vs. FreeType Clearstem baseline")

    pw, ph = 635, 345
    p1 = (72, 112)
    p2 = (792, 112)
    p3 = (72, 558)
    p4 = (792, 558)

    # Pick primary variable/sans font for curve overlay
    pref_fonts = ["inter_var", "ibm_plex_var", "sf_pro_var", "noto_sans_reg", "helvetica_neue_reg"]
    avail_mac_fonts = {r["font_id"] for r in mac_dil if r["script"] == "latin"}
    main_font = next((f for f in pref_fonts if f in avail_mac_fonts), next(iter(avail_mac_fonts), ""))

    # Panel A: macOS levels 0..3 Δw_v (solid) & Δh_h (dashed) vs Clearstem 1.0x (black)
    draw_panel_box(cr, p1[0], p1[1], pw, ph,
                   f"A. macOS Levels 0–3 vs. Clearstem 1.0× ({main_font}, wght=400)",
                   "Solid = Δw_v (vertical stems), Dashed = Δh_h (horizontal bars), Black = Clearstem 1.0×")

    mac_pts_all = [r for r in mac_dil if r["font_id"] == main_font and r["wght"] == "400" and r["context"] == "linear_bow"]
    ymax_a = max([0.45] + [max(abs(float(r["delta_wv_px"])), abs(float(r["delta_hh_px"]))) * 1.15 for r in mac_pts_all])
    ymax_a = round(ymax_a * 10.0 + 0.5) / 10.0
    draw_axes_grid(cr, p1[0], p1[1], pw, ph,
                   [6, 10, 14, 18, 24, 32, 40, 48, 56, 64],
                   [0.0, ymax_a * 0.25, ymax_a * 0.5, ymax_a * 0.75, ymax_a],
                   6, 64, -0.02, ymax_a, "Rasterization Size (ppem)", "Measured Stem Dilation (px)")

    lvl_colors = {
        "0": (0.58, 0.60, 0.66),
        "1": (0.16, 0.64, 0.42),
        "2": (0.06, 0.44, 0.88),
        "3": (0.85, 0.22, 0.20),
    }
    for lvl in ("0", "1", "2", "3"):
        sub = sorted([r for r in mac_pts_all if r["smoothing_level"] == lvl], key=lambda r: int(r["ppem"]))
        if not sub:
            continue
        pv = [(int(r["ppem"]), float(r["delta_wv_px"])) for r in sub]
        phh = [(int(r["ppem"]), float(r["delta_hh_px"])) for r in sub]
        plot_polyline(cr, pv, p1[0], p1[1], pw, ph, 6, 64, -0.02, ymax_a, lvl_colors[lvl], 2.2, None, True)
        plot_polyline(cr, phh, p1[0], p1[1], pw, ph, 6, 64, -0.02, ymax_a, lvl_colors[lvl], 1.6, [5.0, 4.0], False)

    if base_dil:
        bsub = sorted([r for r in base_dil if r["font_id"] == "inter_var" and r["wght"] == "400" and r["preset"] == "default"],
                      key=lambda r: int(r["ppem"]))
        bv = [(int(r["ppem"]), float(r["delta_wv_px"])) for r in bsub]
        bh = [(int(r["ppem"]), float(r["delta_hh_px"])) for r in bsub]
        plot_polyline(cr, bv, p1[0], p1[1], pw, ph, 6, 64, -0.02, ymax_a, (0.08, 0.08, 0.10), 2.4, None, False)
        plot_polyline(cr, bh, p1[0], p1[1], pw, ph, 6, 64, -0.02, ymax_a, (0.08, 0.08, 0.10), 1.6, [5.0, 4.0], False)

    lx, ly = p1[0] + pw - 210, p1[1] + 18
    for idx, (lbl, col) in enumerate([
        ("macOS Level 3 (Heavy)", lvl_colors["3"]),
        ("macOS Level 2 (Medium)", lvl_colors["2"]),
        ("macOS Level 1 (Light)", lvl_colors["1"]),
        ("macOS Level 0 (Off)", lvl_colors["0"]),
        ("Clearstem 1.0× (Linux)", (0.08, 0.08, 0.10)),
    ]):
        cr.set_source_rgb(*col)
        cr.set_line_width(2.4)
        cr.move_to(lx, ly + idx * 17)
        cr.line_to(lx + 22, ly + idx * 17)
        cr.stroke()
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.0)
        cr.set_source_rgb(0.15, 0.17, 0.22)
        cr.move_to(lx + 30, ly + idx * 17 + 3.5)
        cr.show_text(lbl)

    # Panel B: Weight Taper at 14 ppem (macOS levels 1..3 vs Clearstem 1.0x)
    draw_panel_box(cr, p2[0], p2[1], pw, ph,
                   f"B. Weight Dependence at 14 ppem ({main_font}, wght 100–900)",
                   "Tests whether macOS tapers dilation on bold weights (like Clearstem) or applies flat weight-invariant dilation")
    draw_axes_grid(cr, p2[0], p2[1], pw, ph,
                   [100, 200, 300, 400, 500, 600, 700, 800, 900],
                   [0.0, ymax_a * 0.25, ymax_a * 0.5, ymax_a * 0.75, ymax_a],
                   100, 900, -0.02, ymax_a, "Font Weight Axis (wght)", "Measured Δw_v at 14 ppem (px)")

    for lvl in ("1", "2", "3"):
        sub = sorted(
            [r for r in mac_dil if r["font_id"] == main_font and int(r["ppem"]) == 14
             and r["context"] == "linear_bow" and r["smoothing_level"] == lvl],
            key=lambda r: int(r["wght"])
        )
        pts = [(int(r["wght"]), float(r["delta_wv_px"])) for r in sub]
        plot_polyline(cr, pts, p2[0], p2[1], pw, ph, 100, 900, -0.02, ymax_a, lvl_colors[lvl], 2.3, None, True)
    if base_dil:
        bsub = sorted(
            [r for r in base_dil if r["font_id"] == "inter_var" and int(r["ppem"]) == 14 and r["preset"] == "default"],
            key=lambda r: int(r["wght"])
        )
        pts = [(int(r["wght"]), float(r["delta_wv_px"])) for r in bsub]
        plot_polyline(cr, pts, p2[0], p2[1], pw, ph, 100, 900, -0.02, ymax_a, (0.08, 0.08, 0.10), 2.4, [6.0, 4.0], True)

    # Panel C: Context & Polarity Comparison at 14 ppem (Level 2)
    draw_panel_box(cr, p3[0], p3[1], pw, ph,
                   "C. Rendering Context & Polarity Comparison (14 ppem, Level 2)",
                   "Δw_v across alpha_only, linear_bow, linear_wob, srgb_bow, srgb_wob, srgb_blue")
    ctx_rows = [r for r in mac_ctx if r["font_id"] == main_font and r["wght"] == "400"
                and int(r["ppem"]) == 14 and r["smoothing_level"] == "2"]
    ctx_labels = [
        ("alpha", "alpha_only"),
        ("linbow", "linear_bow"),
        ("linwob", "linear_wob"),
        ("srgbbow", "srgb_bow"),
        ("srgbwob", "srgb_wob"),
        ("srgbblue", "srgb_blue"),
    ]
    draw_axes_grid(cr, p3[0], p3[1], pw, ph, [], [0.0, ymax_a * 0.25, ymax_a * 0.5, ymax_a * 0.75, ymax_a],
                   0, 1, -0.02, ymax_a, "", "Smooth - NoSmooth Δw_v (px)")
    if ctx_rows:
        cr0 = ctx_rows[0]
        sw = pw / len(ctx_labels)
        for idx, (k, lbl) in enumerate(ctx_labels):
            dwv = float(cr0[f"wv_{k}_smooth"]) - float(cr0[f"wv_{k}_nosmooth"])
            dhh = float(cr0[f"hh_{k}_smooth"]) - float(cr0[f"hh_{k}_nosmooth"])
            bx = p3[0] + idx * sw + sw * 0.18
            bw = sw * 0.28
            y0 = p3[1] + ph - (0.0 - (-0.02)) / (ymax_a - (-0.02)) * ph
            yv = p3[1] + ph - (max(-0.02, min(ymax_a, dwv)) - (-0.02)) / (ymax_a - (-0.02)) * ph
            yh = p3[1] + ph - (max(-0.02, min(ymax_a, dhh)) - (-0.02)) / (ymax_a - (-0.02)) * ph
            cr.set_source_rgb(0.06, 0.44, 0.88)
            cr.rectangle(bx, min(y0, yv), bw, abs(y0 - yv))
            cr.fill()
            cr.set_source_rgb(0.14, 0.66, 0.54)
            cr.rectangle(bx + bw + 4, min(y0, yh), bw, abs(y0 - yh))
            cr.fill()
            cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
            cr.set_font_size(9.5)
            cr.set_source_rgb(0.18, 0.20, 0.24)
            ext = cr.text_extents(lbl)
            cr.move_to(p3[0] + (idx + 0.5) * sw - ext.width / 2.0, p3[1] + ph + 16)
            cr.show_text(lbl)

    # Panel D: Nested Model Fit RMSE (Models 1..4 for Level 2)
    draw_panel_box(cr, p4[0], p4[1], pw, ph,
                   "D. Nested Model Selection RMSE (macOS Level 2, linear_bow)",
                   "Does Apple depend on H/V orientation, weight, and local geometry? Lower RMSE = better fit")
    fits_l2 = model_fits.get("2") or next(iter(model_fits.values()), None)
    if fits_l2:
        max_rmse = max(0.05, max(m["rmse"] for m in fits_l2) * 1.25)
        draw_axes_grid(cr, p4[0], p4[1], pw, ph, [], [0.0, max_rmse * 0.25, max_rmse * 0.5, max_rmse * 0.75, max_rmse],
                       0, 1, 0.0, max_rmse, "", "Cross-Section RMSE (px)")
        short_names = ["M1: Size Iso", "M2: +Aniso H/V", "M3: +Weight", "M4: +Geometry"]
        bar_cols = [(0.52, 0.56, 0.64), (0.06, 0.44, 0.88), (0.14, 0.64, 0.46), (0.82, 0.44, 0.14)]
        sw = pw / 4.0
        for idx, m in enumerate(fits_l2):
            bh = (m["rmse"] / max_rmse) * ph
            bx = p4[0] + idx * sw + sw * 0.22
            bw = sw * 0.56
            cr.set_source_rgb(*bar_cols[idx])
            cr.rectangle(bx, p4[1] + ph - bh, bw, bh)
            cr.fill()
            cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
            cr.set_font_size(10.0)
            cr.set_source_rgb(0.14, 0.16, 0.20)
            txt = f"{m['rmse']:.4f} px (R²={m['r2']:.3f})"
            ext = cr.text_extents(txt)
            cr.move_to(p4[0] + (idx + 0.5) * sw - ext.width / 2.0, p4[1] + ph - bh - 8)
            cr.show_text(txt)
            cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
            ext2 = cr.text_extents(short_names[idx])
            cr.move_to(p4[0] + (idx + 0.5) * sw - ext2.width / 2.0, p4[1] + ph + 16)
            cr.show_text(short_names[idx])

    out_png1 = os.path.join(out_dir, "macos_vs_clearstem_dilation.png")
    surf.write_to_png(out_png1)
    print(f"Wrote macOS comparison chart -> {out_png1}")

    # ---- Chart B: Subpixel Quantization Staircase ----
    if mac_sub:
        W2, H2 = 1280, 520
        s2 = cairo.ImageSurface(cairo.FORMAT_ARGB32, W2, H2)
        cr2 = cairo.Context(s2)
        cr2.set_source_rgb(1, 1, 1)
        cr2.paint()
        cr2.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
        cr2.set_font_size(17.5)
        cr2.set_source_rgb(0.08, 0.10, 0.14)
        cr2.move_to(48, 34)
        cr2.show_text(f"macOS CoreGraphics Subpixel Positioning & Quantization ({main_font}, 14 ppem, Level 2, smooth=YES)")

        lp = (72, 94, 540, 355)
        rp = (690, 94, 540, 355)
        draw_panel_box(cr2, lp[0], lp[1], lp[2], lp[3],
                       "A. Rendered Centroid Shift (x_com - x_com(0)) vs. Requested dx",
                       "Staircase steps directly reveal CoreGraphics internal quantization buckets")
        draw_axes_grid(cr2, lp[0], lp[1], lp[2], lp[3],
                       [0.0, 0.25, 0.50, 0.75, 1.0], [0.0, 0.25, 0.50, 0.75, 1.0],
                       0.0, 1.0, -0.05, 1.05, "Requested Fractional Offset dx (px)", "Measured Centroid Shift (px)")

        draw_panel_box(cr2, rp[0], rp[1], rp[2], rp[3],
                       "B. Contrast Energy E = Sum(a^2)/Sum(a) Across 16 Subpixel Phases",
                       "Flat line = quantized/snapped; periodic wave = continuous subpixel positioning")
        draw_axes_grid(cr2, rp[0], rp[1], rp[2], rp[3],
                       [0.0, 0.25, 0.50, 0.75, 1.0], [0.55, 0.65, 0.75, 0.85, 0.95],
                       0.0, 1.0, 0.52, 0.96, "Requested Fractional Offset dx (px)", "Contrast Energy E")

        # Ideal y=x reference line on Panel A
        plot_polyline(cr2, [(0.0, 0.0), (1.0, 1.0)], lp[0], lp[1], lp[2], lp[3],
                      0.0, 1.0, -0.05, 1.05, (0.75, 0.77, 0.80), 1.2, [4.0, 4.0], False)

        combos = [
            (1, 0, (0.06, 0.44, 0.88), "SubpxPos=ON, Quant=OFF"),
            (1, 1, (0.14, 0.64, 0.46), "SubpxPos=ON, Quant=ON"),
            (0, 1, (0.85, 0.48, 0.10), "SubpxPos=OFF, Quant=ON"),
            (0, 0, (0.76, 0.22, 0.24), "SubpxPos=OFF, Quant=OFF"),
        ]
        for idx, (sp, sq, col, lbl) in enumerate(combos):
            rows_c = [r for r in mac_sub if r["font_id"] == main_font and int(r["ppem"]) == 14
                      and r["smoothing_level"] == "2" and int(r["smooth"]) == 1
                      and int(r["subpixel_pos"]) == sp and int(r["subpixel_quant"]) == sq]
            if not rows_c:
                continue
            by_dx_com = defaultdict(list)
            by_dx_en = defaultdict(list)
            base_com = {}
            for r in rows_c:
                if int(r["dx_idx"]) == 0:
                    base_com[r["glyph_tag"]] = float(r["x_com"])
            distinct_vals = set()
            for r in rows_c:
                g = r["glyph_tag"]
                if g in base_com:
                    by_dx_com[float(r["dx"])].append(float(r["x_com"]) - base_com[g])
                    by_dx_en[float(r["dx"])].append(float(r["energy"]))
                    distinct_vals.add(int(r["phase_distinct_hashes"]))
            pts_com = sorted((dx, sum(v) / len(v)) for dx, v in by_dx_com.items())
            pts_en = sorted((dx, sum(v) / len(v)) for dx, v in by_dx_en.items())
            plot_polyline(cr2, pts_com, lp[0], lp[1], lp[2], lp[3], 0.0, 1.0, -0.05, 1.05, col, 2.2, None, True)
            plot_polyline(cr2, pts_en, rp[0], rp[1], rp[2], rp[3], 0.0, 1.0, 0.52, 0.96, col, 2.2, None, True)

            d_med = int(statistics.median(distinct_vals)) if distinct_vals else 0
            ly_i = lp[1] + 20 + idx * 18
            cr2.set_source_rgb(*col)
            cr2.set_line_width(2.4)
            cr2.move_to(lp[0] + 16, ly_i)
            cr2.line_to(lp[0] + 38, ly_i)
            cr2.stroke()
            cr2.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
            cr2.set_font_size(10.0)
            cr2.set_source_rgb(0.15, 0.17, 0.22)
            cr2.move_to(lp[0] + 46, ly_i + 3.5)
            cr2.show_text(f"{lbl} ({d_med} buckets/16)")

        out_png2 = os.path.join(out_dir, "macos_subpixel_quantization.png")
        s2.write_to_png(out_png2)
        print(f"Wrote macOS subpixel quantization chart -> {out_png2}")


# ============================================================================
# Sample Extraction & Reporting
# ============================================================================

def load_csv(path):
    if not path or not os.path.exists(path):
        return []
    with open(path, newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f))


def build_samples_from_hv_rows(hv_rows, dil_rows, is_macos, key_field, key_val, context="linear_bow"):
    """Build granular per-glyph samples for Models 1..4 from stem_hv CSV."""
    # Map (font_id, wght, ppem) -> normalized counter luminance from aggregate table
    counter_map = {}
    for r in dil_rows:
        if is_macos and r.get("context") != context:
            continue
        if r.get(key_field) != key_val:
            continue
        pp = float(r["ppem"])
        lum_key = "counter_lum_nosmooth" if is_macos else "counter_lum_base"
        counter_map[(r["font_id"], r["wght"], r["ppem"])] = float(r.get(lum_key, 0.0)) / (pp * pp)

    samples = []
    for r in hv_rows:
        if r.get("script") != "latin":
            continue
        if r.get("measure_valid") != "1":
            continue
        if r.get(key_field) != key_val:
            continue
        if is_macos and r.get("context") != context:
            continue
        ori = r.get("orientation")
        if ori not in ("vertical", "horizontal"):
            continue
        w_key = "w_nosmooth" if is_macos else "w_base"
        samples.append({
            "ppem": int(r["ppem"]),
            "is_h": 1 if ori == "horizontal" else 0,
            "wght": int(r["wght"]),
            "w_base": float(r[w_key]),
            "style": r["style"],
            "counter_norm": counter_map.get((r["font_id"], r["wght"], r["ppem"]), 0.0),
            "y": float(r["delta_w_px"]),
        })
    return samples


def print_model_table(title, fits):
    print(f"\n=== {title} (n={fits[0]['n']}) ===")
    print(f"{'Model':<42s} {'p':>3s} {'R^2':>7s} {'RMSE(px)':>10s} {'MAE(px)':>9s} {'dRMSE':>9s} {'F':>9s} {'p-val':>10s}")
    for m in fits:
        pv_str = f"{m['p_vs_prev']:.2e}" if m["model_id"] > 1 else "-"
        f_str = f"{m['F_vs_prev']:.2f}" if m["model_id"] > 1 else "-"
        dr_str = f"{m['delta_rmse']:+.5f}" if m["model_id"] > 1 else "-"
        print(f"{m['label']:<42s} {m['p']:3d} {m['r2']:7.4f} {m['rmse']:10.5f} {m['mae']:9.5f} {dr_str:>9s} {f_str:>9s} {pv_str:>10s}")


def run_baseline_only(baseline_csv, out_dir):
    dil_rows = load_csv(baseline_csv)
    if not dil_rows:
        print(f"ERROR: Could not load baseline CSV: {baseline_csv}", file=sys.stderr)
        sys.exit(1)
    base_dir = os.path.dirname(baseline_csv)
    hv_rows = load_csv(os.path.join(base_dir, "clearstem_stem_hv_baseline.csv"))
    sub_rows = load_csv(os.path.join(base_dir, "clearstem_subpixel_baseline.csv"))

    print(f"Loaded Clearstem Linux baseline: {len(dil_rows)} aggregate rows, {len(hv_rows)} stem rows, {len(sub_rows)} subpixel rows")

    # Sanity-check Models 1..4 on Clearstem default (1.0x)
    samples = build_samples_from_hv_rows(hv_rows, dil_rows, is_macos=False, key_field="preset", key_val="default")
    fits = fit_four_models(samples)
    if fits:
        print_model_table("Sanity Check: Nested Models 1..4 on Clearstem 1.0x Linux Baseline", fits)

    # Summarize subpixel energy swing
    if sub_rows:
        print("\n=== Clearstem Subpixel Contrast Energy Swing (Inter Variable, wght=400, 14 ppem) ===")
        for pr in ("off", "default"):
            for pm in ("unquantized", "quant_4", "integer"):
                s_e = [float(r["phase_energy_swing_pct"]) for r in sub_rows
                       if r["font_id"] == "inter_var" and int(r["ppem"]) == 14
                       and r["preset"] == pr and r["pos_mode"] == pm and int(r["dx_idx"]) == 0]
                s_h = [int(r["phase_distinct_hashes"]) for r in sub_rows
                       if r["font_id"] == "inter_var" and int(r["ppem"]) == 14
                       and r["preset"] == pr and r["pos_mode"] == pm and int(r["dx_idx"]) == 0]
                s_c = [float(r["phase_max_com_err"]) for r in sub_rows
                       if r["font_id"] == "inter_var" and int(r["ppem"]) == 14
                       and r["preset"] == pr and r["pos_mode"] == pm and int(r["dx_idx"]) == 0]
                if s_e:
                    print(f"  preset={pr:<7s} mode={pm:<11s} -> mean_energy_swing={statistics.mean(s_e):.2f}%, "
                          f"distinct_hashes={statistics.median(s_h):.0f}/16, max_com_err={statistics.mean(s_c):.3f} px")

    os.makedirs(out_dir, exist_ok=True)
    out_png = os.path.join(out_dir, "clearstem_dilation_curves.png")
    render_baseline_chart(dil_rows, sub_rows, out_png)


def run_macos_analysis(macos_dir, baseline_csv, out_dir):
    mac_dil = load_csv(os.path.join(macos_dir, "dilation_sweep.csv"))
    mac_hv = load_csv(os.path.join(macos_dir, "stem_hv_sweep.csv"))
    mac_ctx = load_csv(os.path.join(macos_dir, "context_comparison.csv"))
    mac_sub = load_csv(os.path.join(macos_dir, "subpixel_sweep.csv"))
    base_dil = load_csv(baseline_csv) if baseline_csv else []

    if not mac_dil:
        print(f"ERROR: Missing dilation_sweep.csv in {macos_dir}", file=sys.stderr)
        sys.exit(1)

    os.makedirs(out_dir, exist_ok=True)
    os_build = mac_dil[0]["os_build"]
    arch = mac_dil[0]["arch"]
    levels = sorted({r["smoothing_level"] for r in mac_dil})
    print(f"Loaded macOS sweep ({os_build}, {arch}): {len(mac_dil)} dil rows, {len(mac_hv)} stem rows, "
          f"{len(mac_ctx)} ctx rows, {len(mac_sub)} subpixel rows; levels={levels}")

    report_lines = [
        f"# macOS CoreGraphics Empirical Optical Dilation Analysis ({os_build}, {arch})",
        "",
        "## 1. Nested Model Selection (Pure Linear-Light Coverage `linear_bow`)",
        "",
    ]

    model_fits = {}
    eq_curves = {}
    for lvl in levels:
        samples = build_samples_from_hv_rows(mac_hv, mac_dil, is_macos=True,
                                             key_field="smoothing_level", key_val=lvl, context="linear_bow")
        fits = fit_four_models(samples)
        if fits:
            model_fits[lvl] = fits
            print_model_table(f"macOS AppleFontSmoothing={lvl} (linear_bow)", fits)
            report_lines.append(f"### AppleFontSmoothing = {lvl} (`n = {fits[0]['n']}` stem cross-sections)")
            report_lines.append("")
            report_lines.append("| Model | Params | R² | RMSE (px) | MAE (px) | ΔRMSE | F vs prev | p-value |")
            report_lines.append("|---|---:|---:|---:|---:|---:|---:|---:|")
            for m in fits:
                dr = f"{m['delta_rmse']:+.5f}" if m["model_id"] > 1 else "—"
                fv = f"{m['F_vs_prev']:.2f}" if m["model_id"] > 1 else "—"
                pv = f"{m['p_vs_prev']:.2e}" if m["model_id"] > 1 else "—"
                report_lines.append(
                    f"| {m['label']} | {m['p']} | {m['r2']:.4f} | {m['rmse']:.5f} | {m['mae']:.5f} | {dr} | {fv} | {pv} |"
                )
            report_lines.append("")

            eq = fit_clearstem_equivalent_curve(samples)
            if eq:
                eq_curves[lvl] = eq
                pstr = ",".join(str(x) for x in eq["params"])
                print(f"  Closest Clearstem darkening-parameters (level {lvl}): {pstr}  (sy/sx={eq['hv_ratio']:.3f}, RMSE={eq['rmse']:.5f} px)")
                report_lines.append(
                    f"- **Closest Clearstem `darkening-parameters` fit:** `{pstr}`, `sy/sx = {eq['hv_ratio']:.3f}` (RMSE = `{eq['rmse']:.5f}` px)"
                )
                report_lines.append("")

    # Context & alpha_only vs linear_bow summary
    if mac_ctx:
        report_lines.append("## 2. Rendering Contexts & `alpha_only` vs. `linear_bow` Verification")
        report_lines.append("")
        report_lines.append("| Level | `alpha_only` vs `linear_bow` (nosmooth max diff) | `alpha_only` vs `linear_bow` (smooth max diff) | `Δw_v` `alpha_only` | `Δw_v` `linear_bow` | `Δw_v` `linear_wob` | `Δw_v` `srgb_bow` | `srgb_bow` max chroma |")
        report_lines.append("|---|---:|---:|---:|---:|---:|---:|---:|")
        print("\n=== Context Comparison at 14 ppem (wght=400) ===")
        for lvl in levels:
            c14 = [r for r in mac_ctx if r["smoothing_level"] == lvl and int(r["ppem"]) == 14 and r["wght"] == "400"]
            if not c14:
                continue
            no_max = max(int(r["alpha_vs_linbow_nosmooth_max"]) for r in c14)
            sm_max = max(int(r["alpha_vs_linbow_smooth_max"]) for r in c14)
            dw_a = statistics.mean(float(r["wv_alpha_smooth"]) - float(r["wv_alpha_nosmooth"]) for r in c14)
            dw_lb = statistics.mean(float(r["wv_linbow_smooth"]) - float(r["wv_linbow_nosmooth"]) for r in c14)
            dw_lw = statistics.mean(float(r["wv_linwob_smooth"]) - float(r["wv_linwob_nosmooth"]) for r in c14)
            dw_sb = statistics.mean(float(r["wv_srgbbow_smooth"]) - float(r["wv_srgbbow_nosmooth"]) for r in c14)
            chroma = max(int(r["srgbbow_max_chroma"]) for r in c14)
            print(f"  L={lvl}: alpha_vs_linbow(no) max={no_max}, (sm) max={sm_max} | "
                  f"d_wv: alpha={dw_a:+.4f}, lin_bow={dw_lb:+.4f}, lin_wob={dw_lw:+.4f}, srgb_bow={dw_sb:+.4f} | chroma={chroma}")
            report_lines.append(
                f"| {lvl} | {no_max} | {sm_max} | {dw_a:+.4f} px | {dw_lb:+.4f} px | {dw_lw:+.4f} px | {dw_sb:+.4f} px | {chroma} |"
            )
        report_lines.append("")

    # Subpixel quantization summary
    if mac_sub:
        report_lines.append("## 3. Subpixel Positioning & Quantization Buckets (14 ppem, 1/16 px steps)")
        report_lines.append("")
        report_lines.append("| Smooth | SubpxPos | SubpxQuant | Median Distinct Bitmaps (/16) | Mean Energy Swing (%) | Mean Max Centroid Err (px) |")
        report_lines.append("|---:|---:|---:|---:|---:|---:|")
        print("\n=== Subpixel Quantization Summary (14 ppem, Level 2, 16 phases) ===")
        for sm in (0, 1):
            for sp in (0, 1):
                for sq in (0, 1):
                    grp = [r for r in mac_sub if r["smoothing_level"] == "2" and int(r["ppem"]) == 14
                           and int(r["smooth"]) == sm and int(r["subpixel_pos"]) == sp
                           and int(r["subpixel_quant"]) == sq and int(r["dx_idx"]) == 0]
                    if not grp:
                        continue
                    dh = statistics.median(int(r["phase_distinct_hashes"]) for r in grp)
                    es = statistics.mean(float(r["phase_energy_swing_pct"]) for r in grp)
                    ce = statistics.mean(float(r["phase_max_com_err"]) for r in grp)
                    print(f"  smooth={sm} pos={sp} quant={sq} -> buckets={dh:.0f}/16, E_swing={es:.2f}%, max_com_err={ce:.4f} px")
                    report_lines.append(f"| {sm} | {sp} | {sq} | {dh:.0f} | {es:.2f}% | {ce:.4f} |")
        report_lines.append("")

    report_path = os.path.join(out_dir, "analysis_report.md")
    with open(report_path, "w", encoding="utf-8") as f:
        f.write("\n".join(report_lines) + "\n")
    print(f"Wrote analysis report -> {report_path}")

    render_macos_comparison_charts(mac_dil, mac_ctx, mac_sub, base_dil, model_fits, out_dir)


def main():
    ap = argparse.ArgumentParser(description="Analyze macOS CoreGraphics dilation sweep & Clearstem Linux baseline")
    ap.add_argument("--baseline-only", action="store_true", help="Analyze & plot Linux Clearstem baseline only")
    ap.add_argument("--macos-dir", default="", help="Directory containing macOS sweep CSVs")
    ap.add_argument("--baseline", default="results/clearstem_dilation_baseline.csv",
                    help="Path to clearstem_dilation_baseline.csv")
    ap.add_argument("--out-dir", default="results", help="Output directory for charts and reports")
    args = ap.parse_args()

    if args.baseline_only:
        run_baseline_only(args.baseline, args.out_dir)
    elif args.macos_dir:
        run_macos_analysis(args.macos_dir, args.baseline, args.out_dir)
    else:
        ap.error("Specify either --baseline-only or --macos-dir <dir>")


if __name__ == "__main__":
    main()
