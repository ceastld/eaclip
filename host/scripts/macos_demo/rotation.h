#pragma once

// Record a real selection drag and the angle controls. No display or
// pasteboard access. All frames come from the unshown editor window.
static int ecRotationDemo(RSEWindow *window, id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
    v.overlay = YES;
    v.toolPresets = [RSEToolPresets new];
    v.source = source;
    window.contentView = v;
    [v configure];
    v.selection = NSMakeRect(76,42,1048,568);
    [v invoke:RSEEdit];
    CGPoint text = CGPointMake(849,195);
    RSEMark *note = rseEffectFixture(RSEText,text,text);
    note.colour = ecPosterInk(0x103454);
    note.fontSize = 39;
    note.label = @"海岛日游";
    [v commit:note];
    v.picks = v.marks;
    [v refresh];
    [v layoutSubtreeIfNeeded];
    RSETurnControl control;
    if (!rseTurnControl(v,v.picks,&control) || !NSEqualRects(v.frameForImage,v.bounds)) return 50;
    CGPoint pointer = control.knob;
    NSButton *field = nil, *preset = nil;
    for (int i=0; i<144; ++i) {
        @autoreleasepool {
            if (i < 12) {
                pointer.x = control.knob.x + (11-i)*4;
                pointer.y = control.knob.y + (11-i)*6;
            } else if (i == 12) {
                [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,pointer.x,pointer.y)];
                if (!v.rotating) return 51;
            } else if (i < 37) {
                CGFloat degrees = -38*(1-cos((i-12)*M_PI/24))/2;
                pointer = rseTurnProbePoint(control,degrees);
                [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,pointer.x,pointer.y)];
            } else if (i == 37) {
                [v flagsChanged:rseSmokeDigit(@"",NSEventModifierFlagShift,NO)];
                if (v.preview.firstObject.rotation != -45) return 52;
            } else if (i == 48) {
                [v flagsChanged:rseSmokeDigit(@"",0,NO)];
            } else if (i > 48 && i <= 60) {
                pointer = rseTurnProbePoint(control,-38+(i-48)*1.25);
                [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,pointer.x,pointer.y)];
            } else if (i == 61) {
                [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,pointer.x,pointer.y)];
                [v layoutSubtreeIfNeeded];
                if (v.picked.rotation != -23 || v.rotating) return 53;
                field = [v visibleCommand:RSEBarAngle];
                if (!field.enabled) return 54;
            } else if (i > 68 && i <= 86) {
                NSPoint center = [field convertPoint:NSMakePoint(NSMidX(field.bounds),NSMidY(field.bounds)) toView:v];
                pointer = rseaAdd(pointer,rseaAdd(center,pointer,-1),1./(87-i));
            } else if (i == 87) {
                if (![field sendAction:field.action to:field.target] || v.captureBar.flyoutOwner != field) return 55;
                preset = (NSButton *)[v.captureBar.flyout viewWithTag:RSEBarAngleFirst+3];
                if (!preset.enabled) return 56;
            } else if (i >= 98 && i <= 109) {
                NSPoint center = [preset convertPoint:NSMakePoint(NSMidX(preset.bounds),NSMidY(preset.bounds)) toView:v];
                pointer = rseaAdd(pointer,rseaAdd(center,pointer,-1),1./(110-i));
            } else if (i == 114) {
                if (![preset sendAction:preset.action to:preset.target] || v.picked.rotation != 45 ||
                    v.captureBar.flyout) return 57;
            } else if (i == 132) {
                [v invoke:RSEUndo];
                if (v.picked.rotation != -23) return 58;
            }
            ecDemoFrame(v,@"turn",i,pointer,(i >= 12 && i < 61) || i == 87 || i == 114);
        }
    }
    return 0;
}
