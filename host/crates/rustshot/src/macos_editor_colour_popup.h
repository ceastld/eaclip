#pragma once
// The tool colour can change independently of annotation history. Check the
// original drawing state without retaining the image or the canvas in a button.
- (NSArray *)colourPopupState {
    return @[[NSValue valueWithPointer:(__bridge const void *)self.source],
             [NSValue valueWithPointer:(__bridge const void *)self.marks],
             @(rseColourRGB(self.activeInk)),@(self.currentOpacity),@(self.colourIndex)];
}

- (void)pressColourPopupButton:(RSEBarButton *)button {
    RSEStrip *bar = self.captureBar, *popup = bar.flyout;
    if (!popup || button.superview != popup || bar.flyoutOwner.tag != RSEColour ||
        button.target != self || button.action != @selector(pressColourPopupButton:)) return;
    NSArray *info = [button.cell representedObject];
    BOOL compact = popup.propertyKind == RSEPopupColourOpacity;
    BOOL valid = button.enabled && !button.hidden && !popup.hidden && (compact || popup.propertyKind == RSEPopupColour) &&
        [self currentPropertyPopup:popup] && self.allowsCustomColour &&
        [info isKindOfClass:NSArray.class] && info.count == 2 && [info[0] isEqual:self.colourPopupState];
    BOOL custom = button.tag == RSEColour;
    BOOL opacity = compact && button.tag == RSEBarOpacity;
    uint32_t rgb = UINT32_MAX;
    if (valid && !custom && button.tag == RSEBarSwatch && [info[1] isKindOfClass:NSNumber.class])
        rgb = rustshot_property_colour([info[1] unsignedIntValue]);
    if (!custom && !opacity && (rgb > 0xffffff || !button.swatch || rseColourRGB(button.swatch) != rgb)) valid = NO;
    [bar dismiss];
    if (!valid) return;
    if (opacity) { [self editParameterFor:RSEWheelOpacity]; return; }
    if (custom) { [self editColour]; return; }

    // An explicit RGB choice also applies to a mixed selection whose primary
    // member already has that colour. Never write the opacity or palette index.
    BOOL (^commit)(RSEColourForm *) = self.colourCommit;
    RSEColourForm *form = [[RSEColourForm alloc] initWithColour:rseRGBColour(rgb)
        opacity:self.currentOpacity cover:self.tool == RSECover];
    form.colourEdited = YES;
    commit(form);
}

- (BOOL)fillColourPopup:(RSEStrip *)popup {
    BOOL compact = popup.propertyKind == RSEPopupColourOpacity;
    if (!self.allowsCustomColour || popup.subviews.count ||
        !NSEqualSizes(popup.bounds.size,NSMakeSize(236,compact ? 198 : 160))) return NO;
    uint32_t current = rseColourRGB(self.activeInk);
    NSTextField *title = [NSTextField labelWithString:rseBarText(@"颜色",@"Color")];
    title.frame = NSMakeRect(12,16,112,20);
    title.font = [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold];
    title.textColor = rseBarColour(self,RSEForeground);
    [popup addSubview:title];
    NSTextField *hex = [NSTextField labelWithString:[NSString stringWithFormat:@"#%06X",current]];
    hex.frame = NSMakeRect(124,16,100,20);
    hex.font = [NSFont monospacedSystemFontOfSize:11.5 weight:NSFontWeightRegular];
    hex.alignment = NSTextAlignmentRight;
    hex.textColor = rseBarColour(self,RSEMuted);
    [popup addSubview:hex];

    NSArray *state = self.colourPopupState;
    NSMutableArray<NSColor *> *colours = [NSMutableArray arrayWithCapacity:10];
    for (uint32_t i=0;i<10;i++) {
        uint32_t rgb = rustshot_property_colour(i);
        if (rgb > 0xffffff) return NO;
        RSEBarButton *b = [[RSEBarButton alloc] initWithFrame:NSMakeRect(round(11+(i%5)*46.5),48+(i/5)*30,28,28)];
        b.compact = YES;
        b.bordered = NO;
        b.refusesFirstResponder = YES;
        b.tag = RSEBarSwatch;
        b.swatch = rseRGBColour(rgb);
        [colours addObject:b.swatch];
        b.selectedTool = current == rgb;
        b.toolTip = b.accessibilityLabel = [NSString stringWithFormat:@"#%06X",rgb];
        [b.cell setRepresentedObject:@[state,@(i)]];
        b.target = self;
        b.action = @selector(pressColourPopupButton:);
        [popup addSubview:b];
    }

    // The same six colour stops and 42 overlapping slices as toolbar_widgets.
    NSArray<NSColor *> *stops = @[colours[0],colours[2],colours[3],colours[4],colours[5],colours[6],colours[0]];
    RSEBarButton *custom = [[RSEBarButton alloc] initWithFrame:NSMakeRect(12,116,212,32)];
    custom.tag = RSEColour;
    [custom.cell setRepresentedObject:@[state,NSNull.null]];
    custom.bordered = NO;
    custom.refusesFirstResponder = YES;
    custom.alignment = NSTextAlignmentLeft;
    custom.imagePosition = NSImageLeft;
    custom.image = [NSImage imageWithSize:NSMakeSize(26,16) flipped:YES drawingHandler:^BOOL(NSRect rect) {
        NSPoint center = NSMakePoint(12,8);
        for (int i=0;i<42;i++) {
            NSBezierPath *slice = [NSBezierPath bezierPath];
            [slice moveToPoint:center];
            [slice appendBezierPathWithArcWithCenter:center radius:8
                startAngle:i*360./42-90.72 endAngle:(i+1)*360./42-89.28];
            [slice closePath];
            [[stops[i/7] blendedColorWithFraction:(i%7)/7. ofColor:stops[i/7+1]] setFill];
            [slice fill];
        }
        return YES;
    }];
    custom.title = custom.accessibilityLabel = rseBarText(@"自定义颜色…",@"Custom color…");
    custom.target = self;
    custom.action = @selector(pressColourPopupButton:);
    [popup addSubview:custom];
    if (compact) {
        NSTextField *opacity = [NSTextField labelWithString:rseBarText(@"不透明度",@"Opacity")];
        opacity.font = [NSFont systemFontOfSize:12.5];
        opacity.textColor = rseBarColour(self,RSEForeground);
        opacity.frame = NSMakeRect(12,163,120,20);
        [popup addSubview:opacity];
        RSEValueButton *value = [[RSEValueButton alloc] initWithFrame:NSMakeRect(144,158,80,28)];
        value.tag = RSEBarOpacity;
        value.bordered = NO;
        value.refusesFirstResponder = YES;
        value.compact = YES;
        value.target = self;
        value.action = @selector(pressColourPopupButton:);
        [value.cell setRepresentedObject:@[state,NSNull.null]];
        [self configureInkOpacity:value];
        [popup addSubview:value];
    }
    return YES;
}
