// Clearstem WebGPU Compute & Render Pipeline Shaders
//
// Pass 1 (Compute): `rasterize_glyph_a8`
//   Exact analytical signed horizontal trapezoid-area coverage rasterizer (matching FreeType
//   `ftgrays.c` smooth scan-converter and `clearstem-wasm`'s CPU reference pixel-for-pixel).
//
// Pass 2 (Compute): `polish_atlas_a8`
//   Bit-exact WGSL port of Clearstem's frozen Unified Auto sRGB Stage 2 coverage polish
//   (`clearstem_polish_auto_srgb_u8` from `rust/clearstem/src/wgsl.rs`) and Linear/HDR
//   foreground-luminance coverage conditioning (`clearstem_condition_linear_hdr_alpha`).
//   Zero atlas padding, zero neighbor bleed across tile boundaries.
//
// Pass 3a (Render): `vs_quad` / `fs_quad`
//   Hardware-accelerated glyph quad compositor with live Before / After split-screen wipe
//   curtain, optional amplified diff view, and exact sRGB or true linear-light blending.
//
// Pass 3b (Render): `vs_present` / `fs_present`
//   Full-screen swapchain presentation with IEC 61966-2-1 linear-to-sRGB encoding (when in
//   Linear HDR mode), split-screen wipe indicator, and subtle inspected-glyph highlight.

// ============================================================================
// Shared Structs (byte-exact match with rust/clearstem-wasm/src/lib.rs)
// ============================================================================

struct TileMeta {
    atlas_x: u32,
    atlas_y: u32,
    w: u32,
    h: u32,
    seg_start: u32,
    seg_count: u32,
    eff_q8: u32,
    // bit 0: is_clearstem, bit 1: use_linear_hdr_stage2, bits 8..15: coverage_auth
    flags: u32,
};

struct TileBlock {
    tile_idx: u32,
    block_x: u32,
    block_y: u32,
    _pad: u32,
};

struct QuadInstance {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    stock_ax: u32,
    stock_ay: u32,
    cs_ax: u32,
    cs_ay: u32,
    diag_idx: u32,
    codepoint: u32,
    stock_tile_idx: u32,
    cs_tile_idx: u32,
};

struct ComputeUniforms {
    atlas_w: u32,
    atlas_h: u32,
    block_count: u32,
    _pad0: u32,
    fg_lin: vec4<f32>, // rgb = linear foreground, w = y_sdr_white (1.0)
};

struct RenderUniforms {
    canvas_w: f32,
    canvas_h: f32,
    atlas_w: u32,
    atlas_h: u32,
    fg_color: vec4<f32>, // sRGB in sRGB mode, linear RGB in Linear HDR mode
    bg_color: vec4<f32>,
    split_x: f32,        // pixel X of Before/After wipe curtain
    // view_mode: 0 = Split Wipe (Stock left | Clearstem right),
    //            1 = Clearstem only, 2 = Stock only, 3 = Amplified 6x Diff Heatmap
    view_mode: u32,
    is_linear_hdr: u32,
    selected_diag: i32,  // >= 0 highlights inspected glyph
    scroll_y: f32,
    _pad1: f32,
    _pad2: f32,
    _pad3: f32,
};

// ============================================================================
// Clearstem WGSL Core Math (from rust/clearstem/src/wgsl.rs)
// ============================================================================

