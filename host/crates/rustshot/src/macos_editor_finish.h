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
enum { RSFCount = 5, RSFMaxBytes = 4096 };
extern uint32_t rustshot_finish_slot(uint32_t, RSFStyle);
extern bool rustshot_finish_read_looks(const uint8_t *, size_t, RSFStyle *);
extern size_t rustshot_finish_write_looks(const RSFStyle *, uint8_t *, size_t);
extern NSData *rsfReadFile(NSString *, int, id *);
extern BOOL rsfWriteFile(id, NSData *);
static dispatch_queue_t rsepQueue(void);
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

// Coordinates are relative to the unpadded crop. The Rust callback lends
// one premultiplied tile at a time. No source or document pixels are cached.
typedef bool (*RSFEdgeSink)(void *,int32_t,int32_t,uint32_t,uint32_t,const uint8_t *,size_t);
extern bool rustshot_finish_edges(RSFStyle,uint32_t,uint32_t,void *,RSFEdgeSink);
static void rseImage(CGContextRef, CGImageRef, CGRect);

@interface RSFEdgeTile : NSObject
@property(nonatomic,strong) id pixels;
@property(nonatomic) CGRect frame;
@end
@implementation RSFEdgeTile
@end

static bool rsfCollectEdge(void *context, int32_t x, int32_t y, uint32_t w, uint32_t h,
                           const uint8_t *bytes, size_t length) {
    if (!context || !bytes || !w || !h || w > 4096 || h > 4096 || length != (size_t)w*h*4) return false;
    @try {
        CFDataRef copy = CFDataCreate(NULL,bytes,(CFIndex)length);
        if (!copy) return false;
        CGDataProviderRef data = CGDataProviderCreateWithCFData(copy);
        CFRelease(copy);
        if (!data) return false;
        CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGImageRef image = rgb ? CGImageCreate(w,h,8,32,(size_t)w*4,rgb,
            kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst,data,NULL,false,
            kCGRenderingIntentDefault) : NULL;
        if (rgb) CGColorSpaceRelease(rgb);
        CGDataProviderRelease(data);
        if (!image) return false;
        id pixels = CFBridgingRelease(image);
        RSFEdgeTile *tile = [RSFEdgeTile new];
        tile.pixels = pixels;
        tile.frame = CGRectMake(x,y,w,h);
        [(__bridge NSMutableArray *)context addObject:tile];
        return true;
    } @catch (NSException *exception) { return false; }
}

@interface RSFEdgeCache : NSObject {
    RSFStyle _style;
    uint32_t _width, _height;
}
@property(nonatomic,strong,readonly) NSArray<RSFEdgeTile *> *tiles;
- (BOOL)draw:(CGContextRef)c style:(RSFStyle)style crop:(NSRect)crop screen:(NSRect)s;
@end

