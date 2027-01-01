#pragma once
#import <CoreGraphics/CoreGraphics.h>
#include <math.h>

// Image-space counterpart of arrow_geometry.rs. Keep the previous Mac solid
// head as the zero/default style. The six presets follow ArrowPreset::ALL.
typedef NS_ENUM(NSInteger, RSEArrowKind) {
    RSEAClassic, RSEALine, RSEASingle, RSEADouble, RSEAFilled, RSEAFilledDouble, RSEADart
};

typedef struct {
    CGMutablePathRef shaft, heads;
    BOOL filled;
} RSEArrowPaths;

// The user drags the point at t=.5, not the quadratic control point.
typedef struct { CGPoint a, b, bend; } RSEAxis;
static inline CGPoint rseaAdd(CGPoint p, CGPoint v, CGFloat n) {
    return CGPointMake(p.x+v.x*n,p.y+v.y*n);
}
static inline CGFloat rseaDist(CGPoint a, CGPoint b) {
    return hypot(b.x-a.x,b.y-a.y);
}
static inline CGPoint rseaUnit(CGPoint a, CGPoint b) {
    CGFloat length = rseaDist(a,b);
    return length < 1e-8 ? CGPointMake(1,0) : CGPointMake((b.x-a.x)/length,(b.y-a.y)/length);
}
static inline CGPoint rseaAt(RSEAxis s, CGFloat t) {
    CGPoint p = CGPointMake(s.a.x+(s.b.x-s.a.x)*t,s.a.y+(s.b.y-s.a.y)*t);
    return rseaAdd(p,s.bend,4*t*(1-t));
}
static inline CGPoint rseaDerivative(RSEAxis s, CGFloat t) {
    return rseaAdd(CGPointMake(s.b.x-s.a.x,s.b.y-s.a.y),s.bend,4-8*t);
}
static inline CGFloat rseaLength(RSEAxis s, CGFloat end, NSUInteger n) {
    CGFloat length = 0;
    CGPoint a = s.a;
    for (NSUInteger i=1; i<=n; ++i) {
        CGPoint b = rseaAt(s,end*i/n);
        length += rseaDist(a,b);
        a = b;
    }
    return length;
}

// Find the first circle crossing from the tip, including on a returning curve.
static CGFloat rseaAnchor(RSEAxis s, BOOL end, CGFloat radius, CGFloat chord) {
    CGFloat inward = end ? -1 : 1, tip = end ? 1 : 0;
    if (CGPointEqualToPoint(s.bend,CGPointZero)) return tip+inward*radius/chord;
    CGPoint apex = end ? s.b : s.a;
    CGFloat inside = tip;
    for (int i=1; i<=64; ++i) {
        CGFloat outside = tip+inward*i/64.;
        if (rseaDist(apex,rseaAt(s,outside)) >= radius) {
            for (int j=0; j<18; ++j) {
                CGFloat mid = (inside+outside)/2;
                if (rseaDist(apex,rseaAt(s,mid)) >= radius) outside = mid;
                else inside = mid;
            }
            return (inside+outside)/2;
        }
        inside = outside;
    }
    return tip;
}
static CGFloat rseaStop(CGFloat depth, CGFloat half, CGFloat width) {
    CGFloat cover = .55*width;
    CGFloat buried = MIN(MAX(cover,.35*half),MAX(0,depth-cover*hypot(depth,half)/MAX(.001,half)));
    return MAX(MAX(depth,1.25*width)-buried,depth*.12);
}
static inline void rseaLineTo(CGMutablePathRef path, CGPoint p) {
    CGPathAddLineToPoint(path,NULL,p.x,p.y);
}
static void rseaHead(CGMutablePathRef path, CGPoint apex, CGPoint direction,
                     CGFloat depth, CGFloat half, BOOL filled) {
    CGPoint center = rseaAdd(apex,direction,-depth);
    CGPoint normal = CGPointMake(-direction.y,direction.x);
    CGPoint left = rseaAdd(center,normal,half);
    CGPathMoveToPoint(path,NULL,left.x,left.y);
    rseaLineTo(path,apex);
    rseaLineTo(path,rseaAdd(center,normal,-half));
    if (filled) CGPathCloseSubpath(path);
}

