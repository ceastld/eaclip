// NSPanel lifetime and screen coordinates only. GPUI draws and hit-tests
// the same menu cards on both platforms. The owner is always a weak view.
#pragma once
#import <objc/runtime.h>
#include <stdint.h>
#include <stdlib.h>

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

static BOOL ecPopupOwnerReady(NSWindow *owner) {
    return owner && NSApp.active && owner == NSApp.keyWindow && owner.visible &&
        !owner.miniaturized && !owner.ignoresMouseEvents && !owner.attachedSheet && !NSApp.modalWindow;
}

static BOOL ecPopupHit(NSView *view, NSPoint point) {
    NSWindow *window = view.window;
    if (!window || view.isHiddenOrHasHiddenAncestor ||
        [NSWindow windowNumberAtPoint:point belowWindowWithWindowNumber:0] != window.windowNumber) return NO;
    NSView *content = window.contentView;
    NSPoint p = [window convertPointFromScreen:point];
    if (content.superview) p = [content.superview convertPoint:p fromView:nil];
    NSView *hit = [content hitTest:p];
    return hit == view || [hit isDescendantOf:view];
}

static BOOL ecPopupMarked(id responder) {
    return [responder respondsToSelector:@selector(hasMarkedText)] &&
           [(id<NSTextInputClient>)responder hasMarkedText];
}

static NSPoint ecPopupPoint(NSRect frame, NSPoint mouse) {
    return NSMakePoint(mouse.x-NSMinX(frame), NSMaxY(frame)-mouse.y);
}

static BOOL ecPopupDisplayMatches(NSRect frame, NSRect work, uint32_t display, NSScreen *screen) {
    return screen && [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue] == display &&
        NSEqualRects(screen.frame,frame) && NSEqualRects(screen.visibleFrame,work);
}

// A click is a single display-local point even on a Retina display, including
// fractional pointer positions. Rounding a 1x1 global rect inward can erase it.
static BOOL ecPopupClick(NSRect screen, NSRect work, NSPoint mouse, uint32_t display, ECPopupAnchor *out) {
    if (!display || !out || !isfinite(mouse.x) || !isfinite(mouse.y) ||
        !NSPointInRect(mouse,work) || !NSContainsRect(screen,work)) return NO;
    ECPopupRect available = ecPopupLocal(screen,work);
    if (available.width < 1 || available.height < 1) return NO;
    NSPoint p = ecPopupPoint(screen,mouse);
    int32_t x = MAX(available.x,MIN(available.x + available.width - 1,floor(p.x)));
    int32_t y = MAX(available.y,MIN(available.y + available.height - 1,floor(p.y)));
    *out = (ECPopupAnchor){available,{x,y,1,1},display};
    return YES;
}

// Keep keyboard ownership on the original window. Never relay a text event
// or synthesize another NSEvent in the non-key GPUI panel.
enum {
    ECPopupLeft = 1, ECPopupRight, ECPopupDown, ECPopupUp, ECPopupEnter, ECPopupSpace,
    ECPopupEscape, ECPopupTab, ECPopupDelete, ECPopupCopy, ECPopupPin
};
static uint8_t ecPopupKey(unsigned short code, NSEventModifierFlags flags, NSString *chars) {
    NSEventModifierFlags mods = flags & (NSEventModifierFlagCommand | NSEventModifierFlagControl |
                                         NSEventModifierFlagOption | NSEventModifierFlagShift);
    if (mods == NSEventModifierFlagCommand && !(flags & NSEventModifierFlagFunction)) {
        if ([chars.lowercaseString isEqualToString:@"c"]) return ECPopupCopy;
        if ([chars.lowercaseString isEqualToString:@"p"]) return ECPopupPin;
    }
    if (mods && !(code == 48 && mods == NSEventModifierFlagShift)) return 0;
    // Arrow keys and forward Delete also carry the Function flag.
    if ((flags & NSEventModifierFlagFunction) && code != 117 && (code < 123 || code > 126)) return 0;
    switch (code) {
        case 123: return ECPopupLeft;
        case 124: return ECPopupRight;
        case 125: return ECPopupDown;
        case 126: return ECPopupUp;
        case 36: case 76: return ECPopupEnter;
        case 49: return ECPopupSpace;
        case 53: return ECPopupEscape;
        case 48: return ECPopupTab;
        case 51: case 117: return ECPopupDelete;
        default: return 0;
    }
}

