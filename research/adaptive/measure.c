/* Reuse PR #10's exact slices and connected-component definition.
 * The old sweep's main() is never invoked. */
#define main unused_reference_main
#include "clearstem_linux_baseline.c"
#undef main
#include <assert.h>
extern FT_Error FT_Clearstem_Load_Glyph(FT_Face, FT_UInt, FT_Int32, FT_UInt);

enum model { RAW, LEGACY, FIXED_WEIGHT, ISOTROPIC, COVERAGE, HYBRID, GUARDED };
static const char *names[] = {"raw","legacy","fixed_weight","isotropic","coverage","hybrid","guarded"};

static double target(double size, int bucket) {
    return fmin(.603, size * (.01176 + .02084 * bucket / 4));
}

static CoverageBmp raster(FT_Face f, int gid, int size, int w, int b, enum model m) {
    int variant = m == GUARDED ? b : m == HYBRID ? 0 : 5;
    assert(!FT_Clearstem_Load_Glyph(f, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP, variant));
    FT_GlyphSlot g = f->glyph;
    FT_Outline *o = &g->outline;
    if (m == ISOTROPIC || m == LEGACY || m == FIXED_WEIGHT) {
        FT_Pos sx = 2 * lround(32 * target(size,b)), sy = sx;
        if (m != ISOTROPIC)
            clearstem_compute_darkening_26_6(f,m == FIXED_WEIGHT ? 400 : w,
                                             size,o->n_contours,100,&sx,&sy);
        assert(!FT_Outline_EmboldenXY(o,sx,sy));
        if (m == ISOTROPIC) FT_Outline_Translate(o,-sx/2,-sy/2);
    }
    assert(!FT_Render_Glyph(g, FT_RENDER_MODE_NORMAL));
    FT_Bitmap *bm = &g->bitmap;
    int pad = (int)ceil(1.5*size)+16;
    if (pad < 28) pad = 28;
    CoverageBmp out = {2*pad,2*pad,pad/2,3*pad/2,calloc(4*pad*pad,1)};
    /* For uniformly distributed phases, integral(a*(1-a)) = 1/6
     * per edge. Allocate only the remaining width to coverage. */
    double residual = m == COVERAGE ? target(size,b) :
                      m == HYBRID ? target(size,b)-target(size,0) : 0;
    for (unsigned y=0; y<bm->rows; y++) {
        for (unsigned x=0; x<bm->width; x++) {
            double a = bm->buffer[y*bm->pitch+x]/255.;
            int i = out.origin_x+g->bitmap_left+x, j = out.origin_y-g->bitmap_top+y;
            assert(i>=0 && j>=0 && i<out.width && j<out.height);
            out.cov[j*out.width+i] = lround(255*fmin(1,a+3*residual*a*(1-a)));
        }
    }
    return out;
}

static int holes(CoverageBmp *mask) {
    int count, area;
    double lum;
    measure_counters(mask,&count,&area,&lum);
    return count;
}

static void sample(FT_Face f, const char *id, int w, int size, int b, enum model m) {
    int lost=0, total=0, n[2]={0};
    double sum[2]={0};
    for (int k=0; k<MEAS_COUNT; k++) {
        const LatinMeasureSpec *s = &LATIN_SPECS[k];
        int gid=FT_Get_Char_Index(f,s->codepoint);
        if (!gid || (k>=MEAS_CURVED_o_V && k<MEAS_COUNTER_e)) continue;
        CoverageBmp raw=raster(f,gid,size,w,b,RAW), cur=raster(f,gid,size,w,b,m);
        BBox bb=compute_bbox(&raw);
        if (k>=MEAS_COUNTER_e) {
            int base=holes(&raw), after=holes(&cur);
            total+=base;
            if (base>after) lost+=base-after;
        } else {
            int ok0=0,ok1=0, axis=k>=MEAS_HORIZ_HYPHEN;
            double u=measure_latin_feature(k,&raw,&raw,&bb,&ok0);
            double v=measure_latin_feature(k,&cur,&raw,&bb,&ok1);
            if (ok0 && ok1) { n[axis]++; sum[axis]+=v-u; }
        }
        free(raw.cov);
        free(cur.cov);
    }
    if (n[0] && n[1])
        printf("%s,%d,%d,%d,%s,%.7f,%.7f,%d,%d\n",id,w,size,b,names[m],
               sum[0]/n[0],sum[1]/n[1],lost,total);
}

static void pixels(FT_Face f, int size, int bucket, enum model m) {
    char path[96];
    snprintf(path,sizeof(path),"%d-%d-%s.pgm",size,bucket,names[m]);
    FILE *out=fopen(path,"wb");
    assert(out);
    int width=9*size, height=2*size;
    uint8_t *image=calloc(width*height,1);
    double pen=1;
    for (const char *p="Heao8 Test"; *p; p++) {
        CoverageBmp g=raster(f,FT_Get_Char_Index(f,*p),size,400,bucket,m);
        for (int y=0;y<g.height;y++) for (int x=0;x<g.width;x++) {
            int i=lround(pen)+x-g.origin_x,j=size+y-g.origin_y;
            if (i>=0 && j>=0 && i<width && j<height)
                image[j*width+i] |= g.cov[y*g.width+x];
        }
        pen+=f->glyph->linearHoriAdvance/65536.;
        free(g.cov);
    }
    fprintf(out,"P5\n%d %d\n255\n",width,height);
    fwrite(image,1,width*height,out);
    fclose(out);
    free(image);
}

int main(int argc,char **argv) {
    FT_Library lib;
    FT_Face f;
    assert(argc==3 && !FT_Init_FreeType(&lib) && !FT_New_Face(lib,argv[1],0,&f));
    int var=FT_HAS_MULTIPLE_MASTERS(f);
    for (int w=var?100:(!strcmp(argv[2],"noto_sans_bold")?700:400);w<=900;w+=100) {
        if (var && !apply_var_wght(f,w)) continue;
        for (int i=0;i<NUM_SWEEP_SIZES;i++) {
            int size=SWEEP_SIZES[i];
            assert(!FT_Set_Pixel_Sizes(f,0,size));
            for (int b=0;b<=4;b=b?b+3:1) {
                for (int m=RAW;m<=GUARDED;m++) {
                    if (w==400 && !strcmp(argv[2],"inter_var") && (size==14 || size==24))
                        pixels(f,size,b,m);
                    if (m!=RAW) sample(f,argv[2],w,size,b,m);
                }
            }
        }
        if (!var) break;
    }
    FT_Done_Face(f);
    FT_Done_FreeType(lib);
}
