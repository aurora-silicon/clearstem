# Upstream Comment Draft: `googlefonts/fontations` #1407 & #1493

> **Target issues:** [`googlefonts/fontations#1407`](https://github.com/googlefonts/fontations/issues/1407) (Stem darkening) and [`googlefonts/fontations#1493`](https://github.com/googlefonts/fontations/issues/1493) (CFF stem darkening)  
> **Status:** Ready for human review before posting; **not yet posted to GitHub.**

---

## Ready-to-Paste GitHub Comment (Concise)

We've prototyped an opt-in, `#![forbid(unsafe_code)]`, `no_std + alloc` stem-darkening stage against `skrifa 0.50.0` (zero new dependencies) with reusable caller-owned scratch buffers (`DarkenScratch`), and benchmarked it across **94 font faces** (69 development faces across 13 scripts + 25 strictly disjoint held-out unseen faces):

- **Throughput (`14 ppem`, uncached, Linux `x86_64`):** `5.81 µs/gl` (`skrifa` smooth hinted) vs. `1.21 µs/gl` (hintless) vs. `2.81 µs/gl` (allocating prototype) → **`2.03 µs/gl`** with `DarkenScratch` (**`2.86×`** faster than smooth hinting, `+0.82 µs/gl` over hintless, `0` steady-state reallocations, `0` diff pixels across `18,900` renders).
- **Held-out validation (`25` unseen faces, `0` path/SHA-256 overlap):**
  - Quarter-pixel coverage contrast variation (`14 ppem`, signal proxy): `6.39%` → **`4.53%`** (**`-29.2%`**)
  - Multi-hole counter preservation (`10 / 12 / 14 ppem`): **`100.0% / 98.9% / 99.5%`**
  - Ink-density cliffs (`8–32 ppem`) / exact CBox clips: **`0` / `0`**
  - Pixel-aligned opt-out (`Unbroken-Regular.ttf` @ `10 / 20 ppem`): **`0 / 0`** diff pixels when disabled
  - Glyph-cache / 2D subpixel-phase / scratch-reuse unit tests: **`9 / 9`** passing

**Design questions before proposing a PR:**
1. **Format scope (`#1493` vs `#1407`):** Prefer finishing CFF-native `cff::hint` `darken_y` first and layering a format-agnostic `glyf`+`cff` outline stage separately, or a single composable `OutlinePen` adapter?
2. **API shape:** Should stem darkening live on `DrawSettings` (with optional `&mut DarkenScratch`), or as a standalone `OutlinePen` wrapper in `skrifa::outline`?
3. **Tricky fonts:** Should `skrifa` suppress darkening automatically when `require_interpreter()` is true, or leave that to callers?

**Full prototype patch, RFC, benchmark harness, and raw CSV datasets:**
- RFC: [`RFC-skrifa-skia-optical-stem-compensation.md`](RFC-skrifa-skia-optical-stem-compensation.md)
- Patch (`skrifa 0.50.0`): [`patches/skrifa-stem-darkening-prototype.patch`](patches/skrifa-stem-darkening-prototype.patch)
- Benchmarks & held-out dataset: [`README.md`](README.md), [`results/heldout_validation.csv`](results/heldout_validation.csv), [`results/skrifa_scratch_bench.csv`](results/skrifa_scratch_bench.csv)
