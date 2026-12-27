//! Drop-in Fontations (`skrifa`) + Skia browser integration bridge for Clearstem optical
//! compensation (`PgocMode::Auto` / `Pgoc` / `Hydraulic`).
//!
//! Modern Chromium/Chrome/Electron on Linux (Chromium 136+, empirically verified on Chromium 159)
//! renders both system and web fonts exclusively through Skia's Rust Fontations backend
//! (`SkTypeface_fontations.cpp` → `src/ports/fontations/src/ffi.rs` → `skrifa`), bypassing system
//! `libfreetype.so.6` and `FREETYPE_PROPERTIES`.
//!
//! This module bridges that gap with zero `unsafe` code and zero steady-state heap allocations:
//! 1. **Shared runtime configuration syntax:** [`parse_optcomp_spec`] and
//!    [`FontationsOptCompConfig::from_env`] parse the exact same `CLEARSTEM_OPTCOMP` and
//!    `FREETYPE_PROPERTIES="smooth:optical-compensation=..."` syntax as FreeType patch `0005`
//!    (`off`, `auto`, `on`, `auto:<scale>`, `pgoc:<strength>`, `hydraulic:<strength>`).
//! 2. **Bounded strike pixel-grid cache:** [`FontationsOptCompBridge`] caches
//!    [`detect_face_pixel_grid`] per `(font_key, ppem_q8, coords_hash)` in a fixed-size 32-entry
//!    table (no unbounded memory growth, no steady-state allocations).
//! 3. **Transform-aware effective ppem:** [`effective_ppem_from_matrix`] matches FreeType's
//!    `ft_oc_effective_ppem` (column norms of active 2×2 transform matrix) so scaled/rotated
//!    canvas and CSS transform text tapers and bypasses cleanly at `>= 56 ppem`.
//! 4. **Two-stage Skia hook points:**
//!    - Stage 1 (`get_path` in Skia `src/ports/fontations/src/ffi.rs`): call
//!      [`FontationsOptCompBridge::draw_glyph`] wrapping Skia's `PathWrapper` sink to emit the
//!      compensated outline and receive `coverage_auth: u8`.
//!    - Stage 2 (`generateImage` / post-`generateImageFromPath` for `SkMask::kA8_Format`): call
//!      [`FontationsOptCompBridge::polish_a8_mask`] in-place on the 8-bit grayscale mask
//!      (`0 px` padding, `0` atlas neighbor bleed, `1×` foreground-independent cache).

use skrifa::GlyphId;
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{AdjustedMetrics, DrawError, DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

use crate::pgoc::{
    PgocError, PgocMode, PgocParams, PgocPen, PgocResult, PgocScratch, detect_face_pixel_grid,
    polish_grayscale_bitmap,
};

const STRIKE_CACHE_SLOTS: usize = 32;

/// Parsed runtime optical-compensation policy shared between FreeType `0005` and Fontations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontationsOptCompConfig {
    /// Selected compensation mode (`Off` by default).
    pub mode: PgocMode,
    /// Strength / scale multiplier in `0.0..=2.0`.
    pub strength: f64,
}

impl Default for FontationsOptCompConfig {
    fn default() -> Self {
        Self {
            mode: PgocMode::Off,
            strength: 0.0,
        }
    }
}

impl FontationsOptCompConfig {
    /// Parse a single value token matching FreeType `smooth:optical-compensation=<spec>`.
    ///
    /// Supported values (case-insensitive):
    /// - `"off"`, `"0"`, `"none"` → disabled
    /// - `"auto"`, `"on"`, `"1"` → `PgocMode::Auto` at canonical scale `1.0`
    /// - `"auto:<scale>"` → `PgocMode::Auto` at `<scale>` in `0.0..=2.0`
    /// - `"pgoc:<strength>"` → `PgocMode::Pgoc` at `<strength>` in `0.0..=2.0`
    /// - `"hydraulic:<strength>"` → `PgocMode::Hydraulic` at `<strength>` in `0.0..=2.0`
    #[must_use]
    pub fn parse_spec(raw: &str) -> Option<Self> {
        let s = raw.trim().to_ascii_lowercase();
        if s.is_empty() {
            return None;
        }
        if matches!(s.as_str(), "off" | "0" | "none" | "false") {
            return Some(Self::default());
        }
        if matches!(s.as_str(), "auto" | "on" | "1" | "true") {
            return Some(Self {
                mode: PgocMode::Auto,
                strength: 1.0,
            });
        }
        if let Some(rest) = s.strip_prefix("auto:") {
            let v: f64 = rest.trim().parse().ok()?;
            if v.is_finite() && (0.0..=2.0).contains(&v) {
                return Some(Self {
                    mode: if v > 0.0 { PgocMode::Auto } else { PgocMode::Off },
                    strength: v,
                });
            }
            return None;
        }
        if let Some(rest) = s.strip_prefix("pgoc:") {
            let v: f64 = rest.trim().parse().ok()?;
            if v.is_finite() && (0.0..=2.0).contains(&v) {
                return Some(Self {
                    mode: if v > 0.0 { PgocMode::Pgoc } else { PgocMode::Off },
                    strength: v,
                });
            }
            return None;
        }
        if let Some(rest) = s.strip_prefix("hydraulic:") {
            let v: f64 = rest.trim().parse().ok()?;
            if v.is_finite() && (0.0..=2.0).contains(&v) {
                return Some(Self {
                    mode: if v > 0.0 {
                        PgocMode::Hydraulic
                    } else {
                        PgocMode::Off
                    },
                    strength: v,
                });
            }
            return None;
        }
        None
    }

