# Patent Clearance & Freedom-to-Operate (FTO) Engineering Dossier

> **IMPORTANT DISCLAIMER:** This document is an **engineering prior-art, claim-element, and expiration verification dossier** prepared from public patent records (Google Patents / USPTO bibliographic and claim text) as of **December 2026**. It is **NOT legal advice** and does **NOT** constitute a formal legal Freedom-to-Operate (FTO) opinion. Expiration of any individual patent (including Apple `US8085271B2` on June 23, 2028) removes only that specific patent and does **not** guarantee zero legal risk — active patents such as **Adobe `US8330760B1`** (expiring June 7, 2031) and any unsearched domestic or foreign third-party patents require formal FTO review by qualified patent counsel prior to upstream submission to FreeType or Skia/Fontations.

---

## 1. Executive Summary

Direct verification of the verbatim granted claims, Patent Term Adjustment (PTA), family records, and forward citations across **22 font-rendering and glyph-modification patents** yields four concrete engineering findings:

1. **Two Active Core Glyph-Modification Patents Identified (Not One):**
   - **Apple `US8085271B2`** (*"System and method for dilation for glyph rendering"*, `US11/760,677`, single US-only family member): **Active**, **Adjusted Expiration `2028-06-23`** (+381 days PTA). All four independent claims (**Claims 1, 11, 21, 31**) explicitly require **"determining ... at least one dilation factor from the orientation [of a display]"**.
   - **Adobe `US8330760B1`** (*"Modifying glyph outlines"*, R. David Arnold & Terence S. Dowling, `US12/472,163`, filed `2009-05-26`, granted `2012-12-11`, single US-only family member): **Active**, **Adjusted Expiration `2031-06-07`**. All three independent claims (**Claims 1, 12, 23**) explicitly require **"modifying hints of the one or more horizontal stems of the [hinted] glyph outline using the identified darkening amount ... increasing a spacing between edges of each horizontal stem by twice the darkening amount"**.
2. **Clear Technical Non-Infringement Distinctions on Both Active Patents:**
   - **Against Apple `US8085271B2`:** Clearstem (`auto` and `Linear_HDR_Unified`) **never receives display orientation**, never reads accelerometers or subpixel stripe orientation, and is mathematically **rotation-invariant** (`test_ft_review_fixes.c`, `pgoc_skrifa.rs`).
   - **Against Adobe `US8330760B1`:** Clearstem is **strictly hinting-orthogonal** — it **never reads, parses, generates, or modifies font hints**, operating solely on scaled outline geometry (including under `FT_LOAD_NO_HINTING` where zero hints exist).
3. **Historic ClearType, Subpixel Quantization, and Sibling Adobe Patents Verified Expired:** Apple `US6897870B1` (`2023-11-12`), Adobe `US7719536B2` (`2026-07-18`), `US7602390B2` (`2025-04-28`), `US7580039B2`, `US6760029B1`, `US20040212620A1`, Microsoft ClearType/gamma `US6188385B1`–`US7221381B2`, and historic outline-fatness patents `US5673371A`, `US5852448A`, `US6501475B1` are all **Expired**.
4. **No Calendar Date Guarantees "Zero Legal Risk":** Even after Apple `US8085271B2` expires on `2028-06-23`, Adobe `US8330760B1` remains active until `2031-06-07`, and an engineering search of 22 patents cannot rule out unsearched third-party patents or foreign counterparts. Formal counsel FTO review remains the proper gate before upstreaming.

---

## 2. Verified Patent Ledger (22 Patents, Checked December 2026)

