/* The app's menus, opened links and files, and Services (ARC only). See ../app_native.h. */
#import "event_mac.h"

#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#import <pthread.h>
#import <stdbool.h>
#import <string.h>

#if !__has_feature(objc_arc)
#error "native/mac/app_mac.m must be compiled with -fobjc-arc"
#endif

/* ---- Events ---- */

static pthread_mutex_t g_events_mu = PTHREAD_MUTEX_INITIALIZER;
static NSMutableArray<NSData *> *g_events = nil;

/* A blocked blood_ui_poll returns for any event, and the app then looks at its own queue. */
static void app_wake(void) {
    if (NSApp == nil) return;
    NSEvent *wake = [NSEvent otherEventWithType:NSEventTypeApplicationDefined location:NSZeroPoint
                                  modifierFlags:0 timestamp:0 windowNumber:0 context:nil subtype:0 data1:0 data2:0];
    if (wake != nil) [NSApp postEvent:wake atStart:NO];
}

/* AppKit ends a wait about 60 ms late while a window is in front, but a strict timer is on time (anomalyco/blood#5332). */
void phux_native_wake_in(uint32_t ns) {
    static dispatch_source_t bell;
    if (bell == nil) {
        bell = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, DISPATCH_TIMER_STRICT, dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0));
        dispatch_source_set_event_handler(bell, ^{ app_wake(); });
        dispatch_resume(bell);
    }
    dispatch_source_set_timer(bell, dispatch_time(DISPATCH_TIME_NOW, ns), DISPATCH_TIME_FOREVER, 0);
}

void native_push_event(char kind, NSArray<NSString *> *texts) {
    NSMutableData *d = [NSMutableData dataWithBytes:&kind length:1];
    for (NSString *text in texts) {
        NSData *utf8 = [text dataUsingEncoding:NSUTF8StringEncoding];
        if (utf8 == nil || memchr(utf8.bytes, 0, utf8.length) != NULL) return;
        [d appendData:utf8];
        [d appendBytes:"" length:1];
    }
    pthread_mutex_lock(&g_events_mu);
    if (g_events == nil) g_events = [NSMutableArray array];
    if (g_events.count >= NATIVE_APP_EVENT_CAP) [g_events removeObjectAtIndex:0];
    [g_events addObject:d];
    pthread_mutex_unlock(&g_events_mu);
    app_wake();
}

NSArray<NSString *> *native_split(const uint8_t *encoded, uint64_t len) {
    if (encoded == NULL || len == 0 || len > NATIVE_MAX_INPUT_BYTES || encoded[len - 1] != 0) return nil;
    NSString *text = [[NSString alloc] initWithBytes:encoded length:(NSUInteger)len - 1 encoding:NSUTF8StringEncoding];
    return [text componentsSeparatedByString:@"\0"];
}

int32_t phux_native_app_wake_fd(void) { return -1; }

uint64_t phux_native_app_event_len(void) {
    pthread_mutex_lock(&g_events_mu);
    uint64_t len = (uint64_t)g_events.firstObject.length;
    pthread_mutex_unlock(&g_events_mu);
    return len;
}

uint64_t phux_native_app_event_take(uint8_t *out, uint64_t cap) {
    pthread_mutex_lock(&g_events_mu);
    NSData *head = g_events.firstObject;
    uint64_t len = (uint64_t)head.length;
    bool fits = head != nil && out != NULL && len <= cap;
    if (fits) {
        memcpy(out, head.bytes, (size_t)len);
        [g_events removeObjectAtIndex:0];
    }
    pthread_mutex_unlock(&g_events_mu);
    return fits ? len : 0;
}

/* ---- Opened links and files, and Services ---- */

static NSArray<NSString *> *app_url_texts(NSArray<NSURL *> *urls) {
    NSMutableArray<NSString *> *texts = [NSMutableArray array];
    for (NSURL *url in urls) {
        /* A file reference URL names a file by its number, not by its path. */
        NSURL *plain = url.isFileURL ? url.filePathURL : url;
        NSString *text = plain.isFileURL ? plain.path : plain.absoluteString;
        if (text.length > 0) [texts addObject:text];
    }
    return texts;
}

/* -[NSApplicationDelegate application:openURLs:] */
static void app_opened(id self, SEL _cmd, NSApplication *app, NSArray<NSURL *> *urls) {
    (void)self; (void)_cmd; (void)app;
    NSArray<NSString *> *texts = app_url_texts(urls);
    if (texts.count > 0) native_push_event('o', texts);
}