@class ECAttachedPopup;
static __weak ECAttachedPopup *ecContextPopup;

@interface ECAttachedPopup : NSObject
@property(nonatomic,weak) NSView *view, *triggerView;
@property(nonatomic,weak) NSWindow *owner;
@property(nonatomic,weak) NSPanel *panel;
@property(nonatomic) NSRect ownerFrame, anchor, work, frame;
@property(nonatomic) BOOL invalid, presented;
@property(nonatomic) BOOL context, bound, inlineMenu;
// A folder picker is opened by a context command. It remains a no-activate
// panel until the user explicitly clicks its GPUI search field.
@property(nonatomic) BOOL folderPicker, searchRequested;
@property(nonatomic) uint32_t display;
@property(nonatomic) NSRect screenFrame;
@property(nonatomic,strong) NSMutableArray<NSNumber *> *keys;
@property(nonatomic) NSTimeInterval queuedAt;
@property(nonatomic,strong) NSArray<NSValue *> *regions;
@property(nonatomic,strong) id monitor;
@property(nonatomic,strong) NSTimer *timer;
- (void)dismiss;
- (void)retire:(NSNotification *)note;
- (BOOL)contextCurrent;
- (BOOL)observeContext;
- (void)enqueue:(uint8_t)key repeat:(BOOL)repeat;
- (uint8_t)nextKey;
- (BOOL)bind:(NSView *)view frame:(NSRect)frame;
- (BOOL)valid;
- (BOOL)inside:(NSPoint)mouse;
- (void)track;
- (void)present;
@end

