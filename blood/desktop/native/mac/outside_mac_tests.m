/* Native tests of outside_mac.m: the icon in the menu bar, and what the system says of opening at login. Changes
 * nothing that stays. */
#include "app_native.h"

#import <AppKit/AppKit.h>

static int g_failed;
#define CHECK(x) do { if (!(x)) { g_failed = 1; fprintf(stderr, "FAIL %s:%d %s\n", __FILE__, __LINE__, #x); } } while (0)

/* What the icon shows, found in its window as a person would: this process has no other. */
static NSStatusBarButton *shown(NSView *view) {
    if ([view isKindOfClass:[NSStatusBarButton class]]) return (NSStatusBarButton *)view;
    for (NSView *child in view.subviews) {
        NSStatusBarButton *found = shown(child);
        if (found != nil) return found;
    }
    return nil;
}

static NSStatusBarButton *button(void) {
    for (NSWindow *window in NSApp.windows) {
        NSStatusBarButton *found = shown(window.contentView);
        if (found != nil) return found;
    }
    return nil;
}

static int32_t set_icon(const char *menu, const char *hint) {
    return phux_native_app_set_icon((const uint8_t *)menu, strlen(menu), (const uint8_t *)hint, strlen(hint));
}

static void check_icon(void) {
    CHECK(set_icon("nonsense", "x") == NATIVE_ERR_INVALID_ARG && button() == nil);
    const char *menu = "0\x1fmenu\x1f" "3\n1\x1f" "command\x1fShow phux\x1f" "front\x1f\x1f\n";
    CHECK(set_icon(menu, "phux: 3 waiting") == NATIVE_OK);
    NSStatusBarButton *icon = button();
    CHECK([icon.title isEqualToString:@"3"] && [icon.toolTip isEqualToString:@"phux: 3 waiting"]);
    CHECK([icon.accessibilityLabel isEqualToString:@"phux: 3 waiting"] && icon.image.isTemplate && icon.image.size.width > 0);
    CHECK(set_icon("", "") == NATIVE_OK);
    CHECK(set_icon(menu, "phux: 3 waiting") == NATIVE_OK && set_icon("", "") == NATIVE_OK);
}

static void check_login(void) {
    CHECK(phux_native_login_item(7) == NATIVE_ERR_INVALID_ARG);
    CHECK(phux_native_login_item(-1) == NATIVE_OK);
    for (int i = 0; i < 100 && phux_native_app_event_len() == 0; i++) [NSThread sleepForTimeInterval:0.1];
    uint8_t raw[64] = { 0 };
    uint64_t len = phux_native_app_event_take(raw, sizeof raw);
    /* A bare program is not an app that can open at login. */
    printf("login item: %s\n", (const char *)raw + 1);
    CHECK(len > 3 && raw[0] == 'l' && raw[len - 1] == 0 && raw[len - 2] == 0);
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        CHECK(phux_native_app_start() == NATIVE_OK);
        check_icon();
        check_login();
        if (g_failed == 0) puts("outside_mac: ok");
        return g_failed;
    }
}
