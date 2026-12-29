#pragma once
#import "macos_selection.h"

// The active stroke is view-only. On release a single validated Rust snapshot
// replaces the blank polygon, without generating hundreds of history entries.
@interface RSELassoTrace : NSObject
@property(nonatomic,strong) RSShape *blank;
@property(nonatomic) CGRect host;
@property(nonatomic,readonly) CGPathRef path;
@property(nonatomic,readonly) NSUInteger count;
@property(nonatomic,readonly) BOOL overflow;
- (void)reset;
- (void)append:(CGPoint)point;
- (RSShape *)complete:(int *)status;
- (void)drawClosure:(CGContextRef)context unit:(CGFloat)unit;
@end

@implementation RSELassoTrace {
    NSMutableData *_samples;
    CGMutablePathRef _line;
    CGPoint _first, _last;
}
- (void)dealloc { if (_line) CGPathRelease(_line); }
- (CGPathRef)path { return _line; }
- (NSUInteger)count { return _samples.length / sizeof(RSLassoPoint); }
- (void)reset {
    if (_line) CGPathRelease(_line);
    _line = CGPathCreateMutable();
    _samples = [NSMutableData dataWithCapacity:sizeof(RSLassoPoint)*128];
    _overflow = NO;
}
- (void)append:(CGPoint)p {
    if (_overflow) return;
    if (!isfinite(p.x) || !isfinite(p.y)) { _overflow = YES; return; }
    p.x = MIN(CGRectGetMaxX(_host),MAX(CGRectGetMinX(_host),p.x));
    p.y = MIN(CGRectGetMaxY(_host),MAX(CGRectGetMinY(_host),p.y));
    if (self.count && hypot(p.x-_last.x,p.y-_last.y) < .5) return;
    if (self.count >= RSLassoLimit) { _overflow = YES; return; }
    if (!self.count) {
        _first = p;
        CGPathMoveToPoint(_line,NULL,p.x,p.y);
    } else CGPathAddLineToPoint(_line,NULL,p.x,p.y);
    _last = p;
    RSLassoPoint sample = {p.x,p.y};
    [_samples appendBytes:&sample length:sizeof(sample)];
}
- (RSShape *)complete:(int *)status {
    if (_overflow) { *status = -2; return nil; }
    return [RSShape lasso:_samples from:_blank host:_host status:status];
}
- (void)drawClosure:(CGContextRef)context unit:(CGFloat)unit {
    if (!self.count) return;
    CGContextSaveGState(context);
    CGColorRef ink = (_overflow ? NSColor.systemRedColor : NSColor.whiteColor).CGColor;
    if (self.count > 2) {
        CGFloat dash[] = {4*unit,3*unit};
        CGContextSetLineDash(context,0,dash,2);
        CGContextSetStrokeColorWithColor(context,ink);
        CGContextMoveToPoint(context,_last.x,_last.y);
        CGContextAddLineToPoint(context,_first.x,_first.y);
        CGContextStrokePath(context);
    }
    CGContextSetFillColorWithColor(context,ink);
    CGContextFillEllipseInRect(context,CGRectMake(_first.x-3*unit,_first.y-3*unit,6*unit,6*unit));
    CGContextRestoreGState(context);
}
@end
