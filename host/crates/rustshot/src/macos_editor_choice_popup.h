#pragma once

// The native menu is also the command model for keyboard shortcuts and
// short windows. Keep its validation, preset handling and undo path.
- (NSMenu *)propertyChoices:(NSInteger)tag {
    if (tag == RSEBarBlend || tag == RSEBarStroke)
        return [self highlighterMenu:tag == RSEBarStroke];
    NSMenu *source;
    NSArray<NSNumber *> *keys;
    if (tag == RSEArrowStyle || tag == RSEBarArrowPreset) {
        if (!self.canStyleLines || (tag == RSEBarArrowPreset && !self.canStyleArrows)) return nil;
        source = self.arrowMenu;
        keys = tag == RSEArrowStyle ? @[@(RSEASolid),@(RSEADashed)] :
            @[@(RSEALine),@(RSEASingle),@(RSEADouble),@(RSEAFilled),@(RSEAFilledDouble),@(RSEADart)];
    } else if (tag == RSEBarFillChoice) {
        source = self.figureMenu;
        keys = @[@(RSEOutline),@(RSEFilled)];
    } else return nil;
    NSMenu *choices = [NSMenu new];
    choices.autoenablesItems = NO;
    for (NSNumber *key in keys) {
        NSMenuItem *entry = [source itemWithTag:key.integerValue];
        if (!entry) return nil;
        [source removeItem:entry];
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
    if (!panel || (panel.propertyKind != RSEPopupChoice && panel.propertyKind != RSEPopupArrow) || row.superview != panel ||
        ![row isKindOfClass:RSEChoiceRow.class] || row.target != self) return;
    NSInteger owner = bar.flyoutOwner.tag;
    BOOL valid = [self currentPropertyPopup:panel] && row.enabled && !row.hidden &&
        [[row.cell representedObject] isEqual:self.propertyChoiceState];
    NSMenu *menu = valid ? [self propertyChoices:owner] : nil;
    NSMenuItem *entry = [menu itemWithTag:row.tag];
    [bar dismiss];
    if (!entry.enabled || entry.target != self || menu.numberOfItems != (owner == RSEBarArrowPreset ? 6 : 2)) return;
    if (owner == RSEBarFillChoice) [self chooseFigure:entry];
    else if (owner == RSEArrowStyle || owner == RSEBarArrowPreset) [self chooseArrow:entry];
    else [self chooseHighlighterBlend:entry];
}

- (void)showPropertyChoices:(RSEBarButton *)anchor {
    if (self.captureBar.properties.hidden || anchor.superview != self.captureBar.properties ||
        ![[anchor.cell representedObject] isEqual:self.annotationContext]) return;
    NSMenu *menu = [self propertyChoices:anchor.tag];
    BOOL arrows = anchor.tag == RSEBarArrowPreset;
    if (menu.numberOfItems != (arrows ? 6 : 2)) return;
    uint32_t kind = arrows ? RSEPopupArrow : RSEPopupChoice;
    RSEStrip *popup = [self propertyPopupFor:anchor kind:kind];
    if (!popup) {
        if (self.window) [menu popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:anchor];
        return;
    }
    NSArray *state = self.propertyChoiceState;
    for (uint32_t i=0;i<menu.numberOfItems;i++) {
        NSMenuItem *entry = [menu itemAtIndex:i];
        float rect[8];
        if (!rustshot_property_choice_row(kind,i,rect)) return;
        RSEChoiceRow *row = [[RSEChoiceRow alloc] initWithFrame:NSMakeRect(rect[0],rect[1],rect[2],rect[3])];
        row.iconX = rect[4];
        row.iconWidth = arrows ? 30 : rect[7];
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
        if (arrows) {
            row.title = entry.title;
            row.image = rseArrowPreview(entry.tag);
        } else if (anchor.tag == RSEBarFillChoice) {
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
    if ((popup.propertyKind != RSEPopupChoice && popup.propertyKind != RSEPopupArrow) ||
        (event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagOption|NSEventModifierFlagControl)) ||
        (self.window && self.window.firstResponder != self)) return NO;
    NSArray<RSEChoiceRow *> *rows = (NSArray *)popup.subviews;
    NSInteger count = rows.count;
    if (count != (popup.propertyKind == RSEPopupArrow ? 6 : 2)) return NO;
    RSEChoiceRow *active = nil;
    for (RSEChoiceRow *row in rows) {
        if (row.keyboardFocus) { active = row; break; }
        if (row.selectedTool) active = row;
    }
    switch (event.keyCode) {
        case 125: case 126: {
            NSInteger step = event.keyCode == 125 ? 1 : -1;
            NSInteger index = active ? (NSInteger)[rows indexOfObjectIdenticalTo:active] : step > 0 ? -1 : 0;
            for (NSInteger i=0;i<count;i++) {
                index = (index + step + count) % count;
                if (rows[index].enabled) break;
            }
            for (RSEChoiceRow *row in rows) {
                row.keyboardFocus = row.enabled && row == rows[index];
                row.needsDisplay = YES;
            }
            return YES;
        }
        case 36: case 76: case 49:
            if (!event.isARepeat && active.enabled) [self applyPropertyChoice:active];
            return YES;
        default: return NO;
    }
}
