#pragma once

// Private to macos_editor.m. Width and radius are in source pixels. Keep the
// glyph anchor fixed when toggling an effect on a previously placed label.
enum { RSEOutlineMax = 12, RSEBackgroundRadiusMax = 50 };

static RSETextDecoration rseDecoration(RSEMark *mark) {
    RSETextDecoration d = mark.decoration;
    if (!d.width && !d.outline && !d.background)
        return (RSETextDecoration){NO,NO,3,85,4,0xffffff,0xffffff};
    return d;
}

static BOOL rseValidDecoration(RSETextDecoration d) {
    return d.width >= 1 && d.width <= RSEOutlineMax && d.alpha <= 100 &&
        d.radius <= RSEBackgroundRadiusMax && d.outlineRGB <= 0xffffff && d.backgroundRGB <= 0xffffff;
}

static BOOL rseSameDecoration(RSEMark *a, RSEMark *b) {
    RSETextDecoration left = rseDecoration(a), right = rseDecoration(b);
    return left.outline == right.outline && left.background == right.background && left.width == right.width &&
        left.alpha == right.alpha && left.radius == right.radius && left.outlineRGB == right.outlineRGB &&
        left.backgroundRGB == right.backgroundRGB && rseMarkOpacity(a) == rseMarkOpacity(b);
}

static CGRect rseTextBackground(CGPoint anchor, CGSize size) {
    return CGRectInset((CGRect){anchor,size},-4,-4);
}

static NSBezierPath *rseTextPath(CGRect box, CGFloat radius) {
    radius = MIN(radius,MIN(box.size.width,box.size.height)/2);
    return [NSBezierPath bezierPathWithRoundedRect:box xRadius:radius yRadius:radius];
}

static CGRect rseTextBounds(RSEMark *mark) {
    RSETextDecoration d = rseDecoration(mark);
    CGFloat pad = MAX(d.outline ? d.width : 0,d.background && d.alpha ? 4 : 0);
    // Decorative fonts can extend beyond the typographic advance. Use the
    // same conservative box for painting, cover checks, handles and export.
    if (mark.fontFamily) pad += ceil(rseFontSize(mark)*.25);
    else if (mark.underline || mark.strike) pad += 1;
    return CGRectInset((CGRect){mark.start,rseTextLayout(mark,nil)},-pad,-pad);
}

static void rseDrawText(RSEMark *mark, CGPoint origin) {
    RSETextDecoration d = rseDecoration(mark);
    if (mark.fontFamily || mark.underline || mark.strike)
        NSRectClip(CGRectOffset(rseTextBounds(mark),origin.x-mark.start.x,origin.y-mark.start.y));
    if (d.background && d.alpha) {
        CGRect box = rseTextBackground(origin,rseTextLayout(mark,nil));
        [[rseRGBColour(d.backgroundRGB) colorWithAlphaComponent:d.alpha/100.] setFill];
        [rseTextPath(box,d.radius) fill];
    }
    if (d.outline) {
        // AppKit measures stroke width as a percentage of the em. Draw all
        // strokes first, then restore the foreground, including narrow glyphs.
        NSMutableDictionary *ink = [rseLabelStyle(mark) mutableCopy];
        ink[NSStrokeWidthAttributeName] = @(200.*d.width/rseFontSize(mark));
        ink[NSStrokeColorAttributeName] = rseRGBColour(d.outlineRGB);
        rseTextLayout(mark,^(NSString *line, NSDictionary *style, CGRect rect) {
            [line drawAtPoint:NSMakePoint(origin.x+rect.origin.x,origin.y+rect.origin.y) withAttributes:ink];
        });
    }
    rseTextLayout(mark,^(NSString *line, NSDictionary *style, CGRect rect) {
        [line drawAtPoint:NSMakePoint(origin.x+rect.origin.x,origin.y+rect.origin.y) withAttributes:style];
    });
}

// Keep custom colours inline. A system colour panel would outlive the draft
// and compete with the text field for keyboard focus during composition.
@interface RSETextStyleRow : NSView <NSTextFieldDelegate>
@property BOOL outline;
@property(strong) NSButton *toggle;
@property(strong) NSArray<NSButton *> *swatches;
@property(strong) NSTextField *hex, *amount;
@property(strong) NSSlider *slider;
@property(copy) void (^changed)(void);
- (instancetype)initWithStyle:(RSETextDecoration)d outline:(BOOL)outline y:(CGFloat)y;
- (BOOL)readInto:(RSETextDecoration *)style;
@end

