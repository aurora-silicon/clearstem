#!/usr/bin/env python3
"""Build a self-contained, cryptographically blinded 2x Retina A/B preference study HTML.

Embeds all 18 native-resolution 2x Retina PNG pairs (20-32 ppem, zero framebuffer resampling)
as base64 data URIs with opaque trial IDs and zero leaked method labels in the DOM.
"""

import base64
import json
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parent
MANIFEST = ROOT / "stimuli_manifest.json"
OUT_HTML = ROOT / "retina_2x_blind_study.html"


def b64_png(path: Path) -> str:
    return "data:image/png;base64," + base64.b64encode(path.read_bytes()).decode("ascii")


def main() -> None:
    items = json.loads(MANIFEST.read_text(encoding="utf-8"))
    payload = []
    for item in items:
        payload.append({
            "id": item["id"],
            "label": item["label"],
            "font": item["font"],
            "logical_px": item["logical_px"],
            "ppem": item["ppem"],
            "polarity": item["polarity"],
            "w": item["w"],
            "h": item["h"],
            # Kept as opaque keys m0 (OFF/Stock) and m1 (ON/Auto); randomized at runtime
            "m0": b64_png(ROOT / item["off"]),
            "m1": b64_png(ROOT / item["on"]),
        })

    data_json = json.dumps(payload, separators=(",", ":"))
    html = f"""<!doctype html>
<html lang="en" data-theme="light">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Clearstem — Native 2× Retina Blind A/B Study (20–32 ppem)</title>
<style>
:root,[data-theme="light"]{{--bg:#fff;--sub:#fafafa;--border:#eaeaea;--b2:#d4d4d4;--fg:#171717;--muted:#666;--solid:#171717;--solid-fg:#fff}}
[data-theme="dark"]{{--bg:#000;--sub:#0a0a0a;--border:#242424;--b2:#383838;--fg:#ededed;--muted:#999;--solid:#ededed;--solid-fg:#000}}
*{{box-sizing:border-box}}
body{{margin:0;background:var(--bg);color:var(--fg);font:13.5px/1.5 -apple-system,BlinkMacSystemFont,'Inter',sans-serif}}
header{{border-bottom:1px solid var(--border);padding:12px 24px;display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap}}
.brand{{font-weight:600;font-size:14px}}
.meta{{font-family:ui-monospace,Menlo,monospace;font-size:11.5px;color:var(--muted)}}
.controls{{display:flex;gap:8px;align-items:center}}
button{{font:500 12.5px inherit;height:32px;padding:0 12px;border-radius:6px;border:1px solid var(--border);background:var(--bg);color:var(--fg);cursor:pointer}}
button:hover{{border-color:var(--b2);background:var(--sub)}}
button.solid{{background:var(--solid);color:var(--solid-fg);border-color:var(--solid)}}
main{{max-width:1160px;margin:24px auto;padding:0 24px 48px}}
.frame{{border:1px solid var(--border);border-radius:8px;overflow:hidden;background:var(--bg)}}
.bar{{padding:12px 16px;border-bottom:1px solid var(--border);background:var(--sub);display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap}}
.stack{{display:flex;flex-direction:column;gap:16px;padding:18px}}
.sample{{border:1px solid var(--border);border-radius:6px;padding:14px;background:var(--sub)}}
.sample-head{{display:flex;justify-content:space-between;align-items:center;margin-bottom:10px}}
.img-wrap{{overflow:auto;border:1px solid var(--border);border-radius:4px;background:var(--bg);padding:8px;text-align:left}}
.img-wrap img{{display:block;image-rendering:pixelated}}
.actions{{display:flex;justify-content:center;gap:10px;padding:0 18px 20px;flex-wrap:wrap}}
table{{width:100%;border-collapse:collapse;font-size:12.5px;margin-top:14px}}
th,td{{padding:8px 10px;border-bottom:1px solid var(--border);text-align:left}}
th{{font-size:11px;text-transform:uppercase;color:var(--muted)}}
.grid{{display:grid;grid-template-columns:repeat(auto-fill,minmax(180px,1fr));gap:8px;margin-bottom:12px}}
.stat{{border:1px solid var(--border);border-radius:6px;padding:10px 12px;background:var(--sub)}}
.stat span{{display:block;font-size:11px;color:var(--muted)}}
.stat strong{{display:block;font-family:ui-monospace,Menlo,monospace;font-size:15px;margin-top:2px}}
.hidden{{display:none!important}}
</style>
</head>
<body>
<header>
  <div>
    <div class="brand">Clearstem · Native 2× Retina Blind A/B Study</div>
    <div class="meta">20–32 ppem directly rasterized · Zero framebuffer resampling · Labels sealed until completion</div>
  </div>
  <div class="controls">
    <button id="btn-scale">Scale: Native 1:1 Physical</button>
    <button id="btn-theme">Dark / Light</button>
  </div>
</header>
<main>
  <div class="frame" id="trial-view">
    <div class="bar">
      <strong id="trial-progress">Trial 1 of {len(payload)}</strong>
      <span class="meta" id="trial-desc">—</span>
    </div>
    <div class="stack">
      <div class="sample">
        <div class="sample-head"><span class="meta">SAMPLE A</span><button class="solid pick" data-pick="A">Prefer Sample A</button></div>
        <div class="img-wrap"><img id="img-a" alt="Sample A" /></div>
      </div>
      <div class="sample">
        <div class="sample-head"><span class="meta">SAMPLE B</span><button class="solid pick" data-pick="B">Prefer Sample B</button></div>
        <div class="img-wrap"><img id="img-b" alt="Sample B" /></div>
      </div>
    </div>
    <div class="actions">
      <button class="pick" data-pick="tie">Indistinguishable / No Preference</button>
      <button id="btn-restart">Restart (New Randomization)</button>
    </div>
  </div>

  <div class="frame hidden" id="results-view">
    <div class="bar">
      <strong>2× Retina Blind Study — Unblinded Summary</strong>
      <div class="controls">
        <button id="btn-copy">Copy Markdown</button>
        <button id="btn-json">Download JSON</button>
        <button class="solid" id="btn-again">Run Again</button>
      </div>
    </div>
    <div class="stack">
      <div class="grid" id="summary-grid"></div>
      <table>
        <thead><tr><th>#</th><th>Condition</th><th>Sample A</th><th>Sample B</th><th>Choice</th><th>Outcome</th></tr></thead>
        <tbody id="results-body"></tbody>
      </table>
    </div>
  </div>
</main>
<script>
const ITEMS = {data_json};
let scaleMode = 'dpr'; // 'dpr' = CSS width = naturalWidth / window.devicePixelRatio (true 1:1 physical pixels on Retina!), '2x' = 50% CSS logical, '1x' = 100% CSS
let trials = [];
let idx = 0;
let answers = [];

function randBit() {{ const a = new Uint32Array(1); crypto.getRandomValues(a); return (a[0] & 1) === 1; }}
function shuffle(arr) {{
  const out = arr.slice(), r = new Uint32Array(out.length);
  crypto.getRandomValues(r);
  for (let i = out.length - 1; i > 0; i--) {{ const j = r[i] % (i + 1); [out[i], out[j]] = [out[j], out[i]]; }}
  return out;
}}

function applyScale() {{
  const dpr = window.devicePixelRatio || 1;
  const label = document.getElementById('btn-scale');
  for (const id of ['img-a', 'img-b']) {{
    const img = document.getElementById(id);
    const nw = Number(img.dataset.nw || 960);
    if (scaleMode === 'dpr') {{
      img.style.width = (nw / dpr) + 'px';
      label.textContent = `Scale: 1:1 Physical (dpr=${{dpr.toFixed(2)}})`;
    }} else if (scaleMode === '2x') {{
      img.style.width = (nw / 2) + 'px';
      label.textContent = 'Scale: 50% Logical (2×)';
    }} else {{
      img.style.width = nw + 'px';
      label.textContent = 'Scale: 100% Enlarged (2× Zoom)';
    }}
  }}
}}

function renderTrial() {{
  const t = trials[idx];
  document.getElementById('trial-progress').textContent = `Trial ${{idx + 1}} of ${{trials.length}}`;
  document.getElementById('trial-desc').textContent = t.item.label;
  const ia = document.getElementById('img-a');
  const ib = document.getElementById('img-b');
  ia.dataset.nw = t.item.w; ib.dataset.nw = t.item.w;
  ia.src = t.onIsA ? t.item.m1 : t.item.m0;
  ib.src = t.onIsA ? t.item.m0 : t.item.m1;
  applyScale();
}}

function start() {{
  trials = shuffle(ITEMS).map(item => ({{ item, onIsA: randBit() }}));
  idx = 0; answers = [];
  document.getElementById('results-view').classList.add('hidden');
  document.getElementById('trial-view').classList.remove('hidden');
  renderTrial();
}}

function finish() {{
  document.getElementById('trial-view').classList.add('hidden');
  document.getElementById('results-view').classList.remove('hidden');
  let onW = 0, offW = 0, ties = 0;
  const rows = answers.map((a, i) => {{
    const la = a.trial.onIsA ? 'Auto (ON)' : 'Stock (OFF)';
    const lb = a.trial.onIsA ? 'Stock (OFF)' : 'Auto (ON)';
    let out = 'Tie / Indistinguishable';
    if (a.pick === 'A') {{ if (a.trial.onIsA) {{ onW++; out = 'Preferred Auto (ON)'; }} else {{ offW++; out = 'Preferred Stock (OFF)'; }} }}
    else if (a.pick === 'B') {{ if (!a.trial.onIsA) {{ onW++; out = 'Preferred Auto (ON)'; }} else {{ offW++; out = 'Preferred Stock (OFF)'; }} }}
    else ties++;
    return `<tr><td>${{i+1}}</td><td>${{a.trial.item.label}}</td><td>${{la}}</td><td>${{lb}}</td><td>${{a.pick}}</td><td><strong>${{out}}</strong></td></tr>`;
  }}).join('');
  const dec = onW + offW;
  document.getElementById('summary-grid').innerHTML = [
    ['Auto (ON) Preferred', `${{onW}} / ${{answers.length}}`],
    ['Stock (OFF) Preferred', `${{offW}} / ${{answers.length}}`],
    ['Indistinguishable / Tie', `${{ties}} / ${{answers.length}}`],
    ['Auto Win Rate (decided)', dec ? `${{(onW/dec*100).toFixed(0)}}%` : '—'],
  ].map(([k,v]) => `<div class="stat"><span>${{k}}</span><strong>${{v}}</strong></div>`).join('');
  document.getElementById('results-body').innerHTML = rows;
}}

document.querySelectorAll('.pick').forEach(b => b.addEventListener('click', () => {{
  answers.push({{ trial: trials[idx], pick: b.dataset.pick }});
  idx++;
  if (idx >= trials.length) finish(); else renderTrial();
}}));
document.getElementById('btn-restart').addEventListener('click', start);
document.getElementById('btn-again').addEventListener('click', start);
document.getElementById('btn-theme').addEventListener('click', () => {{
  const cur = document.documentElement.getAttribute('data-theme');
  document.documentElement.setAttribute('data-theme', cur === 'dark' ? 'light' : 'dark');
}});
document.getElementById('btn-scale').addEventListener('click', () => {{
  scaleMode = scaleMode === 'dpr' ? '2x' : scaleMode === '2x' ? '1x' : 'dpr';
  applyScale();
}});
document.getElementById('btn-copy').addEventListener('click', () => {{
  let md = '### Native 2× Retina Blind A/B Results\\n\\n| # | Condition | A | B | Choice | Outcome |\\n|---|---|---|---|---|---|\\n';
  answers.forEach((a, i) => {{
    const la = a.trial.onIsA ? 'Auto' : 'Stock', lb = a.trial.onIsA ? 'Stock' : 'Auto';
    const out = a.pick === 'tie' ? 'Tie' : ((a.pick === 'A') === a.trial.onIsA ? 'Auto' : 'Stock');
    md += `| ${{i+1}} | ${{a.trial.item.label}} | ${{la}} | ${{lb}} | ${{a.pick}} | ${{out}} |\\n`;
  }});
  navigator.clipboard.writeText(md);
}});
document.getElementById('btn-json').addEventListener('click', () => {{
  const blob = new Blob([JSON.stringify({{ dpr: window.devicePixelRatio, answers: answers.map(a => ({{ id: a.trial.item.id, label: a.trial.item.label, onIsA: a.trial.onIsA, pick: a.pick }})) }}, null, 2)], {{ type: 'application/json' }});
  const u = URL.createObjectURL(blob); const a = document.createElement('a'); a.href = u; a.download = 'retina_2x_blind_results.json'; a.click(); URL.revokeObjectURL(u);
}});
start();
</script>
</body>
</html>
"""
    OUT_HTML.write_text(html, encoding="utf-8")
    print(f"Wrote {OUT_HTML} ({OUT_HTML.stat().st_size / 1024:.1f} KB, {len(payload)} native 2x Retina pairs)")


if __name__ == "__main__":
    main()
