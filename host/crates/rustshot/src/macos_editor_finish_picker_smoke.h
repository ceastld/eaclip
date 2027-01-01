#pragma once

// Exercise the real selection row, generation tickets, hover, keyboard,
// wheel and undo. No sheet, system clipboard or user preferences involved.
static int rseSmokeFinishPicker(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
    v.overlay = YES;
    v.source = source;
    [v configure];
    v.selection = NSInsetRect(v.full,48,48);
    v.tool = RSEEdit;
    RSEStrip *bar = v.captureBar;
    RSFLookButton *(^root)(void) = ^RSFLookButton *{
        [v refresh];
        [v layoutSubtreeIfNeeded];
        return (RSFLookButton *)[bar.selectionStrip viewWithTag:RSEFinish];
    };
    RSFLookButton *owner = root();
    if (![owner isKindOfClass:RSFLookButton.class] || !owner.over || !owner.enabled ||
        !bar.selectionStrip.lookWheel || ![v visibleCommand:RSEBarStyle].enabled || !v.canPickFinish) return 4650;
    NSRect before = [v finishAnchor:owner];
    owner.over(owner,YES);
    uint64_t first = bar.hover.generation;
    owner.over(owner,NO);
    [v stripHover:RSEHoverTimer key:0 timer:first];
    if (bar.flyout) return 4651;
    owner.over(owner,YES);
    [v stripHover:RSEHoverTimer key:0 timer:bar.hover.generation];
    RSFLookStrip *picker = v.currentFinishPicker;
    if (!picker || picker.subviews.count != RSFCount || !picker.overPanel || !picker.lookWheel ||
        !NSContainsRect(v.bounds,picker.frame) || NSIntersectsRect(bar.frame,picker.frame) ||
        NSIntersectsRect(bar.selectionStrip.frame,picker.frame)) return 4652;
    owner.over(owner,NO);
    picker.overPanel(YES);
    [v stripHover:RSEHoverTimer key:0 timer:bar.hover.generation];
    if (v.currentFinishPicker != picker) return 4653;
    for (uint32_t i=0; i<RSFCount; ++i) {
        RSFLookButton *button = (RSFLookButton *)picker.subviews[i];
        if (![button isKindOfClass:RSFLookButton.class] || !button.tile || !button.over ||
            button.selectedTool != (i==0) || !button.title.length || button.look != i ||
            !NSContainsRect(picker.bounds,button.frame)) return 4654;
    }
    RSFLookButton *round = (RSFLookButton *)picker.subviews[1];
    RSFLookButton *card = (RSFLookButton *)picker.subviews[2];
    round.over(round,YES);
    card.over(card,YES);
    round.over(round,NO);
    if (!rsfEqual(v.shownFinishStyle,card.sample) || !rsfEnabled(v.shownFinishStyle) ||
        rsfEnabled(v.finishStyle) || v.history.count || v.finishLook) return 4655;
    // The undecorated output still has the exact crop dimensions during hover.
    id plain = rseFinalPixels((__bridge CGImageRef)source,v.selection,v.marks,nil,nil,v.finishStyle,RSESave);
    if (!plain || CGImageGetWidth((__bridge CGImageRef)plain) != NSWidth(v.selection) ||
        CGImageGetHeight((__bridge CGImageRef)plain) != NSHeight(v.selection)) return 4656;
    card.over(card,NO);
    if (rsfEnabled(v.shownFinishStyle) || v.history.count) return 4657;
    if (![card sendAction:card.action to:card.target] || bar.flyout || v.finishLook != 2 ||
        !rsfEqual(v.finishStyle,card.sample) || v.history.count != 1) return 4658;
    if (!NSEqualRects([v finishAnchor:root()],before)) return 4659;
    [v invoke:RSEUndo];
    if (v.finishLook != 0 || rsfEnabled(v.finishStyle) || v.history.count) return 4660;
    [v invoke:RSERedo];
    if (v.finishLook != 2 || !rsfEqual(v.finishStyle,card.sample)) return 4661;

    [v pressStripButton:root()];
    RSFLookStrip *again = v.currentFinishPicker;
    if (!again || again == picker) return 4662;
    [v chooseFinishTile:round];
    if (v.currentFinishPicker != again || v.finishLook != 2) return 4663;
    [v keyDown:rseSmokeReturn(124,0,NO)];
    if (again.inspected.look != 3 || v.finishLook != 2 || v.history.count != 1) return 4664;
    [v keyDown:rseSmokeReturn(36,0,NO)];
    if (bar.flyout || v.finishLook != 3 || v.history.count != 2) return 4665;
    [v pressStripButton:root()];
    RSFLookStrip *wheelPicker = v.currentFinishPicker;
    if (!wheelPicker) return 4676;
    [v wheelFinish:-7 precise:YES time:1];
    if (v.finishLook != 3 || v.history.count != 2) return 4666;
    [v wheelFinish:-7 precise:YES time:1.1];
    if (v.finishLook != 4 || v.history.count != 3) return 4667;
    [v layoutSubtreeIfNeeded];
    if (v.currentFinishPicker != wheelPicker ||
        !((RSFLookButton *)wheelPicker.subviews[4]).selectedTool) return 4677;
    [v wheelFinish:-10 precise:NO time:1.2];
    if (v.finishLook != 4 || v.history.count != 3) return 4668;
    [v wheelFinish:9 precise:NO time:1.3];
    [bar dismiss];
    if (v.finishLook || rsfEnabled(v.finishStyle) || v.history.count != 4) return 4669;
    [v pressStripButton:root()];
    picker = v.currentFinishPicker;
    if (!picker) return 4670;
    RSFLookButton *old = (RSFLookButton *)picker.subviews[2];
    old.over(old,YES);
    v.selection = NSInsetRect(v.selection,2,2);
    [v chooseFinishTile:old];
    if (rsfEnabled(v.shownFinishStyle) || v.history.count != 4) return 4671;
    [v setFrameSize:NSMakeSize(360,500)];
    owner = root();
    if (bar.flyout || !NSContainsRect(v.bounds,bar.selectionStrip.frame) || !owner.enabled) return 4672;
    [v pressStripButton:owner];
    if (!v.currentFinishPicker) return 4673;
    [v keyDown:rseSmokeReturn(53,0,NO)];
    if (bar.flyout || v.history.count != 4 || v.finishLook) return 4674;
    v.working = YES;
    [v wheelFinish:-1 precise:NO time:2];
    if (v.finishLook || v.history.count != 4) return 4675;
    puts("The appearance picker previewed without exporting, applied the chosen look and preserved undo and wheel bounds.");
    return 0;
}
