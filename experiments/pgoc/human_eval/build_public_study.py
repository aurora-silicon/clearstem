#!/usr/bin/env python3
"""Build self-contained, neutral Public 3-Way Blind Typography Study HTML.

Reads experiments/pgoc/human_eval/cells_manifest.json and embeds all 51
deduplicated lossless PNGs (17 cells x 3 frozen modes: Stock, Unified Auto,
AutoNeedV2) into a single frictionless, cross-platform HTML study that:
  - Uses a short, strictly neutral introduction (zero mention of Clearstem
    or smoothing prior to unblinding).
  - Lets participants filter by Language (Latin / Japanese / Chinese / CJK / All),
    Font Size / Display Scale (Auto-match screen / All / 1x / 2x / 3x), and
    Theme (Both / Light / Dark), plus optional anonymous reader background.
  - Generates balanced 3-way randomized trials across Stock vs Auto, Stock vs V2,
    and Auto vs V2 using crypto.getRandomValues().
  - Renders specimens at crisp native 1:1 physical pixels across macOS, Linux,
    and Windows (including dynamic 2x Retina DPR changes) and flags fractional
    display scaling cleanly without failing.
  - Submits anonymized session payloads automatically via POST /api/submit
    with offline localStorage retry queue + backup JSON/Markdown download.

Writes:
  - experiments/pgoc/human_eval/public_blind_study.html
  - experiments/pgoc/webgpu_demo/public_blind_study.html
"""

from __future__ import annotations

import base64
import json
import pathlib

ROOT = pathlib.Path(__file__).resolve().parent
MANIFEST_PATH = ROOT / "cells_manifest.json"
OUT_MAIN = ROOT / "public_blind_study.html"
OUT_DEMO = ROOT.parent / "webgpu_demo" / "public_blind_study.html"


def encode_png(path: pathlib.Path) -> str:
    raw = path.read_bytes()
    return "data:image/png;base64," + base64.b64encode(raw).decode("ascii")


