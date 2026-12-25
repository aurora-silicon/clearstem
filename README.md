# Clearstem

**Compositor-agnostic, zero-overhead macOS-style text rendering for Linux** (`x86_64` & `aarch64` / Apple Silicon).

![Clearstem Before and After](docs/before-after.png)

## Why Linux text looks softer than macOS

1. **Missing stem darkening**: Stock FreeType disables stem darkening (`no-stem-darkening=1`) and lacks stem darkening altogether for unhinted TrueType outlines (`FT_LOAD_NO_HINTING` — used by modern HiDPI/Wayland apps and web browsers).
2. **Single-polarity sRGB alpha blending**: Cairo composites glyph coverage in naive sRGB rather than linear light / polarity-aware contrast, making dark text on light pages look thin and washed out while white text on dark/OLED backgrounds blooms.
3. **Grid-snapped hinting**: `hintslight` / `hintfull` snaps glyph stems to coarse integer pixels, distorting curves and letter kerning on HiDPI/4K panels.
4. **Legacy generic fallbacks**: Many Linux distros map `sans-serif`, `system-ui`, and `-apple-system` to legacy metric-compatible clones (`Liberation Sans` / `DejaVu Sans`) instead of modern UI typography.

## How Clearstem fixes it (and stays fast)

| Layer | Component | What it does | Steady-state cost |
| :--- | :--- | :--- | :--- |
| **Rasterizer** | `freetype2-clearstem` (`2.15.0`) | Default-on stem darkening for CFF, Type1, CID, autofitter, **and** unhinted/bytecode TrueType outlines at UI & reading sizes (`6–27 ppem`, smoothly tapering to `0`). | Runs once per glyph on rasterization (cached by Cairo/Skia/GSK). |
| **2D Compositor** | `cairo-clearstem` (`1.18.6`) | 8-bucket foreground-luminance-aware glyph gamma LUT: richer dark-on-light (`1.45`) and tighter light-on-dark (`0.90`) to eliminate OLED white bloom. | **~0% overhead**: mapped A8 masks are cached inside Cairo's `pixman_glyph_cache_t` and composited through Pixman's native AVX2/SSE2/NEON SIMD path (`43.6 ms` stock vs `44.2 ms` Clearstem over 5,000 full-sentence Pango/Cairo renders). |
| **Fontconfig** | `60-clearstem.conf` | Maps `sans-serif`, `system-ui`, `-apple-system`, `BlinkMacSystemFont`, `SF Pro*`, `Helvetica Neue` → **Inter**; `serif`, `New York` → **Source Serif 4**; `monospace`, `SF Mono` → **GeistMono Nerd Font**. Enables `hintnone` + grayscale AA (`rgba=none`) for HiDPI & OLED. | Zero runtime cost. |
| **CLI Tuner** | `clearstem` | Live presets (`balanced`, `crisp`, `heavy`, `stock`) and custom curve tuning without rebuilding. | Instant. |

### Zero double-gamma in Chromium, Electron, and WebKitGTK
Under the default **`balanced`** preset (`CLEARSTEM_FT_GAMMA=1.0`, `CLEARSTEM_DARKEN=1.0`, `CLEARSTEM_CAIRO_GAMMA=1.45,0.90`):
- **Skia-based browsers** (Chrome, Chromium, Electron, WebKitGTK / Orion) receive clean, linear stem-darkened outlines from `freetype2-clearstem` and apply Skia's own polarity-aware `SkMaskGamma` with **zero double-gamma**.
- **Cairo-based apps** (GTK3, Pango/Cairo, PDF viewers, 2D toolkits) get matching dual-polarity blending from `cairo-clearstem`.
- **GTK4 apps** get stem-darkened outlines, `hintnone` subpixel positioning (`gtk-hint-font-metrics=0`), and native `wp_fractional_scale_v1` scaling.

---

## Quick Install (Arch Linux & Omarchy + Hyprland)

```bash
git clone https://github.com/aurora-silicon/clearstem.git
cd clearstem
chmod +x scripts/install-arch.sh
./scripts/install-arch.sh
```

Then **restart open apps** (or log out and back in) so running processes pick up the newly installed `libfreetype.so.6` and `libcairo.so.2`.

---

## Manual System-Wide Setup

### 1. Omarchy + Hyprland (`hyprland.lua`)

Omarchy uses Lua-based Hyprland configs (`~/.config/hypr/hyprland.lua`) and ships `/etc/fonts/conf.d/50-omarchy.conf`, which uses `mode="assign"` to bind `sans-serif` to `Liberation Sans` and `serif` to `Liberation Serif`. In addition, `omarchy font set` rewrites `~/.config/fontconfig/fonts.conf`.

Clearstem avoids both pitfalls cleanly:
1. **Install open-source Apple-equivalent fonts**:
   ```bash
   sudo pacman -S --needed inter-font adobe-source-serif-fonts otf-geist-mono-nerd
   omarchy font set "GeistMono Nerd Font"
   ```
2. **Build and install the Clearstem packages**:
   ```bash
   (cd arch/freetype2-clearstem && makepkg -si)
   (cd arch/cairo-clearstem && makepkg -si)
   ```
