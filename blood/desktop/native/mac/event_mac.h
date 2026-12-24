/* The event queue of app_mac.m, for the files beside it. */
#import "app_native.h"
#import <Foundation/Foundation.h>

/* Any thread. Drops the event when a text has a NUL. */
void native_push_event(char kind, NSArray<NSString *> *texts);

/* The texts of `encoded`, or nil when it is not made of them. */
NSArray<NSString *> *native_split(const uint8_t *encoded, uint64_t len);
