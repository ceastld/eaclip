#pragma once
// Private to macos_editor.m. Handles and all transforms use unscaled image
// pixels. A gesture always starts from the same immutable selection snapshot.
typedef NS_ENUM(NSInteger, RSEGrip) {
    RSEGripNone, RSEGripNW, RSEGripN, RSEGripNE, RSEGripW, RSEGripE,
    RSEGripSW, RSEGripS, RSEGripSE, RSEGripStart, RSEGripEnd
};

typedef struct {
    CGRect box;
    CGRect local;
    CGAffineTransform placement;
    CGPoint start, end;
    BOOL endpoints, uniform, oriented;
} RSEGripLayout;

static BOOL rseSizeLabel(RSEMark *m) { return m.tool == RSEText || m.tool == RSENumber; }

static BOOL rseResizeAllowed(NSArray<RSEMark *> *picks, NSArray<RSEMark *> *marks,
                             CGRect crop, RSShape *shape) {
    // Never expand a partly concealed label (or a previously disabled lens)
    // to reveal its hidden content. Also recheck the destination on release.
    if (!rseCanTransfer(picks,marks)) return NO;
    for (RSEMark *m in picks) {
        if (shape && !rseSampleInside(CGRectIntegral(rseInkBounds(m)),crop,shape)) return NO;
        if (m.tool == RSELens && !rseLensSafe(m,crop,shape,marks,nil)) return NO;
    }
    return YES;
}

// Straight marks have no sample array, including pins made by the old
// Shift gesture. A freehand trace must never lose samples on a resize.
static BOOL rseStraightHighlight(RSEMark *m) {
    return m.tool == RSEHighlight && !m.path && !m.cut && rseaDist(m.start,m.end) >= 1;
}

static RSEGripLayout rseGripLayout(NSArray<RSEMark *> *picks) {
    RSEGripLayout s = {.box = CGRectNull};
    if (!picks.count) return s;
    RSEMark *m = picks.firstObject;
    if (picks.count == 1) {
        if (rseProtected(m) || m.tool == RSEPolyline) return s; // existing vertex controls
        if (rseArrowTool(m.tool) || rseStraightHighlight(m)) {
            s.endpoints = YES;
            s.start = CGPointApplyAffineTransform(m.start,rsePlacement(m));
            s.end = CGPointApplyAffineTransform(m.end,rsePlacement(m));
            return s;
        }
        if (m.rotation || rseSizeLabel(m)) {
            s.local = rseFigure(m.tool) ? rseBounds(m) : rseLocalInkBounds(m);
            if (m.tool == RSEPen || m.tool == RSEHighlight) {
                // As for an upright stroke, scale the trace, keeping its
                // width fixed. A line with no area needs uniform scaling.
                CGRect trace = CGRectInset(s.local,rseInkWidth(m)/2,rseInkWidth(m)/2);
                if (trace.size.width >= 1 && trace.size.height >= 1) s.local = trace;
                else s.uniform = YES;
            }
            if (s.local.size.width >= 1 && s.local.size.height >= 1) {
                s.oriented = YES;
                s.uniform |= rseSizeLabel(m);
                s.placement = rsePlacement(m);
                s.box = rseInkBounds(m);
                return s;
            }
        }
        if (!rseSizeLabel(m) && !m.rotation) {
            if (m.tool == RSEPen || m.tool == RSEHighlight) {
                s.box = CGRectInset(rseInkBounds(m),rseInkWidth(m)/2,rseInkWidth(m)/2);
            } else s.box = CGRectOffset(rseBounds(m),m.offset.x,m.offset.y);
            if (s.box.size.width >= 1 && s.box.size.height >= 1) return s;
            // A horizontal/vertical freehand trace still has a visible width.
            s.box = CGRectNull;
        }
    }
    s.uniform = YES;
    for (RSEMark *mark in picks) {
        if (rseProtected(mark)) return (RSEGripLayout){.box = CGRectNull};
        s.box = CGRectUnion(s.box,rseInkBounds(mark));
    }
    return s;
}

