//! Glyph-Cache & Subpixel-Phase Key Correctness for Skrifa Clearstem Rendering.
//!
//! Ensures glyph bitmaps are uniquely keyed across every rendering dimension that
//! affects rasterized coverage:
//! `(font_id, glyph_id, size_bits, var_coords_hash, phase_x, phase_y,
//!   optical_comp_enabled, safeguard_enabled, darkening_params)`
//! while reusing a single [`ClearstemScratch`] across all cache misses.

use std::collections::HashMap;

use clearstem::DarkeningParams;
use clearstem::skrifa_ext::weight_from_font;
use skrifa::instance::{Location, NormalizedCoord, Size};
use skrifa::outline::DrawSettings;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use swash::zeno::Scratch as ZenoScratch;

use crate::metrics::{GlyphBitmap, ZenoPen, rasterize_commands_xy};
use crate::safeguard::{ClearstemScratch, SafeEmboldenScratchPen};

/// Canonicalizes an `f32` into deterministic bit representation (`-0.0` -> `+0.0`).
#[inline]
#[must_use]
pub fn canonical_f32_bits(v: f32) -> u32 {
    if v == 0.0 {
        0.0f32.to_bits()
    } else if v.is_nan() {
        f32::NAN.to_bits()
    } else {
        v.to_bits()
    }
}

