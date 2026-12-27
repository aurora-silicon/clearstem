/* Compare an A8 cache of distinct geometric variants against a shared
 * outline + on-read residual LUT. Same mask read and checksum in both. */
#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <time.h>
#include <string.h>
#include <ft2build.h>
#include FT_FREETYPE_H
extern FT_Error FT_Clearstem_Load_Glyph(FT_Face, FT_UInt, FT_Int32, FT_UInt);
enum {N=94};
typedef struct { unsigned char *buf; int len; } Mask;
static Mask masks[5][N];
static unsigned char lut[5][256];
static volatile unsigned long sink;
static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC,&t);
    return t.tv_sec*1e6+t.tv_nsec/1e3;
}
static void test(FT_Face f,int hybrid,int variants) {
    int colors=hybrid?1:variants;
    unsigned long bytes=0,sum=0;
    double t0=now();
    for (int b=0;b<colors;b++) {
        for (int i=0;i<N;i++) {
            int gid=FT_Get_Char_Index(f,i+33);
            assert(!FT_Clearstem_Load_Glyph(f,gid,FT_LOAD_NO_HINTING|FT_LOAD_RENDER,b));
            FT_Bitmap *img=&f->glyph->bitmap;
            Mask *m=&masks[b][i];
            m->len=img->rows*abs(img->pitch);
            m->buf=malloc(m->len);
            memcpy(m->buf,img->buffer,m->len);
            bytes+=m->len;
        }
    }
    double t1=now();
    for(int j=0;j<300;j++) for(int b=0;b<variants;b++) for(int i=0;i<N;i++) {
        Mask m=masks[hybrid?0:b][i];
        if (hybrid && b) {
            for (int k=0;k<m.len;k++) sum+=lut[b][m.buf[k]];
        } else {
            for (int k=0;k<m.len;k++) sum+=m.buf[k];
        }
    }
    sink=sum;
    double t2=now();
    printf("%s,%d,%d,%lu,%.4f,%.4f\n",hybrid?"hybrid":"geometry",variants,
           colors*N,bytes,(t1-t0)/(N*variants),(t2-t1)/(N*variants*300));
    for(int b=0;b<colors;b++) for(int i=0;i<N;i++) free(masks[b][i].buf);
}
int main(int argc,char **argv) {
    FT_Library lib;
    FT_Face f;
    assert(argc==2 && !FT_Init_FreeType(&lib) && !FT_New_Face(lib,argv[1],0,&f));
    assert(!FT_Set_Char_Size(f,0,1568,72,72));
    for(int b=0;b<=4;b++) for(int i=0;i<256;i++) {
        double a=i/255., d=fmin(.603,24.5*(.01176+b*.02084/4))-24.5*.01176;
        lut[b][i]=lround(255*fmin(1,a+3*d*a*(1-a)));
    }
    for(int j=0;j<10;j++) for(int n=1;n<=5;n+=4)
        for(int h=0;h<2;h++) test(f,h^(j&1),n);
    FT_Done_Face(f);
    FT_Done_FreeType(lib);
}