static BOOL rseGripCorner(RSEGrip g) {
    return g == RSEGripNW || g == RSEGripNE || g == RSEGripSW || g == RSEGripSE;
}
static CGPoint rseLocalGrip(CGRect box, RSEGrip g) {
    static const CGFloat x[] = {0, 0,.5,1, 0,1, 0,.5,1};
    static const CGFloat y[] = {0, 0, 0,0,.5,.5,1, 1,1};
    return CGPointMake(box.origin.x+box.size.width*x[g],box.origin.y+box.size.height*y[g]);
}
static CGPoint rseGripPoint(RSEGripLayout s, RSEGrip g) {
    if (g == RSEGripStart || g == RSEGripEnd) return g == RSEGripStart ? s.start : s.end;
    if (s.oriented) return CGPointApplyAffineTransform(rseLocalGrip(s.local,g),s.placement);
    return rseLocalGrip(s.box,g);
}
static BOOL rseGripAvailable(RSEGripLayout s, RSEGrip g, CGFloat unit) {
    if (s.endpoints) return g == RSEGripStart || g == RSEGripEnd;
    if (CGRectIsEmpty(s.box) || g < RSEGripNW || g > RSEGripSE) return NO;
    if (rseGripCorner(g)) return YES;
    CGRect box = s.oriented ? s.local : s.box;
    return (!s.uniform || s.oriented) &&
        ((g == RSEGripN || g == RSEGripS) ? box.size.width : box.size.height) >= 24*unit;
}

static RSEMark *rseChangeEndpoint(RSEMark *m, BOOL start, CGPoint p) {
    CGPoint q = rseLocalPoint(m,p);
    if (CGPointEqualToPoint(q,start ? m.start : m.end)) return nil;
    RSEMark *copy = [m copy];
    if (start) copy.start = q; else copy.end = q;
    if (rseaDist(copy.start,copy.end) < 1) return nil;
    // Preserve longitudinal and perpendicular bend fractions when rotating
    // or lengthening the chord (annotation.rs::move_arrow_handle).
    CGFloat dx = m.end.x-m.start.x, dy = m.end.y-m.start.y;
    CGFloat nx = copy.end.x-copy.start.x, ny = copy.end.y-copy.start.y;
    CGFloat length2 = dx*dx+dy*dy;
    if (length2 < 1) return nil;
    CGFloat a = (dx*nx+dy*ny)/length2, b = (dx*ny-dy*nx)/length2;
    copy.bend = CGPointMake(m.bend.x*a-m.bend.y*b,m.bend.x*b+m.bend.y*a);
    rseScaleCuts(m,copy,CGAffineTransformMake(a,b,-b,a,0,0));
    return copy;
}

static RSEMark *rseDragEndpoint(RSEMark *m, RSEGripLayout s, RSEGrip g,
                                CGPoint p, CGRect crop, BOOL shift) {
    BOOL start = g == RSEGripStart;
    CGPoint pivot = start ? s.end : s.start;
    if (shift) {
        RSEFrame bounds = {crop.origin.x,crop.origin.y,crop.size.width,crop.size.height};
        p = rustshot_editor_snap(bounds,pivot,p,RSESnapDirection);
    } else {
        p.x = MIN(CGRectGetMaxX(crop),MAX(CGRectGetMinX(crop),p.x));
        p.y = MIN(CGRectGetMaxY(crop),MAX(CGRectGetMinY(crop),p.y));
    }
    RSEMark *next = rseChangeEndpoint(m,start,p);
    if (!next) return nil;
    CGRect allowed = CGRectInset(CGRectUnion(crop,rseInkBounds(m)),-.001,-.001);
    if (CGRectContainsRect(allowed,rseInkBounds(next))) return next;
    // Limit the actual curve and open/filled head, retaining the requested
    // angle and fixed endpoint. Endpoints alone don't bound a bent arrow.
    CGFloat low = 1/rseaDist(pivot,p), high = 1;
    RSEMark *best = nil;
    for (int i=0; i<16; i++) {
        CGFloat t = (low+high)/2;
        CGPoint end = CGPointMake(pivot.x+(p.x-pivot.x)*t,pivot.y+(p.y-pivot.y)*t);
        RSEMark *test = rseChangeEndpoint(m,start,end);
        if (test && CGRectContainsRect(allowed,rseInkBounds(test))) { best = test; low = t; }
        else high = t;
    }
    return best;
}

