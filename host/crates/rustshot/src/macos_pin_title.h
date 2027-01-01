#pragma once

// Included by macos_pin.m. Only explicitly committed labels live here.
// Neither a panel title nor an image representation ever contains this text.
extern int32_t rustshot_pin_title(const uint8_t *,size_t,uint8_t *,size_t);
extern bool rustshot_pin_title_origin(const double *,const double *,uint32_t,uint32_t,bool,double *);

enum { RSPinTitleMaxBytes = 1024, RSTitleEdit = 7701, RSTitleAbove, RSTitleClear };

static NSString *pinTitleNormalized(NSString *draft) {
    if (!draft || draft.length > 16384) return nil;
    NSData *utf8 = [draft dataUsingEncoding:NSUTF8StringEncoding];
    if (!utf8) return nil;
    uint8_t result[RSPinTitleMaxBytes];
    int32_t n = rustshot_pin_title(utf8.bytes,utf8.length,result,sizeof(result));
    return n < 0 ? nil : [[NSString alloc] initWithBytes:result length:(NSUInteger)n
                                               encoding:NSUTF8StringEncoding];
}

static NSRect pinTitleFrame(NSRect pin, NSRect work, NSString *text, BOOL above) {
    if (!text.length || NSIsEmptyRect(work) || NSIsEmptyRect(pin)) return NSZeroRect;
    NSSize size = [text sizeWithAttributes:@{NSFontAttributeName:[NSFont systemFontOfSize:13]}];
    CGFloat width = MIN(360,ceil(size.width)+16), height = ceil(size.height)+6;
    double owner[] = {pin.origin.x,pin.origin.y,pin.size.width,pin.size.height};
    double bounds[] = {work.origin.x,work.origin.y,work.size.width,work.size.height};
    double point[2];
    if (!(width >= 16 && width <= 360 && height >= 12 && height <= 128) ||
        !rustshot_pin_title_origin(owner,bounds,(uint32_t)width,(uint32_t)height,above,point))
        return NSZeroRect;
    return NSMakeRect(point[0],point[1],width,height);
}

@interface RSPinTitleStrip : NSPanel
@end
@implementation RSPinTitleStrip
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface RSPinTitleCard : NSView
@property(nonatomic,copy) NSString *value;
@end
@implementation RSPinTitleCard
- (void)drawRect:(NSRect)rect {
    NSBezierPath *shape = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,.5,.5)
                                                          xRadius:6 yRadius:6];
    [NSColor.windowBackgroundColor setFill];
    [shape fill];
    [NSColor.separatorColor setStroke];
    [shape stroke];
    NSMutableParagraphStyle *format = [NSMutableParagraphStyle new];
    format.alignment = NSTextAlignmentCenter;
    format.lineBreakMode = NSLineBreakByTruncatingTail;
    [_value drawInRect:NSInsetRect(self.bounds,8,3) withAttributes:@{
        NSFontAttributeName:[NSFont systemFontOfSize:13], NSForegroundColorAttributeName:NSColor.labelColor,
        NSParagraphStyleAttributeName:format
    }];
}
@end

@interface RSPinTitle : NSObject <NSTextFieldDelegate>
@property(nonatomic,weak) RSPinPanel *owner;
@property(nonatomic,copy) NSString *value;
@property(nonatomic) BOOL above, suspended;
@property(nonatomic) NSUInteger revision, editGeneration, editEpoch;
@property(nonatomic,strong) RSPinTitleStrip *strip;
@property(nonatomic,strong) NSTextField *field;
@property(nonatomic) NSWindowSharingType priorSharing;
- (instancetype)initWithPin:(RSPinPanel *)pin;
- (void)addTo:(NSMenu *)menu;
- (void)sync;
- (void)conceal;
- (void)begin;
- (BOOL)finish:(BOOL)commit;
- (BOOL)key:(NSEvent *)event;
- (void)updateLanguage;
@end

static RSPinTitle *pinTitles(RSPinPanel *pin) {
    if (!pin.titleUI) pin.titleUI = [[RSPinTitle alloc] initWithPin:pin];
    return pin.titleUI;
}

