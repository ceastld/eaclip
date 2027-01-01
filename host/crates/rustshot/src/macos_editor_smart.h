#pragma once
#import "macos_pin_ocr.h"

// Optional effects live only for this exact checked set. The image is made
// with the same frozen marks handed to updateMarks upon a physical click.
@interface RSESmartPreview : NSObject
@property(copy) NSArray<RSEMark *> *covers, *marks;
@property(strong) id pixels;
@property RSETool tool;
@property BOOL confirmed;
@end
@implementation RSESmartPreview
@end

// The worker only receives immutable source data and cancelable requests.
// All checkbox, effect and approval state belongs to the main thread.
@interface RSESmartPass : NSObject
@property(strong) id source;
@property(strong) NSArray<RSEMark *> *marks;
@property(strong) RSShape *shape;
@property(strong) RSWatermark *watermark;
@property CGRect crop;
@property(atomic) BOOL cancelled;
@property(strong) VNRecognizeTextRequest *request;
@property(strong) RSPinReading *reading;
@property(copy) NSArray<RSEMark *> *covers;
@property BOOL includesLens;
@property NSUInteger revision;
@property(strong) RSEFillJob *opacityCheck;
@property(copy) BOOL (^effectCurrent)(void);
@property(copy) BOOL (^fillSample)(CGRect,CGRect *);
@property BOOL offersEffects;
@property(strong) RSESmartPreview *preview;
- (id)renderInput;
- (BOOL)prepareReview:(RSPinReading *)reading;
- (NSArray<RSEMark *> *)selection;
- (BOOL)previewEffect:(RSETool)tool;
- (BOOL)previewCurrent;
@end