/* The menu of the picture in the Dock. */
static NSMenu *g_dock = nil;

/* -[NSApplicationDelegate applicationDockMenu:] */
static NSMenu *app_dock_menu(id self, SEL _cmd, NSApplication *app) {
    (void)self; (void)_cmd; (void)app;
    return g_dock;
}

/* -[NSApplicationDelegate applicationShouldHandleReopen:hasVisibleWindows:], a click on the picture in the Dock. The
 * quick terminal does not count as a window here, so the app looks itself whether one is hidden. */
static BOOL (*g_reopen)(id, SEL, NSApplication *, BOOL) = NULL;
static BOOL app_reopen(id self, SEL _cmd, NSApplication *app, BOOL visible) {
    native_push_event('m', @[ @"front" ]);
    return g_reopen == NULL ? YES : g_reopen(self, _cmd, app, visible);
}

/* AppKit gives the keyboard to no other window when one closes in the middle of a turn of `ui`'s own loop
 * (anomalyco/blood#6240), nor on macOS 26 after an open panel. The next one from the front gets it. */
static void app_pass_key(void) {
    NSWindow *key = NSApp.keyWindow;
    bool over = [key isKindOfClass:[NSSavePanel class]] && key.sheetParent == nil;
    if (!NSApp.isActive || (key.isVisible && !over)) return;
    for (NSWindow *window in NSApp.orderedWindows) {
        if (!window.isVisible || window.isMiniaturized || !window.canBecomeMainWindow || window == key) continue;
        [window makeKeyAndOrderFront:nil];
        return;
    }
}

@interface PhuxNativeApp : NSObject
@end

@implementation PhuxNativeApp
/* AppKit does not bring links to a method that the delegate got this late, only files. */
- (void)openLink:(NSAppleEventDescriptor *)event withReply:(NSAppleEventDescriptor *)reply {
    (void)reply;
    NSString *text = [event paramDescriptorForKeyword:keyDirectObject].stringValue;
    if (text.length > 0) native_push_event('o', @[ text ]);
}
/* `ui` makes the app and its delegate with the first window, just before AppKit hands over what the app
 * was started with. A delegate is asked for its methods when it is set, so it is set again. */
- (void)willLaunch:(NSNotification *)note {
    (void)note;
    [NSAppleEventManager.sharedAppleEventManager setEventHandler:self andSelector:@selector(openLink:withReply:)
                                                   forEventClass:kInternetEventClass andEventID:kAEGetURL];
    id<NSApplicationDelegate> delegate = NSApp.delegate;
    if (delegate == nil || !class_addMethod([delegate class], @selector(application:openURLs:), (IMP)app_opened, "v@:@@")) return;
    class_addMethod([delegate class], @selector(applicationDockMenu:), (IMP)app_dock_menu, "@@:@");
    SEL reopen = @selector(applicationShouldHandleReopen:hasVisibleWindows:);
    g_reopen = (BOOL (*)(id, SEL, NSApplication *, BOOL))class_getMethodImplementation([delegate class], reopen);
    if (![delegate respondsToSelector:reopen]) g_reopen = NULL;
    class_replaceMethod([delegate class], reopen, (IMP)app_reopen, "c@:@c");
    NSApp.delegate = nil;
    NSApp.delegate = delegate;
}

- (void)windowGoes:(NSNotification *)note {
    (void)note;
    dispatch_async(dispatch_get_main_queue(), ^{ app_pass_key(); });
}

/* The tag says that a command goes on while its key is held. */
- (void)menuCommand:(NSMenuItem *)item {
    NSEvent *event = NSApp.currentEvent;
    if (item.tag == 0 && event.type == NSEventTypeKeyDown && event.isARepeat) return;
    if ([item.representedObject isKindOfClass:[NSString class]]) native_push_event('m', @[ item.representedObject ]);
}

/* A command that was picked while another app may be in front. */
- (void)outsideCommand:(NSMenuItem *)item {
    native_come_forward();
    [self menuCommand:item];
}

/* Entries of NSServices name this with NSMessage `phuxService`. */
- (void)phuxService:(NSPasteboard *)board userData:(NSString *)name error:(NSString * __autoreleasing *)error {
    NSArray<NSURL *> *urls = [board readObjectsForClasses:@[ [NSURL class] ] options:nil];
    NSArray<NSString *> *texts = app_url_texts(urls);
    if (texts.count == 0) {
        if (error != NULL) *error = @"There is no file or folder in the selection.";
        return;
    }
    native_push_event('s', [@[ name ?: @"" ] arrayByAddingObjectsFromArray:texts]);
}
@end

