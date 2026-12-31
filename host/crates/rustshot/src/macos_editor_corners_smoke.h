// Production controls and canvas transactions on the synthetic white source.
// The test never presents a sheet, writes a profile or creates an actual pin.
static void rseCornerInput(RSECornerForm *form, NSInteger index, NSString *text) {
    form.segments.selectedSegment = index;
    [form choose:form.segments];
    form.value.stringValue = text;
    [form controlTextDidChange:nil];
}

static int rseSmokeCorners(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    v.overlay = YES;
    v.source = source;
    [v configure];
    NSRect crop = NSMakeRect(32,24,128,96);
    v.selection = crop;
    v.tool = RSEBox;
    [v refresh];
    [v layoutSubtreeIfNeeded];
    NSButton *entry = (NSButton *)[v.captureBar.properties viewWithTag:RSEBoxRadius];
    if (!entry.enabled || ![v.figureMenu itemWithTag:RSEBoxRadius].enabled ||
        !NSContainsRect(v.bounds,v.captureBar.properties.frame)) return 1900;
    RSECornerForm *form = v.cornerForm;
    if (!form || form.independent || form.segments.segmentCount != 4) return 1901;
    BOOL (^apply)(RSECornerForm *) = v.cornerCommit;
    [form toggle:nil];
    rseCornerInput(form,0,@"24");
    rseCornerInput(form,2,@"51");
    if (form.applyButton.enabled || apply(form) || v.history.count) return 1902;
    rseCornerInput(form,2,@"8");
    rseCornerInput(form,3,@"12.5");
    RSEBoxCorners style = {{24,0,8,12.5},1};
    if (!form.applyButton.enabled || !apply(form) || !rseSameCorners(v.boxCorners,style) ||
        v.history.count || apply(form)) return 1903;
    v.tool = RSEOval;
    v.tool = RSEBox;
    if (!rseSameCorners(v.boxCorners,style) || !rsepValid(RSEBox,@{@"filled":@0}) ||
        rsepValid(RSEBox,@{@"cornerTL":@1}) || rsepValid(RSECover,rsepCornerFields(style)) ||
        rsepValid(RSEBox,rsepCornerFields((RSEBoxCorners){{20,30,10,0},0}))) return 1904;

    // Drag backwards. The only large cutout must still be at the local TL.
    CGPoint a = CGPointMake(48,36), b = CGPointMake(144,108);
    RSEMark *box = rseEffectFixture(RSEBox,b,b);
    [v beginMark:box shift:NO];
    [v dragMarkTo:a shift:NO];
    [v commit:box];
    if (!rseSameCorners(box.corners,style) || v.marks.count != 1 || v.history.count != 1) return 1905;
    RSEMark *solid = [box copy];
    solid.filled = YES;
    if (rseHit(solid,CGPointMake(50,38),0) || !rseHit(solid,CGPointMake(142,38),0) ||
        rseHit(box,CGPointMake(90,66),0) || !rseHit(box,CGPointMake(90,36),0)) return 1906;
    NSData *output = rseWatermarkPixels(source,crop,@[solid],nil);
    if (!rseEffectPixel(output,18,14,255,255,255) || !rseEffectPixel(output,109,14,0,0,0) ||
        !rseEffectPixel(output,64,48,0,0,0)) return 1907;
    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(46,34),CGPointMake(62,52));
    cover.colour = [NSColor colorWithSRGBRed:1 green:0 blue:0 alpha:1];
    if (!rseEffectPixel(rseWatermarkPixels(source,crop,@[cover,solid],nil),18,14,255,0,0) ||
        !rseSensitivePin(@[solid],nil,NO,NO,crop,crop)) return 1908;

    // Reopen a nonzero crop as a layered pin. The original local corners,
    // hit tests and export survive the rebase. Filled objects remain flat.
    RSEPinDocument *doc = rseBuildPinDocument((__bridge CGImageRef)source,crop,@[box],RSEPinDocumentLimit);
    if (!doc || rseBuildPinDocument((__bridge CGImageRef)source,crop,@[solid],RSEPinDocumentLimit)) return 1909;
    RSECanvas *pin = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,800,600)];
    pin.source = rseRender((__bridge CGImageRef)source,crop,@[box]);
    pin.applyToPin = ^NSString *(CGImageRef image, NSData *bytes, RSEPinDocument *d, BOOL sensitive) {
        return @"fixture";
    };
    [pin configure];
    if (!rseResumePin(pin,doc) || !rseSameCorners(pin.marks.firstObject.corners,style) ||
        !rseHit(pin.marks.firstObject,CGPointMake(58,12),0)) return 1910;
    output = rseWatermarkPixels(pin.source,pin.selection,pin.marks,nil);
    if (!rseEffectPixel(output,64,12,0,0,0) || !rseEffectPixel(output,16,12,255,255,255)) return 1911;

    // Single local corner on a rotated object. A cancelled drag never
    // enters history and the next drag must restart from the same geometry.
    v.selection = v.full;
    v.tool = RSEEdit;
    RSEMark *turned = rseTurned(@[box],RSEObjectRight15).firstObject;
    v.marks = v.picks = @[turned];
    [v refresh];
    CGPoint handles[4];
    if (![v cornerHandles:handles marks:v.picks]) return 1912;
    CGSize d = CGSizeApplyAffineTransform(CGSizeMake(-8,8),rsePlacement(turned));
    CGPoint end = CGPointMake(handles[1].x+d.width,handles[1].y+d.height);
    [v pickAt:handles[1] doubleClick:NO];
    [v dragPickTo:end];
    if (v.cornerGrab != 2 || !v.preview.count || v.picked != turned) return 1913;
    [v editKey:53 shift:NO];
    if (v.preview || v.editingDrag || v.cornerGrab || v.history.count != 1 || v.picked != turned) return 1914;
    [v pickAt:handles[1] doubleClick:NO];
    [v dragPickTo:end];
    [v finishDrag:YES];
    RSEBoxCorners changed = v.picked.corners;
    if (fabs(changed.values[1]-sqrt(128.))>.001 || changed.values[0]!=24 ||
        changed.values[2]!=8 || changed.values[3]!=12.5 || v.history.count!=2) return 1915;
    [v invoke:RSEUndo];
    if (v.picked != turned || !rseSameCorners(v.picked.corners,style)) return 1916;
    [v invoke:RSERedo];
    if (!rseSameCorners(v.picked.corners,changed)) return 1917;
    RSEMark *scaled = rseScaledMark(turned,CGPointZero,2,2,YES,YES);
    if (!rseSameCorners(scaled.corners,(RSEBoxCorners){{48,0,16,25},1})) return 1918;

    // A mixed selection preserves every untouched radius and unrelated
    // annotation. Replaying an expired sheet cannot apply a second time.
    RSEMark *other = rseEffectFixture(RSEBox,CGPointMake(210,45),CGPointMake(354,150));
    other.corners = (RSEBoxCorners){{5,5,5,5},0};
    RSEMark *line = rseEffectFixture(RSELine,CGPointMake(172,33),CGPointMake(173,160));
    v.marks = v.picks = @[box,line,other];
    [v refresh];
    form = v.cornerForm;
    apply = v.cornerCommit;
    if (!form || form.mixed != 15 || form.value.stringValue.length || !apply(form) ||
        v.history.count != 2) return 1919;
    rseCornerInput(form,2,@"18");
    if (!apply(form) || apply(form) || v.history.count != 3 || v.marks[1] != line ||
        !rseSameCorners(v.marks[0].corners,(RSEBoxCorners){{24,0,18,12.5},1}) ||
        !rseSameCorners(v.marks[2].corners,(RSEBoxCorners){{5,5,18,5},1}) ||
        !rseSameCorners(v.boxCorners,style)) return 1920;
    [v invoke:RSEUndo];
    if (v.marks[0]!=box || v.marks[2]!=other) return 1921;
    [v invoke:RSERedo];
    form = v.cornerForm;
    [form toggle:nil];
    form.slider.doubleValue = 20;
    [form slide:form.slider];
    apply = v.cornerCommit;
    RSEBoxCorners linked = {{20,20,20,20},0};
    if (!apply(form) || !rseSameCorners(v.marks[0].corners,linked) ||
        !rseSameCorners(v.marks[2].corners,linked) || v.history.count != 4) return 1922;
    v.marks = @[box,cover];
    v.picks = @[box];
    if (v.canEditCorners || v.cornerForm || [v cornerHandles:handles marks:v.picks]) return 1923;
    puts("Rectangle corners checked shared curves, linked and mixed edits, rotated handles, undo and layered pins.");
    return 0;
}
