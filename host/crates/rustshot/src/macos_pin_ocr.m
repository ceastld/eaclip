#import "macos_pin_ocr.h"
#include <stdbool.h>
#include <stdint.h>
#include <math.h>

typedef struct { uint32_t start, length, kind; } RSPinMatch;
extern int32_t rustshot_pin_matches(const uint8_t *, size_t, RSPinMatch *, size_t);

enum { RSMaxPinMatches = 128, RSMaxPinCharacters = 16384 };

@interface RSPinSpan : NSObject
@property(nonatomic) NSRange range;
@property(nonatomic) CGRect box;
@property(nonatomic) uint32_t kind;
@end
@implementation RSPinSpan
@end

static CGRect validBox(CGRect box) {
    if (!isfinite(box.origin.x) || !isfinite(box.origin.y) ||
        !isfinite(box.size.width) || !isfinite(box.size.height) ||
        box.size.width <= 0 || box.size.height <= 0) return CGRectZero;
    CGRect clipped = CGRectIntersection(box, CGRectMake(0,0,1,1));
    return CGRectIsEmpty(clipped) ? CGRectZero : clipped;
}

static CGRect projectBox(CGRect box, CGRect frame) {
    return CGRectMake(CGRectGetMinX(frame)+box.origin.x*frame.size.width,
                      CGRectGetMinY(frame)+box.origin.y*frame.size.height,
                      box.size.width*frame.size.width, box.size.height*frame.size.height);
}

static RSPinSpan *span(NSRange range, CGRect box) {
    RSPinSpan *s = [RSPinSpan new];
    s.range = range;
    s.box = box;
    return s;
}

@interface RSPinReading ()
@property(nonatomic,copy) NSString *text;
@property(nonatomic,copy) NSData *paragraphPlan;
@property(nonatomic,strong) NSMutableArray<RSPinSpan *> *words, *matches;
@property(nonatomic,strong) NSMutableIndexSet *checked;
@property(nonatomic) NSUInteger anchor;
@property(nonatomic) NSInteger granularity;
@property(nonatomic) NSRange selected;
@property(nonatomic) BOOL reviewing;
@property(nonatomic,readwrite) BOOL incomplete;
@property(nonatomic,strong) id editorPixels;
@property(nonatomic,copy) NSArray<NSValue *> *editorRects;
@property(nonatomic,copy) NSData *suggestions;
@property(nonatomic) BOOL editorTextOnly;
@end

@interface RSPinHits ()
@property(nonatomic,weak) RSPinReading *source;
@property(nonatomic,copy) NSArray<NSValue *> *ranges;
@property(nonatomic,copy) NSArray<RSPinSpan *> *spans;
@property(nonatomic,readwrite) BOOL truncated;
@end

@implementation RSPinHits
- (NSUInteger)count { return _ranges.count; }
- (BOOL)selectIndex:(NSUInteger)index inReading:(RSPinReading *)reading {
    if (!reading || reading != _source || reading.reviewing || index >= self.count) return NO;
    [reading endSelectionDrag];
    reading.selected = _ranges[index].rangeValue;
    return YES;
}
- (NSArray<NSValue *> *)boxes {
    if (!_source || _source.reviewing || _truncated || !_spans.count) return nil;
    NSMutableArray *boxes = [NSMutableArray arrayWithCapacity:_spans.count];
    for (RSPinSpan *word in _spans) [boxes addObject:[NSValue valueWithRect:word.box]];
    return [boxes copy];
}
- (void)drawInFrame:(NSRect)frame current:(NSUInteger)current {
    if (!_source || _source.reviewing || current >= self.count) return;
    NSRange range = _ranges[current].rangeValue;
    NSBezierPath *all = [NSBezierPath bezierPath], *active = [NSBezierPath bezierPath];
    for (RSPinSpan *word in _spans) {
        NSRect rect = projectBox(word.box,frame);
        [all appendBezierPathWithRect:rect];
        if (NSIntersectionRange(range,word.range).length) [active appendBezierPathWithRect:rect];
    }
    [[NSColor colorWithSRGBRed:1 green:.82 blue:0 alpha:.42] setFill];
    [all fill];
    [[NSColor.systemOrangeColor colorWithAlphaComponent:.45] setFill];
    [active fill];
    [NSColor.systemOrangeColor setStroke];
    active.lineWidth = 2;
    [active stroke];
}
@end

