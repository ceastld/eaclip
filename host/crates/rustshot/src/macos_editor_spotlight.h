// RSECanvas. Only the radius belongs to one opening. Border and dimming
// belong to the whole layer, including in the image and pinned editors.
- (BOOL)canAdjustSpots {
    if (self.effectTool != RSESpotlight || self.pinAccess.revoked || self.rendering ||
        self.regionAction || self.automatic || self.marquee || self.stitchJob ||
        !self.source || NSIsEmptyRect(self.selection) ||
        (self.picks.count && self.tool != RSEEdit)) return NO;
    if (self.draft) {
        if (self.draft.tool != RSESpotlight || self.picks.count || self.working || self.saving ||
            self.editingDrag || self.selecting || self.scrolling || self.shapeDraft || self.regionDragging ||
            self.eraseJob || self.smartPass || self.window.attachedSheet) return NO;
    } else if (!self.canArrangeTools) return NO;
    for (RSEMark *m in self.picks)
        if (m.tool != RSESpotlight || ![self.marks containsObject:m]) return NO;
    return YES;
}

- (BOOL)safeSpot:(RSEMark *)mark {
    return !mark.cut && !mark.rotation && !mark.groupPath.count &&
        rseSampleInside(rseFrame(mark),self.selection,self.shape) &&
        !rseTouchesMask(CGRectInset(rseFrame(mark),-mark.weight*.5,-mark.weight*.5),self.marks,nil);
}

- (CGFloat)spotValue:(uint32_t)kind mark:(RSEMark *)mark {
    if (kind == RSEWheelRadius)
        return mark ? mark.spotRadius : [[self.toolPresets style:RSESpotlight][@"radiusE5"] doubleValue]/100000.;
    if (kind == RSEWheelOpacity) return [self levelFor:RSESpotlight];
    RSEMark *layer = self.spotLayer;
    return layer ? layer.weight : self.weight;
}

// Collect replacements before changing any object or saved preference.
// The temporary draft owns its own style until mouse up. Cancelling it
// leaves the other openings, history, and next drawing style untouched.
- (BOOL)updateSpots:(BOOL)local wheel:(RSEWheelBurst *)wheel
              apply:(void (^)(RSEMark *))apply {
    if (!self.canAdjustSpots) return NO;
    if (self.draft) {
        if (![self safeSpot:self.draft]) return NO;
        RSEMark *next = [self.draft copy];
        apply(next);
        if (![self safeSpot:next]) return NO;
        if (!local) for (RSEMark *m in self.marks) if (m.tool == RSESpotlight) {
            RSEMark *proposal = [m copy];
            rseCopySpotStyle(next,proposal);
            if (![self safeSpot:m] || ![self safeSpot:proposal]) return NO;
        }
        rseCopySpotStyle(next,self.draft);
        self.draft.spotRadius = next.spotRadius;
        self.needsDisplay = YES;
        return YES;
    }
    if (local && !self.picks.count) return YES;
    NSMutableArray<RSEMark *> *marks = [self.marks mutableCopy], *picks = [self.picks mutableCopy];
    BOOL changed = NO;
    for (NSUInteger i=0;i<marks.count;i++) {
        RSEMark *m = marks[i];
        if (m.tool != RSESpotlight) continue;
        NSUInteger selected = picks ? [picks indexOfObjectIdenticalTo:m] : NSNotFound;
        if (local && selected == NSNotFound) continue;
        RSEMark *next = [m copy];
        apply(next);
        if (rseSameSpotStyle(next,m) && next.spotRadius == m.spotRadius) continue;
        if (![self safeSpot:m] || ![self safeSpot:next]) return NO;
        marks[i] = next;
        if (selected != NSNotFound) picks[selected] = next;
        changed = YES;
    }
    if (!changed) return YES;
    NSUInteger revision = self.editRevision;
    [self updateMarks:marks picks:picks wheel:wheel];
    return self.editRevision != revision;
}

- (BOOL)changeSpotlight:(uint32_t)kind value:(CGFloat)value steps:(int32_t)steps wheel:(RSEWheelBurst *)wheel {
    BOOL radius = kind == RSEWheelRadius;
    if (kind != RSEWheelWidth && kind != RSEWheelOpacity && !radius) return NO;
    BOOL defaults = !self.draft && !self.picks.count;
    CGFloat (^adjust)(CGFloat) = ^CGFloat(CGFloat previous) {
        if (!steps) return value;
        return rustshot_editor_wheel_value("spotlight",radius,kind == RSEWheelWidth,previous,steps).value;
    };
    CGFloat current = [self spotValue:kind mark:self.draft ?: self.picked];
    CGFloat next = adjust(current);
    CGFloat limit = radius ? (defaults ? 50 : 65535) : kind == RSEWheelOpacity ? 100 : 20;
    if (!isfinite(next) || next < 0 || next > limit) return NO;
    if (next == current && (!radius || self.picks.count < 2)) return YES;
    if (![self updateSpots:radius wheel:wheel apply:^(RSEMark *copy) {
        if (radius) copy.spotRadius = adjust(copy.spotRadius);
        else if (kind == RSEWheelWidth) copy.weight = next;
        else copy.level = next;
    }]) return NO;
    if (defaults) {
        NSUInteger fixed = (NSUInteger)lround(next*100000);
        if (radius) [self rememberParameters:@{@"radiusE5":@(fixed)}];
        else if (kind == RSEWheelOpacity)
            [self rememberParameters:fixed%100000 ? @{@"levelE5":@(fixed)} : @{@"level":@(fixed/100000)}];
        else [self rememberParameters:rsepSizeFields(NO,next)];
    }
    if (!self.draft) [self refresh];
    return YES;
}

- (BOOL)changeSpotInk:(NSColor *)colour alpha:(NSNumber *)alpha {
    if (!colour && !alpha) return YES;
    if (self.draft || ![self updateSpots:NO wheel:nil apply:^(RSEMark *copy) {
        if (colour) copy.colour = colour;
        if (alpha) copy.opacity = alpha;
    }]) return NO;
    self.parameterWheel = nil;
    if (!self.picks.count) {
        if (colour) {
            self.canvasInk = self.pickedInk = nil;
            self.sample = colour;
            [self rememberParameters:@{@"rgb":@(rseColourRGB(colour))}];
        }
        if (alpha) {
            self.inkOpacity = alpha.unsignedIntegerValue;
            [self rememberParameters:@{@"opacity":alpha}];
        }
    }
    [self refresh];
    return YES;
}

- (BOOL)spotSpec:(uint32_t)kind spec:(RSEParameterSpec *)spec value:(float *)seed mixed:(BOOL *)mixed {
    if (!self.canAdjustSpots || self.draft) return NO;
    const char *key = kind == RSEWheelOpacity ? "spotlight" :
        kind == RSEWheelWidth ? "spotlightWidth" : "spotlightRadius";
    *seed = [self spotValue:kind mark:self.picked];
    *mixed = NO;
    if (!rustshot_editor_parameter_spec(key,*seed,spec) || spec->kind != kind) return NO;
    for (RSEMark *m in self.marks) {
        if (m.tool != RSESpotlight) continue;
        if (kind == RSEWheelRadius && ![self.picks containsObject:m]) continue;
        if (![self safeSpot:m]) return NO;
        if (kind == RSEWheelRadius) {
            *mixed |= *seed != (float)m.spotRadius;
            spec->max = MAX(spec->max,(float)m.spotRadius);
        }
    }
    return YES;
}