static PhuxNativeApp *g_app = nil;

void phux_native_repeat_letters(int32_t repeat) {
    // AppKit reads this before the first window. The volatile argument domain
    // takes precedence over global defaults without writing outside desktop.toml.
    @autoreleasepool {
        NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
        NSMutableDictionary *args = [[defaults volatileDomainForName:NSArgumentDomain] mutableCopy] ?: [NSMutableDictionary dictionary];
        args[@"ApplePressAndHoldEnabled"] = @(repeat == 0);
        [defaults removeVolatileDomainForName:NSArgumentDomain];
        [defaults setVolatileDomain:args forName:NSArgumentDomain];
    }
}

int32_t phux_native_app_start(void) {
    if (![NSThread isMainThread]) return NATIVE_ERR_FAILED;
    if (g_app != nil) return NATIVE_OK;
    @autoreleasepool {
        g_app = [[PhuxNativeApp alloc] init];
        [NSNotificationCenter.defaultCenter addObserver:g_app selector:@selector(willLaunch:)
                                                   name:NSApplicationWillFinishLaunchingNotification object:nil];
        for (NSNotificationName gone in @[ NSWindowWillCloseNotification, NSWindowDidEndSheetNotification ]) {
            [NSNotificationCenter.defaultCenter addObserver:g_app selector:@selector(windowGoes:) name:gone object:nil];
        }
        [[NSApplication sharedApplication] setServicesProvider:g_app];
        return NATIVE_OK;
    }
}

/* ---- Menus ---- */

/* What phux_native_app_set_menus added, to take away at the next one. */
static NSMutableArray<NSMenuItem *> *g_added = nil;
static NSMutableArray<NSMenuItem *> *g_hidden = nil;
static NSMutableArray<NSMenuItem *> *g_were = nil;

static NSString *app_key_equivalent(NSString *key) {
    static NSDictionary<NSString *, NSNumber *> *named = nil;
    if (named == nil) {
        named = @{
            @"left": @(NSLeftArrowFunctionKey), @"right": @(NSRightArrowFunctionKey),
            @"up": @(NSUpArrowFunctionKey), @"down": @(NSDownArrowFunctionKey),
            @"enter": @(NSCarriageReturnCharacter), @"tab": @(NSTabCharacter),
            @"escape": @0x1B, @"backspace": @(NSBackspaceCharacter), @"space": @0x20,
        };
    }
    unichar ch = named[key].unsignedShortValue;
    return ch == 0 ? key : [NSString stringWithCharacters:&ch length:1];
}

/* An uppercase key would mean Shift to AppKit, whatever the mask says. */
static NSMenuItem *app_command_item(NSArray<NSString *> *f) {
    bool (^has)(NSString *) = ^bool(NSString *flag) { return [f[5] containsString:flag]; };
    NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:f[2] action:@selector(menuCommand:)
                                           keyEquivalent:app_key_equivalent(f[4].lowercaseString)];
    NSEventModifierFlags mask = 0;
    if (has(@"c")) mask |= NSEventModifierFlagCommand;
    if (has(@"s")) mask |= NSEventModifierFlagShift;
    if (has(@"o")) mask |= NSEventModifierFlagOption;
    if (has(@"t")) mask |= NSEventModifierFlagControl;
    item.keyEquivalentModifierMask = mask;
    item.state = has(@"x") ? NSControlStateValueOn : NSControlStateValueOff;
    item.representedObject = f[3];
    item.tag = has(@"r") ? 1 : 0;
    /* An item without a target stays disabled. */
    if (!has(@"d")) item.target = g_app;
    return item;
}

static NSMenuItem *app_submenu_item(NSString *title) {
    NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:title action:nil keyEquivalent:@""];
    item.submenu = [[NSMenu alloc] initWithTitle:title];
    return item;
}

static NSMenuItem *app_about_item(void) {
    NSString *name = NSRunningApplication.currentApplication.localizedName ?: NSProcessInfo.processInfo.processName;
    return [[NSMenuItem alloc] initWithTitle:[@"About " stringByAppendingString:name]
                                      action:@selector(orderFrontStandardAboutPanel:) keyEquivalent:@""];
}

