// Reuse the capture canvas's display-only card. Never sample the desktop,
// the comparison layer, an undo snapshot or the rendered floating window.
#define RUSTSHOT_LOUPE_DECLARATIONS_ONLY
#import "macos_editor_loupe.h"
#undef RUSTSHOT_LOUPE_DECLARATIONS_ONLY

static BOOL pinCanPick(RSPinPanel *pin) {
    return pin.picture && pin.png.length && !pin.input && !pin.text &&
        !pin.working && !pin.redacting && !pin.privacy.current && !pin.comparison &&
        !pin.finishingPin && !pin.ignoresMouseEvents && pin.visible && !pin.attachedSheet &&
        !pin.scan && !shelf().confirming && !shelf().recent.terminating &&
        !shelf().recent.restoring && [shelf().pins containsObject:pin];
}

// Top-left origin in the actual composite, even when the panel is letterboxed
// or the density of its current display differs from the original capture.
static BOOL pinLoupePixel(CGImageRef source, NSRect frame, NSPoint p, NSPoint *pixel) {
    if (!source || !pinValidPreviewRect(frame) || !isfinite(p.x) || !isfinite(p.y) ||
        !NSPointInRect(p,frame)) return NO;
    size_t w = CGImageGetWidth(source), h = CGImageGetHeight(source);
    if (!w || !h || w > MaxPixels / h) return NO;
    *pixel = NSMakePoint(MIN(w-1,floor((p.x-NSMinX(frame))*w/NSWidth(frame))),
                         MIN(h-1,floor((NSMaxY(frame)-p.y)*h/NSHeight(frame))));
    return YES;
}

// Keep the pointer out of the loupe even next to a screen edge. A child panel
// lets a 90-point-wide pin show the same detail as a full-screen capture.
static NSRect pinLoupeFrame(NSRect work, NSPoint p, NSSize size) {
    if (!pinValidPreviewRect(work) || !NSPointInRect(p,work) ||
        NSWidth(work) < size.width || NSHeight(work) < size.height) return NSZeroRect;
    NSRect best = NSZeroRect;
    CGFloat distance = CGFLOAT_MAX;
    for (int i = 0; i < 4; ++i) {
        CGFloat x = p.x + ((i&1) ? -size.width-18 : 18);
        CGFloat y = p.y + ((i&2) ? 18 : -size.height-18);
        NSRect frame = NSMakeRect(clampValue(floor(x),NSMinX(work),NSMaxX(work)-size.width),
                                  clampValue(floor(y),NSMinY(work),NSMaxY(work)-size.height),
                                  size.width,size.height);
        CGFloat shift = fabs(x-NSMinX(frame)) + fabs(y-NSMinY(frame));
        if (shift < distance && !NSPointInRect(p,NSInsetRect(frame,-6,-6))) {
            best = frame;
            distance = shift;
        }
    }
    return best;
}

@interface RSPinLoupePanel : NSPanel
@end
@implementation RSPinLoupePanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface RSPinLoupe : NSObject
@property(nonatomic,weak) RSPinCanvas *canvas;
@property(nonatomic,weak) NSImage *image;
@property(nonatomic,weak) NSData *png;
@property(nonatomic) NSUInteger epoch, generation;
@property(nonatomic,strong) RSELoupe *card;
@property(nonatomic,strong) RSPinLoupePanel *panel;
@property(nonatomic,strong) NSTimer *timer;
@property(nonatomic) BOOL shift;
#ifdef RUSTSHOT_SMOKE
@property(nonatomic,strong) NSPasteboard *fixtureBoard;
@property(nonatomic) BOOL fixtureOccluded;
#endif
- (instancetype)initForCanvas:(RSPinCanvas *)canvas;
- (void)clear;
- (BOOL)refresh;
- (void)observeShift:(NSEventModifierFlags)flags;
- (void)toggleCoordinates;
- (BOOL)copyColor;
@end

@implementation RSPinLoupe
- (instancetype)initForCanvas:(RSPinCanvas *)canvas {
    if (!(self = [super init])) return nil;
    RSPinPanel *pin = (RSPinPanel *)canvas.window;
    _canvas = canvas;
    _image = pin.picture;
    _png = pin.png;
    _epoch = pin.contentEpoch;
    _generation = shelf().generation;
    _card = [[RSELoupe alloc] initWithFrame:NSMakeRect(0,0,204,238)];
    _card.pin = YES;
    _card.desktop = YES;
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) return self;
#endif
    _shift = !!(NSEvent.modifierFlags & NSEventModifierFlagShift);
    return self;
}
- (void)clear {
    [_timer invalidate];
    _timer = nil;
    if (_panel) {
        [_panel.parentWindow removeChildWindow:_panel];
        [_panel orderOut:nil];
        [_panel close];
        _panel = nil;
    }
    if (_card.tile) _canvas.needsDisplay = YES;
    _card.tile = nil;
    _card.color = _card.coordinates = nil;
    _card.rgb = 0;
    _card.pixel = _card.center = NSZeroPoint;
    _card.copied = NO;
}
- (BOOL)current {
    RSPinCanvas *canvas = _canvas;
    RSPinPanel *pin = (RSPinPanel *)canvas.window;
    return canvas.loupe == self && canvas.tool == RSPick && pinCanPick(pin) && pin.keyWindow &&
        pin.firstResponder == canvas && !canvas.find && !canvas.reading && !canvas.readingRequest &&
        pin.picture == _image && pin.png == _png && pin.contentEpoch == _epoch &&
        shelf().generation == _generation;
}
- (BOOL)position:(NSPoint *)p desktop:(NSPoint *)desktop frame:(NSRect *)frame {
    RSPinCanvas *canvas = _canvas;
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) {
        *p = canvas.pointer;
        *desktop = NSMakePoint(p->x-600,300-p->y);
        *frame = pinLoupeFrame(NSMakeRect(-800,0,800,600),NSMakePoint(p->x-600,p->y),_card.bounds.size);
        return !_fixtureOccluded && !NSIsEmptyRect(*frame);
    }
