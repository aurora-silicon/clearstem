/* Fresh process per sample. Fixed Inter face, grayscale, integer positions. */
#include <cairo-ft.h>
#include <stdio.h>
#include <assert.h>
#include <math.h>
#include <malloc.h>
#include <time.h>
#include <string.h>
#include <stdlib.h>
#include <stdint.h>
#include <ft2build.h>
#include FT_FREETYPE_H
enum { N=94, W=2560, H=42 };
static const double gray[]={0,.5371,.7354,.8808,1};
static cairo_glyph_t glyphs[N];
static cairo_t *cr;
static cairo_surface_t *surface;
static double now(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC,&ts);
    return ts.tv_sec*1e6 + ts.tv_nsec/1e3;
}
static void draw(int b) {
    cairo_set_source_rgb(cr,gray[b],gray[b],gray[b]);
    cairo_show_glyphs(cr,glyphs,N);
}
static void sample(double fg,double bg,double alpha,uint8_t *pixels) {
    cairo_set_source_rgb(cr,bg,bg,bg);
    cairo_paint(cr);
    cairo_set_source_rgba(cr,fg,fg,fg,alpha);
    cairo_show_glyphs(cr,glyphs,N);
    cairo_surface_flush(surface);
    uint32_t *p=(uint32_t*)cairo_image_surface_get_data(surface);
    for(int i=0;i<W*H;i++) {
        double a=((p[i]&255)/255.-bg)/(fg-bg)/alpha;
        pixels[i]=(uint8_t)lround(fmin(1,fmax(0,a))*255);
    }
}
static void independent(void) {
    static uint8_t raw[W*H],next[W*H];
    for(int fg=0;fg<=1;fg++) {
        sample(fg,1-fg,1,raw);
        sample(fg,.5,1,next);
        for(int i=0;i<W*H;i++) assert(abs(raw[i]-next[i])<=3);
        sample(fg,1-fg,.5,next);
        for(int i=0;i<W*H;i++) assert(abs(raw[i]-next[i])<=3);
        sample(1-fg,fg,1,next);
        assert(memcmp(raw,next,sizeof(raw)));
        sample(fg,1-fg,1,next);
        assert(!memcmp(raw,next,sizeof(raw)));
    }
}
int main(int argc,char **argv) {
    FT_Library lib;
    FT_Face f;
    assert(argc==3 && !FT_Init_FreeType(&lib) && !FT_New_Face(lib,argv[1],0,&f));
    int colors=atoi(argv[2]);
    assert(colors==1 || colors==5);
    surface=cairo_image_surface_create(CAIRO_FORMAT_ARGB32,W,H);
    cr=cairo_create(surface);
    cairo_font_face_t *face=cairo_ft_font_face_create_for_ft_face(f,FT_LOAD_NO_HINTING);
    cairo_set_font_face(cr,face);
    cairo_set_font_size(cr,24.5);
    cairo_font_options_t *opts=cairo_font_options_create();
    cairo_font_options_set_antialias(opts,CAIRO_ANTIALIAS_GRAY);
    cairo_font_options_set_hint_metrics(opts,CAIRO_HINT_METRICS_OFF);
    cairo_font_options_set_hint_style(opts,CAIRO_HINT_STYLE_NONE);
    cairo_set_font_options(cr,opts);
    for(int i=0;i<N;i++) glyphs[i]=(cairo_glyph_t){FT_Get_Char_Index(f,i+33),8+i*27,31};
    cairo_set_source_rgb(cr,1,1,1);
    cairo_paint(cr);
    cairo_font_extents_t ext;
    cairo_font_extents(cr,&ext);
    double mem=mallinfo2().uordblks;
    double t0=now();
    for (int b=0;b<colors;b++) draw(b);
    double t1=now();
    double retained=mallinfo2().uordblks-mem;
    for(int i=0;i<100;i++) draw(i%colors);
    double t2=now();
    for(int i=0;i<2000;i++) draw(i%colors);
    double t3=now();
    assert(!cairo_status(cr));
    printf("%s,%d,%.4f,%.4f,%.1f\n",getenv("CLEARSTEM_MODE"),colors,
           (t1-t0)/N/colors,(t3-t2)/N/2000,retained/1024.);
    if(!strcmp(getenv("CLEARSTEM_MODE"),"macos")) independent();
    cairo_font_options_destroy(opts);
    cairo_destroy(cr);
    cairo_surface_destroy(surface);
    cairo_font_face_destroy(face);
    cairo_debug_reset_static_data();
    FT_Done_Face(f);
    FT_Done_FreeType(lib);
}
