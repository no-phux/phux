/* What is open on this Mac, whether phux may see and use it, and its programs. See window_mac.h. */
#import "app_mac.h"
#import "window_mac.h"

/* In allowed_mac.m. */
int32_t phux_window_allowed(int32_t what);

static _Thread_local void *g_kept = NULL;

int64_t window_keeps(NSData *data) {
    if (g_kept != NULL) mac.CFRelease(g_kept);
    g_kept = (void *)CFBridgingRetain(data);
    return (int64_t)data.length;
}

int64_t window_says_no(NSString *why) { return -window_keeps([why.length == 0 ? T("macOS does not say why") : why dataUsingEncoding:NSUTF8StringEncoding]); }

int64_t window_keeps_json(id object) { return window_keeps([NSJSONSerialization dataWithJSONObject:object options:0 error:nil] ?: [NSData data]); }

NSString *window_text(const uint8_t *bytes, uint64_t len) {
    return [[NSString alloc] initWithBytes:bytes length:(NSUInteger)len encoding:NSUTF8StringEncoding] ?: T("");
}

/* Hands over what was kept. */
void phux_window_take(uint8_t *out, uint64_t len) {
    if (g_kept == NULL) return;
    NSData *data = CFBridgingRelease(g_kept);
    g_kept = NULL;
    [data getBytes:out length:MIN((NSUInteger)len, data.length)];
}

/* macOS itself asks the person, once. */
int32_t phux_window_sees(void) { return mac.CGPreflightScreenCaptureAccess() || mac.CGRequestScreenCaptureAccess(); }

/* A tile that is open when the person says yes works from then on. */
int32_t phux_window_acts(void) { return phux_window_allowed(2) == 0; }

/* 1: the screen is asleep. 2: the Mac waits for a password. */
int32_t phux_window_dark(void) {
    if (mac.CGDisplayIsAsleep(mac.CGMainDisplayID())) return 1;
    NSDictionary *session = CFBridgingRelease(mac.CGSessionCopyCurrentDictionary());
    return [session[T("CGSSessionScreenIsLocked")] boolValue] ? 2 : 0;
}

/* A title bar is this high. What is lower is no window to a person: while macOS films one it lays a sign over its buttons,
 * which it says is a window of the same program. */
static const double LOWEST = 28.0;

/* The windows that are seen now, the front one first. Menus, the Dock and the like are in other layers. */
int64_t phux_window_all(void) {
    @autoreleasepool {
        NSArray *all = CFBridgingRelease(mac.CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
        NSMutableArray *out = [NSMutableArray array];
        for (NSDictionary *one in all) {
            CGRect at;
            NSNumber *alpha = one[mac.kCGWindowAlpha];
            if ([one[mac.kCGWindowLayer] integerValue] != 0 || (alpha != nil && alpha.doubleValue == 0)) continue;
            if (!mac.CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)one[mac.kCGWindowBounds], &at) || at.size.height < LOWEST) continue;
            [out addObject:@{
                T("id"): one[mac.kCGWindowNumber], T("pid"): one[mac.kCGWindowOwnerPID], T("program"): one[mac.kCGWindowOwnerName] ?: T(""), T("title"): one[mac.kCGWindowName] ?: T(""),
                T("x"): @(at.origin.x), T("y"): @(at.origin.y), T("width"): @(at.size.width), T("height"): @(at.size.height),
            }];
        }
        return window_keeps_json(out);
    }
}

/* Whether it is there, seen or not. */
int32_t phux_window_is_open(uint32_t window) {
    @autoreleasepool {
        NSArray *all = CFBridgingRelease(mac.CGWindowListCopyWindowInfo(kCGWindowListOptionAll, kCGNullWindowID));
        for (NSDictionary *one in all) if ([one[mac.kCGWindowNumber] unsignedIntValue] == window) return 1;
        return 0;
    }
}

/* The screen with that number, from 0: what macOS calls it, and where it is in points. 0 when it is asleep or gone. */
uint32_t phux_window_display(uint32_t number, double *x, double *y, double *width, double *height) {
    uint32_t all[32];
    uint32_t count = 0;
    if (mac.CGGetActiveDisplayList(32, all, &count) != kCGErrorSuccess || number >= count) return 0;
    CGRect at = mac.CGDisplayBounds(all[number]);
    *x = at.origin.x, *y = at.origin.y, *width = at.size.width, *height = at.size.height;
    return all[number];
}

static NSURL *app_called(NSString *name) {
    if ([name hasPrefix:T("/")]) return [NSURL fileURLWithPath:name];
    NSString *path = [NSWorkspace.sharedWorkspace fullPathForApplication:name];
    return path == nil ? nil : [NSURL fileURLWithPath:path];
}

/* Starts another one of a program: `said` has its `name`, the `files` it opens and its `args`. Gives its pid. One that the
 * person has open is never taken: it is not ours to quit. Waits for it that many seconds: macOS may start it late. */
int64_t phux_window_starts(const uint8_t *said, uint64_t len, int32_t within) {
    @autoreleasepool {
        NSDictionary *v = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:said length:(NSUInteger)len] options:0 error:nil];
        NSURL *app = app_called(v[T("name")]);
        if (app == nil) return window_says_no([NSString stringWithFormat:T("this Mac has no program that is called %@"), v[T("name")]]);
        NSMutableArray<NSURL *> *files = [NSMutableArray array];
        for (NSString *path in v[T("files")]) [files addObject:[NSURL fileURLWithPath:path]];
        NSWorkspaceOpenConfiguration *how = [NSWorkspaceOpenConfiguration configuration];
        how.createsNewApplicationInstance = YES;
        how.arguments = v[T("args")];
        how.promptsUserIfNeeded = NO;
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block int32_t pid = 0;
        __block NSString *why = T("it did not start in time");
        void (^ended)(NSRunningApplication *, NSError *) = ^(NSRunningApplication *new, NSError *error) {
            pid = new.processIdentifier;
            why = error.localizedDescription;
            dispatch_semaphore_signal(done);
        };
        if (files.count == 0) [NSWorkspace.sharedWorkspace openApplicationAtURL:app configuration:how completionHandler:ended];
        else [NSWorkspace.sharedWorkspace openURLs:files withApplicationAtURL:app configuration:how completionHandler:ended];
        long late = dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, within * (int64_t)NSEC_PER_SEC));
        if (late != 0) return window_says_no(T("it did not start in time"));
        return pid > 0 ? pid : window_says_no(why);
    }
}

/* Below zero when macOS does not know that program here. */
int32_t phux_window_to_front(int32_t pid) {
    @autoreleasepool {
        NSRunningApplication *one = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        return one == nil ? -1 : [one activateWithOptions:NSApplicationActivateIgnoringOtherApps];
    }
}

/* As its menu does. Below zero when macOS does not know it here. */
int32_t phux_window_quits(int32_t pid) {
    @autoreleasepool {
        NSRunningApplication *one = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        return one == nil ? -1 : [one terminate];
    }
}

void phux_window_copies(const uint8_t *text, uint64_t len) {
    @autoreleasepool {
        [NSPasteboard.generalPasteboard clearContents];
        [NSPasteboard.generalPasteboard setString:window_text(text, len) forType:mac.NSPasteboardTypeString];
    }
}

/* A Mac does not say what is only marked. */
int64_t phux_window_copied(void) {
    @autoreleasepool {
        NSString *text = [NSPasteboard.generalPasteboard stringForType:mac.NSPasteboardTypeString];
        return window_keeps([text ?: T("") dataUsingEncoding:NSUTF8StringEncoding]);
    }
}
