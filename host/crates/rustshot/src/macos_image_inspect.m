// Nonmodal image inspection. Only the explicit Copy action writes to a
// pasteboard. Input images never leave memory and are never modified.
#import <AppKit/AppKit.h>
#import "macos_language.h"
#import <ImageIO/ImageIO.h>
#import <Vision/Vision.h>
#include <math.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>

#import "macos_image_adjust.h"

typedef struct { const uint8_t *bytes; size_t len; } InspectPart;
enum { InspectPan, InspectPick, InspectMeasure };
enum { InspectSideBySide, InspectOnlyA, InspectOnlyB, InspectSplit };
enum { InspectIdle, InspectMoving, InspectSliding, InspectSampling, InspectMeasuring };

// AppKit view coordinates are in points, origin bottom left. The document
// uses oriented image pixels, origin top left.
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

// The array order is always the original A/B order, never the visual order.
// A split compares top-left-aligned pixels on one common canvas. Independent
// panes share the relative center and fit multiplier of CompareViewport.
typedef struct {
    InspectMap maps[2];
    CGRect clips[2];
    CGSize sizes[2];
} InspectLayout;

typedef struct {
    CGPoint center; // normalized source coordinates; y increases downwards
    CGFloat zoom;
} InspectViewport;

static InspectViewport fittedView(void) {
    return (InspectViewport){CGPointMake(.5,.5),1};
}

static InspectLayout pairLayout(CGRect stage, CGSize a, CGSize b, NSInteger mode, BOOL swapped,
                                CGFloat divider, CGFloat backing, InspectViewport view) {
    InspectLayout layout = {.sizes = {a,b}};
    CGSize common = CGSizeMake(MAX(a.width,b.width),MAX(a.height,b.height));
    CGFloat half = floor(stage.size.width * backing / 2) / backing;
    for (NSInteger i=0; i<2; ++i) {
        BOOL right = (i == 1) != swapped;
        CGRect pane = stage;
        if (mode == InspectSideBySide) {
            pane.size.width = half;
            if (right) pane.origin.x = CGRectGetMaxX(stage) - half;
        }
        CGRect clip = pane;
        if (mode == InspectSplit) {
            CGFloat cut = clamp(divider,CGRectGetMinX(stage),CGRectGetMaxX(stage));
            if (right) clip.origin.x = cut;
            clip.size.width = right ? CGRectGetMaxX(stage)-cut : cut-clip.origin.x;
        } else if ((mode == InspectOnlyA && i) || (mode == InspectOnlyB && !i)) {
            clip = CGRectZero;
        }
        CGSize size = mode == InspectSplit ? common : layout.sizes[i];
        CGFloat pad = MIN(pane.size.width,pane.size.height) > 32 ? 32 : 0;
        CGFloat fit = MIN((pane.size.width-pad)/size.width,(pane.size.height-pad)/size.height);
        CGPoint center = CGPointMake(view.center.x*size.width,view.center.y*size.height);
        layout.maps[i] = (InspectMap){pane,size,center,fit*view.zoom};
        layout.clips[i] = clip;
    }
    return layout;
}

static NSInteger sideAt(InspectLayout layout, CGPoint point) {
    for (NSInteger i=0; i<2; ++i)
        if (CGRectContainsPoint(layout.clips[i],point)) return i;
    return -1;
}

static BOOL sourcePixel(InspectLayout layout, NSInteger side, CGPoint point, BOOL drag, CGPoint *out) {
    if (side < 0 || side > 1 || CGRectIsEmpty(layout.clips[side])) return NO;
    CGRect clip = layout.clips[side];
    if (!CGRectContainsPoint(clip,point)) {
        if (!drag || !isfinite(point.x) || !isfinite(point.y)) return NO;
        // A drag stays on its starting image, even after crossing the divider.
        point.x = clamp(point.x,CGRectGetMinX(clip),nextafter(CGRectGetMaxX(clip),-INFINITY));
        point.y = clamp(point.y,CGRectGetMinY(clip),nextafter(CGRectGetMaxY(clip),-INFINITY));
    }
    InspectMap map = layout.maps[side];
    map.size = layout.sizes[side]; // the other image may be larger
    return hitPixel(map,point,drag,out);
}

static InspectViewport panPair(InspectViewport view, InspectMap map, CGFloat dx, CGFloat dy) {
    if (!isfinite(dx) || !isfinite(dy) || !(map.scale > 0)) return view;
    view.center.x = clamp(view.center.x-dx/(map.size.width*map.scale),0,1);
    view.center.y = clamp(view.center.y+dy/(map.size.height*map.scale),0,1);
    return view;
}

static InspectViewport zoomPair(InspectViewport view, InspectMap map, CGPoint anchor, CGFloat factor) {
    if (!isfinite(factor) || factor <= 0 || !CGRectContainsPoint(map.stage,anchor)) return view;
    CGFloat old = view.zoom;
    view.zoom = clamp(old*factor,1.0/65536,65536);
    // Hold the original pixel under the pointer, using the pane where the
    // event began. Both images then inherit the resulting normalized center.
    CGFloat shift = old/view.zoom - 1;
    return panPair(view,map,(anchor.x-CGRectGetMidX(map.stage))*shift,
                            (anchor.y-CGRectGetMidY(map.stage))*shift);
}

// Zoom applies to the whole scene, but only hand Quartz the visible source
// pixels. At high magnification a full transformed image can span millions of
// points. Keep one extra source pixel on each side for resampling.
static CGRect visiblePixels(InspectMap map, CGRect clip, CGSize size) {
    CGPoint top = sourcePoint(map,CGPointMake(CGRectGetMinX(clip),CGRectGetMaxY(clip)));
    CGPoint bottom = sourcePoint(map,CGPointMake(CGRectGetMaxX(clip),CGRectGetMinY(clip)));
    CGRect area = CGRectMake(top.x,top.y,bottom.x-top.x,bottom.y-top.y);
    return CGRectIntersection(CGRectIntegral(CGRectInset(area,-1,-1)),(CGRect){CGPointZero,size});
}

static void paintFrames(CGContextRef ctx, InspectLayout layout, NSArray *frames, CGFloat backing) {
    for (NSUInteger index=0; index<frames.count; ++index) {
        if (CGRectIsEmpty(layout.clips[index])) continue;
        InspectMap map = layout.maps[index];
        CGSize extent = layout.sizes[index];
        CGRect source = visiblePixels(map,layout.clips[index],extent);
        if (CGRectIsEmpty(source)) continue;
        CGImageRef image = (__bridge CGImageRef)frames[index], crop = NULL;
        if (!CGSizeEqualToSize(source.size,extent)) {
            crop = CGImageCreateWithImageInRect(image,source);
            if (!crop) continue;
            image = crop;
        }
        CGPoint origin = position(map,source.origin);
        CGFloat width = source.size.width * map.scale, height = source.size.height * map.scale;
        CGContextSaveGState(ctx);
        CGContextClipToRect(ctx,layout.clips[index]);
        CGContextSetInterpolationQuality(ctx,map.scale*backing >= 1 ? kCGInterpolationNone : kCGInterpolationHigh);
        CGContextDrawImage(ctx,CGRectMake(origin.x,origin.y-height,width,height),image);
        CGContextRestoreGState(ctx);
        if (crop) CGImageRelease(crop);
    }
}

static NSString *inspectText(NSString *zh, NSString *en) {
    return rsUIIsChinese() ? zh : en;
}

static NSString *inspectTitle(BOOL pair, BOOL pick) {
    return pair ? inspectText(@"EaClip · 图片对比",@"EaClip · Compare Images") :
        pick ? inspectText(@"EaClip · 取色与测量",@"EaClip · Color and Distance") :
               inspectText(@"EaClip · 大图预览",@"EaClip · Image Preview");
}

static NSString *inspectPercent(CGFloat percent) {
    if (percent > 0 && percent < .01) return @"<0.01%";
    return [NSString stringWithFormat:percent < 10 ? @"%.2f%%" : @"%.0f%%",percent];
}

static bool copyColor(NSPasteboard *board, NSString *color) {
    @try {
        if (!board || !color.length) return false;
        NSInteger before = board.changeCount;
        NSPasteboardItem *item = [NSPasteboardItem new];
        if (![item setString:color forType:NSPasteboardTypeString] ||
            ![item setData:[NSData data] forType:@"org.nspasteboard.AutoGeneratedType"]) return false;
        if (before < 0 || board.changeCount != before) return false;
        NSInteger version = [board clearContents];
        return board && version >= 0 && board.changeCount == version && [board writeObjects:@[item]];
    } @catch (NSException *exception) { return false; }
}