@implementation RSETextStyleRow
- (instancetype)initWithStyle:(RSETextDecoration)d outline:(BOOL)outline y:(CGFloat)y {
    self = [super initWithFrame:NSMakeRect(16,y,448,28)];
    if (!self) return nil;
    _outline = outline;
    NSString *title = outline ? rseBarText(@"描边",@"Outline") : rseBarText(@"底色",@"Background");
    _toggle = [NSButton checkboxWithTitle:title target:self action:@selector(adjust:)];
    _toggle.frame = NSMakeRect(0,2,100,24);
    _toggle.state = (outline ? d.outline : d.background) ? NSControlStateValueOn : NSControlStateValueOff;
    [self addSubview:_toggle];
    NSArray<NSNumber *> *colours = outline ? @[@0xffffff,@0x161b22,@0xff4b5c,@0xffd34d] :
                                             @[@0xffffff,@0x161b22,@0xffd34d,@0x5796ff];
    NSMutableArray *buttons = [NSMutableArray array];
    for (NSUInteger i=0; i<colours.count; i++) {
        uint32_t rgb = colours[i].unsignedIntValue;
        NSImage *chip = [NSImage imageWithSize:NSMakeSize(22,22) flipped:NO drawingHandler:^BOOL(NSRect bounds) {
            NSBezierPath *tile = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(bounds,3,3) xRadius:4 yRadius:4];
            [rseRGBColour(rgb) setFill];
            [tile fill];
            [NSColor.separatorColor setStroke];
            [tile stroke];
            return YES;
        }];
        NSButton *button = [NSButton buttonWithImage:chip target:self action:@selector(preset:)];
        button.bordered = NO;
        button.tag = rgb;
        button.frame = NSMakeRect(101+i*24,2,24,24);
        button.toolTip = button.accessibilityLabel = [NSString stringWithFormat:@"%@  #%06X",title,rgb];
        [self addSubview:button];
        [buttons addObject:button];
    }
    _swatches = buttons.copy;
    _hex = [NSTextField textFieldWithString:[NSString stringWithFormat:@"#%06X",outline ? d.outlineRGB : d.backgroundRGB]];
    _hex.frame = NSMakeRect(202,2,82,24);
    _hex.font = [NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular];
    _hex.usesSingleLineMode = YES;
    _hex.delegate = self;
    _hex.placeholderString = @"#RRGGBB";
    _hex.accessibilityLabel = [title stringByAppendingString:@" HEX"];
    _hex.toolTip = rseBarText(@"自定义颜色，可输入 #RGB 或 #RRGGBB",@"Custom color · Enter #RGB or #RRGGBB");
    [self addSubview:_hex];
    _slider = [NSSlider sliderWithValue:outline ? d.width : d.alpha minValue:outline ? 1 : 0
                              maxValue:outline ? RSEOutlineMax : 100 target:self action:@selector(adjust:)];
    _slider.continuous = YES;
    _slider.frame = NSMakeRect(292,2,106,24);
    _slider.toolTip = _slider.accessibilityLabel = outline ? rseBarText(@"描边宽度（像素）",@"Outline width in pixels") :
        rseBarText(@"底色不透明度",@"Background opacity");
    [self addSubview:_slider];
    _amount = [NSTextField labelWithString:@""];
    _amount.alignment = NSTextAlignmentRight;
    _amount.frame = NSMakeRect(399,4,49,19);
    [self addSubview:_amount];
    return self;
}
- (void)adjust:(id)sender {
    if (sender != _toggle) _toggle.state = NSControlStateValueOn;
    if (_changed) _changed();
}
- (void)preset:(NSButton *)sender {
    if (![_swatches containsObject:sender]) return;
    if (_hex.currentEditor && ![self.window makeFirstResponder:nil]) return;
    _hex.stringValue = [NSString stringWithFormat:@"#%06X",(unsigned)sender.tag];
    [self adjust:sender];
}
- (void)controlTextDidChange:(NSNotification *)note { [self adjust:_hex]; }
- (BOOL)readInto:(RSETextDecoration *)style {
    BOOL enabled = _toggle.state == NSControlStateValueOn;
    NSUInteger amount = (NSUInteger)lround(_slider.doubleValue);
    _amount.stringValue = [NSString stringWithFormat:_outline ? @"%lu px" : @"%lu%%",(unsigned long)amount];
    NSTextView *editor = (NSTextView *)_hex.currentEditor;
    uint32_t rgb = _outline ? style->outlineRGB : style->backgroundRGB;
    BOOL valid = !editor.hasMarkedText && rseParseColour(editor.string ?: _hex.stringValue,&rgb);
    _hex.textColor = valid || !enabled ? NSColor.textColor : NSColor.systemRedColor;
    if (_outline) {
        style->outline = enabled;
        style->outlineRGB = rgb;
        style->width = amount;
    } else {
        style->background = enabled;
        style->backgroundRGB = rgb;
        style->alpha = amount;
    }
    for (NSButton *chip in _swatches)
        chip.alphaValue = !enabled || !valid || chip.tag == rgb ? 1 : .65;
    return valid || !enabled;
}
@end
