#pragma once

// Private to macos_editor.m. The only data that crosses to the pin are
// independent pixels inside a rectangle and copies of currently visible ink.
// In particular, never retain a canvas, a CGImage subimage, or the original
// undo/redo stacks. Those can contain the full desktop or deleted text.
@interface RSEPinDocument ()
@property(nonatomic,readwrite) NSUInteger cost;
@property(nonatomic,strong) id basePixels;
@property(nonatomic,copy) NSArray<RSEMark *> *marks;
@end
@implementation RSEPinDocument
@end
@implementation RSEPinAccess
@end

static BOOL rseCurrentPinRender(RSECanvas *canvas, NSUInteger revision, id source, CGRect crop,
                                NSArray *marks, RSShape *shape, RSWatermark *watermark, RSFStyle finish) {
    return canvas && !canvas.pinAccess.revoked && canvas.editRevision == revision && canvas.source == source && canvas.marks == marks &&
        canvas.shape == shape && canvas.watermark == watermark && rsfEqual(canvas.finishStyle,finish) &&
        CGRectEqualToRect(canvas.selection,crop) && !canvas.draft && !canvas.shapeDraft &&
        !canvas.editingDrag && !canvas.selecting && !canvas.renderCancelled;
}

static BOOL rsePinPoint(CGPoint p) {
    return isfinite(p.x) && isfinite(p.y) && fabs(p.x) <= 1e7 && fabs(p.y) <= 1e7;
}

