/* Notifications (UserNotifications) and file dialogs (ARC only). See ../app_native.h. */
#import "event_mac.h"

#import <AppKit/AppKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <UserNotifications/UserNotifications.h>
#import <stdbool.h>

#if !__has_feature(objc_arc)
#error "native/mac/ask_mac.m must be compiled with -fobjc-arc"
#endif

/* ---- Notifications ---- */

/* The answer of a press as an event; nil when the notice was only closed. */
NSArray<NSString *> *native_notice_answer(NSString *identifier, NSString *action, NSString *text) {
    if ([action isEqualToString:UNNotificationDismissActionIdentifier]) return nil;
    NSString *button = [action isEqualToString:UNNotificationDefaultActionIdentifier] ? @"" : action;
    return @[ identifier, button, text ?: @"" ];
}

@interface PhuxNativeNotices : NSObject <UNUserNotificationCenterDelegate>
@end

@implementation PhuxNativeNotices
- (void)userNotificationCenter:(UNUserNotificationCenter *)center didReceiveNotificationResponse:(UNNotificationResponse *)response
         withCompletionHandler:(void (^)(void))done {
    (void)center;
    NSString *text = [response isKindOfClass:[UNTextInputNotificationResponse class]] ? ((UNTextInputNotificationResponse *)response).userText : nil;
    NSArray<NSString *> *answer = native_notice_answer(response.notification.request.identifier, response.actionIdentifier, text);
    if (answer != nil) native_push_event('n', answer);
    done();
}

/* The app says itself when it does not want one. */
- (void)userNotificationCenter:(UNUserNotificationCenter *)center willPresentNotification:(UNNotification *)notice
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))show {
    (void)center; (void)notice;
    show(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList | UNNotificationPresentationOptionSound);
}
@end

static PhuxNativeNotices *g_notices = nil;
/* The system keeps only the categories of the last call, and a notice needs its own while it is shown. */
static NSMutableDictionary<NSString *, UNNotificationCategory *> *g_categories = nil;

/* Without a bundle `currentNotificationCenter` throws. */
static UNUserNotificationCenter *notice_center(void) {
    if (NSBundle.mainBundle.bundleIdentifier == nil) return nil;
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    if (g_notices == nil) g_notices = [[PhuxNativeNotices alloc] init];
    center.delegate = g_notices;
    return center;
}

/* The buttons of a notice; notices with the same buttons share one. */
UNNotificationCategory *native_notice_category(NSArray<NSString *> *f) {
    NSMutableArray<UNNotificationAction *> *actions = [NSMutableArray array];
    if (f[4].length > 0) {
        [actions addObject:[UNTextInputNotificationAction actionWithIdentifier:@"reply" title:f[4] options:UNNotificationActionOptionNone
                                                          textInputButtonTitle:f[4] textInputPlaceholder:@""]];
    }
    for (NSUInteger i = 5; i + 1 < f.count; i += 2) {
        [actions addObject:[UNNotificationAction actionWithIdentifier:f[i] title:f[i + 1] options:UNNotificationActionOptionNone]];
    }
    NSString *name = [[f subarrayWithRange:NSMakeRange(4, f.count - 4)] componentsJoinedByString:@"\x1f"];
    return [UNNotificationCategory categoryWithIdentifier:name actions:actions intentIdentifiers:@[] options:UNNotificationCategoryOptionNone];
}

UNMutableNotificationContent *native_notice_content(NSArray<NSString *> *f, NSString *category) {
    UNMutableNotificationContent *content = [[UNMutableNotificationContent alloc] init];
    content.title = f[1];
    content.body = f[2];
    content.categoryIdentifier = category;
    if ([f[3] isEqualToString:@"default"]) content.sound = UNNotificationSound.defaultSound;
    else if (f[3].length > 0) content.sound = [UNNotificationSound soundNamed:f[3]];
    return content;
}

static void notice_failed(NSString *identifier, NSError *error, NSString *otherwise) {
    native_push_event('f', @[ identifier, error.localizedDescription ?: otherwise ]);
}

int32_t phux_native_notice_post(const uint8_t *encoded, uint64_t len) {
    @autoreleasepool {
        NSArray<NSString *> *f = native_split(encoded, len);
        if (f.count < 5 || f.count % 2 == 0) return NATIVE_ERR_INVALID_ARG;
        UNUserNotificationCenter *center = notice_center();
        if (center == nil) return NATIVE_ERR_UNSUPPORTED;
        UNNotificationCategory *category = native_notice_category(f);
        if (g_categories == nil) g_categories = [NSMutableDictionary dictionary];
        if (g_categories[category.identifier] == nil) {
            g_categories[category.identifier] = category;
            [center setNotificationCategories:[NSSet setWithArray:g_categories.allValues]];
        }
        UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:f[0]
                                                                              content:native_notice_content(f, category.identifier) trigger:nil];
        /* Asks the person the first time only. */
        [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionSound | UNAuthorizationOptionBadge
                              completionHandler:^(BOOL granted, NSError *error) {
            if (!granted) {
                notice_failed(request.identifier, error, @"notifications are not allowed");
                return;
            }
            [center addNotificationRequest:request withCompletionHandler:^(NSError *failed) {
                if (failed != nil) notice_failed(request.identifier, failed, @"");
            }];
        }];
        return NATIVE_OK;
    }
}

