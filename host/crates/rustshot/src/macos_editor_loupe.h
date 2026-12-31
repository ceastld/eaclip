// A display-only view. It never retains the capture or contributes to export.
extern bool rustshot_loupe_tile(uint32_t,uint32_t,uint32_t,uint32_t,uint32_t [6]);
extern bool rustshot_loupe_labels(uint32_t,int32_t,int32_t,int32_t,int32_t,bool,bool,char [64]);

@interface RSELoupe : NSView
@property(strong) id tile;
@property(copy) NSString *color, *coordinates;
@property NSPoint pixel, center;
@property uint32_t rgb;
@property BOOL hex, desktop;
@property BOOL pin, copied;
- (BOOL)sample:(CGImageRef)source pixel:(NSPoint)pixel desktopFrame:(NSRect)desktop;
- (BOOL)sample:(CGImageRef)source pixel:(NSPoint)pixel desktopPoint:(NSPoint)point;
@end

// Compiled once in macos_editor.m. The pin uses the same tile, label formatter
// and drawing code with a different coordinate projection and lifetime.
#ifndef RUSTSHOT_LOUPE_DECLARATIONS_ONLY
@implementation RSELoupe
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)point { return nil; }
- (BOOL)sample:(CGImageRef)source pixel:(NSPoint)pixel desktopFrame:(NSRect)desktop {
    if (!source || !CGImageGetWidth(source) || !CGImageGetHeight(source)) return NO;
    CGFloat w = CGImageGetWidth(source), h = CGImageGetHeight(source);
    if (NSIsEmptyRect(desktop)) desktop = NSMakeRect(0,0,w,h);
    NSPoint point = NSMakePoint(NSMinX(desktop) + (pixel.x+.5)*NSWidth(desktop)/w,
                                NSMinY(desktop) + (pixel.y+.5)*NSHeight(desktop)/h);
    return [self sample:source pixel:pixel desktopPoint:point];
}
- (BOOL)sample:(CGImageRef)source pixel:(NSPoint)pixel desktopPoint:(NSPoint)point {
    if (!source || !(pixel.x >= 0 && pixel.y >= 0 && pixel.x < CGImageGetWidth(source) &&
        pixel.y < CGImageGetHeight(source)) || CGImageGetWidth(source) > INT32_MAX ||
        CGImageGetHeight(source) > INT32_MAX) return NO;
    uint32_t w = (uint32_t)CGImageGetWidth(source), h = (uint32_t)CGImageGetHeight(source);
    uint32_t tile[6];
    if (!rustshot_loupe_tile(w,h,(uint32_t)pixel.x,(uint32_t)pixel.y,tile)) return NO;
    // ImageIO has already decoded the source on a worker. Convert just this
    // small tile to sRGB. A crop alone would retain the entire desktop provider.
    if (!_tile || !NSEqualPoints(_pixel,pixel)) {
        CGRect crop = CGRectMake(tile[0],tile[1],tile[2],tile[3]);
        CGImageRef part = CGImageCreateWithImageInRect(source,crop);
        if (!part) return NO;
        CGContextRef ctx = rseBitmap(tile[2],tile[3]);
        if (!ctx) { CGImageRelease(part); return NO; }
        CGContextSetBlendMode(ctx,kCGBlendModeCopy);
        CGContextDrawImage(ctx,(CGRect){CGPointZero,crop.size},part);
        CGImageRelease(part);
        const uint8_t *bytes = CGBitmapContextGetData(ctx);
        const uint8_t *p = bytes + CGBitmapContextGetBytesPerRow(ctx)*tile[5] + tile[4]*4;
        // Transparent pixels have no unambiguous displayed color.
        id pixels = p[3] == 255 ? CFBridgingRelease(CGBitmapContextCreateImage(ctx)) : nil;
        uint32_t color = ((uint32_t)p[0]<<16) | ((uint32_t)p[1]<<8) | p[2];
        CGContextRelease(ctx);
        if (!pixels) return NO;
        _tile = pixels;
        _pixel = pixel;
        _center = NSMakePoint(tile[4],tile[5]);
        _rgb = color;
    }
    // Quartz desktop points and Retina source pixels are different spaces.
    // Express the selected point relative to this display in the shared formatter.
    CGFloat dx = floor(point.x) - pixel.x;
    CGFloat dy = floor(point.y) - pixel.y;
    if (!(dx >= INT32_MIN && dx <= INT32_MAX && dy >= INT32_MIN && dy <= INT32_MAX)) return NO;
    char text[64];
    if (!rustshot_loupe_labels(_rgb,(int32_t)pixel.x,(int32_t)pixel.y,(int32_t)dx,(int32_t)dy,
                               _hex,!_desktop,text)) return NO;
    _color = [NSString stringWithUTF8String:text];
    _coordinates = [NSString stringWithUTF8String:text+24];
    self.needsDisplay = YES;
    return _color.length && _coordinates.length;
}

