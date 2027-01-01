/* Native tests of app_mac.m: the menus it builds, their commands, opened URLs and Services. No window. */
#include "app_native.h"

#import <AppKit/AppKit.h>
#import <stdio.h>
#import <string.h>

static int g_failed = 0;
#define CHECK(cond) do { if (!(cond)) { g_failed++; fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #cond); } } while (0)

static int32_t set_menus(const char *text) {
    return phux_native_app_set_menus((const uint8_t *)text, strlen(text));
}

/* The oldest event with its NULs shown as '|', or "" when there is none. */
static NSString *take(void) {
    uint8_t buf[512];
    uint64_t len = phux_native_app_event_len();
    CHECK(phux_native_app_event_take(buf, len > 0 ? len - 1 : 0) == 0);
    CHECK(phux_native_app_event_take(buf, sizeof buf) == len);
    for (uint64_t i = 0; i < len; i++) if (buf[i] == 0) buf[i] = '|';
    return [[NSString alloc] initWithBytes:buf length:(NSUInteger)len encoding:NSUTF8StringEncoding];
}

/* The titles of a menu, '-' for a line. */
static NSString *titles(NSMenu *menu) {
    NSMutableArray *all = [NSMutableArray array];
    for (NSMenuItem *item in menu.itemArray) [all addObject:item.separatorItem ? @"-" : (item.submenu.title ?: item.title)];
    return [all componentsJoinedByString:@","];
}

static NSMenu *add_menu(NSMenu *bar, NSString *title, NSString *item) {
    NSMenuItem *top = [bar addItemWithTitle:title action:nil keyEquivalent:@""];
    top.submenu = [[NSMenu alloc] initWithTitle:title];
    [top.submenu addItemWithTitle:item action:@selector(terminate:) keyEquivalent:@""];
    return top.submenu;
}

