#!/usr/bin/env python3
"""Build neutral Public 3-Way Blind Typography Study HTML (Schema v2, Stimuli v2).

Reads experiments/pgoc/human_eval/cells_manifest_v2.json (37 natural-reading
3-5 line cells x 3 frozen modes = 111 lossless PNGs; 12 cells / 36 unique pairs
each for 1x, 2x, and native 3x mobile) and generates a fast, mobile-first
interactive survey HTML that:
  - Uses a short, strictly neutral introduction disclosing anonymous telemetry
    without biasing participants toward Clearstem.
  - Defaults to 24 balanced trials (8 Stock vs Auto, 8 Stock vs V2, 8 Auto vs V2)
    with a +12 continuation option, cryptographically randomized order & A/B sides,
    and strict exclusion of previously evaluated pairs.
  - Serves versioned stimuli PNGs from ./stimuli_v2/ with lookahead preloading
    for instant mobile load while keeping 1:1 physical pixel rendering.
  - Measures visibility-gated active decision time via performance.now(), starting
    only once both specimens are decoded and visibly painted (2x rAF), plus loupe
    duration, undo count, changed decisions, follow-up duration, and active session
    duration (excluding background-tab/hidden time).
  - Submits primary preference results immediately upon completing the blind trials,
    then offers an optional, strictly blinded 3-5 item qualitative follow-up
    BEFORE revealing renderer identities (balanced randomized reasons, max 3 per
    question, optional 240-char note, "Not sure" & "No meaningful difference").

Writes:
  - experiments/pgoc/human_eval/public_blind_study.html
  - experiments/pgoc/webgpu_demo/public_blind_study.html
  - experiments/pgoc/webgpu_demo/stimuli_v2/*.png (synced from human_eval/stimuli_v2/)
"""

from __future__ import annotations

import json
import pathlib
import shutil

ROOT = pathlib.Path(__file__).resolve().parent
MANIFEST_PATH = ROOT / "cells_manifest_v3.json"
STIM_SRC_DIR = ROOT / "stimuli_v3"
DEMO_DIR = ROOT.parent / "webgpu_demo"
STIM_DEMO_DIR = DEMO_DIR / "stimuli_v3"
TELEMETRY_JS_PATH = DEMO_DIR / "telemetry.js"
OUT_MAIN = ROOT / "public_blind_study.html"
OUT_DEMO = DEMO_DIR / "public_blind_study.html"


def sync_stimuli_v3() -> int:
    if not STIM_SRC_DIR.exists():
        raise FileNotFoundError(f"Missing {STIM_SRC_DIR}; run public_eval_prep --v3-only first.")
    STIM_DEMO_DIR.mkdir(parents=True, exist_ok=True)
    src_files = sorted(STIM_SRC_DIR.glob("*.png"))
    expected = {p.name for p in src_files}
    for old in STIM_DEMO_DIR.glob("*.png"):
        if old.name not in expected:
            old.unlink()
    for p in src_files:
        dst = STIM_DEMO_DIR / p.name
        if not dst.exists() or dst.stat().st_size != p.stat().st_size or dst.read_bytes() != p.read_bytes():
            shutil.copy2(p, dst)
    return len(src_files)


