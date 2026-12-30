#!/usr/bin/env python3
"""Build a self-contained, strictly blind A/B preference evaluation HTML bundle.

Reads stimuli_manifest.json + stimuli/s_*.png (NEVER reads key_sealed.json!) so
no method names, algorithm labels, or unblinding hints can ever leak into the
participant-facing HTML/JS bundle.
"""

import base64
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
MANIFEST_PATH = os.path.join(HERE, "stimuli_manifest.json")
OUT_HTML = os.path.join(HERE, "blind_study.html")

with open(MANIFEST_PATH, "r", encoding="utf-8") as f:
    manifest = json.load(f)

# Embed only blind stimulus IDs and their base64 PNGs (exclude large_display 56px from active A/B pairs
# or keep it as an explicit sanity check scenario — keep 7 active reading scenarios = 42 unique pairs + 6 hidden repeats = 48 trials)
scenarios = []
images_b64 = {}
for sc in manifest["scenarios"]:
    if sc["id"] == "large_display":
        continue
    scenarios.append({
        "id": sc["id"],
        "label": sc["label"],
        "width": sc["width"],
        "height": sc["height"],
        "stimuli": sc["stimuli"],
    })
    for sid in sc["stimuli"]:
        p = os.path.join(HERE, "stimuli", f"{sid}.png")
        with open(p, "rb") as imgf:
            images_b64[sid] = "data:image/png;base64," + base64.b64encode(imgf.read()).decode("ascii")

payload_json = json.dumps({"scenarios": scenarios, "images": images_b64}, separators=(",", ":"))