static CGFloat rseLimitAxis(CGFloat anchor, CGFloat a, CGFloat b, CGFloat low, CGFloat high) {
    CGFloat scale = 64;
    if (anchor > a) scale = MIN(scale,(anchor-low)/(anchor-a));
    if (anchor < b) scale = MIN(scale,(high-anchor)/(b-anchor));
    return MAX(1,scale);
}

static RSEMark *rseScaledMark(RSEMark *m, CGPoint pivot, CGFloat sx, CGFloat sy, BOOL uniform, BOOL group) {
    CGAffineTransform world = CGAffineTransformMake(sx,0,0,sy,pivot.x*(1-sx),pivot.y*(1-sy));
    CGAffineTransform local = CGAffineTransformTranslate(world,m.offset.x,m.offset.y);
    RSEMark *copy = [m copy];
    copy.start = CGPointApplyAffineTransform(m.start,local);
    copy.end = CGPointApplyAffineTransform(m.end,local);
    copy.offset = CGPointZero;
    if (m.rotationCount) copy.rotationPivot = CGPointApplyAffineTransform(m.rotationPivot,local);
    // A uniform transform scales style lengths. Stretching one edge just
    // changes the effective half-side cap in the shared drawing path.
    if (m.tool == RSESpotlight && (uniform || fabs(sx-sy)<1e-7)) {
        CGFloat radius = m.spotRadius*sx;
        if (!isfinite(radius) || radius > 65535.) return m;
        copy.spotRadius = radius;
    }
    if (rseCornerTool(m.tool)) {
        RSEBoxCorners c = m.corners;
        if (uniform || fabs(sx-sy)<1e-7)
            for (int i=0;i<4;i++) c.values[i] *= sx;
        if (!rseValidShapeCorners(m.tool,c)) return m;
        copy.corners = c;
    }
    if (m.path.count) {
        copy.traceTransform = CGAffineTransformConcat(rseTrace(m),local);
        if (m.tool == RSEPolyline) copy.end = rseLastVertex(copy);
    }
    if (rseArrowTool(m.tool)) copy.bend = CGPointMake(m.bend.x*sx,m.bend.y*sy);
    if (rseSizeLabel(m)) {
        copy.fontSize = MIN(RSEFontMax,MAX(RSEFontMin,round(rseFontSize(m)*sx)));
        if (!group && copy.fontSize == rseFontSize(m)) return m;
        if (m.tool == RSEText && m.wrapWidth > 0) copy.wrapWidth = m.wrapWidth * copy.fontSize / rseFontSize(m);
        if (m.tool == RSEText && (m.decoration.outline || m.decoration.background)) {
            RSETextDecoration d = rseDecoration(m);
            CGFloat scale = copy.fontSize/rseFontSize(m);
            if (d.outline) d.width = MIN(RSEOutlineMax,MAX(1,lround(d.width*scale)));
            if (d.background) d.radius = MIN(RSEBackgroundRadiusMax,lround(d.radius*scale));
            copy.decoration = d;
        }
        // Re-measure real glyphs; line height and fallback fonts aren't
        // linear. Pin the opposite corner, or the label's center in a group.
        CGRect old = rseInkBounds(m), measured = rseInkBounds(copy);
        CGRect dest = CGRectApplyAffineTransform(old,world);
        CGFloat fx = group || fabs(pivot.x-CGRectGetMidX(old)) < .001 ? .5 : (pivot.x > CGRectGetMidX(old) ? 1 : 0);
        CGFloat fy = group || fabs(pivot.y-CGRectGetMidY(old)) < .001 ? .5 : (pivot.y > CGRectGetMidY(old) ? 1 : 0);
        CGSize correction = CGSizeMake((dest.origin.x-measured.origin.x) + fx*(dest.size.width-measured.size.width),
                                       (dest.origin.y-measured.origin.y) + fy*(dest.size.height-measured.size.height));
        // Glyph rounding moves only this label. Convert the correction as
        // a vector (no translation) to keep a shared rotation axis fixed.
        if (group && m.rotation)
            correction = CGSizeApplyAffineTransform(correction,CGAffineTransformInvert(rsePlacement(copy)));
        else if (m.rotation)
            copy.rotationPivot = CGPointMake(copy.rotationPivot.x+correction.width,copy.rotationPivot.y+correction.height);
        copy.start = CGPointMake(copy.start.x+correction.width,copy.start.y+correction.height);
        copy.end = copy.start;
    } else if (uniform && m.tool != RSESpotlight && m.tool != RSEHighlightBox) {
        copy.weight = MIN(64,MAX(.5,m.weight*sx));
    }
    rseScaleCuts(m,copy,local);
    return copy;
}

