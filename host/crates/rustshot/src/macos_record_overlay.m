// A recording canvas contains only transparent pixels and these vector marks.
// It never takes a screen snapshot or installs a global input monitor.
#import "macos_record_overlay.h"
#import "macos_language.h"
#import "macos_display_filter.h"
#import <QuartzCore/QuartzCore.h>
#include <math.h>
#include <unistd.h>

static BOOL matchingWindow(CGWindowID requested, CGWindowID actual, pid_t owner) {
    return requested != kCGNullWindowID && actual == requested && owner == getpid();
}

SCContentFilter *rustshotMovieOverlayFilter(SCShareableContent *content, SCDisplay *display,
                                            CGWindowID windowID) {
    for (SCWindow *window in content.windows) {
        SCRunningApplication *app = window.owningApplication;
        if (app && matchingWindow(windowID, window.windowID, app.processID)) {
            // The one exception is the drawing surface. Excluding the process
            // also excludes history, pins and controls created after startup.
            SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:display
                excludingApplications:@[app] exceptingWindows:@[window]];
            filter.includeMenuBar = NO;
            return filter;
        }
    }
    // Do not fall back to an unfiltered display or expose every app window.
    return nil;
}

// AppKit uses bottom-left global points. The editor supplies physical pixels
// with a top-left origin on the selected screen, including on Retina displays.
static CGRect overlayFrame(CGRect screen, CGRect selection, CGSize size) {
    if (CGSizeEqualToSize(size, CGSizeZero)) return screen;
    double sx = screen.size.width / size.width, sy = screen.size.height / size.height;
    return CGRectMake(screen.origin.x + selection.origin.x * sx,
                      CGRectGetMaxY(screen) - CGRectGetMaxY(selection) * sy,
                      selection.size.width * sx, selection.size.height * sy);
}

static NSString *inkText(NSString *zh, NSString *en) {
    return rsUIIsChinese() ? zh : en;
}

typedef NS_ENUM(NSInteger, InkTool) {
    InkPass, InkPen, InkArrow, InkBox, InkHighlight, InkLine, InkEllipse, InkToolCount
};
static const CGFloat palette[][3] = {
    {1,.18,.19}, {1,.84,.04}, {.13,.92,.42}, {.12,.55,1}, {1,1,1}, {0,0,0},
    {1,.49,.11}, {.75,.44,1}
};
static const CGFloat widths[][4] = { {2, 3.5, 6, 10}, {8, 14, 22, 32} };
static const CGFloat opacities[] = {.35, .6, .8, 1};
typedef struct { NSUInteger colour, weight, opacity; } InkStyle;

static BOOL validStyle(InkStyle style) {
    return style.colour < sizeof(palette)/sizeof(*palette) &&
           style.weight < sizeof(widths[0])/sizeof(CGFloat) &&
           style.opacity < sizeof(opacities)/sizeof(CGFloat);
}

static BOOL freehand(InkTool tool) {
    return tool == InkPen || tool == InkHighlight;
}

static CGPoint inkPoint(CGPoint point, CGSize bounds) {
    return CGPointMake(MAX(0, MIN(point.x, bounds.width)), MAX(0, MIN(point.y, bounds.height)));
}

static CGPoint inkEnd(InkTool tool, CGPoint a, CGPoint point, CGSize bounds, BOOL shift) {
    CGPoint b = inkPoint(point, bounds);
    if (!shift || freehand(tool)) return b;
    CGFloat dx = b.x - a.x, dy = b.y - a.y;
    if (tool == InkLine || tool == InkArrow) {
        // Nearest 45-degree direction. Keep constrained endpoints inside the ROI.
        if (fabs(dy) <= fabs(dx) * .41421356) return CGPointMake(b.x, a.y);
        if (fabs(dx) <= fabs(dy) * .41421356) return CGPointMake(a.x, b.y);
    }
    CGFloat side = MIN(fabs(dx), fabs(dy));
    return CGPointMake(a.x + copysign(side, dx), a.y + copysign(side, dy));
}

@interface EaClipInkMark : NSObject
@property(nonatomic) InkTool tool;
@property(nonatomic) InkStyle style;
@property(nonatomic) CGPoint start, end;
@property(nonatomic, readonly) CGFloat stroke, head;
- (void)extend:(CGPoint)point;
- (void)paint:(CGContextRef)context;
@end

@implementation EaClipInkMark {
    CGMutablePathRef _path;
    NSUInteger _points;
}

- (void)dealloc {
    if (_path) CGPathRelease(_path);
}

- (CGFloat)stroke { return widths[self.tool == InkHighlight][self.style.weight]; }
- (CGFloat)head { return self.tool == InkArrow ? MAX(12, self.stroke * 4) : 0; }

- (void)extend:(CGPoint)point {
    if (freehand(self.tool)) {
        if (_points >= 8192 || hypot(point.x - self.end.x, point.y - self.end.y) < .5) return;
        if (!_path) {
            _path = CGPathCreateMutable();
            if (!_path) return;
            CGPathMoveToPoint(_path, NULL, self.start.x, self.start.y);
        }
        CGPathAddLineToPoint(_path, NULL, point.x, point.y);
        ++_points;
    }
    self.end = point;
}

- (void)paint:(CGContextRef)c {
    if (self.tool <= InkPass || self.tool >= InkToolCount || !validStyle(self.style)) return;
    const CGFloat *rgb = palette[self.style.colour];
    CGFloat stroke = self.stroke, alpha = opacities[self.style.opacity];
    CGContextSetRGBStrokeColor(c, rgb[0], rgb[1], rgb[2], alpha);
    CGContextSetRGBFillColor(c, rgb[0], rgb[1], rgb[2], alpha);
    CGContextSetLineWidth(c, stroke);
    CGContextSetLineCap(c, kCGLineCapRound);
    CGContextSetLineJoin(c, kCGLineJoinRound);
    CGPoint a = self.start, b = self.end;
    if (CGPointEqualToPoint(a,b) && !_path) {
        CGContextFillEllipseInRect(c, CGRectMake(a.x-stroke/2, a.y-stroke/2, stroke, stroke));
    } else if ((self.tool == InkBox || self.tool == InkEllipse) && a.x != b.x && a.y != b.y) {
        CGRect rect = CGRectStandardize(CGRectMake(a.x, a.y, b.x-a.x, b.y-a.y));
        if (self.tool == InkBox) CGContextStrokeRect(c, rect);
        else CGContextStrokeEllipseInRect(c, rect);
    } else if (!freehand(self.tool)) {
        CGContextMoveToPoint(c, a.x, a.y);
        CGContextAddLineToPoint(c, b.x, b.y);
        if (self.tool == InkArrow) {
            CGFloat angle = atan2(b.y-a.y, b.x-a.x);
            CGFloat length = MIN(self.head, hypot(b.x-a.x, b.y-a.y));
            CGContextMoveToPoint(c, b.x-length*cos(angle-.45), b.y-length*sin(angle-.45));
            CGContextAddLineToPoint(c, b.x, b.y);
            CGContextAddLineToPoint(c, b.x-length*cos(angle+.45), b.y-length*sin(angle+.45));
        }
        CGContextStrokePath(c);
    } else if (_path) {
        CGContextAddPath(c, _path);
        CGContextStrokePath(c);
    }
}
@end

// Keep the captured window in the stream while hiding the drawing. Closing
// and reopening the surface would invalidate the filter's window ID.
@interface EaClipInkDrawing : NSObject
@property(nonatomic, readonly) NSArray<EaClipInkMark *> *marks;
@property(nonatomic, strong) EaClipInkMark *draft;
@property(nonatomic) BOOL concealed;
@property(nonatomic) InkTool tool;
@property(nonatomic) InkStyle style;
@property(nonatomic, readonly) BOOL acceptsInk;
- (BOOL)beginAt:(CGPoint)point bounds:(CGSize)bounds;
- (void)finish;
- (void)undo;
- (void)redo;
- (void)clear;
- (void)paint:(CGContextRef)context dirty:(CGRect)dirty;
@end

