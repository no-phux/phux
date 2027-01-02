// Run the actual render-thread recognizer with a recording phone ABI.
#include <assert.h>
#include <stdarg.h>
#include "../native/view.c"

static int probes, commits, blurs;
static bool accept;
static float preview;
static bool cancelled;
static int holds, ups, moves, keyboards, orders_sent;
static float held_x, held_y, last_x, last_y;
static uint32_t asks, letters = 1, keyboard_for;

void phux_native_hold(uint64_t h, float x, float y) {
    holds++;
    held_x = x;
    held_y = y;
}
bool phux_native_pane_at(uint64_t h, float x, float y) { return y < 600; }
bool phux_native_field_at(uint64_t h, float x, float y) { return y >= 800; }
uint32_t phux_native_turn(uint64_t h) { return asks; }
uint32_t phux_native_writes(uint64_t h) { return letters; }
uint64_t phux_native_order(uint64_t h, uint8_t *out, uint64_t cap) { return 0; }
uint64_t phux_native_watched(uint64_t h, int32_t *out, uint64_t cap) { return 0; }
uint64_t phux_native_rests(uint64_t h) { return 0; }
void blood_android_set_wake_delay(uint64_t h, int64_t ns) {}

// Nothing else of the phone is reached from here.
void phux_native_save(uint64_t h) { abort(); }
void phux_native_back(uint64_t h) { abort(); }
void phux_native_resize(uint64_t h, float w, float high, float scale, bool on) { abort(); }
void phux_native_hand(uint64_t h, float t, float l, float b, float r, bool keys) { abort(); }
void phux_native_answer(uint64_t h, uint32_t n, bool there, const uint8_t *b, uint64_t len) { abort(); }
void phux_native_way(uint64_t h, uint32_t n, int32_t fd) { abort(); }
void phux_native_no_way(uint64_t h, uint32_t n, const uint8_t *b, uint64_t len) { abort(); }
void phux_native_text(uint64_t h, const uint8_t *b, uint64_t len, bool done, uint32_t from, uint32_t to) { abort(); }
void phux_native_paste(uint64_t h, const uint8_t *b, uint64_t len) { abort(); }
void phux_native_look(uint64_t h, bool dark, bool still, float text) { abort(); }
uint64_t blood_ui_window_display(uint64_t h, DisplayMetrics *out, uint64_t len) { abort(); }

bool phux_native_slide(uint64_t h, float dx, bool cancel) {
    preview = dx;
    cancelled = cancel;
    return true;
}

bool phux_native_swipe(uint64_t h, float x, float y, float dx, bool commit) {
    assert(x == 30 && y == 240);
    if (commit)
        commits++;
    else
        probes++;
    return accept;
}

void phux_native_event(uint64_t h, uint32_t kind, uint32_t mods, int32_t a, int32_t b, uint64_t now) {
    if (kind == BLOOD_ANDROID_EV_BLUR)
        blurs++;
    ups += kind == BLOOD_ANDROID_EV_UP;
    moves += kind == BLOOD_ANDROID_EV_MOVE;
    last_x = a / 16.f;
    last_y = b / 16.f;
}

static bool scroll(uint32_t phase, int x, int y, float speed) {
    float velocity[] = {speed, 0};
    return swipe(1, phase << UI_WHEEL_PHASE_SHIFT, x * 16, y * 16, 0, (uint8_t *)velocity, sizeof velocity);
}

static void start(void) {
    view.touch = (typeof(view.touch)){.x = 30, .y = 240, .finger = true};
    view.density = 3;
    accept = true;
    probes = commits = blurs = 0;
    preview = 0;
    cancelled = false;
}

