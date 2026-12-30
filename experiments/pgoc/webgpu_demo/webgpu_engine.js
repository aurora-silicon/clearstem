// Clearstem WebGPU Compute + WASM Typography Engine
//
// Bridges `clearstem_wasm.wasm` (harfrust shaping + skrifa outlines + Clearstem PGOC v2)
// directly to WebGPU compute & render pipelines (`shaders.wgsl`) with zero-copy buffer
// uploads, optional WebGPU `timestamp-query` GPU profiling, exact GPU atlas readback for
// the 8x Glyph Inspector, and automatic Canvas2D fallback if WebGPU is unavailable.

export function hexToSrgb(hex) {
  const clean = (hex || '#000000').replace('#', '');
  const v = parseInt(clean.length === 3
    ? clean.split('').map((c) => c + c).join('')
    : clean, 16);
  return [
    ((v >> 16) & 255) / 255,
    ((v >> 8) & 255) / 255,
    (v & 255) / 255,
  ];
}

export function srgbToLinear1(c) {
  const x = Math.max(0, Math.min(1, c));
  return x <= 0.04045 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4);
}

export function srgbFromLinear1(y) {
  const x = Math.max(0, Math.min(1, y));
  return x <= 0.0031308 ? x * 12.92 : 1.055 * Math.pow(x, 1 / 2.4) - 0.055;
}

export function srgbToLinear3(rgb) {
  return [srgbToLinear1(rgb[0]), srgbToLinear1(rgb[1]), srgbToLinear1(rgb[2])];
}

export function rec709LinearLuma(linRgb) {
  return 0.2126 * linRgb[0] + 0.7152 * linRgb[1] + 0.0722 * linRgb[2];
}

export class ClearstemEngine {
  constructor() {
    this.wasm = null;
    this.memory = null;
    this.canvas = null;
    this.backend = 'initializing'; // 'webgpu' | 'wasm-canvas2d'
    this.adapterInfo = '';
    this.hasTimestampQuery = false;

    // WebGPU state
    this.device = null;
    this.context = null;
    this.swapFormat = 'bgra8unorm';
    this.wgslCode = null;
    this._deviceLost = false;
    this._recovering = false;
    this.rasterPipeline = null;
    this.polishPipeline = null;
    this.quadPipeline = null;
    this.presentPipeline = null;

    // Reusable GPU buffers
    this.compUniformBuf = null;
    this.renUniformBuf = null;
    this.tilesBuf = null;
    this.tilesBufCap = 0;
    this.blocksBuf = null;
    this.blocksBufCap = 0;
    this.segmentsBuf = null;
    this.segmentsBufCap = 0;
    this.quadsBuf = null;
    this.quadsBufCap = 0;
    this.atlasRawBuf = null;
    this.atlasPolishedBuf = null;
    this.atlasBufCap = 0;
    this.offscreenTex = null;
    this.offscreenW = 0;
    this.offscreenH = 0;

    // Timestamp query resources
    this.querySet = null;
    this.queryResolveBuf = null;
    this.queryReadBuf = null;
    this.queryBusy = false;

    // Latest layout state
    this.lastSummary = null;
    this.lastQuads = [];
    this.lastDiags = [];
    this.lastTiles = [];
    this.lastViewOpts = null;
    this.lastTiming = {
      wasmMs: 0,
      gpuRasterMs: null,
      gpuPolishMs: null,
      gpuSubmitMs: 0,
    };

    // Canvas2D fallback context
    this.ctx2d = null;
  }

  static async create(canvas, wasmUrl = './clearstem_wasm.wasm', wgslUrl = './shaders.wgsl') {
    const engine = new ClearstemEngine();
    engine.canvas = canvas;

    // 1. Load & instantiate pure-Rust WASM engine
    const wasmResp = await fetch(wasmUrl);
    if (!wasmResp.ok) {
      throw new Error(`Failed to fetch ${wasmUrl}: HTTP ${wasmResp.status}`);
    }
    const wasmBytes = await wasmResp.arrayBuffer();
    const { instance } = await WebAssembly.instantiate(wasmBytes, {});
    engine.wasm = instance.exports;
    engine.memory = instance.exports.memory;

    // 2. Attempt WebGPU initialization
    try {
      if (!navigator.gpu) {
        throw new Error('navigator.gpu not available in this browser');
      }
      let adapter = await navigator.gpu.requestAdapter({ powerPreference: 'high-performance' });
      if (!adapter) {
        adapter = await navigator.gpu.requestAdapter();
      }
      if (!adapter) {
        adapter = await navigator.gpu.requestAdapter({ forceFallbackAdapter: true });
      }
      if (!adapter) {
        throw new Error('WebGPU adapter unavailable');
      }
      const requiredFeatures = [];
      if (adapter.features.has('timestamp-query')) {
        requiredFeatures.push('timestamp-query');
        engine.hasTimestampQuery = true;
      }
      const device = await adapter.requestDevice({ requiredFeatures });
      engine._attachDeviceLostHandler(device);
      engine.device = device;

      try {
        const info = adapter.info || (adapter.requestAdapterInfo ? await adapter.requestAdapterInfo() : null);
        if (info) {
          engine.adapterInfo = [info.vendor, info.architecture, info.description]
            .filter(Boolean)
            .join(' ')
            .trim();
        }
      } catch (_) {
        // Optional adapter metadata
      }

      const context = canvas.getContext('webgpu');
      if (!context) {
        throw new Error('Failed to acquire webgpu canvas context');
      }
      engine.context = context;
      engine.swapFormat = navigator.gpu.getPreferredCanvasFormat();

      const wgslResp = await fetch(wgslUrl);
      if (!wgslResp.ok) {
        throw new Error(`Failed to fetch ${wgslUrl}: HTTP ${wgslResp.status}`);
      }
      engine.wgslCode = await wgslResp.text();
      await engine._initWebGpuResources();

      engine.backend = 'webgpu';
    } catch (err) {
      console.warn('[Clearstem] WebGPU unavailable, falling back to WASM Canvas2D:', err.message);
      engine.backend = 'wasm-canvas2d';
      engine.adapterInfo = `Fallback (${err.message})`;
      engine.ctx2d = canvas.getContext('2d');
    }

    return engine;
  }

