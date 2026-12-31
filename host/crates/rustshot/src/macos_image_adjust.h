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
       ToolPdfCount, ToolPdfSize, ToolOutputLimit };

// The still decoder returns one orientation-corrected +1 CGImage. A failed
// decode consumes no pixel budget. Both functions run on a worker queue.
int rustshot_decode_still(NSData *data, uint64_t *remaining, CGImageRef *out);
int rsToolLoadStill(id input, ToolLimits limits, uint64_t *remaining, CGImageRef *out);
void rsOpenAdjustment(id input, ToolLimits limits, dispatch_block_t finished);
// A comparison is owned by its adjustment window. Both oriented CGImages
// are already decoded; no file URL or global inspector ownership is involved.
NSWindow *rsAdjustmentComparison(id original, id encoded, BOOL jpeg, NSRect visible);
void rsRetireAdjustmentComparison(NSWindow *window);
#ifdef RUSTSHOT_SMOKE
int rsAdjustmentComparisonSmoke(void);
int rsCheckAdjustmentComparison(NSWindow *window, id source, BOOL jpeg, ToolSize expected);
#endif
NSString *rsImageToolError(int status);
typedef bool (*RSImageCancelled)(void *);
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
