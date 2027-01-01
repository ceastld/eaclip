#pragma once

// Run in the offscreen canvas harness. Never consult the installed profile.
static int rseSmokeStrokeAndNumber(id white) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
    v.source = white;
    v.overlay = YES;
    v.toolPresets = [RSEToolPresets new];
    [v configure];
    v.selection = v.full;
    v.tool = RSEHighlight;
    [v refresh];
    [v layoutSubtreeIfNeeded];
    RSEBarButton *freehand = (RSEBarButton *)[v visibleCommand:RSEBarFreehand];
    RSEBarButton *straight = (RSEBarButton *)[v visibleCommand:RSEBarStraight];
    if (!freehand.image || !freehand.selectedTool || !straight.image || !straight.enabled ||
        straight.selectedTool || NSIntersectsRect(straight.frame,freehand.frame)) return 3101;
    RSEBlendCommit stale = v.blendCommit;
    [v pressStripButton:straight];
    if (stale(RSEBarFreehand) || !v.blendCommit(RSEBarAlpha) || v.currentOpacity != 38 ||
        v.history.count || ![[v.toolPresets style:RSEHighlight][@"stroke"] boolValue]) return 3102;

    CGPoint start = CGPointMake(112,140), raw = CGPointMake(248,168);
    RSEMark *line = rseEffectFixture(RSEHighlight,start,start);
    [v applyInkToMark:line];
    [v beginMark:line shift:NO];
    [v dragMarkTo:CGPointMake(196,214) shift:NO];
    [v dragMarkTo:raw shift:NO];
    if (line.path || !CGPointEqualToPoint(line.end,raw) || v.blendCommit(RSEBarFreehand)) return 3103;
    [v flagsChanged:rseSmokeReturn(56,NSEventModifierFlagShift,NO)];
    if (fabs(line.end.y-start.y) > .01 || line.end.x < 200) return 3104;
    [v flagsChanged:rseSmokeReturn(56,0,NO)];
    if (!CGPointEqualToPoint(line.end,raw)) return 3105;
    [v commit:line];
    if (!rseHit(line,CGPointMake(180,154),0) || rseHit(line,CGPointMake(196,214),0)) return 3106;

    // The compact menu has the same preset, and changing it must not touch
    // the existing line, the blending style, or the canvas undo history.
    [v setFrameSize:NSMakeSize(400,610)];
    [v refresh];
    [v layoutSubtreeIfNeeded];
    NSMenu *menu = [v highlighterMenu:YES];
    NSMenuItem *draw = [menu itemWithTag:RSEBarFreehand];
    if (![v visibleCommand:RSEBarStroke].enabled || !draw.enabled ||
        [menu itemWithTag:RSEBarStraight].state != NSControlStateValueOn) return 3107;
    [v chooseHighlighterBlend:draw];
    [v chooseHighlighterBlend:[menu itemWithTag:RSEBarStraight]];
    RSEMark *trace = rseEffectFixture(RSEHighlight,start,start);
    [v applyInkToMark:trace];
    [v beginMark:trace shift:NO];
    [v dragMarkTo:CGPointMake(196,214) shift:NO];
    [v dragMarkTo:raw shift:YES];
    if (trace.path.count != 2 || rseGripLayout(@[trace]).endpoints ||
        v.marks.firstObject != line || v.history.count != 1 || v.currentOpacity != 38) return 3108;
    [v invoke:RSECancel];
    if (v.draft || v.currentOpacity != 38 || v.multiplyState != NSControlStateValueOff) return 3109;

    [v setFrameSize:NSMakeSize(1200,750)];
    v.tool = RSEEdit;
    v.picks = @[line];
    [v refresh];
    [v layoutSubtreeIfNeeded];
    if ([v visibleCommand:RSEBarStraight] || v.blendCommit(RSEBarStraight) ||
        [v resizeAt:raw] != RSEGripEnd) return 3110;
    [v pickAt:raw doubleClick:NO];
    [v dragPickTo:CGPointMake(284,146) shift:YES];
    if (v.resizeGrip != RSEGripEnd || !v.preview.count) return 3111;
    [v finishDrag:YES];
    RSEMark *edited = v.picked;
    if (v.history.count != 2 || edited == line || !rseStraightHighlight(edited) ||
        !CGPointEqualToPoint(edited.start,start) || fabs(edited.end.y-start.y)>.01 ||
        !CGPointEqualToPoint(line.end,raw) || rseMarkOpacity(edited) != 38) return 3112;
    [v invoke:RSEUndo];
    if (v.picked != line) return 3113;
    [v invoke:RSERedo];
    if (v.picked != edited) return 3114;
    RSEMark *turned = rseTurned(@[edited],RSEObjectRight90).firstObject;
    if (!turned) return 3115;
    RSEGripLayout old = rseGripLayout(@[turned]);
    CGPoint target = rseaAdd(old.start,CGPointMake(23,12),1);
    RSEMark *moved = rseChangeEndpoint(turned,YES,target);
    if (!moved || rseaDist(rseGripLayout(@[moved]).start,target)>.01 ||
        rseaDist(rseGripLayout(@[moved]).end,old.end)>.01) return 3115;
    RSEMark *mask = rseEffectFixture(RSECover,CGPointMake(162,128),CGPointMake(184,155));
    if (rseResizeAllowed(@[edited],@[edited,mask],v.full,nil)) return 3116;

    v.picks = nil;
    v.tool = RSENumber;
    [v refresh];
    [v layoutSubtreeIfNeeded];
    RSEBarButton *bold = (RSEBarButton *)[v visibleCommand:RSEBarBold];
    if (!bold.selectedTool || !bold.enabled || ![v visibleCommand:RSEBarFamily].enabled ||
        [v visibleCommand:RSEBarItalic] || v.typographyCommit(RSEBarUnderline,nil)) return 3120;
    RSEMark *number = rseEffectFixture(RSENumber,CGPointMake(350,238),CGPointMake(350,238));
    number.label = @"12";
    [v applyInkToMark:number];
    if (number.regular || number.fontFamily) return 3121;
    [v pressStripButton:bold];
    NSString *family = nil;
    for (NSString *name in @[@"Menlo",@"Helvetica",@"Courier",@"Helvetica Neue"]) {
        RSEMark *candidate = [RSEMark new];
        if (rseSetFamily(candidate,name) && ![candidate.plainFace isEqual:candidate.boldFace]) {
            family = name;
            break;
        }
    }
    if (!family || !v.typographyCommit(RSEBarFamily,family) || [v.toolPresets style:RSEText]) return 3122;
    NSData *json = [NSJSONSerialization dataWithJSONObject:@{@"version":@1,@"tools":v.toolPresets.styles}
        options:0 error:NULL];
    NSDictionary *profile = rsepDecode(json);
    if (![profile isEqual:v.toolPresets.styles] || ![profile[@"serial"][@"family"] isEqual:family] ||
        ![profile[@"serial"][@"regular"] boolValue]) return 3123;
    [v applyInkToMark:number];
    NSFont *plain = rseLabelStyle(number)[NSFontAttributeName];
    if (!number.regular || ![plain.familyName isEqual:family] ||
        ![plain.fontName isEqual:number.plainFace]) return 3124;
    number.colour = NSColor.blackColor;
    number.fontSize = 28;
    RSEMark *second = [number copy];
    second.start = second.end = NSMakePoint(420,238);
    second.label = @"13";
    [v commit:number];
    [v commit:second];
    v.tool = RSEEdit;
    v.picks = @[number,second];
    NSUInteger before = v.history.count;
    RSETypographyCommit change = v.typographyCommit;
    if (!change(RSEBarBold,nil) || change(RSEBarBold,nil) || v.history.count != before+1 ||
        v.picks.count != 2 || v.picked.regular || v.picks[0].regular ||
        ![v.toolPresets.styles isEqual:profile]) return 3125;
    NSFont *heavy = rseLabelStyle(v.picked)[NSFontAttributeName];
    if (![heavy.fontName isEqual:second.boldFace]) return 3126;
    CGImageRef base = (__bridge CGImageRef)white;
    CGRect crop = CGRectMake(48,36,480,360);
    NSData *ink = rseFinishPixels(rseRender(base,crop,v.marks));
    [v invoke:RSEUndo];
    if (v.picked != second || [ink isEqual:rseFinishPixels(rseRender(base,crop,v.marks))]) return 3127;
    [v invoke:RSERedo];
    if (!ink.length || ![ink isEqual:rseFinishPixels(rseRender(base,crop,v.marks))]) return 3128;
    RSEPinDocument *doc = nil;
    id pixels = rsePinPixels(base,crop,v.marks,nil,nil,(RSFStyle){0},RSEPin,NO,RSEPinDocumentLimit,&doc);
    if (!pixels || doc.marks.count != 3 || !rseStraightHighlight(doc.marks[0]) ||
        ![doc.marks[2].label isEqual:@"13"] || ![doc.marks[2].fontFamily isEqual:family] ||
        ![ink isEqual:rseFinishPixels(pixels)]) return 3129;
    RSECanvas *pin = [[RSECanvas alloc] initWithFrame:v.frame];
    pin.source = pixels;
    pin.applyToPin = ^NSString *(CGImageRef image, NSData *png, RSEPinDocument *layers, BOOL sensitive) {
        return nil;
    };
    [pin configure];
    if (!rseResumePin(pin,doc) || !rseGripLayout(@[pin.marks.firstObject]).endpoints ||
        ![ink isEqual:rseFinishPixels(rseRender((__bridge CGImageRef)pin.source,pin.full,pin.marks))])
        return 3130;
    pin.picks = @[pin.marks.lastObject];
    if (!pin.typographyCommit(RSEBarBold,nil) || !pin.picked.regular) return 3131;
    [pin invoke:RSEUndo];
    if (pin.picked.regular) return 3132;
    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(404,226),CGPointMake(430,244));
    v.marks = [v.marks arrayByAddingObject:cover];
    if (v.canStyleText || v.typographyCommit(RSEBarBold,nil) ||
        rseBuildPinDocument(base,crop,v.marks,RSEPinDocumentLimit)) return 3133;
    puts("Highlighter stroke modes, endpoint editing and number fonts passed protected layered pin checks.");
    return 0;
}
