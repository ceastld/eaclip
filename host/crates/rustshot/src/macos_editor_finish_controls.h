#pragma once
// Part of RSECanvas. Unusual selections and parked stitch results keep
// their existing confirmation path and full preview sheet.
- (BOOL)canPickFinish {
    RSEStrip *bar = self.captureBar;
    RSEWindow *owner = [self.window isKindOfClass:RSEWindow.class] ? (RSEWindow *)self.window : nil;
    return self.overlay && self.source && bar && !bar.hidden && !bar.legacy && !bar.moving &&
        !self.shape && !self.regionAction && !self.shortcutHelp && self.canUseViewCommands &&
        !NSIsEmptyRect(self.selection) && NSContainsRect(self.full,self.selection) &&
        [self commandForTag:RSEFinish].enabled && !owner.parked.hasResultEdits;
}
- (NSArray *)finishAnchorContext {
    return @[[NSValue valueWithRect:self.selection],
             [NSValue valueWithPointer:(__bridge const void *)self.source],(id)self.shape ?: NSNull.null];
}
- (NSArray *)finishContext {
    return @[self.annotationContext,@(self.finishLook),
             [NSValue valueWithPointer:(__bridge const void *)self.source],
             [NSValue valueWithPointer:(__bridge const void *)self.marks],
             [NSValue valueWithPointer:(__bridge const void *)self.watermark]];
}
- (NSRect)finishAnchor:(NSButton *)button {
    return [button convertRect:button.bounds toView:self];
}
- (RSFLookStrip *)currentFinishPicker {
    RSEStrip *bar = self.captureBar;
    if (![bar.flyout isKindOfClass:RSFLookStrip.class]) return nil;
    RSFLookStrip *picker = (RSFLookStrip *)bar.flyout;
    NSButton *owner = bar.flyoutOwner;
    if (owner.tag != RSEFinish || !owner.enabled || owner.hidden || bar.selectionStrip.hidden ||
        owner.superview != bar.selectionStrip || picker.superview != self || !self.canPickFinish ||
        ![picker.context isEqual:self.finishContext] ||
        !NSEqualRects([self finishAnchor:owner],picker.rootFrame)) return nil;
    return picker;
}
- (RSFStyle)shownFinishStyle {
    RSFLookButton *hover = self.currentFinishPicker.inspected;
    return hover ? hover.sample : self.finishStyle;
}
- (void)inspectFinish:(RSFLookButton *)tile entered:(BOOL)entered {
    RSFLookStrip *picker = self.currentFinishPicker;
    if (!picker || tile.superview != picker || !tile.enabled ||
        (!entered && picker.inspected != tile)) return;
    picker.inspected.inspecting = NO;
    picker.inspected.needsDisplay = YES;
    picker.inspected = entered ? tile : nil;
    tile.inspecting = entered;
    tile.needsDisplay = YES;
    self.needsDisplay = YES;
}
- (void)chooseFinishTile:(RSFLookButton *)tile {
    RSFLookStrip *picker = self.currentFinishPicker;
    if (!picker || !tile.enabled || tile.superview != picker || tile.look >= RSFCount ||
        tile.look >= picker.subviews.count || tile != picker.subviews[tile.look]) return;
    [self.captureBar dismiss];
    self.finishWheelContext = nil;
    [self commitFinish:tile.sample look:tile.look];
}
- (BOOL)routeFinishKey:(NSEvent *)event {
    RSFLookStrip *picker = self.currentFinishPicker;
    if (!picker || event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagOption|NSEventModifierFlagControl) ||
        (self.window && self.window.firstResponder != self)) return NO;
    NSInteger index = picker.inspected ? picker.inspected.look : self.finishLook;
    switch (event.keyCode) {
        case 123: case 126: index = (index + RSFCount - 1) % RSFCount; break;
        case 124: case 125: index = (index + 1) % RSFCount; break;
        case 36: case 76: case 49:
            if (!event.isARepeat) [self chooseFinishTile:(RSFLookButton *)picker.subviews[index]];
            return YES;
        default: return NO;
    }
    [self inspectFinish:(RSFLookButton *)picker.subviews[index] entered:YES];
    return YES;
}
- (void)wheelFinish:(CGFloat)delta precise:(BOOL)precise time:(NSTimeInterval)time {
    if (!self.canPickFinish || !isfinite(delta) || !isfinite(time) || !delta) return;
    if (![self.finishWheelContext isEqual:self.finishContext] ||
        time < self.finishWheelTime || time-self.finishWheelTime > .5) self.finishRemainder = 0;
    self.finishWheelTime = time;
    float remainder = self.finishRemainder;
    uint32_t next = rustshot_finish_wheel(self.finishLook,&remainder,precise ? delta/14. : delta);
    self.finishRemainder = remainder;
    if (next < RSFCount) {
        RSFLookStrip *picker = self.currentFinishPicker;
        if (picker.inspected) [self inspectFinish:picker.inspected entered:NO];
        if (next != self.finishLook) {
            [self commitFinish:rsfSavedLook(next) look:next];
            if (picker && picker == self.captureBar.flyout) {
                picker.context = self.finishContext;
                for (RSFLookButton *tile in picker.subviews) {
                    tile.selectedTool = tile.look == next;
                    tile.needsDisplay = YES;
                }
            }
        }
    }
    self.finishWheelContext = self.finishContext;
}
- (void)finishWheelEvent:(NSEvent *)event {
    if (event.momentumPhase || event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|
            NSEventModifierFlagOption|NSEventModifierFlagShift)) return;
    if (event.phase & (NSEventPhaseBegan|NSEventPhaseCancelled)) self.finishWheelContext = nil;
    if (event.phase & NSEventPhaseCancelled) return;
    RSEStrip *bar = self.captureBar;
    NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    if (bar.flyout) {
        if (!self.currentFinishPicker) return;
        if (NSPointInRect(point,bar.flyout.frame)) {
            [self wheelFinish:event.scrollingDeltaY precise:event.hasPreciseScrollingDeltas time:event.timestamp];
            return;
        }
    }
    if (bar.selectionStrip.hidden) return;
    NSButton *root = (NSButton *)[bar.selectionStrip viewWithTag:RSEFinish];
    NSButton *tune = (NSButton *)[bar.selectionStrip viewWithTag:RSEBarStyle];
    if (!root || !tune || ![[root.cell representedObject] isEqual:self.finishAnchorContext] ||
        ![[tune.cell representedObject] isEqual:self.finishAnchorContext] ||
        !NSPointInRect([self convertPoint:point toView:bar.selectionStrip],
                                        NSUnionRect(root.frame,tune.frame))) return;
    [self wheelFinish:event.scrollingDeltaY precise:event.hasPreciseScrollingDeltas time:event.timestamp];
}

