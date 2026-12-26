# IBM Plex Sans Rendering Study (`6–32 ppem`): OpenType `gasp` vs. Linux TrueType Bytecode Hinting

This directory preserves the reproducible experiment, binary inspection scripts, surgical `gasp` patch test, CSV measurements, and visual comparisons investigating small-size rendering artifacts in **IBM Plex Sans** (`IBMPlexSans-Regular.ttf`).

**Key finding:** There are **two distinct mechanisms** producing similar visual symptoms across platforms:

1. **OpenType `gasp` table behavior (Windows / DirectWrite — binary- and source-based finding):** Historical `IBM/plex v2.0.0` disabled both `DOGRAY` (`0x02`) and `SYMMETRIC_SMOOTHING` (`0x08`) for `9–16 ppem` (`0x0005`), matching the root cause documented in [Mozilla Bug #1562857](https://bugzilla.mozilla.org/show_bug.cgi?id=1562857), [IBM Plex #402](https://github.com/IBM/plex/issues/402), and [IBM Plex #458](https://github.com/IBM/plex/issues/458). Newer static releases (`v6.4.0` and latest `@ibm/plex-sans@1.3.6`) restored `DOGRAY` (`0x0007`), **but still leave `SYMMETRIC_SMOOTHING` disabled across `9–16 ppem`**. *(DirectWrite's transition from `CLEARTYPE_NATURAL_SYMMETRIC` to `CLEARTYPE_GDI_CLASSIC` at `9–16 ppem` is inferred from the binary `gasp` flags and DirectWrite/FreeType documentation; it has not yet been independently captured on Windows in this repo.)*
2. **Linux FreeType `gasp` independence & TrueType bytecode stem-snapping cliff (empirically verified on Linux / FreeType 2.15.0):**
   - Surgically patching **only** the `9–16 ppem` `gasp` entry (`0x0005 → 0x000f` on `v2.0.0`, `0x0007 → 0x000f` on `@1.3.6`; 3 bytes changed) produces **`0` changed pixels** (`max_diff = 0`) across all `6–32 ppem` in FreeType 2.15.0 for both `FT_LOAD_DEFAULT` and `FT_LOAD_TARGET_LCD`.
   - Separate from `gasp`, native TrueType bytecode hinting (`FT_LOAD_DEFAULT`) pins stems to 1 pixel from `9` through `22 ppem` — steadily losing normalized ink density (`ink / ppem²`) as glyphs grow — and then snaps abruptly to 2-pixel stems at **`22 → 23 ppem`**:
     - Lowercase `'e'` raw ink: **`+49.3%`** (`44.16 → 65.93`)
     - Lowercase `'e'` normalized ink (`ink / ppem²`): **`+36.6%`** (`0.0912 → 0.1246`)
     - 10-glyph average (`"HeanogsmRM"`) normalized ink: **`+20.8%`** (`0.1146 → 0.1385`)
   - Hintless rendering (`FT_LOAD_NO_HINTING`) paired with Clearstem's adaptive FreeType stem darkening eliminates both the `9–22 ppem` thinning sawtooth and the `22 → 23 ppem` weight jump (`+6.6%` raw ink, `-2.5%` smooth normalized taper on `'e'`; `-2.1%` across all 10 glyphs).

![Normalized Ink Coverage Chart](results/normalized_ink_chart.png)
*Normalized glyph ink coverage (`ink / ppem²`) for IBM Plex Sans `@1.3.6` across `6–32 ppem`. Larger glyphs naturally cover area proportional to `ppem²`, so dividing by `ppem²` isolates unintended weight shifts.*

![Visual 6-Column Comparison](results/plex_sweep_comparison.png)
*Side-by-side comparison across `8–24 ppem` with 4× nearest-neighbor zoom at the `16 → 17 ppem` `gasp` boundary (top two zoom strips) and the `22 → 23 ppem` Linux native-bytecode stem-snapping cliff (bottom two zoom strips).*

---

## 1. Binary Inspection (`gasp`, `prep`, `fpgm`)

Verified via [`fetch_and_patch.py`](fetch_and_patch.py) against official upstream downloads:

| Release | `head.fontRevision` | SHA-256 (prefix) | `gasp` `0–8 ppem` | `gasp` `9–16 ppem` | `gasp` `17+ ppem` | `GETINFO` opcodes in `prep`/`fpgm` |
| :--- | :---: | :--- | :--- | :--- | :--- | :---: |
| **`IBM/plex v2.0.0`** | `3.0010` | `f1090ad34ee3` | `0x000a` | **`0x0005`** (`DOGRAY=0`, `SYM_SMOOTH=0`) | `0x000f` | `0` / `0` |
| **`IBM/plex v6.4.0`** *(Arch `ttf-ibm-plex`)* | `3.0050` | `975dcda37d80` | `0x000a` | **`0x0007`** (`DOGRAY=1`, `SYM_SMOOTH=0`) | `0x000f` | `0` / `0` |
| **`@ibm/plex-sans@1.3.6`** *(latest static)* | `3.0060` | `b47ebd72b5ce` | `0x000a` | **`0x0007`** (`DOGRAY=1`, `SYM_SMOOTH=0`) | `0x000f` | `0` / `0` |
| **Google Fonts Variable** | `3.2010` | `3b031aa42161` | `0x000a` (`0–9`) | `0x000f` (`10+`) | `0x000f` | `3` / `16` |

### Why Windows and Linux Diverge

- **Windows / DirectWrite (binary + source analysis):** Under `v2.0.0` (`0x0005`), `DOGRAY=0` instructed GDI/older Gecko paths to disable grayscale antialiasing across `9–16 ppem` (Mozilla Bug #1562857). Under `v6.4.0` and `@1.3.6` (`0x0007`), `DOGRAY` is enabled, but `SYMMETRIC_SMOOTHING=0` still instructs ClearType/DirectWrite to drop vertical symmetric smoothing in `9–16 ppem` until `17 ppem` (`0x000f`).
- **Linux / FreeType 2.15.0 (empirically measured):**
  1. Linux desktop libraries (`libcairo.so.2`, `libpangoft2-1.0.so.0`, `chromium`, `libQt6Gui.so.6`) export/import **zero** `FT_Get_Gasp` symbols (`nm -D`), and FreeType never forces `FT_RENDER_MODE_MONO` when `DOGRAY=0`.
  2. FreeType 2.15.0's v40 TrueType interpreter reads `gasp` in `tt_face_get_cleartype_policy()` (`src/truetype/ttobjs.c`) for two purposes:
     - `ttdriver.c` disables hinting in `FT_LOAD_TARGET_LCD` when `SYMMETRIC_GRIDFIT == 0` (which applies to `0–8 ppem`, not `9–16 ppem`).
     - `ttinterp.c` exposes `SYMMETRIC_SMOOTHING` to TrueType bytecode via `GETINFO` selector bit 11 (return bit 18).
  3. Disassembling `prep` and `fpgm` in `v2.0.0`, `v6.4.0`, and `@1.3.6` shows **zero `GETINFO` (`0x88`) opcodes**. Consequently, changing `9–16 ppem` `gasp` from `0x0005` or `0x0007` to `0x000f` produces **bit-for-bit identical output (`0` pixel diffs)** across `6–32 ppem`.

---

## 2. Measured Ink Consistency (`6–32 ppem`, IBM Plex Sans `@1.3.6`)

Selected rows from [`results/sweep_1.3.6.csv`](results/sweep_1.3.6.csv) (full 6–32 ppem datasets in [`results/sweep_v2.0.0.csv`](results/sweep_v2.0.0.csv) and [`results/sweep_1.3.6.csv`](results/sweep_1.3.6.csv)):

| `ppem` | Native `'e'` ink | Native `'e'` norm (`ink/ppem²`) | Autohint `'e'` norm | Hintless `'e'` norm | Clearstem FT `'e'` norm | Native 10-glyph avg norm | Clearstem FT 10-glyph avg norm |
| :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `9` | `11.62` | `0.1435` | `0.1353` | `0.1080` | `0.1528` | `0.1502` | `0.1854` |
| `12` | `16.62` | `0.1154` | `0.1184` | `0.1086` | `0.1368` | `0.1317` | `0.1649` |
| `14` | `21.24` | `0.1084` | `0.1360` | `0.1085` | `0.1333` | `0.1288` | `0.1596` |
| `16` | `25.88` | `0.1011` | `0.1353` | `0.1092` | `0.1314` | `0.1228` | `0.1562` |
| `17` | `30.05` | `0.1040` | `0.1281` | `0.1099` | `0.1304` | `0.1246` | `0.1549` |
| **`22`** | **`44.16`** | **`0.0912`** | `0.1267` | `0.1106` | `0.1266` | **`0.1146`** | `0.1498` |
| **`23`** | **`65.93`** | **`0.1246`** | `0.1207` | `0.1105` | `0.1235` | **`0.1385`** | `0.1466` |
| `32` | `108.62` | `0.1061` | `0.1092` | `0.1098` | `0.1098` | `0.1261` | `0.1303` |

- **Native TT bytecode (`22 → 23 ppem`):** `+49.3%` raw `'e'` ink, **`+36.6%`** normalized `'e'` ink, **`+20.8%`** normalized 10-glyph average (`"HeanogsmRM"`).
- **FreeType Autohint (`LIGHT`):** Eliminates the `22 → 23` cliff, but exhibits an odd/even ppem oscillation (`~6–10%` swing between adjacent sizes around `9–20 ppem`).
- **Hintless Stock (`NO_HINTING`):** Flat normalized density (`0.1072–0.1109` across all 27 sizes).
- **Clearstem FT Stem Darkening (`NO_HINTING` + `no-stem-darkening=0`):** Monotonic, smooth taper from small sizes down to exact native outline density by `31–32 ppem` (`-2.5%` on `'e'` and `-2.1%` across 10 glyphs at `22 → 23 ppem`).

---

## 3. Reproducing Locally

```bash
cd research/ibm-plex
./run_experiment.sh
```

To run against an uninstalled Clearstem FreeType build:

```bash
CLEARSTEM_LD_LIBRARY_PATH=/path/to/ft-build ./run_experiment.sh
```

`run_experiment.sh` fetches the four official TTFs into `.fonts/` (gitignored), prints SHA-256 checksums + `gasp`/`prep`/`fpgm` inspection, applies the 3-byte `gasp`-only patches, compiles [`plex_sweep.c`](plex_sweep.c), and regenerates all CSVs and PNGs under `results/`.

## 4. Scope & References

- Measurements are scoped to the tested `IBMPlexSans-Regular.ttf` static releases (`v2.0.0`, `v6.4.0`, `@1.3.6`) rendered with FreeType `2.15.0` (TrueType interpreter v40) on Linux `x86_64`.
- References:
  - [Mozilla Bug #1562857](https://bugzilla.mozilla.org/show_bug.cgi?id=1562857) — IBM Plex Sans rendering without antialiasing at small sizes
  - [IBM/plex Issue #402](https://github.com/IBM/plex/issues/402) — Rendering problems below 16px
  - [IBM/plex Issue #458](https://github.com/IBM/plex/issues/458) — Poor rendering at 16px in Firefox