@implementation RSESmartPass
- (id)renderInput {
    // Render the protected image, never an underlying screenshot or scaled view.
    // Polygon holes are transparent. A packed multi-selection must be edited
    // as a stitched image first: its output has a different coordinate system.
    if (self.cancelled || (self.shape && !self.shape.info.polygon)) return nil;
    CGImageRef source = (__bridge CGImageRef)self.source;
    id pixels = self.shape ? rseRenderSelection(source,self.crop,self.marks,self.shape,self.watermark) :
                             rseComposite(source,self.crop,self.marks,self.watermark);
    CGImageRef image = (__bridge CGImageRef)pixels;
    return image && CGImageGetWidth(image) == self.crop.size.width &&
           CGImageGetHeight(image) == self.crop.size.height ? pixels : nil;
}
- (BOOL)prepareReview:(RSPinReading *)reading {
    if (self.cancelled || self.reading || !reading.canReview) return NO;
    CGRect crop = self.crop;
    NSMutableArray<NSValue *> *lenses = [NSMutableArray array];
    for (RSEMark *m in self.marks)
        if (m.tool == RSELens && rseLensSafe(m,crop,self.shape,self.marks,nil))
            [lenses addObject:[NSValue valueWithRect:rseFrame(m)]];
    NSMutableArray *covers = [NSMutableArray arrayWithCapacity:reading.matchCount];
    for (NSUInteger i=0; i<reading.matchCount; ++i) {
        CGRect b = [reading boxAt:i];
        if (CGRectIsEmpty(b) || !CGRectContainsRect(CGRectMake(0,0,1,1),b)) return NO;
        // Vision is normalized bottom-left. Canvas geometry is top-left in
        // full-resolution source pixels, including a nonzero crop origin.
        CGRect box = CGRectMake(crop.origin.x + b.origin.x*crop.size.width,
                                CGRectGetMaxY(crop) - CGRectGetMaxY(b)*crop.size.height,
                                b.size.width*crop.size.width,b.size.height*crop.size.height);
        box = CGRectIntersection(CGRectIntegral(box),crop);
        if (CGRectIsEmpty(box)) return NO;
        // A new cover disables any lens it touches. Cover the lens as well,
        // otherwise unzoomed text could reappear outside its detected position.
        BOOL expanded;
        do {
            expanded = NO;
            for (NSValue *value in lenses) {
                CGRect frame = value.rectValue;
                if (CGRectIntersectsRect(frame,box) && !CGRectContainsRect(box,frame)) {
                    box = CGRectUnion(box,frame);
                    self.includesLens = expanded = YES;
                }
            }
        } while (expanded);
        RSEMark *m = [RSEMark new];
        m.tool = RSECover;
        m.colour = NSColor.blackColor;
        m.start = box.origin;
        m.end = CGPointMake(CGRectGetMaxX(box),CGRectGetMaxY(box));
        [covers addObject:m];
    }
    [reading beginReview]; // nothing checked until the user chooses
    if (!reading.reviewing) return NO;
    self.reading = reading;
    self.covers = covers;
    // Decide for the entire review, before deduplication. An ID may share
    // a box with another match or be unchecked. Neither permits a filter.
    BOOL offer = self.opacityCheck.knownOpaque && self.effectCurrent && self.effectCurrent() &&
        !self.includesLens && !self.shape && !self.watermark && !self.marks.count;
    for (NSUInteger i=0; offer && i<covers.count; ++i) {
        NSUInteger kind = [reading kindAt:i];
        CGRect box = rseFrame(covers[i]);
        offer = (kind == 1 || kind == 2) && rseSampleInside(box,crop,nil);
        for (NSUInteger j=0; offer && j<i; ++j)
            if (CGRectIntersectsRect(box,rseFrame(covers[j]))) offer = NO;
    }
    self.offersEffects = offer;
    return YES;
}
- (NSArray<RSEMark *> *)selection {
    if (self.cancelled || !self.reading.reviewing || self.covers.count != self.reading.matchCount)
        return @[];
    NSMutableSet *seen = [NSMutableSet set];
    NSMutableArray *picked = [NSMutableArray array];
    for (NSUInteger i=0; i<self.covers.count; ++i) {
        if (![self.reading isChecked:i]) continue;
        RSEMark *m = self.covers[i];
        NSValue *key = [NSValue valueWithRect:rseFrame(m)];
        if ([seen containsObject:key]) continue;
        [seen addObject:key];
        [picked addObject:m];
    }
    return picked;
}
- (BOOL)previewCurrent {
    return self.preview && self.offersEffects && self.effectCurrent && self.effectCurrent() &&
        self.opacityCheck.knownOpaque && self.opacityCheck.source == self.source &&
        self.reading.reviewing && !self.cancelled && self.preview.pixels &&
        [self.preview.covers isEqualToArray:self.selection];
}
- (BOOL)previewEffect:(RSETool)tool {
    self.preview = nil;
    if (!self.offersEffects || !self.effectCurrent || !self.effectCurrent() ||
        !self.opacityCheck.knownOpaque || self.opacityCheck.source != self.source ||
        (tool != RSEMosaic && tool != RSEBlur && tool != RSELocalFill)) return NO;
    NSArray<RSEMark *> *picked = self.selection;
    if (!picked.count || picked.count+self.marks.count > 256) return NO;
    CGImageRef source = (__bridge CGImageRef)self.source;
    NSMutableArray *batch = [NSMutableArray array];
    // Keep synchronous sheet work bounded. Never show or commit a partial
    // batch on missing background, an unsafe sample or a texture limit.
    CGFloat remaining = 1000000;
    for (RSEMark *cover in picked) {
        CGRect box = rseFrame(cover);
        if (!rseSampleInside(box,self.crop,nil)) return NO;
        remaining -= box.size.width*box.size.height;
        if (remaining < 0) return NO;
        RSEMark *m = [RSEMark new];
        m.tool = tool;
        m.start = box.origin;
        m.end = CGPointMake(CGRectGetMaxX(box),CGRectGetMaxY(box));
        m.opacity = @100;
        if (tool == RSELocalFill) {
            CGRect sample = CGRectZero;
            if (!self.fillSample || !self.fillSample(box,&sample)) return NO;
            // Even an unchecked match must not supply the background color.
            for (RSEMark *other in self.covers)
                if (other != cover && CGRectIntersectsRect(sample,rseFrame(other))) return NO;
            RSEFillJob *job = [RSEFillJob new];
            job.source = self.source;
            job.knownOpaque = YES;
            job.selection = self.crop;
            job.target = box;
            job.sample = sample;
            uint32_t rgb = 0;
            if (rseFillColor(job,&rgb) != RSEFillOK) return NO;
            m.colour = [NSColor colorWithSRGBRed:((rgb>>16)&255)/255. green:((rgb>>8)&255)/255.
                                            blue:(rgb&255)/255. alpha:1];
        } else {
            // Match the default 16 px block. Never inherit brush size,
            // opacity, rounded corners or a previous redaction preference.
            m.weight = tool == RSEMosaic ? 4 : 16;
            m.filterFrame = box;
            m.mosaic = rseFilterTexture(m,source,self.crop,nil,batch);
            if (!m.mosaic) return NO;
        }
        [batch addObject:m];
    }
    RSESmartPreview *result = [RSESmartPreview new];
    result.covers = picked;
    result.marks = batch;
    result.tool = tool;
    result.pixels = rseRenderSelection(source,self.crop,result.marks,nil,nil);
    if (!result.pixels || !self.effectCurrent || !self.effectCurrent() ||
        ![picked isEqualToArray:self.selection]) return NO;
    self.preview = result;
    return YES;
}
@end

