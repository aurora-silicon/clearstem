#!/bin/bash
set -euo pipefail
# Run Firefox as a Wayland client in a private compositor. No desktop capture.
cd "$(dirname "$0")"
root=$(realpath ../..)
base=${BASE_LIBS:?installed Clearstem libraries}
adaptive=${LD_LIBRARY_PATH:?experimental libraries}
helper_libs=${HELPER_LIBS:-}
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp" DBUS_SESSION_BUS_ADDRESS="unix:path=$tmp/bus"
unset DISPLAY WAYLAND_DISPLAY SWAYSOCK I3SOCK XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
mkdir -p "$tmp"/{bin,.local/share/fonts,.config/fontconfig}
cp "$(fc-match Inter -f '%{file}')" "$tmp/.local/share/fonts/"
mkdir -p "$tmp/.config/fontconfig/conf.d"
cp "$root/fontconfig/60-clearstem.conf" "$tmp/.config/fontconfig/conf.d/"
export HOME="$tmp" MOZ_ENABLE_WAYLAND=1 GDK_BACKEND=wayland
export PATH="$tmp/bin:$PATH" LD_LIBRARY_PATH="$helper_libs"
ln -s /usr/bin/true "$tmp/bin/systemctl"
export XDG_CURRENT_DESKTOP=KDE
echo -e 'output HEADLESS-1 mode 1400x700\ndefault_border none\nxwayland disable\nseat * hide_cursor 100' >"$tmp/sway.conf"
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman sway -c "$tmp/sway.conf" >"$tmp/sway.log" 2>&1 &
sp=$!
fp=''
finish() {
    if [[ -n $fp ]]; then kill "$fp" 2>/dev/null || true; wait "$fp" || true; fi
    kill "$sp" 2>/dev/null || true
    wait "$sp" || true
    rm -r "$tmp"
}
trap finish EXIT
for i in {1..60}; do [[ -S "$tmp/wayland-1" ]] && break; sleep .05; done
export WAYLAND_DISPLAY=wayland-1
[[ -S "$tmp/$WAYLAND_DISPLAY" ]] || { cat "$tmp/sway.log"; exit 1; }
cat >"$tmp/sample.html" <<'HTML'
<!doctype html><meta charset=utf-8><style>
body{margin:0;background:#888}div{height:50vh;font:14px/50vh Inter;background:white;color:black;white-space:nowrap}div+div{background:black;color:white}
</style><div>Heao8 • Rendering at 175% — The quick brown fox jumps over 0123456789</div><div>Heao8 • Rendering at 175% — The quick brown fox jumps over 0123456789</div>
HTML
run() {
    local tag="$1" mode="$2" libs="$3" gamma="$4" contrast="$5"
    local profile="$tmp/$tag"
    mkdir "$profile"
    cat > "$profile/user.js" <<JS
user_pref("layout.css.devPixelsPerPx","1.75");
user_pref("gfx.font_rendering.freetype.gamma",$gamma);
user_pref("gfx.font_rendering.freetype.enhanced_contrast",$contrast);
user_pref("browser.shell.checkDefaultBrowser",false);
user_pref("browser.aboutwelcome.enabled",false);
user_pref("browser.startup.homepage_override.mstone","ignore");
user_pref("browser.tabs.warnOnClose",false);
JS
    "$root/bin/clearstem" preset "$mode" >/dev/null
    . "$tmp/.config/plasma-workspace/env/10-clearstem.sh"
    LD_LIBRARY_PATH="$libs" firefox --no-remote --profile "$profile" --kiosk "file://$tmp/sample.html" >"$tmp/$tag.log" 2>&1 &
    fp=$!
    for i in {1..30}; do
        sleep .2
        grim -t ppm "$tmp/capture.ppm"
        python3 - "$tmp/capture.ppm" <<'PY' && break
from PIL import Image
import sys
im=Image.open(sys.argv[1])
sys.exit(im.getpixel((5,5))!=(255,255,255) or im.getpixel((5,695))!=(0,0,0))
PY
    done
    sleep .35
    grim "$tmp/$tag.png"
    kill "$fp" || true
    wait "$fp" || true
    fp=''
    python3 - "$tmp" "$tag" >> "$tmp/window.csv" <<'PYTHON'
from pathlib import Path
from PIL import Image, ImageChops
import sys
folder, tag = Path(sys.argv[1]), sys.argv[2]
im = Image.open(folder/(tag+'.png')).convert('L')
assert im.size == (1400,700) and im.getpixel((5,5))==255 and im.getpixel((5,695))==0
base = Image.open(folder/'stock.png').convert('L')
def crop(image, k):
    return image.crop((0,k*350+10,1350,k*350+340))
def ink(k):
    hist = crop(im,k).histogram()
    return round(sum(n*(i if k else 255-i) for i,n in enumerate(hist))/255,3)
diff = ImageChops.difference(im,base)
changed = sum(sum(crop(diff,k).histogram()[1:]) for k in (0,1))
assert min(ink(0),ink(1))>100
print(tag,ink(0),ink(1),changed,sep=',')
PYTHON
}
echo 'mode,black_ink,white_ink,changed_pixels' >"$tmp/window.csv"
run stock stock "$base" -1 0
run coretext coretext "$base" -1 0
run coverage_only stock "$base" 180 25
run coretext_preblend coretext "$base" 180 25
run macos macos "$adaptive" -1 0
python3 - "$tmp/window.csv" <<'PYTHON'
import csv, sys
rows = {r['mode']:(float(r['black_ink']),float(r['white_ink'])) for r in csv.DictReader(open(sys.argv[1]))}
for mode in ('coretext','macos'):
    assert rows[mode][0] > rows['stock'][0], rows
for mode, base in [('coverage_only','stock'), ('coretext_preblend','coretext')]:
    assert rows[mode][0] < rows[base][0] and rows[mode][1] > rows[base][1], rows
PYTHON
cp "$tmp/window.csv" results/firefox-window.csv
