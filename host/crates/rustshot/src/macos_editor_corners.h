// Local TL, TR, BR, BL in source pixels, before placement or rotation.
// Zero is the legacy, square and linked style.
typedef struct { float values[4]; uint32_t independent; } RSEBoxCorners;
typedef struct { uint32_t cubic; float control[4], end[2]; } RSECornerSegment;
extern size_t rustshot_corner_path(const RSEBoxCorners *, float,float,float,float, RSECornerSegment [12]);
extern bool rustshot_corner_handles(const RSEBoxCorners *, float,float,float,float,float, float [8]);
extern bool rustshot_corner_drag(RSEBoxCorners *,size_t,float,float,float,float);
extern bool rustshot_corner_apply(RSEBoxCorners *,const RSEBoxCorners *,uint32_t,float);
extern float rustshot_corner_controls(size_t,bool,char [16]);

static BOOL rseValidCorners(RSEBoxCorners c) {
    if (c.independent > 1) return NO;
    for (int i=0;i<4;i++) if (!isfinite(c.values[i]) || c.values[i] < 0 ||
        (!c.independent && c.values[i] != c.values[0])) return NO;
    return YES;
}
// Highlighter rectangles share the same path and local handles as
// ordinary boxes. Their single radius always moves all four corners.
static BOOL rseCornerTool(RSETool tool) {
    return tool == RSEBox || tool == RSEHighlightBox;
}
static RSEBoxCorners rseLinkedCorners(float radius) {
    return (RSEBoxCorners){{radius,radius,radius,radius},0};
}
static BOOL rseValidShapeCorners(RSETool tool, RSEBoxCorners c) {
    return rseCornerTool(tool) && rseValidCorners(c) &&
        (tool != RSEHighlightBox || (!c.independent && c.values[0] <= 65535));
}
static BOOL rseSameCorners(RSEBoxCorners a, RSEBoxCorners b) {
    if (a.independent != b.independent) return NO;
    for (int i=0;i<4;i++) if (a.values[i] != b.values[i]) return NO;
    return YES;
}
static CGPathRef rseCreateBox(CGRect box, RSEBoxCorners c) {
    if (!(c.values[0] || c.values[1] || c.values[2] || c.values[3]))
        return CGPathCreateWithRect(box,NULL);
    RSECornerSegment segments[12];
    size_t n = rustshot_corner_path(&c,box.origin.x,box.origin.y,box.size.width,box.size.height,segments);
    if (!n || n>12) return CGPathCreateWithRect(box,NULL);
    CGMutablePathRef path = CGPathCreateMutable();
    CGPathMoveToPoint(path,NULL,segments[n-1].end[0],segments[n-1].end[1]);
    for (size_t i=0;i<n;i++) {
        RSECornerSegment s = segments[i];
        if (s.cubic) CGPathAddCurveToPoint(path,NULL,s.control[0],s.control[1],s.control[2],s.control[3],
                                            s.end[0],s.end[1]);
        else CGPathAddLineToPoint(path,NULL,s.end[0],s.end[1]);
    }
    CGPathCloseSubpath(path);
    return path;
}

// This draft contains numbers only. No screenshot, external image or document
// pointer is kept in the sheet. Blank mixed entries mean keep each object's value.
@interface RSECornerForm : NSView <NSTextFieldDelegate>
@property RSEBoxCorners initial, change;
@property uint32_t mixed, mask;
@property CGFloat limit;
@property BOOL independent, modeChanged;
@property NSInteger active;
@property(strong) NSMutableArray<NSString *> *inputs;
@property(strong) NSSegmentedControl *segments;
@property(strong) NSButton *link, *applyButton;
@property(strong) NSTextField *value, *notice;
@property(strong) NSSlider *slider;
@property(copy) NSString *title;
- (instancetype)initWithCorners:(RSEBoxCorners)c mixed:(uint32_t)mixed limit:(CGFloat)limit count:(NSUInteger)count;
- (BOOL)updateDraft;
- (void)showField;
@end