// The image view and checkbox list share a single review state. Repaint
// through the exporter so a newly blocked lens or blur also changes here.
@interface RSESmartImage : NSView
@property(strong) RSESmartPass *pass;
@property(weak) RSESmartPreview *shown;
@property NSUInteger focusIndex;
@property(copy) void (^choose)(NSUInteger);
- (CGRect)imageFrame;
- (NSUInteger)matchAtPoint:(CGPoint)p;
@end
@implementation RSESmartImage
- (BOOL)isFlipped { return YES; }
- (CGRect)imageFrame {
    CGRect crop = self.pass.crop, area = NSInsetRect(self.bounds,8,8);
    CGFloat scale = MIN(area.size.width/crop.size.width,area.size.height/crop.size.height);
    CGRect target = crop;
    if (self.focusIndex < self.pass.covers.count) {
        target = rseFrame(self.pass.covers[self.focusIndex]);
        scale = MAX(scale,MIN(6,MIN(area.size.width*.8/target.size.width,area.size.height*.45/target.size.height)));
    }
    CGFloat w = crop.size.width*scale, h = crop.size.height*scale;
    CGFloat x = NSMidX(area) - (CGRectGetMidX(target)-crop.origin.x)*scale;
    CGFloat y = NSMidY(area) - (CGRectGetMidY(target)-crop.origin.y)*scale;
    x = w <= NSWidth(area) ? NSMidX(area)-w/2 : MIN(NSMinX(area),MAX(NSMaxX(area)-w,x));
    y = h <= NSHeight(area) ? NSMidY(area)-h/2 : MIN(NSMinY(area),MAX(NSMaxY(area)-h,y));
    return CGRectMake(x,y,w,h);
}
- (CGRect)displayBox:(NSUInteger)i frame:(CGRect)image {
    CGRect box = rseFrame(self.pass.covers[i]), crop = self.pass.crop;
    CGFloat scale = image.size.width/crop.size.width;
    return CGRectMake(image.origin.x+(box.origin.x-crop.origin.x)*scale,
                      image.origin.y+(box.origin.y-crop.origin.y)*scale,
                      box.size.width*scale,box.size.height*scale);
}
- (NSUInteger)matchAtPoint:(CGPoint)p {
    CGRect image = self.imageFrame;
    if (!CGRectContainsPoint(image,p)) return NSNotFound;
    NSUInteger best = NSNotFound;
    CGFloat area = CGFLOAT_MAX;
    for (NSUInteger i=0; i<self.pass.covers.count; ++i) {
        CGRect r = [self displayBox:i frame:image];
        if (CGRectContainsPoint(CGRectInset(r,-2,-2),p) && r.size.width*r.size.height < area) {
            best = i;
            area = r.size.width*r.size.height;
        }
    }
    return best;
}
- (void)mouseDown:(NSEvent *)event {
    NSUInteger i = [self matchAtPoint:[self convertPoint:event.locationInWindow fromView:nil]];
    if (i != NSNotFound && self.choose) self.choose(i);
}
- (void)drawRect:(NSRect)dirty {
    [NSColor.windowBackgroundColor setFill];
    NSRectFill(self.bounds);
    RSESmartPass *s = self.pass;
    self.shown = nil;
    if (!s.reading.reviewing || s.cancelled || (s.preview && !s.previewCurrent)) return;
    CGRect frame = self.imageFrame;
    CGContextRef c = NSGraphicsContext.currentContext.CGContext;
    CGContextSaveGState(c);
    CGContextClipToRect(c,self.bounds);
    CGContextSaveGState(c);
    CGContextClipToRect(c,frame);
    CGContextTranslateCTM(c,frame.origin.x,frame.origin.y);
    CGFloat scale = frame.size.width/s.crop.size.width;
    CGContextScaleCTM(c,scale,scale);
    CGContextTranslateCTM(c,-s.crop.origin.x,-s.crop.origin.y);
    if (s.shape) {
        CGContextAddPath(c,s.shape.path);
        CGContextClip(c);
    }
    if (s.preview) {
        rseImage(c,(__bridge CGImageRef)s.preview.pixels,s.crop);
        self.shown = s.preview;
    } else {
        rseDraw(c,(__bridge CGImageRef)s.source,[s.marks arrayByAddingObjectsFromArray:s.selection],
                nil,s.crop,s.watermark,s.shape,NO);
    }
    CGContextRestoreGState(c);
    NSDictionary *style = @{NSFontAttributeName:[NSFont boldSystemFontOfSize:11],
        NSForegroundColorAttributeName:NSColor.whiteColor,NSBackgroundColorAttributeName:NSColor.blackColor};
    for (NSUInteger i=0; i<s.covers.count; ++i) {
        NSRect box = [self displayBox:i frame:frame];
        if (!NSIntersectsRect(self.bounds,box)) continue;
        [([s.reading isChecked:i] ? NSColor.systemTealColor : NSColor.systemOrangeColor) setStroke];
        NSBezierPath *outline = [NSBezierPath bezierPathWithRect:NSInsetRect(box,-1,-1)];
        outline.lineWidth = self.focusIndex == i ? 3 : 1.5;
        [outline stroke];
        NSString *tag = [NSString stringWithFormat:@" %lu ",(unsigned long)i+1];
        [tag drawAtPoint:NSMakePoint(MAX(0,NSMinX(box)-[tag sizeWithAttributes:style].width-2),
                                     MAX(0,NSMidY(box)-7)) withAttributes:style];
    }
    CGContextRestoreGState(c);
}
@end

