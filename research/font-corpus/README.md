# Generalized Font Rasterization Diagnostic Suite (`69` Faces, `13` Writing Systems)

A reproducible FreeType benchmark evaluating **69 font faces and variable-weight instances** across **13 writing systems** (Latin Sans/Serif/Mono, Cyrillic, Greek, Arabic, Hebrew, Devanagari, Bengali, Gujarati, Tamil, Thai, Armenian, Georgian, and CJK JP/SC/KR/TC), comparing four FreeType rendering paths:

- **`native`**: `FT_LOAD_DEFAULT` (TrueType bytecode VM on hinted TTF, autofitter fallback on unhinted TTF, Adobe CFF engine on OTF)
- **`autohint`**: `FT_LOAD_FORCE_AUTOHINT | FT_LOAD_TARGET_LIGHT`
- **`hintless`**: `FT_LOAD_NO_HINTING` (unmodified outlines)
- **`clearstem`**: `FT_LOAD_NO_HINTING` + `truetype:no-stem-darkening=0` / `cff:no-stem-darkening=0`

## Six Measured Dimensions

1. **Normalized ink density stability (`8–32 ppem`):** `norm_ink = ink / ppem²` mean and variation across 10 script-representative glyphs per face.
2. **Abrupt size-step transitions (`8–32 ppem`):** Maximum single-ppem relative jump (`max_step_pct`) and count of faces with `≥ 10%` cliffs.
3. **Counter closure at small sizes (`10, 12, 14 ppem`):** Exterior BFS flood-fill (`coverage < 128`) counting preserved open interior holes and open-counter pixel area ratio relative to hintless outlines.
4. **Glyph metric consistency (`10–24 ppem`):** Max advance-width drift vs. true `linearHoriAdvance` (`adv_drift_max_pct`) and CBox-vs-bitmap clipping check across all `69 × 25 × 10 = 17,250` glyphs per mode.
5. **Fractional subpixel positioning sensitivity (`14 ppem`):** Effective contrast energy `E = sum(α²) / sum(α)` peak-to-trough swing (`%`) across subpixel phases `dx ∈ {0.00, 0.25, 0.50, 0.75 px}` (quantifies phase-dependent contrast shimmer when thin vertical stems straddle pixel boundaries).
6. **Uncached rasterization performance (`14 ppem`):** Median `CLOCK_MONOTONIC` load+render time (`µs/glyph`, `1,200` calls per face per mode).

---

## Aggregate Results (`FreeType 2.15.0`, Linux `x86_64`)

Full per-face and per-ppem datasets: [`results/corpus_summary.csv`](results/corpus_summary.csv) (`276` rows) and [`results/corpus_ppem.csv`](results/corpus_ppem.csv) (`1,725` rows).

### All `69` Faces (`39` Hinted TT, `12` Unhinted TT, `18` CFF/OTF)

| Mode | Median Max Step (`8–32`) | Faces w/ `≥10%` Cliff | Open Counters @ `12 ppem` | Median Adv. Drift (`10–24`) | CBox Clips (`17,250` glyphs) | Subpixel Contrast Swing (`14 ppem`) | Median Uncached Speed (`14 ppem`) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **`native`** | `10.07%` | **`35 / 69` (`50.7%`)** | `96.0%` | `8.72%` | `0` | `7.91%` | `4.62 µs/glyph` |
| **`autohint`** | `11.10%` | **`49 / 69` (`71.0%`)** | `99.8%` | `8.23%` | `0` | `4.22%` | `2.47 µs/glyph` |
| **`hintless`** | `0.48%` | **`0 / 69`** | `100.0%` | `0.12%` | `0` | `6.51%` | `0.76 µs/glyph` |
| **`clearstem`** | `6.36%`* | **`0 / 69`** | `99.2%` | `0.12%` | `0` | **`3.38%`** | **`1.53 µs/glyph`** |

*\*In `clearstem`, `max_step_pct` reflects the intentional downward optical-darkening taper at `8 → 9 ppem` (worst `8.02%`), not an abrupt upward weight snap.*

### Breakdown by Font Format & Script Group

