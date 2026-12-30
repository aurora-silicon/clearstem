#!/usr/bin/env python3
"""
Interactive same-font visual comparison server & static contact-sheet generator
for Clearstem experimental PGOC / Hydraulic optical compensation.

Renders every panel directly through libpgoc_compare.so (FreeType + HarfBuzz +
exact C11 pipelines) — zero browser text-shaper/compositor contamination!

Usage:
  1. Interactive local web UI:
       python3 viewer.py --port 8765
     Then open http://127.0.0.1:8765 in any browser.
  2. Generate standalone contact-sheet PNGs (for headless review / PR attachments):
       python3 viewer.py --snapshot out_dir/
"""

import argparse
import base64
import ctypes
import io
import json
import os
import struct
import urllib.parse
import zlib
from http.server import BaseHTTPRequestHandler, HTTPServer

HERE = os.path.dirname(os.path.abspath(__file__))
LIB_PATH = os.path.join(HERE, "libpgoc_compare.so")

# Curated same-font catalog auto-discovered from installed system fonts
CANDIDATE_FONTS = [
    ("Inter Variable (TT)",           "/usr/share/fonts/TTF/InterVariable.ttf", 0, True),
    ("Adwaita Sans (TT)",             "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf", 0, False),
    ("Source Serif 4 Regular (CFF)",  "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf", 0, False),
    ("Source Serif 4 Variable (CFF2)","/usr/share/fonts/adobe-source-serif/SourceSerif4Variable-Roman.otf", 0, True),
    ("Source Serif 4 ExtraLight (CFF)","/usr/share/fonts/adobe-source-serif/SourceSerif4-ExtraLight.otf", 0, False),
    ("C059 Roman (CFF Serif)",        "/usr/share/fonts/gsfonts/C059-Roman.otf", 0, False),
    ("C059 Bold (CFF Serif)",         "/usr/share/fonts/gsfonts/C059-Bold.otf", 0, False),
    ("JetBrainsMono Regular (TT)",    "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf", 0, False),
    ("GeistMono Regular (TT)",        "/usr/share/fonts/OTF/GeistMono-Regular.otf", 0, False),
    ("Liberation Serif Regular (TT)", "/usr/share/fonts/liberation/LiberationSerif-Regular.ttf", 0, False),
    ("Noto Sans CJK JP (CFF)",        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 0, False),
    ("Noto Serif CJK JP Bold (CFF)",  "/usr/share/fonts/noto-cjk/NotoSerifCJK-Bold.ttc", 0, False),
    ("Unbroken Regular (Pixel TT)",   "/home/dj/.local/share/fonts/Unbroken-Regular.ttf", 0, False),
]

# Also discover fallback font paths dynamically
def discover_fonts():
    found = []
    seen = set()
    for label, path, idx, is_var in CANDIDATE_FONTS:
        if os.path.isfile(path) and (path, idx) not in seen:
            found.append({"id": str(len(found)), "label": label, "path": path, "index": idx, "variable": is_var})
            seen.add((path, idx))
    # Search common locations for Inter / Unbroken if alternate paths exist
    extras = [
        ("Inter Variable (TT)", "/usr/share/fonts/inter/InterVariable.ttf", 0, True),
        ("Unbroken Regular (Pixel TT)", "/tmp/unbroken/Unbroken-Regular.ttf", 0, False),
        ("DejaVu Sans (TT)", "/usr/share/fonts/TTF/DejaVuSans.ttf", 0, False),
        ("Noto Sans Regular (TT)", "/usr/share/fonts/noto/NotoSans-Regular.ttf", 0, False),
    ]
    for label, path, idx, is_var in extras:
        if os.path.isfile(path) and (path, idx) not in seen and not any(f["label"] == label for f in found):
            found.append({"id": str(len(found)), "label": label, "path": path, "index": idx, "variable": is_var})
            seen.add((path, idx))
    return found