// An optional effect needs two separate clicks: choose, then confirm the
// displayed batch. Return, Space and performClick: never grant that consent.
@interface RSESmartButton : NSButton
@property(weak) RSESmartPreview *preview;
// Keep the pressed version alive until mouseUp, even if a checkbox change
// has already reset the preview to solid covers.
@property(strong) RSESmartPreview *pressedPreview;
@property BOOL clicking;
@end
@implementation RSESmartButton
- (void)mouseDown:(NSEvent *)event {
    if (self.clicking) return;
    self.clicking = event.type == NSEventTypeLeftMouseDown && event.clickCount == 1 &&
        event.window == self.window && self.enabled && self.window.isKeyWindow;
    self.pressedPreview = self.preview;
    @try { [super mouseDown:event]; }
    @finally { self.clicking = NO; self.pressedPreview = nil; }
}
@end

// List labels intentionally show only type and position, never the recognized
// string. Locating a match magnifies a small region without checking the item.
@interface RSESmartSheet : NSView
@property(strong) RSESmartImage *image;
@property(strong) RSESmartButton *apply;
@property(strong) NSArray<RSESmartButton *> *effects;
@property(strong) NSTextField *status, *instruction;
@property(strong) NSMutableArray<NSButton *> *checks;
@property BOOL closing;
- (instancetype)initWithFrame:(NSRect)frame pass:(RSESmartPass *)pass;
- (void)refresh;
- (void)toggle:(NSButton *)sender;
@end

