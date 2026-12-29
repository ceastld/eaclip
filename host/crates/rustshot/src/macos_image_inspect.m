// Nonmodal image inspection. Only the explicit Copy action writes to a
// pasteboard. Input images never leave memory and are never modified.
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <Vision/Vision.h>
#include <math.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>

extern int rustshot_decode_still(NSData *data, uint64_t *remaining, CGImageRef *out);

typedef struct { const uint8_t *bytes; size_t len; } InspectPart;
enum { InspectPan, InspectPick, InspectMeasure };
enum { InspectSplit, InspectOnlyA, InspectOnlyB };
enum { InspectIdle, InspectMoving, InspectSliding, InspectSampling, InspectMeasuring };

// AppKit view coordinates are in points, origin bottom left. The document
// uses oriented image pixels, origin top left. Both images share one map.
typedef struct {
    CGRect stage;
    CGSize size;
    CGPoint center;
    CGFloat scale;
} InspectMap;

static CGFloat clamp(CGFloat value, CGFloat lo, CGFloat hi) {
    return MIN(hi, MAX(lo, value));
}

static CGFloat limitCenter(CGFloat center, CGFloat extent, CGFloat visible) {
    CGFloat edge = MIN(visible, extent) / 2;
    return clamp(center, edge, extent - edge);
}

static InspectMap makeMap(CGRect stage, CGSize size, CGPoint center, CGFloat scale, CGFloat backing) {
    if (scale == 0) {
        scale = MIN((stage.size.width - 32) / size.width, (stage.size.height - 32) / size.height);
    }
    scale = clamp(scale, 1.0 / 65536, 64 / backing);
    center.x = limitCenter(center.x, size.width, stage.size.width / scale);
    center.y = limitCenter(center.y, size.height, stage.size.height / scale);
    return (InspectMap){stage, size, center, scale};
}

static CGPoint position(InspectMap map, CGPoint pixel) {
    return CGPointMake(CGRectGetMidX(map.stage) + (pixel.x - map.center.x) * map.scale,
                       CGRectGetMidY(map.stage) - (pixel.y - map.center.y) * map.scale);
}

static CGPoint sourcePoint(InspectMap map, CGPoint point) {
    return CGPointMake(map.center.x + (point.x - CGRectGetMidX(map.stage)) / map.scale,
                       map.center.y - (point.y - CGRectGetMidY(map.stage)) / map.scale);
}

static InspectMap zoomMap(InspectMap map, CGPoint anchor, CGFloat scale, CGFloat backing) {
    CGPoint before = sourcePoint(map, anchor);
    map.scale = clamp(scale, 1.0 / 65536, 64 / backing);
    CGPoint after = sourcePoint(map, anchor);
    map.center.x += before.x - after.x;
    map.center.y += before.y - after.y;
    return makeMap(map.stage, map.size, map.center, map.scale, backing);
}

static bool hitPixel(InspectMap map, CGPoint point, bool clampToEdge, CGPoint *out) {
    CGPoint p = sourcePoint(map, point);
    if (!isfinite(p.x) || !isfinite(p.y)) return false;
    if (!clampToEdge && (p.x < 0 || p.y < 0 || p.x >= map.size.width || p.y >= map.size.height))
        return false;
    *out = CGPointMake(clamp(floor(p.x), 0, map.size.width - 1),
                       clamp(floor(p.y), 0, map.size.height - 1));
    return true;
}

static CGFloat distanceBetween(CGPoint a, CGPoint b) {
    return hypot(b.x - a.x, b.y - a.y);
}

static CGSize dimensions(CGImageRef image) {
    return CGSizeMake(CGImageGetWidth(image), CGImageGetHeight(image));
}

static NSArray *decodeFrames(NSArray<NSData *> *inputs) {
    uint64_t budget = 64000000;
    NSMutableArray *frames = [NSMutableArray arrayWithCapacity:inputs.count];
    for (NSData *data in inputs) {
        @autoreleasepool {
            CGImageRef owned = NULL;
            if (rustshot_decode_still(data, &budget, &owned) != 0 || !owned) return nil;
            [frames addObject:CFBridgingRelease(owned)];
        }
    }
    return frames.copy;
}

