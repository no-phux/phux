/* The buttons in the top left corner of a window that `ui` made, and what its title bar does. `ui` draws under
 * both. Belongs to the thread that owns the windows. */
#import "event_mac.h"

#import <AppKit/AppKit.h>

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

int32_t phux_native_title_room(uint64_t window, uint32_t *wide, uint32_t *high) {
    *wide = *high = 0;
    NSWindow *w = native_window_of(window);
    if (!w) return NATIVE_ERR_NO_APP;
    if (w.styleMask & NSWindowStyleMaskFullScreen) return NATIVE_OK;
    NSButton *first = [w standardWindowButton:NSWindowCloseButton], *last = [w standardWindowButton:NSWindowZoomButton];
    if (!first || !last || last.hiddenOrHasHiddenAncestor) return NATIVE_OK;
    NSRect a = [first convertRect:first.bounds toView:nil], b = [last convertRect:last.bounds toView:nil];
    /* As much room after them as before. */
    *wide = (uint32_t)ceil(NSMaxX(b) + NSMinX(a));
    *high = (uint32_t)ceil(NSHeight(w.contentView.frame) - NSMaxY(w.contentLayoutRect));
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
