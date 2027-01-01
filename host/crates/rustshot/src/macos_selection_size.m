#import "macos_selection_size.h"
#import "macos_language.h"
#include <math.h>
#include <stdint.h>

extern uint32_t rustshot_image_rect_status(const uint8_t *, size_t, uint32_t, uint32_t, uint32_t *);
extern void rustshot_size_field_layout(float *);
extern uint32_t rustshot_toolbar_color(bool, size_t);

// Same palette indices as the capture strip.
enum { RSSBackground, RSSForeground, RSSMuted, RSSBorder, RSSHover, RSSSelected, RSSAccent };
static NSColor *rssColor(NSView *view, NSUInteger index) {
    BOOL light = ![[view.effectiveAppearance bestMatchFromAppearancesWithNames:
        @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]] isEqual:NSAppearanceNameDarkAqua];
    uint32_t rgb = rustshot_toolbar_color(light,index);
    return [NSColor colorWithSRGBRed:(rgb>>16)/255. green:((rgb>>8)&255)/255. blue:(rgb&255)/255. alpha:1];
}

@interface RSESizeButton : NSButton
@property(nonatomic) BOOL primary;
@end
@implementation RSESizeButton
- (void)drawRect:(NSRect)dirty {
    BOOL accent = self.primary && self.enabled;
    [rssColor(self,[self.cell isHighlighted] ? RSSSelected : accent ? RSSAccent : RSSHover) setFill];
    [[NSBezierPath bezierPathWithRoundedRect:self.bounds xRadius:5 yRadius:5] fill];
    NSColor *text = rssColor(self,!self.enabled ? RSSMuted :
        accent && ![self.cell isHighlighted] ? RSSBackground : RSSForeground);
    NSDictionary *attrs = @{NSFontAttributeName:self.font,NSForegroundColorAttributeName:text};
    NSSize size = [self.title sizeWithAttributes:attrs];
    [self.title drawAtPoint:NSMakePoint(NSMidX(self.bounds)-size.width/2,NSMidY(self.bounds)-size.height/2)
             withAttributes:attrs];
}
@end

@interface RSESizeFields ()
- (NSRect)refreshDraft;
@end

@implementation RSESizeFields {
    NSSize _extent;
    BOOL _chinese;
    NSArray<NSTextField *> *_labels;
    id _monitor;
    __weak NSEvent *_candidateKey;
}

