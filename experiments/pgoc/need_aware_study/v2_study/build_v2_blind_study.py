#!/usr/bin/env python3
"""Build a self-contained, cryptographically blinded 22-trial A/B study HTML comparing
Hardened AutoNeedV2 against Frozen Unified Auto and Stock (Off) across 1x, 2x Retina,
and 3x HiDPI — explicitly including 6 dedicated Native CJK Reader (JP & ZH) trials.

Preserves all existing blinded studies untouched; outputs to:
  ../autoneed_v2_blind_study.html
"""

import base64
import json
from pathlib import Path

V2_DIR = Path(__file__).resolve().parent
MANIFEST = V2_DIR / "stimuli_manifest.json"
OUT_HTML = V2_DIR.parent / "autoneed_v2_blind_study.html"


def b64_png(path: Path) -> str:
    return "data:image/png;base64," + base64.b64encode(path.read_bytes()).decode("ascii")


def main() -> None:
    items = json.loads(MANIFEST.read_text(encoding="utf-8"))
    payload = []
    for item in items:
        payload.append({
            "id": item["id"],
            "category": item["category"],
            "script": item["script"],
            "scale": item["scale"],
            "ppem": item["ppem"],
            "theme": item["theme"],
            "pair_kind": item["pair_kind"],
            "label_a": item["label_a"],
            "label_b": item["label_b"],
            "w": item["w"],
            "h": item["h"],
            "img_a": b64_png(V2_DIR / item["file_a"]),
            "img_b": b64_png(V2_DIR / item["file_b"]),
        })

    data_json = json.dumps(payload, separators=(",", ":"))
    html = f"""<!doctype html>
<html lang="en" data-theme="light">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Clearstem — Hardened AutoNeedV2 vs Frozen Auto &amp; Stock Blind Study (22 Trials, incl. Native CJK)</title>
<style>
:root,[data-theme="light"]{{--bg:#fff;--sub:#fafafa;--border:#eaeaea;--b2:#d4d4d4;--fg:#171717;--muted:#666;--solid:#171717;--solid-fg:#fff;--pill-bg:#f4f4f5}}
[data-theme="dark"]{{--bg:#000;--sub:#0a0a0a;--border:#242424;--b2:#383838;--fg:#ededed;--muted:#999;--solid:#ededed;--solid-fg:#000;--pill-bg:#18181b}}
*{{box-sizing:border-box}}
body{{margin:0;background:var(--bg);color:var(--fg);font:13.5px/1.5 -apple-system,BlinkMacSystemFont,'Inter',sans-serif}}
header{{border-bottom:1px solid var(--border);padding:12px 24px;display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap}}
.brand{{font-weight:600;font-size:14px}}
.meta{{font-family:ui-monospace,Menlo,monospace;font-size:11.5px;color:var(--muted)}}
.controls{{display:flex;gap:8px;align-items:center;flex-wrap:wrap}}
button,select{{font:500 12.5px inherit;height:32px;padding:0 12px;border-radius:6px;border:1px solid var(--border);background:var(--bg);color:var(--fg);cursor:pointer}}
button:hover,select:hover{{border-color:var(--b2);background:var(--sub)}}
button.solid{{background:var(--solid);color:var(--solid-fg);border-color:var(--solid)}}
main{{max-width:1280px;margin:20px auto;padding:0 24px 48px}}
.frame{{border:1px solid var(--border);border-radius:8px;overflow:hidden;background:var(--bg)}}
.bar{{padding:12px 16px;border-bottom:1px solid var(--border);background:var(--sub);display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap}}
.stack{{display:flex;flex-direction:column;gap:16px;padding:18px}}
.sample{{border:1px solid var(--border);border-radius:6px;padding:14px;background:var(--sub)}}
.sample-head{{display:flex;justify-content:space-between;align-items:center;margin-bottom:10px}}
.img-wrap{{overflow:auto;border:1px solid var(--border);border-radius:4px;background:var(--bg);padding:8px;text-align:left}}
.img-wrap img{{display:block;image-rendering:pixelated}}
.actions{{display:flex;justify-content:center;gap:10px;padding:0 18px 20px;flex-wrap:wrap}}
.kbd-hint{{text-align:center;padding:0 18px 16px;font-family:ui-monospace,Menlo,monospace;font-size:11px;color:var(--muted)}}
table{{width:100%;border-collapse:collapse;font-size:12.5px;margin-top:14px}}
th,td{{padding:8px 10px;border-bottom:1px solid var(--border);text-align:left}}
th{{font-size:11px;text-transform:uppercase;color:var(--muted)}}
.grid{{display:grid;grid-template-columns:repeat(auto-fill,minmax(210px,1fr));gap:8px;margin-bottom:12px}}
.stat{{border:1px solid var(--border);border-radius:6px;padding:10px 12px;background:var(--sub)}}
.stat span{{display:block;font-size:11px;color:var(--muted)}}
.stat strong{{display:block;font-family:ui-monospace,Menlo,monospace;font-size:15px;margin-top:2px}}
.badge{{display:inline-block;padding:2px 7px;border-radius:999px;background:var(--pill-bg);border:1px solid var(--border);font-family:ui-monospace,Menlo,monospace;font-size:11px}}
.hidden{{display:none!important}}
</style>
</head>
<body>
<header>
  <div>
    <div class="brand">Clearstem · Hardened AutoNeedV2 Blind A/B Study (Latin + Native CJK)</div>
    <div class="meta">22 native-resolution trials (1× / 2× Retina / 3× · Light &amp; Dark · 6 JP/ZH CJK trials) · Zero resampling · Labels sealed</div>
  </div>
  <div class="controls">
    <select id="sel-subset" title="Trial Subset">
      <option value="all">All Trials (22 · Latin + CJK)</option>
      <option value="cjk">Native CJK Reader Only (6 · JP &amp; ZH)</option>
      <option value="latin">Latin Only (16 · 1×/2×/3×)</option>
    </select>
    <button id="btn-scale">Scale: 1:1 Physical</button>
    <button id="btn-theme">Dark / Light</button>
  </div>
</header>
<main>
  <div class="frame" id="trial-view">
    <div class="bar">
      <strong id="trial-progress">Trial 1 of {len(payload)}</strong>
      <div class="controls">
        <span class="badge" id="trial-script">—</span>
        <span class="meta" id="trial-desc">—</span>
      </div>
    </div>
    <div class="stack">
      <div class="sample">
        <div class="sample-head"><span class="meta">SAMPLE A</span><button class="solid pick" data-pick="A">Prefer Sample A (1)</button></div>
        <div class="img-wrap"><img id="img-a" alt="Sample A" /></div>
      </div>
      <div class="sample">
        <div class="sample-head"><span class="meta">SAMPLE B</span><button class="solid pick" data-pick="B">Prefer Sample B (2)</button></div>
        <div class="img-wrap"><img id="img-b" alt="Sample B" /></div>
      </div>
    </div>
    <div class="actions">
      <button class="pick" data-pick="tie">Indistinguishable / No Preference (0)</button>
      <button id="btn-restart">Restart (New Randomization)</button>
    </div>
    <div class="kbd-hint">Shortcuts: 1 / A = Prefer A · 2 / B = Prefer B · 0 / T = Indistinguishable · Objective metrics are kept strictly separate from human ratings.</div>
  </div>

  <div class="frame hidden" id="results-view">
    <div class="bar">
      <strong>Hardened AutoNeedV2 Blind Study — Unblinded Session Results</strong>
      <div class="controls">
        <button id="btn-copy">Copy Markdown</button>
        <button id="btn-json">Download JSON</button>
        <button class="solid" id="btn-again">Run Again</button>
      </div>
    </div>
    <div style="padding:18px">
      <div class="grid" id="summary-grid"></div>
      <table>
        <thead>
          <tr><th>#</th><th>Category</th><th>Script</th><th>Scale</th><th>Theme</th><th>Sample A</th><th>Sample B</th><th>Pick</th><th>Winner</th></tr>
        </thead>
        <tbody id="results-tbody"></tbody>
      </table>
    </div>
  </div>
</main>
<script>
const ALL_TRIALS = {data_json};
let sessionId = '';
let trials = [];
let idx = 0;
let answers = [];
let scaleMode = 'physical'; // 'physical' (1:1 CSS/DPR) or 'css'

function randU32() {{
  const a = new Uint32Array(1);
  crypto.getRandomValues(a);
  return a[0];
}}
function shuffle(arr) {{
  const out = arr.slice();
  for (let i = out.length - 1; i > 0; i--) {{
    const j = randU32() % (i + 1);
    [out[i], out[j]] = [out[j], out[i]];
  }}
  return out;
}}
function makeSessionId() {{
  const b = new Uint8Array(6);
  crypto.getRandomValues(b);
  return 'v2-' + Array.from(b, x => x.toString(16).padStart(2, '0')).join('');
}}

function applyImgScale(img, w, h) {{
  const dpr = window.devicePixelRatio || 1;
  if (scaleMode === 'physical') {{
    img.style.width = (w / dpr) + 'px';
    img.style.height = (h / dpr) + 'px';
    img.style.imageRendering = 'pixelated';
  }} else {{
    img.style.width = w + 'px';
    img.style.height = h + 'px';
    img.style.imageRendering = 'pixelated';
  }}
}}

function startSession() {{
  const subset = document.getElementById('sel-subset').value;
  let pool = ALL_TRIALS;
  if (subset === 'cjk') pool = ALL_TRIALS.filter(t => t.script.startsWith('CJK'));
  else if (subset === 'latin') pool = ALL_TRIALS.filter(t => t.script === 'Latin');

  sessionId = makeSessionId();
  trials = shuffle(pool).map(t => {{
    const swap = (randU32() & 1) === 1;
    return {{
      ...t,
      swap,
      shownA_label: swap ? t.label_b : t.label_a,
      shownB_label: swap ? t.label_a : t.label_b,
      shownA_img: swap ? t.img_b : t.img_a,
      shownB_img: swap ? t.img_a : t.img_b,
    }};
  }});
  idx = 0;
  answers = [];
  document.getElementById('results-view').classList.add('hidden');
  document.getElementById('trial-view').classList.remove('hidden');
  renderTrial();
}}

function renderTrial() {{
  const t = trials[idx];
  document.getElementById('trial-progress').textContent = `Trial ${{idx + 1}} of ${{trials.length}}`;
  document.getElementById('trial-script').textContent = t.script;
  document.getElementById('trial-desc').textContent = `${{t.category}} · ${{t.scale}} · ${{t.theme}}`;
  const ia = document.getElementById('img-a');
  const ib = document.getElementById('img-b');
  ia.src = t.shownA_img;
  ib.src = t.shownB_img;
  applyImgScale(ia, t.w, t.h);
  applyImgScale(ib, t.w, t.h);
}}

function pick(choice) {{
  if (idx >= trials.length) return;
  const t = trials[idx];
  const winner = choice === 'A' ? t.shownA_label : (choice === 'B' ? t.shownB_label : 'Tie');
  answers.push({{
    id: t.id,
    category: t.category,
    script: t.script,
    scale: t.scale,
    ppem: t.ppem,
    theme: t.theme,
    pair_kind: t.pair_kind,
    shown_a: t.shownA_label,
    shown_b: t.shownB_label,
    pick: choice,
    winner,
  }});
  idx++;
  if (idx < trials.length) renderTrial();
  else showResults();
}}

function countSlice(list, target) {{
  const w = list.filter(a => a.winner === target).length;
  const ties = list.filter(a => a.winner === 'Tie').length;
  const opp = list.length - w - ties;
  return `${{w}}W / ${{opp}}L / ${{ties}}T`;
}}

function showResults() {{
  document.getElementById('trial-view').classList.add('hidden');
  document.getElementById('results-view').classList.remove('hidden');

  const vsAuto = answers.filter(a => a.pair_kind === 'Auto_vs_V2');
  const vsStock = answers.filter(a => a.pair_kind === 'Stock_vs_V2');
  const cjk = answers.filter(a => a.script.startsWith('CJK'));
  const retina2x = answers.filter(a => a.scale.startsWith('2x'));

  const cards = [
    ['Session ID / DPR', `${{sessionId}} · ${{(window.devicePixelRatio || 1).toFixed(2)}}×`],
    ['AutoNeedV2 vs FrozenAuto', countSlice(vsAuto, 'AutoNeedV2')],
    ['AutoNeedV2 vs Stock', countSlice(vsStock, 'AutoNeedV2')],
    ['Native CJK Trials (JP/ZH)', countSlice(cjk, 'AutoNeedV2')],
    ['Native 2× Retina Trials', countSlice(retina2x, 'AutoNeedV2')],
  ];
  document.getElementById('summary-grid').innerHTML = cards
    .map(([k, v]) => `<div class="stat"><span>${{k}}</span><strong>${{v}}</strong></div>`)
    .join('');

  document.getElementById('results-tbody').innerHTML = answers
    .map((a, i) => `<tr><td>${{i + 1}}</td><td>${{a.category}}</td><td>${{a.script}}</td><td>${{a.scale}}</td><td>${{a.theme}}</td><td>${{a.shown_a}}</td><td>${{a.shown_b}}</td><td>${{a.pick}}</td><td><strong>${{a.winner}}</strong></td></tr>`)
    .join('');
}}

function buildExportObj() {{
  return {{
    study: 'clearstem_autoneed_v2_blind_study',
    session_id: sessionId,
    timestamp_utc: new Date().toISOString(),
    device_pixel_ratio: window.devicePixelRatio || 1,
    scale_mode: scaleMode,
    subset: document.getElementById('sel-subset').value,
    trials: answers,
  }};
}}

function buildMarkdown() {{
  const vsAuto = answers.filter(a => a.pair_kind === 'Auto_vs_V2');
  const vsStock = answers.filter(a => a.pair_kind === 'Stock_vs_V2');
  const cjk = answers.filter(a => a.script.startsWith('CJK'));
  const lines = [
    `### Clearstem Hardened AutoNeedV2 Blind Study (${{sessionId}}, DPR=${{(window.devicePixelRatio || 1).toFixed(2)}}×)`,
    `- AutoNeedV2 vs FrozenAuto: **${{countSlice(vsAuto, 'AutoNeedV2')}}**`,
    `- AutoNeedV2 vs Stock: **${{countSlice(vsStock, 'AutoNeedV2')}}**`,
    `- Native CJK (JP/ZH): **${{countSlice(cjk, 'AutoNeedV2')}}**`,
    '',
    '| # | Category | Script | Scale | Theme | A | B | Pick | Winner |',
    '|---|---|---|---|---|---|---|---|---|',
  ];
  answers.forEach((a, i) => {{
    lines.push(`| ${{i + 1}} | ${{a.category}} | ${{a.script}} | ${{a.scale}} | ${{a.theme}} | ${{a.shown_a}} | ${{a.shown_b}} | ${{a.pick}} | ${{a.winner}} |`);
  }});
  return lines.join('\\n');
}}

document.querySelectorAll('.pick').forEach(btn => btn.addEventListener('click', () => pick(btn.dataset.pick)));
document.getElementById('btn-restart').addEventListener('click', startSession);
document.getElementById('btn-again').addEventListener('click', startSession);
document.getElementById('sel-subset').addEventListener('change', startSession);
document.getElementById('btn-theme').addEventListener('click', () => {{
  const cur = document.documentElement.getAttribute('data-theme');
  document.documentElement.setAttribute('data-theme', cur === 'dark' ? 'light' : 'dark');
}});
document.getElementById('btn-scale').addEventListener('click', () => {{
  scaleMode = scaleMode === 'physical' ? 'css' : 'physical';
  document.getElementById('btn-scale').textContent = scaleMode === 'physical' ? 'Scale: 1:1 Physical' : 'Scale: 1:1 CSS px';
  if (idx < trials.length) renderTrial();
}});
document.getElementById('btn-copy').addEventListener('click', async () => {{
  await navigator.clipboard.writeText(buildMarkdown());
  document.getElementById('btn-copy').textContent = 'Copied!';
  setTimeout(() => (document.getElementById('btn-copy').textContent = 'Copy Markdown'), 1400);
}});
document.getElementById('btn-json').addEventListener('click', () => {{
  const blob = new Blob([JSON.stringify(buildExportObj(), null, 2)], {{ type: 'application/json' }});
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = `clearstem-autoneed-v2-${{sessionId}}.json`;
  a.click();
}});
document.addEventListener('keydown', e => {{
  if (document.getElementById('trial-view').classList.contains('hidden')) return;
  if (e.key === '1' || e.key.toLowerCase() === 'a') pick('A');
  else if (e.key === '2' || e.key.toLowerCase() === 'b') pick('B');
  else if (e.key === '0' || e.key.toLowerCase() === 't') pick('tie');
}});
startSession();
</script>
</body>
</html>
"""
    OUT_HTML.write_text(html, encoding="utf-8")
    print(f"Wrote {OUT_HTML} ({len(html) / 1024:.1f} KiB, {len(payload)} trials)")


if __name__ == "__main__":
    main()