- (BOOL)openFinishPicker {
    RSEStrip *bar = self.captureBar;
    RSFLookButton *owner = (RSFLookButton *)[bar.selectionStrip viewWithTag:RSEFinish];
    if (![owner isKindOfClass:RSFLookButton.class] || !self.canPickFinish || !owner.enabled ||
        owner.hidden || bar.selectionStrip.hidden || ![[owner.cell representedObject] isEqual:self.finishAnchorContext])
        return NO;
    NSRect box = bar.selectionStrip.frame, avoid = bar.frame, anchor = [self finishAnchor:owner];
    RSFBarLayout layout = self.finishPlacement;
    RSFRect panelRect = layout.panel;
    BOOL above = layout.above != 0;
    NSRect frame = NSMakeRect(panelRect.x,panelRect.y-(above ? 0 : 8),panelRect.width,panelRect.height+8);
    if (NSIsEmptyRect(frame) || !NSContainsRect(self.bounds,frame)) return NO;
    if (NSIntersectsRect(frame,box) || NSIntersectsRect(frame,avoid)) return NO;
    RSFLookStrip *picker = [[RSFLookStrip alloc] initWithFrame:frame];
    picker.tipX = layout.tipX;
    picker.above = above;
    picker.context = self.finishContext;
    picker.rootFrame = anchor;
    __weak RSECanvas *weak = self;
    __weak RSFLookStrip *panel = picker;
    picker.overPanel = ^(BOOL over) {
        RSECanvas *view = weak;
        if (panel && view.captureBar.flyout == panel)
            [view stripHover:over ? RSEHoverPanelIn : RSEHoverPanelOut key:RSEFinish+1 timer:0];
    };
    picker.lookWheel = ^(NSEvent *event) {
        if (panel && weak.currentFinishPicker == panel) [weak finishWheelEvent:event];
    };
    NSArray *names = rsfLookTitles();
    for (uint32_t i=0;i<RSFCount;++i) {
        RSFLookButton *tile = [[RSFLookButton alloc] initWithFrame:NSMakeRect(5+i*35,above ? 5 : 13,32,32)];
        tile.look = i;
        tile.tile = tile.compact = YES;
        tile.bordered = NO;
        tile.refusesFirstResponder = YES;
        tile.selectedTool = i == self.finishLook;
        tile.sample = tile.selectedTool && i ? self.finishStyle : rsfSavedLook(i);
        tile.title = tile.accessibilityLabel = tile.toolTip = names[i];
        tile.target = self;
        tile.action = @selector(chooseFinishTile:);
        tile.over = ^(NSButton *sender, BOOL over) { [weak inspectFinish:(RSFLookButton *)sender entered:over]; };
        [picker addSubview:tile];
    }
    bar.flyout = picker;
    bar.flyoutOwner = owner;
    owner.selectedTool = YES;
    owner.needsDisplay = YES;
    [bar syncPropertiesVisibility];
    [self addSubview:picker];
    return YES;
}
- (void)configureFinishTrigger:(RSFLookButton *)item {
    item.look = self.finishLook;
    item.sample = self.finishStyle;
    item.title = rsfLookTitles()[item.look];
    item.accessibilityLabel = [NSString stringWithFormat:rseBarText(@"外观 · %@",@"Appearance · %@"),item.title];
    [item.cell setRepresentedObject:self.finishAnchorContext];
    if (self.canPickFinish) {
        item.toolTip = [item.accessibilityLabel stringByAppendingString:
            rseBarText(@" · 悬停或单击选择，滚轮切换",@" · Hover or click to choose, scroll to switch")];
    }
    __weak RSECanvas *weak = self;
    item.over = ^(NSButton *sender, BOOL entered) {
        RSECanvas *view = weak;
        if (sender.superview != view.captureBar.selectionStrip || (entered && !view.canPickFinish)) return;
        [view stripHover:entered ? RSEHoverEnter : RSEHoverExit key:rseHoverKey(sender) timer:0];
    };
}