| Patent | Assignee | Title | Legal Status | Adjusted Expiration | Relevance to Clearstem |
|---|---|---|---|---|---|
| **`US8085271B2`** | Apple Inc. (Clegg, Sheikh) | *System and method for dilation for glyph rendering* | **Active** (US-only, `US11/760,677`) | **`2028-06-23`** (+381d PTA) | **Active — requires display orientation** (Section 3.1). |
| **`US8330760B1`** | Adobe Inc. (Arnold, Dowling) | *Modifying glyph outlines* | **Active** (US-only, `US12/472,163`) | **`2031-06-07`** | **Active — requires modifying horizontal-stem hints** (Section 3.2). |
| `US7719536B2` | Adobe Inc. | *Hinting glyph outlines* | **Expired — Lifetime** | `2026-07-18` | Expired; hint-based glyph rendering. |
| `US7602390B2` | Adobe Inc. | *Darkening characters* | **Expired — Lifetime** | `2025-04-28` | Expired; stem darkening prior art. |
| `US7580039B2` | Adobe Inc. | *Adaptive darkening of glyph outlines* | **Expired — Lifetime** | Expired | Expired; adaptive darkening prior art. |
| `US6760029B1` | Adobe Systems | *Generating a glyph* | **Expired — Lifetime** | Expired | Expired; Adobe also contributed CFF stem darkening to FreeType (2013). |
| `US20040212620A1` | Adobe Systems | *Device dependent rendering* | **Expired — Fee Related** | Expired | Cited prior art against `US8085271B2`. |
| `US6897870B1` | Apple Computer (Clegg) | *Glyph rendering quantization for subpixel positioning* | **Expired — Lifetime** | `2023-11-12` | Expired. |
| `US6188385B1` | Microsoft Corp. | *Method and apparatus for displaying images such as text* | **Expired — Lifetime** | Expired | Core ClearType; expired. |
| `US6219025B1` | Microsoft Corp. | *Mapping image data samples to pixel sub-components* | **Expired — Lifetime** | Expired | Core ClearType; expired. |
| `US6239783B1` | Microsoft Corp. | *Weighted mapping of image data samples to sub-components* | **Expired — Lifetime** | Expired | Core ClearType; expired. |
| `US6282327B1` | Microsoft Corp. | *Maintaining advance widths of resolution enhanced chars* | **Expired — Lifetime** | Expired | ClearType advance widths; expired. |
| `US6624828B1` | Microsoft Corp. | *Improving quality of displayed images via user reference* | **Expired — Lifetime** | Expired | ClearType tuning; expired. |
| `US7221381B2` | Microsoft Corp. | *Sub-pixel rendering with gamma adjustment* | **Expired — Lifetime** | Expired | Subpixel gamma; expired. |
| `US5673371A` | Oce-Nederland B.V. | *Modifying the fatness of characters on a raster device* | **Expired — Fee Related** | Expired | Cited prior art (1992). |
| `US5852448A` | Dynalab Inc. | *Stroke-based font generation independent of resolution* | **Expired — Lifetime** | Expired | Cited prior art (1996). |
| `US6501475B1` | Dynalab Inc. | *Glyph-based outline font generation independent of res.* | **Expired — Lifetime** | Expired | Cited prior art (1999). |
| `US8514242B2` | Microsoft Corp. | *Enhanced UI elements in ambient light* (fwd cite) | **Expired — Fee Related** | Discontinued | Ambient-light sensor UI; expired. |
| `US8933958B2` | Microsoft Corp. | *Enhanced UI elements in ambient light* (fwd cite) | Active | ~2028–2030 | Requires ambient-light sensor visibility detection; Clearstem uses zero light sensors. |
| `US8411098B2` | Lenovo Pte. Ltd. | *Display device modulation system* (fwd cite) | Active | `2030-08-10` | Requires ambient-light sensor display hardware modulation; unrelated. |
| `US10922863B2` | Adobe Inc. | *Efficiently generating/modifying outline of electronic text* (fwd cite) | Active | ~2038 | Interactive multi-instance vector text GUI editing; unrelated. |
| `US11030388B2` | Adobe Inc. | *Live text glyph modifications* (fwd cite) | Active | `2038-10-19` | Interactive GUI glyph selection for graphic design; unrelated. |

---

## 3. Verbatim Claim-by-Claim Technical Mappings

### 3.1 Apple `US8085271B2` (Active until `2028-06-23`)

All four independent claims (**Claims 1, 11, 21, and 31**) share the exact same mandatory core limitations (narrowed during prosecution over prior art `US5673371A`, `US5852448A`, `US6501475B1`, `US20040212620A1`, and `US20060123362A1`):