  _attachDeviceLostHandler(device) {
    device.lost.then((info) => {
      if (this.device !== device) return;
      console.warn('[Clearstem WebGPU] Device lost:', info.reason, info.message);
      this._deviceLost = true;
    });
  }

  async _initWebGpuResources() {
    const device = this.device;
    this.context.configure({
      device,
      format: this.swapFormat,
      alphaMode: 'opaque',
    });

    const module = device.createShaderModule({ label: 'clearstem-shaders', code: this.wgslCode });
    const compInfo = await module.getCompilationInfo();
    const errs = compInfo.messages.filter((m) => m.type === 'error');
    if (errs.length > 0) {
      throw new Error('WGSL compile error: ' + errs.map((e) => `L${e.lineNum}: ${e.message}`).join('; '));
    }

    this.rasterPipeline = device.createComputePipeline({
      label: 'rasterize_glyph_a8',
      layout: 'auto',
      compute: { module, entryPoint: 'rasterize_glyph_a8' },
    });
    this.polishPipeline = device.createComputePipeline({
      label: 'polish_atlas_a8',
      layout: 'auto',
      compute: { module, entryPoint: 'polish_atlas_a8' },
    });
    this.quadPipeline = device.createRenderPipeline({
      label: 'composite_quads',
      layout: 'auto',
      vertex: { module, entryPoint: 'vs_quad' },
      fragment: {
        module,
        entryPoint: 'fs_quad',
        targets: [{
          format: 'rgba16float',
          blend: {
            color: {
              srcFactor: 'src-alpha',
              dstFactor: 'one-minus-src-alpha',
              operation: 'add',
            },
            alpha: {
              srcFactor: 'one',
              dstFactor: 'one-minus-src-alpha',
              operation: 'add',
            },
          },
        }],
      },
      primitive: { topology: 'triangle-list' },
    });
    this.presentPipeline = device.createRenderPipeline({
      label: 'present_swapchain',
      layout: 'auto',
      vertex: { module, entryPoint: 'vs_present' },
      fragment: {
        module,
        entryPoint: 'fs_present',
        targets: [{ format: this.swapFormat }],
      },
      primitive: { topology: 'triangle-list' },
    });

    this.compUniformBuf = device.createBuffer({
      size: 32,
      usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
    });
    this.renUniformBuf = device.createBuffer({
      size: 80,
      usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
    });

    // Clear dynamic buffers so they are cleanly reallocated on the new device
    this.tilesBuf = null; this.tilesBufCap = 0;
    this.blocksBuf = null; this.blocksBufCap = 0;
    this.segmentsBuf = null; this.segmentsBufCap = 0;
    this.quadsBuf = null; this.quadsBufCap = 0;
    this.atlasRawBuf = null; this.atlasPolishedBuf = null; this.atlasBufCap = 0;
    this.offscreenTex = null; this.offscreenW = 0; this.offscreenH = 0;
    this.queryBusy = false;

    if (this.hasTimestampQuery) {
      this.querySet = device.createQuerySet({ type: 'timestamp', count: 4 });
      this.queryResolveBuf = device.createBuffer({
        size: 32,
        usage: GPUBufferUsage.QUERY_RESOLVE | GPUBufferUsage.COPY_SRC,
      });
      this.queryReadBuf = device.createBuffer({
        size: 32,
        usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ,
      });
    }
    this._deviceLost = false;
  }

  async _recoverWebGpu() {
    if (this._recovering) return false;
    this._recovering = true;
    try {
      let adapter = await navigator.gpu.requestAdapter({ powerPreference: 'high-performance' });
      if (!adapter) adapter = await navigator.gpu.requestAdapter();
      if (!adapter) return false;
      const requiredFeatures = [];
      this.hasTimestampQuery = adapter.features.has('timestamp-query');
      if (this.hasTimestampQuery) requiredFeatures.push('timestamp-query');
      const device = await adapter.requestDevice({ requiredFeatures });
      this._attachDeviceLostHandler(device);
      this.device = device;
      await this._initWebGpuResources();
      console.info('[Clearstem WebGPU] Recovered WebGPU device after loss.');
      return true;
    } catch (err) {
      console.warn('[Clearstem WebGPU] Recovery failed:', err);
      return false;
    } finally {
      this._recovering = false;
    }
  }

