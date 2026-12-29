#pragma once
#import <AppKit/AppKit.h>
#include <stdint.h>

// Mirror the private ABI in macos_selection.rs. Each successful step returns
// an independently owned snapshot that may be held by history or an export.
typedef struct {
    void *state;
    uint32_t x, y, width, height, outputWidth, outputHeight, count, polygon;
} RSShapeInfo;

typedef NS_ENUM(uint32_t, RSShapeStep) {
    RSBeginPolygon = 1, RSBeginRegions, RSVertex, RSDoubleVertex,
    RSAddArea, RSRemoveArea, RSUndoStep, RSComplete
};

extern int rustshot_shape_step(const void *, uint32_t, double, double, double, double, double, RSShapeInfo *);
typedef struct { double x, y; } RSLassoPoint;
enum { RSLassoLimit = 2048 };
extern int rustshot_shape_lasso(const void *, double, double, double, double,
                               const RSLassoPoint *, size_t, RSShapeInfo *);
extern void rustshot_shape_drop(void *);
extern void rustshot_shape_outline(const void *, void *, void (*)(void *, double, double, double, double));
extern int rustshot_shape_render(const void *, uint8_t *, size_t, uint8_t **, size_t *);
extern void rustshot_shape_release(void *, const void *, size_t);

@interface RSShape : NSObject
@property(nonatomic, readonly) RSShapeInfo info;
@property(nonatomic, readonly) CGRect crop;
@property(nonatomic, readonly) CGPathRef path;
@property(nonatomic, readonly) BOOL lasso;
+ (instancetype)lasso:(NSData *)samples from:(RSShape *)blank host:(CGRect)host status:(int *)status;
+ (instancetype)step:(RSShapeStep)command from:(RSShape *)old value:(CGRect)value
                scale:(CGFloat)scale status:(int *)status;
@end
