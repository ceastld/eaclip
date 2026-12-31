// Included by macos_scroll.m after the CoreGraphics owner bridge. This editor
// opens only after the capture stream and stitcher have both been released.
#import "macos_language.h"

static NSString *rssText(NSString *zh, NSString *en) { return rsUIIsChinese() ? zh : en; }

// Keep in sync with macos_scroll_trim.rs. All source edges are half-open pixels
// starting at the upper left, irrespective of NSWindow and display origins.
typedef struct { uint32_t start, end, destination; } RSSTrimSpan;
typedef struct {
    uint32_t width, height, outWidth, outHeight, crossStart, crossEnd;
    uint32_t horizontal, canUndo, canRedo, cutCount, keptCount;
    RSSTrimSpan cuts[128], kept[129];
} RSSTrimState;
enum { RSSTrimRead, RSSTrimDelete, RSSTrimCrop, RSSTrimRestore, RSSTrimClear, RSSTrimUndo, RSSTrimRedo };
enum { RSSCutMode, RSSCropMode, RSSPreviewMode };

extern void *rustshot_scroll_trim_create(const void *, void *, RSSSink);
extern bool rustshot_scroll_trim_edit(void *, uint32_t, uint32_t, uint32_t, uint32_t, uint32_t, RSSTrimState *);
extern bool rustshot_scroll_trim_render(const void *, void *, RSSSink);
extern void rustshot_scroll_trim_destroy(void *);

static id rssTrimRender(void *document) {
    CGImageRef image = NULL;
    rustshot_scroll_trim_render(document, &image, rssPixels);
    return CFBridgingRelease(image);
}

// Only draw the visible part of each kept strip. The preview and compose()
// both consume the very same source intervals and destination offsets.
static void rssTrimDraw(CGContextRef ctx, CGImageRef image, CGRect src, CGRect dst, CGRect dirty) {
    CGRect visible = CGRectIntersection(dst, dirty);
    if (CGRectIsEmpty(visible)) return;
    CGFloat sx = dst.size.width / src.size.width, sy = dst.size.height / src.size.height;
    CGRect part = CGRectIntersection(src, CGRectIntegral(CGRectMake(
        src.origin.x + (visible.origin.x - dst.origin.x) / sx,
        src.origin.y + (visible.origin.y - dst.origin.y) / sy,
        visible.size.width / sx, visible.size.height / sy)));
    if (CGRectIsEmpty(part)) return;
    CGImageRef strip = CGImageCreateWithImageInRect(image, part);
    if (!strip) return;
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, dst.origin.x + (part.origin.x - src.origin.x) * sx,
                          dst.origin.y + (CGRectGetMaxY(part) - src.origin.y) * sy);
    CGContextScaleCTM(ctx, sx, -sy);
    CGContextDrawImage(ctx, (CGRect){CGPointZero, part.size}, strip);
    CGContextRestoreGState(ctx);
    CGImageRelease(strip);
}

@interface RSSTrimView : NSView <NSWindowDelegate> {
    RSSTrimState _state;
    void *_document;
    NSRect _picture, _draft;
    NSPoint _start;
    CGFloat _scale;
    BOOL _dragging, _working, _cancelled, _closed;
}
@property(nonatomic, strong) id source;
@property(nonatomic, strong) NSWindow *panel;
@property(nonatomic, weak) NSScrollView *scroll;
@property(nonatomic, strong) NSSegmentedControl *mode, *zoom;
@property(nonatomic, strong) NSPopUpButton *segments;
@property(nonatomic, strong) NSButton *undoButton, *redoButton, *restoreButton, *resetButton, *originalButton, *done;
@property(nonatomic, strong) NSTextField *sizeLabel, *hint;
@property(nonatomic, copy) void (^completion)(id);
- (instancetype)initWithSource:(id)source document:(void *)document;
- (void)present;
- (NSView *)controls:(NSSize)size;
- (void)updateControls;
- (void)cancelOperation:(id)sender;
@end