// Dimming and the outline are shared, but each opening owns its radius.
// A fully dark surround or a stroke that could fill the entire opening
// must never reveal the base by undoing a layer or replaying a region.
static BOOL rsePinSpotlight(RSEMark *m, CGRect crop) {
    if (!isfinite(m.level) || m.level < 0 || m.level >= 100 ||
        !isfinite(m.weight) || m.weight < 0 || m.weight > 20 ||
        !isfinite(m.spotRadius) || m.spotRadius < 0 || m.spotRadius > 65535 ||
        m.rotation || m.rotationCount || m.groupPath.count || m.path || m.mosaic ||
        m.fillRuns || m.cut || m.filled || !CGRectEqualToRect(m.filterFrame,CGRectZero) ||
        !rsePinPoint(m.start) || !rsePinPoint(m.end) || !rsePinPoint(m.offset) ||
        (m.opacity && (![m.opacity isKindOfClass:NSNumber.class] ||
            m.opacity.doubleValue != rseMarkOpacity(m)))) return NO;
    NSColor *colour = [m.colour colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if (!(colour.alphaComponent > 0 && colour.alphaComponent <= 1) ||
        !isfinite(colour.redComponent) || !isfinite(colour.greenComponent) ||
        !isfinite(colour.blueComponent)) return NO;
    CGRect frame = rseFrame(m);
    CGFloat side = MIN(frame.size.width,frame.size.height);
    BOOL border = m.weight > 0 && rseMarkOpacity(m) > 0;
    if (side < 8 || (border && side - m.weight < 2)) return NO;
    if (!border && (!m.level || (!m.spotRadius && CGRectEqualToRect(frame,crop)))) return NO;
    return CGRectContainsRect(crop,CGRectInset(frame,-m.weight/2,-m.weight/2));
}

static BOOL rsePinSpotlights(NSArray<RSEMark *> *marks, CGRect crop) {
    NSUInteger count = 0;
    RSEMark *first = nil;
    for (RSEMark *m in marks) if (m.tool == RSESpotlight) {
        if (++count > RSELightLimit || !rsePinSpotlight(m,crop)) return NO;
        if (!first) first = m;
        else if (first.level != m.level || first.weight != m.weight ||
                 rseMarkOpacity(first) != rseMarkOpacity(m) ||
                 ![first.colour isEqual:m.colour]) return NO;
    }
    return YES;
}

static BOOL rseSensitivePin(NSArray<RSEMark *> *marks, RSShape *shape, BOOL stitched,
                            BOOL applying, CGRect crop, CGRect full) {
    if (shape || stitched || (applying && !CGRectEqualToRect(crop,full))) return YES;
    if (!rsePinSpotlights(marks,crop)) return YES;
    for (RSEMark *m in marks) {
        if (rseProtected(m) || m.mosaic || m.fillRuns || m.cut || m.filled ||
            (m.tool == RSEText && (m.decoration.background || !rseValidDecoration(rseDecoration(m)))) ||
            (rseHighlighter(m.tool) && rseMarkOpacity(m) == 100)) return YES;
    }
    return NO;
}

static BOOL rsePinStroke(RSETool tool) {
    return tool == RSEPen || tool == RSEHighlight || tool == RSEPolyline;
}

// Rebase only the current samples. Neither the mutable array, nor a cached
// path, nor the original screen coordinates should travel with the pin.
// Retain the scale separately so changing smoothing after a resize still
// runs the shared Rust fitter in the original sampling units.
static BOOL rsePinCopyStroke(RSEMark *m, RSEMark *layer, CGRect crop) {
    layer.smooth = rseSmoothTool(m.tool) && m.smooth;
    if (!m.path.count) return m.tool != RSEPolyline && !m.penFit; // Shift-straight stroke
    CGAffineTransform t = rseTrace(m);
    if (!(t.a > 0 && t.d > 0) || t.b != 0 || t.c != 0 ||
        !isfinite(t.a) || !isfinite(t.d) || !isfinite(t.tx) || !isfinite(t.ty)) return NO;
    CGPoint origin = CGPointMake((m.start.x-t.tx)/t.a,(m.start.y-t.ty)/t.d);
    if (!rsePinPoint(origin)) return NO;
    CGAffineTransform placement = rsePlacement(m);
    layer.traceTransform = CGAffineTransformMake(t.a,0,0,t.d,layer.start.x,layer.start.y);
    layer.path = [NSMutableArray arrayWithCapacity:m.path.count];
    for (NSValue *value in m.path) {
        if (![value isKindOfClass:NSValue.class] || [value isKindOfClass:NSNumber.class]) return NO;
        CGPoint raw = value.pointValue;
        CGPoint local = CGPointMake(raw.x-origin.x,raw.y-origin.y);
        CGPoint visible = CGPointApplyAffineTransform(CGPointApplyAffineTransform(raw,t),placement);
        if (!rsePinPoint(raw) || !rsePinPoint(local) || !rsePinPoint(visible) ||
            !CGRectContainsPoint(crop,visible)) return NO;
        [layer.path addObject:[NSValue valueWithPoint:local]];
    }
    // Only a live polyline draft may have an uncommitted pointer endpoint.
    // A full 8192-sample freehand trace may have a separate final segment.
    if (CGPointEqualToPoint(m.end,rseLastVertex(m))) layer.end = rseLastVertex(layer);
    else if (m.tool == RSEPolyline) return NO;
    if (layer.tool == RSEPen && layer.smooth && m.penFit) {
        layer.penFit = CFBridgingRelease(rseCreateFittedPath(layer));
        if (!layer.penFit) return NO;
    }
    return YES;
}

// Check the same geometry on export and reopen. Only a regular rectangle
// can have four independent radii. A tapered arrow cannot be dashed.
static BOOL rsePinLineStyle(RSEMark *m) {
    if (rseCornerTool(m.tool) && !rseValidShapeCorners(m.tool,m.corners)) return NO;
    if (rseArrowTool(m.tool)) {
        RSEArrowKind kind = rseKind(m);
        if (kind < RSEAClassic || kind > RSEADart || !rsePinPoint(m.bend) ||
            (kind == RSEADart && m.dashed)) return NO;
    }
    return !m.dashed || rseDashTool(m.tool);
}

// Whitelist both the tools and their fields. Never copy a filter texture,
// an eraser mask, or text from a mark that no longer draws that text.
static RSEMark *rsePinInk(RSEMark *m, CGRect crop) {
    switch (m.tool) {
        case RSESpotlight:
            if (!rsePinSpotlight(m,crop)) return nil;
            break;
        case RSEArrow: case RSELine: case RSEBox: case RSEOval:
        case RSETriangle: case RSEDiamond: case RSEStar: case RSEText:
        case RSEPen: case RSEPolyline: case RSENumber:
        case RSEHighlight: case RSEHighlightBox:
            break;
        default: return nil;
    }
    BOOL stroke = rsePinStroke(m.tool);
    if (!rsePinLineStyle(m) || (!stroke && m.path) || m.path.count > 8192 ||
        (m.tool == RSEPolyline && m.path.count >= RSEMaxVertices) ||
        (rseHighlighter(m.tool) && rseMarkOpacity(m) == 100) ||
        !rsePinPoint(m.start) || !rsePinPoint(m.end) || !rsePinPoint(m.offset) ||
        m.mosaic || m.fillRuns || m.cut || m.filled || !m.colour ||
        (m.tool != RSESpotlight && (!rseMarkOpacity(m) || !(m.weight > 0))) || !isfinite(m.weight) ||
        m.rotation < -180 || m.rotation > 180 ||
        (m.rotation && !m.rotationCount) || m.rotationCount > 256 ||
        (m.rotationCount && (!isfinite(m.rotationPivot.x) || !isfinite(m.rotationPivot.y)))) return nil;
    // A text background can obscure the original. Never retain it underneath
    // a removable object, even if the current opacity is less than 100%.
    if (m.tool == RSEText && (!m.label.length || m.label.length > RSETextLimit ||
        !isfinite(m.wrapWidth) || m.wrapWidth < 0 ||
        m.decoration.background || !rseValidDecoration(rseDecoration(m)) ||
        !(rseFontSize(m) >= RSEFontMin && rseFontSize(m) <= RSEFontMax))) return nil;
    if (m.tool == RSENumber && (!m.label.length || m.label.length > 9 ||
        m.label.integerValue < 1 || ![m.label isEqualToString:@(m.label.integerValue).stringValue] ||
        !(rseFontSize(m) >= RSEFontMin && rseFontSize(m) <= RSEFontMax))) return nil;
    NSColor *colour = [m.colour colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if (!(colour.alphaComponent > 0)) return nil;
    RSEMark *layer = [RSEMark new];
    layer.tool = m.tool;
    layer.dashed = m.dashed;
    if (m.tool == RSESpotlight) {
        layer.level = m.level;
        layer.spotRadius = m.spotRadius;
    } else if (rseCornerTool(m.tool)) {
        layer.corners = m.corners;
    }
    layer.groupPath = m.groupPath;
    layer.weight = m.weight;
    layer.colour = [NSColor colorWithSRGBRed:colour.redComponent green:colour.greenComponent
                                       blue:colour.blueComponent alpha:colour.alphaComponent];
    layer.opacity = @(rseMarkOpacity(m));
    if (rseHighlighter(m.tool)) {
        if (m.blend > RSEBlendAlpha) return nil;
        layer.blend = m.blend;
    }
    layer.start = CGPointMake(m.start.x + m.offset.x - crop.origin.x,
                              m.start.y + m.offset.y - crop.origin.y);
    if (m.rotationCount) {
        layer.rotation = m.rotation;
        layer.rotationCount = m.rotationCount;
        layer.rotationPivot = CGPointMake(m.rotationPivot.x + m.offset.x - crop.origin.x,
                                         m.rotationPivot.y + m.offset.y - crop.origin.y);
    }
    if (m.tool == RSENumber || m.tool == RSEText) {
        layer.end = layer.start;
        layer.fontSize = m.fontSize;
        layer.regular = m.regular;
        if (m.fontFamily) {
            if (!rseFontNameValid(m.fontFamily) || !rseFontNameValid(m.plainFace) ||
                !rseFontNameValid(m.boldFace)) return nil;
            layer.fontFamily = m.fontFamily;
            layer.plainFace = m.plainFace;
            layer.boldFace = m.boldFace;
        }
    }
    if (m.tool == RSENumber) {
        layer.label = @(m.label.integerValue).stringValue;
    } else if (m.tool == RSEText) {
        // Detach text storage too. A substring may share its original buffer.
        unichar text[RSETextLimit];
        [m.label getCharacters:text range:NSMakeRange(0,m.label.length)];
        layer.label = [[NSString alloc] initWithCharacters:text length:m.label.length];
        if (!layer.label) return nil;
        layer.italic = m.italic;
        layer.underline = m.underline;
        layer.strike = m.strike;
        layer.alignment = m.alignment;
        layer.wrapWidth = m.wrapWidth;
        layer.decoration = m.decoration;
    } else {
        layer.end = CGPointMake(m.end.x + m.offset.x - crop.origin.x,
                                m.end.y + m.offset.y - crop.origin.y);
        if (stroke && !rsePinCopyStroke(m,layer,crop)) return nil;
        if (rseArrowTool(m.tool)) {
            layer.arrowKind = rseKind(m);
            layer.bend = m.bend;
        }
    }
    // Validate the original footprint, including raw pen points and fitted
    // overshoot. Stroke samples were checked before any path construction.
    CGRect ink = rseInkBounds(m);
    if (CGRectIsEmpty(ink) || !CGRectContainsRect(crop,CGRectIntegral(ink))) return nil;
    if (stroke) {
        CGRect localInk = rseInkBounds(layer);
        if (CGRectIsEmpty(localInk) ||
            !CGRectContainsRect((CGRect){CGPointZero,crop.size},CGRectIntegral(localInk))) return nil;
    }
    return layer;
}

static RSEPinDocument *rseBuildPinDocument(CGImageRef source, CGRect crop, NSArray<RSEMark *> *marks,
                                          NSUInteger budget) {
    budget = MIN(budget,(NSUInteger)RSEPinDocumentLimit);
    if (!source || !marks.count || marks.count > 256 || CGRectIsEmpty(crop) ||
        !CGRectEqualToRect(crop,CGRectIntegral(crop)) ||
        !CGRectContainsRect(CGRectMake(0,0,CGImageGetWidth(source),CGImageGetHeight(source)),crop)) return nil;
    // Charge storage and per-object overhead before allocating any image.
    if (!rseGroupTree(marks,NULL) || !rsePinSpotlights(marks,crop)) return nil;
    NSUInteger metadata = 4096 + 1024*marks.count;
    // Preflight before duplicating any arrays. Charge the boxed sample,
    // array slot and a worst-case cubic even for a currently raw stroke.
    for (RSEMark *m in marks) {
        if (m.path.count > 8192 || (m.path && !rsePinStroke(m.tool))) return nil;
        if (m.path.count) metadata += 256*(m.path.count+2);
    }
    if (metadata > budget || crop.size.width*crop.size.height*4 > budget-metadata) return nil;
    NSMutableArray<RSEMark *> *layers = [NSMutableArray arrayWithCapacity:marks.count];
    for (RSEMark *m in marks) {
        RSEMark *layer = rsePinInk(m,crop);
        if (!layer) return nil;
        metadata += (layer.label.length + layer.fontFamily.length +
                     layer.plainFace.length + layer.boldFace.length)*2;
        if (layer.groupPath.count) metadata += 64 + 32*layer.groupPath.count;
        [layers addObject:layer];
    }
    if (metadata > budget || crop.size.width*crop.size.height*4 > budget-metadata) return nil;
    // This always redraws into a new, cleared sRGB buffer. The fast path of
    // rseRender would instead keep the original image's data provider alive.
    id pixels = rseComposite(source,crop,@[],nil);
    CGImageRef base = (__bridge CGImageRef)pixels;
    if (!base || CGImageGetWidth(base) != crop.size.width || CGImageGetHeight(base) != crop.size.height) return nil;
    size_t stride = CGImageGetBytesPerRow(base), height = CGImageGetHeight(base);
    if (!stride || stride > (budget-metadata)/height) return nil;
    RSEPinDocument *document = [RSEPinDocument new];
    document.basePixels = pixels;
    document.marks = layers;
    document.cost = metadata + height*stride;
    return document;
}

// The visible PNG is always authoritative. Rendering an eligible document in
// its new coordinate system makes the first visible frame match a later edit.
// An optional attachment must never be required to produce the ordinary PNG.
static id rsePinPixels(CGImageRef source, CGRect crop, NSArray<RSEMark *> *marks,
                       RSShape *shape, RSWatermark *watermark, RSFStyle finish, RSETool output,
                       BOOL sensitive, NSUInteger budget, RSEPinDocument **attachment) {
    *attachment = nil;
    if (!sensitive && !shape && !watermark && !rsfEnabled(finish)) {
        @try {
            RSEPinDocument *document = rseBuildPinDocument(source,crop,marks,budget);
            if (document) {
                id rendered = rseComposite((__bridge CGImageRef)document.basePixels,
                    (CGRect){CGPointZero,crop.size},document.marks,nil);
                if (rendered) {
                    *attachment = document;
                    return rendered;
                }
            }
        } @catch (NSException *error) {}
    }
    return rseFinalPixels(source,crop,marks,shape,watermark,finish,output);
}

static BOOL rseResumePin(RSECanvas *canvas, RSEPinDocument *document) {
    if (!canvas.applyToPin || canvas.overlay || !canvas.source || ![document isMemberOfClass:RSEPinDocument.class] ||
        !document.cost || document.cost > RSEPinDocumentLimit || !document.marks.count ||
        document.marks.count > 256 || !document.basePixels || canvas.history.count || canvas.undone.count ||
        canvas.marks.count || canvas.openingPinMarks) return NO;
    CGImageRef base = (__bridge CGImageRef)document.basePixels;
    CGImageRef picture = (__bridge CGImageRef)canvas.source;
    if (CGImageGetWidth(base) != CGImageGetWidth(picture) || CGImageGetHeight(base) != CGImageGetHeight(picture) ||
        !CGRectEqualToRect(canvas.selection,CGRectMake(0,0,CGImageGetWidth(base),CGImageGetHeight(base))))
        return NO;
    // Rebuild only safe add operations in visible stacking order. Undo may
    // remove all visible ink, never undo the crop or resurrect deleted marks.
    NSUInteger high = 0;
    if (!rseGroupTree(document.marks,&high) ||
        rseSensitivePin(document.marks,nil,NO,YES,canvas.selection,canvas.full)) return NO;
    for (RSEMark *m in document.marks) if (!rsePinLineStyle(m)) return NO;
    NSArray<RSEMark *> *layers = [[NSArray alloc] initWithArray:document.marks copyItems:YES];
    NSMutableSet *included = [NSMutableSet set];
    NSArray<RSEMark *> *marks = @[];
    NSMutableArray *history = [NSMutableArray arrayWithCapacity:document.marks.count];
    for (RSEMark *layer in layers) {
        // A top-level group is a single undo step, even if an unrelated
        // annotation is painted between two of its members.
        id root = layer.groupPath.firstObject ?: (id)layer;
        if ([included containsObject:root]) continue;
        RSEChange *step = [RSEChange new];
        step.before = marks;
        if (!high) marks = [marks arrayByAddingObject:layer];
        else {
            [included addObject:root];
            NSMutableArray *visible = [NSMutableArray array];
            for (RSEMark *member in layers) {
                id key = member.groupPath.firstObject ?: (id)member;
                if ([included containsObject:key]) [visible addObject:member];
            }
            marks = [visible copy];
        }
        step.after = marks;
        [history addObject:step];
    }
    canvas.groupSerial = high;
    canvas.groupScope = nil;
    canvas.source = document.basePixels;
    canvas.openingPinMarks = canvas.marks = marks;
    canvas.history = history;
    canvas.tool = RSEEdit;
    [canvas refresh];
    return YES;
}
