#pragma once

// White 640×480 fixture. Both the crop and the annotation have offsets.
static int rseSmokeHighlightRadiusPin(id source) {
    CGImageRef image = (__bridge CGImageRef)source;
    CGRect crop = CGRectMake(32,24,128,96), local = (CGRect){CGPointZero,crop.size};
    CGPoint corner = CGPointMake(18,18), center = CGPointMake(64,48);
    RSEMark *box = rseEffectFixture(RSEHighlightBox,CGPointMake(44,32),CGPointMake(140,96));
    box.offset = CGPointMake(4,8);
    box.colour = rseRGBColour(0xff0000);
    box.corners = rseLinkedCorners(24);
    RSFStyle plain = {0};

    for (uint32_t mode=RSEBlendMultiply;mode<=RSEBlendAlpha;mode++) {
        box.blend = mode;
        box.opacity = mode == RSEBlendMultiply ? @50 : @38;
        int faded = mode == RSEBlendMultiply ? 128 : 159; // Alpha uses 96/255.
        NSData *expected = rseWatermarkPixels(source,crop,@[box],nil);
        if (!rseEffectPixel(expected,18,18,255,255,255) || !rseEffectPixel(expected,64,48,255,faded,faded) ||
            rseSensitivePin(@[box],nil,NO,NO,crop,crop)) return 4250;
        RSEPinDocument *doc = nil;
        id pixels = rsePinPixels(image,crop,@[box],nil,nil,plain,RSEPin,NO,RSEPinDocumentLimit,&doc);
        RSEMark *layer = doc.marks.firstObject;
        if (!layer || layer == box || !rseSameCorners(layer.corners,box.corners) || layer.blend != mode ||
            !CGPointEqualToPoint(layer.start,CGPointMake(16,16)) || !CGPointEqualToPoint(layer.offset,CGPointZero) ||
            ![expected isEqual:rseCompositePixels(pixels,local)]) return 4251;

        RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,820,580)];
        v.source = pixels;
        v.applyToPin = ^NSString *(CGImageRef frame, NSData *png, RSEPinDocument *layers, BOOL sensitive) {
            return @"fixture";
        };
        [v configure];
        // Invalid attachments must leave the flattened picture and history untouched.
        RSEPinDocument *invalid = [RSEPinDocument new];
        invalid.basePixels = doc.basePixels;
        invalid.cost = doc.cost;
        RSEMark *bad = [layer copy];
        invalid.marks = @[bad];
        RSEBoxCorners rejected[] = {
            {{24,24,24,24},1}, {{24,8,24,24},0}, rseLinkedCorners(NAN), rseLinkedCorners(65536)
        };
        for (size_t i=0;i<sizeof(rejected)/sizeof(rejected[0]);i++) {
            bad.corners = rejected[i];
            if (rsePinInk(bad,local) || rseResumePin(v,invalid) || v.source != pixels ||
                v.marks.count || v.openingPinMarks || v.history.count || v.undone.count) return 4252;
        }
        if (!rseResumePin(v,doc) || v.history.count != 1 || v.marks.count != 1) return 4253;
        RSEMark *restored = v.marks.firstObject;
        if (restored == layer || !rseSameCorners(restored.corners,box.corners) ||
            rseHit(restored,corner,0) || !rseHit(restored,center,0)) return 4254;
        [v invoke:RSEUndo];
        if (v.marks.count || v.undone.count != 1) return 4255;
        [v invoke:RSERedo];
        if (v.marks.firstObject != restored ||
            ![expected isEqual:rseWatermarkPixels(v.source,local,v.marks,nil)]) return 4256;

        RSEMark *turned = rseTurned(@[restored],RSEObjectRight15).firstObject;
        if (!turned || !rseSameCorners(turned.corners,box.corners) ||
            rseHit(turned,CGPointApplyAffineTransform(corner,rsePlacement(turned)),0)) return 4257;
        RSEPinDocument *updated = nil;
        id applied = rsePinPixels((__bridge CGImageRef)v.source,local,@[turned],nil,nil,plain,
                                  RSEApplyPin,NO,RSEPinDocumentLimit,&updated);
        if (updated.marks.count != 1 || updated.marks.firstObject.rotation != turned.rotation ||
            !rseSameCorners(updated.marks.firstObject.corners,box.corners) ||
            ![rseWatermarkPixels(v.source,local,@[turned],nil) isEqual:rseCompositePixels(applied,local)]) return 4265;
        RSEMark *scaled = rseScaledMark(turned,CGPointZero,2,2,YES,YES);
        RSEMark *stretched = rseScaledMark(restored,CGPointZero,1.5,.5,NO,NO);
        if (!rseSameCorners(scaled.corners,rseLinkedCorners(48)) || scaled.weight != restored.weight ||
            stretched == restored || !rseSameCorners(stretched.corners,box.corners)) return 4266;
        bad.corners = rseLinkedCorners(40000);
        if (rseScaledMark(bad,CGPointZero,2,2,YES,NO) != bad) return 4258;

        RSEEraseStroke *dab = [RSEEraseStroke new];
        dab.diameter = 4;
        dab.crop = local;
        CGRect ink = rseInkBounds(restored);
        if (rseEraseHit(v.marks,0,ink,dab,corner,corner) != 0 ||
            rseEraseHit(v.marks,0,ink,dab,center,center) != 1) return 4259;
        RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(58,42),CGPointMake(70,54));
        NSArray *masked = @[restored,cover];
        if (rseEraseHit(masked,0,ink,dab,center,center) || !rseSensitivePin(masked,nil,NO,NO,local,local) ||
            rseBuildPinDocument((__bridge CGImageRef)v.source,local,masked,RSEPinDocumentLimit)) return 4260;

        // A fully opaque highlighter may hide underlying pixels, even in multiply mode.
        box.opacity = @100;
        BOOL sensitive = rseSensitivePin(@[box],nil,NO,NO,crop,crop);
        id flat = rsePinPixels(image,crop,@[box],nil,nil,plain,RSEPin,sensitive,RSEPinDocumentLimit,&doc);
        if (!sensitive || doc || rseBuildPinDocument(image,crop,@[box],RSEPinDocumentLimit) ||
            ![rseWatermarkPixels(source,crop,@[box],nil) isEqual:rseCompositePixels(flat,crop)]) return 4261;
    }

    // Multiply preserves transparent pixels. Alpha paints the rounded interior only.
    CGContextRef ctx = rseBitmap(128,96);
    if (!ctx) return 4262;
    CGContextClearRect(ctx,local);
    id clear = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    CGContextRelease(ctx);
    if (!clear) return 4263;
    box.blend = RSEBlendMultiply;
    box.opacity = @50;
    box = rsePinInk(box,crop);
    if (!box) return 4267;
    NSData *deep = rseWatermarkPixels(clear,local,@[box],nil);
    box.blend = RSEBlendAlpha;
    box.opacity = @38;
    NSData *alpha = rseWatermarkPixels(clear,local,@[box],nil);
    if (deep.length != 128*96*4 || alpha.length != deep.length ||
        ((const uint8_t *)deep.bytes)[(48*128+64)*4+3] ||
        ((const uint8_t *)alpha.bytes)[(18*128+18)*4+3] ||
        abs(((const uint8_t *)alpha.bytes)[(48*128+64)*4+3]-96)>1) return 4264;
    puts("Rounded highlighter pins preserved blend, transparency, geometry and undo without retaining protected pixels.");
    return 0;
}
