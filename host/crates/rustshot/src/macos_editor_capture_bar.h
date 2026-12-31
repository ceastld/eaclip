// RSECanvas implementation. Original buttons stay the single command source
// for validation, language, document state, undo, shortcuts and menu actions.
- (NSButton *)commandForTag:(NSInteger)tag {
    return (NSButton *)[self.bar viewWithTag:tag];
}
- (NSButton *)visibleCommand:(NSInteger)tag {
    NSButton *button = [self commandForTag:tag];
    if (!button.hidden || !self.captureBar) return button;
    for (RSEStrip *panel in @[self.captureBar.properties,self.captureBar.selectionStrip]) {
        NSButton *proxy = (NSButton *)[panel viewWithTag:tag];
        if (proxy && !panel.hidden) return proxy;
    }
    return nil;
}
- (BOOL)overCaptureUI:(NSPoint)p {
    if (self.bar.hidden) return NO;
    if (NSPointInRect(p,self.bar.frame)) return YES;
    RSEStrip *bar = self.captureBar;
    return bar && ((!bar.properties.hidden && NSPointInRect(p,bar.properties.frame)) ||
        (!bar.selectionStrip.hidden && NSPointInRect(p,bar.selectionStrip.frame)) ||
        (bar.flyout && NSPointInRect(p,bar.flyout.frame)));
}
- (void)chooseCaptureCommand:(NSMenuItem *)item {
    NSButton *button = [self commandForTag:item.tag];
    if (!item.enabled || !button.enabled || self.bar.hidden || item.representedObject != self.toolLayout ||
        self.window.attachedSheet) return;
    [self press:button];
}
- (NSMenu *)captureMoreMenu {
    NSMenu *menu = [self drawingMenuForSlot:nil];
    for (NSArray *section in @[@[@(RSESelect),@(RSELasso),@(RSEPicker),@(RSEFigures),@(RSEArrowStyle),
                                  @(RSEWatermark),@(RSEObjects),@(RSEEffect),@(RSESmart)],
                               @[@(RSECode),@(RSETable),@(RSEQuickSave),@(RSECopyAndSave),@(RSECopy)]]) {
        [menu addItem:NSMenuItem.separatorItem];
        for (NSNumber *tag in section) {
            NSButton *button = [self commandForTag:tag.integerValue];
            if (!button) continue;
            NSMenuItem *item = [menu addItemWithTitle:button.accessibilityLabel ?: button.title
                action:@selector(chooseCaptureCommand:) keyEquivalent:@""];
            item.target = self;
            item.tag = button.tag;
            item.enabled = button.enabled;
            item.representedObject = self.toolLayout;
            item.image = button.image;
            if (item.enabled) {
                if (item.tag == RSEFigures) item.submenu = self.figureMenu;
                if (item.tag == RSEArrowStyle) item.submenu = self.arrowMenu;
                if (item.tag == RSEEffect) item.submenu = self.effectMenu;
                if (item.tag == RSEObjects) item.submenu = self.objectMenu;
            }
        }
    }
    return menu;
}
- (void)pressStripButton:(RSEBarButton *)item {
    RSEStrip *bar = self.captureBar;
    if (!item.enabled || bar.hidden || self.window.attachedSheet || !item.superview ||
        (item.superview != bar.flyout && item.superview != bar.properties && item.superview != bar.selectionStrip))
        return;
    self.finishClick = (RSEFinishClick){0};
    [bar dismiss];
    if (item.tag == RSEBarSize) {
        [self editSelectionSize:item];
    } else if (item.tag == RSEToolbarMore) {
        [[self captureMoreMenu] popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:item];
    } else if (item.tag == RSEBarSwatch) {
        if (!self.allowsCustomColour) return;
        RSEColourForm *form = [[RSEColourForm alloc] initWithColour:self.picked.colour ?: self.sample ?: self.palette[self.colourIndex]
            opacity:self.currentOpacity cover:self.tool == RSECover];
        form.hex.stringValue = [NSString stringWithFormat:@"#%06X",rseColourRGB(item.swatch)];
        [form controlTextDidChange:nil];
        if (form.colourEdited) [self applyColour:form];
    } else {
        NSInteger tag = item.tag == RSEBarStyle ? RSEFinish : item.tag;
        NSButton *source = [self commandForTag:tag];
        if (!source.enabled) return;
        // Property menus anchor at the visible control, not the hidden
        // command source. All other actions use the original target.
        if (tag == RSEFigures || tag == RSEArrowStyle || tag == RSEObjects || tag == RSEEffect)
            [self press:item];
        else [self press:source];
    }
}
- (RSEBarButton *)stripButton:(NSInteger)tag size:(CGFloat)size {
    RSEBarButton *item = [[RSEBarButton alloc] initWithFrame:NSZeroRect];
    item.target = self;
    item.action = @selector(pressStripButton:);
    item.bordered = NO;
    item.refusesFirstResponder = YES;
    item.compact = YES;
    item.glyphSize = size;
    item.tag = tag;
    NSButton *source = [self commandForTag:tag == RSEBarStyle ? RSEFinish : tag];
    item.enabled = source.enabled;
    item.title = source.title ?: @"";
    item.toolTip = source.toolTip;
    item.accessibilityLabel = source.accessibilityLabel;
    item.image = rseSharedIcon(@(tag)) ?: source.image;
    if (tag == RSEBarSeparator) {
        item.enabled = NO;
        [item setAccessibilityElement:NO];
    } else if (tag == RSERegions) {
        item.title = @"＋";
        item.image = nil;
    } else if (tag == RSEBarSize) {
        item.enabled = self.allowsSelectionSize;
        item.title = [NSString stringWithFormat:@"%.0f × %.0f  ⌄",NSWidth(self.selection),NSHeight(self.selection)];
        item.accessibilityLabel = item.title;
        item.toolTip = rseBarText(@"精确选区 ⌘K",@"Set selection size ⌘K");
    } else if (tag == RSEFinish) {
        item.title = rseBarText(@"外观  ⌄",@"Style  ⌄");
        item.image = nil;
        item.selectedTool = rsfEnabled(self.finishStyle);
    } else if (tag == RSEColour) {
        item.swatch = source.contentTintColor;
        item.image = nil;
        __weak RSECanvas *weak = self;
        item.secondaryClick = ^{ [weak editColour]; };
    }
    return item;
}
// The main toolbar, the selection row and the active tool's properties
// have independent hit areas. The canvas between them remains editable.
- (void)fillStrip:(RSEStrip *)panel tags:(NSArray<NSNumber *> *)tags height:(CGFloat)height {
    // Reuse buttons during a press. Rebuilding the hierarchy on every
    // tracking/layout pass would discard hover and mouse-up events.
    CGFloat x = 5, side = height-6;
    NSUInteger index = 0;
    for (NSNumber *entry in tags) {
        NSInteger tag = entry.integerValue;
        RSEBarButton *item = [self stripButton:tag size:16];
        CGFloat width = tag == RSEBarSeparator ? 7 :
            tag == RSEBarSize ? 110 : tag == RSEFinish ? 68 :
            tag == RSEWeight || tag == RSEArrowStyle || tag == RSEEffect || tag == RSEFigures ? 54 : side;
        if (tag == RSEBarSwatch) {
            NSUInteger i = index-1;
            item.swatch = self.palette[i];
            item.enabled = self.allowsCustomColour;
            item.selectedTool = rseColourRGB(item.swatch) == rseColourRGB([self commandForTag:RSEColour].contentTintColor);
            item.toolTip = [NSString stringWithFormat:@"#%06X",rseColourRGB(item.swatch)];
            item.accessibilityLabel = item.toolTip;
            width = side-4;
        }
        item.frame = NSMakeRect(x,3,width,side);
        RSEBarButton *old = index < panel.subviews.count ? (RSEBarButton *)panel.subviews[index] : nil;
        if (old && old.tag == tag) {
            old.frame = item.frame;
            old.title = item.title;
            old.enabled = item.enabled;
            old.toolTip = item.toolTip;
            old.image = item.image;
            old.swatch = item.swatch;
            old.accessibilityLabel = item.accessibilityLabel;
            old.selectedTool = item.selectedTool;
            old.needsDisplay = YES;
        } else if (old) [panel replaceSubview:old with:item];
        else [panel addSubview:item];
        index++;
        x += width+2;
    }
    while (panel.subviews.count > index) [panel.subviews.lastObject removeFromSuperview];
    [panel setFrameSize:index ? NSMakeSize(x+3,height) : NSZeroSize];
    panel.hidden = !index || self.bar.hidden;
}
- (void)queueStripClose {
    RSEStrip *bar = self.captureBar;
    NSUInteger epoch = ++bar.hoverEpoch;
    __weak RSEStrip *weak = bar;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,(int64_t)rustshot_popup_delay(false)*NSEC_PER_MSEC),
                   dispatch_get_main_queue(),^{
        if (weak.hoverEpoch == epoch) [weak dismiss];
    });
}
- (NSArray<NSNumber *> *)stripOptions:(NSButton *)button {
    if (button.tag == RSERecognize) return @[@(RSERecognize),@(RSETable),@(RSECode)];
    for (NSNumber *slot in self.toolLayout.slots) {
        NSArray *members = [self.toolLayout members:slot];
        if (![members containsObject:@(button.tag)] || members.count < 2) continue;
        if (slot.integerValue == RSEMosaic) return [members arrayByAddingObject:@(RSESmart)];
        if (slot.integerValue == RSEText) return [members arrayByAddingObject:@(RSEWatermark)];
        return members;
    }
    return nil;
}
- (void)showStripOptions:(NSButton *)button {
    RSEStrip *bar = self.captureBar;
    [bar dismiss];
    if (bar.hidden || button.superview != bar || button.hidden || !button.enabled ||
        !self.canArrangeTools || NSIsEmptyRect(self.selection)) return;
    NSArray *options = [self stripOptions:button];
    if (options.count < 2) return;
    NSRect p = bar.frame, a = bar.properties.frame;
    NSPoint center = [button convertPoint:NSMakePoint(NSMidX(button.bounds),NSMidY(button.bounds)) toView:self];
    float main[] = {p.origin.x,p.origin.y,p.size.width,p.size.height};
    float avoid[] = {a.origin.x,a.origin.y,a.size.width,a.size.height};
    float out[6];
    if (!rustshot_toolbar_popup(NSWidth(self.bounds),NSHeight(self.bounds),main,
        bar.properties.hidden ? NULL : avoid,center.x,center.y,options.count,out)) return;
    BOOL above = out[5] != 0;
    RSEStrip *flyout = [[RSEStrip alloc] initWithFrame:NSMakeRect(out[0],out[1]-(above ? 0 : 8),out[2],out[3]+8)];
    flyout.tipX = out[4];
    flyout.above = above;
    __weak RSECanvas *weak = self;
    flyout.overPanel = ^(BOOL over) {
        if (over) weak.captureBar.hoverEpoch++;
        else [weak queueStripClose];
    };
    CGFloat x = 5, y = above ? 5 : 13;
    for (NSNumber *tag in options) {
        if (x+32 > out[2]-5) { x = 5; y += 35; }
        RSEBarButton *option = [self stripButton:tag.integerValue size:20];
        option.selectedTool = tag.integerValue == button.tag;
        option.frame = NSMakeRect(x,y,32,32);
        [flyout addSubview:option];
        x += 35;
    }
    bar.flyout = flyout;
    bar.flyoutOwner = button;
    [self addSubview:flyout];
}
- (void)hoverTool:(NSButton *)button entered:(BOOL)entered {
    if (!entered) {
        if (!self.captureBar.flyoutOwner || self.captureBar.flyoutOwner == button) [self queueStripClose];
        return;
    }
    RSEStrip *bar = self.captureBar;
    if (bar.flyoutOwner == button) { bar.hoverEpoch++; return; }
    [bar dismiss];
    NSUInteger epoch = bar.hoverEpoch;
    __weak RSECanvas *weak = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,(int64_t)rustshot_popup_delay(true)*NSEC_PER_MSEC),
                   dispatch_get_main_queue(),^{
        RSECanvas *view = weak;
        if (view.captureBar.hoverEpoch == epoch && view.window.isKeyWindow)
            [view showStripOptions:button];
    });
}

