// Run the actual render-thread recognizer with a recording phone ABI.
#include <assert.h>
#include "../native/view.c"

static int probes, commits, blurs;
static bool accept;
static float preview;
static bool cancelled;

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

int main(void) {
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
