#ifndef _graphics_h_
#define _graphics_h_

// Graphics: a drawing recorded as a list of operations, with the same methods as the Graphics of
// gtl (graphics/graphics.c), but only those that draw: nothing can be read back from it. The live
// editor draws it in the browser (modules/live/graphics.js), Graphics.writeHTML writes a page that
// draws it. Image: pixels (RGBA) to set, draw with Graphics.image, or write as PNG.
// Both are mutable and recorded in the journal of a task before they change (see journal.h).

#include "tl.h"

TL_REF_TYPE(tlGraphics);
TL_REF_TYPE(tlImage);

// how many operations a Graphics has: it only grows (until a journal is undone), so this also
// tells how it was at some point, see tlMutableVersion
intptr_t tlGraphicsSize(tlGraphics* g);
intptr_t tlImageVersion(tlImage* img);

void graphics_record_init();

#endif
