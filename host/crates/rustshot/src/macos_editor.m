// The document is immutable source pixels plus a bounded stack of vector marks.
// All geometry (including pen width) lives in unscaled, top-left image pixels.
#import <AppKit/AppKit.h>
#import <CoreText/CoreText.h>
#import <QuartzCore/QuartzCore.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <Vision/Vision.h>
#import "macos_quick_save.h"
#import "macos_local_file.h"
#import "macos_pin_document.h"
#import "macos_selection.h"
#import "macos_editor_arrow.h"
#import "macos_watermark.h"
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#import "macos_editor_lasso.h"
#include <sys/stat.h>
#include <fcntl.h>
#include <errno.h>
#include <unistd.h>

#import "macos_selection_size.h"
extern void rustshot_start_selection(uint32_t, void (^)(id, NSString *));
extern int rustshot_macos_clipboard_version(int64_t *);
extern int rustshot_publish_capture_png(NSPasteboard *, NSData *, NSInteger);
extern void rustshot_start_scroll(uint32_t, CGRect, CGSize, BOOL, BOOL, void (^)(id, NSString *));
extern int rustshot_movie_region(uint32_t, CGRect, CGSize);
extern const char *rustshot_movie_message(int);
// A return channel belongs to a single editor opened by an existing image pin.
// All other editors (including clipboard, file and gallery) pass nil.
typedef NSString *(^RSEPinApply)(CGImageRef, NSData *);
@class RSERegionAction, RSECanvas;
static int rsePresent(id source, uint32_t display, RSERegionAction *region,
                      RSEDocumentApply apply, RSEPinDocument *document, RSEPinAccess *access,
                      BOOL capture, RSECanvas *scrollOrigin);
typedef struct { double x, y, width, height; } RSEFrame;
extern RSEFrame rustshot_editor_fit(RSEFrame, uint32_t, uint32_t);
extern RSEFrame rustshot_editor_crop(double, double, double, double, uint32_t, uint32_t);
extern uint32_t rustshot_editor_annotation_shortcut(uint16_t, bool, bool, bool, bool);
extern uint32_t rustshot_editor_crop_edges(RSEFrame, CGPoint, uint32_t, uint32_t, double);
extern RSEFrame rustshot_editor_resize_crop(RSEFrame, uint32_t, CGPoint, CGPoint, uint32_t, uint32_t, bool);
extern RSEFrame rustshot_editor_wheel_crop(RSEFrame, uint32_t, uint32_t, int32_t);
enum { RSEKeepCrop, RSEReselectCrop, RSECancelCrop, RSERecoverBar };
extern uint32_t rustshot_capture_right_click(bool,bool,bool,bool);
typedef struct { double value; uint32_t parameter; } RSEWheelValue;
enum { RSEWheelWidth = 1, RSEWheelFont, RSEWheelRadius, RSEWheelOpacity };
extern RSEWheelValue rustshot_editor_wheel_value(const char *, bool, bool, double, int32_t);
extern int32_t rustshot_editor_wheel_steps(float *, float);
extern CGPoint rustshot_editor_snap(RSEFrame, CGPoint, CGPoint, uint32_t);
extern uint32_t rustshot_local_fill_padding(uint32_t, uint32_t);
extern int rustshot_local_fill_color(uint8_t *, size_t, uint32_t, uint32_t, const uint8_t *, size_t, uint32_t *);
static NSRect rseRect(RSEFrame f) { return NSMakeRect(f.x, f.y, f.width, f.height); }
static const NSUInteger rseLimit = 64 * 1024 * 1024;
typedef NS_ENUM(NSInteger, RSETool) {
    RSESelect, RSEPolygon, RSERegions, RSEEdit, RSEPen, RSEHighlight, RSELine, RSEArrow, RSEBox, RSEOval, RSEText,
    RSENumber, RSEMosaic, RSECover, RSELocalFill, RSEPicker, RSEColour, RSEWeight, RSEUndo, RSERedo,
    RSERecognize, RSECode, RSEScroll, RSEMovie, RSEPin, RSESave, RSEQuickSave, RSECopy, RSECancel,
    RSEApplyPin, RSEObjects, RSEWatermark, RSESpotlight, RSELens, RSEEffect, RSEStitch, RSEArrowStyle,
    RSEMosaicBrush, RSEBlur, RSEBlurBrush, RSEFigures, RSESmart,
    RSEEraser, RSEPixelEraser, RSELasso, RSETable, RSEFinish, RSEFillBrush,
    RSETriangle, RSEDiamond, RSEStar, RSEHighlightBox, RSEPolyline, RSECopyAndSave, RSECopyAndPin,
    RSESaveAndPin, RSECopySaveAndPin, RSECopyText, RSECopyTable, RSECopyQR, RSEOpenQR
};
enum { RSEComplete = 48001 }; // A command button, never a stored drawing tool.
typedef NS_ENUM(NSInteger, RSEObjectAction) {
    RSEObjectCopy, RSEObjectPaste, RSEObjectDuplicate, RSEObjectRaise, RSEObjectLower,
    RSEObjectFront, RSEObjectBack, RSEObjectDelete,
    RSEObjectGroup, RSEObjectUngroup, RSEObjectEnter, RSEObjectExit, RSEObjectRoot,
    RSEObjectLeft15, RSEObjectRight15, RSEObjectLeft90, RSEObjectRight90,
    RSEObjectHalfTurn, RSEObjectResetAngle, RSEObjectSelectAll
};
#import "macos_editor_toolbar.h"
#import "macos_editor_finish.h"
#import "macos_editor_finish_picker.h"

typedef NS_ENUM(uint32_t, RSESource) { RSERegion, RSECurrentScreen, RSELastRegion };

// One request belongs to one captured display. No clipboard contents,
// screenshots, output URLs or action lists are stored with the geometry.
@interface RSERegionAction : NSObject
@property(nonatomic) RSETool output;
@property(nonatomic,strong) RSQOptions *options;
@property(nonatomic) RSESource source;
@property(nonatomic) BOOL edit, privateFlow, guardBoard;
@property(nonatomic) NSInteger clipboardVersion;
@property(nonatomic) uint64_t generation;
@end
@implementation RSERegionAction
@end

static BOOL rseQuickOutput(RSETool tool) {
    return tool == RSEQuickSave || tool == RSECopyAndSave || tool == RSESaveAndPin || tool == RSECopySaveAndPin;
}

static BOOL rsePinPair(RSETool tool) {
    return tool == RSECopyAndPin || tool == RSESaveAndPin || tool == RSECopySaveAndPin;
}

static BOOL rseClipboardOutput(RSETool tool) {
    return tool == RSECopy || tool == RSERecognize || tool == RSECopyAndSave || tool == RSECopyAndPin ||
        tool == RSECopySaveAndPin || tool == RSECopyTable || tool == RSECopyQR;
}

static RSETool rseCompletionTool(RSQFinish action) {
    switch (action) {
        case RSQFinishCopy: return RSECopy;
        case RSQFinishCopySave: return RSECopyAndSave;
        case RSQFinishSave: return RSEQuickSave;
        case RSQFinishPin: return RSEPin;
        case RSQFinishCopyPin: return RSECopyAndPin;
        default: return RSESelect;
    }
}

static NSString *rseCompletionName(RSQFinish action) {
    switch (action) {
        case RSQFinishCopy: return rseBarText(@"复制",@"Copy");
        case RSQFinishCopySave: return rseBarText(@"复制并快存",@"Copy and Quick Save");
        case RSQFinishSave: return rseBarText(@"快存",@"Quick Save");
        case RSQFinishPin: return rseBarText(@"贴图",@"Pin");
        case RSQFinishCopyPin: return rseBarText(@"复制并贴图",@"Copy and Pin");
        default: return rseBarText(@"请检查“保存与输出”",@"Check Save & Output");
    }
}

static NSString *rseFlowName(RSETool output) {
    switch (output) {
        case RSECopy: return rseCompletionName(RSQFinishCopy);
        case RSEQuickSave: return rseCompletionName(RSQFinishSave);
        case RSECopyAndSave: return rseCompletionName(RSQFinishCopySave);
        case RSEPin: return rseCompletionName(RSQFinishPin);
        case RSECopyAndPin: return rseCompletionName(RSQFinishCopyPin);
        case RSESaveAndPin: return rseBarText(@"快存并贴图",@"Quick Save and Pin");
        case RSECopySaveAndPin: return rseBarText(@"复制、快存并贴图",@"Copy, Quick Save and Pin");
        case RSERecognize: return rseBarText(@"识字并复制",@"Recognize and Copy Text");
        case RSECopyTable: return rseBarText(@"识别并复制表格",@"Recognize and Copy Table");
        case RSECopyQR: return rseBarText(@"扫码并复制",@"Scan and Copy Code");
        case RSEOpenQR: return rseBarText(@"扫码并确认打开",@"Scan and Confirm Link");
        default: return nil;
    }
}

// Retain a receipt only for steps already committed to external destinations.
// A changed document invalidates it. Pin is always the final step.
@interface RSECopiedOutput : NSObject
@property(strong) NSData *png;
@property(copy) BOOL (^current)(void);
@property BOOL copied, published, verified;
- (BOOL)canFinishWithCopy;
@end
@implementation RSECopiedOutput
- (BOOL)canFinishWithCopy { return self.published && self.verified && !self.copied; }
@end

static RSERegionAction *rseRegionAction(RSETool output) {
    if (output == RSESelect) return nil;
    RSERegionAction *request = [RSERegionAction new];
    request.output = output;
    if (rseQuickOutput(output)) request.options = rsqCurrent();
    return request;
}

// Stable Rust RegionAction wire IDs. Never interpret a wire ID as a toolbar index.
static RSETool rseRegionTool(uint32_t action) {
    switch (action) {
        case 1: return RSECopy;
        case 2: return RSEPin;
        case 3: return RSERecognize;
        case 4: return RSECopyAndSave;
        case 5: return RSEQuickSave;
        case 6: return RSECopyAndPin;
        case 7: return RSESaveAndPin;
        case 8: return RSECopySaveAndPin;
        case 9: return RSECopyTable;
        case 10: return RSECopyQR;
        case 11: return RSEOpenQR;
        default: return RSESelect;
    }
}

static NSString *rseRegionHint(RSETool output) {
    switch (output) {
        case RSECopy: return rseBarText(@"拖动选择区域，松开即复制图片    Esc 取消",
            @"Drag to select. Release to copy the image.    Esc Cancel");
        case RSEPin: return rseBarText(@"拖动选择区域，松开即贴图    Esc 取消",
            @"Drag to select. Release to pin the image.    Esc Cancel");
        case RSERecognize: return rseBarText(@"拖动选择区域，松开即在本机识字并复制    Esc 取消",
            @"Drag to select. Release to recognize and copy text.    Esc Cancel");
        case RSECopyAndSave: return rseBarText(@"拖动选择区域，松开即复制并快速保存    Esc 取消",
            @"Drag to select. Release to copy and Quick Save.    Esc Cancel");
        case RSEQuickSave: return rseBarText(@"拖动选择区域，松开即快速保存    Esc 取消",
            @"Drag to select. Release to Quick Save.    Esc Cancel");
        default: return [NSString stringWithFormat:rseBarText(@"拖动选择区域，松开即%@    Esc 取消",
            @"Drag to select. Release to %@.    Esc Cancel"),rseFlowName(output)];
    }
}

static NSString *rseEditorTitle(BOOL stitched, BOOL pin) {
    if (stitched) return rseBarText(@"EaClip · 拼接成品",@"EaClip · Stitched Image");
    return pin ? rseBarText(@"EaClip · 标注原贴图",@"EaClip · Edit Original Pin")
               : rseBarText(@"EaClip · 图片标注",@"EaClip · Image Editor");
}

static BOOL rseApplyShortcut(unsigned short key, NSEventModifierFlags flags) {
    NSEventModifierFlags mask = NSEventModifierFlagCommand | NSEventModifierFlagControl |
        NSEventModifierFlagOption | NSEventModifierFlagShift;
    return (key == 36 || key == 76) && (flags & mask) == NSEventModifierFlagCommand;
}

static BOOL rseCopySaveShortcut(NSEvent *event) {
    NSEventModifierFlags mask = NSEventModifierFlagCommand | NSEventModifierFlagControl |
        NSEventModifierFlagOption | NSEventModifierFlagShift;
    return event.type == NSEventTypeKeyDown && (event.keyCode == 36 || event.keyCode == 76) &&
        (event.modifierFlags & mask) == (NSEventModifierFlagCommand | NSEventModifierFlagShift);
}

static RSETool rseSaveShortcut(NSEventModifierFlags flags) {
    NSEventModifierFlags extra = flags & (NSEventModifierFlagOption|NSEventModifierFlagControl|NSEventModifierFlagShift);
    // Keep the old Option shortcut when the optional global capture hotkey is off.
    return (extra == NSEventModifierFlagControl || extra == NSEventModifierFlagOption) ? RSEQuickSave : RSESave;
}

static const CGFloat rseWeights[] = {2, 4, 8, 14};
enum { RSEWeightCount = sizeof(rseWeights)/sizeof(rseWeights[0]) };

static BOOL rseFillTool(RSETool tool) { return tool == RSELocalFill || tool == RSEFillBrush; }
static BOOL rseBrush(RSETool tool) { return tool == RSEMosaicBrush || tool == RSEBlurBrush || tool == RSEFillBrush; }
static BOOL rseBlur(RSETool tool) { return tool == RSEBlur || tool == RSEBlurBrush; }
static BOOL rseFilter(RSETool tool) { return tool == RSEMosaic || tool == RSEMosaicBrush || rseBlur(tool); }
static CGFloat rseDiameter(CGFloat weight) { return MAX(16,weight*8); }

enum { RSEOutline = 1001, RSEFilled, RSEFinishLine, RSECancelLine, RSEBoxRadius, RSEUniformRadius, RSEMaxVertices = 512 };
static BOOL rseFigure(RSETool tool) {
    return tool == RSEBox || tool == RSEOval || (tool >= RSETriangle && tool <= RSEPolyline);
}
static NSString *rseFigureName(RSETool tool) {
    return rseFigure(tool) ? rseToolLabel(@(tool)) : nil;
}

enum { RSESnapPen = 1, RSESnapDirection, RSESnapSquare };
static uint32_t rseShiftConstraint(RSETool tool) {
    switch (tool) {
        case RSEMosaicBrush: case RSEBlurBrush: case RSEFillBrush: return RSESnapPen;
        case RSELine: case RSEArrow: case RSEPolyline: return RSESnapDirection;
        case RSETriangle: case RSEDiamond: case RSEStar: case RSEHighlightBox:
        case RSESpotlight: case RSELens:
        case RSEBox: case RSEOval: case RSEMosaic: case RSEBlur: return RSESnapSquare;
        default: return 0;
    }
}

static void rseOutline(void *context, double x, double y, double w, double h) {
    CGMutablePathRef path = context;
    if (w && h) CGPathAddRect(path,NULL,CGRectMake(x,y,w,h));
    else if (CGPathIsEmpty(path)) CGPathMoveToPoint(path,NULL,x,y);
    else CGPathAddLineToPoint(path,NULL,x,y);
}

@implementation RSShape {
    CGMutablePathRef _outline;
}
- (void)buildOutline {
    _outline = CGPathCreateMutable();
    rustshot_shape_outline(_info.state,_outline,rseOutline);
    if (_info.polygon && _info.count >= 3) CGPathCloseSubpath(_outline);
}
+ (instancetype)lasso:(NSData *)samples from:(RSShape *)blank host:(CGRect)host status:(int *)status {
    RSShape *next = [RSShape new];
    *status = rustshot_shape_lasso(blank.info.state,host.origin.x,host.origin.y,host.size.width,
        host.size.height,samples.bytes,samples.length / sizeof(RSLassoPoint),&next->_info);
    if (*status != 1) return nil;
    next->_lasso = YES;
    [next buildOutline];
    return next;
}
+ (instancetype)step:(RSShapeStep)command from:(RSShape *)old value:(CGRect)value
                scale:(CGFloat)scale status:(int *)status {
    RSShape *next = [RSShape new];
    *status = rustshot_shape_step(old ? old.info.state : NULL,command,value.origin.x,value.origin.y,
        value.size.width,value.size.height,scale,&next->_info);
    if (*status != 1) return nil;
    [next buildOutline];
    return next;
}
- (CGRect)crop { return CGRectMake(_info.x,_info.y,_info.width,_info.height); }
- (CGPathRef)path { return _outline; }
- (void)dealloc {
    if (_outline) CGPathRelease(_outline);
    rustshot_shape_drop(_info.state);
}
@end

// Value type shared by undo snapshots, worker renders and editable pins.
typedef struct {
    BOOL outline, background;
    NSUInteger width, alpha, radius;
    uint32_t outlineRGB, backgroundRGB;
} RSETextDecoration;

#import "macos_editor_corners.h"
@class RSECut;
@interface RSEMark : NSObject <NSCopying>
@property(nonatomic) RSETool tool;
@property(copy) NSArray<NSNumber *> *groupPath; // Outer to inner, no references to other marks.
@property CGPoint start, end, offset;
// The pivot is in the same local pixel space as start and end. Translation
// is applied last, so moving a group also moves its axis of rotation.
@property NSInteger rotation;
@property CGPoint rotationPivot;
@property NSUInteger rotationCount;
@property CGFloat weight;
@property RSEArrowKind arrowKind;
@property BOOL dashed;
@property BOOL filled;
@property RSEBoxCorners corners;
@property CGPoint bend; // midpoint displacement from the chord, in image pixels
@property CGFloat level; // lens magnification or shared spotlight dimming percent
@property CGFloat spotRadius; // source pixels, capped by the short side when drawn
@property(strong) NSColor *colour;
@property(copy) NSNumber *opacity; // Percent. Nil preserves the tool's original default.
@property uint32_t blend; // 0 keeps old marks and generated highlights unchanged.
@property(strong) NSMutableArray<NSValue *> *path;
@property BOOL smooth;
@property(strong) id penFit;
// Preserve immutable, potentially long traces through resize previews and
// history. This maps stored samples to local pixels before applying offset.
@property CGAffineTransform traceTransform;
@property(strong) RSECut *cut;
@property CGAffineTransform cutTransform;
@property(copy) NSString *label;
// Zero-initialized text keeps the original bold, left-aligned, weight-based style.
@property CGFloat fontSize;
@property CGFloat wrapWidth; // source pixels, zero for auto width and legacy labels
@property BOOL regular, italic;
@property BOOL underline, strike;
// Resolve the two local faces on the UI thread. Exports and restored pin
// layers only need immutable names, not the shared font manager.
@property(copy) NSString *fontFamily, *plainFace, *boldFace;
@property NSTextAlignment alignment;
@property RSETextDecoration decoration;
@property(strong) id mosaic;
// Packed, disjoint source-pixel runs. No image samples or unmarked pixels.
@property(strong) NSData *fillRuns;
@property CGRect brushBox, filterFrame, filterFootprint;
@property BOOL brushOverflow;
@end
@implementation RSEMark
@synthesize tool = _tool;
- (void)setTool:(RSETool)tool {
    if (tool == RSESpotlight && _tool != tool) self.level = 50;
    _tool = tool;
}
// Resizing and moving share committed samples with history and pending exports.
// A vertex edit replaces the path with its own mutable copy.
- (id)copyWithZone:(NSZone *)zone {
    RSEMark *m = [[RSEMark allocWithZone:zone] init];
    m.tool = self.tool;
    m.groupPath = self.groupPath;
    m.start = self.start;
    m.end = self.end;
    m.offset = self.offset;
    m.rotation = self.rotation;
    m.rotationPivot = self.rotationPivot;
    m.rotationCount = self.rotationCount;
    m.weight = self.weight;
    m.arrowKind = self.arrowKind;
    m.dashed = self.dashed;
    m.filled = self.filled;
    m.corners = self.corners;
    m.bend = self.bend;
    m.level = self.level;
    m.spotRadius = self.spotRadius;
    m.colour = self.colour;
    m.opacity = self.opacity;
    m.blend = self.blend;
    m.path = self.path;
    m.smooth = self.smooth;
    m.penFit = self.penFit;
    m.traceTransform = self.traceTransform;
    m.cut = self.cut;
    m.cutTransform = self.cutTransform;
    m.label = self.label;
    m.fontSize = self.fontSize;
    m.wrapWidth = self.wrapWidth;
    m.regular = self.regular;
    m.italic = self.italic;
    m.underline = self.underline;
    m.strike = self.strike;
    m.fontFamily = self.fontFamily;
    m.plainFace = self.plainFace;
    m.boldFace = self.boldFace;
    m.alignment = self.alignment;
    m.decoration = self.decoration;
    m.mosaic = self.mosaic;
    m.fillRuns = self.fillRuns;
    m.brushBox = self.brushBox;
    m.filterFrame = self.filterFrame;
    m.filterFootprint = self.filterFootprint;
    m.brushOverflow = self.brushOverflow;
    return m;
}
@end

// Committed marks are immutable. A snapshot of their references costs at most
// 256 pointers and preserves exact z-order, even for a discontiguous selection.
@interface RSEChange : NSObject
@property(copy) NSArray<RSEMark *> *before, *after, *oldPicks, *nextPicks;
@property(copy) NSArray<NSNumber *> *clearedScope;
@property(strong) RSWatermark *oldWatermark, *nextWatermark;
@property BOOL finishChange;
@property RSFStyle oldFinish, nextFinish;
@property uint32_t oldLook, nextLook;
@property BOOL selectionChange;
@property(strong) RSShape *oldShape, *nextShape;
@property NSRect oldCrop, nextCrop;
@end
@implementation RSEChange
@end

// Keep the active wheel transaction separate from the undo history. Weak
// references let closing a document or evicting an undo free all its marks.
@interface RSEWheelBurst : NSObject
@property(nonatomic,weak) RSEChange *change;
@property(nonatomic,weak) NSArray *targets;
@property RSETool tool;
@property uint32_t parameter;
@property NSUInteger revision;
@property NSRect crop;
@property NSTimeInterval time;
@property float remainder;
@end
@implementation RSEWheelBurst
@end

static CGContextRef rseBitmap(size_t width, size_t height) {
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL, width, height, 8, width * 4, rgb,
        kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(rgb);
    return ctx;
}

// CGImage has its own vertical convention. Flip locally for both display and export.
static void rseImage(CGContextRef ctx, CGImageRef image, CGRect rect) {
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, rect.origin.x, CGRectGetMaxY(rect));
    CGContextScaleCTM(ctx, 1, -1);
    CGContextDrawImage(ctx, CGRectMake(0, 0, rect.size.width, rect.size.height), image);
    CGContextRestoreGState(ctx);
}

static CGRect rseDab(CGPoint p, CGFloat width) {
    return CGRectMake(p.x-width/2,p.y-width/2,width,width);
}

static CGFloat rseInkWidth(RSEMark *m) {
    if (m.tool == RSEFillBrush) return m.weight;
    if (rseBrush(m.tool)) return rseDiameter(m.weight);
    return m.tool == RSEHighlight ? 5*m.weight : m.weight;
}

static CGRect rseBounds(RSEMark *mark) {
    if (!CGRectIsEmpty(mark.filterFrame)) return mark.filterFrame;
    if (rseBrush(mark.tool)) {
        CGFloat d = rseInkWidth(mark);
        CGRect box = CGRectUnion(rseDab(mark.start,d),rseDab(mark.end,d));
        return CGRectIsEmpty(mark.brushBox) ? box : CGRectUnion(box,mark.brushBox);
    }
    return CGRectStandardize(CGRectMake(mark.start.x, mark.start.y,
        mark.end.x - mark.start.x, mark.end.y - mark.start.y));
}

static BOOL rseProtected(RSEMark *mark) {
    return mark.tool == RSECover || rseFilter(mark.tool) || rseFillTool(mark.tool);
}

#import "macos_editor_colour.h"

// A lens samples only its own current frame. Nothing copied into a history
// entry or the internal object clipboard can contain a magnified raster.
static BOOL rseSameSpotStyle(RSEMark *a, RSEMark *b) {
    return a.level == b.level && a.weight == b.weight && rseMarkOpacity(a) == rseMarkOpacity(b) &&
        (a.colour == b.colour || [a.colour isEqual:b.colour]);
}

static void rseCopySpotStyle(RSEMark *from, RSEMark *to) {
    to.level = from.level;
    to.weight = from.weight;
    to.colour = from.colour;
    to.opacity = from.opacity;
}

static CGRect rseFrame(RSEMark *mark) {
    return CGRectIntegral(CGRectOffset(rseBounds(mark),mark.offset.x,mark.offset.y));
}

// Shape paths contain only line segments. Checking just the four corners
// would miss an internal hole or indentation. Reject any boundary crossing,
// including an entire contour contained inside the frame.
typedef struct { CGRect box; CGPoint first, last; BOOL blocked; } RSELensCheck;
static void rseCheckBoundary(void *context, const CGPathElement *item) {
    RSELensCheck *s = context;
    if (s->blocked) return;
    CGPoint end;
    switch (item->type) {
        case kCGPathElementMoveToPoint: s->last = s->first = item->points[0]; return;
        case kCGPathElementAddLineToPoint: end = item->points[0]; break;
        case kCGPathElementCloseSubpath: end = s->first; break;
        default: s->blocked = YES; return;
    }
    CGPoint start = s->last;
    s->last = end;
    CGFloat lo = 0, hi = 1;
    for (int axis=0; axis<2; ++axis) {
        CGFloat a = axis ? start.y : start.x, delta = (axis ? end.y : end.x)-a;
        CGFloat min = axis ? CGRectGetMinY(s->box) : CGRectGetMinX(s->box);
        CGFloat max = axis ? CGRectGetMaxY(s->box) : CGRectGetMaxX(s->box);
        if (delta == 0) {
            if (a < min || a > max) return;
        } else {
            CGFloat t0 = (min-a)/delta, t1 = (max-a)/delta;
            lo = MAX(lo,MIN(t0,t1));
            hi = MIN(hi,MAX(t0,t1));
            if (lo > hi) return;
        }
    }
    s->blocked = YES;
}

// Test the whole stroke, including intermediate bends, round caps and a dab
// with no drag. Inflate by an extra pixel to include the rasterized edges.
static BOOL rseMaskTouches(RSEMark *mask, CGRect box) {
    if (!rseProtected(mask) || !CGRectIntersectsRect(box,rseFrame(mask))) return NO;
    if (!rseBrush(mask.tool) || mask.brushOverflow) return YES;
    CGFloat pad = rseInkWidth(mask)/2+1;
    box = CGRectOffset(box,-mask.offset.x,-mask.offset.y);
    RSELensCheck check = {.box=CGRectInset(box,-pad,-pad),.last=mask.start};
    CGPoint p;
    CGPathElement line = {.type=kCGPathElementAddLineToPoint,.points=&p};
    for (NSValue *v in mask.path) {
        p = v.pointValue;
        rseCheckBoundary(&check,&line);
        if (check.blocked) return YES;
    }
    p = mask.end;
    rseCheckBoundary(&check,&line);
    return check.blocked;
}

static BOOL rseTouchesMask(CGRect box, NSArray<RSEMark *> *marks, RSEMark *draft) {
    if (rseMaskTouches(draft,box)) return YES;
    for (RSEMark *m in marks) if (rseMaskTouches(m,box)) return YES;
    return NO;
}

static BOOL rseSampleInside(CGRect box, CGRect crop, RSShape *shape) {
    if (CGRectIsEmpty(box) || !CGRectContainsRect(crop,box)) return NO;
    if (!shape) return YES;
    CGPoint center = CGPointMake(CGRectGetMidX(box),CGRectGetMidY(box));
    if (!shape.path || !CGPathContainsPoint(shape.path,NULL,center,false)) return NO;
    RSELensCheck check = {.box = CGRectInset(box,-1,-1)};
    CGPathApply(shape.path,&check,rseCheckBoundary);
    return !check.blocked;
}

static BOOL rseLensSafe(RSEMark *lens, CGRect crop, RSShape *shape, NSArray<RSEMark *> *marks,
                        RSEMark *draft) {
    CGRect box = rseFrame(lens);
    return box.size.width >= 8 && box.size.height >= 8 && box.size.width*box.size.height <= 40000000 &&
        rseSampleInside(box,crop,shape) && !rseTouchesMask(box,marks,draft);
}

static NSUInteger rseLayer(RSEMark *m) {
    return m.tool == RSELens ? 0 : m.tool == RSESpotlight ? 1 : 2;
}

enum { RSETextLimit = 2048, RSEFontMin = 8, RSEFontMax = 144 };

static CGFloat rseFontSize(RSEMark *m) {
    return (m.tool == RSEText || m.tool == RSENumber) && m.fontSize ? m.fontSize : MAX(14, m.weight * 5);
}

#import "macos_editor_typography.h"

static NSDictionary *rseLabelStyle(RSEMark *m) {
    CGFloat size = rseFontSize(m);
    NSString *face = m.regular ? m.plainFace : m.boldFace;
    NSFont *font = face ? [NSFont fontWithName:face size:size] : nil;
    if (!font) font = m.regular ? [NSFont systemFontOfSize:size] : [NSFont boldSystemFontOfSize:size];
    if (m.tool == RSENumber)
        return @{NSFontAttributeName:font,NSForegroundColorAttributeName:NSColor.whiteColor};
    // Slant fallback glyphs too, including fonts without an italic face.
    return @{NSFontAttributeName:font, NSForegroundColorAttributeName:m.colour,
             NSUnderlineStyleAttributeName:@(m.underline ? NSUnderlineStyleSingle : NSUnderlineStyleNone),
             NSStrikethroughStyleAttributeName:@(m.strike ? NSUnderlineStyleSingle : NSUnderlineStyleNone),
             NSObliquenessAttributeName:@(m.italic ? .2 : 0)};
}

static NSString *rseTextLines(NSString *text) {
    NSString *s = [text stringByReplacingOccurrencesOfString:@"\r\n" withString:@"\n"];
    return [[s componentsSeparatedByCharactersInSet:NSCharacterSet.newlineCharacterSet]
            componentsJoinedByString:@"\n"];
}

// Soft breaks are strictly a layout decision. Keep every character, including
// spaces and hard breaks, at its original UTF-16 offset for the text editor.
static NSArray<NSString *> *rseWrappedRows(NSArray<NSString *> *paragraphs, NSDictionary *style, CGFloat width) {
    NSMutableArray<NSString *> *rows = [NSMutableArray arrayWithCapacity:paragraphs.count];
    for (NSString *text in paragraphs) {
        if (!text.length) { [rows addObject:text]; continue; }
        NSAttributedString *line = [[NSAttributedString alloc] initWithString:text attributes:style];
        CTTypesetterRef typesetter = CTTypesetterCreateWithAttributedString((__bridge CFAttributedStringRef)line);
        if (!typesetter) { [rows addObject:text]; continue; }
        for (NSUInteger start=0; start<text.length;) {
            CFIndex count = CTTypesetterSuggestLineBreak(typesetter,(CFIndex)start,width);
            if (count <= 0) count = CTTypesetterSuggestClusterBreak(typesetter,(CFIndex)start,width);
            NSUInteger end = count > 0 ? start+MIN((NSUInteger)count,text.length-start) : start;
            // Never split an emoji sequence, even in a box narrower than one glyph.
            if (end > start && end < text.length) {
                NSRange last = [text rangeOfComposedCharacterSequenceAtIndex:end-1];
                if (NSMaxRange(last) > end) end = last.location;
            }
            if (end <= start) end = NSMaxRange([text rangeOfComposedCharacterSequenceAtIndex:start]);
            [rows addObject:[text substringWithRange:NSMakeRange(start,end-start)]];
            start = end;
        }
        CFRelease(typesetter);
    }
    return rows;
}

// Layout is in source pixels. The draft preview, caret map, hit tests,
// protection checks and final compositing all use these very same rows.
// Each draw (including background export) owns its own immutable font/style.
typedef void (^RSETextLine)(NSString *line, NSDictionary *style, CGRect local);
static CGSize rseTextRows(RSEMark *m, BOOL includeEmpty, RSETextLine visit) {
    NSDictionary *style = rseLabelStyle(m);
    NSFont *font = style[NSFontAttributeName];
    CGFloat overhang = m.italic ? ceil(font.pointSize*.2) : 0;
    if (!m.wrapWidth && ![m.label containsString:@"\n"]) {
        NSSize size = [m.label sizeWithAttributes:style];
        size.width += overhang;
        if (visit) visit(m.label,style,(CGRect){CGPointZero,size});
        return size;
    }
    NSArray<NSString *> *lines = [m.label componentsSeparatedByString:@"\n"];
    CGFloat box = MAX(0,m.wrapWidth-overhang);
    if (m.wrapWidth > 0) lines = rseWrappedRows(lines,style,MAX(1,box));
    NSMutableArray<NSNumber *> *widths = visit ? [NSMutableArray arrayWithCapacity:lines.count] : nil;
    CGFloat width = box, height = ceil(font.ascender-font.descender+font.leading);
    for (NSString *line in lines) {
        NSSize size = line.length ? [line sizeWithAttributes:style] : NSZeroSize;
        width = MAX(width,size.width);
        height = MAX(height,ceil(size.height));
        if (visit) [widths addObject:@(size.width)];
    }
    if (visit) {
        CGFloat align = m.alignment == NSTextAlignmentRight ? 1 : (m.alignment == NSTextAlignmentCenter ? .5 : 0);
        for (NSUInteger i=0; i<lines.count; i++) {
            CGFloat w = widths[i].doubleValue;
            if (w > 0 || includeEmpty)
                visit(lines[i],style,CGRectMake((width-w)*align,i*height,w+overhang,height));
        }
    }
    return CGSizeMake(width+overhang,height*lines.count);
}
static CGSize rseTextLayout(RSEMark *m, RSETextLine visit) {
    return rseTextRows(m,NO,visit);
}

#import "macos_editor_text_style.h"

static CGRect rseBadge(CGPoint center, NSSize size) {
    CGFloat radius = MAX(size.width, size.height) * .66;
    return CGRectMake(center.x-radius, center.y-radius, 2*radius, 2*radius);
}

static BOOL rseArrowTool(RSETool tool) {
    return tool == RSEArrow || tool == RSELine;
}
// Match the Windows LineStyle property. Highlighters and masks stay continuous.
static BOOL rseDashTool(RSETool t) {
    return t == RSEPen || rseArrowTool(t) || (rseFigure(t) && t != RSEHighlightBox);
}
enum { RSEASolid = RSEADart+1, RSEADashed, RSEAStraighten };
static RSEArrowKind rseKind(RSEMark *m) {
    return m.tool == RSELine ? RSEALine : m.arrowKind;
}
static RSEArrowPaths rseArrowPaths(RSEMark *m) {
    return rseaPaths((RSEAxis){m.start,m.end,m.bend},rseKind(m),m.weight);
}
// The canvas and exports both use top-left coordinates. Positive angles
// turn clockwise. Use exact coefficients at right angles so an edge on a
// crop boundary never gains an extra pixel when CGRectIntegral is applied.
static CGAffineTransform rsePlacement(RSEMark *m) {
    if (!m.rotation || rseProtected(m) || rseLayer(m) != 2)
        return CGAffineTransformMakeTranslation(m.offset.x,m.offset.y);
    CGFloat angle = m.rotation*M_PI/180;
    CGFloat c = cos(angle), s = sin(angle);
    if (!(m.rotation % 90)) { c = round(c); s = round(s); }
    CGPoint p = m.rotationPivot;
    return CGAffineTransformMake(c,s,-s,c,m.offset.x+p.x-c*p.x+s*p.y,
                                          m.offset.y+p.y-s*p.x-c*p.y);
}
static CGPoint rseLocalPoint(RSEMark *m, CGPoint p) {
    if (!m.rotation) return rseaAdd(p,m.offset,-1);
    return CGPointApplyAffineTransform(p,CGAffineTransformInvert(rsePlacement(m)));
}
static CGPoint rseArrowHandle(RSEMark *m) {
    CGPoint mid = rseaAt((RSEAxis){m.start,m.end,m.bend},.5);
    return CGPointApplyAffineTransform(mid,rsePlacement(m));
}

// A polyline stores its first vertex in start and all other fixed vertices
// in path. Only the live draft can have an extra segment to the pointer.
static CGAffineTransform rseTrace(RSEMark *m) {
    CGAffineTransform t = m.traceTransform;
    return t.a == 0 ? CGAffineTransformIdentity : t;
}
static CGPoint rseLastVertex(RSEMark *m) {
    return m.path.count ? CGPointApplyAffineTransform(m.path.lastObject.pointValue,rseTrace(m)) : m.start;
}
static CGPoint rseVertex(RSEMark *m, NSUInteger i) {
    CGPoint p = i ? CGPointApplyAffineTransform(m.path[i-1].pointValue,rseTrace(m)) : m.start;
    return CGPointApplyAffineTransform(p,rsePlacement(m));
}
static BOOL rseFillable(RSEMark *m) {
    return rseFigure(m.tool) && m.tool != RSEHighlightBox && (m.tool != RSEPolyline || m.path.count >= 2);
}
static BOOL rseFigureFilled(RSEMark *m) {
    return m.tool == RSEHighlightBox || (m.filled && rseFillable(m));
}

#import "macos_editor_smooth.h"

// Match annotation.rs::polygon_corners in top-left source coordinates. Use
// one path for the outline, interior hit tests, selection bounds and export.
static CGPathRef rseCreateFigure(RSEMark *m) {
    CGRect box = rseBounds(m);
    if (m.tool == RSEOval) return CGPathCreateWithEllipseInRect(box,NULL);
    if (rseCornerTool(m.tool)) return rseCreateBox(box,m.corners);
    if (m.tool == RSEPolyline && m.smooth) {
        CGPathRef curve = rseCreateSmoothPath(m);
        if (curve) return curve;
    }
    CGMutablePathRef path = CGPathCreateMutable();
    if (m.tool == RSEPolyline) {
        CGPathMoveToPoint(path,NULL,m.start.x,m.start.y);
        CGAffineTransform trace = rseTrace(m);
        for (NSValue *v in m.path) CGPathAddLineToPoint(path,&trace,v.pointValue.x,v.pointValue.y);
        if (!CGPointEqualToPoint(m.end,rseLastVertex(m))) CGPathAddLineToPoint(path,NULL,m.end.x,m.end.y);
        if (rseFigureFilled(m)) CGPathCloseSubpath(path);
        return path;
    }
    CGFloat x = CGRectGetMidX(box), y = CGRectGetMidY(box);
    CGPathMoveToPoint(path,NULL,x,CGRectGetMinY(box));
    if (m.tool == RSETriangle) {
        CGPathAddLineToPoint(path,NULL,CGRectGetMaxX(box),CGRectGetMaxY(box));
        CGPathAddLineToPoint(path,NULL,CGRectGetMinX(box),CGRectGetMaxY(box));
    } else if (m.tool == RSEDiamond) {
        CGPathAddLineToPoint(path,NULL,CGRectGetMaxX(box),y);
        CGPathAddLineToPoint(path,NULL,x,CGRectGetMaxY(box));
        CGPathAddLineToPoint(path,NULL,CGRectGetMinX(box),y);
    } else {
        CGFloat half = cos(M_PI/10), height = 1+sin(3*M_PI/10);
        for (int i=1; i<10; i++) {
            CGFloat angle = -M_PI_2+i*M_PI/5, radius = i%2 ? .381966 : 1;
            CGPathAddLineToPoint(path,NULL,x+box.size.width*radius*cos(angle)/(2*half),
                box.origin.y+box.size.height*(1+radius*sin(angle))/height);
        }
    }
    CGPathCloseSubpath(path);
    return path;
}

static CGRect rseLocalInkBounds(RSEMark *m) {
    CGRect box = rseBounds(m);
    if (m.tool == RSEText) {
        box = rseTextBounds(m);
    } else if (m.tool == RSENumber) {
        box = rseBadge(m.start,[m.label sizeWithAttributes:rseLabelStyle(m)]);
    } else if (rseBrush(m.tool)) {
        return rseFrame(m);
    } else if (rseFigure(m.tool)) {
        CGPathRef path = rseCreateFigure(m);
        CGRect ink = CGPathGetPathBoundingBox(path);
        CGPathRelease(path);
        if (!CGRectIsNull(ink)) box = ink;
        if (m.tool != RSEHighlightBox) box = CGRectInset(box,-m.weight/2,-m.weight/2);
    } else if (rseArrowTool(m.tool)) {
        RSEArrowPaths paths = rseArrowPaths(m);
        CGRect ink = rseaBounds(paths,m.weight);
        rseaRelease(paths);
        if (!CGRectIsNull(ink)) box = ink;
    } else {
        CGAffineTransform trace = rseTrace(m);
        for (NSValue *v in m.path)
            box = CGRectUnion(box,(CGRect){CGPointApplyAffineTransform(v.pointValue,trace),CGSizeZero});
        // Keep both raw and fitted bounds conservative for protected areas.
        CGPathRef curve = rseCreateSmoothPath(m);
        if (curve) {
            box = CGRectUnion(box,CGPathGetPathBoundingBox(curve));
            CGPathRelease(curve);
        }
        CGFloat pad = rseInkWidth(m)/2;
        box = CGRectInset(box,-pad,-pad);
    }
    return box;
}

static CGRect rseInkBounds(RSEMark *m) {
    CGRect box = rseLocalInkBounds(m);
    if (rseBrush(m.tool)) return box;
    return m.rotation ? CGRectApplyAffineTransform(box,rsePlacement(m)) : CGRectOffset(box,m.offset.x,m.offset.y);
}

static BOOL rseNearSegment(CGPoint p, CGPoint a, CGPoint b, CGFloat radius) {
    CGFloat x = b.x-a.x, y = b.y-a.y, length2 = x*x+y*y;
    CGFloat t = length2 > 0 ? ((p.x-a.x)*x+(p.y-a.y)*y)/length2 : 0;
    t = MIN(1,MAX(0,t));
    return hypot(p.x-a.x-t*x,p.y-a.y-t*y) <= radius;
}

#import "macos_editor_eraser.h"

// Points are in image coordinates. The extra pick tolerance is in view points.
static BOOL rseSpotContains(RSEMark *m, CGPoint point, CGFloat margin) {
    CGRect box = rseFrame(m);
    CGFloat radius = MIN(m.spotRadius,MIN(box.size.width,box.size.height)*.5);
    CGFloat x = MAX(CGRectGetMinX(box)+radius,MIN(point.x,CGRectGetMaxX(box)-radius));
    CGFloat y = MAX(CGRectGetMinY(box)+radius,MIN(point.y,CGRectGetMaxY(box)-radius));
    return hypot(point.x-x,point.y-y) <= radius+margin;
}

static BOOL rseHit(RSEMark *m, CGPoint p, CGFloat tolerance) {
    if (m.tool == RSESpotlight) return rseSpotContains(m,p,m.weight*.5+tolerance);
    if (m.cut && rseCutAt(m,p)) return NO;
    p = rseLocalPoint(m,p);
    if (m.tool == RSENumber) {
        CGRect badge = rseBadge(m.start,[m.label sizeWithAttributes:rseLabelStyle(m)]);
        return hypot(p.x-CGRectGetMidX(badge),p.y-CGRectGetMidY(badge)) <= badge.size.width/2+tolerance;
    }
    if (m.tool == RSEText) {
        CGPoint local = CGPointMake(p.x-m.start.x,p.y-m.start.y);
        RSETextDecoration style = rseDecoration(m);
        if (style.background && style.alpha) {
            CGRect back = rseTextBackground(CGPointZero,rseTextLayout(m,nil));
            if ([rseTextPath(back,style.radius) containsPoint:local]) return YES;
        }
        CGFloat reach = tolerance + (style.outline ? style.width : 0);
        __block BOOL hit = NO;
        rseTextLayout(m,^(NSString *line, NSDictionary *style, CGRect rect) {
            if (CGRectContainsPoint(CGRectInset(rect,-reach,-reach),local)) hit = YES;
        });
        return hit;
    }
    CGFloat radius = rseInkWidth(m)/2 + tolerance;
    CGRect box = rseBounds(m);
    if (m.tool == RSELens)
        return CGRectContainsPoint(CGRectInset(box,-radius,-radius),p);
    if (rseFigure(m.tool)) {
        CGPathRef path = rseCreateFigure(m);
        BOOL hit = (rseFigureFilled(m) && CGPathContainsPoint(path,NULL,p,false)) ||
            rseaOnStroke(path,p,2*(m.tool == RSEHighlightBox ? tolerance : radius));
        CGPathRelease(path);
        return hit;
    }
    if (rseArrowTool(m.tool)) {
        RSEArrowPaths paths = rseArrowPaths(m);
        BOOL hit = rseaHit(paths,p,m.weight,tolerance);
        rseaRelease(paths);
        return hit;
    }
    CGPathRef curve = rseCreateSmoothPath(m);
    if (curve) {
        BOOL hit = rseaOnStroke(curve,p,2*radius);
        CGPathRelease(curve);
        return hit;
    }
    CGPoint a = m.start;
    CGAffineTransform trace = rseTrace(m);
    for (NSValue *v in m.path) {
        CGPoint b = CGPointApplyAffineTransform(v.pointValue,trace);
        if (rseNearSegment(p,a,b,radius)) return YES;
        a = b;
    }
    return rseNearSegment(p,a,m.end,radius);
}

static BOOL rseCanTransfer(NSArray<RSEMark *> *picks, NSArray<RSEMark *> *marks);

// Editing a label reveals its entire string. A visible glyph or the space
// between lines must not make the masked part accessible to a text sheet.
static BOOL rseTextAccessible(RSEMark *m, NSArray<RSEMark *> *marks) {
    return m.tool != RSEText || rseCanTransfer(@[m],marks);
}

static BOOL rseTextSelectionSafe(NSArray<RSEMark *> *picks, NSArray<RSEMark *> *marks) {
    NSMutableArray *labels = nil;
    for (RSEMark *m in picks) if (m.tool == RSEText) {
        if (!labels) labels = [NSMutableArray array];
        [labels addObject:m];
    }
    return !labels || rseCanTransfer(labels,marks);
}

// Cover is composited last. A mosaic blocks picking through its own layer.
static RSEMark *rsePick(NSArray<RSEMark *> *marks, CGPoint point, CGFloat tolerance) {
    for (RSEMark *m in marks)
        if (m.tool == RSECover && CGRectContainsPoint(CGRectIntegral(rseBounds(m)),point)) return nil;
    for (RSEMark *m in marks.reverseObjectEnumerator) {
        if (rseMaskTouches(m,CGRectMake(floor(point.x),floor(point.y),1,1))) return nil;
        if (!rseProtected(m) && rseLayer(m) == 2 && rseHit(m,point,tolerance))
            return rseTextAccessible(m,marks) ? m : nil;
    }
    // A lens wholly inside a spotlight should remain selectable. Prefer a
    // touched outline, then the smaller of two nested effect regions.
    RSEMark *best = nil;
    CGFloat area = CGFLOAT_MAX;
    for (RSEMark *m in marks.reverseObjectEnumerator) {
        if (rseLayer(m) == 2 || !rseHit(m,point,tolerance)) continue;
        CGRect box = rseFrame(m);
        CGFloat radius = tolerance + m.weight/2;
        if (!CGRectContainsPoint(CGRectInset(box,radius,radius),point)) return m;
        CGFloat size = box.size.width*box.size.height;
        if (size < area) { area = size; best = m; }
    }
    return best;
}

// Do not snap a partially clipped mark when grabbing it. Oversized labels
// can still slide between the two edges of the crop.
static CGFloat rseShift(CGFloat delta, CGFloat start, CGFloat end, CGFloat low, CGFloat high) {
    CGFloat a = low-start, b = high-end;
    return MAX(MIN(0,MIN(a,b)),MIN(MAX(0,MAX(a,b)),delta));
}

static NSArray<RSEMark *> *rseMoved(NSArray<RSEMark *> *picks, CGRect crop, CGFloat dx, CGFloat dy) {
    if (!picks.count) return nil;
    CGRect box = CGRectNull;
    for (RSEMark *m in picks) box = CGRectUnion(box,rseInkBounds(m));
    dx = rseShift(dx,NSMinX(box),NSMaxX(box),NSMinX(crop),NSMaxX(crop));
    dy = rseShift(dy,NSMinY(box),NSMaxY(box),NSMinY(crop),NSMaxY(crop));
    if (!dx && !dy) return nil;
    NSMutableArray *moved = [NSMutableArray arrayWithCapacity:picks.count];
    for (RSEMark *original in picks) {
        RSEMark *m = [original copy];
        m.offset = CGPointMake(original.offset.x+dx,original.offset.y+dy);
        [moved addObject:m];
    }
    return moved;
}

// Replacement arrays use selection order. Keep the original drawing order.
static NSArray<RSEMark *> *rseReplacing(NSArray<RSEMark *> *marks, NSArray<RSEMark *> *picks,
                                        NSArray<RSEMark *> *replacements) {
    if (!picks.count || (replacements && picks.count != replacements.count)) return nil;
    NSMutableArray *result = [marks mutableCopy];
    for (NSUInteger i=0; i<picks.count; ++i) {
        NSUInteger index = [result indexOfObjectIdenticalTo:picks[i]];
        if (index == NSNotFound || rseProtected(picks[i])) return nil;
        if (replacements) result[index] = replacements[i];
        else [result removeObjectAtIndex:index];
    }
    return result;
}

// A protected layer partitions the stack. Move each selected run one step,
// or as far as it can go, without crossing a mask or reversing the run.
static NSArray<RSEMark *> *rseOrdered(NSArray<RSEMark *> *marks, NSArray<RSEMark *> *picks,
                                      RSEObjectAction action) {
    if (!picks.count || marks.count < 2) return nil;
    NSSet *selected = [NSSet setWithArray:picks];
    BOOL up = action == RSEObjectRaise || action == RSEObjectFront;
    BOOL extreme = action == RSEObjectFront || action == RSEObjectBack;
    NSMutableArray *result = [marks mutableCopy];
    BOOL changed;
    do {
        changed = NO;
        for (NSUInteger step=1; step<result.count; ++step) {
            NSUInteger i = up ? result.count-step-1 : step;
            NSUInteger j = up ? i+1 : i-1;
            if (![selected containsObject:result[i]] || [selected containsObject:result[j]] ||
                rseProtected(result[i]) || rseProtected(result[j]) ||
                rseLayer(result[i]) != rseLayer(result[j])) continue;
            [result exchangeObjectAtIndex:i withObjectAtIndex:j];
            changed = YES;
        }
    } while (extreme && changed);
    return [result isEqualToArray:marks] ? nil : result;
}

// A partly covered text label can be picked at its visible edge. Do not let
// copying that label bring its hidden characters back out above a mask.
static BOOL rseCanTransfer(NSArray<RSEMark *> *picks, NSArray<RSEMark *> *marks) {
    if (!picks.count) return NO;
    NSMutableArray *masks = [NSMutableArray array];
    for (RSEMark *mask in marks) if (rseProtected(mask)) [masks addObject:mask];
    for (RSEMark *m in picks) {
        if (rseProtected(m)) return NO;
        if (!masks.count) continue;
        CGRect box = CGRectIntegral(rseInkBounds(m));
        for (RSEMark *mask in masks) if (rseMaskTouches(mask,box)) return NO;
    }
    return YES;
}

#import "macos_editor_resize.h"

// Compact, premultiplied RGBA. Two separable binomial passes approximate a
// Gaussian. Replicate the edge pixels; no halo may sample outside the crop.
static BOOL rseSoften(CGContextRef ctx, size_t w, size_t h) {
    if (CGBitmapContextGetBytesPerRow(ctx) != w*4 || w*h > 524288) return NO;
    CGContextFlush(ctx);
    uint8_t *pixels = CGBitmapContextGetData(ctx);
    if (!pixels) return NO;
    uint8_t *tmp = malloc(w*h*4);
    if (!tmp) return NO;
    for (int pass=0; pass<4; pass++) {
        BOOL vertical = (pass & 1) != 0;
        const uint8_t *in = vertical ? tmp : pixels;
        uint8_t *out = vertical ? pixels : tmp;
        size_t stride = vertical ? w*4 : 4, last = vertical ? h-1 : w-1;
        for (size_t y=0; y<h; y++) for (size_t x=0; x<w; x++) {
            size_t i = vertical ? y : x, at = 4*(y*w+x);
            size_t a = at-MIN(i,2)*stride, b = at-MIN(i,1)*stride;
            size_t d = at+MIN(last-i,1)*stride, e = at+MIN(last-i,2)*stride;
            for (int k=0; k<4; k++)
                out[at+k] = (in[a+k]+4*in[b+k]+6*in[at+k]+4*in[d+k]+in[e+k]+8)/16;
        }
    }
    free(tmp);
    return YES;
}

static id rseResample(CGImageRef source, CGRect rect, CGFloat block, BOOL blur) {
    CGImageRef part = CGImageCreateWithImageInRect(source, rect);
    if (!part) return nil;
    size_t w = MAX(1, ceil(rect.size.width / block));
    size_t h = MAX(1, ceil(rect.size.height / block));
    CGContextRef small = rseBitmap(w, h);
    if (small) {
        CGContextSetBlendMode(small,kCGBlendModeCopy);
        CGContextSetInterpolationQuality(small, kCGInterpolationHigh);
        CGContextDrawImage(small, CGRectMake(0, 0, w, h), part);
    }
    CGImageRelease(part);
    if (!small) return nil;
    CGImageRef result = !blur || rseSoften(small,w,h) ? CGBitmapContextCreateImage(small) : NULL;
    CGContextRelease(small);
    return CFBridgingRelease(result);
}

static id rsePixelate(CGImageRef source, CGRect rect, CGFloat block) {
    return rseResample(source,rect,block,NO);
}

// Recheck at draw time too: a later cover or a new polygon hole can invalidate
// the cached sample even if the visible part of a brush misses that hole.
static BOOL rseFilterSafe(RSEMark *m, CGRect crop, RSShape *shape,
                          NSArray<RSEMark *> *marks, RSEMark *draft) {
    CGRect box = CGRectIsEmpty(m.filterFootprint) ? rseFrame(m) : m.filterFootprint;
    if (!rseSampleInside(box,crop,shape)) return NO;
    if ((draft.tool == RSECover || rseFillTool(draft.tool)) && rseMaskTouches(draft,box)) return NO;
    for (RSEMark *other in marks) {
        if ((other.tool == RSECover || rseFillTool(other.tool)) && rseMaskTouches(other,box)) return NO;
    }
    return YES;
}

static void rseClipBrush(CGContextRef c, RSEMark *m) {
    if (m.brushOverflow) return; // Full opaque envelope on path overflow.
    CGContextBeginPath(c);
    if (!m.path.count && CGPointEqualToPoint(m.start,m.end)) {
        CGContextAddEllipseInRect(c,rseDab(m.start,rseInkWidth(m)));
    } else {
        CGContextMoveToPoint(c,m.start.x,m.start.y);
        for (NSValue *p in m.path) CGContextAddLineToPoint(c,p.pointValue.x,p.pointValue.y);
        CGContextAddLineToPoint(c,m.end.x,m.end.y);
        CGContextReplacePathWithStrokedPath(c);
    }
    CGContextClip(c);
}

typedef struct { uint16_t x,y,width; } RSEFillRun;

// A vector clip can blend fractional edges into the output even when the
// Gray8 sampling mask was binary. Replay the worker's exact marked pixels.
static void rsePaintFillStroke(CGContextRef c, RSEMark *m) {
    if (m.brushOverflow || !(m.weight > 0)) return;
    CGContextSetShouldAntialias(c,false);
    if (m.fillRuns) {
        const RSEFillRun *runs = m.fillRuns.bytes;
        NSUInteger count = m.fillRuns.length / sizeof(RSEFillRun);
        CGRect spans[256];
        for (NSUInteger i=0; i<count; ) {
            NSUInteger n = MIN(256,count-i);
            for (NSUInteger j=0; j<n; ++j) {
                RSEFillRun run = runs[i++];
                spans[j] = CGRectMake(run.x,run.y,run.width,1);
            }
            CGContextFillRects(c,spans,n);
        }
        return;
    }
    // Live cursor feedback only. The final mark never needs another vector
    // rasterization, even on a scaled Retina canvas or after undo / redo.
    if (!m.path.count && CGPointEqualToPoint(m.start,m.end)) {
        CGContextFillEllipseInRect(c,rseDab(m.start,m.weight));
        return;
    }
    CGContextSetLineCap(c,kCGLineCapRound);
    CGContextSetLineJoin(c,kCGLineJoinRound);
    CGContextSetLineWidth(c,rseInkWidth(m));
    CGContextBeginPath(c);
    CGContextMoveToPoint(c,m.start.x,m.start.y);
    for (NSValue *p in m.path) CGContextAddLineToPoint(c,p.pointValue.x,p.pointValue.y);
    if (!m.path.count || !CGPointEqualToPoint(m.path.lastObject.pointValue,m.end))
        CGContextAddLineToPoint(c,m.end.x,m.end.y);
    CGContextStrokePath(c);
}

static void rsePaintMark(CGContextRef c, RSEMark *m, BOOL allowSample, CGImageRef alphaSource) {
    NSUInteger opacity = rseMarkOpacity(m);
    if (!opacity) return;
    BOOL multiply = rseHighlighter(m.tool) && m.blend == RSEBlendMultiply;
    CGFloat alpha = opacity/100.;
    if (rseHighlighter(m.tool) && m.blend == RSEBlendAlpha) {
        RSEBlendStyle style = rustshot_highlighter_style(RSEBlendAlpha);
        if (opacity == style.percent) alpha = style.alpha; // 96/255, displayed as 38%
    }
    // Fill + stroke, arrowheads and badges must fade as a single object.
    // Reuse the partial eraser's bounded group instead of stacking layers.
    BOOL compound = m.tool == RSENumber || m.tool == RSEText || m.tool == RSEArrow ||
        (m.tool != RSEHighlightBox && rseFigureFilled(m));
    BOOL isolate = (alphaSource || m.cut || (compound && opacity < 100)) && !rseProtected(m) && rseLayer(m) == 2;
    CGContextSaveGState(c);
    CGContextSetAlpha(c,alpha);
    // Multiply the visible backdrop. Never paint an RGB copy of the desktop
    // over an earlier mask, fill, lens, watermark or other annotation.
    if (multiply) CGContextSetBlendMode(c,kCGBlendModeMultiply);
    if (isolate) {
        CGRect clip = CGRectIntersection(CGContextGetClipBoundingBox(c),CGRectInset(rseInkBounds(m),-4,-4));
        if (CGRectIsEmpty(clip)) { CGContextRestoreGState(c); return; }
        CGContextBeginTransparencyLayerWithRect(c,clip,NULL);
    }
    CGContextSaveGState(c);
    CGContextConcatCTM(c,rsePlacement(m));
    // A mask cannot inherit alpha even from a malformed or old style.
    NSColor *colour = m.colour ?: NSColor.blackColor;
    if (rseProtected(m)) colour = [colour colorWithAlphaComponent:1];
    CGContextSetStrokeColorWithColor(c,colour.CGColor);
    CGContextSetFillColorWithColor(c,colour.CGColor);
    CGContextSetLineCap(c, kCGLineCapRound);
    CGContextSetLineJoin(c, kCGLineJoinRound);
    CGContextSetLineWidth(c, rseInkWidth(m));
    // Stroke the whole path once, including fitted pen curves and closed
    // outlines. Arrowheads stay solid. The mark's saved state owns the dash.
    if (m.dashed && rseDashTool(m.tool) && !rseArrowTool(m.tool)) rseaDash(c,m.weight);
    else CGContextSetLineDash(c,0,NULL,0);
    CGPoint a = m.start, b = m.end;
    CGRect box = rseBounds(m);
    switch (m.tool) {
        case RSEBox: case RSEOval: case RSETriangle: case RSEDiamond: case RSEStar:
        case RSEHighlightBox: case RSEPolyline: {
            CGPathRef path = rseCreateFigure(m);
            CGContextAddPath(c,path);
            CGPathRelease(path);
            if (m.tool == RSEHighlightBox) CGContextFillPath(c);
            else CGContextDrawPath(c,rseFigureFilled(m) ? kCGPathFillStroke : kCGPathStroke);
            break;
        }
        case RSEMosaic: case RSEMosaicBrush: case RSEBlur: case RSEBlurBrush:
            box = CGRectIntegral(box);
            CGContextSetShouldAntialias(c,false);
            CGContextClipToRect(c,box);
            if (rseBrush(m.tool)) rseClipBrush(c,m);
            if (allowSample && m.mosaic && !m.brushOverflow) {
                // Blending a translucent filter over its unmodified source
                // would bring the original details back through the alpha.
                CGContextSetBlendMode(c,kCGBlendModeCopy);
                CGContextSetInterpolationQuality(c,rseBlur(m.tool) ? kCGInterpolationMedium : kCGInterpolationNone);
                rseImage(c,(__bridge CGImageRef)m.mosaic,box);
            } else {
                CGContextSetRGBFillColor(c,0,0,0,1);
                CGContextFillRect(c,box);
            }
            break;
        case RSEFillBrush:
            rsePaintFillStroke(c,m);
            break;
        case RSECover:
        case RSELocalFill:
            CGContextSetShouldAntialias(c, false);
            CGContextFillRect(c, CGRectIntegral(box));
            break;
        case RSEPen:
        case RSEHighlight: {
            CGPathRef curve = rseCreateSmoothPath(m);
            if (curve) {
                CGContextAddPath(c,curve);
                CGContextStrokePath(c);
                CGPathRelease(curve);
                break;
            }
            CGContextMoveToPoint(c, a.x, a.y);
            CGAffineTransform trace = rseTrace(m);
            for (NSValue *p in m.path) {
                CGPoint q = CGPointApplyAffineTransform(p.pointValue,trace);
                CGContextAddLineToPoint(c,q.x,q.y);
            }
            CGContextAddLineToPoint(c, b.x, b.y);
            CGContextStrokePath(c);
            break;
        }
        case RSELine:
        case RSEArrow: {
            RSEArrowPaths paths = rseArrowPaths(m);
            rseaDraw(c,paths,m.weight,m.dashed);
            rseaRelease(paths);
            break;
        }
        case RSENumber:
        case RSEText: {
            NSDictionary *attrs = nil;
            if (m.tool == RSENumber) {
                attrs = rseLabelStyle(m);
                NSSize size = [m.label sizeWithAttributes:attrs];
                CGRect badge = rseBadge(a,size);
                CGContextFillEllipseInRect(c,badge);
                // A decorative font's ink can overhang its advance. Keep
                // custom digits inside the bounds used by hit and mask tests.
                if (m.fontFamily) CGContextClipToRect(c,badge);
                a.x -= size.width / 2;
                a.y -= size.height / 2;
            }
            [NSGraphicsContext saveGraphicsState];
            NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:c flipped:YES];
            if (m.tool == RSEText) rseDrawText(m,a);
            else [m.label drawAtPoint:a withAttributes:attrs];
            [NSGraphicsContext restoreGraphicsState];
            break;
        }
        default: break;
    }
    CGContextRestoreGState(c);
    if (isolate) {
        if (m.cut) rseClearCuts(c,m);
        if (alphaSource) {
            // Use only coverage, never source RGB. Quartz multiply by itself
            // would otherwise turn transparent parts of an image yellow.
            CGContextSaveGState(c);
            CGContextSetBlendMode(c,kCGBlendModeDestinationIn);
            rseImage(c,alphaSource,CGRectMake(0,0,CGImageGetWidth(alphaSource),CGImageGetHeight(alphaSource)));
            CGContextRestoreGState(c);
        }
        CGContextEndTransparencyLayer(c);
    }
    CGContextRestoreGState(c);
}

static void rseMark(CGContextRef c, RSEMark *m, BOOL allowSample) {
    rsePaintMark(c,m,allowSample,NULL);
}

static CGImageRef rseHighlightAlpha(CGImageRef source, RSEMark *m,
                                    NSArray<RSEMark *> *marks, RSEMark *draft) {
    if (!source || !rseHighlighter(m.tool) || m.blend != RSEBlendMultiply) return NULL;
    CGImageAlphaInfo info = CGImageGetAlphaInfo(source);
    if (info == kCGImageAlphaNone || info == kCGImageAlphaNoneSkipFirst || info == kCGImageAlphaNoneSkipLast)
        return NULL;
    // Even alpha may reveal a silhouette. Across a protected region use
    // only the composited backdrop and keep all protected pixels in place.
    CGRect bounds = CGRectIntegral(CGRectInset(rseInkBounds(m),-4,-4));
    return rseTouchesMask(bounds,marks,draft) ? NULL : source;
}

enum { RSELightLimit = 64, RSELensLimit = 16 };

extern bool rustshot_spotlight_contours(const double *,size_t,void *,void (*)(void *,const float *,size_t));

static void rseLightContour(void *context, const float *points, size_t count) {
    CGMutablePathRef path = context;
    if (count < 3) return;
    CGPathMoveToPoint(path,NULL,points[0],points[1]);
    for (size_t i=1;i<count;++i) CGPathAddLineToPoint(path,NULL,points[i*2],points[i*2+1]);
    CGPathCloseSubpath(path);
}

// Windows and Mac use the same nonzero union, including islands. Cut that
// union out once. Clip the final strokes, never invent an edge at the crop.
static void rseLights(CGContextRef ctx, CGRect crop, NSArray<RSEMark *> *layers) {
    double holes[RSELightLimit+1][5];
    NSUInteger count = 0;
    RSEMark *style = nil;
    for (RSEMark *m in layers) {
        if (m.tool != RSESpotlight || count == RSELightLimit+1) continue;
        CGRect box = rseFrame(m);
        if (CGRectIsEmpty(box)) continue;
        double *hole = holes[count++];
        hole[0] = box.origin.x;
        hole[1] = box.origin.y;
        hole[2] = box.size.width;
        hole[3] = box.size.height;
        hole[4] = m.spotRadius;
        style = m;
    }
    if (!count) return;
    CGMutablePathRef path = CGPathCreateMutable();
    BOOL valid = rustshot_spotlight_contours(&holes[0][0],count,path,rseLightContour);
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx,crop);
    CGContextSetBlendMode(ctx,kCGBlendModeSourceAtop);
    if (style.level > 0) {
        CGContextBeginPath(ctx);
        CGContextAddRect(ctx,crop);
        if (valid) CGContextAddPath(ctx,path);
        CGContextSetRGBFillColor(ctx,0,0,0,MIN(100,style.level)/100.);
        CGContextEOFillPath(ctx);
    }
    if (valid && style.weight > 0 && rseMarkOpacity(style)) {
        CGContextSetAlpha(ctx,rseMarkOpacity(style)/100.);
        CGContextSetStrokeColorWithColor(ctx,style.colour.CGColor);
        CGContextSetLineWidth(ctx,style.weight);
        CGContextSetLineJoin(ctx,kCGLineJoinRound);
        CGContextBeginPath(ctx);
        CGContextAddPath(ctx,path);
        CGContextStrokePath(ctx);
    }
    CGContextRestoreGState(ctx);
    CGPathRelease(path);
}

static void rseDrawLens(CGContextRef ctx, CGImageRef source, RSEMark *m, CGRect crop,
                        RSShape *shape, NSArray<RSEMark *> *marks, RSEMark *draft) {
    CGRect frame = rseFrame(m);
    if (CGRectIsEmpty(frame) || !CGRectIntersectsRect(crop,frame)) return;
    BOOL safe = rseLensSafe(m,crop,shape,marks,draft);
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx,crop);
    if (safe) {
        CGFloat power = MAX(2,MIN(6,m.level));
        CGRect sample = CGRectInset(frame,frame.size.width*(1-1/power)/2,frame.size.height*(1-1/power)/2);
        CGRect bounds = CGRectIntegral(sample);
        // Only borrow the source subimage while painting. A moved, duplicated
        // or restored lens must re-check all masks, even those added later.
        CGImageRef part = CGImageCreateWithImageInRect(source,bounds);
        if (part) {
            CGContextSaveGState(ctx);
            CGContextClipToRect(ctx,frame);
            CGContextSetBlendMode(ctx,kCGBlendModeSourceAtop);
            CGContextSetInterpolationQuality(ctx,kCGInterpolationNone);
            rseImage(ctx,part,CGRectMake(frame.origin.x+(bounds.origin.x-sample.origin.x)*power,
                                         frame.origin.y+(bounds.origin.y-sample.origin.y)*power,
                                         bounds.size.width*power,bounds.size.height*power));
            CGContextRestoreGState(ctx);
            CGImageRelease(part);
        } else safe = NO;
    }
    if (!safe) {
        CGFloat dash[] = {5,4};
        CGContextSetLineDash(ctx,0,dash,2);
    }
    CGContextSetAlpha(ctx,rseMarkOpacity(m)/100.);
    CGContextSetLineWidth(ctx,m.weight);
    CGContextSetStrokeColorWithColor(ctx,m.colour.CGColor);
    CGContextStrokeRect(ctx,frame);
    CGContextRestoreGState(ctx);
}

static void rseDraw(CGContextRef c, CGImageRef source, NSArray<RSEMark *> *marks, RSEMark *draft,
                    CGRect crop, RSWatermark *watermark, RSShape *shape, BOOL preview) {
    NSArray *layers = draft && rseLayer(draft) < 2 ? [marks arrayByAddingObject:draft] : marks;
    BOOL lights = NO, lenses = NO;
    for (RSEMark *m in layers) {
        if (m.tool == RSESpotlight) lights = YES;
        if (m.tool == RSELens) lenses = YES;
    }
    BOOL isolate = preview && (lights || lenses || watermark);
    if (isolate) CGContextBeginTransparencyLayer(c,NULL);
    rseImage(c, source, CGRectMake(0, 0, CGImageGetWidth(source), CGImageGetHeight(source)));
    if (isolate && shape) {
        CGContextSaveGState(c);
        CGContextAddPath(c,shape.path);
        CGContextClip(c);
    }
    if (lenses) for (RSEMark *m in layers) if (m.tool == RSELens)
        rseDrawLens(c,source,m,crop,shape,marks,draft);
    if (lights) rseLights(c,crop,layers);
    // As in the Windows editor, the watermark is below all user ink. It is
    // clipped to the same selection during preview and masked once on export.
    if (watermark) rswDraw(c,crop,watermark);
    if (isolate && shape) CGContextRestoreGState(c);
    if (isolate) CGContextEndTransparencyLayer(c);
    for (RSEMark *mark in marks) if (mark.tool != RSECover && rseLayer(mark) == 2)
        rsePaintMark(c,mark,mark.mosaic && rseFilterSafe(mark,crop,shape,marks,draft),
                     rseHighlightAlpha(source,mark,marks,draft));
    if (draft.tool == RSEFillBrush) {
        CGContextSaveGState(c);
        CGContextClipToRect(c,crop);
        CGContextSetRGBFillColor(c,.05,.88,.86,.6);
        CGContextSetRGBStrokeColor(c,.05,.88,.86,.6);
        rsePaintFillStroke(c,draft);
        CGContextRestoreGState(c);
    } else if (draft.tool == RSELocalFill) {
        CGContextSaveGState(c);
        CGContextSetRGBStrokeColor(c,.05,.88,.86,1);
        CGContextSetLineWidth(c,2);
        CGContextStrokeRect(c,rseBounds(draft));
        CGContextRestoreGState(c);
    } else if (draft && rseLayer(draft) == 2) {
        CGContextSaveGState(c);
        if (rseFilter(draft.tool)) CGContextClipToRect(c,crop);
        rsePaintMark(c,draft,NO,rseHighlightAlpha(source,draft,marks,draft));
        CGContextRestoreGState(c);
    }
    // A solid cover stays above all cached effects and in-progress strokes.
    for (RSEMark *mark in marks) if (mark.tool == RSECover) rseMark(c,mark,NO);
}

static id rseComposite(CGImageRef source, CGRect crop, NSArray<RSEMark *> *marks, RSWatermark *watermark) {
    if (CGRectIsEmpty(crop)) return nil;
    CGContextRef ctx = rseBitmap(crop.size.width, crop.size.height);
    if (!ctx) return nil;
    CGContextClearRect(ctx,(CGRect){CGPointZero,crop.size});
    CGContextTranslateCTM(ctx, -crop.origin.x, CGRectGetMaxY(crop));
    CGContextScaleCTM(ctx, 1, -1);
    rseDraw(ctx,source,marks,nil,crop,watermark,nil,NO);
    CGImageRef rendered = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    return CFBridgingRelease(rendered);
}

static id rseRender(CGImageRef source, CGRect crop, NSArray<RSEMark *> *marks) {
    if (CGRectIsEmpty(crop)) return nil;
    if (!marks.count) return CFBridgingRelease(CGImageCreateWithImageInRect(source,crop));
    return rseComposite(source,crop,marks,nil);
}

// Composite all marks once in source coordinates, then mask or rearrange
// those pixels. This includes covers even when there is no visible ink.
static id rseRenderSelection(CGImageRef source, CGRect crop, NSArray<RSEMark *> *marks, RSShape *shape,
                             RSWatermark *watermark) {
    if (!shape) return watermark ? rseComposite(source,crop,marks,watermark) : rseRender(source,crop,marks);
    if (!CGRectEqualToRect(crop,shape.crop) || CGRectIsEmpty(crop)) return nil;
    RSShapeInfo s = shape.info;
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGBitmapInfo format = kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst;
    CGContextRef ctx = CGBitmapContextCreate(NULL,s.width,s.height,8,(size_t)s.width*4,rgb,format);
    @try {
        if (!ctx || CGBitmapContextGetBytesPerRow(ctx) != (size_t)s.width*4) return nil;
        CGContextClearRect(ctx,CGRectMake(0,0,s.width,s.height));
        CGContextTranslateCTM(ctx,-crop.origin.x,CGRectGetMaxY(crop));
        CGContextScaleCTM(ctx,1,-1);
        rseDraw(ctx,source,marks,nil,crop,watermark,shape,NO);
        CGContextFlush(ctx);
        uint8_t *bytes = NULL;
        size_t length = 0;
        int result = rustshot_shape_render(s.state,CGBitmapContextGetData(ctx),
            (size_t)s.width*s.height*4,&bytes,&length);
        if (result == 1) return CFBridgingRelease(CGBitmapContextCreateImage(ctx));
        if (result != 2 || !bytes) return nil;
        CGDataProviderRef data = CGDataProviderCreateWithData(NULL,bytes,length,rustshot_shape_release);
        if (!data) { rustshot_shape_release(NULL,bytes,length); return nil; }
        CGImageRef image = CGImageCreate(s.outputWidth,s.outputHeight,8,32,(size_t)s.outputWidth*4,
            rgb,format,data,NULL,false,kCGRenderingIntentDefault);
        CGDataProviderRelease(data);
        return CFBridgingRelease(image);
    } @finally {
        if (ctx) CGContextRelease(ctx);
        CGColorSpaceRelease(rgb);
    }
}

// Analysis and intermediate stitch canvases see only the protected selection.
// Both pin paths keep the rendered pixels, so a plain crop without marks
// must also get a private buffer, never a subimage retaining the desktop.
static id rseFinalPixels(CGImageRef source, CGRect crop, NSArray<RSEMark *> *marks,
                         RSShape *shape, RSWatermark *watermark, RSFStyle finish, RSETool output) {
    id pixels = (output == RSEApplyPin || output == RSEPin || rsePinPair(output)) && !shape ?
        rseComposite(source,crop,marks,watermark)
        : rseRenderSelection(source,crop,marks,shape,watermark);
    switch (output) {
        case RSESaveAndPin: case RSECopySaveAndPin:
        case RSECopy: case RSESave: case RSEQuickSave: case RSECopyAndSave: case RSECopyAndPin: case RSEPin: case RSEApplyPin:
            return rsfCompose(pixels,finish);
        default: return pixels;
    }
}

static NSData *rseEncode(id image) {
    if (!image) return nil;
    NSMutableData *png = [NSMutableData data];
    CGImageDestinationRef dest = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)png,
        CFSTR("public.png"), 1, NULL);
    if (!dest) return nil;
    CGImageDestinationAddImage(dest, (__bridge CGImageRef)image, NULL);
    bool ok = CGImageDestinationFinalize(dest);
    CFRelease(dest);
    return ok && png.length ? png : nil;
}

static id rseDecode(NSData *bytes) {
    if (!bytes.length || bytes.length > rseLimit) return nil;
    CGImageSourceRef reader = CGImageSourceCreateWithData((__bridge CFDataRef)bytes, NULL);
    if (!reader) return nil;
    CGImageRef image = NULL;
    if (CGImageSourceGetCount(reader) == 1 && CGImageSourceGetStatus(reader) == kCGImageStatusComplete) {
        NSDictionary *info = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(reader, 0, NULL));
        uint64_t w = [info[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedLongLongValue];
        uint64_t h = [info[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedLongLongValue];
        if (w && h && w <= 32768 && h <= 32768 && w * h <= 40000000) {
            NSDictionary *options = @{
                (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
                (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
                (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(MAX(w, h)),
                (__bridge NSString *)kCGImageSourceShouldCacheImmediately: @YES
            };
            image = CGImageSourceCreateThumbnailAtIndex(reader, 0, (__bridge CFDictionaryRef)options);
        }
    }
    CFRelease(reader);
    return CFBridgingRelease(image);
}

// Only a validated uniform color and frozen geometry reach history. No
// scratch bitmap or mask survives the worker call.
@interface RSEFillJob : NSObject
@property(nonatomic,strong) id source;
@property(nonatomic,strong) RSEMark *stroke;
@property(nonatomic) CGRect selection, target, sample;
@property(nonatomic) BOOL knownOpaque;
@property(atomic) BOOL cancelled;
@end
@implementation RSEFillJob
@end

// Values 1–4 are shared with macos_local_fill.rs.
enum { RSEFillOK, RSEFillSize, RSEFillAlpha, RSEFillIncomplete, RSEFillSame,
       RSEFillBorder, RSEFillOverlap, RSEFillShape, RSEFillCancelled, RSEFillLong };

static NSString *rseFillMessage(int code) {
    switch (code) {
        case RSEFillAlpha: return rseBarText(@"未能确认原图完全不透明，已取消局部填充",
            @"Local fill canceled. The image may contain transparent pixels.");
        case RSEFillIncomplete: return rseBarText(@"周围没有足够的背景色，请缩小填充范围",@"Too few background pixels. Try a smaller area.");
        case RSEFillSame: return rseBarText(@"区域已是相同颜色",@"This area already has the same color.");
        case RSEFillBorder: return rseBarText(@"请在矩形选区内拖动，四周各留 2 像素背景",
            @"Drag inside the rectangle. Leave 2 px of background on each side.");
        case RSEFillOverlap: return rseBarText(@"填充区域和周围的采样圈需避开已有标注、遮盖、打码和模糊",
            @"Keep the fill and its sampling border clear of annotations, covers, mosaics and blurs.");
        case RSEFillShape: return rseBarText(@"局部填充仅支持矩形选区",@"Local fill requires a rectangular selection.");
        case RSEFillCancelled: return rseBarText(@"已取消局部填充",@"Local fill canceled.");
        case RSEFillLong: return rseBarText(@"笔迹过长，未填充。请分成较短的笔画。",
            @"Stroke too long. Nothing was filled. Try shorter strokes.");
        default: return rseBarText(@"局部填充失败，请缩小范围（含采样圈最多 3200 万像素）",
            @"Local fill failed. Keep the area and sampling border under 32 megapixels.");
    }
}

static CGContextRef rseFillBitmap(CGImageRef source, CGRect area) {
    CGImageRef part = CGImageCreateWithImageInRect(source,area);
    if (!part) return NULL;
    size_t w = CGImageGetWidth(part), h = CGImageGetHeight(part);
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = (w == area.size.width && h == area.size.height) ?
        CGBitmapContextCreate(NULL,w,h,8,w*4,rgb,kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst) : NULL;
    CGColorSpaceRelease(rgb);
    if (ctx) {
        CGContextClearRect(ctx,CGRectMake(0,0,w,h));
        CGContextSetBlendMode(ctx,kCGBlendModeCopy);
        CGContextSetInterpolationQuality(ctx,kCGInterpolationNone);
        CGContextDrawImage(ctx,CGRectMake(0,0,w,h),part);
        CGContextFlush(ctx);
    }
    CGImageRelease(part);
    return ctx;
}

// Build one compact texture at mouse-up. Locked effects can only be removed
// by undo, and a new commit retires the redo branch. Count shared textures
// once, across all remaining history.
static id rseFilterTexture(RSEMark *m, CGImageRef image, CGRect crop, RSShape *shape,
                           NSArray<RSEMark *> *marks) {
    CGRect rect = m.filterFrame;
    CGFloat area = rect.size.width*rect.size.height;
    if (!image || m.brushOverflow || CGRectIsEmpty(rect) || !isfinite(area) || area < 4 || area > 40000000 ||
        !CGRectContainsRect(CGRectMake(0,0,CGImageGetWidth(image),CGImageGetHeight(image)),rect)) return nil;
    m.filterFootprint = rect;
    NSUInteger budget = rseLimit;
    NSMutableArray<RSEMark *> *under = [NSMutableArray array];
    for (RSEMark *old in marks) {
        if (!rseFilter(old.tool)) continue;
        if (old.mosaic) {
            CGImageRef texture = (__bridge CGImageRef)old.mosaic;
            NSUInteger cost = CGImageGetBytesPerRow(texture)*CGImageGetHeight(texture);
            if (cost >= budget) return nil;
            budget -= cost;
        }
        if (rseMaskTouches(old,rect)) {
            [under addObject:old];
            CGRect footprint = CGRectIsEmpty(old.filterFootprint) ? rseFrame(old) : old.filterFootprint;
            m.filterFootprint = CGRectUnion(m.filterFootprint,footprint);
        }
    }
    if (!rseFilterSafe(m,crop,shape,marks,nil)) return nil;
    BOOL blur = rseBlur(m.tool);
    CGFloat block = blur ? MAX(2,m.weight) : MAX(8,m.weight*4);
    while (ceil(rect.size.width/block)*ceil(rect.size.height/block) > 524288) block++;
    if (ceil(rect.size.width/block)*ceil(rect.size.height/block)*4 > budget) return nil;
    CGImageRef composed = NULL;
    if (under.count) {
        // A weaker brush must not recover raw pixels beneath a previous one.
        // Limit the temporary full-resolution overlap patch to 16 MB.
        if (area > 4000000) return nil;
        CGContextRef ctx = rseFillBitmap(image,rect);
        if (!ctx) return nil;
        CGContextSetBlendMode(ctx,kCGBlendModeNormal);
        CGContextTranslateCTM(ctx,-rect.origin.x,CGRectGetMaxY(rect));
        CGContextScaleCTM(ctx,1,-1);
        for (RSEMark *old in under) rseMark(ctx,old,old.mosaic != nil);
        composed = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (!composed) return nil;
        image = composed;
        rect.origin = CGPointZero;
    }
    id result = blur ? rseResample(image,rect,block,YES) : rsePixelate(image,rect,block);
    if (composed) CGImageRelease(composed);
    return result;
}

// A PNG can have an alpha channel without any transparent pixels. Inspect
// alpha in bounded strips once per immutable source, even outside the crop.
static int rseCheckOpaque(RSEFillJob *job) {
    CGImageRef image = (__bridge CGImageRef)job.source;
    switch (CGImageGetAlphaInfo(image)) {
        case kCGImageAlphaNone: case kCGImageAlphaNoneSkipFirst: case kCGImageAlphaNoneSkipLast:
            return RSEFillOK;
        case kCGImageAlphaOnly: return RSEFillAlpha;
        default: break;
    }
    if (CGImageGetBitsPerComponent(image) > 8) return RSEFillAlpha;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    if (!w || !h) return RSEFillSize;
    size_t rows = MAX(1,262144/w);
    for (size_t y=0; y<h; y+=rows) {
        if (job.cancelled) return RSEFillCancelled;
        size_t n = MIN(rows,h-y);
        CGContextRef ctx = rseFillBitmap(image,CGRectMake(0,y,w,n));
        if (!ctx) return RSEFillSize;
        const uint8_t *p = CGBitmapContextGetData(ctx);
        BOOL opaque = p && CGBitmapContextGetBytesPerRow(ctx) == w*4;
        for (size_t i=3; opaque && i<w*n*4; i+=4) opaque = p[i] == 255;
        CGContextRelease(ctx);
        if (!opaque) return RSEFillAlpha;
    }
    return RSEFillOK;
}

// Decide coverage at each source pixel's center, independently of the
// display scale and Core Graphics' clip rounding. Restrict each row to the
// part of the segment within one radius vertically, including round caps.
static int rseStrokeMask(RSEFillJob *job, uint8_t *mask, size_t w) {
    RSEMark *stroke = job.stroke;
    CGRect sample = job.sample;
    if (CGRectGetMaxX(sample) > UINT16_MAX || CGRectGetMaxY(sample) > UINT16_MAX) return RSEFillSize;
    CGFloat r = stroke.weight/2;
    if (!(r >= 2 && r <= 40) || stroke.brushOverflow) return RSEFillIncomplete;
    NSInteger ox = sample.origin.x, oy = sample.origin.y;
    NSUInteger budget = 128000000; // Bound repeated sweeps over the same area.
    CGPoint a = stroke.start;
    for (NSUInteger i=0; i<=stroke.path.count; ++i) {
        CGPoint b = i<stroke.path.count ? stroke.path[i].pointValue : stroke.end;
        if (!isfinite(a.x) || !isfinite(a.y) || !isfinite(b.x) || !isfinite(b.y)) return RSEFillIncomplete;
        if (i && CGPointEqualToPoint(a,b)) continue;
        CGFloat dx = b.x-a.x, dy = b.y-a.y;
        NSInteger top = floor(MIN(a.y,b.y)-r), bottom = ceil(MAX(a.y,b.y)+r);
        if (top < oy || bottom > CGRectGetMaxY(sample)) return RSEFillBorder;
        for (NSInteger y=top; y<bottom; ++y) {
            if (job.cancelled) return RSEFillCancelled;
            CGFloat cy = y+.5, left = a.x, right = b.x;
            if (dy != 0) {
                left = a.x + dx*MAX(0,MIN(1,(cy-r-a.y)/dy));
                right = a.x + dx*MAX(0,MIN(1,(cy+r-a.y)/dy));
            }
            NSInteger lo = MAX(ox,floor(MIN(left,right)-r));
            NSInteger hi = MIN(CGRectGetMaxX(sample),ceil(MAX(left,right)+r));
            if (hi <= lo || (NSUInteger)(hi-lo) > budget) return RSEFillLong;
            budget -= hi-lo;
            uint8_t *row = mask + (y-oy)*w;
            for (NSInteger x=lo; x<hi; ++x) {
                if (!row[x-ox] && rseNearSegment(CGPointMake(x+.5,cy),a,b,r)) row[x-ox] = 255;
            }
        }
        a = b;
    }
    return RSEFillOK;
}

// At most 256 KiB of flat geometry per stroke. A single path may span
// thousands of rows, but no AppKit objects are allocated per pixel or run.
static int rseStoreFillRuns(RSEFillJob *job, const uint8_t *mask, size_t w, size_t h) {
    NSMutableData *runs = [NSMutableData data];
    size_t ox = job.sample.origin.x, oy = job.sample.origin.y;
    for (size_t y=0; y<h; ++y) {
        if (job.cancelled) return RSEFillCancelled;
        const uint8_t *row = mask+y*w;
        for (size_t x=0; x<w; ) {
            if (!row[x]) { ++x; continue; }
            size_t first = x;
            while (x<w && row[x]) ++x;
            RSEFillRun run = {(uint16_t)(ox+first),(uint16_t)(oy+y),(uint16_t)(x-first)};
            if (runs.length + sizeof(run) > 256*1024) return RSEFillLong;
            [runs appendBytes:&run length:sizeof(run)];
        }
    }
    if (!runs.length) return RSEFillIncomplete;
    job.stroke.fillRuns = runs.copy;
    return RSEFillOK;
}

static int rseFillColor(RSEFillJob *job, uint32_t *rgb) {
    if (job.cancelled) return RSEFillCancelled;
    if (!job.knownOpaque) {
        int code = rseCheckOpaque(job);
        if (code) return code;
    }
    if (job.cancelled) return RSEFillCancelled;
    CGContextRef ctx = rseFillBitmap((__bridge CGImageRef)job.source,job.sample);
    if (!ctx) return RSEFillSize;
    uint8_t *mask = NULL;
    @try {
        if (job.cancelled) return RSEFillCancelled;
        size_t w = CGBitmapContextGetWidth(ctx), h = CGBitmapContextGetHeight(ctx);
        if (CGBitmapContextGetBytesPerRow(ctx) != w*4) return RSEFillSize;
        if (job.stroke) {
            mask = calloc(w*h,1);
            if (!mask) return RSEFillSize;
            int code = rseStrokeMask(job,mask,w);
            if (code) return code;
        }
        if (job.cancelled) return RSEFillCancelled;
        int code = rustshot_local_fill_color(CGBitmapContextGetData(ctx),w*h*4,(uint32_t)w,(uint32_t)h,
                                             mask,mask ? w*h : 0,rgb);
        return code || !mask ? code : rseStoreFillRuns(job,mask,w,h);
    } @finally {
        free(mask);
        CGContextRelease(ctx);
    }
}

#import "macos_editor_smart.h"

// The window owns exactly one active canvas and at most one parked canvas.
// A result remembers only the identities of its immutable inputs. It cannot
// retain discarded source annotations, masks or original pixels on its own.
@interface RSEStitchBase : NSObject
@property(weak) RSECanvas *origin;
@property uintptr_t sourceID;
@property(weak) NSArray *marks;
@property(weak) RSShape *shape;
@property(weak) RSWatermark *watermark;
@property BOOL hadWatermark;
@property RSFStyle finishStyle;
@property uint32_t finishLook;
@property(copy) NSString *title;
@property(atomic) BOOL cancelled;
@end
@implementation RSEStitchBase
@end

// Keep Return and Escape out of the sheet's default-button handling so marked
// text gets the original event. A candidate confirmation must never apply a mark.
typedef NS_ENUM(NSInteger, RSETextKey) {
    RSETextSystemKey, RSETextNewline, RSETextApply, RSETextCancel
};
static RSETextKey rseTextKey(unsigned short code, NSEventModifierFlags flags, BOOL marked) {
    if (marked || (flags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption)))
        return RSETextSystemKey;
    BOOL shift = (flags & NSEventModifierFlagShift) != 0;
    if (code == 36 || code == 76) return shift ? RSETextNewline : RSETextApply;
    return code == 53 && !shift ? RSETextCancel : RSETextSystemKey;
}

@interface RSETextInput : NSTextView
@property(weak) NSButton *applyButton, *cancelButton;
@end
@implementation RSETextInput
- (void)keyDown:(NSEvent *)event {
    RSETextKey key = rseTextKey(event.keyCode,event.modifierFlags,self.hasMarkedText);
    switch (key) {
        case RSETextNewline:
            [self insertText:@"\n" replacementRange:self.selectedRange];
            return;
        case RSETextApply: case RSETextCancel:
            if (!event.isARepeat) [(key == RSETextCancel ? self.cancelButton : self.applyButton) performClick:self];
            return;
        case RSETextSystemKey:
            [super keyDown:event];
            return;
    }
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    NSEventModifierFlags flags = event.modifierFlags & (NSEventModifierFlagCommand |
        NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift);
    if (self.window.firstResponder == self && !self.hasMarkedText &&
        (flags & ~NSEventModifierFlagShift) == NSEventModifierFlagCommand) {
        NSString *key = event.charactersIgnoringModifiers.lowercaseString;
        if ([key isEqual:@"z"]) {
            if (flags & NSEventModifierFlagShift) [self.undoManager redo];
            else [self.undoManager undo];
            return YES;
        }
        if (flags == NSEventModifierFlagCommand) {
            if ([key isEqual:@"a"]) { [self selectAll:self]; return YES; }
            if ([key isEqual:@"c"]) { [self copy:self]; return YES; }
            if ([key isEqual:@"x"]) { [self cut:self]; return YES; }
            if ([key isEqual:@"v"]) { [self pasteAsPlainText:self]; return YES; }
        }
    }
    return [super performKeyEquivalent:event];
}
@end

// A private draft, edited as plain text. The separate preview uses the same
// image-space renderer as the canvas, without restyling the IME's text storage.
@interface RSETextForm : NSView <NSTextViewDelegate>
@property(strong) RSETextInput *input;
@property(strong) RSEMark *draft;
@property(copy) NSString *(^placementError)(RSEMark *draft);
@property(strong) RSETextStyleRow *outline, *background;
@property(strong) NSSlider *radius, *overall;
@property(strong) NSTextField *radiusValue, *overallValue;
@property(strong) NSSlider *sizeSlider;
@property(strong) NSStepper *stepper;
@property(strong) NSButton *bold, *italic, *underline, *strike, *applyButton, *cancelButton;
@property(strong) NSPopUpButton *family;
@property(strong) NSSegmentedControl *alignment;
@property(strong) NSTextField *sizeLabel, *info;
@property CGSize extent;
- (instancetype)initWithMark:(RSEMark *)mark;
- (void)refreshDraft:(id)sender;
- (RSEMark *)result:(NSModalResponse)response;
@end
@implementation RSETextForm
- (BOOL)isFlipped { return YES; }
- (instancetype)initWithMark:(RSEMark *)mark {
    self = [super initWithFrame:NSMakeRect(0,0,480,448)];
    if (!self) return nil;
    _draft = [mark copy];

    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(16,14,448,74)];
    scroll.borderType = NSBezelBorder;
    scroll.hasVerticalScroller = YES;
    NSSize area = scroll.contentSize;
    _input = [[RSETextInput alloc] initWithFrame:(NSRect){NSZeroPoint,area}];
    _input.minSize = NSMakeSize(0,area.height);
    _input.maxSize = NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    _input.verticallyResizable = YES;
    _input.horizontallyResizable = NO;
    _input.autoresizingMask = NSViewWidthSizable;
    _input.textContainer.containerSize = NSMakeSize(area.width,CGFLOAT_MAX);
    _input.textContainer.widthTracksTextView = YES;
    _input.textContainerInset = NSMakeSize(4,6);
    _input.richText = NO;
    _input.importsGraphics = NO;
    _input.usesFontPanel = NO;
    _input.automaticQuoteSubstitutionEnabled = NO;
    _input.automaticDashSubstitutionEnabled = NO;
    _input.automaticTextReplacementEnabled = NO;
    _input.automaticSpellingCorrectionEnabled = NO;
    _input.font = [NSFont systemFontOfSize:15];
    _input.string = mark.label ?: @"";
    _input.allowsUndo = YES;
    _input.delegate = self;
    _input.accessibilityLabel = rseBarText(@"标注文字",@"Annotation text");
    scroll.documentView = _input;
    [self addSubview:scroll];

    NSString *hint = mark.wrapWidth > 0 ?
        [NSString stringWithFormat:rseBarText(@"⇧↩ 换行    ↩ 确认    Esc 取消    ·    成图按 %.0f px 自动换行",
            @"⇧↩ New line    ↩ Apply    Esc Cancel    ·    Wrap at %.0f px"),mark.wrapWidth] :
        rseBarText(@"⇧↩ 插入换行    ↩ 确认    Esc 取消    ·    输入框自动折行不计入成图",
            @"⇧↩ New line    ↩ Apply    Esc Cancel    ·    Only manual line breaks are saved.");
    NSTextField *help = [NSTextField labelWithString:hint];
    help.font = [NSFont systemFontOfSize:12];
    help.textColor = NSColor.secondaryLabelColor;
    help.frame = NSMakeRect(16,93,448,18);
    [self addSubview:help];

    _sizeLabel = [NSTextField labelWithString:@""];
    _sizeLabel.frame = NSMakeRect(16,122,55,20);
    [self addSubview:_sizeLabel];
    SEL update = @selector(refreshDraft:);
    _sizeSlider = [NSSlider sliderWithValue:rseFontSize(mark) minValue:RSEFontMin maxValue:RSEFontMax
                                   target:self action:update];
    _sizeSlider.frame = NSMakeRect(68,118,106,24);
    _sizeSlider.continuous = YES;
    _sizeSlider.accessibilityLabel = rseBarText(@"字号（原图像素）",@"Font size in original pixels");
    [self addSubview:_sizeSlider];
    _stepper = [[NSStepper alloc] initWithFrame:NSMakeRect(177,115,19,28)];
    _stepper.minValue = RSEFontMin;
    _stepper.maxValue = RSEFontMax;
    _stepper.valueWraps = NO;
    _stepper.target = self;
    _stepper.action = update;
    _stepper.accessibilityLabel = rseBarText(@"微调字号",@"Fine-tune font size");
    [self addSubview:_stepper];

    _bold = [NSButton checkboxWithTitle:rseBarText(@"粗体",@"Bold") target:self action:update];
    _bold.frame = NSMakeRect(205,118,56,24);
    _bold.state = mark.regular ? NSControlStateValueOff : NSControlStateValueOn;
    [self addSubview:_bold];
    _italic = [NSButton checkboxWithTitle:rseBarText(@"斜体",@"Italic") target:self action:update];
    _italic.frame = NSMakeRect(264,118,56,24);
    _italic.state = mark.italic ? NSControlStateValueOn : NSControlStateValueOff;
    [self addSubview:_italic];
    _alignment = [NSSegmentedControl segmentedControlWithLabels:@[rseBarText(@"左",
        @"Left"),rseBarText(@"居中",
        @"Center"),rseBarText(@"右",
        @"Right")]
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:update];
    _alignment.frame = NSMakeRect(321,116,145,28);
    _alignment.selectedSegment = mark.alignment == NSTextAlignmentRight ? 2 :
        (mark.alignment == NSTextAlignmentCenter ? 1 : 0);
    _alignment.toolTip = mark.wrapWidth > 0 ? rseBarText(@"按指定宽度对齐",@"Align within the text box") :
        rseBarText(@"按最长一行对齐",@"Align text to the longest line");
    [self addSubview:_alignment];

    _family = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(13,148,222,28) pullsDown:NO];
    _family.autoenablesItems = NO;
    _family.accessibilityLabel = rseBarText(@"字体",@"Font family");
    [_family addItemWithTitle:rseSystemFontTitle()];
    [_family addItemsWithTitles:rseLocalFamilies()];
    [_family selectItemAtIndex:0];
    if (mark.fontFamily) [_family selectItemWithTitle:mark.fontFamily];
    _family.target = self;
    _family.action = update;
    [self addSubview:_family];
    _underline = [NSButton checkboxWithTitle:rseGlyphName(RSEBarUnderline,YES) target:self action:update];
    _underline.frame = NSMakeRect(242,150,96,24);
    _underline.state = mark.underline ? NSControlStateValueOn : NSControlStateValueOff;
    [self addSubview:_underline];
    _strike = [NSButton checkboxWithTitle:rseGlyphName(RSEBarStrike,YES) target:self action:update];
    _strike.frame = NSMakeRect(340,150,126,24);
    _strike.state = mark.strike ? NSControlStateValueOn : NSControlStateValueOff;
    [self addSubview:_strike];

    RSETextDecoration d = rseDecoration(mark);
    _outline = [[RSETextStyleRow alloc] initWithStyle:d outline:YES y:182];
    _background = [[RSETextStyleRow alloc] initWithStyle:d outline:NO y:214];
    __weak RSETextForm *weak = self;
    _outline.changed = _background.changed = ^{ [weak refreshDraft:nil]; };
    [self addSubview:_outline];
    [self addSubview:_background];
    NSTextField *overallTitle = [NSTextField labelWithString:rseBarText(@"整体不透明度",@"Opacity")];
    overallTitle.frame = NSMakeRect(16,251,88,19);
    [self addSubview:overallTitle];
    _overall = [NSSlider sliderWithValue:rseMarkOpacity(mark) minValue:0 maxValue:100 target:self action:update];
    _overall.frame = NSMakeRect(106,248,86,24);
    _overall.continuous = YES;
    _overall.toolTip = _overall.accessibilityLabel = rseBarText(@"文字、描边和底色的整体不透明度",
        @"Overall opacity of the text, outline and background");
    [self addSubview:_overall];
    _overallValue = [NSTextField labelWithString:@""];
    _overallValue.frame = NSMakeRect(194,251,44,19);
    _overallValue.alignment = NSTextAlignmentRight;
    [self addSubview:_overallValue];
    NSTextField *radiusTitle = [NSTextField labelWithString:rseBarText(@"底色圆角",@"Corner radius")];
    radiusTitle.frame = NSMakeRect(252,251,88,19);
    [self addSubview:radiusTitle];
    _radius = [NSSlider sliderWithValue:d.radius minValue:0 maxValue:RSEBackgroundRadiusMax target:self action:update];
    _radius.frame = NSMakeRect(342,248,72,24);
    _radius.continuous = YES;
    _radius.toolTip = _radius.accessibilityLabel = rseBarText(@"底色圆角半径（像素）",@"Background corner radius in pixels");
    [self addSubview:_radius];
    _radiusValue = [NSTextField labelWithString:@""];
    _radiusValue.frame = NSMakeRect(415,251,49,19);
    _radiusValue.alignment = NSTextAlignmentRight;
    [self addSubview:_radiusValue];

    _info = [NSTextField labelWithString:@""];
    _info.font = [NSFont systemFontOfSize:12];
    _info.frame = NSMakeRect(16,386,448,18);
    [self addSubview:_info];
    _cancelButton = [NSButton buttonWithTitle:rseBarText(@"取消",@"Cancel") target:self action:@selector(finish:)];
    _cancelButton.frame = NSMakeRect(289,406,86,32);
    [self addSubview:_cancelButton];
    _applyButton = [NSButton buttonWithTitle:mark.label ?
        rseBarText(@"应用",@"Apply") :
        rseBarText(@"添加",@"Add") target:self action:@selector(finish:)];
    _applyButton.frame = NSMakeRect(380,406,90,32);
    [self addSubview:_applyButton];
    _input.applyButton = _applyButton;
    _input.cancelButton = _cancelButton;
    [self refreshDraft:nil];
    return self;
}
- (void)textDidChange:(NSNotification *)note {
    [self refreshDraft:nil];
}
- (BOOL)textView:(NSTextView *)view shouldChangeTextInRange:(NSRange)range replacementString:(NSString *)replacement {
    // Bound a large paste before TextKit lays it out. Short over-limit drafts
    // remain editable and cannot be committed. Do not trim IME candidates.
    if (replacement.length <= 2*RSETextLimit || view.hasMarkedText) return YES;
    self.info.stringValue = rseBarText(@"粘贴的文字过长，单个标注最多 2048 个字符",
        @"Pasted text is too long. Each annotation can contain up to 2,048 characters.");
    return NO;
}
- (void)refreshDraft:(id)sender {
    if (sender == self.stepper) self.sizeSlider.doubleValue = self.stepper.doubleValue;
    // Changing only the family or a glyph flag must not quantize a size
    // entered in the numeric property panel.
    self.draft.fontSize = sender == self.sizeSlider ? round(self.sizeSlider.doubleValue) : self.sizeSlider.doubleValue;
    self.sizeSlider.doubleValue = self.draft.fontSize;
    self.stepper.doubleValue = self.draft.fontSize;
    self.draft.regular = self.bold.state != NSControlStateValueOn;
    self.draft.italic = self.italic.state == NSControlStateValueOn;
    self.draft.underline = self.underline.state == NSControlStateValueOn;
    self.draft.strike = self.strike.state == NSControlStateValueOn;
    if (!rseSetFamily(self.draft,self.family.indexOfSelectedItem > 0 ? self.family.titleOfSelectedItem : nil)) {
        [self.family selectItemAtIndex:0];
        rseSetFamily(self.draft,nil);
    }
    self.family.toolTip = self.family.titleOfSelectedItem;
    self.draft.alignment = self.alignment.selectedSegment == 2 ? NSTextAlignmentRight :
        (self.alignment.selectedSegment == 1 ? NSTextAlignmentCenter : NSTextAlignmentLeft);
    self.sizeLabel.stringValue = [NSString stringWithFormat:@"%.5g px",self.draft.fontSize];
    if (sender == self.radius) self.background.toggle.state = NSControlStateValueOn;
    RSETextDecoration d = rseDecoration(self.draft);
    BOOL outlineOK = [self.outline readInto:&d];
    BOOL backgroundOK = [self.background readInto:&d];
    d.radius = (NSUInteger)lround(self.radius.doubleValue);
    self.draft.decoration = d;
    self.draft.opacity = @(lround(self.overall.doubleValue));
    self.overallValue.stringValue = [NSString stringWithFormat:@"%@%%",self.draft.opacity];
    self.radiusValue.stringValue = [NSString stringWithFormat:@"%lu px",(unsigned long)d.radius];
    NSString *text = self.input.string;
    // A CRLF pair consumes two code units before normalization.
    text = text.length > RSETextLimit*2 ? nil : rseTextLines(text);
    BOOL tooLong = !text || text.length > RSETextLimit;
    self.draft.label = tooLong ? nil : text;
    self.applyButton.enabled = outlineOK && backgroundOK && rseValidDecoration(d) &&
        [self.draft.label stringByTrimmingCharactersInSet:
            NSCharacterSet.whitespaceAndNewlineCharacterSet].length > 0;
    self.extent = self.applyButton.enabled ? rseInkBounds(self.draft).size : CGSizeZero;
    self.info.stringValue = !outlineOK || !backgroundOK ?
        rseBarText(@"请输入 #RGB 或 #RRGGBB 颜色，或选择常用色。",@"Enter #RGB or #RRGGBB, or choose a preset.") : tooLong ?
        rseBarText(@"单个标注最多 2048 个字符，请缩短后再确认",@"Shorten this annotation to 2,048 characters or fewer.") :
        !self.applyButton.enabled ? rseBarText(@"输入文字后可在此预览",@"Type to preview your text.") :
        !rseMarkOpacity(self.draft) ? rseBarText(@"整体不透明度为 0%，文字将不可见。",@"At 0% opacity the annotation is invisible.") :
        d.background ? [NSString stringWithFormat:rseBarText(@"%.0f × %.0f px    ·    带底色的文字贴出后将合成图片，隐私内容请用实心遮盖。",
            @"%.0f × %.0f px · Pins will be flat. Use Solid cover for privacy."),
            ceil(self.extent.width),ceil(self.extent.height)] :
        [NSString stringWithFormat:rseBarText(@"原图文字区域 %.0f × %.0f px    ·    超出选区的部分会裁掉",
            @"Text size %.0f × %.0f px    ·    Text outside the selection will be cropped."),
            ceil(self.extent.width),ceil(self.extent.height)];
    // Keep the input, the chosen colours and the preview intact while the
    // user fixes an overhanging stroke or a background touching a cover.
    if (self.applyButton.enabled && self.placementError) {
        NSString *error = self.placementError(self.draft);
        if (error) {
            self.applyButton.enabled = NO;
            self.info.stringValue = error;
        }
    }
    self.info.toolTip = self.info.stringValue;
    self.needsDisplay = YES;
    if (sender && !self.input.hasMarkedText) [self.window makeFirstResponder:self.input];
}
- (void)drawRect:(NSRect)dirty {
    NSRect box = NSMakeRect(16,282,448,98);
    [[NSColor colorWithWhite:.5 alpha:1] setFill];
    NSRectFill(box);
    if (self.extent.width <= 0 || self.extent.height <= 0) return;
    CGFloat scale = MIN(1,MIN((box.size.width-12)/self.extent.width,(box.size.height-10)/self.extent.height));
    [NSGraphicsContext saveGraphicsState];
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    CGContextClipToRect(ctx,box);
    CGContextTranslateCTM(ctx,NSMidX(box)-self.extent.width*scale/2,NSMidY(box)-self.extent.height*scale/2);
    CGContextScaleCTM(ctx,scale,scale);
    CGRect ink = rseInkBounds(self.draft);
    CGContextTranslateCTM(ctx,-ink.origin.x,-ink.origin.y);
    rseMark(ctx,self.draft,NO);
    [NSGraphicsContext restoreGraphicsState];
}
- (void)finish:(NSButton *)sender {
    BOOL apply = sender == self.applyButton;
    if (apply) {
        if (self.input.hasMarkedText) { [self.window makeFirstResponder:self.input]; return; }
        if ([(NSTextView *)self.outline.hex.currentEditor hasMarkedText] ||
            [(NSTextView *)self.background.hex.currentEditor hasMarkedText]) return;
        [self refreshDraft:nil];
        if (!self.applyButton.enabled) return;
    }
    [self.window.sheetParent endSheet:self.window returnCode:apply ? NSModalResponseOK : NSModalResponseCancel];
}
- (RSEMark *)result:(NSModalResponse)response {
    return response == NSModalResponseOK && self.applyButton.enabled ? self.draft : nil;
}
@end

#import "macos_editor_presets.h"
#import "macos_editor_parameter.h"

@interface RSEWindow : NSPanel
@property(strong) RSECanvas *parked;
@end

// AppKit counts a second down even when the first gesture was a drag.
// Only an unmodified click completed on this exact selection can finish it.
typedef struct {
    BOOL down, ready;
    RSETool tool;
    NSRect crop;
    NSUInteger revision;
    NSPoint point;
    NSTimeInterval time;
} RSEFinishClick;

@class RSEMarquee, RSETextPress, RSEVertexChoice;
#import "macos_editor_loupe.h"
#import "macos_editor_help.h"

@class RSETurnDrag, RSEWatermarkRow;
@interface RSECanvas : NSView <NSWindowDelegate>
@property(strong) id source;
@property(strong) id opaqueSource;
@property(strong) RSEFillJob *fillJob;
@property(strong) RSESmartPass *smartPass;
@property(strong) RSEStitchBase *stitchJob, *stitchBase;
@property BOOL rendering, renderCancelled;
@property(strong) NSButton *stitchButton;
@property(copy) NSArray<RSEMark *> *marks, *picks, *preview, *copiedMarks;
@property(copy) NSArray<NSNumber *> *groupScope, *copiedScope;
@property NSUInteger groupSerial;
@property(strong) RSWatermark *watermark;
@property(strong) RSEWatermarkRow *watermarkRow;
- (void)recordChange:(RSEChange *)change;
- (void)editWatermark;
@property RSFStyle finishStyle;
@property uint32_t finishLook;
@property RSFBarLayout finishPlacement;
@property float finishRemainder;
@property NSTimeInterval finishWheelTime;
@property(copy) NSArray *finishWheelContext;
@property(strong) RSFEdgeCache *finishEdges;
- (RSFStyle)shownFinishStyle;
- (void)stripHover:(uint32_t)event key:(uint32_t)key timer:(uint64_t)token;
@property(strong) NSMutableArray<RSEChange *> *history, *undone;
@property(readonly) RSEMark *picked;
@property BOOL editingDrag;
@property(strong) RSETurnDrag *turnDrag;
@property(readonly) BOOL rotating;
- (void)applyRotationDelta:(NSInteger)delta reset:(BOOL)reset;
@property(strong) RSEMarquee *marquee;
@property(strong) RSETextPress *textPress;
@property BOOL bending, dashed;
@property RSEGrip resizeGrip;
@property NSUInteger cornerGrab; // Local corner index + 1, independent of resize handles.
@property NSPoint resizePointer;
@property BOOL toggleAfterGrip;
@property RSEArrowKind arrowKind;
@property BOOL figureFilled;
@property RSEBoxCorners boxCorners;
@property NSUInteger movingVertex; // selected polyline vertex index + 1
@property(strong) RSEVertexChoice *chosenVertex;
@property(strong) NSMutableArray<NSValue *> *vertexRedo;
@property(strong) NSTrackingArea *vertexTracking;
@property(strong) NSTrackingArea *eraseTracking;
@property(strong) NSTrackingArea *loupeTracking;
@property(strong) RSEKeyCard *keyCard;
@property(strong) RSEHelpOverlay *shortcutHelp;
@property(strong) NSTrackingArea *guideTracking;
@property(strong) RSEGuideLine *guideX, *guideY;
@property RSEGuideGesture optionGesture;
@property BOOL guides, temporaryGuides;
- (void)cancelGuideGesture;
- (void)moveGuides:(NSPoint)point;
- (void)syncGuides;
- (void)layoutKeyCard;
- (void)appendViewCommands:(NSMenu *)menu;
- (NSAttributedString *)shortcutText;
- (void)guideFlags:(NSEvent *)event;
- (BOOL)routeHelp:(NSEvent *)event;
@property(strong) RSELoupe *loupe;
@property BOOL loupeDisabled, loupeHex, loupeDesktop, loupeShift;
@property NSRect loupeScreen;
@property(strong) RSEEraseJob *eraseJob;
@property CGFloat objectSize, pixelSize, fillSize;
@property CGPoint erasePointer;
@property BOOL erasePointerVisible;
@property(strong) RSEMark *draft;
@property NSPoint draftPointer;
@property uint32_t highlighterGesture;
@property(strong) NSView *bar;
@property(strong) RSEStrip *captureBar;
@property BOOL imageControls;
@property NSRect imageViewport;
- (BOOL)layoutImageStrips:(NSArray<NSButton *> *)ordered;
- (NSMenu *)captureMoreMenu;
@property(strong) NSValue *stripOrigin;
@property(copy) NSString *stripHint;
- (void)layoutCaptureStrips:(NSArray<NSButton *> *)ordered;
- (BOOL)overCaptureUI:(NSPoint)point;
@property(strong) RSEToolLayout *toolLayout;
@property(strong) NSTextField *hint;
@property(strong) NSArray<NSColor *> *palette;
@property(strong) NSColor *sample;
@property(strong) RSEToolPresets *toolPresets;
@property(strong) NSMutableDictionary *pendingParameters;
@property(strong) NSColor *pickedInk, *canvasInk;
@property NSUInteger inkOpacity, highlighterOpacity, editRevision;
@property NSUInteger colourIndex, weightIndex, lensFactor;
@property NSRect selection, rectanglePreview;
@property uint32_t cropEdges;
@property NSPoint cropPointer;
- (void)dragRectangleTo:(NSPoint)point shift:(BOOL)shift;
@property NSRect wheelCrop;
@property(nonatomic,strong) RSEWheelBurst *parameterWheel;
@property BOOL parameterMomentum;
- (BOOL)wheelParameterAt:(NSPoint)point delta:(CGFloat)delta precise:(BOOL)precise
                   flags:(NSEventModifierFlags)flags time:(NSTimeInterval)time;
@property CGFloat wheelRemainder;
@property NSTimeInterval wheelTime;
- (void)wheelSelectionAt:(NSPoint)point delta:(CGFloat)delta precise:(BOOL)precise
                    time:(NSTimeInterval)time momentum:(BOOL)momentum;
@property(strong) RSShape *shape, *shapeDraft;
@property(strong) RSELassoTrace *lasso;
@property(strong) NSMutableArray<RSShape *> *shapeRedo;
@property BOOL regionDragging, subtract;
@property NSRect regionPreview;
@property NSPoint anchor;
@property(nonatomic) RSETool tool;
@property uint32_t displayID;
@property CGFloat zoom;
@property NSPoint focusFraction;
@property BOOL moving, selecting, working, overlay, saving, scrolling;
@property BOOL toolbarHiddenBeforeDrag;
@property BOOL captureDocument;
@property RSQFinish onFinish;
@property RSEFinishClick finishClick;
// Non-nil only until the first valid drag in the dedicated region action.
@property(strong) RSERegionAction *regionAction;
@property(strong) RSERegionAction *automatic;
@property RSETool flowOutput;
@property BOOL privateFlow;
// Stitched/scrolling pixels have no reversible desktop coordinates. Keep
// their screen identity separate from displayID, which enables live capture.
@property uint32_t derivedDisplay;
@property uint64_t screenGeneration;
- (uint64_t)currentScreenGeneration;
- (uint64_t)outputScreenGeneration;
- (BOOL)matchesScreenGeneration:(uint64_t)generation;
@property(strong) RSECopiedOutput *copiedOutput;
- (BOOL)acceptRender;
- (NSPasteboard *)pairedPasteboard;
- (NSInteger)expectedChangeCount:(NSPasteboard *)board;
- (void)closeAfterOutput;
- (void)showText:(NSString *)text paragraphPlan:(NSData *)plan notice:(NSString *)notice;
- (void)runRegion:(RSERegionAction *)request;
- (void)renderTool:(RSETool)tool quickOptions:(RSQOptions *)options directText:(BOOL)directText;
@property(copy) RSEDocumentApply applyToPin;
@property(strong) RSEPinAccess *pinAccess;
@property(copy) NSArray<RSEMark *> *openingPinMarks;
- (void)invoke:(RSETool)tool;
- (void)completeCapture;
- (void)invoke:(RSETool)tool confirmed:(BOOL)confirmed;
- (BOOL)matchesStitch:(RSEStitchBase *)base;
- (BOOL)hasResultEdits;
- (void)configure;
- (NSRect)full;
- (NSRect)frameForImage;
- (NSRect)viewport;
- (NSRect)screenSelection;
- (BOOL)canUseViewCommands;
- (NSArray *)annotationContext;
- (BOOL)canArrangeTools;
- (CGFloat)scale;
- (void)refresh;
- (void)refreshControlsResuming:(BOOL)resume;
- (void)updateMarks:(NSArray<RSEMark *> *)marks picks:(NSArray<RSEMark *> *)picks;
- (void)updateMarks:(NSArray<RSEMark *> *)marks picks:(NSArray<RSEMark *> *)picks wheel:(RSEWheelBurst *)wheel;
- (RSEMark *)spotLayer;
- (NSColor *)activeInk;
- (RSETool)effectTool;
- (int)checkFill:(CGRect)target sample:(CGRect *)sample;
- (BOOL)finishShape;
- (BOOL)canStyleArrows;
- (BOOL)canStyleLines;
- (void)editColour;
- (RSEParameterForm *)parameterForm;
- (BOOL (^)(RSEParameterForm *))parameterCommit;
- (BOOL)presentParameter:(RSEParameterForm *)form kind:(uint32_t)kind;
- (BOOL)currentPropertyPopup:(RSEStrip *)popup;
- (BOOL)presentSizeInput:(RSEBarButton *)anchor trigger:(NSPoint)point;
- (NSButton *)visibleCommand:(NSInteger)tag;
- (BOOL)fillColourPopup:(RSEStrip *)popup;
- (BOOL)configureInkOpacity:(RSEBarButton *)item;
- (void)editParameter;
- (void)editParameterFor:(uint32_t)kind;
- (void)editCorners;
- (BOOL)hasCornerTarget;
- (BOOL)canEditCorners;
- (BOOL)hasHighlightRadius;
- (NSUInteger)currentOpacity;
- (BOOL)containsSelectedPoint:(NSPoint)point;
- (void)finishPolyline:(BOOL)commit;
- (void)editVertices:(RSETool)action;
- (BOOL)canEditObjects;
- (BOOL)showVertex:(CGPoint)p radius:(CGFloat)radius;
- (void)replacePicks:(NSArray<RSEMark *> *)next;
- (void)dragPickTo:(NSPoint)p shift:(BOOL)shift;
- (void)finishDrag:(BOOL)commit;
- (void)cancelSmart;
- (BOOL)smartCurrent:(RSESmartPass *)pass;
- (void)finishErase:(BOOL)commit;
- (CGFloat)eraseSize;
- (void)adjustEraser:(NSInteger)step;
- (void)drawEraserCursor:(CGContextRef)c;
- (void)trackEraser:(NSEvent *)event;
@end

// Only one editor can be active, including during save sheets.
static RSEWindow *rseWindow;
static BOOL rseOpening;
static NSData *rseReadFile(NSURL *url);

// Main-thread, process-local geometry only. A display ID alone can be
// reassigned on reconnect. Compare every desktop frame and physical output.
static uint32_t rseID(NSScreen *screen);
static NSDictionary *rseScreenLayout(void) {
    NSMutableDictionary *layout = [NSMutableDictionary dictionary];
    CGDirectDisplayID online[33];
    uint32_t count = 0;
    if (CGGetOnlineDisplayList(33,online,&count) != kCGErrorSuccess || !count || count > 32) return nil;
    NSMutableDictionary *mirrors = [NSMutableDictionary dictionary];
    for (uint32_t i=0; i<count; ++i) mirrors[@(online[i])] = @(CGDisplayMirrorsDisplay(online[i]));
    layout[@"mirrors"] = mirrors.copy;
    for (NSScreen *screen in NSScreen.screens) {
        uint32_t display = rseID(screen);
        if (!display || !CGDisplayIsActive(display) || !mirrors[@(display)]) return nil;
        CFUUIDRef idRef = CGDisplayCreateUUIDFromDisplayID(display);
        if (!idRef) return nil;
        NSString *uuid = CFBridgingRelease(CFUUIDCreateString(NULL,idRef));
        CFRelease(idRef);
        CGDisplayModeRef mode = CGDisplayCopyDisplayMode(display);
        if (!mode) return nil;
        size_t w = CGDisplayModeGetPixelWidth(mode), h = CGDisplayModeGetPixelHeight(mode);
        CGDisplayModeRelease(mode);
        double rotation = CGDisplayRotation(display);
        if (!uuid.length || !w || !h || !isfinite(rotation) || NSIsEmptyRect(screen.frame)) return nil;
        layout[@(display)] = @[uuid,[NSValue valueWithRect:screen.frame],@(screen.backingScaleFactor),
            [NSValue valueWithRect:CGDisplayBounds(display)],@(rotation),@(w),@(h)];
    }
    return layout.copy;
}

@interface RSERegionMemory : NSObject
@property(copy) NSDictionary *layout;
@property uint64_t generation;
@property uint32_t display;
@property NSSize size;
@property NSRect crop;
- (void)forget;
- (uint64_t)observe:(NSDictionary *)layout display:(uint32_t)display;
- (void)remember:(NSRect)crop size:(NSSize)size display:(uint32_t)display;
- (NSRect)recover:(uint32_t)display size:(NSSize)size;
@end
@implementation RSERegionMemory
- (void)forget {
    self.display = 0;
    self.crop = NSZeroRect;
    self.size = NSZeroSize;
    if (!++_generation) ++_generation;
}
- (uint64_t)observe:(NSDictionary *)layout display:(uint32_t)display {
    if (![self.layout isEqual:layout]) { [self forget]; self.layout = layout; }
    return layout[@(display)] ? self.generation : 0;
}
- (void)remember:(NSRect)crop size:(NSSize)size display:(uint32_t)display {
    [self forget];
    NSRect full = {NSZeroPoint,size};
    if (!self.layout[@(display)] || NSIsEmptyRect(crop) || !NSContainsRect(full,crop) ||
        !NSEqualRects(NSIntegralRect(crop),crop) || NSEqualRects(full,crop)) return;
    self.display = display;
    self.crop = crop;
    self.size = size;
}
- (NSRect)recover:(uint32_t)display size:(NSSize)size {
    return display && self.display == display && NSEqualSizes(size,self.size) ? self.crop : NSZeroRect;
}
@end

static RSERegionMemory *rseSession;
static uint64_t rseScreenGeneration(uint32_t display) {
    if (!display || !NSThread.isMainThread) return 0;
    if (!rseSession) {
        rseSession = [RSERegionMemory new];
        [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationDidChangeScreenParametersNotification
            object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) { [rseSession forget]; }];
    }
    return [rseSession observe:rseScreenLayout() display:display];
}
void rustshot_macos_forget_last_region(void) {
    if (NSThread.isMainThread) [rseSession forget];
}
uint64_t rustshot_macos_region_screen(uint32_t display, uint32_t source) {
    if (!NSThread.isMainThread || !display || source > RSELastRegion) return 0;
    @autoreleasepool {
        @try {
            uint64_t generation = rseScreenGeneration(display);
            if (source == RSELastRegion && rseSession.display != display) return 0;
            return generation;
        } @catch (NSException *error) { [rseSession forget]; return 0; }
    }
}

bool rustshot_macos_editor_active(void) {
    if (!NSThread.isMainThread) return false;
    return rseOpening || rseWindow != nil || rsqBusy();
}

@implementation RSEWindow
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return YES; }
- (void)sendEvent:(NSEvent *)event {
    // A toolbar click may never reach the canvas. Only its own window's
    // event type is needed to disarm a pending Option tap.
    switch (event.type) {
        case NSEventTypeLeftMouseDown: case NSEventTypeRightMouseDown:
        case NSEventTypeOtherMouseDown: case NSEventTypeKeyDown:
        case NSEventTypeScrollWheel: case NSEventTypeMagnify:
            if ([self.contentView isKindOfClass:RSECanvas.class])
                [(RSECanvas *)self.contentView cancelGuideGesture];
            break;
        default: break;
    }
    [super sendEvent:event];
}
@end

#import "macos_pin_ocr.h"

// The ordinary copy button always uses the editable field. A layout is
// tied to the exact original text and must never restore a user's edits.
@interface RSERecognitionField : NSTextView
@property(copy) NSString *recognized;
@property(copy) NSData *plan;
@property(weak) NSButton *joinButton;
- (NSString *)paragraphs;
@end
@implementation RSERecognitionField
- (BOOL)matchesRecognition {
    return self.plan && self.string.length == self.recognized.length &&
        [self.string compare:self.recognized options:NSLiteralSearch] == NSOrderedSame;
}
- (void)didChangeText {
    [super didChangeText];
    self.joinButton.enabled = self.matchesRecognition;
}
- (NSString *)paragraphs {
    if (!self.matchesRecognition || self.hasMarkedText || self.selectedRanges.count > 1) return nil;
    NSRange range = self.selectedRange;
    if (!range.length) range = NSMakeRange(0,self.string.length);
    return rsParagraphCopy(self.string,self.plan,range);
}
@end

static NSString *rseRecognize(id pixels, BOOL codes, NSData **plan, RSPinReading **reading) {
    CGImageRef image = (__bridge CGImageRef)pixels;
    VNImageRequestHandler *handler = reading ? nil :
        [[VNImageRequestHandler alloc] initWithCGImage:image options:@{}];
    NSMutableArray<NSString *> *lines = [NSMutableArray array];
    if (codes) {
        VNDetectBarcodesRequest *request = [VNDetectBarcodesRequest new];
        if (![handler performRequests:@[request] error:nil]) return nil;
        for (VNBarcodeObservation *item in request.results) {
            if (item.payloadStringValue.length) [lines addObject:item.payloadStringValue];
        }
    } else {
        VNRecognizeTextRequest *request = [VNRecognizeTextRequest new];
        request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
        request.recognitionLanguages = @[@"zh-Hans", @"en-US"];
        request.usesLanguageCorrection = YES;
        if (reading) {
            // The pin reader performs this request exactly once. Keep plain
            // text available even if bounds are missing or exceed its limits.
            *reading = rsEditorRead(image,request);
            if (!request.results) return nil;
        } else if (![handler performRequests:@[request] error:nil]) return nil;
        for (VNRecognizedTextObservation *item in request.results) {
            NSString *line = [item topCandidates:1].firstObject.string;
            if (line.length) [lines addObject:line];
        }
        if (plan) {
            NSString *text = [lines componentsJoinedByString:@"\n"];
            if (reading && text.length && ((*reading).editorText.length != text.length ||
                [text compare:(*reading).editorText options:NSLiteralSearch] != NSOrderedSame))
                *reading = rsEditorTextOnly(text);
            *plan = rsParagraphPlan(request,text,CGSizeMake(CGImageGetWidth(image),CGImageGetHeight(image)));
            return text;
        }
    }
    return [lines componentsJoinedByString:@"\n"];
}

// The history worker passes a bounded, already authorized image. No paths,
// network access, window creation, or pasteboard staging are needed.
typedef void (*RSEByteSink)(void *, const uint8_t *, size_t);
#import "macos_table.h"

int rustshot_macos_recognize_text(const uint8_t *bytes, size_t length, void *context, RSEByteSink sink) {
    if (NSThread.isMainThread || !sink || !context) return 4;
    if (!bytes || !length || length > rseLimit) return 1;
    @autoreleasepool {
        @try {
            id image = rseDecode([NSData dataWithBytes:bytes length:length]);
            if (!image) return 1;
            NSString *text = rseRecognize(image,NO,NULL,NULL);
            if (!text) return 4;
            if (![text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length)
                return 2;
            if (text.length > 100 * 1024) return 3;
            NSData *data = [text dataUsingEncoding:NSUTF8StringEncoding];
            if (!data.length) return 4;
            sink(context,data.bytes,data.length);
            return 0;
        } @catch (NSException *exception) { return 4; }
    }
}

typedef NS_ENUM(NSInteger, RSEPublish) {
    RSEPublished, RSEPublishEmpty, RSEPublishChanged, RSEPublishFailed
};

static RSEPublish rsePublishString(NSPasteboard *board, NSInteger expected, NSString *text, BOOL recognized) {
    @try {
        if (!text.length || (recognized &&
            ![text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length))
            return RSEPublishEmpty;
        if (!board || expected < 0) return RSEPublishFailed;
        NSPasteboardItem *item = [NSPasteboardItem new];
        if (![item setString:text forType:NSPasteboardTypeString]) return RSEPublishFailed;
        NSArray *items = @[item];
        // Like the PNG path, prepare everything before the final check, then
        // verify ownership a second time. AppKit does not offer an atomic CAS.
        if (board.changeCount != expected) return RSEPublishChanged;
        NSInteger owner = [board clearContents];
        if (owner < 0 || owner == expected) return RSEPublishFailed;
        if (owner != board.changeCount) return RSEPublishChanged;
        return [board writeObjects:items] ? RSEPublished : RSEPublishFailed;
    } @catch (NSException *e) { return RSEPublishFailed; }
}

static BOOL rseCopyString(NSString *text) {
    @try {
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        return rsePublishString(board,board.changeCount,text,NO) == RSEPublished;
    } @catch (NSException *e) { return NO; }
}

#import "macos_editor_find.h"
#import "macos_editor_groups.h"
#import "macos_editor_text_selection.h"
#import "macos_editor_document.h"
#import "macos_editor_vertices.h"
#import "macos_editor_recognition_actions.h"

#import "macos_editor_rotation.h"

// Draw the diagonal arrows once at the current backing scale, with a
// white outline so a light or dark screen doesn't swallow the cursor.
static NSCursor *rseCropCornerCursor(BOOL reverse) {
    static NSCursor *diagonal[2];
    NSUInteger index = reverse ? 1 : 0;
    if (!diagonal[index]) {
        NSImage *image = [NSImage imageWithSize:NSMakeSize(18,18) flipped:YES drawingHandler:^BOOL(NSRect rect) {
            NSBezierPath *line = [NSBezierPath bezierPath];
            [line moveToPoint:NSMakePoint(8,3)];
            [line lineToPoint:NSMakePoint(3,3)];
            [line lineToPoint:NSMakePoint(3,8)];
            [line moveToPoint:NSMakePoint(3,3)];
            [line lineToPoint:NSMakePoint(15,15)];
            [line lineToPoint:NSMakePoint(15,10)];
            [line moveToPoint:NSMakePoint(15,15)];
            [line lineToPoint:NSMakePoint(10,15)];
            if (reverse) {
                NSAffineTransform *flip = [NSAffineTransform transform];
                [flip translateXBy:18 yBy:0];
                [flip scaleXBy:-1 yBy:1];
                [line transformUsingAffineTransform:flip];
            }
            [NSColor.whiteColor setStroke];
            line.lineWidth = 3.5;
            [line stroke];
            [NSColor.blackColor setStroke];
            line.lineWidth = 1.5;
            [line stroke];
            return YES;
        }];
        diagonal[index] = [[NSCursor alloc] initWithImage:image hotSpot:NSMakePoint(9,9)];
    }
    return diagonal[index];
}

#import "macos_editor_watermark.h"

@implementation RSECanvas
@synthesize tool = _tool;

// Only explicit changes to the drawing defaults enter the profile. Selecting,
// transforming or undoing an object never samples its style into another tool.
- (void)rememberParameters:(NSDictionary *)changes {
    if (self.picks.count || !changes.count) return;
    if (rsepKeys()[@(self.tool)] && (!changes[@"filled"] || rseFigure(self.tool))) {
        [self.toolPresets remember:self.tool changes:changes];
        return;
    }
    // A color/size can also be chosen before selecting a drawing tool.
    if (!self.pendingParameters) self.pendingParameters = [NSMutableDictionary dictionary];
    if (changes[@"rgb"]) [self.pendingParameters removeObjectForKey:@"palette"];
    if (changes[@"palette"]) [self.pendingParameters removeObjectForKey:@"rgb"];
    [self.pendingParameters addEntriesFromDictionary:changes];
}
- (void)setTool:(RSETool)tool {
    if (tool == _tool) return;
    [self.watermarkRow detach];
    self.parameterWheel = nil;
    self.wheelRemainder = 0;
    _tool = tool;
    if (!self.toolPresets || !rsepKeys()[@(tool)]) return;
    if (self.pendingParameters.count) {
        NSMutableDictionary *next = [NSMutableDictionary dictionary];
        for (NSString *field in self.pendingParameters) {
            NSNumber *value = self.pendingParameters[field];
            if (rsepValidField(tool,field,value.unsignedIntegerValue)) next[field] = value;
        }
        [self.pendingParameters removeObjectsForKeys:next.allKeys];
        // A solid cover consumes the pending color choice, including any
        // opacity it must ignore. Do not transfer it to a later pen.
        if (tool == RSECover) [self.pendingParameters removeObjectForKey:@"opacity"];
        [self.toolPresets remember:tool changes:next];
    }
    if (rsepInk(tool)) {
        self.canvasInk = self.pickedInk;
        self.pickedInk = nil;
    }
    [self syncToolStyle];
}
- (void)syncToolStyle {
    RSETool tool = self.tool;
    if (!self.toolPresets || !rsepKeys()[@(tool)]) return;
    NSDictionary *s = [self.toolPresets style:tool];
    self.weightIndex = s[@"weight"] ? [s[@"weight"] unsignedIntegerValue] : tool == RSESpotlight && !s ? 0 : 1;
    if (rsepInk(tool)) {
        self.colourIndex = tool == RSESpotlight && !s ? 7 : [s[@"palette"] unsignedIntegerValue];
        self.sample = self.canvasInk ?: (s[@"rgb"] ? rseRGBColour([s[@"rgb"] unsignedIntValue]) : nil);
        if (tool == RSESpotlight && !s && !self.sample) self.sample = rseRGBColour(0xffffff);
        if (rseHighlighter(tool)) {
            RSEBlendStyle blend = rustshot_highlighter_style(rseBlendMode(s));
            self.highlighterOpacity = s[@"opacity"] ? [s[@"opacity"] unsignedIntegerValue] : blend.percent;
            if (!s && !self.sample) self.sample = rseRGBColour(blend.rgb);
        }
        else self.inkOpacity = s[@"opacity"] ? [s[@"opacity"] unsignedIntegerValue] : 100;
    }
    if (rseArrowTool(tool)) self.arrowKind = [s[@"arrow"] integerValue];
    self.dashed = rseDashTool(tool) && [s[@"dashed"] boolValue];
    if (rseFigure(tool)) self.figureFilled = [s[@"filled"] boolValue];
    if (tool == RSEBox) self.boxCorners = rsepCorners(s);
    if (tool == RSELens) self.lensFactor = [s[@"level"] unsignedIntegerValue];

    if (tool == RSEEraser) self.objectSize = [s[@"diameter"] integerValue] ?: 48;
    if (tool == RSEPixelEraser) self.pixelSize = [s[@"diameter"] integerValue] ?: 16;
    if (tool == RSEFillBrush) self.fillSize = [s[@"diameter"] integerValue] ?: 16;
}
- (RSEMark *)picked { return self.picks.lastObject; }
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (void)hideLoupe {
    [self.loupe removeFromSuperview];
    self.loupe = nil;
    if (!self.shortcutHelp && !self.selecting) self.keyCard.hidden = NO;
}
- (BOOL)canTrackLoupe {
    // No direct-output workflows, post-edit reselections, protected pixels,
    // image documents, derived images or pending geometry are eligible.
    return self.overlay && self.source && !self.regionAction && !self.flowOutput && !self.privateFlow &&
        !self.automatic && !self.derivedDisplay && !self.stitchBase && !self.stitchJob &&
        self.tool == RSESelect && NSIsEmptyRect(self.selection) && !self.shape && !self.shapeDraft &&
        !self.draft && !self.selecting && !self.regionDragging && !self.editingDrag &&
        !self.marks.count && !self.history.count && !self.undone.count && !self.watermark &&
        !self.working && !self.saving && !self.scrolling && !self.smartPass && !self.eraseJob &&
        !self.rendering && !self.applyToPin && !self.pinAccess && !self.lasso;
}
- (BOOL)loupeHasFocus {
    return self.window.isKeyWindow && self.window.visible && self.window.firstResponder == self &&
        !self.window.attachedSheet && self.screenGeneration && self.screenGeneration == rseSession.generation;
}
- (NSPoint)loupePoint {
    return [self convertPoint:self.window.mouseLocationOutsideOfEventStream fromView:nil];
}
- (BOOL)showLoupeAt:(NSPoint)point {
    NSRect image = self.frameForImage;
    if (self.shortcutHelp || self.loupeDisabled || !self.canTrackLoupe || self.captureBar.flyout || self.captureBar.moving ||
        [self overCaptureUI:point] || !CGRectContainsPoint(image,point) ||
        NSWidth(self.bounds)<210 || NSHeight(self.bounds)<242) {
        [self hideLoupe];
        return NO;
    }
    NSPoint pixel = NSMakePoint(floor((point.x-NSMinX(image))*NSWidth(self.full)/NSWidth(image)),
                                floor((point.y-NSMinY(image))*NSHeight(self.full)/NSHeight(image)));
    RSELoupe *card = self.loupe;
    if (!card) {
        card = [[RSELoupe alloc] initWithFrame:NSMakeRect(0,0,204,238)];
        card.wantsLayer = YES;
    }
    card.hex = self.loupeHex;
    card.desktop = self.loupeDesktop;
    if (![card sample:(__bridge CGImageRef)self.source pixel:pixel desktopFrame:self.loupeScreen]) {
        [self hideLoupe];
        return NO;
    }
    // Prefer the quadrant facing away from the pointer and selection controls.
    // Move only this small layer, without laying out or redrawing the whole canvas.
    NSRect area = NSInsetRect(self.bounds,2,2), frame = card.frame;
    CGFloat best = CGFLOAT_MAX;
    for (int i=0; i<4; ++i) {
        NSRect f = frame;
        CGFloat x = point.x + ((i&1) ? -22-NSWidth(f) : 22);
        CGFloat y = point.y + ((i&2) ? -22-NSHeight(f) : 22);
        f.origin.x = MAX(NSMinX(area),MIN(floor(x),NSMaxX(area)-NSWidth(f)));
        f.origin.y = MAX(NSMinY(area),MIN(floor(y),NSMaxY(area)-NSHeight(f)));
        CGFloat score = CGRectContainsPoint(NSInsetRect(f,-6,-6),point) ? 1e7 : 0;
        if (!self.bar.hidden && NSIntersectsRect(f,self.bar.frame)) score += 1e5;
        if (!self.captureBar.selectionStrip.hidden && NSIntersectsRect(f,self.captureBar.selectionStrip.frame)) score += 1e5;
        if (!self.hint.hidden && NSIntersectsRect(f,self.hint.frame)) score += 1e4;
        score += fabs(x-f.origin.x)+fabs(y-f.origin.y);
        if (score < best) { best = score; frame = f; }
    }
    if (best >= 1e7) { [self hideLoupe]; return NO; }
    if (!NSEqualPoints(card.frame.origin,frame.origin)) [card setFrameOrigin:frame.origin];
    if (!self.loupe) {
        self.loupe = card;
        [self addSubview:card positioned:NSWindowBelow relativeTo:self.bar];
    }
    if (self.keyCard) self.keyCard.hidden = NSIntersectsRect(card.frame,self.keyCard.frame) ||
        NSPointInRect(point,self.keyCard.frame);
    return YES;
}
- (void)updateLoupe {
    if (self.canTrackLoupe && self.loupeHasFocus) [self showLoupeAt:self.loupePoint];
    else [self hideLoupe];
}
- (BOOL)loupeKey:(NSEvent *)event {
    if (!self.loupeTracking || !self.canTrackLoupe || !self.loupeHasFocus ||
        (event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagControl |
                                NSEventModifierFlagOption | NSEventModifierFlagShift))) return NO;
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    if ([key isEqual:@"i"]) {
        if (!event.isARepeat) {
            self.loupeDisabled = !self.loupeDisabled;
            self.needsLayout = YES;
            [self updateLoupe];
            if (self.loupeDisabled) self.hint.stringValue = rseBarText(
                @"拖动框选    I 显示放大镜    Esc 取消",@"Drag to select    I Show loupe    Esc Cancel");
            else self.hint.stringValue = self.stripHint;
        }
        return YES;
    }
    if (self.loupeDisabled || !self.loupe || (![key isEqual:@"p"] && ![key isEqual:@"c"])) return NO;
    if (event.isARepeat) return YES;
    if ([key isEqual:@"p"]) {
        self.loupeDesktop = !self.loupeDesktop;
        [self updateLoupe];
        return YES;
    }
    // On C, revalidate the actual pointer, display generation and focus. Only
    // an explicit copy reads a version. No cursor event touches the clipboard.
    RSEPublish status = RSEPublishFailed;
    @try {
        NSPasteboard *board = self.pairedPasteboard;
        NSInteger version = [self expectedChangeCount:board];
        if (version >= 0 && [self matchesScreenGeneration:self.screenGeneration] &&
            self.loupeHasFocus && [self showLoupeAt:self.loupePoint]) {
            status = rsePublishString(board,version,self.loupe.color,NO);
        } else [self hideLoupe];
    } @catch (NSException *error) { [self hideLoupe]; }
    self.hint.stringValue = status == RSEPublished ?
        [NSString stringWithFormat:rseBarText(@"已复制颜色 %@",@"Color copied  %@"),self.loupe.color] :
        status == RSEPublishChanged ? rseBarText(@"剪贴板已变化，未复制颜色",@"Clipboard changed. Color not copied.") :
        rseBarText(@"取色不可用，未复制",@"Color unavailable. Nothing copied.");
    return YES;
}
- (void)windowDidBecomeKey:(NSNotification *)note {
    self.optionGesture = (RSEGuideGesture){0,!!(NSEvent.modifierFlags & NSEventModifierFlagOption)};
    [self syncGuides];
    if (self.loupeTracking) {
        self.loupeShift = !!(NSEvent.modifierFlags & NSEventModifierFlagShift);
        [self updateLoupe];
    }
    // The nonmodal output panel may have changed the live profile. A dedicated
    // drag-to-save session keeps its original snapshot through mouse-up.
    for (NSButton *button in self.bar.subviews)
        if (button.tag == RSEQuickSave) button.toolTip = rsqQuickTitle(self.regionAction.options ?: rsqCurrent(),YES);
}
- (BOOL)windowShouldClose:(NSWindow *)sender {
    if (self.saving || self.scrolling || sender.attachedSheet) return NO;
    if (self.lasso) { [self invoke:RSECancel]; return NO; }
    if (self.smartPass) { [self cancelSmart]; return NO; }
    if (self.eraseJob) { [self finishErase:NO]; return NO; }
    if (self.rotating || self.resizeGrip || self.cornerGrab || self.textPress || self.movingVertex) {
        [self finishDrag:NO];
        return NO;
    }
    if (self.draft.tool == RSEPolyline) { [self finishPolyline:NO]; return NO; }
    if (self.stitchJob || self.stitchBase || [(RSEWindow *)sender parked].hasResultEdits) {
        [self invoke:RSECancel];
        return NO;
    }
    return YES;
}
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (void)resetRectangleDrag {
    self.selecting = self.moving = NO;
    self.cropEdges = 0;
    self.cropPointer = NSZeroPoint;
    self.rectanglePreview = NSZeroRect;
    self.bar.hidden = self.hint.hidden = self.toolbarHiddenBeforeDrag;
    self.toolbarHiddenBeforeDrag = NO;
}
- (void)windowDidResignKey:(NSNotification *)note {
    [self.watermarkRow finish];
    self.optionGesture = (RSEGuideGesture){0};
    self.temporaryGuides = NO;
    self.guideX.hidden = self.guideY.hidden = YES;
    self.parameterWheel = nil;
    self.wheelRemainder = 0;
    self.finishWheelContext = nil;
    [self hideLoupe];
    [self.captureBar dismiss];
    self.finishClick = (RSEFinishClick){0};
    if (self.selecting) {
        [self resetRectangleDrag];
        [self refresh];
    }
    if (self.lasso && self.regionDragging) [self invoke:RSECancel];
    if (self.draft.tool == RSEFillBrush) [self invoke:RSECancel];
    if (self.eraseJob) [self finishErase:NO];
    if (self.erasePointerVisible) { self.erasePointerVisible = NO; self.needsDisplay = YES; }
    if (self.rotating || self.resizeGrip || self.cornerGrab || self.marquee || self.textPress || self.movingVertex)
        [self finishDrag:NO];
}
- (BOOL)canAdjustRectangle {
    return (self.tool == RSESelect || (self.overlay && self.tool == RSEEdit)) &&
        self.source && !NSIsEmptyRect(self.selection) && !self.shape && !self.shapeDraft &&
        !self.regionAction && self.canArrangeTools;
}
- (void)resetCursorRects {
    NSCursor *base = self.tool == RSEEdit && !self.shapeDraft ? NSCursor.arrowCursor : NSCursor.crosshairCursor;
    if (!self.canAdjustRectangle) { [self addCursorRect:self.bounds cursor:base]; return; }
    NSRect image = self.frameForImage, crop = self.screenSelection;
    // Only the dimmed exterior belongs to crop handling in V mode.
    CGFloat inset = self.tool == RSESelect ? 6 : 0;
    CGFloat dx = MIN(inset,NSWidth(crop)/2), dy = MIN(inset,NSHeight(crop)/2);
    CGFloat xs[] = {NSMinX(image), NSMinX(crop)+dx, NSMaxX(crop)-dx, NSMaxX(image)};
    CGFloat ys[] = {NSMinY(image), NSMinY(crop)+dy, NSMaxY(crop)-dy, NSMaxY(image)};
    for (int y=0; y<3; ++y) for (int x=0; x<3; ++x) {
        NSRect box = NSIntersectionRect(self.viewport,NSMakeRect(xs[x],ys[y],xs[x+1]-xs[x],ys[y+1]-ys[y]));
        if (NSIsEmptyRect(box)) continue;
        NSCursor *cursor = x == 1 ? (y == 1 ? base : NSCursor.resizeUpDownCursor) :
            (y == 1 ? NSCursor.resizeLeftRightCursor : rseCropCornerCursor(x != y));
        [self addCursorRect:box cursor:cursor];
    }
}
- (void)windowWillClose:(NSNotification *)note {
    [self.captureBar dismiss];
    self.finishWheelContext = nil;
    self.finishEdges = nil;
    RSEWindow *owner = note.object;
    [self.watermarkRow detach];
    if (self.guideTracking) [self removeTrackingArea:self.guideTracking];
    self.guideTracking = nil;
    [self.shortcutHelp removeFromSuperview];
    self.shortcutHelp = nil;
    [self hideLoupe];
    if (self.loupeTracking) [self removeTrackingArea:self.loupeTracking];
    self.loupeTracking = nil;
    self.copiedOutput = nil;
    [self.toolPresets flush];
    self.marquee = nil;
    if (self.textPress) self.editingDrag = NO;
    if (self.rotating) {
        self.editingDrag = NO;
        self.preview = nil;
        self.turnDrag = nil;
    }
    self.textPress = nil;
    self.regionAction = nil;
    self.selecting = NO;
    self.renderCancelled = YES;
    if (self.vertexTracking) [self removeTrackingArea:self.vertexTracking];
    self.vertexTracking = nil;
    if (self.eraseTracking) [self removeTrackingArea:self.eraseTracking];
    self.eraseTracking = nil;
    self.eraseJob = nil;
    self.stitchJob.cancelled = YES;
    self.stitchJob = self.stitchBase = nil;
    owner.parked.applyToPin = nil;
    owner.parked.pinAccess = nil;
    owner.parked.openingPinMarks = nil;
    owner.parked.copiedMarks = nil;
    owner.parked = nil;
    self.copiedMarks = nil;
    self.applyToPin = nil;
    self.pinAccess = nil;
    self.openingPinMarks = nil;
    self.fillJob.cancelled = YES;
    self.fillJob = nil;
    self.smartPass.cancelled = YES;
    [self.smartPass.request cancel];
    self.smartPass.opacityCheck.cancelled = YES;
    [self.smartPass.reading endReview];
    self.smartPass = nil;
    if (note.object == rseWindow) rseWindow = nil;
}

- (NSRect)full {
    CGImageRef image = (__bridge CGImageRef)self.source;
    return NSMakeRect(0, 0, CGImageGetWidth(image), CGImageGetHeight(image));
}
- (NSRect)viewport {
    if (self.imageControls) return self.imageViewport;
    NSRect b = self.bounds;
    if (!self.overlay) {
        b = NSInsetRect(b, 12, 12);
        b.size.height -= NSHeight(self.bar.frame) + 32;
    }
    return b;
}
- (NSRect)fittedFrame {
    NSRect b = self.viewport, f = self.full;
    return rseRect(rustshot_editor_fit((RSEFrame){b.origin.x,b.origin.y,b.size.width,b.size.height},
                                       NSWidth(f), NSHeight(f)));
}
- (NSRect)frameForImage {
    NSRect fit = self.fittedFrame, view = self.viewport;
    if (self.overlay || self.zoom <= 0 || NSIsEmptyRect(fit)) return fit;
    CGFloat w = NSWidth(fit)*self.zoom, h = NSHeight(fit)*self.zoom;
    CGFloat x = NSMidX(view)-self.focusFraction.x*w;
    CGFloat y = NSMidY(view)-self.focusFraction.y*h;
    x = w <= NSWidth(view) ? NSMidX(view)-w/2 : MAX(NSMaxX(view)-w,MIN(NSMinX(view),x));
    y = h <= NSHeight(view) ? NSMidY(view)-h/2 : MAX(NSMaxY(view)-h,MIN(NSMinY(view),y));
    return NSMakeRect(x,y,w,h);
}
- (CGFloat)pixelZoom {
    // One source pixel to one backing pixel, including Retina windows.
    return NSWidth(self.full) / (MAX(1,NSWidth(self.fittedFrame))*MAX(1,self.window.backingScaleFactor));
}
- (void)zoomTo:(CGFloat)zoom at:(NSPoint)point {
    self.finishClick = (RSEFinishClick){0};
    if (self.overlay || self.selecting || self.regionDragging || self.editingDrag || self.draft || self.working || !isfinite(zoom)) return;
    NSRect from = self.frameForImage, v = self.viewport;
    if (NSIsEmptyRect(from) || NSIsEmptyRect(v)) return;
    CGFloat z = MAX(MIN(1,self.pixelZoom),MIN(MAX(8,self.pixelZoom*12),zoom));
    CGFloat width = NSWidth(self.fittedFrame)*z, height = NSHeight(self.fittedFrame)*z;
    // Keep the pixel under the gesture stationary, unless an edge is clamped.
    point.x = MAX(NSMinX(from),MIN(NSMaxX(from),point.x));
    point.y = MAX(NSMinY(from),MIN(NSMaxY(from),point.y));
    self.focusFraction = NSMakePoint((point.x-NSMinX(from))/NSWidth(from)+(NSMidX(v)-point.x)/width,
                                     (point.y-NSMinY(from))/NSHeight(from)+(NSMidY(v)-point.y)/height);
    self.zoom = z;
    [self.window invalidateCursorRectsForView:self];
    if (self.guides) [self syncGuides];
    if (self.imageControls) self.needsLayout = YES;
    self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"%.0f%%    滚动平移    ⌘0 适合窗口    ⌘1 原始像素",
        @"%.0f%%    Scroll to pan    ⌘0 Fit to window    ⌘1 Actual size"),100*z/self.pixelZoom];
    self.needsDisplay = YES;
}
- (void)magnifyWithEvent:(NSEvent *)event {
    [self cancelGuideGesture];
    if (self.shortcutHelp) return;
    [self zoomTo:self.zoom*(1+event.magnification) at:[self convertPoint:event.locationInWindow fromView:nil]];
}
// Consume inertia from a tool gesture even if Option was released first.
// Unmapped gestures continue through the normal pan/zoom or crop handler.
- (BOOL)routeToolWheelAt:(NSPoint)point delta:(NSPoint)delta precise:(BOOL)precise
                   flags:(NSEventModifierFlags)flags time:(NSTimeInterval)time
                   phase:(NSEventPhase)phase momentum:(NSEventPhase)momentum {
    if (momentum) return self.parameterMomentum;
    if (phase & NSEventPhaseBegan) {
        self.parameterWheel = nil;
        self.parameterMomentum = NO;
    }
    if ((phase & NSEventPhaseCancelled) || (!delta.x && !delta.y)) {
        if (phase & (NSEventPhaseCancelled | NSEventPhaseEnded)) self.parameterWheel = nil;
        return self.parameterMomentum;
    }
    // AppKit can translate Shift + mouse wheel into horizontal scrolling.
    CGFloat value = fabs(delta.x) > fabs(delta.y) ?
        ((flags & NSEventModifierFlagShift) ? delta.x : 0) : delta.y;
    BOOL consumed = value && [self wheelParameterAt:point delta:value precise:precise flags:flags time:time];
    if (consumed) self.wheelRemainder = 0;
    else self.parameterWheel = nil;
    self.parameterMomentum = consumed;
    return consumed;
}
- (void)scrollWheel:(NSEvent *)event {
    [self cancelGuideGesture];
    if (self.shortcutHelp) return;
    self.finishClick = (RSEFinishClick){0};
    NSEventModifierFlags flags = event.modifierFlags;
    BOOL option = (flags & NSEventModifierFlagOption) != 0;
    BOOL systemGesture = (flags & (NSEventModifierFlagCommand | NSEventModifierFlagControl)) != 0;
    if (self.eraseTracking && option && !systemGesture) {
        self.parameterWheel = nil;
        self.parameterMomentum = YES;
        if (!event.momentumPhase && event.scrollingDeltaY && !self.eraseJob) {
            [self adjustEraser:event.scrollingDeltaY > 0 ? 1 : -1];
            [self trackEraser:event];
        }
        return;
    }
    if ([self routeToolWheelAt:[self convertPoint:event.locationInWindow fromView:nil]
        delta:NSMakePoint(event.scrollingDeltaX,event.scrollingDeltaY) precise:event.hasPreciseScrollingDeltas
        flags:flags time:event.timestamp phase:event.phase momentum:event.momentumPhase]) return;
    if (self.overlay) {
        if (event.phase & (NSEventPhaseBegan | NSEventPhaseCancelled)) self.wheelRemainder = 0;
        CGFloat dx = event.scrollingDeltaX, dy = event.scrollingDeltaY;
        if ((event.modifierFlags & (NSEventModifierFlagControl | NSEventModifierFlagCommand |
                                   NSEventModifierFlagOption | NSEventModifierFlagShift)) ||
            (event.phase & NSEventPhaseCancelled) || fabs(dx) > fabs(dy)) {
            self.wheelRemainder = 0;
        } else {
            [self wheelSelectionAt:[self convertPoint:event.locationInWindow fromView:nil]
                delta:dy precise:event.hasPreciseScrollingDeltas time:event.timestamp
                momentum:event.momentumPhase != NSEventPhaseNone];
        }
        return;
    }
    if (self.selecting || self.regionDragging || self.editingDrag || self.draft || self.working) return;
    CGFloat unit = event.hasPreciseScrollingDeltas ? 1 : 14;
    CGFloat dx = event.scrollingDeltaX*unit, dy = event.scrollingDeltaY*unit;
    if (event.modifierFlags & NSEventModifierFlagCommand) {
        [self zoomTo:self.zoom*exp(MAX(-1.,MIN(1.,dy/180.))) at:[self convertPoint:event.locationInWindow fromView:nil]];
        return;
    }
    NSRect from = self.frameForImage, v = self.viewport;
    if (NSIsEmptyRect(from)) return;
    if (NSHeight(from) <= NSHeight(v) && NSWidth(from) > NSWidth(v) && !dx) dx = dy;
    self.focusFraction = NSMakePoint((NSMidX(v)-NSMinX(from)-dx)/NSWidth(from),
                                     (NSMidY(v)-NSMinY(from)-dy)/NSHeight(from));
    if (self.guides) [self syncGuides];
    if (self.tool == RSESelect) [self.window invalidateCursorRectsForView:self];
    self.needsDisplay = YES;
}
- (CGFloat)scale { return NSWidth(self.frameForImage) / NSWidth(self.full); }
- (NSRect)screenSelection {
    NSRect b = self.frameForImage, s = self.selecting ? self.rectanglePreview : self.selection;
    CGFloat z = self.scale;
    return NSMakeRect(b.origin.x + s.origin.x*z, b.origin.y + s.origin.y*z, NSWidth(s)*z, NSHeight(s)*z);
}
- (NSPoint)point:(NSEvent *)event {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    NSRect b = self.frameForImage;
    CGFloat z = self.scale;
    NSRect f = self.full;
    return NSMakePoint(MAX(0, MIN(NSWidth(f), (p.x - NSMinX(b))/z)),
                       MAX(0, MIN(NSHeight(f), (p.y - NSMinY(b))/z)));
}
- (CGFloat)weight {
    NSDictionary *style = [self.toolPresets style:self.tool];
    if (style[@"filterPx"]) return [style[@"filterPx"] doubleValue] /
        (rseBrush(self.tool) ? 8. : self.tool == RSEMosaic ? 4. : 1.);
    CGFloat width = rsepSize(style,NO);
    if (self.tool == RSESpotlight && (style[@"widthPx"] || style[@"widthE5"])) return width;
    if (width) return width / (self.tool == RSEHighlight ? 5. : 1.);
    return rseWeights[self.weightIndex];
}
- (void)cycleToolWeight {
    NSDictionary *style = [self.toolPresets style:self.tool];
    BOOL text = self.tool == RSEText || self.tool == RSENumber;
    if (rsepSize(style,text) || style[@"filterPx"] || style[@"widthPx"]) {
        CGFloat current = text ? rsepSize(style,YES) : self.weight;
        NSUInteger i = 0;
        while (i < RSEWeightCount && (text ? MAX(14,rseWeights[i]*5) : rseWeights[i]) <= current) ++i;
        self.weightIndex = i % RSEWeightCount;
    } else self.weightIndex = (self.weightIndex + 1) % RSEWeightCount;
    [self rememberParameters:@{@"weight":@(self.weightIndex)}];
}
- (RSETool)effectTool {
    RSETool tool = self.picked ? self.picked.tool : self.tool;
    return tool == RSESpotlight || tool == RSELens ? tool : RSESelect;
}
- (RSEMark *)spotLayer {
    if (self.draft.tool == RSESpotlight) return self.draft;
    for (RSEMark *m in self.marks.reverseObjectEnumerator) if (m.tool == RSESpotlight) return m;
    return nil;
}
- (NSColor *)activeInk {
    RSEMark *m = self.picked ?: self.draft ?: (self.tool == RSESpotlight ? self.spotLayer : nil);
    return m.colour ?: self.sample ?: self.palette[self.colourIndex];
}
- (CGFloat)levelFor:(RSETool)tool {
    if (tool == RSESpotlight) {
        RSEMark *layer = self.spotLayer;
        return layer ? layer.level : rsepDimming([self.toolPresets style:tool]);
    }
    if (self.picked.tool == RSELens && self.picked.level) return self.picked.level;
    return self.lensFactor ?: 2;
}
- (BOOL)canChangeDrawingParameters {
    return !self.working && !self.selecting && !self.editingDrag && !self.scrolling &&
        !self.saving && !self.shapeDraft && !self.regionDragging && !self.eraseJob &&
        !self.smartPass && !self.window.attachedSheet;
}
- (BOOL)canArrangeTools {
    return !self.draft && self.canChangeDrawingParameters;
}
- (void)customizeTools:(NSMenuItem *)item {
    RSEWindow *owner = (RSEWindow *)self.window;
    if (!owner || owner.contentView != self || !self.canArrangeTools ||
        item.representedObject != self.toolLayout) return;
    CGFloat height = MIN(494,MAX(244,NSHeight(owner.screen.visibleFrame)-94));
    RSELayoutForm *form = [[RSELayoutForm alloc] initWithProfile:self.toolLayout.profile height:height];
    NSPanel *sheet = [[NSPanel alloc] initWithContentRect:form.frame styleMask:NSWindowStyleMaskTitled
        backing:NSBackingStoreBuffered defer:NO];
    sheet.releasedWhenClosed = NO;
    sheet.title = rseBarText(@"自定义工具栏",@"Customize Toolbar");
    sheet.contentView = form;
    RSEToolLayout *original = self.toolLayout;
    [owner beginSheet:sheet completionHandler:^(NSModalResponse response) {
        if (owner.contentView != self || self.window != owner || self.toolLayout != original) return;
        [owner makeFirstResponder:self];
        if (response != NSModalResponseOK) return;
        RSEToolLayout *next = form.draft;
        next.recent = original.recent;
        [next save];
        self.toolLayout = next;
        if (owner.parked) owner.parked.toolLayout = next;
        [self refresh];
        [self layoutSubtreeIfNeeded];
    }];
    [sheet makeFirstResponder:form.table];
}
- (void)chooseDrawingTool:(NSMenuItem *)item {
    NSButton *button = (NSButton *)[self.bar viewWithTag:item.tag];
    if (!self.canArrangeTools || item.representedObject != self.toolLayout ||
        !rseDrawingTools()[@(item.tag)] || !item.enabled || !button.enabled) return;
    [self invoke:(RSETool)item.tag];
}
- (NSMenu *)drawingMenuForSlot:(NSNumber *)slot {
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    if (!slot) {
        NSMenuItem *config = [menu addItemWithTitle:rseBarText(@"自定义工具栏…",@"Customize Toolbar…")
            action:@selector(customizeTools:) keyEquivalent:@""];
        config.target = self;
        config.enabled = self.canArrangeTools;
        config.representedObject = self.toolLayout;
    }
    NSArray *slots = slot ? @[slot] : self.toolLayout.available;
    NSUInteger shown = slot ? 0 : self.toolLayout.slots.count;
    if (!slot && slots.count > shown) [menu addItem:NSMenuItem.separatorItem];
    for (NSUInteger i = shown; i < slots.count; i++) {
        for (NSNumber *tool in [self.toolLayout members:slots[i]]) {
            NSButton *button = (NSButton *)[self.bar viewWithTag:tool.integerValue];
            NSMenuItem *item = [menu addItemWithTitle:rseToolLabel(tool) action:@selector(chooseDrawingTool:) keyEquivalent:@""];
            item.target = self;
            item.representedObject = self.toolLayout;
            item.tag = tool.integerValue;
            item.enabled = button.enabled && self.canArrangeTools;
            item.state = self.tool == item.tag ? NSControlStateValueOn : NSControlStateValueOff;
        }
    }
    return menu;
}
- (RSEToolButton *)drawingButton:(NSNumber *)tool {
    RSEToolButton *button = [[RSEToolButton alloc] initWithFrame:NSZeroRect];
    button.tag = tool.integerValue;
    button.target = self;
    button.action = @selector(press:);
    button.bordered = NO;
    button.refusesFirstResponder = YES;
    button.focusRingType = NSFocusRingTypeNone;
    button.font = [NSFont systemFontOfSize:10];
    return button;
}
- (void)installToolLayout {
    self.toolLayout = [RSEToolLayout loadLayout];
    // These modes also remain available in the existing Figures menu.
    for (NSNumber *tag in @[@(RSETriangle),@(RSEDiamond),@(RSEStar),@(RSEHighlightBox),@(RSEPolyline)]) {
        RSEToolButton *extra = [self drawingButton:tag];
        [self.bar addSubview:extra positioned:NSWindowBelow relativeTo:[self.bar viewWithTag:RSEPicker]];
    }
    NSButton *pair = [NSButton buttonWithTitle:@"" target:self action:@selector(press:)];
    pair.bordered = NO;
    pair.refusesFirstResponder = YES;
    pair.tag = RSECopyAndSave;
    [self.bar addSubview:pair positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:RSEQuickSave]];
    if (self.captureDocument) {
        NSButton *done = [[RSEBarButton alloc] initWithFrame:NSZeroRect];
        done.target = self;
        done.action = @selector(press:);
        done.bordered = NO;
        done.refusesFirstResponder = YES;
        done.tag = RSEComplete;
        [self.bar addSubview:done positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:RSECopy]];
    }
    NSButton *more = [[RSEBarButton alloc] initWithFrame:NSZeroRect];
    more.title = @"…";
    more.target = self;
    more.action = @selector(press:);
    more.bordered = NO;
    more.refusesFirstResponder = YES;
    more.tag = RSEToolbarMore;
    [self.bar addSubview:more positioned:NSWindowBelow relativeTo:[self.bar viewWithTag:RSEColour]];
}
- (NSArray<NSButton *> *)orderedButtons {
    // Reserve one contiguous run for the user's drawing slots, then arrange
    // the fixed actions as in the desktop bar. Do not change tags or targets.
    NSArray *slots = self.toolLayout.slots;
    NSMutableArray *draw = [NSMutableArray array];
    __weak RSECanvas *weak = self;
    for (NSNumber *slot in slots) {
        NSArray *members = [self.toolLayout members:slot];
        NSNumber *tool = [self.toolLayout preferred:slot];
        RSEToolButton *button = (RSEToolButton *)[self.bar viewWithTag:tool.integerValue];
        if (!button.enabled && members.count > 1) {
            for (NSNumber *other in members) {
                RSEToolButton *alt = (RSEToolButton *)[self.bar viewWithTag:other.integerValue];
                if (alt.enabled) { button = alt; break; }
            }
        }
        if (!button) continue;
        NSUInteger digit = draw.count < 9 ? draw.count+1 : 0;
        BOOL grouped = members.count > 1;
        if (button.digit != digit || !!button.choices != grouped || !button.toolTip) {
            button.digit = digit;
            button.choices = nil;
            if (grouped) button.choices = ^NSMenu *{ return [weak drawingMenuForSlot:slot]; };
            NSString *prefix = digit ? [NSString stringWithFormat:@"%lu · ",(unsigned long)digit] : @"";
            NSString *suffix = grouped ? rseBarText(@" · 右键展开分组",@" · Right-click for group") : @"";
            button.toolTip = [NSString stringWithFormat:@"%@%@%@",prefix,button.baseHint,suffix];
            button.needsDisplay = YES;
        }
        [draw addObject:button];
    }
    NSMutableArray *ordered = [NSMutableArray array];
    NSMutableDictionary<NSNumber *, NSButton *> *controls = [NSMutableDictionary dictionary];
    for (NSButton *item in self.bar.subviews) {
        if (item == self.stitchButton) continue;
        if ([item isKindOfClass:RSEToolButton.class]) {
            BOOL hidden = ![draw containsObject:item];
            if (item.hidden != hidden) item.hidden = hidden;
        } else {
            controls[@(item.tag)] = item;
        }
    }
    for (NSNumber *tag in @[@(RSESelect),@(RSEPolygon),@(RSERegions),@(RSELasso),@(RSEEdit)]) {
        if (controls[tag]) [ordered addObject:controls[tag]];
        [controls removeObjectForKey:tag];
    }
    [ordered addObjectsFromArray:draw];
    for (NSNumber *tag in @[@(RSEToolbarMore),@(RSEColour),@(RSEWeight),@(RSEArrowStyle),
            @(RSEFigures),@(RSEEffect),@(RSEObjects),@(RSEWatermark),@(RSEFinish),
            @(RSEUndo),@(RSERedo),@(RSEScroll),@(RSEMovie),
            @(RSERecognize),@(RSETable),@(RSECode),@(RSESmart),
            @(RSEPin),@(RSESave),@(RSEQuickSave),@(RSECopyAndSave),@(RSECopy),
            @(RSEApplyPin),@(RSECancel),@(RSEComplete)]) {
        if (controls[tag]) [ordered addObject:controls[tag]];
        [controls removeObjectForKey:tag];
    }
    // A future fixed command must never disappear from the bar.
    for (NSButton *item in self.bar.subviews)
        if (controls[@(item.tag)]) [ordered addObject:item];
    return ordered;
}
- (NSArray<NSArray<NSString *> *> *)toolbarActions {
    return @[
        @[@"crop", rseBarText(@"选区",@"Select"),
          self.overlay ? rseBarText(@"拖动选区外侧调边，⇧ 拖角等比缩放，滚轮从中心微调，右键重选，⌘A 全选",
              @"Drag outside to resize. ⇧ drag a corner to keep proportions. Scroll to resize from the center. Right-click to reselect. ⌘A selects all.") :
              rseBarText(@"拖动选区移动，拖边角调整范围，⇧ 拖角等比缩放，右键重选，⌘A 全选",
              @"Drag inside to move or use the edges to resize. ⇧ drag a corner to keep proportions. Right-click to reselect. ⌘A selects all.")],
        @[@"point.3.connected.trianglepath.dotted", rseBarText(@"多边",@"Polygon"),
          rseBarText(@"多边形选区 · 单击添加顶点，双击或回车闭合",
              @"Polygon selection · Click to add points. Double-click or press Return to close.")],
        @[@"rectangle.on.rectangle", rseBarText(@"多孔",@"Multiple regions"),
          rseBarText(@"多孔选区 · 连续拖选，按住 ⌥ 扣除，回车自动拼接",@"Drag to select regions. Hold ⌥ to subtract. Press Return to stitch.")],
        @[@"cursorarrow", rseBarText(@"编辑",@"Edit"),
          rseBarText(@"编辑标注 V · ⇧ 点选多个，拖动或方向键移动，双击改文字，Delete 删除",
              @"Edit V · ⇧-click to select more. Drag or use arrow keys to move. Double-click to edit text. Delete to remove.")],
        @[@"pencil", rseBarText(@"画笔",@"Pen"),
          rseBarText(@"画笔 · 按住 ⇧ 起笔画直线（22.5° 吸附）",@"Pen · Hold ⇧ as you start to draw straight lines in 22.5° steps")],
        @[@"highlighter", rseBarText(@"荧光",@"Highlighter"),
          rseBarText(@"荧光笔 H · 手绘或拉直，⇧ 吸附 45°，V 调整直线端点",
              @"Highlighter H · Freehand or straight. Hold ⇧ to snap to 45° steps. Press V to edit endpoints.")],
        @[@"line.diagonal", rseBarText(@"直线",@"Line"),
          rseBarText(@"直线 · 在线型中切换虚实，⇧ 吸附到 45° 的倍数",@"Line · Set dashes in Line Style. Hold ⇧ to snap to 45° steps")],
        @[@"arrow.up.right", rseBarText(@"箭头",@"Arrow"),
          rseBarText(@"箭头 · 在属性栏选择箭头样式，⇧ 吸附到 45° 的倍数",@"Arrow · Choose arrowheads in the property bar. Hold ⇧ to snap to 45° steps")],
        @[@"rectangle", rseBarText(@"方框",@"Rectangle"),
          rseBarText(@"矩形 · ⇧ 画正方形",@"Rectangle · Hold ⇧ to draw a square")],
        @[@"circle", rseBarText(@"圆形",@"Ellipse"),
          rseBarText(@"椭圆 · ⇧ 画正圆",@"Ellipse · Hold ⇧ to draw a circle")],
        @[@"textformat", rseBarText(@"文字",@"Text"),
          rseBarText(@"文字 X · 单击自动宽度，拖动指定换行宽度。⇧↩ 换行，V 双击或单选后按 F2 编辑",
              @"Text X · Click for auto width or drag to wrap. ⇧↩ adds a line. In V, double-click or press F2 to edit.")],
        @[@"1.circle", rseBarText(@"序号",@"Number"),
          rseBarText(@"连续编号 N · 可设置字体、字号和粗体",@"Number N · Set font, size and bold for sequential numbers")],
        @[@"square.grid.3x3.fill", rseBarText(@"马赛克",@"Mosaic"),
          rseBarText(@"马赛克 M · ⇧ 画正方形（隐私内容请用实心遮盖）",@"Mosaic M · Hold ⇧ for a square. Use Solid cover for sensitive content")],
        @[@"rectangle.fill", rseBarText(@"遮盖",@"Solid cover"), rseBarText(@"实心遮盖",@"Solid cover")],
        @[@"paintbrush.fill", rseBarText(@"填充",@"Local fill"),
          rseBarText(@"局部填充 · 拖出矩形取周围背景主色。敏感内容请用实心遮盖",
              @"Local fill · Drag a rectangle to sample nearby background colors. Use Solid cover for sensitive content")],
        @[@"eyedropper", rseBarText(@"取色",@"Color picker"),
          rseBarText(@"取原图像素，双击复制色值",@"Color picker · Sample the original image. Double-click to copy the color")],
        @[@"circle.fill", rseBarText(@"颜色与不透明度",@"Color and Opacity"),
          rseBarText(@"点按切换颜色，右键或 ⇧⌘K 自定义颜色与不透明度",
              @"Click to cycle colors. Right-click or press ⇧⌘K for custom color and opacity.")],
        @[@"", rseBarText(@"粗细",@"Size"),
          rseBarText(@"切换粗细或字号，选中时修改所选标注",@"Change stroke width or font size for the tool or selected annotations")],
        @[@"arrow.uturn.backward", rseBarText(@"撤销",@"Undo"), rseBarText(@"撤销 ⌘Z",@"Undo ⌘Z")],
        @[@"arrow.uturn.forward", rseBarText(@"重做",@"Redo"), rseBarText(@"重做 ⇧⌘Z",@"Redo ⇧⌘Z")],
        @[@"text.viewfinder", rseBarText(@"识字",@"Recognize text"),
          rseBarText(@"识别中英文 R · 在原图查找并标记全部匹配项",@"Recognize Chinese and English text R · Find and mark all matches on the image")],
        @[@"qrcode.viewfinder", rseBarText(@"扫码",@"Scan codes"),
          rseBarText(@"识别二维码和条形码",@"Scan QR codes and barcodes")],
        @[@"rectangle.expand.vertical", rseBarText(@"长图",@"Scrolling capture"),
          rseBarText(@"滚动截图 L（请先选择未标注的屏幕区域）",@"Scrolling capture L · First select a screen area with no annotations")],
        @[@"video", rseBarText(@"录屏",@"Record screen"),
          rseBarText(@"录制选区 G（请先选择未标注的屏幕区域）",@"Record selection G · First select a screen area with no annotations")],
        @[@"pin", rseBarText(@"贴图",@"Pin"),
          rseBarText(@"贴到桌面 ⌘P · 普通文字和线框可继续编辑。含打码时只贴合成图。",
                     @"Pin to desktop ⌘P · Keep basic text and outlines editable. Redactions flatten the image.")],
        @[@"square.and.arrow.down", rseBarText(@"另存",@"Save As"),
          rseBarText(@"另存为 PNG 或 JPEG ⌘S",@"Save as PNG or JPEG ⌘S")],
        @[@"bolt.fill", rseBarText(@"快存",@"Quick Save"),
          rseBarText(@"快速保存到默认目录 ⌃⌘S",@"Quick Save to the default folder ⌃⌘S")],
        @[@"doc.on.doc", rseBarText(@"复制",@"Copy"), rseBarText(@"复制图片 ⌘C",@"Copy image ⌘C")],
        @[@"xmark", rseBarText(@"取消",@"Cancel"), rseBarText(@"取消 Esc",@"Cancel Esc")],
        @[rseBarText(@"",@"checkmark.circle"), rseBarText(@"应用",@"Apply"),
          rseBarText(@"应用选区和标注到原贴图 ⌘↩",@"Apply the selection and annotations to the original pin ⌘↩")],
        @[@"square.3.layers.3d", rseBarText(@"对象",@"Objects"),
          rseBarText(@"对象 · 拖框选择，⌘A 全选标注，旋转 ⌥[ / ⌥]，复位 ⌥0，组合 ⌘G，拆分 ⇧⌘G，双击进入组内，复制一份 ⌘D，画布内复制 / 粘贴 ⇧⌘C / ⇧⌘V，调整图层顺序",
              @"Drag to select, ⌘A select all annotations, rotate ⌥[ / ⌥], reset ⌥0, group ⌘G, ungroup ⇧⌘G, double-click to enter, duplicate ⌘D, copy/paste ⇧⌘C / ⇧⌘V or reorder")],
        @[rseBarText(@"",@"seal"), rseBarText(@"水印",@"Watermark"),
          rseBarText(@"添加、编辑或移除选区内的文字和图片水印",@"Add, edit or remove a text or image watermark")],
        @[@"scope", rseBarText(@"聚光",@"Spotlight"),
          rseBarText(@"聚光灯 S · 框选要突出的区域，可连续添加。⇧ 画正方形",
              @"Spotlight S · Drag over each area to highlight. Hold ⇧ for a square")],
        @[@"plus.magnifyingglass", rseBarText(@"放大",@"Magnifier"),
          rseBarText(@"局部放大 Z · 拖出放大框，⇧ 画正方形，移动后放大新位置",
              @"Magnifier Z · Drag to enlarge an area. Move to magnify another spot. Hold ⇧ for a square")],
        @[@"", rseBarText(@"强度",@"Level"),
          rseBarText(@"调整聚光灯暗度或局部放大倍数",@"Adjust background darkness or magnification")],
        @[@"", rseBarText(@"拼接并编辑",@"Stitch & Edit"),
          rseBarText(@"在拼接后的画面上继续标注 ⌘J",@"Annotate the stitched image ⌘J")],
        @[rseBarText(@"",@"line.3.horizontal.decrease.circle"), rseBarText(@"线型",@"Line Style"),
          rseBarText(@"切换画笔、图形和线条的虚实，设置箭头样式或拉直曲线",
              @"Set solid or dashed strokes for pens, shapes and lines. Choose arrowheads or straighten curves.")],
        @[@"", rseBarText(@"打码笔",@"Mosaic brush"),
          rseBarText(@"打码笔 ⇧M · 拖动自由涂抹，按住 ⇧ 起笔画直线",@"Mosaic brush ⇧M · Hold ⇧ as you start to draw a straight line")],
        @[@"", rseBarText(@"模糊",@"Blur"),
          rseBarText(@"矩形模糊 B · ⇧ 画正方形，粗细调强度",@"Blur B · Hold ⇧ for a square. Stroke width changes blur strength")],
        @[@"", rseBarText(@"模糊笔",@"Blur brush"),
          rseBarText(@"模糊笔 ⇧B · 拖动自由涂抹，按住 ⇧ 起笔画直线",@"Blur brush ⇧B · Hold ⇧ as you start to draw a straight line")],
        @[rseBarText(@"",@"square.on.circle"), rseBarText(@"形状",@"Shapes"),
          rseBarText(@"三角形、菱形、五角星、矩形荧光、折线及形状填充",
              @"Triangle, diamond, star, rectangle highlighter, polyline and fill options")],
        @[rseBarText(@"",@"lock.shield"), rseBarText(@"智能",@"Smart redaction"),
          rseBarText(@"智能打码 ⇧R · 在本机查找邮箱、电话和身份证号，逐项确认后实心遮盖",
              @"Smart redaction ⇧R · Find emails, phone numbers and ID numbers on this Mac. Review before covering.")],
        @[@"", rseBarText(@"擦对象",@"Object eraser"),
          rseBarText(@"对象橡皮擦 ⇧E · 擦除整项标注，保护层保持锁定",
              @"Object eraser ⇧E · Erase whole annotations. Protected layers stay locked")],
        @[@"", rseBarText(@"擦局部",@"Partial eraser"),
          rseBarText(@"局部橡皮擦 E · 仅擦除笔刷经过的标注，保护层保持锁定",@"Partial eraser E · Erase strokes. Protected layers stay locked")],
        @[@"lasso", rseBarText(@"套索",@"Lasso"),
          rseBarText(@"套索裁剪 ⇧L · 按住拖动勾勒选区，松开自动闭合",@"Lasso ⇧L · Drag to outline a selection. Release to close it.")],
        @[@"tablecells", rseBarText(@"表格",@"Table"),
          rseBarText(@"识别并校对选区内的表格",@"Recognize and review the selected table")],
        @[rseBarText(@"",@"rectangle.inset.filled"), rseBarText(@"外观",@"Appearance"),
          rseBarText(@"截图外观 · 预览圆角、边框和阴影",@"Screenshot appearance · Preview corners, border and shadow")],
        @[@"paintbrush.pointed.fill", rseBarText(@"填充笔",@"Fill brush"),
          rseBarText(@"填充笔 F · 涂抹取周围背景主色，按住 ⇧ 起笔画直线。敏感内容请用实心遮盖",
              @"Fill brush F · Sample the surrounding color. Start with ⇧ for a line. Use Solid cover for sensitive content.")]
    ];
}
// Keep the same buttons and tags when switching languages. The selected
// tool, history, active drags and the user's annotations belong to the canvas.
- (void)localizeToolbar:(NSArray<NSArray<NSString *> *> *)actions {
    for (NSButton *button in self.bar.subviews) {
        NSNumber *tag = @(button.tag);
        NSArray *drawing = rseDrawingTools()[tag];
        NSArray *entry = (NSUInteger)button.tag < actions.count ? actions[button.tag] : nil;
        if (button.tag == RSECopyAndSave) entry = @[@"doc.on.clipboard.fill",
            rseBarText(@"复制并快存",@"Copy & Quick Save"),rseBarText(@"复制并快速保存 ⇧⌘↩",@"Copy and Quick Save ⇧⌘↩")];
        if (button.tag == RSEComplete) entry = @[@"checkmark.circle.fill",@"✓",rseCompletionName(self.onFinish)];
        NSString *title = drawing ? rseToolLabel(tag) : entry[1];
        NSString *symbol = drawing.count > 3 ? drawing[3] : entry[0];
        if (button.tag == RSEToolbarMore) {
            title = rseBarText(@"更多工具与自定义工具栏",@"More Tools and Customize Toolbar");
            symbol = @"ellipsis.circle";
        }
        if (drawing) {
            ((RSEToolButton *)button).baseHint = entry[2] ?: title;
            button.toolTip = nil; // orderedButtons restores digit and group hints.
        } else {
            button.toolTip = entry[2] ?: title;
        }
        button.accessibilityLabel = title;
        button.title = button.tag == RSEToolbarMore ? @"…" : (entry[1] ?: title);
        button.image = rseSharedIcon(tag) ?:
            (symbol.length ? [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:title] : nil);
        button.imagePosition = button.image ? NSImageOnly : NSNoImage;
    }
}
- (void)editorLanguageChanged:(NSNotification *)notification {
    [self.captureBar dismiss];
    [self localizeToolbar:self.toolbarActions];
    RSEWindow *owner = (RSEWindow *)self.window;
    if (owner.contentView == self)
        owner.title = rseEditorTitle(self.stitchBase != nil,self.applyToPin != nil);
    if (self.stitchBase) self.stitchBase.title = rseEditorTitle(NO,self.stitchBase.origin.applyToPin != nil);
    if (self.stitchJob) self.stitchJob.title = rseEditorTitle(NO,self.applyToPin != nil);
    [self refreshControlsResuming:[self matchesStitch:owner.parked.stitchBase]];
    if (self.shortcutHelp) [self.shortcutHelp reload:self.shortcutText];
    self.keyCard.needsDisplay = YES;
}
- (void)inheritCapture:(RSECanvas *)origin {
    self.flowOutput = origin.flowOutput;
    self.privateFlow = origin.privateFlow;
    self.derivedDisplay = origin.derivedDisplay ?: origin.displayID;
    self.screenGeneration = origin.screenGeneration;
}
- (void)configure {
    self.captureDocument = self.overlay || self.captureDocument || self.stitchBase.origin.captureDocument;
    if (self.stitchBase) [self inheritCapture:self.stitchBase.origin];
    self.onFinish = !self.captureDocument ? RSQFinishCopy :
        self.stitchBase ? self.stitchBase.origin.onFinish : rsqCurrentFinish();
    self.zoom = 1;
    if (!self.toolPresets) self.toolPresets = [RSEToolPresets new];
    self.focusFraction = NSMakePoint(.5,.5);
    self.marks = @[];
    self.history = [NSMutableArray array];
    self.undone = [NSMutableArray array];
    self.palette = @[NSColor.systemRedColor, NSColor.systemOrangeColor, NSColor.systemYellowColor,
                     NSColor.systemGreenColor, NSColor.systemBlueColor, NSColor.systemPurpleColor,
                     NSColor.blackColor, NSColor.whiteColor];
    self.inkOpacity = 100;
    self.highlighterOpacity = rustshot_highlighter_style(RSEBlendInitial).percent;
    self.weightIndex = 1;
    self.objectSize = 48;
    self.pixelSize = 16;
    self.fillSize = 16;
    self.tool = self.overlay ? RSESelect : RSEArrow;
    if (!self.overlay) self.selection = self.full;
    RSEStrip *bar = [[RSEStrip alloc] initWithFrame:NSZeroRect];
    bar.selectionStrip = [[RSEStrip alloc] initWithFrame:NSZeroRect];
    bar.properties = [[RSEStrip alloc] initWithFrame:NSZeroRect];
    self.captureBar = bar;
    self.bar = bar;
    if (!self.overlay) {
        bar.footer = [[RSEStrip alloc] initWithFrame:NSZeroRect];
        bar.footer.band = YES;
        [self addSubview:bar.footer];
    }
    [self addSubview:bar.selectionStrip];
    [self addSubview:bar.properties];
    [self addSubview:self.bar];
    NSArray *actions = self.toolbarActions;
    for (NSInteger i = 0; i < (NSInteger)actions.count; ++i) {
        NSNumber *tag = @(i);
        NSButton *button;
        if (i == RSEColour) {
            RSEColourButton *split = [[RSEColourButton alloc] initWithFrame:NSZeroRect];
            split.target = self;
            split.action = @selector(press:);
            __weak RSECanvas *weak = self;
            split.customize = ^{ [weak editColour]; };
            button = split;
        } else if (rseDrawingTools()[tag]) {
            button = [self drawingButton:tag];
        } else {
            button = [[RSEBarButton alloc] initWithFrame:NSZeroRect];
            button.target = self;
            button.action = @selector(press:);
        }
        button.tag = i;
        if (button.tag == RSEApplyPin && !self.applyToPin) continue;
        if (!self.overlay && (button.tag == RSEScroll || button.tag == RSEMovie)) continue;
        button.bordered = button.tag == RSEStitch;
        if (button.tag == RSEStitch) self.stitchButton = button;
        button.focusRingType = NSFocusRingTypeNone;
        button.refusesFirstResponder = YES;
        if (button.tag == RSESpotlight || button.tag == RSELens || button.tag == RSEEffect) {
            NSInteger tag = button.tag == RSESpotlight ? RSEOval : button.tag == RSELens ? RSESpotlight : RSELens;
            [self.bar addSubview:button positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:tag]];
        } else if (rseFilter(button.tag) && button.tag != RSEMosaic) {
            if (rseBrush(button.tag)) button.font = [NSFont systemFontOfSize:10];
            NSInteger tag = button.tag == RSEMosaicBrush ? RSEMosaic :
                (button.tag == RSEBlur ? RSEMosaicBrush : RSEBlur);
            [self.bar addSubview:button positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:tag]];
        } else if (button.tag == RSEFigures)
            [self.bar addSubview:button positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:RSEOval]];
        else if (button.tag == RSESmart)
            [self.bar addSubview:button positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:RSECover]];
        else if (button.tag == RSELasso)
            [self.bar addSubview:button positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:RSEPolygon]];
        else if (rseEraser(button.tag)) {
            button.font = [NSFont systemFontOfSize:10];
            [self.bar addSubview:button positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:RSEHighlight]];
        }
        else if (button.tag == RSEArrowStyle)
            [self.bar addSubview:button positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:RSEArrow]];
        else if (button.tag == RSEWatermark)
            [self.bar addSubview:button positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:RSEText]];
        else if (button.tag == RSEFillBrush)
            [self.bar addSubview:button positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:RSELocalFill]];
        else if (button.tag == RSEFinish)
            [self.bar addSubview:button positioned:NSWindowAbove relativeTo:[self.bar viewWithTag:RSEWatermark]];
        else if (button.tag == RSEObjects)
            [self.bar addSubview:button positioned:NSWindowAbove relativeTo:self.bar.subviews[RSEEdit]];
        else if (button.tag == RSEApplyPin)
            [self.bar addSubview:button positioned:NSWindowBelow relativeTo:self.bar.subviews.lastObject];
        else [self.bar addSubview:button];
    }
    [self installToolLayout];
    [self localizeToolbar:actions];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(editorLanguageChanged:)
        name:RSUILanguageDidChange object:nil];
    self.hint = [[RSEOverlayHint alloc] initWithFrame:NSZeroRect];
    self.hint.bezeled = NO;
    self.hint.editable = NO;
    self.hint.selectable = NO;
    [self.hint addGestureRecognizer:[[NSClickGestureRecognizer alloc]
        initWithTarget:self action:@selector(editSelectionSize:)]];
    self.hint.alignment = NSTextAlignmentCenter;
    self.hint.textColor = NSColor.whiteColor;
    self.hint.backgroundColor = [NSColor colorWithWhite:.1 alpha:.87];
    self.hint.drawsBackground = YES;
    [self addSubview:self.hint];
    [self refresh];
}
- (void)layout {
    [super layout];
    [self layoutEditorBars];
    [self layoutKeyCard];
    if (self.shortcutHelp && !NSEqualRects(self.shortcutHelp.frame,self.bounds)) self.shortcutHelp.frame = self.bounds;
    if (self.window.isKeyWindow && (self.guides || self.temporaryGuides) &&
        !self.selecting && !self.editingDrag && !self.draft)
        [self syncGuides];
}
- (void)layoutEditorBars {
    if (!self.bar) return;
    NSInteger capacity = MAX(1,(NSInteger)((NSWidth(self.bounds)-32)/36));
    NSInteger span = self.stitchButton.hidden ? 0 : MIN(3,capacity);
    NSArray *ordered = [self orderedButtons];
    if (!span && !self.shapeDraft && NSWidth(self.bounds) >= 360 && NSHeight(self.bounds) >= 240) {
        if (self.overlay) {
            [self layoutCaptureStrips:ordered];
            return;
        }
        if ([self layoutImageStrips:ordered]) return;
    }
    if (self.captureBar) {
        [self.watermarkRow detach];
        // Multi-region stitching has its own wide return/confirm control.
        [self.captureBar dismiss];
        self.imageControls = NO;
        self.captureBar.legacy = YES;
        self.captureBar.footer.frame = NSZeroRect;
        self.captureBar.footer.hidden = YES;
        self.captureBar.grip = NSZeroRect;
        self.captureBar.lines = nil;
        self.captureBar.properties.frame = self.captureBar.selectionStrip.frame = NSZeroRect;
        self.captureBar.properties.hidden = self.captureBar.selectionStrip.hidden = YES;
        self.hint.alphaValue = 1;
        self.hint.drawsBackground = YES;
        self.hint.alignment = NSTextAlignmentCenter;
        self.hint.textColor = NSColor.whiteColor;
        for (NSButton *button in ordered) {
            button.hidden = NO;
            if ([button isKindOfClass:RSEBarButton.class]) {
                RSEBarButton *item = (RSEBarButton *)button;
                item.compact = NO;
                item.expand = nil;
                item.over = nil;
            }
        }
    }
    NSInteger count = (NSInteger)ordered.count + span;
    NSInteger columns = MAX(1,MIN(count,capacity));
    NSInteger rows = (count+columns-1)/columns;
    CGFloat width = columns*36+12, height = rows*34+10;
    CGFloat y = MAX(0, NSHeight(self.bounds) - height - 14);
    [self.bar setFrameSize:NSMakeSize(width, height)];
    NSRect s = self.screenSelection;
    if (self.overlay && !NSIsEmptyRect(s)) {
        if (NSMaxY(s)+10 <= y) y = NSMaxY(s)+10;
        else if (NSMinY(s) >= height+22) y = NSMinY(s)-height-10;
        else if (NSMidY(s) > NSMidY(self.bounds)) y = 12;
    }
    CGFloat x = floor((NSWidth(self.bounds)-width)/2);
    [self.bar setFrameOrigin:NSMakePoint(x,y)];
    self.stitchButton.frame = NSMakeRect(6,5,MAX(1,span)*36,34);
    NSInteger slot = span;
    for (NSView *item in ordered) {
        NSInteger i = slot++;
        item.frame = NSMakeRect(6+(i%columns)*36,5+(i/columns)*34,36,34);
    }
    self.hint.frame = NSMakeRect(x, y >= 28 ? y-22 : y+height+2, width, 20);
}
- (void)refresh {
    [self.window invalidateCursorRectsForView:self];
    RSEWindow *owner = (RSEWindow *)self.window;
    BOOL resume = [self matchesStitch:owner.parked.stitchBase];
    if (!self.stitchBase && owner.parked && !resume && !owner.parked.hasResultEdits && !self.shapeDraft)
        owner.parked = nil;
    [self.toolLayout remember:self.tool];
    [self refreshControlsResuming:resume];
}
- (void)refreshControlsResuming:(BOOL)resume {
    if (self.chosenVertex && !rseVertexBound(self)) self.chosenVertex = nil;
    BOOL valid = !NSIsEmptyRect(self.selection);
    RSShape *draft = self.shapeDraft;
    RSShapeInfo info = draft ? draft.info : (RSShapeInfo){0};
    BOOL ready = info.polygon ? info.count >= 3 : info.outputWidth != 0;
    NSString *completion = rseFlowName(self.flowOutput) ?: rseCompletionName(self.onFinish);
    RSETool active = self.lasso ? RSELasso : draft ? (info.polygon ? RSEPolygon : RSERegions) : self.tool;
    for (NSButton *button in self.bar.subviews) {
        NSInteger i = button.tag;
        if (i == RSEComplete) {
            button.enabled = valid && self.canArrangeTools && !self.regionAction;
            button.contentTintColor = NSColor.systemTealColor;
            button.accessibilityLabel = [NSString stringWithFormat:rseBarText(@"完成 · %@",@"Finish · %@"),completion];
            button.toolTip = [NSString stringWithFormat:rseBarText(
                @"完成 · %@    ↩ 或双击选区\n在“保存与输出”更改下次截图的完成动作",
                @"Finish · %@    Return or double-click the selection\nChange this for future screenshots in Save & Output."),completion];
            continue;
        }
        if (i == RSEToolbarMore) {
            button.enabled = self.canArrangeTools;
            button.contentTintColor = NSColor.whiteColor;
            continue;
        }
        button.enabled = !self.working && (i == RSECancel || i == RSESelect || valid || i == RSEUndo || i == RSERedo);
        if (i == RSEPolygon || i == RSERegions) button.enabled = !self.working && !self.regionAction;
        if (i == RSELasso) {
            button.enabled = !self.working && !self.regionAction && !self.shape && !self.selecting &&
                !self.editingDrag && !self.draft;
            button.toolTip = self.shape ?
                rseBarText(@"请先重新拖出矩形，再使用套索",@"Make a new rectangular selection before using the lasso.") :
                rseBarText(@"套索裁剪 ⇧L · 按住拖动，松开预览，回车应用",
                    @"Lasso ⇧L · Drag to draw, release to preview, then press Return to apply.");
        }
        if (rseFillTool(i)) button.enabled &= !self.shape;
        if (i == RSESmart) button.enabled &= !self.editingDrag && !self.draft && !self.selecting;
        if (i == RSEArrowStyle) button.enabled &= self.canStyleLines;
        if (i == RSEFigures) button.enabled &= !self.editingDrag && !self.selecting && !self.draft;
        if (i == RSEEffect) {
            RSETool effect = self.effectTool;
            button.enabled &= effect != RSESelect && !self.editingDrag && !self.selecting && !self.draft;
            button.title = effect == RSESelect ? rseBarText(@"强度",@"Level") : effect == RSELens ?
                [NSString stringWithFormat:@"%lu×",(unsigned long)[self levelFor:effect]] :
                [NSString stringWithFormat:@"%.5g%%",[self levelFor:effect]];
            if (effect == RSESpotlight) button.toolTip = rseBarText(@"调整所有聚光区域的背景暗度",
                @"Adjust background dimming for all spotlights");
        }
        if (i == RSEObjects) button.enabled &= self.tool == RSEEdit && !self.editingDrag &&
            !self.draft && !self.selecting && (self.marks.count || self.copiedMarks.count || self.groupScope.count);
        if (i == RSECancel && self.fillJob) button.enabled = !self.fillJob.cancelled;
        if (i == RSEUndo) button.enabled &= self.history.count != 0;
        if (i == RSERedo) button.enabled &= self.undone.count != 0;
        if (i == RSEScroll || i == RSEMovie)
            button.enabled &= self.displayID && !self.marks.count && !self.shape && !self.watermark &&
                !rsfEnabled(self.finishStyle);
        if (i == RSEFinish) {
            button.enabled &= !self.selecting && !self.editingDrag && !self.draft;
            button.toolTip = rsfEnabled(self.finishStyle) ?
                rseBarText(@"已启用输出外观 · 点此预览、调整或恢复原样",
                    @"Appearance enabled for export · Preview, adjust or reset") :
                rseBarText(@"截图外观 · 预览圆角、边框和阴影",@"Screenshot appearance · Preview corners, border and shadow");
        }
        if (draft) {
            BOOL output = i == RSECopy || i == RSEPin || i == RSEApplyPin || i == RSESave || rseQuickOutput(i) ||
                i == RSERecognize || i == RSECode || i == RSETable || i == RSEEdit || i == RSEFinish;
            button.enabled = !self.working && (i == RSECancel || i == RSEPolygon || i == RSERegions ||
                (i == RSEUndo && info.count) || (i == RSERedo && self.shapeRedo.count) || (output && ready));
            if (self.lasso) {
                button.enabled = !self.working && (i == RSECancel || (!self.regionDragging &&
                    ((ready && (i == RSELasso || i == RSEUndo || output)) ||
                     (i == RSERedo && self.shapeRedo.count))));
            }
        }
        if (i == RSEStitch) {
            button.hidden = self.stitchBase ? draft != nil :
                (draft ? info.polygon : (!self.shape || self.shape.info.polygon));
            button.enabled = !button.hidden && !self.working && !self.selecting && !self.editingDrag &&
                !self.draft && !self.regionDragging && (!draft || ready);
            button.title = self.stitchBase ?
                rseBarText(@"返回原图",@"Original") : (resume && !draft ?
                rseBarText(@"继续成品",@"Resume") :
                rseBarText(@"拼接并编辑",@"Stitch & Edit"));
            button.accessibilityLabel = button.title;
            button.toolTip = self.stitchBase ?
                rseBarText(@"保留成品并返回原图 ⌘J",@"Keep the stitched image and return to the original ⌘J") :
                rseBarText(@"在拼接成品上继续标注 ⌘J",@"Annotate the stitched image ⌘J");
        }
        if (i == RSECancel && self.stitchJob) button.enabled = !self.stitchJob.cancelled;
        if (i == RSECancel && self.rendering && !self.saving)
            button.enabled = !self.renderCancelled;
        if (i == RSECancel) button.toolTip = self.stitchJob ? rseBarText(@"取消拼接 Esc",@"Cancel stitching Esc") :
            (self.stitchBase && !draft ? rseBarText(@"返回原图 Esc",
                @"Return to original Esc") : rseBarText(@"取消 Esc",
                @"Cancel Esc"));
        if (i == RSECancel && self.smartPass) {
            button.enabled = !self.smartPass.cancelled && !self.smartPass.reading;
            button.toolTip = rseBarText(@"取消智能打码 Esc",@"Cancel smart redaction Esc");
        }
        if (i == RSEQuickSave) button.toolTip = rsqQuickTitle(self.regionAction.options ?: rsqCurrent(),YES);
        if (i == RSECopyAndSave) {
            button.toolTip = self.copiedOutput.canFinishWithCopy ?
                rseBarText(@"已快存，仅补复制 ⇧⌘↩",@"Already saved. Copy only ⇧⌘↩") :
                self.copiedOutput.published ?
                rseBarText(@"文件已写入，请核对目录或另存为",@"File written. Check the folder or use Save As.") :
                self.copiedOutput ?
                rseBarText(@"已复制，再按只重试快存 ⇧⌘↩",@"Already copied. Retry Quick Save only ⇧⌘↩") :
                rseBarText(@"复制并快速保存 ⇧⌘↩",@"Copy and Quick Save ⇧⌘↩");
        }
        if (self.eraseJob) {
            button.enabled = i == RSECancel;
            if (i == RSECancel) button.toolTip = rseBarText(@"取消本次擦除 Esc",@"Cancel erasing Esc");
        }
        if (i == RSEColour && (rseEraser(self.tool) || rseFillTool(self.tool) || rseFilter(self.tool)))
            button.enabled = NO;
        if (self.draft.tool == RSEPolyline) {
            button.enabled = !self.working && (i == RSECancel || i == RSEUndo || i == RSEFigures ||
                i == RSEColour || i == RSEWeight || (i == RSEArrowStyle && self.canStyleLines) ||
                (i == RSERedo && self.vertexRedo.count));
            if (i == RSECancel) button.toolTip = rseBarText(@"取消当前折线 Esc",@"Cancel polyline Esc");
        }
        button.contentTintColor = i == RSEColour ? self.activeInk :
            (i == active || (i == RSEFigures && rseFigure(active)) ||
             (i == RSECopy && !self.captureDocument) || i == RSEApplyPin || (i == RSEWatermark && self.watermark) ||
             (i == RSEFinish && rsfEnabled(self.finishStyle))
                ? NSColor.systemTealColor : NSColor.whiteColor);
        if (i == RSEColour) {
            NSString *value = [NSString stringWithFormat:@"#%06X · %lu%%",
                rseColourRGB(button.contentTintColor),(unsigned long)self.currentOpacity];
            button.accessibilityHelp = value;
            button.toolTip = [NSString stringWithFormat:@"%@   %@",value,
                rseBarText(@"点按切换颜色，右键或 ⇧⌘K 自定义颜色与不透明度。按工具记忆样式，修改已有标注不影响默认值。",
                    @"Click to cycle colors. Right-click or press ⇧⌘K for custom color and opacity. Each tool remembers its style. Editing existing annotations leaves defaults unchanged.")];
        }
        if (i == RSEWeight) {
            RSETool kind = self.picked ? self.picked.tool : self.tool;
            BOOL text = kind == RSEText || kind == RSENumber;
            CGFloat size = self.picked ? rseFontSize(self.picked) : MAX(14,self.weight*5);
            if (!self.picked && text)
                size = rsepSize([self.toolPresets style:kind],YES) ?: size;
            CGFloat width = self.picked ? self.picked.weight : self.weight;
            if (kind == RSESpotlight && self.spotLayer) width = self.spotLayer.weight;
            if (kind == RSEHighlight) width *= 5;
            button.title = text ? [NSString stringWithFormat:@"%.5g",size] :
                [NSString stringWithFormat:@"%.5g px",width];
            button.toolTip = kind == RSENumber ?
                rseBarText(@"切换序号字号，编辑模式下可拖四角缩放",@"Cycle number sizes. In Edit mode, drag a corner to resize.") :
                text ?
                    rseBarText(@"切换预设字号（像素），在编辑模式下双击文字可自定义字号",
                        @"Cycle font sizes in pixels. In Edit mode, double-click the text for a custom size.") :
                rseBarText(@"切换粗细或字号，选中时修改所选标注",@"Change stroke width or font size for the tool or selected annotations");
            if (self.tool == RSEFillBrush) {
                button.title = [NSString stringWithFormat:@"%.0f",self.fillSize];
                button.toolTip = rseBarText(@"切换填充笔直径（4–80 原图像素） · [ ] 微调，⌥滚轮调整",
                    @"Change fill diameter (4–80 original pixels). Fine-tune with [ ] or ⌥-scroll.");
            } else if (rseEraser(self.tool)) {
                button.title = [NSString stringWithFormat:@"%.0f",self.eraseSize];
                button.toolTip = rseBarText(@"切换橡皮擦直径（原图像素） · [ ] 微调，⌥滚轮调整",
                    @"Change eraser size in original pixels. Fine-tune with [ ] or ⌥-scroll.");
            } else if (rseBrush(self.tool)) {
                button.title = [NSString stringWithFormat:@"%.0f",rseDiameter(self.weight)];
                button.toolTip = rseBarText(@"切换笔刷直径（原图像素），同时调整打码或模糊强度",
                    @"Change brush size in original pixels and adjust mosaic or blur strength.");
            } else if (rseFilter(self.tool)) button.toolTip = rseBarText(@"切换马赛克颗粒大小或模糊强度",
                @"Change the mosaic block size or blur strength");
            if (kind == RSEHighlightBox) button.title = [NSString stringWithFormat:@"%lu%%",
                (unsigned long)(self.picked ? rseMarkOpacity(self.picked) : self.highlighterOpacity)];
            if (kind == RSEMosaic || kind == RSEBlur)
                button.title = [NSString stringWithFormat:@"%.0f px",
                    kind == RSEMosaic ? MAX(8,self.weight*4) : MAX(2,self.weight)];
            if (!self.draft && (rseFilter(kind) || rseEraser(kind) || kind == RSEFillBrush ||
                rustshot_editor_wheel_value(rsepKeys()[@(kind)].UTF8String,false,false,0,0).parameter)) {
                button.toolTip = rseBarText(@"点按输入数值、拖动滑杆或选择预设。",
                    @"Click to enter a value, drag a slider or choose a preset.");
                if (!self.picks.count && kind != RSEHighlightBox && !self.captureBar.legacy)
                    button.toolTip = [button.toolTip stringByAppendingString:
                        rseBarText(@" 右键切换档位。",@" Right-click to cycle.")];
                if (!rseFilter(kind) && !rseEraser(kind) && kind != RSEFillBrush)
                    button.toolTip = [button.toolTip stringByAppendingString:self.overlay ?
                        rseBarText(@" 画布上滚轮微调。",@" Scroll on the canvas to fine-tune.") :
                        rseBarText(@" 画布上 ⌥ 滚轮微调。",@" ⌥-scroll on the canvas to fine-tune.")];
                if (rseCornerTool(kind)) button.toolTip = [button.toolTip stringByAppendingString:
                    rseBarText(@" 加 ⇧ 调整圆角。",@" Add ⇧ for corners.")];
                if (kind == RSESpotlight) button.toolTip = rseBarText(
                    @"边框线宽 0–20 px，设为 0 隐藏边框。按住 ⌃ 滚动调整。",
                    @"Border width 0–20 px. Use 0 for no border. Hold ⌃ and scroll to adjust.");
            }
        }
    }
    self.hint.stringValue = valid ?
        [NSString stringWithFormat:rseBarText(@"%.0f × %.0f px    %@ %@    ⌘K 精确选区    V 编辑    右键重选    Esc 取消",
            @"%.0f × %.0f px    %@ %@    ⌘K Set size    V Edit    Right-click to reselect    Esc Cancel"),
        NSWidth(self.selection), NSHeight(self.selection),
        self.captureDocument && self.tool == RSESelect ? rseBarText(@"↩ / 双击",@"↩ / Double-click") : @"↩",completion] :
            rseBarText(@"拖动选择截图区域    ⌘K 精确选区    ⌘A 全选    Esc 取消",
                @"Drag to capture    ⌘K Set size    ⌘A Select all    Esc Cancel");
    self.hint.toolTip = self.regionAction.output == RSEQuickSave ? rsqQuickTitle(self.regionAction.options,YES) :
        self.regionAction ? rseRegionHint(self.regionAction.output) :
        (draft || self.shape) ? nil : rseBarText(@"点此输入矩形位置与像素尺寸 ⌘K",@"Set rectangle position and size in pixels ⌘K");
    if (valid && self.overlay && self.tool == RSESelect && !draft && !self.shape && !self.regionAction)
        self.hint.toolTip = rseBarText(@"画布上滚轮微调选区，点此输入位置与像素尺寸 ⌘K",
            @"Scroll on the canvas to resize from the center, or click to set position and size ⌘K.");
    if (valid && self.overlay && self.tool == RSEEdit && self.canAdjustRectangle)
        self.hint.toolTip = rseBarText(@"选区内拖动框选标注，选区外拖动调边，⇧ 拖角等比缩放，⌘K 精确选区",
            @"Drag inside to select annotations or outside to resize. ⇧ drag a corner to keep proportions. ⌘K sets the exact size.");
    if (draft) {
        if (self.lasso) self.hint.stringValue = ready ?
            [NSString stringWithFormat:rseBarText(@"套索 · %u × %u px    ↩ 应用    拖动重画    ⌘Z 撤销    Esc 取消",
                @"Lasso · %u × %u px    ↩ Apply    Drag to redraw    ⌘Z Undo    Esc Cancel"),
                info.outputWidth,info.outputHeight] :
            rseBarText(@"套索 · 在矩形内按住拖动，松开预览    ↩ 应用    Esc 取消",
                @"Lasso · Drag inside the rectangle. Release to preview.    ↩ Apply    Esc Cancel");
        else self.hint.stringValue = info.polygon ?
            [NSString stringWithFormat:rseBarText(@"多边形 · %u 点    单击加点    双击或 ↩ 闭合    ⌘Z 撤销    Esc 取消",
                @"Polygon · %u points    Click to add    Double-click or ↩ to close    ⌘Z Undo    Esc Cancel"),info.count] :
            [NSString stringWithFormat:rseBarText(@"多孔 %u/32 · %u × %u px    ⌥ 拖选扣除    ↩ 确认    ⌘J 拼接并编辑    Esc 取消",
                @"Regions %u/32 · %u × %u px    ⌥-drag to subtract    ↩ Apply    ⌘J Stitch & Edit    Esc Cancel"),
                info.count,info.outputWidth,info.outputHeight];
    }
    else if (self.regionAction) self.hint.stringValue = rseRegionHint(self.regionAction.output);
    else if (!valid && self.flowOutput)
        self.hint.stringValue = [NSString stringWithFormat:rseBarText(
            @"拖动框选，编辑后按 ↩ %@    Esc 取消",@"Select and edit. Press Return to %@.    Esc Cancel"),completion];
    else if (valid && self.tool == RSELocalFill)
        self.hint.stringValue = rseBarText(@"拖出矩形，四周留 2 像素背景    ·    填充不用于脱敏    Esc 取消",
            @"Leave a 2 px border for local fill. Use Solid cover for private content.    Esc Cancel");
    else if (valid && self.tool == RSEEdit) {
        self.hint.stringValue = self.picked ?
            [NSString stringWithFormat:rseBarText(@"已选 %lu 项    ⇧ 点选增减    方向键微调    ⌥[ / ⌥] 旋转    ⌘D 复制一份    ⌘[ / ] 调层    Delete 删除",
                @"%lu selected    ⇧-click to toggle    Arrows to move    ⌥[ / ⌥] Rotate    ⌘D Duplicate    ⌘[ / ] Reorder    Delete Remove"),
             (unsigned long)self.picks.count] :
            rseBarText(@"空白处拖框    ⇧ 点选或拖框增减    ⌘A 全选可编辑标注    双击改文字    保护区域已锁定",
                @"Drag on blank space to select. ⇧ toggles. ⌘A Select all editable marks. Double-click text to edit. Protected areas locked.");
    }
    if (self.shape && !draft && self.tool == RSESelect) {
        self.hint.stringValue = rseBarText(@"拖动选择新矩形，松开后替换原选区",@"Drag a rectangle and release to replace the selection.");
    } else if (self.shape && !draft && !self.picked) {
        RSShapeInfo s = self.shape.info;
        self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"%@ · %u × %u px    ↩ %@    ⌘S 另存    ⌘Z 撤销",
            @"%@ · %u × %u px    ↩ %@    ⌘S Save As    ⌘Z Undo"),
            self.shape.lasso ?
                rseBarText(@"套索",@"Lasso") : s.polygon ?
                rseBarText(@"多边形",@"Polygon") :
                rseBarText(@"自动拼接",@"Auto stitch"),s.outputWidth,s.outputHeight,completion];
    }
    if (self.openingPinMarks.count && valid && !draft && !self.picked && self.tool == RSEEdit && !self.shape)
        self.hint.stringValue = rseBarText(@"拖动标注    双击改文字    ⌘Z 撤销    ⌘↩ 应用到原贴图",
            @"Drag marks    Double-click text to edit    ⌘Z Undo    ⌘↩ Apply to pin");
    else if (self.applyToPin && valid && !draft && !self.picked && !rseFillTool(self.tool))
        self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"%.0f × %.0f px    ⌘↩ 应用到原贴图    ⌘P 新贴图    ↩ 复制    Esc 取消",
            @"%.0f × %.0f px    ⌘↩ Apply to pin    ⌘P New pin    ↩ Copy    Esc Cancel"),
            self.shape ? (double)self.shape.info.outputWidth : NSWidth(self.selection),
            self.shape ? (double)self.shape.info.outputHeight : NSHeight(self.selection)];
    if (valid && !draft && self.tool == RSEText)
        self.hint.stringValue = rseBarText(@"点击空白添加文字    拖动定宽换行    点击原文定位或拖选修改    ⇧↩ 换行    ↩ 确认",
            @"Click to add text    Drag to wrap    Click or drag on text to edit    ⇧↩ New line    ↩ Apply");
    if (valid && !draft && self.tool == RSEHighlight)
        self.hint.stringValue = [[self.toolPresets style:RSEHighlight][@"stroke"] boolValue] ?
            rseBarText(@"拉直    拖动绘制直线    ⇧ 吸附 45°    V 调整端点",
                @"Straight    Drag to draw    Hold ⇧ to snap to 45° steps    V Edit endpoints") :
            rseBarText(@"手绘    按住 ⇧ 起笔画吸附直线    选择拉直可连续画直线",
                @"Freehand    Start with ⇧ for one snapped line    Choose Straight for consecutive lines");
    if (valid && !draft && rseArrowTool(self.tool))
        self.hint.stringValue = rseBarText(@"在属性栏选择箭头和线型    ⇧ 吸附角度    V 选中后拖动中点弯曲",
            @"Choose arrowheads and dashes in the property bar. Hold ⇧ to snap. Press V and drag the midpoint to bend.");
    if (valid && !draft && self.picks.count == 1 && rseArrowTool(self.picked.tool))
        self.hint.stringValue = rseBarText(@"拖端点调长度    ⇧ 吸附方向    拖圆点弯曲    拖线身移动",
            @"Drag either end to resize, the dot to bend, or the line to move. Hold ⇧ to snap.");
    if (valid && !draft && self.effectTool == RSESpotlight)
        self.hint.stringValue = self.overlay ?
            rseBarText(@"聚光灯 S    滚轮调暗度    ⌃ 边框    ⇧ 圆角    V 移动或删除",
                @"Spotlight S    Scroll to dim    ⌃ Border    ⇧ Radius    V Move or delete") :
            rseBarText(@"聚光灯 S    ⌥ 滚轮调暗度    加 ⌃ 调边框    加 ⇧ 调圆角",
                @"Spotlight S    ⌥ Scroll to dim    Add ⌃ for border or ⇧ for radius");
    if (valid && !draft && self.effectTool == RSELens)
        self.hint.stringValue = rseBarText(@"局部放大 Z    点击倍率调整    V 移动后放大新位置    避开遮盖和选区边界",
            @"Magnifier Z    Click to change zoom    V Move    Keep clear of covers and selection edges");
    if (valid && !draft && rseFilter(self.tool))
        self.hint.stringValue = rseBrush(self.tool) ?
            [NSString stringWithFormat:rseBarText(@"%@    直径 %.0f px    ⇧ 起笔画直线    敏感内容请用实心遮盖",
                @"%@    Diameter %.0f px    Start with ⇧ for a line. Use Solid cover for private content."),
                self.tool == RSEMosaicBrush ?
                    rseBarText(@"打码笔",@"Mosaic brush") :
                    rseBarText(@"模糊笔",@"Blur brush"),rseDiameter(self.weight)] :
            rseBarText(@"拖出矩形    ⇧ 画正方形    粗细调强度    敏感内容请用实心遮盖",
                @"Drag a rectangle. Hold ⇧ for a square. Size sets strength. Use Solid cover for private content.");
    if (valid && !draft && !self.working && rseFigure(self.tool)) {
        if (self.draft.tool == RSEPolyline)
            self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"折线 · %lu 点    ⇧ 吸附    双击或 ↩ 确认    ⌘Z 撤点    Esc 取消",
                @"Polyline · %lu points    ⇧ Snap    Double-click or ↩ to finish    ⌘Z Undo point    Esc Cancel"),
                (unsigned long)self.draft.path.count+1];
        else if (self.tool == RSEPolyline)
            self.hint.stringValue = rseBarText(@"折线    单击加点    双击或 ↩ 确认    形状菜单切换开放或闭合填充",
                @"Click to add points. Double-click or press ↩ to finish. Choose open or filled in Shapes.");
        else if (self.tool == RSEHighlightBox)
            self.hint.stringValue = self.overlay ?
                rseBarText(@"矩形荧光    滚轮调不透明度    ⇧ 滚轮调圆角    敏感内容请用实心遮盖",
                    @"Scroll for opacity. ⇧-scroll for radius. Use Solid cover for private content.") :
                rseBarText(@"矩形荧光    ⌥ 滚轮调不透明度    ⌥⇧ 滚轮调圆角    敏感内容请用实心遮盖",
                    @"⌥-scroll for opacity. ⌥⇧-scroll for radius. Use Solid cover for private content.");
        else self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"%@ · %@    ⇧ 等宽高    形状菜单切换空心或填充    V 编辑",
            @"%@ · %@    ⇧ Equal sides    Shapes toggles fill    V Edit"),
            rseFigureName(self.tool),self.figureFilled ? rseBarText(@"填充",@"Filled") : rseBarText(@"空心",@"Outline")];
    }
    if (self.picks.count == 1 && self.picked.tool == RSEPolyline && !self.working)
        self.hint.stringValue = rseBarText(@"双击线段加点    点选顶点后按 Delete 删点    拖动顶点或线身调整",
            @"Double-click a segment to add a point    Select a point and press Delete    Drag to reshape");
    if (valid && !draft && !self.working && self.tool == RSEEdit && self.picked) {
        if (!rseResizeAllowed(self.picks,self.marks,self.selection,self.shape))
            self.hint.stringValue = rseBarText(@"标注与保护区域或选区边界相交，无法缩放",
                @"Cannot resize across a protected area or the selection edge.");
        else if (rseGroupSingle(self))
            self.hint.stringValue = rseBarText(@"已选组合    双击进入组内    ⇧⌘G 拆分    ⇧ 点选增减",
                @"Group selected    Double-click to enter    ⇧⌘G Ungroup    ⇧-click to toggle");
        else if (self.picks.count > 1)
            self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"已选 %lu 项    ⌘G 组合    拖外框缩放    ⇧ 点选增减    方向键微调",
                @"%lu selected    ⌘G Group    Drag a corner to scale    ⇧-click to toggle    Arrows to move"),
                (unsigned long)self.picks.count];
        else if (rseSizeLabel(self.picked))
            self.hint.stringValue = rseBarText(@"拖四角等比缩放    方向键微调    ⇧ 点选多个    ⌘D 复制一份    Esc 取消",
                @"Drag a corner to scale    Arrows to move    ⇧-click to select more    ⌘D Duplicate    Esc Cancel");
        else if (self.picked.tool == RSEBox)
            self.hint.stringValue = rseBarText(@"拖动菱形调圆角    “圆角”可分离四角    方块缩放    Esc 取消",
                @"Drag a diamond to round corners    Corners to separate    Squares resize    Esc Cancel");
        else if (self.picked.tool == RSEHighlightBox)
            self.hint.stringValue = rseBarText(@"拖动菱形同步调整四角    方块缩放    Esc 取消",
                @"Drag a diamond to round all four corners. Squares resize. Esc cancels.");
        else if (rseStraightHighlight(self.picked))
            self.hint.stringValue = rseBarText(@"拖方形端点调整直线    ⇧ 吸附 45°    拖线身移动",
                @"Drag either square to change the line    Hold ⇧ to snap    Drag the stroke to move");
        else if (!rseArrowTool(self.picked.tool) && self.picked.tool != RSEPolyline)
            self.hint.stringValue = rseBarText(@"拖边角调整大小    ⇧ 保持比例    ⇧ 点选多个    方向键微调    Esc 取消",
                @"Drag handles to resize    ⇧ Keep proportions    ⇧-click to select more    Arrows to move    Esc Cancel");
    }
    if (valid && !draft && !self.working && self.groupScope.count)
        self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"组内 %lu 层    Esc 返回上层    %@",
            @"Group level %lu    Esc Up one level    %@"),(unsigned long)self.groupScope.count,self.hint.stringValue];
    if (valid && !draft) for (RSEMark *m in self.marks) {
        if (m.mosaic && !rseFilterSafe(m,self.selection,self.shape,self.marks,nil)) {
            self.hint.stringValue = rseBarText(@"采样区与遮盖、孔洞或选区外相交，相关打码和模糊暂用实心黑色遮挡",
                @"A cover, cutout or selection edge blocks sampling. A solid black cover replaces the affected mosaic or blur.");
            break;
        }
        if (m.tool == RSELens && !rseLensSafe(m,self.selection,self.shape,self.marks,nil)) {
            self.hint.stringValue = rseBarText(@"虚线框已暂停放大，避开遮盖和选区边界后可恢复    V 移动或删除",
                @"Magnifier paused. Move it clear of covers and selection edges.    V Move or delete");
            break;
        }
    }
    if (self.stitchJob) self.hint.stringValue = self.stitchJob.cancelled ?
        rseBarText(@"正在取消拼接…",@"Canceling stitch…") :
            rseBarText(@"正在拼接选区和标注…    Esc 取消",@"Stitching regions and annotations…    Esc Cancel");
    else if (self.stitchBase && !draft && !self.picked && !self.shape &&
             !self.applyToPin && !rseFillTool(self.tool) && !rseFigure(self.tool) && self.effectTool == RSESelect)
        self.hint.stringValue = valid ? [NSString stringWithFormat:
            rseBarText(@"拼接成品 · %.0f × %.0f px    ⌘J 返回原图    ↩ %@    ⌘S 另存",
                @"Stitched image · %.0f × %.0f px    ⌘J Original    ↩ %@    ⌘S Save As"),
            NSWidth(self.selection),NSHeight(self.selection),completion] :
                rseBarText(@"拼接成品    拖选范围或 ⌘A 全选    ⌘J 返回原图",
                    @"Stitched image    Drag to select or press ⌘A for all    ⌘J Original");
    BOOL trackBrush = valid && (rseEraser(self.tool) || self.tool == RSEFillBrush) &&
        !self.working && !draft && !self.selecting;
    if (trackBrush) {
        if (!self.eraseTracking) {
            self.eraseTracking = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:
                NSTrackingMouseMoved|NSTrackingMouseEnteredAndExited|NSTrackingActiveInKeyWindow|NSTrackingInVisibleRect
                owner:self userInfo:nil];
            [self addTrackingArea:self.eraseTracking];
        }
        if (self.tool == RSEFillBrush)
            self.hint.stringValue = [NSString stringWithFormat:rseBarText(
                @"填充笔 F · %.0f px    不用于脱敏    留 2 px 背景    [ ] 或 ⌥滚轮调直径    ⇧ 直线",
                @"Fill brush F · %.0f px    Not for redaction    Leave 2 px    [ ] or ⌥-scroll    ⇧ Line"),self.fillSize];
        else self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"%@ · %.0f px    [ ] 或 ⌥滚轮调直径    保护层已锁定    Esc 取消",
            @"%@ · %.0f px    [ ] or ⌥-scroll to resize    Protected layers locked    Esc Cancel"),
            self.tool == RSEEraser ?
                rseBarText(@"对象橡皮擦 ⇧E · 擦除整项",@"Object eraser ⇧E · Whole objects") :
                rseBarText(@"局部橡皮擦 E · 仅擦标注笔迹",@"Partial eraser E · Strokes"),self.eraseSize];
    } else if (self.eraseTracking) {
        [self removeTrackingArea:self.eraseTracking];
        self.eraseTracking = nil;
        self.erasePointerVisible = NO;
    }
    self.stripHint = self.hint.stringValue;
    if (self.canTrackLoupe) {
        if (self.loupeDisabled)
            self.hint.stringValue = rseBarText(@"拖动框选    I 显示放大镜    Esc 取消",
                                               @"Drag to select    I Show loupe    Esc Cancel");
        if (!self.loupeTracking) {
            self.loupeTracking = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:
                NSTrackingMouseMoved|NSTrackingMouseEnteredAndExited|NSTrackingActiveInKeyWindow|NSTrackingInVisibleRect
                owner:self userInfo:nil];
            [self addTrackingArea:self.loupeTracking];
        }
        [self.loupe setNeedsDisplay:YES];
    } else if (self.loupeTracking) {
        [self hideLoupe];
        [self removeTrackingArea:self.loupeTracking];
        self.loupeTracking = nil;
    }
    [self syncGuides];
    self.needsLayout = YES;
    self.needsDisplay = YES;
}
- (BOOL)showBendHandle:(RSEMark *)mark {
    if (self.picks.count != 1 || !rseArrowTool(mark.tool)) return NO;
    CGPoint p = rseArrowHandle(mark);
    return [self containsSelectedPoint:p] && !rseTouchesMask(CGRectMake(p.x-.5,p.y-.5,1,1),self.marks,nil);
}
- (BOOL)showVertex:(CGPoint)p radius:(CGFloat)radius {
    if (![self containsSelectedPoint:p]) return NO;
    CGRect hit = rseDab(p,2*radius);
    // Keep handles off locked ink. Use a conservative box instead of walking
    // thousands of brush samples for every vertex of a selected polyline.
    for (RSEMark *m in self.marks)
        if (rseProtected(m) && CGRectIntersectsRect(hit,rseFrame(m))) return NO;
    return YES;
}
- (BOOL)gripPoint:(RSEGrip)grip layout:(RSEGripLayout)layout unit:(CGFloat)unit point:(CGPoint *)out {
    if (!rseGripAvailable(layout,grip,unit)) return NO;
    CGPoint p = rseGripPoint(layout,grip);
    // The right and bottom crop edges are half-open. Make a handle on the
    // boundary reachable without changing the real point used for resizing.
    if (!CGRectContainsPoint(CGRectInset(self.selection,-unit,-unit),p)) return NO;
    p.x = MIN(NSMaxX(self.selection)-.01,MAX(NSMinX(self.selection),p.x));
    p.y = MIN(NSMaxY(self.selection)-.01,MAX(NSMinY(self.selection),p.y));
    if (![self showVertex:p radius:5*unit]) return NO;
    *out = p;
    return YES;
}
- (RSEGrip)resizeAt:(CGPoint)p {
    if (self.tool != RSEEdit || !self.picks.count || ![self containsSelectedPoint:p] ||
        rseTouchesMask(rseDab(p,1),self.marks,nil) ||
        !rseResizeAllowed(self.picks,self.marks,self.selection,self.shape)) return RSEGripNone;
    CGFloat unit = 1/self.scale, nearest = 7*unit;
    if ([self showBendHandle:self.picked]) nearest = MIN(nearest,rseaDist(p,rseArrowHandle(self.picked)));
    RSEGripLayout layout = rseGripLayout(self.picks);
    RSEGrip found = RSEGripNone;
    for (RSEGrip g=RSEGripNW; g<=RSEGripEnd; g++) {
        CGPoint point;
        if (![self gripPoint:g layout:layout unit:unit point:&point]) continue;
        CGFloat d = rseaDist(p,point);
        if (d <= nearest) { nearest = d; found = g; }
    }
    return found;
}
- (BOOL)cornerHandles:(CGPoint *)points marks:(NSArray<RSEMark *> *)items {
    if (self.tool != RSEEdit || items.count != 1 || !rseCornerTool(items.firstObject.tool) ||
        !rseResizeAllowed(items,self.marks,self.selection,self.shape)) return NO;
    RSEMark *m = items.firstObject;
    RSEBoxCorners style = m.corners;
    if (!rseValidShapeCorners(m.tool,style)) return NO;
    CGRect box = rseBounds(m);
    CGFloat unit = 1/self.scale;
    float local[8];
    if (!rustshot_corner_handles(&style,box.origin.x,box.origin.y,box.size.width,box.size.height,
                                 6*unit,local)) return NO;
    RSEGripLayout layout = rseGripLayout(items);
    for (int i=0;i<4;i++) {
        points[i] = CGPointApplyAffineTransform(CGPointMake(local[2*i],local[2*i+1]),rsePlacement(m));
        if (![self showVertex:points[i] radius:6*unit]) return NO;
        for (RSEGrip g=RSEGripNW;g<=RSEGripSE;g++) {
            CGPoint p;
            if ([self gripPoint:g layout:layout unit:unit point:&p] &&
                rseaDist(points[i],p) < 14*unit) return NO;
        }
    }
    return YES;
}
- (void)drawResizeGrips:(CGContextRef)c marks:(NSArray<RSEMark *> *)items {
    if (self.tool != RSEEdit || !items.count || !rseResizeAllowed(items,self.marks,self.selection,self.shape))
        return;
    RSEGripLayout layout = rseGripLayout(items);
    CGFloat unit = 1/self.scale;
    CGContextSaveGState(c);
    CGContextSetLineDash(c,0,NULL,0);
    CGContextSetLineWidth(c,unit);
    CGContextSetRGBStrokeColor(c,108./255,159./255,252./255,1);
    CGContextSetRGBFillColor(c,108./255,159./255,252./255,1);
    if (items.count > 1) CGContextStrokeRect(c,layout.box);
    for (RSEGrip g=RSEGripNW; g<=RSEGripEnd; g++) {
        CGPoint p;
        if (![self gripPoint:g layout:layout unit:unit point:&p]) continue;
        CGContextFillEllipseInRect(c,rseDab(p,(g == self.resizeGrip ? 8 : 6)*unit));
    }
    CGPoint corners[4];
    if ([self cornerHandles:corners marks:items]) {
        CGContextSetFillColorWithColor(c,NSColor.systemTealColor.CGColor);
        CGContextSetStrokeColorWithColor(c,NSColor.whiteColor.CGColor);
        for (int i=0;i<4;i++) {
            CGFloat radius = (self.cornerGrab == i+1 ? 6 : 5)*unit;
            CGPoint p = corners[i];
            CGContextBeginPath(c);
            CGContextMoveToPoint(c,p.x-radius,p.y);
            CGContextAddLineToPoint(c,p.x,p.y-radius);
            CGContextAddLineToPoint(c,p.x+radius,p.y);
            CGContextAddLineToPoint(c,p.x,p.y+radius);
            CGContextClosePath(c);
            CGContextDrawPath(c,kCGPathFillStroke);
        }
    }
    CGContextRestoreGState(c);
}
- (void)drawVertices:(RSEMark *)mark context:(CGContextRef)c {
    CGFloat unit = 1/self.scale;
    CGContextSaveGState(c);
    CGContextSetLineDash(c,0,NULL,0);
    CGContextSetLineWidth(c,unit);
    CGContextSetFillColorWithColor(c,NSColor.systemTealColor.CGColor);
    CGContextSetStrokeColorWithColor(c,NSColor.whiteColor.CGColor);
    for (NSUInteger i=0; i<=mark.path.count; ++i) {
        CGPoint p = rseVertex(mark,i);
        if (![self showVertex:p radius:5*unit]) continue;
        BOOL active = self.movingVertex == i+1 ||
            (rseVertexBound(self) && self.picked == mark && self.chosenVertex.index == i);
        CGContextSetFillColorWithColor(c,(active ? NSColor.systemOrangeColor : NSColor.systemTealColor).CGColor);
        CGRect dot = rseDab(p,(active ? 10 : 8)*unit);
        CGContextFillEllipseInRect(c,dot);
        CGContextStrokeEllipseInRect(c,dot);
    }
    CGContextRestoreGState(c);
}
- (void)drawRect:(NSRect)dirty {
    [[NSColor colorWithWhite:.09 alpha:1] setFill];
    NSRectFill(dirty);
    NSRect b = self.frameForImage;
    if (NSIsEmptyRect(b)) return;
    CGContextRef c = NSGraphicsContext.currentContext.CGContext;
    CGContextClipToRect(c,self.viewport);
    CGContextSaveGState(c);
    CGContextClipToRect(c, b);
    CGContextTranslateCTM(c, b.origin.x, b.origin.y);
    CGContextScaleCTM(c, self.scale, self.scale);
    NSArray *visible = self.preview ? rseReplacing(self.marks,self.picks,self.preview) : self.marks;
    if (self.eraseJob.preview && !self.eraseJob.failed) visible = self.eraseJob.preview;
    if (!visible) visible = self.marks;
    RSShape *review = self.lasso && !self.regionDragging && self.shapeDraft.lasso ? self.shapeDraft : nil;
    CGRect previewCrop = review ? review.crop : (self.selecting || self.shapeDraft ? CGRectZero : self.selection);
    rsePreparePen(self.draft);
    rseDraw(c,(__bridge CGImageRef)self.source,visible,self.draft,
            previewCrop,self.watermarkRow ? self.watermarkRow.displayStamp : self.watermark,review ?: self.shape,YES);
    RSShape *shape = self.selecting ? nil : (self.shapeDraft ?: self.shape);
    if (shape) {
        // Nonzero winding matches Rust's polygon coverage. Clear the selected
        // path only from a temporary shade layer, never from source pixels.
        CGFloat unit = 1/self.scale;
        BOOL tracing = self.lasso && self.regionDragging;
        BOOL showHost = self.lasso && (tracing ? self.lasso.count < 3 : !shape.lasso);
        CGPathRef outline = tracing ? self.lasso.path : shape.path;
        CGContextBeginTransparencyLayer(c,NULL);
        CGContextSetRGBFillColor(c,0,0,0,.52);
        CGContextFillRect(c,self.full);
        CGContextSetBlendMode(c,kCGBlendModeClear);
        if (showHost) CGContextAddRect(c,self.lasso.host);
        else CGContextAddPath(c,outline);
        CGContextFillPath(c);
        CGContextEndTransparencyLayer(c);
        CGContextSetLineWidth(c,unit*1.5);
        CGContextSetStrokeColorWithColor(c,NSColor.systemTealColor.CGColor);
        if (showHost) CGContextAddRect(c,self.lasso.host);
        CGContextAddPath(c,outline);
        CGContextStrokePath(c);
        if (tracing) [self.lasso drawClosure:c unit:unit];
        if (!self.lasso && self.shapeDraft && shape.info.polygon && shape.info.count) {
            CGPoint first = CGPathGetCurrentPoint(shape.path);
            CGContextSetFillColorWithColor(c,NSColor.whiteColor.CGColor);
            CGContextFillEllipseInRect(c,CGRectMake(first.x-3*unit,first.y-3*unit,6*unit,6*unit));
        }
        if (self.regionDragging && !self.lasso) {
            NSColor *colour = self.subtract ? NSColor.systemRedColor : NSColor.systemGreenColor;
            CGContextSetStrokeColorWithColor(c,colour.CGColor);
            CGContextStrokeRect(c,self.regionPreview);
        }
    }
    // Keep the protected image and marks underneath the preview. The
    // shared compositor supplies only the decorative edge tiles, never
    // another copy of the original screenshot. Grips stay above them.
    NSRect s = self.screenSelection;
    RSFStyle finish = !shape && !self.selecting && !NSIsEmptyRect(s) ? self.shownFinishStyle : (RSFStyle){0};
    BOOL framed = NO;
    if (rsfEnabled(finish)) {
        CGContextRestoreGState(c);
        CGFloat radius = MIN(finish.radius*self.scale,MIN(NSWidth(s),NSHeight(s))/2);
        NSBezierPath *shade = [NSBezierPath bezierPathWithRect:b];
        shade.windingRule = NSWindingRuleEvenOdd;
        [shade appendBezierPath:[NSBezierPath bezierPathWithRoundedRect:s xRadius:radius yRadius:radius]];
        [[NSColor colorWithWhite:0 alpha:.42] setFill];
        [shade fill];
        if (!self.finishEdges) self.finishEdges = [RSFEdgeCache new];
        framed = [self.finishEdges draw:c style:finish crop:self.selection screen:s] && finish.thickness;
        CGContextSaveGState(c);
        CGContextClipToRect(c,b);
        CGContextTranslateCTM(c,b.origin.x,b.origin.y);
        CGContextScaleCTM(c,self.scale,self.scale);
    } else self.finishEdges = nil;
    // Selection chrome belongs only to the view. Exports render the marks directly.
    if ([self.textPress current:self] && NSEqualRects(self.textPress.frame,b))
        [self.textPress drawIn:c unit:1/self.scale];
    if (self.draft.tool == RSEPolyline) [self drawVertices:self.draft context:c];
    NSArray *shown = self.marquee.selected ? nil : (self.preview ?: self.picks);
    BOOL groupedFrame = shown.count > 1 && self.tool == RSEEdit &&
        rseResizeAllowed(shown,self.marks,self.selection,self.shape);
    for (RSEMark *mark in shown) {
        if (groupedFrame) break;
        CGFloat unit = 1/self.scale;
        CGContextSaveGState(c);
        CGContextSetLineDash(c,0,NULL,0);
        CGContextSetLineWidth(c,unit);
        CGContextSetRGBStrokeColor(c,108./255,159./255,252./255,1);
        RSEGripLayout layout = rseGripLayout(@[mark]);
        if (mark.rotation) {
            CGContextConcatCTM(c,rsePlacement(mark));
            CGContextStrokeRect(c,layout.oriented ? layout.local : rseLocalInkBounds(mark));
        } else CGContextStrokeRect(c,CGRectIsEmpty(layout.box) ? rseInkBounds(mark) : layout.box);
        CGContextRestoreGState(c);
        if (mark.tool == RSEPolyline && self.picks.count == 1) [self drawVertices:mark context:c];
        if ([self showBendHandle:mark]) {
            CGPoint p = rseArrowHandle(mark);
            CGRect handle = CGRectMake(p.x-5*unit,p.y-5*unit,10*unit,10*unit);
            CGContextSetLineDash(c,0,NULL,0);
            CGContextSetFillColorWithColor(c,NSColor.systemTealColor.CGColor);
            CGContextSetStrokeColorWithColor(c,NSColor.whiteColor.CGColor);
            CGContextFillEllipseInRect(c,handle);
            CGContextStrokeEllipseInRect(c,handle);
        }
    }
    if (self.marquee.selected) rseDrawMarquee(c,self.marquee,1/self.scale);
    else {
        [self drawResizeGrips:c marks:shown];
        rseDrawTurnControl(c,self,shown);
    }
    if (self.erasePointerVisible && self.eraseTracking) [self drawEraserCursor:c];
    CGContextRestoreGState(c);
    if (shape) return;
    if (!rsfEnabled(finish)) {
        NSBezierPath *outside = [NSBezierPath bezierPathWithRect:b];
        outside.windingRule = NSWindingRuleEvenOdd;
        if (!NSIsEmptyRect(s)) [outside appendBezierPathWithRect:s];
        [[NSColor colorWithWhite:0 alpha:.42] setFill];
        [outside fill];
    }
    if (NSIsEmptyRect(s)) return;
    [NSColor.systemTealColor setStroke];
    if (!framed) {
        CGFloat radius = MIN(finish.radius*self.scale,MIN(NSWidth(s),NSHeight(s))/2);
        [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(s,-.5,-.5) xRadius:radius yRadius:radius] stroke];
    }
    if (self.tool == RSESelect || (self.overlay && self.tool == RSEEdit && !self.picks.count)) {
        for (int y=0; y<3; ++y) for (int x=0; x<3; ++x) {
            if ((x == 1 && y == 1) || (x == 1 && NSWidth(s) < 18) || (y == 1 && NSHeight(s) < 18)) continue;
            NSRect grip = NSMakeRect(NSMinX(s)+x*NSWidth(s)/2-3,NSMinY(s)+y*NSHeight(s)/2-3,6,6);
            [NSColor.whiteColor setFill];
            NSRectFill(grip);
            [NSBezierPath strokeRect:grip];
        }
    }
}

- (void)applyChange:(RSEChange *)change forward:(BOOL)forward {
    self.copiedOutput = nil;
    ++self.editRevision;
    if (change.finishChange) {
        self.finishStyle = forward ? change.nextFinish : change.oldFinish;
        self.finishLook = forward ? change.nextLook : change.oldLook;
        return;
    }
    if (change.oldWatermark || change.nextWatermark) {
        self.watermark = forward ? change.nextWatermark : change.oldWatermark;
        return;
    }
    if (change.selectionChange) {
        self.picks = nil;
        self.copiedMarks = nil;
        self.groupScope = nil;
        self.shape = forward ? change.nextShape : change.oldShape;
        self.selection = forward ? change.nextCrop : change.oldCrop;
        if (self.shape && (self.tool == RSESelect || rseFillTool(self.tool))) self.tool = RSEEdit;
        if (NSIsEmptyRect(self.selection)) self.tool = RSESelect;
        [self.window invalidateCursorRectsForView:self];
        return;
    }
    self.marks = forward ? change.after : change.before;
    if (!forward && change.clearedScope.count && self.tool == RSEEdit)
        self.groupScope = change.clearedScope;
    rseRepairGroupScope(self);
    self.picks = self.tool == RSEEdit ? rseGroupSelection(self,forward ? change.nextPicks : change.oldPicks) : nil;
    if (!rseTextSelectionSafe(self.picks,self.marks)) self.picks = nil;
    if (self.copiedMarks && !rseCanTransfer(self.copiedMarks,self.marks)) self.copiedMarks = nil;
}
- (void)recordChange:(RSEChange *)change {
    [self applyChange:change forward:YES];
    if (self.history.count == 256) [self.history removeObjectAtIndex:0];
    [self.history addObject:change];
    [self.undone removeAllObjects];
    if (change.oldWatermark || change.nextWatermark) {
        // Each watermark transition shares its predecessor with history.
        // Charge each retained stamp once, then retire a contiguous prefix.
        NSUInteger used = self.watermark.bytes;
        for (NSUInteger i=self.history.count; i>0; --i) {
            used += self.history[i-1].oldWatermark.bytes;
            if (used <= rseLimit) continue;
            [self.history removeObjectsInRange:NSMakeRange(0,i)];
            break;
        }
    }
    [self refresh];
}
- (void)commitFinish:(RSFStyle)style {
    [self commitFinish:style look:rustshot_finish_slot(0,style)];
}
- (void)commitFinish:(RSFStyle)style look:(uint32_t)look {
    if (look >= RSFCount || (rsfEqual(style,self.finishStyle) && look == self.finishLook)) return;
    RSEChange *change = [RSEChange new];
    change.finishChange = YES;
    change.oldFinish = self.finishStyle;
    change.oldLook = self.finishLook;
    change.nextLook = look;
    change.nextFinish = look ? style : (RSFStyle){0};
    [self recordChange:change];
}
- (void)editFinish {
    NSWindow *parent = self.window;
    if (!parent || parent.attachedSheet || self.draft || self.selecting || self.editingDrag ||
        self.working || self.shapeDraft || parent.contentView != self) return;
    CGRect crop = self.selection;
    id source = self.source;
    RSShape *shape = self.shape;
    NSArray *marks = self.marks;
    RSWatermark *watermark = self.watermark;
    RSFStyle previous = self.finishStyle;
    uint32_t previousLook = self.finishLook;
    RSFFinishPanel *panel = [[RSFFinishPanel alloc] initWithHeight:NSHeight(parent.screen.visibleFrame)-100
        initial:previous];
    if (!panel) return;
    if (previousLook && previousLook < RSFCount) [panel selectLook:previousLook style:previous];
    panel.renderSource = ^id{
        return rseRenderSelection((__bridge CGImageRef)source,crop,marks,shape,watermark);
    };
    [parent beginSheet:panel.window completionHandler:^(NSModalResponse response) {
        [panel discardPreview];
        if (response != NSModalResponseOK || self.window != parent || parent.contentView != self ||
            self.source != source || self.marks != marks || self.watermark != watermark ||
            self.shape != shape || !CGRectEqualToRect(crop,self.selection) ||
            previousLook != self.finishLook || !rsfEqual(previous,self.finishStyle)) return;
        [self commitFinish:panel.style look:panel.selectedLook];
        [panel rememberLooks];
    }];
    [panel requestPreview];
}
- (void)commitWatermark:(RSWatermark *)next {
    if (self.watermark == next) return;
    RSEChange *change = [RSEChange new];
    change.oldWatermark = self.watermark;
    change.nextWatermark = next;
    [self recordChange:change];
}
- (void)editWatermark {
    NSWindow *parent = self.window;
    if (!parent || parent.contentView != self || !self.canArrangeTools || self.rendering ||
        self.pinAccess.revoked || NSIsEmptyRect(self.selection)) return;
    NSUInteger revision = self.editRevision;
    CGRect crop = self.selection;
    id source = self.source;
    RSShape *shape = self.shape;
    NSArray *marks = self.marks;
    RSWatermark *initial = self.watermark;
    BOOL opened = rswEdit(parent,crop.size,initial,^(CGContextRef ctx, RSWatermark *draft) {
        CGContextTranslateCTM(ctx,-crop.origin.x,-crop.origin.y);
        if (shape) {
            CGContextAddPath(ctx,shape.path);
            CGContextClip(ctx);
        }
        rseDraw(ctx,(__bridge CGImageRef)source,marks,nil,crop,draft,shape,NO);
    }, ^(BOOL applied, RSWatermark *result) {
        if (!applied || self.window != parent || parent.contentView != self || self.pinAccess.revoked ||
            self.editRevision != revision || self.source != source || self.watermark != initial ||
            self.marks != marks || self.shape != shape || !CGRectEqualToRect(self.selection,crop)) return;
        if (result.logo && self.tool == RSEWatermark) self.tool = RSEEdit;
        [self commitWatermark:result];
    });
    if (!opened) self.hint.stringValue = rseBarText(@"请先完成另一项水印操作",@"Finish the other watermark action first.");
}
- (NSString *)checkEffects:(NSArray<RSEMark *> *)marks {
    NSUInteger lights = 0, lenses = 0;
    CGFloat pixels = 0;
    for (RSEMark *m in marks) {
        if (m.tool != RSESpotlight && m.tool != RSELens) continue;
        CGRect box = rseFrame(m);
        if (box.size.width < 8 || box.size.height < 8) return rseBarText(@"请框选至少 8 × 8 像素的区域",
            @"Select an area of at least 8 × 8 pixels.");
        if (m.tool == RSESpotlight) {
            if (++lights > RSELightLimit) return rseBarText(@"最多添加 64 处聚光灯",@"You can add up to 64 spotlights.");
            continue;
        }
        pixels += box.size.width*box.size.height;
        if (++lenses > RSELensLimit || pixels > 40000000)
            return rseBarText(@"最多 16 个放大框，总计不超过 4000 万像素",@"Use up to 16 magnifiers totaling at most 40 megapixels.");
        // A new mask is always allowed to suppress a pre-existing lens.
        // Refuse a new or moved lens that would already be suppressed.
        if (![self.marks containsObject:m] && !rseLensSafe(m,self.selection,self.shape,marks,nil))
            return rseBarText(@"请把放大框完整放在选区内，并避开遮盖、打码、模糊、局部填充和孔洞",
                @"Keep the magnifier inside the selection and clear of covers, mosaics, blurs, fills and cutouts.");
    }
    return nil;
}
- (void)updateMarks:(NSArray<RSEMark *> *)marks picks:(NSArray<RSEMark *> *)picks {
    [self updateMarks:marks picks:picks wheel:nil];
}
- (void)updateMarks:(NSArray<RSEMark *> *)marks picks:(NSArray<RSEMark *> *)picks wheel:(RSEWheelBurst *)wheel {
    [self updateMarks:marks picks:picks wheel:wheel clearedScope:nil];
}
- (void)updateMarks:(NSArray<RSEMark *> *)marks picks:(NSArray<RSEMark *> *)picks
              wheel:(RSEWheelBurst *)wheel clearedScope:(NSArray<NSNumber *> *)scope {
    if (!marks || [marks isEqualToArray:self.marks]) return;
    if (!rseGroupedPositions(self,picks)) {
        [self refresh];
        self.hint.stringValue = rseBarText(@"组合内的标注需要完整位于选区内并避开保护区域",
            @"Keep grouped annotations inside the selection and clear of protected areas.");
        return;
    }
    if (marks.count > 256) { self.hint.stringValue = rseBarText(@"标注最多 256 项，请减少复制数量",
        @"The limit is 256 annotations. Copy fewer items."); return; }
    NSString *error = [self checkEffects:marks];
    if (error) { [self refresh]; self.hint.stringValue = error; return; }
    RSEChange *previous = wheel.change;
    if (previous && previous == self.history.lastObject && previous.after == self.marks &&
        (previous.nextPicks == self.picks || [previous.nextPicks isEqualToArray:self.picks]) && !self.undone.count) {
        previous.after = marks;
        previous.nextPicks = picks;
        [self applyChange:previous forward:YES];
        [self refresh];
        return;
    }
    RSEChange *change = [RSEChange new];
    change.before = self.marks;
    change.after = marks;
    change.oldPicks = self.picks;
    change.nextPicks = picks;
    change.clearedScope = scope;
    wheel.change = change;
    [self recordChange:change];
}
- (void)replacePicks:(NSArray<RSEMark *> *)next {
    [self updateMarks:rseReplacing(self.marks,self.picks,next) picks:next];
}
#import "macos_editor_blend.h"

- (BOOL)canChooseFigure {
    return !self.working && !self.saving && !self.scrolling && !self.editingDrag && !self.selecting &&
        !self.shapeDraft && (!self.draft || self.draft.tool == RSEPolyline) &&
        !self.window.attachedSheet && !NSIsEmptyRect(self.selection);
}
- (BOOL)smoothDefault:(RSETool)tool {
    NSNumber *value = [self.toolPresets style:tool][@"smooth"];
    return value ? value.boolValue : tool == RSEPen;
}
- (BOOL)hasSmoothTarget {
    if (!self.picks.count) return rseSmoothTool(self.tool);
    for (RSEMark *m in self.picks)
        if (!rseSmoothTool(m.tool) || !m.path.count) return NO;
    return YES;
}
- (BOOL)canSmooth {
    if (!self.hasSmoothTarget || !self.canChooseFigure || self.pinAccess.revoked || self.smartPass ||
        self.eraseJob || self.stitchJob || self.marquee || self.rendering) return NO;
    if (!self.picks.count) return !self.draft || self.draft.tool == self.tool;
    for (RSEMark *m in self.picks)
        if (m.cut || [self.marks indexOfObjectIdenticalTo:m] == NSNotFound) return NO;
    return !self.draft && rseGroupSafe(self,self.picks);
}
- (NSControlStateValue)smoothState {
    BOOL on = self.picks.count ? self.picks.firstObject.smooth :
        self.draft ? self.draft.smooth : [self smoothDefault:self.tool];
    for (RSEMark *m in self.picks) if (on != m.smooth) return NSControlStateValueMixed;
    return on ? NSControlStateValueOn : NSControlStateValueOff;
}
- (void)toggleSmooth {
    if (!self.canSmooth) return;
    BOOL on = self.smoothState != NSControlStateValueOn;
    if (!self.picks.count) {
        [self rememberParameters:@{@"smooth":@((int)on)}];
        self.draft.smooth = on;
        [self refresh];
        return;
    }
    NSMutableArray<RSEMark *> *next = [NSMutableArray arrayWithCapacity:self.picks.count];
    for (RSEMark *m in self.picks) {
        if (m.smooth == on) { [next addObject:m]; continue; }
        RSEMark *copy = [m copy];
        copy.smooth = on;
        rsePreparePen(copy);
        [next addObject:copy];
    }
    // A cubic may extend beyond the original vertices. Check the resulting
    // bounds as well as the originals before replacing the selection.
    if (rseGroupSafe(self,next)) [self replacePicks:next];
    else self.hint.stringValue = rseBarText(@"平滑后的笔迹会超出选区或碰到保护区域，已保留原样。",
        @"The new stroke would leave the selection or touch a protected area. Nothing changed.");
}
- (BOOL)hasHighlightRadius {
    if (self.draft || self.shapeDraft) return NO;
    if (!self.picks.count) return self.tool == RSEHighlightBox;
    for (RSEMark *m in self.picks) if (m.tool == RSEHighlightBox) return YES;
    return NO;
}
- (BOOL)hasCornerTarget {
    if (self.draft || self.shapeDraft) return NO;
    if (!self.picks.count) return self.tool == RSEBox;
    for (RSEMark *m in self.picks) if (m.tool == RSEBox) return YES;
    return NO;
}
- (BOOL)canEditCorners {
    if ((!self.hasCornerTarget && !self.hasHighlightRadius) || !self.canChooseFigure || self.pinAccess.revoked || self.smartPass ||
        self.eraseJob || self.stitchJob || self.marquee || self.rendering) return NO;
    return !self.picks.count || rseResizeAllowed(self.picks,self.marks,self.selection,self.shape);
}
- (RSECornerForm *)cornerForm {
    if (!self.hasCornerTarget || !self.canEditCorners) return nil;
    RSEBoxCorners model = self.boxCorners;
    uint32_t mixed = 0;
    NSUInteger count = 0;
    CGFloat limit = 50;
    for (RSEMark *m in self.picks) {
        if (m.tool != RSEBox) continue;
        RSEBoxCorners c = m.corners;
        if (!rseValidCorners(c)) return nil;
        if (!count++) model = c;
        if (c.independent) model.independent = 1;
        for (int i=0;i<4;i++) {
            limit = MAX(limit,c.values[i]);
            if (model.values[i] != c.values[i]) mixed |= 1u<<i;
        }
    }
    return [[RSECornerForm alloc] initWithCorners:model mixed:mixed limit:limit count:count];
}
- (BOOL (^)(RSECornerForm *))cornerCommit {
    NSArray *marks = self.marks, *picks = self.picks;
    RSETool tool = self.tool;
    NSRect crop = self.selection;
    RSShape *shape = self.shape;
    NSUInteger revision = self.editRevision;
    id source = self.source;
    RSEBoxCorners original = self.boxCorners;
    return ^BOOL(RSECornerForm *form) {
        if (!self.canEditCorners || self.marks != marks || self.picks != picks || self.tool != tool ||
            self.source != source || self.shape != shape || !NSEqualRects(self.selection,crop) ||
            self.editRevision != revision || !rseSameCorners(self.boxCorners,original) || ![form updateDraft])
            return NO;
        RSEBoxCorners change = form.change;
        if (!picks.count) {
            RSEBoxCorners style = original;
            if (!rustshot_corner_apply(&style,&change,form.mask,50)) return NO;
            if (!rseSameCorners(style,original)) {
                NSDictionary *profile = rsepCornerFields(style);
                [self rememberParameters:profile];
                self.boxCorners = rsepCorners(profile);
                [self refresh];
            }
            return YES;
        }
        NSMutableArray<RSEMark *> *next = [picks mutableCopy];
        for (NSUInteger i=0; i<next.count; i++) {
            RSEMark *m = next[i];
            if (m.tool != RSEBox) continue;
            RSEBoxCorners c = m.corners;
            if (!rustshot_corner_apply(&c,&change,form.mask,form.limit)) return NO;
            if (rseSameCorners(c,m.corners)) continue;
            RSEMark *copy = [m copy];
            copy.corners = c;
            next[i] = copy;
        }
        if ([next isEqualToArray:picks]) return YES;
        if (!rseResizeAllowed(next,marks,crop,shape)) return NO;
        [self replacePicks:next];
        return self.marks != marks;
    };
}
- (void)editCorners {
    NSWindow *owner = self.window;
    if (!owner || owner.contentView != self || owner.attachedSheet) return;
    RSECornerForm *form = self.cornerForm;
    if (!form) return;
    NSPanel *sheet = [[NSPanel alloc] initWithContentRect:form.frame styleMask:NSWindowStyleMaskTitled
        backing:NSBackingStoreBuffered defer:NO];
    sheet.releasedWhenClosed = NO;
    sheet.title = form.title;
    sheet.contentView = form;
    BOOL (^commit)(RSECornerForm *) = self.cornerCommit;
    [owner beginSheet:sheet completionHandler:^(NSModalResponse result) {
        if (self.window != owner || owner.contentView != self || !owner.visible) return;
        [owner makeFirstResponder:self];
        if (result == NSModalResponseOK && !commit(form))
            self.hint.stringValue = rseBarText(@"编辑状态已改变，圆角未应用",
                                               @"Editing state changed. Corners were not applied.");
    }];
    [sheet makeFirstResponder:form.value];
    [form.value selectText:nil];
}
- (void)chooseFigure:(NSMenuItem *)item {
    if (!item.enabled || !self.canChooseFigure) return;
    if (self.draft || self.picks.count) {
        if (item.representedObject != (self.draft ?: (id)self.picks)) return;
    } else if (![item.representedObject isEqual:@(self.tool)]) return;
    NSInteger action = item.tag;
    if (rseFigure(action)) {
        if (!self.draft) [self invoke:action];
        return;
    }
    if (action == RSEFinishLine || action == RSECancelLine) {
        [self finishPolyline:action == RSEFinishLine];
        return;
    }
    if (action == RSEBoxRadius) { [self editCorners]; return; }
    if (action == RSEUniformRadius && self.hasHighlightRadius) { [self editParameterFor:RSEWheelRadius]; return; }
    if (action != RSEOutline && action != RSEFilled) return;
    BOOL fill = action == RSEFilled;
    if (!self.picks.count) {
        self.figureFilled = fill;
        [self rememberParameters:@{@"filled":@((int)fill)}];
        if (self.draft) self.draft.filled = fill;
        [self refresh];
        return;
    }
    NSMutableArray<RSEMark *> *next = [self.picks mutableCopy];
    for (NSUInteger i=0; i<next.count; i++) {
        RSEMark *m = next[i];
        if (!rseFillable(m) || m.filled == fill) continue;
        RSEMark *copy = [m copy];
        copy.filled = fill;
        next[i] = copy;
    }
    [self replacePicks:next];
}
- (NSMenu *)figureMenu {
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    id owner = self.draft ?: (self.picks.count ? (id)self.picks : @(self.tool));
    NSMenuItem *(^add)(NSString *,NSInteger) = ^NSMenuItem *(NSString *title, NSInteger tag) {
        NSMenuItem *item = [menu addItemWithTitle:title action:@selector(chooseFigure:) keyEquivalent:@""];
        item.tag = tag;
        item.target = self;
        item.representedObject = owner;
        item.enabled = self.canChooseFigure;
        return item;
    };
    if (self.draft.tool == RSEPolyline) {
        NSMenuItem *finish = add(rseBarText(@"完成折线  ↩",@"Finish Polyline  ↩"),RSEFinishLine);
        finish.enabled &= self.draft.path.count >= (self.draft.filled ? 2 : 1);
        add(rseBarText(@"取消折线  Esc",@"Cancel Polyline  Esc"),RSECancelLine);
    } else {
        for (NSNumber *choice in @[@(RSEBox),@(RSEOval),@(RSETriangle),@(RSEDiamond),
                                   @(RSEStar),@(RSEHighlightBox),@(RSEPolyline)]) {
            RSETool tool = choice.integerValue;
            NSMenuItem *item = add(rseFigureName(tool),tool);
            if (self.tool == tool) item.state = NSControlStateValueOn;
        }
    }
    [menu addItem:NSMenuItem.separatorItem];
    NSUInteger count = 0, filled = 0;
    if (self.picks.count) {
        for (RSEMark *mark in self.picks) if (rseFillable(mark)) { count++; filled += mark.filled; }
    } else if (self.tool != RSEHighlightBox) {
        count = 1;
        filled = self.draft ? self.draft.filled : self.figureFilled;
    }
    NSMenuItem *outline = add(rseBarText(@"空心形状 / 开放折线",@"Outline Shapes / Open Polylines"),RSEOutline);
    NSMenuItem *fill = add(rseBarText(@"填充形状 / 闭合折线",@"Fill Shapes / Close Polylines"),RSEFilled);
    if (self.hasHighlightRadius)
        add(rseBarText(@"统一圆角…",@"Corner Radius…"),RSEUniformRadius).enabled = self.canEditCorners;
    if (self.hasCornerTarget)
        add(rseBarText(@"矩形圆角…",@"Rectangle Corners…"),RSEBoxRadius).enabled = self.canEditCorners;
    if (!count) outline.enabled = fill.enabled = NO;
    else if (filled && filled != count) outline.state = fill.state = NSControlStateValueMixed;
    else if (filled) fill.state = NSControlStateValueOn;
    else outline.state = NSControlStateValueOn;
    return menu;
}
- (BOOL)canStyleLines {
    if (!self.canChooseFigure || self.pinAccess.revoked || self.smartPass || self.eraseJob ||
        self.stitchJob || self.marquee || self.rendering) return NO;
    if (self.draft) return self.tool == RSEPolyline && !self.picks.count;
    if (!self.picks.count) return rseDashTool(self.tool);
    if (self.tool != RSEEdit) return NO;
    for (RSEMark *m in self.picks) if (rseDashTool(m.tool)) return YES;
    return NO;
}
- (BOOL)canStyleArrows {
    if (!self.canStyleLines || self.draft) return NO;
    if (!self.picks.count) return rseArrowTool(self.tool);
    for (RSEMark *m in self.picks) if (rseArrowTool(m.tool)) return YES;
    return NO;
}
- (void)chooseArrow:(NSMenuItem *)item {
    NSInteger action = item.tag;
    BOOL stroke = action == RSEASolid || action == RSEADashed;
    if (!item.enabled || action < RSEAClassic || action > RSEAStraighten ||
        !(stroke ? self.canStyleLines : self.canStyleArrows)) return;
    // A popup belongs to its original draft, selection or tool defaults.
    if (self.draft || self.picks.count) {
        if (item.representedObject != (self.draft ?: (id)self.picks)) return;
    } else if (![item.representedObject isEqual:@(self.tool)]) return;
    if (!self.picks.count) {
        if (action == RSEAStraighten) return;
        if (action <= RSEADart) {
            self.tool = action == RSEALine ? RSELine : RSEArrow;
            if (self.tool == RSEArrow) self.arrowKind = action;
            if (action == RSEADart) self.dashed = NO;
            [self.window invalidateCursorRectsForView:self];
        } else {
            if (self.tool == RSEArrow && self.arrowKind == RSEADart) return;
            self.dashed = action == RSEADashed;
            self.draft.dashed = self.dashed;
        }
        if (self.tool == RSEArrow)
            [self rememberParameters:@{@"arrow":@(self.arrowKind),@"dashed":@((int)self.dashed)}];
        else if (stroke)
            [self rememberParameters:@{@"dashed":@((int)self.dashed)}];
        [self refresh];
        return;
    }
    // Changing arrowheads must leave other strokes in a mixed selection
    // alone. One command replaces only modified marks and undoes them together.
    NSMutableArray<RSEMark *> *next = [self.picks mutableCopy];
    for (NSUInteger i=0; i<next.count; ++i) {
        RSEMark *m = self.picks[i];
        if (stroke) {
            if (!rseDashTool(m.tool) || (m.tool == RSEArrow && m.arrowKind == RSEADart) ||
                m.dashed == (action == RSEADashed)) continue;
            RSEMark *copy = [m copy];
            copy.dashed = action == RSEADashed;
            next[i] = copy;
            continue;
        }
        if (!rseArrowTool(m.tool)) continue;
        RSEMark *copy = [m copy];
        if (action == RSEAStraighten) copy.bend = CGPointZero;
        else if (action <= RSEADart) {
            copy.tool = action == RSEALine ? RSELine : RSEArrow;
            copy.arrowKind = action;
            if (action == RSEADart) copy.dashed = NO;
        }
        if (rseKind(copy) != rseKind(m) || copy.dashed != m.dashed || !CGPointEqualToPoint(copy.bend,m.bend))
            next[i] = copy;
    }
    [self replacePicks:next];
}
- (NSMenu *)arrowMenu {
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    NSUInteger counts[RSEAStraighten+1] = {0};
    NSUInteger total = 0, arrows = 0;
    for (RSEMark *m in self.picks) {
        if (!rseDashTool(m.tool)) continue;
        total++;
        counts[m.dashed ? RSEADashed : RSEASolid]++;
        if (!rseArrowTool(m.tool)) continue;
        arrows++;
        counts[rseKind(m)]++;
        if (!CGPointEqualToPoint(m.bend,CGPointZero)) counts[RSEAStraighten]++;
    }
    if (!self.picks.count && rseDashTool(self.tool)) {
        total = 1;
        BOOL dashed = self.draft ? self.draft.dashed : self.dashed;
        counts[dashed ? RSEADashed : RSEASolid]++;
        if (rseArrowTool(self.tool)) {
            arrows = 1;
            counts[self.tool == RSELine ? RSEALine : self.arrowKind]++;
        }
    }
    NSArray *names = @[
        rseBarText(@"原版箭头（默认）",@"Original Arrow (Default)"),
        rseBarText(@"线段（无箭头）",@"Line (No Arrowhead)"),
        rseBarText(@"单箭头",@"Single Arrow"),
        rseBarText(@"双箭头",@"Double Arrow"),
        rseBarText(@"实心箭头",@"Filled Arrow"),
        rseBarText(@"实心双箭头",@"Filled Double Arrow"),
        rseBarText(@"尖尾箭头",@"Tapered Arrow"),
        rseBarText(@"实线",@"Solid Line"),
        rseBarText(@"虚线",@"Dashed Line"),
        rseBarText(@"恢复直线",@"Straighten")
    ];
    id owner = self.draft ?: (self.picks.count ? (id)self.picks : @(self.tool));
    BOOL canStyle = self.canStyleLines, canSetEnds = self.canStyleArrows;
    for (NSInteger i=0; i<=RSEAStraighten; ++i) {
        BOOL stroke = i == RSEASolid || i == RSEADashed;
        if (!stroke && !arrows) continue;
        if (arrows && (i == RSEASolid || i == RSEAStraighten)) [menu addItem:NSMenuItem.separatorItem];
        NSMenuItem *item = [menu addItemWithTitle:names[i] action:@selector(chooseArrow:) keyEquivalent:@""];
        item.target = self;
        item.tag = i;
        item.representedObject = owner;
        item.enabled = stroke ? canStyle : canSetEnds;
        if (i == RSEAStraighten) item.enabled &= counts[i] > 0;
        else if (counts[i]) item.state = counts[i] == (stroke ? total : arrows) ?
            NSControlStateValueOn : NSControlStateValueMixed;
        if (i == RSEADashed && counts[RSEADart]) {
            // A tapered arrow is always solid. Only other solid strokes can change.
            item.enabled &= counts[RSEASolid] > counts[RSEADart];
            item.title = rseBarText(@"虚线（尖尾除外）",@"Dashed Line (Except Tapered Arrows)");
        }
    }
    return menu;
}
#import "macos_editor_spotlight.h"

- (void)chooseLevel:(NSMenuItem *)sender {
    RSETool tool = self.effectTool;
    if (tool == RSESelect || tool != [sender.representedObject integerValue] || self.draft || self.working ||
        self.editingDrag || self.selecting || self.shapeDraft || self.window.attachedSheet) return;
    NSUInteger level = sender.tag;
    if (!rsepValidField(tool,@"level",level)) return;
    if (tool == RSESpotlight) {
        [self changeSpotlight:RSEWheelOpacity value:level steps:0 wheel:nil];
        return;
    }
    if (!self.picks.count) {
        self.lensFactor = level;
        [self rememberParameters:@{@"level":@(level)}];
    }
    NSMutableArray *next = [self.marks mutableCopy];
    NSMutableArray *picks = [self.picks mutableCopy];
    BOOL changed = NO;
    for (NSUInteger i=0; i<next.count; ++i) {
        RSEMark *m = next[i];
        if (m.tool != tool || m.level == level) continue;
        NSUInteger at = picks ? [picks indexOfObjectIdenticalTo:m] : NSNotFound;
        if (tool == RSELens && at == NSNotFound) continue;
        RSEMark *updated = [m copy];
        updated.level = level;
        next[i] = updated;
        if (at != NSNotFound) picks[at] = updated;
        changed = YES;
    }
    if (changed) [self updateMarks:next picks:picks];
    else [self refresh];
}
- (NSMenu *)effectMenu {
    RSETool tool = self.effectTool;
    if (tool == RSESelect) return nil;
    NSMenu *menu = [NSMenu new];
    NSArray *levels = tool == RSELens ? @[@2,@3,@4,@6] : @[@30,@50,@70,@85];
    CGFloat active = [self levelFor:tool];
    for (NSNumber *number in levels) {
        NSString *title = [NSString stringWithFormat:tool == RSELens ?
            rseBarText(@"放大 %@ 倍",@"Magnify %@×") :
            rseBarText(@"背景暗度 %@%%",@"Background darkness %@%%"),number];
        NSMenuItem *item = [menu addItemWithTitle:title action:@selector(chooseLevel:) keyEquivalent:@""];
        item.target = self;
        item.tag = number.integerValue;
        item.representedObject = @(tool);
        item.state = active == number.unsignedIntegerValue ? NSControlStateValueOn : NSControlStateValueOff;
    }
    return menu;
}
- (void)change:(RSEMark *)old to:(RSEMark *)next {
    if (old == next || rseProtected(old)) return;
    if (old) next.groupPath = old.groupPath;
    else if (next && self.groupScope.count && !rseProtected(next) && rseLayer(next) == 2)
        next.groupPath = self.groupScope;
    NSArray *items = next ? @[next] : nil;
    NSArray *marks = old ? rseReplacing(self.marks,@[old],items) : [self.marks arrayByAddingObject:next];
    [self updateMarks:marks picks:rseProtected(next) ? nil : items];
}
- (void)commitShape:(RSShape *)shape crop:(NSRect)crop {
    RSEChange *change = [RSEChange new];
    change.selectionChange = YES;
    change.oldShape = self.shape;
    change.oldCrop = self.selection;
    change.nextShape = shape;
    change.nextCrop = crop;
    [self recordChange:change];
}
- (void)commitRectangle:(NSRect)crop {
    if (NSIsEmptyRect(crop)) return;
    if (self.shape) {
        // Replacing a mask is one command, from the actual shape to the
        // rectangle finally drawn. Merely switching tools changes neither.
        [self commitShape:nil crop:crop];
        return;
    }
    if (NSEqualRects(self.selection,crop)) return;
    self.copiedOutput = nil;
    self.copiedMarks = nil;
    if (self.groupScope.count || self.picked.groupPath.count) self.picks = nil;
    self.groupScope = nil;
    self.selection = crop;
    if (!rseGroupedPositions(self,self.picks)) self.picks = nil;
    // Plain rectangle drags never consumed annotation undo steps. Keep
    // that behavior and invalidate only the abandoned selection branch.
    for (NSInteger i=(NSInteger)self.undone.count-1; i>=0; --i)
        if (self.undone[i].selectionChange) [self.undone removeObjectAtIndex:i];
    for (RSEChange *change in self.history.reverseObjectEnumerator) {
        if (!change.selectionChange) continue;
        if (!change.nextShape) change.nextCrop = crop;
        break;
    }
}
- (BOOL)allowsSelectionSize {
    return !self.working && !self.saving && !self.scrolling && !self.regionAction &&
        !self.shape && !self.shapeDraft && !self.draft && !self.selecting && !self.editingDrag;
}
- (void)wheelSelectionAt:(NSPoint)point delta:(CGFloat)delta precise:(BOOL)precise
                    time:(NSTimeInterval)time momentum:(BOOL)momentum {
    NSRect crop = self.selection;
    if (momentum || !isfinite(delta) || !isfinite(time) || !self.overlay || !self.source ||
        !self.allowsSelectionSize || !self.canArrangeTools || self.captureBar.moving || self.captureBar.flyout ||
        self.automatic || self.rendering || self.groupScope.count || self.picks.count ||
        (self.tool != RSESelect && self.tool != RSEEdit) || NSIsEmptyRect(crop) ||
        (self.window && (!self.window.isKeyWindow || self.window.firstResponder != self)) ||
        !NSPointInRect(point,self.frameForImage) || [self overCaptureUI:point] ||
        (!self.hint.hidden && NSPointInRect(point,self.hint.frame))) {
        self.wheelRemainder = 0;
        return;
    }
    if (!delta) return;
    // Keep fine trackpad movement separate from scrolling an image or adjusting
    // an eraser. Use the same reversal, quiet-time and per-event limits as GPUI.
    if (time < self.wheelTime || time-self.wheelTime > .45 || !NSEqualRects(self.wheelCrop,crop) ||
        self.wheelRemainder*delta < 0) self.wheelRemainder = 0;
    self.wheelTime = time;
    self.wheelCrop = crop;
    CGFloat total = self.wheelRemainder + MAX(-32.,MIN(32.,precise ? delta/14. : delta));
    int32_t steps = (int32_t)trunc(total);
    self.wheelRemainder = total-steps;
    if (!steps) return;
    RSEFrame frame = {NSMinX(crop),NSMinY(crop),NSWidth(crop),NSHeight(crop)};
    NSRect next = rseRect(rustshot_editor_wheel_crop(frame,NSWidth(self.full),NSHeight(self.full),steps));
    if (NSIsEmptyRect(next) || NSEqualRects(next,crop)) return;
    [self commitRectangle:next];
    self.wheelCrop = self.selection;
    [self refresh];
}
- (NSArray *)sizeInputContext {
    return @[self.annotationContext,
             [NSValue valueWithPointer:(__bridge const void *)self.source],
             [NSValue valueWithPointer:(__bridge const void *)self.marks],
             @(self.overlay),@(self.imageControls)];
}
- (NSString *)selectionSizeTip {
    NSRect s = NSIsEmptyRect(self.selection) ? self.full : self.selection;
    return [NSString stringWithFormat:rseBarText(@"(%.0f, %.0f) · %.0f × %.0f · 精确选区 ⌘K",
        @"(%.0f, %.0f) · %.0f × %.0f · Edit position and size ⌘K"),NSMinX(s),NSMinY(s),NSWidth(s),NSHeight(s)];
}
- (void)applySizeInput:(NSRect)crop context:(NSArray *)context {
    if (!self.source || !self.allowsSelectionSize || !self.canUseViewCommands ||
        ![context isEqual:self.sizeInputContext] || NSIsEmptyRect(crop) ||
        !NSContainsRect(self.full,crop) || NSEqualRects(crop,self.selection)) return;
    // Do not reset the drawing tool or turn a crop into an annotation edit.
    // commitRectangle already retires stale group scopes and clipboard state.
    [self commitRectangle:crop];
    [self refresh];
}
- (void)editSelectionSize:(id)sender {
    RSEStrip *bar = self.captureBar;
    if (!self.allowsSelectionSize || !self.canUseViewCommands || self.shortcutHelp || bar.moving ||
        self.window.attachedSheet || (self.window && self.window.contentView != self)) return;
    NSInteger tag = self.overlay ? RSEBarSize : RSEBarDimensions;
    RSEBarButton *anchor = (RSEBarButton *)[self visibleCommand:tag];
    BOOL click = [sender isKindOfClass:NSButton.class];
    if (click && (sender != anchor || !anchor.enabled || anchor.hidden ||
        ![[anchor.cell representedObject] isEqual:self.sizeInputContext])) return;
    if (bar.flyout.propertyKind == RSEPopupSize) { [bar dismiss]; return; }
    [bar dismiss];
    self.finishClick = (RSEFinishClick){0};
    if (anchor && !bar.hidden && !bar.legacy && !NSIsEmptyRect(self.selection)) {
        NSPoint point = NSMakePoint(-1,-1);
        NSEvent *event = NSApp.currentEvent;
        if (click && event.window == self.window &&
            (event.type == NSEventTypeLeftMouseDown || event.type == NSEventTypeLeftMouseUp))
            point = [self convertPoint:event.locationInWindow fromView:nil];
        if ([self presentSizeInput:anchor trigger:point]) return;
    }
    // There is no visible anchor before the first crop, or when the
    // toolbar is hidden. Keep the same validated form in a sheet.
    NSWindow *owner = self.window;
    if (!owner) return;
    id source = self.source;
    NSArray *context = self.sizeInputContext;
    rustshot_edit_selection_size(owner,self.full.size,NSIsEmptyRect(self.selection) ? self.full : self.selection,
        ^(NSRect rect) {
            if (self.window == owner && owner.contentView == self && self.source == source)
                [self applySizeInput:rect context:context];
        });
}
- (void)endShapeDraft {
    self.regionDragging = NO;
    self.lasso = nil;
    self.bar.hidden = self.hint.hidden = NO;
    self.shapeDraft = nil;
    self.shapeRedo = nil;
    [self.window invalidateCursorRectsForView:self];
    [self refresh];
}
- (void)beginLassoAt:(CGPoint)point {
    if (!self.lasso || self.regionDragging || !self.shapeDraft) return;
    if (!CGRectContainsPoint(self.lasso.host,point)) {
        self.hint.stringValue = rseBarText(@"请在当前矩形内起笔，Esc 退出套索",@"Start inside the rectangle. Press Esc to exit the lasso.");
        return;
    }
    [self.lasso reset];
    [self.lasso append:point];
    self.regionDragging = YES;
    self.bar.hidden = self.hint.hidden = YES;
    self.needsDisplay = YES;
}
- (void)finishLassoStroke:(BOOL)accept {
    if (!self.lasso || !self.regionDragging) return;
    self.regionDragging = NO;
    self.bar.hidden = self.hint.hidden = NO;
    int status = 0;
    if (accept) {
        RSShape *next = [self.lasso complete:&status];
        [self.shapeRedo removeAllObjects];
        // Never leave an older result armed after a rejected redraw.
        self.shapeDraft = next ?: self.lasso.blank;
    }
    [self.lasso reset];
    [self refresh];
    if (status < 0) self.hint.stringValue = status == -2 ?
        rseBarText(@"套索轨迹过长或交叉过多，请重新勾勒较简单的轮廓",
            @"The lasso path is too long or crosses itself too often. Draw a simpler outline.") :
        rseBarText(@"请重新勾勒有面积的轮廓，宽高至少 5 像素",@"Outline an area at least 5 pixels wide and 5 pixels high.");
}
- (BOOL)finishShape {
    if (!self.shapeDraft || self.regionDragging) return NO;
    if (self.lasso) {
        RSShape *next = self.shapeDraft;
        if (!next.lasso) {
            self.hint.stringValue = rseBarText(@"请先在选区内按住拖动，勾勒需要保留的区域",
                @"Drag inside the selection to outline the area to keep.");
            return NO;
        }
        [self endShapeDraft];
        [self commitShape:next crop:next.crop];
        return YES;
    }
    if (self.shapeDraft == self.shape) { [self endShapeDraft]; return YES; }
    int status;
    RSShape *next = [RSShape step:RSComplete from:self.shapeDraft value:NSZeroRect scale:1 status:&status];
    if (!next) {
        self.hint.stringValue = self.shapeDraft.info.polygon ?
            rseBarText(@"请至少选择三个不共线的顶点，宽高至少 5 像素",
                @"Choose at least three points forming an area at least 5 px wide and 5 px high.") :
                rseBarText(@"请先拖选需要保留的区域",@"Drag to select the area to keep.");
        return NO;
    }
    [self endShapeDraft];
    [self commitShape:next crop:next.crop];
    return YES;
}
- (void)stepShape:(RSShapeStep)step value:(CGRect)value {
    int status;
    RSShape *next = [RSShape step:step from:self.shapeDraft value:value scale:1/self.scale status:&status];
    if (status == 2) { [self finishShape]; return; }
    if (next) {
        if (step == RSUndoStep) [self.shapeRedo addObject:self.shapeDraft];
        else [self.shapeRedo removeAllObjects];
        self.shapeDraft = next;
    }
    [self refresh];
    if (status < 0) self.hint.stringValue = status == -2 ?
        rseBarText(@"多边形最多 256 个顶点，请撤销或闭合",@"A polygon can have up to 256 points. Undo or close it.") :
        rseBarText(@"选区无效或超出限制，请缩小范围或撤销（最多 32 次，拼接上限 3200 万像素）",
            @"Invalid selection. Reduce the area or undo. Limit of 32 steps and 32 megapixels after stitching.");
}
- (void)beginShape:(RSETool)tool {
    if (self.lasso) {
        if (tool == RSELasso) [self finishShape];
        return;
    }
    if (tool == RSELasso) {
    if (self.shapeDraft || self.regionAction) return;
        if (self.shape) {
            self.hint.stringValue = rseBarText(@"请先重新拖出矩形，再使用套索",@"Make a new rectangular selection before using the lasso.");
            return;
        }
        int status;
        RSShape *blank = [RSShape step:RSBeginPolygon from:nil value:self.full scale:1 status:&status];
        if (!blank) { self.hint.stringValue = rseBarText(@"图片过大，无法使用套索",@"This image is too large for the lasso."); return; }
        self.lasso = [RSELassoTrace new];
        self.lasso.host = NSIsEmptyRect(self.selection) ? self.full : self.selection;
        self.lasso.blank = blank;
        self.picks = nil;
        self.shapeRedo = [NSMutableArray array];
        self.shapeDraft = blank;
        [self.window invalidateCursorRectsForView:self];
        [self refresh];
        return;
    }
    BOOL polygon = tool == RSEPolygon;
    if (self.shapeDraft && self.shapeDraft.info.polygon == polygon) { [self finishShape]; return; }
    int status;
    RSShape *previous = self.shape && !self.shape.lasso && self.shape.info.polygon == polygon ? self.shape : nil;
    RSShape *draft = previous ?: [RSShape step:polygon ? RSBeginPolygon : RSBeginRegions
        from:nil value:self.full scale:1 status:&status];
    if (!draft) { self.hint.stringValue = rseBarText(@"图片过大，无法使用此选区工具。",
        @"This image is too large for this selection tool."); return; }
    self.picks = nil;
    self.shapeRedo = [NSMutableArray array];
    self.shapeDraft = draft;
    [self.window invalidateCursorRectsForView:self];
    [self refresh];
    // The implicit full-image selection in a file is not a first region.
    if (!polygon && !self.shape && !NSIsEmptyRect(self.selection) &&
        (self.overlay || !NSEqualRects(self.selection,self.full)))
        [self stepShape:RSAddArea value:self.selection];
}

// The source and result are separate documents. In particular, unpacking
// a redacted result is never implemented by undoing a raster operation.
- (BOOL)hasResultEdits {
    return self.stitchBase && (self.history.count || self.undone.count || self.marks.count ||
        self.shape || self.watermark || !NSEqualRects(self.selection,self.full));
}
- (BOOL)matchesStitch:(RSEStitchBase *)base {
    return base && !base.cancelled && base.origin == self && self.shape && !self.shape.info.polygon &&
        base.sourceID == (uintptr_t)(__bridge void *)self.source &&
        self.shape == base.shape && self.marks == base.marks &&
        self.watermark == base.watermark && (self.watermark != nil) == base.hadWatermark &&
        rsfEqual(self.finishStyle,base.finishStyle) &&
        NSEqualRects(self.selection,self.shape.crop);
}
- (BOOL)switchCanvas:(RSECanvas *)next {
    RSEWindow *owner = (RSEWindow *)self.window;
    if (!owner || owner.contentView != self || owner.attachedSheet || !next || next == self ||
        self.working || self.selecting || self.editingDrag || self.draft || self.shapeDraft) return NO;
    if (next.stitchBase ? ![self matchesStitch:next.stitchBase] : self.stitchBase.origin != next) return NO;
    RSECanvas *previous = owner.parked;
    NSString *title = owner.title;
    @try {
        next.frame = self.frame;
        next.autoresizingMask = self.autoresizingMask;
        next.bar.hidden = next.hint.hidden = NO;
        owner.parked = self;
        owner.contentView = next;
        owner.delegate = next;
        owner.title = next.stitchBase ? rseEditorTitle(YES,NO) : (self.stitchBase.title ?: @"");
        // Both documents share the preset file. Reload the active defaults
        // while preserving this canvas's own temporary eyedropper sample.
        [next syncToolStyle];
        [next refresh];
        [next layoutSubtreeIfNeeded];
        [owner invalidateCursorRectsForView:next];
        [owner makeFirstResponder:next];
        self.copiedOutput = nil;
        self.copiedMarks = nil;
        return YES;
    } @catch (NSException *error) {
        owner.contentView = self;
        owner.delegate = self;
        owner.parked = previous;
        owner.title = title;
        [owner makeFirstResponder:self];
        return NO;
    }
}
- (void)confirmStitch:(NSString *)message button:(NSString *)button then:(dispatch_block_t)accepted {
    [self confirmCanvasAction:rseBarText(@"拼接成品",@"Stitched Image") message:message button:button then:accepted];
}
- (void)confirmCanvasAction:(NSString *)title message:(NSString *)message
                     button:(NSString *)button then:(dispatch_block_t)accepted {
    RSEWindow *owner = (RSEWindow *)self.window;
    if (!owner || owner.attachedSheet || owner.contentView != self) return;
    NSAlert *alert = [NSAlert new];
    alert.messageText = title;
    alert.informativeText = message;
    [alert addButtonWithTitle:rseBarText(@"取消",@"Cancel")];
    [alert addButtonWithTitle:button];
    [alert beginSheetModalForWindow:owner completionHandler:^(NSModalResponse response) {
        if (response == NSAlertSecondButtonReturn && self.window == owner && owner.contentView == self &&
            !self.working && !self.draft && !self.editingDrag && !self.selecting) accepted();
    }];
}
- (RSEStitchBase *)prepareStitch {
    RSEWindow *owner = (RSEWindow *)self.window;
    if (!owner || owner.contentView != self || owner.attachedSheet || self.working || self.stitchBase ||
        self.draft || self.editingDrag || self.selecting || self.shapeDraft || !self.source ||
        !self.shape || self.shape.info.polygon || !NSEqualRects(self.selection,self.shape.crop)) return nil;
    RSShapeInfo s = self.shape.info;
    // Account for the original, retained edited result, bounding bitmap,
    // packed output and one temporary piece while the Rust planner renders.
    uint64_t out = (uint64_t)s.outputWidth*s.outputHeight;
    uint64_t crop = (uint64_t)s.width*s.height;
    CGImageRef source = (__bridge CGImageRef)self.source;
    CGImageRef parked = (__bridge CGImageRef)owner.parked.source;
    uint64_t used = CGImageGetHeight(source)*CGImageGetBytesPerRow(source);
    if (parked) used += CGImageGetHeight(parked)*CGImageGetBytesPerRow(parked);
    if (!out || out > 32000000 || !crop || crop > 40000000 ||
        used + 4*(crop+out+MIN(crop,out)) > 512ULL*1024*1024) {
        self.hint.stringValue = rseBarText(@"拼接编辑所需内存过大，请缩小选区或直接输出",
            @"There isn’t enough memory to edit the stitched image. Select a smaller area or export directly.");
        return nil;
    }
    RSEStitchBase *base = [RSEStitchBase new];
    base.origin = self;
    base.sourceID = (uintptr_t)(__bridge void *)self.source;
    base.shape = self.shape;
    base.marks = self.marks;
    base.watermark = self.watermark;
    base.hadWatermark = self.watermark != nil;
    base.finishStyle = self.finishStyle;
    base.finishLook = self.finishLook;
    base.title = owner.title;
    self.stitchJob = base;
    self.working = YES;
    self.bar.hidden = self.hint.hidden = NO;
    [self refresh];
    return base;
}
- (BOOL)finishStitch:(RSEStitchBase *)base image:(id)image {
    if (!base || self.stitchJob != base) return NO;
    self.stitchJob = nil;
    self.working = NO;
    [self refresh];
    if (base.cancelled) { self.hint.stringValue = rseBarText(@"已取消拼接，原图未更改",
        @"Stitching canceled. The original is unchanged."); return NO; }
    CGImageRef pixels = (__bridge CGImageRef)image;
    if (pixels && [self matchesStitch:base] && CGImageGetWidth(pixels) == self.shape.info.outputWidth &&
        CGImageGetHeight(pixels) == self.shape.info.outputHeight) {
        @try {
            RSECanvas *result = [[[self class] alloc] initWithFrame:self.bounds];
            result.source = image;
            result.stitchBase = base;
            result.applyToPin = self.applyToPin;
            result.pinAccess = self.pinAccess;
            // Carry the setting, not a baked-in frame. A later crop or reset
            // therefore never leaves an old border inside the stitched image.
            result.finishStyle = base.finishStyle;
            result.finishLook = base.finishLook;
            result.toolPresets = self.toolPresets;
            [result configure];
            if ([self switchCanvas:result]) return YES;
        } @catch (NSException *e) {}
    }
    self.hint.stringValue = rseBarText(@"未能打开拼接成品，请确认选区后重试",
        @"Could not open the stitched image. Check the selection and try again.");
    return NO;
}
- (void)startStitch {
    RSEStitchBase *base = [self prepareStitch];
    if (!base) return;
    // Capture immutable inputs for only the lifetime of this render. The
    // result is the same premultiplied raster used for direct copy and save.
    id source = self.source;
    RSShape *shape = self.shape;
    NSArray *marks = self.marks;
    RSWatermark *watermark = self.watermark;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            id image = nil;
            @try {
                if (!base.cancelled) image = rseRenderSelection((__bridge CGImageRef)source,
                    shape.crop,marks,shape,watermark);
            } @catch (NSException *e) {}
            dispatch_async(dispatch_get_main_queue(), ^{ [base.origin finishStitch:base image:image]; });
        }
    });
}
- (void)toggleStitch {
    RSEWindow *owner = (RSEWindow *)self.window;
    if (self.stitchBase) {
        if (!self.hasResultEdits) { [self switchCanvas:owner.parked]; return; }
        [self confirmStitch:rseBarText(@"成品上的修改和遮盖不会应用到原图。原图可能显示已遮盖的内容。保持原选区和标注不变，即可继续编辑此成品。",
            @"The original may reveal content covered on the stitched image. Edits and covers stay with the stitched image. Keep the original selection and annotations unchanged to resume editing it.")
                    button:rseBarText(@"返回原图",@"Return to Original") then:^{ [self switchCanvas:owner.parked]; }];
        return;
    }
    if (!self.shape || self.shape.info.polygon) return;
    if ([self matchesStitch:owner.parked.stitchBase]) {
        [self switchCanvas:owner.parked];
    } else if (owner.parked.hasResultEdits) {
        [self confirmStitch:rseBarText(@"原图或选区已更改。重新拼接会替换上次成品并丢弃成品上未保存的修改。取消后可先在原图上撤销更改。",
            @"The original or selection changed. Stitching again replaces the previous result and discards its unsaved edits. Cancel to undo changes on the original first.")
                    button:rseBarText(@"替换成品",@"Replace Stitched Image") then:^{ [self startStitch]; }];
    } else [self startStitch];
}

- (BOOL)containsSelectedPoint:(NSPoint)point {
    return NSPointInRect(point,self.selection) && (!self.shape ||
        CGPathContainsPoint(self.shape.path,NULL,point,false));
}
#import "macos_editor_wheel.h"

- (CGFloat)parameterValueFor:(RSETool)tool mark:(RSEMark *)m {
    if (rseEraser(tool) || tool == RSEFillBrush) return self.eraseSize;
    if (rseBrush(tool)) return rseDiameter(self.weight);
    if (tool == RSEMosaic) return MAX(8,self.weight*4);
    if (tool == RSEBlur) return MAX(2,self.weight);
    return [self wheelValue:tool == RSEText || tool == RSENumber ? RSEWheelFont :
        tool == RSEHighlightBox ? RSEWheelOpacity : RSEWheelWidth mark:m];
}
// The regular ink control also accepts a mixed selection. Spotlight
// dimming and opaque redactions never use the ink opacity transaction.
- (BOOL)weightShowsOpacity {
    if (!self.picks.count) return self.tool == RSEHighlightBox;
    for (RSEMark *mark in self.picks) if (mark.tool != RSEHighlightBox) return NO;
    return YES;
}
- (BOOL)hasInkOpacity {
    BOOL (^supports)(RSETool) = ^BOOL(RSETool t) {
        return rseDashTool(t) || rseHighlighter(t) || t == RSEText || t == RSENumber;
    };
    if (!self.picks.count) return supports(self.tool);
    for (RSEMark *m in self.picks) if (!supports(m.tool)) return NO;
    return self.tool == RSEEdit;
}
- (BOOL)parameterSpec:(RSEParameterSpec *)spec value:(float *)seed mixed:(BOOL *)mixed kind:(uint32_t)kind {
    if (self.effectTool == RSESpotlight) return [self spotSpec:kind spec:spec value:seed mixed:mixed];
    BOOL radius = kind == RSEWheelRadius && self.hasHighlightRadius;
    BOOL opacity = kind == RSEWheelOpacity && self.hasInkOpacity;
    if (kind != RSEWheelWidth && !radius && !opacity) return NO;
    if (!self.source || NSIsEmptyRect(self.selection) || !self.canArrangeTools || self.rendering ||
        self.pinAccess.revoked || self.regionAction || self.automatic || self.marquee || self.stitchJob ||
        (self.picks.count && (self.tool != RSEEdit || !rseGroupSafe(self,self.picks)))) return NO;
    if (opacity) {
        *seed = self.currentOpacity;
        *mixed = NO;
        for (RSEMark *m in self.picks) {
            if (m.cut || rseProtected(m) || [self.marks indexOfObjectIdenticalTo:m] == NSNotFound) return NO;
            *mixed |= rseMarkOpacity(m) != *seed;
        }
        return rustshot_editor_parameter_spec("opacity",*seed,spec) && spec->kind == RSEWheelOpacity;
    }
    if (radius) {
        if (!self.canEditCorners) return NO;
        RSEBoxCorners first = [self drawingCornersFor:RSEHighlightBox];
        BOOL found = NO;
        for (RSEMark *m in self.picks) {
            if (!rseCornerTool(m.tool)) continue;
            if (!rseValidShapeCorners(m.tool,m.corners) || m.cut || rseProtected(m)) return NO;
            if (!found || m == self.picked) first = m.corners;
            found = YES;
        }
        *seed = first.values[0];
        if (!rustshot_editor_parameter_spec("highlighterRectRadius",*seed,spec) ||
            spec->kind != RSEWheelRadius) return NO;
        *mixed = NO;
        for (RSEMark *m in self.picks) {
            if (!rseCornerTool(m.tool)) continue;
            RSEBoxCorners corners = m.corners;
            for (int i=0;i<4;i++) {
                *mixed |= *seed != corners.values[i];
                spec->max = MAX(spec->max,corners.values[i]);
            }
        }
        return YES;
    }
    *mixed = NO;
    for (NSUInteger i=0;i<MAX(1u,self.picks.count);i++) {
        RSEMark *m = self.picks.count ? self.picks[i] : nil;
        RSETool tool = m ? m.tool : self.tool;
        if ((m && (m.cut || rseProtected(m))) ||
            tool == RSESpotlight || (rseFigure(tool) && tool != RSEHighlightBox && (m ? m.filled : self.figureFilled))) return NO;
        float current = [self parameterValueFor:tool mark:m];
        RSEParameterSpec item = {0};
        if (!rustshot_editor_parameter_spec(rsepKeys()[@(tool)].UTF8String,current,&item)) return NO;
        if (i == 0) { *seed = current; *spec = item; continue; }
        if (spec->kind != item.kind) return NO;
        *mixed |= *seed != current;
        spec->min = MAX(spec->min,item.min);
        spec->max = MIN(spec->max,item.max);
    }
    if (!(spec->min < spec->max)) return NO;
    *seed = MAX(spec->min,MIN(*seed,spec->max));
    uint32_t count = 0;
    for (uint32_t i=0;i<spec->count;i++) {
        float x = spec->presets[i];
        if (x >= spec->min && x <= spec->max) spec->presets[count++] = x;
    }
    spec->count = count;
    return YES;
}
- (RSEParameterForm *)parameterForm {
    return [self parameterFormFor:RSEWheelWidth];
}
- (RSEParameterForm *)parameterFormFor:(uint32_t)kind {
    RSEParameterSpec spec = {0};
    float value = 0;
    BOOL mixed = NO;
    if (![self parameterSpec:&spec value:&value mixed:&mixed kind:kind]) return nil;
    NSUInteger count = self.picks.count;
    if (kind == RSEWheelRadius && self.hasHighlightRadius) {
        count = 0;
        for (RSEMark *m in self.picks) if (rseCornerTool(m.tool)) ++count;
    }
    return [[RSEParameterForm alloc] initWithSpec:spec value:value mixed:mixed count:count
        spotlight:self.effectTool == RSESpotlight];
}
- (BOOL (^)(RSEParameterForm *))parameterCommit {
    return [self parameterCommitFor:RSEWheelWidth];
}
- (BOOL (^)(RSEParameterForm *))parameterCommitFor:(uint32_t)kind {
    id source = self.source;
    NSArray *marks = self.marks, *picks = self.picks;
    RSShape *shape = self.shape;
    NSRect crop = self.selection;
    NSUInteger revision = self.editRevision;
    RSETool tool = self.tool;
    __weak RSECanvas *weakCanvas = self;
    NSDictionary *style = [self.toolPresets style:tool];
    return ^BOOL(RSEParameterForm *form) {
        RSECanvas *self = weakCanvas;
        if (!self) return NO;
        RSEParameterSpec spec = {0};
        float current = 0;
        BOOL mixed = NO;
        if (!form || self.source != source || self.marks != marks || self.picks != picks ||
            self.editRevision != revision || self.tool != tool || self.shape != shape ||
            !NSEqualRects(self.selection,crop) || [self.toolPresets style:tool] != style ||
            ![self parameterSpec:&spec value:&current mixed:&mixed kind:kind] ||
            spec.kind != form.spec.kind || form.seed != current || mixed != form.mixed) return NO;
        [form refreshDraft:nil];
        float value = form.draft;
        if (!form.applyButton.enabled || !isfinite(value) || value < spec.min || value > spec.max ||
            (spec.integer && floor(value) != value)) return NO;
        if (!mixed && current == value) return YES;
        self.parameterWheel = nil;
        if (self.effectTool == RSESpotlight)
            return [self changeSpotlight:kind value:value steps:0 wheel:nil];
        if (picks.count) {
            NSMutableArray *next = [picks mutableCopy];
            for (NSUInteger i=0;i<picks.count;i++) {
                RSEMark *m = picks[i];
                if (spec.kind == RSEWheelRadius) {
                    if (!rseCornerTool(m.tool)) continue;
                    RSEBoxCorners corners = rseLinkedCorners(value);
                    if (rseSameCorners(corners,m.corners)) continue;
                    RSEMark *copy = [m copy];
                    copy.corners = corners;
                    next[i] = copy;
                    continue;
                }
                float before = spec.kind == RSEWheelOpacity ? rseMarkOpacity(m) :
                    (float)[self parameterValueFor:m.tool mark:m];
                if (before == value) continue;
                RSEMark *copy = [m copy];
                if (spec.kind == RSEWheelFont) copy.fontSize = value;
                else if (spec.kind == RSEWheelWidth) copy.weight = value/(m.tool == RSEHighlight ? 5. : 1.);
                else if (spec.kind == RSEWheelOpacity) copy.opacity = @((NSUInteger)value);
                else return NO;
                next[i] = copy;
            }
            if (!rseGroupSafe(self,next)) return NO;
            [self replacePicks:next];
            return self.editRevision != revision;
        }
        if (spec.kind == RSEWheelRadius && tool == RSEHighlightBox) {
            [self rememberParameters:@{@"radiusE5":@(lround(value*100000.))}];
        } else if (spec.kind == RSEWheelWidth || spec.kind == RSEWheelFont) {
            [self rememberParameters:rsepSizeFields(spec.kind == RSEWheelFont,value)];
        } else if (spec.kind == RSEWheelOpacity) {
            if (rseHighlighter(tool)) self.highlighterOpacity = (NSUInteger)value;
            else self.inkOpacity = (NSUInteger)value;
            [self rememberParameters:@{@"opacity":@((NSUInteger)value)}];
        } else if (rseFilter(tool)) {
            [self rememberParameters:@{@"filterPx":@((NSUInteger)value)}];
        } else if (spec.kind == RSEParameterDiameter) {
            if (tool == RSEFillBrush) self.fillSize = value;
            else if (tool == RSEPixelEraser) self.pixelSize = value;
            else self.objectSize = value;
            [self rememberParameters:@{@"diameter":@((NSUInteger)value)}];
        } else return NO;
        [self refresh];
        return YES;
    };
}
- (void)editParameter {
    [self editParameterFor:RSEWheelWidth];
}
- (void)editParameterFor:(uint32_t)kind {
    NSWindow *owner = self.window;
    if (owner && (owner.contentView != self || owner.attachedSheet)) return;
    RSEParameterForm *form = [self parameterFormFor:kind];
    if (!form) {
        self.hint.stringValue = rseBarText(@"请选择同一参数类型、位于选区内且未被遮盖的标注。",
            @"Choose marks with a common property, inside the selection and clear of protected areas.");
        return;
    }
    // Prefer the same anchored popup as the other property controls.
    // A small or legacy canvas can still present the full, uncut form.
    if ([self presentParameter:form kind:kind] || !owner) return;
    NSPanel *sheet = [[NSPanel alloc] initWithContentRect:form.frame styleMask:NSWindowStyleMaskTitled
        backing:NSBackingStoreBuffered defer:NO];
    sheet.releasedWhenClosed = NO;
    sheet.title = form.label;
    sheet.contentView = form;
    sheet.initialFirstResponder = form.value;
    BOOL (^commit)(RSEParameterForm *) = [self parameterCommitFor:kind];
    [owner beginSheet:sheet completionHandler:^(NSModalResponse response) {
        if (!owner.visible || self.window != owner || owner.contentView != self) return;
        [owner makeFirstResponder:self];
        if (response == NSModalResponseOK && !commit(form))
            self.hint.stringValue = rseBarText(@"未应用。请检查选区、标注边界和遮盖区域。",
                @"Not applied. Check the selection, mark bounds and protected areas.");
    }];
    [form.value selectText:nil];
}

- (void)commit:(RSEMark *)mark {
    rsePreparePen(mark);
    self.draft = nil;
    self.parameterWheel = nil;
    if (mark.tool == RSESpotlight && self.spotLayer) {
        // Publish a draft's shared style with its insertion, in one undo.
        NSMutableArray<RSEMark *> *next = [self.marks mutableCopy];
        for (NSUInteger i=0;i<next.count;i++) {
            RSEMark *m = next[i];
            if (m.tool != RSESpotlight || rseSameSpotStyle(m,mark)) continue;
            RSEMark *copy = [m copy];
            rseCopySpotStyle(mark,copy);
            if (![self safeSpot:m] || ![self safeSpot:copy]) { [self refresh]; return; }
            next[i] = copy;
        }
        [next addObject:mark];
        [self updateMarks:next picks:@[mark]];
        return;
    }
    [self change:nil to:mark];
}
- (void)finishFilter {
    RSEMark *m = self.draft;
    if (!rseFilter(m.tool)) return;
    CGRect rect = CGRectIntersection(CGRectIntegral(rseBounds(m)),self.selection);
    if (CGRectIsEmpty(rect)) { self.draft = nil; [self refresh]; return; }
    m.filterFrame = rect;
    m.mosaic = rseFilterTexture(m,(__bridge CGImageRef)self.source,self.selection,self.shape,self.marks);
    [self commit:m];
    if (!m.mosaic && self.marks.lastObject == m)
        self.hint.stringValue = rseBarText(@"采样范围越界、与遮盖相交或超过限制，已改用实心黑色遮挡    ⌘Z 撤销",
            @"A solid black cover was applied because the sample overlaps a cover or exceeds the allowed area.    ⌘Z Undo");
}
- (int)checkFill:(CGRect)target sample:(CGRect *)sample {
    if (self.shape || self.shapeDraft) return RSEFillShape;
    if (!self.source || self.marks.count >= 256 || CGRectIsEmpty(target) ||
        !isfinite(target.origin.x) || !isfinite(target.origin.y) ||
        !isfinite(target.size.width) || !isfinite(target.size.height) ||
        !CGRectContainsRect(self.full,target)) return RSEFillSize;
    uint32_t padding = rustshot_local_fill_padding((uint32_t)target.size.width,(uint32_t)target.size.height);
    if (!padding) return RSEFillSize;
    CGFloat pad = padding;
    CGRect area = CGRectInset(target,-pad,-pad);
    if (!CGRectContainsRect(self.selection,area) || !CGRectContainsRect(self.full,area)) return RSEFillBorder;
    // The input is the immutable original, not a screenshot of the view.
    // Never read through existing marks, even when only the ring touches one.
    for (RSEMark *mark in self.marks) {
        CGRect occupied = rseProtected(mark) ?
            CGRectOffset(CGRectIntegral(rseBounds(mark)),mark.offset.x,mark.offset.y) : CGRectIntegral(rseInkBounds(mark));
        if (CGRectIntersectsRect(area,occupied)) return RSEFillOverlap;
    }
    *sample = area;
    return RSEFillOK;
}
- (RSEFillJob *)prepareFill:(CGRect)bounds {
    if (self.working || self.fillJob) return nil;
    RSEMark *stroke = self.draft.tool == RSEFillBrush ? self.draft : nil;
    self.draft = nil;
    self.bar.hidden = self.hint.hidden = NO;
    if (stroke) bounds = rseBounds(stroke);
    CGRect target = CGRectIntegral(bounds), sample = CGRectZero;
    int code;
    if (self.tool == RSEFillBrush && !stroke) code = RSEFillIncomplete;
    else if (stroke.brushOverflow) code = RSEFillLong;
    else code = CGRectIsEmpty(bounds) ? RSEFillBorder : [self checkFill:target sample:&sample];
    if (code) {
        [self refresh];
        self.hint.stringValue = rseFillMessage(code);
        return nil;
    }
    RSEFillJob *job = [RSEFillJob new];
    job.source = self.source;
    if (stroke) {
        // The gesture is over. Pass a frozen trace and no dynamic AppKit
        // color to the worker. Its bounds were checked including both caps.
        job.stroke = [stroke copy];
        job.stroke.path = [stroke.path mutableCopy];
        job.stroke.colour = nil;
        if (!job.stroke || job.stroke.path.count != stroke.path.count) {
            [self refresh];
            self.hint.stringValue = rseFillMessage(RSEFillSize);
            return nil;
        }
    }
    job.knownOpaque = self.opaqueSource == self.source;
    job.selection = self.selection;
    job.target = target;
    job.sample = sample;
    self.fillJob = job;
    self.working = YES;
    [self refresh];
    self.hint.stringValue = rseBarText(@"正在计算背景颜色…    Esc 取消",@"Sampling background color…    Esc Cancel");
    return job;
}
- (void)finishFill:(RSEFillJob *)job code:(int)code rgb:(uint32_t)rgb {
    if (!job || self.fillJob != job) return;
    self.fillJob = nil;
    self.working = NO;
    if (job.cancelled || self.source != job.source || !CGRectEqualToRect(self.selection,job.selection))
        code = RSEFillCancelled;
    if (!code && job.stroke && !job.stroke.fillRuns.length) code = RSEFillIncomplete;
    if (!code) {
        CGRect sample = CGRectZero;
        code = [self checkFill:job.target sample:&sample];
        if (!code && !CGRectEqualToRect(sample,job.sample)) code = RSEFillCancelled;
    }
    if (code) {
        [self refresh];
        self.hint.stringValue = rseFillMessage(code);
        return;
    }
    self.opaqueSource = job.source;
    RSEMark *patch = job.stroke ?: [RSEMark new];
    if (!job.stroke) {
        patch.tool = RSELocalFill;
        patch.start = job.target.origin;
        patch.end = CGPointMake(CGRectGetMaxX(job.target),CGRectGetMaxY(job.target));
    }
    patch.colour = [NSColor colorWithSRGBRed:((rgb>>16)&255)/255.0 green:((rgb>>8)&255)/255.0
                                         blue:(rgb&255)/255.0 alpha:1];
    [self commit:patch];
}
- (void)fillArea:(CGRect)bounds {
    RSEFillJob *job = [self prepareFill:bounds];
    if (!job) return;
    __weak RSECanvas *weak = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            uint32_t rgb = 0;
            int code = RSEFillIncomplete;
            @try { code = rseFillColor(job,&rgb); } @catch (NSException *e) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                [weak finishFill:job code:code rgb:rgb];
            });
        }
    });
}
- (NSUInteger)currentOpacity {
    RSEMark *mark = self.picked ?: self.draft ?: (self.tool == RSESpotlight ? self.spotLayer : nil);
    if (mark) return rseMarkOpacity(mark);
    if (self.tool == RSECover || rseFillTool(self.tool) || rseFilter(self.tool)) return 100;
    return rseHighlighter(self.tool) ? self.highlighterOpacity : self.inkOpacity;
}
- (void)applyInkToMark:(RSEMark *)mark {
    mark.colour = self.sample ?: self.palette[self.colourIndex];
    if (rseHighlighter(mark.tool)) mark.blend = rseBlendMode([self.toolPresets style:mark.tool]);
    mark.opacity = @(rseProtected(mark) ? 100 : (rseHighlighter(mark.tool) ? self.highlighterOpacity : self.inkOpacity));
    if (mark.tool == RSEText || mark.tool == RSENumber)
        rsepApplyText(mark,[self.toolPresets style:mark.tool]);
}
- (BOOL)allowsCustomColour {
    if (!self.source || NSIsEmptyRect(self.selection) || self.working || self.selecting ||
        self.editingDrag || self.regionDragging || self.scrolling || self.saving || self.shapeDraft ||
        self.eraseJob || self.smartPass || self.regionAction || (self.draft && self.draft.tool != RSEPolyline) ||
        rseEraser(self.tool) || rseFillTool(self.tool) || rseFilter(self.tool)) return NO;
    for (RSEMark *m in self.picks) if (rseProtected(m)) return NO;
    return YES;
}
- (BOOL)applyColour:(RSEColourForm *)form {
    uint32_t rgb = 0;
    if (!form.applyButton.enabled || !rseParseColour(form.hex.stringValue,&rgb) || rgb != form.rgb ||
        form.opacity.integerValue < 0 || form.opacity.integerValue > 100) return NO;
    BOOL setOpacity = form.opacityEdited && self.tool != RSECover;
    NSUInteger opacity = form.opacity.integerValue;
    NSColor *colour = form.colourEdited ? rseRGBColour(rgb) : nil;
    if (self.effectTool == RSESpotlight)
        return [self changeSpotInk:colour alpha:setOpacity ? @(opacity) : nil];
    if (self.picks.count) {
        // Changing just the opacity retains each object's own colour, and
        // vice versa. Preserve z-order and the entire selection in one undo.
        NSMutableArray *next = [NSMutableArray arrayWithCapacity:self.picks.count];
        for (RSEMark *m in self.picks) {
            BOOL recolour = colour && rseColourRGB(m.colour) != rgb;
            BOOL fade = setOpacity && rseMarkOpacity(m) != opacity;
            RSEMark *copy = recolour || fade ? [m copy] : m;
            if (recolour) copy.colour = colour;
            if (fade) copy.opacity = @(opacity);
            [next addObject:copy];
        }
        [self replacePicks:next];
        return YES;
    }
    if (colour) {
        self.canvasInk = self.pickedInk = nil;
        self.sample = colour;
        self.draft.colour = colour;
        [self rememberParameters:@{@"rgb":@(rgb)}];
    }
    if (setOpacity) {
        if (rseHighlighter(self.tool)) self.highlighterOpacity = opacity;
        else self.inkOpacity = opacity;
        self.draft.opacity = @(opacity);
        [self rememberParameters:@{@"opacity":@(opacity)}];
    }
    [self refresh];
    return YES;
}
// A sheet edits an isolated draft. Undo followed by redo can restore exactly
// the same mark references, so compare the revision as well as the selection.
- (BOOL (^)(RSEColourForm *))colourCommit {
    id source = self.source;
    NSArray *marks = self.marks, *picks = self.picks;
    RSEMark *draft = self.draft;
    NSUInteger vertices = draft.path.count, revision = self.editRevision, index = self.colourIndex;
    NSColor *sample = self.sample;
    NSUInteger opacity = self.currentOpacity;
    NSRect crop = self.selection;
    RSShape *shape = self.shape;
    RSETool tool = self.tool;
    __weak RSECanvas *weakCanvas = self;
    return ^BOOL(RSEColourForm *form) {
        RSECanvas *self = weakCanvas;
        if (!self) return NO;
        if (!self.allowsCustomColour || self.source != source || self.marks != marks || self.picks != picks ||
            self.tool != tool || self.editRevision != revision || self.draft != draft || draft.path.count != vertices ||
            self.colourIndex != index || self.sample != sample || self.currentOpacity != opacity ||
            self.shape != shape || !NSEqualRects(self.selection,crop)) return NO;
        return [self applyColour:form];
    };
}
- (void)editColour {
    NSWindow *owner = self.window;
    if (!owner || owner.contentView != self || owner.attachedSheet || !self.allowsCustomColour) return;
    [self.captureBar dismiss];
    NSColor *colour = self.activeInk;
    RSEColourForm *form = [[RSEColourForm alloc] initWithColour:colour opacity:self.currentOpacity
        cover:self.tool == RSECover];
    NSPanel *sheet = [[NSPanel alloc] initWithContentRect:form.frame styleMask:NSWindowStyleMaskTitled
        backing:NSBackingStoreBuffered defer:NO];
    sheet.releasedWhenClosed = NO;
    sheet.title = self.picks.count ?
        [NSString stringWithFormat:rseBarText(@"颜色与不透明度 · 已选 %lu 项",@"Color and Opacity · %lu selected"),
            (unsigned long)self.picks.count] : rseBarText(@"颜色与不透明度",@"Color and Opacity");
    sheet.contentView = form;
    BOOL (^commit)(RSEColourForm *) = self.colourCommit;
    [owner beginSheet:sheet completionHandler:^(NSModalResponse result) {
        if (self.window != owner || owner.contentView != self || !owner.visible) return;
        [owner makeFirstResponder:self];
        if (result == NSModalResponseOK && !commit(form))
            self.hint.stringValue = rseBarText(@"编辑状态已改变，颜色未应用",@"Editing state changed. Color was not applied.");
    }];
    [sheet makeFirstResponder:form.hex];
    [form.hex selectText:nil];
}
- (void)restyle:(RSETool)action {
    RSEMark *mark = self.picked ?: self.spotLayer;
    NSColor *colour = nil;
    CGFloat weight = 0;
    if (action == RSEColour) {
        NSUInteger current = [self.palette indexOfObject:mark.colour];
        colour = self.palette[current == NSNotFound ? 0 : (current+1)%self.palette.count];
    } else {
        NSUInteger i = 0;
        if (mark.tool == RSEText || mark.tool == RSENumber) {
            while (i < RSEWeightCount && MAX(14,rseWeights[i]*5) <= rseFontSize(mark)) ++i;
        } else {
            while (i < RSEWeightCount && rseWeights[i] <= mark.weight) ++i;
        }
        weight = rseWeights[i%RSEWeightCount];
    }
    if (mark.tool == RSESpotlight) {
        if (colour) [self changeSpotInk:colour alpha:nil];
        else [self changeSpotlight:RSEWheelWidth value:weight steps:0 wheel:nil];
        return;
    }
    NSMutableArray *next = [NSMutableArray arrayWithCapacity:self.picks.count];
    for (RSEMark *m in self.picks) {
        RSEMark *copy = [m copy];
        if (colour) copy.colour = colour;
        else {
            copy.weight = weight;
            if (m.tool == RSEText || m.tool == RSENumber) copy.fontSize = 0;
        }
        [next addObject:copy];
    }
    [self replacePicks:next];
}
- (void)applyText:(RSEMark *)draft replacing:(RSEMark *)old press:(RSETextPress *)press {
    if (press && !old) return;
    if (draft.tool != RSEText || draft.label.length > RSETextLimit || !rseValidDecoration(rseDecoration(draft)) ||
        !isfinite(draft.wrapWidth) || draft.wrapWidth < 0 ||
        ![draft.label stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length ||
        !(rseFontSize(draft) >= RSEFontMin && rseFontSize(draft) <= RSEFontMax) ||
        !rseTextAccessible(draft,self.marks)) return;
    if (old && (!rseTextOwner(self,old,press) || !rseTextAccessible(old,self.marks) ||
        ([old.label isEqual:draft.label] && rseFontSize(old) == rseFontSize(draft) &&
          rseSameTypography(old,draft) && old.alignment == draft.alignment && old.wrapWidth == draft.wrapWidth &&
          rseSameDecoration(old,draft)))) return;
    [self change:old to:[draft copy]];
}
- (void)applyText:(RSEMark *)draft replacing:(RSEMark *)old {
    [self applyText:draft replacing:old press:nil];
}
- (RSETextForm *)textFormFor:(RSEMark *)mark replacing:(BOOL)editing press:(RSETextPress *)press {
    if (mark.tool != RSEText || (press && !editing)) return nil;
    if (editing && (!rseTextOwner(self,mark,press) || mark.cut ||
                    (self.shape && !rseSampleInside(CGRectIntegral(rseInkBounds(mark)),self.selection,self.shape)) ||
                    ![self.marks containsObject:mark] || !rseTextAccessible(mark,self.marks))) return nil;
    RSETextForm *form = [[RSETextForm alloc] initWithMark:mark];
    // change:to: assigns new objects to the open group only at commit. Give
    // the private draft the same path so it sees the same placement limits.
    form.draft.groupPath = editing ? mark.groupPath : self.groupScope;
    NSArray *scope = self.groupScope ?: @[];
    __weak RSECanvas *weak = self;
    form.placementError = ^NSString *(RSEMark *draft) {
        RSECanvas *canvas = weak;
        if (!canvas || ![scope isEqual:(canvas.groupScope ?: @[])])
            return rseBarText(@"组合已变化，请重新打开文字编辑。",@"The group changed. Reopen the text editor.");
        if (!editing && canvas.marks.count >= 256)
            return rseBarText(@"标注已达 256 项上限。",@"The limit of 256 annotations has been reached.");
        if (!rseTextAccessible(draft,canvas.marks))
            return rseBarText(@"文字触及保护区域，请缩小文字或调整样式。",
                              @"Text touches a protected area. Reduce its size or change the style.");
        if (!rseGroupedPositions(canvas,@[draft]))
            return rseBarText(@"组内文字超出选区，请缩小字号、描边或关闭底色。",
                              @"Keep group text inside the selection. Try a smaller font or outline.");
        return nil;
    };
    [form refreshDraft:nil];
    return form;
}
- (RSETextForm *)textFormFor:(RSEMark *)mark replacing:(BOOL)editing {
    return [self textFormFor:mark replacing:editing press:nil];
}
- (void)rememberNewText:(RSEMark *)result seed:(RSEMark *)seed {
    // Save only controls actually changed on a newly accepted text label.
    // Editing a prior label, cancelling, or failing validation never enters here.
    NSDictionary *before = rsepTextFields(seed);
    NSMutableDictionary *delta = [rsepTextFields(result) mutableCopy];
    for (NSString *field in before)
        if ([before[field] isEqual:delta[field]]) [delta removeObjectForKey:field];
    if (delta[@"opacity"]) self.inkOpacity = rseMarkOpacity(result);
    [self.toolPresets remember:RSEText changes:delta];
    if (delta.count) [self refresh];
}
- (void)editText:(RSEMark *)mark replacing:(BOOL)editing press:(RSETextPress *)press {
    NSWindow *owner = self.window;
    if (!owner || owner.contentView != self || owner.attachedSheet || self.working) return;
    NSArray *marks = self.marks;
    NSRect crop = self.selection;
    RSShape *shape = self.shape;
    NSUInteger revision = self.editRevision;
    RSETextForm *form = [self textFormFor:mark replacing:editing press:press];
    if (!form) return;
    NSPanel *sheet = [[NSPanel alloc] initWithContentRect:form.frame styleMask:NSWindowStyleMaskTitled
        backing:NSBackingStoreBuffered defer:NO];
    sheet.releasedWhenClosed = NO;
    sheet.hidesOnDeactivate = NO;
    sheet.restorable = NO;
    sheet.sharingType = NSWindowSharingNone;
    sheet.title = editing ? rseBarText(@"修改文字",@"Edit Text") : rseBarText(@"添加文字",@"Add Text");
    sheet.contentView = form;
    sheet.initialFirstResponder = form.input;
    [owner beginSheet:sheet completionHandler:^(NSModalResponse response) {
        if (self.window != owner || owner.contentView != self) return;
        [owner makeFirstResponder:self];
        RSEMark *result = [form result:response];
        if (result && self.editRevision == revision && self.marks == marks && self.shape == shape &&
            NSEqualRects(self.selection,crop) && !self.working) {
            [self applyText:result replacing:(editing ? mark : nil) press:press];
            if (!editing && self.marks.count == marks.count+1) [self rememberNewText:result seed:mark];
        }
    }];
    [sheet makeFirstResponder:form.input];
    if (editing) rseSelectTextInput(form.input,press);
}
- (void)editText:(RSEMark *)mark replacing:(BOOL)editing {
    [self editText:mark replacing:editing press:nil];
}
- (void)togglePicked:(RSEMark *)hit {
    if (!hit || !rseInGroup(hit,self.groupScope)) return;
    NSArray *unit = rseGroupSelection(self,@[hit]);
    if (!unit.count) return;
    NSMutableArray *next = [self.picks mutableCopy] ?: [NSMutableArray array];
    if ([next containsObject:hit]) [next removeObjectsInArray:unit];
    else [next addObjectsFromArray:unit];
    self.picks = next;
}
- (BOOL)rotating { return self.turnDrag != nil; }
- (BOOL)beginTurnAt:(CGPoint)p {
    RSETurnControl c;
    if (!self.canEditObjects || !rseTurnControl(self,self.picks,&c) ||
        rseaDist(c.knob,p)*self.scale > 6 || ![self containsSelectedPoint:p] ||
        rseTouchesMask(rseDab(p,1),self.marks,nil)) return NO;
    RSETurnDrag *t = [RSETurnDrag new];
    t.picks = self.picks;
    t.marks = self.marks;
    t.source = self.source;
    t.scope = self.groupScope;
    t.shape = self.shape;
    t.crop = self.selection;
    t.frame = self.frameForImage;
    t.revision = self.editRevision;
    t.pivot = c.pivot;
    self.finishClick = (RSEFinishClick){0};
    self.chosenVertex = nil;
    self.anchor = self.resizePointer = p;
    self.editingDrag = YES;
    self.turnDrag = t;
    [self refresh];
    return YES;
}
- (void)turnTo:(CGPoint)p shift:(BOOL)shift {
    if (!rseCurrentTurn(self)) { [self finishDrag:NO]; return; }
    self.resizePointer = p;
    RSETurnDrag *t = self.turnDrag;
    CGFloat z = self.scale;
    NSInteger delta = (NSInteger)rustshot_editor_rotation_delta(t.pivot.x*z,t.pivot.y*z,
        self.anchor.x*z,self.anchor.y*z,p.x*z,p.y*z,shift);
    NSArray<RSEMark *> *next = rseTurnedBy(t.picks,delta,NO);
    t.rejected = next && !rseGroupSafe(self,next);
    self.preview = t.rejected ? nil : next;
    RSEMark *primary = self.preview.lastObject ?: t.picks.lastObject;
    NSInteger shown = primary.rotation;
    NSButton *field = (NSButton *)[self.captureBar.properties viewWithTag:RSEBarAngle];
    field.title = [NSString stringWithFormat:@"%ld°",(long)shown];
    field.needsDisplay = YES;
    self.hint.stringValue = t.rejected ? rseRotationBlocked() :
        [NSString stringWithFormat:rseBarText(@"旋转 %ld°    ⇧ 吸附 15°    Esc 取消",
            @"Rotate %ld°    ⇧ Snap to 15°    Esc Cancel"),(long)shown];
    self.needsDisplay = YES;
}
- (void)applyRotationDelta:(NSInteger)delta reset:(BOOL)reset {
    if (!self.canEditObjects) return;
    if (!rseCanTurn(self)) {
        self.hint.stringValue = rseBarText(@"请选择选区内未被遮挡的普通标注，不能旋转放大框或聚光灯",
            @"Select uncovered annotations inside the selection. Magnifiers and spotlights cannot rotate.");
        return;
    }
    NSArray *next = rseTurnedBy(self.picks,delta,reset);
    if (!next) return;
    if (!rseGroupSafe(self,next)) {
        self.hint.stringValue = rseRotationBlocked();
        return;
    }
    [self replacePicks:next];
}
- (void)pickAt:(NSPoint)p doubleClick:(BOOL)twice toggle:(BOOL)toggle allowMarquee:(BOOL)allow {
    self.movingVertex = 0;
    self.chosenVertex = nil;
    if (!rseTextSelectionSafe(self.picks,self.marks)) self.picks = nil;
    RSEMark *hit = rseGroupHit(self,p);
    NSArray *unit = hit ? rseGroupSelection(self,@[hit]) : nil;
    if (hit && !unit.count) {
        if (!toggle) self.picks = nil;
        [self refresh];
        self.hint.stringValue = rseBarText(@"组合有成员位于选区外或被遮挡，无法编辑",
            @"Cannot edit a group with a clipped or protected member.");
        return;
    }
    if (twice && !toggle && rseGroupChild(hit,self.groupScope)) {
        self.picks = unit;
        rseEditGroup(self,RSEObjectEnter);
        return;
    }
    if (twice && !toggle && (!hit || hit == self.picked) && rseInsertVertex(self,p)) return;
    BOOL editLabel = twice && !toggle && hit.tool == RSEText;
    CGPoint corners[4];
    if (!twice && !toggle && [self containsSelectedPoint:p] &&
        !rseTouchesMask(rseDab(p,1),self.marks,nil) && [self cornerHandles:corners marks:self.picks]) {
        for (int i=0;i<4;i++) if (rseaDist(p,corners[i]) <= 6/self.scale) {
            self.cornerGrab = i+1;
            self.anchor = p;
            self.editingDrag = YES;
            [self refresh];
            return;
        }
    }
    self.resizeGrip = editLabel ? RSEGripNone : [self resizeAt:p];
    self.toggleAfterGrip = self.resizeGrip && toggle;
    if (self.resizeGrip) {
        self.bending = NO;
        self.resizePointer = self.anchor = p;
        self.editingDrag = YES;
        [self refresh];
        return;
    }
    if (!toggle && rseSinglePolyline(self) && (!hit || hit == self.picked)) {
        self.movingVertex = rseVertexHandle(self,p);
        if (self.movingVertex) rseChooseVertex(self,self.movingVertex-1);
    }
    self.bending = !toggle && [self showBendHandle:self.picked] &&
        rseaDist(p,rseArrowHandle(self.picked))*self.scale <= 7 &&
        [self containsSelectedPoint:p] && !rseTouchesMask(CGRectMake(p.x-.5,p.y-.5,1,1),self.marks,nil);
    if (self.bending || self.movingVertex) {
        self.anchor = p;
        self.editingDrag = YES;
        [self refresh];
        return;
    }
    // Give resize handles, vertices, curves, double-clicks and all direct
    // object hits priority. A click alone retains the old deselect behavior.
    if (allow && !twice && !hit && self.marks.count && [self containsSelectedPoint:p] &&
        !rseTouchesMask(rseDab(p,1),self.marks,nil)) {
        self.marquee = [[RSEMarquee alloc] initWithView:self toggle:toggle];
        self.anchor = p;
        self.editingDrag = YES;
        [self refresh];
        return;
    }
    BOOL text = !toggle && twice && hit.tool == RSEText;
    if (toggle) {
        if (!hit) return;
        [self togglePicked:hit];
    } else if (!hit || text || ![self.picks containsObject:hit]) {
        self.picks = unit;
    }
    self.anchor = p;
    self.editingDrag = self.picked && !text && !toggle;
    [self refresh];
    if (text) [self editText:self.picked replacing:YES];
}
- (void)pickAt:(NSPoint)p doubleClick:(BOOL)twice toggle:(BOOL)toggle {
    [self pickAt:p doubleClick:twice toggle:toggle allowMarquee:NO];
}
- (void)pickAt:(NSPoint)p doubleClick:(BOOL)twice {
    [self pickAt:p doubleClick:twice toggle:NO];
}
- (void)dragPickTo:(NSPoint)p {
    [self dragPickTo:p shift:NO];
}
- (void)dragPickTo:(NSPoint)p shift:(BOOL)shift {
    if (self.rotating) { [self turnTo:p shift:shift]; return; }
    if (self.textPress) {
        if (![self.textPress current:self] || !NSEqualRects(self.textPress.frame,self.frameForImage)) {
            [self finishDrag:NO];
            return;
        }
        [self.textPress dragTo:p scale:self.scale];
        if (self.textPress.creating) {
            CGFloat width = self.textPress.mark.wrapWidth;
            self.hint.stringValue = width > 0 ?
                [NSString stringWithFormat:rseBarText(@"文字换行宽度 %.0f px    松开输入文字    Esc 取消",
                    @"Wrap at %.0f px    Release to type    Esc to cancel"),width] :
                rseBarText(@"自动宽度    横向拖动指定换行宽度",@"Auto width    Drag horizontally to wrap");
        }
        self.needsDisplay = YES;
        return;
    }
    CGFloat dx = p.x-self.anchor.x, dy = p.y-self.anchor.y;
    if (self.marquee) {
        RSEMarquee *box = self.marquee;
        if (![box current:self]) { [self finishDrag:NO]; return; }
        if (!box.boxes) {
            if (hypot(dx,dy)*self.scale < 3) return;
            [box prepare:self];
        }
        CGPoint a = self.anchor;
        p.x = MIN(NSMaxX(box.crop),MAX(NSMinX(box.crop),p.x));
        p.y = MIN(NSMaxY(box.crop),MAX(NSMinY(box.crop),p.y));
        [box selectIn:CGRectStandardize(CGRectMake(a.x,a.y,p.x-a.x,p.y-a.y))];
        self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"框选 %lu 项    松开确认    Esc 取消",
            @"%lu selected    Release to select    Esc Cancel"),(unsigned long)box.selected.count];
        self.needsDisplay = YES;
        return;
    }
    if (self.cornerGrab) {
        self.preview = nil;
        RSEMark *m = self.picked;
        if (rseCornerTool(m.tool) && self.picks.count == 1 && hypot(dx,dy)*self.scale >= 2) {
            CGPoint a = rseLocalPoint(m,self.anchor), b = rseLocalPoint(m,p);
            RSEBoxCorners style = m.corners;
            CGRect bounds = rseBounds(m);
            if (rustshot_corner_drag(&style,self.cornerGrab-1,bounds.size.width,bounds.size.height,
                                     b.x-a.x,b.y-a.y)) {
                RSEMark *test = [m copy];
                test.corners = style;
                if (rseResizeAllowed(@[test],self.marks,self.selection,self.shape))
                    self.preview = @[test];
            }
        }
        RSEBoxCorners current = self.preview.count ? self.preview.firstObject.corners : m.corners;
        self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"圆角 %.1f px    Esc 取消",
            @"Corner radius %.1f px    Esc Cancel"),current.values[self.cornerGrab-1]];
        self.needsDisplay = YES;
        return;
    }
    if (self.resizeGrip) {
        self.resizePointer = p;
        self.preview = nil;
        if (hypot(dx,dy)*self.scale >= 2) {
            self.toggleAfterGrip = NO;
            NSArray *next = rseResize(self.picks,self.resizeGrip,CGPointMake(dx,dy),self.selection,shift);
            if (next) {
                NSArray *marks = rseReplacing(self.marks,self.picks,next);
                if (marks && rseResizeAllowed(next,marks,self.selection,self.shape) &&
                    rseGroupedPositions(self,next) && ![self checkEffects:marks])
                    self.preview = next;
            }
        }
        self.needsDisplay = YES;
        return;
    }
    if (hypot(dx,dy)*self.scale < 2 && !self.preview) return;
    if (self.movingVertex) {
        if (!rseVertexBound(self) || !rseVertexTarget(self)) { [self finishDrag:NO]; return; }
        RSEMark *m = self.picked;
        NSUInteger i = self.movingVertex-1;
        CGPoint old = rseVertex(m,i);
        CGPoint p2 = CGPointMake(old.x+round(dx),old.y+round(dy));
        if (![self containsSelectedPoint:p2] || (i && rseaDist(p2,rseVertex(m,i-1)) < 1) ||
            (i < m.path.count && rseaDist(p2,rseVertex(m,i+1)) < 1) ||
            (m.filled && !i && rseaDist(p2,rseVertex(m,m.path.count)) < 1) ||
            (m.filled && i == m.path.count && rseaDist(p2,rseVertex(m,0)) < 1)) {
            self.preview = nil;
            self.needsDisplay = YES;
            return;
        }
        RSEMark *copy = [m copy];
        CGPoint local = rseLocalPoint(m,p2);
        // History and canvas-clipboard copies share the committed vertices.
        if (i) {
            copy.path = [m.path mutableCopy];
            copy.path[i-1] = [NSValue valueWithPoint:
                CGPointApplyAffineTransform(local,CGAffineTransformInvert(rseTrace(m)))];
            copy.end = rseLastVertex(copy);
        } else copy.start = local;
        self.preview = CGPointEqualToPoint(p2,old) || !rseGroupSafe(self,@[copy]) ? nil : @[copy];
    } else if (self.bending) {
        RSEMark *mark = self.picked;
        CGPoint mid = rseArrowHandle(mark);
        NSRect crop = self.selection;
        NSPoint next = NSMakePoint(MAX(NSMinX(crop),MIN(NSMaxX(crop)-.5,mid.x+round(dx))),
                                   MAX(NSMinY(crop),MIN(NSMaxY(crop)-.5,mid.y+round(dy))));
        RSEMark *copy = [mark copy];
        CGPoint local = rseLocalPoint(mark,next), old = rseLocalPoint(mark,mid);
        copy.bend = CGPointMake(mark.bend.x+local.x-old.x,mark.bend.y+local.y-old.y);
        self.preview = CGPointEqualToPoint(mark.bend,copy.bend) ? nil : @[copy];
    } else self.preview = rseMoved(self.picks,self.selection,round(dx),round(dy));
    if (!rseGroupedPositions(self,self.preview)) self.preview = nil;
    self.needsDisplay = YES;
}
- (void)finishDrag:(BOOL)commit {
    if (self.rotating) {
        BOOL valid = commit && rseCurrentTurn(self);
        BOOL rejected = valid && self.turnDrag.rejected;
        NSArray *next = valid ? self.preview : nil;
        self.turnDrag = nil;
        self.preview = nil;
        self.editingDrag = NO;
        if (next && rseGroupSafe(self,next)) [self replacePicks:next];
        else {
            [self refresh];
            if (rejected || next) self.hint.stringValue = rseRotationBlocked();
        }
        return;
    }
    if (self.textPress) {
        RSETextPress *press = self.textPress;
        self.textPress = nil;
        self.editingDrag = NO;
        self.needsDisplay = YES;
        BOOL valid = commit && [press current:self] && NSEqualRects(press.frame,self.frameForImage);
        if (press.creating) {
            [self refresh];
            if (valid) [self editText:press.mark replacing:NO];
        } else if (valid) [self editText:press.mark replacing:YES press:press];
        return;
    }
    if (self.marquee) {
        RSEMarquee *box = self.marquee;
        self.marquee = nil;
        self.editingDrag = NO;
        if (commit && [box current:self]) {
            if (box.selected) self.picks = box.selected.count ? [self.marks objectsAtIndexes:box.selected] : nil;
            else if (!box.toggle) self.picks = nil;
        }
        [self refresh];
        return;
    }
    NSArray *next = self.preview;
    if ((self.resizeGrip || self.cornerGrab) && commit) {
        if (self.toggleAfterGrip) [self togglePicked:rseGroupHit(self,self.anchor)];
        else if (next && (!rseResizeAllowed(self.picks,self.marks,self.selection,self.shape) ||
                          !rseResizeAllowed(next,self.marks,self.selection,self.shape))) next = nil;
    }
    self.resizeGrip = RSEGripNone;
    self.cornerGrab = 0;
    self.toggleAfterGrip = NO;
    self.preview = nil;
    self.editingDrag = NO;
    self.bending = NO;
    NSUInteger vertex = self.movingVertex;
    self.movingVertex = 0;
    if (vertex) {
        if (!commit || !rseVertexBound(self) || !rseVertexTarget(self)) self.chosenVertex = nil;
        else if (next.count == 1 && rseCommitVertex(self,next.firstObject)) rseChooseVertex(self,vertex-1);
        [self refresh];
        return;
    }
    if (commit && next) [self replacePicks:next];
    else [self refresh];
}
- (void)beginRectangleAt:(NSPoint)p {
    NSRect s = self.selection;
    self.keyCard.hidden = YES;
    self.anchor = self.cropPointer = p;
    self.cropEdges = 0;
    if (self.canAdjustRectangle) {
        RSEFrame frame = {NSMinX(s),NSMinY(s),NSWidth(s),NSHeight(s)};
        self.cropEdges = rustshot_editor_crop_edges(frame,p,NSWidth(self.full),NSHeight(self.full),6/self.scale);
    }
    self.toolbarHiddenBeforeDrag = self.overlay && self.bar.hidden && !self.regionAction && !self.shape;
    self.selecting = YES;
    self.moving = !self.shape && !self.cropEdges && NSPointInRect(p,s) && !NSEqualRects(s,self.full);
    self.rectanglePreview = self.cropEdges || self.moving ? s : NSZeroRect;
    self.bar.hidden = self.hint.hidden = YES;
}
- (void)finishPolyline:(BOOL)commit {
    RSEMark *m = self.draft;
    if (m.tool != RSEPolyline) return;
    if (commit && m.path.count < (m.filled ? 2 : 1)) {
        self.hint.stringValue = m.filled ?
            rseBarText(@"闭合填充至少需要 3 个点，可在形状菜单切换开放折线",
                @"A filled polyline needs at least three points. Choose an open line in Shapes.") :
            rseBarText(@"请单击添加至少一个端点，或按 Esc 取消",@"Click to add an endpoint or press Esc to cancel.");
        return;
    }
    if (self.vertexTracking) [self removeTrackingArea:self.vertexTracking];
    self.vertexTracking = nil;
    self.vertexRedo = nil;
    self.draft = nil;
    if (!commit) { [self refresh]; return; }
    m.end = rseLastVertex(m);
    [self commit:m];
}
- (void)editVertices:(RSETool)action {
    RSEMark *m = self.draft;
    if (m.tool != RSEPolyline) return;
    if (action == RSEUndo) {
        if (!m.path.count) { [self finishPolyline:NO]; return; }
        [self.vertexRedo addObject:m.path.lastObject];
        [m.path removeLastObject];
    } else if (action == RSERedo) {
        if (!self.vertexRedo.count) return;
        [m.path addObject:self.vertexRedo.lastObject];
        [self.vertexRedo removeLastObject];
    } else if (action == RSEColour) {
        self.canvasInk = self.sample = nil;
        self.colourIndex = (self.colourIndex+1)%self.palette.count;
        m.colour = self.palette[self.colourIndex];
        [self rememberParameters:@{@"palette":@(self.colourIndex)}];
    } else if (action == RSEWeight) {
        [self cycleToolWeight];
        m.weight = self.weight;
    }
    m.end = rseLastVertex(m);
    self.draftPointer = m.end;
    [self refresh];
}
- (void)extendPolyline:(CGPoint)p shift:(BOOL)shift clickCount:(NSInteger)count {
    RSEMark *m = self.draft;
    if (m.tool != RSEPolyline) return;
    // The first mouseDown in a double click already added the final point.
    if (count >= 2) { [self finishPolyline:YES]; return; }
    CGPoint last = rseLastVertex(m);
    self.draftPointer = p;
    if (shift) {
        NSRect s = self.selection;
        RSEFrame crop = {NSMinX(s),NSMinY(s),NSWidth(s),NSHeight(s)};
        p = rustshot_editor_snap(crop,last,p,RSESnapDirection);
    }
    if (![self containsSelectedPoint:p]) {
        m.end = last;
        self.needsDisplay = YES;
        return;
    }
    if (m.path.count+1 >= RSEMaxVertices) {
        m.end = last;
        self.hint.stringValue = rseBarText(@"折线最多 512 个点    ↩ 确认    ⌘Z 撤点    Esc 取消",
            @"Limit of 512 points    ↩ Finish    ⌘Z Undo point    Esc Cancel");
        return;
    }
    m.end = p;
    self.needsDisplay = YES;
    if (!count || rseaDist(last,p) < 1) return;
    [m.path addObject:[NSValue valueWithPoint:p]];
    [self.vertexRedo removeAllObjects];
    [self refresh];
}
- (CGFloat)eraseSize {
    if (self.tool == RSEFillBrush) return self.fillSize;
    return self.tool == RSEEraser ? self.objectSize : self.pixelSize;
}
- (void)adjustEraser:(NSInteger)step {
    if ((!rseEraser(self.tool) && self.tool != RSEFillBrush) || self.working || self.editingDrag || self.selecting ||
        self.draft || self.shapeDraft || self.window.attachedSheet) return;
    BOOL local = self.tool != RSEEraser;
    CGFloat size = self.eraseSize;
    if (step) size = local ? MAX(4,MIN(80,size+step)) : MAX(12,MIN(200,size+2*step));
    else {
        NSArray *presets = local ? @[@4,@8,@12,@16,@24,@32,@48,@64,@80] :
                                   @[@12,@24,@36,@48,@64,@96,@128,@160,@200];
        CGFloat next = [presets.firstObject doubleValue];
        for (NSNumber *value in presets) if (value.doubleValue > size) { next = value.doubleValue; break; }
        size = next;
    }
    if (self.tool == RSEFillBrush) self.fillSize = size;
    else if (local) self.pixelSize = size;
    else self.objectSize = size;
    [self rememberParameters:@{@"diameter":@((NSUInteger)size)}];
    [self refresh];
}
- (void)drawEraserCursor:(CGContextRef)c {
    CGFloat unit = 1/self.scale;
    CGRect ring = rseDab(self.erasePointer,self.eraseSize);
    CGContextSaveGState(c);
    CGContextSetLineDash(c,0,NULL,0);
    CGContextSetLineWidth(c,3*unit);
    CGContextSetRGBStrokeColor(c,0,0,0,.85);
    CGContextStrokeEllipseInRect(c,ring);
    CGContextSetLineWidth(c,unit);
    CGContextSetStrokeColorWithColor(c,NSColor.whiteColor.CGColor);
    CGContextStrokeEllipseInRect(c,ring);
    CGContextRestoreGState(c);
}
- (void)trackEraser:(NSEvent *)event {
    NSPoint view = [self convertPoint:event.locationInWindow fromView:nil];
    CGPoint p = [self point:event];
    BOOL inside = NSPointInRect(view,self.viewport) && NSPointInRect(view,self.frameForImage) &&
        ![self overCaptureUI:view] && [self containsSelectedPoint:p];
    // On hover only the old and new cursor rings need to redraw.
    NSRect frame = self.frameForImage;
    CGFloat scale = self.scale, width = self.eraseSize*scale+10;
    if (self.erasePointerVisible) {
        CGPoint old = CGPointMake(frame.origin.x+self.erasePointer.x*scale,frame.origin.y+self.erasePointer.y*scale);
        [self setNeedsDisplayInRect:rseDab(old,width)];
    }
    self.erasePointerVisible = inside;
    self.erasePointer = p;
    if (inside) [self setNeedsDisplayInRect:rseDab(view,width)];
}
- (void)eraseTo:(CGPoint)p {
    RSEEraseJob *job = self.eraseJob;
    if (!job) return;
    self.erasePointer = p;
    self.erasePointerVisible = [self containsSelectedPoint:p];
    [job extend:p];
    if (job.failed) self.hint.stringValue = rseBarText(@"本次擦除过长或资源不足，未修改标注，请缩短笔迹或改用对象擦",
        @"Erase failed. Annotations are unchanged. Try a shorter stroke or the object eraser.");
    self.needsDisplay = YES;
}
- (void)beginErase:(CGPoint)p {
    if (!rseEraser(self.tool) || self.working || self.editingDrag || self.selecting || self.shapeDraft ||
        self.draft || self.window.attachedSheet || ![self containsSelectedPoint:p]) return;
    self.eraseJob = [[RSEEraseJob alloc] initWithMarks:self.marks crop:self.selection
        shape:self.shape diameter:self.eraseSize local:self.tool == RSEPixelEraser];
    self.eraseJob.source = self.source;
    self.editingDrag = YES;
    [self refresh];
    [self eraseTo:p];
}
- (void)finishErase:(BOOL)commit {
    RSEEraseJob *job = self.eraseJob;
    if (!job) return;
    self.eraseJob = nil;
    self.editingDrag = NO;
    BOOL current = self.source == job.source && self.marks == job.original && self.shape == job.stroke.shape &&
        CGRectEqualToRect(self.selection,job.stroke.crop);
    if (commit && current && !job.failed && job.preview) {
        [self updateMarks:[job.preview copy] picks:nil];
    } else {
        [self refresh];
        if (commit && job.failed)
            self.hint.stringValue = rseBarText(@"本次擦除过长或资源不足，未修改标注，请缩短笔迹或改用对象擦",
                @"Erase failed. Annotations are unchanged. Try a shorter stroke or the object eraser.");
    }
}
- (void)mouseMoved:(NSEvent *)event {
    if (self.shortcutHelp) return;
    if (self.keyCard && !self.loupe) self.keyCard.hidden = NSPointInRect(
        [self convertPoint:event.locationInWindow fromView:nil],self.keyCard.frame);
    if (self.guides || self.temporaryGuides) [self moveGuides:[self convertPoint:event.locationInWindow fromView:nil]];
    if (self.loupeTracking && self.loupeHasFocus && self.canTrackLoupe) {
        [self showLoupeAt:[self convertPoint:event.locationInWindow fromView:nil]];
        return;
    }
    if (self.loupe) [self hideLoupe];
    if (self.eraseTracking && !self.eraseJob) { [self trackEraser:event]; return; }
    if (self.draft.tool != RSEPolyline) { [super mouseMoved:event]; return; }
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    BOOL inside = NSPointInRect(p,self.viewport) && NSPointInRect(p,self.frameForImage) &&
        ![self overCaptureUI:p];
    [self extendPolyline:inside ? [self point:event] : rseLastVertex(self.draft)
                   shift:inside && (event.modifierFlags & NSEventModifierFlagShift) clickCount:0];
}
- (void)mouseExited:(NSEvent *)event {
    self.guideX.hidden = self.guideY.hidden = YES;
    if (!self.shortcutHelp && !self.selecting) self.keyCard.hidden = NO;
    self.parameterWheel = nil;
    if (self.loupeTracking) [self hideLoupe];
    if (self.eraseTracking) {
        self.erasePointerVisible = NO;
        self.needsDisplay = YES;
        return;
    }
    if (self.draft.tool == RSEPolyline) [self extendPolyline:rseLastVertex(self.draft) shift:NO clickCount:0];
    else [super mouseExited:event];
}
- (void)beginMark:(RSEMark *)mark shift:(BOOL)shift {
    self.parameterWheel = nil;
    if (mark.tool == RSEFillBrush) {
        mark.weight = self.fillSize;
        self.erasePointerVisible = YES;
        self.erasePointer = mark.start;
        self.needsDisplay = YES;
    }
    if (rseFigure(mark.tool)) mark.filled = self.figureFilled && mark.tool != RSEHighlightBox;
    if (rseSmoothTool(mark.tool)) mark.smooth = [self smoothDefault:mark.tool];
    if (rseCornerTool(mark.tool)) mark.corners = [self drawingCornersFor:mark.tool];
    if (mark.tool == RSEPolyline) {
        mark.path = [NSMutableArray array];
        self.vertexRedo = [NSMutableArray array];
        self.vertexTracking = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:
            NSTrackingMouseMoved|NSTrackingMouseEnteredAndExited|NSTrackingActiveInKeyWindow|NSTrackingInVisibleRect
            owner:self userInfo:nil];
        [self addTrackingArea:self.vertexTracking];
    }
    if (rseArrowTool(mark.tool)) mark.arrowKind = mark.tool == RSELine ? RSEALine : self.arrowKind;
    mark.dashed = rseDashTool(mark.tool) && self.dashed &&
        (mark.tool != RSEArrow || mark.arrowKind != RSEADart);
    if (mark.tool == RSESpotlight) {
        RSEMark *layer = self.spotLayer;
        if (layer) rseCopySpotStyle(layer,mark);
        else mark.level = [self levelFor:RSESpotlight];
        mark.spotRadius = [[self.toolPresets style:RSESpotlight][@"radiusE5"] doubleValue]/100000.;
        self.parameterWheel = nil;
    } else if (mark.tool == RSELens) mark.level = [self levelFor:RSELens];
    // Freehand and straight strokes are different gestures. Choose once on
    // mouse down; pressing or releasing Shift later cannot discard samples.
    if (mark.tool == RSEHighlight) {
        uint32_t shape = [[self.toolPresets style:RSEHighlight][@"stroke"] unsignedIntValue];
        self.highlighterGesture = rustshot_highlighter_gesture(shape,shift);
        mark.path = self.highlighterGesture == RSEStrokeFreehand ? [NSMutableArray array] : nil;
    } else if (!shift && (mark.tool == RSEPen || rseBrush(mark.tool)))
        mark.path = [NSMutableArray array];
    self.draftPointer = mark.start;
    self.draft = mark;
    if (mark.tool == RSEPolyline) [self refresh];
}
- (void)dragMarkTo:(NSPoint)p shift:(BOOL)shift {
    if (self.draft.tool == RSEPolyline) { [self extendPolyline:p shift:shift clickCount:0]; return; }
    self.draftPointer = p;
    RSEMark *mark = self.draft;
    uint32_t constraint = shift ? rseShiftConstraint(mark.tool) : 0;
    if (rseBrush(mark.tool)) constraint = mark.path ? 0 : RSESnapPen;
    if (!mark.path && mark.tool == RSEPen) constraint = RSESnapPen;
    if (mark.tool == RSEHighlight && !mark.path && (shift || self.highlighterGesture == RSEStrokeLocked))
        constraint = RSESnapDirection;
    NSRect s = self.selection;
    if (constraint) {
        RSEFrame crop = {NSMinX(s),NSMinY(s),NSWidth(s),NSHeight(s)};
        p = rustshot_editor_snap(crop,mark.start,p,constraint);
    } else {
        p.x = MAX(NSMinX(s),MIN(NSMaxX(s),p.x));
        p.y = MAX(NSMinY(s),MIN(NSMaxY(s),p.y));
    }
    if (mark.path && rseBrush(mark.tool)) {
        if (CGPointEqualToPoint(mark.end,p)) return;
        CGRect dab = rseDab(p,rseInkWidth(mark));
        mark.brushBox = CGRectIsEmpty(mark.brushBox) ? dab : CGRectUnion(mark.brushBox,dab);
        if (mark.path.count < 8192) [mark.path addObject:[NSValue valueWithPoint:p]];
        else mark.brushOverflow = YES;
    } else if (mark.path && mark.path.count < 8192) [mark.path addObject:[NSValue valueWithPoint:p]];
    if (mark.tool == RSEPen) mark.penFit = nil;
    mark.end = p;
    if (mark.tool == RSEFillBrush) {
        self.erasePointer = p;
        if (mark.brushOverflow) self.hint.stringValue = rseFillMessage(RSEFillLong);
    }
    self.needsDisplay = YES;
}
- (void)flagsChanged:(NSEvent *)event {
    [self guideFlags:event];
    if (self.shortcutHelp) return;
    self.finishClick = (RSEFinishClick){0};
    BOOL shift = !!(event.modifierFlags & NSEventModifierFlagShift);
    BOOL pressed = shift && !self.loupeShift;
    self.loupeShift = shift;
    if (pressed && self.loupe && self.loupeHasFocus && self.canTrackLoupe &&
        !(event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption))) {
        self.loupeHex = !self.loupeHex;
        [self updateLoupe];
        return;
    }
    if (self.selecting) {
        [self dragRectangleTo:self.cropPointer shift:shift];
        self.needsDisplay = YES;
    } else if (self.editingDrag && (self.resizeGrip || self.rotating)) {
        [self dragPickTo:self.resizePointer shift:(event.modifierFlags & NSEventModifierFlagShift) != 0];
    } else if (self.draft && (rseShiftConstraint(self.draft.tool) ||
               (self.draft.tool == RSEHighlight && self.highlighterGesture == RSEStrokeLine))) {
        [self dragMarkTo:self.draftPointer shift:(event.modifierFlags & NSEventModifierFlagShift) != 0];
    } else [super flagsChanged:event];
}
- (void)mouseDown:(NSEvent *)event {
    [self cancelGuideGesture];
    if (self.shortcutHelp) return;
    self.parameterWheel = nil;
    self.wheelRemainder = 0;
    [self hideLoupe];
    BOOL cancelled = self.captureBar.flyout.propertyContext && self.captureBar.flyout.propertyKind != RSEPopupAngle;
    [self.captureBar dismiss];
    if (cancelled) { self.finishClick = (RSEFinishClick){0}; return; }
    RSEFinishClick previous = self.finishClick;
    self.finishClick = (RSEFinishClick){0};
    if (self.draft.tool == RSEPolyline) {
        NSPoint view = [self convertPoint:event.locationInWindow fromView:nil];
        if (!self.working && !self.window.attachedSheet && NSPointInRect(view,self.viewport) &&
            NSPointInRect(view,self.frameForImage))
            [self extendPolyline:[self point:event] shift:(event.modifierFlags & NSEventModifierFlagShift) != 0
                      clickCount:event.clickCount];
        return;
    }
    if (self.working || self.draft || self.selecting || self.regionDragging || self.editingDrag || self.window.attachedSheet) return;
    if (self.tool == RSEWatermark) {
        [self.watermarkRow finish];
        [self.window makeFirstResponder:self];
        return;
    }
    NSPoint viewPoint = [self convertPoint:event.locationInWindow fromView:nil];
    if (!NSPointInRect(viewPoint,self.viewport)) return;
    NSPoint p = [self point:event];
    NSRect s = self.selection;
    if (self.shapeDraft) {
        if (!NSPointInRect(viewPoint,self.frameForImage)) return;
        if (self.lasso) [self beginLassoAt:p];
        else if (self.shapeDraft.info.polygon) {
            [self stepShape:event.clickCount == 2 ? RSDoubleVertex : RSVertex value:(CGRect){p,CGSizeZero}];
        } else {
            self.anchor = p;
            self.subtract = (event.modifierFlags & NSEventModifierFlagOption) != 0;
            self.regionDragging = YES;
            self.regionPreview = NSZeroRect;
        }
        return;
    }
    if (self.tool == RSEEdit && event.clickCount == 1 &&
        !(event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption)) &&
        NSPointInRect(viewPoint,self.frameForImage) && [self beginTurnAt:p]) return;
    // Preserve dedicated gestures such as editing a label, entering a
    // group, closing a polyline, choosing a color and moving a handle.
    if (self.captureDocument && !self.regionAction && self.canArrangeTools &&
        (self.tool == RSESelect || self.tool == RSEEdit) &&
        !(event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|
                                 NSEventModifierFlagOption|NSEventModifierFlagShift)) &&
        NSPointInRect(viewPoint,self.frameForImage) && [self containsSelectedPoint:p] &&
        (self.tool != RSEEdit || !rseGroupHit(self,p))) {
        if (event.clickCount == 2 && previous.ready && previous.tool == self.tool &&
            event.timestamp >= previous.time && event.timestamp - previous.time <= NSEvent.doubleClickInterval &&
            hypot(viewPoint.x-previous.point.x,viewPoint.y-previous.point.y) <= 5 &&
            previous.revision == self.editRevision && NSEqualRects(previous.crop,s)) {
            [self completeCapture];
            return;
        }
        if (event.clickCount == 1)
            self.finishClick = (RSEFinishClick){YES,NO,self.tool,s,self.editRevision,viewPoint,event.timestamp};
    }
    if (self.tool == RSEEdit) {
        // Keep annotation hits, marquee selection and Shift toggles inside
        // the crop. Only screenshots own exterior drags in object edit mode.
        if (self.canAdjustRectangle && NSPointInRect(viewPoint,self.frameForImage) &&
            !NSPointInRect(p,s)) {
            [self beginRectangleAt:p];
            return;
        }
        if (NSPointInRect(viewPoint,self.frameForImage))
            [self pickAt:p doubleClick:event.clickCount == 2 toggle:(event.modifierFlags & NSEventModifierFlagShift) != 0
                 allowMarquee:event.clickCount == 1];
        else { self.picks = nil; [self refresh]; }
        return;
    }
    if (self.tool == RSESelect || NSIsEmptyRect(s)) {
        if (!NSPointInRect(viewPoint,self.frameForImage)) return;
        [self beginRectangleAt:p];
        return;
    }
    if (![self containsSelectedPoint:p]) return;
    if (rseEraser(self.tool)) { [self beginErase:p]; return; }
    if (self.tool == RSEPicker) {
        CGPoint origin = CGPointMake(floor(p.x),floor(p.y));
        if (rseTouchesMask((CGRect){origin,{1,1}},self.marks,nil)) {
            self.hint.stringValue = rseBarText(@"遮盖、打码、模糊和局部填充区域不读取底图颜色",
                @"Color sampling is disabled under covers, mosaics, blurs and local fills.");
            return;
        }
        CGImageRef pixel = CGImageCreateWithImageInRect((__bridge CGImageRef)self.source,
                                                       (CGRect){origin, {1,1}});
        if (!pixel) return;
        CGContextRef one = rseBitmap(1,1);
        if (one) {
            CGContextDrawImage(one,CGRectMake(0,0,1,1),pixel);
            const uint8_t *rgba = CGBitmapContextGetData(one);
            int a = MAX(1,rgba[3]);
            int r = MIN(255,(rgba[0]*255 + a/2)/a);
            int g = MIN(255,(rgba[1]*255 + a/2)/a);
            int b = MIN(255,(rgba[2]*255 + a/2)/a);
            self.sample = [NSColor colorWithSRGBRed:r/255.0 green:g/255.0 blue:b/255.0 alpha:1];
            // A sampled pixel can color the next tool on this canvas only.
            self.pickedInk = self.sample;
            [self.pendingParameters removeObjectsForKeys:@[@"rgb",@"palette"]];
            [self refresh];
            NSString *hex = [NSString stringWithFormat:@"#%02X%02X%02X",r,g,b];
            BOOL copied = event.clickCount == 2 && rseCopyString(hex);
            self.hint.stringValue = [NSString stringWithFormat:@"%.0f, %.0f    %@    RGB (%d, %d, %d)    %@",
                origin.x,origin.y,hex,r,g,b,copied ?
                    rseBarText(@"已复制",@"Copied") :
                    rseBarText(@"双击复制色值",@"Double-click to copy the color")];
            CGContextRelease(one);
        }
        CGImageRelease(pixel);
        return;
    }
    // Re-editing does not allocate another mark, even at the object limit.
    if (self.tool == RSEText && !(event.modifierFlags &
        (NSEventModifierFlagCommand | NSEventModifierFlagOption | NSEventModifierFlagControl))) {
        if (!NSPointInRect(viewPoint,self.frameForImage)) return;
        if (rseTouchesMask(CGRectMake(floor(p.x),floor(p.y),1,1),self.marks,nil)) return;
        RSEMark *label = rseTextBodyAt(self,p);
        if (label) {
            RSETextPress *press = [[RSETextPress alloc] initWithView:self mark:label point:p creating:NO];
            if (![press current:self]) {
                self.hint.stringValue = rseBarText(@"请先进入组合，并确认文字完整位于选区内且未被遮挡",
                    @"Enter the group and make sure the entire label is visible and unprotected.");
                return;
            }
            self.textPress = press;
            self.editingDrag = YES;
            self.needsDisplay = YES;
            return;
        }
    }
    if (self.marks.count >= 256) { self.hint.stringValue = rseBarText(@"标注已达上限，请先保存。",
        @"Annotation limit reached. Save the image first."); return; }
    RSEMark *mark = [RSEMark new];
    mark.tool = self.tool;
    mark.weight = self.weight;
    [self applyInkToMark:mark];
    mark.start = mark.end = p;
    if (self.tool == RSEText) {
        if (!NSPointInRect(viewPoint,self.frameForImage) ||
            rseTouchesMask(CGRectMake(floor(p.x),floor(p.y),1,1),self.marks,nil)) return;
        RSETextPress *press = [[RSETextPress alloc] initWithView:self mark:mark point:p creating:YES];
        if (![press current:self]) return;
        self.textPress = press;
        self.editingDrag = YES;
    } else if (self.tool == RSENumber) {
        NSInteger n = 1;
        for (RSEMark *m in self.marks) if (m.tool == RSENumber) n = MAX(n,m.label.integerValue+1);
        mark.label = @(n).stringValue;
        [self commit:mark];
    } else {
        [self beginMark:mark shift:(event.modifierFlags & NSEventModifierFlagShift) != 0];
    }
}
- (void)dragRectangleTo:(NSPoint)p {
    [self dragRectangleTo:p shift:NO];
}
- (void)dragRectangleTo:(NSPoint)p shift:(BOOL)shift {
    NSRect f = self.full;
    self.cropPointer = p;
    if (self.cropEdges) {
        NSRect s = self.selection;
        RSEFrame frame = {NSMinX(s),NSMinY(s),NSWidth(s),NSHeight(s)};
        self.rectanglePreview = rseRect(rustshot_editor_resize_crop(frame,self.cropEdges,self.anchor,p,
            NSWidth(f),NSHeight(f),shift));
    } else if (self.moving) {
        NSRect r = self.selection;
        r.origin.x = round(MAX(0,MIN(NSWidth(f)-NSWidth(r),r.origin.x+p.x-self.anchor.x)));
        r.origin.y = round(MAX(0,MIN(NSHeight(f)-NSHeight(r),r.origin.y+p.y-self.anchor.y)));
        self.rectanglePreview = r;
    } else {
        if (shift) p = rustshot_editor_snap((RSEFrame){0,0,NSWidth(f),NSHeight(f)},self.anchor,p,RSESnapSquare);
        self.rectanglePreview = rseRect(rustshot_editor_crop(self.anchor.x,self.anchor.y,p.x,p.y,NSWidth(f),NSHeight(f)));
    }
}
- (void)mouseDragged:(NSEvent *)event {
    if (self.shortcutHelp) return;
    if (self.guides || self.temporaryGuides) [self moveGuides:[self convertPoint:event.locationInWindow fromView:nil]];
    if (event.type == NSEventTypeLeftMouseDragged) self.finishClick = (RSEFinishClick){0};
    NSPoint p = [self point:event];
    if (self.eraseJob) { [self eraseTo:p]; return; }
    if (self.regionDragging) {
        if (self.lasso) {
            [self.lasso append:p];
            self.needsDisplay = YES;
            return;
        }
        NSRect f = self.full;
        self.regionPreview = rseRect(rustshot_editor_crop(self.anchor.x,self.anchor.y,p.x,p.y,NSWidth(f),NSHeight(f)));
        self.needsDisplay = YES;
        return;
    }
    if (self.editingDrag) {
        [self dragPickTo:p shift:(event.modifierFlags & NSEventModifierFlagShift) != 0];
        return;
    }
    if (self.selecting) {
        [self dragRectangleTo:p shift:(event.modifierFlags & NSEventModifierFlagShift) != 0];
    } else if (self.draft) {
        [self dragMarkTo:p shift:(event.modifierFlags & NSEventModifierFlagShift) != 0];
    }
    self.needsDisplay = YES;
}
- (void)finishSelection {
    NSRect crop = self.rectanglePreview;
    BOOL newCrop = !self.moving && !self.cropEdges && !NSIsEmptyRect(crop);
    [self resetRectangleDrag];
    if (newCrop) self.bar.hidden = self.hint.hidden = NO;
    if (NSIsEmptyRect(crop)) return;
    if (self.regionAction && (self.working || self.saving || self.scrolling || self.window.attachedSheet ||
        (self.source && !NSContainsRect(self.full,crop)))) return;
    RSERegionAction *request = NSIsEmptyRect(self.selection) ? self.regionAction : nil;
    // Consume before invoking any clipboard, pin or save service. Failure
    // leaves an ordinary editable selection, never another armed drag.
    self.regionAction = nil;
    [self commitRectangle:crop];
    if (request) [self runRegion:request];
}
- (void)mouseUp:(NSEvent *)event {
    RSEFinishClick click = self.finishClick;
    if (click.down) {
        click.down = NO;
        click.ready = event.clickCount == 1 && (!self.editingDrag || self.marquee) &&
            !self.window.attachedSheet && [self containsSelectedPoint:[self point:event]];
        self.finishClick = click;
        if (click.ready && self.selecting) {
            // A click near a grip must not trim the capture before the
            // second click. Any real drag already disarmed this branch.
            [self finishSelection];
            [self refresh];
            return;
        }
    }
    if (self.eraseJob) {
        [self eraseTo:[self point:event]];
        [self finishErase:YES];
        return;
    }
    if (self.draft.tool == RSEPolyline) return;
    if (self.regionDragging) {
        [self mouseDragged:event];
        if (self.lasso) { [self finishLassoStroke:YES]; return; }
        self.regionDragging = NO;
        if (!NSIsEmptyRect(self.regionPreview))
            [self stepShape:self.subtract ? RSRemoveArea : RSAddArea value:self.regionPreview];
        else [self refresh];
        return;
    }
    if (self.editingDrag) {
        [self dragPickTo:[self point:event] shift:(event.modifierFlags & NSEventModifierFlagShift) != 0];
        if (self.editingDrag) [self finishDrag:YES];
        return;
    }
    if (!self.selecting && !self.draft) return;
    [self mouseDragged:event];
    if (self.selecting) {
        BOOL automatic = self.regionAction != nil;
        [self finishSelection];
        if (self.working || (automatic && !self.regionAction)) return;
    } else {
        if ((rseFigure(self.draft.tool) && CGRectIsEmpty(rseBounds(self.draft))) ||
            (rseArrowTool(self.draft.tool) && rseaDist(self.draft.start,self.draft.end) < 1)) {
            self.draft = nil;
            [self refresh];
            return;
        }
        if (rseFillTool(self.draft.tool)) {
            [self fillArea:rseBounds(self.draft)];
            return;
        }
        if (rseFilter(self.draft.tool)) { [self finishFilter]; return; }
        [self commit:self.draft];
        return;
    }
    [self refresh];
}
- (BOOL)ordinaryCrop {
    return self.overlay && !self.shape && !self.shapeDraft && !self.regionAction &&
        !self.flowOutput && !self.privateFlow && !self.stitchBase && !self.derivedDisplay;
}
- (void)reselectCrop {
    self.picks = nil;
    self.groupScope = nil;
    self.tool = RSESelect;
    [self.window invalidateCursorRectsForView:self];
    if (!self.shape) { self.copiedOutput = nil; self.selection = NSZeroRect; }
    if (self.ordinaryCrop) self.bar.hidden = self.hint.hidden = NO;
    [self refresh];
}
- (void)chooseHiddenToolbarCommand:(NSMenuItem *)item {
    if (!item.enabled || !self.ordinaryCrop || !self.canUseViewCommands || !self.bar.hidden ||
        (self.window && (!self.window.isKeyWindow || self.window.contentView != self)) ||
        ![item.representedObject isEqual:self.annotationContext]) return;
    if (item.tag == RSERecoverBar) {
        self.bar.hidden = self.hint.hidden = NO;
        [self refresh];
    } else if (item.tag == RSEReselectCrop) [self reselectCrop];
    else if (item.tag == RSECancelCrop) [self invoke:RSECancel];
}
- (NSMenu *)hiddenToolbarMenu {
    if (!self.ordinaryCrop || !self.canUseViewCommands || !self.bar.hidden ||
        (self.tool != RSEEdit && self.tool != RSESelect) || NSIsEmptyRect(self.selection)) return nil;
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    NSArray *titles = @[rseBarText(@"显示工具栏",@"Show toolbar"),rseBarText(@"重新选择",@"Reselect"),
                        rseBarText(@"取消截图",@"Cancel capture")];
    NSInteger actions[] = {RSERecoverBar,RSEReselectCrop,RSECancelCrop};
    NSArray *snapshot = self.annotationContext;
    for (NSInteger i=0;i<3;++i) {
        NSMenuItem *item = [menu addItemWithTitle:titles[i] action:@selector(chooseHiddenToolbarCommand:) keyEquivalent:@""];
        item.tag = actions[i];
        item.target = self;
        item.representedObject = snapshot;
    }
    return menu;
}
- (void)rightMouseDown:(NSEvent *)event {
    [self cancelGuideGesture];
    if (self.shortcutHelp) return;
    self.finishClick = (RSEFinishClick){0};
    if (self.captureBar.flyout) { [self.captureBar dismiss]; return; }
    if (self.eraseJob) { [self finishErase:NO]; return; }
    if (rseFigure(self.draft.tool) || self.draft.tool == RSEHighlight || self.draft.tool == RSESpotlight) { [self invoke:RSECancel]; return; }
    if (self.fillJob || rseFillTool(self.draft.tool) || rseFilter(self.draft.tool)) { [self invoke:RSECancel]; return; }
    if (self.working || self.selecting || self.draft || self.window.attachedSheet) return;
    if (self.shapeDraft) {
        RSShapeInfo info = self.shapeDraft.info;
        if (!self.regionDragging && (info.polygon ? info.count >= 3 : info.outputWidth > 0))
            [self finishShape];
        else [self endShapeDraft];
        return;
    }
    if (self.editingDrag) { [self finishDrag:NO]; return; }
    if (event && self.ordinaryCrop) {
        if (!self.canUseViewCommands) return;
        NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
        BOOL inside = NSContainsRect(self.full,self.selection) && NSPointInRect(point,self.screenSelection);
        switch (rustshot_capture_right_click(!NSIsEmptyRect(self.selection),inside,
                self.tool == RSEEdit || self.tool == RSESelect,self.bar.hidden)) {
            case RSEKeepCrop: return;
            case RSECancelCrop: [self invoke:RSECancel]; return;
            case RSERecoverBar:
                if (self.window) [NSMenu popUpContextMenu:self.hiddenToolbarMenu withEvent:event forView:self];
                return;
            case RSEReselectCrop: break;
            default: return;
        }
    }
    [self reselectCrop];
}
- (BOOL)plainSmartCapture {
    // OCR sees the composite. A filter may sample the source only if the
    // two are identical, on an ordinary screen capture with no private flow.
    return self.ordinaryCrop && self.captureDocument && !self.automatic && !self.stitchJob &&
        !self.applyToPin && !self.pinAccess && !self.watermark && !rsfEnabled(self.finishStyle) &&
        !self.marks.count && !self.history.count && !self.undone.count &&
        NSWidth(self.selection)*NSHeight(self.selection) <= 10000000;
}
- (RSESmartPass *)prepareSmart {
    if (self.working || self.smartPass || self.saving || self.scrolling || self.editingDrag ||
        self.selecting || self.regionDragging || self.shapeDraft || self.draft || self.window.attachedSheet ||
        !self.source || NSIsEmptyRect(self.selection) || !NSContainsRect(self.full,self.selection)) return nil;
    if (self.shape && !self.shape.info.polygon) {
        self.hint.stringValue = rseBarText(@"多孔选区请先用 ⌘J 拼接并编辑，在成品上使用智能打码",
            @"Press ⌘J to stitch the regions, then use Smart redaction on the stitched image.");
        return nil;
    }
    if (self.marks.count >= 256) {
        self.hint.stringValue = rseBarText(@"标注已达 256 项上限，请先减少标注",@"Limit of 256 annotations. Remove some first.");
        return nil;
    }
    if (NSWidth(self.selection)*NSHeight(self.selection) > 40000000) {
        self.hint.stringValue = rseBarText(@"智能打码最多识别 4000 万像素，请缩小选区",
            @"Smart redaction supports up to 40 megapixels. Select a smaller area.");
        return nil;
    }
    RSESmartPass *pass = [RSESmartPass new];
    pass.source = self.source;
    pass.crop = self.selection;
    pass.shape = self.shape;
    pass.marks = self.marks;
    pass.watermark = self.watermark;
    pass.revision = self.editRevision;
    if (self.plainSmartCapture) {
        pass.opacityCheck = [RSEFillJob new];
        pass.opacityCheck.source = self.source;
        __weak RSECanvas *weak = self;
        __weak RSESmartPass *ticket = pass;
        pass.effectCurrent = ^BOOL {
            RSECanvas *v = weak;
            return [v smartCurrent:ticket] && v.plainSmartCapture;
        };
        pass.fillSample = ^BOOL(CGRect target, CGRect *sample) {
            RSECanvas *v = weak;
            return v && [v checkFill:target sample:sample] == RSEFillOK;
        };
    }
    self.smartPass = pass;
    self.working = YES;
    self.bar.hidden = self.hint.hidden = NO;
    [self refresh];
    self.hint.stringValue = rseBarText(@"正在本机查找邮箱、电话和身份证号…    Esc 取消",
        @"Checking for emails, phone numbers and ID numbers on this Mac…    Esc Cancel");
    return pass;
}
- (BOOL)smartCurrent:(RSESmartPass *)pass {
    return pass && self.smartPass == pass && self.working && !pass.cancelled &&
        self.editRevision == pass.revision && !self.pinAccess.revoked &&
        self.source == pass.source && self.marks == pass.marks && self.watermark == pass.watermark &&
        self.shape == pass.shape && NSEqualRects(self.selection,pass.crop) &&
        !self.draft && !self.shapeDraft && !self.editingDrag && !self.selecting;
}
- (void)cancelSmart {
    RSESmartPass *pass = self.smartPass;
    if (!pass || pass.cancelled) return;
    pass.cancelled = YES;
    [pass.request cancel];
    pass.opacityCheck.cancelled = YES;
    [self refresh];
    self.hint.stringValue = rseBarText(@"正在取消智能打码…",@"Canceling smart redaction…");
}
// Only this path can change the model. All checked covers go into one history
// item, using the ordinary protection, redo and copy-invalidation rules.
- (void)finishSmart:(RSESmartPass *)pass apply:(BOOL)apply message:(NSString *)message {
    if (!pass || self.smartPass != pass) return;
    BOOL current = [self smartCurrent:pass];
    BOOL filtered = pass.preview != nil;
    if (filtered && apply && (!pass.preview.confirmed || !pass.previewCurrent)) current = NO;
    NSArray *covers = current && apply ? (filtered ? pass.preview.marks : pass.selection) : nil;
    [pass.reading endReview];
    // A dismissing sheet may survive until the next run loop. Drop the
    // immutable image and cached effects as soon as the worker has retired.
    pass.source = pass.marks = nil;
    pass.shape = nil;
    pass.watermark = nil;
    pass.reading = nil;
    pass.covers = nil;
    pass.opacityCheck = nil;
    pass.preview = nil;
    pass.effectCurrent = nil;
    pass.fillSample = nil;
    self.smartPass = nil;
    self.working = NO;
    if (!current && !pass.cancelled) message = rseBarText(@"画面已变化，智能打码结果已丢弃",
        @"The image changed. Smart redaction results were discarded.");
    else if (covers.count && self.marks.count + covers.count > 256)
        message = rseBarText(@"标注超过 256 项，未添加遮盖",@"The 256-annotation limit would be exceeded. No covers were added.");
    else if (covers.count) {
        NSArray *next = [self.marks arrayByAddingObjectsFromArray:covers];
        [self updateMarks:next picks:nil];
        if ([self.marks isEqualToArray:next])
            self.hint.stringValue = filtered ? rseBarText(@"已应用预览效果，仍可能辨认文字。隐私内容请用实心遮盖。⌘Z 撤销",
                @"Preview applied. Text may still be readable. Use solid covers for privacy. ⌘Z Undo") :
                rseBarText(@"已添加实心遮盖    请检查是否遗漏    ⌘Z 整批撤销",
                @"Solid covers added. Check for missed items.    ⌘Z Undo this batch");
        return;
    }
    [self refresh];
    self.hint.stringValue = message ?: rseBarText(@"已取消智能打码，未修改图片",@"Smart redaction canceled. The image is unchanged.");
}
- (void)reviewSmart:(RSESmartPass *)pass result:(RSPinReading *)result {
    if (self.smartPass != pass) return;
    pass.request = nil;
    NSWindow *owner = self.window;
    if (![self smartCurrent:pass] || !owner || owner != rseWindow || owner.contentView != self ||
        !owner.visible || owner.miniaturized || owner.attachedSheet) {
        [self finishSmart:pass apply:NO message:nil];
        return;
    }
    if (![pass prepareReview:result]) {
        NSString *error = !result ?
            rseBarText(@"本机识别失败或文字过多，请缩小选区重试",@"Local recognition failed or found too much text. Try a smaller area.") :
            result.canReview || result.incomplete ?
                rseBarText(@"候选位置不完整或超过 128 项，未添加遮盖，请缩小选区重试",
                    @"Some positions are missing or there are over 128 matches. No covers were added. Try a smaller area.") :
            rseBarText(@"未找到邮箱、电话或身份证号。识别可能遗漏，请手动检查",
                @"No emails, phone numbers or ID numbers found. Check manually for missed items.");
        [self finishSmart:pass apply:NO message:error];
        return;
    }
    [self refresh];
    self.hint.stringValue = rseBarText(@"请检查候选，确认后才会添加遮盖",@"Review the matches and confirm before adding covers.");
    NSRect available = owner.screen.visibleFrame;
    NSRect frame = NSMakeRect(0,0,MAX(560,MIN(900,NSWidth(available)-60)),
                                MAX(300,MIN(580,NSHeight(available)-120)));
    NSPanel *sheet = [[NSPanel alloc] initWithContentRect:frame styleMask:NSWindowStyleMaskTitled
        backing:NSBackingStoreBuffered defer:NO];
    sheet.title = rseBarText(@"智能打码 · 本机识别",@"Smart Redaction · On-Device Recognition");
    sheet.restorable = NO;
    sheet.releasedWhenClosed = NO;
    sheet.hidesOnDeactivate = NO;
    sheet.sharingType = NSWindowSharingNone;
    sheet.contentView = [[RSESmartSheet alloc] initWithFrame:frame pass:pass];
    __weak RSECanvas *weak = self;
    [owner beginSheet:sheet completionHandler:^(NSModalResponse response) {
        RSECanvas *canvas = weak;
        if (!canvas || canvas.smartPass != pass) return;
        NSWindow *window = canvas.window;
        BOOL valid = window && window == rseWindow && window.contentView == canvas;
        [canvas finishSmart:pass apply:valid && response == NSModalResponseOK message:nil];
        if (valid) [window makeFirstResponder:canvas];
    }];
}
- (void)startSmart {
    if (!self.window || self.window != rseWindow || self.window.contentView != self) return;
    RSESmartPass *pass = [self prepareSmart];
    if (!pass) return;
    VNRecognizeTextRequest *request = [VNRecognizeTextRequest new];
    request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
    request.recognitionLanguages = @[@"zh-Hans",@"en-US"];
    request.usesLanguageCorrection = NO;
    pass.request = request;
    __weak RSECanvas *weak = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            RSPinReading *reading = nil;
            @try {
                id pixels = pass.renderInput;
                if (pixels && !pass.cancelled) reading = rsReadSensitive((__bridge CGImageRef)pixels,request);
                if (reading.canReview && pass.opacityCheck && !pass.cancelled)
                    pass.opacityCheck.knownOpaque = rseCheckOpaque(pass.opacityCheck) == RSEFillOK;
            } @catch (NSException *e) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                [weak reviewSmart:pass result:reading];
            });
        }
    });
}
- (void)showFind:(RSEFindPass *)pass reading:(RSPinReading *)reading pixels:(id)pixels
             text:(NSString *)text paragraphPlan:(NSData *)plan {
    NSWindow *owner = self.window;
    if (!owner || owner != rseWindow || owner.contentView != self || !owner.visible ||
        owner.miniaturized || owner.attachedSheet || !pass.current) return;
    NSRect available = owner.screen.visibleFrame;
    NSRect frame = NSMakeRect(0,0,MAX(620,MIN(980,NSWidth(available)-48)),
                                 MAX(300,MIN(610,NSHeight(available)-112)));
    RSEFindForm *form = [[RSEFindForm alloc] initWithFrame:frame pass:pass pixels:pixels
        reading:reading text:text plan:plan];
    NSPanel *sheet = [[NSPanel alloc] initWithContentRect:frame styleMask:NSWindowStyleMaskTitled
        backing:NSBackingStoreBuffered defer:NO];
    sheet.title = rseBarText(@"识别结果 · 在原图查找",@"Recognition Results · Find on Image");
    sheet.restorable = NO;
    sheet.releasedWhenClosed = NO;
    sheet.hidesOnDeactivate = NO;
    sheet.sharingType = NSWindowSharingNone;
    sheet.contentView = form;
    sheet.initialFirstResponder = form.search;
    [owner beginSheet:sheet completionHandler:^(NSModalResponse response) {
        @try {
            RSECanvas *canvas = pass.owner;
            NSWindow *window = canvas.window;
            if (!window || window != rseWindow || window.contentView != canvas) return;
            [window makeFirstResponder:canvas];
            if (response == NSModalResponseCancel) return;
            if (!pass.current) {
                canvas.hint.stringValue = rseBarText(@"画面已变化，请重新识别。",@"The image changed. Recognize the text again.");
                return;
            }
            if (response == RSEFindMark) {
                if (!window.visible || window.miniaturized) return;
                canvas.hint.stringValue = [form applyHighlights] ?
                    rseBarText(@"已标记全部匹配项    ⌘Z 整批撤销",@"All matches marked    ⌘Z Undo this batch") :
                    rseBarText(@"未添加标记，请重新识别。",@"No marks added. Recognize the text again.");
                return;
            }
            if (response == RSEFindCopy && form.publisher.published) [canvas closeAfterOutput];
        } @finally { [form discard]; }
    }];
}
- (void)showText:(NSString *)text paragraphPlan:(NSData *)plan notice:(NSString *)notice {
    if (!text.length) {
        self.hint.stringValue = text ?
            rseBarText(@"选区中没有识别到内容",@"No content recognized in this area.") :
            rseBarText(@"无法识别，请缩小选区后重试",@"Recognition failed. Try a smaller area.");
        return;
    }
    NSAlert *alert = [NSAlert new];
    alert.messageText = rseBarText(@"识别结果",@"Recognition Results");
    NSView *accessory = [[NSView alloc] initWithFrame:NSMakeRect(0,0,400,250)];
    NSScrollView *pane = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,40,400,210)];
    pane.hasVerticalScroller = YES;
    RSERecognitionField *field = [[RSERecognitionField alloc] initWithFrame:pane.bounds];
    field.richText = NO;
    field.verticallyResizable = YES;
    field.autoresizingMask = NSViewWidthSizable;
    field.textContainer.widthTracksTextView = YES;
    field.font = [NSFont systemFontOfSize:15];
    field.string = text;
    pane.documentView = field;
    [accessory addSubview:pane];
    NSTextField *status = [NSTextField wrappingLabelWithString:@""];
    status.frame = NSMakeRect(0,0,400,36);
    status.font = [NSFont systemFontOfSize:12];
    status.stringValue = rseBarText(@"仅复制选中文字请用 ⌘C。",@"Use ⌘C to copy only the selected text.");
    [accessory addSubview:status];
    alert.accessoryView = accessory;
    NSString *copyTitle = rseBarText(@"复制文字",@"Copy Text");
    NSString *backTitle = rseBarText(@"返回标注",@"Back to Editor");
    NSButton *copy;
    if (notice.length) {
        // A stale automatic copy can be retried only by explicit user action.
        alert.informativeText = notice;
        [alert addButtonWithTitle:backTitle].keyEquivalent = @"\e";
        copy = [alert addButtonWithTitle:copyTitle];
        copy.keyEquivalent = @"";
    } else {
        copy = [alert addButtonWithTitle:copyTitle];
        [alert addButtonWithTitle:backTitle].keyEquivalent = @"\e";
    }
    if (plan.length && plan.length == text.length) {
        field.recognized = text;
        field.plan = plan;
        field.joinButton = [alert addButtonWithTitle:rseBarText(@"段落复制",@"Join Lines")];
        field.joinButton.keyEquivalent = @"c";
        field.joinButton.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagOption;
        alert.informativeText = rseBarText(@"复制文字保留换行。段落复制仅合并选中文字或全文中的同段折行，修改后请使用复制文字。",
            @"Copy Text keeps line breaks. Join Lines merges wrapped lines in the selection or full text. Use Copy Text after edits.");
    }
    RSERecognitionCopy *publisher = [RSERecognitionCopy new];
    publisher.pass = [[RSEFindPass alloc] initWithCanvas:self];
    publisher.field = field;
    publisher.status = status;
    [alert beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result) {
        if (result == RSEFindCopy && publisher.published && publisher.pass.current &&
            self.window && self.window == rseWindow && self.window.contentView == self) [self closeAfterOutput];
    }];
    // NSAlert installs its own dismiss actions during layout. Leave Back alone.
    copy.target = publisher;
    copy.action = @selector(publish:);
    field.joinButton.target = publisher;
    field.joinButton.action = @selector(publish:);
}
- (void)save:(NSData *)png {
    if (!self.window || self.saving || self.window.attachedSheet) return;
    self.saving = self.working = YES;
    [self refresh];
    self.hint.stringValue = rseBarText(@"正在准备另存图片…",@"Preparing to save the image…");
    uint64_t generation = self.outputScreenGeneration;
    rsqSaveImageAsPolicy(png,self.window,!self.privateFlow,^BOOL {
        return self.window && self.window == rseWindow && self.window.contentView == self && self.saving &&
            [self matchesScreenGeneration:generation];
    },^(NSURL *saved, NSString *error) {
        self.saving = self.working = NO;
        if (!self.window || self.window != rseWindow || self.window.contentView != self) return;
        [self refresh];
        if (saved) [self closeAfterOutput];
        else if (error) self.hint.stringValue = error;
    });
}
- (BOOL)acceptRender {
    self.rendering = NO;
    if (!self.renderCancelled) return YES;
    self.renderCancelled = self.working = NO;
    [self refresh];
    self.hint.stringValue = rseBarText(@"已取消输出，当前画面已保留",@"Export canceled. The current image is unchanged.");
    return NO;
}
- (NSPasteboard *)pairedPasteboard { return NSPasteboard.generalPasteboard; }

- (NSInteger)expectedChangeCount:(NSPasteboard *)board {
    if (!board) return -1;
    NSInteger current = board.changeCount;
    return self.automatic.guardBoard && current != self.automatic.clipboardVersion ? -1 : current;
}

- (uint64_t)currentScreenGeneration { return rseScreenGeneration(self.derivedDisplay ?: self.displayID); }
- (uint64_t)outputScreenGeneration {
    return (self.flowOutput || self.derivedDisplay) ? self.screenGeneration : 0;
}
- (BOOL)matchesScreenGeneration:(uint64_t)generation {
    if (!generation) return !self.derivedDisplay;
    return self.screenGeneration == generation && self.currentScreenGeneration == generation;
}
- (void)recordOutputIn:(RSERegionMemory *)memory {
    if (!self.screenGeneration || (!self.displayID && !self.derivedDisplay)) return;
    @try {
        if (![self matchesScreenGeneration:self.screenGeneration]) return;
        // Never replay the desktop behind an earlier privacy layer or
        // reinterpret stitched/scrolled image coordinates as screen pixels.
        if (self.derivedDisplay) { [memory forget]; return; }
        BOOL safe = !self.shape && !self.stitchBase && !rseWindow.parked.hasResultEdits &&
            !rseSensitivePin(self.marks,nil,NO,NO,self.selection,self.full);
        [memory remember:safe ? self.selection : NSZeroRect size:self.full.size display:self.displayID];
    } @catch (NSException *e) { [memory forget]; }
}
- (void)closeAfterOutput {
    if (self.window == rseWindow && rseWindow.contentView == self) [self recordOutputIn:rseSession];
    [self.window close];
}

// Only the first automatic execution carries the original clipboard ticket.
// An explicit retry is a new authorization, subject to the output receipt.
- (void)runRegion:(RSERegionAction *)request {
    if (!request || self.working || self.saving || self.scrolling || self.window.attachedSheet ||
        NSIsEmptyRect(self.selection)) return;
    if (request.generation && request.generation != self.currentScreenGeneration) {
        [self refresh];
        self.hint.stringValue = rseBarText(@"显示器已变更，未自动输出。请取消后重新截图。",
            @"Display changed. Automatic action stopped. Cancel and take a new screenshot.");
        return;
    }
    self.automatic = request;
    @try {
        [self renderTool:request.output quickOptions:request.options directText:request.output == RSERecognize];
    } @finally { self.automatic = nil; }
}

- (BOOL)placePin:(id)pixels png:(NSData *)png document:(RSEPinDocument *)document sensitive:(BOOL)sensitive {
    return pixels && !self.pinAccess.revoked &&
        rustshot_macos_pin_document((__bridge CGImageRef)pixels,png,document,sensitive) == 0;
}

- (void)saveCopiedOutput:(RSQOptions *)options thenPin:(void (^)(void))pin {
    RSECopiedOutput *output = self.copiedOutput;
    if (!output || !output.current() || !rseWindow || self.window != rseWindow ||
        rseWindow.contentView != self || self.window.attachedSheet) {
        self.copiedOutput = nil;
        self.saving = self.working = NO;
        [self refresh];
        self.hint.stringValue = rseBarText(@"画面已变化，请核对后重新输出。",@"Image changed. Review it before exporting again.");
        return;
    }
    self.bar.hidden = self.hint.hidden = NO;
    if (output.published) {
        if (pin && output.verified) { pin(); return; }
        self.saving = self.working = NO;
        [self refresh];
        self.hint.stringValue = rseBarText(@"文件已写入，请先核对目录。另存副本请按 ⌘S。",
            @"File already written. Check the folder first. Use ⌘S for a separate copy.");
        return;
    }
    self.saving = self.working = YES;
    [self refresh];
    self.hint.stringValue = output.copied ?
        rseBarText(@"已复制，正在快速保存…",@"Copied. Saving to the Quick Save folder…") :
        rseBarText(@"正在快速保存，成功后贴图…",@"Saving before pinning…");
    rsqSaveReport(output.png,options,^(NSURL *url, NSString *failure, BOOL published) {
        self.saving = self.working = NO;
        if (!rseWindow || self.window != rseWindow || rseWindow.contentView != self) return;
        if (output != self.copiedOutput || !output.current()) {
            self.copiedOutput = nil;
            [self refresh];
            self.hint.stringValue = published ?
                rseBarText(@"已写入之前的图片，请检查保存目录。",@"Earlier image written. Check the save folder.") :
                rseBarText(@"快存失败。请核对当前图片。",@"Quick Save failed. Review the current image.");
            return;
        }
        output.published = published;
        output.verified = url != nil;
        if (published) output.png = nil;
        if (url) {
            if (pin) { pin(); return; }
            self.copiedOutput = nil;
            [self closeAfterOutput];
            return;
        }
        if (!published && !output.copied) self.copiedOutput = nil;
        [self refresh];
        if (pin) {
            NSString *prefix = output.copied ? rseBarText(@"已复制。",@"Copied. ") : @"";
            self.hint.stringValue = [prefix stringByAppendingString:published ?
                rseBarText(@"文件已写入但位置无法确认，未贴图。请核对目录或按 ⌘P 单独贴图。",
                    @"File written but unverified. Check the folder or use ⌘P to pin only.") :
                rseBarText(@"快存失败，未贴图。检查目录后按 ↩ 重试剩余步骤。",
                    @"Quick Save failed. Nothing pinned. Check the folder, then press Return to retry the remaining steps.")];
        } else self.hint.stringValue = published ?
            rseBarText(@"已复制，文件已写入但位置无法确认。请核对目录，未登记图库。",
                @"Copied. File location unverified. Check the folder. No gallery entry added.") :
            rseBarText(@"已复制，快存失败。检查保存设置后按 ⇧⌘↩ 只重试保存，或按 ⌘S 另存为。",
                @"Copied. Quick Save failed. Check settings, then ⇧⌘↩ to retry saving only or ⌘S for Save As.");
        self.hint.toolTip = failure;
    });
}

- (void)renderTool:(RSETool)tool quickOptions:(RSQOptions *)options directText:(BOOL)directText {
    uint64_t generation = self.outputScreenGeneration;
    if (![self matchesScreenGeneration:generation]) {
        [self refresh];
        self.hint.stringValue = rseBarText(@"显示器已变更。请取消后重新截图。",
            @"Display changed. Cancel and take a new screenshot.");
        return;
    }
    if (tool == RSECopyTable || tool == RSECopyQR || tool == RSEOpenQR) {
        rseDirectRecognition(self,tool);
        return;
    }
    BOOL pairPin = rsePinPair(tool);
    BOOL savePin = pairPin && rseQuickOutput(tool);
    BOOL paired = tool == RSECopyAndSave || pairPin;
    RSECopiedOutput *receipt = nil;
    if ((rseQuickOutput(tool) || pairPin) && self.copiedOutput) {
        if (!self.copiedOutput.current()) self.copiedOutput = nil;
        else if (pairPin || (tool == RSECopyAndSave && self.copiedOutput.canFinishWithCopy))
            receipt = self.copiedOutput;
        else { [self saveCopiedOutput:options thenPin:nil]; return; }
    }
    if (savePin && receipt.published && !receipt.verified) {
        [self saveCopiedOutput:options thenPin:nil];
        return;
    }
    // Switching from a failed Save & Pin to Copy & Save must neither pin
    // nor publish a second file. Re-render only the unchanged document.
    BOOL copyOnly = tool == RSECopyAndSave && receipt.canFinishWithCopy;
    BOOL needCopy = paired && rseClipboardOutput(tool) && !receipt.copied;
    int64_t version = -1;
    NSPasteboard *board = nil;
    if (needCopy || tool == RSECopy || directText) {
        @try {
            board = self.pairedPasteboard;
            version = [self expectedChangeCount:board];
        } @catch (NSException *error) {}
        if (version < 0) {
            [self refresh];
            self.hint.stringValue = rseBarText(@"剪贴板已变化或不可用，未执行。请核对后重试。",
                @"Clipboard changed or unavailable. Nothing done. Review before retrying.");
            return;
        }
    }
    BOOL analyze = tool == RSERecognize || tool == RSECode || tool == RSETable;
    RSEFindPass *find = tool == RSERecognize && !directText ? [[RSEFindPass alloc] initWithCanvas:self] : nil;
    BOOL quick = tool == RSEQuickSave;
    BOOL apply = tool == RSEApplyPin;
    BOOL pinOutput = apply || tool == RSEPin || pairPin;
    self.saving = quick;
    self.rendering = YES;
    self.renderCancelled = NO;
    if (quick || paired) self.bar.hidden = self.hint.hidden = NO;
    self.working = YES;
    [self refresh];
    self.hint.stringValue = copyOnly ? rseBarText(@"已快存，正在复制…",@"Already saved. Copying…") :
        receipt ? rseBarText(@"正在重试未完成的步骤…",@"Retrying the remaining steps…") :
        savePin ? [NSString stringWithFormat:@"%@…",rseFlowName(tool)] :
        pairPin ? rseBarText(@"正在生成图片，准备复制并贴图…",@"Preparing to copy and pin…") : paired ?
        rseBarText(@"正在生成图片，准备复制并快存…",@"Preparing to copy and Quick Save…") : quick ?
        rseBarText(@"正在快速保存…",@"Saving to the Quick Save folder…") : analyze ?
        rseBarText(@"正在本机识别…",@"Recognizing on this Mac…") :
        rseBarText(@"正在生成图片…",@"Rendering image…");
    NSRect crop = self.selection;
    RSShape *shape = self.shape;
    id source = self.source;
    NSArray *marks = self.marks;
    RSWatermark *watermark = self.watermark;
    RSFStyle finish = self.finishStyle;
    NSUInteger revision = self.editRevision;
    BOOL sensitive = pinOutput && (rseSensitivePin(marks,shape,self.stitchBase != nil,apply,crop,self.full) ||
        ((RSEWindow *)self.window).parked.hasResultEdits || (apply && (watermark || rsfEnabled(finish))));
    __weak RSECanvas *weak = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            NSData *png = nil;
            NSString *text = nil;
            NSData *paragraphPlan = nil;
            RSPinReading *reading = nil;
            id findPixels = nil;
            NSArray *table = nil;
            int tableStatus = 4;
            id pinPixels = nil;
            RSEPinDocument *document = nil;
            @try {
                id rendered = pinOutput ?
                    rsePinPixels((__bridge CGImageRef)source,crop,marks,shape,watermark,finish,tool,
                                 sensitive,RSEPinDocumentLimit,&document) :
                    rseFinalPixels((__bridge CGImageRef)source,crop,marks,shape,watermark,finish,tool);
                if (tool == RSETable && rendered) {
                    NSMutableData *data = [NSMutableData data];
                    tableStatus = rseReadTable(rendered,(__bridge void *)data,rseTableCollect);
                    if (tableStatus == 0 && data.length)
                        table = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
                } else if (find && rendered) {
                    text = rseRecognize(rendered,NO,&paragraphPlan,&reading);
                    if (reading && text.length) findPixels = rendered;
                } else if (directText && rendered) text = rseRecognize(rendered,NO,NULL,NULL);
                else if (analyze && rendered) text = rseRecognize(rendered,tool == RSECode,&paragraphPlan,NULL);
                else if (rendered) png = rseEncode(rendered);
                if ((paired || pinOutput) && png.length <= rseLimit) {
                    png = [png copy];
                    if (pinOutput) pinPixels = rendered;
                }
            } @catch (NSException *e) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                RSECanvas *canvas = weak;
                if (!canvas || !rseWindow || canvas.window != rseWindow || rseWindow.contentView != canvas ||
                    ![canvas acceptRender]) return;
                if (![canvas matchesScreenGeneration:generation]) {
                    canvas.saving = canvas.working = NO;
                    [canvas refresh];
                    canvas.hint.stringValue = rseBarText(@"显示器已变更，已停止输出。请取消后重新截图。",
                        @"Display changed. Output stopped. Cancel and take a new screenshot.");
                    return;
                }
                if (paired) {
                    RSECopiedOutput *output = receipt ?: [RSECopiedOutput new];
                    if (!receipt) output.current = ^BOOL{
                        return rseCurrentPinRender(weak,revision,source,crop,marks,shape,watermark,finish);
                    };
                    canvas.saving = YES;
                    NSString *problem = nil;
                    if (!output.current() || canvas.window.attachedSheet || (receipt && canvas.copiedOutput != receipt))
                        problem = pairPin ? rseBarText(@"画面已变化，已停止贴图。请核对后重试。",
                            @"Image changed. Pin canceled. Review before retrying.") :
                            rseBarText(@"画面已变化，未复制或保存。",@"Image changed. Nothing copied or saved.");
                    else if (!png.length || png.length > rseLimit || (pairPin && !pinPixels))
                        problem = pairPin ? rseBarText(@"图片无法生成或超过 64 MB，未贴图。请缩小选区。",
                            @"Image unavailable or over 64 MB. Nothing pinned. Select a smaller area.") :
                            rseBarText(@"图片无法生成或超过 64 MB，未复制或保存。请缩小选区。",
                            @"Image unavailable or over 64 MB. Nothing copied or saved. Select a smaller area.");
                    else if (needCopy && rustshot_publish_capture_png(board,png,version))
                        problem = pairPin ? rseBarText(@"剪贴板已变化或复制失败，未贴图。只贴图请按 ⌘P。",
                            @"Clipboard changed or copy failed. Nothing pinned. Use ⌘P to pin only.") :
                            rseBarText(@"剪贴板已变化或复制失败，未保存。只快存请按 ⌃⌘S。",
                            @"Clipboard changed or copy failed. Nothing saved. Use ⌃⌘S to save only.");
                    if (problem) {
                        canvas.saving = canvas.working = NO;
                        [canvas refresh];
                        canvas.hint.stringValue = copyOnly ? rseBarText(
                            @"已快存，但未复制。请核对画面和剪贴板后再按 ⇧⌘↩。",
                            @"Already saved but not copied. Check the image and clipboard, then retry ⇧⌘↩.") : problem;
                        return;
                    }
                    if (needCopy) output.copied = YES;
                    if (copyOnly) {
                        canvas.saving = canvas.working = NO;
                        canvas.copiedOutput = nil;
                        [canvas closeAfterOutput];
                        return;
                    }
                    if (!output.published) output.png = png;
                    canvas.copiedOutput = output;
                    if (pairPin) {
                        // Hold the shared render only while publishing. A pin
                        // failure keeps the receipt, never another desktop buffer.
                        void (^pin)(void) = ^{
                            canvas.saving = canvas.working = YES;
                            BOOL pinned = NO;
                            @try {
                                if (output == canvas.copiedOutput && output.current() && rseWindow &&
                                    [canvas matchesScreenGeneration:generation] &&
                                    canvas.window == rseWindow && rseWindow.contentView == canvas &&
                                    !canvas.window.attachedSheet)
                                    pinned = [canvas placePin:pinPixels png:png document:document sensitive:sensitive];
                            } @catch (NSException *error) {}
                            canvas.saving = canvas.working = NO;
                            if (pinned) { canvas.copiedOutput = nil; [canvas closeAfterOutput]; return; }
                            [canvas refresh];
                            NSString *done = output.verified ? (output.copied ?
                                rseBarText(@"已复制并快存",@"Copied and saved") : rseBarText(@"已快存",@"Saved")) :
                                rseBarText(@"已复制",@"Copied");
                            canvas.hint.stringValue = [NSString stringWithFormat:rseBarText(
                                @"%@，贴图失败。关闭其他贴图后再试，画面未变时只重试贴图。",
                                @"%@. Pin failed. Close other pins and try again. An unchanged image only retries Pin."),done];
                        };
                        if (savePin) [canvas saveCopiedOutput:options thenPin:pin];
                        else pin();
                        return;
                    }
                    [canvas saveCopiedOutput:options thenPin:nil];
                    return;
                }
                if (pinOutput && !rseCurrentPinRender(canvas,revision,source,crop,marks,shape,watermark,finish)) {
                    canvas.saving = canvas.working = NO;
                    [canvas refresh];
                    canvas.hint.stringValue = rseBarText(@"画面已变化，请重新贴图。",
                        @"The image changed. Try pinning it again.");
                    return;
                }
                if (directText) {
                    canvas.saving = YES;
                    RSEPublish result = RSEPublishFailed;
                    @try {
                        result = rsePublishString(board,version,text,YES);
                    } @catch (NSException *e) {}
                    canvas.saving = canvas.working = NO;
                    if (result == RSEPublished) { [canvas closeAfterOutput]; return; }
                    [canvas refresh];
                    if (result == RSEPublishEmpty || !text.length) {
                        [canvas showText:(text ? @"" : nil) paragraphPlan:nil notice:nil];
                    } else {
                        NSString *notice = result == RSEPublishChanged ?
                            rseBarText(@"识别期间剪贴板已变化，未自动复制。请核对后手动复制。",
                                @"The clipboard changed during recognition. Review the text and copy it manually.") :
                            rseBarText(@"未能自动复制。请核对识别结果后重试。",
                                @"Automatic copy failed. Review the recognized text and try again.");
                        [canvas showText:text paragraphPlan:nil notice:notice];
                    }
                    return;
                }
                if (apply) {
                    // Closing while the worker renders cancels the operation.
                    // Once back on main, guard the commit against reentrant UI.
                    canvas.saving = YES;
                    NSString *failure = rseBarText(@"未能应用到原贴图，请缩小选区或另存副本",
                        @"Could not apply edits to the original pin. Select a smaller area or save a copy.");
                    @try {
                        if (canvas.applyToPin && pinPixels && png.length && png.length <= rseLimit)
                            failure = canvas.applyToPin((__bridge CGImageRef)pinPixels,png,document,sensitive);
                    } @catch (NSException *error) {}
                    canvas.saving = canvas.working = NO;
                    if (!failure) { [canvas.window close]; return; }
                    canvas.bar.hidden = canvas.hint.hidden = NO;
                    [canvas refresh];
                    canvas.hint.stringValue = failure;
                    return;
                }
                if (quick && png.length) {
                    rsqSaveReport(png,options,^(NSURL *url, NSString *failure, BOOL published) {
                        canvas.saving = canvas.working = NO;
                        if (!rseWindow || canvas.window != rseWindow || rseWindow.contentView != canvas) return;
                        if (published && !url) {
                            // A completed rename is not safe to repeat, even if
                            // revalidation could not establish the final path.
                            RSECopiedOutput *written = [RSECopiedOutput new];
                            written.current = ^BOOL{
                                return rseCurrentPinRender(weak,revision,source,crop,marks,shape,watermark,finish);
                            };
                            written.published = YES;
                            canvas.copiedOutput = written;
                        }
                        [canvas refresh];
                        if (url) [canvas closeAfterOutput];
                        else canvas.hint.stringValue = failure;
                    });
                    return;
                }
                canvas.saving = NO;
                canvas.working = NO;
                [canvas refresh];
                if (tool == RSETable) {
                    if (canvas.window.contentView != canvas || canvas.window.attachedSheet) return;
                    if (tableStatus != 0 || !table.count ||
                        !rustshot_macos_table_preview(canvas.window,table))
                        canvas.hint.stringValue = rseTableError(tableStatus);
                    return;
                }
                if (find && !find.current) {
                    canvas.hint.stringValue = rseBarText(@"画面已变化，请重新识别。",@"The image changed. Recognize the text again.");
                    return;
                }
                if (findPixels) {
                    find.render = findPixels;
                    [canvas showFind:find reading:reading pixels:findPixels text:text paragraphPlan:paragraphPlan];
                    return;
                }
                if (analyze) { [canvas showText:text paragraphPlan:paragraphPlan notice:nil]; return; }
                if (!png.length) {
                    canvas.hint.stringValue = rsfEnabled(finish) ?
                        rseBarText(@"无法生成带外观的图片，请缩小选区或在外观中恢复原样。",
                            @"Could not render this appearance. Reduce the selection or reset the style.") :
                        rseBarText(@"图片生成失败",@"Could not render the image.");
                    return;
                }
                if (tool == RSESave) { [canvas save:png]; return; }
                if (tool == RSEPin) {
                    if (![canvas placePin:pinPixels png:png document:document sensitive:sensitive]) {
                        canvas.hint.stringValue = rseBarText(@"无法创建贴图，画布已保留。请稍后重试、缩小选区或关闭其他贴图。",
                            @"Could not create the pin. Edits kept. Retry, select a smaller area or close other pins.");
                        return;
                    }
                } else if (rustshot_publish_capture_png(board,png,version) != 0) {
                    canvas.hint.stringValue = rseBarText(@"剪贴板已变化或不可用，请重试",@"Clipboard changed or unavailable. Try again.");
                    return;
                }
                [canvas closeAfterOutput];
            });
        }
    });
}
- (void)startScroll {
    NSAlert *alert = [NSAlert new];
    alert.messageText = rseBarText(@"滚动截图",@"Scrolling Capture");
    alert.informativeText = rseBarText(@"在原窗口缓慢滚动。绿框标出当前视口。点“裁剪”可删段和裁边，点“完成”直接标注。",
        @"Scroll slowly in the original window. The green outline marks the visible area. Choose Trim to cut sections or crop edges, or Done to annotate directly.");
    NSButton *borders = [NSButton checkboxWithTitle:rseBarText(@"自动识别固定栏",
        @"Detect fixed bars automatically") target:nil action:nil];
    borders.state = NSControlStateValueOn;
    [borders sizeToFit];
    alert.accessoryView = borders;
    [alert addButtonWithTitle:rseBarText(@"纵向滚动",@"Scroll Vertically")];
    [alert addButtonWithTitle:rseBarText(@"横向滚动",@"Scroll Horizontally")];
    [alert addButtonWithTitle:rseBarText(@"取消",@"Cancel")];
    [alert beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse choice) {
        if (choice != NSAlertFirstButtonReturn && choice != NSAlertSecondButtonReturn) return;
        if (!rseWindow || self.window != rseWindow) return;
        self.working = self.scrolling = YES;
        [self.window orderOut:nil];
        rustshot_start_scroll(self.displayID,self.selection,self.full.size,
            choice == NSAlertSecondButtonReturn,borders.state == NSControlStateValueOn,
            ^(id image, NSString *error) {
                NSWindow *original = self.window;
                self.working = self.scrolling = NO;
                if (!original || original != rseWindow) return;
                if (image && rsePresent(image,0,nil,nil,nil,nil,YES,self) == 0) {
                    [original close];
                    return;
                }
                [self refresh];
                if (error) self.hint.stringValue = error;
                [NSApp activateIgnoringOtherApps:YES];
                [original makeKeyAndOrderFront:nil];
            });
    }];
}
- (void)completeCapture {
    self.finishClick = (RSEFinishClick){0};
    [self.watermarkRow finishCommand];
    if (!self.canArrangeTools || !self.source || self.regionAction || NSIsEmptyRect(self.selection) ||
        !NSContainsRect(self.full,self.selection) ||
        (self.window && (self.window.contentView != self || self.window.firstResponder != self))) return;
    RSETool tool = self.captureDocument ? (self.flowOutput ?: rseCompletionTool(self.onFinish)) : RSECopy;
    if (tool == RSERecognize) tool = RSECopyText;
    if (tool == RSESelect) {
        self.bar.hidden = self.hint.hidden = NO;
        self.hint.stringValue = rseBarText(@"无法载入完成动作，请检查“保存与输出”或单独选择复制、另存或贴图。",
            @"Finish action unavailable. Check Save & Output or choose Copy, Save As or Pin.");
        return;
    }
    [self invoke:tool];
}
- (void)invoke:(RSETool)tool {
    self.parameterWheel = nil;
    self.finishClick = (RSEFinishClick){0};
    [self invoke:tool confirmed:NO];
}
- (void)invoke:(RSETool)tool confirmed:(BOOL)confirmed {
    if (self.window.attachedSheet || self.saving || self.scrolling) return;
    [self.watermarkRow finishCommand];
    if (self.marquee || self.textPress || self.movingVertex) {
        if (tool == RSECancel) [self finishDrag:NO];
        return;
    }
    if (self.eraseJob) {
        if (tool == RSECancel) [self finishErase:NO];
        return;
    }
    if (self.smartPass) {
        if (tool == RSECancel) [self cancelSmart];
        return;
    }
    if (self.stitchJob) {
        if (tool == RSECancel) { self.stitchJob.cancelled = YES; [self refresh]; }
        return;
    }
    if (tool == RSEApplyPin && (!self.applyToPin || self.overlay)) return;
    if ((tool == RSEPin || tool == RSEApplyPin || rsePinPair(tool)) && self.pinAccess.revoked) {
        self.hint.stringValue = rseBarText(@"原贴图已裁剪或进入隐私保护，不能再次贴出。请完成打码后重新打开。",
            @"The original pin was cropped or protected. Finish redaction and reopen it before pinning.");
        return;
    }
    if (tool == RSECancel && (self.resizeGrip || self.rotating)) { [self finishDrag:NO]; return; }
    // Escape abandons an in-progress adjustment, keeping the committed
    // crop and annotations. One-shot capture still cancels its output.
    if (tool == RSECancel && self.selecting && !self.regionAction) {
        [self resetRectangleDrag];
        [self refresh];
        return;
    }
    if (self.draft.tool == RSEPolyline) {
        if (tool == RSECancel) [self finishPolyline:NO];
        else if (tool == RSEUndo || tool == RSERedo || tool == RSEColour || tool == RSEWeight)
            [self editVertices:tool];
        else self.hint.stringValue = rseBarText(@"折线尚未完成    双击或 ↩ 确认    Esc 取消",
            @"Unfinished polyline    Double-click or ↩ to finish    Esc Cancel");
        return;
    }
    if (tool == RSECancel && (rseFilter(self.draft.tool) || rseFigure(self.draft.tool) ||
                              self.draft.tool == RSEHighlight || self.draft.tool == RSESpotlight)) {
        self.parameterWheel = nil;
        self.draft = nil;
        [self refresh];
        return;
    }
    if (tool == RSECancel && (self.fillJob || rseFillTool(self.draft.tool))) {
        self.fillJob.cancelled = YES;
        self.draft = nil;
        [self refresh];
        self.hint.stringValue = self.fillJob ? rseBarText(@"正在取消局部填充…",
            @"Canceling local fill…") : rseFillMessage(RSEFillCancelled);
        return;
    }
    if (self.shapeDraft && tool == RSECancel) {
        if (self.regionDragging && !self.lasso) { self.regionDragging = NO; [self refresh]; }
        else [self endShapeDraft];
        return;
    }
    RSEWindow *owner = (RSEWindow *)self.window;
    if (tool == RSECancel && (self.stitchBase || owner.parked.hasResultEdits)) {
        if (self.rendering) {
            // Keep the worker reserved until its result arrives, but discard
            // it before any copy, save dialog, pin writeback or OCR preview.
            self.renderCancelled = YES;
            self.bar.hidden = self.hint.hidden = NO;
            [self refresh];
            self.hint.stringValue = rseBarText(@"正在取消输出…",@"Canceling export…");
            return;
        }
        if (self.working) return;
        if (self.editingDrag) { [self finishDrag:NO]; return; }
        if (self.draft || self.selecting) {
            self.draft = nil;
            [self resetRectangleDrag];
            [self refresh];
            return;
        }
        if (self.stitchBase) { [self toggleStitch]; return; }
        if (!confirmed) {
            [self confirmStitch:rseBarText(@"关闭会丢弃拼接成品中未保存的修改。",@"Closing will discard unsaved edits on the stitched image.")
                        button:rseBarText(@"放弃修改并关闭",
                            @"Discard Edits and Close") then:^{ [self invoke:RSECancel confirmed:YES]; }];
            return;
        }
    }
    if (tool == RSECancel) {
        self.regionAction = nil;
        if (self.selecting) [self resetRectangleDrag];
        self.renderCancelled = YES;
        [self.window close];
        return;
    }
    if (self.working || self.selecting || self.editingDrag || self.draft) return;
    if (self.regionDragging) {
        if (self.lasso && tool == RSEUndo) [self finishLassoStroke:NO];
        else if (tool == RSEUndo) { self.regionDragging = NO; [self refresh]; }
        return;
    }
    if (tool == RSEPolygon || tool == RSERegions || tool == RSELasso) {
        if (!self.regionAction) [self beginShape:tool];
        return;
    }
    if (self.shapeDraft) {
        if (self.lasso && tool == RSEUndo) {
            if (self.shapeDraft.lasso) {
                [self.shapeRedo addObject:self.shapeDraft];
                self.shapeDraft = self.lasso.blank;
                [self refresh];
            }
            return;
        }
        if (tool == RSEUndo) { [self stepShape:RSUndoStep value:NSZeroRect]; return; }
        if (tool == RSERedo) {
            if (self.shapeRedo.count) {
                self.shapeDraft = self.shapeRedo.lastObject;
                [self.shapeRedo removeLastObject];
                [self refresh];
            }
            return;
        }
        if (tool == RSEStitch && (self.stitchBase || self.shapeDraft.info.polygon)) return;
        if (tool != RSEStitch && tool != RSECopy && tool != RSEPin && tool != RSEApplyPin && tool != RSESave && !rseQuickOutput(tool) &&
            tool != RSERecognize && tool != RSECode && tool != RSETable && tool != RSEEdit && tool != RSEFinish) return;
        if (![self finishShape]) return;
    }
    if (tool == RSEStitch) { [self toggleStitch]; return; }
    if (NSIsEmptyRect(self.selection) && tool != RSEUndo && tool != RSERedo) return;
    if (tool == RSEWatermark) {
        if (!self.canArrangeTools || self.rendering || self.pinAccess.revoked) return;
        if (self.captureBar.legacy || self.watermark.logo) { [self editWatermark]; return; }
        self.picks = nil;
        self.groupScope = nil;
        self.tool = RSEWatermark;
        [self refresh];
        [self layoutSubtreeIfNeeded];
        [self.watermarkRow focus];
        return;
    }
    if (tool == RSEFinish) {
        if (!confirmed && owner.parked.hasResultEdits) {
            [self confirmStitch:rseBarText(@"预览原图不包含拼接成品上另加的遮盖和标注，可能显示原内容。",
                @"This preview may show content covered only on the stitched image.")
                button:rseBarText(@"预览原图",@"Preview Original") then:^{ [self invoke:RSEFinish confirmed:YES]; }];
        } else [self editFinish];
        return;
    }
    if (tool == RSESmart) {
        if (!confirmed && owner.parked.hasResultEdits && (!self.shape || self.shape.info.polygon))
            [self confirmStitch:rseBarText(@"当前选区不包含拼接成品上另加的遮盖和标注，复核时可能显示原图内容。",
                @"The selection excludes covers and annotations added to the stitched image. The review may reveal the original content.")
                        button:rseBarText(@"识别当前选区",
                            @"Scan Current Selection") then:^{ [self invoke:RSESmart confirmed:YES]; }];
        else [self startSmart];
        return;
    }
    if (tool == RSEApplyPin && !self.stitchBase && !self.shape &&
        [self.marks isEqualToArray:self.openingPinMarks ?: @[]] &&
        !self.watermark && !rsfEnabled(self.finishStyle) && NSEqualRects(self.selection,self.full)) {
        self.hint.stringValue = rseBarText(@"尚未修改贴图，请先标注或调整选区",@"Annotate the pin or change the selection before applying.");
        return;
    }
    if (rseFillTool(tool) && self.shape) { self.hint.stringValue = rseFillMessage(RSEFillShape); return; }
    if ((tool == RSEScroll || tool == RSEMovie) &&
        (!self.displayID || self.marks.count || self.shape || self.watermark || rsfEnabled(self.finishStyle))) return;
    // Recognition exposes source pixels too. Copying its text closes the
    // editor, so confirm before showing a potentially unredacted result.
    BOOL recognize = tool == RSERecognize || tool == RSECode || tool == RSETable ||
        tool == RSECopyTable || tool == RSECopyText || tool == RSECopyQR || tool == RSEOpenQR;
    BOOL exits = tool == RSECopy || tool == RSESave || rseQuickOutput(tool) || tool == RSEPin || tool == RSECopyAndPin ||
        tool == RSEApplyPin || tool == RSEScroll || tool == RSEMovie || recognize;
    if (exits && !confirmed && owner.parked.hasResultEdits) {
        NSString *message = recognize ?
            rseBarText(@"将识别原图，可能显示成品上已遮盖的内容。复制识别结果后将关闭编辑器并丢弃成品的未保存修改。",
                @"Recognition uses the original and may reveal content covered on the stitched image. Copying the results closes the editor and discards unsaved edits to the stitched image.") :
            rseBarText(@"当前操作只使用原图，不含成品上另加的遮盖和标注。成功后将关闭编辑器并丢弃成品的未保存修改。",
                @"This action uses the original without the stitched image’s covers and annotations. On success, the editor closes and discards unsaved edits to the stitched image.");
        [self confirmStitch:message
                    button:rseBarText(@"继续使用原图",@"Use Original") then:^{ [self invoke:tool confirmed:YES]; }];
        return;
    }
    if ((self.picked || (self.tool == RSESpotlight && self.spotLayer)) && (tool == RSEColour || tool == RSEWeight)) {
        [self restyle:tool];
        return;
    }
    switch (tool) {
        case RSEScroll:
            [self startScroll];
            return;
        case RSEMovie: {
            int result = rustshot_movie_region(self.displayID,self.selection,self.full.size);
            if (result) self.hint.stringValue = [NSString stringWithUTF8String:rustshot_movie_message(result)];
            else [self.window close];
            return;
        }
        case RSEUndo: case RSERedo: {
            BOOL redo = tool == RSERedo;
            NSMutableArray *from = redo ? self.undone : self.history;
            NSMutableArray *to = redo ? self.history : self.undone;
            if (!from.count) return;
            [self applyChange:from.lastObject forward:redo];
            [to addObject:from.lastObject];
            [from removeLastObject];
            break;
        }
        case RSEColour:
            self.canvasInk = self.pickedInk = nil;
            self.sample = nil;
            self.colourIndex = (self.colourIndex + 1) % self.palette.count;
            [self rememberParameters:@{@"palette":@(self.colourIndex)}];
            break;
        case RSEWeight:
            if (rseEraser(self.tool) || self.tool == RSEFillBrush) { [self adjustEraser:0]; return; }
            [self cycleToolWeight];
            break;
        case RSECopy: case RSESave: case RSEQuickSave: case RSECopyAndSave: case RSECopyAndPin: case RSEPin: case RSEApplyPin:
        case RSESaveAndPin: case RSECopySaveAndPin: case RSECopyText: case RSECopyTable: case RSECopyQR: case RSEOpenQR:
        case RSERecognize: case RSECode: case RSETable: {
            RSQOptions *options = rseQuickOutput(tool) ? (self.regionAction.options ?: rsqCurrent()) : nil;
            if (self.privateFlow && options) options = rsqWithoutHistory(options);
            self.regionAction = nil;
            [self renderTool:tool == RSECopyText ? RSERecognize : tool quickOptions:options directText:tool == RSECopyText];
            return;
        }
        default:
            if (tool != RSEEdit) self.picks = nil;
            if (tool == RSESelect || tool == RSECover || tool == RSELens || tool == RSESpotlight ||
                rseEraser(tool) || rseFilter(tool) || rseFillTool(tool)) self.groupScope = nil;
            self.tool = tool;
            [self.window invalidateCursorRectsForView:self];
            break;
    }
    [self refresh];
}
- (BOOL)canEditObjects {
    return self.tool == RSEEdit && !self.working && !self.saving && !self.scrolling &&
        !self.editingDrag && !self.selecting && !self.draft && !self.shapeDraft &&
        !self.window.attachedSheet && !NSIsEmptyRect(self.selection);
}
- (void)editObjects:(RSEObjectAction)action {
    if (![self canEditObjects]) return;
    if (action == RSEObjectSelectAll) {
        RSEMarquee *pool = [[RSEMarquee alloc] initWithView:self toggle:NO];
        [pool prepare:self];
        [pool selectIn:CGRectNull];
        self.picks = pool.selected.count ? [self.marks objectsAtIndexes:pool.selected] : nil;
        [self refresh];
        if (!self.picks.count) self.hint.stringValue = rseBarText(@"当前范围没有完整可见且未被保护的普通标注",
            @"No fully visible, unprotected annotations in this scope.");
        return;
    }
    if (action >= RSEObjectLeft15) {
        [self applyRotationDelta:rseTurnStep(action) reset:action == RSEObjectResetAngle];
        return;
    }
    if (action >= RSEObjectGroup) { rseEditGroup(self,action); return; }
    if (action == RSEObjectDelete) { [self replacePicks:nil]; return; }
    if (action >= RSEObjectRaise && action <= RSEObjectBack) {
        NSArray *ordered = rseOrdered(self.marks,self.picks,action);
        if (ordered) [self updateMarks:ordered picks:self.picks];
        else self.hint.stringValue = rseBarText(@"已达当前图层边界，不能跨过隐私遮挡或底层效果",
            @"Layer boundary reached. Annotations cannot cross privacy covers or background effects.");
        return;
    }
    // Selection can be made in any order. Copies always retain the original
    // stacking, using only immutable annotations owned by this canvas.
    NSArray *source = self.copiedMarks;
    if (action != RSEObjectPaste) {
        NSMutableArray *ordered = [NSMutableArray arrayWithCapacity:self.picks.count];
        for (RSEMark *m in self.marks) if ([self.picks containsObject:m]) [ordered addObject:m];
        source = ordered;
    }
    if (!source.count) {
        self.hint.stringValue = action == RSEObjectPaste ?
            rseBarText(@"请先在本画布内复制标注 ⇧⌘C",@"Copy annotations on this canvas first with ⇧⌘C.") :
            rseBarText(@"请先点选标注",@"Select an annotation first.");
        return;
    }
    if (!rseCanTransfer(source,self.marks)) {
        self.hint.stringValue = rseBarText(@"所选标注与遮盖、打码、模糊或局部填充相交，无法复制",
            @"Cannot copy annotations overlapping covers, mosaics, blurs or local fills.");
        return;
    }
    if (action == RSEObjectCopy) {
        self.copiedMarks = source;
        self.copiedScope = self.groupScope;
        [self refresh];
        self.hint.stringValue = [NSString stringWithFormat:rseBarText(@"已复制 %lu 项标注    仅在此画布内粘贴 ⇧⌘V",
            @"Copied %lu annotations    Paste on this canvas only with ⇧⌘V"),
                                 (unsigned long)source.count];
        return;
    }
    if (rseCutCost(self.marks) + rseCutCost(source) > RSECutBudget) {
        self.hint.stringValue = rseBarText(@"局部擦除轨迹过多，请减少复制数量",@"Too many partial eraser strokes. Copy fewer items.");
        return;
    }
    if (self.marks.count + source.count > 256) {
        self.hint.stringValue = rseBarText(@"标注最多 256 项，请减少复制数量",@"The limit is 256 annotations. Copy fewer items.");
        return;
    }
    // Match the Windows 12-pixel offset. At an edge, keep the entire group
    // together and prefer an inward offset over an invisible duplicate.
    NSArray *copies = nil;
    for (int step = 12; step >= -12; step -= 24) {
        NSArray *candidate = rseMoved(source,self.selection,step,step);
        if (candidate && rseCanTransfer(candidate,self.marks) && rseGroupedPositions(self,candidate) &&
            (!self.groupScope.count || rseGroupSafe(self,candidate))) { copies = candidate; break; }
    }
    if (!copies) {
        self.hint.stringValue = rseBarText(@"选区内没有足够的安全空间放置副本",@"There is no safe space for a copy inside the selection.");
        return;
    }
    NSArray *origin = action == RSEObjectPaste ? self.copiedScope : self.groupScope;
    if (!rseReparentCopies(self,copies,origin)) {
        self.hint.stringValue = rseBarText(@"组合最多嵌套 16 层，请先退出组内编辑",
            @"Groups are limited to 16 levels. Leave the group before pasting.");
        return;
    }
    RSEMark *layer = self.spotLayer;
    for (RSEMark *m in copies) if (m.tool == RSESpotlight) {
        if (layer) rseCopySpotStyle(layer,m);
        else layer = m;
    }
    [self updateMarks:[self.marks arrayByAddingObjectsFromArray:copies] picks:copies];
    if (action == RSEObjectPaste && self.picked == copies.lastObject) {
        self.copiedMarks = copies;
        self.copiedScope = self.groupScope;
    }
}
- (BOOL)canChangeAnnotations {
    return self.source && self.canArrangeTools && !NSIsEmptyRect(self.selection) &&
        !self.bar.hidden && !self.pinAccess.revoked && !self.regionAction && !self.automatic &&
        !self.marquee && !self.textPress && !self.stitchJob && !self.rendering;
}
- (BOOL)canReopenText {
    return self.canChangeAnnotations && self.tool == RSEEdit && self.picks.count == 1 &&
        rseTextCoreSafe(self,self.picked) && rseTextAccessible(self.picked,self.marks);
}
- (NSArray *)annotationContext {
    // The crop and group can change independently of annotation history.
    return @[@(self.editRevision),@(self.tool),[NSValue valueWithRect:self.selection],
             (id)self.shape ?: NSNull.null,self.groupScope ?: @[],self.picks ?: @[]];
}
- (NSArray<RSEMark *> *)marksAfterClear {
    if (!self.canChangeAnnotations || !self.marks.count) return nil;
    NSMutableArray *keep = [NSMutableArray array];
    for (RSEMark *mark in self.marks) {
        // Clear also covers clipped objects and effects. Select All deliberately
        // skips them. Keep all protection layers, in their original order.
        if (rseProtected(mark) || !rseInGroup(mark,self.groupScope)) [keep addObject:mark];
    }
    return keep.count == self.marks.count ? nil : keep.copy;
}
- (void)performAnnotationCommand:(NSInteger)tag {
    if (!self.canChangeAnnotations) return;
    if (tag == RSEBarEditText) {
        if (self.canReopenText) [self editText:self.picked replacing:YES];
        else self.hint.stringValue = rseBarText(@"请按 V 单选一条完整可见且未被遮挡的文字。组内文字请先进入组合。",
            @"Press V and select one visible, unprotected label. Enter its group first if needed.");
        return;
    }
    if (tag != RSEBarClearMarks) return;
    NSArray *next = self.marksAfterClear;
    if (!next) {
        self.hint.stringValue = rseBarText(@"当前范围没有可清空的普通标注，保护层已保留。",
            @"No annotations to clear here. Redactions are preserved.");
        return;
    }
    NSArray *context = self.annotationContext, *before = self.marks;
    NSString *title = self.groupScope.count ?
        rseBarText(@"清空当前组和子组的普通标注？",@"Clear annotations in this group and its subgroups?") :
        rseBarText(@"清空整个画布的普通标注？",@"Clear annotations across the entire canvas?");
    NSString *message = [NSString stringWithFormat:rseBarText(
        @"将移除 %lu 项标注，包括普通填充形状、放大镜、聚光灯和选区外的标注。保留实心遮盖、马赛克、模糊、局部填充、水印和裁剪。可按 ⌘Z 撤销。",
        @"This removes %lu annotations, including filled shapes, magnifiers, spotlights and annotations outside the crop. Solid covers, mosaics, blurs, local fills, watermarks and the crop stay in place. Press ⌘Z to undo."),
        (unsigned long)(before.count-next.count)];
    __weak RSECanvas *weak = self;
    [self confirmCanvasAction:title message:message button:rseBarText(@"清空普通标注",@"Clear Annotations") then:^{
        RSECanvas *view = weak;
        if (!view.canChangeAnnotations || view.marks != before || ![context isEqual:view.annotationContext] ||
            ![next isEqualToArray:view.marksAfterClear]) return;
        view.parameterWheel = nil;
        view.finishClick = (RSEFinishClick){0};
        [view updateMarks:next picks:nil wheel:nil clearedScope:view.groupScope];
    }];
}
- (void)chooseAnnotationCommand:(NSMenuItem *)item {
    if (item.enabled && [item.representedObject isEqual:self.annotationContext])
        [self performAnnotationCommand:item.tag];
}
- (NSMenuItem *)annotationItem:(NSInteger)tag {
    BOOL edit = tag == RSEBarEditText;
    NSString *title = edit ? rseBarText(@"编辑文字…    F2",@"Edit Text…    F2") :
        self.groupScope.count ? rseBarText(@"清空组内标注（保留遮挡）…    ⇧⌫",@"Clear Group Annotations (Keep Redactions)…    ⇧⌫") :
        rseBarText(@"清空画布标注（保留遮挡）…    ⇧⌫",@"Clear Canvas Annotations (Keep Redactions)…    ⇧⌫");
    NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:title action:@selector(chooseAnnotationCommand:) keyEquivalent:@""];
    item.target = self;
    item.tag = tag;
    item.enabled = edit ? self.canReopenText : self.marksAfterClear != nil;
    item.representedObject = self.annotationContext;
    item.image = rseSharedIcon(@(tag));
    return item;
}
- (void)chooseObjectAction:(NSMenuItem *)item {
    if (!item.enabled || ![item.representedObject isEqual:@[@(self.editRevision),self.groupScope ?: @[],
            self.picks ?: @[],self.copiedMarks ?: @[]]]) return;
    [self editObjects:(RSEObjectAction)item.tag];
}
- (NSMenu *)objectMenu {
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    NSArray *titles = @[
        rseBarText(@"复制标注（仅本画布）    ⇧⌘C",@"Copy Annotations (This Canvas Only)    ⇧⌘C"),
        rseBarText(@"粘贴标注    ⇧⌘V",@"Paste Annotations    ⇧⌘V"),
        rseBarText(@"复制一份    ⌘D",@"Duplicate    ⌘D"),
        rseBarText(@"上移一层    ⌘]",@"Bring Forward    ⌘]"),
        rseBarText(@"下移一层    ⌘[",@"Send Backward    ⌘["),
        rseBarText(@"置于顶层    ⇧⌘]",@"Bring to Front    ⇧⌘]"),
        rseBarText(@"置于底层    ⇧⌘[",@"Send to Back    ⇧⌘["),
        rseVertexBound(self) ? rseBarText(@"删除整条折线",@"Delete Entire Polyline") :
            rseBarText(@"删除所选标注    Delete",@"Delete Selected Annotations    Delete"),
        rseBarText(@"组合    ⌘G",@"Group    ⌘G"),
        rseBarText(@"拆分组合    ⇧⌘G",@"Ungroup    ⇧⌘G"),
        rseBarText(@"进入组内编辑    双击",@"Enter Group    Double-click"),
        rseBarText(@"返回上层    Esc",@"Exit Group    Esc"),
        rseBarText(@"退出所有组合    ⇧Esc",@"Exit All Groups    ⇧Esc"),
        rseBarText(@"左转 15°    ⌥[",@"Rotate Left 15°    ⌥["),
        rseBarText(@"右转 15°    ⌥]",@"Rotate Right 15°    ⌥]"),
        rseBarText(@"左转 90°",@"Rotate Left 90°"),
        rseBarText(@"右转 90°",@"Rotate Right 90°"),
        rseBarText(@"旋转 180°",@"Rotate 180°"),
        rseBarText(@"旋转复位    ⌥0",@"Reset Rotation    ⌥0")
    ];
    BOOL canTurn = rseCanTurn(self), turned = NO, sameAngle = YES;
    for (RSEMark *m in self.picks) {
        if (m.rotation) turned = YES;
        if (m.rotation != self.picked.rotation) sameAngle = NO;
    }
    NSArray *snapshot = @[@(self.editRevision),self.groupScope ?: @[],self.picks ?: @[],self.copiedMarks ?: @[]];
    NSMenuItem *all = [menu addItemWithTitle:self.groupScope.count ?
        rseBarText(@"全选组内标注    ⌘A",@"Select All in Group    ⌘A") :
        rseBarText(@"全选标注    ⌘A",@"Select All Annotations    ⌘A")
        action:@selector(chooseObjectAction:) keyEquivalent:@""];
    all.tag = RSEObjectSelectAll;
    all.target = self;
    all.representedObject = snapshot;
    all.enabled = self.marks.count > 0;
    if (self.picked.tool == RSEText) [menu addItem:[self annotationItem:RSEBarEditText]];
    [menu addItem:NSMenuItem.separatorItem];
    for (NSInteger i=0; i<(NSInteger)titles.count; ++i) {
        if (i == RSEObjectRaise || i == RSEObjectDelete || i == RSEObjectGroup || i == RSEObjectLeft15)
            [menu addItem:NSMenuItem.separatorItem];
        NSMenuItem *item = [menu addItemWithTitle:titles[i] action:@selector(chooseObjectAction:) keyEquivalent:@""];
        item.target = self;
        item.tag = i;
        item.representedObject = snapshot;
        item.enabled = i == RSEObjectPaste ? self.copiedMarks.count > 0 : self.picks.count > 0;
        if (i >= RSEObjectLeft15) item.enabled = canTurn && (i != RSEObjectResetAngle || turned);
        else if (i >= RSEObjectGroup) item.enabled = rseGroupAllows(self,(RSEObjectAction)i);
        if (i == RSEObjectResetAngle && item.enabled && sameAngle)
            item.title = [NSString stringWithFormat:rseBarText(@"旋转复位（当前 %ld°）    ⌥0",
                @"Reset Rotation (now %ld°)    ⌥0"),(long)self.picked.rotation];
        if (i >= RSEObjectRaise && i <= RSEObjectBack)
            item.enabled = rseOrdered(self.marks,self.picks,(RSEObjectAction)i) != nil;
    }
    [menu addItem:NSMenuItem.separatorItem];
    [menu addItem:[self annotationItem:RSEBarClearMarks]];
    return menu;
}
- (void)press:(NSButton *)sender {
    self.finishClick = (RSEFinishClick){0};
    [self.captureBar dismiss];
    if (sender.tag == RSEWeight && sender.enabled && !self.draft && !self.shapeDraft) {
        RSETool kind = self.picked ? self.picked.tool : self.tool;
        if (self.picks.count || rseFilter(kind) || rseEraser(kind) || kind == RSEFillBrush ||
            rustshot_editor_wheel_value(rsepKeys()[@(kind)].UTF8String,false,false,0,0).parameter) {
            [self editParameter];
            return;
        }
    }
    if (sender.tag == RSEEdit && self.overlay && self.tool == RSEEdit && sender.enabled &&
        !self.shape && !self.shapeDraft) {
        [self invoke:RSESelect];
        return;
    }
    if (sender.tag == RSEComplete) {
        if (self.captureDocument && sender.enabled && sender == [self.bar viewWithTag:RSEComplete])
            [self completeCapture];
        return;
    }
    if (sender.tag == RSEToolbarMore) {
        if (sender.enabled && self.canArrangeTools)
            [(self.imageControls ? [self captureMoreMenu] : [self drawingMenuForSlot:nil])
                popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:sender];
        return;
    }
    if (sender.tag == RSEFigures) {
        if (sender.enabled && self.canChooseFigure)
            [self.figureMenu popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:sender];
        return;
    }
    if (sender.tag == RSEArrowStyle) {
        if (sender.enabled) [self.arrowMenu popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:sender];
        return;
    }
    if (sender.tag == RSEEffect) {
        if (sender.enabled && self.effectTool == RSESpotlight && !self.captureBar.legacy) {
            [self editParameterFor:RSEWheelOpacity];
            return;
        }
        if (sender.enabled) [self.effectMenu popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:sender];
        return;
    }
    if (sender.tag != RSEObjects) { [self invoke:sender.tag]; return; }
    if ([self canEditObjects]) [self.objectMenu popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:sender];
}
#import "macos_editor_colour_popup.h"
#import "macos_editor_capture_bar.h"
#import "macos_editor_image_bar.h"

- (BOOL)performKeyEquivalent:(NSEvent *)event {
    [self cancelGuideGesture];
    if (self.shortcutHelp) return [self routeHelp:event];
    if (self.window.attachedSheet || (self.window && self.window.firstResponder != self) ||
        !(event.modifierFlags & NSEventModifierFlagCommand))
        return [super performKeyEquivalent:event];
    self.finishClick = (RSEFinishClick){0};
    if (rseCopySaveShortcut(event)) {
        if (self.window && !self.window.isKeyWindow) return [super performKeyEquivalent:event];
        if (!event.isARepeat) [self invoke:RSECopyAndSave];
        return YES;
    }
    if (self.applyToPin && rseApplyShortcut(event.keyCode,event.modifierFlags)) {
        if (!event.isARepeat) [self invoke:RSEApplyPin];
        return YES;
    }
    NSString *k = event.charactersIgnoringModifiers.lowercaseString;
    if ([k isEqualToString:@"j"] && !(event.modifierFlags & (NSEventModifierFlagOption |
        NSEventModifierFlagControl | NSEventModifierFlagShift))) {
        if (!event.isARepeat && self.stitchButton && !self.stitchButton.hidden) [self invoke:RSEStitch];
        return YES;
    }
    if (!(event.modifierFlags & (NSEventModifierFlagOption|NSEventModifierFlagControl))) {
        BOOL shift = (event.modifierFlags & NSEventModifierFlagShift) != 0;
        NSInteger action = -1;
        if (shift && [k isEqualToString:@"c"]) action = RSEObjectCopy;
        else if (shift && [k isEqualToString:@"v"]) action = RSEObjectPaste;
        else if (!shift && [k isEqualToString:@"d"]) action = RSEObjectDuplicate;
        else if ([k isEqualToString:@"g"]) action = shift ? RSEObjectUngroup : RSEObjectGroup;
        else if ([k isEqualToString:@"]"] || [k isEqualToString:@"}"]) action = shift ? RSEObjectFront : RSEObjectRaise;
        else if ([k isEqualToString:@"["] || [k isEqualToString:@"{"]) action = shift ? RSEObjectBack : RSEObjectLower;
        if (action >= 0) {
            if (!event.isARepeat) {
                if (self.tool == RSEEdit) [self editObjects:(RSEObjectAction)action];
                else if (!self.working && !self.shapeDraft) self.hint.stringValue = rseBarText(@"按 V 进入编辑，再点选标注",
                    @"Press V to enter Edit mode, then select an annotation.");
            }
            return YES;
        }
    }
    if (self.imageControls && [k isEqualToString:@"o"] &&
        !(event.modifierFlags & (NSEventModifierFlagShift|NSEventModifierFlagOption|NSEventModifierFlagControl))) {
        if (!event.isARepeat) [self openEditorImage];
        return YES;
    }
    if (!self.overlay && [@[@"0",@"1",@"=",@"+",@"-"] containsObject:k]) {
        NSRect v = self.viewport;
        CGFloat z = [k isEqualToString:@"0"] ? 1 : [k isEqualToString:@"1"] ? self.pixelZoom :
            self.zoom * ([k isEqualToString:@"-"] ? .8 : 1.25);
        [self zoomTo:z at:NSMakePoint(NSMidX(v),NSMidY(v))];
        return YES;
    }
    if ([k isEqualToString:@"k"] && !(event.modifierFlags & (NSEventModifierFlagOption | NSEventModifierFlagControl))) {
        if (event.modifierFlags & NSEventModifierFlagShift) {
            if (!event.isARepeat) [self editColour];
        } else if (!event.isARepeat) [self editSelectionSize:nil];
    } else if ([k isEqualToString:@"a"]) {
        if (self.tool == RSEEdit && !NSIsEmptyRect(self.selection)) {
            if (!event.isARepeat && !(event.modifierFlags & (NSEventModifierFlagShift |
                    NSEventModifierFlagOption|NSEventModifierFlagControl))) [self editObjects:RSEObjectSelectAll];
        } else if (!self.working && !self.draft && !self.selecting && !self.editingDrag && !self.shapeDraft) {
            self.regionAction = nil;
            [self commitRectangle:self.full];
            [self refresh];
        }
    } else if ([k isEqualToString:@"z"]) [self invoke:event.modifierFlags & NSEventModifierFlagShift ? RSERedo : RSEUndo];
    else if ([k isEqualToString:@"s"]) {
        if (!event.isARepeat) [self invoke:rseSaveShortcut(event.modifierFlags)];
    }
    else if ([k isEqualToString:@"p"]) [self invoke:RSEPin];
    else if ([k isEqualToString:@"c"]) [self invoke:RSECopy];
    else if ([k isEqualToString:@"w"]) [self invoke:RSECancel];
    else return [super performKeyEquivalent:event];
    return YES;
}
- (BOOL)editKey:(unsigned short)key shift:(BOOL)shift {
    if (key == 53 && !self.editingDrag && rseVertexBound(self)) {
        self.chosenVertex = nil;
        [self refresh];
        return YES;
    }
    if (key == 53 && self.groupScope.count && !self.draft && !self.selecting && !self.editingDrag &&
        !self.working && !self.window.attachedSheet && !self.shapeDraft) {
        if (self.tool != RSEEdit) [self invoke:RSEEdit];
        [self editObjects:shift ? RSEObjectRoot : RSEObjectExit];
        return YES;
    }
    if (self.tool != RSEEdit || self.working || self.window.attachedSheet) return NO;
    if (self.editingDrag) {
        if (key == 53) [self finishDrag:NO];
        return YES;
    }
    CGFloat step = shift ? 10 : 1;
    CGFloat dx = 0, dy = 0;
    switch (key) {
        case 53:
            if (!self.picked) return NO;
            self.picks = nil;
            [self refresh];
            return YES;
        case 51: case 117:
            if (self.chosenVertex) { rseDeleteVertex(self); return YES; }
            if (self.picked) [self editObjects:RSEObjectDelete];
            return YES;
        case 123: dx = -step; break;
        case 124: dx = step; break;
        case 125: dy = step; break;
        case 126: dy = -step; break;
        default: return NO;
    }
    if (self.picked) {
        NSArray *moved = rseMoved(self.picks,self.selection,dx,dy);
        if (moved) [self replacePicks:moved];
    }
    return YES;
}
- (NSArray<NSNumber *> *)enabledSlotMembers:(NSNumber *)slot {
    NSMutableArray<NSNumber *> *options = [NSMutableArray array];
    for (NSNumber *tool in [self.toolLayout members:slot]) {
        NSButton *button = (NSButton *)[self.bar viewWithTag:tool.integerValue];
        if (button.enabled) [options addObject:tool];
    }
    return options;
}
- (BOOL)helpFocused {
    return self.window.isKeyWindow && self.window.visible && !self.window.attachedSheet &&
        self.window.contentView == self && (self.shortcutHelp || self.window.firstResponder == self);
}
- (BOOL)beforeCapture {
    return self.overlay && NSIsEmptyRect(self.selection) && !self.regionAction && !self.automatic &&
        !self.shapeDraft && !self.shape && !self.selecting;
}
- (BOOL)canUseViewCommands {
    return self.source && self.canArrangeTools && !self.stitchJob && !self.rendering && !self.automatic &&
        !self.captureBar.moving && !self.pinAccess.revoked;
}
- (void)layoutKeyCard {
    if (!self.beforeCapture || !RSEToolLayout.keyHints || self.shortcutHelp || self.bar.hidden ||
        self.working || NSWidth(self.bounds)<304 || NSHeight(self.bounds)<190) {
        [self.keyCard removeFromSuperview];
        self.keyCard = nil;
        return;
    }
    NSRect box = NSMakeRect(12,NSHeight(self.bounds)-88,278,76);
    for (int i=0; i<4; ++i) {
        box.origin.x = i&1 ? NSWidth(self.bounds)-290 : 12;
        box.origin.y = i&2 ? 12 : NSHeight(self.bounds)-88;
        if (NSIntersectsRect(box,NSInsetRect(self.bar.frame,-8,-8)) || NSIntersectsRect(box,self.hint.frame) ||
            (!self.captureBar.selectionStrip.hidden && NSIntersectsRect(box,self.captureBar.selectionStrip.frame)))
            continue;
        if (!self.keyCard) {
            self.keyCard = [[RSEKeyCard alloc] initWithFrame:box];
            self.keyCard.wantsLayer = YES;
            [self addSubview:self.keyCard positioned:NSWindowBelow relativeTo:self.bar];
        }
        if (!NSEqualRects(box,self.keyCard.frame)) self.keyCard.frame = box;
        BOOL loupe = self.canTrackLoupe && !self.loupeDisabled;
        if (self.keyCard.loupe != loupe) {
            self.keyCard.loupe = loupe;
            self.keyCard.needsDisplay = YES;
        }
        self.keyCard.hidden = self.loupe && NSIntersectsRect(box,self.loupe.frame);
        return;
    }
    [self.keyCard removeFromSuperview];
    self.keyCard = nil;
}
- (void)moveGuides:(NSPoint)point {
    // Move two small transparent layers, never rasterize the desktop on pointer motion.
    NSRect clip = NSIntersectionRect(self.viewport,self.frameForImage);
    if (!(self.guides || self.temporaryGuides) || !self.helpFocused || self.shortcutHelp ||
        self.working || self.rendering || self.saving || self.scrolling || self.captureBar.moving ||
        !NSPointInRect(point,clip) || [self overCaptureUI:point]) {
        self.guideX.hidden = self.guideY.hidden = YES;
        return;
    }
    if (!self.guideX) {
        self.guideX = [[RSEGuideLine alloc] initWithFrame:NSZeroRect];
        self.guideY = [[RSEGuideLine alloc] initWithFrame:NSZeroRect];
        for (RSEGuideLine *line in @[self.guideX,self.guideY]) {
            line.wantsLayer = YES;
            [self addSubview:line positioned:NSWindowBelow relativeTo:self.captureBar.selectionStrip];
        }
    }
    CGFloat scale = MAX(1,self.window.backingScaleFactor);
    CGFloat x = floor(point.x*scale)/scale, y = floor(point.y*scale)/scale;
    NSRect vertical = NSIntersectionRect(clip,NSMakeRect(x-1,NSMinY(clip),2,NSHeight(clip)));
    NSRect horizontal = NSIntersectionRect(clip,NSMakeRect(NSMinX(clip),y-1,NSWidth(clip),2));
    if (!NSEqualRects(self.guideX.frame,vertical)) self.guideX.frame = vertical;
    if (!NSEqualRects(self.guideY.frame,horizontal)) self.guideY.frame = horizontal;
    self.guideX.hidden = self.guideY.hidden = NO;
}
- (void)syncGuides {
    BOOL active = (self.guides || self.temporaryGuides) && !self.shortcutHelp && !self.working;
    // AppKit sends the same mouse-moved event for each overlapping area.
    BOOL ownArea = active && !self.loupeTracking && !self.eraseTracking && !self.vertexTracking;
    if (ownArea && !self.guideTracking) {
        self.guideTracking = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:
            NSTrackingMouseMoved|NSTrackingMouseEnteredAndExited|NSTrackingActiveInKeyWindow|NSTrackingInVisibleRect
            owner:self userInfo:nil];
        [self addTrackingArea:self.guideTracking];
    } else if (!ownArea && self.guideTracking) {
        [self removeTrackingArea:self.guideTracking];
        self.guideTracking = nil;
    }
    if (active && self.helpFocused && (!self.window || self.window.isKeyWindow)) [self moveGuides:self.loupePoint];
    else self.guideX.hidden = self.guideY.hidden = YES;
}
- (void)cancelGuideGesture {
    self.optionGesture = (RSEGuideGesture){0,self.optionGesture.held};
    if (!self.temporaryGuides) return;
    self.temporaryGuides = NO;
    [self syncGuides];
}
- (void)guideFlags:(NSEvent *)event {
    BOOL held = (event.modifierFlags & NSEventModifierFlagOption) != 0;
    BOOL alone = !(event.modifierFlags & (NSEventModifierFlagShift|NSEventModifierFlagCommand|
                                           NSEventModifierFlagControl|NSEventModifierFlagFunction));
    BOOL allowed = alone && self.helpFocused && self.canUseViewCommands &&
        !self.shortcutHelp && !self.captureBar.flyout && !self.regionAction;
    RSEGuideReply step = rustshot_editor_option(self.optionGesture,event.keyCode,held,allowed);
    self.optionGesture = step.state;
    if (self.overlay) {
        if (!step.toggle) return;
        self.guides = !self.guides;
    } else {
        BOOL show = allowed && held && step.state.pending != 0;
        if (self.temporaryGuides == show) return;
        self.temporaryGuides = show;
    }
    [self syncGuides];
}
- (NSAttributedString *)shortcutText {
    NSMutableAttributedString *text = [[NSMutableAttributedString alloc] initWithString:@""];
    NSMutableParagraphStyle *paragraph = [NSMutableParagraphStyle new];
    paragraph.paragraphSpacing = 5;
    paragraph.lineSpacing = 2;
    void (^row)(BOOL,NSString *) = ^(BOOL section, NSString *line) {
        NSString *value = [NSString stringWithFormat:@"%@%@\n",section && text.length ? @"\n" : @"",line];
        [text appendAttributedString:[[NSAttributedString alloc] initWithString:value attributes:@{
            NSFontAttributeName:section ? [NSFont boldSystemFontOfSize:14] : [NSFont systemFontOfSize:13],
            NSForegroundColorAttributeName:rseBarColour(self,RSEForeground),NSParagraphStyleAttributeName:paragraph}]];
    };
    BOOL selected = !NSIsEmptyRect(self.selection);
    row(YES,self.overlay ? rseBarText(@"截图与选区",@"Capture and selection") :
        rseBarText(@"图片标注",@"Image editor"));
    if (self.regionAction) {
        row(NO,rseRegionHint(self.regionAction.output));
        return text;
    }
    row(NO,self.overlay ? rseBarText(@"F1  框选前显示或隐藏提示，框选后打开帮助    ⇧F1  快捷键帮助",
        @"F1  Toggle tips before selecting or open help after selection    ⇧F1  Shortcuts") :
        rseBarText(@"F1 / ⇧F1  快捷键帮助    ⌘0  适应窗口    ⌘1  原始大小    ⌘±  缩放",
        @"F1 / ⇧F1  Shortcuts    ⌘0  Fit    ⌘1  Actual size    ⌘±  Zoom"));
    row(NO,self.overlay ? rseBarText(@"单按 ⌥  切换十字辅助线    空格  隐藏或显示工具栏",
        @"Tap ⌥  Toggle guides    Space  Hide or show toolbar") :
        rseBarText(@"按住 ⌥  临时显示十字辅助线    空格  隐藏或显示工具栏",
        @"Hold ⌥  Show guides temporarily    Space  Hide or show toolbar"));
    if (self.canTrackLoupe) {
        row(NO,rseBarText(@"I  切换放大镜",@"I  Toggle loupe"));
        if (!self.loupeDisabled) row(NO,rseBarText(@"放大镜内    C  复制颜色    P  切换坐标    ⇧  切换颜色格式",
            @"With loupe    C  Copy color    P  Toggle coordinates    ⇧  Switch color format"));
    }
    if (!self.shape) row(NO,rseBarText(@"⌘K  精确选区    ⇧ 拖动  正方形    ⇧ 拖角  保持比例",
        @"⌘K  Set size    ⇧ drag  Square    ⇧ drag a corner  Keep proportions"));
    row(NO,rseBarText(@"右键  重新框选    Esc  取消操作或关闭",@"Right-click  Reselect    Esc  Cancel or close"));
    if (self.stitchBase || (self.shape && !self.shape.info.polygon && !self.shape.lasso))
        row(NO,rseBarText(@"⌘J  拼接并编辑或返回原图",@"⌘J  Stitch and edit or return to original"));
    if (self.imageControls) row(NO,rseBarText(@"⌘O  打开图片",@"⌘O  Open image"));
    row(YES,selected ? rseBarText(@"当前工具栏",@"Current toolbar") :
        rseBarText(@"框选后可用的工具栏",@"Toolbar after selection"));
    NSArray *slots = self.toolLayout.slots;
    if (self.toolLayout.grouped && slots.count) row(NO,rseBarText(@"重复按数字切换同组工具，悬停查看分组。",
        @"Repeat a number to cycle its group. Hover to see all members."));
    for (NSUInteger i=0; i<slots.count; ++i) {
        NSArray *members = selected ? [self enabledSlotMembers:slots[i]] : [self.toolLayout members:slots[i]];
        if (!members.count) continue;
        NSMutableArray *names = [NSMutableArray array];
        for (NSNumber *tool in members) [names addObject:rseToolLabel(tool)];
        NSString *digit = i < 9 ? @(i+1).stringValue : @"•";
        row(NO,[NSString stringWithFormat:@"%@     %@",digit,[names componentsJoinedByString:@"  /  "]]);
    }
    if (!slots.count) row(NO,rseBarText(@"在“更多”中选择绘制工具。",@"Choose drawing tools from More."));
    row(YES,rseBarText(@"绘制与识别",@"Drawing and recognition"));
    NSMutableArray *keys = [NSMutableArray arrayWithObject:rseBarText(@"0  选择 / 编辑",@"0  Select / Edit")];
    for (NSArray *pair in rseDrawingShortcuts()) {
        NSNumber *tag = pair.lastObject;
        NSButton *button = [self commandForTag:tag.integerValue];
        if (!button || (selected && !button.enabled)) continue;
        if ((tag.integerValue == RSEMovie || tag.integerValue == RSEScroll) &&
            (!self.overlay || !self.displayID || self.shape || self.marks.count || self.watermark ||
             rsfEnabled(self.finishStyle))) continue;
        NSString *name = rseDrawingTools()[tag] ? rseToolLabel(tag) : button.accessibilityLabel ?: button.title;
        [keys addObject:[NSString stringWithFormat:@"%@  %@",pair.firstObject,name]];
    }
    NSUInteger keyStart = text.length;
    row(NO,[keys componentsJoinedByString:@"     "]);
    [text addAttribute:RSEShortcutPairs value:keys.copy range:NSMakeRange(keyStart,text.length-keyStart-1)];
    row(NO,rseBarText(@"X  点击添加文字，拖动指定换行宽度    ⇧↩  手动换行    拖选原文  选字编辑",
        @"X  Click to add text or drag to wrap    ⇧↩  New line    Drag on text to select"));
    row(YES,rseBarText(@"V · 编辑标注",@"V · Edit annotations"));
    row(NO,rseBarText(@"拖框或 ⇧ 点选  多选    ⌘A  全选标注    F2  编辑单条文字    方向键  微调",
        @"Marquee or ⇧ click  Multi-select    ⌘A  Select annotations    F2  Edit one label    Arrows  Nudge"));
    row(NO,rseBarText(@"⌘D  复制一份    ⇧⌘C / ⇧⌘V  画布内复制 / 粘贴    ⌘G / ⇧⌘G  组合 / 拆分",
        @"⌘D  Duplicate    ⇧⌘C / ⇧⌘V  Copy / paste in canvas    ⌘G / ⇧⌘G  Group / ungroup"));
    row(NO,rseBarText(@"⌘[ / ⌘]  调层    ⌥[ / ⌥]  旋转    ⌥0  复位    ⌫  删除    ⇧⌫  清空普通标注",
        @"⌘[ / ⌘]  Reorder    ⌥[ / ⌥]  Rotate    ⌥0  Reset    ⌫  Delete    ⇧⌫  Clear annotations"));
    row(YES,rseBarText(@"撤销与输出",@"History and output"));
    row(NO,rseBarText(@"⌘Z / ⇧⌘Z  撤销 / 重做    ⌘C  复制图片    ⌘P  贴图",
        @"⌘Z / ⇧⌘Z  Undo / redo    ⌘C  Copy image    ⌘P  Pin"));
    row(NO,rseBarText(@"⌘S  另存为    ⌃⌘S  快速保存    ⇧⌘↩  复制并快存",
        @"⌘S  Save as    ⌃⌘S  Quick save    ⇧⌘↩  Copy and quick save"));
    if (self.applyToPin) row(NO,rseBarText(@"⌘↩  应用到原贴图",@"⌘↩  Apply to original pin"));
    NSString *finish = self.flowOutput ? rseFlowName(self.flowOutput) : rseCompletionName(self.onFinish);
    if (finish.length) row(NO,[NSString stringWithFormat:@"↩  %@",finish]);
    return text;
}
- (void)closeShortcutHelp:(id)sender {
    [self.shortcutHelp removeFromSuperview];
    self.shortcutHelp = nil;
    [self.window makeFirstResponder:self];
    [self syncGuides];
    [self updateLoupe];
    self.needsLayout = YES;
}
- (void)showShortcutHelp {
    if (self.shortcutHelp || !self.canUseViewCommands) return;
    [self.captureBar dismiss];
    [self hideLoupe];
    self.keyCard.hidden = YES;
    self.finishClick = (RSEFinishClick){0};
    RSEHelpOverlay *panel = [[RSEHelpOverlay alloc] initWithFrame:self.bounds];
    panel.closeButton.target = self;
    panel.closeButton.action = @selector(closeShortcutHelp:);
    [panel reload:self.shortcutText];
    self.shortcutHelp = panel;
    [self syncGuides];
    [self addSubview:panel];
}
- (void)chooseViewCommand:(NSMenuItem *)item {
    if (!item.enabled || !self.canUseViewCommands || self.shortcutHelp || !self.helpFocused) return;
    if (item.tag == RSEViewResetToolbar) {
        if (![item.representedObject isEqual:self.toolbarPositionContext]) return;
    } else if (item.representedObject != self.toolLayout) return;
    [self cancelGuideGesture];
    [self.captureBar dismiss];
    if (item.tag == RSEViewResetToolbar) {
        [self positionToolbar:nil];
    } else if (item.tag == RSEViewGuides) {
        self.guides = !self.guides;
        [self syncGuides];
    } else if (item.tag == RSEViewHints && self.overlay) {
        [RSEToolLayout setKeyHints:!RSEToolLayout.keyHints];
        self.needsLayout = YES;
    } else if (item.tag == RSEViewHelp) [self showShortcutHelp];
}
- (void)appendViewCommands:(NSMenu *)menu {
    [menu addItem:NSMenuItem.separatorItem];
    NSString *position = self.overlay ? rseBarText(@"工具栏跟随选区",@"Follow selection") :
        rseBarText(@"恢复工具栏默认位置",@"Reset toolbar position");
    NSMenuItem *reset = [menu addItemWithTitle:position action:@selector(chooseViewCommand:) keyEquivalent:@""];
    reset.tag = RSEViewResetToolbar;
    reset.target = self;
    reset.representedObject = self.toolbarPositionContext;
    reset.enabled = reset.representedObject != nil;
    reset.image = rseSharedIcon(@(RSEBarGrip));
    for (NSInteger tag=RSEViewGuides; tag<=RSEViewHelp; ++tag) {
        if (tag == RSEViewHints && !self.overlay) continue;
        NSString *title = tag == RSEViewHelp ? rseBarText(@"快捷键帮助    ⇧F1",@"Shortcut Help    ⇧F1") :
            tag == RSEViewHints ? rseBarText(@"框选前显示快捷键提示",@"Show Tips Before Selection") :
            self.overlay ? rseBarText(@"十字辅助线    ⌥",@"Crosshair Guides    ⌥") :
            rseBarText(@"十字辅助线",@"Crosshair Guides");
        NSMenuItem *item = [menu addItemWithTitle:title action:@selector(chooseViewCommand:) keyEquivalent:@""];
        item.tag = tag;
        item.target = self;
        item.representedObject = self.toolLayout;
        item.enabled = self.canUseViewCommands && !self.regionAction;
        item.image = rseSharedIcon(@(tag));
        if ((tag == RSEViewGuides && self.guides) || (tag == RSEViewHints && RSEToolLayout.keyHints))
            item.state = NSControlStateValueOn;
    }
}
- (BOOL)routeHelp:(NSEvent *)event {
    if (event.type != NSEventTypeKeyDown || (!self.shortcutHelp && event.keyCode != 122) || !self.helpFocused) return NO;
    NSEventModifierFlags f = event.modifierFlags;
    uint32_t action = rustshot_editor_help_key(event.keyCode,(f & NSEventModifierFlagShift) != 0,
        (f & (NSEventModifierFlagCommand|NSEventModifierFlagOption|NSEventModifierFlagControl)) != 0,
        event.isARepeat,self.shortcutHelp != nil,self.beforeCapture);
    if (action == 3) [self closeShortcutHelp:nil];
    else if (action == 2) [self showShortcutHelp];
    else if (action == 1 && self.canUseViewCommands) {
        [self.captureBar dismiss];
        [RSEToolLayout setKeyHints:!RSEToolLayout.keyHints];
        self.needsLayout = YES;
    }
    return action != 0;
}
- (void)cycleDrawingSlot:(NSUInteger)index {
    NSArray *slots = self.toolLayout.slots;
    if (index >= slots.count || !self.canArrangeTools || NSIsEmptyRect(self.selection)) return;
    NSNumber *slot = slots[index];
    NSArray<NSNumber *> *options = [self enabledSlotMembers:slot];
    if (!options.count) return;
    NSUInteger active = [options indexOfObject:@(self.tool)];
    NSNumber *next;
    if (active == NSNotFound) {
        next = [self.toolLayout preferred:slot];
        if (![options containsObject:next]) next = options.firstObject;
    } else if (active+1 < options.count) {
        next = options[active+1];
    } else {
        // Match the desktop toolbar: one more key press exits the group,
        // then the next cycle starts from its first available member.
        [self.toolLayout remember:(RSETool)options.firstObject.integerValue];
        next = @(RSEEdit);
    }
    [self invoke:(RSETool)next.integerValue];
}
- (BOOL)toolShortcut:(NSEvent *)event {
    if (event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption))
        return NO;
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    if (key.length == 1 && !(event.modifierFlags & NSEventModifierFlagShift)) {
        unichar digit = [key characterAtIndex:0];
        if (digit >= '1' && digit <= '9') {
            if (!event.isARepeat) [self cycleDrawingSlot:digit-'1'];
            return YES;
        }
    }
    BOOL shift = (event.modifierFlags & NSEventModifierFlagShift) != 0;
    RSETool tool;
    if (!shift && [key isEqual:@"0"]) tool = self.tool == RSEEdit ? RSESelect : RSEEdit;
    else {
        NSString *binding = key.uppercaseString;
        if (shift && binding && ![key isEqual:@"v"]) binding = [@"⇧" stringByAppendingString:binding];
        NSNumber *command = nil;
        for (NSArray *pair in rseDrawingShortcuts())
            if ([pair.firstObject isEqual:binding]) { command = pair.lastObject; break; }
        if (!command) return NO;
        tool = (RSETool)command.integerValue;
    }
    if (event.isARepeat || self.working || self.draft || self.editingDrag || self.selecting ||
        self.shapeDraft || self.saving || self.scrolling || self.window.attachedSheet) return YES;
    if (NSIsEmptyRect(self.selection) && tool != RSELasso) {
        self.hint.stringValue = rseBarText(@"请先拖动选择截图区域",@"Drag to select a screen area first.");
        return YES;
    }
    if ((tool == RSEMovie || tool == RSEScroll) &&
        (!self.overlay || !self.displayID || self.marks.count || self.watermark || self.shape ||
         rsfEnabled(self.finishStyle))) {
        self.hint.stringValue = rsfEnabled(self.finishStyle) ?
            rseBarText(@"请在外观中恢复原样，再录屏或滚动截图。",@"Reset the appearance before recording or scrolling.") :
            rseBarText(@"录屏和滚动截图需要未标注的矩形屏幕选区",
                @"Recording and scrolling capture require a rectangular screen area without annotations.");
        return YES;
    }
    [self invoke:tool];
    return YES;
}
- (void)keyDown:(NSEvent *)event {
    [self cancelGuideGesture];
    if (self.captureBar.flyout.propertyKind == RSEPopupSize) {
        // An unhandled field key must never reach the capture shortcuts.
        // The form's field editor handles composition, Tab and Return.
        BOOL plain = !(event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|
                                              NSEventModifierFlagOption|NSEventModifierFlagShift));
        if (plain && !event.isARepeat && (!self.window || self.window.firstResponder == self)) {
            RSESizeFields *form = (RSESizeFields *)self.captureBar.flyout.subviews.firstObject;
            if (event.keyCode == 53) [form cancelOperation:nil];
            else if (event.keyCode == 36 || event.keyCode == 76) [form confirm:nil];
        }
        return;
    }
    if ([self routeHelp:event]) return;
    if ([self routeFinishKey:event]) return;
    if ([self routePropertyChoiceKey:event]) return;
    BOOL dismissOnly = self.captureBar.flyout && event.keyCode == 53;
    BOOL hadFlyout = self.captureBar.flyout != nil;
    [self.captureBar dismiss];
    if (dismissOnly) return;
    self.finishClick = (RSEFinishClick){0};
    if (self.window.attachedSheet || (self.window && self.window.firstResponder != self)) {
        [super keyDown:event];
        return;
    }
    if (event.keyCode == 53 && (self.selecting || event.isARepeat)) {
        if (!event.isARepeat) [self invoke:RSECancel];
        return;
    }
    if (!hadFlyout && [self loupeKey:event]) return;
    if (self.smartPass) {
        if (event.keyCode == 53 && !event.isARepeat) [self cancelSmart];
        return;
    }
    if (self.eraseJob) {
        if (event.keyCode == 53 && !event.isARepeat) [self finishErase:NO];
        return;
    }
    NSEventModifierFlags flags = event.modifierFlags &
        (NSEventModifierFlagShift|NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption);
    if (flags == NSEventModifierFlagOption && self.canEditObjects) {
        NSString *key = event.charactersIgnoringModifiers;
        if ([key isEqual:@"["] || [key isEqual:@"]"] || [key isEqual:@"0"]) {
            if (!event.isARepeat) [self editObjects:[key isEqual:@"0"] ? RSEObjectResetAngle :
                [key isEqual:@"["] ? RSEObjectLeft15 : RSEObjectRight15];
            return;
        }
    }
    if (self.eraseTracking &&
        !(event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption))) {
        NSString *key = event.charactersIgnoringModifiers;
        if ([key isEqual:@"["] || [key isEqual:@"]"]) {
            [self adjustEraser:[key isEqual:@"]"] ? 1 : -1];
            return;
        }
    }
    if (rseCopySaveShortcut(event)) {
        if (self.window && !self.window.isKeyWindow) { [super keyDown:event]; return; }
        if (!event.isARepeat) [self invoke:RSECopyAndSave];
        return;
    }
    if (self.applyToPin && rseApplyShortcut(event.keyCode,event.modifierFlags)) {
        if (!event.isARepeat) [self invoke:RSEApplyPin];
        return;
    }
    if (self.draft.tool == RSEPolyline) {
        switch (event.keyCode) {
            case 53: if (!event.isARepeat) [self finishPolyline:NO]; break;
            case 36: case 76: if (!event.isARepeat) [self finishPolyline:YES]; break;
            case 51: case 117: if (!event.isARepeat) [self editVertices:RSEUndo]; break;
            default: [super keyDown:event];
        }
        return;
    }
    // A held Delete must not remove the entire line after deleting a point.
    if (self.tool == RSEEdit && self.picked.tool == RSEPolyline && event.isARepeat &&
        (event.keyCode == 51 || event.keyCode == 117)) return;
    if (self.tool == RSEPolyline && event.isARepeat &&
        (event.keyCode == 36 || event.keyCode == 76 || event.keyCode == 53 ||
         event.keyCode == 51 || event.keyCode == 117)) return;
    if (self.shape.lasso && event.isARepeat && (event.keyCode == 36 || event.keyCode == 76)) return;
    if (self.shapeDraft) {
        if (self.lasso && event.isARepeat) return;
        if (self.lasso && !self.regionDragging && self.shapeDraft.lasso &&
            !(event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|
                                     NSEventModifierFlagOption|NSEventModifierFlagShift))) {
            NSString *key = event.charactersIgnoringModifiers.lowercaseString;
            if ([key isEqual:@"r"]) { [self invoke:RSERecognize]; return; }
            if ([key isEqual:@"v"]) { [self invoke:RSEEdit]; return; }
        }
        switch (event.keyCode) {
            case 53: [self invoke:RSECancel]; return;
            case 36: case 76: [self finishShape]; return;
            case 51: case 117: [self invoke:RSEUndo]; return;
            case 49:
                if (!flags && !event.isARepeat && !self.regionDragging) self.bar.hidden = self.hint.hidden = !self.bar.hidden;
                return;
            default: [super keyDown:event]; return;
        }
    }
    if (!self.draft) {
        uint32_t shortcut = rustshot_editor_annotation_shortcut(event.keyCode,
            (flags & NSEventModifierFlagShift) != 0,(flags & ~NSEventModifierFlagShift) != 0,
            event.isARepeat,self.chosenVertex != nil);
        if (shortcut) {
            if (self.window && !self.window.isKeyWindow) return;
            if (shortcut == 1) [self performAnnotationCommand:RSEBarClearMarks];
            if (shortcut == 2) [self performAnnotationCommand:RSEBarEditText];
            return;
        }
    }
    if (!(event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption))) {
        if ([self editKey:event.keyCode shift:(event.modifierFlags & NSEventModifierFlagShift) != 0]) return;
        if ([self toolShortcut:event]) return;
    }
    switch (event.keyCode) {
        case 53: [self invoke:RSECancel]; break;
        case 36: case 76:
            if (!event.isARepeat && !flags && (!self.window || self.window.isKeyWindow))
                [self completeCapture];
            break;
        case 51: if (self.tool != RSEEdit) [self invoke:RSEUndo]; break;
        case 49:
            if (!flags && !event.isARepeat && !self.selecting && !self.editingDrag && !self.draft) {
                self.bar.hidden = !self.bar.hidden;
                self.hint.hidden = self.bar.hidden;
                self.needsLayout = YES;
            }
            break;
        default: [super keyDown:event];
    }
}
@end

static uint32_t rseID(NSScreen *screen) {
    return [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
}
uint32_t rustshot_macos_pointer_display(void) {
    if (![NSThread isMainThread]) return 0;
    for (NSScreen *screen in NSScreen.screens)
        if (NSPointInRect(NSEvent.mouseLocation, screen.frame)) return rseID(screen);
    return rseID(NSScreen.mainScreen);
}

static BOOL rsePrepareRegion(RSECanvas *canvas, RSERegionAction *request, RSERegionMemory *memory) {
    if (!request) return YES;
    if (!canvas.overlay || !canvas.displayID || !canvas.source || !rseFlowName(request.output) ||
        !request.generation || request.generation != memory.generation) return NO;
    NSRect selection = NSZeroRect;
    switch (request.source) {
        case RSERegion: break;
        case RSECurrentScreen: selection = canvas.full; break;
        case RSELastRegion:
            selection = [memory recover:canvas.displayID size:canvas.full.size];
            if (NSIsEmptyRect(selection) || !NSContainsRect(canvas.full,selection) ||
                NSEqualRects(canvas.full,selection)) return NO;
            break;
        default: return NO;
    }
    canvas.selection = selection;
    canvas.flowOutput = request.output;
    canvas.privateFlow = request.privateFlow;
    canvas.regionAction = !request.edit ? request : nil;
    return YES;
}

static void rseStartPreparedRegion(RSECanvas *canvas) {
    RSERegionAction *request = canvas.regionAction;
    if (!request || request.source == RSERegion) return;
    canvas.regionAction = nil;
    [canvas runRegion:request];
}

static int rsePresent(id source, uint32_t display, RSERegionAction *region,
                      RSEDocumentApply apply, RSEPinDocument *document, RSEPinAccess *access,
                      BOOL capture, RSECanvas *scrollOrigin) {
    if (!source) return 1;
    NSScreen *screen = NSScreen.mainScreen;
    if (display) {
        screen = nil;
        for (NSScreen *candidate in NSScreen.screens)
            if (rseID(candidate) == display) screen = candidate;
    }
    int stale = region.source == RSELastRegion ? 5 : 2;
    if (!screen) return stale;
    uint64_t generation = rseScreenGeneration(display);
    if (region && (!generation || region.generation != generation)) return stale;
    NSRect frame = screen.frame;
    NSWindowStyleMask style = NSWindowStyleMaskBorderless;
    if (!display) {
        NSRect visible = screen.visibleFrame;
        CGFloat width = MIN(1140, NSWidth(visible)*.90);
        CGFloat height = MIN(820, NSHeight(visible)*.86);
        frame = NSMakeRect(NSMidX(visible)-width/2,NSMidY(visible)-height/2,width,height);
        style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable;
    }
    RSEWindow *window = [[RSEWindow alloc] initWithContentRect:frame styleMask:style
        backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    window.hidesOnDeactivate = NO;
    window.title = rseEditorTitle(NO,apply != nil);
    if (apply) window.level = NSFloatingWindowLevel + 2;
    if (display) {
        window.level = NSMainMenuWindowLevel + 1;
        window.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                                    NSWindowCollectionBehaviorFullScreenAuxiliary;
        window.hasShadow = NO;
        [window setFrame:frame display:NO];
    } else {
        window.contentMinSize = NSMakeSize(480,360);
    }
    RSECanvas *canvas = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
    canvas.overlay = display != 0;
    canvas.captureDocument = capture;
    canvas.displayID = display;
    if (display) canvas.loupeScreen = CGDisplayBounds(display);
    canvas.screenGeneration = generation;
    if (scrollOrigin) [canvas inheritCapture:scrollOrigin];
    canvas.applyToPin = apply;
    canvas.pinAccess = access;
    canvas.source = source;
    if (!rsePrepareRegion(canvas,region,rseSession)) { [window close]; return stale; }
    canvas.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    canvas.toolPresets = rsepProfile;
    [canvas configure];
    if (document && apply) rseResumePin(canvas,document);
    window.contentView = canvas;
    window.delegate = canvas;
    rseWindow = window;
    [window makeFirstResponder:canvas];
    [NSApp activateIgnoringOtherApps:YES];
    [window makeKeyAndOrderFront:nil];
    rseStartPreparedRegion(canvas);
    return 0;
}

static NSData *rseReadFile(NSURL *url) {
    if (!url.isFileURL || (url.host.length && ![url.host.lowercaseString isEqual:@"localhost"])) return nil;
    int fd = gLocal(url.path, NO);
    if (fd < 0) return nil;
    @try {
        struct stat info;
        if (fstat(fd,&info) || !S_ISREG(info.st_mode) || info.st_size <= 0 ||
            (uint64_t)info.st_size > rseLimit) return nil;
        NSMutableData *data = [NSMutableData dataWithLength:(NSUInteger)info.st_size];
        size_t offset = 0;
        while (offset < data.length) {
            ssize_t count = read(fd,(uint8_t *)data.mutableBytes+offset,data.length-offset);
            if (count < 0 && errno == EINTR) continue;
            if (count <= 0) return nil;
            offset += (size_t)count;
        }
        uint8_t extra;
        struct stat after;
        if (read(fd,&extra,1) != 0 || fstat(fd,&after) || !gResident(&after) ||
            after.st_size != info.st_size || after.st_mtimespec.tv_sec != info.st_mtimespec.tv_sec ||
            after.st_mtimespec.tv_nsec != info.st_mtimespec.tv_nsec ||
            after.st_ctimespec.tv_sec != info.st_ctimespec.tv_sec ||
            after.st_ctimespec.tv_nsec != info.st_ctimespec.tv_nsec) return nil;
        return data;
    } @finally {
        close(fd);
    }
}

static void rseLoad(NSData *bytes, NSURL *url, uint32_t display, RSERegionAction *region) {
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            id source = nil;
            @try { source = rseDecode(url ? rseReadFile(url) : bytes); } @catch (NSException *e) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                rseOpening = NO;
                int status = 4;
                @try { status = rsePresent(source,display,region,nil,nil,nil,display != 0,nil); } @catch (NSException *e) {}
                if (status) {
                    NSAlert *alert = [NSAlert new];
                    alert.messageText = status == 5 ? rseBarText(@"上次选区不可用，请在当前屏幕重新框选。",
                        @"Last region unavailable. Select a new rectangle on this display.") :
                        status == 2 ? rseBarText(@"显示器已变更，请重新截图",
                        @"The display changed. Take another screenshot.") :
                        rseBarText(@"无法读取图片，请选择不超过 64 MB、4000 万像素的本地静态图片",
                            @"Could not read the image. Choose a local still image up to 64 MB and 40 megapixels.");
                    [alert runModal];
                }
            });
        }
    });
}

// Only the composited selection crosses the host boundary. This path never
// creates a document or invokes any copy, pin, gallery or Quick Save action.
NSData *rustshot_favorite_encode(id selection) {
    NSData *png = rseEncode(selection);
    return png.length <= 32 * 1024 * 1024 ? png : nil;
}

typedef void (*RSEFavoriteReply)(uint64_t, int, const uint8_t *, size_t);
int rustshot_macos_favorite_region(uint32_t display, uint64_t token, RSEFavoriteReply finish) {
    if (!display || !token || !finish || !NSThread.isMainThread) return 4;
    if (rustshot_macos_editor_active()) return 3;
    rseOpening = YES;
    dispatch_async(dispatch_get_main_queue(), ^{
        rustshot_start_selection(display, ^(id result, NSString *error) {
            rseOpening = NO;
            NSData *png = [result isKindOfClass:NSData.class] ? result : nil;
            finish(token,error || (result && !png.length) ? 4 : 0,png.bytes,png.length);
        });
    });
    return 0;
}

int rustshot_macos_multiscreen(void) {
    if (!NSThread.isMainThread) return 4;
    if (rseWindow || rseOpening) return 3;
    rseOpening = YES;
    dispatch_async(dispatch_get_main_queue(), ^{
        rustshot_start_selection(0, ^(id image, NSString *error) {
            rseOpening = NO;
            if (!image && !error) return;
            if (image) {
                @try { if (rsePresent(image,0,nil,nil,nil,nil,YES,nil) == 0) return; } @catch (NSException *e) {}
            }
            NSAlert *alert = [NSAlert new];
            alert.messageText = error ?: rseBarText(@"无法打开跨屏标注窗口。",@"Could not open the multi-display editor.");
            [alert runModal];
        });
    });
    return 0;
}

static int rseOpen(NSData *bytes, uint32_t display, RSERegionAction *region) {
    if (rseWindow || rseOpening) return 3;
    if (!bytes.length || bytes.length > rseLimit) return 1;
    rseOpening = YES;
    rseLoad(bytes,nil,display,region);
    return 0;
}

static int rseOpenBytes(const uint8_t *bytes, size_t length, uint32_t display, RSETool output) {
    if (![NSThread isMainThread]) return 4;
    if (!bytes || !length || length > rseLimit) return 1;
    @autoreleasepool {
        @try {
            return rseOpen([NSData dataWithBytes:bytes length:length],display,rseRegionAction(output));
        }
        @catch (NSException *e) { return 4; }
    }
}
int rustshot_macos_editor(const uint8_t *bytes, size_t length, uint32_t display) {
    return rseOpenBytes(bytes,length,display,RSESelect);
}
int rustshot_macos_region_flow(const uint8_t *bytes, size_t length, uint32_t display, uint32_t action,
                              bool edit, bool keepHistory, uint32_t source) {
    if (!display) return 2;
    RSETool tool = rseRegionTool(action);
    if (tool == RSESelect || source > RSELastRegion || !bytes || !length || length > rseLimit) return 1;
    if (!NSThread.isMainThread) return 4;
    if (rseWindow || rseOpening) return 3;
    @autoreleasepool {
        @try {
            uint64_t generation = rustshot_macos_region_screen(display,source);
            if (!generation) return source == RSELastRegion ? 5 : 2;
            RSERegionAction *request = rseRegionAction(tool);
            request.edit = edit;
            request.source = (RSESource)source;
            request.generation = generation;
            request.privateFlow = !keepHistory;
            if (request.options && !keepHistory) request.options = rsqWithoutHistory(request.options);
            if (!edit && rseClipboardOutput(tool)) {
                int64_t version = -1;
                if (rustshot_macos_clipboard_version(&version) || version < 0) return 4;
                request.guardBoard = YES;
                request.clipboardVersion = (NSInteger)version;
            }
            return rseOpen([NSData dataWithBytes:bytes length:length],display,request);
        } @catch (NSException *e) { return 4; }
    }
}
int rustshot_macos_direct_region(const uint8_t *bytes, size_t length, uint32_t display, uint32_t action) {
    return rustshot_macos_region_flow(bytes,length,display,action,false,true,RSERegion);
}
int rustshot_macos_quick_region(const uint8_t *bytes, size_t length, uint32_t display) {
    return rustshot_macos_region_flow(bytes,length,display,5,false,true,RSERegion);
}
int rustshot_macos_edit_image(const uint8_t *bytes, size_t length) {
    return rustshot_macos_editor(bytes,length,0);
}
int rustshot_macos_edit_document(CGImageRef pixels, RSEPinDocument *document,
                                 RSEPinAccess *access, RSEDocumentApply apply) {
    if (!NSThread.isMainThread || !pixels || !apply || access.revoked) return 4;
    if (rseOpening || rseWindow) return 3;
    rseOpening = YES;
    @try {
        // Reuse the displayed, orientation-corrected image. Do not reload a
        // pathname, duplicate its original PNG or inspect the pasteboard.
        return rsePresent((__bridge id)pixels,0,nil,apply,document,access,NO,nil);
    } @catch (NSException *error) { return 4; }
    @finally { rseOpening = NO; }
}
int rustshot_macos_edit_pin(CGImageRef pixels, RSEPinApply apply) {
    if (!apply) return 4;
    return rustshot_macos_edit_document(pixels,nil,nil,
        ^NSString *(CGImageRef image, NSData *png, RSEPinDocument *document, BOOL sensitive) {
            return apply(image,png);
        });
}
// Headless pin test. Exercise a cropped annotation and the same PNG encoder
// without opening a panel or creating a live pin.
NSData *rustshot_macos_editor_pin_fixture(CGImageRef source) {
    if (!source || !rseApplyShortcut(36,NSEventModifierFlagCommand) ||
        !rseApplyShortcut(76,NSEventModifierFlagCommand) || rseApplyShortcut(36,0) ||
        rseApplyShortcut(36,NSEventModifierFlagCommand|NSEventModifierFlagShift)) return nil;
    RSEMark *mask = [RSEMark new];
    mask.tool = RSECover;
    mask.colour = NSColor.blackColor;
    mask.start = CGPointMake(2,2);
    mask.end = CGPointMake(6,6);
    return rseEncode(rseComposite(source,CGRectMake(2,2,6,6),@[mask],nil));
}

int rustshot_macos_editor_open(bool clipboard) {
    if (![NSThread isMainThread]) return 4;
    if (rseWindow || rseOpening) return 3;
    @autoreleasepool {
        @try {
            if (clipboard) {
                NSPasteboard *board = NSPasteboard.generalPasteboard;
                NSInteger version = board.changeCount;
                NSPasteboardType type = [board availableTypeFromArray:@[NSPasteboardTypePNG,
                    @"public.jpeg", @"public.heic", NSPasteboardTypeTIFF]];
                NSData *data = type ? [board dataForType:type] : nil;
                if (board.changeCount != version) return 4;
                return rseOpen(data,0,nil);
            }
            NSOpenPanel *panel = [NSOpenPanel openPanel];
            panel.allowedContentTypes = @[UTTypeImage];
            panel.resolvesAliases = NO;
            panel.canChooseDirectories = NO;
            panel.allowsMultipleSelection = NO;
            rseOpening = YES;
            [panel beginWithCompletionHandler:^(NSModalResponse response) {
                if (response != NSModalResponseOK || !panel.URL) { rseOpening = NO; return; }
                rseLoad(nil,panel.URL,0,nil);
            }];
            return 0;
        } @catch (NSException *e) {
            if (!clipboard) rseOpening = NO;
            return 4;
        }
    }
}

// Run against a new local board only. In particular, do not obtain the
// general board's version, write to it, or ask Vision for a live image.
int rustshot_macos_direct_text_test(void) {
    @autoreleasepool {
        NSPasteboard *board = nil;
        @try {
            board = [NSPasteboard pasteboardWithUniqueName];
            if (!board) return 1;
            [board clearContents];
            if (![board setString:@"initial" forType:NSPasteboardTypeString]) return 1;
            NSInteger old = board.changeCount;
            [board clearContents];
            if (![board setString:@"newer copy" forType:NSPasteboardTypeString]) return 2;
            NSInteger current = board.changeCount;
            NSString *text = @"  条目 01\nSample 4286\n";
            if (old == current || rsePublishString(board,old,text,YES) != RSEPublishChanged ||
                rsePublishString(board,current,nil,YES) != RSEPublishEmpty ||
                rsePublishString(board,current,@" \t\n　",YES) != RSEPublishEmpty ||
                rsePublishString(board,-1,text,YES) != RSEPublishFailed ||
                board.changeCount != current || ![[board stringForType:NSPasteboardTypeString] isEqual:@"newer copy"])
                return 3;
            if (rsePublishString(board,current,text,YES) != RSEPublished ||
                board.changeCount == current || board.pasteboardItems.count != 1 ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:text] ||
                [board dataForType:NSPasteboardTypePNG]) return 4;
            if (rsePublishString(board,current,@"stale",YES) != RSEPublishChanged ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:text]) return 5;
            return 0;
        } @catch (NSException *e) { return 6; }
        @finally { [board releaseGlobally]; }
    }
}

// No windows, screen capture, disk files or pasteboard. Use the production
// renderer on a synthetic source with different top and bottom rows.
bool rustshot_macos_editor_test(void) {
    @autoreleasepool {
        CGContextRef ctx = rseBitmap(8,6);
        if (!ctx) return false;
        CGContextSetRGBFillColor(ctx,0,0,1,1);
        CGContextFillRect(ctx,CGRectMake(0,0,8,6));
        CGContextSetRGBFillColor(ctx,0,1,0,1);
        CGContextFillRect(ctx,CGRectMake(0,4,8,2));
        id source = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
        CGContextRelease(ctx);
        if (!source) return false;
        RSEMark *mark = [RSEMark new];
        mark.tool = RSECover;
        mark.colour = [NSColor colorWithSRGBRed:1 green:0 blue:0 alpha:1];
        mark.start = CGPointMake(3,1);
        mark.end = CGPointMake(4,2);
        CGRect crop = CGRectMake(2,1,4,3);
        RSEMark *overlap = [RSEMark new];
        overlap.tool = RSEMosaic;
        overlap.start = mark.start;
        overlap.end = mark.end;
        overlap.colour = NSColor.blackColor;
        overlap.mosaic = rsePixelate((__bridge CGImageRef)source, rseBounds(mark), 4);
        if (!overlap.mosaic) return false;
        id result = rseRender((__bridge CGImageRef)source,crop,@[mark,overlap]);
        if (!result || !rseDecode(rseEncode(result))) return false;
        CGImageRef image = (__bridge CGImageRef)result;
        if (CGImageGetWidth(image) != 4 || CGImageGetHeight(image) != 3) return false;
        CFDataRef data = CGDataProviderCopyData(CGImageGetDataProvider(image));
        if (!data) return false;
        const uint8_t *p = CFDataGetBytePtr(data);
        size_t stride = CGImageGetBytesPerRow(image);
        bool ok = p[1] > 245 && p[4] > 245 && p[5] < 10 && p[stride+2] > 245;
        CFRelease(data);
        return ok && rsePixelate((__bridge CGImageRef)source,crop,4) != nil
                  && !rseDecode([@"invalid" dataUsingEncoding:NSUTF8StringEncoding]);
    }
}

#ifdef RUSTSHOT_SMOKE
extern bool rustshot_scroll_check(void);
bool rustshot_ocr_fixture(void *context, RSEByteSink sink, uint8_t kind) {
    @autoreleasepool {
        BOOL list = kind == 1, table = kind == 2;
        size_t w = list ? 592 : 900, h = list ? 2938 : (table ? 460 : 210);
        CGContextRef ctx = rseBitmap(w,h);
        if (!ctx) return false;
        CGContextSetRGBFillColor(ctx,1,1,1,1);
        CGContextFillRect(ctx,CGRectMake(0,0,w,h));
        if (table) {
            CGContextSetRGBFillColor(ctx,0,0,0,1);
            for (int i = 0; i <= 3; ++i)
                CGContextFillRect(ctx,CGRectMake(30,20+i*140,842,2));
            for (int i = 0; i <= 2; ++i)
                CGContextFillRect(ctx,CGRectMake(30+i*420,20,2,422));
        }
        id source = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
        CGContextRelease(ctx);
        if (!source) return false;
        NSMutableArray *marks = [NSMutableArray array];
        NSArray *labels = @[@"文字记录", @"图片标注", @"Clipboard", @"笔记", @"屏幕截图", @"Sample text"];
        NSArray *cells = @[@"SAMPLE",@"COUNT",@"APPLE",@"4286",@"PEAR",@"7395"];
        for (int i = 0; i < (list ? 67 : (table ? 6 : 1)); i++) {
            RSEMark *mark = [RSEMark new];
            mark.tool = RSEText;
            mark.start = list ? NSMakePoint(21+(i*43)%51,12+i*43+(i*13)%7) : NSMakePoint(45,55);
            mark.colour = NSColor.blackColor;
            mark.label = list ? [NSString stringWithFormat:@"%02d   %@    #%06d",i,
                labels[i%labels.count],(i*73129)%1000000] : @"SAMPLE 4286";
            mark.weight = list ? 4 : 16;
            if (table) {
                mark.start = NSMakePoint(75+(i%2)*420,55+(i/2)*140);
                mark.weight = 10;
                mark.label = cells[i];
            }
            [marks addObject:mark];
        }
        id rendered = rseRender((__bridge CGImageRef)source,CGRectMake(0,0,w,h),marks);
        NSData *png = rseEncode(rendered);
        if (!png.length) return false;
        sink(context,png.bytes,png.length);
        return true;
    }
}
// AppKit requires the real process main thread. Exercise the production canvas
// offscreen without ordering a window, asking for permissions or touching a board.
static int rseSmokeRectangleChange(id source, RSShape *polygon, BOOL rightClick) {
    RSECanvas *canvas = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    canvas.overlay = YES;
    canvas.source = source;
    [canvas configure];
    [canvas commitShape:polygon crop:polygon.crop];
    if (rightClick) {
        NSEvent *event = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown location:NSZeroPoint
            modifierFlags:0 timestamp:0 windowNumber:0 context:nil eventNumber:1 clickCount:1 pressure:1];
        [canvas rightMouseDown:event];
    } else [canvas invoke:RSESelect];
    // A click and a zero-area drag must not commit the old bounding box.
    NSPoint start = NSMakePoint(20,30);
    [canvas beginRectangleAt:start];
    [canvas dragRectangleTo:start];
    [canvas finishSelection];
    if (canvas.shape != polygon || canvas.history.count != 1 || !NSEqualRects(canvas.selection,polygon.crop) ||
        [canvas allowsSelectionSize]) return 44;
    NSRect b = NSMakeRect(20,30,65,70);
    [canvas beginRectangleAt:start];
    [canvas dragRectangleTo:NSMakePoint(NSMaxX(b),NSMaxY(b))];
    if (canvas.shape != polygon || !NSEqualRects(canvas.selection,polygon.crop)) return 45;
    [canvas finishSelection];
    if (canvas.shape || !NSEqualRects(canvas.selection,b) || canvas.history.count != 2 ||
        ![canvas allowsSelectionSize]) return 46;
    [canvas invoke:RSEUndo];
    if (canvas.shape != polygon || !NSEqualRects(canvas.selection,polygon.crop)) return 47;
    [canvas invoke:RSERedo];
    if (canvas.shape || !NSEqualRects(canvas.selection,b)) return 48;
    // A later corner adjustment belongs to that same rectangle.
    [canvas invoke:RSESelect];
    [canvas beginRectangleAt:NSMakePoint(NSMaxX(b),NSMaxY(b))];
    [canvas dragRectangleTo:NSMakePoint(90,110)];
    [canvas finishSelection];
    [canvas invoke:RSEUndo];
    if (canvas.shape != polygon) return 49;
    [canvas invoke:RSERedo];
    if (canvas.shape || !NSEqualRects(canvas.selection,NSMakeRect(20,30,70,80))) return 50;
    [canvas invoke:RSEUndo];
    [canvas invoke:RSEUndo];
    [canvas beginRectangleAt:NSMakePoint(120,110)];
    [canvas dragRectangleTo:NSMakePoint(150,140)];
    [canvas finishSelection];
    [canvas invoke:RSERedo];
    if (canvas.shape || canvas.undone.count || !NSEqualRects(canvas.selection,NSMakeRect(120,110,30,30))) return 51;
    // Independent mark redo survives ordinary rectangular reselection.
    RSEMark *line = [RSEMark new];
    line.tool = RSELine;
    [canvas commit:line];
    [canvas invoke:RSEUndo];
    [canvas rightMouseDown:nil]; // Start a new crop instead of resizing the current one.
    [canvas beginRectangleAt:NSMakePoint(180,200)];
    [canvas dragRectangleTo:NSMakePoint(210,250)];
    [canvas finishSelection];
    [canvas invoke:RSERedo];
    if (canvas.marks.firstObject != line || !NSEqualRects(canvas.selection,NSMakeRect(180,200,30,50))) return 52;
    return 0;
}

static int rseSmokeShapes(id source) {
    RSECanvas *canvas = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    canvas.overlay = YES;
    canvas.displayID = 1;
    canvas.source = source;
    [canvas configure];
    [canvas layoutSubtreeIfNeeded];
    [canvas invoke:RSEPolygon];
    [canvas stepShape:RSVertex value:NSMakeRect(10,20,0,0)];
    [canvas stepShape:RSVertex value:NSMakeRect(50,20,0,0)];
    [canvas stepShape:RSVertex value:NSMakeRect(10,60,0,0)];
    [canvas invoke:RSEUndo];
    if (!canvas.shapeDraft || canvas.shapeDraft.info.count != 2 || canvas.history.count) return 31;
    [canvas invoke:RSERedo];
    [canvas stepShape:RSDoubleVertex value:NSMakeRect(10,60,0,0)];
    if (canvas.shapeDraft || !canvas.shape || !NSEqualRects(canvas.selection,NSMakeRect(10,20,40,40)) ||
        ![canvas containsSelectedPoint:NSMakePoint(12,22)] || [canvas containsSelectedPoint:NSMakePoint(48,58)])
        return 32;
    RSEMark *testLens = [RSEMark new];
    testLens.tool = RSELens;
    testLens.start = NSMakePoint(13,23);
    testLens.end = NSMakePoint(25,35);
    if (!rseLensSafe(testLens,canvas.selection,canvas.shape,@[],nil)) return 136;
    testLens.start = NSMakePoint(22,27);
    testLens.end = NSMakePoint(35,42);
    // The center is still inside, but the far corner crosses the diagonal.
    if (rseLensSafe(testLens,canvas.selection,canvas.shape,@[],nil)) return 137;
    int reselect = rseSmokeRectangleChange(source,canvas.shape,NO);
    if (!reselect) reselect = rseSmokeRectangleChange(source,canvas.shape,YES);
    if (reselect) return reselect;
    for (NSButton *button in canvas.bar.subviews) {
        if ((button.tag == RSEScroll || button.tag == RSEMovie) && button.enabled) return 33;
    }
    id triangle = rseRenderSelection((__bridge CGImageRef)source,canvas.selection,canvas.marks,canvas.shape,canvas.watermark);
    if (!triangle || !rseDecode(rseEncode(triangle))) return 34;
    CGImageRef tri = (__bridge CGImageRef)triangle;
    size_t pitch = CGImageGetBytesPerRow(tri);
    NSData *data = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(tri)));
    const uint8_t *pixels = data.bytes;
    if (pitch < 160 || data.length < pitch*40 || pixels[3] != 255 || pixels[39*pitch+159] != 0) return 35;
    RSESmartPass *pass = [canvas prepareSmart];
    id scan = pass.renderInput;
    if (!scan) return 349;
    NSData *masked = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider((__bridge CGImageRef)scan)));
    [canvas finishSmart:pass apply:NO message:nil];
    if (![data isEqual:masked] || canvas.working) return 349;
    RSWatermark *stamp = rswMake(@"X",nil,0,12,100,0,0,RSWTile);
    id marked = rseRenderSelection((__bridge CGImageRef)source,canvas.selection,@[],canvas.shape,stamp);
    if (!stamp || !marked) return 113;
    CGImageRef markedTri = (__bridge CGImageRef)marked;
    NSData *markedBytes = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(markedTri)));
    if (markedBytes.length != data.length || [markedBytes isEqualToData:data]) return 114;
    for (NSUInteger i=3; i<data.length; i+=4)
        if (pixels[i] != ((const uint8_t *)markedBytes.bytes)[i]) return 115;

    RSEMark *cover = [RSEMark new];
    cover.tool = RSECover;
    cover.start = NSMakePoint(10,20);
    cover.end = NSMakePoint(20,30);
    cover.colour = [NSColor colorWithSRGBRed:1 green:0 blue:0 alpha:1];
    [canvas commit:cover];
    [canvas invoke:RSEUndo];
    [canvas invoke:RSEUndo];
    if (canvas.shape || canvas.marks.count || !NSIsEmptyRect(canvas.selection)) return 36;
    [canvas invoke:RSERedo];
    [canvas invoke:RSERegions];
    [canvas stepShape:RSAddArea value:NSMakeRect(10,20,10,10)];
    [canvas invoke:RSECancel];
    if (!canvas.shape || !canvas.shape.info.polygon || canvas.undone.count != 1) return 37;
    [canvas invoke:RSERedo];
    [canvas invoke:RSERegions];
    [canvas stepShape:RSAddArea value:NSMakeRect(10,20,10,10)];
    [canvas stepShape:RSAddArea value:NSMakeRect(40,20,10,10)];
    [canvas stepShape:RSRemoveArea value:NSMakeRect(12,22,4,4)];
    if (![canvas finishShape] || canvas.marks.firstObject != cover ||
        [canvas containsSelectedPoint:NSMakePoint(13,23)] || canvas.shape.info.outputWidth != 20)
        return 38;
    if ([canvas prepareSmart] || canvas.working) return 350;
    RSEPinDocument *attachment = nil;
    BOOL sensitive = rseSensitivePin(canvas.marks,canvas.shape,NO,NO,canvas.selection,canvas.full);
    id packed = rsePinPixels((__bridge CGImageRef)source,canvas.selection,canvas.marks,canvas.shape,
        canvas.watermark,(RSFStyle){0},RSEPin,sensitive,RSEPinDocumentLimit,&attachment);
    if (attachment || !sensitive || !rseSensitivePin(@[],canvas.shape,NO,NO,canvas.selection,canvas.full)) return 750;
    if (!packed || !rseDecode(rseEncode(packed))) return 39;
    CGImageRef output = (__bridge CGImageRef)packed;
    if (CGImageGetWidth(output) != 20 || CGImageGetHeight(output) != 10) return 40;
    NSData *bytes = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(output)));
    const uint8_t *p = bytes.bytes;
    // Premultiplied BGRA: red cover, transparent hole, white second piece.
    if (bytes.length != 800 || p[0] > 5 || p[2] < 250 || p[3] != 255 ||
        p[3*80+3*4+3] != 0 || p[15*4] < 250 || p[15*4+3] != 255) return 41;
    // The rearranged pixels can be searched, but their boxes cannot be
    // written back to the separated original areas.
    RSEFindForm *form = [[RSEFindForm alloc] initWithFrame:NSMakeRect(0,0,720,420)
        pass:[[RSEFindPass alloc] initWithCanvas:canvas] pixels:packed
        reading:rsDirectReadingFixture() text:@"Alpha 🎨\nBravo beta" plan:nil];
    form.search.stringValue = @"Bravo";
    [form refreshQuery];
    if (form.image.hits.count != 1 || form.highlight.enabled || [form applyHighlights]) return 730;
    [form discard];
    [canvas invoke:RSEUndo];
    if (!canvas.shape.info.polygon || canvas.marks.firstObject != cover) return 42;
    [canvas invoke:RSERedo];
    if (canvas.shape.info.polygon || canvas.shape.info.outputWidth != 20) return 43;
    return 0;
}

static id rseFillFixture(BOOL transparent) {
    CGContextRef ctx = rseBitmap(24,22);
    if (!ctx) return nil;
    // Red background, blue target in the upper half. A distant transparent
    // pixel must disqualify the original even though it is outside the ring.
    CGContextSetRGBFillColor(ctx,1,0,0,1);
    CGContextFillRect(ctx,CGRectMake(0,0,24,22));
    CGContextSetRGBFillColor(ctx,0,0,1,1);
    CGContextFillRect(ctx,CGRectMake(5,14,5,4));
    if (transparent) CGContextClearRect(ctx,CGRectMake(23,0,1,1));
    id image = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    CGContextRelease(ctx);
    return image;
}

// Only called with the synthetic 24 x 22 red/blue fixture. Never emit
// diagnostics from the production renderer or a user's pixels.
static BOOL rseMatchFillCrop(id output, CGRect crop, size_t firstBlueRow) {
    if (!output) {
        NSLog(@"Synthetic local fill: no output for crop %@",NSStringFromRect(crop));
        return NO;
    }
    CGImageRef image = (__bridge CGImageRef)output;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image), stride = CGImageGetBytesPerRow(image);
    NSData *bytes = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(image)));
    if (w != crop.size.width || h != crop.size.height || stride < 4*w || bytes.length < h*stride) {
        NSLog(@"Synthetic local fill: crop %@, image %zux%zu, stride %zu, length %lu",
              NSStringFromRect(crop),w,h,stride,(unsigned long)bytes.length);
        return NO;
    }
    for (size_t row=0; row<h; ++row) {
        for (size_t col=0; col<w; ++col) {
            size_t x = crop.origin.x+col, y = crop.origin.y+row;
            const uint8_t *p = (const uint8_t *)bytes.bytes+row*stride+4*col;
            BOOL blue = x>=5 && x<10 && y>=firstBlueRow && y<8;
            if (p[3]!=255 || p[1]>5 || p[blue?2:0]<250 || p[blue?0:2]>5) {
                NSLog(@"Synthetic local fill: crop %@ source (%zu,%zu), firstBlueRow %zu, expected %@, RGBA %u,%u,%u,%u",
                      NSStringFromRect(crop),x,y,firstBlueRow,blue ? @"blue" : @"red",
                      (unsigned)p[0],(unsigned)p[1],(unsigned)p[2],(unsigned)p[3]);
                return NO;
            }
        }
    }
    return YES;
}

static BOOL rseMatchFillPixels(id output, size_t firstBlueRow) {
    return rseMatchFillCrop(output,CGRectMake(0,0,24,22),firstBlueRow);
}

static BOOL rseFillPixels(RSECanvas *canvas, BOOL filled) {
    id output = rseRenderSelection((__bridge CGImageRef)canvas.source,canvas.selection,canvas.marks,canvas.shape,canvas.watermark);
    return rseMatchFillPixels(output,filled ? 8 : 4);
}

static NSEvent *rseLassoEvent(RSECanvas *, NSEventType, CGFloat, CGFloat);
static NSEvent *rseSmokeDigit(NSString *, NSEventModifierFlags, BOOL);

// Drive the real mouse-up path and hold the worker reply for explicit tests
// of cancellation, stale results and revalidation without a run loop.
@interface RSEFillProbe : RSECanvas
@end
@implementation RSEFillProbe
- (void)fillArea:(CGRect)bounds { [self prepareFill:bounds]; }
@end

// Test both legs and the round caps, even over pixels already red in the
// source. Expected coverage is independent of the worker's scanline bounds.
static BOOL rseCheckBentRuns(RSEMark *m) {
    if (!m.fillRuns.length || m.fillRuns.length % sizeof(RSEFillRun)) return NO;
    const RSEFillRun *runs = m.fillRuns.bytes;
    uint8_t mask[22][24] = {0};
    for (NSUInteger i=0; i<m.fillRuns.length / sizeof(RSEFillRun); ++i) {
        RSEFillRun run = runs[i];
        if (run.y >= 22 || !run.width || run.x+run.width > 24) return NO;
        for (int x=run.x; x<run.x+run.width; ++x) if (mask[run.y][x]++) return NO;
    }
    for (int y=0; y<22; ++y) for (int x=0; x<24; ++x) {
        CGFloat px = x+.5, py = y+.5;
        CGFloat dx = MAX(0,MAX(m.start.x-px,px-m.end.x));
        CGFloat dy = MAX(0,MAX(m.start.y-py,py-m.end.y));
        BOOL expected = hypot(dx,py-m.start.y) <= 2 || hypot(px-m.end.x,dy) <= 2;
        if (mask[y][x] != expected) {
            NSLog(@"Synthetic fill trace %@ to %@ at (%d,%d): expected %d, got %d",
                  NSStringFromPoint(m.start),NSStringFromPoint(m.end),x,y,expected,mask[y][x]);
            return NO;
        }
    }
    return YES;
}

static int rseSmokeFillBrush(void) {
    RSEFillProbe *v = [[RSEFillProbe alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    v.source = rseFillFixture(NO);
    if (!v.source) return 580;
    [v configure];
    NSButton *button = (NSButton *)[v.bar viewWithTag:RSEFillBrush];
    NSMenuItem *fill = [[v drawingMenuForSlot:@(RSEMosaic)] itemWithTag:RSEFillBrush];
    if (!fill.enabled) return 581;
    [v chooseDrawingTool:fill];
    [v layoutSubtreeIfNeeded];
    if (!button.enabled || button.hidden || !NSContainsRect(v.bar.bounds,button.frame)) return 581;
    if (v.tool != RSEFillBrush || !v.eraseTracking || v.fillSize != 16) return 582;
    [v invoke:RSEWeight];
    if (v.fillSize != 24 || v.pixelSize != 16 || v.weight != 4) return 583;
    [v adjustEraser:-100];
    [v keyDown:rseSmokeDigit(@"]",0,NO)];
    if (v.fillSize != 5) return 584;
    [v keyDown:rseSmokeDigit(@"[",0,NO)];
    [v invoke:RSEEdit];
    [v keyDown:rseSmokeDigit(@"f",0,NO)];
    if (v.tool != RSEFillBrush || v.fillSize != 4) return 585;
    [v layoutSubtreeIfNeeded];

    // A bent trace covers the top two rows of the blue block only. A
    // vertically mirrored mask would miss the block entirely. A bounding-box
    // replacement would also erase the lower two rows.
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,5,4.2)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,13,4.2)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,13,12.2)];
    if (!v.erasePointerVisible || v.draft.path.count != 2 || v.draft.weight != 4) return 586;
    CGContextRef preview = rseBitmap(24,22);
    if (!preview) return 587;
    CGContextTranslateCTM(preview,0,22);
    CGContextScaleCTM(preview,1,-1);
    rseDraw(preview,(__bridge CGImageRef)v.source,@[],v.draft,v.full,nil,nil,YES);
    CGContextFlush(preview);
    const uint8_t *rgba = CGBitmapContextGetData(preview);
    BOOL visible = rgba && rgba[(11*24+13)*4+1] > 80 && rgba[(11*24+6)*4+1] < 5;
    CGContextRelease(preview);
    if (!visible) return 588;
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,13,12.2)];
    RSEFillJob *job = v.fillJob;
    uint32_t rgb = 0;
    int status = job.stroke ? rseFillColor(job,&rgb) : -1;
    if (!job.stroke || !v.working || v.draft || status || rgb != 0xff0000) {
        NSLog(@"Synthetic fill trace: sample %@, working %d, draft %d, status %d, color %06x",
              NSStringFromRect(job.sample),v.working,v.draft != nil,status,rgb);
        return 589;
    }
    [v finishFill:job code:RSEFillOK rgb:rgb];
    RSEMark *patch = v.marks.lastObject;
    if (v.working || v.history.count != 1 || patch.tool != RSEFillBrush || !rseProtected(patch) ||
        !rseMaskTouches(patch,CGRectMake(13,11,1,1)) || rseMaskTouches(patch,CGRectMake(6,11,1,1)) ||
        rsePick(v.marks,CGPointMake(6,4),1)) return 590;
    id output = rseRenderSelection((__bridge CGImageRef)v.source,v.selection,v.marks,nil,nil);
    if (!rseMatchFillPixels(output,6)) {
        NSLog(@"Synthetic fill trace: %@ via %@ to %@, diameter %.3f, %lu runs, color %06x",
              NSStringFromPoint(patch.start),NSStringFromPoint(patch.path.firstObject.pointValue),
              NSStringFromPoint(patch.end),patch.weight,(unsigned long)(patch.fillRuns.length/sizeof(RSEFillRun)),rgb);
        return 591;
    }
    id decoded = rseDecode(rseEncode(output));
    if (!decoded || !rseMatchFillPixels(rseComposite((__bridge CGImageRef)decoded,v.full,@[],nil),6)) return 592;
    if (!rseCheckBentRuns(patch)) return 607;
    CGRect inset = CGRectMake(4,3,8,6);
    if (!rseMatchFillCrop(rseRender((__bridge CGImageRef)v.source,inset,v.marks),inset,6)) return 608;
    [v invoke:RSEUndo];
    if (!rseFillPixels(v,NO) || v.marks.count) return 593;
    [v invoke:RSERedo];
    if (v.marks.lastObject != patch || !rseCheckBentRuns(v.marks.lastObject) ||
        !rseMatchFillPixels(rseRender((__bridge CGImageRef)v.source,v.selection,v.marks),6)) return 594;
    [v invoke:RSEUndo];

    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,7,5)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,7,5)];
    job = v.fillJob;
    if (!job.stroke || job.stroke.path.count || rseFillColor(job,&rgb)) return 595;
    [v invoke:RSECancel];
    [v finishFill:job code:RSEFillOK rgb:rgb];
    if (v.working || v.history.count || v.undone.count != 1 || !rseFillPixels(v,NO)) return 596;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,7,5)];
    [v windowDidResignKey:nil];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,7,5)];
    if (v.draft || v.fillJob || v.history.count) return 597;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,7,5)];
    v.draft.brushOverflow = YES;
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,7,5)];
    if (v.draft || v.fillJob || v.history.count) return 598;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,7,3)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,7,3)];
    if (v.fillJob || v.history.count) return 599;
    // A replacement source invalidates even an already computed result.
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,7,5)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,7,5)];
    job = v.fillJob;
    if (!job.stroke || rseFillColor(job,&rgb)) return 604;
    v.source = rseFillFixture(NO);
    [v finishFill:job code:RSEFillOK rgb:rgb];
    if (v.working || v.history.count || !rseFillPixels(v,NO)) return 605;
    // Only the sampling ring intersects this solid cover.
    RSEMark *cover = [RSEMark new];
    cover.tool = RSECover;
    cover.colour = NSColor.blackColor;
    cover.start = CGPointMake(3,5);
    cover.end = CGPointMake(4,6);
    [v commit:cover];
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,7,5)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,7,5)];
    if (v.fillJob || v.marks.count != 1 || v.marks.firstObject != cover) return 600;
    [v invoke:RSEUndo];
    v.source = rseFillFixture(YES);
    RSEMark *line = [RSEMark new];
    line.tool = RSEFillBrush;
    line.start = line.end = CGPointMake(5,5);
    [v beginMark:line shift:YES];
    [v dragMarkTo:CGPointMake(12,5) shift:NO];
    job = [v prepareFill:rseBounds(line)];
    if (!job.stroke || job.stroke.path || job.knownOpaque || rseFillColor(job,&rgb) != RSEFillAlpha) return 601;
    [v finishFill:job code:RSEFillAlpha rgb:rgb];
    return v.working || v.marks.count || v.history.count ? 602 : 0;
}

static int rseSmokeLocalFill(void) {
    RSECanvas *canvas = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    canvas.source = rseFillFixture(NO);
    if (!canvas.source) return 63;
    [canvas configure];
    [canvas invoke:RSELocalFill];
    CGRect target = CGRectMake(5,4,5,4);
    if (canvas.tool != RSELocalFill || !rseFillPixels(canvas,NO)) return 64;
    if ([canvas prepareFill:CGRectMake(1,3,4,4)] || canvas.working || canvas.history.count) return 65;
    RSEFillJob *job = [canvas prepareFill:target];
    if (!job || !canvas.working || !CGRectEqualToRect(job.sample,CGRectMake(3,2,9,8))) return 66;
    uint32_t rgb = 0;
    int status = rseFillColor(job,&rgb);
    if (status || rgb != 0xff0000) return 67;
    [canvas finishFill:job code:status rgb:rgb];
    if (canvas.working || canvas.history.count != 1 || canvas.marks.lastObject.tool != RSELocalFill ||
        !rseFillPixels(canvas,YES) || rsePick(canvas.marks,NSMakePoint(7,6),1)) return 68;
    [canvas invoke:RSEUndo];
    if (!rseFillPixels(canvas,NO)) return 69;
    [canvas invoke:RSERedo];
    if (!rseFillPixels(canvas,YES)) return 70;
    [canvas invoke:RSEUndo];

    // A completed worker cannot beat a cancellation on the UI queue.
    job = [canvas prepareFill:target];
    if (!job || !job.knownOpaque || rseFillColor(job,&rgb)) return 71;
    [canvas invoke:RSECancel];
    [canvas finishFill:job code:RSEFillOK rgb:rgb];
    if (canvas.fillJob || canvas.working || canvas.marks.count || canvas.undone.count != 1) return 72;
    job = [canvas prepareFill:target];
    [canvas invoke:RSECancel];
    if (!job || rseFillColor(job,&rgb) != RSEFillCancelled) return 81;
    [canvas finishFill:job code:RSEFillCancelled rgb:rgb];
    job = [canvas prepareFill:target];
    if (!job) return 73;
    [canvas finishFill:job code:RSEFillIncomplete rgb:rgb];
    if (canvas.marks.count || canvas.history.count || canvas.undone.count != 1) return 74;
    for (NSInteger tool=RSEMosaic; tool<=RSECover; ++tool) {
        for (NSInteger x=3; x<=5; x+=2) {
            RSEMark *mask = [RSEMark new];
            mask.tool = tool;
            mask.colour = NSColor.blackColor;
            mask.start = NSMakePoint(x,5);
            mask.end = NSMakePoint(x+1,7);
            [canvas commit:mask];
            if ([canvas prepareFill:target] || canvas.working || canvas.marks.lastObject != mask ||
                canvas.history.count != 1) return 75;
            [canvas invoke:RSEUndo];
        }
    }
    [canvas invoke:RSERegions];
    [canvas stepShape:RSAddArea value:canvas.full];
    [canvas stepShape:RSRemoveArea value:NSMakeRect(6,5,1,1)];
    if (![canvas finishShape] || !canvas.shape) return 76;
    [canvas invoke:RSELocalFill];
    if (canvas.tool == RSELocalFill || [canvas prepareFill:target] || canvas.working) return 77;
    [canvas invoke:RSEFillBrush];
    if (canvas.tool == RSEFillBrush || [(NSButton *)[canvas.bar viewWithTag:RSEFillBrush] isEnabled]) return 603;
    [canvas invoke:RSEUndo];
    canvas.source = rseFillFixture(YES);
    if (!canvas.source) return 78;
    job = [canvas prepareFill:target];
    if (!job || job.knownOpaque || rseFillColor(job,&rgb) != RSEFillAlpha) return 79;
    [canvas finishFill:job code:RSEFillAlpha rgb:rgb];
    if (canvas.working || canvas.marks.count || canvas.history.count) return 80;
    return rseSmokeFillBrush();
}

static int rseSmokeShift(id source) {
    RSECanvas *canvas = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    canvas.source = source;
    [canvas configure];
    canvas.selection = NSMakeRect(100,50,80,60);
    NSPoint start = NSMakePoint(130,70), pointer = NSMakePoint(150,78);
    RSEMark *line = [RSEMark new];
    line.tool = RSELine;
    line.start = line.end = start;
    line.colour = [NSColor colorWithSRGBRed:0 green:0 blue:0 alpha:1];
    line.weight = 4;
    [canvas beginMark:line shift:NO];
    [canvas dragMarkTo:pointer shift:YES];
    if (line.end.y != start.y || line.end.x <= pointer.x) return 53;
    [canvas dragMarkTo:canvas.draftPointer shift:NO];
    if (!NSEqualPoints(line.end,pointer)) return 54;
    [canvas dragMarkTo:canvas.draftPointer shift:YES];
    [canvas commit:line];
    if (canvas.history.count != 1) return 55;
    id result = rseRenderSelection((__bridge CGImageRef)source,canvas.selection,canvas.marks,nil,nil);
    if (!result) return 56;
    CGImageRef image = (__bridge CGImageRef)result;
    size_t stride = CGImageGetBytesPerRow(image);
    NSData *bytes = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(image)));
    const uint8_t *p = bytes.bytes;
    if (stride < 320 || bytes.length < stride*60 || p[20*stride+45*4] > 5 ||
        p[26*stride+45*4] < 250) return 57;
    [canvas invoke:RSEUndo];
    [canvas invoke:RSERedo];
    if (canvas.marks.firstObject != line || line.end.y != start.y) return 58;

    for (NSNumber *type in @[@(RSEPen),@(RSEHighlight)]) {
        RSEMark *m = [line copy];
        m.tool = type.integerValue;
        [canvas beginMark:m shift:YES];
        [canvas dragMarkTo:NSMakePoint(160,90) shift:YES];
        [canvas dragMarkTo:pointer shift:NO];
        CGFloat angle = atan2(m.end.y-start.y,m.end.x-start.x)*180/M_PI;
        if (m.path || fabs(angle-(m.tool == RSEPen ? 22.5 : 0)) > .001) return 59;
        RSEMark *freehand = [line copy];
        freehand.tool = m.tool;
        [canvas beginMark:freehand shift:NO];
        [canvas dragMarkTo:NSMakePoint(160,90) shift:NO];
        [canvas dragMarkTo:pointer shift:YES];
        if (freehand.path.count != 2 || !NSEqualPoints(freehand.end,pointer)) return 60;
    }
    for (NSNumber *type in @[@(RSEBox),@(RSEOval),@(RSEMosaic),@(RSEArrow)]) {
        RSEMark *m = [line copy];
        m.tool = type.integerValue;
        [canvas beginMark:m shift:NO];
        [canvas dragMarkTo:NSMakePoint(100,50) shift:YES];
        if (fabs(m.end.x-110) > .001 || fabs(m.end.y-50) > .001) return 61;
        [canvas dragMarkTo:canvas.draftPointer shift:NO];
        if (!NSEqualPoints(m.end,NSMakePoint(100,50))) return 62;
    }
    return 0;
}

static int rseSmokeEditing(RSECanvas *canvas) {
    RSEMark *line = [RSEMark new];
    line.tool = RSELine;
    line.start = NSMakePoint(50,60);
    line.end = NSMakePoint(180,60);
    line.weight = 4;
    line.colour = [NSColor colorWithSRGBRed:0 green:0 blue:0 alpha:1];
    [canvas commit:line];
    RSEMark *text = [line copy];
    text.start = text.end = NSMakePoint(220,100);
    text.tool = RSEText;
    text.label = @"OLD";
    [canvas commit:text];
    [canvas invoke:RSEEdit];
    [canvas pickAt:NSMakePoint(100,60) doubleClick:NO];
    if (canvas.picked != line || !canvas.editingDrag) return 16;
    [canvas dragPickTo:NSMakePoint(130,90)];
    [canvas editKey:53 shift:NO];
    if (canvas.preview || canvas.editingDrag || canvas.history.count != 2 || canvas.marks[0] != line) return 17;
    [canvas pickAt:NSMakePoint(100,60) doubleClick:NO];
    [canvas dragPickTo:NSMakePoint(120,70)];
    [canvas dragPickTo:NSMakePoint(110,90)];
    [canvas finishDrag:YES];
    if (canvas.history.count != 3 || canvas.marks[1] != text ||
        !NSEqualPoints(canvas.picked.offset,NSMakePoint(10,30))) return 18;
    [canvas editKey:124 shift:NO];
    [canvas editKey:125 shift:YES];
    RSEMark *moved = canvas.picked;
    if (!NSEqualPoints(moved.offset,NSMakePoint(11,40)) ||
        !NSEqualPoints(line.offset,NSZeroPoint)) return 19;

    // With the line still selected, only the four ink rows may be dark.
    id rendered = rseRender((__bridge CGImageRef)canvas.source,canvas.selection,canvas.marks);
    if (!rendered) return 20;
    CGImageRef image = (__bridge CGImageRef)rendered;
    size_t stride = CGImageGetBytesPerRow(image);
    NSData *pixels = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(image)));
    if (stride < 4*190 || pixels.length < 111*stride) return 20;
    for (size_t y=52; y<=110; ++y) {
        const uint8_t *p = (const uint8_t *)pixels.bytes+y*stride+100*4;
        if ((y>=98 && y<102) ? p[0]>5 : p[0]<250) return 20;
    }
    [canvas invoke:RSEColour];
    [canvas invoke:RSEWeight];
    if (canvas.picked.weight != 8 || [canvas.picked.colour isEqual:moved.colour] || moved.weight != 4)
        return 21;
    [canvas invoke:RSEUndo];
    [canvas invoke:RSEUndo];
    if (canvas.picked != moved || canvas.undone.count != 2) return 22;
    [canvas editKey:51 shift:NO];
    if (canvas.picked || canvas.marks.count != 1 || canvas.marks[0] != text || canvas.undone.count) return 23;
    [canvas invoke:RSEUndo];
    if (canvas.picked != moved || canvas.marks[0] != moved || canvas.marks[1] != text) return 24;
    [canvas invoke:RSERedo];
    [canvas pickAt:NSMakePoint(222,102) doubleClick:NO];
    [canvas finishDrag:YES];
    if (canvas.picked != text) return 25;
    RSEMark *replacement = [text copy];
    replacement.label = @"NEW";
    [canvas applyText:replacement replacing:text];
    if (![canvas.picked.label isEqual:@"NEW"] || ![text.label isEqual:@"OLD"]) return 25;
    [canvas invoke:RSEUndo];
    if (canvas.picked != text) return 25;

    RSEMark *shape = [line copy];
    shape.tool = RSEArrow;
    if (!rseHit(shape,NSMakePoint(164,66),1)) return 26;
    shape.end = NSMakePoint(150,160);
    CGPoint middle = NSMakePoint(100,110);
    for (NSInteger tool=RSEBox; tool<=RSEOval; ++tool) {
        shape.tool = tool;
        if (!rseHit(shape,NSMakePoint(100,60),2) || rseHit(shape,middle,2)) return 26;
    }
    shape.tool = RSEPen;
    shape.path = [NSMutableArray arrayWithObject:[NSValue valueWithPoint:NSMakePoint(50,160)]];
    if (!rseHit(shape,NSMakePoint(50,150),2) || rseHit(shape,middle,2)) return 27;
    RSEMark *edge = rseMoved(@[shape],canvas.full,-500,-500).firstObject;
    if (!edge || NSMinX(rseInkBounds(edge)) != 0 || NSMinY(rseInkBounds(edge)) != 0) return 27;
    RSEMark *mask = [line copy];
    mask.start = NSMakePoint(80,45);
    mask.end = NSMakePoint(120,75);
    for (NSInteger tool=RSEMosaic; tool<=RSECover; ++tool) {
        mask.tool = tool;
        if (rsePick(@[line,mask],NSMakePoint(100,60),1)) return 28;
    }
    [canvas commit:line];
    [canvas commit:mask];
    [canvas pickAt:NSMakePoint(100,60) doubleClick:NO];
    [canvas editKey:51 shift:NO];
    if (canvas.picked || canvas.marks.lastObject != mask) return 29;
    return 0;
}

// Intercept the last UI step. Neither action may touch a real file or panel.
@interface RSESaveProbe : RSECanvas
@property RSETool command;
@property uint64_t fixtureGeneration;
@property(strong) RSQOptions *destination;
@property BOOL directText;
@property NSUInteger emissions;
@end
@implementation RSESaveProbe
- (uint64_t)currentScreenGeneration { return self.fixtureGeneration; }
- (void)renderTool:(RSETool)tool quickOptions:(RSQOptions *)options directText:(BOOL)directText {
    self.command = tool;
    self.destination = options;
    self.directText = directText;
    ++self.emissions;
}
@end

// Send view coordinates through the production mouse handlers on a half-size
// canvas. Only the final external action is intercepted by RSESaveProbe.
static NSEvent *rseLassoEvent(RSECanvas *canvas, NSEventType type, CGFloat x, CGFloat y) {
    NSRect image = canvas.frameForImage;
    CGPoint point = CGPointMake(NSMinX(image)+x*canvas.scale,NSMinY(image)+y*canvas.scale);
    return [NSEvent mouseEventWithType:type location:[canvas convertPoint:point toView:nil]
        modifierFlags:0 timestamp:0 windowNumber:0 context:nil eventNumber:1 clickCount:1 pressure:1];
}

static int rseSmokeLasso(id source) {
    RSESaveProbe *v = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,320,240)];
    v.overlay = YES;
    v.source = source;
    [v configure];
    [v layoutSubtreeIfNeeded];
    NSButton *button = (NSButton *)[v.bar viewWithTag:RSELasso];
    if (!button.enabled || ![button.toolTip containsString:@"⇧L"] || fabs(v.scale-.5) > .001) return 390;
    NSEvent *key = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:NSEventModifierFlagShift timestamp:0 windowNumber:0 context:nil
        characters:@"L" charactersIgnoringModifiers:@"L" isARepeat:NO keyCode:37];
    [v keyDown:key];
    if (!v.lasso || !NSEqualRects(v.lasso.host,v.full)) return 391;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,100,100)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,180,130)];
    [v invoke:RSECancel];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,100,190)];
    if (v.shapeDraft || v.regionDragging || v.history.count || v.bar.hidden) return 392;
    NSRect host = NSMakeRect(80,60,120,110);
    [v commitRectangle:host];
    RSEMark *cover = [RSEMark new];
    cover.tool = RSECover;
    cover.start = NSMakePoint(96,78);
    cover.end = NSMakePoint(116,94);
    cover.colour = [NSColor colorWithSRGBRed:1 green:0 blue:0 alpha:1];
    [v commit:cover];
    NSUInteger history = v.history.count;
    [v press:button];
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,78,70)];
    if (v.regionDragging) return 393;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,90,70)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,150,140)];
    [v invoke:RSECopy];
    if (v.command || !v.lasso || v.shapeDraft.lasso || v.history.count != history) return 394;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,90,70)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,250,70)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,200,100)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,130,100)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,130,160)];
    [v invoke:RSECopy];
    if (v.command || !v.regionDragging || v.lasso.count != 5 || [v finishShape]) return 395;
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,90,160)];
    RSShape *closed = v.shapeDraft;
    NSRect crop = NSMakeRect(90,70,110,90);
    if (!closed.lasso || !NSEqualRects(crop,closed.crop) || v.shape ||
        !NSEqualRects(v.selection,host) || v.history.count != history) return 396;
    [v invoke:RSEUndo];
    if (v.shapeDraft.lasso || v.history.count != history) return 397;
    [v invoke:RSERedo];
    if (v.shapeDraft != closed) return 398;
    [v invoke:RSECopy];
    if (v.command != RSECopy || v.shapeDraft || v.shape != closed || !NSEqualRects(v.selection,crop) ||
        ![v containsSelectedPoint:NSMakePoint(120,135)] || [v containsSelectedPoint:NSMakePoint(180,140)]) return 399;
    [v invoke:RSERecognize];
    if (v.command != RSERecognize || v.shape != closed) return 400;
    [v invoke:RSETable];
    if (v.command != RSETable || v.shape != closed) return 470;
    [v invoke:RSEPin];
    if (v.command != RSEPin || v.shape != closed) return 401;
    id output = rseRenderSelection((__bridge CGImageRef)source,v.selection,v.marks,v.shape,nil);
    if (!output || !rseDecode(rseEncode(output))) return 402;
    CGImageRef pixels = (__bridge CGImageRef)output;
    size_t stride = CGImageGetBytesPerRow(pixels);
    NSData *data = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(pixels)));
    if (CGImageGetWidth(pixels) != 110 || CGImageGetHeight(pixels) != 90 ||
        stride < 440 || data.length < 90*stride) return 403;
    const uint8_t *bytes = data.bytes;
    const uint8_t *red = bytes + 15*stride + 12*4;
    const uint8_t *clear = bytes + 70*stride + 90*4;
    if (red[0] > 5 || red[2] < 250 || red[3] != 255 ||
        clear[0] || clear[1] || clear[2] || clear[3] || bytes[65*stride+30*4+3] != 255) return 404;
    RSESmartPass *pass = [v prepareSmart];
    id scan = pass.renderInput;
    if (!scan) return 405;
    NSData *masked = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider((__bridge CGImageRef)scan)));
    [v finishSmart:pass apply:NO message:nil];
    if (![masked isEqual:data]) return 406;
    [v invoke:RSEUndo];
    if (v.shape || !NSEqualRects(v.selection,host) || v.marks.firstObject != cover) return 407;
    [v invoke:RSERedo];
    if (v.shape != closed || v.marks.firstObject != cover || v.history.count != history+1) return 408;
    [v invoke:RSEArrow];
    if (v.tool != RSEArrow || v.shape != closed) return 409;
    return 0;
}

static BOOL rseSmokeObjectKey(RSECanvas *canvas, NSString *key, unsigned short code, BOOL shift) {
    NSEventModifierFlags flags = NSEventModifierFlagCommand | (shift ? NSEventModifierFlagShift : 0);
    NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags
        timestamp:0 windowNumber:0 context:nil characters:key charactersIgnoringModifiers:key
        isARepeat:NO keyCode:code];
    return [canvas performKeyEquivalent:event];
}

// The crossing at (80,50) is red or blue depending on stacking. A black cover
// must win even when a light stroke is later drawn on top of the same pixel.
static BOOL rseSmokeCrossing(RSECanvas *canvas, uint8_t red, uint8_t blue) {
    id rendered = rseRender((__bridge CGImageRef)canvas.source,canvas.selection,canvas.marks);
    if (!rendered) return NO;
    CGImageRef image = (__bridge CGImageRef)rendered;
    size_t stride = CGImageGetBytesPerRow(image);
    NSData *data = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(image)));
    if (stride < 81*4 || data.length < 51*stride) return NO;
    const uint8_t *pixel = (const uint8_t *)data.bytes+50*stride+80*4;
    return abs(pixel[0]-red) < 5 && pixel[1] < 5 && abs(pixel[2]-blue) < 5 && pixel[3] == 255;
}

static int rseSmokeObjects(id source) {
    RSESaveProbe *v = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    v.source = source;
    [v configure];
    RSEMark *a = [RSEMark new];
    a.tool = RSELine;
    a.start = NSMakePoint(30,50); a.end = NSMakePoint(145,50);
    a.weight = 4;
    a.colour = [NSColor colorWithSRGBRed:1 green:0 blue:0 alpha:1];
    RSEMark *b = [a copy];
    b.start = NSMakePoint(80,25); b.end = NSMakePoint(80,75);
    b.colour = [NSColor colorWithSRGBRed:0 green:0 blue:1 alpha:1];
    RSEMark *c = [a copy], *d = [a copy];
    c.offset = NSMakePoint(0,50);
    d.offset = NSMakePoint(0,100);
    for (RSEMark *item in @[a,b,c,d]) [v commit:item];
    [v invoke:RSEEdit];
    NSPoint first = NSMakePoint(50,50), third = NSMakePoint(50,100);
    [v pickAt:third doubleClick:NO];
    [v finishDrag:YES];
    [v pickAt:first doubleClick:NO toggle:YES];
    [v pickAt:first doubleClick:NO toggle:YES];
    if (v.picks.count != 1 || v.picked != c || v.editingDrag) return 81;
    [v pickAt:first doubleClick:NO toggle:YES];
    [v pickAt:third doubleClick:NO];
    [v dragPickTo:NSMakePoint(60,120)];
    if (v.preview.count != 2 || !NSEqualPoints(v.preview[0].offset,NSMakePoint(10,70))) return 82;
    [v finishDrag:YES];
    if (v.history.count != 5 || v.marks[1] != b || v.marks[3] != d ||
        !NSEqualPoints(v.marks[0].offset,NSMakePoint(10,20))) return 83;
    [v editKey:124 shift:NO];
    [v editKey:125 shift:YES];
    [v invoke:RSEColour];
    [v invoke:RSEWeight];
    if (v.history.count != 9 || v.marks[2].weight != 8 || v.marks[0].weight != 8 ||
        ![v.marks[0].colour isEqual:v.marks[2].colour] || v.marks[1] != b ||
        !NSEqualPoints(v.marks[2].offset,NSMakePoint(11,80)) ||
        !NSEqualPoints(v.marks[0].offset,NSMakePoint(11,30))) return 84;
    for (int i=0; i<5; ++i) [v invoke:RSEUndo];
    if (![v.picks isEqualToArray:@[c,a]] || ![v.marks isEqualToArray:@[a,b,c,d]]) return 85;
    // Plain Command-C still invokes image output (intercepted by the probe).
    if (!rseSmokeObjectKey(v,@"c",8,NO) || v.command != RSECopy) return 86;
    v.command = RSESelect;
    if (!rseSmokeObjectKey(v,@"C",8,YES) || v.command != RSESelect ||
        ![v.copiedMarks isEqualToArray:@[a,c]] || v.undone.count != 5) return 87;
    if (!rseSmokeObjectKey(v,@"d",2,NO) || v.marks.count != 6 || v.undone.count ||
        v.picks.count != 2 || v.marks[4] == a || v.picked != v.marks[5] ||
        !NSEqualPoints(v.marks[4].offset,NSMakePoint(12,12)) ||
        !NSEqualPoints(v.marks[5].offset,NSMakePoint(12,62))) return 88;
    [v invoke:RSEUndo];
    [v editKey:51 shift:NO];
    if (v.picked || ![v.marks isEqualToArray:@[b,d]]) return 89;
    if (!rseSmokeObjectKey(v,@"V",9,YES) || v.marks.count != 4 ||
        !NSEqualPoints(v.marks[3].offset,NSMakePoint(12,62))) return 90;
    [v invoke:RSEUndo];
    [v invoke:RSEUndo];
    if (!rseSmokeObjectKey(v,@"]",30,NO) || ![v.marks isEqualToArray:@[b,a,d,c]] ||
        !rseSmokeCrossing(v,255,0)) return 91;
    if (!rseSmokeObjectKey(v,@"[",33,NO) || ![v.marks isEqualToArray:@[a,b,c,d]] ||
        !rseSmokeCrossing(v,0,255)) return 92;
    if (!rseSmokeObjectKey(v,@"}",30,YES) || ![v.marks isEqualToArray:@[b,d,a,c]]) return 93;
    NSMenuItem *back = [v.objectMenu itemWithTag:RSEObjectBack];
    if (!back.enabled) return 94;
    [v chooseObjectAction:back];
    if (![v.marks isEqualToArray:@[a,c,b,d]] || [v.objectMenu itemWithTag:RSEObjectBack].enabled) return 95;
    [v invoke:RSEUndo];
    if (!rseSmokeObjectKey(v,@"Z",6,YES) || ![v.marks isEqualToArray:@[a,c,b,d]]) return 96;
    [v editObjects:RSEObjectCopy];
    RSEMark *cover = [a copy];
    cover.tool = RSECover; cover.colour = NSColor.blackColor;
    cover.start = NSMakePoint(70,40); cover.end = NSMakePoint(90,60);
    [v commit:cover];
    RSEMark *top = [b copy];
    top.colour = NSColor.whiteColor;
    [v commit:top];
    if (v.copiedMarks || rseOrdered(v.marks,@[top],RSEObjectBack) || !rseSmokeCrossing(v,0,0)) return 97;
    [v pickAt:first doubleClick:NO];
    [v finishDrag:YES];
    [v editObjects:RSEObjectCopy];
    [v editObjects:RSEObjectDuplicate];
    if (v.picked != a || v.copiedMarks || v.marks.count != 6) return 98;
    for (NSInteger tool=RSEMosaic; tool<=RSELocalFill; ++tool) {
        RSEMark *mask = [cover copy];
        mask.tool = tool;
        if (rseOrdered(@[a,mask,b],@[a],RSEObjectFront) || rseCanTransfer(@[a],@[mask])) return 99;
    }
    NSMutableArray *full = [NSMutableArray arrayWithObject:a];
    while (full.count < 256) [full addObject:[b copy]];
    v.marks = full;
    NSUInteger count = v.history.count;
    [v editObjects:RSEObjectDuplicate];
    return v.marks.count == 256 && v.history.count == count ? 0 : 100;
}

static int rseSmokeDirectRegions(id source) {
    const RSETool expected[] = {RSESelect,RSECopy,RSEPin,RSERecognize,RSECopyAndSave,
        RSEQuickSave,RSECopyAndPin,RSESaveAndPin,RSECopySaveAndPin,RSECopyTable,RSECopyQR,RSEOpenQR};
    if (rseRegionTool(0) != RSESelect || rseRegionTool(12) != RSESelect ||
        rustshot_macos_direct_region(NULL,0,0,1) != 2 || rustshot_macos_direct_region(NULL,0,1,12) != 1)
        return 560;
    for (uint32_t mode=1; mode<sizeof(expected)/sizeof(expected[0]); ++mode) {
        RSESaveProbe *v = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,320,240)];
        v.overlay = YES;
        v.displayID = 1;
        v.source = source;
        v.regionAction = rseRegionAction(rseRegionTool(mode));
        [v configure];
        [v layoutSubtreeIfNeeded];
        RSQOptions *snapshot = v.regionAction.options;
        if (v.regionAction.output != expected[mode] || (snapshot != nil) != rseQuickOutput(expected[mode]) ||
            ![v.hint.stringValue isEqual:rseRegionHint(expected[mode])] || v.allowsSelectionSize ||
            [(NSButton *)[v.bar viewWithTag:RSERegions] isEnabled]) return 561;
        [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,40,70)];
        [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,40,70)];
        if (v.emissions || !v.regionAction || !NSIsEmptyRect(v.selection)) return 562;
        [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,40,70)];
        [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,110,180)];
        [v windowDidResignKey:nil];
        [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,110,180)];
        if (v.selecting || v.emissions || !v.regionAction || !NSIsEmptyRect(v.selection)) return 563;
        [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,240,200)];
        [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,55,66)];
        if (v.emissions) return 564;
        [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,40,70)];
        if (v.emissions != 1 || v.command != expected[mode] || v.directText != (mode == 3) ||
            v.regionAction || v.destination != snapshot || !NSEqualRects(v.selection,NSMakeRect(40,70,200,130))) return 565;
        // Simulate an output failure, reselect, then explicitly start ordinary OCR.
        [v rightMouseDown:nil];
        [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,20,60)];
        [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,130,110)];
        if (v.emissions != 1 || !NSEqualRects(v.selection,NSMakeRect(20,60,110,50))) return 566;
        [v invoke:RSERecognize];
        if (v.emissions != 2 || v.command != RSERecognize || v.directText) return 567;

        [v rightMouseDown:nil];
        v.regionAction = rseRegionAction(expected[mode]);
        [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,40,70)];
        [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,190,220)];
        [v invoke:RSECancel];
        [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,190,220)];
        if (v.regionAction || v.emissions != 2 || !NSIsEmptyRect(v.selection)) return 568;
        v.rendering = v.working = YES;
        if ([v acceptRender] || v.rendering || v.working) return 569;
        v.regionAction = rseRegionAction(expected[mode]);
        NSEvent *all = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
            modifierFlags:NSEventModifierFlagCommand timestamp:0 windowNumber:0 context:nil
            characters:@"a" charactersIgnoringModifiers:@"a" isARepeat:NO keyCode:0];
        if (![v performKeyEquivalent:all] || v.regionAction || !NSEqualRects(v.selection,v.full) ||
            v.emissions != 2) return 570;
    }
    return 0;
}

static int rseSmokeFlowSources(id source) {
    RSERegionMemory *memory = [RSERegionMemory new];
    NSDictionary *layout = @{@7:@[@"A",@0,@640,@480],@8:@[@"B",@640]};
    uint64_t generation = [memory observe:layout display:7];
    if (!generation || [memory observe:layout display:8] != generation ||
        [memory observe:layout display:6]) return 1450;
    RSESaveProbe *view = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    view.overlay = YES;
    view.displayID = 7;
    view.source = source;
    [view configure];
    NSRect crop = NSMakeRect(32,64,128,96);
    RSERegionAction *previous = rseRegionAction(RSECopy);
    previous.source = RSELastRegion;
    previous.generation = generation;
    if (rsePrepareRegion(view,previous,memory)) return 1451;
    for (NSValue *bad in @[[NSValue valueWithRect:view.full],[NSValue valueWithRect:NSZeroRect],
        [NSValue valueWithRect:NSMakeRect(630,10,30,20)],[NSValue valueWithRect:NSMakeRect(1.5,2,100,60)]]) {
        [memory remember:bad.rectValue size:view.full.size display:7];
        if (memory.display) return 1452;
    }
    [memory remember:crop size:view.full.size display:7];
    if (rsePrepareRegion(view,previous,memory) ||
        !NSIsEmptyRect([memory recover:8 size:view.full.size]) ||
        !NSIsEmptyRect([memory recover:7 size:NSMakeSize(1280,960)])) return 1453;
    NSButton *done = (NSButton *)[view.bar viewWithTag:RSEComplete];
    view.fixtureGeneration = memory.generation;
    for (uint32_t origin=RSERegion; origin<=RSELastRegion; ++origin)
        for (uint32_t mode=1; mode<=11; ++mode) for (int edit=0; edit<=1; ++edit) {
            RSERegionAction *request = rseRegionAction(rseRegionTool(mode));
            request.generation = memory.generation;
            request.source = (RSESource)origin;
            request.edit = edit;
            request.privateFlow = YES;
            view.emissions = 0;
            if (!rsePrepareRegion(view,request,memory) || !view.privateFlow ||
                view.flowOutput != request.output || !!view.regionAction == !!edit) return 1454;
            [view refresh];
            rseStartPreparedRegion(view);
            rseStartPreparedRegion(view);
            if (origin == RSERegion) {
                if (view.emissions || !NSIsEmptyRect(view.selection)) return 1455;
                view.rectanglePreview = crop;
                [view finishSelection];
            }
            if (!NSEqualRects(view.selection,origin == RSECurrentScreen ? view.full : crop) ||
                view.regionAction || view.emissions != (edit ? 0 : 1)) return 1456;
            if (edit) {
                [view refresh];
                if (!done.enabled || ![done.toolTip containsString:rseFlowName(request.output)]) return 1457;
                [view press:done];
            }
            if (view.emissions != 1 || view.command != request.output || view.directText != (mode == 3) ||
                !!view.destination != !!rseQuickOutput(request.output)) return 1458;
        }
    previous.generation = memory.generation;
    if (!rsePrepareRegion(view,previous,memory)) return 1459;
    view.emissions = 0;
    view.fixtureGeneration++;
    rseStartPreparedRegion(view);
    if (view.emissions || view.regionAction) return 1460;
    for (NSDictionary *changed in @[@{@7:@[@"other",@0,@640,@480],@8:layout[@8]},
        @{@7:@[@"A",@90,@640,@480],@8:layout[@8]},@{@7:layout[@7],@8:@[@"B",@860]}]) {
        [memory observe:layout display:7];
        [memory remember:crop size:view.full.size display:7];
        previous.generation = memory.generation;
        [memory observe:changed display:7];
        if (memory.display || rsePrepareRegion(view,previous,memory)) return 1461;
    }
    return 0;
}

static BOOL rseSmokeQuickSave(void) {
    RSESaveProbe *view = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,100,100)];
    view.regionAction = rseRegionAction(RSEQuickSave);
    RSQOptions *snapshot = view.regionAction.options;
    [view finishSelection];
    if (view.command != RSESelect || !view.regionAction.options) return NO;
    view.rectanglePreview = NSMakeRect(4,5,10,12);
    [view finishSelection];
    if (view.command != RSEQuickSave || view.destination != snapshot || view.regionAction) return NO;
    view.command = RSESelect;
    [view finishSelection]; // a retry or normal selection must not save on release
    if (view.command != RSESelect) return NO;
    NSEventModifierFlags extra[] = {0, NSEventModifierFlagControl, NSEventModifierFlagOption};
    for (NSInteger quick=0; quick<3; ++quick) {
        view.command = RSESelect;
        NSEventModifierFlags flags = NSEventModifierFlagCommand | extra[quick];
        NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags
            timestamp:0 windowNumber:0 context:nil characters:@"s" charactersIgnoringModifiers:@"s"
            isARepeat:NO keyCode:1];
        if (![view performKeyEquivalent:event] || view.command != (quick ? RSEQuickSave : RSESave)) return NO;
    }
    for (int repeat = 0; repeat < 2; ++repeat) {
        view.command = RSESelect;
        NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
            modifierFlags:NSEventModifierFlagCommand|NSEventModifierFlagShift timestamp:0 windowNumber:0 context:nil
            characters:@"\r" charactersIgnoringModifiers:@"\r" isARepeat:repeat keyCode:36];
        if (![view performKeyEquivalent:event] || view.command != (repeat ? RSESelect : RSECopyAndSave)) return NO;
    }
    return YES;
}

// Check the actual image-pixel composition, not the small panel preview.
// Read the RGBA backing produced by rseBitmap directly. rsfDraw is for
// the finish engine and converts to BGRA, including on Apple Silicon.
static NSData *rseCompositePixels(id output, CGRect crop) {
    CGImageRef image = (__bridge CGImageRef)output;
    if (!image || CGImageGetWidth(image) != crop.size.width || CGImageGetHeight(image) != crop.size.height ||
        CGImageGetBytesPerRow(image) != crop.size.width*4) return nil;
    NSData *data = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(image)));
    return data.length == crop.size.width*crop.size.height*4 ? data : nil;
}

static NSData *rseWatermarkPixels(id source, CGRect crop, NSArray *marks, RSWatermark *watermark) {
    id output = rseRenderSelection((__bridge CGImageRef)source,crop,marks,nil,watermark);
    return rseCompositePixels(output,crop);
}

// Nonzero crop origin, original image coordinates and a white source. Sample
// the actual composited pixels, independently of hit geometry and toolbar state.
static BOOL rseArrowSample(NSData *pixels, NSUInteger x, NSUInteger y, BOOL black) {
    if (pixels.length != 384*216*4 || x < 32 || x >= 416 || y < 18 || y >= 234) return NO;
    const uint8_t *p = (const uint8_t *)pixels.bytes+4*((y-18)*384+x-32);
    return p[3] == 255 && (black ? p[0] < 70 : p[0] > 245);
}
static int rseSmokeArrows(id source) {
    RSEAxis stationary[] = {
        {{100,40},{100,200},{0,40}},
        {{200,90},{40,90},{-40,0}}
    };
    for (int i=0; i<2; ++i) {
        RSEArrowPaths p = rseaPaths(stationary[i],RSEAClassic,4);
        CGPoint inside = i ? CGPointMake(50,90) : CGPointMake(100,190);
        CGPoint wrong = i ? CGPointMake(30,90) : CGPointMake(90,200);
        BOOL ok = p.heads && CGPathContainsPoint(p.heads,NULL,inside,false)
            && !CGPathContainsPoint(p.heads,NULL,wrong,false);
        rseaRelease(p);
        if (!ok) return 212+i;
    }
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,620)];
    v.source = source;
    [v configure];
    v.selection = NSMakeRect(32,18,384,216);
    [v refresh];
    [v layoutSubtreeIfNeeded];
    NSButton *style = (NSButton *)[v.bar viewWithTag:RSEArrowStyle];
    if (!style.enabled || v.tool != RSEArrow ||
        [v.arrowMenu itemWithTag:RSEAClassic].state != NSControlStateValueOn) return 190;
    RSEMark *mark = nil;
    for (NSInteger kind=RSEAClassic; kind<=RSEADart; ++kind) {
        NSMenuItem *item = [v.arrowMenu itemWithTag:kind];
        if (!item.enabled) return 191;
        [v chooseArrow:item];
        mark = [RSEMark new];
        mark.tool = v.tool;
        mark.weight = 4;
        mark.colour = NSColor.blackColor;
        mark.start = mark.end = NSMakePoint(72,90);
        [v beginMark:mark shift:NO];
        [v dragMarkTo:NSMakePoint(272,90) shift:NO];
        v.draft = nil;
        if (rseKind(mark) != kind || mark.dashed || v.history.count) return 192;
        NSData *pixels = rseWatermarkPixels(source,v.selection,@[mark],nil);
        if (!rseArrowSample(pixels,200,90,YES)) return 193;
        BOOL open = kind == RSEASingle || kind == RSEADouble;
        BOOL both = kind == RSEADouble || kind == RSEAFilledDouble;
        CGPoint wing = CGPointMake(open ? 252 : 262,open ? 96 : 93);
        if (kind == RSEAClassic) wing = CGPointMake(256,95);
        if (kind == RSEADart) wing = CGPointMake(259,96);
        if (!rseArrowSample(pixels,wing.x,wing.y,kind != RSEALine) ||
            !rseArrowSample(pixels,343-wing.x,wing.y,both)) return 194;
        if (kind != RSEALine && (!rseHit(mark,wing,0) || !CGRectContainsPoint(rseInkBounds(mark),wing)))
            return 195;
        if (open && !rseArrowSample(pixels,252,93,NO)) return 196;
        RSEMark *tiny = [mark copy];
        tiny.end = NSMakePoint(74,90);
        CGRect bounds = rseInkBounds(tiny);
        if (CGRectIsEmpty(bounds) || CGRectGetWidth(bounds) > 7 || CGRectGetHeight(bounds) > 7 ||
            !rseHit(tiny,NSMakePoint(73,90),1)) return 197;
        tiny.end = tiny.start;
        if (rseHit(tiny,tiny.start,1)) return 198;
    }
    if ([v.arrowMenu itemWithTag:RSEADashed].enabled) return 199;
    [v chooseArrow:[v.arrowMenu itemWithTag:RSEALine]];
    [v chooseArrow:[v.arrowMenu itemWithTag:RSEADashed]];
    RSEMark *line = [mark copy];
    line.tool = v.tool;
    [v beginMark:line shift:NO];
    [v commit:line];
    NSData *dashes = rseWatermarkPixels(source,v.selection,v.marks,nil);
    if (line.tool != RSELine || !line.dashed || !rseArrowSample(dashes,82,90,YES) ||
        !rseArrowSample(dashes,90,90,NO) || !rseArrowSample(dashes,99,90,YES) ||
        !rseHit(line,NSMakePoint(90,90),0)) return 200;
    [v invoke:RSEEdit];
    [v pickAt:NSMakePoint(90,90) doubleClick:NO];
    [v finishDrag:YES];
    [v chooseArrow:[v.arrowMenu itemWithTag:RSEADouble]];
    RSEMark *arrow = v.picked;
    NSData *heads = rseWatermarkPixels(source,v.selection,v.marks,nil);
    if (!arrow.dashed || arrow.tool != RSEArrow || rseKind(arrow) != RSEADouble ||
        !rseArrowSample(heads,252,96,YES) || !rseArrowSample(heads,91,96,YES)) return 201;
    [v chooseArrow:[v.arrowMenu itemWithTag:RSEASolid]];
    arrow = v.picked;
    NSUInteger before = v.history.count;
    CGPoint middle = NSMakePoint(172,90), bend = NSMakePoint(172,170);
    for (int i=0; i<2; ++i) {
        [v pickAt:middle doubleClick:NO];
        [v dragPickTo:bend];
        if (!v.bending || v.preview.count != 1 || !rseHit(v.preview.firstObject,bend,0)) return 202;
        if (!i) {
            [v editKey:53 shift:NO];
            if (v.preview || v.bending || v.picked != arrow || v.history.count != before) return 203;
        } else [v finishDrag:YES];
    }
    RSEMark *curved = v.picked;
    NSData *output = rseWatermarkPixels(source,v.selection,v.marks,nil);
    if (v.history.count != before+1 || curved.dashed || !rseArrowSample(output,172,170,YES) ||
        !rseArrowSample(output,172,90,NO) || rseHit(curved,middle,0) ||
        !CGRectContainsPoint(rseInkBounds(curved),bend)) return 204;
    [v invoke:RSEUndo];
    if (v.picked != arrow) return 205;
    [v invoke:RSERedo];
    if (v.picked != curved) return 206;
    [v chooseArrow:[v.arrowMenu itemWithTag:RSEAStraighten]];
    if (v.picked == curved || !rseHit(v.picked,middle,0) || [v.arrowMenu itemWithTag:RSEAStraighten].enabled)
        return 207;
    [v invoke:RSEUndo];
    RSEMark *moved = rseMoved(@[curved],v.selection,14,5).firstObject;
    if (!moved || !rseHit(moved,NSMakePoint(186,175),0) ||
        !CGPointEqualToPoint(rseArrowHandle(moved),NSMakePoint(186,175))) return 208;

    // Mixed selection, one history entry, unchanged unrelated mark, stale
    // menu protection and the solid dart constraint for a former dashed line.
    RSEMark *box = [line copy];
    box.tool = RSEBox;
    box.end = NSMakePoint(100,110);
    [v commit:box];
    [v commit:line];
    v.picks = @[curved,box,line];
    before = v.history.count;
    NSMenuItem *stale = [v.arrowMenu itemWithTag:RSEASingle];
    [v chooseArrow:[v.arrowMenu itemWithTag:RSEADart]];
    [v chooseArrow:stale];
    if (v.history.count != before+1 || v.marks[1] != box || v.picks.count != 3 ||
        rseKind(v.marks[0]) != RSEADart || rseKind(v.marks[2]) != RSEADart ||
        v.marks[2].dashed || [v.arrowMenu itemWithTag:RSEADashed].enabled ||
        !rseArrowSample(rseWatermarkPixels(source,v.selection,v.marks,nil),172,170,YES)) return 209;
    [v invoke:RSEUndo];
    if (v.marks[0] != curved || v.marks[2] != line || !v.picked.dashed) return 210;
    RSEMark *cover = [box copy];
    cover.tool = RSECover;
    cover.start = NSMakePoint(156,155);
    cover.end = NSMakePoint(190,185);
    cover.colour = NSColor.whiteColor;
    [v commit:cover];
    v.picks = @[curved];
    if ([v showBendHandle:curved] || rsePick(v.marks,bend,1) ||
        !rseArrowSample(rseWatermarkPixels(source,v.selection,v.marks,nil),172,170,NO)) return 211;
    return 0;
}

// Exercise double-click routing without presenting a sheet.
@interface RSETextProbe : RSESaveProbe
@property(strong) RSEMark *requested;
@end
@implementation RSETextProbe
- (void)editText:(RSEMark *)mark replacing:(BOOL)editing {
    self.requested = editing ? mark : nil;
}
@end

static int rseSmokeMultiline(id source) {
    if (rseTextKey(36,0,YES) != RSETextSystemKey || rseTextKey(53,0,YES) != RSETextSystemKey ||
        rseTextKey(36,NSEventModifierFlagShift,YES) != RSETextSystemKey ||
        rseTextKey(36,0,NO) != RSETextApply || rseTextKey(76,0,NO) != RSETextApply ||
        rseTextKey(53,0,NO) != RSETextCancel ||
        ![rseTextLines(@"一\r\n二\r三\u2028四\u2029五") isEqual:@"一\n二\n三\n四\n五"]) return 170;
    RSETextProbe *v = [[RSETextProbe alloc] initWithFrame:NSMakeRect(0,0,840,620)];
    v.source = source;
    [v configure];
    RSEMark *seed = [RSEMark new];
    seed.tool = RSEText;
    seed.colour = NSColor.blackColor;
    seed.weight = 4;
    seed.start = seed.end = NSMakePoint(58,38);
    RSETextForm *form = [[RSETextForm alloc] initWithMark:seed];
    if (form.applyButton.enabled || form.draft.fontSize != 20 || form.draft.regular ||
        form.draft.italic || form.draft.alignment != NSTextAlignmentLeft) return 171;
    form.input.string = [@"A" stringByPaddingToLength:RSETextLimit+1 withString:@"B" startingAtIndex:0];
    [form refreshDraft:nil];
    if ([form result:NSModalResponseOK]) return 172;

    form.input.string = @"WWWWWWWW";
    form.input.selectedRange = NSMakeRange(form.input.string.length,0);
    NSEvent *shiftReturn = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:NSEventModifierFlagShift timestamp:0 windowNumber:0 context:nil
        characters:@"\r" charactersIgnoringModifiers:@"\r" isARepeat:NO keyCode:36];
    [form.input keyDown:shiftReturn];
    [form.input insertText:@"\nXX" replacementRange:form.input.selectedRange];
    [form refreshDraft:nil];
    if (![form.draft.label isEqual:@"WWWWWWWW\n\nXX"] || [form result:NSModalResponseCancel] ||
        seed.label || v.history.count) return 173;
    [v applyText:[form result:NSModalResponseOK] replacing:nil];
    RSEMark *original = v.marks.firstObject;
    if (!original || original == form.draft || v.history.count != 1) return 174;
    [v invoke:RSEEdit];
    [v pickAt:NSMakePoint(63,44) doubleClick:YES];
    if (v.requested != original || v.picked != original || v.editingDrag) return 175;
    form = [[RSETextForm alloc] initWithMark:original];
    [v applyText:[form result:NSModalResponseOK] replacing:original];
    if (v.history.count != 1) return 176;
    form.sizeSlider.doubleValue = 32;
    form.italic.state = NSControlStateValueOn;
    form.bold.state = NSControlStateValueOff;
    form.alignment.selectedSegment = 2;
    [form refreshDraft:nil];
    [v applyText:[form result:NSModalResponseOK] replacing:original];
    RSEMark *styled = v.picked;
    if (v.history.count != 2 || !styled.regular || !styled.italic || styled.fontSize != 32 ||
        styled.alignment != NSTextAlignmentRight || ![styled.label isEqual:original.label]) return 177;
    [v invoke:RSEUndo];
    if (v.picked != original || original.italic || original.regular || rseFontSize(original) != 20) return 178;
    [v invoke:RSERedo];
    if (v.picked != styled) return 179;
    [v invoke:RSEWeight];
    if (rseFontSize(v.picked) != 40 || !v.picked.italic || !v.picked.regular) return 180;
    [v invoke:RSEUndo];

    // A long first line, a blank line, then two letters. Check actual source
    // pixels, including nonzero crop origin and a moved mark, at all alignments.
    CGRect crop = CGRectMake(32,18,432,202);
    RSEMark *moved = rseMoved(@[v.picked],crop,14,5).firstObject;
    if (!moved || moved.alignment != NSTextAlignmentRight || moved.fontSize != 32) return 181;
    NSTextAlignment alignments[] = {NSTextAlignmentLeft,NSTextAlignmentCenter,NSTextAlignmentRight};
    for (int i=0; i<3; ++i) {
        RSEMark *m = [moved copy];
        m.alignment = alignments[i];
        CGRect box = rseInkBounds(m);
        if (box.origin.x != 72 || box.origin.y != 43 || box.size.width < 160 ||
            !CGRectContainsRect(crop,box)) return 182;
        CGFloat h = box.size.height/3;
        CGPoint blank = CGPointMake(CGRectGetMidX(box),CGRectGetMidY(box));
        CGPoint last = CGPointMake(box.origin.x+box.size.width*(.09+.41*i),box.origin.y+2.5*h);
        CGPoint miss = CGPointMake(i ? box.origin.x+3 : CGRectGetMaxX(box)-3,last.y);
        if (rseHit(m,blank,0) || !rseHit(m,last,0) || rseHit(m,miss,0)) return 183;
        NSData *data = rseWatermarkPixels(source,crop,@[m],nil);
        if (!data) return 184;
        NSUInteger first = 0, bottom = 0;
        CGFloat xSum = 0;
        for (NSUInteger y=0; y<202; ++y) for (NSUInteger x=0; x<432; ++x) {
            const uint8_t *p = (const uint8_t *)data.bytes+4*(y*432+x);
            if (p[0] > 100) continue;
            CGFloat row = (y+crop.origin.y-box.origin.y)/h;
            if (row >= 0 && row < 1) first++;
            else if (row >= 2 && row < 3) { bottom++; xSum += x+crop.origin.x; }
            else return 185;
        }
        if (!bottom || first < 2*bottom || fabs(xSum/bottom-last.x) > box.size.width*.08) return 186;
        RSEMark *mask = [RSEMark new];
        mask.tool = RSECover;
        mask.weight = 4;
        mask.colour = NSColor.whiteColor;
        mask.start = crop.origin;
        mask.end = CGPointMake(CGRectGetMaxX(crop),CGRectGetMaxY(crop));
        if (rsePick(@[mask,m],last,0) ||
            ![rseWatermarkPixels(source,crop,@[mask,m],nil) isEqual:rseWatermarkPixels(source,crop,@[mask],nil)])
            return 187;
    }
    return 0;
}

#import "macos_editor_watermark_smoke.h"
#import "macos_editor_dash_smoke.h"

static int rseSmokeWatermark(id source) {
    if (rswMake(@"  \n",nil,0,32,30,0,0,RSWTile) || rswMake(@"A",nil,0,257,30,0,0,RSWTile) ||
        rswMake(@"A",nil,0,32,0,0,0,RSWCenter) || rswMake(@"A",nil,0,32,30,181,0,RSWTile) ||
        rswMake(@"A",nil,0,32,30,0,513,RSWTile)) return 101;
    RSWatermark *text = rswMake(@"EaClip 测试",nil,0x1122cc,28,65,-30,36,RSWTile);
    if (!text || !text.bytes || text.bytes > rseLimit) return 102;
    NSData *letters = rseWatermarkPixels(source,CGRectMake(31,27,400,300),@[],text);
    NSUInteger ink = 0;
    for (NSUInteger i=0; i<letters.length; i+=4) {
        const uint8_t *p = (const uint8_t *)letters.bytes+i;
        if (p[3] != 255) return 103;
        if (p[0] < 200 && p[2] > p[0]+30) ++ink;
    }
    if (ink < 200) return 104;
    CGContextRef ctx = rseBitmap(8,4);
    if (!ctx) return 105;
    CGContextSetRGBFillColor(ctx,1,0,0,1);
    CGContextFillRect(ctx,CGRectMake(0,2,8,2));
    CGContextSetRGBFillColor(ctx,0,0,1,1);
    CGContextFillRect(ctx,CGRectMake(0,0,8,2));
    id logo = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    CGContextRelease(ctx);
    RSWatermark *corner = rswMake(nil,logo,0,16,50,0,4,RSWTopLeft);
    RSWatermark *rotated = rswMake(nil,logo,0,16,100,90,0,RSWCenter);
    if (!corner || !rotated) return 106;
    CGRect crop = CGRectMake(60,35,96,80);
    NSData *data = rseWatermarkPixels(source,crop,@[],corner);
    if (!data) return 107;
    const uint8_t *p = (const uint8_t *)data.bytes+4*(96*5+10);
    if (p[0]<235 || p[1]<115 || p[1]>140 || p[2]>150) return 107;
    p = (const uint8_t *)data.bytes+4*(96*10+10);
    if (p[2]<235 || p[0]>150 || p[1]<115 || p[1]>140) return 108;
    data = rseWatermarkPixels(source,crop,@[],rotated);
    if (!data) return 109;
    p = (const uint8_t *)data.bytes+4*(96*46+48);
    if (p[1] > 10 || ((const uint8_t *)data.bytes)[4*(96*40+54)+1] < 245) return 109;
    RSEMark *cover = [RSEMark new];
    cover.tool = RSECover;
    cover.start = NSMakePoint(63,38);
    cover.end = NSMakePoint(82,49);
    cover.colour = NSColor.blackColor;
    data = rseWatermarkPixels(source,crop,@[cover],corner);
    if (!data) return 110;
    p = (const uint8_t *)data.bytes+4*(96*5+10);
    if (p[0] || p[1] || p[2] || p[3] != 255) return 110;

    RSESaveProbe *view = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    view.source = source;
    view.applyToPin = ^NSString *(CGImageRef image, NSData *png, RSEPinDocument *doc, BOOL sensitive) { return nil; };
    [view configure];
    [view commitWatermark:text];
    [view invoke:RSEApplyPin];
    if (view.command != RSEApplyPin || view.marks.count || view.history.count != 1) return 111;
    [view commitWatermark:corner];
    [view commitWatermark:nil];
    [view invoke:RSEUndo];
    if (view.watermark != corner) return 112;
    [view invoke:RSEUndo];
    if (view.watermark != text) return 112;
    [view invoke:RSERedo];
    if (view.watermark != corner || view.history.count != 2) return 112;
    [view commitWatermark:rotated];
    return view.undone.count || view.watermark != rotated ? 112 : 0;
}

// Capture only the shortcut dispatch. In particular, this cannot enter the
// system OCR, recording or scrolling paths on a headless smoke host.
@interface RSEShortcutProbe : RSESaveProbe
@end
@implementation RSEShortcutProbe
- (void)invoke:(RSETool)tool { self.command = tool; }
- (void)editColour { self.command = RSEColour; }
@end

static BOOL rseSmokeToolbarFit(RSECanvas *view) {
    [view refresh];
    [view layoutSubtreeIfNeeded];
    if (!NSContainsRect(view.bounds,view.bar.frame) || NSIsEmptyRect(view.frameForImage)) return NO;
    NSMutableArray<NSButton *> *visible = [NSMutableArray array];
    for (NSButton *button in view.bar.subviews) {
        if (button.hidden) continue;
        if (NSIsEmptyRect(button.frame) || !NSContainsRect(view.bar.bounds,button.frame)) return NO;
        for (NSButton *other in visible) if (NSIntersectsRect(button.frame,other.frame)) return NO;
        [visible addObject:button];
    }
    for (NSNumber *tag in @[@(RSECopy),@(RSEPin),@(RSESave),@(RSEQuickSave),@(RSECopyAndSave),@(RSERecognize),
        @(RSETable),@(RSEFinish),@(RSECancel),@(RSEToolbarMore)]) {
        NSButton *button = (NSButton *)[view.bar viewWithTag:tag.integerValue];
        if (!button.enabled) return NO;
        if (button.hidden && ![view visibleCommand:button.tag]) {
            if (!view.captureBar || ![[view captureMoreMenu] itemWithTag:button.tag].enabled)
                return NO;
        }
    }
    NSButton *done = (NSButton *)[view.bar viewWithTag:RSEComplete];
    if (view.captureDocument ? (!done.enabled || ![view visibleCommand:RSEComplete]) : done != nil) return NO;
    return YES;
}

static NSEvent *rseSmokeDigit(NSString *key, NSEventModifierFlags flags, BOOL repeat) {
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags
        timestamp:0 windowNumber:0 context:nil characters:key charactersIgnoringModifiers:key isARepeat:repeat keyCode:18];
}

// No cursor warp, foreground window, screen access or system pasteboard.
@interface RSELoupeFixture : RSECanvas
@property(strong) NSPasteboard *board;
@property NSPoint pointer;
@property BOOL racing, stale, unfocused;
@end
@implementation RSELoupeFixture
- (NSPoint)loupePoint { return self.pointer; }
- (BOOL)loupeHasFocus { return !self.unfocused; }
- (uint64_t)currentScreenGeneration { return self.stale ? 2 : 1; }
- (NSPasteboard *)pairedPasteboard { return self.board; }
- (NSInteger)expectedChangeCount:(NSPasteboard *)board {
    NSInteger version = [super expectedChangeCount:board];
    if (self.racing) {
        [board clearContents];
        [board setString:@"newer" forType:NSPasteboardTypeString];
    }
    return version;
}
@end

static int rseSmokeLoupe(void) {
    RSELoupeFixture *v = [[RSELoupeFixture alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    CGContextRef ctx = rseBitmap(1280,960);
    if (!ctx) return 1800;
    CGContextSetRGBFillColor(ctx,0,1,0,1);
    CGContextFillRect(ctx,CGRectMake(0,0,1280,960));
    CGContextSetRGBFillColor(ctx,1,0,0,1);
    CGContextFillRect(ctx,CGRectMake(0,959,1,1));
    CGContextSetRGBFillColor(ctx,0,0,1,1);
    CGContextFillRect(ctx,CGRectMake(1279,0,1,1));
    v.source = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    CGContextRelease(ctx);
    if (!v.source) return 1801;
    v.overlay = YES;
    v.loupeScreen = NSMakeRect(-640,-20,640,480);
    v.screenGeneration = 1;
    [v configure];
    [v layoutSubtreeIfNeeded];
    v.board = [NSPasteboard pasteboardWithUniqueName];
    if (!v.board || !v.loupeTracking || v.scale != .5) return 1802;
    @try {
        [v.board clearContents];
        if (![v.board setString:@"before" forType:NSPasteboardTypeString]) return 1803;
        NSInteger untouched = v.board.changeCount;
        v.pointer = NSMakePoint(.25,.25);
        [v mouseMoved:rseLassoEvent(v,NSEventTypeMouseMoved,.5,.5)];
        if (!v.loupe || ![v.loupe.color isEqual:@"rgb(255, 0, 0)"] ||
            ![v.loupe.coordinates isEqual:@"( 0 , 0 )"] || !NSEqualPoints(v.loupe.center,NSZeroPoint) ||
            !NSContainsRect(v.bounds,v.loupe.frame) || [v.loupe hitTest:NSMakePoint(10,10)]) return 1804;
        // Render the production grid, with black padding outside the image,
        // the red center and the green source cell immediately to its right.
        for (NSString *theme in @[NSAppearanceNameAqua,NSAppearanceNameDarkAqua]) {
            v.loupe.appearance = [NSAppearance appearanceNamed:theme];
            CGContextRef card = rseBitmap(204,238);
            if (!card) return 1805;
            [NSGraphicsContext saveGraphicsState];
            @try {
                CGContextTranslateCTM(card,0,238);
                CGContextScaleCTM(card,1,-1);
                NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:card flipped:YES];
                [v.loupe drawRect:v.loupe.bounds];
                CGContextFlush(card);
                const uint8_t *row = (const uint8_t *)CGBitmapContextGetData(card) + 76*204*4;
                if (row[102*4] < 240 || row[102*4+1] > 8 || row[114*4+1] < 185 || row[90*4+1] > 90)
                    return 1806;
            } @finally {
                [NSGraphicsContext restoreGraphicsState];
                CGContextRelease(card);
            }
        }
        [v flagsChanged:rseSmokeDigit(@"",NSEventModifierFlagShift,NO)];
        [v keyDown:rseSmokeDigit(@"p",0,NO)];
        if (![v.loupe.color isEqual:@"#FF0000"] || ![v.loupe.coordinates isEqual:@"( -640 , -20 )"]) return 1807;
        [v keyDown:rseSmokeDigit(@"c",0,YES)];
        if (v.board.changeCount != untouched) return 1808;
        // No delivered motion for this pointer change. C must still resample.
        v.pointer = NSMakePoint(639.75,479.75);
        [v keyDown:rseSmokeDigit(@"c",0,NO)];
        if (![[v.board stringForType:NSPasteboardTypeString] isEqual:@"#0000FF"] ||
            !NSEqualPoints(v.loupe.center,NSMakePoint(23,23)) ||
            ![v.loupe.coordinates isEqual:@"( -1 , 459 )"] || !NSContainsRect(v.bounds,v.loupe.frame) ||
            v.history.count || v.marks.count || !NSIsEmptyRect(v.selection)) return 1809;
        v.racing = YES;
        [v keyDown:rseSmokeDigit(@"c",0,NO)];
        if (![[v.board stringForType:NSPasteboardTypeString] isEqual:@"newer"]) return 1810;
        v.racing = NO;
        NSInteger newer = v.board.changeCount;
        [v keyDown:rseSmokeDigit(@"i",0,NO)];
        if (v.loupe || !v.loupeDisabled) return 1811;
        [v keyDown:rseSmokeDigit(@"i",0,NO)];
        if (!v.loupe) return 1812;
        v.stale = YES;
        [v keyDown:rseSmokeDigit(@"c",0,NO)];
        if (v.loupe || v.board.changeCount != newer) return 1813;
        v.stale = NO;
        [v updateLoupe];
        [v windowDidResignKey:nil];
        if (v.loupe) return 1814;
        v.unfocused = YES;
        [v updateLoupe];
        if (v.loupe) return 1815;
        v.unfocused = NO;
        [v updateLoupe];
        [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,40,64)];
        if (v.loupe || !v.selecting) return 1816;
        [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,640,420)];
        [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,640,420)];
        if (v.loupeTracking || v.canTrackLoupe || NSIsEmptyRect(v.selection)) return 1817;
        v.selection = NSZeroRect;
        RSEMark *mask = [RSEMark new];
        mask.tool = RSECover;
        v.marks = @[mask];
        if ([v showLoupeAt:v.pointer] || v.loupe) return 1818;
        v.marks = @[];
        v.flowOutput = RSECopy;
        if (v.canTrackLoupe || v.board.changeCount != newer) return 1819;
        puts("Capture loupe checked Retina sampling, color formats, guarded copying and dismissal.");
        return 0;
    } @finally { [v.board releaseGlobally]; }
}

static int rseSmokeEditorLanguage(id source) {
    rseTestToolbarChinese = @NO;
    RSECanvas *view = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,480,360)];
    view.source = source;
    view.overlay = YES;
    [view configure];
    view.onFinish = RSQFinishCopyPin;
    [view refresh];
    NSButton *copy = (NSButton *)[view.bar viewWithTag:RSECopy];
    if (![view.hint.stringValue containsString:@"Drag to capture"] ||
        ![copy.toolTip isEqual:@"Copy image ⌘C"] ||
        ![[view.bar viewWithTag:RSEComplete].toolTip containsString:@"Copy and Pin"] ||
        ![[view.bar viewWithTag:RSERecognize].toolTip containsString:@"Chinese and English"]) return 482;
    view.selection = NSMakeRect(20,20,360,240);
    RSEMark *text = [RSEMark new];
    text.tool = RSEText;
    text.start = text.end = NSMakePoint(40,40);
    text.label = @"用户文字 · A & B";
    text.weight = 4;
    text.colour = NSColor.blackColor;
    [view commit:text];
    [view invoke:RSEText];
    RSETextForm *form = [[RSETextForm alloc] initWithMark:text];
    if (![form.applyButton.title isEqual:@"Apply"] || ![form.bold.title isEqual:@"Bold"] ||
        ![form.input.string isEqual:text.label] ||
        ![view.hint.stringValue containsString:@"Click to add text"] ||
        ![view.hint.stringValue containsString:@"Click or drag on text to edit"]) return 483;
    if (![[view.figureMenu itemWithTag:RSEStar].title isEqual:@"Star"] ||
        ![[view.bar viewWithTag:RSESmart].toolTip containsString:@"Review before covering"] ||
        ![rseFillMessage(RSEFillShape) containsString:@"rectangular"]) return 484;
    NSArray *marks = view.marks;
    NSUInteger count = view.history.count;
    NSRect selection = view.selection;
    rseTestToolbarChinese = @YES;
    [view editorLanguageChanged:nil];
    if (![copy.toolTip isEqual:@"复制图片 ⌘C"] || ![view.hint.stringValue containsString:@"点击空白添加文字"] ||
        ![view.hint.stringValue containsString:@"点击原文定位或拖选修改"] ||
        ![[view.bar viewWithTag:RSEComplete].toolTip containsString:@"复制并贴图"] ||
        ![[view.figureMenu itemWithTag:RSEStar].title isEqual:@"五角星"]) return 485;
    rseTestToolbarChinese = @NO;
    [view editorLanguageChanged:nil];
    if (![copy.toolTip isEqual:@"Copy image ⌘C"] || copy != [view.bar viewWithTag:RSECopy] ||
        view.tool != RSEText || !NSEqualRects(selection,view.selection) ||
        view.marks != marks || view.history.count != count ||
        ![view.marks.firstObject.label isEqual:@"用户文字 · A & B"] || !rseSmokeToolbarFit(view)) return 486;
    return 0;
}

static RSEMark *rseEffectFixture(RSETool, NSPoint, NSPoint);

// Drive the actual window controls on the main AppKit thread without
// opening a file sheet, displaying a window or changing a real pin.
static int rseSmokeImageStrips(id source, BOOL chinese) {
    if (rseWindow) return 1679;
    RSEWindow *window = [[RSEWindow alloc] initWithContentRect:NSMakeRect(0,0,860,600)
        styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    window.restorable = NO;
    @try {
        RSECanvas *v = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
        window.contentView = v;
        window.delegate = v;
        v.source = source;
        [v configure];
        [v layoutSubtreeIfNeeded];
        RSEStrip *bar = v.captureBar;
        if (!v.imageControls || !rseSmokeToolbarFit(v) || window.visible || !v.canOpenEditorImage ||
            !NSEqualRects(v.viewport,NSMakeRect(18,68,824,360))) return 1680;
        if (!NSEqualRects(bar.frame,NSMakeRect(chinese ? 113 : 53,492,chinese ? 634 : 754,64)) ||
            bar.lines.count != 2 || bar.footer.hidden || bar.selectionStrip.hidden ||
            NSIntersectsRect(bar.frame,bar.properties.frame)) return 1681;
        CGFloat edge = 0;
        for (NSNumber *tag in @[@(RSEBarOpen),@(RSEUndo),@(RSERedo),@(RSEBarZoomOut),@(RSEBarScale),
                                @(RSEBarZoomIn),@(RSEBarFit),@(RSEBarActual),@(RSEPin),@(RSESave),@(RSECopy)]) {
            NSButton *item = [v visibleCommand:tag.integerValue];
            if (!item || item.hidden || item.superview != bar.selectionStrip ||
                !NSContainsRect(bar.selectionStrip.bounds,item.frame) || NSMinX(item.frame)<edge) return 1682;
            edge = NSMaxX(item.frame);
        }
        RSEBarButton *pen = (RSEBarButton *)[v visibleCommand:RSEPen];
        if (!pen.expand || !pen.caption.length || pen.frame.size.height != 50) return 1683;
        pen.expand(pen);
        RSEBarButton *choice = (RSEBarButton *)[bar.flyout viewWithTag:RSEHighlight];
        if (!choice || !NSContainsRect(v.bounds,bar.flyout.frame) ||
        (NSIntersectsRect(bar.flyout.frame,bar.properties.frame) && !bar.properties.hidden)) return 1684;
        NSRect fit = v.frameForImage;
        [v pressStripButton:choice];
        [v layoutSubtreeIfNeeded];
        if (v.tool != RSEHighlight || !NSEqualRects(fit,v.frameForImage) || bar.flyout || bar.properties.hidden) return 1685;
        [v pressImageCommand:(RSEBarButton *)[v visibleCommand:RSEBarZoomIn]];
        if (v.zoom <= 1) return 1686;
        [v pressImageCommand:(RSEBarButton *)[v visibleCommand:RSEBarActual]];
        if (fabs(v.zoom-v.pixelZoom)>.0001) return 1687;
        [v pressImageCommand:(RSEBarButton *)[v visibleCommand:RSEBarFit]];
        if (!NSEqualRects(fit,v.frameForImage)) return 1688;
        [v commitRectangle:NSMakeRect(24,32,160,88)];
        [v refresh];
        [v layoutSubtreeIfNeeded];
        RSEBarButton *reset = (RSEBarButton *)[v visibleCommand:RSEBarReset];
        if (!reset.enabled || reset.hidden || !v.imageHasEdits) return 1689;
        [v pressImageCommand:reset];
        if (!NSEqualRects(v.selection,v.full) || v.imageHasEdits) return 1690;
        [window setContentSize:NSMakeSize(480,360)];
        [v setFrameSize:NSMakeSize(480,360)];
        [v layoutSubtreeIfNeeded];
        RSEBarButton *active = (RSEBarButton *)[v visibleCommand:RSEHighlight];
        if (!rseSmokeToolbarFit(v) || !v.imageControls || !active || active.caption.length ||
            !NSEqualSizes(bar.frame.size,NSMakeSize(434,50))) return 1691;
        bar.moveBar(NSMakePoint(-90,-200));
        if (NSMinX(bar.frame)<12 || NSMinY(bar.frame)<52 ||
            !NSContainsRect(v.bounds,bar.properties.frame) || NSIntersectsRect(bar.properties.frame,bar.frame)) return 1692;
        bar.hidden = YES;
        if (!bar.selectionStrip.hidden || !bar.properties.hidden || !bar.footer.hidden) return 1693;
        bar.hidden = NO;
        if ([v installEditorImage:nil inWindow:window] || window.contentView != v) return 1694;
        v.working = YES;
        rseWindow = window;
        if ([v installEditorImage:source inWindow:window] || window.contentView != v) return 1695;
        rseWindow = nil;
        v.working = NO;
        if ([v installEditorImage:source inWindow:window] || window.contentView != v) return 1697;
        rseWindow = window;
        if (![v installEditorImage:source inWindow:window] || window.contentView == v ||
            [v installEditorImage:source inWindow:window] || window.visible) return 1696;
        if (chinese) puts("Image editor shared header, zoom, crop reset, popup, drag and document replacement passed.");
        return 0;
    } @finally {
        [window close];
        if (rseWindow == window) rseWindow = nil;
    }
}

static int rseSmokeToolbar(id source) {
    @try {
        RSEToolLayout *defaults = [RSEToolLayout fromProfile:nil];
        int language = rseSmokeEditorLanguage(source);
        if (language) return language;
        NSArray *standard = @[@(RSEBox),@(RSEArrow),@(RSEPen),@(RSEText),@(RSEMosaic),@(RSEPixelEraser)];
        RSEToolLayout *legacy = [RSEToolLayout fromProfile:nil];
        legacy.grouped = NO;
        legacy.order = rseLegacyTools();
        if (!defaults.grouped || ![defaults.slots isEqual:standard] ||
            defaults.order.count != 7 || defaults.available.count != rseDrawingGroups().count ||
            legacy.available.count != rseDrawingTools().count ||
            ![[RSEToolLayout fromProfile:@{@"tools":@[@"future"],@"grouped":@YES}].profile
                isEqual:defaults.profile]) return 440;
        NSDictionary *profile = @{@"tools":@[@"pen",@"line",@"text"],@"grouped":@YES};
        RSEToolLayout *grouped = [RSEToolLayout fromProfile:@{
            @"tools":@[@"pen",@"line",@"unknown",@"pen",@"text"],@"grouped":@YES}];
        if (![grouped.profile isEqual:profile] ||
            ![grouped.slots isEqual:@[@(RSEPen),@(RSEArrow),@(RSEText)]]) return 441;
        for (int lang=0; lang<2; ++lang) {
            rseTestToolbarChinese = @(lang != 0);
            rseTestToolbarSettings = nil;
            int image = rseSmokeImageStrips(source,lang != 0);
            if (image) return image;
            RSECanvas *fresh = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,480,360)];
            fresh.source = source;
            fresh.captureDocument = YES;
            [fresh configure];
            if (!rseSmokeToolbarFit(fresh) || ![fresh.toolLayout.slots isEqual:standard]) return 1640;
            NSArray<NSButton *> *controls = fresh.orderedButtons;
            if (controls.lastObject.tag != RSEComplete || controls[controls.count-2].tag != RSECancel ||
                ![[fresh drawingMenuForSlot:nil] itemWithTag:RSEPicker] ||
                ![[fresh drawingMenuForSlot:@(RSEBox)] itemWithTag:RSEStar]) return 1641;
            for (NSUInteger i=0; i<standard.count; i++) {
                RSEToolButton *tool = (RSEToolButton *)[fresh.bar viewWithTag:[standard[i] integerValue]];
                NSBitmapImageRep *rendered = (NSBitmapImageRep *)tool.image.representations.firstObject;
                NSBitmapImageRep *original = (NSBitmapImageRep *)rseSharedIcon(standard[i]).representations.firstObject;
                if (!tool || tool.hidden || tool.digit != i+1 || !tool.choices ||
                    !tool.image.isTemplate || !NSEqualSizes(tool.image.size,NSMakeSize(20,20)) ||
                    ![rendered isKindOfClass:NSBitmapImageRep.class] ||
                    rendered.pixelsWide != 40 || rendered.pixelsHigh != 40 ||
                    rendered.bytesPerPlane != 6400 || original.bytesPerPlane != rendered.bytesPerPlane ||
                    !rendered.bitmapData || !original.bitmapData ||
                    memcmp(rendered.bitmapData,original.bitmapData,6400) != 0) return 1642;
            }
            [fresh keyDown:rseSmokeDigit(@"1",0,NO)];
            if (fresh.tool != RSEBox) return 1643;
            [fresh keyDown:rseSmokeDigit(@"1",0,NO)];
            if (fresh.tool != RSEOval || !rseSmokeToolbarFit(fresh)) return 1644;

            RSECanvas *screen = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
            screen.source = source;
            screen.overlay = YES;
            [screen configure];
            screen.selection = screen.full;
            if (!rseSmokeToolbarFit(screen)) return 1660;
            RSEStrip *bar = screen.captureBar;
            NSButton *end = [screen commandForTag:RSEComplete];
            if (!NSEqualSizes(bar.frame.size,NSMakeSize(620,48)) || bar.lines.count != 4 ||
                !NSEqualRects(bar.grip,NSMakeRect(9,8,14,32)) ||
                !NSEqualRects(end.frame,NSMakeRect(579,8,32,32))) return 1661;
            NSArray *expected = @[@(RSEEdit),@(RSEBox),@(RSEArrow),@(RSEPen),@(RSEText),@(RSEMosaic),
                @(RSEPixelEraser),@(RSEUndo),@(RSERedo),@(RSEScroll),@(RSEMovie),@(RSERecognize),
                @(RSEPin),@(RSESave),@(RSECancel),@(RSEComplete)];
            CGFloat last = 0;
            for (NSNumber *tag in expected) {
                NSButton *item = [screen commandForTag:tag.integerValue];
                if (!item.image || item.hidden || NSMinX(item.frame) < last) return 1662;
                last = NSMaxX(item.frame);
            }
            if (bar.selectionStrip.hidden || ![screen visibleCommand:RSEToolbarMore] ||
                ![screen visibleCommand:RSEPolygon] || ![screen visibleCommand:RSERegions] ||
                !bar.properties.hidden) return 1663;
            {
                // No window or wall clock: deliver the real tracking callbacks and
                // the timers' generation tickets, including out-of-order delivery.
                RSEBarButton *draw = (RSEBarButton *)[screen commandForTag:RSEPen];
                RSEBarButton *scan = (RSEBarButton *)[screen commandForTag:RSERecognize];
                if (!draw.over || !scan.over) return 3200;
                draw.over(draw,YES);
                uint64_t skim = bar.hover.generation;
                if (bar.flyout || bar.hover.pending != rseHoverKey(draw)) return 3201;
                draw.over(draw,NO);
                [screen stripHover:RSEHoverTimer key:0 timer:skim];
                if (bar.flyout || bar.hover.pending) return 3202;
                draw.over(draw,YES);
                [screen stripHover:RSEHoverTimer key:0 timer:bar.hover.generation];
                RSEStrip *panel = bar.flyout;
                void (^track)(BOOL) = panel.overPanel;
                if (!track || bar.flyoutOwner != draw || ![panel viewWithTag:RSEHighlight]) return 3203;
                draw.over(draw,NO);
                uint64_t gap = bar.hover.generation;
                track(YES);
                [screen stripHover:RSEHoverTimer key:0 timer:gap];
                if (!bar.hover.overPanel || bar.flyout != panel) return 3204;
                track(NO);
                uint64_t leave = bar.hover.generation;
                scan.over(scan,YES);
                uint64_t dwell = bar.hover.generation;
                [screen stripHover:RSEHoverTimer key:0 timer:leave];
                if (bar.flyout != panel || dwell == leave) return 3205;
                [screen stripHover:RSEHoverTimer key:0 timer:dwell];
                if (bar.flyoutOwner != scan || ![bar.flyout viewWithTag:RSETable]) return 3206;
                track(YES); // queued event from the detached drawing panel
                scan.over(scan,NO);
                [screen stripHover:RSEHoverTimer key:0 timer:bar.hover.generation];
                if (bar.flyout || bar.hover.open) return 3207;
                draw.over(draw,YES);
                uint64_t hidden = bar.hover.generation;
                bar.hidden = YES;
                bar.hidden = NO;
                draw.over(draw,YES);
                uint64_t moved = bar.hover.generation;
                [screen stripHover:RSEHoverTimer key:0 timer:hidden];
                if (bar.flyout || bar.hover.pending != rseHoverKey(draw)) return 3208;
                NSRect original = draw.frame;
                draw.frame = NSOffsetRect(original,1,0);
                [screen layoutCaptureStrips:screen.orderedButtons];
                [screen stripHover:RSEHoverTimer key:0 timer:moved];
                if (bar.flyout || bar.hover.pending || !NSEqualRects(draw.frame,original)) return 3209;
                if (lang) puts("Shared toolbar hover passed dwell, gap crossing, group switch and stale timer checks.");
            }
            [screen showStripOptions:[screen commandForTag:RSEPen]];
            RSEBarButton *choice = (RSEBarButton *)[bar.flyout viewWithTag:RSEHighlight];
            if (!choice.enabled || !NSContainsRect(screen.bounds,bar.flyout.frame)) return 1664;
            [screen pressStripButton:choice];
            [screen layoutSubtreeIfNeeded];
            if (screen.tool != RSEHighlight || bar.flyout || ![screen visibleCommand:RSEColour] ||
                ![screen visibleCommand:RSEWeight] || NSIntersectsRect(bar.frame,bar.properties.frame)) return 1665;
            [screen showStripOptions:[screen commandForTag:RSERecognize]];
            if (![bar.flyout viewWithTag:RSETable] || ![bar.flyout viewWithTag:RSECode] ||
                NSIntersectsRect(bar.flyout.frame,bar.properties.frame)) return 1666;
            bar.hidden = YES;
            if (bar.flyout || !bar.properties.hidden || !bar.selectionStrip.hidden) return 1667;
            bar.hidden = NO;
            bar.moveBar(NSMakePoint(2000,2000));
            if (!NSContainsRect(screen.bounds,bar.frame) || !NSContainsRect(screen.bounds,bar.properties.frame))
                return 1668;
            [screen setFrameSize:NSMakeSize(480,360)];
            if (!rseSmokeToolbarFit(screen) || NSHeight(bar.frame) != 82) return 1669;
            screen.tool = RSEEdit;
            screen.marks = @[rseEffectFixture(RSEArrow,NSMakePoint(30,40),NSMakePoint(140,90)),
                             rseEffectFixture(RSEBox,NSMakePoint(45,65),NSMakePoint(135,120))];
            screen.picks = screen.marks;
            [screen refresh];
            [screen layoutSubtreeIfNeeded];
            if (![screen visibleCommand:RSEObjects] || !NSContainsRect(screen.bounds,bar.properties.frame))
                return 1670;
            [screen showStripOptions:[screen commandForTag:RSEBox]];
            if (![bar.flyout viewWithTag:RSEOval] || !NSContainsRect(screen.bounds,bar.flyout.frame)) return 1671;
            if (lang) puts("The shared 620 x 48 capture bar, grouped flyouts, drag and wrapped layout passed.");

            RSELayoutForm *form = [[RSELayoutForm alloc] initWithProfile:legacy.profile height:lang ? 244 : 494];
            for (NSView *part in form.subviews) {
                if (!NSContainsRect(form.bounds,part.frame)) return 468;
                for (NSView *other in form.subviews)
                    if (other != part && NSIntersectsRect(other.frame,part.frame)) return 469;
            }
            if (form.shown != legacy.slots.count || form.rows.count != legacy.available.count ||
                ![form.toggle.title isEqual:lang ? @"移到更多" : @"Move to More"]) return 442;
            [form moveRow:form.later];
            if (![form.rows[1] isEqual:@(RSEPen)]) return 443;
            [form toggleSlot:form.toggle];
            if ([form.draft.slots containsObject:@(RSEPen)] ||
                ![form.toggle.title isEqual:lang ? @"添加到工具栏" : @"Add to toolbar"]) return 444;
            [form toggleSlot:form.toggle];
            if (![form.draft.slots.lastObject isEqual:@(RSEPen)]) return 445;
            form.groupSwitch.state = NSControlStateValueOn;
            [form changeGroups:nil];
            if (!form.draft.grouped || form.shown != rseDrawingGroups().count ||
                ![form.draft move:@(RSEBox) to:0] || ![form.draft.order.firstObject isEqual:@(RSEBox)]) return 446;
            form.groupSwitch.state = NSControlStateValueOff;
            [form changeGroups:nil];
            if (form.shown != legacy.slots.count || ![form.rows[1] isEqual:@(RSEOval)] ||
                ![form.draft move:@(RSEStar) to:0] || ![form.draft.order.firstObject isEqual:@(RSEStar)]) return 447;
            [form reset:nil];
            if (![form.draft.profile isEqual:defaults.profile] || rseTestToolbarSettings) return 448;
            rseTestToolbarSettings = legacy.profile;

            RSECanvas *view = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,480,360)];
            view.source = source;
            [view configure];
            if (!rseSmokeToolbarFit(view)) return 449;
            if (![[view.bar viewWithTag:RSELocalFill].toolTip containsString:lang ? @"实心遮盖" : @"Solid cover"])
                return 467;
            if (![[view.bar viewWithTag:RSEFillBrush].toolTip containsString:lang ? @"填充笔 F" : @"Fill brush F"])
                return 606;
            NSMenu *more = [view drawingMenuForSlot:nil];
            NSMenuItem *star = [more itemWithTag:RSEStar];
            if (!star.enabled || ![star.title isEqual:lang ? @"五角星" : @"Star"] ||
                ![[more itemAtIndex:0].title isEqual:lang ? @"自定义工具栏…" : @"Customize Toolbar…"]) return 450;
            [view chooseDrawingTool:star];
            if (view.tool != RSEStar) return 451;
            NSEvent *nine = rseSmokeDigit(@"9",0,NO);
            [view keyDown:nine];
            if (view.tool != RSESpotlight) return 452;
            [view keyDown:nine];
            if (view.tool != RSEEdit) return 453;
            [view keyDown:rseSmokeDigit(@"0",0,NO)];
            if (view.tool != RSESelect) return 454;
            [grouped save];
            view.toolLayout = [RSEToolLayout loadLayout];
            if (![view.toolLayout.profile isEqual:profile] || !rseSmokeToolbarFit(view)) return 455;
            [view chooseDrawingTool:star]; // An item from the old layout cannot change the active mode.
            if (view.tool != RSESelect) return 456;
            NSEvent *one = rseSmokeDigit(@"1",0,NO);
            for (NSNumber *tool in @[@(RSEPen),@(RSEHighlight),@(RSEHighlightBox),@(RSESpotlight),@(RSEEdit),@(RSEPen)]) {
                [view keyDown:one];
                if (view.tool != tool.integerValue || !rseSmokeToolbarFit(view)) return 457;
            }
            RSEToolButton *pen = (RSEToolButton *)[view.bar viewWithTag:RSEPen];
            if (!pen.choices || pen.hidden || pen.digit != 1) return 458;
            NSMenu *marks = pen.choices();
            if (marks.numberOfItems != 4) return 459;
            [view chooseDrawingTool:[marks itemWithTag:RSEHighlight]];
            [view keyDown:rseSmokeDigit(@"2",0,NO)];
            if (view.tool != RSEArrow) return 460;
            [view keyDown:one];
            if (view.tool != RSEHighlight || !rseSmokeToolbarFit(view) || !pen.hidden) return 461;
            [view keyDown:rseSmokeDigit(@"1",0,YES)];
            if ([view toolShortcut:rseSmokeDigit(@"1",NSEventModifierFlagShift,NO)] ||
                [view toolShortcut:rseSmokeDigit(@"1",NSEventModifierFlagCommand,NO)]) return 462;
            view.working = YES;
            [view keyDown:one];
            view.working = NO;
            view.draft = [RSEMark new];
            [view keyDown:one];
            view.draft = nil;
            if (view.tool != RSEHighlight) return 463;
            view.toolLayout = [RSEToolLayout fromProfile:@{@"tools":@[],@"grouped":@NO}];
            if (!rseSmokeToolbarFit(view) || view.toolLayout.slots.count) return 464;
            NSMenuItem *hidden = [[view drawingMenuForSlot:nil] itemWithTag:RSEPen];
            [view chooseDrawingTool:hidden];
            if (view.tool != RSEPen || !pen.hidden) return 465;
            view.toolLayout.order = view.toolLayout.available;
            if (!rseSmokeToolbarFit(view) || pen.hidden || pen.choices ||
                view.toolLayout.slots.count != rseDrawingTools().count) return 466;
        }
        puts("Shared toolbar loaded six drawing groups and GPUI icons at Retina scale and retained custom layouts.");
        return 0;
    } @finally {
        rseTestToolbarSettings = nil;
        rseTestToolbarChinese = nil;
    }
}

static BOOL rseSmokeShortcuts(void) {
    RSEShortcutProbe *view = [[RSEShortcutProbe alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    view.selection = NSMakeRect(0,0,160,120);
    view.overlay = YES;
    view.displayID = 1;
    NSArray *keys = @[@"x",@"n",@"m",@"M",@"b",@"B",@"h",@"s",@"z",@"r",@"R",@"l",@"g",@"v",@"0",@"e",@"E"];
    RSETool tools[] = {RSEText,RSENumber,RSEMosaic,RSEMosaicBrush,RSEBlur,RSEBlurBrush,RSEHighlight,RSESpotlight,RSELens,
                       RSERecognize,RSESmart,RSEScroll,RSEMovie,RSEEdit,RSEEdit,RSEPixelEraser,RSEEraser};
    for (NSUInteger i=0; i<keys.count; ++i) {
        NSString *k = keys[i];
        NSEventModifierFlags flags = (rseBrush(tools[i]) || tools[i] == RSESmart || tools[i] == RSEEraser)
            ? NSEventModifierFlagShift : 0;
        NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags
            timestamp:0 windowNumber:0 context:nil characters:k charactersIgnoringModifiers:k isARepeat:NO keyCode:0];
        view.command = RSECancel;
        [view keyDown:event];
        if (view.command != tools[i]) return NO;
        if (tools[i] == RSEScroll || tools[i] == RSEMovie) {
            view.marks = @[[RSEMark new]];
            view.command = RSECancel;
            [view keyDown:event];
            view.marks = @[];
            if (view.command != RSECancel) return NO;
        }
    }
    view.tool = RSEEdit;
    return rseSmokeObjectKey(view,@"z",6,NO) && view.command == RSEUndo &&
        rseSmokeObjectKey(view,@"s",1,NO) && view.command == RSESave;
}

static RSEMark *rseEffectFixture(RSETool tool, NSPoint a, NSPoint b) {
    RSEMark *m = [RSEMark new];
    m.start = a;
    m.end = b;
    m.tool = tool;
    m.colour = NSColor.blackColor;
    m.weight = 2;
    return m;
}

// Use an isolated screen map and intercepted output. No display capture,
// real clipboard, file, or process-wide region memory is needed.
static int rseSmokeDerivedRegions(id source) {
    RSERegionMemory *memory = [RSERegionMemory new];
    [memory observe:@{@7:@[@"fixture",@640,@480]} display:7];
    NSRect frame = NSMakeRect(0,0,640,480), crop = NSMakeRect(32,24,128,96);
    RSESaveProbe *origin = [[RSESaveProbe alloc] initWithFrame:frame];
    origin.source = source;
    origin.overlay = YES;
    origin.displayID = 7;
    [origin configure];
    for (int mode=0; mode<3; ++mode) {
        // Direct stitch, scroll, then a stitch of an already scrolled result.
        [memory remember:crop size:origin.full.size display:7];
        origin.screenGeneration = memory.generation;
        origin.flowOutput = mode == 1 ? RSESelect : RSECopyTable;
        origin.privateFlow = YES;
        RSESaveProbe *scroll = [[RSESaveProbe alloc] initWithFrame:frame];
        scroll.source = source;
        scroll.captureDocument = YES;
        [scroll inheritCapture:origin];
        [scroll configure];
        RSESaveProbe *result = scroll;
        if (mode != 1) {
            result = [[RSESaveProbe alloc] initWithFrame:frame];
            result.source = source;
            result.stitchBase = [RSEStitchBase new];
            result.stitchBase.origin = mode ? scroll : origin;
            [result configure];
        }
        uint64_t generation = memory.generation;
        result.fixtureGeneration = generation;
        if (result.displayID || result.derivedDisplay != 7 || result.overlay ||
            result.outputScreenGeneration != generation || ![result matchesScreenGeneration:generation] ||
            !result.privateFlow || result.flowOutput != origin.flowOutput ||
            [(NSButton *)[result.bar viewWithTag:RSEScroll] isEnabled] ||
            [(NSButton *)[result.bar viewWithTag:RSEMovie] isEnabled]) return 1540;
        [result commit:rseEffectFixture(RSECover,NSMakePoint(54,42),NSMakePoint(86,62))];
        if (!result.marks.count || !NSEqualRects([memory recover:7 size:origin.full.size],crop)) return 1541;
        [result recordOutputIn:memory];
        if (memory.generation == generation || memory.display ||
            !NSIsEmptyRect([memory recover:7 size:origin.full.size])) return 1542;
        // A delayed callback cannot publish or erase a newer selection.
        [memory remember:crop size:origin.full.size display:7];
        result.fixtureGeneration = memory.generation;
        if ([result matchesScreenGeneration:generation]) return 1543;
        [result recordOutputIn:memory];
        if (!NSEqualRects([memory recover:7 size:origin.full.size],crop)) return 1544;
    }
    RSESaveProbe *file = [[RSESaveProbe alloc] initWithFrame:frame];
    file.source = source;
    [file configure];
    [file invoke:RSECopy];
    [file recordOutputIn:memory];
    if (file.command != RSECopy || ![file matchesScreenGeneration:file.outputScreenGeneration] ||
        !NSEqualRects([memory recover:7 size:origin.full.size],crop)) return 1545;
    puts("Stitched and scrolling captures retired replay regions and rejected stale displays without affecting file edits.");
    return 0;
}

static BOOL rseEffectPixel(NSData *data, size_t x, size_t y, int r, int g, int b) {
    if (data.length != 128*96*4 || x >= 128 || y >= 96) return NO;
    const uint8_t *p = (const uint8_t *)data.bytes + (128*y+x)*4;
    return abs(p[0]-r)<=3 && abs(p[1]-g)<=3 && abs(p[2]-b)<=3 && p[3]==255;
}

static NSData *rseFinishPixels(id pixels) {
    if (!pixels) return nil;
    CGImageRef image = (__bridge CGImageRef)pixels;
    NSMutableData *data = [NSMutableData dataWithLength:CGImageGetWidth(image)*CGImageGetHeight(image)*4];
    return rsfDraw(image,data.mutableBytes,data.length) ? data : nil;
}

static NSEvent *rseSmokeReturn(unsigned short key, NSEventModifierFlags flags, BOOL repeat) {
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags
        timestamp:0 windowNumber:0 context:nil characters:@"\r" charactersIgnoringModifiers:@"\r"
        isARepeat:repeat keyCode:key];
}
static int rseSmokeHiddenToolbar(id source) {
    RSEShortcutProbe *v = [[RSEShortcutProbe alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    v.source = source;
    v.overlay = YES;
    [v configure];
    NSRect crop = NSMakeRect(50,70,250,160);
    [v commitRectangle:crop];
    v.tool = RSEPen;
    NSEvent *inside = rseLassoEvent(v,NSEventTypeRightMouseDown,120,120);
    [v rightMouseDown:inside];
    if (!NSEqualRects(v.selection,crop) || v.tool != RSEPen || v.history.count) return 4470;
    v.tool = RSESelect;
    [v keyDown:rseSmokeReturn(49,0,NO)];
    [v keyDown:rseSmokeReturn(49,0,YES)];
    if (!v.bar.hidden || v.hiddenToolbarMenu.numberOfItems != 3) return 4471;
    NSMenuItem *old = [v.hiddenToolbarMenu itemWithTag:RSERecoverBar];
    [v beginRectangleAt:NSMakePoint(120,120)];
    [v dragRectangleTo:NSMakePoint(140,120)];
    [v finishSelection];
    [v chooseHiddenToolbarCommand:old];
    if (!v.bar.hidden || NSEqualRects(v.selection,crop)) return 4472;
    NSRect moved = v.selection;
    [v chooseHiddenToolbarCommand:[v.hiddenToolbarMenu itemWithTag:RSERecoverBar]];
    if (v.bar.hidden || !NSEqualRects(v.selection,moved)) return 4473;
    [v keyDown:rseSmokeReturn(49,0,NO)];
    [v chooseHiddenToolbarCommand:[v.hiddenToolbarMenu itemWithTag:RSECancelCrop]];
    if (v.command != RSECancel || !NSEqualRects(v.selection,moved)) return 4474;
    [v chooseHiddenToolbarCommand:[v.hiddenToolbarMenu itemWithTag:RSEReselectCrop]];
    if (v.bar.hidden || !NSIsEmptyRect(v.selection) || v.tool != RSESelect) return 4475;
    [v commitRectangle:crop];
    v.tool = RSEPen;
    [v rightMouseDown:rseLassoEvent(v,NSEventTypeRightMouseDown,310,120)];
    if (!NSIsEmptyRect(v.selection) || v.tool != RSESelect) return 4476;
    puts("Right-click kept drawings intact and restored the hidden capture toolbar without resetting the crop.");
    return 0;
}

static void rseSmokeFinishClick(RSECanvas *view, NSInteger count, NSEventModifierFlags flags) {
    NSPoint location = rseLassoEvent(view,NSEventTypeLeftMouseDown,180,110).locationInWindow;
    [view mouseDown:[NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:location
        modifierFlags:flags timestamp:0 windowNumber:0 context:nil eventNumber:1 clickCount:count pressure:1]];
    [view mouseUp:[NSEvent mouseEventWithType:NSEventTypeLeftMouseUp location:location
        modifierFlags:flags timestamp:0 windowNumber:0 context:nil eventNumber:2 clickCount:count pressure:0]];
}

static int rseSmokeFinishActions(id source) {
    RSETextProbe *v = [[RSETextProbe alloc] initWithFrame:NSMakeRect(0,0,480,360)];
    v.overlay = YES;
    v.source = source;
    [v configure];
    NSButton *done = (NSButton *)[v.bar viewWithTag:RSEComplete];
    NSEvent *enter = rseSmokeReturn(36,0,NO);
    [v keyDown:enter];
    if (!done || done.enabled || v.emissions) return 1401;
    NSRect crop = NSMakeRect(64,48,256,192);
    [v commitRectangle:crop];
    if (!rseSmokeToolbarFit(v)) return 1402;
    const RSETool actions[] = {RSECopy,RSECopyAndSave,RSEQuickSave,RSEPin,RSECopyAndPin};
    for (NSInteger i=0; i<=RSQFinishCopyPin; ++i) {
        v.onFinish = (RSQFinish)i;
        [v refresh];
        v.emissions = 0;
        [v keyDown:enter];
        if (v.emissions != 1 || v.command != actions[i] || !!v.destination != !!rseQuickOutput(actions[i]) ||
            ![done.toolTip containsString:rseCompletionName(v.onFinish)]) return 1403;
        [v keyDown:rseSmokeReturn(36,0,YES)];
        [v keyDown:rseSmokeReturn(36,NSEventModifierFlagShift,NO)];
        if (v.emissions != 1) return 1404;
        [v keyDown:rseSmokeReturn(76,NSEventModifierFlagNumericPad,NO)];
        if (v.emissions != 2 || v.command != actions[i]) return 1405;
        [v press:done];
        if (v.emissions != 3 || v.command != actions[i]) return 1406;
        rseSmokeFinishClick(v,1,0);
        if (v.emissions != 3 || v.selecting || !NSEqualRects(v.selection,crop)) return 1407;
        rseSmokeFinishClick(v,2,0);
        if (v.emissions != 4 || v.command != actions[i] || v.directText || v.selecting) return 1408;
        if (!rseSmokeObjectKey(v,@"c",8,NO) || v.command != RSECopy ||
            !rseSmokeObjectKey(v,@"p",35,NO) || v.command != RSEPin ||
            !rseSmokeObjectKey(v,@"s",1,NO) || v.command != RSESave || v.emissions != 7) return 1409;
    }
    v.emissions = 0;
    // A double-down by itself, modifiers and a drag returning to its
    // original position must never publish the current screenshot.
    rseSmokeFinishClick(v,2,0);
    rseSmokeFinishClick(v,1,0);
    rseSmokeFinishClick(v,2,NSEventModifierFlagShift);
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,180,110)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,210,130)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,180,110)];
    rseSmokeFinishClick(v,2,0);
    if (v.emissions || !NSEqualRects(v.selection,crop)) return 1410;
    [v invoke:RSEEdit];
    rseSmokeFinishClick(v,1,0);
    rseSmokeFinishClick(v,2,0);
    if (v.emissions != 1 || v.command != RSECopyAndPin) return 1411;
    v.emissions = 0;
    RSEMark *text = rseEffectFixture(RSEText,NSMakePoint(175,104),NSMakePoint(175,104));
    text.label = @"Edit this text";
    text.weight = 4;
    [v commit:text];
    rseSmokeFinishClick(v,1,0);
    rseSmokeFinishClick(v,2,0);
    if (v.emissions || !v.requested || v.requested != v.marks.firstObject) return 1426;
    v.working = YES;
    [v keyDown:enter];
    [v press:done];
    v.working = NO;
    v.onFinish = RSQFinishUnavailable;
    [v keyDown:enter];
    if (v.emissions || !v.hint.stringValue.length) return 1412;
    RSESaveProbe *image = [[RSESaveProbe alloc] initWithFrame:v.frame];
    image.source = source;
    [image configure];
    [image invoke:RSESelect];
    rseSmokeFinishClick(image,1,0);
    rseSmokeFinishClick(image,2,0);
    if (image.emissions || [image.bar viewWithTag:RSEComplete]) return 1413;
    [image keyDown:enter];
    return image.emissions == 1 && image.command == RSECopy ? 0 : 1414;
}

// Exercise the editor's real asynchronous render, clipboard commit and
// Quick Save queue. Keep the test unable to select live output services.
@interface RSECopySaveProbe : RSECanvas
@property(strong) NSPasteboard *board;
@property(strong) RSQOptions *fixture;
@property NSUInteger boardRequests;
@property NSUInteger pinRequests;
@property BOOL acceptPin, protectedPin;
@property(strong) NSData *pinPNG, *pinData;
@end
@implementation RSECopySaveProbe
- (NSPasteboard *)pairedPasteboard {
    ++_boardRequests;
    return _board;
}
- (BOOL)placePin:(id)pixels png:(NSData *)png document:(RSEPinDocument *)document sensitive:(BOOL)sensitive {
    ++_pinRequests;
    _protectedPin = sensitive && !document;
    _pinData = rseFinishPixels(pixels);
    _pinPNG = png;
    return _acceptPin;
}
- (void)renderTool:(RSETool)tool quickOptions:(RSQOptions *)options directText:(BOOL)directText {
    if (tool == RSECopyAndSave && !directText && self.fixture)
        [super renderTool:tool quickOptions:self.fixture directText:NO];
    else if (tool == RSECopyAndPin && !directText && self.board)
        [super renderTool:tool quickOptions:nil directText:NO];
    else if ((tool == RSESaveAndPin || tool == RSECopySaveAndPin) && !directText && self.board && self.fixture)
        [super renderTool:tool quickOptions:self.fixture directText:NO];
}
@end

static BOOL rseWaitForCopySave(RSECanvas *canvas) {
    NSTimeInterval until = NSProcessInfo.processInfo.systemUptime + 8;
    while (canvas.working && NSProcessInfo.processInfo.systemUptime < until) {
        @autoreleasepool {
            [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.01]];
        }
    }
    return !canvas.working && !canvas.saving && !canvas.rendering;
}

static int rseSmokeCopyPin(id source) {
    if (rseWindow) return 1415;
    NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
    RSEWindow *window = [[RSEWindow alloc] initWithContentRect:NSMakeRect(0,0,880,600)
        styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
    @try {
        if (!window || !board) return 1416;
        window.releasedWhenClosed = NO;
        RSECopySaveProbe *v = [[RSECopySaveProbe alloc] initWithFrame:window.contentView.bounds];
        v.source = source;
        v.board = board;
        v.overlay = YES;
        [v configure];
        v.onFinish = RSQFinishCopyPin;
        window.contentView = v;
        window.delegate = v;
        rseWindow = window;
        [v commitRectangle:NSMakeRect(40,30,128,96)];
        [v commit:rseEffectFixture(RSECover,NSMakePoint(54,42),NSMakePoint(86,62))];
        NSButton *done = (NSButton *)[v.bar viewWithTag:RSEComplete];
        if (!done.enabled || window.visible) return 1417;
        NSTextView *text = [[NSTextView alloc] initWithFrame:NSMakeRect(0,0,80,20)];
        [v addSubview:text];
        if (![window makeFirstResponder:text]) return 1418;
        [v press:done];
        if (v.working || v.boardRequests || v.pinRequests || ![window makeFirstResponder:v]) return 1419;
        [text removeFromSuperview];
        [v press:done];
        [board clearContents];
        if (![board setString:@"newer" forType:NSPasteboardTypeString]) return 1420;
        NSInteger fresh = board.changeCount;
        if (!rseWaitForCopySave(v) || v.boardRequests != 1 || v.pinRequests || v.copiedOutput ||
            board.changeCount != fresh || ![[board stringForType:NSPasteboardTypeString] isEqual:@"newer"])
            return 1421;
        [v press:done];
        [v press:done]; // no reentrant dispatch
        if (!rseWaitForCopySave(v) || !v.copiedOutput || v.boardRequests != 2 || v.pinRequests != 1 ||
            !v.protectedPin || !v.hint.stringValue.length || rseWindow != window) return 1422;
        NSData *png = [board dataForType:NSPasteboardTypePNG];
        if (![png isEqualToData:v.pinPNG] || ![png isEqualToData:v.copiedOutput.png] ||
            ![rseFinishPixels(rseDecode(png)) isEqualToData:v.pinData] ||
            !rseEffectPixel(v.pinData,24,20,0,0,0) || !rseEffectPixel(v.pinData,24,76,255,255,255)) return 1423;
        [board clearContents];
        if (![board setString:@"keep" forType:NSPasteboardTypeString]) return 1424;
        fresh = board.changeCount;
        v.acceptPin = YES;
        [v press:done];
        if (!rseWaitForCopySave(v) || v.pinRequests != 2 || v.boardRequests != 2 || !v.protectedPin ||
            v.copiedOutput || board.changeCount != fresh || ![[board stringForType:NSPasteboardTypeString] isEqual:@"keep"] ||
            ![rseFinishPixels(rseDecode(png)) isEqualToData:v.pinData]) return 1425;
        return 0;
    } @finally {
        window.delegate = nil;
        if (window && rseWindow == window) { rseWindow = nil; [window close]; }
        [board releaseGlobally];
    }
}

// Deliver a key equivalent without making the offscreen fixture key.
@interface RSEFlowProbeWindow : RSEWindow
@property BOOL testingShortcut, closeRequested;
@end
@implementation RSEFlowProbeWindow
- (BOOL)isKeyWindow { return self.testingShortcut || [super isKeyWindow]; }
- (void)close { self.closeRequested = YES; [super close]; }
@end

static int rseSmokeSavePinFlow(id source, BOOL copy, BOOL finishWithCopy) {
    if (rseWindow || rsqBusy()) return 1462;
    char path[] = "/private/tmp/eaclip-flow-XXXXXX";
    if (!mkdtemp(path)) return 1463;
    int dir = open(path,O_RDONLY|O_DIRECTORY|O_NOFOLLOW|O_CLOEXEC);
    NSPasteboard *board = nil;
    RSEFlowProbeWindow *window = nil;
    @try {
        if (dir < 0) return 1464;
        NSString *root = [NSString stringWithUTF8String:path];
        NSString *name = [root stringByAppendingPathComponent:@"Pair_128x96.png"];
        board = [NSPasteboard pasteboardWithUniqueName];
        window = [[RSEFlowProbeWindow alloc] initWithContentRect:NSMakeRect(0,0,880,600)
            styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
        if (!window || !board) return 1465;
        window.releasedWhenClosed = NO;
        RSECopySaveProbe *v = [[RSECopySaveProbe alloc] initWithFrame:window.contentView.bounds];
        v.source = source;
        v.board = board;
        v.overlay = v.privateFlow = YES;
        v.flowOutput = copy ? RSECopySaveAndPin : RSESaveAndPin;
        v.fixture = rsqCopySaveFixture([root stringByAppendingPathComponent:@"missing"]);
        [v configure];
        window.contentView = v;
        window.delegate = v;
        rseWindow = window;
        [v commitRectangle:NSMakeRect(40,30,128,96)];
        [v commit:rseEffectFixture(RSECover,NSMakePoint(54,42),NSMakePoint(86,62))];
        NSButton *done = (NSButton *)[v.bar viewWithTag:RSEComplete];
        if (!done.enabled || !v.fixture || window.visible || ![window makeFirstResponder:v]) return 1466;
        RSERegionAction *request = rseRegionAction(v.flowOutput);
        request.guardBoard = copy;
        request.clipboardVersion = board.changeCount;
        [board clearContents];
        if (![board setString:@"during selection" forType:NSPasteboardTypeString]) return 1467;
        NSInteger version = board.changeCount;
        if (copy) {
            [v runRegion:request];
            if (v.working || v.pinRequests || v.boardRequests != 1 || v.copiedOutput ||
                board.changeCount != version || [NSFileManager.defaultManager contentsOfDirectoryAtPath:root error:NULL].count)
                return 1468;
            request.clipboardVersion = version;
        }
        // First save fails. A copy, if requested, must already be complete.
        [v runRegion:request];
        if (!rseWaitForCopySave(v) || v.pinRequests || v.copiedOutput.copied != copy ||
            v.copiedOutput.published || v.boardRequests != (copy ? 2 : 0) ||
            [NSFileManager.defaultManager contentsOfDirectoryAtPath:root error:NULL].count) return 1469;
        NSData *clipboardPNG = copy ? [board dataForType:NSPasteboardTypePNG] : nil;
        if (copy ? ![clipboardPNG isEqualToData:v.copiedOutput.png] : board.changeCount != version) return 1470;
        [board clearContents];
        if (![board setString:@"preserve" forType:NSPasteboardTypeString]) return 1471;
        version = board.changeCount;
        v.fixture = rsqCopySaveFixture(root);
        [v press:done];
        [v press:done]; // repeated while rendering
        if (!rseWaitForCopySave(v) || !v.copiedOutput.published || !v.copiedOutput.verified ||
            v.pinRequests != 1 || !v.protectedPin || v.boardRequests != (copy ? 2 : 0) ||
            board.changeCount != version || rseWindow != window) return 1472;
        NSData *saved = [NSData dataWithContentsOfFile:name];
        struct stat file, final;
        if (fstatat(dir,"Pair_128x96.png",&file,AT_SYMLINK_NOFOLLOW) ||
            ![saved isEqualToData:v.pinPNG] || (copy && ![saved isEqualToData:clipboardPNG]) ||
            !rseEffectPixel(v.pinData,24,20,0,0,0) || !rseEffectPixel(v.pinData,24,76,255,255,255))
            return 1473;
        if (finishWithCopy) {
            // The file is already committed. Switch to Copy & Save without
            // overwriting an intervening copy, pinning again or saving twice.
            NSEvent *shortcut = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                modifierFlags:NSEventModifierFlagCommand|NSEventModifierFlagShift timestamp:0
                windowNumber:window.windowNumber context:nil characters:@"\r" charactersIgnoringModifiers:@"\r"
                isARepeat:NO keyCode:36];
            if (!v.copiedOutput.canFinishWithCopy || ![window makeFirstResponder:v]) return 1546;
            for (int attempt=0; attempt<2; ++attempt) {
                window.testingShortcut = YES;
                BOOL handled = [v performKeyEquivalent:shortcut];
                window.testingShortcut = NO;
                if (!handled || !v.working || window.visible) return 1547;
                if (!attempt) {
                    [board clearContents];
                    if (![board setString:@"intervening" forType:NSPasteboardTypeString]) return 1548;
                    version = board.changeCount;
                }
                if (!rseWaitForCopySave(v) || v.pinRequests != 1 || v.boardRequests != (NSUInteger)attempt+1 ||
                    fstatat(dir,"Pair_128x96.png",&final,AT_SYMLINK_NOFOLLOW) || file.st_ino != final.st_ino ||
                    [NSFileManager.defaultManager contentsOfDirectoryAtPath:root error:NULL].count != 1) return 1549;
                if (!attempt && (rseWindow != window || !v.copiedOutput.canFinishWithCopy ||
                    board.changeCount != version || ![[board stringForType:NSPasteboardTypeString] isEqual:@"intervening"]))
                    return 1550;
            }
            if (v.copiedOutput || !window.closeRequested || ![saved isEqualToData:[board dataForType:NSPasteboardTypePNG]])
                return 1551;
            puts("Copy and Save completed a failed Save and Pin without repeating the save or overwriting a newer copy.");
            return 0;
        }
        // Pin failed after a successful save. Retry only the last step.
        v.acceptPin = YES;
        [v press:done];
        if (!rseWaitForCopySave(v) || v.pinRequests != 2 || !v.protectedPin || v.copiedOutput ||
            board.changeCount != version || v.boardRequests != (copy ? 2 : 0) ||
            ![[board stringForType:NSPasteboardTypeString] isEqual:@"preserve"] ||
            ![rseFinishPixels(rseDecode(saved)) isEqualToData:v.pinData] ||
            fstatat(dir,"Pair_128x96.png",&final,AT_SYMLINK_NOFOLLOW) || file.st_ino != final.st_ino ||
            [NSFileManager.defaultManager contentsOfDirectoryAtPath:root error:NULL].count != 1)
            return 1474;
        return 0;
    } @finally {
        window.delegate = nil;
        if (window && rseWindow == window) { rseWindow = nil; [window close]; }
        [board releaseGlobally];
        if (dir >= 0) {
            unlinkat(dir,"Pair_128x96.png",0);
            unlinkat(dir,"Pair_128x96 (1).png",0);
            close(dir);
        }
        rmdir(path);
    }
}

static int rseSmokeCopySave(id source) {
    if (rseWindow || rsqBusy()) return 1310;
    char path[] = "/private/tmp/eaclip-copy-save-XXXXXX";
    if (!mkdtemp(path)) return 1311;
    int dir = open(path,O_RDONLY|O_DIRECTORY|O_NOFOLLOW|O_CLOEXEC);
    NSPasteboard *board = nil;
    RSEWindow *window = nil;
    @try {
        if (dir < 0) return 1312;
        NSString *root = [NSString stringWithUTF8String:path];
        RSQOptions *ok = rsqCopySaveFixture(root);
        RSQOptions *missing = rsqCopySaveFixture([root stringByAppendingPathComponent:@"missing"]);
        if (!ok || !missing) return 1313;
        board = [NSPasteboard pasteboardWithUniqueName];
        window = [[RSEWindow alloc] initWithContentRect:NSMakeRect(0,0,880,600)
            styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
        if (!window || !board) return 1314;
        window.releasedWhenClosed = NO;
        RSECopySaveProbe *v = [[RSECopySaveProbe alloc] initWithFrame:window.contentView.bounds];
        v.source = source;
        v.board = board;
        v.fixture = ok;
        v.captureDocument = YES;
        [v configure];
        v.onFinish = RSQFinishCopySave;
        window.contentView = v;
        window.delegate = v;
        rseWindow = window;
        [v commitRectangle:NSMakeRect(40,30,128,96)];
        [v commit:rseEffectFixture(RSECover,NSMakePoint(54,42),NSMakePoint(86,62))];
        NSButton *button = (NSButton *)[v.bar viewWithTag:RSECopyAndSave];
        NSButton *done = (NSButton *)[v.bar viewWithTag:RSEComplete];
        if (!button.enabled || !done.enabled || window.visible) return 1315;
        NSTextView *text = [[NSTextView alloc] initWithFrame:NSMakeRect(0,0,80,20)];
        [v addSubview:text];
        if (![window makeFirstResponder:text]) return 1328;
        NSEvent *shortcut = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
            modifierFlags:NSEventModifierFlagCommand|NSEventModifierFlagShift timestamp:0
            windowNumber:window.windowNumber context:nil characters:@"\r" charactersIgnoringModifiers:@"\r"
            isARepeat:NO keyCode:36];
        [v performKeyEquivalent:shortcut];
        if (v.boardRequests || v.working || window.firstResponder != text) return 1329;
        [window makeFirstResponder:v];
        [text removeFromSuperview];

        // A different copy while rendering must stop both steps.
        [v press:button];
        [board clearContents];
        if (![board setString:@"newer" forType:NSPasteboardTypeString]) return 1316;
        NSInteger fresh = board.changeCount;
        if (!rseWaitForCopySave(v) || v.copiedOutput || v.boardRequests != 1 ||
            board.changeCount != fresh || ![[board stringForType:NSPasteboardTypeString] isEqual:@"newer"] ||
            [NSFileManager.defaultManager contentsOfDirectoryAtPath:root error:NULL].count) return 1317;

        // Copy succeeds, but the destination folder is unavailable.
        v.fixture = missing;
        [v press:done];
        if (!rseWaitForCopySave(v) || !v.copiedOutput.current || !v.copiedOutput.current() ||
            v.copiedOutput.published || v.boardRequests != 2 || !v.hint.stringValue.length) return 1318;
        NSData *png = [board dataForType:NSPasteboardTypePNG];
        NSData *pixels = rseFinishPixels(rseDecode(png));
        if (![png isEqualToData:v.copiedOutput.png] || !rseEffectPixel(pixels,24,20,0,0,0) ||
            !rseEffectPixel(pixels,24,76,255,255,255)) return 1319;

        // Model a completed rename whose final identity could not be verified.
        // Another shortcut must not create an extra file or touch the board.
        v.copiedOutput.published = YES;
        v.copiedOutput.png = nil;
        fresh = board.changeCount;
        v.fixture = ok;
        [v press:button];
        if (v.working || !v.copiedOutput.published || v.boardRequests != 2 || board.changeCount != fresh ||
            [NSFileManager.defaultManager contentsOfDirectoryAtPath:root error:NULL].count) return 1330;
        v.fixture = missing;

        // New edits, even an Undo/Redo back to the same pixels, must retire
        // the previous receipt. The next operation must copy the new output.
        [v invoke:RSEUndo];
        [v invoke:RSERedo];
        if (v.copiedOutput) return 1320;
        [v commit:rseEffectFixture(RSECover,NSMakePoint(54,94),NSMakePoint(86,116))];
        [v press:button];
        if (!rseWaitForCopySave(v) || !v.copiedOutput || v.boardRequests != 3) return 1321;
        NSData *updated = [board dataForType:NSPasteboardTypePNG];
        if ([updated isEqualToData:png] || !rseEffectPixel(rseFinishPixels(rseDecode(updated)),24,76,0,0,0))
            return 1322;

        // Retry after a competing copy. Do not consult the board again, and
        // never overwrite a filename that appeared in the meantime.
        [board clearContents];
        if (![board setString:@"keep" forType:NSPasteboardTypeString]) return 1323;
        fresh = board.changeCount;
        int file = openat(dir,"Pair_128x96.png",O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW,0600);
        if (file < 0) return 1324;
        BOOL written = write(file,"old",3) == 3;
        close(file);
        if (!written) return 1325;
        v.fixture = ok;
        [v press:done];
        if (!rseWaitForCopySave(v) || v.copiedOutput || v.boardRequests != 3 ||
            board.changeCount != fresh || ![[board stringForType:NSPasteboardTypeString] isEqual:@"keep"])
            return 1326;
        NSData *old = [NSData dataWithContentsOfFile:[root stringByAppendingPathComponent:@"Pair_128x96.png"]];
        NSData *saved = [NSData dataWithContentsOfFile:[root stringByAppendingPathComponent:@"Pair_128x96 (1).png"]];
        if (![old isEqualToData:[NSData dataWithBytes:"old" length:3]] || ![saved isEqualToData:updated] ||
            [NSFileManager.defaultManager contentsOfDirectoryAtPath:root error:NULL].count != 2) return 1327;
        puts("Offscreen Copy and Quick Save preserved redaction, newer copies and existing files on retry");
        return 0;
    } @finally {
        window.delegate = nil;
        if (window && rseWindow == window) { rseWindow = nil; [window close]; }
        [board releaseGlobally];
        if (dir >= 0) {
            unlinkat(dir,"Pair_128x96.png",0);
            unlinkat(dir,"Pair_128x96 (1).png",0);
            close(dir);
        }
        rmdir(path);
    }
}

// Use the same mouse conversion, text layout, first-responder selection and
// change/undo paths without presenting a sheet or touching a pasteboard.
@interface RSETextSelectionProbe : RSETextProbe
@property(strong) RSETextPress *request;
@property(strong) RSETextForm *form;
@property BOOL creating;
@end
@implementation RSETextSelectionProbe
- (void)editText:(RSEMark *)mark replacing:(BOOL)editing {
    self.creating = !editing;
    [super editText:mark replacing:editing];
}
- (void)editText:(RSEMark *)mark replacing:(BOOL)editing press:(RSETextPress *)press {
    self.request = press;
    self.form = [self textFormFor:mark replacing:editing press:press];
    rseSelectTextInput(self.form.input,press);
}
@end

@interface RSEComposingInput : RSETextInput
@property BOOL composing;
@end
@implementation RSEComposingInput
- (BOOL)hasMarkedText { return self.composing || [super hasMarkedText]; }
@end

static int rseSmokeTextSelection(id source) {
    RSETextSelectionProbe *v = [[RSETextSelectionProbe alloc] initWithFrame:NSMakeRect(0,0,940,720)];
    v.source = source;
    [v configure];
    [v invoke:RSEText];
    [v layoutSubtreeIfNeeded];
    RSEMark *m = rseEffectFixture(RSEText,NSMakePoint(246,174),NSMakePoint(246,174));
    m.fontSize = 26;
    m.label = @"甲👩‍💻e\u0301乙\n\n二三";
    m.rotation = 27;
    m.rotationPivot = NSMakePoint(302,226);
    m.offset = NSMakePoint(9,-4);
    m.alignment = NSTextAlignmentRight;
    v.marks = @[m];
    NSEvent *(^mouse)(NSEventType,NSPoint) = ^NSEvent *(NSEventType type, NSPoint point) {
        CGPoint p = CGPointApplyAffineTransform(CGPointMake(m.start.x+point.x,m.start.y+point.y),rsePlacement(m));
        return rseLassoEvent(v,type,p.x,p.y);
    };
    __attribute__((objc_precise_lifetime)) NSData *stops = rseTextStops(m);
    if (stops.length != 9*sizeof(RSETextStop)) return 2800;
    const RSETextStop *s = stops.bytes;
    if (s[0].index != 0 || s[1].index != 1 || s[2].index != 6 || s[3].index != 8 ||
        s[5].index != 10 || s[6].index != 11 || s[8].index != m.label.length ||
        !(s[0].x < s[1].x && s[1].x < s[2].x && s[2].x < s[3].x) || s[6].x <= s[0].x) return 2801;
    CGFloat h = rseTextLayout(m,nil).height/3;
    NSPoint a = NSMakePoint([@"甲" sizeWithAttributes:rseLabelStyle(m)].width,h*.5);
    NSPoint b = NSMakePoint(s[2].x,h*.5), blank = NSMakePoint(3,h*1.5);
    NSPoint end = NSMakePoint(s[8].x-1,h*2.5);
    CGFloat initialScale = v.scale;
    v.zoom = 1.65;
    if (v.scale <= initialScale) return 2802;
    [v mouseDown:mouse(NSEventTypeLeftMouseDown,a)];
    if (!v.textPress || !v.editingDrag || v.form || v.picked || v.draft ||
        !NSEqualRanges(v.textPress.selection,NSMakeRange(1,0))) return 2803;
    [v mouseUp:mouse(NSEventTypeLeftMouseUp,a)];
    if (!v.form || v.request.mark != m || v.textPress || v.editingDrag || v.creating ||
        !NSEqualRanges(v.form.input.selectedRange,NSMakeRange(1,0))) return 2804;
    [v.form.input insertText:@"新" replacementRange:v.form.input.selectedRange];
    [v.form refreshDraft:nil];
    if (![v.form.draft.label hasPrefix:@"甲新"] || [v.form result:NSModalResponseCancel] ||
        [m.label containsString:@"新"] || v.history.count || v.marks.firstObject != m) return 2805;

    // The input method keeps ownership even if its visible text happens to
    // equal the original. A delayed focus callback cannot reset its caret.
    RSEComposingInput *ime = [[RSEComposingInput alloc] initWithFrame:NSMakeRect(0,0,400,100)];
    ime.string = m.label;
    ime.selectedRange = NSMakeRange(0,0);
    ime.composing = YES;
    rseSelectTextInput(ime,v.request);
    if (!NSEqualRanges(ime.selectedRange,NSMakeRange(0,0)) ||
        rseTextKey(36,0,ime.hasMarkedText) != RSETextSystemKey) return 2806;
    ime.composing = NO;

    [v mouseDown:mouse(NSEventTypeLeftMouseDown,end)];
    [v mouseDragged:mouse(NSEventTypeLeftMouseDragged,blank)];
    if (!v.textPress.dragged || !NSEqualRanges(v.textPress.selection,NSMakeRange(10,3))) return 2807;
    [v mouseDragged:mouse(NSEventTypeLeftMouseDragged,b)];
    if (!NSEqualRanges(v.textPress.selection,NSMakeRange(6,7)) || v.preview || v.history.count) return 2808;
    CGContextRef c = rseBitmap(640,480);
    if (!c) return 2809;
    CGContextClearRect(c,CGRectMake(0,0,640,480));
    [v.textPress drawIn:c unit:1/v.scale];
    const uint8_t *bytes = CGBitmapContextGetData(c);
    BOOL painted = NO;
    for (NSUInteger i=0; bytes && i<640*480; ++i) if (bytes[4*i+3]) { painted = YES; break; }
    CGContextRelease(c);
    if (!painted) return 2810;
    [v mouseUp:mouse(NSEventTypeLeftMouseUp,b)];
    if (!v.form || ![[m.label substringWithRange:v.form.input.selectedRange] isEqual:@"e\u0301乙\n\n二三"])
        return 2811;
    [v mouseDown:mouse(NSEventTypeLeftMouseDown,blank)];
    [v mouseUp:mouse(NSEventTypeLeftMouseUp,blank)];
    if (!v.form || !NSEqualRanges(v.form.input.selectedRange,NSMakeRange(10,0))) return 2812;

    // Mouse-up delivers the final point even with no intermediate event.
    [v mouseDown:mouse(NSEventTypeLeftMouseDown,a)];
    [v mouseUp:mouse(NSEventTypeLeftMouseUp,b)];
    if (!v.form || !NSEqualRanges(v.form.input.selectedRange,NSMakeRange(1,5))) return 2813;
    [v.form.input insertText:@"改" replacementRange:v.form.input.selectedRange];
    [v.form refreshDraft:nil];
    [v applyText:[v.form result:NSModalResponseOK] replacing:m press:v.request];
    RSEMark *changed = v.marks.firstObject;
    if (v.marks.count != 1 || v.history.count != 1 || v.picked || v.tool != RSEText ||
        ![changed.label isEqual:@"甲改e\u0301乙\n\n二三"] || changed.rotation != m.rotation ||
        !CGPointEqualToPoint(changed.offset,m.offset) || changed.alignment != m.alignment) return 2814;
    [v invoke:RSEUndo];
    if (v.history.count || v.marks.firstObject != m || v.undone.count != 1) return 2815;
    [v applyText:v.form.draft replacing:m press:v.request]; // Undo restored the object, not the lease.
    if (v.history.count || v.marks.firstObject != m) return 2816;
    v.request = nil;
    v.form = nil;
    for (int i=0; i<6; ++i) {
        [v mouseDown:mouse(NSEventTypeLeftMouseDown,a)];
        [v mouseDragged:mouse(NSEventTypeLeftMouseDragged,b)];
        if (!v.textPress) return 2817;
        if (i == 0) [v invoke:RSECancel];
        if (i == 1) [v rightMouseDown:nil];
        if (i == 2) [v windowDidResignKey:nil];
        if (i == 3) ++v.editRevision;
        if (i == 4) v.zoom = 1.2;
        if (i == 5) { v.pinAccess = [RSEPinAccess new]; v.pinAccess.revoked = YES; }
        [v mouseUp:mouse(NSEventTypeLeftMouseUp,b)];
        if (v.request || v.form || v.creating || v.editingDrag || v.textPress ||
            v.marks.firstObject != m || v.history.count || v.undone.count != 1) return 2818+i;
        v.pinAccess = nil;
    }
    // An uncovered first glyph must not reveal the remainder under a cover.
    CGRect ink = rseInkBounds(m);
    RSEMark *mask = rseEffectFixture(RSECover,NSMakePoint(CGRectGetMidX(ink),CGRectGetMidY(ink)),
                                    NSMakePoint(CGRectGetMaxX(ink),CGRectGetMaxY(ink)));
    v.marks = @[m,mask];
    [v mouseDown:mouse(NSEventTypeLeftMouseDown,a)];
    if (v.textPress || v.request || v.creating || rseTextCoreSafe(v,m)) return 2824;
    RSEMark *grouped = [m copy];
    grouped.groupPath = @[@1];
    v.marks = @[grouped];
    [v mouseDown:mouse(NSEventTypeLeftMouseDown,a)];
    if (v.textPress || v.creating) return 2825;
    v.groupScope = grouped.groupPath;
    [v mouseDown:mouse(NSEventTypeLeftMouseDown,a)];
    if (!v.textPress) return 2826;
    v.groupScope = nil;
    [v mouseUp:mouse(NSEventTypeLeftMouseUp,b)];
    if (v.request || v.creating || v.history.count) return 2827;
    [v mouseDown:mouse(NSEventTypeLeftMouseDown,NSMakePoint(-32,-32))];
    if (v.creating || !v.textPress.creating || !v.editingDrag) return 2828;
    [v mouseUp:mouse(NSEventTypeLeftMouseUp,NSMakePoint(-32,-32))];
    if (!v.creating || v.textPress) return 2828;
    puts("Text tool positioned carets and selected complete graphemes on rotated labels without exposing protected text.");
    return 0;
}

// Intercept the sheet presentation only. The actual canvas gesture, layout,
// text form and output paths remain in use in the offscreen check and demo.
@interface RSEWrapProbe : RSECanvas
@property(strong) RSETextForm *wrapForm;
@end
@implementation RSEWrapProbe
- (void)editText:(RSEMark *)mark replacing:(BOOL)editing press:(RSETextPress *)press {
    self.wrapForm = [self textFormFor:mark replacing:editing press:press];
    if (editing) rseSelectTextInput(self.wrapForm.input,press);
}
@end

static int rseSmokeTextWrap(id source) {
    RSEWrapProbe *v = [[RSEWrapProbe alloc] initWithFrame:NSMakeRect(0,0,940,720)];
    v.source = source;
    [v configure];
    [v invoke:RSEText];
    [v layoutSubtreeIfNeeded];
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,290,75)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,126,169)];
    if (v.wrapForm || v.marks.count || !v.textPress.creating ||
        fabs(v.textPress.mark.wrapWidth-164)>.01) return 3600;
    [v finishDrag:NO];
    if (v.wrapForm || v.editingDrag || v.history.count) return 3601;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,290,75)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,126,169)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,288,120)];
    if (!v.wrapForm || v.wrapForm.draft.wrapWidth || fabs(v.wrapForm.draft.start.x-290)>.01 ||
        [v.wrapForm result:NSModalResponseCancel]) return 3602;
    v.wrapForm = nil;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,290,75)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,126,169)];
    RSETextForm *form = v.wrapForm;
    if (!form || fabs(form.draft.start.x-126)>.01 || fabs(form.draft.start.y-75)>.01 ||
        fabs(form.draft.wrapWidth-164)>.01 || v.history.count) return 3603;
    NSString *input = @"青屿设计周 Design Week 👩‍💻 e\u0301\n\n展厅 A";
    form.input.string = input;
    form.sizeSlider.integerValue = 20;
    [form refreshDraft:nil];
    [v applyText:[form result:NSModalResponseOK] replacing:nil];
    RSEMark *m = v.marks.firstObject;
    if (!m || v.history.count != 1 || ![m.label isEqual:input] || m.wrapWidth != form.draft.wrapWidth ||
        !CGSizeEqualToSize(form.extent,rseInkBounds(m).size)) return 3604;
    RSEMark *autoWidth = [m copy];
    autoWidth.wrapWidth = 0;
    if (rseTextLayout(autoWidth,nil).height >= rseTextLayout(m,nil).height) return 3605;
    __attribute__((objc_precise_lifetime)) NSData *data = rseTextStops(m);
    const RSETextStop *stops = data.bytes;
    NSUInteger n = data.length/sizeof(RSETextStop), soft = 0;
    for (NSUInteger i=1; i<n; ++i) {
        NSUInteger at = stops[i].index;
        if (at < stops[i-1].index || at > input.length ||
            (at < input.length && [input rangeOfComposedCharacterSequenceAtIndex:at].location != at)) return 3606;
        if (at == stops[i-1].index && !soft) soft = i;
    }
    if (!soft || stops[soft-1].y >= stops[soft].y || stops[n-1].index != input.length) return 3607;
    // The next visual row starts at the same string index, with no synthetic LF.
    NSPoint hit = NSMakePoint(m.start.x+stops[soft].x+.25,m.start.y+stops[soft].y+3);
    if (!rseHit(m,hit,0) || rseTextBodyAt(v,hit) != m) return 3608;
    v.wrapForm = nil;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,hit.x,hit.y)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,hit.x,hit.y)];
    if (!v.wrapForm || !NSEqualRanges(v.wrapForm.input.selectedRange,NSMakeRange(stops[soft].index,0)) ||
        ![v.wrapForm.input.string isEqual:input] || v.wrapForm.draft.wrapWidth != m.wrapWidth) return 3609;
    RSEMark *tiny = [m copy];
    tiny.wrapWidth = 1;
    tiny.label = @"👩‍💻a\u0301甲";
    __block NSUInteger rows = 0;
    NSMutableString *joined = [NSMutableString string];
    rseTextRows(tiny,YES,^(NSString *row,NSDictionary *style,CGRect rect) {
        if (row.length && NSMaxRange([row rangeOfComposedCharacterSequenceAtIndex:0]) == row.length) ++rows;
        [joined appendString:row];
    });
    if (rows != 3 || ![joined isEqual:tiny.label] || !rseTextStops(tiny)) return 3610;
    RSEMark *scaled = rseScaledMark(m,m.start,2,2,YES,NO);
    if (scaled.fontSize != 40 || scaled.wrapWidth != 2*m.wrapWidth) return 3611;
    CGImageRef base = (__bridge CGImageRef)source;
    CGRect crop = CGRectMake(40,20,550,410);
    NSData *ink = rseFinishPixels(rseRender(base,crop,v.marks));
    if (!ink || [ink isEqual:rseFinishPixels(rseRender(base,crop,@[autoWidth]))]) return 3612;
    RSEPinDocument *doc = nil;
    id flat = rsePinPixels(base,crop,v.marks,nil,nil,(RSFStyle){0},RSEPin,NO,RSEPinDocumentLimit,&doc);
    if (!flat || !doc || ![ink isEqual:rseFinishPixels(flat)]) return 3613;
    RSEWrapProbe *pin = [[RSEWrapProbe alloc] initWithFrame:v.frame];
    pin.source = flat;
    pin.applyToPin = ^NSString *(CGImageRef image,NSData *png,RSEPinDocument *layers,BOOL sensitive){ return nil; };
    [pin configure];
    if (!rseResumePin(pin,doc) || pin.marks.firstObject.wrapWidth != m.wrapWidth ||
        ![ink isEqual:rseFinishPixels(rseRender((__bridge CGImageRef)pin.source,pin.full,pin.marks))]) return 3614;
    RSEMark *layer = pin.marks.firstObject;
    [pin pickAt:NSMakePoint(hit.x-crop.origin.x,hit.y-crop.origin.y) doubleClick:YES];
    if (!pin.wrapForm || pin.picked != layer || pin.wrapForm.draft.wrapWidth != m.wrapWidth) return 3615;
    pin.wrapForm.input.string = @"继续编辑 Updated";
    [pin.wrapForm refreshDraft:nil];
    [pin applyText:[pin.wrapForm result:NSModalResponseOK] replacing:layer];
    RSEMark *edited = pin.marks.firstObject;
    if (edited == layer || edited.wrapWidth != m.wrapWidth || pin.history.count != 2) return 3616;
    [pin invoke:RSEUndo];
    if (pin.marks.firstObject != layer || ![layer.label isEqual:input]) return 3617;
    [pin invoke:RSERedo];
    if (pin.marks.firstObject != edited) return 3618;
    RSEMark *cover = rseEffectFixture(RSECover,hit,NSMakePoint(hit.x+8,hit.y+8));
    v.marks = @[m,cover];
    v.wrapForm = nil;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,hit.x,hit.y)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,hit.x,hit.y)];
    if (v.textPress || v.wrapForm || rseTextAccessible(m,v.marks)) return 3619;
    puts("Text wrap passed drag width, Unicode selection, re-editing and layered pin export.");
    return 0;
}

static int rseSmokeTextPlacement(id source, RSEMark *styled) {
    CGRect crop = CGRectMake(20,10,128,96);
    RSETextProbe *v = [[RSETextProbe alloc] initWithFrame:NSMakeRect(0,0,840,620)];
    v.source = source;
    [v configure];
    v.selection = crop;
    v.tool = RSEEdit;
    CGRect box = rseInkBounds(styled);
    CGPoint blank = CGPointMake(CGRectGetMidX(box),CGRectGetMidY(box));
    CGPoint last = CGPointMake(styled.start.x+2,styled.start.y+rseTextLayout(styled,nil).height*5/6);
    RSEMark *cover = rseEffectFixture(RSECover,box.origin,
        CGPointMake(CGRectGetMaxX(box),styled.start.y+rseTextLayout(styled,nil).height/3));
    v.marks = v.picks = @[styled];
    [v updateMarks:@[styled,cover] picks:@[styled]];
    if (v.marks.count != 2 || v.picked || !rseHit(styled,blank,0) || !rseHit(styled,last,0) ||
        rsePick(v.marks,blank,0) || rsePick(v.marks,last,0)) return 895;
    [v invoke:RSEUndo];
    if (v.picked != styled) return 896;
    [v invoke:RSERedo];
    if (v.picked) return 897;
    [v pickAt:blank doubleClick:NO];
    if (v.picked || v.editingDrag) return 898;
    [v pickAt:blank doubleClick:YES];
    [v pickAt:last doubleClick:YES];
    if (v.requested || v.picked || v.editingDrag) return 899;
    // A stale selection or menu must not expose the original text either.
    v.picks = @[styled];
    if ([v textFormFor:styled replacing:YES]) return 900;
    RSEMark *replacement = [styled copy];
    replacement.start = CGPointMake(90,75);
    replacement.label = @"X";
    [v applyText:replacement replacing:styled];
    if (v.marks.count != 2 || v.marks.firstObject != styled) return 901;
    [v pickAt:blank doubleClick:NO];
    if (v.editingDrag || v.picks.count) return 907;

    // Existing and newly inserted text both have only two pixels of space
    // to the left. Keep drafts open until their full decorated bounds fit.
    RSEMark *edge = rseEffectFixture(RSEText,CGPointMake(22,24),CGPointMake(22,24));
    edge.fontSize = 16;
    edge.label = @"Old";
    RSEMark *line = rseEffectFixture(RSELine,CGPointMake(50,86),CGPointMake(96,86));
    v.groupSerial = 1;
    v.groupScope = edge.groupPath = line.groupPath = @[@1];
    v.marks = @[edge,line];
    v.picks = @[edge];
    [v.history removeAllObjects];
    RSETextForm *edit = [v textFormFor:edge replacing:YES];
    edit.input.string = @"Keep";
    [edit.outline preset:edit.outline.swatches[2]];
    [edit finish:edit.applyButton];
    if (!edit || edit.applyButton.enabled || [edit result:NSModalResponseOK] ||
        ![edit.input.string isEqual:@"Keep"] || !edit.extent.width || v.history.count) return 902;
    edit.outline.slider.integerValue = 1;
    [edit refreshDraft:nil];
    [v applyText:[edit result:NSModalResponseOK] replacing:edge];
    if (v.history.count != 1 || ![v.picked.label isEqual:@"Keep"] ||
        v.picked.decoration.width != 1 || ![v.picked.groupPath isEqual:@[@1]]) return 903;
    RSEMark *seed = rseEffectFixture(RSEText,CGPointMake(22,54),CGPointMake(22,54));
    seed.fontSize = 16;
    RSETextForm *add = [v textFormFor:seed replacing:NO];
    add.input.string = @"New";
    [add.background preset:add.background.swatches[3]];
    [add finish:add.applyButton];
    if (!add || add.applyButton.enabled || [add result:NSModalResponseOK] ||
        ![add.input.string isEqual:@"New"] || seed.groupPath || !add.extent.width) return 904;
    add.background.toggle.state = NSControlStateValueOff;
    [add refreshDraft:nil];
    [v applyText:[add result:NSModalResponseOK] replacing:nil];
    if (v.history.count != 2 || v.marks.count != 3 || ![v.picked.label isEqual:@"New"] ||
        ![v.picked.groupPath isEqual:@[@1]]) return 905;
    [v invoke:RSEUndo];
    return v.marks.count == 2 && [v.picked.label isEqual:@"Keep"] ? 0 : 906;
}

static int rseSmokeTextStyle(id source) {
    RSETextProbe *canvas = [[RSETextProbe alloc] initWithFrame:NSMakeRect(0,0,840,620)];
    canvas.source = source;
    [canvas configure];
    CGRect crop = CGRectMake(20,10,128,96);
    canvas.selection = crop;
    RSEMark *seed = rseEffectFixture(RSEText,CGPointMake(50,26),CGPointMake(50,26));
    seed.fontSize = 18;
    seed.label = @"HHHH\n\nHi";
    [canvas applyText:seed replacing:nil];
    RSEMark *plain = canvas.marks.firstObject;
    if (!plain || canvas.history.count != 1) return 870;
    canvas.tool = RSEEdit;
    canvas.picks = @[plain];
    NSNumber *language = rseTestToolbarChinese;
    @try {
        for (int zh=0; zh<=1; ++zh) {
            rseTestToolbarChinese = @(zh);
            RSETextForm *localized = [[RSETextForm alloc] initWithMark:plain];
            if (![localized.outline.toggle.title isEqual:(zh ? @"描边" : @"Outline")] ||
                ![localized.background.toggle.title isEqual:(zh ? @"底色" : @"Background")]) return 871;
            for (NSView *view in localized.subviews)
                if (!NSContainsRect(localized.bounds,view.frame)) return 872;
            for (RSETextStyleRow *row in @[localized.outline,localized.background])
                for (NSView *view in row.subviews) if (!NSContainsRect(row.bounds,view.frame)) return 873;
        }
    } @finally { rseTestToolbarChinese = language; }
    RSETextForm *form = [[RSETextForm alloc] initWithMark:plain];
    RSETextDecoration d = form.draft.decoration;
    if (d.outline || d.background || d.width != 3 || d.alpha != 85 || d.radius != 4 ||
        form.outline.swatches.count != 4 || form.background.swatches.count != 4) return 874;
    [form.outline preset:form.outline.swatches[2]];
    if (!form.draft.decoration.outline || form.draft.decoration.outlineRGB != 0xff4b5c) return 875;
    form.outline.hex.stringValue = @"#g00";
    [form.outline controlTextDidChange:nil];
    if ([form result:NSModalResponseOK] || plain.decoration.outline) return 876;
    form.outline.hex.stringValue = @"#f00";
    [form.outline controlTextDidChange:nil];
    [canvas applyText:[form result:NSModalResponseOK] replacing:plain];
    RSEMark *outlined = canvas.picked;
    if (!outlined || outlined == plain || outlined.decoration.outlineRGB != 0xff0000 ||
        !CGRectEqualToRect(rseInkBounds(outlined),CGRectInset(rseInkBounds(plain),-3,-3)) ||
        !rseHit(outlined,CGPointMake(48,32),0) || rseHit(plain,CGPointMake(48,32),0)) return 877;
    RSEMark *layer = rsePinInk(outlined,crop);
    RSEMark *clipped = [outlined copy];
    clipped.start = CGPointMake(crop.origin.x+2,26);
    if (!layer || !rseSameDecoration(layer,outlined) || rsePinInk(clipped,crop)) return 878;
    NSData *ink = rseWatermarkPixels(source,crop,@[outlined],nil);
    NSUInteger red = 0, black = 0;
    const uint8_t *p = ink.bytes;
    for (NSUInteger i=0; i+3<ink.length; i+=4) {
        if (p[i] > 185 && p[i+1] < 90 && p[i+2] < 90) ++red;
        if (p[i] < 90 && p[i+1] < 90 && p[i+2] < 90) ++black;
    }
    if (!red || !black) return 879;
    form = [[RSETextForm alloc] initWithMark:outlined];
    [form.background preset:form.background.swatches[3]];
    if (form.draft.decoration.backgroundRGB != 0x5796ff) return 880;
    form.background.hex.stringValue = @"#0000ff";
    form.background.slider.integerValue = 50;
    form.radius.integerValue = 10;
    [form refreshDraft:form.radius];
    if ([form result:NSModalResponseCancel] || outlined.decoration.background) return 881;
    [canvas applyText:[form result:NSModalResponseOK] replacing:outlined];
    RSEMark *styled = canvas.picked;
    if (!styled || styled == outlined || canvas.history.count != 3 || !styled.decoration.background ||
        !CGSizeEqualToSize(form.extent,rseInkBounds(styled).size)) return 882;
    CGRect box = rseInkBounds(styled);
    CGPoint middle = CGPointMake(CGRectGetMidX(box),CGRectGetMidY(box));
    CGPoint corner = CGPointMake(box.origin.x+.5,box.origin.y+.5);
    if (!rseHit(styled,middle,0) || rseHit(outlined,middle,0) || rseHit(styled,corner,0)) return 883;
    size_t x = middle.x-crop.origin.x, y = middle.y-crop.origin.y;
    NSData *pixels = rseWatermarkPixels(source,crop,@[styled],nil);
    if (!rseEffectPixel(pixels,x,y,127,127,255) ||
        !rseEffectPixel(pixels,corner.x-crop.origin.x,corner.y-crop.origin.y,255,255,255)) return 884;
    // The sheet draws into a flipped view, while export uses a bitmap.
    // Verify the sheet also draws the blue background behind the blank line.
    CGContextRef preview = rseBitmap(480,448);
    if (!preview) return 892;
    NSUInteger blue = 0;
    [NSGraphicsContext saveGraphicsState];
    @try {
        CGContextClearRect(preview,form.bounds);
        CGContextTranslateCTM(preview,0,448);
        CGContextScaleCTM(preview,1,-1);
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:preview flipped:YES];
        [form drawRect:form.bounds];
        CGContextFlush(preview);
        const uint8_t *bytes = CGBitmapContextGetData(preview);
        for (NSUInteger i=0; i<480*448*4; i+=4)
            if (bytes[i+2] > bytes[i]+64 && bytes[i+3] == 255) ++blue;
    } @finally { [NSGraphicsContext restoreGraphicsState]; CGContextRelease(preview); }
    if (blue < 100) return 893;
    form.overall.integerValue = 50;
    [form refreshDraft:form.overall];
    if (!rseEffectPixel(rseWatermarkPixels(source,crop,@[form.draft],nil),x,y,191,191,255) ||
        rseMarkOpacity(styled) != 100) return 885;
    RSEMark *scaled = rseScaledMark(styled,CGPointZero,2,2,YES,NO);
    if (scaled.decoration.width != 6 || scaled.decoration.radius != 20 ||
        scaled.decoration.backgroundRGB != 0x0000ff || styled.decoration.width != 3) return 886;
    if (!rseSensitivePin(@[styled],nil,NO,NO,crop,canvas.full) || rsePinInk(styled,crop)) return 887;
    RSEPinDocument *document = nil;
    id flat = rsePinPixels((__bridge CGImageRef)source,crop,@[styled],nil,nil,(RSFStyle){0},
                           RSEPin,YES,RSEPinDocumentLimit,&document);
    if (!flat || document || ![pixels isEqual:rseCompositePixels(flat,crop)]) return 888;
    RSEMark *cover = rseEffectFixture(RSECover,box.origin,CGPointMake(CGRectGetMaxX(box),CGRectGetMaxY(box)));
    if (!rseEffectPixel(rseWatermarkPixels(source,crop,@[cover,styled],nil),x,y,0,0,0)) return 889;
    [canvas invoke:RSEUndo];
    if (canvas.picked != outlined || canvas.picked.decoration.background) return 890;
    [canvas invoke:RSERedo];
    if (canvas.picked != styled || ![pixels isEqual:rseWatermarkPixels(source,crop,canvas.marks,nil)]) return 891;
    RSEMark *invalid = [outlined copy];
    d = invalid.decoration;
    d.width = RSEOutlineMax+1;
    invalid.decoration = d;
    [canvas applyText:invalid replacing:styled];
    if (canvas.picked != styled || rsePinInk(invalid,crop)) return 894;
    int placement = rseSmokeTextPlacement(source,styled);
    if (placement) return placement;
    puts("Text outlines, rounded backgrounds, custom colors and undo passed.");
    return 0;
}

// Exercise the actual sheet controls and commit guard without opening a
// window, sampling the desktop, writing a file or touching the pasteboard.
static int rseSmokeColour(id source) {
    uint32_t rgb = 0;
    if (!rseParseColour(@" #f0A\n",&rgb) || rgb != 0xff00aa ||
        !rseParseColour(@"12aBeF",&rgb) || rgb != 0x12abef) return 620;
    for (NSString *bad in @[@"",@"#",@"##abc",@"#1234",@"abcdeG",@"#ffaa0088",@"-01",@"１２３"])
        if (rseParseColour(bad,&rgb)) return 621;
    if (rseColourRGB(rseHSVColour(360,1,1)) != 0xff0000 ||
        rseColourRGB(rseHSVColour(120,1,1)) != 0x00ff00 ||
        rseColourRGB(rseHSVColour(240,1,1)) != 0x0000ff) return 622;
    NSNumber *language = rseTestToolbarChinese;
    @try {
        for (int zh=0; zh<=1; ++zh) {
            rseTestToolbarChinese = @(zh);
            RSEColourForm *cover = [[RSEColourForm alloc] initWithColour:NSColor.blackColor opacity:0 cover:YES];
            if (cover.opacity.enabled || cover.opacity.integerValue != 100 ||
                ![cover.applyButton.title isEqual:zh ? @"应用" : @"Apply"] ||
                ![cover.notice.stringValue containsString:zh ? @"实心遮盖" : @"Solid covers"]) return 623;
            for (NSView *control in cover.subviews)
                if (!NSContainsRect(cover.bounds,control.frame)) return 624;
        }
    } @finally { rseTestToolbarChinese = language; }

    RSEShortcutProbe *probe = [[RSEShortcutProbe alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    probe.source = source;
    [probe configure];
    if (!rseSmokeObjectKey(probe,@"K",40,YES) || probe.command != RSEColour) return 651;
    probe.command = RSESelect;
    [(RSEColourButton *)[probe.bar viewWithTag:RSEColour] rightMouseDown:nil];
    if (probe.command != RSEColour || probe.colourIndex) return 652;

    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    v.source = source;
    [v configure];
    v.selection = NSMakeRect(10,20,128,96);
    [v invoke:RSEBox];
    RSEColourButton *button = (RSEColourButton *)[v.bar viewWithTag:RSEColour];
    if (![button isKindOfClass:RSEColourButton.class] || !button.customize ||
        ![button.toolTip containsString:@"⇧⌘K"] || v.currentOpacity != 100) return 625;
    RSEColourForm *form = [[RSEColourForm alloc] initWithColour:rseRGBColour(0x12abef) opacity:100 cover:NO];
    BOOL (^apply)(RSEColourForm *) = v.colourCommit;
    form.hex.stringValue = @"#0G0";
    [form controlTextDidChange:nil];
    if (form.applyButton.enabled || apply(form) || v.sample || v.history.count) return 626;
    form.hex.stringValue = @"#00f";
    [form controlTextDidChange:nil];
    if (!form.applyButton.enabled || fabs(form.hue.doubleValue-240) > .1 || form.rgb != 255) return 627;
    form.hex.stringValue = @"#888";
    [form controlTextDidChange:nil];
    if (fabs(form.hue.doubleValue-240) > .1 || form.saturation.doubleValue > .01) return 628;
    [form reset:nil];
    if (form.colourEdited || form.opacityEdited || ![form.hex.stringValue isEqual:@"#12ABEF"]) return 629;
    form.hue.doubleValue = 0;
    form.saturation.doubleValue = form.value.doubleValue = 100;
    [form slide:form.saturation];
    form.opacity.integerValue = 50;
    [form slide:form.opacity];
    if (![form.hex.stringValue isEqual:@"#FF0000"] || v.sample || v.history.count ||
        !apply(form) || v.currentOpacity != 50 || rseColourRGB(v.sample) != 0xff0000) return 630;
    RSEMark *box = rseEffectFixture(RSEBox,NSMakePoint(20,34),NSMakePoint(74,80));
    box.filled = YES;
    box.weight = 6;
    [v applyInkToMark:box];
    [v commit:box];
    [v press:button];
    if (v.sample || v.colourIndex != 1 || v.currentOpacity != 50) return 631;
    // Simulate a pre-blend profile. Reopening it must keep the exact 35%
    // overlay and must not replace its palette entry with the new yellow.
    v.toolPresets.styles[rsepKeys()[@(RSEHighlightBox)]] = @{@"palette":@0};
    [v invoke:RSEHighlightBox];
    if (v.currentOpacity != 35 || v.sample || v.multiplyState != NSControlStateValueOff) return 632;
    RSEMark *high = rseEffectFixture(RSEHighlightBox,NSMakePoint(80,34),NSMakePoint(112,80));
    [v applyInkToMark:high];
    high.colour = rseRGBColour(0x0000ff);
    [v commit:high];
    [v invoke:RSECover];
    RSEMark *mask = rseEffectFixture(RSECover,NSMakePoint(42,34),NSMakePoint(50,80));
    [v applyInkToMark:mask];
    if (mask.opacity.integerValue != 100 || v.currentOpacity != 100) return 633;
    // Simulate an invalid style entering from a different path. A cover
    // must still replace all pixels, even underneath subsequently added ink.
    mask.colour = [NSColor.blackColor colorWithAlphaComponent:.05];
    mask.opacity = @0;
    [v commit:mask];
    NSData *pixels = rseWatermarkPixels(source,v.selection,v.marks,nil);
    if (!rseEffectPixel(pixels,20,30,255,128,128) || !rseEffectPixel(pixels,11,30,255,128,128) ||
        !rseEffectPixel(pixels,85,30,166,166,255) || !rseEffectPixel(pixels,35,30,0,0,0)) return 634;
    id encoded = rseRender((__bridge CGImageRef)source,v.selection,v.marks);
    NSData *png = rseFinishPixels(rseDecode(rseEncode(encoded))); // BGRA after PNG round-trip
    if (!rseEffectPixel(png,20,30,128,128,255) || !rseEffectPixel(png,35,30,0,0,0)) return 635;

    [v invoke:RSEEdit];
    v.picks = @[high,box];
    NSUInteger history = v.history.count;
    form = [[RSEColourForm alloc] initWithColour:box.colour opacity:v.currentOpacity cover:NO];
    form.opacity.integerValue = 65;
    [form slide:form.opacity];
    apply = v.colourCommit;
    if (!apply(form) || v.history.count != history+1 || v.marks[2] != mask ||
        v.picks[0] != v.marks[1] || v.picks[1] != v.marks[0] ||
        rseMarkOpacity(v.picks[0]) != 65 || rseMarkOpacity(v.picks[1]) != 65 ||
        v.picks[0].colour != high.colour || v.picks[1].colour != box.colour || apply(form)) return 636;
    [v invoke:RSEUndo];
    if (![v.picks isEqualToArray:@[high,box]] || v.history.count != history ||
        v.undone.count != 1 || apply(form)) return 637;
    [v invoke:RSERedo];
    if (v.picks.count != 2 || v.currentOpacity != 65 || v.history.count != history+1) return 638;
    [v invoke:RSEUndo];
    [form reset:nil];
    form.hex.stringValue = @"#00ff00";
    [form controlTextDidChange:nil];
    apply = v.colourCommit;
    if (!apply(form) || v.undone.count || v.history.count != history+1 ||
        rseMarkOpacity(v.picks[0]) != 35 || rseMarkOpacity(v.picks[1]) != 50 ||
        rseColourRGB(v.picks[0].colour) != 0xff00 || rseColourRGB(v.picks[1].colour) != 0xff00) return 639;
    apply = v.colourCommit;
    if (!apply(form) || v.history.count != history+1) return 640;
    v.picks = @[v.picks[0]];
    if (apply(form)) return 641;
    v.picks = @[mask];
    if (v.allowsCustomColour) return 642;
    v.picks = nil;
    [v invoke:RSEPen];
    apply = v.colourCommit;
    v.working = YES;
    if (apply(form)) return 643;
    v.working = NO;
    [v invoke:RSEArrow];
    if (apply(form)) return 644;
    apply = v.colourCommit;
    v.selection = v.full;
    if (apply(form)) return 645;
    apply = v.colourCommit;
    v.source = encoded;
    if (apply(form)) return 646;

    // On transparent PNGs, opacity must be applied once to premultiplied
    // output and a solid mask must still create fully opaque pixels.
    CGContextRef ctx = rseBitmap(128,96);
    if (!ctx) return 647;
    CGContextClearRect(ctx,CGRectMake(0,0,128,96));
    id clear = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    CGContextRelease(ctx);
    if (!clear) return 648;
    RSEMark *invisible = [high copy];
    invisible.opacity = @0;
    pixels = rseWatermarkPixels(clear,CGRectMake(0,0,128,96),@[mask,box,invisible],nil);
    if (pixels.length != 128*96*4 || !rseEffectPixel(pixels,45,40,0,0,0)) return 649;
    const uint8_t *rgba = pixels.bytes, *p = rgba+(40*128+30)*4;
    if (abs(p[0]-128)>2 || p[1] || p[2] || abs(p[3]-128)>2 || rgba[(40*128+85)*4+3]) return 650;
    return 0;
}

static int rseSmokePresets(id source) {
    char directory[] = "/private/tmp/eaclip-presets-XXXXXX";
    if (!mkdtemp(directory)) return 1150;
    const char *name = "RustShotToolPresets.json";
    NSString *path = [NSString stringWithUTF8String:directory];
    int dir = open(directory,O_RDONLY|O_DIRECTORY|O_NOFOLLOW|O_CLOEXEC);
    @try {
        if (dir < 0 || mkdirat(dir,"profile",0700)) return 1151;
        NSString *root = [path stringByAppendingPathComponent:@"profile"];
        int profile = openat(dir,"profile",O_RDONLY|O_DIRECTORY|O_NOFOLLOW|O_CLOEXEC);
        if (profile < 0) return 1152;
        @try {
            RSEToolPresets *styles = rsepLoad(root,profile);
            if (!styles.storage || styles.styles.count || styles.dirty) return 1153;
            RSECanvas *(^canvas)(RSEToolPresets *) = ^RSECanvas *(RSEToolPresets *p) {
                RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
                v.source = source;
                v.toolPresets = p;
                [v configure];
                return v;
            };
            RSEToolPresets *shared = [RSEToolPresets new];
            RSECanvas *other = canvas(shared);
            [other invoke:RSEEdit];
            [other rememberParameters:@{@"rgb":@0x112233,@"opacity":@0}];
            [other invoke:RSECover];
            if (other.currentOpacity != 100 || rseColourRGB(other.sample) != 0x112233 ||
                other.pendingParameters[@"opacity"]) return 1186;
            [other invoke:RSEPen];
            if (other.currentOpacity != 100 || [shared style:RSEPen][@"opacity"]) return 1187;
            [other invoke:RSEText];
            [shared remember:RSEText changes:@{@"rgb":@0x123456,@"opacity":@72,@"font":@29}];
            [other syncToolStyle];
            RSEMark *glyph = rseEffectFixture(RSEText,CGPointMake(50,50),CGPointMake(50,50));
            [other applyInkToMark:glyph];
            if (rseColourRGB(glyph.colour) != 0x123456 || glyph.opacity.integerValue != 72 ||
                glyph.fontSize != 29) return 1188;
            RSECanvas *v = canvas(styles);
            [v invoke:RSEColour];
            [v invoke:RSEWeight];
            [v chooseArrow:[v.arrowMenu itemWithTag:RSEAFilledDouble]];
            [v chooseArrow:[v.arrowMenu itemWithTag:RSEADashed]];
            if (v.colourIndex != 1 || v.weight != 8 || v.arrowKind != RSEAFilledDouble || !v.dashed)
                return 1154;
            [v invoke:RSEBox];
            if (v.colourIndex || v.weight != 4 || v.sample || v.currentOpacity != 100) return 1155;
            RSEColourForm *form = [[RSEColourForm alloc] initWithColour:NSColor.blackColor opacity:100 cover:NO];
            form.hex.stringValue = @"#ff0000";
            [form controlTextDidChange:nil];
            form.opacity.integerValue = 50;
            [form slide:form.opacity];
            if (![v applyColour:form]) return 1156;
            [v chooseFigure:[v.figureMenu itemWithTag:RSEFilled]];
            [v invoke:RSEHighlight];
            if (v.currentOpacity != 100 || rseColourRGB(v.sample) != 0xffd43b ||
                v.multiplyState != NSControlStateValueOn) return 1157;
            [v invoke:RSEBox];
            if (!v.figureFilled || v.currentOpacity != 50 || rseColourRGB(v.sample) != 0xff0000) return 1158;
            RSEMark *box = rseEffectFixture(RSEBox,CGPointMake(12,14),CGPointMake(90,74));
            [v applyInkToMark:box];
            [v beginMark:box shift:NO];
            [v dragMarkTo:CGPointMake(90,74) shift:NO];
            [v commit:box];
            NSDictionary *before = styles.styles.copy;
            [v invoke:RSEEdit];
            v.picks = @[box];
            [v invoke:RSEColour];
            [v invoke:RSEWeight];
            [v invoke:RSEUndo];
            [v invoke:RSERedo];
            if (v.picked == box || !v.picked || ![before isEqual:styles.styles]) return 1159;
            [v invoke:RSEText];
            RSEMark *seed = rseEffectFixture(RSEText,CGPointMake(120,40),CGPointMake(120,40));
            seed.weight = v.weight;
            [v applyInkToMark:seed];
            RSETextForm *label = [v textFormFor:seed replacing:NO];
            label.input.string = @"PRIVATE-LABEL";
            label.italic.state = NSControlStateValueOn;
            label.sizeSlider.doubleValue = 31;
            label.background.toggle.state = NSControlStateValueOn;
            label.alignment.selectedSegment = 1;
            [label refreshDraft:nil];
            if ([label result:NSModalResponseCancel] || [styles style:RSEText]) return 1160;
            RSEMark *text = [label result:NSModalResponseOK];
            if (!text || text.fontSize != 31) return 1161;
            [v applyText:text replacing:nil];
            if (v.marks.count != 2) return 1162;
            [v rememberNewText:text seed:seed];
            [v invoke:RSEEdit];
            v.picks = @[v.marks.lastObject];
            RSEMark *changed = [v.picked copy];
            changed.fontSize = 25;
            [v applyText:changed replacing:v.picked];
            if (v.picked.fontSize != 25 || [[styles style:RSEText][@"font"] integerValue] != 31) return 1163;
            [v invoke:RSEFillBrush];
            [v adjustEraser:1];
            [v invoke:RSELens];
            [v chooseLevel:[v.effectMenu itemWithTag:4]];
            [v invoke:RSEPicker];
            v.sample = v.pickedInk = rseRGBColour(0x012345);
            [v invoke:RSEPen];
            [v invoke:RSEWeight];
            [v syncToolStyle];
            if (rseColourRGB(v.sample) != 0x012345 || !styles.dirty) return 1164;
            [styles remember:RSEPen changes:@{@"smooth":@0}];
            [styles remember:RSEPolyline changes:@{@"smooth":@1}];
            [styles remember:RSEHighlight changes:@{@"blend":@(RSEBlendAlpha),@"opacity":@52,@"stroke":@1}];
            [styles remember:RSENumber changes:@{@"regular":@1}];
            [styles remember:RSEHighlightBox changes:@{@"opacity":@71}];
            struct stat info;
            if (!fstatat(profile,name,&info,AT_SYMLINK_NOFOLLOW) || errno != ENOENT) return 1165;
            [v windowWillClose:nil];
            dispatch_sync(rsepQueue(),^{});
            id token = nil;
            NSData *bytes = rseReadToolFile(root,profile,&token);
            NSString *json = [[NSString alloc] initWithData:bytes encoding:NSUTF8StringEncoding];
            if (!token || !json.length || [json containsString:@"PRIVATE"] || [json containsString:path] ||
                [json containsString:@"74565"] || ![rsepDecode(bytes) isEqual:styles.styles]) return 1166;
            RSEToolPresets *again = rsepLoad(root,profile);
            RSECanvas *next = canvas(again);
            if ([next smoothDefault:RSEPen] || ![next smoothDefault:RSEPolyline]) return 2421;
            if (rseBlendMode([again style:RSEHighlight]) != RSEBlendAlpha ||
                [[again style:RSEHighlight][@"opacity"] integerValue] != 52 ||
                rseBlendMode([again style:RSEHighlightBox]) != RSEBlendMultiply ||
                [[again style:RSEHighlightBox][@"opacity"] integerValue] != 71) return 3001;
            if ([[again style:RSEHighlight][@"stroke"] integerValue] != RSEStrokeLine ||
                ![[again style:RSENumber][@"regular"] boolValue]) return 3100;
            if (next.colourIndex != 1 || next.weight != 8 || !next.dashed ||
                next.arrowKind != RSEAFilledDouble || again.dirty) return 1167;
            [next invoke:RSEBox];
            RSEMark *restored = rseEffectFixture(RSEBox,CGPointMake(12,14),CGPointMake(90,74));
            [next applyInkToMark:restored];
            [next beginMark:restored shift:NO];
            [next dragMarkTo:CGPointMake(90,74) shift:NO];
            [next commit:restored];
            NSData *output = rseWatermarkPixels(source,CGRectMake(0,0,128,96),next.marks,nil);
            if (!restored.filled || !rseEffectPixel(output,36,30,255,128,128)) return 1168;
            [next invoke:RSECover];
            if (next.currentOpacity != 100 || next.sample) return 1169;
            [next invoke:RSEText];
            RSEMark *fresh = [RSEMark new];
            fresh.tool = RSEText;
            [next applyInkToMark:fresh];
            if (fresh.label || fresh.fontSize != 31 || !fresh.italic ||
                fresh.alignment != NSTextAlignmentCenter || !fresh.decoration.background) return 1170;
            [next invoke:RSEPen];
            if (next.weight != 8 || next.sample) return 1171;
            [next invoke:RSEFillBrush];
            if (next.fillSize != 17 || next.pixelSize != 16) return 1172;
            [next invoke:RSELens];
            if ([next levelFor:RSELens] != 4 || again.dirty) return 1173;
            [next invoke:RSEText];
            [next invoke:RSEWeight];
            [again flush];
            dispatch_sync(rsepQueue(),^{});
            if ([[rsepLoad(root,profile) style:RSEText][@"weight"] integerValue] != 2 ||
                [again style:RSEText][@"font"]) return 1174;

            for (NSDictionary *bad in @[@{@"box":@{@"weight":@0}},@{@"cover":@{@"opacity":@0}},
                    @{@"arrow":@{@"weight":@100}},@{@"arrow":@{@"rgb":@(-1)}},
                    @{@"pen":@{@"opacity":@YES}},@{@"text":@{@"font":@8.5}},
                    @{@"pen":@{@"smooth":@2}},@{@"arrow":@{@"smooth":@1}},
                    @{@"highlighter":@{@"blend":@3}},@{@"pen":@{@"blend":@1}},
                    @{@"highlighter":@{@"stroke":@2}},@{@"highlighterRect":@{@"stroke":@1}},
                    @{@"serial":@{@"family":@"file:///private/name"}},@{@"serial":@{@"italic":@1}},
                    @{@"serial":@{@"regular":@2}},@{@"serial":@{@"label":@"private"}},
                    @{@"text":@{@"label":@"PRIVATE"}},@{@"triangle":@{@"path":path}},
                    @{@"arrow":@{@"arrow":@(RSEADart),@"dashed":@1}}]) {
                NSData *invalid = [NSJSONSerialization dataWithJSONObject:@{@"version":@1,@"tools":bad}
                    options:0 error:NULL];
                if (!invalid || rsepDecode(invalid)) return 1175;
            }
            if (fchmodat(profile,name,0400,0)) return 1176;
            RSEToolPresets *readOnly = rsepLoad(root,profile);
            if (readOnly.storage || ![readOnly.styles isEqual:again.styles]) return 1177;
            if (unlinkat(profile,name,0)) return 1178;
            NSData *broken = [@"{\"broken\":true}" dataUsingEncoding:NSUTF8StringEncoding];
            int fd = openat(profile,name,O_CREAT|O_WRONLY|O_EXCL|O_NOFOLLOW|O_CLOEXEC,0600);
            if (fd < 0) return 1179;
            ssize_t n = write(fd,broken.bytes,broken.length);
            close(fd);
            RSEToolPresets *invalid = rsepLoad(root,profile);
            if (n != broken.length || invalid.storage || invalid.styles.count) return 1180;
            [invalid remember:RSEArrow changes:@{@"weight":@2}];
            [invalid flush];
            [again remember:RSEArrow changes:@{@"weight":@0}];
            [again flush];
            dispatch_sync(rsepQueue(),^{});
            if (![rseReadToolFile(root,profile,&token) isEqual:broken] ||
                ![invalid style:RSEArrow]) return 1181;
            if (renameat(profile,name,profile,"original") || symlinkat("original",profile,name) ||
                rsepLoad(root,profile).storage || rseReadToolFile(root,profile,&token)) return 1182;
            if (unlinkat(profile,name,0)) return 1183;
            RSEToolPresets *moved = rsepLoad(root,profile);
            if (!moved.storage || renameat(dir,"profile",dir,"old") || mkdirat(dir,"profile",0700)) return 1184;
            [moved remember:RSEArrow changes:@{@"weight":@2}];
            [moved flush];
            dispatch_sync(rsepQueue(),^{});
            if (!fstatat(profile,name,&info,AT_SYMLINK_NOFOLLOW) || errno != ENOENT ||
                !fstatat(dir,"profile/RustShotToolPresets.json",&info,AT_SYMLINK_NOFOLLOW) || errno != ENOENT)
                return 1185;
        } @finally {
            unlinkat(profile,name,0);
            unlinkat(profile,"original",0);
            close(profile);
        }
        puts("Per-tool annotation presets, safe storage and isolated edits passed.");
        return 0;
    } @finally {
        if (dir >= 0) {
            unlinkat(dir,"profile",AT_REMOVEDIR);
            unlinkat(dir,"old",AT_REMOVEDIR);
            close(dir);
        }
        rmdir(directory);
    }
}

static int rseSmokeFinish(id source) {
    int frameEdges = rsfSmokeEdges();
    if (frameEdges) return frameEdges;
    int looks = rsfSmokeLooks();
    if (looks) return looks;
    RSECanvas *view = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,480,360)];
    view.source = source;
    [view configure];
    if (rsfEnabled(view.finishStyle) || !rseSmokeToolbarFit(view)) return 540;
    RSFStyle plain = rustshot_finish_preset(0), framed = rustshot_finish_preset(4);
    [view commitFinish:plain];
    if (view.history.count || rsfCompose(source,plain) != source) return 541;
    [view commitFinish:framed];
    [view commitFinish:framed];
    if (view.history.count != 1 || !rsfEqual(view.finishStyle,framed)) return 542;
    [view invoke:RSEUndo];
    if (rsfEnabled(view.finishStyle) || view.history.count || view.undone.count != 1) return 543;
    [view invoke:RSERedo];
    if (!rsfEqual(view.finishStyle,framed) || view.undone.count) return 544;

    // A nonzero origin and an asymmetric cover catch flipped or shifted frames.
    CGRect crop = CGRectMake(40,30,128,96);
    CGImageRef original = (__bridge CGImageRef)source;
    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(54,42),CGPointMake(86,62));
    RSWatermark *stamp = rswMake(@"ABC",nil,0x0044aa,14,80,0,4,RSWTile);
    id basePixels = rseRenderSelection(original,crop,@[cover],nil,stamp);
    id expected = rsfCompose(basePixels,framed);
    NSData *plainData = rseFinishPixels(basePixels), *styled = rseFinishPixels(expected);
    if (!stamp || !expected || !plainData || !styled ||
        [plainData isEqual:rseFinishPixels(rseRenderSelection(original,crop,@[cover],nil,nil))]) return 545;
    CGImageRef rendered = (__bridge CGImageRef)expected;
    NSUInteger w = CGImageGetWidth(rendered), h = CGImageGetHeight(rendered);
    if (w<=128 || h<=96 || w-128 != h-96 || (w-128)%2 || styled.length != w*h*4) return 546;
    NSUInteger pad = (w-128)/2;
    const uint8_t *p = styled.bytes, *masked = p+((pad+20)*w+pad+24)*4;
    if (masked[0] || masked[1] || masked[2] || masked[3]!=255 ||
        p[3] || !p[((pad-3)*w+pad+60)*4+3] || p[((pad-3)*w+pad+60)*4+3]==255) return 547;
    for (NSNumber *tool in @[@(RSESave),@(RSEQuickSave),@(RSECopyAndSave),@(RSECopyAndPin),@(RSESaveAndPin),
                             @(RSECopySaveAndPin),@(RSECopy),@(RSEPin),@(RSEApplyPin),
                             @(RSERecognize),@(RSECode),@(RSETable)]) {
        BOOL analyze = tool.integerValue==RSERecognize || tool.integerValue==RSECode || tool.integerValue==RSETable;
        id result = rseFinalPixels(original,crop,@[cover],nil,stamp,framed,tool.integerValue);
        if (![rseFinishPixels(result) isEqual:(analyze ? plainData : styled)]) return 548;
    }
    id decoded = rseDecode(rseEncode(expected));
    NSData *roundTrip = rseFinishPixels(decoded);
    if (roundTrip.length != styled.length ||
        memcmp((const uint8_t *)roundTrip.bytes+((pad+20)*w+pad+24)*4,masked,4)) return 549;
    [view invoke:RSERegions];
    [view stepShape:RSAddArea value:NSMakeRect(10,20,48,40)];
    [view stepShape:RSAddArea value:NSMakeRect(90,20,48,40)];
    [view stepShape:RSRemoveArea value:NSMakeRect(24,34,12,10)];
    if (![view finishShape] || view.shape.info.outputWidth != 96 || view.shape.info.outputHeight != 40) return 550;
    id packed = rseFinalPixels(original,view.selection,@[],view.shape,stamp,framed,RSECopy);
    NSData *regions = rseFinishPixels(packed);
    if (regions.length != (96+pad*2)*(40+pad*2)*4) return 551;
    const uint8_t *row = (const uint8_t *)regions.bytes+((pad+18)*(96+pad*2)+pad)*4;
    if (row[18*4+3] || row[40*4+3]!=255 || row[64*4+3]!=255) return 552;

    RSFFinishPanel *panel = [[RSFFinishPanel alloc] initWithHeight:310 initial:framed];
    @try {
        if (!panel || panel.window.visible || panel.presets.indexOfSelectedItem != 4 ||
            NSHeight(panel.preview.frame)<40 || !NSContainsRect(panel.window.contentView.bounds,panel.preview.frame))
            return 553;
        [panel showPreview:expected];
        if (!panel.apply.enabled || panel.preview.image.size.width != w || panel.preview.image.size.height != h)
            return 554;
        panel.detail.state = NSControlStateValueOn;
        [panel toggleDetail:panel.detail];
        if (!panel.preview.detail) return 555;
        [panel showPreview:nil];
        if (panel.apply.enabled || panel.preview.image) return 556;
        [panel discardPreview];
        [panel showPreview:expected];
        if (panel.preview.image || !rsfEqual(view.finishStyle,framed)) return 557;
    } @finally { [panel close]; }
    return 0;
}

static int rseSmokeErasers(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    v.source = source;
    [v configure];
    CGRect crop = CGRectMake(32,24,128,96);
    v.selection = crop;
    RSEMark *box = rseEffectFixture(RSEBox,CGPointMake(40,32),CGPointMake(100,84));
    box.offset = CGPointMake(8,4);
    box.filled = YES;
    [v commit:box];
    [v layoutSubtreeIfNeeded];
    NSButton *pixel = (NSButton *)[v.bar viewWithTag:RSEPixelEraser];
    NSButton *whole = (NSButton *)[v.bar viewWithTag:RSEEraser];
    if (!pixel.enabled || pixel.hidden || !whole.enabled || !whole.hidden ||
        !NSContainsRect(v.bar.bounds,pixel.frame)) return 360;
    [v press:pixel];
    if (!v.eraseTracking || v.eraseSize != 16) return 361;
    [v invoke:RSEWeight];
    if (v.eraseSize != 24 || v.weight != 4) return 362;
    [v adjustEraser:100];
    if (v.eraseSize != 80) return 363;
    [v adjustEraser:-100];
    if (v.eraseSize != 4) return 364;
    [v adjustEraser:12];

    CGPoint a = CGPointMake(64,44), b = CGPointMake(64,80), mid = CGPointMake(64,60);
    [v beginErase:a];
    [v eraseTo:b];
    if (!v.eraseJob.preview.firstObject.cut || box.cut || v.marks[0] != box ||
        v.history.count != 1 || !v.editingDrag) return 365;
    [v invoke:RSECancel];
    if (v.eraseJob || v.editingDrag || v.history.count != 1 || v.marks[0] != box) return 366;
    [v beginErase:a];
    [v eraseTo:b]; // no intermediate events: the swept segment still cuts the center
    [v finishErase:YES];
    RSEMark *partial = v.marks[0];
    NSData *out = rseWatermarkPixels(source,crop,v.marks,nil);
    if (v.history.count != 2 || partial.cut.depth != 1 || !rseHit(box,mid,0) || rseHit(partial,mid,0) ||
        !rseEffectPixel(out,32,36,255,255,255) || !rseEffectPixel(out,18,36,0,0,0)) return 367;
    id rendered = rseRenderSelection((__bridge CGImageRef)source,crop,v.marks,nil,nil);
    id decoded = rseDecode(rseEncode(rendered));
    // ImageIO may return a different stride or component order. Convert back
    // into the canvas's known RGBA layout before comparing exported pixels.
    if (!decoded) return 368;
    id rgba = rseComposite((__bridge CGImageRef)decoded,CGRectMake(0,0,128,96),@[],nil);
    if (!rgba) return 368;
    NSData *png = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider((__bridge CGImageRef)rgba)));
    if (!rseEffectPixel(png,32,36,255,255,255) || !rseEffectPixel(png,18,36,0,0,0)) return 368;
    [v invoke:RSEUndo];
    if (v.marks[0] != box || !rseEffectPixel(rseWatermarkPixels(source,crop,v.marks,nil),32,36,0,0,0))
        return 369;
    [v invoke:RSERedo];
    if (v.marks[0] != partial || ![out isEqual:rseWatermarkPixels(source,crop,v.marks,nil)]) return 370;
    [v beginErase:CGPointMake(52,60)];
    [v eraseTo:CGPointMake(98,60)];
    [v finishErase:YES];
    NSData *cross = rseWatermarkPixels(source,crop,v.marks,nil);
    if (v.marks[0].cut.depth != 2 || !rseEffectPixel(cross,32,36,255,255,255) ||
        !rseEffectPixel(cross,54,36,255,255,255)) return 371;
    [v invoke:RSEUndo];

    // Copies, ordinary movement, nonuniform resizing and rotating a line all
    // move the cut with the annotation. A new mark can paint over the gap.
    [v invoke:RSEEdit];
    if (v.eraseTracking) return 372;
    v.picks = @[partial];
    [v editObjects:RSEObjectCopy];
    [v editObjects:RSEObjectPaste];
    RSEMark *copy = v.picked;
    if (!copy || copy == partial || !rseHit(copy,mid,0) || rseHit(copy,CGPointMake(76,72),0)) return 373;
    RSEMark *wide = rseResize(@[copy],RSEGripE,CGPointMake(30,0),crop,NO).firstObject;
    if (!wide || !rseCutAt(wide,CGPointMake(94,72)) || rseCutAt(wide,CGPointMake(98,72))) return 374;
    NSData *scaled = rseWatermarkPixels(source,crop,@[wide],nil);
    if (!rseEffectPixel(scaled,52,48,255,255,255) || !rseEffectPixel(scaled,68,48,0,0,0)) return 375;
    RSEMark *newLine = rseEffectFixture(RSELine,CGPointMake(50,60),CGPointMake(110,60));
    newLine.weight = 4;
    if (!rseEffectPixel(rseWatermarkPixels(source,crop,@[partial,newLine],nil),32,36,0,0,0)) return 376;
    RSEEraseJob *cut = [[RSEEraseJob alloc] initWithMarks:@[newLine] crop:crop shape:nil diameter:12 local:YES];
    [cut extend:CGPointMake(80,60)];
    if (!cut.preview) return 377;
    RSEMark *vertical = rseChangeEndpoint(cut.preview.firstObject,NO,CGPointMake(50,116));
    if (!vertical || rseHit(vertical,CGPointMake(50,88),0) || !rseHit(vertical,CGPointMake(50,74),0)) return 378;

    [v invoke:RSEUndo];
    [v chooseDrawingTool:[[v drawingMenuForSlot:@(RSEPixelEraser)] itemWithTag:RSEEraser]];
    [v layoutSubtreeIfNeeded];
    if (whole.hidden || !pixel.hidden || !NSContainsRect(v.bar.bounds,whole.frame) ||
        v.eraseSize != 48 || v.marks.count != 1) return 379;
    [v adjustEraser:-100];
    if (v.eraseSize != 12) return 380;
    [v beginErase:mid]; // the 12-pixel dab lies entirely in a 16-pixel cut
    [v finishErase:YES];
    if (v.marks.firstObject != partial || v.history.count != 2) return 381;
    RSEMark *oval = rseEffectFixture(RSEOval,CGPointMake(116,40),CGPointMake(148,80));
    [v commit:oval];
    [v beginErase:CGPointMake(132,60)]; // hollow interior
    [v finishErase:YES];
    if (v.marks.count != 2 || v.history.count != 3) return 382;
    [v beginErase:CGPointMake(36,60)];
    [v eraseTo:CGPointMake(154,60)];
    if (!v.eraseJob.preview || v.eraseJob.preview.count || v.marks.count != 2) return 383;
    [v finishErase:YES];
    if (v.marks.count || v.history.count != 4) return 384;
    [v invoke:RSEUndo];
    if (v.marks.count != 2 || v.marks[0] != partial || v.marks[1] != oval) return 385;
    [v invoke:RSERedo];
    if (v.marks.count) return 386;
    CGContextRef cursor = rseBitmap(128,96);
    if (!cursor) return 387;
    CGContextClearRect(cursor,CGRectMake(0,0,128,96));
    v.erasePointer = CGPointMake(64,48);
    [v drawEraserCursor:cursor];
    CGContextFlush(cursor);
    const uint8_t *dots = CGBitmapContextGetData(cursor);
    BOOL ring = dots[(128*48+70)*4+3] && !dots[(128*48+64)*4+3];
    CGContextRelease(cursor);
    if (!ring) return 387;
    return 0;
}

// Exercise the real change-count and item logic without opening a pasteboard.
@interface RSEFindBoardProbe : NSObject
@property NSInteger changeCount;
@property(copy) NSString *value;
@property BOOL reject;
@end
@implementation RSEFindBoardProbe
- (NSInteger)clearContents {
    _value = nil;
    return ++_changeCount;
}
- (BOOL)writeObjects:(NSArray<NSPasteboardItem *> *)items {
    if (_reject || items.count != 1) return NO;
    self.value = [items.firstObject stringForType:NSPasteboardTypeString];
    return self.value != nil;
}
@end

static int rseSmokeFindCopy(RSEFindPass *pass, id pixels, NSString *text) {
    RSEFindBoardProbe *probe = [RSEFindBoardProbe new];
    NSPasteboard *board = (NSPasteboard *)(id)probe;
    probe.changeCount = 7;
    probe.value = @"newer copy";
    RSEFindForm *form = [[RSEFindForm alloc] initWithFrame:NSMakeRect(0,0,620,300) pass:pass pixels:pixels
        reading:rsDirectReadingFixture() text:text plan:[NSMutableData dataWithLength:text.length]];
    RSERecognitionCopy *copy = form.publisher;
    NSButton *button = (NSButton *)[form viewWithTag:RSEFindCopy];
    if (!copy || button.target != copy || button.action != @selector(publish:) ||
        form.body.joinButton.target != copy || form.body.joinButton.action != button.action) return 732;
    RSERecognitionCopy *joined = [RSERecognitionCopy new];
    joined.pass = pass;
    joined.field = form.body;
    form.body.selectedRange = NSMakeRange(9,5);
    RSEFindBoardProbe *selected = [RSEFindBoardProbe new];
    if (![joined publishTo:(NSPasteboard *)(id)selected expected:0 paragraphs:YES] ||
        ![selected.value isEqual:@"Bravo"]) return 736;
    form.body.string = @"edited\n识别文字";
    [form.body didChangeText];
    if ([copy publishTo:board expected:6 paragraphs:NO] || [copy publishTo:board expected:7 paragraphs:YES] ||
        copy.published || ![probe.value isEqual:@"newer copy"] || probe.changeCount != 7) return 733;
    probe.reject = YES;
    if ([copy publishTo:board expected:7 paragraphs:NO] || copy.published || !form.status.stringValue.length ||
        ![form.body.string isEqual:@"edited\n识别文字"] || probe.changeCount != 8) return 734;
    probe.reject = NO;
    if (![copy publishTo:board expected:8 paragraphs:NO] || !copy.published ||
        ![probe.value isEqual:form.body.string] || [copy publishTo:board expected:9 paragraphs:NO] ||
        probe.changeCount != 9) return 735;
    [form discard];
    return 0;
}

#import "macos_editor_ocr_filter_smoke.h"
#import "macos_editor_find_marks_smoke.h"

// Synthetic measured ranges cover the whole path after Vision. No screen,
// pasteboard, external image, permission prompt, or visible window.
static int rseSmokeFind(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    v.source = source;
    [v configure];
    CGRect crop = CGRectMake(32,24,128,96);
    v.selection = crop;
    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(52,48),CGPointMake(58,62));
    [v commit:cover];
    // The original image is white. The preview must use the same masked,
    // undecorated crop as recognition even if export adds an outer shadow.
    id pixels = rseFinalPixels((__bridge CGImageRef)source,crop,v.marks,nil,nil,rustshot_finish_preset(4),RSERecognize);
    if (!pixels || CGImageGetWidth((__bridge CGImageRef)pixels) != 128) return 710;
    NSData *before = rseWatermarkPixels(source,crop,v.marks,nil);
    NSString *text = @"Alpha 🎨\nBravo beta";
    RSEFindPass *pass = [[RSEFindPass alloc] initWithCanvas:v];
    pass.render = pixels;
    int copyResult = rseSmokeFindCopy(pass,pixels,text);
    if (copyResult) return copyResult;
    RSEFindForm *form = [[RSEFindForm alloc] initWithFrame:NSMakeRect(0,0,620,300)
        pass:pass pixels:pixels reading:rsDirectReadingFixture() text:text plan:[NSMutableData dataWithLength:text.length]];
    if (!pass.current || form.highlight.enabled || !form.body.joinButton ||
        !NSContainsRect(form.bounds,form.overview.frame) ||
        NSIntersectsRect(form.highlight.frame,form.body.joinButton.frame)) return 711;
    form.search.stringValue = @"a";
    [form refreshQuery];
    if (form.image.hits.count != 3 || form.highlights.count != 3 || !form.highlight.enabled ||
        !form.nextHit.enabled || !form.previous.enabled || !NSEqualRanges(form.body.selectedRange,NSMakeRange(4,1)))
        return 712;
    [form step:form.previous];
    if (form.image.index != 2 || !NSEqualRanges(form.body.selectedRange,NSMakeRange(18,1))) return 713;
    if (![form performKeyEquivalent:rseSmokeDigit(@"g",NSEventModifierFlagCommand,NO)] ||
        form.image.index != 0) return 714;
    [form step:form.nextHit];
    if (form.image.index != 1 || !NSEqualRanges(form.body.selectedRange,NSMakeRange(11,1))) return 715;
    form.search.stringValue = @"🎨";
    if ([form confirmHighlights] || [form applyHighlights]) return 716; // field changed ahead of notification
    [form refreshQuery];
    if (form.image.hits.count != 1 || !NSEqualRanges(form.body.selectedRange,NSMakeRange(6,2)) ||
        form.nextHit.enabled || CGRectIsEmpty(form.image.focus)) return 717;
    [form fit:nil];
    form.image.frame = NSMakeRect(0,0,128,96);
    if (!NSEqualRects(form.image.imageFrame,form.image.bounds)) return 718;
    CGContextRef ctx = rseBitmap(128,96);
    if (!ctx) return 719;
    BOOL preview = NO;
    [NSGraphicsContext saveGraphicsState];
    @try {
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:NO];
        [form.image drawRect:form.image.bounds];
        CGContextFlush(ctx);
        const uint8_t *p = CGBitmapContextGetData(ctx);
        // Active match is on the first line. A flipped hit or an unmasked
        // preview fails one of these checks. Preview does not change history.
        preview = p[4*(30*128+23)] < 5 && p[4*(30*128+60)+2] < 220 && p[4*(66*128+60)+2] > 250;
    } @finally { [NSGraphicsContext restoreGraphicsState]; CGContextRelease(ctx); }
    if (!preview || v.history.count != 1 || v.marks.count != 1) return 720;
    form.body.string = @"changed";
    [form refreshQuery];
    if (form.highlight.enabled || form.image.hits || [form confirmHighlights] || [form applyHighlights]) return 721;
    form.body.string = text;
    form.search.stringValue = @"bravo";
    [form refreshQuery];
    if (form.image.hits.count || form.highlight.enabled) return 722;
    form.search.stringValue = @"a";
    [form refreshQuery];
    if (rseFindMarks(form.image.hits.boxes,crop,2) ||
        rseFindMarks(@[[NSValue valueWithRect:NSMakeRect(.9,.1,.2,.1)]],crop,256)) return 723;
    NSArray *joined = rseFindMarks(@[[NSValue valueWithRect:NSMakeRect(.125,.5,.125,.125)],
                                    [NSValue valueWithRect:NSMakeRect(.25,.5,.125,.125)]],crop,1);
    if (joined.count != 1 || !CGRectEqualToRect(rseFrame(joined.firstObject),CGRectMake(48,60,32,12))) return 731;
    if (![form confirmHighlights]) return 737;
    v.selection = CGRectOffset(crop,1,0);
    RSEFindBoardProbe *probe = [RSEFindBoardProbe new];
    if ([form applyHighlights] || [form.publisher publishTo:(NSPasteboard *)(id)probe expected:0 paragraphs:NO] ||
        probe.changeCount || form.publisher.published) return 724;
    v.selection = crop;
    if (![form applyHighlights] || [form applyHighlights] || v.marks.count != 4 ||
        v.history.count != 2 || v.marks.lastObject != cover || v.marks.firstObject.tool != RSEHighlightBox)
        return 725;
    NSData *after = rseWatermarkPixels(source,crop,v.marks,nil);
    if (!rseEffectPixel(after,23,30,0,0,0) || !rseEffectPixel(after,32,30,255,241,153) ||
        !rseEffectPixel(after,23,70,255,241,153) || !rseEffectPixel(after,56,70,255,241,153) ||
        !rseEffectPixel(after,56,30,255,255,255)) return 726;
    [v invoke:RSEUndo];
    if (![before isEqual:rseWatermarkPixels(source,crop,v.marks,nil)] ||
        pass.current || [form applyHighlights]) return 727; // same marks, newer revision
    [v invoke:RSERedo];
    if (![after isEqual:rseWatermarkPixels(source,crop,v.marks,nil)]) return 728;
    [form discard];
    if (form.reading || form.image.pixels || form.image.hits || form.body.string.length ||
        form.search.stringValue.length || form.highlights || form.pass) return 729;
    puts("Screenshot OCR find, navigation and undoable highlights passed.");
    int styles = rseSmokeFindStyles(v,pixels,before,text);
    if (styles) return styles;
    return rseSmokeOCRFilter();
}

// The CI sheet never opens a real window. Substitute only the two physical
// button presses, keeping all validation, painting and submission paths live.
@interface RSESmartSheetProbe : RSESmartSheet
@property BOOL clicked;
@end
@implementation RSESmartSheetProbe
- (BOOL)directClick:(RSESmartButton *)sender { return self.clicked || [super directClick:sender]; }
@end

static int rseSmokeSmartEffects(void) {
    CGRect crop = CGRectMake(32,24,128,96);
    CGContextRef bitmap = rseBitmap(192,144);
    if (!bitmap) return 4760;
    CGContextTranslateCTM(bitmap,0,144);
    CGContextScaleCTM(bitmap,1,-1);
    CGContextSetRGBFillColor(bitmap,1,1,1,1);
    CGContextFillRect(bitmap,CGRectMake(0,0,192,144));
    CGContextSetRGBFillColor(bitmap,0,0,0,1);
    CGContextFillRect(bitmap,CGRectMake(60,38,8,8));
    CGContextFillRect(bitmap,CGRectMake(108,98,8,8));
    id source = CFBridgingRelease(CGBitmapContextCreateImage(bitmap));
    CGContextClearRect(bitmap,CGRectMake(0,0,2,2)); // transparent even outside the crop
    id translucent = CFBridgingRelease(CGBitmapContextCreateImage(bitmap));
    CGContextRelease(bitmap);
    if (!source || !translucent) return 4761;
    NSData *before = rseCompositePixels(rseComposite((__bridge CGImageRef)source,crop,@[],nil),crop);
    if (!rseEffectPixel(before,32,18,0,0,0) || !rseEffectPixel(before,80,78,0,0,0)) return 4787;
    NSString *text = @"a@example.org，电话：138-0000-1234";
    NSValue *email = [NSValue valueWithRange:[text rangeOfString:@"a@example.org"]];
    NSValue *phone = [NSValue valueWithRange:[text rangeOfString:@"138-0000-1234"]];
    NSValue *first = [NSValue valueWithRect:NSMakeRect(.125,.75,.25,.125)];
    NSValue *last = [NSValue valueWithRect:NSMakeRect(.5,.125,.25,.125)];
    RSETool tools[] = {RSEMosaic,RSEBlur,RSELocalFill};
    for (int mode=0;mode<13;++mode) {
        RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
        v.overlay = YES;
        v.source = mode == 7 ? translucent : source;
        v.privateFlow = mode == 6;
        [v configure];
        v.selection = crop;
        if (mode == 8) v.marks = @[rseEffectFixture(RSECover,NSMakePoint(42,34),NSMakePoint(76,54))];
        RSESmartPass *pass = [v prepareSmart];
        if (!pass) return 4762;
        NSValue *second = mode == 9 ? first : mode == 12 ?
            [NSValue valueWithRect:NSMakeRect(.4140625,.75,.25,.125)] : mode == 10 ?
            [NSValue valueWithRect:NSMakeRect(.8125,.9375,.1875,.0625)] : last;
        RSPinReading *reading = rsSensitiveFixture(text,crop.size,@{email:first,phone:second});
        if (mode == 11) {
            NSString *sensitive = @"a@example.org，证件 11010519491231002X";
            NSValue *card = [NSValue valueWithRange:[sensitive rangeOfString:@"11010519491231002X"]];
            reading = rsSensitiveFixture(sensitive,crop.size,@{email:first,card:last});
        }
        if (pass.opacityCheck)
            pass.opacityCheck.knownOpaque = rseCheckOpaque(pass.opacityCheck) == RSEFillOK;
        if (![pass prepareReview:reading] || pass.covers.count != 2) return 4763;
        RSESmartSheetProbe *sheet = [[RSESmartSheetProbe alloc] initWithFrame:NSMakeRect(0,0,560,300) pass:pass];
        [sheet checkAll:nil];
        if (!sheet.apply.enabled || ![sheet.apply.keyEquivalent isEqual:@"\r"] ||
            sheet.apply.keyEquivalentModifierMask != NSEventModifierFlagCommand || pass.preview) return 4764;
        if (mode == 11) [sheet toggle:sheet.checks[1]]; // even an unchecked ID locks the session
        if ((mode >= 6 && mode <= 9) || mode == 11) {
            if (pass.offersEffects || sheet.effects.count || [pass previewEffect:RSEBlur] ||
                pass.selection.firstObject.tool != RSECover) return mode == 11 ? 4785 : 4765+mode-6;
            [v finishSmart:pass apply:NO message:nil];
            continue;
        }
        if (!pass.offersEffects || sheet.effects.count != 4 || [pass previewEffect:RSEBlurBrush]) return 4769;
        if (mode == 12) [sheet toggle:sheet.checks[1]]; // unchecked match in the fill ring
        NSUInteger index = mode >= 10 ? 2 : mode%3;
        RSESmartButton *button = sheet.effects[index+1];
        [sheet chooseEffect:button]; // A keyboard action cannot opt in.
        if (pass.preview || !button.enabled) return 4770;
        sheet.clicked = YES;
        [sheet chooseEffect:button];
        sheet.clicked = NO;
        if (mode >= 10) {
            if (pass.preview || ![sheet.apply.keyEquivalent isEqual:@"\r"] ||
                pass.selection.lastObject.tool != RSECover) return mode == 12 ? 4786 : 4771;
            [v finishSmart:pass apply:NO message:nil];
            continue;
        }
        RSESmartPreview *preview = pass.preview;
        if (!pass.previewCurrent || preview.marks.count != 2 || sheet.apply.keyEquivalent.length ||
            v.marks.count || v.history.count || preview.tool != tools[index]) return 4772;
        for (RSEMark *mark in preview.marks)
            if (!rseProtected(mark) || mark.tool != tools[index] || rseMarkOpacity(mark) != 100 ||
                (rseFilter(mark.tool) && !mark.mosaic)) return 4773;
        sheet.apply.pressedPreview = preview;
        sheet.clicked = YES;
        [sheet finish:sheet.apply]; // No visible preview yet.
        if (preview.confirmed || sheet.closing) return 4774;
        sheet.clicked = NO;
        sheet.image.frame = NSMakeRect(0,0,144,112);
        NSData *pixels = rseCompositePixels(preview.pixels,crop);
        if (pixels.length != before.length || [pixels isEqualToData:before]) return 4775;
        if (preview.tool == RSELocalFill && (!rseEffectPixel(pixels,32,18,255,255,255) ||
            !rseEffectPixel(pixels,80,78,255,255,255))) return 4788;
        CGContextRef ctx = rseBitmap(144,112);
        if (!ctx) return 4776;
        BOOL equal = YES;
        [NSGraphicsContext saveGraphicsState];
        @try {
            CGContextTranslateCTM(ctx,0,112);
            CGContextScaleCTM(ctx,1,-1);
            NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:YES];
            [sheet.image drawRect:sheet.image.bounds];
            CGContextFlush(ctx);
            const uint8_t *drawn = CGBitmapContextGetData(ctx), *expected = pixels.bytes;
            for (int i=0;i<4;++i)
                if (abs(drawn[(26*144+40)*4+i]-expected[(18*128+32)*4+i]) > 3) equal = NO;
        } @finally { [NSGraphicsContext restoreGraphicsState]; CGContextRelease(ctx); }
        if (!equal || sheet.image.shown != preview) return 4777;
        [sheet finish:sheet.apply]; // A key equivalent cannot confirm it either.
        if (preview.confirmed || sheet.closing) return 4778;
        if (mode == 3) {
            [sheet toggle:sheet.checks[1]];
            if (pass.preview || ![sheet.apply.keyEquivalent isEqual:@"\r"]) return 4779;
            sheet.apply.clicking = YES;
            [sheet finish:sheet.apply]; // Release from the old preview after it was replaced.
            sheet.apply.clicking = NO;
            if (sheet.closing || preview.confirmed) return 4789;
            [v finishSmart:pass apply:NO message:nil];
            continue;
        }
        if (mode != 4) {
            sheet.clicked = YES;
            [sheet finish:sheet.apply];
            if (!preview.confirmed || !sheet.closing) return 4780;
        }
        if (mode == 5) v.privateFlow = YES; // revoked after approval
        [v finishSmart:pass apply:YES message:nil];
        if (mode >= 4) {
            if (v.history.count || v.marks.count || v.working) return 4781;
            continue;
        }
        if (![v.marks isEqualToArray:preview.marks] || v.history.count != 1 ||
            !rseSensitivePin(v.marks,nil,NO,NO,crop,v.full) ||
            ![pixels isEqual:rseWatermarkPixels(source,crop,v.marks,nil)]) return 4782;
        [v invoke:RSEUndo];
        if (v.marks.count || v.history.count || ![before isEqualToData:rseCompositePixels(
            rseComposite((__bridge CGImageRef)v.source,crop,v.marks,nil),crop)]) return 4783;
        [v invoke:RSERedo];
        if (![pixels isEqual:rseWatermarkPixels(source,crop,v.marks,nil)]) return 4784;
    }
    puts("Smart redaction kept solid defaults and verified click-only mosaic, blur and local fill previews.");
    return 0;
}

static int rseSmokeSmart(id source) {
    int effects = rseSmokeSmartEffects();
    if (effects) return effects;
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    v.source = source;
    [v configure];
    CGRect crop = CGRectMake(32,24,128,96);
    v.selection = crop;
    RSEMark *old = rseEffectFixture(RSECover,CGPointMake(34,64),CGPointMake(42,72));
    [v commit:old];
    [v layoutSubtreeIfNeeded];
    NSButton *button = (NSButton *)[v.bar viewWithTag:RSESmart];
    if (!button.enabled || ![[v captureMoreMenu] itemWithTag:RSESmart].enabled) return 320;

    NSString *text = @"测试 🎨：a@example.org，电话：138-0000-1234，证件 11010519491231002X";
    NSMutableDictionary *boxes = [@{
        [NSValue valueWithRange:[text rangeOfString:@"a@example.org"]]:[NSValue valueWithRect:NSMakeRect(.125,.75,.25,.125)],
        [NSValue valueWithRange:[text rangeOfString:@"138-0000-1234"]]:[NSValue valueWithRect:NSMakeRect(.5,.125,.25,.125)]
    } mutableCopy];
    RSPinReading *partial = rsSensitiveFixture(text,crop.size,boxes);
    if (!partial.incomplete || partial.canReview) return 321;
    boxes[[NSValue valueWithRange:[text rangeOfString:@"11010519491231002X"]]] =
        [NSValue valueWithRect:NSMakeRect(.8125,.9375,.1875,.0625)];
    RSPinReading *reading = rsSensitiveFixture(text,crop.size,boxes);
    if (!reading.canReview || reading.matchCount != 3 || [reading kindAt:0] != 1 ||
        [reading kindAt:1] != 2 || [reading kindAt:2] != 3 || reading.selectedText) return 322;
    RSESmartPass *cancel = [v prepareSmart];
    if (!cancel || [v prepareSmart] || !v.working || button.enabled || [cancel prepareReview:partial]) return 323;
    [v invoke:RSECancel];
    [v reviewSmart:cancel result:reading];
    if (v.working || v.smartPass || reading.reviewing || v.history.count != 1 || !cancel.cancelled) return 324;

    RSESmartPass *stale = [v prepareSmart];
    [v reviewSmart:cancel result:reading]; // a late callback cannot retire a new pass
    if (v.smartPass != stale || ![stale prepareReview:reading]) return 325;
    [reading selectAll];
    v.selection = CGRectOffset(crop,1,0);
    [v finishSmart:stale apply:YES message:nil];
    if (v.working || v.marks.count != 1 || reading.reviewing || v.history.count != 1) return 326;
    v.selection = crop;
    RSESmartPass *discard = [v prepareSmart];
    if (![discard prepareReview:reading]) return 327;
    [reading selectAll];
    [v finishSmart:discard apply:NO message:nil];
    if (v.working || v.marks.count != 1 || reading.checkedCount || v.history.count != 1) return 328;

    RSESmartPass *pass = [v prepareSmart];
    id rendered = pass.renderInput;
    if (!rendered || ![pass prepareReview:reading] || reading.checkedCount) return 329;
    CGImageRef pixels = (__bridge CGImageRef)rendered;
    NSData *input = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(pixels)));
    if (!rseEffectPixel(input,6,44,0,0,0) || !rseEffectPixel(input,32,18,255,255,255)) return 330;
    CGRect first = rseFrame(pass.covers.firstObject), last = rseFrame(pass.covers.lastObject);
    if (!CGRectContainsRect(first,CGRectMake(46,34,36,16)) || CGRectGetMaxY(first) > 51 ||
        !CGRectContainsRect(crop,last) || CGRectGetMaxX(last) != 160 || CGRectGetMinY(last) != 24) return 331;
    RSESmartSheet *form = [[RSESmartSheet alloc] initWithFrame:NSMakeRect(0,0,750,440) pass:pass];
    if (form.apply.enabled || form.checks.count != 3) return 332;
    [form checkAll:nil];
    if (!form.apply.enabled || reading.checkedCount != 3) return 333;
    [form clearChecks:nil];
    if (reading.checkedCount || form.apply.enabled) return 334;
    [form locate:form.checks[1]];
    if (form.image.focusIndex != 1 || reading.checkedCount) return 335;
    [form overview:nil];
    form.image.frame = NSMakeRect(0,0,144,112); // 1:1 pixels plus eight-point margins
    if ([form.image matchAtPoint:CGPointMake(40,26)] != 0 ||
        [form.image matchAtPoint:CGPointMake(88,86)] != 1 ||
        [form.image matchAtPoint:CGPointMake(40,86)] != NSNotFound) return 336;
    form.image.choose(0);
    [form toggle:form.checks[2]];
    if (!form.apply.enabled || ![reading isChecked:0] || [reading isChecked:1] ||
        ![reading isChecked:2] || v.marks.count != 1 || v.history.count != 1) return 337;
    CGContextRef ctx = rseBitmap(144,112);
    if (!ctx) return 338;
    BOOL drawn = NO;
    [NSGraphicsContext saveGraphicsState];
    @try {
        CGContextTranslateCTM(ctx,0,112);
        CGContextScaleCTM(ctx,1,-1);
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:YES];
        [form.image drawRect:form.image.bounds];
        CGContextFlush(ctx);
        const uint8_t *p = CGBitmapContextGetData(ctx);
        drawn = p[(26*144+40)*4] < 5 && p[(26*144+40)*4+3] == 255 && p[(86*144+88)*4] > 250;
    } @finally { [NSGraphicsContext restoreGraphicsState]; CGContextRelease(ctx); }
    if (!drawn) return 339;
    v.copiedMarks = @[rseEffectFixture(RSELine,CGPointMake(50,40),CGPointMake(60,40))];
    [v finishSmart:pass apply:YES message:nil];
    if (v.working || v.smartPass || reading.reviewing || v.history.count != 2 || v.marks.count != 3 ||
        v.copiedMarks || v.marks[0] != old || !rseProtected(v.marks[1]) || !rseProtected(v.marks[2])) return 340;
    NSData *out = rseWatermarkPixels(source,crop,v.marks,nil);
    if (!rseEffectPixel(out,32,18,0,0,0) || !rseEffectPixel(out,80,78,255,255,255) ||
        !rseEffectPixel(out,127,0,0,0,0) || !rseEffectPixel(out,32,78,255,255,255) ||
        !rseEffectPixel(out,6,44,0,0,0)) return 341;
    [v invoke:RSEUndo];
    if (v.marks.count != 1 || v.marks.firstObject != old ||
        ![input isEqual:rseWatermarkPixels(source,crop,v.marks,nil)]) return 342;
    [v invoke:RSERedo];
    if (![out isEqual:rseWatermarkPixels(source,crop,v.marks,nil)]) return 343;

    // Two intersecting lenses, in reverse order. Expanding the first cover
    // must not reveal a newly unzoomed word from the second lens.
    RSEMark *lens = rseEffectFixture(RSELens,CGPointMake(42,28),CGPointMake(100,68));
    RSEMark *second = rseEffectFixture(RSELens,CGPointMake(96,60),CGPointMake(120,82));
    v.marks = @[second,lens];
    pass = [v prepareSmart];
    if (![pass prepareReview:reading] || !pass.includesLens) return 344;
    [reading toggleAt:0];
    if (!CGRectEqualToRect(rseFrame(pass.selection.firstObject),CGRectMake(42,28,78,54))) return 345;
    v.marks = @[old]; // even an equal crop cannot reuse the previous mark list
    [v finishSmart:pass apply:YES message:nil];
    if (v.marks.count != 1 || v.marks.firstObject != old || v.history.count != 2) return 346;
    NSMutableArray *many = [NSMutableArray array];
    while (many.count < 255) [many addObject:old];
    v.marks = many;
    pass = [v prepareSmart];
    if (![pass prepareReview:reading]) return 347;
    [reading selectAll];
    [v finishSmart:pass apply:YES message:nil];
    if (v.marks.count != 255 || v.history.count != 2 || v.working) return 348;
    return 0;
}

static int rseSmokeResize(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    v.source = source;
    [v configure];
    v.selection = CGRectMake(32,24,128,96);
    [v invoke:RSEEdit];
    [v layoutSubtreeIfNeeded];
    RSEMark *box = rseEffectFixture(RSEBox,CGPointMake(48,36),CGPointMake(108,76));
    box.offset = CGPointMake(4,6);
    [v commit:box];
    CGPoint a = CGPointMake(52,42), b = CGPointMake(112,82);
    if ([v resizeAt:b] != RSEGripSE || [v resizeAt:CGPointMake(112,62)] != RSEGripE) return 290;
    CGContextRef ctx = rseBitmap(160,120);
    if (!ctx) return 291;
    CGContextClearRect(ctx,CGRectMake(0,0,160,120));
    CGContextTranslateCTM(ctx,0,120);
    CGContextScaleCTM(ctx,1,-1);
    [v drawResizeGrips:ctx marks:v.picks];
    CGContextFlush(ctx);
    const uint8_t *pixels = CGBitmapContextGetData(ctx);
    BOOL visible = pixels[(82*160+112)*4+3] && pixels[(62*160+112)*4+3];
    CGContextRelease(ctx);
    if (!visible) return 291;

    // Recompute on modifier change without accumulating a previous transform.
    [v pickAt:b doubleClick:NO];
    [v dragPickTo:CGPointMake(142,82)];
    if (!CGPointEqualToPoint(v.preview.firstObject.end,CGPointMake(142,82))) return 292;
    [v dragPickTo:CGPointMake(142,82) shift:YES];
    CGRect frame = rseBounds(v.preview.firstObject);
    if (rseaDist(frame.origin,a) > .001 || !(frame.size.width > 60) ||
        fabs(frame.size.width/frame.size.height-1.5) > .001) return 293;
    [v editKey:53 shift:NO];
    if (v.editingDrag || v.resizeGrip || v.preview || v.history.count != 1 || v.picked != box) return 294;
    [v pickAt:b doubleClick:NO toggle:YES];
    [v dragPickTo:CGPointMake(142,102) shift:YES];
    [v finishDrag:YES];
    RSEMark *larger = v.picked;
    NSData *out = rseWatermarkPixels(source,v.selection,v.marks,nil);
    if (v.history.count != 2 || !CGRectEqualToRect(rseBounds(larger),CGRectMake(52,42,90,60)) ||
        !rseEffectPixel(out,110,48,0,0,0) || !rseEffectPixel(out,80,48,255,255,255) ||
        !rseEffectPixel(out,113,48,255,255,255)) return 295;
    [v invoke:RSEUndo];
    if (v.picked != box || !CGPointEqualToPoint(box.offset,CGPointMake(4,6))) return 296;
    [v invoke:RSERedo];
    if (v.picked != larger) return 297;
    RSEMark *clipped = rseResize(v.picks,RSEGripE,CGPointMake(500,30),v.selection,NO).firstObject;
    if (!clipped || !CGRectContainsRect(v.selection,rseInkBounds(clipped)) ||
        clipped.end.x < 158 || clipped.end.y != 102) return 298;

    // Privacy guards apply to the original, the live preview and the release.
    RSEMark *lens = rseEffectFixture(RSELens,CGPointMake(48,36),CGPointMake(88,76));
    [v commit:lens];
    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(108,46),CGPointMake(116,66));
    [v commit:cover];
    if (rseResizeAllowed(@[larger],v.marks,v.selection,nil) ||
        rseResize(@[cover],RSEGripSE,CGPointMake(10,10),v.selection,NO)) return 299;
    v.picks = @[lens];
    [v pickAt:CGPointMake(88,56) doubleClick:NO];
    [v dragPickTo:CGPointMake(96,56)];
    if (v.resizeGrip != RSEGripE || !v.preview) return 300;
    [v dragPickTo:CGPointMake(120,56)];
    if (v.preview) return 301;
    [v finishDrag:YES];
    if (v.picked != lens || v.history.count != 4 || v.marks.lastObject != cover) return 302;

    v.selection = v.full;
    RSEMark *curve = rseEffectFixture(RSEArrow,CGPointMake(80,80),CGPointMake(180,80));
    curve.offset = CGPointMake(10,10);
    curve.bend = CGPointMake(0,20);
    curve.arrowKind = RSEAFilledDouble;
    curve.dashed = YES;
    [v commit:curve];
    [v pickAt:CGPointMake(190,90) doubleClick:NO];
    [v dragPickTo:CGPointMake(90,240)];
    if (v.resizeGrip != RSEGripEnd || !v.preview) return 303;
    [v finishDrag:YES];
    RSEMark *rotated = v.picked;
    CGPoint center = CGPointMake(60,165);
    if (!CGPointEqualToPoint(rotated.start,curve.start) || !CGPointEqualToPoint(rotated.bend,CGPointMake(-30,0)) ||
        !CGPointEqualToPoint(rseArrowHandle(rotated),center) || !rseHit(rotated,center,1) ||
        !rotated.dashed || rotated.arrowKind != RSEAFilledDouble) return 304;
    [v pickAt:center doubleClick:NO];
    if (!v.bending || v.resizeGrip) return 305;
    [v finishDrag:NO];
    [v invoke:RSEUndo];
    if (v.picked != curve) return 306;
    [v invoke:RSERedo];
    if (v.picked != rotated) return 307;
    RSEMark *line = rseEffectFixture(RSELine,CGPointMake(180,100),CGPointMake(280,100));
    [v commit:line];
    [v pickAt:line.start doubleClick:NO];
    [v dragPickTo:CGPointMake(145,115) shift:YES];
    RSEMark *snap = v.preview.firstObject;
    if (!snap || v.resizeGrip != RSEGripStart || !CGPointEqualToPoint(line.end,snap.end) ||
        fabs(snap.start.y-line.end.y) > .001 || snap.start.x >= line.start.x) return 308;
    [v dragPickTo:line.end];
    [v finishDrag:YES];
    if (v.picked != line) return 309;
    RSEMark *limited = rseResize(@[curve],RSEGripEnd,CGPointMake(1000,0),v.full,NO).firstObject;
    if (!limited || limited.end.x <= curve.end.x ||
        !CGRectContainsRect(CGRectInset(v.full,-.002,-.002),rseInkBounds(limited))) return 318;
    for (NSNumber *n in @[@(RSEMosaic),@(RSEMosaicBrush),@(RSEBlur),@(RSEBlurBrush),@(RSECover),@(RSELocalFill)]) {
        RSEMark *locked = rseEffectFixture(n.integerValue,CGPointMake(125,107),CGPointMake(155,117));
        if (rseResizeAllowed(@[locked],@[locked],v.full,nil) ||
            rseResize(@[curve,locked],RSEGripSE,CGPointMake(12,12),v.full,NO) ||
            rseResizeAllowed(@[curve],@[curve,locked],v.full,nil)) return 319;
    }
    return 0;
}

static int rseSmokeGroupResize(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    v.source = source;
    [v configure];
    v.selection = v.full;
    [v invoke:RSEEdit];
    [v layoutSubtreeIfNeeded];
    RSEMark *poly = rseEffectFixture(RSEPolyline,CGPointMake(60,60),CGPointMake(120,100));
    poly.path = [@[[NSValue valueWithPoint:CGPointMake(120,60)],[NSValue valueWithPoint:poly.end]] mutableCopy];
    poly.offset = CGPointMake(10,10);
    RSEMark *pen = rseEffectFixture(RSEPen,CGPointMake(60,130),CGPointMake(120,140));
    pen.path = [@[[NSValue valueWithPoint:CGPointMake(90,150)],[NSValue valueWithPoint:pen.end]] mutableCopy];
    [v commit:poly];
    [v commit:pen];
    v.picks = @[poly,pen];
    RSEGripLayout s = rseGripLayout(v.picks);
    CGPoint pivot = rseGripPoint(s,RSEGripNW), corner = rseGripPoint(s,RSEGripSE);
    if ([v resizeAt:corner] != RSEGripSE || [v resizeAt:rseGripPoint(s,RSEGripE)]) return 310;
    [v pickAt:corner doubleClick:NO];
    [v dragPickTo:rseaAdd(corner,CGPointMake(s.box.size.width,s.box.size.height),.5)];
    [v finishDrag:YES];
    RSEMark *path = v.marks[0], *ink = v.marks[1];
    CGPoint node = rseVertex(path,1);
    CGPoint target = rseaAdd(pivot,rseaAdd(CGPointMake(130,70),pivot,-1),1.5);
    CGPoint peak = rseaAdd(pivot,rseaAdd(CGPointMake(90,150),pivot,-1),1.5);
    if (v.history.count != 3 || v.picks.count != 2 || ink.weight != 3 || path.path != poly.path ||
        ink.path != pen.path || !rseHit(ink,peak,1) || !rseHit(path,target,1) ||
        rseaDist(node,target) > .001 || !CGPointEqualToPoint(rseVertex(poly,1),CGPointMake(130,70))) return 311;
    [v invoke:RSEUndo];
    if (v.marks[0] != poly || v.marks[1] != pen) return 312;
    [v invoke:RSERedo];
    if (v.marks[0] != path || v.marks[1] != ink) return 313;

    // The independent vertex editor must invert the trace transform. Other
    // points and the original path in history must remain unchanged.
    v.picks = @[path];
    [v pickAt:node doubleClick:NO];
    if (v.resizeGrip || v.movingVertex != 2) return 314;
    CGPoint moved = rseaAdd(node,CGPointMake(-14,12),1);
    [v dragPickTo:moved];
    [v finishDrag:YES];
    if (rseaDist(rseVertex(v.picked,1),moved) > .001 || v.picked.path == path.path ||
        !CGPointEqualToPoint(rseVertex(path,1),node) ||
        !CGPointEqualToPoint(rseVertex(v.picked,2),rseVertex(path,2))) return 315;
    RSEMark *twice = rseResize(@[ink],RSEGripSE,CGPointMake(90,30),v.selection,NO).firstObject;
    CGPoint apex = rseaAdd(peak,CGPointMake(45,30),1);
    if (!twice || twice.path != pen.path || !rseHit(twice,apex,1) || rseHit(ink,apex,1)) return 316;

    for (NSNumber *n in @[@(RSENumber),@(RSEText)]) {
        RSEMark *label = rseEffectFixture(n.integerValue,CGPointMake(150,150),CGPointMake(150,150));
        label.label = label.tool == RSEText ? @"A\nB" : @"1";
        label.fontSize = 20;
        CGRect before = rseInkBounds(label);
        CGPoint delta = CGPointMake(before.size.width/2,before.size.height/2);
        RSEMark *large = rseResize(@[label],RSEGripSE,delta,v.selection,NO).firstObject;
        if (!large || rseFontSize(large) != 30 || rseFontSize(label) != 20 ||
            rseaDist(before.origin,rseInkBounds(large).origin) > .001) return 317;
    }
    return 0;
}

#import "macos_editor_corners_smoke.h"
#import "macos_highlight_radius_pin_smoke.h"

static int rseSmokeFigures(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    v.source = source;
    [v configure];
    v.selection = CGRectMake(32,24,128,96);
    [v refresh];
    [v layoutSubtreeIfNeeded];
    NSButton *button = (NSButton *)[v.bar viewWithTag:RSEFigures];
    if (!button.enabled || ![[v captureMoreMenu] itemWithTag:RSEFigures].enabled ||
        ![[v captureMoreMenu] itemWithTag:RSEFigures].submenu) return 260;
    CGPoint a = CGPointMake(48,36), b = CGPointMake(144,108), mid = CGPointMake(96,72);
    for (NSNumber *n in @[@(RSEBox),@(RSEOval),@(RSETriangle),@(RSEDiamond),@(RSEStar),@(RSEHighlightBox)]) {
        RSETool tool = n.integerValue;
        [v chooseFigure:[v.figureMenu itemWithTag:tool]];
        if (v.tool != tool) return 261;
        RSEMark *m = rseEffectFixture(tool,a,a);
        [v beginMark:m shift:NO];
        [v dragMarkTo:CGPointMake(112,88) shift:YES];
        CGRect square = rseBounds(m);
        if (fabs(square.size.width-square.size.height) > .001 || square.size.width < 1) return 262;
        [v invoke:RSECancel];
        if (v.draft || v.history.count) return 263;
        m = rseEffectFixture(tool,b,b);
        [v beginMark:m shift:NO];
        [v dragMarkTo:a shift:NO];
        [v commit:m];
        BOOL highlight = tool == RSEHighlightBox;
        if (rseHit(m,mid,0) != highlight || !rseHit(m,CGPointMake(96,36),1) ||
            (tool != RSEBox && !highlight && rseHit(m,CGPointMake(49,37),0))) return 264;
        NSData *out = rseWatermarkPixels(source,v.selection,v.marks,nil);
        int grey = highlight ? 166 : 255;
        if (!rseEffectPixel(out,64,48,grey,grey,grey)) return 265;
        [v invoke:RSEEdit];
        [v pickAt:CGPointMake(96,36) doubleClick:NO];
        [v finishDrag:YES];
        NSMenuItem *fill = [v.figureMenu itemWithTag:RSEFilled];
        if (v.picked != m || fill.enabled == highlight) return 266;
        if (!highlight) {
            [v chooseFigure:fill];
            RSEMark *solid = v.picked;
            if (!solid.filled || !rseHit(solid,mid,0) || m.filled ||
                !rseEffectPixel(rseWatermarkPixels(source,v.selection,v.marks,nil),64,48,0,0,0)) return 267;
            if (tool == RSEStar && rseHit(solid,CGPointMake(96,104),0)) return 268;
            RSEMark *moved = rseMoved(@[solid],v.selection,10,6).firstObject;
            if (!moved.filled || !rseHit(moved,CGPointMake(106,78),0)) return 269;
            [v invoke:RSEUndo];
            if (v.picked != m || v.history.count != 1) return 270;
        }
        [v invoke:RSEUndo];
    }
    RSEMark *triangle = rseEffectFixture(RSETriangle,a,b);
    RSEMark *diamond = rseEffectFixture(RSEDiamond,a,b);
    RSEMark *arrow = rseEffectFixture(RSEArrow,a,b);
    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(86,62),CGPointMake(106,82));
    cover.colour = NSColor.whiteColor;
    for (RSEMark *m in @[cover,triangle,arrow,diamond]) [v commit:m];
    v.picks = @[diamond,arrow,triangle];
    NSMenuItem *stale = [v.figureMenu itemWithTag:RSEOutline];
    [v chooseFigure:[v.figureMenu itemWithTag:RSEFilled]];
    [v chooseFigure:stale];
    if (v.history.count != 5 || !v.marks[1].filled || v.marks[2] != arrow || !v.marks[3].filled ||
        rsePick(v.marks,mid,1) || rseCanTransfer(v.picks,v.marks) ||
        !rseEffectPixel(rseWatermarkPixels(source,v.selection,v.marks,nil),64,48,255,255,255)) return 271;
    [v invoke:RSEUndo];
    if (v.marks[1] != triangle || v.marks[3] != diamond) return 272;
    [v invoke:RSERedo];
    return v.marks[1].filled && v.marks[3].filled && v.marks[2] == arrow ? 0 : 273;
}

static int rseSmokePolyline(id source) {
    RSESaveProbe *v = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    v.source = source;
    [v configure];
    v.selection = CGRectMake(32,24,128,96);
    [v refresh];
    [v layoutSubtreeIfNeeded];
    [v chooseFigure:[v.figureMenu itemWithTag:RSEPolyline]];
    CGPoint a = CGPointMake(52,46), b = CGPointMake(138,46), c = CGPointMake(138,98);
    RSEMark *m = rseEffectFixture(RSEPolyline,a,a);
    [v beginMark:m shift:NO];
    [v extendPolyline:CGPointMake(103,51) shift:YES clickCount:1];
    if (m.path.count != 1 || fabs(m.end.y-a.y) > .001 || !v.vertexTracking) return 274;
    [v chooseFigure:[v.figureMenu itemWithTag:RSEFilled]];
    [v finishPolyline:YES];
    if (v.draft != m || v.marks.count || [v.figureMenu itemWithTag:RSEFinishLine].enabled) return 275;
    [v invoke:RSEColour];
    [v invoke:RSEWeight];
    if (m.colour != v.palette[v.colourIndex] || m.weight != v.weight) return 276;
    [v chooseFigure:[v.figureMenu itemWithTag:RSEOutline]];
    [v invoke:RSECancel];
    if (v.draft || v.vertexTracking || v.history.count) return 277;
    m = rseEffectFixture(RSEPolyline,a,a);
    [v beginMark:m shift:NO];
    [v extendPolyline:b shift:NO clickCount:1];
    [v extendPolyline:c shift:NO clickCount:1];
    if (!rseSmokeObjectKey(v,@"z",6,NO) || m.path.count != 1 || !CGPointEqualToPoint(m.end,b) ||
        !rseSmokeObjectKey(v,@"Z",6,YES) || m.path.count != 2 || !CGPointEqualToPoint(m.end,c)) return 278;
    [v extendPolyline:CGPointMake(52,98) shift:NO clickCount:0];
    if (!rseHit(m,CGPointMake(96,98),0)) return 279;
    [v invoke:RSECopy];
    if (v.command != RSESelect || v.history.count) return 280;
    NSEvent *enter = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
        timestamp:0 windowNumber:0 context:nil characters:@"\r" charactersIgnoringModifiers:@"\r" isARepeat:NO keyCode:36];
    [v keyDown:enter];
    NSData *out = rseWatermarkPixels(source,v.selection,v.marks,nil);
    if (v.vertexTracking || v.draft || v.history.count != 1 || v.marks.firstObject != m ||
        !CGPointEqualToPoint(m.end,c) || !rseEffectPixel(out,64,74,255,255,255) ||
        !rseEffectPixel(out,64,22,0,0,0) || !rseEffectPixel(out,106,44,0,0,0)) return 281;
    [v invoke:RSEUndo];
    RSEMark *cancelled = rseEffectFixture(RSEPolyline,a,a);
    [v beginMark:cancelled shift:NO];
    [v extendPolyline:c shift:NO clickCount:1];
    NSEvent *right = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown location:NSZeroPoint
        modifierFlags:0 timestamp:0 windowNumber:0 context:nil eventNumber:1 clickCount:1 pressure:1];
    [v rightMouseDown:right];
    if (v.draft || v.undone.count != 1) return 282;
    [v invoke:RSERedo];
    [v invoke:RSEEdit];
    [v pickAt:CGPointMake(90,46) doubleClick:NO];
    [v finishDrag:YES];
    if (v.picked != m || v.canStyleArrows) return 283;
    [v editObjects:RSEObjectCopy];
    CGPoint moved = CGPointMake(122,58);
    for (int i=0; i<2; ++i) {
        [v pickAt:b doubleClick:NO];
        [v dragPickTo:moved];
        if (v.bending || v.movingVertex != 2 || !CGPointEqualToPoint(rseVertex(v.preview.firstObject,1),moved))
            return 284;
        [v finishDrag:i != 0];
        if (!i && (v.picked != m || v.history.count != 1)) return 285;
    }
    if (!CGPointEqualToPoint(rseVertex(m,1),b) || !CGPointEqualToPoint(rseVertex(v.copiedMarks.firstObject,1),b) ||
        !CGPointEqualToPoint(rseVertex(v.picked,1),moved)) return 286;
    [v invoke:RSEUndo];
    [v chooseFigure:[v.figureMenu itemWithTag:RSEFilled]];
    CGPoint interior = CGPointMake(116,62);
    if (!v.picked.filled || !rseHit(v.picked,interior,0) || rseHit(m,interior,0) ||
        !rseEffectPixel(rseWatermarkPixels(source,v.selection,v.marks,nil),84,38,0,0,0)) return 287;
    [v invoke:RSEPolyline];
    RSEMark *next = rseEffectFixture(RSEPolyline,a,a);
    [v beginMark:next shift:NO];
    [v extendPolyline:c shift:NO clickCount:1];
    [v extendPolyline:CGPointMake(c.x+1,c.y+1) shift:NO clickCount:2];
    return !v.draft && v.marks.count == 2 && next.path.count == 1 && CGPointEqualToPoint(next.end,c) ? 0 : 288;
}

static BOOL rseHasRedOutsideMask(NSData *data) {
    if (data.length != 128*96*4) return YES;
    for (size_t y=0; y<96; ++y) for (size_t x=0; x<128; ++x) {
        if (x>=42 && x<46 && y>=46 && y<50) continue;
        const uint8_t *p = (const uint8_t *)data.bytes+(128*y+x)*4;
        if (p[0]>p[1]+10) return YES;
    }
    return NO;
}

// Drag a U whose endpoints have the same y. A bounding box derived from the
// endpoints misses its top; painting the entire box also damages its opening.
static RSEMark *rseFilterDraft(RSECanvas *v, RSETool tool) {
    CGPoint a = rseBrush(tool) ? NSMakePoint(28,70) : NSMakePoint(20,24);
    RSEMark *mark = rseEffectFixture(tool,a,a);
    [v beginMark:mark shift:NO];
    if (rseBrush(tool)) {
        [v dragMarkTo:NSMakePoint(28,32) shift:NO];
        [v dragMarkTo:NSMakePoint(100,32) shift:NO];
        [v dragMarkTo:NSMakePoint(100,70) shift:NO];
    } else [v dragMarkTo:NSMakePoint(108,78) shift:NO];
    return mark;
}

static BOOL rseSmokeEraseLocked(id source, RSEMark *mask) {
    CGRect crop = CGRectMake(0,0,128,96);
    NSData *expected = rseWatermarkPixels(source,crop,@[mask],nil);
    RSEMark *line = rseEffectFixture(RSELine,CGPointMake(4,32),CGPointMake(124,32));
    line.weight = 4;
    line.colour = [NSColor colorWithSRGBRed:1 green:0 blue:0 alpha:1];
    for (int local=0; local<2; ++local) {
        RSEEraseJob *tap = [[RSEEraseJob alloc] initWithMarks:@[line,mask]
            crop:crop shape:nil diameter:12 local:local];
        [tap extend:CGPointMake(64,32)];
        if (tap.preview || tap.failed) return NO;
        RSEEraseJob *drag = [[RSEEraseJob alloc] initWithMarks:@[mask,line]
            crop:crop shape:nil diameter:12 local:local];
        [drag extend:line.start];
        [drag extend:line.end];
        if (drag.failed || drag.preview.firstObject != mask || drag.preview.count != (local ? 2 : 1) ||
            ![expected isEqual:rseWatermarkPixels(source,crop,drag.preview,nil)]) return NO;
    }
    return YES;
}

static int rseSmokeFilters(void) {
    CGContextRef ctx = rseBitmap(128,96);
    if (!ctx) return 224;
    CGContextSetRGBFillColor(ctx,1,1,1,1);
    CGContextFillRect(ctx,CGRectMake(0,0,128,96));
    CGContextSetRGBFillColor(ctx,0,0,0,1);
    CGContextFillRect(ctx,CGRectMake(0,0,64,96));
    id source = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    CGContextRelease(ctx);
    if (!source) return 225;
    for (NSNumber *kind in @[@(RSECover),@(RSELocalFill)])
        if (!rseSmokeEraseLocked(source,rseEffectFixture(kind.integerValue,CGPointMake(20,24),CGPointMake(108,78))))
            return 388;
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    v.source = source;
    [v configure];
    RSEMark *lens = rseEffectFixture(RSELens,NSMakePoint(52,20),NSMakePoint(76,44));
    RSEMark *line = rseEffectFixture(RSELine,NSMakePoint(51,32),NSMakePoint(77,32));
    for (NSNumber *key in @[@(RSEMosaic),@(RSEMosaicBrush),@(RSEBlur),@(RSEBlurBrush)]) {
        RSETool tool = key.integerValue;
        NSButton *button = (NSButton *)[v.bar viewWithTag:tool];
        if (!button.enabled) return 226;
        [v press:button];
        if (v.tool != tool) return 227;
        RSEMark *m = rseFilterDraft(v,tool);
        if (rseLensSafe(lens,v.full,nil,@[],m)) return 228;
        [v invoke:RSECancel];
        if (v.draft || v.history.count) return 229;
        m = rseFilterDraft(v,tool);
        [v finishFilter];
        if (!m.mosaic || v.marks.firstObject != m || v.history.count != 1 || !rseProtected(m) ||
            !CGRectEqualToRect(rseFrame(m),CGRectMake(20,24,88,54))) return 230;
        if (!rseSmokeEraseLocked(source,m)) return 389;
        if (rseLensSafe(lens,v.full,nil,v.marks,nil) || rseCanTransfer(@[line],v.marks) ||
            rseCanTransfer(@[m],v.marks) || rsePick(@[line,m],NSMakePoint(64,32),1) ||
            !rseTouchesMask(CGRectMake(63,31,1,1),v.marks,nil)) return 231;
        CGRect sample;
        if ([v checkFill:NSMakeRect(60,30,8,8) sample:&sample] != RSEFillOverlap) return 232;
        NSData *out = rseWatermarkPixels(source,v.full,v.marks,nil);
        if (!rseEffectPixel(out,40,32,0,0,0) || !rseEffectPixel(out,88,32,255,255,255)) return 233;
        const uint8_t *edge = (const uint8_t *)out.bytes+4*(128*32+63);
        if (edge[0]<20 || edge[0]>235 || edge[4]<20 || edge[4]>235 || edge[3]!=255) return 234;
        // The transition falls within one mosaic block. Blur must have a
        // wider, gradual transition than this single block.
        if (rseBlur(tool)) {
            if (edge[-4*2] >= edge[4*3] || edge[-4*2] < 4 || edge[4*3] > 251) return 235;
        } else if (edge[0] != edge[4]) return 236;
        if (rseBrush(tool) && (!rseEffectPixel(out,64,58,255,255,255) ||
            rseTouchesMask(CGRectMake(64,58,1,1),v.marks,nil))) return 237;
        [v invoke:RSEUndo];
        if (v.marks.count || !rseLensSafe(lens,v.full,nil,v.marks,nil)) return 238;
        [v invoke:RSERedo];
        if (v.marks.firstObject != m || ![out isEqual:rseWatermarkPixels(source,v.full,v.marks,nil)]) return 239;
        // A later cover invalidates a cached sample, including pixels outside
        // the cover that could otherwise contain blended traces of the source.
        RSEMark *cover = rseEffectFixture(RSECover,NSMakePoint(62,28),NSMakePoint(66,36));
        cover.colour = NSColor.whiteColor;
        [v commit:cover];
        NSData *safe = rseWatermarkPixels(source,v.full,v.marks,nil);
        if (rseFilterSafe(m,v.full,nil,v.marks,nil) || !rseEffectPixel(safe,64,32,255,255,255) ||
            !rseEffectPixel(safe,67,32,0,0,0)) return 240;
        [v invoke:RSEUndo];
        [v invoke:RSEUndo];
        [v commit:cover];
        RSEMark *over = rseFilterDraft(v,tool);
        [v finishFilter];
        if (over.mosaic || ![safe isEqual:rseWatermarkPixels(source,v.full,v.marks,nil)]) return 241;
        [v invoke:RSEUndo];
        [v invoke:RSEUndo];
    }

    // Single dabs, a constrained stroke and an overlap must each stay locked.
    [v invoke:RSEBlurBrush];
    RSEMark *dot = rseEffectFixture(RSEBlurBrush,NSMakePoint(64,48),NSMakePoint(64,48));
    [v beginMark:dot shift:NO];
    [v finishFilter];
    NSData *dotPixels = rseWatermarkPixels(source,v.full,v.marks,nil);
    if (!dot.mosaic || rseEffectPixel(dotPixels,64,48,255,255,255) ||
        !rseEffectPixel(dotPixels,64,59,255,255,255)) return 242;
    RSEMark *straight = rseEffectFixture(RSEMosaicBrush,NSMakePoint(20,48),NSMakePoint(20,48));
    [v beginMark:straight shift:YES];
    [v dragMarkTo:NSMakePoint(100,51) shift:YES];
    if (straight.path || straight.end.y != 48) return 243;
    [v finishFilter];
    if (!straight.mosaic || !rseTouchesMask(CGRectMake(76,48,1,1),v.marks,nil)) return 244;
    [v invoke:RSEUndo];
    [v invoke:RSEUndo];
    [v invoke:RSERegions];
    [v stepShape:RSAddArea value:v.full];
    [v stepShape:RSRemoveArea value:NSMakeRect(58,42,12,12)];
    if (![v finishShape] || rseFilterSafe(straight,v.selection,v.shape,@[],nil)) return 245;
    return 0;
}

// Only the first stroke crosses the red secret. The second samples part of
// the first, so a later solid cover must invalidate BOTH textures on redo.
static int rseSmokeFilterReplay(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    v.source = source;
    [v configure];
    RSEMark *lens = rseEffectFixture(RSELens,NSMakePoint(20,24),NSMakePoint(68,72));
    lens.level = 4;
    [v commit:lens];
    v.copiedMarks = @[lens];
    if (!rseEffectPixel(rseWatermarkPixels(source,v.full,v.marks,nil),37,48,255,0,0)) return 246;
    RSEMark *a = rseEffectFixture(RSEMosaicBrush,NSMakePoint(30,48),NSMakePoint(30,48));
    [v beginMark:a shift:NO];
    [v dragMarkTo:NSMakePoint(78,48) shift:NO];
    [v finishFilter];
    RSEMark *b = rseEffectFixture(RSEBlurBrush,NSMakePoint(68,48),NSMakePoint(68,48));
    [v beginMark:b shift:NO];
    [v dragMarkTo:NSMakePoint(104,48) shift:NO];
    [v finishFilter];
    RSEMark *cover = rseEffectFixture(RSECover,NSMakePoint(42,46),NSMakePoint(46,50));
    if (v.copiedMarks || !a.mosaic || !b.mosaic || rseLensSafe(lens,v.full,nil,v.marks,nil) ||
        CGRectIntersectsRect(rseFrame(b),rseFrame(cover)) ||
        !CGRectContainsRect(b.filterFootprint,rseFrame(a))) return 247;
    [v commit:cover];
    NSData *safe = rseWatermarkPixels(source,v.full,v.marks,nil);
    if (rseHasRedOutsideMask(safe) || !rseEffectPixel(safe,43,48,0,0,0) ||
        !rseEffectPixel(safe,98,48,0,0,0) || rseFilterSafe(b,v.full,nil,v.marks,nil)) return 248;
    for (int i=0; i<3; i++) [v invoke:RSEUndo];
    for (int i=0; i<3; i++) [v invoke:RSERedo];
    if (v.marks.count != 4 || v.marks.lastObject != cover || v.copiedMarks ||
        rseLensSafe(lens,v.full,nil,v.marks,nil) ||
        ![safe isEqual:rseWatermarkPixels(source,v.full,v.marks,nil)]) return 249;
    return 0;
}

#import "macos_spotlight_pin_smoke.h"

static int rseSmokeEffects(void) {
    if (!rseSmokeShortcuts()) return 116;
    CGContextRef ctx = rseBitmap(128,96);
    if (!ctx) return 117;
    CGContextSetRGBFillColor(ctx,1,1,1,1);
    CGContextFillRect(ctx,CGRectMake(0,0,128,96));
    CGContextSetRGBFillColor(ctx,1,0,0,1);
    CGContextFillRect(ctx,CGRectMake(42,46,4,4));
    id source = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    CGContextRelease(ctx);
    if (!source) return 117;
    int replay = rseSmokeFilterReplay(source);
    if (replay) return replay;
    int spotlightPin = rseSmokeSpotlightPin(source);
    if (spotlightPin) return spotlightPin;
    puts("Spotlight pin layers survived reopening and flattened opaque, protected and oversized documents.");
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,640,480)];
    v.source = source;
    [v configure];
    [v invoke:RSESpotlight];
    [v commit:rseEffectFixture(RSESpotlight,NSMakePoint(16,16),NSMakePoint(64,76))];
    [v commit:rseEffectFixture(RSESpotlight,NSMakePoint(42,22),NSMakePoint(100,82))];
    NSData *output = rseWatermarkPixels(source,v.full,v.marks,nil);
    // Black at 50% only once outside. Neither an overlap nor a shared edge
    // may show an internal dark border.
    if (!rseEffectPixel(output,3,4,128,128,128) || !rseEffectPixel(output,25,25,255,255,255) ||
        !rseEffectPixel(output,55,31,255,255,255) || !rseEffectPixel(output,64,30,255,255,255)) return 118;
    [v chooseLevel:[v.effectMenu itemWithTag:70]];
    if (v.history.count != 3 || v.marks[0].level != 70 || v.marks[1].level != 70 ||
        !rseEffectPixel(rseWatermarkPixels(source,v.full,v.marks,nil),3,4,77,77,77)) return 119;
    NSArray<RSEMark *> *rounded = @[[v.marks[0] copy],[v.marks[1] copy]];
    for (RSEMark *hole in rounded) {
        hole.spotRadius = 18;
        hole.level = 75;
        hole.weight = 4;
        hole.colour = rseRGBColour(0x000000);
    }
    NSData *ring = rseWatermarkPixels(source,v.full,rounded,nil);
    // Top-left corner belongs to the surround. The left and right
    // sides of the overlap are interior, and only the exterior is ink.
    if (!rseEffectPixel(ring,16,16,64,64,64) || !rseEffectPixel(ring,16,41,0,0,0) ||
        !rseEffectPixel(ring,42,40,255,255,255) || !rseEffectPixel(ring,64,40,255,255,255) ||
        !rseEffectPixel(ring,74,40,255,255,255) || rseHit(rounded[0],CGPointMake(16,16),0) ||
        !rseHit(rounded[0],CGPointMake(30,40),0)) return 3920;
    for (RSEMark *hole in rounded) { hole.weight = 0; hole.level = 0; }
    NSData *clear = rseWatermarkPixels(source,v.full,rounded,nil);
    if (![clear isEqual:rseWatermarkPixels(source,v.full,@[],nil)]) return 3921;
    puts("Rounded spotlights exported one exterior border, no overlap seams and a clean zero-width zero-dimming image.");
    [v invoke:RSEUndo];
    [v invoke:RSEUndo];
    [v invoke:RSEUndo];
    if (v.marks.count) return 120;
    [v invoke:RSELens];
    RSEMark *lens = rseEffectFixture(RSELens,NSMakePoint(20,24),NSZeroPoint);
    [v beginMark:lens shift:YES];
    [v dragMarkTo:NSMakePoint(68,72) shift:YES];
    [v commit:lens];
    output = rseWatermarkPixels(source,v.full,v.marks,nil);
    if (lens.level != 2 || v.marks.count != 1 || !rseEffectPixel(output,40,48,255,0,0) ||
        !rseEffectPixel(output,37,48,255,255,255)) return 121;
    [v invoke:RSEEdit];
    [v pickAt:NSMakePoint(30,30) doubleClick:NO];
    [v finishDrag:YES];
    [v chooseLevel:[v.effectMenu itemWithTag:4]];
    lens = v.picked;
    if (lens.level != 4 || !rseEffectPixel(rseWatermarkPixels(source,v.full,v.marks,nil),37,48,255,0,0))
        return 122;
    [v editKey:124 shift:YES];
    if (v.picked.offset.x != 10 || rseHasRedOutsideMask(rseWatermarkPixels(source,v.full,v.marks,nil)))
        return 123;
    [v invoke:RSEUndo];
    [v editObjects:RSEObjectDuplicate];
    if (v.marks.count != 2 || v.picked == lens ||
        !rseEffectPixel(rseWatermarkPixels(source,v.full,v.marks,nil),37,48,255,255,255)) return 124;
    [v invoke:RSEUndo];
    for (NSInteger tool=RSEMosaic; tool<=RSELocalFill; ++tool) {
        [v editObjects:RSEObjectCopy];
        if (v.copiedMarks.count != 1) return 125;
        RSEMark *mask = rseEffectFixture(tool,NSMakePoint(42,46),NSMakePoint(46,50));
        if (tool == RSEMosaic) mask.mosaic = rsePixelate((__bridge CGImageRef)source,rseFrame(mask),8);
        if (rseLensSafe(lens,v.full,nil,v.marks,mask)) return 126;
        [v commit:mask];
        if (v.copiedMarks || rseHasRedOutsideMask(rseWatermarkPixels(source,v.full,v.marks,nil))) return 127;
        [v pickAt:NSMakePoint(30,30) doubleClick:NO];
        [v finishDrag:YES];
        [v editObjects:RSEObjectDuplicate];
        [v editKey:124 shift:NO];
        if (v.marks.count != 2 || v.picked != lens) return 128;
        [v pickAt:NSMakePoint(30,30) doubleClick:NO];
        [v dragPickTo:NSMakePoint(82,30)];
        [v finishDrag:YES];
        if (v.picked.offset.x != 52 || rseHasRedOutsideMask(rseWatermarkPixels(source,v.full,v.marks,nil)))
            return 129;
        [v invoke:RSEUndo]; // the original lens returns, the mask remains
        if (v.picked != lens || rseHasRedOutsideMask(rseWatermarkPixels(source,v.full,v.marks,nil))) return 130;
        [v invoke:RSEUndo]; // explicitly remove the mask
        if (!rseEffectPixel(rseWatermarkPixels(source,v.full,v.marks,nil),37,48,255,0,0)) return 131;
        [v invoke:RSERedo];
        if (rseHasRedOutsideMask(rseWatermarkPixels(source,v.full,v.marks,nil))) return 132;
        [v invoke:RSEUndo];
    }
    [v invoke:RSERegions];
    [v stepShape:RSAddArea value:v.full];
    [v stepShape:RSRemoveArea value:NSMakeRect(42,46,4,4)];
    if (![v finishShape] || rseLensSafe(lens,v.selection,v.shape,v.marks,nil)) return 133;
    id packed = rseRenderSelection((__bridge CGImageRef)source,v.selection,v.marks,v.shape,nil);
    if (!packed) return 134;
    CGImageRef image = (__bridge CGImageRef)packed;
    size_t stride = CGImageGetBytesPerRow(image);
    output = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(image)));
    if (stride < 128*4 || output.length < stride*96 ||
        ((const uint8_t *)output.bytes)[stride*48+37*4+1] < 250 ||
        ((const uint8_t *)output.bytes)[stride*48+44*4+3] != 0) return 135;
    return 0;
}

// Only scheduling, prompts and external actions are intercepted. Use the
// production shape renderer, real window view swap and actual undo stacks.
@interface RSEStitchProbe : RSESaveProbe
@property BOOL accept;
@property NSUInteger prompts;
@end
@implementation RSEStitchProbe
- (void)startStitch { [self prepareStitch]; }
- (void)confirmStitch:(NSString *)message button:(NSString *)button then:(dispatch_block_t)accepted {
    self.prompts++;
    if (self.accept) accepted();
}
@end

static int rseSmokeParagraphs(void) {
    RSERecognitionField *field = [[RSERecognitionField alloc] initWithFrame:NSMakeRect(0,0,320,120)];
    field.richText = NO;
    field.string = @"中文\n继续";
    field.recognized = field.string;
    const uint8_t flags[] = {0,0,1,0,0};
    field.plan = [NSData dataWithBytes:flags length:sizeof(flags)];
    NSButton *join = [NSButton buttonWithTitle:@"Join Lines" target:nil action:NULL];
    field.joinButton = join;
    [field setSelectedRange:NSMakeRange(0,0)];
    if (![field.paragraphs isEqual:@"中文继续"] || ![field.string isEqual:@"中文\n继续"]) return 530;
    [field setSelectedRange:NSMakeRange(1,3)];
    if (![field.paragraphs isEqual:@"文继"] || !NSEqualRanges(field.selectedRange,NSMakeRange(1,3))) return 531;
    [field setSelectedRange:NSMakeRange(1,2)];
    if (![field.paragraphs isEqual:@"文\n"]) return 532;
    field.string = @"已改\n内容";
    [field didChangeText];
    if (join.enabled || field.paragraphs || ![field.string isEqual:@"已改\n内容"]) return 533;
    return 0;
}

// Feed deterministic Vision observations through the native/Rust boundary.
// Exercise the actual redacted raster without invoking the machine's OCR
// model, opening a sheet, or touching the user's pasteboard.
static int rseSmokeTable(void) {
    if (!CGRectEqualToRect(rseTableBox(CGRectMake(.125,.5,.25,.25),200,120),CGRectMake(25,30,50,30)) ||
        !CGRectIsEmpty(rseTableBox(CGRectMake(.9,.3,.2,.2),200,120))) return 471;
    CGRect frame = CGRectMake(0,0,200,140);
    CGContextRef input = rseBitmap(200,140);
    if (!input) return 472;
    CGContextClearRect(input,frame);
    CGContextSetRGBFillColor(input,1,0,0,1);
    CGContextFillRect(input,CGRectMake(170,105,20,20));
    id image = CFBridgingRelease(CGBitmapContextCreateImage(input));
    CGContextRelease(input);
    if (!image) return 473;
    RSEMark *cover = rseEffectFixture(RSECover,NSMakePoint(170,15),NSMakePoint(190,35));
    id rendered = rseRenderSelection((__bridge CGImageRef)image,frame,@[cover],nil,nil);
    CGContextRef bitmap = rseTableBitmap((__bridge CGImageRef)rendered);
    if (!bitmap) return 474;
    @try {
        const uint8_t *bytes = CGBitmapContextGetData(bitmap);
        if (!bytes || CGBitmapContextGetBytesPerRow(bitmap) != 800) return 475;
        const uint8_t *masked = bytes + (25*200+180)*4;
        const uint8_t *cutout = bytes + (115*200+180)*4;
        if (masked[0] > 3 || masked[1] > 3 || masked[2] > 3 || masked[3] != 255 ||
            cutout[0] < 252 || cutout[1] < 252 || cutout[2] < 252 || cutout[3] != 255) return 476;
        NSArray *observations = @[
            @[@"数量",@[@120,@10,@40,@20],@[]], @[@"0012",@[@120,@50,@40,@20],@[]],
            @[@"商品",@[@10,@10,@40,@20],@[]], @[@"A \"B\"",@[@10,@50,@40,@20],@[]],
            @[@"甲",@[@10,@90,@40,@20],@[]]
        ];
        NSMutableData *data = [NSMutableData data];
        if (rseBuildTable(bitmap,@[],(__bridge void *)data,rseTableCollect) != 2 || data.length) return 477;
        if (rseBuildTable(bitmap,observations,(__bridge void *)data,rseTableCollect) || !data.length) return 478;
        NSArray *rows = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
        if (![rows isEqual:@[@[@"商品",@"数量"],@[@"A \"B\"",@"0012"],@[@"甲",@""]]]) return 479;
        return 0;
    } @finally {
        CGContextRelease(bitmap);
    }
}

static int rseSmokeStitch(id source) {
    RSEWindow *window = [[RSEWindow alloc] initWithContentRect:NSMakeRect(0,0,800,530)
        styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
    if (!window) return 138;
    window.releasedWhenClosed = NO;
    @try {
        RSEStitchProbe *v = [[RSEStitchProbe alloc] initWithFrame:window.contentView.bounds];
        v.source = source;
        v.applyToPin = ^NSString *(CGImageRef image, NSData *bytes, RSEPinDocument *doc, BOOL sensitive) { return @"fixture"; };
        v.autoresizingMask = NSViewWidthSizable|NSViewHeightSizable;
        [v configure];
        window.contentView = v;
        window.delegate = v;
        [window makeFirstResponder:v];
        RSEMark *red = rseEffectFixture(RSECover,NSMakePoint(10,20),NSMakePoint(20,30));
        red.colour = [NSColor colorWithSRGBRed:1 green:0 blue:0 alpha:1];
        [v commit:red];
        if (window.visible || !v.stitchButton.hidden) return 139;
        [v invoke:RSERegions];
        if (v.stitchButton.hidden || v.stitchButton.enabled) return 140;
        [v stepShape:RSAddArea value:NSMakeRect(10,20,10,10)];
        [v stepShape:RSAddArea value:NSMakeRect(40,20,10,10)];
        [v stepShape:RSRemoveArea value:NSMakeRect(12,22,4,4)];
        [v layoutSubtreeIfNeeded];
        if (!v.stitchButton.enabled || NSWidth(v.stitchButton.frame)<100 ||
            !NSContainsRect(v.bar.bounds,v.stitchButton.frame)) return 141;
        [v invoke:RSECopy]; // direct output still confirms without opening a second document
        if (v.command != RSECopy || v.shapeDraft || !v.shape || v.stitchJob) return 142;
        v.command = RSESelect;
        RSShape *shape = v.shape;
        NSUInteger count = v.history.count;
        [v invoke:RSERegions];
        [v press:v.stitchButton];
        RSEStitchBase *cancelled = v.stitchJob;
        if (!cancelled || !v.working || v.shape != shape || v.history.count != count) return 143;
        [v invoke:RSECancel];
        if (!cancelled.cancelled || [v finishStitch:cancelled image:source] || v.working ||
            window.contentView != v || v.shape != shape || window.parked) return 144;
        [v press:v.stitchButton];
        if (!v.stitchJob || [v finishStitch:v.stitchJob image:source] || window.contentView != v) return 145;
        v.finishStyle = rustshot_finish_preset(4);
        if (!rseSmokeObjectKey(v,@"j",38,NO) || !v.stitchJob) return 146;
        RSEStitchBase *job = v.stitchJob;
        id pixels = rseRenderSelection((__bridge CGImageRef)source,v.selection,v.marks,shape,v.watermark);
        if (!pixels || [v finishStitch:cancelled image:pixels] || ![v finishStitch:job image:pixels]) return 147;
        RSEStitchProbe *out = (RSEStitchProbe *)window.contentView;
        if (!rsfEqual(out.finishStyle,v.finishStyle) || !rsfEnabled(out.finishStyle)) return 558;
        v.finishStyle = rustshot_finish_preset(0);
        if ([v matchesStitch:job]) return 559;
        v.finishStyle = out.finishStyle;
        if (out == v || window.parked != v || out.stitchBase != job || out.overlay || out.displayID ||
            out.marks.count || out.history.count || out.shape || out.watermark || out.hasResultEdits ||
            !NSEqualRects(out.selection,NSMakeRect(0,0,20,10)) || !out.applyToPin ||
            out.stitchButton.hidden || !out.stitchButton.enabled) return 148;
        [out invoke:RSEApplyPin];
        if (out.command != RSEApplyPin) return 149;
        [out invoke:RSECancel]; // pristine result returns to the source with no prompt
        if (window.contentView != v || window.parked != out || v.history.count != count ||
            v.shape != shape || v.marks.firstObject != red || out.prompts) return 150;
        [v press:v.stitchButton];
        if (window.contentView != out || v.stitchJob) return 151;

        // The second source piece started at x=40. Its new origin is x=10.
        RSEMark *black = rseEffectFixture(RSECover,NSMakePoint(13,1),NSMakePoint(18,6));
        [out commit:black];
        NSData *edited = rseWatermarkPixels(out.source,out.selection,out.marks,nil);
        const uint8_t *p = edited.bytes;
        if (edited.length != 800 || p[0] < 250 || p[1] > 5 || p[2] > 5 || p[3] != 255 ||
            p[3*80+3*4+3] || p[3*80+15*4] > 5 || p[3*80+15*4+3] != 255) return 152;
        [out invoke:RSEUndo];
        if (out.marks.count || !out.undone.count || v.history.count != count ||
            !rseDecode(rseEncode(out.source))) return 153;
        [out invoke:RSERedo];
        [out invoke:RSESave];
        [out invoke:RSEStitch]; // decline the warning that new masks stay on the result
        if (out.command != RSESave || out.prompts != 1 || window.contentView != out) return 154;
        out.accept = YES;
        [out press:out.stitchButton];
        if (window.contentView != v || window.parked != out || ![v matchesStitch:job]) return 155;
        [v invoke:RSECopy];
        [v invoke:RSECancel];
        if (v.prompts != 2 || v.command != RSESelect || window.contentView != v) return 156;
        [v invoke:RSERecognize];
        [v invoke:RSECode];
        if (v.prompts != 4 || v.command != RSESelect || window.parked != out) return 163;
        v.accept = YES;
        [v invoke:RSERecognize];
        if (v.prompts != 5 || v.command != RSERecognize) return 164;
        [v invoke:RSECode];
        if (v.prompts != 6 || v.command != RSECode) return 165;
        v.accept = NO;
        [v invoke:RSETable];
        if (v.prompts != 7 || v.command != RSECode || window.parked != out) return 480;
        v.accept = YES;
        [v invoke:RSETable];
        if (v.prompts != 8 || v.command != RSETable) return 481;
        v.accept = NO;
        [v invoke:RSEStitch];
        if (window.contentView != out || out.marks.firstObject != black || out.history.count != 1) return 157;
        [out invoke:RSEStitch];
        [v commit:rseEffectFixture(RSECover,NSMakePoint(40,20),NSMakePoint(50,30))];
        if ([v matchesStitch:job] || [v switchCanvas:out]) return 158;
        [v invoke:RSEStitch]; // decline replacement
        if (v.prompts != 9 || v.working || window.parked != out) return 159;
        v.accept = YES;
        [v invoke:RSEStitch];
        if (!v.stitchJob || [v finishStitch:v.stitchJob image:nil] || window.parked != out) return 160;
        [v invoke:RSEUndo];
        if (![v matchesStitch:job]) return 161;
        [v invoke:RSEStitch];
        if (window.contentView != out || out.marks.firstObject != black || window.visible) return 162;
        out.working = out.rendering = YES;
        [out invoke:RSECancel];
        if (!out.renderCancelled || !out.working || [out acceptRender] || out.working ||
            window.contentView != out || window.parked != v) return 166;
        [out invoke:RSEStitch];
        v.working = v.rendering = YES;
        if ([v windowShouldClose:window] || !v.renderCancelled || [v acceptRender] ||
            window.contentView != v || window.parked != out || !out.hasResultEdits) return 167;
        return 0;
    } @finally {
        [window close];
    }
}

static void rseSmokeShiftDrag(RSECanvas *v, CGPoint start, CGPoint end) {
    NSPoint location = rseLassoEvent(v,NSEventTypeLeftMouseDown,start.x,start.y).locationInWindow;
    [v mouseDown:[NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:location
        modifierFlags:NSEventModifierFlagShift timestamp:0 windowNumber:0 context:nil
        eventNumber:1 clickCount:1 pressure:1]];
    // The final position may arrive only on mouseUp, after Shift is released.
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,end.x,end.y)];
}

static int rseSmokeMarquee(id source) {
    RSESaveProbe *v = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,880,620)];
    v.source = source;
    [v configure];
    NSRect crop = NSMakeRect(20,20,550,390);
    v.selection = crop;
    RSEMark *a = rseEffectFixture(RSEBox,CGPointMake(70,85),CGPointMake(124,125));
    RSEMark *b = rseEffectFixture(RSELine,CGPointMake(180,105),CGPointMake(250,105));
    RSEMark *c = rseEffectFixture(RSEBox,CGPointMake(200,190),CGPointMake(260,240));
    RSEMark *vertical = rseEffectFixture(RSELine,CGPointMake(280,80),CGPointMake(360,160));
    for (int i=0; i<3; ++i) vertical = rseTurned(@[vertical],RSEObjectRight15).firstObject;
    RSEMark *clipped = rseEffectFixture(RSEBox,CGPointMake(8,210),CGPointMake(45,245));
    RSEMark *sibling = rseEffectFixture(RSEBox,CGPointMake(410,210),CGPointMake(435,240));
    RSEMark *hidden = rseEffectFixture(RSEBox,CGPointMake(475,205),CGPointMake(510,241));
    sibling.groupPath = hidden.groupPath = @[@100];
    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(473,208),CGPointMake(495,220));
    for (RSEMark *m in @[a,b,c,vertical,clipped,sibling,hidden,cover]) [v commit:m];
    [v invoke:RSEEdit];
    [v layoutSubtreeIfNeeded];
    NSArray *before = v.marks;
    NSUInteger depth = v.history.count;
    CGImageRef input = (__bridge CGImageRef)source;
    NSData *pixels = rseFinishPixels(rseRender(input,crop,before));
    NSMenuItem *stale = [v.objectMenu itemWithTag:RSEObjectSelectAll];
    if (before.count != 8 || !stale.enabled || !pixels || v.picked) return 960;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,266,145)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,40,55)];
    if (!v.editingDrag || v.marquee.selected.count != 2 || v.picked || v.preview || v.marks != before ||
        ![pixels isEqual:rseFinishPixels(rseRender(input,crop,v.marks))]) return 961;
    CGContextRef ctx = rseBitmap(640,480);
    if (!ctx) return 962;
    CGContextClearRect(ctx,CGRectMake(0,0,640,480));
    rseDrawMarquee(ctx,v.marquee,1);
    CGContextFlush(ctx);
    const uint8_t *bytes = CGBitmapContextGetData(ctx);
    NSUInteger painted = 0;
    for (NSUInteger i=3; i<640*480*4; i+=4) if (bytes[i]) ++painted;
    CGContextRelease(ctx);
    if (painted < 18000 || painted > 25000) return 963;
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,40,55)];
    [v chooseObjectAction:stale];
    if (v.marquee || v.editingDrag || ![v.picks isEqualToArray:@[a,b]] || v.history.count != depth ||
        !NSEqualRects(v.selection,crop)) return 964;
    // A real object hit still moves the whole selection in a single edit.
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,70,105)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,80,115)];
    if (v.history.count != depth+1 || !CGPointEqualToPoint(v.marks[0].offset,CGPointMake(10,10)) ||
        !CGPointEqualToPoint(v.marks[1].offset,CGPointMake(10,10)) || v.marks[2] != c) return 965;
    [v invoke:RSEUndo];
    if (![v.marks isEqualToArray:before] || ![v.picks isEqualToArray:@[a,b]]) return 966;
    [v editObjects:RSEObjectGroup];
    rseSmokeShiftDrag(v,CGPointMake(48,70),CGPointMake(253,137));
    if (v.picked || !v.marks[0].groupPath.count) return 967; // group toggled only once
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,32,62)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,75,90)];
    if (v.picks.count != 2 || v.picks[1] != v.marks[1]) return 968;
    rseSmokeShiftDrag(v,CGPointMake(170,182),CGPointMake(270,255));
    if (v.picks.count != 3 || v.picked != c) return 969;
    [v editObjects:RSEObjectGroup];
    [v pickAt:CGPointMake(70,105) doubleClick:YES];
    if (v.groupScope.count != 1 || v.picks.count != 2) return 970;
    [v chooseObjectAction:[v.objectMenu itemWithTag:RSEObjectSelectAll]];
    if (v.picks.count != 3 || v.picked != v.marks[2]) return 971;
    [v editObjects:RSEObjectExit];
    if (v.groupScope.count || !rseSmokeObjectKey(v,@"a",0,NO) || v.picks.count != 4 ||
        v.picked != vertical || !NSEqualRects(v.selection,crop) || v.history.count != depth+2) return 972;
    [v editKey:53 shift:NO];
    // The rotated diagonal now runs vertically. Its old bounds must not hit.
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,264,90)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,280,115)];
    if (v.picked) return 973;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,295,86)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,329,118)];
    if (v.picks.count != 1 || v.picked != vertical) return 974;
    for (int i=0; i<3; ++i) {
        [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,40,55)];
        [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,266,145)];
        if (v.marquee.selected.count != 3 || v.picked != vertical) return 975;
        if (!i) [v editKey:53 shift:NO];
        else if (i == 1) [v rightMouseDown:nil];
        else [v windowDidResignKey:nil];
        [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,266,145)];
        if (v.marquee || v.editingDrag || v.picked != vertical || v.history.count != depth+2) return 976;
    }
    rseSmokeShiftDrag(v,CGPointMake(295,86),CGPointMake(296,86));
    if (v.picked != vertical || v.marquee || v.editingDrag) return 980;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,295,86)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,296,86)];
    if (v.picked || v.marquee || v.editingDrag || v.history.count != depth+2) return 981;
    [v invoke:RSERegions];
    [v stepShape:RSRemoveArea value:NSMakeRect(314,149,12,15)];
    if (![v finishShape]) return 977;
    [v invoke:RSEEdit];
    RSShape *shape = v.shape;
    depth = v.history.count;
    if (!shape || !rseSmokeObjectKey(v,@"a",0,NO) || v.shape != shape || v.history.count != depth ||
        !NSEqualRects(v.selection,crop) || ![v.picks isEqualToArray:@[v.marks[0],v.marks[1],v.marks[2]]]) return 978;
    [v invoke:RSESelect];
    if (!rseSmokeObjectKey(v,@"a",0,NO) || v.shape || !NSEqualRects(v.selection,v.full)) return 979;
    puts("Annotation marquee selection, scoped Select All and protected groups passed.");
    return 0;
}

static void rseSmokeTurnKey(RSECanvas *v, NSString *key, unsigned short code) {
    NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:NSEventModifierFlagOption timestamp:0 windowNumber:0 context:nil
        characters:key charactersIgnoringModifiers:key isARepeat:NO keyCode:code];
    [v keyDown:event];
}

static int rseSmokeRotationAxis(id source) {
    RSEMark *a = rseEffectFixture(RSEBox,CGPointMake(130,100),CGPointMake(206,134));
    RSEMark *b = rseEffectFixture(RSEBox,CGPointMake(260,180),CGPointMake(284,202));
    a = rseTurned(@[a],RSEObjectLeft15).firstObject;
    a.groupPath = b.groupPath = @[@1];
    NSArray<RSEMark *> *pair = @[a,b];
    CGPoint axis = rseInkCenter(CGRectUnion(rseInkBounds(a),rseInkBounds(b)));
    NSArray<RSEMark *> *once = rseTurned(pair,RSEObjectRight15);
    if (once.count != 2 || once[0].rotation || once[1].rotation != 15 ||
        once[0].rotationCount != 2) return 944;
    NSArray<RSEMark *> *twice = rseTurned(once,RSEObjectRight15);
    NSArray<RSEMark *> *back = rseTurned(rseTurned(twice,RSEObjectLeft15),RSEObjectLeft15);
    CGRect crop = CGRectMake(50,30,360,300);
    RSEPinDocument *doc = rseBuildPinDocument((__bridge CGImageRef)source,crop,once,RSEPinDocumentLimit);
    NSArray<RSEMark *> *reopened = rseTurned(doc.marks,RSEObjectRight15);
    if (twice.count != 2 || back.count != 2 || reopened.count != 2) return 945;
    for (NSUInteger i=0; i<2; ++i) {
        CGPoint start = CGPointApplyAffineTransform(pair[i].start,rsePlacement(pair[i]));
        CGPoint d = rseaAdd(start,axis,-1);
        CGPoint expected = CGPointMake(axis.x+d.x*cos(M_PI/6)-d.y*.5,axis.y+d.x*.5+d.y*cos(M_PI/6));
        if (rseaDist(CGPointApplyAffineTransform(twice[i].start,rsePlacement(twice[i])),expected) > .0001 ||
            rseaDist(CGPointApplyAffineTransform(back[i].start,rsePlacement(back[i])),start) > .0001 ||
            back[i].rotation != pair[i].rotation) return 946;
        CGPoint pinned = CGPointApplyAffineTransform(reopened[i].start,rsePlacement(reopened[i]));
        if (rseaDist(rseaAdd(pinned,crop.origin,1),expected) > .0001) return 947;
        RSEMark *larger = rseScaledMark(once[i],CGPointZero,1.1,1.1,YES,YES);
        if (rseaDist(larger.rotationPivot,rseaAdd(CGPointZero,axis,1.1)) > .0001) return 948;
    }
    // The font rounds 15.4 to 15 px. Its remeasured ink still shares
    // the rectangle's axis, and resetting restores both scaled centers.
    RSEMark *label = rseEffectFixture(RSEText,CGPointMake(125,126),CGPointMake(125,126));
    label.label = @"Group";
    label.fontSize = 14;
    label.groupPath = b.groupPath;
    pair = @[b,label];
    NSArray<RSEMark *> *upright = rseTurned(pair,RSEObjectRight90);
    NSArray<RSEMark *> *scaled = @[rseScaledMark(upright[0],CGPointZero,1.1,1.1,YES,YES),
                                   rseScaledMark(upright[1],CGPointZero,1.1,1.1,YES,YES)];
    if (rseaDist(scaled[0].rotationPivot,scaled[1].rotationPivot) > .0001) return 949;
    back = rseTurned(scaled,RSEObjectResetAngle);
    if (back.count != 2) return 950;
    for (NSUInteger i=0; i<2; ++i) {
        CGPoint center = rseaAdd(CGPointZero,rseInkCenter(rseInkBounds(pair[i])),1.1);
        if (back[i].rotationCount || back[i].rotation ||
            rseaDist(rseInkCenter(rseInkBounds(back[i])),center) > .0001) return 951;
    }
    return 0;
}

#import "macos_editor_rotation_smoke.h"

static int rseSmokeRotation(id source) {
    int axis = rseSmokeRotationAxis(source);
    if (axis) return axis;
    int control = rseSmokeTurnControl(source);
    if (control) return control;
    RSECanvas *angles = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    angles.source = source;
    angles.overlay = YES;
    [angles configure];
    int panel = [angles smokeAnglePanel];
    if (panel) return panel;
    RSESaveProbe *v = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    v.source = source;
    [v configure];
    CGRect crop = CGRectMake(20,10,128,96);
    v.selection = crop;
    RSEMark *box = rseEffectFixture(RSEBox,CGPointMake(44,42),CGPointMake(108,66));
    box.weight = 4;
    box.offset = CGPointMake(8,4);
    box.colour = [NSColor colorWithSRGBRed:1 green:0 blue:0 alpha:1];
    [v commit:box];
    [v invoke:RSEEdit];
    [v pickAt:CGPointMake(60,46) doubleClick:NO];
    [v finishDrag:YES];
    NSMenuItem *old = [v.objectMenu itemWithTag:RSEObjectRight90];
    if (!old.enabled || [v.objectMenu itemWithTag:RSEObjectResetAngle].enabled) return 920;
    rseSmokeTurnKey(v,@"]",30);
    [v chooseObjectAction:old]; // the menu predates the turn
    if (v.picked.rotation != 15 || v.history.count != 2 || box.rotation) return 921;
    rseSmokeTurnKey(v,@"[",33);
    if (v.picked.rotation || v.history.count != 3) return 922;
    [v chooseObjectAction:[v.objectMenu itemWithTag:RSEObjectRight90]];
    RSEMark *turned = v.picked;
    NSData *red = rseWatermarkPixels(source,crop,v.marks,nil);
    if (turned.rotation != 90 || !rseGripLayout(v.picks).oriented ||
        !CGRectEqualToRect(rseInkBounds(turned),CGRectMake(70,24,28,68)) ||
        !rseEffectPixel(red,52,29,255,0,0) || !rseEffectPixel(red,40,36,255,255,255) ||
        rsePick(v.marks,CGPointMake(72,39),0) != turned || rsePick(v.marks,CGPointMake(60,46),0)) return 923;
    [v invoke:RSEUndo];
    if (v.picked.rotation || !rseHit(v.picked,CGPointMake(60,46),0)) return 924;
    [v invoke:RSERedo];
    if (v.picked != turned || ![red isEqual:rseWatermarkPixels(source,crop,v.marks,nil)]) return 925;
    rseSmokeTurnKey(v,@"0",29);
    if (v.picked.rotation || !rseEffectPixel(rseWatermarkPixels(source,crop,v.marks,nil),40,36,255,0,0))
        return 926;

    // Clear a part of the stroke before and after the turn. Both holes
    // follow the geometry through Reset, without changing the original.
    RSEEraseJob *cut = [[RSEEraseJob alloc] initWithMarks:@[box] crop:crop shape:nil diameter:8 local:YES];
    [cut extend:CGPointMake(64,46)];
    NSArray<RSEMark *> *spin = rseTurned(cut.preview,RSEObjectRight90);
    if (!spin.firstObject.cut || rseHit(spin.firstObject,CGPointMake(96,38),0) ||
        !rseEffectPixel(rseWatermarkPixels(source,crop,spin,nil),76,28,255,255,255)) return 927;
    cut = [[RSEEraseJob alloc] initWithMarks:spin crop:crop shape:nil diameter:8 local:YES];
    [cut extend:CGPointMake(72,42)];
    NSArray<RSEMark *> *reset = rseTurned(cut.preview,RSEObjectResetAngle);
    if (reset.firstObject.cut.depth != 2 || rseHit(reset.firstObject,CGPointMake(68,70),0) ||
        rseHit(reset.firstObject,CGPointMake(64,46),0) || !rseHit(reset.firstObject,CGPointMake(82,46),0) ||
        !rseHit(box,CGPointMake(64,46),0)) return 928;

    RSEMark *text = rseEffectFixture(RSEText,CGPointMake(65,49),CGPointMake(65,49));
    text.fontSize = 14;
    text.label = @"AO";
    [v commit:text];
    v.picks = v.marks;
    [v editObjects:RSEObjectGroup];
    if (!v.picked.groupPath.count || v.picks.count != 2) return 929;
    NSArray *original = v.marks;
    NSUInteger steps = v.history.count;
    [v editObjects:RSEObjectRight90];
    if (v.picks.count != 2 || v.history.count != steps+1 || v.marks[0].rotation != 90 ||
        v.marks[1].rotation != 90 || !rseHit(v.marks[1],rseInkCenter(rseInkBounds(v.marks[1])),0)) return 930;
    [v invoke:RSEUndo];
    if (![v.marks isEqualToArray:original] || v.picks.count != 2) return 931;
    [v invoke:RSERedo];
    CGImageRef input = (__bridge CGImageRef)source;
    RSEPinDocument *doc = nil;
    id flat = rsePinPixels(input,crop,v.marks,nil,nil,(RSFStyle){0},RSEPin,NO,RSEPinDocumentLimit,&doc);
    if (!flat || doc.marks.count != 2 || doc.marks[1].rotation != 90 ||
        ![rseFinishPixels(flat) isEqual:rseFinishPixels(rseRender(input,crop,v.marks))]) return 932;
    RSESaveProbe *pin = [[RSESaveProbe alloc] initWithFrame:v.frame];
    pin.source = flat;
    pin.applyToPin = ^NSString *(CGImageRef image, NSData *png, RSEPinDocument *doc, BOOL sensitive) { return nil; };
    [pin configure];
    if (!rseResumePin(pin,doc)) return 933;
    [pin pickAt:CGPointMake(52,29) doubleClick:NO];
    [pin finishDrag:YES];
    if (pin.picks.count != 2 || ![pin.objectMenu itemWithTag:RSEObjectResetAngle].enabled) return 934;
    [pin editObjects:RSEObjectResetAngle];
    if (pin.marks[0].rotation || pin.marks[1].rotation ||
        ![rseFinishPixels(rseRender((__bridge CGImageRef)pin.source,pin.full,pin.marks))
          isEqual:rseFinishPixels(rseRender(input,crop,original))]) return 935;

    // Rotated endpoints and polyline vertices are edited in source axes.
    RSEMark *line = rseEffectFixture(RSELine,CGPointMake(54,58),CGPointMake(114,58));
    RSEMark *vertical = rseTurned(@[line],RSEObjectRight90).firstObject;
    RSEGripLayout layout = rseGripLayout(@[vertical]);
    RSEMark *longer = rseChangeEndpoint(vertical,NO,CGPointMake(84,96));
    if (!layout.endpoints || rseaDist(layout.start,CGPointMake(84,28)) > .01 ||
        !longer || rseaDist(rseGripLayout(@[longer]).end,CGPointMake(84,96)) > .01) return 936;
    RSEMark *poly = rseEffectFixture(RSEPolyline,CGPointMake(54,38),CGPointMake(114,78));
    poly.path = [@[[NSValue valueWithPoint:CGPointMake(114,38)],[NSValue valueWithPoint:poly.end]] mutableCopy];
    RSEMark *corner = rseTurned(@[poly],RSEObjectLeft90).firstObject;
    if (rseaDist(rseVertex(corner,1),CGPointMake(64,28)) > .01 ||
        !rseHit(corner,CGPointMake(64,52),1)) return 937;

    [v invoke:RSEUndo]; // group is horizontal again
    [v invoke:RSEUndo]; // ungroup
    [v invoke:RSEUndo]; // remove the label
    if (v.marks.count != 1 || v.marks.firstObject.rotation) return 938;
    RSEMark *plain = v.marks.firstObject;
    for (NSNumber *kind in @[@(RSECover),@(RSEMosaic),@(RSEBlur)]) {
        RSEMark *guard = rseEffectFixture(kind.integerValue,CGPointMake(69,29),CGPointMake(76,40));
        [v commit:guard];
        v.picks = @[plain];
        steps = v.history.count;
        [v editObjects:RSEObjectRight90]; // destination would touch the guard
        if (v.history.count != steps || v.marks[0] != plain || v.marks[1] != guard ||
            !rseEffectPixel(rseWatermarkPixels(source,crop,v.marks,nil),52,24,0,0,0)) return 939;
        v.picks = @[guard];
        [v editObjects:RSEObjectRight15];
        if (v.history.count != steps || guard.rotation) return 940;
        [v invoke:RSEUndo];
    }
    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(56,40),CGPointMake(65,50));
    [v commit:cover];
    v.picks = @[plain]; // a stale selection cannot turn ink out from under a cover
    steps = v.history.count;
    [v editObjects:RSEObjectRight90];
    if ([v.objectMenu itemWithTag:RSEObjectRight90].enabled || v.history.count != steps ||
        v.marks[0] != plain || !rseEffectPixel(rseWatermarkPixels(source,crop,v.marks,nil),40,36,0,0,0))
        return 943;
    [v invoke:RSEUndo];
    [v invoke:RSERegions]; // starts with the explicit non-full crop
    [v stepShape:RSRemoveArea value:NSMakeRect(69,29,7,11)];
    if (![v finishShape]) return 941;
    [v invoke:RSEEdit];
    v.picks = @[plain];
    steps = v.history.count;
    [v editObjects:RSEObjectRight90];
    if (!rseCanTurn(v) || v.history.count != steps || v.marks.firstObject != plain) return 942;
    puts("Annotation rotation, reset, protected areas and layered pins passed.");
    return 0;
}

#import "macos_editor_vertices_smoke.h"

// Drive the production V-tool, object menu and pin reconstruction on a real
// offscreen canvas. The two lines cross an unrelated layer in the paint stack.
// Keep production dispatch, text validation and undo. Only presentation of
// the two sheets is intercepted so there is no window or clipboard traffic.
@interface RSEAnnotationProbe : RSECanvas
@property(copy) dispatch_block_t approval;
@property(copy) NSString *notice;
@property(strong) RSETextForm *form;
@end
@implementation RSEAnnotationProbe
- (void)confirmCanvasAction:(NSString *)title message:(NSString *)message
                     button:(NSString *)button then:(dispatch_block_t)accepted {
    self.notice = message;
    self.approval = accepted;
}
- (void)approveClear {
    dispatch_block_t accepted = self.approval;
    self.approval = nil;
    if (accepted) accepted();
}
- (void)editText:(RSEMark *)mark replacing:(BOOL)editing press:(RSETextPress *)press {
    self.form = editing ? [self textFormFor:mark replacing:YES press:press] : nil;
}
@end

static NSEvent *rseAnnotationKey(unsigned short code, NSEventModifierFlags flags, BOOL repeat) {
    unichar key = code == 120 ? NSF2FunctionKey : code == 117 ? NSDeleteFunctionKey : 0x7f;
    NSString *chars = [NSString stringWithCharacters:&key length:1];
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags
        timestamp:0 windowNumber:0 context:nil characters:chars charactersIgnoringModifiers:chars
        isARepeat:repeat keyCode:code];
}

static int rseSmokeAnnotationShortcuts(id source) {
    RSEAnnotationProbe *v = [[RSEAnnotationProbe alloc] initWithFrame:NSMakeRect(0,0,880,620)];
    v.source = source;
    [v configure];
    [v invoke:RSEEdit];
    RSEMark *one = rseEffectFixture(RSEText,NSMakePoint(80,80),NSMakePoint(80,80));
    one.label = @"One";
    RSEMark *two = rseEffectFixture(RSEText,NSMakePoint(240,130),NSMakePoint(240,130));
    two.label = @"Two";
    v.marks = @[one,two];
    v.picks = @[one];
    [v refresh];
    [v layoutSubtreeIfNeeded];
    RSEBarButton *button = (RSEBarButton *)[v visibleCommand:RSEBarEditText];
    NSMenuItem *stale = [v.objectMenu itemWithTag:RSEBarEditText];
    if (!button.image || !button.enabled || !stale.enabled || ![button.toolTip containsString:@"F2"]) return 3400;
    [v pressStripButton:button];
    if (![v.form.input.string isEqual:@"One"] || [v.form result:NSModalResponseCancel] || v.history.count) return 3401;
    v.form = nil;
    v.picks = @[two];
    [v refresh];
    [v layoutSubtreeIfNeeded];
    [v pressStripButton:button];
    [v chooseAnnotationCommand:stale];
    [v keyDown:rseAnnotationKey(120,NSEventModifierFlagFunction,YES)];
    if (v.form || v.history.count) return 3402;
    NSEvent *f2 = rseAnnotationKey(120,NSEventModifierFlagFunction,NO);
    [v keyDown:f2];
    if (![v.form.input.string isEqual:@"Two"]) return 3403;
    v.form.input.string = @"Three";
    [v.form refreshDraft:nil];
    [v applyText:[v.form result:NSModalResponseOK] replacing:two];
    if (v.history.count != 1 || ![v.picked.label isEqual:@"Three"] || v.marks.firstObject != one) return 3404;
    [v invoke:RSEUndo];
    if (v.marks.lastObject != two) return 3405;
    v.form = nil;
    v.picks = @[one,two];
    [v keyDown:f2];
    if (v.form) return 3406;
    v.picks = @[two];
    [v commitRectangle:NSMakeRect(0,0,128,96)];
    [v keyDown:f2];
    if (v.form || v.canReopenText) return 3424;
    [v commitRectangle:v.full];
    RSEMark *cover = rseEffectFixture(RSECover,NSMakePoint(12,12),NSMakePoint(44,40));
    RSEMark *masked = [one copy];
    masked.start = masked.end = NSMakePoint(18,18);
    v.marks = @[masked,cover];
    v.picks = @[masked];
    [v keyDown:f2];
    if (v.form || [v.objectMenu itemWithTag:RSEBarEditText].enabled) return 3407;

    RSEAnnotationProbe *w = [[RSEAnnotationProbe alloc] initWithFrame:NSMakeRect(0,0,420,360)];
    w.overlay = YES;
    w.source = source;
    [w configure];
    [w commitRectangle:w.full];
    [w invoke:RSEEdit];
    RSEMark *child = [one copy];
    child.groupPath = @[@10,@20];
    RSEMark *nested = [two copy];
    nested.groupPath = @[@10,@20,@30];
    RSEMark *sibling = rseEffectFixture(RSELine,NSMakePoint(130,210),NSMakePoint(300,210));
    sibling.groupPath = @[@10];
    RSEMark *lens = rseEffectFixture(RSELens,NSMakePoint(80,12),NSMakePoint(112,48));
    RSEMark *light = rseEffectFixture(RSESpotlight,NSMakePoint(90,50),NSMakePoint(120,80));
    NSArray *original = @[cover,child,sibling,nested,lens,light];
    w.marks = original;
    w.picks = @[child];
    [w keyDown:f2];
    if (w.form) return 3408; // cannot reach inside a closed group
    w.groupScope = child.groupPath;
    [w refresh];
    [w layoutSubtreeIfNeeded];
    [w chooseAnnotationCommand:[w.objectMenu itemWithTag:RSEBarEditText]];
    if (![w.form.input.string isEqual:@"One"] || ![w visibleCommand:RSEBarEditText].enabled ||
        !NSContainsRect(w.bounds,w.captureBar.properties.frame)) return 3409;
    w.form = nil;
    w.picks = @[child,nested];
    NSEvent *clear = rseAnnotationKey(51,NSEventModifierFlagShift,NO);
    [w keyDown:rseAnnotationKey(117,NSEventModifierFlagShift,YES)];
    if (w.approval || w.history.count) return 3410;
    [w keyDown:clear];
    if (!w.approval || ![w.notice containsString:@"⌘Z"] || w.history.count) return 3411;
    w.approval = nil; // cancel the confirmation
    NSMenuItem *group = [w.objectMenu itemWithTag:RSEBarClearMarks];
    [w chooseAnnotationCommand:group];
    if (!w.approval) return 3412;
    w.groupScope = @[@10];
    [w approveClear];
    [w chooseAnnotationCommand:group];
    if (w.approval || w.history.count || ![w.marks isEqualToArray:original]) return 3413;
    w.groupScope = child.groupPath;
    [w keyDown:rseAnnotationKey(117,NSEventModifierFlagFunction|NSEventModifierFlagShift,NO)];
    [w approveClear];
    NSArray *outside = @[cover,sibling,lens,light];
    if (![w.marks isEqualToArray:outside] || ![w.groupScope isEqual:@[@10]] ||
        w.picked || w.history.count != 1) return 3414;
    [w invoke:RSEUndo];
    if (![w.marks isEqualToArray:original] || ![w.groupScope isEqual:child.groupPath] ||
        ![w.picks isEqualToArray:@[child,nested]]) return 3415;
    [w invoke:RSERedo];
    if (![w.marks isEqualToArray:outside] || w.history.count != 1) return 3416;
    [w invoke:RSEArrow];
    [w commitRectangle:NSMakeRect(0,0,160,120)];
    NSMenuItem *whole = [w.captureMoreMenu itemWithTag:RSEBarClearMarks];
    if (!whole.enabled) return 3417;
    [w chooseAnnotationCommand:whole];
    [w commitRectangle:NSMakeRect(0,0,128,96)];
    [w approveClear];
    if (w.history.count != 1) return 3418;
    [w chooseAnnotationCommand:[w.captureMoreMenu itemWithTag:RSEBarClearMarks]];
    [w approveClear];
    if (w.history.count != 2 || ![w.marks isEqualToArray:@[cover]] ||
        [w.captureMoreMenu itemWithTag:RSEBarClearMarks].enabled) return 3419;
    id output = rseFinalPixels((__bridge CGImageRef)source,w.selection,w.marks,nil,nil,(RSFStyle){0},RSESave);
    NSData *pixels = rseFinishPixels(rseDecode(rseEncode(output)));
    if (!rseEffectPixel(pixels,24,24,0,0,0) || !rseEffectPixel(pixels,104,64,255,255,255)) return 3420;
    [w invoke:RSEUndo];
    if (![w.marks isEqualToArray:outside] || !NSEqualRects(w.selection,NSMakeRect(0,0,128,96))) return 3421;
    [w invoke:RSERedo];
    if (![w.marks isEqualToArray:@[cover]]) return 3422;
    for (NSNumber *tag in @[@(RSEMosaic),@(RSEMosaicBrush),@(RSEBlur),@(RSEBlurBrush),@(RSELocalFill),@(RSEFillBrush)]) {
        RSEMark *mask = rseEffectFixture(tag.integerValue,NSMakePoint(22,46),NSMakePoint(45,72));
        w.marks = @[mask,one,cover];
        if (![w.marksAfterClear isEqualToArray:@[mask,cover]]) return 3423;
    }
    puts("Annotation shortcuts cleared scoped marks, preserved privacy layers and reopened single text with F2.");
    return 0;
}

static int rseSmokeGroups(id source) {
    RSESaveProbe *v = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    v.source = source;
    [v configure];
    RSEMark *a = rseEffectFixture(RSELine,NSMakePoint(30,50),NSMakePoint(170,50));
    a.weight = 4;
    a.colour = [NSColor colorWithSRGBRed:1 green:0 blue:0 alpha:1];
    RSEMark *b = rseEffectFixture(RSELine,NSMakePoint(80,25),NSMakePoint(80,75));
    b.weight = 4;
    b.colour = [NSColor colorWithSRGBRed:0 green:0 blue:1 alpha:1];
    RSEMark *c = rseEffectFixture(RSELine,NSMakePoint(30,110),NSMakePoint(170,110));
    RSEMark *d = rseEffectFixture(RSEBox,NSMakePoint(30,170),NSMakePoint(170,220));
    for (RSEMark *mark in @[a,b,c,d]) [v commit:mark];
    [v invoke:RSEEdit];
    NSPoint first = NSMakePoint(50,50), third = NSMakePoint(50,110), fourth = NSMakePoint(50,170);
    [v pickAt:first doubleClick:NO];
    [v finishDrag:YES];
    [v pickAt:third doubleClick:NO toggle:YES];
    NSMenuItem *make = [v.objectMenu itemWithTag:RSEObjectGroup];
    if (!make.enabled || !rseSmokeObjectKey(v,@"g",5,NO) || v.history.count != 5 ||
        v.marks[0].groupPath.count != 1 || ![v.marks[0].groupPath isEqual:v.marks[2].groupPath] ||
        v.marks[1] != b || a.groupPath || c.groupPath || !rseSmokeCrossing(v,0,255)) return 810;
    [v editKey:53 shift:NO];
    [v pickAt:third doubleClick:NO];
    [v dragPickTo:NSMakePoint(60,120)];
    [v finishDrag:YES];
    if (v.picks.count != 2 || v.marks[1] != b || v.marks[3] != d ||
        !NSEqualPoints(v.marks[0].offset,NSMakePoint(10,10)) ||
        !NSEqualPoints(v.marks[2].offset,v.marks[0].offset)) return 811;
    [v invoke:RSEUndo];
    [v pickAt:first doubleClick:NO toggle:YES];
    if (v.picked) return 812;
    [v pickAt:first doubleClick:NO toggle:YES];
    [v pickAt:fourth doubleClick:NO toggle:YES];
    if (v.picks.count != 3) return 813;
    [v chooseObjectAction:make]; // stale menu
    if (v.history.count != 5) return 814;
    [v chooseObjectAction:[v.objectMenu itemWithTag:RSEObjectGroup]];
    NSArray *nested = v.marks;
    NSArray *path = v.marks[0].groupPath;
    if (path.count != 2 || v.marks[3].groupPath.count != 1 || ![path[0] isEqual:v.marks[3].groupPath[0]] ||
        ![v.marks[2].groupPath isEqual:path] || !rseGroupTree(v.marks,NULL) || !rseSmokeCrossing(v,0,255)) return 815;
    [v pickAt:first doubleClick:YES];
    if (v.groupScope.count != 1 || v.picks.count != 2 || v.picked != v.marks[0]) return 816;
    [v chooseObjectAction:[v.objectMenu itemWithTag:RSEObjectEnter]];
    if (![v.groupScope isEqual:path] || v.picks.count != 1 || v.picked != v.marks[0] ||
        v.history.count != 6 || rseGroupHit(v,NSMakePoint(80,50)) != v.marks[0] ||
        rseGroupHit(v,fourth)) return 817;
    [v editKey:124 shift:YES];
    if (v.marks[0].offset.x != 10 || v.marks[2].offset.x || ![v.picked.groupPath isEqual:path]) return 818;
    [v invoke:RSEUndo];
    if (![v.groupScope isEqual:path] || v.picks.count != 1 || v.marks != nested) return 819;
    [v editObjects:RSEObjectCopy];
    [v editKey:53 shift:NO];
    if (v.groupScope.count != 1 || v.picks.count != 2) return 820;
    [v editKey:53 shift:NO];
    if (v.groupScope.count || v.picks.count != 3 || v.history.count != 6) return 821;
    [v editObjects:RSEObjectPaste];
    if (v.marks.count != 5 || v.picked.groupPath.count || v.picks.count != 1) return 822;
    [v invoke:RSEUndo];
    [v editObjects:RSEObjectDuplicate];
    if (v.marks.count != 7 || v.picks.count != 3 || v.marks[4].groupPath.count != 2 ||
        [v.marks[4].groupPath[0] isEqual:path[0]] || [v.marks[4].groupPath[1] isEqual:path[1]] ||
        ![v.marks[4].groupPath isEqual:v.marks[5].groupPath] ||
        ![v.marks[4].groupPath[0] isEqual:v.marks[6].groupPath.firstObject]) return 823;
    [v editObjects:RSEObjectDelete];
    if (![v.marks isEqual:nested] || v.picked) return 824;
    [v invoke:RSEUndo];
    [v invoke:RSEUndo];
    if (!rseSmokeObjectKey(v,@"G",5,YES) || v.marks[0].groupPath.count != 1 ||
        v.marks[3].groupPath.count || ![v.marks[0].groupPath.firstObject isEqual:path[1]]) return 825;
    [v invoke:RSEUndo];
    [v invoke:RSERedo];
    if (v.marks[0].groupPath.count != 1 || v.marks[3].groupPath.count) return 826;
    [v invoke:RSEUndo];
    RSEPinDocument *document = nil;
    CGRect crop = CGRectMake(10,10,210,230);
    id flat = rsePinPixels((__bridge CGImageRef)source,crop,v.marks,nil,nil,(RSFStyle){0},
                            RSEPin,NO,RSEPinDocumentLimit,&document);
    if (!flat || document.marks.count != 4 || ![document.marks[0].groupPath isEqual:path] ||
        ![rseFinishPixels(flat) isEqual:rseFinishPixels(rseRender((__bridge CGImageRef)source,crop,nested))]) return 827;
    RSESaveProbe *pin = [[RSESaveProbe alloc] initWithFrame:v.frame];
    pin.source = flat;
    pin.applyToPin = ^NSString *(CGImageRef image, NSData *png, RSEPinDocument *doc, BOOL sensitive) { return nil; };
    [pin configure];
    if (!rseResumePin(pin,document) || pin.history.count != 2 || pin.groupScope.count ||
        ![pin.marks[0].groupPath isEqual:path] || pin.groupSerial != [path[0] unsignedIntegerValue]) return 828;
    [pin invoke:RSEUndo];
    if (pin.marks.count != 3 || pin.marks[0].groupPath.count != 2 || pin.marks[2].groupPath.count != 1) return 829;
    [pin invoke:RSEUndo];
    if (pin.marks.count) return 830;
    [pin invoke:RSERedo];
    [pin invoke:RSERedo];
    [pin pickAt:NSMakePoint(40,40) doubleClick:NO];
    [pin finishDrag:YES];
    if (pin.picks.count != 3 || pin.picked != pin.marks[0]) return 831;
    [pin editObjects:RSEObjectCopy];
    [pin editObjects:RSEObjectPaste];
    if (pin.marks.count != 7 || pin.picks.count != 3 || !rseGroupTree(pin.marks,NULL) ||
        [pin.picked.groupPath.firstObject isEqual:path.firstObject]) return 832;
    [pin invoke:RSEUndo];
    [pin editObjects:RSEObjectEnter];
    [pin editObjects:RSEObjectEnter];
    [pin invoke:RSELine];
    [pin commit:rseEffectFixture(RSELine,NSMakePoint(60,130),NSMakePoint(130,130))];
    if (pin.marks.count != 5 || ![pin.marks.lastObject.groupPath isEqual:path]) return 833;
    [pin editKey:53 shift:YES];
    if (pin.tool != RSEEdit || pin.groupScope.count || pin.picks.count != 4) return 834;
    // Cover a different member from the one clicked. No indirect selection,
    // stale internal copy or movement can reveal the concealed ink.
    [v editObjects:RSEObjectCopy];
    if (v.copiedMarks.count != 3) return 835;
    [v commit:rseEffectFixture(RSECover,NSMakePoint(40,95),NSMakePoint(120,130))];
    NSArray *sealed = v.marks;
    [v pickAt:first doubleClick:YES];
    [v editKey:124 shift:YES];
    [v editObjects:RSEObjectPaste];
    if (v.picked || v.copiedMarks || v.groupScope.count || v.marks != sealed) return 836;
    [v invoke:RSEUndo];
    [v commitRectangle:CGRectMake(10,10,200,135)];
    [v pickAt:first doubleClick:NO];
    if (v.picked || v.editingDrag) return 837;
    RSEMark *invalid = [a copy];
    invalid.groupPath = @[@1,@2,@1];
    if (rseGroupTree(@[invalid],NULL) ||
        rseBuildPinDocument((__bridge CGImageRef)source,crop,@[invalid],RSEPinDocumentLimit)) return 838;
    NSMutableArray *deep = [NSMutableArray array];
    for (NSUInteger i=1; i<=RSEGroupDepth; ++i) [deep addObject:@(i)];
    invalid.groupPath = deep;
    if (!rseGroupTree(@[invalid],NULL)) return 839;
    [deep addObject:@(RSEGroupDepth+1)];
    invalid.groupPath = deep;
    if (rseGroupTree(@[invalid],NULL) || pin.emissions || v.emissions) return 840;
    puts("Annotation grouping, nested editing and layered pin round-trip passed.");
    return 0;
}

// Use real editor marks, a cropped image and the shared pin callback. Nothing
// is ordered front, persisted to disk, or sent to a real pin or pasteboard.
// Real pin attachment and editor history, but only an in-memory bitmap.
// The crop, transformed raw samples and rotated vertices have distinct origins.
static int rseSmokePinStrokes(id source, BOOL dashed) {
    CGImageRef original = (__bridge CGImageRef)source;
    CGRect crop = CGRectMake(64,48,512,360), local = (CGRect){CGPointZero,crop.size};
    RSFStyle plain = {0};
    RSEMark *pen = rseEffectFixture(RSEPen,CGPointMake(90.25,112.25),CGPointZero);
    pen.path = [NSMutableArray array];
    for (int i=1;i<=72;i++) {
        pen.end = NSMakePoint(90.25+i,112.25+(i%2 ? .875 : -.875));
        [pen.path addObject:[NSValue valueWithPoint:pen.end]];
    }
    pen.smooth = YES;
    rsePreparePen(pen);
    pen = rseScaledMark(pen,pen.start,1.5,1.25,NO,NO);
    pen.offset = NSMakePoint(4,6);
    RSEMark *line = rseEffectFixture(RSEPolyline,NSMakePoint(290,145),NSMakePoint(402,201));
    line.path = [@[[NSValue valueWithPoint:NSMakePoint(346,145)],
                   [NSValue valueWithPoint:NSMakePoint(346,201)],
                   [NSValue valueWithPoint:line.end]] mutableCopy];
    line = rseScaledMark(line,NSMakePoint(346,173),1.25,1.25,YES,YES);
    line.rotation = 90;
    line.rotationCount = 1;
    line.rotationPivot = NSMakePoint(346,173);
    line.offset = NSMakePoint(6,10);
    line.smooth = YES;
    RSEMark *number = rseEffectFixture(RSENumber,NSMakePoint(465,268),NSMakePoint(465,268));
    number.offset = NSMakePoint(2,1);
    number.label = @"12";
    number.fontSize = 22;
    RSEMark *highlight = rseEffectFixture(RSEHighlight,NSMakePoint(115,246),NSMakePoint(185,253));
    highlight.path = [@[[NSValue valueWithPoint:NSMakePoint(154,283)],
                        [NSValue valueWithPoint:highlight.end]] mutableCopy];
    RSEMark *band = rseEffectFixture(RSEHighlightBox,NSMakePoint(230,275),NSMakePoint(304,298));
    RSEMark *box = rseEffectFixture(RSEBox,NSMakePoint(446,118),NSMakePoint(497,184));
    pen.dashed = line.dashed = box.dashed = dashed;
    NSArray *marks = @[pen,line,number,highlight,band,box];
    if (!pen.penFit || rseSensitivePin(marks,nil,NO,NO,crop,crop)) return 2700;
    RSEPinDocument *doc = nil;
    id pixels = rsePinPixels(original,crop,marks,nil,nil,plain,RSEPin,NO,RSEPinDocumentLimit,&doc);
    if (!pixels || doc.marks.count != marks.count || doc.cost <= 512*360*4+72*128 ||
        doc.marks[0].path == pen.path || !doc.marks[0].penFit ||
        doc.marks[0].penFit == pen.penFit || doc.marks[1].path == line.path ||
        doc.marks[3].path == highlight.path || rseMarkOpacity(doc.marks[4]) != 35) return 2701;
    NSData *expected = rseFinishPixels(rseFinalPixels(original,crop,marks,nil,nil,plain,RSECopy));
    if (!expected.length || ![expected isEqual:rseFinishPixels(pixels)]) return 2702;
    RSEMark *ink = doc.marks[0], *path = doc.marks[1], *serial = doc.marks[2];
    if (rseaDist(ink.start,NSMakePoint(30.25,70.25)) > .00001 ||
        rseaDist(ink.path.firstObject.pointValue,NSMakePoint(1,.875)) > .00001 ||
        !ink.smooth || !path.smooth || path.rotation != 90 ||
        !CGPointEqualToPoint(serial.start,NSMakePoint(403,221)) || serial.fontSize != 22 ||
        ![serial.label isEqual:@"12"] || !rseHit(serial,serial.start,0)) return 2703;
    for (RSEMark *before in @[pen,line,highlight]) {
        RSEMark *after = doc.marks[[marks indexOfObjectIdenticalTo:before]];
        if (before.path.count != after.path.count) return 2704;
        for (NSUInteger i=0;i<=before.path.count;i++) {
            CGPoint expectedVertex = rseaAdd(rseVertex(before,i),crop.origin,-1);
            if (rseaDist(expectedVertex,rseVertex(after,i)) > .00001) return 2705;
        }
    }
    // An oversized document must still yield the same visible raster.
    RSEPinDocument *drop = nil;
    id flat = rsePinPixels(original,crop,marks,nil,nil,plain,RSEPin,NO,doc.cost-1,&drop);
    if (drop || ![expected isEqual:rseFinishPixels(flat)]) return 2706;
    [pen.path removeAllObjects];
    [line.path removeAllObjects];
    if (ink.path.count != 72 || path.path.count != 3) return 2707;

    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1000,720)];
    v.source = pixels;
    v.applyToPin = ^NSString *(CGImageRef frame, NSData *data, RSEPinDocument *layers, BOOL sensitive) {
        return nil;
    };
    [v configure];
    if (!rseResumePin(v,doc) || v.history.count != marks.count || !CGRectEqualToRect(v.full,local) ||
        v.marks.count != marks.count || v.marks[0].dashed != dashed || v.marks[1].dashed != dashed ||
        v.marks[5].dashed != dashed || v.marks[3].dashed || v.marks[4].dashed) return 2708;
    [v layoutSubtreeIfNeeded];
    __attribute__((objc_precise_lifetime)) id retainedBase = v.source;
    CGImageRef base = (__bridge CGImageRef)retainedBase;
    if (![expected isEqual:rseFinishPixels(rseRender(base,local,v.marks))]) return 2709;
    v.picks = @[v.marks[0],v.marks[1]];
    [v toggleSmooth];
    if (v.picks.count != 2 || v.picks[0].smooth || v.picks[1].smooth ||
        [expected isEqual:rseFinishPixels(rseRender(base,local,v.marks))]) return 2710;
    [v toggleSmooth];
    if (!v.picks[0].smooth || !v.picks[1].smooth ||
        ![expected isEqual:rseFinishPixels(rseRender(base,local,v.marks))]) return 2711;
    v.picks = @[v.marks[1]];
    CGPoint node = rseVertex(v.picked,1), moved = rseaAdd(node,NSMakePoint(-12,9),1);
    [v pickAt:node doubleClick:NO];
    if (v.movingVertex != 2) return 2712;
    [v dragPickTo:moved];
    [v finishDrag:YES];
    if (v.picked.path == path.path || rseaDist(moved,rseVertex(v.picked,1)) > .001 ||
        !CGPointEqualToPoint(node,rseVertex(path,1))) return 2713;
    [v invoke:RSEUndo];
    if (![expected isEqual:rseFinishPixels(rseRender(base,local,v.marks))]) return 2714;
    [v invoke:RSERedo];
    v.picks = @[v.marks[2]];
    if (![v editKey:125 shift:NO] || v.picked.offset.y != 1) return 2715;
    RSEPinDocument *updated = nil;
    id next = rsePinPixels(base,local,v.marks,nil,nil,plain,RSEApplyPin,NO,RSEPinDocumentLimit,&updated);
    if (updated.marks.count != marks.count || updated.marks[2].start.y != 222 ||
        updated.marks[0].dashed != dashed || updated.marks[1].dashed != dashed ||
        updated.marks[5].dashed != dashed || updated.marks[3].dashed || updated.marks[4].dashed ||
        rseaDist(moved,rseVertex(updated.marks[1],1)) > .001 ||
        ![rseFinishPixels(next) isEqual:rseFinishPixels(rseRender(base,local,v.marks))] ||
        [expected isEqual:rseFinishPixels(next)]) return 2716;
    v.picks = v.marks;
    if (![v editKey:51 shift:NO] || v.marks.count) return 2717;
    [v invoke:RSEUndo];
    if (v.marks.count != marks.count || ![v.marks[2].label isEqual:@"12"]) return 2718;

    // Only committed, complete, visible strokes are eligible. No foreign
    // label or previous erasure can accompany the pin.
    RSEMark *straight = rseEffectFixture(RSEPen,NSMakePoint(105,95),NSMakePoint(180,95));
    RSEMark *clipped = [highlight copy];
    clipped.path = [@[[NSValue valueWithPoint:NSMakePoint(55,233)]] mutableCopy];
    RSEMark *invalid = [number copy];
    invalid.label = @"12 note";
    RSEMark *open = [path copy];
    open.end = rseaAdd(open.end,NSMakePoint(2,1),1);
    if (!rsePinInk(straight,crop) || rsePinInk(clipped,crop) || rsePinInk(invalid,crop) ||
        rsePinInk(open,local)) return 2719;
    RSEMark *bad = [highlight copy];
    bad.path = [@[[NSValue valueWithPoint:NSMakePoint(NAN,233)]] mutableCopy];
    if (rsePinInk(bad,crop)) return 2721;
    bad.path = [NSMutableArray arrayWithCapacity:RSEMaxVertices];
    for (NSUInteger i=0;i<RSEMaxVertices;++i) [bad.path addObject:[NSValue valueWithPoint:bad.end]];
    bad.tool = RSEPolyline;
    if (rsePinInk(bad,crop)) return 2722;
    RSEMark *filled = [path copy];
    filled.filled = YES;
    RSEMark *cut = [ink copy];
    cut.cut = [RSECut new];
    RSEMark *opaque = [band copy];
    opaque.opacity = @100;
    RSEMark *cover = rseEffectFixture(RSEMosaic,NSMakePoint(20,48),NSMakePoint(130,112));
    for (RSEMark *unsafeMark in @[filled,cut,opaque,cover]) {
        NSArray *unsafeMarks = @[ink,unsafeMark];
        if (!rseSensitivePin(unsafeMarks,nil,NO,NO,local,local) ||
            rseBuildPinDocument(base,local,unsafeMarks,RSEPinDocumentLimit)) return 2720;
    }
    puts("Layered pins preserved pen strokes, open polylines and numbers through edits, undo and safe fallback.");
    return 0;
}

static int rseSmokePinDocument(void) {
    CGContextRef c = rseBitmap(256,192);
    if (!c) return 751;
    CGRect crop = CGRectMake(64,48,128,96);
    CGContextSetRGBFillColor(c,1,0,0,1);
    CGContextFillRect(c,CGRectMake(0,0,256,192));
    CGContextSetRGBFillColor(c,1,1,1,1);
    CGContextFillRect(c,crop);
    __attribute__((objc_precise_lifetime)) id source = CFBridgingRelease(CGBitmapContextCreateImage(c));
    CGContextRelease(c);
    if (!source) return 752;
    RSECanvas *screen = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,820,580)];
    screen.source = source;
    [screen configure];
    screen.selection = crop;
    RSEMark *arrow = rseEffectFixture(RSEArrow,CGPointMake(81,70),CGPointMake(159,70));
    arrow.arrowKind = RSEADouble;
    arrow.bend = CGPointMake(0,-4);
    arrow.offset = CGPointMake(2,1);
    RSEMark *box = rseEffectFixture(RSEBox,CGPointMake(72,88),CGPointMake(96,116));
    RSEMark *text = rseEffectFixture(RSEText,CGPointMake(108,88),CGPointMake(108,88));
    text.fontSize = 16;
    text.regular = YES;
    text.label = @"Pin";
    RSEMark *line = rseEffectFixture(RSELine,CGPointMake(72,134),CGPointMake(172,134));
    [screen commit:arrow];
    [screen commit:box];
    [screen commit:text];
    [screen commit:line];
    RSEMark *removed = [text copy];
    removed.label = @"Discarded";
    [screen commit:removed];
    [screen invoke:RSEUndo];
    if (screen.undone.count != 1 || screen.marks.count != 4 ||
        rseSensitivePin(screen.marks,nil,NO,NO,crop,screen.full)) return 753;
    RSEPinDocument *doc = nil;
    CGImageRef original = (__bridge CGImageRef)source;
    RSFStyle plain = {0};
    id flat = rsePinPixels(original,crop,screen.marks,nil,nil,plain,RSEPin,NO,RSEPinDocumentLimit,&doc);
    if (!flat || !doc || doc.marks.count != 4 || doc.marks[2] == text ||
        ![doc.marks[2].label isEqual:@"Pin"] || !doc.marks[2].regular || doc.marks[2].fontSize != 16 ||
        doc.marks[0].arrowKind != RSEADouble || !CGPointEqualToPoint(doc.marks[0].bend,arrow.bend) ||
        !CGPointEqualToPoint(doc.marks[0].start,CGPointMake(19,23))) return 754;
    CGImageRef base = (__bridge CGImageRef)doc.basePixels;
    if (!base || CGImageGetWidth(base) != 128 || CGImageGetHeight(base) != 96 ||
        CGImageGetBytesPerRow(base) != 128*4 || doc.cost <= 128*96*4 || doc.cost > RSEPinDocumentLimit)
        return 755;
    NSData *contents = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(base)));
    if (contents.length != 128*96*4) return 756;
    const uint8_t *bytes = contents.bytes;
    for (NSUInteger i=0; i<contents.length; ++i) if (bytes[i] != 255) return 757;
    NSData *expected = rseFinishPixels(rseFinalPixels(original,crop,screen.marks,nil,nil,plain,RSECopy));
    if (![expected isEqual:rseFinishPixels(flat)] || ![expected isEqual:rseFinishPixels(rseDecode(rseEncode(flat)))])
        return 758;
    RSEPinDocument *drop = nil;
    id fallback = rsePinPixels(original,crop,screen.marks,nil,nil,plain,RSEPin,NO,doc.cost-1,&drop);
    if (drop || ![expected isEqual:rseFinishPixels(fallback)]) return 759;
    __block RSEPinDocument *saved = nil;
    __block NSData *savedPNG = nil;
    RSESaveProbe *v = [[RSESaveProbe alloc] initWithFrame:screen.frame];
    v.applyToPin = ^NSString *(CGImageRef image, NSData *png, RSEPinDocument *document, BOOL sensitive) {
        if (!image || !png.length || sensitive) return @"bad";
        saved = document;
        savedPNG = png;
        return nil;
    };
    v.source = flat;
    [v configure];
    if (!rseResumePin(v,doc) || rseResumePin(v,doc) || v.tool != RSEEdit || v.marks.count != 4 ||
        v.history.count != 4 || v.undone.count || v.marks[1] == doc.marks[1] ||
        !CGRectEqualToRect(v.full,CGRectMake(0,0,128,96))) return 760;
    [v invoke:RSEApplyPin];
    if (v.emissions || !rseCurrentPinRender(v,v.editRevision,v.source,v.full,v.marks,nil,nil,plain)) return 761;
    NSUInteger start = v.editRevision;
    NSArray *initial = v.marks;
    [v invoke:RSEUndo];
    if (v.marks.count != 3 || v.undone.count != 1) return 762;
    [v invoke:RSERedo];
    if (rseCurrentPinRender(v,start,v.source,v.full,initial,nil,nil,plain) ||
        ![expected isEqual:rseFinishPixels(rseComposite(base,v.full,v.marks,nil))]) return 763;
    [v pickAt:CGPointMake(48,86) doubleClick:NO];
    [v finishDrag:YES];
    if (v.picked.tool != RSELine || ![v editKey:125 shift:NO] || v.picked.offset.y != 1) return 764;
    RSEMark *replacement = [v.marks[2] copy];
    replacement.label = @"Edit";
    [v change:v.marks[2] to:replacement];
    [v invoke:RSEApplyPin];
    id changed = rsePinPixels(base,v.full,v.marks,nil,nil,plain,RSEApplyPin,NO,RSEPinDocumentLimit,&drop);
    if (v.emissions != 1 || v.command != RSEApplyPin || !changed ||
        v.applyToPin((__bridge CGImageRef)changed,rseEncode(changed),drop,NO) ||
        ![saved.marks[2].label isEqual:@"Edit"] || saved.marks.lastObject.start.y != 87 ||
        ![doc.marks[2].label isEqual:@"Pin"] || [expected isEqual:rseFinishPixels(changed)]) return 765;
    v.picks = v.marks;
    [v editKey:51 shift:NO];
    [v invoke:RSEApplyPin];
    if (v.emissions != 2 || v.marks.count || v.command != RSEApplyPin) return 766;
    id clean = rsePinPixels(base,v.full,v.marks,nil,nil,plain,RSEApplyPin,NO,RSEPinDocumentLimit,&drop);
    if (drop || !clean || v.applyToPin((__bridge CGImageRef)clean,rseEncode(clean),drop,NO) ||
        saved || ![contents isEqual:rseFinishPixels(rseDecode(savedPNG))]) return 767;
    [v invoke:RSEUndo];
    if (v.marks.count != 4 || ![v.marks[2].label isEqual:@"Edit"]) return 768;

    RSEMark *cover = rseEffectFixture(RSECover,CGPointMake(70,60),CGPointMake(115,100));
    NSArray *maskedMarks = [screen.marks arrayByAddingObject:cover];
    if (!rseSensitivePin(maskedMarks,nil,NO,NO,crop,screen.full) ||
        !rseSensitivePin(screen.marks,nil,NO,YES,crop,screen.full) ||
        !rseSensitivePin(screen.marks,nil,YES,NO,crop,screen.full)) return 769;
    id masked = rsePinPixels(original,crop,maskedMarks,nil,nil,plain,RSEPin,YES,RSEPinDocumentLimit,&drop);
    if (!masked || drop || !rseEffectPixel(rseFinishPixels(masked),14,15,0,0,0)) return 770;
    for (NSNumber *tool in @[@(RSEMosaic),@(RSEMosaicBrush),@(RSEBlur),@(RSEBlurBrush),@(RSELocalFill),@(RSEFillBrush)]) {
        RSEMark *m = [cover copy];
        m.tool = tool.integerValue;
        if (!rseSensitivePin(@[m],nil,NO,NO,crop,screen.full) ||
            rseBuildPinDocument(original,crop,@[text,m],RSEPinDocumentLimit)) return 771;
    }
    RSEMark *partial = [text copy];
    partial.start = CGPointMake(62,86);
    RSEMark *opaque = [box copy];
    opaque.filled = YES;
    if (rseBuildPinDocument(original,crop,@[line,partial],RSEPinDocumentLimit) ||
        rseBuildPinDocument(original,crop,@[line,opaque],RSEPinDocumentLimit) ||
        !rseSensitivePin(@[opaque],nil,NO,NO,crop,screen.full)) return 772;
    // Even a bare region pin is passed as a CGImage now. Its provider
    // must not share the larger, red-bordered frame it was cropped from.
    __attribute__((objc_precise_lifetime)) id bare =
        rsePinPixels(original,crop,@[],nil,nil,plain,RSEPin,NO,RSEPinDocumentLimit,&drop);
    CGImageRef bareImage = (__bridge CGImageRef)bare;
    if (!bareImage || drop || CGImageGetWidth(bareImage) != 128 || CGImageGetHeight(bareImage) != 96 ||
        CGImageGetBytesPerRow(bareImage) != 128*4 ||
        CGImageGetDataProvider(bareImage) == CGImageGetDataProvider(original)) return 773;
    NSData *bareData = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(bareImage)));
    if (![bareData isEqual:contents]) return 774;
    // If the underlying pin becomes private after the editor opened,
    // neither a fresh pin nor a late writeback may escape this session.
    NSUInteger emissions = v.emissions;
    v.pinAccess = [RSEPinAccess new];
    v.pinAccess.revoked = YES;
    [v invoke:RSEPin];
    [v invoke:RSEApplyPin];
    if (v.emissions != emissions || rseCurrentPinRender(v,v.editRevision,v.source,v.selection,v.marks,nil,nil,plain))
        return 775;
    puts("Editable screenshot pins preserved annotations, crop boundaries and undo.");
    return 0;
}

static BOOL rseSmokeApplyPin(id source) {
    RSESaveProbe *canvas = [[RSESaveProbe alloc] initWithFrame:NSMakeRect(0,0,880,600)];
    canvas.source = source;
    [canvas invoke:RSEApplyPin];
    if (canvas.command != RSESelect) return NO;
    canvas.applyToPin = ^NSString *(CGImageRef image, NSData *png, RSEPinDocument *doc, BOOL sensitive) { return nil; };
    [canvas configure];
    NSButton *apply = nil;
    for (NSButton *button in canvas.bar.subviews) if (button.tag == RSEApplyPin) apply = button;
    [canvas layoutSubtreeIfNeeded];
    if (!apply || !canvas.imageControls || ![canvas visibleCommand:RSEApplyPin] ||
        [canvas visibleCommand:RSEBarOpen] || canvas.canOpenEditorImage) return NO;
    [canvas invoke:RSEApplyPin]; // no change must preserve the pin's existing Undo
    if (canvas.command != RSESelect) return NO;
    canvas.selection = NSMakeRect(0,0,4,4);
    canvas.working = YES;
    [canvas invoke:RSEApplyPin];
    if (canvas.command != RSESelect) return NO;
    canvas.working = NO;
    [canvas pressImageCommand:(RSEBarButton *)[canvas visibleCommand:RSEApplyPin]];
    if (canvas.command != RSEApplyPin) return NO;
    canvas.command = RSESelect;
    NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:NSEventModifierFlagCommand timestamp:0 windowNumber:0 context:nil
        characters:@"\r" charactersIgnoringModifiers:@"\r" isARepeat:NO keyCode:36];
    return [canvas performKeyEquivalent:event] && canvas.command == RSEApplyPin;
}

@interface RSEParameterProbe : RSECanvas
@property(strong) RSEParameterForm *opened;
@end
@implementation RSEParameterProbe
- (void)editParameter { self.opened = self.parameterForm; }
- (void)editParameterFor:(uint32_t)kind { self.opened = [self parameterFormFor:kind]; }
@end

// Exercise the installed-family picker and both property-bar paths with
// synthetic labels. No font file, clipboard or persistent profile is opened.
#import "macos_editor_stroke_smoke.h"
#import "macos_editor_colour_popup_smoke.h"
#import "macos_editor_property_popup_smoke.h"
#import "macos_editor_size_smoke.h"
#import "macos_editor_choice_smoke.h"
#import "macos_editor_finish_picker_smoke.h"

static int rseSmokeBlend(id white) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
    v.source = white;
    v.overlay = YES;
    v.toolPresets = [RSEToolPresets new];
    [v configure];
    v.selection = v.full;
    v.tool = RSEHighlightBox;
    [v refresh];
    [v layoutSubtreeIfNeeded];
    RSEBarButton *multiply = (RSEBarButton *)[v visibleCommand:RSEBarMultiply];
    RSEBarButton *alpha = (RSEBarButton *)[v visibleCommand:RSEBarAlpha];
    if (!multiply.enabled || !multiply.image || !multiply.selectedTool || !alpha.enabled ||
        !alpha.image || alpha.selectedTool || v.currentOpacity != 100 ||
        rseColourRGB(v.sample) != 0xffd43b || NSIntersectsRect(multiply.frame,alpha.frame)) return 3002;
    RSEBlendCommit stale = v.blendCommit;
    [v pressStripButton:alpha];
    if (v.currentOpacity != 38 || v.multiplyState != NSControlStateValueOff || v.history.count ||
        stale(RSEBarMultiply)) return 3003;
    [v rememberParameters:@{@"opacity":@61}];
    [v syncToolStyle];
    if (!v.blendCommit(RSEBarAlpha) || v.currentOpacity != 61) return 3004;
    v.tool = RSEHighlight;
    if (v.multiplyState != NSControlStateValueOn || v.currentOpacity != 100) return 3005;
    v.tool = RSEHighlightBox;
    if (v.currentOpacity != 61 || v.multiplyState != NSControlStateValueOff) return 3006;

    // A narrow capture overlay still has a property strip. The standalone
    // editor switches to its fallback bar at this width.
    RSECanvas *narrow = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,400,610)];
    narrow.source = white;
    narrow.overlay = YES;
    narrow.toolPresets = v.toolPresets;
    [narrow configure];
    narrow.selection = narrow.full;
    narrow.tool = RSEHighlightBox;
    [narrow refresh];
    [narrow layoutSubtreeIfNeeded];
    NSMenu *menu = narrow.blendMenu;
    NSMenuItem *on = [menu itemWithTag:RSEBarMultiply];
    if (![narrow visibleCommand:RSEBarBlend].enabled || !on.enabled || !on.image ||
        [menu itemWithTag:RSEBarAlpha].state != NSControlStateValueOn) return 3007;
    [narrow chooseHighlighterBlend:on];
    if (narrow.multiplyState != NSControlStateValueOn || narrow.currentOpacity != 100) return 3008;
    [narrow chooseHighlighterBlend:[menu itemWithTag:RSEBarAlpha]];
    if (narrow.multiplyState != NSControlStateValueOn) return 3009;

    // Opaque gray, black text and a transparent edge, with a nonzero crop.
    CGContextRef ctx = rseBitmap(160,144);
    if (!ctx) return 3010;
    CGContextSetRGBFillColor(ctx,.5,.5,.5,1);
    CGContextFillRect(ctx,CGRectMake(0,0,160,144));
    CGContextSetRGBFillColor(ctx,0,0,0,1);
    CGContextFillRect(ctx,CGRectMake(48,0,24,144));
    CGContextClearRect(ctx,CGRectMake(130,0,30,144));
    __attribute__((objc_precise_lifetime)) id source = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    CGContextRelease(ctx);
    if (!source) return 3011;
    CGImageRef base = (__bridge CGImageRef)source;
    CGRect crop = CGRectMake(16,24,128,96);
    RSEMark *box = rseEffectFixture(RSEHighlightBox,NSMakePoint(20,28),NSMakePoint(142,116));
    [narrow applyInkToMark:box];
    box.colour = rseRGBColour(0x80ff40);
    RSEMark *overlay = [box copy];
    overlay.blend = RSEBlendAlpha;
    overlay.opacity = @38;
    NSData *deep = rseWatermarkPixels(source,crop,@[box],nil);
    NSData *faded = rseWatermarkPixels(source,crop,@[overlay],nil);
    if (!rseEffectPixel(deep,12,24,64,128,32) || !rseEffectPixel(deep,42,24,0,0,0) ||
        ((const uint8_t *)deep.bytes)[(24*128+120)*4+3] != 0 ||
        !rseEffectPixel(faded,12,24,128,176,104) || !rseEffectPixel(faded,42,24,48,96,24)) return 3012;
    id final = rseFinalPixels(base,crop,@[box],nil,nil,(RSFStyle){0},RSECopy);
    if (![deep isEqual:rseCompositePixels(final,crop)] ||
        !rseEffectPixel(rseFinishPixels(rseDecode(rseEncode(final))),12,24,32,128,64)) return 3013;

    RSEMark *stroke = rseEffectFixture(RSEHighlight,NSMakePoint(84,52),NSMakePoint(84,92));
    stroke.path = [@[[NSValue valueWithPoint:NSMakePoint(124,92)],
                     [NSValue valueWithPoint:NSMakePoint(124,52)],
                     [NSValue valueWithPoint:stroke.end]] mutableCopy];
    stroke.colour = box.colour;
    stroke.blend = RSEBlendMultiply;
    stroke.opacity = @50;
    NSData *cross = rseWatermarkPixels(source,crop,@[stroke],nil);
    if (!rseEffectPixel(cross,88,48,96,128,80) || !rseEffectPixel(cross,78,38,96,128,80))
        return 3014;
    RSEMark *cover = rseEffectFixture(RSECover,NSMakePoint(94,62),NSMakePoint(115,83));
    if (rseHighlightAlpha(base,stroke,@[cover],nil) ||
        !rseEffectPixel(rseWatermarkPixels(source,crop,@[cover,stroke],nil),88,48,0,0,0)) return 3015;
    RSEPinDocument *doc = rseBuildPinDocument(base,crop,@[stroke],RSEPinDocumentLimit);
    if (doc.marks.count != 1 || doc.marks.firstObject.blend != RSEBlendMultiply ||
        ![cross isEqual:rseWatermarkPixels(doc.basePixels,(CGRect){CGPointZero,crop.size},doc.marks,nil)] ||
        rseBuildPinDocument(base,crop,@[box],RSEPinDocumentLimit) ||
        !rseSensitivePin(@[box],nil,NO,NO,crop,crop)) return 3016;

    v.tool = RSEEdit;
    NSArray *pair = @[stroke,overlay];
    v.marks = v.picks = pair;
    NSDictionary *presets = v.toolPresets.styles.copy;
    [v refresh];
    [v layoutSubtreeIfNeeded];
    stale = v.blendCommit;
    if (v.multiplyState != NSControlStateValueMixed) return 3017;
    [v pressStripButton:(RSEBarButton *)[v visibleCommand:RSEBarMultiply]];
    if (v.history.count != 1 || v.picks.count != 2 || v.picks[0] != stroke ||
        rseMarkOpacity(v.picks[0]) != 50 || v.picks[1].blend != RSEBlendMultiply ||
        rseMarkOpacity(v.picks[1]) != 100 || stale(RSEBarAlpha)) return 3018;
    [v invoke:RSEUndo];
    if (![v.marks isEqualToArray:pair] || v.multiplyState != NSControlStateValueMixed) return 3019;
    [v invoke:RSERedo];
    if (v.multiplyState != NSControlStateValueOn || ![presets isEqual:v.toolPresets.styles]) return 3020;
    v.marks = @[stroke,cover];
    v.picks = @[stroke];
    if (v.canBlend || v.blendCommit(RSEBarAlpha) || v.history.count != 1) return 3021;
    puts("Highlighter blend controls preserved dark text, legacy opacity, protected pixels and undo.");
    return 0;
}

static int rseSmokeSmoothing(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
    v.overlay = YES;
    v.source = source;
    v.toolPresets = [RSEToolPresets new];
    [v configure];
    v.selection = v.full;
    v.tool = RSEPen;
    [v refresh];
    [v layoutSubtreeIfNeeded];
    RSEBarButton *button = (RSEBarButton *)[v visibleCommand:RSEBarSmooth];
    if (!button.enabled || !button.image || !button.selectedTool || [v smoothDefault:RSEPolyline]) return 2400;
    [v pressStripButton:button];
    if ([v smoothDefault:RSEPen] || v.history.count) return 2401;
    [v layoutSubtreeIfNeeded];
    [v pressStripButton:(RSEBarButton *)[v visibleCommand:RSEBarSmooth]];
    if (![v smoothDefault:RSEPen] || v.history.count) return 2402;

    // The same jitter as pencil.rs. No synthetic replacements of the
    // canvas rendering, history or pointer paths.
    NSPoint start = NSMakePoint(80,80.8);
    RSEMark *pen = rseEffectFixture(RSEPen,start,start);
    [v beginMark:pen shift:NO];
    for (int i=1;i<160;i++) {
        [v dragMarkTo:NSMakePoint(80+i,i%2 ? 79.2 : 80.8) shift:NO];
        if (i==79) {
            rsePreparePen(pen);
            if (!pen.penFit) return 2403;
        }
    }
    if (!pen.smooth || pen.penFit || pen.path.count != 159) return 2404;
    NSArray *samples = [pen.path copy];
    rsePreparePen(pen);
    id fit = pen.penFit;
    CGImageRef base = (__bridge CGImageRef)source;
    NSData *preview = rseFinishPixels(rseRender(base,v.full,@[pen]));
    [v commit:pen];
    RSEMark *raw = [pen copy];
    raw.smooth = NO;
    NSData *paint = rseFinishPixels(rseRender(base,v.full,v.marks));
    NSData *rough = rseFinishPixels(rseRender(base,v.full,@[raw]));
    if (!fit || !paint.length || !rough.length || pen.penFit != fit || ![pen.path isEqualToArray:samples] ||
        ![paint isEqual:preview] || [paint isEqual:rough] || v.history.count != 1) return 2405;
    RSEMark *scaled = rseScaledMark(pen,CGPointZero,1.5,1.5,YES,NO);
    if (scaled.penFit != fit || !rseHit(scaled,NSMakePoint(240,120),1) ||
        rseHit(scaled,NSMakePoint(160,80),1)) return 2406;

    v.tool = RSEPolyline;
    NSPoint a = NSMakePoint(100,200), b = NSMakePoint(200,200), c = NSMakePoint(200,300);
    RSEMark *line = rseEffectFixture(RSEPolyline,a,a);
    [v beginMark:line shift:NO];
    [v extendPolyline:b shift:NO clickCount:1];
    [v extendPolyline:c shift:NO clickCount:1];
    if (line.smooth || line.path.count != 2) return 2407;
    [v toggleSmooth];
    NSPoint bend = NSMakePoint(150,193.75);
    if (!line.smooth || !rseHit(line,bend,0) || rseHit(line,NSMakePoint(150,200),0) ||
        ![v smoothDefault:RSEPolyline] || v.history.count != 1) return 2408;
    [v toggleSmooth];
    [v finishPolyline:YES];
    if (line.smooth || rseHit(line,bend,0) || v.history.count != 2) return 2409;
    NSArray *vertices = [line.path copy];
    NSArray *pair = v.marks;
    NSDictionary *prefs = [v.toolPresets.styles copy];
    v.tool = RSEEdit;
    v.picks = pair;
    [v refresh];
    [v layoutSubtreeIfNeeded];
    button = (RSEBarButton *)[v visibleCommand:RSEBarSmooth];
    if (!button.enabled || v.smoothState != NSControlStateValueMixed) return 2410;
    [v pressStripButton:button];
    RSEMark *curved = v.picked;
    if (!curved.smooth || curved == line || ![curved.path isEqualToArray:vertices] ||
        !rseHit(curved,bend,0) || !CGRectContainsPoint(rseInkBounds(curved),bend) ||
        v.history.count != 3 || v.picks.count != 2 || ![prefs isEqual:v.toolPresets.styles]) return 2411;
    NSData *smoothPixels = rseFinishPixels(rseRender(base,v.full,v.marks));
    [v invoke:RSEUndo];
    if (![v.marks isEqualToArray:pair] || !smoothPixels.length ||
        [smoothPixels isEqual:rseFinishPixels(rseRender(base,v.full,v.marks))]) return 2412;
    [v invoke:RSERedo];
    if (v.picked != curved || ![smoothPixels isEqual:rseFinishPixels(rseRender(base,v.full,v.marks))])
        return 2413;
    [v toggleSmooth];
    if (v.picks.count != 2 || v.picks.firstObject.smooth || v.picked.smooth ||
        ![v.picks.firstObject.path isEqualToArray:samples] || v.history.count != 4 ||
        ![prefs isEqual:v.toolPresets.styles]) return 2414;
    [v invoke:RSEUndo];
    if (v.picks.firstObject != pen || v.picked != curved || !v.picked.smooth) return 2415;

    RSEMark *closed = [curved copy];
    closed.filled = YES;
    if (!rseHit(closed,NSMakePoint(160,220),0) || rseHit(curved,NSMakePoint(160,220),0)) return 2416;
    RSEMark *turned = [curved copy];
    turned.rotation = 90;
    turned.rotationPivot = NSMakePoint(150,250);
    NSPoint target = CGPointApplyAffineTransform(bend,rsePlacement(turned));
    if (!rseHit(turned,target,0) || !CGRectContainsPoint(rseMarqueeBounds(turned),target)) return 2417;
    // The straight line is safe. Its smoothed curve would overlap a cover.
    RSEMark *mask = rseEffectFixture(RSECover,NSMakePoint(144,191),NSMakePoint(156,196));
    v.marks = @[line,mask];
    v.picks = @[line];
    if (!v.canSmooth || rseGroupSafe(v,@[curved])) return 2418;
    [v toggleSmooth];
    if (v.picked != line || v.picked.smooth || v.history.count != 3) return 2419;
    v.picks = nil;
    v.tool = RSEMosaic;
    if (v.hasSmoothTarget || v.canSmooth || rsepValid(RSEMosaic,@{@"smooth":@1})) return 2420;
    puts("Pen and polyline smoothing preserved raw samples, corners, hit tests and undo.");
    return 0;
}

static int rseSmokeTypography(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
    v.overlay = YES;
    v.source = source;
    v.toolPresets = [RSEToolPresets new];
    [v configure];
    v.selection = v.full;
    v.tool = RSEText;
    [v refresh];
    [v layoutSubtreeIfNeeded];
    RSEBarButton *button = (RSEBarButton *)[v visibleCommand:RSEBarUnderline];
    if (![v visibleCommand:RSEBarFamily] || !button.enabled || !button.image ||
        [v glyphState:RSEBarBold] != NSControlStateValueOn) return 2300;
    [v pressStripButton:button];
    if ([v glyphState:RSEBarUnderline] != NSControlStateValueOn || v.history.count) return 2301;
    RSEMark *seed = rseEffectFixture(RSEText,NSMakePoint(70,50),NSMakePoint(70,50));
    [v applyInkToMark:seed];
    seed.colour = [NSColor colorWithSRGBRed:0 green:0 blue:0 alpha:1];
    seed.fontSize = 27.5;
    if (!seed.underline || seed.strike || seed.fontFamily) return 2302;
    RSETextForm *form = [v textFormFor:seed replacing:NO];
    if (!form || form.family.indexOfSelectedItem != 0 || form.underline.state != NSControlStateValueOn ||
        NSIntersectsRect(form.family.frame,form.underline.frame) ||
        NSIntersectsRect(form.underline.frame,form.strike.frame)) return 2303;
    // CI machines can have different language packs. Require an actual
    // installed face and verify the same face was used to paint.
    NSString *family = nil;
    for (NSString *name in @[@"Menlo",@"Helvetica",@"Courier",@"Helvetica Neue"]) {
        if ([form.family itemWithTitle:name] && rseSetFamily([RSEMark new],name)) { family = name; break; }
    }
    if (!family) return 2304;
    [form.family selectItemWithTitle:family];
    form.strike.state = NSControlStateValueOn;
    form.input.string = @"Sample 123\nTest";
    [form refreshDraft:nil];
    if ([form result:NSModalResponseCancel] || seed.fontFamily || seed.strike || seed.label ||
        [v.toolPresets style:RSEText][@"family"]) return 2305;
    RSEMark *styled = [form result:NSModalResponseOK];
    if (!styled || ![styled.fontFamily isEqual:family] || !styled.underline || !styled.strike ||
        styled.fontSize != 27.5 || ![[rseLabelStyle(styled)[NSFontAttributeName] familyName] isEqual:family])
        return 2306;
    [v rememberNewText:styled seed:seed];
    NSDictionary *saved = v.toolPresets.styles.copy;
    NSData *json = [NSJSONSerialization dataWithJSONObject:@{@"version":@1,@"tools":saved} options:0 error:NULL];
    NSString *encoded = [[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding];
    NSDictionary *values = rsepDecode(json);
    if (![values isEqual:saved] || [encoded containsString:@"Sample 123"] ||
        rsepValid(RSEText,@{@"family":@"file:///font.ttf"}) || rsepValid(RSEText,@{@"family":@1}) ||
        rsepValid(RSEArrow,@{@"family":family}) || rsepValid(RSEText,@{@"strike":@2})) return 2307;
    RSEMark *reloaded = [RSEMark new];
    reloaded.tool = RSEText;
    rsepApplyText(reloaded,values[@"text"]);
    if (!rseSameTypography(styled,reloaded) || reloaded.label) return 2308;
    rsepApplyText(reloaded,@{@"family":@"EaClip missing fixture face 6B2B"});
    if (reloaded.fontFamily || reloaded.underline || reloaded.strike || reloaded.regular) return 2309;

    CGImageRef base = (__bridge CGImageRef)source;
    NSData *ink = rseFinishPixels(rseRender(base,v.full,@[styled]));
    RSEMark *withoutLine = [styled copy];
    withoutLine.strike = NO;
    NSData *underlined = rseFinishPixels(rseRender(base,v.full,@[withoutLine]));
    withoutLine.underline = NO;
    NSData *plain = rseFinishPixels(rseRender(base,v.full,@[withoutLine]));
    if (!ink || !underlined || !plain || [ink isEqual:underlined] || [underlined isEqual:plain]) return 2310;
    RSEPinDocument *doc = nil;
    id flat = rsePinPixels(base,v.full,@[styled],nil,nil,(RSFStyle){0},RSEPin,NO,RSEPinDocumentLimit,&doc);
    if (!doc || !flat || ![ink isEqual:rseFinishPixels(flat)]) return 2311;
    RSECanvas *pin = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,840,620)];
    pin.source = flat;
    pin.applyToPin = ^NSString *(CGImageRef image,NSData *png,RSEPinDocument *layers,BOOL sensitive){ return nil; };
    [pin configure];
    if (!rseResumePin(pin,doc) || !rseSameTypography(styled,pin.marks.firstObject) ||
        ![ink isEqual:rseFinishPixels(rseRender((__bridge CGImageRef)pin.source,pin.full,pin.marks))]) return 2312;

    v.tool = RSEEdit;
    RSEMark *second = [styled copy];
    second.start = NSMakePoint(72,225);
    second.strike = NO;
    NSArray *pair = @[styled,second];
    v.marks = v.picks = pair;
    RSETypographyCommit stale = v.typographyCommit;
    if ([v glyphState:RSEBarStrike] != NSControlStateValueMixed ||
        !stale(RSEBarStrike,nil) || v.history.count != 1 || v.picks.count != 2 ||
        !v.picks[1].strike || !v.picks[1].underline || stale(RSEBarBold,nil)) return 2313;
    [v invoke:RSEUndo];
    if (![v.marks isEqualToArray:pair]) return 2314;
    [v invoke:RSERedo];
    if (v.picks.count != 2 || !v.picks[1].strike || ![v.toolPresets.styles isEqual:saved]) return 2315;
    RSEFontMenu *menu = [v fontMenu:YES];
    NSMenuItem *parent = [menu itemAtIndex:0];
    NSMenuItem *reset = [parent.submenu itemAtIndex:0];
    [menu choose:reset];
    if (v.picks.count != 2 || v.picks[0].fontFamily || v.picks[1].fontFamily ||
        v.history.count != 2 || ![v.toolPresets.styles isEqual:saved]) return 2316;
    RSEMark *cover = rseEffectFixture(RSECover,NSMakePoint(80,50),NSMakePoint(120,80));
    v.marks = @[styled,cover];
    v.picks = @[styled];
    if (v.canStyleText || v.typographyCommit(RSEBarUnderline,nil) ||
        [v textFormFor:styled replacing:YES] || v.history.count != 2) return 2317;
    v.picks = nil;
    v.tool = RSEText;
    if (!v.typographyCommit(RSEBarFamily,@"") || [v.toolPresets style:RSEText][@"family"]) return 2318;
    puts("Annotation typography shared font controls, preserved styles in layered pins and protected hidden text.");
    return 0;
}

#import "macos_editor_spotlight_smoke.h"
#import "macos_editor_highlight_radius_smoke.h"

static int rseSmokeNumericPanel(id source) {
    RSEParameterProbe *v = [[RSEParameterProbe alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
    v.overlay = YES;
    v.source = source;
    v.toolPresets = [RSEToolPresets new];
    [v configure];
    v.selection = v.full;
    v.tool = RSEBox;
    [v refresh];
    [v layoutSubtreeIfNeeded];
    RSEBarButton *item = (RSEBarButton *)[v visibleCommand:RSEWeight];
    if (!item || item.superview != v.captureBar.properties || !item.enabled) return 2200;
    [v pressStripButton:item];
    RSEParameterForm *form = v.opened;
    if (!form || !NSEqualSizes(form.frame.size,NSMakeSize(300,232)) ||
        form.choices.count != 5 || form.draft != 4 || !form.applyButton.enabled) return 2201;
    for (NSView *child in form.subviews) if (!NSContainsRect(form.bounds,child.frame)) return 2202;
    BOOL (^commit)(RSEParameterForm *) = v.parameterCommit;
    form.slider.doubleValue = .5;
    [form slide:form.slider];
    if (form.draft != 25.5 || v.weight != 4 || v.toolPresets.dirty) return 2203;
    [form choose:form.choices[3]];
    if (form.draft != 24 || v.weight != 4 || v.history.count) return 2204;
    [form cancelOperation:nil];
    if (v.weight != 4 || v.toolPresets.dirty) return 2205;
    form = v.parameterForm;
    for (NSString *bad in @[@"",@"0",@"999",@"NaN",@"17px"]) {
        form.value.stringValue = bad;
        [form refreshDraft:nil];
        if (form.applyButton.enabled || commit(form) || v.weight != 4) return 2206;
    }
    form.value.stringValue = @"17.125";
    if (!commit(form) || v.weight != 17.125 || v.history.count || commit(form)) return 2207;
    v.tool = RSEText;
    form = v.parameterForm;
    form.value.stringValue = @"28.5";
    if (!v.parameterCommit(form)) return 2208;
    RSEMark *text = rseEffectFixture(RSEText,NSMakePoint(30,45),NSMakePoint(30,45));
    text.label = @"Example";
    [v applyInkToMark:text];
    if (rseFontSize(text) != 28.5) return 2209;
    v.tool = RSEBox;
    if (v.weight != 17.125) return 2210;
    v.tool = RSEPixelEraser;
    form = v.parameterForm;
    form.value.stringValue = @"17.5";
    if (v.parameterCommit(form)) return 2211;
    form.value.stringValue = @"17";
    if (!v.parameterCommit(form) || v.pixelSize != 17) return 2212;
    v.tool = RSEMosaic;
    form = v.parameterForm;
    form.value.stringValue = @"7";
    if (v.parameterCommit(form)) return 2213;
    form.value.stringValue = @"32";
    if (!v.parameterCommit(form) || v.weight != 8) return 2214;
    NSDictionary *defaults = [v.toolPresets.styles copy];
    NSData *json = [NSJSONSerialization dataWithJSONObject:@{@"version":@1,@"tools":defaults} options:0 error:NULL];
    if (![rsepDecode(json) isEqual:defaults] || rsepValid(RSECover,@{@"widthE5":@100000}) ||
        rsepValid(RSEMosaic,@{@"filterPx":@2}) || rsepValid(RSEText,@{@"fontE5":@800000,@"font":@8}))
        return 2215;
    v.tool = RSEEdit;
    RSEMark *box = rseEffectFixture(RSEBox,NSMakePoint(60,60),NSMakePoint(170,180));
    RSEMark *oval = rseEffectFixture(RSEOval,NSMakePoint(245,90),NSMakePoint(390,200));
    oval.weight = 5;
    NSArray *original = @[box,oval];
    v.marks = v.picks = original;
    form = v.parameterForm;
    commit = v.parameterCommit;
    if (!form.mixed || form.applyButton.enabled || commit(form)) return 2216;
    form.value.stringValue = @"17";
    [form refreshDraft:nil];
    CGImageRef image = (__bridge CGImageRef)source;
    NSData *before = rseFinishPixels(rseRender(image,v.full,v.marks));
    if (!before || v.marks.firstObject != box || !commit(form) || v.history.count != 1 ||
        v.picks.count != 2 || v.picks[0].weight != 17 || v.picks[1].weight != 17 ||
        ![v.toolPresets.styles isEqual:defaults] || commit(form)) return 2217;
    NSData *after = rseFinishPixels(rseRender(image,v.full,v.marks));
    if (!after || [before isEqual:after]) return 2218;
    [v invoke:RSEUndo];
    if (![v.marks isEqualToArray:original] ||
        ![before isEqual:rseFinishPixels(rseRender(image,v.full,v.marks))]) return 2219;
    [v invoke:RSERedo];
    if (![after isEqual:rseFinishPixels(rseRender(image,v.full,v.marks))]) return 2220;
    v.picks = @[box];
    RSEMark *mask = rseEffectFixture(RSECover,NSMakePoint(173,80),NSMakePoint(236,120));
    v.marks = @[box,mask];
    form = v.parameterForm;
    form.value.stringValue = @"20";
    if (!form || v.parameterCommit(form) || v.picked != box || v.history.count != 1) return 2221;
    commit = v.parameterCommit;
    v.picks = @[mask];
    if (commit(form) || v.parameterForm) return 2222;
    v.marks = v.picks = @[box,text];
    if (v.parameterForm) return 2223;
    puts("Numeric annotation panels validated presets, draft values, protected selections and undo.");
    return 0;
}

// No OS scroll events, preference installation or clipboard. Drive the same
// canvas entry used by -scrollWheel: with synthetic pointer positions.
static int rseSmokeParameterWheel(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,320,240)];
    v.overlay = YES;
    v.source = source;
    v.toolPresets = [RSEToolPresets new];
    [v configure];
    [v commitRectangle:v.full];
    BOOL (^wheel)(CGFloat,BOOL,NSEventModifierFlags,double) =
        ^BOOL(CGFloat delta, BOOL precise, NSEventModifierFlags flags, double time) {
            v.bar.hidden = v.hint.hidden = YES;
            return [v routeToolWheelAt:NSMakePoint(160,120) delta:NSMakePoint(0,delta) precise:precise
                flags:flags time:time phase:NSEventPhaseNone momentum:NSEventPhaseNone];
        };
    v.tool = RSEPen;
    if (!wheel(7,YES,0,1) || v.weight != 4 || !wheel(7,YES,0,1.1) || v.weight != 5) return 2100;
    // Switching tools cannot transfer fractions, even for the same parameter.
    wheel(7,YES,0,1.2);
    v.tool = RSELine;
    if (!wheel(7,YES,0,1.3) || v.weight != 4) return 2101;
    v.tool = RSEText;
    if (!wheel(3,NO,0,1.4)) return 2102;
    RSEMark *text = rseEffectFixture(RSEText,NSMakePoint(48,60),NSMakePoint(48,60));
    text.label = @"Sample";
    [v applyInkToMark:text];
    if (rseFontSize(text) != 23) return 2103;
    v.tool = RSENumber;
    wheel(-2,NO,0,1.5);
    RSEMark *number = rseEffectFixture(RSENumber,NSMakePoint(120,120),NSMakePoint(120,120));
    [v applyInkToMark:number];
    if (rseFontSize(number) != 18) return 2104;
    v.tool = RSEHighlight;
    wheel(1,NO,0,1.6);
    if (fabs(v.weight*5-21) > .0001) return 2105;
    v.tool = RSEHighlightBox;
    if (!wheel(-5,NO,0,1.7) || v.highlighterOpacity != 95 ||
        v.multiplyState != NSControlStateValueOn) return 2106;
    v.tool = RSEBox;
    wheel(4,NO,NSEventModifierFlagShift,1.8);
    if (!rseSameCorners(v.boxCorners,(RSEBoxCorners){{4,4,4,4},0})) return 2107;
    wheel(2,NO,0,1.9);
    if (v.weight != 6) return 2108;
    [v invoke:RSEWeight];
    if (v.weight != 8 || [v.toolPresets style:RSEBox][@"widthPx"]) return 2109;
    v.tool = RSEPen;
    if (v.weight != 5 || v.history.count) return 2110;
    NSDictionary *defaults = [v.toolPresets.styles copy];
    NSData *json = [NSJSONSerialization dataWithJSONObject:@{@"version":@1,@"tools":defaults} options:0 error:NULL];
    if (![rsepDecode(json) isEqual:defaults] || rsepValid(RSECover,@{@"widthPx":@5}) ||
        rsepValid(RSEPen,@{@"widthPx":@51}) || rsepValid(RSENumber,@{@"font":@500})) return 2111;

    v.tool = RSEEdit;
    RSEMark *box = rseEffectFixture(RSEBox,NSMakePoint(40,50),NSMakePoint(200,170));
    box.corners = (RSEBoxCorners){{2,0,7,49},1};
    RSEMark *oval = rseEffectFixture(RSEOval,NSMakePoint(250,80),NSMakePoint(390,200));
    oval.weight = 5;
    NSArray *original = @[box,oval];
    v.marks = v.picks = original;
    v.copiedOutput = [RSECopiedOutput new];
    CGImageRef pixels = (__bridge CGImageRef)source;
    NSData *before = rseFinishPixels(rseRender(pixels,v.full,v.marks));
    if (!wheel(1,NO,0,2) || !wheel(2,NO,0,2.1) || v.history.count != 1 ||
        v.picks.count != 2 || v.picks[0].weight != 5 || v.picks[1].weight != 8 || v.copiedOutput) return 2112;
    NSData *after = rseFinishPixels(rseRender(pixels,v.full,v.marks));
    if (!before || !after || [before isEqual:after]) return 2113;
    [v invoke:RSEUndo];
    if (![v.marks isEqualToArray:original] ||
        ![before isEqual:rseFinishPixels(rseRender(pixels,v.full,v.marks))]) return 2114;
    [v invoke:RSERedo];
    if (![after isEqual:rseFinishPixels(rseRender(pixels,v.full,v.marks))]) return 2115;
    if (!wheel(3,NO,NSEventModifierFlagShift,2.2) || v.history.count != 2 || v.picks.count != 2 ||
        !rseSameCorners(v.picks[0].corners,(RSEBoxCorners){{5,3,10,50},1}) || v.picks[1].weight != 8) return 2116;

    v.marks = v.picks = @[text];
    wheel(1,NO,0,3);
    if (rseFontSize(v.picked) != 24 || v.history.count != 3 ||
        ![v.toolPresets.styles isEqual:defaults]) return 2117;
    // An enlargement must not cross into a mask. A label that is already
    // concealed cannot be reduced to make the covered characters visible.
    RSEMark *label = v.picked;
    CGRect ink = CGRectIntegral(rseInkBounds(label));
    RSEMark *cover = rseEffectFixture(RSECover,NSMakePoint(NSMaxX(ink)+1,NSMinY(ink)),
        NSMakePoint(NSMaxX(ink)+60,NSMaxY(ink)));
    v.marks = @[label,cover];
    wheel(20,NO,0,4);
    if (v.picked != label || v.history.count != 3) return 2118;
    cover = rseEffectFixture(RSECover,NSMakePoint(NSMidX(ink),NSMinY(ink)),
        NSMakePoint(NSMaxX(ink),NSMaxY(ink)));
    v.marks = @[label,cover];
    wheel(-5,NO,0,5);
    if (v.picked != label || v.history.count != 3) return 2119;
    v.picks = @[cover];
    if (wheel(1,NO,0,6) || v.history.count != 3) return 2120;
    v.picks = nil;
    v.tool = RSEMosaic;
    if (wheel(1,NO,0,7)) return 2121;
    v.tool = RSEPen;
    v.draft = [RSEMark new];
    if (wheel(1,NO,0,8) || v.weight != 5) return 2122;
    v.draft = nil;
    v.working = YES;
    if (wheel(1,NO,0,9)) return 2123;

    RSECanvas *image = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,920,680)];
    image.source = source;
    image.toolPresets = [RSEToolPresets new];
    [image configure];
    [image layoutSubtreeIfNeeded];
    image.tool = RSELine;
    image.bar.hidden = image.hint.hidden = YES;
    NSPoint center = NSMakePoint(NSMidX(image.frameForImage),NSMidY(image.frameForImage));
    if ([image wheelParameterAt:center delta:1 precise:NO flags:0 time:10] ||
        [image wheelParameterAt:center delta:1 precise:NO flags:NSEventModifierFlagCommand time:10] ||
        [image wheelParameterAt:center delta:1 precise:NO flags:NSEventModifierFlagControl time:10] ||
        image.weight != 4) return 2124;
    if (![image routeToolWheelAt:center delta:NSMakePoint(0,14) precise:YES flags:NSEventModifierFlagOption
            time:11 phase:NSEventPhaseBegan momentum:NSEventPhaseNone] ||
        image.weight != 5 || image.history.count || !NSEqualRects(image.selection,image.full)) return 2125;
    if (![image routeToolWheelAt:center delta:NSMakePoint(0,-30) precise:YES flags:0
            time:11.2 phase:NSEventPhaseNone momentum:NSEventPhaseBegan] ||
        [image routeToolWheelAt:center delta:NSMakePoint(0,-30) precise:YES flags:0
            time:11.4 phase:NSEventPhaseBegan momentum:NSEventPhaseNone] || image.weight != 5) return 2126;
    puts("Annotation wheel shared tool steps, coalesced object edits and protected masked content.");
    return 0;
}

@interface RSEHelpFixture : RSECanvas
@property BOOL unfocused;
@end
@implementation RSEHelpFixture
- (BOOL)helpFocused { return !self.unfocused; }
- (NSPoint)loupePoint { return NSMakePoint(NSMidX(self.viewport),NSMidY(self.viewport)); }
@end

static int rseSmokeToolbarPosition(id source) {
    for (int capture=0; capture<2; ++capture) {
        RSEHelpFixture *v = [[RSEHelpFixture alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
        v.overlay = capture != 0;
        v.source = source;
        [v configure];
        NSRect crop = NSMakeRect(44,46,340,244);
        v.selection = crop;
        v.tool = RSEEdit;
        RSEMark *box = rseEffectFixture(RSEBox,NSMakePoint(100,120),NSMakePoint(190,160));
        v.marks = v.picks = @[box];
        [v refresh];
        [v layoutSubtreeIfNeeded];
        RSEStrip *bar = v.captureBar;
        NSRect initial = bar.frame, properties = bar.properties.frame;
        if (!bar.moveBar || ![v visibleCommand:RSEToolbarMore] ||
            [v.captureMoreMenu itemWithTag:RSEViewResetToolbar].enabled) return 4750;
        bar.moveBar(NSMakePoint(36,110));
        NSMenuItem *stale = [v.captureMoreMenu itemWithTag:RSEViewResetToolbar];
        if (!stale.enabled || stale.target != v || stale.action != @selector(chooseViewCommand:) ||
            NSEqualRects(bar.frame,initial)) return 4751;
        bar.moveBar(NSMakePoint(64,160));
        NSValue *manual = v.stripOrigin;
        [v chooseViewCommand:stale];
        if (!manual || v.stripOrigin != manual) return 4752;
        NSMenuItem *reset = [v.captureMoreMenu itemWithTag:RSEViewResetToolbar];
        bar.moving = YES;
        [v chooseViewCommand:reset];
        if (!bar.moving || v.stripOrigin != manual) return 4753;
        bar.moving = NO;
        v.unfocused = YES;
        [v chooseViewCommand:reset];
        v.unfocused = NO;
        if (v.stripOrigin != manual) return 4754;
        NSRect shifted = NSOffsetRect(crop,0,32);
        [v commitRectangle:shifted];
        [v refresh];
        [v layoutSubtreeIfNeeded];
        [v chooseViewCommand:reset];
        if (v.stripOrigin != manual || !NSEqualRects(v.selection,shifted)) return 4755;
        reset = [v.captureMoreMenu itemWithTag:RSEViewResetToolbar];
        NSArray *context = v.annotationContext;
        if (!reset.enabled || ![NSApp sendAction:reset.action to:reset.target from:reset] ||
            v.stripOrigin || [v.captureMoreMenu itemWithTag:RSEViewResetToolbar].enabled) return 4756;
        if (![v.annotationContext isEqual:context] || v.picked != box || v.marks.count != 1 ||
            v.history.count || v.undone.count || bar.moving) return 4757;
        // Only the capture toolbar should follow the shifted rectangle.
        BOOL followed = !NSEqualRects(initial,bar.frame);
        if (followed != v.overlay) return 4758;
        [v commitRectangle:crop];
        [v refresh];
        [v layoutSubtreeIfNeeded];
        if (!NSEqualRects(initial,bar.frame) || !NSEqualRects(properties,bar.properties.frame)) return 4759;
    }
    puts("Capture toolbar resumed following the selection and image toolbar reset its position without changing edits.");
    return 0;
}

static NSEvent *rseHelpEvent(unsigned short key, NSEventModifierFlags flags, BOOL repeat) {
    NSString *s = key == 122 ? @"\uf704" : key == 53 ? @"\033" : @"";
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags
        timestamp:0 windowNumber:0 context:nil characters:s charactersIgnoringModifiers:s
        isARepeat:repeat keyCode:key];
}

static int rseSmokeCaptureHelp(id source) {
    NSNumber *saved = rseTestKeyHints, *language = rseTestToolbarChinese;
    NSDictionary *layout = rseTestToolbarSettings;
    @try {
        rseTestToolbarChinese = @NO;
        rseTestKeyHints = nil;
        rseTestToolbarSettings = @{@"tools":@[@"text",@"pen",@"line"],@"grouped":@YES};
        RSEHelpFixture *v = [[RSEHelpFixture alloc] initWithFrame:NSMakeRect(0,0,800,600)];
        v.overlay = YES;
        v.source = source;
        [v configure];
        [v layoutSubtreeIfNeeded];
        if (!v.keyCard || v.keyCard.hidden || !NSContainsRect(v.bounds,v.keyCard.frame) ||
            [v.keyCard hitTest:v.keyCard.frame.origin]) return 3500;
        NSEvent *f1 = rseHelpEvent(122,NSEventModifierFlagFunction,NO);
        NSEvent *help = rseHelpEvent(122,NSEventModifierFlagFunction|NSEventModifierFlagShift,NO);
        NSEvent *esc = rseHelpEvent(53,0,NO);
        [v keyDown:f1];
        [v keyDown:rseHelpEvent(122,0,YES)];
        [v layoutSubtreeIfNeeded];
        if (v.keyCard || v.shortcutHelp || RSEToolLayout.keyHints || ![rseTestToolbarSettings isEqual:v.toolLayout.profile])
            return 3501;
        [v keyDown:help];
        [v layoutSubtreeIfNeeded];
        RSEHelpOverlay *panel = v.shortcutHelp;
        NSString *body = panel.body.text.string;
        if (!panel || !NSContainsRect(v.bounds,panel.card) ||
            ![body containsString:@"1     Text"] || ![body containsString:@"2     Pen"] ||
            ![body containsString:@"3     Arrow"] || ![body containsString:@"⇧F1"] ||
            ![body containsString:@"⇧M"] || [body containsString:@"4     "]) return 3502;
        [v setFrameSize:NSMakeSize(380,270)];
        [v layoutSubtreeIfNeeded];
        [panel layoutSubtreeIfNeeded];
        if (!NSContainsRect(v.bounds,panel.card) || !NSContainsRect(panel.card,panel.closeButton.frame) ||
            NSHeight(panel.body.frame) <= NSHeight(panel.scroll.frame)) return 3503;
        NSEvent *all = rseSmokeDigit(@"a",NSEventModifierFlagCommand,NO);
        if (![v performKeyEquivalent:all] || !NSIsEmptyRect(v.selection)) return 3504;
        rseTestToolbarChinese = @YES;
        [v editorLanguageChanged:nil];
        if (![panel.body.text.string containsString:@"1     文字"] ||
            ![panel.body.text.string containsString:@"快捷键"]) return 3505;
        [v keyDown:esc];
        if (v.shortcutHelp || v.renderCancelled || RSEToolLayout.keyHints) return 3506;
        [v setFrameSize:NSMakeSize(800,600)];
        [v keyDown:f1];
        [v layoutSubtreeIfNeeded];
        if (!v.keyCard || !RSEToolLayout.keyHints) return 3507;
        [v commitRectangle:NSMakeRect(144,124,128,96)];
        [v refresh];
        [v layoutSubtreeIfNeeded];
        [v keyDown:f1];
        if (v.keyCard || !v.shortcutHelp || ![v.shortcutHelp.body.text.string containsString:@"当前工具栏"])
            return 3508;
        [v keyDown:f1];
        [v keyDown:rseSmokeDigit(@"1",0,NO)];
        if (v.shortcutHelp || v.tool != RSEText) return 3509;
        [v keyDown:rseSmokeDigit(@"1",0,NO)];
        if (v.tool != RSENumber) return 3510;
        [v invoke:RSESelect];
        [v layoutSubtreeIfNeeded];
        NSEvent *down = rseHelpEvent(58,NSEventModifierFlagOption,NO);
        NSEvent *up = rseHelpEvent(58,0,NO);
        [v flagsChanged:down];
        [v flagsChanged:rseHelpEvent(56,NSEventModifierFlagOption|NSEventModifierFlagShift,NO)];
        [v flagsChanged:up];
        [v flagsChanged:down];
        [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,208,172)];
        [v flagsChanged:up];
        [v invoke:RSECancel];
        if (v.guides || v.selecting) return 3511;
        [v flagsChanged:down];
        v.unfocused = YES;
        [v windowDidResignKey:nil];
        v.unfocused = NO;
        [v flagsChanged:up];
        if (v.guides) return 3512;
        RSEMark *cover = rseEffectFixture(RSECover,NSMakePoint(160,140),NSMakePoint(183,162));
        v.marks = @[cover];
        CGImageRef input = (__bridge CGImageRef)source;
        NSData *before = rseFinishPixels(rseFinalPixels(input,v.selection,v.marks,nil,nil,(RSFStyle){0},RSECopy));
        [v flagsChanged:down];
        [v flagsChanged:up];
        [v mouseMoved:rseLassoEvent(v,NSEventTypeMouseMoved,480,340)];
        NSRect image = v.frameForImage;
        if (!v.guides || !v.guideTracking || !v.guideX || !v.guideY || v.guideX.hidden || v.guideY.hidden ||
            [v.guideX hitTest:NSZeroPoint] || NSHeight(v.guideX.frame) != NSHeight(image) ||
            NSWidth(v.guideY.frame) != NSWidth(image) || fabs(NSMidX(v.guideX.frame)-600)>1 ||
            fabs(NSMidY(v.guideY.frame)-425)>1) return 3513;
        NSMenuItem *guides = [v.captureMoreMenu itemWithTag:RSEViewGuides];
        if (!guides.enabled || guides.state != NSControlStateValueOn) return 3514;
        id savedImage = rseFinalPixels(input,v.selection,v.marks,nil,nil,(RSFStyle){0},RSESave);
        if (![before isEqual:rseFinishPixels(rseDecode(rseEncode(savedImage)))] ||
            !rseEffectPixel(before,24,24,0,0,0) || !rseEffectPixel(before,88,70,255,255,255)) return 3515;
        [v chooseViewCommand:[v.captureMoreMenu itemWithTag:RSEViewHelp]];
        if (!v.shortcutHelp || !v.guideX.hidden || !v.guideY.hidden) return 3516;
        [v keyDown:esc];
        [v chooseViewCommand:guides];
        if (v.guides || v.guideTracking || !v.guideX.hidden || v.history.count) return 3517;
        RSEHelpFixture *file = [[RSEHelpFixture alloc] initWithFrame:NSMakeRect(0,0,880,640)];
        file.source = source;
        [file configure];
        [file layoutSubtreeIfNeeded];
        [file flagsChanged:down];
        if (!file.temporaryGuides || file.guides || !file.guideX || file.guideX.hidden) return 3518;
        [file flagsChanged:up];
        if (file.temporaryGuides || !file.guideX.hidden || file.guideTracking) return 3519;
        [file keyDown:f1];
        if (!file.shortcutHelp || file.keyCard || ![file.shortcutHelp.body.text.string containsString:@"⌘0"] ||
            [file.shortcutHelp.body.text.string containsString:@"录屏"]) return 3520;
        puts("Capture help and guides passed custom shortcuts, bilingual overlays, chord cancellation and clean export.");
        return 0;
    } @finally {
        rseTestToolbarSettings = layout;
        rseTestToolbarChinese = language;
        rseTestKeyHints = saved;
    }
}

static int rseSmokeCropResize(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,320,240)];
    v.overlay = YES;
    v.source = source;
    [v configure];
    [v layoutSubtreeIfNeeded];
    if (v.scale != .5) return 3300;
    NSRect original = NSMakeRect(160,120,160,80);
    const uint32_t zones[] = {5,4,6,1,2,9,8,10};
    for (int i=0; i<8; i++) {
        uint32_t edges = zones[i];
        [v commitRectangle:original];
        CGFloat x = edges & 1 ? 60 : edges & 2 ? 540 : 240;
        CGFloat y = edges & 4 ? 30 : edges & 8 ? 410 : 160;
        [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,x,y)];
        if (!v.selecting || v.cropEdges != edges) return 3301+i;
        // End far from the original zone on single-edge drags. The other
        // axis must remain fixed from mouse-down to mouse-up.
        x = edges & 1 ? 128 : 352;
        y = edges & 4 ? 88 : 232;
        NSRect expected = NSMakeRect(edges & 1 ? 128 : 160,edges & 4 ? 88 : 120,
                                     edges & 3 ? 192 : 160,edges & 12 ? 112 : 80);
        [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,x,y)];
        if (!NSEqualRects(v.rectanglePreview,expected) || !NSEqualRects(v.selection,original)) return 3310+i;
        [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,x,y)];
        if (v.selecting || !NSEqualRects(v.selection,expected) || v.history.count) return 3320+i;
    }
    [v commitRectangle:original];
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,500,300)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,400,145)];
    if (!NSEqualRects(v.rectanglePreview,NSMakeRect(160,120,240,25))) return 3330;
    [v flagsChanged:rseSmokeDigit(@"",NSEventModifierFlagShift,NO)];
    NSRect sized = NSMakeRect(160,120,240,120);
    if (!NSEqualRects(v.rectanglePreview,sized)) return 3331;
    NSPoint location = rseLassoEvent(v,NSEventTypeLeftMouseUp,400,145).locationInWindow;
    [v mouseUp:[NSEvent mouseEventWithType:NSEventTypeLeftMouseUp location:location
        modifierFlags:NSEventModifierFlagShift timestamp:1 windowNumber:0 context:nil eventNumber:1 clickCount:1 pressure:0]];
    if (!NSEqualRects(v.selection,sized)) return 3332;
    [v flagsChanged:rseSmokeDigit(@"",0,NO)];
    for (int i=0; i<2; ++i) {
        [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,169,160)];
        [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,185,370)];
        if (!NSEqualRects(v.rectanglePreview,NSMakeRect(176,120,224,120))) return 3333;
        if (i) [v windowDidResignKey:nil];
        else for (int repeat=0; repeat<2; ++repeat) {
            [v keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
                timestamp:1 windowNumber:0 context:nil characters:@"\x1b" charactersIgnoringModifiers:@"\x1b"
                isARepeat:repeat != 0 keyCode:53]];
        }
        [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,185,370)];
        if (v.selecting || v.moving || v.cropEdges || !NSIsEmptyRect(v.rectanglePreview) ||
            v.renderCancelled || v.bar.hidden || !NSEqualRects(v.selection,sized)) return 3334;
    }
    [v commitRectangle:NSMakeRect(160,120,160,96)];
    RSEMark *cover = rseEffectFixture(RSECover,NSMakePoint(176,136),NSMakePoint(204,160));
    [v commit:cover];
    [v invoke:RSEEdit];
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,550,180)];
    [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,288,330)];
    NSRect cropped = NSMakeRect(160,120,128,96);
    if (!NSEqualRects(v.selection,cropped) || v.tool != RSEEdit || v.history.count != 1 ||
        v.marks.firstObject != cover) return 3335;
    id output = rseFinalPixels((__bridge CGImageRef)source,v.selection,v.marks,nil,nil,(RSFStyle){0},RSESave);
    NSData *pixels = rseFinishPixels(rseDecode(rseEncode(output)));
    if (!rseEffectPixel(pixels,24,24,0,0,0) || !rseEffectPixel(pixels,96,70,255,255,255)) return 3336;
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,220,190)];
    if (!v.marquee || !v.editingDrag || v.selecting) return 3337;
    [v invoke:RSECancel];
    [v invoke:RSEUndo];
    if (v.marks.count || !NSEqualRects(v.selection,cropped)) return 3338;
    [v invoke:RSERedo];
    if (v.marks.firstObject != cover || !NSEqualRects(v.selection,cropped)) return 3339;
    [v rightMouseDown:nil];
    [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,80,90)];
    [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,140,170)];
    [v flagsChanged:rseSmokeDigit(@"",NSEventModifierFlagShift,NO)];
    if (!NSEqualRects(v.rectanglePreview,NSMakeRect(80,90,80,80))) return 3340;
    [v invoke:RSECancel];
    RSECanvas *image = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,680)];
    image.source = source;
    [image configure];
    [image invoke:RSESelect];
    [image layoutSubtreeIfNeeded];
    [image mouseDown:rseLassoEvent(image,NSEventTypeLeftMouseDown,2,235)];
    [image mouseUp:rseLassoEvent(image,NSEventTypeLeftMouseUp,34,260)];
    if (!NSEqualRects(image.selection,NSMakeRect(32,0,608,480))) return 3341;
    puts("Shared crop resize passed eight directions, Shift aspect, cancellation and selection safety.");
    return 0;
}

static int rseSmokeSelectionWheel(id source) {
    RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,320,240)];
    v.overlay = YES;
    v.source = source;
    [v configure];
    if (v.scale != .5) return 2000;
    NSRect original = NSMakeRect(120,80,160,100);
    [v commitRectangle:original];
    RSEMark *mask = rseEffectFixture(RSECover,NSMakePoint(143,99),NSMakePoint(163,125));
    v.marks = @[mask];
    v.copiedOutput = [RSECopiedOutput new];
    // Keep the gesture over canvas pixels even on a narrow, wrapped toolbar.
    void (^wheel)(CGFloat,BOOL,double,BOOL) = ^(CGFloat delta, BOOL fine, double time, BOOL momentum) {
        v.bar.hidden = v.hint.hidden = YES;
        [v wheelSelectionAt:NSMakePoint(90,70) delta:delta precise:fine time:time momentum:momentum];
    };
    wheel(7,YES,1,NO);
    if (!NSEqualRects(v.selection,original) || !v.copiedOutput) return 2001;
    wheel(7,YES,1.1,NO);
    if (!NSEqualRects(v.selection,NSInsetRect(original,-1,-1)) || v.copiedOutput ||
        v.marks.firstObject != mask || v.history.count || v.undone.count) return 2002;
    wheel(-1,NO,1.2,NO);
    if (!NSEqualRects(v.selection,original)) return 2003;
    wheel(7,YES,1.3,NO);
    wheel(7,YES,2.1,NO);  // Quiet time resets the previous half step.
    wheel(-7,YES,2.2,NO); // Reversing starts another gesture.
    wheel(-7,YES,2.3,YES);
    wheel(-7,YES,2.4,NO);
    if (!NSEqualRects(v.selection,original)) return 2004;
    v.draft = [RSEMark new];
    wheel(2,NO,3,NO);
    v.draft = nil;
    v.shape = [RSShape new];
    wheel(1,NO,4,NO);
    v.shape = nil;
    v.selecting = YES;
    wheel(4,NO,5,NO);
    v.selecting = NO;
    v.working = YES;
    wheel(1,NO,6,NO);
    v.working = NO;
    v.tool = RSEArrow;
    wheel(1,NO,7,NO);
    v.tool = RSESelect;
    if (!NSEqualRects(v.selection,original) || v.history.count) return 2005;
    [v commitRectangle:NSMakeRect(0,0,4,3)];
    wheel(-5,NO,8,NO);
    if (!NSEqualRects(v.selection,NSMakeRect(1,1,2,1))) return 2006;
    wheel(2,NO,9,NO);
    if (!NSEqualRects(v.selection,NSMakeRect(0,0,6,5)) || v.marks.firstObject != mask) return 2007;
    puts("Selection wheel resized confirmed rectangles in source pixels and ignored masks, drafts and momentum.");
    return 0;
}

extern bool rustshot_multiscreen_check(void);
int rustshot_macos_canvas_smoke(void) {
    if (!NSThread.isMainThread) return 1;
    @autoreleasepool {
        @try {
            [NSApplication sharedApplication];
            if (!rustshot_scroll_check()) return 10;
            if (!rustshot_multiscreen_check()) return 15;
            if (!rseSmokeQuickSave() || !rsqSettingsSmoke()) return 30;
            if (!rsqSaveAsSmoke()) return 168;
            int effects = rseSmokeEffects();
            if (effects) return effects;
            int filters = rseSmokeFilters();
            if (filters) return filters;
            int fill = rseSmokeLocalFill();
            if (fill) return fill;
            int loupe = rseSmokeLoupe();
            if (loupe) return loupe;
            CGContextRef ctx = rseBitmap(640,480);
            if (!ctx) return 2;
            CGContextSetRGBFillColor(ctx,1,1,1,1);
            CGContextFillRect(ctx,CGRectMake(0,0,640,480));
            id source = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
            CGContextRelease(ctx);
            if (!rseSmokeApplyPin(source)) return 31;
            int cropResize = rseSmokeCropResize(source);
            if (cropResize) return cropResize;
            int captureHelp = rseSmokeCaptureHelp(source);
            if (captureHelp) return captureHelp;
            int wheel = rseSmokeSelectionWheel(source);
            if (wheel) return wheel;
            int parameters = rseSmokeParameterWheel(source);
            if (parameters) return parameters;
            int spots = rseSmokeSpotlightEditor(source);
            if (spots) return spots;
            int numeric = rseSmokeNumericPanel(source);
            if (numeric) return numeric;
            int sizes = rseSmokeSizePopup(source);
            if (sizes) return sizes;
            int propertyPanel = rseSmokePropertyPopup(source);
            if (propertyPanel) return propertyPanel;
            int choicePanels = rseSmokeChoicePanels(source);
            if (choicePanels) return choicePanels;
            int recovery = rseSmokeHiddenToolbar(source);
            if (recovery) return recovery;
            int colourPanel = rseSmokeColourPopup(source);
            if (colourPanel) return colourPanel;
            int typography = rseSmokeTypography(source);
            if (typography) return typography;
            int smoothing = rseSmokeSmoothing(source);
            if (smoothing) return smoothing;
            int blend = rseSmokeBlend(source);
            if (blend) return blend;
            int strokeAndNumber = rseSmokeStrokeAndNumber(source);
            if (strokeAndNumber) return strokeAndNumber;
            int pinDocument = rseSmokePinDocument();
            if (pinDocument) return pinDocument;
            int pinStrokes = rseSmokePinStrokes(source,NO);
            if (!pinStrokes) pinStrokes = rseSmokePinStrokes(source,YES);
            if (pinStrokes) return pinStrokes;
            int groups = rseSmokeGroups(source);
            if (groups) return groups;
            int annotationShortcuts = rseSmokeAnnotationShortcuts(source);
            if (annotationShortcuts) return annotationShortcuts;
            int vertices = rseSmokePolylineVertices(source);
            if (vertices) return vertices;
            int rotation = rseSmokeRotation(source);
            if (rotation) return rotation;
            int marquee = rseSmokeMarquee(source);
            if (marquee) return marquee;
            int directRegions = rseSmokeDirectRegions(source);
            if (directRegions) return directRegions;
            int recognition = rseDirectRecognitionSmoke();
            if (recognition) return recognition;
            int flowSources = rseSmokeFlowSources(source);
            if (flowSources) return flowSources;
            int derivedRegions = rseSmokeDerivedRegions(source);
            if (derivedRegions) return derivedRegions;
            for (int mode=0; mode<3; ++mode) {
                int flow = rseSmokeSavePinFlow(source,mode==1,mode==2);
                if (flow) return flow;
            }
            puts("Region flows checked screen identity, edit confirmation and resumable copy, save and pin actions.");
            int copySave = rseSmokeCopySave(source);
            if (copySave) return copySave;
            int finishActions = rseSmokeFinishActions(source);
            if (finishActions) return finishActions;
            int copyPin = rseSmokeCopyPin(source);
            if (copyPin) return copyPin;
            puts("Editor finish actions, Return, double-click and toolbar dispatch passed.");
            int lasso = rseSmokeLasso(source);
            if (lasso) return lasso;
            int paragraphs = rseSmokeParagraphs();
            if (paragraphs) return paragraphs;
            int table = rseSmokeTable();
            if (table) return table;
            int stitched = rseSmokeStitch(source);
            if (stitched) return stitched;
            int watermark = rseSmokeWatermark(source);
            if (watermark) return watermark;
            int formSmoke = rswFormSmoke();
            if (formSmoke) return formSmoke;
            int watermarkRow = rseSmokeWatermarkRow(source);
            if (watermarkRow) return watermarkRow;
            int dashSmoke = rseSmokeDashEditor(source);
            if (dashSmoke) return dashSmoke;
            int finish = rseSmokeFinish(source);
            if (finish) return finish;
            int quickLook = rseSmokeFinishPicker(source);
            if (quickLook) return quickLook;
            int colour = rseSmokeColour(source);
            if (colour) return colour;
            int presets = rseSmokePresets(source);
            if (presets) return presets;
            int multiline = rseSmokeMultiline(source);
            if (multiline) return multiline;
            int textSelection = rseSmokeTextSelection(source);
            if (textSelection) return textSelection;
            int textWrap = rseSmokeTextWrap(source);
            if (textWrap) return textWrap;
            int textStyle = rseSmokeTextStyle(source);
            if (textStyle) return textStyle;
            int arrows = rseSmokeArrows(source);
            if (arrows) return arrows;
            int figures = rseSmokeFigures(source);
            if (figures) return figures;
            int corners = rseSmokeCorners(source);
            if (corners) return corners;
            int markerRadius = rseSmokeHighlightRadius(source);
            if (markerRadius) return markerRadius;
            int markerPin = rseSmokeHighlightRadiusPin(source);
            if (markerPin) return markerPin;
            int resize = rseSmokeResize(source);
            if (resize) return resize;
            int groupResize = rseSmokeGroupResize(source);
            if (groupResize) return groupResize;
            int smart = rseSmokeSmart(source);
            if (smart) return smart;
            int find = rseSmokeFind(source);
            if (find) return find;
            int erasers = rseSmokeErasers(source);
            if (erasers) return erasers;
            int polyline = rseSmokePolyline(source);
            if (polyline) return polyline;
            int toolbar = rseSmokeToolbar(source);
            if (toolbar) return toolbar;
            int toolbarPosition = rseSmokeToolbarPosition(source);
            if (toolbarPosition) return toolbarPosition;
            int objects = rseSmokeObjects(source);
            if (objects) return objects;
            RSECanvas *canvas = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,880,600)];
            canvas.source = source;
            [canvas configure];
            [canvas layoutSubtreeIfNeeded];
            // One button per tag plus More, except Apply, Scroll and Movie.
            if (canvas.bar.subviews.count != RSECopyAndSave-1 || NSIsEmptyRect(canvas.frameForImage)) return 3;
            NSRect fit = canvas.frameForImage;
            NSPoint focus = NSMakePoint(NSMidX(fit),NSMidY(fit)-12);
            [canvas zoomTo:3 at:focus];
            NSRect magnified = canvas.frameForImage;
            if (fabs(NSWidth(magnified)-3*NSWidth(fit)) > .01 ||
                fabs((focus.y-NSMinY(magnified))/3 - (focus.y-NSMinY(fit))) > .01) return 13;
            [canvas zoomTo:1 at:focus];
            if (fabs(NSMidX(canvas.frameForImage)-NSMidX(fit)) > .01 ||
                fabs(NSMidY(canvas.frameForImage)-NSMidY(fit)) > .01) return 14;
            for (NSButton *button in canvas.bar.subviews) {
                if (button.hidden) continue;
                if (!NSContainsRect(canvas.bar.bounds,button.frame)) return 4;
                if (button.tag >= RSEColour || button.tag == RSEPolygon || button.tag == RSERegions || button.tag == RSELasso) continue;
                [canvas press:button];
                if (canvas.tool != button.tag) return 5;
            }
            canvas.selection = NSMakeRect(10,20,380,300);
            for (NSInteger tool = RSEPen; tool <= RSECover; tool++) {
                RSEMark *m = [RSEMark new];
                m.tool = tool;
                m.start = NSMakePoint(20+tool*10,40+tool*6);
                m.end = NSMakePoint(240,200);
                m.weight = 4;
                m.label = tool == RSENumber ? @"1" : @"测试 EaClip";
                m.colour = NSColor.systemRedColor;
                [canvas commit:m];
            }
            [canvas invoke:RSEUndo];
            if (canvas.undone.count != 1) return 6;
            [canvas invoke:RSERedo];
            if (canvas.marks.count != RSECover-RSEPen+1 || canvas.undone.count) return 7;
            id pixels = rseRender((__bridge CGImageRef)source,canvas.selection,canvas.marks);
            id decoded = rseDecode(rseEncode(pixels));
            if (!decoded || CGImageGetWidth((__bridge CGImageRef)decoded) != 380 ||
                CGImageGetHeight((__bridge CGImageRef)decoded) != 300) return 8;
            RSECanvas *overlay = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1024,700)];
            overlay.overlay = YES;
            overlay.source = source;
            overlay.displayID = 1;
            [overlay configure];
            overlay.selection = overlay.full;
            [overlay refresh];
            [overlay layoutSubtreeIfNeeded];
            if (overlay.bar.subviews.count != RSECopyAndSave+2 || ![overlay.bar viewWithTag:RSEComplete]) return 11;
            for (NSButton *button in overlay.bar.subviews) {
                if ((button.tag == RSEScroll || button.tag == RSEMovie) && !button.enabled) return 12;
            }
            int shapes = rseSmokeShapes(source);
            if (shapes) return shapes;
            int shifted = rseSmokeShift(source);
            return shifted ? shifted : rseSmokeEditing(overlay);
        } @catch (NSException *error) {
            NSLog(@"Offscreen canvas failed: %@ %@", error.name, error.reason);
            return 9;
        }
    }
}
#endif

#ifdef RUSTSHOT_SMOKE
#import "../../../scripts/macos_demo/editor.h"
#endif
