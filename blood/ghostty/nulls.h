/* What nulls.c calls with: a working handle of each kind, and a child for each call that tells how it ended. */
#include <ghostty/vt.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

enum { TRAPPED = 77, WRONG = 78, OPTIONS = 64 };

static void leave(void) { fflush(stdout); _exit(TRAPPED); }
void _longjmp(void *to, int value) { (void)to; (void)value; leave(); }
void longjmp(void *to, int value) { (void)to; (void)value; leave(); }

static GhosttyTerminal t;
static GhosttyRenderState r;
static GhosttyRenderStateRowIterator rows;
static GhosttyRenderStateRowCells cells;
static GhosttyRenderStateImageIterator drawn;
static GhosttyFormatter f;
static GhosttyKeyEncoder ke;
static GhosttyKeyEvent kv;
static GhosttyMouseEncoder me;
static GhosttyMouseEvent mv;
static GhosttySearch search;
static GhosttySelectionGesture gesture;
static GhosttySelectionGestureEvent touch;
static GhosttySnapshotDecoder decoder;
static GhosttyKittyGraphics kitty;
static GhosttyKittyGraphicsImage image;
static GhosttyKittyGraphicsImageIterator images;
static GhosttyKittyGraphicsPlacementIterator placements;
static GhosttyTrackedGridRef tracked;
static uint8_t *snapshot;
static size_t snapshot_len;
static int failed;

static void need(int ok, const char *what) {
    if (ok) return;
    printf("nulls: %s failed\n", what);
    fflush(stdout);
    _exit(1);
}

/* A null allocator is the default one, so every handle here is also a test of that. */
#define MAKE(handle, call) need((call) == GHOSTTY_SUCCESS && (handle) != NULL, #call)

static void make_all(void) {
    MAKE(t, ghostty_terminal_new(NULL, &t, 20, 5));
    const char *text = "one two\r\n\x1b[31mthree\x1b_Ga=T,f=24,s=1,v=1,i=7;AAAA\x1b\\";
    ghostty_terminal_resize(t, 20, 5, 8, 16);
    ghostty_terminal_vt_write(t, (const uint8_t *)text, strlen(text));
    MAKE(r, ghostty_render_state_new(NULL, &r));
    need(ghostty_render_state_update(r, t) == GHOSTTY_SUCCESS, "update");
    MAKE(rows, ghostty_render_state_row_iterator_new(NULL, &rows));
    MAKE(cells, ghostty_render_state_row_cells_new(NULL, &cells));
    MAKE(drawn, ghostty_render_state_image_iterator_new(NULL, &drawn));
    MAKE(f, ghostty_formatter_terminal_new(NULL, &f, t));
    MAKE(ke, ghostty_key_encoder_new(NULL, &ke));
    MAKE(kv, ghostty_key_event_new(NULL, &kv));
    MAKE(me, ghostty_mouse_encoder_new(NULL, &me));
    MAKE(mv, ghostty_mouse_event_new(NULL, &mv));
    MAKE(search, ghostty_search_new(NULL, &search, t));
    MAKE(gesture, ghostty_selection_gesture_new(NULL, &gesture));
    MAKE(touch, ghostty_selection_gesture_event_new(NULL, &touch, 0));
    MAKE(snapshot, ghostty_snapshot_encode_alloc(t, NULL, &snapshot, &snapshot_len));
    MAKE(decoder, ghostty_snapshot_decoder_new_buf(NULL, &decoder, snapshot, snapshot_len));
    MAKE(kitty, ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_KITTY_GRAPHICS, &kitty));
    image = ghostty_kitty_graphics_image(kitty, 7);
    need(image != NULL, "image");
    MAKE(images, ghostty_kitty_graphics_image_iterator_new(NULL, &images));
    MAKE(placements, ghostty_kitty_graphics_placement_iterator_new(NULL, &placements));
    MAKE(tracked, ghostty_terminal_grid_ref_track(t, (GhosttyPoint){0}, &tracked));
}

static void judge(pid_t child, const char *name, const char *how) {
    int status;
    waitpid(child, &status, 0);
    if (status == 0) return;
    failed = 1;
    const char *what = WIFSIGNALED(status) ? "crashed" : WEXITSTATUS(status) == TRAPPED ? "trapped" : "said success";
    printf("nulls: %s with %s %s\n", name, how, what);
}

#define CHILD(name, how, body)          \
    {                                   \
        fflush(stdout);                 \
        pid_t child = fork();           \
        if (child == 0) { body _exit(0); } \
        judge(child, #name, how);       \
    }
/* What a call returns: a result, which has to be an error for nulls alone; another value; nothing. */
#define R(call) if ((call) == GHOSTTY_SUCCESS) _exit(WRONG);
#define O(call) (void)(call);
#define V(call) call;
/* `i` is each option in turn, for the calls that take one. */
#define T(name, returns, nulls, live, options)                                \
    CHILD(name, "nulls alone", returns(name nulls))                           \
    CHILD(name, "handles", for (int i = 0; i < options; i++) { (void)i; name live; })
