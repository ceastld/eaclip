#pragma once

// Reuse the real covered selection from rseSmokeFind. Exercise the same
// AppKit controls, final confirmation and undo stack as the visible sheet.
static int rseSmokeFindStyles(RSECanvas *canvas, id pixels, NSData *before, NSString *text) {
    [canvas invoke:RSEUndo];
    CGRect crop = canvas.selection;
    RSEMark *cover = canvas.marks.lastObject;
    if (canvas.marks.count != 1 || cover.tool != RSECover) return 3201;
    for (RSFindStyle style = RSFindHighlight; style <= RSFindStrike; ++style) @autoreleasepool {
        RSEFindPass *pass = [[RSEFindPass alloc] initWithCanvas:canvas];
        pass.render = pixels;
        RSEFindForm *form = [[RSEFindForm alloc] initWithFrame:NSMakeRect(0,0,620,300)
            pass:pass pixels:pixels reading:rsDirectReadingFixture() text:text
            plan:[NSMutableData dataWithLength:text.length]];
        if (form.markOptions.enabled || form.markMenu || form.highlight.action != @selector(finish:) ||
            form.highlight.target != form || !NSContainsRect(form.bounds,form.markOptions.frame) ||
            NSIntersectsRect(form.markOptions.frame,form.highlight.frame) ||
            NSIntersectsRect(form.markOptions.frame,form.body.joinButton.frame)) return 3202;
        form.search.stringValue = @"Bravo";
        [form refreshQuery];
        NSMenu *old = form.markMenu;
        form.search.stringValue = @"a";
        [form refreshQuery];
        if (!rsFindMenuSmoke(old,RSColorTag+3,form) || form.ink.selected ||
            !rsFindMenuSmoke(form.markMenu,style,form) || !rsFindMenuSmoke(form.markMenu,RSColorTag+4,form) ||
            form.ink.style != style || form.ink.selected != 0x378de5 || !form.markOptions.image ||
            [form.markMenu itemWithTag:style].state != NSControlStateValueOn ||
            [form.markMenu itemWithTag:RSColorTag+4].state != NSControlStateValueOn ||
            canvas.history.count != 1 || [form applyHighlights]) return 3203;
        if (![form confirmHighlights] || [form confirmHighlights] || form.markMenu) return 3204;
        // A sheet closes asynchronously. Any replacement render invalidates
        // the pending commit even when its dimensions happen to be equal.
        pass.render = nil;
        if ([form applyHighlights]) return 3205;
        pass.render = pixels;
        if (![form applyHighlights] || [form applyHighlights] || canvas.marks.count != 4 ||
            canvas.history.count != 2 || canvas.marks.lastObject != cover) return 3206;
        for (NSUInteger i = 0; i < 3; ++i) {
            RSEMark *mark = canvas.marks[i];
            RSETool tool = style == RSFindHighlight ? RSEHighlightBox : style == RSFindWave ? RSEPolyline : RSELine;
            if (mark.tool != tool || rseColourRGB(mark.colour) != 0x378de5 ||
                (style == RSFindWave && (!mark.path.count || !CGPointEqualToPoint(mark.end,rseLastVertex(mark)))))
                return 3207;
        }
        [form discard];
        NSData *after = rseWatermarkPixels(canvas.source,crop,canvas.marks,nil);
        if (!rsFindBlueMatches(after,128,96,style) || !rseEffectPixel(after,23,30,0,0,0) ||
            !rseEffectPixel(after,23,36,0,0,0) || !rseEffectPixel(after,56,30,255,255,255))
            return 3208+(int)style;
        [canvas invoke:RSEUndo];
        if (canvas.history.count != 1 || ![before isEqual:rseWatermarkPixels(canvas.source,crop,canvas.marks,nil)])
            return 3212;
        [canvas invoke:RSERedo];
        if (![after isEqual:rseWatermarkPixels(canvas.source,crop,canvas.marks,nil)]) return 3213;
        [canvas invoke:RSEUndo];
    }
    // An ultra-wide line must be complete or not exist at all.
    NSArray *wide = rseFindMarks(@[[NSValue valueWithRect:NSMakeRect(0,0,1,1)]],CGRectMake(0,0,4096,12),1);
    RSFindInk wave = {RSFindWave,0};
    NSMutableArray<RSEMark *> *batch = [NSMutableArray array];
    if (rseFindStyleMarks(wide,wave,1,batch) || batch.count ||
        !rseFindStyleMarks(wide,wave,256,batch) || batch.count < 2) return 3214;
    RSEMark *previous = nil;
    for (RSEMark *m in batch) {
        if (m.path.count >= RSEMaxVertices || !m.path.count ||
            (previous && !CGPointEqualToPoint(previous.end,m.start))) return 3215;
        previous = m;
    }
    NSString *many = [@"a" stringByPaddingToLength:RSMaxFindHits+1 withString:@"a" startingAtIndex:0];
    RSEFindPass *pass = [[RSEFindPass alloc] initWithCanvas:canvas];
    pass.render = pixels;
    RSPinReading *reading = rsEditorReadingFixture(many,pixels,@[[NSValue valueWithRect:NSMakeRect(4,4,90,12)]]);
    RSEFindForm *form = [[RSEFindForm alloc] initWithFrame:NSMakeRect(0,0,620,300)
        pass:pass pixels:pixels reading:reading text:many plan:nil];
    form.search.stringValue = @"a";
    [form refreshQuery];
    if (!form.image.hits.truncated || form.markOptions.enabled || form.highlight.enabled ||
        [form confirmHighlights] || [form applyHighlights] || canvas.history.count != 1) return 3216;
    [form discard];
    puts("Screenshot OCR batch styles, palette, masks and undo passed.");
    return 0;
}
