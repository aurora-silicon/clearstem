# Clearstem

**macOS CoreText-style text rendering for Linux** — compositor-agnostic, zero-overhead, for GNOME, KDE Plasma, Hyprland, Sway, and Niri (`x86_64` & `aarch64` / Apple Silicon).

![Clearstem System-Wide Before and After](docs/before-after.png)
*Stock Linux (`Liberation` / `DejaVu`, `hintslight`, sRGB `1.0`) vs Clearstem (`Inter` / `Source Serif 4` / `GeistMono`, `hintnone`, stem darkening + dual-polarity linear-light blending) with 4× zoom.*

<details>
<summary><strong>More visual comparisons</strong> (GTK4 Vulkan/GL GPU shader, 2× Retina, Qt6/Quickshell, Presets)</summary>

#### GTK4 GSK GPU Shader (Vulkan & OpenGL — 0% CPU overhead)
*Same font (`Inter`) on both sides; 1 GPU `pow()` instruction in `gskgpucolorize.glsl` (**+26.8% richer Light ink**, restrained **+10.7% Dark OLED** with `0.90` anti-bloom).*
![GTK4 GSK GPU Before and After](docs/gtk4-before-after.png)

#### 2× Integer Retina (220–254 PPI, Zero Fractional Scaling)
*Stem darkening auto-tapers to `0` at Retina pixel sizes so outlines stay native, while linear-light blending tightens contrast (+7.2% Light, -1.7% Dark anti-bloom).*
![2x Integer Retina Before and After](docs/retina-2x-before-after.png)

#### Qt6 Quick / Quickshell Menubar
*Blurry QML signed distance fields vs native FreeType outlines (`QML_DISABLE_DISTANCEFIELD=1`, `QT_SCALE_FACTOR_ROUNDING_POLICY=PassThrough`).*
![Quickshell Menubar Before and After](docs/quickshell-before-after.png)

#### Live Presets (`stock` → `balanced` → `crisp` → `heavy`)
![Clearstem Presets Gallery](docs/presets-gallery.png)

</details>

---

## Not ClearType — What This Actually Solves

**ClearType** (Windows, 1998) targets low-DPI RGB-stripe LCDs with RGB subpixel antialiasing and vertical grid-fitting — which causes color fringing on OLED/QD-OLED panels and distorts letterforms on HiDPI screens.

**Clearstem** takes the opposite approach (grayscale, hintless, exact outlines) and fixes the two things still unsolved upstream on Linux:

1. **Unhinted TrueType stem darkening (`freetype2-clearstem`)**: Upstream FreeType turns stem darkening off by default (`no-stem-darkening=1`) and does not support it at all for unhinted TrueType outlines (`FT_LOAD_NO_HINTING` — what modern Wayland/HiDPI apps and browsers use). Clearstem enables auto-tapering stem darkening (`6–27 ppem`, tapering to `0` at 2× Retina) across CFF, Type1, CID, autofitter, **and** TrueType.
2. **Polarity-aware linear-light blending (`cairo-clearstem`, `gtk4-clearstem`)**: Cairo and GTK4's GSK GPU shader blend glyph coverage in naive sRGB, washing out dark-on-light text while blooming white-on-dark OLED text. Clearstem applies dual-polarity gamma (`1.45` dark-on-light / `0.90` light-on-dark) in Cairo's cached Pixman masks (~0% CPU overhead) and as a single `pow()` in GTK4's Vulkan/GL text shader (0% CPU overhead).

---

## Quick Setup

### Arch Linux (GNOME, KDE Plasma, Hyprland, Sway, Niri, Omarchy)

```bash
git clone https://github.com/aurora-silicon/clearstem.git
cd clearstem
./scripts/install-arch.sh
```

Log out and back in (or restart apps) to pick up the new libraries.

