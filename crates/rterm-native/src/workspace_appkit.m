// AppKit chrome for the native Rust terminal. The winit view remains the
// rendering surface and first responder for all terminal keyboard/mouse input.
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import "workspace_popover.h"

static NSColor *color(unsigned rgb) {
    return [NSColor colorWithSRGBRed:((rgb >> 16) & 255)/255.0 green:((rgb >> 8) & 255)/255.0
                                blue:(rgb & 255)/255.0 alpha:1];
}

@interface RTPanel : NSView
@property BOOL draggable;
@end
@implementation RTPanel
- (BOOL)isFlipped { return YES; }
- (BOOL)mouseDownCanMoveWindow { return self.draggable; }
- (void)mouseDown:(NSEvent *)event {
    if (self.draggable) [self.window performWindowDragWithEvent:event];
    else [super mouseDown:event];
}
@end

@interface RTWorkspace : NSView <NSTextFieldDelegate>
@property(nonatomic, weak) NSView *terminal;
@property RTPanel *rail, *header, *footer, *list, *commandBox;
@property NSView *railLine, *headerLine, *footerLine, *statusLine, *shellLine, *splitStart, *splitEnd, *statusDot;
@property RTWorkspacePopover *popover;
@property NSDictionary *state;
@property CAGradientLayer *railGradient;
- (void)closePopover;
@property NSScrollView *scroll;
@property NSTextField *brand, *sessions, *titleLabel, *shell, *command, *mark, *status, *metrics;
@property NSButton *add, *run;
@property NSArray<NSButton *> *tools;
@property NSArray<NSDictionary *> *tabs;
@property NSNumber *active;
@property NSMutableArray<NSArray *> *pending;
@property NSArray *lastEvent;
@property CGFloat railWidth, headerHeight, footerHeight;
@end

static RTPanel *panel(NSView *parent, unsigned rgb) {
    RTPanel *v = [[RTPanel alloc] init];
    v.wantsLayer = YES;
    v.layer.backgroundColor = color(rgb).CGColor;
    [parent addSubview:v];
    return v;
}
static NSTextField *label(NSView *parent, NSString *text, CGFloat size, BOOL mono, unsigned rgb) {
    NSTextField *f = [NSTextField labelWithString:text];
    f.font = mono ? [NSFont monospacedSystemFontOfSize:size weight:NSFontWeightRegular]
                  : [NSFont systemFontOfSize:size weight:NSFontWeightSemibold];
    f.textColor = color(rgb);
    f.lineBreakMode = NSLineBreakByTruncatingTail;
    f.maximumNumberOfLines = 1;
    [parent addSubview:f];
    return f;
}
// Tags are the typed action discriminants in macos_workspace.rs. Tab identities
// are stored separately on their buttons; reordering cannot retarget a click.
@interface RTButton : NSButton
@property NSNumber *tabID;
@property BOOL selectedTab, connectedTab;
@property NSTrackingArea *hoverArea;
@property BOOL hovering;
@end
@implementation RTButton
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_hoverArea) [self removeTrackingArea:_hoverArea];
    _hoverArea = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingInVisibleRect | NSTrackingMouseEnteredAndExited | NSTrackingActiveInKeyWindow owner:self userInfo:nil];
    [self addTrackingArea:_hoverArea];
}
- (void)mouseEntered:(NSEvent *)event { self.hovering = YES; [self setNeedsDisplay:YES]; }
- (void)mouseExited:(NSEvent *)event { self.hovering = NO; [self setNeedsDisplay:YES]; }
- (void)drawRect:(NSRect)dirty {
    if (self.hovering || self.selectedTab) {
        NSColor *tint = self.selectedTab ? color(0x213b40) : self.tag == 9 ? color(0xa9eddf) : color(0x222e3a);
        [tint setFill]; [[NSBezierPath bezierPathWithRoundedRect:self.bounds xRadius:6 yRadius:6] fill];
    }
    if (self.tag == 7 && self.image) {
        // Outline the same left/two-right layout that the action creates.
        NSRect r = NSMakeRect(floor((NSWidth(self.bounds)-14)/2)+0.5,floor((NSHeight(self.bounds)-12)/2)+0.5,14,12);
        [self.contentTintColor setStroke];
        NSBezierPath *path = [NSBezierPath bezierPathWithRoundedRect:r xRadius:1 yRadius:1];
        [path moveToPoint:NSMakePoint(NSMidX(r),NSMinY(r))]; [path lineToPoint:NSMakePoint(NSMidX(r),NSMaxY(r))];
        [path moveToPoint:NSMakePoint(NSMidX(r),NSMidY(r))]; [path lineToPoint:NSMakePoint(NSMaxX(r),NSMidY(r))];
        [path stroke]; return;
    }
    if (self.tag != 2) { [super drawRect:dirty]; return; }
    CGFloat w = NSWidth(self.bounds), h = NSHeight(self.bounds);
    if (self.selectedTab) {
        [color(0x54c8b9) setFill];
        [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(1,8,2,h-16) xRadius:1 yRadius:1] fill];
    }
    if (w < 72) {
        [@"›_" drawAtPoint:NSMakePoint((w-19)/2,(h-18)/2) withAttributes:@{NSFontAttributeName:[NSFont monospacedSystemFontOfSize:15 weight:NSFontWeightSemibold], NSForegroundColorAttributeName:color(0x7fe2d3)}];
        return;
    }
    [@"›_" drawAtPoint:NSMakePoint(10,(h-18)/2) withAttributes:@{NSFontAttributeName:[NSFont monospacedSystemFontOfSize:15 weight:NSFontWeightSemibold], NSForegroundColorAttributeName:color(self.selectedTab ? 0x7fe2d3 : 0x95a5b6)}];
    NSMutableParagraphStyle *style = [NSMutableParagraphStyle new];
    style.lineBreakMode = NSLineBreakByTruncatingTail;
    [self.title drawInRect:NSMakeRect(38,(h-17)/2,MAX(0,w-82),17) withAttributes:@{NSFontAttributeName:self.font, NSForegroundColorAttributeName:color(0xe1e9f3), NSParagraphStyleAttributeName:style}];
    [color(self.connectedTab ? 0x78cfa8 : 0x95a5b6) setFill];
    [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(w-39,(h-5)/2,5,5)] fill];
}
@end