def main() -> None:
    copied = sync_stimuli_v3()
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
                "lines": c.get("lines", 4),
                "stimuli_version": c.get("stimuli_version", "v3"),
                "w": c["w"],
                "h": c["h"],
                "imgs": {
                    "stock": "./" + c["stock"],
                    "auto": "./" + c["auto"],
                    "v2": "./" + c["v2"],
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
<title>Typography Study</title>
<style>
  :root {{
    --bg: #ffffff;
    --bg-subtle: #f7f7f8;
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
    --warn-bg: #fffbeb;
    --warn-fg: #92400e;
    --radius-card: 10px;
    --radius-btn: 8px;
    --shadow-card: 0 1px 2px rgba(0, 0, 0, 0.04), 0 8px 24px rgba(0, 0, 0, 0.03);
    --font-sans: -apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, "Hiragino Sans", "Noto Sans CJK JP", "Noto Sans CJK SC", sans-serif;
    --font-mono: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
  }}
  html[data-theme="dark"] {{
    --bg: #0a0a0a;
    --bg-subtle: #141416;
    --bg-elev: #141416;
    --fg: #ededed;
    --fg-muted: #a1a1aa;
    --fg-soft: #71717a;
    --border: #262629;
    --border-strong: #3f3f46;
    --accent: #ffffff;
    --accent-fg: #0a0a0a;
    --pill-bg: #18181b;
    --pill-active-bg: #ffffff;
    --pill-active-fg: #0a0a0a;
    --ok-bg: #052e16;
    --ok-fg: #86efac;
    --warn-bg: #291d05;
    --warn-fg: #fcd34d;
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
    padding: max(18px, env(safe-area-inset-top)) max(20px, env(safe-area-inset-right)) max(28px, env(safe-area-inset-bottom)) max(20px, env(safe-area-inset-left));
  }}
  body.in-focused .topbar {{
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
    padding: 3px 9px;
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
  .btn-pill {{
    background: var(--pill-bg);
    color: var(--fg);
    border: 1px solid transparent;
    padding: 5px 12px;
    font-size: 12px;
    font-weight: 560;
    border-radius: 999px;
    white-space: nowrap;
  }}
  .btn-pill.active {{
    background: var(--accent);
    color: var(--accent-fg);
  }}
  .btn-outline {{
    background: transparent;
    color: var(--fg);
    border: 1px solid var(--border-strong);
    padding: 10px 18px;
    font-weight: 500;
    border-radius: var(--radius-btn);
    white-space: nowrap;
    flex-shrink: 0;
  }}
  .btn-solid {{
    background: var(--accent);
    color: var(--accent-fg);
    border: 1px solid var(--accent);
    padding: 12px 22px;
    font-weight: 560;
    border-radius: var(--radius-btn);
  }}
  .btn-solid:active {{ transform: scale(0.98); }}
  .btn-solid:disabled {{ opacity: 0.4; cursor: not-allowed; }}

  .open-section {{
    padding: 6px 2px 16px;
  }}
  .intro-hero {{
    margin-bottom: 22px;
  }}
  .intro-lead {{
    margin: 0 0 10px;
    font-size: 26px;
    font-weight: 650;
    letter-spacing: -0.032em;
    line-height: 1.2;
    color: var(--fg);
  }}
  .intro-sub {{
    margin: 0;
    font-size: 14.5px;
    line-height: 1.55;
    color: var(--fg-muted);
    max-width: 580px;
  }}
  .privacy-note {{
    margin: 12px 0 0;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--fg-soft);
    max-width: 580px;
  }}
  .quick-pick-block {{
    margin-top: 22px;
  }}
  .quick-pick-label {{
    font-size: 12px;
    font-weight: 560;
    color: var(--fg-soft);
    margin-bottom: 9px;
  }}
  .cta-block {{
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    margin-top: 24px;
  }}
  .cta-block .btn-solid {{
    min-height: 52px;
    min-width: 220px;
    font-size: 15.5px;
    border-radius: var(--radius-btn);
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
    margin-top: 24px;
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
  .notice {{
    font-size: 13px;
    padding: 10px 14px;
    border-radius: var(--radius-btn);
    background: var(--pill-bg);
    color: var(--fg-muted);
    margin-bottom: 18px;
  }}
  .notice.warn {{
    background: var(--warn-bg);
    color: var(--warn-fg);
  }}
  .submit-note {{
    margin: 0 0 24px;
    font-size: 13.5px;
    line-height: 1.5;
    color: var(--fg-muted);
  }}
  .submit-note.ok {{ color: var(--ok-fg); }}
  .submit-note.warn {{ color: var(--warn-fg); }}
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
  .chip:active {{ transform: scale(0.96); }}
  .chip.active {{
    background: var(--pill-active-bg);
    color: var(--pill-active-fg);
    border-color: var(--pill-active-bg);
  }}
  .chip.muted-chip {{
    color: var(--fg-muted);
  }}
  .chip.muted-chip.active {{
    color: var(--pill-active-fg);
  }}
  .chip.disabled-cap {{
    opacity: 0.38;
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
    from {{ opacity: 0; }}
    to {{ opacity: 1; }}
  }}
  #view-trial,
  #view-followup {{
    flex: 1;
    display: flex;
    flex-direction: column;
  }}
  .progress-head {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 40px;
    margin-bottom: 6px;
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
    margin-bottom: 12px;
  }}
  .progress-bar-fill {{
    height: 100%;
    background: var(--fg);
    border-radius: 999px;
    width: 0%;
    transition: width 260ms cubic-bezier(0.22, 1, 0.36, 1);
  }}
  .survey-prompt {{
    margin: 0 0 8px;
    text-align: center;
    font-size: 14px;
    font-weight: 560;
    letter-spacing: -0.015em;
    color: var(--fg);
  }}
  .trial-stage {{
    flex: 1;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 10px;
    padding: 0 0 8px;
  }}
  .pair-grid {{
    display: flex;
    flex-direction: column;
    gap: 12px;
  }}
  .pair-grid.entering {{
    animation: surveyCardIn 160ms ease-out;
  }}
  .specimen-card {{
    border: 1px solid var(--border);
    border-radius: var(--radius-card);
    overflow: hidden;
    background: var(--bg-elev);
    box-shadow: var(--shadow-card);
    cursor: default;
    -webkit-user-select: none;
    user-select: none;
    -webkit-tap-highlight-color: transparent;
  }}
  .specimen-card.fu-picked {{
    border-color: var(--fg);
  }}
  .specimen-head {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 32px;
    padding: 0 14px;
    background: var(--bg-subtle);
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.01em;
    color: var(--fg-muted);
  }}
  .specimen-head-right {{
    display: flex;
    align-items: center;
    gap: 8px;
  }}
  .picked-tag {{
    font-size: 11px;
    font-weight: 600;
    color: var(--fg);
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
    padding: 10px 8px;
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
  .decision-wrap {{
    margin-top: auto;
    padding-top: 12px;
  }}
  .decision-bar {{
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 10px;
    align-items: stretch;
  }}
  .pick-btn {{
    padding: 12px 10px;
    min-height: 52px;
    width: 100%;
    font-size: clamp(14px, 3.6vw, 15px);
    font-weight: 560;
    letter-spacing: -0.01em;
    border-radius: var(--radius-btn);
    border: 1px solid var(--border-strong);
    background: var(--bg-elev);
    color: var(--fg);
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    touch-action: manipulation;
    white-space: nowrap;
    outline: none;
    -webkit-tap-highlight-color: transparent;
  }}
  .pick-btn:active {{ transform: scale(0.97); }}
  .pick-btn:focus {{ outline: none; }}
  .pick-btn:focus-visible {{
    box-shadow: 0 0 0 2px var(--fg);
  }}
  .kbd {{
    font-family: var(--font-mono);
    font-size: 11px;
    padding: 1px 5px;
    border-radius: 5px;
    border: 1px solid currentColor;
    opacity: 0.65;
  }}
  .trial-footer {{
    margin-top: 12px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 10px;
    font-size: 12px;
    color: var(--fg-soft);
  }}

  /* Qualitative Follow-Up (strictly blinded, open layout) */
  .fu-section {{
    margin-top: 16px;
  }}
  .fu-qhead {{
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
    margin-bottom: 9px;
  }}
  .fu-qhead h3 {{
    margin: 0;
    font-size: 14px;
    font-weight: 600;
    color: var(--fg);
    letter-spacing: -0.015em;
  }}
  .fu-cap {{
    font-family: var(--font-mono);
    font-size: 11px;
    color: var(--fg-soft);
    white-space: nowrap;
  }}
  .fu-reasons {{
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
  }}
  .fu-reasons .chip {{
    white-space: normal;
    text-align: left;
    line-height: 1.3;
    padding: 8px 13px;
  }}
  .fu-note-wrap {{
    margin-top: 18px;
  }}
  .fu-textarea {{
    width: 100%;
    min-height: 68px;
    padding: 11px 14px;
    border-radius: var(--radius-btn);
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--fg);
    font-family: inherit;
    font-size: 14px;
    line-height: 1.45;
    resize: vertical;
  }}
  .fu-textarea:focus {{
    outline: none;
    border-color: var(--border-strong);
  }}
  .fu-char-row {{
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 6px;
    font-size: 12px;
    color: var(--fg-soft);
  }}
  .fu-actions {{
    display: flex;
    gap: 10px;
    margin-top: 18px;
    padding-bottom: 6px;
  }}
  .fu-actions .btn-solid {{
    flex: 1;
    min-height: 50px;
    font-size: 15px;
  }}

  /* Results — open typographic layout */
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
  .h2h-score strong {{ color: var(--fg); }}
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
    border-radius: var(--radius-card);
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

  /* Restrict hover styling strictly to fine-pointer hover-capable devices so touch
     browsers (especially iOS Safari) never leave sticky hover states between trials. */
  @media (hover: hover) and (pointer: fine) {{
    .icon-btn:hover {{ color: var(--fg); border-color: var(--border-strong); }}
    .btn-ghost:hover {{ color: var(--fg); background: var(--pill-bg); }}
    .btn-outline:hover {{ background: var(--pill-bg); }}
    .btn-solid:hover {{ opacity: 0.92; }}
    .chip:hover {{ border-color: var(--border-strong); }}
    .pick-btn:hover {{ border-color: var(--fg); background: var(--pill-bg); }}
    .link-btn:hover {{ color: var(--fg); }}
  }}

  @media (hover: none) and (pointer: coarse), (max-width: 768px) {{
    .kbd, .desktop-only {{ display: none !important; }}
  }}
  @media (max-width: 680px) {{
    :root {{
      --radius-card: 20px;
      --radius-btn: 16px;
    }}
    .page {{
      padding: max(12px, env(safe-area-inset-top)) max(16px, env(safe-area-inset-right)) max(16px, env(safe-area-inset-bottom)) max(16px, env(safe-area-inset-left));
    }}
    body.in-focused .page {{
      padding-top: max(8px, env(safe-area-inset-top));
      padding-left: max(12px, env(safe-area-inset-left));
      padding-right: max(12px, env(safe-area-inset-right));
    }}
    .topbar {{
      padding: 2px 0 6px;
      margin-bottom: 18px;
    }}
    .intro-lead {{ font-size: 24px; }}
    .intro-sub {{ font-size: 14.5px; }}
    .cta-block {{
      align-items: stretch;
      text-align: center;
      margin-top: 22px;
    }}
    .cta-block .btn-solid {{
      width: 100%;
      min-height: 52px;
      font-size: 16px;
    }}
    .pref-grid {{
      grid-template-columns: 1fr;
      gap: 14px;
      margin: 12px 0 6px;
    }}
    .chip {{
      min-height: 36px;
      padding: 7px 13px;
      font-size: 13px;
    }}
    .progress-bar-track {{ margin-bottom: 8px; }}
    .survey-prompt {{ font-size: 13.5px; margin-bottom: 6px; }}
    .trial-stage {{ gap: 8px; padding: 0 0 4px; }}
    .pair-grid {{ gap: 10px; }}
    .specimen-head {{ height: 30px; padding: 0 13px; font-size: 11px; }}
    .specimen-surface {{ padding: 8px 4px; }}
    .decision-wrap {{
      position: sticky;
      bottom: 0;
      z-index: 20;
      margin: auto -12px 0;
      padding: 14px 12px max(14px, env(safe-area-inset-bottom));
      background: linear-gradient(to top, var(--bg) 78%, transparent);
    }}
    .decision-bar {{
      grid-template-columns: repeat(3, minmax(0, 1fr));
      gap: 8px;
    }}
    .pick-btn {{ min-height: 52px; border-radius: var(--radius-btn); padding: 12px 6px; }}
    .fu-textarea {{ font-size: 16px; }}
    .actions-row {{ flex-direction: column; margin-top: 22px; }}
    .actions-row button {{ width: 100%; min-height: 48px; border-radius: var(--radius-btn); }}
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
  <section id="view-intro" class="open-section">
    <div class="intro-hero">
      <p class="intro-lead">
        Which text looks more natural to read?
      </p>
      <p class="intro-sub">
        Read short text pairs at your normal reading distance and choose <strong>Prefer A</strong>, <strong>Same</strong>, or <strong>Prefer B</strong>. If neither sample is meaningfully better at normal reading distance, please choose <strong>Same</strong> rather than guessing.
      </p>
      <p class="privacy-note">
        Anonymous — automatically records your selections, optional follow-up notes, active decision timing, zoom/undo interactions, and display scale (no personal identifiers).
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
      <span class="start-summary" id="session-preview">30 questions · ~3 min</span>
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
        <div class="pref-grid" style="margin-top:10px;">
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
        <span class="trial-step" id="trial-counter">1 / 24</span>
      </div>
      <span class="trial-context" id="trial-meta">—</span>
      <div class="top-actions">
        <button class="btn-pill" id="btn-zoom-toggle" title="Toggle crisp 2× pixel zoom">2×</button>
        <button class="btn-ghost" id="btn-finish-early" title="Finish &amp; submit completed trials">Done</button>
      </div>
    </div>
    <div class="progress-bar-track"><div class="progress-bar-fill" id="progress-fill"></div></div>

    <div class="trial-stage">
      <p class="survey-prompt">Compare at normal reading distance — choose <strong>Same</strong> if neither is meaningfully better</p>
      <div class="pair-grid" id="pair-grid">
        <div class="specimen-card" id="card-a">
          <div class="specimen-head">
            <span>Sample A</span>
            <span class="specimen-head-right">
              <span class="scale-pill" id="scale-note-a"></span>
            </span>
          </div>
          <div class="specimen-surface" id="surface-a">
            <canvas id="img-a" class="specimen-img" role="img" aria-label="Sample A text rendering"></canvas>
          </div>
        </div>

        <div class="specimen-card" id="card-b">
          <div class="specimen-head">
            <span>Sample B</span>
            <span class="specimen-head-right">
              <span class="scale-pill" id="scale-note-b"></span>
            </span>
          </div>
          <div class="specimen-surface" id="surface-b">
            <canvas id="img-b" class="specimen-img" role="img" aria-label="Sample B text rendering"></canvas>
          </div>
        </div>
      </div>
    </div>

    <div class="decision-wrap">
      <div class="decision-bar">
        <button type="button" class="pick-btn" id="pick-a">Prefer A <span class="kbd">A</span></button>
        <button type="button" class="pick-btn" id="pick-tie">Same <span class="kbd">T</span></button>
        <button type="button" class="pick-btn" id="pick-b">Prefer B <span class="kbd">B</span></button>
      </div>
    </div>

    <div class="trial-footer desktop-only">
      <span>Use the buttons below or press <strong>A</strong> / <strong>T</strong> (Same) / <strong>B</strong> · <strong>Backspace</strong> to undo</span>
      <span>Order and A/B placement are balanced and randomized.</span>
    </div>
  </section>

  <!-- =================================================================== -->
  <!-- VIEW 2A: BLINDED CHECKPOINT (OPTIONAL +12 BEFORE ANY UNBLINDING)    -->
  <!-- =================================================================== -->
  <section id="view-checkpoint" class="open-section hidden">
    <div class="intro-hero">
      <p class="intro-lead" id="cp-title">Session saved</p>
      <p class="intro-sub" id="cp-desc">
        Your anonymized responses are saved. Would you like to compare 12 more pairs while still blinded, or finish up and see your results?
      </p>
    </div>
    <div class="actions-row">
      <button class="btn-solid" id="btn-cp-more">Continue (+12 More)</button>
      <button class="btn-outline" id="btn-cp-finish">Finish &amp; see results</button>
    </div>
  </section>

  <!-- =================================================================== -->
  <!-- VIEW 2B: OPTIONAL BLINDED QUALITATIVE FOLLOW-UP INTRO               -->
  <!-- (Shown BEFORE revealing renderer identities; primary picks saved!)  -->
  <!-- =================================================================== -->
  <section id="view-followup-intro" class="open-section hidden">
    <div class="intro-hero">
      <p class="intro-lead">Quick optional follow-up</p>
      <p class="intro-sub" id="fu-intro-desc">
        Your preferences are already saved. Before revealing the results, would you share what stood out on a few of your choices?
      </p>
    </div>
    <div class="actions-row">
      <button class="btn-solid" id="btn-fu-start">Answer quick follow-up</button>
      <button class="btn-outline" id="btn-fu-skip">Skip to results</button>
    </div>
  </section>

  <!-- =================================================================== -->
  <!-- VIEW 2C: BLINDED QUALITATIVE FOLLOW-UP QUESTIONS                    -->
  <!-- =================================================================== -->
  <section id="view-followup" class="hidden">
    <div class="progress-head">
      <span class="trial-step" id="fu-counter">Follow-up 1 / 4</span>
      <span class="trial-context" id="fu-meta">—</span>
      <div class="top-actions">
        <button class="btn-ghost" id="btn-fu-skip-rest">Skip to results</button>
      </div>
    </div>
    <div class="progress-bar-track"><div class="progress-bar-fill" id="fu-progress-fill"></div></div>

    <div class="pair-grid" id="fu-pair-grid">
      <div class="specimen-card static-card" id="fu-card-a">
        <div class="specimen-head">
          <span>Sample A</span>
          <span class="picked-tag" id="fu-tag-a"></span>
        </div>
        <div class="specimen-surface" id="fu-surface-a">
          <canvas id="fu-img-a" class="specimen-img" role="img" aria-label="Sample A revisited"></canvas>
        </div>
      </div>

      <div class="specimen-card static-card" id="fu-card-b">
        <div class="specimen-head">
          <span>Sample B</span>
          <span class="picked-tag" id="fu-tag-b"></span>
        </div>
        <div class="specimen-surface" id="fu-surface-b">
          <canvas id="fu-img-b" class="specimen-img" role="img" aria-label="Sample B revisited"></canvas>
        </div>
      </div>
    </div>

    <div class="fu-section" id="fu-pref-section">
      <div class="fu-qhead">
        <h3 id="fu-pref-title">What made Sample A better?</h3>
        <span class="fu-cap" id="fu-pref-cap">Up to 3</span>
      </div>
      <div class="fu-reasons" id="fu-pref-chips"></div>
    </div>

    <div class="fu-section" id="fu-rej-section">
      <div class="fu-qhead">
        <h3 id="fu-rej-title">What made Sample B worse?</h3>
        <span class="fu-cap" id="fu-rej-cap">Up to 3</span>
      </div>
      <div class="fu-reasons" id="fu-rej-chips"></div>
    </div>

    <div class="fu-note-wrap">
      <div class="fu-char-row">
        <label for="fu-custom-text">Anything else you noticed? (optional)</label>
        <span class="fu-cap" id="fu-char-count">0 / 240</span>
      </div>
      <textarea id="fu-custom-text" class="fu-textarea" maxlength="240" placeholder="Optional note in your own words…"></textarea>
    </div>

    <div class="fu-actions">
      <button class="btn-solid" id="btn-fu-next">Next</button>
    </div>
  </section>

  <!-- =================================================================== -->
  <!-- VIEW 3: COMPLETION & UNBLINDED BREAKDOWN                            -->
  <!-- =================================================================== -->
  <section id="view-results" class="open-section hidden">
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
            <th>Active ms</th>
          </tr>
        </thead>
        <tbody id="trials-tbody"></tbody>
      </table>
      </div>
    </details>

    <div class="actions-row">
      <button class="btn-solid" id="btn-restart">New Survey</button>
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
const SCHEMA_VERSION = 'clearstem-public-eval-v2';
const STUDY_DESIGN_VERSION = 'v3.0';
const STIMULI_VERSION = 'v3';
const DEFAULT_TRIALS = 24;
const CONTINUE_TRIALS = 12;
const REPEAT_CHECKS = 3;
const IDENTICAL_CONTROLS = 3;
const MAX_REASONS_PER_Q = 3;
const MAX_CUSTOM_CHARS = 240;

const ARM_LABELS = {{
  stock: 'Stock (Unmodified)',
  auto: 'Unified Auto',
  v2: 'AutoNeedV2',
  tie: 'No preference',
}};

// Balanced predefined attribution reasons (covering weight, sharpness, smoothness,
// readability, character definition, fine-detail preservation, visual comfort, aesthetics).
const PREFERRED_REASONS = [
  {{ id: 'better_weight', label: 'More natural weight' }},
  {{ id: 'sharper_edges', label: 'Sharper, crisper edges' }},
  {{ id: 'smoother_rendering', label: 'Smoother curves & strokes' }},
  {{ id: 'easier_to_read', label: 'Easier to read smoothly' }},
  {{ id: 'clearer_characters', label: 'Clearer character definition' }},
  {{ id: 'better_fine_detail', label: 'Better fine detail & open spaces' }},
  {{ id: 'more_comfortable', label: 'More visually comfortable' }},
  {{ id: 'better_aesthetics', label: 'More pleasing overall look' }},
];

const REJECTED_REASONS = [
  {{ id: 'too_thin_light', label: 'Too thin or faint' }},
  {{ id: 'too_heavy_dark', label: 'Too heavy or dark' }},
  {{ id: 'too_soft_blurry', label: 'Too soft or blurry' }},
  {{ id: 'too_harsh_jagged', label: 'Too harsh or jagged' }},
  {{ id: 'harder_to_read', label: 'Harder to read smoothly' }},
  {{ id: 'muddier_characters', label: 'Less distinct characters' }},
  {{ id: 'lost_fine_detail', label: 'Lost fine detail / tighter spaces' }},
  {{ id: 'less_comfortable', label: 'Less visually comfortable' }},
];

const ESCAPE_REASONS = [
  {{ id: 'not_sure', label: 'Not sure' }},
  {{ id: 'no_meaningful_diff', label: 'No meaningful difference' }},
];
const ESCAPE_IDS = new Set(['not_sure', 'no_meaningful_diff']);

const QUEUE_KEY = 'clearstem_public_eval_queue_v2';
const API_ENDPOINT = '/api/submit';

function track(name, data) {{
  window.ClearstemTelemetry && window.ClearstemTelemetry.track(name, data);
}}
function bucketMs(ms) {{
  if (ms < 1000) return '<1s';
  if (ms < 3000) return '1-3s';
  if (ms < 8000) return '3-8s';
  return '8s+';
}}

// Visibility-gated high-resolution active stopwatch (excludes hidden/background tab time)
function createActiveStopwatch() {{
  return {{
    running: false,
    visible: document.visibilityState === 'visible',
    accumMs: 0,
    hiddenAccumMs: 0,
    segStartMs: 0,
    hiddenStartMs: 0,
    start() {{
      const now = performance.now();
      this.running = true;
      this.visible = document.visibilityState === 'visible';
      this.accumMs = 0;
      this.hiddenAccumMs = 0;
      this.segStartMs = this.visible ? now : 0;
      this.hiddenStartMs = this.visible ? 0 : now;
    }},
    resume() {{
      if (this.running) return;
      const now = performance.now();
      this.running = true;
      this.visible = document.visibilityState === 'visible';
      this.segStartMs = this.visible ? now : 0;
      this.hiddenStartMs = this.visible ? 0 : now;
    }},
    pause() {{
      if (!this.running) return;
      const now = performance.now();
      if (this.visible && this.segStartMs > 0) this.accumMs += Math.max(0, now - this.segStartMs);
      if (!this.visible && this.hiddenStartMs > 0) this.hiddenAccumMs += Math.max(0, now - this.hiddenStartMs);
      this.running = false;
      this.segStartMs = 0;
      this.hiddenStartMs = 0;
    }},
    onVisibilityChange(isVisible) {{
      if (!this.running) return;
      const now = performance.now();
      if (isVisible && !this.visible) {{
        if (this.hiddenStartMs > 0) this.hiddenAccumMs += Math.max(0, now - this.hiddenStartMs);
        this.hiddenStartMs = 0;
        this.segStartMs = now;
        this.visible = true;
      }} else if (!isVisible && this.visible) {{
        if (this.segStartMs > 0) this.accumMs += Math.max(0, now - this.segStartMs);
        this.segStartMs = 0;
        this.hiddenStartMs = now;
        this.visible = false;
      }}
    }},
    activeMs() {{
      const now = performance.now();
      let total = this.accumMs;
      if (this.running && this.visible && this.segStartMs > 0) {{
        total += Math.max(0, now - this.segStartMs);
      }}
      return Math.round(total);
    }},
    hiddenMs() {{
      const now = performance.now();
      let total = this.hiddenAccumMs;
      if (this.running && !this.visible && this.hiddenStartMs > 0) {{
        total += Math.max(0, now - this.hiddenStartMs);
      }}
      return Math.round(total);
    }},
  }};
}}

const sessionClock = createActiveStopwatch();
const trialClock = createActiveStopwatch();
const loupeClock = createActiveStopwatch();
const followupClock = createActiveStopwatch();
const followupItemClock = createActiveStopwatch();
const ALL_CLOCKS = [sessionClock, trialClock, loupeClock, followupClock, followupItemClock];

document.addEventListener('visibilitychange', () => {{
  const vis = document.visibilityState === 'visible';
  for (const c of ALL_CLOCKS) c.onVisibilityChange(vis);
}});

const state = {{
  prefs: {{ language: 'all', scale: 'auto', theme: 'both' }},
  profile: {{ primary_languages: [], role: 'unspecified' }},
  sessionId: '',
  completedPrimary: false,
  revealed: false,
  extendedRounds: 0,
  plannedTotal: DEFAULT_TRIALS,
  trials: [],
  idx: 0,
  answers: [],
  undonePicksByKey: new Map(),
  loupe2x: false,
  loupeUsedThisTrial: false,
  loupeTogglesThisTrial: 0,
  undoCount: 0,
  changedDecisionCount: 0,
  trialReady: false,
  isAdvancing: false,
  renderToken: 0,
  seenPairKeys: new Set(),
  currentImgs: {{ a: null, b: null, fuA: null, fuB: null }},
  // Qualitative follow-up state (strictly blinded until finished/skipped)
  followupOffered: false,
  followupOfferedCount: 0,
  followupStatus: 'not_offered',
  followupQueue: [],
  followupIdx: 0,
  followupResults: [],
  fuSelectedPref: [],
  fuSelectedRej: [],
  fuPrefOrder: [],
  fuRejOrder: [],
  lastPayload: null,
}};

const $ = (id) => document.getElementById(id);
const decodedImgCache = new Map();

function loadDecodedImage(url) {{
  if (!url) return Promise.resolve(null);
  const existing = decodedImgCache.get(url);
  if (existing) return existing;
  const p = new Promise((resolve) => {{
    const im = new Image();
    im.decoding = 'async';
    let settled = false;
    const done = () => {{
      if (settled) return;
      settled = true;
      resolve(im);
    }};
    const afterLoad = () => {{
      if (typeof im.decode === 'function') {{
        im.decode().then(done).catch(done);
      }} else {{
        done();
      }}
    }};
    im.onload = afterLoad;
    im.onerror = () => {{
      if (!settled) {{
        settled = true;
        resolve(null);
      }}
    }};
    im.src = url;
    if (im.complete && im.naturalWidth > 0) afterLoad();
  }});
  decodedImgCache.set(url, p);
  return p;
}}

function preloadUrl(url) {{
  if (!url || decodedImgCache.has(url)) return;
  loadDecodedImage(url);
}}

function preloadUpcomingTrials(startIdx, count = 3) {{
  for (let i = startIdx; i < Math.min(state.trials.length, startIdx + count); i++) {{
    const t = state.trials[i];
    if (!t) continue;
    preloadUrl(t.cell.imgs[t.left_arm]);
    preloadUrl(t.cell.imgs[t.right_arm]);
  }}
}}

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
  if (info.dpr >= 1.45) {{
    if (cell.scale === '2x') return 'native_2x_desktop';
    return 'cross_scale_inspection';
  }}
  if (cell.scale === '1x') return 'native_1x_desktop';
  return 'cross_scale_inspection';
}}

function resolveAutoScale(info) {{
  if (info.is_mobile_3x) return '3x_mobile';
  if (info.dpr >= 2.6) return '3x_mobile';
  if (info.dpr >= 1.45) return '2x';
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
    if (scale === 'auto') return c.scale === autoScale;
    if (scale === '3x_mobile') return c.scale === '3x_mobile' || c.scale === '3x';
    if (scale !== 'all' && c.scale !== scale) return false;
    return true;
  }});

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

