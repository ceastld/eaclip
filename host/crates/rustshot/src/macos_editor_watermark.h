// The two editor windows own the same properties strip. AppKit supplies
// the input method and field editor. Rust owns normalization and undo groups.
#pragma once
extern float rustshot_watermark_field_width(bool wide);
extern void *rustshot_watermark_begin(void);
extern void rustshot_watermark_end(void *);
extern uint32_t rustshot_watermark_event(void *, uint32_t, const uint16_t *, size_t, double);

enum { RSWBind, RSWPreviewText, RSWFinish, RSWCommitText, RSWCommitStyle };
enum { RSWInvalid, RSWUnchanged, RSWRecord, RSWMerge };
typedef struct { uint32_t rgb; NSInteger size, opacity, angle; } RSEWatermarkStyle;

@interface RSEWatermarkRow : NSView <NSTextFieldDelegate> {
    void *_session;
    const void *_source;
    NSRect _crop;
    NSUInteger _revision;
    __weak NSArray *_marks;
    __weak RSShape *_shape;
    __weak RSWatermark *_stamp;
    __weak RSEChange *_last;
    NSString *_confirmed;
    RSEWatermarkStyle _style;
    NSInteger _gap;
    RSWPlacement _placement;
    BOOL _updating, _composing;
    RSWatermark *_preview;
    RSEBarButton *_clear, *_color, *_size, *_opacity, *_angle, *_more;
    NSArray<RSEBarButton *> *_swatches;
}
@property(weak) RSECanvas *canvas;
@property(strong) NSTextField *field;
@end

