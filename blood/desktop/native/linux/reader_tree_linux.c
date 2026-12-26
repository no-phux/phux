/* What a screen reader finds in the windows: things, their texts and their places. See reader_linux.h. */
#include "reader_linux.h"

#include <errno.h> /* program_invocation_short_name */
#include <math.h>
#include <stdio.h>
#include <string.h>

#ifdef NATIVE_HAS_BUS

const char *reader_name(Ref r) { return r.w == NULL ? program_invocation_short_name : r.at == 0 ? r.w->said : said(r.w, node(r)->name); }
const char *reader_text(Ref r) { return r.w != NULL && node(r)->text != 0 ? said(r.w, node(r)->text) : NULL; }

int64_t reader_find(const NativeWindow *w, uint64_t id, uint64_t near) {
    if (near < w->count && w->nodes[near].id == id) return (int64_t)near;
    for (uint64_t i = 0; i < w->count; i++) if (w->nodes[i].id == id) return (int64_t)i;
    return -1;
}

/* ---- Text: characters outside, bytes inside ---- */

int32_t reader_chars(const char *s, size_t bytes) {
    int32_t n = 0;
    for (size_t i = 0; i < bytes; i++) n += starts(s[i]);
    return n;
}

size_t reader_byte(const char *s, int32_t n) {
    size_t i = 0;
    while (s[i] != 0 && n > 0) n -= starts(s[++i]);
    return i;
}

static int32_t chars_of_utf16(const char *s, uint32_t units) {
    int32_t n = 0;
    for (uint32_t at = 0; *s != 0 && at < units; s++) {
        if (!starts(*s)) continue;
        at += (uint8_t)*s >= 0xF0 ? 2 : 1;
        n++;
    }
    return n;
}

void reader_selected(Ref r, int32_t out[2]) {
    const char *text = reader_text(r);
    bool field = is(r, NATIVE_IS_EDITABLE) && is(r, NATIVE_IS_FOCUSED);
    for (int i = 0; i < 2; i++) out[i] = field ? chars_of_utf16(text, r.w->selected[i]) : reader_chars(text, strlen(text));
}

/* ---- Places ---- */

Rect reader_place(Ref r, uint32_t from) {
    enum { SCREEN, WINDOW, PARENT };
    if (r.w == NULL) return (Rect){ 0 };
    const NativeNode *n = node(r), *up = &r.w->nodes[from == PARENT ? n->parent : 0];
    double k = (double)r.w->ui.scale;
    Rect out = { (int32_t)lround((n->x - up->x) * k), (int32_t)lround((n->y - up->y) * k), (int32_t)lround(n->w * k), (int32_t)lround(n->h * k) };
    if (from == SCREEN) native_x11_origin(r.w, &out.x, &out.y);
    return out;
}

Rect reader_line_place(Ref r, size_t at, uint32_t from) {
    Rect all = reader_place(r, from);
    if (node(r)->row <= 0) return all;
    double row = (double)(node(r)->row * r.w->ui.scale);
    int32_t line = 0;
    for (const char *s = reader_text(r); at > 0; at--) line += *s++ == '\n';
    return (Rect){ all.x, all.y + (int32_t)lround(line * row), all.w, (int32_t)lround(row) };
}

/* ---- The tree ---- */

bool reader_child(Ref r, int32_t place, Ref *out, int32_t *count) {
    int32_t n = 0;
    for (NativeWindow *w = r.w == NULL ? native_windows : NULL; w != NULL; w = w->next) {
        if (w->count > 0 && n++ == place) { *out = (Ref){ w, 0 }; return true; }
    }
    for (uint64_t i = r.at + 1; r.w != NULL && i < r.w->count; i++) {
        if (r.w->nodes[i].parent == r.at && n++ == place) { *out = (Ref){ r.w, i }; return true; }
    }
    *count = n;
    return false;
}

Ref reader_parent(Ref r) { return r.at == 0 ? (Ref){ 0 } : (Ref){ r.w, node(r)->parent }; }

int32_t reader_index(Ref r) {
    Ref at;
    int32_t none, i = 0;
    while (reader_child(reader_parent(r), i, &at, &none) && (at.w != r.w || at.at != r.at)) i++;
    return i;
}

void reader_path(Ref r, char out[96]) {
    if (r.w == NULL) strcpy(out, READER_ROOT);
    else snprintf(out, 96, READER_PATH "w%llx/%llx", (unsigned long long)r.w->ui.host, (unsigned long long)node(r)->id);
}

bool reader_ref(const char *path, Ref *out) {
    *out = (Ref){ 0 };
    if (path == NULL || strcmp(path, READER_ROOT) == 0) return path != NULL;
    unsigned long long host = 0, id = 0;
    if (sscanf(path, READER_PATH "w%llx/%llx", &host, &id) != 2) return false;
    NativeWindow *w = native_windows;
    while (w != NULL && w->ui.host != host) w = w->next;
    int64_t at = w != NULL ? reader_find(w, id, 0) : -1;
    if (at >= 0) *out = (Ref){ w, (uint64_t)at };
    return at >= 0;
}

#endif
