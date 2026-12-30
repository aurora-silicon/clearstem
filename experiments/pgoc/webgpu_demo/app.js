import {
  ClearstemEngine,
  hexToSrgb,
  srgbToLinear3,
  srgbFromLinear1,
} from './webgpu_engine.js?v=20261228-3';

const VIEW_NAMES = ['split', 'clearstem', 'stock', 'diff'];
const MODE_SLUGS = ['off', 'auto', 'pgoc', 'hydraulic', 'linear_hdr'];

function track(name, data) {
  window.ClearstemTelemetry?.track(name, data);
}
function trackDebounced(key, name, data, waitMs = 600) {
  window.ClearstemTelemetry?.trackDebounced(key, name, data, waitMs);
}
function viewportClass() {
  const w = window.innerWidth || 0;
  return w <= 680 ? 'mobile' : w <= 1080 ? 'tablet' : 'desktop';
}

const BUNDLED_FONTS = [
  { id: 'ibm-plex-sans', group: 'Sans · UI & Reading', name: 'IBM Plex Sans — UI Neo-Grotesque (VF)', url: './fonts/IBMPlexSans-Variable.ttf' },
  { id: 'geist', group: 'Sans · UI & Reading', name: 'Geist Sans — Modern UI (VF)', url: './fonts/Geist-Variable.ttf' },
  { id: 'atkinson', group: 'Sans · UI & Reading', name: 'Atkinson Hyperlegible Next — Legibility (VF)', url: './fonts/AtkinsonHyperlegibleNext-Variable.ttf' },
  { id: 'inter', group: 'Sans · UI & Reading', name: 'Inter Variable — Baseline Sans (VF)', url: './fonts/InterVariable.ttf' },
  { id: 'literata', group: 'Serif · Editorial & Screen', name: 'Literata — Screen Book Serif (VF)', url: './fonts/Literata-Variable.ttf' },
  { id: 'ibm-plex-serif', group: 'Serif · Editorial & Screen', name: 'IBM Plex Serif — Sturdy Editorial', url: './fonts/IBMPlexSerif-Regular.ttf' },
  { id: 'source-serif-smtext', group: 'Serif · Editorial & Screen', name: 'Source Serif 4 SmText — Optical Small Text', url: './fonts/SourceSerif4SmText-Regular.otf' },
  { id: 'source-serif', group: 'Serif · Editorial & Screen', name: 'Source Serif 4 Regular — Baseline CFF', url: './fonts/SourceSerif4-Regular.otf' },
  { id: 'jetbrains-mono', group: 'Monospace · Code', name: 'JetBrains Mono — Code (VF)', url: './fonts/JetBrainsMono-Variable.ttf' },
  { id: 'ibm-plex-mono', group: 'Monospace · Code', name: 'IBM Plex Mono — Technical Code', url: './fonts/IBMPlexMono-Regular.ttf' },
  { id: 'noto-mono', group: 'Monospace · Code', name: 'Noto Sans Mono — Baseline Code', url: './fonts/NotoSansMono-Regular.ttf' },
  { id: 'noto-arabic', group: 'RTL · Arabic', name: 'Noto Sans Arabic — RTL GSUB/GPOS', url: './fonts/NotoSansArabic-Regular.ttf' },
];
const BUNDLED_FONT_MAP = new Map(BUNDLED_FONTS.map((f) => [f.id, f]));
const MAX_WASM_SLOTS = 8;

const SCENARIO_PRESETS = {
  ui_light: {
    fontId: 'ibm-plex-sans', size: 14, wght: 400, dpr: 1, mode: 1, strength: 1.0,
    fg: '#111111', bg: '#ffffff', rtl: 0,
    text: 'Clearstem optical compensation preserves counter geometry, fine hairlines, and crisp vertical stem weight across every glyph.\n\nThe quick brown fox jumps over 0123456789 lazy dogs. Hamburgefonstiv — Aa Bb Cc Ee Gg Mm Rr Ww. Designed for effortless long-form reading on desktop displays without sacrificing open apertures in e, a, s, g, and 8.\n\nStatus: 200 OK · Latency: 1.42 ms · 99.98% uptime · Drag the divider left and right to compare unmodified outlines against Unified Auto.',
  },
  ui_dark: {
    fontId: 'geist', size: 14, wght: 400, dpr: 1, mode: 1, strength: 1.0,
    fg: '#ededed', bg: '#0a0a0a', rtl: 0,
    text: 'Dark-mode interface typography stays crisp without white-on-dark halo bloom or plugged 1-px counters.\n\nFile  Edit  Selection  View  Go  Run  Terminal  Help · 14 px Geist Sans Regular · Unified Auto sRGB.\n\nCompare vertical stems, diagonal strokes (v, w, x, z), and tight interior counters (e, a, s, 8) across the vertical split curtain.',
  },
  serif: {
    fontId: 'literata', size: 18, wght: 400, dpr: 1, mode: 1, strength: 1.0,
    fg: '#1c1917', bg: '#f8f6f1', rtl: 0,
    text: 'Typography exists to honor content. Notice how thin serifs and fine crossbars keep their delicate modulation while main vertical stems gain balanced visual authority.\n\n“Good design is as little design as possible.” — Dieter Rams',
  },
  code: {
    fontId: 'jetbrains-mono', size: 13, wght: 400, dpr: 1, mode: 1, strength: 1.0,
    fg: '#e4e4e7', bg: '#0a0a0a', rtl: 0,
    text: 'fn clearstem_polish_auto_srgb_u8(c: u32, l: u32, r: u32, t: u32, b: u32, eff: u32) -> u32 {\n    let m4 = max(max(l, r), max(t, b));\n    if (m4 <= 140) { return c; } // hairline & dot guard\n    let conc = (c * (255 - c) + 127) / 255;\n    return min(c + ((eff * conc) >> 16), 255);\n}',
  },
  thin: {
    fontId: 'geist', size: 16, wght: 200, dpr: 1, mode: 1, strength: 1.0,
    fg: '#ededed', bg: '#0a0a0a', rtl: 0,
    text: 'Ultra-light variable weight (wght = 200) tests Clearstem’s proportional thin-stem ramp and core-support ridge guard.\n\nSubpixel hairlines avoid bloated fringes while strokes remain legible and even.',
  },
  arabic: {
    fontId: 'noto-arabic', size: 22, wght: 400, dpr: 1, mode: 1, strength: 1.0,
    fg: '#111111', bg: '#ffffff', rtl: 1,
    text: 'الطباعة الرقمية الحديثة تجمع بين جمال الخط العربي ودقة العرض الهندسي على الشاشات.\nكليرستيم يحافظ على النقاط والتشكيل والوصلات الدقيقة دون طمس.',
  },
  diacritics: {
    fontId: 'ibm-plex-sans', size: 15, wght: 400, dpr: 1, mode: 1, strength: 1.0,
    fg: '#111111', bg: '#ffffff', rtl: 0,
    text: 'Detached dots & diacritics: ï î í ì ë ê é è ö ô ó ò ü û ú ù ñ ç å ø æ ß ł ż ź ć ń ś.\n\nVietnamese & Czech stress test: Tiếng Việt có nhiều dấu thanh điệu — Příliš žluťoučký kůň úpěl ďábelské ódy.',
  },
  linear_hdr: {
    fontId: 'ibm-plex-sans', size: 15, wght: 400, dpr: 1, mode: 4, strength: 1.0,
    fg: '#111111', bg: '#ffffff', rtl: 0,
    text: 'Linear HDR Unified mode composites in true physical linear light (rgba16float -> IEC sRGB).\n\nDrag the split curtain to compare unmodified linear-light text (left, washed-out dark ink) against Clearstem Linear HDR (right, foreground-luminance-conditioned).',
  },
  bypass58: {
    fontId: 'ibm-plex-sans', size: 58, wght: 400, dpr: 1, mode: 1, strength: 1.0,
    fg: '#111111', bg: '#ffffff', rtl: 0,
    text: '58 px Display Bypass\nExact 0 px diff',
  },
};

const REF_GALLERY = {
  ui_light: {
    src: './refs/sheet_ui_light.png',
    caption: 'UI Sans on Light Surface (13–18 px): Captured macOS CoreText reference alongside Linux FreeType Stock and Clearstem Unified Auto.',
  },
  ui_dark: {
    src: './refs/sheet_ui_dark.png',
    caption: 'UI Sans on Dark Surface (13–18 px): Dark-mode comparison showing Clearstem Unified Auto avoiding white-on-dark bloom while keeping stroke contrast crisp.',
  },
  serif_light: {
    src: './refs/sheet_serif_light.png',
    caption: 'Editorial Serif on Light Surface: High-contrast serif strokes where PGOC v2 anisotropic analysis protects thin crossbars and serifs.',
  },
  thin_dark: {
    src: './refs/sheet_thin_dark.png',
    caption: 'Thin Weight on Dark Surface: Demonstrates thin-stem proportional cap (rho_thin) and core-support ridge guard on subpixel strokes.',
  },
  japanese_dark: {
    src: './refs/sheet_japanese_dark.png',
    caption: 'Dense Japanese CJK on Dark Surface: High-contour-density kanji and kana where PGOC v2 clearance caps prevent interior strokes from fusing.',
  },
  grid_light: {
    src: './refs/sheet_grid_light.png',
    caption: 'Pixel-Grid Strike Protection: Automatic strike-level grid alignment detector (mean f_grid >= 0.85) cleanly bypasses pixel-snapped fonts.',
  },
};