/* The item of one line, or nil when the line is malformed. */
static NSMenuItem *app_menu_item(NSArray<NSString *> *f) {
    NSString *kind = f.count > 1 ? f[1] : @"";
    if ([kind isEqualToString:@"command"]) return f.count == 6 ? app_command_item(f) : nil;
    if ([kind isEqualToString:@"menu"]) return f.count == 3 ? app_submenu_item(f[2]) : nil;
    if ([kind isEqualToString:@"separator"]) return [NSMenuItem separatorItem];
    if ([kind isEqualToString:@"about"]) return app_about_item();
    if ([kind isEqualToString:@"services"]) return app_submenu_item(@"Services");
    return nil;
}

/* The menus with their items; nil when any line is malformed. */
static NSArray<NSMenuItem *> *app_parse_menus(NSString *text, NSMenu * __strong *services, NSMutableArray *system) {
    NSMutableArray<NSMenuItem *> *top = [NSMutableArray array];
    for (NSString *line in [text componentsSeparatedByString:@"\n"]) {
        if (line.length == 0) continue;
        NSArray<NSString *> *f = [line componentsSeparatedByString:@"\x1f"];
        bool menu = [f[0] isEqualToString:@"0"];
        if (f.count == 6 && [f[1] isEqualToString:@"system"]) { [system addObject:app_command_item(f)]; continue; }
        NSMenuItem *item = app_menu_item(f);
        if (item == nil || menu != [f[1] isEqualToString:@"menu"] || (!menu && top.count == 0)) return nil;
        if (menu) [top addObject:item];
        else [top.lastObject.submenu addItem:item];
        if ([f[1] isEqualToString:@"services"]) *services = item.submenu;
    }
    return top;
}

/* The menu of the bar that has this title. The app's own is the first, and is named by "". */
static NSMenu *app_existing_menu(NSMenu *bar, NSString *title) {
    if (title.length == 0) return bar.itemArray.firstObject.submenu;
    for (NSMenuItem *item in bar.itemArray) {
        if (item != bar.itemArray.firstObject && [item.submenu.title isEqualToString:title]) return item.submenu;
    }
    return nil;
}

static void app_insert(NSMenu *menu, NSMenuItem *item, NSInteger at) {
    [menu insertItem:item atIndex:at];
    [g_added addObject:item];
}

/* Puts the items of `from` before those `menu` has, with a line between. */
static void app_extend_menu(NSMenu *menu, NSMenu *from) {
    NSArray<NSMenuItem *> *items = [from.itemArray copy];
    [from removeAllItems];
    if (items.count == 0) return;
    if (menu.numberOfItems > 0) app_insert(menu, [NSMenuItem separatorItem], 0);
    NSInteger at = 0;
    for (NSMenuItem *item in items) app_insert(menu, item, at++);
}

/* A menu of the app's own stands left of Window, where a Mac user looks for it. */
static void app_add_menu(NSMenu *bar, NSMenuItem *item) {
    NSMenu *existing = app_existing_menu(bar, item.submenu.title);
    if (existing != nil) {
        app_extend_menu(existing, item.submenu);
        return;
    }
    NSInteger window = NSApp.windowsMenu != nil ? [bar indexOfItemWithSubmenu:NSApp.windowsMenu] : -1;
    app_insert(bar, item, window >= 0 ? window : bar.numberOfItems);
}

static void app_take_key(NSMenuItem *item) {
    [g_hidden addObject:item];
    [g_were addObject:[item copy]];
    item.keyEquivalent = @"";
}

/* Gives the bar's item with the action of `ours` the key of `ours`, or hides it when `ours` has no target. */
static void app_change_system(NSMenu *menu, NSMenuItem *ours) {
    for (NSMenuItem *item in menu.itemArray) {
        app_change_system(item.submenu, ours);
        if (item.action != NSSelectorFromString(ours.representedObject)) continue;
        app_take_key(item);
        item.hidden = ours.target == nil;
        item.keyEquivalentModifierMask = ours.keyEquivalentModifierMask;
        item.keyEquivalent = ours.keyEquivalent;
    }
}

/* Hides what the bar has with the key of an item of ours, and takes its key: AppKit empties the key of an item
   that is added while another one has it. */
