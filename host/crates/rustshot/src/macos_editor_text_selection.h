#pragma once
#import <CoreText/CoreText.h>

// Private to macos_editor.m. Like TextCorePress on Windows, the down owns
// one immutable label. It must never become a move or a new text insertion.
typedef struct {
    CGFloat x, y, height;
    NSUInteger index;
} RSETextStop;

// Use the export layout (including empty lines), not the wrapping of the
// 15-point input field. Shape each whole row once so ligatures, kerning and
// font fallback survive. Both Core Text and NSTextView index UTF-16.
static NSData *rseTextStops(RSEMark *mark) {
    NSUInteger length = mark.label.length;
    if (!length || length > RSETextLimit) return nil;
    NSMutableData *data = [NSMutableData dataWithLength:(length+1)*sizeof(RSETextStop)];
    RSETextStop *stops = data.mutableBytes;
    __block NSUInteger count = 0, base = 0;
    __block BOOL valid = YES;
    rseTextRows(mark,YES,^(NSString *row, NSDictionary *style, CGRect rect) {
        if (!valid || !isfinite(rect.origin.x) || !isfinite(rect.origin.y) ||
            !isfinite(rect.size.height) || rect.size.height <= 0 || base+row.length > length) {
            valid = NO;
            return;
        }
        CTLineRef line = NULL;
        if (row.length) {
            NSAttributedString *text = [[NSAttributedString alloc] initWithString:row attributes:style];
            line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)text);
            if (!line) { valid = NO; return; }
        }
        for (NSUInteger offset=0;;) {
            CGFloat x = rect.origin.x + (line ? CTLineGetOffsetForStringIndex(line,(CFIndex)offset,NULL) : 0);
            if (!isfinite(x) || count > length) { valid = NO; break; }
            stops[count++] = (RSETextStop){x,rect.origin.y,rect.size.height,base+offset};
            if (offset == row.length) break;
            offset = NSMaxRange([row rangeOfComposedCharacterSequenceAtIndex:offset]);
        }
        if (line) CFRelease(line);
        base += row.length+1; // the explicit LF, including consecutive blank lines
    });
    if (!valid || !count || stops[count-1].index != length) return nil;
    data.length = count*sizeof(RSETextStop);
    return data;
}

// A text-tool hit includes empty rows in the layout, but never the outer
// pick tolerance or the background padding. A foreground stroke wins.
static RSEMark *rseTextBodyAt(RSECanvas *v, NSPoint p) {
    for (RSEMark *m in v.marks.reverseObjectEnumerator) {
        if (rseLayer(m) != 2 || rseProtected(m) || !rseInGroup(m,v.groupScope) || !rseMarkOpacity(m)) continue;
        if (m.tool == RSEText) {
            if (CGRectContainsPoint((CGRect){m.start,rseTextLayout(m,nil)},rseLocalPoint(m,p))) return m;
        } else if (rseHit(m,p,0)) return nil;
    }
    return nil;
}

static BOOL rseTextCoreSafe(RSECanvas *v, RSEMark *mark) {
    return mark.tool == RSEText && !mark.cut && !v.pinAccess.revoked && rseMarkOpacity(mark) &&
        [v.marks containsObject:mark] && rseInGroup(mark,v.groupScope) &&
        !rseGroupChild(mark,v.groupScope) && rseGroupSafe(v,@[mark]);
}

@interface RSETextPress : NSObject
@property(nonatomic,weak) RSECanvas *owner;
@property(nonatomic,strong) RSEMark *mark;
@property(nonatomic,strong) id source;
@property(nonatomic,strong) RSShape *shape;
@property(nonatomic,copy) NSArray *marks, *scope;
@property(nonatomic,copy) NSData *stops;
@property(nonatomic) NSRect crop, frame;
@property(nonatomic) NSPoint down;
@property(nonatomic) NSUInteger revision, anchor, head;
@property(nonatomic) BOOL dragged;
- (instancetype)initWithView:(RSECanvas *)view mark:(RSEMark *)mark point:(NSPoint)point;
- (BOOL)current:(RSECanvas *)view;
- (void)dragTo:(NSPoint)point scale:(CGFloat)scale;
- (NSRange)selection;
- (void)drawIn:(CGContextRef)context unit:(CGFloat)unit;
@end

