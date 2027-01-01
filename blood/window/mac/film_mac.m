/* One screen or window as a film: macOS says when something changed and hands over the pixels, already scaled (ARC only).
 * See window_mac.h. */
#import "window_mac.h"

#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <ImageIO/ImageIO.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <VideoToolbox/VideoToolbox.h>

/* How long macOS may take to say what there is, and to begin. */
static const int64_t ANSWERS_WITHIN = 5 * NSEC_PER_SEC;

@interface PhuxFilm : NSObject <SCStreamOutput, SCStreamDelegate>
@property(nonatomic) NSCondition *changes;
@property(nonatomic) SCStream *stream;
@property(nonatomic) uint64_t count;
@property(nonatomic) NSString *ended;
/* The newest one. macOS has few of them, so none is kept longer than needed. */
@property(nonatomic) id newest;
@end

@implementation PhuxFilm
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)type {
    (void)stream;
    /* One without pixels says that nothing changed. */
    CVImageBufferRef pixels = CMSampleBufferGetImageBuffer(sample);
    if (type != SCStreamOutputTypeScreen || pixels == NULL) return;
    [self.changes lock];
    self.count += 1;
    self.newest = (__bridge id)pixels;
    [self.changes broadcast];
    [self.changes unlock];
}
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    (void)stream;
    [self.changes lock];
    self.ended = error.localizedDescription ?: @"macOS ended it";
    [self.changes broadcast];
    [self.changes unlock];
}
@end

static SCShareableContent *content(NSString **why) {
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block SCShareableContent *found = nil;
    __block NSString *wrong = @"macOS shows no screen";
    [SCShareableContent getShareableContentWithCompletionHandler:^(SCShareableContent *all, NSError *error) {
        found = all;
        if (error != nil) wrong = error.localizedDescription;
        dispatch_semaphore_signal(done);
    }];
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, ANSWERS_WITHIN)) != 0) {
        *why = @"macOS does not answer about its screen";
        return nil;
    }
    *why = wrong;
    return found;
}

/* What macOS is to film, and how many pixels that has. */
static SCContentFilter *filter_of(int32_t is_window, uint32_t what, double *width, double *height, NSString **why) {
    SCShareableContent *all = content(why);
    if (all == nil) return nil;
    if (is_window) {
        for (SCWindow *one in all.windows) {
            if (one.windowID != what) continue;
            SCContentFilter *filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:one];
            double scale = MAX(1.0, (double)filter.pointPixelScale);
            *width = round(*width * scale), *height = round(*height * scale);
            return filter;
        }
        *why = @"there is no such window";
        return nil;
    }
    for (SCDisplay *one in all.displays) {
        if (one.displayID != what) continue;
        CGDisplayModeRef mode = CGDisplayCopyDisplayMode(what);
        *width = one.width, *height = one.height;
        if (mode != NULL && CGDisplayModeGetPixelWidth(mode) > 0 && CGDisplayModeGetPixelHeight(mode) > 0) *width = CGDisplayModeGetPixelWidth(mode), *height = CGDisplayModeGetPixelHeight(mode);
        if (mode != NULL) CGDisplayModeRelease(mode);
        return [[SCContentFilter alloc] initWithDisplay:one excludingWindows:@[]];
    }
    *why = @"there is no such screen, or it is asleep";
    return nil;
}

/* Even, as a JPEG has one colour for two pixels. */
static size_t side(double of, double by) { return (size_t)MAX(2.0, 2.0 * floor(of * by / 2.0)); }

/* Films a screen, or a window that is so large in points, until `phux_window_film_ends`. No picture is longer than `longest`.
 * This waits until macOS began. */
