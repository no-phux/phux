#include <jni.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>
#include "android/AndroidApp.h"
#include "ui_host_abi.h"

// A phone has a single, already-open window. No desktop chrome.
uint64_t blood_ui_adopt(uint64_t host) { return host; }
uint64_t blood_ui_capabilities(void) { return UI_CAP_TRIS | UI_CAP_ICONS; }
uint64_t blood_ui_set_theme(uint64_t h, uint64_t light) { return 0; }
uint64_t blood_ui_set_min_size(uint64_t h, float w, float height) { return 0; }
uint64_t blood_ui_panel_origin(uint64_t h, float *xy, uint64_t len) { return 0; }
uint64_t blood_ui_set_ime_cursor(uint64_t h, const UiImeCursor *cursor, uint64_t count) { return 0; }
uint64_t blood_ui_set_glass(uint64_t h, const GlassKnobs *knobs, uint64_t len) { return 0; }

extern int32_t blood_android_register_view(uint64_t);
static JavaVM *jvm;
JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM *vm, void *reserved) {
    jvm = vm;
    return blood_android_register_view((uintptr_t)vm);
}

extern jobject blood_android_open_context(void);
extern void blood_android_set_wake_delay(uint64_t, int64_t);
extern uint64_t phux_native_open_at(bool, const uint8_t *, uint64_t, const uint8_t *, uint64_t);
extern void phux_native_close(uint64_t);
extern void phux_native_save(uint64_t);
extern void phux_native_back(uint64_t);
extern void phux_native_resize(uint64_t, float, float, float, bool);
extern void phux_native_hand(uint64_t, float, float, float, float, bool);
extern void phux_native_hold(uint64_t, float, float);
extern void phux_native_event(uint64_t, uint32_t, uint32_t, int32_t, int32_t, uint64_t);
extern uint32_t phux_native_turn(uint64_t);
extern uint32_t phux_native_writes(uint64_t);
extern bool phux_native_pane_at(uint64_t, float, float);
extern bool phux_native_field_at(uint64_t, float, float);
extern bool phux_native_swipe(uint64_t, float, float, float, bool);
extern bool phux_native_slide(uint64_t, float, bool);
extern uint64_t phux_native_order(uint64_t, uint8_t *, uint64_t);
extern uint64_t phux_native_rests(uint64_t);
extern uint64_t phux_native_watched(uint64_t, int32_t *, uint64_t);
extern void phux_native_answer(uint64_t, uint32_t, bool, const uint8_t *, uint64_t);
extern void phux_native_way(uint64_t, uint32_t, int32_t);
extern void phux_native_no_way(uint64_t, uint32_t, const uint8_t *, uint64_t);
extern void phux_native_text(uint64_t, const uint8_t *, uint64_t, bool, uint32_t, uint32_t);
extern void phux_native_paste(uint64_t, const uint8_t *, uint64_t);
extern void phux_native_look(uint64_t, bool, bool, float);

// BloodView owns one HandlerThread per View, from open through close.
static _Thread_local struct {
    JNIEnv *env;
    jobject owner;
    jmethodID order, watch, take, input, backed;
    bool pane, dark;
    float font_scale, density;
    struct {
        float x, y, dx, dy, direction;
        bool finger, swiping, held, field;
    } touch;
    uint32_t writes;
} view;

// Look.java writes it: whether the phone is dark, then how large its text is.
static bool look(const uint8_t *bytes, size_t len) {
    uint32_t dark;
    if (len != sizeof dark + sizeof view.font_scale)
        return false;
    memcpy(&dark, bytes, sizeof dark);
    memcpy(&view.font_scale, bytes + sizeof dark, sizeof view.font_scale);
    view.dark = dark;
    return true;
}

static JNIEnv *environment(void) {
    JNIEnv *env = NULL;
    (*jvm)->GetEnv(jvm, (void **)&env, JNI_VERSION_1_6);
    return env;
}