static CGContextRef bitmap(void *pixels, size_t w, size_t h) {
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return NULL;
    CGContextRef ctx = CGBitmapContextCreate(pixels, w, h, 8, 4 * w, space,
        kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(space);
    return ctx;
}

// Read the original pixel, never the resampled display or annotation layer.
// Preserve alpha and unpremultiply the sRGB components for CSS hex colors.
static NSString *sampleHex(CGImageRef image, CGPoint pixel) {
    if (pixel.x < 0 || pixel.y < 0 || pixel.x >= CGImageGetWidth(image) ||
        pixel.y >= CGImageGetHeight(image)) return nil;
    CGImageRef area = CGImageCreateWithImageInRect(image, CGRectMake(pixel.x, pixel.y, 1, 1));
    if (!area) return nil;
    uint8_t rgba[4] = {0};
    CGContextRef ctx = bitmap(rgba, 1, 1);
    if (!ctx) { CGImageRelease(area); return nil; }
    CGContextDrawImage(ctx, CGRectMake(0, 0, 1, 1), area);
    CGContextRelease(ctx);
    CGImageRelease(area);
    unsigned a = rgba[3];
    if (!a) return @"#00000000";
    unsigned rgb[3];
    for (int i = 0; i < 3; i++) rgb[i] = MIN(255u, (rgba[i] * 255u + a / 2) / a);
    NSString *hex = [NSString stringWithFormat:@"#%02X%02X%02X", rgb[0], rgb[1], rgb[2]];
    return a == 255 ? hex : [hex stringByAppendingFormat:@"%02X", a];
}

// Clip each half independently. Transparency and the padding outside a
// smaller B must show the background, not pixels from A.
static void paintFrames(CGContextRef ctx, InspectMap map, NSArray *frames, NSInteger mode,
                        CGFloat divider, CGFloat backing) {
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx, map.stage);
    CGContextSetInterpolationQuality(ctx, map.scale * backing >= 1 ? kCGInterpolationNone : kCGInterpolationHigh);
    CGPoint origin = position(map, CGPointZero);
    for (NSUInteger index = 0; index < frames.count; index++) {
        if (frames.count == 2 && ((mode == InspectOnlyA && index) || (mode == InspectOnlyB && !index))) continue;
        CGImageRef image = (__bridge CGImageRef)frames[index];
        CGSize extent = dimensions(image);
        CGFloat width = extent.width * map.scale, height = extent.height * map.scale;
        CGRect rect = CGRectMake(origin.x, origin.y - height, width, height);
        CGContextSaveGState(ctx);
        if (frames.count == 2 && mode == InspectSplit) {
            CGRect cut = map.stage;
            if (index) cut.origin.x = divider;
            cut.size.width = index ? CGRectGetMaxX(map.stage) - divider : divider - cut.origin.x;
            CGContextClipToRect(ctx, cut);
        }
        CGContextDrawImage(ctx, rect, image);
        CGContextRestoreGState(ctx);
    }
    CGContextRestoreGState(ctx);
}

static bool copyColor(NSString *color) {
    @try {
        NSPasteboardItem *item = [NSPasteboardItem new];
        if (![item setString:color forType:NSPasteboardTypeString] ||
            ![item setData:[NSData data] forType:@"org.nspasteboard.AutoGeneratedType"]) return false;
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        NSInteger version = [board clearContents];
        return board && version >= 0 && board.changeCount == version && [board writeObjects:@[item]];
    } @catch (NSException *exception) { return false; }
}

@interface RSInspectView : NSView
- (void)showImages:(NSArray *)images startPicking:(BOOL)pick;
@end

@implementation RSInspectView {
    NSArray *_images;
    NSSegmentedControl *_tools;
    NSButton *_copyButton;
    NSTextField *_status, *_sizeLabel, *_zoomLabel;
    CGSize _size;
    CGPoint _center, _last, _start, _end;
    CGFloat _scale, _split;
    NSInteger _gesture;
    BOOL _marked;
    NSString *_color;
}