@implementation RTWorkspace
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)p {
    NSView *hit = [super hitTest:p];
    return hit == self ? nil : hit;
}
- (RTButton *)button:(NSView *)parent action:(NSInteger)tag name:(NSString *)name
              symbol:(NSString *)symbol fallback:(NSString *)fallback {
    RTButton *b = [[RTButton alloc] init];
    b.bordered = NO;
    b.bezelStyle = NSBezelStyleRegularSquare;
    b.target = self; b.action = @selector(clicked:); b.tag = tag;
    b.toolTip = name; [b setAccessibilityLabel:name];
    b.title = fallback;
    b.font = [NSFont systemFontOfSize:13 weight:NSFontWeightMedium];
    b.contentTintColor = color(0xa0afc0);
    if (@available(macOS 11, *)) {
        if (symbol) {
            NSImage *img = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:name];
            if (img) { b.image = img; b.imagePosition = NSImageOnly; }
        }
    }
    [parent addSubview:b];
    return b;
}
- (instancetype)initWithTerminal:(NSView *)terminal {
    if (!(self = [super initWithFrame:terminal.bounds])) return nil;
    _terminal = terminal;
    self.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    _pending = [NSMutableArray array];
    _rail = panel(self, 0x161e28); _header = panel(self, 0x0d1117); _footer = panel(self, 0x0d1117);
    _railLine = panel(_rail, 0x293340); _headerLine = panel(_header, 0x24313e);
    _footerLine = panel(_footer, 0x24313e); _statusLine = panel(_footer, 0x24313e);
    _shellLine = panel(_header, 0x293340);
    _railGradient = [CAGradientLayer layer];
    _railGradient.colors = @[(id)color(0x18212b).CGColor,(id)color(0x141b23).CGColor];
    _railGradient.startPoint = CGPointMake(0,0); _railGradient.endPoint = CGPointMake(0.28,0.64);
    _railGradient.actions = @{@"bounds":NSNull.null, @"position":NSNull.null};
    [_rail.layer insertSublayer:_railGradient atIndex:0];
    _splitStart = panel(_header, 0x24313e); _splitEnd = panel(_header, 0x24313e);
    _rail.draggable = YES; _header.draggable = YES;
    _brand = label(_rail, @"R-Term", 14, NO, 0xe1e9f3);
    _sessions = label(_rail, @"Sessions", 13, NO, 0x95a5b6);
    _add = [self button:_rail action:1 name:@"New terminal" symbol:@"plus" fallback:@"+"];
    _scroll = [[NSScrollView alloc] init];
    _scroll.drawsBackground = NO; _scroll.hasVerticalScroller = YES;
    _scroll.scrollerStyle = NSScrollerStyleOverlay; _scroll.autohidesScrollers = YES;
    [_rail addSubview:_scroll];
    _list = [[RTPanel alloc] init]; _scroll.documentView = _list;
    _titleLabel = label(_header, @"Local terminal", 15, NO, 0xe1e9f3);
    _shell = label(_header, @"", 12, YES, 0x95a5b6);
    _tools = @[
        [self button:_header action:4 name:@"Search terminal" symbol:@"magnifyingglass" fallback:@"Find"],
        [self button:_header action:5 name:@"Split right" symbol:@"rectangle.split.2x1" fallback:@"↔"],
        [self button:_header action:6 name:@"Split down" symbol:@"rectangle.split.1x2" fallback:@"↕"],
        [self button:_header action:7 name:@"Three-pane layout" symbol:@"rectangle.split.3x1" fallback:@"Ⅲ"],
        [self button:_header action:8 name:@"Terminal settings" symbol:@"gearshape" fallback:@"⚙"]
    ];
    _mark = label(_footer, @"›_", 15, YES, 0x7fe2d3);
    _commandBox = panel(_footer, 0x121a23);
    _commandBox.layer.cornerRadius = 7; _commandBox.layer.borderWidth = 1;
    _commandBox.layer.borderColor = color(0x293746).CGColor;
    _command = [[NSTextField alloc] init];
    _command.placeholderString = @"Type a command…";
    [_command setAccessibilityLabel:@"Command for active terminal"];
    _command.font = [NSFont monospacedSystemFontOfSize:14 weight:NSFontWeightRegular];
    _command.textColor = color(0xd6deeb); _command.drawsBackground = NO;
    _command.bezeled = NO; _command.bordered = NO; _command.focusRingType = NSFocusRingTypeNone;
    _command.delegate = self;
    _command.target = self; _command.action = @selector(submit:);
    // Losing focus or switching sessions must never submit unfinished input.
    ((NSTextFieldCell *)_command.cell).sendsActionOnEndEditing = NO;
    [_commandBox addSubview:_command];
    _run = [self button:_footer action:9 name:@"Run command" symbol:nil fallback:@"Run  ↵"];
    _run.wantsLayer = YES; _run.layer.cornerRadius = 7;
    _run.layer.backgroundColor = color(0x77dcca).CGColor; _run.contentTintColor = color(0x122523);
    _statusDot = panel(_footer, 0x90dbb5); _statusDot.layer.cornerRadius = 3;
    _status = label(_footer, @"", 11, YES, 0xd6deeb);
    _metrics = label(_footer, @"", 11, YES, 0x95a5b6); _metrics.alignment = NSTextAlignmentRight;
    if (@available(macOS 10.14, *)) self.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    [terminal addSubview:self positioned:NSWindowAbove relativeTo:nil];
    return self;
}
- (void)queue:(NSInteger)tag tab:(NSNumber *)tab text:(NSString *)text {
    [self.pending addObject:@[@(tag), tab ?: @0, text ?: @""]];
    [self.window makeFirstResponder:self.terminal];
    [self.terminal setNeedsDisplay:YES];
}
- (void)clicked:(RTButton *)sender {
    if (sender.tag == 4 || sender.tag == 8) {
        BOOL search = sender.tag == 4;
        BOOL same = self.popover && self.popover.searching == search;
        [self closePopover];
        if (same) return;
        NSNumber *owner = self.state[@"pane"];
        __weak RTWorkspace *weakSelf = self;
        __block __weak RTWorkspacePopover *ownerPopover;
        self.popover = [[RTWorkspacePopover alloc] initSearching:search action:^(NSInteger tag, NSString *value) {
            RTWorkspace *workspace = weakSelf;
            if (tag) [workspace.pending addObject:@[@(tag),owner ?: @0,value]];
            if ((tag == 0 || tag == 13) && workspace.popover == ownerPopover) workspace.popover = nil;
        }];
        ownerPopover = self.popover;
        if (search) [self.pending addObject:@[@4,owner ?: @0,@""]];
        [self.popover showAt:sender state:self.state];
        return;
    }
    if (sender.tag == 9) { [self submit:sender]; return; }
    [self queue:sender.tag tab:sender.tabID text:nil];
}
- (void)submit:(id)sender {
    NSString *value = self.command.stringValue;
    if (![value stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length) return;
    [self queue:9 tab:nil text:value]; self.command.stringValue = @"";
}
- (void)controlTextDidBeginEditing:(NSNotification *)note {
    self.commandBox.layer.borderColor = color(0x7fe2d3).CGColor;
}
- (void)controlTextDidEndEditing:(NSNotification *)note {
    self.commandBox.layer.borderColor = color(0x293746).CGColor;
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)view doCommandBySelector:(SEL)cmd {
    if (cmd == @selector(cancelOperation:)) {
        [self.window makeFirstResponder:self.terminal]; return YES;
    }
    return NO;
}
- (void)closePopover { [self.popover close]; }
- (void)updateState:(NSDictionary *)state {
    if (self.popover.searching && ![self.state[@"pane"] isEqual:state[@"pane"]]) [self closePopover];
    self.state = state;
    [self.popover updateState:state];
    self.titleLabel.stringValue = state[@"title"];
    self.shell.stringValue = state[@"shell"];
    self.status.stringValue = state[@"status"];
    self.statusDot.layer.backgroundColor = color([state[@"connected"] boolValue] ? 0x90dbb5 : 0xf49797).CGColor;
    self.metrics.stringValue = state[@"metrics"];
    if (![self.tabs isEqual:state[@"tabs"]] || ![self.active isEqual:state[@"active"]]) {
        self.tabs = state[@"tabs"]; self.active = state[@"active"];
        for (NSView *v in self.list.subviews.copy) [v removeFromSuperview];
        for (NSDictionary *tab in self.tabs) {
            BOOL selected = [tab[@"id"] isEqual:self.active];
            RTButton *b = [self button:self.list action:2 name:tab[@"title"] symbol:nil fallback:@""];
            b.tabID = tab[@"id"]; b.alignment = NSTextAlignmentLeft;
            b.title = tab[@"title"]; b.selectedTab = selected; b.connectedTab = [tab[@"connected"] boolValue];
            b.cell.lineBreakMode = NSLineBreakByTruncatingTail;
            b.wantsLayer = YES; b.layer.cornerRadius = 7;
            b.layer.backgroundColor = selected ? color(0x213b40).CGColor : NSColor.clearColor.CGColor;
            b.contentTintColor = selected ? color(0x9be6dc) : color(0xd6deeb);
            RTButton *close = [self button:self.list action:3 name:[@"Close " stringByAppendingString:tab[@"title"]] symbol:@"xmark" fallback:@"×"];
            close.tabID = b.tabID;
            close.hidden = !selected || self.tabs.count == 1;
        }
        [self setNeedsLayout:YES];
        [self layoutSubtreeIfNeeded];
        NSUInteger index = [self.tabs indexOfObjectPassingTest:^BOOL(NSDictionary *tab, NSUInteger i, BOOL *stop) {
            (void)i; (void)stop;
            return [tab[@"id"] isEqual:self.active];
        }];
        if (index != NSNotFound) [self.list scrollRectToVisible:NSMakeRect(0, index * 37, 1, 34)];
    }
    [self setNeedsLayout:YES];
}
- (void)layout {
    [super layout];
    CGFloat w = NSWidth(self.bounds), h = NSHeight(self.bounds), left = self.railWidth;
    CGFloat top = self.headerHeight, bottom = self.footerHeight, right = MAX(0, w-left);
    BOOL compact = left < 120;
    self.rail.frame = NSMakeRect(0,0,left,h);
    self.railGradient.frame = self.rail.bounds;
    self.header.frame = NSMakeRect(left,0,right,top);
    self.footer.frame = NSMakeRect(left,MAX(0,h-bottom),right,bottom);
    self.railLine.frame = NSMakeRect(MAX(0,left-1),0,1,h);
    self.headerLine.frame = NSMakeRect(0,MAX(0,top-1),right,1);
    self.footerLine.frame = NSMakeRect(0,0,right,1);
    self.statusLine.frame = NSMakeRect(0,MAX(0,bottom-28),right,1);
    self.brand.frame = NSMakeRect(94, (top-18)/2, MAX(0,left-96),20);
    self.brand.hidden = compact;
    self.sessions.frame = NSMakeRect(15,top+7,MAX(0,left-52),19);
    self.sessions.hidden = compact;
    self.add.frame = NSMakeRect(MAX(0,left-36),top+1,29,28);
    self.scroll.frame = NSMakeRect(8,top+38,MAX(0,left-16),MAX(0,h-top-38));
    CGFloat listW = NSWidth(self.scroll.contentView.bounds);
    self.list.frame = NSMakeRect(0,0,listW,MAX(NSHeight(self.scroll.contentView.bounds),self.tabs.count*37));
    NSUInteger i = 0;
    for (RTButton *b in self.list.subviews) {
        BOOL close = b.tag == 3;
        b.frame = close ? NSMakeRect(MAX(0,listW-28), (i/2)*37+5,24,24) :
                          NSMakeRect(0,(i/2)*37, listW,34);
        i++;
    }
    CGFloat inset = MIN(18,right / 12);
    CGFloat step = MIN(32,MAX(0,right-2*inset-16) / self.tools.count);
    CGFloat toolbar = MIN(right,self.tools.count*step + 16 + inset);
    CGFloat available = MAX(0,right-toolbar-20);
    CGFloat titleW = MIN(available,ceil([self.titleLabel.stringValue sizeWithAttributes:@{NSFontAttributeName:self.titleLabel.font}].width)+8);
    self.titleLabel.frame = NSMakeRect(16,(top-20)/2,titleW,20);
    self.shellLine.frame = NSMakeRect(20+titleW,(top-14)/2,available > titleW+14 ? 1 : 0,14);
    self.shell.frame = NSMakeRect(29+titleW,(top-17)/2,MAX(0,available-titleW-12),17);
    CGFloat start = right-toolbar;
    self.splitStart.frame = NSMakeRect(start+step+3,(top-23)/2,1,23);
    self.splitEnd.frame = NSMakeRect(start+4*step+11,(top-23)/2,1,23);
    for (NSUInteger j=0;j<self.tools.count;j++) {
        CGFloat gap = j == 0 ? 0 : j == 4 ? 16 : 8;
        self.tools[j].frame = NSMakeRect(start+j*step+gap,(top-29)/2,MIN(step,30),29);
    }
    self.mark.frame = NSMakeRect(18,16,24,20);
    self.commandBox.frame = NSMakeRect(44,8,MAX(0,right-132),34);
    self.command.frame = NSMakeRect(8,8,MAX(0,NSWidth(self.commandBox.bounds)-16),19);
    self.run.frame = NSMakeRect(MAX(0,right-79),8,61,33);
    self.statusDot.frame = NSMakeRect(18,bottom-17,6,6);
    self.status.frame = NSMakeRect(29,bottom-22,MAX(0,MIN(right/2-29,200)),17);
    self.metrics.frame = NSMakeRect(right/2,bottom-21,MAX(0,right/2-16),17);
}
@end

void *rt_workspace_create(void *view) {
    return (__bridge_retained void *)[[RTWorkspace alloc] initWithTerminal:(__bridge NSView *)view];
}
void rt_workspace_destroy(void *ptr) {
    RTWorkspace *view = (__bridge_transfer RTWorkspace *)ptr;
    [view closePopover];
    [view removeFromSuperview];
}
void rt_workspace_layout(void *ptr, double left, double top, double bottom) {
    RTWorkspace *v = (__bridge RTWorkspace *)ptr;
    v.railWidth = left; v.headerHeight = top; v.footerHeight = bottom;
    [v setNeedsLayout:YES];
}
void rt_workspace_update(void *ptr, const unsigned char *data, size_t len) {
    NSData *json = [NSData dataWithBytesNoCopy:(void *)data length:len freeWhenDone:NO];
    NSDictionary *state = [NSJSONSerialization JSONObjectWithData:json options:0 error:nil];
    if (state) [(__bridge RTWorkspace *)ptr updateState:state];
}
int rt_workspace_next(void *ptr, uint64_t *tab, const char **text) {
    RTWorkspace *view = (__bridge RTWorkspace *)ptr;
    NSArray *event = view.pending.firstObject;
    if (!event) { view.lastEvent = nil; return 0; }
    view.lastEvent = event; [view.pending removeObjectAtIndex:0];
    *tab = [event[1] unsignedLongLongValue]; *text = [event[2] UTF8String];
    return [event[0] intValue];
}

bool rt_workspace_search_open(void *ptr) {
    return [(__bridge RTWorkspace *)ptr popover].searching;
}
