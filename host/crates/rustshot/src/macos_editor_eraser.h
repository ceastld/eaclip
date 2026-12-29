#pragma once
// Private to macos_editor.m. A pixel eraser never samples the source. It
// clears ink inside one isolated annotation layer, leaving all other layers
// (especially solid covers and the cached privacy filters) intact.
static BOOL rseEraser(RSETool tool) { return tool == RSEEraser || tool == RSEPixelEraser; }
static void rseMark(CGContextRef c, RSEMark *m, BOOL allowSample);
static void rseClipBrush(CGContextRef c, RSEMark *m);

@interface RSEEraseStroke : NSObject
@property(strong) NSMutableData *points;
@property CGFloat diameter;
@property CGRect crop;
@property(strong) RSShape *shape;
@end
@implementation RSEEraseStroke
@end

// The stroke is shared by every annotation hit in one drag. Its samples
// become immutable on release. Undo and canvas copies share the old links.
@interface RSECut : NSObject
@property(strong) RSECut *previous;
@property(strong) RSEEraseStroke *stroke;
@property CGAffineTransform toLocal;
@property NSUInteger depth;
@end
@implementation RSECut
@end

enum { RSECutBudget = 524288 };
static NSUInteger rseCutCost(NSArray<RSEMark *> *marks) {
    NSUInteger count = 0;
    for (RSEMark *m in marks) for (RSECut *cut = m.cut; cut; cut = cut.previous)
        count += cut.stroke.points.length / sizeof(CGPoint);
    return count;
}

static CGAffineTransform rseCutWorld(RSEMark *m) {
    CGAffineTransform t = m.cut ? m.cutTransform : CGAffineTransformIdentity;
    t.tx += m.offset.x;
    t.ty += m.offset.y;
    return t;
}

// Resizing a label can shift its start a second time to pin the opposite
// corner. Map relative to the actual new start, including that adjustment.
static void rseScaleCuts(RSEMark *old, RSEMark *next, CGAffineTransform t) {
    if (!old.cut) return;
    CGPoint p = CGPointApplyAffineTransform(old.start,t);
    t.tx += next.start.x-p.x;
    t.ty += next.start.y-p.y;
    next.cutTransform = CGAffineTransformConcat(old.cutTransform,t);
}

static BOOL rseCutAt(RSEMark *m, CGPoint point) {
    CGAffineTransform world = rseCutWorld(m);
    for (RSECut *cut = m.cut; cut; cut = cut.previous) {
        RSEEraseStroke *stroke = cut.stroke;
        CGAffineTransform t = CGAffineTransformConcat(cut.toLocal,world);
        CGPoint p = CGPointApplyAffineTransform(point,CGAffineTransformInvert(t));
        if (!CGRectContainsPoint(stroke.crop,p) ||
            (stroke.shape && !CGPathContainsPoint(stroke.shape.path,NULL,p,false))) continue;
        const CGPoint *points = stroke.points.bytes;
        NSUInteger n = stroke.points.length/sizeof(CGPoint);
        for (NSUInteger i=0; i<n; ++i)
            if (rseNearSegment(p,points[i ? i-1 : 0],points[i],stroke.diameter/2)) return YES;
    }
    return NO;
}

static void rseClearCuts(CGContextRef c, RSEMark *m) {
    CGAffineTransform world = rseCutWorld(m);
    for (RSECut *cut = m.cut; cut; cut = cut.previous) {
        RSEEraseStroke *stroke = cut.stroke;
        const CGPoint *points = stroke.points.bytes;
        NSUInteger n = stroke.points.length/sizeof(CGPoint);
        if (!n) continue;
        CGContextSaveGState(c);
        CGContextConcatCTM(c,CGAffineTransformConcat(cut.toLocal,world));
        CGContextBeginPath(c);
        CGContextClipToRect(c,stroke.crop);
        if (stroke.shape) {
            CGContextAddPath(c,stroke.shape.path);
            CGContextClip(c);
        }
        CGContextSetBlendMode(c,kCGBlendModeClear);
        if (n == 1) CGContextFillEllipseInRect(c,rseDab(points[0],stroke.diameter));
        else {
            CGContextSetLineDash(c,0,NULL,0);
            CGContextSetLineCap(c,kCGLineCapRound);
            CGContextSetLineJoin(c,kCGLineJoinRound);
            CGContextSetLineWidth(c,stroke.diameter);
            CGContextAddLines(c,points,n);
            CGContextStrokePath(c);
        }
        CGContextRestoreGState(c);
    }
}

