#import <WebKit/WebKit.h>
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

// Only compiled for the opt-in direct-distribution build. Look up the feature
// offered by this WebKit version without changing any persisted user defaults.
@protocol RTermWebKitFeature <NSObject>
@property (nonatomic, readonly) NSString *key;
@end

@interface WKPreferences (RTermHighRefresh)
+ (NSArray<id<RTermWebKitFeature>> *)_features;
- (void)_setEnabled:(BOOL)enabled forFeature:(id<RTermWebKitFeature>)feature;
@end

API_AVAILABLE(macos(14.0))
@interface RTermDisplayActivity : NSObject <WKScriptMessageHandler>
@end

@implementation RTermDisplayActivity {
    CADisplayLink *_link;
    NSTimer *_expiry;
    __weak NSWindow *_window;
}

- (void)stop {
    [_expiry invalidate];
    _expiry = nil;
    [_link invalidate];
    _link = nil;
    _window = nil;
}

- (void)tick:(CADisplayLink *)link {
    if (!_window.keyWindow || !(_window.occlusionState & NSWindowOcclusionStateVisible)) {
        [self stop];
    }
}

- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message {
    NSWindow *window = message.webView.window;
    if (!message.frameInfo.mainFrame || ![message.frameInfo.request.URL.host isEqualToString:@"127.0.0.1"] ||
        !window.keyWindow || !(window.occlusionState & NSWindowOcclusionStateVisible)) return;
    NSInteger rate = MIN(120, window.screen.maximumFramesPerSecond);
    if (rate <= 60) { [self stop]; return; }
    if (!_link || _window != window) {
        [self stop];
        _window = window;
        _link = [window displayLinkWithTarget:self selector:@selector(tick:)];
        [_link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    }
    _link.preferredFrameRateRange = CAFrameRateRangeMake(rate, rate, rate);
    [_expiry invalidate];
    _expiry = [NSTimer timerWithTimeInterval:1 repeats:NO block:^(NSTimer *timer) { (void)timer; [self stop]; }];
    [NSRunLoop.mainRunLoop addTimer:_expiry forMode:NSRunLoopCommonModes];
}
@end

void rterm_request_display_refresh(WKWebView *webView) {
    if ([NSWindow instancesRespondToSelector:@selector(displayLinkWithTarget:selector:)]) {
        // The selector check also works when the host was built with the older
        // macOS deployment target supported by Tauri.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunguarded-availability-new"
        [webView.configuration.userContentController addScriptMessageHandler:[RTermDisplayActivity new]
                                                                       name:@"rtermDisplayActivity"];
#pragma clang diagnostic pop
    }
    WKPreferences *preferences = webView.configuration.preferences;
    if (![WKPreferences respondsToSelector:@selector(_features)] ||
        ![preferences respondsToSelector:@selector(_setEnabled:forFeature:)]) {
        return;
    }
    for (id<RTermWebKitFeature> feature in [WKPreferences _features]) {
        if ([feature respondsToSelector:@selector(key)] &&
            [feature.key isEqualToString:@"PreferPageRenderingUpdatesNear60FPSEnabled"]) {
            [preferences _setEnabled:NO forFeature:feature];
            return;
        }
    }
}