static void check_menus(void) {
    CHECK(set_menus("0\x1fmenu\x1fShell\n") == NATIVE_ERR_NO_APP);
    NSMenu *bar = [[NSMenu alloc] init];
    NSMenu *own = add_menu(bar, @"App", @"Quit");
    NSMenu *view = add_menu(bar, @"View", @"Full");
    NSApp.mainMenu = bar;
    NSApp.windowsMenu = add_menu(bar, @"Window", @"Zoom");
    const char *menus =
        "0\x1fmenu\x1f\n1\x1f" "about\x1f" "1.2.3+blood.0123456\n1\x1fseparator\n1\x1fservices\n"
        "0\x1fmenu\x1fShell\n1\x1f" "command\x1fNew Tab\x1ftab.new\x1ft\x1f" "cr\n"
        "1\x1f" "command\x1fZoom\x1fpane.zoom\x1f" "enter\x1f" "csdx\n"
        "1\x1f" "command\x1fLast\x1ftab.last\x1f\x1f\n"
        "0\x1fmenu\x1fView\n1\x1f" "command\x1fSidebar\x1fview.sidebar\x1f\x1f" "c\n";
    for (int round = 0; round < 2; round++) {
        CHECK(set_menus(menus) == NATIVE_OK);
        CHECK([titles(bar) isEqualToString:@"App,View,Shell,Window"]);
        CHECK([titles(own) hasSuffix:@",-,Services,-,Quit"] && [titles(own) hasPrefix:@"About "]);
        CHECK([titles(view) isEqualToString:@"Sidebar,-,Full"]);
    }
    CHECK([own.itemArray[0].representedObject isEqualToString:@"1.2.3+blood.0123456"] && own.itemArray[0].target != nil);
    CHECK([NSApp.servicesMenu.title isEqualToString:@"Services"]);
    NSMenu *shell = bar.itemArray[2].submenu;
    CHECK([titles(shell) isEqualToString:@"New Tab,Zoom,Last"]);
    CHECK(shell.itemArray[0].tag == 1 && shell.itemArray[2].tag == 0);
    [shell performActionForItemAtIndex:0];
    CHECK([take() isEqualToString:@"mtab.new|"]);
    NSMenuItem *zoom = shell.itemArray[1];
    [zoom.menu update];
    CHECK(!zoom.enabled && zoom.state == NSControlStateValueOn && [zoom.keyEquivalent isEqualToString:@"\r"]);
    CHECK(zoom.keyEquivalentModifierMask == (NSEventModifierFlagCommand | NSEventModifierFlagShift));
    /* A malformed bar changes nothing. */
    CHECK(set_menus("1\x1fseparator\n") == NATIVE_ERR_INVALID_ARG);
    CHECK(set_menus("0\x1fmenu\x1f" "A\n1\x1fnonsense\n") == NATIVE_ERR_INVALID_ARG);
    CHECK(set_menus("0\x1fmenu\x1f" "A\n1\x1fmenu\x1f" "B\n") == NATIVE_ERR_INVALID_ARG);
    CHECK([titles(bar) isEqualToString:@"App,View,Shell,Window"]);
    CHECK(set_menus("") == NATIVE_OK);
    CHECK([titles(bar) isEqualToString:@"App,View,Window"] && [titles(own) isEqualToString:@"Quit"] && [titles(view) isEqualToString:@"Full"]);
    /* What the bar had with the same key is hidden until ours is gone. */
    NSMenuItem *full = view.itemArray[0];
    full.keyEquivalent = @"b";
    full.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    CHECK(set_menus("0\x1fmenu\x1f" "File\n1\x1f" "command\x1fSidebar\x1fview.sidebar\x1f" "b\x1f" "cs\n") == NATIVE_OK && !full.hidden);
    CHECK(set_menus("0\x1fmenu\x1f" "File\n1\x1f" "command\x1fSidebar\x1fview.sidebar\x1f" "b\x1f" "c\n") == NATIVE_OK && full.hidden);
    NSMenuItem *side = bar.itemArray[2].submenu.itemArray[0];
    CHECK([side.title isEqualToString:@"Sidebar"] && !side.hidden && [side.keyEquivalent isEqualToString:@"b"]);
    CHECK(set_menus("") == NATIVE_OK && !full.hidden && [full.keyEquivalent isEqualToString:@"b"]);
    CHECK(full.keyEquivalentModifierMask == NSEventModifierFlagCommand);
    /* The key of a command that the bar has an item for is the command's, and no other item of the bar keeps it. */
    NSMenuItem *quit = own.itemArray[0], *zoomed = NSApp.windowsMenu.itemArray[0];
    zoomed.action = @selector(performZoom:);
    quit.keyEquivalent = @"q";
    zoomed.keyEquivalent = @"m";
    full.action = @selector(copy:);
    for (int round = 0; round < 2; round++) {
        CHECK(set_menus("0\x1fmenu\x1f\n1\x1f" "system\x1fQuit\x1fterminate:\x1fm\x1f" "cs\n1\x1f" "system\x1f" "Copy\x1f" "copy:\x1f\x1f" "d\n") == NATIVE_OK);
        CHECK(!quit.hidden && [quit.keyEquivalent isEqualToString:@"m"] && full.hidden && full.keyEquivalent.length == 0);
        CHECK(quit.keyEquivalentModifierMask == (NSEventModifierFlagCommand | NSEventModifierFlagShift) && !zoomed.hidden);
    }
    CHECK(set_menus("0\x1fmenu\x1f\n1\x1f" "system\x1fQuit\x1fterminate:\x1fm\x1f" "c\n") == NATIVE_OK);
    CHECK([quit.keyEquivalent isEqualToString:@"m"] && zoomed.hidden && zoomed.keyEquivalent.length == 0);
    CHECK(set_menus("0\x1fmenu\x1f\n1\x1f" "system\x1fQuit\x1fterminate:\x1f\x1f\n") == NATIVE_OK);
    CHECK(!quit.hidden && quit.keyEquivalent.length == 0 && [zoomed.keyEquivalent isEqualToString:@"m"]);
    CHECK([titles(own) isEqualToString:@"Quit"] && set_menus("") == NATIVE_OK && !full.hidden && [full.keyEquivalent isEqualToString:@"b"]);
    CHECK([quit.keyEquivalent isEqualToString:@"q"] && quit.keyEquivalentModifierMask == NSEventModifierFlagCommand);
}

