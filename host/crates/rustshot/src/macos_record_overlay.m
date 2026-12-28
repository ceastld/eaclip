// A recording canvas contains only transparent pixels and these vector marks.
// It never takes a screen snapshot or installs a global input monitor.
#import "macos_record_overlay.h"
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

typedef NS_ENUM(NSInteger, InkTool) { InkPass, InkPen, InkArrow, InkBox };
static const CGFloat palette[][3] = {
    {1,.18,.19}, {1,.84,.04}, {.13,.92,.42}, {.12,.55,1}, {1,1,1}, {0,0,0}
};
static const CGFloat stroke = 3.5;
static const CGFloat head = 14;

@interface EaClipInkMark : NSObject
@property(nonatomic) InkTool tool;
@property(nonatomic) NSUInteger colour;
@property(nonatomic) CGPoint start, end;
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

- (void)extend:(CGPoint)point {
    if (self.tool == InkPen) {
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
    if (self.tool == InkPass || self.colour >= sizeof(palette)/sizeof(*palette)) return;
    const CGFloat *rgb = palette[self.colour];
    CGContextSetRGBStrokeColor(c, rgb[0], rgb[1], rgb[2], 1);
    CGContextSetRGBFillColor(c, rgb[0], rgb[1], rgb[2], 1);
    CGContextSetLineWidth(c, stroke);
    CGContextSetLineCap(c, kCGLineCapRound);
    CGContextSetLineJoin(c, kCGLineJoinRound);
    CGPoint a = self.start, b = self.end;
    if (CGPointEqualToPoint(a,b) && !_path) {
        CGContextFillEllipseInRect(c, CGRectMake(a.x-stroke/2, a.y-stroke/2, stroke, stroke));
    } else if (self.tool == InkBox) {
        CGContextStrokeRect(c, CGRectStandardize(CGRectMake(a.x, a.y, b.x-a.x, b.y-a.y)));
    } else if (self.tool == InkArrow) {
        CGFloat angle = atan2(b.y-a.y, b.x-a.x);
        CGFloat length = MIN(head, hypot(b.x-a.x, b.y-a.y));
        CGContextMoveToPoint(c, a.x, a.y);
        CGContextAddLineToPoint(c, b.x, b.y);
        CGContextStrokePath(c);
        CGContextMoveToPoint(c, b.x-length*cos(angle-.45), b.y-length*sin(angle-.45));
        CGContextAddLineToPoint(c, b.x, b.y);
        CGContextAddLineToPoint(c, b.x-length*cos(angle+.45), b.y-length*sin(angle+.45));
        CGContextStrokePath(c);
    } else if (_path) {
        CGContextAddPath(c, _path);
        CGContextStrokePath(c);
    }
}
@end

static void paintInk(CGContextRef context, CGRect dirty, NSArray<EaClipInkMark *> *marks,
                     EaClipInkMark *draft) {
    CGContextSaveGState(context);
    CGContextClipToRect(context, dirty);
    CGContextClearRect(context, dirty);
    for (EaClipInkMark *mark in marks) [mark paint:context];
    [draft paint:context];
    CGContextRestoreGState(context);
}

@interface EaClipInkView : NSView
@property(nonatomic) InkTool tool;
@property(nonatomic) NSUInteger colour;
@property(nonatomic, strong) NSMutableArray<EaClipInkMark *> *marks;
@property(nonatomic, strong) EaClipInkMark *draft;
@property(nonatomic, weak) NSSegmentedControl *switcher;
@end

@implementation EaClipInkView
- (BOOL)isFlipped { return YES; }
- (BOOL)isOpaque { return NO; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (void)drawRect:(NSRect)dirty {
    paintInk(NSGraphicsContext.currentContext.CGContext, dirty, self.marks, self.draft);
}

- (void)resetCursorRects {
    if (self.tool != InkPass) [self addCursorRect:self.bounds cursor:NSCursor.crosshairCursor];
}

- (NSPoint)local:(NSEvent *)event {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    return NSMakePoint(MAX(0, MIN(p.x, NSWidth(self.bounds))),
                       MAX(0, MIN(p.y, NSHeight(self.bounds))));
}

- (void)mouseDown:(NSEvent *)event {
    if (self.tool == InkPass) return;
    if (self.marks.count >= 256) { NSBeep(); return; }
    EaClipInkMark *mark = [EaClipInkMark new];
    mark.tool = self.tool;
    mark.colour = self.colour;
    mark.start = mark.end = [self local:event];
    self.draft = mark;
    [self setNeedsDisplayInRect:NSMakeRect(mark.start.x-4, mark.start.y-4, 8, 8)];
}

- (void)mouseDragged:(NSEvent *)event {
    EaClipInkMark *mark = self.draft;
    if (!mark) return;
    CGPoint before = mark.end;
    [mark extend:[self local:event]];
    if (CGPointEqualToPoint(before, mark.end)) return;
    // Redraw only the new line segment or the old/new shape bounds.
    NSRect region = NSMakeRect(before.x, before.y, 1, 1);
    region = NSUnionRect(region, NSMakeRect(mark.end.x, mark.end.y, 1, 1));
    if (mark.tool != InkPen)
        region = NSUnionRect(region, NSMakeRect(mark.start.x, mark.start.y, 1, 1));
    [self setNeedsDisplayInRect:NSInsetRect(region, -head-stroke, -head-stroke)];
}

- (void)mouseUp:(NSEvent *)event {
    if (!self.draft) return;
    [self mouseDragged:event];
    [self.marks addObject:self.draft];
    self.draft = nil;
}

- (void)rightMouseDown:(NSEvent *)event {
    self.switcher.selectedSegment = InkPass;
    [self.switcher sendAction:self.switcher.action to:self.switcher.target];
}
@end

static NSScreen *movieScreen(uint32_t display) {
    for (NSScreen *screen in NSScreen.screens) {
        if ([screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue] == display) return screen;
    }
    return nil;
}

static NSPanel *moviePanel(NSRect frame, NSInteger level) {
    NSPanel *panel = [[NSPanel alloc] initWithContentRect:frame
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

@implementation EaClipRecordOverlay {
    uint32_t _display;
    NSRect _screenFrame;
    CGFloat _backingScale;
    NSPanel *_surface, *_toolbar;
    EaClipInkView *_canvas;
}

- (CGWindowID)windowID {
    NSInteger number = _surface.windowNumber;
    return number > 0 && number <= UINT32_MAX ? (CGWindowID)number : kCGNullWindowID;
}

- (BOOL)prepareOnDisplay:(uint32_t)display pixels:(CGRect)selection imageSize:(CGSize)imageSize {
    NSScreen *screen = movieScreen(display);
    if (!screen) return NO;
    _display = display;
    _screenFrame = screen.frame;
    _backingScale = screen.backingScaleFactor;
    NSRect area = overlayFrame(_screenFrame, selection, imageSize);
    if (NSIsEmptyRect(area) || !NSContainsRect(NSInsetRect(_screenFrame, -.5, -.5), area)) return NO;
    _surface = moviePanel(area, NSFloatingWindowLevel + 2);
    _surface.hasShadow = NO;
    _surface.ignoresMouseEvents = YES;
    _surface.title = @"EaClip 录屏标注";
    _canvas = [[EaClipInkView alloc] initWithFrame:_surface.contentView.bounds];
    _canvas.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    _canvas.marks = [NSMutableArray array];
    _canvas.wantsLayer = YES;
    _surface.contentView = _canvas;
    [_surface setFrame:area display:YES];
    [_surface orderFrontRegardless];
    [_surface displayIfNeeded];
    return self.windowID != kCGNullWindowID;
}

- (BOOL)matchesDisplay {
    NSScreen *screen = movieScreen(_display);
    return screen && NSEqualRects(screen.frame, _screenFrame) &&
           screen.backingScaleFactor == _backingScale;
}

- (void)selectTool:(NSSegmentedControl *)control {
    _canvas.draft = nil;
    _canvas.tool = control.selectedSegment;
    _surface.ignoresMouseEvents = _canvas.tool == InkPass;
    [_surface invalidateCursorRectsForView:_canvas];
    _canvas.needsDisplay = YES;
}

- (void)colour:(NSPopUpButton *)sender {
    if (sender.indexOfSelectedItem >= 0) _canvas.colour = sender.indexOfSelectedItem;
}

- (void)undo:(id)sender {
    if (_canvas.draft) _canvas.draft = nil;
    else if (_canvas.marks.count) [_canvas.marks removeLastObject];
    _canvas.needsDisplay = YES;
}

- (void)clear:(id)sender {
    _canvas.draft = nil;
    [_canvas.marks removeAllObjects];
    _canvas.needsDisplay = YES;
}

- (void)showControls {
    if (!_surface || ![self matchesDisplay]) return;
    NSRect available = movieScreen(_display).visibleFrame;
    NSRect area = _surface.frame;
    CGFloat w = 442, h = 44;
    CGFloat x = MAX(NSMinX(available), MIN(NSMidX(area)-w/2, NSMaxX(available)-w));
    CGFloat y = NSMaxY(area)+8;
    if (y+h > NSMaxY(available)) y = NSMinY(area)-h-8;
    if (y < NSMinY(available)) y = NSMaxY(available)-h-10;
    NSRect position = NSMakeRect(x,y,w,h);
    if (!_toolbar) {
        _toolbar = moviePanel(position, NSFloatingWindowLevel + 3);
        _toolbar.movableByWindowBackground = YES;
        _toolbar.hasShadow = YES;
        _toolbar.title = @"录屏标注工具";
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
        NSSegmentedControl *tools = [NSSegmentedControl segmentedControlWithLabels:
            @[@"穿透", @"画笔", @"箭头", @"矩形"] trackingMode:NSSegmentSwitchTrackingSelectOne
            target:self action:@selector(selectTool:)];
        tools.frame = NSMakeRect(21,8,208,28);
        tools.selectedSegment = InkPass;
        tools.toolTip = @"选择工具后在录制区域绘制。右键切换回穿透，继续操作原窗口。";
        [bar addSubview:tools];
        _canvas.switcher = tools;
        NSPopUpButton *colour = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(232,8,79,28) pullsDown:NO];
        [colour addItemsWithTitles:@[@"红色", @"黄色", @"绿色", @"蓝色", @"白色", @"黑色"]];
        colour.target = self;
        colour.action = @selector(colour:);
        [bar addSubview:colour];
        NSButton *undo = [NSButton buttonWithTitle:@"撤销" target:self action:@selector(undo:)];
        undo.frame = NSMakeRect(313,8,58,28);
        [bar addSubview:undo];
        NSButton *clear = [NSButton buttonWithTitle:@"清空" target:self action:@selector(clear:)];
        clear.frame = NSMakeRect(372,8,60,28);
        [bar addSubview:clear];
    }
    [_toolbar setFrame:position display:YES];
    [_toolbar orderFrontRegardless];
}

- (void)deactivate {
    // Preserve the included window and its ID through encoder shutdown. It
    // must never intercept clicks or leave the controls up while saving.
    _surface.ignoresMouseEvents = YES;
    _canvas.draft = nil;
    _canvas.tool = InkPass;
    _canvas.switcher.selectedSegment = InkPass;
    _canvas.needsDisplay = YES;
    [_surface invalidateCursorRectsForView:_canvas];
    [_toolbar orderOut:nil];
}

- (void)close {
    [self deactivate];
    [_toolbar close];
    [_surface close];
    _toolbar = nil;
    _surface = nil;
    _canvas = nil;
}
@end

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
        NSMutableArray<EaClipInkMark *> *marks = [NSMutableArray array];
        for (NSInteger i = 0; i < 3; i++) {
            EaClipInkMark *mark = [EaClipInkMark new];
            mark.tool = InkPen + i;
            mark.colour = i == 0 ? 0 : i + 1;
            mark.start = mark.end = CGPointMake(10, 10 + 28*i);
            [mark extend:CGPointMake(82, 18 + 28*i)];
            [marks addObject:mark];
        }
        for (int step = 0; step < 3; ++step) {
            paintInk(context, CGRectMake(0, 0, 100, 100), marks, nil);
            NSUInteger red = 0, green = 0, blue = 0, painted = 0;
            for (int i = 0; i < 10000; ++i) {
                const uint8_t *p = pixels + i*4;
                painted += p[3] != 0;
                red += p[0] > 200 && p[1] < 100;
                green += p[1] > 200 && p[0] < 100;
                blue += p[2] > 200 && p[0] < 100;
            }
            if (painted > 3000 || (step < 2 && (!red || !green)) ||
                ((step == 0) != (blue != 0)) || (step == 2 && painted)) {
                result = 6 + step;
                break;
            }
            if (step == 0) [marks removeLastObject];
            else [marks removeAllObjects];
        }
        CGContextRelease(context);
        return result;
    }
}