@implementation RSPinReading
- (instancetype)init {
    if ((self = [super init])) {
        _words = [NSMutableArray array];
        _matches = [NSMutableArray array];
        _checked = [NSMutableIndexSet indexSet];
        _anchor = NSNotFound;
    }
    return self;
}
- (NSString *)selectedText {
    return self.reviewing || !self.selected.length ? nil : [self.text substringWithRange:self.selected];
}
- (NSString *)selectedParagraphs {
    if (self.reviewing || !self.selected.length) return nil;
    return rsParagraphCopy(self.text,self.paragraphPlan,self.selected);
}
- (NSRange)selectionRange {
    return self.reviewing ? NSMakeRange(0,0) : self.selected;
}
- (NSArray<NSValue *> *)selectionBoxes {
    NSRange selected = self.selectionRange;
    if (!selected.length || selected.location > self.text.length ||
        selected.length > self.text.length-selected.location) return nil;
    // Use the original selection, never a second search for the same text.
    // Vision can return one shared box for a word or even an entire line.
    // A permanent mark must not cover the remainder of a partially selected box.
    NSCharacterSet *ink = NSCharacterSet.whitespaceAndNewlineCharacterSet.invertedSet;
    NSMutableArray<NSValue *> *result = [NSMutableArray array];
    NSUInteger next = selected.location, end = NSMaxRange(selected);
    for (RSPinSpan *word in self.words) {
        NSRange range = word.range;
        if (range.location >= end) break;
        if (NSMaxRange(range) <= selected.location) continue;
        if (range.location < next || !range.length || range.length > end-range.location ||
            result.count == RSMaxFindBoxes || CGRectIsEmpty(validBox(word.box)) ||
            !CGRectContainsRect(CGRectMake(0,0,1,1),word.box)) return nil;
        if (range.location > next && [self.text rangeOfCharacterFromSet:ink options:0
            range:NSMakeRange(next,range.location-next)].location != NSNotFound) return nil;
        [result addObject:[NSValue valueWithRect:word.box]];
        next = NSMaxRange(range);
    }
    if (!result.count || (next < end && [self.text rangeOfCharacterFromSet:ink options:0
        range:NSMakeRange(next,end-next)].location != NSNotFound)) return nil;
    return result.copy;
}
- (NSString *)editorText { return self.reviewing ? nil : _text; }
- (NSData *)editorSuggestions { return _suggestions; }
- (NSArray<NSValue *> *)editorLineRectsForPixels:(id)pixels {
    return pixels && pixels == _editorPixels && !self.reviewing ? _editorRects : nil;
}
- (RSPinReading *)editorVisible:(NSData *)hidden {
    if (self.reviewing || !_text.length || !hidden.length) return nil;
    NSArray<NSString *> *lines = [_text componentsSeparatedByString:@"\n"];
    if (hidden.length != lines.count) return nil;
    const uint8_t *flags = hidden.bytes;
    RSPinReading *reading = [RSPinReading new];
    NSMutableString *text = [NSMutableString string];
    NSUInteger base = 0, next = 0;
    for (NSUInteger i = 0; i < lines.count; ++i) {
        NSString *line = lines[i];
        if (!line.length) return nil;
        if (!flags[i] && text.length) [text appendString:@"\n"];
        NSUInteger end = base+line.length;
        while (next < _words.count && _words[next].range.location < end) {
            RSPinSpan *word = _words[next++];
            NSRange r = word.range;
            if (r.location < base || !r.length || r.length > end-r.location) return nil;
            if (!flags[i]) {
                r.location = text.length+(r.location-base);
                [reading.words addObject:span(r,word.box)];
            }
        }
        if (!flags[i]) [text appendString:line];
        base = end+1;
    }
    if (next != _words.count) return nil;
    reading.text = text;
    reading.editorTextOnly = _editorTextOnly;
    return reading;
}
- (RSPinHits *)findLiteral:(NSString *)query {
    if (self.reviewing || !self.text.length || !query.length || query.length > RSMaxFindQuery ||
        ![query stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length) return nil;
    // Match the original UTF-16 literally, including overlapping matches. A
    // partial emoji or combining sequence must never become a copy range.
    RSPinHits *result = [RSPinHits new];
    result.source = self;
    NSMutableArray *ranges = [NSMutableArray array];
    NSMutableArray *spans = [NSMutableArray array];
    NSUInteger cursor = 0, first = 0, used = 0;
    while (cursor < self.text.length) {
        NSRange range = [self.text rangeOfString:query options:NSLiteralSearch
            range:NSMakeRange(cursor,self.text.length-cursor)];
        if (range.location == NSNotFound) break;
        cursor = NSMaxRange([self.text rangeOfComposedCharacterSequenceAtIndex:range.location]);
        if (!NSEqualRanges(range,[self.text rangeOfComposedCharacterSequencesForRange:range])) continue;
        if (ranges.count == RSMaxFindHits) { result.truncated = YES; break; }
        if (_editorTextOnly) {
            [ranges addObject:[NSValue valueWithRange:range]];
            continue;
        }
        while (first < self.words.count && NSMaxRange(self.words[first].range) <= range.location) ++first;
        if (first >= self.words.count || self.words[first].range.location >= NSMaxRange(range)) {
            result.truncated = YES;
            break;
        }
        // A measured word may cover several hits. Include each box just once,
        // and never offer a partial batch for permanent highlighting.
        NSUInteger begin = MAX(first,used);
        used = begin;
        while (used < self.words.count && self.words[used].range.location < NSMaxRange(range)) ++used;
        if (spans.count+used-begin > RSMaxFindBoxes) { result.truncated = YES; break; }
        for (NSUInteger j=begin; j<used; ++j) [spans addObject:self.words[j]];
        [ranges addObject:[NSValue valueWithRange:range]];
    }
    result.ranges = ranges;
    result.spans = spans;
    return result;
}
- (BOOL)canReview { return !self.incomplete && self.matches.count > 0; }
- (NSUInteger)matchCount { return self.matches.count; }
- (NSUInteger)checkedCount { return self.checked.count; }
- (void)beginReview {
    if (!self.canReview) return;
    self.reviewing = YES;
    self.anchor = NSNotFound;
    self.selected = NSMakeRange(0,0);
    [self.checked removeAllIndexes];
}
- (void)endReview {
    self.reviewing = NO;
    [self.checked removeAllIndexes];
}
- (NSUInteger)kindAt:(NSUInteger)i { return i < self.matches.count ? self.matches[i].kind : 0; }
- (CGRect)boxAt:(NSUInteger)i { return i < self.matches.count ? self.matches[i].box : CGRectZero; }
- (BOOL)isChecked:(NSUInteger)i { return [self.checked containsIndex:i]; }
- (void)toggleAt:(NSUInteger)i {
    if (!self.reviewing || i >= self.matches.count) return;
    if ([self.checked containsIndex:i]) [self.checked removeIndex:i];
    else [self.checked addIndex:i];
}
- (void)selectAll {
    [self endSelectionDrag];
    if (self.reviewing) [self.checked addIndexesInRange:NSMakeRange(0,self.matches.count)];
    else self.selected = NSMakeRange(0,self.text.length);
}
- (void)endSelectionDrag {
    self.anchor = NSNotFound;
    self.granularity = 0;
}
- (void)clearSelection {
    [self endSelectionDrag];
    self.selected = NSMakeRange(0,0);
}
- (NSUInteger)nearest:(NSPoint)p frame:(NSRect)frame strict:(BOOL)strict {
    CGFloat best = strict ? 9 : CGFLOAT_MAX;
    NSUInteger index = NSNotFound;
    NSArray<RSPinSpan *> *choices = self.reviewing ? self.matches : self.words;
    for (NSUInteger i=0; i<choices.count; i++) {
        NSRect box = projectBox(choices[i].box,frame);
        CGFloat dx = MAX(0,MAX(NSMinX(box)-p.x,p.x-NSMaxX(box)));
        CGFloat dy = MAX(0,MAX(NSMinY(box)-p.y,p.y-NSMaxY(box)));
        CGFloat distance = dx*dx+dy*dy;
        if (distance == 0 && NSPointInRect(p,box)) return i;
        if (distance < best) { best = distance; index = i; }
    }
    return index;
}
- (BOOL)hasTextAt:(NSPoint)p frame:(NSRect)frame {
    if (self.reviewing || !NSPointInRect(p,frame)) return NO;
    NSUInteger i = [self nearest:p frame:frame strict:YES];
    return i != NSNotFound && NSPointInRect(p,projectBox(self.words[i].box,frame));
}
- (NSRange)rangeAt:(NSUInteger)i {
    NSRange spanRange = self.words[i].range;
    if (self.granularity <= 1) return spanRange;
    NSUInteger start, end;
    [self.text getLineStart:&start end:NULL contentsEnd:&end forRange:spanRange];
    NSRange line = NSMakeRange(start,end-start);
    if (self.granularity >= 3) return line;
    // Vision sometimes coalesces a whole word into one measured box. Never
    // break that range, or split UTF-16 composed characters by byte offset.
    __block NSRange word = spanRange;
    [self.text enumerateSubstringsInRange:line
        options:NSStringEnumerationByWords|NSStringEnumerationSubstringNotRequired
        usingBlock:^(NSString *text, NSRange range, NSRange enclosing, BOOL *stop) {
            if (NSIntersectionRange(spanRange,range).length) {
                word = NSUnionRange(spanRange,range);
                *stop = YES;
            }
        }];
    return word;
}
- (BOOL)beginSelectionAt:(NSPoint)p frame:(NSRect)frame clicks:(NSInteger)clicks {
    if (self.reviewing) return NO;
    [self clearSelection];
    self.anchor = [self nearest:p frame:frame strict:YES];
    if (self.anchor == NSNotFound) return NO;
    self.granularity = clicks;
    if (clicks >= 2) self.selected = [self rangeAt:self.anchor];
    return YES;
}
- (void)startAt:(NSPoint)p frame:(NSRect)frame {
    NSUInteger i = [self nearest:p frame:frame strict:YES];
    if (self.reviewing) {
        [self toggleAt:i];
    } else {
        self.granularity = 1;
        self.anchor = i;
        self.selected = i == NSNotFound ? NSMakeRange(0,0) : self.words[i].range;
    }
}
- (void)extendTo:(NSPoint)p frame:(NSRect)frame {
    if (self.reviewing || self.anchor == NSNotFound) return;
    NSUInteger i = [self nearest:p frame:frame strict:NO];
    if (i != NSNotFound) self.selected = NSUnionRange([self rangeAt:self.anchor],[self rangeAt:i]);
}
- (void)drawSelectionInFrame:(NSRect)frame {
    if (self.reviewing || !self.selected.length) return;
    [[NSColor.systemBlueColor colorWithAlphaComponent:.36] setFill];
    for (RSPinSpan *word in self.words) if (NSIntersectionRange(word.range,self.selected).length)
        NSRectFillUsingOperation(projectBox(word.box,frame),NSCompositingOperationSourceOver);
}
- (void)drawInFrame:(NSRect)frame {
    if (self.reviewing) {
        NSDictionary *style = @{NSFontAttributeName:[NSFont boldSystemFontOfSize:10],
            NSBackgroundColorAttributeName:NSColor.blackColor,NSForegroundColorAttributeName:NSColor.whiteColor};
        for (NSUInteger i=0; i<self.matches.count; i++) {
            NSRect r = projectBox(self.matches[i].box,frame);
            BOOL checked = [self.checked containsIndex:i];
            if (checked) { [NSColor.blackColor setFill]; NSRectFill(r); }
            [(checked ? NSColor.systemTealColor : NSColor.systemOrangeColor) setStroke];
            [NSBezierPath strokeRect:NSInsetRect(r,-1,-1)];
            NSString *tag = [NSString stringWithFormat:@" %lu ",(unsigned long)i+1];
            [tag drawAtPoint:NSMakePoint(MAX(NSMinX(frame),NSMinX(r)-[tag sizeWithAttributes:style].width-2),
                NSMidY(r)-6) withAttributes:style];
        }
        return;
    }
    NSColor *ink = [NSColor.systemTealColor colorWithAlphaComponent:.8];
    [self drawSelectionInFrame:frame];
    for (RSPinSpan *word in self.words) {
        if (NSIntersectionRange(word.range,self.selected).length) continue;
        NSRect r = projectBox(word.box,frame);
        [ink setFill]; r.size.height = 1;
        NSRectFillUsingOperation(r,NSCompositingOperationSourceOver);
    }
}
- (NSArray<NSValue *> *)checkedBoxes {
    if (!self.reviewing || !self.canReview) return @[];
    NSMutableArray *result = [NSMutableArray array];
    [self.checked enumerateIndexesUsingBlock:^(NSUInteger i, BOOL *stop) {
        [result addObject:[NSValue valueWithRect:self.matches[i].box]];
    }];
    return result;
}
@end

// Accurate Vision commonly returns the same box for each character of a
// word. Coalesce those boxes. A missing glyph box falls back to the line for
// selection only; a privacy match always needs its own measured range.
static void addLine(RSPinReading *out, VNRecognizedText *line, CGRect bounds, NSUInteger base) {
    NSString *text = line.string;
    NSUInteger start = out.words.count;
    NSCharacterSet *space = NSCharacterSet.whitespaceAndNewlineCharacterSet;
    for (NSUInteger i=0; i<text.length;) {
        NSRange range = [text rangeOfComposedCharacterSequenceAtIndex:i];
        i = NSMaxRange(range);
        if ([space characterIsMember:[text characterAtIndex:range.location]]) continue;
        VNRectangleObservation *glyph = [line boundingBoxForRange:range error:NULL];
        CGRect box = glyph ? validBox(glyph.boundingBox) : CGRectZero;
        if (CGRectIsEmpty(box)) {
            [out.words removeObjectsInRange:NSMakeRange(start,out.words.count-start)];
            [out.words addObject:span(NSMakeRange(base,text.length),bounds)];
            break;
        }
        range.location += base;
        if (out.words.count > start && CGRectEqualToRect(out.words.lastObject.box,box))
            out.words.lastObject.range = NSUnionRange(out.words.lastObject.range,range);
        else [out.words addObject:span(range,box)];
    }
}

static void addMatches(RSPinReading *out, NSString *text, NSUInteger base, CGSize size,
                       CGRect (^measure)(NSRange)) {
    if (out.incomplete) return;
    NSData *utf8 = [text dataUsingEncoding:NSUTF8StringEncoding];
    RSPinMatch found[RSMaxPinMatches];
    int count = rustshot_pin_matches(utf8.bytes,utf8.length,found,RSMaxPinMatches-out.matches.count);
    if (count < 0) { out.incomplete = YES; return; }
    for (int i=0; i<count; ++i) {
        NSRange range = NSMakeRange(found[i].start,found[i].length);
        if (!range.length || NSMaxRange(range)>text.length) { out.incomplete = YES; return; }
        CGRect box = validBox(measure(range));
        if (CGRectIsEmpty(box)) { out.incomplete = YES; return; }
        range.location += base;
        CGFloat pad = MAX(2,box.size.height*size.height*.12);
        RSPinSpan *match = span(range,validBox(CGRectInset(box,-pad/size.width,-pad/size.height)));
        match.kind = found[i].kind;
        [out.matches addObject:match];
    }
}

// Only the layout pass sees these temporary pixel measurements. Character
// and redaction boxes above remain in Vision's normalized coordinate space.
typedef struct { uint32_t start, length, word, x, y, width, height; } RSParagraphBox;
extern bool rustshot_macos_paragraph_breaks(const uint8_t *,size_t,const RSParagraphBox *,size_t,
                                             uint8_t *,size_t);

static CGRect paragraphPixels(CGRect box, CGSize size) {
    box = validBox(box);
    if (CGRectIsEmpty(box)) return CGRectZero;
    CGRect pixels = CGRectMake(box.origin.x*size.width,(1-CGRectGetMaxY(box))*size.height,
                               box.size.width*size.width,box.size.height*size.height);
    return CGRectIntersection(CGRectIntegral(pixels),(CGRect){CGPointZero,size});
}

static void paragraphAppend(NSMutableData *boxes, NSRange range, BOOL word, CGRect r) {
    RSParagraphBox entry = {(uint32_t)range.location,(uint32_t)range.length,word ? 1u : 0u,
        (uint32_t)r.origin.x,(uint32_t)r.origin.y,(uint32_t)r.size.width,(uint32_t)r.size.height};
    [boxes appendBytes:&entry length:sizeof(entry)];
}

static NSData *paragraphPlan(NSString *text, NSData *boxes) {
    if (!text.length || text.length > 100*1024 || !boxes.length ||
        boxes.length % sizeof(RSParagraphBox)) return nil;
    NSData *input = [text dataUsingEncoding:NSUTF8StringEncoding];
    NSMutableData *flags = [NSMutableData dataWithLength:text.length];
    if (!rustshot_macos_paragraph_breaks(input.bytes,input.length,boxes.bytes,
        boxes.length/sizeof(RSParagraphBox),flags.mutableBytes,flags.length)) return nil;
    return flags;
}

NSData *rsParagraphPlan(VNRecognizeTextRequest *request, NSString *text, CGSize pixels) {
    if (NSThread.isMainThread || request.results.count < 2 || request.results.count > 4096 ||
        !text.length || text.length > 100*1024 || !(pixels.width >= 1 && pixels.width <= 32768 &&
        pixels.height >= 1 && pixels.height <= 32768)) return nil;
    @try {
        NSMutableData *boxes = [NSMutableData data];
        NSUInteger offset = 0, remaining = 16384;
        NSCharacterSet *space = NSCharacterSet.whitespaceCharacterSet, *ink = space.invertedSet;
        for (VNRecognizedTextObservation *observation in request.results) {
            @autoreleasepool {
                VNRecognizedText *line = [observation topCandidates:1].firstObject;
                NSString *s = line.string;
                if (!s.length) continue;
                if (offset) ++offset;
                NSRange source = NSMakeRange(offset,s.length);
                if (NSMaxRange(source) > text.length ||
                    [text compare:s options:NSLiteralSearch range:source] != NSOrderedSame) return nil;
                CGRect box = paragraphPixels(observation.boundingBox,pixels);
                if (CGRectIsEmpty(box) || CGRectGetMinX(box) < 0 || CGRectGetMinY(box) < 0 ||
                    fabs(observation.topLeft.y-observation.topRight.y)*pixels.height > box.size.height*.35)
                    return nil;
                paragraphAppend(boxes,source,NO,box);
                offset += s.length;
                if ([s rangeOfCharacterFromSet:space].location == NSNotFound) continue;
                // Measure word gaps for table/column boundaries. Vision may
                // return only a shared line box. In that case use line layout.
                NSUInteger baseline = boxes.length;
                CGFloat right = 0;
                for (NSUInteger i=0; i<s.length;) {
                    NSUInteger start = [s rangeOfCharacterFromSet:ink options:0
                        range:NSMakeRange(i,s.length-i)].location;
                    if (start == NSNotFound) break;
                    if (!remaining) return nil;
                    --remaining;
                    i = [s rangeOfCharacterFromSet:space options:0
                        range:NSMakeRange(start,s.length-start)].location;
                    if (i == NSNotFound) i = s.length;
                    NSRange word = NSMakeRange(start,i-start);
                    VNRectangleObservation *part = [line boundingBoxForRange:word error:NULL];
                    CGRect r = part ? CGRectIntersection(box,paragraphPixels(part.boundingBox,pixels)) : CGRectZero;
                    if (CGRectIsEmpty(r) || CGRectGetMinX(r) < right) {
                        boxes.length = baseline;
                        break;
                    }
                    word.location += source.location;
                    paragraphAppend(boxes,word,YES,r);
                    right = CGRectGetMaxX(r);
                }
            }
        }
        return offset == text.length ? paragraphPlan(text,boxes) : nil;
    } @catch (NSException *error) {
        // Missing layout must not suppress a valid verbatim recognition.
        return nil;
    }
}

NSString *rsParagraphCopy(NSString *text, NSData *plan, NSRange range) {
    if (!range.length || range.location > text.length || range.length > text.length-range.location ||
        !NSEqualRanges(range,[text rangeOfComposedCharacterSequencesForRange:range])) return nil;
    if (!plan || plan.length != text.length) return [text substringWithRange:range];
    const uint8_t *flags = plan.bytes;
    NSMutableString *out = [NSMutableString string];
    NSUInteger start = range.location, end = NSMaxRange(range);
    // Only join when the user selected a character on both sides of this
    // line break. A selection ending with a newline retains that newline.
    for (NSUInteger i=start+1; i+1<end; ++i) {
        if (!flags[i] || [text characterAtIndex:i] != '\n') continue;
        [out appendString:[text substringWithRange:NSMakeRange(start,i-start)]];
        if (flags[i] == 2) [out appendString:@" "];
        start = i+1;
    }
    [out appendString:[text substringWithRange:NSMakeRange(start,end-start)]];
    return out;
}

static RSPinReading *readImage(CGImageRef image, VNRecognizeTextRequest *request, BOOL sensitiveOnly) {
    if (!image || !request || NSThread.isMainThread) return nil;
    VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:image options:@{}];
    if (![handler performRequests:@[request] error:NULL] || request.results.count > 4096) return nil;
    RSPinReading *out = [RSPinReading new];
    NSMutableString *body = sensitiveOnly ? nil : [NSMutableString string];
    NSUInteger length = 0;
    CGSize size = CGSizeMake(CGImageGetWidth(image),CGImageGetHeight(image));
    for (VNRecognizedTextObservation *observation in request.results) {
        @autoreleasepool {
            VNRecognizedText *line = [observation topCandidates:1].firstObject;
            if (!line.string.length) continue;
            CGRect box = validBox(observation.boundingBox);
            if (CGRectIsEmpty(box)) return nil;
            if (length) { ++length; [body appendString:@"\n"]; }
            if (length + line.string.length > RSMaxPinCharacters) return nil;
            if (!sensitiveOnly) addLine(out,line,box,length);
            addMatches(out,line.string,length,size,^CGRect(NSRange range) {
                VNRectangleObservation *candidate = [line boundingBoxForRange:range error:NULL];
                return candidate ? candidate.boundingBox : CGRectZero;
            });
            if (sensitiveOnly && out.incomplete) return out;
            length += line.string.length;
            [body appendString:line.string];
        }
    }
    out.text = body;
    if (!sensitiveOnly && out.words.count)
        out.paragraphPlan = rsParagraphPlan(request,body,size);
    return sensitiveOnly || out.words.count ? out : nil;
}

