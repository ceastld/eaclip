// RSECanvas implementation. Original buttons stay the single command source
// for validation, language, document state, undo, shortcuts and menu actions.
- (NSButton *)commandForTag:(NSInteger)tag {
    return (NSButton *)[self.bar viewWithTag:tag];
}
- (NSButton *)visibleCommand:(NSInteger)tag {
    NSButton *button = [self commandForTag:tag];
    if (button && (!button.hidden || !self.captureBar)) return button;
    if (!self.captureBar) return nil;
    for (RSEStrip *panel in @[self.captureBar.properties,self.captureBar.selectionStrip]) {
        NSButton *proxy = (NSButton *)[panel viewWithTag:tag];
        if (proxy && !panel.hidden) return proxy;
    }
    if (self.captureBar.footer && !self.captureBar.footer.hidden)
        return (NSButton *)[self.captureBar.footer viewWithTag:tag];
    return nil;
}
- (BOOL)overCaptureUI:(NSPoint)p {
    if (self.bar.hidden) return NO;
    if (NSPointInRect(p,self.bar.frame)) return YES;
    RSEStrip *bar = self.captureBar;
    return bar && ((!bar.properties.hidden && NSPointInRect(p,bar.properties.frame)) ||
        (!bar.selectionStrip.hidden && NSPointInRect(p,bar.selectionStrip.frame)) ||
        (bar.footer && !bar.footer.hidden && NSPointInRect(p,bar.footer.frame)) ||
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
    NSArray *selection = self.overlay ? @[] : @[@(RSEPolygon),@(RSERegions),@(RSEFinish)];
    for (NSArray *section in @[selection,@[@(RSESelect),@(RSELasso),@(RSEPicker),@(RSEFigures),@(RSEArrowStyle),
                                  @(RSEWatermark),@(RSEObjects),@(RSEEffect),@(RSESmart)],
                               @[@(RSECode),@(RSETable),@(RSEQuickSave),@(RSECopyAndSave),@(RSECopy)],
                               (self.overlay ? @[] : @[@(RSECancel)])]) {
        if (!section.count) continue;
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
            if (button.tag == RSEObjects) [menu addItem:[self annotationItem:RSEBarClearMarks]];
        }
    }
    [self appendViewCommands:menu];
    return menu;
}
// Font-family menus build the names only when opened. The four glyph buttons
// use the same bundled icons, order and labels as the Windows property strip.
- (BOOL)textTargets {
    if (!self.picks.count) return self.tool == RSEText || self.tool == RSENumber;
    if (self.tool != RSEEdit) return NO;
    for (RSEMark *m in self.picks) if (!rseSizeLabel(m) || m.cut) return NO;
    return YES;
}
- (NSInteger)lastGlyph {
    // Mixed text/number selections expose just their common attributes.
    if (self.tool == RSENumber) return RSEBarBold;
    for (RSEMark *m in self.picks) if (m.tool == RSENumber) return RSEBarBold;
    return RSEBarStrike;
}
- (BOOL)canStyleText {
    return self.textTargets && self.source && self.canArrangeTools && !NSIsEmptyRect(self.selection) &&
        !self.pinAccess.revoked && !self.regionAction && !self.automatic && !self.stitchJob &&
        !self.marquee && !self.rendering && (!self.picks.count || rseGroupSafe(self,self.picks));
}
- (NSControlStateValue)glyphState:(NSInteger)tag {
    if (!self.picks.count) {
        BOOL value = [[self.toolPresets style:self.tool][rseGlyphField(tag)] boolValue];
        return (tag == RSEBarBold ? !value : value) ? NSControlStateValueOn : NSControlStateValueOff;
    }
    BOOL value = rseGlyphOn(self.picked,tag);
    for (RSEMark *m in self.picks) if (rseGlyphOn(m,tag) != value) return NSControlStateValueMixed;
    return value ? NSControlStateValueOn : NSControlStateValueOff;
}
- (NSString *)currentTextFamily {
    if (!self.picks.count) {
        NSString *stored = [self.toolPresets style:self.tool][@"family"];
        return stored && [NSFontManager.sharedFontManager.availableFontFamilies containsObject:stored] ? stored : @"";
    }
    NSString *family = self.picked.fontFamily ?: @"";
    for (RSEMark *m in self.picks) if (![family isEqual:(m.fontFamily ?: @"")]) return nil;
    return family;
}
- (RSETypographyCommit)typographyCommit {
    NSWindow *owner = self.window;
    NSUInteger revision = self.editRevision;
    RSETool tool = self.tool;
    NSArray *marks = self.marks, *picks = self.picks;
    NSDictionary *style = [self.toolPresets style:tool];
    NSRect crop = self.selection;
    id source = self.source;
    RSShape *shape = self.shape;
    return ^BOOL(NSInteger tag, NSString *family) {
        if (tag < RSEBarFamily || tag > self.lastGlyph || !self.canStyleText ||
            self.editRevision != revision || self.source != source || self.marks != marks ||
            self.picks != picks || self.tool != tool || self.shape != shape || !NSEqualRects(self.selection,crop) ||
            [self.toolPresets style:tool] != style ||
            self.window != owner || (owner && (!owner.visible || owner.contentView != self))) return NO;
        BOOL font = tag == RSEBarFamily;
        RSEMark *face = nil;
        BOOL on = NO;
        if (font) {
            face = [RSEMark new];
            if (![family isKindOfClass:NSString.class] || !rseSetFamily(face,family)) {
                self.hint.stringValue = rseBarText(@"此字体不可用，请选择其他本机字体。",
                    @"This font is unavailable. Choose another installed font.");
                return NO;
            }
        } else on = [self glyphState:tag] != NSControlStateValueOn;
        self.parameterWheel = nil;
        if (!picks.count) {
            NSDictionary *changes = font ? @{@"family":family} :
                @{rseGlyphField(tag):@((int)(tag == RSEBarBold ? !on : on))};
            [self rememberParameters:changes];
            [self refresh];
            return YES;
        }
        NSMutableArray *next = [picks mutableCopy];
        for (NSUInteger i=0;i<picks.count;i++) {
            RSEMark *m = picks[i];
            if (font ? [(m.fontFamily ?: @"") isEqual:family] : rseGlyphOn(m,tag) == on) continue;
            RSEMark *copy = [m copy];
            if (font) {
                copy.fontFamily = face.fontFamily;
                copy.plainFace = face.plainFace;
                copy.boldFace = face.boldFace;
            } else rseSetGlyph(copy,tag,on);
            next[i] = copy;
        }
        if ([picks isEqualToArray:next]) return YES;
        if (!rseGroupSafe(self,next)) {
            self.hint.stringValue = rseBarText(@"调整后的文字或序号须位于选区内并避开遮盖、打码和孔洞。",
                @"Keep text and numbers within the selection and clear of masks and cutouts.");
            return NO;
        }
        [self replacePicks:next];
        return self.editRevision != revision;
    };
}
- (RSEFontMenu *)fontMenu:(BOOL)compact {
    RSEFontMenu *menu = [[RSEFontMenu alloc] initWithTitle:rseBarText(@"文字样式",@"Text style")];
    menu.autoenablesItems = NO;
    menu.commit = self.typographyCommit;
    NSMenu *families = menu;
    if (compact) {
        NSMenuItem *font = [menu addItemWithTitle:rseBarText(@"字体",@"Font") action:NULL keyEquivalent:@""];
        families = [[NSMenu alloc] initWithTitle:font.title];
        families.autoenablesItems = NO;
        font.submenu = families;
        [menu addItem:NSMenuItem.separatorItem];
        for (NSInteger tag=RSEBarBold; tag<=self.lastGlyph; tag++) {
            NSMenuItem *item = [menu addItemWithTitle:rseGlyphName(tag,YES) action:@selector(choose:) keyEquivalent:@""];
            item.target = menu;
            item.tag = tag;
            item.image = rseSharedIcon(@(tag));
            item.state = [self glyphState:tag];
        }
    }
    NSString *current = self.currentTextFamily;
    for (NSString *name in [@[@""] arrayByAddingObjectsFromArray:rseLocalFamilies()]) {
        NSMenuItem *item = [families addItemWithTitle:name.length ? name : rseSystemFontTitle()
            action:@selector(choose:) keyEquivalent:@""];
        item.target = menu;
        item.tag = RSEBarFamily;
        item.representedObject = name;
        item.state = [current isEqual:name] ? NSControlStateValueOn : NSControlStateValueOff;
        if (!name.length) [families addItem:NSMenuItem.separatorItem];
    }
    return menu;
}