- (void)layoutCaptureStrips:(NSArray<NSButton *> *)ordered {
    RSEStrip *bar = self.captureBar;
    NSMutableArray<NSButton *> *tools = [NSMutableArray array];
    for (NSButton *button in ordered)
        if ([button isKindOfClass:RSEToolButton.class]) [tools addObject:button];
    CGFloat width = NSWidth(self.bounds), height = NSHeight(self.bounds);
    NSRect crop = self.screenSelection;
    BOOL valid = !NSIsEmptyRect(crop);
    RSEBarItem items[80];
    size_t count = rustshot_toolbar_layout(tools.count,MAX(64,width-24),items,80);
    if (count < 2 || count > 80) return;
    NSSize main = NSMakeSize(items[0].width,items[0].height);
    BOOL below = NSMaxY(crop)+10+main.height+8+42 <= height-12;
    NSPoint pos = NSMakePoint(NSMaxX(crop)-main.width,
        below ? NSMaxY(crop)+10 : NSMinY(crop)-main.height-10);
    if (self.stripOrigin && valid) {
        pos = self.stripOrigin.pointValue;
        below = pos.y + main.height/2 >= NSMidY(crop);
    }
    if (!valid) {
        self.stripOrigin = nil;
        pos = NSMakePoint((width-main.width)/2,height-main.height-12);
        below = NO;
    }
    CGFloat reserve = valid && height >= main.height+74 ? 50 : 0;
    pos.x = round(MAX(12,MIN(pos.x,width-main.width-12)));
    pos.y = round(MAX(12+(below ? 0 : reserve),MIN(pos.y,height-main.height-12-(below ? reserve : 0))));
    NSRect next = (NSRect){pos,main};
    if (!NSEqualRects(bar.frame,next)) { [bar dismiss]; bar.frame = next; }
    __weak RSECanvas *weak = self;
    bar.moveBar = ^(NSPoint point) {
        RSECanvas *canvas = weak;
        canvas.stripOrigin = [NSValue valueWithPoint:point];
        canvas.needsLayout = YES;
        [canvas layoutSubtreeIfNeeded];
    };
    NSMutableArray *lines = [NSMutableArray array];
    NSMutableSet *shown = [NSMutableSet set];
    static const NSInteger commands[] = {-1,-1,RSEEdit,-1,-1,RSEUndo,RSERedo,RSEScroll,
                                          RSEMovie,RSERecognize,RSEPin,RSESave,RSECancel,RSEComplete};
    for (size_t i=1; i<count; ++i) {
        RSEBarItem item = items[i];
        NSRect box = NSMakeRect(item.x,item.y,item.width,item.height);
        if (item.kind == 1) { bar.grip = box; continue; }
        if (item.kind == 4) { [lines addObject:[NSValue valueWithRect:box]]; continue; }
        if (item.kind >= sizeof(commands)/sizeof(*commands)) continue;
        if (item.kind == 3 && item.index >= tools.count) continue;
        RSEBarButton *button = (RSEBarButton *)(item.kind == 3 ? tools[item.index] :
                                               [self commandForTag:commands[item.kind]]);
        if (![button isKindOfClass:RSEBarButton.class]) continue;
        [shown addObject:button];
        button.compact = YES;
        button.frame = box;
        button.selectedTool = button.tag == self.tool || button.tag == RSEComplete;
        button.keyBadge = @{@(RSEEdit):@"0",@(RSEScroll):@"L",@(RSEMovie):@"G"}[@(button.tag)];
        if (item.kind == 3 && item.index < 9) button.keyBadge = @(item.index+1).stringValue;
        button.over = ^(NSButton *sender, BOOL entered) { [weak hoverTool:sender entered:entered]; };
        button.needsDisplay = YES;
    }
    for (NSButton *button in bar.subviews) {
        BOOL hidden = ![shown containsObject:button];
        if (button.hidden != hidden) button.hidden = hidden;
    }
    bar.lines = lines;
    bar.needsDisplay = YES;
    if (bar.flyout && (!bar.flyoutOwner || bar.flyoutOwner.hidden || !bar.flyoutOwner.enabled ||
        !self.canArrangeTools)) [bar dismiss];

    RSEStrip *selection = bar.selectionStrip;
    NSMutableArray *controls = [NSMutableArray array];
    if (valid) [controls addObjectsFromArray:@[@(RSEBarSize),@(RSEBarSeparator),@(RSEFinish),
        @(RSEBarStyle),@(RSEBarSeparator)]];
    [controls addObjectsFromArray:@[@(RSEPolygon),@(RSERegions),@(RSEToolbarMore)]];
    [self fillStrip:selection tags:controls height:34];
    CGFloat sx = MAX(12,MIN(valid ? NSMinX(crop) : NSMaxX(bar.frame)-NSWidth(selection.frame),
                            width-NSWidth(selection.frame)-12));
    CGFloat sy = valid ? NSMinY(crop)-40 : NSMinY(bar.frame)-42;
    if (sy < 6) sy = 6;
    NSRect row = NSMakeRect(sx,sy,NSWidth(selection.frame),34);
    if (NSIntersectsRect(row,bar.frame))
        row.origin.y = NSMinY(bar.frame) >= 54 ? NSMinY(bar.frame)-42 : NSMaxY(bar.frame)+8;
    selection.frame = row;

    NSMutableArray *properties = [NSMutableArray array];
    if (valid) {
        RSETool tool = self.picked ? self.picked.tool : self.tool;
        if (tool != RSEEdit && tool != RSESelect && tool != RSEPicker) {
            if ([self commandForTag:RSEColour].enabled) {
                [properties addObject:@(RSEColour)];
            }
            for (NSNumber *tag in @[@(RSEWeight),@(RSEArrowStyle),@(RSEEffect)])
                if ([self commandForTag:tag.integerValue].enabled) [properties addObject:tag];
            if (rseFigure(tool)) [properties addObject:@(RSEFigures)];
        }
        if (self.picks.count) [properties addObject:@(RSEObjects)];
    }
    // Reserve the real controls first. A mixed selection can show line,
    // shape and object menus together even on a narrow monitor.
    if ([properties.firstObject integerValue] == RSEColour) {
        CGFloat required = 8;
        for (NSNumber *tag in properties)
            required += tag.integerValue == RSEColour || tag.integerValue == RSEObjects ? 38 : 56;
        for (NSUInteger i=0; i<self.palette.count && i<8 && required+34 <= width-24; ++i) {
            [properties insertObject:@(RSEBarSwatch) atIndex:1];
            required += 34;
        }
    }
    RSEStrip *props = bar.properties;
    [self fillStrip:props tags:properties height:42];
    if (properties.count) {
        NSPoint origin = NSMakePoint(MAX(12,NSMaxX(bar.frame)-NSWidth(props.frame)),
                                     below ? NSMaxY(bar.frame)+8 : NSMinY(bar.frame)-50);
        [props setFrameOrigin:origin];
        if (NSIntersectsRect(props.frame,selection.frame)) {
            CGFloat y = NSMinY(props.frame)-42;
            if (y<6) y = MAX(NSMaxY(props.frame),NSMaxY(bar.frame))+6;
            [selection setFrameOrigin:NSMakePoint(sx,y)];
        }
    }
    // Keep dynamic error and operation hints live. The selection controls
    // already display size, so suppress the normal duplicate status line.
    CGFloat hintY = valid ? MIN(NSMinY(bar.frame),props.hidden ? height : NSMinY(props.frame))-23 :
                            NSMinY(selection.frame)-23;
    self.hint.frame = NSMakeRect(NSMinX(bar.frame),MAX(0,hintY),main.width,20);
    self.hint.alphaValue = valid && !self.working && !self.smartPass && !self.eraseJob &&
        [self.hint.stringValue isEqual:self.stripHint] ? 0 : 1;
}
