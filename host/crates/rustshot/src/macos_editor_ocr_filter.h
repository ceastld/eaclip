#pragma once
// Private to macos_editor_find.h. Row identities always refer to the original
// Vision pass. Its text, measurements and paragraph decisions are immutable.
extern void *rustshot_ocr_filter_new(const uint8_t *,size_t);
extern void rustshot_ocr_filter_free(void *);
extern uint32_t rustshot_ocr_filter_change(void *,uint32_t,size_t,size_t,uint8_t *,size_t);
enum { RSEOmit = 1, RSRestoreLines, RSUndoLines, RSAutoLines, RSManualLine = 2 };

@interface RSEOCRBatch : NSObject
@property(strong) RSEFillJob *job;
@property(copy) NSArray<NSValue *> *targets, *samples;
@property(copy) NSArray<NSNumber *> *colors;
- (int)sample;
@end

@implementation RSEOCRBatch
// No views, Vision requests, dynamic colors or pasteboard access on this worker.
- (int)sample {
    NSMutableArray *colors = [NSMutableArray array];
    for (NSValue *v in _samples) @autoreleasepool {
        if (_job.cancelled) return RSEFillCancelled;
        _job.sample = v.rectValue;
        uint32_t rgb = 0;
        int code = rseFillColor(_job,&rgb);
        if (code) return code;
        _job.knownOpaque = YES;
        [colors addObject:@(rgb)];
    }
    _colors = colors.copy;
    return _job.cancelled ? RSEFillCancelled : RSEFillOK;
}
@end

@interface RSEOCRFilter : NSView {
    void *_model;
}
@property(weak) RSEFindForm *form;
@property(strong) RSPinReading *original;
@property(copy) NSData *plan, *hiddenRows;
@property(copy) NSArray<NSString *> *lines;
@property(strong) NSButton *omit, *restore, *undo, *automatic, *erase;
@property(strong) RSEOCRBatch *batch;
@property BOOL canUndo, hasSuggestions, sampling;
@property NSUInteger manual, revision;
- (instancetype)initWithForm:(RSEFindForm *)form text:(NSString *)text plan:(NSData *)plan;
- (void)updateSelection;
- (void)refresh;
- (void)resetPreview;
- (BOOL)change:(uint32_t)action rows:(NSRange)range;
- (int)prepare:(RSEOCRBatch *)batch;
- (BOOL)commit:(RSEOCRBatch *)batch;
@end

