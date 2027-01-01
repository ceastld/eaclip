// Included by macos_destination.m. A hover owns no history data. The same
// picker and lease carry an explicit selection or cancellation back to Rust.
#pragma once
#import "macos_popup.h"

static NSRect starLocalRect(NSRect bounds, BOOL flipped, NSRect anchor) {
    if (!isfinite(NSMinX(anchor)) || !isfinite(NSMinY(anchor)) ||
        !isfinite(NSWidth(anchor)) || !isfinite(NSHeight(anchor)) ||
        NSMinX(anchor) < 0 || NSMinY(anchor) < 0 || NSWidth(anchor) <= 0 || NSHeight(anchor) <= 0 ||
        NSMaxX(anchor) > NSWidth(bounds) || NSMaxY(anchor) > NSHeight(bounds)) return NSZeroRect;
    return NSMakeRect(NSMinX(bounds)+NSMinX(anchor),
        flipped ? NSMinY(bounds)+NSMinY(anchor) : NSMaxY(bounds)-NSMaxY(anchor),
        NSWidth(anchor),NSHeight(anchor));
}

static NSRect starScreenRect(NSView *view, NSRect anchor) {
    if (!view.window || view.isHiddenOrHasHiddenAncestor) return NSZeroRect;
    NSRect local = starLocalRect(view.bounds,view.isFlipped,anchor);
    if (NSIsEmptyRect(local) || !NSContainsRect(view.visibleRect,local)) return NSZeroRect;
    return [view.window convertRectToScreen:[view convertRect:local toView:nil]];
}

static BOOL starOwnerReady(NSWindow *owner) {
    return ecPopupOwnerReady(owner);
}

static BOOL starHit(NSView *view, NSRect screenRect, NSPoint point) {
    NSWindow *window = view.window;
    return starOwnerReady(window) && !NSIsEmptyRect(screenRect) && NSPointInRect(point,screenRect) &&
        !NSEvent.pressedMouseButtons && ecPopupHit(view,point);
}

static NSRect starPanelFrame(NSRect anchor, NSRect visible, NSUInteger rows) {
    NSRect safe = NSInsetRect(visible,6,6);
    if (!rows || NSIsEmptyRect(safe) || NSWidth(safe) < 260 ||
        !NSPointInRect(NSMakePoint(NSMidX(anchor),NSMidY(anchor)),visible)) return NSZeroRect;
    CGFloat below = NSMinY(anchor)-4-NSMinY(safe);
    CGFloat above = NSMaxY(safe)-NSMaxY(anchor)-4;
    CGFloat desired = 100+MIN(rows,8)*30;
    BOOL down = below >= desired || below >= above;
    CGFloat width = MIN(340,NSWidth(safe)), height = MIN(desired,floor(down ? below : above));
    if (height < 130) return NSZeroRect;
    CGFloat x = MAX(NSMinX(safe),MIN(floor(NSMidX(anchor)-width/2),NSMaxX(safe)-width));
    CGFloat y = down ? NSMinY(anchor)-4-height : NSMaxY(anchor)+4;
    return NSMakeRect(x,y,width,height);
}

static BOOL starDeparture(NSPoint mouse, NSRect anchor, NSRect panel, NSTimeInterval now, NSTimeInterval *left) {
    if (NSPointInRect(mouse,anchor) || NSPointInRect(mouse,panel)) {
        *left = 0;
        return NO;
    }
    if (!*left) *left = now;
    return now - *left >= 0.36;
}

@interface ECStarPanel : NSPanel
@end
@implementation ECStarPanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface ECStarTable : NSTableView
@end
@implementation ECStarTable
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
@end

@interface ECStarHover : NSObject <NSTableViewDelegate>
@property(nonatomic,weak) NSView *view;
@property(nonatomic) NSRect anchor, screenAnchor, ownerFrame;
@property(nonatomic) uint32_t count;
@property(nonatomic) BOOL chinese, limited, closed;
@property(nonatomic,strong) ECFavoriteDestination *picker;
@property(nonatomic,strong) ECStarPanel *panel;
@property(nonatomic,strong) ECAttachedPopup *popup;
@property(nonatomic,strong) ECStarTable *table;
@property(nonatomic,strong) NSTimer *timer;
@property(nonatomic,strong) id monitor;
@property(nonatomic) NSTimeInterval leftAt;
- (void)show:(ECFavoriteDestination *)picker chinese:(BOOL)zh limited:(BOOL)limited;
- (void)finish:(int32_t)index;
@end
static ECStarHover *destinationHover;
static ECAttachedPopup *destinationClick;