@implementation EaClipInkDrawing {
    // Finished paths never change. Snapshots share them, so undoing Clear
    // restores the entire group without making copies of its vector data.
    NSMutableArray<NSArray<EaClipInkMark *> *> *_states;
    NSUInteger _index;
    InkStyle _normal, _highlight;
}
- (instancetype)init {
    if ((self = [super init])) {
        _states = [NSMutableArray arrayWithObject:@[]];
        _normal = (InkStyle){0, 1, 3};
        _highlight = (InkStyle){1, 1, 0};
    }
    return self;
}
- (NSArray<EaClipInkMark *> *)marks { return _states[_index]; }
- (InkStyle)style { return self.tool == InkHighlight ? _highlight : _normal; }
- (void)setStyle:(InkStyle)style {
    if (self.concealed || !validStyle(style)) return;
    if (self.tool == InkHighlight) _highlight = style;
    else _normal = style;
}
- (void)setTool:(InkTool)tool {
    self.draft = nil;
    _tool = !self.concealed && tool > InkPass && tool < InkToolCount ? tool : InkPass;
}
- (BOOL)acceptsInk { return self.tool != InkPass && !self.concealed; }
- (void)setConcealed:(BOOL)value {
    _concealed = value;
    if (value) self.tool = InkPass;
}
- (BOOL)beginAt:(CGPoint)point bounds:(CGSize)bounds {
    if (!self.acceptsInk || self.marks.count >= 256) return NO;
    EaClipInkMark *mark = [EaClipInkMark new];
    mark.tool = self.tool;
    mark.style = self.style;
    mark.start = mark.end = inkPoint(point, bounds);
    self.draft = mark;
    return YES;
}
- (void)commit:(NSArray<EaClipInkMark *> *)marks {
    while (_states.count > _index + 1) [_states removeLastObject];
    [_states addObject:marks];
    // Every clear starts a disjoint group. Keep at most 256 distinct marks
    // even when the user repeatedly fills the canvas and clears it.
    NSUInteger retained = marks.count;
    for (NSUInteger i = _states.count - 1; i > 0; --i) {
        if (!_states[i].count) retained += _states[i-1].count;
        if (retained > 256) {
            [_states removeObjectsInRange:NSMakeRange(0, i)];
            break;
        }
    }
    _index = _states.count - 1;
}
- (void)finish {
    if (self.acceptsInk && self.draft && self.marks.count < 256) {
        [self commit:[self.marks arrayByAddingObject:self.draft]];
    }
    self.draft = nil;
}
- (void)undo {
    if (self.concealed) return;
    if (self.draft) self.draft = nil;
    else if (_index) --_index;
}
- (void)redo {
    if (!self.concealed && !self.draft && _index + 1 < _states.count) ++_index;
}
- (void)clear {
    if (self.concealed) return;
    self.draft = nil;
    if (self.marks.count) [self commit:@[]];
}
- (void)paint:(CGContextRef)context dirty:(CGRect)dirty {
    CGContextSaveGState(context);
    CGContextClipToRect(context, dirty);
    CGContextClearRect(context, dirty);
    if (!self.concealed) {
        for (EaClipInkMark *mark in self.marks) [mark paint:context];
        [self.draft paint:context];
    }
    CGContextRestoreGState(context);
}
@end

// The only captured view. The toolbar, hit target and keyboard focus all
// belong to separate excluded panels. Switching to pass-through orders the
// input panel out, restoring key focus without reopening this window.
@interface EaClipInkView : NSView
@property(nonatomic, strong) EaClipInkDrawing *drawing;
@end

@implementation EaClipInkView
- (BOOL)isFlipped { return YES; }
- (BOOL)isOpaque { return NO; }
- (void)drawRect:(NSRect)dirty {
    [self.drawing paint:NSGraphicsContext.currentContext.CGContext dirty:dirty];
}
@end

// Function-layer keys arrive as the standard Mac virtual key codes with
// Fn optionally set. Do not inspect characters, install event monitors or
// claim modified shortcuts. A held F9 must never stop the session it started.
static BOOL dispatchRecordKey(id<EaClipRecordKeyTarget> target, NSWindow *window, NSEvent *event,
                              BOOL focused, NSResponder *responder) {
    if (!target || !window || !focused || event.type != NSEventTypeKeyDown ||
        event.windowNumber != window.windowNumber || window.attachedSheet ||
        (event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagOption |
                                NSEventModifierFlagShift | NSEventModifierFlagControl))) return NO;
    EaClipRecordKey key;
    switch (event.keyCode) {
        case 0x65: key = RSRecordF9; break;
        case 0x6d: key = RSRecordF10; break;
        default: return NO;
    }
    if ([responder isKindOfClass:NSText.class] || [responder isKindOfClass:NSTextField.class] ||
        [responder conformsToProtocol:@protocol(NSTextInputClient)]) return NO;
    // A system save panel can host remote file/name editors. Require our
    // own options area to be first responder, even for a key equivalent.
    if (![window isKindOfClass:EaClipRecordPanel.class] &&
        ![responder isKindOfClass:EaClipRecordAccessory.class]) return NO;
    return event.isARepeat || [target recordKey:key inWindow:window];
}

static BOOL recordShortcut(id<EaClipRecordKeyTarget> target, NSWindow *window, NSEvent *event) {
    return dispatchRecordKey(target, window, event, window.isKeyWindow && window.visible &&
        (!NSApp.modalWindow || NSApp.modalWindow == window), window.firstResponder);
}

#ifdef RUSTSHOT_SMOKE
// Inject only synthetic function keys. A hidden panel cannot actually be key,
// so supply its focus and responder without bringing a window on screen.
BOOL rustshotTestRecordKey(NSWindow *window, unsigned short code, NSEventModifierFlags flags,
                           BOOL repeat, BOOL focused, NSResponder *responder) {
    if (!window || window.visible) return NO;
    id<EaClipRecordKeyTarget> target = [window isKindOfClass:EaClipRecordPanel.class] ?
        ((EaClipRecordPanel *)window).recordTarget : ((EaClipRecordAccessory *)window.contentView).recordTarget;
    if (!target) return NO;
    unichar key = code == 0x65 ? NSF9FunctionKey : NSF10FunctionKey;
    NSString *text = [NSString stringWithCharacters:&key length:1];
    NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:flags timestamp:1 windowNumber:window.windowNumber context:nil
        characters:text charactersIgnoringModifiers:text isARepeat:repeat keyCode:code];
    if (!event || recordShortcut(target,window,event)) return NO;
    return dispatchRecordKey(target,window,event,focused,responder);
}
#endif

@implementation EaClipRecordAccessory
- (BOOL)acceptsFirstResponder { return YES; }
- (void)focusOptions:(id)sender {
    if (self.window.isKeyWindow && !self.window.attachedSheet) [self.window makeFirstResponder:self];
}
- (void)mouseDown:(NSEvent *)event { [self focusOptions:nil]; }
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    return recordShortcut(self.recordTarget, self.window, event) || [super performKeyEquivalent:event];
}
- (void)keyDown:(NSEvent *)event {
    if (!recordShortcut(self.recordTarget, self.window, event)) [super keyDown:event];
}
@end