@implementation RSEOCRFilter
- (void)dealloc {
    _batch.job.cancelled = YES;
    rustshot_ocr_filter_free(_model);
}
- (NSButton *)button:(NSString *)title x:(CGFloat)x width:(CGFloat)width action:(SEL)action {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = NSMakeRect(x,0,width,32);
    button.controlSize = NSControlSizeSmall;
    [self addSubview:button];
    return button;
}
- (instancetype)initWithForm:(RSEFindForm *)form text:(NSString *)text plan:(NSData *)plan {
    CGFloat w = NSWidth(form.bounds)-24;
    if (!(self = [super initWithFrame:NSMakeRect(12,91,w,32)])) return nil;
    _original = form.reading;
    if (!text.length || text.length != _original.editorText.length ||
        [text compare:_original.editorText options:NSLiteralSearch] != NSOrderedSame) return nil;
    _lines = [text componentsSeparatedByString:@"\n"];
    if (!_lines.count || _lines.count > 4096) return nil;
    _hiddenRows = [NSMutableData dataWithLength:_lines.count].copy;
    if (![_original editorVisible:_hiddenRows]) return nil;
    _plan = plan.length == text.length ? plan : nil;
    _form = form;
    NSData *suggestions = _original.editorSuggestions;
    if (suggestions.length != _hiddenRows.length) suggestions = _hiddenRows;
    _hasSuggestions = ![suggestions isEqualToData:_hiddenRows];
    _model = rustshot_ocr_filter_new(suggestions.bytes,suggestions.length);
    if (!_model) return nil;
    _omit = [self button:rseBarText(@"排除此行",@"Exclude Line") x:0 width:110 action:@selector(exclude:)];
    _omit.toolTip = rseBarText(@"在右侧放置光标或选中多行，只过滤识别结果。不会修改图片。",
        @"Place the caret or select several lines on the right. Filtering leaves the image intact.");
    _restore = [self button:@"" x:111 width:132 action:@selector(restoreMenu:)];
    _undo = [self button:rseBarText(@"撤销筛选",@"Undo Filter") x:244 width:98 action:@selector(undoLines:)];
    _automatic = [NSButton checkboxWithTitle:rseBarText(@"自动过滤",@"Auto filter") target:self action:@selector(toggleAuto:)];
    _automatic.frame = NSMakeRect(349,4,96,24);
    _automatic.controlSize = NSControlSizeSmall;
    _automatic.toolTip = _hasSuggestions ?
        rseBarText(@"隐藏疑似孤立图标，自动隐藏的行不会被抹去。",@"Hide likely stray icons. Auto-filtered lines are never erased.") :
        rseBarText(@"未发现可自动过滤的图标。",@"No stray icons were identified.");
    [self addSubview:_automatic];
    _erase = [self button:@"" x:w-147 width:147 action:@selector(eraseLines:)];
    _erase.toolTip = rseBarText(@"预览手动排除的行，再确认用附近的背景色覆盖原图文字。⌘Z 撤销整批。",
        @"Preview manually excluded lines, then confirm a local fill with nearby colors. ⌘Z undoes the batch.");
    return self;
}
- (BOOL)current {
    RSEFindForm *f = _form;
    return f && f.pass.current && !f.composing && !f.publisher.published &&
        !f.reading.reviewing && !_original.reviewing && f.matchesOriginal &&
        f.reading.editorText.length == f.body.string.length &&
        [f.body.string compare:f.reading.editorText options:NSLiteralSearch] == NSOrderedSame;
}
- (NSRange)selectedRows {
    NSTextView *body = _form.body;
    NSRange s = body.selectedRange;
    if (body.selectedRanges.count != 1 || s.location > body.string.length ||
        s.length > body.string.length-s.location) return NSMakeRange(0,0);
    NSUInteger offset = 0, first = NSNotFound, end = 0;
    const uint8_t *hidden = _hiddenRows.bytes;
    for (NSUInteger i = 0; i < _lines.count; ++i) {
        if (hidden[i]) continue;
        NSRange line = NSMakeRange(offset,_lines[i].length);
        if (s.length ? NSIntersectionRange(s,line).length > 0 :
            s.location >= offset && s.location <= NSMaxRange(line)) {
            if (first == NSNotFound) first = i;
            end = i+1;
        }
        offset = NSMaxRange(line)+1;
    }
    return first == NSNotFound ? NSMakeRange(0,0) : NSMakeRange(first,end-first);
}
- (void)updateSelection {
    NSRange rows = self.selectedRows;
    _omit.title = rows.length > 1 ? rseBarText(@"排除所选行",@"Exclude Lines") : rseBarText(@"排除此行",@"Exclude Line");
    _omit.enabled = !_sampling && rows.length && self.current;
}
- (void)refresh {
    NSUInteger count = 0;
    _manual = 0;
    const uint8_t *flags = _hiddenRows.bytes;
    for (NSUInteger i = 0; i < _hiddenRows.length; ++i) {
        if (flags[i]) ++count;
        if (flags[i] == RSManualLine) ++_manual;
    }
    BOOL ready = self.current && !_sampling;
    [self updateSelection];
    _restore.title = [NSString stringWithFormat:rseBarText(@"恢复 %lu 行 ▾",@"Restore %lu ▾"),(unsigned long)count];
    _restore.enabled = ready && count;
    _undo.enabled = ready && _canUndo;
    _automatic.enabled = ready && _hasSuggestions;
    _erase.enabled = ready && _manual && _form.pass.render == _form.image.pixels &&
        [_original editorLineRectsForPixels:_form.image.pixels].count == _lines.count;
    _erase.title = _batch ? rseBarText(@"确认抹去",@"Confirm Erase") :
        [NSString stringWithFormat:rseBarText(@"抹去原图 %lu 行…",@"Erase %lu on Image…"),(unsigned long)_manual];
}
- (void)resetPreview {
    _batch.job.cancelled = YES;
    _batch = nil;
    _sampling = NO;
    _form.image.erasePreview = nil;
    _form.image.needsDisplay = YES;
}
// A paragraph may span adjacent kept rows only. Never bridge a deleted row,
// even if the remaining lines happen to have identical text.
- (NSData *)visiblePlan {
    if (!_plan) return nil;
    NSMutableData *next = [NSMutableData data];
    const uint8_t *flags = _hiddenRows.bytes, *plan = _plan.bytes;
    NSUInteger offset = 0;
    for (NSUInteger i = 0; i < _lines.count; ++i) {
        NSUInteger length = _lines[i].length;
        if (!flags[i]) {
            if (next.length) {
                uint8_t join = flags[i-1] ? 0 : plan[offset-1];
                [next appendBytes:&join length:1];
            }
            [next appendBytes:plan+offset length:length];
        }
        offset += length+1;
    }
    return next.copy;
}
- (BOOL)change:(uint32_t)action rows:(NSRange)range {
    if (_sampling || !self.current || range.location > _lines.count || range.length > _lines.count-range.location)
        return NO;
    NSMutableData *state = [NSMutableData dataWithLength:_lines.count];
    uint32_t result = rustshot_ocr_filter_change(_model,action,range.location,NSMaxRange(range),state.mutableBytes,state.length);
    if (!result) return NO;
    RSPinReading *reading = [_original editorVisible:state];
    if (!reading) return NO;
    [self resetPreview];
    ++_revision;
    _hiddenRows = state.copy;
    _canUndo = (result & 2) != 0;
    _automatic.state = (result & 4) ? NSControlStateValueOn : NSControlStateValueOff;
    RSEFindForm *f = _form;
    f.reading = reading;
    f.body.recognized = reading.editorText;
    f.body.plan = self.visiblePlan;
    f.body.string = reading.editorText;
    // Keep the user's place for successive exclusions. The active query, if
    // any, will take precedence and select a match in the projected reading.
    const uint8_t *flags = _hiddenRows.bytes;
    NSUInteger next = 0;
    for (NSUInteger i = 0; i < range.location; ++i)
        if (!flags[i]) next += _lines[i].length+1;
    f.body.selectedRange = NSMakeRange(MIN(next,f.body.string.length),0);
    [f.body scrollRangeToVisible:f.body.selectedRange];
    f.body.joinButton.enabled = f.body.plan.length > 0;
    [f refreshQuery];
    if (!f.body.string.length) f.status.stringValue = rseBarText(@"已过滤全部文字，可恢复行或撤销筛选。",
        @"All lines are filtered. Restore lines or undo the filter.");
    return YES;
}
- (void)exclude:(id)sender { [self change:RSEOmit rows:self.selectedRows]; }
- (void)undoLines:(id)sender { [self change:RSUndoLines rows:NSMakeRange(0,0)]; }
- (void)toggleAuto:(id)sender {
    if (![self change:RSAutoLines rows:NSMakeRange(0,0)])
        _automatic.state = _automatic.state == NSControlStateValueOn ? NSControlStateValueOff : NSControlStateValueOn;
}
- (void)restoreItem:(NSMenuItem *)item {
    if (![item.representedObject isEqual:@(_revision)] || item.tag < 0) return;
    [self change:RSRestoreLines rows:item.tag ? NSMakeRange((NSUInteger)item.tag-1,1) : NSMakeRange(0,_lines.count)];
}
- (void)restoreMenu:(id)sender {
    if (!_restore.enabled || !self.current) return;
    NSMenu *menu = [NSMenu new];
    NSMenuItem *all = [menu addItemWithTitle:rseBarText(@"恢复全部",@"Restore All") action:@selector(restoreItem:) keyEquivalent:@""];
    all.target = self;
    all.representedObject = @(_revision);
    all.tag = 0;
    [menu addItem:NSMenuItem.separatorItem];
    const uint8_t *flags = _hiddenRows.bytes;
    NSMenu *section = menu;
    NSUInteger page = NSNotFound;
    for (NSUInteger i = 0; i < _lines.count; ++i) {
        if (!flags[i]) continue;
        if (_lines.count > 60 && i/50 != page) {
            page = i/50;
            NSString *title = [NSString stringWithFormat:@"%lu–%lu",(unsigned long)(page*50+1),
                (unsigned long)MIN(_lines.count,(page+1)*50)];
            NSMenuItem *group = [menu addItemWithTitle:title action:NULL keyEquivalent:@""];
            section = [NSMenu new];
            group.submenu = section;
        }
        NSString *snippet = _lines[i];
        if (snippet.length > 40) snippet = [[snippet substringToIndex:
            NSMaxRange([snippet rangeOfComposedCharacterSequenceAtIndex:39])] stringByAppendingString:@"…"];
        NSString *label = [NSString stringWithFormat:@"%lu   %@%@",(unsigned long)i+1,
            flags[i] == RSManualLine ? @"" : rseBarText(@"[自动] ",@"[Auto] "),snippet];
        NSMenuItem *item = [section addItemWithTitle:label action:@selector(restoreItem:) keyEquivalent:@""];
        item.target = self;
        item.tag = (NSInteger)i+1;
        item.representedObject = @(_revision);
    }
    [menu popUpMenuPositioningItem:nil atLocation:NSMakePoint(NSMinX(_restore.frame),NSMinY(_restore.frame)) inView:self];
}