uint64_t blood_android_open(const uint8_t *snapshot, size_t len) {
    static const uint8_t icons[] = "fonts/JetBrainsMonoNLNerdFontMono-Regular.ttf";
    JNIEnv *env = environment();
    jobject ctx = blood_android_open_context();
    if (!env || !ctx)
        return 0;
    jclass cls = (*env)->GetObjectClass(env, ctx);
    view.env = env;
    view.order = (*env)->GetMethodID(env, cls, "order", "([B)V");
    view.watch = (*env)->GetMethodID(env, cls, "watch", "([I)V");
    view.take = (*env)->GetMethodID(env, cls, "take", "(I)I");
    view.input = (*env)->GetMethodID(env, cls, "input", "(I)V");
    view.backed = (*env)->GetMethodID(env, cls, "backed", "()V");
    uint8_t now[8];
    jbyteArray phone = (*env)->GetObjectField(env, ctx, (*env)->GetFieldID(env, cls, "look", "[B"));
    (*env)->GetByteArrayRegion(env, phone, 0, sizeof now, (jbyte *)now);
    look(now, sizeof now);
    jstring path =
        (*env)->GetObjectField(env, ctx, (*env)->GetFieldID(env, cls, "path", "Ljava/lang/String;"));
    const char *p = (*env)->GetStringUTFChars(env, path, NULL);
    if (!p)
        return 0;
    uint64_t h = phux_native_open_at(view.dark, icons, sizeof icons - 1, (const uint8_t *)p, strlen(p));
    (*env)->ReleaseStringUTFChars(env, path, p);
    if (h)
        view.owner = (*env)->NewGlobalRef(env, ctx);
    return h;
}
bool blood_android_close(uint64_t h) {
    (*view.env)->CallVoidMethod(view.env, view.owner, view.watch, NULL);
    (*view.env)->DeleteGlobalRef(view.env, view.owner);
    memset(&view, 0, sizeof view);
    phux_native_close(h);
    return true;
}
uint64_t blood_android_snapshot(uint64_t h, uint8_t *out, size_t cap) {
    phux_native_save(h);
    return 0;
}

static void send_order(const uint8_t *data, size_t n) {
    JNIEnv *env = view.env;
    jbyteArray bytes = (*env)->NewByteArray(env, n);
    if (!bytes)
        return;
    (*env)->SetByteArrayRegion(env, bytes, 0, n, (const jbyte *)data);
    (*env)->CallVoidMethod(env, view.owner, view.order, bytes);
    (*env)->DeleteLocalRef(env, bytes);
}

static void orders(uint64_t h) {
    JNIEnv *env = view.env;
    uint8_t small[1024];
    while (!(*env)->ExceptionCheck(env)) {
        uint64_t n = phux_native_order(h, small, sizeof small);
        if (!n || n > INT32_MAX)
            return;
        uint8_t *data = small;
        if (n > sizeof small) {
            data = malloc(n);
            if (!data)
                return;
            phux_native_order(h, data, n);
        }
        send_order(data, n);
        if (data != small)
            free(data);
    }
}

static void edges(uint64_t h, const uint8_t *bytes, size_t len) {
    if (len != 64)
        return;
    // EV_EDGES: status, navigation, cutout and IME, each LTRB in 1/16 dp.
    uint32_t in[16], safe[4] = {};
    memcpy(in, bytes, sizeof in);
    for (int i = 0; i < 16; i++)
        if (in[i] > safe[i % 4])
            safe[i % 4] = in[i];
    phux_native_hand(h, safe[1] / 16.f, safe[0] / 16.f, safe[3] / 16.f, safe[2] / 16.f, in[15] > in[7]);
}

static void connected(uint64_t h, uint32_t line) {
    int fd = (*view.env)->CallIntMethod(view.env, view.owner, view.take, line);
    static const uint8_t lost[] = "Could not connect to this computer";
    if (fd >= 0)
        phux_native_way(h, line, fd);
    else
        phux_native_no_way(h, line, lost, sizeof lost - 1);
}

// The finger has rested. As on the iPhone it selects, unless it carries something: then, and once it
// scrolls or is gone, `pane` is false. What it does next goes to Blood as moves, and is no tap.
static void hold(uint64_t h) {
    static const uint8_t felt[] = "{\"what\":\"hold\"}";
    if (!view.pane)
        return;
    view.pane = false;
    view.touch.held = true;
    phux_native_hold(h, view.touch.x, view.touch.y);
    send_order(felt, sizeof felt - 1);
}

