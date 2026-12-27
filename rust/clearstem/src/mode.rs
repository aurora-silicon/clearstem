//! Linear-light coverage approximation, true per-channel linear blending, and perceptual OLED modes.
//!
//! Matches Clearstem v2.1's Cairo and GTK4 GSK mathematics exactly, and additionally provides
//! [`blend_srgb_true_linear`] for Rust renderers (Vello, `tiny-skia`, `wgpu`) that have access
//! to the real destination pixel.

/// Number of foreground luminance buckets in [`CoverageLut`] (4 KiB static table).
pub const LUMA_BUCKETS: usize = 16;

/// Clearstem coverage compositing mode.
///
/// Strictly opt-in: [`Mode::default`] is [`Mode::Stock`] (unmodified sRGB coverage).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Mode {
    /// Unmodified sRGB alpha compositing (`out = src * a + dst * (1 - a)`).
    #[default]
    Stock,
    /// Experimental outline-only compensation. Use [crate::macos::Smoothing].
    Macos,
    /// Skia-style foreground-aware IEC 61966-2-1 linear-light coverage approximation
    /// (`gamma = sRGB`, `contrast = 0.0`). Exact for black-on-white and white-on-black;
    /// cacheable approximation for colored text and arbitrary backgrounds.
    Accurate,
    /// CoreText-inspired linear-light coverage (`gamma = 1.8`, `contrast = 0.25`),
    /// intended to be paired with stem darkening.
    CoreText,
    /// Perceptual OLED / QD-OLED contrast enhancement (`dark = 1.45`, `light = 0.90` anti-bloom),
    /// intended to be paired with stem darkening.
    Oled,
    /// Lighter perceptual curve tuned for 2x integer Retina panels (`dark = 1.35`, `light = 0.92`).
    Retina,
    /// Custom Skia `SkMaskGamma` linear-light curve (`gamma <= 0.0` selects exact IEC sRGB).
    Linear {
        /// Transfer gamma (`0.0` = exact IEC 61966-2-1 sRGB, otherwise `1.0..=3.0`).
        gamma: f64,
        /// Contrast boost (`0.0..=1.0`).
        contrast: f64,
    },
    /// Custom perceptual contrast curve (`alpha^(1 / g(luma))`).
    Perceptual {
        /// Exponent for black-on-white (`0.5..=2.5`, >1 darkens edges).
        dark: f64,
        /// Exponent for white-on-black (`0.5..=2.5`, <1 reduces OLED bloom).
        light: f64,
    },
}

impl Mode {
    /// Parse a Clearstem mode string (`stock`, `accurate`, `coretext`, `oled`, `balanced`,
    /// `retina`, `linear:<gamma>,<contrast>`, `perceptual:<dark>,<light>`, or legacy `<dark>,<light>`).
    ///
    /// Parsing is locale-independent (always expects `.` as decimal separator).
    #[must_use]
    pub fn parse(spec: &str) -> Self {
        let s = spec.trim();
        match s {
            "" | "0" | "off" | "stock" | "none" => Self::Stock,
            "accurate" | "linear" => Self::Accurate,
            "macos" => Self::Macos,
            "coretext" => Self::CoreText,
            "oled" | "balanced" | "1" => Self::Oled,
            "retina" => Self::Retina,
            _ => {
                if let Some(rest) = s.strip_prefix("linear:") {
                    let mut parts = rest.split([',', ':', ' ']);
                    let first = parts.next().unwrap_or("srgb");
                    let gamma = if first == "srgb" {
                        0.0
                    } else {
                        match first.parse::<f64>() {
                            Ok(v) if v <= 0.0 => 0.0,
                            Ok(v) => v.clamp(1.0, 3.0),
                            Err(_) => 0.0,
                        }
                    };
                    let contrast = parts
                        .next()
                        .and_then(|p| p.parse::<f64>().ok())
                        .map_or(0.0, |v| v.clamp(0.0, 1.0));
                    Self::Linear { gamma, contrast }
                } else {
                    let body = s.strip_prefix("perceptual:").unwrap_or(s);
                    let mut parts = body.split([',', ':', ' ']);
                    let Some(d1) = parts.next().and_then(|p| p.parse::<f64>().ok()) else {
                        return Self::Stock;
                    };
                    if d1 <= 0.0 {
                        return Self::Stock;
                    }
                    let d2 = parts
                        .next()
                        .and_then(|p| p.parse::<f64>().ok())
                        .filter(|&v| v > 0.0)
                        .unwrap_or(d1);
                    let dark = d1.clamp(0.5, 2.5);
                    let light = d2.clamp(0.5, 2.5);
                    if (dark - 1.0).abs() < 0.005 && (light - 1.0).abs() < 0.005 {
                        Self::Stock
                    } else {
                        Self::Perceptual { dark, light }
                    }
                }
            }
        }
    }