  loadFont(slot, arrayBuffer) {
    const bytes = new Uint8Array(arrayBuffer);
    const ptr = this.wasm.alloc(bytes.length);
    new Uint8Array(this.memory.buffer, ptr, bytes.length).set(bytes);
    const numGlyphs = this.wasm.load_font(slot, ptr, bytes.length);
    this.wasm.dealloc(ptr, bytes.length);
    if (numGlyphs < 0) {
      throw new Error(`Invalid font file (code ${numGlyphs})`);
    }
    const metaPtr = this.wasm.font_meta_ptr();
    const dv = new DataView(this.memory.buffer, metaPtr, 32);
    return {
      numGlyphs: dv.getUint32(0, true),
      unitsPerEm: dv.getUint32(4, true),
      hasWght: dv.getUint32(8, true) !== 0,
      wghtMin: dv.getFloat32(12, true),
      wghtDef: dv.getFloat32(16, true),
      wghtMax: dv.getFloat32(20, true),
      isCff: dv.getUint32(24, true) !== 0,
      valid: dv.getUint32(28, true) !== 0,
    };
  }

  _deferDestroy(resource) {
    if (!resource) return;
    const dev = this.device;
    if (dev && dev.queue && !this._deviceLost) {
      dev.queue.onSubmittedWorkDone()
        .catch(() => {})
        .finally(() => {
          try { resource.destroy(); } catch (_) {}
        });
    } else {
      try { resource.destroy(); } catch (_) {}
    }
  }

  _ensureStorageBuffer(propName, capName, byteLen, extraUsage = 0) {
    const minSize = Math.max(64, Math.ceil(byteLen / 64) * 64);
    if (!this[propName] || this[capName] < minSize) {
      const oldBuf = this[propName];
      const newCap = Math.max(minSize, Math.ceil(this[capName] * 1.5));
      this[propName] = this.device.createBuffer({
        size: newCap,
        usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST | extraUsage,
      });
      this[capName] = newCap;
      this._deferDestroy(oldBuf);
    }
  }

  _ensureOffscreenTexture(w, h) {
    if (!this.offscreenTex || this.offscreenW !== w || this.offscreenH !== h) {
      const oldTex = this.offscreenTex;
      this.offscreenTex = this.device.createTexture({
        size: [w, h],
        format: 'rgba16float',
        usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING,
      });
      this.offscreenW = w;
      this.offscreenH = h;
      this._deferDestroy(oldTex);
    }
  }

  _readSummary() {
    const ptr = this.wasm.summary_ptr();
    const dv = new DataView(this.memory.buffer, ptr, 64);
    return {
      atlasW: dv.getUint32(0, true),
      atlasH: dv.getUint32(4, true),
      tileCount: dv.getUint32(8, true),
      blockCount: dv.getUint32(12, true),
      segmentCount: dv.getUint32(16, true),
      quadCount: dv.getUint32(20, true),
      diagCount: dv.getUint32(24, true),
      pixelGridStrike: dv.getUint32(28, true) !== 0,
      contentHeightPx: dv.getFloat32(32, true),
      meanFGrid: dv.getFloat32(36, true),
      lineCount: dv.getUint32(40, true),
      mode: dv.getUint32(44, true),
      ascenderPx: dv.getFloat32(48, true),
      descenderPx: dv.getFloat32(52, true),
      lineHeightPx: dv.getFloat32(56, true),
    };
  }

  _readQuads(count) {
    const ptr = this.wasm.quads_ptr();
    const dv = new DataView(this.memory.buffer, ptr, count * 48);
    const out = new Array(count);
    for (let i = 0; i < count; i++) {
      const o = i * 48;
      out[i] = {
        x: dv.getFloat32(o, true),
        y: dv.getFloat32(o + 4, true),
        w: dv.getFloat32(o + 8, true),
        h: dv.getFloat32(o + 12, true),
        stockAx: dv.getUint32(o + 16, true),
        stockAy: dv.getUint32(o + 20, true),
        csAx: dv.getUint32(o + 24, true),
        csAy: dv.getUint32(o + 28, true),
        diagIdx: dv.getUint32(o + 32, true),
        codepoint: dv.getUint32(o + 36, true),
        stockTileIdx: dv.getUint32(o + 40, true),
        csTileIdx: dv.getUint32(o + 44, true),
      };
    }
    return out;
  }

  _readDiags(count) {
    const ptr = this.wasm.diags_ptr();
    const dv = new DataView(this.memory.buffer, ptr, count * 64);
    const out = new Array(count);
    for (let i = 0; i < count; i++) {
      const o = i * 64;
      const flags = dv.getUint32(o + 56, true);
      const twh = dv.getUint32(o + 60, true);
      out[i] = {
        idx: i,
        glyphId: dv.getUint32(o, true),
        codepoint: dv.getUint32(o + 4, true),
        stockTileIdx: dv.getUint32(o + 8, true),
        csTileIdx: dv.getUint32(o + 12, true),
        wX: dv.getFloat32(o + 16, true),
        wY: dv.getFloat32(o + 20, true),
        wHyd: dv.getFloat32(o + 24, true),
        cEff: dv.getFloat32(o + 28, true),
        dxPx: dv.getFloat32(o + 32, true),
        dyPx: dv.getFloat32(o + 36, true),
        fGrid: dv.getFloat32(o + 40, true),
        ppem: dv.getFloat32(o + 44, true),
        coverageAuth: dv.getUint32(o + 48, true),
        effQ8: dv.getUint32(o + 52, true),
        bypassed: (flags & 1) !== 0,
        pixelGridStrike: (flags & 2) !== 0,
        fallbackHydraulic: (flags & 4) !== 0,
        scratchOverflow: (flags & 8) !== 0,
        tileW: twh >>> 16,
        tileH: twh & 0xffff,
      };
    }
    return out;
  }