- (BOOL)acceptsFirstResponder { return YES; }
- (CGRect)stage { return CGRectMake(0, 38, self.bounds.size.width, MAX(1, self.bounds.size.height - 84)); }
- (CGFloat)backing { return MAX(1, self.window.backingScaleFactor); }
- (InspectMap)map { return makeMap(self.stage, _size, _center, _scale, self.backing); }
- (BOOL)pair { return _images.count == 2; }
- (CGFloat)divider { return round(self.bounds.size.width * _split * self.backing) / self.backing; }

- (NSTextField *)labelAt:(NSRect)frame {
    NSTextField *label = [NSTextField labelWithString:@""];
    label.frame = frame;
    label.lineBreakMode = NSLineBreakByTruncatingTail;
    label.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightRegular];
    [self addSubview:label];
    return label;
}

- (NSButton *)button:(NSString *)title frame:(NSRect)frame action:(SEL)action {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = frame;
    button.autoresizingMask = NSViewMinYMargin;
    [self addSubview:button];
    return button;
}

- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        _status = [self labelAt:NSMakeRect(14, 10, frame.size.width - 28, 19)];
        _status.autoresizingMask = NSViewWidthSizable;
        _status.stringValue = @"正在解码图片…";
        _split = 0.5;
    }
    return self;
}

- (void)showImages:(NSArray *)images startPicking:(BOOL)pick {
    if (!images.count) {
        _status.stringValue = @"无法查看。请选择静态图片，每张最多 3200 万像素。按 Esc 关闭。";
        return;
    }
    _images = images;
    CGSize a = dimensions((__bridge CGImageRef)images[0]);
    CGSize b = self.pair ? dimensions((__bridge CGImageRef)images[1]) : CGSizeZero;
    _size = CGSizeMake(MAX(a.width, b.width), MAX(a.height, b.height));
    _center = CGPointMake(_size.width / 2, _size.height / 2);
    CGFloat w = self.bounds.size.width, y = self.bounds.size.height - 37;
    _tools = [NSSegmentedControl segmentedControlWithLabels:(self.pair ? @[@"分界", @"图 A", @"图 B"]
        : @[@"平移", @"取色", @"测距"]) trackingMode:NSSegmentSwitchTrackingSelectOne
        target:self action:@selector(changeTool:)];
    _tools.frame = NSMakeRect(12, y, 192, 27);
    _tools.autoresizingMask = NSViewMinYMargin;
    _tools.selectedSegment = pick && !self.pair ? InspectPick : 0;
    [self addSubview:_tools];
    [self button:@"−" frame:NSMakeRect(216, y, 36, 27) action:@selector(smaller:)];
    [self button:@"＋" frame:NSMakeRect(252, y, 36, 27) action:@selector(larger:)];
    [self button:@"适应" frame:NSMakeRect(292, y, 60, 27) action:@selector(fit:)];
    [self button:@"1:1" frame:NSMakeRect(352, y, 55, 27) action:@selector(actual:)];
    _zoomLabel = [self labelAt:NSMakeRect(414, y + 4, 76, 19)];
    _zoomLabel.autoresizingMask = NSViewMinYMargin;
    _sizeLabel = [self labelAt:NSMakeRect(490, y + 4, w - 504, 19)];
    _sizeLabel.autoresizingMask = NSViewMinYMargin | NSViewWidthSizable;
    _sizeLabel.alignment = NSTextAlignmentRight;
    _sizeLabel.stringValue = self.pair ?
        [NSString stringWithFormat:@"A %.0f×%.0f   B %.0f×%.0f", a.width, a.height, b.width, b.height] :
        [NSString stringWithFormat:@"%.0f × %.0f px", a.width, a.height];
    if (!self.pair) {
        _copyButton = [self button:@"复制色值" frame:NSMakeRect(w - 104, 5, 96, 28)
                            action:@selector(copy:)];
        _copyButton.autoresizingMask = NSViewMinXMargin | NSViewMaxYMargin;
    }
    [self changeTool:nil];
}