@class RSInspectSwatch;
@interface RSInspectView : NSView <NSTextFieldDelegate>
@property(nonatomic,readonly) BOOL readOnly;
@property(nonatomic,copy) NSString *adjustmentFormat;
- (void)retireAdjustment;
- (void)retireInspection;
- (void)clearMark;
- (void)useSample:(RSInspectSwatch *)sender;
- (void)convertColor:(id)sender;
- (void)copySamples:(id)sender;
- (void)clearSamples:(id)sender;
- (instancetype)initWithFrame:(NSRect)frame readOnly:(BOOL)readOnly;
- (void)prepareForPair:(BOOL)pair pick:(BOOL)pick;
- (void)showImages:(NSArray *)images startPicking:(BOOL)pick;
@end

#import "macos_inspect_colors.h"

@implementation RSInspectView {
    NSArray *_images;
    NSSegmentedControl *_tools, *_modes;
    NSButton *_copyButton, *_swapButton, *_fitButton, *_actualButton;
    NSTextField *_status, *_sizeLabel, *_zoomLabel;
    CGSize _sizes[2];
    InspectViewport _viewport;
    CGPoint _center, _last, _start, _end;
    CGFloat _scale, _split;
    NSInteger _gesture, _active, _gestureSide, _markedSide;
    BOOL _marked, _swapped, _requestedPair, _requestedPick, _failed;
    NSString *_color;
    RSInspectSamples *_palette;
    NSPopUpButton *_format;
    NSString *_converted;
    BOOL _invalidColor, _draft;
#ifdef RUSTSHOT_SMOKE
    NSPasteboard *_fixtureBoard;
#endif
}

- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)pair { return _images.count == 2; }
- (NSInteger)mode { return self.pair ? _modes.selectedSegment : InspectOnlyA; }
- (BOOL)twoVisible { return self.mode == InspectSideBySide || self.mode == InspectSplit; }
- (CGRect)stage {
    CGFloat extra = _palette && !_palette.hidden ? 38 : 0;
    return CGRectMake(0,38+extra,self.bounds.size.width,
                      MAX(1,self.bounds.size.height-(self.pair ? 120 : 84)-extra));
}
- (CGFloat)backing { return MAX(1,self.window.backingScaleFactor); }
- (CGFloat)divider { return round(self.bounds.size.width * _split * self.backing) / self.backing; }
- (InspectLayout)inspectLayout {
    if (self.pair)
        return pairLayout(self.stage,_sizes[0],_sizes[1],self.mode,_swapped,self.divider,self.backing,_viewport);
    InspectLayout layout = {0};
    layout.sizes[0] = _sizes[0];
    layout.maps[0] = makeMap(self.stage,_sizes[0],_center,_scale,self.backing);
    layout.clips[0] = self.stage;
    return layout;
}
- (InspectMap)mapForSide:(NSInteger)side {
    InspectLayout layout = self.inspectLayout;
    return layout.maps[side];
}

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
        _status = [self labelAt:NSMakeRect(14,10,frame.size.width-28,19)];
        _status.autoresizingMask = NSViewWidthSizable;
        _split = .5;
        _viewport = fittedView();
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(languageChanged:)
            name:RSUILanguageDidChange object:nil];
    }
    return self;
}

- (instancetype)initWithFrame:(NSRect)frame readOnly:(BOOL)readOnly {
    if ((self = [self initWithFrame:frame])) _readOnly = readOnly;
    return self;
}

- (void)prepareForPair:(BOOL)pair pick:(BOOL)pick {
    _requestedPair = pair;
    _requestedPick = pick;
    [self languageChanged:nil];
}

- (void)languageChanged:(NSNotification *)notification {
    self.window.title = _readOnly ? inspectText(@"EaClip · 查看图片",@"EaClip · View Image") :
        inspectTitle(_requestedPair,_requestedPick);
    if (_adjustmentFormat && _requestedPair) {
        self.window.title = [NSString stringWithFormat:inspectText(
            @"前后对比 · A 原图 / B %@ 成品",@"Compare · A Original / B %@ Output"),_adjustmentFormat];
    } else if (_adjustmentFormat) {
        self.window.title = [NSString stringWithFormat:inspectText(
            @"取色与测量 · %@ 成品",@"Color & Measure · %@ Output"),_adjustmentFormat];
    }
    if (!_images.count) {
        _status.stringValue = _failed ? inspectText(@"无法查看。请选择静态图片，每张最多 3200 万像素。按 Esc 关闭。",
            @"Choose still images up to 32 megapixels each. Press Esc to close.") :
            inspectText(@"正在解码图片…",@"Decoding images…");
        return;
    }
    [_tools setLabel:inspectText(@"平移",@"Pan") forSegment:InspectPan];
    [_tools setLabel:inspectText(@"取色",@"Pick") forSegment:InspectPick];
    [_tools setLabel:inspectText(@"测距",@"Measure") forSegment:InspectMeasure];
    [_modes setLabel:inspectText(@"并排",@"Side by side") forSegment:InspectSideBySide];
    [_modes setLabel:inspectText(@"图 A",@"A") forSegment:InspectOnlyA];
    [_modes setLabel:inspectText(@"图 B",@"B") forSegment:InspectOnlyB];
    [_modes setLabel:inspectText(@"分界",@"Split") forSegment:InspectSplit];
    _modes.toolTip = inspectText(@"1 并排 · 2 图 A · 3 图 B · 4 分界 · 空格切换 A/B",
        @"1 Side by side · 2 A · 3 B · 4 Split · Space switches A/B");
    _swapButton.title = inspectText(@"交换左右",@"Swap");
    _swapButton.toolTip = inspectText(@"交换左右位置，A/B 标识不变 (X)",@"Swap positions and keep A/B identities (X)");
    _fitButton.title = inspectText(@"适应",@"Fit");
    _fitButton.toolTip = inspectText(@"适应窗口 (F / ⌘0)",@"Fit to window (F / ⌘0)");
    _actualButton.toolTip = inspectText(@"当前图片按原始像素显示 (0 / ⌘1)",
                                         @"Show the active image at actual size (0 / ⌘1)");
    _copyButton.title = inspectText(@"复制色值",@"Copy Color");
    _copyButton.toolTip = inspectText(@"按所选格式复制色值 (⌘C)",@"Copy in the selected format (⌘C)");
    [_format setAccessibilityLabel:inspectText(@"色值格式",@"Color format")];
    [_palette refreshFormat:_format.indexOfSelectedItem];
    [self refresh];
}

- (void)retireAdjustment {
    if (!_adjustmentFormat) return;
    [self retireInspection];
}

- (void)retireInspection {
    [NSNotificationCenter.defaultCenter removeObserver:self name:RSUILanguageDidChange object:nil];
    _images = nil;
    [self clearMark];
    _palette.input.stringValue = @"";
    [_palette.samples removeAllObjects];
    [_palette refreshFormat:0];
    _palette.hidden = _format.hidden = _copyButton.hidden = YES;
    _status.stringValue = @"";
    self.needsDisplay = YES;
}