    /// Extract `smooth:optical-compensation=<spec>` from a `FREETYPE_PROPERTIES` string.
    #[must_use]
    pub fn parse_freetype_properties(props: &str) -> Option<Self> {
        let mut parsed = None;
        for token in props.split_whitespace() {
            if let Some(val) = token.strip_prefix("smooth:optical-compensation=") {
                if let Some(cfg) = Self::parse_spec(val) {
                    parsed = Some(cfg);
                }
            }
        }
        parsed
    }

    /// Resolve configuration from process environment (`CLEARSTEM_OPTCOMP` overrides
    /// `FREETYPE_PROPERTIES`; defaults to `PgocMode::Off` when unset).
    #[must_use]
    pub fn from_env() -> Self {
        if let Ok(val) = std::env::var("CLEARSTEM_OPTCOMP") {
            if let Some(cfg) = Self::parse_spec(&val) {
                return cfg;
            }
        }
        if let Ok(props) = std::env::var("FREETYPE_PROPERTIES") {
            if let Some(cfg) = Self::parse_freetype_properties(&props) {
                return cfg;
            }
        }
        Self::default()
    }

    /// Convert to [`PgocParams`] for a given effective ppem and strike pixel-grid flag.
    #[must_use]
    pub fn to_pgoc_params(self, effective_ppem: f64, pixel_grid_bypass: bool) -> PgocParams {
        let mut p = match self.mode {
            PgocMode::Off => PgocParams::new(PgocMode::Off, 0.0),
            PgocMode::Auto => PgocParams::auto_scaled(self.strength).with_ppem(effective_ppem),
            PgocMode::AutoNeed => PgocParams::auto_need_scaled(self.strength).with_ppem(effective_ppem),
            PgocMode::AutoNeedV2 => PgocParams::auto_need_v2_scaled(self.strength).with_ppem(effective_ppem),
            PgocMode::Pgoc => PgocParams::new(PgocMode::Pgoc, self.strength),
            PgocMode::Hydraulic => PgocParams::new(PgocMode::Hydraulic, self.strength),
        };
        p.pixel_grid_bypass = pixel_grid_bypass;
        p
    }
}

/// Compute continuous fractional transform-aware effective ppem matching FreeType's
/// `ft_oc_effective_ppem` (`0.5 * (|col0| + |col1|)` applied to `(ppem_x, ppem_y)`).
///
/// `matrix` is `[xx, xy, yx, yy]` representing the linear 2×2 scale/rotation/skew transform
/// applied on top of `ppem_x`/`ppem_y` (use `[1.0, 0.0, 0.0, 1.0]` for identity).
#[must_use]
pub fn effective_ppem_from_matrix(ppem_x: f64, ppem_y: f64, matrix: [f64; 4]) -> f64 {
    if !ppem_x.is_finite() || !ppem_y.is_finite() || ppem_x <= 0.0 || ppem_y <= 0.0 {
        return 0.0;
    }
    let [xx, xy, yx, yy] = matrix;
    if !(xx.is_finite() && xy.is_finite() && yx.is_finite() && yy.is_finite()) {
        return 0.0;
    }
    let sx = (xx * ppem_x).hypot(yx * ppem_x);
    let sy = (xy * ppem_y).hypot(yy * ppem_y);
    0.5 * (sx + sy)
}