// Workspace.java sends these through BloodView.postEvent, in order with touch.
enum { SAVE = 1, ANSWER, CONNECTED, COMMIT, PREEDIT, KEY, BACK, PASTE, LOOK, HOLD };
static void external(uint64_t h, int code, const uint8_t *bytes, size_t len, uint64_t now, bool reduced) {
    uint32_t n = 0;
    if (len >= 4)
        memcpy(&n, bytes, 4);
    switch (code) {
    case SAVE:
        phux_native_save(h);
        break;
    case ANSWER:
        if (len >= 4)
            phux_native_answer(h, n, len > 4, bytes + 4, len - 4);
        break;
    case CONNECTED:
        connected(h, n);
        break;
    case COMMIT:
        phux_native_text(h, bytes, len, true, 0, 0);
        break;
    case PREEDIT:
        phux_native_text(h, bytes, len, false, len, len);
        break;
    case KEY:
        phux_native_event(h, BLOOD_ANDROID_EV_KEY, n >> 16, n & 0xffff, 0, now);
        phux_native_event(h, BLOOD_ANDROID_EV_KEY_UP, n >> 16, n & 0xffff, 0, now);
        break;
    case BACK:
        phux_native_back(h);
        (*view.env)->CallVoidMethod(view.env, view.owner, view.backed);
        break;
    case PASTE:
        phux_native_paste(h, bytes, len);
        break;
    case LOOK:
        if (look(bytes, len))
            phux_native_look(h, view.dark, reduced, view.font_scale);
        break;
    case HOLD:
        hold(h);
        break;
    }
}

static void watch(uint64_t h) {
    JNIEnv *env = view.env;
    int32_t small[8], *fds = small;
    uint64_t count = phux_native_watched(h, small, 8);
    if (count > 8) {
        fds = calloc(count, sizeof *fds);
        if (!fds)
            return;
        phux_native_watched(h, fds, count);
    }
    jintArray list = (*env)->NewIntArray(env, count);
    if (list) {
        (*env)->SetIntArrayRegion(env, list, 0, count, fds);
        (*env)->CallVoidMethod(env, view.owner, view.watch, list);
        (*env)->DeleteLocalRef(env, list);
    }
    if (fds != small)
        free(fds);
}

static uint32_t turn(uint64_t h) {
    uint32_t flags = phux_native_turn(h);
    orders(h);
    watch(h);
    blood_android_set_wake_delay(h, (int64_t)phux_native_rests(h));
    return flags;
}

static uint32_t down(uint64_t h, uint32_t mods, int32_t a, int32_t b, uint64_t now) {
    // BloodView marks non-finger tools in bit 23.
    view.touch = (typeof(view.touch)){.x = a / 16.f, .y = b / 16.f, .finger = !(mods & (1u << 23))};
    view.pane = phux_native_pane_at(h, view.touch.x, view.touch.y);
    view.touch.field = phux_native_field_at(h, view.touch.x, view.touch.y);
    phux_native_event(h, BLOOD_ANDROID_EV_MOVE, 0, a, b, now);
    phux_native_event(h, BLOOD_ANDROID_EV_DOWN, mods, a, b, now);
    // Let title and selection drags keep the pointer, including vertical moves.
    uint32_t flags = turn(h);
    if (flags & BLOOD_ANDROID_REQ_DRAGGING) {
        view.pane = false;
        flags |= BLOOD_ANDROID_REQ_CAPTURE;
    }
    return flags | BLOOD_ANDROID_REQ_WANTS_FRAME;
}

static void begin_scroll(uint64_t h, int32_t a, int32_t b, uint64_t now) {
    view.touch.direction = a < 0 ? -1 : 1;
    view.touch.swiping = fabsf((float)a) > fabsf((float)b) * 1.5f &&
        phux_native_swipe(h, view.touch.x, view.touch.y, a / 16.f, false);
    phux_native_event(h, BLOOD_ANDROID_EV_BLUR, 0, 0, 0, now);
    if (!view.touch.swiping)
        phux_native_event(h, BLOOD_ANDROID_EV_MOVE, 0, view.touch.x * 16, view.touch.y * 16, now);
}

static bool finish_swipe(uint64_t h, const uint8_t *bytes, size_t len) {
    float travel = view.touch.direction * view.touch.dx;
    if (travel < 26 || travel <= fabsf(view.touch.dy) * 1.25f)
        return false;
    // BloodView sends viewport velocity in px/s, opposite the finger.
    float vx = 0;
    if (len == 8 && view.density > 0) {
        memcpy(&vx, bytes, sizeof vx);
        vx = -vx * view.touch.direction / view.density;
    }
    return vx > -240 && travel + fmaxf(0, vx) * .06f >= 56 &&
        phux_native_swipe(h, view.touch.x, view.touch.y, view.touch.dx, true);
}

