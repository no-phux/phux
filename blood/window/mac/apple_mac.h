/* What is used of Apple's frameworks, by its own names. `phux` is one program for everything, and a `phux ls` must not load
 * AppKit; so nothing here is linked. Only what holds a tile loads them, with `phux_window_loads`, and until then none of this
 * may be called. A class is looked up by its name when it is used, which `objc_runtime_visible` is for, and a function is in
 * `mac`. It also needs no SDK, so phux for a Mac is built on Linux too.
 *
 * A text is T("..."): a literal with @ would link Foundation, and so would an empty list. */
#pragma once

#include <dispatch/dispatch.h>
#include <math.h>
#include <objc/NSObject.h>
#include <stdbool.h>
#include <stdint.h>
#include <sys/param.h>

typedef unsigned short unichar;
#define T(text) [NSString stringWithUTF8String:text]

typedef struct { NSUInteger location, length; } NSRange;
typedef struct CGPoint { double x, y; } CGPoint;
typedef struct CGSize { double width, height; } CGSize;
typedef struct CGRect { CGPoint origin; CGSize size; } CGRect;
#pragma pack(push, 4)
typedef struct { int64_t value; int32_t timescale; uint32_t flags; int64_t epoch; } CMTime;
#pragma pack(pop)
typedef struct { unsigned long state; id __unsafe_unretained *itemsPtr; unsigned long *mutationsPtr; unsigned long extra[5]; } NSFastEnumerationState;

typedef const void *CFTypeRef;
typedef const struct __CFString *CFStringRef;
typedef const struct __CFArray *CFArrayRef;
typedef const struct __CFDictionary *CFDictionaryRef;
typedef struct __CFData *CFMutableDataRef;
typedef const struct __AXUIElement *AXUIElementRef;
typedef const struct __AXValue *AXValueRef;
typedef struct __CGEvent *CGEventRef;
typedef struct __CGEventSource *CGEventSourceRef;
typedef struct CGImage *CGImageRef;
typedef struct CGDisplayMode *CGDisplayModeRef;
typedef struct CGImageDestination *CGImageDestinationRef;
typedef struct opaqueCMSampleBuffer *CMSampleBufferRef;
typedef struct __CVBuffer *CVPixelBufferRef;

static inline CFTypeRef CFBridgingRetain(id one) { return (__bridge_retained CFTypeRef)one; }
static inline id CFBridgingRelease(CFTypeRef one) { return (__bridge_transfer id)one; }

enum { kCGWindowListOptionAll = 0, kCGWindowListOptionOnScreenOnly = 1, kCGWindowListExcludeDesktopElements = 16, kCGNullWindowID = 0 };
enum { kCGEventSourceStateHIDSystemState = 1, kCGHIDEventTap = 0, kCGScrollEventUnitPixel = 0, kCGErrorSuccess = 0 };
enum { kCGEventLeftMouseDown = 1, kCGEventLeftMouseUp, kCGEventRightMouseDown, kCGEventRightMouseUp, kCGEventMouseMoved, kCGEventLeftMouseDragged, kCGEventRightMouseDragged };
enum { kCGEventOtherMouseDown = 25, kCGEventOtherMouseUp, kCGEventOtherMouseDragged };
enum { kCGMouseEventClickState = 1, kCGMouseEventButtonNumber = 3 };
enum { kAXErrorSuccess = 0, kAXErrorInvalidUIElement = -25202, kAXValueTypeCGPoint = 1, kAXValueTypeCGSize = 2 };
enum { kCVPixelFormatType_32BGRA = 0x42475241, SCStreamOutputTypeScreen = 0, NSApplicationActivateIgnoringOtherApps = 2, NSUTF8StringEncoding = 4 };

