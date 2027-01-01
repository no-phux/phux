/* What is in the windows of a program, by role and name: macOS's accessibility (ARC only). See window_mac.h. */
#import "window_mac.h"

/* More than anybody reads, and no program nests deeper on purpose. */
enum { MOST = 20000, DEEPEST = 60 };

static id asked(AXUIElementRef of, NSString *name) {
    CFTypeRef value = NULL;
    if (AXUIElementCopyAttributeValue(of, (CFStringRef)name, &value) != kAXErrorSuccess) return nil;
    return CFBridgingRelease(value);
}

static AXUIElementRef element_in(id value) { return value != nil && CFGetTypeID((CFTypeRef)value) == AXUIElementGetTypeID() ? (__bridge AXUIElementRef)value : NULL; }

static NSArray *list(AXUIElementRef of, NSString *name) {
    id all = asked(of, name);
    return [all isKindOfClass:NSArray.class] ? all : nil;
}

static NSString *text(AXUIElementRef of, NSString *name) {
    id value = asked(of, name);
    if ([value isKindOfClass:NSString.class]) return value;
    if (value != nil && CFGetTypeID((CFTypeRef)value) == CFBooleanGetTypeID()) return [value boolValue] ? @"true" : @"false";
    return [value isKindOfClass:NSNumber.class] ? [value stringValue] : nil;
}

static BOOL is_sheet(AXUIElementRef one) { return [text(one, @"AXRole") isEqualToString:@"AXSheet"]; }

static BOOL frame(AXUIElementRef of, CGRect *at) {
    id place = asked(of, @"AXPosition"), size = asked(of, @"AXSize");
    if (place == nil || size == nil || CFGetTypeID((CFTypeRef)place) != AXValueGetTypeID() || CFGetTypeID((CFTypeRef)size) != AXValueGetTypeID()) return NO;
    return AXValueGetValue((__bridge AXValueRef)place, kAXValueTypeCGPoint, &at->origin) && AXValueGetValue((__bridge AXValueRef)size, kAXValueTypeCGSize, &at->size);
}

static BOOL is_at(AXUIElementRef one, const WindowAt *w) {
    CGRect at;
    return frame(one, &at) && fabs(at.origin.x - w->x) < 1 && fabs(at.origin.y - w->y) < 1 && fabs(at.size.width - w->width) < 1 && fabs(at.size.height - w->height) < 1;
}

static id program(int32_t pid) { return CFBridgingRelease(AXUIElementCreateApplication(pid)); }

static id only(NSArray *all, BOOL (^is)(id)) {
    NSMutableArray *found = [NSMutableArray array];
    for (id one in all) if (is(one)) [found addObject:one];
    return found;
}

/* The accessible one of that window. macOS says of neither which the other is, so it is the one with that title, and of several
 * or none the one with that frame, which is another for a moment while a window opens. Another one is never taken for it. */
static id element(const WindowAt *w, NSString *title, NSString **why) {
    NSArray *all = list((__bridge AXUIElementRef)program(w->pid), @"AXWindows");
    *why = @"the program does not say what windows it has";
    if (all == nil) return nil;
    NSArray *found = title.length == 0 ? @[] : only(all, ^BOOL(id one) { return [text((__bridge AXUIElementRef)one, @"AXTitle") isEqualToString:title]; });
    if (found.count != 1) found = only(found.count == 0 ? all : found, ^BOOL(id one) { return is_at((__bridge AXUIElementRef)one, w); });
    *why = found.count == 0 ? @"the program does not say what is in that window" : @"another window has the same place and title";
    return found.count == 1 ? found[0] : nil;
}

/* Lays it over all other windows of its program. */
int64_t phux_window_raise(const uint8_t *title, uint64_t len, int32_t pid, double x, double y, double width, double height) {
    @autoreleasepool {
        WindowAt w = {pid, x, y, width, height};
        NSString *why = nil;
        id one = element(&w, window_text(title, len), &why);
        if (one == nil) return window_says_no(why);
        return AXUIElementPerformAction((__bridge AXUIElementRef)one, CFSTR("AXRaise")) == kAXErrorSuccess ? 1 : window_says_no(@"the window does not come to the front");
    }
}

/* Whether what is typed into that program goes to that window, or to a dialog on it. */
int64_t phux_window_takes_keys(const uint8_t *title, uint64_t len, int32_t pid, double x, double y, double width, double height) {
    @autoreleasepool {
        WindowAt w = {pid, x, y, width, height};
        id takes = asked((__bridge AXUIElementRef)program(pid), @"AXFocusedWindow");
        if (element_in(takes) == NULL) return 0;
        NSString *why = nil;
        id one = element(&w, window_text(title, len), &why);
        if (one == nil) return window_says_no(why);
        id up = asked(element_in(takes), @"AXParent");
        return CFEqual((CFTypeRef)takes, (CFTypeRef)one) || (up != nil && CFEqual((CFTypeRef)up, (CFTypeRef)one));
    }
}