// The little of Java that a turn and a hold call.
static jmethodID input_method = (jmethodID)1, order_method = (jmethodID)2;
static void call(JNIEnv *env, jobject to, jmethodID what, ...) {
    keyboards += what == input_method;
    orders_sent += what == order_method;
    va_list given;
    va_start(given, what);
    if (what == input_method)
        keyboard_for = va_arg(given, uint32_t);
    va_end(given);
}
static jbyteArray bytes_of(JNIEnv *env, jsize n) { return (jbyteArray)1; }
static jintArray ints_of(JNIEnv *env, jsize n) { return (jintArray)1; }
static void fill_bytes(JNIEnv *env, jbyteArray to, jsize from, jsize n, const jbyte *b) {
    assert(n == 15 && !memcmp(b, "{\"what\":\"hold\"}", n));
}
static void fill_ints(JNIEnv *env, jintArray to, jsize from, jsize n, const jint *b) {}
static void forget(JNIEnv *env, jobject it) {}
static jboolean failed(JNIEnv *env) { return false; }

static uint32_t send(uint32_t kind, int x, int y) {
    return blood_android_event(1, kind, 0, x * 16, y * 16, 0, false, NULL, 0);
}
static uint32_t rests(void) {
    blood_android_event(1, 265, 0, HOLD, 0, 0, false, NULL, 0);
    return send(BLOOD_ANDROID_EV_TICK, 0, 0) & BLOOD_ANDROID_REQ_CAPTURE;
}
static uint32_t scrolls(uint32_t phase, int x, int y) {
    return blood_android_event(1, BLOOD_ANDROID_EV_SCROLL, phase << UI_WHEEL_PHASE_SHIFT, x * 16, y * 16, 0, false, NULL, 0);
}
static void press(int x, int y) {
    holds = ups = moves = blurs = keyboards = orders_sent = 0;
    send(BLOOD_ANDROID_EV_DOWN, x, y);
    moves = 0;
}

static void finger_rests(void) {
    typeof(*(JNIEnv)0) java = {.CallVoidMethod = call, .NewByteArray = bytes_of, .NewIntArray = ints_of,
        .SetByteArrayRegion = fill_bytes, .SetIntArrayRegion = fill_ints, .DeleteLocalRef = forget, .ExceptionCheck = failed};
    JNIEnv env = &java;
    memset(&view, 0, sizeof view);
    view.env = &env;
    view.input = input_method;
    view.order = order_method;
    view.writes = 1;

    // A tap opens the keyboard and selects nothing, and what comes after it is late.
    press(30, 240);
    send(BLOOD_ANDROID_EV_UP, 30, 240);
    assert(keyboards == 1 && !rests() && !holds);

    // A finger that rests selects where it came down. It keeps its moves, and opens no keyboard.
    press(30, 240);
    assert(rests() && holds == 1 && held_x == 30 && held_y == 240 && orders_sent == 1);
    send(BLOOD_ANDROID_EV_MOVE, 90, 300);
    assert(rests() && holds == 1);
    send(BLOOD_ANDROID_EV_UP, 90, 300);
    assert(ups == 1 && !keyboards && !rests());

    // It left before BloodView heard that it is held: no scroll and no fling.
    press(30, 240);
    blood_android_event(1, 265, 0, HOLD, 0, 0, false, NULL, 0);
    assert(scrolls(UI_WHEEL_PHASE_BEGAN, 60, 1) & BLOOD_ANDROID_REQ_STOP_FLING);
    assert(moves == 1 && last_x == 90 && last_y == 241 && !blurs);
    assert(scrolls(UI_WHEEL_PHASE_ENDED, 0, 0) & BLOOD_ANDROID_REQ_STOP_FLING);
    assert(ups == 1 && last_x == 90 && !keyboards && !rests());

    // Android takes the finger away, as for a second one.
    press(30, 240);
    assert(rests());
    send(BLOOD_ANDROID_EV_BLUR, 0, 0);
    assert(!rests() && holds == 1);

    // Nothing for a finger that scrolls, that pulls an end, or that is on a row, a key or the dock.
    press(30, 240);
    scrolls(UI_WHEEL_PHASE_BEGAN, 0, 20);
    assert(!rests() && !holds);
    asks = BLOOD_ANDROID_REQ_DRAGGING;
    press(30, 240);
    asks = 0;
    assert(!rests() && !holds);
    press(30, 700);
    assert(!rests() && !holds && !orders_sent);
    send(BLOOD_ANDROID_EV_UP, 30, 700);
    assert(ups == 1 && !keyboards);

    // Back put the keyboard away, and Android tells nobody: the field still takes the letters. A tap on the field
    // brings the keyboard back. One beside it does not, and neither does a finger that scrolls from the field.
    letters = view.writes = 2;
    press(30, 900);
    send(BLOOD_ANDROID_EV_UP, 30, 900);
    assert(keyboards == 1 && keyboard_for == 2);
    press(30, 700);
    send(BLOOD_ANDROID_EV_UP, 30, 700);
    assert(!keyboards);
    press(30, 900);
    scrolls(UI_WHEEL_PHASE_BEGAN, 0, 20);
    send(BLOOD_ANDROID_EV_UP, 30, 920);
    assert(!keyboards);
    // A tap on the field closes what it is in, and a pane has the letters again: that brings none.
    press(30, 900);
    letters = 1;
    send(BLOOD_ANDROID_EV_UP, 30, 900);
    assert(!keyboards);
}