    /// Read Clearstem mode from the environment (`CLEARSTEM_MODE`, falling back to
    /// `CLEARSTEM_GTK_GAMMA` / `CLEARSTEM_CAIRO_GAMMA`). Defaults to [`Mode::Stock`] when unset.
    #[cfg(feature = "std")]
    #[must_use]
    pub fn from_env() -> Self {
        for key in ["CLEARSTEM_MODE", "CLEARSTEM_GTK_GAMMA", "CLEARSTEM_CAIRO_GAMMA"] {
            if let Ok(val) = std::env::var(key) {
                if !val.trim().is_empty() {
                    return Self::parse(&val);
                }
            }
        }
        Self::Stock
    }

    /// Returns `true` if this mode is enabled (i.e. not [`Mode::Stock`]).
    #[must_use]
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::Stock)
    }

    /// Returns `true` if stem darkening is recommended alongside this mode (`CoreText`, `Oled`, `Retina`).
    #[must_use]
    pub const fn recommends_stem_darkening(self) -> bool {
        matches!(self, Self::CoreText | Self::Oled | Self::Retina)
    }

    /// Compute the exact adjusted coverage in `[0.0, 1.0]` for raw coverage `alpha` (`0..=1`)
    /// and perceptual sRGB foreground luminance `luma` (`0..=1`, from [`srgb_luma_rec709`]).
    #[must_use]
    pub fn adjust_coverage(self, alpha: f64, luma: f64) -> f64 {
        if alpha <= 0.0 {
            return 0.0;
        }
        if alpha >= 1.0 {
            return 1.0;
        }
        let luma = luma.clamp(0.0, 1.0);
        match self {
            Self::Stock | Self::Macos => alpha,
            Self::Accurate => skia_mask_gamma(alpha, luma, 0.0, 0.0),
            Self::CoreText => skia_mask_gamma(alpha, luma, 1.8, 0.25),
            Self::Linear { gamma, contrast } => skia_mask_gamma(alpha, luma, gamma, contrast),
            Self::Oled => perceptual_coverage(alpha, luma, 1.45, 0.90),
            Self::Retina => perceptual_coverage(alpha, luma, 1.35, 0.92),
            Self::Perceptual { dark, light } => perceptual_coverage(alpha, luma, dark, light),
        }
    }
}

/// Exact IEC 61966-2-1 sRGB EOTF (sRGB `[0, 1]` -> linear light `[0, 1]`).
#[inline]
#[must_use]
pub fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.0 {
        0.0
    } else if c >= 1.0 {
        1.0
    } else if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Exact IEC 61966-2-1 sRGB OETF (linear light `[0, 1]` -> sRGB `[0, 1]`).
#[inline]
#[must_use]
pub fn srgb_from_linear(y: f64) -> f64 {
    if y <= 0.0 {
        0.0
    } else if y >= 1.0 {
        1.0
    } else if y <= 0.0031308 {
        y * 12.92
    } else {
        1.055 * y.powf(1.0 / 2.4) - 0.055
    }
}

/// Rec. 709 linear luminance re-encoded to perceptual sRGB `[0, 1]`
/// (identical to Skia `SkColorSpaceLuminance` and Clearstem's Cairo/GTK4 patches).
#[inline]
#[must_use]
pub fn srgb_luma_rec709(r: f64, g: f64, b: f64) -> f64 {
    let y_lin = 0.2126 * srgb_to_linear(r) + 0.7152 * srgb_to_linear(g) + 0.0722 * srgb_to_linear(b);
    srgb_from_linear(y_lin)
}

#[inline]
fn to_linear(gamma: f64, c: f64) -> f64 {
    if gamma <= 0.0 {
        srgb_to_linear(c)
    } else {
        c.clamp(0.0, 1.0).powf(gamma)
    }
}

#[inline]
fn from_linear(gamma: f64, y: f64) -> f64 {
    if gamma <= 0.0 {
        srgb_from_linear(y)
    } else {
        y.clamp(0.0, 1.0).powf(1.0 / gamma)
    }
}

