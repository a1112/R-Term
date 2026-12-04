#import "workspace_popover.h"

@interface RTWorkspacePopover ()
@property NSPopover *popover;
@property NSSearchField *query;
@property NSTextField *detail;
@property NSButton *fullscreen;
@property(copy) void (^action)(NSInteger, NSString *);
@end

@implementation RTWorkspacePopover
- (instancetype)initSearching:(BOOL)searching action:(void (^)(NSInteger, NSString *))action {
    if ((self = [super initWithNibName:nil bundle:nil])) {
        _searching = searching;
        _action = [action copy];
    }
    return self;
}
- (NSButton *)button:(NSString *)name tag:(NSInteger)tag frame:(NSRect)frame {
    NSButton *b = [NSButton buttonWithTitle:name target:self action:@selector(perform:)];
    b.bezelStyle = NSBezelStyleRounded;
    b.controlSize = NSControlSizeSmall;
    b.tag = tag; b.frame = frame;
    [self.view addSubview:b];
    return b;
}
- (NSTextField *)label:(NSString *)text frame:(NSRect)frame {
    NSTextField *f = [NSTextField labelWithString:text];
    f.font = [NSFont systemFontOfSize:13]; f.frame = frame;
    [self.view addSubview:f];
    return f;
}
- (void)loadView {
    self.view = [[NSView alloc] initWithFrame:NSMakeRect(0,0,self.searching ? 384 : 262,self.searching ? 50 : 134)];
    if (self.searching) {
        _query = [[NSSearchField alloc] initWithFrame:NSMakeRect(12,13,188,24)];
        _query.placeholderString = @"Search output";
        [_query setAccessibilityLabel:@"Search output"];
        _query.delegate = self;
        [self.view addSubview:_query];
        _detail = [self label:@"" frame:NSMakeRect(207,15,84,18)];
        _detail.font = [NSFont monospacedDigitSystemFontOfSize:11 weight:NSFontWeightRegular];
        _detail.textColor = NSColor.secondaryLabelColor;
        [[self button:@"↑" tag:11 frame:NSMakeRect(296,10,36,28)] setAccessibilityLabel:@"Previous match"];
        [[self button:@"↓" tag:12 frame:NSMakeRect(334,10,36,28)] setAccessibilityLabel:@"Next match"];
    } else {
        NSTextField *title = [self label:@"Terminal settings" frame:NSMakeRect(15,104,232,19)];
        title.font = [NSFont boldSystemFontOfSize:14];
        [self label:@"Font size" frame:NSMakeRect(15,69,81,19)];
        [[self button:@"−" tag:14 frame:NSMakeRect(112,65,34,25)] setAccessibilityLabel:@"Decrease font size"];
        _detail = [self label:@"" frame:NSMakeRect(149,69,60,18)];
        _detail.alignment = NSTextAlignmentCenter;
        [[self button:@"+" tag:15 frame:NSMakeRect(211,65,34,25)] setAccessibilityLabel:@"Increase font size"];
        NSBox *line = [[NSBox alloc] initWithFrame:NSMakeRect(15,56,232,1)];
        line.boxType = NSBoxSeparator; [self.view addSubview:line];
        [self button:@"New window" tag:16 frame:NSMakeRect(10,14,114,29)];
        _fullscreen = [self button:@"Full screen" tag:17 frame:NSMakeRect(129,14,122,29)];
    }
}
- (void)showAt:(NSButton *)anchor state:(NSDictionary *)state {
    NSPopover *p = [[NSPopover alloc] init];
    self.popover = p;
    p.behavior = NSPopoverBehaviorTransient;
    p.animates = NO;
    p.delegate = self;
    p.contentViewController = self;
    p.appearance = anchor.effectiveAppearance;
    p.contentSize = self.view.bounds.size;
    [self updateState:state];
    [p showRelativeToRect:anchor.bounds ofView:anchor preferredEdge:NSMinYEdge];
    if (self.query) [self.view.window makeFirstResponder:self.query];
}
- (void)updateState:(NSDictionary *)state {
    self.detail.stringValue = self.searching ? (state[@"matches"] ?: @"") : (state[@"fontSize"] ?: @"");
    self.fullscreen.title = [state[@"fullscreen"] boolValue] ? @"Exit full screen" : @"Enter full screen";
}
- (void)perform:(NSButton *)sender {
    self.action(sender.tag, @"");
    if (sender.tag == 16 || sender.tag == 17) [self close];
}
- (void)controlTextDidChange:(NSNotification *)note {
    if (note.object == self.query) self.action(10,self.query.stringValue);
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)view doCommandBySelector:(SEL)cmd {
    if (cmd == @selector(insertNewline:)) {
        self.action((NSEvent.modifierFlags & NSEventModifierFlagShift) ? 11 : 12,@"");
        return YES;
    }
    if (cmd == @selector(cancelOperation:)) { [self close]; return YES; }
    return NO;
}
- (void)close { [self.popover performClose:nil]; }
- (void)popoverDidClose:(NSNotification *)notification {
    self.popover.contentViewController = nil;
    self.popover = nil;
    self.action(self.searching ? 13 : 0, @"");
}
@end
