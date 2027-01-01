#pragma once

// No live event tap, preferences, or user clipboard. Exercise both the
// pressed toolbar control and the editor's actual image-space wheel path.
static int rseSmokeHighlightRadius(id source) {
    RSEParameterProbe *v = [[RSEParameterProbe alloc] initWithFrame:NSMakeRect(0,0,960,720)];
    v.source = source;
    v.overlay = YES;
    v.toolPresets = [RSEToolPresets new];
    [v configure];
    v.selection = v.full;
    v.tool = RSEHighlightBox;
    RSEParameterForm *(^open)(void) = ^RSEParameterForm *{
        v.bar.hidden = NO;
        v.opened = nil;
        [v refresh];
        [v layoutSubtreeIfNeeded];
        RSEBarButton *item = (RSEBarButton *)[v visibleCommand:RSEUniformRadius];
        if (!item.enabled || item.superview != v.captureBar.properties) return nil;
        [v pressStripButton:item];
        return v.opened;
    };
    BOOL (^wheel)(CGFloat,NSEventModifierFlags,double) = ^BOOL(CGFloat steps,NSEventModifierFlags flags,double time) {
        v.bar.hidden = v.hint.hidden = YES;
        NSPoint center = NSMakePoint(NSMidX(v.frameForImage),NSMidY(v.frameForImage));
        NSPoint delta = (flags & NSEventModifierFlagShift) ? NSMakePoint(steps,0) : NSMakePoint(0,steps);
        return [v routeToolWheelAt:center delta:delta precise:NO flags:flags time:time
            phase:NSEventPhaseNone momentum:NSEventPhaseNone];
    };
    RSEParameterForm *f = open();
    if (!f || f.seed || f.spec.kind != RSEWheelRadius || f.spec.count != 3 || f.spec.presets[2] != 20 ||
        v.cornerForm || ![v.figureMenu itemWithTag:RSEUniformRadius].enabled) return 4200;
    BOOL (^apply)(RSEParameterForm *) = [v parameterCommitFor:RSEWheelRadius];
    f.value.stringValue = @"51";
    if (apply(f) || v.history.count) return 4201;
    f.value.stringValue = @"16.5";
    if (!apply(f) || apply(f) || v.history.count || v.currentOpacity != 100 ||
        v.multiplyState != NSControlStateValueOn || rseColourRGB(v.activeInk) != 0xffd43b) return 4202;
    NSDictionary *profile = [v.toolPresets style:v.tool];
    if ([profile[@"radiusE5"] integerValue] != 1650000 || !rsepValid(v.tool,profile) ||
        rsepValid(RSEHighlightBox,@{@"radiusE5":@5000001}) || rsepValid(RSEHighlight,@{@"radiusE5":@1}) ||
        rsepValid(RSEHighlightBox,rsepCornerFields(rseLinkedCorners(3)))) return 4203;
    v.tool = RSEBox;
    if (!rseSameCorners(v.boxCorners,rseLinkedCorners(0))) return 4204;
    v.tool = RSEHighlightBox;
    NSEventModifierFlags shift = NSEventModifierFlagShift;
    if (!wheel(2,shift,1) || !wheel(-4,0,1.1) || v.currentOpacity != 96 ||
        !rseSameCorners([v drawingCornersFor:v.tool],rseLinkedCorners(18.5)) || v.history.count) return 4205;
    NSDictionary *defaults = v.toolPresets.styles.copy;
    CGPoint start = CGPointMake(218,170), end = CGPointMake(46,42);
    RSEMark *mark = rseEffectFixture(RSEHighlightBox,start,start);
    [v applyInkToMark:mark];
    [v beginMark:mark shift:NO];
    [v dragMarkTo:end shift:NO];
    if (!wheel(3,shift,2) || !rseSameCorners(v.draft.corners,rseLinkedCorners(21.5)) ||
        ![v.toolPresets.styles isEqual:defaults]) return 4206;
    [v invoke:RSECancel];
    if (v.draft || v.marks.count || v.history.count || ![v.toolPresets.styles isEqual:defaults]) return 4207;
    mark = rseEffectFixture(RSEHighlightBox,start,start);
    [v applyInkToMark:mark];
    [v beginMark:mark shift:NO];
    [v dragMarkTo:end shift:NO];
    if (!wheel(-2,shift,3)) return 4208;
    [v commit:mark];
    if (mark.filled || mark.dashed || v.history.count != 1 ||
        !rseSameCorners(mark.corners,rseLinkedCorners(16.5)) || rseMarkOpacity(mark) != 96 ||
        rseHit(mark,CGPointMake(47,43),0) || !rseHit(mark,CGPointMake(90,72),0)) return 4209;

    // All four handles use one radius. A cancelled drag and an expired
    // panel must leave the inverse and the original pointer intact.
    v.tool = RSEEdit;
    v.picks = @[mark];
    f = open();
    apply = [v parameterCommitFor:RSEWheelRadius];
    CGPoint handles[4];
    if (!f || f.seed != 16.5 || ![v cornerHandles:handles marks:v.picks]) return 4210;
    CGPoint p = CGPointMake(handles[0].x+6,handles[0].y+6);
    [v pickAt:handles[0] doubleClick:NO];
    [v dragPickTo:p];
    if (v.cornerGrab != 1 || v.preview.count != 1 || v.picked != mark) return 4211;
    [v finishDrag:NO];
    if (v.preview || v.picked != mark || v.history.count != 1) return 4212;
    [v pickAt:handles[0] doubleClick:NO];
    [v dragPickTo:p];
    [v finishDrag:YES];
    f.value.stringValue = @"4";
    if (v.history.count != 2 || v.picked == mark || v.picked.corners.values[0] <= 16.5 ||
        !rseValidShapeCorners(RSEHighlightBox,v.picked.corners) || apply(f)) return 4213;
    [v invoke:RSEUndo];
    if (v.picked != mark || v.history.count != 1) return 4214;

    // Mixed selection: a wheel burst preserves independent radii. Entering
    // a single number explicitly links the rectangles, leaving lines alone.
    RSEMark *box = rseEffectFixture(RSEBox,CGPointMake(256,50),CGPointMake(385,168));
    box.corners = (RSEBoxCorners){{8,0,4,12},1};
    RSEMark *line = rseEffectFixture(RSELine,CGPointMake(128,210),CGPointMake(410,210));
    v.marks = v.picks = @[mark,box,line];
    if (!wheel(1,shift,4) || !wheel(2,shift,4.1) || v.history.count != 2 ||
        !rseSameCorners(v.marks[0].corners,rseLinkedCorners(19.5)) ||
        !rseSameCorners(v.marks[1].corners,(RSEBoxCorners){{11,3,7,15},1}) || v.marks[2] != line) return 4215;
    f = open();
    if (!f || !f.mixed || f.value.stringValue.length || !v.cornerForm) return 4216;
    f.value.stringValue = @"12.25";
    if (![v parameterCommitFor:RSEWheelRadius](f) || v.history.count != 3 || v.marks[2] != line ||
        !rseSameCorners(v.marks[0].corners,rseLinkedCorners(12.25)) ||
        !rseSameCorners(v.marks[1].corners,rseLinkedCorners(12.25)) ||
        ![v.toolPresets.styles isEqual:defaults]) return 4217;
    [v invoke:RSEUndo];
    if (!v.marks[1].corners.independent || v.marks[0].corners.values[0] != 19.5) return 4218;
    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(80,70),CGPointMake(145,90));
    v.marks = @[mark,cover];
    v.picks = @[mark];
    if (open() || [v cornerHandles:handles marks:v.picks]) return 4219;

    RSECanvas *image = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,920,680)];
    image.source = source;
    image.toolPresets = [RSEToolPresets new];
    [image configure];
    [image invoke:RSEHighlightBox];
    [image layoutSubtreeIfNeeded];
    if (![image visibleCommand:RSEUniformRadius].enabled || ![image visibleCommand:RSEWeight].enabled) return 4220;
    image.bar.hidden = image.hint.hidden = YES;
    CGPoint center = NSMakePoint(NSMidX(image.frameForImage),NSMidY(image.frameForImage));
    if ([image wheelParameterAt:center delta:2 precise:NO flags:shift time:5] ||
        ![image wheelParameterAt:center delta:2 precise:NO flags:shift|NSEventModifierFlagOption time:6] ||
        !rseSameCorners([image drawingCornersFor:image.tool],rseLinkedCorners(2))) return 4221;
    [v setFrameSize:NSMakeSize(360,240)];
    v.marks = v.picks = @[mark];
    if (!open() || ![v visibleCommand:RSEBarAngle] || ![v visibleCommand:RSEBarBlend] ||
        !NSContainsRect(v.bounds,v.captureBar.properties.frame)) return 4222;
    puts("Highlighter radius shared the numeric panel, corner handles, mixed edits, live wheel preview and undo.");
    return 0;
}
