#pragma once
#import "macos_pin_ocr.h"

// Private to macos_editor.m. A request owns a single immutable canvas snapshot.
// Only the cancellation flag and Vision's cancel operation cross threads.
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
- (id)renderInput;
- (BOOL)prepareReview:(RSPinReading *)reading;
- (NSArray<RSEMark *> *)selection;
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
@end

// The image view and checkbox list share a single review state. Repaint
// through the exporter so a newly blocked lens or blur also changes here.
@interface RSESmartImage : NSView
@property(strong) RSESmartPass *pass;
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
    if (!s.reading.reviewing || s.cancelled) return;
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
    rseDraw(c,(__bridge CGImageRef)s.source,[s.marks arrayByAddingObjectsFromArray:s.selection],
            nil,s.crop,s.watermark,s.shape,NO);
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

// List labels intentionally show only type and position, never the recognized
// string. Locating a match magnifies a small region without checking the item.
@interface RSESmartSheet : NSView
@property(strong) RSESmartImage *image;
@property(strong) NSButton *apply;
@property(strong) NSTextField *status;
@property(strong) NSMutableArray<NSButton *> *checks;
- (instancetype)initWithFrame:(NSRect)frame pass:(RSESmartPass *)pass;
- (void)refresh;
@end

@implementation RSESmartSheet
- (NSButton *)button:(NSString *)title action:(SEL)action x:(CGFloat)x width:(CGFloat)w {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = NSMakeRect(x,10,w,32);
    [self addSubview:button];
    return button;
}
- (instancetype)initWithFrame:(NSRect)frame pass:(RSESmartPass *)pass {
    if (!(self = [super initWithFrame:frame])) return nil;
    CGFloat w = NSWidth(frame), h = NSHeight(frame);
    _image = [[RSESmartImage alloc] initWithFrame:NSMakeRect(10,76,w-218,h-124)];
    _image.pass = pass;
    _image.focusIndex = NSNotFound;
    __weak RSESmartSheet *weak = self;
    _image.choose = ^(NSUInteger i) {
        RSESmartSheet *sheet = weak;
        if (!sheet || i >= sheet.checks.count) return;
        [sheet.image.pass.reading toggleAt:i];
        [sheet.checks[i] scrollRectToVisible:sheet.checks[i].bounds];
        [sheet refresh];
    };
    [self addSubview:_image];
    NSTextField *instruction = [NSTextField labelWithString:
        @"点击橙框或勾选右侧项目，黑块为遮盖预览。识别可能遗漏，请逐项检查。"];
    instruction.font = [NSFont systemFontOfSize:13];
    instruction.frame = NSMakeRect(18,h-37,w-36,21);
    [self addSubview:instruction];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(w-204,76,190,h-124)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    [self addSubview:scroll];
    _checks = [NSMutableArray array];
    CGFloat height = MAX(scroll.contentSize.height,pass.covers.count*30+4);
    NSView *list = [[NSView alloc] initWithFrame:NSMakeRect(0,0,166,height)];
    for (NSUInteger i=0; i<pass.covers.count; ++i) {
        NSUInteger kind = [pass.reading kindAt:i];
        NSString *type = kind == 1 ? @"邮箱" : kind == 2 ? @"电话" : @"身份证号";
        NSString *title = [NSString stringWithFormat:@"%lu  %@",(unsigned long)i+1,type];
        NSButton *check = [NSButton checkboxWithTitle:title target:self action:@selector(toggle:)];
        check.tag = i;
        check.font = [NSFont systemFontOfSize:12];
        check.frame = NSMakeRect(6,height-29-30*i,109,24);
        [list addSubview:check];
        [_checks addObject:check];
        NSButton *locate = [NSButton buttonWithTitle:@"定位" target:self action:@selector(locate:)];
        locate.controlSize = NSControlSizeSmall;
        locate.accessibilityLabel = [@"定位 " stringByAppendingString:title];
        locate.tag = i;
        locate.frame = NSMakeRect(114,height-30-30*i,52,25);
        [list addSubview:locate];
    }
    scroll.documentView = list;
    [list scrollPoint:NSMakePoint(0,height-scroll.contentSize.height)];
    _status = [NSTextField labelWithString:@""];
    _status.frame = NSMakeRect(18,47,w-36,22);
    [self addSubview:_status];
    NSButton *all = [self button:@"全选" action:@selector(checkAll:) x:10 width:80];
    all.keyEquivalent = @"a";
    all.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    [self button:@"全不选" action:@selector(clearChecks:) x:90 width:80];
    [self button:@"查看全图" action:@selector(overview:) x:170 width:100];
    NSButton *cancel = [self button:@"取消" action:@selector(finish:) x:w-232 width:80];
    cancel.keyEquivalent = @"\x1b";
    cancel.keyEquivalentModifierMask = 0;
    _apply = [self button:@"确认实心遮盖" action:@selector(finish:) x:w-152 width:140];
    _apply.keyEquivalent = @"\r";
    _apply.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    [self refresh];
    return self;
}
- (void)refresh {
    RSESmartPass *s = self.image.pass;
    for (NSButton *check in self.checks)
        check.state = [s.reading isChecked:check.tag] ? NSControlStateValueOn : NSControlStateValueOff;
    NSUInteger count = s.selection.count;
    BOOL full = s.marks.count + count > 256;
    self.apply.enabled = count && !full;
    NSString *detail = full ? @"超过 256 项标注上限，请减少勾选" :
        (s.includesLens ? @"与放大框相交时会遮盖整个放大框" : @"仅在本机处理，确认后可用 ⌘Z 整批撤销");
    self.status.stringValue = [NSString stringWithFormat:@"已选 %lu / %lu 项    %@",(unsigned long)s.reading.checkedCount,
                               (unsigned long)s.reading.matchCount,detail];
    self.image.needsDisplay = YES;
}
- (void)toggle:(NSButton *)sender {
    [self.image.pass.reading toggleAt:sender.tag];
    [self refresh];
}
- (void)checkAll:(id)sender {
    [self.image.pass.reading selectAll];
    [self refresh];
}
- (void)clearChecks:(id)sender {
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
    if (apply && !self.apply.enabled) return;
    [self.window.sheetParent endSheet:self.window returnCode:apply ? NSModalResponseOK : NSModalResponseCancel];
}
@end
