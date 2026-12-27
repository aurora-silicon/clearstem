#!/bin/bash
set -eu
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
c++ -O2 qt.cpp $(pkg-config --cflags --libs Qt6Gui) -o "$tmp/probe"
export QT_QPA_PLATFORM=wayland
mkdir -p "$tmp/bin"
ln -s /usr/bin/true "$tmp/bin/systemctl"
run() {
    local family="$1" weight="$2" name="$3"
    shift 3
    HOME="$tmp" PATH="$tmp/bin:$PATH" XDG_CURRENT_DESKTOP=KDE ../../bin/clearstem "$@" >/dev/null
    . "$tmp/.config/plasma-workspace/env/10-clearstem.sh"
    "$tmp/probe" "$family" "$weight" "$name" "$tmp/$name.png"
}
{
    echo 'preset,font,weight,advance,black_ink,white_ink'
    run "Noto Sans" 400 previous_face preset stock
    run Inter 400 stock preset stock
    run Inter 400 coretext preset coretext
    run Inter 400 accurate preset accurate
    run Inter 400 retina preset retina
    run Inter 400 coverage_only set 1.0 0 linear:1.8,0.25
    run Inter 400 macos_half preset macos 0.5
    run Inter 400 macos preset macos
    run Inter 700 bold preset stock
    run Inter 900 black preset coretext
    run "GeistMono Nerd Font" 400 mono_coretext preset coretext
    run "GeistMono Nerd Font" 400 mono_macos preset macos
} > results/qt.csv
python3 - "$tmp" <<'PY'
import sys
from pathlib import Path
from PIL import Image,ImageDraw,ImageFont
im=Image.new('RGB',(925,8*115),'#dae1e7')
d=ImageDraw.Draw(im)
f=ImageFont.truetype('Inter-Regular.ttf',17)
for i,(k,label) in enumerate([('previous_face','Noto Sans • stock'),('stock','Inter • stock'),
        ('black','Inter Black • old bug'),('coretext','Inter • coretext'),('retina','Inter • retina'),('macos_half','Inter • macos 0.5'),
        ('macos','Inter • macos 1.0'),('bold','Inter Bold • stock')]):
    im.paste(Image.open(Path(sys.argv[1])/(k+'.png')),(225,115*i))
    d.text((16,115*i+43),label,fill='#223349',font=f)
im.save('results/qt.png')
PY