int64_t phux_window_film(int32_t is_window, uint32_t what, double width, double height, int32_t rate, double longest) {
    @autoreleasepool {
        /* A program without windows has no connection to the screen until it asks for something, and ScreenCaptureKit ends one
         * that has none. */
        (void)CGMainDisplayID();
        NSString *why = nil;
        SCContentFilter *filter = filter_of(is_window, what, &width, &height, &why);
        if (filter == nil) return window_says_no(why);
        double by = MIN(1.0, longest / MAX(1.0, MAX(width, height)));
        SCStreamConfiguration *how = [[SCStreamConfiguration alloc] init];
        how.width = side(width, by);
        how.height = side(height, by);
        how.minimumFrameInterval = CMTimeMake(1, MAX(1, rate));
        how.pixelFormat = kCVPixelFormatType_32BGRA;
        /* The newest one here, the one that is made into a file, and one to draw into. */
        how.queueDepth = 4;
        how.showsCursor = YES;
        /* Of a window nothing but itself, all of it: a place in the picture is one in the window. */
        how.ignoreShadowsSingleWindow = YES;
        how.ignoreGlobalClipSingleWindow = YES;
        how.includeChildWindows = NO;
        PhuxFilm *film = [[PhuxFilm alloc] init];
        film.changes = [[NSCondition alloc] init];
        film.stream = [[SCStream alloc] initWithFilter:filter configuration:how delegate:film];
        NSError *error = nil;
        dispatch_queue_t queue = dispatch_queue_create("sh.phux.screen", DISPATCH_QUEUE_SERIAL);
        if (![film.stream addStreamOutput:film type:SCStreamOutputTypeScreen sampleHandlerQueue:queue error:&error]) return window_says_no(error.localizedDescription);
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block NSError *wrong = nil;
        [film.stream startCaptureWithCompletionHandler:^(NSError *no) {
            wrong = no;
            dispatch_semaphore_signal(done);
        }];
        long late = dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, ANSWERS_WITHIN));
        if (late == 0 && wrong == nil) return (int64_t)(intptr_t)CFBridgingRetain(film);
        [film.stream stopCaptureWithCompletionHandler:nil];
        return window_says_no(late != 0 ? @"macOS does not answer about its screen" : wrong.localizedDescription);
    }
}

void phux_window_film_ends(int64_t handle) {
    @autoreleasepool {
        PhuxFilm *film = CFBridgingRelease((void *)(intptr_t)handle);
        [film.stream stopCaptureWithCompletionHandler:nil];
    }
}

/* The first picture after number `count`, which is then its own: 1, and 0 when nothing changed in time, and -1 when macOS ended
 * it. The newest one has all changes in it, so numbers are left out when nobody asked. */
int32_t phux_window_next(int64_t handle, uint64_t *count, uint32_t ms, int64_t *picture, uint32_t *width, uint32_t *height) {
    @autoreleasepool {
        PhuxFilm *film = (__bridge PhuxFilm *)(void *)(intptr_t)handle;
        NSDate *ends = [NSDate dateWithTimeIntervalSinceNow:ms / 1000.0];
        int32_t how = 0;
        [film.changes lock];
        while (how == 0) {
            if (film.newest != nil && film.count > *count) {
                CVPixelBufferRef pixels = (__bridge CVPixelBufferRef)film.newest;
                *count = film.count, *width = (uint32_t)CVPixelBufferGetWidth(pixels), *height = (uint32_t)CVPixelBufferGetHeight(pixels);
                *picture = (int64_t)(intptr_t)CFBridgingRetain(film.newest);
                how = 1;
            } else if (film.ended != nil) {
                how = -1;
            } else if (![film.changes waitUntilDate:ends]) {
                break;
            }
        }
        [film.changes unlock];
        return how;
    }
}

void phux_window_picture_ends(int64_t picture) { CFRelease((CFTypeRef)(void *)(intptr_t)picture); }

/* The picture as JPEG or PNG, with one pixel of `every` so many in both directions. */
int64_t phux_window_picture(int64_t picture, int32_t is_jpeg, double quality, uint32_t every) {
    @autoreleasepool {
        CVPixelBufferRef pixels = (CVPixelBufferRef)(void *)(intptr_t)picture;
        CGImageRef image = NULL;
        if (VTCreateCGImageFromCVPixelBuffer(pixels, NULL, &image) != noErr || image == NULL) return window_says_no(@"macOS could not make a picture of its screen");
        size_t long_side = MAX(CVPixelBufferGetWidth(pixels), CVPixelBufferGetHeight(pixels)), by = MAX(1, every);
        NSMutableData *data = [NSMutableData data];
        CGImageDestinationRef to = CGImageDestinationCreateWithData((CFMutableDataRef)data, is_jpeg ? CFSTR("public.jpeg") : CFSTR("public.png"), 1, NULL);
        BOOL is_written = NO;
        if (to != NULL) {
            NSDictionary *how = @{(id)kCGImageDestinationImageMaxPixelSize: @((long_side + by - 1) / by), (id)kCGImageDestinationLossyCompressionQuality: @(quality)};
            CGImageDestinationAddImage(to, image, (CFDictionaryRef)how);
            is_written = CGImageDestinationFinalize(to);
            CFRelease(to);
        }
        CGImageRelease(image);
        return is_written ? window_keeps(data) : window_says_no(@"macOS could not make a picture of its screen");
    }
}
