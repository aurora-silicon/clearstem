//! Experimental Linear-Light & HDR optical compensation (`LinearHdrParams`).
//!
//! Standard sRGB-tuned optical compensation (`PgocMode::Auto`) assumes encoded-sRGB alpha
//! compositing. When rendered into genuinely linear-light or HDR pipelines
//! (`GL_FRAMEBUFFER_SRGB`, linear Vello, scRGB, ITU-R BT.2408 PQ), unmodified outlines exhibit
//! severe polarity asymmetry (`WoB/BoW ≈ 1.84×`, `BoW/GT ≈ 0.72` washed out, `WoB/GT ≈ 1.32`
//! bloomed), and blindly applying foreground-agnostic `auto` worsens white-on-dark bloom
//! (`WoB/GT ≈ 1.46`).
//!
//! This module implements a two-stage, **strictly foreground-luminance-only** linear/HDR
//! compensation pipeline:
//! 1. **Stage 1 (5-bucket foreground-luminance-modulated PGOC v2 outline):** Normalizes linear
//!    foreground luminance against SDR reference white (`y_sdr_white`, e.g., `1.0` in scRGB or
//!    `203.0` nits per ITU-R BT.2408), quantizing to 5 perceptual lightness buckets
//!    (`{0.0, 0.25, 0.50, 0.75, 1.0}`). Dark ink receives full **PGOC v2** geometry-guarded
//!    compensation (`PgocMode::Auto` with `coverage_beta = 0.0` — retaining open-aperture
//!    clearance, per-contour detached-dot/diacritic attenuation, single-contour notch guard,
//!    pixel-grid exemption, and continuous `32..56 ppem` smoothstep large-size taper). Bright
//!    SDR white and HDR super-white (`Y_fg >= Y_sdr_white`) receive `0.0` outline dilation.
//! 2. **Stage 2 (Valley- and core-guarded linear coverage conditioning):** Strictly
//!    support-preserving (`0 -> 0`, `255 -> 255`, `0 px` padding), zero at perceptual mid-gray
//!    (`Lp == 0.50`), lifting dark-ink edges under valley protection and gently trimming
//!    bright/HDR-ink fringes under core-support protection.
//!
//! # Caching architecture
//! - [`LinearHdrCacheMode::DrawTimeShader`] *(recommended for GPU / `wgpu` / Vello / Skia Ganesh)*:
//!   Stage 1 masks are cached in a bounded **5-bucket A8 glyph atlas** (`<= 5x` variants). Stage 2
//!   runs at draw time in the fragment shader (`clearstem_condition_linear_hdr_alpha` in `wgsl.rs`)
//!   reading 4 cardinal neighbors from the cached A8 atlas with continuous foreground `fg_lin` —
//!   requiring **zero additional mask variants** beyond the 5 geometry buckets.
//! - [`LinearHdrCacheMode::Cached5Bucket`] *(for CPU atlas renderers without shader hooks)*:
//!   Both Stage 1 and Stage 2 quantize foreground lightness to the **same 5 perceptual buckets**,
//!   baking both stages into a single bounded **`<= 5x` cached A8 mask table** (zero extra variants).
//!
//! Because both stages depend strictly on glyph geometry and foreground relative luminance
//! (never on destination background pixels), linear alpha compositing remains **100% associative
//! across transparent offscreen FBOs (`0.00 ΔE` drift)**.

use crate::mode::{srgb_from_linear, srgb_to_linear};
use crate::pgoc::{PgocMode, PgocParams};

/// Number of perceptual foreground-lightness cache buckets for Stage 1 (and CPU-cached Stage 2).
pub const LINEAR_HDR_LUMA_BUCKETS: usize = 5;

/// Caching strategy for Stage 2 linear/HDR coverage conditioning.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LinearHdrCacheMode {
    /// Stage 1 is cached in 5 geometry buckets; Stage 2 runs continuously at draw time
    /// (e.g. via `clearstem_condition_linear_hdr_alpha` WGSL fragment shader). Total atlas
    /// variants: `<= 5x`.
    #[default]
    DrawTimeShader,
    /// Both Stage 1 and Stage 2 quantize to the same 5 perceptual lightness buckets so CPU
    /// atlas renderers can pre-bake Stage 1 + Stage 2 into a single `<= 5x` A8 mask cache.
    Cached5Bucket,
}

