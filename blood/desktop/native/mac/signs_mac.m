/* A sound, the number on the Dock, a keyboard that no other app reads, the Option key, and the fonts with letters
 * of one width (ARC only). Belongs to the thread that owns the windows. */
#include "app_native.h"

#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>

/* `ui` has the real one, from ../../patches. This one is for a test of this package alone. */
__attribute__((weak)) void blood_ui_set_option_is_alt(uint32_t sides) { (void)sides; }

void phux_native_beep(void) { NSBeep(); }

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
