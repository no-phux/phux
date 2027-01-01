/* What is in the windows of a program, by role and name: macOS's accessibility (ARC only). See window_mac.h. */
#import "window_mac.h"

/* More than anybody reads, and no program nests deeper on purpose. */
enum { MOST = 20000, DEEPEST = 60 };

static id asked(AXUIElementRef of, NSString *name) {
    CFTypeRef value = NULL;
    if (mac.AXUIElementCopyAttributeValue(of, (__bridge CFStringRef)name, &value) != kAXErrorSuccess) return nil;
    return CFBridgingRelease(value);
}

static AXUIElementRef element_in(id value) { return value != nil && mac.CFGetTypeID((__bridge CFTypeRef)value) == mac.AXUIElementGetTypeID() ? (__bridge AXUIElementRef)value : NULL; }

static NSArray *list(AXUIElementRef of, NSString *name) {
    id all = asked(of, name);
    return [all isKindOfClass:NSArray.class] ? all : nil;
}

static NSString *text(AXUIElementRef of, NSString *name) {
    id value = asked(of, name);
    if ([value isKindOfClass:NSString.class]) return value;
    if (value != nil && mac.CFGetTypeID((__bridge CFTypeRef)value) == mac.CFBooleanGetTypeID()) return [value boolValue] ? T("true") : T("false");
    return [value isKindOfClass:NSNumber.class] ? [value stringValue] : nil;
}

static BOOL is_sheet(AXUIElementRef one) { return [text(one, T("AXRole")) isEqualToString:T("AXSheet")]; }

static BOOL frame(AXUIElementRef of, CGRect *at) {
    id place = asked(of, T("AXPosition")), size = asked(of, T("AXSize"));
    if (place == nil || size == nil || mac.CFGetTypeID((__bridge CFTypeRef)place) != mac.AXValueGetTypeID() || mac.CFGetTypeID((__bridge CFTypeRef)size) != mac.AXValueGetTypeID()) return NO;
    return mac.AXValueGetValue((__bridge AXValueRef)place, kAXValueTypeCGPoint, &at->origin) && mac.AXValueGetValue((__bridge AXValueRef)size, kAXValueTypeCGSize, &at->size);
}

static BOOL is_at(AXUIElementRef one, const WindowAt *w) {
    CGRect at;
    return frame(one, &at) && fabs(at.origin.x - w->x) < 1 && fabs(at.origin.y - w->y) < 1 && fabs(at.size.width - w->width) < 1 && fabs(at.size.height - w->height) < 1;
}

static id program(int32_t pid) { return CFBridgingRelease(mac.AXUIElementCreateApplication(pid)); }

static id only(NSArray *all, BOOL (^is)(id)) {
    NSMutableArray *found = [NSMutableArray array];
    for (id one in all) if (is(one)) [found addObject:one];
    return found;
}

/* The accessible one of that window. macOS says of neither which the other is, so it is the one with that title, and of several
 * or none the one with that frame, which is another for a moment while a window opens. Another one is never taken for it. */
static id element(const WindowAt *w, NSString *title, NSString **why) {
    NSArray *all = list((__bridge AXUIElementRef)program(w->pid), T("AXWindows"));
    *why = T("the program does not say what windows it has");
    if (all == nil) return nil;
    NSArray *found = title.length == 0 ? [NSArray array] : only(all, ^BOOL(id one) { return [text((__bridge AXUIElementRef)one, T("AXTitle")) isEqualToString:title]; });
    if (found.count != 1) found = only(found.count == 0 ? all : found, ^BOOL(id one) { return is_at((__bridge AXUIElementRef)one, w); });
    *why = found.count == 0 ? T("the program does not say what is in that window") : T("another window has the same place and title");
    return found.count == 1 ? found[0] : nil;
}

/* Whether that program takes what is typed on this Mac: 1, 0, or -1 if it does not say. */
int32_t phux_window_is_active(int32_t pid) {
    @autoreleasepool {
        id is = asked((__bridge AXUIElementRef)program(pid), T("AXFrontmost"));
        return is == nil ? -1 : [is boolValue] ? 1 : 0;
    }
}

