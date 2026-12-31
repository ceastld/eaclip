// NSPanel lifetime and screen coordinates only. GPUI draws and hit-tests
// the same menu cards on both platforms. The owner is always a weak view.
#pragma once
#import <objc/runtime.h>

typedef struct { int32_t x,y,width,height; } ECPopupRect;
typedef struct { ECPopupRect work, trigger; uint32_t display; } ECPopupAnchor;
static char ecPopupAssociation;

static ECPopupRect ecPopupLocal(NSRect screen, NSRect frame) {
    CGFloat x = ceil(NSMinX(frame) - NSMinX(screen)), y = ceil(NSMaxY(screen) - NSMaxY(frame));
    return (ECPopupRect){x,y, floor(NSMaxX(frame)-NSMinX(screen))-x, floor(NSMaxY(screen)-NSMinY(frame))-y};
}
static NSRect ecPopupScreen(NSRect screen, ECPopupRect local) {
    return NSMakeRect(NSMinX(screen)+local.x,NSMaxY(screen)-local.y-local.height,local.width,local.height);
}
static NSScreen *ecPopupDisplay(NSRect anchor) {
    NSPoint center = NSMakePoint(NSMidX(anchor),NSMidY(anchor));
    for (NSScreen *screen in NSScreen.screens)
        if (NSPointInRect(center,screen.frame)) return screen;
    return nil;
}

@interface ECAttachedPopup : NSObject
@property(nonatomic,weak) NSView *view, *triggerView;
@property(nonatomic,weak) NSWindow *owner;
@property(nonatomic,weak) NSPanel *panel;
@property(nonatomic) NSRect ownerFrame, anchor, work, frame;
@property(nonatomic) BOOL invalid, presented;
@property(nonatomic,strong) NSArray<NSValue *> *regions;
@property(nonatomic,strong) id monitor;
@property(nonatomic,strong) NSTimer *timer;
- (void)dismiss;
- (BOOL)valid;
- (BOOL)inside:(NSPoint)mouse;
- (void)track;
- (void)present;
@end