@implementation EaClipRecordPanel
- (BOOL)canBecomeKeyWindow { return !self.ignoresMouseEvents; }
- (BOOL)canBecomeMainWindow { return NO; }
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    return recordShortcut(self.recordTarget, self, event) || [super performKeyEquivalent:event];
}
- (void)sendEvent:(NSEvent *)event {
    // A focused button can consume a plain function key before keyDown:
    // reaches the end of the responder chain. Route only this panel's keys.
    if (event.type == NSEventTypeKeyDown && recordShortcut(self.recordTarget, self, event)) return;
    [super sendEvent:event];
}
@end

typedef NS_ENUM(NSInteger, InkKey) { InkNone, InkLeave, InkUndo, InkRedo };
static InkKey inkKey(BOOL active, NSString *key, NSEventModifierFlags flags) {
    if (!active) return InkNone;
    flags &= NSEventModifierFlagCommand | NSEventModifierFlagShift |
             NSEventModifierFlagOption | NSEventModifierFlagControl;
    if (!flags && [key isEqualToString:@"\x1b"]) return InkLeave;
    if ([key.lowercaseString isEqualToString:@"z"]) {
        if (flags == NSEventModifierFlagCommand) return InkUndo;
        if (flags == (NSEventModifierFlagCommand | NSEventModifierFlagShift)) return InkRedo;
    }
    return InkNone;
}

@interface EaClipInkInput : NSView
@property(nonatomic, weak) EaClipInkView *canvas;
@property(nonatomic, weak) NSSegmentedControl *switcher;
@end

@implementation EaClipInkInput
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)acceptsFirstResponder { return self.canvas.drawing.acceptsInk; }
- (BOOL)needsPanelToBecomeKey { return YES; }
- (void)resetCursorRects {
    [self addCursorRect:self.bounds cursor:NSCursor.crosshairCursor];
}
- (void)leave {
    self.switcher.selectedSegment = InkPass;
    [self.switcher sendAction:self.switcher.action to:self.switcher.target];
}
- (BOOL)handleKey:(NSEvent *)event {
    if (event.type != NSEventTypeKeyDown) return NO;
    InkKey key = inkKey(self.window.isKeyWindow && self.canvas.drawing.acceptsInk,
                        event.charactersIgnoringModifiers, event.modifierFlags);
    if (key == InkNone) return NO;
    if (!event.isARepeat) {
        if (key == InkLeave) [self leave];
        if (key == InkUndo) [self.canvas.drawing undo];
        if (key == InkRedo) [self.canvas.drawing redo];
        self.canvas.needsDisplay = YES;
    }
    return YES;
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    return [self handleKey:event] || [super performKeyEquivalent:event];
}
- (void)keyDown:(NSEvent *)event {
    if (![self handleKey:event]) [super keyDown:event];
}
- (void)cancelOperation:(id)sender {
    if (self.window.isKeyWindow && self.canvas.drawing.acceptsInk) [self leave];
}

- (void)mouseDown:(NSEvent *)event {
    EaClipInkDrawing *drawing = self.canvas.drawing;
    if (!drawing.acceptsInk) return;
    if (event.modifierFlags & NSEventModifierFlagControl) { [self leave]; return; }
    [self.window makeFirstResponder:self];
    CGPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    if (![drawing beginAt:point bounds:self.bounds.size]) { NSBeep(); return; }
    EaClipInkMark *mark = drawing.draft;
    CGFloat margin = mark.stroke / 2 + 2;
    [self.canvas setNeedsDisplayInRect:NSMakeRect(mark.start.x - margin, mark.start.y - margin,
                                                 2 * margin, 2 * margin)];
}

- (void)mouseDragged:(NSEvent *)event {
    EaClipInkMark *mark = self.canvas.drawing.draft;
    if (!mark) return;
    CGPoint before = mark.end;
    CGPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    [mark extend:inkEnd(mark.tool, mark.start, point, self.bounds.size,
                        (event.modifierFlags & NSEventModifierFlagShift) != 0)];
    if (CGPointEqualToPoint(before, mark.end)) return;
    // Redraw only the new line segment or the old/new shape bounds.
    NSRect region = NSMakeRect(before.x, before.y, 1, 1);
    region = NSUnionRect(region, NSMakeRect(mark.end.x, mark.end.y, 1, 1));
    if (!freehand(mark.tool))
        region = NSUnionRect(region, NSMakeRect(mark.start.x, mark.start.y, 1, 1));
    CGFloat margin = mark.head + mark.stroke + 2;
    [self.canvas setNeedsDisplayInRect:NSInsetRect(region, -margin, -margin)];
}

- (void)mouseUp:(NSEvent *)event {
    if (!self.canvas.drawing.draft) return;
    [self mouseDragged:event];
    [self.canvas.drawing finish];
}

- (void)rightMouseDown:(NSEvent *)event { [self leave]; }
@end

static NSScreen *movieScreen(uint32_t display) {
    for (NSScreen *screen in NSScreen.screens) {
        if ([screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue] == display) return screen;
    }
    return nil;
}

