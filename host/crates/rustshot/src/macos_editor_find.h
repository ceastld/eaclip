#pragma once
#import "macos_find_marks.h"

// Private to macos_editor.m. A search is valid for a single OCR render,
// including its crop, privacy layers, and undo position.
@interface RSEFindPass : NSObject
@property(weak) RSECanvas *owner;
@property(strong) id source;
@property(strong) id render;
@property(strong) NSArray<RSEMark *> *marks;
@property(strong) RSShape *shape;
@property(strong) RSWatermark *watermark;
@property CGRect crop;
@property NSUInteger revision;
- (instancetype)initWithCanvas:(RSECanvas *)canvas;
- (BOOL)current;
@end

@implementation RSEFindPass
- (instancetype)initWithCanvas:(RSECanvas *)canvas {
    if ((self = [super init])) {
        _owner = canvas;
        _source = canvas.source;
        _marks = canvas.marks;
        _shape = canvas.shape;
        _watermark = canvas.watermark;
        _crop = canvas.selection;
        _revision = canvas.editRevision;
    }
    return self;
}
- (BOOL)current {
    RSECanvas *v = self.owner;
    return v && v.source == _source && v.marks == _marks && v.shape == _shape &&
        v.watermark == _watermark && v.editRevision == _revision && CGRectEqualToRect(v.selection,_crop) &&
        !v.pinAccess.revoked && !v.working && !v.saving && !v.scrolling &&
        !v.draft && !v.shapeDraft && !v.editingDrag && !v.selecting;
}
@end

// The preview, like RSPinHits, uses bottom-left coordinates. Its only image
// is the protected, full resolution render passed to Vision.
@interface RSEFindImage : NSView
@property(strong) id pixels;
@property(strong) RSPinHits *hits;
@property NSUInteger index;
@property CGRect focus;
@property(copy) NSArray<NSValue *> *erasePreview;
- (NSRect)imageFrame;
@end
@implementation RSEFindImage
- (NSRect)imageFrame {
    CGImageRef image = (__bridge CGImageRef)_pixels;
    if (!image || NSIsEmptyRect(self.bounds)) return NSZeroRect;
    CGFloat w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    CGFloat scale = MIN(NSWidth(self.bounds)/w,NSHeight(self.bounds)/h);
    CGRect focus = _focus;
    if (!CGRectIsEmpty(focus)) {
        CGFloat preferred = MIN(.78*NSWidth(self.bounds)/(w*focus.size.width),
                                .32*NSHeight(self.bounds)/(h*focus.size.height));
        scale = MAX(scale,MIN(6,preferred));
    } else focus = CGRectMake(0,0,1,1);
    w *= scale;
    h *= scale;
    CGFloat x = NSMidX(self.bounds)-w*CGRectGetMidX(focus);
    CGFloat y = NSMidY(self.bounds)-h*CGRectGetMidY(focus);
    return NSMakeRect(w <= NSWidth(self.bounds) ? NSMidX(self.bounds)-w/2 : MIN(0,MAX(NSWidth(self.bounds)-w,x)),
                      h <= NSHeight(self.bounds) ? NSMidY(self.bounds)-h/2 : MIN(0,MAX(NSHeight(self.bounds)-h,y)),w,h);
}
- (void)drawRect:(NSRect)dirty {
    [NSColor.underPageBackgroundColor setFill];
    NSRectFill(self.bounds);
    NSRect frame = self.imageFrame;
    if (NSIsEmptyRect(frame)) return;
    CGContextRef c = NSGraphicsContext.currentContext.CGContext;
    CGContextSaveGState(c);
    CGContextClipToRect(c,NSIntersectionRect(frame,self.bounds));
    CGContextDrawImage(c,frame,(__bridge CGImageRef)_pixels);
    [_hits drawInFrame:frame current:_index];
    if (_erasePreview.count) {
        CGFloat sx = frame.size.width/CGImageGetWidth((__bridge CGImageRef)_pixels);
        CGFloat sy = frame.size.height/CGImageGetHeight((__bridge CGImageRef)_pixels);
        CGContextSetRGBFillColor(c,1,.15,.08,.24);
        CGContextSetRGBStrokeColor(c,.84,.07,0,1);
        for (NSValue *value in _erasePreview) {
            CGRect b = value.rectValue;
            CGRect preview = CGRectMake(NSMinX(frame)+b.origin.x*sx,NSMaxY(frame)-CGRectGetMaxY(b)*sy,
                                        b.size.width*sx,b.size.height*sy);
            CGContextFillRect(c,preview);
            CGContextStrokeRect(c,preview);
        }
    }
    CGContextRestoreGState(c);
}
@end