# Panel definitions: (key, title, subtitle, geom_mode, comp_mode, default_strength_mult)
# geom_mode: 0=STOCK, 1=CORETEXT, 2=MACOS13, 3=PGOC, 4=HYDRAULIC
# comp_mode: 0=SRGB, 1=SKMASKGAMMA, 2=C2_TRUE, 3=C2_LUT, 4=LINEAR
PANELS = [
    ("stock",          "Stock (sRGB)",              "Unhinted + encoded sRGB",                         0, 0, 0.0),
    ("coretext",       "Clearstem coretext (main)", "TT/native-CFF darken + SkMaskGamma(1.8, 0.25)",   1, 1, 1.0),
    ("macos",          "Clearstem macOS (PR #13)",  "5 linear-luma buckets + encoded sRGB (5x cache)", 2, 0, 1.0),
    ("pgoc_weak_srgb", "PGOC (0.35x) + sRGB",       "Weak PGOC geometry + sRGB (1x cache, ~1.00 Ink)", 3, 0, 0.35),
    ("pgoc_srgb",      "PGOC + sRGB",               "Full PGOC geometry + sRGB (1x cache)",            3, 0, 1.0),
    ("pgoc_c2_lut",    "PGOC + C2_LUT (1D)",        "Full PGOC + cacheable 1D C2 LUT (1x cache)",      3, 3, 1.0),
    ("pgoc_c2",        "PGOC + C2 (Bg-Dep)",        "Full PGOC + true bg-dependent C2 (readback)",     3, 2, 1.0),
    ("pgoc_linear",    "PGOC + Linear Light",       "Full PGOC + exact IEC 61966-2-1 linear light",    3, 4, 1.0),
    ("hyd_c2_lut",     "Hydraulic (Simple) + C2_LUT","Simpler 2|A|/P model + 1D C2 LUT (1x cache)",    4, 3, 1.0),
]


def load_lib():
    lib = ctypes.CDLL(LIB_PATH)
    lib.pgoc_render_panel.argtypes = [
        ctypes.c_char_p, ctypes.c_int, ctypes.c_int,
        ctypes.c_double, ctypes.c_char_p,
        ctypes.c_int, ctypes.c_int, ctypes.c_int,
        ctypes.c_double, ctypes.c_int,
        ctypes.c_double, ctypes.c_double, ctypes.c_double, ctypes.c_double,
        ctypes.c_double, ctypes.c_double, ctypes.c_double, ctypes.c_int,
        ctypes.POINTER(ctypes.c_uint8), ctypes.c_int, ctypes.c_int,
        ctypes.POINTER(ctypes.c_double), ctypes.POINTER(ctypes.c_double),
        ctypes.POINTER(ctypes.c_double), ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_int),
    ]
    lib.pgoc_render_panel.restype = ctypes.c_int
    return lib


def encode_png_rgba(rgba_bytes: bytes, w: int, h: int) -> bytes:
    """Pure-stdlib PNG encoder (zero external deps)."""
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xffffffff)

    raw = bytearray()
    stride = w * 4
    for y in range(h):
        raw.append(0)
        raw.extend(rgba_bytes[y * stride:(y + 1) * stride])
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 6))
        + chunk(b"IEND", b"")
    )


def parse_hex_rgb(h: str):
    h = h.strip().lstrip("#")
    if len(h) != 6:
        return (0.0, 0.0, 0.0)
    return (int(h[0:2], 16) / 255.0, int(h[2:4], 16) / 255.0, int(h[4:6], 16) / 255.0)


def render_panel_png(lib, font_path, face_index, wght, ppem, text, hint, geom, comp,
                     strength, force_bypass, fg, fg_a, bg, bg_checker, w, h):
    buf = (ctypes.c_uint8 * (w * h * 4))()
    dx = ctypes.c_double(0.0)
    dy = ctypes.c_double(0.0)
    fgd = ctypes.c_double(0.0)
    byp = ctypes.c_int(0)
    cff = ctypes.c_int(0)
    rc = lib.pgoc_render_panel(
        font_path.encode("utf-8"), int(face_index), int(wght),
        float(ppem), text.encode("utf-8"),
        int(hint), int(geom), int(comp),
        float(strength), int(force_bypass),
        float(fg[0]), float(fg[1]), float(fg[2]), float(fg_a),
        float(bg[0]), float(bg[1]), float(bg[2]), int(bg_checker),
        buf, int(w), int(h),
        ctypes.byref(dx), ctypes.byref(dy), ctypes.byref(fgd),
        ctypes.byref(byp), ctypes.byref(cff),
    )
    if rc != 0:
        raise RuntimeError(f"pgoc_render_panel failed (rc={rc}) for {font_path}")
    png = encode_png_rgba(bytes(buf), w, h)
    meta = {
        "dx": round(dx.value, 3),
        "dy": round(dy.value, 3),
        "f_grid": round(fgd.value, 3),
        "pixel_bypass": bool(byp.value),
        "format": "CFF" if cff.value else "TrueType",
    }
    return png, meta