// A finger can leave its place before BloodView hears, with the next tick, that it is held.
static void drag(uint64_t h, uint32_t phase, int32_t a, int32_t b, uint64_t now) {
    view.touch.x += a / 16.f;
    view.touch.y += b / 16.f;
    uint32_t kind = phase == UI_WHEEL_PHASE_ENDED ? BLOOD_ANDROID_EV_UP
        : phase == UI_WHEEL_PHASE_CANCELLED       ? BLOOD_ANDROID_EV_BLUR
                                                  : BLOOD_ANDROID_EV_MOVE;
    phux_native_event(h, kind, 0, view.touch.x * 16, view.touch.y * 16, now);
    view.touch.held = kind == BLOOD_ANDROID_EV_MOVE;
}

// BloodView has already removed touch slop. Only the first finger scroll
// can claim navigation; wheel events and momentum have no finger phase.
static bool swipe(uint64_t h, uint32_t mods, int32_t a, int32_t b, uint64_t now,
                  const uint8_t *bytes, size_t len) {
    view.pane = view.touch.field = false;
    uint32_t phase = (mods & UI_WHEEL_PHASE_MASK) >> UI_WHEEL_PHASE_SHIFT;
    if (view.touch.held && phase) {
        drag(h, phase, a, b, now);
        return true;
    }
    if (!view.touch.finger || !phase)
        return false;
    if (phase == UI_WHEEL_PHASE_BEGAN)
        begin_scroll(h, a, b, now);
    if (!view.touch.swiping)
        return false;
    view.touch.dx += a / 16.f;
    view.touch.dy += b / 16.f;
    if (phase == UI_WHEEL_PHASE_ENDED || phase == UI_WHEEL_PHASE_CANCELLED) {
        if (phase == UI_WHEEL_PHASE_CANCELLED || !finish_swipe(h, bytes, len))
            phux_native_slide(h, view.touch.dx, true);
        view.touch.swiping = false;
    } else {
        phux_native_slide(h, view.touch.dx, false);
    }
    return true;
}

static void keyboard(uint64_t h, uint32_t kind) {
    if (kind == BLOOD_ANDROID_EV_BLUR || kind == BLOOD_ANDROID_EV_RESIZE) {
        if (view.touch.swiping) {
            phux_native_slide(h, view.touch.dx, true);
            view.touch.swiping = false;
        }
        view.pane = false;
        view.touch.finger = false;
        view.touch.held = view.touch.field = false;
    }
    uint32_t writes = phux_native_writes(h);
    // Back puts the keyboard away and leaves the letters where they go, so a tap on that brings it again.
    bool tap = kind == BLOOD_ANDROID_EV_UP && ((view.pane && writes == 1) || (view.touch.field && writes == 2));
    if (tap || (writes != view.writes && writes != 1))
        (*view.env)->CallVoidMethod(view.env, view.owner, view.input, writes);
    view.writes = writes;
    if (kind == BLOOD_ANDROID_EV_UP)
        view.pane = view.touch.held = view.touch.field = false;
}

uint32_t blood_android_event(uint64_t h, uint32_t kind, uint32_t mods, int32_t a, int32_t b, uint64_t now,
                             bool reduced, const uint8_t *bytes, size_t len) {
    if (kind == 257)
        edges(h, bytes, len);
    if (kind == 265)
        external(h, a, bytes, len, now, reduced);
    if (kind == BLOOD_ANDROID_EV_DOWN)
        return down(h, mods, a, b, now);
    if (kind == BLOOD_ANDROID_EV_SCROLL && swipe(h, mods, a, b, now, bytes, len))
        return BLOOD_ANDROID_REQ_STOP_FLING | BLOOD_ANDROID_REQ_WANTS_FRAME;
    if (kind == BLOOD_ANDROID_EV_RESIZE) {
        DisplayMetrics dm = {.scale = 1};
        blood_ui_window_display(h, &dm, 1);
        view.density = dm.scale;
        phux_native_look(h, view.dark, reduced, view.font_scale);
        phux_native_resize(h, a / 16.f, b / 16.f, dm.scale, true);
    } else if (kind <= BLOOD_ANDROID_EV_KEY_UP) {
        phux_native_event(h, kind, mods, a, b, now);
    }
    uint32_t flags = kind == BLOOD_ANDROID_EV_TICK ? turn(h) : BLOOD_ANDROID_REQ_WANTS_FRAME;
    keyboard(h, kind);
    return view.touch.held ? flags | BLOOD_ANDROID_REQ_CAPTURE : flags;
}
