/* The windows and screens of a Mac, for mac.blood (ARC only): calls of the system, and nothing decided here. */
#pragma once

#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

/* What is longer than a number is kept for the thread that asked, until it takes it. Gives how long it is. */
int64_t window_keeps(NSData *data);
/* The same with why something failed: below zero. */
int64_t window_says_no(NSString *why);
int64_t window_keeps_json(id object);
NSString *window_text(const uint8_t *bytes, uint64_t len);

/* A window as `phux_window_all` gives it. macOS has no name for one that both of its halves know. */
typedef struct {
    int32_t pid;
    double x, y, width, height;
} WindowAt;
