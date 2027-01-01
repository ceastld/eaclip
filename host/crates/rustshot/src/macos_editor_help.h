#pragma once

// No pointers or views are shared with the Rust modifier state machine.
typedef struct { uint32_t pending, held; } RSEGuideGesture;
typedef struct { RSEGuideGesture state; uint32_t toggle; } RSEGuideReply;
extern RSEGuideReply rustshot_editor_option(RSEGuideGesture,uint16_t,bool,bool);
extern uint32_t rustshot_editor_help_key(uint16_t,bool,bool,bool,bool,bool);

// Both the keyboard dispatcher and the shortcut list consume these bindings.
static NSArray<NSArray *> *rseDrawingShortcuts(void) {
    static NSArray *bindings;
    static dispatch_once_t once;
    dispatch_once(&once,^{
        bindings = @[@[@"V",@(RSEEdit)],@[@"X",@(RSEText)],@[@"N",@(RSENumber)],
            @[@"H",@(RSEHighlight)],@[@"S",@(RSESpotlight)],@[@"Z",@(RSELens)],
            @[@"M",@(RSEMosaic)],@[@"⇧M",@(RSEMosaicBrush)],@[@"B",@(RSEBlur)],
            @[@"⇧B",@(RSEBlurBrush)],@[@"F",@(RSEFillBrush)],@[@"E",@(RSEPixelEraser)],
            @[@"⇧E",@(RSEEraser)],@[@"⇧L",@(RSELasso)],@[@"R",@(RSERecognize)],
            @[@"⇧R",@(RSESmart)],@[@"L",@(RSEScroll)],@[@"G",@(RSEMovie)]];
    });
    return bindings;
}

// These views are siblings of the toolbar. They never become part of a
// capture image, a pin document, the OCR input or an undo snapshot.
@interface RSEGuideLine : NSView
@end
@implementation RSEGuideLine
- (NSView *)hitTest:(NSPoint)p { return nil; }
- (void)drawRect:(NSRect)dirty {
    NSRect box = self.bounds;
    BOOL vertical = NSWidth(box) < NSHeight(box);
    [[NSColor colorWithWhite:0 alpha:.45] setFill];
    NSRectFill(box);
    [[NSColor colorWithWhite:1 alpha:.85] setFill];
    NSRectFill(NSInsetRect(box,vertical ? .5 : 0,vertical ? 0 : .5));
}
@end

@interface RSEKeyCard : NSView
@property BOOL loupe;
@end
@implementation RSEKeyCard
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)p { return nil; }
- (void)drawRect:(NSRect)dirty {
    NSBezierPath *card = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,.5,.5) xRadius:9 yRadius:9];
    [[rseBarColour(self,RSEBackground) colorWithAlphaComponent:.96] setFill];
    [card fill];
    [rseBarColour(self,RSEBorder) setStroke];
    [card stroke];
    NSArray *rows = @[
        rseBarText(@"F1  隐藏提示     ⇧F1  快捷键",@"F1  Hide tips     ⇧F1  Shortcuts"),
        rseBarText(@"⇧ 拖动  正方形     ⌘K  精确选区",@"⇧ drag  Square     ⌘K  Set size"),
        self.loupe ? rseBarText(@"⌥  辅助线     I  放大镜     C  复制颜色",@"⌥  Guides     I  Loupe     C  Copy color") :
                     rseBarText(@"⌥  辅助线     Esc  取消",@"⌥  Guides     Esc  Cancel")];
    for (NSUInteger i=0; i<rows.count; i++)
        [rows[i] drawAtPoint:NSMakePoint(12,9+20*i) withAttributes:@{
            NSFontAttributeName:i ? [NSFont systemFontOfSize:12] : [NSFont boldSystemFontOfSize:13],
            NSForegroundColorAttributeName:rseBarColour(self,RSEForeground)}];
}
@end

@interface RSEHelpBody : NSView
@property(copy) NSAttributedString *text;
@end
@implementation RSEHelpBody
- (BOOL)isFlipped { return YES; }
- (void)drawRect:(NSRect)dirty {
    [self.text drawInRect:self.bounds];
}
@end

