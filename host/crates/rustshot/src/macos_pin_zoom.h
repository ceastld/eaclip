#pragma once

// Included by macos_pin.m. Windows and AppKit share the Fit margin. Absolute
// presets use the image's top left, independent of the scroll/pinch preference.
extern double rustshot_pin_screen_zoom(double width, double height, double workWidth,
                                       double workHeight, int32_t percent);

static BOOL pinCanUsePreset(RSPinPanel *pin) {
    if (!pin.visible || pin.miniaturized || pin.ignoresMouseEvents || pin.locked ||
        pin.working || pin.finishingPin || pin.input || pin.titleUI.field || pin.editingAccess ||
        pin.scan || pin.redacting || pin.privacy.current || pin.comparison || pin.attachedSheet ||
        (!pin.picture && !pin.text) || ![pin.contentView isKindOfClass:RSPinCanvas.class]) return NO;
    RSPinCanvas *view = (RSPinCanvas *)pin.contentView;
    RSPinShelf *owner = shelf();
    return !view.tool && !view.find && !view.readingRequest && !view.reading && !view.textTracking &&
        !view.draggingCrop && !owner.confirming && !owner.batchActive && !owner.recent.restoring &&
        !owner.recent.terminating && [owner.pins containsObject:pin];
}

// Very small images get a minimum AppKit hit area. Report what actually
// appears inside it, including letterboxing and rounding to whole points.
static CGFloat pinRenderedZoom(NSSize natural, NSRect frame) {
    if (natural.width <= 0 || natural.height <= 0 || NSIsEmptyRect(frame)) return 0;
    return MIN(NSWidth(frame)/natural.width,NSHeight(frame)/natural.height);
}

static NSString *pinZoomLabel(CGFloat scale) {
    if (!isfinite(scale) || scale <= 0) return @"—";
    if (scale < .0001) return @"<0.01%";
    return [NSString stringWithFormat:scale < .01 ? @"%.2f%%" : @"%.0f%%",scale * 100];
}

static NSRect pinPresetFrame(RSPinPanel *pin, NSRect work, NSInteger percent, CGFloat *zoom) {
    if (!pinValidPreviewRect(work) || !pinValidPreviewRect(pin.frame) ||
        percent < 0 || percent > 400) return NSZeroRect;
    NSSize natural = pin.natural;
    CGFloat requested = rustshot_pin_screen_zoom(natural.width,natural.height,
        NSWidth(work),NSHeight(work),(int32_t)percent);
    if (!(requested > 0)) return NSZeroRect;
    NSPoint center = NSMakePoint(NSMidX(work),NSMidY(work));
    NSRect next = pinFrame(natural,requested,center,work,NO);
    if (percent) {
        RSPinAnchor corner = {0};
        next = pinProjectedFrame(pin.frame,next,natural,NSZeroPoint,work,pin.backingScaleFactor,
                                 pin.contentEpoch,RSPinTopLeft,&corner);
    }
    if (!NSContainsRect(work,next)) return NSZeroRect;
    // Keep the original ratio for repeatable rounding on restore. Never save
    // a scale beyond the session format's limit, even on a 1-pixel image.
    if (zoom) *zoom = requested;
    return next;
}

static NSArray *pinPresetTicket(RSPinPanel *pin, NSRect work, NSInteger percent) {
    return @[@(shelf().generation),@(pin.contentEpoch),@(percent),@(pin.compact),
             [NSValue valueWithRect:pin.frame],[NSValue valueWithRect:work]];
}

static void pinApplyPreset(RSPinPanel *pin, NSInteger percent, NSMenuItem *item) {
    if (!pinCanUsePreset(pin)) return;
    NSRect work = pin.pinZoomWorkArea;
    if (item && (item.target != pin || !item.enabled || item.action != @selector(choosePinPreset:) ||
        ![item.representedObject isEqual:pinPresetTicket(pin,work,percent)])) return;
    CGFloat zoom = 0;
    NSRect frame = pinPresetFrame(pin,work,percent,&zoom);
    if (NSIsEmptyRect(frame)) return;
    pin.compact = NO;
    pin.zoomAnchor = (RSPinAnchor){0};
    pin.zoom = zoom;
    [pin setFrame:frame display:YES];
    [pin invalidateShadow];
    [pin invalidateCursorRectsForView:pin.contentView];
    pin.contentView.needsDisplay = YES;
    [shelf() refresh];
}

static void pinAddZoomMenu(RSPinPanel *pin, NSMenu *menu) {
    NSRect work = pin.pinZoomWorkArea;
    CGFloat scale = pinRenderedZoom(pin.natural,pin.frame);
    if (pin.compact) {
        scale = pin.zoom;
        if (pinValidPreviewRect(work) && pin.natural.width > 0 && pin.natural.height > 0)
            scale = pinRenderedZoom(pin.natural,pinFrame(pin.natural,pin.zoom,NSZeroPoint,work,NO));
    }
    NSString *title = [NSString stringWithFormat:pin.compact ?
        label(@"缩放比例（展开 %@）",@"Zoom (expanded %@)") :
        label(@"缩放比例（当前 %@）",@"Zoom (now %@)"),pinZoomLabel(scale)];
    NSMenuItem *entry = menuAction(menu,title,nil,NULL);
    NSMenu *options = [[NSMenu alloc] initWithTitle:title];
    options.autoenablesItems = NO;
    entry.submenu = options;
    entry.enabled = pinCanUsePreset(pin) && pinValidPreviewRect(work);
    for (NSNumber *number in @[@0,@25,@50,@100,@150,@200,@400]) {
        NSInteger percent = number.integerValue;
        NSString *name = percent ? [NSString stringWithFormat:@"%@%%",number] :
            label(@"适应当前屏幕  F",@"Fit Current Screen  F");
        NSRect frame = pinPresetFrame(pin,work,percent,NULL);
        CGFloat actual = pinRenderedZoom(pin.natural,frame);
        if (actual > 0 && (!percent || fabs(actual*100 - percent) >= .5))
            name = [NSString stringWithFormat:@"%@  →  %@",name,pinZoomLabel(actual)];
        NSMenuItem *item = menuAction(options,name,pin,@selector(choosePinPreset:));
        item.tag = percent;
        item.enabled = entry.enabled && !NSIsEmptyRect(frame);
        item.representedObject = pinPresetTicket(pin,work,percent);
        if (!pin.compact && percent && fabs(scale*100 - percent) < .5)
            item.state = NSControlStateValueOn;
        if (!percent) [options addItem:NSMenuItem.separatorItem];
    }
}