#import "macos_editor_property_popup.h"
#import "macos_editor_choice_popup.h"
#import "macos_editor_angle.h"
#import "macos_editor_finish_controls.h"

// Mixed selections keep the preset popup so changing a head never
// implicitly normalizes the other end of every selected arrow.
- (RSEArrowKind)barArrowKind {
    if (!self.picks.count) return self.tool == RSELine ? RSEALine : self.arrowKind;
    for (RSEMark *mark in self.picks) if (rseArrowTool(mark.tool)) return rseKind(mark);
    return RSEAClassic;
}
- (NSInteger)arrowCommand:(NSInteger)tag {
    if (tag == RSEBarStraighten) return RSEAStraighten;
    if (tag == RSEBarSolidLine) return RSEASolid;
    if (tag == RSEBarDashedLine) return RSEADashed;
    if (self.picks.count > 1 || tag < RSEBarEndNone || tag > RSEBarHeadDart) return -1;
    return rustshot_arrow_segment((uint32_t)self.barArrowKind,(uint32_t)(tag-RSEBarEndNone));
}
- (void)configureArrowButton:(RSEBarButton *)item {
    NSInteger tag = item.tag;
    RSEArrowKind kind = self.barArrowKind;
    item.enabled = self.canStyleArrows;
    item.glyphSize = 16;
    NSString *title;
    if (tag == RSEBarArrowPreset) {
        item.image = rseArrowPreview(kind);
        title = [self.arrowMenu itemWithTag:kind].title;
        if (self.picks.count > 1) title = rseBarText(@"箭头样式",@"Arrow style");
    } else {
        NSInteger action = [self arrowCommand:tag];
        item.enabled &= action >= 0;
        if (tag >= RSEBarEndNone && tag <= RSEBarHeadDart) {
            title = @[
                rseBarText(@"无箭头",@"No arrow"),rseBarText(@"单箭头",@"Single"),rseBarText(@"双箭头",@"Double"),
                rseBarText(@"开口",@"Open"),rseBarText(@"实心",@"Solid"),rseBarText(@"尖尾",@"Dart")
            ][tag-RSEBarEndNone];
            if (action < 0) title = kind == RSEADart ?
                rseBarText(@"尖尾箭头只能单向",@"Dart arrows are one-way") :
                rseBarText(@"先选单箭头或双箭头",@"Choose single or double first");
            item.selectedTool = action == kind;
        } else if (tag == RSEBarStraighten) {
            title = rseBarText(@"拉直",@"Straighten");
            item.enabled &= [self.arrowMenu itemWithTag:action].enabled;
        } else {
            title = tag == RSEBarSolidLine ? rseBarText(@"实线",@"Solid") : rseBarText(@"虚线",@"Dashed");
            BOOL dashed = self.picked ? self.picked.dashed : self.dashed;
            item.selectedTool = (tag == RSEBarDashedLine) == dashed;
            if (tag == RSEBarDashedLine && kind == RSEADart) {
                item.enabled = NO;
                title = rseBarText(@"尖尾箭头不支持虚线",@"Dart arrows are solid");
            }
        }
    }
    item.toolTip = item.accessibilityLabel = title;
}

