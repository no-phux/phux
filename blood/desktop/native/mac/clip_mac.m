/* Files and pictures on the clipboard (ARC only). */
#include "clip_save.h"

#import <AppKit/AppKit.h>

uint64_t phux_native_clipboard_files(uint8_t *out, uint64_t cap) {
    @autoreleasepool {
        NSArray<NSURL *> *urls = [NSPasteboard.generalPasteboard readObjectsForClasses:@[ [NSURL class] ]
                                                                                options:@{NSPasteboardURLReadingFileURLsOnlyKey : @YES}];
        NSMutableData *all = [NSMutableData data];
        for (NSURL *url in urls) {
            const char *path = url.filePathURL.fileSystemRepresentation;
            if (path != NULL) [all appendBytes:path length:strlen(path) + 1];
        }
        if (cap >= all.length && all.length > 0) memcpy(out, all.bytes, all.length);
        return all.length;
    }
}

/* A screenshot is a PNG there, and what other apps copy may be only a TIFF. */
static NSData *clip_png(NSPasteboard *board) {
    NSData *png = [board dataForType:NSPasteboardTypePNG];
    if (png.length > 0) return png;
    NSData *tiff = [board dataForType:NSPasteboardTypeTIFF];
    if (tiff.length == 0) return nil;
    return [[NSBitmapImageRep imageRepWithData:tiff] representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
}

int32_t phux_native_clipboard_save(uint64_t window, const uint8_t *path, uint64_t path_len) {
    (void)window;
    @autoreleasepool {
        NSData *png = clip_png(NSPasteboard.generalPasteboard);
        return png.length == 0 ? NATIVE_ERR_FAILED : clip_save(path, path_len, png.bytes, png.length);
    }
}
