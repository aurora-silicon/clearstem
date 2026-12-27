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
TELEMETRY_JS_PATH = ROOT.parent / "webgpu_demo" / "telemetry.js"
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
    telemetry_js = TELEMETRY_JS_PATH.read_text(encoding="utf-8") if TELEMETRY_JS_PATH.exists() else ""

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
    --radius: 14px;
    --radius-card: 20px;
    --radius-btn: 15px;
    --shadow-card: 0 1px 2px rgba(0, 0, 0, 0.04), 0 8px 24px rgba(0, 0, 0, 0.03);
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
    max-width: 820px;
    margin: 0 auto;
    min-height: 100dvh;
    display: flex;
    flex-direction: column;
    padding: max(18px, env(safe-area-inset-top)) max(20px, env(safe-area-inset-right)) max(32px, env(safe-area-inset-bottom)) max(20px, env(safe-area-inset-left));
  }}
  body.in-trial .topbar {{
    display: none;
  }}
  .topbar {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 4px 0 8px;
    margin-bottom: 18px;
  }}
  .title-wrap {{
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }}
  .title-wrap h1 {{
    margin: 0;
    font-size: 15.5px;
    font-weight: 600;
    letter-spacing: -0.02em;
  }}
  .meta-badge {{
    font-family: var(--font-mono);
    font-size: 11px;
    color: var(--fg-soft);
    background: var(--pill-bg);
    border: 1px solid var(--border);
    padding: 2px 8px;
    border-radius: 999px;
    white-space: nowrap;
  }}
  .top-actions {{
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }}
  button {{
    font-family: inherit;
    font-size: 13.5px;
    cursor: pointer;
    border-radius: 12px;
    transition: background 150ms ease, border-color 150ms ease, color 150ms ease, opacity 150ms ease, transform 120ms cubic-bezier(0.22, 1, 0.36, 1), box-shadow 150ms ease;
  }}
  .icon-btn {{
    width: 36px;
    height: 36px;
    padding: 0;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--fg-muted);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }}
  .icon-btn:hover {{ color: var(--fg); border-color: var(--border-strong); }}
  .icon-btn:active {{ transform: scale(0.94); }}
  .icon-btn:disabled {{ opacity: 0.28; pointer-events: none; }}
  html[data-theme="light"] .icon-sun {{ display: none; }}
  html[data-theme="dark"] .icon-moon {{ display: none; }}
  .btn-ghost {{
    background: transparent;
    color: var(--fg-muted);
    border: none;
    padding: 6px 11px;
    font-size: 13px;
    font-weight: 500;
    border-radius: 999px;
    white-space: nowrap;
  }}
  .btn-ghost:hover {{ color: var(--fg); background: var(--pill-bg); }}
  .btn-pill {{
    background: var(--pill-bg);
    color: var(--fg);
    border: 1px solid var(--border);
    padding: 5px 12px;
    font-size: 12px;
    font-weight: 550;
    border-radius: 999px;
    white-space: nowrap;
  }}
  .btn-pill.active {{
    background: var(--accent);
    color: var(--accent-fg);
    border-color: var(--accent);
  }}
  .btn-outline {{
    background: var(--bg-elev);
    color: var(--fg);
    border: 1px solid var(--border-strong);
    padding: 9px 15px;
    font-weight: 500;
    border-radius: var(--radius-btn);
    white-space: nowrap;
    flex-shrink: 0;
  }}
  .btn-outline:hover {{ background: var(--pill-bg); }}
  .btn-solid {{
    background: var(--accent);
    color: var(--accent-fg);
    border: 1px solid var(--accent);
    padding: 11px 22px;
    font-weight: 550;
    border-radius: var(--radius-btn);
  }}
  .btn-solid:hover {{ opacity: 0.92; }}
  .btn-solid:active {{ transform: scale(0.98); }}
  .btn-solid:disabled {{ opacity: 0.4; cursor: not-allowed; }}
  .card {{
    background: transparent;
    border: none;
    border-radius: 0;
    padding: 6px 2px 12px;
    box-shadow: none;
  }}
  .intro-hero {{
    margin-bottom: 24px;
  }}
  .intro-lead {{
    margin: 0 0 10px;
    font-size: 25px;
    font-weight: 650;
    letter-spacing: -0.03em;
    line-height: 1.22;
    color: var(--fg);
  }}
  .intro-sub {{
    margin: 0;
    font-size: 14.5px;
    line-height: 1.55;
    color: var(--fg-muted);
    max-width: 560px;
  }}
  .quick-pick-block {{
    margin-top: 22px;
  }}
  .quick-pick-label {{
    font-size: 12px;
    font-weight: 550;
    color: var(--fg-soft);
    margin-bottom: 9px;
  }}
  .cta-block {{
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    margin-top: 26px;
  }}
  .cta-block .btn-solid {{
    min-height: 52px;
    min-width: 210px;
    font-size: 15.5px;
    border-radius: 16px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
  }}
  .start-summary {{
    font-size: 12.5px;
    color: var(--fg-soft);
  }}
  .customize-drawer {{
    margin-top: 26px;
  }}
  .customize-drawer > summary {{
    cursor: pointer;
    font-size: 13.5px;
    font-weight: 500;
    color: var(--fg-muted);
    user-select: none;
    list-style: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 6px 0;
  }}
  .customize-drawer > summary::-webkit-details-marker {{ display: none; }}
  .customize-drawer > summary::after {{
    content: "+";
    font-family: var(--font-mono);
    font-size: 15px;
    color: var(--fg-soft);
  }}
  .customize-drawer[open] > summary::after {{
    content: "−";
  }}
  .submit-note {{
    margin: 0 0 24px;
    font-size: 13.5px;
    line-height: 1.5;
    color: var(--fg-muted);
  }}
  .submit-note.ok {{
    color: var(--ok-fg);
  }}
  .submit-note.warn {{
    color: var(--warn-fg);
  }}
  .notice {{
    font-size: 13px;
    padding: 10px 14px;
    border-radius: 14px;
    border: none;
    background: var(--pill-bg);
    color: var(--fg-muted);
    margin-bottom: 20px;
  }}
  .notice.warn {{
    background: var(--warn-bg);
    color: var(--warn-fg);
  }}
  .notice.ok {{
    background: var(--ok-bg);
    color: var(--ok-fg);
  }}
  .pref-grid {{
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 18px;
    margin: 14px 0 8px;
  }}
  .pref-group h2 {{
    margin: 0 0 8px;
    font-size: 11.5px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--fg-soft);
  }}
  .chip-row {{
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
  }}
  .chip {{
    background: var(--pill-bg);
    color: var(--fg);
    border: 1px solid transparent;
    padding: 7px 14px;
    min-height: 36px;
    font-size: 13px;
    font-weight: 500;
    border-radius: 999px;
    white-space: nowrap;
    flex-shrink: 0;
  }}
  .chip:hover {{ border-color: var(--border-strong); }}
  .chip:active {{ transform: scale(0.96); }}
  .chip.active {{
    background: var(--pill-active-bg);
    color: var(--pill-active-fg);
    border-color: var(--pill-active-bg);
  }}
  .optional-box {{
    margin-top: 16px;
  }}
  .optional-box summary {{
    cursor: pointer;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--fg-muted);
    user-select: none;
  }}
  .hidden {{ display: none !important; }}

  /* Trial stage — calm, tactile interactive survey */
  @keyframes surveyCardIn {{
    from {{
      opacity: 0;
      transform: translateY(8px);
    }}
    to {{
      opacity: 1;
      transform: translateY(0);
    }}
  }}
  #view-trial {{
    flex: 1;
    display: flex;
    flex-direction: column;
  }}
  .progress-head {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 42px;
    margin-bottom: 8px;
  }}
  .nav-left {{
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }}
  .trial-step {{
    font-family: var(--font-mono);
    font-size: 12.5px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--fg);
    white-space: nowrap;
  }}
  .trial-context {{
    font-size: 12px;
    color: var(--fg-soft);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    text-align: center;
    flex: 1;
  }}
  .progress-bar-track {{
    width: 100%;
    height: 4px;
    background: var(--pill-bg);
    border-radius: 999px;
    overflow: hidden;
    margin-bottom: 14px;
  }}
  .progress-bar-fill {{
    height: 100%;
    background: var(--fg);
    border-radius: 999px;
    width: 0%;
    transition: width 260ms cubic-bezier(0.22, 1, 0.36, 1);
  }}
  .survey-prompt {{
    margin: 0 0 12px;
    text-align: center;
    font-size: 14.5px;
    font-weight: 550;
    letter-spacing: -0.015em;
    color: var(--fg);
  }}
  .trial-stage {{
    flex: 1;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 12px;
    padding: 2px 0 12px;
  }}
  .pair-grid {{
    display: flex;
    flex-direction: column;
    gap: 13px;
  }}
  .pair-grid.entering {{
    animation: surveyCardIn 210ms cubic-bezier(0.22, 1, 0.36, 1);
  }}
  .specimen-card {{
    border: 1.5px solid var(--border);
    border-radius: var(--radius-card);
    overflow: hidden;
    background: var(--bg-elev);
    box-shadow: var(--shadow-card);
    cursor: pointer;
    transition: border-color 150ms ease, transform 130ms cubic-bezier(0.22, 1, 0.36, 1), box-shadow 150ms ease;
    -webkit-user-select: none;
    user-select: none;
  }}
  .specimen-card:hover {{
    border-color: var(--border-strong);
  }}
  .specimen-card:active {{
    transform: scale(0.988);
  }}
  .specimen-card.selected {{
    border-color: var(--fg);
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--fg) 14%, transparent), 0 8px 20px rgba(0, 0, 0, 0.06);
    transform: scale(0.992);
  }}
  .specimen-head {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 14px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-subtle);
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.01em;
    color: var(--fg-muted);
  }}
  .specimen-head-right {{
    display: flex;
    align-items: center;
    gap: 8px;
  }}
  .select-ring {{
    width: 19px;
    height: 19px;
    border-radius: 999px;
    border: 1.5px solid var(--border-strong);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: transparent;
    transition: background 140ms ease, border-color 140ms ease, color 140ms ease, transform 140ms ease;
  }}
  .specimen-card.selected .select-ring {{
    background: var(--accent);
    border-color: var(--accent);
    color: var(--accent-fg);
    transform: scale(1.06);
  }}
  .scale-pill {{
    font-family: var(--font-mono);
    font-size: 10.5px;
    font-weight: 500;
    color: var(--fg-soft);
  }}
  .scale-pill:empty {{ display: none; }}
  .specimen-surface {{
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px 12px;
    overflow-x: auto;
    -webkit-overflow-scrolling: touch;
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
  .note-toggle-wrap {{
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
  }}
  .note-toggle-btn {{
    background: transparent;
    border: none;
    color: var(--fg-soft);
    font-size: 12.5px;
    font-weight: 500;
    padding: 5px 12px;
    border-radius: 999px;
  }}
  .note-toggle-btn:hover,
  .note-toggle-btn.has-note {{
    color: var(--fg);
    background: var(--pill-bg);
  }}
  .note-strip {{
    display: flex;
    align-items: center;
    justify-content: center;
    flex-wrap: wrap;
    gap: 6px;
    max-width: 100%;
  }}
  .decision-wrap {{
    margin-top: auto;
    padding-top: 12px;
  }}
  .decision-bar {{
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    gap: 10px;
    align-items: stretch;
  }}
  .pick-btn {{
    padding: 13px clamp(10px, 3vw, 18px);
    min-height: 52px;
    font-size: clamp(14px, 3.8vw, 15.5px);
    font-weight: 560;
    letter-spacing: -0.01em;
    border-radius: 16px;
    border: 1px solid var(--border-strong);
    background: var(--bg-elev);
    color: var(--fg);
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    touch-action: manipulation;
    white-space: nowrap;
  }}
  .pick-btn:active {{
    transform: scale(0.965);
  }}
  .pick-btn:hover {{
    border-color: var(--fg);
    background: var(--pill-bg);
  }}
  .pick-btn.tie-btn {{
    background: var(--pill-bg);
    border-color: var(--border);
    color: var(--fg-muted);
    font-size: clamp(13px, 3.4vw, 14px);
    font-weight: 500;
    padding: 12px clamp(14px, 4vw, 20px);
    border-radius: 16px;
  }}
  .pick-btn.primary {{
    background: var(--accent);
    color: var(--accent-fg);
    border-color: var(--accent);
  }}
  .pick-btn.primary:hover {{ opacity: 0.92; }}
  .kbd {{
    font-family: var(--font-mono);
    font-size: 11px;
    padding: 1px 5px;
    border-radius: 5px;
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

  /* Results — open typographic layout, no nested card clutter */
  .bar-summary {{
    display: flex;
    flex-direction: column;
    gap: 14px;
    margin: 22px 0 28px;
  }}
  .bar-row {{
    display: flex;
    flex-direction: column;
    gap: 6px;
  }}
  .bar-row-head {{
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    font-size: 14px;
  }}
  .bar-row-name {{
    font-weight: 560;
    color: var(--fg);
  }}
  .bar-row-val {{
    font-family: var(--font-mono);
    font-size: 12.5px;
    color: var(--fg-muted);
  }}
  .bar-track {{
    height: 7px;
    border-radius: 999px;
    background: var(--pill-bg);
    overflow: hidden;
  }}
  .bar-fill {{
    height: 100%;
    border-radius: 999px;
    background: var(--fg);
    transition: width 420ms cubic-bezier(0.22, 1, 0.36, 1);
  }}
  .bar-fill.muted {{
    background: var(--fg-soft);
    opacity: 0.45;
  }}
  .h2h-list {{
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin-top: 8px;
  }}
  .h2h-row {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 10px 0;
  }}
  .h2h-pair {{
    font-size: 14px;
    font-weight: 500;
    color: var(--fg);
  }}
  .h2h-score {{
    font-family: var(--font-mono);
    font-size: 12.5px;
    color: var(--fg-muted);
    white-space: nowrap;
  }}
  .h2h-score strong {{
    color: var(--fg);
  }}
  table {{
    width: 100%;
    border-collapse: collapse;
    font-size: 12.5px;
    margin-top: 10px;
  }}
  th, td {{
    text-align: left;
    padding: 9px 10px;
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
    border: 1px solid var(--border);
    border-radius: 16px;
  }}
  .table-scroll table {{ margin-top: 0; }}
  .table-scroll tr:last-child td {{ border-bottom: none; }}
  .actions-row {{
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 24px;
  }}
  .secondary-links {{
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 18px;
    margin-top: 14px;
  }}
  .link-btn {{
    background: transparent;
    border: none;
    color: var(--fg-muted);
    font-size: 13px;
    font-weight: 500;
    padding: 6px 4px;
    border-radius: 8px;
  }}
  .link-btn:hover {{
    color: var(--fg);
  }}
  @media (hover: none) and (pointer: coarse), (max-width: 768px) {{
    .kbd, .desktop-only {{ display: none !important; }}
  }}
  @media (max-width: 680px) {{
    :root {{
      --radius-card: 22px;
      --radius-btn: 16px;
    }}
    .page {{
      padding: max(14px, env(safe-area-inset-top)) max(18px, env(safe-area-inset-right)) max(18px, env(safe-area-inset-bottom)) max(18px, env(safe-area-inset-left));
    }}
    body.in-trial .page {{
      padding-left: max(12px, env(safe-area-inset-left));
      padding-right: max(12px, env(safe-area-inset-right));
    }}
    .topbar {{
      padding: 2px 0 6px;
      margin-bottom: 20px;
    }}
    .card {{
      padding: 4px 0 12px;
    }}
    .intro-lead {{
      font-size: 24px;
    }}
    .intro-sub {{
      font-size: 14.5px;
    }}
    .cta-block {{
      align-items: stretch;
      text-align: center;
      margin-top: 24px;
    }}
    .cta-block .btn-solid {{
      width: 100%;
      min-height: 52px;
      font-size: 16px;
      border-radius: 16px;
    }}
    .pref-grid {{
      grid-template-columns: 1fr;
      gap: 14px;
      margin: 12px 0 6px;
    }}
    .pref-group h2 {{
      margin-bottom: 7px;
      font-size: 11px;
    }}
    .chip {{
      min-height: 38px;
      padding: 7px 14px;
      font-size: 13.5px;
      border-radius: 999px;
    }}
    .progress-bar-track {{
      margin-bottom: 10px;
    }}
    .survey-prompt {{
      font-size: 14.5px;
      margin-bottom: 8px;
    }}
    .trial-stage {{
      gap: 10px;
      padding: 0 0 8px;
    }}
    .pair-grid {{
      gap: 12px;
    }}
    .specimen-card {{
      border-radius: 20px;
    }}
    .specimen-head {{
      padding: 7px 14px;
      font-size: 11.5px;
    }}
    .specimen-surface {{
      padding: 12px 4px;
    }}
    .decision-wrap {{
      position: sticky;
      bottom: 0;
      z-index: 20;
      margin: auto -12px 0;
      padding: 18px 12px max(16px, env(safe-area-inset-bottom));
      background: linear-gradient(to top, var(--bg) 76%, transparent);
    }}
    .decision-bar {{
      grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
      gap: 8px;
    }}
    .pick-btn {{
      min-height: 52px;
      border-radius: 16px;
    }}
    .actions-row {{
      flex-direction: column;
      margin-top: 24px;
    }}
    .actions-row button {{
      width: 100%;
      min-height: 48px;
      border-radius: 16px;
    }}
  }}
</style>
</head>
<body>
<div class="page">
  <header class="topbar">
    <div class="title-wrap">
      <h1>Typography Study</h1>
      <span class="meta-badge desktop-only" id="display-badge">Detecting…</span>
    </div>
    <div class="top-actions">
      <button class="icon-btn" id="btn-theme" title="Switch Light / Dark UI" aria-label="Switch Light / Dark UI">
        <svg class="icon-sun" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round">
          <circle cx="12" cy="12" r="4"/>
          <path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/>
        </svg>
        <svg class="icon-moon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round">
          <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/>
        </svg>
      </button>
    </div>
  </header>

  <div id="fractional-banner" class="notice warn hidden"></div>

  <!-- =================================================================== -->
  <!-- VIEW 1: NEUTRAL INTRODUCTION & PREFERENCES                          -->
  <!-- =================================================================== -->
  <section id="view-intro" class="card">
    <div class="intro-hero">
      <p class="intro-lead">
        Which text looks more natural to read?
      </p>
      <p class="intro-sub">
        You’ll see short pairs of text samples. Tap the one that looks better to your eyes, or choose <strong>Same</strong> if they look identical. Anonymous — saves automatically.
      </p>
    </div>

    <div class="quick-pick-block">
      <div class="quick-pick-label">Reading language</div>
      <div class="chip-row" data-pref="language">
        <button class="chip active" data-val="all">All</button>
        <button class="chip" data-val="Latin">English</button>
        <button class="chip" data-val="Japanese">日本語</button>
        <button class="chip" data-val="Chinese">中文</button>
      </div>
    </div>

    <div class="cta-block">
      <button class="btn-solid" id="btn-start">
        <span>Start Survey</span>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14"/><path d="m13 5 7 7-7 7"/></svg>
      </button>
      <span class="start-summary" id="session-preview">15 questions · ~90 sec</span>
    </div>

    <details class="customize-drawer" id="customize-drawer">
      <summary>More options (size, theme &amp; background)</summary>
      <div class="pref-grid">
        <div class="pref-group">
          <h2>Font Size / Scale</h2>
          <div class="chip-row" data-pref="scale">
            <button class="chip active" data-val="auto">Auto (Match screen)</button>
            <button class="chip" data-val="3x_mobile">3× Mobile (36–48px)</button>
            <button class="chip" data-val="2x">2× Retina (24px)</button>
            <button class="chip" data-val="1x">1× Standard (14px)</button>
            <button class="chip" data-val="all">All sizes</button>
          </div>
        </div>

        <div class="pref-group">
          <h2>Theme</h2>
          <div class="chip-row" data-pref="theme">
            <button class="chip active" data-val="both">Light &amp; Dark</button>
            <button class="chip" data-val="light">Light</button>
            <button class="chip" data-val="dark">Dark</button>
          </div>
        </div>
      </div>

      <details class="optional-box">
        <summary>Optional anonymous background</summary>
        <div class="pref-grid" style="margin-top:10px; padding-top:10px;">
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
              <button class="chip" data-role="type_designer">Typeface designer</button>
              <button class="chip" data-role="designer_dev">Designer / developer</button>
            </div>
          </div>
        </div>
      </details>
    </details>
  </section>

  <!-- =================================================================== -->
  <!-- VIEW 2: BLIND PAIRWISE INTERACTIVE SURVEY                           -->
  <!-- =================================================================== -->
  <section id="view-trial" class="hidden">
    <div class="progress-head">
      <div class="nav-left">
        <button class="icon-btn" id="btn-back" title="Previous question" aria-label="Previous question" disabled>
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m15 18-6-6 6-6"/></svg>
        </button>
        <span class="trial-step" id="trial-counter">1 / 15</span>
      </div>
      <span class="trial-context" id="trial-meta">—</span>
      <div class="top-actions">
        <button class="btn-pill" id="btn-zoom-toggle" title="Toggle crisp 2× pixel zoom">2×</button>
        <button class="btn-ghost" id="btn-finish-early" title="Finish &amp; submit completed trials">Done</button>
      </div>
    </div>
    <div class="progress-bar-track"><div class="progress-bar-fill" id="progress-fill"></div></div>

    <div class="trial-stage">
      <p class="survey-prompt">Tap the sample that looks better</p>
      <div class="pair-grid" id="pair-grid">
        <div class="specimen-card" id="card-a" role="button" tabindex="0" aria-label="Choose Sample A">
          <div class="specimen-head">
            <span>Sample A</span>
            <span class="specimen-head-right">
              <span class="scale-pill" id="scale-note-a"></span>
              <span class="select-ring" aria-hidden="true">
                <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>
              </span>
            </span>
          </div>
          <div class="specimen-surface" id="surface-a">
            <img id="img-a" class="specimen-img" alt="Sample A text rendering" />
          </div>
        </div>

        <div class="specimen-card" id="card-b" role="button" tabindex="0" aria-label="Choose Sample B">
          <div class="specimen-head">
            <span>Sample B</span>
            <span class="specimen-head-right">
              <span class="scale-pill" id="scale-note-b"></span>
              <span class="select-ring" aria-hidden="true">
                <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>
              </span>
            </span>
          </div>
          <div class="specimen-surface" id="surface-b">
            <img id="img-b" class="specimen-img" alt="Sample B text rendering" />
          </div>
        </div>
      </div>

      <div class="note-toggle-wrap">
        <button class="note-toggle-btn" id="btn-note-toggle" type="button">+ Why? (optional)</button>
        <div class="note-strip hidden" id="note-strip" role="group" aria-label="Optional visual note">
          <button class="chip note-chip" data-note="natural_weight">Natural weight</button>
          <button class="chip note-chip" data-note="cleaner_counters">Cleaner counters</button>
          <button class="chip note-chip" data-note="balanced_strokes">Even strokes</button>
          <button class="chip note-chip" data-note="easier_to_read">Easier to read</button>
          <button class="chip note-chip" data-note="legibility_diverged">Prettier, other sharper</button>
        </div>
      </div>
    </div>

    <div class="decision-wrap">
      <div class="decision-bar">
        <button class="pick-btn primary" id="pick-a">Prefer A <span class="kbd">A</span></button>
        <button class="pick-btn tie-btn" id="pick-tie">Same <span class="kbd">T</span></button>
        <button class="pick-btn primary" id="pick-b">Prefer B <span class="kbd">B</span></button>
      </div>
    </div>

    <div class="trial-footer desktop-only">
      <span>Tap a card or press <strong>A</strong> / <strong>B</strong> / <strong>T</strong> (Same) · <strong>Backspace</strong> to undo</span>
      <span>Order and A/B sides are randomized.</span>
    </div>
  </section>

  <!-- =================================================================== -->
  <!-- VIEW 3: COMPLETION, AUTO-SUBMISSION & UNBLINDED BREAKDOWN           -->
  <!-- =================================================================== -->
  <section id="view-results" class="card hidden">
    <h2 style="margin:0 0 6px; font-size:24px; letter-spacing:-0.03em;">Thank you</h2>
    <p id="submit-status" class="submit-note">Saving anonymized results…</p>

    <div class="bar-summary" id="summary-bars"></div>

    <h3 style="margin:18px 0 8px; font-size:12px; color:var(--fg-soft); text-transform:uppercase; letter-spacing:0.05em;">
      Head-to-Head Breakdown (Unblinded)
    </h3>
    <div class="h2h-list" id="h2h-list"></div>

    <details style="margin-top:16px;">
      <summary style="cursor:pointer; font-size:12.5px; color:var(--fg-muted);">Show per-question unblinded log</summary>
      <div class="table-scroll" style="margin-top:8px;">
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
      <button class="btn-solid" id="btn-more-trials">Continue (More Samples)</button>
      <button class="btn-outline" id="btn-restart">New Survey</button>
    </div>
    <div class="secondary-links">
      <button class="link-btn" id="btn-download-json">Download JSON</button>
      <button class="link-btn" id="btn-copy-md">Copy Summary</button>
    </div>
  </section>
</div>

<script>
{telemetry_js}
</script>
<script>
const CELLS = {data_json};

function track(name, data) {{
  window.ClearstemTelemetry && window.ClearstemTelemetry.track(name, data);
}}
function bucketMs(ms) {{
  if (ms < 1000) return '<1s';
  if (ms < 3000) return '1-3s';
  if (ms < 8000) return '3-8s';
  return '8s+';
}}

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
  isAdvancing: false,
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
          ? 'native 3× (12–16pt)'
          : `matched to ${{autoScale}} (${{info.dpr}}×)`)
      : state.prefs.scale === '3x_mobile'
      ? 'native 3× (12–16pt)'
      : state.prefs.scale === 'all'
      ? 'all sizes'
      : isLowResMobile
      ? `${{state.prefs.scale}} inspection`
      : state.prefs.scale;
  $('session-preview').textContent =
    `${{planned}} questions · ${{scaleDesc}} · ~${{Math.max(30, planned * 6)}}s`;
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
  let note = '';

  if ((cell.scale === '3x_mobile' || cell.scale === '3x' || cell.scale === '2x') && dpr >= 1.5) {{
    cssW = (cell.w / dpr) * mult;
    cssH = (cell.h / dpr) * mult;
    const cls = classifyTrialInspection(cell, info);
    if (mult === 2) {{
      note = '2× Loupe';
    }} else if (cls === 'mobile_lowres_inspection') {{
      note = 'Low-res inspection';
    }}
  }} else if (cell.scale === '1x' && isInt && Math.round(dpr) === 3) {{
    const devScale = 2 * mult;
    cssW = (cell.w * devScale) / 3;
    cssH = (cell.h * devScale) / 3;
    note = mult === 2 ? '2× Loupe' : 'Low-res inspection';
  }} else if (cell.scale === '1x' && isInt && dpr >= 2) {{
    cssW = cell.w * mult;
    cssH = cell.h * mult;
    note = mult === 2 ? '2× Loupe' : '';
  }} else {{
    cssW = cell.w * mult;
    cssH = cell.h * mult;
    note = mult === 2 ? '2× Loupe' : '';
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
  const availW = Math.max(240, ($('surface-a').clientWidth || window.innerWidth) - 12);
  const isWide = sz.cssW > availW;
  for (const [imgId, surfId] of [['img-a', 'surface-a'], ['img-b', 'surface-b']]) {{
    const el = $(imgId);
    el.style.width = sz.cssW + 'px';
    el.style.height = sz.cssH + 'px';
    $(surfId).classList.toggle('is-wide', isWide);
  }}
  const pill = sz.note + (isWide ? (sz.note ? ' · swipe ↔' : 'swipe ↔') : '');
  $('scale-note-a').textContent = pill;
  $('scale-note-b').textContent = pill;
  const zb = $('btn-zoom-toggle');
  if (zb) {{
    zb.textContent = state.loupe2x ? '1×' : '2×';
    zb.classList.toggle('active', state.loupe2x);
  }}
}}

function renderTrial(animate = true) {{
  const t = state.trials[state.idx];
  if (!t) return;
  state.isAdvancing = false;
  state.selectedNote = '';
  state.loupe2x = false;
  state.loupeUsedThisTrial = false;
  $('card-a').classList.remove('selected');
  $('card-b').classList.remove('selected');
  document.querySelectorAll('.note-chip').forEach((b) => b.classList.remove('active'));
  $('note-strip').classList.add('hidden');
  $('btn-note-toggle').textContent = '+ Why? (optional)';
  $('btn-note-toggle').classList.remove('has-note');

  const info = getDisplayInfo();
  const pt = Math.round((t.cell.ppem / Math.max(1, info.dpr)) * 10) / 10;
  $('trial-counter').textContent = `${{state.idx + 1}} / ${{state.trials.length}}`;
  $('trial-meta').textContent = `${{t.cell.language}} · ${{t.cell.typeface}} · ${{pt}}pt`;
  $('progress-fill').style.width = `${{((state.idx + 1) / state.trials.length) * 100}}%`;
  $('btn-back').disabled = state.idx === 0 || state.answers.length === 0;

  const themeClass = t.cell.theme === 'dark' ? 'dark' : 'light';
  $('surface-a').className = 'specimen-surface ' + themeClass;
  $('surface-b').className = 'specimen-surface ' + themeClass;

  $('img-a').src = t.cell.imgs[t.left_arm];
  $('img-b').src = t.cell.imgs[t.right_arm];
  applyCurrentSpecimenSizing();

  if (animate) {{
    const pg = $('pair-grid');
    pg.classList.remove('entering');
    void pg.offsetWidth;
    pg.classList.add('entering');
  }}
  state.trialStartMs = performance.now();
}}

function goBackOneTrial() {{
  if (state.isAdvancing || state.idx <= 0 || state.answers.length === 0) return;
  const fromTrial = state.idx + 1;
  const prev = state.answers.pop();
  if (prev) {{
    const tPrev = state.trials[state.idx - 1];
    if (tPrev) state.seenPairKeys.delete(tPrev.pkey);
  }}
  state.idx = Math.max(0, state.idx - 1);
  track('study_undo', {{ from_trial: fromTrial }});
  renderTrial(true);
}}

function recordPick(side, inputMethod = 'button') {{
  if (state.isAdvancing) return;
  const t = state.trials[state.idx];
  if (!t) return;
  state.isAdvancing = true;

  if (side === 'A') $('card-a').classList.add('selected');
  else if (side === 'B') $('card-b').classList.add('selected');

  const info = getDisplayInfo();
  const pickArm = side === 'A' ? t.left_arm : side === 'B' ? t.right_arm : 'tie';
  const elapsed = Math.round(performance.now() - state.trialStartMs);
  const inspClass = classifyTrialInspection(t.cell, info);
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
    inspection_class: inspClass,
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

  track('study_pick', {{
    trial_num: state.idx + 1,
    inspection_class: inspClass,
    language: t.cell.language,
    typeface: t.cell.typeface,
    scale: t.cell.scale,
    theme: t.cell.theme,
    used_loupe: Boolean(state.loupeUsedThisTrial),
    input_method: inputMethod,
    is_tie: side === 'tie',
    has_note: Boolean(state.selectedNote),
    note_tag: state.selectedNote || 'none',
    response_bucket: bucketMs(elapsed),
  }});

  const delayMs = side === 'tie' ? 90 : 190;
  setTimeout(() => {{
    state.idx++;
    if (state.idx >= state.trials.length) {{
      state.isAdvancing = false;
      finishSession(true);
    }} else {{
      renderTrial(true);
    }}
  }}, delayMs);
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
  const finishTrack = (submissionStatus) => {{
    track('study_complete', {{
      completed: Boolean(payload.completed),
      trials_completed: payload.trials.length,
      planned_trials: payload.planned_trials,
      display_mode: payload.client.display_mode,
      os_family: payload.client.os_family,
      language_filter: payload.preferences.language_filter,
      scale_filter: payload.preferences.scale_filter,
      theme_filter: payload.preferences.theme_filter,
      role: payload.profile.role,
      submission_status: submissionStatus,
    }});
  }};
  if (location.protocol === 'file:') {{
    queueLocally(payload);
    statusEl.className = 'submit-note';
    statusEl.textContent =
      `Saved locally (${{payload.trials.length}} responses · ID ${{payload.session_id.slice(0, 8)}}). Use Download JSON below to share.`;
    finishTrack('file');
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
      statusEl.className = 'submit-note ok';
      statusEl.textContent =
        `Saved anonymously · ${{payload.trials.length}} responses · ID ${{payload.session_id.slice(0, 8)}}`;
      finishTrack('stored');
    }} else if (res.ok && data.storage === 'kv_unbound') {{
      queueLocally(payload);
      statusEl.className = 'submit-note warn';
      statusEl.textContent =
        `Saved locally in your browser (ID ${{payload.session_id.slice(0, 8)}}). You can also use Download JSON below.`;
      finishTrack('kv_unbound');
    }} else {{
      queueLocally(payload);
      statusEl.className = 'submit-note warn';
      statusEl.textContent =
        `Saved locally (HTTP ${{res.status}}) — will retry automatically.`;
      finishTrack('http_error');
    }}
  }} catch (_) {{
    queueLocally(payload);
    statusEl.className = 'submit-note warn';
    statusEl.textContent =
      `Offline — saved locally and will submit automatically on your next visit.`;
    finishTrack('offline');
  }}
}}