@implementation RSFEdgeCache
- (BOOL)draw:(CGContextRef)c style:(RSFStyle)style crop:(NSRect)crop screen:(NSRect)s {
    CGFloat w = crop.size.width, h = crop.size.height;
    if (!c || !isfinite(crop.origin.x) || !isfinite(crop.origin.y) ||
        !isfinite(w) || !isfinite(h) || w < 1 || h < 1 || w > 32768 || h > 32768 ||
        floor(w) != w || floor(h) != h || !isfinite(s.origin.x) || !isfinite(s.origin.y) ||
        !isfinite(s.size.width) || !isfinite(s.size.height) || s.size.width <= 0 || s.size.height <= 0 ||
        !isfinite(NSMaxX(s)) || !isfinite(NSMaxY(s))) return NO;
    CGFloat sx = s.size.width/w, sy = s.size.height/h;
    // The visible frame can extend by shadow blur plus an outside border.
    CGFloat pad = (CGFloat)style.blur + style.thickness;
    if (sx <= 0 || sy <= 0 || !isfinite(s.origin.x-pad*sx) || !isfinite(s.origin.y-pad*sy) ||
        !isfinite(NSMaxX(s)+pad*sx) || !isfinite(NSMaxY(s)+pad*sy)) return NO;
    if (!_tiles || _width != w || _height != h || memcmp(&_style,&style,sizeof style)) {
        _tiles = nil;
        NSMutableArray *tiles = [NSMutableArray array];
        if (!rustshot_finish_edges(style,(uint32_t)w,(uint32_t)h,(__bridge void *)tiles,rsfCollectEdge))
            return NO;
        _tiles = tiles.copy;
        _width = (uint32_t)w;
        _height = (uint32_t)h;
        _style = style;
    }
    if (!_tiles.count) return YES;
    // Apply the view transform once to keep adjacent tiles on the same
    // subpixel grid when panning or drawing a scaled Retina preview.
    CGContextSaveGState(c);
    CGContextTranslateCTM(c,s.origin.x,s.origin.y);
    CGContextScaleCTM(c,sx,sy);
    CGContextSetBlendMode(c,kCGBlendModeNormal);
    CGContextSetInterpolationQuality(c,kCGInterpolationNone);
    CGContextSetShouldAntialias(c,false);
    for (RSFEdgeTile *tile in _tiles)
        rseImage(c,(__bridge CGImageRef)tile.pixels,tile.frame);
    CGContextRestoreGState(c);
    return YES;
}
@end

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

static NSArray<NSString *> *rsfLookTitles(void) {
    return @[rseBarText(@"原样",@"Plain"),rseBarText(@"圆角",@"Rounded"),
        rseBarText(@"卡片",@"Card"),rseBarText(@"描边",@"Outline"),rseBarText(@"窗口",@"Window")];
}

// Shared only on the main thread. Each sheet edits a copy of the five
// presets. Cancel, stale sheets and undo never publish a preference.
@interface RSFLookProfile : NSObject {
    @public RSFStyle slots[RSFCount];
}
@property(nonatomic,strong) id storage;
@end
@implementation RSFLookProfile
- (instancetype)init {
    if ((self = [super init])) rustshot_finish_read_looks(NULL,0,slots);
    return self;
}
@end

static BOOL rsfKnownColor(uint32_t color) {
    for (size_t i=0; i<sizeof rsfPalette/sizeof *rsfPalette; i++)
        if (rsfPalette[i] == color) return YES;
    return NO;
}

static RSFLookProfile *rsfLoad(NSString *root, int dir) {
    RSFLookProfile *profile = [RSFLookProfile new];
    @try {
        id token = nil;
        NSData *data = rsfReadFile(root,dir,&token);
        RSFStyle decoded[RSFCount];
        if (!data || !rustshot_finish_read_looks(data.bytes,data.length,decoded)) return profile;
        // Both menus must be able to display the exact stored colors.
        for (size_t i=0; i<RSFCount; i++)
            if (!rsfKnownColor(decoded[i].border) || !rsfKnownColor(decoded[i].shadow)) return profile;
        memcpy(profile->slots,decoded,sizeof decoded);
        profile.storage = token;
    } @catch (NSException *error) {}
    return profile;
}

static RSFLookProfile *rsfProfile;
static void rsfInstall(NSString *root, int dir) {
    rsfProfile = rsfLoad(root,dir);
}

// The queue holds a weak request. Closing a sheet releases a large pending
// source immediately, even if an older composition is still finishing.
@interface RSFRequest : NSObject
@property(nonatomic,strong) id base;
@property(nonatomic,copy) id (^draw)(void);
@property(atomic) BOOL cancelled;
@end
@implementation RSFRequest
@end

