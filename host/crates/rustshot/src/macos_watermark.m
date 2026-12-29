// A single bounded glyph or logo tile, shared between preview and export.
// No clipboard, persistent defaults, original image paths or full-size overlay.
#import "macos_watermark.h"
#import "macos_image_adjust.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <math.h>

@interface RSWatermark ()
@property(nonatomic,copy) NSString *text;
@property(nonatomic,strong) id logo, tile;
@property(nonatomic) NSInteger size, opacity, angle, gap;
@property(nonatomic) uint32_t rgb;
@property(nonatomic) RSWPlacement placement;
@end

@implementation RSWatermark
- (NSUInteger)bytes {
    CGImageRef tile = (__bridge CGImageRef)_tile;
    CGImageRef logo = (__bridge CGImageRef)_logo;
    return CGImageGetBytesPerRow(tile)*CGImageGetHeight(tile) +
        (logo ? CGImageGetBytesPerRow(logo)*CGImageGetHeight(logo) : 0);
}
@end

static NSColor *rswColor(uint32_t rgb) {
    return [NSColor colorWithSRGBRed:((rgb>>16)&255)/255. green:((rgb>>8)&255)/255.
                               blue:(rgb&255)/255. alpha:1];
}

static BOOL rswHasInk(CGContextRef ctx) {
    CGContextFlush(ctx);
    const uint8_t *bytes = CGBitmapContextGetData(ctx);
    size_t length = CGBitmapContextGetBytesPerRow(ctx)*CGBitmapContextGetHeight(ctx);
    for (size_t i=3; bytes && i<length; i+=4) if (bytes[i]) return YES;
    return NO;
}

RSWatermark *rswMake(NSString *text, id logo, uint32_t rgb, NSInteger size, NSInteger opacity,
                     NSInteger angle, NSInteger gap, RSWPlacement placement) {
    if ((!!text == !!logo) || size < 1 || size > (logo ? 512 : 256) || rgb > 0xffffff ||
        opacity < 1 || opacity > 100 || angle < -180 || angle > 180 || gap < 0 || gap > 512 ||
        placement < RSWTile || placement > RSWBottomRight) return nil;
    NSDictionary *attributes = nil;
    CGSize ink;
    CGImageRef image = (__bridge CGImageRef)logo;
    if (image) {
        size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
        if (!w || !h || w > 512 || h > 512) return nil;
        CGFloat scale = (CGFloat)size/MAX(w,h);
        ink = CGSizeMake(MAX(1,round(w*scale)), MAX(1,round(h*scale)));
    } else {
        if (!NSThread.isMainThread || !text.length || text.length > 4096) return nil;
        text = [[text componentsSeparatedByCharactersInSet:NSCharacterSet.newlineCharacterSet]
            componentsJoinedByString:@" "];
        if (![text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet].length)
            return nil;
        attributes = @{NSFontAttributeName:[NSFont systemFontOfSize:size weight:NSFontWeightSemibold],
                       NSForegroundColorAttributeName:rswColor(rgb)};
        CGSize measured = [text sizeWithAttributes:attributes];
        if (!(measured.width > 0 && measured.width <= 4092 &&
              measured.height > 0 && measured.height <= 508)) return nil;
        ink = CGSizeMake(ceil(measured.width)+4,ceil(measured.height)+4);
    }
    NSInteger pad = placement == RSWTile ? gap : 0;
    ToolSize tile = {(uint32_t)ink.width+(uint32_t)pad,(uint32_t)ink.height+(uint32_t)pad};
    if ((uint64_t)tile.width*tile.height > 4194304) return nil;
    CGContextRef ctx = newBitmap(tile);
    if (!ctx) return nil;
    @try {
        CGContextClearRect(ctx,CGRectMake(0,0,tile.width,tile.height));
        CGFloat inset = floor(pad/2.);
        if (image) {
            CGContextSetInterpolationQuality(ctx,kCGInterpolationHigh);
            CGContextDrawImage(ctx,CGRectMake(inset,inset,ink.width,ink.height),image);
        } else {
            CGContextTranslateCTM(ctx,0,tile.height);
            CGContextScaleCTM(ctx,1,-1);
            [NSGraphicsContext saveGraphicsState];
            @try {
                NSGraphicsContext.currentContext =
                    [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:YES];
                [text drawAtPoint:NSMakePoint(2+inset,2+inset) withAttributes:attributes];
            } @finally { [NSGraphicsContext restoreGraphicsState]; }
        }
        if (!rswHasInk(ctx)) return nil;
        RSWatermark *mark = [RSWatermark new];
        mark.tile = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
        if (!mark.tile) return nil;
        mark.text = text;
        mark.logo = logo;
        mark.rgb = rgb;
        mark.size = size;
        mark.opacity = opacity;
        mark.angle = angle;
        mark.gap = gap;
        mark.placement = placement;
        return mark;
    } @finally { CGContextRelease(ctx); }
}

