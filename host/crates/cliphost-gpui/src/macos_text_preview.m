// Display only the host's in-memory text snapshot. Never interpret markup,
// open URLs, use the shared Find pasteboard, or persist a recent search.
#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>

// Rust lends UTF-16 ranges into the exact in-memory snapshot. A bad or
// oversized style request leaves the whole text available without styling.
typedef struct { uint32_t start, length, color; } ECSyntaxRun;
enum { ECMaxSyntaxBytes = 256*1024, ECMaxSyntaxRuns = 8192, ECSyntaxColors = 6 };

static BOOL ecSyntaxBoundary(NSString *text, NSUInteger offset) {
    if (offset == text.length) return YES;
    unichar c = [text characterAtIndex:offset];
    return c < 0xdc00 || c > 0xdfff;
}

static NSData *ecSyntaxData(NSString *text, size_t bytes, const ECSyntaxRun *runs, size_t count) {
    if (!text.length || bytes > ECMaxSyntaxBytes || !runs || !count || count > ECMaxSyntaxRuns)
        return nil;
    NSUInteger previous = 0;
    for (size_t i=0; i<count; ++i) {
        ECSyntaxRun r = runs[i];
        if (!r.color || r.color > ECSyntaxColors || !r.length || r.start < previous ||
            r.start > text.length || r.length > text.length-r.start) return nil;
        previous = (NSUInteger)r.start+r.length;
        if (!ecSyntaxBoundary(text,r.start) || !ecSyntaxBoundary(text,previous)) return nil;
    }
    return [NSData dataWithBytes:runs length:count*sizeof(*runs)];
}

static NSColor *ecSyntaxColor(uint32_t kind) {
    // Keyword, string, comment, number, name, metadata.
    static const unsigned rgb[ECSyntaxColors][2] = {
        {0x7322b8,0xd0a1ff}, {0x9f3420,0xffa78e}, {0x31684b,0x90cfa3},
        {0x074eb1,0x87bcff}, {0x126587,0x81d9ea}, {0x864908,0xf9cb7a}
    };
    return [NSColor colorWithName:nil dynamicProvider:^NSColor *(NSAppearance *appearance) {
        NSString *match = [appearance bestMatchFromAppearancesWithNames:
            @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]];
        unsigned value = rgb[kind-1][[match isEqual:NSAppearanceNameDarkAqua] ? 1 : 0];
        return [NSColor colorWithSRGBRed:((value>>16)&255)/255.0 green:((value>>8)&255)/255.0
                                    blue:(value&255)/255.0 alpha:1];
    }];
}

@interface ECTextPreview : NSWindow <NSWindowDelegate>
@property(nonatomic,strong) NSTextView *body;
@property(nonatomic,strong) NSSearchField *query;
@property(nonatomic,strong) NSTextField *status;
@property(nonatomic,strong) NSButton *syntax;
@property(nonatomic,strong) NSData *runs;
@property(nonatomic) BOOL english;
@end

static ECTextPreview *panel;

static NSRange ecFind(NSString *text, NSString *query, NSRange selection, BOOL previous) {
    if (!query.length || query.length > 4096 || selection.location > text.length ||
        selection.length > text.length - selection.location) return NSMakeRange(NSNotFound, 0);
    NSStringCompareOptions flags = NSCaseInsensitiveSearch | (previous ? NSBackwardsSearch : 0);
    NSUInteger boundary = previous ? selection.location : NSMaxRange(selection);
    NSRange search = previous ? NSMakeRange(0, boundary) : NSMakeRange(boundary, text.length - boundary);
    NSRange result = [text rangeOfString:query options:flags range:search];
    if (result.location == NSNotFound)
        result = [text rangeOfString:query options:flags];
    return result;
}

