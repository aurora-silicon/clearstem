# Clearstem

**Compositor-agnostic, zero-overhead macOS CoreText-style text rendering for Linux** (`x86_64` & `aarch64` / Apple Silicon).

---

## Visual Examples

### 1. System-Wide Typography: Editorial Serif, UI Sans & Dark OLED Code
*Real Pango + Cairo renders comparing stock Linux (`Liberation` / `DejaVu`, `hintslight`, sRGB `1.0`) against Clearstem (`Inter` / `Source Serif 4` / `GeistMono`, `hintnone`, stem darkening + dual-polarity linear-light blending) with 4× pixel-exact zoom.*

![Clearstem System-Wide Before and After](docs/before-after.png)

### 2. GTK4 GSK GPU Text Rendering (Vulkan & OpenGL)
*Captured live from GTK 4.24 `GskVulkanRenderer` comparing stock GTK4 (`CLEARSTEM_GTK_GAMMA=0`) against `gtk4-clearstem` (`gskgpucolorize.glsl`, 1 GPU `pow()` instruction, **0% CPU overhead**). The 4× bottom loupe uses the **exact same font (`Inter`)** on both sides to isolate the stem darkening + GPU shader delta (**+26.8% richer ink on Light**, restrained **+10.7% on Dark OLED** with `0.90` anti-bloom).*

![GTK4 GSK GPU Before and After](docs/gtk4-before-after.png)

### 3. Live Quickshell / Qt6 Quick Menubar (Omarchy + Hyprland)
*Real screen capture of a live Omarchy Quickshell top bar on 4K `3840×2160 @ 1.25×` fractional scale: stock Qt6 QML distance fields vs Clearstem native FreeType (`QML_DISABLE_DISTANCEFIELD=1`, `QT_SCALE_FACTOR_ROUNDING_POLICY=PassThrough`, `freetype2-clearstem`).*

![Quickshell Menubar Before and After](docs/quickshell-before-after.png)

### 4. 2× Integer Retina (220–254 PPI, Zero Fractional Scaling)
*1:1 physical pixels captured from GTK 4.24 `GskVulkanRenderer` at exact integer `scale = 2` (`11pt = 29.3 ppem`). Stem darkening automatically tapers to `0` at Retina pixel sizes so letterforms stay 100% true to the designer's curves, while dual-polarity linear-light blending delivers **+7.2% crisper Light contrast** and **-1.7% tighter Dark OLED edges**.*

![2x Integer Retina Before and After](docs/retina-2x-before-after.png)

### 5. Live Presets Gallery (`stock` → `balanced` → `crisp` → `heavy`)
*Same font (`Inter`) rendered live through GTK4 Vulkan GSK across all four runtime presets — switch anytime with `clearstem preset <name>` without rebuilding.*

![Clearstem Presets Gallery](docs/presets-gallery.png)

---

## Why Linux text looks softer than macOS

1. **Missing stem darkening**: Stock FreeType disables stem darkening (`no-stem-darkening=1`) and lacks stem darkening altogether for unhinted TrueType outlines (`FT_LOAD_NO_HINTING` — used by modern HiDPI/Wayland apps and web browsers).
2. **Naive sRGB alpha blending**: Both Cairo and GTK4's GSK GPU shader (`gskgpucolorize.glsl`) composite glyph coverage directly in gamma-encoded sRGB rather than polarity-aware linear light, washing out dark text on light pages while causing white text on dark/OLED panels to bloom.
3. **Blurry QML distance-field text**: Qt6 Quick / Quickshell defaults to signed distance-field (SDF) glyph rendering instead of native FreeType outlines, rounding off sharp corners at UI sizes.
4. **Grid-snapped hinting & legacy fallbacks**: `hintslight` snaps stems onto coarse pixel grids on HiDPI/4K panels, and many distros still bind `sans-serif`/`system-ui`/`-apple-system` to legacy metric-clones (`Liberation Sans` / `DejaVu Sans`).

---

## Architecture & Zero-Overhead Pipeline