static void rseaDart(CGMutablePathRef path, RSEAxis s, CGFloat length, CGFloat chord, CGFloat width) {
    CGFloat neck = MIN(MAX(1.04*width,.5),length*.92/5);
    CGFloat depth = 4*neck, barb = 3*neck;
    CGFloat radius = MIN(rseaStop(depth,barb,width),chord*.9);
    CGFloat t = rseaAnchor(s,YES,radius,chord);
    CGPoint anchor = rseaAt(s,t), f = rseaUnit(anchor,s.b);
    CGPoint shoulder = rseaAdd(s.b,f,-(depth+neck)), normal = CGPointMake(-f.y,f.x);
    // A quadratic's maximum chord error falls as 1/n². Two passes bound
    // error to .03 px and taper by distance without allocating a vertex list.
    NSUInteger n = MAX(1,MIN(2048,ceil(t*sqrt(hypot(s.bend.x,s.bend.y)/.03))));
    CGFloat total = MAX(.001,rseaLength(s,t,n)), distance = 0;
    CGPathMoveToPoint(path,NULL,s.a.x,s.a.y);
    for (NSUInteger i=1; i<=n; ++i) {
        CGPoint a = rseaAt(s,t*(i-1)/n), b = rseaAt(s,t*i/n);
        distance += rseaDist(a,b);
        CGPoint tangent = i == n ? f : rseaUnit(a,b);
        rseaLineTo(path,rseaAdd(b,CGPointMake(-tangent.y,tangent.x),neck*distance/total));
    }
    rseaLineTo(path,rseaAdd(shoulder,normal,barb));
    rseaLineTo(path,s.b);
    rseaLineTo(path,rseaAdd(shoulder,normal,-barb));
    for (NSUInteger i=n; i>0; --i) {
        CGPoint a = rseaAt(s,t*(i-1)/n), b = rseaAt(s,t*i/n);
        CGPoint tangent = i == n ? f : rseaUnit(a,b);
        rseaLineTo(path,rseaAdd(b,CGPointMake(-tangent.y,tangent.x),-neck*distance/total));
        distance -= rseaDist(a,b);
    }
    CGPathCloseSubpath(path);
}

static RSEArrowPaths rseaPaths(RSEAxis s, RSEArrowKind kind, CGFloat width) {
    RSEArrowPaths paths = {0};
    CGFloat chord = rseaDist(s.a,s.b);
    if (!isfinite(chord) || chord < 1 || !isfinite(s.bend.x) || !isfinite(s.bend.y) ||
        !isfinite(width) || width <= 0) return paths;
    BOOL straight = CGPointEqualToPoint(s.bend,CGPointZero);
    CGFloat length = straight ? chord : rseaLength(s,1,64);
    CGFloat from = 0, to = 1;
    if (kind != RSEALine) {
        paths.heads = CGPathCreateMutable();
        paths.filled = kind != RSEASingle && kind != RSEADouble;
        if (kind == RSEADart) {
            rseaDart(paths.heads,s,length,chord,width);
            return paths;
        }
        if (kind == RSEAClassic) {
            CGFloat side = MIN(length,width*5);
            // If the quadratic control point coincides with the tip, the
            // endpoint derivative vanishes. The limiting tangent then follows
            // the chord, including vertical and leftward arrows.
            CGPoint tangent = rseaDerivative(s,1);
            CGPoint direction = hypot(tangent.x,tangent.y) < 1e-8
                ? rseaUnit(s.a,s.b) : rseaUnit(CGPointZero,tangent);
            rseaHead(paths.heads,s.b,direction,side*cos(.48),side*sin(.48),YES);
        } else {
            CGFloat side = 6+4.2*width, angle = 19*M_PI/180;
            CGFloat depth = paths.filled ? 3.2*width : side*cos(angle);
            CGFloat half = paths.filled ? 1.65*width : side*sin(angle);
            CGFloat shrink = MIN(1,.45*length/depth);
            depth *= shrink;
            half *= shrink;
            CGFloat radius = paths.filled ? rseaStop(depth,half,width) : MAX(1,.55*width);
            radius = MIN(radius,chord*.45);
            to = rseaAnchor(s,YES,radius,chord);
            rseaHead(paths.heads,s.b,rseaUnit(rseaAt(s,to),s.b),depth,half,paths.filled);
            if (kind == RSEADouble || kind == RSEAFilledDouble) {
                from = rseaAnchor(s,NO,radius,chord);
                rseaHead(paths.heads,s.a,rseaUnit(rseaAt(s,from),s.a),depth,half,paths.filled);
            }
        }
    }
    paths.shaft = CGPathCreateMutable();
    CGPoint a = rseaAt(s,from), b = rseaAt(s,to);
    CGPathMoveToPoint(paths.shaft,NULL,a.x,a.y);
    if (straight) rseaLineTo(paths.shaft,b);
    else {
        CGPoint c = rseaAdd(a,rseaDerivative(s,from),(to-from)/2);
        CGPathAddQuadCurveToPoint(paths.shaft,NULL,c.x,c.y,b.x,b.y);
    }
    return paths;
}
static void rseaRelease(RSEArrowPaths paths) {
    if (paths.shaft) CGPathRelease(paths.shaft);
    if (paths.heads) CGPathRelease(paths.heads);
}

