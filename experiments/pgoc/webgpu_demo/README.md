# Clearstem WebGPU + WASM Typography Playground

Interactive browser playground for experiencing, inspecting, benchmarking, and blind-testing **Clearstem** without installing patched system libraries.

> **Architecture note:** This playground renders typography inside an HTML `<canvas>` using pure-Rust WebAssembly (`harfrust` OpenType shaping + `skrifa` outline extraction + `clearstem` PGOC v2) feeding WebGPU WGSL compute and render shaders (`shaders.wgsl`). It makes Clearstem's exact geometry compensation and Stage 2 coverage polish inspectable on any OS, and does **not** replace the browser's native DOM/HTML text engine.

## Pipeline

1. **Text Shaping & Outlines (`clearstem_wasm.wasm`)**: `harfrust` shapes Latin, Serif, Monospace, Diacritics, Variable Fonts (`wght`), and Arabic RTL (`GSUB`/`GPOS`), while `skrifa` + `clearstem::pgoc::PgocPen` extracts paired Stock and Clearstem outlines and packs `8×8` pixel work-blocks into a shared A8 glyph atlas.
2. **WGSL Compute Pass 1 (`rasterize_glyph_a8`)**: Analytical signed horizontal trapezoid-area scan-converter matching FreeType's smooth rasterizer.
3. **WGSL Compute Pass 2 (`polish_atlas_a8`)**: Bit-exact WGSL port of Clearstem's frozen Unified Auto sRGB Stage 2 coverage polish (`clearstem_polish_auto_srgb_u8`) and Linear/HDR foreground-luminance coverage conditioning (`clearstem_condition_linear_hdr_alpha`).
4. **WGSL Render Passes (`vs_quad`/`fs_quad` + `vs_present`)**: Hardware-accelerated compositing in sRGB or true physical linear light (`rgba16float` → IEC 61966-2-1 sRGB), with an interactive Before / After split-screen wipe curtain and 6× diff heatmap.

If a browser lacks WebGPU (`navigator.gpu`), the playground automatically falls back to the exact same WASM analytical rasterizer and Stage 2 polish over Canvas2D.

## Run Locally

```bash
cd experiments/pgoc/webgpu_demo
python3 -m http.server 8080
# Open http://localhost:8080
```

## Deploy to GitHub Pages

The `experiments/pgoc/webgpu_demo/` directory is 100% static with zero bundler or Node build step required. Publish this directory directly to GitHub Pages (or any static host with proper `.wasm` MIME type `application/wasm`).

## Rebuild WebAssembly Module

```bash
rustup target add wasm32-unknown-unknown
cargo build --manifest-path rust/clearstem-wasm/Cargo.toml --target wasm32-unknown-unknown --release
cp rust/clearstem-wasm/target/wasm32-unknown-unknown/release/clearstem_wasm.wasm \
   experiments/pgoc/webgpu_demo/clearstem_wasm.wasm
```

## Bundled Fonts (SIL Open Font License 1.1)

- `InterVariable.ttf` (Inter Variable, `wght 100..900`)
- `SourceSerif4-Regular.otf` (Adobe Source Serif 4, CFF OpenType)
- `NotoSansMono-Regular.ttf` (Google Noto Sans Mono)
- `NotoSansArabic-Regular.ttf` (Google Noto Sans Arabic)

Visitors can also drag-and-drop or upload any local `.ttf` or `.otf` font directly in the browser (processed 100% client-side).
