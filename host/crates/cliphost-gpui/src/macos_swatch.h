// Shared color preview for Quick Copy, Quick Paste and copy notices.
#import <AppKit/AppKit.h>

static void drawSwatch(NSArray<NSNumber *> *rgba, NSRect rect, CGFloat radius) {
    NSBezierPath *shape = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(rect,.5,.5)
        xRadius:radius yRadius:radius];
    [NSGraphicsContext saveGraphicsState];
    [shape addClip];
    if (rgba[3].integerValue < 255) {
        CGFloat step = NSWidth(rect) < 30 ? 4 : 8;
        [[NSColor colorWithSRGBRed:.94 green:.94 blue:.94 alpha:1] setFill];
        NSRectFill(rect);
        [[NSColor colorWithSRGBRed:.61 green:.61 blue:.61 alpha:1] setFill];
        for (NSInteger y=0; y*step<NSHeight(rect); ++y)
            for (NSInteger x=y%2; x*step<NSWidth(rect); x+=2)
                NSRectFill(NSMakeRect(NSMinX(rect)+x*step,NSMinY(rect)+y*step,step,step));
    }
    [[NSColor colorWithSRGBRed:rgba[0].doubleValue/255. green:rgba[1].doubleValue/255.
        blue:rgba[2].doubleValue/255. alpha:rgba[3].doubleValue/255.] setFill];
    NSRectFillUsingOperation(rect, NSCompositingOperationSourceOver);
    [NSGraphicsContext restoreGraphicsState];
    [NSColor.separatorColor setStroke];
    [shape stroke];
}
