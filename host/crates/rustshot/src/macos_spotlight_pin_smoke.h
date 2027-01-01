#pragma once

// Exercise the ordinary capture -> pin -> edit path without an OS window.
// The caller supplies the isolated 128 x 96 image from rseSmokeEffects.
static int rseSmokeSpotlightPin(id source) {
    CGImageRef original = (__bridge CGImageRef)source;
    CGRect full = CGRectMake(0,0,128,96), crop = CGRectMake(8,8,112,80);
    RSFStyle plain = {0};
    RSEMark *a = rseEffectFixture(RSESpotlight,CGPointMake(18,14),CGPointMake(74,66));
    a.offset = CGPointMake(4,3);
    a.level = 41.25;
    a.weight = 0;
    a.opacity = @77;
    a.spotRadius = 11.5;
    a.colour = rseRGBColour(0x2277bb);
    RSEMark *b = [a copy];
    b.start = CGPointMake(46,21);
    b.end = CGPointMake(105,79);
    b.offset = CGPointZero;
    b.spotRadius = 83; // Radius retained after scaling, clipped only while drawing.
    NSArray *marks = @[a,b];
    if (rseSensitivePin(marks,nil,NO,NO,crop,full) || !rseSensitivePin(marks,nil,YES,NO,crop,full) ||
        !rseSensitivePin(marks,nil,NO,YES,crop,full)) return 3900;
    RSEPinDocument *doc = nil;
    id flat = rsePinPixels(original,crop,marks,nil,nil,plain,RSEPin,NO,RSEPinDocumentLimit,&doc);
    if (!flat || doc.marks.count != 2 || !doc.cost || doc.marks[0] == a ||
        !CGPointEqualToPoint(doc.marks[0].start,CGPointMake(14,9)) ||
        !CGPointEqualToPoint(doc.marks[0].offset,CGPointZero) || doc.marks[0].weight != 0 ||
        doc.marks[0].level != 41.25 || doc.marks[0].spotRadius != 11.5 || doc.marks[1].spotRadius != 83 ||
        rseMarkOpacity(doc.marks[1]) != 77 || rseColourRGB(doc.marks[1].colour) != 0x2277bb) return 3901;
    CGImageRef base = (__bridge CGImageRef)doc.basePixels;
    NSData *expected = rseFinishPixels(rseFinalPixels(original,crop,marks,nil,nil,plain,RSECopy));
    if (!expected.length || ![expected isEqual:rseFinishPixels(flat)] || !base || base == original ||
        CGImageGetWidth(base) != 112 || CGImageGetHeight(base) != 80) return 3902;
    RSEPinDocument *drop = nil;
    id fallback = rsePinPixels(original,crop,marks,nil,nil,plain,RSEPin,NO,doc.cost-1,&drop);
    if (drop || ![expected isEqual:rseFinishPixels(fallback)]) return 3903;

    RSECanvas *pin = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    pin.applyToPin = ^NSString *(CGImageRef image, NSData *png, RSEPinDocument *layers, BOOL sensitive) {
        return nil;
    };
    pin.source = flat;
    [pin configure];
    doc.marks[0].level = 100;
    if (rseResumePin(pin,doc) || pin.source != flat || pin.marks.count || pin.history.count) return 3904;
    doc.marks[0].level = 41.25;
    if (!rseResumePin(pin,doc) || pin.marks.count != 2 || pin.history.count != 2 ||
        pin.marks[0] == doc.marks[0] || pin.marks[0].weight != 0 || pin.marks[1].spotRadius != 83) return 3905;
    [pin invoke:RSEUndo];
    if (pin.marks.count != 1 || pin.marks[0].level != 41.25 || pin.marks[0].spotRadius != 11.5) return 3906;
    [pin invoke:RSERedo];
    if (pin.marks.count != 2 || ![expected isEqual:rseFinishPixels(rseComposite(base,pin.full,pin.marks,nil))])
        return 3907;
    // A visible border alone is a valid effect. Keep the two radii independent.
    RSEMark *left = [pin.marks[0] copy], *right = [pin.marks[1] copy];
    left.level = right.level = 0;
    left.weight = right.weight = 2.5;
    left.spotRadius = 4;
    id updated = rsePinPixels(base,pin.full,@[left,right],nil,nil,plain,RSEApplyPin,NO,RSEPinDocumentLimit,&drop);
    if (!updated || drop.marks.count != 2 || drop.marks[0].spotRadius != 4 ||
        drop.marks[1].spotRadius != 83 || drop.marks[1].level || drop.marks[0].weight != 2.5) return 3908;

    BOOL (^refused)(NSArray *) = ^BOOL(NSArray *candidate) {
        return rseSensitivePin(candidate,nil,NO,NO,crop,full) &&
            !rseBuildPinDocument(original,crop,candidate,RSEPinDocumentLimit);
    };
    RSEMark *bad = [a copy];
    bad.level = 100;
    // Even if a caller omits the sensitive flag, no removable attachment survives.
    id masked = rsePinPixels(original,full,@[bad],nil,nil,plain,RSEPin,NO,RSEPinDocumentLimit,&drop);
    if (!refused(@[bad]) || drop || !rseEffectPixel(rseFinishPixels(masked),3,4,0,0,0)) return 3909;
    for (NSNumber *n in @[@(-1), @101, @(NAN), @(INFINITY)]) {
        bad.level = n.doubleValue;
        if (!refused(@[bad])) return 3910;
    }
    bad.level = 0;
    if (!refused(@[bad])) return 3911;
    bad.weight = 2;
    bad.opacity = @0;
    if (!refused(@[bad])) return 3911;
    bad = [a copy];
    for (NSNumber *n in @[@(-1), @21, @(NAN), @(INFINITY)]) {
        bad.weight = n.doubleValue;
        if (!refused(@[bad])) return 3912;
    }
    bad = [a copy];
    for (NSNumber *n in @[@(-1), @65536, @(NAN), @(INFINITY)]) {
        bad.spotRadius = n.doubleValue;
        if (!refused(@[bad])) return 3913;
    }
    bad = rseEffectFixture(RSESpotlight,CGPointMake(32,32),CGPointMake(40,42));
    bad.weight = 20;
    if (!refused(@[bad])) return 3914;
    bad = [b copy];
    bad.level = 42;
    if (!refused(@[a,bad])) return 3915;
    bad.level = a.level;
    bad.weight = 1;
    if (!refused(@[a,bad])) return 3915;
    bad.weight = a.weight;
    bad.opacity = @76;
    if (!refused(@[a,bad])) return 3915;
    bad.opacity = a.opacity;
    bad.colour = NSColor.whiteColor;
    if (!refused(@[a,bad])) return 3915;
    bad = [a copy];
    bad.rotation = 15;
    bad.rotationCount = 1;
    if (!refused(@[bad])) return 3916;
    bad = [a copy];
    bad.groupPath = @[@1];
    if (!refused(@[bad])) return 3916;
    bad = [a copy];
    bad.offset = CGPointMake(-16,0);
    if (!refused(@[bad])) return 3917;
    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(32,24),CGPointMake(64,56));
    if (!refused(@[a,b,cover])) return 3918;
    NSMutableArray *many = [NSMutableArray array];
    for (NSUInteger i=0; i<=RSELightLimit; ++i) [many addObject:[a copy]];
    if (!refused(many)) return 3919;
    return 0;
}