- (void)refresh {
    if (!_images.count) return;
    InspectMap map = self.map;
    _center = map.center;
    CGFloat percent = map.scale * self.backing * 100;
    _zoomLabel.stringValue = [NSString stringWithFormat:(percent < 10 ? @"%.2f%%" : @"%.0f%%"), percent];
    self.needsDisplay = YES;
    [self.window invalidateCursorRectsForView:self];
}

- (void)setFrameSize:(NSSize)size {
    [super setFrameSize:size];
    [self refresh];
}

- (void)viewDidChangeBackingProperties {
    [super viewDidChangeBackingProperties];
    [self refresh];
}

- (void)changeTool:(id)sender {
    _gesture = InspectIdle;
    _marked = NO;
    _color = nil;
    NSInteger tool = _tools.selectedSegment;
    _copyButton.hidden = tool != InspectPick;
    _copyButton.enabled = NO;
    _status.frame = NSMakeRect(14, 10, self.bounds.size.width - (_copyButton && !_copyButton.hidden ? 125 : 28), 19);
    if (self.pair) {
        _status.stringValue = tool == InspectSplit ? @"左 A  ·  右 B      拖动分界线对比，拖动图片同步平移。空格切换。"
                                           : @"两图左上角对齐，同步缩放。空格切换 A / B，按分界恢复对比。";
    } else {
        _status.stringValue = tool == InspectPick ? @"单击或拖动取色，⌘C 复制 sRGB 色值。" :
            tool == InspectMeasure ? @"拖动测量两点间的原图像素距离。" : @"拖动平移，滚轮或双指捏合缩放。按 Esc 关闭。";
    }
    [self.window makeFirstResponder:self];
    [self refresh];
}

- (void)resetCursorRects {
    [super resetCursorRects];
    if (!_images.count) return;
    [self addCursorRect:self.stage cursor:(self.pair || _tools.selectedSegment == InspectPan) ?
        NSCursor.openHandCursor : NSCursor.crosshairCursor];
    if (self.pair && _tools.selectedSegment == InspectSplit) {
        [self addCursorRect:NSMakeRect(self.divider - 10, self.stage.origin.y, 20, self.stage.size.height)
                     cursor:NSCursor.resizeLeftRightCursor];
    }
}

- (void)drawRect:(NSRect)dirty {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    CGRect stage = self.stage;
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx, stage);
    CGContextSetRGBFillColor(ctx, 0.13, 0.14, 0.16, 1);
    CGContextFillRect(ctx, stage);
    if (_images.count) {
        InspectMap map = self.map;
        paintFrames(ctx, map, _images, self.pair ? _tools.selectedSegment : InspectOnlyA, self.divider, self.backing);
        if (self.pair && _tools.selectedSegment == InspectSplit) {
            CGFloat x = self.divider;
            CGContextSetRGBFillColor(ctx, 0, 0, 0, 0.65);
            CGContextFillRect(ctx, CGRectMake(x - 2, stage.origin.y, 4, stage.size.height));
            CGContextSetRGBFillColor(ctx, 1, 1, 1, 1);
            CGContextFillRect(ctx, CGRectMake(x - 1, stage.origin.y, 2, stage.size.height));
            CGContextFillEllipseInRect(ctx, CGRectMake(x - 10, CGRectGetMidY(stage) - 10, 20, 20));
            CGContextSetRGBFillColor(ctx, 0.12, 0.24, 0.37, 1);
            for (int d = -1; d <= 1; d += 2)
                CGContextFillRect(ctx, CGRectMake(x + d * 2 - 1, CGRectGetMidY(stage) - 5, 2, 10));
        } else if (_marked) {
            CGPoint a = position(map, CGPointMake(_start.x + 0.5, _start.y + 0.5));
            CGPoint b = position(map, CGPointMake(_end.x + 0.5, _end.y + 0.5));
            for (int pass = 0; pass < 2; pass++) {
                CGContextSetRGBStrokeColor(ctx, pass, pass, pass, 1);
                CGContextSetLineWidth(ctx, pass ? 1.5 : 4);
                if (_tools.selectedSegment == InspectMeasure) {
                    CGContextMoveToPoint(ctx, a.x, a.y);
                    CGContextAddLineToPoint(ctx, b.x, b.y);
                    CGContextStrokePath(ctx);
                    CGContextStrokeEllipseInRect(ctx, CGRectMake(a.x - 4, a.y - 4, 8, 8));
                }
                CGContextStrokeEllipseInRect(ctx, CGRectMake(b.x - 5, b.y - 5, 10, 10));
            }
        }
    }
    CGContextRestoreGState(ctx);
}