static NSPanel *moviePanel(NSRect frame, NSInteger level, BOOL input) {
    Class panelClass = input ? EaClipRecordPanel.class : NSPanel.class;
    NSPanel *panel = [[panelClass alloc] initWithContentRect:frame
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    panel.releasedWhenClosed = NO;
    panel.hidesOnDeactivate = NO;
    panel.level = level;
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                               NSWindowCollectionBehaviorFullScreenAuxiliary |
                               NSWindowCollectionBehaviorIgnoresCycle;
    return panel;
}

typedef NS_ENUM(NSUInteger, InkGroup) {
    InkTools, InkColours, InkWeights, InkOpacity, InkActions, InkVisibility, InkGroupCount
};

typedef struct {
    CGRect controls[InkGroupCount];
    CGSize size;
    CGRect frame;
} InkLayout;

static CGRect keepInside(CGRect rect, CGRect visible) {
    rect.origin.x = MAX(CGRectGetMinX(visible), MIN(rect.origin.x, CGRectGetMaxX(visible)-rect.size.width));
    rect.origin.y = MAX(CGRectGetMinY(visible), MIN(rect.origin.y, CGRectGetMaxY(visible)-rect.size.height));
    return rect;
}

// This panel belongs to the excluded app, never to the recorded ink surface.
// Keep it below the selected area where possible, away from the ink toolbar.
@implementation EaClipRecordBar {
    NSButton *_pause, *_stop, *_hide;
}
- (instancetype)initForRecording:(id<EaClipRecordKeyTarget>)target {
    if ((self = [super initWithContentRect:NSMakeRect(0,0,292,44)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO])) {
        self.recordTarget = target;
        self.releasedWhenClosed = NO;
        self.hidesOnDeactivate = NO;
        self.movableByWindowBackground = YES;
        self.level = NSFloatingWindowLevel + 5;
        self.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
        self.opaque = NO;
        self.backgroundColor = NSColor.clearColor;
        self.hasShadow = YES;
        NSView *box = self.contentView;
        box.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
        box.wantsLayer = YES;
        box.layer.cornerRadius = 11;
        box.layer.backgroundColor = [NSColor colorWithWhite:.13 alpha:.97].CGColor;
        CALayer *dot = [CALayer layer];
        dot.frame = CGRectMake(10,17,10,10);
        dot.cornerRadius = 5;
        dot.backgroundColor = NSColor.systemRedColor.CGColor;
        [box.layer addSublayer:dot];
        _pause = [NSButton buttonWithTitle:@"" target:self action:@selector(control:)];
        _stop = [NSButton buttonWithTitle:@"" target:self action:@selector(control:)];
        _hide = [NSButton buttonWithTitle:@"−" target:self action:@selector(orderOut:)];
        _pause.frame = NSMakeRect(24,6,123,32);
        _stop.frame = NSMakeRect(147,6,103,32);
        _hide.frame = NSMakeRect(250,6,36,32);
        for (NSButton *button in @[_pause, _stop, _hide]) [box addSubview:button];
        [self updatePaused:NO pauseEnabled:NO stopEnabled:NO];
    }
    return self;
}
- (void)control:(NSButton *)button {
    if (self.visible && button.enabled && (button == _pause || button == _stop))
        [self.recordTarget recordKey:button == _pause ? RSRecordF10 : RSRecordF9 inWindow:self];
}
- (void)updatePaused:(BOOL)paused pauseEnabled:(BOOL)canPause stopEnabled:(BOOL)canStop {
    self.title = inkText(@"录屏控制条", @"Recording Controls");
    _pause.title = paused ? inkText(@"继续  F10", @"Resume  F10") : inkText(@"暂停  F10", @"Pause  F10");
    _stop.title = inkText(@"停止  F9", @"Stop  F9");
    _pause.enabled = canPause;
    _stop.enabled = canStop;
    _stop.toolTip = inkText(@"停止并保存录屏", @"Stop and save the recording");
    _hide.accessibilityLabel = _hide.toolTip = inkText(@"隐藏控制条，点菜单栏录屏状态可再次显示",
        @"Hide controls. Show them again from the recording menu in the menu bar.");
}
- (void)showOnDisplay:(uint32_t)display pixels:(CGRect)selection imageSize:(CGSize)size {
    NSScreen *screen = movieScreen(display);
    if (!screen || self.visible) return;
    NSRect frame = self.frame, area = overlayFrame(screen.frame, selection, size);
    NSRect visible = screen.visibleFrame;
    if (NSWidth(visible) < NSWidth(frame) || NSHeight(visible) < NSHeight(frame)) return;
    frame.origin = NSMakePoint(round(NSMidX(area)-NSWidth(frame)/2), NSMinY(area)-NSHeight(frame)-8);
    if (NSMinY(frame) < NSMinY(visible)) frame.origin.y = NSMinY(area)+10;
    [self setFrame:keepInside(frame,visible) display:NO];
    [self orderFrontRegardless];
}
#ifdef RUSTSHOT_SMOKE
- (BOOL)checkOffscreenPaused:(BOOL)paused enabled:(BOOL)enabled {
    NSString *label = paused ? inkText(@"继续",@"Resume") : inkText(@"暂停",@"Pause");
    for (NSButton *button in @[_pause,_stop,_hide]) {
        if (button.target != self || !button.action ||
            !NSContainsRect(self.contentView.bounds,button.frame)) return NO;
    }
    return !self.visible && self.recordTarget && self.canBecomeKeyWindow &&
        !NSIntersectsRect(_pause.frame,_stop.frame) && !NSIntersectsRect(_stop.frame,_hide.frame) &&
        [_pause.title hasPrefix:label] && [_pause.title containsString:@"F10"] &&
        [_stop.title containsString:@"F9"] && _hide.enabled &&
        _pause.enabled == enabled && _stop.enabled == enabled;
}
#endif
@end

// Anchor on the chosen region, clamped to the visible desktop so that even
// a tiny selection at the edge of a secondary display has a usable Cancel.
static CGRect countdownFrame(CGRect visible, CGRect area) {
    if (CGRectIsEmpty(area) || visible.size.width < 248 || visible.size.height < 76)
        return CGRectZero;
    return keepInside(CGRectMake(round(CGRectGetMidX(area))-124, round(CGRectGetMidY(area))-38,
                                 248, 76), visible);
}

@implementation EaClipRecordCountdown {
    uint32_t _display;
    NSRect _screenFrame;
    CGFloat _scale;
    EaClipRecordPanel *_panel;
    NSTextField *_digits, *_title, *_hint;
    NSButton *_cancel;
}

- (NSWindow *)window { return _panel; }

- (void)updateSeconds:(int)seconds {
    _digits.stringValue = [NSString stringWithFormat:@"%d",seconds];
    _title.stringValue = inkText(@"即将录屏",@"Recording soon");
    _cancel.title = inkText(@"取消",@"Cancel");
    _hint.stringValue = inkText(@"F9 取消", @"F9 to cancel");
    _cancel.toolTip = inkText(@"取消倒计时  F9", @"Cancel countdown  F9");
    _panel.title = _title.stringValue;
    _digits.accessibilityLabel = [NSString stringWithFormat:
        inkText(@"%d 秒后开始录屏",@"Recording starts in %d s"), seconds];
}

- (void)prepareAt:(NSRect)frame seconds:(int)seconds target:(id)target cancel:(SEL)action {
    _panel = (EaClipRecordPanel *)moviePanel(frame, NSFloatingWindowLevel + 5, YES);
    _panel.recordTarget = target;
    _panel.hasShadow = YES;
    _panel.becomesKeyOnlyIfNeeded = NO;
    NSView *box = _panel.contentView;
    box.wantsLayer = YES;
    box.layer.cornerRadius = 17;
    box.layer.backgroundColor = [NSColor colorWithWhite:.10 alpha:.96].CGColor;
    box.layer.borderColor = [NSColor colorWithWhite:1 alpha:.18].CGColor;
    box.layer.borderWidth = 1;
    _digits = [NSTextField labelWithString:@""];
    _digits.frame = NSMakeRect(10, 14, 60, 48);
    _digits.font = [NSFont monospacedDigitSystemFontOfSize:38 weight:NSFontWeightSemibold];
    _digits.textColor = NSColor.whiteColor;
    _digits.alignment = NSTextAlignmentCenter;
    [box addSubview:_digits];
    _title = [NSTextField labelWithString:@""];
    _title.font = [NSFont systemFontOfSize:13 weight:NSFontWeightMedium];
    _title.textColor = NSColor.whiteColor;
    _title.frame = NSMakeRect(71, 37, 99, 20);
    [box addSubview:_title];
    _hint = [NSTextField labelWithString:@""];
    _hint.frame = NSMakeRect(71, 18, 99, 18);
    _hint.font = [NSFont systemFontOfSize:12];
    _hint.textColor = [NSColor colorWithWhite:.85 alpha:1];
    [box addSubview:_hint];
    _cancel = [NSButton buttonWithTitle:@"" target:target action:action];
    _cancel.frame = NSMakeRect(171, 22, 70, 32);
    // A press just before zero must win even if mouse-up is delivered late.
    [_cancel sendActionOn:NSEventMaskLeftMouseDown];
    [box addSubview:_cancel];
    [self updateSeconds:seconds];
}

- (BOOL)showOnDisplay:(uint32_t)display pixels:(CGRect)selection imageSize:(CGSize)size
              seconds:(int)seconds target:(id)target cancel:(SEL)action {
    NSScreen *screen = movieScreen(display);
    if (!screen) return NO;
    _display = display;
    _screenFrame = screen.frame;
    _scale = screen.backingScaleFactor;
    NSRect area = overlayFrame(_screenFrame, selection, size);
    if (!NSContainsRect(NSInsetRect(_screenFrame, -.5, -.5), area)) return NO;
    NSRect frame = countdownFrame(screen.visibleFrame, area);
    if (NSIsEmptyRect(frame)) return NO;
    [self prepareAt:frame seconds:seconds target:target cancel:action];
    [_panel orderFrontRegardless];
    if (NSApp.isActive && !NSApp.modalWindow) [_panel makeKeyWindow];
    [_panel displayIfNeeded];
    return _panel.visible;
}

- (BOOL)matchesDisplay {
    NSScreen *screen = movieScreen(_display);
    return screen && NSEqualRects(screen.frame, _screenFrame) && screen.backingScaleFactor == _scale;
}

- (void)close {
    _cancel.target = nil;
    _cancel.action = NULL;
    _panel.recordTarget = nil;
    [_panel orderOut:nil];
    [_panel close];
    _panel = nil;
    _cancel = nil;
    _digits = _title = _hint = nil;
}
#ifdef RUSTSHOT_SMOKE
- (BOOL)checkOffscreenSeconds:(int)seconds {
    return !_panel.visible && _panel && _cancel.target && _cancel.action &&
        _title.stringValue.length && _cancel.title.length && _digits.stringValue.intValue == seconds &&
        [_hint.stringValue containsString:@"F9"] && !NSIntersectsRect(_title.frame, _hint.frame) &&
        NSContainsRect(_panel.contentView.bounds, _cancel.frame) &&
        !NSIntersectsRect(_title.frame, _cancel.frame) && !NSIntersectsRect(_digits.frame, _title.frame);
}
- (BOOL)pressCancelForTest {
    return _cancel.action && [_cancel sendAction:_cancel.action to:_cancel.target];
}
#endif
@end

#ifdef RUSTSHOT_SMOKE
@implementation EaClipOffscreenCountdown
- (BOOL)showOnDisplay:(uint32_t)display pixels:(CGRect)selection imageSize:(CGSize)size
              seconds:(int)seconds target:(id)target cancel:(SEL)action {
    [self prepareAt:NSMakeRect(0,0,248,76) seconds:seconds target:target cancel:action];
    return [self checkOffscreenSeconds:seconds];
}
- (BOOL)matchesDisplay { return !_displayGone; }
@end
#endif

static InkLayout inkLayout(CGRect visible, CGRect area) {
    // Keep the drag grip and controls reachable on portrait/small displays.
    // Wrap whole groups first, scaling down only on an exceptionally small screen.
    InkLayout layout = {0};
    const CGFloat sizes[] = {236, 206, 125, 158, 106, 40};
    CGFloat x = 21, y = 8, width = 0;
    CGFloat limit = visible.size.width >= 930 ? 930 : visible.size.width >= 478 ? 478 : 268;
    for (NSUInteger i = 0; i < InkGroupCount; ++i) {
        if (x + sizes[i] + 8 > limit) { x = 21; y += 34; }
        layout.controls[i] = CGRectMake(x, y, sizes[i], 28);
        x += sizes[i] + 6;
        width = MAX(width, x + 2);
    }
    layout.size = CGSizeMake(width, y + 36);
    CGFloat scale = MIN(1, MIN(visible.size.width / width, visible.size.height / layout.size.height));
    CGFloat w = width * scale, h = layout.size.height * scale;
    x = CGRectGetMidX(area) - w/2;
    y = CGRectGetMaxY(area) + 8;
    if (y + h > CGRectGetMaxY(visible)) y = CGRectGetMinY(area) - h - 8;
    if (y < CGRectGetMinY(visible)) y = CGRectGetMaxY(visible) - h - 10;
    layout.frame = keepInside(CGRectMake(x,y,w,h), visible);
    return layout;
}

static NSImage *inkDot(NSColor *colour, CGFloat diameter, NSString *name) {
    NSImage *image = [NSImage imageWithSize:NSMakeSize(16,16) flipped:NO drawingHandler:^BOOL(NSRect rect) {
        CGFloat edge = (16 - diameter) / 2;
        NSBezierPath *dot = [NSBezierPath bezierPathWithOvalInRect:NSInsetRect(rect, edge, edge)];
        [colour setFill];
        [dot fill];
        if (diameter == 14) {
            [[NSColor colorWithWhite:1 alpha:.45] setStroke];
            [dot stroke];
        }
        return YES;
    }];
    image.accessibilityDescription = name;
    return image;
}

static NSSegmentedControl *inkIcons(NSArray<NSString *> *symbols, NSArray<NSString *> *tips,
                                    NSSegmentSwitchTracking tracking, id target, SEL action) {
    NSSegmentedControl *control = [[NSSegmentedControl alloc] initWithFrame:NSZeroRect];
    control.segmentCount = symbols.count;
    control.trackingMode = tracking;
    control.target = target;
    control.action = action;
    for (NSUInteger i = 0; i < symbols.count; ++i) {
        NSImage *icon = [NSImage imageWithSystemSymbolName:symbols[i] accessibilityDescription:tips[i]];
        [control setLabel:icon ? @"" : [tips[i] substringToIndex:1] forSegment:i];
        [control setImage:icon forSegment:i];
        [control setToolTip:tips[i] forSegment:i];
    }
    return control;
}

@interface EaClipRecordOverlay () <NSWindowDelegate>
- (BOOL)readDisplay:(uint32_t)display frame:(NSRect *)frame scale:(CGFloat *)scale;
@end

@implementation EaClipRecordOverlay {
    uint32_t _display;
    NSRect _screenFrame;
    CGFloat _backingScale;
    NSPanel *_surface;
    EaClipRecordPanel *_toolbar, *_inputPanel;
    EaClipInkView *_canvas;
    EaClipInkInput *_input;
    NSArray<NSControl *> *_controls;
    NSSegmentedControl *_tools, *_colours, *_weights, *_opacity;
    BOOL _placing;
}

- (CGWindowID)windowID {
    NSInteger number = _surface.windowNumber;
    return number > 0 && number <= UINT32_MAX ? (CGWindowID)number : kCGNullWindowID;
}

- (BOOL)acceptsRecordKeyInWindow:(NSWindow *)window {
    if (!window || _canvas.drawing.draft) return NO;
    if (window == _toolbar) return _toolbar.recordTarget != nil;
    return window == _inputPanel && _inputPanel.recordTarget && !_inputPanel.ignoresMouseEvents &&
        _canvas.drawing.acceptsInk;
}

#ifdef RUSTSHOT_SMOKE
- (NSWindow *)offscreenInputWithDraft:(BOOL)draft {
    if (![self isKindOfClass:EaClipOffscreenRecordOverlay.class]) return nil;
    if (!_surface) {
        _display = 71;
        if (![self readDisplay:_display frame:&_screenFrame scale:&_backingScale]) return nil;
        _surface = moviePanel(_screenFrame, NSFloatingWindowLevel, NO);
        _canvas = [[EaClipInkView alloc] initWithFrame:_surface.contentView.bounds];
        _canvas.drawing = [EaClipInkDrawing new];
        [self prepareControls:NSMakeRect(0,0,930,44)];
        _inputPanel.recordTarget = self.recordTarget;
        _inputPanel.ignoresMouseEvents = NO;
        _canvas.drawing.tool = InkPen;
    }
    if (draft) [_canvas.drawing beginAt:NSMakePoint(8,8) bounds:_canvas.bounds.size];
    else [_canvas.drawing finish];
    return _inputPanel;
}
#endif

- (BOOL)readDisplay:(uint32_t)display frame:(NSRect *)frame scale:(CGFloat *)scale {
    NSScreen *screen = movieScreen(display);
    if (!screen) return NO;
    *frame = screen.frame;
    *scale = screen.backingScaleFactor;
    return YES;
}

- (BOOL)prepareOnDisplay:(uint32_t)display pixels:(CGRect)selection imageSize:(CGSize)imageSize {
    if (![self readDisplay:display frame:&_screenFrame scale:&_backingScale]) return NO;
    _display = display;
    NSRect area = overlayFrame(_screenFrame, selection, imageSize);
    if (NSIsEmptyRect(area) || !NSContainsRect(NSInsetRect(_screenFrame, -.5, -.5), area)) return NO;
    _surface = moviePanel(area, NSFloatingWindowLevel + 2, NO);
    _surface.hasShadow = NO;
    _surface.ignoresMouseEvents = YES;
    _surface.title = inkText(@"EaClip 录屏标注", @"EaClip Recording Annotations");
    _canvas = [[EaClipInkView alloc] initWithFrame:_surface.contentView.bounds];
    _canvas.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    _canvas.drawing = [EaClipInkDrawing new];
    _canvas.wantsLayer = YES;
    _surface.contentView = _canvas;
    [_surface setFrame:area display:YES];
    [_surface orderFrontRegardless];
    [_surface displayIfNeeded];
    return self.windowID != kCGNullWindowID;
}

- (BOOL)matchesDisplay {
    NSRect frame;
    CGFloat scale;
    return [self readDisplay:_display frame:&frame scale:&scale] &&
           NSEqualRects(frame, _screenFrame) && scale == _backingScale;
}

- (void)syncStyle {
    InkStyle style = _canvas.drawing.style;
    _colours.selectedSegment = style.colour;
    _weights.selectedSegment = style.weight;
    _opacity.selectedSegment = style.opacity;
    for (NSInteger i = 0; i < 4; ++i) {
        CGFloat width = widths[_canvas.drawing.tool == InkHighlight][i];
        NSString *desc = [NSString stringWithFormat:inkText(@"粗细 %g 点", @"Width %g pt"), width];
        NSImage *dot = inkDot(NSColor.blackColor, 4 + 3*i, desc);
        dot.template = YES;
        [_weights setImage:dot forSegment:i];
        [_weights setToolTip:desc forSegment:i];
    }
}

- (void)selectTool:(NSSegmentedControl *)control {
    if (control != _tools) return;
    _canvas.drawing.tool = _toolbar.visible ? control.selectedSegment : InkPass;
    _tools.selectedSegment = _canvas.drawing.tool;
    BOOL drawing = _canvas.drawing.acceptsInk;
    _inputPanel.ignoresMouseEvents = !drawing;
    if (drawing) {
        [_inputPanel makeFirstResponder:_input];
        [_inputPanel makeKeyAndOrderFront:nil];
    } else {
        [_inputPanel orderOut:nil];
    }
    [self syncStyle];
    _canvas.needsDisplay = YES;
}

- (void)styleChanged:(NSSegmentedControl *)sender {
    if (!_toolbar.visible || _canvas.drawing.concealed) return;
    InkStyle style = _canvas.drawing.style;
    if (sender == _colours) style.colour = sender.selectedSegment;
    if (sender == _weights) style.weight = sender.selectedSegment;
    if (sender == _opacity) style.opacity = sender.selectedSegment;
    _canvas.drawing.style = style;
}

- (void)edit:(NSSegmentedControl *)sender {
    if (!_toolbar.visible) return;
    if (sender.selectedSegment == 0) [_canvas.drawing undo];
    if (sender.selectedSegment == 1) [_canvas.drawing redo];
    if (sender.selectedSegment == 2) [_canvas.drawing clear];
    _canvas.needsDisplay = YES;
}

- (void)toggleMarks:(NSButton *)sender {
    if (!_toolbar.visible) return;
    BOOL hide = !_canvas.drawing.concealed;
    _canvas.drawing.concealed = hide;
    _tools.selectedSegment = InkPass;
    [self selectTool:_tools];
    for (NSControl *control in _controls) control.enabled = control == sender || !hide;
    NSString *tip = hide ? inkText(@"显示标注并保持穿透", @"Show marks and keep click-through") :
                           inkText(@"隐藏标注并穿透，不影响已录画面", @"Hide marks and pass clicks through. Earlier frames stay unchanged.");
    sender.toolTip = tip;
    sender.image = [NSImage imageWithSystemSymbolName:hide ? @"eye" : @"eye.slash" accessibilityDescription:tip];
}

- (void)prepareControls:(NSRect)position {
    _inputPanel = (EaClipRecordPanel *)moviePanel(_surface.frame, NSFloatingWindowLevel + 3, YES);
    _inputPanel.ignoresMouseEvents = YES;
    _inputPanel.hasShadow = NO;
    _inputPanel.title = inkText(@"录屏绘图", @"Draw on Recording");
    // Accept clicks over empty pixels too. This hit target is never captured.
    _inputPanel.backgroundColor = [NSColor colorWithWhite:0 alpha:.01];
    _input = [[EaClipInkInput alloc] initWithFrame:_surface.contentView.bounds];
    _input.canvas = _canvas;
    _inputPanel.contentView = _input;
    [_inputPanel setFrame:_surface.frame display:NO];
    _inputPanel.delegate = self;

    _toolbar = (EaClipRecordPanel *)moviePanel(position, NSFloatingWindowLevel + 4, YES);
    _toolbar.becomesKeyOnlyIfNeeded = YES;
    _toolbar.movableByWindowBackground = YES;
    _toolbar.hasShadow = YES;
    _toolbar.delegate = self;
    _toolbar.title = inkText(@"录屏标注工具", @"Recording Annotation Tools");
    NSView *bar = _toolbar.contentView;
    bar.wantsLayer = YES;
    bar.layer.backgroundColor = [NSColor colorWithWhite:.13 alpha:.97].CGColor;
    bar.layer.cornerRadius = 11;
    bar.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    // Leave the grip as bare window background so it remains draggable.
    for (int i = 0; i < 6; ++i) {
        CALayer *dot = [CALayer layer];
        dot.frame = CGRectMake(8 + 5*(i%2), 16 + 5*(i/2), 2.5, 2.5);
        dot.cornerRadius = 1.25;
        dot.backgroundColor = [NSColor colorWithWhite:1 alpha:.6].CGColor;
        [bar.layer addSublayer:dot];
    }
    _tools = inkIcons(@[@"cursorarrow", @"pencil.tip", @"arrow.up.right", @"rectangle",
                        @"highlighter", @"line.diagonal", @"circle"],
                      @[inkText(@"穿透（绘图时按 Esc 或右键）", @"Click-through (Esc or right-click while drawing)"),
                        inkText(@"画笔", @"Pen"), inkText(@"箭头（Shift 锁定方向）", @"Arrow (Shift to snap)"),
                        inkText(@"矩形（Shift 正方形）", @"Rectangle (Shift for square)"),
                        inkText(@"荧光笔", @"Highlighter"), inkText(@"直线（Shift 锁定方向）", @"Line (Shift to snap)"),
                        inkText(@"椭圆（Shift 正圆）", @"Ellipse (Shift for circle)")],
                      NSSegmentSwitchTrackingSelectOne, self, @selector(selectTool:));
    _tools.selectedSegment = InkPass;
    _input.switcher = _tools;

    NSArray<NSString *> *names = @[inkText(@"红色", @"Red"), inkText(@"黄色", @"Yellow"),
        inkText(@"绿色", @"Green"), inkText(@"蓝色", @"Blue"), inkText(@"白色", @"White"),
        inkText(@"黑色", @"Black"), inkText(@"橙色", @"Orange"), inkText(@"紫色", @"Purple")];
    NSMutableArray<NSImage *> *dots = [NSMutableArray array];
    for (NSUInteger i = 0; i < names.count; ++i) {
        const CGFloat *rgb = palette[i];
        NSColor *colour = [NSColor colorWithSRGBRed:rgb[0] green:rgb[1] blue:rgb[2] alpha:1];
        [dots addObject:inkDot(colour, 14, names[i])];
    }
    _colours = [NSSegmentedControl segmentedControlWithImages:dots trackingMode:NSSegmentSwitchTrackingSelectOne
        target:self action:@selector(styleChanged:)];
    _colours.accessibilityLabel = inkText(@"颜色", @"Color");
    for (NSInteger i = 0; i < _colours.segmentCount; ++i)
        [_colours setToolTip:names[i] forSegment:i];
    _weights = [NSSegmentedControl segmentedControlWithLabels:@[@"", @"", @"", @""]
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(styleChanged:)];
    _weights.accessibilityLabel = inkText(@"粗细", @"Width");
    _opacity = [NSSegmentedControl segmentedControlWithLabels:@[@"35%", @"60%", @"80%", @"100%"]
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(styleChanged:)];
    _opacity.font = [NSFont systemFontOfSize:11];
    _opacity.accessibilityLabel = _opacity.toolTip = inkText(@"不透明度", @"Opacity");
    NSSegmentedControl *actions = inkIcons(@[@"arrow.uturn.backward", @"arrow.uturn.forward", @"trash"],
        @[inkText(@"撤销 ⌘Z", @"Undo ⌘Z"), inkText(@"重做 ⇧⌘Z", @"Redo ⇧⌘Z"),
          inkText(@"清空标注（可撤销）", @"Clear marks (undoable)")],
        NSSegmentSwitchTrackingMomentary, self, @selector(edit:));
    NSString *tip = inkText(@"隐藏标注并穿透，不影响已录画面", @"Hide marks and pass clicks through. Earlier frames stay unchanged.");
    NSButton *visibility = [NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:@"eye.slash"
        accessibilityDescription:tip] target:self action:@selector(toggleMarks:)];
    visibility.toolTip = tip;
    _controls = @[_tools, _colours, _weights, _opacity, actions, visibility];
    for (NSControl *control in _controls) {
        if ([control isKindOfClass:NSSegmentedControl.class])
            [(NSSegmentedControl *)control setSegmentDistribution:NSSegmentDistributionFillEqually];
        [bar addSubview:control];
    }
}

