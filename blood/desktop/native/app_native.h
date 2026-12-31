/* What the system tells a running desktop app, its menu bar on macOS, notifications and file dialogs, for
 * `app.blood`. All but phux_native_app_event_* belong to the thread that owns the windows. */
#ifndef PHUX_NATIVE_APP_H
#define PHUX_NATIVE_APP_H

#include <stdbool.h>
#include <stdint.h>

/* Results; `done` in app.blood reads them. */
#define NATIVE_OK              0
#define NATIVE_ERR_UNSUPPORTED (-2)
#define NATIVE_ERR_INVALID_ARG (-3)
#define NATIVE_ERR_FAILED      (-4)
#define NATIVE_ERR_NO_APP      (-5)

#define NATIVE_MAX_INPUT_BYTES ((uint64_t)1048576u)

/* Events kept while the app does not take them; the oldest go first. */
#define NATIVE_APP_EVENT_CAP 256

int32_t phux_native_app_start(void);

/* macOS. Set before AppKit creates a text input context. */
void phux_native_repeat_letters(int32_t repeat);

/* Linux: the connections to the display and the bus, and what has come from them. Becomes readable when there is something to poll for. -1 where the window's poll returns by itself. */
int32_t phux_native_app_wake_fd(void);

/* macOS. Ends the window's poll in so many nanoseconds. A second call takes the place of the first. */
void phux_native_wake_in(uint32_t ns);

/* macOS. `encoded` is what `encode_menus` writes. Changes nothing when it is malformed. */
int32_t phux_native_app_set_menus(const uint8_t *encoded, uint64_t len);

/* macOS. The menu of the app's picture in the Dock, and an icon on the right of the menu bar. `encoded` is
 * what `encode_menus` writes for one menu, whose title is the text beside the icon; none takes them away.
 * `hint` says what the icon is. What is picked there also brings the app to the front. */
int32_t phux_native_app_set_dock(const uint8_t *encoded, uint64_t len);
int32_t phux_native_app_set_icon(const uint8_t *encoded, uint64_t len, const uint8_t *hint, uint64_t hint_len);

/* macOS. Whether the app opens at login. `change` is 1 or 0 to have it so, and -1 to ask. The answer is an event. */
int32_t phux_native_login_item(int32_t change);

/* `encoded` is what `encode_notice` writes: id, title, body, reply label, then id and title of each
 * button. Every text ends in NUL. */
int32_t phux_native_notice_post(const uint8_t *encoded, uint64_t len);
int32_t phux_native_notice_withdraw(const uint8_t *id, uint64_t len);

/* `encoded` is what `encode_choice` writes: request, title and button, each ending in NUL. The answer is an event. */
int32_t phux_native_choose(const uint8_t *encoded, uint64_t len);

/* The oldest event: a kind byte, then texts that each end in NUL: 'm' menu, 'o' open, 's' service,
 * 'n' notice (id, button, reply), 'c' chosen (request, paths), 'f' failed (id or request, why),
 * 'p' dropped files and links, 't' dropped text (`ui`'s handle of the window, x, y in points, then what),
 * 'w' dropped files that are still to be written (window, x, y, then the request of the 'c' or 'f' that follows),
 * 'l' open at login ("on", "off", "ask" or "none", why a change failed), 'd' "dark" or "light",
 * and "still" or "moving".
 * `len` is 0 when there is none; `take` removes it when `cap` holds it and returns its length. */
uint64_t phux_native_app_event_len(void);
uint64_t phux_native_app_event_take(uint8_t *out, uint64_t cap);

/* Makes events of whether the system is dark and whether it wants less motion, now and at each change. After phux_native_app_start. */
int32_t phux_native_watch_look(void);

/* macOS. `window` is `ui`'s handle. `title.blood` says what they do. */
int32_t phux_native_is_seen(uint64_t window);
int32_t phux_native_title_room(uint64_t window, uint32_t center, uint32_t *wide, uint32_t *high);
int32_t phux_native_title_press(uint64_t window, uint32_t clicks);
/* macOS and Linux. */
int32_t phux_native_see_through(uint64_t window, uint32_t on);

