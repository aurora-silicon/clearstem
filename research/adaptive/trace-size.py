"""Instrument a disposable, already-patched FreeType source before building.
Run only on controlled test pages. Records sizes and routes, no text or IDs."""
from pathlib import Path
import sys
p=Path(sys.argv[1])/'src/base/ftobjs.c'
s=p.read_text()
assert 'CS_SIZE' not in s
s=s.replace('#include <freetype/ftlist.h>', '#include <stdio.h>\n#include <freetype/ftlist.h>')
s=s.replace('  Load_Ok:\n', '''  Load_Ok:
    if ( !error && face->family_name && slot->format == FT_GLYPH_FORMAT_OUTLINE &&
         !( load_flags & FT_LOAD_NO_SCALE ) && ft_getenv("CS_SIZE") )
      fprintf(stderr, "CS_SIZE,%s,%.4f,%.4f,%.4f,%.4f,%u,%d,%x\\n",
              face->family_name,
              face->size->metrics.x_scale * (double)face->units_per_EM / 4194304.,
              face->size->metrics.y_scale * (double)face->units_per_EM / 4194304.,
              face->internal->transform_matrix.xx/65536.,
              face->internal->transform_matrix.yy/65536.,
              bucket, autohint, (unsigned)load_flags );
''')
p.write_text(s)