#endif
    NSWindow *owner = canvas.window;
    NSPoint point = owner.mouseLocationOutsideOfEventStream;
    *p = [canvas convertPoint:point fromView:nil];
    NSPoint global = [owner convertPointToScreen:point];
    if (!NSPointInRect(*p,canvas.bounds) || owner.windowNumber <= 0) return NO;
    NSInteger top = [NSWindow windowNumberAtPoint:global belowWindowWithWindowNumber:0];
    if (_panel && top == _panel.windowNumber)
        top = [NSWindow windowNumberAtPoint:global belowWindowWithWindowNumber:top];
    if (top != owner.windowNumber) return NO;
    NSArray<NSScreen *> *screens = NSScreen.screens;
    for (NSScreen *screen in screens) {
        if (!NSPointInRect(global,screen.frame)) continue;
        *desktop = NSMakePoint(global.x,NSMaxY(screens.firstObject.frame)-global.y);
        *frame = pinLoupeFrame(screen.visibleFrame,global,_card.bounds.size);
        return !NSIsEmptyRect(*frame);
    }
    return NO;
}
- (BOOL)present:(NSRect)frame {
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) return YES;
#endif
    if (!_panel) {
        NSWindow *owner = _canvas.window;
        _panel = [[RSPinLoupePanel alloc] initWithContentRect:frame
            styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
            backing:NSBackingStoreBuffered defer:NO];
        if (!_panel) return NO;
        _panel.releasedWhenClosed = NO;
        _panel.ignoresMouseEvents = YES;
        _panel.excludedFromWindowsMenu = YES;
        _panel.hidesOnDeactivate = NO;
        _panel.restorable = NO;
        _panel.opaque = NO;
        _panel.backgroundColor = NSColor.clearColor;
        _panel.sharingType = NSWindowSharingNone;
        _panel.level = owner.level;
        _panel.animationBehavior = NSWindowAnimationBehaviorNone;
        _panel.contentView = _card;
        [owner addChildWindow:_panel ordered:NSWindowAbove];
        [_panel orderFront:nil];
        // A window can obscure the pointer without sending a mouse event.
        __weak RSPinLoupe *weak = self;
        _timer = [NSTimer timerWithTimeInterval:.12 repeats:YES block:^(NSTimer *timer) {
            RSPinLoupe *loupe = weak;
            if (!loupe || timer != loupe.timer) [timer invalidate];
            else [loupe refresh];
        }];
        [NSRunLoop.mainRunLoop addTimer:_timer forMode:NSRunLoopCommonModes];
    } else if (!NSEqualRects(frame,_panel.frame)) {
        [_panel setFrame:frame display:NO];
    }
    return _panel.visible;
}
- (BOOL)refresh {
    NSPoint p, pixel, desktop;
    NSRect frame;
    if (self.current && [self position:&p desktop:&desktop frame:&frame]) {
        NSImage *image = _image;
        CGImageRef pixels = [image CGImageForProposedRect:NULL context:nil hints:nil];
        NSRect area = imageFrame(_canvas.bounds,image.size);
        BOOL previous = _card.tile != nil;
        if (pinLoupePixel(pixels,area,p,&pixel)) {
            if (!NSEqualPoints(pixel,_card.pixel)) _card.copied = NO;
            if ([_card sample:pixels pixel:pixel desktopPoint:desktop] && self.current &&
                [self present:frame] && self.current) {
                if (!previous) _canvas.needsDisplay = YES;
                return YES;
            }
        }
    }
    [self clear];
    return NO;
}
- (void)observeShift:(NSEventModifierFlags)flags {
    BOOL down = !!(flags & NSEventModifierFlagShift);
    BOOL pressed = down && !_shift;
    _shift = down;
    if (pressed && !(flags & (NSEventModifierFlagControl|NSEventModifierFlagCommand|NSEventModifierFlagOption))
        && self.current) {
        _card.hex = !_card.hex;
        _card.copied = NO;
        [self refresh];
    }
}
- (void)toggleCoordinates {
    if (!self.current) return;
    _card.desktop = !_card.desktop;
    [self refresh];
}
- (BOOL)copyTo:(NSPasteboard *)board expected:(NSInteger)version {
    _card.copied = NO;
    if (!board || version < 0 || ![self refresh] || !self.current ||
        !pinPublishText(board,version,_card.color)) return NO;
    _card.copied = YES;
    _card.needsDisplay = YES;
    return YES;
}
- (BOOL)copyColor {
    if (!self.current) { [self clear]; return NO; }
    @try {
        NSPasteboard *board;
#ifdef RUSTSHOT_SMOKE
        if (pinDirectFixture) board = _fixtureBoard;
        else
#endif
        board = NSPasteboard.generalPasteboard;
        if ([self copyTo:board expected:board.changeCount]) return YES;
    } @catch (NSException *exception) { [self clear]; }
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) return NO;
#endif
    [shelf() report:label(@"取色不可用或剪贴板已变化，未复制。", @"Color unavailable or clipboard changed. Nothing copied.")];
    return NO;
}
@end