@implementation RSSTrimView
- (instancetype)initWithSource:(id)source document:(void *)document {
    self = [super initWithFrame:NSZeroRect];
    if (!self) { rustshot_scroll_trim_destroy(document); return nil; }
    _document = document;
    if (!source || !rustshot_scroll_trim_edit(document,RSSTrimRead,0,0,0,0,&_state)) return nil;
    self.source = source;
    return self;
}
- (void)dealloc { rustshot_scroll_trim_destroy(_document); }
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (void)resetCursorRects {
    if (self.mode.selectedSegment != RSSPreviewMode && !_working)
        [self addCursorRect:NSIntersectionRect(self.visibleRect,_picture) cursor:NSCursor.crosshairCursor];
}
- (NSButton *)button:(NSString *)title frame:(NSRect)rect in:(NSView *)view action:(SEL)action {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = rect;
    [view addSubview:button];
    return button;
}
- (NSView *)controls:(NSSize)size {
    CGFloat w = size.width, h = size.height;
    NSView *view = [[NSView alloc] initWithFrame:(NSRect){NSZeroPoint,size}];
    self.mode = [NSSegmentedControl segmentedControlWithLabels:@[
        rssText(@"删段",@"Cut"),rssText(@"裁边",@"Crop"),rssText(@"预览",@"Preview")]
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(changeMode:)];
    self.mode.selectedSegment = RSSCutMode;
    self.mode.frame = NSMakeRect(12,h-40,210,30);
    [view addSubview:self.mode];
    self.zoom = [NSSegmentedControl segmentedControlWithLabels:@[
        _state.horizontal ? rssText(@"适高",@"Fit height") : rssText(@"适宽",@"Fit width"),
        rssText(@"全图",@"Fit all"),@"100%"]
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(changeMode:)];
    self.zoom.selectedSegment = 0;
    self.zoom.frame = NSMakeRect(w-244,h-40,232,30);
    [view addSubview:self.zoom];
    self.sizeLabel = [NSTextField labelWithString:@""];
    self.sizeLabel.frame = NSMakeRect(225,h-37,w-472,22);
    self.sizeLabel.alignment = NSTextAlignmentCenter;
    self.sizeLabel.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightMedium];
    [view addSubview:self.sizeLabel];
    self.hint = [NSTextField labelWithString:@""];
    self.hint.frame = NSMakeRect(14,h-65,w-28,20);
    self.hint.font = [NSFont systemFontOfSize:12];
    [view addSubview:self.hint];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(12,89,w-24,h-158)];
    scroll.hasVerticalScroller = scroll.hasHorizontalScroller = YES;
    scroll.backgroundColor = NSColor.underPageBackgroundColor;
    scroll.borderType = NSBezelBorder;
    scroll.documentView = self;
    self.scroll = scroll;
    [view addSubview:scroll];

    self.undoButton = [self button:rssText(@"撤销",@"Undo") frame:NSMakeRect(10,48,79,30)
        in:view action:@selector(edit:)];
    self.undoButton.tag = RSSTrimUndo;
    self.redoButton = [self button:rssText(@"重做",@"Redo") frame:NSMakeRect(88,48,79,30)
        in:view action:@selector(edit:)];
    self.redoButton.tag = RSSTrimRedo;
    self.resetButton = [self button:rssText(@"全部重置",@"Reset all") frame:NSMakeRect(169,48,98,30)
        in:view action:@selector(edit:)];
    self.resetButton.tag = RSSTrimClear;
    self.segments = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(w-322,48,210,30) pullsDown:NO];
    self.segments.target = self;
    self.segments.action = @selector(revealCut:);
    [view addSubview:self.segments];
    self.restoreButton = [self button:rssText(@"恢复该段",@"Restore") frame:NSMakeRect(w-110,48,100,30)
        in:view action:@selector(edit:)];
    self.restoreButton.tag = RSSTrimRestore;
    NSButton *cancel = [self button:rssText(@"取消长图",@"Cancel capture") frame:NSMakeRect(10,9,152,32)
        in:view action:@selector(cancelOperation:)];
    cancel.keyEquivalent = @"\e";
    self.originalButton = [self button:rssText(@"使用原长图",@"Use original") frame:NSMakeRect(w-330,9,140,32)
        in:view action:@selector(useOriginal:)];
    self.done = [self button:rssText(@"完成并标注",@"Apply & Annotate") frame:NSMakeRect(w-188,9,178,32)
        in:view action:@selector(apply:)];
    self.done.keyEquivalent = @"\r";
    [self updateControls];
    return view;
}
- (void)present {
    NSRect visible = (NSScreen.mainScreen ?: NSScreen.screens.firstObject).visibleFrame;
    NSSize size = NSMakeSize(MAX(620, MIN(900, NSWidth(visible)-48)), MAX(310, MIN(680, NSHeight(visible)-96)));
    self.panel = [[NSWindow alloc] initWithContentRect:(NSRect){NSZeroPoint,size}
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable backing:NSBackingStoreBuffered defer:NO];
    self.panel.releasedWhenClosed = NO;
    self.panel.title = rssText(@"裁剪长截图",@"Trim Scrolling Capture");
    self.panel.delegate = self;
    self.panel.contentView = [self controls:size];
    [self.panel center];
    [NSApp activateIgnoringOtherApps:YES];
    [self.panel makeKeyAndOrderFront:nil];
    [self.panel makeFirstResponder:self];
}
- (NSRect)destination:(NSRect)r {
    return NSMakeRect(NSMinX(_picture) + NSMinX(r)*_scale, NSMinY(_picture) + NSMinY(r)*_scale,
                      NSWidth(r)*_scale, NSHeight(r)*_scale);
}
- (NSRect)band:(RSSTrimSpan)span {
    return _state.horizontal ? NSMakeRect(span.start,0,span.end-span.start,_state.height)
                             : NSMakeRect(0,span.start,_state.width,span.end-span.start);
}
- (void)updateControls {
    BOOL preview = self.mode.selectedSegment == RSSPreviewMode;
    BOOL active = !_working && !_closed;
    self.undoButton.enabled = active && _state.canUndo;
    self.redoButton.enabled = active && _state.canRedo;
    self.segments.enabled = self.restoreButton.enabled = active && _state.cutCount;
    self.mode.enabled = self.zoom.enabled = self.done.enabled = self.originalButton.enabled = active;
    self.resetButton.enabled = active && (_state.outWidth != _state.width || _state.outHeight != _state.height);
    self.sizeLabel.stringValue = [NSString stringWithFormat:@"%u × %u px",_state.outWidth,_state.outHeight];
    self.sizeLabel.toolTip = [NSString stringWithFormat:@"%u × %u px → %@",_state.width,_state.height,
        self.sizeLabel.stringValue];
    NSInteger oldIndex = self.segments.indexOfSelectedItem;
    [self.segments removeAllItems];
    for (uint32_t i=0; i<_state.cutCount; i++) {
        RSSTrimSpan s = _state.cuts[i];
        [self.segments addItemWithTitle:[NSString stringWithFormat:@"#%u   %u–%u px",i+1,s.start+1,s.end]];
    }
    if (!_state.cutCount) [self.segments addItemWithTitle:rssText(@"尚未删段",@"No cuts")];
    else [self.segments selectItemAtIndex:MAX(0, MIN(oldIndex, (NSInteger)_state.cutCount-1))];
    self.hint.stringValue = _working ? rssText(@"正在合成长图…",@"Composing image…") :
        preview ? rssText(@"预览最终成品。切回删段或裁边可继续修改。",@"Preview of the result. Choose Cut or Crop to keep editing.") :
        self.mode.selectedSegment == RSSCropMode ?
            rssText(@"拖框保留框内区域，原有删段不变。撤销或重置可恢复边缘。",
                    @"Drag to keep an area. Existing cuts stay removed. Undo or reset to restore edges.") :
            (_state.horizontal ? rssText(@"左右拖选要删除的列。红色区段可从下方列表中恢复。",
                                          @"Drag horizontally to cut columns. Restore red sections from the list below.")
                               : rssText(@"上下拖选要删除的行。红色区段可从下方列表中恢复。",
                                          @"Drag vertically to cut rows. Restore red sections from the list below."));
    NSSize viewport = self.scroll.contentSize;
    CGFloat w = preview ? _state.outWidth : _state.width, h = preview ? _state.outHeight : _state.height;
    CGFloat sx = MAX(1,viewport.width-2)/w, sy = MAX(1,viewport.height-2)/h;
    _scale = self.zoom.selectedSegment == 2 ? 1 :
        MIN(2.,self.zoom.selectedSegment == 1 ? MIN(sx,sy) : (_state.horizontal ? sy : sx));
    NSSize frame = NSMakeSize(MAX(viewport.width, ceil(w*_scale)), MAX(viewport.height,ceil(h*_scale)));
    _picture = NSMakeRect((frame.width-w*_scale)/2,(frame.height-h*_scale)/2,w*_scale,h*_scale);
    [self setFrameSize:frame];
    self.needsDisplay = YES;
    [self.window invalidateCursorRectsForView:self];
}
- (void)changeMode:(id)sender {
    if (_working || _closed) return;
    _dragging = NO;
    [self updateControls];
    [self scrollPoint:NSZeroPoint];
    [self.window makeFirstResponder:self];
}
- (void)revealCut:(id)sender {
    NSInteger i = self.segments.indexOfSelectedItem;
    if (_working || _closed || i < 0 || i >= _state.cutCount) return;
    self.mode.selectedSegment = RSSCutMode;
    [self updateControls];
    [self scrollRectToVisible:[self destination:[self band:_state.cuts[i]]]];
    [self.window makeFirstResponder:self];
}
- (void)drawImage:(CGContextRef)ctx dirty:(NSRect)dirty {
    CGImageRef image = (__bridge CGImageRef)self.source;
    if (!image || !_scale) return;
    if (self.mode.selectedSegment != RSSPreviewMode) {
        rssTrimDraw(ctx,image,CGRectMake(0,0,_state.width,_state.height),_picture,dirty);
        return;
    }
    CGFloat cross = _state.crossEnd-_state.crossStart;
    for (uint32_t i=0; i<_state.keptCount; i++) {
        RSSTrimSpan span = _state.kept[i];
        CGFloat length = span.end-span.start;
        NSRect src = _state.horizontal ? NSMakeRect(span.start,_state.crossStart,length,cross)
                                       : NSMakeRect(_state.crossStart,span.start,cross,length);
        NSRect dst = _state.horizontal ? NSMakeRect(span.destination,0,length,cross)
                                       : NSMakeRect(0,span.destination,cross,length);
        rssTrimDraw(ctx,image,src,[self destination:dst],dirty);
    }
}
- (void)drawRect:(NSRect)dirty {
    [NSColor.underPageBackgroundColor setFill];
    NSRectFill(dirty);
    [self drawImage:NSGraphicsContext.currentContext.CGContext dirty:dirty];
    if (self.mode.selectedSegment == RSSPreviewMode) return;
    CGFloat total = _state.horizontal ? _state.height : _state.width;
    [[NSColor.blackColor colorWithAlphaComponent:0.60] setFill];
    for (int i=0;i<2;i++) {
        CGFloat start = i ? _state.crossEnd : 0;
        CGFloat length = i ? total-_state.crossEnd : _state.crossStart;
        if (length > 0) NSRectFillUsingOperation([self destination:_state.horizontal
            ? NSMakeRect(0,start,_state.width,length) : NSMakeRect(start,0,length,_state.height)],
            NSCompositingOperationSourceOver);
    }
    for (uint32_t i=0; i<_state.cutCount; i++) {
        NSRect band = [self destination:[self band:_state.cuts[i]]];
        [[NSColor.systemRedColor colorWithAlphaComponent:0.46] setFill];
        NSRectFillUsingOperation(band,NSCompositingOperationSourceOver);
        [NSColor.systemRedColor setStroke];
        [NSBezierPath strokeRect:band];
    }
    if (_dragging && !NSIsEmptyRect(_draft)) {
        NSColor *color = self.mode.selectedSegment == RSSCropMode ? NSColor.systemTealColor : NSColor.systemRedColor;
        NSRect rect = [self destination:_draft];
        [[color colorWithAlphaComponent:0.32] setFill];
        NSRectFillUsingOperation(rect,NSCompositingOperationSourceOver);
        [color setStroke];
        NSBezierPath *border = [NSBezierPath bezierPathWithRect:rect];
        border.lineWidth = 2;
        [border stroke];
    }
}
- (NSPoint)pixel:(NSPoint)point {
    return NSMakePoint(round(MAX(0,MIN(_state.width,(point.x-NSMinX(_picture))/_scale))),
                       round(MAX(0,MIN(_state.height,(point.y-NSMinY(_picture))/_scale))));
}
- (void)beginAt:(NSPoint)point {
    if (_working || _closed || self.mode.selectedSegment == RSSPreviewMode ||
        !NSPointInRect(point,_picture)) return;
    _dragging = YES;
    _start = [self pixel:point];
    _draft = NSZeroRect;
}
- (void)dragTo:(NSPoint)point {
    if (!_dragging) return;
    NSPoint end = [self pixel:point];
    _draft = NSMakeRect(MIN(_start.x,end.x),MIN(_start.y,end.y),
                        fabs(end.x-_start.x),fabs(end.y-_start.y));
    if (self.mode.selectedSegment == RSSCutMode) {
        if (_state.horizontal) { _draft.origin.y = 0; _draft.size.height = _state.height; }
        else { _draft.origin.x = 0; _draft.size.width = _state.width; }
    }
    self.sizeLabel.stringValue = [NSString stringWithFormat:@"%.0f × %.0f px",NSWidth(_draft),NSHeight(_draft)];
    self.needsDisplay = YES;
}
- (void)commitAt:(NSPoint)point {
    if (!_dragging || _working || _closed) return;
    [self dragTo:point];
    _dragging = NO;
    BOOL changed = NO;
    if (!NSIsEmptyRect(_draft)) {
        if (self.mode.selectedSegment == RSSCutMode) {
            uint32_t start = _state.horizontal ? NSMinX(_draft) : NSMinY(_draft);
            uint32_t end = _state.horizontal ? NSMaxX(_draft) : NSMaxY(_draft);
            changed = rustshot_scroll_trim_edit(_document,RSSTrimDelete,start,end,0,0,&_state);
        } else if (self.mode.selectedSegment == RSSCropMode) {
            changed = rustshot_scroll_trim_edit(_document,RSSTrimCrop,NSMinX(_draft),NSMinY(_draft),
                                               NSMaxX(_draft),NSMaxY(_draft),&_state);
        }
    }
    [self updateControls];
    if (changed && self.mode.selectedSegment == RSSCutMode) {
        uint32_t start = _state.horizontal ? NSMinX(_draft) : NSMinY(_draft);
        for (uint32_t i = 0; i < _state.cutCount; i++)
            if (_state.cuts[i].start <= start && start < _state.cuts[i].end)
                [self.segments selectItemAtIndex:i];
    }
    if (!changed) self.hint.stringValue = rssText(@"未修改。请保留至少 1 像素，最多可有 128 个删段。",
        @"Unchanged. Keep at least one pixel and at most 128 cut sections.");
}
- (void)mouseDown:(NSEvent *)event {
    [self.window makeFirstResponder:self];
    [self beginAt:[self convertPoint:event.locationInWindow fromView:nil]];
}
- (void)mouseDragged:(NSEvent *)event {
    if (!_dragging) return;
    [self autoscroll:event];
    [self dragTo:[self convertPoint:event.locationInWindow fromView:nil]];
}
- (void)mouseUp:(NSEvent *)event {
    [self commitAt:[self convertPoint:event.locationInWindow fromView:nil]];
}
- (void)edit:(NSButton *)sender {
    if (_working || _closed || _dragging || !sender.enabled) return;
    NSInteger i = self.segments.indexOfSelectedItem;
    if (sender.tag == RSSTrimRestore && (i < 0 || i >= _state.cutCount)) return;
    if (rustshot_scroll_trim_edit(_document,(uint32_t)sender.tag,(uint32_t)i,0,0,0,&_state)) {
        [self updateControls];
        [self.window makeFirstResponder:self];
    }
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    NSEventModifierFlags flags = event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagShift |
        NSEventModifierFlagOption | NSEventModifierFlagControl);
    if ((flags == NSEventModifierFlagCommand || flags == (NSEventModifierFlagCommand | NSEventModifierFlagShift)) &&
        [event.charactersIgnoringModifiers.lowercaseString isEqualToString:@"z"]) {
        [self edit:(flags & NSEventModifierFlagShift) ? self.redoButton : self.undoButton];
        return YES;
    }
    return [super performKeyEquivalent:event];
}
- (void)completeWith:(id)image {
    if (_closed) return;
    _closed = YES;
    self.panel.delegate = nil;
    [self.panel close];
    self.panel = nil;
    self.source = nil;
    rustshot_scroll_trim_destroy(_document);
    _document = NULL;
    void (^callback)(id) = self.completion;
    self.completion = nil;
    if (callback) callback(image);
}
- (void)cancelOperation:(id)sender {
    if (_dragging) { _dragging = NO; [self updateControls]; return; }
    if (_working) {
        _cancelled = YES;
        self.hint.stringValue = rssText(@"正在取消…",@"Cancelling…");
        return;
    }
    [self completeWith:nil];
}
- (BOOL)windowShouldClose:(NSWindow *)sender {
    [self cancelOperation:nil];
    return NO;
}
- (void)useOriginal:(id)sender {
    if (_working || _closed || _dragging) return;
    id original = self.source;
    [self completeWith:original];
}
- (void)finishRender:(id)image {
    _working = NO;
    if (_cancelled || image) { [self completeWith:_cancelled ? nil : image]; return; }
    [self updateControls];
    self.hint.stringValue = rssText(@"合成失败，请缩小保留范围或使用原长图。",
        @"Could not compose. Crop a smaller area or use the original.");
}
- (void)apply:(id)sender {
    if (_working || _closed || _dragging) return;
    if (!self.resetButton.enabled) { [self useOriginal:nil]; return; }
    _working = YES;
    [self updateControls];
    void *document = _document;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            id image = rssTrimRender(document);
            dispatch_async(dispatch_get_main_queue(), ^{
                [self finishRender:image];
            });
        }
    });
}

