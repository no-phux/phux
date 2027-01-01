/* A sound, the number on the Dock, a keyboard that no other app reads, the Option key, and the fonts with letters
 * of one width (ARC only). Belongs to the thread that owns the windows. */
#include "app_native.h"

#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>

/* `ui` has the real one, from ../../patches. This one is for a test of this package alone. */
__attribute__((weak)) void blood_ui_set_option_is_alt(uint32_t sides) { (void)sides; }

void phux_native_beep(void) { NSBeep(); }

static NSString *text_of(const uint8_t *at, uint64_t len) {
    return [[NSString alloc] initWithBytes:at length:len encoding:NSUTF8StringEncoding];
}

int32_t phux_native_give_links(const uint8_t *scheme, uint64_t scheme_len, const uint8_t *app, uint64_t app_len) {
    @autoreleasepool {
        NSString *links = text_of(scheme, scheme_len), *name = text_of(app, app_len);
        if (links.length == 0 || name.length == 0) return NATIVE_ERR_INVALID_ARG;
        /* The one that runs: another copy of it may lie elsewhere. */
        NSURL *at = [name isEqualToString:NSBundle.mainBundle.bundleIdentifier]
            ? NSBundle.mainBundle.bundleURL
            : [NSWorkspace.sharedWorkspace URLForApplicationWithBundleIdentifier:name];
        if (at == nil) return NATIVE_ERR_FAILED;
        __block int32_t done = NATIVE_ERR_FAILED;
        dispatch_semaphore_t answered = dispatch_semaphore_create(0);
        [NSWorkspace.sharedWorkspace setDefaultApplicationAtURL:at toOpenURLsWithScheme:links completionHandler:^(NSError *why) {
            done = why == nil ? NATIVE_OK : NATIVE_ERR_FAILED;
            dispatch_semaphore_signal(answered);
        }];
        if (dispatch_semaphore_wait(answered, dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_SEC)) != 0) return NATIVE_ERR_FAILED;
        return done;
    }
}

void phux_native_dock_number(uint64_t n) {
    NSApp.dockTile.badgeLabel = n == 0 ? nil : [NSString stringWithFormat:@"%llu", (unsigned long long)n];
}

void phux_native_keep_secret(uint32_t on) {
    if (on) EnableSecureEventInput();
    else DisableSecureEventInput();
}

void phux_native_option_is_alt(uint32_t sides) {
    blood_ui_set_option_is_alt(sides);
}

uint64_t phux_native_fixed_fonts(uint8_t *out, uint64_t cap) {
    @autoreleasepool {
        NSMutableOrderedSet<NSString *> *names = [NSMutableOrderedSet orderedSet];
        for (NSString *font in [NSFontManager.sharedFontManager availableFontNamesWithTraits:NSFixedPitchFontMask]) {
            NSString *family = [NSFont fontWithName:font size:12].familyName;
            /* The system's own hidden ones begin with a dot. */
            if (family != nil && ![family hasPrefix:@"."]) [names addObject:family];
        }
        NSData *all = [[names.array componentsJoinedByString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding];
        if (cap >= all.length && all.length > 0) memcpy(out, all.bytes, all.length);
        return all.length;
    }
}
