#pragma once

// Use the real responder, transforms, layer projection and command history.
// The input is a generated 640 x 480 bitmap, never a screen capture.
static CGPoint rseTurnProbePoint(RSETurnControl c, CGFloat degrees) {
    CGPoint vector = rseaAdd(c.knob,c.pivot,-1);
    CGPoint rotated = CGPointApplyAffineTransform(vector,CGAffineTransformMakeRotation(degrees*M_PI/180));
    return rseaAdd(c.pivot,rotated,1);
}

static int rseSmokeTurnControl(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    v.overlay = YES;
    v.source = source;
    [v configure];
    CGRect crop = NSMakeRect(48,32,544,416);
    v.selection = crop;
    [v invoke:RSEEdit];
    RSEMark *box = rseEffectFixture(RSEBox,CGPointMake(240,192),CGPointMake(400,288));
    box.weight = 4;
    v.marks = v.picks = @[box];
    [v refresh];
    RSETurnControl c;
    if (!rseTurnControl(v,v.picks,&c) || fabs(v.scale-1)>.001 ||
        rseaDist(c.anchor,CGPointMake(320,192)) > .01 ||
        rseaDist(c.knob,CGPointMake(320,168)) > .01) return 3800;
    NSUInteger depth = v.history.count;
    void (^press)(CGPoint) = ^(CGPoint p) { [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,p.x,p.y)]; };
    void (^drag)(CGPoint) = ^(CGPoint p) { [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,p.x,p.y)]; };
    void (^release)(CGPoint) = ^(CGPoint p) { [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,p.x,p.y)]; };
    press(c.knob);
    if (!v.rotating || !v.editingDrag || v.resizeGrip || v.marquee) return 3801;
    release(c.knob);
    if (v.history.count != depth || v.picked != box || v.rotating || v.editingDrag) return 3802;
    CGPoint end = rseTurnProbePoint(c,23);
    press(c.knob);
    drag(end);
    if (v.preview.firstObject.rotation != 23 || v.marks[0] != box || v.history.count != depth) return 3803;
    [v flagsChanged:rseSmokeDigit(@"",NSEventModifierFlagShift,NO)];
    if (v.preview.firstObject.rotation != 30) return 3804;
    [v flagsChanged:rseSmokeDigit(@"",0,NO)];
    if (v.preview.firstObject.rotation != 23) return 3805;
    release(end);
    RSEMark *turned = v.picked;
    if (turned.rotation != 23 || v.rotating || v.preview || v.history.count != depth+1 ||
        !rseTurnControl(v,v.picks,&c) || rseaDist(c.knob,end) > .01) return 3806;
    RSEPinDocument *doc = rseBuildPinDocument((__bridge CGImageRef)source,crop,v.marks,RSEPinDocumentLimit);
    RSEMark *layer = doc.marks.firstObject;
    if (!layer || layer.rotation != 23 || rseaDist(rseInkCenter(rseInkBounds(layer)),
        rseaAdd(c.pivot,crop.origin,-1)) > .001) return 3807;
    CGAffineTransform placement = rsePlacement(turned);
    CGPoint corner = CGPointApplyAffineTransform(turned.start,placement);
    if (rsePick(v.marks,corner,1) != turned ||
        rseaDist(CGPointApplyAffineTransform(layer.start,rsePlacement(layer)),
                 rseaAdd(corner,crop.origin,-1)) > .001) return 3808;
    RSEGripLayout tilted = rseGripLayout(v.picks);
    CGPoint east = rseGripPoint(tilted,RSEGripE), west = rseGripPoint(tilted,RSEGripW);
    if (!tilted.oriented || [v resizeAt:east] != RSEGripE ||
        rseaDist(rseGripPoint(tilted,RSEGripN),c.anchor) > .01 ||
        rseaDist(rseGripPoint(tilted,RSEGripNW),corner) > .01) return 3823;
    // Stretch the local X axis through the live mouse responder. The far edge
    // must not move when the object is at 23 degrees.
    CGPoint farther = rseaAdd(east,rseaAdd(east,west,-1),.2);
    press(east);
    if (v.resizeGrip != RSEGripE || v.rotating) return 3824;
    drag(farther);
    release(farther);
    RSEGripLayout wide = rseGripLayout(v.picks);
    if (v.history.count != depth+2 || v.picked.rotation != 23 ||
        rseaDist(rseGripPoint(wide,RSEGripW),west) > .01 ||
        rseaDist(rseGripPoint(wide,RSEGripE),farther) > .01 ||
        fabs(wide.local.size.height-tilted.local.size.height) > .01) return 3825;
    [v invoke:RSEUndo];
    if (v.picked != turned) return 3826;
    RSEMark *text = rseEffectFixture(RSEText,CGPointMake(224,190),CGPointMake(224,190));
    text.label = @"海岛日游";
    text.fontSize = 24;
    NSArray<RSEMark *> *labels = rseTurnedBy(@[text],-23,NO);
    RSEGripLayout label = rseGripLayout(labels);
    CGPoint fixed = rseGripPoint(label,RSEGripNW);
    CGPoint grow = rseaAdd(rseGripPoint(label,RSEGripSE),fixed,-1);
    NSArray<RSEMark *> *scaled = rseResize(labels,RSEGripSE,CGPointMake(grow.x/2,grow.y/2),crop,NO);
    if (scaled.firstObject.fontSize != 36 || scaled.firstObject.rotation != -23 ||
        rseaDist(rseGripPoint(rseGripLayout(scaled),RSEGripNW),fixed) > .01) return 3827;
    RSEMark *ink = rseEffectFixture(RSEPen,CGPointMake(240,192),CGPointMake(340,238));
    ink.weight = 20;
    ink.path = [@[[NSValue valueWithPoint:CGPointMake(272,206)],[NSValue valueWithPoint:ink.end]] mutableCopy];
    NSArray<RSEMark *> *strokes = rseTurnedBy(@[ink],23,NO);
    RSEGripLayout trace = rseGripLayout(strokes);
    west = rseGripPoint(trace,RSEGripW);
    east = rseGripPoint(trace,RSEGripE);
    CGPoint step = rseaAdd(east,west,-1);
    NSArray<RSEMark *> *stretched = rseResize(strokes,RSEGripE,step,crop,NO);
    if (stretched.firstObject.weight != 20 || rseaDist(rseGripPoint(rseGripLayout(stretched),RSEGripW),west) > .01 ||
        rseaDist(rseGripPoint(rseGripLayout(stretched),RSEGripE),rseaAdd(east,step,1)) > .01) return 3828;
    NSArray<RSEMark *> *larger = rseResize(@[turned],RSEGripSE,
        rseaAdd(rseGripPoint(tilted,RSEGripSE),corner,-1),crop,YES);
    if (larger.firstObject.weight != turned.weight || larger.firstObject.rotation != 23) return 3829;
    puts("Rotated selection grips followed local edges and preserved the opposite anchor after resizing text and shapes.");
    // A click must not reset an existing nonzero angle. Neither the last
    // mouse-up nor a delayed action may reinstate a cancelled preview.
    press(c.knob);
    release(c.knob);
    if (v.picked != turned || v.history.count != depth+1) return 3809;
    end = rseTurnProbePoint(c,19);
    for (int i=0; i<4; ++i) {
        press(c.knob);
        drag(end);
        if (v.preview.firstObject.rotation != 42) return 3810;
        if (i == 0) [v editKey:53 shift:NO];
        if (i == 1) [v windowDidResignKey:nil];
        if (i == 2) [v rightMouseDown:nil];
        if (i == 3) ++v.editRevision;
        release(end);
        if (v.rotating || v.preview || v.picked != turned || v.history.count != depth+1) return 3811;
    }
    [v invoke:RSEUndo];
    if (v.picked != box || v.history.count != depth) return 3812;
    [v invoke:RSERedo];
    if (v.picked != turned) return 3813;
    // A drag over a protected target discards the last valid preview too.
    [v invoke:RSEUndo];
    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(348,162),CGPointMake(356,169));
    v.marks = @[box,cover];
    v.picks = @[box];
    if (!rseTurnControl(v,v.picks,&c)) return 3814;
    press(c.knob);
    drag(rseTurnProbePoint(c,8));
    if (v.preview.firstObject.rotation != 8) return 3815;
    end = rseTurnProbePoint(c,90);
    drag(end);
    if (!v.turnDrag.rejected || v.preview) return 3816;
    release(end);
    if (v.picked != box || v.history.count != depth) return 3817;
    v.picks = @[cover];
    if (rseTurnControl(v,v.picks,&c)) return 3818;
    // With the upper edge against the crop, the grip must flip sides.
    v.selection = CGRectMake(48,186,544,244);
    v.marks = v.picks = @[box];
    if (!rseTurnControl(v,v.picks,&c) || c.knob.y <= CGRectGetMaxY(rseInkBounds(box))) return 3819;
    v.selection = crop;
    RSEMark *a = [box copy], *b = rseEffectFixture(RSEBox,CGPointMake(426,246),CGPointMake(462,280));
    a.groupPath = b.groupPath = @[@1];
    v.marks = v.picks = @[a,b];
    [v refresh];
    if (!rseTurnControl(v,v.picks,&c)) return 3820;
    end = rseTurnProbePoint(c,-37);
    press(c.knob);
    drag(end);
    release(end);
    if (v.marks.count != 2 || v.marks[0].rotation != -37 || v.marks[1].rotation != -37 ||
        v.history.count != depth+1 || rseaDist(v.marks[0].rotationPivot,c.pivot) > .01 ||
        rseaDist(v.marks[1].rotationPivot,c.pivot) > .01) return 3821;
    [v invoke:RSEUndo];
    if (v.marks.firstObject != a || v.marks.lastObject != b || v.history.count != depth) return 3822;
    puts("Rotation handle turned 23 degrees, snapped on Shift, retained pin layers and cancelled stale or protected drags.");
    return 0;
}
