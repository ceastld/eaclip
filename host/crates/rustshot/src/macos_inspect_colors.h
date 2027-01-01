#pragma once

// Private to macos_image_inspect.m. The inspector owns every swatch and
// disposes of them with the source images. No global palette or defaults.
enum { InspectMaxSamples = 8 };
extern size_t rustshot_inspect_colors(const uint8_t *,size_t,size_t,uint32_t,uint8_t *,size_t);

static NSString *inspectColorText(NSArray<NSString *> *colors, NSInteger format) {
    if (!colors.count || colors.count > InspectMaxSamples || format < 0 || format > 3) return nil;
    for (NSString *value in colors) if (!value.length || value.length > 256) return nil;
    NSData *input = [[colors componentsJoinedByString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding];
    if (!input.length) return nil;
    uint8_t result[512];
    size_t length = rustshot_inspect_colors(input.bytes,input.length,colors.count,
                                             (uint32_t)format,result,sizeof(result));
    return length && length <= sizeof(result) ?
        [[NSString alloc] initWithBytes:result length:length encoding:NSUTF8StringEncoding] : nil;
}

static NSString *inspectFormat(NSString *color, NSInteger format) {
    return color.length ? inspectColorText(@[color],format) : nil;
}

@interface RSInspectSwatch : NSButton
@property(nonatomic,copy) NSString *hex;
@property(nonatomic,strong) NSColor *ink;
- (void)showHex:(NSString *)hex format:(NSInteger)format;
@end

@implementation RSInspectSwatch
- (void)showHex:(NSString *)hex format:(NSInteger)format {
    _hex = hex;
    _ink = nil;
    // The sampler supplies canonical sRGB #RRGGBB or #RRGGBBAA.
    if (hex.length == 7 || hex.length == 9) {
        unsigned int rgba = 0;
        if ([[NSScanner scannerWithString:[hex substringFromIndex:1]] scanHexInt:&rgba]) {
            if (hex.length == 7) rgba = (rgba << 8) | 255;
            _ink = [NSColor colorWithSRGBRed:(rgba>>24)/255. green:((rgba>>16)&255)/255.
                                       blue:((rgba>>8)&255)/255. alpha:(rgba&255)/255.];
        }
    }
    self.enabled = _ink != nil;
    self.toolTip = inspectFormat(hex,format);
    [self setAccessibilityLabel:self.toolTip ?: inspectText(@"空色样",@"Empty sample")];
    self.needsDisplay = YES;
}
- (void)drawRect:(NSRect)dirty {
    NSRect box = NSInsetRect(self.bounds,1,1);
    NSBezierPath *edge = [NSBezierPath bezierPathWithRoundedRect:box xRadius:4 yRadius:4];
    if (_ink) {
        [NSGraphicsContext saveGraphicsState];
        [edge addClip];
        [NSColor.whiteColor setFill];
        NSRectFill(box);
        [[NSColor colorWithWhite:.16 alpha:1] setFill];
        NSRectFill(NSMakeRect(NSMidX(box),NSMinY(box),NSWidth(box)/2,NSHeight(box)));
        [_ink setFill];
        [edge fill];
        [NSGraphicsContext restoreGraphicsState];
    }
    BOOL pressed = [self.cell isHighlighted];
    [(pressed ? NSColor.controlAccentColor : NSColor.separatorColor) setStroke];
    edge.lineWidth = pressed ? 2 : 1;
    [edge stroke];
}
@end

@interface RSInspectSamples : NSView
@property(nonatomic,strong) NSTextField *input, *countLabel;
@property(nonatomic,strong) NSButton *allButton, *clearButton, *convert;
@property(nonatomic,copy) NSArray<RSInspectSwatch *> *chips;
@property(nonatomic,strong) NSMutableArray<NSString *> *samples;
- (instancetype)initWithFrame:(NSRect)frame owner:(RSInspectView *)owner;
- (void)refreshFormat:(NSInteger)format;
- (void)remember:(NSString *)hex format:(NSInteger)format;
@end

@implementation RSInspectSamples
- (instancetype)initWithFrame:(NSRect)frame owner:(RSInspectView *)owner {
    if (!(self = [super initWithFrame:frame])) return nil;
    self.autoresizingMask = NSViewWidthSizable | NSViewMaxYMargin;
    _samples = [NSMutableArray arrayWithCapacity:InspectMaxSamples];
    _countLabel = [NSTextField labelWithString:@""];
    _countLabel.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightRegular];
    _countLabel.frame = NSMakeRect(14,8,80,19);
    [self addSubview:_countLabel];
    NSMutableArray *chips = [NSMutableArray arrayWithCapacity:InspectMaxSamples];
    for (NSInteger i=0; i<InspectMaxSamples; ++i) {
        RSInspectSwatch *chip = [[RSInspectSwatch alloc] initWithFrame:NSMakeRect(95+i*27,5,24,24)];
        chip.title = @"";
        chip.bordered = NO;
        chip.target = owner;
        chip.action = @selector(useSample:);
        [chips addObject:chip];
        [self addSubview:chip];
    }
    _chips = chips;
    _allButton = [NSButton buttonWithTitle:@"" target:owner action:@selector(copySamples:)];
    _allButton.frame = NSMakeRect(313,3,86,28);
    [self addSubview:_allButton];
    _clearButton = [NSButton buttonWithTitle:@"" target:owner action:@selector(clearSamples:)];
    _clearButton.frame = NSMakeRect(399,3,65,28);
    [self addSubview:_clearButton];
    _input = [NSTextField textFieldWithString:@""];
    _input.frame = NSMakeRect(472,5,NSWidth(frame)-570,24);
    _input.autoresizingMask = NSViewWidthSizable;
    _input.usesSingleLineMode = YES;
    _input.delegate = owner;
    _input.target = owner;
    _input.action = @selector(convertColor:);
    [self addSubview:_input];
    _convert = [NSButton buttonWithTitle:@"" target:owner action:@selector(convertColor:)];
    _convert.frame = NSMakeRect(NSWidth(frame)-94,3,86,28);
    _convert.autoresizingMask = NSViewMinXMargin;
    [self addSubview:_convert];
    return self;
}
- (void)refreshFormat:(NSInteger)format {
    _countLabel.stringValue = [NSString stringWithFormat:inspectText(@"留样 %lu/8",@"Samples %lu/8"),
                               (unsigned long)_samples.count];
    _allButton.title = inspectText(@"复制全部",@"Copy All");
    _allButton.toolTip = inspectText(@"按取色顺序复制，每行一个色值。",@"Copy in sampling order, one color per line.");
    _clearButton.title = inspectText(@"清空",@"Clear");
    _clearButton.enabled = _allButton.enabled = _samples.count != 0;
    _input.placeholderString = @"HEX / RGB / HSL / HSV";
    _input.toolTip = inspectText(@"输入色值并按回车转换。支持透明度，例如 #3366FF80。",
        @"Enter a color and press Return to convert. Alpha is supported, e.g. #3366FF80.");
    [_input setAccessibilityLabel:inspectText(@"要转换的色值",@"Color to convert")];
    _convert.title = inspectText(@"转换",@"Convert");
    for (NSUInteger i=0; i<_chips.count; ++i) {
        // Newest on the left, just like the Windows inspector's newest row.
        NSString *hex = i < _samples.count ? _samples[_samples.count-i-1] : nil;
        [_chips[i] showHex:hex format:format];
    }
}
- (void)remember:(NSString *)hex format:(NSInteger)format {
    if (!hex.length) return;
    if (_samples.count == InspectMaxSamples) [_samples removeObjectAtIndex:0];
    [_samples addObject:hex];
    [self refreshFormat:format];
}
@end