/* What it gives, its name, and what it takes. */
#define CALLS(CALL) \
    CALL(void, CFRelease, CFTypeRef) \
    CALL(unsigned char, CFEqual, CFTypeRef, CFTypeRef) \
    CALL(unsigned long, CFGetTypeID, CFTypeRef) \
    CALL(unsigned long, CFBooleanGetTypeID, void) \
    CALL(bool, CGPreflightScreenCaptureAccess, void) \
    CALL(bool, CGRequestScreenCaptureAccess, void) \
    CALL(uint32_t, CGMainDisplayID, void) \
    CALL(uint32_t, CGDisplayIsAsleep, uint32_t) \
    CALL(int32_t, CGGetActiveDisplayList, uint32_t, uint32_t *, uint32_t *) \
    CALL(CGRect, CGDisplayBounds, uint32_t) \
    CALL(CGDisplayModeRef, CGDisplayCopyDisplayMode, uint32_t) \
    CALL(size_t, CGDisplayModeGetPixelWidth, CGDisplayModeRef) \
    CALL(size_t, CGDisplayModeGetPixelHeight, CGDisplayModeRef) \
    CALL(void, CGDisplayModeRelease, CGDisplayModeRef) \
    CALL(CFDictionaryRef, CGSessionCopyCurrentDictionary, void) \
    CALL(CFArrayRef, CGWindowListCopyWindowInfo, uint32_t, uint32_t) \
    CALL(bool, CGRectMakeWithDictionaryRepresentation, CFDictionaryRef, CGRect *) \
    CALL(CGEventSourceRef, CGEventSourceCreate, int32_t) \
    CALL(CGEventRef, CGEventCreateKeyboardEvent, CGEventSourceRef, uint16_t, bool) \
    CALL(CGEventRef, CGEventCreateMouseEvent, CGEventSourceRef, uint32_t, CGPoint, uint32_t) \
    CALL(CGEventRef, CGEventCreateScrollWheelEvent2, CGEventSourceRef, uint32_t, uint32_t, int32_t, int32_t, int32_t) \
    CALL(void, CGEventSetFlags, CGEventRef, uint64_t) \
    CALL(void, CGEventSetIntegerValueField, CGEventRef, uint32_t, int64_t) \
    CALL(void, CGEventKeyboardSetUnicodeString, CGEventRef, unsigned long, const unichar *) \
    CALL(void, CGEventPost, uint32_t, CGEventRef) \
    CALL(void, CGEventPostToPid, int32_t, CGEventRef) \
    CALL(void, CGImageRelease, CGImageRef) \
    CALL(CGImageDestinationRef, CGImageDestinationCreateWithData, CFMutableDataRef, CFStringRef, size_t, CFDictionaryRef) \
    CALL(void, CGImageDestinationAddImage, CGImageDestinationRef, CGImageRef, CFDictionaryRef) \
    CALL(bool, CGImageDestinationFinalize, CGImageDestinationRef) \
    CALL(CVPixelBufferRef, CMSampleBufferGetImageBuffer, CMSampleBufferRef) \
    CALL(size_t, CVPixelBufferGetWidth, CVPixelBufferRef) \
    CALL(size_t, CVPixelBufferGetHeight, CVPixelBufferRef) \
    CALL(int32_t, VTCreateCGImageFromCVPixelBuffer, CVPixelBufferRef, CFDictionaryRef, CGImageRef *) \
    CALL(unsigned char, AXIsProcessTrusted, void) \
    CALL(AXUIElementRef, AXUIElementCreateApplication, int32_t) \
    CALL(int32_t, AXUIElementCopyAttributeValue, AXUIElementRef, CFStringRef, CFTypeRef *) \
    CALL(int32_t, AXUIElementSetAttributeValue, AXUIElementRef, CFStringRef, CFTypeRef) \
    CALL(int32_t, AXUIElementPerformAction, AXUIElementRef, CFStringRef) \
    CALL(unsigned long, AXUIElementGetTypeID, void) \
    CALL(unsigned long, AXValueGetTypeID, void) \
    CALL(unsigned char, AXValueGetValue, AXValueRef, uint32_t, void *)

