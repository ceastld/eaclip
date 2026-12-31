#pragma once
// Synthetic line observations only. Exercise the real Rust selection model,
// keyword geometry, copy projection, local fill, protection and editor history.
// A plain crop may retain the larger source stride. Render every comparison
// into the same tightly packed RGBA layout, including the unmarked undo state.
static NSData *rseOCRPixels(RSECanvas *canvas, CGRect crop) {
    id output = rseComposite((__bridge CGImageRef)canvas.source,crop,canvas.marks,nil);
    return rseCompositePixels(output,crop);
}

static int rseSmokeOCRFilter(void) {
    CGRect crop = CGRectMake(16,16,128,96);
    NSArray<NSValue *> *rects = @[[NSValue valueWithRect:NSMakeRect(12,10,30,10)],
                                 [NSValue valueWithRect:NSMakeRect(12,42,30,10)],
                                 [NSValue valueWithRect:NSMakeRect(12,72,30,12)]];
    CGContextRef ctx = rseBitmap(160,128);
    if (!ctx) return 1200;
    CGContextSetRGBFillColor(ctx,1,1,1,1);
    CGContextFillRect(ctx,CGRectMake(0,0,160,128));
    CGContextSetRGBFillColor(ctx,0,0,1,1);
    for (NSValue *v in rects) {
        CGRect b = CGRectOffset(v.rectValue,16,16);
        b.origin.y = 128-CGRectGetMaxY(b);
        CGContextFillRect(ctx,b);
    }
    id source = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    CGContextRelease(ctx);
    if (!source) return 1201;
    RSECanvas *canvas = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    canvas.source = source;
    [canvas configure];
    canvas.selection = crop;
    RSEFindPass *pass = [[RSEFindPass alloc] initWithCanvas:canvas];
    id pixels = rseRenderSelection((__bridge CGImageRef)source,crop,canvas.marks,nil,nil);
    NSData *before = rseOCRPixels(canvas,crop);
    if (!rseEffectPixel(before,20,15,0,0,255) || !rseEffectPixel(before,20,48,0,0,255)) return 1202;
    NSString *text = @"留🎨\n删\n留🎨";
    RSPinReading *reading = rsEditorReadingFixture(text,pixels,rects);
    if (!reading || [reading editorLineRectsForPixels:source]) return 1203;
    RSEFindForm *plain = [[RSEFindForm alloc] initWithFrame:NSMakeRect(0,0,620,300)
        pass:pass pixels:pixels reading:rsEditorTextOnly(text) text:text plan:nil];
    plain.search.stringValue = @"留";
    [plain refreshQuery];
    if (plain.image.hits.count != 2 || plain.highlight.enabled ||
        ![plain.filter change:RSEOmit rows:NSMakeRange(0,1)] ||
        plain.image.hits.count != 1 || plain.filter.erase.enabled ||
        ![plain.filter prepare:[RSEOCRBatch new]]) return 1226;
    [plain discard];
    NSMutableData *plan = [NSMutableData dataWithLength:text.length];
    ((uint8_t *)plan.mutableBytes)[3] = ((uint8_t *)plan.mutableBytes)[5] = 1;
    RSEFindForm *form = [[RSEFindForm alloc] initWithFrame:NSMakeRect(0,0,620,300)
        pass:pass pixels:pixels reading:reading text:text plan:plan];
    RSEOCRFilter *filter = form.filter;
    if (!filter || !NSContainsRect(form.bounds,filter.frame) ||
        !NSContainsRect(filter.bounds,filter.erase.frame) || NSIntersectsRect(filter.frame,form.image.frame) ||
        NSIntersectsRect(filter.automatic.frame,filter.erase.frame)) return 1204;
    form.search.stringValue = @"删";
    [form refreshQuery];
    if (form.image.hits.count != 1 || !NSEqualRanges(form.body.selectedRange,NSMakeRange(4,1))) return 1205;
    [filter exclude:nil];
    if (![form.body.string isEqual:@"留🎨\n留🎨"] || ![form.body.paragraphs isEqual:form.body.string] ||
        ![reading.editorText isEqual:text] || form.image.hits.count || form.highlight.enabled ||
        filter.manual != 1 || !filter.undo.enabled || canvas.history.count) return 1206;
    // Text filtering is legal without an image binding. Erasure isn't.
    if (![filter prepare:[RSEOCRBatch new]]) return 1207;
    pass.render = pixels;
    form.search.stringValue = @"留";
    [form refreshQuery];
    [form step:form.nextHit];
    if (form.image.hits.count != 2 || !NSEqualRanges(form.body.selectedRange,NSMakeRange(4,1)) ||
        !CGRectEqualToRect(rseFrame(form.highlights.lastObject),CGRectMake(28,88,30,12))) return 1208;
    RSEFindBoardProbe *probe = [RSEFindBoardProbe new];
    RSERecognitionCopy *publisher = [RSERecognitionCopy new];
    publisher.pass = pass;
    publisher.field = form.body;
    if (![publisher publishTo:(NSPasteboard *)(id)probe expected:0 paragraphs:NO] ||
        ![probe.value isEqual:@"留🎨\n留🎨"]) return 1209;
    NSMenuItem *item = [NSMenuItem new];
    item.tag = 2;
    item.representedObject = @(filter.revision);
    [filter restoreItem:item];
    if (![form.body.string isEqual:text] || filter.manual || ![form.body.plan isEqual:plan]) return 1210;
    [filter undoLines:nil];
    [filter restoreItem:item]; // an expired menu cannot restore a later version
    if (filter.manual != 1 || ![form.body.string isEqual:probe.value]) return 1211;
    form.body.string = @"edited";
    [form refreshQuery];
    if (filter.undo.enabled || filter.erase.enabled || [filter change:RSUndoLines rows:NSMakeRange(0,0)] ||
        ![filter prepare:[RSEOCRBatch new]]) return 1212;
    form.body.string = probe.value;
    form.search.stringValue = @"";
    [form refreshQuery];
    form.body.selectedRange = NSMakeRange(0,form.body.string.length);
    [filter exclude:nil];
    if (form.body.string.length || filter.manual != 3 || !filter.restore.enabled) return 1213;
    if (![filter change:RSRestoreLines rows:NSMakeRange(0,3)] || ![form.body.string isEqual:text]) return 1214;
    form.body.selectedRange = NSMakeRange(0,5);
    [filter exclude:nil];
    if (filter.manual != 2 || ![form.body.string isEqual:@"留🎨"]) return 1215;
    RSEOCRBatch *batch = [RSEOCRBatch new];
    if ([filter prepare:batch] || batch.targets.count != 2) return 1216;
    filter.batch = batch;
    [filter resetPreview];
    if ([batch sample] != RSEFillCancelled || [filter commit:batch]) return 1217;
    batch = [RSEOCRBatch new];
    if ([filter prepare:batch] || [batch sample]) return 1218;
    filter.batch = batch;
    canvas.selection = CGRectOffset(crop,1,0);
    if ([filter commit:batch] || canvas.history.count) return 1219;
    canvas.selection = crop;
    if (![filter commit:batch] || [filter commit:batch] || canvas.marks.count != 2 ||
        canvas.history.count != 1 || !rseProtected(canvas.marks.firstObject) ||
        !rseProtected(canvas.marks.lastObject)) return 1220;
    NSData *after = rseOCRPixels(canvas,crop);
    if (!rseEffectPixel(after,20,15,255,255,255) || !rseEffectPixel(after,20,48,255,255,255) ||
        !rseEffectPixel(after,20,78,0,0,255)) return 1221;
    [canvas invoke:RSEUndo];
    if (![before isEqual:rseOCRPixels(canvas,crop)] || [filter commit:batch]) return 1222;
    [canvas invoke:RSERedo];
    if (![after isEqual:rseOCRPixels(canvas,crop)]) return 1223;
    [form discard];
    if (form.filter || form.reading || form.body.string.length) return 1224;
    [canvas invoke:RSEUndo];
    // The cover only reaches the left sampling ring, not the intended patch.
    [canvas commit:rseEffectFixture(RSECover,CGPointMake(20,26),CGPointMake(25,36))];
    pass = [[RSEFindPass alloc] initWithCanvas:canvas];
    pass.render = rseRenderSelection((__bridge CGImageRef)source,crop,canvas.marks,nil,nil);
    reading = rsEditorReadingFixture(text,pass.render,rects);
    form = [[RSEFindForm alloc] initWithFrame:NSMakeRect(0,0,780,460)
        pass:pass pixels:pass.render reading:reading text:text plan:plan];
    if (![form.filter change:RSEOmit rows:NSMakeRange(0,2)] ||
        [form.filter prepare:[RSEOCRBatch new]] != RSEFillOverlap ||
        canvas.marks.count != 1 || canvas.history.count != 1) return 1225;
    [form discard];
    puts("Screenshot OCR line filtering, restore, protected erasure and undo passed.");
    return 0;
}
