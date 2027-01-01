#pragma once

// Run on the capture, image and pin rows left by the ordinary editing smoke.
// The fixture starts with legacy #808080, not one of the shared presets.
static int rseSmokeWatermarkColours(RSECanvas *v) {
    RSWatermark *initial = v.watermark;
    NSUInteger history = v.history.count;
    NSDictionary *styles = v.toolPresets.styles.copy;
    NSColor *ink = v.activeInk;
    NSUInteger index = v.colourIndex;
    [v invoke:RSEWatermark];
    RSEWatermarkRow *row = v.watermarkRow;
    RSEWatermarkColourButton *colour = nil;
    NSMutableArray<RSEBarButton *> *buttons = [NSMutableArray array];
    for (NSView *child in row.subviews) {
        if ([child isKindOfClass:RSEWatermarkColourButton.class]) colour = (id)child;
        else if ([child isKindOfClass:RSEBarButton.class] && [(RSEBarButton *)child action] == @selector(pick:))
            [buttons addObject:(RSEBarButton *)child];
    }
    if (!row.ready || initial.rgb != 0x808080 || !colour.selectedTool || colour.collapsed ||
        rseColourRGB(colour.swatch) != initial.rgb || buttons.count != 8) return 4350;
    for (uint32_t i=0;i<8;i++) {
        RSEBarButton *b = buttons[i];
        if (b.hidden || b.selectedTool || rseColourRGB(b.swatch) != rustshot_property_swatch(i)) return 4351;
    }
    for (NSNumber *width in @[@604,@603,@415,@414,@367,@366,@336]) {
        [row arrange:width.doubleValue];
        if (NSWidth(row.bounds) > width.doubleValue || colour.hidden ||
            colour.collapsed != buttons.firstObject.hidden) return 4352;
        for (NSView *child in row.subviews) {
            if (child.hidden) continue;
            if (!NSContainsRect(row.bounds,child.frame)) return 4353;
            for (NSView *other in row.subviews)
                if (other != child && !other.hidden && NSIntersectsRect(child.frame,other.frame)) return 4354;
        }
    }
    NSMenu *menu = [row choices:colour];
    if (!colour.collapsed || menu.numberOfItems != 13 || [menu itemWithTitle:@"#808080"].state != NSControlStateValueOn ||
        ![menu itemWithTitle:rseBarText(@"自定义颜色…",@"Custom color…")]) return 4355;
    for (uint32_t i=0;i<10;i++) {
        NSMenuItem *item = [menu itemAtIndex:i];
        if (!item.image || ![item.title isEqual:[NSString stringWithFormat:@"#%06X",rustshot_property_colour(i)]])
            return 4356;
    }
    [row pick:buttons[0]]; // Collapsed swatches cannot deliver a delayed click.
    [row choose:[menu itemWithTitle:@"#808080"]];
    if (v.watermark != initial || v.history.count != history) return 4357;
    [row choose:[menu itemAtIndex:4]];
    RSWatermark *cyan = v.watermark;
    [row choose:[menu itemAtIndex:8]];
    if (v.watermark != cyan || cyan.rgb != rustshot_property_colour(4) || cyan.opacity != initial.opacity ||
        cyan.angle != initial.angle || v.history.count != history+1) return 4358;

    [row arrange:NSWidth(v.bounds)-24];
    RSEBarButton *red = buttons[0];
    if (!colour.selectedTool || colour.collapsed || red.hidden) return 4359;
    [row input:@"候选" marked:YES at:NSProcessInfo.processInfo.systemUptime];
    [row pick:red];
    if (row.colourForm || v.watermark != cyan) return 4360;
    [row finish];
    v.captureBar.moving = YES;
    [row pick:red];
    v.captureBar.moving = NO;
    if (v.watermark != cyan || ![red sendAction:red.action to:red.target]) return 4361;
    [v layoutSubtreeIfNeeded];
    RSWatermark *chosen = v.watermark;
    [row pick:red];
    if (chosen.rgb != rustshot_property_swatch(0) || v.watermark != chosen || !red.selectedTool ||
        colour.selectedTool || v.history.count != history+2) return 4362;

    RSEColourForm *form = row.colourForm;
    void (^complete)(NSModalResponse) = [row colourCompletion:form];
    form.hex.stringValue = @"#12ABEF";
    [form controlTextDidChange:nil];
    form.dragging = YES;
    complete(NSModalResponseCancel);
    complete(NSModalResponseOK);
    if (form.dragging || v.watermark != chosen || v.history.count != history+2) return 4363;
    RSEPinAccess *access = v.pinAccess;
    complete = [row colourCompletion:form];
    v.pinAccess = [RSEPinAccess new];
    v.pinAccess.revoked = YES;
    complete(NSModalResponseOK);
    v.pinAccess = access;
    if (v.watermark != chosen) return 4364;
    [row finish];
    complete = [row colourCompletion:form];
    complete(NSModalResponseOK);
    RSWatermark *custom = v.watermark;
    if (custom.rgb != 0x12abef || custom.opacity != initial.opacity || custom.size != initial.size ||
        ![custom.text isEqual:initial.text] || v.history.count != history+3) return 4365;
    [v invoke:RSEUndo];
    [v layoutSubtreeIfNeeded];
    [row pick:buttons[1]];
    if (v.watermark != chosen || v.watermarkRow == row) return 4366;
    [v invoke:RSERedo];
    [v layoutSubtreeIfNeeded];
    if (v.watermark != custom || ![ink isEqual:v.activeInk] || v.colourIndex != index ||
        ![styles isEqual:v.toolPresets.styles] || v.marks.count) return 4367;

    // Styling an empty field prepares the next stamp, without creating ink.
    row = v.watermarkRow;
    [row clearText:nil];
    [row finish];
    history = v.history.count;
    form = row.colourForm;
    form.hex.stringValue = @"#3176A9";
    [form controlTextDidChange:nil];
    form.opacity.integerValue = 57;
    [form slide:form.opacity];
    complete = [row colourCompletion:form];
    complete(NSModalResponseOK);
    if (v.watermark || v.history.count != history || form.opacity.minValue != 1) return 4368;
    [row input:@"新水印" marked:NO at:NSProcessInfo.processInfo.systemUptime];
    if (v.watermark.rgb != 0x3176a9 || v.watermark.opacity != 57 ||
        v.history.count != history+1 || v.colourIndex != index || ![ink isEqual:v.activeInk]) return 4369;
    return 0;
}

