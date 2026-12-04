#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

// The bounded pulse allowance keeps the link dormant when rendering is idle.
@interface RTDisplayLink : NSObject
@property(nonatomic, weak) NSView *view;
@property(nonatomic, strong) CADisplayLink *link;
@property(nonatomic, assign) void *context;
@property(nonatomic, assign) void (*callback)(void *, double);
@property(nonatomic, assign) double configuredFPS;
@property(nonatomic, assign) unsigned maximumPulses;
@property(nonatomic, assign) unsigned remainingPulses;
@end

@implementation RTDisplayLink
- (void)tick:(CADisplayLink *)link {
    if (self.remainingPulses > 0) self.remainingPulses--;
    if (self.remainingPulses == 0) link.paused = YES;
    if (self.callback) self.callback(self.context, link.targetTimestamp);
}
@end

void *rt_display_link_create(void *rawView, void *context, void (*callback)(void *, double), unsigned pulseBudget) {
    if (@available(macOS 14.0, *)) {
        NSView *view = (__bridge NSView *)rawView;
        RTDisplayLink *driver = [RTDisplayLink new];
        driver.view = view;
        driver.context = context;
        driver.callback = callback;
        driver.maximumPulses = MAX(1, pulseBudget);
        driver.link = [view displayLinkWithTarget:driver selector:@selector(tick:)];
        if (!driver.link) return NULL;
        driver.link.paused = YES;
        [driver.link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
        return (__bridge_retained void *)driver;
    }
    return NULL;
}

bool rt_display_link_arm(void *raw, double fps) {
    RTDisplayLink *driver = (__bridge RTDisplayLink *)raw;
    NSWindow *window = driver.view.window;
    if (!window || !window.visible || window.miniaturized ||
        !(window.occlusionState & NSWindowOcclusionStateVisible)) return false;
    if (@available(macOS 14.0, *)) {
        if (driver.configuredFPS != fps) {
            float preferred = (float)MAX(1.0, MIN(fps, 240.0));
            driver.link.preferredFrameRateRange = CAFrameRateRangeMake(1, preferred, preferred);
            driver.configuredFPS = fps;
        }
        driver.remainingPulses = driver.maximumPulses;
        driver.link.paused = NO;
        return true;
    }
    return false;
}

bool rt_display_link_clock(void *raw, double *now, double *previous, double *target) {
    RTDisplayLink *driver = (__bridge RTDisplayLink *)raw;
    NSWindow *window = driver.view.window;
    if (!window || !window.visible || window.miniaturized ||
        !(window.occlusionState & NSWindowOcclusionStateVisible)) return false;
    if (@available(macOS 14.0, *)) {
        *now = CACurrentMediaTime();
        *previous = driver.link.timestamp;
        *target = driver.link.targetTimestamp;
        return *previous > 0 && *target > *previous;
    }
    return false;
}

void rt_display_link_pause(void *raw) {
    RTDisplayLink *driver = (__bridge RTDisplayLink *)raw;
    driver.remainingPulses = 0;
    driver.link.paused = YES;
}

void rt_display_link_destroy(void *raw) {
    RTDisplayLink *driver = (__bridge_transfer RTDisplayLink *)raw;
    driver.callback = NULL;
    [driver.link invalidate];
    driver.link = nil;
}