| Subset | Native `≥10%` Cliffs | Clearstem `≥10%` Cliffs | Native Subpixel Swing | Clearstem Subpixel Swing | Native Speed (`µs/gl`) | Clearstem Speed (`µs/gl`) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| **Hinted TrueType (`n=39`)** | `23 / 39` | `0 / 39` | `8.01%` | **`3.37%`** (`2.4×` lower) | `6.26` | **`1.30`** (`4.8×` faster) |
| **Unhinted TrueType (`n=12`)** | `12 / 12` | `0 / 12` | `8.89%` | **`4.14%`** (`2.1×` lower) | `1.97` | **`1.64`** (`1.2×` faster) |
| **CFF / OTF (`n=18`)** | `0 / 18` | `0 / 18` | `5.75%` | **`3.40%`** (`1.7×` lower) | `2.72` | `3.05` (`0.9×`) |
| **Complex Scripts (`n=15`)** *(Arabic/Hebrew/Indic/Thai)* | `4 / 15` | `0 / 15` | `8.30%` | **`3.32%`** (`2.5×` lower) | `7.31` | **`1.34`** (`5.5×` faster) |
| **CJK (`n=8`)** *(JP/SC/KR/TC)* | `0 / 8` | `0 / 8` | `4.84%` | **`2.48%`** (`2.0×` lower) | `3.30` | `3.80` (`0.9×`) |

![Corpus Cliffs and Rasterization Speed](results/corpus_cliffs_and_perf.png)

![Fractional Subpixel Contrast Shimmer and Counter Preservation](results/corpus_subpixel_and_counters.png)

---

## Key Engineering Insights & Data-Driven Tuning Findings

1. **Hinting cliffs are widespread, not unique to IBM Plex Sans:** Half of the tested corpus (`35 / 69`) under `native` hinting and `71%` (`49 / 69`) under `autohint` exhibit `≥ 10%` single-ppem normalized ink jumps — including `Inter Variable TTF (wght=200)` (`22.4%` @ `13 → 14 ppem`), `IBM Plex Sans Regular` (`20.8%` @ `22 → 23 ppem`), `Noto Serif Devanagari` (`14.3%` @ `26 → 27 ppem`), `Adwaita Sans` / `Inter Variable` (`13.6–13.9%` @ `8–9 ppem`), and `Noto Sans Bold/Black` (`12.3–12.7%`). Both `hintless` and `clearstem` reduce `≥ 10%` cliffs to **`0 / 69`**.
2. **Adaptive stem darkening cuts fractional-positioning contrast shimmer in half:** Stock `hintless` rendering preserves exact normalized weight (`0.48%` max step) and advance widths (`0.12%` drift), **but thin `~1 px` stems still suffer `6.51%` median contrast swing (`7.91%` on hinted TT)** as glyphs shift across `dx = 0.00..0.75 px`. Widening thin stems with Clearstem lowers subpixel contrast shimmer to **`3.38%` (`1.34%` CV) — lower than all three other modes** (`2.3×` lower than native hinting, `1.9×` lower than stock hintless).
3. **Clearstem is `3.0×–5.5×` faster than native hinting on hinted TrueType & Complex scripts:** Skipping the TrueType bytecode VM saves far more time (`6.26 → 0.61 µs/glyph`) than outline emboldening adds (`+0.69 µs/glyph`), yielding `1.30 µs/glyph` overall on hinted TrueType (`4.8×` faster than native) and `1.34 µs/glyph` on Arabic/Hebrew/Indic/Thai (`5.5×` faster than native).
4. **Honest audit — 3 small-size counter-closure edge cases identified for future curve tuning:** Overall counter preservation at `12 ppem` is `99.2%` (`clearstem`) vs. `96.0%` (`native`), and `0` CBox clips occurred across `17,250` glyphs. However, three heavy faces (`weight ≥ 700`) still lost some interior counters at `10–12 ppem`:
   - `Noto Sans Arabic Bold` (`TrueType`, `w=700`): `20%` @ `10 ppem`, `75%` @ `12 ppem` (`area ratio = 0.50`), `100%` @ `14 ppem`
   - `Noto Sans CJK JP Bold` (`CFF`, `w=700`, upstream FreeType CFF darkening): `83.3%` @ `12–14 ppem` (`area ratio = 0.75`)
   - `Noto Sans Black` (`TrueType`, `w=900`): `71.4%` @ `10 ppem`, `87.5%` @ `12 ppem` (`area ratio = 0.82`), `100%` @ `14 ppem`
   - *Actionable takeaway:* Clamping TrueType stem darkening more aggressively toward `0` once `usWeightClass ≥ 700` (especially at `≤ 12 ppem` for small-counter Arabic/heavy Latin glyphs) is a concrete data-driven refinement for v2.2.

---

## Reproducing Locally

```bash
cd research/font-corpus
./run_corpus.sh
```

To target a local uninstalled FreeType build:

```bash
CLEARSTEM_LD_LIBRARY_PATH=/path/to/ft-build ./run_corpus.sh
```
