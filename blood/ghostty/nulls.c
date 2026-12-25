/* Calls every entry point of the engine with the nulls that libghostty's header allows: first
 * nothing but nulls, then working handles with nulls for the rest. The engine answers a trap of
 * Blood's with zero, which reads as success, so this program takes the jump it leaves by.
 *
 * nulls.sh builds and runs this, and fails when an entry point is missing below. */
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

int main(void) {
    printf("nulls: making the handles\n");
    make_all();
    void *made = NULL;
    T(ghostty_alloc, O, (NULL, 0), (NULL, 0), 1)
    T(ghostty_build_info, R, (0, NULL), (0, NULL), 1)
    T(ghostty_cell_get, R, (0, 0, NULL), (0, i, NULL), OPTIONS)
    T(ghostty_cell_get_multi, R, (0, 0, NULL, NULL, NULL), (0, 0, NULL, NULL, NULL), 1)
    T(ghostty_color_contrast, O, (NULL, NULL), (NULL, NULL), 1)
    T(ghostty_color_luminance, O, (NULL), (NULL), 1)
    T(ghostty_color_palette_default, V, (NULL), (NULL), 1)
    T(ghostty_color_palette_generate, V, (NULL, NULL, NULL, NULL, 0, NULL), (NULL, NULL, NULL, NULL, 0, NULL), 1)
    T(ghostty_color_parse, R, (NULL, 0, NULL), (NULL, 0, NULL), 1)
    T(ghostty_color_parse_palette_entry, R, (NULL, 0, NULL, NULL), (NULL, 0, NULL, NULL), 1)
    T(ghostty_color_parse_x11, R, (NULL, 0, NULL), (NULL, 0, NULL), 1)
    T(ghostty_color_perceived_luminance, O, (NULL), (NULL), 1)
    T(ghostty_color_rgb_get, V, (NULL, NULL, NULL, NULL), (NULL, NULL, NULL, NULL), 1)
    T(ghostty_color_scheme_report_encode, R, (0, NULL, 0, NULL), (0, NULL, 0, NULL), 1)
    T(ghostty_color_x11_name_count, O, (), (), 1)
    T(ghostty_color_x11_names, O, (), (), 1)
    T(ghostty_focus_encode, R, (0, NULL, 0, NULL), (0, NULL, 0, NULL), 1)
    T(ghostty_formatter_format, R, (0, (GhosttyWriter){0}), (f, (GhosttyWriter){0}), 1)
    T(ghostty_formatter_format_alloc, R, (0, NULL, NULL, NULL), (f, NULL, NULL, NULL), 1)
    T(ghostty_formatter_format_buf, R, (0, NULL, 0, NULL), (f, NULL, 0, NULL), 1)
    T(ghostty_formatter_free, V, (0), (f), 1)
    T(ghostty_formatter_get, R, (0, 0, NULL), (f, i, NULL), OPTIONS)
    T(ghostty_formatter_set, R, (0, 0, NULL), (f, i, NULL), OPTIONS)
    T(ghostty_formatter_terminal_new, R, (NULL, NULL, 0), (NULL, (void *)&made, t), 1)
    T(ghostty_free, V, (NULL, NULL, 0), (NULL, NULL, 0), 1)
    T(ghostty_grid_ref_cell, R, (NULL, NULL), (NULL, NULL), 1)
    T(ghostty_grid_ref_graphemes, R, (NULL, NULL, 0, NULL), (NULL, NULL, 0, NULL), 1)
    T(ghostty_grid_ref_hyperlink_uri, R, (NULL, NULL, 0, NULL), (NULL, NULL, 0, NULL), 1)
    T(ghostty_grid_ref_row, R, (NULL, NULL), (NULL, NULL), 1)
    T(ghostty_grid_ref_style, R, (NULL, NULL), (NULL, NULL), 1)
    T(ghostty_key_encoder_encode, R, (0, 0, NULL, 0, NULL), (ke, kv, NULL, 0, NULL), 1)
    T(ghostty_key_encoder_free, V, (0), (ke), 1)
    T(ghostty_key_encoder_get, R, (0, 0, NULL), (ke, i, NULL), OPTIONS)
    T(ghostty_key_encoder_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_key_encoder_set, R, (0, 0, NULL), (ke, i, NULL), OPTIONS)
    T(ghostty_key_encoder_set_from_terminal, R, (0, 0), (ke, t), 1)
    T(ghostty_key_event_free, V, (0), (kv), 1)
    T(ghostty_key_event_get_action, O, (0), (kv), 1)
    T(ghostty_key_event_get_composing, O, (0), (kv), 1)
    T(ghostty_key_event_get_consumed_mods, O, (0), (kv), 1)
    T(ghostty_key_event_get_key, O, (0), (kv), 1)
    T(ghostty_key_event_get_mods, O, (0), (kv), 1)
    T(ghostty_key_event_get_unshifted_codepoint, O, (0), (kv), 1)
    T(ghostty_key_event_get_utf8, O, (0), (kv), 1)
    T(ghostty_key_event_get_win32, O, (0), (kv), 1)
    T(ghostty_key_event_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_key_event_set_action, R, (0, 0), (kv, 0), 1)
    T(ghostty_key_event_set_composing, R, (0, 0), (kv, 0), 1)
    T(ghostty_key_event_set_consumed_mods, R, (0, 0), (kv, 0), 1)
    T(ghostty_key_event_set_key, R, (0, 0), (kv, 0), 1)
    T(ghostty_key_event_set_mods, R, (0, 0), (kv, 0), 1)
    T(ghostty_key_event_set_unshifted_codepoint, R, (0, 0), (kv, 0), 1)
    T(ghostty_key_event_set_utf8, R, (0, (GhosttyString){0}), (kv, (GhosttyString){0}), 1)
    T(ghostty_key_event_set_win32, R, (0, (GhosttyKeyEventWin32){0}), (kv, (GhosttyKeyEventWin32){0}), 1)
    T(ghostty_kitty_graphics_animation_tick, R, (0, 0, NULL), (kitty, 0, NULL), 1)
    T(ghostty_kitty_graphics_get, R, (0, 0, NULL), (kitty, i, NULL), OPTIONS)
    T(ghostty_kitty_graphics_image, O, (0, 0), (kitty, 0), 1)
    T(ghostty_kitty_graphics_image_get, R, (0, 0, NULL), (image, i, NULL), OPTIONS)
    T(ghostty_kitty_graphics_image_get_multi, R, (0, 0, NULL, NULL, NULL), (image, 0, NULL, NULL, NULL), 1)
    T(ghostty_kitty_graphics_image_iterator_free, V, (0), (images), 1)
    T(ghostty_kitty_graphics_image_iterator_get_image, O, (0), (images), 1)
    T(ghostty_kitty_graphics_image_iterator_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_kitty_graphics_image_iterator_next, O, (0), (images), 1)
    T(ghostty_kitty_graphics_placement_get, R, (0, 0, NULL), (placements, i, NULL), OPTIONS)
    T(ghostty_kitty_graphics_placement_get_multi, R, (0, 0, NULL, NULL, NULL), (placements, 0, NULL, NULL, NULL), 1)
    T(ghostty_kitty_graphics_placement_grid_size, R, (0, 0, 0, NULL, NULL), (placements, image, t, NULL, NULL), 1)
    T(ghostty_kitty_graphics_placement_iterator_free, V, (0), (placements), 1)
    T(ghostty_kitty_graphics_placement_iterator_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_kitty_graphics_placement_iterator_set, R, (0, 0, NULL), (placements, i, NULL), OPTIONS)
    T(ghostty_kitty_graphics_placement_next, O, (0), (placements), 1)
    T(ghostty_kitty_graphics_placement_pixel_size, R, (0, 0, 0, NULL, NULL), (placements, image, t, NULL, NULL), 1)
    T(ghostty_kitty_graphics_placement_rect, R, (0, 0, 0, NULL), (placements, image, t, NULL), 1)
    T(ghostty_kitty_graphics_placement_render_info, R, (0, 0, 0, NULL), (placements, image, t, NULL), 1)
    T(ghostty_kitty_graphics_placement_source_rect, R, (0, 0, NULL, NULL, NULL, NULL), (placements, image, NULL, NULL, NULL, NULL), 1)
    T(ghostty_kitty_graphics_placement_viewport_pos, R, (0, 0, 0, NULL, NULL), (placements, image, t, NULL, NULL), 1)
    T(ghostty_mode_report_encode, R, (0, 0, NULL, 0, NULL), (0, 0, NULL, 0, NULL), 1)
    T(ghostty_mouse_encoder_encode, R, (0, 0, NULL, 0, NULL), (me, mv, NULL, 0, NULL), 1)
    T(ghostty_mouse_encoder_free, V, (0), (me), 1)
    T(ghostty_mouse_encoder_get, R, (0, 0, NULL), (me, i, NULL), OPTIONS)
    T(ghostty_mouse_encoder_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_mouse_encoder_reset, R, (0), (me), 1)
    T(ghostty_mouse_encoder_set, R, (0, 0, NULL), (me, i, NULL), OPTIONS)
    T(ghostty_mouse_encoder_set_from_terminal, R, (0, 0), (me, t), 1)
    T(ghostty_mouse_event_clear_button, R, (0), (mv), 1)
    T(ghostty_mouse_event_free, V, (0), (mv), 1)
    T(ghostty_mouse_event_get_action, O, (0), (mv), 1)
    T(ghostty_mouse_event_get_button, R, (0, NULL), (mv, NULL), 1)
    T(ghostty_mouse_event_get_mods, O, (0), (mv), 1)
    T(ghostty_mouse_event_get_position, O, (0), (mv), 1)
    T(ghostty_mouse_event_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_mouse_event_set_action, R, (0, 0), (mv, 0), 1)
    T(ghostty_mouse_event_set_button, R, (0, 0), (mv, 0), 1)
    T(ghostty_mouse_event_set_mods, R, (0, 0), (mv, 0), 1)
    T(ghostty_mouse_event_set_position, R, (0, (GhosttyMousePosition){0}), (mv, (GhosttyMousePosition){0}), 1)
    T(ghostty_osc_command_data, R, (0, 0, NULL), (0, 0, NULL), 1)
    T(ghostty_osc_command_type, O, (0), (0), 1)
    T(ghostty_osc_end, O, (0, 0), (0, 0), 1)
    T(ghostty_osc_free, V, (0), (0), 1)
    T(ghostty_osc_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_osc_next, V, (0, 0), (0, 0), 1)
    T(ghostty_osc_reset, V, (0), (0), 1)
    T(ghostty_osc_set, R, (0, 0, NULL), (0, i, NULL), OPTIONS)
    T(ghostty_paste_encode, R, (NULL, 0, 0, NULL, 0, NULL), (NULL, 0, 0, NULL, 0, NULL), 1)
    T(ghostty_paste_is_safe, O, (NULL, 0), (NULL, 0), 1)
    T(ghostty_render_state_begin_update, R, (0, 0), (r, t), 1)
    T(ghostty_render_state_clean, R, (0), (r), 1)
    T(ghostty_render_state_end_update, R, (0), (r), 1)
    T(ghostty_render_state_free, V, (0), (r), 1)
    T(ghostty_render_state_get, R, (0, 0, NULL), (r, i, NULL), OPTIONS)
    T(ghostty_render_state_get_multi, R, (0, 0, NULL, NULL, NULL), (r, 0, NULL, NULL, NULL), 1)
    T(ghostty_render_state_image_get, R, (0, 0, NULL), (drawn, i, NULL), OPTIONS)
    T(ghostty_render_state_image_get_multi, R, (0, 0, NULL, NULL, NULL), (drawn, 0, NULL, NULL, NULL), 1)
    T(ghostty_render_state_image_iterator_free, V, (0), (drawn), 1)
    T(ghostty_render_state_image_iterator_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_render_state_image_iterator_next, O, (0), (drawn), 1)
    T(ghostty_render_state_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_render_state_row_cells_free, V, (0), (cells), 1)
    T(ghostty_render_state_row_cells_get, R, (0, 0, NULL), (cells, i, NULL), OPTIONS)
    T(ghostty_render_state_row_cells_get_multi, R, (0, 0, NULL, NULL, NULL), (cells, 0, NULL, NULL, NULL), 1)
    T(ghostty_render_state_row_cells_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_render_state_row_cells_next, O, (0), (cells), 1)
    T(ghostty_render_state_row_cells_select, R, (0, 0), (cells, 0), 1)
    T(ghostty_render_state_row_get, R, (0, 0, NULL), (rows, i, NULL), OPTIONS)
    T(ghostty_render_state_row_get_multi, R, (0, 0, NULL, NULL, NULL), (rows, 0, NULL, NULL, NULL), 1)
    T(ghostty_render_state_row_iterator_free, V, (0), (rows), 1)
    T(ghostty_render_state_row_iterator_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_render_state_row_iterator_next, O, (0), (rows), 1)
    T(ghostty_render_state_row_iterator_next_dirty, O, (0, NULL), (rows, NULL), 1)
    T(ghostty_render_state_row_set, R, (0, 0, NULL), (rows, i, NULL), OPTIONS)
    T(ghostty_render_state_set, R, (0, 0, NULL), (r, i, NULL), OPTIONS)
    T(ghostty_render_state_update, R, (0, 0), (r, t), 1)
    T(ghostty_row_get, R, (0, 0, NULL), (0, i, NULL), OPTIONS)
    T(ghostty_row_get_multi, R, (0, 0, NULL, NULL, NULL), (0, 0, NULL, NULL, NULL), 1)
    T(ghostty_search_feed, R, (0), (search), 1)
    T(ghostty_search_free, V, (0), (search), 1)
    T(ghostty_search_get, R, (0, 0, NULL), (search, i, NULL), OPTIONS)
    T(ghostty_search_get_multi, R, (0, 0, NULL, NULL, NULL), (search, 0, NULL, NULL, NULL), 1)
    T(ghostty_search_new, R, (NULL, NULL, 0), (NULL, (void *)&made, t), 1)
    T(ghostty_search_run, R, (0), (search), 1)
    T(ghostty_search_select_next, R, (0), (search), 1)
    T(ghostty_search_select_prev, R, (0), (search), 1)
    T(ghostty_search_set, R, (0, 0, NULL), (search, i, NULL), OPTIONS)
    T(ghostty_search_tick, R, (0, NULL), (search, NULL), 1)
    T(ghostty_selection_gesture_event, R, (0, 0, 0, NULL), (gesture, t, touch, NULL), 1)
    T(ghostty_selection_gesture_event_free, V, (0), (touch), 1)
    T(ghostty_selection_gesture_event_new, R, (NULL, NULL, 0), (NULL, (void *)&made, 0), 1)
    T(ghostty_selection_gesture_event_set, R, (0, 0, NULL), (touch, i, NULL), OPTIONS)
    T(ghostty_selection_gesture_free, V, (0, 0), (gesture, t), 1)
    T(ghostty_selection_gesture_get, R, (0, 0, 0, NULL), (gesture, t, i, NULL), OPTIONS)
    T(ghostty_selection_gesture_get_multi, R, (0, 0, 0, NULL, NULL, NULL), (gesture, t, 0, NULL, NULL, NULL), 1)
    T(ghostty_selection_gesture_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_selection_gesture_reset, V, (0, 0), (gesture, t), 1)
    T(ghostty_sgr_attribute_tag, O, (NULL), (NULL), 1)
    T(ghostty_sgr_attribute_value, O, (NULL), (NULL), 1)
    T(ghostty_sgr_free, V, (0), (0), 1)
    T(ghostty_sgr_new, R, (NULL, NULL), (NULL, (void *)&made), 1)
    T(ghostty_sgr_next, O, (0, NULL), (0, NULL), 1)
    T(ghostty_sgr_reset, V, (0), (0), 1)
    T(ghostty_sgr_set_params, R, (0, NULL, NULL, 0), (0, NULL, NULL, 0), 1)
    T(ghostty_sgr_unknown_full, O, ((GhosttySgrUnknown){0}, NULL), ((GhosttySgrUnknown){0}, NULL), 1)
    T(ghostty_sgr_unknown_partial, O, ((GhosttySgrUnknown){0}, NULL), ((GhosttySgrUnknown){0}, NULL), 1)
    T(ghostty_size_report_encode, R, (0, NULL, NULL, 0, NULL), (0, NULL, NULL, 0, NULL), 1)
    T(ghostty_sized_init, V, (NULL, 0), (NULL, 0), 1)
    T(ghostty_snapshot_decoder_decode, R, (0, NULL), (decoder, NULL), 1)
    T(ghostty_snapshot_decoder_free, V, (0), (decoder), 1)
    T(ghostty_snapshot_decoder_get, R, (0, 0, NULL), (decoder, i, NULL), OPTIONS)
    T(ghostty_snapshot_decoder_get_multi, R, (0, 0, NULL, NULL, NULL), (decoder, 0, NULL, NULL, NULL), 1)
    T(ghostty_snapshot_decoder_new, R, (NULL, NULL, (GhosttyReader){0}), (NULL, (void *)&made, (GhosttyReader){0}), 1)
    T(ghostty_snapshot_decoder_new_buf, R, (NULL, NULL, NULL, 0), (NULL, (void *)&made, NULL, 0), 1)
    T(ghostty_snapshot_decoder_next, R, (0), (decoder), 1)
    T(ghostty_snapshot_decoder_ready, R, (0, NULL), (decoder, NULL), 1)
    T(ghostty_snapshot_decoder_set, R, (0, 0, NULL), (decoder, i, NULL), OPTIONS)
    T(ghostty_snapshot_encode, R, (0, (GhosttyWriter){0}), (t, (GhosttyWriter){0}), 1)
    T(ghostty_snapshot_encode_alloc, R, (0, NULL, NULL, NULL), (t, NULL, NULL, NULL), 1)
    T(ghostty_snapshot_encode_buf, R, (0, NULL, 0, NULL), (t, NULL, 0, NULL), 1)
    T(ghostty_style_default, V, (NULL), (NULL), 1)
    T(ghostty_style_is_default, O, (NULL), (NULL), 1)
    T(ghostty_sys_log_stderr, V, (NULL, 0, NULL, 0, NULL, 0), (NULL, 0, NULL, 0, NULL, 0), 1)
    T(ghostty_sys_set, R, (0, NULL), (i, NULL), OPTIONS)
    T(ghostty_terminal_compress, R, (0, 0, NULL), (t, 0, NULL), 1)
    T(ghostty_terminal_compression_activity, R, (0, NULL), (t, NULL), 1)
    T(ghostty_terminal_continuation_alloc, R, (0, NULL, NULL, NULL), (t, NULL, NULL, NULL), 1)
    T(ghostty_terminal_continuation_buf, R, (0, NULL, 0, NULL), (t, NULL, 0, NULL), 1)
    T(ghostty_terminal_continuation_write, R, (0, (GhosttyWriter){0}), (t, (GhosttyWriter){0}), 1)
    T(ghostty_terminal_free, V, (0), (t), 1)
    T(ghostty_terminal_get, R, (0, 0, NULL), (t, i, NULL), OPTIONS)
    T(ghostty_terminal_get_multi, R, (0, 0, NULL, NULL, NULL), (t, 0, NULL, NULL, NULL), 1)
    T(ghostty_terminal_grid_ref, R, (0, (GhosttyPoint){0}, NULL), (t, (GhosttyPoint){0}, NULL), 1)
    T(ghostty_terminal_grid_ref_track, R, (0, (GhosttyPoint){0}, NULL), (t, (GhosttyPoint){0}, NULL), 1)
    T(ghostty_terminal_new, R, (NULL, NULL, 0, 0), (NULL, (void *)&made, 0, 0), 1)
    T(ghostty_terminal_paste, R, (0, NULL, NULL), (t, NULL, NULL), 1)
    T(ghostty_terminal_point_from_grid_ref, R, (0, NULL, 0, NULL), (t, NULL, 0, NULL), 1)
    T(ghostty_terminal_reset, V, (0), (t), 1)
    T(ghostty_terminal_resize, R, (0, 0, 0, 0, 0), (t, 0, 0, 0, 0), 1)
    T(ghostty_terminal_scroll_viewport, R, (0, (GhosttyTerminalScrollViewport){0}), (t, (GhosttyTerminalScrollViewport){0}), 1)
    T(ghostty_terminal_select_all, R, (0, NULL), (t, NULL), 1)
    T(ghostty_terminal_select_line, R, (0, NULL, NULL), (t, NULL, NULL), 1)
    T(ghostty_terminal_select_output, R, (0, NULL, NULL), (t, NULL, NULL), 1)
    T(ghostty_terminal_select_word, R, (0, NULL, NULL), (t, NULL, NULL), 1)
    T(ghostty_terminal_select_word_between, R, (0, NULL, NULL), (t, NULL, NULL), 1)
    T(ghostty_terminal_selection_adjust, R, (0, NULL, 0), (t, NULL, 0), 1)
    T(ghostty_terminal_selection_contains, R, (0, NULL, (GhosttyPoint){0}, NULL), (t, NULL, (GhosttyPoint){0}, NULL), 1)
    T(ghostty_terminal_selection_equal, R, (0, NULL, NULL, NULL), (t, NULL, NULL, NULL), 1)
    T(ghostty_terminal_selection_order, R, (0, NULL, NULL), (t, NULL, NULL), 1)
    T(ghostty_terminal_selection_ordered, R, (0, NULL, 0, NULL), (t, NULL, 0, NULL), 1)
    T(ghostty_terminal_set, R, (0, 0, NULL), (t, i, NULL), OPTIONS)
    T(ghostty_terminal_vt_write, V, (0, NULL, 0), (t, NULL, 0), 1)
    T(ghostty_terminal_vt_write_until, R, (0, NULL, 0, 0, NULL), (t, NULL, 0, 0, NULL), 1)
    T(ghostty_tracked_grid_ref_free, V, (0), (tracked), 1)
    T(ghostty_tracked_grid_ref_has_value, O, (0), (tracked), 1)
    T(ghostty_tracked_grid_ref_point, R, (0, 0, NULL), (tracked, 0, NULL), 1)
    T(ghostty_tracked_grid_ref_set, R, (0, 0, (GhosttyPoint){0}), (tracked, t, (GhosttyPoint){0}), 1)
    T(ghostty_tracked_grid_ref_snapshot, R, (0, NULL), (tracked, NULL), 1)
    T(ghostty_type_json, O, (), (), 1)
    T(ghostty_unicode_codepoint_width, O, (0), (0), 1)
    T(ghostty_unicode_grapheme_width, O, (NULL, 0, NULL), (NULL, 0, NULL), 1)
    T(ghostty_version, O, (), (), 1)
    return failed;
}
