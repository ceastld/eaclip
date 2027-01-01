#pragma once

// Keep the editor's colour and opacity independent. A sampled colour and the
// preset cycle must not reset the opacity of a stroke or of a whole selection.
static BOOL rseHighlighter(RSETool tool) {
    return tool == RSEHighlight || tool == RSEHighlightBox;
}

enum { RSEBlendLegacy, RSEBlendMultiply, RSEBlendAlpha, RSEBlendInitial };
typedef struct { uint32_t multiply, rgb, percent; float alpha; } RSEBlendStyle;
extern RSEBlendStyle rustshot_highlighter_style(uint32_t mode);
enum { RSEStrokeFreehand, RSEStrokeLine, RSEStrokeLocked };
extern uint32_t rustshot_highlighter_gesture(uint32_t shape, bool shift);
typedef BOOL (^RSEBlendCommit)(NSInteger tag);

static uint32_t rseBlendMode(NSDictionary *style) {
    if (style) return [style[@"blend"] unsignedIntValue];
    return rustshot_highlighter_style(RSEBlendInitial).multiply ? RSEBlendMultiply : RSEBlendAlpha;
}

static NSUInteger rseMarkOpacity(RSEMark *mark) {
    if (rseProtected(mark)) return 100;
    if (mark.opacity) return MIN(100,mark.opacity.unsignedIntegerValue);
    return rseHighlighter(mark.tool) ? rustshot_highlighter_style(mark.blend).percent : 100;
}

static NSColor *rseRGBColour(uint32_t rgb) {
    return [NSColor colorWithSRGBRed:((rgb>>16)&255)/255. green:((rgb>>8)&255)/255.
        blue:(rgb&255)/255. alpha:1];
}

