/* The buttons in the top left corner of a window that `ui` made, and what its title bar does. `ui` draws under
 * both. Belongs to the thread that owns the windows. */
#import "event_mac.h"

#import <AppKit/AppKit.h>
#import <objc/runtime.h>

/* The window that `ui` calls `window`: its view knows the number. */
NSWindow *native_window_of(uint64_t window) {
    SEL number = NSSelectorFromString(@"shellHandle");
    for (NSWindow *w in NSApp.windows) {
        for (NSView *v in w.contentView.subviews) {
            if ([v respondsToSelector:number] && [[v valueForKey:@"shellHandle"] unsignedLongLongValue] == window) return w;
        }
    }
    return nil;
}

/* Move the title strip with its hit targets. AppKit can lay it out again on
 * resize, so calculate the offset from the measured button, never accumulate it. */
static void align_buttons(NSWindow *w, NSButton *first, uint32_t center) {
    static char original;
    NSView *strip = first.superview.superview;
    if (!strip.superview || strip.superview != w.contentView.superview) return;
    NSRect button = [first convertRect:first.bounds toView:nil];
    NSPoint current = NSMakePoint(NSMidX(button), NSHeight(w.contentView.frame) - NSMidY(button));
    NSValue *saved = objc_getAssociatedObject(strip, &original);
    if (!center && !saved) return;
    if (!saved) objc_setAssociatedObject(strip, &original, [NSValue valueWithPoint:current], OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    NSPoint target = center ? NSMakePoint(center, center) : saved.pointValue;
    if (!center) objc_setAssociatedObject(strip, &original, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    if (NSEqualPoints(target, current)) return;
    NSPoint origin = strip.frame.origin;
    origin.x += target.x - current.x;
    origin.y += (strip.superview.isFlipped ? 1 : -1) * (target.y - current.y);
    [strip setFrameOrigin:origin];
}

int32_t phux_native_title_room(uint64_t window, uint32_t center, uint32_t *wide, uint32_t *high) {
    *wide = *high = 0;
    NSWindow *w = native_window_of(window);
    if (!w) return NATIVE_ERR_NO_APP;
    if (w.styleMask & NSWindowStyleMaskFullScreen) return NATIVE_OK;
    NSButton *first = [w standardWindowButton:NSWindowCloseButton], *last = [w standardWindowButton:NSWindowZoomButton];
    if (!first || !last || last.hiddenOrHasHiddenAncestor) return NATIVE_OK;
    align_buttons(w, first, center);
    NSRect a = [first convertRect:first.bounds toView:nil], b = [last convertRect:last.bounds toView:nil];
    /* As much room after them as before. */
    *wide = (uint32_t)ceil(NSMaxX(b) + (center ? 12 : NSMinX(a)));
    *high = (uint32_t)ceil(NSHeight(w.contentView.frame) - NSMaxY(w.contentLayoutRect));
    return NATIVE_OK;
}

/* `ui` lays one plain view, which lets nothing through, under the view that it draws in. */
int32_t phux_native_see_through(uint64_t window, uint32_t on) {
    NSWindow *w = native_window_of(window);
    if (!w) return NATIVE_ERR_NO_APP;
    NSView *solid = nil;
    for (NSView *v in w.contentView.subviews) if (v.class == NSView.class && v.layer.opaque) solid = v;
    if (!solid) return NATIVE_ERR_UNSUPPORTED;
    if (solid.hidden == (on != 0) && w.opaque == (on == 0)) return NATIVE_OK;
    solid.hidden = on != 0;
    w.opaque = on == 0;
    w.backgroundColor = on ? NSColor.clearColor : NSColor.windowBackgroundColor;
    [w invalidateShadow];
    return NATIVE_OK;
}

/* A window behind others, in the Dock or on another desktop is not seen. */
int32_t phux_native_is_seen(uint64_t window) {
    NSWindow *w = native_window_of(window);
    return !w || (w.occlusionState & NSWindowOcclusionStateVisible) != 0;
}

/* What System Settings says a double-click there does. */
static void act_twice(NSWindow *w) {
    NSString *what = [NSUserDefaults.standardUserDefaults stringForKey:@"AppleActionOnDoubleClick"];
    if ([what isEqualToString:@"None"]) return;
    if ([what isEqualToString:@"Minimize"]) [w performMiniaturize:nil];
    else [w performZoom:nil];
}

int32_t phux_native_title_press(uint64_t window, uint32_t clicks) {
    NSWindow *w = native_window_of(window);
    if (!w) return NATIVE_ERR_NO_APP;
    if (w.styleMask & NSWindowStyleMaskFullScreen) return NATIVE_OK;
    NSEvent *press = NSApp.currentEvent;
    if (clicks % 2 == 0) act_twice(w);
    else if (press.window == w && (NSEvent.pressedMouseButtons & 1)) [w performWindowDragWithEvent:press];
    return NATIVE_OK;
}

uint64_t phux_native_screens(float *out, uint64_t cap) {
    if (!out || cap < 2) return 0;
    uint64_t n = 0;
    @autoreleasepool {
        NSPoint pointer = NSEvent.mouseLocation;
        out[0] = (float)pointer.x;
        out[1] = (float)pointer.y;
        for (NSScreen *screen in NSScreen.screens) {
            if (cap - 2 < (n + 1) * 8) break;
            NSRect parts[2] = { screen.frame, screen.visibleFrame };
            for (int i = 0; i < 2; i++) {
                float *to = out + 2 + n * 8 + i * 4;
                to[0] = (float)NSMinX(parts[i]);
                to[1] = (float)NSMinY(parts[i]);
                to[2] = (float)NSWidth(parts[i]);
                to[3] = (float)NSHeight(parts[i]);
            }
            n++;
        }
    }
    return n;
}