  _readTiles(count) {
    const ptr = this.wasm.tiles_ptr();
    const dv = new DataView(this.memory.buffer, ptr, count * 32);
    const out = new Array(count);
    for (let i = 0; i < count; i++) {
      const o = i * 32;
      out[i] = {
        atlasX: dv.getUint32(o, true),
        atlasY: dv.getUint32(o + 4, true),
        w: dv.getUint32(o + 8, true),
        h: dv.getUint32(o + 12, true),
        segStart: dv.getUint32(o + 16, true),
        segCount: dv.getUint32(o + 20, true),
        effQ8: dv.getUint32(o + 24, true),
        flags: dv.getUint32(o + 28, true),
      };
    }
    return out;
  }

  async layoutAndRender(opts) {
    const fgSrgb = hexToSrgb(opts.fgHex);
    const bgSrgb = hexToSrgb(opts.bgHex);
    const fgLin = srgbToLinear3(fgSrgb);
    const bgLin = srgbToLinear3(bgSrgb);
    const fgYLin = rec709LinearLuma(fgLin);

    // 1. Run WASM shaping + PGOC outline extraction + atlas packing
    const enc = new TextEncoder().encode(opts.text || '');
    const t0 = performance.now();
    const textPtr = this.wasm.alloc(Math.max(1, enc.length));
    if (enc.length > 0) {
      new Uint8Array(this.memory.buffer, textPtr, enc.length).set(enc);
    }
    this.wasm.layout_text(
      opts.slot ?? 0,
      textPtr,
      enc.length,
      opts.ppemCss ?? 15,
      opts.dprScale ?? 1,
      opts.wght ?? 400,
      opts.mode ?? 1,
      opts.strength ?? 1.0,
      fgYLin,
      opts.maxWidthPx ?? this.canvas.width,
      opts.rtlHint ?? 0,
    );
    this.wasm.dealloc(textPtr, Math.max(1, enc.length));
    const wasmMs = performance.now() - t0;

    const summary = this._readSummary();
    this.lastSummary = summary;
    this.lastQuads = this._readQuads(summary.quadCount);
    this.lastDiags = this._readDiags(summary.diagCount);
    this.lastTiles = this._readTiles(summary.tileCount);
    this.lastViewOpts = { ...opts, fgSrgb, bgSrgb, fgLin, bgLin, fgYLin };
    this.lastTiming.wasmMs = wasmMs;

    if (this.backend === 'webgpu') {
      try {
        if (this._deviceLost) {
          await this._recoverWebGpu();
        }
        await this._runWebGpuComputeAndComposite(this.lastViewOpts);
      } catch (err) {
        console.warn('[Clearstem WebGPU] Frame error, attempting recovery:', err);
        this._deviceLost = true;
        if (await this._recoverWebGpu()) {
          await this._runWebGpuComputeAndComposite(this.lastViewOpts);
        }
      }
    } else {
      const c0 = performance.now();
      this.wasm.cpu_rasterize_and_polish(fgYLin, opts.strength ?? 1.0);
      this.lastTiming.gpuSubmitMs = performance.now() - c0;
      this.lastTiming.gpuRasterMs = null;
      this.lastTiming.gpuPolishMs = null;
      this._renderCanvas2D(this.lastViewOpts);
    }

    return this.getTelemetry();
  }

  recompositeOnly(partialOpts) {
    if (!this.lastSummary || !this.lastViewOpts) return;
    const merged = { ...this.lastViewOpts, ...partialOpts };
    merged.fgSrgb = hexToSrgb(merged.fgHex);
    merged.bgSrgb = hexToSrgb(merged.bgHex);
    merged.fgLin = srgbToLinear3(merged.fgSrgb);
    merged.bgLin = srgbToLinear3(merged.bgSrgb);
    merged.fgYLin = rec709LinearLuma(merged.fgLin);
    this.lastViewOpts = merged;

    if (this.backend === 'webgpu') {
      this._runWebGpuCompositeOnly(merged);
    } else {
      this._renderCanvas2D(merged);
    }
  }

