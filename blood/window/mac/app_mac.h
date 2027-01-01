/* What only window_mac.m and film_mac.m use of Apple's classes. See apple_mac.h. */
#pragma once

#import "apple_mac.h"

APPLE @interface NSURL : NSObject
+ (NSURL *)fileURLWithPath:(NSString *)path;
@end

APPLE @interface NSRunningApplication : NSObject
+ (instancetype)runningApplicationWithProcessIdentifier:(int32_t)pid;
- (BOOL)activateWithOptions:(NSUInteger)options;
- (BOOL)terminate;
@property(readonly) int32_t processIdentifier;
@end

APPLE @interface NSWorkspaceOpenConfiguration : NSObject
+ (instancetype)configuration;
@property BOOL createsNewApplicationInstance;
@property BOOL promptsUserIfNeeded;
@property(copy) NSArray *arguments;
@end

APPLE @interface NSWorkspace : NSObject
@property(class, readonly, strong) NSWorkspace *sharedWorkspace;
- (NSString *)fullPathForApplication:(NSString *)name;
- (void)openApplicationAtURL:(NSURL *)app configuration:(NSWorkspaceOpenConfiguration *)how completionHandler:(void (^)(NSRunningApplication *, NSError *))done;
- (void)openURLs:(NSArray *)files withApplicationAtURL:(NSURL *)app configuration:(NSWorkspaceOpenConfiguration *)how completionHandler:(void (^)(NSRunningApplication *, NSError *))done;
@end

APPLE @interface NSPasteboard : NSObject
@property(class, readonly, strong) NSPasteboard *generalPasteboard;
- (NSInteger)clearContents;
- (BOOL)setString:(NSString *)text forType:(NSString *)type;
- (NSString *)stringForType:(NSString *)type;
@end

APPLE @interface NSDate : NSObject
+ (instancetype)dateWithTimeIntervalSinceNow:(double)seconds;
@end

APPLE @interface NSCondition : NSObject
- (void)lock;
- (void)unlock;
- (void)broadcast;
- (BOOL)waitUntilDate:(NSDate *)until;
@end

APPLE @interface SCWindow : NSObject
@property(readonly) uint32_t windowID;
@end

APPLE @interface SCDisplay : NSObject
@property(readonly) uint32_t displayID;
@property(readonly) NSInteger width;
@property(readonly) NSInteger height;
@end

APPLE @interface SCShareableContent : NSObject
+ (void)getShareableContentWithCompletionHandler:(void (^)(SCShareableContent *, NSError *))done;
@property(readonly) NSArray<SCWindow *> *windows;
@property(readonly) NSArray<SCDisplay *> *displays;
@end

APPLE @interface SCContentFilter : NSObject
- (instancetype)initWithDesktopIndependentWindow:(SCWindow *)window;
- (instancetype)initWithDisplay:(SCDisplay *)display excludingWindows:(NSArray *)windows;
@property(readonly) float pointPixelScale;
@end

APPLE @interface SCStreamConfiguration : NSObject
@property size_t width;
@property size_t height;
@property CMTime minimumFrameInterval;
@property uint32_t pixelFormat;
@property NSInteger queueDepth;
@property BOOL showsCursor;
@property BOOL ignoreShadowsSingleWindow;
@property BOOL ignoreGlobalClipSingleWindow;
@property BOOL includeChildWindows;
@end

@class SCStream;
@protocol SCStreamOutput
@optional
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(NSInteger)type;
@end
@protocol SCStreamDelegate
@optional
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error;
@end

APPLE @interface SCStream : NSObject
- (instancetype)initWithFilter:(SCContentFilter *)filter configuration:(SCStreamConfiguration *)how delegate:(id)delegate;
- (BOOL)addStreamOutput:(id)output type:(NSInteger)type sampleHandlerQueue:(dispatch_queue_t)queue error:(NSError *__autoreleasing *)error;
- (void)startCaptureWithCompletionHandler:(void (^)(NSError *))done;
- (void)stopCaptureWithCompletionHandler:(void (^)(NSError *))done;
@end
