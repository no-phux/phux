/* What other apps drop on the windows that `ui` made. A clear view over the picture takes it: AppKit offers a drag to the
 * view that asked for its types, and the mouse goes through to `ui`'s view. */
#import "event_mac.h"

#import <AppKit/AppKit.h>

@interface PhuxDropView : NSView
@property (nonatomic) uint64_t host;
@end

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
    [view registerForDraggedTypes:@[ NSPasteboardTypeFileURL, NSPasteboardTypeURL, NSPasteboardTypeString ]];
    [content addSubview:view];
}
