#pragma once

// Drive the same controls, numeric draft and scroll entry points without
// a system window, global preferences, clipboard or screen permission.
static int rseSmokeSpotlightEditor(id source) {
    RSEParameterProbe *v = [[RSEParameterProbe alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
    v.overlay = YES;
    v.source = source;
    v.toolPresets = [RSEToolPresets new];
    [v configure];
    v.selection = v.full;
    v.tool = RSESpotlight;
    if (v.weight != 2 || [v levelFor:RSESpotlight] != 50 || rseColourRGB(v.activeInk) != 0xffffff) return 3922;
    RSEParameterForm *(^open)(NSInteger) = ^RSEParameterForm *(NSInteger tag) {
        v.opened = nil;
        [v refresh];
        [v layoutSubtreeIfNeeded];
        RSEBarButton *item = (RSEBarButton *)[v visibleCommand:tag];
        if (!item || !item.enabled || item.superview != v.captureBar.properties) return nil;
        [v pressStripButton:item];
        return v.opened;
    };
    BOOL (^enter)(NSInteger,uint32_t,NSString *) = ^BOOL(NSInteger tag, uint32_t kind, NSString *text) {
        RSEParameterForm *form = open(tag);
        if (!form || form.spec.kind != kind || !form.label.length) return NO;
        form.value.stringValue = text;
        return [v parameterCommitFor:kind](form);
    };
    if (!enter(RSEEffect,RSEWheelOpacity,@"0") || [v levelFor:RSESpotlight] != 0 ||
        !enter(RSEWeight,RSEWheelWidth,@"0") || v.weight != 0 ||
        !enter(RSEUniformRadius,RSEWheelRadius,@"17.5") || v.history.count) return 3923;
    NSDictionary *saved = [v.toolPresets style:RSESpotlight];
    if (![saved[@"widthPx"] isEqual:@0] || ![saved[@"level"] isEqual:@0] ||
        ![saved[@"radiusE5"] isEqual:@1750000] || ![saved[@"rgb"] isEqual:@0xffffff] ||
        !rsepValid(RSESpotlight,saved) || rsepValid(RSESpotlight,@{@"widthPx":@21}) ||
        rsepValid(RSESpotlight,@{@"level":@50,@"levelE5":@0}) ||
        !rsepValid(RSESpotlight,@{@"weight":@1,@"level":@85})) return 3924;
    if (!enter(RSEEffect,RSEWheelOpacity,@"37.25") || !enter(RSEWeight,RSEWheelWidth,@"3.5") ||
        enter(RSEEffect,RSEWheelOpacity,@"100.1") || enter(RSEWeight,RSEWheelWidth,@"-1")) return 3925;
    v.tool = RSEPen;
    v.tool = RSESpotlight;
    if (v.weight != 3.5 || [v levelFor:RSESpotlight] != 37.25 || rseColourRGB(v.activeInk) != 0xffffff)
        return 3926;
    RSEMark *(^draw)(CGFloat) = ^RSEMark *(CGFloat x) {
        RSEMark *m = rseEffectFixture(RSESpotlight,CGPointMake(x,84),CGPointMake(x+132,188));
        m.weight = v.weight;
        [v applyInkToMark:m];
        [v beginMark:m shift:NO];
        return m;
    };
    [v commit:draw(70)];
    [v commit:draw(132)];
    if (v.history.count != 2 || v.marks[0].spotRadius != 17.5 || !rseSameSpotStyle(v.marks[0],v.marks[1]))
        return 3927;
    BOOL (^wheel)(CGFloat,NSEventModifierFlags,double) = ^BOOL(CGFloat delta,NSEventModifierFlags flags,double time) {
        BOOL barHidden = v.bar.hidden, hintHidden = v.hint.hidden;
        v.bar.hidden = v.hint.hidden = YES;
        NSRect frame = v.frameForImage;
        BOOL handled = [v routeToolWheelAt:NSMakePoint(NSMidX(frame),NSMidY(frame)) delta:NSMakePoint(0,delta)
            precise:NO flags:flags time:time phase:NSEventPhaseNone momentum:NSEventPhaseNone];
        v.bar.hidden = barHidden;
        v.hint.hidden = hintHidden;
        return handled;
    };
    RSEMark *draft = draw(210);
    if (!wheel(3,0,1) || draft.level != 40 || v.marks[0].level != 37.25 || v.history.count != 2) return 3928;
    [v invoke:RSECancel];
    if (v.draft || v.marks.count != 2 || v.marks[0].level != 37.25 || v.history.count != 2) return 3929;
    v.tool = RSESpotlight;
    draft = draw(210);
    if (!wheel(2,0,2) || !wheel(3,NSEventModifierFlagShift,2.1)) return 3930;
    [v commit:draft];
    if (v.history.count != 3 || v.marks.count != 3 || v.marks[0].level != 39 ||
        v.marks[1].level != 39 || v.marks[2].level != 39 || draft.spotRadius != 20.5 ||
        v.marks[1].spotRadius != 17.5) return 3931;
    [v invoke:RSEUndo];
    if (v.marks.count != 2 || v.marks[0].level != 37.25 || v.history.count != 2) return 3932;
    [v invoke:RSEEdit];
    v.picks = @[v.marks[0]];
    NSDictionary *defaults = [v.toolPresets style:RSESpotlight];
    RSEParameterForm *stale = open(RSEEffect);
    BOOL (^accept)(RSEParameterForm *) = [v parameterCommitFor:RSEWheelOpacity];
    if (!stale || !wheel(2,0,3) || !wheel(3,0,3.1) || v.history.count != 3 ||
        v.marks[0].level != 42 || v.marks[1].level != 42 || accept(stale)) return 3933;
    [v invoke:RSEUndo];
    if (v.picked != v.marks[0] || v.marks[0].level != 37.25 || v.marks[1].level != 37.25) return 3934;
    [v invoke:RSERedo];
    if (!wheel(-5,NSEventModifierFlagControl,4) || v.picked.weight || v.marks[1].weight ||
        !wheel(4,NSEventModifierFlagControl|NSEventModifierFlagShift,4.1) ||
        v.picked.spotRadius != 21.5 || v.marks[1].spotRadius != 17.5 || v.marks[1].weight) return 3935;
    if (!enter(RSEWeight,RSEWheelWidth,@"2.25") || v.marks[1].weight != 2.25 ||
        !enter(RSEUniformRadius,RSEWheelRadius,@"0") || v.marks[0].spotRadius || v.marks[1].spotRadius != 17.5 ||
        ![v changeSpotInk:rseRGBColour(0x0077cc) alpha:@87] || !rseSameSpotStyle(v.picked,v.marks[1]) ||
        rseColourRGB(v.marks[1].colour) != 0x0077cc || rseMarkOpacity(v.picked) != 87 ||
        [v.toolPresets style:RSESpotlight] != defaults) return 3936;
    RSEMark *scaled = rseScaledMark(v.marks[1],CGPointZero,2,2,YES,NO);
    if (scaled.weight != 2.25 || scaled.spotRadius != 35) return 3937;
    v.picks = v.marks;
    RSEParameterForm *mixed = open(RSEUniformRadius);
    if (!mixed.mixed || !enter(RSEUniformRadius,RSEWheelRadius,@"9") ||
        v.marks[0].spotRadius != 9 || v.marks[1].spotRadius != 9) return 3938;
    RSEMark *mask = rseEffectFixture(RSECover,CGPointMake(220,120),CGPointMake(244,140));
    v.marks = [v.marks arrayByAddingObject:mask];
    v.picks = @[v.marks[0]];
    if ([v parameterFormFor:RSEWheelOpacity] ||
        [v changeSpotlight:RSEWheelWidth value:5 steps:0 wheel:nil] || v.picked.weight != 2.25) return 3939;
    puts("Spotlight controls shared dimming, width and color, preserved local radii and rejected stale or protected edits.");
    puts("Spotlight wheel bursts, draft cancellation, undo and fractional presets passed.");
    return 0;
}
