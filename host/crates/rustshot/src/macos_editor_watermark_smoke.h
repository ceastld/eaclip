#pragma once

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
    return 0;
}
