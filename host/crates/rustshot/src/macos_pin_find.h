#pragma once
// Private to macos_pin.m. The field belongs to one pin and is never backed
// by the system Find pasteboard, search history or a user preference.
@interface RSPinFind : NSPanel <NSTextFieldDelegate, NSWindowDelegate>
@property(nonatomic,weak) RSPinCanvas *canvas;
@property(nonatomic,strong) RSPinSelection *markSource;
@property(nonatomic) RSFindInk ink;
@property(nonatomic,weak) RSPinReading *reading;
@property(nonatomic) NSUInteger index;
@property(nonatomic) BOOL leaveReading, restoreTemporary, waiting;
@property(nonatomic,strong) NSTextField *field, *status;
@property(nonatomic,strong) NSButton *previous, *nextButton, *selectButton, *highlight, *markOptions;
@property(nonatomic,strong) RSPinHits *hits;
@property(nonatomic,copy) NSString *query;
- (instancetype)initForCanvas:(RSPinCanvas *)canvas;
- (BOOL)current;
- (BOOL)composing;
- (void)focus;
- (void)updateQuery;
- (void)dismiss;
- (void)step:(BOOL)backward;
- (NSArray<NSValue *> *)boxesToMark;
- (NSMenu *)markMenu;
@end

@implementation RSPinFind
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return NO; }
- (BOOL)current {
    RSPinCanvas *view = _canvas;
    RSPinPanel *pin = (RSPinPanel *)view.window;
    return view && view.find == self && pin.contentView == view && pin.visible &&
        !pin.finishingPin && !pin.ignoresMouseEvents && !pin.working && !pin.input &&
        !pin.redacting && !pin.privacy.current && !view.reading.reviewing &&
        view.tool == RSReadText && view.reading == _reading &&
        _markSource.image && pin.picture == _markSource.image && _markSource.png && pin.png == _markSource.png &&
        pin.contentEpoch == _markSource.epoch && shelf().generation == _markSource.generation &&
        !shelf().confirming && !shelf().recent.terminating && [shelf().pins containsObject:pin];
}
- (NSButton *)actionButton:(SEL)action rect:(NSRect)rect {
    NSButton *button = [NSButton buttonWithTitle:@"" target:self action:action];
    button.frame = rect;
    button.refusesFirstResponder = YES;
    [self.contentView addSubview:button];
    return button;
}
- (instancetype)initForCanvas:(RSPinCanvas *)canvas {
    self = [super initWithContentRect:NSMakeRect(0,0,440,80)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskUtilityWindow|
                  NSWindowStyleMaskNonactivatingPanel backing:NSBackingStoreBuffered defer:NO];
    if (!self) return nil;
    RSPinPanel *pin = (RSPinPanel *)canvas.window;
    self.delegate = self;
    self.releasedWhenClosed = NO;
    self.hidesOnDeactivate = NO;
    self.restorable = NO;
    self.movableByWindowBackground = YES;
    self.excludedFromWindowsMenu = YES;
    self.level = pin.level;
    self.sharingType = NSWindowSharingNone;
    _canvas = canvas;
    _markSource = [RSPinSelection sourceForPin:pin];
    _ink = (RSFindInk){RSFindHighlight,canvas.textMarkColor};
    _reading = canvas.reading;
    _waiting = !_reading && (canvas.direct.request || canvas.readingRequest);
    _field = [NSTextField textFieldWithString:@""];
    _field.usesSingleLineMode = YES;
    _field.frame = NSMakeRect(10,45,252,24);
    _field.delegate = self;
    [self.contentView addSubview:_field];
    self.initialFirstResponder = _field;
    _previous = [self actionButton:@selector(previousHit:) rect:NSMakeRect(266,41,84,32)];
    _nextButton = [self actionButton:@selector(nextHit:) rect:NSMakeRect(348,41,84,32)];
    _status = [NSTextField labelWithString:@""];
    _status.frame = NSMakeRect(12,11,157,20);
    _status.font = [NSFont systemFontOfSize:12];
    _status.lineBreakMode = NSLineBreakByTruncatingTail;
    [self.contentView addSubview:_status];
    _selectButton = [self actionButton:@selector(selectHit:) rect:NSMakeRect(171,5,84,32)];
    _highlight = [self actionButton:@selector(markHits:) rect:NSMakeRect(254,5,122,32)];
    _markOptions = [self actionButton:@selector(showMarkOptions:) rect:NSMakeRect(376,5,56,32)];
    [self languageChanged:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(languageChanged:)
        name:RSUILanguageDidChange object:nil];
    return self;
}
- (void)languageChanged:(NSNotification *)note {
    self.title = label(@"在贴图中查找 · Esc 关闭",@"Find in Pin · Esc to close");
    _field.placeholderString = label(@"区分大小写",@"Case-sensitive text");
    _previous.title = label(@"上一个",@"Previous");
    _nextButton.title = label(@"下一个",@"Next");
    _previous.toolTip = @"⇧↩  ·  ⇧⌘G";
    _nextButton.toolTip = @"↩  ·  ⌘G";
    _selectButton.title = label(@"选中",@"Select");
    _selectButton.toolTip = label(@"回到贴图选中文字，可按 ⌘C 复制",@"Select the match on the pin. Use ⌘C to copy it.");
    rsFindShowMark(_highlight,_markOptions,_ink,RSPinFindYellow,label);
    if (note) [self updateControls];
}
- (void)focus {
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) return;
#endif
    if (![self current]) return;
    NSWindow *pin = _canvas.window;
    if (!self.parentWindow) {
        NSRect work = (pin.screen ?: pointerScreen()).visibleFrame;
        NSRect r = pin.frame;
        NSSize size = self.frame.size;
        CGFloat x = NSMidX(r) - size.width/2;
        CGFloat y = NSMinY(r) - size.height - 5;
        if (y < NSMinY(work)) y = NSMaxY(r)+5;
        [self setFrameOrigin:NSMakePoint(clampValue(x,NSMinX(work),NSMaxX(work)-size.width),
            clampValue(y,NSMinY(work),NSMaxY(work)-size.height))];
        [pin addChildWindow:self ordered:NSWindowAbove];
    }
    [self makeKeyAndOrderFront:nil];
    [self makeFirstResponder:_field];
    if (![self composing]) [_field selectText:nil];
}
- (BOOL)composing {
    NSTextView *editor = (NSTextView *)_field.currentEditor;
    return [editor isKindOfClass:NSTextView.class] && editor.hasMarkedText;
}
- (NSString *)input { return _field.currentEditor.string ?: _field.stringValue; }
- (void)updateControls {
    NSUInteger n = _hits.count;
    BOOL active = self.current && !self.composing && _reading && [_query isEqual:self.input];
    _nextButton.enabled = _previous.enabled = active && n > 1;
    _selectButton.enabled = active && n > 0;
    _markOptions.enabled = _highlight.enabled = _selectButton.enabled && self.boxesToMark.count > 0;
    if (_waiting) _status.stringValue = label(@"正在本机识字…",@"Reading locally…");
    else if (!_reading) _status.stringValue = label(@"未识别到文字",@"No text recognized");
    else if (self.input.length > RSMaxFindQuery) _status.stringValue = label(@"最多 256 个 UTF-16 单元",@"Limit: 256 UTF-16 units");
    else if (!_hits) _status.stringValue = label(@"输入查找内容",@"Type to find");
    else if (!n) _status.stringValue = _hits.truncated ? label(@"无法定位",@"No reliable boxes") :
        label(@"没有找到",@"No matches");
    else _status.stringValue = [NSString stringWithFormat:@"%lu / %lu%@",(unsigned long)_index+1,
        (unsigned long)n,_hits.truncated ? label(@" · 仅部分",@" · Partial") : @""];
    _canvas.needsDisplay = YES;
}
- (void)updateQuery {
    _hits = nil;
    _index = 0;
    _query = nil;
    if (self.current && !self.composing && self.input.length <= RSMaxFindQuery) {
        _query = self.input.copy;
        _hits = [_reading findLiteral:_query];
    }
    [self updateControls];
}
- (void)controlTextDidChange:(NSNotification *)notification { [self updateQuery]; }
- (void)controlTextDidBeginEditing:(NSNotification *)notification {
    NSTextView *editor = (NSTextView *)_field.currentEditor;
    if ([editor isKindOfClass:NSTextView.class]) {
        editor.automaticTextCompletionEnabled = NO;
        editor.automaticSpellingCorrectionEnabled = NO;
        editor.continuousSpellCheckingEnabled = NO;
        editor.automaticQuoteSubstitutionEnabled = NO;
        editor.automaticDashSubstitutionEnabled = NO;
        editor.automaticTextReplacementEnabled = NO;
    }
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)editor doCommandBySelector:(SEL)command {
    if (editor.hasMarkedText) return NO;
    if (command == @selector(cancelOperation:)) { [self dismiss]; return YES; }
    if (command == @selector(insertNewline:) || command == @selector(insertLineBreak:) ||
        command == @selector(insertNewlineIgnoringFieldEditor:)) {
        [self step:(NSApp.currentEvent.modifierFlags & NSEventModifierFlagShift) != 0];
        return YES;
    }
    return NO;
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if (!self.composing) {
        NSEventModifierFlags mods = event.modifierFlags & (NSEventModifierFlagCommand |
            NSEventModifierFlagShift | NSEventModifierFlagControl | NSEventModifierFlagOption);
        NSString *key = event.charactersIgnoringModifiers.lowercaseString;
        if (mods == NSEventModifierFlagCommand && [key isEqual:@"f"]) { [self focus]; return YES; }
        if (mods == NSEventModifierFlagCommand && [key isEqual:@"w"]) { [self dismiss]; return YES; }
        if ((mods & ~NSEventModifierFlagShift) == NSEventModifierFlagCommand && [key isEqual:@"g"]) {
            [self step:(mods & NSEventModifierFlagShift) != 0];
            return YES;
        }
    }
    return [super performKeyEquivalent:event];
}
- (void)step:(BOOL)backward {
    if (!self.current || self.composing || !_hits.count || ![_query isEqual:self.input]) return;
    _index = (_index + (backward ? _hits.count-1 : 1)) % _hits.count;
    [self updateControls];
}
- (void)previousHit:(id)sender { [self step:YES]; }
- (void)nextHit:(id)sender { [self step:NO]; }
- (void)selectHit:(id)sender {
    if (!self.current || self.composing || ![_query isEqual:self.input] ||
        ![_hits selectIndex:_index inReading:_reading]) return;
    _leaveReading = YES;
    _restoreTemporary = NO;
    [self dismiss];
}
- (NSArray<NSValue *> *)boxesToMark {
    if (!self.current || self.composing || ![_query isEqual:self.input] || !_reading ||
        _hits.truncated || !_hits.count || _canvas.textTracking || _canvas.readingRequest ||
        _ink.selected != _canvas.textMarkColor || ![_markSource matchesPin:(RSPinPanel *)_canvas.window])
        return nil;
    return _hits.boxes;
}
- (NSMenu *)markMenu {
    if (!_markOptions.enabled || !self.boxesToMark.count) return nil;
    return rsFindMarkMenu(self,@selector(chooseFindMark:),_hits,_ink,RSPinFindYellow,label);
}
- (void)showMarkOptions:(NSButton *)sender {
    if (sender == _markOptions)
        [self.markMenu popUpMenuPositioningItem:nil atLocation:NSMakePoint(0,0) inView:sender];
}
- (void)chooseFindMark:(NSMenuItem *)item {
    if (!_markOptions.enabled || !self.boxesToMark.count || !rsFindChooseMark(item,_hits,&_ink)) return;
    _canvas.textMarkColor = _ink.selected;
    rsFindShowMark(_highlight,_markOptions,_ink,RSPinFindYellow,label);
}
- (void)markHits:(id)sender {
    if (sender != _highlight || !_highlight.enabled || !self.boxesToMark.count) return;
    RSPinPanel *pin = (RSPinPanel *)_canvas.window;
    RSPinHits *hits = _hits;
    RSFindInk ink = _ink;
    [pin makeKeyWindow];
    if (_canvas.find == self && hits == _hits && ink.style == _ink.style && ink.selected == _ink.selected)
        [pin transform:RSMarkHits crop:CGRectZero];
}
- (void)dismiss {
    RSPinCanvas *view = _canvas;
    if (!view || view.find != self) return;
    BOOL leave = _leaveReading && self.current && (_reading || view.readingRequest);
    BOOL temporary = _restoreTemporary && leave && _reading && view.direct.result == _reading;
    [view detachFind];
    if (temporary) view.temporaryReading = YES;
    if (!leave) {
        if (view.direct && !view.reading && !view.readingRequest) [view clearTextMode];
        else [view exitReading:nil];
    }
    if (view.window.visible) {
        [view.window makeKeyWindow];
        [view.window makeFirstResponder:view];
    }
    view.needsDisplay = YES;
}
- (BOOL)windowShouldClose:(NSWindow *)sender { [self dismiss]; return NO; }
- (void)cancelOperation:(id)sender { if (!self.composing) [self dismiss]; }
@end