@implementation ECTextPreview
- (void)clearColors {
    if (self.runs.length && self.body.string.length) {
        [self.body.layoutManager removeTemporaryAttribute:NSForegroundColorAttributeName
                                       forCharacterRange:NSMakeRange(0,self.body.string.length)];
    }
}
- (void)applySyntax:(id)sender {
    // Temporary layout colors never enter NSTextStorage, Find or Copy.
    [self clearColors];
    if (!self.runs.length || self.syntax.state != NSControlStateValueOn) return;
    NSLayoutManager *layout = self.body.layoutManager;
    NSColor *palette[ECSyntaxColors];
    for (uint32_t i=0; i<ECSyntaxColors; ++i) palette[i] = ecSyntaxColor(i+1);
    const ECSyntaxRun *runs = self.runs.bytes;
    for (NSUInteger i=0; i<self.runs.length/sizeof(*runs); ++i) {
        ECSyntaxRun r = runs[i];
        [layout addTemporaryAttribute:NSForegroundColorAttributeName value:palette[r.color-1]
                    forCharacterRange:NSMakeRange(r.start,r.length)];
    }
}
- (void)showContents:(NSString *)contents styles:(NSData *)styles {
    [self clearColors];
    self.runs = nil;
    self.query.stringValue = @"";
    self.status.stringValue = @"";
    self.body.string = contents;
    if (styles && [self.body.string isEqualToString:contents]) self.runs = styles;
    self.syntax.hidden = !self.runs.length;
    self.syntax.state = self.runs.length ? NSControlStateValueOn : NSControlStateValueOff;
    NSSize size = self.contentView.bounds.size;
    self.body.enclosingScrollView.frame = NSMakeRect(0,0,size.width,size.height-(self.syntax.hidden ? 50 : 80));
    [self applySyntax:nil];
    self.body.selectedRange = NSMakeRange(0,0);
    [self.body scrollRangeToVisible:NSMakeRange(0,0)];
    [self makeFirstResponder:self.body];
}
- (void)find:(id)sender {
    NSString *term = self.query.stringValue;
    self.status.stringValue = @"";
    if (!term.length) {
        [self makeFirstResponder:self.query];
        return;
    }
    NSRange found = ecFind(self.body.string, term, self.body.selectedRange, [sender tag] == 1);
    if (found.location == NSNotFound) {
        self.status.stringValue = self.english ? @"No matches" : @"未找到";
        return;
    }
    [self.body setSelectedRange:found];
    [self.body scrollRangeToVisible:found];
    if (self.visible) [self.body showFindIndicatorForRange:found];
}
- (void)cancelOperation:(id)sender { [self close]; }
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    NSEventModifierFlags keys = event.modifierFlags & (NSEventModifierFlagCommand |
        NSEventModifierFlagOption | NSEventModifierFlagShift | NSEventModifierFlagControl);
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    if (keys == NSEventModifierFlagCommand) {
        if ([key isEqual:@"w"]) { [self close]; return YES; }
        if ([key isEqual:@"f"]) { [self.query selectText:nil]; return YES; }
        if ([key isEqual:@"g"]) { [self find:nil]; return YES; }
        if ([self.firstResponder isKindOfClass:NSTextView.class]) {
            NSTextView *field = (NSTextView *)self.firstResponder;
            if ([key isEqual:@"c"]) { [field copy:nil]; return YES; }
            if ([key isEqual:@"a"]) { [field selectAll:nil]; return YES; }
            if ([key isEqual:@"v"] && field != self.body) { [field pasteAsPlainText:nil]; return YES; }
        }
    }
    if (!keys && event.keyCode == 53) { [self close]; return YES; }
    return [super performKeyEquivalent:event];
}
- (void)windowWillClose:(NSNotification *)note {
    [self clearColors];
    self.runs = nil;
    self.body.string = @"";
    self.query.stringValue = @"";
    if (panel == self) panel = nil;
}
- (instancetype)initWithEnglish:(BOOL)english {
    self = [super initWithContentRect:NSMakeRect(0,0,720,500)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable|
            NSWindowStyleMaskMiniaturizable backing:NSBackingStoreBuffered defer:NO];
    if (!self) return nil;
    self.english = english;
    self.releasedWhenClosed = NO;
    self.restorable = NO;
    self.delegate = self;
    self.contentMinSize = NSMakeSize(480,270);
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,720,450)];
    scroll.hasVerticalScroller = YES;
    scroll.autohidesScrollers = YES;
    scroll.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    NSTextView *text = [[NSTextView alloc] initWithFrame:(NSRect){NSZeroPoint,scroll.contentSize}];
    text.minSize = NSMakeSize(0,0);
    text.maxSize = NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    text.verticallyResizable = YES;
    text.horizontallyResizable = NO;
    text.autoresizingMask = NSViewWidthSizable;
    text.textContainer.containerSize = NSMakeSize(scroll.contentSize.width,CGFLOAT_MAX);
    text.textContainer.widthTracksTextView = YES;
    text.textContainerInset = NSMakeSize(14,12);
    text.richText = NO;
    text.importsGraphics = NO;
    text.editable = NO;
    text.selectable = YES;
    text.automaticLinkDetectionEnabled = NO;
    text.automaticDataDetectionEnabled = NO;
    text.automaticTextReplacementEnabled = NO;
    text.continuousSpellCheckingEnabled = NO;
    text.grammarCheckingEnabled = NO;
    text.usesFindPanel = NO;
    text.font = [NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular];
    text.textColor = NSColor.textColor;
    text.backgroundColor = NSColor.textBackgroundColor;
    scroll.documentView = text;
    [self.contentView addSubview:scroll];
    self.body = text;
    self.syntax = [NSButton checkboxWithTitle:english ? @"Syntax highlighting" : @"语法高亮"
                                        target:self action:@selector(applySyntax:)];
    self.syntax.frame = NSMakeRect(14,426,224,24);
    self.syntax.autoresizingMask = NSViewMinYMargin | NSViewMaxXMargin;
    self.syntax.hidden = YES;
    [self.contentView addSubview:self.syntax];
    NSSearchField *query = [[NSSearchField alloc] initWithFrame:NSMakeRect(14,462,398,26)];
    query.autoresizingMask = NSViewWidthSizable | NSViewMinYMargin;
    query.placeholderString = english ? @"Find  ⌘F" : @"查找  ⌘F";
    query.sendsWholeSearchString = YES;
    query.maximumRecents = 0;
    query.target = self;
    query.action = @selector(find:);
    [self.contentView addSubview:query];
    self.query = query;
    for (NSInteger i = 0; i < 2; ++i) {
        NSString *label = i == 0 ? (english ? @"Previous" : @"上一个") : (english ? @"Next" : @"下一个");
        NSButton *button = [NSButton buttonWithTitle:label target:self action:@selector(find:)];
        button.tag = i == 0 ? 1 : 2;
        button.frame = NSMakeRect(418 + 91*i,459,91,32);
        button.autoresizingMask = NSViewMinXMargin | NSViewMinYMargin;
        [self.contentView addSubview:button];
    }
    self.status = [NSTextField labelWithString:@""];
    self.status.textColor = NSColor.secondaryLabelColor;
    self.status.frame = NSMakeRect(605,465,110,20);
    self.status.autoresizingMask = NSViewMinXMargin | NSViewMinYMargin;
    [self.contentView addSubview:self.status];
    [self center];
    return self;
}
@end