enum { RSEFindYellow = 0xffdc00 };

// Convert normalized Vision boxes only at the document boundary. Adjacent
// glyphs on a line should produce one editable highlighter, not a mark per
// letter. Fail the entire operation if any box or the mark budget is invalid.
static NSArray<RSEMark *> *rseFindMarks(NSArray<NSValue *> *boxes, CGRect crop, NSUInteger available) {
    if (!boxes.count || boxes.count > RSMaxFindBoxes || CGRectIsEmpty(crop) ||
        !isfinite(crop.origin.x) || !isfinite(crop.origin.y) ||
        !(crop.size.width <= 32768 && crop.size.height <= 32768)) return nil;
    NSMutableArray<RSEMark *> *result = [NSMutableArray array];
    CGRect last = CGRectZero;
    for (NSValue *value in boxes) {
        CGRect b = value.rectValue;
        if (!rsMarkValidBox(b)) return nil;
        CGRect rect = CGRectMake(crop.origin.x + b.origin.x*crop.size.width,
                                 CGRectGetMaxY(crop) - CGRectGetMaxY(b)*crop.size.height,
                                 b.size.width*crop.size.width,b.size.height*crop.size.height);
        rect = CGRectIntersection(crop,CGRectIntegral(rect));
        if (CGRectIsEmpty(rect)) return nil;
        CGFloat line = MIN(CGRectGetHeight(last),CGRectGetHeight(rect));
        CGFloat gap = MAX(CGRectGetMinX(rect)-CGRectGetMaxX(last),CGRectGetMinX(last)-CGRectGetMaxX(rect));
        RSEMark *m = result.lastObject;
        if (m && fabs(CGRectGetMidY(last)-CGRectGetMidY(rect)) <= .35*line && gap <= .2*line) {
            rect = CGRectUnion(last,rect);
        } else {
            if (result.count >= available) return nil;
            m = [RSEMark new];
            m.tool = RSEHighlightBox;
            m.colour = rseRGBColour(RSEFindYellow);
            m.opacity = @40;
            m.weight = 2;
            [result addObject:m];
        }
        m.start = rect.origin;
        m.end = CGPointMake(CGRectGetMaxX(rect),CGRectGetMaxY(rect));
        last = rect;
    }
    return result.copy;
}

// Every search keystroke preflights the full batch without allocating
// vertices. Build editable paths only for the explicitly confirmed marks.
static BOOL rseFindStyleMarks(NSArray<RSEMark *> *groups, RSFindInk ink, NSUInteger available,
                              NSMutableArray<RSEMark *> *result) {
    if (!groups.count || groups.count > available || available > 256 ||
        ink.style < RSFindHighlight || ink.style > RSFindStrike) return NO;
    NSColor *colour = result ? rseRGBColour(rsMarkRGB(ink,RSEFindYellow)) : nil;
    for (RSEMark *group in groups) {
        CGRect rect = rseBounds(group);
        // Leave room for round line caps, and for rseaPaths' one-pixel chord.
        if (ink.style != RSFindHighlight && (rect.size.width < 2 || rect.size.height < 1)) return NO;
        CGFloat width = MIN(rect.size.width-1,rsMarkWidth(rect));
        NSUInteger steps = ink.style == RSFindWave ? rsMarkWaveSteps(rect) : 1;
        // Split unusually long waves only between complete cycles. The final
        // vertex of one part becomes the first vertex of the next one.
        const NSUInteger part = (RSEMaxVertices-1)/8*8;
        NSUInteger count = (steps+part-1)/part;
        if (count > available) return NO;
        available -= count;
        if (!result) continue;
        if (ink.style == RSFindHighlight) {
            RSEMark *mark = [group copy];
            mark.colour = colour;
            [result addObject:mark];
            continue;
        }
        BOOL wave = ink.style == RSFindWave;
        for (NSUInteger first = 0; first < steps; first += part) {
            NSUInteger last = MIN(steps,first+part);
            RSEMark *mark = [RSEMark new];
            mark.tool = wave ? RSEPolyline : RSELine;
            mark.colour = colour;
            mark.weight = width;
            if (wave) mark.path = [NSMutableArray arrayWithCapacity:last-first];
            for (NSUInteger i = first; i <= last; ++i) {
                CGFloat dy = wave ? rsMarkWaveHeight(rect,width,i) :
                    width/2+rsMarkLineOffset(rect,width,ink.style == RSFindStrike);
                CGPoint p = CGPointMake(CGRectGetMinX(rect)+width/2+(rect.size.width-width)*i/steps,
                                        CGRectGetMaxY(rect)-dy);
                if (i == first) mark.start = p;
                else if (wave) [mark.path addObject:[NSValue valueWithPoint:p]];
                if (i == last) mark.end = p;
            }
            [result addObject:mark];
        }
    }
    return YES;
}