function finishSession(completed) {{
  document.body.classList.remove('in-trial');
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
  const barItems = [
    ['AutoNeedV2', wins.v2, false],
    ['Unified Auto', wins.auto, false],
    ['Stock (Unmodified)', wins.stock, false],
    ['No Preference', wins.tie, true],
  ];
  $('summary-bars').innerHTML = barItems
    .map(([label, count, isMuted]) => {{
      const pct = total > 0 ? Math.round((count / total) * 100) : 0;
      return `<div class="bar-row">
        <div class="bar-row-head">
          <span class="bar-row-name">${{label}}</span>
          <span class="bar-row-val">${{count}} / ${{total}} (${{pct}}%)</span>
        </div>
        <div class="bar-track"><div class="bar-fill${{isMuted ? ' muted' : ''}}" style="width:${{pct}}%"></div></div>
      </div>`;
    }})
    .join('');

  $('h2h-list').innerHTML = Object.values(h2h)
    .map(
      (r) =>
        `<div class="h2h-row">
          <span class="h2h-pair">${{r.label}}</span>
          <span class="h2h-score"><strong>${{r.wa}}</strong> – <strong>${{r.wb}}</strong> · ${{r.tie}} same</span>
        </div>`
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
  const info = getDisplayInfo();
  track(continueMore ? 'study_continue_more' : 'study_start', {{
    planned_trials: trials.length,
    language: state.prefs.language,
    scale: state.prefs.scale,
    theme: state.prefs.theme,
    display_mode: info.display_mode,
    os_family: info.os_family,
    dpr: info.dpr,
  }});
  document.body.classList.add('in-trial');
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
      track('study_filter_change', {{ filter: key, value: btn.dataset.val }});
    }});
  }});
}});