  async _runWebGpuComputeAndComposite(v) {
    const dev = this.device;
    const sum = this.lastSummary;
    const atlasPixels = Math.max(64, sum.atlasW * sum.atlasH);
    const atlasBytes = atlasPixels * 4;

    // Ensure GPU storage buffers
    this._ensureStorageBuffer('tilesBuf', 'tilesBufCap', this.wasm.tiles_byte_len());
    this._ensureStorageBuffer('blocksBuf', 'blocksBufCap', this.wasm.blocks_byte_len());
    this._ensureStorageBuffer('segmentsBuf', 'segmentsBufCap', this.wasm.segments_byte_len());
    this._ensureStorageBuffer('quadsBuf', 'quadsBufCap', this.wasm.quads_byte_len());
    if (!this.atlasRawBuf || this.atlasBufCap < atlasBytes) {
      const oldRaw = this.atlasRawBuf;
      const oldPol = this.atlasPolishedBuf;
      const cap = Math.max(atlasBytes, 1024 * 256 * 4);
      this.atlasRawBuf = dev.createBuffer({
        size: cap,
        usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC | GPUBufferUsage.COPY_DST,
      });
      this.atlasPolishedBuf = dev.createBuffer({
        size: cap,
        usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC | GPUBufferUsage.COPY_DST,
      });
      this.atlasBufCap = cap;
      this._deferDestroy(oldRaw);
      this._deferDestroy(oldPol);
    }

    // Zero-copy upload directly from WASM linear memory
    const mem = this.memory.buffer;
    const tBytes = this.wasm.tiles_byte_len();
    if (tBytes > 0) dev.queue.writeBuffer(this.tilesBuf, 0, mem, this.wasm.tiles_ptr(), tBytes);
    const bBytes = this.wasm.blocks_byte_len();
    if (bBytes > 0) dev.queue.writeBuffer(this.blocksBuf, 0, mem, this.wasm.blocks_ptr(), bBytes);
    const sBytes = this.wasm.segments_byte_len();
    if (sBytes > 0) dev.queue.writeBuffer(this.segmentsBuf, 0, mem, this.wasm.segments_ptr(), sBytes);
    const qBytes = this.wasm.quads_byte_len();
    if (qBytes > 0) dev.queue.writeBuffer(this.quadsBuf, 0, mem, this.wasm.quads_ptr(), qBytes);

    // Compute uniforms
    const compArr = new ArrayBuffer(32);
    const compDv = new DataView(compArr);
    compDv.setUint32(0, sum.atlasW, true);
    compDv.setUint32(4, sum.atlasH, true);
    compDv.setUint32(8, sum.blockCount, true);
    compDv.setUint32(12, 0, true);
    compDv.setFloat32(16, v.fgLin[0], true);
    compDv.setFloat32(20, v.fgLin[1], true);
    compDv.setFloat32(24, v.fgLin[2], true);
    compDv.setFloat32(28, 1.0, true);
    dev.queue.writeBuffer(this.compUniformBuf, 0, compArr);

    const enc = dev.createCommandEncoder({ label: 'clearstem-frame' });
    const useTs = this.hasTimestampQuery && !this.queryBusy && sum.blockCount > 0;

    if (sum.blockCount > 0) {
      const rasterBG = dev.createBindGroup({
        layout: this.rasterPipeline.getBindGroupLayout(0),
        entries: [
          { binding: 0, resource: { buffer: this.compUniformBuf } },
          { binding: 1, resource: { buffer: this.tilesBuf } },
          { binding: 2, resource: { buffer: this.blocksBuf } },
          { binding: 3, resource: { buffer: this.segmentsBuf } },
          { binding: 4, resource: { buffer: this.atlasRawBuf } },
        ],
      });
      const rPassDesc = useTs
        ? { timestampWrites: { querySet: this.querySet, beginningOfPassWriteIndex: 0, endOfPassWriteIndex: 1 } }
        : {};
      const rPass = enc.beginComputePass(rPassDesc);
      rPass.setPipeline(this.rasterPipeline);
      rPass.setBindGroup(0, rasterBG);
      rPass.dispatchWorkgroups(sum.blockCount, 1, 1);
      rPass.end();

      const polishBG = dev.createBindGroup({
        layout: this.polishPipeline.getBindGroupLayout(0),
        entries: [
          { binding: 0, resource: { buffer: this.compUniformBuf } },
          { binding: 1, resource: { buffer: this.tilesBuf } },
          { binding: 2, resource: { buffer: this.blocksBuf } },
          { binding: 3, resource: { buffer: this.atlasRawBuf } },
          { binding: 4, resource: { buffer: this.atlasPolishedBuf } },
        ],
      });
      const pPassDesc = useTs
        ? { timestampWrites: { querySet: this.querySet, beginningOfPassWriteIndex: 2, endOfPassWriteIndex: 3 } }
        : {};
      const pPass = enc.beginComputePass(pPassDesc);
      pPass.setPipeline(this.polishPipeline);
      pPass.setBindGroup(0, polishBG);
      pPass.dispatchWorkgroups(sum.blockCount, 1, 1);
      pPass.end();

      if (useTs) {
        enc.resolveQuerySet(this.querySet, 0, 4, this.queryResolveBuf, 0);
        enc.copyBufferToBuffer(this.queryResolveBuf, 0, this.queryReadBuf, 0, 32);
      }
    }

    this._encodeCompositePasses(enc, v);

    const g0 = performance.now();
    dev.queue.submit([enc.finish()]);
    // Bound GPU synchronization wait so a stalled or lost mobile GPU never permanently wedges UI renders
    await Promise.race([
      dev.queue.onSubmittedWorkDone().catch(() => {}),
      new Promise((resolve) => setTimeout(resolve, 2500)),
    ]);
    this.lastTiming.gpuSubmitMs = performance.now() - g0;

    if (useTs) {
      this.queryBusy = true;
      try {
        await this.queryReadBuf.mapAsync(GPUMapMode.READ);
        const ts = new BigUint64Array(this.queryReadBuf.getMappedRange());
        const rNs = Number(ts[1] - ts[0]);
        const pNs = Number(ts[3] - ts[2]);
        this.queryReadBuf.unmap();
        if (rNs >= 0 && rNs < 5e9) this.lastTiming.gpuRasterMs = rNs / 1e6;
        if (pNs >= 0 && pNs < 5e9) this.lastTiming.gpuPolishMs = pNs / 1e6;
      } catch (_) {
        // Ignore transient map error
      } finally {
        this.queryBusy = false;
      }
    }
  }

