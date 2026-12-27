#!/bin/bash
# Synthetic page only, one empty profile per run. No existing sessions touched.
set -eu
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
cat > "$tmp/sample.html" <<'HTML'
<meta charset=utf-8><style>
body {margin:0; background:#888}
div {width:100vw;height:50vh;background:white;color:black;font:14px/50vh Inter}
div+div {background:black;color:white}
</style>
<div>Heao8 • Rendering at 175% — The quick brown fox jumps over 0123456789</div>
<div>Heao8 • Rendering at 175% — The quick brown fox jumps over 0123456789</div>
HTML
mkdir -p "$tmp/bin"
ln -s /usr/bin/true "$tmp/bin/systemctl"
echo 'mode,width,height,black_ink,white_ink,pixels_changed_vs_stock' >results/firefox.csv
for mode in stock coretext macos; do
    mkdir "$tmp/$mode"
    echo 'user_pref("layout.css.devPixelsPerPx", "1.75");' > "$tmp/$mode/user.js"
    HOME="$tmp" PATH="$tmp/bin:$PATH" XDG_CURRENT_DESKTOP=KDE ../../bin/clearstem preset "$mode" >/dev/null
    . "$tmp/.config/plasma-workspace/env/10-clearstem.sh"
    if [[ $mode == macos ]]; then libs="$LD_LIBRARY_PATH"; else libs="${BASE_LIBS:-$LD_LIBRARY_PATH}"; fi
    LD_LIBRARY_PATH="$libs" \
        timeout 45 firefox --no-remote --headless --profile "$tmp/$mode" --window-size 980,224 \
        --screenshot "$tmp/$mode.png" "file://$tmp/sample.html"
    python3 - "$tmp" "$mode" >>results/firefox.csv <<'PY'
from PIL import Image, ImageChops
import sys
img=Image.open(sys.argv[1]+'/'+sys.argv[2]+'.png').convert('L')
w,h=img.size
def ink(k):
    hist=img.crop((0,k*h//2+4,w,(k+1)*h//2-4)).histogram()
    return round(sum(n*(i if k else 255-i) for i,n in enumerate(hist))/255,3)
base=Image.open(sys.argv[1]+'/stock.png').convert('RGB')
cur=Image.open(sys.argv[1]+'/'+sys.argv[2]+'.png').convert('RGB')
assert base.size==cur.size
diff=ImageChops.difference(base,cur)
changed=sum(v!=(0,0,0) for v in (diff.get_flattened_data() if hasattr(diff,"get_flattened_data") else diff.getdata()))
print(sys.argv[2],w,h,ink(0),ink(1),changed,sep=',')
PY
done
