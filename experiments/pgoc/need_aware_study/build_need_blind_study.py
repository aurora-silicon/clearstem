#!/usr/bin/env python3
"""Build a self-contained, cryptographically blinded 1x / 2x / 3x A/B study HTML
comparing Frozen Unified Auto, Experimental AutoNeed, and Stock (Off).

All 18 native-resolution lossless PNG pairs (zero framebuffer resampling) are embedded
as base64 data URIs with opaque runtime-randomized A/B ordering and sealed labels.
"""

import base64
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent
MANIFEST = ROOT / "stimuli_manifest.json"
STIM_DIR = ROOT / "stimuli"
OUT_HTML = ROOT / "need_aware_blind_study.html"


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
            "scale": item["scale"],
            "logical_px": item["logical_px"],
            "ppem": item["ppem"],
            "polarity": item["polarity"],
            "w": item["width"],
            "h": item["height"],
            "mode_a": item["mode_a"],
            "mode_b": item["mode_b"],
            "img_a": b64_png(STIM_DIR / item["file_a"]),
            "img_b": b64_png(STIM_DIR / item["file_b"]),
        })

    data_json = json.dumps(payload, separators=(",", ":"))
    html = f"""<!doctype html>
<html lang="en" data-theme="light">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Clearstem — Frozen Auto vs Need-Aware AutoNeed Blind A/B Study (1×/2×/3×)</title>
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
main{{max-width:1280px;margin:24px auto;padding:0 24px 48px}}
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
.grid{{display:grid;grid-template-columns:repeat(auto-fill,minmax(200px,1fr));gap:8px;margin-bottom:12px}}
.stat{{border:1px solid var(--border);border-radius:6px;padding:10px 12px;background:var(--sub)}}
.stat span{{display:block;font-size:11px;color:var(--muted)}}
.stat strong{{display:block;font-family:ui-monospace,Menlo,monospace;font-size:15px;margin-top:2px}}
.hidden{{display:none!important}}
</style>
</head>
<body>
<header>
  <div>
    <div class="brand">Clearstem · Need-Aware AutoNeed vs Frozen Auto Blind Study</div>
    <div class="meta">18 native-resolution trials across 1×, 2× Retina, and 3× · Zero resampling · Labels sealed until completion</div>
  </div>
  <div class="controls">
    <button id="btn-scale">Scale: 1:1 Physical</button>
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
      <strong>Need-Aware AutoNeed Blind Study — Unblinded Results</strong>
      <div class="controls">
        <button id="btn-copy">Copy Markdown</button>
        <button id="btn-json">Download JSON</button>
        <button class="solid" id="btn-again">Run Again</button>
      </div>
    </div>
    <div class="stack">
      <div class="grid" id="summary-grid"></div>
      <table>
        <thead><tr><th>#</th><th>Condition</th><th>Sample A</th><th>Sample B</th><th>Choice</th><th>Winner</th></tr></thead>
        <tbody id="results-body"></tbody>
      </table>
    </div>
  </div>
</main>
<script>
const ITEMS = {data_json};
const MODE_LABEL = {{ stock: 'Stock (Off)', frozen_auto: 'Frozen Auto', auto_need: 'AutoNeed (Candidate)' }};
let scaleMode = 'dpr'; // 'dpr' = 1:1 physical pixels on your monitor, 'logical' = divide by trial scale, 'raw' = 100% CSS px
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
  const t = trials[idx];
  const sc = t ? t.scale : 2;
  const btn = document.getElementById('btn-scale');
  for (const id of ['img-a', 'img-b']) {{
    const img = document.getElementById(id);
    const nw = Number(img.dataset.nw || 800);
    if (scaleMode === 'dpr') {{
      img.style.width = (nw / dpr) + 'px';
      btn.textContent = `Scale: 1:1 Physical (dpr=${{dpr.toFixed(2)}})`;
    }} else if (scaleMode === 'logical') {{
      img.style.width = (nw / sc) + 'px';
      btn.textContent = `Scale: Logical (${{sc}}× -> 1× CSS)`;
    }} else {{
      img.style.width = nw + 'px';
      btn.textContent = 'Scale: 100% Raw Pixels';
    }}
  }}
}}

function start() {{
  trials = shuffle(ITEMS).map(item => {{
    const swap = randBit();
    return {{
      ...item,
      leftMode: swap ? item.mode_b : item.mode_a,
      rightMode: swap ? item.mode_a : item.mode_b,
      leftSrc: swap ? item.img_b : item.img_a,
      rightSrc: swap ? item.img_a : item.img_b,
    }};
  }});
  idx = 0;
  answers = [];
  document.getElementById('trial-view').classList.remove('hidden');
  document.getElementById('results-view').classList.add('hidden');
  renderTrial();
}}

function renderTrial() {{
  const t = trials[idx];
  document.getElementById('trial-progress').textContent = `Trial ${{idx + 1}} of ${{trials.length}}`;
  document.getElementById('trial-desc').textContent = `${{t.label}} · ${{t.logical_px}} px @ ${{t.scale}}× (${{t.ppem}} ppem) · ${{t.polarity === 'dark' ? 'Dark (WoB)' : 'Light (BoW)'}}`;
  const a = document.getElementById('img-a');
  const b = document.getElementById('img-b');
  a.dataset.nw = t.w;
  b.dataset.nw = t.w;
  a.src = t.leftSrc;
  b.src = t.rightSrc;
  applyScale();
}}

function finish() {{
  document.getElementById('trial-view').classList.add('hidden');
  document.getElementById('results-view').classList.remove('hidden');

  const tallies = {{
    vsAuto_need: 0, vsAuto_frozen: 0, vsAuto_tie: 0,
    vsStock_need: 0, vsStock_stock: 0, vsStock_tie: 0,
    s1_need: 0, s1_frozen: 0, s1_tie: 0,
    s2_need: 0, s2_frozen: 0, s2_tie: 0,
  }};

  const tbody = document.getElementById('results-body');
  tbody.innerHTML = '';
  answers.forEach((a, i) => {{
    const t = a.trial;
    const winner = a.pick === 'tie' ? 'tie' : (a.pick === 'A' ? t.leftMode : t.rightMode);
    const pair = [t.mode_a, t.mode_b].sort().join('+');
    if (pair === 'auto_need+frozen_auto') {{
      if (winner === 'auto_need') tallies.vsAuto_need++;
      else if (winner === 'frozen_auto') tallies.vsAuto_frozen++;
      else tallies.vsAuto_tie++;
      if (t.scale === 1) {{
        if (winner === 'auto_need') tallies.s1_need++;
        else if (winner === 'frozen_auto') tallies.s1_frozen++;
        else tallies.s1_tie++;
      }} else if (t.scale === 2) {{
        if (winner === 'auto_need') tallies.s2_need++;
        else if (winner === 'frozen_auto') tallies.s2_frozen++;
        else tallies.s2_tie++;
      }}
    }} else {{
      if (winner === 'auto_need') tallies.vsStock_need++;
      else if (winner === 'stock') tallies.vsStock_stock++;
      else tallies.vsStock_tie++;
    }}
    const tr = document.createElement('tr');
    tr.innerHTML = `<td>${{i + 1}}</td><td>${{t.label}} · ${{t.logical_px}}px @ ${{t.scale}}× (${{t.ppem}}ppem, ${{t.polarity}})</td>`
      + `<td>${{MODE_LABEL[t.leftMode]}}</td><td>${{MODE_LABEL[t.rightMode]}}</td>`
      + `<td>${{a.pick === 'tie' ? 'Tie' : 'Sample ' + a.pick}}</td>`
      + `<td><strong>${{winner === 'tie' ? 'Tie' : MODE_LABEL[winner]}}</strong></td>`;
    tbody.appendChild(tr);
  }});

  document.getElementById('summary-grid').innerHTML = `
    <div class="stat"><span>AutoNeed vs Frozen Auto (All)</span><strong>${{tallies.vsAuto_need}}W · ${{tallies.vsAuto_frozen}}L · ${{tallies.vsAuto_tie}}T</strong></div>
    <div class="stat"><span>1× Aesthetic Parity (AutoNeed vs Auto)</span><strong>${{tallies.s1_need}}W · ${{tallies.s1_frozen}}L · ${{tallies.s1_tie}}T</strong></div>
    <div class="stat"><span>2× Retina (AutoNeed vs Frozen Auto)</span><strong>${{tallies.s2_need}}W · ${{tallies.s2_frozen}}L · ${{tallies.s2_tie}}T</strong></div>
    <div class="stat"><span>2×/3× (AutoNeed vs Stock)</span><strong>${{tallies.vsStock_need}}W · ${{tallies.vsStock_stock}}L · ${{tallies.vsStock_tie}}T</strong></div>
  `;
}}

function exportMd() {{
  const lines = [
    '# Clearstem Need-Aware AutoNeed Blind A/B Study Results',
    `Display DPR: ${{window.devicePixelRatio || 1}}, Scale Mode: ${{scaleMode}}`,
    '',
    '| # | Condition | Sample A | Sample B | Choice | Winner |',
    '|---|---|---|---|---|---|',
  ];
  answers.forEach((a, i) => {{
    const t = a.trial;
    const winner = a.pick === 'tie' ? 'Tie' : MODE_LABEL[a.pick === 'A' ? t.leftMode : t.rightMode];
    lines.push(`| ${{i + 1}} | ${{t.label}} ${{t.logical_px}}px@${{t.scale}}x (${{t.ppem}}ppem ${{t.polarity}}) | ${{MODE_LABEL[t.leftMode]}} | ${{MODE_LABEL[t.rightMode]}} | ${{a.pick}} | ${{winner}} |`);
  }});
  return lines.join('\\n');
}}

document.querySelectorAll('.pick').forEach(btn => btn.addEventListener('click', () => {{
  answers.push({{ trial: trials[idx], pick: btn.dataset.pick }});
  idx++;
  if (idx >= trials.length) finish(); else renderTrial();
}}));
document.getElementById('btn-restart').addEventListener('click', start);
document.getElementById('btn-again').addEventListener('click', start);
document.getElementById('btn-scale').addEventListener('click', () => {{
  scaleMode = scaleMode === 'dpr' ? 'logical' : (scaleMode === 'logical' ? 'raw' : 'dpr');
  applyScale();
}});
document.getElementById('btn-theme').addEventListener('click', () => {{
  const cur = document.documentElement.getAttribute('data-theme');
  document.documentElement.setAttribute('data-theme', cur === 'dark' ? 'light' : 'dark');
}});
document.getElementById('btn-copy').addEventListener('click', async () => {{
  const md = exportMd();
  try {{ await navigator.clipboard.writeText(md); }} catch (_) {{ window.prompt('Copy Markdown:', md); }}
}});
document.getElementById('btn-json').addEventListener('click', () => {{
  const blob = new Blob([JSON.stringify({{ dpr: window.devicePixelRatio || 1, scaleMode, answers: answers.map(a => ({{ id: a.trial.id, leftMode: a.trial.leftMode, rightMode: a.trial.rightMode, pick: a.pick }})) }}, null, 2)], {{ type: 'application/json' }});
  const url = URL.createObjectURL(blob);
  const el = document.createElement('a');
  el.href = url; el.download = 'clearstem_autoneed_blind_results.json'; el.click();
  URL.revokeObjectURL(url);
}});

start();
</script>
</body>
</html>
"""
    OUT_HTML.write_text(html, encoding="utf-8")
    print(f"Wrote {OUT_HTML} ({OUT_HTML.stat().st_size / 1024:.1f} KB, {len(payload)} native 1x/2x/3x pairs)")


if __name__ == "__main__":
    main()
