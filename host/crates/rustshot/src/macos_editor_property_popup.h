#pragma once
// The canvas owns one transient panel. The Rust placement code is shared
// with Windows. The visible property control, never a hidden toolbar proxy,
// provides its anchor and the snapshot the action must still match.
// Send the visible strip frames in canvas coordinates. Both renderers
// use Placement::popup for the anchor, edge insets, flip and side choice.
- (NSRect)propertyPopupFrame:(NSButton *)anchor kind:(uint32_t)kind {
    RSEStrip *bar = self.captureBar;
    NSRect p = bar.frame, a = bar.properties.frame;
    // Property buttons are direct children of the flipped strip. Use its
    // logical frame throughout, including during a window resize.
    if (anchor.superview != bar.properties || bar.properties.superview != self) return NSZeroRect;
    NSPoint center = NSMakePoint(NSMinX(a)+NSMidX(anchor.frame),NSMinY(a)+NSMidY(anchor.frame));
    float main[] = {p.origin.x,p.origin.y,p.size.width,p.size.height};
    float properties[] = {a.origin.x,a.origin.y,a.size.width,a.size.height};
    float out[4];
    if (!rustshot_property_popup(kind,NSWidth(self.bounds),NSHeight(self.bounds),self.overlay,
        main,properties,center.x,center.y,out)) return NSZeroRect;
    return NSMakeRect(out[0],out[1],out[2],out[3]);
}

- (BOOL)currentPropertyPopup:(RSEStrip *)popup {
    RSEStrip *bar = self.captureBar;
    NSButton *anchor = bar.flyoutOwner;
    return popup && bar.flyout == popup && popup.superview == self &&
        anchor.enabled && !anchor.hidden && anchor.superview == bar.properties &&
        !bar.hidden && !bar.legacy && !bar.moving && !self.shortcutHelp && self.canChangeAnnotations &&
        [popup.propertyContext isEqual:self.annotationContext] &&
        [popup.propertyContext isEqual:[anchor.cell representedObject]] &&
        NSEqualRects(popup.frame,[self propertyPopupFrame:anchor kind:popup.propertyKind]);
}

- (void)syncPropertyPopup {
    RSEStrip *bar = self.captureBar;
    if (bar.flyout.propertyContext && ![self currentPropertyPopup:bar.flyout]) [bar dismiss];
}

- (RSEStrip *)propertyPopupFor:(RSEBarButton *)anchor kind:(uint32_t)kind {
    RSEStrip *bar = self.captureBar;
    if (!bar || !anchor.enabled || anchor.hidden || anchor.superview != bar.properties ||
        bar.properties.hidden || bar.legacy || bar.moving || self.shortcutHelp ||
        !self.canChangeAnnotations || ![[anchor.cell representedObject] isEqual:self.annotationContext])
        return nil;
    NSRect frame = [self propertyPopupFrame:anchor kind:kind];
    if (NSIsEmptyRect(frame)) return nil;
    RSEStrip *popup = [[RSEStrip alloc] initWithFrame:frame];
    popup.propertyKind = kind;
    popup.propertyContext = [anchor.cell representedObject];
    return popup;
}

- (void)showPropertyPopup:(RSEStrip *)popup anchor:(RSEBarButton *)anchor {
    [self hideLoupe];
    RSEStrip *bar = self.captureBar;
    bar.flyout = popup;
    bar.flyoutOwner = anchor;
    anchor.selectedTool = YES;
    anchor.needsDisplay = YES;
    [self addSubview:popup];
    [bar syncPropertiesVisibility];
}

- (BOOL)configureInkOpacity:(RSEBarButton *)item {
    RSEParameterSpec spec = {0};
    BOOL mixed = NO;
    float seed = 0;
    item.enabled = [self parameterSpec:&spec value:&seed mixed:&mixed kind:RSEWheelOpacity] &&
        self.hasInkOpacity && self.effectTool != RSESpotlight;
    item.title = mixed ? @"—" : [NSString stringWithFormat:@"%.0f%%",seed];
    item.image = rseSharedIcon(@(RSEBarOpacity));
    item.accessibilityLabel = item.toolTip = [NSString stringWithFormat:@"%@ · %@",
        rseBarText(@"不透明度",@"Opacity"),mixed ? rseBarText(@"混合",@"Mixed") : item.title];
    return item.enabled;
}

- (void)showColourPopup:(RSEBarButton *)anchor {
    if (!self.allowsCustomColour) return;
    // The collapsed color button exposes the same editor as the inline
    // percentage field. A highlighter rectangle already shows the percentage.
    BOOL collapse = self.hasInkOpacity && ![self visibleCommand:RSEBarOpacity] &&
        ![self weightShowsOpacity] && self.effectTool != RSESpotlight;
    RSEStrip *popup = [self propertyPopupFor:anchor kind:collapse ? RSEPopupColourOpacity : RSEPopupColour];
    if (!popup && collapse) popup = [self propertyPopupFor:anchor kind:RSEPopupColour];
    if (!popup) { [self editColour]; return; }
    if ([self fillColourPopup:popup]) [self showPropertyPopup:popup anchor:anchor];
}

- (BOOL)presentParameter:(RSEParameterForm *)form kind:(uint32_t)kind {
    NSInteger tag = kind == RSEWheelRadius ? RSEUniformRadius :
        kind != RSEWheelOpacity ? RSEWeight :
        self.effectTool == RSESpotlight ? RSEEffect :
        [self visibleCommand:RSEBarOpacity] ? RSEBarOpacity : RSEColour;
    [self.captureBar dismiss];
    RSEBarButton *anchor = (RSEBarButton *)[self visibleCommand:tag];
    RSEStrip *popup = [self propertyPopupFor:anchor kind:RSEPopupNumber];
    if (!popup || !NSEqualSizes(popup.bounds.size,form.frame.size)) return NO;
    BOOL (^commit)(RSEParameterForm *) = [self parameterCommitFor:kind];
    __weak RSECanvas *weak = self;
    __weak RSEStrip *panel = popup;
    form.completion = ^(RSEParameterForm *sender, BOOL apply) {
        RSECanvas *view = weak;
        RSEStrip *shown = panel;
        if (!shown || view.captureBar.flyout != shown || sender.superview != shown) return;
        BOOL valid = apply && [view currentPropertyPopup:shown];
        [view.captureBar dismiss];
        if (valid && !commit(sender))
            view.hint.stringValue = rseBarText(@"未应用。请检查选区、标注边界和遮盖区域。",
                @"Not applied. Check the selection, mark bounds and protected areas.");
    };
    [popup addSubview:form];
    [self showPropertyPopup:popup anchor:anchor];
    if (self.window) {
        [self.window makeFirstResponder:form.value];
        [form.value selectText:nil];
    }
    return YES;
}