#ifdef RUSTSHOT_SMOKE
- (NSPoint)testPoint:(CGFloat)x y:(CGFloat)y {
    return NSMakePoint(NSMinX(_picture)+x*_scale, NSMinY(_picture)+y*_scale);
}
- (BOOL)checkPreview:(CGImageRef)result horizontal:(BOOL)horizontal {
    uint32_t w = horizontal ? 106 : 121, h = horizontal ? 150 : 135;
    if (!result || CGImageGetWidth(result) != w || CGImageGetHeight(result) != h ||
        _state.outWidth != w || _state.outHeight != h || _state.keptCount != 2) return NO;
    self.mode.selectedSegment = RSSPreviewMode;
    self.zoom.selectedSegment = 2;
    [self changeMode:nil];
    [self beginAt:[self testPoint:10 y:15]];
    if (_dragging) return NO;
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL,w,h,8,w*4,space,
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
    CGColorSpaceRelease(space);
    if (!ctx) return NO;
    CFDataRef bytes = CGDataProviderCopyData(CGImageGetDataProvider(result));
    BOOL ok = NO;
    @try {
        if (!bytes || CFDataGetLength(bytes) != w*h*4) return NO;
        CGContextTranslateCTM(ctx,-NSMinX(_picture),h+NSMinY(_picture));
        CGContextScaleCTM(ctx,1,-1);
        CGContextSetInterpolationQuality(ctx,kCGInterpolationNone);
        [self drawImage:ctx dirty:_picture];
        const uint8_t *pixels = CFDataGetBytePtr(bytes);
        const uint8_t *preview = CGBitmapContextGetData(ctx);
        if (!preview || memcmp(preview,pixels,w*h*4)) {
            fprintf(stderr,"Scroll trim preview disagreed with BGRA output (%u x %u).\n",w,h);
            return NO;
        }
        for (uint32_t y=0; y<h; y++) for (uint32_t x=0; x<w; x++) {
            uint32_t sx = x+3, sy = y+4;
            if (horizontal && sx >= 25) sx += 15;
            if (!horizontal && sy >= 25) sy += 15;
            const uint8_t *p = pixels+(y*w+x)*4;
            if (p[0]!=37 || p[1]!=sy || p[2]!=sx || p[3]!=255) return NO;
        }
        ok = YES;
    } @finally {
        if (bytes) CFRelease(bytes);
        CGContextRelease(ctx);
    }
    return ok;
}
- (BOOL)checkEdits:(BOOL)horizontal {
    __attribute__((objc_precise_lifetime)) NSView *root = [self controls:NSMakeSize(720,500)];
    if (!root || !_scale || _state.horizontal != horizontal || self.undoButton.enabled) return NO;
    NSPoint a = [self testPoint:40 y:40], b = [self testPoint:25 y:25];
    [self beginAt:a]; [self commitAt:a]; // Empty interval.
    [self beginAt:a]; [self dragTo:b]; [self cancelOperation:nil]; [self commitAt:b];
    if (_closed || _state.cutCount || _state.canUndo) return NO;
    [self beginAt:a]; [self commitAt:b]; // Reverse drag.
    if (_state.cutCount != 1 || _state.cuts[0].start != 25 || _state.cuts[0].end != 40 ||
        !self.restoreButton.enabled) return NO;
    [self edit:self.restoreButton];
    if (_state.cutCount || _state.outWidth != 129 || _state.outHeight != 160) return NO;
    [self edit:self.undoButton];
    if (_state.cutCount != 1 || !self.redoButton.enabled) return NO;
    [self edit:self.redoButton];
    if (_state.cutCount) return NO;
    [self edit:self.undoButton];
    self.mode.selectedSegment = RSSCropMode;
    [self changeMode:nil];
    [self beginAt:[self testPoint:124 y:154]];
    [self commitAt:[self testPoint:3 y:4]];
    if (_state.cutCount != 3 || self.redoButton.enabled) return NO;
    id result = rssTrimRender(_document);
    if (![self checkPreview:(__bridge CGImageRef)result horizontal:horizontal]) return NO;
    __block NSInteger calls = 0;
    __block id output = nil;
    self.completion = ^(id image){ calls++; output = image; };
    if (horizontal) {
        // A late success after cancellation must not replace the original selection.
        _working = YES;
        [self cancelOperation:nil];
        if (calls || !_cancelled) return NO;
        [self finishRender:result];
        if (output) return NO;
    } else {
        [self useOriginal:nil];
        CGImageRef original = (__bridge CGImageRef)output;
        if (!original || CGImageGetWidth(original)!=129 || CGImageGetHeight(original)!=160) return NO;
    }
    [self cancelOperation:nil];
    return calls == 1 && _closed && !_document;
}
#endif
@end

#ifdef RUSTSHOT_SMOKE
static BOOL rssTrimCheck(CVPixelBufferRef buffer, BOOL horizontal) {
    void *engine = rustshot_scroll_create(129,160,horizontal,false);
    RSSProgress p = {0};
    CGImageRef image = NULL;
    void *document = NULL;
    if (rssRead(engine,buffer,&p) == 0)
        document = rustshot_scroll_trim_create(engine,&image,rssPixels);
    rustshot_scroll_destroy(engine);
    RSSTrimView *view = [[RSSTrimView alloc] initWithSource:CFBridgingRelease(image) document:document];
    BOOL ok = [view checkEdits:horizontal];
    if (!ok) fprintf(stderr,"Scroll trim offscreen check failed on the %s axis.\n",
                     horizontal ? "horizontal" : "vertical");
    return ok;
}
#endif