@implementation RSECornerForm
- (BOOL)isFlipped { return YES; }
- (instancetype)initWithCorners:(RSEBoxCorners)c mixed:(uint32_t)mixed limit:(CGFloat)limit count:(NSUInteger)count {
    if (!(self = [super initWithFrame:NSMakeRect(0,0,404,344)])) return nil;
    _initial = c;
    _independent = c.independent != 0;
    _mixed = mixed;
    _limit = limit;
    _title = count ? [NSString stringWithFormat:rseBarText(@"矩形圆角 · %lu 个矩形",@"Rectangle corners · %lu selected"),
                                              (unsigned long)count] :
                     rseBarText(@"矩形圆角 · 下一笔",@"Rectangle corners · next shape");
    _inputs = [NSMutableArray array];
    NSMutableArray *labels = [NSMutableArray array];
    BOOL chinese = [rseBarText(@"中",@"en") isEqual:@"中"];
    for (NSInteger i=0;i<4;i++) {
        char text[16] = {0};
        float preset = rustshot_corner_controls(i,chinese,text);
        [labels addObject:[NSString stringWithUTF8String:text]];
        NSString *visible = [NSString stringWithFormat:@"%g",c.values[i]];
        if (visible.floatValue != c.values[i]) visible = [NSString stringWithFormat:@"%.9g",c.values[i]];
        [_inputs addObject:(mixed & (1u<<i)) ? @"" : visible];
        if (preset < 0) continue;
        NSButton *button = [NSButton buttonWithTitle:preset ? [NSString stringWithFormat:@"%g",preset] :
            rseBarText(@"直角",@"Square") target:self action:@selector(preset:)];
        button.tag = (NSInteger)preset;
        button.frame = NSMakeRect(80+i*82,218,80,28);
        [self addSubview:button];
    }
    _segments = [NSSegmentedControl segmentedControlWithLabels:labels
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(choose:)];
    _segments.frame = NSMakeRect(131,141,255,28);
    _segments.accessibilityLabel = rseBarText(@"局部角",@"Local corner");
    _link = [NSButton buttonWithTitle:@"" target:self action:@selector(toggle:)];
    _link.frame = NSMakeRect(16,141,110,28);
    _slider = [NSSlider sliderWithValue:0 minValue:0 maxValue:limit target:self action:@selector(slide:)];
    _slider.continuous = YES;
    _slider.frame = NSMakeRect(18,183,238,22);
    _value = [NSTextField textFieldWithString:@""];
    _value.frame = NSMakeRect(268,182,91,24);
    _value.delegate = self;
    _slider.accessibilityLabel = _value.accessibilityLabel = rseBarText(@"圆角半径",@"Corner radius");
    NSTextField *unit = [NSTextField labelWithString:@"px"];
    unit.frame = NSMakeRect(365,185,24,20);
    _notice = [NSTextField wrappingLabelWithString:@""];
    _notice.font = [NSFont systemFontOfSize:12];
    _notice.alignment = NSTextAlignmentCenter;
    _notice.frame = NSMakeRect(12,254,380,39);
    NSButton *cancel = [NSButton buttonWithTitle:rseBarText(@"取消",@"Cancel") target:self action:@selector(cancelOperation:)];
    cancel.keyEquivalent = @"\033";
    cancel.frame = NSMakeRect(197,300,91,32);
    _applyButton = [NSButton buttonWithTitle:rseBarText(@"应用",@"Apply") target:self action:@selector(accept:)];
    _applyButton.keyEquivalent = @"\r";
    _applyButton.frame = NSMakeRect(290,300,98,32);
    for (NSView *v in @[_link,_segments,_value,_slider,unit,_notice,cancel,_applyButton]) [self addSubview:v];
    [self showField];
    return self;
}
- (BOOL)composing { return [(NSTextView *)self.value.currentEditor hasMarkedText]; }
- (void)showField {
    self.link.title = self.independent ? rseBarText(@"四角联动",@"Link") : rseBarText(@"分离四角",@"Separate");
    self.segments.enabled = self.independent;
    self.segments.selectedSegment = self.independent ? self.active : -1;
    self.value.placeholderString = rseBarText(@"混合",@"Mixed");
    self.value.stringValue = self.inputs[self.active];
    [self updateDraft];
}
- (BOOL)updateDraft {
    RSEBoxCorners change = {0};
    // 2 means preserve the per-object mode when no corner was edited.
    change.independent = self.modeChanged ? self.independent : 2;
    BOOL valid = !self.composing;
    uint32_t mask = 0;
    for (int i=0;i<4;i++) {
        NSString *input = [self.inputs[i] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if (!input.length && (self.mixed & (1u<<i))) continue;
        NSScanner *scanner = [NSScanner scannerWithString:input];
        float radius;
        if (input.length > 20 || ![scanner scanFloat:&radius] || !scanner.isAtEnd ||
            !isfinite(radius) || radius < 0 || radius > self.limit) { valid = NO; break; }
        change.values[i] = radius;
        if ((self.mixed & (1u<<i)) || radius != self.initial.values[i]) mask |= 1u<<i;
    }
    if (mask && !self.independent) change.independent = 0;
    self.change = change;
    self.mask = mask;
    self.applyButton.enabled = valid;
    self.notice.textColor = valid ? NSColor.secondaryLabelColor : NSColor.systemRedColor;
    self.notice.stringValue = !valid ? [NSString stringWithFormat:
        rseBarText(@"请输入 0 到 %g 之间的半径。",@"Enter a radius between 0 and %g."),self.limit] :
        self.mixed ? rseBarText(@"混合值留空会保留每个矩形的原值。预览以首个矩形为例。",
                             @"Leave mixed values blank to keep each radius. Preview shows the first rectangle.") :
        rseBarText(@"按矩形自身方向设置。显示半径以短边的一半为限。",
                   @"Corners rotate with the rectangle. The visible radius is capped at half the shorter side.");
    self.slider.doubleValue = valid && (mask & (1u<<self.active)) ?
        change.values[self.active] : self.initial.values[self.active];
    self.needsDisplay = YES;
    return valid;
}
- (void)store:(NSString *)text {
    for (int i=0;i<4;i++) if (!self.independent || i==self.active) self.inputs[i] = text.copy;
    [self updateDraft];
}
- (void)controlTextDidChange:(NSNotification *)note { [self store:self.value.stringValue]; }
- (void)choose:(NSSegmentedControl *)sender {
    if (!self.independent || self.composing || sender.selectedSegment < 0 || sender.selectedSegment > 3) {
        sender.selectedSegment = self.independent ? self.active : -1;
        return;
    }
    self.active = sender.selectedSegment;
    [self showField];
}
- (void)toggle:(id)sender {
    if (self.composing) return;
    self.independent = !self.independent;
    self.modeChanged = YES;
    if (!self.independent) {
        NSString *active = self.inputs[self.active];
        if (!active.length && (self.mixed & (1u<<self.active))) {
            self.mixed = 15; // Re-link each object's existing TL if no common value was entered.
        }
        for (int i=0;i<4;i++) self.inputs[i] = active;
    }
    [self showField];
}
- (void)slide:(NSSlider *)sender {
    if (self.composing) return;
    self.value.stringValue = [NSString stringWithFormat:@"%.9g",MIN(self.limit,round(sender.doubleValue*10)/10.)];
    [self store:self.value.stringValue];
}
- (void)preset:(NSButton *)sender {
    if (self.composing) return;
    self.value.stringValue = [NSString stringWithFormat:@"%ld",(long)sender.tag];
    [self store:self.value.stringValue];
}
- (void)accept:(id)sender {
    if (!self.composing && [self updateDraft])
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
- (void)drawRect:(NSRect)dirty {
    RSEBoxCorners preview = self.initial, change = self.change;
    if (self.applyButton.enabled) rustshot_corner_apply(&preview,&change,self.mask,self.limit);
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    NSRect rect = NSMakeRect(98,18,208,106);
    CGPathRef path = rseCreateBox(rect,preview);
    NSColor *accent = rseBarColour(self,RSEAccent);
    CGContextAddPath(ctx,path);
    CGPathRelease(path);
    CGContextSetFillColorWithColor(ctx,[accent colorWithAlphaComponent:.15].CGColor);
    CGContextSetStrokeColorWithColor(ctx,accent.CGColor);
    CGContextSetLineWidth(ctx,3);
    CGContextDrawPath(ctx,kCGPathFillStroke);
    NSDictionary *style = @{NSFontAttributeName:[NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightMedium],
                           NSForegroundColorAttributeName:rseBarColour(self,RSEForeground)};
    for (int i=0;i<4;i++) {
        BOOL right = i==1 || i==2;
        NSString *value = self.inputs[i].length ? self.inputs[i] : @"—";
        NSRect label = NSMakeRect(right ? 316 : 10,i<2 ? 18 : 101,78,23);
        if (self.independent && self.active==i) {
            [rseBarColour(self,RSESelected) setFill];
            [[NSBezierPath bezierPathWithRoundedRect:label xRadius:5 yRadius:5] fill];
        }
        NSSize size = [value sizeWithAttributes:style];
        [value drawInRect:NSMakeRect(MAX(NSMinX(label),NSMidX(label)-size.width/2),NSMinY(label)+4,78,16)
           withAttributes:style];
    }
}
@end