$('customize-drawer').addEventListener('toggle', () => {{
  track('study_customize_toggle', {{ open: $('customize-drawer').open }});
}});

$('profile-langs').querySelectorAll('.chip').forEach((btn) => {{
  btn.addEventListener('click', () => {{
    btn.classList.toggle('active');
    const lang = btn.dataset.lang;
    const i = state.profile.primary_languages.indexOf(lang);
    if (i >= 0) state.profile.primary_languages.splice(i, 1);
    else state.profile.primary_languages.push(lang);
    track('study_profile_lang', {{ lang, selected: i < 0 }});
  }});
}});

$('profile-role').querySelectorAll('.chip').forEach((btn) => {{
  btn.addEventListener('click', () => {{
    state.profile.role = btn.dataset.role;
    $('profile-role').querySelectorAll('.chip').forEach((b) => b.classList.toggle('active', b === btn));
    track('study_filter_change', {{ filter: 'role', value: state.profile.role }});
  }});
}});

$('btn-note-toggle').addEventListener('click', () => {{
  $('note-strip').classList.toggle('hidden');
}});

document.querySelectorAll('.note-chip').forEach((btn) => {{
  btn.addEventListener('click', () => {{
    const n = btn.dataset.note;
    if (state.selectedNote === n) {{
      state.selectedNote = '';
      btn.classList.remove('active');
      $('btn-note-toggle').textContent = '+ Why? (optional)';
      $('btn-note-toggle').classList.remove('has-note');
    }} else {{
      state.selectedNote = n;
      document.querySelectorAll('.note-chip').forEach((b) => b.classList.toggle('active', b === btn));
      $('btn-note-toggle').textContent = 'Note: ' + btn.textContent;
      $('btn-note-toggle').classList.add('has-note');
      $('note-strip').classList.add('hidden');
    }}
  }});
}});

