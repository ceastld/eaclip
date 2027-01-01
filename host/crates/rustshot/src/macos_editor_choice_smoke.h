#pragma once

// Drive the capture and image editor through the visible property buttons.
// No system menu is shown. The legacy paths retain their own command tests.
static int rseSmokeChoicePanels(id source) {
    for (NSNumber *capture in @[@YES,@NO]) {
        RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
        v.overlay = capture.boolValue;
        v.source = source;
        v.toolPresets = [RSEToolPresets new];
        [v configure];
        v.selection = v.full;
        RSEStrip *bar = v.captureBar;
        BOOL (^send)(NSButton *) = ^BOOL(NSButton *b) {
            return b.enabled && !b.hidden && [b sendAction:b.action to:b.target];
        };
        RSEBarButton *(^field)(NSInteger) = ^RSEBarButton *(NSInteger tag) {
            [v refresh];
            [v layoutSubtreeIfNeeded];
            return (RSEBarButton *)[v visibleCommand:tag];
        };
        RSEStrip *(^open)(NSInteger) = ^RSEStrip *(NSInteger tag) {
            RSEBarButton *button = field(tag);
            if (bar.flyout || !send(button) || bar.flyoutOwner != button ||
                ![v currentPropertyPopup:bar.flyout]) return nil;
            return bar.flyout;
        };
        RSEChoiceRow *(^option)(NSInteger) = ^RSEChoiceRow *(NSInteger index) {
            RSEStrip *popup = bar.flyout;
            if (popup.propertyKind != RSEPopupChoice || popup.subviews.count != 2 ||
                !NSEqualSizes(popup.bounds.size,NSMakeSize(164,74)) ||
                NSIntersectsRect(bar.frame,popup.frame) || NSIntersectsRect(bar.properties.frame,popup.frame) ||
                !NSContainsRect(v.bounds,popup.frame)) return nil;
            RSEChoiceRow *row = (RSEChoiceRow *)popup.subviews[index];
            if (![row isKindOfClass:RSEChoiceRow.class] || !row.image || !row.title.length ||
                !NSContainsRect(popup.bounds,row.frame) ||
                NSIntersectsRect(row.frame,popup.subviews[1-index].frame)) return nil;
            return row;
        };
        v.tool = RSEPen;
        uint32_t color = rseColourRGB(v.activeInk);
        RSEInkButton *ink = (RSEInkButton *)field(RSEColour);
        if (![ink isKindOfClass:RSEInkButton.class] || ink.collapsed || NSWidth(ink.frame) != 26 ||
            bar.properties.subviews.count < 9 || bar.properties.subviews[8] != ink) return 4440;
        BOOL known = NO;
        for (uint32_t i=0;i<8;++i) {
            RSEBarButton *swatch = (RSEBarButton *)bar.properties.subviews[i];
            uint32_t rgb = rustshot_property_swatch(i);
            known |= rgb == color;
            if (swatch.tag != RSEBarSwatch || rseColourRGB(swatch.swatch) != rgb ||
                swatch.selectedTool != (rgb == color) || NSWidth(swatch.frame) != 26 ||
                NSMaxX(swatch.frame) != NSMinX(bar.properties.subviews[i+1].frame)) return 4441;
        }
        if (known == ink.customRGB || rseColourRGB(ink.swatch) != color) return 4442;
        RSEBarButton *retired = (RSEBarButton *)bar.properties.subviews[3];
        RSEStrip *popup = open(RSEBarOpacity);
        RSEParameterForm *form = (RSEParameterForm *)popup.subviews.firstObject;
        if (![form isKindOfClass:RSEParameterForm.class] || form.spec.kind != RSEWheelOpacity ||
            !form.spec.integer || form.spec.count != 3 || form.choices[1].tag != 1) return 4370;
        [form choose:form.choices[1]];
        if (v.currentOpacity != 100 || form.draft != 65) return 4371;
        [form confirm:nil];
        if (bar.flyout || v.currentOpacity != 65 || rseColourRGB(v.activeInk) != color ||
            [[v.toolPresets style:RSEPen][@"opacity"] integerValue] != 65 || v.history.count) return 4372;
        v.tool = RSEBox;
        if (!field(RSEBarOutlineShape).selectedTool || !send(field(RSEBarSolidShape)) || !v.figureFilled ||
            !send(field(RSEBarOutlineShape)) || v.figureFilled || v.history.count) return 4373;

        // The standalone image header and the native window both start at 480.
        [v setFrameSize:NSMakeSize(v.overlay ? 400 : 480,760)];
        v.tool = RSEHighlight;
        // Distinguish a missing toolbar target from a placement failure or
        // an incorrectly selected row, including which host presented it.
        int base = v.overlay ? 4400 : 4420;
        RSEBarButton *stroke = field(RSEBarStroke);
        if (bar.legacy || v.imageControls == v.overlay || !stroke || stroke.hidden) return base;
        if (!stroke.enabled || bar.flyout || bar.properties.hidden) return base+1;
        if (![[stroke.cell representedObject] isEqual:v.annotationContext]) return base+2;
        if (NSIsEmptyRect([v propertyPopupFrame:stroke kind:RSEPopupChoice])) return base+3;
        if (!send(stroke) || bar.flyoutOwner != stroke || !bar.flyout) return base+4;
        if (![v currentPropertyPopup:bar.flyout]) return base+5;
        if (bar.flyout.propertyKind != RSEPopupChoice || bar.flyout.subviews.count != 2) return base+6;
        if (!option(0) || !option(1)) return base+7;
        if (!option(0).selectedTool || option(1).tag != RSEBarStraight) return 4374;
        [v keyDown:rseSmokeReturn(125,0,NO)];
        if (!option(1).keyboardFocus || !option(0).selectedTool || option(1).selectedTool) return 4375;
        [v keyDown:rseSmokeReturn(36,0,NO)];
        if (bar.flyout || ![[v.toolPresets style:v.tool][@"stroke"] boolValue] || v.history.count) return 4376;
        if (!open(RSEBarBlend) || !option(0).selectedTool) return 4377;
        RSEChoiceRow *old = option(1);
        [v keyDown:rseSmokeReturn(53,0,NO)];
        if (bar.flyout || v.currentOpacity != 100 || !open(RSEBarStroke)) return 4378;
        popup = bar.flyout;
        if (!send(old) || bar.flyout != popup || !option(1).selectedTool || !send(option(0))) return 4379;
        if (!open(RSEBarBlend) || !send(option(1)) || v.currentOpacity != 38 ||
            v.multiplyState != NSControlStateValueOff || v.history.count) return 4380;

        RSEMark *box = rseEffectFixture(RSEBox,NSMakePoint(60,44),NSMakePoint(230,170));
        box.opacity = @44;
        box.weight = 9;
        v.tool = RSEEdit;
        v.marks = v.picks = @[box];
        if (!open(RSEBarFillChoice) || !option(0).selectedTool || !send(option(1)) ||
            !v.picked.filled || v.history.count != 1) return 4381;
        [v invoke:RSEUndo];
        if (v.picked != box || !open(RSEArrowStyle) || !option(0).selectedTool ||
            !send(option(1)) || !v.picked.dashed || v.history.count != 1) return 4382;
        [v invoke:RSEUndo];
        if (v.picked != box || !open(RSEArrowStyle)) return 4383;
        old = option(1);
        v.selection = NSInsetRect(v.full,4,4);
        if (!send(old) || bar.flyout || v.picked != box || v.history.count) return 4384;
        v.selection = v.full;
        ink = (RSEInkButton *)field(RSEColour);
        if (!ink.collapsed || bar.properties.subviews.firstObject != ink ||
            [bar.properties viewWithTag:RSEBarSwatch] || !NSContainsRect(v.bounds,bar.properties.frame)) return 4443;
        if (NSWidth(ink.frame) >= 76 && ![ink.title isEqual:@"44%"]) return 4444;
        if (retired.superview || !send(retired) || v.history.count || v.picked != box) return 4445;
        if (field(RSEBarOpacity) || !open(RSEColour) || bar.flyout.propertyKind != RSEPopupColourOpacity)
            return 4385;
        NSButton *opacity = (NSButton *)[bar.flyout viewWithTag:RSEBarOpacity];
        if (![opacity.title isEqual:@"44%"] || !send(opacity) || bar.flyoutOwner.tag != RSEColour ||
            bar.flyout.propertyKind != RSEPopupNumber) return 4386;
        form = (RSEParameterForm *)bar.flyout.subviews.firstObject;
        if (![form isKindOfClass:RSEParameterForm.class] || form.seed != 44) return 4387;
        form.value.stringValue = @"9"; // equal to the width, different from the current opacity
        [form confirm:nil];
        if (bar.flyout || rseMarkOpacity(v.picked) != 9 || v.picked.weight != 9 ||
            v.picked.colour != box.colour || v.history.count != 1) return 4388;
        [v invoke:RSEUndo];
        if (v.picked != box) return 4389;

        [v setFrameSize:NSMakeSize(1200,750)];
        RSEMark *pen = rseEffectFixture(RSEOval,NSMakePoint(270,210),NSMakePoint(410,300));
        pen.opacity = @71;
        pen.colour = NSColor.systemRedColor;
        pen.dashed = YES;
        v.marks = v.picks = @[box,pen];
        if (!open(RSEArrowStyle) || option(0).state != NSControlStateValueMixed ||
            option(1).state != NSControlStateValueMixed) return 4390;
        [bar dismiss];
        popup = open(RSEBarOpacity);
        form = (RSEParameterForm *)popup.subviews.firstObject;
        if (!form || !form.mixed || form.value.stringValue.length) return 4391;
        form.value.stringValue = @"0";
        [form confirm:nil];
        if (v.history.count != 1 || v.picks.count != 2 || rseMarkOpacity(v.picks[0]) ||
            rseMarkOpacity(v.picks[1]) || !v.picks[1].dashed || v.picks[1].colour != pen.colour) return 4392;
        [v invoke:RSEUndo];
        if (v.marks[0] != box || v.marks[1] != pen || v.history.count) return 4393;
        RSEMark *cover = rseEffectFixture(RSECover,NSMakePoint(70,60),NSMakePoint(90,90));
        v.marks = @[box,cover];
        v.picks = @[box];
        if (field(RSEBarOpacity).enabled || [v parameterFormFor:RSEWheelOpacity]) return 4394;
        v.picks = nil;
        v.tool = RSECover;
        if (field(RSEBarOpacity) || [v parameterFormFor:RSEWheelOpacity] || v.currentOpacity != 100) return 4395;
    }
    puts("Toolbar choices kept shared row geometry, mixed styles, keyboard actions and stale clicks on both canvases.");
    puts("Ink opacity moved between toolbar and palette without changing colors, size or redaction coverage.");
    puts("The shared ink and watermark control kept eight complete swatches or one compact color field on both canvases.");
    return 0;
}
