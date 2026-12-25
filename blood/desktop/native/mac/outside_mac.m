/* The icon in the menu bar, and opening at login (ARC only). See ../app_native.h. */
#import "event_mac.h"

#import <AppKit/AppKit.h>
#import <ServiceManagement/ServiceManagement.h>

/* ---- The icon ---- */

static NSStatusItem *g_icon = nil;

static NSStatusItem *icon_made(void) {
    NSStatusItem *icon = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    NSImage *picture = [NSImage imageWithSystemSymbolName:@"terminal" accessibilityDescription:nil];
    picture.template = YES;
    icon.button.image = picture;
    icon.button.imagePosition = NSImageLeading;
    return icon;
}

int32_t phux_native_app_set_icon(const uint8_t *encoded, uint64_t len, const uint8_t *hint, uint64_t hint_len) {
    if (![NSThread isMainThread]) return NATIVE_ERR_FAILED;
    if (NSApp == nil) return NATIVE_ERR_NO_APP;
    @autoreleasepool {
        if (len == 0) {
            if (g_icon != nil) [NSStatusBar.systemStatusBar removeStatusItem:g_icon];
            g_icon = nil;
            return NATIVE_OK;
        }
        NSMenu *menu = native_outside_menu(encoded, len);
        NSString *said = hint == NULL ? nil : [[NSString alloc] initWithBytes:hint length:(NSUInteger)hint_len encoding:NSUTF8StringEncoding];
        if (menu == nil || said == nil) return NATIVE_ERR_INVALID_ARG;
        if (g_icon == nil) g_icon = icon_made();
        g_icon.button.title = menu.title;
        g_icon.button.toolTip = said;
        g_icon.button.accessibilityLabel = said;
        g_icon.menu = menu;
        return NATIVE_OK;
    }
}

/* ---- Open at login ---- */

static NSString *login_state(SMAppServiceStatus status) {
    switch (status) {
        case SMAppServiceStatusEnabled: return @"on";
        case SMAppServiceStatusNotRegistered: return @"off";
        case SMAppServiceStatusRequiresApproval: return @"ask";
        case SMAppServiceStatusNotFound: return @"none";
    }
    return @"none";
}

/* The system keeps this. Every call may wait for it, so they are made off the thread of the windows, one by one. */
int32_t phux_native_login_item(int32_t change) {
    if (change < -1 || change > 1) return NATIVE_ERR_INVALID_ARG;
    static dispatch_queue_t queue;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ queue = dispatch_queue_create("phux.login", DISPATCH_QUEUE_SERIAL); });
    dispatch_async(queue, ^{
        SMAppService *app = SMAppService.mainAppService;
        NSError *error = nil;
        if (change == 1) [app registerAndReturnError:&error];
        if (change == 0) [app unregisterAndReturnError:&error];
        NSString *state = login_state(app.status);
        /* Waiting for the person is no failure, though registering says so. */
        native_push_event('l', @[ state, [state isEqualToString:@"ask"] ? @"" : (error.localizedDescription ?: @"") ]);
    });
    return NATIVE_OK;
}