- (BOOL)isFlipped { return YES; }
- (instancetype)initWithExtent:(NSSize)extent initial:(NSRect)initial chinese:(BOOL)chinese {
    float m[10] = {0};
    rustshot_size_field_layout(m);
    for (NSUInteger i=0; i<10; ++i) if (!isfinite(m[i]) || m[i] <= 0) return nil;
    if (!(self = [super initWithFrame:NSMakeRect(0,0,m[0],m[1])])) return nil;
    _extent = extent;
    CGFloat inset = m[2], gap = m[3], column = (m[0]-2*inset-m[4])/2;
    CGFloat offset = m[5]+m[6], line = m[7], footer = m[8];
    CGFloat values[] = {initial.origin.x,initial.origin.y,initial.size.width,initial.size.height};
    NSMutableArray *fields = [NSMutableArray array], *labels = [NSMutableArray array];
    for (NSUInteger i=0; i<4; ++i) {
        CGFloat x = inset + (i%2)*(column+m[4]), y = inset + (i/2)*(line+gap);
        NSTextField *label = [NSTextField labelWithString:@""];
        label.font = [NSFont systemFontOfSize:12];
        // Include the two-point text cell insets around the shared label width.
        label.frame = NSMakeRect(x-2,y+3,m[5]+4,line-6);
        label.alignment = NSTextAlignmentCenter;
        [labels addObject:label];
        [self addSubview:label];
        NSTextField *field = [[NSTextField alloc] initWithFrame:NSMakeRect(x+offset,y,column-offset,line)];
        field.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightRegular];
        field.usesSingleLineMode = YES;
        field.stringValue = [NSString stringWithFormat:@"%.0f",values[i]];
        field.delegate = self;
        [fields addObject:field];
        [self addSubview:field];
    }
    _fields = fields.copy;
    _labels = labels.copy;
    for (NSUInteger i=0; i<4; ++i) _fields[i].nextKeyView = _fields[(i+1)%4];
    CGFloat y = m[1]-inset-footer;
    RSESizeButton *(^button)(CGFloat,CGFloat,BOOL) = ^RSESizeButton *(CGFloat x, CGFloat w, BOOL primary) {
        RSESizeButton *b = [[RSESizeButton alloc] initWithFrame:NSMakeRect(x,y,w,footer)];
        b.primary = primary;
        b.bordered = NO;
        b.refusesFirstResponder = YES;
        b.font = [NSFont systemFontOfSize:12];
        b.target = self;
        b.action = primary ? @selector(confirm:) : @selector(cancelOperation:);
        [self addSubview:b];
        return b;
    };
    _apply = button(m[0]-inset-58,58,YES);
    _cancel = button(NSMinX(_apply.frame)-gap-74,74,NO);
    _feedback = [NSTextField wrappingLabelWithString:@""];
    _feedback.font = [NSFont systemFontOfSize:m[9]];
    _feedback.maximumNumberOfLines = 2;
    _feedback.frame = NSMakeRect(inset,y,NSMinX(_cancel.frame)-gap-inset,footer);
    [self addSubview:_feedback];
    [self localize:chinese];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(languageChanged:)
        name:RSUILanguageDidChange object:nil];
    return self;
}

- (void)localize:(BOOL)chinese {
    _chinese = chinese;
    NSArray *names = chinese ? @[@"X",@"Y",@"宽",@"高"] : @[@"X",@"Y",@"W",@"H"];
    NSArray *labels = chinese ? @[@"X 坐标",@"Y 坐标",@"宽度",@"高度"] :
        @[@"X position",@"Y position",@"Width",@"Height"];
    NSString *units = [NSString stringWithFormat:chinese ?
        @"原图 %.0f × %.0f 像素。左上角为 (0, 0)，X 向右、Y 向下。" :
        @"Image %.0f × %.0f px. The origin is the top left. X increases rightward and Y downward.",
        _extent.width,_extent.height];
    for (NSUInteger i=0; i<4; ++i) {
        _labels[i].stringValue = names[i];
        _labels[i].textColor = rssColor(self,RSSMuted);
        _fields[i].accessibilityLabel = labels[i];
        _fields[i].toolTip = _labels[i].toolTip = units;
    }
    _cancel.title = chinese ? @"取消  Esc" : @"Cancel  Esc";
    _apply.title = chinese ? @"应用  ↵" : @"Apply  ↵";
    _cancel.accessibilityLabel = chinese ? @"取消" : @"Cancel";
    _apply.accessibilityLabel = chinese ? @"应用选区" : @"Apply selection";
    _feedback.accessibilityLabel = chinese ? @"选区尺寸提示" : @"Selection size feedback";
    _feedback.toolTip = units;
    [self refreshDraft];
}
- (void)languageChanged:(NSNotification *)note {
    [self localize:rsUIIsChinese()];
    if (self.window.contentView == self && self.window.sheetParent)
        self.window.title = _chinese ? @"精确选区" : @"Set selection";
}
- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    if (_feedback) [self localize:_chinese];
    self.needsDisplay = _apply.needsDisplay = _cancel.needsDisplay = YES;
}
- (void)drawRect:(NSRect)dirty {
    NSBezierPath *panel = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,.5,.5)
                                                          xRadius:10 yRadius:10];
    [rssColor(self,RSSBackground) setFill];
    [panel fill];
    [rssColor(self,RSSBorder) setStroke];
    [panel stroke];
}

