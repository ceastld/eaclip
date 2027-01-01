// Included in RSECanvas. AppKit handles the native file sheet and events;
// the two hosts consume the same Rust image commands, strip and viewport.
- (BOOL)currentImageWindow:(RSEWindow *)owner {
    return owner && owner == rseWindow && self.window == owner && owner.contentView == self;
}
- (BOOL)canOpenEditorImage {
    RSEWindow *owner = (RSEWindow *)self.window;
    return !self.overlay && !self.captureDocument && !self.applyToPin && !self.stitchBase &&
        !owner.parked && !self.regionAction && !self.stitchJob && !self.fillJob &&
        self.canArrangeTools && !self.rendering && !self.marquee && !self.resizeGrip;
}
- (BOOL)imageHasEdits {
    return self.history.count || self.undone.count || self.marks.count || self.shape ||
        self.watermark || rsfEnabled(self.finishStyle) || !NSEqualRects(self.selection,self.full);
}
- (BOOL)installEditorImage:(id)image inWindow:(RSEWindow *)owner {
    if (!image || ![self currentImageWindow:owner] || !self.canOpenEditorImage) return NO;
    // Prepare first. A failed load must preserve the original canvas,
    // annotations, selection and undo stack as one document.
    @try {
        RSECanvas *next = [[RSECanvas alloc] initWithFrame:self.frame];
        next.source = image;
        next.toolPresets = self.toolPresets;
        next.autoresizingMask = self.autoresizingMask;
        [next configure];
        [next layoutSubtreeIfNeeded];
        if (NSIsEmptyRect(next.frameForImage)) return NO;
        [self.captureBar dismiss];
        owner.contentView = next;
        owner.delegate = next;
        [owner invalidateCursorRectsForView:next];
        [owner makeFirstResponder:next];
        return YES;
    } @catch (NSException *error) {
        owner.contentView = self;
        owner.delegate = self;
        [owner makeFirstResponder:self];
        return NO;
    }
}
- (void)openEditorImage {
    RSEWindow *owner = (RSEWindow *)self.window;
    if (![self currentImageWindow:owner] || !self.canOpenEditorImage) return;
    [self.captureBar dismiss];
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.allowedContentTypes = @[UTTypeImage];
    panel.resolvesAliases = NO;
    panel.canChooseDirectories = NO;
    panel.allowsMultipleSelection = NO;
    [panel beginSheetModalForWindow:owner completionHandler:^(NSModalResponse response) {
        NSURL *url = panel.URL;
        if (response != NSModalResponseOK || !url || ![self currentImageWindow:owner]) return;
        self.working = YES;
        [self refresh];
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
            @autoreleasepool {
                id image = nil;
                @try { image = rseDecode(rseReadFile(url)); } @catch (NSException *error) {}
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (![self currentImageWindow:owner]) return;
                    self.working = NO;
                    [self refresh];
                    if (!self.canOpenEditorImage) return;
                    if (!image) {
                        self.hint.stringValue = rseBarText(@"无法打开。请选择不超过 64 MB、4000 万像素的本地静态图片。",
                            @"Choose a local still image up to 64 MB and 40 megapixels.");
                        return;
                    }
                    if (!self.imageHasEdits) { [self installEditorImage:image inWindow:owner]; return; }
                    NSAlert *confirm = [NSAlert new];
                    confirm.messageText = rseBarText(@"打开另一张图片？",@"Open another image?");
                    confirm.informativeText = rseBarText(@"当前标注、裁剪和撤销记录将被清除。",
                        @"This discards the current annotations, crop and undo history.");
                    [confirm addButtonWithTitle:rseBarText(@"取消",@"Cancel")];
                    [confirm addButtonWithTitle:rseBarText(@"放弃修改并打开",@"Discard and Open")];
                    [confirm beginSheetModalForWindow:owner completionHandler:^(NSModalResponse choice) {
                        if (choice == NSAlertSecondButtonReturn) [self installEditorImage:image inWindow:owner];
                    }];
                });
            }
        });
    }];
}
- (void)pressImageCommand:(RSEBarButton *)item {
    RSEStrip *bar = self.captureBar;
    if (!self.imageControls || self.overlay || bar.hidden || !item.enabled || item.hidden ||
        self.window.attachedSheet || (item.superview != bar.selectionStrip && item.superview != bar.footer)) return;
    if (bar.flyout.propertyContext && bar.flyoutOwner == item) { [bar dismiss]; return; }
    [bar dismiss];
    self.finishClick = (RSEFinishClick){0};
    switch (item.tag) {
        case RSEBarOpen: [self openEditorImage]; return;
        case RSEBarDimensions: [self editSelectionSize:item]; return;
        case RSEBarReset:
            if (self.canArrangeTools && !self.regionAction) {
                [self commitRectangle:self.full];
                [self refresh];
            }
            return;
        case RSEBarFit: case RSEBarActual: case RSEBarZoomIn: case RSEBarZoomOut: {
            if (!self.canArrangeTools) return;
            CGFloat zoom = item.tag == RSEBarFit ? 1 : item.tag == RSEBarActual ? self.pixelZoom :
                self.zoom * (item.tag == RSEBarZoomOut ? 1/1.1 : 1.1);
            NSRect area = self.viewport;
            [self zoomTo:zoom at:NSMakePoint(NSMidX(area),NSMidY(area))];
            return;
        }
        default: {
            NSButton *command = [self commandForTag:item.tag];
            if (command.enabled) [self press:command];
            return;
        }
    }
}
- (RSEBarButton *)imageButton:(NSInteger)tag inRow:(RSEStrip *)row frame:(NSRect)frame
                    caption:(NSString *)caption hint:(NSString *)hint {
    RSEBarButton *button = (RSEBarButton *)[row viewWithTag:tag];
    if (!button) {
        button = [self stripButton:tag size:18];
        button.action = @selector(pressImageCommand:);
        [row addSubview:button];
    }
    NSButton *command = [self commandForTag:tag];
    button.hidden = NO;
    button.frame = frame;
    button.enabled = command ? command.enabled : self.canArrangeTools;
    button.image = rseSharedIcon(@(tag)) ?: command.image;
    button.caption = button.image ? caption : nil;
    button.title = caption ?: @"";
    button.accessibilityLabel = hint ?: command.accessibilityLabel ?: caption;
    button.toolTip = hint ?: command.toolTip;
    button.needsDisplay = YES;
    return button;
}
- (void)imageCommandRows:(const RSEBarItem *)entries {
    RSEStrip *panel = self.captureBar.selectionStrip;
    CGFloat width = NSWidth(self.bounds);
    panel.frame = NSMakeRect(0,0,width,52);
    panel.band = YES;
    panel.hidden = self.bar.hidden;
    NSInteger leading = self.applyToPin ? RSEApplyPin : self.captureDocument ? RSEComplete : RSEBarOpen;
    NSInteger tags[] = {0,leading,RSEBarSeparator,RSEUndo,RSERedo,RSEBarScale,RSEBarFit,RSEBarActual,RSEPin,RSESave,RSECopy};
    for (NSUInteger i=0;i<10;i++) {
        RSEBarItem spec = entries[i];
        NSInteger tag = tags[spec.kind];
        NSRect frame = NSMakeRect(spec.x,spec.y,spec.width,spec.height);
        NSString *title = nil, *hint = nil;
        switch (tag) {
            case RSEBarScale: {
                [self imageButton:RSEBarZoomOut inRow:panel frame:NSMakeRect(spec.x,spec.y,30,32)
                    caption:@"−" hint:rseBarText(@"缩小 ⌘−",@"Zoom out ⌘−")];
                [self imageButton:RSEBarZoomIn inRow:panel frame:NSMakeRect(spec.x+80,spec.y,30,32)
                    caption:@"+" hint:rseBarText(@"放大 ⌘+",@"Zoom in ⌘+")];
                frame = NSMakeRect(spec.x+30,spec.y,50,32);
                CGFloat percent = 100*self.zoom/MAX(.00001,self.pixelZoom);
                title = [NSString stringWithFormat:percent<10 ? @"%.1f%%" : @"%.0f%%",percent];
                break;
            }
            case RSEBarOpen:
                hint = rseBarText(@"打开图片 ⌘O",@"Open image ⌘O");
                if (spec.index) title = rseBarText(@"打开",@"Open");
                break;
            case RSEBarFit:
                hint = rseBarText(@"适应窗口 ⌘0",@"Fit to window ⌘0");
                if (spec.index) title = rseBarText(@"适应窗口",@"Fit");
                break;
            case RSEBarActual:
                hint = rseBarText(@"原始大小 ⌘1",@"Actual size ⌘1");
                title = @"1:1";
                break;
            case RSEComplete: if (spec.index) title = rseBarText(@"完成",@"Done"); break;
            case RSEApplyPin: if (spec.index) title = rseBarText(@"应用",@"Apply"); break;
            case RSEPin: if (spec.index) title = rseBarText(@"贴图",@"Pin"); break;
            case RSESave: if (spec.index) title = rseBarText(@"另存为",@"Save as"); break;
            case RSECopy: title = width<680 ? rseBarText(@"复制",@"Copy") : rseBarText(@"复制图片",@"Copy image"); break;
        }
        RSEBarButton *item = [self imageButton:tag inRow:panel frame:frame caption:title hint:hint];
        if (tag == RSEBarOpen) item.enabled = self.canOpenEditorImage;
        if (tag == RSEBarSeparator || tag == RSEBarScale) item.enabled = NO;
        item.primaryAction = tag == RSECopy;
        item.selectedTool = (tag == RSEBarFit && self.zoom == 1) ||
            (tag == RSEBarActual && self.zoom != 1 && fabs(self.zoom-self.pixelZoom)<.0001);
    }
    RSEStrip *footer = self.captureBar.footer;
    footer.frame = NSMakeRect(0,NSHeight(self.bounds)-32,width,32);
    footer.hidden = self.bar.hidden;
    BOOL cropped = self.shape || !NSEqualRects(self.full,self.selection);
    CGFloat w = self.shape ? self.shape.info.outputWidth : NSWidth(self.selection);
    CGFloat h = self.shape ? self.shape.info.outputHeight : NSHeight(self.selection);
    NSString *dimensions = [NSString stringWithFormat:@"%.0f × %.0f",w,h];
    RSEBarButton *size = [self imageButton:RSEBarDimensions inRow:footer frame:NSMakeRect(8,3,112,26)
        caption:dimensions hint:self.selectionSizeTip];
    size.enabled = self.allowsSelectionSize;
    [size.cell setRepresentedObject:self.sizeInputContext];
    RSEBarButton *reset = [self imageButton:RSEBarReset inRow:footer frame:NSMakeRect(width-112,3,100,26)
        caption:rseBarText(@"重置裁剪",@"Reset crop") hint:rseBarText(@"恢复完整图片",@"Restore full image")];
    reset.hidden = !cropped;
    self.hint.frame = NSMakeRect(128,NSMinY(footer.frame)+7,width-142-(cropped ? 106 : 0),20);
    self.hint.alignment = NSTextAlignmentLeft;
    self.hint.drawsBackground = NO;
    self.hint.textColor = rseBarColour(self,RSEMuted);
    self.hint.lineBreakMode = NSLineBreakByTruncatingTail;
    self.hint.toolTip = self.hint.stringValue;
    self.hint.alphaValue = 1;
}
- (BOOL)layoutImageStrips:(NSArray<NSButton *> *)ordered {
    CGFloat width = NSWidth(self.bounds), height = NSHeight(self.bounds);
    NSArray *slots = [self drawingSlots:ordered];
    RSEStrip *bar = self.captureBar;
    BOOL english = [rseBarText(@"中",@"en") isEqual:@"en"];
    RSEBarItem commands[10], items[80];
    if (!rustshot_image_commands(width,english,commands,10)) return NO;
    [self updateStripProperties:!NSIsEmptyRect(self.selection)];
    NSPoint point = self.stripOrigin.pointValue;
    float position[] = {point.x,point.y};
    NSSize size = bar.properties.frame.size;
    float properties[] = {size.width,size.height};
    size_t count = rustshot_image_toolbar_layout(slots.count,width,height,english,
        self.stripOrigin ? position : NULL,properties,items,80);
    if (count < 2 || count > 80) return NO;
    float visible[4];
    if (!rustshot_image_toolbar_viewport(width,height,items[0].height,visible)) return NO;
    self.imageControls = YES;
    self.imageViewport = NSMakeRect(visible[0],visible[1],visible[2],visible[3]);
    NSRect next = NSMakeRect(items[0].x,items[0].y,items[0].width,items[0].height);
    if (!NSEqualRects(bar.frame,next)) { [bar dismiss]; bar.frame = next; }
    [self placeStripButtons:items count:count slots:slots];
    bar.properties.frame = NSMakeRect(items[1].x,items[1].y,items[1].width,items[1].height);
    [self imageCommandRows:commands];
    [self syncPropertyPopup];
    [bar syncPropertiesVisibility];
    return YES;
}
