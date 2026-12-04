#import <AppKit/AppKit.h>

// One controller per open toolbar popover. The terminal owns the search data
// and font/window actions; these controls only edit and display that state.
@interface RTWorkspacePopover : NSViewController <NSPopoverDelegate, NSSearchFieldDelegate>
@property(nonatomic, readonly) BOOL searching;
- (instancetype)initSearching:(BOOL)searching action:(void (^)(NSInteger, NSString *))action;
- (void)showAt:(NSButton *)anchor state:(NSDictionary *)state;
- (void)updateState:(NSDictionary *)state;
- (void)close;
@end