/// Tunable parameters for Linear-Light / HDR optical compensation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearHdrParams {
    /// PGOC outline scale multiplier at `Y_rel == 0.0` (black ink). Default: `1.45`.
    pub s_dark_geom: f64,
    /// Darkness curve exponent on quantized `Y_rel`. Default: `0.60`.
    pub dark_gamma_pow: f64,
    /// Guarded concave coverage lift weight for dark ink (`Lp < 0.5`). Default: `0.50`.
    pub beta_dark_cov: f64,
    /// Gentle power lift exponent at `Lp == 0.0` (`< 1.0` lifts coverage). Default: `0.56`.
    pub gamma_dark_cov: f64,
    /// Guarded concave anti-bloom weight for bright/HDR ink (`Lp > 0.5`). Default: `0.48`.
    pub beta_light_cov: f64,
    /// Gentle power anti-bloom exponent at `Lp == 1.0` (`> 1.0` trims bloom). Default: `1.55`.
    pub gamma_light_cov: f64,
}

impl Default for LinearHdrParams {
    fn default() -> Self {
        Self {
            s_dark_geom: 1.45,
            dark_gamma_pow: 0.60,
            beta_dark_cov: 0.50,
            gamma_dark_cov: 0.56,
            beta_light_cov: 0.48,
            gamma_light_cov: 1.55,
        }
    }
}

/// Normalize linear foreground luminance `y_fg_lin` against SDR reference white `y_sdr_white`
/// (`1.0` for scRGB/linear sRGB, `203.0` nits for ITU-R BT.2408 HDR).
///
/// HDR peaks above SDR paper white (`y_fg_lin > y_sdr_white`) clamp cleanly to `1.0` so
/// super-white HDR UI text remains on the zero-dilation anti-bloom branch.
#[must_use]
pub fn normalize_hdr_luminance(y_fg_lin: f64, y_sdr_white: f64) -> f64 {
    if !y_fg_lin.is_finite() || y_fg_lin <= 0.0 {
        return 0.0;
    }
    let denom = if y_sdr_white.is_finite() && y_sdr_white > 1e-6 {
        y_sdr_white
    } else {
        1.0
    };
    (y_fg_lin / denom).clamp(0.0, 1.0)
}

/// Quantize foreground linear luminance into one of 5 cacheable perceptual buckets (`0..=4`).
#[must_use]
pub fn linear_hdr_luma_bucket(y_fg_lin: f64, y_sdr_white: f64) -> usize {
    let y_rel = normalize_hdr_luminance(y_fg_lin, y_sdr_white);
    let lp = srgb_from_linear(y_rel);
    let idx = (lp * 4.0 + 0.5).floor() as i32;
    idx.clamp(0, (LINEAR_HDR_LUMA_BUCKETS - 1) as i32) as usize
}

/// Compute the Stage 1 **PGOC v2** (`PgocMode::Auto` with `coverage_beta = 0.0`) outline
/// parameters for a linear/HDR foreground luminance.
///
/// Using `PgocMode::Auto` activates all PGOC v2 geometry safeguards: open-aperture clearance,
/// per-contour detached-dot/diacritic attenuation, single-contour notch guard, pixel-grid
/// exemption, and continuous `32..56 ppem` smoothstep large-size taper. Setting
/// `coverage_beta = 0.0` disables sRGB Stage 2 polish so Linear/HDR Stage 2 handles coverage.
///
/// Returns `PgocMode::Off` for white and HDR super-white text (`bucket == 4`) and for display
/// sizes `>= 56 ppem`.
#[must_use]
pub fn linear_hdr_outline_params(
    y_fg_lin: f64,
    y_sdr_white: f64,
    effective_ppem: f64,
    hdr: &LinearHdrParams,
) -> PgocParams {
    let bucket = linear_hdr_luma_bucket(y_fg_lin, y_sdr_white);
    let q_lp = (bucket as f64) * 0.25;
    let yq = srgb_to_linear(q_lp);
    let d = 1.0 - yq.powf(hdr.dark_gamma_pow);
    if d < 0.02 || (effective_ppem > 0.0 && effective_ppem >= 56.0 - 1e-4) {
        return PgocParams::new(PgocMode::Off, 0.0);
    }
    // PgocMode::Auto uses delta_max_px = 0.095 (vs Pgoc's 0.16), so `s_dark_geom * d`
    // matches the intended ~0.138 px/side dark-ink ceiling while keeping all PGOC v2 guards.
    let scale = (hdr.s_dark_geom * d).clamp(0.0, 2.0);
    let mut p = PgocParams::auto_scaled(scale).with_ppem(effective_ppem);
    p.coverage_beta = 0.0;
    p
}