HTML_TEMPLATE = f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Clearstem Blind Typography Preference Evaluation</title>
<style>
  :root {{ --bg:#111318; --card:#191d24; --border:#2b313d; --fg:#e8ecf2; --muted:#9aa4b5; --accent:#5b9cf6; }}
  * {{ box-sizing:border-box; }}
  body {{ margin:0; font-family:system-ui,-apple-system,sans-serif; background:var(--bg); color:var(--fg); line-height:1.5; }}
  .wrap {{ max-width:1180px; margin:0 auto; padding:24px; }}
  .card {{ background:var(--card); border:1px solid var(--border); border-radius:10px; padding:20px; margin-bottom:18px; }}
  h1 {{ margin:0 0 8px 0; font-size:22px; }}
  .muted {{ color:var(--muted); font-size:14px; }}
  .row {{ display:flex; gap:14px; flex-wrap:wrap; align-items:center; }}
  .grid2 {{ display:grid; grid-template-columns:1fr 1fr; gap:18px; margin:16px 0; }}
  @media (max-width:1140px) {{ .grid2 {{ grid-template-columns:1fr; }} }}
  .panel {{ border:2px solid var(--border); border-radius:8px; padding:12px; background:#0d0f13; text-align:center; cursor:pointer; transition:border-color .12s; }}
  .panel:hover {{ border-color:var(--accent); }}
  .panel-hdr {{ display:flex; justify-content:space-between; margin-bottom:8px; font-size:13px; color:var(--muted); }}
  .img-box {{ overflow:auto; display:flex; justify-content:center; align-items:center; min-height:124px; }}
  .stim-img {{ display:block; image-rendering:pixelated; image-rendering:crisp-edges; border:1px solid #2b313d; }}
  button {{ background:#242a35; color:var(--fg); border:1px solid #3a4252; border-radius:7px; padding:9px 16px; font-size:14px; cursor:pointer; }}
  button.primary {{ background:var(--accent); color:#0b0e14; border-color:var(--accent); font-weight:600; }}
  button:hover {{ filter:brightness(1.08); }}
  select, input {{ background:#11141a; color:var(--fg); border:1px solid #3a4252; border-radius:6px; padding:7px 10px; font-size:14px; }}
  .bar {{ height:8px; background:#232833; border-radius:4px; overflow:hidden; margin:10px 0 14px; }}
  .bar > div {{ height:100%; background:var(--accent); transition:width .2s; }}
  .kbd {{ display:inline-block; padding:1px 6px; border:1px solid #444d5e; border-radius:4px; font-size:12px; color:#cbd5e1; background:#141820; }}
  .hidden {{ display:none; }}
</style>
</head>
<body>
<div class="wrap">
  <div id="setup" class="card">
    <h1>Independent Blind Typography Preference Study</h1>
    <p class="muted">
      You will compare pairs of pixel-exact typography samples rendered by anonymized engines.
      Method labels are completely absent from this page. Choose whichever sample looks cleaner,
      more comfortable to read, and closer to natural typography (or choose <b>Tie</b> if indistinguishable).
    </p>
    <div class="row" style="margin:14px 0;">
      <label>Display Type:
        <select id="meta-panel">
          <option value="ips-lcd">IPS / LCD (RGB subpixel)</option>
          <option value="oled">OLED / QD-OLED</option>
          <option value="hidpi-retina">HiDPI / Retina (&ge;180 PPI)</option>
          <option value="other">Other / Unknown</option>
        </select>
      </label>
      <label>OS / Desktop:
        <select id="meta-os">
          <option value="linux">Linux</option>
          <option value="macos">macOS</option>
          <option value="windows">Windows</option>
          <option value="other">Other</option>
        </select>
      </label>
      <label>Study Length:
        <select id="meta-len">
          <option value="full">Full (48 trials: all 42 pairs + 6 reliability checks)</option>
          <option value="quick">Quick (24 trials: 20 pairs + 4 reliability checks)</option>
        </select>
      </label>
      <label>Reviewer Handle (optional): <input id="meta-id" placeholder="anonymous" size="14"></label>
    </div>
    <p class="muted">
      Detected <code>devicePixelRatio = <span id="dpr-val"></span></code>.
      <span id="dpr-tip">Keep browser zoom at 100% for crisp 1:1 native pixels.</span>
    </p>
    <p class="muted" style="font-size:12px;">
      <b>Offline &amp; Privacy-First:</b> This single HTML file contains all stimuli inline, sends zero network requests,
      and stores zero method names. When finished, you can download your anonymized JSON or copy a compact Markdown block
      to share in feedback threads.
    </p>
    <button class="primary" id="btn-start">Start Blind Evaluation</button>
  </div>

  <div id="trial" class="card hidden">
    <div class="row" style="justify-content:space-between;">
      <div><b id="trial-title"></b> <span class="muted" id="trial-counter"></span></div>
      <div class="row">
        <button id="btn-native" title="Toggle 1:1 physical device pixel scaling">Scale: 1x CSS</button>
        <button id="btn-zoom" title="Toggle 2x nearest-neighbor loupe (Z)">Loupe: OFF <span class="kbd">Z</span></button>
      </div>
    </div>
    <div class="bar"><div id="prog" style="width:0%"></div></div>
    <div class="grid2">
      <div class="panel" id="panel-a">
        <div class="panel-hdr"><span><b>Option A</b> <span class="kbd">A</span></span><span id="id-a"></span></div>
        <div class="img-box"><img id="img-a" class="stim-img" alt="Option A"></div>
      </div>
      <div class="panel" id="panel-b">
        <div class="panel-hdr"><span><b>Option B</b> <span class="kbd">B</span></span><span id="id-b"></span></div>
        <div class="img-box"><img id="img-b" class="stim-img" alt="Option B"></div>
      </div>
    </div>
    <div class="row" style="justify-content:center; margin-top:12px;">
      <button class="primary" id="btn-a">Prefer A <span class="kbd">A</span></button>
      <button id="btn-tie">Indistinguishable / Tie <span class="kbd">T</span></button>
      <button class="primary" id="btn-b">Prefer B <span class="kbd">B</span></button>
    </div>
  </div>

  <div id="done" class="card hidden">
    <h1>Evaluation Complete</h1>
    <p class="muted" id="done-summary"></p>
    <p class="muted">
      Thank you! Share your anonymized results using either button below (zero method labels are stored in this file;
      maintainers unblind locally with <code>python3 analyze_study.py &lt;responses.json&gt;</code> using cluster-bootstrapped statistics).
    </p>
    <div class="row" style="margin:14px 0;">
      <button class="primary" id="btn-dl">Download Response JSON</button>
      <button class="primary" id="btn-copy-md">Copy GitHub Feedback Markdown</button>
      <button id="btn-copy">Copy Raw JSON</button>
    </div>
    <p class="muted" id="copy-status" style="min-height:18px;font-size:12px;"></p>
    <pre id="out-preview" style="max-height:240px;overflow:auto;background:#0c0e12;padding:12px;border-radius:6px;font-size:12px;"></pre>
  </div>
</div>
<script>
const DATA = {payload_json};
const dprInit = window.devicePixelRatio || 1;
document.getElementById("dpr-val").textContent = String(dprInit);
if (Math.abs(dprInit - 1) > 0.01) {{
  document.getElementById("dpr-tip").textContent =
    "Non-1.0x scaling detected — keep browser zoom at 100% and consider toggling 'Scale: 1:1 Device Px' during trials to avoid browser resampling.";
}}

function randInt(n) {{
  const a = new Uint32Array(1);
  crypto.getRandomValues(a);
  return a[0] % n;
}}
function shuffle(arr) {{
  for (let i = arr.length - 1; i > 0; i--) {{
    const j = randInt(i + 1);
    [arr[i], arr[j]] = [arr[j], arr[i]];
  }}
  return arr;
}}

let trials = [];
let responses = [];
let cur = 0;
let trialStartMs = 0;
let zoom2x = false;
let nativeDpr = false;
let usedZoomThisTrial = false;
let sessionMeta = {{}};

function buildTrials(mode) {{
  let all = [];
  for (const sc of DATA.scenarios) {{
    const s = sc.stimuli;
    for (let i = 0; i < s.length; i++) {{
      for (let j = i + 1; j < s.length; j++) {{
        const flip = randInt(2) === 1;
        all.push({{
          scenario: sc.id,
          label: sc.label,
          width: sc.width,
          height: sc.height,
          left: flip ? s[j] : s[i],
          right: flip ? s[i] : s[j],
          is_repeat: false,
          pair_key: sc.id + ":" + [s[i], s[j]].sort().join("|")
        }});
      }}
    }}
  }}
  shuffle(all);
  if (mode === "quick") all = all.slice(0, 20);
  const nRep = mode === "quick" ? 4 : 6;
  const repeats = all.slice(0, nRep).map(t => ({{
    ...t,
    left: t.right,
    right: t.left,
    is_repeat: true
  }}));
  return shuffle(all.concat(repeats));
}}

function applyImgScale() {{
  const dpr = window.devicePixelRatio || 1;
  const baseScale = nativeDpr ? (1 / dpr) : 1;
  const mult = zoom2x ? 2 : 1;
  const sc = baseScale * mult;
  for (const id of ["img-a", "img-b"]) {{
    const el = document.getElementById(id);
    const t = trials[cur];
    if (!t) continue;
    el.style.width = Math.round(t.width * sc) + "px";
    el.style.height = Math.round(t.height * sc) + "px";
  }}
  document.getElementById("btn-native").textContent = nativeDpr ? "Scale: 1:1 Device Px" : "Scale: 1x CSS";
  document.getElementById("btn-zoom").innerHTML = (zoom2x ? "Loupe: 2x ON " : "Loupe: OFF ") + '<span class="kbd">Z</span>';
}}

function showTrial() {{
  if (cur >= trials.length) {{ finish(); return; }}
  const t = trials[cur];
  usedZoomThisTrial = zoom2x;
  trialStartMs = performance.now();
  document.getElementById("trial-title").textContent = t.label;
  document.getElementById("trial-counter").textContent = `Trial ${{cur + 1}} / ${{trials.length}}`;
  document.getElementById("prog").style.width = `${{Math.round(100 * cur / trials.length)}}%`;
  document.getElementById("id-a").textContent = t.left;
  document.getElementById("id-b").textContent = t.right;
  document.getElementById("img-a").src = DATA.images[t.left];
  document.getElementById("img-b").src = DATA.images[t.right];
  applyImgScale();
}}

function record(choice) {{
  if (cur >= trials.length) return;
  const t = trials[cur];
  const winner = choice === "A" ? t.left : (choice === "B" ? t.right : "TIE");
  responses.push({{
    trial_index: cur,
    scenario: t.scenario,
    left: t.left,
    right: t.right,
    choice: choice,
    winner: winner,
    pair_key: t.pair_key,
    is_repeat: t.is_repeat,
    used_loupe_2x: usedZoomThisTrial,
    native_dpr_mode: nativeDpr,
    rt_ms: Math.round(performance.now() - trialStartMs)
  }});
  cur++;
  showTrial();
}}

function finish() {{
  document.getElementById("trial").classList.add("hidden");
  document.getElementById("done").classList.remove("hidden");
  // Blinded intra-rater duplicate agreement check (never reveals method identities)
  const byPair = {{}};
  for (const r of responses) {{
    (byPair[r.pair_key] = byPair[r.pair_key] || []).push(r.winner);
  }}
  let dupChecks = 0, dupAgree = 0;
  for (const w of Object.values(byPair)) {{
    if (w.length >= 2) {{
      dupChecks++;
      if (w[0] === w[1]) dupAgree++;
    }}
  }}
  const pct = dupChecks > 0 ? Math.round(100 * dupAgree / dupChecks) : 100;
  document.getElementById("done-summary").textContent =
    `Completed ${{responses.length}} blinded trials (${{sessionMeta.panel}}, ${{sessionMeta.os}}, DPR ${{sessionMeta.dpr}}). ` +
    `Blinded repeat-pair consistency: ${{dupAgree}}/${{dupChecks}} (${{pct}}%).`;

  const out = {{
    study_version: "clearstem-blind-study-v1",
    completed_utc: new Date().toISOString(),
    meta: sessionMeta,
    responses: responses
  }};
  const txt = JSON.stringify(out, null, 2);
  const compact = JSON.stringify(out);
  const mdBlock =
    `### Clearstem Blind Typography Study Submission\\n` +
    `- **Reviewer:** \\`${{sessionMeta.reviewer}}\\` | **Panel:** \\`${{sessionMeta.panel}}\\` | **OS:** \\`${{sessionMeta.os}}\\` | **DPR:** \\`${{sessionMeta.dpr}}\\` | **Mode:** \\`${{sessionMeta.mode}}\\` | **Repeat consistency:** \\`${{dupAgree}}/${{dupChecks}} (${{pct}}%)\\`\\n\\n` +
    `<details><summary>Anonymized Response JSON (${{responses.length}} trials)</summary>\\n\\n\\`\\`\\`json\\n${{compact}}\\n\\`\\`\\`\\n</details>\\n`;
  document.getElementById("out-preview").textContent = txt;
  const setStatus = msg => {{ document.getElementById("copy-status").textContent = msg; }};
  document.getElementById("btn-dl").onclick = () => {{
    const blob = new Blob([txt], {{type: "application/json"}});
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = `clearstem_blind_response_${{Date.now()}}.json`;
    a.click();
    setStatus("Downloaded anonymized response JSON.");
  }};
  document.getElementById("btn-copy-md").onclick = () => {{
    navigator.clipboard.writeText(mdBlock).then(
      () => setStatus("Copied GitHub Markdown feedback block to clipboard — paste directly into an issue or PR comment."),
      () => setStatus("Clipboard copy blocked by browser; please use Download Response JSON.")
    );
  }};
  document.getElementById("btn-copy").onclick = () => {{
    navigator.clipboard.writeText(txt).then(
      () => setStatus("Copied raw JSON to clipboard."),
      () => setStatus("Clipboard copy blocked by browser; please use Download Response JSON.")
    );
  }};
}}

document.getElementById("btn-start").onclick = () => {{
  sessionMeta = {{
    reviewer: (document.getElementById("meta-id").value || "anonymous").trim(),
    panel: document.getElementById("meta-panel").value,
    os: document.getElementById("meta-os").value,
    mode: document.getElementById("meta-len").value,
    dpr: window.devicePixelRatio || 1,
    screen_w: window.screen.width,
    screen_h: window.screen.height
  }};
  trials = buildTrials(sessionMeta.mode);
  responses = [];
  cur = 0;
  document.getElementById("setup").classList.add("hidden");
  document.getElementById("trial").classList.remove("hidden");
  showTrial();
}};
document.getElementById("panel-a").onclick = () => record("A");
document.getElementById("panel-b").onclick = () => record("B");
document.getElementById("btn-a").onclick = () => record("A");
document.getElementById("btn-b").onclick = () => record("B");
document.getElementById("btn-tie").onclick = () => record("T");
document.getElementById("btn-zoom").onclick = () => {{ zoom2x = !zoom2x; if (zoom2x) usedZoomThisTrial = true; applyImgScale(); }};
document.getElementById("btn-native").onclick = () => {{ nativeDpr = !nativeDpr; applyImgScale(); }};
document.addEventListener("keydown", e => {{
  if (document.getElementById("trial").classList.contains("hidden")) return;
  const k = e.key.toLowerCase();
  if (k === "a") record("A");
  else if (k === "b") record("B");
  else if (k === "t") record("T");
  else if (k === "z") {{ zoom2x = !zoom2x; if (zoom2x) usedZoomThisTrial = true; applyImgScale(); }}
}});
</script>
</body>
</html>
"""

with open(OUT_HTML, "w", encoding="utf-8") as f:
    f.write(HTML_TEMPLATE)

# Verify strict blinding: zero method names appear anywhere in blind_study.html!
html_lower = HTML_TEMPLATE.lower()
for forbidden in ["coretext", "pgoc_035", "unified_auto"]:
    assert forbidden not in html_lower, f"Blinding violation: {forbidden} found in blind_study.html!"
print(f"Built strictly blinded study bundle: {OUT_HTML} ({len(HTML_TEMPLATE) // 1024} KB, {len(images_b64)} embedded stimuli, 0 method labels)")