3. **Install Fontconfig into `conf.d/`** (so `omarchy font set` never overwrites it):
   ```bash
   mkdir -p ~/.config/fontconfig/conf.d
   cp fontconfig/60-clearstem.conf ~/.config/fontconfig/conf.d/60-clearstem.conf
   fc-cache -f
   ```
   Verify with `fc-match sans-serif` (should return `Inter`), `fc-match serif` (`Source Serif 4`), and `fc-match monospace` (`GeistMono Nerd Font`).
4. **Add Clearstem env vars to `~/.config/hypr/hyprland.lua`** (or run `clearstem preset balanced`, which updates both `hyprland.lua` and `environment.d` automatically):
   ```lua
   hl.env("FREETYPE_PROPERTIES", "cff:no-stem-darkening=0 type1:no-stem-darkening=0 t1cid:no-stem-darkening=0 autofitter:no-stem-darkening=0 cff:darkening-parameters=500,325,1000,250,1667,200,2333,0 autofitter:darkening-parameters=500,325,1000,250,1667,200,2333,0")
   hl.env("CLEARSTEM_DARKEN", "1.0")
   hl.env("CLEARSTEM_FT_GAMMA", "1.0")
   hl.env("CLEARSTEM_CAIRO_GAMMA", "1.45,0.90")
   ```
   Then reload Hyprland:
   ```bash
   hyprctl reload && hyprctl configerrors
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

### 2. Generic Hyprland (`hyprland.conf`)

Create `~/.config/hypr/clearstem.conf` and add `source = ~/.config/hypr/clearstem.conf` to `~/.config/hypr/hyprland.conf`:

```ini
env = FREETYPE_PROPERTIES,cff:no-stem-darkening=0 type1:no-stem-darkening=0 t1cid:no-stem-darkening=0 autofitter:no-stem-darkening=0 cff:darkening-parameters=500,325,1000,250,1667,200,2333,0 autofitter:darkening-parameters=500,325,1000,250,1667,200,2333,0
env = CLEARSTEM_DARKEN,1.0
env = CLEARSTEM_FT_GAMMA,1.0
env = CLEARSTEM_CAIRO_GAMMA,1.45,0.90
```

Reload with `hyprctl reload`. (The `clearstem` CLI automatically updates `~/.config/hypr/clearstem.conf` if present.)

### 3. Any Other Compositor or Distro (GNOME, KDE, Sway, Niri, Fedora / Aurora Silicon ARM64)

Clearstem has **zero compositor dependencies**:
- Apply the two standalone patches in `patches/freetype2/` and `patches/cairo/` to upstream FreeType 2.15.x and Cairo 1.18.x (RPM spec / Nix overlay / Debian quilt / Meson build).
- Copy `fontconfig/60-clearstem.conf` to `~/.config/fontconfig/conf.d/` and run `fc-cache -f`.
- Copy `bin/clearstem` to `~/.local/bin/clearstem` and run `clearstem preset balanced` — it writes `~/.config/environment.d/10-clearstem.conf` and pushes the variables to `systemd --user`, which GNOME, KDE, Sway, Niri, and X11 sessions all inherit cleanly.

---

## Tuning Live

```bash
clearstem status
clearstem preset balanced   # Default: pure stem darkening + dual-polarity Cairo (1.45 / 0.90)
clearstem preset crisp      # Slightly punchier globally (FT gamma 1.12, Cairo 1.40 / 0.92)
clearstem preset heavy      # Heavier Retina ink (FT gamma 1.20, darken 1.2, Cairo 1.55 / 0.95)
clearstem preset stock      # Disable all Clearstem adjustments at runtime
clearstem set 1.0 1.0 1.50,0.88   # Custom: <ft_gamma> <ft_darken> <cairo_dark,cairo_light>
```

### Environment Variables

| Variable | Default | Description |
| :--- | :--- | :--- |
| `CLEARSTEM_DARKEN` | `1.0` | Unhinted/bytecode TrueType stem darkening scale (`0` disables, range `0..2.5`). |
| `CLEARSTEM_FT_GAMMA` | `1.0` | Global FreeType grayscale gamma LUT (`1.0` = identity, recommended with `cairo-clearstem`). |
| `CLEARSTEM_CAIRO_GAMMA` | `1.45,0.90` | Polarity-aware Cairo glyph blending as `<dark_gamma>,<light_gamma>` (`0` disables). |

---

## Reverting to Stock

```bash
# Runtime only
clearstem preset stock

# Full package revert (Arch / Omarchy)
sudo pacman -S freetype2 cairo
rm -f ~/.config/fontconfig/conf.d/60-clearstem.conf ~/.config/environment.d/10-clearstem.conf
fc-cache -f
```

## License

- Clearstem scripts, Fontconfig profile, CLI, and packaging: **MIT License** (see [LICENSE](LICENSE)).
- Upstream library patches follow their respective upstream licenses (FreeType: `FTL OR GPL-2.0-or-later`; Cairo: `LGPL-2.1-only OR MPL-1.1`).
