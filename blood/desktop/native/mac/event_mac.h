/* The event queue of app_mac.m, for the files beside it. */
#import "app_native.h"
#import <Foundation/Foundation.h>

@class NSMenu, NSWindow;

/* Any thread. Drops the event when a text has a NUL. */
void native_push_event(char kind, NSArray<NSString *> *texts);

/* The window that `ui` calls `window`. */
NSWindow *native_window_of(uint64_t window);

/* Brings the app to the front, and a window out of the Dock when none is to be seen. */
void native_come_forward(void);

/* The one menu of `encoded`, or nil when it is not made of that. Its commands bring the app to the front. */
NSMenu *native_outside_menu(const uint8_t *encoded, uint64_t len);

/* The texts of `encoded`, or nil when it is not made of them. */
NSArray<NSString *> *native_split(const uint8_t *encoded, uint64_t len);
