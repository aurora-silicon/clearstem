#!/usr/bin/env python3
"""
Live Chromium 159.0.8154.112 (Skia + Fontations) Positioning, Scaling & Subpixel Probe

Uses exact corpus font /usr/share/fonts/inter/InterVariable.ttf via @font-face in headless
Chromium across --force-device-scale-factor ∈ {1.0, 1.25, 1.333333, 1.5, 1.75, 2.0}.
Measures:
  1. DOM Range.getBoundingClientRect().width for kerning pairs & 520-char paragraph
  2. Wrapped line count (420px CSS column) across 100%..200% scaling
  3. Actual rendered screenshot pixel centroids of 'H' placed at CSS left = (16 + k/16)px
     to empirically verify Chromium's Linux 1x vs HiDPI subpixel positioning behavior!
"""

import csv
import json
import math
import os
import re
import struct
import subprocess
import sys
import tempfile
import zlib

INTER_PATH = "/usr/share/fonts/inter/InterVariable.ttf"
LATIN_PARAGRAPH = (
    "Typography in modern desktop environments depends on two distinct stages: "
    "OpenType shaping and glyph rasterization. When a layout engine prematurely rounds "
    "each glyph advance to an integer pixel boundary, subtle kerning pairs such as AV, "
    "To, Wa, Ty, LT, Ve, Yo, P., and F, collapse into coarse staircase steps. Across a "
    "full line of ordinary prose, individual rounding residuals accumulate into visible "
    "word-spacing jitter, uneven rhythm around narrow characters like i, l, r, t, and f, "
    "and unexpected line-break reflows whenever display scaling changes from 100% to 125%, "
    "133%, 150%, 175%, or 200%."
)
KERN_PAIRS = ["AV", "To", "Wa", "Ty", "LT", "Ve", "Yo", "P.", "F,", "Te", "Va", "We"]
SCALES = [1.0, 1.25, 4.0 / 3.0, 1.5, 1.75, 2.0]


def read_png_rgba(path):
    with open(path, "rb") as f:
        data = f.read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos = 8
    w = h = bit_depth = color_type = 0
    idat = bytearray()
    while pos < len(data):
        length = struct.unpack(">I", data[pos:pos + 4])[0]
        ctype = data[pos + 4:pos + 8]
        chunk = data[pos + 8:pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            w, h, bit_depth, color_type = struct.unpack(">IIBB", chunk[:10])
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break
    raw = zlib.decompress(bytes(idat))
    bpp = 4 if color_type == 6 else 3
    stride = w * bpp
    out = bytearray(h * stride)
    for y in range(h):
        ft = raw[y * (stride + 1)]
        src = raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)]
        row = bytearray(stride)
        for i in range(stride):
            a = row[i - bpp] if i >= bpp else 0
            b = out[(y - 1) * stride + i] if y > 0 else 0
            c = out[(y - 1) * stride + i - bpp] if (y > 0 and i >= bpp) else 0
            if ft == 0:
                val = src[i]
            elif ft == 1:
                val = (src[i] + a) & 0xFF
            elif ft == 2:
                val = (src[i] + b) & 0xFF
            elif ft == 3:
                val = (src[i] + ((a + b) >> 1)) & 0xFF
            elif ft == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                val = (src[i] + pr) & 0xFF
            else:
                val = src[i]
            row[i] = val
        out[y * stride:(y + 1) * stride] = row
    return w, h, bpp, bytes(out)