function buildBalancedTrials(maxTrials = DEFAULT_TRIALS, excludeSeen = false, includeRepeats = false) {{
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
      buckets[ptype].push({{
        cell: c,
        pair_type: ptype,
        pkey,
        arm1: a1,
        arm2: a2,
      }});
    }}
  }}

  for (const k of Object.keys(buckets)) buckets[k] = shuffle(buckets[k]);

  const target = Math.min(
    maxTrials,
    buckets.stock_vs_auto.length + buckets.stock_vs_v2.length + buckets.auto_vs_v2.length
  );
  const chosenByPair = {{ stock_vs_auto: [], stock_vs_v2: [], auto_vs_v2: [] }};
  const keys = ['stock_vs_auto', 'stock_vs_v2', 'auto_vs_v2'];
  let totalPicked = 0;
  let safety = 0;
  while (totalPicked < target && safety < 400) {{
    let added = false;
    for (const k of keys) {{
      if (totalPicked < target && buckets[k].length > 0) {{
        chosenByPair[k].push(buckets[k].pop());
        totalPicked++;
        added = true;
      }}
    }}
    if (!added) break;
    safety++;
  }}

  // Counterbalance A/B placement EXACTLY within each renderer pairing:
  // for 8 comparisons of a pairing, each renderer appears as Sample A 4 times and Sample B 4 times
  // (and 2A/2B for 4 comparisons in a +12 continuation round).
  const primary = [];
  for (const k of keys) {{
    const arr = chosenByPair[k];
    const n = arr.length;
    const swaps = [];
    const half = Math.floor(n / 2);
    for (let i = 0; i < half; i++) {{
      swaps.push(false);
      swaps.push(true);
    }}
    if (n % 2 === 1) swaps.push(randBit());
    const shuffledSwaps = shuffle(swaps);
    for (let i = 0; i < n; i++) {{
      const item = arr[i];
      const swap = shuffledSwaps[i];
      primary.push({{
        cell: item.cell,
        pair_type: item.pair_type,
        pkey: item.pkey,
        left_arm: swap ? item.arm2 : item.arm1,
        right_arm: swap ? item.arm1 : item.arm2,
        is_repeat_check: false,
        has_repeat_check: false,
        is_identical_control: false,
        repeat_group_id: '',
      }});
    }}
  }}

  const ordered = shuffle(primary);
  if (!includeRepeats || ordered.length < 12) return ordered;

  // 1) Select 3 hidden reversed-position consistency checks (1 per renderer pairing).
  // Ensure originals appear in the first half so each reversed repeat is separated by >= 6 trials.
  const earlyLimit = Math.max(6, Math.min(ordered.length - 6, Math.floor(ordered.length * 0.58)));
  for (const k of keys) {{
    const hasInEarly = ordered.slice(0, earlyLimit).some((t) => t.pair_type === k);
    if (!hasInEarly) {{
      const lateIdx = ordered.findIndex((t, idx) => idx >= earlyLimit && t.pair_type === k);
      if (lateIdx >= 0) {{
        const swapIdx = randUint32() % earlyLimit;
        [ordered[swapIdx], ordered[lateIdx]] = [ordered[lateIdx], ordered[swapIdx]];
      }}
    }}
  }}

  const repeatClones = [];
  const usedRepeatCells = new Set();
  const usedRepeatThemes = new Set();
  for (const k of shuffle(keys)) {{
    const earlyCandidates = ordered
      .map((t, idx) => ({{ t, idx }}))
      .filter((x) => x.idx < earlyLimit && x.t.pair_type === k && !x.t.has_repeat_check);
    if (earlyCandidates.length === 0) continue;
    const pool = shuffle(earlyCandidates);
    const chosen =
      pool.find((x) => !usedRepeatCells.has(x.t.cell.id) && !usedRepeatThemes.has(x.t.cell.theme)) ||
      pool.find((x) => !usedRepeatCells.has(x.t.cell.id)) ||
      pool[0];
    chosen.t.has_repeat_check = true;
    chosen.t.repeat_group_id = chosen.t.pkey;
    usedRepeatCells.add(chosen.t.cell.id);
    usedRepeatThemes.add(chosen.t.cell.theme);
    repeatClones.push({{
      cell: chosen.t.cell,
      pair_type: chosen.t.pair_type,
      pkey: chosen.t.pkey,
      left_arm: chosen.t.right_arm,
      right_arm: chosen.t.left_arm,
      is_repeat_check: true,
      has_repeat_check: false,
      is_identical_control: false,
      repeat_group_id: chosen.t.pkey,
    }});
  }}

  // Insert each reversed repeat into the second half separated from its original by >= 6 trials
  // and non-adjacent to other repeats.
  for (const clone of shuffle(repeatClones)) {{
    const origIdx = ordered.findIndex((t) => !t.is_repeat_check && t.repeat_group_id === clone.repeat_group_id);
    const minPos = Math.min(ordered.length, Math.max(origIdx + 7, Math.floor(ordered.length * 0.55)));
    const validSlots = [];
    for (let pos = minPos; pos <= ordered.length; pos++) {{
      const prevIsCtrl = pos > 0 && (ordered[pos - 1].is_repeat_check || ordered[pos - 1].is_identical_control);
      const nextIsCtrl = pos < ordered.length && (ordered[pos].is_repeat_check || ordered[pos].is_identical_control);
      if (!prevIsCtrl && !nextIsCtrl) validSlots.push(pos);
    }}
    let insertAt = ordered.length;
    if (validSlots.length > 0) {{
      insertAt = validSlots[randUint32() % validSlots.length];
    }} else {{
      const fallbackMin = Math.min(ordered.length, origIdx + 5);
      insertAt = fallbackMin + (randUint32() % Math.max(1, ordered.length - fallbackMin + 1));
    }}
    ordered.splice(insertAt, 0, clone);
  }}

  // 2) Select 3 hidden identical-image perceptual controls (1 each of stock, auto, v2),
  // separate from the reversed-position consistency checks and excluded from renderer stats.
  const controlArms = shuffle(['stock', 'auto', 'v2']);
  const cellPool = shuffle(cells.slice());
  const usedControlCells = new Set();
  const usedControlThemes = new Set();
  const identicalControls = [];
  for (const arm of controlArms) {{
    const chosenCell =
      cellPool.find((c) => !usedControlCells.has(c.id) && !usedRepeatCells.has(c.id) && !usedControlThemes.has(c.theme)) ||
      cellPool.find((c) => !usedControlCells.has(c.id) && !usedRepeatCells.has(c.id)) ||
      cellPool.find((c) => !usedControlCells.has(c.id)) ||
      cellPool[0];
    if (!chosenCell) continue;
    usedControlCells.add(chosenCell.id);
    usedControlThemes.add(chosenCell.theme);
    identicalControls.push({{
      cell: chosenCell,
      pair_type: 'identical_control',
      pkey: `${{chosenCell.id}}::identical_control::${{arm}}`,
      left_arm: arm,
      right_arm: arm,
      is_repeat_check: false,
      has_repeat_check: false,
      is_identical_control: true,
      repeat_group_id: '',
    }});
  }}

  // Spread the 3 identical-image controls across early, middle, and late thirds of the session,
  // avoiding adjacency to other hidden checks or the exact same specimen cell.
  const thirds = [
    [2, Math.max(3, Math.floor(ordered.length / 3))],
    [Math.floor(ordered.length / 3) + 1, Math.max(4, Math.floor((2 * ordered.length) / 3))],
    [Math.floor((2 * ordered.length) / 3) + 1, ordered.length],
  ];
  const isCleanControlSlot = (pos, cellId) => {{
    const prev = pos > 0 ? ordered[pos - 1] : null;
    const next = pos < ordered.length ? ordered[pos] : null;
    const adjCtrl =
      (prev && (prev.is_repeat_check || prev.is_identical_control)) ||
      (next && (next.is_repeat_check || next.is_identical_control));
    const adjSameCell =
      (prev && prev.cell.id === cellId) || (next && next.cell.id === cellId);
    return !adjCtrl && !adjSameCell;
  }};
  for (let i = 0; i < identicalControls.length; i++) {{
    const ctrl = identicalControls[i];
    const [lo, hi] = thirds[i] || [2, ordered.length];
    const slots = [];
    for (let pos = Math.min(lo, ordered.length); pos <= Math.min(hi, ordered.length); pos++) {{
      if (isCleanControlSlot(pos, ctrl.cell.id)) slots.push(pos);
    }}
    let insertAt;
    if (slots.length > 0) {{
      insertAt = slots[randUint32() % slots.length];
    }} else {{
      const allClean = [];
      for (let pos = 1; pos <= ordered.length; pos++) {{
        if (isCleanControlSlot(pos, ctrl.cell.id)) allClean.push(pos);
      }}
      if (allClean.length > 0) {{
        const target = Math.min(ordered.length, Math.floor((lo + hi) / 2));
        allClean.sort((a, b) => Math.abs(a - target) - Math.abs(b - target));
        insertAt = allClean[0];
      }} else {{
        const clampedLo = Math.min(lo, ordered.length);
        const clampedHi = Math.min(hi, ordered.length);
        insertAt = clampedLo + (randUint32() % Math.max(1, clampedHi - clampedLo + 1));
      }}
    }}
    ordered.splice(insertAt, 0, ctrl);
  }}

  return ordered;
}}

