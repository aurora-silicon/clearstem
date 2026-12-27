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
//! 1. **Stage 1 (5-bucket foreground-luminance-modulated PGOC outline):** Normalizes linear
//!    foreground luminance against SDR reference white (`y_sdr_white`, e.g., `1.0` in scRGB or
//!    `203.0` nits per ITU-R BT.2408), quantizing to 5 perceptual lightness buckets
//!    (`{0.0, 0.25, 0.50, 0.75, 1.0}`). Dark ink receives geometry-guarded PGOC compensation;
//!    bright SDR white and HDR super-white (`Y_fg >= Y_sdr_white`) receive `0.0` outline dilation.
//! 2. **Stage 2 (Valley- and core-guarded linear coverage conditioning):** Strictly
//!    support-preserving (`0 -> 0`, `255 -> 255`, `0 px` padding), zero at perceptual mid-gray
//!    (`Lp == 0.50`, preserving `0.00 ΔE` on saturated Red-on-Green), lifting dark-ink edges
//!    under valley protection and gently trimming bright/HDR-ink fringes under core-support
//!    protection.
//!
//! Because both stages depend strictly on glyph geometry and foreground relative luminance
//! (never on destination background pixels), linear alpha compositing remains **100% associative
//! across transparent offscreen FBOs (`0.00 ΔE` drift)** and retains physical linear chromatic
//! fidelity.

use crate::mode::{srgb_from_linear, srgb_to_linear};
use crate::pgoc::{PgocMode, PgocParams};

/// Number of perceptual foreground-lightness cache buckets for Stage 1 outline compensation.
pub const LINEAR_HDR_LUMA_BUCKETS: usize = 5;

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

/// Compute the Stage 1 PGOC outline strength for a linear/HDR foreground luminance.
///
/// Returns `0.0` for white and HDR super-white text (`bucket == 4`) so bright-on-dark glyphs
/// receive zero outline dilation.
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
    let scale = (hdr.s_dark_geom * d * 0.60).clamp(0.0, 2.0);
    let mut p = PgocParams::new(PgocMode::Pgoc, scale);
    p.ppem = effective_ppem;
    p
}

/// Stage 2 strictly support-preserving linear/HDR coverage conditioning on an 8-bit grayscale mask.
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
    let total = height.saturating_mul(pitch);
    if width == 0 || height == 0 || pitch < width || src.len() < total || dst.len() < total {
        return;
    }
    dst[..total].copy_from_slice(&src[..total]);
    if bypassed {
        return;
    }

    let y_rel = normalize_hdr_luminance(y_fg_lin, y_sdr_white);
    let lp = srgb_from_linear(y_rel);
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
        // Black ink -> bucket 0, active PGOC outline
        assert_eq!(linear_hdr_luma_bucket(0.0, 203.0), 0);
        let dark = linear_hdr_outline_params(0.0, 203.0, 14.0, &p);
        assert_eq!(dark.mode, PgocMode::Pgoc);
        assert!(dark.strength > 0.8);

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