void rswDraw(CGContextRef ctx, CGRect area, RSWatermark *mark) {
    if (!ctx || !mark || CGRectIsEmpty(area)) return;
    CGImageRef image = (__bridge CGImageRef)mark.tile;
    CGFloat w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    CGFloat angle = mark.angle*M_PI/180.;
    CGFloat x = CGRectGetMidX(area), y = CGRectGetMidY(area);
    BOOL repeated = mark.placement == RSWTile;
    if (!repeated) {
        CGFloat a = fabs(cos(angle)), b = fabs(sin(angle));
        CGFloat width = a*w + b*h, height = b*w + a*h;
        CGFloat scale = MIN(1.,MIN(area.size.width/width,area.size.height/height));
        w *= scale;
        h *= scale;
        if (mark.placement != RSWCenter) {
            CGFloat dx = MAX(0,(area.size.width-width*scale)*.5-mark.gap);
            CGFloat dy = MAX(0,(area.size.height-height*scale)*.5-mark.gap);
            x += mark.placement == RSWTopLeft || mark.placement == RSWBottomLeft ? -dx : dx;
            y += mark.placement == RSWTopLeft || mark.placement == RSWTopRight ? -dy : dy;
        }
    }
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx,area);
    CGContextTranslateCTM(ctx,x,y);
    CGContextRotateCTM(ctx,angle);
    CGContextScaleCTM(ctx,1,-1);
    CGContextSetAlpha(ctx,mark.opacity*.01);
    // Preserve the alpha of every source pixel, including transparent PNGs.
    CGContextSetBlendMode(ctx,kCGBlendModeSourceAtop);
    CGRect box = CGRectMake(-w/2,-h/2,w,h);
    if (repeated) CGContextDrawTiledImage(ctx,box,image);
    else CGContextDrawImage(ctx,box,image);
    CGContextRestoreGState(ctx);
}

// Normalize a single local still on a worker. Discard both the original data
// provider and its metadata before retaining a logo in history.
static id rswLoadLogo(NSURL *url) {
    CGImageRef input = NULL;
    uint64_t budget = 16000000;
    if (rsToolLoadStill(url,(ToolLimits){1,budget,8192},&budget,&input)) return nil;
    size_t w = CGImageGetWidth(input), h = CGImageGetHeight(input);
    double scale = MIN(1.,512./MAX(w,h));
    ToolSize size = {MAX(1,lround(w*scale)), MAX(1,lround(h*scale))};
    CGContextRef ctx = newBitmap(size);
    @try {
        if (!ctx) return nil;
        CGRect box = CGRectMake(0,0,size.width,size.height);
        CGContextClearRect(ctx,box);
        CGContextSetInterpolationQuality(ctx,kCGInterpolationHigh);
        CGContextDrawImage(ctx,box,input);
        return rswHasInk(ctx) ? CFBridgingRelease(CGBitmapContextCreateImage(ctx)) : nil;
    } @finally {
        if (ctx) CGContextRelease(ctx);
        CGImageRelease(input);
    }
}

@interface RSWPreviewView : NSView
@property(nonatomic) CGSize size;
@property(nonatomic,copy) RSWPreview render;
@property(nonatomic,strong) RSWatermark *mark;
@end

@implementation RSWPreviewView
- (BOOL)isFlipped { return YES; }
- (void)drawRect:(NSRect)dirty {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    [[NSColor colorWithWhite:.15 alpha:1] setFill];
    NSRectFill(self.bounds);
    if (!_render || _size.width <= 0 || _size.height <= 0) return;
    CGFloat scale = MIN(self.bounds.size.width/_size.width,self.bounds.size.height/_size.height);
    CGRect box = CGRectMake((self.bounds.size.width-scale*_size.width)/2,
                            (self.bounds.size.height-scale*_size.height)/2,
                            scale*_size.width,scale*_size.height);
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx,box);
    CGContextTranslateCTM(ctx,box.origin.x,box.origin.y);
    CGContextScaleCTM(ctx,scale,scale);
    CGContextBeginTransparencyLayer(ctx,NULL);
    _render(ctx,_mark);
    CGContextEndTransparencyLayer(ctx);
    CGContextRestoreGState(ctx);
}
@end

