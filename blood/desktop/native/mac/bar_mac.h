/* What a menu bar loses while the app's menus are in it, and how it gets that back. A part of app_mac.m. */
#pragma once

#import <AppKit/AppKit.h>

/* What phux_native_app_set_menus added, to take away at the next one. */
static NSMutableArray<NSMenuItem *> *g_added = nil;
static NSMutableArray<NSMenuItem *> *g_hidden = nil;
static NSMutableArray<NSMenuItem *> *g_were = nil;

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