Useful flags:
- `--desktop gnome|kde|hyprland|all` — override auto-detection
- `--preset retina` — lighter curve tuned for 2× Retina screens
- `--keep-fonts` — keep your current UI/mono font families (apply rendering & AA only)
- `--no-gtk4` — skip building `gtk4-clearstem` (FreeType + Cairo only)

### GNOME & KDE Plasma on Other Distros (Fedora, Debian/Ubuntu, NixOS)

1. Apply the standalone patches in `patches/freetype2/`, `patches/cairo/`, and `patches/gtk4/` to FreeType 2.15.x, Cairo 1.18.x, and GTK 4.24.x (via RPM spec, Nix overlay, Debian quilt, or Meson).
2. Install fonts (`Inter`, `Source Serif 4`, `GeistMono Nerd Font` — or pass `--keep-fonts`).
3. Run the desktop configurator:
   ```bash
   ./scripts/setup-desktop.sh            # Auto-detects GNOME, KDE Plasma, Hyprland, etc.
   ./scripts/setup-desktop.sh --desktop gnome
   ./scripts/setup-desktop.sh --desktop kde
   ```

What `setup-desktop.sh` configures automatically (without clobbering your existing themes):
- **GNOME**: Sets `org.gnome.desktop.interface` GSettings (`font-antialiasing=grayscale`, `font-hinting=none`, `font-rendering=manual`), merges font keys into GTK3/GTK4 `settings.ini`, installs `60-clearstem.conf`, and writes `~/.config/environment.d/10-clearstem.conf` + `systemd --user`.
- **KDE Plasma**: Updates `kdeglobals` & `kcmfonts` via `kwriteconfig6`/`kwriteconfig5`, aligns any conflicting hinting/RGB rules in `~/.config/fontconfig/fonts.conf` (with `.pre-clearstem.bak` backup), writes both `~/.config/plasma-workspace/env/10-clearstem.sh` and `environment.d`, and configures GTK3/GTK4 for GTK apps on KDE.
- **Hyprland / Omarchy / Sway / Niri**: Writes `environment.d`, `systemd --user`, `hyprland.lua` / `clearstem.conf` (if present), GTK3/GTK4, and switches Qt6/Quickshell off distance fields.

---

## App & Terminal Coverage

| Apps / Toolkit | What Clearstem Applies |
| :--- | :--- |
| **GTK4 / libadwaita** (GNOME apps, Orion, Nautilus) | FreeType stem darkening + `gtk4-clearstem` GPU dual-polarity gamma (`1.45` / `0.90`). |
| **GTK3 / Pango / Cairo / GNOME Shell** | FreeType stem darkening + `cairo-clearstem` cached dual-polarity gamma (`1.45` / `0.90`). |
| **Chrome, Chromium, Electron, WebKitGTK** | FreeType stem darkening (`CLEARSTEM_FT_GAMMA=1.0`) + Skia's own `SkMaskGamma` (**zero double-gamma**). |
| **KDE Plasma / Qt6 Quick / Quickshell** | FreeType stem darkening + `QML_DISABLE_DISTANCEFIELD=1` + `PassThrough` fractional scaling. |
| **GPU Terminals** (Kitty, Foot, Ghostty, Alacritty) | FreeType stem darkening + Fontconfig (`hintnone`, `rgba=none`); each terminal keeps its own GPU alpha/gamma blending with **zero double-gamma** (statically bundled FreeType builds excluded). |
| **VTE / Qt Terminals** (GNOME Console, Ptyxis, Konsole) | Full GTK4/Cairo pipeline (VTE) or FreeType stem darkening + Qt6 scaling (Konsole). |

---

## Tuning Live & Reverting

Switch presets anytime without rebuilding (restart apps to see changes):

```bash
clearstem status
clearstem preset balanced   # Default: auto-tapering stem darkening + 1.45 / 0.90 gamma
clearstem preset retina     # 2x integer Retina (MacBook Pro / Studio Display)
clearstem preset crisp      # Slightly punchier globally (FT gamma 1.12)
clearstem preset heavy      # Heavier ink (FT gamma 1.20, darken 1.2)
clearstem preset stock      # Disable all Clearstem runtime adjustments
clearstem set 1.0 1.0 1.50,0.88   # Custom: <ft_gamma> <ft_darken> <dark_gamma,light_gamma>
```