/// Deterministic 64-bit FNV-1a hash of a normalized variation coordinate slice.
#[must_use]
pub fn hash_var_coords(coords: &[NormalizedCoord]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    // Include length so empty vs trailing-zero slices cannot collide unintentionally
    for b in (coords.len() as u64).to_le_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    for &c in coords {
        for b in c.to_bits().to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// Complete cache key for Skrifa optical-stem-compensated glyph bitmaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphCacheKey {
    pub font_id: u64,
    pub glyph_id: u32,
    pub size_bits: u32,
    pub var_coords_hash: u64,
    pub phase_x: u32,
    pub phase_y: u32,
    pub optical_comp_enabled: bool,
    pub safeguard_enabled: bool,
    pub darkening_params: [i32; 8],
}

impl GlyphCacheKey {
    /// Builds a canonical [`GlyphCacheKey`] from rendering inputs.
    #[must_use]
    pub fn new(
        font_id: u64,
        glyph_id: GlyphId,
        ppem: f32,
        coords: &[NormalizedCoord],
        phase_x: f32,
        phase_y: f32,
        optical_comp_enabled: bool,
        safeguard_enabled: bool,
        darkening_params: DarkeningParams,
    ) -> Self {
        Self {
            font_id,
            glyph_id: glyph_id.to_u32(),
            size_bits: canonical_f32_bits(ppem),
            var_coords_hash: hash_var_coords(coords),
            phase_x: canonical_f32_bits(phase_x),
            phase_y: canonical_f32_bits(phase_y),
            optical_comp_enabled,
            safeguard_enabled,
            darkening_params: darkening_params.params,
        }
    }
}

/// Rendering parameters supplied on a cache lookup.
#[derive(Clone, Copy, Debug)]
pub struct GlyphRenderSpec {
    pub font_id: u64,
    pub glyph_id: GlyphId,
    pub ppem: f32,
    pub phase_x: f32,
    pub phase_y: f32,
    pub optical_comp_enabled: bool,
    pub safeguard_enabled: bool,
    pub darkening_params: DarkeningParams,
}

/// Reference glyph cache reusing a single [`ClearstemScratch`], [`ZenoPen`], and raster scratch.
pub struct GlyphCache {
    entries: HashMap<GlyphCacheKey, GlyphBitmap>,
    clearstem_scratch: ClearstemScratch,
    zeno_scratch: ZenoScratch,
    pen: ZenoPen,
    pixel_buf: Vec<u8>,
    pub hits: u64,
    pub misses: u64,
}

impl Default for GlyphCache {
    fn default() -> Self {
        Self::new()
    }
}

impl GlyphCache {
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
            clearstem_scratch: ClearstemScratch::with_capacity(256, 512, 32),
            zeno_scratch: ZenoScratch::new(),
            pen: ZenoPen::default(),
            pixel_buf: Vec::with_capacity(4096),
            hits: 0,
            misses: 0,
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Looks up a cached bitmap by full [`GlyphCacheKey`], rendering on miss with the
    /// reusable [`ClearstemScratch`].
    pub fn get_or_render(
        &mut self,
        font: &FontRef<'_>,
        loc: &Location,
        spec: GlyphRenderSpec,
    ) -> Result<GlyphBitmap, String> {
        let key = GlyphCacheKey::new(
            spec.font_id,
            spec.glyph_id,
            spec.ppem,
            loc.coords(),
            spec.phase_x,
            spec.phase_y,
            spec.optical_comp_enabled,
            spec.safeguard_enabled,
            spec.darkening_params,
        );

        if let Some(bm) = self.entries.get(&key) {
            self.hits += 1;
            return Ok(bm.clone());
        }
        self.misses += 1;

        self.pen.clear();
        let outlines = font.outline_glyphs();
        if let Some(og) = outlines.get(spec.glyph_id) {
            let draw_settings = DrawSettings::unhinted(Size::new(spec.ppem), loc);
            if spec.optical_comp_enabled {
                let eff_weight = weight_from_font(font, loc.coords());
                let mut emb = SafeEmboldenScratchPen::with_safeguard(
                    core::mem::take(&mut self.pen),
                    &mut self.clearstem_scratch,
                    spec.darkening_params,
                    spec.ppem,
                    eff_weight,
                    spec.safeguard_enabled,
                );
                og.draw(draw_settings, &mut emb)
                    .map_err(|e| format!("draw error: {e:?}"))?;
                let (inner, _) = emb.finish();
                self.pen = inner;
            } else {
                og.draw(draw_settings, &mut self.pen)
                    .map_err(|e| format!("draw error: {e:?}"))?;
            }
        }

        let bm = rasterize_commands_xy(
            &self.pen.commands,
            spec.phase_x,
            spec.phase_y,
            &mut self.zeno_scratch,
            &mut self.pixel_buf,
        );
        self.entries.insert(key, bm.clone());
        Ok(bm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use skrifa::outline::OutlinePen;
    use skrifa::Tag;

    use crate::metrics::{bitmap_diff_pixels, bitmap_ink_and_energy, rasterize_commands};
    use crate::safeguard::SafeEmboldenPen;

    const INTER_PATH: &str = "/usr/share/fonts/inter/InterVariable.ttf";
    const NOTO_BLACK_PATH: &str = "/usr/share/fonts/noto/NotoSans-Black.ttf";
    const NOTO_CJK_PATH: &str = "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc";
    const UNBROKEN_PATH: &str = "/home/dj/.t3/scratch/2026-12-25-hm-i-want-a-safari-4dc47dd4/clearstem/research/pixel-aligned-fonts/.fonts/UnbrokenFont/Unbroken-Regular.ttf";

    fn load_font(path: &str) -> Vec<u8> {
        fs::read(path).unwrap_or_else(|e| panic!("failed to read test font {path}: {e}"))
    }

    #[test]
    fn cache_key_distinguishes_optical_comp_toggle() {
        let bytes = load_font(INTER_PATH);
        let font = FontRef::from_index(&bytes, 0).unwrap();
        let loc = font.axes().location([(Tag::new(b"wght"), 400.0)]);
        let gid = font.charmap().map('e').unwrap();

        let mut cache = GlyphCache::new();
        assert!(cache.is_empty());
        let base_spec = GlyphRenderSpec {
            font_id: 1,
            glyph_id: gid,
            ppem: 14.0,
            phase_x: 0.0,
            phase_y: 0.0,
            optical_comp_enabled: false,
            safeguard_enabled: true,
            darkening_params: DarkeningParams::DEFAULT,
        };
        let dark_spec = GlyphRenderSpec {
            optical_comp_enabled: true,
            ..base_spec
        };

        let bm_off = cache.get_or_render(&font, &loc, base_spec).unwrap();
        let bm_on = cache.get_or_render(&font, &loc, dark_spec).unwrap();
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.misses, 2);
        assert_eq!(cache.hits, 0);
        assert!(
            bitmap_diff_pixels(&bm_off, &bm_on) > 0,
            "toggling optical_comp_enabled must not return stale bitmap"
        );
        assert!(
            bitmap_ink_and_energy(&bm_on).0 > bitmap_ink_and_energy(&bm_off).0,
            "optical compensation should add positive ink"
        );

        // Repeated lookups must hit cache and return bit-exact bitmaps
        let bm_off_2 = cache.get_or_render(&font, &loc, base_spec).unwrap();
        let bm_on_2 = cache.get_or_render(&font, &loc, dark_spec).unwrap();
        assert_eq!(cache.hits, 2);
        assert_eq!(cache.misses, 2);
        assert_eq!(bm_off, bm_off_2);
        assert_eq!(bm_on, bm_on_2);
    }

    #[test]
    fn cache_key_distinguishes_subpixel_phases_xy() {
        let bytes = load_font(INTER_PATH);
        let font = FontRef::from_index(&bytes, 0).unwrap();
        let loc = font.axes().location([(Tag::new(b"wght"), 400.0)]);
        let gid = font.charmap().map('H').unwrap();

        let mut cache = GlyphCache::new();
        let phases = [0.0f32, 0.25, 0.50, 0.75];
        let mut x_bitmaps = Vec::new();

        for &px in &phases {
            let spec = GlyphRenderSpec {
                font_id: 1,
                glyph_id: gid,
                ppem: 14.0,
                phase_x: px,
                phase_y: 0.0,
                optical_comp_enabled: true,
                safeguard_enabled: true,
                darkening_params: DarkeningParams::DEFAULT,
            };
            x_bitmaps.push(cache.get_or_render(&font, &loc, spec).unwrap());
        }
        assert_eq!(cache.len(), 4);

        // Every pair of distinct horizontal subpixel phases must produce a distinct bitmap
        for i in 0..phases.len() {
            for j in (i + 1)..phases.len() {
                assert!(
                    bitmap_diff_pixels(&x_bitmaps[i], &x_bitmaps[j]) > 0,
                    "phase_x={} and phase_x={} must not alias",
                    phases[i],
                    phases[j]
                );
            }
        }

        // Vertical subpixel phases must also produce distinct cache keys & bitmaps
        let mut y_bitmaps = Vec::new();
        for &py in &phases {
            let spec = GlyphRenderSpec {
                font_id: 1,
                glyph_id: gid,
                ppem: 14.0,
                phase_x: 0.0,
                phase_y: py,
                optical_comp_enabled: true,
                safeguard_enabled: true,
                darkening_params: DarkeningParams::DEFAULT,
            };
            y_bitmaps.push(cache.get_or_render(&font, &loc, spec).unwrap());
        }
        // (0.0, 0.0) was already cached -> 3 new misses + 1 hit
        assert_eq!(cache.len(), 7);
        assert_eq!(cache.hits, 1);
        for i in 0..phases.len() {
            for j in (i + 1)..phases.len() {
                assert!(
                    bitmap_diff_pixels(&y_bitmaps[i], &y_bitmaps[j]) > 0,
                    "phase_y={} and phase_y={} must not alias",
                    phases[i],
                    phases[j]
                );
            }
        }

        // Canonical -0.0 must match +0.0 without creating a duplicate entry
        let neg_zero = GlyphRenderSpec {
            font_id: 1,
            glyph_id: gid,
            ppem: 14.0,
            phase_x: -0.0,
            phase_y: -0.0,
            optical_comp_enabled: true,
            safeguard_enabled: true,
            darkening_params: DarkeningParams::DEFAULT,
        };
        let bm_neg = cache.get_or_render(&font, &loc, neg_zero).unwrap();
        assert_eq!(bm_neg, x_bitmaps[0]);
        assert_eq!(cache.len(), 7);
        assert_eq!(cache.hits, 2);
    }

    #[test]
    fn cache_key_distinguishes_safeguard_and_params_and_var_coords() {
        let bytes = load_font(NOTO_BLACK_PATH);
        let font = FontRef::from_index(&bytes, 0).unwrap();
        let loc = font.axes().location(std::iter::empty::<(Tag, f32)>());
        let gid = font.charmap().map('e').unwrap();

        let mut cache = GlyphCache::new();
        let safe_on = GlyphRenderSpec {
            font_id: 10,
            glyph_id: gid,
            ppem: 12.0,
            phase_x: 0.0,
            phase_y: 0.0,
            optical_comp_enabled: true,
            safeguard_enabled: true,
            darkening_params: DarkeningParams::DEFAULT,
        };
        let safe_off = GlyphRenderSpec {
            safeguard_enabled: false,
            ..safe_on
        };
        let retina_params = GlyphRenderSpec {
            darkening_params: DarkeningParams::RETINA,
            ..safe_off
        };

        let bm_safe_on = cache.get_or_render(&font, &loc, safe_on).unwrap();
        let bm_safe_off = cache.get_or_render(&font, &loc, safe_off).unwrap();
        let bm_retina = cache.get_or_render(&font, &loc, retina_params).unwrap();
        assert_eq!(cache.len(), 3);
        assert!(
            bitmap_diff_pixels(&bm_safe_on, &bm_safe_off) > 0,
            "safeguard_enabled toggle must change output on Noto Sans Black 'e' @ 12ppem"
        );
        assert!(
            bitmap_diff_pixels(&bm_safe_off, &bm_retina) > 0,
            "darkening_params change must produce distinct cache entry and bitmap"
        );

        // Variable wght axis isolation
        let vbytes = load_font(INTER_PATH);
        let vfont = FontRef::from_index(&vbytes, 0).unwrap();
        let vgid = vfont.charmap().map('a').unwrap();
        let loc300 = vfont.axes().location([(Tag::new(b"wght"), 300.0)]);
        let loc700 = vfont.axes().location([(Tag::new(b"wght"), 700.0)]);
        let vspec = GlyphRenderSpec {
            font_id: 20,
            glyph_id: vgid,
            ppem: 14.0,
            phase_x: 0.25,
            phase_y: 0.0,
            optical_comp_enabled: true,
            safeguard_enabled: true,
            darkening_params: DarkeningParams::DEFAULT,
        };
        let bm_300 = cache.get_or_render(&vfont, &loc300, vspec).unwrap();
        let bm_700 = cache.get_or_render(&vfont, &loc700, vspec).unwrap();
        assert_eq!(cache.len(), 5);
        assert!(bitmap_diff_pixels(&bm_300, &bm_700) > 0);

        // Font ID isolation even if same glyph_id and size
        let vspec_other_font = GlyphRenderSpec {
            font_id: 21,
            ..vspec
        };
        let _ = cache.get_or_render(&vfont, &loc300, vspec_other_font).unwrap();
        assert_eq!(cache.len(), 6);
    }

    #[test]
    fn cache_key_preserves_pixel_aligned_per_font_opt_out() {
        let bytes = load_font(UNBROKEN_PATH);
        let font = FontRef::from_index(&bytes, 0).unwrap();
        let loc = font.axes().location(std::iter::empty::<(Tag, f32)>());
        let mut cache = GlyphCache::new();
        let mut zscratch = ZenoScratch::new();
        let mut buf = Vec::new();

        for &ppem in &[10.0f32, 20.0] {
            let mut forced_diffs_total = 0usize;
            for ch in ['H', 'e', 'o', 'g', '8', 'M'] {
                let gid = font.charmap().map(ch).unwrap();
                // Direct hintless reference
                let mut ref_pen = ZenoPen::default();
                font.outline_glyphs()
                    .get(gid)
                    .unwrap()
                    .draw(DrawSettings::unhinted(Size::new(ppem), &loc), &mut ref_pen)
                    .unwrap();
                let bm_ref = rasterize_commands(&ref_pen.commands, 0.0, &mut zscratch, &mut buf);

                // First render with darkening forced ON (pollutes cache if key is broken)
                let forced_on = GlyphRenderSpec {
                    font_id: 99,
                    glyph_id: gid,
                    ppem,
                    phase_x: 0.0,
                    phase_y: 0.0,
                    optical_comp_enabled: true,
                    safeguard_enabled: true,
                    darkening_params: DarkeningParams::DEFAULT,
                };
                let bm_dark = cache.get_or_render(&font, &loc, forced_on).unwrap();
                forced_diffs_total += bitmap_diff_pixels(&bm_ref, &bm_dark);
                if matches!(ch, 'H' | 'M') {
                    assert!(
                        bitmap_diff_pixels(&bm_ref, &bm_dark) > 0,
                        "forced darkening should alter counterless Unbroken '{ch}' @ {ppem}ppem"
                    );
                }

                // Now render with per-font pixel-aligned opt-out (`optical_comp_enabled = false`)
                let opted_out = GlyphRenderSpec {
                    optical_comp_enabled: false,
                    ..forced_on
                };
                let bm_optout = cache.get_or_render(&font, &loc, opted_out).unwrap();
                assert_eq!(
                    bitmap_diff_pixels(&bm_ref, &bm_optout),
                    0,
                    "Unbroken '{ch}' @ {ppem}ppem opted out must be bit-exact vs hintless"
                );
                assert_eq!(bm_ref, bm_optout);
            }
            assert!(
                forced_diffs_total > 0,
                "forced darkening without opt-out should alter Unbroken @ {ppem}ppem"
            );
        }
    }

    #[test]
    fn reusable_scratch_has_zero_stale_state_and_matches_alloc_bit_exact() {
        let inter_bytes = load_font(INTER_PATH);
        let inter = FontRef::from_index(&inter_bytes, 0).unwrap();
        let cjk_bytes = load_font(NOTO_CJK_PATH);
        let cjk = FontRef::from_index(&cjk_bytes, 0).unwrap();
        let black_bytes = load_font(NOTO_BLACK_PATH);
        let black = FontRef::from_index(&black_bytes, 0).unwrap();

        let mut reused_scratch = ClearstemScratch::new();
        let mut zscratch = ZenoScratch::new();
        let mut buf = Vec::new();
        let params = DarkeningParams::DEFAULT;

        // Hostile interleaved sequence: large CJK -> space -> tiny Latin -> var axes -> Black -> safeguarded/unsafeguarded
        let test_cases: Vec<(&FontRef<'_>, char, f32, f32, bool)> = vec![
            (&cjk, '鬱', 24.0, 400.0, true),
            (&inter, ' ', 14.0, 400.0, true),
            (&inter, 'e', 10.0, 200.0, true),
            (&black, '8', 12.0, 900.0, true),
            (&black, '8', 12.0, 900.0, false),
            (&inter, ' ', 18.0, 800.0, false),
            (&cjk, '電', 14.0, 400.0, true),
            (&inter, 'g', 14.0, 700.0, true),
            (&inter, 'i', 9.0, 300.0, true),
        ];

        for (font, ch, ppem, wght, safeguard) in test_cases {
            let loc = if font.axes().iter().any(|a| a.tag() == Tag::new(b"wght")) {
                font.axes().location([(Tag::new(b"wght"), wght)])
            } else {
                font.axes().location(std::iter::empty::<(Tag, f32)>())
            };
            let gid = font.charmap().map(ch).unwrap();
            let eff_w = weight_from_font(font, loc.coords());
            let og = font.outline_glyphs().get(gid).unwrap();

            // 1. Reused scratch
            let mut emb_reused = SafeEmboldenScratchPen::with_safeguard(
                ZenoPen::default(),
                &mut reused_scratch,
                params,
                ppem,
                eff_w,
                safeguard,
            );
            og.draw(DrawSettings::unhinted(Size::new(ppem), &loc), &mut emb_reused)
                .unwrap();
            let (pen_reused, d_reused) = emb_reused.finish();
            let bm_reused = rasterize_commands(&pen_reused.commands, 0.0, &mut zscratch, &mut buf);

            // 2. Fresh scratch
            let mut fresh_scratch = ClearstemScratch::new();
            let mut emb_fresh = SafeEmboldenScratchPen::with_safeguard(
                ZenoPen::default(),
                &mut fresh_scratch,
                params,
                ppem,
                eff_w,
                safeguard,
            );
            og.draw(DrawSettings::unhinted(Size::new(ppem), &loc), &mut emb_fresh)
                .unwrap();
            let (pen_fresh, d_fresh) = emb_fresh.finish();
            let bm_fresh = rasterize_commands(&pen_fresh.commands, 0.0, &mut zscratch, &mut buf);

            assert_eq!(d_reused, d_fresh, "darkening mismatch for '{ch}' @ {ppem}");
            assert_eq!(
                pen_reused.commands, pen_fresh.commands,
                "outline commands mismatch (stale scratch state) for '{ch}' @ {ppem}"
            );
            assert_eq!(bm_reused, bm_fresh);

            // 3. When safeguarded, must ALSO be bit-exact vs allocating SafeEmboldenPen
            if safeguard {
                let mut emb_alloc =
                    SafeEmboldenPen::new(ZenoPen::default(), params, ppem, eff_w);
                og.draw(DrawSettings::unhinted(Size::new(ppem), &loc), &mut emb_alloc)
                    .unwrap();
                let (pen_alloc, d_alloc) = emb_alloc.finish();
                let bm_alloc =
                    rasterize_commands(&pen_alloc.commands, 0.0, &mut zscratch, &mut buf);

                assert_eq!(d_reused, d_alloc);
                assert_eq!(pen_reused.commands, pen_alloc.commands);
                assert_eq!(bitmap_diff_pixels(&bm_reused, &bm_alloc), 0);
            }
        }

        // Also test synthetic degenerate contours into the SAME reused scratch!
        let run_degen = |scratch: &mut ClearstemScratch| -> ZenoPen {
            let mut pen =
                SafeEmboldenScratchPen::new(ZenoPen::default(), scratch, params, 14.0, 400.0);
            // Single-point unclosed contour
            pen.move_to(5.0, 5.0);
            // Double close (empty contour)
            pen.close();
            pen.close();
            // Zero-area collinear segment
            pen.move_to(1.0, 1.0);
            pen.line_to(1.0, 1.0);
            pen.line_to(4.0, 1.0);
            pen.close();
            // Valid unclosed triangle (no trailing close)
            pen.move_to(0.0, 0.0);
            pen.line_to(10.0, 0.0);
            pen.line_to(5.0, 8.0);
            let (inner, _) = pen.finish();
            inner
        };

        let out_reused = run_degen(&mut reused_scratch);
        let mut fresh = ClearstemScratch::new();
        let out_fresh = run_degen(&mut fresh);
        assert_eq!(out_reused.commands, out_fresh.commands);

        // Compare against allocating SafeEmboldenPen on exact same degenerate contour sequence
        let mut alloc_pen = SafeEmboldenPen::new(ZenoPen::default(), params, 14.0, 400.0);
        alloc_pen.move_to(5.0, 5.0);
        alloc_pen.close();
        alloc_pen.close();
        alloc_pen.move_to(1.0, 1.0);
        alloc_pen.line_to(1.0, 1.0);
        alloc_pen.line_to(4.0, 1.0);
        alloc_pen.close();
        alloc_pen.move_to(0.0, 0.0);
        alloc_pen.line_to(10.0, 0.0);
        alloc_pen.line_to(5.0, 8.0);
        let (out_alloc, _) = alloc_pen.finish();
        assert_eq!(out_reused.commands, out_alloc.commands);
    }

    #[test]
    fn reusable_scratch_performs_zero_reallocations_after_warmup() {
        let bytes = load_font(INTER_PATH);
        let font = FontRef::from_index(&bytes, 0).unwrap();
        let loc = font.axes().location([(Tag::new(b"wght"), 400.0)]);
        let outlines = font.outline_glyphs();
        let eff_w = weight_from_font(&font, loc.coords());
        let params = DarkeningParams::DEFAULT;

        let chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789@#%&";
        let gids: Vec<GlyphId> = chars.chars().filter_map(|c| font.charmap().map(c)).collect();
        assert!(gids.len() >= 50);

        let mut scratch = ClearstemScratch::new();
        let mut pen = ZenoPen::default();

        // Warm-up pass over all glyphs
        for &gid in &gids {
            pen.clear();
            let mut emb =
                SafeEmboldenScratchPen::new(core::mem::take(&mut pen), &mut scratch, params, 14.0, eff_w);
            outlines
                .get(gid)
                .unwrap()
                .draw(DrawSettings::unhinted(Size::new(14.0), &loc), &mut emb)
                .unwrap();
            let (inner, _) = emb.finish();
            pen = inner;
        }

        let caps_before = scratch.capacities();
        let ptrs_before = scratch.buffer_ptrs();
        assert!(caps_before.0 > 0 && caps_before.1 > 0 && caps_before.2 > 0 && caps_before.3 > 0);

        // Steady-state loop: 10 rounds x 66 glyphs = 660 darkened glyph draws -> ZERO reallocations!
        for round in 0..10 {
            let ppem = 10.0 + (round as f32) * 1.5;
            for &gid in &gids {
                pen.clear();
                let mut emb = SafeEmboldenScratchPen::new(
                    core::mem::take(&mut pen),
                    &mut scratch,
                    params,
                    ppem,
                    eff_w,
                );
                outlines
                    .get(gid)
                    .unwrap()
                    .draw(DrawSettings::unhinted(Size::new(ppem), &loc), &mut emb)
                    .unwrap();
                let (inner, _) = emb.finish();
                pen = inner;
            }
        }

        assert_eq!(scratch.capacities(), caps_before, "scratch capacities grew after warmup");
        assert_eq!(scratch.buffer_ptrs(), ptrs_before, "scratch backing pointers moved after warmup");
    }

    #[test]
    fn cache_key_distinguishes_size_bits_and_full_2d_subpixel_grid() {
        let bytes = load_font(INTER_PATH);
        let font = FontRef::from_index(&bytes, 0).unwrap();
        let loc = font.axes().location([(Tag::new(b"wght"), 400.0)]);
        let gid = font.charmap().map('R').unwrap();

        let mut cache = GlyphCache::new();
        // Fractional sizes (12.0, 12.25, 12.5, 14.0) must never collide
        let mut size_bms = Vec::new();
        for &ppem in &[12.0f32, 12.25, 12.5, 14.0] {
            let spec = GlyphRenderSpec {
                font_id: 42,
                glyph_id: gid,
                ppem,
                phase_x: 0.0,
                phase_y: 0.0,
                optical_comp_enabled: true,
                safeguard_enabled: true,
                darkening_params: DarkeningParams::DEFAULT,
            };
            size_bms.push(cache.get_or_render(&font, &loc, spec).unwrap());
        }
        assert_eq!(cache.len(), 4);
        assert!(bitmap_diff_pixels(&size_bms[0], &size_bms[2]) > 0);
        assert!(bitmap_diff_pixels(&size_bms[0], &size_bms[3]) > 0);

        // Full 4x4 subpixel phase grid (16 unique keys) at 14.0 ppem
        let phases = [0.0f32, 0.25, 0.50, 0.75];
        let mut grid_bms = Vec::new();
        for &px in &phases {
            for &py in &phases {
                let spec = GlyphRenderSpec {
                    font_id: 43,
                    glyph_id: gid,
                    ppem: 14.0,
                    phase_x: px,
                    phase_y: py,
                    optical_comp_enabled: true,
                    safeguard_enabled: true,
                    darkening_params: DarkeningParams::DEFAULT,
                };
                grid_bms.push(cache.get_or_render(&font, &loc, spec).unwrap());
            }
        }
        assert_eq!(cache.len(), 4 + 16);
        assert_eq!(cache.misses, 20);
        // Re-querying all 16 entries must hit 100% and return bit-exact bitmaps
        let mut idx = 0;
        for &px in &phases {
            for &py in &phases {
                let spec = GlyphRenderSpec {
                    font_id: 43,
                    glyph_id: gid,
                    ppem: 14.0,
                    phase_x: px,
                    phase_y: py,
                    optical_comp_enabled: true,
                    safeguard_enabled: true,
                    darkening_params: DarkeningParams::DEFAULT,
                };
                let bm = cache.get_or_render(&font, &loc, spec).unwrap();
                assert_eq!(bm, grid_bms[idx]);
                idx += 1;
            }
        }
        assert_eq!(cache.hits, 16);
        assert_eq!(cache.misses, 20);
    }
}