int main(void) {
    finger_rests();
    memset(&view, 0, sizeof view);
    const int begin = UI_WHEEL_PHASE_BEGAN, move = UI_WHEEL_PHASE_CHANGED, end = UI_WHEEL_PHASE_ENDED;
    start();
    assert(scroll(begin, 5, 0, 0));
    assert(scroll(move, 52, 1, 0));
    assert(preview == 57 && !commits);
    assert(scroll(end, 0, 0, 0));
    assert(probes == 1);
    assert(commits == 1);
    assert(blurs == 1);

    // Cancellation, reversal, and lifting while moving back.
    start();
    assert(scroll(begin, -60, 0, 0));
    assert(scroll(UI_WHEEL_PHASE_CANCELLED, 0, 0, 0));
    assert(cancelled);
    assert(!scroll(end, 0, 0, 0));
    assert(!commits);
    start();
    assert(scroll(begin, 70, 0, 0));
    assert(scroll(move, -140, 0, 0));
    assert(scroll(end, 0, 0, 0));
    assert(cancelled);
    assert(!commits);
    start();
    assert(scroll(begin, -70, 0, 0));
    assert(scroll(end, 0, 0, -800));
    assert(!commits);

    // A flick still needs minimum travel.
    start();
    assert(scroll(begin, -24, 0, 0));
    assert(scroll(end, 0, 0, 3000));
    assert(!commits);
    start();
    assert(scroll(begin, -32, 0, 0));
    assert(scroll(end, 0, 0, 1500));
    assert(commits == 1);

    // Vertical scroll, declined probes, wheel, momentum and non-finger tools.
    start();
    assert(!scroll(begin, 1, 4, 0));
    assert(!scroll(move, 90, 0, 0));
    assert(!scroll(end, 0, 0, 0));
    assert(!probes);
    start();
    accept = false;
    assert(!scroll(begin, 100, 0, 0));
    assert(!scroll(end, 0, 0, 0));
    assert(probes == 1);
    assert(!commits);
    start();
    assert(!scroll(0, 90, 0, 0));
    assert(!scroll(begin << 3, 80, 0, 0));
    assert(!probes);
    view.touch.finger = false;
    assert(!scroll(begin, 90, 0, 0));
    assert(!probes);

    // What Look.java writes for a dark phone with text at 1.5.
    const uint8_t phone[] = {1, 0, 0, 0, 0, 0, 0xc0, 0x3f};
    assert(look(phone, sizeof phone) && view.dark && view.font_scale == 1.5f);
    assert(!look(phone, 4) && view.dark);
}