static void app_hide_same_key(NSMenu *menu, NSMenuItem *ours) {
    for (NSMenuItem *item in menu.itemArray) {
        app_hide_same_key(item.submenu, ours);
        if (item.hidden || item.keyEquivalent.length == 0 || [g_hidden containsObject:item]) continue;
        if (![item.keyEquivalent isEqualToString:ours.keyEquivalent] || item.keyEquivalentModifierMask != ours.keyEquivalentModifierMask) continue;
        item.hidden = YES;
        app_take_key(item);
    }
}

static void app_hide_replaced(NSMenu *bar, NSArray<NSMenuItem *> *ours) {
    for (NSMenuItem *item in ours) {
        if (item.submenu != nil) app_hide_replaced(bar, item.submenu.itemArray);
        else app_hide_same_key(bar, item);
    }
}

/* Undoes the last call. */
static void app_reset_menus(void) {
    for (NSMenuItem *item in g_added) [item.menu removeItem:item];
    for (NSUInteger i = 0; i < g_hidden.count; i++) {
        g_hidden[i].keyEquivalent = g_were[i].keyEquivalent;
        g_hidden[i].keyEquivalentModifierMask = g_were[i].keyEquivalentModifierMask;
        g_hidden[i].hidden = NO;
    }
    g_added = [NSMutableArray array];
    g_hidden = [NSMutableArray array];
    g_were = [NSMutableArray array];
}

int32_t phux_native_app_set_menus(const uint8_t *encoded, uint64_t len) {
    if (![NSThread isMainThread] || g_app == nil) return NATIVE_ERR_FAILED;
    NSMenu *bar = NSApp.mainMenu;
    if (bar == nil) return NATIVE_ERR_NO_APP;
    if (len > NATIVE_MAX_INPUT_BYTES || (encoded == NULL && len > 0)) return NATIVE_ERR_INVALID_ARG;
    @autoreleasepool {
        NSString *text = len == 0 ? @"" : [[NSString alloc] initWithBytes:encoded length:(NSUInteger)len encoding:NSUTF8StringEncoding];
        NSMenu *services = nil;
        NSMutableArray *system = [NSMutableArray array];
        NSArray<NSMenuItem *> *menus = text == nil ? nil : app_parse_menus(text, &services, system);
        if (menus == nil) return NATIVE_ERR_INVALID_ARG;
        app_reset_menus();
        for (NSMenuItem *item in system) app_change_system(bar, item);
        app_hide_replaced(bar, [system arrayByAddingObjectsFromArray:menus]);
        for (NSMenuItem *item in menus) app_add_menu(bar, item);
        NSApp.servicesMenu = services;
        return NATIVE_OK;
    }
}

/* ---- Outside of the windows ---- */

void native_come_forward(void) {
    [NSApp unhide:nil];
    bool seen = false;
    NSWindow *away = nil;
    for (NSWindow *window in NSApp.windows) {
        /* The icon in the menu bar has a window too, without a title. */
        if (!(window.styleMask & NSWindowStyleMaskTitled)) continue;
        if (window.isMiniaturized) away = window;
        else if (window.isVisible) seen = true;
    }
    if (!seen) [away deminiaturize:nil];
    /* `activate` waits for the app in front to give way, which it does not do for a menu. */
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    [NSApp activateIgnoringOtherApps:YES];
#pragma clang diagnostic pop
}

static void app_mark_outside(NSMenu *menu) {
    for (NSMenuItem *item in menu.itemArray) {
        if (item.action == @selector(menuCommand:)) item.action = @selector(outsideCommand:);
    }
}

NSMenu *native_outside_menu(const uint8_t *encoded, uint64_t len) {
    if (encoded == NULL || len > NATIVE_MAX_INPUT_BYTES) return nil;
    NSString *text = [[NSString alloc] initWithBytes:encoded length:(NSUInteger)len encoding:NSUTF8StringEncoding];
    NSMenu *services = nil;
    NSArray<NSMenuItem *> *menus = text == nil ? nil : app_parse_menus(text, &services, nil);
    if (menus.count != 1) return nil;
    NSMenu *menu = menus[0].submenu;
    app_mark_outside(menu);
    return menu;
}

int32_t phux_native_app_set_dock(const uint8_t *encoded, uint64_t len) {
    if (![NSThread isMainThread] || g_app == nil) return NATIVE_ERR_FAILED;
    @autoreleasepool {
        NSMenu *menu = len == 0 ? nil : native_outside_menu(encoded, len);
        if (menu == nil && len > 0) return NATIVE_ERR_INVALID_ARG;
        g_dock = menu;
        return NATIVE_OK;
    }
}
