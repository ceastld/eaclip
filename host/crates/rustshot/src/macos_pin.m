// Pins live in memory by default. The manager owns every panel, including hidden and
// click-through panels. AppKit objects never cross the image decoding queue.
#import <AppKit/AppKit.h>
#import "macos_language.h"
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import "macos_quick_save.h"
#import "macos_pin_ocr.h"
#import "macos_pin_document.h"
#import <dispatch/dispatch.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern int rustshot_macos_clipboard_version(int64_t *);
extern int rustshot_publish_pin_png(NSPasteboard *, NSData *, NSInteger);
extern bool rustshot_macos_editor_active(void);

// Keep in sync with PinError and check() in macos_pin.rs.
enum {
    PinOK, PinMainThread, PinInvalid, PinTooLarge, PinLimit,
    PinNoClipboard, PinNoScreen, PinUnavailable, PinNoClosedPin
};
enum {
    MaxPins = 24, MaxPending = 2, MaxEncoded = 64 * 1024 * 1024,
    MaxPixels = 40000000, MaxResident = 512 * 1024 * 1024,
    MaxText = 1024 * 1024, MaxPreviewPixels = 32000000, MaxPreviewBytes = 32 * 1024 * 1024
};

static NSString *label(NSString *zh, NSString *en) {
    return rsUIIsChinese() ? zh : en;
}

static CGFloat clampValue(CGFloat value, CGFloat low, CGFloat high) {
    return MIN(high, MAX(low, value));
}

// Work entirely in points. A monitor to the left or below the primary display
// has a negative origin. Refit when a pin is recovered on a smaller display.
static NSRect fittedFrame(NSSize natural, CGFloat zoom, NSPoint center, NSRect work) {
    CGFloat maxW = MAX(1, work.size.width), maxH = MAX(1, work.size.height);
    CGFloat scale = MIN(zoom, MIN(maxW / natural.width, maxH / natural.height));
    CGFloat w = MIN(maxW, MAX(86, round(natural.width * scale)));
    CGFloat h = MIN(maxH, MAX(44, round(natural.height * scale)));
    return NSMakeRect(clampValue(round(center.x - w / 2), NSMinX(work), NSMaxX(work) - w),
                      clampValue(round(center.y - h / 2), NSMinY(work), NSMaxY(work) - h), w, h);
}

// Compact mode only changes display geometry. Copies, saves, the session
// snapshot and the edit history keep the original pixels and expanded scale.
static NSRect pinFrame(NSSize natural, CGFloat zoom, NSPoint center, NSRect work, BOOL compact) {
    if (compact) zoom = MIN(zoom * .6, MIN(158 / natural.width, 110 / natural.height));
    return fittedFrame(natural,zoom,center,work);
}

static CGFloat pinWheelDelta(CGFloat y, CGFloat x, BOOL precise, BOOL fine) {
    // Shift can cause AppKit to deliver a vertical wheel on the horizontal axis.
    CGFloat units = fine && y == 0 ? x : y;
    if (!isfinite(units)) return 0;
    CGFloat step = clampValue(units * (precise ? .006 : .10), -.25, .25);
    return fine ? step / 4 : step;
}

static NSScreen *pointerScreen(void) {
    NSPoint point = NSEvent.mouseLocation;
    for (NSScreen *screen in NSScreen.screens) {
        if (NSPointInRect(point, screen.frame)) return screen;
    }
    return NSScreen.mainScreen ?: NSScreen.screens.firstObject;
}

static NSData *pngData(CGImageRef image) {
    NSMutableData *result = [NSMutableData data];
    CGImageDestinationRef dest = CGImageDestinationCreateWithData(
        (__bridge CFMutableDataRef)result, CFSTR("public.png"), 1, NULL);
    if (!dest) return nil;
    CGImageDestinationAddImage(dest, image, NULL);
    BOOL ok = CGImageDestinationFinalize(dest);
    CFRelease(dest);
    return ok && result.length && result.length <= MaxEncoded ? [result copy] : nil;
}

static NSArray<NSPasteboardType> *rasterTypes(void) {
    return @[NSPasteboardTypePNG, NSPasteboardTypeTIFF, @"public.jpeg", @"public.heic",
             @"public.heif", @"org.webmproject.webp", @"com.compuserve.gif", @"com.microsoft.bmp"];
}

typedef struct {
    const uint8_t *bytes;
    size_t length;
} RSPinImageInput;

static int checkBatch(const RSPinImageInput *images, size_t count) {
    if (!images || !count) return PinInvalid;
    if (count > MaxPins) return PinLimit;
    size_t remaining = MaxEncoded;
    for (size_t i = 0; i < count; ++i) {
        if (!images[i].bytes || !images[i].length) return PinInvalid;
        if (images[i].length > remaining) return PinTooLarge;
        remaining -= images[i].length;
    }
    return PinOK;
}

static CGContextRef pinBitmap(size_t w, size_t h, void *pixels) CF_RETURNS_RETAINED;

// Decode on a serial worker. Detached previews get independent, premultiplied
// pixels and a new PNG without the source's metadata or hidden transparent RGB.
static CGImageRef decodePinImage(NSData *data, BOOL allowOther, NSData **png,
                                 NSUInteger remaining, BOOL detached) CF_RETURNS_RETAINED;
static CGImageRef decodePinImage(NSData *data, BOOL allowOther, NSData **png,
                                 NSUInteger remaining, BOOL detached) {
    if (!data.length || data.length > MaxEncoded) return NULL;
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
    if (!source) return NULL;
    @try {
        CFStringRef type = CGImageSourceGetType(source);
        if (!type || CGImageSourceGetCount(source) != 1 ||
            CGImageSourceGetStatus(source) != kCGImageStatusComplete) return NULL;
        BOOL isPNG = CFEqual(type, CFSTR("public.png"));
        if (!isPNG && (!allowOther || ![rasterTypes() containsObject:(__bridge NSString *)type]))
            return NULL;
        NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
        NSUInteger width = [props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntegerValue];
        NSUInteger height = [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntegerValue];
        if (!width || !height || width > 32768 || height > 32768 || width > MaxPixels / height)
            return NULL;
        if (detached && width > MaxPreviewPixels / height) return NULL;
        // Preflight a full RGBA raster before requesting pixels from ImageIO.
        // Check the actual stride and converted PNG again after decode.
        if (width * height * 4 + (isPNG ? data.length : 0) > remaining) return NULL;
        NSDictionary *options = @{
            (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
            (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
            (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(MAX(width, height)),
            (__bridge NSString *)kCGImageSourceShouldCacheImmediately: @YES
        };
        CGImageRef image = CGImageSourceCreateThumbnailAtIndex(
            source, 0, (__bridge CFDictionaryRef)options);
        if (!image) return NULL;
        if (detached) {
            size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
            if (!w || !h || w > 32768 || h > 32768 || w > MaxPreviewPixels / h) {
                CGImageRelease(image);
                return NULL;
            }
            CGContextRef context = pinBitmap(w,h,NULL);
            if (context) {
                CGContextClearRect(context,CGRectMake(0,0,w,h));
                CGContextDrawImage(context,CGRectMake(0,0,w,h),image);
            }
            CGImageRelease(image);
            if (!context) return NULL;
            image = CGBitmapContextCreateImage(context);
            CGContextRelease(context);
            if (!image) return NULL;
        }
        *png = isPNG && !detached ? data : pngData(image);
        size_t rows = CGImageGetHeight(image), stride = CGImageGetBytesPerRow(image);
        if (!*png || !rows || !stride || (*png).length > remaining ||
            stride > (remaining - (*png).length) / rows ||
            CGImageSourceGetStatusAtIndex(source, 0) != kCGImageStatusComplete) {
            CGImageRelease(image);
            return NULL;
        }
        return image;
    } @finally {
        CFRelease(source);
    }
}

static CGImageRef decodeBounded(NSData *data, BOOL allowOther, NSData **png,
                                 NSUInteger remaining) CF_RETURNS_RETAINED;
static CGImageRef decodeBounded(NSData *data, BOOL allowOther, NSData **png, NSUInteger remaining) {
    return decodePinImage(data,allowOther,png,remaining,NO);
}

static CGImageRef decodeImage(NSData *data, BOOL allowOther, NSData **png) CF_RETURNS_RETAINED;
static CGImageRef decodeImage(NSData *data, BOOL allowOther, NSData **png) {
    return decodeBounded(data, allowOther, png, MaxResident);
}

@interface RSPreparedPin : NSObject
@property(nonatomic, strong) id pixels;
@property(nonatomic, strong) NSData *png;
// In-memory identity only. A reopened panel always receives its own key.
@property(nonatomic, strong) NSUUID *embeddedKey;
@end
@implementation RSPreparedPin
@end

static NSArray<RSPreparedPin *> *prepareBatch(NSArray<NSData *> *inputs, NSUInteger remaining) {
    if (!inputs.count || inputs.count > MaxPins) return nil;
    NSMutableArray<RSPreparedPin *> *ready = [NSMutableArray arrayWithCapacity:inputs.count];
    for (NSData *data in inputs) {
        @autoreleasepool {
            NSData *png = nil;
            CGImageRef image = decodeBounded(data, YES, &png, remaining);
            if (!image) return nil;
            remaining -= png.length + CGImageGetHeight(image) * CGImageGetBytesPerRow(image);
            RSPreparedPin *pin = [RSPreparedPin new];
            pin.pixels = CFBridgingRelease(image);
            pin.png = png;
            [ready addObject:pin];
        }
    }
    return ready;
}

// Convert AppKit points (bottom left) to image pixels (top left), accounting
// for letterboxing, display scale and drags in either direction.
static NSRect imageFrame(NSRect bounds, NSSize pixels) {
    CGFloat k = MIN(NSWidth(bounds) / pixels.width, NSHeight(bounds) / pixels.height);
    return NSMakeRect(NSMidX(bounds) - pixels.width * k / 2,
                      NSMidY(bounds) - pixels.height * k / 2, pixels.width * k, pixels.height * k);
}

// Same source-point projection as pin_zoom::PointerAnchor. AppKit supplies
// bottom-left, window-local points for both the mouse and pinch gestures.
extern bool rustshot_pin_anchor(const double geometry[10], bool reuse, double state[6]);
typedef NS_ENUM(NSInteger, RSPinAnchorMode) {
    RSPinPointer, RSPinTopLeft, RSPinCenter
};
typedef struct {
    NSRect expected, work;
    NSSize pixels;
    RSPinAnchorMode mode;
    CGFloat scale;
    NSUInteger epoch;
    double sample[6]; // fixed screen point, source point, projected window origin
} RSPinAnchor;

static NSRect pinProjectedFrame(NSRect old, NSRect next, NSSize pixels, NSPoint point,
        NSRect work, CGFloat scale, NSUInteger epoch, RSPinAnchorMode mode, RSPinAnchor *anchor) {
    NSRect before = imageFrame((NSRect){NSZeroPoint,old.size},pixels);
    NSRect after = imageFrame((NSRect){NSZeroPoint,next.size},pixels);
    BOOL reuse = NSEqualRects(old,anchor->expected) && NSEqualRects(work,anchor->work) &&
        NSEqualSizes(pixels,anchor->pixels) && anchor->mode == mode &&
        anchor->scale == scale && anchor->epoch == epoch;
    if (mode == RSPinTopLeft) point = NSMakePoint(NSMinX(before),NSMaxY(before));
    else if (mode == RSPinCenter) point = NSMakePoint(NSMidX(before),NSMidY(before));
    else {
        // The minimum panel size can add letterboxing around narrow images.
        point.x = clampValue(point.x,NSMinX(before),NSMaxX(before));
        point.y = clampValue(point.y,NSMinY(before),NSMaxY(before));
    }
    if (reuse && mode != RSPinPointer) {
        point = NSMakePoint(anchor->sample[0]-NSMinX(old),anchor->sample[1]-NSMinY(old));
    }
    double geometry[] = {NSMinX(old),NSMinY(old),point.x,point.y,
        NSMinX(before),NSMinY(before),NSWidth(before)/pixels.width,
        NSMinX(after),NSMinY(after),NSWidth(after)/pixels.width};
    if (!rustshot_pin_anchor(geometry,reuse,anchor->sample)) {
        *anchor = (RSPinAnchor){0};
        return next;
    }
    scale = MAX(1,scale);
    CGFloat x = round(anchor->sample[4]*scale)/scale, y = round(anchor->sample[5]*scale)/scale;
    next.origin.x = clampValue(x,NSMinX(work),NSMaxX(work)-NSWidth(next));
    next.origin.y = clampValue(y,NSMinY(work),NSMaxY(work)-NSHeight(next));
    anchor->expected = next;
    anchor->work = work;
    anchor->scale = scale;
    anchor->pixels = pixels;
    anchor->mode = mode;
    anchor->epoch = epoch;
    return next;
}

static BOOL pinValidPreviewRect(NSRect r) {
    return fabs(r.origin.x) <= 1000000 && fabs(r.origin.y) <= 1000000 &&
           r.size.width > 0 && r.size.width <= 1000000 && r.size.height > 0 && r.size.height <= 1000000;
}

static CGFloat pinPreviewOverlap(NSRect image, NSRect work) {
    if (!pinValidPreviewRect(image) || !pinValidPreviewRect(work)) return 0;
    NSRect overlap = NSIntersectionRect(image,work);
    return NSWidth(overlap)*NSHeight(overlap);
}

// Both the GPUI image bounds and the work area are global AppKit points.
// Apply backing scale only to the full-resolution raster's natural size.
static NSRect pinPreviewLayout(NSRect work, const NSRect *image, NSSize natural,
                               NSUInteger index, CGFloat *zoom) {
    if (!pinValidPreviewRect(work) || !pinValidPreviewRect((NSRect){NSZeroPoint,natural}) ||
        (image && !pinPreviewOverlap(*image,work))) return NSZeroRect;
    if (image) {
        CGFloat width = MIN(NSWidth(*image),NSWidth(work));
        CGFloat height = MIN(NSHeight(*image),NSHeight(work));
        *zoom = MIN(5,MIN(width/natural.width,height/natural.height));
        NSPoint center = NSMakePoint(NSMidX(*image),NSMidY(*image));
        return pinFrame(natural,*zoom,center,work,NO);
    }
    CGFloat offset = ((NSInteger)(index % 7)-2)*22;
    *zoom = MIN(1,MIN(.58*NSWidth(work)/natural.width,.58*NSHeight(work)/natural.height));
    return pinFrame(natural,*zoom,NSMakePoint(NSMidX(work)+offset,NSMidY(work)-offset),work,NO);
}

static NSRect dragRect(NSPoint a, NSPoint b) {
    return NSMakeRect(MIN(a.x, b.x), MIN(a.y, b.y), fabs(a.x - b.x), fabs(a.y - b.y));
}

static CGRect pixelRect(NSRect frame, NSSize size, NSRect selection) {
    NSRect r = NSIntersectionRect(frame, selection);
    if (NSIsEmptyRect(r)) return CGRectZero;
    CGFloat x = size.width / NSWidth(frame), y = size.height / NSHeight(frame);
    CGFloat l = floor((NSMinX(r) - NSMinX(frame)) * x);
    CGFloat t = floor((NSMaxY(frame) - NSMaxY(r)) * y);
    CGFloat right = MIN(size.width, ceil((NSMaxX(r) - NSMinX(frame)) * x));
    CGFloat bottom = MIN(size.height, ceil((NSMaxY(frame) - NSMinY(r)) * y));
    return CGRectMake(l, t, right - l, bottom - t);
}

static NSRect tileFrame(NSRect work, NSUInteger index, NSUInteger count) {
    if (!count || index >= count || NSIsEmptyRect(work)) return NSZeroRect;
    NSUInteger cols = MIN(count, MAX(1, (NSUInteger)ceil(sqrt(count * NSWidth(work) / NSHeight(work)))));
    NSUInteger rows = (count + cols - 1) / cols;
    CGFloat w = NSWidth(work) / cols, h = NSHeight(work) / rows;
    NSUInteger row = index / cols, items = MIN(cols, count - row * cols);
    return NSInsetRect(NSMakeRect(NSMidX(work) + (index % cols - items / 2.0) * w,
                                  NSMaxY(work) - (row + 1) * h, w, h), 6, 6);
}

static NSRect batchFrame(NSRect work, NSUInteger index, NSUInteger count, NSSize natural, CGFloat *zoom) {
    NSRect cell = tileFrame(work, index, count);
    if (NSWidth(cell) < 86 || NSHeight(cell) < 44 || natural.width <= 0 || natural.height <= 0)
        return NSZeroRect;
    *zoom = MIN(1, MIN(NSWidth(cell) / natural.width, NSHeight(cell) / natural.height));
    return fittedFrame(natural, *zoom, NSMakePoint(NSMidX(cell), NSMidY(cell)), cell);
}

#import "macos_find_marks.h"

typedef NS_ENUM(NSInteger, RSPinOperation) {
    RSNone, RSCrop, RSPick, RSRight, RSLeft, RSMirrorX, RSMirrorY, RSUndo, RSReadText, RSRedact, RSRedo,
    RSGray, RSInvert, RSLighter, RSDarker, RSMarkHits,
    RSMarkHighlight, RSMarkUnderline = RSMarkHighlight+RSFindUnderline,
    RSMarkWave = RSMarkHighlight+RSFindWave, RSMarkStrike = RSMarkHighlight+RSFindStrike,
    RSResetImage
};
enum { RSPinFindYellow = 0xffd100 };

static BOOL pinMarkOperation(RSPinOperation op) {
    return op >= RSMarkHighlight && op <= RSMarkStrike;
}

// Per-pin override. Zero uses yellow for highlights and red for lines.
static uint32_t pinMarkColor(RSPinOperation op, uint32_t selected) {
    return rsMarkRGB((RSFindInk){op-RSMarkHighlight,selected},0xffd54f);
}

// The separate annotation editor owns its own tool numbers. These are
// unmodified digits on the idle image panel only.
static const RSPinOperation pinImageKeys[] = {
    RSResetImage, RSRight, RSLeft, RSMirrorX, RSMirrorY, RSGray, RSInvert, RSLighter, RSDarker
};
static RSPinOperation pinImageKey(NSString *key) {
    if (key.length != 1) return RSNone;
    unichar c = [key characterAtIndex:0];
    return c >= '0' && c <= '8' ? pinImageKeys[c-'0'] : RSNone;
}
static BOOL pinImageOperation(RSPinOperation op) {
    return (op >= RSRight && op <= RSMirrorY) || (op >= RSGray && op <= RSDarker) || op == RSResetImage;
}

// Keep the ABI in sync with pin_adjustments.rs. Geometry is applied before
// tinting, using the same quarter-turn and flip composition as Windows.
typedef struct {
    uint8_t turns, flipX, flipY, gray, invert;
    int8_t brightness;
} RSPinTuning;
extern RSPinTuning rustshot_pin_tune(RSPinTuning previous, uint8_t digit);
extern bool rustshot_pin_tint(RSPinTuning tuning, uint8_t *rgba, size_t width, size_t height);

static BOOL pinHasTuning(RSPinTuning t) {
    return t.turns || t.flipX || t.flipY || t.gray || t.invert || t.brightness;
}

static RSPinTuning pinTune(RSPinTuning previous, RSPinOperation op) {
    for (uint8_t digit=0;digit<sizeof(pinImageKeys)/sizeof(*pinImageKeys);++digit)
        if (pinImageKeys[digit] == op) return rustshot_pin_tune(previous,digit);
    return previous;
}

static BOOL pinTuneEnabled(RSPinTuning t, RSPinOperation op) {
    if (op == RSResetImage) return pinHasTuning(t);
    if (op == RSLighter) return t.brightness < 100;
    if (op == RSDarker) return t.brightness > -100;
    return YES;
}

typedef NS_ENUM(NSInteger, RSTextOutput) { RSTextCopyImage, RSTextSaveImage, RSTextQuickImage };

static dispatch_queue_t pinDecoder(void) {
    // Pin preparation can also be requested from a GPUI background worker.
    static dispatch_queue_t decoder;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ decoder = dispatch_queue_create("cc.alinko.eaclip.pins", DISPATCH_QUEUE_SERIAL); });
    return decoder;
}

static CGContextRef pinBitmap(size_t w, size_t h, void *pixels) {
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return NULL;
    CGContextRef ctx = CGBitmapContextCreate(pixels, w, h, 8, w * 4, space,
        kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(space);
    return ctx;
}

// Vision and Core Graphics both use bottom-left coordinates. Work at original
// resolution, independent of the pin's zoom and the display backing scale.
static BOOL pinWave(CGContextRef ctx, CGRect rect, CGFloat width, NSUInteger *budget) {
    NSUInteger steps = rsMarkWaveSteps(rect);
    if (steps > *budget) return NO;
    *budget -= steps;
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx,rect);
    CGContextSetLineWidth(ctx,width);
    CGContextSetLineJoin(ctx,kCGLineJoinRound);
    CGContextMoveToPoint(ctx,CGRectGetMinX(rect),CGRectGetMinY(rect)+rsMarkWaveHeight(rect,width,0));
    for (NSUInteger i=1; i<=steps; ++i) {
        CGFloat t = (CGFloat)i/steps;
        CGContextAddLineToPoint(ctx,CGRectGetMinX(rect)+t*rect.size.width,
                                CGRectGetMinY(rect)+rsMarkWaveHeight(rect,width,i));
    }
    CGContextStrokePath(ctx);
    CGContextRestoreGState(ctx);
    return YES;
}

// The source-atop operator leaves alpha unchanged, including transparent
// cutouts. Fill the union of the highlight boxes just once.
static CGImageRef pinTextMark(CGImageRef image, NSArray<NSValue *> *boxes,
                             RSPinOperation op, uint32_t rgb) CF_RETURNS_RETAINED;
static CGImageRef pinTextMark(CGImageRef image, NSArray<NSValue *> *boxes,
                             RSPinOperation op, uint32_t rgb) {
    if (!image || !boxes.count || boxes.count > RSMaxFindBoxes || !pinMarkOperation(op)) return NULL;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    if (!w || !h || w > 32768 || h > 32768 || w > MaxPixels/h) return NULL;
    CGContextRef ctx = pinBitmap(w,h,NULL);
    if (!ctx) return NULL;
    @try {
        CGContextDrawImage(ctx,CGRectMake(0,0,w,h),image);
        CGContextSetBlendMode(ctx,kCGBlendModeSourceAtop);
        CGFloat red = ((rgb>>16)&255)/255., green = ((rgb>>8)&255)/255., blue = (rgb&255)/255.;
        CGContextSetRGBFillColor(ctx,red,green,blue,op == RSMarkHighlight ? .42 : 1);
        CGContextSetRGBStrokeColor(ctx,red,green,blue,1);
        NSUInteger budget = 262144;
        for (NSValue *value in boxes) {
            CGRect r = value.rectValue;
            if (!rsMarkValidBox(r)) return NULL;
            CGRect rect = CGRectIntegral(CGRectMake(r.origin.x*w,r.origin.y*h,r.size.width*w,r.size.height*h));
            CGFloat width = rsMarkWidth(rect);
            if (op == RSMarkWave) {
                if (!pinWave(ctx,rect,width,&budget)) return NULL;
                continue;
            }
            if (op == RSMarkUnderline || op == RSMarkStrike) {
                rect.origin.y += rsMarkLineOffset(rect,width,op == RSMarkStrike);
                rect.size.height = width;
            }
            CGContextAddRect(ctx,rect);
        }
        if (op != RSMarkWave) CGContextFillPath(ctx);
        return CGBitmapContextCreateImage(ctx);
    } @finally { CGContextRelease(ctx); }
}

// Always create independent pixels. A sub-image retaining the source bitmap
// would keep cropped material resident even after its history entry expires.
static CGImageRef renderPin(CGImageRef image, RSPinTuning t, CGRect crop) CF_RETURNS_RETAINED;
static CGImageRef renderPin(CGImageRef image, RSPinTuning t, CGRect crop) {
    if (!image) return NULL;
    CGFloat w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    CGSize size = CGSizeMake(w, h);
    CGAffineTransform matrix;
    if (!CGRectIsEmpty(crop)) {
        if (!CGRectContainsRect(CGRectMake(0,0,w,h),crop) || pinHasTuning(t)) return NULL;
        size = crop.size;
        matrix = CGAffineTransformMakeTranslation(-crop.origin.x,CGRectGetMaxY(crop)-h);
    } else {
        switch (t.turns) {
            case 0: matrix = CGAffineTransformIdentity; break;
            case 1: size = CGSizeMake(h,w); matrix = CGAffineTransformMake(0,-1,1,0,0,w); break;
            case 2: matrix = CGAffineTransformMake(-1,0,0,-1,w,h); break;
            case 3: size = CGSizeMake(h,w); matrix = CGAffineTransformMake(0,1,-1,0,h,0); break;
            default: return NULL;
        }
        if (t.flipX) matrix = CGAffineTransformConcat(matrix,CGAffineTransformMake(-1,0,0,1,size.width,0));
        if (t.flipY) matrix = CGAffineTransformConcat(matrix,CGAffineTransformMake(1,0,0,-1,0,size.height));
    }
    if (!size.width || !size.height || size.width * size.height > MaxPixels) return NULL;
    CGContextRef ctx = pinBitmap(size.width, size.height, NULL);
    if (!ctx) return NULL;
    CGContextSetInterpolationQuality(ctx, kCGInterpolationNone);
    CGContextConcatCTM(ctx, matrix);
    CGContextDrawImage(ctx, CGRectMake(0, 0, w, h), image);
    if (t.gray || t.invert || t.brightness) {
        CGContextFlush(ctx);
        if (!rustshot_pin_tint(t,CGBitmapContextGetData(ctx),size.width,size.height)) {
            CGContextRelease(ctx);
            return NULL;
        }
    }
    CGImageRef result = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    return result;
}

static CGImageRef transformPin(CGImageRef image, RSPinOperation op, CGRect crop) CF_RETURNS_RETAINED;
static CGImageRef transformPin(CGImageRef image, RSPinOperation op, CGRect crop) {
    if (op == RSCrop) return CGRectIsEmpty(crop) ? NULL : renderPin(image,(RSPinTuning){0},crop);
    return pinImageOperation(op) ? renderPin(image,pinTune((RSPinTuning){0},op),CGRectZero) : NULL;
}

static NSString *pinHex(CGImageRef image, size_t x, size_t y) {
    if (!image || x >= CGImageGetWidth(image) || y >= CGImageGetHeight(image)) return nil;
    uint8_t p[4] = {0};
    CGContextRef ctx = pinBitmap(1, 1, p);
    if (!ctx) return nil;
    CGContextSetInterpolationQuality(ctx, kCGInterpolationNone);
    CGContextDrawImage(ctx, CGRectMake(-(CGFloat)x, (CGFloat)y + 1 - CGImageGetHeight(image),
                                        CGImageGetWidth(image), CGImageGetHeight(image)), image);
    CGContextRelease(ctx);
    if (p[3]) for (int i = 0; i < 3; i++)
        p[i] = MIN(255, (255 * p[i] + p[3] / 2) / p[3]);
    return [NSString stringWithFormat:@"#%02X%02X%02X", p[0], p[1], p[2]];
}

@class RSPinPanel, RSSessionPin;
enum { AllPinGroups = -1, MaxClosedPins = 20, MaxClosedBytes = 256 * 1024 * 1024 };
// Main-thread, session-only snapshots. Controls carry IDs, never the pixels,
// text, window, undo history or OCR of a previously closed pin.
@interface RSClosedPins : NSObject
@property(nonatomic,readonly) BOOL restoring, terminating;
@property(nonatomic,readonly) NSUInteger count;
@property(nonatomic,readonly) NSUInteger cost;
@property(nonatomic,readonly) NSUInteger revision;
@property(nonatomic,readonly) NSInteger shortcutID;
- (NSArray<RSSessionPin *> *)entriesForGroup:(NSInteger)group;
- (RSSessionPin *)entryWithID:(NSInteger)recordID;
- (void)remember:(RSPinPanel *)panel;
- (BOOL)consume:(NSInteger)recordID publish:(BOOL (^)(RSSessionPin *))publish;
- (BOOL)forget:(NSInteger)recordID;
- (void)forgetGroup:(NSInteger)group;
- (void)terminate;
@end

@interface RSPinShelf : NSObject <NSWindowDelegate>
@property(nonatomic, strong) NSMutableArray<RSPinPanel *> *pins;
@property(nonatomic, strong) RSClosedPins *recent;
@property(nonatomic, strong) NSPanel *manager;
@property(nonatomic) BOOL managerOpen;
@property(nonatomic, strong) NSSegmentedControl *pages;
@property(nonatomic, strong) NSPopUpButton *closedGroup;
@property(nonatomic, strong) NSPopUpButton *openGroup;
@property(nonatomic, strong) NSButton *groupButton;
@property(nonatomic, strong) NSPanel *locationMarker;
@property(nonatomic, strong) NSButton *clearGroupButton, *latestButton;
@property(nonatomic, strong) NSButton *showButton, *hideButton, *restoreButton, *closeButton;
@property(nonatomic, strong) NSPopUpButton *arrangement;
@property(nonatomic, copy) NSString *managerHint;
@property(nonatomic, strong) NSScrollView *list;
@property(nonatomic, strong) NSTextField *message;
@property(nonatomic) NSUInteger pending;
@property(nonatomic) NSUInteger textImageBudget;
@property(nonatomic) BOOL batchActive;
@property(nonatomic) NSUInteger generation;
@property(nonatomic) NSUInteger latestTicket;
@property(nonatomic) NSUInteger hiddenThrough;
@property(nonatomic) BOOL confirming;
@property(nonatomic) BOOL refreshing;
- (int)queueImage:(NSData *)data allowOther:(BOOL)allowOther;
- (int)queueBatch:(const RSPinImageInput *)images count:(size_t)count;
- (int)addText:(NSString *)text;
- (void)showManager:(id)sender;
- (void)hideAll:(id)sender;
- (void)showAll:(id)sender;
- (void)restoreAll:(id)sender;
- (void)closeAll:(id)sender;
- (void)forgetClosed:(id)sender;
- (void)reopenClosed:(id)sender;
- (void)reopenRecord:(NSButton *)sender;
- (void)forgetRecord:(NSButton *)sender;
- (void)showOpenPins;
- (void)renderList;
- (void)refresh;
- (void)report:(NSString *)message;
- (BOOL)canReplace:(RSPinPanel *)pin cost:(NSUInteger)cost;
- (void)arrange:(NSMenuItem *)sender;
@end

static int reopenClosedPin(RSPinShelf *owner, NSInteger recordID);
static void renderClosedPins(RSPinShelf *owner, NSView *doc, NSInteger group);

// A save panel or text editor can own a pending change even if the original
// pin is closed. Count operations on the AppKit thread through file completion.
static NSUInteger pendingPinEdits;
bool rustshot_macos_pin_busy(void) {
    return NSThread.isMainThread && pendingPinEdits != 0;
}

static RSPinShelf *pinShelf;
static RSPinShelf *shelf(void) {
    // All entry points and AppKit callbacks are confined to the main thread.
    if (!pinShelf) pinShelf = [RSPinShelf new];
    return pinShelf;
}

// The closed-pin and session serializers may inspect only current privacy.
// Moving through history restores the destination's own protection flag.
typedef struct { BOOL current, undo; } RSPinPrivacy;
static RSPinPrivacy pinPrivacyAfter(RSPinPrivacy before, BOOL undo, BOOL redacted) {
    return (RSPinPrivacy){redacted ? NO : (undo ? before.undo : before.current), before.current};
}

enum { MaxPinSteps = 64, MaxPinHistoryBytes = 64 * 1024 * 1024 };

static BOOL pinDocumentFits(RSEPinDocument *document, NSUInteger room) {
    return document.cost && document.cost <= MIN(room,(NSUInteger)RSEPinDocumentLimit);
}

@interface RSPinStep : NSObject
@property(nonatomic,copy) NSData *png;
@property(nonatomic,copy) NSString *text;
@property(nonatomic,strong) RSEPinDocument *document;
@property(nonatomic,copy) NSData *tuningBase;
@property(nonatomic) RSPinTuning tuning;
@property(nonatomic) BOOL privatePixels;
@property(nonatomic,readonly) NSUInteger bytes;
@end
@implementation RSPinStep
- (NSUInteger)bytes { return _png.length + _text.length * 2; }
@end

// Nearest step last on each stack. A PNG is always sufficient for undo.
// Optional immutable documents are charged after all retained PNGs and are
// never visible to recent pins, the clipboard or the session serializers.
@interface RSPinHistory : NSObject
@property(nonatomic,copy) NSArray<RSPinStep *> *past, *future;
@property(nonatomic,strong) RSEPinDocument *document;
@property(nonatomic) NSUInteger documentBytes;
// The last committed, flattened PNG before a run of image adjustments.
// Never exported to the clipboard, closed-pin queue or session snapshots.
@property(nonatomic,copy) NSData *tuningBase;
@property(nonatomic) RSPinTuning tuning;
@property(nonatomic) NSUInteger extraBaseBytes;
@property(nonatomic) RSPinPrivacy privacy;
@property(nonatomic) NSUInteger cost;
@end
@implementation RSPinHistory
@end

static RSPinStep *pinHistoryTarget(RSPinHistory *history, RSPinOperation op) {
    return op == RSUndo ? history.past.lastObject : op == RSRedo ? history.future.lastObject : nil;
}

static RSPinHistory *pinProtectHistory(RSPinHistory *history) {
    if (!history) history = [RSPinHistory new];
    history.privacy = (RSPinPrivacy){YES,YES};
    history.cost -= history.documentBytes + history.extraBaseBytes;
    history.documentBytes = 0;
    history.document = nil;
    history.extraBaseBytes = 0;
    history.tuningBase = nil;
    history.tuning = (RSPinTuning){0};
    // A previously safe crop, or an old redo branch, can contain the same
    // text the user just marked private. Cancelling review cannot clear it.
    for (NSArray *stack in @[history.past ?: @[],history.future ?: @[]]) {
        for (RSPinStep *step in stack) {
            step.privatePixels = YES;
            step.document = nil;
            step.tuningBase = nil;
            step.tuning = (RSPinTuning){0};
        }
    }
    return history;
}

@class RSPinInput, RSPinScan, RSPinTitle;
@interface RSPinPanel : NSPanel
@property(nonatomic, strong) NSImage *picture;
@property(nonatomic, copy) NSData *png;
@property(nonatomic, copy) NSString *text;
@property(nonatomic, copy) NSString *preview;
@property(nonatomic, weak) NSImageView *managerImage;
@property(nonatomic, weak) NSTextField *managerTitle;
@property(nonatomic, weak) NSButton *managerCopy;
@property(nonatomic) NSUInteger cost;
@property(nonatomic) NSSize natural;
@property(nonatomic) CGFloat zoom;
@property(nonatomic) RSPinAnchorMode zoomMode;
@property(nonatomic) RSPinAnchor zoomAnchor;
@property(nonatomic) BOOL compact;
@property(nonatomic) BOOL locked;
@property(nonatomic) NSInteger pinGroup;
@property(nonatomic) BOOL working;
@property(nonatomic) BOOL redacting;
@property(nonatomic,strong) RSPinHistory *history;
// Non-owning, display-only. Never substitute this for picture or png.
@property(nonatomic,weak) RSEPinDocument *comparison;
@property(nonatomic,weak) RSEPinAccess *editingAccess;
@property(nonatomic,readonly) RSPinPrivacy privacy;
@property(nonatomic) BOOL finishingPin;
@property(nonatomic) NSUInteger contentEpoch;
@property(nonatomic) int64_t embeddedAdded;
@property(nonatomic, strong) NSUUID *embeddedKey;
@property(nonatomic) NSUInteger embeddedEpoch, embeddedState;
@property(nonatomic,strong) RSPinInput *input;
@property(nonatomic,strong) RSPinScan *scan;
@property(nonatomic,strong) RSPinTitle *titleUI;
- (void)moveHistory:(RSPinOperation)op;
- (void)transform:(RSPinOperation)op crop:(CGRect)crop;
- (void)setPlainText:(NSString *)text;
- (void)refit;
- (void)copyHex:(NSString *)hex;
- (void)placeAt:(NSPoint)center screen:(NSScreen *)screen zoom:(CGFloat)zoom;
- (void)placeAt:(NSPoint)center screen:(NSScreen *)screen zoom:(CGFloat)zoom anchor:(const NSPoint *)point;
- (void)zoomBy:(CGFloat)ratio;
- (void)zoomBy:(CGFloat)ratio at:(NSPoint)point;
- (NSRect)pinZoomWorkArea;
- (void)choosePinPreset:(NSMenuItem *)item;
- (void)toggleCompact:(id)sender;
- (void)toggleLock:(id)sender;
- (void)setPinThrough:(BOOL)through revealManager:(BOOL)reveal;
- (void)resetZoom:(id)sender;
- (void)saveCopy:(id)sender;
- (void)quickSave:(id)sender;
- (void)copyTextImage:(id)sender;
- (void)saveTextImage:(id)sender;
- (void)quickTextImage:(id)sender;
- (void)editImage:(id)sender;
- (NSString *)beginImageEdit;
- (int)openPinEditor:(CGImageRef)source access:(RSEPinAccess *)access apply:(RSEDocumentApply)apply;
- (void)toggleComparison:(id)sender;
- (void)endComparison;
- (RSEDocumentApply)editorCallback;
- (void)editText:(id)sender;
- (void)beginTextAt:(NSEvent *)event;
- (void)applyText:(id)sender;
- (void)cancelText:(id)sender;
- (void)resumeText;
- (void)detachInput;
- (BOOL)inputKey:(NSEvent *)event;
- (NSRect)editorBounds;
- (void)replaceText:(NSString *)text operation:(RSPinOperation)op;
- (void)recover:(id)sender;
- (void)copyContent:(id)sender;
- (void)duplicatePin:(id)sender;
- (void)toggleVisible:(id)sender;
- (void)concealManagerPreview;
- (void)closePin:(id)sender;
- (void)finishCloseRemembering:(BOOL)remember;
- (NSMenu *)pinMenu;
@end

static void pinAttachDocument(RSPinPanel *pin, RSEPinDocument *document, NSUInteger budget) {
    if (!pin.png || !pin.picture || pin.history || pin.cost > budget ||
        !pinDocumentFits(document,budget-pin.cost)) return;
    RSPinHistory *history = [RSPinHistory new];
    history.document = document;
    history.documentBytes = document.cost;
    pin.cost += document.cost;
    history.cost = pin.cost;
    pin.history = history;
}

// A closed menu must not keep a screenshot or any recognized text alive.
// The exact range matters even if the next selection has the same spelling.
@interface RSPinSelection : NSObject
@property(nonatomic,weak) NSImage *image;
@property(nonatomic,weak) NSData *png;
@property(nonatomic,weak) RSPinReading *reading;
@property(nonatomic) NSRange range;
@property(nonatomic) NSUInteger generation, epoch;
+ (instancetype)sourceForPin:(RSPinPanel *)pin;
- (BOOL)matchesPin:(RSPinPanel *)pin;
@end
@implementation RSPinSelection
+ (instancetype)sourceForPin:(RSPinPanel *)pin {
    RSPinSelection *token = [self new];
    token.image = pin.picture;
    token.png = pin.png;
    token.generation = shelf().generation;
    token.epoch = pin.contentEpoch;
    return token;
}
- (BOOL)matchesPin:(RSPinPanel *)pin {
    return pin && _image && pin.picture == _image && _png && pin.png == _png &&
        _epoch == pin.contentEpoch && _generation == shelf().generation &&
        !pin.comparison && !pin.privacy.current && !pin.redacting && !pin.finishingPin && !pin.locked &&
        !pin.input && !pin.scan && !pin.attachedSheet && pin.visible && !pin.ignoresMouseEvents &&
        !shelf().confirming && !shelf().recent.terminating && [shelf().pins containsObject:pin];
}
@end

@class RSPinDirect, RSPinFind, RSPinLoupe;
@interface RSPinCanvas : NSView
@property(nonatomic, strong) NSTrackingArea *tracking;
@property(nonatomic, strong) RSPinFind *find;
@property(nonatomic) BOOL hovering;
@property(nonatomic) RSPinOperation tool;
@property(nonatomic) NSPoint anchor;
@property(nonatomic) NSPoint pointer;
@property(nonatomic) BOOL draggingCrop;
@property(nonatomic, strong) RSPinLoupe *loupe;
@property(nonatomic, strong) VNRecognizeTextRequest *readingRequest;
@property(nonatomic, strong) RSPinReading *reading;
@property(nonatomic, strong) RSPinDirect *direct;
@property(nonatomic) BOOL temporaryReading, textTracking, draggedText;
@property(nonatomic) NSTimeInterval suppressCloseUntil;
@property(nonatomic,strong) RSPinSelection *selectionMenuToken;
@property(nonatomic) uint32_t textMarkColor;
- (NSArray<NSValue *> *)selectionMarkBoxes;
- (BOOL)hasTextBody;
- (void)selectTool:(RSPinOperation)tool;
- (void)readText:(id)sender;
- (void)openFind:(id)sender;
- (void)finishFindReading:(RSPinReading *)reading;
- (void)detachFind;
- (void)clearTextMode;
- (void)exitReading:(id)sender;
- (NSMenu *)readingMenu;
- (void)discardDirect;
- (void)toggleDirect:(id)sender;
- (NSRect)controlAt:(NSInteger)index;
@end

static NSMenuItem *menuAction(NSMenu *, NSString *, id, SEL);
static BOOL pinCanDuplicate(RSPinPanel *pin);
static int pinDuplicate(RSPinPanel *pin);

#import "macos_pin_direct.h"
#import "macos_pin_find.h"
#import "macos_pin_scan.h"
#import "macos_pin_loupe.h"
#import "macos_pin_title.h"
#import "macos_pin_zoom.h"

// No reload or reconstruction. The editor attaches a document only for
// ordinary, fully contained ink on an independent rectangular crop.
static CGImageRef pinLayerBase(RSPinPanel *pin) {
    RSEPinDocument *doc = pin.history.document;
    if (!pin.picture || !pin.png || pin.text || pin.input || pin.privacy.current || pin.redacting ||
        pin.locked || pin.ignoresMouseEvents || pin.finishingPin || !pin.visible ||
        ![doc isMemberOfClass:RSEPinDocument.class] || !pinDocumentFits(doc,pin.history.documentBytes) ||
        (pin.comparison && pin.comparison != doc)) return NULL;
    CGImageRef image = (__bridge CGImageRef)doc.basePixels;
    if (!image || CGImageGetWidth(image) != pin.picture.size.width ||
        CGImageGetHeight(image) != pin.picture.size.height) return NULL;
    return image;
}

static CGImageRef pinComparisonBase(RSPinPanel *pin) {
    return pin.compact ? NULL : pinLayerBase(pin);
}

static BOOL pinCanCompare(RSPinPanel *pin) {
    RSPinCanvas *view = (RSPinCanvas *)pin.contentView;
    return pinComparisonBase(pin) && !pin.working && !pin.editingAccess && !pin.attachedSheet &&
        !pin.scan && !view.find && !view.readingRequest && !view.textTracking && !view.reading.reviewing &&
        (view.tool == RSNone || (view.tool == RSReadText && view.temporaryReading)) &&
        !shelf().confirming && !shelf().recent.terminating && !shelf().recent.restoring &&
        [shelf().pins containsObject:pin];
}

static void pinDispatchEdit(dispatch_queue_t queue, dispatch_block_t block) {
#ifdef RUSTSHOT_SMOKE
    // Run the same decode/commit path in the main-thread responder fixture.
    if (pinDirectFixture) { block(); return; }
#endif
    dispatch_async(queue,block);
}

static NSDictionary *textStyle(CGFloat size) {
    return @{
        NSFontAttributeName: [NSFont systemFontOfSize:size],
        NSForegroundColorAttributeName: NSColor.labelColor
    };
}

@implementation RSPinCanvas
@synthesize tool = _tool;
- (void)setTool:(RSPinOperation)tool {
    if (_tool == tool) return;
    _tool = tool;
    if ([self.window isKindOfClass:RSPinPanel.class]) [((RSPinPanel *)self.window).titleUI sync];
}
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)acceptsFirstResponder { return self.window.canBecomeKeyWindow; }
- (BOOL)needsPanelToBecomeKey { return self.acceptsFirstResponder; }
- (RSPinReading *)readyText {
    return self.direct.result && pinDirectCurrent(self,self.direct) ? self.direct.result : nil;
}
- (void)detachFind {
    RSPinFind *panel = self.find;
    if (!panel) return;
    self.find = nil;
    panel.canvas = nil;
    panel.delegate = nil;
    panel.field.delegate = nil;
    [panel.field abortEditing];
    panel.field.stringValue = @"";
    panel.hits = nil;
    panel.query = nil;
    [panel.parentWindow removeChildWindow:panel];
    [panel orderOut:nil];
    // Keep the panel alive until AppKit finishes dispatching the button
    // action, field editor command or windowShouldClose: callback.
    dispatch_async(dispatch_get_main_queue(), ^{ [panel close]; });
    self.needsDisplay = YES;
}
- (void)openFind:(id)sender {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (!pin.picture || !pin.png || pin.comparison || pin.input || pin.working || pin.finishingPin || pin.redacting ||
        pin.privacy.current || !pin.visible || pin.ignoresMouseEvents || pin.attachedSheet ||
        self.reading.reviewing || self.textTracking || (self.tool && self.tool != RSReadText) ||
        shelf().confirming || shelf().recent.terminating || ![shelf().pins containsObject:pin]) return;
    if ([sender isKindOfClass:NSMenuItem.class] &&
        ![[(NSMenuItem *)sender representedObject] isEqual:@(pin.contentEpoch)]) return;
    if (self.find) {
        if (self.find.current) [self.find focus];
        else [self selectTool:RSNone];
        return;
    }
    BOOL reading = self.tool == RSReadText;
    BOOL temporary = self.temporaryReading;
    self.selectionMenuToken = nil;
    // Join an outstanding speculative Vision request. A completed ticket
    // without text is also final; E remains the explicit retry.
    if (!reading && pinDirectCurrent(self,self.direct) && !self.direct.result) {
        self.tool = RSReadText;
    } else if (!reading || self.temporaryReading) {
        [self readText:nil];
        if (self.tool != RSReadText || self.temporaryReading) return;
    }
    RSPinFind *panel = [[RSPinFind alloc] initForCanvas:self];
    if (!panel) { if (!reading) [self exitReading:nil]; return; }
    self.find = panel;
    panel.leaveReading = reading;
    panel.restoreTemporary = temporary;
    [panel updateQuery];
    [panel focus];
}
- (void)finishFindReading:(RSPinReading *)reading {
    self.reading = reading;
    self.find.reading = reading;
    self.find.waiting = NO;
    [self.find updateQuery];
}
- (void)addFindToMenu:(NSMenu *)menu {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    NSMenuItem *item = menuAction(menu,label(@"在贴图中查找…  ⌘F",@"Find in Pin…  ⌘F"),self,@selector(openFind:));
    item.representedObject = @(pin.contentEpoch);
    item.enabled = !pin.working && !pin.redacting && !pin.privacy.current && !self.reading.reviewing &&
        (self.tool == RSNone || self.tool == RSReadText);
    item.toolTip = label(@"在本机识别文字，按回车查找下一处，按 ⇧回车查找上一处。",
        @"Search text recognized on this Mac. Return finds the next match, Shift-Return the previous.");
}
- (void)discardDirect {
    if (self.find) {
        [self detachFind];
        if (!self.reading && !self.readingRequest) self.tool = RSNone;
    }
    self.direct.cancelled = YES;
    [self.direct.request cancel];
    self.direct = nil;
    if (self.temporaryReading) {
        self.selectionMenuToken = nil;
        self.temporaryReading = self.textTracking = NO;
        self.reading = nil;
        self.tool = RSNone;
        self.needsDisplay = YES;
    }
    if (!self.tool) {
        self.window.acceptsMouseMovedEvents = NO;
        [self.window invalidateCursorRectsForView:self];
    }
}
- (void)toggleDirect:(id)sender {
    if (((RSPinPanel *)self.window).comparison) return;
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) return;
#endif
    BOOL enabled = !pinDirectEnabled();
    [NSUserDefaults.standardUserDefaults setBool:enabled forKey:pinDirectKey];
    for (RSPinPanel *pin in shelf().pins.copy) {
        RSPinCanvas *canvas = (RSPinCanvas *)pin.contentView;
        if (!enabled) [canvas discardDirect];
        canvas.needsDisplay = YES;
    }
    if (enabled) pinScheduleDirect();
}
- (void)clearTextMode {
    [self detachFind];
    self.selectionMenuToken = nil;
    [self.reading clearSelection];
    self.textTracking = self.temporaryReading = NO;
    self.reading = nil;
    self.tool = RSNone;
    self.window.acceptsMouseMovedEvents = self.readyText != nil;
    [self.window invalidateCursorRectsForView:self];
    self.needsDisplay = YES;
}
- (void)beginTextGesture:(NSPoint)p clicks:(NSInteger)clicks temporary:(BOOL)temporary {
    self.selectionMenuToken = nil;
    RSPinPanel *pin = (RSPinPanel *)self.window;
    RSPinReading *reading = temporary ? self.readyText : self.reading;
    NSRect frame = imageFrame(self.bounds,pin.picture.size);
    BOOL began = [reading beginSelectionAt:p frame:frame clicks:clicks];
    if (temporary && !began) return;
    self.anchor = self.pointer = p;
    self.textTracking = began;
    self.draggedText = NO;
    self.reading = reading;
    self.temporaryReading = temporary;
    self.tool = RSReadText;
    [self.window invalidateCursorRectsForView:self];
    self.needsDisplay = YES;
}
- (void)continueTextGesture:(NSEvent *)event release:(BOOL)release {
    if (!self.textTracking) return;
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (self.temporaryReading && self.readyText != self.reading) { [self discardDirect]; return; }
    self.pointer = [self convertPoint:event.locationInWindow fromView:nil];
    if (hypot(self.pointer.x-self.anchor.x,self.pointer.y-self.anchor.y) >= 2) self.draggedText = YES;
    if (self.draggedText)
        [self.reading extendTo:self.pointer frame:imageFrame(self.bounds,pin.picture.size)];
    if (release) {
        if (self.draggedText) self.suppressCloseUntil = event.timestamp + NSEvent.doubleClickInterval;
        self.textTracking = NO;
        [self.reading endSelectionDrag];
        if (self.temporaryReading && !self.reading.selectedText.length) [self clearTextMode];
    }
    self.needsDisplay = YES;
}
- (BOOL)overControl:(NSPoint)p {
    if (self.tool || !self.hovering) return NO;
    for (NSUInteger i=0; i<3; i++) if (NSPointInRect(p,[self controlAt:i])) return YES;
    return NO;
}
- (BOOL)directHit:(NSPoint)p modifiers:(NSEventModifierFlags)flags {
    if (self.tool || shelf().confirming || (flags & (NSEventModifierFlagOption|NSEventModifierFlagControl)) ||
        [self overControl:p]) return NO;
    RSPinPanel *pin = (RSPinPanel *)self.window;
    return pin.picture && [self.readyText hasTextAt:p frame:imageFrame(self.bounds,pin.picture.size)];
}
- (void)selectTool:(RSPinOperation)tool {
    if (tool != RSNone && ((RSPinPanel *)self.window).comparison) return;
    if (tool == RSPick && !pinCanPick((RSPinPanel *)self.window)) return;
    [self.loupe clear];
    self.loupe = nil;
    [((RSPinPanel *)self.window).scan cancel];
    BOOL leavingReview = self.reading.reviewing;
    self.selectionMenuToken = nil;
    [self discardDirect];
    self.textTracking = NO;
    [self.readingRequest cancel];
    self.readingRequest = nil;
    self.reading = nil;
    self.tool = tool;
    self.draggingCrop = NO;
    if (tool == RSPick) {
        self.loupe = [[RSPinLoupe alloc] initForCanvas:self];
        [self.window makeKeyWindow];
        [self.window makeFirstResponder:self];
        [self.loupe refresh];
    }
    self.window.acceptsMouseMovedEvents = tool == RSPick || tool == RSReadText;
    if (leavingReview) [shelf() refresh];
    [self.window invalidateCursorRectsForView:self];
    self.needsDisplay = YES;
}
- (void)readText:(id)sender {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (!pin.picture || pin.comparison || pin.working || !pin.visible || pin.ignoresMouseEvents ||
        (self.tool && !self.temporaryReading) || shelf().confirming || ![shelf().pins containsObject:pin]) return;
    RSPinReading *ready = self.readyText;
    if (ready) {
        self.temporaryReading = self.textTracking = NO;
        [ready endSelectionDrag];
        self.reading = ready;
        self.tool = RSReadText;
        [pin makeKeyWindow];
        [pin makeFirstResponder:self];
        [pin invalidateCursorRectsForView:self];
        self.needsDisplay = YES;
        return;
    }
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) return;
#endif
    if (shelf().batchActive || shelf().pending >= MaxPending) {
        [shelf() report:label(@"图片处理中，请稍后重试。", @"Images are busy. Try again shortly.")];
        return;
    }
    CGImageRef image = [pin.picture CGImageForProposedRect:NULL context:nil hints:nil];
    if (!image) return;
    id pixels = CFBridgingRelease(CGImageRetain(image));
    VNRecognizeTextRequest *request = pinReadRequest();
    __weak NSImage *source = pin.picture;
    [self selectTool:RSReadText];
    self.readingRequest = request;
    [pin makeKeyWindow];
    [pin makeFirstResponder:self];
    __weak RSPinCanvas *owner = self;
    shelf().pending++;
    ++pendingPinEdits;
    dispatch_async(pinDecoder(), ^{
        @autoreleasepool {
            RSPinReading *result = nil;
            @try { result = rsPinRead((__bridge CGImageRef)pixels,request); }
            @catch (NSException *exception) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                shelf().pending--;
                --pendingPinEdits;
                RSPinCanvas *canvas = owner;
                // Cancellation, hiding, closing, recovery and image changes
                // retire the original request, even if E was pressed again.
                if (!canvas || canvas.readingRequest != request) return;
                canvas.readingRequest = nil;
                RSPinPanel *current = (RSPinPanel *)canvas.window;
                if (!current.visible || ![shelf().pins containsObject:current] || !source ||
                    current.picture != source || current.working || canvas.tool != RSReadText) {
                    [canvas selectTool:RSNone];
                    return;
                }
                if (!result) {
                    [canvas selectTool:RSNone];
                    [shelf() report:label(@"无法识别文字，请尝试更小、清晰的图片。",
                                          @"Could not read text. Try a smaller, clearer image.")];
                    return;
                }
                canvas.reading = result;
                if (canvas.find) [canvas finishFindReading:result];
                if (pinDirectAllowed(current)) {
                    canvas.direct = pinDirectTicket(current);
                    canvas.direct.result = result;
                }
                canvas.needsDisplay = YES;
            });
        }
    });
}
- (void)selectReading:(id)sender {
    if (!self.reading) return;
    if (self.find) [self detachFind];
    self.selectionMenuToken = nil;
    self.textTracking = NO;
    [self.reading selectAll];
    self.needsDisplay = YES;
}
- (void)reviewPrivate:(id)sender {
    if (((RSPinPanel *)self.window).scan) return;
    if ([sender isKindOfClass:NSMenuItem.class] && (!self.selectionMenuToken ||
        [(NSMenuItem *)sender representedObject] != self.selectionMenuToken)) return;
    if (((RSPinPanel *)self.window).locked || (self.temporaryReading && self.readyText != self.reading)) return;
    [self detachFind];
    [self.reading beginReview];
    if (self.reading.reviewing) {
        self.textTracking = self.temporaryReading = NO;
        self.selectionMenuToken = nil;
        [self discardDirect];
        // Hiding or dismissing the tool can clear its preview without applying
        // masks. Keep those pixels out of recovery even after such a dismissal.
        RSPinPanel *pin = (RSPinPanel *)self.window;
        ++pin.contentEpoch;
        pin.editingAccess.revoked = YES;
        pin.cost -= pin.history.documentBytes + pin.history.extraBaseBytes;
        pin.history = pinProtectHistory(pin.history);
        [pin concealManagerPreview];
        [shelf() refresh];
    }
    [self.window invalidateCursorRectsForView:self];
    self.needsDisplay = YES;
}
- (void)applyPrivate:(id)sender {
    if (self.reading.reviewing && self.reading.checkedCount)
        [(RSPinPanel *)self.window transform:RSRedact crop:CGRectZero];
}
- (void)togglePrivate:(NSMenuItem *)item {
    if (item.representedObject != self.reading) return;
    [self.reading toggleAt:item.tag];
    self.needsDisplay = YES;
}
- (void)exitReading:(id)sender {
    if (self.find) { [self.find dismiss]; return; }
    if (self.reading.reviewing) {
        [self.reading endReview];
        [shelf() refresh];
        [self.window invalidateCursorRectsForView:self];
        self.needsDisplay = YES;
    } else if (self.reading && self.readyText == self.reading) [self clearTextMode];
    else [self selectTool:RSNone];
}
- (void)cancelOperation:(id)sender {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (pin.titleUI.field) { [pin.titleUI finish:NO]; return; }
    if (pin.comparison) { [pin endComparison]; return; }
    if (pin.scan) { [pin.scan cancel]; return; }
    if (pin.input) { [pin cancelText:sender]; return; }
    if (self.tool == RSReadText) [self exitReading:sender];
    else if (self.tool) [self selectTool:RSNone];
    else {
        if (pin.keyWindow && !pin.working && !pin.locked && !shelf().confirming) [pin closePin:sender];
    }
}
- (void)copyParagraphs:(id)sender {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if ([sender isKindOfClass:NSMenuItem.class] && (!self.selectionMenuToken ||
        [(NSMenuItem *)sender representedObject] != self.selectionMenuToken)) return;
    if (self.find || self.tool != RSReadText || self.reading.reviewing || pin.working ||
        !pin.picture || !pin.visible || pin.finishingPin || pin.ignoresMouseEvents ||
        shelf().confirming || ![shelf().pins containsObject:pin] ||
        (self.temporaryReading && self.readyText != self.reading)) return;
    self.selectionMenuToken = nil;
    NSString *text = self.reading.selectedParagraphs;
    if (text.length) [pin copyHex:text];
}
- (void)useSelection:(NSMenuItem *)item {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (!self.selectionMenuToken || item.representedObject != self.selectionMenuToken ||
        self.tool != RSReadText || self.reading.reviewing || pin.working || !pin.visible ||
        pin.finishingPin || pin.ignoresMouseEvents || shelf().confirming || ![shelf().pins containsObject:pin] ||
        (self.temporaryReading && self.readyText != self.reading)) return;
    self.selectionMenuToken = nil;
    NSString *text = self.reading.selectedText;
    if (!text.length) return;
    if (!item.tag) { [pin copyContent:self]; return; }
    // Explicitly create a separate, editable text pin. A cancelled redaction
    // or private history entry must never seed a recoverable snapshot.
    if (pin.privacy.current) return;
    if ([shelf() addText:text] != PinOK) {
        [shelf() report:label(@"无法新建文字贴图，请检查贴图数量。",@"Cannot create a text pin. Check the pin limit.")];
        return;
    }
    RSPinPanel *created = shelf().pins.lastObject;
    if (created != pin && [created.text isEqual:text]) [created editText:self];
}
- (NSArray<NSValue *> *)selectionMarkBoxes {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    RSPinSelection *ticket = self.selectionMenuToken;
    if (![ticket matchesPin:pin] || pin.contentView != self || pin.working ||
        self.tool != RSReadText || self.find || self.readingRequest || self.textTracking ||
        !self.reading || self.reading.reviewing || self.reading != ticket.reading ||
        !NSEqualRanges(self.reading.selectionRange,ticket.range) ||
        (self.temporaryReading && self.readyText != self.reading)) return nil;
    return [self.reading selectionBoxes];
}
- (void)markSelection:(NSMenuItem *)item {
    if (!self.selectionMenuToken || item.representedObject != self.selectionMenuToken ||
        !pinMarkOperation(item.tag)) return;
    [(RSPinPanel *)self.window transform:item.tag crop:CGRectZero];
}
- (void)chooseMarkColor:(NSMenuItem *)item {
    if (item.representedObject != self.selectionMenuToken || item.tag < 0 ||
        item.tag >= RSMarkColorCount ||
        !self.selectionMarkBoxes.count) return;
    // Like Windows, keep this choice on the pin. Changing it doesn't touch
    // pixels or history. A fresh menu must confirm which mark to apply.
    self.textMarkColor = rsMarkColors[item.tag];
    self.selectionMenuToken = nil;
}
- (void)addSelectionMarks:(NSMenu *)menu {
    if (!self.selectionMenuToken.range.length) return;
    BOOL ready = self.selectionMarkBoxes.count != 0;
    [menu addItem:NSMenuItem.separatorItem];
    NSArray *names = rsMarkNames(label);
    for (NSUInteger i=0; i<names.count; ++i) {
        NSMenuItem *item = menuAction(menu,names[i],self,@selector(markSelection:));
        item.tag = RSMarkHighlight+i;
        item.image = rsMarkSwatch(pinMarkColor(item.tag,self.textMarkColor));
        item.representedObject = self.selectionMenuToken;
        item.enabled = ready;
        item.toolTip = ready ? label(@"只标记当前选区，可用 ⌘Z 撤销。",@"Mark this selection only. Undo with ⌘Z.") :
            label(@"请解锁贴图并选中可完整定位的文字。",@"Unlock the pin and select complete text boxes.");
    }
    NSMenuItem *color = menuAction(menu,label(@"下次标记颜色",@"Next Mark Color"),nil,NULL);
    color.enabled = ready;
    NSMenu *palette = [[NSMenu alloc] initWithTitle:color.title];
    palette.autoenablesItems = NO;
    NSArray *colors = rsMarkColorNames(label);
    for (NSUInteger i=0; i<colors.count; ++i) {
        NSMenuItem *item = menuAction(palette,colors[i],self,@selector(chooseMarkColor:));
        item.tag = i;
        if (i) item.image = rsMarkSwatch(rsMarkColors[i]);
        item.enabled = ready;
        item.representedObject = self.selectionMenuToken;
        item.state = self.textMarkColor == rsMarkColors[i] ? NSControlStateValueOn : NSControlStateValueOff;
    }
    color.submenu = palette;
    [menu addItem:NSMenuItem.separatorItem];
}
- (NSMenu *)readingMenu {
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@""];
    menu.autoenablesItems = NO;
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (self.find) {
        [self addFindToMenu:menu];
        menuAction(menu,label(@"关闭查找  Esc",@"Close Find  Esc"),self.find,@selector(cancelOperation:));
        return menu;
    }
    if (self.reading.reviewing) {
        menuAction(menu,label(@"请复核选区，识别可能遗漏", @"Check every area. Detection may miss details."),
                   nil,NULL).enabled = NO;
        NSMenuItem *choose = menuAction(menu,label(@"选择遮挡项目", @"Choose Matches"),nil,NULL);
        NSMenu *matches = [[NSMenu alloc] initWithTitle:choose.title];
        matches.autoenablesItems = NO;
        for (NSUInteger i=0; i<self.reading.matchCount; i++) {
            NSUInteger kind = [self.reading kindAt:i];
            NSString *type = kind == 1 ? label(@"邮箱", @"Email") : kind == 2 ?
                label(@"电话", @"Phone") : label(@"身份证号", @"ID number");
            NSString *title = [NSString stringWithFormat:@"%lu  %@",(unsigned long)i+1,type];
            NSMenuItem *entry = menuAction(matches,title,self,@selector(togglePrivate:));
            entry.tag = i;
            entry.representedObject = self.reading;
            entry.state = [self.reading isChecked:i] ? NSControlStateValueOn : NSControlStateValueOff;
        }
        choose.submenu = matches;
        menuAction(menu,label(@"选中全部候选  ⌘A", @"Select All Matches  ⌘A"),self,@selector(selectReading:));
        menuAction(menu,label(@"确认实心遮挡  ↩", @"Apply Solid Redaction  ↩"),self,
                   @selector(applyPrivate:)).enabled = self.reading.checkedCount && !pin.locked;
        menuAction(menu,label(@"取消打码预览  Esc", @"Cancel Preview  Esc"),self,@selector(exitReading:));
        return menu;
    }
    RSPinSelection *token = [RSPinSelection sourceForPin:pin];
    token.reading = self.reading;
    token.range = self.reading ? self.reading.selectionRange : NSMakeRange(0,0);
    self.selectionMenuToken = token;
    NSMenuItem *copy = menuAction(menu,label(@"复制所选文字  ⌘C", @"Copy Selected Text  ⌘C"),self,
                                  @selector(useSelection:));
    copy.tag = 0;
    copy.representedObject = self.selectionMenuToken;
    copy.enabled = self.reading.selectedText.length > 0;
    copy.toolTip = label(@"保留识别时的换行",@"Keep the original line breaks");
    NSMenuItem *paragraph = menuAction(menu,label(@"段落复制  ⌥⌘C",@"Join Lines  ⌥⌘C"),self,
                                       @selector(copyParagraphs:));
    paragraph.representedObject = self.selectionMenuToken;
    paragraph.enabled = copy.enabled;
    paragraph.toolTip = label(@"仅合并所选文字中同一段的折行",@"Join wrapped lines within selected paragraphs");
    NSMenuItem *edit = menuAction(menu,label(@"将选区贴为文字并编辑…",@"Edit Selection in a New Text Pin…"),
                                  self,@selector(useSelection:));
    edit.tag = 1;
    edit.representedObject = self.selectionMenuToken;
    edit.enabled = copy.enabled && !pin.privacy.current;
    [self addSelectionMarks:menu];
    menuAction(menu,label(@"全选文字  ⌘A", @"Select All Text  ⌘A"),self,
               @selector(selectReading:)).enabled = self.reading != nil;
    [self addFindToMenu:menu];
    pinScanMenu(pin,menu);
    if (self.reading) {
        [menu addItem:NSMenuItem.separatorItem];
        menuAction(menu,label(@"电话、邮箱、身份证号 · 请复核可能的遗漏",
                              @"Phone, email and ID · Check for missed details"),nil,NULL).enabled = NO;
        NSString *title = self.reading.canReview ?
            label(@"隐私信息打码…", @"Review Private Information…") :
            label(@"暂无可定位的隐私候选", @"No Reliable Matches");
        NSMenuItem *review = menuAction(menu,title,self,@selector(reviewPrivate:));
        review.representedObject = self.selectionMenuToken;
        review.enabled = self.reading.canReview && !pin.locked;
    }
    [menu addItem:NSMenuItem.separatorItem];
    menuAction(menu,self.temporaryReading ? label(@"取消选择  Esc", @"Clear Selection  Esc") :
               label(@"退出选字  Esc", @"Exit Text Selection  Esc"),self,@selector(exitReading:));
    return menu;
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (pin.titleUI.field) return [pin.titleUI key:event] || [super performKeyEquivalent:event];
    if (pin.input) return [pin inputKey:event] || [super performKeyEquivalent:event];
    NSEventModifierFlags flags = event.modifierFlags & (NSEventModifierFlagCommand |
        NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift);
    if ([pin isKeyWindow] && (flags & NSEventModifierFlagCommand) && !pin.finishingPin) {
        NSString *key = event.charactersIgnoringModifiers.lowercaseString;
        BOOL plain = flags == NSEventModifierFlagCommand;
        if (self.tool == RSPick && plain && [key isEqual:@"c"]) {
            if (!event.isARepeat) [self.loupe copyColor];
            return YES;
        }
        if (plain && pin.picture && [key isEqual:@"f"]) {
            if (!event.isARepeat) [self openFind:self];
            return YES;
        }
        if (self.find && [key isEqual:@"g"] && (flags & ~NSEventModifierFlagShift) == NSEventModifierFlagCommand) {
            [self.find step:!plain];
            return YES;
        }
        if (plain && self.tool == RSReadText && [key isEqual:@"a"]) { [self selectReading:self]; return YES; }
        if (self.tool == RSReadText && flags == (NSEventModifierFlagCommand|NSEventModifierFlagOption) &&
            ([key isEqual:@"c"] || event.keyCode == 8)) {
            if (!event.isARepeat) [self copyParagraphs:self];
            return YES;
        }
        if (plain && [key isEqual:@"c"]) { if (!event.isARepeat) [pin copyContent:self]; return YES; }
        if (self.tool || pin.working || shelf().confirming) return [super performKeyEquivalent:event];
        if (plain && [key isEqual:@"d"] && pinCanDuplicate(pin)) {
            if (!event.isARepeat) [pin duplicatePin:self];
            return YES;
        }
        if (pin.text && !pin.picture && flags == (NSEventModifierFlagCommand|NSEventModifierFlagShift) &&
            [key isEqual:@"c"]) {
            if (!event.isARepeat) [pin copyTextImage:self];
            return YES;
        }
        if (plain && [key isEqual:@"s"]) { if (!event.isARepeat) [pin saveCopy:self]; return YES; }
        if ((pin.picture || pin.text) && flags == (NSEventModifierFlagCommand|NSEventModifierFlagControl) && [key isEqual:@"s"]) {
            if (!event.isARepeat) {
                if (pin.picture) [pin quickSave:self];
                else [pin quickTextImage:self];
            }
            return YES;
        }
        BOOL shifted = flags == (NSEventModifierFlagCommand|NSEventModifierFlagShift);
        if ((plain || shifted) && [key isEqual:@"z"]) {
            if (!event.isARepeat && !pin.locked && !pin.comparison) [pin moveHistory:shifted ? RSRedo : RSUndo];
            return YES;
        }
        if (plain && [key isEqual:@"0"]) { [pin resetZoom:self]; return YES; }
        if (plain && [key isEqual:@"-"]) { [pin zoomBy:1/1.2]; return YES; }
        if ((plain && [key isEqual:@"="]) || ((plain || shifted) && [key isEqual:@"+"])) {
            [pin zoomBy:1.2]; return YES;
        }
    }
    return [super performKeyEquivalent:event];
}
- (void)flagsChanged:(NSEvent *)event {
    if (self.tool == RSPick) [self.loupe observeShift:event.modifierFlags];
    else [super flagsChanged:event];
}
- (void)keyDown:(NSEvent *)event {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (pin.input || pin.titleUI.field) { [super keyDown:event]; return; }
    NSEventModifierFlags keys = event.modifierFlags & (NSEventModifierFlagCommand |
        NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift);
    if (self.tool == RSPick && pin.keyWindow && !(keys & ~NSEventModifierFlagShift)) {
        NSString *key = event.charactersIgnoringModifiers.lowercaseString;
        if (!event.isARepeat) {
            if (event.keyCode == 53) [self selectTool:RSNone];
            else if ([key isEqual:@"p"]) [self.loupe toggleCoordinates];
            else if ([key isEqual:@"c"]) [self.loupe copyColor];
        }
        return;
    }
    if (pin.keyWindow && !keys && !pin.finishingPin) {
        if (!self.tool && event.keyCode == 120) { // F2
            if (!event.isARepeat) [pinTitles(pin) begin];
            return;
        }
        if (event.keyCode == 53) { if (!event.isARepeat) [self cancelOperation:self]; return; }
        if (!self.tool && [event.charactersIgnoringModifiers.lowercaseString isEqual:@"f"]) {
            if (!event.isARepeat) pinApplyPreset(pin,0,nil);
            return;
        }
        if (pin.picture && [event.charactersIgnoringModifiers.lowercaseString isEqual:@"h"]) {
            if (!event.isARepeat) [pin toggleComparison:self];
            return;
        }
        RSPinOperation imageKey = pinImageKey(event.charactersIgnoringModifiers);
        if (imageKey && pin.picture) {
            if ((!event.isARepeat || imageKey == RSLighter || imageKey == RSDarker) &&
                !pin.comparison && !pin.privacy.current && pin.png && !self.tool && !self.find && !self.readingRequest &&
                !pin.locked && !pin.working && !pin.redacting && !pin.scan && !pin.attachedSheet &&
                pin.visible && !pin.ignoresMouseEvents && !shelf().confirming &&
                !shelf().recent.terminating && !shelf().recent.restoring &&
                [shelf().pins containsObject:pin])
                [pin transform:imageKey crop:CGRectZero];
            return;
        }
        if (!self.tool && !pin.working && !shelf().confirming) {
            if (event.keyCode == 48) { if (!event.isARepeat) [pin toggleCompact:self]; return; }
            if ([event.charactersIgnoringModifiers.lowercaseString isEqual:@"l"]) {
                if (!event.isARepeat) [pin toggleLock:self];
                return;
            }
            if (event.keyCode == 49) {
                if (!event.isARepeat && !pin.locked && !pin.comparison) {
                    if (pin.picture) [pin editImage:self];
                    else [pin editText:self];
                }
                return;
            }
        }
    }
    if (self.tool == RSReadText) {
        if (self.temporaryReading && !keys && !event.isARepeat &&
            [event.charactersIgnoringModifiers.lowercaseString isEqual:@"e"]) {
            [self readText:self];
            return;
        }
        if (event.keyCode == 53) { [self exitReading:self]; return; }
        if (event.keyCode == 36 || event.keyCode == 76) { [self applyPrivate:self]; return; }
    } else if (!self.tool && !(event.modifierFlags & (NSEventModifierFlagCommand |
        NSEventModifierFlagControl | NSEventModifierFlagOption)) &&
        [event.charactersIgnoringModifiers.lowercaseString isEqualToString:@"e"]) {
        [self readText:self];
        return;
    }
    [super keyDown:event];
}
- (void)resetCursorRects {
    [super resetCursorRects];
    if (self.tool) [self addCursorRect:self.bounds cursor:
        self.tool == RSReadText && !self.reading.reviewing ? NSCursor.IBeamCursor : NSCursor.crosshairCursor];
    else if ([self hasTextBody]) [self addCursorRect:NSInsetRect(self.bounds,7,7) cursor:NSCursor.IBeamCursor];
}
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (self.tracking) [self removeTrackingArea:self.tracking];
    self.tracking = [[NSTrackingArea alloc] initWithRect:NSZeroRect
        options:NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved | NSTrackingActiveAlways | NSTrackingInVisibleRect
        owner:self userInfo:nil];
    [self addTrackingArea:self.tracking];
}
- (void)mouseEntered:(NSEvent *)event {
    self.hovering = YES;
    if (self.tool == RSPick) [self.loupe refresh];
    self.needsDisplay = YES;
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (!self.direct && !self.tool && pin.picture && !pin.comparison) pinScheduleDirect();
}
- (void)mouseExited:(NSEvent *)event {
    [self.loupe clear];
    if (!self.tool && self.direct.result && NSCursor.currentCursor == NSCursor.IBeamCursor)
        [NSCursor.arrowCursor set];
    self.hovering = NO;
    self.needsDisplay = YES;
}
- (NSRect)controlAt:(NSInteger)index {
    return NSMakeRect(NSMaxX(self.bounds) - 28 - 26 * index, NSMaxY(self.bounds) - 28, 23, 23);
}
- (BOOL)hasTextBody {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    return pin.text && !pin.locked && !pin.working && !pin.compact && !pin.ignoresMouseEvents;
}
- (void)drawRect:(NSRect)dirtyRect {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (!pin) return;
    NSRect rect = self.bounds;
    CGImageRef base = pin.comparison ? pinComparisonBase(pin) : NULL;
    NSBezierPath *edge = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(rect, 0.5, 0.5)
                                                         xRadius:5 yRadius:5];
    [edge addClip];
    [NSColor.textBackgroundColor setFill];
    [edge fill];
    if (pin.input) {
        [NSColor.controlAccentColor setStroke];
        [edge stroke];
        return;
    }
    if (pin.redacting) {
        // Never flash the original text between confirmation and PNG commit.
        [NSColor.blackColor setFill];
        [edge fill];
    } else if (pin.picture) {
        NSRect frame = imageFrame(rect,pin.picture.size);
        if (base) CGContextDrawImage(NSGraphicsContext.currentContext.CGContext,frame,base);
        else [pin.picture drawInRect:frame];
        if (!pin.comparison && !self.direct && !self.tool && !pin.working && !pin.compact) pinScheduleDirect();
    } else {
        CGFloat scale = MIN(rect.size.width / pin.natural.width, rect.size.height / pin.natural.height);
        [pin.preview drawWithRect:NSInsetRect(rect, 14 * scale, 12 * scale)
            options:NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingTruncatesLastVisibleLine
            attributes:textStyle(16 * scale) context:nil];
    }
    [NSColor.separatorColor setStroke];
    [edge stroke];
    if (pin.titleUI.field) return;
    if (self.tool || pin.working) {
        NSString *hint = label(@"处理中…", @"Working…");
        if (pin.scan) {
            hint = label(@"本机识别中 · Esc 取消", @"Reading locally · Esc cancels");
        } else if (self.tool == RSCrop) {
            hint = label(@"拖动裁剪 · 右键取消", @"Drag to crop · Right-click cancels");
            if (self.draggingCrop) {
                NSRect frame = imageFrame(rect, pin.picture.size);
                NSRect area = NSIntersectionRect(frame, dragRect(self.anchor, self.pointer));
                NSBezierPath *mask = [NSBezierPath bezierPathWithRect:rect];
                mask.windingRule = NSWindingRuleEvenOdd;
                [mask appendBezierPathWithRect:area];
                [[NSColor colorWithWhite:0 alpha:0.5] setFill];
                [mask fill];
                [NSColor.whiteColor setStroke];
                [NSBezierPath strokeRect:area];
                CGRect pixels = pixelRect(frame, pin.picture.size, area);
                hint = [NSString stringWithFormat:@"%.0f × %.0f", pixels.size.width, pixels.size.height];
            }
        } else if (self.tool == RSPick) {
            if (self.loupe.card.tile) return;
            hint = label(@"移到不透明像素上取色 · Esc 退出", @"Point at an opaque pixel · Esc exits");
        } else if (self.tool == RSReadText) {
            if (self.find.current) {
                [self.find.hits drawInFrame:imageFrame(rect,pin.picture.size) current:self.find.index];
                return;
            }
            if (self.temporaryReading) [self.reading drawSelectionInFrame:imageFrame(rect,pin.picture.size)];
            else [self.reading drawInFrame:imageFrame(rect,pin.picture.size)];
            if (!self.reading) hint = label(@"本机识别中 · Esc 取消", @"Reading locally · Esc cancels");
            else if (self.reading.reviewing) {
                hint = [NSString stringWithFormat:label(@"已选 %lu/%lu · 点击框选 · 回车确认 · Esc 取消",
                    @"%lu/%lu · Click to select · Return applies · Esc cancels"),
                    (unsigned long)self.reading.checkedCount,(unsigned long)self.reading.matchCount];
            } else if (self.temporaryReading)
                hint = label(@"⌘C 复制 · ⌥⌘C 段落复制 · E 连续选字 · Esc 取消",
                             @"⌘C Copy · ⌥⌘C Join lines · E Keep selecting · Esc Clear");
            else hint = label(@"拖选文字 · ⌘C 复制 · ⌥⌘C 段落复制 · 右键打码 · Esc 退出",
                                @"⌘C Copy · ⌥⌘C Join lines · Right-click to redact · Esc Exit");
        }
        NSDictionary *style = @{NSForegroundColorAttributeName:NSColor.whiteColor,
            NSFontAttributeName:[NSFont systemFontOfSize:12 weight:NSFontWeightMedium]};
        CGFloat w = MIN(NSWidth(rect) - 6, ceil([hint sizeWithAttributes:style].width) + 12);
        CGFloat y = self.pointer.y > NSMidY(rect) ? 3 : NSHeight(rect) - 25;
        NSRect tag = NSMakeRect((NSWidth(rect) - w) / 2, y, w, 22);
        [[NSColor colorWithWhite:0.08 alpha:0.9] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:tag xRadius:5 yRadius:5] fill];
        [hint drawInRect:NSInsetRect(tag, 6, 3) withAttributes:style];
        return;
    }
    if (base) {
        NSDictionary *style = @{NSForegroundColorAttributeName:NSColor.whiteColor,
            NSFontAttributeName:[NSFont systemFontOfSize:11 weight:NSFontWeightMedium]};
        NSString *hint = label(@"原图预览 · H 显示标注 · 复制和保存含标注",
                              @"Original preview · H shows annotations · Copies and saves include annotations");
        CGFloat width = NSWidth(rect)-12;
        if ([hint sizeWithAttributes:style].width+12 > width)
            hint = label(@"原图 · H 显示标注",@"Original · H to show annotations");
        if ([hint sizeWithAttributes:style].width+12 > width) hint = label(@"原图 · H",@"Original · H");
        if ([hint sizeWithAttributes:style].width+12 > width) hint = @"H";
        CGFloat w = ceil([hint sizeWithAttributes:style].width)+12;
        NSRect tag = NSMakeRect(floor((NSWidth(rect)-w)/2),4,w,20);
        [[NSColor colorWithWhite:.08 alpha:.88] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:tag xRadius:5 yRadius:5] fill];
        [hint drawAtPoint:NSMakePoint(tag.origin.x+6,tag.origin.y+3) withAttributes:style];
    }
    if (self.hovering && !pin.ignoresMouseEvents) {
        NSArray *icons = @[@"xmark", @"ellipsis", pin.locked ? @"lock.fill" : @"lock.open"];
        for (NSUInteger i = 0; i < icons.count; ++i) {
            NSRect control = [self controlAt:i];
            [[NSColor.windowBackgroundColor colorWithAlphaComponent:0.94] setFill];
            [[NSBezierPath bezierPathWithOvalInRect:control] fill];
            NSImage *icon = [NSImage imageWithSystemSymbolName:icons[i] accessibilityDescription:nil];
            [icon drawInRect:NSInsetRect(control, 5, 5)];
        }
    }
}
- (NSMenu *)menuForEvent:(NSEvent *)event {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (pin.titleUI.field) { [pin.titleUI finish:YES]; return nil; }
    if (((RSPinPanel *)self.window).scan) return nil;
    if (self.tool == RSReadText) return self.readingMenu;
    if (self.tool) { [self selectTool:RSNone]; return nil; }
    return [(RSPinPanel *)self.window pinMenu];
}
- (void)mouseMoved:(NSEvent *)event {
    if (!self.tool && self.direct.result) {
        NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
        [([self directHit:p modifiers:event.modifierFlags] ? NSCursor.IBeamCursor : NSCursor.arrowCursor) set];
        return;
    }
    if (self.tool == RSReadText) {
        NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
        BOOL moved = (self.pointer.y > NSMidY(self.bounds)) != (p.y > NSMidY(self.bounds));
        self.pointer = p;
        if (moved) self.needsDisplay = YES;
        return;
    }
    if (self.tool == RSPick) [self.loupe refresh];
}
- (void)mouseDragged:(NSEvent *)event {
    if (self.tool == RSReadText) {
        [self continueTextGesture:event release:NO];
        return;
    }
    if (!self.draggingCrop) return;
    self.pointer = [self convertPoint:event.locationInWindow fromView:nil];
    self.needsDisplay = YES;
}
- (void)mouseUp:(NSEvent *)event {
    if (self.tool == RSReadText) { [self continueTextGesture:event release:YES]; return; }
    if (!self.draggingCrop) return;
    RSPinPanel *pin = (RSPinPanel *)self.window;
    NSRect frame = imageFrame(self.bounds, pin.picture.size);
    NSRect selected = dragRect(self.anchor, [self convertPoint:event.locationInWindow fromView:nil]);
    CGRect crop = pixelRect(frame, pin.picture.size, selected);
    [self selectTool:RSNone];
    if (NSWidth(selected) >= 2 && NSHeight(selected) >= 2 && !CGRectIsEmpty(crop) &&
        !CGSizeEqualToSize(crop.size, pin.picture.size)) [pin transform:RSCrop crop:crop];
}
- (void)mouseDown:(NSEvent *)event {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (pin.titleUI.field) { [pin.titleUI finish:YES]; return; }
    if (pin.scan) return;
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    [pin makeKeyWindow];
    if (pin.input) {
        if (event.modifierFlags & NSEventModifierFlagControl)
            [NSMenu popUpContextMenu:pin.pinMenu withEvent:event forView:self];
        else if (!pin.locked) [pin performWindowDragWithEvent:event];
        return;
    }
    [pin makeFirstResponder:self];
    if (self.tool == RSReadText) {
        if (self.find && self.reading) [self detachFind];
        if (event.modifierFlags & NSEventModifierFlagControl)
            [NSMenu popUpContextMenu:self.readingMenu withEvent:event forView:self];
        else if (self.reading.reviewing) {
            self.pointer = p;
            [self.reading startAt:p frame:imageFrame(self.bounds,pin.picture.size)];
            self.needsDisplay = YES;
        } else if (self.reading) {
            BOOL move = (event.modifierFlags & NSEventModifierFlagOption) != 0;
            BOOL temporary = self.temporaryReading;
            if (move || (temporary && ![self.readyText hasTextAt:p frame:imageFrame(self.bounds,pin.picture.size)])) {
                // Buttons that were hidden before this click cannot activate
                // until a fresh mouse-down after the selection has cleared.
                if (temporary) [self clearTextMode];
                else { [self.reading clearSelection]; self.textTracking = NO; self.needsDisplay = YES; }
                if (!pin.locked && !pin.working) [pin performWindowDragWithEvent:event];
            } else [self beginTextGesture:p clicks:event.clickCount temporary:temporary];
        }
        return;
    }
    if (self.tool) {
        if (event.modifierFlags & NSEventModifierFlagControl) {
            [self selectTool:RSNone];
        } else if (self.tool == RSPick) {
            if ([self.loupe copyColor]) [self selectTool:RSNone];
        } else if (NSPointInRect(p, imageFrame(self.bounds, pin.picture.size))) {
            self.draggingCrop = YES;
            self.anchor = p;
            self.pointer = p;
        }
        return;
    }
    if (self.hovering && NSPointInRect(p, [self controlAt:0])) {
        [pin closePin:self];
    } else if ((self.hovering && NSPointInRect(p, [self controlAt:1])) ||
               (event.modifierFlags & NSEventModifierFlagControl)) {
        [NSMenu popUpContextMenu:pin.pinMenu withEvent:event forView:self];
    } else if (self.hovering && NSPointInRect(p, [self controlAt:2])) {
        [pin toggleLock:self];
    } else if ([self directHit:p modifiers:event.modifierFlags]) {
        [self beginTextGesture:p clicks:event.clickCount temporary:YES];
    } else if (self.hasTextBody && !(event.modifierFlags & NSEventModifierFlagOption) &&
               NSPointInRect(p,NSInsetRect(self.bounds,7,7))) {
        [pin beginTextAt:event];
    } else if (!pin.locked) {
        if (event.clickCount == 2 && pin.picture && !pin.compact &&
            !(event.modifierFlags & NSEventModifierFlagOption)) {
            if (!pin.working && !shelf().confirming && !pin.finishingPin &&
                (!self.suppressCloseUntil || event.timestamp > self.suppressCloseUntil))
                [pin closePin:self];
        } else if (event.clickCount == 2 && !(event.modifierFlags & NSEventModifierFlagOption)) [pin recover:self];
        else [pin performWindowDragWithEvent:event];
    }
}
- (void)scrollWheel:(NSEvent *)event {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (self.tool || pin.working || pin.finishingPin) return;
    CGFloat delta = pinWheelDelta(event.scrollingDeltaY,event.scrollingDeltaX,event.hasPreciseScrollingDeltas,
                                  !!(event.modifierFlags & NSEventModifierFlagShift));
    if (!delta) return;
    if (event.modifierFlags & NSEventModifierFlagCommand) {
        pin.alphaValue = clampValue(pin.alphaValue + delta,.20,1);
        [shelf() refresh];
    } else [pin zoomBy:exp(delta) at:[self convertPoint:event.locationInWindow fromView:nil]];
}
- (void)otherMouseDown:(NSEvent *)event {
    if (event.buttonNumber != 2) { [super otherMouseDown:event]; return; }
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (!self.tool && !pin.working && !pin.finishingPin) [pin resetZoom:self];
}
- (void)magnifyWithEvent:(NSEvent *)event {
    if (self.tool || !isfinite(event.magnification)) return;
    [(RSPinPanel *)self.window zoomBy:1 + clampValue(event.magnification, -.5, .5)
        at:[self convertPoint:event.locationInWindow fromView:nil]];
}
@end

static NSMenuItem *menuAction(NSMenu *menu, NSString *title, id target, SEL action) {
    NSMenuItem *item = [menu addItemWithTitle:title action:action keyEquivalent:@""];
    item.target = target;
    return item;
}

static NSString *groupTitle(NSInteger group) {
    if (!group) return label(@"不分组", @"Ungrouped");
    return [NSString stringWithFormat:label(@"第 %ld 组", @"Group %ld"), (long)group];
}

static BOOL pinTextFits(NSString *text) {
    if (!text || text.length > MaxText) return NO;
    NSUInteger bytes = [text lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
    return (!text.length || bytes) && bytes <= MaxText;
}

static BOOL validPinText(NSString *text) {
    return pinTextFits(text) &&
        [text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length;
}

static BOOL pinRangeFits(NSString *s, NSRange range) {
    return range.location <= s.length && range.length <= s.length-range.location;
}

// An invalid or stale range must never turn a selection copy into a full copy.
static NSString *pinSelectedText(NSString *text, NSRange range) {
    if (!pinRangeFits(text,range)) return nil;
    return range.length ? [text substringWithRange:range] : text;
}

static BOOL pinPublishText(NSPasteboard *board, NSInteger expected, NSString *text) {
    if (!board || expected < 0 || !text.length || !pinTextFits(text)) return NO;
    NSPasteboardItem *item = [NSPasteboardItem new];
    if (![item setString:text forType:NSPasteboardTypeString] ||
        ![item setData:[NSData data] forType:@"org.nspasteboard.AutoGeneratedType"] ||
        ![item setString:@"1" forType:@"cc.alinko.eaclip.internal"] ||
        board.changeCount != expected) return NO;
    NSInteger version = [board clearContents];
    return version >= 0 && version != expected && board.changeCount == version &&
        [board writeObjects:@[item]];
}

static BOOL pinPlainSource(NSArray<NSPasteboardType> *types) {
    for (NSString *type in @[@"org.nspasteboard.ConcealedType",@"org.nspasteboard.TransientType",
                             @"com.agilebits.onepassword",@"com.apple.is-remote-clipboard",
                             NSPasteboardTypeFileURL]) {
        if ([types containsObject:type]) return NO;
    }
    return [types containsObject:NSPasteboardTypeString] &&
        (![types containsObject:@"org.nspasteboard.AutoGeneratedType"] ||
         [types containsObject:@"cc.alinko.eaclip.internal"]);
}

// Invoked only by an explicit Paste command. Never decode RTF, a file URL,
// attachments or HTML. Reading a promised string can re-enter AppKit.
static NSString *pinReadPlain(NSPasteboard *board, NSInteger expected) {
    if (!board || expected < 0 || board.changeCount != expected || !pinPlainSource(board.types)) return nil;
    NSArray<NSPasteboardItem *> *items = board.pasteboardItems;
    if (items.count != 1 || !pinPlainSource(items.firstObject.types) || board.changeCount != expected) return nil;
    NSString *text = [items.firstObject stringForType:NSPasteboardTypeString];
    return text.length && pinTextFits(text) && board.changeCount == expected ? text : nil;
}

// The on-screen card deliberately truncates previews. Layout for exporting
// starts from the original string, independent of window bounds and zoom.
enum {
    TextImageUnits = 16384, TextImageHeight = 16384, TextImagePixels = 12000000,
    TextImageOverhead = 4 * 1024 * 1024,
    TextImageBudget = TextImagePixels * 12 + TextImageOverhead
};

static BOOL pinTextCanRender(NSString *text) {
    return text.length <= TextImageUnits && validPinText(text) &&
        [text canBeConvertedToEncoding:NSUTF8StringEncoding] &&
        [text rangeOfCharacterFromSet:[NSCharacterSet characterSetWithRange:NSMakeRange(0,1)]].location == NSNotFound;
}

// A private TextKit stack with no text view or shared layout runs on the
// serial pin worker. Geometry is in points, output is an opaque 2x bitmap.
static NSData *pinTextPNG(NSString *text, NSColor *ink, NSColor *paper, NSUInteger budget,
                          NSUInteger *reserved) {
    if (!pinTextCanRender(text) || !ink || !paper || budget <= TextImageOverhead) return nil;
    NSMutableDictionary *style = [textStyle(16) mutableCopy];
    style[NSForegroundColorAttributeName] = ink;
    __attribute__((objc_precise_lifetime)) NSTextStorage *storage =
        [[NSTextStorage alloc] initWithString:text attributes:style];
    NSLayoutManager *layout = [NSLayoutManager new];
    layout.backgroundLayoutEnabled = NO;
    // Lay out past the output limit so a trailing blank line cannot vanish
    // simply because its extra line fragment no longer fit the container.
    NSTextContainer *box = [[NSTextContainer alloc] initWithContainerSize:NSMakeSize(395,TextImageHeight)];
    box.lineFragmentPadding = 0;
    box.lineBreakMode = NSLineBreakByWordWrapping;
    [layout addTextContainer:box];
    [storage addLayoutManager:layout];
    [layout ensureLayoutForTextContainer:box];
    NSRange glyphs = [layout glyphRangeForTextContainer:box];
    if (!glyphs.length || glyphs.location || glyphs.length != layout.numberOfGlyphs ||
        !NSEqualRanges([layout characterRangeForGlyphRange:glyphs actualGlyphRange:NULL],
                       NSMakeRange(0,text.length))) return nil;
    NSRect bounds = NSUnionRect([layout usedRectForTextContainer:box],
        [layout boundingRectForGlyphRange:glyphs inTextContainer:box]);
    CGFloat left = MIN(0,floor(NSMinX(bounds))), top = MIN(0,floor(NSMinY(bounds)));
    CGFloat bottom = NSMaxY(bounds);
    if (layout.extraLineFragmentTextContainer == box)
        bottom = MAX(bottom,NSMaxY(layout.extraLineFragmentRect));
    CGFloat width = 2 * MAX(165,ceil(NSMaxX(bounds)-left) + 32);
    CGFloat height = 2 * MAX(60,ceil(bottom-top) + 30);
    if (!isfinite(width) || !isfinite(height) || width < 1 || height < 1 ||
        width > 2048 || height > TextImageHeight || width * height > TextImagePixels) return nil;
    // Allow room for the independent raster, encoding and output buffer.
    NSUInteger pixels = (NSUInteger)width * (NSUInteger)height;
    if (pixels > (budget - TextImageOverhead) / 12) return nil;
    CGContextRef ctx = pinBitmap((size_t)width,(size_t)height,NULL);
    if (!ctx) return nil;
    CGImageRef image = NULL;
    @try {
        CGContextSetFillColorWithColor(ctx,[paper colorWithAlphaComponent:1].CGColor);
        CGContextFillRect(ctx,CGRectMake(0,0,width,height));
        CGContextTranslateCTM(ctx,0,height);
        CGContextScaleCTM(ctx,2,-2);
        [NSGraphicsContext saveGraphicsState];
        @try {
            NSGraphicsContext *graphics = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:YES];
            if (!graphics) return nil;
            NSGraphicsContext.currentContext = graphics;
            [layout drawGlyphsForGlyphRange:glyphs atPoint:NSMakePoint(16-left,15-top)];
        } @finally { [NSGraphicsContext restoreGraphicsState]; }
        image = CGBitmapContextCreateImage(ctx);
    } @finally { CGContextRelease(ctx); }
    if (!image) return nil;
    @try {
        NSData *png = pngData(image);
        if (!png.length || png.length > (budget - pixels * 4) / 2) return nil;
        if (reserved) *reserved = MAX(pixels * 8 + png.length, pixels * 4 + png.length * 2);
        return png;
    } @finally { CGImageRelease(image); }
}

static NSString *pinTextImageError(void) {
    return label(@"无法将全文生成图片。请缩短文字、减少行数或关闭其他贴图。也可以直接保存 TXT。",
                 @"Could not render the full text. Shorten it, use fewer lines, close other pins or save as TXT.");
}

static NSUInteger pinAvailable(RSPinShelf *owner, RSPinPanel *replacing) {
    NSUInteger reserved = owner.recent.cost + owner.textImageBudget;
    if (reserved >= MaxResident) return 0;
    NSUInteger available = MaxResident - reserved;
    for (RSPinPanel *pin in owner.pins) {
        if (pin == replacing) continue;
        if (pin.cost >= available) return 0;
        available -= pin.cost;
    }
    return available;
}

// A distant undo step's attachment is optional.
// Never evict another live pin's editing document or any undo/redo PNG.
static NSUInteger pinSpaceAfterTrim(RSPinShelf *owner, RSPinPanel *replacing) {
    NSUInteger room = pinAvailable(owner,replacing);
    for (RSPinPanel *pin in owner.pins) {
        if (pin == replacing) continue;
        RSPinHistory *history = pin.history;
        room += history.documentBytes - history.document.cost;
    }
    return room;
}

static BOOL pinMakeRoom(RSPinShelf *owner, RSPinPanel *replacing, NSUInteger required) {
    NSUInteger room = pinAvailable(owner,replacing);
    if (required <= room) return YES;
    if (required > pinSpaceAfterTrim(owner,replacing)) return NO;
    for (NSUInteger distance=MaxPinSteps; distance; --distance) {
        for (RSPinPanel *pin in owner.pins) {
            RSPinHistory *history = pin.history;
            if (pin == replacing || history.documentBytes == history.document.cost) continue;
            for (int i=0; i<2; ++i) {
                NSArray<RSPinStep *> *steps = i ? history.future : history.past;
                if (steps.count < distance) continue;
                RSPinStep *step = steps[steps.count-distance];
                NSUInteger cost = step.document.cost;
                if (!cost) continue;
                step.document = nil;
                history.documentBytes -= cost;
                history.cost -= cost;
                pin.cost -= cost;
                room += cost;
                if (room >= required) return YES;
            }
        }
    }
    return NO;
}

static NSUInteger pinTextImageBudget(RSPinShelf *owner) {
    if (owner.textImageBudget || owner.pending || owner.batchActive) return 0;
    return MIN(pinAvailable(owner,nil),(NSUInteger)TextImageBudget);
}

static BOOL pinTextOutputCurrent(RSPinShelf *owner, RSPinPanel *pin, NSString *text,
                                 NSUInteger generation, NSUInteger epoch) {
    return pin && pin.working && !pin.finishingPin && !owner.confirming && pin.visible &&
        owner.generation == generation && !pin.ignoresMouseEvents && pin.contentEpoch == epoch &&
        pin.text == text && !pin.picture && !pin.png && ((RSPinCanvas *)pin.contentView).tool == RSNone &&
        [owner.pins containsObject:pin];
}

// Each committed transform installs a fresh NSImage, including Undo/Redo.
// An editor launch holds weak identities only, so closing a pin retires its
// destination and a later content change cannot be overwritten by the editor.
static NSString *pinApplyProblem(NSArray *pins, id pin, id expected, id current,
                                 BOOL busy, BOOL restricted, BOOL activeTool) {
    if (!pin || [pins indexOfObjectIdenticalTo:pin] == NSNotFound)
        return label(@"原贴图已关闭，请另存副本或创建新贴图。",
                     @"The original pin was closed. Save a copy or create a new pin.");
    if (!expected || expected != current)
        return label(@"原贴图已更改，无法覆盖。请另存副本或重新打开标注。",
                     @"The original pin changed. Save a copy or reopen the editor.");
    if (restricted || activeTool)
        return label(@"请先显示并解锁原贴图，完成打码并退出贴图工具。",
                     @"Show and unlock the pin, finish redaction and exit pin tools first.");
    if (busy) return label(@"贴图正在处理中，请稍后重试。",@"Pins are busy. Try again shortly.");
    return nil;
}

static NSString *pinPrivateEditorHint(void) {
    return label(@"贴图处于隐私保护中。请按 E 重新复核并完成打码，或重做已撤销的打码后再标注。",
                 @"This pin is protected. Press E to review and apply redactions, or redo the redaction before annotating.");
}

static NSString *pinCheckTarget(RSPinPanel *pin, NSImage *expected) {
    if (pin.privacy.current) return pinPrivateEditorHint();
    if (pin.comparison) return label(@"请按 H 显示标注后再编辑。",@"Press H to show annotations before editing.");
    RSPinShelf *owner = shelf();
    RSPinCanvas *canvas = (RSPinCanvas *)pin.contentView;
    return pinApplyProblem(owner.pins,pin,expected,pin.picture,
        owner.confirming || owner.pending || owner.batchActive || pendingPinEdits ||
            owner.manager.attachedSheet || pin.working || pin.attachedSheet,
        !pin.visible || pin.ignoresMouseEvents || pin.locked || pin.redacting || pin.finishingPin ||
            pin.scan || pin.input || owner.recent.terminating || canvas.reading.reviewing,
        canvas.tool != RSNone || canvas.readingRequest != nil || canvas.reading != nil);
}

// Plan an edit on detached stacks. A failed decode, stale target or budget
// rejection must not consume an undo step or discard the existing redo branch.
static RSPinHistory *pinHistoryChange(RSPinHistory *history, RSPinOperation op, RSPinStep *prior,
                                     NSUInteger live, NSUInteger budget) {
    if (!live || live >= budget || budget > MaxResident) return nil;
    NSUInteger limit = MIN(budget-live,(NSUInteger)MaxPinHistoryBytes);
    if (!prior.bytes || prior.bytes > limit) return nil;
    RSPinStep *target = pinHistoryTarget(history,op);
    BOOL moving = op == RSUndo || op == RSRedo;
    if (moving && !target) return nil;
    NSMutableArray<RSPinStep *> *past = [history.past mutableCopy] ?: [NSMutableArray array];
    NSMutableArray<RSPinStep *> *future = moving ? [history.future mutableCopy] : nil;
    if (!future) future = [NSMutableArray array];
    if (op == RSUndo) [past removeLastObject];
    if (op == RSRedo) [future removeLastObject];
    NSUInteger bytes = prior.bytes;
    for (RSPinStep *step in past) bytes += step.bytes;
    for (RSPinStep *step in future) bytes += step.bytes;
    // Evict from the far ends only. Always retain the immediate inverse
    // of this change, including when undoing into a much larger raster.
    while (past.count + future.count >= MaxPinSteps || bytes > limit) {
        NSMutableArray<RSPinStep *> *trim = past.count >= future.count ? past : future;
        if (!trim.count) return nil;
        bytes -= trim.firstObject.bytes;
        [trim removeObjectAtIndex:0];
    }
    RSPinPrivacy privacy = history ? history.privacy : (RSPinPrivacy){NO,NO};
    prior.privatePixels = privacy.current || op == RSRedact;
    if (op == RSUndo) [future addObject:prior];
    else [past addObject:prior];
    RSPinHistory *next = [RSPinHistory new];
    next.past = past;
    next.future = future;
    next.cost = live + bytes;
    next.privacy = pinPrivacyAfter((RSPinPrivacy){prior.privatePixels,target.privatePixels},moving,op == RSRedact);
    return next;
}

static RSPinHistory *pinTextChange(RSPinHistory *history, RSPinOperation op,
                                  NSString *current, NSString *text, NSUInteger budget) {
    if (!validPinText(current) || !validPinText(text)) return nil;
    if (op == RSUndo || op == RSRedo) {
        if (pinHistoryTarget(history,op).text != text) return nil;
    } else if ([text isEqualToString:current]) return history;
    RSPinStep *prior = [RSPinStep new];
    prior.text = current;
    return pinHistoryChange(history,op,prior,text.length * 2,budget);
}

// The current raster is charged separately from the encoded history.
static NSUInteger pinReplacementCost(CGImageRef image, NSUInteger encoded) {
    if (!image || !encoded || encoded > MaxEncoded) return 0;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image), stride = CGImageGetBytesPerRow(image);
    if (!w || !h || w > 32768 || h > 32768 || w > MaxPixels/h ||
        !stride || stride > (MaxResident-encoded)/h) return 0;
    return h*stride + encoded;
}

// Stage replacements without changing a still-live step. A failed publication
// must not discard the user's current document, undo or redo stack.
static void pinFitStep(NSMutableArray<RSPinStep *> *steps, NSUInteger distance, BOOL protect,
                       NSUInteger *room) {
    if (distance >= steps.count) return;
    NSUInteger index = steps.count-1-distance;
    RSPinStep *step = steps[index];
    if (!protect && !step.document) return;
    if (!protect && !step.privatePixels && pinDocumentFits(step.document,*room)) {
        *room -= step.document.cost;
        return;
    }
    RSPinStep *flat = [RSPinStep new];
    flat.png = step.png;
    flat.privatePixels = protect || step.privatePixels;
    if (!flat.privatePixels) {
        flat.tuningBase = step.tuningBase;
        flat.tuning = step.tuning;
    }
    steps[index] = flat;
}

// A base normally shares a history PNG. When that step ages out, retain and
// charge the base exactly once across both stacks. Use identity, never hash
// or compare the bytes of a potentially large PNG on the main thread.
static NSUInteger pinExtraBases(NSArray<RSPinStep *> *past, NSArray<RSPinStep *> *future,
                                NSData *output, NSData *base) {
    NSHashTable *seen = [NSHashTable hashTableWithOptions:NSPointerFunctionsObjectPointerPersonality];
    [seen addObject:output];
    for (RSPinStep *step in past) [seen addObject:step.png];
    for (RSPinStep *step in future) [seen addObject:step.png];
    NSUInteger bytes = 0;
    if (base && ![seen containsObject:base]) { bytes = base.length; [seen addObject:base]; }
    for (NSArray *stack in @[past,future]) for (RSPinStep *step in stack) {
        NSData *original = step.tuningBase;
        if (original && ![seen containsObject:original]) {
            bytes += original.length;
            [seen addObject:original];
        }
    }
    return bytes;
}

static BOOL pinFitBases(RSPinHistory *next, NSData *output, NSUInteger live, NSUInteger budget,
                         BOOL undo) {
    NSMutableArray<RSPinStep *> *past = [next.past mutableCopy], *future = [next.future mutableCopy];
    NSUInteger limit = MIN(budget-live,(NSUInteger)MaxPinHistoryBytes);
    NSUInteger extra = pinExtraBases(past,future,output,next.tuningBase);
    while (next.cost-live+extra > limit) {
        // Preserve the immediate inverse. If even it and the bases cannot fit,
        // fail the operation before changing the current pin or either stack.
        NSMutableArray<RSPinStep *> *inverse = undo ? future : past, *other = undo ? past : future;
        NSMutableArray<RSPinStep *> *trim = inverse.count > 1 && inverse.count >= other.count ? inverse : other;
        if (!trim.count) return NO;
        next.cost -= trim.firstObject.bytes;
        [trim removeObjectAtIndex:0];
        extra = pinExtraBases(past,future,output,next.tuningBase);
    }
    next.past = past;
    next.future = future;
    next.extraBaseBytes = extra;
    next.cost += extra;
    return YES;
}

static RSPinHistory *pinRasterPlan(RSPinHistory *history, RSPinOperation op, CGImageRef image,
                                   NSData *current, NSData *png, NSUInteger budget,
                                   RSEPinDocument *document, BOOL sensitive) {
    if (!current.length || current.length > MaxEncoded) return nil;
    RSPinStep *target = pinHistoryTarget(history,op);
    if (op == RSUndo || op == RSRedo) {
        if (!target || target.png != png) return nil;
        document = target.document;
    }
    RSPinStep *prior = [RSPinStep new];
    prior.png = current;
    prior.document = history.document;
    NSUInteger live = pinReplacementCost(image,png.length);
    RSPinHistory *next = pinHistoryChange(history,op,prior,live,budget);
    if (!next) return nil;
    // A crop, opaque mask or other protective edit may hide information in
    // every prior background. Undo may show those PNGs only within this pin.
    BOOL protect = sensitive || op == RSRedact || op == RSCrop;
    if (protect) next.privacy = (RSPinPrivacy){next.privacy.current,YES};
    else {
        if (!prior.privatePixels) {
            prior.tuningBase = history.tuningBase;
            if (prior.tuningBase) prior.tuning = history.tuning;
        }
        if (!next.privacy.current && target) {
            next.tuningBase = target.tuningBase;
            next.tuning = target.tuning;
        } else if (!next.privacy.current && pinImageOperation(op)) {
            RSPinTuning previous = history.tuningBase ? history.tuning : (RSPinTuning){0};
            next.tuning = pinTune(previous,op);
            if (pinHasTuning(next.tuning)) next.tuningBase = history.tuningBase ?: current;
            else {
                if (history.tuningBase != png) return nil;
                // Only an exact return to the safe, unadjusted PNG can revive
                // its still-resident layer attachment. Never search by content.
                for (RSPinStep *step in history.past.reverseObjectEnumerator) {
                    if (step.png != png || step.tuningBase) continue;
                    if (!step.privatePixels) document = step.document;
                    break;
                }
            }
        }
        if (!pinFitBases(next,png,live,budget,op == RSUndo)) return nil;
    }
    NSUInteger extra = budget-next.cost;
    if (!protect && !next.privacy.current && pinDocumentFits(document,extra)) {
        next.document = document;
        extra -= document.cost;
    }
    NSUInteger limit = MIN(extra,MaxPinHistoryBytes-(next.cost-live)), room = limit;
    NSMutableArray *past = [next.past mutableCopy], *future = [next.future mutableCopy];
    // Charge the immediate inverse first, then the closest remaining steps.
    for (NSUInteger i=0; i<MAX(past.count,future.count); ++i) {
        pinFitStep(op == RSUndo ? future : past,i,protect,&room);
        pinFitStep(op == RSUndo ? past : future,i,protect,&room);
    }
    next.past = past;
    next.future = future;
    next.documentBytes = next.document.cost + limit-room;
    next.cost += next.documentBytes;
    return next;
}

static RSPinHistory *pinRasterChange(RSPinHistory *history, RSPinOperation op, CGImageRef image,
                                    NSData *current, NSData *png, NSUInteger budget) {
    return pinRasterPlan(history,op,image,current,png,budget,nil,NO);
}

// The draft lives entirely in this panel. The editor owns a short, independent
// undo stack. One successful Apply creates one normal pin-history step.
enum { PinDraftReserve = 24 * MaxText };
@interface RSPinInput : NSTextView
@property(nonatomic,weak) NSView *body;
@property(nonatomic,weak) NSTextField *hint;
@property(nonatomic,strong) NSArray<NSButton *> *buttons;
@property(nonatomic,strong) NSUndoManager *edits;
@property(nonatomic) NSRect original;
@property(nonatomic) NSPoint initial;
@property(nonatomic) BOOL dirty;
@property(nonatomic) BOOL handlingCandidate;
@property(nonatomic) NSUInteger revision;
- (void)copyFull:(id)sender;
- (void)updateLanguage;
- (void)warn:(NSString *)text;
- (void)updateDirty;
- (void)publish:(BOOL)full cut:(BOOL)cut;
- (BOOL)current;
@end

@implementation RSPinInput
- (void)updateLanguage {
    if (!self.hint.toolTip.length) self.hint.stringValue = label(@"⌘↩ 应用",@"⌘↩ Apply");
    self.buttons[0].title = label(@"复制",@"Copy");
    self.buttons[0].toolTip = label(@"复制选区，无选区时复制全文",@"Copy selection or all text");
    self.buttons[1].title = label(@"取消",@"Cancel");
    self.buttons[2].title = label(@"应用",@"Apply");
}
- (BOOL)needsPanelToBecomeKey { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (NSUndoManager *)undoManager { return self.edits; }
- (RSPinPanel *)pin { return (RSPinPanel *)self.window; }
- (BOOL)current {
    RSPinPanel *pin = self.pin;
    return pin.input == self && pin.visible && !pin.finishingPin && !pin.ignoresMouseEvents &&
        !pin.locked && !shelf().confirming && [shelf().pins containsObject:pin];
}
- (void)warn:(NSString *)text {
    self.hint.textColor = NSColor.systemRedColor;
    self.hint.stringValue = text;
    self.hint.toolTip = text;
    NSBeep();
}
- (void)updateDirty {
    BOOL dirty = self.pin.input == self && (self.hasMarkedText || ![self.string isEqualToString:self.pin.text]);
    if (dirty == self.dirty) return;
    self.dirty = dirty;
    if (dirty) ++pendingPinEdits;
    else --pendingPinEdits;
}
- (void)didChangeText {
    ++self.revision;
    [self updateDirty];
    self.hint.textColor = NSColor.secondaryLabelColor;
    self.hint.stringValue = label(@"⌘↩ 应用", @"⌘↩ Apply");
    self.hint.toolTip = nil;
    [super didChangeText];
}
- (void)setMarkedText:(id)string selectedRange:(NSRange)selected replacementRange:(NSRange)replacement {
    [super setMarkedText:string selectedRange:selected replacementRange:replacement];
    [self updateDirty];
}
- (void)unmarkText {
    [super unmarkText];
    [self updateDirty];
}
- (void)insertTab:(id)sender {
    [self insertText:@"\t" replacementRange:self.selectedRange];
}
- (BOOL)shouldChangeTextInRange:(NSRange)range replacementString:(NSString *)replacement {
    if (!self.edits) return [super shouldChangeTextInRange:range replacementString:replacement];
    NSString *s = self.string;
    if (!self.current || !pinRangeFits(s,range)) return NO;
    if (replacement && (replacement.length > MaxText - MIN(MaxText,s.length-range.length) ||
        !pinTextFits([s stringByReplacingCharactersInRange:range withString:replacement]))) {
        [self warn:label(@"上限 1 MiB", @"1 MiB limit")];
        return NO;
    }
    return [super shouldChangeTextInRange:range replacementString:replacement];
}
- (void)mouseDown:(NSEvent *)event {
    if (event.modifierFlags & NSEventModifierFlagOption) {
        if (self.current) [self.window performWindowDragWithEvent:event];
    } else [super mouseDown:event];
}
- (void)keyDown:(NSEvent *)event {
    if (self.hasMarkedText) {
        self.handlingCandidate = YES;
        @try { [super keyDown:event]; }
        @finally { self.handlingCandidate = NO; }
    } else if (event.keyCode == 53) {
        if (!event.isARepeat) [self.pin cancelText:self];
    } else [super keyDown:event];
}
- (void)cancelOperation:(id)sender {
    if (!self.hasMarkedText && !self.handlingCandidate) [self.pin cancelText:sender];
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    return [self.pin inputKey:event] || [super performKeyEquivalent:event];
}
- (NSMenu *)menuForEvent:(NSEvent *)event { return self.pin.pinMenu; }
- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender { return NO; }
- (BOOL)dragSelectionWithEvent:(NSEvent *)event offset:(NSSize)offset slideBack:(BOOL)back { return NO; }
- (BOOL)writeSelectionToPasteboard:(NSPasteboard *)board types:(NSArray<NSPasteboardType> *)types { return NO; }
- (BOOL)readSelectionFromPasteboard:(NSPasteboard *)board type:(NSPasteboardType)type { return NO; }
- (void)copyFull:(id)sender { [self publish:YES cut:NO]; }
- (void)copy:(id)sender { [self publish:NO cut:NO]; }
- (void)cut:(id)sender { [self publish:NO cut:YES]; }
- (void)publish:(BOOL)full cut:(BOOL)cut {
    if (!self.current || self.hasMarkedText || self.selectedRanges.count != 1) return;
    NSRange range = self.selectedRange;
    if (cut && !range.length) return;
    NSUInteger revision = self.revision;
    @try {
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        NSInteger expected = board.changeCount;
        NSString *text = full ? self.string : pinSelectedText(self.string,range);
        if (self.current && self.revision == revision && NSEqualRanges(range,self.selectedRange) &&
            pinPublishText(board,expected,text)) {
            if (cut && self.current && !self.hasMarkedText && self.revision == revision &&
                NSEqualRanges(range,self.selectedRange)) [self insertText:@"" replacementRange:range];
            return;
        }
    } @catch (NSException *exception) {}
    [self warn:label(@"复制失败",@"Copy failed")];
}
- (void)pasteAsPlainText:(id)sender { [self paste:sender]; }
- (void)pasteAsRichText:(id)sender { [self paste:sender]; }
- (void)paste:(id)sender {
    if (!self.current || !self.pin.keyWindow || self.hasMarkedText || self.selectedRanges.count != 1) return;
    NSUInteger revision = self.revision, epoch = self.pin.contentEpoch;
    NSRange range = self.selectedRange;
    @try {
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        NSInteger expected = board.changeCount;
        NSString *text = pinReadPlain(board,expected);
        if (text && self.current && self.pin.keyWindow && self.pin.firstResponder == self &&
            !self.hasMarkedText && self.pin.contentEpoch == epoch && self.revision == revision &&
            NSEqualRanges(range,self.selectedRange) && board.changeCount == expected) {
            [self insertText:text replacementRange:range];
            return;
        }
    } @catch (NSException *exception) {}
    [self warn:label(@"无法粘贴",@"Can't paste")];
}
@end

// Empty space around the editor must still drag the pin via its canvas.
@interface RSPinEditBody : NSView
@end
@implementation RSPinEditBody
- (NSView *)hitTest:(NSPoint)point {
    NSView *hit = [super hitTest:point];
    return hit == self ? nil : hit;
}
@end

static NSRect pinEditorFrame(NSRect pin, NSRect work) {
    CGFloat w = MIN(NSWidth(work),MAX(326,NSWidth(pin)));
    CGFloat h = MIN(NSHeight(work),MAX(138,NSHeight(pin)));
    return NSMakeRect(clampValue(NSMinX(pin),NSMinX(work),NSMaxX(work)-w),
                      clampValue(NSMaxY(pin)-h,NSMinY(work),NSMaxY(work)-h), w,h);
}

@implementation RSPinPanel
@synthesize working = _working, compact = _compact;
- (void)setWorking:(BOOL)working {
    _working = working;
    [self.titleUI sync];
}
- (void)setCompact:(BOOL)compact {
    _compact = compact;
    [self.titleUI sync];
}
- (void)setAlphaValue:(CGFloat)opacity {
    [super setAlphaValue:opacity];
    self.titleUI.strip.alphaValue = self.alphaValue;
}
- (RSPinPrivacy)privacy {
    return self.history ? self.history.privacy : (RSPinPrivacy){NO,NO};
}
- (BOOL)canBecomeKeyWindow {
    return (self.picture || self.text) && !self.ignoresMouseEvents && !self.finishingPin;
}
- (BOOL)canBecomeMainWindow { return NO; }
- (void)becomeKeyWindow {
    [super becomeKeyWindow];
    // An attached review takes key status from its pin. Switching to another
    // pin still invalidates that review, including a pending Copy completion.
    pinScanSwitch(self);
}
- (void)resignKeyWindow {
    if (self.titleUI.field) [self.titleUI finish:YES];
    if (!self.scan.presenting) [self.scan cancel];
    RSPinCanvas *canvas = (RSPinCanvas *)self.contentView;
    if ([canvas isKindOfClass:RSPinCanvas.class] && canvas.tool == RSPick) [canvas selectTool:RSNone];
    if ([canvas isKindOfClass:RSPinCanvas.class] && canvas.textTracking) {
        canvas.textTracking = NO;
        [canvas.reading endSelectionDrag];
        if (canvas.temporaryReading && !canvas.reading.selectedText.length) [canvas clearTextMode];
    }
    [super resignKeyWindow];
}
- (void)orderFrontRegardless {
    [super orderFrontRegardless];
    self.titleUI.suspended = NO;
    [self.titleUI sync];
    if (self.picture && !self.finishingPin && !self.comparison) pinScheduleDirect();
}
- (void)concealManagerPreview {
    [self.titleUI conceal];
    // Clear the live controls immediately. The next renderList is coalesced
    // on the main queue and may run after a snapshot dialog opens.
    self.managerImage.image = nil;
    self.managerTitle.stringValue = @"•••";
    self.managerCopy.enabled = NO;
}
- (void)orderOut:(id)sender {
    self.titleUI.suspended = YES;
    [self.titleUI finish:NO];
    [self endComparison];
    ++self.contentEpoch;
    [self.scan cancel];
    [self concealManagerPreview];
    if ([self.contentView isKindOfClass:RSPinCanvas.class]) {
        [(RSPinCanvas *)self.contentView selectTool:RSNone];
    }
    [super orderOut:sender];
}
- (void)placeAt:(NSPoint)center screen:(NSScreen *)screen zoom:(CGFloat)zoom {
    [self placeAt:center screen:screen zoom:zoom anchor:NULL];
}
- (void)placeAt:(NSPoint)center screen:(NSScreen *)screen zoom:(CGFloat)zoom anchor:(const NSPoint *)pointer {
    if (!screen) return;
    NSRect work = screen.visibleFrame;
    CGFloat maxScale = MIN(5, MIN(work.size.width / self.natural.width,
                                  work.size.height / self.natural.height));
    // Restoring a compact long screenshot must not undo a sub-5% Fit.
    CGFloat floorScale = .05;
    if (zoom < floorScale)
        floorScale = MIN(floorScale,rustshot_pin_screen_zoom(self.natural.width,self.natural.height,
            NSWidth(work),NSHeight(work),0));
    self.zoom = MIN(maxScale, MAX(floorScale, zoom));
    NSRect frame = pinFrame(self.natural, self.zoom, center, work, self.compact);
    if (pointer && self.picture && !self.input && !self.compact) {
        RSPinAnchor anchor = self.zoomAnchor;
        frame = pinProjectedFrame(self.frame,frame,self.picture.size,*pointer,work,
            screen.backingScaleFactor,self.contentEpoch,self.zoomMode,&anchor);
        self.zoomAnchor = anchor;
    } else self.zoomAnchor = (RSPinAnchor){0};
    if (self.input) frame = pinEditorFrame(frame,work);
    [self setFrame:frame display:YES];
    [self invalidateShadow];
    [shelf() refresh];
}
- (void)zoomBy:(CGFloat)ratio at:(NSPoint)point {
    if (self.locked || self.working || self.finishingPin || !isfinite(ratio) || ratio <= 0 ||
        !isfinite(point.x) || !isfinite(point.y) || ratio == 1) return;
    if (!self.picture || self.input) { [self zoomBy:ratio]; return; }
    self.compact = NO;
    NSRect frame = self.frame;
    [self placeAt:NSMakePoint(NSMidX(frame), NSMidY(frame)) screen:self.screen ?: pointerScreen()
        zoom:self.zoom * ratio anchor:&point];
}
- (void)chooseZoomAnchor:(NSMenuItem *)item {
    if (!self.picture || self.finishingPin || self.working || self.locked ||
        item.tag < RSPinPointer || item.tag > RSPinCenter) return;
    self.zoomMode = (RSPinAnchorMode)item.tag;
    self.zoomAnchor = (RSPinAnchor){0};
}
- (void)zoomBy:(CGFloat)ratio {
    if (self.locked || self.working || !isfinite(ratio) || ratio <= 0) return;
    self.compact = NO;
    NSRect frame = self.frame;
    [self placeAt:NSMakePoint(NSMidX(frame), NSMidY(frame))
           screen:self.screen ?: pointerScreen() zoom:self.zoom * ratio];
}
- (void)zoomIn:(id)sender { [self zoomBy:1.2]; }
- (void)zoomOut:(id)sender { [self zoomBy:1 / 1.2]; }
- (void)resetZoom:(id)sender { [self zoomBy:1 / self.zoom]; }
- (NSRect)pinZoomWorkArea {
    NSScreen *screen = self.screen;
    return screen ? screen.visibleFrame : NSZeroRect;
}
- (void)choosePinPreset:(NSMenuItem *)item {
    if ([item isKindOfClass:NSMenuItem.class]) pinApplyPreset(self,item.tag,item);
}
- (void)toggleCompact:(id)sender {
    if (self.locked || self.working || self.finishingPin || ((RSPinCanvas *)self.contentView).tool) return;
    [self endComparison];
    [(RSPinCanvas *)self.contentView discardDirect];
    self.compact = !self.compact;
    [self invalidateCursorRectsForView:self.contentView];
    [self refit];
    self.contentView.needsDisplay = YES;
}
- (void)recover:(id)sender {
    if (self.titleUI.field) [self.titleUI finish:NO];
    [self endComparison];
    if (self.input) {
        [self makeKeyAndOrderFront:nil];
        [self makeFirstResponder:self.input];
        [shelf() refresh];
        return;
    }
    [(RSPinCanvas *)self.contentView selectTool:RSNone];
    self.compact = NO;
    self.locked = NO;
    self.ignoresMouseEvents = NO;
    self.alphaValue = 1;
    NSRect frame = self.frame;
    [self placeAt:NSMakePoint(NSMidX(frame), NSMidY(frame))
           screen:self.screen ?: pointerScreen() zoom:1];
    self.contentView.needsDisplay = YES;
    [self orderFrontRegardless];
    [shelf() refresh];
}
- (void)toggleLock:(id)sender {
    if (self.input || self.titleUI.field) return;
    [self endComparison];
    [self.scan cancel];
    if (self.picture) {
        [(RSPinCanvas *)self.contentView discardDirect];
        ++self.contentEpoch;
    }
    self.locked = !self.locked;
    [self invalidateCursorRectsForView:self.contentView];
    self.contentView.needsDisplay = YES;
    [shelf() refresh];
}
- (void)togglePassThrough:(id)sender {
    [self setPinThrough:!self.ignoresMouseEvents revealManager:YES];
}
- (void)setPinThrough:(BOOL)through revealManager:(BOOL)reveal {
    if (self.input || self.titleUI.field) return;
    [self endComparison];
    ++self.contentEpoch;
    [(RSPinCanvas *)self.contentView selectTool:RSNone];
    self.ignoresMouseEvents = through;
    ((RSPinCanvas *)self.contentView).hovering = NO;
    self.contentView.needsDisplay = YES;
    // An ignored panel cannot receive another right click. Always leave a
    // reachable recovery button, even if the app menu isn't installed.
    if (through && reveal) [shelf() showOpenPins];
    [shelf() refresh];
}
- (void)changeOpacity:(NSMenuItem *)item {
    self.alphaValue = clampValue(item.tag / 100.0, .20, 1);
    [shelf() refresh];
}
- (void)toggleVisible:(id)sender {
    if (self.visible) [self orderOut:nil];
    else [self orderFrontRegardless];
    [shelf() refresh];
}
- (void)closePin:(id)sender {
    [self finishCloseRemembering:YES];
}
- (void)performClose:(id)sender {
    if (self.input) [self closePin:sender];
    else [super performClose:sender];
}
- (void)finishCloseRemembering:(BOOL)remember {
    RSPinShelf *owner = shelf();
    if (self.finishingPin || ![owner.pins containsObject:self]) return;
    [self.titleUI finish:NO];
    if (self.input) {
        [self.input updateDirty];
        if (self.input.dirty) { [self resumeText]; return; }
        [self detachInput];
    }
    self.finishingPin = YES;
    [self.titleUI conceal];
    [self.scan cancel];
    // Snapshot visibility and the privacy state before orderOut exits tools.
    if (remember) [owner.recent remember:self];
    dispatch_block_t finish = ^{ [self close]; };
    [self orderOut:nil];
    [shelf().pins removeObjectIdenticalTo:self];
    self.history = nil;
    // Retain the window through AppKit's current menu or mouse dispatch.
    [shelf() refresh];
    dispatch_async(dispatch_get_main_queue(), finish);
}
- (void)copyContent:(id)sender {
    if (self.input) { [self resumeText]; return; }
    if (self.working) return;
    RSPinCanvas *canvas = (RSPinCanvas *)self.contentView;
    if (canvas.find) { [canvas.find focus]; return; }
    if (canvas.tool == RSPick) { [canvas.loupe copyColor]; return; }
    if (canvas.tool == RSReadText) {
        if (canvas.temporaryReading && canvas.readyText != canvas.reading) { [canvas discardDirect]; return; }
        NSString *selection = canvas.reading.selectedText;
        if (selection.length) [self copyHex:selection];
        else NSBeep();
        return;
    }
    [self copyHex:nil];
}
- (void)duplicatePin:(id)sender {
    if ([sender isKindOfClass:NSMenuItem.class]) {
        NSMenuItem *item = sender;
        if (!item.enabled || item.target != self || item.action != _cmd ||
            ![item.representedObject isEqual:@[@(shelf().generation),@(self.contentEpoch)]]) return;
    } else if (sender != self.contentView || !self.keyWindow) return;
    if (!pinCanDuplicate(self)) return;
    int status = PinUnavailable;
    @try { status = pinDuplicate(self); }
    @catch (NSException *e) {}
    if (status == PinOK || !pinCanDuplicate(self)) return;
    [shelf() report:status == PinLimit ?
        label(@"贴图数量或内存已达上限。请关闭部分贴图后重试。",
              @"Pin count or memory limit reached. Close some pins and try again.") :
        label(@"未能再贴一张，原贴图未变。",@"Could not duplicate this pin. The original is unchanged.")];
}
- (void)copyHex:(NSString *)hex {
    @try {
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        NSInteger expected = board.changeCount;
        if (hex || self.text) {
            if (pinPublishText(board,expected,hex ?: self.text)) return;
        } else if (!rustshot_publish_pin_png(board,self.png,expected)) return;
    } @catch (NSException *exception) {}
    [shelf() report:label(@"未能复制贴图。", @"Could not copy this pin.")];
}
- (NSString *)replaceRaster:(CGImageRef)image png:(NSData *)png operation:(RSPinOperation)op
                  document:(RSEPinDocument *)document sensitive:(BOOL)sensitive {
    // A symmetric flip or gray-on-gray can change the checked command state
    // even if the raster is identical. Reset must still restore the source PNG.
    if (!pinImageOperation(op) && op != RSUndo && op != RSRedo && op != RSRedact && !sensitive && !document &&
        (op != RSNone || !self.history.document) && [png isEqualToData:self.png]) return nil;
    RSPinShelf *owner = shelf();
    NSUInteger budget = pinAvailable(owner,self);
    RSPinHistory *change = pinRasterPlan(self.history,op,image,self.png,png,budget,document,sensitive);
    if (!change) {
        NSUInteger minimum = pinReplacementCost(image,png.length) + self.png.length;
        NSUInteger available = pinSpaceAfterTrim(owner,self);
        if (available > budget && minimum <= available) {
            // If the base aged out, the immediate inverse may require more
            // than its PNG alone. Never reclaim another pin's live document.
            NSUInteger need = self.history.tuningBase || pinHistoryTarget(self.history,op).tuningBase ?
                              available : minimum;
            if (need > budget) change = pinRasterPlan(self.history,op,image,self.png,png,need,document,sensitive);
        }
    }
    NSString *tooLarge = label(@"图片太大，请缩小选区或关闭其他贴图。",@"Reduce the selection or close other pins.");
    if (!change) return tooLarge;
    NSSize size = NSMakeSize(CGImageGetWidth(image),CGImageGetHeight(image));
    NSImage *picture = [[NSImage alloc] initWithCGImage:image size:size];
    if (!picture) return label(@"无法处理图片。",@"Could not process this image.");
    if (!pinMakeRoom(owner,self,change.cost)) return tooLarge;
    if (change.privacy.current || sensitive || op == RSRedact || op == RSCrop) {
        self.editingAccess.revoked = YES;
        // A user-authored label could describe content deliberately removed.
        // Do not resurrect that metadata in a later recovery snapshot.
        [self.titleUI conceal];
        self.titleUI = nil;
    }
    CGFloat scale = self.natural.width/self.picture.size.width;
    if (change.privacy.current) [self concealManagerPreview];
    [self endComparison];
    [self.scan cancel];
    [(RSPinCanvas *)self.contentView discardDirect];
    ++self.contentEpoch;
    self.history = change;
    self.png = png;
    self.picture = picture;
    self.natural = NSMakeSize(size.width*scale,size.height*scale);
    self.cost = change.cost;
    [self refit];
    self.contentView.needsDisplay = YES;
    return nil;
}
- (NSString *)replaceRaster:(CGImageRef)image png:(NSData *)png operation:(RSPinOperation)op {
    return [self replaceRaster:image png:png operation:op document:nil sensitive:NO];
}
- (RSEDocumentApply)editorCallback {
    __weak RSPinPanel *owner = self;
    __weak NSImage *revision = self.picture;
    __weak NSData *original = self.png;
    NSUInteger epoch = self.contentEpoch, generation = shelf().generation;
    BOOL wasPrivate = self.privacy.current;
    return ^NSString *(CGImageRef image, NSData *png, RSEPinDocument *document, BOOL sensitive) {
        if (!NSThread.isMainThread) return label(@"无法应用标注。",@"Could not apply annotations.");
        RSPinPanel *pin = owner;
        NSString *failure = pinCheckTarget(pin,revision);
        if (failure) return failure;
        // Closing a privacy review, unlocking or disabling click-through can
        // leave the same NSImage visible. The old editor is still obsolete.
        if (!original || pin.png != original || pin.contentEpoch != epoch ||
            shelf().generation != generation || pin.privacy.current != wasPrivate)
            return label(@"原贴图或保护状态已更改，请另存副本或重新打开标注。",
                         @"The pin or its protection changed. Save a copy or reopen the editor.");
        pin.working = YES;
        @try {
            [(RSPinCanvas *)pin.contentView selectTool:RSNone];
            return [pin replaceRaster:image png:png operation:RSNone document:document sensitive:sensitive];
        } @finally {
            pin.working = NO;
            [shelf() refresh];
        }
    };
}
- (void)endComparison {
    if (!self.comparison) return;
    self.comparison = nil;
    ++self.contentEpoch;
    [self.titleUI sync];
    self.contentView.needsDisplay = YES;
}
- (void)toggleComparison:(id)sender {
    if ([sender isKindOfClass:NSMenuItem.class] &&
        ![[(NSMenuItem *)sender representedObject] isEqual:@(self.contentEpoch)]) return;
    if (self.comparison) { [self endComparison]; return; }
    if (!pinCanCompare(self)) return;
    self.comparison = self.history.document;
    [self.titleUI conceal];
    ++self.contentEpoch;
    // Retire speculative OCR and pending selection actions before the first
    // comparison paint. H does not edit the document or either undo stack.
    [(RSPinCanvas *)self.contentView selectTool:RSNone];
}
- (void)editImage:(id)sender {
    NSString *problem = [self beginImageEdit];
    if (problem) [shelf() report:problem];
}
- (int)openPinEditor:(CGImageRef)source access:(RSEPinAccess *)access apply:(RSEDocumentApply)apply {
    return rustshot_macos_edit_document(source,self.history.document,access,apply);
}
- (NSString *)beginImageEdit {
    NSString *problem = pinCheckTarget(self,self.picture);
    if (problem) return problem;
    CGImageRef source = [self.picture CGImageForProposedRect:NULL context:nil hints:nil];
    RSEPinAccess *access = [RSEPinAccess new];
    if (!source || !self.png || !access || [self openPinEditor:source access:access apply:self.editorCallback]) {
        access.revoked = YES;
        return label(@"未能打开标注窗口。", @"Could not open the annotation editor.");
    }
    self.editingAccess = access;
    return nil;
}
- (void)outputTextImage:(RSTextOutput)action {
    RSPinShelf *owner = shelf();
    RSPinCanvas *canvas = (RSPinCanvas *)self.contentView;
    if (!self.text || self.picture || self.png || self.working || self.finishingPin ||
        !self.visible || self.ignoresMouseEvents || canvas.tool != RSNone ||
        owner.confirming || ![owner.pins containsObject:self]) return;
    NSString *text = self.text;
    if (!pinTextCanRender(text)) {
        [owner report:label(@"文字过长或无法完整绘制。请缩短到 16384 个 UTF-16 单元以内，或保存 TXT。",
                            @"Text is too long or cannot be drawn in full. Use up to 16,384 UTF-16 units or save as TXT.")];
        return;
    }
    NSUInteger budget = pinTextImageBudget(owner);
    if (budget <= TextImageOverhead || (action == RSTextSaveImage && rsqBusy())) {
        [owner report:label(@"贴图或保存操作繁忙，请稍后重试或关闭其他贴图。",
                            @"Pins or saves are busy. Try again later or close other pins.")];
        return;
    }
    int64_t version = -1;
    if (action == RSTextCopyImage && rustshot_macos_clipboard_version(&version) != 0) {
        [owner report:label(@"无法访问剪贴板。",@"Clipboard unavailable.")];
        return;
    }
    // Resolve dynamic colors in the pin's actual appearance before dispatch.
    __block NSColor *ink, *paper;
    [self.effectiveAppearance performAsCurrentDrawingAppearance:^{
        ink = [NSColor colorWithCGColor:NSColor.labelColor.CGColor];
        paper = [NSColor colorWithCGColor:NSColor.textBackgroundColor.CGColor];
    }];
    RSQOptions *options = action == RSTextQuickImage ? rsqCurrent() : nil;
    __weak RSPinPanel *weak = self;
    NSUInteger epoch = ++self.contentEpoch, generation = owner.generation;
    BOOL (^current)(void) = ^BOOL {
        return pinTextOutputCurrent(owner,weak,text,generation,epoch);
    };
    __block BOOL ended = NO;
    void (^done)(NSURL *, NSString *) = ^(NSURL *url, NSString *failure) {
        if (ended) return;
        ended = YES;
        RSPinPanel *pin = weak;
        owner.textImageBudget = 0;
        --pendingPinEdits;
        pin.working = NO;
        pin.contentView.needsDisplay = YES;
        [owner refresh];
        if (failure && pin.visible && !pin.finishingPin) [owner report:failure];
    };
    self.working = YES;
    self.contentView.needsDisplay = YES;
    owner.textImageBudget = budget;
    ++owner.pending;
    ++pendingPinEdits;
    dispatch_async(pinDecoder(), ^{
        @autoreleasepool {
            NSData *png = nil;
            NSUInteger reserved = 0;
            @try { png = pinTextPNG(text,ink,paper,budget,&reserved); } @catch (NSException *e) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                --owner.pending;
                @try {
                    if (!current()) { done(nil,nil); return; }
                    if (!png) { done(nil,pinTextImageError()); return; }
                    owner.textImageBudget = reserved;
                    if (action == RSTextQuickImage) {
                        rsqSavePNG(png,options,done);
                    } else if (action == RSTextSaveImage) {
                        [NSApp activateIgnoringOtherApps:YES];
                        rsqSaveImageAs(png,nil,current,done);
                    } else {
                        BOOL copied = rustshot_publish_pin_png(NSPasteboard.generalPasteboard,png,version) == 0;
                        done(nil,copied ? nil : label(@"剪贴板已变化或不可用，请重新复制。",
                            @"The clipboard changed or is unavailable. Copy again."));
                    }
                } @catch (NSException *e) { done(nil,pinTextImageError()); }
            });
        }
    });
}
- (void)copyTextImage:(id)sender { [self outputTextImage:RSTextCopyImage]; }
- (void)saveTextImage:(id)sender { [self outputTextImage:RSTextSaveImage]; }
- (void)quickTextImage:(id)sender { [self outputTextImage:RSTextQuickImage]; }
- (void)quickSave:(id)sender {
    if (!self.png || self.working || shelf().confirming) return;
    __weak RSPinPanel *owner = self;
    self.working = YES;
    pendingPinEdits++;
    // self.png already includes committed crop, rotation and flip operations.
    rsqSavePNG(self.png,rsqCurrent(),^(NSURL *url, NSString *error) {
        owner.working = NO;
        pendingPinEdits--;
        if (!url) [shelf() report:error];
    });
}
- (void)saveCopy:(id)sender {
    if (self.working || shelf().confirming) return;
    __weak RSPinPanel *owner = self;
    pendingPinEdits++;
    self.working = YES;
    [NSApp activateIgnoringOtherApps:YES];
    if (self.png) {
        __weak NSData *original = self.png;
        rsqSaveImageAs(self.png,nil,^BOOL {
            RSPinPanel *pin = owner;
            return pin && pin.working && !pin.finishingPin && !pin.redacting &&
                pin.png && pin.png == original && [shelf().pins containsObject:pin];
        },^(NSURL *saved, NSString *error) {
            owner.working = NO;
            pendingPinEdits--;
            if (error) [shelf() report:error];
        });
        return;
    }
    NSSavePanel *save = [NSSavePanel savePanel];
    save.allowedContentTypes = @[UTTypePlainText];
    save.nameFieldStringValue = @"EaClip.txt";
    NSData *data = [self.text dataUsingEncoding:NSUTF8StringEncoding];
    [save beginWithCompletionHandler:^(NSModalResponse result) {
        NSURL *destination = save.URL;
        if (result != NSModalResponseOK || !owner || ![shelf().pins containsObject:owner] ||
            !destination.isFileURL) {
            owner.working = NO;
            pendingPinEdits--;
            return;
        }
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            NSError *error = nil;
            BOOL saved = [data writeToURL:destination options:NSDataWritingAtomic error:&error];
            dispatch_async(dispatch_get_main_queue(), ^{
                owner.working = NO;
                pendingPinEdits--;
                if (!saved) [shelf() report:error.localizedDescription ?:
                    label(@"未能保存副本。", @"Unable to save the copy.")];
            });
        });
    }];
}
- (void)setPlainText:(NSString *)text {
    ++self.contentEpoch;
    self.text = text;
    // Bound each layout pass even if the clipboard contains a long document.
    self.preview = text.length <= 2048 ? text :
        [[text substringWithRange:[text rangeOfComposedCharacterSequencesForRange:NSMakeRange(0, 2047)]]
            stringByAppendingString:@"…"];
    NSRect bounds = [self.preview boundingRectWithSize:NSMakeSize(395, 340)
        options:NSStringDrawingUsesLineFragmentOrigin attributes:textStyle(16) context:nil];
    self.natural = NSMakeSize(clampValue(ceil(bounds.size.width) + 32, 165, 430),
                              clampValue(ceil(bounds.size.height) + 30, 60, 370));
}
- (void)refit {
    NSRect frame = self.frame;
    [self placeAt:NSMakePoint(NSMidX(frame), NSMidY(frame))
           screen:self.screen ?: pointerScreen() zoom:self.zoom];
    self.contentView.needsDisplay = YES;
    [shelf() refresh];
}
- (void)replaceText:(NSString *)text operation:(RSPinOperation)op {
    if ([text isEqualToString:self.text]) return;
    RSPinHistory *change = pinTextChange(self.history,op,self.text,text,pinAvailable(shelf(),self));
    if (!change || ![shelf() canReplace:self cost:change.cost]) {
        [shelf() report:label(@"文字为空或超过大小限制。", @"Text is empty or too large.")];
        return;
    }
    self.cost = change.cost;
    self.history = change;
    [self setPlainText:text];
    [self refit];
}
- (void)editText:(id)sender { [self beginTextAt:nil]; }
- (NSRect)editorBounds { return (self.screen ?: pointerScreen()).visibleFrame; }
- (void)beginTextAt:(NSEvent *)event {
    if (self.input || self.working || self.locked || self.finishingPin || self.ignoresMouseEvents ||
        !self.visible || !self.text || self.picture || shelf().confirming ||
        ![shelf().pins containsObject:self]) return;
    NSRect work = self.editorBounds;
    if (NSIsEmptyRect(work) || pinAvailable(shelf(),nil) < PinDraftReserve) {
        [shelf() report:label(@"请先关闭部分贴图以释放内存。",@"Close some pins to free memory.")];
        return;
    }
    NSRect original = self.frame;
    NSRect frame = pinEditorFrame(original,work);
    NSPoint point = event ? [self convertPointToScreen:event.locationInWindow] : NSZeroPoint;
    CGFloat scale = self.compact ? 1 : clampValue(MIN(NSWidth(original)/self.natural.width,
        NSHeight(original)/self.natural.height),.75,3);
    RSPinEditBody *body = [[RSPinEditBody alloc] initWithFrame:NSMakeRect(0,0,NSWidth(frame),NSHeight(frame))];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:
        NSMakeRect(6,38,MAX(1,NSWidth(frame)-12),MAX(1,NSHeight(frame)-44))];
    scroll.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    scroll.hasVerticalScroller = YES;
    scroll.autohidesScrollers = YES;
    scroll.drawsBackground = NO;
    [body addSubview:scroll];
    NSSize size = scroll.contentSize;
    RSPinInput *input = [[RSPinInput alloc] initWithFrame:NSMakeRect(0,0,size.width,size.height)];
    input.original = original;
    input.initial = frame.origin;
    input.body = body;
    input.richText = NO;
    input.importsGraphics = NO;
    input.automaticTextReplacementEnabled = NO;
    input.automaticSpellingCorrectionEnabled = NO;
    input.continuousSpellCheckingEnabled = NO;
    input.grammarCheckingEnabled = NO;
    input.automaticTextCompletionEnabled = NO;
    input.automaticQuoteSubstitutionEnabled = NO;
    input.automaticDashSubstitutionEnabled = NO;
    input.automaticLinkDetectionEnabled = NO;
    input.automaticDataDetectionEnabled = NO;
    input.drawsBackground = NO;
    input.font = [NSFont systemFontOfSize:16*scale];
    input.textColor = NSColor.labelColor;
    input.textContainerInset = NSMakeSize(14*scale-6,12*scale-6);
    input.textContainer.lineFragmentPadding = 0;
    input.minSize = NSMakeSize(0,size.height);
    input.maxSize = NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    input.verticallyResizable = YES;
    input.horizontallyResizable = NO;
    input.autoresizingMask = NSViewWidthSizable;
    input.textContainer.containerSize = NSMakeSize(size.width,CGFLOAT_MAX);
    input.textContainer.widthTracksTextView = YES;
    input.string = self.text; // never use the truncated preview
    input.edits = [NSUndoManager new];
    input.edits.levelsOfUndo = 8;
    input.allowsUndo = YES;
    scroll.documentView = input;
    [input unregisterDraggedTypes];
    NSTextField *hint = [NSTextField labelWithString:@""];
    hint.textColor = NSColor.secondaryLabelColor;
    hint.font = [NSFont systemFontOfSize:11];
    hint.frame = NSMakeRect(11,10,MAX(1,NSWidth(frame)-238),17);
    hint.autoresizingMask = NSViewWidthSizable;
    [body addSubview:hint];
    input.hint = hint;
    NSArray<NSButton *> *buttons = @[
        [NSButton buttonWithTitle:@"" target:input action:@selector(copy:)],
        [NSButton buttonWithTitle:@"" target:self action:@selector(cancelText:)],
        [NSButton buttonWithTitle:@"" target:self action:@selector(applyText:)]];
    for (NSUInteger i=0;i<buttons.count;i++) {
        NSButton *button = buttons[i];
        button.frame = NSMakeRect(NSWidth(frame)-222+72*i,4,72,28);
        button.autoresizingMask = NSViewMinXMargin;
        button.refusesFirstResponder = YES;
        [body addSubview:button];
    }
    input.buttons = buttons;
    [input updateLanguage];
    self.input = input;
    self.working = YES;
    self.cost += PinDraftReserve;
    [self setFrame:frame display:NO];
    body.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [self.contentView addSubview:body];
    [self makeKeyWindow];
    [self makeFirstResponder:input];
    [self invalidateCursorRectsForView:self.contentView];
    self.contentView.needsDisplay = YES;
    [shelf() refresh];
    if (event && self.input == input) {
        // The editor grows at the bottom. Rebase the first click so a drag
        // selects on the very first gesture, even after the frame changed.
        NSEvent *down = [NSEvent mouseEventWithType:event.type location:[self convertPointFromScreen:point]
            modifierFlags:event.modifierFlags timestamp:event.timestamp windowNumber:self.windowNumber
            context:nil eventNumber:event.eventNumber clickCount:event.clickCount pressure:event.pressure];
        if (down) [input mouseDown:down];
    }
}
- (void)resumeText {
    if (!self.input || self.finishingPin) return;
    // A bulk close or manager action must not expose a hidden draft.
    if (!self.visible) {
        [shelf() report:label(@"有隐藏的文字贴图正在编辑。请先显示它，再应用或取消修改。",
                             @"A hidden text pin is being edited. Show it and apply or cancel the changes.")];
        return;
    }
    [self makeKeyAndOrderFront:nil];
    [self makeFirstResponder:self.input];
    [self.input warn:label(@"请先应用或取消",@"Apply or cancel")];
}
- (void)detachInput {
    RSPinInput *input = self.input;
    if (!input) return;
    NSRect original = input.original;
    original.origin.x += NSMinX(self.frame) - input.initial.x;
    original.origin.y += NSMinY(self.frame) - input.initial.y;
    [self makeFirstResponder:self.contentView];
    self.input = nil;
    [input updateDirty];
    [input.edits removeAllActions];
    [input.body removeFromSuperview];
    self.working = NO;
    self.cost -= PinDraftReserve;
    [self setFrame:original display:NO];
    [self invalidateCursorRectsForView:self.contentView];
}
- (void)cancelText:(id)sender {
    if (!self.input || self.input.hasMarkedText || self.input.handlingCandidate || shelf().confirming) return;
    [self detachInput];
    [self refit];
}
- (void)applyText:(id)sender {
    if (!self.input.current || self.input.hasMarkedText || self.input.handlingCandidate) return;
    NSString *text = self.input.string.copy;
    if ([self.text isEqualToString:text]) { [self cancelText:sender]; return; }
    if (!validPinText(text)) {
        [self.input warn:label(@"需正文 ≤1 MiB",@"Text ≤1 MiB")];
        return;
    }
    RSPinHistory *next = pinTextChange(self.history,RSNone,self.text,text,pinAvailable(shelf(),self));
    if (!next) { [self.input warn:label(@"内存不足",@"Low memory")]; return; }
    [self detachInput];
    self.history = next;
    self.cost = next.cost;
    [self setPlainText:text];
    [self refit];
}
- (BOOL)inputKey:(NSEvent *)event {
    RSPinInput *input = self.input;
    if (!input || !self.keyWindow || self.firstResponder != input) return NO;
    NSEventModifierFlags flags = event.modifierFlags & (NSEventModifierFlagCommand |
        NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift);
    if (!(flags & NSEventModifierFlagCommand)) return NO;
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    if (input.hasMarkedText || input.handlingCandidate) return NO; // leave candidate confirmation to the IME
    BOOL plain = flags == NSEventModifierFlagCommand;
    if (plain && (event.keyCode == 36 || event.keyCode == 76)) {
        if (!event.isARepeat) [self applyText:input];
    } else if (plain && [key isEqual:@"a"]) [input selectAll:input];
    else if (plain && [key isEqual:@"c"]) { if (!event.isARepeat) [input copy:input]; }
    else if (plain && [key isEqual:@"x"]) { if (!event.isARepeat) [input cut:input]; }
    else if (plain && [key isEqual:@"v"]) { if (!event.isARepeat) [input paste:input]; }
    else if (plain && [key isEqual:@"w"]) { if (!event.isARepeat) [self closePin:input]; }
    else if (plain && [key isEqual:@"z"]) [input.edits undo];
    else if (flags == (NSEventModifierFlagCommand|NSEventModifierFlagShift) && [key isEqual:@"z"])
        [input.edits redo];
    else return NO;
    return YES;
}
- (void)moveHistory:(RSPinOperation)op {
    if (self.comparison || self.locked || self.working || self.finishingPin || !self.visible || self.ignoresMouseEvents ||
        shelf().confirming || ![shelf().pins containsObject:self] ||
        ((RSPinCanvas *)self.contentView).tool != RSNone) return;
    RSPinStep *step = pinHistoryTarget(self.history,op);
    if (self.text && step.text) [self replaceText:step.text operation:op];
    else if (self.picture && step.png) [self transform:op crop:CGRectZero];
}
- (void)transform:(RSPinOperation)op crop:(CGRect)crop {
    if (self.comparison || self.working || shelf().confirming || !self.picture) return;
    RSPinCanvas *canvas = (RSPinCanvas *)self.contentView;
    BOOL marking = pinMarkOperation(op);
    BOOL tune = pinImageOperation(op);
    BOOL adjustment = tune || op == RSMarkHits || marking;
    NSData *base = tune ? self.history.tuningBase : nil;
    RSPinTuning previous = base ? self.history.tuning : (RSPinTuning){0};
    if (tune && (!self.png || self.privacy.current || self.scan || canvas.find || canvas.readingRequest ||
                 shelf().recent.restoring || !pinTuneEnabled(previous,op))) return;
    RSPinTuning settings = tune ? pinTune(previous,op) : (RSPinTuning){0};
    if (adjustment && (self.locked || self.finishingPin || self.redacting || self.input ||
        self.ignoresMouseEvents || !self.visible || self.attachedSheet || shelf().recent.terminating ||
        ![shelf().pins containsObject:self] || canvas.reading.reviewing ||
        (!marking && op != RSMarkHits && canvas.tool != RSNone))) return;
    NSArray<NSValue *> *boxes = op == RSRedact ? [canvas.reading checkedBoxes] : nil;
    if (op == RSRedact && (self.locked || !boxes.count)) return;
    RSPinSelection *markSource = nil;
    RSPinOperation mark = op;
    uint32_t markColor = 0;
    if (marking) {
        boxes = canvas.selectionMarkBoxes;
        if (!boxes.count) return;
        markSource = canvas.selectionMenuToken;
        markColor = pinMarkColor(op,canvas.textMarkColor);
    } else if (op == RSMarkHits) {
        boxes = [canvas.find boxesToMark];
        if (!boxes.count) return;
        markSource = canvas.find.markSource;
        RSFindInk ink = canvas.find.ink;
        mark = RSMarkHighlight+ink.style;
        markColor = rsMarkRGB(ink,RSPinFindYellow);
    }
    if (shelf().batchActive || shelf().pending >= MaxPending) {
        [shelf() report:label(@"图片处理中，请稍后重试。", @"Images are busy. Try again shortly.")];
        return;
    }
    // A worker gets one immutable input. Leave both history stacks intact
    // until the complete replacement is decoded and still fits this shelf.
    BOOL moving = op == RSUndo || op == RSRedo;
    NSData *restore = moving ? pinHistoryTarget(self.history,op).png : (pinHasTuning(settings) ? nil : base);
    NSUInteger epoch = self.contentEpoch, generation = shelf().generation;
    NSUInteger allowance = pinSpaceAfterTrim(shelf(),self);
    id pixels = nil;
    if (moving || restore) {
        if (!restore || self.locked) return;
        allowance -= MIN(allowance,self.png.length);
    } else if (base) {
        // The retained PNG is already charged. While regenerating the new
        // raster we also need room for one temporary decoded base.
        NSUInteger room = pinAvailable(shelf(),nil);
        size_t bytes = (size_t)self.picture.size.width*(size_t)self.picture.size.height*4;
        if (bytes > room/2) {
            [shelf() report:label(@"调整图片需要更多内存，请关闭其他贴图。",
                                  @"Close other pins to make room for this adjustment.")];
            return;
        }
        allowance = room-bytes+base.length;
    } else {
        CGImageRef source = [self.picture CGImageForProposedRect:NULL context:nil hints:nil];
        if (!source) return;
        pixels = CFBridgingRelease(CGImageRetain(source));
    }
    __weak RSPinPanel *owner = self;
    [canvas selectTool:RSNone];
    if (moving || op == RSRedact || adjustment) ++pendingPinEdits;
    if (op == RSRedact) {
        self.redacting = YES;
        [shelf() refresh];
    }
    self.working = YES;
    self.contentView.needsDisplay = YES;
    shelf().pending += 1;
    pinDispatchEdit(pinDecoder(), ^{
        @autoreleasepool {
            NSData *png = nil;
            id result = nil;
            @try {
                if (restore) result = CFBridgingRelease(decodeBounded(restore, NO, &png, allowance));
                else {
                    NSData *decoded = nil;
                    CGImageRef input = base ? decodeBounded(base,NO,&decoded,allowance) : (__bridge CGImageRef)pixels;
                    CGImageRef processed = NULL;
                    @try {
                        processed = tune ? renderPin(input,settings,CGRectZero)
                            : op == RSRedact ? rsPinRedact(input,boxes)
                            : markSource ? pinTextMark(input,boxes,mark,markColor)
                            : transformPin(input,op,crop);
                    } @finally {
                        if (base && input) CGImageRelease(input);
                    }
                    result = CFBridgingRelease(processed);
                    if (result) png = pngData((__bridge CGImageRef)result);
                }
            } @catch (NSException *exception) {}
            pinDispatchEdit(dispatch_get_main_queue(), ^{
                if (moving || op == RSRedact || adjustment) --pendingPinEdits;
                shelf().pending -= 1;
                [shelf() refresh];
                RSPinPanel *pin = owner;
                if (!pin || ![shelf().pins containsObject:pin]) return;
                pin.working = NO;
                if (op == RSRedact) pin.redacting = NO;
                pin.contentView.needsDisplay = YES;
                if ((moving || adjustment) && (pin.contentEpoch != epoch || shelf().generation != generation ||
                    pin.locked || pin.finishingPin || !pin.visible || pin.ignoresMouseEvents ||
                    shelf().confirming || shelf().recent.terminating ||
                    (tune && (pin.privacy.current || pin.history.tuningBase != base)) ||
                    (markSource && ![markSource matchesPin:pin]) ||
                    (moving && pinHistoryTarget(pin.history,op).png != restore))) return;
                CGImageRef image = (__bridge CGImageRef)result;
                if (!image || !png) {
                    [shelf() report:label(@"无法处理图片。", @"Could not process this image.")];
                    return;
                }
                NSString *failure = [pin replaceRaster:image png:png operation:op];
                if (failure) [shelf() report:failure];
            });
        }
    });
}
- (void)operate:(NSMenuItem *)item {
    if (self.comparison || self.working || item.tag == RSMarkHits || pinMarkOperation(item.tag)) return;
    if (item.tag == RSPick && (![item.representedObject isEqual:@[@(shelf().generation),@(self.contentEpoch)]] ||
        item.target != self || !item.enabled || ((RSPinCanvas *)self.contentView).tool || !pinCanPick(self))) return;
    if (pinImageOperation(item.tag) && (!item.enabled || item.target != self ||
        ![item.representedObject isEqual:@(self.contentEpoch)])) return;
    if (item.tag == RSPick || item.tag == RSCrop)
        [(RSPinCanvas *)self.contentView selectTool:item.tag];
    else if (item.tag == RSUndo || item.tag == RSRedo) {
        if ([item.representedObject isEqual:@(self.contentEpoch)]) [self moveHistory:item.tag];
    }
    else [self transform:item.tag crop:CGRectZero];
}
- (void)assignGroup:(NSMenuItem *)item {
    self.pinGroup = item.tag;
    [shelf() refresh];
}
- (NSMenu *)pinMenu {
    RSPinCanvas *canvas = (RSPinCanvas *)self.contentView;
    if (self.titleUI.field) return nil;
    if (canvas.tool == RSReadText) return canvas.readingMenu;
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@""];
    menu.autoenablesItems = NO;
    if (self.input) {
        RSPinInput *input = self.input;
        BOOL selected = input.selectedRange.length != 0;
        if (selected) menuAction(menu,label(@"复制选区  ⌘C",@"Copy Selection  ⌘C"),input,@selector(copy:));
        menuAction(menu,label(@"复制全文",@"Copy All Text"),input,@selector(copyFull:));
        menuAction(menu,label(@"剪切  ⌘X",@"Cut  ⌘X"),input,@selector(cut:)).enabled = selected;
        menuAction(menu,label(@"粘贴纯文本  ⌘V",@"Paste Plain Text  ⌘V"),input,@selector(paste:));
        menuAction(menu,label(@"全选  ⌘A",@"Select All  ⌘A"),input,@selector(selectAll:));
        [menu addItem:NSMenuItem.separatorItem];
        menuAction(menu,label(@"撤销输入  ⌘Z",@"Undo Typing  ⌘Z"),input.edits,@selector(undo)).enabled = input.edits.canUndo;
        menuAction(menu,label(@"重做输入  ⇧⌘Z",@"Redo Typing  ⇧⌘Z"),input.edits,@selector(redo)).enabled = input.edits.canRedo;
        [menu addItem:NSMenuItem.separatorItem];
        menuAction(menu,label(@"应用  ⌘↩",@"Apply  ⌘↩"),self,@selector(applyText:));
        menuAction(menu,label(@"取消  Esc",@"Cancel  Esc"),self,@selector(cancelText:));
        if (input.hasMarkedText) for (NSMenuItem *item in menu.itemArray) item.enabled = NO;
        return menu;
    }
    if (self.png) {
        NSMenuItem *compare = menuAction(menu,self.comparison ?
            label(@"显示标注  H",@"Show Annotations  H") :
            label(@"对照原图  H",@"Compare with Original  H"),self,@selector(toggleComparison:));
        compare.representedObject = @(self.contentEpoch);
        compare.enabled = self.comparison || pinCanCompare(self);
        compare.toolTip = compare.enabled ?
            label(@"仅切换贴图预览。复制、保存和快照始终包含标注。按 H 或 Esc 返回。",
                  @"Preview only. Copies, saves and snapshots include annotations. Press H or Esc to return.") :
            label(@"仅适用于展开且未锁定、带可编辑标注的贴图。隐私保护或工具使用期间不可用。",
                  @"Requires an expanded, unlocked pin with editable annotations. Unavailable during privacy review or editing.");
    }
    menuAction(menu,self.comparison ? label(@"复制带标注图片",@"Copy Annotated Image") :
        label(@"复制", @"Copy"),self,@selector(copyContent:)).enabled = !self.working;
    NSMenuItem *duplicate = menuAction(menu,label(@"再贴一张  ⌘D",@"Pin Another Copy  ⌘D"),self,@selector(duplicatePin:));
    duplicate.representedObject = @[@(shelf().generation),@(self.contentEpoch)];
    duplicate.enabled = pinCanDuplicate(self);
    duplicate.toolTip = duplicate.enabled ?
        label(@"新贴图可单独编辑，不复制撤销记录，不改变剪贴板。",
              @"Edit the copy independently. It starts without undo history and leaves the clipboard unchanged.") :
        label(@"请先退出编辑、对照或其他工具。锁定或受保护时无法再贴一张。",
              @"Finish editing, comparing or using other tools. Locked or protected pins cannot be duplicated.");
    menuAction(menu, label(@"保存副本…  ⌘S", @"Save a Copy…  ⌘S"), self, @selector(saveCopy:)).enabled = !self.working;
    if (self.png)
        menuAction(menu, rsqQuickTitle(rsqCurrent(),NO), self, @selector(quickSave:)).enabled = !self.working;
    if (self.text && !self.picture && !self.png) {
        [menu addItem:NSMenuItem.separatorItem];
        menuAction(menu, label(@"复制为图片  ⇧⌘C",@"Copy as Image  ⇧⌘C"), self,
                   @selector(copyTextImage:)).enabled = !self.working;
        menuAction(menu, label(@"另存为图片…",@"Save as Image…"), self,
                   @selector(saveTextImage:)).enabled = !self.working;
        menuAction(menu, [NSString stringWithFormat:@"%@ · %@",label(@"图片",@"Image"),rsqQuickTitle(rsqCurrent(),NO)],
                   self, @selector(quickTextImage:)).enabled = !self.working;
        [menu addItem:NSMenuItem.separatorItem];
    }
    if (self.png && !self.comparison) {
        menuAction(menu, label(@"连续选字与打码…  E", @"Select Text and Redact…  E"), canvas,
                   @selector(readText:)).enabled = !self.working;
        [canvas addFindToMenu:menu];
        pinScanMenu(self,menu);
        NSMenuItem *direct = menuAction(menu, label(@"图片贴图直接选字（本机识别）",
            @"Select Text Directly on Image Pins (On Device)"),canvas,@selector(toggleDirect:));
        direct.state = pinDirectEnabled() ? NSControlStateValueOn : NSControlStateValueOff;
        direct.toolTip = label(@"拖选文字，双击选词，三击选行。⌥ 拖动贴图。较大图片请按 E。",
            @"Drag text, double-click a word or triple-click a line. Option-drag to move. Use E for larger images.");
        BOOL layered = self.history.document && !self.privacy.current;
        NSString *editTitle = layered ?
            label(@"继续编辑标注…  空格",@"Edit Annotations…  Space") :
            label(@"标注合成图…  空格", @"Annotate Flat Image…  Space");
        NSMenuItem *edit = menuAction(menu,editTitle,self,@selector(editImage:));
        edit.enabled = !self.locked && !self.working && !self.redacting && !self.ignoresMouseEvents &&
            canvas.tool == RSNone;
        edit.toolTip = layered ?
            label(@"可选中并修改已有标注。关闭后只保留合成图。",
                  @"Select and edit existing annotations. Only the flattened image survives closing.") :
            label(@"当前图片已合成，可添加新标注，原标注无法单独修改。",
                  @"This image is flat. Add new annotations, but existing marks cannot be edited separately.");
        if (self.privacy.current) {
            edit.title = label(@"完成打码后可标注",@"Finish Redaction to Annotate");
            edit.toolTip = pinPrivateEditorHint();
            edit.enabled = NO;
        }
        NSMenuItem *crop = menuAction(menu, label(@"拖动裁剪…", @"Drag to Crop…"), self, @selector(operate:));
        crop.tag = RSCrop;
        crop.enabled = !self.working && !self.locked;
        NSMenuItem *pick = menuAction(menu, label(@"拾取图像颜色…", @"Pick Image Color…"), self, @selector(operate:));
        pick.tag = RSPick;
        pick.representedObject = @[@(shelf().generation),@(self.contentEpoch)];
        pick.enabled = pinCanPick(self);
        pick.toolTip = label(@"Shift 切换 RGB 与 HEX，P 切换坐标，C 复制。单击复制并退出。",
                             @"Shift switches RGB and HEX, P changes coordinates, C copies. Click to copy and exit.");
        NSMenuItem *transform = menuAction(menu, label(@"旋转与翻转", @"Rotate and Flip"), nil, NULL);
        NSMenu *tools = [[NSMenu alloc] initWithTitle:transform.title];
        tools.autoenablesItems = NO;
        transform.submenu = tools;
        NSMenuItem *adjust = menuAction(menu,label(@"图像调整",@"Image Adjustments"),nil,NULL);
        RSPinTuning tuning = self.history.tuningBase ? self.history.tuning : (RSPinTuning){0};
        if (tuning.brightness) adjust.title = [NSString stringWithFormat:
            label(@"图像调整 · 亮度 %+d%%",@"Image Adjustments · Brightness %+d%%"),(int)tuning.brightness];
        NSMenu *colors = [[NSMenu alloc] initWithTitle:adjust.title];
        colors.autoenablesItems = NO;
        NSArray *names = @[label(@"向右旋转 90°", @"Rotate Right 90°"), label(@"向左旋转 90°", @"Rotate Left 90°"),
            label(@"水平翻转", @"Flip Horizontally"),label(@"垂直翻转", @"Flip Vertically"),
            label(@"灰度",@"Grayscale"),label(@"反色",@"Invert Colors"),
            label(@"亮度 +10%",@"Brightness +10%"),label(@"亮度 −10%",@"Brightness −10%")];
        for (NSUInteger i=0; i<names.count; ++i) {
            NSString *title = [NSString stringWithFormat:@"%@    %lu", names[i], (unsigned long)i+1];
            NSMenuItem *action = menuAction(i < 4 ? tools : colors,title,self,@selector(operate:));
            action.tag = pinImageKeys[i+1];
            action.representedObject = @(self.contentEpoch);
            action.enabled = pinTuneEnabled(tuning,action.tag);
            BOOL on = (action.tag == RSMirrorX && tuning.flipX) || (action.tag == RSMirrorY && tuning.flipY) ||
                (action.tag == RSGray && tuning.gray) || (action.tag == RSInvert && tuning.invert);
            action.state = on ? NSControlStateValueOn : NSControlStateValueOff;
        }
        [colors addItem:NSMenuItem.separatorItem];
        NSMenuItem *reset = menuAction(colors,label(@"重置全部图像处理    0",@"Reset All Adjustments    0"),
                                       self,@selector(operate:));
        reset.tag = RSResetImage;
        reset.representedObject = @(self.contentEpoch);
        reset.enabled = pinTuneEnabled(tuning,RSResetImage);
        reset.toolTip = label(@"重置当前图片的旋转、翻转、灰度、反色和亮度。保留裁剪、打码及已应用的标注。",
                              @"Reset rotation, flips, grayscale, inversion and brightness. Keep crops, redactions and applied marks.");
        adjust.submenu = colors;
        transform.enabled = adjust.enabled = !self.working && !self.locked && !self.redacting && !self.privacy.current &&
            !self.scan && !canvas.find && !canvas.readingRequest && canvas.tool == RSNone;
    } else if (!self.png) {
        menuAction(menu, label(@"编辑文字…  空格", @"Edit Text…  Space"), self, @selector(editText:)).enabled = !self.working && !self.locked;
    }
    if (!self.comparison && (self.history.past.count || self.history.future.count)) {
        for (NSNumber *operation in @[@(RSUndo),@(RSRedo)]) {
            RSPinOperation op = operation.integerValue;
            NSString *title = op == RSUndo ? label(@"撤销修改  ⌘Z",@"Undo Change  ⌘Z") :
                label(@"重做修改  ⇧⌘Z",@"Redo Change  ⇧⌘Z");
            NSMenuItem *item = menuAction(menu,title,self,@selector(operate:));
            item.tag = op;
            item.representedObject = @(self.contentEpoch);
            item.enabled = !self.working && !self.locked && canvas.tool == RSNone &&
                pinHistoryTarget(self.history,op) != nil;
        }
    }
    [menu addItem:NSMenuItem.separatorItem];
    menuAction(menu, self.compact ? label(@"展开  Tab", @"Expand  Tab") : label(@"缩略  Tab", @"Compact  Tab"),
               self, @selector(toggleCompact:)).enabled = !self.locked && !self.working;
    menuAction(menu, label(@"放大", @"Zoom In"), self, @selector(zoomIn:)).enabled = !self.locked;
    menuAction(menu, label(@"缩小", @"Zoom Out"), self, @selector(zoomOut:)).enabled = !self.locked;
    menuAction(menu,label(@"原始大小  ⌘0",@"Actual Size  ⌘0"),self,@selector(resetZoom:)).enabled = !self.locked;
    pinAddZoomMenu(self,menu);
    if (self.picture) {
        NSMenuItem *anchor = menuAction(menu,label(@"滚轮与捏合缩放中心",@"Scroll and Pinch Anchor"),nil,NULL);
        NSMenu *options = [[NSMenu alloc] initWithTitle:anchor.title];
        options.autoenablesItems = NO;
        NSArray *titles = @[label(@"指针位置",@"Pointer"),label(@"图片左上角",@"Image Top Left"),
                            label(@"图片中心",@"Image Center")];
        for (NSInteger i=RSPinPointer; i<=RSPinCenter; ++i) {
            NSMenuItem *item = menuAction(options,titles[i],self,@selector(chooseZoomAnchor:));
            item.tag = i;
            item.enabled = !self.locked && !self.working;
            item.state = i == self.zoomMode ? NSControlStateValueOn : NSControlStateValueOff;
        }
        anchor.submenu = options;
    }
    NSMenuItem *opacity = menuAction(menu, label(@"不透明度  ⌘滚轮", @"Opacity  ⌘Scroll"), nil, NULL);
    NSMenu *levels = [[NSMenu alloc] initWithTitle:opacity.title];
    for (NSInteger i = 100; i >= 20; i -= 20) {
        NSMenuItem *item = menuAction(levels, [NSString stringWithFormat:@"%ld%%", (long)i],
                                      self, @selector(changeOpacity:));
        item.tag = i;
        if (lround(self.alphaValue * 100) == i) item.state = NSControlStateValueOn;
    }
    opacity.submenu = levels;
    menuAction(menu, label(@"锁定位置和大小  L", @"Lock Position and Size  L"), self, @selector(toggleLock:))
        .state = self.locked ? NSControlStateValueOn : NSControlStateValueOff;
    menuAction(menu, label(@"鼠标穿透", @"Click Through"), self, @selector(togglePassThrough:));
    NSMenuItem *group = menuAction(menu, label(@"分组", @"Group"), nil, NULL);
    NSMenu *groups = [[NSMenu alloc] initWithTitle:group.title];
    for (NSInteger i = 0; i <= 3; ++i) {
        NSMenuItem *entry = menuAction(groups, groupTitle(i), self, @selector(assignGroup:));
        entry.tag = i;
        if (self.pinGroup == i) entry.state = NSControlStateValueOn;
    }
    group.submenu = groups;
    [menu addItem:NSMenuItem.separatorItem];
    [pinTitles(self) addTo:menu];
    menuAction(menu, label(@"贴图管理…", @"Manage Pins…"), shelf(), @selector(showManager:));
    menuAction(menu, label(@"隐藏", @"Hide"), self, @selector(toggleVisible:));
    menuAction(menu, label(@"关闭", @"Close"), self, @selector(closePin:));
    return menu;
}
@end

@interface RSPinList : NSView
@end
@implementation RSPinList
- (BOOL)isFlipped { return YES; }
@end

static NSTextField *caption(NSView *parent, NSRect frame, NSString *text, CGFloat size) {
    NSTextField *field = [NSTextField labelWithString:text];
    field.font = [NSFont systemFontOfSize:size];
    field.frame = frame;
    field.lineBreakMode = NSLineBreakByTruncatingTail;
    [parent addSubview:field];
    return field;
}

static NSButton *button(NSView *parent, NSRect frame, NSString *title, id target, SEL action) {
    NSButton *button = [NSButton buttonWithTitle:title target:target action:action];
    button.frame = frame;
    [parent addSubview:button];
    return button;
}

// Opening the manager (including a snapshot notice) must not reveal content
// hidden by the user or a pre-redaction thumbnail during privacy review.
static NSString *managerPreview(BOOL visible, BOOL privateReview, BOOL picture, NSSize size,
                                NSString *preview, BOOL *showImage) {
    *showImage = visible && !privateReview && picture;
    if (!visible || privateReview)
        return picture ? label(@"图片贴图",@"Image pin") : label(@"文字贴图",@"Text pin");
    if (picture) return [NSString stringWithFormat:@"%@  %.0f × %.0f",
        label(@"图片",@"Image"),size.width,size.height];
    return [preview stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
}

#import "macos_pin_manager.h"

// A manager command belongs to the displayed row, not to whatever the pin
// contains when AppKit eventually delivers the click. Do not retain a raster
// or text through a button whose row has already been removed.
@interface RSPinManagerCopyButton : NSButton
@property(nonatomic,weak) RSPinRowButton *row;
@property(nonatomic,weak) id source;
@property(nonatomic) NSUInteger generation;
- (void)copyDisplayedPin:(id)sender;
@end
@implementation RSPinManagerCopyButton
- (void)copyDisplayedPin:(id)sender {
    RSPinRowButton *row = self.row;
    RSPinShelf *owner = row.owner;
    RSPinPanel *pin = row.pin;
    if (sender != self || !self.enabled || self.hidden || !owner || owner != pinShelf ||
        owner.generation != self.generation || !pin || pin.managerCopy != self ||
        self.superview != owner.list.documentView || self.window != owner.manager ||
        ![row canChange] || !pinCanLocate(pin)) return;
#ifdef RUSTSHOT_SMOKE
    if (!pinDirectFixture && !owner.manager.visible) return;
#else
    if (!owner.manager.visible) return;
#endif
    id content = (id)pin.picture ?: pin.text;
    if (!content || content != self.source || (pin.picture && !pin.managerImage.image)) return;
    [pin copyContent:self];
}
@end

@implementation RSPinShelf
- (BOOL)canReplace:(RSPinPanel *)pin cost:(NSUInteger)cost {
    return cost <= pinAvailable(self,pin);
}
- (void)arrange:(NSMenuItem *)sender {
    NSScreen *screen = pointerScreen();
    if (!screen) return;
    NSMutableArray<RSPinPanel *> *movable = [NSMutableArray array];
    for (RSPinPanel *pin in self.pins) {
        if (sender.tag && pin.pinGroup != labs(sender.tag)) continue;
        if (sender.tag < 0) [pin orderOut:nil];
        else {
            if (sender.tag) [pin orderFrontRegardless];
            if (pin.visible && !pin.locked && !pin.working) [movable addObject:pin];
        }
    }
    NSUInteger index = 0;
    for (RSPinPanel *pin in movable) {
        pin.compact = NO;
        NSRect cell = tileFrame(screen.visibleFrame, index++, movable.count);
        CGFloat zoom = MIN(1, MIN(NSWidth(cell) / pin.natural.width, NSHeight(cell) / pin.natural.height));
        [pin placeAt:NSMakePoint(NSMidX(cell), NSMidY(cell)) screen:screen zoom:zoom];
    }
    [self refresh];
}
- (instancetype)init {
    if ((self = [super init])) {
        _pins = [NSMutableArray array];
        _recent = [RSClosedPins new];
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(terminating:)
            name:NSApplicationWillTerminateNotification object:nil];
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(screensChanged:)
            name:NSApplicationDidChangeScreenParametersNotification object:nil];
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(languageChanged:)
            name:RSUILanguageDidChange object:nil];
    }
    return self;
}
- (void)terminating:(NSNotification *)event {
    pinEndLocation(self);
    ++self.generation;
    [self.recent terminate];
    for (RSPinPanel *pin in self.pins.copy) [(RSPinCanvas *)pin.contentView discardDirect];
}
- (void)screensChanged:(NSNotification *)event {
    pinEndLocation(self);
    for (RSPinPanel *pin in self.pins.copy) {
        NSRect frame = pin.frame;
        [pin placeAt:NSMakePoint(NSMidX(frame), NSMidY(frame))
              screen:pin.screen ?: pointerScreen() zoom:pin.zoom];
    }
    if (self.manager.visible && !self.manager.screen) [self.manager center];
}
- (void)makeManager {
    NSPanel *panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0, 0, 580, 434)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
        backing:NSBackingStoreBuffered defer:NO];
    self.manager = panel;
    panel.releasedWhenClosed = NO;
    panel.delegate = self;
    panel.hidesOnDeactivate = NO;
    panel.restorable = NO;
    panel.level = NSFloatingWindowLevel + 1;
    panel.collectionBehavior = NSWindowCollectionBehaviorMoveToActiveSpace |
                               NSWindowCollectionBehaviorFullScreenAuxiliary;
    NSView *root = panel.contentView;
    self.pages = [NSSegmentedControl segmentedControlWithLabels:@[@"", @""]
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(changePage:)];
    self.pages.frame = NSMakeRect(12, 391, 556, 30);
    for (NSInteger i = 0; i < 2; ++i) [self.pages setWidth:272 forSegment:i];
    self.pages.selectedSegment = 0;
    [root addSubview:self.pages];
    self.closedGroup = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(12, 355, 182, 30) pullsDown:NO];
    self.closedGroup.target = self;
    self.closedGroup.action = @selector(changePage:);
    [root addSubview:self.closedGroup];
    self.latestButton = button(root, NSMakeRect(198, 355, 180, 30), @"", self, @selector(reopenRecord:));
    self.clearGroupButton = button(root, NSMakeRect(382, 355, 186, 30), @"", self, @selector(clearGroup:));
    self.showButton = button(root, NSMakeRect(12, 355, 130, 30), @"", self, @selector(showAll:));
    self.hideButton = button(root, NSMakeRect(148, 355, 130, 30), @"", self, @selector(hideAll:));
    self.restoreButton = button(root, NSMakeRect(284, 355, 144, 30), @"", self, @selector(restoreAll:));
    self.closeButton = button(root, NSMakeRect(436, 355, 132, 30), @"", self, @selector(closeAll:));
    self.list = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 39, 580, 305)];
    self.list.hasVerticalScroller = YES;
    self.list.autohidesScrollers = YES;
    self.list.drawsBackground = NO;
    self.list.documentView = [[RSPinList alloc] initWithFrame:NSZeroRect];
    [root addSubview:self.list];
    self.arrangement = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(10, 4, 117, 30) pullsDown:YES];
    [root addSubview:self.arrangement];
    self.openGroup = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(132, 4, 136, 30) pullsDown:NO];
    self.openGroup.target = self;
    self.openGroup.action = @selector(changePage:);
    [root addSubview:self.openGroup];
    self.message = caption(root, NSMakeRect(136, 10, 434, 18), @"", 12);
    self.message.textColor = NSColor.secondaryLabelColor;
    [self updateManagerLanguage];
    [panel center];
}
- (void)languageChanged:(NSNotification *)note {
    for (RSPinPanel *pin in self.pins.copy) {
        [pin.input updateLanguage];
        [pin.titleUI updateLanguage];
        pin.contentView.needsDisplay = YES;
    }
    // Never order a hidden pin front, discard a draft, or start recognition.
    if (self.manager) [self updateManagerLanguage];
    if (self.manager.visible) [self renderList];
}
- (void)updateManagerPage {
    BOOL closed = self.pages.selectedSegment == 1;
    [self.pages setLabel:[NSString stringWithFormat:label(@"当前贴图 (%lu)", @"Open Pins (%lu)"),
        (unsigned long)self.pins.count] forSegment:0];
    [self.pages setLabel:[NSString stringWithFormat:label(@"最近关闭 (%lu)", @"Recently Closed (%lu)"),
        (unsigned long)self.recent.count] forSegment:1];
    self.showButton.hidden = self.hideButton.hidden = self.restoreButton.hidden = self.closeButton.hidden = closed;
    self.arrangement.hidden = self.openGroup.hidden = closed;
    self.closedGroup.hidden = self.clearGroupButton.hidden = self.latestButton.hidden = !closed;
    pinUpdateGroupButton(self);
    self.message.frame = closed ? NSMakeRect(16,10,548,18) :
        self.groupButton ? NSMakeRect(394,10,176,18) : NSMakeRect(276,10,294,18);
    NSString *hint = closed
        ? label(@"仅本次运行保留，最多 20 条、256 MiB。关闭全部或退出时清空。",
                @"Session only · up to 20 pins / 256 MiB. Cleared on Close All or quit.")
        : self.groupButton ? label(@"保留位置、缩放和锁定。",@"Keep layout and locks.")
        : label(@"点「⋯」定位、锁定、切换穿透或分组。",
                @"Use ⋯ to locate, lock, group or click through.");
    if (!self.managerHint || [self.message.stringValue isEqual:self.managerHint]) {
        self.message.stringValue = hint;
        self.message.toolTip = hint;
        self.message.textColor = NSColor.secondaryLabelColor;
    }
    self.managerHint = hint;
}
- (void)updateManagerLanguage {
    self.manager.title = label(@"EaClip · 贴图管理", @"EaClip · Pins");
    self.showButton.title = label(@"显示全部", @"Show All");
    self.hideButton.title = label(@"隐藏全部", @"Hide All");
    self.restoreButton.title = label(@"恢复可操作", @"Unlock and Restore");
    self.closeButton.title = label(@"关闭全部…", @"Close All…");
    for (NSPopUpButton *filter in @[self.openGroup,self.closedGroup]) {
        NSInteger groupIndex = filter.indexOfSelectedItem;
        [filter removeAllItems];
        [filter addItemWithTitle:label(@"所有分组", @"All Groups")];
        for (NSInteger group = 0; group <= 3; ++group) [filter addItemWithTitle:groupTitle(group)];
        [filter selectItemAtIndex:MAX(0, groupIndex)];
    }
    self.openGroup.toolTip = self.openGroup.accessibilityLabel =
        label(@"选择分组可原位显示或隐藏本组。上方的全部操作仍作用于所有分组。",
              @"Select a group to show or hide it in place. The buttons above still apply to all groups.");
    self.latestButton.title = label(@"恢复最新一条", @"Reopen Latest");
    NSPopUpButton *arrange = self.arrangement;
    [arrange removeAllItems];
    [arrange addItemWithTitle:label(@"整理贴图", @"Arrange")];
    menuAction(arrange.menu, label(@"平铺可见贴图", @"Tile Visible Pins"), self, @selector(arrange:)).tag = 0;
    for (NSInteger i = 1; i <= 3; ++i) {
        [arrange.menu addItem:NSMenuItem.separatorItem];
        menuAction(arrange.menu, [label(@"显示并平铺 · ", @"Show and Tile · ") stringByAppendingString:groupTitle(i)],
                   self, @selector(arrange:)).tag = i;
        menuAction(arrange.menu, [label(@"隐藏 · ", @"Hide · ") stringByAppendingString:groupTitle(i)],
                   self, @selector(arrange:)).tag = -i;
    }
    [arrange.menu addItem:NSMenuItem.separatorItem];
    menuAction(arrange.menu, label(@"恢复最近关闭的贴图", @"Reopen Last Closed Pin"),
               self, @selector(reopenClosed:));
    menuAction(arrange.menu, label(@"清除最近关闭记录…", @"Clear Recently Closed Pins…"),
               self, @selector(clearGroup:));
    [self updateManagerPage];
}
- (void)changePage:(id)sender {
    pinEndLocation(self);
    self.managerHint = nil;
    [self renderList];
    [self.list.documentView scrollPoint:NSZeroPoint];
}
- (void)windowWillClose:(NSNotification *)note {
    pinEndLocation(self);
    if (note.object == self.manager) self.managerOpen = NO;
    NSView *doc = self.list.documentView;
    for (NSView *child in doc.subviews.copy) [child removeFromSuperview];
}
- (void)renderList {
    [self updateManagerPage];
    NSView *doc = self.list.documentView;
    for (NSView *child in doc.subviews.copy) [child removeFromSuperview];
    if (self.pages.selectedSegment == 1) {
        renderClosedPins(self, doc, self.closedGroup.indexOfSelectedItem - 1);
        return;
    }
    NSInteger filter = pinOpenGroup(self);
    NSMutableArray<RSPinPanel *> *shown = [NSMutableArray array];
    for (RSPinPanel *pin in self.pins.reverseObjectEnumerator) {
        if (filter == AllPinGroups || filter == pin.pinGroup) [shown addObject:pin];
    }
    doc.frame = NSMakeRect(0, 0, 558, MAX(305, 62 * shown.count));
    if (!shown.count) {
        NSTextField *empty = caption(doc, NSMakeRect(15, 134, 530, 24),
            self.pending ? label(@"正在处理图片…", @"Preparing image…")
                         : filter == AllPinGroups ? label(@"暂无贴图", @"No pins yet")
                         : label(@"该分组暂无贴图", @"No open pins in this group"), 15);
        empty.alignment = NSTextAlignmentCenter;
        empty.textColor = NSColor.secondaryLabelColor;
    }
    CGFloat y = 0;
    for (RSPinPanel *pin in shown) {
        BOOL privateReview = pin.privacy.current || pin.redacting ||
            ((RSPinCanvas *)pin.contentView).reading.reviewing;
        BOOL showImage = NO;
        NSString *title = managerPreview(pin.visible,privateReview,pin.picture != nil,
                                         pin.picture.size,pin.preview,&showImage);
        if (!pin.visible || privateReview) {
            caption(doc, NSMakeRect(22, y + 14, 38, 32), @"•••", 16);
        } else if (showImage) {
            NSImageView *thumb = [NSImageView imageViewWithImage:pin.picture];
            pin.managerImage = thumb;
            thumb.frame = NSMakeRect(16, y + 8, 46, 46);
            thumb.imageScaling = NSImageScaleProportionallyUpOrDown;
            [doc addSubview:thumb];
        } else {
            caption(doc, NSMakeRect(22, y + 14, 38, 32), @"Aa", 21).textColor = NSColor.secondaryLabelColor;
        }
        pin.managerTitle = caption(doc, NSMakeRect(74, y + 12, 150, 19), title, 13);
        NSMutableArray<NSString *> *status = [NSMutableArray array];
        if (pin.pinGroup) [status addObject:groupTitle(pin.pinGroup)];
        if (pin.input || pin.titleUI.field) [status addObject:label(@"编辑中", @"Editing")];
        else if (pin.working) [status addObject:label(@"处理中", @"Working")];
        if (!pin.visible) [status addObject:label(@"已隐藏", @"Hidden")];
        else if (showImage && !privateReview)
            [status addObject:pin.history.document ? label(@"标注可编辑",@"Editable") : label(@"合成图",@"Flat image")];
        if (pin.ignoresMouseEvents) [status addObject:label(@"穿透", @"Click-through")];
        if (pin.locked) [status addObject:label(@"已锁定", @"Locked")];
        [status addObject:[NSString stringWithFormat:label(@"不透明度 %.0f%%", @"Opacity %.0f%%"), pin.alphaValue * 100]];
        NSTextField *details = caption(doc, NSMakeRect(74, y + 32, 150, 18),
                                       [status componentsJoinedByString:@" · "], 11);
        details.textColor = NSColor.secondaryLabelColor;
        details.toolTip = details.stringValue;
        button(doc, NSMakeRect(228, y + 16, 62, 30), pin.visible ? label(@"隐藏", @"Hide") : label(@"显示", @"Show"),
               pin, @selector(toggleVisible:));
        button(doc, NSMakeRect(290, y + 16, 76, 30), label(@"恢复", @"Restore"), pin, @selector(recover:));
        RSPinRowButton *more = [[RSPinRowButton alloc] initWithFrame:NSMakeRect(430, y + 16, 52, 30)];
        more.owner = self;
        more.pin = pin;
        RSPinManagerCopyButton *copyButton = [[RSPinManagerCopyButton alloc]
            initWithFrame:NSMakeRect(366, y + 16, 64, 30)];
        copyButton.row = more;
        copyButton.generation = self.generation;
        copyButton.bezelStyle = NSBezelStyleRounded;
        copyButton.title = label(@"复制", @"Copy");
        copyButton.target = copyButton;
        copyButton.action = @selector(copyDisplayedPin:);
        copyButton.enabled = pinCanLocate(pin);
        if (copyButton.enabled) copyButton.source = (id)pin.picture ?: pin.text;
        else copyButton.toolTip = label(@"请先显示贴图并完成隐私打码。",
                                         @"Show the pin and finish privacy redaction before copying.");
        pin.managerCopy = copyButton;
        [doc addSubview:copyButton];
        more.bezelStyle = NSBezelStyleRounded;
        more.title = @"⋯";
        more.toolTip = more.accessibilityLabel = label(@"定位、锁定、穿透与分组", @"Locate, lock, click through and group");
        more.target = more;
        more.action = @selector(openPinCommands:);
        [doc addSubview:more];
        button(doc, NSMakeRect(482, y + 16, 72, 30), label(@"关闭", @"Close"), pin, @selector(closePin:));
        NSBox *rule = [[NSBox alloc] initWithFrame:NSMakeRect(17, y + 60, 534, 1)];
        rule.boxType = NSBoxSeparator;
        [doc addSubview:rule];
        y += 62;
    }
}
- (void)refresh {
    pinEndLocation(self);
    if (!self.manager.visible || self.refreshing) return;
    self.refreshing = YES;
    dispatch_async(dispatch_get_main_queue(), ^{
        self.refreshing = NO;
        if (self.manager.visible) [self renderList];
    });
}
- (void)showManager:(id)sender {
    if (!self.manager) [self makeManager];
    [self renderList];
    if (!self.manager.screen) [self.manager center];
    [self.manager makeKeyAndOrderFront:nil];
    self.managerOpen = YES;
}
- (void)showOpenPins {
    self.pages.selectedSegment = 0;
    [self.openGroup selectItemAtIndex:0];
    self.managerHint = nil;
    [self showManager:nil];
    [self.list.documentView scrollPoint:NSZeroPoint];
}
- (void)report:(NSString *)message {
    [self showManager:nil];
    self.message.textColor = NSColor.systemRedColor;
    self.message.stringValue = message;
    self.message.toolTip = message;
}
- (void)hideAll:(id)sender {
    self.hiddenThrough = self.latestTicket;
    for (RSPinPanel *pin in self.pins) [pin orderOut:nil];
    [self refresh];
}
- (void)showAll:(id)sender {
    self.hiddenThrough = 0;
    for (RSPinPanel *pin in self.pins) [pin orderFrontRegardless];
    [self refresh];
}
- (void)restoreAll:(id)sender {
    self.hiddenThrough = 0;
    for (RSPinPanel *pin in self.pins) [pin recover:nil];
    [self refresh];
}
- (void)forgetClosed:(id)sender {
    [self.recent forgetGroup:AllPinGroups];
    [self refresh];
}
- (void)clearGroup:(id)sender {
    if (self.confirming || self.manager.attachedSheet || self.recent.restoring ||
        self.recent.terminating) return;
    NSInteger group = sender == self.clearGroupButton ? self.closedGroup.indexOfSelectedItem - 1 : AllPinGroups;
    NSUInteger count = [self.recent entriesForGroup:group].count, revision = self.recent.revision;
    if (!count) {
        [self report:label(@"暂无最近关闭记录。", @"No recently closed pins.")];
        return;
    }
    NSAlert *alert = [NSAlert new];
    alert.messageText = [NSString stringWithFormat:label(@"清除最近关闭记录（%lu 条）？",
        @"Clear recently closed pins (%lu)?"), (unsigned long)count];
    alert.informativeText = [NSString stringWithFormat:label(
        @"%@ · 无法撤销。当前贴图和本机快照不受影响。",
        @"%@ · This cannot be undone. Open pins and local snapshots won't change."),
        group == AllPinGroups ? label(@"所有分组", @"All Groups") : groupTitle(group)];
    [alert addButtonWithTitle:label(@"取消", @"Cancel")];
    [alert addButtonWithTitle:label(@"清除", @"Clear")];
    self.confirming = YES;
    ++pendingPinEdits;
    @try {
        [alert beginSheetModalForWindow:self.manager completionHandler:^(NSModalResponse result) {
            self.confirming = NO;
            --pendingPinEdits;
            if (result != NSAlertSecondButtonReturn || self.recent.terminating) return;
            if (revision != self.recent.revision) {
                [self report:label(@"记录已变化，请重新确认。", @"Recently closed pins changed. Try again.")];
                return;
            }
            [self.recent forgetGroup:group];
            [self changePage:nil];
        }];
    } @catch (NSException *e) {
        self.confirming = NO;
        --pendingPinEdits;
        NSBeep();
    }
}
- (void)forgetRecord:(NSButton *)sender {
    if (self.confirming || self.manager.attachedSheet || self.recent.restoring ||
        self.pages.selectedSegment != 1 || sender.superview != self.list.documentView) return;
    if (![self.recent forget:sender.tag]) NSBeep();
    self.managerHint = nil;
    [self renderList];
}
- (void)reopenID:(NSInteger)recordID {
    int status = reopenClosedPin(self, recordID);
    if (status == PinNoClosedPin)
        [self report:label(@"无法直接恢复，请查看“最近关闭”。",
                           @"No pin to reopen directly. See Recently Closed.")];
    else if (status != PinOK)
        [self report:label(@"暂时无法恢复，请检查贴图数量、内存或稍后重试。",
                           @"Could not reopen. Check pin count and memory or retry later.")];
    else self.managerHint = nil;
}
- (void)reopenRecord:(NSButton *)sender {
    if (self.pages.selectedSegment != 1 ||
        (sender != self.latestButton && sender.superview != self.list.documentView)) return;
    [self reopenID:sender.tag];
}
- (void)reopenClosed:(id)sender {
    [self reopenID:self.recent.shortcutID];
}
- (void)closeAll:(id)sender {
    if (self.confirming || self.manager.attachedSheet || self.recent.restoring ||
        (!self.pins.count && !self.pending && !self.recent.count)) return;
    for (RSPinPanel *pin in self.pins) {
        [pin.input updateDirty];
        if (pin.input.dirty) { [pin resumeText]; return; }
    }
    [self showManager:nil];
    self.confirming = YES;
    NSAlert *alert = [NSAlert new];
    alert.messageText = label(@"关闭全部贴图？", @"Close all pins?");
    alert.informativeText = label(@"隐藏贴图也会关闭，最近关闭记录会清除。未保存的修改将丢失。",
                                  @"Hidden pins will close too. All recently closed pins and unsaved changes will be lost.");
    [alert addButtonWithTitle:label(@"取消", @"Cancel")];
    [alert addButtonWithTitle:label(@"关闭全部", @"Close All")];
    [alert beginSheetModalForWindow:self.manager completionHandler:^(NSModalResponse result) {
        self.confirming = NO;
        if (result != NSAlertSecondButtonReturn) return;
        // A delayed decode may still complete. Never recreate a closed pin.
        ++self.generation;
        [self forgetClosed:nil];
        for (RSPinPanel *pin in self.pins.copy) [pin finishCloseRemembering:NO];
        [self refresh];
    }];
}

- (Class)panelClass { return RSPinPanel.class; }
- (int)buildPanel:(RSPinPanel **)output text:(NSString *)text image:(CGImageRef)image
              png:(NSData *)png backing:(CGFloat)scale {
    NSUInteger cost = text.length * 2 + png.length;
    if (image) cost += CGImageGetBytesPerRow(image) * CGImageGetHeight(image);
    if (cost > pinSpaceAfterTrim(self,nil) || self.pins.count >= MaxPins) return PinLimit;
    RSPinPanel *panel = [[self.panelClass alloc] initWithContentRect:NSMakeRect(0, 0, 128, 64)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    if (!panel) return PinUnavailable;
    panel.cost = cost;
    panel.embeddedAdded = (int64_t)NSDate.date.timeIntervalSince1970;
    panel.releasedWhenClosed = NO;
    panel.restorable = NO;
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    panel.hasShadow = YES;
    panel.hidesOnDeactivate = NO;
    panel.floatingPanel = YES;
    panel.level = NSFloatingWindowLevel;
    panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                               NSWindowCollectionBehaviorFullScreenAuxiliary |
                               NSWindowCollectionBehaviorIgnoresCycle;
    panel.contentView = [[RSPinCanvas alloc] initWithFrame:panel.contentView.bounds];
    if (image) {
        NSSize pixels = NSMakeSize(CGImageGetWidth(image), CGImageGetHeight(image));
        panel.png = png;
        panel.picture = [[NSImage alloc] initWithCGImage:image size:pixels];
        if (!panel.picture) return PinInvalid;
        panel.natural = NSMakeSize(pixels.width / scale, pixels.height / scale);
    } else {
        [panel setPlainText:text];
    }
    *output = panel;
    return PinOK;
}
- (int)buildPanel:(RSPinPanel **)output text:(NSString *)text image:(CGImageRef)image
              png:(NSData *)png screen:(NSScreen *)screen {
    if (!screen) return PinNoScreen;
    return [self buildPanel:output text:text image:image png:png backing:MAX(1,screen.backingScaleFactor)];
}
- (int)presentText:(NSString *)text image:(CGImageRef)image png:(NSData *)png
            ticket:(NSUInteger)ticket document:(RSEPinDocument *)document requireVisible:(BOOL)requireVisible {
    NSScreen *screen = pointerScreen();
    RSPinPanel *panel = nil;
    int status = [self buildPanel:&panel text:text image:image png:png screen:screen];
    if (status != PinOK) return status;
    if (!pinMakeRoom(self,nil,panel.cost)) return PinLimit;
    if (document) pinAttachDocument(panel,document,pinAvailable(self,nil));
    NSRect work = screen.visibleFrame;
    CGFloat offset = ((NSInteger)(self.pins.count % 7) - 2) * 22;
    CGFloat zoom = MIN(1, MIN(.58 * work.size.width / panel.natural.width,
                              .58 * work.size.height / panel.natural.height));
    NSPoint center = NSMakePoint(NSMidX(work) + offset, NSMidY(work) - offset);
    [panel placeAt:center screen:screen zoom:zoom];
    BOOL committed = NO;
    @try {
        [self.pins addObject:panel];
        if (ticket > self.hiddenThrough) [panel orderFrontRegardless];
        if (requireVisible && (!panel.visible || ![self.pins containsObject:panel])) return PinUnavailable;
        [self refresh];
        committed = YES;
        return PinOK;
    } @finally {
        if (!committed) {
            [self.pins removeObjectIdenticalTo:panel];
            [panel orderOut:nil];
            [panel close];
        }
    }
}
- (int)publishBatch:(NSArray<RSPreparedPin *> *)ready display:(NSNumber *)display
             ticket:(NSUInteger)ticket generation:(NSUInteger)generation {
    if (!ready.count || ready.count > MaxPins - self.pins.count) return PinLimit;
    NSScreen *screen = nil;
    for (NSScreen *candidate in NSScreen.screens) {
        if ([candidate.deviceDescription[@"NSScreenNumber"] isEqual:display]) {
            screen = candidate;
            break;
        }
    }
    if (!screen) screen = pointerScreen();
    if (!screen) return PinNoScreen;
    NSMutableArray<RSPinPanel *> *staged = [NSMutableArray arrayWithCapacity:ready.count];
    BOOL committed = NO;
    @try {
        NSUInteger total = 0;
        for (RSPreparedPin *item in ready) {
            RSPinPanel *panel = nil;
            int status = [self buildPanel:&panel text:nil image:(__bridge CGImageRef)item.pixels
                                    png:item.png screen:screen];
            if (status != PinOK) return status;
            [staged addObject:panel];
            total += panel.cost;
            CGFloat zoom = 0;
            NSRect frame = batchFrame(screen.visibleFrame, staged.count - 1, ready.count,
                                      panel.natural, &zoom);
            if (NSIsEmptyRect(frame)) return PinNoScreen;
            panel.zoom = zoom;
            [panel setFrame:frame display:NO];
        }
        // No window is visible yet. An old text pin may have been edited
        // while ImageIO ran. Recheck the complete batch against current cost.
        if (generation != self.generation || ![self canReplace:nil cost:total]) return PinLimit;
        [self.pins addObjectsFromArray:staged];
        if (ticket > self.hiddenThrough) {
            for (RSPinPanel *panel in staged) [panel orderFrontRegardless];
        }
        committed = YES;
        return PinOK;
    } @catch (NSException *error) {
        return PinUnavailable;
    } @finally {
        if (!committed) {
            [self.pins removeObjectsInArray:staged];
            for (RSPinPanel *panel in staged) {
                @try { [panel orderOut:nil]; [panel close]; } @catch (NSException *error) {}
            }
        }
    }
}
- (int)queueBatch:(const RSPinImageInput *)images count:(size_t)count {
    int status = checkBatch(images, count);
    if (status != PinOK) return status;
    // One batch exclusively owns the shared decoder budget until it either
    // publishes or rolls back. Never let two decoded batches pile up on main.
    if (self.pending || self.confirming || self.pins.count + count > MaxPins) return PinLimit;
    NSScreen *screen = pointerScreen();
    if (!screen) return PinNoScreen;
    NSNumber *display = screen.deviceDescription[@"NSScreenNumber"];
    if (self.textImageBudget >= MaxResident - self.recent.cost) return PinLimit;
    NSUInteger remaining = MaxResident - self.recent.cost - self.textImageBudget;
    for (RSPinPanel *panel in self.pins) {
        if (panel.cost >= remaining) return PinLimit;
        remaining -= panel.cost;
    }
    NSMutableArray<NSData *> *inputs = [NSMutableArray arrayWithCapacity:count];
    for (size_t i = 0; i < count; ++i)
        [inputs addObject:[NSData dataWithBytes:images[i].bytes length:images[i].length]];
    NSUInteger generation = self.generation, ticket = ++self.latestTicket;
    self.batchActive = YES;
    ++self.pending;
    ++pendingPinEdits;
    dispatch_async(pinDecoder(), ^{
        @autoreleasepool {
            NSArray<RSPreparedPin *> *ready = nil;
            @try { ready = prepareBatch(inputs, remaining); } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                @try {
                    if (generation != self.generation) return;
                    int result = ready.count == count
                        ? [self publishBatch:ready display:display ticket:ticket generation:generation]
                        : PinInvalid;
                    if (result != PinOK) {
                        [self report:label(@"整组贴图未添加。请检查静态图片格式、大小及可用空间。",
                            @"No pins added. Check the image formats, sizes and available space.")];
                    }
                } @finally {
                    --pendingPinEdits;
                    --self.pending;
                    self.batchActive = NO;
                    [self refresh];
                }
            });
        }
    });
    [self refresh];
    return PinOK;
}
- (int)addText:(NSString *)text {
    if (text.length > MaxText) return PinTooLarge;
    if (!validPinText(text)) return PinInvalid;
    if (self.confirming || self.batchActive || self.pins.count + self.pending >= MaxPins) return PinLimit;
    return [self presentText:text image:NULL png:nil ticket:++self.latestTicket document:nil requireVisible:NO];
}
- (int)queueImage:(NSData *)data allowOther:(BOOL)allowOther {
    if (!data.length) return PinInvalid;
    if (data.length > MaxEncoded) return PinTooLarge;
    if (self.confirming || self.batchActive || self.pending >= MaxPending || self.pins.count + self.pending >= MaxPins)
        return PinLimit;
    if (!pointerScreen()) return PinNoScreen;
    NSUInteger generation = self.generation;
    NSUInteger ticket = ++self.latestTicket;
    ++self.pending;
    [self refresh];
    dispatch_async(pinDecoder(), ^{
        @autoreleasepool {
            NSData *png = nil;
            CGImageRef image = NULL;
            @try {
                image = decodeImage(data, allowOther, &png);
            } @catch (NSException *exception) {}
            // Transfer the +1 image to exactly one main-queue completion.
            dispatch_async(dispatch_get_main_queue(), ^{
                --self.pending;
                @try {
                    if (generation == self.generation) {
                        int result = image ? [self presentText:nil image:image png:png ticket:ticket
                                                     document:nil requireVisible:NO] : PinInvalid;
                        if (result != PinOK)
                            [self report:label(@"无法贴图，请使用较小的静态图片或关闭其他贴图。",
                                               @"Could not pin the image. Try a smaller still image or close other pins.")];
                    }
                } @finally {
                    if (image) CGImageRelease(image);
                    [self refresh];
                }
            });
        }
    });
    return PinOK;
}
@end

#import "macos_pin_session.h"
#import "macos_pin_resume.h"

static BOOL pinCanDuplicate(RSPinPanel *pin) {
    RSPinShelf *owner = shelf();
    RSPinCanvas *view = (RSPinCanvas *)pin.contentView;
    if (!pin || ![owner.pins containsObject:pin] || !resumeIdle(owner) || resumePending ||
        !pin.visible || pin.finishingPin || pin.working || pin.input || pin.editingAccess ||
        pin.comparison || pin.locked || pin.ignoresMouseEvents || pin.redacting || pin.privacy.current ||
        pin.attachedSheet || pin.scan || ![view isKindOfClass:RSPinCanvas.class] || view.tool ||
        view.find || view.textTracking || view.readingRequest || view.reading) return NO;
    return pin.text ? !pin.picture && !pin.png && !pin.history.document : pin.picture && pin.png.length;
}

// Only the committed content crosses this boundary. The flattened CGImage
// and optional immutable attachment are safe to reference from both panels.
// The NSImage, undo stacks, OCR state and editor access belong to one pin.
static int pinDuplicate(RSPinPanel *pin) {
    RSPinShelf *owner = shelf();
    NSUInteger generation = owner.generation, epoch = pin.contentEpoch;
    if (owner.pins.count >= MaxPins) return PinLimit;
    RSEPinDocument *document = pin.history.document;
    if (document && !pinLayerBase(pin)) return PinInvalid;
    NSData *png = pin.png;
    __attribute__((objc_precise_lifetime)) RSSessionPin *snapshot = sessionCaptureOne(pin);
    if (!snapshot) return PinInvalid;
    RSSessionLayout m = snapshot.layout;
    CGImageRef image = (__bridge CGImageRef)snapshot.pixels;
    if (image && (CGImageGetWidth(image) != pin.picture.size.width ||
                  CGImageGetHeight(image) != pin.picture.size.height)) return PinInvalid;
    NSUInteger cost = image ? pinReplacementCost(image,png.length) : snapshot.text.length*2;
    if (!cost || !isfinite(m.backing) || m.backing < 1 || m.backing > 8 ||
        !isfinite(m.zoom) || m.zoom <= 0 || m.zoom > 5) return PinInvalid;
    // Reserve the complete copy or nothing. In particular, making a new
    // pin may not evict an editable layer from an existing pin's undo stack.
    if (cost + document.cost > pinAvailable(owner,nil)) return PinLimit;
    NSRect work = pin.editorBounds, frame = pin.frame;
    if (NSIsEmptyRect(work)) return PinNoScreen;
    NSPoint center = NSMakePoint(m.x + (NSMaxX(frame)+24 <= NSMaxX(work) ? 24 : -24),
                                 m.y + (NSMinY(frame)-24 >= NSMinY(work) ? -24 : 24));
    BOOL (^current)(void) = ^BOOL{
        return owner == pinShelf && generation == owner.generation && epoch == pin.contentEpoch &&
            pin.png == png && pin.history.document == document && pinCanDuplicate(pin);
    };
    RSPinPanel *panel = nil;
    BOOL committed = NO;
    @try {
        int status = [owner buildPanel:&panel text:snapshot.text image:image png:png backing:m.backing];
        if (status != PinOK) return status;
        if (document) pinAttachDocument(panel,document,pinAvailable(owner,nil));
        if (panel.history.document != document) return PinLimit;
        panel.pinGroup = m.group;
        panel.alphaValue = m.opacity;
        panel.compact = pin.compact;
        panel.zoom = MIN(m.zoom,MIN(NSWidth(work)/panel.natural.width,NSHeight(work)/panel.natural.height));
        [panel setFrame:pinFrame(panel.natural,panel.zoom,center,work,panel.compact) display:NO];
        if (!current()) return PinUnavailable;
        if (owner.pins.count >= MaxPins || panel.cost > pinAvailable(owner,nil)) return PinLimit;
        [owner.pins addObject:panel];
        [panel orderFrontRegardless];
        if (!panel.visible || ![owner.pins containsObject:panel] || !current()) return PinUnavailable;
        if (pin.keyWindow) [panel makeKeyWindow];
        if (!current() || !panel.visible || ![owner.pins containsObject:panel]) return PinUnavailable;
        [owner refresh];
        committed = YES;
        return PinOK;
    } @finally {
        if (!committed && panel) {
            [owner.pins removeObjectIdenticalTo:panel];
            [panel orderOut:nil];
            [panel close];
        }
    }
}

#import "macos_pin_embedded.h"

// Unlike quitting, disabling would remove the controls for hidden and
// click-through pins. Do not instantiate a shelf or load startup preferences.
static NSUInteger clipboardPinRequests;
bool rustshot_pins_idle(void) {
    return NSThread.isMainThread && !clipboardPinRequests && !resumePending &&
        !pinDirectQueued && !pinDirectRunning && !pinShelf.pins.count &&
        !pinShelf.managerOpen && !pinShelf.manager.visible && !pinShelf.textImageBudget &&
        resumeIdle(pinShelf);
}

int rustshot_macos_pin_png(const uint8_t *bytes, size_t length) {
    if (![NSThread isMainThread]) return PinMainThread;
    if (!bytes || length < 8 || memcmp(bytes, "\x89PNG\r\n\x1a\n", 8)) return PinInvalid;
    if (length > MaxEncoded) return PinTooLarge;
    @autoreleasepool {
        @try {
            return [shelf() queueImage:[NSData dataWithBytes:bytes length:length] allowOther:NO];
        } @catch (NSException *exception) { return PinUnavailable; }
    }
}

int rustshot_macos_pin_document(CGImageRef image, NSData *png, RSEPinDocument *document, BOOL sensitive) {
    if (!NSThread.isMainThread) return PinMainThread;
    @autoreleasepool {
        @try {
            if (png.length > MaxEncoded) return PinTooLarge;
            // The editor already rendered independent pixels and encoded
            // their PNG off the main thread. Return success only after the
            // actual panel is visible, so failure never loses the canvas.
            const uint8_t *bytes = png.bytes;
            if (png.length < 24 || memcmp(bytes,"\x89PNG\r\n\x1a\n\0\0\0\rIHDR",16)) return PinInvalid;
            uint32_t width, height;
            memcpy(&width,bytes+16,4);
            memcpy(&height,bytes+20,4);
            NSUInteger w = CFSwapInt32BigToHost(width), h = CFSwapInt32BigToHost(height);
            if (!image || w != CGImageGetWidth(image) || h != CGImageGetHeight(image)) return PinInvalid;
            NSUInteger cost = pinReplacementCost(image,png.length);
            if (!cost) return PinTooLarge;
            RSPinShelf *owner = shelf();
            if (owner.confirming || owner.batchActive || owner.pending || owner.recent.terminating ||
                owner.recent.restoring || owner.pins.count >= MaxPins || cost > pinSpaceAfterTrim(owner,nil))
                return PinLimit;
            return [owner presentText:nil image:image png:png ticket:++owner.latestTicket
                              document:sensitive ? nil : document requireVisible:YES];
        } @catch (NSException *exception) { return PinUnavailable; }
    }
}

int rustshot_macos_pin_image(const uint8_t *bytes, size_t length) {
    if (![NSThread isMainThread]) return PinMainThread;
    if (!bytes || !length) return PinInvalid;
    if (length > MaxEncoded) return PinTooLarge;
    @autoreleasepool {
        @try {
            return [shelf() queueImage:[NSData dataWithBytes:bytes length:length] allowOther:YES];
        } @catch (NSException *exception) { return PinUnavailable; }
    }
}

// The caller owns one retained, detached payload. The serial decoder never
// consults the shelf, a screen, the pasteboard, or any file or application.
static RSPreparedPin *pinPreparePreview(NSData *data) {
    if (!data.length || data.length > MaxPreviewBytes) return nil;
    NSData *png = nil;
    id pixels = CFBridgingRelease(decodePinImage(data,YES,&png,MaxResident,YES));
    if (!pixels || !png.length) return nil;
    RSPreparedPin *ready = [RSPreparedPin new];
    ready.pixels = pixels;
    ready.png = png;
    return ready;
}

int rustshot_macos_prepare_preview_image(const uint8_t *bytes, size_t length, void **out) {
    if (!out) return PinInvalid;
    *out = NULL;
    if (!bytes || !length) return PinInvalid;
    if (length > MaxPreviewBytes) return PinTooLarge;
    if (NSThread.isMainThread) return PinUnavailable;
    dispatch_sync(pinDecoder(), ^{
        @autoreleasepool {
            @try {
                RSPreparedPin *ready = pinPreparePreview([NSData dataWithBytes:bytes length:length]);
                if (ready) *out = (__bridge_retained void *)ready;
            } @catch (NSException *exception) {}
        }
    });
    return *out ? PinOK : PinInvalid;
}

void rustshot_macos_release_preview_image(void *image) {
    @autoreleasepool {
        if (image) (void)CFBridgingRelease(image);
    }
}

// Publish synchronously, after the caller's final check of the original row.
// Reserve the whole raster without evicting other pins' undo documents. On
// failure discard this provisional panel without recording a closed pin.
static int pinPublishPreview(RSPreparedPin *ready, const NSRect *image, NSRect work,
                             CGFloat backing, BOOL edit) {
    if (!NSThread.isMainThread) return PinMainThread;
    if (!ready.pixels || !ready.png.length) return PinInvalid;
    if (!(backing >= 1 && backing <= 8)) return PinNoScreen;
    RSPinShelf *owner = shelf();
    if (!resumeIdle(owner) || resumePending || owner.pins.count >= MaxPins ||
        (edit && rustshot_macos_editor_active())) return PinLimit;
    CGImageRef pixels = (__bridge CGImageRef)ready.pixels;
    NSUInteger cost = pinReplacementCost(pixels,ready.png.length);
    if (!cost) return PinInvalid;
    if (cost > pinAvailable(owner,nil)) return PinLimit;
    NSUInteger generation = owner.generation, ticket = ++owner.latestTicket;
    RSPinPanel *panel = nil;
    BOOL committed = NO;
    @try {
        int status = [owner buildPanel:&panel text:nil image:pixels png:ready.png backing:backing];
        if (status) return status;
        CGFloat zoom = 0;
        NSRect frame = pinPreviewLayout(work,image,panel.natural,owner.pins.count,&zoom);
        if (NSIsEmptyRect(frame) || !(zoom > 0)) return PinNoScreen;
        panel.zoom = zoom;
        [panel setFrame:frame display:NO];
        if (owner != pinShelf || generation != owner.generation || ticket <= owner.hiddenThrough ||
            !resumeIdle(owner) || resumePending || owner.pins.count >= MaxPins ||
            panel.cost > pinAvailable(owner,nil)) return PinLimit;
        [owner.pins addObject:panel];
        [panel orderFrontRegardless];
        if (!panel.visible || ![owner.pins containsObject:panel] ||
            generation != owner.generation || ticket <= owner.hiddenThrough) return PinUnavailable;
        [owner refresh];
        if (edit && [panel beginImageEdit]) return PinUnavailable;
        committed = YES;
        return PinOK;
    } @finally {
        if (!committed && panel) {
            panel.editingAccess.revoked = YES;
            [owner.pins removeObjectIdenticalTo:panel];
            [panel orderOut:nil];
            [panel close];
            [owner refresh];
        }
    }
}

int rustshot_macos_pin_preview_image(void *ready, const double *frame, bool edit) {
    if (!NSThread.isMainThread) return PinMainThread;
    if (!ready) return PinInvalid;
    @autoreleasepool {
        @try {
            NSScreen *screen = nil;
            NSRect image = NSZeroRect;
            if (frame) {
                image = NSMakeRect(frame[0],frame[1],frame[2],frame[3]);
                if (!pinValidPreviewRect(image)) return PinInvalid;
                // Do not silently reveal the image on the pointer's display
                // if the original monitor vanished while decoding.
                CGFloat best = 0;
                for (NSScreen *candidate in NSScreen.screens) {
                    CGFloat overlap = pinPreviewOverlap(image,candidate.visibleFrame);
                    if (overlap > best) { best = overlap; screen = candidate; }
                }
            } else {
                screen = pointerScreen();
            }
            if (!screen) return PinNoScreen;
            return pinPublishPreview((__bridge RSPreparedPin *)ready,frame ? &image : NULL,
                                     screen.visibleFrame,screen.backingScaleFactor,edit);
        } @catch (NSException *exception) { return PinUnavailable; }
    }
}

int rustshot_macos_pin_images(const RSPinImageInput *images, size_t count) {
    if (![NSThread isMainThread]) return PinMainThread;
    @autoreleasepool {
        @try { return [shelf() queueBatch:images count:count]; }
        @catch (NSException *error) { return PinUnavailable; }
    }
}

int rustshot_macos_pin_text(const uint8_t *bytes, size_t length) {
    if (![NSThread isMainThread]) return PinMainThread;
    if (!bytes || !length) return PinInvalid;
    if (length > MaxText) return PinTooLarge;
    @autoreleasepool {
        @try {
            NSString *text = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
            return [shelf() addText:text];
        } @catch (NSException *exception) { return PinUnavailable; }
    }
}

static int pinClipboardItem(NSPasteboard *board, NSInteger version, NSUInteger generation) {
    if (!board || board.changeCount != version) return PinNoClipboard;
    NSArray<NSPasteboardType> *types = board.types;
    if ([types containsObject:@"org.nspasteboard.ConcealedType"] ||
        [types containsObject:@"org.nspasteboard.TransientType"] ||
        [types containsObject:@"com.agilebits.onepassword"] ||
        [types containsObject:NSPasteboardTypeFileURL]) return PinInvalid;
    NSArray<NSPasteboardItem *> *items = board.pasteboardItems;
    if (board.changeCount != version || !items.count) return PinNoClipboard;
    if (items.count != 1) return PinInvalid;
    NSPasteboardItem *item = items.firstObject;
    NSPasteboardType type = [item availableTypeFromArray:rasterTypes()];
    if (type) {
        NSData *data = [item dataForType:type];
        if (!data || board.changeCount != version) return PinNoClipboard;
        if (shelf().generation != generation) return PinOK;
        if (data.length > MaxEncoded) return PinTooLarge;
        return [shelf() queueImage:[data copy] allowOther:![type isEqualToString:NSPasteboardTypePNG]];
    }
    if (![item.types containsObject:NSPasteboardTypeString]) return PinInvalid;
    NSString *text = [item stringForType:NSPasteboardTypeString];
    if (!text || board.changeCount != version) return PinNoClipboard;
    if (shelf().generation != generation) return PinOK;
    return [shelf() addText:text];
}

int rustshot_macos_pin_clipboard(void) {
    if (![NSThread isMainThread]) return PinMainThread;
    @autoreleasepool {
        @try {
            NSPasteboard *board = NSPasteboard.generalPasteboard;
            if (!board) return PinNoClipboard;
            NSInteger version = board.changeCount;
            NSUInteger generation = shelf().generation;
            // Leave the host menu callback before asking AppKit for data.
            // A system privacy prompt may run a nested application event loop.
            ++clipboardPinRequests;
            dispatch_async(dispatch_get_main_queue(), ^{
                int status = PinNoClipboard;
                @try {
                    if (shelf().generation == generation)
                        status = pinClipboardItem(board, version, generation);
                } @catch (NSException *exception) {}
                @finally { --clipboardPinRequests; }
                if (shelf().generation != generation) return;
                if (status == PinNoClipboard)
                    [shelf() report:label(@"剪贴板已变化或无法读取。请确认访问权限，再重新复制。",
                        @"Clipboard changed or unavailable. Check pasteboard access and copy again.")];
                else if (status != PinOK)
                    [shelf() report:label(@"请选择一张较小的静态图片或一段普通文本。",
                        @"Copy one small still image or a plain text selection.")];
            });
            return PinOK;
        } @catch (NSException *exception) { return PinNoClipboard; }
    }
}

int rustshot_macos_pin_command(int command) {
    if (![NSThread isMainThread]) return PinMainThread;
    @autoreleasepool {
        @try {
            switch (command) {
                case 0: [shelf() showManager:nil]; break;
                case 1: [shelf() hideAll:nil]; break;
                case 2: [shelf() showAll:nil]; break;
                case 3: [shelf() restoreAll:nil]; break;
                case 4: [shelf() closeAll:nil]; break;
                case 5: return reopenClosedPin(shelf(), shelf().recent.shortcutID);
                case 6: [shelf() forgetClosed:nil]; break;
                default: return PinInvalid;
            }
            return PinOK;
        } @catch (NSException *exception) { return PinUnavailable; }
    }
}

// GPUI's Windows context popups require HWNDs. Let AppKit track this compact
// menu after GPUI releases its event borrow. A dismissal still completes once.
@interface RSPinChoice : NSObject
@property(nonatomic) NSInteger selected;
@end
@implementation RSPinChoice
- (void)selectItem:(NSMenuItem *)item { self.selected = item.tag; }
@end

typedef struct { size_t count, images, texts, files; } RSHistorySummary;

static NSString *historyHeading(RSHistorySummary s) {
    if (s.count < 2) return nil;
    NSString *format = label(@"已选 %zu 项 · 按选择顺序", @"%zu selected · Selection order");
    if (s.images == s.count)
        format = label(@"已选 %zu 张图片 · 按选择顺序", @"%zu images · Selection order");
    else if (s.texts == s.count)
        format = label(@"已选 %zu 条文字 · 按选择顺序", @"%zu text items · Selection order");
    else if (s.files == s.count)
        format = label(@"已选 %zu 条文件记录 · 按选择顺序", @"%zu file items · Selection order");
    else if ((s.images > 0) + (s.texts > 0) + (s.files > 0) > 1)
        format = label(@"混合选择 %zu 项 · 按选择顺序", @"%zu mixed items · Selection order");
    return [NSString stringWithFormat:format,s.count];
}

static NSString *historySymbol(uint64_t action) {
    switch (action) {
        case 1: return @"doc.on.doc";
        case 1ull << 30: return @"doc.on.clipboard";
        case 1024: return @"star";
        case 4096: return @"folder";
        case 64: case 256: return @"pin";
        case 128: return @"pin.slash";
        case 512: return @"trash";
        default: return nil;
    }
}

// Display-only metadata never creates commands. Keep the same allowlist
// and tag values across the application menu and the history menu.
static NSMenu *historyItemMenu(RSPinChoice *choice, uint64_t actions, uint64_t submenu,
                               NSString *name, NSString *domain, RSHistorySummary summary) {
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@""];
    NSString *heading = historyHeading(summary);
    if (heading) {
        NSMenuItem *caption = menuAction(menu,heading,nil,NULL);
        caption.enabled = NO;
    }
    NSMenu *tools = [[NSMenu alloc] initWithTitle:label(@"图片工具", @"Image Tools")];
    void (^add)(uint64_t, NSString *, NSString *) = ^(uint64_t tag, NSString *zh, NSString *en) {
        if (!(actions & tag)) return;
        NSMenuItem *item = menuAction((submenu & tag) ? tools : menu, label(zh, en),
                                      choice, @selector(selectItem:));
        item.tag = tag;
        NSString *symbol = historySymbol(tag);
        if (symbol) item.image = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:nil];
    };
    BOOL textSubset = summary.texts && summary.texts < summary.count;
    add(1, @"复制", @"Copy");
    if (name.length) {
        add(1u << 30, [NSString stringWithFormat:@"粘贴到 %@  ⌘↩",name],
            [NSString stringWithFormat:@"Paste to %@  ⌘↩",name]);
    }
    add(1024, @"收藏到总目录", @"Save to Favorites");
    add(4096, @"选择收藏夹…", @"Save to Folder…");
    add(64, @"置顶", @"Move to Top");
    add(128, @"取消置顶", @"Unpin from Top");
    add(256, @"切换置顶", @"Toggle Pin to Top");
    NSInteger primary = menu.numberOfItems;
    if (textSubset) {
        add(8, [NSString stringWithFormat:@"仅复制文字（%zu 项）",summary.texts],
            [NSString stringWithFormat:@"Copy Text Only (%zu)",summary.texts]);
    } else {
        add(8, @"复制为纯文本", @"Copy as Plain Text");
    }
    if (name.length) {
        if (textSubset) {
            add(1u << 31, [NSString stringWithFormat:@"仅粘贴文字（%zu 项）到 %@  ⇧⌘↩",summary.texts,name],
                [NSString stringWithFormat:@"Paste Text Only (%zu) to %@  ⇧⌘↩",summary.texts,name]);
        } else {
            add(1u << 31, [NSString stringWithFormat:@"粘贴纯文本到 %@  ⇧⌘↩",name],
                [NSString stringWithFormat:@"Paste Plain Text to %@  ⇧⌘↩",name]);
        }
    }
    add(16, @"逆序复制", @"Copy in Reverse Order");
    if (name.length) {
        add(1ull << 32, [NSString stringWithFormat:@"逆序粘贴到 %@",name],
            [NSString stringWithFormat:@"Paste in Reverse Order to %@",name]);
    }
    if (domain.length) {
        add(1ull << 41, [NSString stringWithFormat:@"打开网址  %@",domain],
            [NSString stringWithFormat:@"Open URL  %@",domain]);
    }
    add(536870912, @"文本操作…", @"Text Actions…");
    add(1ull << 43, @"贴为文本悬浮窗", @"Pin Editable Text");
    add(33554432, @"连续粘贴…", @"Paste Queue…");
    add(67108864, @"预览视频…", @"Preview Video…");
    add(134217728, @"预览文本文件…", @"Preview Text File…");
    add(1ull << 35, @"选择文件预览…", @"Choose File to Preview…");
    add(268435456, @"查看图片…", @"View Image…");
    add(1ull << 42, @"将图片副本保存到历史…", @"Save Image Copy to History…");
    add(2, @"贴到屏幕", @"Pin to Screen");
    add(32768, @"多图贴到屏幕", @"Pin Selected Images");
    add(4, @"标注图片…", @"Annotate Image…");
    add(1048576, @"调整大小与格式…", @"Resize and Convert…");
    add(4194304, @"对比图片…", @"Compare Images…");
    add(65536, @"拼图与 GIF…", @"Combine Images or Create GIF…");
    add(2097152, @"查看大图…", @"View Full Image…");
    add(8388608, @"分割图片…", @"Split Image…");
    add(1ull << 36, @"取色与测量…", @"Pick Color and Measure…");
    add(1ull << 37, @"识别条码…", @"Read Barcodes…");
    add(1ull << 40, @"识别表格…", @"Recognize Table…");
    add(2048, @"识别文字并收藏…", @"Recognize Text and Save to Favorites…");
    add(262144, @"复制为 GIF", @"Copy as GIF");
    add(524288, @"转为 PDF…", @"Export as PDF…");
    add(16777216, @"批量导出…", @"Batch Export…");
    if (tools.numberOfItems && (submenu & (1ull << 38)))
        [tools addItem:NSMenuItem.separatorItem];
    add(1ull << 38, @"自定义图片菜单…", @"Customize Image Menu…");
    if (tools.numberOfItems)
        [menu addItemWithTitle:tools.title action:NULL keyEquivalent:@""].submenu = tools;
    if (summary.count > 1) {
        add(131072, @"在 Finder 中显示首项", @"Show First Item in Finder");
        add(1ull << 33, @"打开首项文件夹", @"Open Folder of First Item");
    } else {
        add(131072, @"在 Finder 中显示", @"Show in Finder");
        add(1ull << 33, @"打开文件夹", @"Open Folder");
    }
    add(32, @"编辑内容…", @"Edit Content…");
    add(8192, @"按行拆分", @"Split by Line");
    add(16384, @"按文件拆分", @"Split by File");
    add(1ull << 39, @"发送到设备…", @"Send to Device…");
    add(1ull << 34, @"导出为收藏文件…", @"Export as Favorites File…");
    if (primary > (heading ? 1 : 0) && menu.numberOfItems > primary)
        [menu insertItem:NSMenuItem.separatorItem atIndex:primary];
    if ((actions & 512) && menu.numberOfItems > (heading ? 1 : 0))
        [menu addItem:NSMenuItem.separatorItem];
    add(512, @"删除", @"Delete");
    return menu;
}

typedef void (*PinMenuReply)(void *, uint64_t);
bool rustshot_macos_pin_menu(uint64_t actions, uint64_t submenu, const uint8_t *target, size_t targetLen,
                            const uint8_t *site, size_t siteLen, RSHistorySummary summary,
                            void *context, PinMenuReply reply) {
    if (![NSThread isMainThread] || !reply) return false;
    @autoreleasepool {
        NSString *name = target && targetLen && targetLen <= 1024
            ? [[NSString alloc] initWithBytes:target length:targetLen encoding:NSUTF8StringEncoding] : nil;
        NSString *domain = site && siteLen && siteLen <= 260
            ? [[NSString alloc] initWithBytes:site length:siteLen encoding:NSASCIIStringEncoding] : nil;
        NSPoint point = NSEvent.mouseLocation;
        dispatch_async(dispatch_get_main_queue(), ^{
            uint64_t selection = 0;
            @try {
                RSPinChoice *choice = [RSPinChoice new];
                NSMenu *menu = historyItemMenu(choice,actions,submenu,name,domain,summary);
                [menu popUpMenuPositioningItem:nil atLocation:point inView:nil];
                selection = (uint64_t)choice.selected;
            } @catch (NSException *exception) {}
            reply(context, selection);
        });
    }
    return true;
}

// Pure geometry and synthetic pixels only. Safe to run without a WindowServer.
static NSData *pinBatchFixture(CGFloat red, CGFloat blue) {
    CGContextRef ctx = pinBitmap(4, 3, NULL);
    if (!ctx) return nil;
    CGContextSetRGBFillColor(ctx, red, 0, blue, 1);
    CGContextFillRect(ctx, CGRectMake(0,0,4,3));
    CGImageRef image = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!image) return nil;
    NSData *data = pngData(image);
    CGImageRelease(image);
    return data;
}

// Exercise the same detached history plans as the live panels without
// creating a window, accessing user data, or consulting the live shelf.
static int pinTextHistoryTest(void) {
    RSPinHistory *history = nil;
    NSString *text = @"original";
    for (NSUInteger i=1; i<=MaxPinSteps+2; ++i) {
        NSString *next = [NSString stringWithFormat:@"第 %lu 步\nSecond line 🗂️",(unsigned long)i];
        history = pinTextChange(history,RSNone,text,next,MaxResident);
        if (!history || history.future.count || history.past.count > MaxPinSteps) return 1;
        text = next;
    }
    if (history.past.count != MaxPinSteps) return 2;
    for (NSUInteger i=0; i<MaxPinSteps; ++i) {
        NSString *next = pinHistoryTarget(history,RSUndo).text;
        history = pinTextChange(history,RSUndo,text,next,MaxResident);
        if (!history || history.future.count != i+1 ||
            ![pinHistoryTarget(history,RSRedo).text isEqual:text]) return 3;
        text = next;
    }
    if (history.past.count || ![text isEqual:@"第 2 步\nSecond line 🗂️"] ||
        pinTextChange(history,RSNone,text,text,MaxResident) != history ||
        pinTextChange(history,RSRedo,text,@"wrong step",MaxResident)) return 4;
    for (NSUInteger i=0; i<3; ++i) {
        NSString *next = pinHistoryTarget(history,RSRedo).text;
        history = pinTextChange(history,RSRedo,text,next,MaxResident);
        if (!history || history.past.count != i+1) return 5;
        text = next;
    }
    if (![text isEqual:@"第 5 步\nSecond line 🗂️"] ||
        pinTextChange(history,RSNone,text,@" ",MaxResident) || history.future.count != MaxPinSteps-3) return 6;
    history = pinTextChange(history,RSNone,text,@"branch",MaxResident);
    if (!history || history.future.count || history.past.count != 4 ||
        ![pinHistoryTarget(history,RSUndo).text isEqual:text]) return 7;
    return 0;
}

static int pinHistoryBudgetTest(void) {
    // Reuse the same immutable strings to exercise the full logical byte
    // limit without allocating a separate megabyte per test step.
    NSString *a = [@"a" stringByPaddingToLength:MaxText withString:@"a" startingAtIndex:0];
    NSString *b = [@"b" stringByPaddingToLength:MaxText withString:@"b" startingAtIndex:0];
    RSPinHistory *history = nil;
    for (NSUInteger i=0; i<36; ++i) {
        history = pinTextChange(history,RSNone,i%2 ? a : b,i%2 ? b : a,MaxResident);
        if (!history || history.cost > MaxPinHistoryBytes + MaxText*2) return 1;
    }
    if (history.past.count != 32 || history.cost != MaxPinHistoryBytes + MaxText*2) return 2;
    NSString *target = pinHistoryTarget(history,RSUndo).text;
    if (pinTextChange(history,RSUndo,b,target,MaxText*4-1) || history.past.count != 32) return 3;
    history = pinTextChange(history,RSUndo,b,target,MaxText*4);
    if (!history || history.cost != MaxText*4 || history.past.count || history.future.count != 1) return 4;
    history = pinTextChange(history,RSRedo,target,pinHistoryTarget(history,RSRedo).text,MaxResident);
    return history.past.count == 1 && !history.future.count ? 0 : 5;
}

static RSPinHistory *pinHistoryDecode(RSPinHistory *history, RSPinOperation op,
                                     NSData *current, NSData *next, NSUInteger budget) {
    NSData *png = nil;
    CGImageRef image = decodeBounded(next,NO,&png,budget);
    if (!image) return nil;
    @try { return pinRasterChange(history,op,image,current,png,budget); }
    @finally { CGImageRelease(image); }
}

int rustshot_macos_pin_test_mark_pixels(void) {
    @autoreleasepool {
        uint8_t input[64][64][4], output[64][64][4];
        memset(input,255,sizeof(input));
        for (int y=0; y<64; ++y) {
            memset(input[y][20],0,4);
            memset(input[y][21],128,4);
        }
        CGContextRef bitmap = pinBitmap(64,64,input);
        if (!bitmap) return 1;
        id original = CFBridgingRelease(CGBitmapContextCreateImage(bitmap));
        CGContextRelease(bitmap);
        CGImageRef source = (__bridge CGImageRef)original;
        NSData *before = source ? pngData(source) : nil;
        if (!before || pinMarkColor(RSMarkHighlight,0) != 0xffd54f ||
            pinMarkColor(RSMarkStrike,0) != 0xff4b5c) return 2;
        NSArray *boxes = @[[NSValue valueWithRect:CGRectMake(.125,.625,.75,.25)],
                           [NSValue valueWithRect:CGRectMake(.5,.125,.375,.25)]];
        for (RSPinOperation op=RSMarkHighlight; op<=RSMarkStrike; ++op) @autoreleasepool {
            id marked = CFBridgingRelease(pinTextMark(source,boxes,op,0xff4b5c));
            if (!marked) return 3;
            CGImageRef image = (__bridge CGImageRef)marked;
            memset(output,0,sizeof(output));
            CGContextRef ctx = pinBitmap(64,64,output);
            if (!ctx) return 4;
            CGContextDrawImage(ctx,CGRectMake(0,0,64,64),image);
            CGContextRelease(ctx);
            NSUInteger changed[2] = {0,0};
            for (int y=0; y<64; ++y) for (int x=0; x<64; ++x) {
                if (output[y][x][3] != input[y][x][3] || (x == 20 && memcmp(input[y][x],output[y][x],4))) return 5;
                if (output[y][x][1] == input[y][x][1]) continue;
                BOOL top = y >= 8 && y < 24 && x >= 8 && x < 56;
                BOOL bottom = y >= 40 && y < 56 && x >= 32 && x < 56;
                if (!top && !bottom) return 6;
                ++changed[bottom ? 1 : 0];
                int local = y-(top ? 8 : 40);
                if ((op == RSMarkUnderline && local < 14) || (op == RSMarkWave && local < 10) ||
                    (op == RSMarkStrike && (local < 8 || local > 9))) return 7;
            }
            if (!changed[0] || !changed[1] || (op == RSMarkHighlight && changed[1] != 24*16) ||
                (op == RSMarkWave && changed[1] <= 24*2)) return 8;
            NSData *png = pngData(image);
            RSPinHistory *state = pinHistoryDecode(nil,op,before,png,MaxResident);
            if (!png || [png isEqual:before] || state.past.count != 1) return 9;
            state = pinHistoryDecode(state,RSUndo,png,state.past.lastObject.png,MaxResident);
            if (state.past.count || ![state.future.lastObject.png isEqual:png]) return 10;
            state = pinHistoryDecode(state,RSRedo,before,state.future.lastObject.png,MaxResident);
            if (state.future.count || ![state.past.lastObject.png isEqual:before]) return 11;
        }
        id invalid = CFBridgingRelease(pinTextMark(source,@[boxes[0],
            [NSValue valueWithRect:CGRectMake(.9,0,.5,.2)]],RSMarkWave,0xff4b5c));
        return invalid || ![pinHex(source,10,10) isEqual:@"#FFFFFF"] ? 12 : 0;
    }
}

int rustshot_macos_pin_test_adjustments(void) {
    @autoreleasepool {
        uint8_t rgba[] = {255,0,0,255, 0,0,0,0, 64,32,0,128, 0,255,0,255};
        CGContextRef bitmap = pinBitmap(2,2,rgba);
        if (!bitmap) return 1;
        id input = CFBridgingRelease(CGBitmapContextCreateImage(bitmap));
        CGContextRelease(bitmap);
        CGImageRef source = (__bridge CGImageRef)input;
        NSArray *top = @[[NSValue valueWithRect:CGRectMake(0,.5,1,.5)]];
        NSData *original = source ? pngData(source) : nil;
        if (!original) return 2;
        const RSPinOperation operations[] = {RSGray,RSInvert,RSLighter,RSDarker,RSMarkHits};
        for (NSUInteger i=0; i<5; ++i) @autoreleasepool {
            RSPinOperation op = operations[i];
            CGImageRef changed = op == RSMarkHits ? pinTextMark(source,top,RSMarkHighlight,RSPinFindYellow) :
                transformPin(source,op,CGRectZero);
            if (!changed) return 3;
            NSData *encoded = pngData(changed);
            CGImageRelease(changed);
            NSData *png = nil;
            CGImageRef decoded = decodeBounded(encoded,NO,&png,MaxResident);
            if (!decoded || ![png isEqual:encoded]) { if (decoded) CGImageRelease(decoded); return 4; }
            uint8_t result[16] = {0};
            CGContextRef target = pinBitmap(2,2,result);
            if (!target) { CGImageRelease(decoded); return 5; }
            CGContextDrawImage(target,CGRectMake(0,0,2,2),decoded);
            CGContextRelease(target);
            CGImageRelease(decoded);
            if (result[3] != 255 || result[7] || result[11] != 128 || result[15] != 255 ||
                result[4] || result[5] || result[6] || result[8]>128 || result[9]>128 || result[10]>128) return 6;
            if (op == RSGray && (result[0] != 77 || result[1] != 77 || result[2] != 77)) return 7;
            if (op == RSInvert && (result[0] || result[1]!=255 || result[2]!=255 || result[10]!=128)) return 8;
            if (op == RSLighter && (result[0]!=255 || result[1]!=25 || result[2]!=25)) return 9;
            if (op == RSDarker && (result[0]!=230 || result[1] || result[2])) return 10;
            if (op == RSMarkHits && (!result[1] || result[12] || result[13]!=255 || result[14])) return 11;
            RSPinHistory *state = pinHistoryDecode(pinProtectHistory(nil),op,original,png,MaxResident);
            if (!state.privacy.current || !state.past.lastObject.privatePixels) return 12;
            state = pinHistoryDecode(state,RSUndo,png,state.past.lastObject.png,MaxResident);
            if (!state.privacy.current || ![state.future.lastObject.png isEqual:png]) return 13;
            state = pinHistoryDecode(state,RSRedo,original,state.future.lastObject.png,MaxResident);
            if (!state.privacy.current || ![state.past.lastObject.png isEqual:original]) return 14;
        }
        CGImageRef redacted = rsPinRedact(source,top);
        CGImageRef edited = transformPin(redacted,RSInvert,CGRectZero);
        BOOL safe = edited && [pinHex(edited,0,0) isEqual:@"#FFFFFF"] && [pinHex(edited,1,0) isEqual:@"#FFFFFF"];
        if (edited) CGImageRelease(edited);
        if (redacted) CGImageRelease(redacted);
        return safe && [pinHex(source,0,0) isEqual:@"#FF0000"] ? 0 : 15;
    }
}

int rustshot_macos_pin_test_color_history(void) {
    @autoreleasepool {
        NSData *original = pinBatchFixture(1,0);
        NSData *png = nil;
        CGImageRef source = decodeImage(original,NO,&png);
        if (!source || png != original) { if (source) CGImageRelease(source); return 1; }
        RSPinTuning gray = pinTune((RSPinTuning){0},RSGray);
        CGImageRef a = renderPin(source,gray,CGRectZero);
        CGImageRef b = renderPin(source,pinTune(gray,RSInvert),CGRectZero);
        CGImageRelease(source);
        if (!a || !b) { if (a) CGImageRelease(a); if (b) CGImageRelease(b); return 2; }
        @try {
            NSData *normal = pngData(a), *inverse = pngData(b);
            if (!normal || !inverse) return 3;
            RSPinHistory *state = pinRasterChange(nil,RSGray,a,original,normal,MaxResident);
            if (!state || state.tuningBase != original || state.extraBaseBytes) return 4;
            // No valid plan can evict the base to squeeze in the immediate inverse.
            NSUInteger minimum = pinReplacementCost(b,inverse.length)+normal.length+original.length;
            if (pinRasterChange(state,RSInvert,b,normal,inverse,minimum-1) ||
                state.past.firstObject.png != original || state.tuning.invert) return 5;
            for (NSUInteger i=0; i<MaxPinSteps; ++i) {
                state = (i%2) ? pinRasterChange(state,RSInvert,a,inverse,normal,MaxResident)
                              : pinRasterChange(state,RSInvert,b,normal,inverse,MaxResident);
                if (!state || state.tuningBase != original || !state.tuning.gray) return 6;
            }
            if (state.past.count != MaxPinSteps || state.extraBaseBytes != original.length ||
                state.cost != pinReplacementCost(a,normal.length)+original.length+
                    MaxPinSteps/2*(normal.length+inverse.length)) return 7;
            state = pinRasterChange(state,RSUndo,b,normal,state.past.lastObject.png,MaxResident);
            if (!state || !state.tuning.invert || state.future.lastObject.tuningBase != original ||
                state.extraBaseBytes != original.length) return 8;
            NSUInteger cost = state.cost;
            pinProtectHistory(state);
            if (state.tuningBase || pinHasTuning(state.tuning) || state.extraBaseBytes ||
                state.cost != cost-original.length || !state.privacy.current) return 9;
            for (NSArray *stack in @[state.past,state.future]) for (RSPinStep *step in stack)
                if (step.tuningBase || pinHasTuning(step.tuning) || !step.privatePixels) return 10;
            return 0;
        } @finally { CGImageRelease(a); CGImageRelease(b); }
    }
}

static int pinImageHistoryTest(BOOL privacy) {
    NSData *red = pinBatchFixture(1,0), *blue = pinBatchFixture(0,1), *purple = pinBatchFixture(1,1);
    if (!red || !blue || !purple) return 1;
    RSPinHistory *history = pinHistoryDecode(nil,RSNone,red,blue,MaxResident);
    history = pinHistoryDecode(history,RSNone,blue,purple,MaxResident);
    history = pinHistoryDecode(history,RSUndo,purple,history.past.lastObject.png,MaxResident);
    if (!history || history.past.count != 1 || history.future.count != 1 ||
        ![history.past.lastObject.png isEqual:red] || ![history.future.lastObject.png isEqual:purple]) return 2;
    if (privacy) {
        history = pinProtectHistory(history);
        if (!history.privacy.current || !history.past.lastObject.privatePixels ||
            !history.future.lastObject.privatePixels) return 3;
    }
    if (pinHistoryDecode(history,RSUndo,blue,purple,MaxResident) ||
        pinHistoryDecode(history,RSUndo,blue,history.past.lastObject.png,1) ||
        pinHistoryDecode(history,RSNone,blue,NSData.data,MaxResident)) return 4;
    history = pinHistoryDecode(history,RSUndo,blue,history.past.lastObject.png,MaxResident);
    if (!history || history.past.count || history.future.count != 2 ||
        history.privacy.current != privacy || ![history.future.lastObject.png isEqual:blue]) return 5;
    history = pinHistoryDecode(history,RSRedo,red,history.future.lastObject.png,MaxResident);
    if (!history || history.privacy.current != privacy || ![history.future.lastObject.png isEqual:purple]) return 6;
    if (!privacy) {
        history = pinHistoryDecode(history,RSMirrorX,blue,red,MaxResident);
        return history.past.count == 2 && !history.future.count &&
            [history.past.lastObject.png isEqual:blue] ? 0 : 7;
    }

    // Apply a real opaque mask. Crossing this boundary in either direction
    // must restore the original recovery policy, even after further edits.
    NSData *decoded = nil;
    CGImageRef source = decodeImage(blue,NO,&decoded);
    if (!source) return 8;
    RSSessionPin *record = [RSSessionPin new];
    record.pixels = CFBridgingRelease(rsPinRedact(source,@[[NSValue valueWithRect:NSMakeRect(0,0,1,1)]]));
    CGImageRelease(source);
    CGImageRef masked = (__bridge CGImageRef)record.pixels;
    if (!masked || ![pinHex(masked,1,1) isEqual:@"#000000"]) return 9;
    NSData *safe = pngData(masked);
    history = pinHistoryDecode(history,RSRedact,blue,safe,MaxResident);
    if (!history || history.future.count || history.privacy.current || history.past.count != 2) return 10;
    history = pinHistoryDecode(history,RSNone,safe,purple,MaxResident);
    history = pinHistoryDecode(history,RSUndo,purple,history.past.lastObject.png,MaxResident);
    if (!history || history.privacy.current || !history.past.lastObject.privatePixels) return 11;
    history = pinHistoryDecode(history,RSUndo,safe,history.past.lastObject.png,MaxResident);
    record.layout = (RSSessionLayout){0,0,1,0,50,100,1,1,1};
    if (!history.privacy.current || closedRecord(record,blue,history.privacy.current,MaxResident)) return 12;
    RSPinHistory *branch = pinHistoryDecode(history,RSRight,blue,purple,MaxResident);
    if (!branch.privacy.current || branch.future.count) return 13;
    history = pinHistoryDecode(history,RSUndo,blue,history.past.lastObject.png,MaxResident);
    if (!history.privacy.current) return 14;
    history = pinHistoryDecode(history,RSRedo,red,history.future.lastObject.png,MaxResident);
    if (!history.privacy.current || ![history.future.lastObject.png isEqual:safe]) return 15;
    history = pinHistoryDecode(history,RSRedo,blue,history.future.lastObject.png,MaxResident);
    RSSessionPin *closed = closedRecord(record,safe,history.privacy.current,MaxResident);
    if (!history || history.privacy.current || !closed || ![closed.png isEqual:safe] ||
        closed.residentCost != pinReplacementCost(masked,safe.length)) return 16;
    // A new review protects both existing branches, even if dismissed.
    pinProtectHistory(history);
    return history.privacy.current && history.past.lastObject.privatePixels &&
        history.future.lastObject.privatePixels ? 0 : 17;
}

int rustshot_macos_pin_test_history(uint32_t scenario) {
    @autoreleasepool {
        @try {
            switch (scenario) {
                case 0: return pinTextHistoryTest();
                case 1: return pinHistoryBudgetTest();
                case 2: return pinImageHistoryTest(NO);
                case 3: return pinImageHistoryTest(YES);
                default: return -1;
            }
        } @catch (NSException *e) { return -2; }
    }
}

bool rustshot_macos_pin_test_batch(void) {
    @autoreleasepool {
        NSData *red = pinBatchFixture(1, 0), *blue = pinBatchFixture(0, 1);
        if (!red || !blue) return false;
        RSPinImageInput parts[] = {{red.bytes, red.length}, {blue.bytes, blue.length}};
        if (checkBatch(parts, 2) != PinOK || checkBatch(parts, MaxPins + 1) != PinLimit ||
            checkBatch(parts, 0) != PinInvalid || checkBatch(NULL, 1) != PinInvalid) return false;
        // The length checker never dereferences the declared ranges.
        parts[1].length = MaxEncoded - red.length;
        if (checkBatch(parts, 2) != PinOK) return false;
        parts[1].length = SIZE_MAX;
        if (checkBatch(parts, 2) != PinTooLarge) return false;
        parts[1].length = 0;
        if (checkBatch(parts, 2) != PinInvalid) return false;
        NSArray *inputs = @[red, blue];
        NSArray<RSPreparedPin *> *ready = prepareBatch(inputs, MaxResident);
        if (ready.count != 2 || ![ready[0].png isEqualToData:red] || ![ready[1].png isEqualToData:blue])
            return false;
        if (![pinHex((__bridge CGImageRef)ready[0].pixels, 0, 0) isEqual:@"#FF0000"] ||
            ![pinHex((__bridge CGImageRef)ready[1].pixels, 0, 0) isEqual:@"#0000FF"]) return false;
        NSUInteger total = 0;
        for (RSPreparedPin *item in ready) {
            CGImageRef image = (__bridge CGImageRef)item.pixels;
            total += item.png.length + CGImageGetHeight(image) * CGImageGetBytesPerRow(image);
        }
        NSData *invalid = [@"invalid" dataUsingEncoding:NSUTF8StringEncoding];
        return !prepareBatch(@[red, invalid, blue], MaxResident) &&
               !prepareBatch(inputs, total - 1) && prepareBatch(inputs, total).count == 2;
    }
}

bool rustshot_macos_pin_test_batch_layout(void) {
    NSRect work = NSMakeRect(-1600, -320, 1600, 900);
    NSRect frames[MaxPins];
    for (NSUInteger count = 1; count <= MaxPins; ++count) {
        for (NSUInteger i = 0; i < count; ++i) {
            CGFloat zoom = 0;
            NSSize natural = i % 2 ? NSMakeSize(18000, 320) : NSMakeSize(210, 4000);
            frames[i] = batchFrame(work, i, count, natural, &zoom);
            if (!NSContainsRect(work, frames[i]) || zoom <= 0 || zoom > 1) return false;
            for (NSUInteger j = 0; j < i; ++j)
                if (NSIntersectsRect(frames[i], frames[j])) return false;
            if (!i) continue;
            CGFloat drop = NSMidY(frames[i - 1]) - NSMidY(frames[i]);
            if (drop < -1 || (drop <= 1 && NSMidX(frames[i]) <= NSMidX(frames[i - 1]))) return false;
        }
    }
    return true;
}

bool rustshot_macos_pin_test_geometry(void) {
    NSRect left = NSMakeRect(-1680, -480, 1680, 1024);
    NSRect big = fittedFrame(NSMakeSize(4096, 2160), 3, NSMakePoint(1900, 1000), left);
    NSRect small = fittedFrame(NSMakeSize(1, 2), .1, NSMakePoint(-4000, -1200), left);
    for (NSUInteger i = 0; i < MaxPins; i++) {
        NSRect cell = tileFrame(left, i, MaxPins);
        if (!NSContainsRect(left, cell)) return false;
        for (NSUInteger j = 0; j < i; j++)
            if (NSIntersectsRect(cell, tileFrame(left, j, MaxPins))) return false;
    }
    return NSContainsRect(left, big) && NSContainsRect(left, small)
        && NSWidth(big) == 1680 && NSWidth(small) == 86 && NSHeight(small) == 44
        && NSMinX(small) == NSMinX(left) && NSMinY(small) == NSMinY(left);
}

bool rustshot_macos_pin_test_preview_geometry(void) {
    NSRect work = NSMakeRect(-1200,-900,1200,840);
    NSRect right = NSMakeRect(0,-900,1000,840);
    NSRect anchor = NSMakeRect(-900,-620,400,200);
    NSSize size = NSMakeSize(800,400);
    CGFloat zoom = 0;
    NSRect frame = pinPreviewLayout(work,&anchor,size,0,&zoom);
    if (!NSEqualRects(frame,anchor) || zoom != .5 || pinPreviewOverlap(anchor,right)) return false;
    NSRect crossing = NSMakeRect(-320,-420,400,200);
    frame = pinPreviewLayout(work,&crossing,size,0,&zoom);
    if (pinPreviewOverlap(crossing,right) >= pinPreviewOverlap(crossing,work) ||
        !NSEqualRects(frame,NSMakeRect(-400,-420,400,200))) return false;
    NSRect larger = NSMakeRect(-1600,-980,2000,1000);
    frame = pinPreviewLayout(work,&larger,size,0,&zoom);
    if (!NSContainsRect(work,frame) || NSWidth(frame) != 1200 || NSHeight(frame) != 600 ||
        zoom != 1.5) return false;
    frame = pinPreviewLayout(work,&anchor,NSMakeSize(10000,5000),0,&zoom);
    if (!NSEqualRects(frame,anchor) || fabs(zoom-.04) > .00001) return false;
    frame = pinPreviewLayout(work,&anchor,NSMakeSize(400,400),0,&zoom);
    if (!NSEqualRects(frame,NSMakeRect(-800,-620,200,200))) return false;
    NSRect tiny = NSMakeRect(-1050,-870,100,50);
    frame = pinPreviewLayout(work,&tiny,NSMakeSize(1,1),0,&zoom);
    if (zoom != 5 || !NSContainsRect(work,frame)) return false;
    NSRect invalid[] = {right,NSZeroRect,NSMakeRect(NAN,0,1,1),NSMakeRect(-980,-710,12,-30),
                        NSMakeRect(-1000,-730,INFINITY,100)};
    for (NSUInteger i=0;i<sizeof(invalid)/sizeof(invalid[0]);i++)
        if (!NSIsEmptyRect(pinPreviewLayout(work,&invalid[i],size,0,&zoom))) return false;
    frame = pinPreviewLayout(work,NULL,size,2,&zoom);
    return NSContainsRect(work,frame) && NSMidX(frame) == NSMidX(work) && NSMidY(frame) == NSMidY(work);
}

bool rustshot_macos_pin_test_compact(void) {
    NSSize size = NSMakeSize(1600,900);
    NSRect work = NSMakeRect(-1900,-200,1680,960);
    NSPoint center = NSMakePoint(-1000,200);
    NSRect full = pinFrame(size,.5,center,work,NO);
    NSRect small = pinFrame(size,.5,center,work,YES);
    NSRect moved = pinFrame(size,.5,NSMakePoint(-222,740),work,YES);
    NSRect restored = pinFrame(size,.5,NSMakePoint(NSMidX(moved),NSMidY(moved)),work,NO);
    return NSEqualRects(full,fittedFrame(size,.5,center,work)) && NSContainsRect(full,small) &&
        NSWidth(small) == 158 && NSHeight(small) <= 110 && NSContainsRect(work,moved) &&
        NSContainsRect(work,restored) && NSEqualSizes(full.size,restored.size) &&
        pinWheelDelta(300,0,YES,NO) == .25 && pinWheelDelta(-300,0,NO,YES) == -.0625 &&
        pinWheelDelta(NAN,0,YES,NO) == 0 && pinWheelDelta(1,-2,NO,YES) == .025 &&
        pinWheelDelta(0,1,NO,YES) == .025 && pinWheelDelta(0,1,NO,NO) == 0;
}

#ifdef RUSTSHOT_SMOKE
// Exercise the public Rust aggregate through a callback so this translation
// unit can still be linked without the host entry point. Never present a panel.
int rustshot_pin_disable_smoke(bool (*idle)(void)) {
    @autoreleasepool {
        if (!NSThread.isMainThread || !idle || ![NSApplication sharedApplication] || !idle()) return 1;
        RSPinShelf *owner = shelf();
        RSPinPanel *panel = nil;
        BOOL previous = pinDirectFixture;
        pinDirectFixture = YES;
        @try {
            panel = [[RSPinPanel alloc] initWithContentRect:NSMakeRect(0,0,280,110)
                styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
                backing:NSBackingStoreBuffered defer:NO];
            if (!panel) return 2;
            panel.releasedWhenClosed = NO;
            panel.restorable = NO;
            panel.contentView = [[RSPinCanvas alloc] initWithFrame:panel.contentView.bounds];
            [panel setPlainText:@"Synthetic hidden pin"];
            panel.cost = panel.text.length * 2;
            panel.locked = panel.ignoresMouseEvents = YES;
            [owner.pins addObject:panel];
            if (panel.visible || idle() || rustshot_macos_pin_busy()) return 3;
            [panel finishCloseRemembering:NO];
            if (!idle() || owner.pins.count) return 4;
            ++owner.pending;
            @try { if (idle()) return 5; } @finally { --owner.pending; }
            ++pendingPinEdits;
            @try { if (idle()) return 6; } @finally { --pendingPinEdits; }
            ++clipboardPinRequests;
            @try { if (idle()) return 7; } @finally { --clipboardPinRequests; }
            return idle() ? 0 : 8;
        } @catch (NSException *error) { return 9; }
        @finally {
            if (panel && !panel.finishingPin) {
                [owner.pins removeObjectIdenticalTo:panel];
                [panel close];
            }
            pinDirectFixture = previous;
        }
    }
}

// Exercise real responders without activating a panel or changing the desktop.
@interface RSPinKeyFixture : RSPinPanel
@property NSInteger result;
@property(copy) NSString *copiedText;
@property BOOL simulatedVisible;
@property NSUInteger moves;
@property RSPinOperation lastTransform;
@end
@implementation RSPinKeyFixture
- (BOOL)isKeyWindow { return YES; }
- (void)makeKeyWindow {}
- (void)performWindowDragWithEvent:(NSEvent *)event { self.moves++; }
- (NSRect)editorBounds { return NSMakeRect(0,0,1000,700); }
- (BOOL)isVisible { return self.simulatedVisible || [super isVisible]; }
- (void)transform:(RSPinOperation)op crop:(CGRect)crop {
    self.lastTransform = op;
    [super transform:op crop:crop];
}
- (void)refit {
    [self setFrame:pinFrame(self.natural,self.zoom,NSMakePoint(500,350),
        NSMakeRect(0,0,1000,700),self.compact) display:NO];
}
- (void)copyContent:(id)sender { self.result = 1; }
- (void)copyHex:(NSString *)hex { self.copiedText = hex; }
- (void)editText:(id)sender { self.result = 2; }
- (void)editImage:(id)sender { self.result = 3; }
- (void)saveCopy:(id)sender { self.result = 4; }
- (void)quickSave:(id)sender { self.result = 5; }
- (void)closePin:(id)sender { self.result = 6; }
- (void)copyTextImage:(id)sender { self.result = 7; }
- (void)quickTextImage:(id)sender { self.result = 8; }
- (void)moveHistory:(RSPinOperation)op { self.result = op == RSUndo ? 9 : op == RSRedo ? 10 : -1; }
@end

// Only the editor knows how to construct or inspect a real layer document.
// This fixture gives the pin distinct opaque identities with deterministic costs.
@interface RSPinDocumentProbe : NSObject
@property(nonatomic) NSUInteger cost;
@end
@implementation RSPinDocumentProbe
@end

static RSEPinDocument *pinDocumentProbe(NSUInteger bytes) {
    RSPinDocumentProbe *probe = [RSPinDocumentProbe new];
    probe.cost = bytes;
    return (RSEPinDocument *)(id)probe;
}

// Stop at the display boundary. Assert that a failed display is reported
// synchronously, with no worker queued and no real screen or panel involved.
@interface RSPinDeliveryProbe : RSPinShelf
@property(nonatomic) NSUInteger calls;
@property(nonatomic,strong) RSEPinDocument *received;
@end
@implementation RSPinDeliveryProbe
- (int)presentText:(NSString *)text image:(CGImageRef)image png:(NSData *)png
            ticket:(NSUInteger)ticket document:(RSEPinDocument *)document requireVisible:(BOOL)requireVisible {
    if (!requireVisible || text || !image || !png.length) return PinInvalid;
    self.calls++;
    self.received = document;
    return PinNoScreen;
}
@end

static BOOL pinComparisonPixels(RSPinCanvas *view, CGImageRef reference, NSString *center) {
    CGContextRef ctx = pinBitmap(180,120,NULL);
    if (!ctx) return NO;
    [NSGraphicsContext saveGraphicsState];
    @try {
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:NO];
        [view drawRect:view.bounds];
        CGContextFlush(ctx);
        __attribute__((objc_precise_lifetime)) id drawn = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
        CGImageRef image = (__bridge CGImageRef)drawn;
        // The asymmetric stripe detects a vertical flip. Sample away from
        // the rounded edge, the center annotation and the preview badge.
        return [pinHex(image,90,60) isEqual:center] &&
               [pinHex(image,20,12) isEqual:pinHex(reference,20,12)] &&
               [pinHex(image,3,108) isEqual:pinHex(reference,3,108)];
    } @finally {
        [NSGraphicsContext restoreGraphicsState];
        CGContextRelease(ctx);
    }
}

// No ordered windows or desktop capture. Test a 2× projection, then use the
// real responder with a letterboxed synthetic raster and a private pasteboard.
static int pinLoupeSmoke(void) {
    uint8_t rgba[] = {
        255,0,0,255, 0,255,0,255, 0,0,255,255,
        0,255,255,255, 0,0,0,0, 255,255,0,255
    };
    CGContextRef ctx = pinBitmap(3,2,rgba);
    if (!ctx) return 810;
    __attribute__((objc_precise_lifetime)) id source = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    CGContextRelease(ctx);
    CGImageRef image = (__bridge CGImageRef)source;
    if (!image) return 811;
    NSPoint pixel;
    NSRect retina = NSMakeRect(0,0,1.5,1);
    if (!pinLoupePixel(image,retina,NSMakePoint(1.25,.75),&pixel) ||
        !NSEqualPoints(pixel,NSMakePoint(2,0)) ||
        pinLoupePixel(NULL,retina,NSZeroPoint,&pixel) ||
        pinLoupePixel(image,retina,NSMakePoint(NAN,0),&pixel) ||
        pinLoupePixel(image,NSZeroRect,NSZeroPoint,&pixel)) return 812;
    NSRect work = NSMakeRect(-1280,20,1280,720);
    for (int i=0; i<4; ++i) {
        NSPoint cursor = NSMakePoint((i&1) ? -1 : -1279,(i&2) ? 21 : 739);
        NSRect frame = pinLoupeFrame(work,cursor,NSMakeSize(204,238));
        if (NSIsEmptyRect(frame) || !NSContainsRect(work,frame) ||
            NSPointInRect(cursor,NSInsetRect(frame,-6,-6))) return 813;
    }
    RSPinKeyFixture *pin = [[RSPinKeyFixture alloc] initWithContentRect:NSMakeRect(0,0,300,300)
        styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    pin.releasedWhenClosed = NO;
    RSPinCanvas *view = [[RSPinCanvas alloc] initWithFrame:pin.contentView.bounds];
    pin.contentView = view;
    pin.simulatedVisible = YES;
    pin.natural = NSMakeSize(3,2);
    pin.zoom = 1;
    pin.picture = [[NSImage alloc] initWithCGImage:image size:pin.natural];
    pin.png = pngData(image);
    NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
    if (!board) return 814;
    [shelf().pins addObject:pin];
    @try {
        void (^key)(unsigned short,NSString *,NSEventModifierFlags,BOOL) =
            ^(unsigned short code, NSString *s, NSEventModifierFlags flags, BOOL repeat) {
                NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                    modifierFlags:flags timestamp:0 windowNumber:0 context:nil characters:s
                    charactersIgnoringModifiers:s isARepeat:repeat keyCode:code];
                if (flags & NSEventModifierFlagCommand) [view performKeyEquivalent:event];
                else [view keyDown:event];
            };
        NSMenuItem *pick = [pin.pinMenu itemWithTag:RSPick];
        if (!pick.enabled || pick.target != pin || pick.action != @selector(operate:)) return 815;
        view.pointer = NSMakePoint(50.25,200.75);
        [pin operate:pick];
        RSPinLoupe *loupe = view.loupe;
        loupe.fixtureBoard = board;
        if (!loupe.card.tile || ![loupe.card.color isEqual:@"rgb(255, 0, 0)"] ||
            ![loupe.card.coordinates isEqual:@"( -550 , 99 )"] || loupe.panel || loupe.timer) return 816;
        key(35,@"p",0,NO);
        key(35,@"p",0,YES);
        if (![loupe.card.coordinates isEqual:@"( 0 , 0 )"]) return 817;
        [loupe observeShift:NSEventModifierFlagShift];
        [loupe observeShift:NSEventModifierFlagShift];
        [loupe observeShift:0];
        if (![loupe.card.color isEqual:@"#FF0000"]) return 818;
        key(8,@"c",0,NO);
        if (!loupe.card.copied || ![[board stringForType:NSPasteboardTypeString] isEqual:@"#FF0000"] ||
            ![board.types containsObject:@"cc.alinko.eaclip.internal"]) return 819;
        NSInteger old = board.changeCount;
        [board clearContents];
        if (![board setString:@"unchanged" forType:NSPasteboardTypeString] ||
            [loupe copyTo:board expected:old]) return 820;
        NSInteger unchanged = board.changeCount;
        key(8,@"c",0,YES);
        loupe.fixtureOccluded = YES;
        key(8,@"c",NSEventModifierFlagCommand,NO);
        if (pin.result || loupe.card.tile || loupe.card.color || board.changeCount != unchanged) return 821;
        loupe.fixtureOccluded = NO;
        view.pointer = NSMakePoint(50,280); // margin
        if ([loupe copyColor]) return 822;
        view.pointer = NSMakePoint(150,100); // transparent
        if ([loupe copyColor] || loupe.card.tile || board.changeCount != unchanged) return 823;
        view.pointer = NSMakePoint(250,200);
        if (![loupe refresh] || ![loupe.card.color isEqual:@"#0000FF"]) return 824;
        pin.redacting = YES;
        if ([loupe copyColor] || loupe.card.tile || board.changeCount != unchanged) return 825;
        pin.redacting = NO;
        pin.history = pinProtectHistory(nil);
        if ([loupe refresh] || [pin.pinMenu itemWithTag:RSPick].enabled) return 826;
        pin.history = nil;
        ++pin.contentEpoch;
        if ([loupe copyColor]) return 827;
        key(53,@"\e",0,NO);
        [pin operate:pick]; // stale menu
        if (view.tool || view.loupe || pin.result || board.changeCount != unchanged) return 828;
        __attribute__((objc_precise_lifetime)) id rotated = CFBridgingRelease(transformPin(image,RSRight,CGRectZero));
        CGImageRef right = (__bridge CGImageRef)rotated;
        if (!right) return 829;
        pin.natural = NSMakeSize(2,3);
        pin.picture = [[NSImage alloc] initWithCGImage:right size:pin.natural];
        pin.png = pngData(right);
        view.pointer = NSMakePoint(200,250);
        [view selectTool:RSPick];
        loupe = view.loupe;
        loupe.fixtureBoard = board;
        if (![loupe.card.color isEqual:@"rgb(255, 0, 0)"] ||
            !NSEqualPoints(loupe.card.pixel,NSMakePoint(1,0))) return 830;
        __attribute__((objc_precise_lifetime)) id masked =
            CFBridgingRelease(rsPinRedact(right,@[[NSValue valueWithRect:NSMakeRect(0,0,1,1)]]));
        CGImageRef safe = (__bridge CGImageRef)masked;
        if (!safe) return 831;
        pin.picture = [[NSImage alloc] initWithCGImage:safe size:pin.natural];
        pin.png = pngData(safe);
        if ([loupe copyColor] || loupe.card.tile || board.changeCount != unchanged) return 832;
        [view selectTool:RSPick];
        view.loupe.fixtureBoard = board;
        key(8,@"c",NSEventModifierFlagCommand,NO);
        if (pin.result || ![[board stringForType:NSPasteboardTypeString] isEqual:@"rgb(0, 0, 0)"]) return 833;
        RSELoupe *card = view.loupe.card;
        if (![pinHex((__bridge CGImageRef)card.tile,card.center.x,card.center.y) isEqual:@"#000000"]) return 836;
        [view mouseExited:nil];
        if (view.loupe.card.tile || view.loupe.card.color) return 834;
        [view cancelOperation:nil];
        if (view.loupe || view.tool || pin.result) return 835;
        [view selectTool:RSPick];
        view.loupe.fixtureBoard = board;
        [view.loupe observeShift:NSEventModifierFlagShift];
        [view mouseDown:[NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:view.pointer
            modifierFlags:0 timestamp:0 windowNumber:0 context:nil eventNumber:1 clickCount:1 pressure:1]];
        if (view.loupe || view.tool || ![[board stringForType:NSPasteboardTypeString] isEqual:@"#000000"])
            return 837;
        puts("Pin loupe checked transformed pixels, privacy, RGB/HEX, coordinates and private copying.");
        return 0;
    } @finally {
        [view selectTool:RSNone];
        pin.simulatedVisible = NO;
        [shelf().pins removeObjectIdenticalTo:pin];
        [board releaseGlobally];
    }
}

// Keep AppKit's live responder and frame changes. Simulate a second monitor
// below and left of the main display without ordering any window on screen.
@interface RSPinScreenFixture : RSPinKeyFixture
@property(nonatomic) NSRect work;
@end
@implementation RSPinScreenFixture
- (NSRect)pinZoomWorkArea { return self.work; }
- (NSRect)constrainFrameRect:(NSRect)frame toScreen:(NSScreen *)screen { return frame; }
@end

static NSMenuItem *pinPresetItem(RSPinPanel *pin, NSInteger percent) {
    for (NSMenuItem *root in pin.pinMenu.itemArray)
        for (NSMenuItem *item in root.submenu.itemArray)
            if (item.target == pin && item.action == @selector(choosePinPreset:) && item.tag == percent)
                return item;
    return nil;
}

static int pinScreenZoomSmoke(void) {
    RSPinShelf *previous = pinShelf;
    RSPinShelf *owner = pinShelf = [RSPinShelf new];
    RSPinScreenFixture *pin = nil;
    @try {
        CGContextRef ctx = pinBitmap(800,400,NULL);
        if (!ctx) return 920;
        CGContextSetRGBFillColor(ctx,.2,.4,.8,1);
        CGContextFillRect(ctx,CGRectMake(0,0,800,400));
        __attribute__((objc_precise_lifetime)) id pixels = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
        CGContextRelease(ctx);
        if (!pixels) return 921;
        CGImageRef image = (__bridge CGImageRef)pixels;
        NSData *png = pngData(image);
        NSRect start = NSMakeRect(-800,-520,100,50);
        pin = [[RSPinScreenFixture alloc] initWithContentRect:start
            styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
            backing:NSBackingStoreBuffered defer:NO];
        if (!pin) return 922;
        pin.releasedWhenClosed = NO;
        [pin setFrame:start display:NO];
        RSPinCanvas *view = [[RSPinCanvas alloc] initWithFrame:pin.contentView.bounds];
        pin.contentView = view;
        pin.work = NSMakeRect(-900,-600,232,232);
        pin.natural = NSMakeSize(400,200);
        pin.picture = [[NSImage alloc] initWithCGImage:image size:NSMakeSize(800,400)];
        pin.png = png;
        pin.cost = pinReplacementCost(image,png.length);
        pin.zoom = .5;
        pin.zoomMode = RSPinCenter;
        pin.simulatedVisible = pin.compact = YES;
        [owner.pins addObject:pin];
        if (!pin.picture || !png || !NSEqualRects(pin.frame,start)) return 922;
        NSEvent *(^fit)(BOOL) = ^NSEvent *(BOOL repeat) {
            return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                modifierFlags:0 timestamp:0 windowNumber:0 context:nil characters:@"f"
                charactersIgnoringModifiers:@"f" isARepeat:repeat keyCode:3];
        };
        [view keyDown:fit(YES)];
        pin.locked = YES;
        [view keyDown:fit(NO)];
        if (pinPresetItem(pin,0).enabled || !pin.compact || !NSEqualRects(pin.frame,start)) return 923;
        pin.locked = NO;
        [view keyDown:fit(NO)];
        NSRect fitted = NSMakeRect(-884,-534,200,100);
        if (pin.compact || pin.zoom != .5 || !NSEqualRects(pin.frame,fitted)) return 924;
        NSMenuItem *quarter = pinPresetItem(pin,25);
        if (!quarter.enabled || pinPresetItem(pin,50).state != NSControlStateValueOn) return 925;
        [pin choosePinPreset:quarter];
        if (pin.zoom != .25 || !NSEqualRects(pin.frame,NSMakeRect(-884,-484,100,50))) return 926;
        NSMenuItem *limit = pinPresetItem(pin,400);
        if (!limit.enabled || ![limit.title containsString:@"58%"]) return 927;
        [pin choosePinPreset:limit];
        if (fabs(pin.zoom-.58) > 1e-8 || !NSContainsRect(pin.work,pin.frame) ||
            NSWidth(pin.frame) != 232 || NSHeight(pin.frame) != 116) return 928;
        NSRect bounded = pin.frame;
        NSMenuItem *stale = pinPresetItem(pin,0);
        ++pin.contentEpoch;
        [pin choosePinPreset:stale];
        pin.working = YES;
        [view keyDown:fit(NO)];
        pin.working = NO;
        pin.history = pinProtectHistory(nil);
        [view keyDown:fit(NO)];
        pin.history = nil;
        view.tool = RSCrop;
        pinApplyPreset(pin,0,nil);
        view.tool = RSNone;
        if (!NSEqualRects(pin.frame,bounded)) return 929;
        stale = pinPresetItem(pin,0);
        pin.work = NSMakeRect(-1400,-800,1200,700);
        [pin choosePinPreset:stale];
        if (!NSEqualRects(pin.frame,bounded)) return 930;
        [pin choosePinPreset:pinPresetItem(pin,0)];
        if (pin.zoom != 1 || !NSEqualRects(pin.frame,NSMakeRect(-1000,-550,400,200))) return 931;
        for (NSNumber *value in @[@150,@200,@100]) {
            [pin choosePinPreset:pinPresetItem(pin,value.integerValue)];
            if (pin.zoom != value.doubleValue/100 || !NSContainsRect(pin.work,pin.frame)) return 932;
        }
        if (pin.zoomMode != RSPinCenter || pin.png != png || pin.history || pin.result ||
            !NSEqualSizes(pin.picture.size,NSMakeSize(800,400))) return 933;
        // 50 x 25 nominal points cannot fit the controls. The minimum panel
        // is 86 x 44, so the visible 2:1 image occupies 86 x 43 at 43%.
        pin.natural = NSMakeSize(200,100);
        quarter = pinPresetItem(pin,25);
        if (![quarter.title containsString:@"43%"]) return 934;
        [pin choosePinPreset:quarter];
        if (fabs(pinRenderedZoom(pin.natural,pin.frame)-.43) > 1e-8 ||
            pinPresetItem(pin,25).state == NSControlStateValueOn) return 935;
        puts("Pin screen fit and zoom presets checked placement, limits and shortcut guards.");
        return 0;
    } @finally {
        [owner.pins removeAllObjects];
        pin.simulatedVisible = NO;
        [pin close];
        pinShelf = previous;
    }
}

static int pinZoomSmoke(RSPinPanel *pin) {
    NSRect work = NSMakeRect(-1200,-300,1200,1000);
    NSRect old = NSMakeRect(-850,110,200,100);
    NSRect next = NSMakeRect(0,0,400,200);
    NSSize pixels = NSMakeSize(1000,500);
    NSPoint local = NSMakePoint(50,30);
    NSPoint expected[] = {{-900,80},{-850,10},{-950,60}};
    RSPinAnchor anchor = {0};
    if (pin.zoomMode != RSPinPointer) return 780;
    NSMenu *options = nil;
    for (NSMenuItem *item in pin.pinMenu.itemArray) {
        if (item.submenu && [item.submenu indexOfItemWithTarget:pin andAction:@selector(chooseZoomAnchor:)] >= 0)
            options = item.submenu;
    }
    if (options.numberOfItems != 3 || [options itemAtIndex:0].state != NSControlStateValueOn) return 781;
    for (NSInteger i=0; i<3; ++i) {
        [pin chooseZoomAnchor:[options itemAtIndex:i]];
        NSRect rect = pinProjectedFrame(old,next,pixels,local,work,2,1,pin.zoomMode,&anchor);
        if (pin.zoomMode != i || !NSEqualPoints(rect.origin,expected[i])) return 782+(int)i;
    }
    pin.locked = YES;
    [pin chooseZoomAnchor:[options itemAtIndex:0]];
    [pin zoomBy:1.5 at:local];
    pin.locked = NO;
    if (pin.zoomMode != RSPinCenter || pin.zoom != 1) return 785;
    [pin chooseZoomAnchor:[options itemAtIndex:0]];
    // Fractional Retina pointer, non-integral scale, letterbox and negative
    // desktop. A fresh inverse projection on each step would accumulate drift.
    pixels = NSMakeSize(640,160);
    old.size = NSMakeSize(203,107);
    NSPoint fixed = NSMakePoint(-798.25,153.5);
    NSRect rect = old;
    for (int i=0; i<100; ++i) {
        NSRect target = (i&1) ? old : NSMakeRect(0,0,331,137);
        NSPoint pointer = NSMakePoint(fixed.x-NSMinX(rect),fixed.y-NSMinY(rect));
        rect = pinProjectedFrame(rect,target,pixels,pointer,work,2,2,RSPinPointer,&anchor);
        if ((i&1) && !NSEqualRects(rect,old)) return 786;
    }
    NSRect edge = NSMakeRect(-1199,-299,200,100);
    rect = pinProjectedFrame(edge,next,pixels,local,work,2,3,RSPinPointer,&anchor);
    if (!NSContainsRect(work,rect) || !NSEqualPoints(rect.origin,work.origin)) return 787;
    puts("Pin zoom checked pointer, corner and center anchors without drift.");
    return 0;
}

// Real panel responder and rendered pixels, with the existing fixture
// intercepting the final copy/save operations. No live OCR or user windows.
static int pinComparisonSmoke(void) {
    RSPinShelf *previous = pinShelf;
    RSPinShelf *owner = [RSPinShelf new];
    pinShelf = owner;
    RSPinKeyFixture *pin = nil;
    @try {
        NSRect bounds = NSMakeRect(0,0,180,120);
        CGContextRef ctx = pinBitmap(180,120,NULL);
        if (!ctx) return 560;
        CGContextSetRGBFillColor(ctx,1,0,0,1);
        CGContextFillRect(ctx,bounds);
        CGContextSetRGBFillColor(ctx,0,0,1,1);
        CGContextFillRect(ctx,CGRectMake(0,96,180,24));
        id base = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
        CGContextSetRGBFillColor(ctx,0,1,0,1);
        CGContextFillRect(ctx,CGRectMake(36,42,108,36));
        __attribute__((objc_precise_lifetime)) id flattened = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
        CGContextRelease(ctx);
        if (!base || !flattened) return 561;
        CGImageRef image = (__bridge CGImageRef)flattened;
        NSData *png = pngData(image);
        pin = [[RSPinKeyFixture alloc] initWithContentRect:bounds
            styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
            backing:NSBackingStoreBuffered defer:NO];
        pin.releasedWhenClosed = NO;
        RSPinCanvas *view = [[RSPinCanvas alloc] initWithFrame:bounds];
        pin.contentView = view;
        pin.simulatedVisible = YES;
        pin.zoom = 1;
        pin.natural = bounds.size;
        NSImage *picture = [[NSImage alloc] initWithCGImage:image size:bounds.size];
        pin.picture = picture;
        pin.png = png;
        pin.cost = pinReplacementCost(image,png.length);
        [owner.pins addObject:pin];
        int anchorTest = pinZoomSmoke(pin);
        if (anchorTest) return anchorTest;
        void (^key)(unsigned short,NSString *,NSEventModifierFlags,BOOL) =
            ^(unsigned short code, NSString *text, NSEventModifierFlags flags, BOOL repeated) {
                NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                    modifierFlags:flags timestamp:0 windowNumber:0 context:nil characters:text
                    charactersIgnoringModifiers:text isARepeat:repeated keyCode:code];
                if (flags) [view performKeyEquivalent:event]; else [view keyDown:event];
            };
        NSMenuItem *(^comparisonItem)(void) = ^NSMenuItem *{
            NSMenu *menu = pin.pinMenu;
            NSInteger i = [menu indexOfItemWithTarget:pin andAction:@selector(toggleComparison:)];
            return i < 0 ? nil : [menu itemAtIndex:i];
        };
        key(4,@"h",0,NO);
        if (!png || pin.comparison || comparisonItem().enabled || !pinComparisonPixels(view,image,@"#00FF00")) return 562;
        // Fill the same private backing fields as the editor, without
        // granting production pin code a setter for the immutable document.
        RSEPinDocument *doc = [RSEPinDocument new];
        [doc setValue:base forKey:@"basePixels"];
        [doc setValue:@(180*120*4+4096) forKey:@"cost"];
        pinAttachDocument(pin,doc,MaxResident);
        RSPinHistory *history = pin.history;
        NSUInteger cost = pin.cost;
        NSMenuItem *toggle = comparisonItem();
        if (!toggle.enabled || ![toggle.title containsString:@"H"]) return 563;
        pin.locked = YES;
        key(4,@"h",0,NO);
        pin.locked = NO;
        pin.compact = YES;
        key(4,@"h",0,NO);
        pin.compact = NO;
        key(4,@"h",0,YES);
        if (pin.comparison) return 564;
        RSPinDirect *ticket = pinDirectTicket(pin);
        view.direct = ticket;
        view.reading = ticket.result = rsDirectReadingFixture();
        view.temporaryReading = YES;
        view.tool = RSReadText;
        if (!pinDirectCurrent(view,ticket)) return 565;
        key(4,@"h",0,NO);
        if (pin.comparison != doc || !ticket.cancelled || view.direct || pinDirectAllowed(pin) ||
            !pinComparisonPixels(view,image,@"#FF0000")) return 566;
        [pin toggleComparison:toggle]; // Menu built before H is stale.
        pinDirectFinish(view,ticket,rsDirectReadingFixture());
        [view readText:nil];
        [view openFind:nil];
        [view selectTool:RSPick];
        key(49,@" ",0,NO);
        key(18,@"1",0,NO);
        key(6,@"z",NSEventModifierFlagCommand,NO);
        if (view.tool || view.readyText || view.reading || view.find || pin.lastTransform || pin.result ||
            pin.comparison != doc || !pinCheckTarget(pin,picture)) return 567;
        NSMenu *hidden = pin.pinMenu;
        if ([hidden indexOfItemWithTarget:view andAction:@selector(readText:)] >= 0 ||
            [hidden indexOfItemWithTarget:pin andAction:@selector(editImage:)] >= 0) return 568;
        key(8,@"c",NSEventModifierFlagCommand,NO);
        if (pin.result != 1) return 569;
        key(1,@"s",NSEventModifierFlagCommand,NO);
        if (pin.result != 4) return 570;
        key(1,@"s",NSEventModifierFlagCommand|NSEventModifierFlagControl,NO);
        RSSessionPin *snapshot = sessionCaptureOne(pin);
        if (pin.result != 5 || pin.png != png || pin.picture != picture || pin.history != history ||
            pin.cost != cost || ![pinHex((__bridge CGImageRef)snapshot.pixels,90,60) isEqual:@"#00FF00"]) return 571;
        key(53,@"\e",0,NO);
        if (pin.comparison || pin.result == 6 || !pinDirectAllowed(pin) ||
            !pinComparisonPixels(view,image,@"#00FF00")) return 572;
        [pin toggleComparison:comparisonItem()];
        if (pin.comparison != doc) return 573;
        key(4,@"h",0,NO);
        if (pin.comparison) return 576;
        key(4,@"h",0,NO);
        if (pin.comparison != doc) return 577;
        [pin orderOut:nil];
        if (pin.comparison) return 574;
        pin.history = pinProtectHistory(pin.history);
        key(4,@"h",0,NO);
        if (pin.comparison || pin.history.document || comparisonItem().enabled ||
            !pinComparisonPixels(view,image,@"#00FF00")) return 575;
        puts("Layered pin comparison, output isolation and OCR guards passed.");
        return 0;
    } @finally {
        [owner.pins removeAllObjects];
        pin.simulatedVisible = NO;
        [pin close];
        pinShelf = previous;
    }
}

// Drive the real panel builder, menu, keyboard and edit callbacks. Only the
// window ordering and work area are synthetic. No display or clipboard I/O.
@interface RSPinDuplicateShelf : RSPinShelf
@property(nonatomic) BOOL failShow;
@property(nonatomic) NSUInteger errors;
@property(nonatomic) BOOL failEditor;
@property(nonatomic,strong) RSEPinAccess *editorAccess;
@property(nonatomic,copy) RSEDocumentApply editorApply;
@end
@interface RSPinDuplicateFixture : RSPinPanel
@property(nonatomic) BOOL shown;
@property(nonatomic) BOOL failGroupReveal;
@end
@implementation RSPinDuplicateFixture
- (BOOL)isKeyWindow { return self.shown; }
- (void)makeKeyWindow {}
- (BOOL)isVisible { return self.shown; }
- (NSRect)editorBounds { return NSMakeRect(-1000,-700,1000,700); }
- (void)orderFrontRegardless { self.shown = !self.failGroupReveal && !((RSPinDuplicateShelf *)shelf()).failShow; }
- (void)orderOut:(id)sender { self.shown = NO; [super orderOut:sender]; }
- (int)openPinEditor:(CGImageRef)source access:(RSEPinAccess *)access apply:(RSEDocumentApply)apply {
    RSPinDuplicateShelf *owner = (RSPinDuplicateShelf *)shelf();
    owner.editorAccess = access;
    if (owner.failEditor || !source || !apply || !self.visible || ![owner.pins containsObject:self]) return 3;
    owner.editorApply = apply;
    return 0;
}
- (void)refit {
    [self setFrame:pinFrame(self.natural,self.zoom,NSMakePoint(-500,-350),
                           self.editorBounds,self.compact) display:NO];
}
@end
@implementation RSPinDuplicateShelf
- (Class)panelClass { return RSPinDuplicateFixture.class; }
- (void)report:(NSString *)message { if (message.length) ++self.errors; }
@end

static NSMenuItem *pinDuplicateItem(RSPinPanel *pin) {
    NSMenu *menu = pin.pinMenu;
    NSInteger i = [menu indexOfItemWithTarget:pin andAction:@selector(duplicatePin:)];
    return i < 0 ? nil : [menu itemAtIndex:i];
}
static BOOL pinDuplicateKey(RSPinPanel *pin, NSEventModifierFlags extra, BOOL repeat) {
    return [pin.contentView performKeyEquivalent:[NSEvent keyEventWithType:NSEventTypeKeyDown
        location:NSZeroPoint modifierFlags:NSEventModifierFlagCommand|extra timestamp:0 windowNumber:0
        context:nil characters:@"d" charactersIgnoringModifiers:@"d" isARepeat:repeat keyCode:2]];
}

#import "macos_pin_title_smoke.h"

static int pinDuplicateSmoke(void) {
    RSPinShelf *previous = pinShelf;
    RSPinDuplicateShelf *owner = [RSPinDuplicateShelf new];
    pinShelf = owner;
    NSUInteger pending = pendingPinEdits;
    @try {
        NSString *full = [@"原稿 " stringByPaddingToLength:2500 withString:@"字" startingAtIndex:0];
        RSPinPanel *text = nil;
        if ([owner buildPanel:&text text:@"first" image:NULL png:nil backing:1]) return 600;
        [owner.pins addObject:text];
        [text orderFrontRegardless];
        text.zoom = .75;
        text.alphaValue = .70;
        text.pinGroup = 2;
        text.compact = YES;
        NSMenuItem *old = pinDuplicateItem(text);
        if (!old.enabled || ![old.title containsString:@"⌘D"]) return 601;
        [text replaceText:full operation:RSNone];
        [text duplicatePin:old];
        pinDuplicateKey(text,NSEventModifierFlagShift,NO);
        pinDuplicateKey(text,NSEventModifierFlagOption,NO);
        pinDuplicateKey(text,0,YES);
        if (owner.pins.count != 1 || text.history.past.count != 1 || [text.preview isEqual:full]) return 602;
        if (!pinDuplicateKey(text,0,NO) || owner.pins.count != 2) return 603;
        RSPinPanel *copy = owner.pins.lastObject;
        if (copy == text || copy.contentView == text.contentView || ![copy.text isEqual:full] ||
            copy.history || !copy.compact || copy.zoom != text.zoom || copy.pinGroup != 2 ||
            fabs(copy.alphaValue-text.alphaValue) > .001 || copy.cost != 2*full.length ||
            !NSContainsRect(text.editorBounds,copy.frame) ||
            fabs(NSMidX(copy.frame)-NSMidX(text.frame)-24) > 1 ||
            fabs(NSMidY(copy.frame)-NSMidY(text.frame)+24) > 1) return 604;
        [copy beginTextAt:nil];
        if (!copy.input || ![copy.input.string isEqual:full] || pinDuplicateItem(copy)) return 605;
        [copy.input insertText:@"副本" replacementRange:NSMakeRange(0,full.length)];
        pinDuplicateKey(copy,0,NO);
        if (!copy.input.dirty || owner.pins.count != 2) return 606;
        [copy applyText:nil];
        if (![copy.text isEqual:@"副本"] || ![text.text isEqual:full] ||
            copy.history == text.history || pendingPinEdits != pending) return 607;
        [copy moveHistory:RSUndo];
        [text moveHistory:RSUndo];
        if (![copy.text isEqual:full] || ![text.text isEqual:@"first"] ||
            ![copy.history.future.lastObject.text isEqual:@"副本"]) return 608;
        [copy finishCloseRemembering:NO];
        [text finishCloseRemembering:NO];
        if (owner.pins.count || owner.recent.count) return 609;

        NSData *red = nil, *blue = nil;
        __attribute__((objc_precise_lifetime)) id a = CFBridgingRelease(decodeImage(pinBatchFixture(1,0),NO,&red));
        __attribute__((objc_precise_lifetime)) id b = CFBridgingRelease(decodeImage(pinBatchFixture(0,1),NO,&blue));
        RSPinPanel *image = nil;
        if (!a || !b || [owner buildPanel:&image text:nil image:(__bridge CGImageRef)a png:red backing:2])
            return 610;
        [owner.pins addObject:image];
        [image orderFrontRegardless];
        image.zoom = 1.5;
        NSRect work = image.editorBounds;
        NSPoint bottomRight = NSMakePoint(NSMaxX(work),NSMinY(work));
        [image setFrame:pinFrame(image.natural,image.zoom,bottomRight,work,NO) display:NO];
        RSEPinDocument *doc = [RSEPinDocument new];
        [doc setValue:b forKey:@"basePixels"];
        [doc setValue:@8192 forKey:@"cost"];
        pinAttachDocument(image,doc,MaxResident);
        NSMenuItem *menu = pinDuplicateItem(image);
        if (!menu.enabled || !pinCanCompare(image)) return 611;
        [image toggleComparison:nil];
        pinDuplicateKey(image,0,NO);
        if (pinDuplicateItem(image).enabled || image.comparison != doc) return 612;
        [image endComparison];
        [image duplicatePin:menu];
        image.locked = YES;
        pinDuplicateKey(image,0,NO);
        image.locked = NO;
        image.ignoresMouseEvents = YES;
        pinDuplicateKey(image,0,NO);
        image.ignoresMouseEvents = NO;
        RSEPinAccess *access = [RSEPinAccess new];
        image.editingAccess = access;
        pinDuplicateKey(image,0,NO);
        if (image.editingAccess != access || owner.pins.count != 1) return 613;
        image.editingAccess = nil;
        owner.pending = 1;
        pinDuplicateKey(image,0,NO);
        owner.pending = 0;
        if (owner.pins.count != 1 || owner.errors) return 614;
        NSUInteger cost = image.cost;
        RSSessionPin *pixels = sessionCaptureOne(image);
        if (!pixels.pixels) return 623;
        NSUInteger copyCost = pinReplacementCost((__bridge CGImageRef)pixels.pixels,red.length) + doc.cost;
        owner.textImageBudget = MaxResident - cost - copyCost + 1;
        pinDuplicateKey(image,0,NO);
        owner.textImageBudget = 0;
        if (owner.pins.count != 1 || owner.errors != 1 || image.cost != cost || image.history.document != doc)
            return 615;
        while (owner.pins.count < MaxPins) [owner.pins addObject:image];
        pinDuplicateKey(image,0,NO);
        [owner.pins removeObjectsInRange:NSMakeRange(1,MaxPins-1)];
        if (owner.errors != 2 || owner.pins.count != 1) return 616;
        owner.failShow = YES;
        pinDuplicateKey(image,0,NO);
        owner.failShow = NO;
        if (owner.errors != 3 || owner.pins.count != 1 || owner.recent.count) return 617;
        [image duplicatePin:pinDuplicateItem(image)];
        RSPinPanel *second = owner.pins.lastObject;
        if (owner.pins.count != 2 || second.picture == image.picture || second.history == image.history ||
            second.history.document != doc || second.history.past.count || second.history.future.count ||
            ![second.png isEqual:red] || !pinCanCompare(second) || second.cost != copyCost ||
            !NSEqualSizes(second.natural,image.natural) || !NSContainsRect(image.editorBounds,second.frame) ||
            NSMinX(second.frame) >= NSMinX(image.frame) || NSMinY(second.frame) <= NSMinY(image.frame))
            return 618;
        RSEDocumentApply apply = second.editorCallback;
        if (apply((__bridge CGImageRef)b,blue,nil,NO) || ![second.png isEqual:blue] ||
            second.history.past.lastObject.document != doc || image.history.document != doc ||
            image.history.past.count || ![image.png isEqual:red]) return 619;
        // A flattened revision has no layers. Do not resurrect its earlier
        // document, even when that attachment remains in the source's undo.
        pinDuplicateKey(second,0,NO);
        RSPinPanel *flat = owner.pins.lastObject;
        if (owner.pins.count != 3 || flat.history || ![flat.png isEqual:blue] ||
            flat.picture == second.picture || pinCanCompare(flat)) return 622;
        [flat finishCloseRemembering:NO];
        NSMenuItem *beforeClose = pinDuplicateItem(second);
        [second finishCloseRemembering:YES];
        [second duplicatePin:beforeClose];
        RSSessionPin *closed = [owner.recent entryWithID:owner.recent.shortcutID];
        if (![closed.png isEqual:blue] || !closed.pixels ||
            closed.residentCost != pinReplacementCost((__bridge CGImageRef)closed.pixels,blue.length) ||
            second.history || owner.pins.count != 1 || image.history.document != doc) return 620;
        // Cancelling a privacy review can leave the same picture on screen.
        // Even an old menu targeting that picture must not create a clean copy.
        menu = pinDuplicateItem(image);
        image.history = pinProtectHistory(image.history);
        image.cost = image.history.cost;
        [image duplicatePin:menu];
        pinDuplicateKey(image,0,NO);
        if (pinDuplicateItem(image).enabled || owner.pins.count != 1 || !image.privacy.current ||
            image.history.document || pendingPinEdits != pending) return 621;
        puts("Duplicate pins kept editable text and layers independent and blocked stale or private copies.");
        return 0;
    } @finally {
        for (RSPinPanel *pin in owner.pins.copy) {
            [pin detachInput];
            [pin orderOut:nil];
            [pin close];
        }
        [owner.pins removeAllObjects];
        pinShelf = previous;
    }
}

// Only intercept the final editor-window presentation. Apply, undo, redo and
// stale write-back use the same panel and callbacks as an ordinary annotation.
static int pinPreviewSmoke(void) {
    RSPinShelf *previous = pinShelf;
    RSPinDuplicateShelf *owner = [RSPinDuplicateShelf new];
    pinShelf = owner;
    @try {
        NSRect work = NSMakeRect(-1000,-700,1000,700), anchor = NSMakeRect(-800,-465,300,180);
        CGContextRef bitmap = pinBitmap(400,240,NULL);
        if (!bitmap) return 660;
        CGContextSetRGBFillColor(bitmap,1,0,0,1);
        CGContextFillRect(bitmap,CGRectMake(0,0,400,240));
        id pixels = CFBridgingRelease(CGBitmapContextCreateImage(bitmap));
        CGContextRelease(bitmap);
        if (!pixels) return 661;
        NSMutableData *input = [pngData((__bridge CGImageRef)pixels) mutableCopy];
        RSPreparedPin *ready = pinPreparePreview(input);
        if (!ready || !ready.png.length || pinPreparePreview([@"invalid" dataUsingEncoding:NSUTF8StringEncoding]))
            return 662;
        [input setLength:0];
        if (!ready.png.length || ![pinHex((__bridge CGImageRef)ready.pixels,0,0) isEqual:@"#FF0000"]) return 663;
        owner.pending = 1;
        if (pinPublishPreview(ready,&anchor,work,2,NO) != PinLimit) return 664;
        owner.pending = 0;
        owner.textImageBudget = MaxResident;
        if (pinPublishPreview(ready,&anchor,work,2,NO) != PinLimit) return 665;
        owner.textImageBudget = 0;
        owner.failShow = YES;
        if (pinPublishPreview(ready,&anchor,work,2,YES) != PinUnavailable || owner.editorAccess ||
            owner.pins.count || owner.recent.count) return 666;
        owner.failShow = NO;
        owner.failEditor = YES;
        if (pinPublishPreview(ready,&anchor,work,2,YES) != PinUnavailable ||
            !owner.editorAccess.revoked || owner.editorApply || owner.pins.count || owner.recent.count) return 667;
        owner.failEditor = NO;
        owner.editorAccess = nil;
        if (pinPublishPreview(ready,&anchor,work,2,NO) || owner.pins.count != 1 ||
            owner.editorAccess || owner.editorApply) return 668;
        RSPinPanel *original = owner.pins.firstObject;
        if (!NSEqualRects(original.frame,anchor) || original.zoom != 1.5 ||
            !NSEqualSizes(original.picture.size,NSMakeSize(400,240))) return 669;
        if (pinPublishPreview(ready,&anchor,work,2,YES) || owner.pins.count != 2 ||
            !owner.editorApply || owner.editorAccess.revoked) return 670;
        RSPinPanel *pin = owner.pins.lastObject;
        if (pin == original || pin.editingAccess != owner.editorAccess ||
            !NSEqualRects(pin.frame,anchor) || pin.picture == original.picture) return 671;
        RSPreparedPin *blue = pinPreparePreview(pinBatchFixture(0,1));
        if (!blue || owner.editorApply((__bridge CGImageRef)blue.pixels,blue.png,nil,NO) ||
            ![pin.png isEqual:blue.png] || ![original.png isEqual:ready.png] ||
            ![pin.history.past.lastObject.png isEqual:ready.png] || original.history.past.count) return 672;
        [pin moveHistory:RSUndo];
        if (![pin.png isEqual:ready.png] || ![pin.history.future.lastObject.png isEqual:blue.png] ||
            !owner.editorApply((__bridge CGImageRef)blue.pixels,blue.png,nil,NO)) return 673;
        [pin moveHistory:RSRedo];
        if (![pin.png isEqual:blue.png] || ![original.png isEqual:ready.png] ||
            owner.errors || owner.pending || owner.recent.count) return 674;
        puts("Hover preview pins kept the image frame and isolated annotation, undo and failed launches.");
        return 0;
    } @finally {
        for (RSPinPanel *pin in owner.pins.copy) {
            [pin orderOut:nil];
            [pin close];
        }
        [owner.pins removeAllObjects];
        pinShelf = previous;
    }
}

typedef struct {
    uint8_t key[16];
    NSUInteger count;
    int64_t added;
    bool closed, image;
    uint32_t width, height;
} RSPinIndexProbe;

static void pinIndexProbe(void *context, const uint8_t *key, int64_t added, bool closed,
                          bool image, uint32_t width, uint32_t height) {
    RSPinIndexProbe *result = context;
    if (result->count++) return;
    memcpy(result->key,key,16);
    result->added = added;
    result->closed = closed;
    result->image = image;
    result->width = width;
    result->height = height;
}

static RSPinIndexProbe pinIndexSnapshot(void) {
    RSPinIndexProbe row = {0};
    if (!rustshot_embedded_pins(&row,pinIndexProbe)) row.count = NSNotFound;
    return row;
}

typedef struct { NSUInteger calls; BOOL current, rejected; } RSPinThumbProbe;
static void pinThumbProbe(void *context, const uint8_t *bytes, size_t length) {
    RSPinThumbProbe *probe = context;
    ++probe->calls;
    if (!NSThread.isMainThread) return;
    if (!bytes || !length) { probe->rejected = !bytes && !length; return; }
    NSData *png = nil;
    CGImageRef image = decodeImage([NSData dataWithBytes:bytes length:length],NO,&png);
    if (!image) return;
    probe->current = CGImageGetWidth(image) == 240 && CGImageGetHeight(image) == 60 &&
        [pinHex(image,120,30) isEqual:@"#FF0000"];
    CGImageRelease(image);
}

// No visible panels, personal clipboard, disk snapshots or live screen pixels.
// Hold each delivery until the test changes the pin and polls its revision.
static int pinEmbeddedSmoke(void) {
    if (pinThumbRequests.count || pinThumbTestPost) return 630;
    RSPinShelf *previous = pinShelf;
    RSPinDuplicateShelf *owner = [RSPinDuplicateShelf new];
    pinShelf = owner;
    NSPasteboard *board = nil;
    @try {
        board = [NSPasteboard pasteboardWithUniqueName];
        if (!board || pinIndexSnapshot().count || owner.manager || owner.pins.count) return 631;
        [board clearContents];
        NSInteger startVersion = board.changeCount;
        uint64_t start = rustshot_embedded_pins_revision();
        NSString *body = [@"已提交" stringByPaddingToLength:2500 withString:@"字" startingAtIndex:0];
        RSPinPanel *text = nil;
        if ([owner buildPanel:&text text:body image:NULL png:nil backing:1]) return 632;
        [owner.pins addObject:text];
        text.zoom = 1;
        if (pinIndexSnapshot().count || text.visible) return 633;
        [text setFrame:NSMakeRect(80,70,220,160) display:NO];
        [text orderFrontRegardless];
        RSPinIndexProbe row = pinIndexSnapshot();
        uint64_t seen = rustshot_embedded_pins_revision();
        NSUUID *key = [[NSUUID alloc] initWithUUIDBytes:row.key];
        if (row.count != 1 || row.closed || row.image || row.width || row.height || row.added <= 0 ||
            start == seen || rustshot_embedded_pins_revision() != seen || owner.manager ||
            pinEmbeddedResolve(key) != text || pinEmbeddedPixels(key) || board.changeCount != startVersion)
            return 634;
        if (rustshot_embedded_pin_perform(row.key,RSPinLocate) || !owner.locationMarker ||
            owner.locationMarker.visible || owner.manager || pinEmbeddedPerform(key,RSPinCopy,board) ||
            ![[board stringForType:NSPasteboardTypeString] isEqual:body]) return 635;
        [text beginTextAt:nil];
        if (!text.input || pinIndexSnapshot().count || pinEmbeddedResolve(key)) return 636;
        [text cancelText:nil];
        row = pinIndexSnapshot();
        if (row.count != 1 || pinEmbeddedResolve(key) || rustshot_embedded_pin_perform(row.key,RSPinRestore) == PinOK ||
            rustshot_embedded_pin_perform(row.key,RSPinDuplicate) || owner.pins.count != 2) return 637;
        [owner.pins.lastObject finishCloseRemembering:NO];
        [text finishCloseRemembering:NO];

        CGContextRef bitmap = pinBitmap(480,120,NULL);
        if (!bitmap) return 638;
        CGContextSetRGBFillColor(bitmap,0,0,1,1);
        CGContextFillRect(bitmap,CGRectMake(0,0,480,120));
        id base = CFBridgingRelease(CGBitmapContextCreateImage(bitmap));
        CGContextSetRGBFillColor(bitmap,1,0,0,1);
        CGContextFillRect(bitmap,CGRectMake(0,0,480,120));
        id pixels = CFBridgingRelease(CGBitmapContextCreateImage(bitmap));
        CGContextRelease(bitmap);
        if (!base || !pixels) return 639;
        NSData *png = pngData((__bridge CGImageRef)pixels);
        RSPinPanel *pin = nil;
        if (!png || [owner buildPanel:&pin text:nil image:(__bridge CGImageRef)pixels png:png backing:1])
            return 640;
        [owner.pins addObject:pin];
        pin.zoom = 1;
        [pin orderFrontRegardless];
        RSEPinDocument *doc = [RSEPinDocument new];
        [doc setValue:base forKey:@"basePixels"];
        [doc setValue:@(480*120*4+4096) forKey:@"cost"];
        pinAttachDocument(pin,doc,MaxResident);
        row = pinIndexSnapshot();
        key = [[NSUUID alloc] initWithUUIDBytes:row.key];
        if (row.count != 1 || !row.image || row.width != 480 || row.height != 120 || !pinCanCompare(pin) ||
            pinEmbeddedPerform(key,RSPinCopy,board) || ![[board dataForType:NSPasteboardTypePNG] isEqual:png])
            return 641;
        NSInteger version = board.changeCount;
        dispatch_semaphore_t gate = dispatch_semaphore_create(0);
        __block dispatch_block_t held = nil;
        pinThumbTestPost = ^(dispatch_block_t block){
            held = [block copy];
            dispatch_semaphore_signal(gate);
        };
        BOOL (^tick)(void) = ^BOOL{
            if (dispatch_semaphore_wait(gate,dispatch_time(DISPATCH_TIME_NOW,10*NSEC_PER_SEC))) return NO;
            dispatch_block_t block = held;
            held = nil;
            if (!block) return NO;
            block();
            return YES;
        };
        RSPinThumbProbe fresh = {0}, stale = {0};
        if (!rustshot_embedded_pin_thumbnail(row.key,&fresh,pinThumbProbe) ||
            !rustshot_embedded_pin_thumbnail(row.key,&stale,pinThumbProbe) ||
            !tick() || !tick() || fresh.calls != 1 || !fresh.current || stale.calls || !tick()) return 642;
        seen = rustshot_embedded_pins_revision();
        [pin toggleComparison:nil];
        if (!pin.comparison || !tick() || stale.calls != 1 || !stale.rejected ||
            rustshot_embedded_pins_revision() == seen || pinIndexSnapshot().count ||
            pinEmbeddedPerform(key,RSPinCopy,board) == PinOK || board.changeCount != version) return 643;
        [pin endComparison];
        row = pinIndexSnapshot();
        if (row.count != 1 || pinEmbeddedResolve(key) ||
            rustshot_embedded_pin_perform(row.key,RSPinDuplicate)) return 644;
        RSPinPanel *copy = owner.pins.lastObject;
        RSPinIndexProbe other = pinIndexSnapshot();
        if (copy == pin || other.count != 2 || !memcmp(row.key,other.key,16)) return 645;
        RSPinThumbProbe protectedPreview = {0};
        if (!rustshot_embedded_pin_thumbnail(other.key,&protectedPreview,pinThumbProbe) || !tick()) return 646;
        copy.history = pinProtectHistory(copy.history);
        copy.cost = copy.history.cost;
        if (!tick() || !protectedPreview.rejected || protectedPreview.calls != 1 || pinIndexSnapshot().count != 1 ||
            rustshot_embedded_pin_perform(other.key,RSPinDuplicate) == PinOK) return 647;
        [copy finishCloseRemembering:YES];
        if (owner.recent.count) return 648;
        [pin finishCloseRemembering:YES];
        RSPinIndexProbe closed = pinIndexSnapshot();
        if (closed.count != 1 || !closed.closed || !closed.image || !memcmp(row.key,closed.key,16) ||
            closed.added <= 0 || owner.pins.count || owner.manager ||
            rustshot_embedded_pin_perform(row.key,RSPinLocate) == PinOK ||
            rustshot_embedded_pin_perform(closed.key,RSPinDuplicate) == PinOK ||
            pinEmbeddedPerform([[NSUUID alloc] initWithUUIDBytes:closed.key],RSPinCopy,board) == PinOK)
            return 649;
        RSPinThumbProbe closedPreview = {0};
        if (!rustshot_embedded_pin_thumbnail(closed.key,&closedPreview,pinThumbProbe) ||
            !tick() || !tick() || !closedPreview.current || closedPreview.calls != 1 || owner.pins.count)
            return 650;
        owner.pending = 1;
        if (rustshot_embedded_pin_perform(closed.key,RSPinRestore) != PinLimit || !owner.recent.count)
            return 651;
        owner.pending = 0;
        int restored = rustshot_embedded_pin_perform(closed.key,RSPinRestore);
        if (restored == PinOK) {
            if (owner.pins.count != 1 || owner.recent.count || owner.pins.firstObject.history ||
                rustshot_embedded_pin_perform(closed.key,RSPinRestore) == PinOK) return 652;
            RSPinPanel *restoredPin = owner.pins.firstObject;
            [restoredPin orderOut:nil];
            [restoredPin finishCloseRemembering:YES];
            RSPinIndexProbe hidden = pinIndexSnapshot();
            if (hidden.count != 1 || !hidden.closed || !hidden.image || hidden.width || hidden.height ||
                pinEmbeddedPixels([[NSUUID alloc] initWithUUIDBytes:hidden.key])) return 653;
        } else if (restored != PinNoScreen || NSScreen.screens.count || !owner.recent.count) return 654;
        if (board.changeCount != version || owner.manager || pinThumbRequests.count) return 655;
        puts("Embedded pin entries, guarded thumbnails and independent actions passed.");
        return 0;
    } @finally {
        pinThumbTestPost = nil;
        [pinThumbRequests removeAllObjects];
        [board releaseGlobally];
        pinEndLocation(owner);
        for (RSPinPanel *pin in owner.pins.copy) {
            [pin detachInput];
            [pin orderOut:nil];
            [pin close];
        }
        [owner.pins removeAllObjects];
        pinShelf = previous;
    }
}

static int pinColorSmoke(void) {
    RSPinShelf *previous = pinShelf;
    RSPinShelf *owner = [RSPinShelf new];
    pinShelf = owner;
    RSPinKeyFixture *pin = nil;
    NSUInteger pending = pendingPinEdits;
    @try {
        NSData *red = nil;
        __attribute__((objc_precise_lifetime)) id pixels = CFBridgingRelease(decodeImage(pinBatchFixture(1,0),NO,&red));
        if (!red || !pixels) return 960;
        pin = [[RSPinKeyFixture alloc] initWithContentRect:NSMakeRect(20,20,300,160)
            styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
            backing:NSBackingStoreBuffered defer:NO];
        pin.releasedWhenClosed = NO;
        RSPinCanvas *view = [[RSPinCanvas alloc] initWithFrame:pin.contentView.bounds];
        pin.contentView = view;
        pin.simulatedVisible = YES;
        pin.zoom = 1.5;
        pin.natural = NSMakeSize(4,3);
        pin.picture = [[NSImage alloc] initWithCGImage:(__bridge CGImageRef)pixels size:pin.natural];
        pin.png = red;
        pin.cost = pinReplacementCost((__bridge CGImageRef)pixels,red.length);
        RSEPinDocument *layers = pinDocumentProbe(4096);
        pinAttachDocument(pin,layers,MaxResident);
        [owner.pins addObject:pin];
        NSMenuItem *(^item)(RSPinOperation) = ^NSMenuItem *(RSPinOperation op) {
            for (NSMenuItem *entry in pin.pinMenu.itemArray) {
                NSMenuItem *action = [entry.submenu itemWithTag:op];
                if (action.action == @selector(operate:) && action.target == pin) return action;
            }
            return nil;
        };
        void (^digit)(NSUInteger,BOOL) = ^(NSUInteger n,BOOL repeated) {
            NSString *key = @(n).stringValue;
            [view keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                modifierFlags:0 timestamp:0 windowNumber:0 context:nil characters:key
                charactersIgnoringModifiers:key isARepeat:repeated keyCode:18]];
        };
        NSString *(^hex)(void) = ^NSString *{
            return pinHex([pin.picture CGImageForProposedRect:NULL context:nil hints:nil],0,0);
        };
        if (!item(RSResetImage) || item(RSResetImage).enabled || ![hex() isEqual:@"#FF0000"]) return 961;
        digit(7,NO);
        if (pin.history.tuning.brightness != 10 || ![hex() isEqual:@"#FF1919"] || pin.history.document ||
            pin.history.tuningBase != red || !item(RSResetImage).enabled) return 962;
        digit(8,NO);
        if (pin.png != red || pin.history.tuningBase || ![hex() isEqual:@"#FF0000"] ||
            pin.history.document != layers || pin.history.past.count != 2) return 963;
        digit(5,NO);
        digit(5,YES);
        NSMenuItem *stale = item(RSGray);
        if (stale.state != NSControlStateValueOn || ![hex() isEqual:@"#4D4D4D"]) return 964;
        [pin operate:item(RSInvert)];
        [pin operate:stale];
        if (item(RSGray).state != NSControlStateValueOn || item(RSInvert).state != NSControlStateValueOn ||
            ![hex() isEqual:@"#B2B2B2"]) return 965;
        digit(5,NO);
        if (item(RSGray).state != NSControlStateValueOff || ![hex() isEqual:@"#00FFFF"]) return 966;
        digit(3,NO);
        digit(1,NO);
        if (item(RSMirrorY).state != NSControlStateValueOn || item(RSMirrorX).state != NSControlStateValueOff ||
            pin.picture.size.width != 3 || pin.zoom != 1.5) return 967;
        NSData *turned = pin.png;
        RSSessionPin *snapshot = sessionCaptureOne(pin);
        if (!snapshot || ![pinHex((__bridge CGImageRef)snapshot.pixels,0,0) isEqual:@"#00FFFF"]) return 968;
        digit(0,NO);
        if (pin.png != red || pin.picture.size.width != 4 || pin.zoom != 1.5 ||
            pin.history.document != layers || pin.history.tuningBase) return 969;
        [pin transform:RSUndo crop:CGRectZero];
        if (pin.png != turned || !pin.history.tuning.invert || pin.history.tuning.turns != 1 ||
            pin.history.tuningBase != red || pin.history.document) return 970;
        [pin transform:RSRedo crop:CGRectZero];
        if (pin.png != red || pin.history.document != layers || pin.history.tuningBase) return 971;
        for (NSInteger i=0;i<11;++i) digit(7,NO);
        if (pin.history.tuning.brightness != 100 || item(RSLighter).enabled || ![hex() isEqual:@"#FFFFFF"]) return 972;
        [pin operate:item(RSResetImage)];
        if (pin.png != red || pin.working) return 973;
        digit(6,NO);
        [pin transform:RSCrop crop:CGRectMake(1,1,2,2)];
        NSData *cropped = pin.png;
        if (pin.picture.size.width != 2 || pin.history.tuningBase || pin.history.documentBytes ||
            item(RSResetImage).enabled || ![hex() isEqual:@"#00FFFF"]) return 974;
        for (RSPinStep *step in pin.history.past)
            if (!step.privatePixels || step.tuningBase || step.document) return 975;
        [pin transform:RSUndo crop:CGRectZero];
        if (!pin.privacy.current || sessionCaptureOne(pin) || pin.history.tuningBase) return 976;
        NSData *privateImage = pin.png;
        digit(0,NO);
        digit(7,NO);
        if (pin.png != privateImage || !pin.privacy.current) return 977;
        [pin transform:RSRedo crop:CGRectZero];
        digit(5,NO);
        if (pin.history.tuningBase != cropped || pin.privacy.current) return 978;
        digit(0,NO);
        if (pin.png != cropped || pin.picture.size.width != 2 || ![hex() isEqual:@"#00FFFF"] ||
            pin.history.document || owner.pending || pendingPinEdits != pending) return 979;
        puts("Pin color adjustments toggled independently, restored clipped highlights and respected privacy boundaries.");
        return 0;
    } @finally {
        [owner.pins removeAllObjects];
        pin.simulatedVisible = NO;
        [pin close];
        pinShelf = previous;
    }
}

static int pinLayerSmoke(void) {
    RSPinShelf *previous = pinShelf;
    RSPinDeliveryProbe *owner = [RSPinDeliveryProbe new];
    pinShelf = owner;
    RSPinKeyFixture *pin = nil;
    @try {
        NSData *red = nil, *blue = nil;
        __attribute__((objc_precise_lifetime)) id first = CFBridgingRelease(decodeImage(pinBatchFixture(1,0),NO,&red));
        __attribute__((objc_precise_lifetime)) id second = CFBridgingRelease(decodeImage(pinBatchFixture(0,1),NO,&blue));
        if (!first || !second || !red || !blue) return 530;
        CGImageRef a = (__bridge CGImageRef)first, b = (__bridge CGImageRef)second;
        RSEPinDocument *one = pinDocumentProbe(8192), *two = pinDocumentProbe(4096);
        owner.textImageBudget = MaxResident;
        if (rustshot_macos_pin_document(a,red,one,NO) != PinLimit || owner.pending || owner.calls)
            return 551;
        owner.textImageBudget = 0;
        owner.pending = 1;
        if (rustshot_macos_pin_document(a,red,one,NO) != PinLimit || owner.calls) return 552;
        owner.pending = 0;
        if (rustshot_macos_pin_document(a,red,one,NO) != PinNoScreen || owner.received != one ||
            rustshot_macos_pin_document(a,red,one,YES) != PinNoScreen || owner.received ||
            owner.pending || owner.calls != 2 || owner.pins.count) return 553;
        pin = [[RSPinKeyFixture alloc] initWithContentRect:NSMakeRect(20,20,300,160)
            styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
            backing:NSBackingStoreBuffered defer:NO];
        pin.releasedWhenClosed = NO;
        RSPinCanvas *view = [[RSPinCanvas alloc] initWithFrame:pin.contentView.bounds];
        pin.contentView = view;
        pin.simulatedVisible = YES;
        pin.zoom = 1;
        pin.natural = NSMakeSize(4,3);
        pin.picture = [[NSImage alloc] initWithCGImage:a size:pin.natural];
        pin.png = red;
        pin.cost = pinReplacementCost(a,red.length);
        NSUInteger base = pin.cost;
        pinAttachDocument(pin,pinDocumentProbe(RSEPinDocumentLimit+1),MaxResident);
        pinAttachDocument(pin,one,base+one.cost-1);
        if (pin.cost != base || pin.history) return 531;
        pinAttachDocument(pin,one,base+one.cost);
        [owner.pins addObject:pin];
        if (pin.history.document != one || pin.cost != base+one.cost || pin.history.cost != pin.cost) return 532;
        // Under pressure, keep the inverse PNG before the current document,
        // and the current document before an older editing attachment.
        NSUInteger required = pinReplacementCost(b,blue.length)+red.length;
        RSPinHistory *flat = pinRasterPlan(pin.history,RSNone,b,red,blue,required,two,NO);
        RSPinHistory *partial = pinRasterPlan(pin.history,RSNone,b,red,blue,required+two.cost,two,NO);
        if (pinRasterPlan(pin.history,RSNone,b,red,blue,required-1,two,YES) ||
            flat.cost != required || flat.documentBytes || flat.past.lastObject.png != red ||
            partial.document != two || partial.past.lastObject.document || partial.cost != required+two.cost ||
            pin.history.document != one || pin.privacy.current) return 533;
        RSEDocumentApply apply = pin.editorCallback;
        if (apply(b,blue,two,NO) || !apply(a,red,one,NO) || pin.png != blue ||
            pin.history.document != two || pin.history.past.lastObject.document != one ||
            pin.cost != required+one.cost+two.cost || pin.history.cost != pin.cost) return 534;
        RSSessionPin *snapshot = sessionCaptureOne(pin);
        RSSessionPin *closed = closedRecord(snapshot,pin.png,pin.privacy.current,pin.cost);
        if (!closed || closed.png != blue || closed.residentCost >= pin.cost ||
            ![pinHex((__bridge CGImageRef)closed.pixels,1,1) isEqual:@"#0000FF"]) return 535;
        [pin transform:RSUndo crop:CGRectZero];
        if (pin.png != red || pin.history.document != one || pin.history.future.lastObject.document != two)
            return 536;
        [pin transform:RSRedo crop:CGRectZero];
        if (pin.png != blue || pin.history.document != two || pin.history.past.lastObject.document != one)
            return 537;
        NSUInteger room = pinAvailable(owner,nil);
        if (pinMakeRoom(owner,nil,room+one.cost+1) || pin.history.past.lastObject.document != one ||
            !pinMakeRoom(owner,nil,room+1) || pin.history.document != two ||
            pin.history.past.lastObject.document || pin.history.past.lastObject.png != red ||
            pin.cost != required+two.cost || pin.history.cost != pin.cost) return 538;
        [pin transform:RSInvert crop:CGRectZero];
        if (pin.history.document || pin.history.past.lastObject.document != two) return 539;
        [pin transform:RSUndo crop:CGRectZero];
        if (pin.history.document != two || pin.png != blue) return 540;
        apply = pin.editorCallback;
        [pin setPinThrough:YES revealManager:NO];
        if (!apply(a,red,one,NO)) return 541;
        [pin setPinThrough:NO revealManager:NO];
        if (!apply(a,red,one,NO) || pin.png != blue) return 542;
        // A protective write flattens both sides. Its undo remains private,
        // and redoing it restores just the safe composite.
        apply = pin.editorCallback;
        if (apply(a,red,one,YES) || pin.history.document || pin.history.documentBytes ||
            pin.privacy.current || pin.history.future.count) return 543;
        for (RSPinStep *step in pin.history.past)
            if (step.document || !step.privatePixels) return 544;
        [pin transform:RSUndo crop:CGRectZero];
        if (pin.png != blue || !pin.privacy.current || sessionCaptureOne(pin) ||
            ![pinCheckTarget(pin,pin.picture) isEqual:pinPrivateEditorHint()]) return 545;
        [pin transform:RSRedo crop:CGRectZero];
        if (pin.png != red || pin.privacy.current || pin.history.document) return 546;
        apply = pin.editorCallback;
        if (apply(b,blue,two,NO)) return 547;
        apply = pin.editorCallback;
        if (apply(a,red,one,NO)) return 548;
        [pin transform:RSUndo crop:CGRectZero];
        if (pin.history.document != two || pin.history.future.lastObject.document != one) return 549;
        apply = pin.editorCallback;
        NSUInteger flattened = pin.cost-pin.history.documentBytes;
        RSEPinAccess *access = [RSEPinAccess new];
        pin.editingAccess = access;
        view.tool = RSReadText;
        view.reading = rsDirectReadingFixture();
        [view reviewPrivate:nil];
        [view exitReading:nil];
        [view selectTool:RSNone];
        if (!pin.privacy.current || pin.history.document || pin.history.future.lastObject.document ||
            pin.history.documentBytes || pin.cost != flattened || pin.history.cost != pin.cost ||
            sessionCaptureOne(pin) || !apply(a,red,one,NO) || pin.png != blue) return 550;
        NSMenu *menu = pin.pinMenu;
        NSInteger edit = [menu indexOfItemWithTarget:pin andAction:@selector(editImage:)];
        NSInteger review = [menu indexOfItemWithTarget:view andAction:@selector(readText:)];
        if (!access.revoked || ![pinCheckTarget(pin,pin.picture) isEqual:pinPrivateEditorHint()] ||
            edit < 0 || [menu itemAtIndex:edit].enabled || review < 0 || ![menu itemAtIndex:review].enabled)
            return 554;
        puts("Layered pin editing, budget, privacy and stale writeback checks passed.");
        return 0;
    } @finally {
        [owner.pins removeAllObjects];
        pin.simulatedVisible = NO;
        [pin close];
        pinShelf = previous;
    }
}

// The two grouped windows and the outsider use the real in-process shelf.
// Their ordering is simulated even for rollback. No desktop pixels or files.
static int pinGroupSmoke(void) {
    RSPinShelf *previous = pinShelf;
    RSPinDuplicateShelf *owner = [RSPinDuplicateShelf new];
    pinShelf = owner;
    NSUInteger pending = pendingPinEdits;
    @try {
        [owner makeManager];
        owner.managerOpen = YES;
        owner.hiddenThrough = owner.latestTicket = 37;
        CGContextRef c = pinBitmap(180,100,NULL);
        if (!c) return 900;
        CGContextSetRGBFillColor(c,.2,.6,.8,1);
        CGContextFillRect(c,CGRectMake(0,0,180,100));
        id pixels = CFBridgingRelease(CGBitmapContextCreateImage(c));
        CGContextRelease(c);
        CGImageRef image = (__bridge CGImageRef)pixels;
        RSPinPanel *a = nil, *b = nil, *other = nil;
        if (!image || [owner buildPanel:&a text:nil image:image png:pngData(image) backing:1] ||
            [owner buildPanel:&b text:@"Group draft" image:NULL png:nil backing:1] ||
            [owner buildPanel:&other text:@"Other group" image:NULL png:nil backing:1]) return 901;
        [owner.pins addObjectsFromArray:@[a,b,other]];
        a.zoom = .75;
        a.alphaValue = .65;
        a.locked = a.compact = a.ignoresMouseEvents = YES;
        b.zoom = 1.3;
        other.zoom = 1;
        other.pinGroup = 1;
        for (RSPinPanel *pin in owner.pins) [pin refit];
        [a orderFrontRegardless];
        [other orderFrontRegardless];
        NSRect first = a.frame, second = b.frame;
        NSData *png = a.png;
        [owner.recent remember:b];
        NSInteger closed = owner.recent.shortcutID;
        [owner renderList];
        if (!closed || owner.groupButton || owner.manager.visible) return 902;
        void (^filter)(NSInteger) = ^(NSInteger index) {
            [owner.openGroup selectItemAtIndex:index];
            [owner changePage:owner.openGroup];
        };
        BOOL (^toggle)(void) = ^BOOL {
            NSButton *item = owner.groupButton;
            return item.enabled && item.target == item && item.action == @selector(toggleGroup:) &&
                [item sendAction:item.action to:item.target];
        };
        filter(1); // ungrouped, mixed visibility
        RSPinGroupButton *old = (RSPinGroupButton *)owner.groupButton;
        if (!old.hidePins || !NSContainsRect(owner.manager.contentView.bounds,old.frame) ||
            NSIntersectsRect(old.frame,owner.openGroup.frame) || NSIntersectsRect(old.frame,owner.message.frame) ||
            NSIntersectsRect(old.frame,owner.list.frame) || !toggle() || a.visible || b.visible ||
            !other.visible || ((RSPinGroupButton *)owner.groupButton).hidePins) return 903;
        [old toggleGroup:old];
        if (a.visible || b.visible || !toggle() || !a.visible || !b.visible || !other.visible) return 904;
        if (!a.locked || !a.compact || !a.ignoresMouseEvents || fabs(a.alphaValue-.65) > .01 ||
            a.zoom != .75 || b.zoom != 1.3 || a.png != png || !NSEqualRects(a.frame,first) ||
            !NSEqualRects(b.frame,second) || owner.hiddenThrough != 37 || owner.latestTicket != 37 ||
            owner.recent.shortcutID != closed || owner.recent.count != 1) return 905;
        [b beginTextAt:nil];
        RSPinInput *draft = b.input;
        if (!draft || !toggle() || !a.visible || !b.visible || b.input != draft) return 906;
        [b cancelText:nil];
        [owner renderList];
        if (!toggle() || a.visible || b.visible) return 907;
        ((RSPinDuplicateFixture *)b).failGroupReveal = YES;
        if (!toggle() || a.visible || b.visible || !other.visible) return 908;
        ((RSPinDuplicateFixture *)b).failGroupReveal = NO;
        b.history = pinProtectHistory(nil);
        if (!toggle() || a.visible || b.visible) return 909;
        b.history = nil;
        ++b.contentEpoch;
        if (!toggle() || a.visible || b.visible) return 910;
        b.pinGroup = 2; // the rendered button must not apply to a different batch
        if (!toggle() || a.visible || b.visible) return 911;
        b.pinGroup = 0;
        [owner renderList];
        old = (RSPinGroupButton *)owner.groupButton;
        filter(2); // group 1
        [old toggleGroup:old];
        if (a.visible || b.visible || !other.visible || !toggle() || other.visible) return 912;
        old = (RSPinGroupButton *)owner.groupButton;
        owner.pages.selectedSegment = 1;
        [owner changePage:nil];
        [old toggleGroup:old];
        if (owner.groupButton || other.visible || owner.recent.shortcutID != closed) return 913;
        owner.pages.selectedSegment = 0;
        filter(4); // empty group
        if (!owner.groupButton || owner.groupButton.enabled || toggle()) return 914;
        filter(2);
        if (!toggle() || !other.visible || a.visible || b.visible) return 915;
        filter(1);
        owner.managerOpen = NO;
        old = (RSPinGroupButton *)owner.groupButton;
        [old toggleGroup:old];
        if (owner.manager.visible || a.visible || b.visible || !other.visible ||
            pendingPinEdits != pending || owner.errors) return 916;
        puts("Pin group visibility preserved layout, locks, privacy and other groups.");
        return 0;
    } @finally {
        owner.managerOpen = NO;
        for (RSPinPanel *pin in owner.pins.copy) {
            [pin detachInput];
            [pin orderOut:nil];
            [pin close];
        }
        [owner.pins removeAllObjects];
        [owner.manager close];
        pinShelf = previous;
    }
}

static RSPinRowButton *pinFixtureRow(RSPinShelf *owner) {
    NSView *doc = owner.list.documentView;
    for (NSView *child in doc.subviews)
        if ([child isKindOfClass:RSPinRowButton.class]) return (RSPinRowButton *)child;
    return nil;
}

// Drive the same controls and responder as the desktop. No real manager,
// outline or pin is ordered front. The input is a fresh synthetic raster.
static int pinManagerSmoke(void) {
    RSPinShelf *previous = pinShelf;
    RSPinShelf *owner = pinShelf = [RSPinShelf new];
    RSPinKeyFixture *pin = nil;
    NSUInteger pending = pendingPinEdits;
    @try {
        [owner makeManager];
        owner.managerOpen = YES;
        pin = [[RSPinKeyFixture alloc] initWithContentRect:NSMakeRect(20,20,300,160)
            styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
            backing:NSBackingStoreBuffered defer:NO];
        pin.releasedWhenClosed = NO;
        RSPinCanvas *view = [[RSPinCanvas alloc] initWithFrame:pin.contentView.bounds];
        pin.contentView = view;
        [pin setPlainText:@"Synthetic pin"];
        pin.simulatedVisible = YES;
        pin.zoom = .7;
        pin.alphaValue = .65;
        pin.locked = pin.compact = pin.ignoresMouseEvents = YES;
        pin.pinGroup = 1;
        [owner.pins addObject:pin];
        NSRect original = pin.frame;
        [owner.openGroup selectItemAtIndex:2];
        [owner.closedGroup selectItemAtIndex:4];
        [owner changePage:nil];
        RSPinRowButton *row = pinFixtureRow(owner);
        if (!row || row.pin != pin || owner.openGroup.hidden || !owner.closedGroup.hidden ||
            owner.manager.visible || !NSContainsRect(owner.manager.contentView.bounds,owner.openGroup.frame) ||
            NSIntersectsRect(owner.openGroup.frame,owner.message.frame)) return 501;
        // RSPinKeyFixture records delivery instead of writing to a pasteboard.
        RSPinManagerCopyButton *textCopy = (RSPinManagerCopyButton *)pin.managerCopy;
        if (!textCopy.enabled || ![textCopy sendAction:textCopy.action to:textCopy.target] || pin.result != 1)
            return 980;
        pin.result = 0;
        NSMenu *menu = row.commands;
        NSMenuItem *through = [menu itemWithTag:RSPinRowThrough];
        if (!through.enabled || through.state != NSControlStateValueOn ||
            [menu itemWithTag:RSPinRowLock].state != NSControlStateValueOn ||
            [menu itemWithTag:RSPinRowGroup+1].enabled) return 502;
        [row applyPinCommand:through];
        [row applyPinCommand:through];
        if (pin.ignoresMouseEvents || !pin.locked || pinOpenGroup(owner) != 1 || owner.manager.visible)
            return 503;
        [row applyPinCommand:[row.commands itemWithTag:RSPinRowLock]];
        if (pin.locked || !pin.compact || !NSEqualRects(pin.frame,original) ||
            fabs(pin.alphaValue-.65) > .01 || pin.zoom != .7) return 504;
        [row applyPinCommand:[row.commands itemWithTag:RSPinRowLocate]];
        if (!owner.locationMarker || owner.locationMarker.visible || !owner.locationMarker.ignoresMouseEvents ||
            !NSEqualRects(pin.frame,original) || !pin.compact || pin.zoom != .7) return 505;
        pinEndLocation(owner);
        NSRect work = NSMakeRect(-900,-400,900,600);
        if (!NSEqualRects(pinLocationFrame(NSMakeRect(-960,-430,260,100),work),NSMakeRect(-900,-400,200,70)) ||
            !NSIsEmptyRect(pinLocationFrame(NSMakeRect(400,200,300,300),work)) ||
            !NSIsEmptyRect(pinLocationFrame(NSMakeRect(-904,-390,5,80),work))) return 506;
        NSMenuItem *stale = [row.commands itemWithTag:RSPinRowLock];
        ++pin.contentEpoch;
        [row applyPinCommand:stale];
        if (pin.locked) return 507;
        pin.working = YES;
        if ([row.commands itemWithTag:RSPinRowThrough].enabled ||
            [row.commands itemWithTag:RSPinRowGroup+2].enabled) return 508;
        pin.working = NO;
        stale = [row.commands itemWithTag:RSPinRowLocate];
        pin.history = pinProtectHistory(nil);
        [row applyPinCommand:stale];
        if (owner.locationMarker || [row.commands itemWithTag:RSPinRowLocate].enabled) return 509;
        [textCopy copyDisplayedPin:textCopy];
        if (pin.result) return 981;
        pin.history = nil;
        pin.simulatedVisible = NO;
        [textCopy copyDisplayedPin:textCopy];
        if (pin.result) return 982;
        if ([row.commands itemWithTag:RSPinRowLocate].enabled) return 510;
        [row applyPinCommand:[row.commands itemWithTag:RSPinRowGroup+2]];
        if (pin.pinGroup != 2 || pin.visible || !pin.compact || pin.zoom != .7) return 511;
        [owner renderList];
        if (pinFixtureRow(owner)) return 512;
        [owner.openGroup selectItemAtIndex:3];
        [owner changePage:nil];
        row = pinFixtureRow(owner);
        if (!row || [pin.managerTitle.stringValue containsString:@"Synthetic"]) return 513;
        if (!pin.managerCopy || pin.managerCopy.enabled) return 983;
        stale = [row.commands itemWithTag:RSPinRowThrough];
        owner.pages.selectedSegment = 1;
        [owner changePage:nil];
        [owner updateManagerLanguage];
        if (owner.closedGroup.indexOfSelectedItem != 4 || !owner.openGroup.hidden ||
            owner.closedGroup.hidden || pinOpenGroup(owner) != 2) return 514;
        owner.pages.selectedSegment = 0;
        [owner changePage:nil];
        [row applyPinCommand:stale];
        if (pin.ignoresMouseEvents || !pinFixtureRow(owner)) return 515;
        pin.simulatedVisible = YES;
        pin.compact = NO;
        pin.text = nil;
        CGContextRef ctx = pinBitmap(200,100,NULL);
        if (!ctx) return 516;
        CGContextSetRGBFillColor(ctx,1,.5,0,1);
        CGContextFillRect(ctx,CGRectMake(0,0,200,100));
        id pixels = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
        CGContextRelease(ctx);
        if (!pixels) return 517;
        pin.natural = NSMakeSize(200,100);
        pin.picture = [[NSImage alloc] initWithCGImage:(__bridge CGImageRef)pixels size:pin.natural];
        pin.png = pngData((__bridge CGImageRef)pixels);
        pin.cost = pinReplacementCost((__bridge CGImageRef)pixels,pin.png.length);
        if (!pin.png) return 518;
        [owner renderList];
        RSPinManagerCopyButton *pictureCopy = (RSPinManagerCopyButton *)pin.managerCopy;
        [textCopy copyDisplayedPin:textCopy];
        if (pin.result || !pictureCopy.enabled ||
            ![pictureCopy sendAction:pictureCopy.action to:pictureCopy.target] || pin.result != 1) return 984;
        pin.result = 0;
        pin.history = pinProtectHistory(nil);
        [pictureCopy copyDisplayedPin:pictureCopy]; // Click before the coalesced redraw.
        if (pin.result) return 985;
        [pin concealManagerPreview];
        if (pictureCopy.enabled || pin.managerImage.image) return 986;
        [owner renderList];
        RSPinManagerCopyButton *protectedCopy = (RSPinManagerCopyButton *)pin.managerCopy;
        if (!protectedCopy || protectedCopy.enabled || protectedCopy.source) return 987;
        pin.history = nil;
        [owner renderList];
        [pictureCopy copyDisplayedPin:pictureCopy];
        [protectedCopy copyDisplayedPin:protectedCopy];
        NSButton *current = pin.managerCopy;
        if (pin.result || !current.enabled || ![current sendAction:current.action to:current.target] ||
            pin.result != 1) return 988;
        pin.result = 0;
        void (^digit)(NSUInteger,BOOL) = ^(NSUInteger n,BOOL repeated) {
            NSString *text = @(n).stringValue;
            [view keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                modifierFlags:0 timestamp:0 windowNumber:0 context:nil characters:text
                charactersIgnoringModifiers:text isARepeat:repeated keyCode:18]];
        };
        pin.locked = YES;
        digit(1,NO);
        pin.locked = NO;
        digit(3,YES);
        [view selectTool:RSCrop];
        digit(4,NO);
        [view selectTool:RSNone];
        if (pin.lastTransform || pinImageKey(@"0") != RSResetImage || pinImageKey(@"９") || pinImageKey(@"10")) return 519;
        RSPinOperation expected[] = {RSRight,RSLeft,RSMirrorX,RSMirrorY,RSGray,RSInvert,RSLighter,RSDarker};
        for (NSUInteger i=0; i<8; ++i) {
            digit(i+1,NO);
            if (pin.lastTransform != expected[i] || pin.working || pendingPinEdits != pending ||
                pin.picture.size.width != (i == 0 ? 100 : 200)) return 520+(int)i;
        }
        if (owner.manager.visible || !pin.history.past.count || owner.pending) return 528;
        // Even a visible replacement cannot be copied through the old row.
        [current sendAction:current.action to:current.target];
        if (pin.result) return 989;
        puts("Pin manager copied visible rows and refused hidden, protected and replaced content.");
        puts("Open pin controls, group filters, location and image shortcuts passed.");
        return 0;
    } @finally {
        pinEndLocation(owner);
        owner.managerOpen = NO;
        [owner.pins removeAllObjects];
        [owner.manager close];
        pin.simulatedVisible = NO;
        [pin close];
        pinShelf = previous;
    }
}

static int pinClosedPageSmoke(RSPinShelf *owner, RSPinKeyFixture *pin) {
    RSClosedPins *recent = owner.recent;
    pin.pinGroup = 1;
    [recent remember:pin];
    NSInteger first = recent.shortcutID;
    pin.pinGroup = 0;
    [recent remember:pin];
    NSInteger second = recent.shortcutID;
    if (!first || second <= first || recent.count != 2 || recent.cost != 2 * pin.cost) return 5;
    owner.pages.selectedSegment = 1;
    [owner.closedGroup selectItemAtIndex:2]; // group 1
    [owner changePage:nil];
    if (owner.manager.visible || !owner.showButton.hidden || owner.latestButton.hidden ||
        !owner.latestButton.enabled || owner.latestButton.tag != first) return 6;
    NSButton *forget = nil, *reopen = nil;
    NSView *doc = owner.list.documentView;
    for (NSView *view in doc.subviews) {
        if ([view isKindOfClass:NSImageView.class] || ([view isKindOfClass:NSTextField.class] &&
            [((NSTextField *)view).stringValue containsString:pin.text])) return 7;
        if (![view isKindOfClass:NSButton.class]) continue;
        NSButton *control = (NSButton *)view;
        if (control.action == @selector(forgetRecord:)) forget = control;
        if (control.action == @selector(reopenRecord:)) reopen = control;
    }
    if (forget.tag != first || reopen.tag != first || reopen.target != owner || forget.target != owner) return 8;
    [owner forgetRecord:forget];
    [owner forgetRecord:forget]; // detached controls cannot target the shifted row
    if (owner.latestButton.enabled || recent.count != 1 || recent.shortcutID != second) return 9;
    pin.history = pinProtectHistory(nil);
    [recent remember:pin];
    pin.history = nil;
    if (recent.count != 1 || recent.shortcutID || recent.cost != pin.cost) return 10;
    owner.textImageBudget = MaxResident - pin.cost;
    if ([owner canReplace:nil cost:1]) return 11;
    __block BOOL verified = NO;
    BOOL consumed = [recent consume:second publish:^BOOL(RSSessionPin *item) {
        verified = [owner canReplace:nil cost:pin.cost] && ![owner canReplace:nil cost:pin.cost+1] &&
            sessionStillCurrent(owner,@[item],owner.generation);
        [recent forgetGroup:AllPinGroups];
        verified = verified && !sessionStillCurrent(owner,@[item],owner.generation);
        return YES;
    }];
    owner.textImageBudget = 0;
    if (consumed || !verified || recent.count || recent.cost) return 12;
    [owner renderList];
    return 0;
}

static int historyMenuSmoke(BOOL zh) {
    RSPinChoice *choice = [RSPinChoice new];
    uint64_t reverse = 1ull << 32, plain = 1ull << 31, paste = 1ull << 30;
    uint64_t actions = 1 | 8 | 16 | 1024 | 4096 | 64 | 512 | 131072 | reverse | plain | paste;
    NSMenu *mixed = historyItemMenu(choice,actions,0,@"Reader",nil,(RSHistorySummary){5,1,3,1});
    NSMenuItem *title = [mixed itemAtIndex:0];
    if (title.action || title.enabled || title.tag || ![title.title isEqual:
        (zh ? @"混合选择 5 项 · 按选择顺序" : @"5 mixed items · Selection order")]) return 81;
    if ([mixed itemAtIndex:1].tag != 1 || [mixed itemAtIndex:2].tag != paste ||
        [mixed itemAtIndex:3].tag != 1024 || [mixed itemAtIndex:4].tag != 4096 ||
        [mixed itemAtIndex:5].tag != 64 || ![[mixed itemAtIndex:6] isSeparatorItem] ||
        [mixed itemAtIndex:mixed.numberOfItems-1].tag != 512) return 82;
    if (![[mixed itemWithTag:8].title isEqual:(zh ? @"仅复制文字（3 项）" : @"Copy Text Only (3)")] ||
        ![[mixed itemWithTag:plain].title containsString:(zh ? @"（3 项）到 Reader" : @"(3) to Reader")] ||
        ![[mixed itemWithTag:131072].title containsString:(zh ? @"首项" : @"First Item")]) return 83;
    uint64_t seen = 0;
    for (NSMenuItem *item in mixed.itemArray) {
        if (item == title || [item isSeparatorItem]) continue;
        if (!item.tag || (seen & item.tag) || item.target != choice || item.action != @selector(selectItem:))
            return 84;
        seen |= item.tag;
    }
    if (seen != actions || choice.selected) return 85;
    [mixed performActionForItemAtIndex:[mixed indexOfItemWithTag:reverse]];
    if (choice.selected != reverse) return 86;

    // A hidden type summary and a missing paste target cannot add commands.
    NSMenu *hidden = historyItemMenu(choice,1|plain|paste,0,nil,nil,(RSHistorySummary){51,0,0,0});
    if (hidden.numberOfItems != 2 || ![[hidden itemAtIndex:0].title isEqual:
        (zh ? @"已选 51 项 · 按选择顺序" : @"51 selected · Selection order")]) return 87;
    NSMenu *single = historyItemMenu(choice,1,0,nil,nil,(RSHistorySummary){1,0,0,0});
    if (single.numberOfItems != 1 || [single itemAtIndex:0].tag != 1) return 88;
    NSMenu *images = historyItemMenu(choice,1|524288,524288,nil,nil,(RSHistorySummary){2,2,0,0});
    if (![[images itemAtIndex:0].title hasPrefix:(zh ? @"已选 2 张图片" : @"2 images")] ||
        [images itemWithTag:524288] || ![[images itemAtIndex:images.numberOfItems-1].submenu itemWithTag:524288])
        return 89;
    return 0;
}

int rustshot_pin_language_smoke(RSUITestSwitch choose) {
    @autoreleasepool {
        RSPinShelf *fixture = [RSPinShelf new];
        RSPinKeyFixture *pin = nil;
        NSUInteger pending = pendingPinEdits;
        @try {
            [fixture makeManager];
            pin = [[RSPinKeyFixture alloc] initWithContentRect:NSMakeRect(0,0,400,200)
                styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
                backing:NSBackingStoreBuffered defer:NO];
            pin.releasedWhenClosed = NO;
            pin.contentView = [[RSPinCanvas alloc] initWithFrame:pin.contentView.bounds];
            [pin setPlainText:@"Original"];
            pin.cost = pin.text.length * 2;
            pin.zoom = 1;
            pin.simulatedVisible = YES;
            int page = pinClosedPageSmoke(fixture,pin);
            if (page) return page;
            [shelf().pins addObject:pin];
            [pin beginTextAt:nil];
            RSPinInput *input = pin.input;
            [input insertText:@"草稿" replacementRange:NSMakeRange(0,input.string.length)];
            [input setSelectedRange:NSMakeRange(0,1)];
            for (int i = 0; i < 3; ++i) {
                BOOL zh = choose(i != 1);
                int history = historyMenuSmoke(zh);
                if (history) return history;
                if (fixture.manager.visible || ![fixture.manager.title isEqual:(zh ? @"EaClip · 贴图管理" : @"EaClip · Pins")] ||
                    ![fixture.showButton.title isEqual:(zh ? @"显示全部" : @"Show All")] ||
                    ![[fixture.arrangement itemAtIndex:1].title isEqual:(zh ? @"平铺可见贴图" : @"Tile Visible Pins")]) return 1;
                if (fixture.pages.selectedSegment != 1 || fixture.closedGroup.indexOfSelectedItem != 2 ||
                    ![[fixture.pages labelForSegment:1] isEqual:(zh ? @"最近关闭 (0)" : @"Recently Closed (0)")] ||
                    ![fixture.closedGroup.titleOfSelectedItem isEqual:(zh ? @"第 1 组" : @"Group 1")]) return 13;
                if (!input || input != pin.input || !input.dirty || pendingPinEdits != pending+1 ||
                    ![pin.text isEqual:@"Original"] || ![input.string isEqual:@"草稿"] ||
                    !NSEqualRanges(input.selectedRange,NSMakeRange(0,1)) ||
                    ![input.buttons.lastObject.title isEqual:(zh ? @"应用" : @"Apply")]) return 2;
            }
            puts("History menus kept selection counts, mixed text labels and first-item commands separate from actions.");
            [pin cancelText:nil];
            return pendingPinEdits == pending && !pin.input && [pin.text isEqual:@"Original"] ? 0 : 3;
        } @catch (NSException *error) { return 4; }
        @finally {
            [pin detachInput];
            if (pin) [shelf().pins removeObjectIdenticalTo:pin];
            pin.simulatedVisible = NO;
            [pin close];
            [fixture.manager close];
        }
    }
}

static int pinInlineSmoke(RSPinKeyFixture *pin) {
    NSUInteger pending = pendingPinEdits;
    NSString *source = [@"原" stringByPaddingToLength:2500 withString:@"文" startingAtIndex:0];
    [pin setPlainText:source];
    pin.cost = source.length * 2;
    pin.simulatedVisible = YES;
    [shelf().pins addObject:pin];
    @try {
        pin.locked = YES;
        [pin beginTextAt:nil];
        if (pin.input || pin.working) return 31;
        pin.locked = NO;
        [pin beginTextAt:nil];
        RSPinInput *input = pin.input;
        if (!input || ![input.string isEqual:source] || [input.string isEqual:pin.preview] ||
            input.richText || input.importsGraphics || !pin.working || sessionCaptureOne(pin)) return 32;
        if ([pin.pinMenu indexOfItemWithTarget:input andAction:@selector(copyFull:)] < 0) return 33;
        [input setSelectedRange:NSMakeRange(0,1)];
        [input setMarkedText:@"zhong" selectedRange:NSMakeRange(5,0) replacementRange:NSMakeRange(0,1)];
        if (!input.hasMarkedText) return 34;
        NSRect typing = pin.frame;
        pinApplyPreset(pin,0,nil);
        if (pinCanUsePreset(pin) || pinPresetItem(pin,0) || !NSEqualRects(typing,pin.frame) ||
            !input.hasMarkedText) return 936;
        [pin applyText:input];
        [pin cancelText:input];
        if (pin.input != input || ![pin.text isEqual:source]) return 35;
        [input insertText:@"中" replacementRange:input.markedRange];
        if (input.hasMarkedText || !input.dirty || pendingPinEdits != pending+1) return 36;
        NSString *draft = input.string.copy;
        [pin orderOut:nil];
        pin.simulatedVisible = NO;
        [pin applyText:input];
        if (pin.input != input || ![input.string isEqual:draft] || ![pin.text isEqual:source] ||
            !input.dirty || sessionCaptureOne(pin)) return 37;
        pin.simulatedVisible = YES;
        [pin toggleLock:nil];
        [pin togglePassThrough:nil];
        if (pin.locked || pin.ignoresMouseEvents) return 38;
        [pin applyText:input];
        if (pin.input || pin.working || ![pin.text isEqual:draft] || pendingPinEdits != pending ||
            ![pin.history.past.lastObject.text isEqual:source] || pin.cost != pin.history.cost) return 39;
        [pin beginTextAt:nil];
        [pin.input insertText:@"丢弃" replacementRange:NSMakeRange(0,1)];
        [pin.input cancelOperation:nil];
        if (pin.input || pin.working || ![pin.text isEqual:draft] || pendingPinEdits != pending ||
            pin.history.past.count != 1 || pin.cost != pin.history.cost) return 40;
        return 0;
    } @finally {
        [pin detachInput];
        [shelf().pins removeObjectIdenticalTo:pin];
        pin.simulatedVisible = NO;
    }
}

// A hidden AppKit panel exercises real mouse, keyboard, menu and history
// dispatch. The fixture intercepts dragging, closing and clipboard publishing.
static int pinFindSmoke(RSPinKeyFixture *pin, RSPinCanvas *view) {
    NSData *original = pin.png;
    NSUInteger pending = pendingPinEdits;
    NSRect beforeFind = pin.frame;
    pin.result = 0;
    NSEvent *find = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:NSEventModifierFlagCommand timestamp:2 windowNumber:0 context:nil
        characters:@"f" charactersIgnoringModifiers:@"f" isARepeat:NO keyCode:3];
    RSPinDirect *ticket = pinDirectTicket(pin);
    ticket.request = pinReadRequest(); // never performed
    view.direct = ticket;
    if (![view performKeyEquivalent:find] || !NSEqualRects(beforeFind,pin.frame) ||
        !view.find.waiting || view.readingRequest ||
        view.find.visible || view.direct != ticket || sessionCaptureOne(pin)) return 101;
    RSPinFind *panel = view.find;
    panel.field.stringValue = @"a";
    [panel updateQuery];
    if (panel.hits || panel.highlight.enabled || panel.selectButton.enabled) return 102;
    RSPinReading *reading = rsDirectReadingFixture();
    pinDirectFinish(view,ticket,reading);
    if (view.reading != reading || panel.hits.count != 3 || !panel.highlight.enabled ||
        panel.index || panel.waiting || ![view performKeyEquivalent:find] || view.find != panel) return 103;
    CGContextRef preview = pinBitmap(100,100,NULL);
    if (!preview) return 122;
    BOOL projected = NO;
    [NSGraphicsContext saveGraphicsState];
    @try {
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:preview flipped:NO];
        CGContextClearRect(preview,CGRectMake(0,0,100,100));
        [panel.hits drawInFrame:NSMakeRect(0,0,100,100) current:panel.index];
        CGContextFlush(preview);
        uint8_t *p = CGBitmapContextGetData(preview);
        projected = p[(32*100+20)*4+3] && p[(75*100+20)*4+3] && !p[(50*100+20)*4+3];
    } @finally {
        [NSGraphicsContext restoreGraphicsState];
        CGContextRelease(preview);
    }
    if (!projected) return 123;
    [panel.previous sendAction:panel.previous.action to:panel.previous.target];
    if (panel.index != 2) return 104;
    [panel.nextButton sendAction:panel.nextButton.action to:panel.nextButton.target];
    if (panel.index) return 105;
    [panel.selectButton sendAction:panel.selectButton.action to:panel.selectButton.target];
    if (view.find || ![view.reading.selectedText isEqual:@"a"] || view.tool != RSReadText || pin.result) return 106;
    [view exitReading:nil];
    if (view.tool || view.reading || view.readyText != reading) return 107;
    [view performKeyEquivalent:find];
    panel = view.find;
    panel.field.stringValue = @"Bravo";
    [panel updateQuery];
    if (!panel.highlight.enabled || ![panel boxesToMark].count) return 108;
    panel.field.stringValue = @"new draft";
    if ([panel boxesToMark]) return 109;
    [panel dismiss];
    if (view.tool || view.find || view.reading || view.readyText != reading) return 110;
    [view performKeyEquivalent:find];
    panel = view.find;
    panel.field.stringValue = @"Alpha";
    [panel updateQuery];
    if (panel.hits.count != 1 || [panel boxesToMark].count != 2) return 111;
    [panel.highlight sendAction:panel.highlight.action to:panel.highlight.target];
    if (view.tool || view.find || view.direct || pin.working || pin.history.past.count != 1 ||
        ![pin.history.past.lastObject.png isEqual:original] || [pin.png isEqual:original] || pin.result) return 112;
    NSData *marked = pin.png;
    CGImageRef image = [pin.picture CGImageForProposedRect:NULL context:nil hints:nil];
    if (!image || [pinHex(image,25,32) isEqual:@"#FFFFFF"] || ![pinHex(image,25,75) isEqual:@"#FFFFFF"]) return 113;
    [pin transform:RSUndo crop:CGRectZero];
    if (![pin.png isEqual:original]) return 114;
    [pin transform:RSRedo crop:CGRectZero];
    if (![pin.png isEqual:marked]) return 115;
    NSMenuItem *invert = nil;
    for (NSMenuItem *item in pin.pinMenu.itemArray) {
        NSMenuItem *candidate = [item.submenu itemWithTag:RSInvert];
        if (candidate.action == @selector(operate:)) invert = candidate;
    }
    if (!invert) return 116;
    [pin operate:invert];
    image = [pin.picture CGImageForProposedRect:NULL context:nil hints:nil];
    if (![pinHex(image,25,75) isEqual:@"#000000"] || pin.history.past.count != 2) return 117;
    [pin operate:invert]; // stale item
    [panel markHits:nil]; // stale panel
    if (pin.history.past.count != 2 || pendingPinEdits != pending) return 118;
    view.direct = pinDirectTicket(pin);
    pinDirectFinish(view,view.direct,rsDirectReadingFixture());
    [view performKeyEquivalent:find];
    panel = view.find;
    panel.field.stringValue = @"Bravo";
    [panel updateQuery];
    if (!panel.current) return 119;
    [pin orderOut:nil];
    if (panel.current || [panel boxesToMark] || view.find || panel.field.stringValue.length) return 120;
    pin.history = pinProtectHistory(pin.history);
    [view performKeyEquivalent:find];
    if (view.find || view.tool || pin.result || sessionCaptureOne(pin)) return 121;
    return 0;
}

static NSMenuItem *pinScanItem(NSMenu *menu, BOOL table) {
    for (NSMenuItem *item in menu.itemArray)
        if ([item.representedObject isKindOfClass:RSPinScan.class] && item.tag == (table ? 1 : 0)) return item;
    return nil;
}

static int pinScanSmoke(RSPinKeyFixture *pin, RSPinCanvas *view) {
    NSUInteger pending = pendingPinEdits;
    NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
    if (!board) return 160;
    @try {
        NSMenu *menu = pin.pinMenu;
        NSMenuItem *code = pinScanItem(menu,NO), *table = pinScanItem(menu,YES);
        RSPinScan *scan = code.representedObject;
        if (!code.enabled || !table.enabled || code.target != scan || table.target != scan ||
            code.action != @selector(run:) || table.action != @selector(run:) || ![scan begin] ||
            !scan.current || !pin.working || pendingPinEdits != pending+1 || [scan begin]) return 161;
        NSString *payload = @"https://example.invalid/\n\n物品 AB12";
        NSData *utf8 = [payload dataUsingEncoding:NSUTF8StringEncoding];
        NSMutableData *wire = [NSMutableData data];
        pinScanCollect((__bridge void *)wire,utf8.bytes,4*MaxText+1);
        if (wire.length) return 180;
        pinScanCollect((__bridge void *)wire,utf8.bytes,utf8.length);
        NSString *text = pinScanResult(NO,wire);
        if (![text isEqual:payload] || pinScanResult(YES,wire)) return 181;
        NSData *json = [@"[[\"A\",\"B\"],[\"1\",\"2\"]]" dataUsingEncoding:NSUTF8StringEncoding];
        if (![pinScanResult(YES,json) isEqual:@[@[@"A",@"B"],@[@"1",@"2"]]]) return 182;
        NSInteger untouched = board.changeCount;
        NSAlert *review = pinCodeReview(text);
        NSTextView *preview = [(NSScrollView *)review.accessoryView documentView];
        if (![preview.string isEqual:text] || preview.editable || preview.selectable || preview.richText ||
            preview.automaticLinkDetectionEnabled || preview.automaticDataDetectionEnabled ||
            board.changeCount != untouched || ![scan copyCodes:text to:board] ||
            ![[board stringForType:NSPasteboardTypeString] isEqual:text] ||
            ![board.types containsObject:@"cc.alinko.eaclip.internal"] ||
            [board.types containsObject:NSPasteboardTypeURL]) return 162;
        NSInteger version = board.changeCount;
        [scan finish];
        if (pin.scan || pin.working || !pin.visible || scan.canStart ||
            [scan copyCodes:@"stale" to:board] || pendingPinEdits != pending) return 163;
        NSMenuItem *stale = pinScanItem(pin.pinMenu,YES);
        ++pin.contentEpoch;
        [(RSPinScan *)stale.target run:stale];
        if (pin.scan || pin.working || shelf().pending) return 164;
        scan = pinScanItem(pin.pinMenu,YES).representedObject;
        if (![scan begin]) return 165;
        NSData *png = pin.png;
        pin.png = [@"changed" dataUsingEncoding:NSUTF8StringEncoding];
        if (scan.current || [scan copyCodes:@"stale" to:board]) return 166;
        [scan review:@[@[@"stale"]] table:YES status:0];
        pin.png = png;
        if (pin.scan || pin.working || scan.current) return 167;
        scan = pinScanItem(pin.pinMenu,YES).representedObject;
        if (![scan begin]) return 168;
        scan.presenting = YES;
        pinScanSwitch(pin);
        if (!scan.current) return 169;
        pinScanSwitch(nil);
        if (pin.scan || scan.current || [scan copyCodes:@"stale" to:board]) return 170;
        RSPinScan *later = pinScanItem(pin.pinMenu,NO).representedObject;
        if (![later begin]) return 171;
        [scan finish];
        if (!later.current) return 172;
        [view cancelOperation:nil];
        if (later.current || pin.scan || pin.working || !pin.visible) return 173;
        pin.history = pinProtectHistory(nil);
        if (pinScanItem(pin.pinMenu,YES).enabled || pinScanItem(pin.pinMenu,NO).enabled) return 174;
        pin.history = nil;
        pin.redacting = YES;
        if (pinScanItem(pin.pinMenu,YES).enabled || pinScanItem(pin.pinMenu,NO).enabled) return 175;
        pin.redacting = NO;
        later = pinScanItem(pin.pinMenu,NO).representedObject;
        if (![later begin]) return 176;
        [pin orderOut:nil];
        [later review:text table:NO status:0];
        if (pin.scan || pin.working || board.changeCount != version || pendingPinEdits != pending) return 177;
        return 0;
    } @finally {
        [pin.scan cancel];
        [board releaseGlobally];
    }
}

static NSMenuItem *pinSmokeMarkColor(NSMenu *menu, NSInteger index) {
    for (NSMenuItem *item in menu.itemArray) {
        NSMenuItem *choice = [item.submenu itemWithTag:index];
        if (choice.action == @selector(chooseMarkColor:)) return choice;
    }
    return nil;
}

// Both mark tests use fresh, hidden panels. The real worker and history
// path run synchronously only in this fixture.
static RSPinKeyFixture *pinMarkFixture(RSPinKeyFixture *source) {
    RSPinKeyFixture *pin = [[RSPinKeyFixture alloc] initWithContentRect:NSMakeRect(0,0,400,200)
        styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    pin.releasedWhenClosed = NO;
    RSPinCanvas *view = [[RSPinCanvas alloc] initWithFrame:pin.contentView.bounds];
    pin.contentView = view;
    pin.natural = source.natural;
    pin.zoom = 2;
    pin.picture = source.picture;
    pin.png = source.png;
    pin.simulatedVisible = YES;
    return pin;
}

static int pinFindStylesSmoke(RSPinKeyFixture *source) {
    RSPinKeyFixture *pin = pinMarkFixture(source);
    RSPinCanvas *view = (RSPinCanvas *)pin.contentView;
    NSUInteger pending = pendingPinEdits;
    [shelf().pins addObject:pin];
    @try {
        for (RSFindStyle style = RSFindHighlight; style <= RSFindStrike; ++style) @autoreleasepool {
            view.tool = RSReadText;
            view.reading = rsDirectReadingFixture();
            [view openFind:nil];
            RSPinFind *panel = view.find;
            if (!panel || panel.markOptions.enabled || panel.markMenu || panel.visible ||
                !NSContainsRect(panel.contentView.bounds,panel.markOptions.frame) ||
                NSIntersectsRect(panel.highlight.frame,panel.markOptions.frame)) return 840;
            panel.field.stringValue = @"Bravo";
            [panel updateQuery];
            NSMenu *old = panel.markMenu;
            panel.field.stringValue = @"a";
            [panel updateQuery];
            if (!rsFindMenuSmoke(old,RSColorTag+3,panel) || panel.hits.count != 3 ||
                panel.ink.selected != (style == RSFindHighlight ? 0 : 0x378de5) ||
                !rsFindMenuSmoke(panel.markMenu,style,panel) ||
                !rsFindMenuSmoke(panel.markMenu,RSColorTag+4,panel) || !panel.markOptions.image ||
                view.textMarkColor != 0x378de5 || panel.ink.style != style ||
                [panel.markMenu itemWithTag:style].state != NSControlStateValueOn ||
                pin.history.past.count || ![pin.png isEqual:source.png]) return 841;
            void (^click)(void) = ^{
                [panel.highlight sendAction:panel.highlight.action to:panel.highlight.target];
            };
            pin.locked = YES;
            click();
            pin.locked = NO;
            pin.redacting = YES;
            click();
            pin.redacting = NO;
            NSData *original = pin.png;
            pin.png = NSData.data;
            click();
            pin.png = original;
            panel.field.stringValue = @"beta";
            click(); // text changed before the field editor notified the panel
            panel.field.stringValue = @"a";
            if (view.find != panel || !panel.current || pin.history.past.count || pin.working ||
                ![pin.png isEqual:original] || !panel.highlight.enabled) return 842;
            click();
            if (view.find || view.reading || view.tool || pin.working || pin.result || pin.copiedText ||
                pin.history.past.count != 1 || pin.history.future.count ||
                ![pin.history.past.lastObject.png isEqual:original] || pendingPinEdits != pending) return 843;
            CGImageRef image = [pin.picture CGImageForProposedRect:NULL context:nil hints:nil];
            NSMutableData *rgba = [NSMutableData dataWithLength:200*100*4];
            CGContextRef c = image ? pinBitmap(200,100,rgba.mutableBytes) : NULL;
            if (!c) return 844;
            CGContextDrawImage(c,CGRectMake(0,0,200,100),image);
            CGContextRelease(c);
            if (!rsFindBlueMatches(rgba,200,100,style) || ![pinHex(image,90,32) isEqual:@"#FFFFFF"])
                return 845+(int)style;
            NSData *marked = pin.png;
            [pin transform:RSUndo crop:CGRectZero];
            click(); // a closed panel has no authority even after undo
            if (![pin.png isEqual:original] || pin.history.past.count || pin.history.future.count != 1) return 849;
            [pin transform:RSRedo crop:CGRectZero];
            if (![pin.png isEqual:marked] || pin.history.past.count != 1) return 850;
            [pin transform:RSUndo crop:CGRectZero];
        }
        view.tool = RSReadText;
        view.reading = rsDirectReadingFixture();
        [view openFind:nil];
        RSPinFind *panel = view.find;
        panel.field.stringValue = @"a";
        [panel updateQuery];
        NSMenu *menu = panel.markMenu;
        pin.history = pinProtectHistory(pin.history);
        [panel markHits:panel.highlight];
        if (!rsFindMenuSmoke(menu,RSColorTag+1,panel) || panel.markMenu || panel.current ||
            !pin.privacy.current || pin.history.past.count || ![pin.png isEqual:source.png] ||
            view.textMarkColor != 0x378de5 || pendingPinEdits != pending) return 851;
        puts("Pin OCR batch styles, palette, source checks and undo passed.");
        return 0;
    } @finally {
        pin.simulatedVisible = NO;
        [view selectTool:RSNone];
        [shelf().pins removeObjectIdenticalTo:pin];
    }
}

static int pinSelectionMarkSmoke(RSPinKeyFixture *source) {
    RSPinKeyFixture *pin = pinMarkFixture(source);
    RSPinCanvas *view = (RSPinCanvas *)pin.contentView;
    NSUInteger pending = pendingPinEdits;
    [shelf().pins addObject:pin];
    @try {
        view.direct = pinDirectTicket(pin);
        pinDirectFinish(view,view.direct,rsDirectReadingFixture());
        void (^selectAcrossLines)(void) = ^{
            NSRect frame = imageFrame(view.bounds,pin.picture.size);
            [view beginTextGesture:NSMakePoint(188,136) clicks:1 temporary:YES];
            [view.reading extendTo:NSMakePoint(80,52) frame:frame];
            [view.reading endSelectionDrag];
            view.textTracking = NO;
        };
        selectAcrossLines();
        if (![view.reading.selectedText isEqual:@"🎨\nBravo"]) return 190;
        NSMenu *menu = view.readingMenu;
        for (int op=RSMarkHighlight; op<=RSMarkStrike; ++op) {
            NSMenuItem *item = [menu itemWithTag:op];
            if (!item.enabled || item.action != @selector(markSelection:)) return 191;
        }
        NSMenuItem *blue = pinSmokeMarkColor(menu,4);
        if (!blue.enabled || !blue.image || pinSmokeMarkColor(menu,0).state != NSControlStateValueOn) return 192;
        [view chooseMarkColor:blue];
        [view markSelection:[menu itemWithTag:RSMarkHighlight]];
        if (view.textMarkColor != 0x378de5 || pin.history || !view.temporaryReading ||
            ![view.reading.selectedText isEqual:@"🎨\nBravo"]) return 193;
        menu = view.readingMenu;
        if (pinSmokeMarkColor(menu,4).state != NSControlStateValueOn) return 194;
        NSMenuItem *stale = [menu itemWithTag:RSMarkHighlight];
        pin.locked = YES;
        [view markSelection:stale];
        pin.locked = NO;
        pin.redacting = YES;
        [view markSelection:stale];
        pin.redacting = NO;
        pin.png = NSData.data;
        [view markSelection:stale];
        pin.png = source.png;
        [view.reading selectAll];
        [view markSelection:stale];
        if (pin.history || pin.working || view.selectionMarkBoxes || view.tool != RSReadText) return 195;
        selectAcrossLines();
        NSMenuItem *mark = [view.readingMenu itemWithTag:RSMarkHighlight];
        [view markSelection:mark];
        if (!mark.enabled || view.tool || view.direct || view.reading || pin.working || pin.result ||
            pin.history.past.count != 1 || ![pin.history.past.lastObject.png isEqual:source.png] ||
            [pin.png isEqual:source.png] || pendingPinEdits != pending) return 196;
        RSSessionPin *snapshot = sessionCaptureOne(pin);
        CGImageRef image = (__bridge CGImageRef)snapshot.pixels;
        if (!image || snapshot.text || [pinHex(image,90,32) isEqual:@"#FFFFFF"] ||
            [pinHex(image,25,75) isEqual:@"#FFFFFF"] || ![pinHex(image,25,32) isEqual:@"#FFFFFF"] ||
            ![pinHex(image,90,75) isEqual:@"#FFFFFF"]) return 197;
        NSData *marked = pin.png;
        [pin transform:RSUndo crop:CGRectZero];
        if (![pin.png isEqual:source.png]) return 198;
        [pin transform:RSRedo crop:CGRectZero];
        [view markSelection:mark];
        if (![pin.png isEqual:marked] || pin.history.past.count != 1) return 199;
        [pin transform:RSUndo crop:CGRectZero];
        // Continuous selection also works without a speculative OCR ticket.
        view.tool = RSReadText;
        view.reading = rsDirectReadingFixture();
        [view.reading selectAll];
        stale = [view.readingMenu itemWithTag:RSMarkUnderline];
        ++pin.contentEpoch;
        [view markSelection:stale];
        if (pin.history.past.count || ![pin.png isEqual:source.png]) return 200;
        [view markSelection:[view.readingMenu itemWithTag:RSMarkUnderline]];
        snapshot = sessionCaptureOne(pin);
        image = (__bridge CGImageRef)snapshot.pixels;
        if (!image || pin.history.past.count != 1 || pin.history.future.count ||
            ![pinHex(image,25,37) isEqual:@"#378DE5"] || ![pinHex(image,25,32) isEqual:@"#FFFFFF"]) return 201;
        view.tool = RSReadText;
        view.reading = rsDirectReadingFixture();
        [view.reading selectAll];
        stale = [view.readingMenu itemWithTag:RSMarkWave];
        [view reviewPrivate:nil];
        [view markSelection:stale];
        if (!view.reading.reviewing || [view.readingMenu itemWithTag:RSMarkWave] || !pin.privacy.current) return 202;
        [view exitReading:nil];
        [view.reading selectAll];
        mark = [view.readingMenu itemWithTag:RSMarkStrike];
        [view markSelection:mark];
        if (!mark || mark.enabled || pin.history.past.count != 1 || sessionCaptureOne(pin) ||
            pendingPinEdits != pending || pin.copiedText || pin.working) return 203;
        return 0;
    } @finally {
        pin.simulatedVisible = NO;
        [view selectTool:RSNone];
        [shelf().pins removeObjectIdenticalTo:pin];
    }
}

static int pinDirectSelectionSmoke(void) {
    if (!pinDirectSize(NSMakeSize(2000,2000)) || pinDirectSize(NSMakeSize(2001,2000)) ||
        pinDirectSize(NSMakeSize(4097,1)) || pinDirectSize(NSZeroSize)) return 41;
    RSPinKeyFixture *pin = [[RSPinKeyFixture alloc] initWithContentRect:NSMakeRect(0,0,400,200)
        styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    pin.releasedWhenClosed = NO;
    RSPinCanvas *view = [[RSPinCanvas alloc] initWithFrame:pin.contentView.bounds];
    pin.contentView = view;
    CGContextRef ctx = pinBitmap(200,100,NULL);
    if (!ctx) return 42;
    CGContextSetRGBFillColor(ctx,1,1,1,1);
    CGContextFillRect(ctx,CGRectMake(0,0,200,100));
    id pixels = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    CGContextRelease(ctx);
    if (!pixels) return 42;
    pin.natural = NSMakeSize(200,100);
    pin.zoom = 2;
    pin.picture = [[NSImage alloc] initWithCGImage:(__bridge CGImageRef)pixels size:pin.natural];
    pin.png = pngData((__bridge CGImageRef)pixels);
    pin.simulatedVisible = YES;
    NSUInteger pending = pendingPinEdits;
    [shelf().pins addObject:pin];
    @try {
        int marks = pinSelectionMarkSmoke(pin);
        if (marks) return marks;
        int styles = pinFindStylesSmoke(pin);
        if (styles) return styles;
        int scans = pinScanSmoke(pin,view);
        if (scans) return scans;
        RSPinDirect *old = pinDirectTicket(pin);
        view.direct = old;
        pin.picture = [[NSImage alloc] initWithCGImage:(__bridge CGImageRef)pixels size:pin.natural];
        pinDirectFinish(view,old,rsDirectReadingFixture());
        if (view.direct) return 43;
        view.direct = pinDirectTicket(pin);
        ++pin.contentEpoch;
        pinDirectFinish(view,view.direct,rsDirectReadingFixture());
        if (view.direct) return 44;
        RSPinDirect *ticket = pinDirectTicket(pin);
        view.direct = ticket;
        pinDirectFinish(view,old,rsDirectReadingFixture());
        if (view.direct != ticket || ticket.result || pinCheckTarget(pin,pin.picture)) return 45;
        pinDirectFinish(view,ticket,rsDirectReadingFixture());
        if (!view.readyText || view.tool || view.reading || !sessionCaptureOne(pin) ||
            pinCheckTarget(pin,pin.picture) || pending != pendingPinEdits) return 46;
        NSRect frame = imageFrame(view.bounds,pin.picture.size);
        NSPoint a = NSMakePoint(NSMinX(frame)+NSWidth(frame)*.125,NSMinY(frame)+NSHeight(frame)*.68);
        NSPoint b = NSMakePoint(NSMidX(frame),NSMinY(frame)+NSHeight(frame)*.26);
        NSPoint blank = NSMakePoint(NSMidX(frame),NSMidY(frame));
        if (![view directHit:a modifiers:0] || [view directHit:a modifiers:NSEventModifierFlagOption] ||
            [view directHit:blank modifiers:0] || [view directHit:a modifiers:NSEventModifierFlagControl])
            return 47;
        __block NSTimeInterval stamp = 1;
        void (^mouse)(NSEventType, NSPoint, NSInteger, NSEventModifierFlags) =
            ^(NSEventType type, NSPoint p, NSInteger count, NSEventModifierFlags flags) {
                NSEvent *event = [NSEvent mouseEventWithType:type location:[view convertPoint:p toView:nil]
                    modifierFlags:flags timestamp:stamp windowNumber:0 context:nil
                    eventNumber:1 clickCount:count pressure:1];
                if (type == NSEventTypeLeftMouseDown) [view mouseDown:event];
                else if (type == NSEventTypeLeftMouseDragged) [view mouseDragged:event];
                else [view mouseUp:event];
            };
        void (^click)(NSPoint, NSInteger) = ^(NSPoint p, NSInteger count) {
            mouse(NSEventTypeLeftMouseDown,p,count,0);
            mouse(NSEventTypeLeftMouseUp,p,count,0);
        };
        void (^key)(unsigned short, NSString *, NSEventModifierFlags) =
            ^(unsigned short code, NSString *s, NSEventModifierFlags flags) {
                NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                    modifierFlags:flags timestamp:stamp windowNumber:0 context:nil
                    characters:s charactersIgnoringModifiers:s isARepeat:NO keyCode:code];
                if (flags) [view performKeyEquivalent:event]; else [view keyDown:event];
            };
        NSEvent *entered = [NSEvent enterExitEventWithType:NSEventTypeMouseEntered location:a
            modifierFlags:0 timestamp:stamp windowNumber:0 context:nil eventNumber:1
            trackingNumber:0 userData:NULL];
        if (!entered) return 48;
        [view mouseEntered:entered];
        click(a,1);
        if (view.tool || view.reading || !view.readyText || pin.moves) return 48;
        mouse(NSEventTypeLeftMouseDown,a,1,0);
        mouse(NSEventTypeLeftMouseDragged,b,1,0);
        mouse(NSEventTypeLeftMouseUp,b,1,0);
        if (!view.temporaryReading || ![view.reading.selectedText isEqual:@"Alpha 🎨\nBravo beta"] ||
            sessionCaptureOne(pin) || !pinCheckTarget(pin,pin.picture)) return 49;
        key(8,@"c",NSEventModifierFlagCommand);
        if (pin.result != 1) return 50;
        key(8,@"c",NSEventModifierFlagCommand|NSEventModifierFlagOption);
        if (![pin.copiedText isEqual:@"Alpha 🎨 Bravo beta"] ||
            ![view.reading.selectedText isEqual:@"Alpha 🎨\nBravo beta"]) return 150;
        pin.copiedText = nil;
        NSMenu *reading = view.readingMenu;
        if (!pinScanItem(reading,YES).enabled || !pinScanItem(reading,NO).enabled) return 178;
        NSMenuItem *paragraph = [reading itemAtIndex:1];
        if (!paragraph.enabled || paragraph.action != @selector(copyParagraphs:)) return 151;
        [view copyParagraphs:paragraph];
        if (![pin.copiedText isEqual:@"Alpha 🎨 Bravo beta"]) return 152;
        pin.copiedText = nil;
        NSMenuItem *stale = [view.readingMenu itemAtIndex:0];
        key(53,@"\x1b",0);
        [view copyParagraphs:paragraph];
        if (pin.copiedText) return 153;
        pin.result = 0;
        [view useSelection:stale];
        if (pin.result || view.tool || view.reading || !view.readyText || !view.hovering) return 51;
        click(blank,2); // trailing double click after a drag cannot close
        if (pin.result) return 52;
        stamp += NSEvent.doubleClickInterval + 1;
        key(1,@"s",NSEventModifierFlagCommand);
        if (pin.result != 4) return 53;
        key(49,@" ",0);
        if (pin.result != 3) return 54;
        click(a,2);
        if (![view.reading.selectedText isEqual:@"Alpha"]) return 55;
        click(b,3);
        if (![view.reading.selectedText isEqual:@"Bravo beta"]) return 56;
        click(a,1);
        if (view.tool || !view.readyText) return 57;
        NSRect close = [view controlAt:0];
        pin.result = 0;
        click(NSMakePoint(NSMidX(close),NSMidY(close)),1);
        if (pin.result != 6) return 58;
        pin.result = 0;
        mouse(NSEventTypeLeftMouseDown,a,1,NSEventModifierFlagOption);
        if (pin.moves != 1 || view.tool) return 59;
        key(14,@"e",0);
        click(a,1);
        if (view.tool != RSReadText || view.temporaryReading || view.reading.selectedText) return 60;
        click(blank,2);
        if (pin.result || view.tool != RSReadText) return 61;
        key(53,@"\x1b",0);
        if (pin.result || view.tool || !view.readyText) return 62;
        click(blank,2);
        if (pin.result != 6) return 63;
        pin.result = 0;
        click(b,2);
        key(53,@"\x1b",0);
        if (pin.result || view.tool) return 64;
        key(53,@"\x1b",0);
        if (pin.result != 6) return 65;
        pin.result = 0;
        pin.locked = YES;
        click(blank,2);
        if (pin.result) return 66;
        click(a,2);
        click(blank,1);
        if (view.tool || pin.moves != 1) return 67;
        pin.locked = NO;
        click(b,2);
        [view reviewPrivate:nil];
        if (view.direct || view.temporaryReading || !view.reading.reviewing || !pin.privacy.current ||
            sessionCaptureOne(pin)) return 72;
        [view exitReading:nil];
        if (view.tool != RSReadText || view.reading.reviewing || view.reading.selectedText) return 73;
        [view exitReading:nil];
        if (view.tool || view.reading || pinDirectAllowed(pin) || sessionCaptureOne(pin)) return 74;
        pin.history = nil;
        view.direct = pinDirectTicket(pin);
        pinDirectFinish(view,view.direct,rsDirectReadingFixture());
        [view selectTool:RSPick];
        if (view.direct || view.reading || view.tool != RSPick) return 68;
        [view selectTool:RSNone];
        view.direct = pinDirectTicket(pin);
        pin.compact = YES;
        pinDirectFinish(view,view.direct,rsDirectReadingFixture());
        if (view.direct) return 69;
        pin.compact = NO;
        view.direct = pinDirectTicket(pin);
        pin.history = pinProtectHistory(nil);
        pinDirectFinish(view,view.direct,rsDirectReadingFixture());
        if (view.direct || sessionCaptureOne(pin)) return 70;
        pin.history = nil;
        view.direct = pinDirectTicket(pin);
        ticket = view.direct;
        [pin orderOut:nil];
        pinDirectFinish(view,ticket,rsDirectReadingFixture());
        if (view.direct || view.tool || view.reading || pending != pendingPinEdits) return 71;
        return pinFindSmoke(pin,view);
    } @finally {
        pin.simulatedVisible = NO;
        [view selectTool:RSNone];
        [shelf().pins removeObjectIdenticalTo:pin];
    }
}

int rustshot_pin_shortcuts_smoke(void) {
    if (!NSThread.isMainThread) return 1;
    @autoreleasepool {
        pinDirectFixture = YES;
        @try {
            int layers = pinLayerSmoke();
            if (layers) return layers;
            int colors = pinColorSmoke();
            if (colors) return colors;
            int comparison = pinComparisonSmoke();
            if (comparison) return comparison;
            int duplicate = pinDuplicateSmoke();
            if (duplicate) return duplicate;
            int titles = pinTitleSmoke();
            if (titles) return titles;
            int preview = pinPreviewSmoke();
            if (preview) return preview;
            int embedded = pinEmbeddedSmoke();
            if (embedded) return embedded;
            int loupe = pinLoupeSmoke();
            if (loupe) return loupe;
            int direct = pinDirectSelectionSmoke();
            if (direct) return direct;
            int resume = pinResumeSmoke();
            if (resume) return resume;
            int management = pinManagerSmoke();
            if (management) return management;
            int groups = pinGroupSmoke();
            if (groups) return groups;
            int presets = pinScreenZoomSmoke();
            if (presets) return presets;
            RSPinKeyFixture *pin = [[RSPinKeyFixture alloc] initWithContentRect:NSMakeRect(0,0,400,200)
                styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
                backing:NSBackingStoreBuffered defer:NO];
            pin.releasedWhenClosed = NO;
            RSPinCanvas *view = [[RSPinCanvas alloc] initWithFrame:pin.contentView.bounds];
            pin.contentView = view;
            pin.text = @"Fixture";
            pin.natural = NSMakeSize(800,400);
            pin.zoom = .5;
            if (pin.visible || !pin.canBecomeKeyWindow || !view.acceptsFirstResponder) return 2;
            void (^key)(unsigned short,NSString *,NSEventModifierFlags) =
                ^(unsigned short code, NSString *s, NSEventModifierFlags modifiers) {
                    NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                        modifierFlags:modifiers timestamp:0 windowNumber:0 context:nil
                        characters:s charactersIgnoringModifiers:s isARepeat:NO keyCode:code];
                    if (modifiers) [view performKeyEquivalent:event];
                    else [view keyDown:event];
                };
            key(48,@"\t",0);
            if (!pin.compact || NSWidth(pin.frame) > 158 || pin.zoom != .5) return 3;
            key(37,@"l",0);
            key(48,@"\t",0);
            key(53,@"\e",0);
            if (!pin.locked || !pin.compact || pin.result) return 4;
            key(37,@"l",0);
            key(48,@"\t",0);
            if (pin.compact || NSWidth(pin.frame) != 400 || pin.zoom != .5) return 5;
            key(8,@"c",NSEventModifierFlagCommand);
            if (pin.result != 1) return 6;
            key(49,@" ",0);
            if (pin.result != 2) return 7;
            key(1,@"s",NSEventModifierFlagCommand);
            if (pin.result != 4) return 15;
            key(8,@"c",NSEventModifierFlagCommand|NSEventModifierFlagShift);
            if (pin.result != 7) return 16;
            key(1,@"s",NSEventModifierFlagCommand|NSEventModifierFlagControl);
            if (pin.result != 8) return 17;
            pin.history = pinTextChange(nil,RSNone,@"earlier",pin.text,MaxResident);
            pin.history = pinTextChange(pin.history,RSNone,pin.text,@"later",MaxResident);
            pin.history = pinTextChange(pin.history,RSUndo,@"later",pin.history.past.lastObject.text,MaxResident);
            pin.cost = pin.history.cost;
            NSMenu *textMenu = pin.pinMenu;
            if (pinScanItem(textMenu,YES) || pinScanItem(textMenu,NO)) return 179;
            if ([textMenu indexOfItemWithTarget:pin andAction:@selector(saveTextImage:)] < 0 ||
                [textMenu indexOfItemWithTarget:pin andAction:@selector(saveCopy:)] < 0) return 18;
            NSMenuItem *undoItem = [textMenu itemWithTag:RSUndo], *redoItem = [textMenu itemWithTag:RSRedo];
            if (!undoItem.enabled || !redoItem.enabled) return 23;
            key(6,@"z",NSEventModifierFlagCommand);
            if (pin.result != 9) return 24;
            key(6,@"z",NSEventModifierFlagCommand|NSEventModifierFlagShift);
            if (pin.result != 10) return 25;
            [pin operate:undoItem];
            if (pin.result != 9) return 26;
            RSPinShelf *testShelf = [RSPinShelf new];
            [testShelf.pins addObject:pin];
            testShelf.textImageBudget = MaxResident - pin.cost;
            if (![testShelf canReplace:pin cost:pin.cost] ||
                [testShelf canReplace:pin cost:pin.cost+1] || [testShelf canReplace:nil cost:1]) return 27;
            NSUInteger epoch = pin.contentEpoch;
            pin.working = pin.locked = pin.compact = YES;
            if (pinTextOutputCurrent(testShelf,pin,pin.text,0,epoch)) return 20;
            pin.simulatedVisible = YES;
            if (!pinTextOutputCurrent(testShelf,pin,pin.text,0,epoch) ||
                pinTextOutputCurrent(testShelf,pin,@"different",0,epoch)) return 21;
            ++pin.contentEpoch;
            if (pinTextOutputCurrent(testShelf,pin,pin.text,0,epoch)) return 22;
            pin.simulatedVisible = pin.working = pin.locked = pin.compact = NO;
            [pin operate:redoItem]; // The old menu lost its epoch.
            if (pin.result != 9) return 28;
            pin.history = nil;
            [testShelf.pins removeAllObjects];
            int inlineStatus = pinInlineSmoke(pin);
            if (inlineStatus) return inlineStatus;
            pin.history = nil;
            pin.picture = [[NSImage alloc] initWithSize:NSMakeSize(20,20)];
            pin.text = nil;
            if ([pin.pinMenu indexOfItemWithTarget:pin andAction:@selector(copyTextImage:)] >= 0) return 19;
            key(49,@" ",0);
            if (pin.result != 3) return 8;
            key(1,@"s",NSEventModifierFlagCommand);
            if (pin.result != 4) return 9;
            key(1,@"s",NSEventModifierFlagCommand|NSEventModifierFlagOption);
            if (pin.result != 4) return 14;
            key(1,@"s",NSEventModifierFlagCommand|NSEventModifierFlagControl);
            if (pin.result != 5) return 10;
            [view selectTool:RSCrop];
            key(53,@"\e",0);
            if (view.tool || pin.result != 5) return 11;
            key(53,@"\e",0);
            if (pin.result != 6 || pin.visible) return 12;
            return 0;
        } @catch (NSException *error) { return 13; }
        @finally { pinDirectFixture = NO; }
    }
}
#import "../../../scripts/macos_demo/pins.h"
#endif

bool rustshot_macos_pin_test_tools(void) {
    @autoreleasepool {
        NSRect frame = imageFrame(NSMakeRect(0, 0, 120, 120), NSMakeSize(3, 2));
        CGRect crop = pixelRect(frame, NSMakeSize(3, 2),
            dragRect(NSMakePoint(140, 100), NSMakePoint(40, 60)));
        if (!CGRectEqualToRect(crop, CGRectMake(1, 0, 2, 1)) ||
            !CGRectIsEmpty(pixelRect(frame, NSMakeSize(3, 2), NSMakeRect(0, 0, 40, 10)))) return false;
        // Top row red, green, blue. Bottom row cyan, magenta, yellow.
        uint8_t samples[] = {
            255,0,0,255, 0,255,0,255, 0,0,255,255,
            0,255,255,255, 255,0,255,255, 255,255,0,255
        };
        CGContextRef ctx = pinBitmap(3, 2, samples);
        if (!ctx) return false;
        CGImageRef original = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (!original) return false;
        CGImageRef right = transformPin(original, RSRight, CGRectZero);
        CGImageRef back = transformPin(right, RSLeft, CGRectZero);
        CGImageRef horizontal = transformPin(original, RSMirrorX, CGRectZero);
        CGImageRef vertical = transformPin(original, RSMirrorY, CGRectZero);
        CGImageRef clipped = transformPin(original, RSCrop, crop);
        bool ok = right && back && horizontal && vertical && clipped &&
            CGImageGetWidth(right) == 2 && CGImageGetHeight(right) == 3 &&
            [pinHex(right,1,0) isEqualToString:@"#FF0000"] &&
            [pinHex(back,2,1) isEqualToString:@"#FFFF00"] &&
            [pinHex(horizontal,0,0) isEqualToString:@"#0000FF"] &&
            [pinHex(vertical,0,0) isEqualToString:@"#00FFFF"] &&
            [pinHex(clipped,0,0) isEqualToString:@"#00FF00"] &&
            [pinHex(clipped,1,0) isEqualToString:@"#0000FF"] &&
            !pinHex(clipped,0,1) && !pinHex(clipped,2,0);
        if (right) CGImageRelease(right);
        if (back) CGImageRelease(back);
        if (horizontal) CGImageRelease(horizontal);
        if (vertical) CGImageRelease(vertical);
        if (clipped) CGImageRelease(clipped);
        CGImageRelease(original);
        return ok;
    }
}

bool rustshot_macos_pin_test_redacted_png(void) {
    @autoreleasepool {
        // Test exact edges and alpha after the same PNG round trip used by
        // Copy, Save and Undo. A formerly transparent pixel must be opaque.
        uint8_t pixels[8*8*4] = {0};
        for (int i=0; i<64; ++i) {
            if (i==2) continue;
            pixels[4*i] = pixels[4*i+3] = 255;
        }
        CGContextRef c = pinBitmap(8,8,pixels);
        if (!c) return false;
        CGImageRef source = CGBitmapContextCreateImage(c);
        CGContextRelease(c);
        if (!source) return false;
        NSData *original = pngData(source);
        NSValue *mask = [NSValue valueWithRect:NSMakeRect(.1875,.5625,.375,.375)];
        CGImageRef redacted = rsPinRedact(source,@[mask]);
        CGImageRelease(source);
        if (!redacted) return false;
        NSData *png = pngData(redacted);
        CGImageRelease(redacted);
        if (!original || !png) return false;
        for (NSData *input in @[png,original]) {
            NSData *encoded = nil;
            CGImageRef decoded = decodeImage(input,NO,&encoded);
            if (!decoded) return false;
            uint8_t out[8*8*4] = {0};
            c = pinBitmap(8,8,out);
            if (!c) { CGImageRelease(decoded); return false; }
            CGContextDrawImage(c,CGRectMake(0,0,8,8),decoded);
            CGContextRelease(c);
            CGImageRelease(decoded);
            for (int i=0; i<64; i++) {
                bool covered = input == png && i/8<4 && i%8>=1 && i%8<5;
                const uint8_t black[4] = {0,0,0,255};
                if (memcmp(out+4*i,covered ? black : pixels+4*i,4)) return false;
            }
        }
        return true;
    }
}

extern NSData *rustshot_macos_editor_pin_fixture(CGImageRef source);
int rustshot_macos_pin_test_apply(void) {
    @autoreleasepool {
        // Identity checks do not require creating NSWindows or accessing the
        // live shelf. Even a content-identical replacement has a new identity.
        NSObject *pin = [NSObject new], *image = [NSObject new];
        NSArray *pins = @[pin];
        if (pinApplyProblem(pins,pin,image,image,NO,NO,NO)) return 1;
        if (!pinApplyProblem(@[],pin,image,image,NO,NO,NO) ||
            !pinApplyProblem(pins,nil,image,image,NO,NO,NO) ||
            !pinApplyProblem(pins,pin,image,[NSObject new],NO,NO,NO) ||
            !pinApplyProblem(pins,pin,nil,nil,NO,NO,NO)) return 2;
        if (!pinApplyProblem(pins,pin,image,image,YES,NO,NO) ||
            !pinApplyProblem(pins,pin,image,image,NO,YES,NO) ||
            !pinApplyProblem(pins,pin,image,image,NO,NO,YES)) return 3;
        CGContextRef ctx = pinBitmap(8,8,NULL);
        if (!ctx) return 4;
        CGContextSetRGBFillColor(ctx,1,0,0,1);
        CGContextFillRect(ctx,CGRectMake(0,0,8,8));
        CGImageRef source = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (!source) return 5;
        @try {
            NSData *old = pngData(source);
            NSData *annotated = rustshot_macos_editor_pin_fixture(source);
            if (!old || !annotated || [old isEqualToData:annotated]) return 6;
            RSPinHistory *state = nil;
            NSData *prior = old;
            for (int i=0; i<3; ++i) {
                RSPinOperation op = i == 0 ? RSNone : i == 1 ? RSUndo : RSRedo;
                NSData *next = i ? pinHistoryTarget(state,op).png : annotated;
                NSData *png = nil;
                CGImageRef frame = decodeBounded(next,NO,&png,MaxResident);
                if (!frame) return 7;
                @try {
                    size_t side = i == 1 ? 8 : 6;
                    if (CGImageGetWidth(frame) != side || CGImageGetHeight(frame) != side ||
                        ![pinHex(frame,1,1) isEqual:(i == 1 ? @"#FF0000" : @"#000000")] ||
                        ![pinHex(frame,5,5) isEqual:@"#FF0000"]) return 8+i;
                    NSUInteger cost = CGImageGetBytesPerRow(frame)*side + next.length + prior.length;
                    if (pinRasterChange(state,op,frame,prior,png,cost-1) ||
                        pinReplacementCost(frame,MaxEncoded+1)) return 11;
                    state = pinRasterChange(state,op,frame,prior,png,cost);
                    RSPinStep *inverse = pinHistoryTarget(state,op == RSUndo ? RSRedo : RSUndo);
                    if (!state || state.cost != cost || state.future.count != (i == 1) ||
                        ![inverse.png isEqualToData:prior] || ![png isEqualToData:next]) return 12+i;
                    prior = png;
                } @finally { CGImageRelease(frame); }
            }
            return 0;
        } @catch (NSException *error) { return 15; }
        @finally { CGImageRelease(source); }
    }
}

bool rustshot_macos_pin_test_manager_preview(void) {
    @autoreleasepool {
        NSString *privateText = @"sample-private\nsecond-line";
        NSSize size = NSMakeSize(1234,567);
        BOOL image = YES;
        for (int flags=0; flags<4; ++flags) {
            BOOL visible = (flags & 1) != 0, review = (flags & 2) != 0;
            BOOL allowed = visible && !review;
            NSString *title = managerPreview(visible,review,YES,size,privateText,&image);
            if (image != allowed || [title containsString:@"1234"] != allowed ||
                [title containsString:@"sample-private"]) return false;
            title = managerPreview(visible,review,NO,NSZeroSize,privateText,&image);
            if (image || !title.length || [title containsString:@"sample-private"] != allowed ||
                [title containsString:@"second-line"] != allowed || [title containsString:@"\n"]) return false;
        }
        return true;
    }
}

bool rustshot_macos_pin_test_text(void) {
    @autoreleasepool {
        NSString *large = [@"测" stringByPaddingToLength:MaxText / 3 + 1 withString:@"测" startingAtIndex:0];
        return !validPinText(large) && !validPinText(@" \n") && validPinText(@"测试 🎨\nText");
    }
}

int rustshot_macos_pin_test_inline(bool clipboard) {
    @autoreleasepool {
        NSPasteboard *board = nil;
        @try {
            NSString *source = @"甲👩‍💻\nBeta";
            NSRange selection = [source rangeOfString:@"👩‍💻"];
            NSString *part = pinSelectedText(source,selection);
            if (![part isEqual:@"👩‍💻"] || pinSelectedText(source,NSMakeRange(NSNotFound,0)) ||
                pinSelectedText(source,NSMakeRange(1,NSUIntegerMax)) ||
                ![pinSelectedText(source,NSMakeRange(source.length,0)) isEqual:source]) return 1;
            if (!clipboard) {
                NSRect work = NSMakeRect(-800,0,800,600);
                NSRect frame = pinEditorFrame(NSMakeRect(-120,0,90,60),work);
                if (!NSContainsRect(work,frame) || NSWidth(frame)<326 || NSHeight(frame)<138) return 2;
                NSString *full = [@"a" stringByPaddingToLength:MaxText withString:@"a" startingAtIndex:0];
                if (!pinTextFits(full) || pinTextFits([full stringByAppendingString:@"中"]) ||
                    !pinTextFits(@"") || validPinText(@"") || !validPinText(source)) return 3;
                RSPinHistory *history = pinTextChange(nil,RSNone,full,source,MaxResident);
                if (![history.past.lastObject.text isEqualToString:full] ||
                    pinTextChange(history,RSNone,source,@" \n",MaxResident) ||
                    pinTextChange(history,RSNone,source,part,1) ||
                    pinTextChange(history,RSNone,source,source,MaxResident) != history) return 4;
                return 0;
            }
            board = [NSPasteboard pasteboardWithUniqueName];
            if (!board) return 5;
            NSInteger old = board.changeCount;
            if (!pinPublishText(board,old,part)) return 6;
            NSInteger now = board.changeCount;
            if (![board.types containsObject:@"org.nspasteboard.AutoGeneratedType"] ||
                ![pinReadPlain(board,now) isEqual:part] || pinReadPlain(board,old) ||
                pinPublishText(board,old,source) || board.changeCount != now) return 7;
            if (!pinPublishText(board,now,pinSelectedText(source,NSMakeRange(2,0))) ||
                ![pinReadPlain(board,board.changeCount) isEqual:source]) return 8;
            for (NSString *type in @[@"org.nspasteboard.ConcealedType",@"org.nspasteboard.TransientType",
                 @"org.nspasteboard.AutoGeneratedType",@"com.agilebits.onepassword",
                 @"com.apple.is-remote-clipboard",NSPasteboardTypeFileURL]) {
                NSPasteboardItem *item = [NSPasteboardItem new];
                [item setString:source forType:NSPasteboardTypeString];
                [item setString:@"1" forType:type];
                [board clearContents];
                if (![board writeObjects:@[item]] || pinReadPlain(board,board.changeCount)) return 9;
            }
            return 0;
        } @catch (NSException *exception) { return 10; }
        @finally { [board releaseGlobally]; }
    }
}

static BOOL textImagePixels(NSData *png, BOOL dark, BOOL wideFirstLine, NSUInteger *height) {
    NSData *bytes = nil;
    CGImageRef image = decodeImage(png,NO,&bytes);
    if (!image) return NO;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    CGContextRef ctx = pinBitmap(w,h,NULL);
    @try {
        if (!ctx || w < 330 || h < 120 || h > TextImageHeight || w*h > TextImagePixels) return NO;
        CGContextDrawImage(ctx,CGRectMake(0,0,w,h),image);
        const uint8_t *data = CGBitmapContextGetData(ctx);
        if (!data || (dark ? data[0] > 12 : data[0] < 243)) return NO;
        // A full, untransformed DrawImage preserves the bitmap's top-to-bottom
        // row order (see the red/cyan fixture in rustshot_macos_pin_test_tools).
        // Measure the ink spans, independent of precise font metrics or inset.
        size_t firstLeft = w, firstRight = 0, lastLeft = w, lastRight = 0;
        for (size_t y=0; y<h; ++y) {
            const uint8_t *row = data + y*CGBitmapContextGetBytesPerRow(ctx);
            for (size_t x=0; x<w; ++x) {
                if (row[4*x+3] != 255) return NO;
                if (dark ? row[4*x] > 128 : row[4*x] < 128) {
                    if (y < 76) {
                        firstLeft = MIN(firstLeft,x);
                        firstRight = MAX(firstRight,x);
                    }
                    if (y + 76 >= h) {
                        lastLeft = MIN(lastLeft,x);
                        lastRight = MAX(lastRight,x);
                    }
                }
            }
        }
        *height = h;
        if (firstLeft == w || lastLeft == w) return NO;
        return !wideFirstLine || firstRight-firstLeft > lastRight-lastLeft + 128;
    } @finally {
        if (ctx) CGContextRelease(ctx);
        CGImageRelease(image);
    }
}

// No views, displays, production shelf or preferences are opened by these
// fixtures. The second test supplies its own board to the real PNG publisher.
int rustshot_macos_pin_test_text_image(bool clipboard) {
    @autoreleasepool {
        NSPasteboard *board = nil;
        @try {
            NSString *sample = @"首行 First 🌿 WWWWWWWW\r\n\r\n末行";
            NSUInteger cost = 0;
            NSData *png = pinTextPNG(sample,NSColor.blackColor,NSColor.whiteColor,TextImageBudget,&cost);
            if (!png.length || !cost || cost > TextImageBudget) return 1;
            if (clipboard) {
                board = [NSPasteboard pasteboardWithUniqueName];
                if (!board) return 2;
                NSInteger stale = [board clearContents];
                [board clearContents];
                if (![board setString:@"newer" forType:NSPasteboardTypeString]) return 3;
                NSInteger current = board.changeCount;
                if (rustshot_publish_pin_png(board,png,stale) == 0 ||
                    board.changeCount != current || ![[board stringForType:NSPasteboardTypeString] isEqual:@"newer"])
                    return 4;
                if (rustshot_publish_pin_png(board,png,current) != 0) return 5;
                NSPasteboardItem *item = board.pasteboardItems.firstObject;
                if (board.pasteboardItems.count != 1 ||
                    ![[item dataForType:NSPasteboardTypePNG] isEqualToData:png] ||
                    ![item.types containsObject:@"cc.alinko.eaclip.internal"] ||
                    [item.types containsObject:NSPasteboardTypeString]) return 6;
                return 0;
            }
            NSUInteger light = 0, dark = 0;
            NSData *inverse = pinTextPNG(sample,NSColor.whiteColor,NSColor.blackColor,TextImageBudget,NULL);
            if (!textImagePixels(png,NO,YES,&light) || !textImagePixels(inverse,YES,YES,&dark) ||
                light != dark) return 7;
            // The same PNG flipped vertically still has ink at both ends.
            // Only the asymmetric fixture should reject that orientation.
            NSData *bytes = nil;
            CGImageRef upright = decodeImage(png,NO,&bytes);
            CGImageRef flipped = transformPin(upright,RSMirrorY,CGRectZero);
            if (upright) CGImageRelease(upright);
            if (!flipped) return 12;
            NSData *reversed = pngData(flipped);
            CGImageRelease(flipped);
            if (!textImagePixels(reversed,NO,NO,&light) || textImagePixels(reversed,NO,YES,&light))
                return 13;
            NSMutableString *full = [NSMutableString string];
            while (full.length <= 2100) [full appendString:@"01234567890123456789\n"];
            [full appendString:@"\n\n\n完整末行 Full ending"];
            NSString *shortened = [full substringToIndex:2048];
            NSData *preview = pinTextPNG(shortened,NSColor.blackColor,NSColor.whiteColor,TextImageBudget,NULL);
            NSData *complete = pinTextPNG(full,NSColor.blackColor,NSColor.whiteColor,TextImageBudget,NULL);
            if (!textImagePixels(preview,NO,NO,&light) || !textImagePixels(complete,NO,NO,&dark) ||
                dark <= light + 80) return 8;
            NSString *longText = [@"a" stringByPaddingToLength:TextImageUnits+1 withString:@"a" startingAtIndex:0];
            NSString *manyLines = [@"a" stringByPaddingToLength:2000 withString:@"\na" startingAtIndex:0];
            for (NSString *bad in @[@"", @" \n", longText, manyLines]) {
                if (pinTextPNG(bad,NSColor.blackColor,NSColor.whiteColor,TextImageBudget,NULL)) return 9;
            }
            if (pinTextPNG(sample,NSColor.blackColor,NSColor.whiteColor,TextImageOverhead+1,NULL)) return 10;
            return 0;
        } @catch (NSException *e) { return 11; }
        @finally { [board releaseGlobally]; }
    }
}

bool rustshot_macos_pin_test_image(void) {
    @autoreleasepool {
        CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
        CGContextRef ctx = CGBitmapContextCreate(NULL, 3, 2, 8, 12, rgb, kCGImageAlphaPremultipliedLast);
        CGColorSpaceRelease(rgb);
        if (!ctx) return false;
        CGContextSetRGBFillColor(ctx, .2, .5, .9, 1);
        CGContextFillRect(ctx, CGRectMake(0, 0, 3, 2));
        CGImageRef image = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (!image) return false;
        NSData *source = pngData(image);
        CGImageRelease(image);
        NSData *result = nil;
        CGImageRef restored = decodeImage(source, NO, &result);
        if (!restored) return false;
        bool ok = CGImageGetWidth(restored) == 3 && CGImageGetHeight(restored) == 2 &&
                  [source isEqualToData:result];
        CGImageRelease(restored);
        return ok;
    }
}