- (void)showImages:(NSArray *)images startPicking:(BOOL)pick {
    if (!images.count || (_readOnly && images.count != 1)) {
        _failed = YES;
        [self languageChanged:nil];
        return;
    }
    _images = images;
    _requestedPair = self.pair;
    _requestedPick = pick;
    _sizes[0] = dimensions((__bridge CGImageRef)images[0]);
    if (self.pair) _sizes[1] = dimensions((__bridge CGImageRef)images[1]);
    _center = CGPointMake(_sizes[0].width/2,_sizes[0].height/2);
    CGFloat w = self.bounds.size.width, y = self.bounds.size.height-37;
    if (self.pair) {
        _modes = [NSSegmentedControl segmentedControlWithLabels:@[@"",@"",@"",@""]
            trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(changeMode:)];
        _modes.frame = NSMakeRect(12,y,290,27);
        [_modes setWidth:102 forSegment:InspectSideBySide];
        [_modes setWidth:52 forSegment:InspectOnlyA];
        [_modes setWidth:52 forSegment:InspectOnlyB];
        [_modes setWidth:64 forSegment:InspectSplit];
        // A resized B could fall entirely under A on a common split canvas.
        // Start edits with both frames fitted, matching the desktop tool.
        _modes.selectedSegment = _adjustmentFormat ? InspectSideBySide : InspectSplit;
        _modes.autoresizingMask = NSViewMinYMargin;
        [self addSubview:_modes];
        _swapButton = [self button:@"" frame:NSMakeRect(309,y,94,27) action:@selector(swap:)];
    }
    CGFloat labelX = self.pair ? 414 : 508;
    _sizeLabel = [self labelAt:NSMakeRect(labelX,y+4,w-labelX-14,19)];
    _sizeLabel.autoresizingMask = NSViewMinYMargin | NSViewWidthSizable;
    _sizeLabel.alignment = NSTextAlignmentRight;
    if (self.pair) y -= 36;
    if (!_readOnly) {
        _tools = [NSSegmentedControl segmentedControlWithLabels:@[@"",@"",@""]
            trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(changeTool:)];
        _tools.frame = NSMakeRect(12,y,205,27);
        [_tools setWidth:53 forSegment:InspectPan];
        [_tools setWidth:55 forSegment:InspectPick];
        [_tools setWidth:79 forSegment:InspectMeasure];
        _tools.autoresizingMask = NSViewMinYMargin;
        _tools.selectedSegment = pick && !self.pair ? InspectPick : InspectPan;
        [self addSubview:_tools];
        _copyButton = [self button:@"" frame:NSMakeRect(w-104,5,96,28) action:@selector(copy:)];
        _copyButton.autoresizingMask = NSViewMinXMargin | NSViewMaxYMargin;
        _format = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(w-198,5,92,28) pullsDown:NO];
        [_format addItemsWithTitles:@[@"HEX",@"RGB",@"HSL",@"HSV"]];
        _format.target = self;
        _format.action = @selector(changeFormat:);
        _format.autoresizingMask = NSViewMinXMargin | NSViewMaxYMargin;
        [self addSubview:_format];
        _palette = [[RSInspectSamples alloc] initWithFrame:NSMakeRect(0,38,w,36) owner:self];
        _palette.hidden = YES;
        [self addSubview:_palette];
    }
    CGFloat x = _readOnly ? 12 : 224;
    [self button:@"−" frame:NSMakeRect(x,y,36,27) action:@selector(smaller:)];
    [self button:@"＋" frame:NSMakeRect(x+36,y,36,27) action:@selector(larger:)];
    _fitButton = [self button:@"" frame:NSMakeRect(x+76,y,60,27) action:@selector(fit:)];
    _actualButton = [self button:@"1:1" frame:NSMakeRect(x+136,y,self.pair ? 74 : 55,27) action:@selector(actual:)];
    _zoomLabel = [self labelAt:NSMakeRect(self.pair ? 444 : x+198,y+4,self.pair ? w-458 : 80,19)];
    _zoomLabel.autoresizingMask = NSViewMinYMargin | (self.pair ? NSViewWidthSizable : 0);
    [self languageChanged:nil];
    [self changeTool:nil];
}

- (BOOL)canUseColors {
    return !_readOnly && _images.count && _palette && !_palette.hidden && _tools.selectedSegment == InspectPick;
}

- (NSString *)activeColor {
    if (!self.canUseColors || _draft || _invalidColor) return nil;
    return inspectFormat(_converted ?: (_marked ? _color : nil),_format.indexOfSelectedItem);
}

- (NSString *)statusText {
    NSInteger tool = _tools.selectedSegment;
    NSString *prefix = self.pair ? (_markedSide ? @"B   " : @"A   ") : @"";
    if (tool == InspectPick) {
        if (_invalidColor) return inspectText(@"色值无效。支持 HEX、RGB、HSL、HSV 和透明度。",
                                              @"Invalid color. Use HEX, RGB, HSL or HSV with optional alpha.");
        if (_draft) return inspectText(@"按回车转换色值。",@"Press Return to convert the color.");
        if (_converted) return [NSString stringWithFormat:inspectText(@"转换结果    %@",@"Result    %@"),self.activeColor];
        if (_marked)
            return _color ? [NSString stringWithFormat:@"%@%@    sRGB    X %.0f    Y %.0f px",
                prefix,self.activeColor,_end.x,_end.y] : inspectText(@"取色失败",@"Could not sample this color");
        return inspectText(@"点击或拖动取色，松开留样。点色样转换，⌘C 复制。",
                           @"Click or drag to sample. Select a swatch to convert. ⌘C copies the color.");
    }
    if (_marked && tool == InspectMeasure)
        return [NSString stringWithFormat:inspectText(@"%@距离 %.2f px    Δx %+.0f px    Δy %+.0f px",
            @"%@Distance %.2f px    Δx %+.0f px    Δy %+.0f px"),
            prefix,distanceBetween(_start,_end),_end.x-_start.x,_end.y-_start.y];
    if (tool == InspectMeasure)
        return inspectText(@"在同一张图内拖动，测量两点间的原图像素距离。",@"Drag within an image to measure the distance in source pixels.");
    if (self.mode == InspectSplit)
        return inspectText(@"拖动分界线或图片 · 1 并排 · 2 图 A · 3 图 B · 4 分界 · X 交换 · 空格切图",
                           @"Drag the divider or image · 1 Side by side · 2 A · 3 B · 4 Split · X Swap · Space A/B");
    if (self.mode == InspectSideBySide)
        return inspectText(@"滚轮同步缩放 · 拖动同步平移 · F 适应 · 0 原始大小 · X 交换 · 空格切图 · 4 分界",
                           @"Wheel to zoom both · Drag to pan · F Fit · 0 Actual · X Swap · Space A/B · 4 Split");
    if (self.pair)
        return inspectText(@"空格切换 A/B · 1 并排 · 4 分界 · F 适应 · 0 原始大小",
                           @"Space switches A/B · 1 Side by side · 4 Split · F Fit · 0 Actual");
    return inspectText(@"拖动平移，滚轮或双指捏合缩放。按 Esc 关闭。",@"Drag to pan, scroll or pinch to zoom. Esc closes.");
}