RSPinReading *rsPinRead(CGImageRef image, VNRecognizeTextRequest *request) {
    return readImage(image,request,NO);
}

typedef struct { uint32_t x, y, width, height; } RSOCRArea;
extern bool rustshot_ocr_suggestions(const uint8_t *,size_t,const RSOCRArea *,size_t,uint8_t *);

static void bindEditorLines(RSPinReading *reading, id pixels, NSArray<NSValue *> *rects) {
    CGImageRef image = (__bridge CGImageRef)pixels;
    if (!image || !reading.text.length || !rects.count ||
        rects.count != [reading.text componentsSeparatedByString:@"\n"].count) return;
    CGRect bounds = CGRectMake(0,0,CGImageGetWidth(image),CGImageGetHeight(image));
    NSMutableData *areas = [NSMutableData data];
    for (NSValue *value in rects) {
        CGRect b = value.rectValue;
        if (CGRectIsEmpty(b) || !CGRectContainsRect(bounds,b) || !CGRectEqualToRect(b,CGRectIntegral(b))) return;
        RSOCRArea box = {(uint32_t)b.origin.x,(uint32_t)b.origin.y,(uint32_t)b.size.width,(uint32_t)b.size.height};
        [areas appendBytes:&box length:sizeof(box)];
    }
    NSData *text = [reading.text dataUsingEncoding:NSUTF8StringEncoding];
    NSMutableData *flags = [NSMutableData dataWithLength:rects.count];
    if (!rustshot_ocr_suggestions(text.bytes,text.length,areas.bytes,rects.count,flags.mutableBytes)) return;
    reading.editorPixels = pixels;
    reading.editorRects = rects;
    reading.suggestions = flags;
}

