# Phase 1 Technical Audit: Fontlab (`vladgabrielboca/fontlab`) × Chromium/Electron × Clearstem Patched FreeType

- **Audited Repository:** `https://github.com/vladgabrielboca/fontlab` (cloned to `/tmp/fontations-research/fontlab`)
- **Audited Commit:** `3f34970` (`chromium: report live FreeType vs Skia status in doctor`)
- **Test Environment:** Linux `7.2.15-4-omarchy` (`x86_64`), Chromium `159.0.8154.112 Omarchy` (`/usr/lib/chromium/chromium`), Stock FreeType `/usr/lib/libfreetype.so.6.20.7`, Clearstem Patched FreeType (`/home/dj/.t3/scratch/2026-12-25-hm-i-want-a-safari-4dc47dd4/clearstem-v2-work/ft-build/libfreetype.so.6.20.7`), Firefox: not installed (`which firefox` → absent).
- **Safety Posture:** All builds and experiments ran exclusively inside `/tmp/fontations-research/` with Chromium's **default sandbox enabled** (no `--no-sandbox`), isolated `--user-data-dir`, isolated `FONTCONFIG_FILE`, and zero system modifications.

---

## Executive Summary

Fontlab is a well-engineered user-space font configuration tool whose core Chromium/Electron/CEF workaround (`chromium/text-shim.c`, 2,054 lines of C) is an `LD_PRELOAD` binary-patching shim that locates `SkFontationsScalerContext`'s vtable inside stripped x86-64 Chromium-family binaries at startup, installs 14-byte inline x86-64 JMP trampolines on `generateMetrics` and `generateImage`, and redirects grayscale A8 outline glyphs to `libfreetype.so.6` via `dlopen("libfreetype.so.6", RTLD_LAZY | RTLD_LOCAL)`.

**Key findings for Clearstem integration and architectural suitability:**

1. **Works inside Chromium 159's default user-namespace + seccomp-bpf sandbox** (`1,238` glyphs rasterized by FreeType inside PID-namespaced `pid=1` renderer, `0` crashes, `48/48` single glyphs **bit-exact** against direct `libfreetype.so.6` calls).
2. **Fundamental incompatibility with Clearstem's `truetype:no-stem-darkening=0` out of the box:**
   - Fontlab's `chromium_darkening` modes (`ft_darken=1`) **hardcode `FT_LOAD_TARGET_LIGHT`** (`chromium/text-shim.c:950-955`), which forces FreeType's **autofitter** and **100% bypasses Clearstem's `truetype` driver** (`0` differing pixels vs. stock FreeType across all 22 test bands).
   - Even with `FREETYPE=1` and `DARKEN_PARAMS` omitted (`ft_darken=0`), Fontlab's default `hintslight` **still passes `FT_LOAD_TARGET_LIGHT`** (`0` differing pixels vs. stock FreeType), while `configure_ft_library()` explicitly overrides `autofitter/cff/type1/t1cid` `no-stem-darkening=1` (`text-shim.c:414-421`).
   - Clearstem's `truetype:no-stem-darkening=0` **only activates** under `FREETYPE=1` (no `DARKEN_PARAMS`) combined with `hintnone` (`66,323` diff px, `+5.7%` to `+9.8%` ink across all 4 Inter/IBM Plex variants) or `hintfull`/`hintmedium` on bytecode-hinted TrueType fonts (`53,026` diff px; **still `0` diff px on unhinted `InterVariable.ttf`** due to FreeType's `fpgm/prep` autohint fallback).
   - Fontlab's Python layer (`fontlab/chromium.py:55-65`) only checks `autofitter:no-stem-darkening=0`, so `chromium_darkening=match` completely ignores Clearstem's `FREETYPE_PROPERTIES="truetype:no-stem-darkening=0"`.
3. **Real-world ABI & discovery fragility already visible today:**
   - Static 3-hop binary probing **failed on VS Code 1.151.1** (`/usr/share/code/code`, Electron 43.8.13 / Chrome 150) installed on this very machine (`-4: SkFontationsScalerContext::generateImage not found in 3 hops`), even though both `LCD_STOCK` and the `generateImage` byte signature exist uniquely in the binary.
   - Zero `ARM64 (aarch64)` support (`#if defined(__x86_64__)` compiles the entire FreeType hook out to a no-op stub).
   - Relies on >15 hardcoded internal Skia/Fontations/FreeType struct offsets and x86-64 opcode heuristics; Chromium 158 → 159 already broke variable fonts (`BridgeNormalizedCoords` enum → `SmallVec` shift, commit `a04da12`).
4. **Security, CFI, and sandbox caveats:**
   - Overwriting `fn[0..3]` in `install_trampoline()` (`text-shim.c:1303-1315`) **clobbers `endbr64`**, breaking hardware **Intel CET / IBT** on virtual calls (`generateMetrics`/`generateImage`), despite docs calling the trampolines "CFI-safe" (they only preserve Clang software vtable CFI).
   - The lazy `SkScalerContext::getImage` fallback hook (`text-shim.c:1429-1445`) calls `mprotect(PROT_READ|PROT_WRITE)` on active `.text` while multi-threaded and post-sandbox (latent `SIGSEGV` race + W^X/MDWE violation).
   - Breaks completely on systems without unprivileged user namespaces where Chromium uses SUID `chrome-sandbox` (`AT_SECURE=1` strips `LD_PRELOAD` and `LD_LIBRARY_PATH`), as well as Flatpak/Snap.
   - Global session `LD_PRELOAD` injects `shim_init()` (8× `dlsym` + `readlink` + `access`) into every process launched in the login session.

---

## 1. Repository & Build Inventory

