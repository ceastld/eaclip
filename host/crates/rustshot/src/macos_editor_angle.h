#pragma once
// RSECanvas implementation. Route every command through the canvas's regular
// rotation transaction, so bounds, group membership and undo stay identical.
- (BOOL)canOpenAngle {
    return self.canChangeAnnotations && self.canEditObjects && !self.rotating &&
        !self.shortcutHelp && self.picks.count && rseCanTurn(self);
}

- (NSInteger)stripAngle {
    // Like selected_annotation() on Windows, the primary member supplies
    // the displayed angle. Presets turn every member by the same delta.
    return self.picked.rotation;
}

- (NSString *)stripAngleTitle {
    return [NSString stringWithFormat:@"%ld°",(long)self.stripAngle];
}

- (void)applyAngleButton:(RSEAngleButton *)button {
    RSEStrip *bar = self.captureBar;
    NSButton *anchor = bar.flyoutOwner;
    NSInteger index = button.tag-RSEBarAngleFirst;
    if (!bar.flyout || anchor.tag != RSEBarAngle || button.superview != bar.flyout ||
        button.target != self || index < 0 || index >= 8) return;
    BOOL valid = button.enabled && anchor.enabled && anchor.superview == bar.properties &&
        !bar.hidden && !bar.moving && !bar.legacy && bar.flyout.superview == self &&
        self.canOpenAngle && [[button.cell representedObject] isEqual:self.annotationContext] &&
        [[anchor.cell representedObject] isEqual:[button.cell representedObject]];
    [bar dismiss];
    if (!valid) return;
    const NSInteger degrees[] = {-90,-45,0,45,90,-15,15,90};
    BOOL reset = index == 2;
    NSInteger delta = degrees[index] - (index < 5 ? self.stripAngle : 0);
    if (reset || delta) [self applyRotationDelta:delta reset:reset];
}

// Match ToolbarLayout::popup. Anchor the 236 x 170 panel outside the two
// strips, flip if necessary, then try the sides. Keep the image editor's
// title and footer accessible. Short windows can omit the explanatory hint.
- (NSRect)anglePopupFrame:(NSButton *)anchor {
    RSEStrip *bar = self.captureBar;
    NSRect primary = bar.frame, property = bar.properties.frame;
    NSRect both = NSUnionRect(primary,property);
    NSRect area = NSInsetRect(self.bounds,12,12);
    if (!self.overlay) { area.origin.y += 52; area.size.height -= 84; }
    CGFloat width = 236, height = 170;
    if (NSWidth(area) < width || NSHeight(area) < 118) return NSZeroRect;
    NSPoint point = [anchor convertPoint:NSMakePoint(NSMidX(anchor.bounds),NSMidY(anchor.bounds)) toView:self];
    CGFloat x = MAX(NSMinX(area),MIN(NSMaxX(area)-width,round(point.x)-16));
    CGFloat before = NSMinY(both)-8-NSMinY(area);
    CGFloat after = NSMaxY(area)-NSMaxY(both)-8;
    BOOL above = NSMinY(property) < NSMinY(primary);
    if (MAX(before,after) < height) {
        CGFloat left = NSMinX(both)-8-width, right = NSMaxX(both)+8;
        if (left >= NSMinX(area) || right+width <= NSMaxX(area)) {
            height = MIN(height,NSHeight(area));
            CGFloat y = MAX(NSMinY(area),MIN(NSMaxY(area)-height,NSMinY(property)));
            return NSMakeRect(left >= NSMinX(area) ? left : right,y,width,height);
        }
        height = MAX(before,after) >= 118 ? MIN(height,MAX(before,after)) : 118;
    }
    if (above && before < height && after >= height) above = NO;
    else if (!above && after < height && before >= height) above = YES;
    CGFloat y = above ? NSMinY(both)-8-height : NSMaxY(both)+8;
    if (MAX(before,after) < height) {
        // If it must overlap, prefer covering the main bar over hiding
        // the angle field. Escape and the same field both dismiss it.
        y = NSMinY(property)-8-height >= NSMinY(area) ? NSMinY(property)-8-height : NSMaxY(property)+8;
    }
    return NSMakeRect(x,MAX(NSMinY(area),MIN(NSMaxY(area)-height,y)),width,height);
}