/* The menu of the Dock. A malformed one changes nothing. */
static void check_dock(void) {
    CHECK([NSApp.delegate applicationDockMenu:NSApp] == nil);
    const char *one = "0\x1fmenu\x1f\n1\x1f" "command\x1f" "work\x1fgo/1\x1f\x1fx\n1\x1fseparator\n1\x1f" "command\x1fNew Window\x1fnew-window\x1f\x1f\n";
    CHECK(phux_native_app_set_dock((const uint8_t *)one, strlen(one)) == NATIVE_OK);
    NSMenu *menu = [NSApp.delegate applicationDockMenu:NSApp];
    CHECK([titles(menu) isEqualToString:@"work,-,New Window"] && menu.itemArray[0].state == NSControlStateValueOn);
    [menu performActionForItemAtIndex:0];
    CHECK([take() isEqualToString:@"mgo/1|"]);
    const char *two = "0\x1fmenu\x1f" "A\n0\x1fmenu\x1f" "B\n";
    CHECK(phux_native_app_set_dock((const uint8_t *)two, strlen(two)) == NATIVE_ERR_INVALID_ARG);
    CHECK([NSApp.delegate applicationDockMenu:NSApp] == menu);
    CHECK(phux_native_app_set_dock(NULL, 0) == NATIVE_OK && [NSApp.delegate applicationDockMenu:NSApp] == nil);
}

static void open_urls(NSArray *urls) {
    [NSApp.delegate application:NSApp openURLs:urls];
}

@interface NSObject (BloodService)
- (void)phuxService:(NSPasteboard *)board userData:(NSString *)name error:(NSString * __autoreleasing *)error;
@end

@interface Delegate : NSObject <NSApplicationDelegate>
@end
@implementation Delegate
@end

static void check_opened(void) {
    static Delegate *delegate; /* NSApp holds it weakly */
    delegate = [[Delegate alloc] init];
    NSApp.delegate = delegate;
    [NSNotificationCenter.defaultCenter postNotificationName:NSApplicationWillFinishLaunchingNotification object:NSApp];
    open_urls(@[ [NSURL URLWithString:@"phux://session/1"], [NSURL fileURLWithPath:@"/tmp/a b"] ]);
    CHECK([take() isEqualToString:@"ophux://session/1|/tmp/a b|"]);
    open_urls(@[]);
    CHECK(take().length == 0);
    CHECK([NSApp.delegate applicationShouldHandleReopen:NSApp hasVisibleWindows:NO] && [take() isEqualToString:@"mfront|"]);
    NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
    [board clearContents];
    NSString *error = nil;
    [NSApp.servicesProvider phuxService:board userData:@"new-tab" error:&error];
    CHECK(error != nil && take().length == 0);
    [board writeObjects:@[ [NSURL fileURLWithPath:@"/usr" isDirectory:YES] ]];
    [NSApp.servicesProvider phuxService:board userData:@"new-tab" error:&error];
    CHECK([take() isEqualToString:@"snew-tab|/usr|"]);
    [board releaseGlobally];
    for (int i = 0; i < NATIVE_APP_EVENT_CAP + 1; i++) {
        open_urls(@[ [NSURL URLWithString:[NSString stringWithFormat:@"phux://%d", i]] ]);
    }
    CHECK([take() isEqualToString:@"ophux://1|"]);
}

int main(void) {
    @autoreleasepool {
        CHECK(set_menus("") == NATIVE_ERR_FAILED);
        [NSUserDefaults.standardUserDefaults removeVolatileDomainForName:NSArgumentDomain];
        phux_native_repeat_letters(1);
        CHECK([[NSUserDefaults.standardUserDefaults objectForKey:@"ApplePressAndHoldEnabled"] isEqual:@NO]);
        NSMutableDictionary *args = [NSMutableDictionary dictionary];
        args[@"ApplePressAndHoldEnabled"] = @NO;
        args[@"OtherArgument"] = @"keep";
        [NSUserDefaults.standardUserDefaults removeVolatileDomainForName:NSArgumentDomain];
        [NSUserDefaults.standardUserDefaults setVolatileDomain:args forName:NSArgumentDomain];
        phux_native_repeat_letters(0);
        CHECK([[NSUserDefaults.standardUserDefaults objectForKey:@"ApplePressAndHoldEnabled"] isEqual:@YES]);
        phux_native_repeat_letters(1);
        CHECK(phux_native_app_start() == NATIVE_OK && phux_native_app_start() == NATIVE_OK);
        CHECK([[NSUserDefaults.standardUserDefaults objectForKey:@"ApplePressAndHoldEnabled"] isEqual:@NO]);
        CHECK([[NSUserDefaults.standardUserDefaults stringForKey:@"OtherArgument"] isEqual:@"keep"]);
        check_menus();
        check_opened();
        while (phux_native_app_event_len() > 0) take();
        check_dock();
        if (g_failed == 0) printf("app_mac_tests=ok\n");
        return g_failed == 0 ? 0 : 1;
    }
}
