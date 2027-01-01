/* Native tests of drop_mac.m: what a drag from another app becomes. Its window is never shown. AppKit calls in a promise
 * only while a person drags, so here `answer` stands for the other app; the pasteboard and its types are AppKit's. */
#include "event_mac.h"

#import <AppKit/AppKit.h>
#import <objc/runtime.h>

static int g_failed;
#define CHECK(x) do { if (!(x)) { g_failed = 1; fprintf(stderr, "FAIL %s:%d %s\n", __FILE__, __LINE__, #x); } } while (0)

static NSWindow *g_window;
NSWindow *native_window_of(uint64_t window) { return window == 7 ? g_window : nil; }

/* What AppKit tells a view of a drag. */
@interface Drag : NSObject
@property (nonatomic) NSPasteboard *draggingPasteboard;
@property (nonatomic) NSPoint draggingLocation;
@property (nonatomic) NSDragOperation draggingSourceOperationMask;
@end
@implementation Drag
@end

/* Names the file of a promise, as the app does that a drag comes from. */
@interface Source : NSObject <NSFilePromiseProviderDelegate>
@end
@implementation Source
- (NSString *)filePromiseProvider:(NSFilePromiseProvider *)provider fileNameForType:(NSString *)type { (void)type; return provider.userInfo; }
- (void)filePromiseProvider:(NSFilePromiseProvider *)provider writePromiseToURL:(NSURL *)url completionHandler:(void (^)(NSError *))done {
    (void)provider; (void)url;
    done(nil);
}
@end

/* How many files were asked for, and which of them, from 1, cannot be written. */
static int g_asked, g_fails;

/* In place of -[NSFilePromiseReceiver receivePromisedFilesAtDestination:options:operationQueue:reader:] */
static void answer(id self, SEL _cmd, NSURL *folder, NSDictionary *options, NSOperationQueue *queue, void (^reader)(NSURL *, NSError *)) {
    (void)self; (void)_cmd; (void)options;
    int n = ++g_asked;
    NSURL *file = [folder URLByAppendingPathComponent:[NSString stringWithFormat:@"shot %d.png", n]];
    [queue addOperationWithBlock:^{
        NSError *why = n == g_fails ? [NSError errorWithDomain:@"test" code:1 userInfo:@{ NSLocalizedDescriptionKey : @"no room" }] : nil;
        if (why == nil) [@"picture" writeToURL:file atomically:YES encoding:NSUTF8StringEncoding error:&why];
        reader(file, why);
    }];
}

/* The texts of the next event with its kind first, or nil when none comes. */
static NSArray<NSString *> *next(void) {
    for (int i = 0; i < 100 && phux_native_app_event_len() == 0; i++) {
        [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.1]];
    }
    NSMutableData *raw = [NSMutableData dataWithLength:phux_native_app_event_len()];
    if (raw.length == 0) return nil;
    phux_native_app_event_take(raw.mutableBytes, raw.length);
    const uint8_t *bytes = raw.bytes;
    NSString *kind = [NSString stringWithFormat:@"%c", bytes[0]];
    return [@[ kind ] arrayByAddingObjectsFromArray:native_split(bytes + 1, raw.length - 1)];
}

static BOOL drop(NSArray<id<NSPasteboardWriting>> *what) {
    NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
    [board clearContents];
    [board writeObjects:what];
    NSView *view = g_window.contentView.subviews.lastObject;
    /* AppKit asks a view only for the types that it named. */
    if ([board availableTypeFromArray:view.registeredDraggedTypes] == nil) return NO;
    Drag *drag = [[Drag alloc] init];
    drag.draggingPasteboard = board;
    drag.draggingLocation = NSMakePoint(10, 80);
    drag.draggingSourceOperationMask = NSDragOperationCopy;
    if ([view draggingEntered:(id<NSDraggingInfo>)drag] != NSDragOperationCopy) return NO;
    return [view performDragOperation:(id<NSDraggingInfo>)drag];
}

static NSFilePromiseProvider *promise(Source *source, NSString *name) {
    NSFilePromiseProvider *file = [[NSFilePromiseProvider alloc] initWithFileType:@"public.png" delegate:source];
    file.userInfo = name;
    return file;
}

static void check_there(void) {
    CHECK(drop(@[ [NSURL fileURLWithPath:@"/usr/bin/true"] ]));
    CHECK([next() isEqualToArray:(@[ @"p", @"7", @"10", @"20", @"/usr/bin/true" ])]);
    CHECK(drop(@[ @"words" ]));
    CHECK([next() isEqualToArray:(@[ @"t", @"7", @"10", @"20", @"words" ])]);
}

/* Lets go of two promised files. The answer is the event that comes once both are answered. */
static NSArray<NSString *> *drop_two(int fails) {
    Source *source = [[Source alloc] init];
    g_asked = 0;
    g_fails = fails;
    CHECK(drop(@[ promise(source, @"one.png"), promise(source, @"two.png") ]) && g_asked == 2);
    NSArray<NSString *> *where = next(), *then = next();
    CHECK(where.count == 5 && [[where subarrayWithRange:NSMakeRange(0, 4)] isEqualToArray:(@[ @"w", @"7", @"10", @"20" ])]);
    CHECK(then.count > 1 && [then[1] isEqualToString:where.lastObject] && phux_native_app_event_len() == 0);
    return then;
}

static NSString *folder_of(NSArray<NSString *> *event) {
    return [NSTemporaryDirectory() stringByAppendingPathComponent:event.count > 1 ? event[1] : @"none"];
}

static void check_promised(void) {
    NSArray<NSString *> *came = drop_two(0);
    NSString *folder = folder_of(came);
    CHECK(came.count == 4 && [came[0] isEqualToString:@"c"]);
    for (NSUInteger i = 2; i < came.count; i++) {
        NSString *name = [NSString stringWithFormat:@"shot %lu.png", (unsigned long)i - 1];
        CHECK([came[i].lastPathComponent isEqualToString:name]);
        CHECK([[NSString stringWithContentsOfFile:came[i] encoding:NSUTF8StringEncoding error:nil] isEqualToString:@"picture"]);
    }
    CHECK([[NSFileManager.defaultManager attributesOfItemAtPath:folder error:nil] filePosixPermissions] == 0700);
    [NSFileManager.defaultManager removeItemAtPath:folder error:nil];
}

static void check_broken_promise(void) {
    NSArray<NSString *> *failed = drop_two(1);
    CHECK(failed.count == 3 && [failed[0] isEqualToString:@"f"] && [failed[2] isEqualToString:@"no room"]);
    CHECK(![NSFileManager.defaultManager fileExistsAtPath:folder_of(failed)]);
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        g_window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 100, 100) styleMask:NSWindowStyleMaskBorderless
                                                 backing:NSBackingStoreBuffered defer:YES];
        phux_native_take_drops(7);
        SEL receive = @selector(receivePromisedFilesAtDestination:options:operationQueue:reader:);
        method_setImplementation(class_getInstanceMethod(NSFilePromiseReceiver.class, receive), (IMP)answer);
        check_there();
        check_promised();
        check_broken_promise();
        if (g_failed == 0) puts("drop_mac: ok");
        return g_failed;
    }
}