@implementation RSESmartSheet
- (RSESmartButton *)button:(NSString *)title action:(SEL)action x:(CGFloat)x width:(CGFloat)w {
    RSESmartButton *button = [[RSESmartButton alloc] initWithFrame:NSMakeRect(x,10,w,32)];
    button.title = title;
    button.target = self;
    button.action = action;
    button.bezelStyle = NSBezelStyleRounded;
    button.font = [NSFont systemFontOfSize:12];
    [self addSubview:button];
    return button;
}
- (instancetype)initWithFrame:(NSRect)frame pass:(RSESmartPass *)pass {
    if (!(self = [super initWithFrame:frame])) return nil;
    CGFloat w = NSWidth(frame), h = NSHeight(frame);
    CGFloat content = h-(pass.offersEffects ? 160 : 124);
    _image = [[RSESmartImage alloc] initWithFrame:NSMakeRect(10,76,w-232,content)];
    _image.pass = pass;
    _image.focusIndex = NSNotFound;
    __weak RSESmartSheet *weak = self;
    _image.choose = ^(NSUInteger i) {
        RSESmartSheet *sheet = weak;
        if (!sheet || sheet.closing || i >= sheet.checks.count) return;
        [sheet toggle:sheet.checks[i]];
        [sheet.checks[i] scrollRectToVisible:sheet.checks[i].bounds];
    };
    [self addSubview:_image];
    _instruction = [NSTextField labelWithString:@""];
    _instruction.font = [NSFont systemFontOfSize:12];
    _instruction.frame = NSMakeRect(18,h-36,w-36,21);
    [self addSubview:_instruction];
    if (pass.offersEffects) {
        NSArray *titles = @[rseBarText(@"实心遮盖",@"Solid cover"), rseBarText(@"马赛克",@"Mosaic"),
                            rseBarText(@"模糊",@"Blur"), rseBarText(@"局部填充",@"Local fill")];
        RSETool tools[] = {RSECover,RSEMosaic,RSEBlur,RSELocalFill};
        NSMutableArray *buttons = [NSMutableArray array];
        for (NSUInteger i=0;i<titles.count;i++) {
            RSESmartButton *button = [self button:titles[i] action:@selector(chooseEffect:) x:10+i*112 width:110];
            button.tag = tools[i];
            [button setFrameOrigin:NSMakePoint(NSMinX(button.frame),h-74)];
            if (i) button.toolTip = rseBarText(@"点击预览。文字可能仍可辨认，隐私内容请用实心遮盖。",
                @"Click to preview. Text may remain readable. Use solid covers for privacy.");
            [buttons addObject:button];
        }
        _effects = buttons.copy;
    }
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(w-218,76,204,content)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    [self addSubview:scroll];
    _checks = [NSMutableArray array];
    CGFloat height = MAX(scroll.contentSize.height,pass.covers.count*30+4);
    NSView *list = [[NSView alloc] initWithFrame:NSMakeRect(0,0,181,height)];
    for (NSUInteger i=0; i<pass.covers.count; ++i) {
        NSUInteger kind = [pass.reading kindAt:i];
        NSString *type = kind == 1 ? rseBarText(@"邮箱",@"Email") :
            kind == 2 ? rseBarText(@"电话",@"Phone") : rseBarText(@"身份证号",@"ID number");
        NSString *title = [NSString stringWithFormat:@"%lu  %@",(unsigned long)i+1,type];
        NSButton *check = [NSButton checkboxWithTitle:title target:self action:@selector(toggle:)];
        check.tag = i;
        check.font = [NSFont systemFontOfSize:12];
        check.frame = NSMakeRect(6,height-29-30*i,109,24);
        [list addSubview:check];
        [_checks addObject:check];
        NSButton *locate = [NSButton buttonWithTitle:rseBarText(@"定位",@"Locate") target:self action:@selector(locate:)];
        locate.controlSize = NSControlSizeSmall;
        locate.accessibilityLabel = [rseBarText(@"定位 ",@"Locate ") stringByAppendingString:title];
        locate.tag = i;
        locate.frame = NSMakeRect(116,height-30-30*i,65,25);
        [list addSubview:locate];
    }
    scroll.documentView = list;
    [list scrollPoint:NSMakePoint(0,height-scroll.contentSize.height)];
    _status = [NSTextField labelWithString:@""];
    _status.font = [NSFont systemFontOfSize:12];
    _status.frame = NSMakeRect(18,47,w-36,22);
    [self addSubview:_status];
    NSButton *all = [self button:rseBarText(@"全选",@"Select all") action:@selector(checkAll:) x:10 width:87];
    all.keyEquivalent = @"a";
    all.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    [self button:rseBarText(@"全不选",@"Clear") action:@selector(clearChecks:) x:97 width:72];
    [self button:rseBarText(@"查看全图",@"Overview") action:@selector(overview:) x:169 width:99];
    NSButton *cancel = [self button:rseBarText(@"取消",@"Cancel") action:@selector(finish:) x:w-264 width:80];
    cancel.keyEquivalent = @"\x1b";
    cancel.keyEquivalentModifierMask = 0;
    _apply = [self button:@"" action:@selector(finish:) x:w-184 width:174];
    [self refresh];
    return self;
}
- (void)refresh {
    RSESmartPass *s = self.image.pass;
    RSESmartPreview *preview = s.preview;
    for (NSButton *check in self.checks)
        check.state = [s.reading isChecked:check.tag] ? NSControlStateValueOn : NSControlStateValueOff;
    NSUInteger count = s.selection.count;
    BOOL full = s.marks.count + count > 256;
    self.apply.enabled = count && !full && (!preview || s.previewCurrent);
    self.apply.preview = preview;
    self.apply.keyEquivalent = preview ? @"" : @"\r";
    self.apply.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    self.apply.title = !preview ? rseBarText(@"确认实心遮盖",@"Apply solid covers") :
        preview.tool == RSEMosaic ? rseBarText(@"点击应用马赛克",@"Click to apply mosaic") :
        preview.tool == RSEBlur ? rseBarText(@"点击应用模糊",@"Click to apply blur") :
        rseBarText(@"点击应用局部填充",@"Click to apply local fill");
    for (RSESmartButton *button in self.effects)
        button.enabled = button.tag == RSECover ? preview != nil :
            count && !full && (!preview || preview.tool != button.tag);
    self.instruction.textColor = preview ? NSColor.systemRedColor : NSColor.labelColor;
    self.instruction.stringValue = preview ?
        rseBarText(@"文字仍可能被辨认。隐私内容请用实心遮盖。检查预览后点击应用。",
                   @"Text may still be readable. Use solid covers for privacy. Review before applying.") :
        rseBarText(@"点击橙框或勾选右侧项目，黑块为实心遮盖。识别可能遗漏，请逐项检查。",
                   @"Click orange boxes or check items to preview solid covers. Check for missed text.");
    NSString *detail = full ? rseBarText(@"超过 256 项标注上限，请减少勾选",@"Limit of 256 annotations. Select fewer items.") :
        s.includesLens ? rseBarText(@"与放大框相交时会遮盖整个放大框",@"Overlapping magnifiers are fully covered.") :
        preview ? rseBarText(@"更改勾选将恢复实心遮盖",@"Changing the selection restores solid covers.") :
            rseBarText(@"仅在本机处理，确认后可用 ⌘Z 整批撤销",@"Processed on device. ⌘Z undoes the batch.");
    self.status.stringValue = [NSString stringWithFormat:rseBarText(@"已选 %lu / %lu 项    %@",@"%lu / %lu selected    %@"),(unsigned long)s.reading.checkedCount,
                               (unsigned long)s.reading.matchCount,detail];
    self.image.needsDisplay = YES;
}
- (BOOL)directClick:(RSESmartButton *)sender {
    NSWindow *sheet = self.window;
    NSEvent *event = NSApp.currentEvent;
    return sender.clicking && sender.enabled && sender.superview == self && !sender.hidden &&
        event.window == sheet && (event.type == NSEventTypeLeftMouseDown || event.type == NSEventTypeLeftMouseUp) &&
        sheet.contentView == self && sheet.isKeyWindow && sheet.visible && sheet.sheetParent.visible &&
        sheet.sheetParent.attachedSheet == sheet && !self.closing;
}
- (void)chooseEffect:(RSESmartButton *)sender {
    if (![self.effects containsObject:sender] || !sender.enabled || ![self directClick:sender]) return;
    RSESmartPass *s = self.image.pass;
    s.preview = nil;
    BOOL ok = sender.tag == RSECover;
    if (!ok) {
        @try { ok = [s previewEffect:(RSETool)sender.tag]; }
        @catch (NSException *error) { s.preview = nil; }
    }
    self.image.focusIndex = NSNotFound;
    [self refresh];
    if (!ok) self.status.stringValue = rseBarText(@"无法安全生成本次预览，已恢复实心遮盖。",
        @"Could not sample this selection safely. Solid covers restored.");
}
- (void)toggle:(NSButton *)sender {
    if (self.closing) return;
    self.image.pass.preview = nil;
    [self.image.pass.reading toggleAt:sender.tag];
    [self refresh];
}
- (void)checkAll:(id)sender {
    if (self.closing) return;
    self.image.pass.preview = nil;
    [self.image.pass.reading selectAll];
    [self refresh];
}
- (void)clearChecks:(id)sender {
    if (self.closing) return;
    self.image.pass.preview = nil;
    [self.image.pass.reading beginReview];
    [self refresh];
}
- (void)locate:(NSButton *)sender {
    self.image.focusIndex = sender.tag;
    self.image.needsDisplay = YES;
}
- (void)overview:(id)sender {
    self.image.focusIndex = NSNotFound;
    self.image.needsDisplay = YES;
}
- (void)finish:(NSButton *)sender {
    BOOL apply = sender == self.apply;
    if (self.closing || (apply && !self.apply.enabled)) return;
    RSESmartPass *s = self.image.pass;
    if (apply && self.apply.clicking && self.apply.pressedPreview != s.preview) return;
    if (apply && s.preview) {
        if (![self directClick:self.apply] || self.apply.pressedPreview != s.preview ||
            self.image.shown != s.preview || !s.previewCurrent) return;
        s.preview.confirmed = YES;
    }
    self.closing = YES;
    [self.window.sheetParent endSheet:self.window returnCode:apply ? NSModalResponseOK : NSModalResponseCancel];
}
@end