| Layer | Component | What it does | Steady-state cost |
| :--- | :--- | :--- | :--- |
| **Rasterizer** | `freetype2-clearstem` (`2.15.0`) | Default-on stem darkening for CFF, Type1, CID, autofitter, **and** unhinted/bytecode TrueType outlines at UI & reading sizes (`6–27 ppem`, smoothly tapering to `0`). | Runs once per glyph on rasterization (cached by Cairo/Skia/GSK/Qt). |
| **2D Compositor** | `cairo-clearstem` (`1.18.6`) | 8-bucket foreground-luminance-aware glyph gamma LUT: richer dark-on-light (`1.45`) and tighter light-on-dark (`0.90`) to eliminate OLED white bloom. | **~0% overhead**: mapped A8 masks live inside `pixman_glyph_cache_t` on Pixman's AVX2/SSE2/NEON SIMD path (`43.6 ms` stock vs `44.2 ms` Clearstem over 5,000 Pango/Cairo sentences). |
| **GTK4 GPU** | `gtk4-clearstem` (`4.24.1`) | Polarity-aware linear-light glyph gamma right inside GSK's Vulkan & OpenGL fragment shader (`gskgpucolorize.glsl`), with linear `CAIRO_OPERATOR_SOURCE` atlas upload so monochrome glyphs never double-gamma with Cairo. | **0% CPU overhead**: 1 GPU `pow()` instruction on sRGB text glyphs only (zero effect on shadows, masks, or color emoji). |
| **Qt6 / Quickshell** | `QML_DISABLE_DISTANCEFIELD=1` | Switches Qt6 Quick / Quickshell off blurry GPU distance fields onto native `freetype2-clearstem` outlines with exact fractional scaling (`QT_SCALE_FACTOR_ROUNDING_POLICY=PassThrough`). | Native FreeType atlas cache. |
| **Fontconfig** | `60-clearstem.conf` | Maps `sans-serif`, `system-ui`, `-apple-system`, `BlinkMacSystemFont`, `SF Pro*`, `Helvetica Neue` → **Inter**; `serif`, `New York` → **Source Serif 4**; `monospace`, `SF Mono` → **GeistMono Nerd Font** with `hintnone` + grayscale AA (`rgba=none`). | Zero runtime cost. |

### Toolkit Coverage & Zero Double-Gamma

| Apps / Toolkit | Rendering Path | Clearstem Behavior |
| :--- | :--- | :--- |
| **GTK4 / libadwaita** (Nautilus, Orion, GNOME apps) | `freetype2-clearstem` → `gtk4-clearstem` GSK Vulkan/GL shader | Stem darkening + single-pass GPU dual-polarity gamma (`1.45` / `0.90`), hintless subpixel metrics, native `wp_fractional_scale_v1`. |
| **GTK3 / Pango / Cairo / Hyprland** | `freetype2-clearstem` → `cairo-clearstem` Pixman cache | Stem darkening + cached 8-bucket dual-polarity gamma (`1.45` / `0.90`). |
| **Chrome, Chromium, Electron, WebKitGTK** | `freetype2-clearstem` → Skia `SkMaskGamma` | Stem darkening from FreeType (`CLEARSTEM_FT_GAMMA=1.0`) + Skia's own polarity-aware gamma (**zero double-gamma**). |
| **Quickshell (Omarchy shell) & Qt6 Quick** | `freetype2-clearstem` → Qt native glyph renderer | `QML_DISABLE_DISTANCEFIELD=1` + `PassThrough` fractional scaling for razor-sharp bars, menus, and widgets. |
| **Terminals** (Ghostty, Kitty, Alacritty, Foot) | `freetype2-clearstem` + GPU font atlas | Crisp `GeistMono Nerd Font` outlines with stem darkening. |

---

## Quick Install (Arch Linux & Omarchy + Hyprland)

```bash
git clone https://github.com/aurora-silicon/clearstem.git
cd clearstem
chmod +x scripts/install-arch.sh
./scripts/install-arch.sh
```

> Pass `./scripts/install-arch.sh --no-gtk4` if you want to skip building `gtk4-clearstem` and install only `freetype2-clearstem` + `cairo-clearstem`.

Then **restart open apps** (or log out and back in) so running processes pick up the newly installed libraries.

---

## Manual System-Wide Setup

### 1. Hyprland (`hyprland.lua`) & Omarchy

Modern Hyprland (including Omarchy) uses Lua configuration (`~/.config/hypr/hyprland.lua`). On Omarchy specifically, `/etc/fonts/conf.d/50-omarchy.conf` binds `sans-serif` to `Liberation Sans` and `omarchy font set` rewrites `~/.config/fontconfig/fonts.conf`.

Clearstem works cleanly with both:

1. **Install open-source Apple-equivalent fonts**:
   ```bash
   sudo pacman -S --needed inter-font adobe-source-serif-fonts otf-geist-mono-nerd
   # On Omarchy, also sync the shell/terminal monospace font:
   omarchy font set "GeistMono Nerd Font"
   ```