- (void)zoom:(CGFloat)factor at:(CGPoint)point {
    if (!_images.count || !isfinite(factor)) return;
    InspectMap map = self.map;
    map = zoomMap(map, point, map.scale * factor, self.backing);
    _scale = map.scale;
    _center = map.center;
    [self refresh];
}

- (void)zoomCenter:(CGFloat)factor {
    [self zoom:factor at:CGPointMake(CGRectGetMidX(self.stage), CGRectGetMidY(self.stage))];
    [self.window makeFirstResponder:self];
}

- (void)larger:(id)sender { [self zoomCenter:1.25]; }
- (void)smaller:(id)sender { [self zoomCenter:0.8]; }
- (void)actual:(id)sender { [self zoomCenter:1 / (self.backing * self.map.scale)]; }
- (void)fit:(id)sender {
    _scale = 0;
    _center = CGPointMake(_size.width / 2, _size.height / 2);
    [self refresh];
    [self.window makeFirstResponder:self];
}

- (void)copy:(id)sender {
    if (!_color) { NSBeep(); return; }
    BOOL ok = copyColor(_color);
    _status.stringValue = [NSString stringWithFormat:@"%@    %@", _color, ok ? @"色值已复制" : @"复制失败，请重试"];
    [self.window makeFirstResponder:self];
}

- (void)scrollWheel:(NSEvent *)event {
    CGPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    CGFloat delta = event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 0.008 : 0.12);
    if (CGRectContainsPoint(self.stage, point)) [self zoom:exp(clamp(delta, -0.5, 0.5)) at:point];
}

- (void)magnifyWithEvent:(NSEvent *)event {
    CGPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    if (CGRectContainsPoint(self.stage, point)) [self zoom:1 + clamp(event.magnification, -0.5, 0.5) at:point];
}

- (void)updateGesture:(CGPoint)p {
    InspectMap map = self.map;
    if (_gesture == InspectMoving) {
        _center.x -= (p.x - _last.x) / map.scale;
        _center.y += (p.y - _last.y) / map.scale;
    } else if (_gesture == InspectSliding) {
        _split = clamp(p.x, 10, self.bounds.size.width - 10) / self.bounds.size.width;
    } else if (_gesture == InspectSampling || _gesture == InspectMeasuring) {
        if (!hitPixel(map, p, true, &_end)) return;
        _marked = YES;
        if (_gesture == InspectSampling) {
            _color = sampleHex((__bridge CGImageRef)_images[0], _end);
            _copyButton.enabled = _color != nil;
            _status.stringValue = _color ? [NSString stringWithFormat:
                @"%@     sRGB     X %.0f    Y %.0f px     ⌘C 复制", _color, _end.x, _end.y] : @"取色失败";
        } else {
            _status.stringValue = [NSString stringWithFormat:@"距离 %.2f px      Δx %+.0f px      Δy %+.0f px",
                distanceBetween(_start, _end), _end.x - _start.x, _end.y - _start.y];
        }
    }
    _last = p;
    [self refresh];
}

- (void)mouseDown:(NSEvent *)event {
    _gesture = InspectIdle;
    CGPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    if (!_images.count || !CGRectContainsPoint(self.stage, p)) return;
    [self.window makeFirstResponder:self];
    NSInteger tool = _tools.selectedSegment;
    if (self.pair || tool == InspectPan) {
        _gesture = self.pair && tool == InspectSplit && fabs(p.x - self.divider) <= 10 ? InspectSliding : InspectMoving;
    } else if (hitPixel(self.map, p, false, &_start)) {
        _gesture = tool == InspectPick ? InspectSampling : InspectMeasuring;
    }
    _last = p;
    if (_gesture != InspectIdle) [self updateGesture:p];
}