HTML_PAGE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Clearstem — Isolated Same-Font PGOC Comparison</title>
<style>
  :root { --bg: #0f1419; --card: #171e26; --border: #2a3441; --text: #e6edf3; --muted: #8b949e; --accent: #3fb950; }
  * { box-sizing: border-box; }
  body { margin: 0; font-family: system-ui, -apple-system, sans-serif; background: var(--bg); color: var(--text); }
  header { padding: 14px 20px; border-bottom: 1px solid var(--border); display: flex; flex-wrap: wrap; gap: 14px; align-items: center; background: #131920; }
  header h1 { margin: 0; font-size: 16px; font-weight: 600; margin-right: 12px; }
  .controls { display: flex; flex-wrap: wrap; gap: 12px; align-items: center; padding: 12px 20px; background: var(--card); border-bottom: 1px solid var(--border); font-size: 13px; }
  label { display: flex; align-items: center; gap: 6px; color: var(--muted); }
  select, input[type=text], input[type=number] { background: #0d1117; color: var(--text); border: 1px solid var(--border); border-radius: 5px; padding: 4px 8px; font-size: 13px; }
  input[type=range] { width: 96px; }
  .presets { display: flex; gap: 6px; flex-wrap: wrap; }
  button { background: #212936; color: var(--text); border: 1px solid var(--border); border-radius: 5px; padding: 4px 10px; cursor: pointer; font-size: 12px; }
  button:hover { border-color: var(--accent); }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(460px, 1fr)); gap: 14px; padding: 16px 20px; }
  .panel { background: var(--card); border: 1px solid var(--border); border-radius: 8px; overflow: hidden; }
  .panel-head { padding: 8px 12px; border-bottom: 1px solid var(--border); display: flex; justify-content: space-between; align-items: baseline; gap: 8px; }
  .panel-title { font-weight: 600; font-size: 13.5px; }
  .panel-meta { font-size: 11.5px; color: var(--muted); font-family: ui-monospace, monospace; }
  .panel-sub { font-size: 11.5px; color: var(--muted); padding: 4px 12px 6px; }
  .canvas-wrap { padding: 8px 12px 12px; overflow-x: auto; }
  .canvas-wrap img { display: block; image-rendering: pixelated; border: 1px solid #2b3542; }
  .note { padding: 0 20px 16px; font-size: 12px; color: var(--muted); }
</style>
</head>
<body>
<header>
  <h1>Clearstem — Isolated Same-Font Comparison (FreeType + HarfBuzz C11 Backend)</h1>
  <div class="presets">
    <button onclick="setColors('#000000','#ffffff',1,0)">BoW</button>
    <button onclick="setColors('#ffffff','#000000',1,0)">WoB</button>
    <button onclick="setColors('#e6edf3','#11161d',1,0)">Dark UI</button>
    <button onclick="setColors('#ff0000','#00ff00',1,0)">Red/Green Fringe</button>
    <button onclick="setColors('#194ce6','#ffffff',1,0)">Blue/White</button>
    <button onclick="setColors('#ffbf33','#1a1a1f',1,0)">Amber/Dark</button>
    <button onclick="setColors('#000000','#ffffff',0.5,1)">50% Alpha Checker</button>
  </div>
</header>
<div class="controls">
  <label>Font: <select id="font"></select></label>
  <label>Size (ppem): <input id="ppem" type="range" min="10" max="36" step="1" value="14"><span id="ppem_v">14</span></label>
  <label>Weight (var): <input id="wght" type="range" min="100" max="900" step="50" value="400"><span id="wght_v">400</span></label>
  <label>Strength: <input id="strength" type="range" min="0" max="1.5" step="0.05" value="1.0"><span id="str_v">1.00</span></label>
  <label>Hinting (orthogonal):
    <select id="hint">
      <option value="0" selected>None (default)</option>
      <option value="1">Slight (FT_LOAD_TARGET_LIGHT)</option>
    </select>
  </label>
  <label>Zoom:
    <select id="zoom">
      <option value="1" selected>1x (Native 1:1)</option>
      <option value="2">2x (Nearest)</option>
      <option value="3">3x (Nearest)</option>
      <option value="4">4x (Macro)</option>
    </select>
  </label>
  <label>FG: <input id="fg" type="color" value="#000000"></label>
  <label>BG: <input id="bg" type="color" value="#ffffff"></label>
  <label>FG Alpha: <input id="fga" type="range" min="0.2" max="1.0" step="0.1" value="1.0"><span id="fga_v">1.0</span></label>
  <label><input id="checker" type="checkbox"> Checker BG</label>
  <label><input id="optout" type="checkbox"> opticalcompensation=none</label>
  <label style="flex:1;min-width:260px;">Text: <input id="text" type="text" style="width:100%" value="Hamburgefonstiv aeog80# — Quick brown fox 12345"></label>
</div>
<div class="grid" id="grid"></div>
<div class="note">
  All panels render through the exact same C11 FreeType + HarfBuzz backend (<code>libpgoc_compare.so</code>) at 1:1 physical pixels (with optional nearest-neighbor macro zoom). Browser font rendering is never used for sample panels.
  <code>PGOC (0.35x) + sRGB</code> scales the strength slider by 0.35x so you can compare subtle sRGB-compatible compensation side-by-side.
</div>
<script>
let FONTS = [];
let PANELS = [];
let timer = null;

async function init() {
  const res = await fetch('/api/meta');
  const data = await res.json();
  FONTS = data.fonts;
  PANELS = data.panels;
  const sel = document.getElementById('font');
  for (const f of FONTS) {
    const opt = document.createElement('option');
    opt.value = f.id;
    opt.textContent = f.label;
    sel.appendChild(opt);
  }
  const grid = document.getElementById('grid');
  for (const p of PANELS) {
    const div = document.createElement('div');
    div.className = 'panel';
    div.innerHTML = `
      <div class="panel-head">
        <span class="panel-title">${p.title}</span>
        <span class="panel-meta" id="meta_${p.key}">...</span>
      </div>
      <div class="panel-sub">${p.subtitle}</div>
      <div class="canvas-wrap"><img id="img_${p.key}" alt="${p.title}"/></div>`;
    grid.appendChild(div);
  }
  for (const id of ['font','ppem','wght','strength','hint','zoom','fg','bg','fga','checker','optout','text']) {
    document.getElementById(id).addEventListener('input', scheduleRender);
  }
  renderAll();
}

function setColors(fg, bg, alpha, checker) {
  document.getElementById('fg').value = fg;
  document.getElementById('bg').value = bg;
  document.getElementById('fga').value = alpha;
  document.getElementById('checker').checked = !!checker;
  scheduleRender();
}

function scheduleRender() {
  document.getElementById('ppem_v').textContent = document.getElementById('ppem').value;
  document.getElementById('wght_v').textContent = document.getElementById('wght').value;
  document.getElementById('str_v').textContent = parseFloat(document.getElementById('strength').value).toFixed(2);
  document.getElementById('fga_v').textContent = parseFloat(document.getElementById('fga').value).toFixed(1);
  if (timer) clearTimeout(timer);
  timer = setTimeout(renderAll, 40);
}

async function renderAll() {
  const params = new URLSearchParams({
    font: document.getElementById('font').value,
    ppem: document.getElementById('ppem').value,
    wght: document.getElementById('wght').value,
    strength: document.getElementById('strength').value,
    hint: document.getElementById('hint').value,
    fg: document.getElementById('fg').value,
    bg: document.getElementById('bg').value,
    fga: document.getElementById('fga').value,
    checker: document.getElementById('checker').checked ? '1' : '0',
    optout: document.getElementById('optout').checked ? '1' : '0',
    text: document.getElementById('text').value,
  });
  const zoom = parseInt(document.getElementById('zoom').value, 10);
  const res = await fetch('/api/render?' + params.toString());
  const data = await res.json();
  for (const p of data.panels) {
    const img = document.getElementById('img_' + p.key);
    img.src = 'data:image/png;base64,' + p.png_b64;
    img.style.width = (data.width * zoom) + 'px';
    img.style.height = (data.height * zoom) + 'px';
    document.getElementById('meta_' + p.key).textContent =
      `${p.meta.format} | dx=${p.meta.dx.toFixed(3)}px dy=${p.meta.dy.toFixed(3)}px` +
      (p.meta.pixel_bypass ? ' | PIXEL-BYPASS' : '');
  }
}

init();
</script>
</body>
</html>
"""


def generate_contact_sheets(lib, fonts, out_dir):
    """Generate crisp multi-panel comparison PNGs for headless inspection & PR artifacts."""
    os.makedirs(out_dir, exist_ok=True)
    # Pick representative fonts: Inter Variable (TT), Source Serif 4 (CFF), Unbroken (if present)
    font_map = {f["label"]: f for f in fonts}
    tt_font = next((f for f in fonts if "Inter" in f["label"]), fonts[0])
    cff_font = next((f for f in fonts if "Source Serif 4 Regular" in f["label"] or "C059 Roman" in f["label"]), fonts[0])

    scenarios = [
        ("compare_inter_14_bow_wob.png", tt_font, 14, 400,
         "Hamburgefonstiv aeog80# Quick brown fox 0123456789",
         [(0, 0, 0), (1, 1, 1)], [(1, 1, 1), (0, 0, 0)], ["BoW (14 ppem, wght=400)", "WoB (14 ppem, wght=400)"]),
        ("compare_sourceserif_cff_14_22.png", cff_font, 14, 400,
         "Hamburgefonstiv aeog80# Typography & Serifs 1892",
         [(0, 0, 0), (0.95, 0.96, 0.98)], [(1, 1, 1), (0.09, 0.11, 0.14)], ["BoW (CFF 14 ppem)", "Dark UI (CFF 14 ppem)"]),
        ("compare_chromatic_fringe_16.png", tt_font, 16, 400,
         "Chromatic Fringe & Semi-Transparent Text aeog80",
         [(1.0, 0.0, 0.0), (0.1, 0.3, 0.9)], [(0.0, 1.0, 0.0), (1.0, 1.0, 1.0)], ["Red on Green (16 ppem)", "Blue on White (16 ppem)"]),
    ]

    show_panels = [PANELS[0], PANELS[1], PANELS[2], PANELS[3], PANELS[4], PANELS[5], PANELS[6], PANELS[7], PANELS[8]]

    for fname, font, ppem, wght, text, fgs, bgs, col_labels in scenarios:
        pw, ph = 460, int(ppem * 2.5) + 18
        label_w = 210
        gap = 8
        header_h = 34
        row_h = ph + 16
        total_w = label_w + len(fgs) * (pw + gap) + 16
        total_h = header_h + len(show_panels) * row_h + 16

        # Assemble via SVG referencing base64 PNGs -> rsvg-convert for crisp annotated labels!
        svg = [
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{total_w}" height="{total_h}" viewBox="0 0 {total_w} {total_h}">',
            '<style>text { font-family: "Inter","Adwaita Sans","Liberation Sans",sans-serif; fill: #e6edf3; } '
            '.hd { font-size: 13px; font-weight: 700; } .lb { font-size: 12px; font-weight: 600; } '
            '.mt { font-size: 10px; fill: #8b949e; font-family: monospace; }</style>',
            f'<rect width="{total_w}" height="{total_h}" fill="#0f1419"/>',
            f'<text x="14" y="22" class="hd">{font["label"]}</text>',
        ]
        for ci, cl in enumerate(col_labels):
            cx = label_w + ci * (pw + gap)
            svg.append(f'<text x="{cx}" y="22" class="hd">{cl}</text>')

        for ri, (key, title, sub, geom, comp, smult) in enumerate(show_panels):
            ry = header_h + ri * row_h
            svg.append(f'<text x="14" y="{ry + 18}" class="lb">{title}</text>')
            meta_txt = ""
            for ci in range(len(fgs)):
                png, meta = render_panel_png(
                    lib, font["path"], font["index"], wght, ppem, text,
                    0, geom, comp, 1.0 * smult if geom in (3, 4) else 1.0,
                    0, fgs[ci], 1.0, bgs[ci], 0, pw, ph
                )
                if ci == 0:
                    meta_txt = f'{meta["format"]} dx={meta["dx"]:.3f}px dy={meta["dy"]:.3f}px'
                b64 = base64.b64encode(png).decode("ascii")
                cx = label_w + ci * (pw + gap)
                svg.append(f'<image x="{cx}" y="{ry}" width="{pw}" height="{ph}" href="data:image/png;base64,{b64}"/>')
                svg.append(f'<rect x="{cx}" y="{ry}" width="{pw}" height="{ph}" fill="none" stroke="#2a3441"/>')
            svg.append(f'<text x="14" y="{ry + 34}" class="mt">{meta_txt}</text>')
        svg.append("</svg>")

        svg_path = os.path.join(out_dir, fname.replace(".png", ".svg"))
        png_path = os.path.join(out_dir, fname)
        open(svg_path, "w").write("\n".join(svg))
        import subprocess
        subprocess.run(["rsvg-convert", "-o", png_path, svg_path], check=True)
        os.remove(svg_path)
        print(f"[OK] Generated contact sheet: {png_path}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=8765)
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--snapshot", default="", help="Write static comparison PNGs to directory and exit")
    args = ap.parse_args()

    lib = load_lib()
    fonts = discover_fonts()
    if not fonts:
        raise SystemExit("No system fonts found for comparison.")

    if args.snapshot:
        generate_contact_sheets(lib, fonts, args.snapshot)
        return

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, fmt, *a):
            pass

        def do_GET(self):
            u = urllib.parse.urlparse(self.path)
            if u.path == "/":
                body = HTML_PAGE.encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
                return

            if u.path == "/api/meta":
                payload = json.dumps({
                    "fonts": fonts,
                    "panels": [{"key": k, "title": t, "subtitle": s} for k, t, s, *_ in PANELS],
                }).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)
                return

            if u.path == "/api/render":
                q = urllib.parse.parse_qs(u.query)
                fid = int(q.get("font", ["0"])[0])
                font = fonts[max(0, min(len(fonts) - 1, fid))]
                ppem = max(8.0, min(64.0, float(q.get("ppem", ["14"])[0])))
                wght = int(q.get("wght", ["400"])[0]) if font["variable"] else 0
                strength = max(0.0, min(2.0, float(q.get("strength", ["1.0"])[0])))
                hint = int(q.get("hint", ["0"])[0])
                fg = parse_hex_rgb(q.get("fg", ["#000000"])[0])
                bg = parse_hex_rgb(q.get("bg", ["#ffffff"])[0])
                fga = max(0.05, min(1.0, float(q.get("fga", ["1.0"])[0])))
                checker = int(q.get("checker", ["0"])[0])
                optout = int(q.get("optout", ["0"])[0])
                text = q.get("text", ["Hamburgefonstiv aeog80#"])[0][:160]

                w = 430
                h = max(44, int(ppem * 2.4) + 20)
                out_panels = []
                for key, title, sub, geom, comp, smult in PANELS:
                    eff_str = strength * smult if geom in (3, 4) else (strength if geom == 2 else 1.0)
                    png, meta = render_panel_png(
                        lib, font["path"], font["index"], wght, ppem, text,
                        hint, geom, comp, eff_str, optout,
                        fg, fga, bg, checker, w, h
                    )
                    out_panels.append({
                        "key": key,
                        "png_b64": base64.b64encode(png).decode("ascii"),
                        "meta": meta,
                    })
                payload = json.dumps({"width": w, "height": h, "panels": out_panels}).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)
                return

            self.send_response(404)
            self.end_headers()

    srv = HTTPServer((args.host, args.port), Handler)
    print(f"Clearstem PGOC Interactive Comparator running at http://{args.host}:{args.port}")
    print(f"Loaded {len(fonts)} fonts via {LIB_PATH}. Press Ctrl+C to stop.")
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