2. **Build and install the Clearstem packages**:
   ```bash
   (cd arch/freetype2-clearstem && makepkg -si)
   (cd arch/cairo-clearstem && makepkg -si)
   (cd arch/gtk4-clearstem && makepkg -si)
   ```

3. **Install Fontconfig into `conf.d/`** (so `omarchy font set` never overwrites it):
   ```bash
   mkdir -p ~/.config/fontconfig/conf.d
   cp fontconfig/60-clearstem.conf ~/.config/fontconfig/conf.d/60-clearstem.conf
   fc-cache -f
   ```
   Verify:
   ```bash
   fc-match sans-serif   # -> Inter
   fc-match serif        # -> Source Serif 4
   fc-match monospace    # -> GeistMono Nerd Font
   ```

4. **Add Clearstem env vars to `~/.config/hypr/hyprland.lua`** (or just run `clearstem preset balanced`, which writes `hyprland.lua`, `environment.d`, and `systemd --user` automatically):
   ```lua
   hl.env("FREETYPE_PROPERTIES", "cff:no-stem-darkening=0 type1:no-stem-darkening=0 t1cid:no-stem-darkening=0 autofitter:no-stem-darkening=0 cff:darkening-parameters=500,325,1000,250,1667,200,2333,0 autofitter:darkening-parameters=500,325,1000,250,1667,200,2333,0")
   hl.env("CLEARSTEM_DARKEN", "1.0")
   hl.env("CLEARSTEM_FT_GAMMA", "1.0")
   hl.env("CLEARSTEM_CAIRO_GAMMA", "1.45,0.90")
   hl.env("CLEARSTEM_GTK_GAMMA", "1.45,0.90")
   hl.env("QML_DISABLE_DISTANCEFIELD", "1")
   hl.env("QT_SCALE_FACTOR_ROUNDING_POLICY", "PassThrough")
   ```
   Reload Hyprland and validate:
   ```bash
   hyprctl reload && hyprctl configerrors
   # On Omarchy, restart Quickshell to pick up native FreeType QML text:
   omarchy-restart-shell
   ```

5. **Configure GTK4 / GTK3 / GSettings for hintless subpixel glyph metrics**:
   - `~/.config/gtk-4.0/settings.ini`:
     ```ini
     [Settings]
     gtk-font-name=Inter 11
     gtk-xft-antialias=1
     gtk-xft-hinting=0
     gtk-xft-hintstyle=hintnone
     gtk-xft-rgba=none
     gtk-hint-font-metrics=0
     gtk-font-rendering=manual
     ```
   - `~/.config/gtk-3.0/settings.ini`:
     ```ini
     [Settings]
     gtk-font-name=Inter 11
     gtk-xft-antialias=1
     gtk-xft-hinting=0
     gtk-xft-hintstyle=hintnone
     gtk-xft-rgba=none
     ```
   - GSettings:
     ```bash
     gsettings set org.gnome.desktop.interface font-name 'Inter 11'
     gsettings set org.gnome.desktop.interface document-font-name 'Inter 11'
     gsettings set org.gnome.desktop.interface monospace-font-name 'GeistMono Nerd Font 10.5'
     gsettings set org.gnome.desktop.interface font-antialiasing 'grayscale'
     gsettings set org.gnome.desktop.interface font-hinting 'none'
     gsettings set org.gnome.desktop.interface font-rendering 'manual'
     ```

<details>
<summary>Legacy pre-Lua Hyprland (<code>hyprland.conf</code>)</summary>

If you are on an older pre-Lua Hyprland release, put the following in `~/.config/hypr/clearstem.conf` and add `source = ~/.config/hypr/clearstem.conf` to `~/.config/hypr/hyprland.conf`:

```ini
env = FREETYPE_PROPERTIES,cff:no-stem-darkening=0 type1:no-stem-darkening=0 t1cid:no-stem-darkening=0 autofitter:no-stem-darkening=0 cff:darkening-parameters=500,325,1000,250,1667,200,2333,0 autofitter:darkening-parameters=500,325,1000,250,1667,200,2333,0
env = CLEARSTEM_DARKEN,1.0
env = CLEARSTEM_FT_GAMMA,1.0
env = CLEARSTEM_CAIRO_GAMMA,1.45,0.90
env = CLEARSTEM_GTK_GAMMA,1.45,0.90
env = QML_DISABLE_DISTANCEFIELD,1
env = QT_SCALE_FACTOR_ROUNDING_POLICY,PassThrough
```