/* Linux. A thing in a window as a screen reader gets it; the first is the window itself, with id 0. `role` is AT-SPI's
 * number, `states` has its bits. The texts are places in `text`, each with a NUL behind it: the window's title is
 * first, and 0 means none. */
enum {
    NATIVE_IS_ACTIVE = 1, NATIVE_IS_CHECKED = 4, NATIVE_IS_EDITABLE = 7, NATIVE_IS_ENABLED = 8, NATIVE_IS_EXPANDED = 10,
    NATIVE_IS_FOCUSED = 12, NATIVE_IS_SELECTED = 23, NATIVE_IS_SENSITIVE = 24, NATIVE_IS_MIXED = 32,
};
typedef struct NativeNode {
    uint64_t id, states;
    float x, y, w, h; /* in points, from the window's corner */
    float row; /* of a terminal: how high a line of its text is; else 0 */
    uint32_t role, parent; /* the parent's place, which is before this one */
    uint32_t name, about, text;
    uint32_t place, of; /* in a list, from 1; else 0 */
    uint32_t presses, pad;
} NativeNode;
/* Whether a screen reader runs. Only then does the other do something: it takes all that is in the window now, and
 * tells the reader what is new in it. */
int32_t phux_native_has_reader(void);
void phux_native_tell_reader(uint64_t window, const NativeNode *nodes, uint64_t count, const uint8_t *text, uint64_t len);

/* macOS. The window takes drops from now on. On Linux every window does. */
void phux_native_take_drops(uint64_t window);

/* Linux with X11. Makes a 'm' event of `command` at each press of `key`, whatever program is in front. `mods` are
 * `ui`'s. A key of 0 ends it, and so does another one. */
int32_t phux_native_hold_key(uint32_t key, uint32_t mods, const uint8_t *command, uint64_t len);

/* macOS. The files on the clipboard, each path ending in NUL. Fills `out` when `cap` holds all; returns their length. */
uint64_t phux_native_clipboard_files(uint8_t *out, uint64_t cap);

/* Writes the picture on the clipboard as a PNG to a new file for this user alone. `window` is `ui`'s handle. */
int32_t phux_native_clipboard_save(uint64_t window, const uint8_t *path, uint64_t path_len);

/* Linux. What was selected last in any program: its size without room for it, and then its bytes. */
uint64_t phux_native_selected_read(uint64_t window, uint8_t *out, uint64_t cap);
void phux_native_selected_write(uint64_t window, const uint8_t *text, uint64_t len);

/* macOS. `signs.blood` says what they do. `sides` is 1 for the left Option key and 2 for the right one. */
int32_t phux_native_give_links(const uint8_t *scheme, uint64_t scheme_len, const uint8_t *app, uint64_t app_len);
void phux_native_beep(void);

/* Linux: what is missing when no window could be opened. */
enum { NATIVE_LACKS_NOTHING = 0, NATIVE_LACKS_DISPLAY = 1, NATIVE_LACKS_FONTS = 2, NATIVE_LACKS_DRIVER = 3 };
int32_t phux_native_lacks(void);
void phux_native_dock_number(uint64_t n);
void phux_native_keep_secret(uint32_t on);
void phux_native_option_is_alt(uint32_t sides);
uint64_t phux_native_fixed_fonts(uint8_t *out, uint64_t cap);

/* From now on a fatal signal is written down and starts the program again in this process. `words` end in NUL each: the
 * name of this build, the file for the reports, the file that an end without a crash takes away, then the arguments, to
 * which `once` or `twice` is added.
 * `second`: it was started like that itself. */
int32_t phux_native_begin_again(const uint8_t *words, uint64_t len, uint32_t second);
/* The path of this program: its size without room for it, 0 when the system does not say, and then its bytes. */
uint64_t phux_native_program(uint8_t *out, uint64_t cap);
/* The person quit. What goes wrong from here on ends the app. */
void phux_native_quits(void);

/* macOS. Writes the pointer's x and y, then x, y, width and height of each screen and of its part without the menu bar
 * and the Dock, in points from the bottom left of the main screen, which comes first. Returns how many screens fit. */
uint64_t phux_native_screens(float *out, uint64_t cap);

/* macOS. An alert of the system that stays when this program is gone. */
void phux_native_tell(const uint8_t *title, uint64_t title_len, const uint8_t *text, uint64_t text_len);

#endif
