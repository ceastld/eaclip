// Private RSECanvas methods. Wheel gestures adjust the active tool's defaults
// or edit a selection, never both. Core input is in unscaled image pixels.
- (RSEBoxCorners)drawingCornersFor:(RSETool)tool {
    if (tool == RSEHighlightBox)
        return rseLinkedCorners([[self.toolPresets style:tool][@"radiusE5"] doubleValue]/100000.);
    return self.boxCorners;
}
- (CGFloat)wheelValue:(uint32_t)parameter mark:(RSEMark *)m {
    RSETool tool = m ? m.tool : self.tool;
    switch (parameter) {
        case RSEWheelWidth: return m ? rseInkWidth(m) : self.weight * (tool == RSEHighlight ? 5 : 1);
        case RSEWheelFont: return m ? rseFontSize(m) :
            (rsepSize([self.toolPresets style:tool],YES) ?: MAX(14,self.weight*5));
        case RSEWheelOpacity: return m ? rseMarkOpacity(m) : self.highlighterOpacity;
        default: return 0;
    }
}
- (void)wheelNotice:(uint32_t)parameter {
    RSEMark *m = self.picked;
    if (self.effectTool == RSESpotlight) {
        NSString *label = parameter == RSEWheelOpacity ? rseBarText(@"暗度",@"Dimming") :
            parameter == RSEWheelRadius ? rseBarText(@"圆角",@"Radius") : rseBarText(@"边框线宽",@"Border width");
        self.hint.stringValue = [NSString stringWithFormat:@"%@  %g%@",label,
            [self spotValue:parameter mark:self.draft ?: m],parameter == RSEWheelOpacity ? @"%" : @" px"];
        return;
    }
    if (parameter == RSEWheelRadius) {
        if (self.draft) m = self.draft;
        if (!rseCornerTool(m.tool)) for (RSEMark *item in self.picks)
            if (rseCornerTool(item.tool)) { m = item; break; }
        RSEBoxCorners c = m ? m.corners : [self drawingCornersFor:self.tool];
        if ((m ? m.tool : self.tool) == RSEHighlightBox) {
            self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"圆角  %g px",@"Radius  %g px"),c.values[0]];
            return;
        }
        self.hint.stringValue = [NSString stringWithFormat:
            rseBarText(@"圆角（左上 / 右上 / 右下 / 左下）  %g / %g / %g / %g px",
                       @"Corners (TL / TR / BR / BL)  %g / %g / %g / %g px"),
            c.values[0],c.values[1],c.values[2],c.values[3]];
    } else {
        NSString *label = parameter == RSEWheelFont ? rseBarText(@"字号",@"Font size") :
            parameter == RSEWheelOpacity ? rseBarText(@"不透明度",@"Opacity") : rseBarText(@"粗细",@"Width");
        self.hint.stringValue = [NSString stringWithFormat:@"%@  %g%@",
            label,[self wheelValue:parameter mark:m],parameter == RSEWheelOpacity ? @"%" : @" px"];
    }
}
// Return NO only for an unavailable route. A half-notch or a value at the
// limit still belongs to this tool and must never resize a screenshot.
- (BOOL)wheelParameterAt:(NSPoint)point delta:(CGFloat)delta precise:(BOOL)precise
                   flags:(NSEventModifierFlags)flags time:(NSTimeInterval)time {
    BOOL shift = (flags & NSEventModifierFlagShift) != 0;
    BOOL control = (flags & NSEventModifierFlagControl) != 0;
    BOOL spotlight = self.effectTool == RSESpotlight;
    BOOL roundDraft = shift && self.draft && self.tool == self.draft.tool &&
        rseCornerTool(self.tool) && !self.picks.count && self.canChangeDrawingParameters;
    if ((!self.overlay && !(flags & NSEventModifierFlagOption)) ||
        (flags & NSEventModifierFlagCommand) || (control && !spotlight) ||
        !delta || !isfinite(delta) || !isfinite(time) || !self.source ||
        !(spotlight ? self.canAdjustSpots : (roundDraft || self.canArrangeTools)) ||
        self.rendering || self.marquee || self.stitchJob || self.pinAccess.revoked ||
        self.captureBar.flyout || self.captureBar.moving || self.automatic || self.regionAction ||
        (self.window && (!self.window.isKeyWindow || self.window.firstResponder != self)) ||
        !NSPointInRect(point,self.viewport) || !NSPointInRect(point,self.frameForImage) ||
        [self overCaptureUI:point] || (!self.hint.hidden && NSPointInRect(point,self.hint.frame))) return NO;

    NSRect image = self.frameForImage;
    NSPoint pixel = NSMakePoint((point.x-NSMinX(image))/self.scale,(point.y-NSMinY(image))/self.scale);
    if (![self containsSelectedPoint:pixel] ||
        rseTouchesMask(CGRectMake(floor(pixel.x),floor(pixel.y),1,1),self.marks,nil)) return NO;

    NSArray<RSEMark *> *picks = self.picks;
    if (picks.count && self.tool != RSEEdit) return NO;
    // Pick a supported route even when the primary item is a label.
    RSETool tool = picks.count ? self.picked.tool : self.tool;
    if (shift && !rseCornerTool(tool) && (self.hasCornerTarget || self.hasHighlightRadius))
        tool = self.hasCornerTarget ? RSEBox : RSEHighlightBox;
    uint32_t parameter = rustshot_editor_wheel_value(rsepKeys()[@(tool)].UTF8String,shift,control,0,0).parameter;
    if (!parameter || (!picks.count && parameter == RSEWheelWidth &&
        rseFigure(tool) && self.figureFilled)) return NO;
    for (RSEMark *m in picks) {
        if (rseProtected(m) || m.cut) return NO;
        if (spotlight) continue;
        if (m.tool == RSESpotlight) return NO;
        if (parameter == RSEWheelRadius && !rseCornerTool(m.tool)) continue;
        // Different types of pen/line can be adjusted together, but mixing
        // a label and a shape must not silently change two different units.
        if ((parameter == RSEWheelWidth && m.filled) ||
            rustshot_editor_wheel_value(rsepKeys()[@(m.tool)].UTF8String,shift,control,0,0).parameter != parameter)
            return NO;
    }

    RSEWheelBurst *burst = self.parameterWheel;
    if (!burst || burst.parameter != parameter || burst.tool != tool || burst.targets != picks ||
        burst.revision != self.editRevision || !NSEqualRects(self.selection,burst.crop) ||
        time < burst.time || time-burst.time > .45) {
        burst = [RSEWheelBurst new];
        burst.tool = tool;
        burst.parameter = parameter;
        burst.revision = self.editRevision;
        burst.crop = self.selection;
        burst.targets = picks;
        self.parameterWheel = burst;
    }
    burst.time = time;
    float fraction = burst.remainder;
    int32_t steps = rustshot_editor_wheel_steps(&fraction,precise ? delta/14. : delta);
    burst.remainder = fraction;
    if (!steps) return YES;
    if (spotlight) {
        if (![self changeSpotlight:parameter value:0 steps:steps wheel:burst]) {
            self.parameterWheel = nil;
            self.hint.stringValue = rseBarText(@"请让聚光区域避开遮盖和孔洞。",
                @"Keep spotlights clear of protected regions and cutouts.");
            return YES;
        }
        burst.revision = self.editRevision;
        burst.targets = self.picks;
        [self wheelNotice:parameter];
        return YES;
    }

    // Verify original and proposed ink, including glyph bounds after changing
    // the font, rotated strokes, polygon holes and immutable privacy layers.
    if (picks.count && !rseGroupSafe(self,picks)) {
        self.parameterWheel = nil;
        return YES;
    }
    NSMutableArray<RSEMark *> *next = [picks mutableCopy];
    for (NSUInteger i=0; i<MAX((NSUInteger)1,picks.count); i++) {
        RSEMark *m = picks.count ? picks[i] : (roundDraft ? self.draft : nil);
        RSETool kind = m ? m.tool : tool;
        NSString *key = rsepKeys()[@(kind)];
        if (parameter == RSEWheelRadius) {
            if (!rseCornerTool(kind)) continue;
            RSEBoxCorners current = m ? m.corners : [self drawingCornersFor:kind], adjusted = current;
            if (!rseValidShapeCorners(kind,current)) return YES;
            for (int k=0;k<4;k++) {
                RSEWheelValue out = rustshot_editor_wheel_value(key.UTF8String,true,false,current.values[k],steps);
                if (out.parameter != RSEWheelRadius) return YES;
                adjusted.values[k] = out.value;
            }
            if (rseSameCorners(adjusted,current)) continue;
            if (roundDraft) {
                // The drag owns this change until mouse-up. Escape discards
                // it together with the shape and keeps the next tool preset.
                if (rseResizeAllowed(@[m],self.marks,self.selection,self.shape)) m.corners = adjusted;
                self.needsDisplay = YES;
            } else if (m) {
                RSEMark *copy = [m copy];
                copy.corners = adjusted;
                next[i] = copy;
            } else if (kind == RSEHighlightBox) {
                [self rememberParameters:@{@"radiusE5":@(lround(adjusted.values[0]*100000.))}];
            } else {
                [self rememberParameters:rsepCornerFields(adjusted)];
                self.boxCorners = rsepCorners([self.toolPresets style:tool]);
            }
            continue;
        }
        CGFloat current = [self wheelValue:parameter mark:m];
        RSEWheelValue out = rustshot_editor_wheel_value(key.UTF8String,false,false,current,steps);
        if (out.parameter != parameter) return YES;
        if (out.value == current) continue;
        if (m) {
            RSEMark *copy = [m copy];
            if (parameter == RSEWheelWidth) copy.weight = out.value / (kind == RSEHighlight ? 5. : 1.);
            else if (parameter == RSEWheelFont) copy.fontSize = out.value;
            else copy.opacity = @((NSUInteger)out.value);
            next[i] = copy;
        } else {
            [self rememberParameters:parameter == RSEWheelOpacity ? @{@"opacity":@((NSUInteger)out.value)} :
                rsepSizeFields(parameter == RSEWheelFont,out.value)];
            if (parameter == RSEWheelOpacity) self.highlighterOpacity = (NSUInteger)out.value;
        }
    }
    if (!picks.count) {
        [self refresh];
    } else if (![picks isEqualToArray:next]) {
        if (!rseGroupSafe(self,next)) {
            self.parameterWheel = nil;
            self.hint.stringValue = rseBarText(@"调整后的标注须在选区内，并避开遮盖、打码和孔洞。",
                @"Keep adjusted annotations inside the selection and clear of protected areas and holes.");
            return YES;
        }
        NSUInteger revision = self.editRevision;
        [self updateMarks:rseReplacing(self.marks,picks,next) picks:next wheel:burst];
        if (self.editRevision == revision) { self.parameterWheel = nil; return YES; }
        burst.revision = self.editRevision;
        burst.targets = self.picks;
    }
    [self wheelNotice:parameter];
    return YES;
}
