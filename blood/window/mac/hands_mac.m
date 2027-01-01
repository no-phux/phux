/* Keys, the pointer and the wheel, as a person's own (ARC only). See window_mac.h. */
#import "window_mac.h"

static CGEventRef made(CGEventRef (^make)(CGEventSourceRef)) {
    CGEventSourceRef from = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);
    if (from == NULL) return NULL;
    CGEventRef event = make(from);
    CFRelease(from);
    return event;
}

static int32_t sent(CGEventRef event, int32_t pid) {
    if (event == NULL) return 0;
    if (pid > 0) CGEventPostToPid(pid, event); else CGEventPost(kCGHIDEventTap, event);
    CFRelease(event);
    return 1;
}

/* A key goes down or comes up, with these held. `text` is what it types, and with none what their keyboard has there. With a
 * `pid` it goes straight to that program, so that nothing is typed into another one that came to the front meanwhile. */
int32_t phux_window_key(uint16_t code, int32_t is_down, uint64_t held, const uint8_t *text, uint64_t len, int32_t pid) {
    @autoreleasepool {
        CGEventRef event = made(^(CGEventSourceRef from) { return CGEventCreateKeyboardEvent(from, code, is_down != 0); });
        if (event == NULL) return 0;
        CGEventSetFlags(event, held);
        if (len > 0) {
            NSString *typed = window_text(text, len);
            unichar units[16];
            NSUInteger count = MIN(typed.length, 16);
            [typed getCharacters:units range:NSMakeRange(0, count)];
            CGEventKeyboardSetUnicodeString(event, count, units);
        }
        return sent(event, pid);
    }
}

/* `button` is 0 for the left one, 1 for the right one, 2 and up for others, and `does` is 0 to move, 1 to press, 2 to let go. */
int32_t phux_window_pointer(double x, double y, int32_t does, int32_t button, uint64_t held, int64_t clicks) {
    static const CGEventType OF[3][3] = {
        {kCGEventLeftMouseDragged, kCGEventLeftMouseDown, kCGEventLeftMouseUp},
        {kCGEventRightMouseDragged, kCGEventRightMouseDown, kCGEventRightMouseUp},
        {kCGEventOtherMouseDragged, kCGEventOtherMouseDown, kCGEventOtherMouseUp},
    };
    if (does < 0 || does > 2) return 0;
    CGEventType kind = button < 0 ? kCGEventMouseMoved : OF[MIN(button, 2)][does];
    CGMouseButton which = (CGMouseButton)MAX(0, MIN(button, 2));
    CGEventRef event = made(^(CGEventSourceRef from) { return CGEventCreateMouseEvent(from, kind, CGPointMake(x, y), which); });
    if (event == NULL) return 0;
    CGEventSetFlags(event, held);
    if (button > 2) CGEventSetIntegerValueField(event, kCGMouseEventButtonNumber, button);
    if (button >= 0) CGEventSetIntegerValueField(event, kCGMouseEventClickState, clicks);
    return sent(event, 0);
}

/* By so many points, down and to the right. */
int32_t phux_window_wheel(double dx, double dy) {
    int32_t across = (int32_t)MAX(-100000, MIN(100000, -round(dx))), down = (int32_t)MAX(-100000, MIN(100000, -round(dy)));
    return sent(made(^(CGEventSourceRef from) { return CGEventCreateScrollWheelEvent(from, kCGScrollEventUnitPixel, 2, down, across); }), 0);
}
