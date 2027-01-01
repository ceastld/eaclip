#pragma once

// Share both the fitter and the cubic ABI with the Rust drawing code. Control
// points are in source pixels, independent of the display scale or zoom.
extern size_t rustshot_editor_smooth_relative(const double (*)[2], size_t, uint32_t, RSECornerSegment *, size_t);

static BOOL rseSmoothTool(RSETool tool) {
    return tool == RSEPen || tool == RSEPolyline;
}

static CGPathRef rseCreateFittedPath(RSEMark *m) {
    if (!m.smooth || !rseSmoothTool(m.tool) || !m.path.count || m.path.count > 8192) return NULL;
    BOOL pen = m.tool == RSEPen;
    BOOL tail = !CGPointEqualToPoint(m.end,rseLastVertex(m));
    size_t count = m.path.count + 1 + tail;
    if (count < 3) return NULL;
    CGAffineTransform trace = rseTrace(m);
    // Freehand samples stay in their original coordinates across resizes.
    // Editable polyline vertices instead interpolate in the new local frame.
    CGAffineTransform ends = pen ? CGAffineTransformInvert(trace) : CGAffineTransformIdentity;
    CGPoint first = CGPointApplyAffineTransform(m.start,ends);
    double (*points)[2] = calloc(count,sizeof(*points));
    RSECornerSegment *spans = calloc(count,sizeof(*spans));
    if (!points || !spans) { free(points); free(spans); return NULL; }
    points[0][0] = first.x;
    points[0][1] = first.y;
    size_t i = 1;
    for (NSValue *v in m.path) {
        CGPoint p = pen ? v.pointValue : CGPointApplyAffineTransform(v.pointValue,trace);
        points[i][0] = p.x;
        points[i++][1] = p.y;
    }
    if (tail) {
        CGPoint p = CGPointApplyAffineTransform(m.end,ends);
        points[i][0] = p.x;
        points[i][1] = p.y;
    }
    BOOL closed = !pen && rseFigureFilled(m);
    size_t n = rustshot_editor_smooth_relative(points,count,pen ? 1 : closed ? 3 : 2,spans,count);
    CGMutablePathRef path = NULL;
    if (n && n <= count) {
        path = CGPathCreateMutable();
        CGAffineTransform origin = CGAffineTransformMakeTranslation(first.x,first.y);
        CGPathMoveToPoint(path,&origin,0,0);
        for (size_t j=0;j<n;j++) {
            RSECornerSegment s = spans[j];
            if (s.cubic) CGPathAddCurveToPoint(path,&origin,s.control[0],s.control[1],s.control[2],s.control[3],
                                                s.end[0],s.end[1]);
            else CGPathAddLineToPoint(path,&origin,s.end[0],s.end[1]);
        }
        if (closed) CGPathCloseSubpath(path);
    }
    free(points);
    free(spans);
    return path;
}

// Prepare only on the main thread, once per painted draft or committed
// stroke. An export or undo snapshot can share this immutable path safely.
static void rsePreparePen(RSEMark *m) {
    if (m.tool == RSEPen && m.smooth && !m.penFit && m.path.count)
        m.penFit = CFBridgingRelease(rseCreateFittedPath(m));
}

static CGPathRef rseCreateSmoothPath(RSEMark *m) {
    if (!m.smooth) return NULL;
    if (m.tool == RSEPolyline) return rseCreateFittedPath(m);
    if (m.tool != RSEPen || !m.penFit) return NULL;
    CGAffineTransform trace = rseTrace(m);
    CGPathRef path = (__bridge CGPathRef)m.penFit;
    return CGAffineTransformIsIdentity(trace) ? CGPathRetain(path) :
        CGPathCreateCopyByTransformingPath(path,&trace);
}