/* Brings it to the front by way of what it says to those who cannot see. */
int32_t phux_window_leads(int32_t pid) {
    @autoreleasepool {
        /* Not as a literal: Apple's compiler makes that a constant of CoreFoundation, which phux does not link. */
        NSNumber *yes = [NSNumber numberWithBool:1];
        return mac.AXUIElementSetAttributeValue((__bridge AXUIElementRef)program(pid), (__bridge CFStringRef)T("AXFrontmost"), (__bridge CFTypeRef)yes) == kAXErrorSuccess;
    }
}

/* Lays it over all other windows of its program. */
int64_t phux_window_raise(const uint8_t *title, uint64_t len, int32_t pid, double x, double y, double width, double height) {
    @autoreleasepool {
        WindowAt w = {pid, x, y, width, height};
        NSString *why = nil;
        id one = element(&w, window_text(title, len), &why);
        if (one == nil) return window_says_no(why);
        return mac.AXUIElementPerformAction((__bridge AXUIElementRef)one, (__bridge CFStringRef)T("AXRaise")) == kAXErrorSuccess ? 1 : window_says_no(T("the window does not come to the front"));
    }
}

/* Whether what is typed into that program goes to that window, or to a dialog on it. */
int64_t phux_window_takes_keys(const uint8_t *title, uint64_t len, int32_t pid, double x, double y, double width, double height) {
    @autoreleasepool {
        WindowAt w = {pid, x, y, width, height};
        id takes = asked((__bridge AXUIElementRef)program(pid), T("AXFocusedWindow"));
        if (element_in(takes) == NULL) return 0;
        NSString *why = nil;
        id one = element(&w, window_text(title, len), &why);
        if (one == nil) return window_says_no(why);
        id up = asked(element_in(takes), T("AXParent"));
        return mac.CFEqual((__bridge CFTypeRef)takes, (__bridge CFTypeRef)one) || (up != nil && mac.CFEqual((__bridge CFTypeRef)up, (__bridge CFTypeRef)one));
    }
}

/* Whether a dialog that hangs on a window of that program takes what is typed. */
int32_t phux_window_is_asking(int32_t pid) {
    @autoreleasepool {
        // Held here, or it is gone before it is asked what it is.
        id takes = asked((__bridge AXUIElementRef)program(pid), T("AXFocusedWindow"));
        return element_in(takes) != NULL && is_sheet(element_in(takes));
    }
}

/* Whether what is at that place is a dialog that hangs on that window. */
int32_t phux_window_hangs(const uint8_t *title, uint64_t len, int32_t pid, double x, double y, double width, double height, double at_x, double at_y, double at_width, double at_height) {
    @autoreleasepool {
        WindowAt w = {pid, x, y, width, height}, its = {pid, at_x, at_y, at_width, at_height};
        NSString *why = nil;
        id one = element(&w, window_text(title, len), &why);
        if (one == nil) return 0;
        for (id child in list((__bridge AXUIElementRef)one, T("AXChildren"))) {
            if (element_in(child) != NULL && is_sheet(element_in(child)) && is_at(element_in(child), &its)) return 1;
        }
        return 0;
    }
}

/* Holds on to a window, to hear that it was closed. Some programs keep a window that was, and macOS lists it as it does one that
 * is minimized or on another space; but what was held of it is no longer valid. 0 when the program does not say it. */
int64_t phux_window_holds(const uint8_t *title, uint64_t len, int32_t pid, double x, double y, double width, double height) {
    @autoreleasepool {
        WindowAt w = {pid, x, y, width, height};
        NSString *why = nil;
        id one = element(&w, window_text(title, len), &why);
        return one == nil ? 0 : (int64_t)(intptr_t)CFBridgingRetain(one);
    }
}

int32_t phux_window_is_closed(int64_t held) {
    if (held == 0) return 0;
    CFTypeRef role = NULL;
    int32_t how = mac.AXUIElementCopyAttributeValue((AXUIElementRef)(void *)(intptr_t)held, (__bridge CFStringRef)T("AXRole"), &role);
    if (role != NULL) mac.CFRelease(role);
    return how == kAXErrorInvalidUIElement;
}