- (void)pressStripButton:(RSEBarButton *)item {
    RSEStrip *bar = self.captureBar;
    if (!item.enabled || bar.hidden || self.window.attachedSheet || !item.superview ||
        (item.superview != bar.flyout && item.superview != bar.properties && item.superview != bar.selectionStrip))
        return;
    self.finishClick = (RSEFinishClick){0};
    if ((item.tag == RSEFinish || item.tag == RSEBarStyle) &&
        (item.superview != bar.selectionStrip || bar.selectionStrip.hidden ||
         ![[item.cell representedObject] isEqual:self.finishAnchorContext])) return;
    if (item.tag == RSEFinish) {
        if (self.canPickFinish) {
            if (!self.currentFinishPicker)
                [self stripHover:RSEHoverShow key:rseHoverKey(item) timer:0];
            if (self.currentFinishPicker) return;
        }
        // Keep the detailed sheet available when the selection is masked
        // or there is no safe space for a floating row.
    }
    if (item.tag == RSEBarAngle) { [self toggleAnglePopup:item]; return; }
    if (bar.flyout.propertyContext && bar.flyoutOwner == item) { [bar dismiss]; return; }
    [bar dismiss];
    if (item.tag == RSEColour && item.superview == bar.properties) {
        if ([[item.cell representedObject] isEqual:self.annotationContext]) [self showColourPopup:item];
        return;
    }
    if (item.tag == RSEBarOpacity || item.tag == RSEBarSolidShape || item.tag == RSEBarOutlineShape ||
        rseArrowButton(item.tag) || (rseChoiceOwner(item.tag) && (item.tag != RSEArrowStyle || !self.draft))) {
        if (item.superview != bar.properties || bar.properties.hidden ||
            ![[item.cell representedObject] isEqual:self.annotationContext]) return;
        if (item.tag == RSEBarOpacity) [self editParameterFor:RSEWheelOpacity];
        else if (rseArrowButton(item.tag) && item.tag != RSEBarArrowPreset) {
            NSInteger command = [self arrowCommand:item.tag];
            if (self.canStyleArrows && command >= 0)
                [self chooseArrow:[self.arrowMenu itemWithTag:command]];
        } else if (item.tag == RSEBarSolidShape || item.tag == RSEBarOutlineShape) {
            NSInteger mode = item.tag == RSEBarSolidShape ? RSEFilled : RSEOutline;
            [self chooseFigure:[self.figureMenu itemWithTag:mode]];
        } else [self showPropertyChoices:item];
        return;
    }
    if (item.tag >= RSEBarFamily && item.tag <= RSEBarTypography) {
        if (item.superview != bar.properties || !self.canStyleText) return;
        if (item.tag == RSEBarFamily || item.tag == RSEBarTypography)
            [[self fontMenu:item.tag == RSEBarTypography] popUpMenuPositioningItem:nil
                atLocation:NSMakePoint(0,NSMinY(item.bounds)) inView:item];
        else self.typographyCommit(item.tag,nil);
    } else if (item.tag == RSEBarSmooth) {
        if (item.superview == bar.properties && !bar.properties.hidden) [self toggleSmooth];
    } else if (rseHighlighterCommand(item.tag)) {
        if (item.superview != bar.properties || bar.properties.hidden || !self.canBlend) return;
        self.blendCommit(item.tag);
    } else if (item.tag == RSEBarEditText) {
        if (item.superview == bar.properties && !bar.properties.hidden &&
            [[item.cell representedObject] isEqual:self.annotationContext])
            [self performAnnotationCommand:RSEBarEditText];
    } else if (item.tag == RSEBarDeleteVertex) {
        if (item.superview == bar.properties && !bar.properties.hidden &&
            [item isKindOfClass:RSEVertexButton.class] && ((RSEVertexButton *)item).choice == self.chosenVertex)
            rseDeleteVertex(self);
    } else if (item.tag == RSEBarSize) {
        [self editSelectionSize:item];
    } else if (item.tag == RSEUniformRadius) {
        if (item.superview == bar.properties && !bar.properties.hidden &&
            (self.canAdjustSpots || (self.hasHighlightRadius && self.canEditCorners)) &&
            [[item.cell representedObject] isEqual:self.annotationContext])
            [self editParameterFor:RSEWheelRadius];
    } else if (item.tag == RSEBoxRadius) {
        [self editCorners];
    } else if (item.tag == RSEToolbarMore) {
        [[self captureMoreMenu] popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:item];
    } else if (item.tag == RSEBarSwatch) {
        if (!self.allowsCustomColour || item.superview != bar.properties || bar.properties.hidden ||
            ![[item.cell representedObject] isEqual:self.annotationContext]) return;
        RSEColourForm *form = [[RSEColourForm alloc] initWithColour:self.activeInk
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
    RSEBarButton *item = tag == RSEBarDeleteVertex ? [[RSEVertexButton alloc] initWithFrame:NSZeroRect] :
        tag == RSEFinish ? [[RSFLookButton alloc] initWithFrame:NSZeroRect] :
        tag == RSEColour ? [[RSEInkButton alloc] initWithFrame:NSZeroRect] :
        (tag == RSEBarAngle || tag == RSEBarOpacity) ? [[RSEValueButton alloc] initWithFrame:NSZeroRect] :
        [[RSEBarButton alloc] initWithFrame:NSZeroRect];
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
    if (rseChoiceOwner(tag) || rseArrowButton(tag) || tag == RSEBarOpacity || tag == RSEBarOutlineShape || tag == RSEBarSolidShape)
        [item.cell setRepresentedObject:self.annotationContext];
    if (tag == RSEBarOpacity) {
        [self configureInkOpacity:item];
    } else if (tag == RSEBarFillChoice || tag == RSEBarOutlineShape || tag == RSEBarSolidShape) {
        BOOL filled = self.picked ? self.picked.filled : self.figureFilled;
        BOOL compact = tag == RSEBarFillChoice;
        BOOL solid = compact ? filled : tag == RSEBarSolidShape;
        item.image = rseSharedIcon(@(solid ? RSEBarSolidShape : RSEBarOutlineShape));
        item.enabled = self.canChooseFigure && self.canChangeAnnotations;
        item.selectedTool = !compact && filled == solid;
        item.accessibilityLabel = item.toolTip = solid ? rseBarText(@"填充",@"Fill") : rseBarText(@"描边",@"Outline");
    } else if (tag >= RSEBarFamily && tag <= RSEBarTypography) {
        item.enabled = self.canStyleText;
        if (tag == RSEBarFamily) {
            NSString *name = self.currentTextFamily;
            NSString *label = !name ? rseBarText(@"混合字体",@"Mixed fonts") : name.length ? name : rseSystemFontTitle();
            item.title = [rseShortFamily(label) stringByAppendingString:@" ⌄"];
            item.toolTip = item.accessibilityLabel = label;
        } else if (tag == RSEBarTypography) {
            item.toolTip = item.accessibilityLabel = rseBarText(@"字体与字形",@"Font and style");
        } else {
            NSControlStateValue state = [self glyphState:tag];
            item.selectedTool = state == NSControlStateValueOn;
            NSString *title = rseGlyphName(tag,YES);
            item.toolTip = item.accessibilityLabel = state == NSControlStateValueMixed ?
                [title stringByAppendingString:rseBarText(@"（混合）",@" (mixed)")] : title;
        }
    } else if (tag == RSEBarSmooth) {
        item.enabled = self.canSmooth;
        NSControlStateValue state = self.smoothState;
        item.selectedTool = state == NSControlStateValueOn;
        RSETool tool = self.picked ? self.picked.tool : self.tool;
        NSString *title = self.picks.count > 1 ? rseBarText(@"平滑线条",@"Smooth strokes") :
            tool == RSEPen ? rseBarText(@"保角平滑",@"Smooth pen · Preserve corners") :
            rseBarText(@"平滑折线",@"Smooth polyline");
        item.toolTip = item.accessibilityLabel = state == NSControlStateValueMixed ?
            [title stringByAppendingString:rseBarText(@"（混合）",@" (mixed)")] : title;
    } else if (tag == RSEBarStroke || tag == RSEBarStraight || tag == RSEBarFreehand) {
        item.enabled = self.canBlend && self.tool == RSEHighlight && !self.picks.count;
        BOOL straight = [[self.toolPresets style:RSEHighlight][@"stroke"] boolValue];
        if (tag == RSEBarStroke) item.title = rseBarText(@"笔迹 ⌄",@"Stroke ⌄");
        else item.selectedTool = straight == (tag == RSEBarStraight);
        NSInteger mode = tag == RSEBarStroke ? (straight ? RSEBarStraight : RSEBarFreehand) : tag;
        item.accessibilityLabel = [self blendTitle:mode];
        item.toolTip = [self strokeTip:mode];
    } else if (tag == RSEBarBlend || tag == RSEBarMultiply || tag == RSEBarAlpha) {
        item.enabled = self.canBlend;
        NSControlStateValue state = self.multiplyState;
        NSString *label = [self blendTitle:tag];
        if (tag == RSEBarBlend) {
            item.title = rseBarText(@"叠加 ⌄",@"Blend ⌄");
            label = state == NSControlStateValueMixed ? rseBarText(@"叠加方式",@"Blend") :
                [self blendTitle:state == NSControlStateValueOn ? RSEBarMultiply : RSEBarAlpha];
        } else {
            item.selectedTool = state != NSControlStateValueMixed &&
                ((state == NSControlStateValueOn) == (tag == RSEBarMultiply));
        }
        item.accessibilityLabel = item.toolTip = state == NSControlStateValueMixed ?
            [label stringByAppendingString:rseBarText(@"（混合）",@" (mixed)")] : label;
    } else if (rseArrowButton(tag)) {
        [self configureArrowButton:item];
    } else if (tag == RSEArrowStyle) {
        RSEMark *target = self.draft ?: self.picked;
        if (self.picks.count && !rseDashTool(target.tool)) {
            for (RSEMark *mark in self.picks) if (rseDashTool(mark.tool)) { target = mark; break; }
        }
        BOOL dashed = target ? target.dashed : self.dashed;
        item.image = rseSharedIcon(@(dashed ? RSEBarLineDash : RSEBarLineSolid));
        item.accessibilityLabel = item.toolTip = dashed ?
            rseBarText(@"线型 · 虚线",@"Line style · Dashed") : rseBarText(@"线型 · 实线",@"Line style · Solid");
    } else if (tag == RSEFigures && NSWidth(self.bounds) < 480) {
        item.image = rseSharedIcon(@(self.picked ? self.picked.tool : self.tool)) ?: source.image;
    } else if (tag == RSEBarAngle) {
        [item.cell setRepresentedObject:self.annotationContext];
        item.enabled = self.canOpenAngle;
        item.title = self.stripAngleTitle;
        NSString *name = self.picks.count > 1 ? rseBarText(@"主项角度",@"Primary angle") :
                                                rseBarText(@"角度",@"Angle");
        item.accessibilityLabel = item.toolTip = [NSString stringWithFormat:@"%@  %@",name,item.title];
    } else if (tag == RSEBarEditText) {
        item.enabled = self.canReopenText;
        [item.cell setRepresentedObject:self.annotationContext];
        item.toolTip = item.accessibilityLabel = rseBarText(@"编辑文字    F2",@"Edit Text    F2");
    } else if (tag == RSEBarDeleteVertex) {
        ((RSEVertexButton *)item).choice = self.chosenVertex;
        item.enabled = rseCanDeleteVertex(self);
        item.toolTip = item.accessibilityLabel = item.enabled ? rseBarText(@"删除顶点    Delete",@"Delete point    Delete") :
            self.picked.path.count == 1 ? rseBarText(@"折线至少保留两个顶点",@"Keep at least two points on a polyline.") :
            rseBarText(@"删除顶点 · 先在折线上点选一个顶点",@"Delete point · Select a point on the polyline first.");
    } else if (tag == RSEBarSeparator) {
        item.enabled = NO;
        [item setAccessibilityElement:NO];
    } else if (tag == RSERegions) {
        item.title = @"＋";
        item.image = nil;
    } else if (tag == RSEBarSize) {
        item.enabled = self.allowsSelectionSize;
        [item.cell setRepresentedObject:self.sizeInputContext];
        item.title = [NSString stringWithFormat:@"%.0f × %.0f  ⌄",NSWidth(self.selection),NSHeight(self.selection)];
        item.accessibilityLabel = item.title;
        item.toolTip = self.selectionSizeTip;
    } else if (tag == RSEFinish) {
        item.image = nil;
        [self configureFinishTrigger:(RSFLookButton *)item];
    } else if (tag == RSEBarStyle) {
        [item.cell setRepresentedObject:self.finishAnchorContext];
        item.accessibilityLabel = item.toolTip = [NSString stringWithFormat:rseBarText(@"调整“%@”",@"Adjust %@"),
                                                   rsfLookTitles()[self.finishLook]];
    } else if (tag == RSEUniformRadius) {
        [item.cell setRepresentedObject:self.annotationContext];
        item.image = nil;
        BOOL spot = self.effectTool == RSESpotlight;
        BOOL mixed = NO;
        float radius = 0;
        RSEParameterSpec spec = {0};
        item.enabled = [self parameterSpec:&spec value:&radius mixed:&mixed kind:RSEWheelRadius];
        if (spot && self.draft) radius = self.draft.spotRadius;
        NSString *amount = mixed ? @"—" : [NSString stringWithFormat:@"%.4g",radius];
        item.title = [NSString stringWithFormat:!spot && NSWidth(self.bounds)<420 ?
            @"R %@" : rseBarText(@"圆角 %@",@"R %@"),amount];
        NSString *name = spot ? rseBarText(@"聚光灯圆角",@"Spotlight radius") :
            self.hasCornerTarget ? rseBarText(@"统一圆角",@"Corner radius") : rseBarText(@"高亮框圆角",@"Highlight radius");
        item.accessibilityLabel = [NSString stringWithFormat:@"%@ %@",name,
            mixed ? rseBarText(@"混合",@"Mixed") : amount];
        item.toolTip = [item.accessibilityLabel stringByAppendingString:self.overlay ?
            rseBarText(@" · 按住 ⇧ 滚动调整",@" · ⇧-scroll to adjust") :
            rseBarText(@" · 按住 ⌥⇧ 滚动调整",@" · ⌥⇧-scroll to adjust")];
    } else if (tag == RSEEffect && self.effectTool == RSESpotlight) {
        [item.cell setRepresentedObject:self.annotationContext];
        item.image = nil;
        __weak RSECanvas *weak = self;
        __weak RSEBarButton *button = item;
        item.secondaryClick = ^{
            RSECanvas *v = weak;
            RSEBarButton *anchor = button;
            if (v.canAdjustSpots && anchor.enabled && anchor.superview == v.captureBar.properties)
                [v.effectMenu popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:anchor];
        };
    } else if (tag == RSEBoxRadius) {
        item.enabled = self.canEditCorners;
        item.image = nil;
        item.title = rseBarText(@"圆角",@"Corners");
        item.accessibilityLabel = item.toolTip = rseBarText(@"矩形圆角 · 四角联动或分离",
                                                           @"Rectangle corners · Link or separate");
    } else if (tag == RSEWeight) {
        [item.cell setRepresentedObject:self.annotationContext];
        item.image = nil;
        __weak RSECanvas *weak = self;
        item.secondaryClick = ^{
            RSECanvas *v = weak;
            if (!v || !v.canArrangeTools || ![v commandForTag:RSEWeight].enabled) return;
            RSETool kind = v.picked ? v.picked.tool : v.tool;
            if (kind == RSEHighlightBox || v.picks.count || (kind == RSESpotlight && !v.canAdjustSpots)) return;
            [v invoke:RSEWeight];
        };
    } else if (tag == RSEColour) {
        [item.cell setRepresentedObject:self.annotationContext];
        item.toolTip = [NSString stringWithFormat:@"%@   %@",source.accessibilityHelp ?: @"",
            rseBarText(@"点按选色，右键或 ⇧⌘K 自定义颜色与不透明度。",
                       @"Click for colors. Right-click or press ⇧⌘K for custom color and opacity.")];
        item.swatch = source.contentTintColor;
        item.image = nil;
        item.title = @"";
        __weak RSECanvas *weak = self;
        item.secondaryClick = ^{ [weak.captureBar dismiss]; [weak editColour]; };
    }
    return item;
}
- (CGFloat)stripItemWidth:(NSInteger)tag height:(CGFloat)height {
    // Preserve the numeric angle field at the 360 pt minimum, including
    // the separate smoothing and node actions for a selected polyline.
    if (NSWidth(self.bounds) < 390) {
        if (tag == RSEBarDeleteVertex || tag == RSEBarSmooth) return 30;
        if (tag == RSEObjects) return 32;
    }
    if (tag == RSEBarArrowPreset) return 57;
    if (tag == RSEBarStraighten) return 28;
    if (tag == RSEArrowStyle || (tag == RSEFigures && NSWidth(self.bounds) < 480)) return height-6;
    if (tag == RSEBarOpacity) return 80;
    if (tag == RSEBarAngle) return NSWidth(self.bounds) < 410 ? 56 : 80;
    if (tag == RSEUniformRadius) return self.hasHighlightRadius && NSWidth(self.bounds)<420 ? 46 : 76;
    return tag == RSEBarFamily ? 112 : tag == RSEBarSeparator ? 7 :
        tag == RSEBarSize ? 110 : tag == RSEFinish ? self.finishPlacement.trigger :
        tag == RSEWeight || tag == RSEEffect || tag == RSEFigures ||
        tag == RSEBoxRadius || tag == RSEBarBlend || tag == RSEBarStroke ? 54 : height-6;
}

// The main toolbar, the selection row and the active tool's properties
// have independent hit areas. The canvas between them remains editable.
- (void)fillStrip:(RSEStrip *)panel tags:(NSArray<NSNumber *> *)tags height:(CGFloat)height
        colourWidth:(CGFloat)colourWidth {
    // Reuse buttons during a press. Rebuilding the hierarchy on every
    // tracking/layout pass would discard hover and mouse-up events.
    CGFloat x = 5, side = height-6;
    RSESegmentMetrics segment = rustshot_segment_metrics();
    NSMutableArray *tracks = nil;
    BOOL knownColour = NO;
    RSEInkMetrics ink = rustshot_ink_metrics();
    NSUInteger index = 0;
    for (NSNumber *entry in tags) {
        NSInteger tag = entry.integerValue;
        RSEBarButton *item = [self stripButton:tag size:16];
        CGFloat width = [self stripItemWidth:tag height:height];
        CGFloat gap = tag == RSEBarSwatch ? 0 : 2;
        if (rseArrowSegment(tag)) {
            if (tag == RSEBarEndNone || tag == RSEBarHeadOpen || tag == RSEBarSolidLine) {
                if (!tracks) tracks = [NSMutableArray array];
                CGFloat w = tag == RSEBarSolidLine ? segment.pair : segment.triple;
                CGFloat h = segment.height + 2*segment.padding;
                [tracks addObject:[NSValue valueWithRect:NSMakeRect(x,(height-h)/2,w,h)]];
                x += segment.padding;
            }
            width = segment.width;
            BOOL last = tag == RSEBarEndBoth || tag == RSEBarHeadDart || tag == RSEBarDashedLine;
            gap = last ? segment.padding + segment.outer : segment.gap;
            item.frame = NSMakeRect(x,(height-segment.height)/2,width,segment.height);
        } else if (tag == RSEBarSwatch) {
            NSUInteger i = index;
            [item.cell setRepresentedObject:self.annotationContext];
            item.swatch = rseRGBColour(rustshot_property_swatch((uint32_t)i));
            item.enabled = self.allowsCustomColour;
            item.selectedTool = rseColourRGB(item.swatch) == rseColourRGB([self commandForTag:RSEColour].contentTintColor);
            item.toolTip = [NSString stringWithFormat:@"#%06X",rseColourRGB(item.swatch)];
            item.accessibilityLabel = item.toolTip;
            knownColour |= item.selectedTool;
            width = ink.swatch;
            item.frame = NSMakeRect(x,(height-width)/2,width,width);
        } else if (tag == RSEColour) {
            RSEInkButton *button = (RSEInkButton *)item;
            button.collapsed = index == 0;
            button.customRGB = !button.collapsed && !knownColour;
            button.selectedTool = button.customRGB;
            width = colourWidth;
            if (button.collapsed && width > ink.field) {
                BOOL mixed = NO;
                RSEParameterSpec spec = {0};
                float seed = 0;
                if ([self parameterSpec:&spec value:&seed mixed:&mixed kind:RSEWheelOpacity] && (mixed || seed < 100)) {
                    button.title = mixed ? @"—" : [NSString stringWithFormat:@"%.0f%%",seed];
                    button.accessibilityLabel = [NSString stringWithFormat:@"%@  %@",rseBarText(@"颜色",@"Color"),button.title];
                }
            }
            item.frame = NSMakeRect(x,(height-28)/2,width,28);
        } else {
            item.frame = [item isKindOfClass:RSEValueButton.class] || rseArrowButton(tag) ?
                NSMakeRect(x,(height-28)/2,width,28) : NSMakeRect(x,3,width,side);
        }
        RSEBarButton *old = index < panel.subviews.count ? (RSEBarButton *)panel.subviews[index] : nil;
        id previous = [old.cell representedObject], current = [item.cell representedObject];
        if (old && old.tag == tag && (previous == current || [previous isEqual:current]) && (tag != RSEBarDeleteVertex ||
            ((RSEVertexButton *)old).choice == ((RSEVertexButton *)item).choice)) {
            old.frame = item.frame;
            old.title = item.title;
            old.enabled = item.enabled;
            old.toolTip = item.toolTip;
            old.image = item.image;
            old.swatch = item.swatch;
            if (tag == RSEColour) {
                ((RSEInkButton *)old).collapsed = ((RSEInkButton *)item).collapsed;
                ((RSEInkButton *)old).customRGB = ((RSEInkButton *)item).customRGB;
            }
            if (tag == RSEFinish) {
                ((RSFLookButton *)old).look = ((RSFLookButton *)item).look;
                ((RSFLookButton *)old).sample = ((RSFLookButton *)item).sample;
                item.selectedTool = self.captureBar.flyoutOwner == old;
            }
            old.accessibilityLabel = item.accessibilityLabel;
            old.selectedTool = item.selectedTool || (self.captureBar.flyout.propertyContext && self.captureBar.flyoutOwner == old);
            old.needsDisplay = YES;
        } else if (old) [panel replaceSubview:old with:item];
        else [panel addSubview:item];
        index++;
        x += width + gap;
    }
    while (panel.subviews.count > index) [panel.subviews.lastObject removeFromSuperview];
    if (tracks || panel.segmentTracks) {
        panel.segmentTracks = tracks;
        panel.needsDisplay = YES;
    }
    [panel setFrameSize:index ? NSMakeSize(x+3,height) : NSZeroSize];
    panel.hidden = !index || self.bar.hidden;
}
- (NSArray<NSNumber *> *)stripOptions:(NSButton *)button {
    if (button.tag == RSERecognize) return @[@(RSERecognize),@(RSETable),@(RSECode)];
    for (NSNumber *slot in self.toolLayout.slots) {
        NSArray *members = [self.toolLayout members:slot];
        if (members.count < 2 || (![members containsObject:@(button.tag)] &&
            !(button.tag == RSEWatermark && slot.integerValue == RSEText))) continue;
        if (slot.integerValue == RSEMosaic) return [members arrayByAddingObject:@(RSESmart)];
        if (slot.integerValue == RSEText) return [members arrayByAddingObject:@(RSEWatermark)];
        return members;
    }
    return nil;
}
- (void)stripHover:(uint32_t)event key:(uint32_t)key timer:(uint64_t)token {
    RSEStrip *bar = self.captureBar;
    if (!bar || self.shortcutHelp) return;
    if (bar.flyout.propertyContext) {
        if (event != RSEHoverShow) return;
        [bar dismiss];
    }
    RSEHoverReply reply = rustshot_popup_hover(bar.hover,event,key,token);
    bar.hover = reply.state;
    if (reply.delayMS && self.window) {
        uint64_t generation = reply.state.generation;
        __weak RSECanvas *weak = self;
        __weak RSEStrip *origin = bar;
        __weak NSWindow *owner = self.window;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,(int64_t)reply.delayMS*NSEC_PER_MSEC),
                       dispatch_get_main_queue(),^{
            RSECanvas *view = weak;
            RSEStrip *current = origin;
            NSWindow *window = owner;
            if (!current || view.captureBar != current || current.hover.generation != generation) return;
            if (!window.isKeyWindow || view.window != window || window.contentView != view) {
                [current dismiss];
                return;
            }
            [view stripHover:RSEHoverTimer key:0 timer:generation];
        });
    }
    if (!reply.changed) return;
    [bar detachFlyout];
    uint32_t root = reply.state.open;
    if (!root) return;
    if (root == RSEFinish+1) {
        if (![self openFinishPicker]) [bar dismiss];
        return;
    }
    NSButton *button = [self commandForTag:root-1];
    if (bar.hidden || bar.legacy || bar.moving || bar.superview != self ||
        button.superview != bar || button.hidden || !button.enabled ||
        !self.canArrangeTools || NSIsEmptyRect(self.selection)) { [bar dismiss]; return; }
    NSArray *options = [self stripOptions:button];
    if (options.count < 2) { [bar dismiss]; return; }
    NSRect p = bar.frame, a = bar.properties.frame;
    NSPoint center = [button convertPoint:NSMakePoint(NSMidX(button.bounds),NSMidY(button.bounds)) toView:self];
    CGFloat top = self.overlay ? 0 : 52, bottom = self.overlay ? 0 : 32;
    float main[] = {p.origin.x,p.origin.y-top,p.size.width,p.size.height};
    float avoid[] = {a.origin.x,a.origin.y-top,a.size.width,a.size.height};
    float out[6];
    if (!rustshot_toolbar_popup(NSWidth(self.bounds),NSHeight(self.bounds)-top-bottom,main,
        bar.properties.hidden ? NULL : avoid,center.x,center.y-top,options.count,out)) {
        [bar dismiss];
        return;
    }
    BOOL above = out[5] != 0;
    RSEStrip *flyout = [[RSEStrip alloc] initWithFrame:NSMakeRect(out[0],top+out[1]-(above ? 0 : 8),out[2],out[3]+8)];
    flyout.tipX = out[4];
    flyout.above = above;
    __weak RSECanvas *weak = self;
    __weak RSEStrip *panel = flyout;
    flyout.overPanel = ^(BOOL over) {
        RSECanvas *view = weak;
        if (panel && view.captureBar.flyout == panel)
            [view stripHover:over ? RSEHoverPanelIn : RSEHoverPanelOut key:root timer:0];
    };
    CGFloat x = 5, y = above ? 5 : 13;
    for (NSNumber *tag in options) {
        if (x+32 > out[2]-5) { x = 5; y += 35; }
        RSEBarButton *option = [self stripButton:tag.integerValue size:20];
        option.selectedTool = self.tool == RSEWatermark && [options containsObject:@(RSEWatermark)] ?
            tag.integerValue == RSEWatermark : tag.integerValue == button.tag;
        option.frame = NSMakeRect(x,y,32,32);
        [flyout addSubview:option];
        x += 35;
    }
    bar.flyout = flyout;
    [bar syncPropertiesVisibility];
    bar.flyoutOwner = button;
    [self addSubview:flyout];
}
- (void)showStripOptions:(NSButton *)button {
    if (button.superview == self.captureBar)
        [self stripHover:RSEHoverShow key:rseHoverKey(button) timer:0];
}
- (void)hoverTool:(NSButton *)button entered:(BOOL)entered {
    RSEStrip *bar = self.captureBar;
    if (button.superview != bar || bar.hidden || bar.legacy || bar.moving) return;
    uint32_t key = rseHoverKey(button);
    if (entered) {
        if (!self.canArrangeTools || button.hidden || !button.enabled || NSIsEmptyRect(self.selection) ||
            [self stripOptions:button].count < 2) return;
    } else if (key != bar.hover.overRoot && key != bar.hover.pending && key != bar.hover.open) return;
    [self stripHover:entered ? RSEHoverEnter : RSEHoverExit key:key timer:0];
}

