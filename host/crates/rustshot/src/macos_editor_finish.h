#pragma once
// Private to macos_editor.m. The editor keeps an undecorated document.
// The shared Rust compositor receives only an already protected, cropped image.
#include <string.h>

typedef struct {
    uint32_t radius, thickness, inside, blur, opacity, border, shadow;
} RSFStyle;
typedef struct {
    uint32_t width, height;
    uint8_t *bytes;
    size_t length;
} RSFOutput;
extern RSFStyle rustshot_finish_preset(uint32_t index);
extern bool rustshot_finish_render(RSFStyle, uint32_t, uint32_t, const void *,
                                   bool (*)(const void *, uint8_t *, size_t), RSFOutput *);

static BOOL rsfEnabled(RSFStyle s) { return s.radius || s.thickness || (s.blur && s.opacity); }
static BOOL rsfEqual(RSFStyle a, RSFStyle b) {
    return (!rsfEnabled(a) && !rsfEnabled(b)) || !memcmp(&a,&b,sizeof a);
}

static bool rsfDraw(const void *source, uint8_t *bytes, size_t length) {
    CGImageRef image = (CGImageRef)source;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    if (!bytes || w*h*4 != length) return false;
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!rgb) return false;
    CGContextRef c = CGBitmapContextCreate(bytes,w,h,8,w*4,rgb,
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
    CGColorSpaceRelease(rgb);
    if (!c) return false;
    CGContextSetBlendMode(c,kCGBlendModeCopy);
    CGContextSetInterpolationQuality(c,kCGInterpolationNone);
    CGContextDrawImage(c,CGRectMake(0,0,w,h),image);
    CGContextRelease(c);
    return true;
}

static id rsfCompose(id pixels, RSFStyle style) {
    if (!pixels || !rsfEnabled(style)) return pixels;
    CGImageRef source = (__bridge CGImageRef)pixels;
    size_t w = CGImageGetWidth(source), h = CGImageGetHeight(source);
    RSFOutput output = {0};
    if (w > 32768 || h > 32768 ||
        !rustshot_finish_render(style,(uint32_t)w,(uint32_t)h,source,rsfDraw,&output)) return nil;
    CGDataProviderRef data = CGDataProviderCreateWithData(NULL,output.bytes,output.length,rustshot_shape_release);
    if (!data) { rustshot_shape_release(NULL,output.bytes,output.length); return nil; }
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGImageRef image = rgb ? CGImageCreate(output.width,output.height,8,32,(size_t)output.width*4,rgb,
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst,data,NULL,false,kCGRenderingIntentDefault) : NULL;
    if (rgb) CGColorSpaceRelease(rgb);
    CGDataProviderRelease(data);
    return CFBridgingRelease(image);
}

// Show the whole export or inspect the actual upper-left corner, where
// downscaling a large screenshot could otherwise hide a one-pixel border.
@interface RSFPreview : NSView
@property(nonatomic,strong) NSImage *image;
@property(nonatomic) BOOL detail;
@end
@implementation RSFPreview
- (void)drawRect:(NSRect)dirty {
    NSRect bounds = self.bounds;
    NSRectClip(bounds);
    [[NSColor colorWithWhite:.74 alpha:1] setFill];
    NSRectFill(bounds);
    [[NSColor colorWithWhite:.88 alpha:1] setFill];
    for (int y=0; y<NSHeight(bounds); y+=10)
        for (int x=(y/10%2)*10; x<NSWidth(bounds); x+=20)
            NSRectFill(NSMakeRect(x,y,10,10));
    if (!_image) return;
    NSSize size = _image.size;
    CGFloat scale = _detail ? 1 : MIN(NSWidth(bounds)/size.width,NSHeight(bounds)/size.height);
    CGFloat w = size.width*scale, h = size.height*scale;
    NSRect frame = NSMakeRect(MAX(0,floor((NSWidth(bounds)-w)/2)),
        h > NSHeight(bounds) ? NSHeight(bounds)-h : floor((NSHeight(bounds)-h)/2), w, h);
    [NSGraphicsContext saveGraphicsState];
    NSRectClip(bounds);
    [NSGraphicsContext currentContext].imageInterpolation = _detail ? NSImageInterpolationNone : NSImageInterpolationHigh;
    [_image drawInRect:frame fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1];
    [NSGraphicsContext restoreGraphicsState];
}
@end

