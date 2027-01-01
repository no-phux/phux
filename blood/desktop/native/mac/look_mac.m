/* Whether the system is dark, and whether it wants less motion. See ../app_native.h. */
#include "event_mac.h"

#import <AppKit/AppKit.h>

static void tell_look(void) {
    bool dark = [[NSUserDefaults.standardUserDefaults stringForKey:@"AppleInterfaceStyle"] isEqualToString:@"Dark"];
    native_push_event('d', @[dark ? @"dark" : @"light"]);
}

static void tell_motion(void) {
    native_push_event('d', @[NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion ? @"still" : @"moving"]);
}

int32_t phux_native_watch_look(void) {
    static id watch = nil;
    if (watch != nil) return NATIVE_OK;
    watch = [NSDistributedNotificationCenter.defaultCenter addObserverForName:@"AppleInterfaceThemeChangedNotification"
        object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *_) { tell_look(); }];
    [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification
        object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *_) { tell_motion(); }];
    tell_look();
    tell_motion();
    return NATIVE_OK;
}