> **Verbatim Claim 1 (representative of Independent Claims 1, 11, 21, 31):**
> *"1. A method for dilating an outline of a glyph, comprising:*
> *(a) receiving an information including at least one of: an element value of a rendering matrix; and a display characteristic including an orientation of a display for rendering the glyph;*
> *(b) **determining by an electronic device at least one dilation factor from the orientation**, wherein the at least one dilation factor is determined by a dilation module that is separate from an outline creation module configured to scale the glyph by a scale factor; and*
> *(c) dilating the outline of the glyph using the at least one dilation factor."*

| Claim Element (Claims 1, 11, 21, 31) | Clearstem Unified `auto` (sRGB, FreeType `0005` & Skrifa) | Clearstem `Linear_HDR_Unified` (Experimental Rust/WGSL) | Technical Assessment |
|---|---|---|---|
| **Element (a):** Receiving an element value of a rendering matrix and/or display orientation | Reads scaled outline coordinates & active `FT_Set_Transform` column norms solely to compute scalar rotation-invariant `effective_ppem`. **Receives ZERO display characteristics or display orientation.** | Same + scalar foreground linear luminance `Y_fg_lin / Y_sdr_white`. **Receives ZERO display orientation and ZERO destination background.** | Partial overlap only on rendering-matrix scale input; **zero display orientation input**. |
| **Element (b1):** *"determining ... at least one dilation factor **from the orientation**"* | **ABSENT.** Never reads or uses display orientation, accelerometer state, portrait/landscape flag, or subpixel stripe orientation. `ft_oc_effective_ppem` and PGOC stroke/clearance geometry are **rotation-invariant** (`15°` rotation verified in `test_ft_review_fixes.c`). | **ABSENT.** Never reads or uses display orientation. | **Missing element across every independent claim (1, 11, 21, 31) and all dependent claims (2–10, 12–20, 22–30, 32–34).** |
| **Element (b2):** *"separate from an outline creation module configured to scale the glyph by a scale factor"* | Runs inline inside `FT_Load_Glyph` / `skrifa` outline pipeline directly from intrinsic glyph stroke width `(w_x, w_y)` and aperture/counter clearance `c_eff` (plus Stage 2 strictly support-preserving `c==0→0` grayscale coverage polish, which is not outline dilation). | Same geometry-driven outline stage (for dark ink only; `0.0` dilation for white/HDR ink) + support-preserving coverage conditioning. | Architectural distinction to note for counsel alongside Element (b1). |
| **Dependent Claims 2, 19, 29, 34** (background / application / graphics-engine characteristics) | Strictly foreground-, background-, display-, and application-agnostic (`1×` cache). | Foreground-luminance-only (never destination background or display orientation). | Cannot infringe dependent claims without Element (b1). |

### 3.2 Adobe `US8330760B1` (Active until `2031-06-07`)

All three independent claims (**Claim 1** [method], **Claim 12** [non-transitory computer storage medium], and **Claim 23** [system]) explicitly require modifying font hints of horizontal stems:

> **Verbatim Claim 1 (representative of Independent Claims 1, 12, and 23):**
> *"1. A method performed by data processing apparatus, the method comprising:*
> *receiving a hinted glyph outline for a glyph to be rendered, the glyph to be rendered being associated with a character of a particular font and at a specified scaled size, the glyph to be rendered having one or more horizontal stems;*
> *identifying a darkening amount to be applied to the one or more horizontal stems of the glyph;*
> ***modifying hints of the one or more horizontal stems of the hinted glyph outline using the identified darkening amount to modify the hinted glyph outline, wherein the modifying includes increasing a spacing between edges of each horizontal stem by twice the darkening amount identified for the respective horizontal stem***; and*
> *rasterizing the glyph using the modified hinted glyph outline."*
>
> *(Claims 12 and 23 recite the same mandatory `"modifying hints of the one or more horizontal stems of the glyph outline using the identified darkening amount to modify the glyph outline, wherein the modifying includes increasing a spacing between edges of each horizontal stem by twice the darkening amount identified for the respective horizontal stem"` limitation.)*