static const uint32_t rsfPalette[] = {
    0xffffffff,0xff9aa5b1,0xff000000,0xff2777ee,0xffd54439,0xff268258
};

// The queue holds a weak request. Closing a sheet releases a large pending
// source immediately, even if an older composition is still finishing.
@interface RSFRequest : NSObject
@property(nonatomic,strong) id base;
@property(nonatomic,copy) id (^draw)(void);
@property(atomic) BOOL cancelled;
@end
@implementation RSFRequest
@end

@interface RSFFinishPanel : NSWindowController
@property(nonatomic,strong) RSFPreview *preview;
@property(nonatomic,strong) NSPopUpButton *presets, *borderColor, *shadowColor;
@property(nonatomic,strong) NSButton *inside, *detail, *apply;
@property(nonatomic,strong) NSArray<NSSlider *> *sliders;
@property(nonatomic,strong) NSArray<NSTextField *> *values;
@property(nonatomic,strong) NSTextField *status;
@property(nonatomic,copy) id (^renderSource)(void);
@property(nonatomic,strong) id base;
@property(nonatomic,strong) RSFRequest *request;
@property(nonatomic) BOOL closed;
@property(nonatomic) RSFStyle style;
- (instancetype)initWithHeight:(CGFloat)height initial:(RSFStyle)initial;
- (void)requestPreview;
- (void)discardPreview;
@end

