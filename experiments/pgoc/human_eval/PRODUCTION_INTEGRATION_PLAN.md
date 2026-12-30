# Clearstem Production Integration Plan (Pre-Evaluation Freeze)

**Status:** Both candidates — **Unified Auto (`PgocMode::Auto`)** and **Hardened AutoNeedV2 (`PgocMode::AutoNeedV2`)** — are **strictly frozen** pending public human visual evaluation. No `AutoNeedV3` development, no parameter tuning, and no external upstream patches (FreeType, Skia, Fontations, Chromium, Firefox) are submitted in this phase.

---

## 1. Product UX Contract: One Automatic Toggle

Production integration exposes **one single automatic Font Smoothing toggle** (`enabled: bool`, defaulting to the platform/compositor's shipping policy):

- **No** monitor/DPI hardware detection or hardcoded "Retina mode" branch.
- **No** universal pixel-width cutoff or display-scale preset.
- **No** mandatory end-user strength slider in standard UI (strength remains an internal constant `1.0` for the shipping candidate).
- **Automatic safe bypasses** remain purely font/glyph/pipeline intrinsic:
  - Color/emoji strikes (`COLR`, `CPAL`, `CBDT`, `sbix`, `SVG`), embedded bitmaps, `FT_LOAD_MONOCHROME` 1-bpp targets, and large display sizes where the continuous large-size taper naturally reaches zero (`>= 56 ppem`).
  - Both `Unified Auto` and `AutoNeedV2` share the **identical integration boundary** (`compensate_in_scratch` + `polish_grayscale_bitmap` / GPU coverage-polish pass), so selecting the winning candidate after human evaluation is a single enum choice.

---

## 2. Bounded Outline Geometry Cache Design

`AutoNeedV2` performs per-vertex exact spatial-grid DDA ray casting to measure local stroke width and local clearance. Because unhinted scalable outlines are invariant under uniform isotropic scaling, caching canonical em-space geometry eliminates repeated ray analysis when the same glyph is rendered across multiple sizes or DPI scales (e.g., 14 px -> 24 px -> 36 px zoom, multi-monitor drag, browser pinch-zoom).

### 2.1 Explicit Byte Memory Budget (Not Entry Count)

Entry-count caps are unsafe for multilingual typography: a Latin `l` has ~4 vertices (~120 B), whereas dense CJK kanji (`鬱`, `鷹`, `讀`) have 11–15 contours and ~280–450 vertices (~4–6 KiB) — a **30–50x** memory variance per entry.

| Parameter | Default | Configurable Range | Rationale |
|---|---:|---:|---|
| `max_budget_bytes` | **2 MiB** (`2,097,152 B`) | `0 B` (disabled) .. `16 MiB` | Holds ~2,500 Latin glyphs or ~450 dense CJK glyphs with deterministic worst-case RAM |
| `max_entry_bytes` | **8 KiB** (`<= 512` vertices) | `4 KiB` .. `16 KiB` | Prevents pathological icon/map/ornamental outlines from evicting hundreds of normal text glyphs; oversized glyphs bypass cache and compute on demand |
| `shards` | **16 shards** (`128 KiB/shard`) | `1` (single-thread) .. `32` | Eliminates lock contention across concurrent rasterizer threads |
| `canonical_ppem` | **64.0 ppem** (or raw `units_per_em`) | Fixed | Keeps spatial grid & DDA arithmetic well-conditioned; runtime scales cached `local_w_em` and `clearance_em` linearly by `ppem / canonical_ppem` |

### 2.2 Compact Entry Layout & Exact Byte Accounting

```rust
#[repr(C)]
#[derive(Copy, Clone)]
pub struct CachedVertexMetrics {
    pub local_w_em_q8: u16,     // local stroke width in canonical em * 256 (0..255.99)
    pub clearance_em_q8: u16,   // local opposite-contour clearance * 256
    pub normal_x_q14: i16,      // quantized unit outward normal X
    pub normal_y_q14: i16,      // quantized unit outward normal Y
    pub feature_flags: u8,      // acute corner / open aperture / detached feature bits
    pub _pad: u8,
} // 10 bytes per vertex (aligned to 12 bytes -> 300 verts = 3.6 KiB)

pub struct CachedOutlineGeom {
    pub bbox_em: [f32; 4],            // canonical em-space [min_x, min_y, max_x, max_y]
    pub global_stem_em: f32,
    pub contour_count: u16,
    pub vertices: Box<[CachedVertexMetrics]>,
    pub exact_bytes: u32,             // exact heap + struct + index overhead charged to budget
}
```

Every insert charges `entry.exact_bytes` against `shard.used_bytes`; every eviction subtracts the exact same value. `shard.used_bytes <= shard.budget_bytes` is a hard invariant maintained on every mutation.

### 2.3 Eviction Policy: Size-Weighted Segmented LRU (2-Queue)

Each shard maintains two intrusive doubly-linked lists (O(1) lookup, promotion, and eviction):

1. **Probationary queue (25% of shard byte budget):** Newly inserted entries enter here. A one-off scroll through rare CJK glyphs or a single web page churns only the probationary queue without displacing hot UI/body glyphs.
2. **Protected queue (75% of shard byte budget):** A cache hit in Probation promotes the entry to Protected MRU. If Protected exceeds 75% of the shard budget, its LRU tail demotes to Probation MRU.
3. **Byte-bounded eviction:** Before inserting `entry.exact_bytes`, evict from Probation LRU (falling back to Protected LRU if Probation is empty) until `used_bytes + entry.exact_bytes <= shard_budget`.

### 2.4 Cache Key & Strict Invalidation Matrix

```rust
#[derive(Hash, Eq, PartialEq, Clone)]
pub struct GeomCacheKey {
    pub font_face_id: u64,            // stable per-typeface ID
    pub face_generation: u64,         // monotonic epoch incremented on reload/drop
    pub glyph_id: u32,
    pub synthetic_flags: u8,          // faux-bold / faux-oblique bits
    pub var_coords: SmallVec<[i16; 4]>, // exact normalized F2Dot14 variation coords (no hash collision risk)
}
```

| Condition | Cache Behavior | Reason |
|---|---|---|
| Uniform isotropic size change (`14 -> 24 -> 36 ppem`, DPR `1x -> 2x`) | **HIT (reuse)** | Unhinted outline widths & clearances scale strictly linearly with `ppem` |
| Pure 2D rotation, 90 deg flip, Y-up/Y-down, subpixel `(dx, dy)` shift | **HIT (reuse)** | Em-space local widths/clearances are rigid-motion invariant; transform applied post-lookup |
| Variable font axis change (`wght`, `wdth`, `opsz`, `GRAD`, `slnt`) | **Separate key** | Exact normalized F2Dot14 `var_coords` in key (automatic optical sizing `opsz` naturally gets its own key) |
| Hinting active (TrueType bytecode, CFF auto-hinter, `FT_LOAD_TARGET_NORMAL`) | **BYPASS** | Hinting alters outline vertex positions non-linearly per `ppem` |
| Anisotropic scale (`scale_x != scale_y`) or shear/skew transform | **BYPASS** | Non-uniform transforms distort perpendicular stroke widths & clearances non-isotropically |
| Font face unloaded (`FT_Done_Face`, `SkTypeface` drop) or memory pressure (`SkGraphics::PurgeFontCache`) | **EXPLICIT EVICT** | Call `evict_face(font_face_id)` or `purge_all()`; monotonic `face_generation` prevents stale reuse |

---

## 3. Lifecycle of the 64-Byte Authority Grid

`AutoNeedV2` produces an 8x8 spatial authority grid (`[u8; 64]`) during Stage 1 outline analysis so Stage 2 coverage polish applies local enhancement authority without reconstructing stroke widths from quantized bitmaps.

### 3.1 Self-Contained 81-Byte Value Payload

```rust
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClearstemAuthorityPayload {
    pub grid: [u8; 64],           // 8x8 row-major top-down spatial need map (0..=255)
    pub coverage_auth: u8,        // global Stage 2 authority cap (0..=255)
    pub flags: u8,                // bit 0: has_grid, bit 1: continuous_bbox_valid
    pub _reserved: [u8; 2],
    pub outline_bbox_px: [f32; 4], // post-transform device-space [min_x, min_y, max_x, max_y]
} // 84 bytes total (4-byte aligned, Copy + Send + Sync, zero heap allocation)
```

### 3.2 Pipeline Survival Guarantees

1. **Deferred Rasterization:**
   - Outline extraction + Stage 1 compensation writes `ClearstemAuthorityPayload` into the glyph's sidecar metadata (`FT_GlyphSlot` internal extension, `SkGlyph` auxiliary slot, or GPU atlas tile descriptor).
   - Because the payload is plain `Copy` value data (84 bytes), it safely outlives `PgocScratch`, survives queueing across worker threads, and travels directly into delayed CPU `FT_Render_Glyph` / `SkScalerContext::generateImage` or a deferred WebGPU/Graphite compute shader pass.
2. **Path-Only Glyph Extraction (`SkFont::getPath`, PDF/SVG export, stroked text):**
   - Callers requesting only vector outlines consume the Stage 1 compensated outline and ignore `ClearstemAuthorityPayload` (zero leaked state).
   - Callers requesting stroked paths or even-odd fills should bypass optical compensation (see Section 5).
3. **Arbitrary Transforms (Rotation, Reflection, Y-Up vs Y-Down, Subpixel Shifts):**
   - **Rule:** Splat the 8x8 grid in **post-transform device space** (after applying the 2x2 glyph transform matrix `M` — including rotation, mirror, and Y-axis orientation — to the compensated outline vertices), recording the exact post-transform `outline_bbox_px`.
   - Subpixel translation `(dx, dy)` shifts both the rasterized outline and `outline_bbox_px` identically (`[min_x + dx, min_y + dy, max_x + dx, max_y + dy]`), guaranteeing the 8x8 grid stays locked to the rotated/shifted glyph frame without ever needing an inverse matrix in Stage 2.
4. **Concurrent Rendering:**
   - `PgocScratch` is strictly thread-local (`thread_local!` or per-`SkScalerContext` instance) — never shared across threads.
   - `Arc<CachedOutlineGeom>` is immutable once inserted into a cache shard.
   - `ClearstemAuthorityPayload` is copied by value into each glyph raster job (`Send + Sync`, zero locks during Stage 2).

---

## 4. Quantitative Audit: Phase-Dependent Authority-Grid Mapping

### 4.1 The Question

Frozen `AutoNeedV2` maps the 8x8 `local_need_grid` onto the rasterized bitmap by scanning the bitmap's tight **ink bounding box** (`cov > 0`, integer pixel bounds `[bx0..=bx1, by0..=by1]`). As a glyph shifts across 16 fractional subpixel phases (`dx, dy in {0.00, 0.25, 0.50, 0.75}`), the integer ink bounding box can expand or contract by `+-1 px`, slightly shifting the `(u, v)` coordinates at which the 8x8 grid is sampled.

To measure the exact impact without modifying frozen `AutoNeedV2`, `rust/clearstem/examples/public_eval_prep.rs` (Part B, output in [phase_grid_mapping_audit.csv](file:///tmp/clearstem-release-prep/experiments/pgoc/human_eval/phase_grid_mapping_audit.csv)) compared frozen tight-`ink_bbox` mapping against exact continuous `outline_bbox` mapping across all 16 subpixel phases on 7 representative font/size suites:

| Suite | ppem | Glyphs | Glyphs with `+-1 px` Ink-BBox Span Jump | Max Grid Coord Shift | Max Single-Pixel Coverage Diff | Mean Edge-Pixel Diff | 16-Phase Ink CV (Frozen `ink_bbox`) | 16-Phase Ink CV (Continuous `outline_bbox`) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Inter Regular | 14 | 9 | 44.4% | 0.578 cells | 6 / 255 | 0.195 / 255 | 0.277% | 0.276% |
| Inter Regular | 24 | 9 | 88.9% | 0.340 cells | 4 / 255 | 0.116 / 255 | 0.132% | 0.131% |
| Inter Thin 200 | 24 | 9 | 100.0% | 0.367 cells | 2 / 255 | 0.058 / 255 | 0.324% | 0.328% |
| Source Serif 4 | 14 | 8 | 87.5% | 0.537 cells | 1 / 255 | 0.080 / 255 | 0.167% | 0.167% |
| Source Serif 4 | 24 | 8 | 100.0% | 0.309 cells | 5 / 255 | 0.227 / 255 | 0.194% | 0.171% |
| Dense CJK Serif | 14 | 5 | 40.0% | 0.275 cells | 1 / 255 | 0.017 / 255 | 0.034% | 0.034% |
| Dense CJK Serif | 24 | 5 | 100.0% | 0.163 cells | 2 / 255 | 0.076 / 255 | 0.063% | 0.065% |

### 4.2 Conclusions

1. **The ink-bbox jump is real and ubiquitous:** `40%–100%` of glyphs exhibit a `+-1 px` span jump across fractional subpixel phases, shifting normalized grid lookup coordinates by up to **`0.58` cells** at 14 ppem (`0.31–0.37` cells at 24 ppem).
2. **Its perceptual effect in frozen `AutoNeedV2` is negligible:** Because the 8x8 authority grid is spatially smooth, bilinearly interpolated, and modulated by the `gv`/`gc` coverage gates, the actual pixel-level difference averages only **`0.02–0.23 / 255`** (worst-case `6 / 255` = `2.4%` on a single edge pixel), and 16-phase ink CV differs by `<= 0.023` percentage points. Thus **frozen `AutoNeedV2` is completely valid for human evaluation without touching the frozen algorithm.**
3. **Production upgrade (post-evaluation):** Storing `outline_bbox_px: [f32; 4]` inside `ClearstemAuthorityPayload` (16 bytes) and mapping Stage 2 against `[min_x + dx, max_x + dx, min_y + dy, max_y + dy]` simultaneously:
   - eliminates the Stage 2 `O(W * H)` ink-bbox pre-scan,
   - guarantees exact subpixel phase invariance of grid lookup (and reduces Source Serif 24 px 16-phase CV from `0.194%` -> `0.171%`), and
   - prevents edge cases where a faint detached diacritic or hairline flips between `cov = 0` and `cov = 1` across phases.

---

## 5. Remaining CJK Counter Preservation & Contour Self-Intersection Limitations

Measured across all 15 extreme dense CJK Serif kanji (`鬱 響 鷹 龍 鑿 灣 讀 驚 警 議 護 讓 鑑 魔 鶴`, Noto Serif CJK JP) in `public_eval_prep.rs` (Part C, full CSV at [cjk_limitations_detail.csv](file:///tmp/clearstem-release-prep/experiments/pgoc/human_eval/cjk_limitations_detail.csv)):

### 5.1 Aggregate Summary (15 Extreme Dense Kanji)

| Size | Metric | Stock | Unified Auto (Frozen) | AutoNeedV2 (Frozen) |
|---|---|---:|---:|---:|
| **14 ppem (1x)** | Mean counter retention vs Stock | 100.0% | **88.8%** | 81.9% |
| **14 ppem (1x)** | Total self-intersections (across 15 kanji) | 0 | 65 (11/15 glyphs) | **28** (7/15 glyphs, **-57%**) |
| **24 ppem (2x)** | Mean counter retention vs Stock | 100.0% | 93.7% | **94.2%** |
| **24 ppem (2x)** | Total self-intersections (across 15 kanji) | 0 | 48 (9/15 glyphs) | **21** (5/15 glyphs, **-56%**) |

### 5.2 Per-Glyph Breakdown of Worst-Case Dense Kanji

| Kanji | Contours | 14 ppem Counters (`Auto` / `V2`) | 14 ppem Isects (`Stock` / `Auto` / `V2`) | 24 ppem Counters (`Auto` / `V2`) | 24 ppem Isects (`Stock` / `Auto` / `V2`) |
|---|---:|---:|---:|---:|---:|
| `鬱` | 11 | 86.3% / 75.3% | 0 / 17 / **11** | 88.6% / **94.0%** | 0 / 14 / **10** |
| `鷹` | 13 | 77.8% / 63.3% | 0 / 6 / **0** | 90.2% / **97.5%** | 0 / 6 / **0** |
| `鑿` | 7 | 88.2% / 82.9% | 0 / 7 / **4** | 93.3% / **94.8%** | 0 / 9 / **3** |
| `灣` | 13 | 87.5% / 75.0% | 0 / 6 / **2** | 93.3% / **95.3%** | 0 / 2 / **0** |
| `讓` | 13 | 91.2% / 83.8% | 0 / 6 / 6 | 97.8% / 97.8% | 0 / 6 / **4** |
| `響` | 11 | 81.0% / 79.7% | 0 / 3 / **2** | 96.2% / 91.8% | 0 / 2 / 2 |
| `魔` | 8 | 95.9% / 93.2% | 0 / 4 / **2** | 81.0% / **84.5%** | 0 / 4 / **2** |
| `讀` | 15 | 92.5% / 90.0% | 0 / 4 / **0** | 95.7% / 94.6% | 0 / 4 / **0** |

### 5.3 Honest Engineering Diagnosis & Constraints

1. **Why 14 ppem `AutoNeedV2` compresses counters more than `Auto` on a few extreme kanji (`鬱`, `鷹`, `灣`, `警`):** At 14 ppem, almost every horizontal serif bar inside a 25–29 stroke kanji is `0.4–0.7 px` wide — so local need is legitimately high (~1.0), whereas `Auto`'s global density/stem damper attenuates the whole glyph more aggressively. At 24 ppem (Retina 2x), the opposite holds: `AutoNeedV2` preserves counters **better** than `Auto` (`94.2%` vs `93.7%`, with `鬱` `94.0%` vs `88.6%` and `鷹` `97.5%` vs `90.2%`). Native Japanese & Chinese reader evaluation at both 14 px and 24 px will tell us whether 14 px `AutoNeedV2` feels richer/more legible or overly tight.
2. **Why residual self-intersections remain on `鬱`, `讓`, `鑿`, `響`, `魔`:** Even with post-smoothing clearance clamping and acute-corner safeguards, closely spaced serif brush flares and concave notches (`< 0.25 px` edge segments) can fold over adjacent short segments when offset normals disagree.
3. **Rasterizer Fill-Rule Requirement:** Standard **non-zero winding** rasterizers (`FreeType` smooth, `Skia` AA, `Vello`) fill tiny local loop folds identically to the intended silhouette without holes. **Even-odd fill rules, vector path stroking, and exact SDF/MSDF glyph generators** would exhibit small pinholes at self-intersecting vertices and MUST either bypass optical compensation or run a post-evaluation local edge-flip guard (clamping any vertex move that reverses an incident segment's dot product with its original direction).

---

## 6. FreeType and Skia / Fontations Integration Plan

*(Architecture blueprint only — zero external upstream patches submitted prior to human evaluation.)*

### 6.1 FreeType (`freetype2`)

```
FT_Load_Glyph(face, gid, load_flags)
  ├─ Guard: skip if !library->optical_smoothing
  │        || hinted (!NO_HINTING && hinter ran)
  │        || MONOCHROME || bitmap/color strike
  │        || non-uniform transform matrix
  ├─ Stage 1: clearstem_ft_compensate_outline(
  │             &slot->outline, ppem, cache_key,
  │             &library->geom_cache, &tls_scratch,
  │             &slot->internal->clearstem_payload)
  └─ (Outline updated in 26.6 fixed-point; 84-byte payload saved on slot)

FT_Render_Glyph(slot, FT_RENDER_MODE_NORMAL)
  ├─ Standard FreeType ftgrays smooth rasterization (non-zero winding)
  └─ Stage 2: if slot->internal->clearstem_payload.coverage_auth > 0
       clearstem_ft_polish_bitmap(&slot->bitmap, &slot->internal->clearstem_payload)
```

- **Public API surface (minimal, opt-in):**
  - `FT_Library_SetOpticalSmoothing(FT_Library library, FT_Bool enabled)` (single automatic toggle)
  - `FT_Library_SetOpticalCacheBudget(FT_Library library, FT_ULong max_bytes)` (default 2 MiB; `0` disables cache)
  - Per-call override flag `FT_LOAD_NO_OPTICAL_SMOOTHING` for callers that need exact unmodified vectors (PDF export, vector stroking, SDF).
- **Memory & thread safety:** `geom_cache` is owned by `FT_Library` (16-shard bounded cache, cleaned up in `FT_Done_FreeType`; face entries purged in `FT_Done_Face`); `PgocScratch` is thread-local.
- **No-std / C ABI:** Expose a tiny `clearstem-c` staticlib (`~45 KiB` stripped) with zero panics across FFI (`catch_unwind` / fallible `i32` status codes).

### 6.2 Skia / Fontations (`third_party/skia/src/ports/fontations/`)

Because Skia's modern `Fontations` backend is already implemented in Rust (`skrifa` + `read-fonts` + `cxx` bridge in `src/ports/fontations/src/ffi.rs`), Clearstem integrates **natively in Rust** with zero C-struct translation:

```
SkScalerContext_Fontations::generateMetrics / generatePath / generateImage
  ├─ Gate: fRec.fFlags & SkScalerContext::kFontSmoothing_Flag  (single automatic toggle)
  │        && !hinted && !isColor && !isAnisotropicOrShear
  ├─ Rust FFI (bridge.rs):
  │    1. Lookup/populate Arc<CachedOutlineGeom> in shared 2 MiB BoundedGeomCache
  │       (keyed by typeface_id, generation, gid, normalized_coords)
  │    2. Run Stage 1 compensate_in_scratch() using TLS PgocScratch
  │    3. Replay compensated commands into SkPathBuilder AND return 84-byte
  │       ClearstemAuthorityPayload alongside glyph metrics
  ├─ CPU Rasterization (generateImage):
  │    - Standard Skia non-zero AA rasterizer -> A8 mask
  │    - Stage 2 clearstem::polish_grayscale_bitmap() using ClearstemAuthorityPayload
  └─ GPU Rasterization (Graphite / Ganesh / Vello):
       - Upload 84-byte payload (or quantized 8x8 tile + auth) with atlas tile job
       - Run existing Clearstem WGSL/SkSL coverage-polish compute/fragment pass
```

- **Cache lifecycle hook:** Wire `clearstem_cache.purge_all()` directly into `SkGraphics::PurgeFontCache()` and `evict_face(id)` into `SkTypeface_Fontations::~SkTypeface_Fontations()`.
- **Subpixel positioning & transforms:** `SkScalerContextRec` provides the exact 2x2 glyph matrix and fractional subpixel shift `(subX, subY)`. Post-transform device-space grid splatting + continuous `outline_bbox_px` guarantees identical output across CPU Skia, Graphite GPU, and Vello/WebGPU.
- **Upstream staging sequence (ONLY after human evaluation concludes):**
  1. Confirm winning candidate (`Unified Auto` vs `AutoNeedV2` vs `Stock`) from blinded human study.
  2. Apply the post-evaluation production cleanups (continuous `outline_bbox_px` grid mapping; optional 14 px CJK edge-flip guard if `AutoNeedV2` wins).
  3. Land behind an off-by-default runtime flag in Skia/Fontations (`SkFontHinting` / `SkFont::Edging` companion flag) and FreeType, with bit-exact parity tests across Linux, macOS, and Windows.