@implementation ECAttachedPopup
- (BOOL)valid {
    NSPanel *panel = self.panel;
    NSWindow *owner = self.owner;
    if (self.invalid || !panel || !owner || !NSApp.active || self.view.window != panel ||
        self.triggerView.window != owner || !owner.visible || owner.miniaturized ||
        owner.attachedSheet || NSApp.modalWindow || owner.ignoresMouseEvents ||
        (NSApp.keyWindow != owner && NSApp.keyWindow != panel) ||
        !NSEqualRects(self.ownerFrame,owner.frame) ||
        objc_getAssociatedObject(panel,&ecPopupAssociation) != self) return NO;
    return !self.presented || (panel.visible && panel.parentWindow == owner &&
        NSEqualRects(self.frame,panel.frame) && NSEqualRects(self.work,panel.screen.visibleFrame));
}
- (void)dismiss {
    if (self.invalid) return;
    self.invalid = YES;
    [self.timer invalidate];
    self.timer = nil;
    if (self.monitor) [NSEvent removeMonitor:self.monitor];
    self.monitor = nil;
    // Ordering out and removing the child can synchronously call GPUI.
    // Do both after the current app borrow. Don't touch a newer binding.
    NSPanel *panel = self.panel;
    if (panel && objc_getAssociatedObject(panel,&ecPopupAssociation) == self) {
        panel.ignoresMouseEvents = YES;
        dispatch_async(dispatch_get_main_queue(),^{
            if (objc_getAssociatedObject(panel,&ecPopupAssociation) != self) return;
            objc_setAssociatedObject(panel,&ecPopupAssociation,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
            [panel.parentWindow removeChildWindow:panel];
            if (panel.visible) [panel orderOut:nil];
        });
    }
}
- (BOOL)inside:(NSPoint)mouse {
    NSPoint point = NSMakePoint(mouse.x-NSMinX(self.frame), NSMaxY(self.frame)-mouse.y);
    for (NSValue *value in self.regions)
        if (NSPointInRect(point,value.rectValue)) return YES;
    return NO;
}
- (void)track {
    if (![self valid]) { [self dismiss]; return; }
    // Empty space reserved for the next column must not block the list.
    if (!NSEvent.pressedMouseButtons) {
        BOOL ignore = ![self inside:NSEvent.mouseLocation];
        if (self.panel.ignoresMouseEvents != ignore) self.panel.ignoresMouseEvents = ignore;
    }
}
- (void)present {
    if (![self valid] || !self.regions.count) { [self dismiss]; return; }
    NSPanel *panel = self.panel;
    panel.becomesKeyOnlyIfNeeded = YES;
    panel.hidesOnDeactivate = YES;
    panel.excludedFromWindowsMenu = YES;
    panel.hasShadow = NO;
    panel.animationBehavior = NSWindowAnimationBehaviorNone;
    panel.level = self.owner.level;
    panel.collectionBehavior = NSWindowCollectionBehaviorTransient |
        NSWindowCollectionBehaviorIgnoresCycle | NSWindowCollectionBehaviorFullScreenAuxiliary;
    [panel setFrame:self.frame display:NO];
    [self.owner addChildWindow:panel ordered:NSWindowAbove];
    [panel orderFront:nil];
    self.presented = YES;
    [self track];
    if (self.invalid) return;
    __weak ECAttachedPopup *weak = self;
    self.monitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown |
        NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown | NSEventMaskKeyDown | NSEventMaskScrollWheel
        handler:^NSEvent *(NSEvent *event) {
            ECAttachedPopup *popup = weak;
            if (!popup || popup.invalid) return event;
            if (event.type == NSEventTypeKeyDown && event.window != popup.panel) {
                id responder = popup.owner.firstResponder;
                BOOL marked = [responder respondsToSelector:@selector(hasMarkedText)] &&
                              [(id<NSTextInputClient>)responder hasMarkedText];
                [popup dismiss];
                return event.keyCode == 53 && !marked ? nil : event;
            }
            if (event.window != popup.panel) {
                // A down or scroll may have been targeted before the next
                // tracking tick. Never let a click on a visible card execute
                // a clipboard row behind it. Actual outside clicks pass through.
                NSPoint point = event.window ? [event.window convertPointToScreen:event.locationInWindow]
                                             : event.locationInWindow;
                if (event.window == popup.owner && [popup valid] && [popup inside:point]) {
                    popup.panel.ignoresMouseEvents = NO;
                    return nil;
                }
                [popup dismiss];
            }
            return event;
        }];
    if (!self.monitor) { [self dismiss]; return; }
    self.timer = [NSTimer timerWithTimeInterval:1./60 repeats:YES block:^(NSTimer *timer) {
        ECAttachedPopup *popup = weak;
        if (popup) [popup track]; else [timer invalidate];
    }];
    [NSRunLoop.mainRunLoop addTimer:self.timer forMode:NSRunLoopCommonModes];
}
@end

static ECAttachedPopup *ecPopupFor(void *raw) {
    if (!raw || !NSThread.isMainThread) return nil;
    NSView *view = (__bridge NSView *)raw;
    ECAttachedPopup *popup = objc_getAssociatedObject(view.window,&ecPopupAssociation);
    return popup.view == view ? popup : nil;
}

bool eaclip_popup_regions(void *raw, const float *rects, size_t count) {
    ECAttachedPopup *popup = ecPopupFor(raw);
    if (!popup || popup.invalid || !rects || !count || count > 32) return false;
    NSMutableArray *regions = [NSMutableArray arrayWithCapacity:count];
    NSRect bounds = (NSRect){NSZeroPoint,popup.frame.size};
    for (size_t i = 0; i < count; ++i) {
        const float *p = rects+4*i;
        if (!isfinite(p[0]) || !isfinite(p[1]) || !isfinite(p[2]) || !isfinite(p[3]) ||
            p[2] <= 0 || p[3] <= 0) return false;
        NSRect rect = NSIntersectionRect(bounds,NSMakeRect(p[0],p[1],p[2],p[3]));
        if (NSIsEmptyRect(rect)) return false;
        [regions addObject:[NSValue valueWithRect:rect]];
    }
    popup.regions = regions;
    return true;
}
int32_t eaclip_popup_pointer(void *raw) {
    ECAttachedPopup *popup = ecPopupFor(raw);
    if (![popup valid]) return -1;
    NSPoint mouse = NSEvent.mouseLocation;
    return NSPointInRect(mouse,popup.anchor) || [popup inside:mouse];
}
bool eaclip_popup_focus(void *raw) {
    ECAttachedPopup *popup = ecPopupFor(raw);
    if (![popup valid] || !popup.presented) return false;
    dispatch_async(dispatch_get_main_queue(), ^{
        if ([popup valid]) [popup.panel makeKeyWindow];
    });
    return true;
}