const MODE_LABELS = {
  0: { short: 'OFF (STOCK)', tag: 'Stock Unmodified' },
  1: { short: 'CLEARSTEM AUTO', tag: 'Unified Auto sRGB' },
  2: { short: 'PGOC CUSTOM', tag: 'PGOC Geometry-Only' },
  3: { short: 'HYDRAULIC', tag: 'Hydraulic 2|A|/P' },
  4: { short: 'LINEAR HDR', tag: 'Linear HDR Unified' },
};

const BLIND_TRIALS_SPEC = [
  { id: 'ui_light_14', label: 'IBM Plex Sans · Light · 14 px', fontId: 'ibm-plex-sans', size: 14, wght: 400, mode: 1, fg: '#111111', bg: '#ffffff', rtl: 0, text: 'The quick brown fox jumps over 1234567890 lazy dogs.\nInterface readability across body copy and dense tables.' },
  { id: 'ui_dark_14', label: 'Geist Sans · Dark · 14 px', fontId: 'geist', size: 14, wght: 400, mode: 1, fg: '#ededed', bg: '#0a0a0a', rtl: 0, text: 'Dark-mode interface copy with crisp edges and open counters.\nFile  Edit  View  Selection  Terminal  Window  Help' },
  { id: 'serif_17', label: 'Literata Serif · Paper · 17 px', fontId: 'literata', size: 17, wght: 400, mode: 1, fg: '#1c1917', bg: '#f8f6f1', rtl: 0, text: 'Typography exists to honor content. Good proportions keep long-form reading effortless and serene.' },
  { id: 'code_13', label: 'JetBrains Mono · Dark · 13 px', fontId: 'jetbrains-mono', size: 13, wght: 400, mode: 1, fg: '#e4e4e7', bg: '#0a0a0a', rtl: 0, text: 'let boost = (eff_q8 * ((gv * gc) >> 8) * conc) >> 16;\nassert_eq!(cpu_mask[i], gpu_mask[i]);' },
  { id: 'thin_16', label: 'Geist Thin 200 · Dark · 16 px', fontId: 'geist', size: 16, wght: 200, mode: 1, fg: '#ededed', bg: '#0a0a0a', rtl: 0, text: 'Delicate thin weight strokes remain crisp and balanced across lowercase curves and diagonals.' },
  { id: 'micro_11', label: 'Atkinson Hyperlegible · Light · 11 px', fontId: 'atkinson', size: 11, wght: 400, mode: 1, fg: '#111111', bg: '#ffffff', rtl: 0, text: 'Small 11 px caption text, timestamps 14:28:09, badges, and compact status indicators.' },
  { id: 'linear_15', label: 'Linear-Light Blend · Light · 15 px', fontId: 'ibm-plex-sans', size: 15, wght: 400, mode: 4, fg: '#111111', bg: '#ffffff', rtl: 0, text: 'True linear-light compositing: compare unmodified linear alpha against Clearstem Linear HDR.' },
  { id: 'arabic_21', label: 'Arabic RTL · Light · 21 px', fontId: 'noto-arabic', size: 21, wght: 400, mode: 1, fg: '#111111', bg: '#ffffff', rtl: 1, text: 'الطباعة الرقمية الحديثة تجمع بين جمال الخط العربي ودقة العرض الهندسي.' },
];

const engineSlotState = new WeakMap();

const state = {
  engine: null,
  fontMetas: new Map(),
  fontBytes: new Map(),
  fontFetches: new Map(),
  nextUploadId: 1,
  fontId: 'ibm-plex-sans',
  size: 14,
  wght: 400,
  dpr: 1,
  dprManual: false,
  rawPixels: false,
  viewportDevBox: null,
  pixelMapping: null,
  mode: 1,
  strength: 1.0,
  fg: '#111111',
  bg: '#ffffff',
  rtl: 0,
  text: SCENARIO_PRESETS.ui_light.text,
  viewMode: 0,
  splitRatio: 0.5,
  selectedDiag: 0,
  inspZoom: 10,
  rendering: false,
  pendingRender: false,
  shellTheme: 'light',
  blindEngineA: null,
  blindEngineB: null,
  blindTrials: [],
  blindIdx: 0,
  blindAnswers: [],
  blindReady: false,
};

const $ = (id) => document.getElementById(id);

function normalizeHex(raw) {
  if (!raw) return null;
  let s = raw.trim().toLowerCase();
  if (!s.startsWith('#')) s = '#' + s;
  if (/^#[0-9a-f]{3}$/.test(s)) {
    return '#' + s[1] + s[1] + s[2] + s[2] + s[3] + s[3];
  }
  return /^#[0-9a-f]{6}$/.test(s) ? s : null;
}

function setShellTheme(theme) {
  state.shellTheme = theme === 'dark' ? 'dark' : 'light';
  document.documentElement.setAttribute('data-theme', state.shellTheme);
  try {
    localStorage.setItem('clearstem_shell_theme', state.shellTheme);
  } catch (_) {}
}

function initShellTheme() {
  let saved = null;
  try { saved = localStorage.getItem('clearstem_shell_theme'); } catch (_) {}
  if (saved === 'dark' || saved === 'light') {
    setShellTheme(saved);
  } else {
    const prefersDark = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches;
    setShellTheme(prefersDark ? 'dark' : 'light');
  }
}

function syncColorInputs() {
  $('input-fg').value = state.fg;
  $('input-bg').value = state.bg;
  $('input-fg-hex').value = state.fg;
  $('input-bg-hex').value = state.bg;
  $('canvas-dropzone').style.background = state.bg;
  document.querySelectorAll('#theme-chips .swatch-btn').forEach((c) =>
    c.classList.toggle('active', c.dataset.fg.toLowerCase() === state.fg.toLowerCase() && c.dataset.bg.toLowerCase() === state.bg.toLowerCase())
  );
}

function setBackendBadge(engine) {
  const pill = $('backend-badge');
  const label = $('backend-label');
  if (engine.backend === 'webgpu') {
    const ts = engine.hasTimestampQuery ? ' · Timers' : '';
    label.textContent = `WebGPU${ts}`;
    pill.className = 'status-pill is-ok';
    pill.title = engine.adapterInfo ? `WebGPU Adapter: ${engine.adapterInfo}` : 'WebGPU Active';
  } else {
    label.textContent = 'WASM Canvas2D';
    pill.className = 'status-pill is-warn';
    pill.title = engine.adapterInfo || 'WebGPU unavailable; running exact WASM fallback';
  }
}

function updateSizeRegimeBadge() {
  const effPpem = state.size * state.dpr;
  const el = $('size-regime-badge');
  $('val-size').textContent = String(state.size);
  $('val-dpr-ppem').textContent = `${effPpem.toFixed(1)} ppem`;
  if (state.mode === 0) {
    el.textContent = 'Off';
    el.className = 'regime-tag bypass';
  } else if (effPpem >= 56) {
    el.textContent = 'Bypass';
    el.className = 'regime-tag bypass';
  } else if (effPpem > 32) {
    el.textContent = 'Taper';
    el.className = 'regime-tag taper';
  } else {
    el.textContent = 'Active';
    el.className = 'regime-tag';
  }
}

function getEngineSlots(engine) {
  let entry = engineSlotState.get(engine);
  if (!entry) {
    entry = { byFontId: new Map(), bySlot: new Array(MAX_WASM_SLOTS).fill(null), lru: [] };
    engineSlotState.set(engine, entry);
  }
  return entry;
}

async function fetchFontBytes(fontId) {
  if (state.fontBytes.has(fontId)) return state.fontBytes.get(fontId);
  if (state.fontFetches.has(fontId)) return state.fontFetches.get(fontId);
  const info = BUNDLED_FONT_MAP.get(fontId);
  if (!info) throw new Error(`Unknown font: ${fontId}`);
  const p = (async () => {
    const resp = await fetch(info.url);
    if (!resp.ok) throw new Error(`Failed to fetch ${info.url} (${resp.status})`);
    const buf = await resp.arrayBuffer();
    state.fontBytes.set(fontId, buf);
    return buf;
  })();
  state.fontFetches.set(fontId, p);
  try {
    return await p;
  } finally {
    state.fontFetches.delete(fontId);
  }
}