- (void)refresh {
    if (!_images.count) return;
    InspectLayout layout = self.inspectLayout;
    if (!self.pair) _center = layout.maps[0].center;
    CGFloat backing = self.backing;
    if (self.twoVisible) {
        NSInteger l = _swapped ? 1 : 0, r = 1-l;
        _sizeLabel.stringValue = [NSString stringWithFormat:inspectText(
            @"左 %c %.0f×%.0f    右 %c %.0f×%.0f",@"Left %c %.0f×%.0f    Right %c %.0f×%.0f"),
            (int)('A'+l),_sizes[l].width,_sizes[l].height,(int)('A'+r),_sizes[r].width,_sizes[r].height];
        _zoomLabel.stringValue = [NSString stringWithFormat:@"%c %@    %c %@",
            (int)('A'+l),inspectPercent(layout.maps[l].scale*backing*100),
            (int)('A'+r),inspectPercent(layout.maps[r].scale*backing*100)];
    } else {
        _sizeLabel.stringValue = [NSString stringWithFormat:@"%@%.0f × %.0f px",
            self.pair ? (_active ? @"B   " : @"A   ") : @"",_sizes[_active].width,_sizes[_active].height];
        _zoomLabel.stringValue = inspectPercent(layout.maps[_active].scale*backing*100);
    }
    _actualButton.title = self.pair ? (_active ? @"B 1:1" : @"A 1:1") : @"1:1";
    _swapButton.enabled = self.twoVisible;
    _copyButton.enabled = self.activeColor != nil;
    _status.stringValue = self.statusText;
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

- (void)clearMark {
    _gesture = InspectIdle;
    _marked = NO;
    _color = nil;
    _converted = nil;
    _invalidColor = _draft = NO;
}

- (void)changeTool:(id)sender {
    [self clearMark];
    BOOL picking = !_readOnly && _tools.selectedSegment == InspectPick;
    _palette.hidden = _format.hidden = _copyButton.hidden = !picking;
    _palette.input.stringValue = @"";
    _status.frame = NSMakeRect(14,10,self.bounds.size.width-(picking ? 220 : 28),19);
    [self.window makeFirstResponder:self];
    [self refresh];
}

- (void)changeMode:(id)sender {
    if (self.mode == InspectOnlyA) _active = 0;
    if (self.mode == InspectOnlyB) _active = 1;
    [self changeTool:nil];
}

- (void)swap:(id)sender {
    if (!self.twoVisible) return;
    _swapped = !_swapped;
    [self changeTool:nil]; // retire the old sample and any outstanding drag
}

- (void)resetCursorRects {
    [super resetCursorRects];
    if (!_images.count) return;
    BOOL moving = _tools.selectedSegment == InspectPan;
    [self addCursorRect:self.stage cursor:moving ? NSCursor.openHandCursor : NSCursor.crosshairCursor];
    if (moving && self.mode == InspectSplit) {
        [self addCursorRect:NSMakeRect(self.divider-10,self.stage.origin.y,20,self.stage.size.height)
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
        InspectLayout layout = self.inspectLayout;
        paintFrames(ctx,layout,_images,self.backing);
        if (self.twoVisible) {
            BOOL split = self.mode == InspectSplit;
            CGFloat x = split ? self.divider : CGRectGetMidX(stage);
            CGContextSetRGBFillColor(ctx,0,0,0,.65);
            CGContextFillRect(ctx,CGRectMake(x-2,stage.origin.y,4,stage.size.height));
            CGContextSetRGBFillColor(ctx,1,1,1,split ? 1 : .38);
            CGContextFillRect(ctx,CGRectMake(x-1,stage.origin.y,2,stage.size.height));
            if (split && _tools.selectedSegment == InspectPan) {
                CGContextFillEllipseInRect(ctx,CGRectMake(x-10,CGRectGetMidY(stage)-10,20,20));
                CGContextSetRGBFillColor(ctx,.12,.24,.37,1);
                for (int d=-1; d<=1; d+=2)
                    CGContextFillRect(ctx,CGRectMake(x+d*2-1,CGRectGetMidY(stage)-5,2,10));
            }
        }
        if (_marked) {
            InspectMap map = layout.maps[_markedSide];
            CGContextClipToRect(ctx,layout.clips[_markedSide]);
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

- (void)zoom:(CGFloat)factor at:(CGPoint)point side:(NSInteger)side {
    if (!_images.count || !isfinite(factor) || factor <= 0 || side < 0 || side >= (NSInteger)_images.count) return;
    InspectMap map = [self mapForSide:side];
    if (self.pair) {
        _active = side;
        _viewport = zoomPair(_viewport,map,point,factor);
    } else {
        map = zoomMap(map,point,map.scale*factor,self.backing);
        _scale = map.scale;
        _center = map.center;
    }
    [self refresh];
}

- (void)zoom:(CGFloat)factor at:(CGPoint)point {
    if (!_images.count) return;
    [self zoom:factor at:point side:sideAt(self.inspectLayout,point)];
}

- (void)zoomCenter:(CGFloat)factor {
    CGRect pane = [self mapForSide:_active].stage;
    [self zoom:factor at:CGPointMake(CGRectGetMidX(pane),CGRectGetMidY(pane)) side:_active];
    [self.window makeFirstResponder:self];
}

- (void)larger:(id)sender { [self zoomCenter:1.25]; }
- (void)smaller:(id)sender { [self zoomCenter:.8]; }
- (void)actual:(id)sender { [self zoomCenter:1/(self.backing*[self mapForSide:_active].scale)]; }
- (void)fit:(id)sender {
    _scale = 0;
    _center = CGPointMake(_sizes[0].width/2,_sizes[0].height/2);
    _viewport = fittedView();
    [self refresh];
    [self.window makeFirstResponder:self];
}

- (void)changeFormat:(id)sender {
    if (!self.canUseColors) return;
    [_palette refreshFormat:_format.indexOfSelectedItem];
    [self refresh];
}

- (void)controlTextDidChange:(NSNotification *)notification {
    if (!self.canUseColors || notification.object != _palette.input) return;
    [self clearMark];
    _draft = _palette.input.stringValue.length != 0;
    [self refresh];
}

- (void)convertColor:(id)sender {
    if (!self.canUseColors || [(NSTextView *)_palette.input.currentEditor hasMarkedText]) return;
    [self clearMark];
    _converted = inspectFormat(_palette.input.stringValue,0);
    _invalidColor = !_converted;
    if (_converted) [self.window makeFirstResponder:self];
    [self refresh];
}

- (void)useSample:(RSInspectSwatch *)sender {
    if (!self.canUseColors || ![_palette.chips containsObject:sender] || !sender.hex ||
        [(NSTextView *)_palette.input.currentEditor hasMarkedText]) return;
    _palette.input.stringValue = sender.hex;
    [self convertColor:sender];
}

- (void)clearSamples:(id)sender {
    if (!self.canUseColors || [(NSTextView *)_palette.input.currentEditor hasMarkedText]) return;
    [self clearMark];
    _palette.input.stringValue = @"";
    [_palette.samples removeAllObjects];
    [_palette refreshFormat:_format.indexOfSelectedItem];
    [self.window makeFirstResponder:self];
    [self refresh];
}

- (NSPasteboard *)colorBoard {
    if (!self.canUseColors) return nil;
#ifdef RUSTSHOT_SMOKE
    if (_fixtureBoard) return _fixtureBoard;
#endif
    if (!self.window.visible || self.window.miniaturized || self.window.contentView != self) return nil;
    return NSPasteboard.generalPasteboard;
}

- (void)copySamples:(id)sender {
    if (!self.canUseColors || !_palette.samples.count) return;
    NSString *text = inspectColorText(_palette.samples,_format.indexOfSelectedItem);
    BOOL ok = text && copyColor(self.colorBoard,text);
    _status.stringValue = ok ? inspectText(@"已按取色顺序复制全部色样。",@"Copied all samples in picking order.") :
                               inspectText(@"复制失败，请重试",@"Copy failed. Try again.");
    [self.window makeFirstResponder:self];
}

- (void)copy:(id)sender {
    NSString *text = self.activeColor;
    if (!text) return;
    BOOL ok = copyColor(self.colorBoard,text);
    _status.stringValue = [NSString stringWithFormat:@"%@    %@",text,
        ok ? inspectText(@"色值已复制",@"Color copied") : inspectText(@"复制失败，请重试",@"Copy failed. Try again.")];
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

- (void)panSide:(NSInteger)side dx:(CGFloat)dx dy:(CGFloat)dy {
    InspectMap map = [self mapForSide:side];
    if (self.pair) _viewport = panPair(_viewport,map,dx,dy);
    else {
        _center.x -= dx/map.scale;
        _center.y += dy/map.scale;
    }
}

- (void)updateGesture:(CGPoint)p {
    if (!isfinite(p.x) || !isfinite(p.y)) return;
    if (_gesture == InspectMoving) {
        [self panSide:_gestureSide dx:p.x-_last.x dy:p.y-_last.y];
    } else if (_gesture == InspectSliding) {
        _split = clamp(p.x,10,self.bounds.size.width-10)/self.bounds.size.width;
    } else if (_gesture == InspectSampling || _gesture == InspectMeasuring) {
        BOOL clampDrag = !self.pair || _gesture == InspectMeasuring;
        if (!sourcePixel(self.inspectLayout,_gestureSide,p,clampDrag,&_end)) {
            _marked = NO;
            _color = nil;
            [self refresh];
            return;
        }
        _marked = YES;
        _markedSide = _gestureSide;
        if (_gesture == InspectSampling)
            _color = sampleHex((__bridge CGImageRef)_images[_markedSide],_end);
    }
    _last = p;
    [self refresh];
}

- (void)beginGesture:(CGPoint)p {
    _gesture = InspectIdle;
    if (!_images.count || !CGRectContainsPoint(self.stage,p)) return;
    [self.window makeFirstResponder:self];
    InspectLayout layout = self.inspectLayout;
    NSInteger side = sideAt(layout,p);
    if (side < 0) { [self clearMark]; [self refresh]; return; }
    NSInteger tool = _readOnly ? InspectPan : _tools.selectedSegment;
    if (tool == InspectPan) {
        _gesture = self.mode == InspectSplit && fabs(p.x-self.divider) <= 10 ? InspectSliding : InspectMoving;
    } else {
        [self clearMark];
        if (!sourcePixel(layout,side,p,NO,&_start)) { [self refresh]; return; }
        _gesture = tool == InspectPick ? InspectSampling : InspectMeasuring;
    }
    _active = _gestureSide = side;
    _last = p;
    [self updateGesture:p];
}

- (void)mouseDown:(NSEvent *)event {
    [self beginGesture:[self convertPoint:event.locationInWindow fromView:nil]];
}

- (void)mouseDragged:(NSEvent *)event {
    if (_gesture != InspectIdle) [self updateGesture:[self convertPoint:event.locationInWindow fromView:nil]];
}

- (void)finishGesture:(CGPoint)p {
    if (_gesture == InspectIdle) return;
    if (!isfinite(p.x) || !isfinite(p.y)) { [self clearMark]; [self refresh]; return; }
    [self updateGesture:p];
    if (_gesture == InspectSampling && self.canUseColors && _marked && _color) {
        // A drag contributes only its release pixel, never an intermediate
        // sample, a stale mark after a mode change, or a clamped margin.
        CGPoint pixel;
        if (sourcePixel(self.inspectLayout,_gestureSide,p,NO,&pixel)) {
            [_palette remember:_color format:_format.indexOfSelectedItem];
            _palette.input.stringValue = _color;
        } else {
            [self clearMark];
            [self refresh];
        }
    }
    _gesture = InspectIdle;
}

- (void)mouseUp:(NSEvent *)event {
    [self finishGesture:[self convertPoint:event.locationInWindow fromView:nil]];
}

- (void)cancelOperation:(id)sender { [self.window performClose:sender]; }

- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if (_palette.input.currentEditor) return [super performKeyEquivalent:event];
    if (event.modifierFlags & NSEventModifierFlagCommand) {
        NSString *key = event.charactersIgnoringModifiers.lowercaseString;
        // A view-only window must not pass Copy to another responder while
        // loading, on decode failure or after teardown.
        if (_readOnly && [key isEqualToString:@"c"]) return YES;
        if (!_images.count) return [super performKeyEquivalent:event];
        if ([key isEqualToString:@"c"] && self.canUseColors) {
            NSEventModifierFlags extra = NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift;
            if (!(event.modifierFlags & extra) && !event.isARepeat) [self copy:nil];
            return YES;
        }
        if ([key isEqualToString:@"0"]) { [self fit:nil]; return YES; }
        if ([key isEqualToString:@"1"]) { [self actual:nil]; return YES; }
        if ([key isEqualToString:@"="] || [key isEqualToString:@"+"]) { [self larger:nil]; return YES; }
        if ([key isEqualToString:@"-"]) { [self smaller:nil]; return YES; }
    }
    return [super performKeyEquivalent:event];
}

- (void)keyDown:(NSEvent *)event {
    if (_palette.input.currentEditor) { [super keyDown:event]; return; }
    if (event.keyCode == 53) { [self cancelOperation:self]; return; }
    NSEventModifierFlags flags = event.modifierFlags & (NSEventModifierFlagCommand |
        NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift);
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    if (!_images.count || (flags && !(flags == NSEventModifierFlagShift &&
        ([key isEqual:@"+"] || [key isEqual:@"="])))) { [super keyDown:event]; return; }
    if (self.pair && ([key isEqual:@" "] || [@[@"1",@"2",@"3",@"4"] containsObject:key])) {
        if (!event.isARepeat) {
            _modes.selectedSegment = [key isEqual:@" "] ?
                (self.mode == InspectOnlyA ? InspectOnlyB : InspectOnlyA) : key.integerValue-1;
            [self changeMode:nil];
        }
        return;
    }
    if (self.pair && [key isEqual:@"x"]) { if (!event.isARepeat) [self swap:nil]; return; }
    if ([key isEqual:@"f"]) { [self fit:nil]; return; }
    if ([key isEqual:@"0"]) { [self actual:nil]; return; }
    if ([key isEqual:@"+"] || [key isEqual:@"="]) { [self larger:nil]; return; }
    if ([key isEqual:@"-"]) { [self smaller:nil]; return; }
    if (event.keyCode >= 123 && event.keyCode <= 126) {
        [self panSide:_active dx:event.keyCode == 123 ? 40 : event.keyCode == 124 ? -40 : 0
                          dy:event.keyCode == 125 ? 40 : event.keyCode == 126 ? -40 : 0];
        [self refresh];
        return;
    }
    [super keyDown:event];
}

#ifdef RUSTSHOT_SMOKE
- (BOOL)checkMeasurement:(ToolSize)expected {
    return !self.window.visible && _images.count == 1 && !_readOnly &&
        _tools.selectedSegment == InspectPick && _tools.segmentCount == 3 &&
        _sizes[0].width == expected.width && _sizes[0].height == expected.height &&
        [self.window.title containsString:_adjustmentFormat] &&
        [sampleHex((__bridge CGImageRef)_images[0],CGPointMake(expected.width/4,expected.height*3/4))
            isEqual:@"#00000000"];
}

// Called on the real, hidden comparison window from the adjustment smoke.
- (int)checkAdjustment:(id)source output:(RSStillFormat)output expected:(ToolSize)expected {
    if (!source) return _images ? 51 : 0;
    NSString *format = rsStillName(output);
    if (self.window.visible || self.mode != InspectSideBySide || _images.count != 2 ||
        _images[0] != source || _images[1] == source || _sizes[0].width != 80 || _sizes[0].height != 48 ||
        _sizes[1].width != expected.width || _sizes[1].height != expected.height ||
        ![self.window.title containsString:format] ||
        ![self.window.title containsString:inspectText(@"A 原图",@"A Original")]) return 52;
    if (![sampleHex((__bridge CGImageRef)_images[0],CGPointMake(60,36)) isEqual:@"#00000000"]) return 53;
    if (output != RSStillJPEG && ![sampleHex((__bridge CGImageRef)_images[1],
        CGPointMake(expected.width/4,expected.height*3/4)) isEqual:@"#00000000"]) return 54;
    InspectLayout before = self.inspectLayout;
    [self larger:nil];
    InspectLayout zoomed = self.inspectLayout;
    for (int i=0; i<2; ++i)
        if (fabs(zoomed.maps[i].scale/before.maps[i].scale - 1.25) > 1e-8) return 55;
    _modes.selectedSegment = InspectSplit;
    [self changeMode:nil];
    [self beginGesture:CGPointMake(self.divider,CGRectGetMidY(self.stage))];
    [self updateGesture:CGPointMake(210,CGRectGetMidY(self.stage))];
    if (_gesture != InspectSliding || self.divider != 210) return 56;
    [self swap:nil];
    [self languageChanged:nil];
    if (!_swapped || _images[0] != source || ![self.window.title containsString:format] ||
        ![_actualButton.title containsString:@"1:1"]) return 57;
    return 0;
}

- (BOOL)paletteLayoutFits {
    if (!_palette || _palette.hidden || _format.hidden || _copyButton.hidden ||
        NSIntersectsRect(_palette.frame,self.stage) || NSIntersectsRect(_format.frame,_status.frame) ||
        NSIntersectsRect(_copyButton.frame,_format.frame) || !NSContainsRect(self.bounds,_palette.frame))
        return NO;
    for (NSView *a in _palette.subviews) {
        if (!NSContainsRect(_palette.bounds,a.frame)) return NO;
        for (NSView *b in _palette.subviews)
            if (a != b && NSIntersectsRect(a.frame,b.frame)) return NO;
    }
    return YES;
}

- (int)checkPalette:(RSInspectView *)limited {
    NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
    if (!board) return 70;
    _fixtureBoard = limited->_fixtureBoard = board;
    @try {
        NSInteger version = board.changeCount;
        if (![self paletteLayoutFits] || _palette.chips.count != 8 || _format.numberOfItems != 4 ||
            _palette.allButton.enabled || ![_palette.allButton.title isEqual:inspectText(@"复制全部",@"Copy All")])
            return 71;
        [self setFrameSize:NSMakeSize(1040,610)];
        [self languageChanged:nil];
        if (![self paletteLayoutFits]) return 72;
        [self setFrameSize:NSMakeSize(760,300)];
        InspectMap map = [self mapForSide:0];
        CGPoint red = position(map,CGPointMake(.5,.5)), blue = position(map,CGPointMake(.5,1.5));
        [self beginGesture:red];
        [self updateGesture:blue];
        if (_palette.samples.count || ![_color isEqual:@"#0000FF80"]) return 73;
        [self finishGesture:blue];
        [self finishGesture:blue];
        [self beginGesture:red];
        [self finishGesture:NSZeroPoint];
        if (_palette.samples.count != 1 || ![_palette.samples.firstObject isEqual:@"#0000FF80"]) return 74;
        for (int i=0; i<8; ++i) {
            CGPoint point = (i&1) ? blue : red;
            [self beginGesture:point];
            [self finishGesture:point];
        }
        RSInspectSwatch *latest = _palette.chips.firstObject;
        if (_palette.samples.count != 8 || ![_palette.samples.firstObject isEqual:@"#FF0000"] ||
            ![latest.hex isEqual:@"#0000FF80"] || fabs(latest.ink.alphaComponent-128./255.)>.001 ||
            !_palette.allButton.enabled || ![latest sendAction:latest.action to:latest.target] ||
            ![_palette.input.stringValue isEqual:latest.hex]) return 75;
        NSArray *converted = @[@"#0000FF80",@"rgba(0, 0, 255, 0.502)",
            @"hsla(240, 100%, 50%, 0.502)",@"hsva(240, 100%, 100%, 0.502)"];
        for (NSInteger i=0; i<4; ++i) {
            [_format selectItemAtIndex:i];
            if (![_format sendAction:_format.action to:_format.target] ||
                ![self.activeColor isEqual:converted[i]] || ![latest.toolTip isEqual:converted[i]] ||
                ![_status.stringValue containsString:converted[i]]) return 76;
        }
        if (board.changeCount != version) return 77;
        NSButton *all = _palette.allButton;
        if (![all sendAction:all.action to:all.target]) return 78;
        NSArray *lines = [[board stringForType:NSPasteboardTypeString] componentsSeparatedByString:@"\n"];
        if (lines.count != 8 || ![board.types containsObject:@"org.nspasteboard.AutoGeneratedType"]) return 79;
        for (NSInteger i=0; i<8; ++i)
            if (![lines[i] isEqual:(i&1 ? converted[3] : @"hsv(0, 100%, 100%)")]) return 80;
        NSEvent *cmdC = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
            modifierFlags:NSEventModifierFlagCommand timestamp:1 windowNumber:0 context:nil
            characters:@"c" charactersIgnoringModifiers:@"c" isARepeat:NO keyCode:8];
        void (^type)(NSString *) = ^(NSString *value) {
            self->_palette.input.stringValue = value;
            [self controlTextDidChange:[NSNotification notificationWithName:
                NSControlTextDidChangeNotification object:self->_palette.input]];
        };
        version = board.changeCount;
        type(@"hsla(120, 100%, 50%, 0.5)");
        if (_copyButton.enabled || ![self performKeyEquivalent:cmdC] || board.changeCount != version) return 81;
        NSButton *convert = _palette.convert;
        if (![convert sendAction:convert.action to:convert.target] || !_copyButton.enabled ||
            ![self performKeyEquivalent:cmdC] ||
            ![[board stringForType:NSPasteboardTypeString] isEqual:@"hsva(120, 100%, 100%, 0.502)"]) return 82;
        version = board.changeCount;
        type(@"rgba(20,0,0,NaN)");
        [self convertColor:nil];
        [self copy:nil];
        if (!_invalidColor || _copyButton.enabled || board.changeCount != version) return 83;
        [limited copy:nil];
        [limited copySamples:nil];
        if (![limited performKeyEquivalent:cmdC] || board.changeCount != version) return 84;
        [limited retireInspection];
        if (![limited performKeyEquivalent:cmdC] || board.changeCount != version) return 87;
        NSButton *clear = _palette.clearButton;
        if (![clear sendAction:clear.action to:clear.target] || _palette.samples.count ||
            latest.hex || latest.enabled || all.enabled || _palette.input.stringValue.length) return 85;
        [self beginGesture:red];
        [self finishGesture:red];
        [self retireInspection];
        [self copySamples:nil];
        [self copy:nil];
        if (_palette.samples.count || latest.hex || self.activeColor || board.changeCount != version) return 86;
        puts("Image color samples checked eight swatches, formats, conversion and read-only copying.");
        return 0;
    } @finally {
        _fixtureBoard = limited->_fixtureBoard = nil;
        [board releaseGlobally];
    }
}

// Exercise the real AppKit controls and responder paths without showing a
// window, synthesizing system input or touching the user's pasteboard.
+ (int)checkControls:(NSArray *)images {
    if (images.count != 2) return 1;
    NSRect frame = NSMakeRect(0,0,760,300);
    RSInspectView *view = [[self alloc] initWithFrame:frame];
    [view prepareForPair:YES pick:NO];
    [view showImages:images startPicking:NO];
    if (view.mode != InspectSplit || !view->_swapButton.enabled ||
        ![[view->_modes labelForSegment:InspectSideBySide] isEqual:inspectText(@"并排",@"Side by side")] ||
        NSIntersectsRect(view->_modes.frame,view->_swapButton.frame) ||
        NSIntersectsRect(view->_tools.frame,view.stage) ||
        NSIntersectsRect(view->_swapButton.frame,view->_sizeLabel.frame)) return 2;
    void (^key)(NSString *,unsigned short,BOOL) = ^(NSString *value,unsigned short code,BOOL repeat) {
        [view keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
            modifierFlags:0 timestamp:1 windowNumber:0 context:nil characters:value
            charactersIgnoringModifiers:value isARepeat:repeat keyCode:code]];
    };
    [view beginGesture:CGPointMake(view.divider,100)];
    [view updateGesture:CGPointMake(190,100)];
    if (view->_gesture != InspectSliding || view.divider != 190) return 3;
    key(@"1",18,NO);
    if (view.mode != InspectSideBySide || view->_gesture != InspectIdle) return 4;
    view->_tools.selectedSegment = InspectPick;
    [view changeTool:nil];
    InspectLayout layout = view.inspectLayout;
    CGPoint b = position(layout.maps[1],CGPointMake(1.5,.5));
    [view beginGesture:b];
    if (![view->_color isEqual:@"#FFFF00"] || !view->_copyButton.enabled ||
        ![view->_status.stringValue hasPrefix:@"B "]) return 5;
    [view updateGesture:position(layout.maps[0],CGPointMake(.5,.5))];
    if (view->_color || view->_copyButton.enabled || view->_marked) return 6;
    [view beginGesture:b];
    key(@"x",7,NO);
    key(@"x",7,YES);
    [view finishGesture:b];
    if (!view->_swapped || view->_color || view->_copyButton.enabled || view->_palette.samples.count ||
        ![view->_sizeLabel.stringValue hasPrefix:inspectText(@"左 B",@"Left B")]) return 7;
    layout = view.inspectLayout;
    [view beginGesture:position(layout.maps[0],CGPointMake(.5,.5))];
    if (![view->_color isEqual:@"#FF0000"] || ![view->_status.stringValue hasPrefix:@"A "]) return 8;
    [view finishGesture:position(layout.maps[0],CGPointMake(.5,.5))];
    [view beginGesture:CGPointMake(1,CGRectGetMidY(view.stage))];
    if (view->_color || view->_marked || view->_copyButton.enabled) return 9;
    view->_tools.selectedSegment = InspectMeasure;
    [view changeTool:nil];
    layout = view.inspectLayout;
    if (!view->_palette.hidden || ![view->_palette.samples.firstObject isEqual:@"#FF0000"]) return 26;
    [view beginGesture:position(layout.maps[0],CGPointMake(.5,.5))];
    [view updateGesture:position(layout.maps[0],CGPointMake(1.5,1.5))];
    if (!view->_marked || view->_markedSide || ![view->_status.stringValue containsString:@"1.41 px"]) return 10;
    b = position(layout.maps[1],CGPointMake(1.5,.5));
    [view zoom:2 at:b];
    if (view->_active != 1 || view->_markedSide || view->_viewport.zoom != 2 ||
        distanceBetween(sourcePoint([view mapForSide:1],b),CGPointMake(1.5,.5)) > 1e-8) return 11;
    key(@"0",29,NO);
    if (fabs([view mapForSide:1].scale*view.backing-1) > 1e-8) return 12;
    key(@"f",3,NO);
    if (view->_viewport.zoom != 1 || !CGPointEqualToPoint(view->_viewport.center,CGPointMake(.5,.5))) return 13;
    key(@"2",19,NO);
    key(@"x",7,NO);
    if (view.mode != InspectOnlyA || view->_swapButton.enabled || !view->_swapped || view->_active) return 14;
    key(@" ",49,NO);
    if (view.mode != InspectOnlyB || view->_active != 1) return 15;
    key(@"4",21,NO);
    if (view.mode != InspectSplit || !view->_swapped || view.divider != 190) return 16;
    key(@"1",18,NO);
    view->_tools.selectedSegment = InspectPan;
    [view changeTool:nil];
    [view beginGesture:b];
    [view updateGesture:CGPointMake(b.x+20,b.y+10)];
    InspectViewport saved = view->_viewport;
    if (saved.center.x >= .5 || saved.center.y <= .5) return 17;
    [view setFrameSize:NSMakeSize(991,520)];
    [view languageChanged:nil];
    if (!CGPointEqualToPoint(view->_viewport.center,saved.center) || view.mode != InspectSideBySide ||
        !view->_swapped || NSIntersectsRect(view->_modes.frame,view->_tools.frame)) return 18;
    RSInspectView *single = [[self alloc] initWithFrame:frame];
    [single showImages:@[images.firstObject] startPicking:YES];
    [single beginGesture:position([single mapForSide:0],CGPointMake(.5,1.5))];
    if (single->_modes || single->_swapButton || ![single->_color isEqual:@"#0000FF80"]) return 19;
    RSInspectView *limited = [[self alloc] initWithFrame:frame readOnly:YES];
    [limited showImages:@[images.firstObject] startPicking:YES];
    [limited languageChanged:nil];
    if (!limited.readOnly || limited->_tools || limited->_copyButton || limited->_palette || limited->_format ||
        !limited->_actualButton || !limited->_fitButton) return 22;
    CGPoint origin = position([limited mapForSide:0],CGPointMake(.5,1.5));
    [limited beginGesture:origin];
    [limited updateGesture:CGPointMake(origin.x+10,origin.y)];
    if (limited->_gesture != InspectMoving || limited->_color || limited->_marked) return 23;
    [limited actual:nil];
    if (limited->_scale <= 0) return 24;
    [limited fit:nil];
    if (limited->_center.x != 1 || limited->_scale != 0) return 25;
    return [single checkPalette:limited];
}
#endif
@end

// Do not close or replace a standalone viewer while inspecting an edit.
// A remains the unmodified oriented source even when the sides are swapped.
static NSWindow *adjustmentInspector(id original, id encoded, RSStillFormat format, NSRect visible) {
    if (!NSThread.isMainThread || !encoded ||
        NSWidth(visible) < 760 || NSHeight(visible) < 340) return nil;
    NSWindow *window = nil;
    @try {
        NSRect frame = NSMakeRect(0,0,clamp(NSWidth(visible)*.8,760,1180),
            MIN(NSHeight(visible)-40,clamp(NSHeight(visible)*.8,360,820)));
        window = [[NSWindow alloc] initWithContentRect:frame styleMask:
            NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable |
            NSWindowStyleMaskMiniaturizable backing:NSBackingStoreBuffered defer:NO];
        RSInspectView *view = [[RSInspectView alloc] initWithFrame:frame];
        if (!view || !window) { [window close]; return nil; }
        window.releasedWhenClosed = NO;
        window.restorable = NO;
        window.contentMinSize = NSMakeSize(760,300);
        window.contentView = view;
        view.adjustmentFormat = rsStillName(format);
        [view prepareForPair:original != nil pick:original == nil];
        [view showImages:original ? @[original,encoded] : @[encoded] startPicking:original == nil];
        [window setFrameOrigin:NSMakePoint(floor(NSMidX(visible)-NSWidth(window.frame)/2),
                                           floor(NSMidY(visible)-NSHeight(window.frame)/2))];
        return window;
    } @catch (NSException *exception) {
        [window close];
        return nil;
    }
}

NSWindow *rsAdjustmentComparison(id original, id encoded, RSStillFormat format, NSRect visible) {
    return original ? adjustmentInspector(original,encoded,format,visible) : nil;
}

NSWindow *rsAdjustmentMeasure(id encoded, RSStillFormat format, NSRect visible) {
    return adjustmentInspector(nil,encoded,format,visible);
}

void rsRetireAdjustmentComparison(NSWindow *window) {
    if (![window.contentView isKindOfClass:RSInspectView.class]) return;
    [(RSInspectView *)window.contentView retireAdjustment];
}

@interface RSInspectController : NSWindowController <NSWindowDelegate>
@end

static RSInspectController *inspector; // main queue only
static atomic_bool decoding;
static atomic_bool scanning;

@implementation RSInspectController
- (void)windowWillClose:(NSNotification *)notification {
    if ([self.window.contentView isKindOfClass:RSInspectView.class])
        [(RSInspectView *)self.window.contentView retireInspection];
    if (inspector == self) inspector = nil;
}
@end

bool rustshot_inspect_busy(void) { return atomic_load(&decoding) || atomic_load(&scanning); }

bool rustshot_inspector_idle(void) {
    return NSThread.isMainThread && !rustshot_inspect_busy() &&
        (!inspector || ((RSInspectView *)inspector.window.contentView).readOnly);
}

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

extern bool rustshot_adjust_handoff_codes(const uint8_t *,size_t);

BOOL rsAdjustmentCopyCodes(NSPasteboard *board, NSString *text) {
    NSData *bytes = [text dataUsingEncoding:NSUTF8StringEncoding];
    return rustshot_adjust_handoff_codes(bytes.bytes,bytes.length) && copyColor(board,text);
}

static int inspectCodes(CGImageRef image, NSData *__autoreleasing *out) {
    VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:image options:@{}];
    VNDetectBarcodesRequest *request = [VNDetectBarcodesRequest new];
    if (![handler performRequests:@[request] error:NULL]) return 4;
    NSMutableArray<NSString *> *values = [NSMutableArray array];
    NSUInteger total = 0;
    for (VNBarcodeObservation *observation in request.results) {
        NSString *value = observation.payloadStringValue;
        if (!value.length) continue;
        if (values.count >= 128 || value.length > 65536 || total + value.length > 262144) return 5;
        total += value.length;
        [values addObject:value];
    }
    if (!values.count) return 6;
    NSData *contents = [[values componentsJoinedByString:@"\n\n"] dataUsingEncoding:NSUTF8StringEncoding];
    if (!contents.length || contents.length > 1024 * 1024) return 5;
    *out = contents;
    return 0;
}

int rsAdjustmentReadCodes(id pixels, NSString *__autoreleasing *text) {
    if (NSThread.isMainThread || !pixels || !text) return 1;
    if (atomic_exchange(&scanning,true)) return 2;
    @try {
        NSData *data = nil;
        int status = inspectCodes((__bridge CGImageRef)pixels,&data);
        if (status) return status;
        if (!rustshot_adjust_handoff_codes(data.bytes,data.length)) return 5;
        *text = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
        return *text ? 0 : 5;
    } @catch (NSException *exception) { return 4; }
    @finally { atomic_store(&scanning,false); }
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
            NSData *contents = nil;
            int status = inspectCodes((__bridge CGImageRef)frames.firstObject,&contents);
            if (status) return status;
            sink(context, contents.bytes, contents.length);
            return 0;
        } @catch (NSException *exception) {
            return 4;
        } @finally {
            atomic_store(&scanning, false);
        }
    }
}

