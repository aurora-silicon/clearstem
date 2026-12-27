//! Experimental geometry for already scaled, grayscale outlines.
//! PR #10 describes effective raster widths. This is a fit, not a claim
//! about the underlying CoreGraphics implementation.
use crate::{StemDarkening, darken::ContourCmd, srgb_to_linear};

/// Inputs to the macOS-inspired outline stage. Pass the ppem of the actual
/// raster target after device and supersampling transforms, exactly once.
#[derive(Debug, Clone, Copy)]
pub struct Smoothing {
    /// Horizontal and vertical raster pixels per em.
    pub ppem: [f32; 2],
    /// Unassociated sRGB color. Background and opacity do not select a mask.
    pub foreground: [f64; 3],
    /// Multiplier in [0,2] applied after saturation.
    pub strength: f32,
    /// Set for pixel fonts, bitmap or color glyphs and explicit opt-outs.
    pub preserve: bool,
}

#[cfg(any(feature = "std", test))]
fn parse_strength(value: &str) -> Option<f32> {
    let (integer, decimal) = value.split_once('.').unwrap_or((value, "0"));
    if !matches!(integer, "0" | "1" | "2")
        || !(1..=3).contains(&decimal.len())
        || !decimal.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    value.parse::<f32>().ok().filter(|v| *v <= 2.0)
}

impl Smoothing {
    /// Read once at renderer startup. None keeps the existing rendering path.
    #[cfg(feature = "std")]
    #[must_use]
    pub fn strength_from_env() -> Option<f32> {
        if crate::Mode::from_env() != crate::Mode::Macos {
            return None;
        }
        let value = std::env::var("CLEARSTEM_SMOOTHING").unwrap_or_default();
        Some(parse_strength(&value).unwrap_or(1.0))
    }

    /// Cache discriminator in addition to size, instance, phase and strength.
    #[must_use]
    pub fn bucket(&self) -> u8 {
        let [r, g, b] = self.foreground.map(srgb_to_linear);
        (4.0 * (0.2126 * r + 0.7152 * g + 0.0722 * b)).round() as u8
    }

    /// Target total width in pixels, before counter protection.
    #[must_use]
    pub fn target(&self) -> StemDarkening {
        if self.preserve
            || !self.ppem.iter().all(|&v| v.is_finite() && v > 0.0)
            || !self.foreground.iter().all(|v| v.is_finite())
            || !(0.0..=2.0).contains(&self.strength)
        {
            return StemDarkening::ZERO;
        }
        let slope = 0.01176 + 0.02084 * f32::from(self.bucket()) / 4.0;
        let [sx, sy] = self.ppem.map(|p| (slope * p).min(0.603) * self.strength);
        StemDarkening { sx, sy }
    }

    /// Box proxy for very small contours, including off-curve controls.
    /// Apply once to the outline, with identity coverage and unchanged layout.
    #[must_use]
    pub fn for_contours(&self, contours: &[Vec<ContourCmd>]) -> StemDarkening {
        let mut value = self.target();
        if value.is_zero() || contours.len() < 2 {
            return value;
        }
        let mut limit: f32 = if contours.len() >= 8 { 0.5 } else { 1.0 };
        for contour in contours {
            let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
            let mut point = |x, y| {
                for (i, v) in [x, y].into_iter().enumerate() {
                    lo[i] = lo[i].min(v);
                    hi[i] = hi[i].max(v);
                }
            };
            for &cmd in contour {
                match cmd {
                    ContourCmd::MoveTo(x, y) | ContourCmd::LineTo(x, y) => point(x, y),
                    ContourCmd::QuadTo(a, b, x, y) => {
                        point(a, b);
                        point(x, y);
                    }
                    ContourCmd::CurveTo(a, b, c, d, x, y) => {
                        point(a, b);
                        point(c, d);
                        point(x, y);
                    }
                    ContourCmd::Close => {}
                }
            }
            let span = (hi[0] - lo[0]).min(hi[1] - lo[1]);
            if span > 0.0 {
                limit = limit.min(span / 2.5);
            }
        }
        value.sx *= limit;
        value.sy *= limit;
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mode;

    #[test]
    fn cli_strength() {
        assert_eq!(parse_strength("0.125"), Some(0.125));
        assert_eq!(parse_strength("2.000"), Some(2.0));
        for value in ["", "1.", "-1", "0.1234", "2.001", "01", "1e0", "nan"] {
            assert_eq!(parse_strength(value), None);
        }
    }

    #[test]
    fn effective_width_and_polarity() {
        let mut s = Smoothing {
            ppem: [14.0 * 1.75, 14.0 * 1.75],
            foreground: [0.0; 3],
            strength: 1.0,
            preserve: false,
        };
        assert!((s.target().sx - 0.28812).abs() < 1e-6);
        s.foreground = [0., 122. / 255., 1.];
        assert_eq!(s.bucket(), 1);
        s.foreground = [1.; 3];
        assert_eq!(s.target().sy, 0.603);
        s.strength = 0.5;
        assert_eq!(s.target().sx, 0.3015);
        s.preserve = true;
        assert!(s.target().is_zero());
        assert_eq!(Mode::parse("macos"), Mode::Macos);
        assert_eq!(Mode::Macos.adjust_coverage(0.375, 1.), 0.375);
        assert!(!Mode::Macos.recommends_stem_darkening());
    }
}