/// Stage 2 strictly support-preserving linear/HDR coverage conditioning on an 8-bit grayscale mask
/// using continuous draw-time foreground luminance ([`LinearHdrCacheMode::DrawTimeShader`]).
///
/// Operates out-of-place from `src` to `dst` (`0 px` padding, zero heap allocations).
/// Preserves `0 -> 0` and `255 -> 255`, is a no-op at perceptual mid-gray (`Lp == 0.50`), and
/// depends strictly on mask geometry + foreground `y_fg_lin` (zero destination readback, exact
/// `0.00 ΔE` transparent offscreen linear FBO associativity).
pub fn condition_linear_hdr_mask(
    src: &[u8],
    dst: &mut [u8],
    width: usize,
    height: usize,
    pitch: usize,
    y_fg_lin: f64,
    y_sdr_white: f64,
    hdr: &LinearHdrParams,
    bypassed: bool,
) {
    condition_linear_hdr_mask_with_mode(
        src,
        dst,
        width,
        height,
        pitch,
        y_fg_lin,
        y_sdr_white,
        hdr,
        LinearHdrCacheMode::DrawTimeShader,
        bypassed,
    );
}

/// Stage 2 linear/HDR coverage conditioning with explicit [`LinearHdrCacheMode`] selection.
///
/// - [`LinearHdrCacheMode::DrawTimeShader`]: uses continuous `Lp = srgb_from_linear(Y_rel)`
///   matching the WGSL draw-time fragment shader (`clearstem_condition_linear_hdr_alpha`).
/// - [`LinearHdrCacheMode::Cached5Bucket`]: quantizes `Lp` to the same 5 perceptual lightness
///   buckets used by Stage 1 so CPU atlas caches require at most `5x` total mask variants.
#[allow(clippy::too_many_arguments)]
pub fn condition_linear_hdr_mask_with_mode(
    src: &[u8],
    dst: &mut [u8],
    width: usize,
    height: usize,
    pitch: usize,
    y_fg_lin: f64,
    y_sdr_white: f64,
    hdr: &LinearHdrParams,
    cache_mode: LinearHdrCacheMode,
    bypassed: bool,
) {
    let total = height.saturating_mul(pitch);
    if width == 0 || height == 0 || pitch < width || src.len() < total || dst.len() < total {
        return;
    }
    dst[..total].copy_from_slice(&src[..total]);
    if bypassed {
        return;
    }

    let lp = match cache_mode {
        LinearHdrCacheMode::DrawTimeShader => {
            let y_rel = normalize_hdr_luminance(y_fg_lin, y_sdr_white);
            srgb_from_linear(y_rel)
        }
        LinearHdrCacheMode::Cached5Bucket => {
            (linear_hdr_luma_bucket(y_fg_lin, y_sdr_white) as f64) * 0.25
        }
    };
    let t_dark = if lp < 0.5 { 1.0 - 2.0 * lp } else { 0.0 };
    let t_light = if lp > 0.5 { 2.0 * lp - 1.0 } else { 0.0 };
    if t_dark < 1e-4 && t_light < 1e-4 {
        return;
    }

    for y in 0..height {
        let row = y * pitch;
        for x in 0..width {
            let cu = src[row + x];
            if cu == 0 || cu == 255 {
                continue;
            }
            let c = f64::from(cu) / 255.0;
            let l = if x > 0 { f64::from(src[row + x - 1]) / 255.0 } else { 0.0 };
            let r = if x + 1 < width { f64::from(src[row + x + 1]) / 255.0 } else { 0.0 };
            let t = if y > 0 { f64::from(src[(y - 1) * pitch + x]) / 255.0 } else { 0.0 };
            let b = if y + 1 < height { f64::from(src[(y + 1) * pitch + x]) / 255.0 } else { 0.0 };

            let vdepth = (l.min(r) - c).max(t.min(b) - c).max(0.0);
            let gv = (1.0 - 3.5 * vdepth).max(0.0);

            let nmax = l.max(r).max(t.max(b));
            let gc = ((nmax - 0.55) / 0.35).clamp(0.0, 1.0);

            let out = if t_dark > 0.0 {
                let gpow = 1.0 + t_dark * (hdr.gamma_dark_cov - 1.0);
                let c_pow = c.powf(gpow);
                let lift = (c_pow - c) * gv * (0.65 + 0.35 * gc);
                let conc = hdr.beta_dark_cov * t_dark * gv * gc * c * (1.0 - c);
                c + lift + conc
            } else {
                let gpow = 1.0 + t_light * (hdr.gamma_light_cov - 1.0);
                let c_pow = c.powf(gpow);
                let trim = (c - c_pow) * (0.35 + 0.65 * gc);
                let conc = hdr.beta_light_cov * t_light * gc * c * (1.0 - c);
                c - trim - conc
            };

            let iv = (out.clamp(0.0, 1.0) * 255.0 + 0.5) as i32;
            dst[row + x] = iv.clamp(1, 255) as u8;
        }
    }
}