  _runWebGpuCompositeOnly(v) {
    const dev = this.device;
    const enc = dev.createCommandEncoder({ label: 'clearstem-recomposite' });
    this._encodeCompositePasses(enc, v);
    dev.queue.submit([enc.finish()]);
  }

  _encodeCompositePasses(enc, v) {
    const dev = this.device;
    const sum = this.lastSummary;
    const cw = Math.max(1, this.canvas.width);
    const ch = Math.max(1, this.canvas.height);
    this._ensureOffscreenTexture(cw, ch);

    const isLinearHdr = (v.mode ?? 1) === 4 ? 1 : 0;
    const fgCol = isLinearHdr ? v.fgLin : v.fgSrgb;
    const bgCol = isLinearHdr ? v.bgLin : v.bgSrgb;
    const splitX = (v.splitRatio ?? 0.5) * cw;

    const renArr = new ArrayBuffer(80);
    const dv = new DataView(renArr);
    dv.setFloat32(0, cw, true);
    dv.setFloat32(4, ch, true);
    dv.setUint32(8, sum.atlasW, true);
    dv.setUint32(12, sum.atlasH, true);
    dv.setFloat32(16, fgCol[0], true);
    dv.setFloat32(20, fgCol[1], true);
    dv.setFloat32(24, fgCol[2], true);
    dv.setFloat32(28, 1.0, true);
    dv.setFloat32(32, bgCol[0], true);
    dv.setFloat32(36, bgCol[1], true);
    dv.setFloat32(40, bgCol[2], true);
    dv.setFloat32(44, 1.0, true);
    dv.setFloat32(48, splitX, true);
    dv.setUint32(52, v.viewMode ?? 0, true);
    dv.setUint32(56, isLinearHdr, true);
    dv.setInt32(60, v.selectedDiag ?? -1, true);
    dv.setFloat32(64, v.scrollY ?? 0, true);
    dev.queue.writeBuffer(this.renUniformBuf, 0, renArr);

    // Pass 3a: Composite glyph quads onto rgba16float surface
    const offView = this.offscreenTex.createView();
    const quadPass = enc.beginRenderPass({
      colorAttachments: [{
        view: offView,
        loadOp: 'clear',
        storeOp: 'store',
        clearValue: { r: bgCol[0], g: bgCol[1], b: bgCol[2], a: 1.0 },
      }],
    });
    if (sum.quadCount > 0) {
      const quadBG = dev.createBindGroup({
        layout: this.quadPipeline.getBindGroupLayout(0),
        entries: [
          { binding: 0, resource: { buffer: this.renUniformBuf } },
          { binding: 1, resource: { buffer: this.quadsBuf } },
          { binding: 2, resource: { buffer: this.atlasPolishedBuf } },
        ],
      });
      quadPass.setPipeline(this.quadPipeline);
      quadPass.setBindGroup(0, quadBG);
      quadPass.draw(6, sum.quadCount, 0, 0);
    }
    quadPass.end();

    // Pass 3b: Present to swapchain canvas
    const swapView = this.context.getCurrentTexture().createView();
    const presBG = dev.createBindGroup({
      layout: this.presentPipeline.getBindGroupLayout(0),
      entries: [
        { binding: 0, resource: { buffer: this.renUniformBuf } },
        { binding: 1, resource: offView },
      ],
    });
    const presPass = enc.beginRenderPass({
      colorAttachments: [{
        view: swapView,
        loadOp: 'clear',
        storeOp: 'store',
        clearValue: { r: v.bgSrgb[0], g: v.bgSrgb[1], b: v.bgSrgb[2], a: 1.0 },
      }],
    });
    presPass.setPipeline(this.presentPipeline);
    presPass.setBindGroup(0, presBG);
    presPass.draw(3, 1, 0, 0);
    presPass.end();
  }

