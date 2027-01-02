/* What this Mac lets this very process do. Nothing here asks the person, and only the two frameworks that know are loaded, so it is
 * quick. A process hears the same answer for as long as it lives, so each question is for one that is started for it. */
#import "apple_mac.h"

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <unistd.h>

enum { GRANTED = 0, DENIED = 1, NOT_DETERMINED = 2, UNKNOWN = 3 };

/* What `said`, unless it is a no: then macOS knows more in a call of its own, when it has that. */
static int32_t known_better(int32_t said, const char *service) {
    if (said == GRANTED) return said;
    void *tcc = dlopen("/System/Library/PrivateFrameworks/TCC.framework/TCC", RTLD_LAZY);
    if (tcc == NULL) return said;
    int (*asks)(CFStringRef, CFDictionaryRef) = (int (*)(CFStringRef, CFDictionaryRef))dlsym(tcc, "TCCAccessPreflight");
    CFStringRef *name = (CFStringRef *)dlsym(tcc, service);
    if (asks == NULL || name == NULL) return said;
    int how = asks(*name, NULL);
    return how >= GRANTED && how <= NOT_DETERMINED ? how : said;
}

static int32_t says(const char *name, const char *service) {
    void *held = dlopen("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices", RTLD_LAZY | RTLD_GLOBAL);
    bool (*is)(void) = held == NULL ? NULL : (bool (*)(void))dlsym(RTLD_DEFAULT, name);
    return is == NULL ? UNKNOWN : known_better(is() ? GRANTED : DENIED, service);
}

static int32_t g_disk = UNKNOWN;

static void *opens(void *done) {
    int fd = open("/Library/Application Support/com.apple.TCC/TCC.db", O_RDONLY | O_CLOEXEC);
    g_disk = fd >= 0 ? GRANTED : errno == EPERM || errno == EACCES ? DENIED : UNKNOWN;
    if (fd >= 0) close(fd);
    dispatch_semaphore_signal((__bridge dispatch_semaphore_t)done);
    return NULL;
}

/* What guards a Mac can hold that file for as long as it likes. The other two are answered all the same. */
static int32_t disk(void) {
    static dispatch_semaphore_t done;
    done = dispatch_semaphore_create(0);
    pthread_t beside;
    if (pthread_create(&beside, NULL, opens, (__bridge void *)done) != 0) return UNKNOWN;
    pthread_detach(beside);
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC)) != 0) return UNKNOWN;
    return g_disk == UNKNOWN ? UNKNOWN : known_better(g_disk, "kTCCServiceSystemPolicyAllFiles");
}

/* 0: all files. 1: to see the screen. 2: to type and click. */
int32_t phux_window_allowed(int32_t what) {
    if (what == 0) return disk();
    if (what == 1) return says("CGPreflightScreenCaptureAccess", "kTCCServiceScreenCapture");
    return says("AXIsProcessTrusted", "kTCCServiceAccessibility");
}