| Claim Element (Claims 1, 12, 23) | Clearstem Unified `auto` (sRGB, FreeType `0005` & Skrifa) | Clearstem `Linear_HDR_Unified` (Experimental Rust/WGSL) | Technical Assessment |
|---|---|---|---|
| **Receiving a glyph outline with horizontal stems** | Receives post-load scaled glyph outline (`FT_Outline` or `skrifa::OutlineGlyph`); operates identically whether hinted or completely unhinted (`FT_LOAD_NO_HINTING`). | Same. | Present generically for any outline rasterizer. |
| ***"modifying hints of the one or more horizontal stems of the [hinted] glyph outline"*** | **ABSENT.** Clearstem PGOC is strictly **hinting-orthogonal**: it **never reads, parses, interprets, generates, or modifies font hints** (neither TrueType bytecode, nor CFF/Type1 stem hints, nor autohinter stem hints). It operates purely on scaled outline geometry after outline extraction, including when hinting is completely disabled (`FT_LOAD_NO_HINTING`). | **ABSENT.** Never touches font hints. | **Key missing element across every independent claim (1, 12, 23) and all dependent claims (2–11, 13–22, 24–33).** |
| ***"increasing a spacing between edges of each horizontal stem by twice the darkening amount"*** | **ABSENT as a hint modification.** PGOC computes anisotropic clearance-capped per-contour shifts `(dx, dy)` on scaled contour vertices directly from local geometry (`w_x`, `w_y`, `c_eff`, detached-contour scale, large-size taper), never by shifting stem hints by `2×` a darkening amount. | Same geometry-driven outline shift (for dark ink only; `0.0` dilation for white/HDR ink). | Further architectural distinction for counsel review. |

---

## 4. Actionable Clearance Path & Questions for Patent Counsel

### Four Specific Verification Items for Licensed Patent Counsel
1. **Confirm USPTO Patent Center Continuity & File Wrapper for Apple `US8085271B2` (`US11/760,677`):** Verify no undisclosed continuation/child application exists, confirm the `2028-06-23` adjusted expiration date, and confirm prosecution-history estoppel around `"determining ... from the orientation"`.
2. **Confirm File Wrapper & Non-Infringement for Adobe `US8330760B1` (`US12/472,163`):** Confirm the `2031-06-07` adjusted expiration date, confirm non-infringement under the all-elements rule because Clearstem never modifies font hints (and runs identically on unhinted outlines), and check whether any Doctrine of Equivalents risk exists around post-hinting outline dilation.
3. **Confirm Clean Clearance Under All-Elements Rule for Unified `auto`:** Review both claim maps above before upstream submission to FreeType or Skia/Fontations.
4. **Independent FTO Search:** Because this engineering dossier covers 22 identified patents rather than an exhaustive global patent search, counsel should check for any unsearched domestic or foreign (EP/JP/CN) patents directed to geometry-aware stem-width/open-aperture optical compensation or support-preserving concave coverage conditioning.

### Candid Upstream Risk Roadmap
- **Desktop Evaluation (Experimental Packages in Clearstem Repo):** Strong literal non-infringement technical distinctions against every independent claim of both active patents identified (`US8085271B2` requires display orientation; `US8330760B1` requires modifying horizontal-stem hints), and all other reviewed historic rendering patents are expired.
- **Before Opening External Upstream FreeType / Skia PRs:**
  - **Required Engineering-to-Legal Gate:** Obtain brief written FTO sign-off from qualified patent counsel covering both `US8085271B2` (through `2028-06-23`), `US8330760B1` (through `2031-06-07`), and a standard search for unsearched third-party patents.
  - **What `2028-06-23` Does (and Does Not) Change:** Expiration of `US8085271B2` on `2028-06-23` removes that specific Apple patent from consideration, **not** Adobe `US8330760B1` (active until `2031-06-07`) or any unsearched third-party patents; it is therefore a risk-reduction milestone rather than a zero-legal-risk guarantee.