  _renderCanvas2D(v) {
    const ctx = this.ctx2d;
    if (!ctx || !this.lastSummary) return;
    const cw = this.canvas.width;
    const ch = this.canvas.height;
    const sum = this.lastSummary;
    const isLinearHdr = (v.mode ?? 1) === 4;
    const fgCol = isLinearHdr ? v.fgLin : v.fgSrgb;
    const bgCol = isLinearHdr ? v.bgLin : v.bgSrgb;
    const splitX = (v.splitRatio ?? 0.5) * cw;
    const viewMode = v.viewMode ?? 0;
    const scrollY = v.scrollY ?? 0;

    const img = ctx.createImageData(cw, ch);
    const data = img.data;
    const fbuf = new Float32Array(cw * ch * 3);
    for (let i = 0; i < cw * ch; i++) {
      fbuf[i * 3] = bgCol[0];
      fbuf[i * 3 + 1] = bgCol[1];
      fbuf[i * 3 + 2] = bgCol[2];
    }

    const atlasPtr = this.wasm.cpu_polished_atlas_ptr();
    const atlas = new Uint8Array(this.memory.buffer, atlasPtr, sum.atlasW * sum.atlasH);
    const aw = sum.atlasW;

    for (const q of this.lastQuads) {
      const qx = Math.floor(q.x);
      const qy = Math.floor(q.y - scrollY);
      const qw = q.w | 0;
      const qh = q.h | 0;
      for (let ly = 0; ly < qh; ly++) {
        const sy = qy + ly;
        if (sy < 0 || sy >= ch) continue;
        for (let lx = 0; lx < qw; lx++) {
          const sx = qx + lx;
          if (sx < 0 || sx >= cw) continue;
          const sc = atlas[(q.stockAy + ly) * aw + (q.stockAx + lx)] / 255;
          const cc = atlas[(q.csAy + ly) * aw + (q.csAx + lx)] / 255;
          const pOff = (sy * cw + sx) * 3;
          if (viewMode === 3) {
            const d = cc - sc;
            const mag = Math.min(1, Math.abs(d) * 6);
            if (mag > 0.005 || sc > 0.005) {
              const hr = d >= 0 ? 0.15 : 1.0;
              const hg = d >= 0 ? 0.78 : 0.32;
              const hb = d >= 0 ? 1.0 : 0.25;
              const gr = bgCol[0] + (fgCol[0] - bgCol[0]) * sc * 0.28;
              const gg = bgCol[1] + (fgCol[1] - bgCol[1]) * sc * 0.28;
              const gb = bgCol[2] + (fgCol[2] - bgCol[2]) * sc * 0.28;
              fbuf[pOff] = gr + (hr - gr) * mag;
              fbuf[pOff + 1] = gg + (hg - gg) * mag;
              fbuf[pOff + 2] = gb + (hb - gb) * mag;
            }
          } else {
            const a = viewMode === 2 ? sc : viewMode === 1 ? cc : (sx < splitX ? sc : cc);
            if (a > 0) {
              fbuf[pOff] = fbuf[pOff] * (1 - a) + fgCol[0] * a;
              fbuf[pOff + 1] = fbuf[pOff + 1] * (1 - a) + fgCol[1] * a;
              fbuf[pOff + 2] = fbuf[pOff + 2] * (1 - a) + fgCol[2] * a;
            }
          }
        }
      }
    }

    for (let y = 0; y < ch; y++) {
      for (let x = 0; x < cw; x++) {
        const pi = y * cw + x;
        let r = fbuf[pi * 3];
        let g = fbuf[pi * 3 + 1];
        let b = fbuf[pi * 3 + 2];
        if (isLinearHdr) {
          r = srgbFromLinear1(r);
          g = srgbFromLinear1(g);
          b = srgbFromLinear1(b);
        }
        if (viewMode === 0 && Math.abs(x - splitX) < 0.75) {
          const bgLuma = 0.2126 * v.bgSrgb[0] + 0.7152 * v.bgSrgb[1] + 0.0722 * v.bgSrgb[2];
          const lc = bgLuma > 0.45 ? 0.15 : 0.85;
          r = r * 0.45 + lc * 0.55;
          g = g * 0.45 + lc * 0.55;
          b = b * 0.45 + lc * 0.55;
        }
        const o = pi * 4;
        data[o] = Math.round(Math.max(0, Math.min(1, r)) * 255);
        data[o + 1] = Math.round(Math.max(0, Math.min(1, g)) * 255);
        data[o + 2] = Math.round(Math.max(0, Math.min(1, b)) * 255);
        data[o + 3] = 255;
      }
    }
    ctx.putImageData(img, 0, 0);
  }

  /** Read exact paired (Stock, Clearstem) A8 pixel tiles for a glyph diagnostic entry. */
  async readGlyphPixels(diagIdx) {
    if (!this.lastSummary || diagIdx < 0 || diagIdx >= this.lastDiags.length) return null;
    const diag = this.lastDiags[diagIdx];
    const sTile = this.lastTiles[diag.stockTileIdx];
    const cTile = this.lastTiles[diag.csTileIdx];
    if (!sTile || !cTile || sTile.w <= 0 || sTile.h <= 0) return null;
    const w = sTile.w;
    const h = sTile.h;
    const aw = this.lastSummary.atlasW;

    const stockU8 = new Uint8Array(w * h);
    const csU8 = new Uint8Array(w * h);

    if (this.backend === 'webgpu') {
      if (this._deviceLost || !this.device || !this.atlasPolishedBuf) return null;
      const minY = Math.min(sTile.atlasY, cTile.atlasY);
      const maxY = Math.min(this.lastSummary.atlasH, Math.max(sTile.atlasY + sTile.h, cTile.atlasY + cTile.h));
      const rowCount = Math.max(1, maxY - minY);
      const srcOffset = minY * aw * 4;
      const byteSize = rowCount * aw * 4;
      if (srcOffset + byteSize > this.atlasBufCap) return null;

      const readBuf = this.device.createBuffer({
        size: byteSize,
        usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ,
      });
      try {
        const enc = this.device.createCommandEncoder();
        enc.copyBufferToBuffer(this.atlasPolishedBuf, srcOffset, readBuf, 0, byteSize);
        this.device.queue.submit([enc.finish()]);
        await readBuf.mapAsync(GPUMapMode.READ);
        const u32 = new Uint32Array(readBuf.getMappedRange());
        for (let y = 0; y < h; y++) {
          const sRow = (sTile.atlasY - minY + y) * aw + sTile.atlasX;
          const cRow = (cTile.atlasY - minY + y) * aw + cTile.atlasX;
          for (let x = 0; x < w; x++) {
            stockU8[y * w + x] = u32[sRow + x] & 0xff;
            csU8[y * w + x] = u32[cRow + x] & 0xff;
          }
        }
        readBuf.unmap();
      } catch (err) {
        console.warn('[Clearstem WebGPU] readGlyphPixels failed:', err);
        return null;
      } finally {
        readBuf.destroy();
      }
    } else {
      const atlas = new Uint8Array(
        this.memory.buffer,
        this.wasm.cpu_polished_atlas_ptr(),
        aw * this.lastSummary.atlasH,
      );
      for (let y = 0; y < h; y++) {
        const sRow = (sTile.atlasY + y) * aw + sTile.atlasX;
        const cRow = (cTile.atlasY + y) * aw + cTile.atlasX;
        for (let x = 0; x < w; x++) {
          stockU8[y * w + x] = atlas[sRow + x];
          csU8[y * w + x] = atlas[cRow + x];
        }
      }
    }

    let changed = 0;
    let maxAbsDiff = 0;
    let sumStock = 0;
    let sumCs = 0;
    for (let i = 0; i < w * h; i++) {
      const d = csU8[i] - stockU8[i];
      if (d !== 0) changed++;
      if (Math.abs(d) > maxAbsDiff) maxAbsDiff = Math.abs(d);
      sumStock += stockU8[i];
      sumCs += csU8[i];
    }

    return {
      diag,
      w,
      h,
      stockU8,
      csU8,
      changedPixels: changed,
      maxAbsDiff,
      sumStock,
      sumCs,
      coverageDeltaPct: sumStock > 0 ? ((sumCs - sumStock) / sumStock) * 100 : 0,
    };
  }