// Test the swept brush against actual painted alpha, so hollow polygons,
// previous cuts, multiline text and dashed arrows have the same hit area as
// export. Only a small transparent tile is rendered, never the source bitmap.
// A missed pointer event may produce a long diagonal. Split it before
// allocating the tile. A scratch allocation failure cancels the whole drag.
static int rseEraseHit(NSArray<RSEMark *> *marks, NSUInteger index, CGRect ink,
                       RSEEraseStroke *stroke, CGPoint a, CGPoint b) {
    CGRect sweep = CGRectUnion(rseDab(a,stroke.diameter),rseDab(b,stroke.diameter));
    CGRect box = CGRectIntersection(CGRectIntersection(sweep,ink),stroke.crop);
    if (CGRectIsEmpty(box)) return 0;
    box = CGRectIntegral(box);
    if (box.size.width > 512 || box.size.height > 512) {
        CGPoint mid = CGPointMake((a.x+b.x)/2,(a.y+b.y)/2);
        int hit = rseEraseHit(marks,index,ink,stroke,a,mid);
        return hit ? hit : rseEraseHit(marks,index,ink,stroke,mid,b);
    }
    RSEMark *m = marks[index];
    size_t w = box.size.width, h = box.size.height;
    CGContextRef c = rseBitmap(w,h);
    if (!c) return -1;
    @try {
        CGContextClearRect(c,CGRectMake(0,0,w,h));
        CGContextTranslateCTM(c,-box.origin.x,CGRectGetMaxY(box));
        CGContextScaleCTM(c,1,-1);
        CGContextSaveGState(c);
        CGContextClipToRect(c,stroke.crop);
        if (stroke.shape) {
            CGContextAddPath(c,stroke.shape.path);
            CGContextClip(c);
        }
        if (CGPointEqualToPoint(a,b)) CGContextAddEllipseInRect(c,rseDab(a,stroke.diameter));
        else {
            CGContextSetLineWidth(c,stroke.diameter);
            CGContextSetLineCap(c,kCGLineCapRound);
            CGContextMoveToPoint(c,a.x,a.y);
            CGContextAddLineToPoint(c,b.x,b.y);
            CGContextReplacePathWithStrokedPath(c);
        }
        CGContextClip(c);
        if (rseLayer(m) < 2) CGContextFillRect(c,rseFrame(m));
        else rseMark(c,m,NO);
        CGContextRestoreGState(c);
        // A dab entirely on locked ink must not delete an object beneath it.
        for (NSUInteger i=0; i<marks.count; ++i) {
            RSEMark *mask = marks[i];
            // Covers always draw last. Other masks only occlude earlier ink
            // and lower effects. New ink over a filter remains erasable.
            if (!rseProtected(mask) || (i < index && rseLayer(m) == 2 && mask.tool != RSECover)) continue;
            if (!CGRectIntersectsRect(rseFrame(mask),box)) continue;
            CGContextSaveGState(c);
            CGContextSetShouldAntialias(c,false);
            CGContextTranslateCTM(c,mask.offset.x,mask.offset.y);
            if (rseBrush(mask.tool)) {
                CGContextSetLineCap(c,kCGLineCapRound);
                CGContextSetLineJoin(c,kCGLineJoinRound);
                CGContextSetLineWidth(c,rseInkWidth(mask));
                rseClipBrush(c,mask);
            }
            CGContextClearRect(c,CGRectIntegral(rseBounds(mask)));
            CGContextRestoreGState(c);
        }
        CGContextFlush(c);
        const uint8_t *bytes = CGBitmapContextGetData(c);
        for (size_t i=3; i<w*h*4; i+=4) if (bytes[i]) return 1;
        return 0;
    } @finally { CGContextRelease(c); }
}

