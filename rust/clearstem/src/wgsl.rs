//! Drop-in WGSL shader snippet for `wgpu` / `vello` / WebGPU glyph compositing.
//!
//! Provides:
//! - `clearstem_polish_auto_srgb_u8(c, l, r, t, b, eff_q8)` and
//!   `clearstem_polish_auto_srgb_alpha(alpha, neighbor_lrtb, beta_strength, coverage_auth)` —
//!   bit-exact WGSL port of Clearstem's frozen Unified Auto sRGB Stage 2 coverage polish
//!   (`pgoc::polish_grayscale_bitmap` / FreeType `ft_optcomp_polish_bitmap`).
//! - `clearstem_condition_linear_hdr_alpha(alpha, neighbor_lrtb, fg_lin, y_sdr_white)` —
//!   foreground-luminance-conditioned coverage for true linear-light / HDR compositing.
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

// Frozen Unified Auto sRGB Stage 2 Coverage Polish (bit-exact with pgoc::polish_grayscale_bitmap
// and FreeType ft_optcomp_polish_bitmap).
//
// - 0 px atlas padding & 0 neighbor bleed: c == 0 or c == 255 are returned unmodified.
// - Core-support ridge guard: max(l, r, t, b) <= 140 (~0.55) returns unmodified.
// - Valley guard: suppresses boost inside 1-px counters and open apertures.
fn clearstem_auto_eff_q8(beta_strength: f32, coverage_auth: u32) -> u32 {
    let bs = clamp(beta_strength, 0.0, 1.0);
    return u32(floor(bs * f32(coverage_auth) * (256.0 / 255.0) + 0.5));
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

// Convenience wrapper taking normalized [0, 1] alpha and 4-neighbor vec4(left, right, top, bottom).
fn clearstem_polish_auto_srgb_alpha(
    alpha: f32,
    neighbor_lrtb: vec4<f32>,
    beta_strength: f32,
    coverage_auth: u32,
) -> f32 {
    let eff_q8 = clearstem_auto_eff_q8(beta_strength, coverage_auth);
    if (eff_q8 == 0u) {
        return alpha;
    }
    let c = u32(floor(clamp(alpha, 0.0, 1.0) * 255.0 + 0.5));
    let l = u32(floor(clamp(neighbor_lrtb.x, 0.0, 1.0) * 255.0 + 0.5));
    let r = u32(floor(clamp(neighbor_lrtb.y, 0.0, 1.0) * 255.0 + 0.5));
    let t = u32(floor(clamp(neighbor_lrtb.z, 0.0, 1.0) * 255.0 + 0.5));
    let b = u32(floor(clamp(neighbor_lrtb.w, 0.0, 1.0) * 255.0 + 0.5));
    return f32(clearstem_polish_auto_srgb_u8(c, l, r, t, b, eff_q8)) / 255.0;
}
"#;

#[cfg(test)]
mod tests {
    use super::WGSL_SNIPPET;
    use crate::pgoc::{PgocParams, PgocScratch, polish_grayscale_bitmap};

    /// Exact Rust mirror of `clearstem_polish_auto_srgb_u8` in `WGSL_SNIPPET`.
    fn wgsl_auto_eff_q8(beta_strength: f32, coverage_auth: u32) -> u32 {
        let bs = beta_strength.clamp(0.0, 1.0);
        ((bs * coverage_auth as f32 * (256.0_f32 / 255.0_f32) + 0.5_f32).floor()) as u32
    }

    fn wgsl_polish_auto_srgb_u8(
        c_u: u32,
        l_u: u32,
        r_u: u32,
        t_u: u32,
        b_u: u32,
        eff_q8_u: u32,
    ) -> u32 {
        let c = c_u as i32;
        let eff_q8 = eff_q8_u as i32;
        if c == 0 || c == 255 || eff_q8 <= 0 {
            return c_u;
        }
        let l = l_u as i32;
        let r = r_u as i32;
        let t = t_u as i32;
        let b = b_u as i32;

        let m4 = l.max(r).max(t).max(b);
        if m4 <= 140 {
            return c_u;
        }
        let gc = if m4 >= 230 { 256 } else { ((m4 - 140) * 256) / 90 };

        let v = (l.min(r) - c).max(t.min(b) - c);
        let gv = if v > 0 {
            let g = 256 - ((v * 230_272) >> 16);
            if g <= 0 {
                return c_u;
            }
            g
        } else {
            256
        };

        let conc = (c * (255 - c) + 127) / 255;
        let boost = (eff_q8 * ((gv * gc) >> 8) * conc + 32_768) >> 16;
        (c + boost).min(255) as u32
    }

    #[test]
    fn wgsl_snippet_exports_all_expected_functions() {
        for sym in [
            "fn clearstem_adjust_coverage(",
            "fn clearstem_blend_true_linear(",
            "fn clearstem_condition_linear_hdr_alpha(",
            "fn clearstem_auto_eff_q8(",
            "fn clearstem_polish_auto_srgb_u8(",
            "fn clearstem_polish_auto_srgb_alpha(",
        ] {
            assert!(
                WGSL_SNIPPET.contains(sym),
                "WGSL_SNIPPET missing expected symbol {sym}"
            );
        }
    }

    #[test]
    fn wgsl_auto_srgb_polish_matches_cpu_bit_exact() {
        // Synthetic 10x10 glyph bitmap containing:
        // - solid stem edge (m4 == 255 -> boost expected)
        // - 1-px valley between two solid stems (valley guard -> suppressed)
        // - hairline stroke with max neighbor <= 140 (ridge guard -> untouched)
        // - zero padding border (c == 0 -> never bleeds)
        let w = 10usize;
        let h = 10usize;
        #[rustfmt::skip]
        let src: [u8; 100] = [
              0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
              0,  90, 255, 110, 255,  80,   0,  60, 120,  60,
              0, 140, 255,  40, 255, 160,   0,  80, 140,  80,
              0, 200, 255, 180, 255, 220,   0, 100, 139, 100,
              0,  64, 230,  95, 240,  64,   0,  30,  90,  30,
              0, 128, 190, 128, 190, 128,   0,   0,   0,   0,
              0,  15, 141, 141, 141,  15,   0, 255, 128,   0,
              0,   0,  70, 255,  70,   0,   0, 128,  64,   0,
              0,   0,  20, 200,  20,   0,   0,   0,   0,   0,
              0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
        ];

        let params = PgocParams::auto();
        let mut scratch = PgocScratch::default();

        for auth in [0u8, 1, 64, 128, 200, 255] {
            let mut cpu = src;
            polish_grayscale_bitmap(&mut cpu, w, h, w, &params, auth, &mut scratch);

            let eff_q8 = wgsl_auto_eff_q8(
                (params.coverage_beta * params.strength) as f32,
                u32::from(auth),
            );
            let mut gpu = [0u8; 100];
            for y in 0..h {
                for x in 0..w {
                    let c = u32::from(src[y * w + x]);
                    let l = if x > 0 { u32::from(src[y * w + x - 1]) } else { 0 };
                    let r = if x + 1 < w { u32::from(src[y * w + x + 1]) } else { 0 };
                    let t = if y > 0 { u32::from(src[(y - 1) * w + x]) } else { 0 };
                    let b = if y + 1 < h { u32::from(src[(y + 1) * w + x]) } else { 0 };
                    gpu[y * w + x] = wgsl_polish_auto_srgb_u8(c, l, r, t, b, eff_q8) as u8;
                }
            }

            assert_eq!(
                cpu, gpu,
                "WGSL polish diverged from CPU polish_grayscale_bitmap for auth={auth}"
            );

            // Verify zero-bleed invariant on zero pixels and hairline guard on columns 7..=9 rows 1..=4
            for i in 0..src.len() {
                if src[i] == 0 || src[i] == 255 {
                    assert_eq!(gpu[i], src[i], "boundary pixel altered at index {i}");
                }
            }
            for y in 1..=4 {
                for x in 7..=9 {
                    assert_eq!(
                        gpu[y * w + x],
                        src[y * w + x],
                        "hairline pixel altered at ({x},{y})"
                    );
                }
            }
        }
    }
}