- (void)mouseDragged:(NSEvent *)event {
    if (_gesture != InspectIdle) [self updateGesture:[self convertPoint:event.locationInWindow fromView:nil]];
}

- (void)mouseUp:(NSEvent *)event {
    [self mouseDragged:event];
    _gesture = InspectIdle;
}

- (void)cancelOperation:(id)sender { [self.window performClose:sender]; }

- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if ((event.modifierFlags & NSEventModifierFlagCommand) && _images.count) {
        NSString *key = event.charactersIgnoringModifiers.lowercaseString;
        if ([key isEqualToString:@"c"] && _color) { [self copy:nil]; return YES; }
        if ([key isEqualToString:@"0"]) { [self fit:nil]; return YES; }
        if ([key isEqualToString:@"1"]) { [self actual:nil]; return YES; }
        if ([key isEqualToString:@"="] || [key isEqualToString:@"+"]) { [self larger:nil]; return YES; }
        if ([key isEqualToString:@"-"]) { [self smaller:nil]; return YES; }
    }
    return [super performKeyEquivalent:event];
}

- (void)keyDown:(NSEvent *)event {
    if (event.keyCode == 53) { [self cancelOperation:self]; return; }
    if (self.pair && [event.charactersIgnoringModifiers isEqualToString:@" "]) {
        if (!event.isARepeat) {
            _tools.selectedSegment = _tools.selectedSegment == InspectOnlyA ? InspectOnlyB : InspectOnlyA;
            [self changeTool:nil];
        }
        return;
    }
    [super keyDown:event];
}
@end

@interface RSInspectController : NSWindowController <NSWindowDelegate>
@end

static RSInspectController *inspector; // main queue only
static atomic_bool decoding;
static atomic_bool scanning;

@implementation RSInspectController
- (void)windowWillClose:(NSNotification *)notification {
    if (inspector == self) inspector = nil;
}
@end

bool rustshot_inspect_busy(void) { return atomic_load(&decoding) || atomic_load(&scanning); }

static NSArray<NSData *> *copyInputs(const InspectPart *parts, size_t count) {
    if (!parts || count < 1 || count > 2) return nil;
    size_t remaining = 64 * 1024 * 1024;
    NSMutableArray *inputs = [NSMutableArray arrayWithCapacity:count];
    for (size_t i = 0; i < count; i++) {
        if (!parts[i].bytes || !parts[i].len || parts[i].len > remaining) return nil;
        [inputs addObject:[NSData dataWithBytes:parts[i].bytes length:parts[i].len]];
        remaining -= parts[i].len;
    }
    return inputs.copy;
}

// Synchronous worker call. Only local pixel data and plain textual payloads
// cross the boundary. Never resolve a URL or act on the detected content.
int rustshot_inspect_barcodes(const uint8_t *bytes, size_t length, void *context,
                              void (*sink)(void *, const uint8_t *, size_t)) {
    if (NSThread.isMainThread || !context || !sink) return 1;
    if (!bytes || !length || length > 32 * 1024 * 1024) return 3;
    if (atomic_exchange(&scanning, true)) return 2;
    @autoreleasepool {
        @try {
            InspectPart part = {bytes, length};
            NSArray *frames = decodeFrames(copyInputs(&part, 1));
            if (frames.count != 1) return 3;
            CGImageRef image = (__bridge CGImageRef)frames.firstObject;
            VNImageRequestHandler *handler = [[VNImageRequestHandler alloc]
                initWithCGImage:image options:@{}];
            VNDetectBarcodesRequest *request = [VNDetectBarcodesRequest new];
            if (![handler performRequests:@[request] error:NULL]) return 4;
            NSMutableArray<NSString *> *values = [NSMutableArray array];
            NSUInteger total = 0;
            for (VNBarcodeObservation *observation in request.results) {
                NSString *value = observation.payloadStringValue;
                if (!value.length) continue;
                if (values.count >= 128 || value.length > 65536 || total + value.length > 262144)
                    return 5;
                total += value.length;
                [values addObject:value];
            }
            if (!values.count) return 6;
            NSData *contents = [[values componentsJoinedByString:@"\n\n"]
                dataUsingEncoding:NSUTF8StringEncoding];
            if (!contents.length || contents.length > 1024 * 1024) return 5;
            sink(context, contents.bytes, contents.length);
            return 0;
        } @catch (NSException *exception) {
            return 4;
        } @finally {
            atomic_store(&scanning, false);
        }
    }
}

