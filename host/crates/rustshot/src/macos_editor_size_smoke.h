#pragma once
// Route each command through its real toolbar, with a nontrivial source
// rect so that a conversion to window coordinates would fail this test.
static int rseSmokeSizePopup(id source) {
    for (int mode=0; mode<3; ++mode) {
        RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,mode==2 ? 540 : 1200,750)];
        v.source = source;
        v.overlay = mode == 0;
        if (mode == 2) v.applyToPin = ^NSString *(CGImageRef pixels, NSData *png,
            RSEPinDocument *doc, BOOL sensitive) { return @"fixture"; };
        v.toolPresets = [RSEToolPresets new];
        [v configure];
        NSRect initial = NSMakeRect(44,46,340,244);
        v.selection = initial;
        v.tool = RSEEdit;
        RSEMark *box = rseEffectFixture(RSEBox,NSMakePoint(80,85),NSMakePoint(220,160));
        v.marks = v.picks = @[box];
        RSEStrip *bar = v.captureBar;
        RSESizeFields *(^open)(void) = ^RSESizeFields *{
            [v refresh];
            [v layoutSubtreeIfNeeded];
            RSEBarButton *b = (RSEBarButton *)[v visibleCommand:v.overlay ? RSEBarSize : RSEBarDimensions];
            RSEStrip *row = v.overlay ? bar.selectionStrip : bar.footer;
            if (!b.enabled || b.superview != row || ![b sendAction:b.action to:b.target]) return nil;
            RSEStrip *panel = bar.flyout;
            if (panel.propertyKind != RSEPopupSize || bar.flyoutOwner != b || !b.selectedTool ||
                ![v currentPropertyPopup:panel] || !NSContainsRect(v.bounds,panel.frame) ||
                NSIntersectsRect(row.frame,panel.frame)) return nil;
            RSESizeFields *f = (RSESizeFields *)panel.subviews.firstObject;
            return [f isKindOfClass:RSESizeFields.class] && NSEqualRects(f.frame,panel.bounds) ? f : nil;
        };
        RSESizeFields *old = open();
        if (!old || old.fields.count != 4 || !NSEqualRects(old.validatedCrop,initial) ||
            ![[old.fields valueForKey:@"stringValue"] isEqual:@[@"44",@"46",@"340",@"244"]]) return 4700+mode;
        old.fields[2].stringValue = @"312";
        NSButton *owner = bar.flyoutOwner;
        [owner sendAction:owner.action to:owner.target];
        if (bar.flyout || !NSEqualRects(v.selection,initial)) return 4703+mode;
        RSESizeFields *form = open();
        [old confirm:nil];
        if (!form || form.superview != bar.flyout || !NSEqualRects(v.selection,initial)) return 4706+mode;
        for (NSString *bad in @[@"0",@"-1",@"597",@"1\n2",@"4294967296"]) {
            form.fields[2].stringValue = bad;
            [form confirm:nil];
            if (!NSIsEmptyRect(form.validatedCrop) || !form.feedback.stringValue.length || form.apply.enabled ||
                !bar.flyout || !NSEqualRects(v.selection,initial)) return 4709+mode;
        }
        [v keyDown:rseSmokeReturn(53,0,NO)];
        if (bar.flyout || !NSEqualRects(v.selection,initial) || !open()) return 4712+mode;
        [v mouseDown:[NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:NSZeroPoint modifierFlags:0
            timestamp:0 windowNumber:0 context:nil eventNumber:0 clickCount:1 pressure:1]];
        if (bar.flyout || v.draft || v.selecting || !NSEqualRects(v.selection,initial)) return 4715+mode;
        form = open();
        if (!form) return 4718+mode;
        form.fields[0].stringValue = @"52";
        NSRect moved = NSOffsetRect(initial,4,2);
        v.selection = moved;
        [form confirm:nil];
        if (bar.flyout || !NSEqualRects(v.selection,moved)) return 4721+mode;
        [v refresh];
        [v layoutSubtreeIfNeeded];
        if (!rseSmokeObjectKey(v,@"k",40,NO) || bar.flyout.propertyKind != RSEPopupSize) return 4724+mode;
        form = (RSESizeFields *)bar.flyout.subviews.firstObject;
        form.fields[0].stringValue = @"52";
        form.fields[1].stringValue = @"50";
        form.fields[2].stringValue = @"304";
        form.fields[3].stringValue = @"210";
        [v keyDown:rseSmokeReturn(36,0,YES)];
        [v keyDown:rseSmokeReturn(36,NSEventModifierFlagControl,NO)];
        if (!bar.flyout || !NSEqualRects(v.selection,moved)) return 4727+mode;
        [v keyDown:rseSmokeReturn(36,0,NO)];
        if (bar.flyout || !NSEqualRects(v.selection,NSMakeRect(52,50,304,210)) ||
            v.marks.count != 1 || v.picked != box || v.tool != RSEEdit || v.history.count) return 4730+mode;
        v.working = YES;
        [v editSelectionSize:nil];
        if (bar.flyout) return 4733+mode;
    }
    puts("Selection size used the same pixel fields on capture, image and pin toolbars and rejected stale edits.");
    return 0;
}