static CGRect rseaBounds(RSEArrowPaths paths, CGFloat width) {
    CGRect box = CGRectNull;
    if (paths.shaft) box = CGRectInset(CGPathGetPathBoundingBox(paths.shaft),-width/2,-width/2);
    if (paths.heads) {
        CGRect head = CGPathGetPathBoundingBox(paths.heads);
        box = CGRectUnion(box,paths.filled ? head : CGRectInset(head,-width/2,-width/2));
    }
    return box;
}
static BOOL rseaOnStroke(CGPathRef path, CGPoint p, CGFloat width) {
    if (!path || width <= 0) return NO;
    CGPathRef outline = CGPathCreateCopyByStrokingPath(path,NULL,width,kCGLineCapRound,kCGLineJoinRound,1);
    BOOL inside = outline && CGPathContainsPoint(outline,NULL,p,false);
    if (outline) CGPathRelease(outline);
    return inside;
}
static BOOL rseaHit(RSEArrowPaths paths, CGPoint p, CGFloat width, CGFloat tolerance) {
    // Keep the gaps pickable. A dash pattern changes paint, not the axis.
    if (rseaOnStroke(paths.shaft,p,width+2*tolerance)) return YES;
    if (paths.filled && paths.heads && CGPathContainsPoint(paths.heads,NULL,p,false)) return YES;
    return rseaOnStroke(paths.heads,p,(paths.filled ? 0 : width)+2*tolerance);
}
typedef struct { float paint, period; } RSEStrokeDash;
extern RSEStrokeDash rustshot_stroke_dash(float width);

static void rseaDash(CGContextRef c, CGFloat width) {
    RSEStrokeDash pattern = rustshot_stroke_dash(width);
    if (pattern.period <= 0) return;
    CGFloat lengths[] = {pattern.paint,pattern.period-pattern.paint};
    CGContextSetLineDash(c,0,lengths,2);
}

static void rseaDraw(CGContextRef c, RSEArrowPaths paths, CGFloat width, BOOL dashed) {
    if (paths.shaft) {
        if (dashed) rseaDash(c,width);
        CGContextAddPath(c,paths.shaft);
        CGContextStrokePath(c);
        if (dashed) CGContextSetLineDash(c,0,NULL,0);
    }
    if (paths.heads) {
        CGContextAddPath(c,paths.heads);
        if (paths.filled) CGContextFillPath(c);
        else CGContextStrokePath(c);
    }
}