// Preserve whole key + tool pairs when Chinese text would otherwise wrap
// at an arbitrary glyph. Measure against the scroll view's actual content.
static NSString *const RSEShortcutPairs = @"RSEShortcutPairs";
static NSAttributedString *rseWrapShortcutPairs(NSAttributedString *text, CGFloat width) {
    NSMutableAttributedString *result = [text mutableCopy];
    [text enumerateAttribute:RSEShortcutPairs inRange:NSMakeRange(0,text.length)
        options:NSAttributedStringEnumerationReverse usingBlock:^(id value, NSRange range, BOOL *stop) {
        if (!value) return;
        NSFont *font = [text attribute:NSFontAttributeName atIndex:range.location effectiveRange:NULL];
        NSDictionary *attributes = @{NSFontAttributeName:font};
        NSString *gap = @"     ";
        CGFloat space = [gap sizeWithAttributes:attributes].width;
        CGFloat used = 0;
        NSMutableString *lines = [NSMutableString string];
        for (NSString *pair in value) {
            CGFloat length = [pair sizeWithAttributes:attributes].width;
            if (used > 0) {
                if (used+space+length > width-4) {
                    [lines appendString:@"\n"];
                    used = 0;
                } else {
                    [lines appendString:gap];
                    used += space;
                }
            }
            [lines appendString:pair];
            used += length;
        }
        [result replaceCharactersInRange:range withString:lines];
    }];
    return result;
}

@interface RSEHelpOverlay : NSView
@property(strong) NSScrollView *scroll;
@property(strong) RSEHelpBody *body;
@property(copy) NSAttributedString *originalText;
@property CGFloat wrappedWidth;
@property(strong) NSButton *closeButton;
@property NSRect card;
- (void)reload:(NSAttributedString *)text;
@end
@implementation RSEHelpOverlay
- (BOOL)isFlipped { return YES; }
- (instancetype)initWithFrame:(NSRect)frame {
    if (!(self = [super initWithFrame:frame])) return nil;
    self.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    _scroll = [[NSScrollView alloc] initWithFrame:NSZeroRect];
    _scroll.drawsBackground = NO;
    _scroll.hasVerticalScroller = YES;
    _scroll.autohidesScrollers = NO;
    _body = [[RSEHelpBody alloc] initWithFrame:NSZeroRect];
    _scroll.documentView = _body;
    [self addSubview:_scroll];
    _closeButton = [NSButton buttonWithTitle:@"" target:nil action:NULL];
    _closeButton.refusesFirstResponder = YES;
    [self addSubview:_closeButton];
    return self;
}
- (void)reload:(NSAttributedString *)text {
    self.originalText = text;
    self.wrappedWidth = 0;
    self.body.text = text;
    self.body.accessibilityLabel = text.string;
    self.body.needsDisplay = YES;
    self.closeButton.title = rseBarText(@"关闭  Esc",@"Close  Esc");
    self.needsLayout = self.needsDisplay = YES;
}
- (void)layout {
    [super layout];
    CGFloat w = MAX(1,MIN(580,NSWidth(self.bounds)-20));
    CGFloat h = MAX(1,MIN(610,NSHeight(self.bounds)-20));
    self.card = NSMakeRect(floor((NSWidth(self.bounds)-w)/2),floor((NSHeight(self.bounds)-h)/2),w,h);
    NSRect f = self.card;
    self.closeButton.frame = NSMakeRect(NSMaxX(f)-116,NSMinY(f)+10,102,30);
    self.scroll.frame = NSMakeRect(NSMinX(f)+18,NSMinY(f)+49,MAX(1,w-30),MAX(1,h-63));
    [self.scroll tile];
    CGFloat width = MAX(1,self.scroll.contentSize.width-6);
    if (self.originalText && self.wrappedWidth != width) {
        self.wrappedWidth = width;
        self.body.text = rseWrapShortcutPairs(self.originalText,width);
        self.body.needsDisplay = YES;
    }
    NSRect measured = [self.body.text boundingRectWithSize:NSMakeSize(width,CGFLOAT_MAX)
        options:NSStringDrawingUsesLineFragmentOrigin|NSStringDrawingUsesFontLeading];
    self.body.frame = NSMakeRect(0,0,width,ceil(NSHeight(measured))+4);
}
- (void)drawRect:(NSRect)dirty {
    [[NSColor colorWithWhite:0 alpha:.32] setFill];
    NSRectFillUsingOperation(dirty,NSCompositingOperationSourceOver);
    NSBezierPath *box = [NSBezierPath bezierPathWithRoundedRect:self.card xRadius:12 yRadius:12];
    [rseBarColour(self,RSEBackground) setFill];
    [box fill];
    [rseBarColour(self,RSEBorder) setStroke];
    [box stroke];
    [rseBarText(@"快捷键",@"Shortcuts") drawAtPoint:NSMakePoint(NSMinX(self.card)+18,NSMinY(self.card)+14)
        withAttributes:@{NSFontAttributeName:[NSFont boldSystemFontOfSize:16],
                         NSForegroundColorAttributeName:rseBarColour(self,RSEForeground)}];
}
- (void)mouseDown:(NSEvent *)event {
    if (!NSPointInRect([self convertPoint:event.locationInWindow fromView:nil],self.card))
        [self.closeButton performClick:nil];
}
- (void)rightMouseDown:(NSEvent *)event { [self.closeButton performClick:nil]; }
@end