static int openInspector(const InspectPart *parts, size_t count, bool pick) {
    @autoreleasepool {
        if (!NSThread.isMainThread) return 1;
        if (atomic_exchange(&decoding, true)) return 2;
        RSInspectController *owner = nil;
        @try {
            NSArray *inputs = copyInputs(parts, count);
            NSScreen *screen = NSScreen.mainScreen;
            if (!inputs || !screen) { atomic_store(&decoding, false); return 3; }
            CGSize visible = screen.visibleFrame.size;
            NSRect frame = NSMakeRect(0, 0, clamp(visible.width * 0.8, 760, 1180),
                                            clamp(visible.height * 0.8, 360, 820));
            NSWindow *window = [[NSWindow alloc] initWithContentRect:frame styleMask:
                NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable |
                NSWindowStyleMaskMiniaturizable backing:NSBackingStoreBuffered defer:NO];
            RSInspectView *view = [[RSInspectView alloc] initWithFrame:frame];
            owner = [[RSInspectController alloc] initWithWindow:window];
            if (!owner || !view || !window) { atomic_store(&decoding, false); return 3; }
            window.releasedWhenClosed = NO;
            window.restorable = NO;
            window.contentMinSize = NSMakeSize(760, 300);
            window.title = count == 2 ? @"EaClip · 图片对比" :
                pick ? @"EaClip · 取色与测量" : @"EaClip · 大图预览";
            window.contentView = view;
            window.delegate = owner;
            [window center];
            [inspector close];
            inspector = owner;
            [window makeKeyAndOrderFront:nil];
            [window makeFirstResponder:view];
            // Never make a worker the last strong owner of an AppKit object.
            __weak RSInspectController *ticket = owner;
            dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
                @autoreleasepool {
                    NSArray *images = nil;
                    @try { images = decodeFrames(inputs); }
                    @catch (NSException *exception) { images = nil; }
                    dispatch_async(dispatch_get_main_queue(), ^{
                        atomic_store(&decoding, false);
                        RSInspectController *current = ticket;
                        if (!current || inspector != current) return; // Esc during decode
                        @try { [(RSInspectView *)current.window.contentView showImages:images startPicking:pick]; }
                        @catch (NSException *exception) { [current close]; }
                    });
                }
            });
            return 0;
        } @catch (NSException *exception) {
            atomic_store(&decoding, false);
            [owner close];
            return 3;
        }
    }
}

int rustshot_inspect_open(const InspectPart *parts, size_t count) {
    return openInspector(parts, count, false);
}

int rustshot_inspect_pick(const InspectPart *part) {
    return openInspector(part, 1, true);
}

// Geometry, ImageIO and bitmap tests. No application, window, pasteboard,
// source file or screen access is needed, even on a headless build runner.
int rustshot_inspect_geometry_fixture(void) {
    CGRect stage = CGRectMake(0, 38, 832, 432);
    CGSize extent = CGSizeMake(1600, 800);
    InspectMap map = makeMap(stage, extent, CGPointMake(800, 400), 0, 2);
    if (map.scale != 0.5) return 1;
    CGPoint p = position(map, CGPointZero), pixel;
    if (p.x != 16 || p.y != 454 || !hitPixel(map, p, false, &pixel) ||
        pixel.x != 0 || pixel.y != 0) return 2;
    CGPoint outside = position(map, CGPointMake(1600, 800));
    if (hitPixel(map, outside, false, &pixel)) return 3;
    if (!hitPixel(map, outside, true, &pixel) || pixel.x != 1599 || pixel.y != 799) return 4;
    CGPoint anchor = CGPointMake(456, 258);
    InspectMap zoomed = zoomMap(map, anchor, 2, 2);
    CGPoint u = sourcePoint(map, anchor), v = sourcePoint(zoomed, anchor);
    if (distanceBetween(u, v) > 0.0001 || distanceBetween(u, CGPointMake(u.x + 3, u.y - 4)) != 5) return 5;
    InspectMap edge = makeMap(stage, extent, CGPointMake(-1, 900), 2, 2);
    if (edge.center.x != 208 || edge.center.y != 692) return 6;
    return 0;
}