function updateSessionPreview() {{
  const cells = getFilteredCells();
  const totalAvail = cells.length * 3;
  const primaryPlanned = Math.min(DEFAULT_TRIALS, totalAvail);
  const planned = primaryPlanned + (primaryPlanned >= 12 ? REPEAT_CHECKS + IDENTICAL_CONTROLS : 0);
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
  const mins = Math.max(1, Math.round((planned * 5.5) / 60));
  const timeTxt = planned <= 12 ? `~${{Math.max(45, planned * 5)}}s` : `~${{mins}} min`;
  $('session-preview').textContent = `${{planned}} questions · ${{scaleDesc}} · ${{timeTxt}}`;
}}

function getDprCssQuantum(dpr) {{
  // Smallest integer CSS pixel step `q` such that `q * dpr` is an exact integer
  // device pixel. Eliminates Blink/WebKit 1/64-px LayoutUnit quantization that
  // would otherwise trigger compositor bilinear resampling on fractional DPRs
  // (e.g., 1.25x -> q=4, 1.5x -> q=2, 1.75x -> q=4, 1.8x -> q=5, 2.5x -> q=2).
  for (let q = 1; q <= 12; q++) {{
    if (Math.abs(q * dpr - Math.round(q * dpr)) < 0.005) return q;
  }}
  return null;
}}