$('btn-start').addEventListener('click', () => startSession(false));
$('btn-more-trials').addEventListener('click', () => startSession(true));
$('btn-restart').addEventListener('click', () => {{
  $('view-results').classList.add('hidden');
  $('view-intro').classList.remove('hidden');
  updateSessionPreview();
  track('study_restart');
}});
$('btn-back').addEventListener('click', () => goBackOneTrial());
$('btn-finish-early').addEventListener('click', () => {{
  track('study_finish_early', {{ answered: state.answers.length, planned: state.trials.length }});
  finishSession(false);
}});
$('btn-zoom-toggle').addEventListener('click', () => {{
  state.loupe2x = !state.loupe2x;
  if (state.loupe2x) state.loupeUsedThisTrial = true;
  applyCurrentSpecimenSizing();
  const cur = state.trials[state.idx];
  track('study_loupe_toggle', {{
    enabled: state.loupe2x,
    trial_num: state.idx + 1,
    scale: cur ? cur.cell.scale : 'unknown',
  }});
}});

// Direct interactive card tap (ignores horizontal drag when zoomed)
function bindInteractiveCard(cardId, side) {{
  const el = $(cardId);
  let downX = 0;
  let downY = 0;
  el.addEventListener('pointerdown', (e) => {{
    downX = e.clientX;
    downY = e.clientY;
  }});
  el.addEventListener('click', (e) => {{
    if (Math.hypot(e.clientX - downX, e.clientY - downY) > 12) return;
    recordPick(side, 'card_tap');
  }});
  el.addEventListener('keydown', (e) => {{
    if (e.key === 'Enter' || e.key === ' ') {{
      e.preventDefault();
      recordPick(side, 'keyboard');
    }}
  }});
}}
bindInteractiveCard('card-a', 'A');
bindInteractiveCard('card-b', 'B');