/// Exact Skia `SkTMaskGamma_build_correcting_lut` foreground-aware linear-light approximation.
#[must_use]
fn skia_mask_gamma(alpha: f64, src_luma: f64, gamma: f64, contrast: f64) -> f64 {
    let src = src_luma.clamp(0.0, 1.0);
    let dst = 1.0 - src;
    let lin_src = to_linear(gamma, src);
    let lin_dst = to_linear(gamma, dst);
    let adj_contrast = contrast * lin_dst;
    let srca = alpha + ((1.0 - alpha) * adj_contrast * alpha);

    if (src - dst).abs() < (1.0 / 256.0) {
        return srca.clamp(0.0, 1.0);
    }

    let lin_out = lin_src * srca + (1.0 - srca) * lin_dst;
    let srgb_out = from_linear(gamma, lin_out);
    ((srgb_out - dst) / (src - dst)).clamp(0.0, 1.0)
}

/// Perceptual contrast curve: `alpha^(1 / g(luma))`.
#[must_use]
fn perceptual_coverage(alpha: f64, luma: f64, dark: f64, light: f64) -> f64 {
    let g = dark * (1.0 - luma) + light * luma;
    alpha.powf(1.0 / g).clamp(0.0, 1.0)
}

/// Precomputed 16-bucket coverage LUT (`4 KiB`) + zero-`pow()` sRGB luminance lookup tables,
/// matching Clearstem v2.1's Cairo hot path bit-for-bit.
#[derive(Debug, Clone)]
pub struct CoverageLut {
    mode: Mode,
    lut: [[u8; 256]; LUMA_BUCKETS],
    srgb8_to_lin: [f32; 256],
    lin_to_bucket: [u8; 4097],
}

impl CoverageLut {
    /// Build a [`CoverageLut`] for `mode`.
    #[must_use]
    pub fn new(mode: Mode) -> Self {
        let mut lut = [[0u8; 256]; LUMA_BUCKETS];
        let mut srgb8_to_lin = [0.0f32; 256];
        let mut lin_to_bucket = [0u8; 4097];

        for (i, slot) in srgb8_to_lin.iter_mut().enumerate() {
            *slot = srgb_to_linear(i as f64 / 255.0) as f32;
        }
        for (i, slot) in lin_to_bucket.iter_mut().enumerate() {
            let luma = srgb_from_linear(i as f64 / 4096.0);
            let b = (luma * (LUMA_BUCKETS - 1) as f64 + 0.5) as usize;
            *slot = b.min(LUMA_BUCKETS - 1) as u8;
        }

        for (b, table) in lut.iter_mut().enumerate() {
            let src_luma = b as f64 / (LUMA_BUCKETS - 1) as f64;
            table[0] = 0;
            table[255] = 255;
            for (i, slot) in table.iter_mut().enumerate().take(255).skip(1) {
                let raw = i as f64 / 255.0;
                let adj = mode.adjust_coverage(raw, src_luma);
                let out = (adj * 255.0 + 0.5) as i32;
                *slot = out.clamp(1, 255) as u8;
            }
        }

        Self {
            mode,
            lut,
            srgb8_to_lin,
            lin_to_bucket,
        }
    }

    /// Return the configured [`Mode`].
    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// Quantize an 8-bit sRGB foreground color `(r, g, b)` to its Rec. 709 luminance bucket (`0..16`)
    /// with zero `pow()` calls.
    #[inline]
    #[must_use]
    pub fn bucket_for_srgb(&self, rgb: [u8; 3]) -> usize {
        let y_lin = 0.2126 * self.srgb8_to_lin[rgb[0] as usize]
            + 0.7152 * self.srgb8_to_lin[rgb[1] as usize]
            + 0.0722 * self.srgb8_to_lin[rgb[2] as usize];
        let idx = ((y_lin * 4096.0 + 0.5) as i32).clamp(0, 4096) as usize;
        self.lin_to_bucket[idx] as usize
    }

    /// Return the 256-entry coverage mapping table for an 8-bit sRGB foreground color.
    #[inline]
    #[must_use]
    pub fn table_for_srgb(&self, rgb: [u8; 3]) -> &[u8; 256] {
        &self.lut[self.bucket_for_srgb(rgb)]
    }