def main() -> None:
    cells = json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))
    embedded = []
    for c in cells:
        embedded.append(
            {
                "id": c["id"],
                "label": c["label"],
                "language": c["language"],
                "typeface": c["typeface"],
                "font_name": c["font_name"],
                "scale": c["scale"],
                "ppem": c["ppem"],
                "theme": c["theme"],
                "w": c["w"],
                "h": c["h"],
                "imgs": {
                    "stock": encode_png(ROOT / c["stock"]),
                    "auto": encode_png(ROOT / c["auto"]),
                    "v2": encode_png(ROOT / c["v2"]),
                },
            }
        )

    data_json = json.dumps(embedded, separators=(",", ":"), ensure_ascii=False)

    html = f"""<!doctype html>
<html lang="en" data-theme="light">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover" />
<meta name="theme-color" content="#ffffff" media="(prefers-color-scheme: light)" />
<meta name="theme-color" content="#0a0a0a" media="(prefers-color-scheme: dark)" />
<title>Typography Rendering Study</title>
<style>
  :root {{
    --bg: #ffffff;
    --bg-subtle: #fafafa;
    --bg-elev: #ffffff;
    --fg: #111111;
    --fg-muted: #52525b;
    --fg-soft: #71717a;
    --border: #e4e4e7;
    --border-strong: #d4d4d8;
    --accent: #111111;
    --accent-fg: #ffffff;
    --pill-bg: #f4f4f5;
    --pill-active-bg: #111111;
    --pill-active-fg: #ffffff;
    --ok-bg: #ecfdf5;
    --ok-fg: #065f46;
    --ok-border: #a7f3d0;
    --warn-bg: #fffbeb;
    --warn-fg: #92400e;
    --warn-border: #fde68a;
    --radius: 8px;
    --font-sans: -apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, "Hiragino Sans", "Noto Sans CJK JP", "Noto Sans CJK SC", sans-serif;
    --font-mono: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
  }}
  html[data-theme="dark"] {{
    --bg: #0a0a0a;
    --bg-subtle: #111111;
    --bg-elev: #141414;
    --fg: #ededed;
    --fg-muted: #a1a1aa;
    --fg-soft: #71717a;
    --border: #262626;
    --border-strong: #3f3f46;
    --accent: #ffffff;
    --accent-fg: #0a0a0a;
    --pill-bg: #18181b;
    --pill-active-bg: #ffffff;
    --pill-active-fg: #0a0a0a;
    --ok-bg: #052e16;
    --ok-fg: #86efac;
    --ok-border: #166534;
    --warn-bg: #291d05;
    --warn-fg: #fcd34d;
    --warn-border: #78350f;
  }}
  * {{ box-sizing: border-box; -webkit-tap-highlight-color: transparent; }}
  html, body {{
    margin: 0;
    padding: 0;
    background: var(--bg);
    color: var(--fg);
    font-family: var(--font-sans);
    font-size: 14px;
    line-height: 1.5;
    -webkit-font-smoothing: antialiased;
    -webkit-text-size-adjust: 100%;
    overflow-x: hidden;
  }}
  .page {{
    max-width: 1080px;
    margin: 0 auto;
    padding: max(18px, env(safe-area-inset-top)) max(20px, env(safe-area-inset-right)) max(40px, env(safe-area-inset-bottom)) max(20px, env(safe-area-inset-left));
  }}
  .topbar {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding-bottom: 16px;
    margin-bottom: 20px;
    border-bottom: 1px solid var(--border);
  }}
  .title-wrap {{
    display: flex;
    align-items: baseline;
    gap: 10px;
    flex-wrap: wrap;
  }}
  .title-wrap h1 {{
    margin: 0;
    font-size: 16px;
    font-weight: 600;
    letter-spacing: -0.015em;
  }}
  .meta-badge {{
    font-family: var(--font-mono);
    font-size: 11px;
    color: var(--fg-muted);
    background: var(--pill-bg);
    border: 1px solid var(--border);
    padding: 2px 8px;
    border-radius: 999px;
  }}
  .top-actions {{
    display: flex;
    align-items: center;
    gap: 8px;
  }}
  button {{
    font-family: inherit;
    font-size: 13px;
    cursor: pointer;
    border-radius: 6px;
    transition: background 120ms ease, border-color 120ms ease, color 120ms ease, opacity 120ms ease;
  }}
  .btn-outline {{
    background: transparent;
    color: var(--fg);
    border: 1px solid var(--border-strong);
    padding: 6px 12px;
    font-weight: 500;
    white-space: nowrap;
    flex-shrink: 0;
  }}
  .btn-outline:hover {{ background: var(--pill-bg); }}
  .btn-solid {{
    background: var(--accent);
    color: var(--accent-fg);
    border: 1px solid var(--accent);
    padding: 8px 16px;
    font-weight: 500;
  }}
  .btn-solid:hover {{ opacity: 0.88; }}
  .btn-solid:disabled {{ opacity: 0.4; cursor: not-allowed; }}
  .card {{
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 20px;
  }}
  .intro-lead {{
    margin: 0 0 10px;
    font-size: 15px;
    color: var(--fg);
    max-width: 720px;
  }}
  .intro-sub {{
    margin: 0 0 18px;
    font-size: 13px;
    color: var(--fg-muted);
    max-width: 720px;
  }}
  .notice {{
    font-size: 12px;
    padding: 9px 12px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--fg-muted);
    margin-bottom: 16px;
  }}
  .notice.warn {{
    background: var(--warn-bg);
    color: var(--warn-fg);
    border-color: var(--warn-border);
  }}
  .notice.ok {{
    background: var(--ok-bg);
    color: var(--ok-fg);
    border-color: var(--ok-border);
  }}
  .pref-grid {{
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
    gap: 16px;
    margin: 16px 0 18px;
    padding-top: 16px;
    border-top: 1px solid var(--border);
  }}
  .pref-group h2 {{
    margin: 0 0 8px;
    font-size: 12px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--fg-muted);
  }}
  .chip-row {{
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }}
  .chip {{
    background: var(--pill-bg);
    color: var(--fg);
    border: 1px solid var(--border);
    padding: 6px 11px;
    min-height: 34px;
    font-size: 12.5px;
    border-radius: 6px;
    white-space: nowrap;
    flex-shrink: 0;
  }}
  .chip:hover {{ border-color: var(--border-strong); }}
  .chip.active {{
    background: var(--pill-active-bg);
    color: var(--pill-active-fg);
    border-color: var(--pill-active-bg);
  }}
  .optional-box {{
    margin-top: 14px;
    padding-top: 14px;
    border-top: 1px solid var(--border);
  }}
  .optional-box summary {{
    cursor: pointer;
    font-size: 12px;
    font-weight: 500;
    color: var(--fg-muted);
    user-select: none;
  }}
  .start-row {{
    margin-top: 20px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
    padding-top: 16px;
    border-top: 1px solid var(--border);
  }}
  .start-summary {{
    font-family: var(--font-mono);
    font-size: 12px;
    color: var(--fg-muted);
  }}
  .hidden {{ display: none !important; }}

  /* Trial stage */
  .progress-head {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 10px;
    flex-wrap: wrap;
  }}
  .progress-bar-track {{
    width: 100%;
    height: 3px;
    background: var(--border);
    border-radius: 99px;
    overflow: hidden;
    margin-bottom: 18px;
  }}
  .progress-bar-fill {{
    height: 100%;
    background: var(--fg);
    width: 0%;
    transition: width 160ms ease;
  }}
  .pair-grid {{
    display: grid;
    grid-template-columns: 1fr;
    gap: 16px;
  }}
  .specimen-card {{
    border: 1px solid var(--border);
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--bg-subtle);
  }}
  .specimen-head {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
    font-size: 12px;
    font-weight: 600;
    color: var(--fg-muted);
  }}
  .specimen-surface {{
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
    overflow-x: auto;
    -webkit-overflow-scrolling: touch;
    min-height: 86px;
  }}
  .specimen-surface.is-wide {{
    justify-content: flex-start;
  }}
  .specimen-surface.light {{ background: #ffffff; }}
  .specimen-surface.dark {{ background: #0a0a0a; }}
  .specimen-img {{
    display: block;
    max-width: none;
    image-rendering: -webkit-optimize-contrast;
    image-rendering: crisp-edges;
    image-rendering: pixelated;
    user-select: none;
    -webkit-user-drag: none;
  }}
  .note-strip {{
    margin-top: 16px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-subtle);
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }}
  .note-label {{
    font-size: 12px;
    color: var(--fg-muted);
    margin-right: 4px;
  }}
  .decision-wrap {{
    margin-top: 16px;
  }}
  .decision-bar {{
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    gap: 10px;
    align-items: stretch;
  }}
  .pick-btn {{
    padding: 12px 16px;
    min-height: 46px;
    font-size: 14px;
    font-weight: 600;
    border-radius: var(--radius);
    border: 1px solid var(--border-strong);
    background: var(--bg-elev);
    color: var(--fg);
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    touch-action: manipulation;
  }}
  .pick-btn:active {{
    transform: scale(0.985);
  }}
  .pick-btn:hover {{
    border-color: var(--fg);
    background: var(--pill-bg);
  }}
  .pick-btn.primary {{
    background: var(--accent);
    color: var(--accent-fg);
    border-color: var(--accent);
  }}
  .pick-btn.primary:hover {{ opacity: 0.9; }}
  .kbd {{
    font-family: var(--font-mono);
    font-size: 11px;
    padding: 1px 5px;
    border-radius: 4px;
    border: 1px solid currentColor;
    opacity: 0.65;
  }}
  .trial-footer {{
    margin-top: 14px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 10px;
    font-size: 12px;
    color: var(--fg-soft);
  }}

  /* Results */
  .stats-grid {{
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: 12px;
    margin: 16px 0;
  }}
  .stat-tile {{
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 12px 14px;
    background: var(--bg-subtle);
  }}
  .stat-tile .stat-k {{
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--fg-muted);
  }}
  .stat-tile .stat-v {{
    font-family: var(--font-mono);
    font-size: 20px;
    font-weight: 600;
    margin-top: 4px;
  }}
  .stat-tile .stat-s {{
    font-size: 11px;
    color: var(--fg-soft);
    margin-top: 2px;
  }}
  table {{
    width: 100%;
    border-collapse: collapse;
    font-size: 12px;
    margin-top: 12px;
  }}
  th, td {{
    text-align: left;
    padding: 8px 10px;
    border-bottom: 1px solid var(--border);
  }}
  th {{
    font-weight: 600;
    color: var(--fg-muted);
    background: var(--bg-subtle);
  }}
  .table-scroll {{
    width: 100%;
    overflow-x: auto;
    -webkit-overflow-scrolling: touch;
  }}
  .actions-row {{
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 16px;
  }}
  @media (hover: none) and (pointer: coarse) {{
    .kbd, .desktop-only {{ display: none !important; }}
  }}
  @media (max-width: 680px) {{
    .page {{
      padding: max(8px, env(safe-area-inset-top)) max(8px, env(safe-area-inset-right)) max(18px, env(safe-area-inset-bottom)) max(8px, env(safe-area-inset-left));
    }}
    .topbar {{
      padding-bottom: 10px;
      margin-bottom: 10px;
    }}
    .title-wrap {{
      gap: 6px;
    }}
    .title-wrap h1 {{
      font-size: 15px;
    }}
    .card {{
      padding: 13px;
    }}
    .intro-lead {{
      font-size: 14px;
      margin-bottom: 6px;
      line-height: 1.4;
    }}
    .intro-sub {{
      font-size: 12.5px;
      margin-bottom: 10px;
      line-height: 1.4;
    }}
    .pref-grid {{
      grid-template-columns: 1fr;
      gap: 10px;
      margin: 10px 0 10px;
      padding-top: 10px;
    }}
    .pref-group h2 {{
      margin-bottom: 5px;
      font-size: 11px;
    }}
    .chip {{
      min-height: 32px;
      padding: 4px 10px;
      font-size: 12.5px;
    }}
    .optional-box {{
      margin-top: 10px;
      padding-top: 10px;
    }}
    .start-row {{
      margin-top: 12px;
      padding-top: 12px;
      flex-direction: column;
      align-items: stretch;
      gap: 8px;
    }}
    .start-row .btn-solid {{
      width: 100%;
      min-height: 44px;
      font-size: 15px;
    }}
    .progress-head {{
      margin-bottom: 8px;
    }}
    .progress-bar-track {{
      margin-bottom: 12px;
    }}
    .pair-grid {{
      gap: 8px;
    }}
    .specimen-head {{
      padding: 5px 10px;
      font-size: 11.5px;
    }}
    .specimen-surface {{
      padding: 6px 4px;
      min-height: 0;
    }}
    .note-strip {{
      margin-top: 8px;
      padding: 7px 8px;
      flex-wrap: nowrap;
      overflow-x: auto;
      -webkit-overflow-scrolling: touch;
      scrollbar-width: none;
    }}
    .note-strip::-webkit-scrollbar {{ display: none; }}
    .note-label {{
      flex-shrink: 0;
      font-size: 11.5px;
    }}
    .decision-wrap {{
      position: sticky;
      bottom: 0;
      z-index: 20;
      margin: 10px -8px 0;
      padding: 9px 8px max(10px, env(safe-area-inset-bottom));
      background: color-mix(in srgb, var(--bg) 88%, transparent);
      backdrop-filter: blur(12px);
      -webkit-backdrop-filter: blur(12px);
      border-top: 1px solid var(--border);
    }}
    .decision-bar {{
      grid-template-columns: 1fr auto 1fr;
      gap: 8px;
    }}
    .pick-btn {{
      padding: 12px 10px;
      min-height: 48px;
      font-size: 13.5px;
    }}
    .trial-footer {{
      display: none;
    }}
    .stats-grid {{
      grid-template-columns: repeat(2, 1fr);
      gap: 8px;
    }}
    .actions-row {{
      flex-direction: column;
    }}
    .actions-row button {{
      width: 100%;
      min-height: 42px;
    }}
  }}
</style>
</head>
<body>
<div class="page">
  <header class="topbar">
    <div class="title-wrap">
      <h1>Typography Rendering Study</h1>
      <span class="meta-badge" id="display-badge">Detecting display…</span>
    </div>
    <div class="top-actions">
      <button class="btn-outline" id="btn-theme" title="Switch page theme">Dark UI</button>
    </div>
  </header>

  <div id="fractional-banner" class="notice warn hidden"></div>

  <!-- =================================================================== -->
  <!-- VIEW 1: NEUTRAL INTRODUCTION & PREFERENCES                          -->
  <!-- =================================================================== -->
  <section id="view-intro" class="card">
    <p class="intro-lead">
      Compare two renderings of the same text and select the sample that looks more natural,
      well-proportioned, and comfortable to read.
    </p>
    <p class="intro-sub">
      Differences can be subtle. Take a moment to look at letter shapes, interior spaces, and overall
      evenness—and if both look indistinguishable on your display, choose <strong>No preference</strong>.
      No account or cookies are used; anonymized choices submit automatically when you finish.
    </p>

    <div class="pref-grid">
      <div class="pref-group">
        <h2>Language / Script</h2>
        <div class="chip-row" data-pref="language">
          <button class="chip active" data-val="all">All Languages</button>
          <button class="chip" data-val="Latin">English / Latin</button>
          <button class="chip" data-val="Japanese">日本語 (Japanese)</button>
          <button class="chip" data-val="Chinese">中文 (Chinese)</button>
          <button class="chip" data-val="CJK">All CJK (日本語 + 中文)</button>
        </div>
      </div>

      <div class="pref-group">
        <h2>Font Size / Scale</h2>
        <div class="chip-row" data-pref="scale">
          <button class="chip active" data-val="auto">Match my display</button>
          <button class="chip" data-val="3x_mobile">3× Mobile (36–48px)</button>
          <button class="chip" data-val="2x">2× Retina (24px)</button>
          <button class="chip" data-val="1x">1× Standard (14px)</button>
          <button class="chip" data-val="all">All sizes</button>
        </div>
      </div>

      <div class="pref-group">
        <h2>Specimen Theme</h2>
        <div class="chip-row" data-pref="theme">
          <button class="chip active" data-val="both">Light &amp; Dark</button>
          <button class="chip" data-val="light">Light only</button>
          <button class="chip" data-val="dark">Dark only</button>
        </div>
      </div>
    </div>

    <details class="optional-box">
      <summary>Optional anonymous background (helps group feedback by native language &amp; design experience)</summary>
      <div class="pref-grid" style="margin-top:12px; padding-top:12px;">
        <div class="pref-group">
          <h2>Primary reading language(s)</h2>
          <div class="chip-row" id="profile-langs">
            <button class="chip" data-lang="English">English</button>
            <button class="chip" data-lang="Japanese">日本語</button>
            <button class="chip" data-lang="Chinese_SC">简体中文</button>
            <button class="chip" data-lang="Chinese_TC">繁體中文</button>
            <button class="chip" data-lang="Other">Other</button>
          </div>
        </div>
        <div class="pref-group">
          <h2>Perspective</h2>
          <div class="chip-row" id="profile-role">
            <button class="chip active" data-role="unspecified">Prefer not to say</button>
            <button class="chip" data-role="general_reader">General reader</button>
            <button class="chip" data-role="type_designer">Typeface designer / typographer</button>
            <button class="chip" data-role="designer_dev">Designer / developer</button>
          </div>
        </div>
      </div>
    </details>

    <div class="start-row">
      <span class="start-summary" id="session-preview">Balanced 3-way session · 15 trials (~90 sec)</span>
      <button class="btn-solid" id="btn-start">Start Evaluation</button>
    </div>
  </section>

  <!-- =================================================================== -->
  <!-- VIEW 2: BLIND PAIRWISE TRIAL                                        -->
  <!-- =================================================================== -->
  <section id="view-trial" class="hidden">
    <div class="progress-head">
      <div>
        <strong id="trial-counter">Trial 1 of 15</strong>
        <span class="meta-badge" id="trial-meta" style="margin-left:8px;">—</span>
      </div>
      <div class="top-actions">
        <button class="btn-outline" id="btn-zoom-toggle" title="Toggle crisp 2× pixel zoom">2× Loupe</button>
        <button class="btn-outline" id="btn-finish-early" title="Submit completed trials now">Finish</button>
      </div>
    </div>
    <div class="progress-bar-track"><div class="progress-bar-fill" id="progress-fill"></div></div>

    <div class="pair-grid">
      <div class="specimen-card">
        <div class="specimen-head">
          <span>Sample A</span>
          <span class="meta-badge" id="scale-note-a">1:1 px</span>
        </div>
        <div class="specimen-surface" id="surface-a">
          <img id="img-a" class="specimen-img" alt="Sample A text rendering" />
        </div>
      </div>

      <div class="specimen-card">
        <div class="specimen-head">
          <span>Sample B</span>
          <span class="meta-badge" id="scale-note-b">1:1 px</span>
        </div>
        <div class="specimen-surface" id="surface-b">
          <img id="img-b" class="specimen-img" alt="Sample B text rendering" />
        </div>
      </div>
    </div>

    <div class="note-strip" role="group" aria-label="Optional visual note">
      <span class="note-label">Note:</span>
      <button class="chip note-chip" data-note="natural_weight">Natural weight</button>
      <button class="chip note-chip" data-note="cleaner_counters">Cleaner counters</button>
      <button class="chip note-chip" data-note="balanced_strokes">Even strokes</button>
      <button class="chip note-chip" data-note="easier_to_read">Easier to read</button>
      <button class="chip note-chip" data-note="legibility_diverged">Looked better, other sharper</button>
    </div>

    <div class="decision-wrap">
      <div class="decision-bar">
        <button class="pick-btn primary" id="pick-a">Prefer A <span class="kbd">A</span></button>
        <button class="pick-btn" id="pick-tie">Tie <span class="kbd">T</span></button>
        <button class="pick-btn primary" id="pick-b">Prefer B <span class="kbd">B</span></button>
      </div>
    </div>

    <div class="trial-footer desktop-only">
      <span>Keyboard shortcuts: <strong>A</strong> / <strong>1</strong> for Sample A · <strong>B</strong> / <strong>2</strong> for Sample B · <strong>T</strong> / <strong>0</strong> for Tie</span>
      <span>Order and A/B sides are cryptographically randomized.</span>
    </div>
  </section>

  <!-- =================================================================== -->
  <!-- VIEW 3: COMPLETION, AUTO-SUBMISSION & UNBLINDED BREAKDOWN           -->
  <!-- =================================================================== -->
  <section id="view-results" class="card hidden">
    <h2 style="margin:0 0 8px; font-size:17px;">Thank you — Session Complete</h2>
    <div id="submit-status" class="notice">Submitting anonymized results…</div>

    <div class="stats-grid" id="summary-tiles"></div>

    <h3 style="margin:18px 0 6px; font-size:13px; color:var(--fg-muted); text-transform:uppercase; letter-spacing:0.04em;">
      Head-to-Head Breakdown (Unblinded)
    </h3>
    <div class="table-scroll">
    <table>
      <thead>
        <tr>
          <th>Pairwise Comparison</th>
          <th>First Won</th>
          <th>Second Won</th>
          <th>No Preference</th>
        </tr>
      </thead>
      <tbody id="h2h-tbody"></tbody>
    </table>
    </div>

    <details style="margin-top:16px;">
      <summary style="cursor:pointer; font-size:12px; color:var(--fg-muted);">Show per-trial unblinded log</summary>
      <div class="table-scroll">
      <table>
        <thead>
          <tr>
            <th>#</th>
            <th>Specimen</th>
            <th>Sample A</th>
            <th>Sample B</th>
            <th>Choice</th>
            <th>Note</th>
          </tr>
        </thead>
        <tbody id="trials-tbody"></tbody>
      </table>
      </div>
    </details>

    <div class="actions-row">
      <button class="btn-solid" id="btn-more-trials">Evaluate More Samples</button>
      <button class="btn-outline" id="btn-restart">Change Filters / New Session</button>
      <button class="btn-outline" id="btn-download-json">Download JSON Backup</button>
      <button class="btn-outline" id="btn-copy-md">Copy Summary</button>
    </div>
  </section>
</div>

<script>
const CELLS = {data_json};

const ARM_LABELS = {{
  stock: 'Stock (Unmodified)',
  auto: 'Unified Auto',
  v2: 'AutoNeedV2',
  tie: 'No preference',
}};

const NOTE_LABELS = {{
  '': '—',
  natural_weight: 'More natural weight',
  cleaner_counters: 'Cleaner counters',
  balanced_strokes: 'More even strokes',
  easier_to_read: 'Easier to read',
  legibility_diverged: 'Beauty vs sharpness diverged',
}};

const QUEUE_KEY = 'clearstem_public_eval_queue_v1';
const API_ENDPOINT = '/api/submit';

const state = {{
  prefs: {{ language: 'all', scale: 'auto', theme: 'both' }},
  profile: {{ primary_languages: [], role: 'unspecified' }},
  sessionId: '',
  trials: [],
  idx: 0,
  answers: [],
  selectedNote: '',
  loupe2x: false,
  loupeUsedThisTrial: false,
  trialStartMs: 0,
  lastPayload: null,
  seenPairKeys: new Set(),
}};

const $ = (id) => document.getElementById(id);

function randUint32() {{
  const buf = new Uint32Array(1);
  crypto.getRandomValues(buf);
  return buf[0];
}}

function randBit() {{
  return (randUint32() & 1) === 1;
}}

function shuffle(arr) {{
  const out = arr.slice();
  for (let i = out.length - 1; i > 0; i--) {{
    const j = randUint32() % (i + 1);
    [out[i], out[j]] = [out[j], out[i]];
  }}
  return out;
}}

function makeSessionId() {{
  if (crypto.randomUUID) return crypto.randomUUID();
  return 's-' + Date.now().toString(36) + '-' + randUint32().toString(36) + randUint32().toString(36);
}}

function detectOS() {{
  const ua = (navigator.userAgent || '').toLowerCase();
  const plat = (navigator.platform || '').toLowerCase();
  if (/iphone|ipad|ipod/.test(ua)) return 'ios';
  if (/android/.test(ua)) return 'android';
  if (/mac/.test(plat) || /mac os x/.test(ua)) return 'macos';
  if (/win/.test(plat) || /windows/.test(ua)) return 'windows';
  if (/linux|x11/.test(plat) || /linux/.test(ua)) return 'linux';
  return 'other';
}}

function detectBrowser() {{
  const ua = navigator.userAgent || '';
  if (/Edg\\//.test(ua)) return 'edge';
  if (/Firefox\\//.test(ua)) return 'firefox';
  if (/Chrome\\//.test(ua) || /Chromium\\//.test(ua)) return 'chrome';
  if (/Safari\\//.test(ua)) return 'safari';
  return 'other';
}}

function getDisplayInfo() {{
  const dpr = Number(window.devicePixelRatio || 1);
  const isInt = Math.abs(dpr - Math.round(dpr)) < 0.01;
  const os = detectOS();
  const vw = Math.round(window.innerWidth || 0);
  const sw = Math.round((window.screen && window.screen.width) || 0);
  const isMobile3x =
    dpr >= 2.6 && (os === 'ios' || os === 'android' || Math.min(vw || 9999, sw || 9999) <= 540);
  return {{
    os_family: os,
    browser_family: detectBrowser(),
    dpr: Math.round(dpr * 1000) / 1000,
    is_integer_dpr: isInt,
    is_mobile_3x: isMobile3x,
    viewport_w: vw,
    viewport_h: Math.round(window.innerHeight || 0),
    screen_w: sw,
    screen_h: Math.round((window.screen && window.screen.height) || 0),
    display_mode: isMobile3x
      ? '3x_mobile'
      : isInt
      ? `${{Math.round(dpr)}}x_integer`
      : `${{dpr.toFixed(2)}}x_fractional`,
  }};
}}

function classifyTrialInspection(cell, info) {{
  if (info.is_mobile_3x) {{
    if (cell.scale === '3x_mobile' || cell.scale === '3x') return 'native_3x_mobile';
    return 'mobile_lowres_inspection';
  }}
  if (info.dpr >= 2.6) {{
    if (cell.scale === '3x' || cell.scale === '3x_mobile') return 'native_3x_desktop';
    return 'cross_scale_inspection';
  }}
  if (info.dpr >= 1.65) {{
    if (cell.scale === '2x') return 'native_2x_desktop';
    return 'cross_scale_inspection';
  }}
  if (cell.scale === '1x') return 'native_1x_desktop';
  return 'cross_scale_inspection';
}}

function updateDisplayBanner() {{
  const info = getDisplayInfo();
  const osLabel = {{ macos: 'macOS', windows: 'Windows', linux: 'Linux', ios: 'iOS', android: 'Android', other: 'Desktop' }}[info.os_family];
  $('display-badge').textContent = `${{osLabel}} · ${{info.dpr}}× DPR`;

  const banner = $('fractional-banner');
  if (!info.is_integer_dpr) {{
    banner.textContent =
      `Display scaling ${{info.dpr}}× detected. Specimens are sized for crisp bitmap presentation, ` +
      `though fractional OS/browser scaling may gently resample pixels. Your display DPR is recorded ` +
      `anonymously so results can be analyzed accurately alongside integer 1×/2×/3× displays.`;
    banner.classList.remove('hidden');
  }} else {{
    banner.classList.add('hidden');
  }}
  applyCurrentSpecimenSizing();
  updateSessionPreview();
}}

function resolveAutoScale(info) {{
  if (info.is_mobile_3x) return '3x_mobile';
  if (info.dpr >= 2.6) return '3x_mobile';
  if (info.dpr >= 1.65) return '2x';
  return '1x';
}}

function getFilteredCells() {{
  const info = getDisplayInfo();
  const autoScale = resolveAutoScale(info);
  const lang = state.prefs.language;
  const scale = state.prefs.scale;
  const theme = state.prefs.theme;

  let list = CELLS.filter((c) => {{
    if (lang === 'CJK' && c.language !== 'Japanese' && c.language !== 'Chinese') return false;
    if (lang !== 'all' && lang !== 'CJK' && c.language !== lang) return false;
    if (theme !== 'both' && c.theme !== theme) return false;
    if (scale === 'auto') {{
      return c.scale === autoScale;
    }}
    if (scale === '3x_mobile') {{
      return c.scale === '3x_mobile' || c.scale === '3x';
    }}
    if (scale !== 'all' && c.scale !== scale) return false;
    return true;
  }});

  // Graceful fallback if strict filter combo yields 0 cells
  if (list.length === 0) {{
    list = CELLS.filter((c) => {{
      if (lang === 'CJK' && c.language !== 'Japanese' && c.language !== 'Chinese') return false;
      if (lang !== 'all' && lang !== 'CJK' && c.language !== lang) return false;
      if (theme !== 'both' && c.theme !== theme) return false;
      return true;
    }});
  }}
  if (list.length === 0) list = CELLS.slice();
  return list;
}}

function buildBalancedTrials(maxTrials = 15, excludeSeen = false) {{
  const cells = getFilteredCells();
  const pairDefs = [
    ['stock_vs_auto', 'stock', 'auto'],
    ['stock_vs_v2', 'stock', 'v2'],
    ['auto_vs_v2', 'auto', 'v2'],
  ];

  const buckets = {{ stock_vs_auto: [], stock_vs_v2: [], auto_vs_v2: [] }};
  for (const c of cells) {{
    for (const [ptype, a1, a2] of pairDefs) {{
      const pkey = `${{c.id}}::${{ptype}}`;
      if (excludeSeen && state.seenPairKeys.has(pkey)) continue;
      const swap = randBit();
      buckets[ptype].push({{
        cell: c,
        pair_type: ptype,
        pkey,
        left_arm: swap ? a2 : a1,
        right_arm: swap ? a1 : a2,
      }});
    }}
  }}

  for (const k of Object.keys(buckets)) buckets[k] = shuffle(buckets[k]);

  // Round-robin pick equally across the 3 pair types so every session is strictly balanced
  const target = Math.min(
    maxTrials,
    buckets.stock_vs_auto.length + buckets.stock_vs_v2.length + buckets.auto_vs_v2.length
  );
  const picked = [];
  const keys = ['stock_vs_auto', 'stock_vs_v2', 'auto_vs_v2'];
  let safety = 0;
  while (picked.length < target && safety < 200) {{
    let added = false;
    for (const k of keys) {{
      if (picked.length < target && buckets[k].length > 0) {{
        picked.push(buckets[k].pop());
        added = true;
      }}
    }}
    if (!added) break;
    safety++;
  }}
  return shuffle(picked);
}}

function updateSessionPreview() {{
  const cells = getFilteredCells();
  const totalAvail = cells.length * 3;
  const planned = Math.min(15, totalAvail);
  const info = getDisplayInfo();
  const autoScale = resolveAutoScale(info);
  const isLowResMobile = info.is_mobile_3x && (state.prefs.scale === '1x' || state.prefs.scale === '2x');
  const scaleDesc =
    state.prefs.scale === 'auto'
      ? (autoScale === '3x_mobile'
          ? 'native 3× mobile (36–48px / 12–16pt)'
          : `matched to ${{autoScale}} for your ${{info.dpr}}× screen`)
      : state.prefs.scale === '3x_mobile'
      ? 'native 3× mobile (36–48px)'
      : state.prefs.scale === 'all'
      ? 'all scales'
      : isLowResMobile
      ? `${{state.prefs.scale}} inspection (classified separately)`
      : state.prefs.scale;
  $('session-preview').textContent =
    `${{planned}} balanced trials · ${{scaleDesc}} · ~${{Math.max(30, planned * 6)}}s`;
}}

function computeDisplaySize(cell) {{
  const info = getDisplayInfo();
  const dpr = info.dpr;
  const isInt = info.is_integer_dpr;
  const mult = state.loupe2x ? 2 : 1;

  // Exact integer-device-pixel mapping (zero upscaling blur):
  // - 3x_mobile / 3x / 2x native stimuli on HiDPI (dpr >= 1.5): cell.w / dpr CSS px => exact 1:1 physical pixels!
  //   For 3x_mobile (36-48 ppem @ 1020px) on a 3x iPhone, 1020/3 = 340 CSS px & 12-16 logical pt!
  // - 1x stimuli on 3x phone screens (explicit low-res inspection): 2/3 CSS px per bitmap px => exact 2x2 OLED pixels.
  // - 1x stimuli on 2x screens: cell.w CSS px => exact 2x2 physical pixels.
  // - On 1x screens: cell.w CSS px => exact 1:1 physical pixels.
  let cssW = cell.w;
  let cssH = cell.h;
  let note = `1:1 px (${{cell.ppem}}px)`;

  if ((cell.scale === '3x_mobile' || cell.scale === '3x' || cell.scale === '2x') && dpr >= 1.5) {{
    cssW = (cell.w / dpr) * mult;
    cssH = (cell.h / dpr) * mult;
    const pt = Math.round((cell.ppem / dpr) * 10) / 10;
    const cls = classifyTrialInspection(cell, info);
    if (mult === 2) {{
      note = `2× Loupe (${{cell.ppem}}px)`;
    }} else if (cls === 'mobile_lowres_inspection') {{
      note = `1:1 low-res (${{cell.ppem}}px / ${{pt}}pt · separate)`;
    }} else {{
      note = `1:1 native (${{cell.ppem}}px / ${{pt}}pt)`;
    }}
  }} else if (cell.scale === '1x' && isInt && Math.round(dpr) === 3) {{
    const devScale = 2 * mult;
    cssW = (cell.w * devScale) / 3;
    cssH = (cell.h * devScale) / 3;
    note = `${{devScale}}× px inspection (${{cell.ppem}}px · separate)`;
  }} else if (cell.scale === '1x' && isInt && dpr >= 2) {{
    cssW = cell.w * mult;
    cssH = cell.h * mult;
    note = `${{Math.round(dpr) * mult}}× crisp px (${{cell.ppem}}px)`;
  }} else {{
    cssW = cell.w * mult;
    cssH = cell.h * mult;
    note = mult === 2 ? `2× Loupe (${{cell.ppem}}px)` : `1:1 px (${{cell.ppem}}px)`;
  }}

  cssW = Math.round(cssW * 100) / 100;
  cssH = Math.round(cssH * 100) / 100;
  return {{ cssW, cssH, note }};
}}

function applyCurrentSpecimenSizing() {{
  if ($('view-trial').classList.contains('hidden')) return;
  const t = state.trials[state.idx];
  if (!t) return;
  const sz = computeDisplaySize(t.cell);
  const availW = Math.max(240, ($('surface-a').clientWidth || window.innerWidth) - 20);
  const isWide = sz.cssW > availW;
  for (const [imgId, surfId] of [['img-a', 'surface-a'], ['img-b', 'surface-b']]) {{
    const el = $(imgId);
    el.style.width = sz.cssW + 'px';
    el.style.height = sz.cssH + 'px';
    $(surfId).classList.toggle('is-wide', isWide);
  }}
  const suffix = isWide ? ' · swipe ↔' : '';
  $('scale-note-a').textContent = sz.note + suffix;
  $('scale-note-b').textContent = sz.note + suffix;
  const zb = $('btn-zoom-toggle');
  if (zb) zb.textContent = state.loupe2x ? '1× Native' : '2× Loupe';
}}

function renderTrial() {{
  const t = state.trials[state.idx];
  if (!t) return;
  state.selectedNote = '';
  state.loupe2x = false;
  state.loupeUsedThisTrial = false;
  document.querySelectorAll('.note-chip').forEach((b) => b.classList.remove('active'));

  const info = getDisplayInfo();
  const pt = Math.round((t.cell.ppem / Math.max(1, info.dpr)) * 10) / 10;
  $('trial-counter').textContent = `Trial ${{state.idx + 1}} of ${{state.trials.length}}`;
  $('trial-meta').textContent = `${{t.cell.language}} · ${{t.cell.typeface}} · ${{t.cell.ppem}}px (${{pt}}pt) · ${{t.cell.theme}}`;
  $('progress-fill').style.width = `${{(state.idx / state.trials.length) * 100}}%`;

  const themeClass = t.cell.theme === 'dark' ? 'dark' : 'light';
  $('surface-a').className = 'specimen-surface ' + themeClass;
  $('surface-b').className = 'specimen-surface ' + themeClass;

  $('img-a').src = t.cell.imgs[t.left_arm];
  $('img-b').src = t.cell.imgs[t.right_arm];
  applyCurrentSpecimenSizing();
  state.trialStartMs = performance.now();
}}

function recordPick(side) {{
  const t = state.trials[state.idx];
  if (!t) return;
  const info = getDisplayInfo();
  const pickArm = side === 'A' ? t.left_arm : side === 'B' ? t.right_arm : 'tie';
  const elapsed = Math.round(performance.now() - state.trialStartMs);
  state.seenPairKeys.add(t.pkey);
  state.answers.push({{
    trial_idx: state.answers.length,
    cell_id: t.cell.id,
    cell_label: t.cell.label,
    language: t.cell.language,
    typeface: t.cell.typeface,
    scale: t.cell.scale,
    ppem: t.cell.ppem,
    logical_px: Math.round((t.cell.ppem / Math.max(1, info.dpr)) * 10) / 10,
    inspection_class: classifyTrialInspection(t.cell, info),
    used_loupe: Boolean(state.loupeUsedThisTrial),
    theme: t.cell.theme,
    pair_type: t.pair_type,
    left_arm: t.left_arm,
    right_arm: t.right_arm,
    pick_side: side,
    pick_arm: pickArm,
    note_tag: state.selectedNote,
    response_ms: elapsed,
  }});
  state.idx++;
  if (state.idx >= state.trials.length) {{
    finishSession(true);
  }} else {{
    renderTrial();
  }}
}}

function buildSubmissionPayload(completed) {{
  return {{
    schema_version: 'clearstem-public-eval-v1',
    session_id: state.sessionId,
    completed: Boolean(completed),
    planned_trials: state.trials.length,
    client: getDisplayInfo(),
    preferences: {{
      language_filter: state.prefs.language,
      scale_filter: state.prefs.scale,
      theme_filter: state.prefs.theme,
    }},
    profile: {{
      primary_languages: state.profile.primary_languages.slice(),
      role: state.profile.role,
    }},
    trials: state.answers.map((a) => ({{
      trial_idx: a.trial_idx,
      cell_id: a.cell_id,
      language: a.language,
      typeface: a.typeface,
      scale: a.scale,
      ppem: a.ppem,
      logical_px: a.logical_px,
      inspection_class: a.inspection_class,
      used_loupe: a.used_loupe,
      theme: a.theme,
      pair_type: a.pair_type,
      left_arm: a.left_arm,
      right_arm: a.right_arm,
      pick_side: a.pick_side,
      pick_arm: a.pick_arm,
      note_tag: a.note_tag,
      response_ms: a.response_ms,
    }})),
  }};
}}

function queueLocally(payload) {{
  try {{
    const prev = JSON.parse(localStorage.getItem(QUEUE_KEY) || '[]');
    const filtered = prev.filter((p) => p && p.session_id !== payload.session_id);
    filtered.push(payload);
    localStorage.setItem(QUEUE_KEY, JSON.stringify(filtered.slice(-20)));
  }} catch (_) {{}}
}}

async function flushQueuedSubmissions() {{
  if (location.protocol === 'file:') return;
  let queued = [];
  try {{
    queued = JSON.parse(localStorage.getItem(QUEUE_KEY) || '[]');
  }} catch (_) {{
    return;
  }}
  if (!Array.isArray(queued) || queued.length === 0) return;
  const remaining = [];
  for (const item of queued) {{
    try {{
      const res = await fetch(API_ENDPOINT, {{
        method: 'POST',
        headers: {{ 'content-type': 'application/json' }},
        body: JSON.stringify(item),
      }});
      const body = await res.json().catch(() => ({{}}));
      if (!res.ok || !body.stored) remaining.push(item);
    }} catch (_) {{
      remaining.push(item);
    }}
  }}
  try {{
    localStorage.setItem(QUEUE_KEY, JSON.stringify(remaining));
  }} catch (_) {{}}
}}

async function submitSessionAutomatically(payload) {{
  const statusEl = $('submit-status');
  if (location.protocol === 'file:') {{
    queueLocally(payload);
    statusEl.className = 'notice';
    statusEl.textContent =
      `Offline local file mode — session ${{payload.session_id.slice(0, 8)}} saved locally. Use "Download JSON Backup" if you want to share this session.`;
    return;
  }}
  try {{
    const res = await fetch(API_ENDPOINT, {{
      method: 'POST',
      headers: {{ 'content-type': 'application/json' }},
      body: JSON.stringify(payload),
    }});
    const data = await res.json().catch(() => ({{}}));
    if (res.ok && data.stored) {{
      statusEl.className = 'notice ok';
      statusEl.textContent =
        `Submitted anonymously (${{payload.trials.length}} trials · ID ${{payload.session_id.slice(0, 8)}}). No manual export needed.`;
    }} else if (res.ok && data.storage === 'kv_unbound') {{
      queueLocally(payload);
      statusEl.className = 'notice warn';
      statusEl.textContent =
        `Session ${{payload.session_id.slice(0, 8)}} saved locally in your browser (server KV storage is awaiting binding). You may also use Download JSON Backup.`;
    }} else {{
      queueLocally(payload);
      statusEl.className = 'notice warn';
      statusEl.textContent =
        `Could not reach collection endpoint (HTTP ${{res.status}}); session saved locally and will retry automatically.`;
    }}
  }} catch (_) {{
    queueLocally(payload);
    statusEl.className = 'notice warn';
    statusEl.textContent =
      `Network offline — session ${{payload.session_id.slice(0, 8)}} queued locally and will submit automatically next time you visit.`;
  }}
}}

function finishSession(completed) {{
  if (state.answers.length === 0) {{
    $('view-trial').classList.add('hidden');
    $('view-intro').classList.remove('hidden');
    return;
  }}
  $('view-trial').classList.add('hidden');
  $('view-results').classList.remove('hidden');

  const payload = buildSubmissionPayload(completed);
  state.lastPayload = payload;
  submitSessionAutomatically(payload);

  // Compute unblinded summary
  const wins = {{ stock: 0, auto: 0, v2: 0, tie: 0 }};
  const h2h = {{
    stock_vs_auto: {{ label: 'Unified Auto vs Stock', a: 'auto', b: 'stock', wa: 0, wb: 0, tie: 0 }},
    stock_vs_v2: {{ label: 'AutoNeedV2 vs Stock', a: 'v2', b: 'stock', wa: 0, wb: 0, tie: 0 }},
    auto_vs_v2: {{ label: 'AutoNeedV2 vs Unified Auto', a: 'v2', b: 'auto', wa: 0, wb: 0, tie: 0 }},
  }};

  for (const a of state.answers) {{
    wins[a.pick_arm] = (wins[a.pick_arm] || 0) + 1;
    const row = h2h[a.pair_type];
    if (row) {{
      if (a.pick_arm === row.a) row.wa++;
      else if (a.pick_arm === row.b) row.wb++;
      else row.tie++;
    }}
  }}

  const total = state.answers.length;
  $('summary-tiles').innerHTML = [
    ['Trials Completed', String(total), completed ? 'Full session' : 'Ended early'],
    ['Stock (Unmodified)', `${{wins.stock}}`, `${{((wins.stock / total) * 100).toFixed(0)}}% of picks`],
    ['Unified Auto', `${{wins.auto}}`, `${{((wins.auto / total) * 100).toFixed(0)}}% of picks`],
    ['AutoNeedV2', `${{wins.v2}}`, `${{((wins.v2 / total) * 100).toFixed(0)}}% of picks`],
    ['No Preference', `${{wins.tie}}`, `${{((wins.tie / total) * 100).toFixed(0)}}% ties`],
  ]
    .map(
      ([k, v, s]) =>
        `<div class="stat-tile"><div class="stat-k">${{k}}</div><div class="stat-v">${{v}}</div><div class="stat-s">${{s}}</div></div>`
    )
    .join('');

  $('h2h-tbody').innerHTML = Object.values(h2h)
    .map(
      (r) =>
        `<tr><td>${{r.label}}</td><td><strong>${{r.wa}}</strong> (${{ARM_LABELS[r.a]}})</td><td><strong>${{r.wb}}</strong> (${{ARM_LABELS[r.b]}})</td><td>${{r.tie}}</td></tr>`
    )
    .join('');

  $('trials-tbody').innerHTML = state.answers
    .map(
      (a, idx) =>
        `<tr><td>${{idx + 1}}</td><td>${{a.cell_label}}</td><td>${{ARM_LABELS[a.left_arm]}}</td><td>${{ARM_LABELS[a.right_arm]}}</td><td><strong>${{ARM_LABELS[a.pick_arm]}}</strong> (${{a.pick_side}})</td><td>${{NOTE_LABELS[a.note_tag] || '—'}}</td></tr>`
    )
    .join('');

  const remainingPairs = buildBalancedTrials(12, true);
  $('btn-more-trials').classList.toggle('hidden', remainingPairs.length === 0);
}}

function startSession(continueMore = false) {{
  const trials = buildBalancedTrials(continueMore ? 12 : 15, continueMore);
  if (trials.length === 0) return;
  if (!continueMore) {{
    state.sessionId = makeSessionId();
    state.answers = [];
    state.seenPairKeys.clear();
  }}
  state.trials = trials;
  state.idx = 0;
  $('view-intro').classList.add('hidden');
  $('view-results').classList.add('hidden');
  $('view-trial').classList.remove('hidden');
  renderTrial();
}}

function formatMarkdownSummary() {{
  if (!state.lastPayload) return '';
  const p = state.lastPayload;
  const lines = [
    `### Typography Rendering Study — Anonymized Session`,
    `- Session ID: \\`${{p.session_id}}\\``,
    `- Display: ${{p.client.os_family}} / ${{p.client.browser_family}} / ${{p.client.dpr}}x DPR (${{p.client.display_mode}})`,
    `- Filters: lang=${{p.preferences.language_filter}}, scale=${{p.preferences.scale_filter}}, theme=${{p.preferences.theme_filter}}`,
    `- Trials: ${{p.trials.length}} (completed=${{p.completed}})`,
    '',
    '| # | Specimen | Left | Right | Choice | Note |',
    '|---|---|---|---|---|---|',
  ];
  state.answers.forEach((a, i) => {{
    lines.push(
      `| ${{i + 1}} | ${{a.cell_label}} | ${{ARM_LABELS[a.left_arm]}} | ${{ARM_LABELS[a.right_arm]}} | ${{ARM_LABELS[a.pick_arm]}} | ${{NOTE_LABELS[a.note_tag] || '—'}} |`
    );
  }});
  return lines.join('\\n');
}}

// Bind UI events
document.querySelectorAll('[data-pref]').forEach((group) => {{
  const key = group.dataset.pref;
  group.querySelectorAll('.chip').forEach((btn) => {{
    btn.addEventListener('click', () => {{
      state.prefs[key] = btn.dataset.val;
      group.querySelectorAll('.chip').forEach((b) => b.classList.toggle('active', b === btn));
      updateSessionPreview();
    }});
  }});
}});

$('profile-langs').querySelectorAll('.chip').forEach((btn) => {{
  btn.addEventListener('click', () => {{
    btn.classList.toggle('active');
    const lang = btn.dataset.lang;
    const i = state.profile.primary_languages.indexOf(lang);
    if (i >= 0) state.profile.primary_languages.splice(i, 1);
    else state.profile.primary_languages.push(lang);
  }});
}});

$('profile-role').querySelectorAll('.chip').forEach((btn) => {{
  btn.addEventListener('click', () => {{
    state.profile.role = btn.dataset.role;
    $('profile-role').querySelectorAll('.chip').forEach((b) => b.classList.toggle('active', b === btn));
  }});
}});

document.querySelectorAll('.note-chip').forEach((btn) => {{
  btn.addEventListener('click', () => {{
    const n = btn.dataset.note;
    if (state.selectedNote === n) {{
      state.selectedNote = '';
      btn.classList.remove('active');
    }} else {{
      state.selectedNote = n;
      document.querySelectorAll('.note-chip').forEach((b) => b.classList.toggle('active', b === btn));
    }}
  }});
}});

$('btn-start').addEventListener('click', () => startSession(false));
$('btn-more-trials').addEventListener('click', () => startSession(true));
$('btn-restart').addEventListener('click', () => {{
  $('view-results').classList.add('hidden');
  $('view-intro').classList.remove('hidden');
  updateSessionPreview();
}});
$('btn-finish-early').addEventListener('click', () => finishSession(false));
$('btn-zoom-toggle').addEventListener('click', () => {{
  state.loupe2x = !state.loupe2x;
  if (state.loupe2x) state.loupeUsedThisTrial = true;
  applyCurrentSpecimenSizing();
}});

$('pick-a').addEventListener('click', () => recordPick('A'));
$('pick-b').addEventListener('click', () => recordPick('B'));
$('pick-tie').addEventListener('click', () => recordPick('tie'));

document.addEventListener('keydown', (e) => {{
  if ($('view-trial').classList.contains('hidden')) return;
  if (e.metaKey || e.ctrlKey || e.altKey) return;
  const k = e.key.toLowerCase();
  if (k === 'a' || k === '1') {{ e.preventDefault(); recordPick('A'); }}
  else if (k === 'b' || k === '2') {{ e.preventDefault(); recordPick('B'); }}
  else if (k === 't' || k === '0') {{ e.preventDefault(); recordPick('tie'); }}
}});

$('btn-download-json').addEventListener('click', () => {{
  if (!state.lastPayload) return;
  const blob = new Blob([JSON.stringify(state.lastPayload, null, 2)], {{ type: 'application/json' }});
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = `typography-study-${{state.lastPayload.session_id.slice(0, 8)}}.json`;
  a.click();
  URL.revokeObjectURL(a.href);
}});

$('btn-copy-md').addEventListener('click', async () => {{
  const md = formatMarkdownSummary();
  try {{
    await navigator.clipboard.writeText(md);
    $('btn-copy-md').textContent = 'Copied';
    setTimeout(() => {{ $('btn-copy-md').textContent = 'Copy Summary'; }}, 1500);
  }} catch (_) {{
    window.prompt('Copy summary:', md);
  }}
}});

// Shell Light / Dark toggle (syncs with OS preference initially)
function setTheme(theme) {{
  document.documentElement.dataset.theme = theme;
  $('btn-theme').textContent = theme === 'dark' ? 'Light UI' : 'Dark UI';
}}
const prefersDark = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches;
setTheme(prefersDark ? 'dark' : 'light');
$('btn-theme').addEventListener('click', () => {{
  setTheme(document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark');
}});

// Live DPR change detection (e.g., dragging window between 1x and 2x monitors)
function watchDpr() {{
  updateDisplayBanner();
  if (!window.matchMedia) return;
  const mq = window.matchMedia(`(resolution: ${{window.devicePixelRatio || 1}}dppx)`);
  const onChange = () => watchDpr();
  if (mq.addEventListener) mq.addEventListener('change', onChange, {{ once: true }});
  else if (mq.addListener) mq.addListener(onChange);
}}
window.addEventListener('resize', updateDisplayBanner);
watchDpr();
flushQueuedSubmissions();
</script>
</body>
</html>
"""

    OUT_MAIN.write_text(html, encoding="utf-8")
    OUT_DEMO.write_text(html, encoding="utf-8")
    print(f"Wrote {OUT_MAIN} ({OUT_MAIN.stat().st_size / 1024:.1f} KiB)")
    print(f"Wrote {OUT_DEMO} ({OUT_DEMO.stat().st_size / 1024:.1f} KiB)")


if __name__ == "__main__":
    main()