@implementation RSFFinishPanel
- (void)add:(NSView *)control x:(CGFloat)x y:(CGFloat)y w:(CGFloat)w h:(CGFloat)h {
    control.frame = NSMakeRect(x,y,w,h);
    [self.window.contentView addSubview:control];
}
- (NSTextField *)label:(NSString *)text x:(CGFloat)x y:(CGFloat)y width:(CGFloat)w {
    NSTextField *field = [NSTextField labelWithString:text];
    field.lineBreakMode = NSLineBreakByTruncatingTail;
    [self add:field x:x y:y w:w h:20];
    return field;
}
- (NSPopUpButton *)colors:(NSString *)name x:(CGFloat)x {
    NSPopUpButton *control = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    NSArray *names = @[rseBarText(@"白色",@"White"),rseBarText(@"灰色",@"Gray"),rseBarText(@"黑色",@"Black"),
        rseBarText(@"蓝色",@"Blue"),rseBarText(@"红色",@"Red"),rseBarText(@"绿色",@"Green")];
    for (NSUInteger i=0;i<names.count;++i) {
        [control addItemWithTitle:[NSString stringWithFormat:@"%@ · %@",name,names[i]]];
        control.lastItem.representedObject = @(rsfPalette[i]);
    }
    control.target = self;
    control.action = @selector(changed:);
    [self add:control x:x y:76 w:146 h:27];
    return control;
}
- (void)loadStyle:(RSFStyle)style {
    _style = style;
    _sliders[0].integerValue = style.radius;
    _sliders[1].integerValue = style.thickness;
    _sliders[2].integerValue = style.blur;
    _sliders[3].integerValue = style.opacity;
    _inside.state = style.inside ? NSControlStateValueOn : NSControlStateValueOff;
    [_borderColor selectItemAtIndex:[_borderColor indexOfItemWithRepresentedObject:@(style.border)]];
    [_shadowColor selectItemAtIndex:[_shadowColor indexOfItemWithRepresentedObject:@(style.shadow)]];
    [self updateControls];
}
- (void)updateControls {
    for (int i=0; i<4; ++i) {
        NSInteger n = _sliders[i].integerValue;
        _values[i].stringValue = !n ? rseBarText(@"关闭",@"Off") :
            [NSString stringWithFormat:i == 3 ? @"%ld%%" : @"%ld px",(long)n];
    }
    _inside.enabled = _borderColor.enabled = _style.thickness > 0;
    _shadowColor.enabled = _sliders[3].enabled = _style.blur > 0;
    NSInteger index = 5;
    for (int i=0; i<5; ++i) if (rsfEqual(_style,rustshot_finish_preset(i))) { index=i; break; }
    [_presets selectItemAtIndex:index];
}
- (instancetype)initWithHeight:(CGFloat)height initial:(RSFStyle)initial {
    CGFloat h = MAX(310,MIN(510,height));
    NSPanel *panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,440,h)
        styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
    if (!(self = [super initWithWindow:panel])) return nil;
    panel.title = rseBarText(@"截图外观",@"Screenshot Appearance");
    panel.releasedWhenClosed = NO;
    panel.hidesOnDeactivate = NO;
    panel.restorable = NO;
    _presets = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_presets addItemsWithTitles:@[rseBarText(@"原样",@"Plain"),rseBarText(@"圆角",@"Rounded"),
        rseBarText(@"卡片",@"Card"),rseBarText(@"描边",@"Outline"),rseBarText(@"窗口",@"Window"),
        rseBarText(@"自定义",@"Custom")]];
    _presets.target = self;
    _presets.action = @selector(preset:);
    _presets.toolTip = rseBarText(@"仅用于本次编辑，数值设为 0 可关闭对应效果",
        @"For this edit only. Set a value to zero to turn an effect off.");
    [self add:_presets x:12 y:h-37 w:152 h:28];
    _detail = [NSButton checkboxWithTitle:rseBarText(@"查看左上角原尺寸",@"Inspect upper-left corner at 1:1")
        target:self action:@selector(toggleDetail:)];
    [self add:_detail x:184 y:h-34 w:247 h:23];
    _preview = [[RSFPreview alloc] initWithFrame:NSZeroRect];
    [self add:_preview x:14 y:224 w:412 h:h-268];
    NSArray *titles = @[rseBarText(@"圆角半径",@"Corner radius"),rseBarText(@"边框粗细",@"Border width"),
        rseBarText(@"阴影扩散",@"Shadow blur"),rseBarText(@"阴影不透明度",@"Shadow opacity")];
    const int limits[] = {60,8,48,100};
    NSMutableArray *sliders = [NSMutableArray array], *values = [NSMutableArray array];
    for (int i=0; i<4; ++i) {
        CGFloat y = 193-28*i;
        [self label:titles[i] x:16 y:y width:123];
        NSSlider *slider = [NSSlider sliderWithValue:0 minValue:0 maxValue:limits[i]
            target:self action:@selector(changed:)];
        slider.continuous = NO;
        slider.accessibilityLabel = titles[i];
        [self add:slider x:141 y:y-1 w:226 h:23];
        [sliders addObject:slider];
        NSTextField *value = [self label:@"" x:366 y:y width:58];
        value.alignment = NSTextAlignmentRight;
        [values addObject:value];
    }
    _sliders = sliders;
    _values = values;
    _inside = [NSButton checkboxWithTitle:rseBarText(@"内侧边框",@"Inside border") target:self action:@selector(changed:)];
    [self add:_inside x:14 y:78 w:120 h:24];
    _borderColor = [self colors:rseBarText(@"边框",@"Border") x:134];
    _shadowColor = [self colors:rseBarText(@"阴影",@"Shadow") x:282];
    _status = [self label:@"" x:16 y:48 width:410];
    _status.font = [NSFont systemFontOfSize:12];
    NSButton *reset = [NSButton buttonWithTitle:rseBarText(@"恢复原样",@"Reset") target:self action:@selector(reset:)];
    [self add:reset x:10 y:8 w:109 h:32];
    NSButton *cancel = [NSButton buttonWithTitle:rseBarText(@"取消",@"Cancel") target:self action:@selector(cancel:)];
    cancel.keyEquivalent = @"\033";
    [self add:cancel x:220 y:8 w:104 h:32];
    _apply = [NSButton buttonWithTitle:rseBarText(@"应用",@"Apply") target:self action:@selector(accept:)];
    _apply.keyEquivalent = @"\r";
    [self add:_apply x:324 y:8 w:106 h:32];
    [self loadStyle:rsfEnabled(initial) ? initial : rustshot_finish_preset(0)];
    return self;
}
- (void)toggleDetail:(NSButton *)sender {
    _preview.detail = sender.state == NSControlStateValueOn;
    _preview.needsDisplay = YES;
}
- (void)preset:(id)sender {
    NSInteger index = _presets.indexOfSelectedItem;
    if (index < 0 || index >= 5) return;
    [self loadStyle:rustshot_finish_preset((uint32_t)index)];
    [self requestPreview];
}
- (void)reset:(id)sender {
    [self loadStyle:rustshot_finish_preset(0)];
    [self requestPreview];
}
- (void)changed:(id)sender {
    _style = (RSFStyle){(uint32_t)_sliders[0].integerValue,(uint32_t)_sliders[1].integerValue,
        (uint32_t)(_inside.state == NSControlStateValueOn),(uint32_t)_sliders[2].integerValue,
        (uint32_t)_sliders[3].integerValue,[_borderColor.selectedItem.representedObject unsignedIntValue],
        [_shadowColor.selectedItem.representedObject unsignedIntValue]};
    [self updateControls];
    [self requestPreview];
}
- (void)accept:(id)sender {
    if (_closed || !_apply.enabled) return;
    [self.window.sheetParent endSheet:self.window returnCode:NSModalResponseOK];
}
- (void)cancel:(id)sender {
    [self.window.sheetParent endSheet:self.window returnCode:NSModalResponseCancel];
}
- (void)cancelOperation:(id)sender { [self cancel:sender]; }
- (void)discardPreview {
    _closed = YES;
    _request.cancelled = YES;
    _request = nil;
    _renderSource = nil;
    _base = nil;
    _preview.image = nil;
}
- (void)showPreview:(id)output {
    if (_closed) return;
    CGImageRef pixels = (__bridge CGImageRef)output;
    _preview.image = nil;
    if (pixels) {
        NSSize size = NSMakeSize(CGImageGetWidth(pixels),CGImageGetHeight(pixels));
        _preview.image = [[NSImage alloc] initWithCGImage:pixels size:size];
    }
    _preview.needsDisplay = YES;
    _apply.enabled = _preview.image || !rsfEnabled(_style);
    _status.stringValue = _preview.image ? [NSString stringWithFormat:
        rseBarText(@"输出 %.0f × %.0f px · 识别使用未加外观的画面",
                   @"%.0f × %.0f px · Recognition ignores the frame"),
        _preview.image.size.width,_preview.image.size.height] :
        rseBarText(@"无法预览，请缩小选区或恢复原样。",@"Cannot preview. Reduce the area or reset the style.");
}
// One render at a time, coalescing all intervening slider changes. The first
// render captures protected pixels once. No editor or sheet is retained by work.
- (void)requestPreview {
    if (_closed) return;
    _preview.image = nil;
    _preview.needsDisplay = YES;
    _apply.enabled = NO;
    _status.stringValue = rseBarText(@"正在生成预览…",@"Rendering preview…");
    if (_request) return;
    _request = [RSFRequest new];
    _request.base = _base;
    _request.draw = _renderSource;
    RSFStyle requested = _style;
    __weak RSFRequest *queued = _request;
    __weak RSFFinishPanel *owner = self;
    static dispatch_queue_t queue;
    if (!queue) queue = dispatch_queue_create("cc.alinko.rustshot.finish",DISPATCH_QUEUE_SERIAL);
    dispatch_async(queue,^{
        @autoreleasepool {
            RSFRequest *job = queued;
            if (!job || job.cancelled) return;
            id input = nil, output = nil;
            @try {
                input = job.base ?: (job.draw ? job.draw() : nil);
                if (job.cancelled) return;
                output = rsfCompose(input,requested);
            } @catch (NSException *e) {}
            if (job.cancelled) return;
            dispatch_async(dispatch_get_main_queue(),^{
                RSFFinishPanel *view = owner;
                if (!view || view.closed || view.request != job) return;
                view.request = nil;
                view.base = input;
                if (input) view.renderSource = nil;
                if (!rsfEqual(requested,view.style)) { [view requestPreview]; return; }
                [view showPreview:output];
            });
        }
    });
}
@end