async function ensureFontInEngine(engine, fontId) {
  const slots = getEngineSlots(engine);
  if (slots.byFontId.has(fontId)) {
    const existing = slots.byFontId.get(fontId);
    slots.lru = slots.lru.filter((id) => id !== fontId);
    slots.lru.push(fontId);
    return existing;
  }
  const buf = await fetchFontBytes(fontId);
  let targetSlot = slots.bySlot.findIndex((id) => id === null);
  if (targetSlot < 0) {
    const evictId = slots.lru.shift();
    targetSlot = slots.byFontId.get(evictId) ?? 0;
    slots.byFontId.delete(evictId);
  }
  const meta = engine.loadFont(targetSlot, buf);
  slots.byFontId.set(fontId, targetSlot);
  slots.bySlot[targetSlot] = fontId;
  slots.lru.push(fontId);
  state.fontMetas.set(fontId, meta);
  return targetSlot;
}

function updateFontControls() {
  const meta = state.fontMetas.get(state.fontId);
  const wghtGroup = $('wght-group');
  const wghtSlider = $('slider-wght');
  if (!meta) {
    const info = BUNDLED_FONT_MAP.get(state.fontId);
    $('font-meta-line').textContent = info ? `Loading ${info.name.split(' — ')[0]}…` : 'Loading font…';
    return;
  }
  const fmt = meta.isCff ? 'CFF OTF' : 'TrueType';
  const vfStr = meta.hasWght ? `VF wght ${meta.wghtMin}–${meta.wghtMax}` : 'Static';
  $('font-meta-line').textContent = `${fmt} · ${meta.numGlyphs.toLocaleString()} glyphs · ${meta.unitsPerEm} UPEM · ${vfStr}`;
  if (meta.hasWght) {
    wghtGroup.classList.remove('disabled');
    wghtSlider.disabled = false;
    wghtSlider.min = String(meta.wghtMin);
    wghtSlider.max = String(meta.wghtMax);
    state.wght = Math.max(meta.wghtMin, Math.min(meta.wghtMax, state.wght));
    wghtSlider.value = String(state.wght);
    $('val-wght').textContent = String(Math.round(state.wght));
  } else {
    wghtGroup.classList.add('disabled');
    wghtSlider.disabled = true;
    $('val-wght').textContent = 'Static';
  }
}

function updateWipeUI() {
  const overlay = $('wipe-overlay');
  const frame = $('canvas-dropzone');
  const handle = $('wipe-handle');
  const canvas = $('gpu-canvas');
  if (canvas && overlay) {
    overlay.style.width = canvas.style.width || '100%';
    overlay.style.height = canvas.style.height || '100%';
    overlay.style.transform = canvas.style.transform || '';
  }
  if (state.viewMode === 0) {
    overlay.classList.remove('hidden');
    frame.classList.remove('no-split');
    handle.style.left = `${(state.splitRatio * 100).toFixed(2)}%`;
    $('wipe-left-label').textContent = state.mode === 4 ? 'UNMODIFIED LINEAR' : 'STOCK';
    $('wipe-right-label').textContent = MODE_LABELS[state.mode]?.short || 'CLEARSTEM';
  } else {
    overlay.classList.add('hidden');
    frame.classList.add('no-split');
  }
}

function getDprCssQuantum(dpr) {
  // Smallest integer CSS pixel step `q` such that `q * dpr` is an integer device pixel.
  // Eliminates Blink/WebKit 1/64-px LayoutUnit quantization that otherwise triggers resampling!
  for (let q = 1; q <= 12; q++) {
    if (Math.abs(q * dpr - Math.round(q * dpr)) < 0.005) return q;
  }
  return 1;
}

function findIntegerDeviceShift(coordCss, deviceDpr) {
  const frac0 = Math.abs(coordCss * deviceDpr - Math.round(coordCss * deviceDpr));
  if (frac0 < 0.005) return 0;
  const q = getDprCssQuantum(deviceDpr);
  if (Math.abs(q * deviceDpr - Math.round(q * deviceDpr)) < 0.005) {
    // Ceil to the next exact integer multiple of `q` CSS pixels so the shift is >= 0,
    // exact in 1/64-px LayoutUnits, and lands on an exact integer physical pixel.
    const targetCss = Math.ceil(coordCss / q) * q;
    return targetCss - coordCss;
  }
  const rawShift = (Math.round(coordCss * deviceDpr) - coordCss * deviceDpr) / deviceDpr;
  return Math.round(rawShift * 64) / 64;
}

function snapCanvasToDevicePixels(canvas, deviceDpr) {
  if (!canvas || !Number.isFinite(deviceDpr) || deviceDpr <= 0) return { dxCss: 0, dyCss: 0 };
  canvas.style.transform = '';
  const r = canvas.getBoundingClientRect();
  const dxCss = findIntegerDeviceShift(r.left, deviceDpr);
  const dyCss = findIntegerDeviceShift(r.top, deviceDpr);
  if (Math.abs(dxCss) > 1e-4 || Math.abs(dyCss) > 1e-4) {
    canvas.style.transform = `translate(${dxCss}px, ${dyCss}px)`;
  }
  return { dxCss, dyCss };
}

function measureViewportCssBox(container) {
  const rect = container.getBoundingClientRect();
  const cssW = Math.max(280, Math.floor(rect.width || container.clientWidth || 960));
  const cssH = Math.max(220, Math.floor(rect.height || container.clientHeight || 430));
  return { cssW, cssH };
}

function syncCanvasResolution() {
  const canvas = $('gpu-canvas');
  const vp = $('canvas-dropzone');
  const deviceDpr = getDeviceDpr();
  const { cssW: availW, cssH: availH } = measureViewportCssBox(vp);

  if (vp) vp.style.background = state.bg;

  const isNative = Math.abs(state.dpr - deviceDpr) < 0.015;
  if (isNative && state.rawPixels) state.rawPixels = false;

  const scaleRatio = deviceDpr / state.dpr;
  const nearestIntScale = Math.round(scaleRatio);
  const isIntegerZoom = !isNative && nearestIntScale >= 2 && Math.abs(scaleRatio - nearestIntScale) < 0.015;

  // Compute any integer CSS origin shift first so width/height never overflow the viewport
  const { dxCss, dyCss } = snapCanvasToDevicePixels(canvas, deviceDpr);
  const usableW = Math.max(240, availW - Math.ceil(Math.max(0, dxCss)));
  const usableH = Math.max(180, availH - Math.ceil(Math.max(0, dyCss)));

  const qDev = getDprCssQuantum(deviceDpr);
  let backingW;
  let backingH;
  let cssDisplayW;
  let cssDisplayH;
  let imageRendering = 'auto';
  let mode;

  if (isNative) {
    // True 1:1 physical display pixels at exact CSS reading size (zero LayoutUnit or compositor resampling)
    cssDisplayW = Math.max(qDev, Math.floor(usableW / qDev) * qDev);
    cssDisplayH = Math.max(qDev, Math.floor(usableH / qDev) * qDev);
    backingW = Math.round(cssDisplayW * deviceDpr);
    backingH = Math.round(cssDisplayH * deviceDpr);
    mode = 'native_1to1';
  } else if (state.rawPixels) {
    // 1 canvas pixel = 1 physical display pixel with zero scaling (unscaled raster view)
    cssDisplayW = Math.max(qDev, Math.floor(usableW / qDev) * qDev);
    cssDisplayH = Math.max(qDev, Math.floor(usableH / qDev) * qDev);
    backingW = Math.round(cssDisplayW * deviceDpr);
    backingH = Math.round(cssDisplayH * deviceDpr);
    mode = 'raw_1to1';
  } else if (isIntegerZoom) {
    // Exact integer pixel-block magnification at true CSS reading size (no bilinear blur)
    const qSim = Math.max(qDev, getDprCssQuantum(state.dpr));
    cssDisplayW = Math.max(qSim, Math.floor(usableW / qSim) * qSim);
    cssDisplayH = Math.max(qSim, Math.floor(usableH / qSim) * qSim);
    backingW = Math.max(140, Math.round(cssDisplayW * state.dpr));
    backingH = Math.max(110, Math.round(cssDisplayH * state.dpr));
    imageRendering = 'pixelated';
    mode = 'integer_pixelated';
  } else {
    // Non-integer simulated DPR at true CSS size (browser must resample)
    cssDisplayW = usableW;
    cssDisplayH = usableH;
    backingW = Math.max(200, Math.round(cssDisplayW * state.dpr));
    backingH = Math.max(160, Math.round(cssDisplayH * state.dpr));
    mode = 'resampled';
  }

  if (canvas.width !== backingW || canvas.height !== backingH) {
    canvas.width = backingW;
    canvas.height = backingH;
  }
  canvas.style.width = `${cssDisplayW}px`;
  canvas.style.height = `${cssDisplayH}px`;
  canvas.style.imageRendering = imageRendering;
  // Re-verify origin snap after size update
  snapCanvasToDevicePixels(canvas, deviceDpr);

  state.pixelMapping = {
    mode,
    deviceDpr,
    simDpr: state.dpr,
    scaleRatio: Math.round(scaleRatio * 1000) / 1000,
    intScale: isIntegerZoom ? nearestIntScale : null,
    backingW,
    backingH,
    cssDisplayW,
    cssDisplayH,
    imageRendering,
  };
  syncDprUI();
  return { backingW, backingH };
}

