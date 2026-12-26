/* Native tests of ask_mac.m: what it gives to the system. Nothing is shown: a program without a bundle has no
 * notifications, and a dialog would wait for a person. */
#import "event_mac.h"

#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#import <stdio.h>

NSArray<NSString *> *native_notice_answer(NSString *identifier, NSString *action, NSString *text);
UNNotificationCategory *native_notice_category(NSArray<NSString *> *f);
UNMutableNotificationContent *native_notice_content(NSArray<NSString *> *f, NSString *category);

static int g_failed = 0;
#define CHECK(cond) do { if (!(cond)) { g_failed++; fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #cond); } } while (0)
#define TEXTS(text) native_split((const uint8_t *)text, sizeof text)

static void check_notices(void) {
    CHECK(TEXTS("") != nil && native_split((const uint8_t *)"ab", 2) == nil && native_split(NULL, 0) == nil);
    NSArray<NSString *> *f = TEXTS("ask\0Title\0Body\0Send\0yes\0Approve\0no\0Deny");
    CHECK(f.count == 8);
    UNNotificationCategory *category = native_notice_category(f);
    CHECK(category.actions.count == 3 && [category.actions[0] isKindOfClass:[UNTextInputNotificationAction class]]);
    CHECK([category.actions[2].identifier isEqualToString:@"no"] && [category.actions[2].title isEqualToString:@"Deny"]);
    CHECK(category.actions[1].options == UNNotificationActionOptionNone);
    UNMutableNotificationContent *content = native_notice_content(f, category.identifier);
    CHECK([content.title isEqualToString:@"Title"] && [content.body isEqualToString:@"Body"]);
    CHECK([content.categoryIdentifier isEqualToString:category.identifier]);
    CHECK([native_notice_answer(@"a", UNNotificationDefaultActionIdentifier, nil) isEqualToArray:(@[ @"a", @"", @"" ])]);
    CHECK([native_notice_answer(@"a", @"reply", @"ls") isEqualToArray:(@[ @"a", @"reply", @"ls" ])]);
    CHECK(native_notice_answer(@"a", UNNotificationDismissActionIdentifier, nil) == nil);
    CHECK(phux_native_notice_post((const uint8_t *)"a\0b\0c\0", 7) == NATIVE_ERR_UNSUPPORTED);
    CHECK(phux_native_notice_post((const uint8_t *)"a\0b\0", 4) == NATIVE_ERR_INVALID_ARG);
}

static void check_dialogs(void) {
    CHECK(phux_native_choose((const uint8_t *)"a\0b\0c", 6) == NATIVE_ERR_NO_APP);
    [NSApplication sharedApplication];
    CHECK(phux_native_choose((const uint8_t *)"a\0b", 4) == NATIVE_ERR_INVALID_ARG);
}

int main(void) {
    @autoreleasepool {
        check_notices();
        check_dialogs();
        if (g_failed == 0) puts("ask_mac: ok");
        return g_failed != 0;
    }
}