// An angled single selection is resized in its own axes. The model's
// offsets, clipping checks and pointer samples remain in image coordinates.
extern bool rustshot_editor_resize_bounds(double,double,double,double,uint32_t,double,double,
                                          double *,double *,double *,double *);

static RSEMark *rseResizeOriented(RSEMark *m, RSEGripLayout s, RSEGrip g,
                                  CGPoint delta, CGRect crop, BOOL shift) {
    RSEMark *base = [m copy];
    base.offset = base.rotationPivot = CGPointZero;
    base.rotationCount = 0;
    base.rotation = 0;
    CGRect b = s.local;
    CGPoint handle = rseLocalGrip(b,g);
    CGPoint fixed = rseLocalGrip(b,(RSEGrip)(RSEGripNW+RSEGripSE-g));
    CGSize motion = CGSizeApplyAffineTransform(CGSizeMake(delta.x,delta.y),
        CGAffineTransformInvert(s.placement));
    CGFloat dx = handle.x-fixed.x, dy = handle.y-fixed.y;
    CGFloat sx, sy;
    CGPoint pivot = fixed;
    CGSize move = CGSizeZero;
    BOOL proportional = shift || s.uniform;
    if (proportional) {
        CGFloat ratio = 1+(motion.width*dx+motion.height*dy)/(dx*dx+dy*dy);
        CGFloat lower = MIN(1,MAX(.02,2/MIN(b.size.width,b.size.height)));
        sx = sy = MIN(64,MAX(lower,ratio));
    } else {
        double x,y,w,h;
        if (!rustshot_editor_resize_bounds(b.origin.x,b.origin.y,b.size.width,b.size.height,
            (uint32_t)(g-RSEGripNW),handle.x+motion.width,handle.y+motion.height,&x,&y,&w,&h)) return nil;
        sx = w/b.size.width;
        sy = h/b.size.height;
        pivot = b.origin;
        move = CGSizeApplyAffineTransform(CGSizeMake(x-pivot.x,y-pivot.y),s.placement);
    }
    if (fabs(sx-1)<1e-5 && fabs(sy-1)<1e-5 && hypot(move.width,move.height)<.001) return nil;
    CGRect allowed = CGRectInset(CGRectUnion(crop,s.box),-.001,-.001);
    // Re-measure the actual transformed ink at the edge of the crop.
    CGFloat low = 0, high = 1;
    RSEMark *best = nil;
    for (int pass=0; pass<12; ++pass) {
        CGFloat t = pass ? (low+high)/2 : 1;
        RSEMark *next = rseScaledMark(base,pivot,1+(sx-1)*t,1+(sy-1)*t,s.uniform,NO);
        if (!next || next == base) return best;
        next.rotation = m.rotation;
        next.rotationPivot = m.rotationPivot;
        next.rotationCount = m.rotationCount;
        next.offset = CGPointMake(m.offset.x+move.width*t,m.offset.y+move.height*t);
        if (CGRectContainsRect(allowed,rseInkBounds(next))) {
            if (!pass) return next;
            best = next;
            low = t;
        } else high = t;
    }
    return best;
}