enum { RSEFindCopy = 101, RSEFindMark = 103 };

// Both recognition sheets publish at the user's click. Ending a sheet can
// animate and run other events, so its completion must never write the board.
@interface RSERecognitionCopy : NSObject
@property(strong) RSEFindPass *pass;
@property(weak) RSERecognitionField *field;
@property(weak) NSTextField *status;
@property BOOL published;
- (BOOL)publishTo:(NSPasteboard *)board expected:(NSInteger)version paragraphs:(BOOL)paragraphs;
- (void)publish:(NSButton *)sender;
@end
@implementation RSERecognitionCopy
- (BOOL)publishTo:(NSPasteboard *)board expected:(NSInteger)version paragraphs:(BOOL)paragraphs {
    RSERecognitionField *field = _field;
    if (_published || !field || field.hasMarkedText) return NO;
    if (!_pass.current) {
        _status.stringValue = rseBarText(@"画面已变化，请返回后重新识别。",
                                      @"The image changed. Return to the editor and recognize it again.");
        return NO;
    }
    NSString *value = paragraphs ? field.paragraphs : field.string;
    RSEPublish result = rsePublishString(board,version,value,NO);
    if (result == RSEPublished) { _published = YES; return YES; }
    if (result == RSEPublishChanged)
        _status.stringValue = rseBarText(@"剪贴板已变化，未覆盖新内容。确认后可重新复制。",
                                      @"The clipboard changed. New contents kept. Review before retrying.");
    else if (result == RSEPublishEmpty)
        _status.stringValue = rseBarText(@"没有可复制的文字，请检查文字或选区。",
                                      @"No text to copy. Check the text or selection.");
    else _status.stringValue = rseBarText(@"未能复制，文字已保留，请重试。",
                                          @"Copy failed. Your text is still here. Try again.");
    return NO;
}
- (void)publish:(NSButton *)sender {
    NSWindow *sheet = sender.window, *owner = sheet.sheetParent;
    if (_published || !sender.enabled || !owner || owner != rseWindow || _field.window != sheet ||
        _field.hasMarkedText || ([sheet.firstResponder isKindOfClass:NSTextView.class] &&
        [(NSTextView *)sheet.firstResponder hasMarkedText])) return;
    NSPasteboard *board = nil;
    NSInteger version = -1;
    @try { board = NSPasteboard.generalPasteboard; version = board.changeCount; }
    @catch (NSException *error) {}
    if (![sheet makeFirstResponder:nil] || sheet.sheetParent != owner || owner != rseWindow ||
        !owner.visible || owner.miniaturized || !sheet.visible || owner.contentView != _pass.owner ||
        owner.attachedSheet != sheet || _field.window != sheet) return;
    if ([self publishTo:board expected:version paragraphs:sender == _field.joinButton])
        [owner endSheet:sheet returnCode:RSEFindCopy];
}
@end

