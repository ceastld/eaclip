// A single bounded glyph or logo tile, shared between preview and export.
// No clipboard, persistent defaults, original image paths or full-size overlay.
#import "macos_watermark.h"
#import "macos_image_adjust.h"
#import "macos_language.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <math.h>

@interface RSWatermark ()
@property(nonatomic,copy,readwrite) NSString *text;
@property(nonatomic,strong,readwrite) id logo;
@property(nonatomic,strong) id tile;
@property(nonatomic,readwrite) NSInteger size, opacity, angle, gap;
@property(nonatomic,readwrite) uint32_t rgb;
@property(nonatomic,readwrite) RSWPlacement placement;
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

extern size_t rustshot_watermark_line(const uint16_t *,size_t,uint16_t *,size_t);

NSString *rswLine(NSString *text) {
    enum { RSWLineLimit = 4096 };
    if (![text isKindOfClass:NSString.class] || text.length > RSWLineLimit) return nil;
    NSUInteger count = text.length;
    if (!count) return @"";
    unichar input[RSWLineLimit], output[RSWLineLimit];
    [text getCharacters:input range:NSMakeRange(0,count)];
    size_t length = rustshot_watermark_line(input,count,output,count);
    if (length > count) return nil;
    return [NSString stringWithCharacters:output length:length];
}

