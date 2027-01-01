/* What other apps drop on the windows that `ui` made. A clear view over the picture takes it: AppKit offers a drag to the
 * view that asked for its types, and the mouse goes through to `ui`'s view. */
#import "event_mac.h"

#import <AppKit/AppKit.h>

@interface PhuxDropView : NSView
@property (nonatomic) uint64_t host;
@end

/* Has the app that promised files write them into a new folder, as it makes them only now. True when there are any. A
 * 'w' event says where they were let go, and a 'c' or 'f' event with the same name follows when all are answered. */
static BOOL drop_receive(NSArray<NSFilePromiseReceiver *> *promised, NSArray<NSString *> *at) {
    if (promised.count == 0) return NO;
    NSString *name = [@"phux-drop-" stringByAppendingString:NSUUID.UUID.UUIDString];
    NSURL *folder = [[NSURL fileURLWithPath:NSTemporaryDirectory() isDirectory:YES] URLByAppendingPathComponent:name isDirectory:YES];
    native_push_event('w', [at arrayByAddingObject:name]);
    NSError *why = nil;
    if (![NSFileManager.defaultManager createDirectoryAtURL:folder withIntermediateDirectories:NO
                                                 attributes:@{ NSFilePosixPermissions : @0700 } error:&why]) {
        native_push_event('f', @[ name, why.localizedDescription ]);
        return YES;
    }
    /* One answer at a time, and none before it is known how many there will be. */
    NSOperationQueue *answers = [[NSOperationQueue alloc] init];
    answers.maxConcurrentOperationCount = 1;
    answers.suspended = YES;
    NSMutableArray<NSString *> *came = [NSMutableArray arrayWithObject:name];
    __block NSUInteger left = 0;
    __block NSString *fault = nil;
    for (NSFilePromiseReceiver *files in promised) {
        [files receivePromisedFilesAtDestination:folder options:@{} operationQueue:answers reader:^(NSURL *file, NSError *error) {
            if (error != nil) fault = error.localizedDescription;
            else [came addObject:file.path];
            if (--left > 0) return;
            if (fault == nil) { native_push_event('c', came); return; }
            [NSFileManager.defaultManager removeItemAtURL:folder error:nil];
            native_push_event('f', @[ name, fault ]);
        }];
        /* An old app names each kind of file once, however many it writes, but then it has named the files. */
        left += MAX(MAX(files.fileNames.count, files.fileTypes.count), 1u);
    }
    answers.suspended = NO;
    return YES;
}

@implementation PhuxDropView
- (NSView *)hitTest:(NSPoint)point { (void)point; return nil; }
- (BOOL)isFlipped { return YES; }
- (BOOL)isAccessibilityElement { return NO; }
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)info { return info.draggingSourceOperationMask & NSDragOperationCopy; }
- (BOOL)performDragOperation:(id<NSDraggingInfo>)info {
    NSPoint at = [self convertPoint:info.draggingLocation fromView:nil];
    NSPasteboard *board = info.draggingPasteboard;
    NSMutableArray<NSString *> *texts = [@[ [@(self.host) stringValue], [@(lround(at.x)) stringValue], [@(lround(at.y)) stringValue] ] mutableCopy];
    for (NSURL *url in [board readObjectsForClasses:@[ NSURL.class ] options:nil]) {
        /* A file reference URL names a file by its number, not by its path. */
        NSString *item = url.isFileURL ? url.filePathURL.path : url.absoluteString;
        if (item != nil) [texts addObject:item];
    }
    if (texts.count == 3 && drop_receive([board readObjectsForClasses:@[ NSFilePromiseReceiver.class ] options:nil], texts)) return YES;
    NSString *text = texts.count == 3 ? [board stringForType:NSPasteboardTypeString] : nil;
    if (text != nil) [texts addObject:text];
    if (texts.count == 3) return NO;
    native_push_event(text != nil ? 't' : 'p', texts);
    return YES;
}
@end

void phux_native_take_drops(uint64_t window) {
    NSView *content = native_window_of(window).contentView;
    if (content == nil) return;
    PhuxDropView *view = [[PhuxDropView alloc] initWithFrame:content.bounds];
    view.host = window;
    view.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    NSArray<NSPasteboardType> *types = @[ NSPasteboardTypeFileURL, NSPasteboardTypeURL, NSPasteboardTypeString ];
    [view registerForDraggedTypes:[types arrayByAddingObjectsFromArray:NSFilePromiseReceiver.readableDraggedTypes]];
    [content addSubview:view];
}