async function renderMain() {
  if (!state.engine) return;
  if (state.rendering) {
    state.pendingRender = true;
    return;
  }
  state.rendering = true;
  try {
    const activeFontId = state.fontId;
    const slot = await ensureFontInEngine(state.engine, activeFontId);
    if (state.fontId !== activeFontId) {
      state.pendingRender = true;
      return;
    }
    updateFontControls();
    const { backingW } = syncCanvasResolution();
    updateSizeRegimeBadge();
    updateWipeUI();
    syncColorInputs();

    const tel = await state.engine.layoutAndRender({
      slot,
      text: state.text,
      ppemCss: state.size,
      dprScale: state.dpr,
      wght: state.wght,
      mode: state.mode,
      strength: state.strength,
      fgHex: state.fg,
      bgHex: state.bg,
      viewMode: state.viewMode,
      splitRatio: state.splitRatio,
      maxWidthPx: backingW,
      rtlHint: state.rtl,
      scrollY: 0,
      selectedDiag: state.selectedDiag,
    });

    $('m-wasm').textContent = `${tel.wasmMs.toFixed(2)} ms`;
    $('m-raster').textContent = tel.gpuRasterMs != null ? `${tel.gpuRasterMs.toFixed(3)} ms` : '—';
    $('m-polish').textContent = tel.gpuPolishMs != null ? `${tel.gpuPolishMs.toFixed(3)} ms` : '—';
    $('m-frame').textContent = `${tel.gpuSubmitMs.toFixed(2)} ms`;
    $('m-glyphs').textContent = `${tel.quadCount} / ${tel.diagCount}`;
    const kb = (tel.atlasBytes / 1024).toFixed(0);
    const gridTag = tel.pixelGridStrike ? 'GRID' : tel.meanFGrid.toFixed(2);
    $('m-atlas').textContent = `${kb} KB · f=${gridTag}`;

    if (state.engine.lastDiags.length > 0) {
      if (state.selectedDiag < 0 || state.selectedDiag >= state.engine.lastDiags.length) {
        const preferred = state.engine.lastDiags.findIndex((d) =>
          ['e', 'a', 'g', 's', 'o', 'H', 'م', 'ع'].includes(String.fromCodePoint(d.codepoint || 32))
        );
        state.selectedDiag = preferred >= 0 ? preferred : 0;
      }
      populateInspectorList();
      scheduleInspectorRefresh(100);
    }
  } catch (err) {
    console.error('[Clearstem renderMain error]', err);
  } finally {
    state.rendering = false;
    if (state.pendingRender) {
      state.pendingRender = false;
      renderMain();
    }
  }
}

let inspectorRefreshTimer = null;
function scheduleInspectorRefresh(delayMs = 100) {
  if (inspectorRefreshTimer) clearTimeout(inspectorRefreshTimer);
  inspectorRefreshTimer = setTimeout(() => {
    inspectorRefreshTimer = null;
    refreshSelectedGlyphInspector().catch((err) => {
      console.warn('[Clearstem inspector refresh]', err);
    });
  }, delayMs);
}

function drawLoupeCanvas(canvas, w, h, dataU8, mode, zoom, fgHex, bgHex, isLinearHdr, maxDim = 640) {
  if (!canvas || w <= 0 || h <= 0) return;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  const effZoom = Math.max(1, Math.min(zoom, Math.floor(maxDim / Math.max(w, h, 1))));
  const cw = Math.max(1, w * effZoom);
  const ch = Math.max(1, h * effZoom);
  if (canvas.width !== cw || canvas.height !== ch) {
    canvas.width = cw;
    canvas.height = ch;
  }

  const fgSrgb = hexToSrgb(fgHex);
  const bgSrgb = hexToSrgb(bgHex);
  const fgC = isLinearHdr ? srgbToLinear3(fgSrgb) : fgSrgb;
  const bgC = isLinearHdr ? srgbToLinear3(bgSrgb) : bgSrgb;

  const imgData = ctx.createImageData(cw, ch);
  const out = imgData.data;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      let r, g, b;
      if (mode === 'diff') {
        const d = dataU8[y * w + x];
        const mag = Math.min(1, (Math.abs(d) / 255) * 4.0);
        if (d > 0) {
          r = 16 + (0 - 16) * mag;
          g = 16 + (168 - 16) * mag;
          b = 18 + (232 - 18) * mag;
        } else if (d < 0) {
          r = 16 + (239 - 16) * mag;
          g = 16 + (68 - 16) * mag;
          b = 18 + (68 - 18) * mag;
        } else {
          r = 14; g = 14; b = 16;
        }
      } else {
        const a = dataU8[y * w + x] / 255;
        let cr = bgC[0] * (1 - a) + fgC[0] * a;
        let cg = bgC[1] * (1 - a) + fgC[1] * a;
        let cb = bgC[2] * (1 - a) + fgC[2] * a;
        if (isLinearHdr) {
          cr = srgbFromLinear1(cr);
          cg = srgbFromLinear1(cg);
          cb = srgbFromLinear1(cb);
        }
        r = cr * 255;
        g = cg * 255;
        b = cb * 255;
      }
      const r8 = Math.round(r), g8 = Math.round(g), b8 = Math.round(b);
      const y0 = y * effZoom;
      const x0 = x * effZoom;
      for (let dy = 0; dy < effZoom; dy++) {
        let rowOff = ((y0 + dy) * cw + x0) * 4;
        for (let dx = 0; dx < effZoom; dx++) {
          out[rowOff] = r8;
          out[rowOff + 1] = g8;
          out[rowOff + 2] = b8;
          out[rowOff + 3] = 255;
          rowOff += 4;
        }
      }
    }
  }
  ctx.putImageData(imgData, 0, 0);

  if (effZoom >= 6) {
    ctx.strokeStyle = mode === 'diff' ? 'rgba(255,255,255,0.08)' : 'rgba(128,128,128,0.20)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (let x = 0; x <= w; x++) {
      ctx.moveTo(x * effZoom + 0.5, 0);
      ctx.lineTo(x * effZoom + 0.5, ch);
    }
    for (let y = 0; y <= h; y++) {
      ctx.moveTo(0, y * effZoom + 0.5);
      ctx.lineTo(cw, y * effZoom + 0.5);
    }
    ctx.stroke();
  }
}

function populateInspectorList() {
  const diags = state.engine.lastDiags;
  $('insp-count').textContent = `${diags.length} tiles`;
  const list = $('insp-glyph-list');
  list.innerHTML = '';
  for (const d of diags) {
    const btn = document.createElement('button');
    btn.className = 'g-btn' + (d.idx === state.selectedDiag ? ' active' : '');
    const ch = d.codepoint >= 32 ? String.fromCodePoint(d.codepoint) : '□';
    btn.innerHTML = `<span class="gc">${escapeHtml(ch)}</span><span class="gid">#${d.glyphId}</span>`;
    btn.addEventListener('click', async () => {
      state.selectedDiag = d.idx;
      list.querySelectorAll('.g-btn').forEach((b, i) => b.classList.toggle('active', i === d.idx));
      await refreshSelectedGlyphInspector();
    });
    list.appendChild(btn);
  }
}