static NSData *syntheticPng(const uint8_t *pixels, size_t w, size_t h) {
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    NSData *data = [NSData dataWithBytes:pixels length:w * h * 4];
    CGDataProviderRef provider = CGDataProviderCreateWithCFData((__bridge CFDataRef)data);
    CGImageRef image = CGImageCreate(w, h, 8, 32, w * 4, space,
        kCGBitmapByteOrder32Big | kCGImageAlphaLast, provider, NULL, false, kCGRenderingIntentDefault);
    CGDataProviderRelease(provider);
    CGColorSpaceRelease(space);
    if (!image) return nil;
    NSMutableData *png = [NSMutableData data];
    CGImageDestinationRef dst = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)png,
        CFSTR("public.png"), 1, NULL);
    if (dst) CGImageDestinationAddImage(dst, image, NULL);
    BOOL ok = dst && CGImageDestinationFinalize(dst);
    if (dst) CFRelease(dst);
    CGImageRelease(image);
    return ok ? png : nil;
}

int rustshot_inspect_image_fixture(void) {
    @autoreleasepool {
        const uint8_t a[] = {255,0,0,255, 0,255,0,255, 0,0,255,128, 255,255,255,255};
        const uint8_t b[] = {0,0,0,255, 255,255,0,255};
        NSData *first = syntheticPng(a, 2, 2), *second = syntheticPng(b, 2, 1);
        if (!first || !second) return 1;
        InspectPart pair[] = {{first.bytes, first.length}, {second.bytes, second.length}};
        if (copyInputs(pair, 0) || copyInputs(pair, 3) || copyInputs(NULL, 1)) return 2;
        NSArray *frames = decodeFrames(copyInputs(pair, 2));
        if (frames.count != 2 || decodeFrames(@[first, [NSData data]])) return 3;
        CGImageRef image = (__bridge CGImageRef)frames[0];
        if (![sampleHex(image, CGPointZero) isEqualToString:@"#FF0000"] ||
            ![sampleHex(image, CGPointMake(1, 0)) isEqualToString:@"#00FF00"] ||
            ![sampleHex(image, CGPointMake(0, 1)) isEqualToString:@"#0000FF80"] ||
            sampleHex(image, CGPointMake(2, 0))) return 4;
        InspectMap map = makeMap(CGRectMake(0, 0, 2, 2), CGSizeMake(2, 2), CGPointMake(1, 1), 1, 1);
        uint8_t rgba[16] = {0};
        CGContextRef ctx = bitmap(rgba, 2, 2);
        if (!ctx) return 5;
        paintFrames(ctx, map, frames, InspectSplit, 1, 1);
        CGContextFlush(ctx);
        // Left is A, top right is B. B does not cover the bottom right.
        BOOL split = rgba[0] == 255 && rgba[1] == 0 && rgba[4] == 255 &&
            rgba[5] == 255 && rgba[7] == 255 && rgba[11] == 128 && rgba[15] == 0;
        CGContextClearRect(ctx, map.stage);
        paintFrames(ctx, map, frames, InspectOnlyA, 1, 1);
        CGContextFlush(ctx);
        BOOL single = rgba[4] == 0 && rgba[5] == 255 && rgba[15] == 255;
        CGContextRelease(ctx);
        if (!split || !single) return 6;
        return [sampleHex(image, CGPointMake(1, 1)) isEqualToString:@"#FFFFFF"] ? 0 : 7;
    }
}
