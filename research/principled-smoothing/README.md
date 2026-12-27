# Clearstem — Principled, Display-Agnostic Font Smoothing

> *Respect the design. Compensate for the limitations of rasterization. Intervene only as much as necessary.*

This research track (`research/principled-smoothing`, isolated off `main` without altering any shipping presets or live desktop configuration) derives, implements, and audits a **principled, display-agnostic, resolution-aware, minimum-intervention font-smoothing algorithm** designed for long-term upstream adoption across FreeType, Fontations (`skrifa`), Cairo, GTK4, Qt6, Skia, and Fontconfig.

> [!IMPORTANT]
> **Methodological Audit Update ([`06-methodological-audit.md`](06-methodological-audit.md)):** After an independent source review identified fidelity bugs in v1 baseline reproductions (`A4_legacy_coretext` and `A5_pr13_macos_fit`) and missing experimental controls, we built an audited harness ([`harness/audit_harness.c`](harness/audit_harness.c)) and evaluated **16 factorial configurations** on a **brand-new, strictly unseen 24-face corpus** (`10–32 ppem`) with zero parameter retuning. All headline numbers below reflect the **audited results**; see [`06-methodological-audit.md`](06-methodological-audit.md) for every correction, glyph-level worst case, chromatic $\Delta E_{76}$ measurement, and exact parity verification.

---

## Audited Executive Summary (No Spin)

