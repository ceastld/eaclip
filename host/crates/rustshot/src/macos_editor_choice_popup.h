#pragma once

// The native menu is also the command model for keyboard shortcuts and
// short windows. Keep its validation, preset handling and undo path.
- (NSMenu *)propertyChoices:(NSInteger)tag {
    if (tag == RSEBarBlend || tag == RSEBarStroke)
        return [self highlighterMenu:tag == RSEBarStroke];
    if (tag == RSEArrowStyle && !self.canStyleArrows) return self.arrowMenu;
    if (tag != RSEBarFillChoice) return nil;
    NSMenu *shapes = self.figureMenu;
    NSMenu *choices = [NSMenu new];
    choices.autoenablesItems = NO;
    for (NSNumber *key in @[@(RSEOutline),@(RSEFilled)]) {
        NSMenuItem *entry = [shapes itemWithTag:key.integerValue];
        if (!entry) return nil;
        [shapes removeItem:entry];
        [choices addItem:entry];
    }
    return choices;
}

- (NSArray *)propertyChoiceState {
    // Switching defaults can leave the editing revision unchanged.
    return @[[NSValue valueWithPointer:(__bridge const void *)self.source],
             [NSValue valueWithPointer:(__bridge const void *)self.marks],
             [self.toolPresets style:self.tool] ?: NSNull.null,
             @(self.dashed),@(self.figureFilled),@(self.arrowKind)];
}

- (void)applyPropertyChoice:(RSEChoiceRow *)row {
    RSEStrip *bar = self.captureBar, *panel = bar.flyout;
    if (!panel || panel.propertyKind != RSEPopupChoice || row.superview != panel ||
        ![row isKindOfClass:RSEChoiceRow.class] || row.target != self) return;
    NSInteger owner = bar.flyoutOwner.tag;
    BOOL valid = [self currentPropertyPopup:panel] && row.enabled && !row.hidden &&
        [[row.cell representedObject] isEqual:self.propertyChoiceState];
    NSMenu *menu = valid ? [self propertyChoices:owner] : nil;
    NSMenuItem *entry = [menu itemWithTag:row.tag];
    [bar dismiss];
    if (!entry.enabled || entry.target != self || menu.numberOfItems != 2) return;
    if (owner == RSEBarFillChoice) [self chooseFigure:entry];
    else if (owner == RSEArrowStyle) [self chooseArrow:entry];
    else [self chooseHighlighterBlend:entry];
}

- (void)showPropertyChoices:(RSEBarButton *)anchor {
    if (self.captureBar.properties.hidden || anchor.superview != self.captureBar.properties ||
        ![[anchor.cell representedObject] isEqual:self.annotationContext]) return;
    NSMenu *menu = [self propertyChoices:anchor.tag];
    if (menu.numberOfItems != 2) return;
    RSEStrip *popup = [self propertyPopupFor:anchor kind:RSEPopupChoice];
    if (!popup) {
        if (self.window) [menu popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:anchor];
        return;
    }
    NSArray *state = self.propertyChoiceState;
    for (uint32_t i=0;i<2;i++) {
        NSMenuItem *entry = [menu itemAtIndex:i];
        float rect[8];
        if (!rustshot_property_choice_row(i,rect)) return;
        RSEChoiceRow *row = [[RSEChoiceRow alloc] initWithFrame:NSMakeRect(rect[0],rect[1],rect[2],rect[3])];
        row.iconX = rect[4];
        row.labelX = rect[5];
        row.checkX = rect[6];
        row.glyphSize = rect[7];
        row.tag = entry.tag;
        row.bordered = NO;
        row.imagePosition = NSImageLeft;
        row.refusesFirstResponder = YES;
        row.compact = YES;
        row.enabled = entry.enabled;
        row.allowsMixedState = YES;
        row.state = entry.state;
        row.selectedTool = entry.state == NSControlStateValueOn;
        if (anchor.tag == RSEBarFillChoice) {
            row.title = i ? rseBarText(@"填充",@"Fill") : rseBarText(@"描边",@"Outline");
            row.image = rseSharedIcon(@(i ? RSEBarSolidShape : RSEBarOutlineShape));
        } else if (anchor.tag == RSEArrowStyle) {
            row.title = i ? rseBarText(@"虚线",@"Dashed") : rseBarText(@"实线",@"Solid");
            row.image = rseSharedIcon(@(i ? RSEBarLineDash : RSEBarLineSolid));
        } else {
            row.title = entry.title;
            row.image = rseSharedIcon(@(entry.tag)) ?: entry.image;
        }
        row.accessibilityLabel = row.title;
        row.toolTip = entry.toolTip ?: entry.title;
        row.target = self;
        row.action = @selector(applyPropertyChoice:);
        [row.cell setRepresentedObject:state];
        [popup addSubview:row];
    }
    [self showPropertyPopup:popup anchor:anchor];
}

- (BOOL)routePropertyChoiceKey:(NSEvent *)event {
    RSEStrip *popup = self.captureBar.flyout;
    if (popup.propertyKind != RSEPopupChoice || popup.subviews.count != 2 ||
        (event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagOption|NSEventModifierFlagControl)) ||
        (self.window && self.window.firstResponder != self)) return NO;
    RSEChoiceRow *first = (RSEChoiceRow *)popup.subviews.firstObject;
    RSEChoiceRow *last = (RSEChoiceRow *)popup.subviews.lastObject;
    RSEChoiceRow *active = first.keyboardFocus ? first : last.keyboardFocus ? last :
        first.selectedTool ? first : last.selectedTool ? last : nil;
    switch (event.keyCode) {
        case 125: case 126: {
            RSEChoiceRow *next = active ? (active == first ? last : first) : event.keyCode == 125 ? first : last;
            if (!next.enabled) next = next == first ? last : first;
            first.keyboardFocus = next == first && first.enabled;
            last.keyboardFocus = next == last && last.enabled;
            first.needsDisplay = last.needsDisplay = YES;
            return YES;
        }
        case 36: case 76: case 49:
            if (!event.isARepeat && active.enabled) [self applyPropertyChoice:active];
            return YES;
        default: return NO;
    }
}