@implementation ECAttachedPopup
- (void)dealloc {
    // A hidden GPUI panel may be dropped before it is ever ordered front.
    [_timer invalidate];
    if (_monitor) [NSEvent removeMonitor:_monitor];
}
- (BOOL)contextCurrent {
    BOOL searching = self.folderPicker && self.searchRequested && self.presented &&
        self.panel && self.panel == NSApp.keyWindow && self.owner && NSApp.active &&
        self.owner.visible && !self.owner.miniaturized && !self.owner.ignoresMouseEvents &&
        !self.owner.attachedSheet && !NSApp.modalWindow;
    if (self.invalid || self != ecContextPopup || (!searching && !ecPopupOwnerReady(self.owner)) ||
        self.triggerView.window != self.owner || self.triggerView.isHiddenOrHasHiddenAncestor ||
        !NSEqualRects(self.ownerFrame,self.owner.frame)) return NO;
    return ecPopupDisplayMatches(self.screenFrame,self.work,self.display,ecPopupDisplay(self.anchor));
}
- (BOOL)bind:(NSView *)view frame:(NSRect)frame {
    NSPanel *panel = (NSPanel *)view.window;
    if (self.invalid || self.bound || ![panel isKindOfClass:NSPanel.class] || panel == self.owner ||
        panel.visible || panel.parentWindow || objc_getAssociatedObject(panel,&ecPopupAssociation) ||
        !(panel.styleMask & NSWindowStyleMaskNonactivatingPanel) ||
        NSIsEmptyRect(frame) || !NSContainsRect(self.work,frame) ||
        (self.context && view.needsPanelToBecomeKey)) return NO;
    self.view = view;
    self.panel = panel;
    self.frame = frame;
    self.bound = YES;
    panel.becomesKeyOnlyIfNeeded = YES;
    objc_setAssociatedObject(panel,&ecPopupAssociation,self,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(retire:)
        name:NSWindowWillCloseNotification object:panel];
    return YES;
}
- (BOOL)valid {
    NSPanel *panel = self.panel;
    NSWindow *owner = self.owner;
    if (self.invalid || !panel || !owner || !NSApp.active || self.view.window != panel ||
        (self.context && ![self contextCurrent]) ||
        self.triggerView.window != owner || !owner.visible || owner.miniaturized ||
        owner.attachedSheet || NSApp.modalWindow || owner.ignoresMouseEvents ||
        (NSApp.keyWindow != owner && NSApp.keyWindow != panel) ||
        !NSEqualRects(self.ownerFrame,owner.frame) ||
        objc_getAssociatedObject(panel,&ecPopupAssociation) != self) return NO;
    return !self.presented || (panel.visible && panel.parentWindow == owner &&
        NSEqualRects(self.frame,panel.frame) && NSEqualRects(self.work,panel.screen.visibleFrame));
}
- (void)retire:(NSNotification *)note { [self dismiss]; }
- (void)dismiss {
    if (self.invalid) return;
    self.invalid = YES;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [self.keys removeAllObjects];
    if (ecContextPopup == self) ecContextPopup = nil;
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
    NSPoint point = ecPopupPoint(self.frame,mouse);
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
- (void)enqueue:(uint8_t)key repeat:(BOOL)repeat {
    // Only movement repeats. Preserve direction/Enter ordering and never
    // execute an action if preceding movement had to be discarded.
    if (!key || self.invalid || (repeat && key > ECPopupUp) ||
        (self.folderPicker && key > ECPopupTab)) return;
    if (self.keys.count >= 16) { [self dismiss]; return; }
    if (!self.keys.count) self.queuedAt = NSProcessInfo.processInfo.systemUptime;
    [self.keys addObject:@(key)];
}
- (uint8_t)nextKey {
    if (self.invalid || !self.keys.count) return 0;
    if (NSProcessInfo.processInfo.systemUptime-self.queuedAt > 1.) { [self dismiss]; return 0; }
    uint8_t key = self.keys.firstObject.unsignedCharValue;
    [self.keys removeObjectAtIndex:0];
    return key;
}
- (BOOL)observeContext {
    self.keys = [NSMutableArray array];
    NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
    for (NSString *name in @[NSWindowWillCloseNotification, NSWindowDidResignKeyNotification,
                             NSWindowDidMoveNotification, NSWindowDidResizeNotification,
                             NSWindowWillMiniaturizeNotification, NSWindowWillBeginSheetNotification])
        [nc addObserver:self selector:@selector(retire:) name:name object:self.owner];
    [nc addObserver:self selector:@selector(retire:) name:NSApplicationDidResignActiveNotification object:nil];
    __weak ECAttachedPopup *weak = self;
    self.monitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown |
        NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown | NSEventMaskKeyDown | NSEventMaskScrollWheel
        handler:^NSEvent *(NSEvent *event) {
            ECAttachedPopup *popup = weak;
            if (!popup || popup.invalid) return event;
            NSWindow *owner = popup.owner;
            if (![popup contextCurrent]) { [popup dismiss]; return event; }
            if (event.type == NSEventTypeKeyDown) {
                if (popup.folderPicker && popup.searchRequested && event.window == popup.panel)
                    return event; // text input, shortcuts and IME now belong to the search panel
                uint8_t key = ecPopupKey(event.keyCode,event.modifierFlags,event.charactersIgnoringModifiers);
                if (!key || event.window != owner || ecPopupMarked(owner.firstResponder)) {
                    [popup dismiss];
                    return event;
                }
                if (popup.inlineMenu || (popup.presented && [popup valid])) [popup enqueue:key repeat:event.isARepeat];
                else [popup dismiss];
                return nil;
            }
            if (popup.inlineMenu) {
                // The owner now draws the menu and consumes outside clicks.
                if (event.window != owner) [popup dismiss];
                else if (event.type != NSEventTypeScrollWheel) [popup.keys removeAllObjects];
                return event;
            }
            NSPoint point = event.window ? [event.window convertPointToScreen:event.locationInWindow]
                                         : event.locationInWindow;
            BOOL live = popup.presented && [popup valid];
            if (event.window && event.window == popup.panel) {
                if (!live || ![popup inside:point]) { [popup dismiss]; return nil; }
                // The GPUI view is a single drawing surface. Never hand a
                // click to a field which would make the child panel key.
                if (event.type != NSEventTypeScrollWheel) {
                    NSView *view = popup.view;
                    NSPoint p = [view.superview convertPoint:event.locationInWindow fromView:nil];
                    if ([view hitTest:p].needsPanelToBecomeKey) { [popup dismiss]; return nil; }
                    [popup.keys removeAllObjects];
                }
                return event;
            }
            if (live && event.window == owner && [popup inside:point]) {
                popup.panel.ignoresMouseEvents = NO;
                return nil;
            }
            [popup dismiss];
            // Consume dismissal over a list row that could otherwise paste.
            // A second context click can immediately start a new selection.
            return event.window == owner && event.type == NSEventTypeLeftMouseDown &&
                !(event.modifierFlags & NSEventModifierFlagControl) ? nil : event;
        }];
    return self.monitor != nil;
}
- (void)present {
    if (![self valid] || !self.regions.count || (self.context && ecPopupMarked(self.owner.firstResponder))) {
        [self dismiss];
        return;
    }
    NSPanel *panel = self.panel;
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
    if (!self.context) self.monitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown |
        NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown | NSEventMaskKeyDown | NSEventMaskScrollWheel
        handler:^NSEvent *(NSEvent *event) {
            ECAttachedPopup *popup = weak;
            if (!popup || popup.invalid) return event;
            if (event.type == NSEventTypeKeyDown && event.window != popup.panel) {
                BOOL marked = ecPopupMarked(popup.owner.firstResponder);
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
    if (!view.window) return nil;
    ECAttachedPopup *popup = objc_getAssociatedObject(view.window,&ecPopupAssociation);
    return popup.view == view ? popup : nil;
}

static void *ecCaptureContextAt(void *raw, ECPopupAnchor *out, BOOL folderPicker, NSValue *button) {
    if (!NSThread.isMainThread || !raw || !out) return NULL;
    @autoreleasepool {
        ECAttachedPopup *popup = [ECAttachedPopup new];
        @try {
            NSView *view = (__bridge NSView *)raw;
            if (![view isKindOfClass:NSView.class] || !ecPopupOwnerReady(view.window) ||
                NSWorkspace.sharedWorkspace.isVoiceOverEnabled) return NULL;
            NSPoint point = NSEvent.mouseLocation;
            if (button) {
                NSPoint local = button.pointValue;
                if (!view.isFlipped) local.y = NSHeight(view.bounds)-local.y;
                if (!NSPointInRect(local,view.bounds)) return NULL;
                point = [view.window convertPointToScreen:[view convertPoint:local toView:nil]];
            }
            // A command can be chosen in the outgoing menu outside the list.
            // Require its original active owner on the same display. Normal
            // context clicks must always hit the owner's own view.
            if (view.isHiddenOrHasHiddenAncestor || (!folderPicker && !button && !ecPopupHit(view,point))) return NULL;
            NSScreen *screen = nil;
            for (NSScreen *s in NSScreen.screens) {
                if (NSPointInRect(point,s.frame)) { screen = s; break; }
            }
            if (!screen || (folderPicker && !NSIntersectsRect(screen.frame,view.window.frame)) ||
                !ecPopupClick(screen.frame,screen.visibleFrame,point,
                    [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue],out)) return NULL;
            [ecContextPopup dismiss];
            popup.context = YES;
            popup.folderPicker = folderPicker;
            popup.owner = view.window;
            popup.triggerView = view;
            popup.ownerFrame = view.window.frame;
            popup.screenFrame = screen.frame;
            popup.display = out->display;
            popup.work = screen.visibleFrame;
            popup.anchor = ecPopupScreen(screen.frame,out->trigger);
            ecContextPopup = popup;
            if (![popup observeContext]) { [popup dismiss]; return NULL; }
            return (__bridge_retained void *)popup;
        } @catch (NSException *error) {
            [popup dismiss];
            return NULL;
        }
    }
}

static void *ecCaptureContext(void *raw, ECPopupAnchor *out, BOOL folderPicker) {
    return ecCaptureContextAt(raw,out,folderPicker,nil);
}

void *eaclip_context_capture_button(void *raw, ECPopupAnchor *out, float x, float y) {
    if (!isfinite(x) || !isfinite(y)) return NULL;
    return ecCaptureContextAt(raw,out,NO,[NSValue valueWithPoint:NSMakePoint(x,y)]);
}

// Inline cards share the window's key/visibility guard, never its NSPanel
// attachment. Releasing the Rust anchor removes the monitor on every exit.
bool eaclip_context_inline(void *context, bool rendering) {
    ECAttachedPopup *popup = (__bridge ECAttachedPopup *)context;
    if (!NSThread.isMainThread || !popup || popup.folderPicker || popup.bound ||
        ![popup contextCurrent] || ecPopupMarked(popup.owner.firstResponder)) return false;
    // Keep consuming clicks over the old list until GPUI builds the overlay.
    if (rendering) popup.inlineMenu = YES;
    return true;
}
uint8_t eaclip_inline_menu_key(void *context, bool clear) {
    ECAttachedPopup *popup = (__bridge ECAttachedPopup *)context;
    if (!popup.inlineMenu || ![popup contextCurrent]) return 0;
    if (clear) { [popup.keys removeAllObjects]; return 0; }
    return [popup nextKey];
}

void *eaclip_context_capture(void *raw, ECPopupAnchor *out) {
    return ecCaptureContext(raw,out,NO);
}

void eaclip_context_release(void *context) {
    if (!context) return;
    ECAttachedPopup *popup = (__bridge_transfer ECAttachedPopup *)context;
    if (!popup.bound) [popup dismiss];
}

bool eaclip_context_attach(void *context, void *raw, uint32_t display, ECPopupRect frame) {
    if (!NSThread.isMainThread || !context || !raw || frame.width <= 0 || frame.height <= 0)
        return false;
    ECAttachedPopup *popup = (__bridge ECAttachedPopup *)context;
    @try {
        if (popup.bound || !popup.context || display != popup.display || ![popup contextCurrent])
            return false;
        NSView *view = (__bridge NSView *)raw;
        if (![view isKindOfClass:NSView.class] ||
            ![popup bind:view frame:ecPopupScreen(popup.screenFrame,frame)]) return false;
        // GPUI installs its painted regions after attach, in the same turn.
        // Let the app borrow end before orderFront or querying marked text.
        dispatch_async(dispatch_get_main_queue(), ^{
            @try { [popup present]; } @catch (NSException *error) { [popup dismiss]; }
        });
        return true;
    } @catch (NSException *error) {
        [popup dismiss];
        return false;
    }
}

void eaclip_popup_dismiss(void *raw) {
    [ecPopupFor(raw) dismiss];
}

// Resolve the isolated GPUI fixture panel or the exact list view hosting
// an inline menu. Never fall back to the key window or desktop.
uint32_t eaclip_popup_fixture_panel_id(void *raw) {
    if (!NSThread.isMainThread || !raw) return 0;
    const char *flag = getenv("EACLIP_MAC_WORKSPACE_VISUAL");
    if (!flag || flag[0] != '1' || flag[1] != 0) return 0;
    NSView *view = (__bridge NSView *)raw;
    if (![view isKindOfClass:NSView.class]) return 0;
    NSWindow *panel = view.window;
    if (!panel.visible || panel.miniaturized || view.isHiddenOrHasHiddenAncestor) return 0;
    ECAttachedPopup *menu = ecContextPopup;
    BOOL inlineOwner = menu.inlineMenu && menu.triggerView == view && [menu contextCurrent];
    if (!inlineOwner && (![panel isKindOfClass:NSPanel.class] ||
        !(panel.styleMask & NSWindowStyleMaskNonactivatingPanel))) return 0;
    NSInteger number = panel.windowNumber;
    return number > 0 && number <= UINT32_MAX ? (uint32_t)number : 0;
}
void eaclip_popup_clear_keys(void *raw) {
    [ecPopupFor(raw).keys removeAllObjects];
}
uint8_t eaclip_popup_take_key(void *raw) {
    ECAttachedPopup *popup = ecPopupFor(raw);
    return popup.presented && [popup valid] ? [popup nextKey] : 0;
}
bool eaclip_popup_local_pointer(void *raw, int32_t *x, int32_t *y) {
    ECAttachedPopup *popup = ecPopupFor(raw);
    if (!x || !y || ![popup valid]) return false;
    NSPoint p = ecPopupPoint(popup.frame,NSEvent.mouseLocation);
    if (!isfinite(p.x) || !isfinite(p.y) || p.x < INT32_MIN || p.x > INT32_MAX ||
        p.y < INT32_MIN || p.y > INT32_MAX) return false;
    *x = floor(p.x);
    *y = floor(p.y);
    return true;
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
    if ((popup.context && !popup.folderPicker) || ![popup valid] || !popup.presented) return false;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (![popup valid]) return;
        if (popup.folderPicker) {
            // Only an explicit search may transfer key status from the owner.
            // Other key changes are still checked by valid and the tracker.
            [popup.keys removeAllObjects];
            popup.searchRequested = YES;
            [NSNotificationCenter.defaultCenter removeObserver:popup
                name:NSWindowDidResignKeyNotification object:popup.owner];
        }
        [popup.panel makeKeyWindow];
    });
    return true;
}