function findIntegerDeviceShift(coordCss, dpr) {{
  const frac0 = Math.abs(coordCss * dpr - Math.round(coordCss * dpr));
  if (frac0 < 0.005) return 0;
  const q = getDprCssQuantum(dpr);
  if (q !== null) {{
    // Snap to the nearest exact integer multiple of `q` CSS pixels so the shift
    // is exact in 1/64-px LayoutUnits and lands on an exact integer device pixel.
    const targetCss = Math.round(coordCss / q) * q;
    return targetCss - coordCss;
  }}
  const rawShift = (Math.round(coordCss * dpr) - coordCss * dpr) / dpr;
  return Math.round(rawShift * 64) / 64;
}}

function computeDisplaySize(cell, useLoupe) {{
  const info = getDisplayInfo();
  const dpr = info.dpr;
  const isInt = info.is_integer_dpr;
  const d = isInt ? Math.max(1, Math.round(dpr)) : dpr;
  const mult = useLoupe ? 2 : 1;
  const q = getDprCssQuantum(dpr);

  // Choose an exact integer physical-pixel magnification `devMult` so the
  // specimen PNG is never fractionally resampled by the browser compositor.
  let devMult = mult;
  let note = '';

  if (cell.scale === '1x' && isInt && d === 3) {{
    devMult = 2 * mult;
    note = mult === 2 ? '2× Loupe' : 'Low-res inspection';
  }} else if (cell.scale === '1x' && isInt && d >= 2) {{
    devMult = d * mult;
    note = mult === 2 ? '2× Loupe' : '';
  }} else {{
    devMult = mult;
    const cls = classifyTrialInspection(cell, info);
    if (mult === 2) note = '2× Loupe';
    else if (cls === 'mobile_lowres_inspection') note = 'Low-res inspection';
  }}

  const scaledW = cell.w * devMult;
  const scaledH = cell.h * devMult;
  let padW = scaledW;
  let padH = scaledH;
  let cssW = scaledW;
  let cssH = scaledH;

  if (q !== null) {{
    // Pad backing canvas by 0..(devStep - 1) solid background pixels so CSS dimensions
    // are EXACT integer multiples of `q` and backing pixels map 1:1 to physical pixels
    // on both integer (1x/2x/3x) and fractional (1.25x/1.5x/1.75x/1.8x/2.5x) displays.
    const devStep = Math.round(q * dpr);
    padW = Math.ceil(scaledW / devStep) * devStep;
    padH = Math.ceil(scaledH / devStep) * devStep;
    cssW = Math.round(padW / dpr);
    cssH = Math.round(padH / dpr);
  }} else {{
    padW = scaledW;
    padH = scaledH;
    cssW = Math.round((scaledW / dpr) * 64) / 64;
    cssH = Math.round((scaledH / dpr) * 64) / 64;
  }}

  return {{
    scaledW,
    scaledH,
    padW,
    padH,
    cssW,
    cssH,
    note,
  }};
}}

function snapCanvasToDevicePixels(canvasEl) {{
  if (!canvasEl) return;
  canvasEl.style.transform = '';
  const info = getDisplayInfo();
  const rect = canvasEl.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return;
  // Snap canvas origin to exact integer physical device pixels via 2D translate
  // (avoids 3D layer promotion and works across integer & fractional DPRs).
  const dx = findIntegerDeviceShift(rect.left, info.dpr);
  const dy = findIntegerDeviceShift(rect.top, info.dpr);
  if (Math.abs(dx) > 0.0005 || Math.abs(dy) > 0.0005) {{
    canvasEl.style.transform = `translate(${{dx}}px, ${{dy}}px)`;
  }}
}}

function renderSpecimenToCanvas(canvasEl, img, cell, sz) {{
  if (!canvasEl || !cell) return;
  canvasEl.width = sz.padW;
  canvasEl.height = sz.padH;
  canvasEl.style.width = sz.cssW + 'px';
  canvasEl.style.height = sz.cssH + 'px';
  const ctx = canvasEl.getContext('2d', {{ alpha: false }});
  if (!ctx) return;
  ctx.imageSmoothingEnabled = false;
  ctx.fillStyle = cell.theme === 'dark' ? '#0a0a0a' : '#ffffff';
  ctx.fillRect(0, 0, sz.padW, sz.padH);
  if (img && img.naturalWidth > 0) {{
    ctx.drawImage(img, 0, 0, sz.scaledW, sz.scaledH);
  }}
}}

function sizeSpecimenPair(cell, imgAId, imgBId, surfAId, surfBId, useLoupe, imA, imB) {{
  const sz = computeDisplaySize(cell, useLoupe);
  const availW = Math.max(240, ($(surfAId).clientWidth || window.innerWidth) - 8);
  const isWide = sz.cssW > availW + 12;
  const pairs = [
    [imgAId, surfAId, imA],
    [imgBId, surfBId, imB],
  ];
  for (const [imgId, surfId, im] of pairs) {{
    const el = $(imgId);
    $(surfId).classList.toggle('is-wide', isWide);
    renderSpecimenToCanvas(el, im, cell, sz);
  }}
  snapCanvasToDevicePixels($(imgAId));
  snapCanvasToDevicePixels($(imgBId));
  return {{ sz, isWide }};
}}

function applyCurrentSpecimenSizing() {{
  if (!$('view-trial').classList.contains('hidden')) {{
    const t = state.trials[state.idx];
    if (t) {{
      const {{ sz, isWide }} = sizeSpecimenPair(
        t.cell,
        'img-a',
        'img-b',
        'surface-a',
        'surface-b',
        state.loupe2x,
        state.currentImgs.a,
        state.currentImgs.b
      );
      const pill = sz.note + (isWide ? (sz.note ? ' · swipe ↔' : 'swipe ↔') : '');
      $('scale-note-a').textContent = pill;
      $('scale-note-b').textContent = pill;
      const zb = $('btn-zoom-toggle');
      if (zb) {{
        zb.textContent = state.loupe2x ? '1×' : '2×';
        zb.classList.toggle('active', state.loupe2x);
      }}
    }}
  }}
  if (!$('view-followup').classList.contains('hidden')) {{
    const ans = state.followupQueue[state.followupIdx];
    if (ans && ans._cell) {{
      sizeSpecimenPair(
        ans._cell,
        'fu-img-a',
        'fu-img-b',
        'fu-surface-a',
        'fu-surface-b',
        false,
        state.currentImgs.fuA,
        state.currentImgs.fuB
      );
    }}
  }}
}}

function updateDisplayBanner() {{
  const info = getDisplayInfo();
  const osLabel = {{ macos: 'macOS', windows: 'Windows', linux: 'Linux', ios: 'iOS', android: 'Android', other: 'Desktop' }}[info.os_family];
  $('display-badge').textContent = `${{osLabel}} · ${{info.dpr}}× DPR`;

  const banner = $('fractional-banner');
  if (!info.is_integer_dpr) {{
    const exactQuantum = getDprCssQuantum(info.dpr) !== null;
    banner.textContent = exactQuantum
      ? `Display scaling ${{info.dpr}}× detected — specimens are aligned 1:1 to physical display pixels with zero resampling.`
      : `Display scaling ${{info.dpr}}× detected. Specimens are sized for crisp bitmap presentation; your display DPR is recorded anonymously for accurate analysis.`;
    banner.classList.remove('hidden');
  }} else {{
    banner.classList.add('hidden');
  }}
  applyCurrentSpecimenSizing();
  updateSessionPreview();
}}

function waitTwoFrames() {{
  return new Promise((resolve) => {{
    requestAnimationFrame(() => requestAnimationFrame(resolve));
  }});
}}