@interface RSEEraseJob : NSObject
@property(strong) NSArray<RSEMark *> *original, *preview;
@property(strong) id source;
@property(strong) NSArray<NSValue *> *bounds;
@property(strong) NSMutableIndexSet *hits;
@property(strong) RSEEraseStroke *stroke;
@property BOOL local, failed;
@property NSUInteger previousCost;
- (instancetype)initWithMarks:(NSArray<RSEMark *> *)marks crop:(CGRect)crop shape:(RSShape *)shape
                     diameter:(CGFloat)diameter local:(BOOL)local;
- (void)extend:(CGPoint)p;
@end

@implementation RSEEraseJob
- (instancetype)initWithMarks:(NSArray<RSEMark *> *)marks crop:(CGRect)crop shape:(RSShape *)shape
                     diameter:(CGFloat)diameter local:(BOOL)local {
    if (!(self = [super init])) return nil;
    _original = marks;
    _local = local;
    _stroke = [RSEEraseStroke new];
    _stroke.diameter = diameter;
    _stroke.points = [NSMutableData data];
    _stroke.crop = crop;
    _stroke.shape = shape;
    _hits = [NSMutableIndexSet indexSet];
    _previousCost = rseCutCost(marks);
    NSMutableArray *bounds = [NSMutableArray array];
    for (RSEMark *m in marks) [bounds addObject:[NSValue valueWithRect:rseInkBounds(m)]];
    _bounds = bounds;
    return self;
}
- (void)extend:(CGPoint)p {
    if (self.failed) return;
    NSMutableData *data = self.stroke.points;
    NSUInteger n = data.length/sizeof(CGPoint);
    CGPoint a = n ? ((const CGPoint *)data.bytes)[n-1] : p;
    if (n && rseaDist(a,p) < .25) return;
    if (n >= 4096) { self.failed = YES; return; }
    [data appendBytes:&p length:sizeof(CGPoint)];
    NSUInteger before = self.hits.count;
    for (NSUInteger i=0; i<self.original.count; ++i) {
        RSEMark *m = self.original[i];
        if (rseProtected(m) || (self.local && rseLayer(m) < 2) || [self.hits containsIndex:i]) continue;
        int hit = rseEraseHit(self.original,i,self.bounds[i].rectValue,self.stroke,a,p);
        if (hit < 0 || (hit && self.local && m.cut.depth >= 128)) { self.failed = YES; return; }
        if (hit) [self.hits addIndex:i];
    }
    // Bound total replay work, even if one stroke hits many stacked objects.
    if (self.local && self.hits.count && self.previousCost+(n+1)*self.hits.count > RSECutBudget) {
        self.failed = YES;
        return;
    }
    if (before == self.hits.count) return;
    NSMutableArray *next = [self.original mutableCopy];
    if (!self.local) [next removeObjectsAtIndexes:self.hits];
    else [self.hits enumerateIndexesUsingBlock:^(NSUInteger i, BOOL *stop) {
        RSEMark *old = self.original[i], *copy = [old copy];
        RSECut *cut = [RSECut new];
        cut.previous = old.cut;
        cut.depth = old.cut.depth+1;
        cut.stroke = self.stroke;
        cut.toLocal = CGAffineTransformInvert(rseCutWorld(old));
        copy.cutTransform = old.cut ? old.cutTransform : CGAffineTransformIdentity;
        copy.cut = cut;
        next[i] = copy;
    }];
    self.preview = next;
}
@end