$('pick-a').addEventListener('click', () => recordPick('A', 'button'));
$('pick-b').addEventListener('click', () => recordPick('B', 'button'));
$('pick-tie').addEventListener('click', () => recordPick('tie', 'button'));

document.addEventListener('keydown', (e) => {{
  if ($('view-trial').classList.contains('hidden')) return;
  if (e.metaKey || e.ctrlKey || e.altKey) return;
  const k = e.key.toLowerCase();
  if (k === 'a' || k === '1') {{ e.preventDefault(); recordPick('A', 'keyboard'); }}
  else if (k === 'b' || k === '2') {{ e.preventDefault(); recordPick('B', 'keyboard'); }}
  else if (k === 't' || k === '0') {{ e.preventDefault(); recordPick('tie', 'keyboard'); }}
  else if (k === 'backspace') {{ e.preventDefault(); goBackOneTrial(); }}
}});

$('btn-download-json').addEventListener('click', () => {{
  if (!state.lastPayload) return;
  track('study_export', {{ format: 'json', trials: state.lastPayload.trials.length }});
  const blob = new Blob([JSON.stringify(state.lastPayload, null, 2)], {{ type: 'application/json' }});
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = `typography-study-${{state.lastPayload.session_id.slice(0, 8)}}.json`;
  a.click();
  URL.revokeObjectURL(a.href);
}});

$('btn-copy-md').addEventListener('click', async () => {{
  const md = formatMarkdownSummary();
  track('study_export', {{ format: 'markdown', trials: state.answers.length }});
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
}}
const prefersDark = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches;
setTheme(prefersDark ? 'dark' : 'light');
$('btn-theme').addEventListener('click', () => {{
  const next = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
  setTheme(next);
  track('study_theme_toggle', {{ theme: next }});
}});
// Keep customize drawer open on spacious desktop, collapsed by default on mobile for calm 1-tap start
if (window.innerWidth >= 720) {{
  $('customize-drawer').setAttribute('open', '');
}}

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
(() => {{
  const info = getDisplayInfo();
  track('study_view', {{
    display_mode: info.display_mode,
    os_family: info.os_family,
    browser_family: info.browser_family,
    dpr: info.dpr,
    is_mobile_3x: info.is_mobile_3x,
    embedded: window.self !== window.top,
  }});
}})();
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