@implementation RSPinTitle
- (instancetype)initWithPin:(RSPinPanel *)pin {
    if (!(self = [super init])) return nil;
    _owner = pin;
    for (NSNotificationName name in @[NSWindowDidMoveNotification,NSWindowDidResizeNotification,
        NSWindowDidChangeScreenNotification,NSWindowDidChangeOcclusionStateNotification,
        NSWindowDidMiniaturizeNotification,NSWindowDidDeminiaturizeNotification]) {
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(relayout:) name:name object:pin];
    }
    return self;
}
- (void)relayout:(NSNotification *)note { [self sync]; }
- (void)conceal {
    RSPinTitleStrip *strip = _strip;
    if (!strip) return;
    _strip = nil;
    ((RSPinTitleCard *)strip.contentView).value = nil;
    [strip.parentWindow removeChildWindow:strip];
    [strip orderOut:nil];
    [strip close];
}
- (BOOL)presentable {
    RSPinPanel *pin = _owner;
    RSPinCanvas *canvas = (RSPinCanvas *)pin.contentView;
    return pin && pin.titleUI == self && !_suspended && pin.visible && !pin.miniaturized && !pin.compact &&
        !pin.finishingPin && !pin.redacting && !pin.privacy.current && !pin.comparison &&
        !pin.input && !pin.scan && !pin.attachedSheet && (pin.png.length || pin.text.length) &&
        !canvas.reading.reviewing && !canvas.tool && !canvas.find && !canvas.readingRequest &&
        !shelf().recent.terminating && [shelf().pins containsObject:pin];
}
- (BOOL)editable {
    RSPinPanel *pin = _owner;
    return self.presentable && !pin.ignoresMouseEvents && !pin.editingAccess &&
        !shelf().confirming && !shelf().recent.restoring && !shelf().batchActive &&
        !shelf().manager.attachedSheet && pin.working == (_field != nil);
}
- (void)sync {
    RSPinPanel *pin = _owner;
    if (!_value.length || _field || pin.working || !self.presentable) { [self conceal]; return; }
#ifdef RUSTSHOT_SMOKE
    BOOL hiddenFixture = pinDirectFixture;
#else
    BOOL hiddenFixture = NO;
#endif
    if (!hiddenFixture && (!pin.screen || !(pin.occlusionState & NSWindowOcclusionStateVisible))) {
        [self conceal];
        return;
    }
    NSRect work = hiddenFixture ? NSMakeRect(-1000,-1000,2400,2400) : pin.screen.visibleFrame;
    NSRect frame = pinTitleFrame(pin.frame,work,_value,_above);
    if (NSIsEmptyRect(frame)) { [self conceal]; return; }
    if (!_strip) {
        _strip = [[RSPinTitleStrip alloc] initWithContentRect:frame
            styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
            backing:NSBackingStoreBuffered defer:NO];
        _strip.releasedWhenClosed = NO;
        _strip.excludedFromWindowsMenu = YES;
        _strip.restorable = NO;
        _strip.sharingType = NSWindowSharingNone;
        _strip.ignoresMouseEvents = YES;
        _strip.opaque = NO;
        _strip.backgroundColor = NSColor.clearColor;
        _strip.hasShadow = NO;
        _strip.hidesOnDeactivate = NO;
        _strip.collectionBehavior = pin.collectionBehavior;
        _strip.contentView = [[RSPinTitleCard alloc] initWithFrame:_strip.contentView.bounds];
    }
    RSPinTitleCard *card = (RSPinTitleCard *)_strip.contentView;
    if (![card.value isEqual:_value]) {
        card.value = _value;
        card.needsDisplay = YES;
    }
    _strip.alphaValue = pin.alphaValue;
    _strip.level = pin.level;
    if (!NSEqualRects(frame,_strip.frame)) [_strip setFrame:frame display:NO];
    if (hiddenFixture) return;
    if (!_strip.parentWindow) [pin addChildWindow:_strip ordered:NSWindowAbove];
    if (!_strip.visible) [_strip orderFrontRegardless];
}
- (NSArray *)ticket {
    return @[@(shelf().generation),@(_owner.contentEpoch),@(_revision)];
}
- (void)addTo:(NSMenu *)menu {
    BOOL enabled = !_field && self.editable;
    NSMenuItem *edit = menuAction(menu,label(@"设置标题…  F2",@"Set Title…  F2"),self,@selector(command:));
    edit.tag = RSTitleEdit;
    edit.enabled = enabled;
    edit.representedObject = self.ticket;
    edit.toolTip = label(@"标题最多 256 个字符，留空隐藏。复制和保存图片不带标题。",
                         @"Up to 256 characters. Leave blank to hide. Copied and saved images omit the title.");
    if (!_value.length || !enabled) return;
    NSMenuItem *position = menuAction(menu,label(@"标题在上方",@"Title Above Pin"),self,@selector(command:));
    position.tag = RSTitleAbove;
    position.state = _above ? NSControlStateValueOn : NSControlStateValueOff;
    position.representedObject = edit.representedObject;
    NSMenuItem *clear = menuAction(menu,label(@"清除标题",@"Clear Title"),self,@selector(command:));
    clear.tag = RSTitleClear;
    clear.representedObject = edit.representedObject;
}
- (void)command:(NSMenuItem *)item {
    if (!item.enabled || item.target != self || _field || !self.editable ||
        ![item.representedObject isEqual:self.ticket]) return;
    if (item.tag == RSTitleEdit) { [self begin]; return; }
    if (item.tag == RSTitleAbove) _above = !_above;
    else if (item.tag == RSTitleClear) { _value = nil; _above = NO; }
    else return;
    ++_revision;
    [self sync];
}
- (void)updateLanguage {
    _field.placeholderString = label(@"贴图标题（留空隐藏）",@"Pin title (empty hides it)");
    _field.toolTip = label(@"回车确认，Esc 取消，最多 256 个字符。",@"Return saves. Esc cancels. Up to 256 characters.");
}
- (void)begin {
    RSPinPanel *pin = _owner;
    if (_field || !self.editable) return;
    NSTextField *field = [NSTextField textFieldWithString:_value ?: @""];
    if (!field) return;
    [self conceal];
    ++_revision;
    _editGeneration = shelf().generation;
    _editEpoch = pin.contentEpoch;
    _priorSharing = pin.sharingType;
    pin.sharingType = NSWindowSharingNone;
    _field = field;
    _field.delegate = self;
    _field.usesSingleLineMode = YES;
    [_field.cell setScrollable:YES];
    _field.allowsEditingTextAttributes = NO;
    _field.importsGraphics = NO;
    [self updateLanguage];
    NSRect bounds = pin.contentView.bounds;
    CGFloat width = MIN(320,MAX(1,NSWidth(bounds)-12));
    _field.frame = NSMakeRect(floor((NSWidth(bounds)-width)/2),_above ? NSHeight(bounds)-32 : 6,width,26);
    _field.autoresizingMask = NSViewMinXMargin | NSViewMaxXMargin | (_above ? NSViewMinYMargin : NSViewMaxYMargin);
    ++pendingPinEdits;
    pin.working = YES;
    [pin.contentView addSubview:_field];
    [pin makeKeyWindow];
    if (![pin makeFirstResponder:_field]) { [self finish:NO]; return; }
    NSTextView *editor = (NSTextView *)_field.currentEditor;
    if (editor) editor.selectedRange = NSMakeRange(0,editor.string.length);
    pin.contentView.needsDisplay = YES;
    [shelf() refresh];
}
- (BOOL)finish:(BOOL)commit {
    NSTextField *field = _field;
    if (!field) return NO;
    RSPinPanel *pin = _owner;
    NSTextView *editor = (NSTextView *)field.currentEditor;
    BOOL valid = commit && self.editable && _editGeneration == shelf().generation &&
        pin.contentEpoch == _editEpoch && !editor.hasMarkedText;
    NSString *value = valid ? pinTitleNormalized(editor.string ?: field.stringValue) : nil;
    _field = nil;
    field.delegate = nil;
    [editor.undoManager removeAllActionsWithTarget:editor];
    [field abortEditing];
    field.stringValue = @"";
    [field removeFromSuperview];
    if (value) {
        _value = value.length ? value : nil;
        if (!_value) _above = NO;
    }
    pin.sharingType = _priorSharing;
    pin.working = NO;
    --pendingPinEdits;
    if (pin.keyWindow && !_suspended && !pin.finishingPin) [pin makeFirstResponder:pin.contentView];
    pin.contentView.needsDisplay = YES;
    [self sync];
    [shelf() refresh];
    if (valid && !value) [shelf() report:label(@"标题输入过长或无法读取，原标题未变。",
        @"The title input is too long or unreadable. The previous title was kept.")];
    return value != nil;
}
- (void)controlTextDidBeginEditing:(NSNotification *)note {
    if (note.object != _field) return;
    NSTextView *editor = (NSTextView *)_field.currentEditor;
    editor.automaticQuoteSubstitutionEnabled = NO;
    editor.automaticDashSubstitutionEnabled = NO;
    editor.automaticSpellingCorrectionEnabled = NO;
    editor.automaticTextReplacementEnabled = NO;
    editor.automaticTextCompletionEnabled = NO;
    editor.allowsUndo = YES;
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)editor doCommandBySelector:(SEL)selector {
    if (control != _field || editor.hasMarkedText) return NO;
    if (selector == @selector(insertNewline:) || selector == @selector(cancelOperation:)) {
        [self finish:selector == @selector(insertNewline:)];
        return YES;
    }
    return NO;
}
- (void)controlTextDidEndEditing:(NSNotification *)note {
    if (_field && note.object == _field) [self finish:YES];
}
- (BOOL)key:(NSEvent *)event {
    NSTextView *editor = (NSTextView *)_field.currentEditor;
    if (!editor || !_owner.keyWindow || _owner.firstResponder != editor || editor.hasMarkedText) return NO;
    NSEventModifierFlags mask = event.modifierFlags & (NSEventModifierFlagCommand |
        NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift);
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    if ([key isEqual:@"z"] && (mask & ~NSEventModifierFlagShift) == NSEventModifierFlagCommand) {
        if (mask & NSEventModifierFlagShift) [editor.undoManager redo];
        else [editor.undoManager undo];
        return YES;
    }
    if (mask != NSEventModifierFlagCommand) return NO;
    if ([key isEqual:@"a"]) [editor selectAll:nil];
    else if ([key isEqual:@"v"]) [editor pasteAsPlainText:nil];
    else if ([key isEqual:@"x"]) [editor cut:nil];
    else if ([key isEqual:@"c"]) [editor copy:nil];
    else return NO;
    return YES;
}
@end
