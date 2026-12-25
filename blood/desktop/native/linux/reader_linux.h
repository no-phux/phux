/* What reader_linux.c (what is told, and asked on the bus) and reader_tree_linux.c (what there is) share. */
#ifndef PHUX_NATIVE_READER_LINUX_H
#define PHUX_NATIVE_READER_LINUX_H

#include "bus_linux.h"
#include "ui_linux_tap.h"

#ifdef NATIVE_HAS_BUS

#define SPI "org.a11y.atspi."
#define COUNT(list) (sizeof(list) / sizeof(list)[0])
typedef DBusMessageIter It;

#define READER_PATH "/org/a11y/atspi/accessible/"
#define READER_ROOT READER_PATH "root"

/* The app where `w` is NULL, or a node of a window. The first node is the window itself. */
typedef struct Ref { NativeWindow *w; uint64_t at; } Ref;
typedef struct Rect { int32_t x, y, w, h; } Rect;

static inline const NativeNode *node(Ref r) { return &r.w->nodes[r.at]; }
static inline const char *said(const NativeWindow *w, uint32_t at) { return at != 0 ? w->said + at : ""; }
static inline bool is(Ref r, int state) { return r.w != NULL && (node(r)->states >> state & 1) != 0; }
static inline bool starts(char byte) { return ((uint8_t)byte & 0xC0) != 0x80; }
const char *reader_name(Ref r);
/* NULL for what has none. */
const char *reader_text(Ref r);
/* `near` is where it may stand. -1 when it is not there. */
int64_t reader_find(const NativeWindow *w, uint64_t id, uint64_t near);

/* Of a text the reader counts characters, and we bytes: how many in so many, and where one starts (or the end). */
int32_t reader_chars(const char *s, size_t bytes);
size_t reader_byte(const char *s, int32_t n);
/* What is selected in a field, the caret last; the end of any other text. */
void reader_selected(Ref r, int32_t out[2]);

/* From the screen (0), the window (1) or the parent (2). */
Rect reader_place(Ref r, uint32_t from);
/* The line of a terminal that byte `at` is in. Of another text there is only the whole. */
Rect reader_line_place(Ref r, size_t at, uint32_t from);

/* The child of `r` at `place`; where there are not so many, `*count` says how many. */
bool reader_child(Ref r, int32_t place, Ref *out, int32_t *count);
Ref reader_parent(Ref r);
int32_t reader_index(Ref r);
void reader_path(Ref r, char out[96]);
bool reader_ref(const char *path, Ref *out);
void reader_forget(NativeWindow *w);

/* The bus of the readers, NULL while there is none; answers what they ask on it, as a filter. */
extern DBusConnection *native_reader;
DBusHandlerResult reader_asked(DBusConnection *bus, DBusMessage *msg, void *data);
void reader_put(It *it, int type, const void *v);
void reader_put_int(It *it, int32_t v);
void reader_put_said(It *it, const char *text);
void reader_put_place(It *it, const char *name, const char *path);
void reader_put_ref(It *it, Ref r);
#endif

#endif