@class RSEOCRFilter;
@interface RSEFindForm : NSView <NSTextFieldDelegate, NSTextViewDelegate>
@property(strong) RSEFindPass *pass;
@property(strong) RSPinReading *reading;
@property(strong) RSEFindImage *image;
@property(strong) RSERecognitionField *body;
@property(strong) RSERecognitionCopy *publisher;
@property(strong) RSEOCRFilter *filter;
@property(strong) NSTextField *search, *count, *status;
@property(strong) NSButton *previous, *nextHit, *highlight, *markOptions, *overview;
@property(copy) NSString *query;
@property(copy) NSArray<RSEMark *> *highlights;
@property RSFindInk ink, confirmedInk;
@property(weak) RSPinReading *markReading;
@property(strong) RSPinHits *confirmedHits;
- (instancetype)initWithFrame:(NSRect)frame pass:(RSEFindPass *)pass pixels:(id)pixels
                       reading:(RSPinReading *)reading text:(NSString *)text plan:(NSData *)plan;
- (void)refreshQuery;
- (BOOL)matchesOriginal;
- (BOOL)composing;
- (NSMenu *)markMenu;
- (BOOL)confirmHighlights;
- (BOOL)applyHighlights;
- (void)discard;
@end

#import "macos_editor_ocr_filter.h"