int32_t phux_native_notice_withdraw(const uint8_t *id, uint64_t len) {
    @autoreleasepool {
        NSArray<NSString *> *f = native_split(id, len);
        if (f.count != 1) return NATIVE_ERR_INVALID_ARG;
        UNUserNotificationCenter *center = notice_center();
        if (center == nil) return NATIVE_ERR_UNSUPPORTED;
        [center removePendingNotificationRequestsWithIdentifiers:f];
        [center removeDeliveredNotificationsWithIdentifiers:f];
        return NATIVE_OK;
    }
}

/* ---- File dialogs ---- */

static NSArray<UTType *> *choice_types(NSArray<NSString *> *extensions) {
    NSMutableArray<UTType *> *types = [NSMutableArray array];
    for (NSString *extension in extensions) {
        UTType *type = [UTType typeWithFilenameExtension:extension];
        if (type != nil) [types addObject:type];
    }
    return types;
}

/* The panel for a choice, not opened yet. */
NSSavePanel *native_choice_panel(NSArray<NSString *> *f) {
    NSSavePanel *panel = nil;
    if ([f[1] containsString:@"s"]) {
        panel = [NSSavePanel savePanel];
        if (f[5].length > 0) panel.nameFieldStringValue = f[5];
    } else {
        NSOpenPanel *open = [NSOpenPanel openPanel];
        open.canChooseDirectories = [f[1] containsString:@"d"];
        open.canChooseFiles = !open.canChooseDirectories;
        open.canCreateDirectories = open.canChooseDirectories;
        open.allowsMultipleSelection = [f[1] containsString:@"m"];
        panel = open;
    }
    /* Open panels show no title of their own since macOS 11. */
    panel.title = f[2];
    panel.message = f[2];
    if (f[3].length > 0) panel.prompt = f[3];
    if (f[4].length > 0) panel.directoryURL = [NSURL fileURLWithPath:f[4] isDirectory:YES];
    panel.allowedContentTypes = choice_types([f subarrayWithRange:NSMakeRange(6, f.count - 6)]);
    return panel;
}

static NSArray<NSURL *> *choice_urls(NSSavePanel *panel) {
    if ([panel isKindOfClass:[NSOpenPanel class]]) return ((NSOpenPanel *)panel).URLs;
    return panel.URL != nil ? @[ panel.URL ] : @[];
}

/* On macOS 26 the window under an open panel is not the key window again after it, and hears no key. */
static void choice_return_keys(NSWindow *window, NSWindow *panel) {
    __block id watch = [NSNotificationCenter.defaultCenter addObserverForName:NSWindowDidEndSheetNotification object:window
                                                                       queue:nil usingBlock:^(NSNotification *note) {
        (void)note;
        [NSNotificationCenter.defaultCenter removeObserver:watch];
        watch = nil;
        dispatch_async(dispatch_get_main_queue(), ^{
            NSWindow *key = NSApp.keyWindow;
            if (window.isVisible && (key == nil || key == panel)) [window makeKeyWindow];
        });
    }];
}

int32_t phux_native_choose(const uint8_t *encoded, uint64_t len) {
    if (![NSThread isMainThread]) return NATIVE_ERR_FAILED;
    if (NSApp == nil) return NATIVE_ERR_NO_APP;
    @autoreleasepool {
        NSArray<NSString *> *f = native_split(encoded, len);
        if (f.count < 6) return NATIVE_ERR_INVALID_ARG;
        NSSavePanel *panel = native_choice_panel(f);
        void (^chosen)(NSModalResponse) = ^(NSModalResponse response) {
            NSMutableArray<NSString *> *texts = [NSMutableArray arrayWithObject:f[0]];
            if (response == NSModalResponseOK) {
                for (NSURL *url in choice_urls(panel)) if (url.path.length > 0) [texts addObject:url.path];
            }
            native_push_event('c', texts);
        };
        NSWindow *window = NSApp.keyWindow ?: NSApp.mainWindow;
        if (window != nil && window.attachedSheet == nil) {
            choice_return_keys(window, panel);
            [panel beginSheetModalForWindow:window completionHandler:chosen];
        } else [panel beginWithCompletionHandler:chosen];
        return NATIVE_OK;
    }
}