- (void)syncAnglePopup {
    RSEStrip *bar = self.captureBar;
    if (bar.flyoutOwner.tag == RSEBarAngle && (bar.flyoutOwner.superview != bar.properties ||
        !NSEqualRects(bar.flyout.frame,[self anglePopupFrame:bar.flyoutOwner]))) [bar dismiss];
}

- (void)toggleAnglePopup:(RSEBarButton *)anchor {
    RSEStrip *bar = self.captureBar;
    BOOL close = bar.flyoutOwner == anchor;
    [bar dismiss];
    if (close || !anchor.enabled || anchor.superview != bar.properties || bar.properties.hidden ||
        bar.legacy || bar.moving || !self.canOpenAngle ||
        ![[anchor.cell representedObject] isEqual:self.annotationContext]) return;
    NSRect frame = [self anglePopupFrame:anchor];
    if (NSIsEmptyRect(frame)) return;
    [self hideLoupe];
    RSEStrip *popup = [[RSEStrip alloc] initWithFrame:frame];
    BOOL multi = self.picks.count > 1;
    NSTextField *title = [NSTextField labelWithString:multi ?
        rseBarText(@"主项角度",@"Primary angle") : rseBarText(@"角度",@"Angle")];
    title.frame = NSMakeRect(12,16,145,20);
    title.font = [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold];
    title.textColor = rseBarColour(self,RSEForeground);
    [popup addSubview:title];
    NSTextField *current = [NSTextField labelWithString:self.stripAngleTitle];
    current.frame = NSMakeRect(157,16,67,20);
    current.font = [NSFont monospacedDigitSystemFontOfSize:13 weight:NSFontWeightRegular];
    current.alignment = NSTextAlignmentRight;
    current.textColor = title.textColor;
    [popup addSubview:current];

    NSArray *labels = @[@"-90°",@"-45°",@"0°",@"45°",@"90°",@"15°",@"15°",@"90°"];
    NSArray *actions = @[rseBarText(@"向左旋转 15°    ⌥[",@"Rotate left 15°    ⌥["),
                         rseBarText(@"向右旋转 15°    ⌥]",@"Rotate right 15°    ⌥]"),
                         rseBarText(@"向右旋转 90°",@"Rotate right 90°")];
    BOOL compact = NSHeight(frame) < 156;
    for (NSInteger i=0; i<8; ++i) {
        BOOL absolute = i < 5;
        CGFloat cell = absolute ? 39.2 : 68;
        CGFloat x = 12 + (absolute ? i : i-5)*(cell+4);
        CGFloat y = (compact ? 42 : 48) + (absolute ? 0 : (compact ? 34 : 38));
        RSEAngleButton *entry = [[RSEAngleButton alloc] initWithFrame:
            NSMakeRect(round(x),y,round(x+cell)-round(x),28)];
        entry.tag = RSEBarAngleFirst+i;
        entry.target = self;
        entry.action = @selector(applyAngleButton:);
        entry.bordered = NO;
        entry.refusesFirstResponder = YES;
        entry.compact = YES;
        entry.title = labels[i];
        entry.image = rseSharedIcon(@(entry.tag));
        entry.selectedTool = absolute && [entry.title isEqual:current.stringValue];
        entry.state = entry.selectedTool ? NSControlStateValueOn : NSControlStateValueOff;
        [entry.cell setRepresentedObject:[anchor.cell representedObject]];
        NSString *description = !absolute ? actions[i-5] : i == 2 ?
            rseBarText(@"旋转复位    ⌥0",@"Reset rotation    ⌥0") :
            [NSString stringWithFormat:multi ? rseBarText(@"整体旋转到主项为 %@",@"Rotate selection to primary angle %@") :
                rseBarText(@"设为 %@",@"Set angle to %@"),entry.title];
        entry.accessibilityLabel = entry.toolTip = description;
        [popup addSubview:entry];
    }
    if (!compact) {
        NSString *tip = multi ?
            rseBarText(@"按主项角度整体旋转，0° 将所有选中标注复位。",
                       @"Presets use the primary angle. 0° resets all selected angles.") :
            rseBarText(@"拖动画布上的旋转柄，按住 Shift 吸附 15°。",
                       @"Drag the rotate handle on canvas. Hold Shift to snap to 15°.");
        NSTextField *hint = [NSTextField wrappingLabelWithString:tip];
        hint.frame = NSMakeRect(12,122,212,NSHeight(frame)-128);
        hint.maximumNumberOfLines = 2;
        hint.font = [NSFont systemFontOfSize:11.5];
        hint.textColor = rseBarColour(self,RSEMuted);
        [popup addSubview:hint];
    }
    bar.flyout = popup;
    bar.flyoutOwner = anchor;
    anchor.selectedTool = YES;
    anchor.needsDisplay = YES;
    [self addSubview:popup];
    [bar syncPropertiesVisibility];
}

