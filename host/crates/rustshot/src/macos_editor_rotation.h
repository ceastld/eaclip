#pragma once

// Included after the canvas and grouping declarations. Rust computes the
// same control positions and signed angular motion as the Windows canvas.
extern bool rustshot_editor_rotation_handle(double,double,double,double,double,
    double,double,double,double,double,double *,double *,double *,double *);
extern double rustshot_editor_rotation_delta(double,double,double,double,double,double,bool);

// Use the same conservative coverage test as grouping, before AND after a
// turn. A clipped member, a covered label or a sampling effect locks the
// whole selection. An operation never moves just part of a closed group.
static BOOL rseCanTurn(RSECanvas *v) {
    return rseGroupSafe(v,v.picks) && rseGroupSelection(v,v.picks).count == v.picks.count;
}

static CGPoint rseInkCenter(CGRect box) {
    return CGPointMake(CGRectGetMidX(box),CGRectGetMidY(box));
}

typedef struct {
    CGRect bounds;
    CGPoint center;
    BOOL sameAxis, sameAngle;
} RSETurnGeometry;

static RSETurnGeometry rseTurnGeometry(NSArray<RSEMark *> *picks) {
    // The bounding box of an asymmetric group can change its center on
    // every step. Reuse a common axis while its members still share one.
    RSEMark *first = picks.firstObject;
    CGPoint shared = rseaAdd(first.rotationPivot,first.offset,1);
    BOOL sameAxis = YES, sameAngle = YES;
    CGRect bounds = CGRectNull;
    for (RSEMark *m in picks) {
        if (m.rotationCount != picks.count ||
            rseaDist(shared,rseaAdd(m.rotationPivot,m.offset,1)) > .00001) sameAxis = NO;
        if (m.rotation != first.rotation) sameAngle = NO;
        bounds = CGRectUnion(bounds,rseInkBounds(m));
    }
    // Resizing a label or moving an endpoint may have changed its center.
    if (picks.count == 1 && rseaDist(shared,rseInkCenter(bounds)) > .00001) sameAxis = NO;
    CGPoint center = sameAxis ? shared : rseInkCenter(bounds);
    return (RSETurnGeometry){bounds,center,sameAxis,sameAngle};
}

static NSArray<RSEMark *> *rseTurnedBy(NSArray<RSEMark *> *picks, NSInteger delta, BOOL reset) {
    if (!picks.count) return nil;
    delta = reset ? 0 : delta % 360;
    if (!delta && !reset) return nil;
    RSETurnGeometry g = rseTurnGeometry(picks);
    if (CGRectIsEmpty(g.bounds) || (reset && g.sameAngle && !picks.firstObject.rotation)) return nil;
    BOOL sameAxis = g.sameAxis, sameAngle = g.sameAngle;
    CGPoint center = g.center;
    NSMutableArray *result = [NSMutableArray arrayWithCapacity:picks.count];
    for (RSEMark *m in picks) {
        RSEMark *copy = [m copy];
        // Reset a rigid group around its shared axis. For independently
        // angled members, straighten each one in place, as on Windows.
        BOOL individual = reset && !(sameAxis && sameAngle);
        CGPoint pivot = individual ? rseInkCenter(rseInkBounds(m)) : center;
        if (!sameAxis || individual) {
            // Decompose the existing placement about the new pivot. The
            // pivot stays fixed even after regrouping or editing one member.
            CGPoint local = rseLocalPoint(m,pivot);
            copy.rotationPivot = local;
            if (m.rotation) copy.offset = rseaAdd(pivot,local,-1);
        }
        NSInteger next = reset ? 0 : (m.rotation + delta) % 360;
        copy.rotation = next > 180 ? next-360 : next <= -180 ? next+360 : next;
        // A member of a mixed-angle group can pass through 0° while the
        // others keep turning. It must retain their axis for the next step.
        copy.rotationCount = (copy.rotation || (delta && !sameAngle)) ? picks.count : 0;
        if (!copy.rotationCount) copy.rotationPivot = CGPointZero;
        [result addObject:copy];
    }
    return result;
}

static NSInteger rseTurnStep(RSEObjectAction action) {
    switch (action) {
    case RSEObjectLeft15: return -15;
    case RSEObjectRight15: return 15;
    case RSEObjectLeft90: return -90;
    case RSEObjectRight90: return 90;
    case RSEObjectHalfTurn: return 180;
    default: return 0;
    }
}

#ifdef RUSTSHOT_SMOKE
static NSArray<RSEMark *> *rseTurned(NSArray<RSEMark *> *picks, RSEObjectAction action) {
    return rseTurnedBy(picks,rseTurnStep(action),action == RSEObjectResetAngle);
}
#endif