/* Whether a dialog that hangs on a window of that program takes what is typed. */
int32_t phux_window_is_asking(int32_t pid) {
    @autoreleasepool {
        AXUIElementRef takes = element_in(asked((__bridge AXUIElementRef)program(pid), @"AXFocusedWindow"));
        return takes != NULL && is_sheet(takes);
    }
}

/* Whether what is at that place is a dialog that hangs on that window. */
int32_t phux_window_hangs(const uint8_t *title, uint64_t len, int32_t pid, double x, double y, double width, double height, double at_x, double at_y, double at_width, double at_height) {
    @autoreleasepool {
        WindowAt w = {pid, x, y, width, height}, its = {pid, at_x, at_y, at_width, at_height};
        NSString *why = nil;
        id one = element(&w, window_text(title, len), &why);
        if (one == nil) return 0;
        for (id child in list((__bridge AXUIElementRef)one, @"AXChildren")) {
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
    AXError how = AXUIElementCopyAttributeValue((AXUIElementRef)(void *)(intptr_t)held, CFSTR("AXRole"), &role);
    if (role != NULL) CFRelease(role);
    return how == kAXErrorInvalidUIElement;
}

/* All of a program, or with a title and a place only that window of it. */
static id root_of(BOOL is_window, const WindowAt *w, NSString *title, NSString **why) { return is_window ? element(w, title, why) : program(w->pid); }

typedef struct { double x, y, scale; int left; } Reading;

static NSDictionary *node(AXUIElementRef at, NSString *way, int deep, Reading *r) {
    if (r->left <= 0) return nil;
    r->left -= 1;
    NSString *role = text(at, @"AXRole");
    if (role == nil) return nil;
    NSMutableDictionary *out = [@{@"id": way, @"role": role} mutableCopy];
    NSDictionary *names = @{@"title": @"AXTitle", @"description": @"AXDescription", @"value": @"AXValue"};
    for (NSString *name in names) {
        NSString *said = text(at, names[name]);
        if (said.length > 0) out[name] = said;
    }
    CGRect f;
    if (frame(at, &f) && isfinite(f.origin.x + f.origin.y + f.size.width + f.size.height)) {
        out[@"frame"] = @[@(round((f.origin.x - r->x) * r->scale)), @(round((f.origin.y - r->y) * r->scale)), @(round(f.size.width * r->scale)), @(round(f.size.height * r->scale))];
    }
    if (deep == 0) return out;
    NSMutableArray *below = [NSMutableArray array];
    NSUInteger i = 0;
    for (id child in list(at, @"AXChildren")) {
        NSDictionary *one = element_in(child) == NULL ? nil : node(element_in(child), [NSString stringWithFormat:@"%@.%lu", way, (unsigned long)i], deep - 1, r);
        if (one != nil) [below addObject:one];
        i += 1;
    }
    if (below.count > 0) out[@"children"] = below;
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
        NSDictionary *tree = node((__bridge AXUIElementRef)root, @"0", DEEPEST, &r);
        return tree == nil ? window_says_no(@"the program does not say what it shows") : window_keeps_json(tree);
    }
}

/* Presses what has this id: 1, or 0 and where on the desktop its middle is. An id is the way there from the root: which child,
 * and of it which. */
int64_t phux_window_press(const uint8_t *way, uint64_t way_len, const uint8_t *title, uint64_t len, int32_t is_window, int32_t pid, double *x, double *y, double width, double height) {
    @autoreleasepool {
        WindowAt w = {pid, *x, *y, width, height};
        NSString *why = nil, *gone = @"that is no longer there; read the tree again";
        id at = root_of(is_window != 0, &w, window_text(title, len), &why);
        if (at == nil) return window_says_no(why);
        NSArray<NSString *> *parts = [window_text(way, way_len) componentsSeparatedByString:@"."];
        if (![parts[0] isEqualToString:@"0"]) return window_says_no(gone);
        for (NSString *part in [parts subarrayWithRange:NSMakeRange(1, parts.count - 1)]) {
            NSArray *below = list((__bridge AXUIElementRef)at, @"AXChildren");
            NSInteger which = part.integerValue;
            if (which < 0 || (NSUInteger)which >= below.count || element_in(below[(NSUInteger)which]) == NULL) return window_says_no(gone);
            at = below[(NSUInteger)which];
        }
        if (AXUIElementPerformAction((__bridge AXUIElementRef)at, CFSTR("AXPress")) == kAXErrorSuccess) return 1;
        CGRect f;
        if (!frame((__bridge AXUIElementRef)at, &f)) return window_says_no(gone);
        *x = f.origin.x + f.size.width / 2, *y = f.origin.y + f.size.height / 2;
        return 0;
    }
}