static int rseSmokeWatermarkRow(id source) {
    for (NSUInteger scenario=0; scenario<3; ++scenario) @autoreleasepool {
        RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
        v.overlay = scenario == 0;
        v.source = source;
        if (scenario == 2)
            v.applyToPin = ^NSString *(CGImageRef image, NSData *png, RSEPinDocument *doc, BOOL sensitive) { return nil; };
        [v configure];
        v.selection = v.full;
        v.toolLayout = [RSEToolLayout fromProfile:@{@"tools":@[@"pen",@"text"],@"grouped":@YES}];
        v.tool = RSENumber;
        NSDictionary *profile = v.toolLayout.profile;
        [v refresh];
        [v layoutSubtreeIfNeeded];
        [v invoke:RSEWatermark];
        RSEBarButton *active = (RSEBarButton *)[v visibleCommand:RSEWatermark];
        if (!active.selectedTool || !active.image || active.superview != v.bar ||
            [v visibleCommand:RSENumber] || ![[v stripOptions:active] containsObject:@(RSEText)] ||
            ![v.toolLayout.profile isEqual:profile] || ![[v.toolLayout preferred:@(RSEText)] isEqual:@(RSENumber)])
            return 4025;
        RSEWatermarkRow *row = v.watermarkRow;
        if (!row.ready || !row.field.usesSingleLineMode || row.field.stringValue.length ||
            NSWidth(row.field.frame) != 168 || row.superview != v.captureBar.properties) return 4000+(int)scenario;
        [row input:@"  " marked:NO at:0];
        if (v.history.count || v.watermark) return 4003;
        [row input:@"候选" marked:YES at:1];
        if (![row.displayStamp.text isEqual:@"候选"] || v.watermark || v.history.count) return 4004;
        [row finish];
        if (row.displayStamp || v.watermark || v.history.count) return 4005;
        row.field.stringValue = @"预览";
        [row controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification object:row.field]];
        RSWatermark *first = v.watermark;
        if (![first.text isEqual:@"预览"] || v.history.count != 1 || first.opacity != 30) return 4006;
        NSData *saved = rseWatermarkPixels(source,v.full,@[],first);
        [row input:@"未确认的文字" marked:YES at:2];
        [v refresh];
        [v layoutSubtreeIfNeeded];
        if (row != v.watermarkRow || v.watermark != first || v.history.count != 1 ||
            ![saved isEqual:rseWatermarkPixels(source,v.full,@[],v.watermark)] ||
            [saved isEqual:rseWatermarkPixels(source,v.full,@[],row.displayStamp)]) return 4007;
        [row input:@"预览\r\n图📌" marked:NO at:3];
        if (![v.watermark.text isEqual:@"预览 图📌"] || ![row.field.stringValue isEqual:v.watermark.text] ||
            v.history.count != 2 || v.history.lastObject.oldWatermark != first) return 4008;
        [row input:@"定稿" marked:NO at:5];
        if (v.history.count != 2 || ![v.watermark.text isEqual:@"定稿"]) return 4009;
        [row finish];
        if (![row.field.stringValue isEqual:@"定稿"]) return 4010;
        NSMenuItem *angle = nil;
        for (RSEBarButton *button in row.subviews) {
            if (![button isKindOfClass:RSEBarButton.class] || button.action != @selector(popup:)) continue;
            NSMenu *menu = [row choices:button];
            if ((angle = [menu itemWithTitle:@"45°"])) break;
        }
        if (!angle) return 4011;
        [row choose:angle];
        RSWatermark *turned = v.watermark;
        if (turned.angle != 45 || ![turned.text isEqual:@"定稿"] || v.history.count != 3) return 4012;
        [v invoke:RSEUndo];
        [v layoutSubtreeIfNeeded];
        if (v.watermarkRow == row || row.superview || v.watermark.angle != -30 || v.undone.count != 1) return 4013;
        [row choose:angle];
        [row input:@"迟到" marked:NO at:8];
        if (v.watermark.angle != -30 || ![v.watermark.text isEqual:@"定稿"] || v.undone.count != 1) return 4014;
        [v invoke:RSERedo];
        [v layoutSubtreeIfNeeded];
        row = v.watermarkRow;
        if (v.watermark != turned || ![row.field.stringValue isEqual:@"定稿"]) return 4015;
        NSString *huge = [@"" stringByPaddingToLength:4097 withString:@"A" startingAtIndex:0];
        [row input:huge marked:NO at:9];
        if (v.watermark != turned || v.history.count != 3 || ![row.field.stringValue isEqual:@"定稿"]) return 4016;
        [row clearText:nil];
        if (v.watermark || row.field.stringValue.length || v.history.count != 4) return 4017;
        [v invoke:RSEUndo];
        [v layoutSubtreeIfNeeded];
        if (v.watermark != turned || ![v.watermarkRow.field.stringValue isEqual:@"定稿"]) return 4018;
        row = v.watermarkRow;
        [row arrange:336];
        if (NSWidth(row.bounds) > 336 || NSWidth(row.field.frame) != 120) return 4019;
        for (NSView *button in row.subviews) {
            if (button.hidden) continue;
            if (!NSContainsRect(row.bounds,button.frame)) return 4020;
            for (NSView *other in row.subviews)
                if (button != other && !other.hidden && NSIntersectsRect(button.frame,other.frame)) return 4021;
        }
        [v invoke:RSEEdit];
        [v layoutSubtreeIfNeeded];
        [row clearText:nil];
        if (v.watermarkRow || row.superview || v.watermark != turned || v.marks.count) return 4022;
        if (![v visibleCommand:RSENumber] || [v visibleCommand:RSEWatermark] ||
            ![v.toolLayout.profile isEqual:profile]) return 4026;
        int colours = rseSmokeWatermarkColours(v);
        if (colours) return colours;
    }
    // The Finish button refuses first responder. It can reclaim the canvas
    // from its own field editor only, and must never publish marked text.
    RSEWindow *window = [[RSEWindow alloc] initWithContentRect:NSMakeRect(0,0,880,600)
        styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    @try {
        RSESaveProbe *v = [[RSESaveProbe alloc] initWithFrame:window.contentView.bounds];
        v.source = source;
        v.overlay = YES;
        window.contentView = v;
        [v configure];
        v.onFinish = RSQFinishCopy;
        v.selection = v.full;
        [v refresh];
        [v layoutSubtreeIfNeeded];
        [v invoke:RSEWatermark];
        RSEWatermarkRow *row = v.watermarkRow;
        [row.field selectText:nil];
        if (window.visible || !row.field.currentEditor || window.firstResponder != row.field.currentEditor) return 4023;
        [row input:@"未确认" marked:YES at:1];
        [v press:(NSButton *)[v.bar viewWithTag:RSEComplete]];
        if (v.emissions != 1 || v.command != RSECopy || v.watermark || row.displayStamp ||
            v.history.count || window.firstResponder != v) return 4024;
    } @finally { [window close]; }
    puts("Watermark fields shared capture, image and pin controls, kept composition out of export and rejected stale edits.");
    puts("Watermark dialogs retained bilingual drafts, validated ranges and ignored composition keys.");
    puts("The active watermark used the text slot without changing its saved tool.");
    puts("Watermark colors shared the toolbar palette and protected custom drafts, cancellation and pin edits.");
    return 0;
}