- (void)windowDidResignKey:(NSNotification *)note {
    if (note.object == _inputPanel && _canvas.drawing.draft) {
        _canvas.drawing.draft = nil;
        _canvas.needsDisplay = YES;
    }
}

- (void)windowDidMove:(NSNotification *)note {
    if (note.object != _toolbar || _placing) return;
    NSScreen *screen = movieScreen(_display);
    if (!screen) return;
    NSRect frame = keepInside(_toolbar.frame, screen.visibleFrame);
    if (!NSEqualRects(frame, _toolbar.frame)) {
        _placing = YES;
        [_toolbar setFrameOrigin:frame.origin];
        _placing = NO;
    }
}

- (void)showControls {
    if (!_surface || ![self matchesDisplay]) return;
    NSRect available = movieScreen(_display).visibleFrame;
    if (NSIsEmptyRect(available)) return;
    InkLayout layout = inkLayout(available, _surface.frame);
    _placing = YES;
    if (!_toolbar) [self prepareControls:layout.frame];
    _toolbar.recordTarget = _inputPanel.recordTarget = self.recordTarget;
    [self syncStyle];
    [_toolbar setFrame:layout.frame display:NO];
    [_toolbar.contentView setBoundsSize:layout.size];
    for (NSUInteger i = 0; i < InkGroupCount; ++i) _controls[i].frame = layout.controls[i];
    [_toolbar orderFrontRegardless];
    _placing = NO;
}

