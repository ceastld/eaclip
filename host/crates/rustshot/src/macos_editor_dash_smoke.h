#pragma once

static int rseSmokeDashEditor(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
    v.overlay = YES;
    v.source = source;
    v.toolPresets = [RSEToolPresets new];
    [v configure];
    v.selection = NSMakeRect(32,18,384,216);
    for (NSNumber *key in @[@(RSEBox),@(RSEOval),@(RSETriangle),@(RSEDiamond),@(RSEStar),@(RSEPen),@(RSEPolyline)]) {
        v.tool = key.integerValue;
        [v refresh];
        [v layoutSubtreeIfNeeded];
        NSMenu *menu = v.arrowMenu;
        if (!v.canStyleLines || v.canStyleArrows || menu.numberOfItems != 2 ||
            ![menu itemWithTag:RSEADashed].enabled || ![v visibleCommand:RSEArrowStyle]) return 4100;
        [v chooseArrow:[menu itemWithTag:RSEADashed]];
        if (!v.dashed || ![[v.toolPresets style:v.tool][@"dashed"] boolValue] ||
            [v.arrowMenu itemWithTag:RSEADashed].state != NSControlStateValueOn) return 4101;
        RSEMark *m = [RSEMark new];
        m.tool = v.tool;
        m.start = m.end = NSMakePoint(72,58);
        m.colour = NSColor.blackColor;
        m.weight = 4;
        [v beginMark:m shift:NO];
        if (!m.dashed) return 4102;
        m.end = NSMakePoint(306,172);
        if (m.path) [m.path addObject:[NSValue valueWithPoint:NSMakePoint(254,58)]];
        if (v.tool == RSEPolyline) {
            [v chooseArrow:[v.arrowMenu itemWithTag:RSEASolid]];
            if (m.dashed || v.dashed || v.history.count) return 4103;
            [v chooseArrow:[v.arrowMenu itemWithTag:RSEADashed]];
            if (!m.dashed || !v.dashed) return 4104;
        }
        RSEMark *solid = [m copy];
        solid.dashed = NO;
        NSData *dots = rseWatermarkPixels(source,v.selection,@[m],nil);
        NSData *line = rseWatermarkPixels(source,v.selection,@[solid],nil);
        if (dots.length != 384*216*4 || line.length != dots.length) return 4105;
        NSUInteger ink = 0, removed = 0;
        for (NSUInteger i=0; i<dots.length; i+=4) {
            uint8_t d = ((const uint8_t *)dots.bytes)[i], s = ((const uint8_t *)line.bytes)[i];
            if (d < 80) ++ink;
            if (d > 240 && s < 80) ++removed;
        }
        if (ink < 100 || removed < 30) return 4106;
        v.draft = nil;
        if (v.vertexTracking) { [v removeTrackingArea:v.vertexTracking]; v.vertexTracking = nil; }
    }
    // A vertex part-way through the 24 px period must not restart it.
    // The hit target stays continuous even in a visible gap.
    RSEMark *poly = [RSEMark new];
    poly.tool = RSEPolyline;
    poly.colour = NSColor.blackColor;
    poly.weight = 4;
    poly.start = NSMakePoint(72,90);
    poly.path = [@[[NSValue valueWithPoint:NSMakePoint(104,90)]] mutableCopy];
    poly.end = NSMakePoint(104,180);
    [poly.path addObject:[NSValue valueWithPoint:poly.end]];
    poly.dashed = YES;
    NSData *turn = rseWatermarkPixels(source,v.selection,@[poly],nil);
    if (!rseArrowSample(turn,104,100,NO) || !rseArrowSample(turn,104,110,YES) ||
        !rseHit(poly,NSMakePoint(104,100),0)) return 4107;
    RSEMark *shape = [RSEMark new];
    shape.tool = RSEBox;
    shape.start = NSMakePoint(156,63);
    shape.end = NSMakePoint(281,138);
    shape.weight = 3;
    shape.colour = NSColor.blackColor;
    RSEMark *dart = [shape copy];
    dart.tool = RSEArrow;
    dart.arrowKind = RSEADart;
    dart.start = NSMakePoint(170,179);
    dart.end = NSMakePoint(312,179);
    v.tool = RSEEdit;
    v.marks = v.picks = @[poly,shape,dart];
    [v refresh];
    NSMenuItem *change = [v.arrowMenu itemWithTag:RSEADashed];
    NSMenuItem *stale = [v.arrowMenu itemWithTag:RSEASolid];
    if (!change.enabled || change.state != NSControlStateValueMixed) return 4108;
    [v chooseArrow:change];
    [v chooseArrow:stale];
    if (v.history.count != 1 || v.marks[0] != poly || !v.marks[1].dashed ||
        v.marks[2] != dart || dart.dashed || shape.dashed) return 4109;
    [v invoke:RSEUndo];
    if (v.marks[1] != shape || !v.marks[0].dashed || v.history.count) return 4110;
    [v invoke:RSERedo];
    if (!v.marks[1].dashed || v.history.count != 1) return 4111;
    for (NSNumber *key in @[@(RSEHighlight),@(RSEHighlightBox),@(RSECover),@(RSEBlur),@(RSEMosaic),@(RSESpotlight)]) {
        RSEMark *blocked = [shape copy];
        blocked.tool = key.integerValue;
        blocked.dashed = YES;
        if (rseDashTool(blocked.tool) || rsePinLineStyle(blocked) || rsePinInk(blocked,v.selection)) return 4112;
    }
    RSEMark *bad = [dart copy];
    bad.dashed = YES;
    if (rsePinLineStyle(bad) || rsePinInk(bad,v.selection)) return 4113;
    RSEMark *filled = [v.marks[1] copy];
    filled.filled = YES;
    if (rsePinInk(filled,v.selection)) return 4114;
    [v setFrameSize:NSMakeSize(360,240)];
    for (RSEMark *only in @[shape,poly]) {
        v.marks = v.picks = @[only];
        [v refresh];
        [v layoutSubtreeIfNeeded];
        NSButton *control = [v visibleCommand:RSEArrowStyle];
        NSImage *icon = rseSharedIcon(@(only.dashed ? RSEBarLineDash : RSEBarLineSolid));
        if (!control.enabled || !icon || control.image != icon || ![v visibleCommand:RSEBarAngle] ||
            !NSContainsRect(v.bounds,v.captureBar.properties.frame)) return 4116;
    }
    v.pinAccess = [RSEPinAccess new];
    v.pinAccess.revoked = YES;
    if (v.canStyleLines || [v.arrowMenu itemWithTag:RSEASolid].enabled) return 4115;
    puts("Dashed shapes, pen and polylines kept continuous spacing, mixed edits, undo and layered pin styles.");
    return 0;
}
