/* Native tests of clip_mac.m and signs_mac.m: files and pictures on the clipboard, the Dock, a keyboard that is
 * kept from other apps, and the fonts. No window. */
#include "app_native.h"

#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#include <sys/stat.h>

static int g_failed;
#define CHECK(x) do { if (!(x)) { g_failed = 1; fprintf(stderr, "FAIL %s:%d %s\n", __FILE__, __LINE__, #x); } } while (0)

static void check_files(void) {
    NSPasteboard *board = NSPasteboard.generalPasteboard;
    [board clearContents];
    [board writeObjects:@[ [NSURL fileURLWithPath:@"/tmp/a b"], [NSURL fileURLWithPath:@"/usr/bin/true"] ]];
    uint8_t paths[64];
    const char want[] = "/tmp/a b\0/usr/bin/true";
    CHECK(phux_native_clipboard_files(NULL, 0) == sizeof want);
    CHECK(phux_native_clipboard_files(paths, sizeof paths) == sizeof want && memcmp(paths, want, sizeof want) == 0);
}

static void check_picture(NSPasteboardType type, NSBitmapImageFileType file) {
    NSBitmapImageRep *dots = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:3 pixelsHigh:2 bitsPerSample:8 samplesPerPixel:4
                                                                       hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
    NSPasteboard *board = NSPasteboard.generalPasteboard;
    [board clearContents];
    [board setData:[dots representationUsingType:file properties:@{}] forType:type];
    NSString *path = [NSTemporaryDirectory() stringByAppendingPathComponent:NSUUID.UUID.UUIDString];
    const char *name = path.fileSystemRepresentation;
    CHECK(phux_native_clipboard_files(NULL, 0) == 0);
    CHECK(phux_native_clipboard_save(0, (const uint8_t *)name, strlen(name)) == NATIVE_OK);
    NSData *png = [NSData dataWithContentsOfFile:path];
    CHECK(png.length > 8 && memcmp(png.bytes, "\x89PNG", 4) == 0 && [NSBitmapImageRep imageRepWithData:png].pixelsWide == 3);
    struct stat now;
    CHECK(stat(name, &now) == 0 && (now.st_mode & 0777) == 0600);
    /* A file that is there is never written over. */
    CHECK(phux_native_clipboard_save(0, (const uint8_t *)name, strlen(name)) != NATIVE_OK);
    unlink(name);
    [board clearContents];
    [board setString:@"text" forType:NSPasteboardTypeString];
    CHECK(phux_native_clipboard_save(0, (const uint8_t *)name, strlen(name)) != NATIVE_OK);
}

static void check_signs(void) {
    phux_native_dock_number(3);
    CHECK([NSApp.dockTile.badgeLabel isEqualToString:@"3"]);
    phux_native_dock_number(0);
    CHECK(NSApp.dockTile.badgeLabel.length == 0);
    phux_native_keep_secret(1);
    CHECK(IsSecureEventInputEnabled());
    phux_native_keep_secret(0);
    uint64_t len = phux_native_fixed_fonts(NULL, 0);
    NSMutableData *room = [NSMutableData dataWithLength:len];
    CHECK(phux_native_fixed_fonts(room.mutableBytes, len) == len);
    NSString *names = [[NSString alloc] initWithData:room encoding:NSUTF8StringEncoding];
    CHECK([[names componentsSeparatedByString:@"\n"] containsObject:@"Menlo"]);
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        check_files();
        check_picture(NSPasteboardTypePNG, NSBitmapImageFileTypePNG);
        check_picture(NSPasteboardTypeTIFF, NSBitmapImageFileTypeTIFF);
        check_signs();
        if (g_failed == 0) puts("signs_mac: ok");
        return g_failed;
    }
}