@interface RSFFinishPanel : NSWindowController {
    RSFStyle _slots[RSFCount];
    uint32_t _selected, _dirty;
}
@property(nonatomic,strong) RSFLookProfile *profile;
@property(nonatomic,strong) RSFPreview *preview;
@property(nonatomic,strong) NSPopUpButton *presets, *borderColor, *shadowColor;
@property(nonatomic,strong) NSButton *inside, *detail, *apply, *restore;
@property(nonatomic,strong) NSArray<NSSlider *> *sliders;
@property(nonatomic,strong) NSArray<NSTextField *> *values;
@property(nonatomic,strong) NSTextField *status;
@property(nonatomic,copy) id (^renderSource)(void);
@property(nonatomic,strong) id base;
@property(nonatomic,strong) RSFRequest *request;
@property(nonatomic) BOOL closed;
@property(nonatomic) RSFStyle style;
- (instancetype)initWithHeight:(CGFloat)height initial:(RSFStyle)initial;
- (instancetype)initWithHeight:(CGFloat)height initial:(RSFStyle)initial profile:(RSFLookProfile *)profile;
- (uint32_t)selectedLook;
- (void)selectLook:(uint32_t)index style:(RSFStyle)style;
- (void)rememberLooks;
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
    [_presets selectItemAtIndex:_selected];
    _restore.enabled = _selected != 0 && !rsfEqual(_style,rustshot_finish_preset(_selected));
}
- (instancetype)initWithHeight:(CGFloat)height initial:(RSFStyle)initial {
    if (!rsfProfile) rsfProfile = [RSFLookProfile new];
    return [self initWithHeight:height initial:initial profile:rsfProfile];
}
- (instancetype)initWithHeight:(CGFloat)height initial:(RSFStyle)initial profile:(RSFLookProfile *)profile {
    CGFloat h = MAX(310,MIN(510,height));
    NSPanel *panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,440,h)
        styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
    if (!(self = [super initWithWindow:panel])) return nil;
    panel.title = rseBarText(@"截图外观",@"Screenshot Appearance");
    panel.releasedWhenClosed = NO;
    panel.hidesOnDeactivate = NO;
    panel.restorable = NO;
    _presets = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_presets addItemsWithTitles:rsfLookTitles()];
    _presets.target = self;
    _presets.action = @selector(preset:);
    _presets.toolTip = profile.storage ?
        rseBarText(@"应用后分别记住各样式的调整。新截图仍从原样开始。设为 0 可关闭对应效果。",
            @"Apply remembers changes to each preset. New captures start plain. Zero turns an effect off.") :
        rseBarText(@"本次运行期间分别记住各样式的调整。新截图仍从原样开始。",
            @"Presets are kept for this session. New captures start plain.");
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
    NSButton *reset = [NSButton buttonWithTitle:rseBarText(@"原样",@"Plain") target:self action:@selector(reset:)];
    [self add:reset x:10 y:8 w:76 h:32];
    _restore = [NSButton buttonWithTitle:rseBarText(@"重置此样式",@"Reset preset") target:self action:@selector(restorePreset:)];
    _restore.toolTip = rseBarText(@"将当前样式恢复为默认值",@"Restore the selected preset to its defaults");
    [self add:_restore x:88 y:8 w:128 h:32];
    NSButton *cancel = [NSButton buttonWithTitle:rseBarText(@"取消",@"Cancel") target:self action:@selector(cancel:)];
    cancel.keyEquivalent = @"\033";
    [self add:cancel x:220 y:8 w:104 h:32];
    _apply = [NSButton buttonWithTitle:rseBarText(@"应用",@"Apply") target:self action:@selector(accept:)];
    _apply.keyEquivalent = @"\r";
    [self add:_apply x:324 y:8 w:106 h:32];
    _profile = profile;
    memcpy(_slots,profile->slots,sizeof _slots);
    // Blank captures never inherit the previous screenshot's effects.
    // Reopening an edited or undone document must keep its actual pixels.
    if (rsfEnabled(initial)) {
        _selected = rustshot_finish_slot(0,initial);
        if (_selected >= RSFCount) return nil;
        if (!rsfEqual(initial,_slots[_selected])) {
            for (uint32_t i=1; i<RSFCount; ++i)
                if (rsfEqual(initial,_slots[i])) { _selected=i; break; }
        }
        _slots[_selected] = initial;
    }
    [self loadStyle:_slots[_selected]];
    return self;
}
- (uint32_t)selectedLook { return _selected; }
- (void)selectLook:(uint32_t)index style:(RSFStyle)style {
    if (_closed || index >= RSFCount || rustshot_finish_slot(index,style) != index) return;
    _selected = index;
    _slots[index] = index ? style : rustshot_finish_preset(0);
    [self loadStyle:_slots[index]];
}
- (void)toggleDetail:(NSButton *)sender {
    _preview.detail = sender.state == NSControlStateValueOn;
    _preview.needsDisplay = YES;
}
- (void)preset:(id)sender {
    NSInteger index = _presets.indexOfSelectedItem;
    if (index < 0 || index >= RSFCount) return;
    _selected = (uint32_t)index;
    [self loadStyle:_slots[_selected]];
    [self requestPreview];
}
- (void)reset:(id)sender {
    _selected = 0;
    [self loadStyle:_slots[0]];
    [self requestPreview];
}
- (void)restorePreset:(id)sender {
    if (!_selected) return;
    _slots[_selected] = rustshot_finish_preset(_selected);
    _dirty |= 1u << _selected;
    [self loadStyle:_slots[_selected]];
    [self requestPreview];
}
- (void)changed:(id)sender {
    _style = (RSFStyle){(uint32_t)_sliders[0].integerValue,(uint32_t)_sliders[1].integerValue,
        (uint32_t)(_inside.state == NSControlStateValueOn),(uint32_t)_sliders[2].integerValue,
        (uint32_t)_sliders[3].integerValue,[_borderColor.selectedItem.representedObject unsignedIntValue],
        [_shadowColor.selectedItem.representedObject unsignedIntValue]};
    uint32_t slot = rustshot_finish_slot(_selected,_style);
    if (slot >= RSFCount) { [self loadStyle:_slots[_selected]]; return; }
    if (slot) {
        _slots[slot] = _style;
        _dirty |= 1u << slot;
    }
    _selected = slot;
    [self updateControls];
    [self requestPreview];
}
- (void)rememberLooks {
    if (!_dirty || !NSThread.isMainThread) return;
    RSFStyle merged[RSFCount];
    memcpy(merged,_profile->slots,sizeof merged);
    for (uint32_t i=1; i<RSFCount; ++i)
        if (_dirty & (1u << i)) merged[i] = _slots[i];
    _dirty = 0;
    if (!memcmp(merged,_profile->slots,sizeof merged)) return;
    uint8_t bytes[RSFMaxBytes];
    size_t count = rustshot_finish_write_looks(merged,bytes,sizeof bytes);
    if (!count) return;
    memcpy(_profile->slots,merged,sizeof merged);
    RSFLookProfile *profile = _profile;
    id token = profile.storage;
    if (!token) return;
    NSData *snapshot = [NSData dataWithBytes:bytes length:count];
    dispatch_async(rsepQueue(),^{
        @autoreleasepool {
            BOOL saved = NO;
            @try { saved = rsfWriteFile(token,snapshot); } @catch (NSException *error) {}
            if (!saved) dispatch_async(dispatch_get_main_queue(),^{
                if (profile.storage == token) profile.storage = nil;
            });
        }
    });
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

#ifdef RUSTSHOT_SMOKE
static CGContextRef rseBitmap(size_t width, size_t height);
static int rsfSmokeEdges(void) {
    CGContextRef c = rseBitmap(128,96);
    if (!c) return 4600;
    @try {
        CGContextTranslateCTM(c,0,96);
        CGContextScaleCTM(c,1,-1);
        CGAffineTransform transform = CGContextGetCTM(c);
        const uint8_t *bytes = CGBitmapContextGetData(c);
        if (!bytes || CGBitmapContextGetBytesPerRow(c) != 128*4) return 4601;
        uint8_t (^alpha)(int,int) = ^uint8_t(int x, int y) { return bytes[(y*128+x)*4+3]; };
        CGRect all = CGRectMake(0,0,128,96);
        NSRect crop = NSMakeRect(370,240,64,32), s = NSMakeRect(24,16,64,32);
        RSFEdgeCache *cache = [RSFEdgeCache new];
        RSFStyle style = rustshot_finish_preset(3);
        style.radius = 0;
        style.border = 0xffff0000;
        CGContextClearRect(c,all);
        if (![cache draw:c style:style crop:crop screen:s] || !cache.tiles.count ||
            !CGAffineTransformEqualToTransform(transform,CGContextGetCTM(c))) return 4602;
        CGContextFlush(c);
        if (alpha(56,14) != 255 || alpha(22,25) != 255 || alpha(56,49) != 255 ||
            alpha(56,17) || alpha(56,32) || alpha(56,55) ||
            bytes[(14*128+56)*4] != 255 || bytes[(14*128+56)*4+2]) return 4603;
        NSArray *cached = cache.tiles;
        CGContextClearRect(c,all);
        if (![cache draw:c style:style crop:NSOffsetRect(crop,11,27) screen:NSMakeRect(48,36,32,16)] ||
            cache.tiles != cached) return 4604;
        CGContextFlush(c);
        if (!alpha(64,35) || alpha(64,44) || alpha(56,14)) return 4605;
        style.inside = 1;
        CGContextClearRect(c,all);
        if (![cache draw:c style:style crop:crop screen:s] || cache.tiles == cached) return 4606;
        CGContextFlush(c);
        if (alpha(56,14) || alpha(56,17) != 255 || alpha(56,32)) return 4607;
        style = rustshot_finish_preset(2);
        CGContextClearRect(c,all);
        if (![cache draw:c style:style crop:crop screen:s]) return 4608;
        CGContextFlush(c);
        if (!alpha(56,13) || alpha(56,13) >= 255 || alpha(56,32)) return 4609;
        cached = cache.tiles;
        if (![cache draw:c style:style crop:NSMakeRect(0,0,63,32) screen:s] || cache.tiles == cached)
            return 4610;
        if ([cache draw:c style:style crop:NSZeroRect screen:s] ||
            [cache draw:c style:style crop:crop screen:NSMakeRect(NAN,0,64,32)] ||
            [cache draw:c style:style crop:NSMakeRect(0,0,32768,32) screen:s]) return 4611;
        style = rustshot_finish_preset(1);
        CGContextClearRect(c,all);
        if (![cache draw:c style:style crop:crop screen:s] || cache.tiles.count) return 4612;
        CGContextFlush(c);
        if (alpha(56,13) || alpha(56,17) || alpha(56,32)) return 4613;
    } @finally { CGContextRelease(c); }
    puts("Screenshot preview edges matched the shared finish renderer.");
    return 0;
}

// Inject an isolated profile into every panel. Never touch the installed
// settings or submit real pixels to the compositor in this smoke.
static int rsfSmokeLooks(void) {
    char folder[] = "/private/tmp/eaclip-looks-XXXXXX";
    const char *leaf = "RustShotFinishLooks.json";
    if (!NSThread.isMainThread || !mkdtemp(folder)) return 4560;
    int dir = open(folder,O_RDONLY|O_DIRECTORY|O_NOFOLLOW|O_CLOEXEC);
    RSFFinishPanel *first = nil, *second = nil;
    @try {
        if (dir < 0) return 4561;
        NSString *root = [NSString stringWithUTF8String:folder];
        RSFLookProfile *profile = rsfLoad(root,dir);
        if (!profile.storage) return 4562;
        RSFStyle plain = rustshot_finish_preset(0);
        first = [[RSFFinishPanel alloc] initWithHeight:310 initial:plain profile:profile];
        if (!first || first.presets.numberOfItems != RSFCount || first.presets.indexOfSelectedItem ||
            first.restore.enabled || NSIntersectsRect(first.restore.frame,first.apply.frame)) return 4563;
        RSFStyle explicitStyle = rustshot_finish_preset(3);
        explicitStyle.thickness = 7;
        [first selectLook:3 style:explicitStyle];
        [first selectLook:RSFCount style:plain];
        [first rememberLooks];
        if (first.selectedLook != 3 || !rsfEqual(first.style,explicitStyle) ||
            first.presets.indexOfSelectedItem != 3 || profile->slots[3].thickness == 7) return 4576;
        [first selectLook:0 style:plain];
        // Editing Plain routes to Rounded. Changing a second slot and
        // returning to the first must preserve both drafts.
        first.sliders[0].integerValue = 27;
        [first changed:nil];
        if (first.presets.indexOfSelectedItem != 1 || !first.restore.enabled) return 4564;
        [first.presets selectItemAtIndex:2];
        [first preset:nil];
        first.sliders[2].integerValue = 32;
        first.sliders[3].integerValue = 61;
        [first.shadowColor selectItemAtIndex:3];
        [first changed:nil];
        [first.presets selectItemAtIndex:1];
        [first preset:nil];
        if (first.style.radius != 27 || first.style.blur || profile->slots[1].radius == 27) return 4565;
        [first reset:nil];
        if (first.presets.indexOfSelectedItem || rsfEnabled(first.style)) return 4566;
        struct stat info;
        if (!fstatat(dir,leaf,&info,AT_SYMLINK_NOFOLLOW) || errno != ENOENT) return 4567;
        [first discardPreview];
        [first rememberLooks];
        dispatch_sync(rsepQueue(),^{});
        RSFLookProfile *reloaded = rsfLoad(root,dir);
        if (!reloaded.storage || !rsfEqual(reloaded->slots[0],plain) ||
            reloaded->slots[1].radius != 27 || reloaded->slots[2].blur != 32 ||
            reloaded->slots[2].opacity != 61 || reloaded->slots[2].shadow != rsfPalette[3] ||
            !rsfEqual(reloaded->slots[3],rustshot_finish_preset(3)) ||
            !rsfEqual(reloaded->slots[4],rustshot_finish_preset(4))) return 4568;
        second = [[RSFFinishPanel alloc] initWithHeight:510 initial:(RSFStyle){0} profile:reloaded];
        if (!second || second.presets.indexOfSelectedItem || rsfEnabled(second.style)) return 4569;
        [second.presets selectItemAtIndex:2];
        [second preset:nil];
        if (!rsfEqual(second.style,reloaded->slots[2]) || second.shadowColor.indexOfSelectedItem != 3)
            return 4570;
        [second restorePreset:nil];
        if (!rsfEqual(second.style,rustshot_finish_preset(2)) || second.restore.enabled) return 4571;
        // Cancel does not call rememberLooks. It leaves both memory and
        // the on-disk profile untouched.
        [second discardPreview];
        if (reloaded->slots[2].blur != 32 || rsfLoad(root,dir)->slots[2].blur != 32) return 4572;
        // A replaced file invalidates our publication token. Corrupt files
        // must stay untouched and allow memory-only changes.
        if (unlinkat(dir,leaf,0)) return 4573;
        int fd = openat(dir,leaf,O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW|O_CLOEXEC,0600);
        if (fd < 0) return 4574;
        ssize_t written = write(fd,"!",1);
        close(fd);
        if (written != 1 || rsfLoad(root,dir).storage ||
            rsfWriteFile(reloaded.storage,[NSData dataWithBytes:"{}" length:2]) ||
            fstatat(dir,leaf,&info,AT_SYMLINK_NOFOLLOW) || info.st_size != 1) return 4575;
    } @finally {
        [first discardPreview];
        [second discardPreview];
        [first close];
        [second close];
        if (dir >= 0) { unlinkat(dir,leaf,0); close(dir); }
        rmdir(folder);
    }
    puts("The five screenshot appearance presets kept their individual settings.");
    return 0;
}
#endif
