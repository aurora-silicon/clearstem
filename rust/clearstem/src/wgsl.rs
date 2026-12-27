//! Drop-in WGSL shader snippet for `wgpu` / `vello` glyph compositing.
//!
//! Provides both:
//! - `clearstem_adjust_coverage(alpha, fg_srgb, mode, p1, p2)` — matches Clearstem v2.1's
//!   GTK4 `gskgpucolorize.glsl` and Cairo `CoverageLut` (modes: `0=stock`, `1=linear SkMaskGamma`,
//!   `2=perceptual OLED`).
//! - `clearstem_blend_true_linear(fg_srgb, bg_srgb, alpha)` — exact per-channel IEC 61966-2-1
//!   linear-light blending for renderers with destination pixel access.

/// Ready-to-include WGSL functions implementing Clearstem coverage compensation and true linear blending.
pub const WGSL_SNIPPET: &str = r#"
fn clearstem_srgb_to_linear_1(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    if (x <= 0.04045) {
        return x / 12.92;
    }
    return pow((x + 0.055) / 1.055, 2.4);
}

fn clearstem_srgb_from_linear_1(y: f32) -> f32 {
    let x = clamp(y, 0.0, 1.0);
    if (x <= 0.0031308) {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

fn clearstem_to_linear(gamma: f32, c: f32) -> f32 {
    if (gamma <= 0.0) {
        return clearstem_srgb_to_linear_1(c);
    }
    return pow(clamp(c, 0.0, 1.0), gamma);
}

fn clearstem_from_linear(gamma: f32, y: f32) -> f32 {
    if (gamma <= 0.0) {
        return clearstem_srgb_from_linear_1(y);
    }
    return pow(clamp(y, 0.0, 1.0), 1.0 / gamma);
}

fn clearstem_rec709_srgb_luma(fg_srgb: vec3<f32>) -> f32 {
    let y_lin = 0.2126 * clearstem_srgb_to_linear_1(fg_srgb.r)
              + 0.7152 * clearstem_srgb_to_linear_1(fg_srgb.g)
              + 0.0722 * clearstem_srgb_to_linear_1(fg_srgb.b);
    return clearstem_srgb_from_linear_1(y_lin);
}

// mode: 0 = stock, 1 = linear SkMaskGamma (p1=gamma or 0 for sRGB, p2=contrast),
//       2 = perceptual (p1=dark_gamma e.g. 1.45, p2=light_gamma e.g. 0.90)
fn clearstem_adjust_coverage(alpha: f32, fg_srgb: vec3<f32>, mode: u32, p1: f32, p2: f32) -> f32 {
    if (mode == 0u || alpha <= 0.0 || alpha >= 1.0) {
        return alpha;
    }
    let src = clearstem_rec709_srgb_luma(fg_srgb);
    if (mode == 1u) {
        let dst = 1.0 - src;
        let lin_src = clearstem_to_linear(p1, src);
        let lin_dst = clearstem_to_linear(p1, dst);
        let adj_contrast = p2 * lin_dst;
        let srca = alpha + ((1.0 - alpha) * adj_contrast * alpha);
        if (abs(src - dst) < (1.0 / 256.0)) {
            return clamp(srca, 0.0, 1.0);
        }
        let lin_out = mix(lin_dst, lin_src, srca);
        let srgb_out = clearstem_from_linear(p1, lin_out);
        return clamp((srgb_out - dst) / (src - dst), 0.0, 1.0);
    }
    let g = mix(p1, p2, src);
    return clamp(pow(alpha, 1.0 / g), 0.0, 1.0);
}

// Exact per-channel IEC 61966-2-1 linear-light compositing when real destination pixel is available.
fn clearstem_blend_true_linear(fg_srgb: vec3<f32>, bg_srgb: vec3<f32>, alpha: f32) -> vec3<f32> {
    let fg_lin = vec3<f32>(
        clearstem_srgb_to_linear_1(fg_srgb.r),
        clearstem_srgb_to_linear_1(fg_srgb.g),
        clearstem_srgb_to_linear_1(fg_srgb.b),
    );
    let bg_lin = vec3<f32>(
        clearstem_srgb_to_linear_1(bg_srgb.r),
        clearstem_srgb_to_linear_1(bg_srgb.g),
        clearstem_srgb_to_linear_1(bg_srgb.b),
    );
    let out_lin = mix(bg_lin, fg_lin, clamp(alpha, 0.0, 1.0));
    return vec3<f32>(
        clearstem_srgb_from_linear_1(out_lin.r),
        clearstem_srgb_from_linear_1(out_lin.g),
        clearstem_srgb_from_linear_1(out_lin.b),
    );
}

// HDR / Linear-light foreground-luminance-only coverage conditioning (0 px padding, 0.00 dE FBO drift).
// fg_lin is linear RGB in scRGB or nit units; y_sdr_white is SDR paper white (1.0 scRGB or 203.0 nits).
// neighbor_lrtb = vec4(left, right, top, bottom) sampled from the glyph A8 mask.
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
    let vdepth = max(0.0, max(min(neighbor_lrtb.x, neighbor_lrtb.y) - alpha,
                              min(neighbor_lrtb.z, neighbor_lrtb.w) - alpha));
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
"#;
