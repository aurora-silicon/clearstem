/* Exercise physical size, per-load polarity, raster exclusions and ink bounds. */
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_OUTLINE_H
#include FT_DRIVER_H
#include <assert.h>
#include <math.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
extern FT_Error FT_Clearstem_Load_Glyph(FT_Face, FT_UInt, FT_Int32, FT_UInt);

static FT_Pos width(FT_Face f, unsigned gid, int variant) {
    assert(!FT_Clearstem_Load_Glyph(f,gid,FT_LOAD_NO_HINTING,variant));
    FT_BBox box;
    FT_Outline_Get_CBox(&f->glyph->outline,&box);
    return box.xMax-box.xMin;
}

static void check_size(FT_Face f, double size, double scale, double strength) {
    assert(!FT_Set_Char_Size(f,0,lround(64*size),72,72));
    FT_Matrix transform={lround(scale*65536),0,0,lround(scale*65536)};
    FT_Set_Transform(f,&transform,NULL);
    unsigned gid=FT_Get_Char_Index(f,'H');
    FT_Pos base=width(f,gid,5);
    FT_Vector adv=f->glyph->advance;
    FT_Fixed linear=f->glyph->linearHoriAdvance;
    for (int i=0;i<=4;i++) {
        double d=(width(f,gid,i)-base)/64.;
        double want=fmin(.603,size*scale*(.01176+.02084*i/4))*strength;
        if (fabs(d-want)>scale/64.+1./64.) {
            fprintf(stderr,"ppem %.3f scale %.3f bucket %d: %f vs %f\n",size,scale,i,d,want);
            abort();
        }
        assert(adv.x==f->glyph->advance.x && linear==f->glyph->linearHoriAdvance);
    }
    FT_Set_Transform(f,NULL,NULL);
    for (unsigned c=33;c<127;c++) {
        unsigned g=FT_Get_Char_Index(f,c);
        if (!g) continue;
        width(f,g,5);
        FT_GlyphSlot s=f->glyph;
        FT_Pos advance=s->metrics.horiAdvance;
        FT_Fixed unrounded=s->linearHoriAdvance;
        width(f,g,4);
        FT_BBox b;
        FT_Outline_Get_CBox(&s->outline,&b);
        assert(s->metrics.horiAdvance==advance && s->linearHoriAdvance==unrounded);
        assert(s->metrics.horiBearingX==b.xMin && s->metrics.horiBearingY==b.yMax);
        assert(s->metrics.width==b.xMax-b.xMin && s->metrics.height==b.yMax-b.yMin);
        assert(!FT_Render_Glyph(s,FT_RENDER_MODE_NORMAL));
        assert(64*s->bitmap_left<=b.xMin && 64*s->bitmap_top>=b.yMax);
        assert(64*(s->bitmap_left+(int)s->bitmap.width)>=b.xMax);
        assert(64*(s->bitmap_top-(int)s->bitmap.rows)<=b.yMin);
    }
}

static void check_preserve(FT_Face f) {
    for(int p=10;p<=30;p+=10) {
        assert(!FT_Set_Pixel_Sizes(f,0,p));
        for(int c=33;c<127;c++) {
            unsigned g=FT_Get_Char_Index(f,c);
            if(!g) continue;
            int flags=FT_LOAD_NO_HINTING|FT_LOAD_RENDER;
            assert(!FT_Clearstem_Load_Glyph(f,g,flags,5));
            FT_Bitmap *b=&f->glyph->bitmap;
            size_t len=b->rows*abs(b->pitch);
            if (!len) continue;
            unsigned char *data=malloc(len);
            memcpy(data,b->buffer,len);
            assert(!FT_Clearstem_Load_Glyph(f,g,flags,4));
            assert(len==b->rows*abs(b->pitch) && !memcmp(data,b->buffer,len));
            free(data);
        }
    }
}

int main(int argc,char **argv) {
    FT_Library lib;
    assert(argc>=4 && !FT_Init_FreeType(&lib));
    for(int i=1;i<argc;i++){
        FT_Face f;
        assert(!FT_New_Face(lib,argv[i],0,&f));
        if(i<=2) {
            const double sizes[][2]={{8,1},{13,1.75},{14,1},{22.75,1},{24.5,1},{14,2},{32,2},{49,1},{64,1}};
            for(unsigned j=0;j<sizeof(sizes)/sizeof(sizes[0]);j++)
                check_size(f,sizes[j][0],sizes[j][1],atof(getenv("CLEARSTEM_SMOOTHING")));
            FT_Bool off=0;
            FT_Parameter param={FT_PARAM_TAG_STEM_DARKENING,&off};
            assert(!FT_Face_Properties(f,1,&param));
        }
        check_preserve(f);
        FT_Done_Face(f);
    }
    FT_Done_FreeType(lib);
    puts("PASS sizes, transformed cap, metrics, advances, bit-exact exclusions");
}
