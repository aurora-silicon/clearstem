# Patent Clearance & Freedom-to-Operate (FTO) Engineering Dossier

> **IMPORTANT DISCLAIMER:** This document is an **engineering prior-art, claim-element, and expiration verification dossier** prepared from public patent records (Google Patents / USPTO bibliographic and claim text) as of **December 2026**. It is **NOT legal advice** and does **NOT** constitute a formal legal Freedom-to-Operate (FTO) opinion. Before submitting Clearstem's optical compensation upstream to FreeType or Skia/Fontations prior to June 23, 2028, qualified patent counsel should verify the USPTO Patent Center file wrapper and maintenance/continuity records directly.

---

## 1. Executive Summary

Direct verification of the verbatim granted claims, Patent Term Adjustment (PTA), family records, and forward citations of **Apple US 8,085,271 B2** (*"System and method for dilation for glyph rendering"*) and **17 related font-rendering patents** yields four concrete findings:

1. **Exact Expiration Date of US 8,085,271 B2 is `2028-06-23` (Active, 381 days PTA):** Contrary to naive 20-year estimates (`2027-06-08`), Google Patents / IFI CLAIMS records confirm **US 8,085,271 B2** is **Active** with an **Adjusted Expiration of June 23, 2028** (`US11/760,677`, single US-only family member — no continuations, divisionals, or foreign EP/JP/CN/WO counterparts listed).
2. **All Four Independent Claims (1, 11, 21, 31) Require Display-Orientation-Driven Dilation:** Every independent claim of US 8,085,271 B2 explicitly recites **"determining ... at least one dilation factor from the orientation [of a display]"**. Clearstem's unified `auto` AND `Linear_HDR_Unified` algorithms **never receive display orientation**, **never read accelerometers or subpixel stripe orientation**, and are mathematically **rotation-invariant** (`test_ft_review_fixes.c` & `pgoc_skrifa.rs`).
3. **Every Foundational ClearType, Subpixel Quantization, and Historic Outline-Fatness Patent Checked Is Expired:** Apple `US6897870B1` (expired `2023-11-12`), Microsoft ClearType/gamma `US6188385B1`, `US6219025B1`, `US6239783B1`, `US6282327B1`, `US6624828B1`, `US7221381B2` (all expired), Adobe `US6760029B1` & `US20040212620A1` (expired; CFF stem darkening contributed directly to FreeType in 2013), and examiner-cited outline prior art `US5673371A`, `US5852448A`, `US6501475B1` (all expired).
4. **No Active Forward-Citing Patent Targets Geometry-Aware Rasterizer Optical Compensation:** All active forward citations of US 8,085,271 B2 (`US8933958B2`, `US8411098B2`, `US10922863B2`, `US11030388B2`) are directed to ambient-light sensor display modulation or interactive GUI vector-text design tools.

---

## 2. Verified Patent Ledger (Checked December 2026)

| Patent | Assignee | Title | Legal Status | Adjusted Expiration | Relevance to Clearstem |
|---|---|---|---|---|---|
| **`US8085271B2`** | Apple Inc. (Clegg, Sheikh) | *System and method for dilation for glyph rendering* | **Active** (US-only, `US11/760,677`) | **`2028-06-23`** (+381d PTA) | **Primary patent to clear** — see Claim-by-Claim Table (Section 3). |
| `US6897870B1` | Apple Computer (Clegg) | *Glyph rendering quantization for subpixel positioning* | **Expired — Lifetime** | `2023-11-12` | Expired; public domain. |
| `US6188385B1` | Microsoft Corp. | *Method and apparatus for displaying images such as text* | **Expired — Lifetime** | Expired | Core ClearType; expired. |
| `US6219025B1` | Microsoft Corp. | *Mapping image data samples to pixel sub-components* | **Expired — Lifetime** | Expired | Core ClearType; expired. |
| `US6239783B1` | Microsoft Corp. | *Weighted mapping of image data samples to sub-components* | **Expired — Lifetime** | Expired | Core ClearType; expired. |
| `US6282327B1` | Microsoft Corp. | *Maintaining advance widths of resolution enhanced chars* | **Expired — Lifetime** | Expired | ClearType advance widths; expired. |
| `US6624828B1` | Microsoft Corp. | *Improving quality of displayed images via user reference* | **Expired — Lifetime** | Expired | ClearType tuning; expired. |
| `US7221381B2` | Microsoft Corp. | *Sub-pixel rendering with gamma adjustment* | **Expired — Lifetime** | Expired | Subpixel gamma; expired. |
| `US6760029B1` | Adobe Systems | *Generating a glyph* | **Expired — Lifetime** | Expired | Expired; Adobe also contributed CFF stem darkening to FreeType (2013). |
| `US20040212620A1` | Adobe Systems | *Device dependent rendering* | **Expired — Fee Related** | Expired | Cited prior art against US8085271B2. |
| `US5673371A` | Oce-Nederland B.V. | *Modifying the fatness of characters on a raster device* | **Expired — Fee Related** | Expired | Cited prior art (1992) against US8085271B2. |
| `US5852448A` | Dynalab Inc. | *Stroke-based font generation independent of resolution* | **Expired — Lifetime** | Expired | Cited prior art (1996) against US8085271B2. |
| `US6501475B1` | Dynalab Inc. | *Glyph-based outline font generation independent of res.* | **Expired — Lifetime** | Expired | Cited prior art (1999) against US8085271B2. |
| `US8514242B2` | Microsoft Corp. | *Enhanced UI elements in ambient light* (fwd cite) | **Expired — Fee Related** | Discontinued | Ambient-light sensor UI; expired. |
| `US8933958B2` | Microsoft Corp. | *Enhanced UI elements in ambient light* (fwd cite) | Active | ~2028–2030 | Requires ambient-light visibility detection & light-range UI interpolation; Clearstem uses zero light sensors. |
| `US8411098B2` | Lenovo Pte. Ltd. | *Display device modulation system* (fwd cite) | Active | `2030-08-10` | Requires ambient-light sensor display hardware modulation; unrelated. |
| `US10922863B2` | Adobe Inc. | *Efficiently generating/modifying outline of electronic text* (fwd cite) | Active | ~2038 | Interactive multi-instance vector text GUI editing; unrelated to rasterizer compensation. |
| `US11030388B2` | Adobe Inc. | *Live text glyph modifications* (fwd cite) | Active | `2038-10-19` | Interactive GUI glyph selection for graphic design; unrelated. |

