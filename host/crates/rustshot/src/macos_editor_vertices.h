#pragma once

// Local coordinates match rseCreateFittedPath. Rust returns a one-based
// span index, or zero without touching the output for an invalid hit.
extern size_t rustshot_polyline_insert(const double (*)[2], size_t, bool, bool,
                                       double, double, double, double, double (*)[2]);

// A vertex is a transient choice within a single, committed object. Even
// undo restoring the identical object must not re-arm an old Delete button.
@interface RSEVertexChoice : NSObject
@property(nonatomic,weak) NSArray *marks, *picks;
@property(nonatomic,copy) NSArray *scope;
@property(nonatomic,strong) RSShape *shape;
@property(nonatomic) NSUInteger revision, index;
@property(nonatomic) NSRect crop;
@end
@implementation RSEVertexChoice
@end

@interface RSEVertexButton : RSEBarButton
@property(nonatomic,strong) RSEVertexChoice *choice;
@end
@implementation RSEVertexButton
@end

static BOOL rseSinglePolyline(RSECanvas *v) {
    return v.tool == RSEEdit && v.picks.count == 1 && v.picked.tool == RSEPolyline;
}

static BOOL rseVertexBound(RSECanvas *v) {
    RSEVertexChoice *choice = v.chosenVertex;
    return choice && rseSinglePolyline(v) && choice.marks == v.marks && choice.picks == v.picks &&
        choice.index <= v.picked.path.count && choice.revision == v.editRevision &&
        choice.shape == v.shape && NSEqualRects(choice.crop,v.selection) &&
        [(choice.scope ?: @[]) isEqual:(v.groupScope ?: @[])];
}

static BOOL rseVertexTarget(RSECanvas *v) {
    RSEMark *m = v.picked;
    if (!rseSinglePolyline(v) || !m.path.count || m.path.count >= RSEMaxVertices ||
        m.cut || !rseMarkOpacity(m) || !rseInGroup(m,v.groupScope) || rseGroupChild(m,v.groupScope) ||
        ![v.marks containsObject:m] || v.pinAccess.revoked || v.smartPass || v.eraseJob ||
        v.stitchJob || v.rendering || v.regionDragging || !(v.scale > 0) || !isfinite(v.scale)) return NO;
    CGAffineTransform t = rseTrace(m);
    return t.a > 0 && t.d > 0 && !t.b && !t.c && isfinite(t.a) && isfinite(t.d) &&
        isfinite(t.tx) && isfinite(t.ty) && CGPointEqualToPoint(m.end,rseLastVertex(m)) &&
        rseGroupSafe(v,v.picks);
}

static void rseChooseVertex(RSECanvas *v, NSUInteger index) {
    RSEVertexChoice *choice = [RSEVertexChoice new];
    choice.marks = v.marks;
    choice.picks = v.picks;
    choice.scope = v.groupScope;
    choice.shape = v.shape;
    choice.crop = v.selection;
    choice.revision = v.editRevision;
    choice.index = index;
    v.chosenVertex = choice;
}

// Match the existing vertex drag radius. Hidden handles cannot become
// selected by double-clicking the neighbouring segment.
static NSUInteger rseVertexHandle(RSECanvas *v, CGPoint p) {
    if (!rseVertexTarget(v) || ![v containsSelectedPoint:p] ||
        rseTouchesMask(rseDab(p,1),v.marks,nil)) return 0;
    NSUInteger handle = 0;
    CGFloat best = 7/v.scale;
    for (NSUInteger i=0; i<=v.picked.path.count; ++i) {
        CGPoint node = rseVertex(v.picked,i);
        CGFloat d = rseaDist(node,p);
        if (d <= best && [v showVertex:node radius:5/v.scale]) {
            handle = i+1;
            best = d;
        }
    }
    return handle;
}

static BOOL rseCanDeleteVertex(RSECanvas *v) {
    return rseVertexBound(v) && v.canEditObjects && v.picked.path.count >= 2 &&
        rseVertexTarget(v) && [v showVertex:rseVertex(v.picked,v.chosenVertex.index) radius:5/v.scale];
}

static void rseVertexBlocked(RSECanvas *v) {
    v.hint.stringValue = rseBarText(@"请让整条折线留在选区内，避开保护区域和重叠顶点",
        @"Keep the whole polyline in the selection, away from protected areas and overlapping points.");
}

