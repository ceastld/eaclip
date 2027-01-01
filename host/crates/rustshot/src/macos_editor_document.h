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

static BOOL rseSensitivePin(NSArray<RSEMark *> *marks, RSShape *shape, BOOL stitched,
                            BOOL applying, CGRect crop, CGRect full) {
    if (shape || stitched || (applying && !CGRectEqualToRect(crop,full))) return YES;
    for (RSEMark *m in marks) {
        if (rseProtected(m) || m.mosaic || m.fillRuns || m.cut || m.filled ||
            (m.tool == RSEText && (m.decoration.background || !rseValidDecoration(rseDecoration(m)))) ||
            (m.tool == RSEHighlightBox && rseMarkOpacity(m) == 100)) return YES;
    }
    return NO;
}

// Whitelist both the tools and their fields. Never copy a filter texture,
// an eraser mask, samples or text from a mark that no longer draws that text.
static RSEMark *rsePinInk(RSEMark *m, CGRect crop) {
    switch (m.tool) {
        case RSEArrow: case RSELine: case RSEBox: case RSEOval:
        case RSETriangle: case RSEDiamond: case RSEStar: case RSEText:
            break;
        default: return nil;
    }
    if (m.path || m.mosaic || m.fillRuns || m.cut || m.filled || !m.colour ||
        !rseMarkOpacity(m) || !(m.weight > 0) || !isfinite(m.weight) ||
        m.rotation < -180 || m.rotation > 180 || m.rotation % 15 ||
        (m.rotation && !m.rotationCount) || m.rotationCount > 256 ||
        (m.rotationCount && (!isfinite(m.rotationPivot.x) || !isfinite(m.rotationPivot.y)))) return nil;
    // A text background can obscure the original. Never retain it underneath
    // a removable object, even if the current opacity is less than 100%.
    if (m.tool == RSEText && (!m.label.length || m.label.length > RSETextLimit ||
        m.decoration.background || !rseValidDecoration(rseDecoration(m)) ||
        !(rseFontSize(m) >= RSEFontMin && rseFontSize(m) <= RSEFontMax))) return nil;
    CGRect ink = rseInkBounds(m);
    if (CGRectIsEmpty(ink) || !CGRectContainsRect(crop,CGRectIntegral(ink))) return nil;
    NSColor *colour = [m.colour colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if (!(colour.alphaComponent > 0)) return nil;
    RSEMark *layer = [RSEMark new];
    layer.tool = m.tool;
    if (m.tool == RSEBox) {
        if (!rseValidCorners(m.corners)) return nil;
        layer.corners = m.corners;
    }
    layer.groupPath = m.groupPath;
    layer.weight = m.weight;
    layer.colour = [NSColor colorWithSRGBRed:colour.redComponent green:colour.greenComponent
                                       blue:colour.blueComponent alpha:colour.alphaComponent];
    layer.opacity = @(rseMarkOpacity(m));
    layer.start = CGPointMake(m.start.x + m.offset.x - crop.origin.x,
                              m.start.y + m.offset.y - crop.origin.y);
    if (m.rotationCount) {
        layer.rotation = m.rotation;
        layer.rotationCount = m.rotationCount;
        layer.rotationPivot = CGPointMake(m.rotationPivot.x + m.offset.x - crop.origin.x,
                                         m.rotationPivot.y + m.offset.y - crop.origin.y);
    }
    if (m.tool == RSEText) {
        layer.end = layer.start;
        // Detach text storage too. A substring may share its original buffer.
        unichar text[RSETextLimit];
        [m.label getCharacters:text range:NSMakeRange(0,m.label.length)];
        layer.label = [[NSString alloc] initWithCharacters:text length:m.label.length];
        if (!layer.label) return nil;
        layer.fontSize = m.fontSize;
        layer.italic = m.italic;
        layer.regular = m.regular;
        layer.underline = m.underline;
        layer.strike = m.strike;
        if (m.fontFamily) {
            if (!rseFontNameValid(m.fontFamily) || !rseFontNameValid(m.plainFace) ||
                !rseFontNameValid(m.boldFace)) return nil;
            layer.fontFamily = m.fontFamily;
            layer.plainFace = m.plainFace;
            layer.boldFace = m.boldFace;
        }
        layer.alignment = m.alignment;
        layer.decoration = m.decoration;
    } else {
        layer.end = CGPointMake(m.end.x + m.offset.x - crop.origin.x,
                                m.end.y + m.offset.y - crop.origin.y);
        if (rseArrowTool(m.tool)) {
            layer.arrowKind = m.arrowKind;
            layer.bend = m.bend;
            layer.dashed = m.dashed;
        }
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
    if (!rseGroupTree(marks,NULL)) return nil;
    NSUInteger metadata = 4096 + 1024*marks.count;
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
    if (!rseGroupTree(document.marks,&high)) return NO;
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