  /** Compare the entire live WebGPU polished atlas against the WASM CPU reference pixel-by-pixel. */
  async verifyCpuGpuParity() {
    if (!this.lastSummary || !this.lastViewOpts) return null;
    const sum = this.lastSummary;
    const v = this.lastViewOpts;
    this.wasm.cpu_rasterize_and_polish(v.fgYLin, v.strength ?? 1.0);
    const total = sum.atlasW * sum.atlasH;
    if (this.backend !== 'webgpu') {
      return { backend: this.backend, checkedPixels: total, mismatchedPixels: 0, maxAbsDiff: 0 };
    }

    const byteSize = total * 4;
    const readBuf = this.device.createBuffer({
      size: byteSize,
      usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ,
    });
    const enc = this.device.createCommandEncoder();
    enc.copyBufferToBuffer(this.atlasPolishedBuf, 0, readBuf, 0, byteSize);
    this.device.queue.submit([enc.finish()]);
    await readBuf.mapAsync(GPUMapMode.READ);
    const gpuU32 = new Uint32Array(readBuf.getMappedRange());
    const cpuU8 = new Uint8Array(this.memory.buffer, this.wasm.cpu_polished_atlas_ptr(), total);

    let checked = 0;
    let mismatched = 0;
    let maxAbsDiff = 0;
    const aw = sum.atlasW;
    for (const tile of this.lastTiles) {
      for (let y = 0; y < tile.h; y++) {
        const row = (tile.atlasY + y) * aw + tile.atlasX;
        for (let x = 0; x < tile.w; x++) {
          const idx = row + x;
          const g = gpuU32[idx] & 0xff;
          const c = cpuU8[idx];
          const diff = Math.abs(g - c);
          checked++;
          if (diff > 0) mismatched++;
          if (diff > maxAbsDiff) maxAbsDiff = diff;
        }
      }
    }
    readBuf.unmap();
    readBuf.destroy();
    return {
      backend: this.backend,
      checkedPixels: checked,
      mismatchedPixels: mismatched,
      maxAbsDiff,
    };
  }

  /** Find which glyph quad contains canvas pixel `(px, py)`. */
  hitTestQuad(px, py) {
    const scrollY = this.lastViewOpts?.scrollY ?? 0;
    for (let i = 0; i < this.lastQuads.length; i++) {
      const q = this.lastQuads[i];
      const qy = q.y - scrollY;
      if (px >= q.x && px <= q.x + q.w && py >= qy && py <= qy + q.h) {
        return q;
      }
    }
    return null;
  }

  getTelemetry() {
    const sum = this.lastSummary || {};
    return {
      backend: this.backend,
      adapterInfo: this.adapterInfo,
      hasTimestampQuery: this.hasTimestampQuery,
      wasmMs: this.lastTiming.wasmMs,
      gpuRasterMs: this.lastTiming.gpuRasterMs,
      gpuPolishMs: this.lastTiming.gpuPolishMs,
      gpuSubmitMs: this.lastTiming.gpuSubmitMs,
      atlasW: sum.atlasW || 0,
      atlasH: sum.atlasH || 0,
      atlasBytes: (sum.atlasW || 0) * (sum.atlasH || 0),
      tileCount: sum.tileCount || 0,
      blockCount: sum.blockCount || 0,
      segmentCount: sum.segmentCount || 0,
      quadCount: sum.quadCount || 0,
      diagCount: sum.diagCount || 0,
      pixelGridStrike: !!sum.pixelGridStrike,
      meanFGrid: sum.meanFGrid || 0,
      contentHeightPx: sum.contentHeightPx || 0,
      lineCount: sum.lineCount || 0,
    };
  }
}