typedef struct { CGPoint anchor, knob, pivot; } RSETurnControl;

static BOOL rseTurnControl(RSECanvas *v, NSArray<RSEMark *> *items, RSETurnControl *out) {
    if (v.tool != RSEEdit || !items.count || v.cornerGrab || v.selecting || v.draft ||
        v.shapeDraft || v.working || v.saving || v.scrolling || v.window.attachedSheet ||
        (v.editingDrag && !v.rotating) || !rseCanTurn(v)) return NO;
    CGFloat z = v.scale;
    CGRect image = v.frameForImage;
    CGRect viewport = CGRectIntersection(v.screenSelection,v.viewport);
    if (!isfinite(z) || z <= 0 || CGRectIsEmpty(viewport)) return NO;
    RSETurnGeometry geometry = rseTurnGeometry(items);
    CGRect b = geometry.bounds;
    NSInteger degrees = items.count == 1 ? items.firstObject.rotation : 0;
    if (items.count == 1) {
        RSEGripLayout s = rseGripLayout(items);
        if (!degrees && !CGRectIsEmpty(s.box)) b = s.box;
        if (degrees) {
            CGRect local = s.oriented ? s.local : rseLocalInkBounds(items.firstObject);
            CGPoint center = CGPointApplyAffineTransform(rseInkCenter(local),rsePlacement(items.firstObject));
            b = CGRectMake(center.x-local.size.width/2,center.y-local.size.height/2,
                           local.size.width,local.size.height);
        }
    }
    double ax,ay,x,y;
    if (!rustshot_editor_rotation_handle(b.origin.x*z,b.origin.y*z,b.size.width*z,b.size.height*z,
        degrees,viewport.origin.x-image.origin.x,viewport.origin.y-image.origin.y,
        viewport.size.width,viewport.size.height,24,&ax,&ay,&x,&y)) return NO;
    CGPoint a = CGPointMake(ax/z,ay/z), k = CGPointMake(x/z,y/z);
    CGRect hit = CGRectUnion(rseDab(a,1/z),rseDab(k,10/z));
    if (!rseSampleInside(hit,v.selection,v.shape) || rseTouchesMask(hit,v.marks,nil)) return NO;
    *out = (RSETurnControl){a,k,geometry.center};
    return YES;
}

static void rseDrawTurnControl(CGContextRef c, RSECanvas *v, NSArray<RSEMark *> *shown) {
    RSETurnControl control;
    if (!rseTurnControl(v,shown,&control)) return;
    CGFloat unit = 1/v.scale;
    CGContextSaveGState(c);
    CGContextSetLineDash(c,0,NULL,0);
    CGContextSetLineWidth(c,unit);
    CGContextSetRGBStrokeColor(c,108./255,159./255,252./255,1);
    CGContextMoveToPoint(c,control.anchor.x,control.anchor.y);
    CGContextAddLineToPoint(c,control.knob.x,control.knob.y);
    CGContextStrokePath(c);
    CGContextSetRGBFillColor(c,1,1,1,1);
    CGContextAddEllipseInRect(c,rseDab(control.knob,9*unit));
    CGContextDrawPath(c,kCGPathFillStroke);
    CGContextRestoreGState(c);
}

// Each preview is computed from the original objects. Changing the
// document, its projection, selection or scope retires the whole gesture.
@interface RSETurnDrag : NSObject
@property(strong) NSArray<RSEMark *> *picks;
@property(strong) NSArray<NSNumber *> *scope;
@property(weak) NSArray<RSEMark *> *marks;
@property(strong) RSShape *shape;
@property(strong) id source;
@property NSRect crop, frame;
@property NSUInteger revision;
@property CGPoint pivot;
@property BOOL rejected;
@end
@implementation RSETurnDrag
@end

static BOOL rseCurrentTurn(RSECanvas *v) {
    RSETurnDrag *t = v.turnDrag;
    return t && t.revision == v.editRevision && t.source == v.source &&
        t.marks == v.marks && t.picks == v.picks && t.scope == v.groupScope &&
        t.shape == v.shape && NSEqualRects(t.crop,v.selection) &&
        NSEqualRects(t.frame,v.frameForImage) && v.tool == RSEEdit && !v.shapeDraft &&
        !v.working && !v.saving && !v.scrolling && !v.window.attachedSheet && rseCanTurn(v);
}

static NSString *rseRotationBlocked(void) {
    return rseBarText(@"旋转会超出选区或触及保护区域，请先移动或缩小标注",
        @"Rotation would cross a boundary or protected area. Move or shrink the selection first.");
}