static NSArray<RSEMark *> *rseResize(NSArray<RSEMark *> *picks, RSEGrip g, CGPoint delta,
                                     CGRect crop, BOOL shift) {
    if (!picks.count || !isfinite(delta.x) || !isfinite(delta.y) || CGPointEqualToPoint(delta,CGPointZero))
        return nil;
    RSEGripLayout s = rseGripLayout(picks);
    if (!rseGripAvailable(s,g,0)) return nil;
    RSEMark *m = picks.firstObject;
    if (s.oriented) {
        RSEMark *next = rseResizeOriented(m,s,g,delta,crop,shift);
        return next ? @[next] : nil;
    }
    CGPoint handle = rseGripPoint(s,g), p = rseaAdd(handle,delta,1);
    if (s.endpoints) {
        RSEMark *next = rseDragEndpoint(m,s,g,p,crop,shift);
        return next ? @[next] : nil;
    }
    CGPoint anchor = rseGripPoint(s,(RSEGrip)(RSEGripNW+RSEGripSE-g));
    CGFloat dx = handle.x-anchor.x, dy = handle.y-anchor.y;
    CGFloat pad = s.uniform || m.tool == RSEHighlightBox ? 0 : rseInkWidth(m)/2;
    CGRect inner = CGRectInset(crop,pad,pad);
    CGRect limit = CGRectIsEmpty(inner) ? s.box : CGRectUnion(inner,s.box);
    CGFloat maxX = rseLimitAxis(anchor.x,CGRectGetMinX(s.box),CGRectGetMaxX(s.box),
                              CGRectGetMinX(limit),CGRectGetMaxX(limit));
    CGFloat maxY = rseLimitAxis(anchor.y,CGRectGetMinY(s.box),CGRectGetMaxY(s.box),
                              CGRectGetMinY(limit),CGRectGetMaxY(limit));
    CGFloat minimum = (m.tool == RSESpotlight || m.tool == RSELens) ? 8 : 2;
    CGFloat minX = MIN(1,minimum/s.box.size.width), minY = MIN(1,minimum/s.box.size.height);
    CGFloat sx = dx ? MIN(maxX,MAX(minX,(p.x-anchor.x)/dx)) : 1;
    CGFloat sy = dy ? MIN(maxY,MAX(minY,(p.y-anchor.y)/dy)) : 1;
    if (s.uniform || shift) {
        CGFloat lower = MAX(.02,MAX(minX,minY)), upper = MIN(maxX,maxY);
        for (RSEMark *mark in picks) {
            if (rseSizeLabel(mark)) {
                lower = MAX(lower,RSEFontMin/rseFontSize(mark));
                upper = MIN(upper,RSEFontMax/rseFontSize(mark));
            } else if (rseArrowTool(mark.tool)) {
                lower = MAX(lower,1/MAX(1,rseaDist(mark.start,mark.end)));
            } else if (mark.tool == RSESpotlight || mark.tool == RSELens) {
                CGRect box = rseBounds(mark);
                lower = MAX(lower,8/MAX(8,MIN(box.size.width,box.size.height)));
            }
        }
        // Project onto the original diagonal, as in selection_transform.rs.
        CGFloat ratio = ((p.x-anchor.x)*dx+(p.y-anchor.y)*dy)/(dx*dx+dy*dy);
        sx = sy = MIN(upper,MAX(lower,ratio));
    }
    if (fabs(sx-1)<1e-7 && fabs(sy-1)<1e-7) return nil;
    BOOL group = picks.count > 1;
    NSMutableArray<RSEMark *> *result = [NSMutableArray arrayWithCapacity:picks.count];
    // Nonlinear metrics (text, open heads) may need a slightly smaller scale
    // at the crop edge. Recompute from the original on every attempt.
    CGFloat low = 1, high = sx;
    NSArray *best = nil;
    for (NSUInteger pass=0; pass<10; ++pass) {
        [result removeAllObjects];
        BOOL fits = YES;
        for (RSEMark *mark in picks) {
            RSEMark *copy = rseScaledMark(mark,anchor,sx,sy,s.uniform,group);
            if (copy == mark) return best;
            if (s.uniform) {
                CGRect allowed = CGRectUnion(crop,s.box);
                if (!CGRectContainsRect(CGRectInset(allowed,-.001,-.001),rseInkBounds(copy))) {
                    fits = NO;
                    break;
                }
            }
            [result addObject:copy];
        }
        if (fits) {
            if (!pass) return result;
            best = [result copy];
            low = sx;
        } else high = sx;
        if (!s.uniform || high <= low+.0001) break;
        sx = sy = (low+high)/2;
    }
    return best;
}
