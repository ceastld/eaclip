// Included by macos_editor.m. The draft owns no source, marks or clipboard.
// The geometry, presets, parser and slider mapping come from parameter_values.rs.
enum { RSEParameterDiameter = 5, RSEParameterStrength = 6 };
typedef struct {
    uint32_t kind;
    float min, max;
    uint32_t integer;
    float width, height;
    uint32_t count;
    float presets[5];
} RSEParameterSpec;
extern bool rustshot_editor_parameter_spec(const char *,float,RSEParameterSpec *);
extern float rustshot_editor_parameter_value(const RSEParameterSpec *,const uint8_t *,size_t,float);

static NSString *rseParameterLabel(uint32_t kind) {
    switch (kind) {
        case RSEWheelWidth: return rseBarText(@"线宽",@"Line width");
        case RSEWheelRadius: return rseBarText(@"圆角",@"Radius");
        case RSEWheelFont: return rseBarText(@"字号",@"Font size");
        case RSEWheelOpacity: return rseBarText(@"不透明度",@"Opacity");
        case RSEParameterDiameter: return rseBarText(@"直径",@"Diameter");
        case RSEParameterStrength: return rseBarText(@"强度",@"Strength");
        default: return @"";
    }
}

static NSString *rseNumberText(float value) {
    NSString *shortText = [NSString stringWithFormat:@"%g",value];
    return shortText.floatValue == value ? shortText : [NSString stringWithFormat:@"%.9g",value];
}

@interface RSEParameterForm : NSView <NSTextFieldDelegate>
@property RSEParameterSpec spec;
@property(copy) NSString *label;
@property float seed, draft;
@property BOOL mixed;
@property(strong) NSTextField *value, *notice;
@property(strong) NSSlider *slider;
@property(strong) NSButton *applyButton;
@property(strong) NSMutableArray<NSButton *> *choices;
@property(copy) void (^completion)(RSEParameterForm *,BOOL);
@property float fraction;
@property NSTimeInterval lastScroll;
- (instancetype)initWithSpec:(RSEParameterSpec)spec value:(float)value mixed:(BOOL)mixed count:(NSUInteger)count spotlight:(BOOL)spotlight;
- (void)refreshDraft:(id)sender;
- (void)slide:(NSSlider *)sender;
- (void)choose:(NSButton *)sender;
@end