bool eaclip_destination_begin(uint64_t lease, void *raw) {
    if (!NSThread.isMainThread || !raw || !lease || destinationLease) return false;
    NSView *view = (__bridge NSView *)raw;
    if (![view isKindOfClass:NSView.class] || view.isHiddenOrHasHiddenAncestor ||
        !ecPopupOwnerReady(view.window)) return false;
    // Capture the weak view and the command's point before reading the tree.
    // No eligible screen or VoiceOver => retain the existing sheet path.
    ECPopupAnchor anchor;
    destinationOwner = view.window;
    destinationLease = lease;
    destinationClick = (__bridge_transfer ECAttachedPopup *)ecCaptureContext(raw,&anchor,YES);
    return true;
}

bool eaclip_destination_hover(uint64_t lease, void *nsView, double x, double y,
                              double width, double height, uint32_t count) {
    if (!NSThread.isMainThread || !lease || destinationLease || !nsView || !count || count > 500)
        return false;
    @autoreleasepool {
        @try {
            NSView *view = (__bridge NSView *)nsView;
            if (![view isKindOfClass:NSView.class]) return false;
            NSRect anchor = NSMakeRect(x,y,width,height);
            NSRect screen = starScreenRect(view,anchor);
            if (!starHit(view,screen,NSEvent.mouseLocation)) return false;
            ECStarHover *hover = [ECStarHover new];
            hover.view = view;
            hover.anchor = anchor;
            hover.screenAnchor = screen;
            hover.ownerFrame = view.window.frame;
            hover.count = count;
            destinationOwner = view.window;
            destinationHover = hover;
            destinationLease = lease;
            return true;
        } @catch (NSException *error) { return false; }
    }
}

// Supply one consistent point coordinate system to the shared GPUI layout.
// Keep the existing native table for VoiceOver and compact work areas.
bool eaclip_destination_anchor(uint64_t lease, ECPopupAnchor *out) {
    if (!NSThread.isMainThread || !out || !lease || lease != destinationLease || destinationQueued ||
        NSWorkspace.sharedWorkspace.isVoiceOverEnabled) return false;
    if (destinationClick) {
        ECAttachedPopup *click = destinationClick;
        if (!click.folderPicker || click.owner != destinationOwner || ![click contextCurrent]) return false;
        *out = (ECPopupAnchor){ecPopupLocal(click.screenFrame,click.work),
                                ecPopupLocal(click.screenFrame,click.anchor), click.display};
        return true;
    }
    if (!destinationHover || destinationHover.closed) return false;
    NSRect anchor = destinationHover.screenAnchor;
    NSScreen *screen = ecPopupDisplay(anchor);
    if (!screen || !NSContainsRect(screen.visibleFrame,anchor)) return false;
    *out = (ECPopupAnchor){
        ecPopupLocal(screen.frame,screen.visibleFrame),ecPopupLocal(screen.frame,anchor),
        [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue]
    };
    return out->display && out->trigger.width > 0 && out->trigger.height > 0;
}

bool eaclip_destination_attach(uint64_t lease, void *raw, uint32_t display, ECPopupRect frame) {
    ECPopupAnchor snapshot;
    if (!raw || !eaclip_destination_anchor(lease,&snapshot) || snapshot.display != display ||
        frame.width <= 0 || frame.height <= 0 || NSEvent.pressedMouseButtons) return false;
    if (destinationClick) {
        if (!eaclip_context_attach((__bridge void *)destinationClick,raw,display,frame)) return false;
        destinationQueued = true;
        return true;
    }
    ECStarHover *hover = destinationHover;
    NSWindow *owner = destinationOwner;
    NSView *view = (__bridge NSView *)raw;
    if (hover.view.window != owner || !NSEqualRects(owner.frame,hover.ownerFrame) ||
        !NSEqualRects(starScreenRect(hover.view,hover.anchor),hover.screenAnchor) ||
        !starHit(hover.view,hover.screenAnchor,NSEvent.mouseLocation)) return false;
    NSScreen *screen = ecPopupDisplay(hover.screenAnchor);
    if (!screen) return false;
    ECAttachedPopup *popup = [ECAttachedPopup new];
    popup.triggerView = hover.view;
    popup.owner = owner;
    popup.ownerFrame = hover.ownerFrame;
    popup.anchor = hover.screenAnchor;
    popup.work = screen.visibleFrame;
    if (![popup bind:view frame:ecPopupScreen(screen.frame,frame)]) return false;
    hover.popup = popup;
    destinationQueued = true;
    dispatch_async(dispatch_get_main_queue(),^{
        if (hover.closed || destinationHover != hover || lease != destinationLease ||
            !starHit(hover.view,hover.screenAnchor,NSEvent.mouseLocation)) {
            [popup dismiss];
            return;
        }
        @try { [popup present]; } @catch (NSException *error) { [popup dismiss]; }
    });
    return true;
}