def build_html():
    pair_spans = "\n".join(
        f'<span class="m" id="pair_{i}">{p}</span>' for i, p in enumerate(KERN_PAIRS)
    )
    phase_divs = "\n".join(
        f'<div class="ph" style="top:{10 + k * 28}px; left:{20.0 + k / 16.0:.6f}px;">H</div>'
        for k in range(16)
    )
    return f"""<!doctype html>
<html>
<head>
<meta charset="utf-8">
<style>
@font-face {{
  font-family: 'CorpusInter';
  src: url('file://{INTER_PATH}') format('truetype');
  font-weight: 100 900;
  font-style: normal;
}}
html, body {{
  margin: 0;
  padding: 0;
  background: #ffffff;
  color: #000000;
  font-family: 'CorpusInter', sans-serif;
  font-size: 14px;
  font-weight: 400;
  font-kerning: normal;
  -webkit-font-smoothing: antialiased;
}}
.m {{ display: inline-block; white-space: pre; }}
#para_nowrap {{ display: inline-block; white-space: nowrap; }}
#para_wrap {{ width: 420px; line-height: 20px; }}
#phases {{ position: relative; width: 120px; height: 480px; background: #fff; }}
.ph {{ position: absolute; font-size: 14px; line-height: 20px; margin: 0; padding: 0; }}
</style>
</head>
<body>
<div id="phases">{phase_divs}</div>
<div style="position:absolute; left:200px; top:0;">
  {pair_spans}
  <div id="para_nowrap">{LATIN_PARAGRAPH}</div>
  <div id="para_wrap">{LATIN_PARAGRAPH}</div>
</div>
<pre id="out"></pre>
<script>
document.fonts.ready.then(() => {{
  const res = {{ dpr: window.devicePixelRatio, pairs: {{}} }};
  const pairNames = {json.dumps(KERN_PAIRS)};
  for (let i = 0; i < pairNames.length; i++) {{
    const el = document.getElementById('pair_' + i);
    res.pairs[pairNames[i]] = el.getBoundingClientRect().width;
  }}
  res.para_nowrap_w = document.getElementById('para_nowrap').getBoundingClientRect().width;
  const pw = document.getElementById('para_wrap');
  const range = document.createRange();
  range.selectNodeContents(pw);
  const rects = Array.from(range.getClientRects()).filter(r => r.width > 1);
  // Count distinct line Y tops
  const ys = [];
  for (const r of rects) {{
    if (!ys.some(y => Math.abs(y - r.top) < 2.0)) ys.push(r.top);
  }}
  res.wrap_lines = ys.length;
  // Also measure exact glyph-run canvas measureText
  const c = document.createElement('canvas');
  const g = c.getContext('2d');
  g.font = "400 14px 'CorpusInter'";
  res.canvas_para_w = g.measureText({json.dumps(LATIN_PARAGRAPH)}).width;
  document.getElementById('out').textContent = 'JSON_RESULT:' + JSON.stringify(res) + ':END_JSON';
}});
</script>
</body>
</html>"""