@implementation RSETextPress
- (NSUInteger)nearest:(NSPoint)point {
    CGPoint p = rseLocalPoint(_mark,point);
    p.x -= _mark.start.x;
    p.y -= _mark.start.y;
    const RSETextStop *stops = _stops.bytes;
    NSUInteger n = _stops.length/sizeof(RSETextStop), best = 0;
    if (p.y < 0) return 0;
    if (p.y >= stops[n-1].y+stops[n-1].height) return n-1;
    CGFloat distance = CGFLOAT_MAX;
    for (NSUInteger i=0; i<n; ++i) {
        RSETextStop stop = stops[i];
        if (p.y < stop.y || p.y >= stop.y+stop.height) continue;
        CGFloat dx = fabs(p.x-stop.x);
        if (dx < distance) { best = i; distance = dx; }
    }
    return best;
}
- (instancetype)initWithView:(RSECanvas *)view mark:(RSEMark *)mark point:(NSPoint)point {
    if (!(self = [super init]) || !rseTextCoreSafe(view,mark)) return nil;
    _stops = rseTextStops(mark);
    if (!_stops) return nil;
    _owner = view;
    _mark = mark;
    _source = view.source;
    _shape = view.shape;
    _marks = view.marks;
    _scope = view.groupScope;
    _crop = view.selection;
    _frame = view.frameForImage;
    _revision = view.editRevision;
    _down = point;
    _anchor = _head = [self nearest:point];
    return self;
}
- (BOOL)current:(RSECanvas *)v {
    return v == _owner && v.tool == RSEText && !v.picks.count && !v.working && !v.saving && !v.scrolling &&
        !v.selecting && !v.regionDragging && !v.draft && !v.shapeDraft && !v.pinAccess.revoked &&
        v.source == _source && _source && v.editRevision == _revision && v.marks == _marks &&
        v.shape == _shape && NSEqualRects(v.selection,_crop) &&
        [(v.groupScope ?: @[]) isEqual:(_scope ?: @[])];
}
- (void)dragTo:(NSPoint)point scale:(CGFloat)scale {
    // Crossing the three-point threshold is sticky, even on a return drag.
    if (MAX(fabs(point.x-_down.x),fabs(point.y-_down.y))*scale >= 3) _dragged = YES;
    if (_dragged) _head = [self nearest:point];
}
- (NSRange)selection {
    const RSETextStop *stops = _stops.bytes;
    NSUInteger first = stops[MIN(_anchor,_head)].index, end = stops[MAX(_anchor,_head)].index;
    return NSMakeRange(first,end-first);
}
- (void)drawIn:(CGContextRef)c unit:(CGFloat)unit {
    const RSETextStop *stops = _stops.bytes;
    CGContextSaveGState(c);
    CGContextClipToRect(c,_crop);
    CGContextConcatCTM(c,rsePlacement(_mark));
    CGContextTranslateCTM(c,_mark.start.x,_mark.start.y);
    CGContextBeginPath(c);
    for (NSUInteger i=MIN(_anchor,_head); i<MAX(_anchor,_head); ++i) {
        RSETextStop a = stops[i], b = stops[i+1];
        CGFloat end = a.y == b.y ? b.x : a.x+3*unit;
        CGContextAddRect(c,CGRectMake(MIN(a.x,end),a.y,MAX(unit,fabs(end-a.x)),a.height));
    }
    CGContextSetRGBFillColor(c,.06,.48,1,.35);
    CGContextFillPath(c);
    RSETextStop caret = stops[_head];
    CGContextSetRGBFillColor(c,1,1,1,.9);
    CGContextFillRect(c,CGRectMake(caret.x-1.5*unit,caret.y,3*unit,caret.height));
    CGContextSetRGBFillColor(c,0,.3,.9,1);
    CGContextFillRect(c,CGRectMake(caret.x-.75*unit,caret.y,1.5*unit,caret.height));
    CGContextRestoreGState(c);
}
@end

static BOOL rseTextOwner(RSECanvas *v, RSEMark *mark, RSETextPress *press) {
    return press ? press.mark == mark && [press current:v] && rseTextCoreSafe(v,mark) :
        v.picked == mark && v.picks.count == 1;
}

// Only initialize after AppKit makes the text view first responder. Never
// overwrite an active input-method composition or the user's subsequent edits.
static void rseSelectTextInput(RSETextInput *input, RSETextPress *press) {
    if (!input || input.hasMarkedText) return;
    if (!press) { [input selectAll:nil]; return; }
    if (![input.string isEqual:press.mark.label]) return;
    NSRange range = press.selection;
    [input setSelectedRange:range];
    [input scrollRangeToVisible:range];
}