</details>

### 2. Any Other Compositor or Distro (GNOME, KDE, Sway, Niri, Fedora / Aurora Silicon ARM64)

Clearstem has **zero compositor dependencies**:
- Apply the standalone patches in `patches/freetype2/`, `patches/cairo/`, and `patches/gtk4/` to upstream FreeType 2.15.x, Cairo 1.18.x, and GTK 4.24.x (RPM spec, Nix overlay, Debian quilt, or Meson build).
- Copy `fontconfig/60-clearstem.conf` to `~/.config/fontconfig/conf.d/` and run `fc-cache -f`.
- Copy `bin/clearstem` to `~/.local/bin/clearstem` and run `clearstem preset balanced` — it writes `~/.config/environment.d/10-clearstem.conf` and pushes the variables into `systemd --user`, which GNOME, KDE, Sway, Niri, and X11 sessions all inherit cleanly.

---

## Tuning Live

```bash
clearstem status
clearstem preset balanced   # Default: auto-tapering stem darkening + dual-polarity Cairo/GTK4 (1.45 / 0.90)
clearstem preset retina     # 2x integer Retina (MacBook Pro / Studio Display): light micro-darkening + 1.35 / 0.92
clearstem preset crisp      # Slightly punchier globally (FT gamma 1.12, Cairo/GTK4 1.40 / 0.92)
clearstem preset heavy      # Heavier Retina ink (FT gamma 1.20, darken 1.2, Cairo/GTK4 1.55 / 0.95)
clearstem preset stock      # Disable all Clearstem adjustments at runtime
clearstem set 1.0 1.0 1.50,0.88   # Custom: <ft_gamma> <ft_darken> <dark_gamma,light_gamma>
```

### 2× Retina Screens (MacBook Pro / Studio Display / 5K @ `scale = 2`)

Clearstem works out of the box on 2× Retina panels with zero over-bolding:
- **Auto-tapering stem darkening**: Both CFF (`X4 = 2333`) and unhinted TrueType (`6–27 ppem`) taper smoothly to `0` by `28 ppem` (`11pt @ 2×` = `29.3 ppem`), so UI and body text retain exact native outline geometry while tiny `8–9pt` micro-labels still get subtle optical support.
- **Exact integer scaling**: In `~/.config/hypr/monitors.lua`, use `scale = 2` (and `hl.opt("xwayland:force_zero_scaling", true)` so XWayland apps aren't blurred). `QT_SCALE_FACTOR_ROUNDING_POLICY=PassThrough` passes exact `2.0×` cleanly to Qt6/Quickshell.
- **Optional ultra-light preset**: Try `clearstem preset retina` (`darken=0.6`, `gamma=1.35,0.92`) if you prefer the cleanest possible 220–254 PPI look.

### Environment Variables

| Variable | Default | Description |
| :--- | :--- | :--- |
| `CLEARSTEM_DARKEN` | `1.0` | Unhinted/bytecode TrueType stem darkening scale (`0` disables, range `0..2.5`). |
| `CLEARSTEM_FT_GAMMA` | `1.0` | Global FreeType grayscale gamma LUT (`1.0` = identity, recommended so Skia browsers never double-gamma). |
| `CLEARSTEM_CAIRO_GAMMA` | `1.45,0.90` | Polarity-aware Cairo glyph blending as `<dark_gamma>,<light_gamma>` (`0` disables). |
| `CLEARSTEM_GTK_GAMMA` | `1.45,0.90` | Polarity-aware GTK4 GSK GPU shader glyph gamma (falls back to `CLEARSTEM_CAIRO_GAMMA`; `0` disables). |
| `QML_DISABLE_DISTANCEFIELD` | `1` | Switches Qt6 Quick / Quickshell text from blurry distance fields to native FreeType outlines. |

---

## Reverting to Stock

```bash
# Runtime only (instant)
clearstem preset stock

# Full package revert (Arch / Omarchy)
sudo pacman -S freetype2 cairo gtk4
rm -f ~/.config/fontconfig/conf.d/60-clearstem.conf ~/.config/environment.d/10-clearstem.conf
fc-cache -f
```

## License

- Clearstem scripts, Fontconfig profile, CLI, and packaging: **MIT License** (see [LICENSE](LICENSE)).
- Upstream library patches follow their respective upstream licenses (FreeType: `FTL OR GPL-2.0-or-later`; Cairo: `LGPL-2.1-only OR MPL-1.1`; GTK4: `LGPL-2.1-or-later`).