    /// Map a single 8-bit coverage value for an 8-bit sRGB foreground color.
    #[inline]
    #[must_use]
    pub fn map_alpha(&self, rgb: [u8; 3], alpha: u8) -> u8 {
        if !self.mode.is_active() {
            return alpha;
        }
        self.table_for_srgb(rgb)[alpha as usize]
    }
}

/// True per-channel IEC 61966-2-1 linear-light compositing of foreground `fg` over actual
/// destination pixel `bg` at coverage `alpha` (`0..=255`).
///
/// Unlike Skia's foreground-only approximation (`dst = 1 - src`), this is physically exact for
/// arbitrary colored text, colored backgrounds, and gradients whenever the renderer has access
/// to the real destination pixel (e.g. `vello`, `tiny-skia`, `wgpu`).
#[inline]
#[must_use]
pub fn blend_srgb_true_linear(fg: [u8; 3], bg: [u8; 3], alpha: u8) -> [u8; 3] {
    if alpha == 0 {
        return bg;
    }
    if alpha == 255 {
        return fg;
    }
    let a = alpha as f64 / 255.0;
    let inv = 1.0 - a;
    [0, 1, 2].map(|c| {
        let lin = srgb_to_linear(fg[c] as f64 / 255.0) * a
            + srgb_to_linear(bg[c] as f64 / 255.0) * inv;
        (srgb_from_linear(lin) * 255.0 + 0.5).clamp(0.0, 255.0) as u8
    })
}

/// Composite 8-bit sRGB foreground `fg` over `bg` at coverage `alpha` (`0..=255`) using `lut`.
#[inline]
#[must_use]
pub fn blend_srgb_with_mode(lut: &CoverageLut, fg: [u8; 3], bg: [u8; 3], alpha: u8) -> [u8; 3] {
    if alpha == 0 {
        return bg;
    }
    if alpha == 255 {
        return fg;
    }
    let a = lut.map_alpha(fg, alpha) as u32;
    let inv = 255 - a;
    [0, 1, 2].map(|c| ((fg[c] as u32 * a + bg[c] as u32 * inv + 127) / 255) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_50pct_coverage_matches_c_suite() {
        let cases = [
            (Mode::Stock, 128u8, 128u8),
            (Mode::Accurate, 188, 188),
            (Mode::CoreText, 161, 174),
            (Mode::Oled, 97, 118),
        ];
        for (mode, exp_bow, exp_wob) in cases {
            let lut = CoverageLut::new(mode);
            let bow = blend_srgb_with_mode(&lut, [0, 0, 0], [255, 255, 255], 128)[0];
            let wob = blend_srgb_with_mode(&lut, [255, 255, 255], [0, 0, 0], 128)[0];
            assert!(
                bow.abs_diff(exp_bow) <= 1,
                "{mode:?} BoW={bow}, expected {exp_bow}"
            );
            assert!(
                wob.abs_diff(exp_wob) <= 1,
                "{mode:?} WoB={wob}, expected {exp_wob}"
            );
        }
    }

    #[test]
    fn true_linear_matches_exact_iec_srgb_on_colored_text() {
        // #007AFF over white at 50% coverage: red channel goes from 0 -> 1 in linear light -> 188 sRGB
        let out = blend_srgb_true_linear([0, 122, 255], [255, 255, 255], 128);
        assert!(out[0].abs_diff(188) <= 1, "R={}", out[0]);
        assert_eq!(out[2], 255);
    }

    #[test]
    fn parser_handles_all_specs_and_is_opt_in() {
        assert_eq!(Mode::default(), Mode::Stock);
        assert_eq!(Mode::parse("accurate"), Mode::Accurate);
        assert_eq!(Mode::parse("coretext"), Mode::CoreText);
        assert_eq!(Mode::parse("oled"), Mode::Oled);
        assert_eq!(Mode::parse("balanced"), Mode::Oled);
        assert_eq!(Mode::parse("retina"), Mode::Retina);
        assert_eq!(
            Mode::parse("linear:1.8,0.25"),
            Mode::Linear {
                gamma: 1.8,
                contrast: 0.25
            }
        );
        assert_eq!(
            Mode::parse("1.45,0.90"),
            Mode::Perceptual {
                dark: 1.45,
                light: 0.90
            }
        );
        assert_eq!(Mode::parse("1.0,1.0"), Mode::Stock);
        assert_eq!(Mode::parse("garbage"), Mode::Stock);
    }
}