Fontlab consists of:
- **C `LD_PRELOAD` shim:** [`chromium/text-shim.c`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c) (2,054 lines), [`chromium/Makefile`](file:///tmp/fontations-research/fontlab/chromium/Makefile) (`$(CC) -O2 -Wall -Wextra -shared -fPIC -o $@ $< -ldl` — zero compile-time FreeType/Skia headers).
- **Python CLI/TUI & config generator:** [`fontlab/chromium.py`](file:///tmp/fontations-research/fontlab/fontlab/chromium.py) (746 lines), [`fontlab/settings.py`](file:///tmp/fontations-research/fontlab/fontlab/settings.py), [`fontlab/desktop.py`](file:///tmp/fontations-research/fontlab/fontlab/desktop.py), [`fontlab/fontconfig.py`](file:///tmp/fontations-research/fontlab/fontlab/fontconfig.py), [`fontlab/apply.py`](file:///tmp/fontations-research/fontlab/fontlab/apply.py), [`fontlab/cli.py`](file:///tmp/fontations-research/fontlab/fontlab/cli.py), plus font instancing/grafting builders (`fontlab/builders/`).
- **Installer/Uninstaller:** [`install.sh`](file:///tmp/fontations-research/fontlab/install.sh) builds `chromium/fontlab-text-shim.so`, installs it atomically via `mv -f` to `~/.local/share/fontlab/runtime/fontlab-text-shim.so`, and writes `LD_PRELOAD` into `~/.config/environment.d/90-fontlab.conf`, `~/.config/uwsm/env` (if UWSM present), and `systemctl --user set-environment`.
- **Tests & Docs:** [`tests/test_fontlab.py`](file:///tmp/fontations-research/fontlab/tests/test_fontlab.py) (84 unit tests — all 84 pass in 3.26s), [`docs/internals/architecture.md`](file:///tmp/fontations-research/fontlab/docs/internals/architecture.md), [`docs/internals/rendering-pipeline.md`](file:///tmp/fontations-research/fontlab/docs/internals/rendering-pipeline.md), [`docs/internals/shim-maintenance.md`](file:///tmp/fontations-research/fontlab/docs/internals/shim-maintenance.md), [`docs/research/experiments.md`](file:///tmp/fontations-research/fontlab/docs/research/experiments.md).

---

## 2. Line-Cited Source Audit

### 2.1 Discovery & Hooking Mechanism (`SkFontationsScalerContext`)

Fontlab does **not** use PLT/GOT hooking, DWARF debug symbols, or dynamic symbol lookup for Skia (Chromium/Electron binaries are stripped and link Skia statically). Instead, it performs **in-memory x86-64 binary signature scanning, call-graph BFS, vtable lookup, machine-code offset extraction, and inline function-entry trampoline patching** inside `__attribute__((constructor)) shim_init()` ([`text-shim.c:1810-1880`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1810-L1880)):

1. **Process gating (`shim_init`, [`text-shim.c:1825-1844`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1825-L1844)):**
   Reads `/proc/self/exe` and checks `access()` for `icudtl.dat` alongside one of `resources.pak`, `v8_context_snapshot.bin`, `chrome_100_percent.pak`, or `libcef.so` (or `cef/icudtl.dat` + `cef/libcef.so`). Non-Chromium processes exit `shim_init()` without calling `dlopen("libfreetype.so.6")`, **after** already executing 8 `dlsym(RTLD_NEXT, ...)` calls ([`text-shim.c:1815-1822`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1815-L1822)).
2. **Object & anchor scan (`scan_object`, [`text-shim.c:1572-1627`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1572-L1627)):**
   Uses `dl_iterate_phdr()` to inspect the main executable plus `libcef.so*`, `libelectron*`, and `libskia.so*`. Searches `PF_R`-only `PT_LOAD` segments for a unique 144-byte match of Skia's compiled-in `LCD_STOCK` 36-element `uint32_t` LCD filter table ([`text-shim.c:858-861`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L858-L861)).
3. **RIP-relative `LEA` anchor → enclosing prologue (`install_skia_hooks`, [`text-shim.c:1499-1519`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1499-L1519)):**
   Scans the largest `PF_X` segment for `48/4c 8d <mod=00,rm=101> <disp32>` (`lea rel(%rip), %r64`) pointing to `LCD_STOCK`. Walks backward in 16-byte steps (`find_enclosing_prologue`, [`text-shim.c:1449-1461`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1449-L1461)) for `push %rbp; mov %rsp, %rbp` (`55 48 89 e5`, optionally preceded by `endbr64` `f3 0f 1e fa`) preceded by `0xcc`/`0x90`/`0xc3` padding. Requires `fn_hits == 1`.
4. **1–3 hop caller BFS (`install_skia_hooks`, [`text-shim.c:1521-1552`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1521-L1552)):**
   Scans the entire `.text` segment up to 3 times for direct `call rel32` (`0xe8`) and tail-call `jmp rel32` (`0xe9`) instructions targeting the current frontier. Each discovered caller prologue is tested by `looks_like_fontations_gen_image()` ([`text-shim.c:1481-1497`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1481-L1497)), which looks within the first 128 bytes for `movzwl 0x2a(%rsi), %reg; cmpw $1, %reg` (or `cmpw $1, 0x2a(%rsi)` — testing `SkGlyph::fScalerContextBits == PATH (1)`).
5. **Vtable location (`find_vtable_for_gen_image`, [`text-shim.c:1480-1497`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1480-L1497), [`1501-1518`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1501-L1518)):**
   Scans non-executable readable `PT_LOAD` segments (8-byte aligned) for a pointer equal to `gen_img_va` at slot `vt[3]`, verifying `vt[0..6]` all point into `[exec_start, exec_end)`. Sets `gm = vt[2]` (`generateMetrics`) and `gi = vt[3]` (`generateImage`).
6. **Dynamic offset detection (`detect_ctx_offsets`, [`text-shim.c:1325-1378`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1325-L1378)):**
   Scans the first 220 bytes of `generateMetrics` for `mov disp32(%rsi/%r14), %rdi` (`48/49 8b be`) → `ctx_bref_off` (`0x70..0x180`, typically `+0xb8`) and the next `mov disp32(%rsi/%r14), %rsi` (`48/49 8b b6`) → `ctx_ncoords_off` (typically `+0xc0`). Then follows the first `0xe8` direct `call` after that load (`unhinted_advance_width_or_zero`) and scans 96 bytes for `mov disp8(%rsi), %r64; ...; cmp $9, %r64` to distinguish Chromium 159+'s `NC_LAYOUT_SMALLVEC` (`+0x18`) from Chromium ≤158 / Electron's `NC_LAYOUT_ENUM_V1` (`+0x00`).
7. **Inline trampoline patching (`install_trampoline`, [`text-shim.c:1278-1317`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1278-L1317)):**
   Decodes position-independent prologue instructions via `safe_prologue_len()` (`>= 14` bytes, [`text-shim.c:1239-1276`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1239-L1276)), allocates a fresh anonymous page (`mmap(RW)` → copy prologue + `ff 25 00 00 00 00 <ret_addr>` → `mprotect(RX)`), flips the target `.text` page `RX → RW`, writes `ff 25 00 00 00 00 <hook_addr>` + NOP padding (`0x90`), publishes the leading 8 bytes with `__atomic_store_n`, and restores `RX`. Patches `generateImage` first, then `generateMetrics`.
8. **Lazy fallback (`hook_get_img`, [`text-shim.c:1429-1445`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1429-L1445), [`1554-1567`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1554-L1567)):**
   If the 3-hop BFS fails, attempts to hook `SkScalerContext::getImage` and inspect `*(uintptr_t *)this` on the first live call to discover the vtable lazily.
9. **Gamma/contrast switch injection:**
   - Browser process: hooks `__libc_start_main()` ([`text-shim.c:1886-1908`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1886-L1908)) to append `--text-contrast=` and `--text-gamma=` to `argv` before `--` (for `BROWSER_EXES` without `--type=`).
   - Zygote renderers: hooks `sendmsg()` ([`text-shim.c:1926-1968`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1926-L1968)), parses Chromium's `base::Pickle` `"renderer"` fork message, and splices the two flags into the serialized `argv`.
   - No-zygote renderers & child env isolation: hooks `execve`/`execv`/`execvp`/`execvpe`/`posix_spawn`/`posix_spawnp` ([`text-shim.c:1994-2054`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1994-L2054)) using stack buffers to inject flags into `--type=renderer` and strip the shim's own `FONTCONFIG_FILE` from child processes.

---

### 2.2 Font Data, Variations, Glyphs, Matrix & Rasterization Parameters

| Parameter | How Fontlab Obtains It | Code Reference |
|---|---|---|
| **Font bytes & TTC index** | Dereferences `bref = *(ctx + ctx_bref_off)` (`BridgeFontRef`), reads raw pointer `fdata = *(bref + 0)`, length `flen = *(bref + 8)`, `ttc = *(bref + 32)`. Validates `128 <= flen <= 128 MiB`, `ttc <= 1024`, SFNT magic (`00010000`, `OTTO`, `ttcf`, `true`). Zero-copy passed to `FT_New_Memory_Face` and cached in a 256-entry LRU (`face_cache`, keyed by `(data, len, ttc, 128-byte FNV-1a head+tail hash)`). | [`text-shim.c:883-895`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L883-L895), [`659-747`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L659-L747) |
| **Variation coordinates** | Dereferences `nc = *(ctx + ctx_ncoords_off)` (`BridgeNormalizedCoords`). Decodes `F2Dot14` (`int16_t` in `[-16384, 16384]`) from either `NC_LAYOUT_ENUM_V1` (tag at `+0`, inline at `+16` or heap ptr `+16`/len `+24`) or `NC_LAYOUT_SMALLVEC` (`loc = nc + ctx_nc_base`, disc at `+16`, inline at `+0` if `<=8` else heap ptr `+0`/len `+8`). Shifts `<< 2` to 16.16 `FT_Fixed` and calls `FT_Set_Var_Blend_Coordinates(face, e->naxis, fixed)` with full zero-padded axis count (avoiding FreeType's `(0, NULL)` `doblend` reset bug). | [`text-shim.c:762-852`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L762-L852) |
| **Glyph ID & subpixel phase** | Reads `uint32_t packed` from `glyph + 0x2c` (`SkPackedGlyphID`): `gid = (packed >> 2) & 0xffff`, `subx = packed & 3`, `suby = (packed >> 18) & 3`. Passes `FT_Vector delta = {subx * 16, -suby * 16}` (26.6 quarter-pixel phase) to `FT_Set_Transform`. | [`text-shim.c:942-946`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L942-L946), [`969-970`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L969-L970) |
| **Matrix & scale** | Reads `SkScalerContextRec` at `ctx + 8`: `tsz (+4)`, `pre_sx (+8)`, `pre_skx (+12)`, `m00..m11 (+16..+28)`, `frame_w (+32)`. Rejects rotations/vertical skew (`m01 != 0 || m10 != 0`), strokes (`frame_w >= 0`), `fPathEffect` (`ctx + 0x48`), `fMaskFilter` (`ctx + 0x50`), and sizes outside `[4.0, 128.0]` px. Sets `FT_Set_Char_Size(sx*64+0.5, sy*64+0.5, 0, 0)` and passes `pre_skx` slant via `FT_Matrix`. | [`text-shim.c:906-927`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L906-L927), [`964-970`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L964-L970) |
| **AA / Hinting / LCD** | Hard-gates on `fmt == 1` (`SkMask::kA8_Format`, `rec + 52`) — **LCD subpixel masks (`kLCD16_Format`) are rejected and passed through to Fontations**. Reads `flags` (`rec + 54`): `hint = (flags >> 7) & 3`, `kEmbolden_Flag = 0x0008`, `kForceAutohinting_Flag = 0x0020`, `kLinearMetrics_Flag = 0x1000`. Always renders with `FT_RENDER_MODE_NORMAL` and checks `pixel_mode == FT_PIXEL_MODE_GRAY`. | [`text-shim.c:917-920`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L917-L920), [`948-962`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L948-L962), [`986-1009`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L986-L1009) |
| **Metrics → Image bridge** | `hook_gen_metrics` first calls original `SkFontationsScalerContext::generateMetrics`, checks `extra == 1 && mask_fmt == 1`, renders via FreeType, caches bitmap in a 1-slot `last_glyph` buffer, overwrites `GlyphMetrics` `bounds (+0x08)`, sets `extraBits (+0x1a) = 0x101u`, sets `computeFromPath (+0x1d) = 0`, and updates `advance.x (+0x00)` only for non-linear `medium`/`full` hinting. `hook_gen_image` copies from `last_glyph` (or re-renders) through Skia's `fPreBlend.fG` LUT (`ctx + 0x68`). | [`text-shim.c:1015-1155`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1015-L1155) |

---

### 2.3 Interaction with Clearstem's Patched FreeType (`truetype:no-stem-darkening=0`)

This is the single most important technical finding of Phase 1. Clearstem implements TrueType stem darkening inside `TT_Load_Glyph()` → `tt_apply_stem_darkening()` (`freetype-2.15.0/src/truetype/ttgload.c:2634-2697, 3028`), controlled via `truetype:no-stem-darkening` and `truetype:darkening-parameters` (plus optional `FT_Face_Properties` / `CLEARSTEM_DARKEN` / `CLEARSTEM_FT_GAMMA`). Crucially, `tt_apply_stem_darkening()` explicitly skips `FT_LOAD_NO_SCALE` (`ttgload.c:2655`) so it does **not** run when FreeType's autofitter loads unscaled TrueType outlines.

Fontlab's interaction with Clearstem has **four distinct conflicts**:

1. **Dynamic library resolution (`text-shim.c:481`):**
   Despite `README.md:128` claiming *"loads `/usr/lib/libfreetype.so.6`"*, the actual code calls `dlopen("libfreetype.so.6", RTLD_LAZY | RTLD_LOCAL)`. Because Chromium itself dynamically links `libfreetype.so.6`, setting `LD_LIBRARY_PATH=<clearstem-ft-build>` at browser startup **does** cause both Chromium and Fontlab to load Clearstem's `libfreetype.so.6` (verified empirically inside sandboxed renderers).
2. **`configure_ft_library()` overrides 4 drivers and ignores `truetype` (`text-shim.c:414-431`):**
   `FT_Init_FreeType(&ft_lib)` initially parses `FREETYPE_PROPERTIES` from the environment (so `truetype:no-stem-darkening=0` and `truetype:interpreter-version=35` ARE parsed into `ft_lib`). Immediately afterward, however, `configure_ft_library()` unconditionally calls `FT_Property_Set` on `autofitter`, `cff`, `type1`, and `t1cid` — setting `no-stem-darkening=1` when `ft_darken == 0`, or `no-stem-darkening=0` + `DARKEN_PARAMS` when `ft_darken == 1`. It never touches the `truetype` driver, **but** it silently wipes any user `FREETYPE_PROPERTIES` for `autofitter`/`cff`/`type1`/`t1cid` when `ft_darken == 0`.
3. **Hardcoded `FT_LOAD_TARGET_LIGHT` completely bypasses Clearstem (`text-shim.c:948-962`):**
   ```c
   if (fe->is_icon) {
     lflags |= FT_LOAD_NO_HINTING;
   } else if (ft_darken) {
     lflags |= FT_LOAD_TARGET_LIGHT;
   } else {
     if (hint == 0)      lflags |= FT_LOAD_NO_HINTING;
     else if (hint == 1) lflags |= FT_LOAD_TARGET_LIGHT;
     else                lflags |= FT_LOAD_DEFAULT;
     if (flags & 0x0020) lflags |= FT_LOAD_FORCE_AUTOHINT;
   }
   ```
   In FreeType's `FT_Load_Glyph()` (`src/base/ftobjs.c:980-1022`), `FT_LOAD_TARGET_LIGHT` sets `autohint = TRUE` for TrueType fonts, routing them through the **autofitter** (which loads outlines with `FT_LOAD_NO_SCALE`), so `tt_apply_stem_darkening()` **never runs**. Therefore:
   - With Fontlab's `chromium_darkening != off` (`ft_darken == 1`), **Clearstem's TrueType darkening is 100% bypassed** regardless of `chromium_hinting` or `FREETYPE_PROPERTIES`.
   - With `FREETYPE=1` and `ft_darken == 0` at default `hintslight`, `hint == 1` **still sets `FT_LOAD_TARGET_LIGHT`**, so **Clearstem is still 100% bypassed** (and Fontlab explicitly disabled autofitter darkening, leaving *zero* stem darkening).
   - Clearstem only runs when `ft_darken == 0` **and** either `hint == 0` (`hintnone` → `FT_LOAD_NO_HINTING`, bypassing autohint completely) or `hint >= 2` (`hintmedium`/`hintfull` → `FT_LOAD_DEFAULT`) **only on bytecode-hinted TTFs** (unhinted TTFs lacking `fpgm`/`prep`, such as `InterVariable.ttf`, still trigger FreeType's `ftobjs.c:1016-1020` auto-fallback to the autofitter!).
   - Ironically, for **icon fonts** (`fe->is_icon == 1`), Fontlab sets `FT_LOAD_NO_HINTING` (`text-shim.c:950`) intending to *prevent* autofitter darkening — which under Clearstem `truetype:no-stem-darkening=0` has the **exact opposite effect**, routing TrueType icon fonts straight into Clearstem's `TT_Load_Glyph()`!
4. **Python layer (`fontlab/chromium.py:55-65` & `fontlab/desktop.py:93-102`):**
   `chromium.freetype_curve()` checks `if values.get("autofitter:no-stem-darkening") != "0": return None`. Thus `fontlab set chromium_darkening=match` fails to detect Clearstem's `truetype:no-stem-darkening=0` and disables the FreeType hook completely. Meanwhile `desktop.py`'s `OWN_PROPERTIES` does not include `truetype:*`, so setting `freetype_darkening=strong` preserves `truetype:no-stem-darkening=0` alongside `autofitter:no-stem-darkening=0` in `/etc/environment`.

---

### 2.4 Double Emboldening & Double Gamma Correction Audit

- **Double Emboldening:**
  1. **`kEmbolden_Flag` (`flags & 0x0008`, [`text-shim.c:975-978`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L975-L978)):** Calls `FT_Outline_Embolden(outline, sy * 64 / 24)` *after* `FT_Load_Glyph()`. Whenever `kEmbolden_Flag` is set on a non-stroked glyph, `FT_Outline_Embolden` stacks directly on top of autofitter darkening (when `ft_darken=1`) or Clearstem `tt_apply_stem_darkening` (when `TT_Load_Glyph` ran). Note that empirically in Chromium 159, Blink's CSS synthetic bold (`font-weight: 700` on a static 400-only `@font-face`) actually renders via `frame_w >= 0` (stroke+fill) and **passes through 100% to Fontations** (`0` FT glyphs, `34` passthrough in our isolated test), avoiding double emboldening on standard web CSS synthetic bold — at the cost of rendering fake-bold web text with Fontations rather than FreeType.
  2. **Static browser UI fallback (`ui_static_embolden`, [`text-shim.c:722-732`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L722-L732), [`978-984`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L978-L984)):** Intentionally stacks `FT_Outline_EmboldenXY(xstr, 0)` on top of `ft_lib_ui` (`UI_STRONG_PARAMS` `500,500,...`) for static Regular browser UI fonts.
  3. **Variable browser UI fonts ([`text-shim.c:513-521`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L513-L521), [`741-746`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L741-L746)):** Properly opens a companion `ft_lib_nodark` face (`no-stem-darkening=1`) so optical `wght=475/500/550` lifts do not stack autofitter darkening — **however**, because `configure_ft_library(ft_lib_nodark, 0, NULL)` does not disable `truetype:no-stem-darkening`, under Clearstem + `hintnone` it would still stack Clearstem darkening onto lifted UI weight!

- **Double Gamma Correction:**
  - `copy_mask_with_preblend()` ([`text-shim.c:1015-1029`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1015-L1029)) applies Skia's `fPreBlend.fG` LUT (`*(ctx + 0x68)`) to every FreeType-rendered A8 bitmap.
  - On stock Linux Chromium (`--text-gamma=1.2 --text-contrast=0.2`), `fPreBlend.fG` is non-identity: empirically (`b5 vs b1`), it **thins dark-on-light text by `-1.0%` to `-1.6%`** (`max_d=6`) and **thickens light-on-dark text by `+5.3%` to `+6.2%`** (`max_d=18`).
  - If Clearstem's opt-in `CLEARSTEM_FT_GAMMA` is also active (`ftsmooth.c:856-869`) while Skia's `gamma != 1.0` or `contrast != 0.0`, **severe double gamma correction occurs**: empirically (`c5 vs c3`, `CLEARSTEM_FT_GAMMA=1.8` + Skia `1.2/0.2`), ink inflates by **`+12.1%` to `+20.9%` on light mode** (`max_d=74`) and **`+22.6%` to `+29.2%` on dark mode** (`max_d=83`) across `75,336` pixels.
  - Mitigation requires setting `CONTRAST=0.0` and `GAMMA=1.0` in `chromium-text.conf` (making `fPreBlend.fG` identity) **and** keeping `CLEARSTEM_FT_GAMMA` unset (or strictly choosing only one gamma stage).

---

### 2.5 Sandbox, Memory Safety, Concurrency & Process Isolation

| Area | Finding | Severity | Reference |
|---|---|---|---|
| **Chromium userns + seccomp-bpf sandbox** | **Passes cleanly.** `dlopen("libfreetype.so.6")`, `init_status()` (`open`/`ftruncate`/`mmap(MAP_SHARED)`/`close`), and startup `install_trampoline()` all execute inside `shim_init()` *before* seccomp-bpf engages. Inside the sandboxed renderer (`pid=1`), font bytes are read zero-copy from `fBridgeFontRef` and telemetry uses lock-free `__atomic_fetch_add` on the inherited `MAP_SHARED` page (zero syscalls). | Positive | [`text-shim.c:111-166`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L111-L166), [`1810-1880`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1810-L1880) |
| **SUID `chrome-sandbox` / Flatpak / Snap** | On kernels with `kernel.unprivileged_userns_clone=0` (or AppArmor userns restrictions), Chromium falls back to SUID `chrome-sandbox` (`-rwsr-xr-x`). The kernel sets `AT_SECURE=1`, causing `ld.so` to **strip `LD_PRELOAD` and `LD_LIBRARY_PATH`** from the zygote and all renderers. Flatpak/Snap sandboxes likewise block host `LD_PRELOAD`. | High (portability) | [`chromium.py:8-10`](file:///tmp/fontations-research/fontlab/fontlab/chromium.py#L8-L10) |
| **Hardware Intel CET / IBT breakage** | `install_trampoline()` overwrites `fn[0..13]` with `ff 25 00 00 00 00 <addr>`, **clobbering `endbr64` (`f3 0f 1e fa`)** at the entry of virtual methods `generateMetrics` and `generateImage`. On CPUs + kernels enforcing user-space IBT, any indirect vtable call to those methods triggers a `#CP` (`SIGSEGV`) fault. Docs inaccurately claim "CFI-safe" (only Clang software vtable CFI is preserved). | High (security / stability) | [`text-shim.c:1303-1315`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1303-L1315) |
| **Lazy fallback `mprotect` race & W^X** | If the 3-hop startup BFS fails (as observed on VS Code), `hook_get_img` calls `hook_fontations_vtable()` → `install_trampoline()` *lazily* during multi-threaded rendering post-sandbox, flipping an active `.text` page `RX → RW → RX`. Any concurrent thread executing code on that 4 KiB page will immediately **SIGSEGV**; hardened W^X/MDWE/SELinux `execmod` policies will block it. | High | [`text-shim.c:1429-1445`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1429-L1445), [`1295-1316`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1295-L1316) |
| **Unsafe raw-pointer dereferences (`readable_ptr`)** | `readable_ptr(p)` only checks `a >= 0x10000 && !(a & 7) && a < (1<<47)`, **not** whether the address is mapped. If a Skia/Fontations update shifts any hardcoded offset (`BridgeFontRef`, `SkScalerContext`, `SkGlyph`, `GlyphMetrics`), dereferencing a bogus aligned integer crashes the renderer (`SIGSEGV`) rather than failing closed. | Medium–High | [`text-shim.c:396-399`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L396-L399), [`883-946`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L883-L946) |
| **`FT_Face` / `SkData` lifetime & hash collision** | `FT_New_Memory_Face` retains raw pointers to `SkData` inside `face_cache[256]`. Eviction is safe (`close=NULL` memory stream never dereferences unmapped `SkData`), and hits verify `(data, len, ttc, hash)` where `data` is live on the current call; however `font_fingerprint()` only hashes the first 64 and last 64 bytes (`128` bytes total), carrying a theoretical collision risk if a freed `SkData` address is reused by a same-size subset font with matching header/tail. | Low–Medium | [`text-shim.c:405-412`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L405-L412), [`659-683`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L659-L683) |
| **Global mutex serialization & double metrics** | A single process-wide `pthread_mutex_t ft_lock` serializes all `FT_Load_Glyph` + `FT_Render_Glyph` calls across all Blink/Skia raster threads. Additionally, `hook_gen_metrics()` always invokes original Fontations `generateMetrics()` *before* FreeType on every cache miss (double work). `pthread_atfork()` properly locks/unlocks `hook_lock` and `ft_lock` around `fork()` (`text-shim.c:1630-1645`). | Low (perf) | [`text-shim.c:348`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L348), [`1032-1097`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1032-L1097) |
| **Blank glyph on `hook_gen_image` failure** | Once `hook_gen_metrics` tags `extraBits = 0x101u`, if `hook_gen_image` misses `last_glyph` and `ft_render_glyph_locked` fails (`ok != 1`), it zeros `img_buf` (`memset(img_buf, 0, gw * gh)`) instead of falling back to Fontations, rendering an invisible blank glyph. | Low | [`text-shim.c:1150-1152`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1150-L1152) |
| **Session-wide `LD_PRELOAD` blast radius** | Preloaded globally into every process in the graphical session. Runs 8× `dlsym` + `readlink` + `access` per process spawn; prints `wrong ELF class: ELFCLASS64` stderr noise on 32-bit binaries (Steam/Wine); remains in `LD_PRELOAD` for all child processes of Chromium/VS Code when `use_ft=1` ([`text-shim.c:1865`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1865)). | Medium | [`text-shim.c:1810-1880`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1810-L1880) |
| **Multi-instance telemetry collision** | Sandboxed zygotes (`pid == 1`) write to `$XDG_RUNTIME_DIR/fontlab/status-<exe>-zygote.bin` (`O_TRUNC`), so concurrent instances of the same browser overwrite each other's status file. | Low | [`text-shim.c:130-136`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L130-L136) |

---

### 2.6 Compatibility, Architecture & Long-Term ABI Fragility

1. **Architecture (`x86_64` vs `ARM64`/`aarch64`):**
   Lines [`267`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L267) and [`1779-1782`](file:///tmp/fontations-research/fontlab/chromium/text-shim.c#L1779-L1782) wrap the **entire** FreeType hook, ELF scanner, and trampoline engine in `#if defined(__x86_64__)`. On `aarch64`, `patch_skia()` is an empty function and `fontlab_probe_elf()` returns `-1`. Porting to ARM64 would require completely rewriting: (a) ADRP+ADD PC-relative anchor discovery, (b) `BL`/`B` call-graph BFS, (c) `STP x29, x30` prologue detection + instruction relocator + `__builtin___clear_cache()`, (d) ARM64 `LDRH` pattern matching for `generateImage` and `detect_ctx_offsets()`, and (e) ARM64 ABI struct offsets.
2. **Empirical cross-engine probe on this machine (`fontlab_probe_elf()`):**

   | Discovered Binary | Engine / Notes | Probe Result |
   |---|---|---|
   | `/usr/lib/chromium/chromium` | Chromium 159.0.8154.112 | **PASS** (hop 1) |
   | `/opt/google/chrome/chrome` | Google Chrome | **PASS** (hop 1) |
   | `/usr/lib/electron43/electron` | Electron 43 | **PASS** (hop 2) |
   | `/usr/lib/electron45/electron` | Electron 45 | **PASS** (hop 2) |
   | `/tmp/.mount_T3-CodBMmLNp/t3code` | Electron AppImage | **PASS** (hop 2) |
   | `/usr/share/code/code` | **VS Code 1.151.1** (`Chrome/150.0.7871.250`, `Electron/43.8.13`) | **FAIL** (`-4: generateImage not found in 3 hops`) |
   | `/opt/google/chrome/liboptimization_guide_internal.so` | Non-Skia-rendering helper `.so` | **False-positive probe** (hop 3; ignored by `skia_object()` at runtime) |
   | `/usr/lib/electron45/chromedriver` | Helper binary | FAIL (`-2: LCD table not found`) |

   Inspecting `/usr/share/code/code` directly confirmed that **both** `LCD_STOCK` (`0x23a0860`, unique) and `looks_like_fontations_gen_image()`'s exact byte sequence `0f b7 46 2a 66 83 f8 01` (`0x3b2022a`, unique) ARE present in VS Code — yet compiler inlining/call-graph depth broke the 3-hop BFS! This proves that even within the *same* Electron major series (`Electron 43`: system `/usr/lib/electron43/electron` passes at hop 2, while Microsoft's VS Code `Electron 43.8.13` build fails!), build flags/LTO/PGO break Fontlab's static discovery.

3. **Hardcoded ABI Fragility Surface (will break silently or crash on Skia/Chromium/Rust updates):**
   - **Hardcoded Skia/Fontations offsets:** `BridgeFontRef` (`+0`, `+8`, `+32`), `SkScalerContext` (`fRec +8`, `fPathEffect +0x48`, `fMaskFilter +0x50`, `fPreBlend.fG +0x68`), `SkScalerContextRec` (`+4..+32`, `+52`, `+54`), `SkGlyph` (`+0`, `+2`, `+0x28`, `+0x2a`, `+0x2c`), `GlyphMetrics` sret (`+0x00`, `+0x08`, `+0x18`, `+0x1a`, `+0x1d`), vtable slot indices (`vt[2]`, `vt[3]`), `ZygoteHostImpl` `base::Pickle` wire layout (`text-shim.c:1931-1968`).
   - **Compiler/LTO assumptions:** Assumes frame pointers (`55 48 89 e5` in `find_enclosing_prologue()`), 16-byte function alignment preceded by `cc/90/c3`, `<= 3` caller hops from `LCD_STOCK`, non-RIP-relative first 14 bytes of `generateMetrics`/`generateImage`, and `generateMetrics` loading `fBridgeFontRef` from `%rsi`/`%r14` into `%rdi` before calling `unhinted_advance_width_or_zero`. Note that Chromium 158 → 159 already required a dedicated patch (`a04da12`) for Rust `skrifa::instance::Location` changing from an enum to a `SmallVec` at `+0x18`.

---

## 3. Build & Empirical Test Results

### 3.1 Build & Unit Tests
- `make -C /tmp/fontations-research/fontlab/chromium`: compiled cleanly with `cc -O2 -Wall -Wextra -shared -fPIC` (`0` warnings, `58,848` bytes).
- `python3 -m unittest discover -s tests`: **84/84 tests passed** in `3.261s`.

### 3.2 Controlled Headless Chromium Matrix (Sandbox Enabled)

We tested a controlled 900×920 HTML page ([`test_page.html`](file:///tmp/fontations-research/fontlab_tests/test_page.html)) rendering **Inter Static** (`/usr/share/fonts/inter/Inter.ttc`), **Inter Variable** (`/usr/share/fonts/inter/InterVariable.ttf`), **IBM Plex Sans Static** (`@font-face` `IBMPlexSans-Static-Regular.ttf`), and **IBM Plex Sans Variable** (`@font-face` `IBMPlexSans[wdth,wght].ttf`) at **`14px`, `16px`, `22px`, `23px`** on light (`#000` on `#fff`) and dark (`#f0f0f0` on `#121212`) backgrounds, plus CSS synthetic bold (`font-weight: 700` on static 400-only IBM Plex) and color emoji (`🚀 🎉 🔥 🌈`). All screenshots are archived in `/tmp/fontations-research/fontlab_tests/screenshots/`.

| Case | Configuration | Sandbox | Hooked Procs | FT Glyphs | Skia Fallback | Passthrough |
|---|---|---|---:|---:|---:|---:|
| `a1_stock_slight` | Stock Chromium, `hintslight`, default `1.2 / 0.2` | Default (ON) | 0 | 0 | 0 | 0 |
| `a2_stock_none` | Stock Chromium, `hintnone`, default `1.2 / 0.2` | Default (ON) | 0 | 0 | 0 | 0 |
| `b1_fl_stockft_ftcurve_slight` | Fontlab + Stock FT, `FREETYPE=1 DARKEN_PARAMS=freetype`, `1.0 / 0.0`, `slight` | Default (ON) | 4 | 1,286 | 1 | 106 |
| `b2_fl_stockft_nodark_slight` | Fontlab + Stock FT, `FREETYPE=1` (no `DARKEN_PARAMS`), `1.0 / 0.0`, `slight` | Default (ON) | 4 | 1,286 | 1 | 106 |
| `b3_fl_stockft_nodark_none` | Fontlab + Stock FT, `FREETYPE=1` (no `DARKEN_PARAMS`), `1.0 / 0.0`, `none` | Default (ON) | 4 | 1,286 | 1 | 106 |
| `b4_fl_stockft_nodark_full` | Fontlab + Stock FT, `FREETYPE=1` (no `DARKEN_PARAMS`), `1.0 / 0.0`, `full` | Default (ON) | 4 | 885 | 1 | 91 |
| `b5_fl_stockft_ftcurve_defgamma` | Fontlab + Stock FT, `DARKEN_PARAMS=freetype`, Skia default `1.2 / 0.2`, `slight` | Default (ON) | 4 | 1,286 | 1 | 87 |
| `c1_fl_clearstem_ftcurve_slight` | Fontlab + **Clearstem FT** (`truetype:no-stem-darkening=0`) + `DARKEN_PARAMS`, `slight` | Default (ON) | 4 | 1,286 | 1 | 106 |
| `c2_fl_clearstem_nodark_slight` | Fontlab + **Clearstem FT** (`truetype:no-stem-darkening=0`), `FREETYPE=1` only, `slight` | Default (ON) | 4 | 1,286 | 1 | 106 |
| `c3_fl_clearstem_nodark_none` | Fontlab + **Clearstem FT** (`truetype:no-stem-darkening=0`), `FREETYPE=1` only, `none` | Default (ON) | 4 | 1,292 | 1 | 106 |
| `c4_fl_clearstem_nodark_full` | Fontlab + **Clearstem FT** (`truetype:no-stem-darkening=0`), `FREETYPE=1` only, `full` | Default (ON) | 4 | 885 | 1 | 91 |
| `c5_fl_clearstem_doublegamma` | Fontlab + **Clearstem FT** + `CLEARSTEM_FT_GAMMA=1.8` + Skia `1.2 / 0.2`, `none` | Default (ON) | 4 | 1,286 | 1 | 87 |

### 3.3 Pairwise Pixel Diff Measurements

| Comparison | Total Diff Pixels | Ink Ratio Range (14/16/22/23px Light) | Ink Ratio Range (14/16px Dark) | Max Pixel Δ | Finding |
|---|---:|---|---|---:|---|
| **`c1` vs `b1`** (Clearstem + Fontlab `ft_darken=1` vs Stock FT) | **`0`** | `1.0000` (all bands) | `1.0000` | `0` | **Clearstem 100% bypassed** by `FT_LOAD_TARGET_LIGHT`. |
| **`c2` vs `b2`** (Clearstem + `FREETYPE=1` + `slight` vs Stock FT) | **`0`** | `1.0000` (all bands) | `1.0000` | `0` | **Clearstem 100% bypassed** by `hintslight` → `FT_LOAD_TARGET_LIGHT`. |
| **`c3` vs `b3`** (Clearstem + `FREETYPE=1` + `hintnone` vs Stock FT) | **`66,323`** | Inter-S `1.057–1.089` / Inter-V `1.057–1.090` / Plex-S `1.062–1.097` / Plex-V `1.061–1.098` | `1.057–1.069` | `80` | **Clearstem activates cleanly on all 4 font variants** (`FT_LOAD_NO_HINTING` reaches `TT_Load_Glyph`). |
| **`c4` vs `b4`** (Clearstem + `FREETYPE=1` + `hintfull` vs Stock FT) | **`53,026`** | Inter-S `1.056–1.090` / **Inter-V `1.0000` (`0` px)** / Plex-S `1.063–1.108` / Plex-V `1.061–1.098` | `1.057–1.069` | `78` | Clearstem activates on hinted TTFs, **skips unhinted `InterVariable.ttf`** (`fpgm/prep` autohint fallback). |
| **`b1` vs `a1`** (Fontlab Stock FT autofitter vs Stock Chromium `slight`) | **`75,980`** | Inter `1.062–1.112` / Plex `1.152–1.238` | `1.020–1.134` | `248` | Large `max_d=233–248` at 16/22px confirms Skrifa vs FreeType autofitter grid-snap divergence. |
| **`c3` vs `a2`** (Fontlab Clearstem `hintnone` vs Stock Chromium `hintnone`) | **`81,882`** | Inter `1.128–1.239` / Plex `1.151–1.266` | `1.119–1.143` | `144` | Combined effect of Clearstem darkening + `1.0/0.0` vs stock Fontations `1.2/0.2`. |
| **`b5` vs `b1`** (Skia `1.2/0.2` vs `1.0/0.0` on Fontlab Stock FT) | **`55,872`** | `0.9836–0.9899` (thinner) | `1.0531–1.0617` (thicker) | `18` | Demonstrates Skia `SkMaskGamma` asymmetric light/dark shift. |
| **`c5` vs `c3`** (`CLEARSTEM_FT_GAMMA=1.8` + Skia `1.2/0.2` vs `c3`) | **`75,336`** | `1.1207–1.2088` | `1.2262–1.2924` | `83` | **Severe double-gamma over-darkening.** |
| **Emoji region (`x >= 215, y = 840..880`)** | **`0`** | — | — | `0` | Color emoji (`chroma=255`) pass through completely untouched. |

### 3.4 Empirical Verification of Fontlab's "Pixel-for-Pixel Parity with Firefox / FreeType" Claim

Firefox is not installed on this machine (`which firefox` returned none), so we verified parity directly against `libfreetype.so.6` (`FT_Load_Glyph` + `FT_Render_Glyph` via `ctypes` in isolated subprocesses, [`verify_ft_parity2.py`](file:///tmp/fontations-research/fontlab_tests/verify_ft_parity2.py)) across 6 glyphs (`H, a, e, g, m, n`) × 4 sizes (`14, 16, 22, 23px`) × 2 fonts (`IBMPlexSans-Static-Regular.ttf` and `InterVariable.ttf` with CSS `font-optical-sizing: auto` `opsz = sz`) = **48 glyphs per backend**:

- **Chromium + Fontlab (Stock FT autofitter, `slight`, `gamma=1.0, contrast=0.0`) vs direct Stock `libfreetype.so.6`:** **`48/48` glyphs BIT-EXACT (`max_diff = 0`)**.
- **Chromium + Fontlab (Clearstem FT `truetype:no-stem-darkening=0`, `hintnone`, `gamma=1.0, contrast=0.0`) vs direct Clearstem `libfreetype.so.6`:** **`48/48` glyphs BIT-EXACT (`max_diff = 0`)**.

**Where the claimed Firefox pixel-for-pixel parity HOLDS vs. BREAKS:**
- **Holds:** Individual axis-aligned grayscale A8 outline glyphs (`4..128px`, local, `@font-face`, and variable fonts including `opsz`/`wght`) when `gamma=1.0`, `contrast=0.0`, and matching hinting/darkening parameters are used.
- **Breaks:**
  1. **Subpixel LCD rendering (`rgba=rgb`)**: Fontlab rejects `kLCD16_Format` and forces grayscale `rgba=none`.
  2. **Blink CSS synthetic bold (`font-weight: 700` on static 400-only `@font-face`)**: Chromium passes `frame_w >= 0` (stroke+fill) → Fontlab passes through 100% to Fontations (`0` FT glyphs).
  3. **Rotated/skewed CSS transforms (`m01 != 0 || m10 != 0`), stroked text, path effects, mask filters, or sizes `< 4px` / `> 128px`**: Passed through to Fontations.
  4. **Line-level kerning & subpixel layout**: Blink vs. Gecko HarfBuzz shaping and advance rounding still cause small whole-line diffs even when individual glyphs are bit-exact (acknowledged in Fontlab's own `experiments.md:17`).
  5. **Clearstem parity**: Under default `hintslight` or any `chromium_darkening != off` setting, Fontlab forces the autofitter and diverges completely from a native FreeType/Firefox app running Clearstem `truetype:no-stem-darkening=0` at `hintnone`/`hintfull`.
  6. **Incompatible binaries / environments**: Fails static hook discovery on VS Code 1.151.1 (`-4`), unsupported on `aarch64`, Flatpak, Snap, and SUID `chrome-sandbox` environments.

---

## 4. Artifacts & Reproducibility

All research artifacts remain contained in `/tmp/fontations-research/`:
- Cloned repo & built shim: `/tmp/fontations-research/fontlab/chromium/fontlab-text-shim.so`
- Test scripts & HTML:
  - `/tmp/fontations-research/fontlab_tests/test_page.html`
  - `/tmp/fontations-research/fontlab_tests/run_experiments.py`
  - `/tmp/fontations-research/fontlab_tests/verify_ft_parity2.py`
- Captured screenshots (12 matrix runs + 3 parity grids):
  - `/tmp/fontations-research/fontlab_tests/screenshots/*.png`
  - `/tmp/fontations-research/fontlab_tests/parity/*.png`
