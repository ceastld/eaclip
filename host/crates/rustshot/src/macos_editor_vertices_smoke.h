#pragma once

// Drive the actual offscreen V-tool, toolbar proxies and keyboard routing.
static void rsePolylineClick(RSECanvas *v, CGPoint p, NSInteger count) {
    NSEvent *down = rseLassoEvent(v,NSEventTypeLeftMouseDown,p.x,p.y);
    [v mouseDown:[NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:down.locationInWindow
        modifierFlags:0 timestamp:0 windowNumber:0 context:nil eventNumber:1 clickCount:count pressure:1]];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,p.x,p.y)];
}

static void rseVertexDeleteKey(RSECanvas *v, BOOL repeat) {
    [v keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
        timestamp:0 windowNumber:0 context:nil characters:@"\x7f" charactersIgnoringModifiers:@"\x7f"
        isARepeat:repeat keyCode:51]];
}

static int rseSmokePolylineVertices(id source) {
    RSESaveProbe *v = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,1100,820)];
    v.source = source;
    [v configure];
    [v invoke:RSEEdit];
    v.zoom = 1.25;
    [v layoutSubtreeIfNeeded];
    RSEMark *line = rseEffectFixture(RSEPolyline,CGPointMake(180,120),CGPointMake(340,280));
    line.path = [@[[NSValue valueWithPoint:CGPointMake(80,0)],
                   [NSValue valueWithPoint:CGPointMake(80,80)]] mutableCopy];
    line.traceTransform = CGAffineTransformMake(2,0,0,2,180,120);
    line.smooth = YES;
    line.rotation = 30;
    line.rotationCount = 1;
    line.rotationPivot = CGPointMake(260,200);
    line.offset = CGPointMake(7,8);
    v.marks = @[line];
    // t=.5 on the first interpolated span lies 10 px above the raw chord.
    CGPoint curve = CGPointApplyAffineTransform(CGPointMake(260,110),rsePlacement(line));
    if (!rseHit(line,curve,1)) return 2900;
    rsePolylineClick(v,curve,1);
    [v layoutSubtreeIfNeeded];
    RSEBarButton *button = (RSEBarButton *)[v visibleCommand:RSEBarDeleteVertex];
    if (v.picked != line || v.chosenVertex || !button.image || button.enabled ||
        !rseSharedIcon(@(RSEBarDeleteVertex)) || v.history.count) return 2901;
    rsePolylineClick(v,curve,2);
    RSEMark *inserted = v.picked;
    if (!rseCanDeleteVertex(v) || v.chosenVertex.index != 1 || v.editingDrag ||
        v.history.count != 1 || v.marks.count != 1 || inserted == line ||
        inserted.path == line.path || inserted.path.count != 3 || line.path.count != 2 ||
        !inserted.smooth || inserted.rotation != 30 || !CGPointEqualToPoint(inserted.rotationPivot,line.rotationPivot) ||
        !CGAffineTransformEqualToTransform(inserted.traceTransform,line.traceTransform) ||
        rseaDist(rseVertex(inserted,1),curve) > .04 ||
        !CGPointEqualToPoint(rseVertex(inserted,2),rseVertex(line,1))) return 2902;
    [v layoutSubtreeIfNeeded];
    RSEBarButton *old = (RSEBarButton *)[v visibleCommand:RSEBarDeleteVertex];
    if (!old.enabled || !old.image || !old.accessibilityLabel.length) return 2903;
    rsePolylineClick(v,rseVertex(inserted,2),2);
    if (v.picked != inserted || v.chosenVertex.index != 2 || v.history.count != 1) return 2904;
    [v pressStripButton:old]; // old button may still exist until the next layout
    if (v.picked != inserted || v.history.count != 1) return 2905;
    rsePolylineClick(v,rseVertex(inserted,1),1);
    [v layoutSubtreeIfNeeded];
    button = (RSEBarButton *)[v visibleCommand:RSEBarDeleteVertex];
    if (!button.enabled || button == old) return 2906;
    [v pressStripButton:button];
    RSEMark *reduced = v.picked;
    if (v.history.count != 2 || ![reduced.path isEqualToArray:line.path] ||
        v.chosenVertex || inserted.path.count != 3 || reduced.rotation != 30 || !reduced.smooth) return 2907;
    [v invoke:RSEUndo];
    [v pressStripButton:button];
    if (v.picked != inserted || v.chosenVertex || v.undone.count != 1) return 2908;
    [v invoke:RSERedo];
    if (v.picked != reduced || v.chosenVertex) return 2909;
    [v invoke:RSEUndo];

    // Detaching a managed pin rebases both the crop and the trace. Editing a
    // resumed layer must never mutate the source or the pin's undo baseline.
    CGRect crop = CGRectMake(80,55,460,350);
    RSEPinDocument *doc = nil;
    id pixels = rsePinPixels((__bridge CGImageRef)source,crop,v.marks,nil,nil,(RSFStyle){0},
                             RSEPin,NO,RSEPinDocumentLimit,&doc);
    if (!pixels || doc.marks.count != 1 || doc.marks.firstObject.path == inserted.path) return 2910;
    RSESaveProbe *pin = [[RSESaveProbe alloc] initWithFrame:v.frame];
    pin.source = pixels;
    pin.applyToPin = ^NSString *(CGImageRef frame, NSData *png, RSEPinDocument *layers, BOOL sensitive) { return nil; };
    [pin configure];
    if (!rseResumePin(pin,doc)) return 2911;
    RSEMark *layer = pin.marks.firstObject;
    pin.picks = @[layer];
    [pin refresh];
    [pin layoutSubtreeIfNeeded];
    if (!layer.smooth || layer.rotation != 30 ||
        rseaDist(rseVertex(layer,1),rseaAdd(curve,crop.origin,-1)) > .04) return 2912;
    rsePolylineClick(pin,rseVertex(layer,1),1);
    if (!rseCanDeleteVertex(pin)) return 2913;
    rseVertexDeleteKey(pin,NO);
    rseVertexDeleteKey(pin,YES);
    if (pin.picked.path.count != 2 || pin.history.count != 2 || layer.path.count != 3 ||
        inserted.path.count != 3 || doc.marks.firstObject.path.count != 3) return 2914;
    [pin invoke:RSEUndo];
    if (pin.marks.firstObject != layer) return 2915;

    // The closing edge appends a real vertex. Removing the first point
    // from a triangle leaves the other two points as an open polyline.
    CGPoint a = CGPointMake(180,135), b = CGPointMake(364,135), c = CGPointMake(364,305);
    RSEMark *triangle = rseEffectFixture(RSEPolyline,a,c);
    triangle.filled = YES;
    triangle.path = [@[[NSValue valueWithPoint:b],[NSValue valueWithPoint:c]] mutableCopy];
    v.marks = v.picks = @[triangle];
    [v.history removeAllObjects];
    [v.undone removeAllObjects];
    [v refresh];
    [v layoutSubtreeIfNeeded];
    CGPoint closing = CGPointMake(272,220);
    rsePolylineClick(v,closing,2);
    if (!v.picked.filled || v.picked.path.count != 3 || v.chosenVertex.index != 3 ||
        rseaDist(v.picked.end,closing) > .01 || v.history.count != 1) return 2916;
    rseVertexDeleteKey(v,NO);
    if (!v.picked.filled || v.picked.path.count != 2 || !CGPointEqualToPoint(v.picked.end,c)) return 2917;
    rsePolylineClick(v,a,1);
    if (!rseCanDeleteVertex(v) || v.chosenVertex.index) return 2918;
    rseVertexDeleteKey(v,NO);
    if (v.picked.filled || v.picked.path.count != 1 || !CGPointEqualToPoint(v.picked.start,b) ||
        !CGPointEqualToPoint(v.picked.end,c) || v.history.count != 3 || triangle.path.count != 2) return 2919;
    rsePolylineClick(v,b,1);
    [v layoutSubtreeIfNeeded];
    if (!rseVertexBound(v) || [v visibleCommand:RSEBarDeleteVertex].enabled) return 2920;
    rseVertexDeleteKey(v,NO);
    if (v.marks.count != 1 || v.picked.path.count != 1 || v.history.count != 3) return 2921;
    [v invoke:RSEUndo];
    if (!v.picked.filled || v.picked.path.count != 2) return 2922;

    RSEMark *closed = v.picked;
    rsePolylineClick(v,b,1);
    if (!rseCanDeleteVertex(v)) return 2923;
    const NSUInteger depth = v.history.count;
    for (NSNumber *kind in @[@(RSECover),@(RSEMosaic),@(RSEBlur)]) {
        RSEMark *mask = rseEffectFixture(kind.integerValue,CGPointMake(190,137),CGPointMake(198,145));
        v.marks = @[closed,mask];
        if (rseCanDeleteVertex(v) || rseInsertVertex(v,closing)) return 2924;
        rseVertexDeleteKey(v,NO);
        if (v.history.count != depth || v.picked != closed || v.marks.count != 2) return 2925;
    }
    v.marks = @[closed];
    v.pinAccess = [RSEPinAccess new];
    v.pinAccess.revoked = YES;
    if (rseCanDeleteVertex(v) || rseInsertVertex(v,closing)) return 2926;
    v.pinAccess = nil;
    RSEMark *grouped = [closed copy];
    grouped.groupPath = @[@7];
    v.picks = v.marks = @[grouped];
    if (rseInsertVertex(v,closing) || rseVertexBound(v)) return 2927;
    v.groupScope = grouped.groupPath;
    if (!rseInsertVertex(v,closing) || ![v.picked.groupPath isEqual:grouped.groupPath] ||
        v.history.count != depth+1) return 2928;
    [v pickAt:closing doubleClick:NO];
    if (v.movingVertex != 4) return 2929;
    [v dragPickTo:rseaAdd(closing,CGPointMake(-12,8),1)];
    if (!v.preview) return 2930;
    [v windowDidResignKey:nil];
    if (v.preview || v.chosenVertex || v.editingDrag || v.movingVertex ||
        v.history.count != depth+1 || !CGPointEqualToPoint(v.picked.end,closing)) return 2931;
    puts("Polyline double-click insertion and explicit point deletion preserved curves, rotation, undo and pin layers.");
    return 0;
}
