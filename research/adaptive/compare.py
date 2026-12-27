"""Join only exact font/weight/ppem matches against the pinned macOS data."""
import csv
import hashlib
import os
import statistics as stats
import subprocess
import tempfile
from collections import defaultdict
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont, ImageOps

ref = Path(os.environ['REF'])/'research/macos-parity/results/ci_macos15'
fonts = Path(os.environ['FONTS']).resolve()
files = dict(inter_var='InterVariable.ttf', ibm_plex_var='IBMPlexSans-Variable-GoogleFonts.ttf',
             noto_sans_reg='NotoSans-Regular.ttf', noto_sans_bold='NotoSans-Bold.ttf',
             noto_serif_reg='NotoSerif-Regular.ttf', jetbrains_mono='JetBrainsMonoNerdFont-Regular.ttf')
manifest = {r['filename']: r['sha256'] for r in csv.DictReader(
    (ref/'font_sha256.tsv').open(), delimiter='\t')}
data = {}
for r in csv.DictReader((ref/'dilation_sweep.csv').open()):
    if r['smoothing_level']=='0' and r['context']=='linear_bow' and r['font_id'] in files:
        assert r['font_sha256']==manifest[files[r['font_id']]]
        data[r['font_id'],r['wght'],r['ppem'],'0'] = float(r['delta_wv_px']),float(r['delta_hh_px'])
for r in csv.DictReader((ref/'context_comparison.csv').open()):
    if r['smoothing_level']=='0' and r['font_id'] in files:
        for b, context in [('1','srgbblue'),('4','srgbwob')]:
            data[r['font_id'],r['wght'],r['ppem'],b] = tuple(
                float(r[f'{a}_{context}_smooth'])-float(r[f'{a}_{context}_nosmooth'])
                for a in ('wv','hh'))

def sheet(tmp):
    cols = [('raw','Unsmoothed'),('legacy','Legacy outline'),('hybrid','Hybrid'),('guarded','Adaptive')]
    im = Image.new('RGB',(1280,520),'#e9ebef')
    d = ImageDraw.Draw(im)
    face = ImageFont.truetype(str(fonts/files['inter_var']),18)
    for i,(tag,title) in enumerate(cols):
        x=i*320
        d.text((x+16,14),title,font=face,fill='#172433')
        for row,(size,b) in enumerate([(14,0),(14,4),(24,0),(24,4)]):
            y=48+row*118
            m=Image.open(tmp/f'{size}-{b}-{tag}.pgm').crop((0,0,6*size,round(size*1.25)))
            m=m.resize((m.width* (3 if size==14 else 2),m.height*(3 if size==14 else 2)),Image.Resampling.NEAREST)
            d.rectangle((x,y,x+319,y+117),fill='black' if b else 'white')
            d.text((x+16,y+9),f'{size} ppem   /   {3 if size==14 else 2}×',font=face,fill='#8493a5' if b else '#526071')
            im.paste(m if b else ImageOps.invert(m),(x+16,y+43))
    im.save('results/inter.png')

groups = defaultdict(list)
with tempfile.TemporaryDirectory() as td:
    for font,name in files.items():
        assert hashlib.sha256((fonts/name).read_bytes()).hexdigest()==manifest[name], name
        out = subprocess.check_output([os.environ['MEASURE'],fonts/name,font],cwd=td,text=True)
        for fid,w,p,b,m,v,h,lost,total in csv.reader(out.splitlines()):
            key = fid,w,p,b
            if key not in data: continue
            rv,rh = data[key]
            for subset in ['all', 'heavy' if int(w)>=700 else 'lighter']:
                groups[subset,b,m].append((abs(float(v)-rv),abs(float(h)-rh),int(lost),int(total)))
    sheet(Path(td))
with open('results/errors.csv','w') as out:
    writer=csv.writer(out,lineterminator='\n')
    writer.writerow('subset,foreground,model,rows,vertical_mae_px,horizontal_mae_px,lost_holes,baseline_holes'.split(','))
    for (subset,b,m),rows in sorted(groups.items()):
        v,h,lost,total=zip(*rows)
        if subset=='all': assert len(rows)==sum(k[-1]==b for k in data)
        writer.writerow([subset,{'0':'black','1':'blue','4':'white'}[b],m,len(rows),
                         round(stats.mean(v),6),round(stats.mean(h),6),sum(lost),sum(total)])