/* All of a program, or with a title and a place only that window of it. */
static id root_of(BOOL is_window, const WindowAt *w, NSString *title, NSString **why) { return is_window ? element(w, title, why) : program(w->pid); }

typedef struct { double x, y, scale; int left; } Reading;

static NSDictionary *node(AXUIElementRef at, NSString *way, int deep, Reading *r) {
    if (r->left <= 0) return nil;
    r->left -= 1;
    NSString *role = text(at, T("AXRole"));
    if (role == nil) return nil;
    NSMutableDictionary *out = [@{T("id"): way, T("role"): role} mutableCopy];
    NSDictionary *names = @{T("title"): T("AXTitle"), T("description"): T("AXDescription"), T("value"): T("AXValue")};
    for (NSString *name in names) {
        NSString *said = text(at, names[name]);
        if (said.length > 0) out[name] = said;
    }
    CGRect f;
    if (frame(at, &f) && isfinite(f.origin.x + f.origin.y + f.size.width + f.size.height)) {
        out[T("frame")] = @[@(round((f.origin.x - r->x) * r->scale)), @(round((f.origin.y - r->y) * r->scale)), @(round(f.size.width * r->scale)), @(round(f.size.height * r->scale))];
    }
    if (deep == 0) return out;
    NSMutableArray *below = [NSMutableArray array];
    NSUInteger i = 0;
    for (id child in list(at, T("AXChildren"))) {
        NSDictionary *one = element_in(child) == NULL ? nil : node(element_in(child), [NSString stringWithFormat:T("%@.%lu"), way, (unsigned long)i], deep - 1, r);
        if (one != nil) [below addObject:one];
        i += 1;
    }
    if (below.count > 0) out[T("children")] = below;
    return out;
}

/* Frames are in pixels of the picture of the window that is at `left` and `top`, with `scale` pixels to a point. */
int64_t phux_window_tree(const uint8_t *title, uint64_t len, int32_t is_window, int32_t pid, double x, double y, double width, double height, double left, double top, double scale) {
    @autoreleasepool {
        WindowAt w = {pid, x, y, width, height};
        NSString *why = nil;
        id root = root_of(is_window != 0, &w, window_text(title, len), &why);
        if (root == nil) return window_says_no(why);
        Reading r = {left, top, scale, MOST};
        NSDictionary *tree = node((__bridge AXUIElementRef)root, T("0"), DEEPEST, &r);
        return tree == nil ? window_says_no(T("the program does not say what it shows")) : window_keeps_json(tree);
    }
}

/* Presses what has this id: 1, or 0 and where on the desktop its middle is. An id is the way there from the root: which child,
 * and of it which. */
int64_t phux_window_press(const uint8_t *way, uint64_t way_len, const uint8_t *title, uint64_t len, int32_t is_window, int32_t pid, double *x, double *y, double width, double height) {
    @autoreleasepool {
        WindowAt w = {pid, *x, *y, width, height};
        NSString *why = nil, *gone = T("that is no longer there; read the tree again");
        id at = root_of(is_window != 0, &w, window_text(title, len), &why);
        if (at == nil) return window_says_no(why);
        NSArray<NSString *> *parts = [window_text(way, way_len) componentsSeparatedByString:T(".")];
        if (![parts[0] isEqualToString:T("0")]) return window_says_no(gone);
        for (NSString *part in [parts subarrayWithRange:(NSRange){1, parts.count - 1}]) {
            NSArray *below = list((__bridge AXUIElementRef)at, T("AXChildren"));
            NSInteger which = part.integerValue;
            if (which < 0 || (NSUInteger)which >= below.count || element_in(below[(NSUInteger)which]) == NULL) return window_says_no(gone);
            at = below[(NSUInteger)which];
        }
        if (mac.AXUIElementPerformAction((__bridge AXUIElementRef)at, (__bridge CFStringRef)T("AXPress")) == kAXErrorSuccess) return 1;
        CGRect f;
        if (!frame((__bridge AXUIElementRef)at, &f)) return window_says_no(gone);
        *x = f.origin.x + f.size.width / 2, *y = f.origin.y + f.size.height / 2;
        return 0;
    }
}