- (void)drawRect:(NSRect)dirty {
    if (!_tile) return;
    NSRect bounds = self.bounds;
    NSBezierPath *card = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(bounds,.5,.5)
                                                        xRadius:10 yRadius:10];
    [rseBarColour(self,RSEBackground) setFill];
    [card fill];
    [rseBarColour(self,RSEBorder) setStroke];
    [card stroke];
    CGContextRef c = NSGraphicsContext.currentContext.CGContext;
    NSRect grid = NSMakeRect(12,10,180,132);
    NSRect focus = NSMakeRect(NSMinX(grid)+84,NSMinY(grid)+60,12,12);
    CGContextSaveGState(c);
    CGContextClipToRect(c,grid);
    [NSColor.blackColor setFill];
    NSRectFill(grid);
    CGImageRef image = (__bridge CGImageRef)_tile;
    CGContextSetInterpolationQuality(c,kCGInterpolationNone);
    rseImage(c,image,CGRectMake(NSMinX(focus)-12*_center.x,NSMinY(focus)-12*_center.y,
                                  12*CGImageGetWidth(image),12*CGImageGetHeight(image)));
    CGContextSetRGBFillColor(c,0,0,0,.24);
    for (int x=12; x<180; x+=12) CGContextFillRect(c,CGRectMake(NSMinX(grid)+x,NSMinY(grid),.75,132));
    for (int y=12; y<132; y+=12) CGContextFillRect(c,CGRectMake(NSMinX(grid),NSMinY(grid)+y,180,.75));
    CGContextSetRGBFillColor(c,.14,.55,1,.22);
    CGContextAddRect(c,CGRectMake(NSMinX(grid),NSMinY(focus),180,12));
    CGContextAddRect(c,CGRectMake(NSMinX(focus),NSMinY(grid),12,132));
    CGContextFillPath(c);
    NSColor *sample = [NSColor colorWithSRGBRed:(_rgb>>16)/255. green:((_rgb>>8)&255)/255.
                                         blue:(_rgb&255)/255. alpha:1];
    [sample setFill];
    NSRectFill(focus);
    CGContextSetLineWidth(c,1);
    CGContextSetRGBStrokeColor(c,0,0,0,1);
    CGContextStrokeRect(c,NSInsetRect(focus,-1.5,-1.5));
    CGContextSetRGBStrokeColor(c,1,1,1,1);
    CGContextStrokeRect(c,NSInsetRect(focus,-.5,-.5));
    CGContextRestoreGState(c);
    NSBezierPath *swatch = [NSBezierPath bezierPathWithRoundedRect:NSMakeRect(12,151,22,18)
                                                           xRadius:4 yRadius:4];
    [sample setFill];
    [swatch fill];
    [rseBarColour(self,RSEBorder) setStroke];
    [swatch stroke];
    NSDictionary *values = @{NSFontAttributeName:[NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightMedium],
                              NSForegroundColorAttributeName:rseBarColour(self,RSEForeground)};
    [_color drawAtPoint:NSMakePoint(41,152) withAttributes:values];
    [[_coordinates stringByAppendingString:_desktop ? @" pt" : @" px"]
        drawAtPoint:NSMakePoint(12,175) withAttributes:values];
    NSDictionary *hint = @{NSFontAttributeName:[NSFont systemFontOfSize:11],
                            NSForegroundColorAttributeName:rseBarColour(self,RSEMuted)};
    NSString *copyHint = _copied ? rseBarText(@"已复制颜色",@"Color copied") :
        rseBarText(@"C 复制颜色    ⇧ 切换 RGB / HEX",@"C Copy color    ⇧ RGB / HEX");
    NSString *positionHint = _pin ? rseBarText(@"P 切换坐标    Esc 退出取色",@"P Coordinates    Esc Exit") :
        rseBarText(@"P 切换坐标    I 隐藏放大镜",@"P Coordinates    I Hide loupe");
    [copyHint drawAtPoint:NSMakePoint(12,198) withAttributes:hint];
    [positionHint drawAtPoint:NSMakePoint(12,214) withAttributes:hint];
}
@end
#endif
