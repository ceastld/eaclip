#pragma once

// RSECanvas implementation. An existing selection never changes either
// tool's defaults. Narrow and wide strips use exactly the same transaction.
- (BOOL)hasBlendTarget {
    if (!self.picks.count) return rseHighlighter(self.tool);
    if (self.tool != RSEEdit) return NO;
    for (RSEMark *m in self.picks) if (!rseHighlighter(m.tool)) return NO;
    return YES;
}
- (BOOL)canBlend {
    if (!self.hasBlendTarget || !self.source || !self.canArrangeTools || NSIsEmptyRect(self.selection) ||
        self.pinAccess.revoked || self.regionAction || self.automatic || self.stitchJob ||
        self.marquee || self.rendering) return NO;
    for (RSEMark *m in self.picks)
        if (m.cut || [self.marks indexOfObjectIdenticalTo:m] == NSNotFound) return NO;
    return !self.picks.count || rseGroupSafe(self,self.picks);
}
- (NSControlStateValue)multiplyState {
    if (!self.picks.count) return rseBlendMode([self.toolPresets style:self.tool]) == RSEBlendMultiply ?
        NSControlStateValueOn : NSControlStateValueOff;
    BOOL on = self.picked.blend == RSEBlendMultiply;
    for (RSEMark *m in self.picks)
        if ((m.blend == RSEBlendMultiply) != on) return NSControlStateValueMixed;
    return on ? NSControlStateValueOn : NSControlStateValueOff;
}
- (RSEBlendCommit)blendCommit {
    __weak RSECanvas *weak = self;
    NSWindow *owner = self.window;
    NSUInteger revision = self.editRevision;
    RSETool tool = self.tool;
    NSDictionary *style = [self.toolPresets style:tool];
    NSArray<RSEMark *> *marks = self.marks, *picks = self.picks;
    id source = self.source;
    RSShape *shape = self.shape;
    NSRect crop = self.selection;
    return ^BOOL(NSInteger tag) {
        RSECanvas *v = weak;
        if (!v.canBlend ||
            v.window != owner || (owner && owner.contentView != v) || v.editRevision != revision ||
            v.tool != tool || [v.toolPresets style:tool] != style || v.marks != marks || v.picks != picks ||
            v.source != source || v.shape != shape || !NSEqualRects(v.selection,crop)) return NO;
        if (tag == RSEBarFreehand || tag == RSEBarStraight) {
            if (tool != RSEHighlight || picks.count) return NO;
            uint32_t shape = tag == RSEBarStraight ? RSEStrokeLine : RSEStrokeFreehand;
            if ([style[@"stroke"] unsignedIntValue] == shape) return YES;
            v.parameterWheel = nil;
            [v rememberParameters:@{@"stroke":@(shape)}];
            [v refresh];
            return YES;
        }
        if (tag != RSEBarAlpha && tag != RSEBarMultiply) return NO;
        BOOL multiply = tag == RSEBarMultiply;
        uint32_t mode = multiply ? RSEBlendMultiply : RSEBlendAlpha;
        uint32_t percent = rustshot_highlighter_style(mode).percent;
        v.parameterWheel = nil;
        if (!picks.count) {
            if ((rseBlendMode(style) == RSEBlendMultiply) == multiply) return YES;
            [v rememberParameters:@{@"blend":@(mode),@"opacity":@(percent)}];
            v.highlighterOpacity = percent;
            [v refresh];
            return YES;
        }
        NSMutableArray *next = [picks mutableCopy];
        for (NSUInteger i=0;i<picks.count;i++) {
            RSEMark *m = picks[i];
            if ((m.blend == RSEBlendMultiply) == multiply) continue;
            RSEMark *copy = [m copy];
            copy.blend = mode;
            copy.opacity = @(percent);
            next[i] = copy;
        }
        if (![picks isEqualToArray:next]) [v replacePicks:next];
        return YES;
    };
}
- (NSString *)blendTitle:(NSInteger)tag {
    if (tag == RSEBarFreehand) return rseBarText(@"手绘",@"Freehand");
    if (tag == RSEBarStraight) return rseBarText(@"拉直",@"Straight");
    return tag == RSEBarMultiply ? rseBarText(@"正片叠底",@"Multiply") :
        rseBarText(@"透明叠加",@"Overlay");
}
- (NSString *)strokeTip:(NSInteger)tag {
    return tag == RSEBarStraight ?
        rseBarText(@"拉直 · 连续画直线，按住 ⇧ 吸附 45°",@"Straight · Draw lines. Hold ⇧ to snap to 45° steps.") :
        rseBarText(@"手绘 · 按住 ⇧ 起笔可临时画直线",@"Freehand · Start with ⇧ for one snapped line.");
}
- (void)chooseHighlighterBlend:(NSMenuItem *)item {
    RSEBlendCommit commit = item.representedObject;
    if (commit && item.enabled) commit(item.tag);
}
- (NSMenu *)highlighterMenu:(BOOL)stroke {
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    NSControlStateValue state = self.multiplyState;
    NSInteger active = state == NSControlStateValueOn ? RSEBarMultiply : RSEBarAlpha;
    if (stroke) active = [[self.toolPresets style:RSEHighlight][@"stroke"] boolValue] ? RSEBarStraight : RSEBarFreehand;
    RSEBlendCommit commit = self.blendCommit;
    NSArray *choices = stroke ? @[@(RSEBarFreehand),@(RSEBarStraight)] : @[@(RSEBarMultiply),@(RSEBarAlpha)];
    for (NSNumber *key in choices) {
        NSInteger tag = key.integerValue;
        NSMenuItem *item = [menu addItemWithTitle:[self blendTitle:tag]
            action:@selector(chooseHighlighterBlend:) keyEquivalent:@""];
        item.enabled = self.canBlend && (!stroke || (self.tool == RSEHighlight && !self.picks.count));
        if (stroke) item.toolTip = [self strokeTip:tag];
        item.tag = tag;
        item.target = self;
        item.image = rseSharedIcon(key);
        item.state = state == NSControlStateValueMixed ? state :
            (tag == active ? NSControlStateValueOn : NSControlStateValueOff);
        item.representedObject = commit;
    }
    return menu;
}
- (NSMenu *)blendMenu { return [self highlighterMenu:NO]; }