fn clearstem_srgb_from_linear_1(y: f32) -> f32 {
    let x = clamp(y, 0.0, 1.0);
    if (x <= 0.0031308) {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

fn clearstem_polish_auto_srgb_u8(
    c_u: u32,
    l_u: u32,
    r_u: u32,
    t_u: u32,
    b_u: u32,
    eff_q8_u: u32,
) -> u32 {
    let c = i32(c_u);
    let eff_q8 = i32(eff_q8_u);
    if (c == 0 || c == 255 || eff_q8 <= 0) {
        return c_u;
    }
    let l = i32(l_u);
    let r = i32(r_u);
    let t = i32(t_u);
    let b = i32(b_u);

    let m4 = max(max(l, r), max(t, b));
    if (m4 <= 140) {
        return c_u;
    }
    let gc = select(((m4 - 140) * 256) / 90, 256, m4 >= 230);

    let v = max(min(l, r) - c, min(t, b) - c);
    var gv: i32 = 256;
    if (v > 0) {
        gv = 256 - ((v * 230272) >> 16u);
        if (gv <= 0) {
            return c_u;
        }
    }

    let conc = (c * (255 - c) + 127) / 255;
    let boost = (eff_q8 * ((gv * gc) >> 8u) * conc + 32768) >> 16u;
    return u32(min(c + boost, 255));
}

fn clearstem_condition_linear_hdr_alpha(
    alpha: f32,
    neighbor_lrtb: vec4<f32>,
    fg_lin: vec3<f32>,
    y_sdr_white: f32,
) -> f32 {
    if (alpha <= 0.0 || alpha >= 1.0) {
        return alpha;
    }
    let y_fg = 0.2126 * fg_lin.r + 0.7152 * fg_lin.g + 0.0722 * fg_lin.b;
    let y_rel = clamp(y_fg / max(y_sdr_white, 1e-6), 0.0, 1.0);
    let lp = clearstem_srgb_from_linear_1(y_rel);
    let t_dark = select(0.0, 1.0 - 2.0 * lp, lp < 0.5);
    let t_light = select(0.0, 2.0 * lp - 1.0, lp > 0.5);
    if (t_dark < 1e-4 && t_light < 1e-4) {
        return alpha;
    }
    let vdepth = max(
        0.0,
        max(
            min(neighbor_lrtb.x, neighbor_lrtb.y) - alpha,
            min(neighbor_lrtb.z, neighbor_lrtb.w) - alpha,
        ),
    );
    let gv = max(0.0, 1.0 - 3.5 * vdepth);
    let nmax = max(max(neighbor_lrtb.x, neighbor_lrtb.y), max(neighbor_lrtb.z, neighbor_lrtb.w));
    let gc = clamp((nmax - 0.55) / 0.35, 0.0, 1.0);
    if (t_dark > 0.0) {
        let gpow = 1.0 + t_dark * (0.56 - 1.0);
        let lift = (pow(alpha, gpow) - alpha) * gv * (0.65 + 0.35 * gc);
        let conc = 0.50 * t_dark * gv * gc * alpha * (1.0 - alpha);
        return clamp(alpha + lift + conc, 1.0 / 255.0, 1.0);
    }
    let gpow = 1.0 + t_light * (1.55 - 1.0);
    let trim = (alpha - pow(alpha, gpow)) * (0.35 + 0.65 * gc);
    let conc = 0.48 * t_light * gc * alpha * (1.0 - alpha);
    return clamp(alpha - trim - conc, 1.0 / 255.0, 1.0);
}

// ============================================================================
// Compute Pass 1: Exact Analytical Signed Trapezoid-Area Glyph Rasterizer
// ============================================================================

@group(0) @binding(0) var<uniform> comp_u: ComputeUniforms;
@group(0) @binding(1) var<storage, read> tiles: array<TileMeta>;
@group(0) @binding(2) var<storage, read> blocks: array<TileBlock>;
@group(0) @binding(3) var<storage, read> segments: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> atlas_raw: array<u32>;

@compute @workgroup_size(8, 8, 1)
fn rasterize_glyph_a8(
    @builtin(workgroup_id) wg_id: vec3<u32>,
    @builtin(local_invocation_id) local_id: vec3<u32>,
) {
    let b_idx = wg_id.x;
    if (b_idx >= comp_u.block_count) {
        return;
    }
    let blk = blocks[b_idx];
    let tile = tiles[blk.tile_idx];
    let lx = blk.block_x + local_id.x;
    let ly = blk.block_y + local_id.y;
    if (lx >= tile.w || ly >= tile.h) {
        return;
    }

    let px = f32(lx);
    let py = f32(ly);
    let py1 = py + 1.0;

    var area: f32 = 0.0;
    let seg_end = tile.seg_start + tile.seg_count;
    for (var i: u32 = tile.seg_start; i < seg_end; i = i + 1u) {
        let s = segments[i];
        var xa: f32;
        var ya: f32;
        var xb: f32;
        var yb: f32;
        var dir: f32;
        if (s.w > s.y) {
            xa = s.x; ya = s.y; xb = s.z; yb = s.w; dir = 1.0;
        } else if (s.y > s.w) {
            xa = s.z; ya = s.w; xb = s.x; yb = s.y; dir = -1.0;
        } else {
            continue;
        }

        if (yb <= py || ya >= py1) {
            continue;
        }
        let dy_full = yb - ya;
        if (dy_full <= 1e-7) {
            continue;
        }
        let cy0 = max(ya, py);
        let cy1 = min(yb, py1);
        let h = cy1 - cy0;
        if (h <= 1e-7) {
            continue;
        }
        let inv_dy = 1.0 / dy_full;
        let dx_full = xb - xa;
        let rx0 = (xa + dx_full * ((cy0 - ya) * inv_dy)) - px;
        let rx1 = (xa + dx_full * ((cy1 - ya) * inv_dy)) - px;

        var contrib: f32 = 0.0;
        if (rx0 <= 0.0 && rx1 <= 0.0) {
            contrib = h;
        } else if (rx0 >= 1.0 && rx1 >= 1.0) {
            contrib = 0.0;
        } else {
            let x_lo = min(rx0, rx1);
            let x_hi = max(rx0, rx1);
            let span = x_hi - x_lo;
            if (span <= 1e-6) {
                let xm = 0.5 * (rx0 + rx1);
                contrib = h * clamp(1.0 - xm, 0.0, 1.0);
            } else {
                let inv_span = 1.0 / span;
                var h_left: f32 = 0.0;
                if (x_lo < 0.0) {
                    h_left = h * (min(x_hi, 0.0) - x_lo) * inv_span;
                }
                let a = clamp(x_lo, 0.0, 1.0);
                let b = clamp(x_hi, 0.0, 1.0);
                let h_mid = h * (b - a) * inv_span;
                contrib = h_left + h_mid * (1.0 - 0.5 * (a + b));
            }
        }
        area = area + dir * contrib;
    }

    let cov = clamp(abs(area), 0.0, 1.0);
    let q = u32(floor(cov * 255.0 + 0.5));
    let out_idx = (tile.atlas_y + ly) * comp_u.atlas_w + (tile.atlas_x + lx);
    atlas_raw[out_idx] = q;
}

// ============================================================================
// Compute Pass 2: Clearstem Stage 2 Coverage Polish (Auto sRGB & Linear HDR)
// ============================================================================

@group(0) @binding(0) var<uniform> polish_u: ComputeUniforms;
@group(0) @binding(1) var<storage, read> polish_tiles: array<TileMeta>;
@group(0) @binding(2) var<storage, read> polish_blocks: array<TileBlock>;
@group(0) @binding(3) var<storage, read> polish_raw: array<u32>;
@group(0) @binding(4) var<storage, read_write> atlas_polished: array<u32>;

@compute @workgroup_size(8, 8, 1)
fn polish_atlas_a8(
    @builtin(workgroup_id) wg_id: vec3<u32>,
    @builtin(local_invocation_id) local_id: vec3<u32>,
) {
    let b_idx = wg_id.x;
    if (b_idx >= polish_u.block_count) {
        return;
    }
    let blk = polish_blocks[b_idx];
    let tile = polish_tiles[blk.tile_idx];
    let lx = blk.block_x + local_id.x;
    let ly = blk.block_y + local_id.y;
    if (lx >= tile.w || ly >= tile.h) {
        return;
    }

    let aw = polish_u.atlas_w;
    let ax = tile.atlas_x + lx;
    let ay = tile.atlas_y + ly;
    let idx = ay * aw + ax;
    let c = polish_raw[idx];

    let use_auto_srgb = tile.eff_q8 > 0u;
    let use_linear_hdr = (tile.flags & 2u) != 0u;

    var out_v: u32 = c;
    if ((use_auto_srgb || use_linear_hdr) && c > 0u && c < 255u) {
        let l = select(0u, polish_raw[idx - 1u], lx > 0u);
        let r = select(0u, polish_raw[idx + 1u], lx + 1u < tile.w);
        let t = select(0u, polish_raw[idx - aw], ly > 0u);
        let b = select(0u, polish_raw[idx + aw], ly + 1u < tile.h);

        if (use_auto_srgb) {
            out_v = clearstem_polish_auto_srgb_u8(c, l, r, t, b, tile.eff_q8);
        } else {
            let a_in = f32(c) / 255.0;
            let n4 = vec4<f32>(f32(l), f32(r), f32(t), f32(b)) / 255.0;
            let a_out = clearstem_condition_linear_hdr_alpha(
                a_in,
                n4,
                polish_u.fg_lin.rgb,
                polish_u.fg_lin.w,
            );
            out_v = u32(floor(clamp(a_out, 0.0, 1.0) * 255.0 + 0.5));
        }
    }

    atlas_polished[idx] = out_v;
}

// ============================================================================
// Render Pass 3a: Glyph Quad Compositor (into rgba16float surface)
// ============================================================================

@group(0) @binding(0) var<uniform> ren_u: RenderUniforms;
@group(0) @binding(1) var<storage, read> quads: array<QuadInstance>;
@group(0) @binding(2) var<storage, read> ren_atlas: array<u32>;

struct VsQuadOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local_px: vec2<f32>,
    @location(1) screen_px: vec2<f32>,
    @location(2) @interpolate(flat) stock_origin: vec2<u32>,
    @location(3) @interpolate(flat) cs_origin: vec2<u32>,
    @location(4) @interpolate(flat) tile_size: vec2<u32>,
    @location(5) @interpolate(flat) diag_idx: u32,
};

@vertex
fn vs_quad(
    @builtin(vertex_index) v_idx: u32,
    @builtin(instance_index) inst_idx: u32,
) -> VsQuadOut {
    let q = quads[inst_idx];
    // Two triangles covering [0, 1] x [0, 1]
    var uv = vec2<f32>(0.0, 0.0);
    switch (v_idx) {
        case 0u: { uv = vec2<f32>(0.0, 0.0); }
        case 1u: { uv = vec2<f32>(1.0, 0.0); }
        case 2u: { uv = vec2<f32>(0.0, 1.0); }
        case 3u: { uv = vec2<f32>(1.0, 0.0); }
        case 4u: { uv = vec2<f32>(1.0, 1.0); }
        default: { uv = vec2<f32>(0.0, 1.0); }
    }

    let local_px = uv * vec2<f32>(q.w, q.h);
    let sx = q.x + local_px.x;
    let sy = (q.y - ren_u.scroll_y) + local_px.y;

    let ndc_x = (sx / ren_u.canvas_w) * 2.0 - 1.0;
    let ndc_y = 1.0 - (sy / ren_u.canvas_h) * 2.0;

    var out: VsQuadOut;
    out.pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.local_px = local_px;
    out.screen_px = vec2<f32>(sx, sy);
    out.stock_origin = vec2<u32>(q.stock_ax, q.stock_ay);
    out.cs_origin = vec2<u32>(q.cs_ax, q.cs_ay);
    out.tile_size = vec2<u32>(u32(q.w), u32(q.h));
    out.diag_idx = q.diag_idx;
    return out;
}

@fragment
fn fs_quad(in: VsQuadOut) -> @location(0) vec4<f32> {
    let lx = min(u32(floor(max(in.local_px.x, 0.0))), in.tile_size.x - 1u);
    let ly = min(u32(floor(max(in.local_px.y, 0.0))), in.tile_size.y - 1u);

    let aw = ren_u.atlas_w;
    let s_cov = f32(ren_atlas[(in.stock_origin.y + ly) * aw + (in.stock_origin.x + lx)]) / 255.0;
    let c_cov = f32(ren_atlas[(in.cs_origin.y + ly) * aw + (in.cs_origin.x + lx)]) / 255.0;

    if (ren_u.view_mode == 3u) {
        // Amplified 6x signed diff heatmap: Cyan = Clearstem added coverage, Coral = trimmed
        let d = c_cov - s_cov;
        let mag = clamp(abs(d) * 6.0, 0.0, 1.0);
        if (mag < 0.005 && s_cov < 0.005) {
            discard;
        }
        let ghost = mix(ren_u.bg_color.rgb, ren_u.fg_color.rgb, s_cov * 0.28);
        let heat_col = select(vec3<f32>(1.0, 0.32, 0.25), vec3<f32>(0.15, 0.78, 1.0), d >= 0.0);
        let col = mix(ghost, heat_col, mag);
        let a = max(mag, s_cov * 0.28);
        return vec4<f32>(col, a);
    }

    var alpha: f32 = c_cov;
    if (ren_u.view_mode == 2u) {
        alpha = s_cov;
    } else if (ren_u.view_mode == 0u) {
        // Split-screen wipe curtain: Left = Stock, Right = Clearstem
        alpha = select(c_cov, s_cov, in.screen_px.x < ren_u.split_x);
    }

    if (alpha <= 0.0) {
        discard;
    }
    return vec4<f32>(ren_u.fg_color.rgb, alpha);
}

// ============================================================================
// Render Pass 3b: Swapchain Present (Linear->sRGB encoding + Wipe Line)
// ============================================================================

@group(0) @binding(0) var<uniform> pres_u: RenderUniforms;
@group(0) @binding(1) var offscreen_tex: texture_2d<f32>;

struct VsPresentOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_present(@builtin(vertex_index) v_idx: u32) -> VsPresentOut {
    var pos = vec2<f32>(-1.0, -1.0);
    var uv = vec2<f32>(0.0, 1.0);
    switch (v_idx) {
        case 0u: { pos = vec2<f32>(-1.0, -1.0); uv = vec2<f32>(0.0, 1.0); }
        case 1u: { pos = vec2<f32>( 3.0, -1.0); uv = vec2<f32>(2.0, 1.0); }
        default: { pos = vec2<f32>(-1.0,  3.0); uv = vec2<f32>(0.0, -1.0); }
    }
    var out: VsPresentOut;
    out.pos = vec4<f32>(pos, 0.0, 1.0);
    out.uv = uv;
    return out;
}

@fragment
fn fs_present(in: VsPresentOut) -> @location(0) vec4<f32> {
    let dims = textureDimensions(offscreen_tex);
    let px = clamp(vec2<i32>(floor(in.pos.xy)), vec2<i32>(0, 0), vec2<i32>(dims) - vec2<i32>(1, 1));
    var col = textureLoad(offscreen_tex, px, 0).rgb;

    if (pres_u.is_linear_hdr != 0u) {
        col = vec3<f32>(
            clearstem_srgb_from_linear_1(col.r),
            clearstem_srgb_from_linear_1(col.g),
            clearstem_srgb_from_linear_1(col.b),
        );
    }

    // Adaptive 1px achromatic hairline wipe divider (crisp on both light and dark specimen backgrounds)
    if (pres_u.view_mode == 0u) {
        let dist = abs(in.pos.x - pres_u.split_x);
        if (dist < 0.75) {
            let bg_luma = 0.2126 * pres_u.bg_color.r + 0.7152 * pres_u.bg_color.g + 0.0722 * pres_u.bg_color.b;
            let line_col = select(vec3<f32>(0.85, 0.85, 0.85), vec3<f32>(0.15, 0.15, 0.15), bg_luma > 0.45);
            col = mix(col, line_col, 0.55);
        }
    }

    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