1. **Against shipping Clearstem (`A4_shipping_coretext`, exact TT darkening & `0/4096`-diff `SkMaskGamma(1.8, 0.25)` LUT; note CFF native parity is verified separately in PR #15), PGOC (`A6_pgoc_c2`) wins clearly on polarity, Retina tapering, and pixel-font safety:**
   - Cuts `WoB/BoW` polarity asymmetry from **`1.482` → `1.230`** on the unseen 24-face corpus (`10–32 ppem`), cuts composited 4-connected counter loss (predominantly threshold-dependent optical stroke breakage, NOT geometric plugging — see PR #15 split) from **`18.34%` → `11.37%`**, fixes Retina/display under-weighting (`20–28 ppem`: `0.955` vs `0.919`; `32 ppem`: `0.957` vs `0.904`), and achieves `8/8` byte-exact pixel-font preservation at integer multiples (`10/20/30 ppem`, vs `0/8` for `A4`).
   - Factorial attribution (`B8_pgoc_ship_lut`: `WoB/BoW = 1.525`, `HLoss = 19.23%`) proves that **most of `A6`'s polarity advantage over `A4` comes from replacing `SkMaskGamma(1.8, 0.25)` with `C2`**, while `G4` contributes the smooth Retina taper and counter protection. *(Note from PR #15 compositor audit: actual-background-dependent `C2` is NOT upstream-ready due to transparent-FBO halos and GPU readback requirements; only a cacheable 1D `C2_LUT` or standard sRGB/linear compositing fits existing compositor abstractions.)*
2. **Against actual PR #13 (`A5a_pr13_encoded`, real encoded-sRGB blending — fixing v1's buggy `A5b_pr13_linear`), results are mixed:**
   - Actual PR #13 does **not** have `2.18×` polarity asymmetry — its real `WoB/BoW` is **`1.232`** (tied with `A6`'s `1.230`), with lower shimmer (`PhCV = 0.87%` vs `1.50%`), higher sharpness (`0.556` vs `0.521`), and lower BoW hole loss (`0.89%` vs `11.37%`).
   - `A6_pgoc_c2` beats `A5a_pr13_encoded` on **design-weight fidelity** (`Ink/GT = 0.953` vs `A5a`'s systematic **`+12.7%` over-bolding**, `+23.6%` on Thin/ExtraLight, `+15.0%` at `32 ppem`), **open-counter shrinkage** (median `CArea = 1.00` vs `A5a`'s `0.93`), **`1×` vs `5×` glyph cache**, **chromatic/alpha compositing** (`Red/Green ΔE = 12.86` vs `18.90`; `50% alpha BoW ΔE = 5.29` vs `11.25`), and **pixel-font preservation** (`8/8` vs `0/8`).
3. **Against stock sRGB (`B1_stock_srgb` / `B2_stock_slight_srgb`), stock sRGB STILL wins on achromatic metrics alone:**
   - `B1/B2` achieve `Ink/GT = 0.971/0.990`, `WoB/BoW = 1.056/1.052`, `ShH = 0.551/0.599`, `HLoss = 0.00%/5.50%`, and `0.02 µs` Stage-2 overhead.
   - The quantified case for moving past stock sRGB is **chromatic dark-fringing** (`Red/Green Mean ΔE = 18.90`, `-56.5%` linear luminance trough; `Cyan/Red ΔE = 15.32`; `Amber/Dark ΔE = 16.54`), **broken semi-transparent/2-pass compositing** (`50% alpha ΔE = 11.25`, `2-pass ΔE = 19.36–30.12`), and the fact that **linear-light GPU pipelines (`B4_stock_linear`) collapse without optical compensation** (`Ink/GT = 0.703`, `WoB/BoW = 2.053`, `HLoss = 50.25%`).
4. **Honest remaining trade-offs & simpler upstream path (`A9_simple_hyd_c2`):**
   - `C2` (`γ_eff ∈ [1.10, 1.55]`) is a pragmatic compromise, not exact linear light (`ΔE = 8.5–16.8` still remains vs `C1`, and `11.37%` of marginal BoW counters break on high-contrast CFF/Songti/Thai faces).
   - `A7_pgoc_cont_y_c2`'s horizontal sharpness gain (`+0.046` at `10–16 ppem`) comes **100% from `H2` (FreeType slight hinting)**, which still exhibits up to **`2.06 px`** discrete per-`0.25 ppem` Y vertex jumps at `10–14 ppem` and requires callers to read `linearHoriAdvance` (`0.0002 px` error vs `0.508 px` rounded `horiAdvance`).
   - Dropping PGOC's H/V segment pairing (`A9_simple_hyd_c2`: hydraulic width `2|A|/P` + hole cap only) cuts code complexity roughly in half and lands within `0.001–0.003` of full `A6` on `Ink/GT`, `WoB/BoW`, and `ShH`, giving up **`2.5–4.3 pp` more hole loss** overall (most notably `16.5%` vs `7.9%` on Thin/ExtraLight and `15.1%` vs `10.9%` on Caption/Display serifs).

---

## Audited Headline Table — Brand-New Strictly Unseen 24-Face Corpus (`10–32 ppem`)

| Architecture | Hint/Geom/Comp | `LinAdv` / `HntAdv` | `PhCV%` ↓ | `Ink/GT` (`1.0`) | `WoB/BoW` (`1.0`) | `ShH` ↑ | `HLoss%` ↓ | `CArea` `[p10/p50]` | `Red/Grn ΔE` ↓ | `Unbroken 10/20/30` | `s2` µs | Cache |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `B1_stock_srgb` | H0 / G0 / sRGB | `0.000 / 0.000` | `1.27%` | `0.971` | `1.056` | `0.551` | `0.00%` | `1.00 / 1.00` | `18.90` | `24/24` exact | `0.02` | `1×` |
| `B2_stock_slight_srgb` | H1 / G0 / sRGB | `0.000 / 0.504` | `1.19%` | `0.990` | `1.052` | **`0.599`** | `5.50%` | `0.80 / 1.00` | `18.90` | `0/24` | `0.02` | `1×` |
| `B4_stock_linear` | H0 / G0 / Linear | `0.000 / 0.000` | `3.34%` | `0.703` | `2.053` | `0.481` | `50.25%` | — | **`0.00`** | `0/24` | `0.02` | `1×` |
| `B5_g0_c2_only` | H0 / G0 / C2 | `0.000 / 0.000` | `2.03%` | `0.855` | `1.255` | `0.507` | `27.12%` | — | `12.86` | — | `1.91` | `1×` |
| `B8_pgoc_ship_lut` | H0 / G4 / ShipLUT | `0.000 / 0.000` | `1.76%` | `0.914` | `1.525` | `0.511` | `19.23%` | — | `18.97` | — | `2.87` | `1×` |
| `A4_shipping_coretext` | H0 / G1 / ShipLUT | `0.000 / 0.000` | `1.57%` | `0.947` | `1.482` | `0.524` | `18.34%` | `0.00 / 1.03` | `18.97` | `0/24` | `0.93` | `1×` |
| `A5a_pr13_encoded` | H0 / G2 / sRGB | `0.000 / 0.000` | **`0.87%`** | `1.127` | `1.232` | `0.556` | `0.89%` | `0.75 / 0.93` | `18.90` | `0/24` | `1.22` | `5×` |
| `A5b_pr13_linear` | H0 / G2 / Linear | `0.000 / 0.000` | `2.58%` | `0.838` | `2.175` | `0.508` | `37.73%` | — | `0.00` | — | `1.19` | `5×` |
| **`A6_pgoc_c2`** | **H0 / G4 / C2** | **`0.000 / 0.000`** | `1.50%` | `0.953` | `1.230` | `0.521` | `11.37%` | `0.68 / 1.00` | `12.86` | **`24/24` exact** | `3.07` | **`1×`** |
| **`A7_pgoc_cont_y_c2`** | **H2 / G4 / C2** | `0.000 / 0.500` | `1.39%` | `0.970` | `1.219` | `0.544` | `9.56%` | `0.75 / 1.01` | `12.86` | **`24/24` exact** | `2.72` | **`1×`** |
| **`A9_simple_hyd_c2`** | **H0 / G5 / C2** | **`0.000 / 0.000`** | `1.57%` | `0.950` | `1.231` | `0.520` | `13.89%` | `0.67 / 1.00` | `12.86` | — | `2.92` | **`1×`** |
| `A8_g3_ref_opt_c2` | H0 / G3 / C2 | `0.000 / 0.000` | `1.45%` | `0.957` | `1.231` | `0.521` | `11.20%` | `0.69 / 1.01` | `12.86` | — | `119.0` | `1×` |

![Audited Factorial and Exact Baseline Comparison](charts/audited_factorial_unseen.png)

---

## Deliverables & Directory Map

| Deliverable | File | Summary |
|---|---|---|
| **1. Fundamentals Study** | [`01-fundamentals-study.md`](01-fundamentals-study.md) | Phase 1 source-cited study: designer intent (`opsz`, `GRAD`, `gasp`, blue zones, pixel fonts), sampling theory, hinting vs continuous Y-alignment, LFS & counter clearance, color science |
| **2. Critical Assessment & Ablations** | [`02-critical-assessment-and-ablations.md`](02-critical-assessment-and-ablations.md) | Audited critique of shipping Clearstem `coretext`, actual PR #13 (`A5a`), and stock baselines; factorial mechanism attribution |
| **3. Reference & Audited Harnesses** | [`harness/audit_harness.c`](harness/audit_harness.c), [`harness/analyze_audit.py`](harness/analyze_audit.py), [`harness/ref_renderer.c`](harness/ref_renderer.c) | Standalone C11 + FreeType + HarfBuzz harnesses with verified `0` Stage-2 heap allocations, exact shipping LUT/darkening parity, isolated per-stage timing, and reproducible plotting |
| **4. Candidate Algorithms** | [`03-candidate-algorithms.md`](03-candidate-algorithms.md) | Mathematical derivation of `G3` (oracle), `G4` (`PGOC`), `G5` (`SimpleHyd` simpler upstream option), `H2` (with honest `10–14 ppem` jump caveats), `C2`, and `Off/Light/Standard/Strong` UX |
| **5. Validation & Benchmarks** | [`04-validation-and-benchmarks.md`](04-validation-and-benchmarks.md) & [`results/`](results/) | Synthetic fixtures, 69-face dev corpus, 25-face held-out corpus, brand-new 24-face unseen audit corpus, sensitivity sweeps, and explicit objective-vs-subjective caveats |
| **6. Upstream Architecture** | [`05-upstream-architecture.md`](05-upstream-architecture.md) | Decomposed upstream strategy (compositor `C2`, simpler `A9` vs full `G4` in FreeType/Skrifa, face-level pixel detection + explicit `opticalcompensation=none` opt-out) and maintainer questions |
| **7. Methodological Audit** | [`06-methodological-audit.md`](06-methodological-audit.md) | Complete 12-item independent baseline & invariant audit (exact shipping parity, chromatic $\Delta E_{76}$, 4-connected counters, 0-tolerance byte-exact pixel tests, FP rate, H2 smoothness, glyph worst cases) |
| **8. Analytical Charts** | [`charts/`](charts/) | `audited_factorial_unseen.png`, `audit_chromatic_deltaE.png`, `size_continuity_curves.png`, `heldout_pareto_and_counters.png`, `synthetic_fixtures_summary.png` |

---

## Evidence-Grounded Recommendation for Next Steps

**Do not rush monolithic `PGOC + H2 + C2` into production libraries.** Execute a staged, decomposed engineering plan backed by physical-hardware visual checks:

1. **Phase A — Ship Compositor Consistency First (Highest Value / Lowest Complexity):**
   - Align Qt6 (`NativeRendering`) with foreground-aware perceptual compositing (`C2` or parameterized `SkMaskGamma`), eliminating the KDE vs GTK split and cutting `WoB/BoW` asymmetry (`1.48 → 1.23`) at `1×` glyph cache.
   - Upstream the independent Cairo LCD-bbox fix (PR #6) and discuss PR #7 collaboratively in Cairo `#987`/`!686`.
2. **Phase B — Prototype Simpler `A9 (SimpleHyd)` vs `A6 (PGOC)` + `C2` as an Opt-In Profile:**
   - Start with the minimal hydraulic + hole-clearance geometry operator (`A9`) vs full anisotropic H/V PGOC (`A6`) behind an opt-in experimental flag, paired with `C2` (`1×` cache) and face/strike-level pixel-grid detection (`0/936` FPs) + explicit `opticalcompensation=none` opt-out.
   - Validate visually on real hardware (100–150 PPI IPS, 220+ PPI Retina LCD, OLED) — specifically testing whether `A6`'s `-8.6 pp` Thin/ExtraLight hole-loss improvement justifies its H/V segment pairing over `A9` in human reading, and whether `H2`'s `10–14 ppem` fractional-ppem jump is acceptable as an optional low-DPI toggle.
3. **Phase C — Upstream Maintainer Dialogue:**
   - Use [`05-upstream-architecture.md`](05-upstream-architecture.md) and [`06-methodological-audit.md`](06-methodological-audit.md) to open collaborative discussions with FreeType, Fontations (`skrifa`), Fontconfig, and toolkit maintainers rather than monolithic surprise PRs.

### How to Reproduce the Audited Benchmarks Locally
```bash
cd research/principled-smoothing
gcc -O2 -Wall -Wextra -Werror harness/audit_harness.c -o harness/audit_harness \
    $(pkg-config --cflags --libs freetype2 harfbuzz) -lm
./harness/audit_harness results
python3 harness/analyze_audit.py > results/audit_summary_report.txt
```