- (NSArray<NSButton *> *)drawingSlots:(NSArray<NSButton *> *)ordered {
    NSMutableArray<NSButton *> *tools = [NSMutableArray array];
    for (NSButton *button in ordered) {
        if (![button isKindOfClass:RSEToolButton.class]) continue;
        // Temporarily present the chosen command in the text group. Keep
        // the preferred text/number tool and customized slot order intact.
        NSButton *shown = button;
        if (self.tool == RSEWatermark && [[self stripOptions:button] containsObject:@(RSEWatermark)])
            shown = [self commandForTag:RSEWatermark] ?: button;
        [tools addObject:shown];
    }
    return tools;
}
- (NSString *)imageToolCaption:(NSButton *)button {
    switch (button.tag) {
        case RSEEdit: return rseBarText(@"选择",@"Select");
        case RSESelect: return rseBarText(@"裁剪",@"Crop");
        case RSERecognize: return rseBarText(@"识别",@"OCR");
        case RSEToolbarMore: return rseBarText(@"更多",@"More");
        case RSEPixelEraser: return rseBarText(@"橡皮擦",@"Eraser");
        case RSEEraser: return rseBarText(@"擦对象",@"Remove");
        case RSEHighlight: return rseBarText(@"荧光笔",@"Highlight");
        case RSEHighlightBox: return rseBarText(@"高亮框",@"Mark box");
        case RSEMosaicBrush: return rseBarText(@"打码笔",@"Pixel pen");
        case RSEBlurBrush: return rseBarText(@"模糊笔",@"Blur pen");
        case RSEFillBrush: return rseBarText(@"填充笔",@"Fill pen");
        case RSELocalFill: return rseBarText(@"填充",@"Fill");
        default: return button.accessibilityLabel ?: button.title;
    }
}
- (NSArray *)toolbarPositionContext {
    RSEStrip *bar = self.captureBar;
    if (!self.stripOrigin || !bar || bar.hidden || bar.legacy || bar.flyout || !self.canUseViewCommands ||
        self.regionAction || self.shortcutHelp || (self.overlay ? NSIsEmptyRect(self.selection) : !self.imageControls))
        return nil;
    // A second drag can invalidate a menu even when the document has not changed.
    return @[self.sizeInputContext,self.toolLayout,self.stripOrigin,[NSValue valueWithRect:self.bounds],
             [NSValue valueWithRect:self.screenSelection]];
}
- (void)positionToolbar:(NSValue *)origin {
    self.stripOrigin = origin;
    self.needsLayout = YES;
    [self layoutSubtreeIfNeeded];
}
- (void)placeStripButtons:(RSEBarItem *)items count:(size_t)count slots:(NSArray<NSButton *> *)tools {
    RSEStrip *bar = self.captureBar;
    bar.legacy = NO;
    __weak RSECanvas *weak = self;
    bar.moveBar = ^(NSPoint point) {
        [weak positionToolbar:[NSValue valueWithPoint:point]];
    };
    NSMutableArray *lines = [NSMutableArray array];
    NSMutableSet *shown = [NSMutableSet set];
    static const NSInteger commands[] = {-1,-1,RSEEdit,-1,-1,RSEUndo,RSERedo,RSEScroll,
                                          RSEMovie,RSERecognize,RSEPin,RSESave,RSECancel,RSEComplete,
                                          RSESelect,RSEToolbarMore};
    for (size_t i=self.overlay ? 1 : 2; i<count; ++i) {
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
        uint32_t key = rseHoverKey(button);
        if (key && (key == bar.hover.open || key == bar.hover.pending) &&
            (!NSEqualRects(button.frame,box) || !button.enabled || [self stripOptions:button].count < 2))
            [bar dismiss];
        button.frame = box;
        button.selectedTool = button.tag == self.tool;
        button.primaryAction = button.tag == RSEComplete;
        button.keyBadge = @{@(RSEEdit):@"0",@(RSEScroll):@"L",@(RSEMovie):@"G"}[@(button.tag)];
        if (item.kind == 3 && item.index < 9) button.keyBadge = @(item.index+1).stringValue;
        button.over = ^(NSButton *sender, BOOL entered) { [weak hoverTool:sender entered:entered]; };
        button.imageTile = !self.overlay;
        if (!self.overlay) {
            button.keyBadge = nil;
            button.caption = box.size.height >= 50 ? [self imageToolCaption:button] : nil;
            if ([self stripOptions:button].count > 1)
                button.expand = ^(NSButton *sender) { [weak showStripOptions:sender]; };
            else button.expand = nil;
        }
        button.needsDisplay = YES;
    }
    for (NSButton *button in bar.subviews) {
        BOOL hidden = ![shown containsObject:button];
        // The hidden finish command and its visible selection chip have
        // the same tag. Only the chip owns the popup and its hover ticket.
        if (hidden && button.tag != RSEFinish && (bar.hover.pending || bar.hover.open)) {
            uint32_t key = rseHoverKey(button);
            if (key && (key == bar.hover.open || key == bar.hover.pending)) [bar dismiss];
        }
        if (button.hidden != hidden) button.hidden = hidden;
    }
    bar.lines = lines;
    bar.needsDisplay = YES;
    if ((bar.flyout && (!bar.flyoutOwner || bar.flyoutOwner.hidden || !bar.flyoutOwner.enabled)) ||
        ((bar.flyout || bar.hover.pending) && (!self.canArrangeTools || NSIsEmptyRect(self.selection))))
        [bar dismiss];
}
- (void)updateStripProperties:(BOOL)valid {
    RSEStrip *bar = self.captureBar;
    CGFloat width = NSWidth(self.bounds);
    if (bar.flyout.propertyContext && (!valid ||
        ![bar.flyout.propertyContext isEqual:[self contextForPopup:bar.flyout.propertyKind]] ||
        (bar.flyoutOwner.tag == RSEBarAngle && !self.canOpenAngle))) [bar dismiss];
    BOOL inlineText = valid && self.tool == RSEWatermark && !self.watermark.logo;
    if (!inlineText || !self.watermarkRow.bound) [self.watermarkRow detach];
    if (inlineText) {
        if (!self.watermarkRow) {
            for (NSView *v in bar.properties.subviews.copy) [v removeFromSuperview];
            self.watermarkRow = [[RSEWatermarkRow alloc] initWithCanvas:self];
            if (self.watermarkRow) [bar.properties addSubview:self.watermarkRow];
        }
        [self.watermarkRow arrange:width-24];
        if (!self.watermarkRow) [bar.properties setFrameSize:NSZeroSize];
        return;
    }
    RSEInkMetrics ink = rustshot_ink_metrics();
    NSMutableArray *properties = [NSMutableArray array];
    if (valid) {
        RSETool tool = self.picked ? self.picked.tool : self.tool;
        if (tool != RSEEdit && tool != RSESelect && tool != RSEPicker) {
            if ([self commandForTag:RSEColour].enabled) {
                [properties addObject:@(RSEColour)];
            }
            for (NSNumber *tag in @[@(RSEWeight),@(RSEArrowStyle),@(RSEEffect)])
                if ([self commandForTag:tag.integerValue].enabled) [properties addObject:tag];
            if (tool == RSESpotlight || self.hasHighlightRadius) [properties addObject:@(RSEUniformRadius)];
            if (rseFigure(tool)) [properties addObject:@(RSEFigures)];
        }
        if (self.hasBlendTarget) {
            BOOL stroke = self.tool == RSEHighlight && !self.picks.count;
            // As with the other segment groups, collapse both pairs before
            // taking space from the full color row and the percentage field.
            CGFloat expanded = 8 + (stroke ? 4 : 2) * 38 + (ink.row - 36);
            for (NSNumber *key in properties)
                expanded += [self stripItemWidth:key.integerValue height:42]+2;
            if (!self.weightShowsOpacity && !self.draft) expanded += 82;
            BOOL pairs = width >= 430 && expanded <= width-24;
            if (pairs) [properties addObjectsFromArray:@[@(RSEBarMultiply),@(RSEBarAlpha)]];
            else [properties addObject:@(RSEBarBlend)];
            if (stroke) {
                if (pairs) [properties addObjectsFromArray:@[@(RSEBarFreehand),@(RSEBarStraight)]];
                else [properties addObject:@(RSEBarStroke)];
            }
        }
        if (self.textTargets) {
            BOOL edit = self.tool == RSEEdit && self.picks.count == 1 && self.picked.tool == RSEText;
            if (edit) [properties addObject:@(RSEBarEditText)];
            if (width >= (edit ? 468 : 430)) {
                for (NSInteger tag=RSEBarFamily;tag<=self.lastGlyph;tag++) [properties addObject:@(tag)];
            } else [properties addObject:@(RSEBarTypography)];
        }
        if (self.hasSmoothTarget) [properties addObject:@(RSEBarSmooth)];
        if (self.hasCornerTarget && !self.hasHighlightRadius) [properties addObject:@(RSEBoxRadius)];
        if (rseSinglePolyline(self)) [properties addObject:@(RSEBarDeleteVertex)];
        if (self.picks.count && self.tool == RSEEdit && rseCanTurn(self)) [properties addObject:@(RSEBarAngle)];
        if (self.picks.count) [properties addObject:@(RSEObjects)];
    }
    // Reserve the real controls first. A mixed selection can show line,
    // shape and object menus together even on a narrow monitor.
    CGFloat required = 8;
    for (NSNumber *tag in properties) required += [self stripItemWidth:tag.integerValue height:42]+2;
    NSUInteger font = [properties indexOfObject:@(RSEBarFamily)];
    if (required > width-24 && font != NSNotFound) {
        NSUInteger count = self.lastGlyph-RSEBarFamily+1;
        [properties replaceObjectsInRange:NSMakeRange(font,count) withObjectsFromArray:@[@(RSEBarTypography)]];
        required -= 114+(count-1)*38-38;
    }
    if (required > width-24 && [properties containsObject:@(RSEBarAngle)]) {
        // Very narrow mixed selections keep the existing Object menu.
        [properties removeObject:@(RSEBarAngle)];
        required -= [self stripItemWidth:RSEBarAngle height:42]+2;
    }
    CGFloat colourWidth = 36;
    const CGFloat fullPaletteExtra = ink.row - colourWidth;
    NSUInteger arrow = [properties indexOfObject:@(RSEArrowStyle)];
    if (arrow != NSNotFound && self.canStyleArrows) {
        BOOL bent = self.picks.count == 1 && !CGPointEqualToPoint(self.picked.bend,CGPointZero);
        CGFloat room = width - 24 - required;
        // Keep the property row's color and opacity fields intact when
        // expanding the two triplets and the pair of stroke buttons.
        NSArray *segments = @[@(RSEBarEndNone),@(RSEBarEndSingle),@(RSEBarEndBoth),
                              @(RSEBarHeadOpen),@(RSEBarHeadSolid),@(RSEBarHeadDart),
                              @(RSEBarSolidLine),@(RSEBarDashedLine)];
        RSESegmentMetrics metrics = rustshot_segment_metrics();
        CGFloat straighten = [self stripItemWidth:RSEBarStraighten height:42]+2;
        CGFloat extra = 2*metrics.triple + metrics.pair + 3*metrics.outer -
            ([self stripItemWidth:RSEArrowStyle height:42]+2);
        CGFloat compact = [self stripItemWidth:RSEBarArrowPreset height:42]+2;
        if (self.picks.count <= 1 && room >= extra + (bent ? straighten : 0) + fullPaletteExtra + 82) {
            [properties replaceObjectsInRange:NSMakeRange(arrow,1) withObjectsFromArray:segments];
            required += extra;
            arrow += segments.count;
        } else if (room >= compact) {
            [properties insertObject:@(RSEBarArrowPreset) atIndex:arrow];
            required += compact;
            arrow += 2;
        } else {
            // All styles remain accessible through More on very narrow displays.
            bent = NO;
        }
        if (bent && required+straighten <= width-24) {
            [properties insertObject:@(RSEBarStraighten) atIndex:arrow];
            required += straighten;
        }
    }
    if ([properties.firstObject integerValue] == RSEColour) {
        // Keep object actions reachable at the minimum width. The shape
        // menu always retains both fill commands and independent corners.
        NSUInteger line = [properties indexOfObject:@(RSEArrowStyle)];
        RSETool tool = self.picked ? self.picked.tool : self.tool;
        if (line != NSNotFound && !self.draft && self.picks.count <= 1 && rseFigure(tool) &&
            tool != RSEHighlightBox && tool != RSEPolyline && required+38 <= width-24) {
            if (required+76+82+fullPaletteExtra <= width-24) {
                [properties insertObject:@(RSEBarSolidShape) atIndex:line];
                [properties insertObject:@(RSEBarOutlineShape) atIndex:line];
                required += 76;
            } else {
                [properties insertObject:@(RSEBarFillChoice) atIndex:line];
                required += 38;
            }
        }
        // Prefer one complete percentage field over a partial strip of
        // colors. The compact color menu owns the field if it cannot fit.
        if (self.hasInkOpacity && !self.weightShowsOpacity && !self.draft && required+82 <= width-24) {
            NSUInteger weight = [properties indexOfObject:@(RSEWeight)];
            [properties insertObject:@(RSEBarOpacity) atIndex:weight == NSNotFound ? 1 : weight+1];
            required += 82;
        }
        // Windows shows either eight complete presets followed by the
        // custom wheel, or one color field. Never repeat the first color.
        CGFloat room = width - 24 - required;
        if (room >= fullPaletteExtra) {
            colourWidth = ink.swatch;
            for (NSUInteger i=0;i<ink.count;i++) [properties insertObject:@(RSEBarSwatch) atIndex:0];
        } else {
            BOOL withOpacity = self.hasInkOpacity && !self.weightShowsOpacity && !self.draft &&
                ![properties containsObject:@(RSEBarOpacity)] && self.effectTool != RSESpotlight;
            CGFloat available = room + colourWidth;
            if (withOpacity && available >= 82) colourWidth = 82;
            else colourWidth = MIN(ink.field, MAX(36, available));
        }
    }
    RSEStrip *props = bar.properties;
    [self fillStrip:props tags:properties height:42 colourWidth:colourWidth];
    if (bar.flyout && (!bar.flyoutOwner || !bar.flyoutOwner.superview)) [bar dismiss];
}
- (void)layoutCaptureStrips:(NSArray<NSButton *> *)ordered {
    RSEStrip *bar = self.captureBar;
    NSArray *tools = [self drawingSlots:ordered];
    CGFloat width = NSWidth(self.bounds), height = NSHeight(self.bounds);
    NSRect crop = self.screenSelection;
    BOOL valid = !NSIsEmptyRect(crop);
    RSEBarItem items[80];
    size_t count = rustshot_toolbar_layout(tools.count,MAX(64,width-24),items,80);
    if (count < 2 || count > 80) return;
    NSSize main = NSMakeSize(items[0].width,items[0].height);
    [self updateStripProperties:valid];
    RSEStrip *props = bar.properties;
    NSRect next;
    if (valid) {
        NSRect requested = (NSRect){self.stripOrigin.pointValue,main};
        RSFCaptureBars layout = rustshot_capture_bars(rsfRect(self.bounds),rsfRect(crop),
            rsfRect(requested),self.stripOrigin != nil,rsfRect(props.frame),42);
        if (layout.primary.width <= 0) { [bar dismiss]; return; }
        next = NSMakeRect(layout.primary.x,layout.primary.y,main.width,main.height);
        if (!NSIsEmptyRect(props.frame))
            [props setFrameOrigin:NSMakePoint(layout.properties.x,layout.properties.y)];
    } else {
        self.stripOrigin = nil;
        next = NSMakeRect(round(MAX(12,(width-main.width)/2)),round(MAX(12,height-main.height-12)),
                          main.width,main.height);
    }
    if (!NSEqualRects(bar.frame,next)) { [bar dismiss]; bar.frame = next; }
    [self placeStripButtons:items count:count slots:tools];
    RSEStrip *selection = bar.selectionStrip;
    if (!selection.lookWheel) {
        __weak RSECanvas *weak = self;
        selection.lookWheel = ^(NSEvent *event) { [weak finishWheelEvent:event]; };
    }
    NSMutableArray *controls = [NSMutableArray array];
    if (valid) [controls addObjectsFromArray:@[@(RSEBarSize),@(RSEBarSeparator),@(RSEFinish),
        @(RSEBarStyle),@(RSEBarSeparator)]];
    [controls addObjectsFromArray:@[@(RSEPolygon),@(RSERegions),@(RSEToolbarMore)]];

    if (valid) {
        // The shared layout receives window points exactly once. Measure
        // the fixed native controls instead of assuming the style width.
        CGFloat left = 5, right = 3;
        BOOL pastTrigger = NO;
        for (NSNumber *key in controls) {
            if (key.integerValue == RSEFinish) { pastTrigger = YES; right += 2; continue; }
            CGFloat span = [self stripItemWidth:key.integerValue height:34]+2;
            if (pastTrigger) right += span;
            else left += span;
        }
        self.finishPlacement = rustshot_selection_bar(width,height,rsfRect(crop),rsfRect(bar.frame),
                                                      rsfRect(props.frame),left,right);
    }
    [self fillStrip:selection tags:controls height:34 colourWidth:0];
    if (valid) {
        RSFRect row = self.finishPlacement.row;
        [selection setFrameOrigin:NSMakePoint(row.x,row.y)];
    } else {
        CGFloat sx = MAX(12,MIN(NSMaxX(bar.frame)-NSWidth(selection.frame),width-NSWidth(selection.frame)-12));
        [selection setFrameOrigin:NSMakePoint(sx,MAX(6,NSMinY(bar.frame)-42))];
    }
    if ([bar.flyout isKindOfClass:RSFLookStrip.class] && !self.currentFinishPicker) [bar dismiss];
    [self syncPropertyPopup];
    [bar syncPropertiesVisibility];
    // Keep dynamic error and operation hints live. The selection controls
    // already display size, so suppress the normal duplicate status line.
    CGFloat hintY = valid ? MIN(NSMinY(bar.frame),props.hidden ? height : NSMinY(props.frame))-23 :
                            NSMinY(selection.frame)-23;
    self.hint.frame = NSMakeRect(NSMinX(bar.frame),MAX(0,hintY),main.width,20);
    self.hint.alphaValue = valid && !self.working && !self.smartPass && !self.eraseJob &&
        [self.hint.stringValue isEqual:self.stripHint] ? 0 : 1;
}