static RSWatermark *rswTile(NSString *text, id logo, uint32_t rgb, NSInteger size, NSInteger opacity,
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

RSWatermark *rswMake(NSString *text, id logo, uint32_t rgb, NSInteger size, NSInteger opacity,
                     NSInteger angle, NSInteger gap, RSWPlacement placement) {
    if (text && (logo || !NSThread.isMainThread)) return nil;
    return rswTile(text ? rswLine(text) : nil,logo,rgb,size,opacity,angle,gap,placement);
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

// Candidate confirmation can unmark the field editor before AppKit sends
// the panel's default button action. Remember the start of that key event.
@interface RSWPanel : NSPanel
@property(nonatomic) BOOL candidateKey;
@property(nonatomic,readonly) BOOL composing;
@end
@implementation RSWPanel
- (BOOL)composing {
    return _candidateKey || ([self.firstResponder isKindOfClass:NSTextView.class] &&
        [(NSTextView *)self.firstResponder hasMarkedText]);
}
- (void)sendEvent:(NSEvent *)event {
    BOOL previous = _candidateKey;
    if (event.type == NSEventTypeKeyDown && self.composing) _candidateKey = YES;
    @try { [super sendEvent:event]; }
    @finally { _candidateKey = previous; }
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if (self.composing && (event.keyCode == 36 || event.keyCode == 76 || event.keyCode == 53)) return NO;
    return [super performKeyEquivalent:event];
}
@end

static void rswPickerTitles(NSPopUpButton *picker, NSArray<NSString *> *titles) {
    if (!picker.numberOfItems) [picker addItemsWithTitles:titles];
    else {
        for (NSUInteger i=0; i<titles.count; ++i) [picker itemAtIndex:i].title = titles[i];
        [picker synchronizeTitleAndSelectedItem];
    }
}

@interface RSWDialog : NSObject <NSWindowDelegate,NSTextFieldDelegate>
- (void)open:(NSWindow *)parent size:(CGSize)size initial:(RSWatermark *)initial
        draw:(RSWPreview)render finish:(RSWCompletion)finish;
@end

static RSWDialog *rswActive;
@implementation RSWDialog {
    RSWPanel *_panel;
    RSWPreviewView *_preview;
    NSTextField *_text, *_rgb, *_message, *_previewTitle, *_colorLabel, *_positionLabel;
    NSPopUpButton *_kind, *_placement, *_colors;
    NSArray<NSString *> *_codes;
    NSButton *_logoButton, *_apply, *_cancel, *_remove;
    __weak NSOpenPanel *_picker;
    NSMutableArray<NSTextField *> *_numbers, *_labels;
    NSMutableArray<NSSlider *> *_sliders;
    id _logo;
    RSWatermark *_initial;
    BOOL _loading, _closing, _batch, _chinese, _readFailure;
    RSWCompletion _completion;
}
- (void)finish:(BOOL)applied mark:(RSWatermark *)result {
    if (_closing || self != rswActive || _panel.attachedSheet || _panel.composing) return;
    __attribute__((objc_precise_lifetime)) RSWDialog *dialog = self;
    _closing = YES;
    [NSNotificationCenter.defaultCenter removeObserver:self name:RSUILanguageDidChange object:nil];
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
    BOOL zh = _chinese;
    BOOL logo = _kind.indexOfSelectedItem == 1;
    _text.hidden = logo;
    _logoButton.hidden = !logo;
    _logoButton.title = _logo ? (zh ? @"更换本地标志图片…" : @"Change logo image…")
                              : (zh ? @"选择本地标志图片…" : @"Choose logo image…");
    _logoButton.accessibilityLabel = _logoButton.title;
    _logoButton.enabled = !_loading;
    _kind.enabled = !_loading;
    _colors.enabled = _rgb.enabled = !logo;
    _labels[0].stringValue = logo ? (zh ? @"最长边 (px)" : @"Long side (px)") : (zh ? @"字号 (px)" : @"Font size (px)");
    _sliders[0].maxValue = logo ? 512 : 256;
    NSInteger placement = _placement.indexOfSelectedItem;
    _labels[3].stringValue = placement == RSWTile ? (zh ? @"间距 (px)" : @"Spacing (px)") :
                                                  (zh ? @"边距 (px)" : @"Margin (px)");
    for (NSUInteger i=0; i<_labels.count; ++i) {
        _numbers[i].accessibilityLabel = _labels[i].stringValue;
        _sliders[i].accessibilityLabel = _labels[i].stringValue;
    }
    _numbers[3].enabled = _sliders[3].enabled = placement != RSWCenter;
    if (placement == RSWCenter) _numbers[3].integerValue = _sliders[3].integerValue;
    if (sender == _colors && _colors.indexOfSelectedItem > 0)
        _rgb.stringValue = _codes[(NSUInteger)_colors.indexOfSelectedItem-1];
    if (sender == _rgb) [_colors selectItemAtIndex:0];
    if (sender == _kind) _numbers[0].integerValue = logo ? 128 : 28;
    NSInteger values[4] = {0};
    NSString *error = nil;
    for (NSUInteger i=0; i<_numbers.count; ++i) {
        NSSlider *slider = _sliders[i];
        NSTextField *field = _numbers[i];
        if (sender == slider) field.integerValue = lround(slider.doubleValue);
        if (rswInteger(field.stringValue,&values[i]) &&
            values[i] >= slider.minValue && values[i] <= slider.maxValue) {
            slider.integerValue = values[i];
        } else if (!error) {
            error = [NSString stringWithFormat:zh ? @"%@ 请输入 %g 到 %g 之间的整数。" :
                @"%@ must be a whole number from %g to %g.",
                _labels[i].stringValue,slider.minValue,slider.maxValue];
        }
    }
    uint32_t color = 0x808080;
    NSString *line = logo ? nil : rswLine(_text.stringValue);
    if (_loading) error = zh ? @"正在读取本地图片…" : @"Loading image…";
    else if (logo && _readFailure) error = zh ? @"无法读取标志。请检查本机文件、尺寸或透明度。" :
        @"Cannot load the logo. Check the local file, dimensions and transparency.";
    else if (logo && !_logo) error = zh ? @"请选择一张不超过 1600 万像素的本地静态图片。" :
        @"Choose a local still image up to 16 megapixels.";
    else if (!logo && !rswRGB(_rgb.stringValue,&color)) error = zh ?
        @"颜色请使用六位十六进制，例如 #E15B43。" : @"Use a six-digit hex color such as #E15B43.";
    RSWatermark *mark = nil;
    if (!error && _initial && _initial.placement == placement &&
        _initial.size == values[0] && _initial.opacity == values[1] &&
        _initial.angle == values[2] && _initial.gap == values[3] &&
        (logo ? _initial.logo == _logo : (_initial.rgb == color && [_initial.text isEqual:line]))) {
        mark = _initial;
    } else if (!error) {
        @try {
            mark = rswTile(line,logo ? _logo : nil,color,values[0],values[1],values[2],values[3],
                           (RSWPlacement)placement);
        } @catch (NSException *e) {}
        if (!mark) error = logo ? (zh ? @"无法绘制标志。请更换图片或调小尺寸。" :
            @"Cannot draw the logo. Choose another image or reduce the size.") :
            (zh ? @"请输入可见的单行文字，过长时请缩短内容或调小字号。" :
            @"Enter visible text on one line. Try shorter text or a smaller font.");
    }
    _preview.mark = mark;
    _preview.needsDisplay = YES;
    _apply.enabled = mark != nil;
    _message.stringValue = error ?: (placement == RSWTile ?
        (zh ? @"水印会随画面裁切，不能用于隐私遮挡。" : @"Tiles are cropped at the edges. Watermarks cannot hide private content.") :
        (zh ? @"单个水印会自动缩小以适应画面。" : @"The watermark shrinks to fit the image."));
    _message.textColor = error ? NSColor.systemRedColor : NSColor.secondaryLabelColor;
}
- (void)controlTextDidChange:(NSNotification *)notification {
    [self update:notification.object];
}
- (void)controlTextDidEndEditing:(NSNotification *)notification {
    if (_closing || notification.object != _text) return;
    NSString *line = rswLine(_text.stringValue);
    if (line && ![line isEqual:_text.stringValue]) _text.stringValue = line;
}
- (void)apply:(id)sender {
    if (_panel.composing) return;
    [self update:nil];
    if (_preview.mark) [self finish:YES mark:_preview.mark];
}
- (NSString *)logoPrompt {
    return _chinese ? @"选择本地静态图片，建议使用透明 PNG。" :
        @"Choose a local still image. A transparent PNG works best.";
}
- (void)pickLogo:(id)sender {
    if (_closing || _loading || _panel.attachedSheet || _panel.composing) return;
    NSOpenPanel *picker = [NSOpenPanel openPanel];
    picker.allowedContentTypes = @[UTTypePNG,UTTypeJPEG,UTTypeTIFF,UTTypeHEIC,UTTypeWebP];
    picker.resolvesAliases = NO;
    picker.allowsMultipleSelection = NO;
    _picker = picker;
    picker.message = self.logoPrompt;
    [picker beginSheetModalForWindow:_panel completionHandler:^(NSModalResponse response) {
        self->_picker = nil;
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
                    self->_readFailure = !normalized;
                    self->_logo = normalized;
                    [self update:nil];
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
- (NSPopUpButton *)picker:(NSRect)frame {
    NSPopUpButton *box = [[NSPopUpButton alloc] initWithFrame:frame pullsDown:NO];
    box.target = self;
    box.action = @selector(update:);
    [_panel.contentView addSubview:box];
    return box;
}
- (NSButton *)button:(SEL)action frame:(NSRect)frame {
    NSButton *button = [NSButton buttonWithTitle:@"" target:self action:action];
    button.frame = frame;
    [_panel.contentView addSubview:button];
    return button;
}

// Do not replace field editors, selected items, or any user input when the
// application switches languages while a sheet or file picker is open.
- (void)localize:(BOOL)zh {
    _chinese = zh;
    _panel.title = _batch ? (zh ? @"批量导出 · 水印" : @"Batch export · Watermark") :
                            (zh ? @"水印" : @"Watermark");
    _previewTitle.stringValue = _batch ? (zh ? @"首张预览 · 应用到整批图片" : @"First image · Applies to the entire batch") :
                                        (zh ? @"选区预览" : @"Selection preview");
    _preview.accessibilityLabel = _previewTitle.stringValue;
    _kind.accessibilityLabel = zh ? @"水印类型" : @"Watermark type";
    rswPickerTitles(_kind,zh ? @[@"文字",@"图片"] : @[@"Text",@"Image"]);
    _text.accessibilityLabel = zh ? @"水印文字" : @"Watermark text";
    _text.placeholderString = zh ? @"输入水印文字" : @"Enter watermark text";
    _picker.message = self.logoPrompt;
    _colorLabel.stringValue = zh ? @"颜色" : @"Color";
    _colors.accessibilityLabel = zh ? @"预设颜色" : @"Preset color";
    _rgb.accessibilityLabel = zh ? @"十六进制颜色" : @"Hex color";
    rswPickerTitles(_colors,zh ? @[@"自定",@"白色",@"黑色",@"灰色",@"红色",@"蓝色",@"绿色",@"橙色"] :
        @[@"Custom",@"White",@"Black",@"Gray",@"Red",@"Blue",@"Green",@"Orange"]);
    _positionLabel.stringValue = zh ? @"位置" : @"Placement";
    _placement.accessibilityLabel = _positionLabel.stringValue;
    rswPickerTitles(_placement,zh ? @[@"平铺",@"居中",@"左上角",@"右上角",@"左下角",@"右下角"] :
        @[@"Tile",@"Center",@"Top left",@"Top right",@"Bottom left",@"Bottom right"]);
    _labels[1].stringValue = zh ? @"不透明度 (%)" : @"Opacity (%)";
    _labels[2].stringValue = zh ? @"角度 (°)" : @"Angle (°)";
    _remove.title = zh ? @"移除水印" : @"Remove watermark";
    _cancel.title = zh ? @"取消" : @"Cancel";
    _apply.title = _batch ? (zh ? @"导出整批" : @"Export all") : (zh ? @"应用" : @"Apply");
    _remove.accessibilityLabel = _remove.title;
    _cancel.accessibilityLabel = _cancel.title;
    _apply.accessibilityLabel = _apply.title;
}
- (void)languageChanged:(NSNotification *)notification {
    if (_closing) return;
    [self localize:rsUIIsChinese()];
    [self update:nil];
}
- (void)prepareBatch:(BOOL)batch size:(CGSize)size initial:(RSWatermark *)initial
                draw:(RSWPreview)render finish:(RSWCompletion)finish {
    _completion = [finish copy];
    _initial = initial;
    _batch = batch;
    _panel = [[RSWPanel alloc] initWithContentRect:NSMakeRect(0,0,696,378)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable backing:NSBackingStoreBuffered defer:NO];
    _panel.delegate = self;
    _panel.restorable = NO;
    _panel.releasedWhenClosed = NO;
    _panel.hidesOnDeactivate = NO;
    _preview = [[RSWPreviewView alloc] initWithFrame:NSMakeRect(18,78,282,280)];
    _preview.size = size;
    _preview.render = render;
    [_panel.contentView addSubview:_preview];
    _previewTitle = [self label:@"" frame:NSMakeRect(18,53,282,21)];
    _kind = [self picker:NSMakeRect(316,329,95,30)];
    _text = [self field:initial.text ?: (rsUIIsChinese() ? @"仅供预览" : @"Preview only")
                 frame:NSMakeRect(418,332,260,24)];
    _logoButton = [self button:@selector(pickLogo:) frame:NSMakeRect(416,328,264,32)];
    _logo = initial.logo;
    _colorLabel = [self label:@"" frame:NSMakeRect(320,295,92,20)];
    _colors = [self picker:NSMakeRect(416,291,118,28)];
    _codes = @[@"#FFFFFF",@"#000000",@"#808080",@"#D63440",@"#3075CE",@"#07834D",@"#EF8320"];
    _rgb = [self field:[NSString stringWithFormat:@"#%06X",initial ? initial.rgb : 0x808080u]
                  frame:NSMakeRect(541,293,137,24)];
    _positionLabel = [self label:@"" frame:NSMakeRect(320,257,92,20)];
    _placement = [self picker:NSMakeRect(416,253,264,28)];
    _sliders = [NSMutableArray array];
    _numbers = [NSMutableArray array];
    _labels = [NSMutableArray array];
    NSInteger mins[] = {1,1,-180,0}, maxs[] = {512,100,180,512};
    NSInteger values[] = {initial ? initial.size : 28, initial ? initial.opacity : 30,
                          initial ? initial.angle : -30, initial ? initial.gap : 96};
    for (NSInteger i=0; i<4; ++i) {
        CGFloat y = 217-37*i;
        [_labels addObject:[self label:@"" frame:NSMakeRect(320,y,101,21)]];
        NSSlider *slider = [NSSlider sliderWithValue:values[i] minValue:mins[i] maxValue:maxs[i]
                                             target:self action:@selector(update:)];
        slider.continuous = YES;
        slider.frame = NSMakeRect(425,y-1,173,24);
        [_panel.contentView addSubview:slider];
        [_sliders addObject:slider];
        [_numbers addObject:[self field:@(values[i]).stringValue frame:NSMakeRect(610,y-1,68,24)]];
    }
    _message = [NSTextField wrappingLabelWithString:@""];
    _message.frame = NSMakeRect(320,53,362,39);
    _message.font = [NSFont systemFontOfSize:12];
    [_panel.contentView addSubview:_message];
    if (initial) _remove = [self button:@selector(clearMark:) frame:NSMakeRect(12,9,182,32)];
    _cancel = [self button:@selector(cancel:) frame:NSMakeRect(470,9,96,32)];
    _cancel.keyEquivalent = @"\033";
    _apply = [self button:@selector(apply:) frame:NSMakeRect(570,9,116,32)];
    _apply.keyEquivalent = @"\r";
    [self localize:rsUIIsChinese()];
    [_kind selectItemAtIndex:_logo ? 1 : 0];
    [_placement selectItemAtIndex:initial ? initial.placement : RSWTile];
    if (!_logo) _panel.initialFirstResponder = _text;
    [self update:nil];
}
- (void)open:(NSWindow *)parent size:(CGSize)size initial:(RSWatermark *)initial
        draw:(RSWPreview)render finish:(RSWCompletion)finish {
    [self prepareBatch:parent == nil size:size initial:initial draw:render finish:finish];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(languageChanged:)
        name:RSUILanguageDidChange object:nil];
    if (parent) [parent beginSheet:_panel completionHandler:nil];
    else {
        [_panel center];
        [NSApp activateIgnoringOtherApps:YES];
        [_panel makeKeyAndOrderFront:nil];
    }
}

#ifdef RUSTSHOT_SMOKE
// Only offscreen views and in-memory input. A sheet and a standalone batch
// share the same controls and approval path.
- (int)smokeBatch:(BOOL)batch {
    __block int finishes = 0;
    __block RSWatermark *result = nil;
    RSWatermark *mark = rswMake(@"测试\r\nproof",nil,0x123456,27,31,-12,36,RSWBottomRight);
    if (!mark || ![mark.text isEqual:@"测试 proof"]) return 4041;
    [self prepareBatch:batch size:CGSizeMake(360,240) initial:batch ? nil : mark
        draw:^(CGContextRef ctx, RSWatermark *draft) { (void)ctx; (void)draft; }
        finish:^(BOOL applied, RSWatermark *out) { ++finishes; if (applied) result = out; }];
    if (_panel.visible || !_apply.enabled || (!batch && _preview.mark != mark)) return 4042;
    if (batch && (_preview.mark.size != 28 || _preview.mark.opacity != 30 ||
        _preview.mark.angle != -30 || _preview.mark.gap != 96 ||
        _preview.mark.rgb != 0x808080 || _preview.mark.placement != RSWTile)) return 4043;
    NSString *draft = _text.stringValue;
    for (NSNumber *language in @[@NO,@YES,@NO]) {
        BOOL zh = language.boolValue;
        [self localize:zh];
        [self update:nil];
        if (![_text.stringValue isEqual:draft] || !_apply.enabled || (!batch && _preview.mark != mark) ||
            ![_text.accessibilityLabel isEqual:zh ? @"水印文字" : @"Watermark text"] ||
            ![_apply.title isEqual:batch ? (zh ? @"导出整批" : @"Export all") : (zh ? @"应用" : @"Apply")] ||
            ![_placement.titleOfSelectedItem isEqual:batch ? (zh ? @"平铺" : @"Tile") :
                (zh ? @"右下角" : @"Bottom right")]) return 4044;
        if (!batch && ![_remove.title isEqual:zh ? @"移除水印" : @"Remove watermark"]) return 4045;
        for (NSUInteger i=0; i<_numbers.count; ++i) {
            if (!_labels[i].stringValue.length ||
                ![_numbers[i].accessibilityLabel isEqual:_labels[i].stringValue] ||
                ![_sliders[i].accessibilityLabel isEqual:_labels[i].stringValue]) return 4046;
        }
        for (NSView *view in _panel.contentView.subviews) {
            if (view.hidden || (![view isKindOfClass:NSControl.class] && view != _preview)) continue;
            if (!NSContainsRect(_panel.contentView.bounds,view.frame)) return 4047;
            for (NSView *other in _panel.contentView.subviews) {
                if (!other.hidden && other != view && [other isKindOfClass:NSControl.class] &&
                    NSIntersectsRect(view.frame,other.frame)) return 4048;
            }
        }
    }
    [_kind selectItemAtIndex:1];
    [self update:_kind];
    if (_apply.enabled || _logoButton.hidden || !_text.hidden || _rgb.enabled ||
        ![_message.stringValue containsString:@"16 megapixels"] || _numbers[0].integerValue != 128) return 4049;
    [_kind selectItemAtIndex:0];
    [self update:_kind];
    [_placement selectItemAtIndex:RSWCenter];
    [self update:_placement];
    if (_numbers[3].enabled || _sliders[3].enabled || !_apply.enabled) return 4050;
    _numbers[1].stringValue = @"101";
    [self update:_numbers[1]];
    if (_apply.enabled || ![_message.stringValue containsString:@"Opacity"]) return 4051;
    _numbers[1].stringValue = @"42";
    _text.stringValue = @"新稿 🦀";
    [self update:_text];
    _panel.candidateKey = YES;
    [self apply:nil];
    [self cancel:nil];
    [self clearMark:nil];
    [self windowShouldClose:_panel];
    if (finishes || rswActive != self || _closing) return 4052;
    _panel.candidateKey = NO;
    [self apply:nil];
    [self cancel:nil];
    if (finishes != 1 || ![result.text isEqual:@"新稿 🦀"] || result.opacity != 42 ||
        result.placement != RSWCenter || rswActive) return 4053;
    return 0;
}
#endif
@end

#ifdef RUSTSHOT_SMOKE
int rswFormSmoke(void) {
    if (!NSThread.isMainThread || rswActive) return 4040;
    NSString *longText = [@"" stringByPaddingToLength:4097 withString:@"x" startingAtIndex:0];
    if (rswLine(longText) || ![rswLine(@"") isEqual:@""] ||
        ![rswLine(@"A\t中\r\n🦀") isEqual:@"A 中 🦀"]) return 4054;
    for (NSNumber *batch in @[@NO,@YES]) {
        @try {
            RSWDialog *dialog = [RSWDialog new];
            rswActive = dialog;
            int code = [dialog smokeBatch:batch.boolValue];
            if (code) return code;
        } @finally { rswActive = nil; }
    }
    return 0;
}
#endif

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