def measure_phase_centroids(png_path, scale):
    w, h, bpp, buf = read_png_rgba(png_path)
    xcoms = []
    hashes = set()
    for k in range(16):
        y0 = int(round((10 + k * 28) * scale))
        y1 = min(h, int(round((10 + k * 28 + 24) * scale)))
        x0 = max(0, int(round(14 * scale)))
        x1 = min(w, int(round(48 * scale)))
        s = 0.0
        sx = 0.0
        hv = 2166136261
        for y in range(y0, y1):
            base = y * w * bpp
            for x in range(x0, x1):
                r = buf[base + x * bpp]
                g = buf[base + x * bpp + 1]
                b = buf[base + x * bpp + 2]
                # Black on white -> ink coverage = 1 - luminance
                cov = 1.0 - (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0
                q = int(round(cov * 255))
                hv = ((hv ^ q) * 16777619) & 0xFFFFFFFF
                if cov > 0.005:
                    s += cov
                    sx += (x + 0.5) * cov
        xcom_dev = (sx / s) if s > 0 else -1.0
        xcoms.append(xcom_dev)
        hashes.add(hv)
    # Compare device-pixel centroid progression against exact dx * scale
    errs = []
    for k in range(16):
        expected_dev = xcoms[0] + (k / 16.0) * scale
        errs.append(abs(xcoms[k] - expected_dev))
    max_e = max(errs)
    rms_e = math.sqrt(sum(e * e for e in errs) / len(errs))
    return max_e, rms_e, len(hashes)


def main():
    out_csv = sys.argv[1] if len(sys.argv) > 1 else "results/live_chromium_probe.csv"
    # Read design-space ground truth from live_pango_gtk4_probe.csv if present, or compute via ctypes?
    # Better: read design_val directly from live_pango_gtk4_probe.csv!
    design = {}
    pango_csv = os.path.join(os.path.dirname(out_csv), "live_pango_gtk4_probe.csv")
    if os.path.exists(pango_csv):
        with open(pango_csv) as f:
            for r in csv.DictReader(f):
                if r["mode"] == "pango_clearstem_hintnone":
                    design[r["metric_type"]] = float(r["design_val"])

    with tempfile.TemporaryDirectory(prefix="chromium-pos-") as tmp:
        html_path = os.path.join(tmp, "probe.html")
        with open(html_path, "w") as f:
            f.write(build_html())

        rows = []
        for sc in SCALES:
            udir = os.path.join(tmp, f"prof_{sc:.3f}")
            png_path = os.path.join(tmp, f"shot_{sc:.3f}.png")
            # 1) Dump DOM for layout metrics
            cmd_dom = [
                "chromium", "--headless=new", "--disable-gpu",
                f"--user-data-dir={udir}",
                "--window-size=900,520",
                f"--force-device-scale-factor={sc:.6f}",
                "--virtual-time-budget=2000",
                "--dump-dom",
                f"file://{html_path}"
            ]
            p_dom = subprocess.run(cmd_dom, capture_output=True, text=True, timeout=30)
            m = re.search(r"JSON_RESULT:(\{.*?\}):END_JSON", p_dom.stdout, re.S)
            if not m:
                print(f"WARN: Chromium DOM parse failed at scale={sc}: {p_dom.stderr[:300]}", file=sys.stderr)
                continue
            data = json.loads(m.group(1))

            # 2) Screenshot for live rasterized pixel centroid measurement
            cmd_shot = [
                "chromium", "--headless=new", "--disable-gpu",
                f"--user-data-dir={udir}",
                "--window-size=900,520",
                f"--force-device-scale-factor={sc:.6f}",
                "--virtual-time-budget=2000",
                f"--screenshot={png_path}",
                f"file://{html_path}"
            ]
            subprocess.run(cmd_shot, capture_output=True, text=True, timeout=30)
            max_ce_dev, rms_ce_dev, n_hashes = measure_phase_centroids(png_path, sc)

            d_para = design.get("paragraph_logical_w", 0.0)
            para_w = data["para_nowrap_w"]
            para_err = abs(para_w - d_para) if d_para else 0.0
            para_rel = (para_err / d_para * 100.0) if d_para else 0.0
            rows.append([
                "chromium_159", f"chromium_dpr_{sc:.2f}", "paragraph_logical_w",
                "14.0", f"{sc:.4f}", f"{14.0*sc:.3f}",
                f"{d_para:.3f}", f"{para_w:.3f}", f"{para_err:.3f}", f"{para_rel:.4f}",
                str(data["wrap_lines"]), f"canvas_w={data['canvas_para_w']:.3f}"
            ])
            rows.append([
                "chromium_159", f"chromium_dpr_{sc:.2f}", "centroid_phase_err_devpx",
                "14.0", f"{sc:.4f}", f"{14.0*sc:.3f}",
                "0.0000", f"{max_ce_dev:.4f}", f"{max_ce_dev:.4f}", "0.000",
                str(n_hashes), f"rms_devpx={rms_ce_dev:.4f};distinct_hashes={n_hashes}"
            ])

            pair_errs = []
            for pair in KERN_PAIRS:
                dp = design.get(f"pair_{pair}", 0.0)
                mp = data["pairs"][pair]
                ep = abs(mp - dp) if dp else 0.0
                pair_errs.append(ep)
                if abs(sc - 1.0) < 1e-3 or abs(sc - 1.25) < 1e-3 or abs(sc - 2.0) < 1e-3:
                    rows.append([
                        "chromium_159", f"chromium_dpr_{sc:.2f}", f"pair_{pair}",
                        "14.0", f"{sc:.4f}", f"{14.0*sc:.3f}",
                        f"{dp:.4f}", f"{mp:.4f}", f"{ep:.4f}", f"{(ep/dp*100.0) if dp else 0.0:.3f}",
                        "1", ""
                    ])
            print(f"Chromium 159 scale={sc:6.4f} (dpr={data['dpr']:.4f}) | para_w={para_w:7.2f}px (err={para_rel:5.2f}%, lines={data['wrap_lines']}) | pair_mean_err={sum(pair_errs)/len(pair_errs):.4f}px | centroid_max={max_ce_dev:.4f}devpx rms={rms_ce_dev:.4f} distinct={n_hashes}")

        with open(out_csv, "w", newline="") as f:
            w = csv.writer(f)
            w.writerow(["stack", "mode", "metric_type", "logical_px", "scale", "device_ppem",
                        "design_val", "measured_val", "abs_err", "rel_err_pct", "lines", "extra"])
            w.writerows(rows)


if __name__ == "__main__":
    main()