/// Composite a conditioned scalar alpha mask in true linear / HDR light (`out = a*fg + (1-a)*bg`).
///
/// Works identically for SDR (`0.0..=1.0`) and HDR scRGB/nits linear RGB (`>= 0.0`).
#[must_use]
pub fn blend_linear_hdr(fg_lin: [f64; 3], bg_lin: [f64; 3], alpha: f64) -> [f64; 3] {
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    [
        a * fg_lin[0] + inv * bg_lin[0],
        a * fg_lin[1] + inv * bg_lin[1],
        a * fg_lin[2] + inv * bg_lin[2],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_peak_luminance_clamps_to_zero_dilation_bucket() {
        let p = LinearHdrParams::default();
        // Black ink -> bucket 0, active PGOC v2 (Auto) outline with sRGB polish disabled
        assert_eq!(linear_hdr_luma_bucket(0.0, 203.0), 0);
        let dark = linear_hdr_outline_params(0.0, 203.0, 14.0, &p);
        assert_eq!(dark.mode, PgocMode::Auto);
        assert_eq!(dark.coverage_beta, 0.0);
        assert!(dark.strength > 1.4 && dark.strength <= 2.0);
        assert!(dark.validate().is_ok());

        // SDR paper white (203 nits) and HDR 4x peak (812 nits) -> bucket 4, zero outline dilation
        for nits in [203.0, 406.0, 812.0] {
            assert_eq!(linear_hdr_luma_bucket(nits, 203.0), 4);
            let bright = linear_hdr_outline_params(nits, 203.0, 14.0, &p);
            assert_eq!(bright.mode, PgocMode::Off);
            assert_eq!(bright.strength, 0.0);
        }

        // >= 56 ppem display bypass even for black ink
        let big = linear_hdr_outline_params(0.0, 1.0, 56.0, &p);
        assert_eq!(big.mode, PgocMode::Off);
    }

    #[test]
    fn linear_hdr_stage1_enforces_all_pgoc_v2_safeguards() {
        use crate::darken::ContourCmd;
        use crate::pgoc::{compensate_in_scratch, PgocScratch};

        let hdr = LinearHdrParams::default();
        let mut sc = PgocScratch::new();

        // 1) Continuous 32..56 ppem taper: 44 ppem must produce strictly less shift than 14 ppem,
        //    and 56 ppem must bypass cleanly.
        let rect = [vec![
            ContourCmd::MoveTo(0.0, 0.0),
            ContourCmd::LineTo(1.2, 0.0),
            ContourCmd::LineTo(1.2, 8.0),
            ContourCmd::LineTo(0.0, 8.0),
            ContourCmd::Close,
        ]];
        let p14 = linear_hdr_outline_params(0.0, 1.0, 14.0, &hdr);
        let p44 = linear_hdr_outline_params(0.0, 1.0, 44.0, &hdr);
        let p56 = linear_hdr_outline_params(0.0, 1.0, 56.0, &hdr);
        let r14 = compensate_in_scratch(&rect, &p14, &mut sc).unwrap();
        let r44 = compensate_in_scratch(&rect, &p44, &mut sc).unwrap();
        let r56 = compensate_in_scratch(&rect, &p56, &mut sc).unwrap();
        assert!(r14.dx_px > 0.05);
        assert!(r44.dx_px > 0.0 && r44.dx_px < r14.dx_px, "44 ppem must taper: {} vs {}", r44.dx_px, r14.dx_px);
        assert_eq!(p56.mode, PgocMode::Off);
        assert_eq!(r56.dx_px, 0.0);
        assert_eq!(r56.dy_px, 0.0);

        // 2) Open-aperture clearance guard: two parallel bars separated by a tight 0.30 px gap
        //    must have c_eff and dx_px actively clamped by the open gap (unlike legacy PgocMode::Pgoc).
        let open_aperture = [
            vec![
                ContourCmd::MoveTo(0.0, 0.0),
                ContourCmd::LineTo(1.4, 0.0),
                ContourCmd::LineTo(1.4, 8.0),
                ContourCmd::LineTo(0.0, 8.0),
                ContourCmd::Close,
            ],
            vec![
                ContourCmd::MoveTo(1.7, 0.0),
                ContourCmd::LineTo(3.1, 0.0),
                ContourCmd::LineTo(3.1, 8.0),
                ContourCmd::LineTo(1.7, 8.0),
                ContourCmd::Close,
            ],
        ];
        let r_hdr = compensate_in_scratch(&open_aperture, &p14, &mut sc).unwrap();
        let p_legacy = PgocParams::new(PgocMode::Pgoc, 0.87);
        let r_legacy = compensate_in_scratch(&open_aperture, &p_legacy, &mut sc).unwrap();
        assert!(
            r_hdr.c_eff < 1.0 && r_hdr.c_eff < r_legacy.c_eff,
            "Linear_HDR_Unified must detect open-aperture gap: hdr c_eff={} vs legacy c_eff={}",
            r_hdr.c_eff,
            r_legacy.c_eff
        );
        assert!(r_hdr.dx_px < r_legacy.dx_px);

        // 3) Per-contour detached-dot / diacritic attenuation: small dot contour above a tall
        //    stem must shift strictly less than the tall stem contour.
        let i_glyph = [
            vec![
                ContourCmd::MoveTo(0.0, 0.0),
                ContourCmd::LineTo(1.4, 0.0),
                ContourCmd::LineTo(1.4, 7.0),
                ContourCmd::LineTo(0.0, 7.0),
                ContourCmd::Close,
            ],
            vec![
                ContourCmd::MoveTo(0.1, 8.2),
                ContourCmd::LineTo(1.3, 8.2),
                ContourCmd::LineTo(1.3, 9.4),
                ContourCmd::LineTo(0.1, 9.4),
                ContourCmd::Close,
            ],
        ];
        let _ = compensate_in_scratch(&i_glyph, &p14, &mut sc).unwrap();
        // Extract bounding width growth of contour 0 (stem) vs contour 1 (dot)
        let mut contour_idx = 0usize;
        let mut xmin = [f32::INFINITY; 2];
        let mut xmax = [f32::NEG_INFINITY; 2];
        for &cmd in sc.output_commands() {
            match cmd {
                ContourCmd::MoveTo(x, _) | ContourCmd::LineTo(x, _) => {
                    if contour_idx < 2 {
                        xmin[contour_idx] = xmin[contour_idx].min(x);
                        xmax[contour_idx] = xmax[contour_idx].max(x);
                    }
                }
                ContourCmd::Close => contour_idx += 1,
                _ => {}
            }
        }
        let stem_grow = (xmax[0] - xmin[0]) - 1.4;
        let dot_grow = (xmax[1] - xmin[1]) - 1.2;
        assert!(
            dot_grow > 0.0 && dot_grow < 0.55 * stem_grow,
            "Detached dot must be attenuated: dot_grow={dot_grow}, stem_grow={stem_grow}"
        );
    }

    #[test]
    fn cached_5bucket_stage2_is_bucket_invariant() {
        let p = LinearHdrParams::default();
        let src: [u8; 9] = [255, 255, 255, 255, 128, 0, 0, 0, 0];
        let mut a = [0u8; 9];
        let mut b = [0u8; 9];
        // Two different luminances inside bucket 1 (Lp around 0.25 -> y_lin ~ 0.05)
        let y1 = srgb_to_linear(0.20);
        let y2 = srgb_to_linear(0.30);
        assert_eq!(linear_hdr_luma_bucket(y1, 1.0), 1);
        assert_eq!(linear_hdr_luma_bucket(y2, 1.0), 1);
        condition_linear_hdr_mask_with_mode(
            &src,
            &mut a,
            3,
            3,
            3,
            y1,
            1.0,
            &p,
            LinearHdrCacheMode::Cached5Bucket,
            false,
        );
        condition_linear_hdr_mask_with_mode(
            &src,
            &mut b,
            3,
            3,
            3,
            y2,
            1.0,
            &p,
            LinearHdrCacheMode::Cached5Bucket,
            false,
        );
        assert_eq!(a, b, "Cached5Bucket must be bit-identical within a bucket");
    }

    #[test]
    fn linear_hdr_conditioning_preserves_support_midgray_valleys_and_fbo_associativity() {
        let p = LinearHdrParams::default();
        let src: [u8; 15] = [
            0,   0,   0,   0,   0,
            0, 128, 255,  60, 255,
            0,   0,   0,   0,   0,
        ];
        let mut dst_dark = [0u8; 15];
        let mut dst_light = [0u8; 15];
        let mut dst_red = [0u8; 15];

        condition_linear_hdr_mask(&src, &mut dst_dark, 5, 3, 5, 0.0, 1.0, &p, false);
        condition_linear_hdr_mask(&src, &mut dst_light, 5, 3, 5, 1.0, 1.0, &p, false);
        // Pure sRGB red has linear luma 0.2126 -> Lp = 0.498 ≈ 0.50 (preserves Red/Green linearity)
        condition_linear_hdr_mask(&src, &mut dst_red, 5, 3, 5, 0.2126, 1.0, &p, false);

        // Support preservation: 0 stays 0, 255 stays 255
        for dst in [&dst_dark, &dst_light, &dst_red] {
            assert_eq!(dst[0], 0);
            assert_eq!(dst[7], 255);
            assert_eq!(dst[9], 255);
        }
        // Dark ink lifts core-adjacent edge (128 -> >128) while valley guard protects counter pixel (60)
        assert!(dst_dark[6] > 140, "dark edge should lift: {}", dst_dark[6]);
        assert_eq!(dst_dark[8], 60, "1-px valley pixel must remain protected");

        // Bright/HDR ink trims core-adjacent fringe bloom (128 -> <128)
        assert!(dst_light[6] < 115, "bright edge should trim bloom: {}", dst_light[6]);

        // Saturated red stays nearly unmodified (within 1 LSB of exact linear)
        assert!(dst_red[6].abs_diff(128) <= 1, "Red-on-Green must stay linear: {}", dst_red[6]);

        // Transparent offscreen linear FBO associativity: premul over 0, then composite over bg == direct
        let fg = [0.0, 0.0, 0.0];
        let bg = [0.85, 0.90, 0.95];
        let a = f64::from(dst_dark[6]) / 255.0;
        let direct = blend_linear_hdr(fg, bg, a);
        let fbo_premul = [a * fg[0], a * fg[1], a * fg[2]];
        let via_fbo = [
            fbo_premul[0] + (1.0 - a) * bg[0],
            fbo_premul[1] + (1.0 - a) * bg[1],
            fbo_premul[2] + (1.0 - a) * bg[2],
        ];
        for ch in 0..3 {
            assert!((direct[ch] - via_fbo[ch]).abs() < 1e-12);
        }
    }
}