bool ec_text_preview_code(const uint8_t *name, size_t nameLen, const uint8_t *text, size_t len,
                          bool english, const ECSyntaxRun *runs, size_t count) {
    if (!NSThread.isMainThread || !name || !nameLen || nameLen > 4096 || !text || len > 3*1024*1024) return false;
    @autoreleasepool {
        @try {
            NSString *title = [[NSString alloc] initWithBytes:name length:nameLen encoding:NSUTF8StringEncoding];
            NSString *contents = [[NSString alloc] initWithBytes:text length:len encoding:NSUTF8StringEncoding];
            if (!contents || !title.length || [title containsString:@"/"] ||
                [title rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location != NSNotFound) return false;
            if (panel && panel.english != english) [panel close];
            if (!panel) panel = [[ECTextPreview alloc] initWithEnglish:english];
            if (!panel) return false;
            panel.title = [NSString stringWithFormat:@"%@   ·   %@", title, english ? @"Read only" : @"只读"];
            [panel showContents:contents styles:ecSyntaxData(contents,len,runs,count)];
#ifndef EACLIP_TEXT_PREVIEW_SMOKE
            if (panel.miniaturized) [panel deminiaturize:nil];
            [panel makeKeyAndOrderFront:nil];
#endif
            return true;
        } @catch (NSException *error) { return false; }
    }
}

bool ec_text_preview(const uint8_t *name, size_t nameLen, const uint8_t *text, size_t len, bool english) {
    return ec_text_preview_code(name,nameLen,text,len,english,NULL,0);
}

#ifdef EACLIP_TEXT_PREVIEW_SMOKE
static NSColor *ecTestColor(NSUInteger index) {
    NSDictionary *attrs = [panel.body.layoutManager temporaryAttributesAtCharacterIndex:index
                                                                          effectiveRange:NULL];
    return attrs[NSForegroundColorAttributeName];
}

static CGFloat ecTestRed(NSColor *color, NSAppearanceName name) {
    __block CGFloat red = -1;
    [[NSAppearance appearanceNamed:name] performAsCurrentDrawingAppearance:^{
        NSColor *resolved = [color colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
        if (resolved) red = resolved.redComponent;
    }];
    return red;
}

static int ecSyntaxSmoke(void) {
    NSData *name = [@"测试.rs" dataUsingEncoding:NSUTF8StringEncoding];
    NSString *code = @"🎬中\r\n\tlet x = \"雪🎨\"; // 注\nlet n = 42;";
    NSData *data = [code dataUsingEncoding:NSUTF8StringEncoding];
    NSRange first = [code rangeOfString:@"let"];
    NSRange quoted = [code rangeOfString:@"\"雪🎨\""];
    NSRange comment = [code rangeOfString:@"// 注"];
    NSRange last = [code rangeOfString:@"let" options:NSBackwardsSearch];
    if (first.location != 6 || quoted.length != 5 || last.location <= comment.location) return 10;
    ECSyntaxRun spans[] = {{6,3,1}, {(uint32_t)quoted.location,5,2},
                           {(uint32_t)comment.location,4,3}, {(uint32_t)last.location,3,1}};
    if (!ec_text_preview_code(name.bytes,name.length,data.bytes,data.length,false,spans,4) ||
        panel.syntax.hidden || ![panel.syntax.title isEqual:@"语法高亮"] || panel.visible ||
        panel.body.editable || panel.body.richText || ![panel.body.string isEqual:code] ||
        NSIntersectsRect(panel.body.enclosingScrollView.frame,panel.syntax.frame)) return 11;
    NSColor *keyword = ecTestColor(6);
    if (!keyword || ecTestColor(5) || ecTestColor(9) || !ecTestColor(quoted.location+2) ||
        !ecTestColor(comment.location) || !ecTestColor(last.location)) return 12;
    CGFloat light = ecTestRed(keyword,NSAppearanceNameAqua);
    CGFloat dark = ecTestRed(keyword,NSAppearanceNameDarkAqua);
    if (light < 0 || dark <= light+.2) return 13;
    panel.query.stringValue = @"LET";
    [panel find:nil];
    if (!NSEqualRanges(panel.body.selectedRange,first)) return 14;
    NSDictionary *attributes = [panel.body.textStorage attributesAtIndex:6 effectiveRange:NULL];
    panel.syntax.state = NSControlStateValueOff;
    [panel.syntax sendAction:panel.syntax.action to:panel];
    if (ecTestColor(6) || !NSEqualRanges(panel.body.selectedRange,first) ||
        ![panel.body.string isEqual:code] || ![panel.query.stringValue isEqual:@"LET"] ||
        ![attributes isEqual:[panel.body.textStorage attributesAtIndex:6 effectiveRange:NULL]]) return 15;
    [panel find:nil];
    if (!NSEqualRanges(panel.body.selectedRange,last)) return 16;
    spans[0].length = 0; // AppKit owns a copy, independent of the borrowed input.
    panel.syntax.state = NSControlStateValueOn;
    [panel.syntax sendAction:panel.syntax.action to:panel];
    if (!ecTestColor(6) || !NSEqualRanges(panel.body.selectedRange,last)) return 17;
    [panel find:nil];
    if (!NSEqualRanges(panel.body.selectedRange,first)) return 18;
    ECSyntaxRun invalid[] = {{0,1,1}, {1,1,1}, {6,3,0}, {6,3,7}, {6,0,1}, {UINT32_MAX,1,1},
                             {3,UINT32_MAX,1}};
    for (size_t i=0; i<sizeof(invalid)/sizeof(*invalid); ++i)
        if (ecSyntaxData(code,data.length,invalid+i,1)) return 19;
    ECSyntaxRun overlap[] = {{6,3,1}, {8,4,2}};
    if (ecSyntaxData(code,data.length,NULL,2) || ecSyntaxData(code,data.length,overlap,ECMaxSyntaxRuns+1) ||
        ecSyntaxData(code,ECMaxSyntaxBytes+1,overlap,1) ||
        !ec_text_preview_code(name.bytes,name.length,data.bytes,data.length,false,overlap,2) ||
        panel.runs || !panel.syntax.hidden || ecTestColor(6) || ![panel.body.string isEqual:code]) return 20;
    if (!ec_text_preview_code(name.bytes,name.length,data.bytes,data.length,true,overlap,1) ||
        ![panel.syntax.title isEqual:@"Syntax highlighting"] || !ecTestColor(6)) return 21;
    if (!ec_text_preview(name.bytes,name.length,data.bytes,data.length,true) ||
        panel.runs || !panel.syntax.hidden || ecTestColor(6) || panel.query.stringValue.length ||
        !NSEqualRanges(panel.body.selectedRange,NSMakeRange(0,0)) || ![panel.body.string isEqual:code]) return 22;
    return 0;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSData *name = [@"测试.md" dataUsingEncoding:NSUTF8StringEncoding];
        NSString *sample = @"中文🎬\n<b>Hello</b>\nHELLO\nhttps://example.invalid";
        NSData *data = [sample dataUsingEncoding:NSUTF8StringEncoding];
        if (!ec_text_preview(name.bytes,name.length,data.bytes,data.length,false)) return 1;
        if (panel.visible || panel.body.editable || panel.body.richText ||
            !panel.body.selectable || ![panel.body.string isEqual:sample] || panel.restorable) return 2;
        NSRange a = ecFind(sample,@"hello",NSMakeRange(0,0),NO);
        NSRange b = ecFind(sample,@"hello",a,NO);
        if (a.location != 8 || b.location <= a.location || b.location == NSNotFound ||
            !NSEqualRanges(ecFind(sample,@"hello",b,NO),a) ||
            !NSEqualRanges(ecFind(sample,@"hello",a,YES),b)) return 3;
        panel.query.stringValue = @"missing";
        [panel find:nil];
        if (!panel.status.stringValue.length) return 4;
        if (!ec_text_preview(name.bytes,name.length,name.bytes,name.length,false) ||
            ![panel.body.string isEqual:@"测试.md"] || panel.query.stringValue.length ||
            panel.status.stringValue.length) return 5;
        if (ec_text_preview(name.bytes,name.length,data.bytes,4*1024*1024,false)) return 6;
        int syntax = ecSyntaxSmoke();
        if (syntax) return syntax;
        puts("Mac code preview kept syntax colors separate from text and Find.");
        [panel close];
        if (panel) return 7;
        return 0;
    }
}
#endif