@implementation RSEFindForm
- (NSButton *)button:(NSString *)title frame:(NSRect)frame action:(SEL)action {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = frame;
    [self addSubview:button];
    return button;
}
- (instancetype)initWithFrame:(NSRect)frame pass:(RSEFindPass *)pass pixels:(id)pixels
                       reading:(RSPinReading *)reading text:(NSString *)text plan:(NSData *)plan {
    if (!(self = [super initWithFrame:frame])) return nil;
    _pass = pass;
    _reading = reading;
    CGFloat w = NSWidth(frame), h = NSHeight(frame), split = floor(w*.57);
    _search = [NSTextField textFieldWithString:@""];
    _search.frame = NSMakeRect(16,h-43,w-397,26);
    _search.placeholderString = rseBarText(@"在原图中查找 · 区分大小写  ⌘F",@"Find on image · Case-sensitive  ⌘F");
    _search.usesSingleLineMode = YES;
    _search.delegate = self;
    [self addSubview:_search];
    _count = [NSTextField labelWithString:@""];
    _count.frame = NSMakeRect(w-377,h-39,94,19);
    _count.alignment = NSTextAlignmentCenter;
    [self addSubview:_count];
    _previous = [self button:rseBarText(@"上一个",@"Previous") frame:NSMakeRect(w-281,h-46,92,32) action:@selector(step:)];
    _nextHit = [self button:rseBarText(@"下一个",@"Next") frame:NSMakeRect(w-190,h-46,84,32) action:@selector(step:)];
    _previous.toolTip = @"⇧↩  ·  ⇧⌘G";
    _nextHit.toolTip = @"↩  ·  ⌘G";
    _overview = [self button:rseBarText(@"全图",@"Fit Image") frame:NSMakeRect(w-106,h-46,94,32) action:@selector(fit:)];
    _image = [[RSEFindImage alloc] initWithFrame:NSMakeRect(16,129,split-22,h-185)];
    _image.pixels = pixels;
    [self addSubview:_image];
    NSScrollView *pane = [[NSScrollView alloc] initWithFrame:NSMakeRect(split+6,129,w-split-22,h-185)];
    pane.hasVerticalScroller = YES;
    _body = [[RSERecognitionField alloc] initWithFrame:pane.bounds];
    _body.richText = NO;
    _body.verticallyResizable = YES;
    _body.autoresizingMask = NSViewWidthSizable;
    _body.textContainer.widthTracksTextView = YES;
    _body.textContainerInset = NSMakeSize(6,6);
    _body.font = [NSFont systemFontOfSize:15];
    _body.automaticTextCompletionEnabled = NO;
    _body.automaticSpellingCorrectionEnabled = _body.continuousSpellCheckingEnabled = NO;
    _body.automaticTextReplacementEnabled = NO;
    _body.string = text;
    _body.recognized = text;
    _body.delegate = self;
    pane.documentView = _body;
    [self addSubview:pane];
    _status = [NSTextField wrappingLabelWithString:@""];
    _status.frame = NSMakeRect(16,51,w-32,36);
    _status.font = [NSFont systemFontOfSize:12];
    _status.textColor = NSColor.secondaryLabelColor;
    [self addSubview:_status];
    _publisher = [RSERecognitionCopy new];
    _publisher.pass = pass;
    _publisher.field = _body;
    _publisher.status = _status;
    NSButton *back = [self button:rseBarText(@"返回标注",@"Back to Editor") frame:NSMakeRect(10,12,142,32)
                           action:@selector(finish:)];
    back.keyEquivalent = @"\e";
    back.tag = NSModalResponseCancel;
    _highlight = [self button:@"" frame:NSMakeRect(154,12,122,32)
                      action:@selector(finish:)];
    _highlight.tag = RSEFindMark;
    _markOptions = [self button:@"" frame:NSMakeRect(276,12,56,32) action:@selector(showMarkOptions:)];
    _markOptions.refusesFirstResponder = YES;
    rsFindShowMark(_highlight,_markOptions,_ink,RSEFindYellow,rseBarText);
    if (plan.length && plan.length == text.length) {
        _body.plan = plan;
        NSButton *join = [self button:rseBarText(@"段落复制",@"Join Lines") frame:NSMakeRect(w-286,12,136,32)
                                action:@selector(publish:)];
        join.target = _publisher;
        join.keyEquivalent = @"c";
        join.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagOption;
        join.toolTip = rseBarText(@"仅合并选中文字或全文中的同段折行    ⌥⌘C",
            @"Join wrapped lines in the selection or full text    ⌥⌘C");
        _body.joinButton = join;
    }
    NSButton *copy = [self button:rseBarText(@"复制文字",@"Copy Text") frame:NSMakeRect(w-146,12,134,32)
                            action:@selector(publish:)];
    copy.tag = RSEFindCopy;
    copy.target = _publisher;
    copy.toolTip = rseBarText(@"复制右侧全文并关闭。仅复制选中文字请用 ⌘C。",
        @"Copy the full text and close. For selected text only, use ⌘C.");
    _filter = [[RSEOCRFilter alloc] initWithForm:self text:text plan:plan];
    if (_filter) [self addSubview:_filter];
    [self refreshQuery];
    return self;
}
- (NSString *)input { return _search.currentEditor.string ?: _search.stringValue; }
- (BOOL)composing {
    NSTextView *editor = (NSTextView *)_search.currentEditor;
    return _body.hasMarkedText || ([editor isKindOfClass:NSTextView.class] && editor.hasMarkedText);
}
- (BOOL)matchesOriginal {
    return _body.recognized && _body.string.length == _body.recognized.length &&
        [_body.string compare:_body.recognized options:NSLiteralSearch] == NSOrderedSame;
}
- (BOOL)matchesQuery {
    return _pass.current && !self.composing && self.matchesOriginal && _image.hits.count &&
        !_reading.reviewing && [_query isEqual:self.input];
}
- (BOOL)canStyleMatches {
    return self.matchesQuery && _highlights.count && _markOptions.enabled && !_image.hits.truncated &&
        _reading == _markReading && _reading && _pass.render && _pass.render == _image.pixels &&
        !_filter.batch && !_filter.sampling && !_publisher.published;
}
- (NSMenu *)markMenu {
    if (!self.canStyleMatches || _confirmedHits) return nil;
    return rsFindMarkMenu(self,@selector(chooseFindMark:),_image.hits,_ink,RSEFindYellow,rseBarText);
}
- (void)showMarkOptions:(NSButton *)sender {
    if (sender == _markOptions)
        [self.markMenu popUpMenuPositioningItem:nil atLocation:NSMakePoint(0,0) inView:sender];
}
- (void)checkStyle {
    _highlight.enabled = rseFindStyleMarks(_highlights,_ink,256-MIN(_pass.marks.count,256),nil);
    _status.stringValue = _highlight.enabled ? _highlight.toolTip :
        rseBarText(@"识别框过小、缺失或总标注超过 256 项，请更换样式或缩小查找范围。",
            @"Boxes are too small or missing, or the batch exceeds 256 marks. Change style or narrow the search.");
}
- (void)chooseFindMark:(NSMenuItem *)item {
    if (_confirmedHits || !self.canStyleMatches || !rsFindChooseMark(item,_image.hits,&_ink)) return;
    rsFindShowMark(_highlight,_markOptions,_ink,RSEFindYellow,rseBarText);
    [self checkStyle];
}
- (void)locate {
    RSPinHits *hits = _image.hits;
    if (![hits selectIndex:_image.index inReading:_reading]) return;
    NSRange match = _reading.selectionRange;
    _body.selectedRange = match;
    [_body scrollRangeToVisible:match];
    CGRect focus = CGRectNull;
    for (NSValue *value in _reading.selectionBoxes) focus = CGRectUnion(focus,value.rectValue);
    // A partial word may share a Vision rectangle. In that case the reader
    // still outlines the current hit, but there is no exact selection box.
    _image.focus = CGRectIsNull(focus) ? CGRectZero : focus;
    _image.needsDisplay = YES;
    _count.stringValue = [NSString stringWithFormat:@"%lu / %lu%@",(unsigned long)_image.index+1,
        (unsigned long)hits.count,hits.truncated ? @"+" : @""];
}
- (void)refreshQuery {
    [_filter resetPreview];
    if (_image.hits && !self.composing && NSEqualRanges(_body.selectedRange,_reading.selectionRange))
        _body.selectedRange = NSMakeRange(_body.selectedRange.location,0);
    _image.hits = nil;
    _image.index = 0;
    _image.focus = CGRectZero;
    _image.needsDisplay = YES;
    _highlights = nil;
    _markReading = nil;
    _query = nil;
    _count.stringValue = @"";
    _previous.enabled = _nextHit.enabled = _highlight.enabled = _markOptions.enabled = _overview.enabled = NO;
    [_reading clearSelection];
    [_filter refresh];
    NSString *input = self.input;
    if (!_pass.current || _reading.reviewing)
        _status.stringValue = rseBarText(@"画面已变化，请返回后重新识别。",@"The image changed. Return to the editor and recognize it again.");
    else if (self.composing) _status.stringValue = @"";
    else if (!self.matchesOriginal)
        _status.stringValue = rseBarText(@"文字已修改，无法对应原图。可复制修改后的全文。",
            @"Edited text no longer matches the image. You can copy the edited text.");
    else if (input.length > RSMaxFindQuery)
        _status.stringValue = rseBarText(@"关键词过长，请缩短到 256 个字符以内。",@"Shorten the search to 256 characters or fewer.");
    else if (![input stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length)
        _status.stringValue = rseBarText(@"⌘F 查找 · 回车下一个 · ⇧回车上一个。复制文字保留换行，段落复制仅合并同段折行。",
            @"⌘F Find · Return Next · ⇧Return Previous. Copy Text keeps line breaks. Join Lines merges wrapped lines.");
    else {
        _query = input.copy;
        _image.hits = [_reading findLiteral:_query];
        RSPinHits *hits = _image.hits;
        if (hits.count) [self locate];
        _previous.enabled = _nextHit.enabled = hits.count > 1;
        _overview.enabled = hits.count > 0;
        CGImageRef pixels = (__bridge CGImageRef)_image.pixels;
        if (hits.truncated)
            _status.stringValue = rseBarText(@"只显示部分结果，请缩小选区或使用更长的关键词。",
                @"Only some matches are shown. Narrow the selection or use a longer query.");
        else if (!hits.count) _status.stringValue = rseBarText(@"没有匹配的文字",@"No matches");
        else if ((_pass.shape && !_pass.shape.info.polygon) || !pixels || _pass.render != _image.pixels ||
                 CGImageGetWidth(pixels) != _pass.crop.size.width || CGImageGetHeight(pixels) != _pass.crop.size.height)
            _status.stringValue = rseBarText(@"无法对应原图。拼接图请先用 ⌘J 拼接并编辑，再识字。",
                @"Cannot match the source image. For a stitched image, press ⌘J before recognizing text.");
        else {
            _highlights = rseFindMarks(hits.boxes,_pass.crop,256-MIN(_pass.marks.count,256));
            _markReading = _reading;
            _markOptions.enabled = _highlights.count > 0;
            [self checkStyle];
        }
    }
}
- (void)controlTextDidChange:(NSNotification *)note { [self refreshQuery]; }
- (void)textDidChange:(NSNotification *)note { [self refreshQuery]; }
- (void)textViewDidChangeSelection:(NSNotification *)note { [_filter updateSelection]; }
- (void)controlTextDidBeginEditing:(NSNotification *)note {
    NSTextView *editor = (NSTextView *)_search.currentEditor;
    if (![editor isKindOfClass:NSTextView.class]) return;
    editor.automaticTextCompletionEnabled = editor.automaticSpellingCorrectionEnabled = NO;
    editor.automaticQuoteSubstitutionEnabled = editor.automaticDashSubstitutionEnabled = NO;
    editor.continuousSpellCheckingEnabled = editor.automaticTextReplacementEnabled = NO;
}
- (void)step:(id)sender {
    if (_filter.batch) { [self refreshQuery]; return; }
    if (!self.matchesQuery) { [self refreshQuery]; return; }
    NSUInteger n = _image.hits.count;
    _image.index = (_image.index + (sender == _previous ? n-1 : 1)) % n;
    [self locate];
}
- (void)fit:(id)sender {
    _image.focus = CGRectZero;
    _image.needsDisplay = YES;
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)editor doCommandBySelector:(SEL)command {
    if (editor.hasMarkedText) return NO;
    if (command == @selector(insertNewline:) || command == @selector(insertLineBreak:) ||
        command == @selector(insertNewlineIgnoringFieldEditor:)) {
        [self step:(NSApp.currentEvent.modifierFlags & NSEventModifierFlagShift) ? _previous : _nextHit];
        return YES;
    }
    return NO;
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if (!self.composing) {
        NSEventModifierFlags mods = event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagControl |
            NSEventModifierFlagOption | NSEventModifierFlagShift);
        NSString *key = event.charactersIgnoringModifiers.lowercaseString;
        if (mods == NSEventModifierFlagCommand && [key isEqual:@"f"]) {
            [self.window makeFirstResponder:_search];
            [_search selectText:nil];
            return YES;
        }
        if ((mods & ~NSEventModifierFlagShift) == NSEventModifierFlagCommand && [key isEqual:@"g"]) {
            [self step:(mods & NSEventModifierFlagShift) ? _previous : _nextHit];
            return YES;
        }
    }
    return [super performKeyEquivalent:event];
}
- (void)finish:(NSButton *)sender {
    if (self.composing || !sender.enabled) return;
    NSWindow *sheet = self.window, *owner = sheet.sheetParent;
    RSPinHits *hits = _image.hits;
    RSFindInk ink = _ink;
    if (![sheet makeFirstResponder:nil]) return;
    if (sender == _highlight) {
        if (!owner || owner != rseWindow || owner.contentView != _pass.owner || !owner.visible ||
            owner.miniaturized || owner.attachedSheet != sheet || sender.window != sheet || !sheet.visible) return;
        if (hits != _image.hits || ink.style != _ink.style || ink.selected != _ink.selected ||
            ![self confirmHighlights]) { [self refreshQuery]; return; }
    }
    [_filter resetPreview];
    [owner endSheet:sheet returnCode:sender.tag];
}
- (BOOL)confirmHighlights {
    if (_confirmedHits || !self.canStyleMatches || !_highlight.enabled) return NO;
    _confirmedHits = _image.hits;
    _confirmedInk = _ink;
    return YES;
}
- (BOOL)applyHighlights {
    if (!_confirmedHits || _confirmedHits != _image.hits || !self.canStyleMatches ||
        !_highlight.enabled || _confirmedInk.style != _ink.style || _confirmedInk.selected != _ink.selected) return NO;
    RSECanvas *canvas = _pass.owner;
    NSMutableArray<RSEMark *> *batch = [NSMutableArray array];
    if (!rseFindStyleMarks(_highlights,_ink,256-MIN(canvas.marks.count,256),batch)) return NO;
    // Keep every existing protection above the new ink. History retains only
    // normal vector marks, never recognized text or a rendered image.
    NSArray *next = [batch arrayByAddingObjectsFromArray:canvas.marks];
    [canvas updateMarks:next picks:nil];
    return [canvas.marks isEqualToArray:next];
}
- (void)discard {
    [_filter resetPreview];
    [_filter removeFromSuperview];
    _filter = nil;
    _body.delegate = nil;
    _search.delegate = nil;
    _image.pixels = nil;
    _image.hits = nil;
    _confirmedHits = nil;
    _markReading = nil;
    _reading = nil;
    _query = nil;
    _highlights = nil;
    _pass = nil;
    _publisher = nil;
    _body.recognized = nil;
    _body.plan = nil;
    _body.string = _search.stringValue = @"";
}
@end