@implementation ECStarHover
- (BOOL)current {
    NSView *view = self.view;
    NSWindow *owner = destinationOwner;
    return !self.closed && destinationHover == self && self.picker.lease == destinationLease &&
        starOwnerReady(owner) && view.window == owner && NSEqualRects(owner.frame,self.ownerFrame) &&
        NSEqualRects(starScreenRect(view,self.anchor),self.screenAnchor);
}
- (void)dismiss {
    self.closed = YES;
    [self.popup dismiss];
    self.popup = nil;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [self.timer invalidate];
    self.timer = nil;
    if (self.monitor) [NSEvent removeMonitor:self.monitor];
    self.monitor = nil;
    ECStarPanel *panel = self.panel;
    self.panel = nil;
    self.table = nil;
    [panel.parentWindow removeChildWindow:panel];
    [panel orderOut:nil];
    [panel close];
}
- (void)finish:(int32_t)index {
    if (self.closed) return;
    ECFavoriteDestination *picker = self.picker;
    self.picker = nil;
    @try { [self dismiss]; }
    @catch (NSException *error) { index = -2; }
    [picker finish:index];
}
- (void)cancel:(id)sender { [self finish:-1]; }
- (void)search:(id)sender {
    // The GPUI owner must stay key until an explicit search. Reuse the sheet
    // with the real field editor so that marked text cannot confirm a row.
    if (![self current]) { [self finish:-1]; return; }
    ECFavoriteDestination *picker = self.picker;
    NSWindow *owner = destinationOwner;
    BOOL zh = self.chinese, limited = self.limited;
    self.picker = nil;
    @try { [self dismiss]; }
    @catch (NSException *error) { [picker finish:-2]; return; }
    dispatch_async(dispatch_get_main_queue(), ^{
        @try {
            if (destinationHover != self || destinationLease != picker.lease ||
                !starOwnerReady(owner) || owner != self.view.window) {
                [picker finish:-1];
                return;
            }
            [picker present:owner chinese:zh limited:limited];
        } @catch (NSException *error) { [picker finish:-2]; }
    });
}
- (void)confirmRow:(NSInteger)row selected:(NSInteger)selected hit:(NSInteger)hit {
    if (row < 0 || row != selected || row != hit || row >= (NSInteger)self.picker.visible.count) return;
    [self finish:self.picker.visible[row].intValue];
}
- (void)choose:(NSTableView *)sender {
    if (![self current]) { [self finish:-1]; return; }
    NSEvent *event = NSApp.currentEvent;
    if (sender != self.table || event.window != self.panel ||
        (event.type != NSEventTypeLeftMouseUp && event.type != NSEventTypeLeftMouseDown)) return;
    NSPoint p = [sender convertPoint:[self.panel convertPointFromScreen:NSEvent.mouseLocation] fromView:nil];
    [self confirmRow:sender.clickedRow selected:sender.selectedRow hit:[sender rowAtPoint:p]];
}
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    if (row < 0 || row >= (NSInteger)self.picker.visible.count) return nil;
    NSTableCellView *cell = [table makeViewWithIdentifier:@"star-folder" owner:self];
    if (!cell) {
        cell = [[NSTableCellView alloc] initWithFrame:NSMakeRect(0,0,column.width,28)];
        cell.identifier = @"star-folder";
        NSImageView *icon = [[NSImageView alloc] initWithFrame:NSMakeRect(6,5,18,18)];
        icon.contentTintColor = NSColor.secondaryLabelColor;
        [cell addSubview:icon];
        cell.imageView = icon;
        NSTextField *label = [NSTextField labelWithString:@""];
        label.frame = NSMakeRect(31,4,MAX(1,column.width-36),20);
        label.autoresizingMask = NSViewWidthSizable;
        label.lineBreakMode = NSLineBreakByTruncatingMiddle;
        label.usesSingleLineMode = YES;
        [cell addSubview:label];
        cell.textField = label;
    }
    NSUInteger index = self.picker.visible[row].unsignedIntegerValue;
    NSString *name = self.picker.labels[index];
    cell.textField.stringValue = name;
    cell.toolTip = name;
    NSString *symbol = index == 0 ? @"tray" :
        [name hasPrefix:self.chinese ? @"最近  ·  " : @"Recent  ·  "] ? @"clock" : @"folder";
    cell.imageView.image = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:nil];
    return cell;
}
- (void)build:(NSRect)frame {
    ECStarPanel *panel = [[ECStarPanel alloc] initWithContentRect:frame
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    self.panel = panel;
    panel.releasedWhenClosed = NO;
    panel.becomesKeyOnlyIfNeeded = YES;
    panel.hidesOnDeactivate = YES;
    panel.excludedFromWindowsMenu = YES;
    panel.collectionBehavior = NSWindowCollectionBehaviorTransient | NSWindowCollectionBehaviorIgnoresCycle |
        NSWindowCollectionBehaviorFullScreenAuxiliary;
    panel.animationBehavior = NSWindowAnimationBehaviorNone;
    panel.backgroundColor = NSColor.clearColor;
    panel.opaque = NO;
    panel.hasShadow = YES;
    panel.appearance = destinationOwner.effectiveAppearance;
    CGFloat width = NSWidth(frame), height = NSHeight(frame);
    NSBox *box = [[NSBox alloc] initWithFrame:panel.contentView.bounds];
    box.boxType = NSBoxCustom;
    box.titlePosition = NSNoTitle;
    box.contentViewMargins = NSZeroSize;
    box.cornerRadius = 12;
    box.borderWidth = 1;
    box.borderColor = NSColor.separatorColor;
    box.fillColor = NSColor.windowBackgroundColor;
    box.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    panel.contentView = box;
    NSView *body = box.contentView;
    NSString *caption = [NSString stringWithFormat:self.chinese ? @"收藏 %u 条" :
        (self.count == 1 ? @"Save %u item" : @"Save %u items"), self.count];
    NSTextField *heading = [NSTextField labelWithString:caption];
    heading.font = [NSFont systemFontOfSize:14 weight:NSFontWeightSemibold];
    heading.frame = NSMakeRect(14,height-31,width-58,20);
    [body addSubview:heading];
    NSButton *close = [NSButton buttonWithTitle:@"×" target:self action:@selector(cancel:)];
    close.bordered = NO;
    close.frame = NSMakeRect(width-35,height-33,24,24);
    close.accessibilityLabel = close.toolTip = self.chinese ? @"取消" : @"Cancel";
    close.image = [NSImage imageWithSystemSymbolName:@"xmark.circle.fill" accessibilityDescription:close.toolTip];
    if (close.image) close.imagePosition = NSImageOnly;
    [body addSubview:close];

    NSButton *search = [NSButton buttonWithTitle:self.chinese ? @"搜索收藏夹名称或路径…" :
        @"Search folders by name or path…" target:self action:@selector(search:)];
    search.bezelStyle = NSBezelStyleRounded;
    search.image = [NSImage imageWithSystemSymbolName:@"magnifyingglass" accessibilityDescription:nil];
    if (search.image) search.imagePosition = NSImageLeading;
    search.frame = NSMakeRect(8,height-72,width-18,32);
    [body addSubview:search];

    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(9,26,width-20,height-100)];
    scroll.hasVerticalScroller = YES;
    scroll.autohidesScrollers = YES;
    scroll.borderType = NSNoBorder;
    scroll.drawsBackground = NO;
    ECStarTable *table = [[ECStarTable alloc] initWithFrame:scroll.contentView.bounds];
    self.table = table;
    table.headerView = nil;
    table.backgroundColor = NSColor.clearColor;
    table.rowHeight = 28;
    table.intercellSpacing = NSMakeSize(0,2);
    table.allowsEmptySelection = YES;
    table.allowsMultipleSelection = NO;
    table.allowsTypeSelect = NO;
    table.columnAutoresizingStyle = NSTableViewLastColumnOnlyAutoresizingStyle;
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"path"];
    column.width = NSWidth(table.bounds);
    [table addTableColumn:column];
    table.dataSource = self.picker;
    table.delegate = self;
    table.target = self;
    table.action = @selector(choose:);
    scroll.documentView = table;
    [body addSubview:scroll];
    [table reloadData];
    [table deselectAll:nil];

    NSString *hint = self.limited ?
        (self.chinese ? @"目录较多，仅显示部分路径" : @"Only some paths are shown") :
        (self.chinese ? @"单击收藏夹保存" : @"Click a folder to save");
    NSTextField *footer = [NSTextField labelWithString:hint];
    footer.font = [NSFont systemFontOfSize:11];
    footer.textColor = NSColor.secondaryLabelColor;
    footer.frame = NSMakeRect(14,5,width-30,16);
    [body addSubview:footer];
}
- (void)poll {
    NSTimeInterval left = self.leftAt;
    if (![self current] || !self.panel.visible || self.panel.parentWindow != destinationOwner ||
        starDeparture(NSEvent.mouseLocation,self.screenAnchor,self.panel.frame,
                      NSProcessInfo.processInfo.systemUptime,&left)) {
        [self finish:-1];
        return;
    }
    self.leftAt = left;
}
- (void)observe:(NSWindow *)owner {
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    for (NSString *name in @[NSWindowWillCloseNotification,NSWindowDidResignKeyNotification,
        NSWindowDidMiniaturizeNotification,NSWindowDidMoveNotification,NSWindowDidResizeNotification,
        NSWindowDidChangeScreenNotification]) {
        [center addObserver:self selector:@selector(cancel:) name:name object:owner];
    }
    [center addObserver:self selector:@selector(cancel:) name:NSApplicationDidResignActiveNotification object:NSApp];
    __weak ECStarHover *weak = self;
    self.timer = [NSTimer timerWithTimeInterval:0.05 repeats:YES block:^(NSTimer *timer) {
        @try { [weak poll]; } @catch (NSException *error) { [weak finish:-2]; }
    }];
    [NSRunLoop.mainRunLoop addTimer:self.timer forMode:NSRunLoopCommonModes];
    // Local events only. Mouse clicks continue to the actual destination,
    // including a click back on the star or another row in GPUI.
    self.monitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown |
        NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown | NSEventMaskKeyDown | NSEventMaskScrollWheel
        handler:^NSEvent *(NSEvent *event) {
            ECStarHover *hover = weak;
            if (!hover || hover.closed) return event;
            if (event.type == NSEventTypeKeyDown) {
                id responder = destinationOwner.firstResponder;
                BOOL marked = [responder respondsToSelector:@selector(hasMarkedText)] &&
                              [(id<NSTextInputClient>)responder hasMarkedText];
                BOOL escape = event.keyCode == 53 && !marked;
                [hover finish:-1];
                return escape ? nil : event;
            }
            if (event.window != hover.panel) [hover finish:-1];
            return event;
        }];
}
- (void)show:(ECFavoriteDestination *)picker chinese:(BOOL)zh limited:(BOOL)limited {
    if (self.closed) { [picker finish:-1]; return; }
    self.picker = picker;
    self.chinese = zh;
    self.limited = limited;
    if (![self current] || !starHit(self.view,self.screenAnchor,NSEvent.mouseLocation)) {
        [self finish:-1];
        return;
    }
    NSWindow *owner = destinationOwner;
    NSScreen *screen = nil;
    NSPoint center = NSMakePoint(NSMidX(self.screenAnchor),NSMidY(self.screenAnchor));
    for (NSScreen *candidate in NSScreen.screens)
        if (NSPointInRect(center,candidate.frame)) { screen = candidate; break; }
    NSRect frame = starPanelFrame(self.screenAnchor,screen.visibleFrame,picker.labels.count);
    if (!screen || NSIsEmptyRect(frame)) { [self finish:-2]; return; }
    picker.visible = matchingRows(picker.labels,@"");
    [self build:frame];
    if (!self.panel || ![self current] || !starHit(self.view,self.screenAnchor,NSEvent.mouseLocation)) {
        [self finish:-1];
        return;
    }
    self.panel.level = owner.level;
    [owner addChildWindow:self.panel ordered:NSWindowAbove];
    [self.panel orderFront:nil];
    if (![self current] || !self.panel.visible || NSIntersectsRect(self.panel.frame,self.screenAnchor)) {
        [self finish:-1];
        return;
    }
    [self observe:owner];
    if (!self.monitor) [self finish:-2];
}
@end
