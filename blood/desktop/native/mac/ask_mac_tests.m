/* Native tests of ask_mac.m: what it gives to the system. Nothing is shown: a program without a bundle has no
 * notifications. */
#import "event_mac.h"

#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#import <stdio.h>

NSArray<NSString *> *native_notice_answer(NSString *identifier, NSString *action, NSString *text);
UNNotificationCategory *native_notice_category(NSArray<NSString *> *f);
UNMutableNotificationContent *native_notice_content(NSArray<NSString *> *f, NSString *category);
NSSavePanel *native_choice_panel(NSArray<NSString *> *f);

static int g_failed = 0;
#define CHECK(cond) do { if (!(cond)) { g_failed++; fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #cond); } } while (0)
#define TEXTS(text) native_split((const uint8_t *)text, sizeof text)

static void check_notices(void) {
    CHECK(TEXTS("") != nil && native_split((const uint8_t *)"ab", 2) == nil && native_split(NULL, 0) == nil);
    NSArray<NSString *> *f = TEXTS("ask\0Title\0Body\0default\0Send\0yes\0Approve\0no\0Deny");
    CHECK(f.count == 9);
    UNNotificationCategory *category = native_notice_category(f);
    CHECK(category.actions.count == 3 && [category.actions[0] isKindOfClass:[UNTextInputNotificationAction class]]);
    CHECK([category.actions[2].identifier isEqualToString:@"no"] && [category.actions[2].title isEqualToString:@"Deny"]);
    CHECK(category.actions[1].options == UNNotificationActionOptionNone);
    UNMutableNotificationContent *content = native_notice_content(f, category.identifier);
    CHECK([content.title isEqualToString:@"Title"] && [content.body isEqualToString:@"Body"] && content.sound != nil);
    CHECK([content.categoryIdentifier isEqualToString:category.identifier]);
    CHECK(native_notice_content(TEXTS("a\0b\0c\0\0"), @"").sound == nil);
    CHECK([native_notice_answer(@"a", UNNotificationDefaultActionIdentifier, nil) isEqualToArray:(@[ @"a", @"", @"" ])]);
    CHECK([native_notice_answer(@"a", @"reply", @"ls") isEqualToArray:(@[ @"a", @"reply", @"ls" ])]);
    CHECK(native_notice_answer(@"a", UNNotificationDismissActionIdentifier, nil) == nil);
    CHECK(phux_native_notice_post((const uint8_t *)"a\0b\0c\0\0", 8) == NATIVE_ERR_UNSUPPORTED);
    CHECK(phux_native_notice_post((const uint8_t *)"a\0b\0", 4) == NATIVE_ERR_INVALID_ARG);
}

static void check_dialogs(void) {
    CHECK(phux_native_choose((const uint8_t *)"a\0\0\0\0\0\0", 7) == NATIVE_ERR_NO_APP);
    [NSApplication sharedApplication];
    NSOpenPanel *open = (NSOpenPanel *)native_choice_panel(TEXTS("pic\0m\0Pick\0Use\0/tmp\0\0png\0jpg"));
    CHECK([open isKindOfClass:[NSOpenPanel class]] && open.allowsMultipleSelection && open.canChooseFiles && !open.canChooseDirectories);
    CHECK([open.prompt isEqualToString:@"Use"] && open.allowedContentTypes.count == 2);
    CHECK([open.directoryURL.path.lastPathComponent isEqualToString:@"tmp"]);
    NSOpenPanel *folder = (NSOpenPanel *)native_choice_panel(TEXTS("dir\0d\0\0\0\0"));
    CHECK(folder.canChooseDirectories && !folder.canChooseFiles && !folder.allowsMultipleSelection);
    NSSavePanel *save = native_choice_panel(TEXTS("out\0s\0Save\0\0\0a.txt"));
    CHECK(![save isKindOfClass:[NSOpenPanel class]] && [save.nameFieldStringValue isEqualToString:@"a.txt"]);
}

int main(void) {
    @autoreleasepool {
        check_notices();
        check_dialogs();
        if (g_failed == 0) puts("ask_mac: ok");
        return g_failed != 0;
    }
}