static BOOL rswInteger(NSString *text, NSInteger *value) {
    NSScanner *scanner = [NSScanner scannerWithString:text];
    return [scanner scanInteger:value] && scanner.isAtEnd;
}
static BOOL rswRGB(NSString *text, uint32_t *value) {
    if ([text hasPrefix:@"#"]) text = [text substringFromIndex:1];
    NSCharacterSet *hex = [NSCharacterSet characterSetWithCharactersInString:@"0123456789abcdefABCDEF"];
    if (text.length != 6 || [text rangeOfCharacterFromSet:hex.invertedSet].location != NSNotFound) return NO;
    unsigned int rgb;
    if (![[NSScanner scannerWithString:text] scanHexInt:&rgb]) return NO;
    *value = rgb;
    return YES;
}

@interface RSWDialog : NSObject <NSWindowDelegate,NSTextFieldDelegate>
- (void)open:(NSWindow *)parent size:(CGSize)size initial:(RSWatermark *)initial
        draw:(RSWPreview)render finish:(RSWCompletion)finish;
@end

static RSWDialog *rswActive;
@implementation RSWDialog {
    NSPanel *_panel;
    RSWPreviewView *_preview;
    NSTextField *_text, *_rgb, *_message, *_gapLabel, *_sizeLabel;
    NSPopUpButton *_kind, *_placement, *_colors;
    NSArray<NSString *> *_codes;
    NSButton *_logoButton, *_apply;
    NSMutableArray<NSTextField *> *_numbers;
    NSMutableArray<NSSlider *> *_sliders;
    id _logo;
    RSWatermark *_initial;
    BOOL _loading, _closing;
    RSWCompletion _completion;
}
- (void)finish:(BOOL)applied mark:(RSWatermark *)result {
    if (_closing || self != rswActive || _panel.attachedSheet) return;
    __attribute__((objc_precise_lifetime)) RSWDialog *dialog = self;
    _closing = YES;
    RSWCompletion done = _completion;
    _completion = nil;
    _preview.render = nil;
    _panel.delegate = nil;
    if (_panel.sheetParent) [_panel.sheetParent endSheet:_panel];
    else [_panel close];
    if (rswActive == dialog) rswActive = nil;
    done(applied,result);
}
- (void)cancel:(id)sender { [self finish:NO mark:nil]; }
- (void)clearMark:(id)sender { [self finish:YES mark:nil]; }
- (BOOL)windowShouldClose:(NSWindow *)sender {
    [self cancel:nil];
    return NO;
}
- (void)update:(id)sender {
    if (_closing) return;
    BOOL logo = _kind.indexOfSelectedItem == 1;
    _text.hidden = logo;
    _logoButton.hidden = !logo;
    _logoButton.title = _logo ? @"更换本地标志图片…" : @"选择本地标志图片…";
    _logoButton.enabled = !_loading;
    _kind.enabled = !_loading;
    _colors.enabled = _rgb.enabled = !logo;
    _sizeLabel.stringValue = logo ? @"最长边 px" : @"字号 px";
    _sliders[0].maxValue = logo ? 512 : 256;
    NSInteger placement = _placement.indexOfSelectedItem;
    _gapLabel.stringValue = placement == RSWTile ? @"间距 px" : @"边距 px";
    _numbers[3].enabled = _sliders[3].enabled = placement != RSWCenter;
    if (placement == RSWCenter) _numbers[3].integerValue = _sliders[3].integerValue;
    if (sender == _colors && _colors.indexOfSelectedItem > 0)
        _rgb.stringValue = _codes[(NSUInteger)_colors.indexOfSelectedItem-1];
    if (sender == _rgb) [_colors selectItemAtIndex:0];
    if (sender == _kind) _numbers[0].integerValue = logo ? 128 : 28;
    NSInteger values[4] = {0};
    BOOL valid = YES;
    for (NSUInteger i=0; i<4; ++i) {
        NSSlider *slider = _sliders[i];
        NSTextField *field = _numbers[i];
        if (sender == slider) field.integerValue = lround(slider.doubleValue);
        if (!rswInteger(field.stringValue,&values[i]) ||
            values[i] < slider.minValue || values[i] > slider.maxValue) valid = NO;
        else slider.integerValue = values[i];
    }
    uint32_t color = 0x808080;
    NSString *error = nil;
    if (_loading) error = @"正在读取本地图片…";
    else if (logo && !_logo) error = @"请选择一张不超过 1600 万像素的本地静态图片。";
    else if (!logo && !rswRGB(_rgb.stringValue,&color)) error = @"颜色请使用六位十六进制，例如 #E15B43。";
    else if (!valid) error = logo ? @"最长边 1–512，不透明度 1–100，角度 ±180，间距 0–512。" :
                                     @"字号 1–256，不透明度 1–100，角度 ±180，间距 0–512。";
    RSWatermark *mark = nil;
    if (!error && _initial && _initial.placement == placement &&
        _initial.size == values[0] && _initial.opacity == values[1] &&
        _initial.angle == values[2] && _initial.gap == values[3] &&
        (logo ? _initial.logo == _logo : (_initial.rgb == color && [_initial.text isEqual:_text.stringValue]))) {
        mark = _initial;
    } else if (!error) {
        @try {
            mark = rswMake(logo ? nil : _text.stringValue,logo ? _logo : nil,color,
                           values[0],values[1],values[2],values[3],(RSWPlacement)placement);
        } @catch (NSException *e) {}
        if (!mark) error = @"请输入可见的单行文字，过长时请缩短内容或调小字号。";
    }
    _preview.mark = mark;
    _preview.needsDisplay = YES;
    _apply.enabled = mark != nil;
    _message.stringValue = error ?: (placement == RSWTile ?
        @"水印会随画面裁切，不能用于隐私遮挡。" : @"单个水印会自动缩小以适应画面。");
    _message.textColor = error ? NSColor.systemRedColor : NSColor.secondaryLabelColor;
}
- (void)controlTextDidChange:(NSNotification *)notification { [self update:notification.object]; }
- (void)apply:(id)sender {
    if ([_panel.firstResponder isKindOfClass:NSTextView.class] &&
        [(NSTextView *)_panel.firstResponder hasMarkedText]) return;
    [self update:nil];
    if (_preview.mark) [self finish:YES mark:_preview.mark];
}
- (void)pickLogo:(id)sender {
    if (_loading || _panel.attachedSheet) return;
    NSOpenPanel *picker = [NSOpenPanel openPanel];
    picker.allowedContentTypes = @[UTTypePNG,UTTypeJPEG,UTTypeTIFF,UTTypeHEIC,UTTypeWebP];
    picker.resolvesAliases = NO;
    picker.allowsMultipleSelection = NO;
    picker.message = @"选择本地静态图片，建议使用透明 PNG。";
    [picker beginSheetModalForWindow:_panel completionHandler:^(NSModalResponse response) {
        if (response != NSModalResponseOK || self != rswActive) return;
        NSURL *url = picker.URL;
        self->_loading = YES;
        [self update:nil];
        static dispatch_once_t once;
        static dispatch_queue_t queue;
        dispatch_once(&once, ^{ queue = dispatch_queue_create("cc.alinko.eaclip.watermark",DISPATCH_QUEUE_SERIAL); });
        dispatch_async(queue, ^{
            @autoreleasepool {
                id normalized = nil;
                @try { normalized = rswLoadLogo(url); } @catch (NSException *e) {}
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (self != rswActive || self->_closing) return;
                    self->_loading = NO;
                    self->_logo = normalized;
                    [self update:nil];
                    if (!normalized) self->_message.stringValue = @"无法读取标志。请检查本机文件、尺寸或透明度。";
                });
            }
        });
    }];
}
- (NSTextField *)label:(NSString *)title frame:(NSRect)frame {
    NSTextField *label = [NSTextField labelWithString:title];
    label.frame = frame;
    [_panel.contentView addSubview:label];
    return label;
}
- (NSTextField *)field:(NSString *)value frame:(NSRect)frame {
    NSTextField *field = [NSTextField textFieldWithString:value];
    field.frame = frame;
    field.delegate = self;
    field.usesSingleLineMode = YES;
    [_panel.contentView addSubview:field];
    return field;
}
- (NSPopUpButton *)picker:(NSArray *)labels frame:(NSRect)frame {
    NSPopUpButton *box = [[NSPopUpButton alloc] initWithFrame:frame pullsDown:NO];
    [box addItemsWithTitles:labels];
    box.target = self;
    box.action = @selector(update:);
    [_panel.contentView addSubview:box];
    return box;
}
- (NSButton *)button:(NSString *)title action:(SEL)action frame:(NSRect)frame {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = frame;
    [_panel.contentView addSubview:button];
    return button;
}
- (void)open:(NSWindow *)parent size:(CGSize)size initial:(RSWatermark *)initial
        draw:(RSWPreview)render finish:(RSWCompletion)finish {
    _completion = [finish copy];
    _initial = initial;
    _panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,696,356)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable backing:NSBackingStoreBuffered defer:NO];
    _panel.delegate = self;
    _panel.restorable = NO;
    _panel.releasedWhenClosed = NO;
    _panel.hidesOnDeactivate = NO;
    _panel.title = parent ? @"水印" : @"批量导出 · 水印";
    _preview = [[RSWPreviewView alloc] initWithFrame:NSMakeRect(18,76,282,260)];
    _preview.size = size;
    _preview.render = render;
    [_panel.contentView addSubview:_preview];
    [self label:parent ? @"选区预览" : @"首张预览 · 应用到整批图片" frame:NSMakeRect(18,51,280,21)];
    _kind = [self picker:@[@"文字",@"图片"] frame:NSMakeRect(316,307,95,30)];
    _text = [self field:initial.text ?: @"仅供预览" frame:NSMakeRect(418,310,260,24)];
    _text.placeholderString = @"输入水印文字";
    _logoButton = [self button:@"" action:@selector(pickLogo:) frame:NSMakeRect(416,306,264,32)];
    _logo = initial.logo;
    [_kind selectItemAtIndex:_logo ? 1 : 0];
    [self label:@"颜色" frame:NSMakeRect(320,273,84,20)];
    _colors = [self picker:@[@"自定",@"白色",@"黑色",@"灰色",@"红色",@"蓝色",@"绿色",@"橙色"]
                     frame:NSMakeRect(416,269,118,28)];
    _codes = @[@"#FFFFFF",@"#000000",@"#808080",@"#D63440",@"#3075CE",@"#07834D",@"#EF8320"];
    _rgb = [self field:[NSString stringWithFormat:@"#%06X",initial ? initial.rgb : 0x808080u]
                  frame:NSMakeRect(541,271,137,24)];
    [self label:@"位置" frame:NSMakeRect(320,235,84,20)];
    _placement = [self picker:@[@"平铺",@"居中",@"左上角",@"右上角",@"左下角",@"右下角"]
                        frame:NSMakeRect(416,231,264,28)];
    [_placement selectItemAtIndex:initial ? initial.placement : RSWTile];
    _sliders = [NSMutableArray array];
    _numbers = [NSMutableArray array];
    NSArray *names = @[@"字号 px",@"不透明度 %",@"角度 °",@"间距 px"];
    NSInteger mins[] = {1,1,-180,0}, maxs[] = {512,100,180,512};
    NSInteger values[] = {initial ? initial.size : 28, initial ? initial.opacity : 30,
                          initial ? initial.angle : -30, initial ? initial.gap : 96};
    for (NSInteger i=0; i<4; ++i) {
        CGFloat y = 195-37*i;
        NSTextField *label = [self label:names[i] frame:NSMakeRect(320,y,91,21)];
        if (i == 0) _sizeLabel = label;
        if (i == 3) _gapLabel = label;
        NSSlider *slider = [NSSlider sliderWithValue:values[i] minValue:mins[i] maxValue:maxs[i]
                                             target:self action:@selector(update:)];
        slider.continuous = YES;
        slider.frame = NSMakeRect(416,y-1,182,24);
        [_panel.contentView addSubview:slider];
        [_sliders addObject:slider];
        [_numbers addObject:[self field:@(values[i]).stringValue frame:NSMakeRect(610,y-1,68,24)]];
    }
    _message = [self label:@"" frame:NSMakeRect(320,50,362,27)];
    _message.font = [NSFont systemFontOfSize:12];
    _message.lineBreakMode = NSLineBreakByWordWrapping;
    if (initial) [self button:@"移除水印" action:@selector(clearMark:) frame:NSMakeRect(12,9,112,32)];
    [self button:@"取消" action:@selector(cancel:) frame:NSMakeRect(482,9,90,32)].keyEquivalent = @"\033";
    _apply = [self button:parent ? @"应用" : @"导出整批" action:@selector(apply:) frame:NSMakeRect(574,9,112,32)];
    _apply.keyEquivalent = @"\r";
    if (!_logo) _panel.initialFirstResponder = _text;
    [self update:nil];
    if (parent) [parent beginSheet:_panel completionHandler:nil];
    else {
        [_panel center];
        [NSApp activateIgnoringOtherApps:YES];
        [_panel makeKeyAndOrderFront:nil];
    }
}
@end

BOOL rswEdit(NSWindow *parent, CGSize size, RSWatermark *initial,
             RSWPreview draw, RSWCompletion finish) {
    if (!NSThread.isMainThread || rswActive || parent.attachedSheet || !draw || !finish ||
        !(size.width > 0 && size.height > 0)) return NO;
    @try {
        rswActive = [RSWDialog new];
        [rswActive open:parent size:size initial:initial draw:draw finish:finish];
        return YES;
    } @catch (NSException *e) { rswActive = nil; return NO; }
}
