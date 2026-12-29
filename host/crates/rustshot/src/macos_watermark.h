#pragma once
#import <AppKit/AppKit.h>

// Immutable after creation. The export queue only uses the raster and layout.
typedef NS_ENUM(NSInteger, RSWPlacement) {
    RSWTile, RSWCenter, RSWTopLeft, RSWTopRight, RSWBottomLeft, RSWBottomRight
};
@interface RSWatermark : NSObject
@property(nonatomic,readonly) NSUInteger bytes;
@end

// Exactly one of text or a retained, normalized CGImage is provided.
// Text rasterization stays on the main thread. Geometry is in output pixels.
RSWatermark *rswMake(NSString *text, id logo, uint32_t rgb, NSInteger size, NSInteger opacity,
                     NSInteger angle, NSInteger gap, RSWPlacement placement);
void rswDraw(CGContextRef context, CGRect area, RSWatermark *mark);

// A flipped, top-left preview context in output pixels. Passing a nil parent
// presents a standalone step in a batch, after its folder picker has closed.
typedef void (^RSWPreview)(CGContextRef context, RSWatermark *mark);
typedef void (^RSWCompletion)(BOOL applied, RSWatermark *mark);
BOOL rswEdit(NSWindow *parent, CGSize size, RSWatermark *initial,
             RSWPreview draw, RSWCompletion finish);