- (BOOL)composing {
    for (NSTextField *field in _fields)
        if ([(NSTextView *)field.currentEditor hasMarkedText]) return YES;
    return NO;
}
- (uint32_t)readCrop:(NSRect *)crop {
    CGFloat width = _extent.width, height = _extent.height;
    if (!isfinite(width) || !isfinite(height) || width <= 0 || height <= 0 ||
        width > UINT32_MAX || height > UINT32_MAX || floor(width) != width || floor(height) != height)
        return 7;
    NSMutableArray *values = [NSMutableArray arrayWithCapacity:4];
    for (NSTextField *field in _fields) {
        NSString *value = field.currentEditor.string ?: field.stringValue;
        if (value.length > 64 || [value rangeOfCharacterFromSet:NSCharacterSet.newlineCharacterSet].location != NSNotFound)
            return (uint32_t)values.count+1;
        [values addObject:value];
    }
    NSData *data = [[values componentsJoinedByString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding];
    uint32_t result[4];
    uint32_t status = rustshot_image_rect_status(data.bytes,data.length,(uint32_t)width,(uint32_t)height,result);
    if (!status) *crop = NSMakeRect(result[0],result[1],result[2],result[3]);
    return status;
}
- (NSRect)validatedCrop {
    NSRect crop = NSZeroRect;
    if (!self.composing) [self readCrop:&crop];
    return crop;
}
- (NSRect)refreshDraft {
    NSRect crop = NSZeroRect;
    uint32_t status = self.composing ? 9 : [self readCrop:&crop];
    NSString *message;
    switch (status) {
        case 0: message = _chinese ? @"原图物理像素" : @"Image pixels"; break;
        case 1: case 2: case 3: case 4:
            message = [NSString stringWithFormat:_chinese ? @"%@ 必须是整数" : @"%@ must be an integer",
                _labels[status-1].stringValue];
            break;
        case 5: message = _chinese ? @"宽高须大于 0" : @"W and H must be positive"; break;
        case 6: message = _chinese ? @"选区超出原图" : @"Outside image"; break;
        case 7: message = _chinese ? @"原图无效" : @"Invalid image"; break;
        case 9: message = _chinese ? @"请先完成输入" : @"Finish typing"; break;
        default: message = _chinese ? @"请检查输入" : @"Check input"; break;
    }
    _feedback.stringValue = message;
    _feedback.textColor = status && status != 9 ? NSColor.systemRedColor : rssColor(self,RSSMuted);
    NSRect frame = _feedback.frame;
    frame.size.height = NSHeight(_apply.frame);
    NSSize fit = [_feedback.cell cellSizeForBounds:frame];
    frame.size.height = MIN(ceil(fit.height),frame.size.height);
    frame.origin.y = floor(NSMidY(_apply.frame)-NSHeight(frame)/2);
    _feedback.frame = frame;
    _apply.enabled = status == 0;
    return crop;
}
- (void)controlTextDidChange:(NSNotification *)note { [self refreshDraft]; }
- (void)controlTextDidEndEditing:(NSNotification *)note { [self refreshDraft]; }

- (void)focusField:(NSUInteger)index {
    NSTextField *field = _fields[index];
    if ([self.window makeFirstResponder:field]) [field selectText:nil];
}
- (void)focusFirst { [self focusField:0]; }
- (void)finish:(BOOL)apply {
    NSEvent *event = NSApp.currentEvent;
    if (!_completion || self.composing || (_candidateKey && _candidateKey == event)) return;
    if (event.type == NSEventTypeKeyDown && (event.isARepeat ||
        (event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|
                                NSEventModifierFlagOption|NSEventModifierFlagShift)))) return;
    NSRect crop = apply ? [self refreshDraft] : NSZeroRect;
    if (apply && NSIsEmptyRect(crop)) return;
    void (^done)(RSESizeFields *,BOOL,NSRect) = _completion;
    _completion = nil;
    done(self,apply,crop);
}
- (void)confirm:(id)sender { [self finish:YES]; }
- (void)cancelOperation:(id)sender { [self finish:NO]; }

