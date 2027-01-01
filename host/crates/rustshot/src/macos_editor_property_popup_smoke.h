#pragma once
// Run actual toolbar actions, including cancellation and a delayed Apply
// from a previous popup. The demo additionally exercises the field editor
// in a hidden window, with the same views that a user opens.
static int rseSmokePropertyPopup(id source) {
    for (NSNumber *overlay in @[@YES,@NO]) {
        RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
        v.source = source;
        v.overlay = overlay.boolValue;
        v.toolPresets = [RSEToolPresets new];
        [v configure];
        v.selection = v.full;
        v.tool = RSEBox;
        RSEStrip *bar = v.captureBar;
        RSEParameterForm *(^open)(NSInteger) = ^RSEParameterForm *(NSInteger tag) {
            [v refresh];
            [v layoutSubtreeIfNeeded];
            RSEBarButton *button = (RSEBarButton *)[v visibleCommand:tag];
            if (!button.enabled || button.superview != bar.properties) return nil;
            [v pressStripButton:button];
            RSEStrip *panel = bar.flyout;
            if (bar.flyoutOwner != button || !button.selectedTool || ![v currentPropertyPopup:panel] ||
                panel.propertyKind != RSEPopupNumber || !NSContainsRect(v.bounds,panel.frame) ||
                NSIntersectsRect(panel.frame,bar.frame) || NSIntersectsRect(panel.frame,bar.properties.frame)) return nil;
            RSEParameterForm *f = (RSEParameterForm *)panel.subviews.firstObject;
            return [f isKindOfClass:RSEParameterForm.class] && NSEqualRects(f.frame,panel.bounds) ? f : nil;
        };
        RSEParameterForm *form = open(RSEWeight);
        if (!form || form.seed != 4 || form.spec.kind != RSEWheelWidth) return 4330;
        form.value.stringValue = @"17";
        [form refreshDraft:nil];
        [v pressStripButton:(RSEBarButton *)bar.flyoutOwner];
        if (bar.flyout || v.weight != 4 || v.toolPresets.dirty) return 4331;
        RSEParameterForm *next = open(RSEWeight);
        [form confirm:nil];
        if (!next || next.superview != bar.flyout || v.weight != 4) return 4332;
        next.value.stringValue = @"invalid";
        [next confirm:nil];
        if (!bar.flyout || next.applyButton.enabled || v.weight != 4) return 4333;
        [next choose:next.choices[3]];
        [next cancelOperation:nil];
        if (bar.flyout || v.weight != 4 || v.history.count || v.toolPresets.dirty) return 4334;
        v.tool = RSEText;
        form = open(RSEWeight);
        if (!form || form.spec.kind != RSEWheelFont) return 4335;
        [v keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
            timestamp:0 windowNumber:0 context:nil characters:@"\033" charactersIgnoringModifiers:@"\033"
            isARepeat:NO keyCode:53]];
        if (bar.flyout || v.tool != RSEText || v.toolPresets.dirty) return 4336;
        if (!open(RSEWeight)) return 4337;
        [v mouseDown:[NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:NSZeroPoint modifierFlags:0
            timestamp:0 windowNumber:0 context:nil eventNumber:0 clickCount:1 pressure:1]];
        if (bar.flyout || v.draft || v.marks.count || v.history.count) return 4338;

        RSEMark *box = rseEffectFixture(RSEBox,NSMakePoint(130,90),NSMakePoint(290,200));
        box.weight = 5;
        v.tool = RSEEdit;
        v.marks = v.picks = @[box];
        form = open(RSEWeight);
        if (!form || form.seed != 5) return 4339;
        form.value.stringValue = @"12.5";
        [form confirm:nil];
        [form confirm:nil];
        if (bar.flyout || v.picked.weight != 12.5 || v.history.count != 1) return 4340;
        [v invoke:RSEUndo];
        if (v.picked != box || v.history.count) return 4341;
        form = open(RSEWeight);
        if (!form) return 4342;
        form.value.stringValue = @"17";
        v.picks = nil;
        [form confirm:nil];
        if (bar.flyout || v.marks.firstObject != box || v.history.count) return 4343;

        v.picks = @[box];
        if (!open(RSEWeight)) return 4344;
        [v setFrameSize:NSMakeSize(360,240)];
        [v refresh];
        [v layoutSubtreeIfNeeded];
        if (bar.flyout || v.history.count) return 4345;
        // The minimum-height canvas cannot contain a full numeric panel
        // and both bars. It must use the sheet route, never crop buttons.
        NSButton *anchor = [v visibleCommand:RSEWeight];
        if (anchor && !NSIsEmptyRect([v propertyPopupFrame:anchor kind:RSEPopupNumber])) return 4346;
    }
    puts("Anchored property panels kept numeric drafts separate and handled cancellation, stale input and undo.");
    return 0;
}