static int openInspector(const InspectPart *parts, size_t count, bool pick, bool readOnly) {
    @autoreleasepool {
        if (!NSThread.isMainThread) return 1;
        if (readOnly && (count != 1 || pick)) return 3;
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
            RSInspectView *view = [[RSInspectView alloc] initWithFrame:frame readOnly:readOnly];
            owner = [[RSInspectController alloc] initWithWindow:window];
            if (!owner || !view || !window) { atomic_store(&decoding, false); return 3; }
            window.releasedWhenClosed = NO;
            window.restorable = NO;
            window.contentMinSize = NSMakeSize(760, 300);
            window.contentView = view;
            [view prepareForPair:count == 2 pick:pick];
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

int rustshot_inspect_open(const InspectPart *parts, size_t count, bool readOnly) {
    return openInspector(parts, count, false, readOnly);
}

int rustshot_inspect_pick(const InspectPart *part) {
    return openInspector(part, 1, true, false);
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
        CGRect stage = CGRectMake(0,0,2,2);
        CGSize aSize = CGSizeMake(2,2), bSize = CGSizeMake(2,1);
        uint8_t rgba[16] = {0};
        CGContextRef ctx = bitmap(rgba, 2, 2);
        if (!ctx) return 5;
        paintFrames(ctx,pairLayout(stage,aSize,bSize,InspectSplit,NO,1,1,fittedView()),frames,1);
        CGContextFlush(ctx);
        // Left is A, top right is B. B does not cover the bottom right.
        BOOL split = rgba[0] == 255 && rgba[1] == 0 && rgba[4] == 255 &&
            rgba[5] == 255 && rgba[7] == 255 && rgba[11] == 128 && rgba[15] == 0;
        CGContextClearRect(ctx,stage);
        paintFrames(ctx,pairLayout(stage,aSize,bSize,InspectOnlyA,NO,1,1,fittedView()),frames,1);
        CGContextFlush(ctx);
        BOOL single = rgba[4] == 0 && rgba[5] == 255 && rgba[15] == 255;
        CGContextRelease(ctx);
        if (!split || !single) return 6;
        uint8_t pairPixels[4][8][4] = {0};
        ctx = bitmap(pairPixels,8,4);
        if (!ctx) return 8;
        @try {
            for (int swap=0; swap<=1; ++swap) {
                stage = CGRectMake(0,0,8,4);
                CGContextClearRect(ctx,stage);
                paintFrames(ctx,pairLayout(stage,aSize,bSize,InspectSideBySide,swap,4,1,fittedView()),frames,1);
                CGContextFlush(ctx);
                // In its own pane B is centered with one empty row on each side.
                int x = swap ? 4 : 0, other = 4-x;
                if (pairPixels[0][x][0] != 255 || pairPixels[2][x][3] != 128 ||
                    pairPixels[0][other][3] || pairPixels[3][other][3] ||
                    pairPixels[1][other+3][0] != 255 || pairPixels[1][other+3][1] != 255 ||
                    pairPixels[2][other][3] != 255 || pairPixels[2][other][0]) return 9;
            }
            CGContextClearRect(ctx,stage);
            paintFrames(ctx,pairLayout(stage,aSize,bSize,InspectSplit,YES,4,1,fittedView()),frames,1);
            CGContextFlush(ctx);
            // Left is now B, clipped at the divider. Its second row is blank.
            if (pairPixels[0][2][0] || pairPixels[0][2][3] != 255 ||
                pairPixels[2][2][3] || pairPixels[0][5][1] != 255 ||
                pairPixels[0][5][0] || pairPixels[3][5][0] != 255) return 10;
        } @finally { CGContextRelease(ctx); }
        return [sampleHex(image, CGPointMake(1, 1)) isEqualToString:@"#FFFFFF"] ? 0 : 7;
    }
}

int rustshot_inspect_compare_fixture(void) {
    CGRect stage = CGRectMake(-17,38,864,432);
    CGSize a = CGSizeMake(1600,800), b = CGSizeMake(300,1200);
    InspectViewport view = fittedView();
    InspectLayout layout = pairLayout(stage,a,b,InspectSideBySide,NO,0,2,view);
    InspectMap left = layout.maps[0], right = layout.maps[1];
    if (left.scale != .25 || fabs(right.scale-1./3) > 1e-8 ||
        CGRectIntersectsRect(left.stage,right.stage)) return 1;
    CGPoint pixel, anchor = position(right,CGPointMake(240,450));
    if (sideAt(layout,anchor) != 1 || sourcePixel(layout,0,anchor,NO,&pixel) ||
        !sourcePixel(layout,1,anchor,NO,&pixel) || pixel.x != 240 || pixel.y != 450) return 2;
    CGPoint blank = CGPointMake(CGRectGetMinX(right.stage)+1,CGRectGetMidY(right.stage));
    if (sourcePixel(layout,1,blank,NO,&pixel)) return 3;
    view = zoomPair(view,right,anchor,2);
    layout = pairLayout(stage,a,b,InspectSideBySide,NO,0,2,view);
    if (distanceBetween(sourcePoint(layout.maps[1],anchor),sourcePoint(right,anchor)) > 1e-8 ||
        fabs(layout.maps[0].center.x/1600-layout.maps[1].center.x/300) > 1e-8 ||
        fabs(layout.maps[0].center.y/800-layout.maps[1].center.y/1200) > 1e-8 ||
        layout.maps[0].scale != 2*left.scale || layout.maps[1].scale != 2*right.scale) return 4;
    CGPoint saved = view.center;
    view = panPair(view,layout.maps[0],40,20);
    if (distanceBetween(view.center,CGPointMake(saved.x-.05,saved.y+.05)) > 1e-8) return 5;
    layout = pairLayout(stage,a,b,InspectSideBySide,YES,0,2,view);
    if (!CGRectEqualToRect(layout.maps[1].stage,left.stage) ||
        !CGRectEqualToRect(layout.maps[0].stage,right.stage) ||
        fabs(layout.maps[1].center.x/b.width-view.center.x) > 1e-8 ||
        sideAt(layout,anchor) != 0) return 6;
    CGPoint center = CGPointMake(CGRectGetMidX(left.stage),CGRectGetMidY(left.stage));
    InspectViewport actual = zoomPair(view,layout.maps[1],center,1/(layout.maps[1].scale*2));
    layout = pairLayout(stage,a,b,InspectSideBySide,YES,0,2,actual);
    if (fabs(layout.maps[1].scale*2-1) > 1e-8 || !CGPointEqualToPoint(view.center,actual.center)) return 7;
    if (zoomPair(actual,layout.maps[1],center,NAN).zoom != actual.zoom ||
        zoomPair(actual,layout.maps[1],anchor,2).zoom != actual.zoom ||
        !CGPointEqualToPoint(panPair(actual,layout.maps[1],INFINITY,2).center,actual.center)) return 8;
    view = zoomPair(actual,layout.maps[1],center,1e100);
    layout = pairLayout(stage,a,b,InspectSideBySide,YES,0,2,view);
    CGRect crop = visiblePixels(layout.maps[1],layout.clips[1],b);
    if (view.zoom != 65536 || CGRectIsEmpty(crop) || crop.size.width > 4 || crop.size.height > 4) return 9;
    view = panPair(view,layout.maps[1],1e12,-1e12);
    if (!CGPointEqualToPoint(view.center,CGPointZero)) return 10;
    layout = pairLayout(stage,a,b,InspectSplit,YES,CGRectGetMidX(stage),2,fittedView());
    CGPoint first = position(layout.maps[1],CGPointMake(10.5,10.5));
    CGPoint shortEdge = position(layout.maps[1],CGPointMake(300.5,40.5));
    if (sideAt(layout,first) != 1 || !sourcePixel(layout,1,first,NO,&pixel) ||
        pixel.x != 10 || pixel.y != 10 || sourcePixel(layout,1,shortEdge,NO,&pixel) ||
        sourcePixel(layout,0,shortEdge,NO,&pixel)) return 11;
    layout = pairLayout(stage,a,b,InspectOnlyB,YES,0,2,fittedView());
    if (!CGRectIsEmpty(layout.clips[0]) || !CGRectEqualToRect(layout.clips[1],stage) ||
        sideAt(layout,center) != 1) return 12;
    // An odd physical width at 2x leaves a one-pixel gutter. It cannot
    // select a source or make either pane wider than its peer.
    stage.size.width += .5;
    layout = pairLayout(stage,a,b,InspectSideBySide,YES,0,2,fittedView());
    if (sideAt(layout,CGPointMake(CGRectGetMidX(stage),100)) >= 0 ||
        layout.clips[0].size.width != layout.clips[1].size.width ||
        CGRectGetMinX(layout.clips[0])-CGRectGetMaxX(layout.clips[1]) != .5) return 13;
    return 0;
}

#ifdef RUSTSHOT_SMOKE
BOOL rsCheckAdjustmentMeasure(NSWindow *window, ToolSize expected) {
    if (![window.contentView isKindOfClass:RSInspectView.class]) return NO;
    return [(RSInspectView *)window.contentView checkMeasurement:expected];
}

int rsCheckAdjustmentComparison(NSWindow *window, id source, RSStillFormat format, ToolSize expected) {
    RSInspectView *view = (RSInspectView *)window.contentView;
    if (![view isKindOfClass:RSInspectView.class]) return source ? 50 : 0;
    return [view checkAdjustment:source output:format expected:expected];
}

int rustshot_inspect_controls_smoke(void) {
    @autoreleasepool {
        if (!NSThread.isMainThread || !NSApp) return 20;
        const uint8_t a[] = {255,0,0,255, 0,255,0,255, 0,0,255,128, 255,255,255,255};
        const uint8_t b[] = {0,0,0,255, 255,255,0,255};
        NSData *first = syntheticPng(a,2,2), *second = syntheticPng(b,2,1);
        if (!first || !second) return 21;
        int status = [RSInspectView checkControls:decodeFrames(@[first,second])];
        return status ?: rsAdjustmentComparisonSmoke();
    }
}
#endif

#ifdef RUSTSHOT_SMOKE
#import "../../../scripts/macos_demo/compare.h"
#endif