@implementation RSEWatermarkRow
- (BOOL)isFlipped { return YES; }
- (void)dealloc { rustshot_watermark_end(_session); }
- (uint32_t)send:(uint32_t)event line:(NSString *)line at:(double)time {
    unichar buffer[4096];
    if (line.length > 4096) return RSWInvalid;
    [line getCharacters:buffer range:NSMakeRange(0,line.length)];
    return rustshot_watermark_event(_session,event,buffer,line.length,time);
}
- (RSEBarButton *)button:(SEL)action {
    RSEBarButton *b = [RSEBarButton new];
    b.compact = YES;
    b.bordered = NO;
    b.refusesFirstResponder = YES;
    b.target = self;
    b.action = action;
    b.title = @"";
    [self addSubview:b];
    return b;
}
- (instancetype)initWithCanvas:(RSECanvas *)canvas {
    if (!(self = [super initWithFrame:NSZeroRect])) return nil;
    _canvas = canvas;
    _source = (__bridge const void *)canvas.source;
    _crop = canvas.selection;
    _revision = canvas.editRevision;
    _shape = canvas.shape;
    _marks = canvas.marks;
    RSWatermark *stamp = canvas.watermark;
    _stamp = stamp;
    _confirmed = stamp.text ?: @"";
    _style = stamp ? (RSEWatermarkStyle){stamp.rgb,stamp.size,stamp.opacity,stamp.angle}
                   : (RSEWatermarkStyle){0x808080,28,30,-30};
    _gap = stamp ? stamp.gap : 96;
    _placement = stamp ? stamp.placement : RSWTile;
    _session = rustshot_watermark_begin();
    if (![self send:RSWBind line:_confirmed at:0]) return nil;
    _field = [NSTextField textFieldWithString:_confirmed];
    _field.bezelStyle = NSTextFieldRoundedBezel;
    _field.usesSingleLineMode = YES;
    _field.lineBreakMode = NSLineBreakByClipping;
    [(NSTextFieldCell *)_field.cell setScrollable:YES];
    _field.delegate = self;
    [self addSubview:_field];
    _clear = [self button:@selector(clearText:)];
    _clear.image = rseSharedIcon(@(RSECancel));
    _clear.glyphSize = 14;
    _color = [self button:@selector(popup:)];
    NSMutableArray *swatches = [NSMutableArray array];
    for (NSColor *color in canvas.palette) {
        RSEBarButton *b = [self button:@selector(pick:)];
        b.swatch = color;
        b.toolTip = b.accessibilityLabel = [NSString stringWithFormat:@"#%06X",rseColourRGB(color)];
        [swatches addObject:b];
    }
    _swatches = swatches.copy;
    _size = [self button:@selector(popup:)];
    _opacity = [self button:@selector(popup:)];
    _angle = [self button:@selector(popup:)];
    _more = [self button:@selector(advanced:)];
    _more.title = @"…";
    return self;
}
// A delayed menu selection or input event must never edit a different document.
- (BOOL)bound {
    RSECanvas *v = _canvas;
    return v && v.watermarkRow == self && v.tool == RSEWatermark && v.source &&
        _source == (__bridge const void *)v.source && _shape == v.shape && _marks == v.marks &&
        NSEqualRects(_crop,v.selection) && !NSIsEmptyRect(_crop) &&
        (_updating || (_revision == v.editRevision && _stamp == v.watermark));
}
- (BOOL)ready {
    RSECanvas *v = _canvas;
    return !_updating && self.bound && v.canArrangeTools && !v.pinAccess.revoked && !v.rendering &&
        !v.bar.hidden && !v.captureBar.legacy && !self.isHiddenOrHasHiddenAncestor &&
        self.superview == v.captureBar.properties && (!v.window || v.window.contentView == v);
}
- (void)arrange:(CGFloat)width {
    _field.placeholderString = _field.accessibilityLabel = rseBarText(@"水印文字",@"Watermark text");
    _clear.toolTip = _clear.accessibilityLabel = rseBarText(@"清空水印",@"Clear watermark");
    _color.toolTip = _color.accessibilityLabel = rseBarText(@"颜色",@"Color");
    _size.toolTip = _size.accessibilityLabel = rseBarText(@"字号",@"Font size");
    _opacity.toolTip = _opacity.accessibilityLabel = rseBarText(@"不透明度",@"Opacity");
    _angle.toolTip = _angle.accessibilityLabel = rseBarText(@"水印角度",@"Watermark angle");
    _more.toolTip = _more.accessibilityLabel = rseBarText(@"高级设置、图片和位置",@"Advanced, image and position");
    _color.swatch = rseRGBColour(_style.rgb);
    _size.title = [NSString stringWithFormat:@"%ld",(long)_style.size];
    _opacity.title = [NSString stringWithFormat:@"%ld%%",(long)_style.opacity];
    _angle.title = [NSString stringWithFormat:@"%ld°",(long)_style.angle];
    // Leave 12 points at either window edge. Collapse swatches before
    // shrinking the field, and keep every control reachable at 360 pt.
    CGFloat input = rustshot_watermark_field_width(width >= 398);
    _field.frame = NSMakeRect(6,8,input,26);
    _clear.frame = NSMakeRect(8+input,7,28,28);
    CGFloat x = input+38;
    BOOL full = _swatches.count && x + _swatches.count*30 + 178 <= width;
    _color.hidden = full;
    if (!full) {
        _color.frame = NSMakeRect(x,7,28,28);
        x += 30;
    }
    for (RSEBarButton *b in _swatches) {
        b.hidden = !full;
        if (full) {
            b.frame = NSMakeRect(x,7,28,28);
            b.selectedTool = rseColourRGB(b.swatch) == _style.rgb;
            x += 30;
        }
    }
    if (width < 350) x -= 2;
    _size.frame = NSMakeRect(x,5,32,32);
    _opacity.frame = NSMakeRect(x+34,5,44,32);
    _angle.frame = NSMakeRect(x+80,5,46,32);
    _more.frame = NSMakeRect(x+128,7,width < 350 ? 18 : 28,28);
    self.frame = NSMakeRect(0,0,x+(width < 350 ? 150 : 162),42);
    [self.superview setFrameSize:self.frame.size];
    for (NSView *b in self.subviews) if (b != _field) b.needsDisplay = YES;
}
- (RSWatermark *)displayStamp {
    return _composing && self.ready ? _preview : _canvas.watermark;
}
- (void)rewrite:(NSString *)line {
    NSTextView *editor = (NSTextView *)_field.currentEditor;
    _updating = YES;
    if (editor) {
        NSUInteger caret = MIN(editor.selectedRange.location,editor.string.length);
        if (caret <= 4096) caret = rswLine([editor.string substringToIndex:caret]).length;
        editor.string = line;
        editor.selectedRange = NSMakeRange(MIN(caret,line.length),0);
    } else _field.stringValue = line;
    _updating = NO;
}
- (void)finish {
    if (_updating) return;
    _updating = YES;
    [self send:RSWFinish line:nil at:0];
    _last = nil;
    _preview = nil;
    _composing = NO;
    if (_field.currentEditor) [_field abortEditing];
    _field.stringValue = _confirmed;
    _canvas.needsDisplay = YES;
    _updating = NO;
}
- (void)finishCommand {
    NSWindow *owner = self.window;
    NSText *editor = _field.currentEditor;
    BOOL focused = editor && owner.firstResponder == editor && owner.contentView == _canvas;
    [self finish];
    if (focused) [owner makeFirstResponder:_canvas];
}
- (void)detach {
    [self finish];
    _field.delegate = nil;
    [self removeFromSuperview];
    if (_canvas.watermarkRow == self) _canvas.watermarkRow = nil;
}
- (void)focus {
    if (self.ready && self.window && !_field.currentEditor) [self.window makeFirstResponder:_field];
}
- (void)reject {
    [self finish];
    _canvas.hint.stringValue = rseBarText(@"水印文字过长或无法绘制，已保留原水印。",
        @"The watermark is too long or cannot be drawn. The original was kept.");
    _canvas.hint.alphaValue = 1;
}
- (void)update:(NSString *)input command:(uint32_t)command style:(RSEWatermarkStyle)style at:(double)time {
    if (!self.ready) return;
    NSString *line = rswLine(input);
    if (!line) { [self reject]; return; }
    BOOL visible = [line stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet].length > 0;
    RSWatermark *next = visible ? rswMake(line,nil,style.rgb,style.size,style.opacity,style.angle,_gap,_placement) : nil;
    if (visible && !next) { [self reject]; return; }
    RSECanvas *v = _canvas;
    uint32_t op = [self send:command line:line at:time];
    if (op == RSWInvalid) { [self reject]; return; }
    _composing = command == RSWPreviewText;
    _preview = _composing ? next : nil;
    v.needsDisplay = YES;
    if (_composing) return;
    if (command == RSWCommitText && ![line isEqual:input]) [self rewrite:line];
    _style = style;
    _confirmed = line.copy;
    if (op == RSWUnchanged || (!v.watermark && !next)) {
        [self arrange:NSWidth(v.bounds)-24];
        return;
    }
    // Only extend our own most recent replacement. The first insertion,
    // an intervening command, an undo, or a budget eviction splits history.
    RSEChange *change = _last;
    if (op == RSWMerge && change.oldWatermark && change == v.history.lastObject &&
        change.nextWatermark == v.watermark && !v.undone.count) {
        [v.history removeLastObject];
    } else {
        change = [RSEChange new];
        change.oldWatermark = v.watermark;
    }
    change.nextWatermark = next;
    _updating = YES;
    [v recordChange:change];
    _revision = v.editRevision;
    _stamp = v.watermark;
    _last = change;
    _updating = NO;
}
- (void)input:(NSString *)input marked:(BOOL)marked at:(double)time {
    [self update:input command:marked ? RSWPreviewText : RSWCommitText style:_style at:time];
}
- (void)controlTextDidChange:(NSNotification *)note {
    if (note.object != _field || _updating) return;
    NSTextView *editor = (NSTextView *)_field.currentEditor;
    [self input:editor.string ?: _field.stringValue marked:editor.hasMarkedText at:NSProcessInfo.processInfo.systemUptime];
}
- (void)controlTextDidEndEditing:(NSNotification *)note {
    if (note.object == _field && !_updating) [self finish];
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)textView doCommandBySelector:(SEL)selector {
    if (control != _field || textView.hasMarkedText ||
        (selector != @selector(insertNewline:) && selector != @selector(cancelOperation:))) return NO;
    [self finish];
    [self.window makeFirstResponder:_canvas];
    return YES;
}
- (void)clearText:(id)sender {
    if (!self.ready) return;
    if (_composing) [self finish];
    [self rewrite:@""];
    [self update:@"" command:RSWCommitText style:_style at:NSProcessInfo.processInfo.systemUptime];
    [self focus];
}
- (void)advanced:(id)sender {
    if (!self.ready) return;
    [self finish];
    [_canvas editWatermark];
}
- (void)pick:(RSEBarButton *)sender {
    if (!self.ready || _composing || sender.hidden || ![_swatches containsObject:sender]) return;
    RSEWatermarkStyle style = _style;
    style.rgb = rseColourRGB(sender.swatch);
    if (style.rgb != _style.rgb)
        [self update:_confirmed command:RSWCommitStyle style:style at:NSProcessInfo.processInfo.systemUptime];
}
- (void)choose:(NSMenuItem *)item {
    NSArray *info = item.representedObject;
    if (!self.ready || _composing || [info[0] unsignedIntegerValue] != _revision) return;
    RSEWatermarkStyle style = _style;
    NSInteger value = [info[1] integerValue];
    if (item.tag == 1) style.size = value;
    else if (item.tag == 2) style.opacity = value;
    else if (item.tag == 3) style.angle = value;
    else if (item.tag == 4) style.rgb = (uint32_t)value;
    else return;
    if (style.size == _style.size && style.opacity == _style.opacity && style.angle == _style.angle &&
        style.rgb == _style.rgb) return;
    [self update:_confirmed command:RSWCommitStyle style:style at:NSProcessInfo.processInfo.systemUptime];
}
- (NSMenu *)choices:(RSEBarButton *)sender {
    NSArray *values;
    NSInteger current, tag;
    NSString *suffix;
    if (sender == _size) {
        values = @[@12,@18,@24,@28,@32,@40,@48,@56,@72,@96];
        tag = 1; current = _style.size; suffix = @"";
    } else if (sender == _opacity) {
        values = @[@10,@20,@30,@35,@50,@65,@75,@90,@100];
        tag = 2; current = _style.opacity; suffix = @"%";
    } else if (sender == _angle) {
        values = @[@-90,@-60,@-45,@-30,@-15,@0,@15,@30,@45,@60,@90];
        tag = 3; current = _style.angle; suffix = @"°";
    } else {
        NSMutableArray *colors = [NSMutableArray array];
        for (RSEBarButton *b in _swatches) [colors addObject:@(rseColourRGB(b.swatch))];
        values = colors;
        tag = 4; current = _style.rgb; suffix = @"";
    }
    NSMenu *menu = [NSMenu new];
    if (![values containsObject:@(current)]) values = [values arrayByAddingObject:@(current)];
    for (NSNumber *number in values) {
        NSString *label = tag == 4 ? [NSString stringWithFormat:@"#%06X",number.unsignedIntValue] :
            [number.stringValue stringByAppendingString:suffix];
        NSMenuItem *item = [menu addItemWithTitle:label action:@selector(choose:) keyEquivalent:@""];
        item.target = self;
        item.tag = tag;
        item.representedObject = @[@(_revision),number];
        item.state = current == number.integerValue ? NSControlStateValueOn : NSControlStateValueOff;
    }
    return menu;
}
- (void)popup:(RSEBarButton *)sender {
    if (self.ready && !_composing)
        [[self choices:sender] popUpMenuPositioningItem:nil atLocation:NSMakePoint(NSMinX(sender.frame),NSMaxY(sender.frame)+3)
            inView:self];
}
@end