// A whole batch must be valid. Never sample through a mask, guess a missing
// location, or use the already-composited preview as a source for local fill.
- (int)prepare:(RSEOCRBatch *)batch {
    RSEFindPass *pass = _form.pass;
    RSECanvas *canvas = pass.owner;
    id pixels = _form.image.pixels;
    NSArray<NSValue *> *rects = [_original editorLineRectsForPixels:pixels];
    CGRect crop = pass.crop;
    if (!self.current || !batch || !pixels || pass.render != pixels || !pass.source || canvas.fillJob ||
        !rects.count || rects.count != _hiddenRows.length || !CGRectEqualToRect(crop,CGRectIntegral(crop)) ||
        CGImageGetWidth((__bridge CGImageRef)pixels) != crop.size.width ||
        CGImageGetHeight((__bridge CGImageRef)pixels) != crop.size.height) return RSEFillCancelled;
    if (pass.shape || pass.watermark || canvas.stitchBase) return RSEFillShape;
    if (!_manual || _manual > 32 || _manual+pass.marks.count > 256) return RSEFillSize;
    NSMutableArray *targets = [NSMutableArray array], *samples = [NSMutableArray array];
    const uint8_t *flags = _hiddenRows.bytes;
    NSUInteger remaining = 32000000;
    for (NSUInteger i = 0; i < rects.count; ++i) {
        if (flags[i] != RSManualLine) continue;
        CGRect local = CGRectInset(rects[i].rectValue,-2,-2);
        CGRect target = CGRectOffset(local,crop.origin.x,crop.origin.y), sample = CGRectZero;
        int code = [canvas checkFill:target sample:&sample];
        if (code) return code;
        CGFloat area = sample.size.width*sample.size.height;
        if (!(area > 0 && area <= remaining)) return RSEFillSize;
        remaining -= (NSUInteger)area;
        CGRect border = CGRectOffset(sample,-crop.origin.x,-crop.origin.y);
        for (NSUInteger j = 0; j < rects.count; ++j) {
            if (j != i && CGRectIntersectsRect(border,rects[j].rectValue)) return RSEFillOverlap;
        }
        [targets addObject:[NSValue valueWithRect:local]];
        [samples addObject:[NSValue valueWithRect:sample]];
    }
    if (targets.count != _manual) return RSEFillCancelled;
    batch.targets = targets;
    batch.samples = samples;
    batch.job = [RSEFillJob new];
    batch.job.source = pass.source;
    batch.job.knownOpaque = canvas.opaqueSource == pass.source;
    return RSEFillOK;
}
- (BOOL)commit:(RSEOCRBatch *)batch {
    RSEOCRBatch *check = [RSEOCRBatch new];
    if (!batch || batch != _batch || batch.job.cancelled || [self prepare:check] ||
        batch.job.source != check.job.source || ![batch.targets isEqualToArray:check.targets] ||
        ![batch.samples isEqualToArray:check.samples] || batch.colors.count != check.targets.count) return NO;
    RSECanvas *canvas = _form.pass.owner;
    CGRect crop = _form.pass.crop;
    NSMutableArray<RSEMark *> *next = [NSMutableArray array];
    for (NSUInteger i = 0; i < batch.targets.count; ++i) {
        CGRect rect = CGRectOffset(batch.targets[i].rectValue,crop.origin.x,crop.origin.y);
        RSEMark *mark = [RSEMark new];
        mark.tool = RSELocalFill;
        mark.start = rect.origin;
        mark.end = CGPointMake(CGRectGetMaxX(rect),CGRectGetMaxY(rect));
        mark.colour = rseRGBColour(batch.colors[i].unsignedIntValue);
        [next addObject:mark];
    }
    [next addObjectsFromArray:canvas.marks];
    [canvas updateMarks:next.copy picks:nil];
    if (![canvas.marks isEqualToArray:next]) return NO;
    canvas.opaqueSource = batch.job.source;
    canvas.hint.stringValue = rseBarText(@"已用背景色覆盖排除的行。⌘Z 整批撤销。",
        @"Filled the excluded lines with nearby colors. ⌘Z undoes this batch.");
    return YES;
}
- (BOOL)attached {
    NSWindow *sheet = self.window, *owner = sheet.sheetParent;
    return sheet.visible && owner && owner == rseWindow && owner.visible && !owner.miniaturized &&
        owner.attachedSheet == sheet && sheet.contentView == _form && owner.contentView == _form.pass.owner;
}
- (void)showFailure:(int)code {
    [self resetPreview];
    [self refresh];
    NSString *message;
    if (code == RSEFillCancelled || code == RSEFillShape)
        message = rseBarText(@"需要当前矩形原图的完整行定位，不能有拼接或水印。筛选结果仍可复制。",
            @"Erasing needs exact lines on the current rectangular image, without stitching or watermarks.");
    else if (code == RSEFillOverlap)
        message = rseBarText(@"文字或背景采样范围与其他行、标注或保护区域重叠，未抹去。请恢复相关行后重试。",
            @"A line or its background touches other text, annotations or masks. Restore those lines and retry.");
    else if (code == RSEFillSize)
        message = rseBarText(@"每批最多 32 行、采样总计 3200 万像素，含已有标注最多 256 项。",
            @"Use at most 32 lines, 32 megapixels of samples and 256 annotations in total.");
    else message = rseFillMessage(code);
    _form.status.stringValue = message;
}
- (void)eraseLines:(NSButton *)sender {
    if (!self.current || _sampling || !sender.enabled || !self.attached ||
        ![self.window makeFirstResponder:nil] || !self.attached) return;
    RSEOCRBatch *batch = [RSEOCRBatch new];
    int code = [self prepare:batch];
    if (code) { [self showFailure:code]; return; }
    if (!_batch || ![_batch.targets isEqualToArray:batch.targets]) {
        _batch = batch;
        _form.image.focus = CGRectZero;
        _form.image.erasePreview = batch.targets;
        _form.image.needsDisplay = YES;
        _form.status.stringValue = rseBarText(@"将用周围背景色覆盖红框内的文字。确认后返回编辑器，可用 ⌘Z 撤销。",
            @"Fill the red boxes with nearby colors? Confirm to return to the editor. Undo with ⌘Z.");
        [self refresh];
        return;
    }
    _batch = batch;
    _sampling = YES;
    [self refresh];
    _form.status.stringValue = rseBarText(@"正在计算背景颜色…  Esc 取消",@"Sampling nearby colors…  Esc cancels");
    __weak RSEOCRFilter *weak = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            int result = RSEFillIncomplete;
            @try { result = [batch sample]; }
            @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                RSEOCRFilter *filter = weak;
                if (!filter || filter.batch != batch || !filter.sampling) return;
                if (result || !filter.attached || ![filter commit:batch]) {
                    [filter showFailure:result ?: RSEFillCancelled];
                    return;
                }
                NSWindow *sheet = filter.window;
                [sheet.sheetParent endSheet:sheet returnCode:NSModalResponseCancel];
            });
        }
    });
}
@end