static uint32_t rseColourRGB(NSColor *colour) {
    NSColor *c = [colour colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    return (uint32_t)lround(MAX(0,MIN(1,c.redComponent))*255)<<16 |
           (uint32_t)lround(MAX(0,MIN(1,c.greenComponent))*255)<<8 |
           (uint32_t)lround(MAX(0,MIN(1,c.blueComponent))*255);
}

typedef struct { uint32_t count; float swatch, row, field; } RSEInkMetrics;
extern RSEInkMetrics rustshot_ink_metrics(void);

// In a full strip this is the ninth, custom swatch. In a compact strip
// it shows the active RGB with a disclosure arrow, including legacy colours.
@interface RSEInkButton : RSEBarButton
@property BOOL collapsed, customRGB;
@end

@implementation RSEInkButton
- (void)drawRect:(NSRect)dirty {
    NSRect bounds = self.bounds;
    BOOL hot = self.enabled && (self.hovered || [self.cell isHighlighted] || (self.collapsed && self.selectedTool));
    if (self.collapsed || hot) {
        [rseBarColour(self,self.collapsed ? (hot ? RSETrackHover : RSETrack) : RSEHover) setFill];
        [[NSBezierPath bezierPathWithRoundedRect:bounds xRadius:6 yRadius:6] fill];
    }
    if (self.collapsed) {
        NSBezierPath *dot = [NSBezierPath bezierPathWithOvalInRect:NSMakeRect(NSWidth(bounds) < 40 ? 3 : 6,5,18,18)];
        [self.swatch setFill]; [dot fill];
        [rseBarColour(self,RSEBorder) setStroke]; [dot stroke];
        if (self.title.length && NSWidth(bounds) >= 76) {
            NSDictionary *attrs = @{NSFontAttributeName:[NSFont systemFontOfSize:12],
                                     NSForegroundColorAttributeName:rseBarColour(self,RSEForeground)};
            NSSize size = [self.title sizeWithAttributes:attrs];
            [self.title drawAtPoint:NSMakePoint(NSWidth(bounds)-19-size.width,floor((28-size.height)/2))
                     withAttributes:attrs];
        }
        rseDrawIcon(rseSharedIcon(@(RSEBarAngleCaret)),NSMakeRect(NSWidth(bounds)-15,9,9,9),
            rseBarColour(self,RSEMuted));
        return;
    }
    NSPoint center = NSMakePoint(NSMidX(bounds),NSMidY(bounds));
    const uint32_t stops[] = {0,2,3,4,5,6,0};
    for (int i=0;i<6;i++) {
        NSColor *a = rseRGBColour(rustshot_property_colour(stops[i]));
        NSColor *b = rseRGBColour(rustshot_property_colour(stops[i+1]));
        for (int j=0;j<7;j++) {
            CGFloat angle = (7*i+j)*360./42-90;
            NSBezierPath *slice = [NSBezierPath bezierPath];
            [slice moveToPoint:center];
            [slice appendBezierPathWithArcWithCenter:center radius:9 startAngle:angle-.72 endAngle:angle+360./42+.72];
            [[a blendedColorWithFraction:j/7. ofColor:b] setFill];
            [slice fill];
        }
    }
    [rseBarColour(self,RSEBackground) setFill];
    [[NSBezierPath bezierPathWithOvalInRect:rseDab(center,self.customRGB || self.selectedTool ? 15 : 10)] fill];
    if (self.customRGB || self.selectedTool) {
        [self.swatch setFill];
        [[NSBezierPath bezierPathWithOvalInRect:rseDab(center,12)] fill];
        [rseBarColour(self,RSEAccent) setStroke];
        [[NSBezierPath bezierPathWithOvalInRect:rseDab(center,24)] stroke];
    }
}
@end

static BOOL rseParseColour(NSString *text, uint32_t *out) {
    if (text.length > 64) return NO;
    NSString *digits = [text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if ([digits hasPrefix:@"#"]) digits = [digits substringFromIndex:1];
    if (digits.length != 3 && digits.length != 6) return NO;
    uint32_t rgb = 0;
    for (NSUInteger i=0; i<digits.length; ++i) {
        unichar c = [digits characterAtIndex:i];
        unsigned n;
        if (c >= '0' && c <= '9') n = c-'0';
        else if (c >= 'a' && c <= 'f') n = c-'a'+10;
        else if (c >= 'A' && c <= 'F') n = c-'A'+10;
        else return NO;
        rgb = digits.length == 3 ? (rgb<<8) | n*17 : (rgb<<4) | n;
    }
    *out = rgb;
    return YES;
}

// HSV is calculated on sRGB components, independently of the display profile.
static NSColor *rseHSVColour(CGFloat hue, CGFloat s, CGFloat v) {
    CGFloat h = fmod(hue,360.)/60., chroma = v*s, low = v-chroma;
    CGFloat x = chroma*(1-fabs(fmod(h,2.)-1)) + low;
    CGFloat components[][3] = {{v,x,low},{x,v,low},{low,v,x},{low,x,v},{x,low,v},{v,low,x}};
    CGFloat *rgb = components[(NSUInteger)h%6];
    return [NSColor colorWithSRGBRed:rgb[0] green:rgb[1] blue:rgb[2] alpha:1];
}

// Left click still cycles presets. The chevron and secondary click go to the
// same sheet as the keyboard shortcut without introducing another toolbar slot.
@interface RSEColourButton : NSButton
@property(copy) void (^customize)(void);
@end
@implementation RSEColourButton
- (void)drawRect:(NSRect)dirty {
    [super drawRect:dirty];
    if (self.enabled) [@"▾" drawAtPoint:NSMakePoint(NSWidth(self.bounds)-9,self.isFlipped ? 0 : NSHeight(self.bounds)-12)
        withAttributes:@{NSFontAttributeName:[NSFont boldSystemFontOfSize:10],NSForegroundColorAttributeName:NSColor.whiteColor}];
}
- (void)mouseDown:(NSEvent *)event {
    if ((event.modifierFlags & NSEventModifierFlagControl) ||
        [self convertPoint:event.locationInWindow fromView:nil].x >= NSWidth(self.bounds)-11)
        [self rightMouseDown:event];
    else [super mouseDown:event];
}
- (void)rightMouseDown:(NSEvent *)event {
    if (self.enabled && self.customize) self.customize();
}
@end

// A private sheet never shares the sampled colour with NSColorPanel, system
// swatches or preferences. Its preview draws only synthetic checkerboard data.
@interface RSEColourForm : NSView <NSTextFieldDelegate>
@property(strong) NSSlider *hue, *saturation, *value, *opacity;
@property(strong) NSArray<NSTextField *> *values;
@property(strong) NSTextField *hex, *notice;
@property(strong) NSButton *applyButton;
@property uint32_t originalRGB, rgb;
@property NSUInteger originalOpacity;
@property BOOL dragging, colourEdited, opacityEdited;
- (instancetype)initWithColour:(NSColor *)colour opacity:(NSUInteger)opacity cover:(BOOL)cover;
@end

@implementation RSEColourForm
- (NSTextField *)label:(NSString *)text frame:(NSRect)frame {
    NSTextField *field = [NSTextField labelWithString:text];
    field.font = [NSFont systemFontOfSize:12];
    field.frame = frame;
    [self addSubview:field];
    return field;
}
- (instancetype)initWithColour:(NSColor *)colour opacity:(NSUInteger)opacity cover:(BOOL)cover {
    if (!(self = [super initWithFrame:NSMakeRect(0,0,372,368)])) return nil;
    _originalRGB = rseColourRGB(colour);
    _originalOpacity = cover ? 100 : MIN(100,opacity);
    NSArray *titles = @[rseBarText(@"色相",@"Hue"),rseBarText(@"饱和度",@"Saturation"),
        rseBarText(@"明度",@"Brightness"),rseBarText(@"不透明度",@"Opacity")];
    NSMutableArray *labels = [NSMutableArray array];
    NSMutableArray<NSSlider *> *sliders = [NSMutableArray array];
    for (NSUInteger i=0; i<4; ++i) {
        CGFloat y = 206-29*i;
        [self label:titles[i] frame:NSMakeRect(18,y,82,18)];
        NSSlider *slider = [NSSlider sliderWithValue:0 minValue:0 maxValue:(i ? 100 : 360)
            target:self action:@selector(slide:)];
        slider.continuous = YES;
        slider.accessibilityLabel = titles[i];
        slider.frame = NSMakeRect(102,y-2,200,23);
        [self addSubview:slider];
        [sliders addObject:slider];
        NSTextField *value = [self label:@"" frame:NSMakeRect(304,y,50,18)];
        value.alignment = NSTextAlignmentRight;
        [labels addObject:value];
    }
    _hue = sliders[0]; _saturation = sliders[1]; _value = sliders[2]; _opacity = sliders[3];
    _values = labels;
    _opacity.enabled = !cover;
    [self label:rseBarText(@"原色",@"Original") frame:NSMakeRect(272,333,82,18)];
    [self label:rseBarText(@"新颜色",@"New") frame:NSMakeRect(272,273,82,18)];
    [self label:@"HEX" frame:NSMakeRect(18,78,38,20)];
    _hex = [[NSTextField alloc] initWithFrame:NSMakeRect(56,76,96,24)];
    _hex.font = [NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular];
    _hex.placeholderString = @"#RRGGBB";
    _hex.accessibilityLabel = @"HEX";
    _hex.delegate = self;
    [self addSubview:_hex];
    NSArray<NSNumber *> *presets = @[@35,@65,@100];
    for (NSUInteger i=0; i<presets.count; ++i) {
        NSButton *preset = [NSButton buttonWithTitle:[presets[i].stringValue stringByAppendingString:@"%"]
            target:self action:@selector(preset:)];
        preset.tag = presets[i].integerValue;
        preset.frame = NSMakeRect(162+i*65,73,63,29);
        preset.enabled = !cover;
        [self addSubview:preset];
    }
    _notice = [self label:@"" frame:NSMakeRect(18,50,336,18)];
    NSButton *reset = [NSButton buttonWithTitle:rseBarText(@"恢复原色",@"Reset") target:self action:@selector(reset:)];
    reset.frame = NSMakeRect(10,10,104,32);
    NSButton *cancel = [NSButton buttonWithTitle:rseBarText(@"取消",@"Cancel") target:self action:@selector(cancelOperation:)];
    cancel.frame = NSMakeRect(174,10,90,32);
    cancel.keyEquivalent = @"\033";
    _applyButton = [NSButton buttonWithTitle:rseBarText(@"应用",@"Apply") target:self action:@selector(accept:)];
    _applyButton.frame = NSMakeRect(268,10,94,32);
    _applyButton.keyEquivalent = @"\r";
    [self addSubview:reset];
    [self addSubview:cancel];
    [self addSubview:_applyButton];
    [self reset:nil];
    return self;
}
- (void)setRGBComponents:(uint32_t)rgb {
    self.rgb = rgb;
    CGFloat h = 0, s = 0, v = 0;
    [rseRGBColour(rgb) getHue:&h saturation:&s brightness:&v alpha:NULL];
    // Preserve hue in greys so dragging saturation back up restores it.
    if (s > 0 && v > 0) self.hue.doubleValue = h*360;
    self.saturation.doubleValue = s*100;
    self.value.doubleValue = v*100;
}
- (void)refresh:(BOOL)writeHex {
    if (writeHex) self.hex.stringValue = [NSString stringWithFormat:@"#%06X",self.rgb];
    uint32_t test = 0;
    BOOL valid = rseParseColour(self.hex.stringValue,&test) && test == self.rgb;
    self.applyButton.enabled = valid;
    self.notice.textColor = valid ? NSColor.secondaryLabelColor : NSColor.systemRedColor;
    self.notice.stringValue = !valid ? rseBarText(@"请输入 #RGB 或 #RRGGBB",@"Enter #RGB or #RRGGBB.") :
        !self.opacity.enabled ? rseBarText(@"实心遮盖始终完全不透明。",@"Solid covers always stay fully opaque.") : @"";
    self.values[0].stringValue = [NSString stringWithFormat:@"%.0f°",self.hue.doubleValue];
    self.values[1].stringValue = [NSString stringWithFormat:@"%.0f%%",self.saturation.doubleValue];
    self.values[2].stringValue = [NSString stringWithFormat:@"%.0f%%",self.value.doubleValue];
    self.values[3].stringValue = [NSString stringWithFormat:@"%.0f%%",self.opacity.doubleValue];
    self.needsDisplay = YES;
}
- (void)reset:(id)sender {
    self.dragging = self.colourEdited = self.opacityEdited = NO;
    self.hue.doubleValue = 0;
    [self setRGBComponents:self.originalRGB];
    self.opacity.integerValue = self.originalOpacity;
    [self refresh:YES];
}
- (void)controlTextDidChange:(NSNotification *)note {
    if ([(NSTextView *)self.hex.currentEditor hasMarkedText]) { self.applyButton.enabled = NO; return; }
    uint32_t rgb;
    if (rseParseColour(self.hex.stringValue,&rgb)) {
        [self setRGBComponents:rgb];
        self.colourEdited = YES;
    }
    [self refresh:NO];
}
- (void)slide:(NSSlider *)sender {
    if (sender == self.opacity) {
        if (!self.opacity.enabled) return;
        self.opacity.doubleValue = round(self.opacity.doubleValue);
        self.opacityEdited = YES;
        [self refresh:NO];
    } else {
        self.colourEdited = YES;
        self.rgb = rseColourRGB(rseHSVColour(self.hue.doubleValue,self.saturation.doubleValue/100,self.value.doubleValue/100));
        [self refresh:YES];
    }
}
- (void)preset:(NSButton *)sender {
    if (!self.opacity.enabled) return;
    self.opacity.integerValue = sender.tag;
    [self slide:self.opacity];
}
- (void)accept:(id)sender {
    if ([(NSTextView *)self.hex.currentEditor hasMarkedText] || !self.applyButton.enabled) return;
    uint32_t rgb;
    if (!rseParseColour(self.hex.stringValue,&rgb) || rgb != self.rgb) return;
    [self.window.sheetParent endSheet:self.window returnCode:NSModalResponseOK];
}
- (void)cancelOperation:(id)sender {
    [self.window.sheetParent endSheet:self.window returnCode:NSModalResponseCancel];
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)editor doCommandBySelector:(SEL)action {
    if (editor.hasMarkedText) return NO;
    if (action == @selector(cancelOperation:)) [self cancelOperation:nil];
    else if (action == @selector(insertNewline:)) [self accept:nil];
    else return NO;
    return YES;
}
- (NSRect)field { return NSMakeRect(18,237,236,112); }
- (void)mouseDown:(NSEvent *)event {
    NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    if (NSPointInRect(point,NSMakeRect(272,297,82,32))) { [self reset:nil]; return; }
    self.dragging = NSPointInRect(point,self.field);
    if (self.dragging) [self mouseDragged:event];
}
- (void)mouseDragged:(NSEvent *)event {
    if (!self.dragging) return;
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    NSRect f = self.field;
    self.saturation.doubleValue = 100*MAX(0,MIN(1,(p.x-NSMinX(f))/NSWidth(f)));
    self.value.doubleValue = 100*MAX(0,MIN(1,(p.y-NSMinY(f))/NSHeight(f)));
    [self slide:self.saturation];
}
- (void)mouseUp:(NSEvent *)event { self.dragging = NO; }
- (void)swatch:(uint32_t)rgb opacity:(NSUInteger)opacity y:(CGFloat)y {
    NSRect rect = NSMakeRect(272,y,80,32);
    [NSColor.whiteColor setFill]; NSRectFill(rect);
    [[NSColor colorWithWhite:.78 alpha:1] setFill];
    for (int row=0; row<4; ++row) for (int col=row%2; col<10; col+=2)
        NSRectFill(NSMakeRect(272+col*8,y+row*8,8,8));
    [[rseRGBColour(rgb) colorWithAlphaComponent:opacity/100.] setFill];
    NSRectFillUsingOperation(rect,NSCompositingOperationSourceOver);
    [NSColor.separatorColor setStroke];
    [NSBezierPath strokeRect:rect];
}
- (void)drawRect:(NSRect)dirty {
    NSRect f = self.field;
    NSGradient *s = [[NSGradient alloc] initWithStartingColor:NSColor.whiteColor
        endingColor:rseHSVColour(self.hue.doubleValue,1,1)];
    [s drawInRect:f angle:0];
    NSGradient *v = [[NSGradient alloc] initWithStartingColor:NSColor.blackColor
        endingColor:[NSColor.blackColor colorWithAlphaComponent:0]];
    [v drawInRect:f angle:90];
    NSPoint p = NSMakePoint(NSMinX(f)+self.saturation.doubleValue*NSWidth(f)/100,
        NSMinY(f)+self.value.doubleValue*NSHeight(f)/100);
    NSBezierPath *ring = [NSBezierPath bezierPathWithOvalInRect:NSMakeRect(p.x-5,p.y-5,10,10)];
    [NSColor.blackColor setStroke]; ring.lineWidth = 3; [ring stroke];
    [NSColor.whiteColor setStroke]; ring.lineWidth = 1.5; [ring stroke];
    [self swatch:self.originalRGB opacity:self.originalOpacity y:297];
    [self swatch:self.rgb opacity:self.opacity.integerValue y:237];
}
@end
