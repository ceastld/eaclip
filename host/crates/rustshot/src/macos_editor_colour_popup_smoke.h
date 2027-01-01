#pragma once

// Send actual strip and popup actions on synthetic capture and pin canvases.
// The shortcut probe intercepts only the final request for a custom sheet.
static int rseSmokeColourPopup(id source) {
    const uint32_t colours[] = {0xff4b5c,0xff934f,0xffd34d,0x39c996,0x2bb8c8,
                                0x5796ff,0xbc8bff,0xffffff,0x8a94a0,0x161b22};
    BOOL (^press)(NSButton *) = ^BOOL(NSButton *b) {
        return b.enabled && !b.hidden && [b sendAction:b.action to:b.target];
    };
    RSEStrip *(^open)(RSECanvas *) = ^RSEStrip *(RSECanvas *canvas) {
        [canvas refresh];
        [canvas layoutSubtreeIfNeeded];
        RSEStrip *bar = canvas.captureBar;
        NSButton *anchor = (NSButton *)[bar.properties viewWithTag:RSEColour];
        if (bar.flyout || !press(anchor) || bar.flyoutOwner != anchor ||
            ![canvas currentPropertyPopup:bar.flyout]) return nil;
        return bar.flyout;
    };
    RSEBarButton *(^option)(RSEStrip *,NSUInteger) = ^RSEBarButton *(RSEStrip *panel, NSUInteger n) {
        for (NSView *child in panel.subviews)
            if ([child isKindOfClass:RSEBarButton.class] && n-- == 0) return (RSEBarButton *)child;
        return nil;
    };
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,780)];
    v.overlay = YES;
    v.source = source;
    [v configure];
    v.selection = v.full;
    v.tool = RSEPen;
    v.sample = rseRGBColour(colours[0]);
    v.colourIndex = 3;
    v.inkOpacity = 47;
    NSArray *palette = v.palette.copy;
    RSEStrip *panel = open(v);
    if (!panel || !NSEqualSizes(panel.frame.size,NSMakeSize(236,160)) || !panel.isFlipped ||
        !NSContainsRect(v.bounds,panel.frame) || option(panel,11)) return 4300;
    BOOL title = NO, hex = NO;
    for (NSView *child in panel.subviews) {
        if (!NSContainsRect(panel.bounds,child.frame)) return 4301;
        for (NSView *other in panel.subviews)
            if (other != child && NSIntersectsRect(child.frame,other.frame)) return 4302;
        if (![child isKindOfClass:NSTextField.class]) continue;
        NSString *label = [(NSTextField *)child stringValue];
        title |= [label isEqual:rseBarText(@"颜色",@"Color")];
        hex |= [label isEqual:@"#FF4B5C"];
    }
    if (!title || !hex) return 4303;
    for (NSUInteger i=0;i<10;i++) {
        RSEBarButton *b = option(panel,i);
        NSString *value = [NSString stringWithFormat:@"#%06X",colours[i]];
        if (!b.swatch || rseColourRGB(b.swatch) != colours[i] || b.selectedTool != (i == 0) ||
            ![b.toolTip isEqual:value] || ![b.accessibilityLabel isEqual:value]) return 4304;
    }
    for (NSUInteger i=1;i<=10;i++) {
        if (i>1) panel = open(v);
        if (!option(panel,i-1).selectedTool || !press(option(panel,i%10)) || v.captureBar.flyout ||
            rseColourRGB(v.activeInk) != colours[i%10] || v.currentOpacity != 47 || v.colourIndex != 3 ||
            ![palette isEqual:v.palette] || v.history.count ||
            [[v.toolPresets style:RSEPen][@"rgb"] unsignedIntValue] != colours[i%10]) return 4305;
    }

    // A late click cannot close a different flyout. A new crop or opacity
    // invalidates a live popup even when the selected tool has not changed.
    RSEBarButton *old = option(open(v),1);
    [v.captureBar dismiss];
    panel = open(v);
    if (!panel || !press(old) || v.captureBar.flyout != panel || rseColourRGB(v.activeInk) != colours[0]) return 4306;
    v.selection = NSInsetRect(v.full,5,5);
    if (!press(option(panel,2)) || v.captureBar.flyout || rseColourRGB(v.activeInk) != colours[0]) return 4307;
    v.selection = v.full;
    panel = open(v);
    v.inkOpacity = 63;
    if (!press(option(panel,3)) || v.captureBar.flyout || rseColourRGB(v.activeInk) != colours[0] ||
        v.currentOpacity != 63) return 4308;

    // Reapply the primary member's colour to the whole selection in one
    // transaction, retaining different alpha values and the original objects.
    RSEMark *a = rseEffectFixture(RSEBox,NSMakePoint(32,40),NSMakePoint(104,100));
    RSEMark *b = rseEffectFixture(RSEHighlightBox,NSMakePoint(160,70),NSMakePoint(250,125));
    a.opacity = @43;
    b.opacity = @35;
    b.colour = rseRGBColour(colours[6]);
    v.tool = RSEEdit;
    v.marks = v.picks = @[a,b];
    NSDictionary *styles = v.toolPresets.styles.copy;
    if (!press(option(open(v),6)) || v.captureBar.flyout || v.picks.count != 2 || v.history.count != 1 ||
        v.picks[0] == a || v.picks[1] != b || rseColourRGB(v.picks[0].colour) != colours[6] ||
        rseMarkOpacity(v.picks[0]) != 43 || rseMarkOpacity(v.picks[1]) != 35 ||
        ![styles isEqual:v.toolPresets.styles]) return 4309;
    [v invoke:RSEUndo];
    if (v.marks.firstObject != a || v.undone.count != 1) return 4310;
    [v invoke:RSERedo];
    if (rseColourRGB(v.marks.firstObject.colour) != colours[6] || v.history.count != 1) return 4311;

    RSEMark *cover = rseEffectFixture(RSECover,NSMakePoint(20,20),NSMakePoint(64,64));
    v.marks = v.picks = @[cover];
    RSEStrip *empty = [[RSEStrip alloc] initWithFrame:NSMakeRect(0,0,236,160)];
    if ([v fillColourPopup:empty] || empty.subviews.count) return 4312;
    v.marks = @[];
    v.picks = nil;
    v.tool = RSECover;
    if (!press(option(open(v),9))) return 4313;
    [v applyInkToMark:cover];
    if (v.captureBar.flyout || cover.opacity.integerValue != 100 || rseColourRGB(cover.colour) != colours[9])
        return 4314;

    RSEShortcutProbe *probe = [[RSEShortcutProbe alloc] initWithFrame:v.frame];
    probe.source = source;
    probe.applyToPin = ^NSString *(CGImageRef image, NSData *png, RSEPinDocument *doc, BOOL sensitive) { return nil; };
    [probe configure];
    probe.tool = RSEPen;
    probe.command = RSEEdit;
    RSEBarButton *custom = option(open(probe),10);
    if (!custom.image || ![custom.title isEqual:rseBarText(@"自定义颜色…",@"Custom color…")] ||
        !press(custom) || probe.captureBar.flyout || probe.command != RSEColour) return 4315;
    puts("Color popup matched all ten presets, preserved opacity and undo, and rejected stale and protected edits.");
    return 0;
}
