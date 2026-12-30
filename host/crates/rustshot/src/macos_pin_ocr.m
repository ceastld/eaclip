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
@property(nonatomic,strong) NSMutableArray<RSPinSpan *> *words, *matches;
@property(nonatomic,strong) NSMutableIndexSet *checked;
@property(nonatomic) NSUInteger anchor;
@property(nonatomic) NSInteger granularity;
@property(nonatomic) NSRange selected;
@property(nonatomic) BOOL reviewing;
@property(nonatomic,readwrite) BOOL incomplete;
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
    return sensitiveOnly || out.words.count ? out : nil;
}

RSPinReading *rsPinRead(CGImageRef image, VNRecognizeTextRequest *request) {
    return readImage(image,request,NO);
}

RSPinReading *rsReadSensitive(CGImageRef image, VNRecognizeTextRequest *request) {
    return readImage(image,request,YES);
}

static RSPinReading *directWords(void) {
    RSPinReading *r = [RSPinReading new];
    r.text = @"Alpha 🎨\nBravo beta";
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
        [direct beginSelectionAt:a frame:scaled clicks:2];
        if (![direct.selectedText isEqual:@"Alpha"]) return false;
        [direct beginSelectionAt:b frame:scaled clicks:3];
        if (![direct.selectedText isEqual:@"Bravo beta"]) return false;
        [direct clearSelection];
        if (direct.selectedText) return false;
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
        if (!r.reviewing || r.selectedText || r.checkedBoxes.count) return false;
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