async function refreshSelectedGlyphInspector() {
  if (!state.engine || state.engine.lastDiags.length === 0) return;
  const px = await state.engine.readGlyphPixels(state.selectedDiag);
  if (!px) return;

  const { diag, w, h, stockU8, csU8 } = px;
  const diffArr = new Int16Array(w * h);
  for (let i = 0; i < w * h; i++) diffArr[i] = csU8[i] - stockU8[i];

  const isLin = state.mode === 4;
  const ch = diag.codepoint >= 32 ? String.fromCodePoint(diag.codepoint) : `gid:${diag.glyphId}`;
  const cpHex = diag.codepoint ? `U+${diag.codepoint.toString(16).toUpperCase().padStart(4, '0')}` : '';

  const miniZoom = Math.max(1, Math.min(8, Math.floor(96 / Math.max(w, h, 1))));
  $('mini-glyph-char').textContent = `${ch} ${w}×${h}`;
  drawLoupeCanvas($('mini-stock'), w, h, stockU8, 'cov', miniZoom, state.fg, state.bg, isLin, 160);
  drawLoupeCanvas($('mini-cs'), w, h, csU8, 'cov', miniZoom, state.fg, state.bg, isLin, 160);
  drawLoupeCanvas($('mini-diff'), w, h, diffArr, 'diff', miniZoom, state.fg, state.bg, isLin, 160);
  $('mini-stats').textContent =
    `dx=${diag.dxPx.toFixed(3)} dy=${diag.dyPx.toFixed(3)} · auth=${diag.coverageAuth}/255\n` +
    `w_x=${diag.wX.toFixed(2)} w_y=${diag.wY.toFixed(2)} c_eff=${diag.cEff.toFixed(2)} · Δ=${px.coverageDeltaPct >= 0 ? '+' : ''}${px.coverageDeltaPct.toFixed(1)}%`;

  // Only allocate and draw the 3 full-size Inspector canvases when the Inspector tab is visible
  if ($('tab-inspector')?.classList.contains('active')) {
    $('insp-title').textContent = `“${ch}” ${cpHex} (gid ${diag.glyphId}) · ${w}×${h} px`;
    drawLoupeCanvas($('insp-canvas-stock'), w, h, stockU8, 'cov', state.inspZoom, state.fg, state.bg, isLin, 640);
    drawLoupeCanvas($('insp-canvas-cs'), w, h, csU8, 'cov', state.inspZoom, state.fg, state.bg, isLin, 640);
    drawLoupeCanvas($('insp-canvas-diff'), w, h, diffArr, 'diff', state.inspZoom, state.fg, state.bg, isLin, 640);
  }

  const badge = $('insp-status-badge');
  if (diag.bypassed) {
    badge.textContent = diag.pixelGridStrike ? 'Bypassed (Pixel-Grid)' : 'Bypassed';
  } else if (state.mode === 0) {
    badge.textContent = 'Off (Stock)';
  } else {
    badge.textContent = diag.fallbackHydraulic ? 'Hydraulic Fallback' : 'PGOC v2 Active';
  }

  const cells = [
    ['Applied dx', `${diag.dxPx.toFixed(4)} px`],
    ['Applied dy', `${diag.dyPx.toFixed(4)} px`],
    ['Vertical Stem w_x', `${diag.wX.toFixed(3)} px`],
    ['Horizontal Stem w_y', `${diag.wY.toFixed(3)} px`],
    ['Hydraulic 2|A|/P', `${diag.wHyd.toFixed(3)} px`],
    ['Clearance c_eff', `${diag.cEff.toFixed(3)} px`],
    ['Stage 2 Authority', `${diag.coverageAuth} / 255`],
    ['WGSL eff_q8', `${diag.effQ8} / 256`],
    ['Grid Fraction f_grid', diag.fGrid.toFixed(3)],
    ['Rasterized PPEM', `${diag.ppem.toFixed(1)} px`],
    ['Changed Pixels', `${px.changedPixels} / ${w * h}`],
    ['Total Coverage Δ', `${px.coverageDeltaPct >= 0 ? '+' : ''}${px.coverageDeltaPct.toFixed(2)}% (max ${px.maxAbsDiff})`],
  ];
  $('insp-diag-grid').innerHTML = cells
    .map(([k, v]) => `<div class="diag-cell"><span class="diag-k">${k}</span><span class="diag-v">${v}</span></div>`)
    .join('');
}