RSPinReading *rsEditorTextOnly(NSString *text) {
    if (!text.length || text.length > RSMaxPinCharacters) return nil;
    NSArray<NSString *> *lines = [text componentsSeparatedByString:@"\n"];
    if (lines.count > 4096 || [lines containsObject:@""]) return nil;
    RSPinReading *reading = [RSPinReading new];
    reading.text = text;
    reading.editorTextOnly = YES;
    return reading;
}

RSPinReading *rsEditorRead(CGImageRef image, VNRecognizeTextRequest *request) {
    RSPinReading *reading = rsPinRead(image,request);
    if (!reading) return nil;
    // Keep the complete observation rectangles from this same request. A
    // clipped, partial or multi-line observation is usable for text only.
    @try {
        NSMutableArray *rects = [NSMutableArray array];
        CGSize size = CGSizeMake(CGImageGetWidth(image),CGImageGetHeight(image));
        NSUInteger base = 0;
        for (VNRecognizedTextObservation *item in request.results) {
            NSString *line = [item topCandidates:1].firstObject.string;
            if (!line.length) continue;
            if (base) ++base;
            CGRect box = item.boundingBox;
            if (base+line.length > reading.text.length ||
                ![line stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length ||
                [reading.text compare:line options:NSLiteralSearch range:NSMakeRange(base,line.length)] != NSOrderedSame ||
                [line rangeOfCharacterFromSet:NSCharacterSet.newlineCharacterSet].location != NSNotFound ||
                CGRectIsEmpty(validBox(box)) || !CGRectContainsRect(CGRectMake(0,0,1,1),box)) return reading;
            [rects addObject:[NSValue valueWithRect:paragraphPixels(box,size)]];
            base += line.length;
        }
        if (base == reading.text.length) bindEditorLines(reading,(__bridge id)image,rects);
    } @catch (NSException *error) { /* Preserve the verbatim result without fill authority. */ }
    return reading;
}

RSPinReading *rsReadSensitive(CGImageRef image, VNRecognizeTextRequest *request) {
    return readImage(image,request,YES);
}

static RSPinReading *directWords(void) {
    RSPinReading *r = [RSPinReading new];
    r.text = @"Alpha 🎨\nBravo beta";
    NSMutableData *lines = [NSMutableData data];
    paragraphAppend(lines,NSMakeRange(0,8),NO,CGRectMake(10,10,240,20));
    paragraphAppend(lines,NSMakeRange(9,10),NO,CGRectMake(10,36,240,20));
    r.paragraphPlan = paragraphPlan(r.text,lines);
    [r.words addObject:span(NSMakeRange(0,1),CGRectMake(.10,.62,.05,.12))];
    [r.words addObject:span(NSMakeRange(1,4),CGRectMake(.15,.62,.20,.12))];
    [r.words addObject:span(NSMakeRange(6,2),CGRectMake(.42,.62,.10,.12))];
    [r.words addObject:span(NSMakeRange(9,5),CGRectMake(.10,.20,.25,.12))];
    [r.words addObject:span(NSMakeRange(15,4),CGRectMake(.40,.20,.20,.12))];
    RSPinSpan *match = span(NSMakeRange(9,5),CGRectMake(.10,.20,.25,.12));
    match.kind = 1;
    [r.matches addObject:match];
    return r;
}
#ifdef RUSTSHOT_SMOKE
RSPinReading *rsDirectReadingFixture(void) { return directWords(); }

RSPinReading *rsEditorReadingFixture(NSString *text, id pixels, NSArray<NSValue *> *rects) {
    RSPinReading *reading = [RSPinReading new];
    reading.text = text;
    bindEditorLines(reading,pixels,rects);
    if (!reading.editorRects) return nil;
    CGImageRef image = (__bridge CGImageRef)pixels;
    CGFloat width = CGImageGetWidth(image), height = CGImageGetHeight(image);
    NSUInteger offset = 0, i = 0;
    for (NSString *line in [text componentsSeparatedByString:@"\n"]) {
        CGRect b = rects[i++].rectValue;
        CGRect box = CGRectMake(b.origin.x/width,1-CGRectGetMaxY(b)/height,b.size.width/width,b.size.height/height);
        [reading.words addObject:span(NSMakeRange(offset,line.length),box)];
        offset += line.length+1;
    }
    return reading;
}

// Only Vision's observations are synthetic. Exercise the real Rust matcher,
// UTF-16 ranges, outward padding and review state without any model or text file.
RSPinReading *rsSensitiveFixture(NSString *text, CGSize size, NSDictionary<NSValue *, NSValue *> *boxes) {
    RSPinReading *out = [RSPinReading new];
    addMatches(out,text,0,size,^CGRect(NSRange range) {
        NSValue *value = boxes[[NSValue valueWithRange:range]];
        return value ? value.rectValue : CGRectZero;
    });
    return out;
}
#endif

// Composite into a new independent sRGB bitmap. Outward rounding and copy
// blending overwrite every covered pixel, including formerly transparent ones.
CGImageRef rsPinRedact(CGImageRef image, NSArray<NSValue *> *boxes) {
    if (!image || !boxes.count || boxes.count > RSMaxPinMatches) return NULL;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    if (!w || !h || w>32768 || h>32768 || w*h>40000000) return NULL;
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return NULL;
    CGContextRef c = CGBitmapContextCreate(NULL,w,h,8,w*4,space,
        kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(space);
    if (!c) return NULL;
    @try {
        CGRect frame = CGRectMake(0,0,w,h);
        CGContextSetBlendMode(c,kCGBlendModeCopy);
        CGContextDrawImage(c,frame,image);
        CGContextSetShouldAntialias(c,false);
        CGContextSetRGBFillColor(c,0,0,0,1);
        for (NSValue *value in boxes) {
            CGRect box = validBox(value.rectValue);
            if (CGRectIsEmpty(box)) return NULL;
            CGContextFillRect(c,CGRectIntegral(projectBox(box,frame)));
        }
        return CGBitmapContextCreateImage(c);
    } @finally { CGContextRelease(c); }
}

// Synthetic ranges only. This fixture needs no AppKit window, Vision model,
// permission prompt or general pasteboard.
int rustshot_macos_pin_test_mark_ranges(void) {
    @autoreleasepool {
        RSPinReading *r = directWords();
        CGRect frame = CGRectMake(0,0,100,100);
        [r startAt:CGPointMake(20,26) frame:frame];
        [r extendTo:CGPointMake(47,68) frame:frame];
        [r endSelectionDrag];
        NSArray<NSValue *> *boxes = r.selectionBoxes;
        if (![r.selectedText isEqual:@"🎨\nBravo"] || boxes.count != 2 ||
            !CGRectEqualToRect(boxes[0].rectValue,r.words[2].box) ||
            !CGRectEqualToRect(boxes[1].rectValue,r.words[3].box)) return 1;
        [r beginReview];
        if (!r.reviewing || r.selectionBoxes || r.selectionRange.length) return 2;
        r = [RSPinReading new];
        r.text = @"重复 重复\n重复";
        [r.words addObject:span(NSMakeRange(0,2),CGRectMake(.1,.7,.2,.1))];
        [r.words addObject:span(NSMakeRange(3,2),CGRectMake(.5,.7,.2,.1))];
        [r.words addObject:span(NSMakeRange(6,2),CGRectMake(.1,.2,.2,.1))];
        RSPinHits *hits = [r findLiteral:@"重复"];
        if (hits.count != 3 || ![hits selectIndex:1 inReading:r]) return 3;
        boxes = r.selectionBoxes;
        if (boxes.count != 1 || !CGRectEqualToRect(boxes[0].rectValue,r.words[1].box)) return 4;
        // A partial Find match cannot authorize a whole shared word box.
        if (![[r findLiteral:@"复"] selectIndex:1 inReading:r] || r.selectionBoxes) return 5;
        [r selectAll];
        if (r.selectionBoxes.count != 3) return 6;
        [r.words removeObjectAtIndex:1];
        if (r.selectionBoxes) return 7;
        r = [RSPinReading new];
        r.text = [@"文" stringByPaddingToLength:RSMaxFindBoxes+1 withString:@"文" startingAtIndex:0];
        for (NSUInteger i=0; i<r.text.length; ++i)
            [r.words addObject:span(NSMakeRange(i,1),CGRectMake(.1,.1,.2,.1))];
        [r selectAll];
        if (r.selectionBoxes) return 8;
        r.selected = NSMakeRange(1,RSMaxFindBoxes);
        if (r.selectionBoxes.count != RSMaxFindBoxes) return 9;
        r.words.lastObject.box = CGRectMake(NAN,0,1,1);
        return r.selectionBoxes ? 10 : 0;
    }
}

int rustshot_macos_pin_test_find(void) {
    @autoreleasepool {
        RSPinReading *r = directWords();
        RSPinHits *hits = [r findLiteral:@"a"];
        if (hits.count != 3 || hits.truncated || hits.boxes.count != 3 || r.selectedText ||
            [hits selectIndex:0 inReading:directWords()] || [hits selectIndex:3 inReading:r]) return 1;
        if (![hits selectIndex:1 inReading:r] || ![r.selectedText isEqual:@"a"] ||
            r.selected.location != 11 || [r findLiteral:@"A"].count != 1) return 2;
        RSPinHits *emoji = [r findLiteral:@"🎨"];
        if (emoji.count != 1 || ![emoji selectIndex:0 inReading:r] || ![r.selectedText isEqual:@"🎨"] ||
            [r findLiteral:@" \n"] || [r findLiteral:@"🎨\nBra"].boxes.count != 2) return 3;
        [r beginReview];
        if ([r findLiteral:@"Bravo"] || [hits selectIndex:0 inReading:r] || hits.boxes || r.selectedText) return 4;
        r = [RSPinReading new];
        r.text = @"aaaa e\u0301 👩‍💻";
        [r.words addObject:span(NSMakeRange(0,r.text.length),CGRectMake(0,0,1,1))];
        hits = [r findLiteral:@"aa"];
        if (hits.count != 3 || hits.boxes.count != 1 || [r findLiteral:@"e"].count ||
            [r findLiteral:@"👩"].count || [r findLiteral:@"👩‍💻"].count != 1) return 5;
        r = [RSPinReading new];
        r.text = [@"文" stringByPaddingToLength:RSMaxFindHits+1 withString:@"文" startingAtIndex:0];
        [r.words addObject:span(NSMakeRange(0,r.text.length),CGRectMake(0,0,1,1))];
        hits = [r findLiteral:@"文"];
        if (!hits.truncated || hits.count != RSMaxFindHits || hits.boxes || [r findLiteral:r.text]) return 6;
        return 0;
    }
}

bool rustshot_macos_pin_test_reading(void) {
    @autoreleasepool {
        RSPinReading *direct = directWords();
        NSRect scaled = NSMakeRect(20,50,400,200);
        NSPoint a = NSMakePoint(70,186), b = NSMakePoint(220,102);
        if (![direct hasTextAt:a frame:scaled] || [direct hasTextAt:NSMakePoint(200,150) frame:scaled] ||
            ![direct beginSelectionAt:a frame:scaled clicks:1] || direct.selectedText) return false;
        [direct extendTo:b frame:scaled];
        [direct endSelectionDrag];
        [direct extendTo:a frame:scaled];
        if (![direct.selectedText isEqual:@"Alpha 🎨\nBravo beta"]) return false;
        if (![direct.selectedParagraphs isEqual:@"Alpha 🎨 Bravo beta"] ||
            ![rsParagraphCopy(direct.text,direct.paragraphPlan,NSMakeRange(6,6)) isEqual:@"🎨 Bra"] ||
            ![rsParagraphCopy(direct.text,direct.paragraphPlan,NSMakeRange(0,9)) isEqual:@"Alpha 🎨\n"] ||
            rsParagraphCopy(direct.text,direct.paragraphPlan,NSMakeRange(7,4)) ||
            rsParagraphCopy(direct.text,direct.paragraphPlan,NSMakeRange(NSNotFound,0))) return false;
        [direct beginSelectionAt:a frame:scaled clicks:2];
        if (![direct.selectedText isEqual:@"Alpha"]) return false;
        [direct beginSelectionAt:b frame:scaled clicks:3];
        if (![direct.selectedText isEqual:@"Bravo beta"]) return false;
        [direct clearSelection];
        if (direct.selectedText || direct.selectedParagraphs) return false;
        RSPinReading *r = [RSPinReading new];
        r.text = @"A 🎨\nB";
        [r.words addObject:span(NSMakeRange(0,1),CGRectMake(.1,.7,.2,.2))];
        [r.words addObject:span(NSMakeRange(2,2),CGRectMake(.4,.7,.2,.2))];
        [r.words addObject:span(NSMakeRange(5,1),CGRectMake(.1,.1,.2,.2))];
        NSRect frame = NSMakeRect(20,30,200,100);
        [r startAt:NSMakePoint(60,50) frame:frame];
        [r extendTo:NSMakePoint(120,110) frame:frame];
        if (![r.selectedText isEqualToString:@"🎨\nB"]) return false;
        [r selectAll];
        if (![r.selectedText isEqualToString:r.text]) return false;
        [r.matches addObject:r.words.firstObject];
        [r.matches addObject:r.words.lastObject];
        [r beginReview];
        if (!r.reviewing || r.selectedText || r.selectedParagraphs || r.checkedBoxes.count) return false;
        [r startAt:NSMakePoint(60,110) frame:frame];
        if (r.checkedCount != 1 || !NSEqualRects(r.checkedBoxes.firstObject.rectValue,r.words.firstObject.box))
            return false;
        [r startAt:NSMakePoint(60,110) frame:frame];
        if (r.checkedCount) return false;
        [r selectAll];
        if (r.checkedCount != 2 || r.selectedText) return false;
        [r endReview];
        if (r.reviewing || r.checkedBoxes.count) return false;
        r.incomplete = YES;
        [r beginReview];
        return !r.reviewing && !r.canReview;
    }
}
