#pragma once
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import "macos_local_file.h"
#include <stdbool.h>

typedef struct { size_t items; uint64_t pixels; uint32_t side; } ToolLimits;
typedef struct { uint32_t width, height; } ToolSize;
// The zero value is the identity for every field. Color scales are expressed
// as signed percentage-point offsets from 100%, with brightness centered at 0.
typedef struct {
    int turns; // clockwise quarter turns, then flips on the output axes
    BOOL mirrorX, mirrorY, grayscale, invert;
    int brightness, contrast, saturation;
} RSImageEdits;

static inline ToolSize rsOrientedSize(ToolSize input, int turns) {
    return turns & 1 ? (ToolSize){input.height,input.width} : input;
}

static inline BOOL rsEditsValid(RSImageEdits e) {
    return e.turns >= 0 && e.turns < 4 &&
        e.brightness >= -100 && e.brightness <= 100 &&
        e.contrast >= -100 && e.contrast <= 100 &&
        e.saturation >= -100 && e.saturation <= 100;
}
enum { ToolOK, ToolCount, ToolInput, ToolSizeError, ToolExists, ToolSave, ToolCancel,
       ToolPdfCount, ToolPdfSize, ToolOutputLimit, ToolWebP };

// Keep the popup order in sync with rustshot_batch_filename.
typedef NS_ENUM(uint32_t, RSStillFormat) { RSStillPNG, RSStillJPEG, RSStillWebP, RSStillWebPLossy };
static inline BOOL rsWebP(RSStillFormat format) {
    return format == RSStillWebP || format == RSStillWebPLossy;
}
static inline BOOL rsWebPSizeOK(RSStillFormat format, ToolSize size) {
    uint32_t limit = format == RSStillWebPLossy ? 16383 : 16384;
    return size.width && size.height && size.width <= limit && size.height <= limit &&
        (uint64_t)size.width*size.height <= 32000000;
}
static inline uint64_t rsImageBytes(CGImageRef image) {
    uint64_t stride = MAX(CGImageGetBytesPerRow(image),4ULL*CGImageGetWidth(image));
    size_t height = CGImageGetHeight(image);
    return stride && height <= UINT64_MAX/stride ? stride*height : UINT64_MAX;
}
static inline BOOL rsHasQuality(RSStillFormat format) {
    return format == RSStillJPEG || format == RSStillWebPLossy;
}
// Keep independent values while sharing a slider. PNG and lossless WebP
// neither use the quality nor replace a previous lossy selection.
typedef struct { RSStillFormat last; double jpeg, webp; } RSQualityMemory;
static inline void rsSelectQuality(RSQualityMemory *values, RSStillFormat format, NSSlider *slider) {
    if (values->last == format) return;
    if (values->last == RSStillJPEG) values->jpeg = slider.doubleValue;
    if (values->last == RSStillWebPLossy) values->webp = slider.doubleValue;
    values->last = format;
    // Batch quality uses a 0–1 scale. Preserve JPEG's existing 10% minimum.
    if (slider.maxValue == 1) slider.minValue = format == RSStillWebPLossy ? .01 : .1;
    if (rsHasQuality(format)) {
        double quality = format == RSStillJPEG ? values->jpeg : values->webp;
        slider.doubleValue = quality > 0 ? quality : .9 * slider.maxValue;
    }
}
static inline NSString *rsStillName(RSStillFormat format) {
    return rsWebP(format) ? @"WebP" : format == RSStillJPEG ? @"JPEG" : @"PNG";
}
static inline NSString *rsStillExtension(RSStillFormat format) {
    return rsWebP(format) ? @"webp" : format == RSStillJPEG ? @"jpg" : @"png";
}
static inline NSArray<NSString *> *rsStillFormats(BOOL chinese) {
    return @[@"PNG",@"JPEG",chinese ? @"WebP 无损" : @"WebP Lossless",
            chinese ? @"WebP 有损" : @"WebP Lossy"];
}
static inline NSString *rsWebPError(BOOL chinese) {
    return chinese ? @"无法编码 WebP，请减小图片尺寸。单边最多 16383 像素（无损 16384），工作区 256 MiB，每张输出 64 MiB。" :
        @"Cannot encode WebP. Reduce the size. Limit per side 16,383 px (16,384 lossless), workspace 256 MiB, output 64 MiB per image.";
}

// The still decoder returns one orientation-corrected +1 CGImage. A failed
// decode consumes no pixel budget. Both functions run on a worker queue.
int rustshot_decode_still(NSData *data, uint64_t *remaining, CGImageRef *out);
int rsToolLoadStill(id input, ToolLimits limits, uint64_t *remaining, CGImageRef *out);
void rsOpenAdjustment(id input, ToolLimits limits, dispatch_block_t finished);
// A comparison is owned by its adjustment window. Both oriented CGImages
// are already decoded; no file URL or global inspector ownership is involved.
NSWindow *rsAdjustmentComparison(id original, id encoded, RSStillFormat format, NSRect visible);
NSWindow *rsAdjustmentMeasure(id encoded, RSStillFormat format, NSRect visible);
void rsRetireAdjustmentComparison(NSWindow *window);
// A live adjustment retains the global image-tools lock. Neither its nested
// PDF sheet nor the independently reserved split panel may release that lock.
typedef void (^RSAdjustmentDone)(int status);
BOOL rsAdjustmentSplit(NSWindow *owner, id pixels, RSAdjustmentDone done);
BOOL rsAdjustmentPDF(NSWindow *owner, NSData *encoded, id thumbnail, ToolSize size,
                     ToolLimits limits, RSAdjustmentDone done);
int rsAdjustmentReadCodes(id pixels, NSString *__autoreleasing *text);
BOOL rsAdjustmentCopyCodes(NSPasteboard *board, NSString *text);
#ifdef RUSTSHOT_SMOKE
int rsAdjustmentComparisonSmoke(void);
int rsCheckAdjustmentComparison(NSWindow *window, id source, RSStillFormat format, ToolSize expected);
BOOL rsCheckAdjustmentMeasure(NSWindow *window, ToolSize expected);
BOOL rsCheckAdjustmentSplit(id pixels, ToolSize expected);
BOOL rsCheckAdjustmentPDF(NSData *encoded, id thumbnail, ToolSize size, ToolLimits limits);
#endif
NSString *rsImageToolError(int status);
typedef bool (*RSImageCancelled)(void *);
int rsEncodeWebP(CGContextRef context, uint64_t sourceBytes, RSStillFormat format, int quality,
                 void *job, RSImageCancelled cancelled, NSMutableData *result);
// Render into a new, untransformed bitmap. Discard the entire surface on any
// error. The caller draws watermarks only after a successful render.
int rsRenderAdjusted(CGContextRef context, CGImageRef input, RSImageEdits edits, uint16_t sharpen,
                     BOOL jpeg, void *job, RSImageCancelled cancelled);
NSPopUpButton *rsSharpenControl(NSRect frame, id target, SEL changed);

static inline CGContextRef newBitmap(ToolSize size) {
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return NULL;
    CGContextRef context = CGBitmapContextCreate(NULL, size.width, size.height, 8, size.width * 4,
        space, kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(space);
    return context;
}

static inline BOOL currentToolPath(NSURL *url, BOOL directory, const struct stat *expected) {
    int fd = gLocal(url.path,directory);
    if (fd < 0) return NO;
    struct stat actual;
    BOOL match = !fstat(fd,&actual) && expected->st_dev == actual.st_dev && expected->st_ino == actual.st_ino;
    close(fd);
    return match;
}