async function renderTrial(animate = true) {{
  const t = state.trials[state.idx];
  if (!t) return;
  const token = ++state.renderToken;
  state.trialReady = false;
  state.isAdvancing = false;
  trialClock.pause();
  loupeClock.pause();
  state.loupe2x = false;
  state.loupeUsedThisTrial = false;
  state.loupeTogglesThisTrial = 0;

  if (document.activeElement && typeof document.activeElement.blur === 'function') {{
    document.activeElement.blur();
  }}

  const info = getDisplayInfo();
  const pt = Math.round((t.cell.ppem / Math.max(1, info.dpr)) * 10) / 10;
  $('trial-counter').textContent = `${{state.idx + 1}} / ${{state.trials.length}}`;
  $('trial-meta').textContent = `${{t.cell.language}} · ${{t.cell.typeface}} · ${{pt}}pt`;
  $('progress-fill').style.width = `${{((state.idx + 1) / state.trials.length) * 100}}%`;
  $('btn-back').disabled = state.idx === 0 || state.answers.length === 0;

  const themeClass = t.cell.theme === 'dark' ? 'dark' : 'light';
  $('surface-a').className = 'specimen-surface ' + themeClass;
  $('surface-b').className = 'specimen-surface ' + themeClass;

  // Start decoding both images in parallel & preload next 3 trials
  preloadUpcomingTrials(state.idx + 1, 3);
  const [imA, imB] = await Promise.all([
    loadDecodedImage(t.cell.imgs[t.left_arm]),
    loadDecodedImage(t.cell.imgs[t.right_arm]),
  ]);
  if (token !== state.renderToken) return;

  state.currentImgs.a = imA;
  state.currentImgs.b = imB;
  applyCurrentSpecimenSizing();

  if (animate) {{
    const pg = $('pair-grid');
    pg.classList.remove('entering');
    void pg.offsetWidth;
    pg.classList.add('entering');
  }}

  // Snap to exact integer device pixels after layout settles, then start precision timer
  await waitTwoFrames();
  if (token !== state.renderToken) return;
  snapCanvasToDevicePixels($('img-a'));
  snapCanvasToDevicePixels($('img-b'));
  loupeClock.start();
  loupeClock.pause();
  trialClock.start();
  state.trialReady = true;
}}

function goBackOneTrial() {{
  if (state.isAdvancing || state.idx <= 0 || state.answers.length === 0) return;
  trialClock.pause();
  loupeClock.pause();
  const fromTrial = state.idx + 1;
  const prev = state.answers.pop();
  state.undoCount++;
  if (prev) {{
    const tPrev = state.trials[state.idx - 1];
    if (tPrev) {{
      if (!tPrev.is_repeat_check && !tPrev.is_identical_control) state.seenPairKeys.delete(tPrev.pkey);
      const kind = tPrev.is_identical_control ? 'ctrl' : tPrev.is_repeat_check ? 'rep' : 'pri';
      const undoKey = `${{tPrev.pkey}}::${{kind}}`;
      state.undonePicksByKey.set(undoKey, prev.pick_arm);
    }}
  }}
  state.idx = Math.max(0, state.idx - 1);
  track('study_undo', {{ from_trial: fromTrial, undo_count: state.undoCount }});
  renderTrial(true);
}}

function recordPick(side, inputMethod = 'button') {{
  if (state.isAdvancing || !state.trialReady) return;
  const t = state.trials[state.idx];
  if (!t) return;
  state.isAdvancing = true;
  state.trialReady = false;

  if (document.activeElement && typeof document.activeElement.blur === 'function') {{
    document.activeElement.blur();
  }}

  trialClock.pause();
  loupeClock.pause();
  const activeMs = trialClock.activeMs();
  const hiddenMs = trialClock.hiddenMs();
  const loupeActiveMs = loupeClock.activeMs();

  const info = getDisplayInfo();
  const pickArm = side === 'A' ? t.left_arm : side === 'B' ? t.right_arm : 'tie';
  const inspClass = classifyTrialInspection(t.cell, info);
  const kind = t.is_identical_control ? 'ctrl' : t.is_repeat_check ? 'rep' : 'pri';
  const undoKey = `${{t.pkey}}::${{kind}}`;
  const priorArm = state.undonePicksByKey.get(undoKey) || '';
  const wasUndone = Boolean(priorArm);
  const changedDecision = Boolean(priorArm && priorArm !== pickArm);
  if (changedDecision) state.changedDecisionCount++;

  if (!t.is_repeat_check && !t.is_identical_control) state.seenPairKeys.add(t.pkey);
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
    stimuli_version: STIMULI_VERSION,
    is_repeat_check: Boolean(t.is_repeat_check),
    has_repeat_check: Boolean(t.has_repeat_check),
    is_identical_control: Boolean(t.is_identical_control),
    repeat_group_id: t.repeat_group_id || '',
    used_loupe: Boolean(state.loupeUsedThisTrial),
    loupe_toggles: state.loupeTogglesThisTrial,
    loupe_active_ms: loupeActiveMs,
    was_undone_and_revisited: wasUndone,
    decision_changed: changedDecision,
    prior_pick_arm: priorArm,
    input_method: inputMethod,
    theme: t.cell.theme,
    pair_type: t.pair_type,
    left_arm: t.left_arm,
    right_arm: t.right_arm,
    pick_side: side,
    pick_arm: pickArm,
    note_tag: '',
    response_ms: activeMs,
    hidden_ms: hiddenMs,
    _cell: t.cell,
    _pkey: t.pkey,
  }});

  track('study_pick', {{
    trial_num: state.idx + 1,
    stimuli_version: STIMULI_VERSION,
    inspection_class: inspClass,
    language: t.cell.language,
    typeface: t.cell.typeface,
    scale: t.cell.scale,
    theme: t.cell.theme,
    used_loupe: Boolean(state.loupeUsedThisTrial),
    input_method: inputMethod,
    is_tie: side === 'tie',
    decision_changed: changedDecision,
    response_bucket: bucketMs(activeMs),
  }});

  // Uniform brief transition delay across Prefer A, Same, and Prefer B
  const delayMs = 90;
  setTimeout(() => {{
    state.idx++;
    if (state.idx >= state.trials.length) {{
      state.isAdvancing = false;
      onPrimaryTrialsFinished(true);
    }} else {{
      renderTrial(true);
    }}
  }}, delayMs);
}}

// ============================================================================
// Blinded Qualitative Follow-Up Selection (3-5 representative comparisons)
// ============================================================================
function selectFollowupCandidates(answers) {{
  if (answers.length < 3) return [];
  const target = Math.min(4, Math.max(3, Math.round(answers.length / 6)));
  const chosen = [];
  const usedCellIds = new Set();
  const usedIdx = new Set();

  function pickOne(filterFn) {{
    // Prefer unseen cells first for diversity across typefaces/languages/polarity
    const pool = shuffle(answers.filter((a) => !usedIdx.has(a.trial_idx) && filterFn(a)));
    const fresh = pool.find((a) => !usedCellIds.has(a.cell_id)) || pool[0];
    if (!fresh) return false;
    chosen.push(fresh);
    usedIdx.add(fresh.trial_idx);
    usedCellIds.add(fresh.cell_id);
    return true;
  }}

  // 1. Prioritize at least 1 Stock win (crucial for understanding why Stock wins!)
  pickOne((a) => a.pick_arm === 'stock');
  // 2. Prioritize at least 1 AutoNeedV2 win & 1 Unified Auto win
  pickOne((a) => a.pick_arm === 'v2' && a.pair_type === 'stock_vs_v2') || pickOne((a) => a.pick_arm === 'v2');
  pickOne((a) => a.pick_arm === 'auto' && a.pair_type === 'stock_vs_auto') || pickOne((a) => a.pick_arm === 'auto');
  // 3. Include an Auto vs V2 decided comparison or a 2nd Stock win if available
  if (chosen.length < target) {{
    pickOne((a) => a.pair_type === 'auto_vs_v2' && a.pick_arm !== 'tie') ||
      pickOne((a) => a.pick_arm === 'stock');
  }}
  // 4. Fill up to target (up to 5 if diverse Stock + enhanced wins exist)
  while (chosen.length < target) {{
    if (!pickOne((a) => a.pick_arm !== 'tie') && !pickOne(() => true)) break;
  }}
  // If we have 4 and another distinct Stock win exists (e.g. different language/theme), allow up to 5
  if (chosen.length === 4 && answers.length >= 20) {{
    const chosenLangs = new Set(chosen.map((a) => a.language));
    pickOne((a) => a.pick_arm === 'stock' && !chosenLangs.has(a.language));
  }}
  return shuffle(chosen);
}}

function renderReasonChips(containerId, capId, reasonsOrder, selectedArr) {{
  const container = $(containerId);
  container.innerHTML = '';
  const hasEscape = selectedArr.some((id) => ESCAPE_IDS.has(id));
  const atCap = !hasEscape && selectedArr.length >= MAX_REASONS_PER_Q;
  $(capId).textContent = hasEscape
    ? '1 selected'
    : selectedArr.length > 0
    ? `${{selectedArr.length}} / ${{MAX_REASONS_PER_Q}}`
    : `Up to ${{MAX_REASONS_PER_Q}}`;

  for (const r of reasonsOrder) {{
    const btn = document.createElement('button');
    btn.type = 'button';
    const isEsc = ESCAPE_IDS.has(r.id);
    const active = selectedArr.includes(r.id);
    btn.className = 'chip' + (isEsc ? ' muted-chip' : '') + (active ? ' active' : '') + (!active && atCap && !isEsc ? ' disabled-cap' : '');
    btn.textContent = r.label;
    btn.addEventListener('click', () => {{
      if (active) {{
        const i = selectedArr.indexOf(r.id);
        if (i >= 0) selectedArr.splice(i, 1);
      }} else if (isEsc) {{
        selectedArr.length = 0;
        selectedArr.push(r.id);
      }} else {{
        // Remove escape option if selecting a substantive reason
        for (let i = selectedArr.length - 1; i >= 0; i--) {{
          if (ESCAPE_IDS.has(selectedArr[i])) selectedArr.splice(i, 1);
        }}
        if (selectedArr.length >= MAX_REASONS_PER_Q) return;
        selectedArr.push(r.id);
      }}
      renderReasonChips(containerId, capId, reasonsOrder, selectedArr);
    }});
    container.appendChild(btn);
  }}
}}