function escapeHtml(s) {
  return s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

function getDeviceDpr() {
  const raw = Number(window.devicePixelRatio);
  if (!Number.isFinite(raw) || raw <= 0) return 1;
  return Math.max(0.5, Math.min(4, Math.round(raw * 1000) / 1000));
}

function formatDpr(val) {
  const rounded = Math.round(val * 100) / 100;
  return `${Number.isInteger(rounded) ? rounded : Number(rounded.toFixed(2))}×`;
}

function syncDprUI() {
  const deviceDpr = getDeviceDpr();
  const matchesDevice = Math.abs(state.dpr - deviceDpr) < 0.015;
  const valEl = $('val-dpr');
  if (valEl) {
    valEl.textContent = matchesDevice ? `${formatDpr(state.dpr)} (device)` : formatDpr(state.dpr);
  }
  const rawBtn = $('btn-raw-pixels');
  if (rawBtn) {
    rawBtn.hidden = matchesDevice;
    rawBtn.classList.toggle('is-active', !matchesDevice && state.rawPixels);
    rawBtn.setAttribute('aria-pressed', String(!matchesDevice && state.rawPixels));
  }
  const resetBtn = $('btn-reset-dpr');
  if (resetBtn) {
    resetBtn.textContent = matchesDevice ? 'Auto' : `Device ${formatDpr(deviceDpr)}`;
    resetBtn.style.opacity = matchesDevice ? '0.55' : '1';
  }
  document.querySelectorAll('#dpr-buttons .seg').forEach((b) =>
    b.classList.toggle('active', Math.abs(Number(b.dataset.dpr) - state.dpr) < 0.015)
  );
  const statusEl = $('dpr-pixel-status');
  if (statusEl) {
    const pm = state.pixelMapping;
    const dimStr = pm ? ` · ${pm.backingW}×${pm.backingH} px` : '';
    if (matchesDevice || pm?.mode === 'native_1to1') {
      statusEl.className = 'dpr-status is-exact';
      statusEl.textContent = `1:1 native display pixels${dimStr}`;
    } else if (state.rawPixels || pm?.mode === 'raw_1to1') {
      statusEl.className = 'dpr-status is-exact';
      statusEl.textContent = `1:1 raw unscaled pixels on ${formatDpr(deviceDpr)} screen${dimStr}`;
    } else if (pm?.mode === 'integer_pixelated') {
      statusEl.className = 'dpr-status is-exact';
      statusEl.textContent = `Pixel-exact ${pm.intScale}× integer zoom (${formatDpr(state.dpr)} sim on ${formatDpr(deviceDpr)} screen)`;
    } else {
      const ratioStr = pm ? pm.scaleRatio.toFixed(2) : (deviceDpr / state.dpr).toFixed(2);
      statusEl.className = 'dpr-status is-warn';
      statusEl.textContent = `Browser-resampled ×${ratioStr} on ${formatDpr(deviceDpr)} screen — use 1:1 Raw or Device ${formatDpr(deviceDpr)} for exact pixels`;
    }
  }
}

function applyPreset(key) {
  const p = SCENARIO_PRESETS[key];
  if (!p) return;
  state.fontId = p.fontId;
  state.size = p.size;
  state.wght = p.wght;
  state.mode = p.mode;
  state.strength = p.strength;
  state.fg = p.fg;
  state.bg = p.bg;
  state.rtl = p.rtl;
  state.text = p.text;
  state.selectedDiag = -1;

  $('select-font').value = state.fontId;
  $('slider-size').value = String(state.size);
  $('slider-wght').value = String(state.wght);
  $('slider-strength').value = String(state.strength);
  $('val-strength').textContent = state.strength.toFixed(2);
  $('input-text').value = state.text;
  $('mode-status-tag').textContent = MODE_LABELS[state.mode].tag;

  document.querySelectorAll('#mode-buttons .mode-item').forEach((b) =>
    b.classList.toggle('active', Number(b.dataset.mode) === state.mode)
  );
  syncDprUI();
  document.querySelectorAll('#scenario-presets .preset-tab').forEach((b) =>
    b.classList.toggle('active', b.dataset.preset === key)
  );

  syncColorInputs();
  updateFontControls();
  renderMain();
}

async function handleFontUpload(file) {
  if (!file || !state.engine) return;
  const buf = await file.arrayBuffer();
  const fontId = `upload-${state.nextUploadId++}`;
  state.fontBytes.set(fontId, buf);
  try {
    await ensureFontInEngine(state.engine, fontId);
  } catch (err) {
    state.fontBytes.delete(fontId);
    $('font-meta-line').textContent = `Upload failed: ${err.message}`;
    return;
  }

  const sel = $('select-font');
  let grp = sel.querySelector('optgroup[data-uploads="1"]');
  if (!grp) {
    grp = document.createElement('optgroup');
    grp.label = 'Uploaded Fonts';
    grp.dataset.uploads = '1';
    sel.appendChild(grp);
  }
  const opt = document.createElement('option');
  opt.value = fontId;
  opt.textContent = `Uploaded — ${file.name}`;
  grp.appendChild(opt);
  sel.value = fontId;
  state.fontId = fontId;
  state.selectedDiag = -1;
  updateFontControls();
  await renderMain();
  const ext = (file.name.split('.').pop() || 'unknown').toLowerCase().slice(0, 8);
  track('playground_font', { kind: 'custom_upload', ext });
}

// ============================================================================
// Live WebGPU Blind A/B Gauntlet
// ============================================================================

function randomBit() {
  const arr = new Uint32Array(1);
  crypto.getRandomValues(arr);
  return (arr[0] & 1) === 1;
}

function shuffleCopy(items) {
  const arr = items.slice();
  const rnd = new Uint32Array(arr.length);
  crypto.getRandomValues(rnd);
  for (let i = arr.length - 1; i > 0; i--) {
    const j = rnd[i] % (i + 1);
    [arr[i], arr[j]] = [arr[j], arr[i]];
  }
  return arr;
}

async function ensureBlindEngines() {
  if (state.blindReady) return;
  state.blindEngineA = await ClearstemEngine.create($('blind-canvas-a'));
  state.blindEngineB = await ClearstemEngine.create($('blind-canvas-b'));
  state.blindReady = true;
}

async function startBlindGauntlet() {
  await ensureBlindEngines();
  state.blindTrials = shuffleCopy(BLIND_TRIALS_SPEC).map((t) => ({
    ...t,
    clearstemOnLeft: randomBit(),
  }));
  state.blindIdx = 0;
  state.blindAnswers = [];
  $('blind-results-view').classList.add('hidden');
  $('blind-trial-view').classList.remove('hidden');
  await renderBlindTrial();
}

async function renderBlindTrial() {
  const t = state.blindTrials[state.blindIdx];
  if (!t) return;
  $('blind-trial-label').textContent = `Trial ${state.blindIdx + 1} of ${state.blindTrials.length}`;
  $('blind-trial-meta').textContent = t.label;

  const ca = $('blind-canvas-a');
  const cb = $('blind-canvas-b');
  const deviceDpr = getDeviceDpr();
  const dpr = state.dpr || deviceDpr;
  const isNative = Math.abs(dpr - deviceDpr) < 0.015;
  const scaleRatio = deviceDpr / dpr;
  const intScale = Math.round(scaleRatio);
  const isIntZoom = !isNative && intScale >= 2 && Math.abs(scaleRatio - intScale) < 0.015;
  const boxA = ca.parentElement?.getBoundingClientRect();
  const qDev = getDprCssQuantum(deviceDpr);
  const availCssW = Math.max(240, Math.floor((boxA ? boxA.width - 32 : ca.clientWidth) || 460));

  let backingW, backingH, cssW, cssH, imgRend = 'auto';
  if (isNative || state.rawPixels) {
    cssW = Math.max(qDev, Math.floor(availCssW / qDev) * qDev);
    cssH = Math.max(qDev, Math.floor(220 / qDev) * qDev);
    backingW = Math.round(cssW * deviceDpr);
    backingH = Math.round(cssH * deviceDpr);
  } else if (isIntZoom) {
    const qSim = Math.max(qDev, getDprCssQuantum(dpr));
    cssW = Math.max(qSim, Math.floor(availCssW / qSim) * qSim);
    cssH = Math.max(qSim, Math.floor(220 / qSim) * qSim);
    backingW = Math.max(140, Math.round(cssW * dpr));
    backingH = Math.max(100, Math.round(cssH * dpr));
    imgRend = 'pixelated';
  } else {
    cssW = availCssW;
    cssH = 220;
    backingW = Math.max(200, Math.round(cssW * dpr));
    backingH = Math.max(140, Math.round(cssH * dpr));
  }
  for (const c of [ca, cb]) {
    if (c.width !== backingW || c.height !== backingH) { c.width = backingW; c.height = backingH; }
    c.style.width = `${cssW}px`;
    c.style.height = `${cssH}px`;
    c.style.imageRendering = imgRend;
    snapCanvasToDevicePixels(c, deviceDpr);
  }

  const [slotA, slotB] = await Promise.all([
    ensureFontInEngine(state.blindEngineA, t.fontId),
    ensureFontInEngine(state.blindEngineB, t.fontId),
  ]);

  const base = {
    text: t.text,
    ppemCss: t.size,
    dprScale: dpr,
    wght: t.wght,
    mode: t.mode,
    strength: 1.0,
    fgHex: t.fg,
    bgHex: t.bg,
    splitRatio: 0.5,
    maxWidthPx: backingW,
    rtlHint: t.rtl,
    scrollY: 0,
  };
  const viewA = t.clearstemOnLeft ? 1 : 2;
  const viewB = t.clearstemOnLeft ? 2 : 1;
  await Promise.all([
    state.blindEngineA.layoutAndRender({ ...base, slot: slotA, viewMode: viewA }),
    state.blindEngineB.layoutAndRender({ ...base, slot: slotB, viewMode: viewB }),
  ]);
}

function showBlindResults() {
  $('blind-trial-view').classList.add('hidden');
  $('blind-results-view').classList.remove('hidden');

  let csWins = 0;
  let stockWins = 0;
  let ties = 0;
  const rowsHtml = state.blindAnswers.map((ans, idx) => {
    const t = ans.trial;
    const leftName = t.clearstemOnLeft ? (t.mode === 4 ? 'Clearstem Linear HDR' : 'Clearstem Auto') : 'Stock';
    const rightName = t.clearstemOnLeft ? 'Stock' : (t.mode === 4 ? 'Clearstem Linear HDR' : 'Clearstem Auto');
    let outcome = 'Tie';
    if (ans.choice === 'A') {
      if (t.clearstemOnLeft) { csWins++; outcome = 'Preferred Clearstem'; }
      else { stockWins++; outcome = 'Preferred Stock'; }
    } else if (ans.choice === 'B') {
      if (!t.clearstemOnLeft) { csWins++; outcome = 'Preferred Clearstem'; }
      else { stockWins++; outcome = 'Preferred Stock'; }
    } else {
      ties++;
    }
    return `<tr>
      <td>${idx + 1}</td>
      <td>${escapeHtml(t.label)}</td>
      <td>${leftName}</td>
      <td>${rightName}</td>
      <td>${ans.choice.toUpperCase()}</td>
      <td><strong>${outcome}</strong></td>
    </tr>`;
  }).join('');

  const decided = csWins + stockWins;
  const pct = decided > 0 ? `${((csWins / decided) * 100).toFixed(0)}%` : '—';
  $('blind-summary-stats').innerHTML = [
    ['Clearstem Preferred', `${csWins} / ${state.blindAnswers.length}`],
    ['Stock Preferred', `${stockWins} / ${state.blindAnswers.length}`],
    ['Ties', `${ties}`],
    ['Win Rate (decided)', pct],
  ].map(([k, v]) => `<div class="diag-cell"><span class="diag-k">${k}</span><span class="diag-v">${v}</span></div>`).join('');

  $('blind-results-tbody').innerHTML = rowsHtml;
  track('blind_gauntlet_complete', {
    trials: state.blindAnswers.length,
    wins_clearstem: csWins,
    wins_stock: stockWins,
    ties,
  });
}

function formatBlindMarkdown() {
  let cs = 0, st = 0, tie = 0;
  const lines = [
    '### Clearstem Live WebGPU Blind A/B Gauntlet Results',
    '',
    '| # | Scenario | Left (A) | Right (B) | Pick | Outcome |',
    '|---|---|---|---|---|---|',
  ];
  state.blindAnswers.forEach((a, i) => {
    const t = a.trial;
    const l = t.clearstemOnLeft ? (t.mode === 4 ? 'Clearstem Linear HDR' : 'Clearstem Auto') : 'Stock';
    const r = t.clearstemOnLeft ? 'Stock' : (t.mode === 4 ? 'Clearstem Linear HDR' : 'Clearstem Auto');
    let out = 'Tie';
    if (a.choice === 'A') { if (t.clearstemOnLeft) { cs++; out = 'Clearstem'; } else { st++; out = 'Stock'; } }
    else if (a.choice === 'B') { if (!t.clearstemOnLeft) { cs++; out = 'Clearstem'; } else { st++; out = 'Stock'; } }
    else tie++;
    lines.push(`| ${i + 1} | ${t.label} | ${l} | ${r} | ${a.choice.toUpperCase()} | ${out} |`);
  });
  lines.push('', `**Summary:** Clearstem ${cs}, Stock ${st}, Ties ${tie}`);
  return lines.join('\n');
}

// ============================================================================
// Event Wiring & Boot
// ============================================================================

function bindUI() {
  // Shell Light / Dark Theme Toggle (independent of specimen FG/BG!)
  $('btn-theme-toggle').addEventListener('click', () => {
    const next = state.shellTheme === 'dark' ? 'light' : 'dark';
    setShellTheme(next);
    track('playground_theme_toggle', { theme: next });
  });

  // Top Tabs
  document.querySelectorAll('.tab').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const target = btn.dataset.tab;
      document.querySelectorAll('.tab').forEach((t) => {
        t.classList.toggle('active', t === btn);
        t.setAttribute('aria-selected', String(t === btn));
      });
      document.querySelectorAll('.tab-panel').forEach((p) =>
        p.classList.toggle('active', p.id === `tab-${target}`)
      );
      track('playground_tab', { tab: target });
      if (target === 'inspector') await refreshSelectedGlyphInspector();
      if (target === 'blind') {
        const activeBtn = document.querySelector('#blind-mode-switch .seg.active');
        const bmode = activeBtn ? activeBtn.dataset.bmode : 'public3way';
        if (bmode === 'public3way') {
          const frame = $('public3way-study-iframe');
          if (frame && frame.src === 'about:blank') frame.src = './public_blind_study.html';
        } else if (bmode === 'live' && !state.blindReady) {
          await startBlindGauntlet();
        }
      }
    });
  });

  $('btn-open-inspector').addEventListener('click', () => {
    track('playground_glyph_inspect', { via: 'button' });
    document.querySelector('.tab[data-tab="inspector"]').click();
  });

  // View Mode
  document.querySelectorAll('#view-mode-group .seg').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.viewMode = Number(btn.dataset.view);
      document.querySelectorAll('#view-mode-group .seg').forEach((b) =>
        b.classList.toggle('active', b === btn)
      );
      updateWipeUI();
      state.engine?.recompositeOnly({ viewMode: state.viewMode, splitRatio: state.splitRatio });
      track('playground_view', { view: VIEW_NAMES[state.viewMode] || String(state.viewMode) });
    });
  });

  // Specimen Surface Swatches, Color Pickers, Hex Inputs & Swap
  document.querySelectorAll('#theme-chips .swatch-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.fg = btn.dataset.fg;
      state.bg = btn.dataset.bg;
      syncColorInputs();
      renderMain();
      track('playground_surface', { kind: 'swatch', bg: state.bg, fg: state.fg });
    });
  });

  $('input-fg').addEventListener('input', (e) => {
    state.fg = e.target.value;
    syncColorInputs();
    renderMain();
    trackDebounced('surface_custom', 'playground_surface', { kind: 'custom', bg: state.bg, fg: state.fg }, 800);
  });

  $('input-bg').addEventListener('input', (e) => {
    state.bg = e.target.value;
    syncColorInputs();
    renderMain();
    trackDebounced('surface_custom', 'playground_surface', { kind: 'custom', bg: state.bg, fg: state.fg }, 800);
  });

  $('input-fg-hex').addEventListener('change', (e) => {
    const h = normalizeHex(e.target.value);
    if (h) {
      state.fg = h;
      renderMain();
      track('playground_surface', { kind: 'hex', bg: state.bg, fg: state.fg });
    } else syncColorInputs();
  });

  $('input-bg-hex').addEventListener('change', (e) => {
    const h = normalizeHex(e.target.value);
    if (h) {
      state.bg = h;
      renderMain();
      track('playground_surface', { kind: 'hex', bg: state.bg, fg: state.fg });
    } else syncColorInputs();
  });

  $('btn-swap-colors').addEventListener('click', () => {
    [state.fg, state.bg] = [state.bg, state.fg];
    syncColorInputs();
    renderMain();
    track('playground_surface', { kind: 'swap', bg: state.bg, fg: state.fg });
  });

  // Mode List
  document.querySelectorAll('#mode-buttons .mode-item').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.mode = Number(btn.dataset.mode);
      state.strength = (state.mode === 2 || state.mode === 3) ? 0.35 : 1.0;
      $('slider-strength').value = String(state.strength);
      $('val-strength').textContent = state.strength.toFixed(2);
      $('mode-status-tag').textContent = MODE_LABELS[state.mode].tag;
      document.querySelectorAll('#mode-buttons .mode-item').forEach((b) => b.classList.toggle('active', b === btn));
      renderMain();
      track('playground_mode', { mode: MODE_SLUGS[state.mode] || String(state.mode) });
    });
  });

  // Font & Typography Sliders
  $('select-font').addEventListener('change', (e) => {
    state.fontId = e.target.value;
    state.selectedDiag = -1;
    updateFontControls();
    renderMain();
    const bundled = BUNDLED_FONT_MAP.get(state.fontId);
    track('playground_font', {
      kind: bundled ? 'bundled' : 'custom_slot',
      font: bundled ? state.fontId : 'custom',
    });
  });

  $('slider-size').addEventListener('input', (e) => {
    state.size = Number(e.target.value);
    renderMain();
    trackDebounced('param_size', 'playground_param', { param: 'size', value: state.size }, 700);
  });

  $('slider-wght').addEventListener('input', (e) => {
    state.wght = Number(e.target.value);
    $('val-wght').textContent = String(Math.round(state.wght));
    renderMain();
    trackDebounced('param_wght', 'playground_param', { param: 'wght', value: Math.round(state.wght) }, 700);
  });

  document.querySelectorAll('#dpr-buttons .seg').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.dpr = Number(btn.dataset.dpr);
      state.dprManual = true;
      if (Math.abs(state.dpr - getDeviceDpr()) < 0.015) state.rawPixels = false;
      syncDprUI();
      renderMain();
      track('playground_param', { param: 'dpr', value: state.dpr });
    });
  });

  $('btn-raw-pixels')?.addEventListener('click', () => {
    state.rawPixels = !state.rawPixels;
    syncDprUI();
    renderMain();
    track('playground_param', { param: 'raw_pixels', value: state.rawPixels ? 1 : 0 });
  });

  $('btn-reset-dpr')?.addEventListener('click', () => {
    state.dpr = getDeviceDpr();
    state.dprManual = false;
    state.rawPixels = false;
    syncDprUI();
    renderMain();
    track('playground_param', { param: 'dpr_auto', value: state.dpr });
  });

  $('slider-strength').addEventListener('input', (e) => {
    state.strength = Number(e.target.value);
    $('val-strength').textContent = state.strength.toFixed(2);
    renderMain();
    trackDebounced('param_strength', 'playground_param', { param: 'strength', value: Math.round(state.strength * 100) / 100 }, 700);
  });

  $('btn-reset-strength').addEventListener('click', () => {
    state.strength = (state.mode === 2 || state.mode === 3) ? 0.35 : 1.0;
    $('slider-strength').value = String(state.strength);
    $('val-strength').textContent = state.strength.toFixed(2);
    renderMain();
    track('playground_param', { param: 'strength_reset', value: state.strength });
  });

  // Scenario Presets & Editable Text
  document.querySelectorAll('#scenario-presets .preset-tab').forEach((btn) => {
    btn.addEventListener('click', () => {
      applyPreset(btn.dataset.preset);
      track('playground_preset', { preset: btn.dataset.preset });
    });
  });

  $('input-text').addEventListener('input', (e) => {
    state.text = e.target.value;
    state.rtl = 0;
    renderMain();
    trackDebounced('text_edit', 'playground_text_edited', { char_len: state.text.length }, 2000);
  });

  // Font Upload + Drag & Drop
  $('input-font-file').addEventListener('change', (e) => {
    if (e.target.files?.[0]) handleFontUpload(e.target.files[0]);
  });

  const dropzone = $('canvas-dropzone');
  dropzone.addEventListener('dragover', (e) => { e.preventDefault(); dropzone.classList.add('drag-over'); });
  dropzone.addEventListener('dragleave', () => dropzone.classList.remove('drag-over'));
  dropzone.addEventListener('drop', (e) => {
    e.preventDefault();
    dropzone.classList.remove('drag-over');
    const file = e.dataTransfer?.files?.[0];
    if (file) handleFontUpload(file);
  });

  // Wipe Curtain Drag + Click-to-Inspect Glyph
  const canvas = $('gpu-canvas');
  let dragging = false;
  let moved = false;
  let downX = 0;

  canvas.addEventListener('pointerdown', (e) => {
    dragging = true;
    moved = false;
    downX = e.clientX;
    canvas.setPointerCapture(e.pointerId);
  });

  canvas.addEventListener('pointermove', (e) => {
    if (!dragging || state.viewMode !== 0) return;
    if (Math.abs(e.clientX - downX) > 4) moved = true;
    if (!moved) return;
    const rect = canvas.getBoundingClientRect();
    state.splitRatio = Math.max(0.02, Math.min(0.98, (e.clientX - rect.left) / rect.width));
    updateWipeUI();
    state.engine?.recompositeOnly({ splitRatio: state.splitRatio });
  });

  canvas.addEventListener('pointerup', async (e) => {
    if (!dragging) return;
    dragging = false;
    canvas.releasePointerCapture(e.pointerId);
    if (moved) {
      trackDebounced('split_drag', 'playground_split_drag', { split_pct: Math.round(state.splitRatio * 100) }, 800);
    } else if (state.engine) {
      const rect = canvas.getBoundingClientRect();
      const px = ((e.clientX - rect.left) / rect.width) * canvas.width;
      const py = ((e.clientY - rect.top) / rect.height) * canvas.height;
      const hit = state.engine.hitTestQuad(px, py);
      if (hit) {
        state.selectedDiag = hit.diagIdx;
        await refreshSelectedGlyphInspector();
        track('playground_glyph_inspect', { via: 'canvas_tap' });
      }
    }
  });

  // Verify CPU = GPU Parity
  $('btn-verify-parity').addEventListener('click', async () => {
    if (!state.engine) return;
    const res = await state.engine.verifyCpuGpuParity();
    track('playground_parity_verify', {
      mismatches: res.mismatchedPixels,
      max_diff: res.maxAbsDiff,
      backend: res.backend,
    });
    const banner = $('parity-banner');
    banner.classList.remove('hidden', 'warn');
    if (res.mismatchedPixels === 0) {
      banner.textContent = `Verified bit-exact GPU = CPU across ${res.checkedPixels.toLocaleString()} atlas pixels (0 mismatches, max Δ = 0 LSB, backend=${res.backend}).`;
    } else if (res.maxAbsDiff <= 1) {
      banner.textContent = `Verified GPU vs CPU across ${res.checkedPixels.toLocaleString()} pixels (${res.mismatchedPixels} within ±1 LSB rounding, max Δ = ${res.maxAbsDiff}, backend=${res.backend}).`;
    } else {
      banner.classList.add('warn');
      banner.textContent = `GPU vs CPU diff: ${res.mismatchedPixels}/${res.checkedPixels} pixels differed (max Δ = ${res.maxAbsDiff} LSB).`;
    }
  });

  // Inspector Zoom
  document.querySelectorAll('#insp-zoom-group .seg').forEach((btn) => {
    btn.addEventListener('click', async () => {
      state.inspZoom = Number(btn.dataset.zoom);
      document.querySelectorAll('#insp-zoom-group .seg').forEach((b) => b.classList.toggle('active', b === btn));
      await refreshSelectedGlyphInspector();
    });
  });

  // macOS Reference Gallery
  const updateRef = (key) => {
    const info = REF_GALLERY[key];
    if (!info) return;
    $('ref-image').src = info.src;
    $('ref-caption').textContent = info.caption;
    document.querySelectorAll('#ref-selector .preset-tab').forEach((b) => b.classList.toggle('active', b.dataset.ref === key));
  };
  document.querySelectorAll('#ref-selector .preset-tab').forEach((btn) => {
    btn.addEventListener('click', () => {
      updateRef(btn.dataset.ref);
      track('ref_gallery_view', { ref: btn.dataset.ref });
    });
  });
  updateRef('ui_light');

  document.querySelectorAll('#ref-zoom-group .seg').forEach((btn) => {
    btn.addEventListener('click', () => {
      const z = Number(btn.dataset.refzoom);
      document.querySelectorAll('#ref-zoom-group .seg').forEach((b) => b.classList.toggle('active', b === btn));
      const img = $('ref-image');
      img.style.transform = z === 2 ? 'scale(2)' : 'none';
      img.style.transformOrigin = 'top left';
      track('ref_gallery_zoom', { zoom: z });
    });
  });

  // Blind A/B Switch & Picks
  const activateBlindMode = async (m) => {
    document.querySelectorAll('#blind-mode-switch .seg').forEach((b) => b.classList.toggle('active', b.dataset.bmode === m));
    $('blind-public3way-panel').classList.toggle('hidden', m !== 'public3way');
    $('blind-live-panel').classList.toggle('hidden', m !== 'live');
    $('blind-autoneedv2-panel').classList.toggle('hidden', m !== 'autoneedv2');
    $('blind-autoneed-panel').classList.toggle('hidden', m !== 'autoneed');
    $('blind-retina2x-panel').classList.toggle('hidden', m !== 'retina2x');
    $('blind-formal-panel').classList.toggle('hidden', m !== 'formal');
    if (m === 'public3way') {
      const frame = $('public3way-study-iframe');
      if (frame.src === 'about:blank') frame.src = './public_blind_study.html';
    } else if (m === 'formal') {
      const frame = $('formal-study-iframe');
      if (frame.src === 'about:blank') frame.src = './blind_study.html';
    } else if (m === 'autoneedv2') {
      const frame = $('autoneedv2-study-iframe');
      if (frame.src === 'about:blank') frame.src = './autoneed_v2_blind_study.html';
    } else if (m === 'autoneed') {
      const frame = $('autoneed-study-iframe');
      if (frame.src === 'about:blank') frame.src = './need_aware_blind_study.html';
    } else if (m === 'retina2x') {
      const frame = $('retina2x-study-iframe');
      if (frame.src === 'about:blank') frame.src = './retina_2x_blind_study.html';
    } else if (!state.blindReady) {
      await startBlindGauntlet();
    }
  };

  document.querySelectorAll('#blind-mode-switch .seg').forEach((btn) => {
    btn.addEventListener('click', () => {
      activateBlindMode(btn.dataset.bmode);
      track('blind_tab_switch', { study: btn.dataset.bmode });
    });
  });

  // Deep-link support: ?tab=blind&study=public3way
  const params = new URLSearchParams(window.location.search);
  const reqTab = params.get('tab');
  const reqStudy = params.get('study');
  if (reqTab) {
    const tabBtn = document.querySelector(`.tab[data-tab="${reqTab}"]`);
    if (tabBtn) tabBtn.click();
  }
  if (reqStudy) {
    const valid = ['public3way', 'live', 'autoneedv2', 'autoneed', 'retina2x', 'formal'];
    if (valid.includes(reqStudy)) activateBlindMode(reqStudy);
  }

  document.querySelectorAll('.blind-pick').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const choice = btn.dataset.choice;
      state.blindAnswers.push({ trial: state.blindTrials[state.blindIdx], choice });
      state.blindIdx++;
      if (state.blindIdx >= state.blindTrials.length) {
        showBlindResults();
      } else {
        await renderBlindTrial();
      }
    });
  });

  $('btn-blind-restart').addEventListener('click', () => startBlindGauntlet());
  $('btn-blind-again').addEventListener('click', () => startBlindGauntlet());
  $('btn-blind-copy').addEventListener('click', async () => {
    const md = formatBlindMarkdown();
    try {
      await navigator.clipboard.writeText(md);
      $('btn-blind-copy').textContent = 'Copied';
      setTimeout(() => { $('btn-blind-copy').textContent = 'Copy Markdown'; }, 1600);
    } catch (_) {
      window.prompt('Copy Markdown summary:', md);
    }
  });

  const handleViewportChange = () => {
    if (!state.dprManual) {
      const nextDpr = getDeviceDpr();
      if (Math.abs(nextDpr - state.dpr) >= 0.01) {
        state.dpr = nextDpr;
        state.rawPixels = false;
        syncDprUI();
      }
    }
    renderMain();
  };

  window.addEventListener('resize', () => {
    state.viewportDevBox = null;
    handleViewportChange();
  });

  // Live DPR watcher (catches dragging window across 1x/2x monitors or browser zoom)
  let dprMql = null;
  const watchDeviceDpr = () => {
    if (!window.matchMedia) return;
    if (dprMql) dprMql.removeEventListener?.('change', onDprChange);
    dprMql = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
    dprMql.addEventListener?.('change', onDprChange, { once: true });
  };
  const onDprChange = () => {
    state.viewportDevBox = null;
    handleViewportChange();
    watchDeviceDpr();
  };
  watchDeviceDpr();

  // ResizeObserver on the stable .canvas-viewport container
  const vp = $('canvas-dropzone');
  if (vp && typeof ResizeObserver !== 'undefined') {
    let lastCssW = 0;
    let lastCssH = 0;
    const ro = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      const w = Math.floor(entry.contentRect.width);
      const h = Math.floor(entry.contentRect.height);
      if (w > 0 && h > 0 && (w !== lastCssW || h !== lastCssH)) {
        lastCssW = w;
        lastCssH = h;
        renderMain();
      }
    });
    ro.observe(vp);
  }
}

async function boot() {
  initShellTheme();
  state.dpr = getDeviceDpr();
  state.dprManual = false;
  syncDprUI();
  bindUI();
  $('input-text').value = state.text;
  syncColorInputs();

  const engine = await ClearstemEngine.create($('gpu-canvas'));
  state.engine = engine;
  setBackendBadge(engine);
  track('playground_boot', {
    backend: engine.backend || 'unknown',
    dpr: Math.round((window.devicePixelRatio || 1) * 100) / 100,
    viewport_class: viewportClass(),
    shell_theme: state.shellTheme,
  });

  await ensureFontInEngine(engine, state.fontId);
  $('select-font').value = state.fontId;
  updateFontControls();
  await renderMain();

  window.__clearstemDebug = {
    state,
    engine,
    applyPreset,
    setShellTheme,
    renderMain,
    verifyParity: () => engine.verifyCpuGpuParity(),
    getTelemetry: () => engine.getTelemetry(),
  };
}

boot().catch((err) => {
  console.error('[Clearstem Demo Boot Error]', err);
  $('backend-label').textContent = 'Init Error';
  $('backend-badge').className = 'status-pill is-warn';
  $('backend-badge').title = err.message;
});