static BOOL rseCommitVertex(RSECanvas *v, RSEMark *next) {
    // A cubic between two unchanged vertices may extend beyond the old
    // bounds after either insertion or removal. Check both complete paths.
    if (!rseVertexTarget(v) || !v.canEditObjects || !rseGroupSafe(v,@[next])) {
        rseVertexBlocked(v);
        return NO;
    }
    [v replacePicks:@[next]];
    return v.picked == next;
}

static void rseDeleteVertex(RSECanvas *v) {
    if (!rseCanDeleteVertex(v)) {
        if (rseVertexBound(v) && v.picked.path.count == 1)
            v.hint.stringValue = rseBarText(@"折线至少保留两个顶点",@"Keep at least two points on a polyline.");
        return;
    }
    RSEMark *m = v.picked;
    NSUInteger index = v.chosenVertex.index;
    RSEMark *copy = [m copy];
    copy.path = [m.path mutableCopy];
    if (!index) copy.start = CGPointApplyAffineTransform(copy.path.firstObject.pointValue,rseTrace(m));
    [copy.path removeObjectAtIndex:index ? index-1 : 0];
    copy.end = rseLastVertex(copy);
    if (copy.path.count < 2) copy.filled = NO;
    if ((index && index < m.path.count && rseaDist(rseVertex(m,index-1),rseVertex(m,index+1)) < 1) ||
        (copy.filled && (!index || index == m.path.count) && rseaDist(copy.start,copy.end) < 1)) {
        rseVertexBlocked(v);
        return;
    }
    rseCommitVertex(v,copy);
}

static BOOL rseInsertVertex(RSECanvas *v, CGPoint p) {
    if (!v.canEditObjects || !rseVertexTarget(v) || ![v containsSelectedPoint:p] ||
        rseTouchesMask(rseDab(p,1),v.marks,nil)) return NO;
    NSUInteger existing = rseVertexHandle(v,p);
    if (existing) {
        rseChooseVertex(v,existing-1);
        [v refresh];
        return YES;
    }
    RSEMark *m = v.picked;
    const NSUInteger count = m.path.count+1;
    if (count >= RSEMaxVertices) {
        if (!rseHit(m,p,6/v.scale)) return NO;
        [v refresh];
        v.hint.stringValue = rseBarText(@"折线最多 512 个顶点",@"A polyline can have up to 512 points.");
        return YES;
    }
    double points[RSEMaxVertices][2] = {{m.start.x,m.start.y}}, output[2];
    CGAffineTransform trace = rseTrace(m);
    for (NSUInteger i=1; i<count; ++i) {
        CGPoint vertex = CGPointApplyAffineTransform(m.path[i-1].pointValue,trace);
        points[i][0] = vertex.x;
        points[i][1] = vertex.y;
    }
    CGPoint local = rseLocalPoint(m,p);
    NSUInteger index = rustshot_polyline_insert(points,count,m.smooth,rseFigureFilled(m),
                                                local.x,local.y,6/v.scale,m.weight,&output);
    if (!index || index > count) return NO;
    CGPoint projected = CGPointMake(output[0],output[1]);
    CGPoint raw = CGPointApplyAffineTransform(projected,CGAffineTransformInvert(trace));
    CGPoint visible = CGPointApplyAffineTransform(projected,rsePlacement(m));
    if (!rsePinPoint(raw) || ![v showVertex:visible radius:5/v.scale] ||
        rseaDist(visible,rseVertex(m,index-1)) < 1 ||
        (index < count && rseaDist(visible,rseVertex(m,index)) < 1) ||
        (index == count && (!m.filled || rseaDist(visible,rseVertex(m,0)) < 1))) {
        rseVertexBlocked(v);
        return YES;
    }
    // The first point is stored separately. Inserting into the closing
    // segment appends to path and changes end, without moving the pivot.
    RSEMark *copy = [m copy];
    copy.path = [m.path mutableCopy];
    [copy.path insertObject:[NSValue valueWithPoint:raw] atIndex:index-1];
    copy.end = rseLastVertex(copy);
    if (rseCommitVertex(v,copy)) {
        rseChooseVertex(v,index);
        [v refresh];
    }
    return YES;
}