/// Output returned by [`FontationsOptCompBridge::draw_glyph`].
#[derive(Debug, Clone, Copy, Default)]
pub struct FontationsGlyphOutput {
    /// Full PGOC diagnostic and geometry result.
    pub pgoc: PgocResult,
    /// Quantized `0..=255` coverage-polish authority byte to pass to
    /// [`FontationsOptCompBridge::polish_a8_mask`] after rasterizing an 8-bit grayscale mask.
    pub coverage_auth: u8,
    /// Whether this glyph came from a strike detected as pixel-grid-aligned.
    pub strike_pixel_grid: bool,
    /// Skrifa draw metrics (`has_overlaps`, hinted `advance_width`) preserved verbatim for Skia.
    pub adjusted_metrics: Option<AdjustedMetrics>,
}

/// Error returned by [`FontationsOptCompBridge::draw_glyph`].
#[derive(Debug)]
pub enum FontationsBridgeError {
    /// `skrifa` outline extraction error.
    Draw(DrawError),
    /// PGOC validation or coordinate error.
    Pgoc(PgocError),
}

impl core::fmt::Display for FontationsBridgeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Draw(e) => write!(f, "skrifa outline draw error: {e}"),
            Self::Pgoc(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FontationsBridgeError {}

impl From<DrawError> for FontationsBridgeError {
    fn from(e: DrawError) -> Self {
        Self::Draw(e)
    }
}

impl From<PgocError> for FontationsBridgeError {
    fn from(e: PgocError) -> Self {
        Self::Pgoc(e)
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct StrikeCacheEntry {
    valid: bool,
    font_key: u64,
    ppem_q8: u32,
    coords_hash: u64,
    is_pixel_grid: bool,
}

fn hash_normalized_coords(coords: &[NormalizedCoord]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for c in coords {
        let bits = c.to_bits() as u16;
        h ^= u64::from(bits);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Thread-local / per-scaler-context bridge that owns reusable [`PgocScratch`] and a bounded
/// strike-level pixel-grid cache for zero steady-state allocations in Skia/Fontations pipelines.
#[derive(Debug)]
pub struct FontationsOptCompBridge {
    config: FontationsOptCompConfig,
    scratch: PgocScratch,
    strike_cache: [StrikeCacheEntry; STRIKE_CACHE_SLOTS],
    next_evict: usize,
}

impl FontationsOptCompBridge {
    /// Create a bridge with explicit configuration.
    #[must_use]
    pub fn new(config: FontationsOptCompConfig) -> Self {
        Self {
            config,
            scratch: PgocScratch::new(),
            strike_cache: [StrikeCacheEntry::default(); STRIKE_CACHE_SLOTS],
            next_evict: 0,
        }
    }

    /// Create a bridge configured from `CLEARSTEM_OPTCOMP` / `FREETYPE_PROPERTIES`.
    #[must_use]
    pub fn from_env() -> Self {
        Self::new(FontationsOptCompConfig::from_env())
    }

    /// Return the active configuration.
    #[must_use]
    pub const fn config(&self) -> FontationsOptCompConfig {
        self.config
    }

    /// Update the active configuration without freeing scratch buffers.
    pub fn set_config(&mut self, config: FontationsOptCompConfig) {
        self.config = config;
    }

    /// Query or populate the bounded strike-level pixel-grid detector cache.
    ///
    /// Pass a stable per-typeface `font_key` (e.g. Skia `SkTypefaceID` or hash of font data
    /// pointer + face index).
    pub fn is_strike_pixel_grid(
        &mut self,
        font_key: u64,
        font: &FontRef<'_>,
        ppem: f32,
        coords: &[NormalizedCoord],
    ) -> bool {
        if !ppem.is_finite() || ppem <= 0.0 {
            return false;
        }
        let ppem_q8 = (ppem * 256.0).round().clamp(0.0, f32::from(u16::MAX) * 256.0) as u32;
        let coords_hash = hash_normalized_coords(coords);

        for entry in &self.strike_cache {
            if entry.valid
                && entry.font_key == font_key
                && entry.ppem_q8 == ppem_q8
                && entry.coords_hash == coords_hash
            {
                return entry.is_pixel_grid;
            }
        }

        let (is_grid, _) = detect_face_pixel_grid(font, ppem, coords, &mut self.scratch);
        let slot = self.next_evict % STRIKE_CACHE_SLOTS;
        self.next_evict = self.next_evict.wrapping_add(1);
        self.strike_cache[slot] = StrikeCacheEntry {
            valid: true,
            font_key,
            ppem_q8,
            coords_hash,
            is_pixel_grid: is_grid,
        };
        is_grid
    }

    /// Extract and optically compensate a single glyph outline from `font` into `inner_pen`.
    ///
    /// Drop-in replacement for `outline_glyph.draw(settings, inner_pen)` inside Skia's
    /// `src/ports/fontations/src/ffi.rs::get_path`. When `config.mode == PgocMode::Off` or
    /// `effective_ppem >= 56.0 - 1e-4` in `Auto` mode, streams directly into `inner_pen` with
    /// zero outline buffering overhead and returns `coverage_auth = 0`.
    pub fn draw_glyph<P: OutlinePen>(
        &mut self,
        font_key: u64,
        font: &FontRef<'_>,
        glyph_id: GlyphId,
        ppem: f32,
        effective_ppem: f64,
        coords: &[NormalizedCoord],
        draw_settings: DrawSettings<'_>,
        mut inner_pen: P,
    ) -> Result<(P, FontationsGlyphOutput), FontationsBridgeError> {
        let Some(outline) = font.outline_glyphs().get(glyph_id) else {
            return Ok((
                inner_pen,
                FontationsGlyphOutput {
                    pgoc: PgocResult {
                        bypassed: true,
                        ..PgocResult::default()
                    },
                    coverage_auth: 0,
                    strike_pixel_grid: false,
                    adjusted_metrics: None,
                },
            ));
        };

        // Fast bypass when disabled or Auto >= 56 effective ppem: stream directly to inner_pen.
        if self.config.mode == PgocMode::Off
            || self.config.strength <= 0.0
            || (self.config.mode == PgocMode::Auto
                && effective_ppem > 0.0
                && effective_ppem >= 56.0 - 1e-4)
        {
            let adjusted = outline.draw(draw_settings, &mut inner_pen)?;
            return Ok((
                inner_pen,
                FontationsGlyphOutput {
                    pgoc: PgocResult {
                        bypassed: true,
                        ..PgocResult::default()
                    },
                    coverage_auth: 0,
                    strike_pixel_grid: false,
                    adjusted_metrics: Some(adjusted),
                },
            ));
        }

        let strike_pixel_grid = self.is_strike_pixel_grid(font_key, font, ppem, coords);
        if strike_pixel_grid {
            let adjusted = outline.draw(draw_settings, &mut inner_pen)?;
            return Ok((
                inner_pen,
                FontationsGlyphOutput {
                    pgoc: PgocResult {
                        bypassed: true,
                        ..PgocResult::default()
                    },
                    coverage_auth: 0,
                    strike_pixel_grid: true,
                    adjusted_metrics: Some(adjusted),
                },
            ));
        }

        let params = self.config.to_pgoc_params(effective_ppem, false);
        let mut pen = PgocPen::new(inner_pen, params, &mut self.scratch);
        let adjusted = outline.draw(draw_settings, &mut pen)?;
        let (inner, pgoc) = pen.finish()?;
        let coverage_auth = if pgoc.bypassed || self.config.mode != PgocMode::Auto {
            0
        } else {
            pgoc.coverage_auth
        };
        Ok((
            inner,
            FontationsGlyphOutput {
                pgoc,
                coverage_auth,
                strike_pixel_grid: false,
                adjusted_metrics: Some(adjusted),
            },
        ))
    }

    /// Convenience helper using unhinted `DrawSettings::unhinted(Size::new(ppem), coords)`
    /// and identity transform (`effective_ppem == ppem`).
    pub fn draw_glyph_unhinted<P: OutlinePen>(
        &mut self,
        font_key: u64,
        font: &FontRef<'_>,
        glyph_id: GlyphId,
        ppem: f32,
        coords: &[NormalizedCoord],
        inner_pen: P,
    ) -> Result<(P, FontationsGlyphOutput), FontationsBridgeError> {
        let settings = DrawSettings::unhinted(Size::new(ppem), LocationRef::new(coords));
        self.draw_glyph(
            font_key,
            font,
            glyph_id,
            ppem,
            f64::from(ppem),
            coords,
            settings,
            inner_pen,
        )
    }

    /// Stage 2 hook for Skia's 8-bit grayscale mask (`SkMask::kA8_Format`): applies strictly
    /// support-preserving PGOC-gated coverage polish in place (`0 px` padding, `0` allocs).
    ///
    /// Call ONLY for 8-bit grayscale masks (`kA8_Format`); skip for BW, LCD16, and ARGB32 masks.
    pub fn polish_a8_mask(
        &mut self,
        pixels: &mut [u8],
        width: usize,
        height: usize,
        row_bytes: usize,
        coverage_auth: u8,
    ) {
        if self.config.mode != PgocMode::Auto || coverage_auth == 0 {
            return;
        }
        let params = PgocParams::auto_scaled(self.config.strength);
        polish_grayscale_bitmap(
            pixels,
            width,
            height,
            row_bytes,
            &params,
            coverage_auth,
            &mut self.scratch,
        );
    }
}