---

## 3. Verbatim Claim-by-Claim Technical Mapping of US 8,085,271 B2

All four independent claims (**Claims 1, 11, 21, and 31**) share the exact same mandatory core limitations (narrowed during prosecution over prior art `US5673371A`, `US5852448A`, `US6501475B1`, `US20040212620A1`, and `US20060123362A1`):

> **Verbatim Claim 1 (representative of Independent Claims 1, 11, 21, 31):**
> *"1. A method for dilating an outline of a glyph, comprising:*
> *(a) receiving an information including at least one of: an element value of a rendering matrix; and a display characteristic including an orientation of a display for rendering the glyph;*
> *(b) **determining by an electronic device at least one dilation factor from the orientation**, wherein the at least one dilation factor is determined by a dilation module that is separate from an outline creation module configured to scale the glyph by a scale factor; and*
> *(c) dilating the outline of the glyph using the at least one dilation factor."*

| Claim Element (Claims 1, 11, 21, 31) | Clearstem Unified `auto` (sRGB, FreeType `0005` & Skrifa) | Clearstem `Linear_HDR_Unified` (Experimental Rust/WGSL) | Technical Assessment |
|---|---|---|---|
| **Element (a):** Receiving an element value of a rendering matrix and/or display orientation | Reads scaled outline coordinates & active `FT_Set_Transform` column norms solely to compute scalar rotation-invariant `effective_ppem`. **Receives ZERO display characteristics or display orientation.** | Same + scalar foreground linear luminance `Y_fg_lin / Y_sdr_white`. **Receives ZERO display orientation and ZERO destination background.** | Partial overlap only on rendering-matrix scale input; **zero display orientation input**. |
| **Element (b1):** *"determining ... at least one dilation factor **from the orientation**"* | **ABSENT.** Never reads or uses display orientation, accelerometer state, portrait/landscape flag, or subpixel stripe orientation. `ft_oc_effective_ppem` and PGOC stroke/clearance geometry are **rotation-invariant** (`15°` rotation verified bit-exact bypass in `test_ft_review_fixes.c`). | **ABSENT.** Never reads or uses display orientation. | **Key non-infringement element missing from EVERY independent claim (1, 11, 21, 31) and all dependent claims (2–10, 12–20, 22–30, 32–34).** |
| **Element (b2):** *"separate from an outline creation module configured to scale the glyph by a scale factor"* | Runs inline inside `FT_Load_Glyph` / `skrifa` outline pipeline directly from intrinsic glyph stroke width `(w_x, w_y)` and aperture/counter clearance `c_eff` (plus Stage 2 strictly support-preserving `c==0→0` grayscale coverage polish, which is not outline dilation). | Same geometry-driven outline stage (for dark ink only; `0.0` dilation for white/HDR ink) + support-preserving coverage conditioning. | Architectural distinction to note for counsel alongside Element (b1). |
| **Dependent Claims 2, 19, 29, 34** (background / application / graphics-engine characteristics) | Strictly foreground-, background-, display-, and application-agnostic (`1×` cache). Cannot infringe dependent claims if independent claims are not infringed. | Foreground-luminance-only (never destination background or display orientation). Still cannot infringe dependent claims without Element (b1). | Cleanly distinguished; note `Linear_HDR_Unified` uses foreground luminance (not display orientation). |

---

## 4. Actionable Clearance Path & Questions for Patent Counsel

### Three Specific Verification Items for Licensed Patent Counsel
1. **Confirm USPTO Patent Center Continuity & File Wrapper for `US11/760,677` (`US8085271B2`):** Verify no undisclosed continuation/child application exists, confirm the `2028-06-23` adjusted expiration date, and confirm prosecution-history estoppel around the `"determining ... from the orientation"` amendment (precluding Doctrine of Equivalents expansion to display-orientation-independent geometry compensation).
2. **Confirm Clean Clearance Under All-Elements Rule for Unified `auto`:** Review the claim map above for upstream submission to FreeType and Skia/Fontations.
3. **Global FTO Check (Optional for Distro/Upstream Maintainers):** Confirm absence of non-cited foreign equivalents (EP/JP/CN) directed to geometry-aware stem-width/open-aperture optical compensation or support-preserving concave edge concentration.

### Risk-Tiered Upstream Roadmap
- **Immediate (Desktop Evaluation in Clearstem repo / Arch / Fedora experimental packages):** Low practical risk; strong literal non-infringement position on every independent claim of `US8085271B2` (missing `"from the orientation"` limitation) and all other core rendering patents verified expired.
- **Before Opening External Upstream FreeType / Skia PRs:**
  - **Path A (Pre-2028):** Obtain brief written counsel sign-off on `US8085271B2` Element (b1) non-infringement & prosecution-history estoppel, then proceed with upstream maintainer discussion.
  - **Path B (Zero-Risk Calendar Gate):** After **`2028-06-23`**, `US8085271B2` expires completely into the public domain.