@implementation RSEParameterForm
- (instancetype)initWithSpec:(RSEParameterSpec)s value:(float)value mixed:(BOOL)mixed count:(NSUInteger)count spotlight:(BOOL)spotlight {
    self = [super initWithFrame:NSMakeRect(0,0,s.width,s.height)];
    if (!self) return nil;
    _spec = s;
    _seed = value;
    _mixed = mixed;
    CGFloat w = s.width, top = s.height;
    _label = spotlight && s.kind == RSEWheelOpacity ? rseBarText(@"暗度",@"Dimming") :
        spotlight && s.kind == RSEWheelWidth ? rseBarText(@"边框线宽",@"Border width") : rseParameterLabel(s.kind);
    NSString *caption = spotlight && s.kind != RSEWheelRadius ?
        [NSString stringWithFormat:rseBarText(@"聚光灯 · %@",@"Spotlight · %@"),_label] :
        count ? [NSString stringWithFormat:rseBarText(@"%@ · 已选 %lu 项",@"%@ · %lu selected"),
            _label,(unsigned long)count] : [NSString stringWithFormat:rseBarText(@"%@ · 下一笔",@"%@ · Next mark"),_label];
    NSTextField *title = [NSTextField labelWithString:caption];
    title.frame = NSMakeRect(16,top-40,w-128,22);
    title.font = [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold];
    [self addSubview:title];
    _value = [[NSTextField alloc] initWithFrame:NSMakeRect(w-104,top-41,88,25)];
    _value.font = [NSFont monospacedDigitSystemFontOfSize:13 weight:NSFontWeightRegular];
    _value.alignment = NSTextAlignmentRight;
    _value.delegate = self;
    _value.stringValue = mixed ? @"" : rseNumberText(value);
    _value.placeholderString = mixed ? rseBarText(@"混合",@"Mixed") : @"";
    _value.accessibilityLabel = _label;
    _value.target = self;
    _value.action = @selector(confirm:);
    [self addSubview:_value];
    _slider = [NSSlider sliderWithValue:(value-s.min)/(s.max-s.min) minValue:0 maxValue:1
        target:self action:@selector(slide:)];
    _slider.frame = NSMakeRect(13,top-78,w-26,24);
    _slider.continuous = YES;
    _slider.accessibilityLabel = _label;
    [self addSubview:_slider];
    for (int i=0; i<2; i++) {
        NSString *unit = s.kind == RSEWheelOpacity ? @"%" : @" px";
        NSTextField *limit = [NSTextField labelWithString:
            [rseNumberText(i ? s.max : s.min) stringByAppendingString:unit]];
        limit.font = [NSFont systemFontOfSize:11];
        limit.textColor = NSColor.secondaryLabelColor;
        limit.frame = NSMakeRect(i ? w-131 : 16,top-95,115,16);
        limit.alignment = i ? NSTextAlignmentRight : NSTextAlignmentLeft;
        [self addSubview:limit];
    }
    _choices = [NSMutableArray array];
    CGFloat step = (w-26)/MAX(1,s.count);
    for (uint32_t i=0; i<s.count; i++) {
        NSString *title = rseNumberText(s.presets[i]);
        if (s.kind == RSEWheelOpacity) title = [title stringByAppendingString:@"%"];
        NSButton *button = [NSButton buttonWithTitle:title target:self action:@selector(choose:)];
        button.frame = NSMakeRect(13+i*step,top-133,step,30);
        button.tag = i;
        button.bezelStyle = NSBezelStyleRounded;
        [self addSubview:button];
        [_choices addObject:button];
    }
    _notice = [NSTextField wrappingLabelWithString:@""];
    _notice.font = [NSFont systemFontOfSize:11.5];
    _notice.frame = NSMakeRect(16,top-173,w-32,34);
    [self addSubview:_notice];
    NSButton *cancel = [NSButton buttonWithTitle:rseBarText(@"取消",@"Cancel") target:self action:@selector(cancelOperation:)];
    cancel.frame = NSMakeRect(w-190,11,88,32);
    cancel.keyEquivalent = @"\e";
    [self addSubview:cancel];
    _applyButton = [NSButton buttonWithTitle:rseBarText(@"确定",@"Apply") target:self action:@selector(confirm:)];
    _applyButton.frame = NSMakeRect(w-104,11,94,32);
    _applyButton.keyEquivalent = @"\r";
    [self addSubview:_applyButton];
    [self refreshDraft:nil];
    return self;
}
- (void)drawRect:(NSRect)dirty {
    NSBezierPath *card = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,.5,.5) xRadius:10 yRadius:10];
    [NSColor.windowBackgroundColor setFill];
    [card fill];
    [NSColor.separatorColor setStroke];
    [card stroke];
}
- (void)refreshDraft:(id)sender {
    NSString *text = self.value.stringValue;
    float value = text.length && text.length <= 128 ?
        rustshot_editor_parameter_value(&_spec,(const uint8_t *)text.UTF8String,
            [text lengthOfBytesUsingEncoding:NSUTF8StringEncoding],0) : NAN;
    BOOL valid = isfinite(value);
    _draft = value;
    self.applyButton.enabled = valid;
    if (valid) self.slider.doubleValue = (value-_spec.min)/(_spec.max-_spec.min);
    for (NSButton *button in self.choices)
        button.bezelColor = valid && fabs(value-_spec.presets[button.tag]) < .001 ? NSColor.controlAccentColor : nil;
    BOOL mixed = !text.length && _mixed;
    self.notice.textColor = valid || mixed ? NSColor.secondaryLabelColor : NSColor.systemRedColor;
    self.notice.stringValue = mixed ? rseBarText(@"选中项的值不一。输入新值后统一应用。",
        @"Mixed values. Enter a value to apply to all selected marks.") :
        valid ? rseBarText(@"滚轮微调，按住 ⇧ 加快。确定后应用。",@"Scroll to adjust. Hold ⇧ for larger steps. Apply to confirm.") :
        [NSString stringWithFormat:_spec.integer ?
            rseBarText(@"请输入 %g 到 %g 之间的整数",@"Enter a whole number from %g to %g.") :
            rseBarText(@"请输入 %g 到 %g 之间的数值",@"Enter a number from %g to %g."),_spec.min,_spec.max];
}
- (void)controlTextDidChange:(NSNotification *)note {
    _fraction = 0;
    if ([(NSTextView *)self.value.currentEditor hasMarkedText]) { self.applyButton.enabled = NO; return; }
    [self refreshDraft:nil];
}
- (void)showNumber:(float)value {
    if ([(NSTextView *)self.value.currentEditor hasMarkedText]) return;
    self.value.stringValue = rseNumberText(value);
    [self refreshDraft:nil];
}
- (void)slide:(NSSlider *)sender {
    _fraction = 0;
    [self showNumber:rustshot_editor_parameter_value(&_spec,NULL,0,sender.floatValue)];
}
- (void)choose:(NSButton *)sender {
    if (sender.tag < 0 || sender.tag >= _spec.count || ![self.choices containsObject:sender]) return;
    _fraction = 0;
    [self showNumber:_spec.presets[sender.tag]];
}
- (void)scrollWheel:(NSEvent *)event {
    if (event.momentumPhase || (event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl)) ||
        [(NSTextView *)self.value.currentEditor hasMarkedText]) return;
    if (event.timestamp-_lastScroll > .45 || (event.phase & NSEventPhaseBegan)) _fraction = 0;
    _lastScroll = event.timestamp;
    BOOL fast = (event.modifierFlags & NSEventModifierFlagShift) != 0;
    CGFloat delta = event.scrollingDeltaY;
    if (fast && fabs(event.scrollingDeltaX) > fabs(delta)) delta = event.scrollingDeltaX;
    int steps = rustshot_editor_wheel_steps(&_fraction,event.hasPreciseScrollingDeltas ? delta/14 : delta);
    if (steps) {
        float value = isfinite(_draft) ? _draft : _seed;
        [self showNumber:MAX(_spec.min,MIN(_spec.max,value + steps*(fast ? 5 : 1)))];
    }
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)view doCommandBySelector:(SEL)command {
    if (!self.completion || control != self.value || view.hasMarkedText) return NO;
    if (command == @selector(cancelOperation:)) [self cancelOperation:control];
    else if (command == @selector(insertNewline:)) [self confirm:control];
    else return NO;
    return YES;
}
- (void)confirm:(id)sender {
    if ([(NSTextView *)self.value.currentEditor hasMarkedText]) return;
    [self refreshDraft:nil];
    if (!self.applyButton.enabled) return;
    if (self.completion) self.completion(self,YES);
    else [self.window.sheetParent endSheet:self.window returnCode:NSModalResponseOK];
}
- (void)cancelOperation:(id)sender {
    if (self.completion) self.completion(self,NO);
    else [self.window.sheetParent endSheet:self.window returnCode:NSModalResponseCancel];
}
@end