- (void)deactivate {
    // Preserve the included window and its ID through encoder shutdown. It
    // must never intercept clicks or leave the controls up while saving.
    _toolbar.recordTarget = _inputPanel.recordTarget = nil;
    _canvas.drawing.tool = InkPass;
    _tools.selectedSegment = InkPass;
    _inputPanel.ignoresMouseEvents = YES;
    [_inputPanel orderOut:nil];
    _canvas.needsDisplay = YES;
    [_toolbar orderOut:nil];
}

- (void)close {
    [self deactivate];
    _inputPanel.delegate = _toolbar.delegate = nil;
    [_inputPanel close];
    [_toolbar close];
    [_surface close];
    _inputPanel = _toolbar = nil;
    _surface = nil;
    _controls = nil;
    _tools = _colours = _weights = _opacity = nil;
    _input = nil;
    _canvas = nil;
}
@end

#ifdef RUSTSHOT_SMOKE
// Substitute only the screen sample. Resume must run the real frame/scale
// comparison after the drawing input has been deactivated for pause.
@implementation EaClipOffscreenRecordOverlay
- (BOOL)readDisplay:(uint32_t)display frame:(NSRect *)frame scale:(CGFloat *)scale {
    ++_displayReads;
    if (display != 71) return NO;
    *frame = NSMakeRect(-160,0,160,100);
    *scale = _changedScale ? 1 : 2;
    return YES;
}
@end
#endif

