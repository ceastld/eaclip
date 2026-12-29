// Display only the host's in-memory text snapshot. Never interpret markup,
// open URLs, use the shared Find pasteboard, or persist a recent search.
#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <stdint.h>

@interface ECTextPreview : NSWindow <NSWindowDelegate>
@property(nonatomic,strong) NSTextView *body;
@property(nonatomic,strong) NSSearchField *query;
@property(nonatomic,strong) NSTextField *status;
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
    [self.body showFindIndicatorForRange:found];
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
    NSSearchField *query = [[NSSearchField alloc] initWithFrame:NSMakeRect(14,462,398,26)];
    query.autoresizingMask = NSViewWidthSizable | NSViewMinYMargin;
    query.placeholderString = english ? @"Find in file  ⌘F" : @"在文件中查找  ⌘F";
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

bool ec_text_preview(const uint8_t *name, size_t nameLen, const uint8_t *text, size_t len, bool english) {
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
            panel.query.stringValue = @"";
            panel.status.stringValue = @"";
            panel.body.string = contents;
            panel.body.selectedRange = NSMakeRange(0,0);
            [panel.body scrollRangeToVisible:NSMakeRange(0,0)];
            [panel makeFirstResponder:panel.body];
#ifndef EACLIP_TEXT_PREVIEW_SMOKE
            if (panel.miniaturized) [panel deminiaturize:nil];
            [panel makeKeyAndOrderFront:nil];
#endif
            return true;
        } @catch (NSException *error) { return false; }
    }
}

#ifdef EACLIP_TEXT_PREVIEW_SMOKE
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
        [panel close];
        if (panel) return 7;
        return 0;
    }
}
#endif