/* Names that the frameworks hold as values. */
#define NAMES(NAME) \
    NAME(kCGWindowAlpha) NAME(kCGWindowLayer) NAME(kCGWindowBounds) NAME(kCGWindowNumber) NAME(kCGWindowOwnerPID) \
    NAME(kCGWindowOwnerName) NAME(kCGWindowName) NAME(NSPasteboardTypeString) \
    NAME(kCGImageDestinationImageMaxPixelSize) NAME(kCGImageDestinationLossyCompressionQuality)

typedef struct {
#define CALL(gives, name, ...) gives (*name)(__VA_ARGS__);
#define NAME(name) __unsafe_unretained id name;
    CALLS(CALL) NAMES(NAME)
#undef CALL
#undef NAME
} Mac;
extern Mac mac;

#define APPLE __attribute__((objc_runtime_visible))

APPLE @interface NSString : NSObject
+ (instancetype)stringWithUTF8String:(const char *)text;
+ (instancetype)stringWithFormat:(NSString *)format, ...;
- (instancetype)initWithBytes:(const void *)bytes length:(NSUInteger)len encoding:(NSUInteger)encoding;
- (id)dataUsingEncoding:(NSUInteger)encoding;
- (void)getCharacters:(unichar *)out range:(NSRange)range;
- (BOOL)hasPrefix:(NSString *)text;
- (BOOL)isEqualToString:(NSString *)other;
- (id)componentsSeparatedByString:(NSString *)by;
@property(readonly) NSUInteger length;
@property(readonly) NSInteger integerValue;
@end

APPLE @interface NSNumber : NSObject
+ (NSNumber *)numberWithBool:(BOOL)value;
+ (NSNumber *)numberWithInt:(int)value;
+ (NSNumber *)numberWithLong:(long)value;
+ (NSNumber *)numberWithUnsignedLong:(unsigned long)value;
+ (NSNumber *)numberWithDouble:(double)value;
@property(readonly) BOOL boolValue;
@property(readonly) double doubleValue;
@property(readonly) NSInteger integerValue;
@property(readonly) unsigned int unsignedIntValue;
@property(readonly, copy) NSString *stringValue;
@end

APPLE @interface NSData : NSObject
+ (instancetype)data;
+ (instancetype)dataWithBytes:(const void *)bytes length:(NSUInteger)len;
- (void)getBytes:(void *)out length:(NSUInteger)len;
@property(readonly) NSUInteger length;
@end

APPLE @interface NSMutableData : NSData
@end

APPLE @interface NSArray<Of> : NSObject
+ (instancetype)array;
+ (instancetype)arrayWithObjects:(const id[])objects count:(NSUInteger)count;
- (Of)objectAtIndexedSubscript:(NSUInteger)at;
- (NSArray<Of> *)subarrayWithRange:(NSRange)range;
- (NSUInteger)countByEnumeratingWithState:(NSFastEnumerationState *)state objects:(id __unsafe_unretained[])out count:(NSUInteger)len;
@property(readonly) NSUInteger count;
@end

APPLE @interface NSMutableArray<Of> : NSArray<Of>
- (void)addObject:(Of)one;
@end

APPLE @interface NSDictionary : NSObject
+ (instancetype)dictionaryWithObjects:(const id[])objects forKeys:(const id[])keys count:(NSUInteger)count;
- (id)objectForKeyedSubscript:(id)key;
- (id)mutableCopy;
- (NSUInteger)countByEnumeratingWithState:(NSFastEnumerationState *)state objects:(id __unsafe_unretained[])out count:(NSUInteger)len;
@end

APPLE @interface NSMutableDictionary : NSDictionary
- (void)setObject:(id)object forKeyedSubscript:(id)key;
@end

APPLE @interface NSError : NSObject
@property(readonly, copy) NSString *localizedDescription;
@end

APPLE @interface NSJSONSerialization : NSObject
+ (NSData *)dataWithJSONObject:(id)object options:(NSUInteger)options error:(NSError *__autoreleasing *)error;
+ (id)JSONObjectWithData:(NSData *)data options:(NSUInteger)options error:(NSError *__autoreleasing *)error;
@end
