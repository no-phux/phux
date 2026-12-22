#include <ghostty/vt.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
static uint8_t *slurp(const char *p, size_t *n) {
    FILE *f = fopen(p, "rb");
    if (!f)
        exit(2);
    fseek(f, 0, SEEK_END);
    *n = ftell(f);
    rewind(f);
    uint8_t *b = malloc(*n + 1);
    if (fread(b, 1, *n, f) != *n)
        exit(2);
    fclose(f);
    return b;
}
static double now() {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}
static GhosttyTerminal mk(int c, int r) {
    GhosttyTerminal t = 0;
    if (ghostty_terminal_new(NULL, &t, c, r))
        exit(3);
    size_t l = 10000, b = SIZE_MAX;
    ghostty_terminal_set(t, GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES, &l);
    ghostty_terminal_set(t, GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES, &b);
    return t;
}
static void col(GhosttyStyleColor c) {
    if (c.tag == 0)
        printf(" d");
    else if (c.tag == 1)
        printf(" p%u", c.value.palette);
    else
        printf(" r%02x%02x%02x", c.value.rgb.r, c.value.rgb.g, c.value.rgb.b);
}
static void dump(GhosttyTerminal t, int cols, int rows) {
    uint16_t x, y;
    bool pw, vis;
    GhosttyTerminalScreen sc = 0;
    ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_CURSOR_X, &x);
    ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_CURSOR_Y, &y);
    ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_CURSOR_PENDING_WRAP, &pw);
    ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN, &sc);
    size_t sb = 0;
    ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_SCROLLBACK_ROWS, &sb);
    printf("H %u %u %d %d %zu\n", y, x, pw, (int)sc, (size_t)sb);
    for (int r = 0; r < rows; r++)
        for (int c = 0; c < cols; c++) {
            GhosttyPoint p = {.tag = GHOSTTY_POINT_TAG_ACTIVE};
            p.value.coordinate.x = c;
            p.value.coordinate.y = r;
            GhosttyGridRef g;
            if (ghostty_terminal_grid_ref(t, p, &g))
                continue;
            GhosttyCell ce;
            ghostty_grid_ref_cell(&g, &ce);
            uint32_t cp = 0;
            int tag = 0, w = 0;
            ghostty_cell_get(ce, GHOSTTY_CELL_DATA_CODEPOINT, &cp);
            ghostty_cell_get(ce, GHOSTTY_CELL_DATA_CONTENT_TAG, &tag);
            ghostty_cell_get(ce, GHOSTTY_CELL_DATA_WIDE, &w);
            GhosttyStyle s;
            ghostty_grid_ref_style(&g, &s);
            if (tag == 2) {
                s.bg_color.tag = 1;
                ghostty_cell_get(ce, GHOSTTY_CELL_DATA_COLOR_PALETTE, &s.bg_color.value.palette);
            }
            if (tag == 3) {
                s.bg_color.tag = 2;
                ghostty_cell_get(ce, GHOSTTY_CELL_DATA_COLOR_RGB, &s.bg_color.value.rgb);
            }
            if (!cp && !w && !s.bg_color.tag && !s.fg_color.tag && !s.underline_color.tag && !s.flags)
                continue;
            if (tag == 1) {
                uint32_t b[32];
                size_t n = 0;
                ghostty_grid_ref_graphemes(&g, b, 32, &n);
                printf("%d %d ", r, c);
                for (size_t i = 0; i < n; i++)
                    printf("%s%x", i ? "+" : "", b[i]);
            } else
                printf("%d %d %x", r, c, cp);
            printf(" w%d", w);
            col(s.fg_color);
            col(s.bg_color);
            col(s.underline_color);
            int f = s.flags;
            printf(" %d u%d\n", f & 255, GHOSTTY_STYLE_UNDERLINE(s));
        }
}
static void all(GhosttyTerminal t, int cols) {
    size_t n = 0;
    ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_TOTAL_ROWS, &n);
    uint16_t x, y;
    ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_CURSOR_X, &x);
    ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_CURSOR_Y, &y);
    printf("H %u %u %zu\n", y, x, n);
    for (size_t r = 0; r < n; r++) {
        char o[8192];
        int k = 0, e = 0;
        for (int c = 0; c < cols; c++) {
            GhosttyPoint p = {.tag = GHOSTTY_POINT_TAG_SCREEN};
            p.value.coordinate.x = c;
            p.value.coordinate.y = r;
            GhosttyGridRef g;
            if (ghostty_terminal_grid_ref(t, p, &g))
                continue;
            GhosttyCell ce;
            ghostty_grid_ref_cell(&g, &ce);
            int w = 0, tag = 0;
            ghostty_cell_get(ce, GHOSTTY_CELL_DATA_WIDE, &w);
            ghostty_cell_get(ce, GHOSTTY_CELL_DATA_CONTENT_TAG, &tag);
            if (w == 2)
                continue;
            uint32_t b[32] = {0};
            size_t m = 0;
            if (tag == 1)
                ghostty_grid_ref_graphemes(&g, b, 32, &m);
            else if (tag == 0) {
                ghostty_cell_get(ce, GHOSTTY_CELL_DATA_CODEPOINT, b);
                m = 1;
            }
            if (!m || !b[0]) {
                o[k++] = 32;
                continue;
            }
            for (size_t i = 0; i < m; i++)
                k += sprintf(o + k, b[i] < 127 && b[i] > 32 ? "%c" : b[i] == 32 ? " " : "<%x>", b[i]);
            if (b[0] != 32)
                e = k;
        }
        o[e] = 0;
        puts(o);
    }
}
int main(int a, char **v) {
    size_t n;
    uint8_t *b = slurp(v[2], &n);
    int cols = atoi(v[3]), rows = atoi(v[4]);
    if (!strcmp(v[1], "cases")) {
        size_t o = 0;
        int i = 0;
        while (o + 4 <= n) {
            uint32_t l;
            memcpy(&l, b + o, 4);
            o += 4;
            GhosttyTerminal t = mk(cols, rows);
            ghostty_terminal_vt_write(t, b + o, l);
            o += l;
            printf("CASE %d\n", i++);
            dump(t, cols, rows);
            ghostty_terminal_free(t);
        }
        return 0;
    }
    if (!strcmp(v[1], "reflow")) {
        size_t o = 0;
        int i = 0;
        while (o + 4 <= n) {
            uint32_t l;
            memcpy(&l, b + o, 4);
            o += 4;
            GhosttyTerminal t = mk(cols, rows);
            ghostty_terminal_vt_write(t, b + o, l);
            o += l;
            printf("CASE %d\n", i++);
            all(t, cols);
            for (int k = 5; k + 1 < a; k += 2) {
                int c = atoi(v[k]), r = atoi(v[k + 1]);
                ghostty_terminal_resize(t, c, r, 8, 16);
                all(t, c);
            }
            ghostty_terminal_free(t);
        }
        return 0;
    }
    double best = 0;
    for (int k = 0; k < atoi(v[5]); k++) {
        GhosttyTerminal t = mk(cols, rows);
        double s = now();
        for (size_t o = 0; o < n; o += 65536)
            ghostty_terminal_vt_write(t, b + o, n - o < 65536 ? n - o : 65536);
        double m = n / (now() - s) / 1048576;
        if (m > best)
            best = m;
        ghostty_terminal_free(t);
    }
    printf("%.1f\n", best);
}