// Minimal stand-ins for ScreenCaptureKit objects, which have no public init.
@interface RSOwnerFixture : NSObject
@property(nonatomic) pid_t processID;
@property(nonatomic,strong) id owningApplication;
@end
@implementation RSOwnerFixture
@end

// Offscreen fixture only. It never creates a window, queries the available
// displays or accesses the screen, pasteboard, microphone or file system.
int rustshot_movie_overlay_test(void) {
    @autoreleasepool {
        if (!matchingWindow(51, 51, getpid()) || matchingWindow(51, 50, getpid()) ||
            matchingWindow(51, 51, -1) || matchingWindow(0, 0, getpid())) return 1;
        RSOwnerFixture *mine = [RSOwnerFixture new], *other = [RSOwnerFixture new];
        RSOwnerFixture *window = [RSOwnerFixture new];
        mine.processID = getpid();
        other.processID = -1;
        window.owningApplication = other;
        if (rustshotCaptureOwner(@[],@[]) ||
            rustshotCaptureOwner(@[(id)other],@[(id)window]) ||
            rustshotCaptureOwner(@[(id)other,(id)mine],@[]) != (id)mine) return 20;
        window.owningApplication = mine;
        if (rustshotCaptureOwner(@[(id)other],@[(id)window]) != (id)mine) return 21;
        CGRect screen = CGRectMake(-1440, -200, 1440, 900);
        CGRect visible = CGRectInset(screen, 0, 25);
        CGRect badge = countdownFrame(visible, screen);
        if (CGRectGetMidX(badge) != CGRectGetMidX(screen) ||
            CGRectGetMidY(badge) != CGRectGetMidY(screen)) return 22;
        for (int i = 0; i < 4; i++) {
            CGRect region = CGRectMake(i & 1 ? 2870 : 0, i & 2 ? 1790 : 0, 10, 10);
            CGRect area = overlayFrame(screen, region, CGSizeMake(2880,1800));
            if (!CGRectContainsRect(visible, countdownFrame(visible, area))) return 23;
        }
        if (!CGRectIsEmpty(countdownFrame(CGRectMake(0,0,120,60), screen))) return 24;
        if (!CGRectEqualToRect(overlayFrame(screen, CGRectZero, CGSizeZero), screen)) return 2;
        CGRect crop = overlayFrame(screen, CGRectMake(20, 40, 640, 240), CGSizeMake(2880, 1800));
        if (!CGRectEqualToRect(crop, CGRectMake(-1430, 560, 320, 120))) return 3;

        uint8_t pixels[100 * 100 * 4] = {0};
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if (!space) return 4;
        CGContextRef context = CGBitmapContextCreate(pixels, 100, 100, 8, 400, space,
            kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
        CGColorSpaceRelease(space);
        if (!context) return 5;
        int result = 0;
        EaClipInkDrawing *drawing = [EaClipInkDrawing new];
        for (NSInteger i = 0; i < 3; i++) {
            drawing.tool = InkPen + i;
            drawing.style = (InkStyle){i == 0 ? 0 : (NSUInteger)i + 1, 1, 3};
            [drawing beginAt:CGPointMake(10, 10 + 28*i) bounds:CGSizeMake(100, 100)];
            [drawing.draft extend:CGPointMake(82, 18 + 28*i)];
            [drawing finish];
        }
        for (int step = 0; step < 6; ++step) {
            [drawing paint:context dirty:CGRectMake(0, 0, 100, 100)];
            NSUInteger red = 0, green = 0, blue = 0, painted = 0;
            for (int i = 0; i < 10000; ++i) {
                const uint8_t *p = pixels + i*4;
                painted += p[3] != 0;
                red += p[0] > 200 && p[1] < 100;
                green += p[1] > 200 && p[0] < 100;
                blue += p[2] > 200 && p[0] < 100;
            }
            BOOL blank = step == 2 || step == 5;
            if (painted > 3000 || (!blank && (!red || !green)) ||
                ((step == 0 || step == 4) != (blue != 0)) || (blank && painted)) {
                result = 6 + step;
                break;
            }
            if (step == 0) [drawing undo];
            if (step == 1) {
                drawing.draft = [EaClipInkMark new];
                drawing.concealed = YES;
                [drawing undo];
                [drawing clear];
                [drawing redo];
                if (drawing.draft || drawing.marks.count != 2) { result = 12; break; }
            }
            if (step == 2) drawing.concealed = NO;
            if (step == 3) [drawing redo];
            if (step == 4) {
                [drawing undo];
                drawing.tool = InkPen;
                [drawing beginAt:CGPointMake(10, 85) bounds:CGSizeMake(100, 100)];
                [drawing finish];
                [drawing redo];
                if (drawing.marks.count != 3) { result = 13; break; }
                [drawing undo];
                [drawing clear];
                [drawing redo];
                if (drawing.marks.count) { result = 14; break; }
            }
        }
        CGContextRelease(context);
        return result;
    }
}

// The C bitmap is transparent RGBA. Run the same path builder, clipped
// painter and history used by the real input panel, with no NSApplication.
int rustshot_movie_ink_styles_test(void) {
    @autoreleasepool {
        uint8_t pixels[100][100][4] = {0};
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if (!space) return 1;
        CGContextRef c = CGBitmapContextCreate(pixels, 100, 100, 8, 400, space,
            kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
        CGColorSpaceRelease(space);
        if (!c) return 2;
        @try {
            EaClipInkDrawing *d = [EaClipInkDrawing new];
            CGRect rect = CGRectMake(0,0,100,100);
            d.tool = InkHighlight;
            [d beginAt:CGPointMake(10,50) bounds:rect.size];
            [d.draft extend:CGPointMake(90,50)];
            [d.draft extend:CGPointMake(10,50)]; // One stroke must not darken on itself.
            [d finish];
            [d paint:c dirty:rect];
            uint8_t *mid = pixels[50][50];
            if (mid[3] < 87 || mid[3] > 91 || mid[0] < 85 || mid[1] < 70 || mid[2] > 8) return 3;
            NSUInteger painted = 0;
            for (int i = 0; i < 100; ++i) painted += pixels[i][50][3] > 40;
            if (painted < 13 || painted > 15) return 4;
            d.style = (InkStyle){7,3,1};
            d.tool = InkLine;
            if (d.style.colour || d.style.weight != 1 || d.style.opacity != 3) return 5;
            [d clear];
            d.style = (InkStyle){3,3,2};
            [d beginAt:CGPointMake(-1,50) bounds:rect.size];
            [d.draft extend:inkEnd(InkLine, d.draft.start, CGPointMake(200,56), rect.size, YES)];
            [d finish];
            [d paint:c dirty:rect];
            if (mid[2] < 200 || mid[3] < 202 || mid[3] > 206 ||
                !pixels[50][0][3] || !pixels[50][99][3] || pixels[57][50][3]) return 6;
            [d undo];
            [d undo];
            [d paint:c dirty:rect];
            if (d.marks.count != 1 || mid[3] < 87 || mid[3] > 91 || mid[2] > 8) return 7;
            [d redo];
            [d paint:c dirty:rect];
            if (mid[3]) return 8;
            d.tool = InkEllipse;
            [d beginAt:CGPointMake(80,80) bounds:rect.size];
            [d.draft extend:CGPointMake(20,20)];
            [d finish];
            [d redo]; // Committing the ellipse invalidated the old line redo.
            [d paint:c dirty:rect];
            if (d.marks.count != 1 || mid[3] || pixels[20][20][3] || !pixels[50][20][3]) return 9;
            d.tool = InkHighlight;
            if (d.style.colour != 7 || d.style.weight != 3 || d.style.opacity != 1) return 10;
            d.style = (InkStyle){0,99,2};
            if (d.style.weight != 3) return 11;
            [d beginAt:CGPointMake(50,50) bounds:rect.size];
            [d paint:c dirty:rect];
            if (!pixels[50][36][3] || !mid[3]) return 12;
            d.tool = InkPass;
            [d finish]; // Delayed mouse-up after cancellation.
            [d paint:c dirty:rect];
            if (d.marks.count != 1 || mid[3]) return 13;
        } @finally {
            CGContextRelease(c);
        }
        return 0;
    }
}

int rustshot_movie_ink_interaction_test(void) {
    @autoreleasepool {
        CGSize bounds = CGSizeMake(100,80);
        CGPoint a = CGPointMake(20,20);
        if (!CGPointEqualToPoint(inkEnd(InkArrow,a,CGPointMake(100,76),bounds,YES), CGPointMake(76,76)) ||
            !CGPointEqualToPoint(inkEnd(InkBox,a,CGPointMake(-5,65),bounds,YES), CGPointMake(0,40)) ||
            !CGPointEqualToPoint(inkEnd(InkEllipse,a,CGPointMake(64,140),bounds,YES), CGPointMake(64,64)) ||
            !CGPointEqualToPoint(inkEnd(InkPen,a,CGPointMake(110,66),bounds,YES), CGPointMake(100,66)))
            return 1;
        NSEventModifierFlags cmd = NSEventModifierFlagCommand;
        if (inkKey(YES,@"\x1b",0) != InkLeave || inkKey(NO,@"z",cmd) != InkNone ||
            inkKey(YES,@"Z",cmd | NSEventModifierFlagShift) != InkRedo ||
            inkKey(YES,@"z",cmd) != InkUndo || inkKey(YES,@"z",cmd | NSEventModifierFlagOption) != InkNone)
            return 2;
        EaClipInkDrawing *d = [EaClipInkDrawing new];
        if ([d beginAt:a bounds:bounds]) return 3;
        d.tool = InkLine;
        for (int i = 0; i < 256; ++i) {
            if (![d beginAt:a bounds:bounds]) return 4;
            [d finish];
        }
        if ([d beginAt:a bounds:bounds]) return 5;
        [d clear];
        [d undo];
        if (d.marks.count != 256) return 6;
        [d redo];
        [d beginAt:a bounds:bounds];
        [d finish];
        [d undo];
        [d undo]; // The 256 previous marks have been evicted as one group.
        if (d.marks.count) return 7;
        [d redo];
        [d beginAt:a bounds:bounds];
        d.concealed = YES;
        d.tool = InkArrow;
        [d finish];
        d.concealed = NO;
        if (d.acceptsInk || d.draft || d.marks.count != 1) return 8;

        const CGFloat sizes[] = {160, 268, 477, 478, 600, 929, 930, 1440};
        for (NSUInteger i = 0; i < sizeof(sizes)/sizeof(*sizes); ++i) {
            CGRect visible = CGRectMake(-1400, -100, sizes[i], 650);
            InkLayout l = inkLayout(visible, CGRectInset(visible, -20, -35));
            if (!CGRectContainsRect(CGRectInset(visible,-.01,-.01), l.frame)) return 9;
            for (NSUInteger j = 0; j < InkGroupCount; ++j) {
                if (!CGRectContainsRect((CGRect){CGPointZero, l.size}, l.controls[j])) return 10;
                for (NSUInteger k = 0; k < j; ++k)
                    if (CGRectIntersectsRect(l.controls[j], l.controls[k])) return 11;
            }
            CGRect moved = keepInside(CGRectOffset(l.frame,3000,-800), visible);
            if (!CGRectContainsRect(CGRectInset(visible,-.01,-.01), moved)) return 12;
        }
        return 0;
    }
}