Revert completely on Arch:

```bash
clearstem preset stock
sudo pacman -S freetype2 cairo gtk4
rm -f ~/.config/fontconfig/conf.d/60-clearstem.conf \
      ~/.config/environment.d/10-clearstem.conf \
      ~/.config/plasma-workspace/env/10-clearstem.sh
fc-cache -f
```

---

<details>
<summary><strong>Environment variables & manual configuration reference</strong></summary>

### Environment Variables

| Variable | Default | Description |
| :--- | :--- | :--- |
| `CLEARSTEM_DARKEN` | `1.0` | Unhinted/bytecode TrueType stem darkening scale (`0` disables, `0..2.5`). |
| `CLEARSTEM_FT_GAMMA` | `1.0` | Global FreeType grayscale gamma LUT (`1.0` = identity so Skia/terminals never double-gamma). |
| `CLEARSTEM_CAIRO_GAMMA` | `1.45,0.90` | Polarity-aware Cairo glyph gamma as `<dark>,<light>` (`0` disables). |
| `CLEARSTEM_GTK_GAMMA` | `1.45,0.90` | Polarity-aware GTK4 GSK GPU shader glyph gamma (falls back to `CLEARSTEM_CAIRO_GAMMA`; `0` disables). |
| `QML_DISABLE_DISTANCEFIELD` | `1` | Switches Qt6 Quick / Quickshell off blurry distance fields to native FreeType outlines. |
| `QT_SCALE_FACTOR_ROUNDING_POLICY` | `PassThrough` | Preserves exact fractional/HiDPI scaling in Qt6 apps. |

### Manual Hyprland (`hyprland.lua` / `hyprland.conf`)

`clearstem preset balanced` writes these automatically if `~/.config/hypr/hyprland.lua` or `~/.config/hypr/clearstem.conf` exists:

```lua
hl.env("FREETYPE_PROPERTIES", "cff:no-stem-darkening=0 type1:no-stem-darkening=0 t1cid:no-stem-darkening=0 autofitter:no-stem-darkening=0 cff:darkening-parameters=500,325,1000,250,1667,200,2333,0 autofitter:darkening-parameters=500,325,1000,250,1667,200,2333,0")
hl.env("CLEARSTEM_DARKEN", "1.0")
hl.env("CLEARSTEM_FT_GAMMA", "1.0")
hl.env("CLEARSTEM_CAIRO_GAMMA", "1.45,0.90")
hl.env("CLEARSTEM_GTK_GAMMA", "1.45,0.90")
hl.env("QML_DISABLE_DISTANCEFIELD", "1")
hl.env("QT_SCALE_FACTOR_ROUNDING_POLICY", "PassThrough")
```

### Manual GNOME & KDE Notes

- **GNOME**: `~/.config/environment.d/10-clearstem.conf` is loaded automatically by `systemd --user` on Wayland and X11; `gsettings` sets `font-antialiasing=grayscale`, `font-hinting=none`, and `font-rendering=manual` (GNOME 48+).
- **KDE Plasma**: `~/.config/plasma-workspace/env/10-clearstem.sh` is sourced by `startplasma-wayland` and `startplasma-x11` in addition to `environment.d`. In **System Settings → Text & Fonts**, ensure Anti-Aliasing is enabled, Sub-pixel rendering is **None**, and Hinting is **None**.

</details>

## License

- Clearstem scripts, Fontconfig profile, CLI, and packaging: **MIT License** (see [LICENSE](LICENSE)).
- Upstream library patches follow upstream licenses (FreeType: `FTL OR GPL-2.0-or-later`; Cairo: `LGPL-2.1-only OR MPL-1.1`; GTK4: `LGPL-2.1-or-later`).