async function renderFollowupItem() {{
  const ans = state.followupQueue[state.followupIdx];
  if (!ans) {{
    finishFollowupAndReveal(true);
    return;
  }}
  followupItemClock.pause();
  state.fuSelectedPref = [];
  state.fuSelectedRej = [];
  state.fuPrefOrder = [...shuffle(PREFERRED_REASONS), ...ESCAPE_REASONS];
  state.fuRejOrder = [...shuffle(REJECTED_REASONS), ...ESCAPE_REASONS];

  const info = getDisplayInfo();
  const pt = Math.round((ans.ppem / Math.max(1, info.dpr)) * 10) / 10;
  $('fu-counter').textContent = `Follow-up ${{state.followupIdx + 1}} / ${{state.followupQueue.length}}`;
  $('fu-meta').textContent = `${{ans.language}} · ${{ans.typeface}} · ${{pt}}pt`;
  $('fu-progress-fill').style.width = `${{((state.followupIdx + 1) / state.followupQueue.length) * 100}}%`;

  const themeClass = ans.theme === 'dark' ? 'dark' : 'light';
  $('fu-surface-a').className = 'specimen-surface ' + themeClass;
  $('fu-surface-b').className = 'specimen-surface ' + themeClass;
  $('fu-card-a').classList.toggle('fu-picked', ans.pick_side === 'A');
  $('fu-card-b').classList.toggle('fu-picked', ans.pick_side === 'B');
  $('fu-tag-a').textContent = ans.pick_side === 'A' ? 'Your choice' : '';
  $('fu-tag-b').textContent = ans.pick_side === 'B' ? 'Your choice' : '';

  if (ans.pick_side === 'tie') {{
    $('fu-pref-title').textContent = 'What did you notice about these two samples?';
    $('fu-rej-section').classList.add('hidden');
  }} else {{
    const winLabel = ans.pick_side === 'A' ? 'Sample A' : 'Sample B';
    const loseLabel = ans.pick_side === 'A' ? 'Sample B' : 'Sample A';
    $('fu-pref-title').textContent = `What made ${{winLabel}} better?`;
    $('fu-rej-title').textContent = `What made ${{loseLabel}} worse?`;
    $('fu-rej-section').classList.remove('hidden');
  }}

  renderReasonChips('fu-pref-chips', 'fu-pref-cap', state.fuPrefOrder, state.fuSelectedPref);
  renderReasonChips('fu-rej-chips', 'fu-rej-cap', state.fuRejOrder, state.fuSelectedRej);

  $('fu-custom-text').value = '';
  $('fu-char-count').textContent = `0 / ${{MAX_CUSTOM_CHARS}}`;
  $('btn-fu-next').textContent =
    state.followupIdx + 1 >= state.followupQueue.length ? 'Finish & See Results' : 'Next';

  if (ans._cell) {{
    const [fuImA, fuImB] = await Promise.all([
      loadDecodedImage(ans._cell.imgs[ans.left_arm]),
      loadDecodedImage(ans._cell.imgs[ans.right_arm]),
    ]);
    state.currentImgs.fuA = fuImA;
    state.currentImgs.fuB = fuImB;
    sizeSpecimenPair(ans._cell, 'fu-img-a', 'fu-img-b', 'fu-surface-a', 'fu-surface-b', false, fuImA, fuImB);
  }}
  await waitTwoFrames();
  snapCanvasToDevicePixels($('fu-img-a'));
  snapCanvasToDevicePixels($('fu-img-b'));
  followupItemClock.start();
  window.scrollTo({{ top: 0, behavior: 'smooth' }});
}}

function saveCurrentFollowupAndAdvance() {{
  const ans = state.followupQueue[state.followupIdx];
  if (!ans) return;
  followupItemClock.pause();
  const itemActiveMs = followupItemClock.activeMs();
  const customText = ($('fu-custom-text').value || '').trim().slice(0, MAX_CUSTOM_CHARS);
  const rejectedArm =
    ans.pick_side === 'A' ? ans.right_arm : ans.pick_side === 'B' ? ans.left_arm : 'tie';

  state.followupResults.push({{
    trial_idx: ans.trial_idx,
    cell_id: ans.cell_id,
    language: ans.language,
    typeface: ans.typeface,
    scale: ans.scale,
    ppem: ans.ppem,
    theme: ans.theme,
    pair_type: ans.pair_type,
    preferred_arm: ans.pick_arm,
    rejected_arm: rejectedArm,
    preferred_reasons: state.fuSelectedPref.slice(0, MAX_REASONS_PER_Q),
    rejected_reasons: ans.pick_side === 'tie' ? [] : state.fuSelectedRej.slice(0, MAX_REASONS_PER_Q),
    custom_text: customText,
    pref_reason_order: state.fuPrefOrder.map((r) => r.id),
    rej_reason_order: state.fuRejOrder.map((r) => r.id),
    active_ms: itemActiveMs,
  }});

  track('study_followup_item', {{
    item_num: state.followupIdx + 1,
    pref_count: state.fuSelectedPref.length,
    rej_count: state.fuSelectedRej.length,
    has_custom: Boolean(customText),
    response_bucket: bucketMs(itemActiveMs),
  }});

  state.followupIdx++;
  if (state.followupIdx >= state.followupQueue.length) {{
    finishFollowupAndReveal('completed');
  }} else {{
    renderFollowupItem();
  }}
}}

