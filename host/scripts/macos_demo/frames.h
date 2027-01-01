#pragma once
#import <AppKit/AppKit.h>

// Record only the synthetic view tree. No desktop, window-server pixels,
// general pasteboard, user files or accessibility session are required.
static void ecDemoFrame(NSView *view, NSString *prefix, int index, NSPoint mouse, BOOL down) {
    @autoreleasepool {
        NSString *dir = NSProcessInfo.processInfo.environment[@"EACLIP_DEMO_FRAMES"];
        NSRect bounds = view.bounds;
        if (!NSThread.isMainThread || !dir.isAbsolutePath || NSIsEmptyRect(bounds) ||
            NSWidth(bounds) > 1440 || NSHeight(bounds) > 1000 || index < 0 || index >= 240)
            abort();
        // Each fixture owns its native window and keeps it offscreen.
        if (!view.window || view.window.visible) abort();
        NSAppearance *light = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
        view.appearance = light;
        [view layoutSubtreeIfNeeded];
        NSInteger scale = NSWidth(bounds) < 900 ? 2 : 1;
        NSBitmapImageRep *frame = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
            pixelsWide:NSWidth(bounds)*scale pixelsHigh:NSHeight(bounds)*scale
            bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
            colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:32];
        frame.size = bounds.size;
        if (!frame) abort();
        [light performAsCurrentDrawingAppearance:^{
            [view cacheDisplayInRect:bounds toBitmapImageRep:frame];
            // These controls normally draw over the window's own
            // background, which is outside the cached content view.
            if ([prefix isEqualToString:@"compare"] || [prefix isEqualToString:@"adjust"]) {
                [NSGraphicsContext saveGraphicsState];
                NSGraphicsContext.currentContext =
                    [NSGraphicsContext graphicsContextWithBitmapImageRep:frame];
                [view.window.backgroundColor setFill];
                NSRectFillUsingOperation(NSMakeRect(0, 0, NSWidth(bounds), NSHeight(bounds)),
                                         NSCompositingOperationDestinationOver);
                [NSGraphicsContext restoreGraphicsState];
            }
        }];

        // A local event has no WindowServer cursor. Paint the system pointer
        // at its actual hotspot and ring a held press for the viewer.
        if (NSPointInRect(mouse,bounds)) {
            NSGraphicsContext *ctx = [NSGraphicsContext graphicsContextWithBitmapImageRep:frame];
            [NSGraphicsContext saveGraphicsState];
            NSGraphicsContext.currentContext = ctx;
            NSPoint p = NSMakePoint(mouse.x-NSMinX(bounds),
                view.flipped ? NSMaxY(bounds)-mouse.y : mouse.y-NSMinY(bounds));
            if (down) {
                NSBezierPath *ring = [NSBezierPath bezierPathWithOvalInRect:NSMakeRect(p.x-13,p.y-13,26,26)];
                [[NSColor colorWithSRGBRed:.14 green:.58 blue:1 alpha:.32] setFill];
                [ring fill];
                [[NSColor colorWithWhite:1 alpha:.94] setStroke];
                ring.lineWidth = 2;
                [ring stroke];
            }
            NSCursor *cursor = NSCursor.arrowCursor;
            NSSize sz = cursor.image.size;
            NSPoint hot = cursor.hotSpot;
            [cursor.image drawInRect:NSMakeRect(p.x-hot.x,p.y-sz.height+hot.y,sz.width,sz.height)
                fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1];
            [NSGraphicsContext restoreGraphicsState];
        }
        NSString *name = [NSString stringWithFormat:@"%@-%04d.png",prefix,index];
        NSData *png = [frame representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        if (!png.length || ![png writeToFile:[dir stringByAppendingPathComponent:name]
                                 options:NSDataWritingWithoutOverwriting error:NULL]) abort();
        if (!index) NSLog(@"%@ recording %ld × %ld",prefix,(long)frame.pixelsWide,(long)frame.pixelsHigh);
    }
}