#ifdef RUSTSHOT_SMOKE
// The host supplies a configured offscreen editor and synthetic source.
// Send actual property and preset button actions. No sheet, window or
// system pasteboard is used.
- (int)smokeAnglePanel {
    NSNumber *language = rseTestToolbarChinese;
    @try {
        RSEMark *box = [RSEMark new];
        box.tool = RSEBox;
        box.start = NSMakePoint(42,48);
        box.end = NSMakePoint(72,66);
        box.weight = 2;
        box.colour = NSColor.blackColor;
        self.selection = self.full;
        self.tool = RSEEdit;
        self.marks = @[box];
        self.picks = self.marks;
        RSEStrip *bar = self.captureBar;
        NSButton *(^field)(void) = ^NSButton *{
            [self refresh];
            [self layoutSubtreeIfNeeded];
            return [self visibleCommand:RSEBarAngle];
        };
        BOOL (^press)(NSButton *) = ^BOOL(NSButton *b) {
            return b.enabled && [b sendAction:b.action to:b.target];
        };
        RSEAngleButton *(^choice)(NSInteger) = ^RSEAngleButton *(NSInteger i) {
            return (RSEAngleButton *)[bar.flyout viewWithTag:RSEBarAngleFirst+i];
        };
        BOOL (^choose)(NSInteger) = ^BOOL(NSInteger i) {
            return press(field()) && press(choice(i)) && !bar.flyout;
        };
        for (NSNumber *zh in @[@NO,@YES]) {
            rseTestToolbarChinese = zh;
            NSButton *anchor = field();
            if (![anchor isKindOfClass:RSEAngleButton.class] || !anchor.image ||
                ![anchor.title isEqual:@"0°"] || ![anchor.toolTip containsString:zh.boolValue ? @"角度" : @"Angle"] ||
                !NSContainsRect(bar.properties.bounds,anchor.frame) || NSHeight(anchor.frame) != 28 ||
                ![self visibleCommand:RSEObjects] || !press(anchor)) return 3830;
            if (!bar.flyout || !NSContainsRect(self.bounds,bar.flyout.frame) ||
                !NSEqualSizes(bar.flyout.frame.size,NSMakeSize(236,170)) ||
                NSIntersectsRect(bar.flyout.frame,bar.frame) || NSIntersectsRect(bar.flyout.frame,bar.properties.frame) ||
                bar.flyoutOwner != anchor || !((RSEAngleButton *)anchor).selectedTool ||
                !choice(2).selectedTool || !choice(5).image || !choice(6).image) return 3831;
            for (NSInteger i=0; i<8; ++i) {
                RSEAngleButton *entry = choice(i);
                if (!entry.enabled || !entry.accessibilityLabel.length ||
                    !NSContainsRect(bar.flyout.bounds,entry.frame)) return 3832;
                for (NSInteger j=0; j<i; ++j)
                    if (NSIntersectsRect(entry.frame,choice(j).frame)) return 3833;
            }
            if (!press(anchor) || bar.flyout || ((RSEAngleButton *)anchor).selectedTool) return 3834;
        }
        NSUInteger count = self.history.count;
        const NSInteger order[] = {1,4,0,3,5,6,7,2};
        const NSInteger expected[] = {-45,90,-90,45,30,45,135,0};
        for (NSUInteger i=0; i<8; ++i) {
            if (!choose(order[i]) || self.picked.rotation != expected[i] ||
                self.history.count != count+i+1 ||
                ![field().title isEqual:[NSString stringWithFormat:@"%ld°",(long)expected[i]]]) return 3835+(int)i;
        }
        [self invoke:RSEUndo];
        if (self.picked.rotation != 135) return 3843;
        [self invoke:RSERedo];
        if (self.picked.rotation) return 3844;
        count = self.history.count;
        if (!press(field())) return 3845;
        RSEAngleButton *old = choice(3);
        self.picks = nil;
        [self applyAngleButton:old];
        if (self.history.count != count || bar.flyout || field()) return 3846;

        RSEMark *first = [box copy], *last = [box copy];
        first.groupPath = last.groupPath = @[@1];
        last.offset = NSMakePoint(40,0);
        self.marks = @[first,last];
        self.picks = @[first];
        if (field()) return 3847; // Cannot turn part of a closed group.
        self.picks = self.marks;
        if (!press(field()) || !choice(3)) return 3848;
        [self applyAngleButton:old];
        if (!bar.flyout ||
            self.history.count != count || !press(choice(3)) || self.picks.count != 2 ||
            self.picks[0].rotation != 45 || self.picks[1].rotation != 45 ||
            ![field().title isEqual:@"45°"]) return 3848;
        if (!choose(3) || self.history.count != count+1 || !choose(7) || self.picks.count != 2 ||
            self.picks[0].rotation != 135 || self.picks[1].rotation != 135 || !choose(2) || self.picks.count != 2 ||
            self.picks[0].rotation || self.picks[1].rotation || self.history.count != count+3) return 3849;

        // Mixed angles: use the last picked member as the absolute target.
        RSEMark *left = rseTurnedBy(@[first],-30,NO).firstObject;
        RSEMark *right = rseTurnedBy(@[last],15,NO).firstObject;
        if (!left || !right) return 3856;
        self.marks = self.picks = @[left,right];
        if (![field().title isEqual:@"15°"] || !choose(3) || self.picks.count != 2 ||
            self.picks[0].rotation != 0 || self.picks[1].rotation != 45 ||
            !choose(2) || self.picks.count != 2 || self.picks[0].rotation || self.picks[1].rotation ||
            self.history.count != count+5) return 3857;
        count = self.history.count;

        [self setFrameSize:NSMakeSize(360,240)];
        if (!press(field()) || !bar.flyout || !NSContainsRect(self.bounds,bar.flyout.frame) ||
            !NSContainsRect(self.bounds,bar.properties.frame)) return 3850;
        [self keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
            timestamp:0 windowNumber:0 context:nil characters:@"\033" charactersIgnoringModifiers:@"\033"
            isARepeat:NO keyCode:53]];
        if (bar.flyout || self.history.count != count || self.picks.count != 2) return 3851;
        if (!press(field())) return 3852;
        old = choice(4);
        RSEMark *mask = [box copy];
        mask.tool = RSECover;
        self.marks = [self.marks arrayByAddingObject:mask];
        if (!press(old) || bar.flyout || self.history.count != count || field()) return 3853;
        self.picks = @[mask];
        if (field()) return 3854;
        self.selection = NSMakeRect(38,45,38,24);
        self.marks = self.picks = @[box];
        if (!choose(4) || self.history.count != count || self.picked != box || box.rotation) return 3855;
        puts("Angle popup applied presets, relative turns and reset while rejecting stale and protected selections.");
        return 0;
    } @finally {
        [self.captureBar dismiss];
        rseTestToolbarChinese = language;
    }
}
#endif