function buildSubmissionPayload(completed, phase = 'primary') {{
  return {{
    schema_version: SCHEMA_VERSION,
    study_design_version: STUDY_DESIGN_VERSION,
    stimuli_version: STIMULI_VERSION,
    submission_phase: phase,
    session_id: state.sessionId,
    completed: Boolean(completed),
    planned_trials: state.plannedTotal,
    layout_orientation: 'vertical_stack',
    followup_offered_count: state.followupOfferedCount,
    followup_status: state.followupStatus,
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
    timing: {{
      total_active_session_ms: sessionClock.activeMs(),
      trials_active_ms: state.answers.reduce((acc, a) => acc + (a.response_ms || 0), 0),
      followup_active_ms: followupClock.activeMs(),
      excluded_hidden_ms: sessionClock.hiddenMs(),
      undo_count: state.undoCount,
      changed_decision_count: state.changedDecisionCount,
      loupe_trial_count: state.answers.filter((a) => a.used_loupe).length,
      loupe_total_active_ms: state.answers.reduce((acc, a) => acc + (a.loupe_active_ms || 0), 0),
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
      stimuli_version: a.stimuli_version,
      is_repeat_check: Boolean(a.is_repeat_check),
      has_repeat_check: Boolean(a.has_repeat_check),
      is_identical_control: Boolean(a.is_identical_control),
      repeat_group_id: a.repeat_group_id || '',
      used_loupe: a.used_loupe,
      loupe_toggles: a.loupe_toggles,
      loupe_active_ms: a.loupe_active_ms,
      was_undone_and_revisited: a.was_undone_and_revisited,
      decision_changed: a.decision_changed,
      prior_pick_arm: a.prior_pick_arm,
      input_method: a.input_method,
      theme: a.theme,
      pair_type: a.pair_type,
      left_arm: a.left_arm,
      right_arm: a.right_arm,
      pick_side: a.pick_side,
      pick_arm: a.pick_arm,
      note_tag: a.note_tag,
      response_ms: a.response_ms,
      hidden_ms: a.hidden_ms,
    }})),
    qualitative_followups: state.followupResults.slice(),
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

async function submitSessionAutomatically(payload, updateStatusUi = true) {{
  const statusEl = $('submit-status');
  const finishTrack = (submissionStatus) => {{
    track('study_complete', {{
      schema_version: SCHEMA_VERSION,
      stimuli_version: STIMULI_VERSION,
      phase: payload.submission_phase,
      completed: Boolean(payload.completed),
      trials_completed: payload.trials.length,
      followups_completed: payload.qualitative_followups.length,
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
    if (updateStatusUi) {{
      statusEl.className = 'submit-note';
      statusEl.textContent =
        `Saved locally (${{payload.trials.length}} responses · ID ${{payload.session_id.slice(0, 8)}}). Use Download JSON below to share.`;
    }}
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
      if (updateStatusUi) {{
        const fuNote = payload.qualitative_followups.length > 0 ? ` + ${{payload.qualitative_followups.length}} notes` : '';
        statusEl.className = 'submit-note ok';
        statusEl.textContent =
          `Saved anonymously · ${{payload.trials.length}} responses${{fuNote}} · ID ${{payload.session_id.slice(0, 8)}}`;
      }}
      finishTrack('stored');
    }} else if (res.ok && data.storage === 'kv_unbound') {{
      queueLocally(payload);
      if (updateStatusUi) {{
        statusEl.className = 'submit-note warn';
        statusEl.textContent = `Saved locally in your browser (ID ${{payload.session_id.slice(0, 8)}}).`;
      }}
      finishTrack('kv_unbound');
    }} else {{
      queueLocally(payload);
      if (updateStatusUi) {{
        statusEl.className = 'submit-note warn';
        statusEl.textContent = `Saved locally (HTTP ${{res.status}}) — will retry automatically.`;
      }}
      finishTrack('http_error');
    }}
  }} catch (_) {{
    queueLocally(payload);
    if (updateStatusUi) {{
      statusEl.className = 'submit-note warn';
      statusEl.textContent = `Offline — saved locally and will submit automatically on your next visit.`;
    }}
    finishTrack('offline');
  }}
}}

function onPrimaryTrialsFinished(completed) {{
  trialClock.pause();
  loupeClock.pause();
  state.completedPrimary = state.completedPrimary || Boolean(completed);

  if (state.answers.length === 0) {{
    sessionClock.pause();
    document.body.classList.remove('in-focused');
    $('view-trial').classList.add('hidden');
    $('view-intro').classList.remove('hidden');
    return;
  }}

  // Submit preference results immediately (merged server-side under session_id)
  const phase = state.extendedRounds > 0 ? 'extended' : 'primary';
  const primaryPayload = buildSubmissionPayload(state.completedPrimary, phase);
  state.lastPayload = primaryPayload;
  submitSessionAutomatically(primaryPayload, true);

  // Strictly blinded checkpoint: offer optional +12 unseen pairs BEFORE any unblinding!
  if (completed) {{
    const remainingPairs = buildBalancedTrials(CONTINUE_TRIALS, true, false);
    if (remainingPairs.length > 0) {{
      $('cp-title').textContent = state.extendedRounds === 0 ? 'Session saved' : 'Additional round saved';
      $('cp-desc').textContent =
        `Your ${{state.answers.length}} anonymized responses are saved. Would you like to compare ${{remainingPairs.length}} more unseen pairs while still blinded, or continue to finish and see your results?`;
      $('btn-cp-more').textContent = `Continue (+${{remainingPairs.length}} More)`;
      document.body.classList.remove('in-focused');
      $('view-trial').classList.add('hidden');
      $('view-checkpoint').classList.remove('hidden');
      track('study_checkpoint_shown', {{
        trials: state.answers.length,
        remaining: remainingPairs.length,
        extended_rounds: state.extendedRounds,
      }});
      return;
    }}
  }}

  proceedToFollowupOrReveal();
}}

function proceedToFollowupOrReveal() {{
  $('view-trial').classList.add('hidden');
  $('view-checkpoint').classList.add('hidden');
  document.body.classList.remove('in-focused');

  // Offer optional strictly-blinded qualitative follow-up BEFORE revealing renderer identities
  // (primary non-control comparisons only)
  const primaryAnswers = state.answers.filter((a) => !a.is_repeat_check && !a.is_identical_control);
  if (!state.followupOffered && primaryAnswers.length >= 3) {{
    const candidates = selectFollowupCandidates(primaryAnswers);
    if (candidates.length >= 3) {{
      state.followupOffered = true;
      state.followupOfferedCount = candidates.length;
      state.followupQueue = candidates;
      state.followupIdx = 0;
      $('fu-intro-desc').textContent =
        `Your ${{state.answers.length}} preferences are already saved. Before revealing the results, would you share what stood out on ${{candidates.length}} of your choices? (Optional, ~45 sec.)`;
      $('btn-fu-start').textContent = `Answer ${{candidates.length}} quick questions`;
      $('view-followup-intro').classList.remove('hidden');
      track('study_followup_offered', {{ count: candidates.length, trials: state.answers.length }});
      return;
    }}
  }}

  showUnblindedResults(false);
}}

function finishFollowupAndReveal(status) {{
  followupItemClock.pause();
  followupClock.pause();
  state.followupStatus = status;
  $('view-followup-intro').classList.add('hidden');
  $('view-followup').classList.add('hidden');
  document.body.classList.remove('in-focused');
  // Submit merged update whenever follow-up was offered so status, duration & abandonment are captured
  showUnblindedResults(state.followupOffered);
}}

function showUnblindedResults(resubmitWithFollowup) {{
  sessionClock.pause();
  state.revealed = true;
  document.body.classList.remove('in-focused');
  $('view-trial').classList.add('hidden');
  $('view-checkpoint').classList.add('hidden');
  $('view-followup-intro').classList.add('hidden');
  $('view-followup').classList.add('hidden');
  $('view-results').classList.remove('hidden');

  if (resubmitWithFollowup) {{
    const payload = buildSubmissionPayload(state.completedPrimary, 'followup');
    state.lastPayload = payload;
    submitSessionAutomatically(payload, true);
  }}

  // Exclude hidden reversed-position consistency checks AND identical-image perceptual controls
  // from primary renderer preference statistics
  const primaryAnswers = state.answers.filter((a) => !a.is_repeat_check && !a.is_identical_control);
  const wins = {{ stock: 0, auto: 0, v2: 0, tie: 0 }};
  const h2h = {{
    stock_vs_auto: {{ label: 'Unified Auto vs Stock', a: 'auto', b: 'stock', wa: 0, wb: 0, tie: 0 }},
    stock_vs_v2: {{ label: 'AutoNeedV2 vs Stock', a: 'v2', b: 'stock', wa: 0, wb: 0, tie: 0 }},
    auto_vs_v2: {{ label: 'AutoNeedV2 vs Unified Auto', a: 'v2', b: 'auto', wa: 0, wb: 0, tie: 0 }},
  }};

  for (const a of primaryAnswers) {{
    wins[a.pick_arm] = (wins[a.pick_arm] || 0) + 1;
    const row = h2h[a.pair_type];
    if (row) {{
      if (a.pick_arm === row.a) row.wa++;
      else if (a.pick_arm === row.b) row.wb++;
      else row.tie++;
    }}
  }}

  const total = primaryAnswers.length;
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
        `<tr><td>${{idx + 1}}${{a.is_identical_control ? ' †' : a.is_repeat_check ? ' *' : ''}}</td><td>${{a.cell_label}}</td><td>${{ARM_LABELS[a.left_arm]}}</td><td>${{ARM_LABELS[a.right_arm]}}</td><td><strong>${{ARM_LABELS[a.pick_arm]}}</strong> (${{a.pick_side}})</td><td>${{a.response_ms}}</td></tr>`
    )
    .join('');
}}

function startSession(continueMore = false) {{
  if (continueMore && state.revealed) return;
  const trials = buildBalancedTrials(
    continueMore ? CONTINUE_TRIALS : DEFAULT_TRIALS,
    continueMore,
    !continueMore
  );
  if (trials.length === 0) return;
  if (!continueMore) {{
    state.sessionId = makeSessionId();
    state.completedPrimary = false;
    state.revealed = false;
    state.extendedRounds = 0;
    state.plannedTotal = trials.length;
    state.answers = [];
    state.seenPairKeys.clear();
    state.undonePicksByKey.clear();
    state.undoCount = 0;
    state.changedDecisionCount = 0;
    state.followupOffered = false;
    state.followupOfferedCount = 0;
    state.followupStatus = 'not_offered';
    state.followupQueue = [];
    state.followupResults = [];
    state.currentImgs = {{ a: null, b: null, fuA: null, fuB: null }};
    sessionClock.start();
    followupClock.start();
    followupClock.pause();
  }} else {{
    state.extendedRounds++;
    state.plannedTotal += trials.length;
    sessionClock.resume();
  }}
  state.trials = trials;
  state.idx = 0;
  const info = getDisplayInfo();
  track(continueMore ? 'study_continue_more' : 'study_start', {{
    stimuli_version: STIMULI_VERSION,
    study_design_version: STUDY_DESIGN_VERSION,
    planned_trials: trials.length,
    language: state.prefs.language,
    scale: state.prefs.scale,
    theme: state.prefs.theme,
    display_mode: info.display_mode,
    os_family: info.os_family,
    dpr: info.dpr,
  }});
  document.body.classList.add('in-focused');
  $('view-intro').classList.add('hidden');
  $('view-checkpoint').classList.add('hidden');
  $('view-results').classList.add('hidden');
  $('view-followup-intro').classList.add('hidden');
  $('view-followup').classList.add('hidden');
  $('view-trial').classList.remove('hidden');
  renderTrial(true);
}}

function formatMarkdownSummary() {{
  if (!state.lastPayload) return '';
  const p = state.lastPayload;
  const lines = [
    `### Typography Study — Anonymized Session (${{p.schema_version}}, stimuli=${{p.stimuli_version}})`,
    `- Session ID: \\`${{p.session_id}}\\``,
    `- Display: ${{p.client.os_family}} / ${{p.client.browser_family}} / ${{p.client.dpr}}x DPR (${{p.client.display_mode}})`,
    `- Filters: lang=${{p.preferences.language_filter}}, scale=${{p.preferences.scale_filter}}, theme=${{p.preferences.theme_filter}}`,
    `- Trials: ${{p.trials.length}} (completed=${{p.completed}}), active=${{Math.round((p.timing?.total_active_session_ms || 0) / 1000)}}s, follow-ups=${{(p.qualitative_followups || []).length}}`,
    '',
    '| # | Specimen | Sample A | Sample B | Choice | Active ms |',
    '|---|---|---|---|---|---:|',
  ];
  state.answers.forEach((a, i) => {{
    lines.push(
      `| ${{i + 1}} | ${{a.cell_label}} | ${{ARM_LABELS[a.left_arm]}} | ${{ARM_LABELS[a.right_arm]}} | ${{ARM_LABELS[a.pick_arm]}} | ${{a.response_ms}} |`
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

$('btn-start').addEventListener('click', () => startSession(false));
$('btn-cp-more').addEventListener('click', () => startSession(true));
$('btn-cp-finish').addEventListener('click', () => {{
  track('study_checkpoint_finish', {{ trials: state.answers.length, extended_rounds: state.extendedRounds }});
  proceedToFollowupOrReveal();
}});
$('btn-restart').addEventListener('click', () => {{
  $('view-results').classList.add('hidden');
  $('view-intro').classList.remove('hidden');
  updateSessionPreview();
  track('study_restart');
}});
$('btn-back').addEventListener('click', () => goBackOneTrial());
$('btn-finish-early').addEventListener('click', () => {{
  track('study_finish_early', {{ answered: state.answers.length, planned: state.trials.length }});
  onPrimaryTrialsFinished(false);
}});
$('btn-zoom-toggle').addEventListener('click', () => {{
  state.loupe2x = !state.loupe2x;
  state.loupeTogglesThisTrial++;
  if (state.loupe2x) {{
    state.loupeUsedThisTrial = true;
    loupeClock.resume();
  }} else {{
    loupeClock.pause();
  }}
  applyCurrentSpecimenSizing();
  const cur = state.trials[state.idx];
  track('study_loupe_toggle', {{
    enabled: state.loupe2x,
    trial_num: state.idx + 1,
    scale: cur ? cur.cell.scale : 'unknown',
  }});
}});

// Specimens remain passive and visually neutral (no card tapping, no hover/focus asymmetry).
// Decisions are recorded exclusively through the three equal buttons or keyboard shortcuts.
$('pick-a').addEventListener('click', () => recordPick('A', 'button'));
$('pick-b').addEventListener('click', () => recordPick('B', 'button'));
$('pick-tie').addEventListener('click', () => recordPick('tie', 'button'));

// Qualitative follow-up controls
$('btn-fu-start').addEventListener('click', () => {{
  $('view-followup-intro').classList.add('hidden');
  $('view-followup').classList.remove('hidden');
  document.body.classList.add('in-focused');
  followupClock.resume();
  track('study_followup_start', {{ count: state.followupQueue.length }});
  renderFollowupItem();
}});
$('btn-fu-skip').addEventListener('click', () => {{
  track('study_followup_skip', {{ stage: 'intro' }});
  finishFollowupAndReveal('skipped_intro');
}});
$('btn-fu-skip-rest').addEventListener('click', () => {{
  track('study_followup_skip', {{ stage: 'mid', answered: state.followupResults.length }});
  finishFollowupAndReveal('abandoned_mid');
}});
$('btn-fu-next').addEventListener('click', () => saveCurrentFollowupAndAdvance());
$('fu-custom-text').addEventListener('input', () => {{
  const len = ($('fu-custom-text').value || '').length;
  $('fu-char-count').textContent = `${{len}} / ${{MAX_CUSTOM_CHARS}}`;
}});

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
if (window.innerWidth >= 720) {{
  $('customize-drawer').setAttribute('open', '');
}}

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
    schema_version: SCHEMA_VERSION,
    stimuli_version: STIMULI_VERSION,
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
    print(f"Synced {copied} PNGs -> {STIM_DEMO_DIR}")
    print(f"Wrote {OUT_MAIN} ({OUT_MAIN.stat().st_size / 1024:.1f} KiB)")
    print(f"Wrote {OUT_DEMO} ({OUT_DEMO.stat().st_size / 1024:.1f} KiB)")


if __name__ == "__main__":
    main()