- (BOOL)control:(NSControl *)control textView:(NSTextView *)view doCommandBySelector:(SEL)command {
    NSUInteger i = [_fields indexOfObjectIdenticalTo:control];
    if (i == NSNotFound) return NO;
    BOOL forward = command == @selector(insertTab:), back = command == @selector(insertBacktab:);
    BOOL cancel = command == @selector(cancelOperation:);
    if (!forward && !back && !cancel && command != @selector(insertNewline:) &&
        command != @selector(insertNewlineIgnoringFieldEditor:) && command != @selector(insertLineBreak:)) return NO;
    NSEvent *event = NSApp.currentEvent;
    if (view.hasMarkedText || self.composing || (_candidateKey && _candidateKey == event)) return YES;
    if (event.type == NSEventTypeKeyDown) {
        NSEventModifierFlags modifiers = NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption;
        if (!forward && !back) modifiers |= NSEventModifierFlagShift;
        if (event.isARepeat || (event.modifierFlags & modifiers)) return YES;
    }
    if (forward || back) [self focusField:(i+(back ? 3 : 1))%4];
    else [self finish:!cancel];
    return YES;
}

// IME confirmation can clear marked text before the field delegate sees
// Return. Remember only that command event and only while this form owns it.
- (void)viewDidMoveToWindow {
    [super viewDidMoveToWindow];
    if (_monitor) { [NSEvent removeMonitor:_monitor]; _monitor = nil; }
    _candidateKey = nil;
    if (!self.window) return;
    __weak RSESizeFields *weak = self;
    _monitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown handler:^NSEvent *(NSEvent *event) {
        RSESizeFields *form = weak;
        if (!form.window || event.window != form.window ||
            (event.keyCode != 36 && event.keyCode != 76 && event.keyCode != 53 && event.keyCode != 48)) return event;
        if (form.composing) form->_candidateKey = event;
        return event;
    }];
}
- (void)dealloc {
    if (_monitor) [NSEvent removeMonitor:_monitor];
}
// Blank clicks and unhandled commands must not start a crop or reach the canvas.
- (void)mouseDown:(NSEvent *)event {}
- (void)mouseUp:(NSEvent *)event {}
- (void)mouseDragged:(NSEvent *)event {}
- (void)rightMouseDown:(NSEvent *)event {}
- (void)otherMouseDown:(NSEvent *)event {}
- (void)scrollWheel:(NSEvent *)event {}
- (void)keyDown:(NSEvent *)event {}
@end

void rustshot_edit_selection_size(NSWindow *window, NSSize extent, NSRect initial,
                                  void (^apply)(NSRect)) {
    if (!window || window.attachedSheet || !apply) return;
    BOOL chinese = rsUIIsChinese();
    RSESizeFields *fields = [[RSESizeFields alloc] initWithExtent:extent initial:initial chinese:chinese];
    if (!fields) return;
    NSPanel *sheet = [[NSPanel alloc] initWithContentRect:fields.bounds styleMask:NSWindowStyleMaskTitled
                                                backing:NSBackingStoreBuffered defer:NO];
    sheet.releasedWhenClosed = NO;
    sheet.hidesOnDeactivate = NO;
    sheet.restorable = NO;
    sheet.title = chinese ? @"精确选区" : @"Set selection";
    sheet.contentView = fields;
    sheet.initialFirstResponder = fields.fields.firstObject;
    __block NSRect selected = NSZeroRect;
    fields.completion = ^(RSESizeFields *form, BOOL accepted, NSRect crop) {
        NSWindow *panel = form.window;
        if (panel.sheetParent != window) return;
        selected = crop;
        [window endSheet:panel returnCode:accepted ? NSModalResponseOK : NSModalResponseCancel];
    };
    [window beginSheet:sheet completionHandler:^(NSModalResponse response) {
        fields.completion = nil;
        if (response == NSModalResponseOK && !NSIsEmptyRect(selected)) apply(selected);
    }];
    [fields focusFirst];
}
