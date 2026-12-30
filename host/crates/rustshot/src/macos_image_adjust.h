#pragma once
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import "macos_local_file.h"
#include <stdbool.h>

typedef struct { size_t items; uint64_t pixels; uint32_t side; } ToolLimits;
typedef struct { uint32_t width, height; } ToolSize;
enum { ToolOK, ToolCount, ToolInput, ToolSizeError, ToolExists, ToolSave, ToolCancel,
       ToolPdfCount, ToolPdfSize, ToolOutputLimit };

// The still decoder returns one orientation-corrected +1 CGImage. A failed
// decode consumes no pixel budget. Both functions run on a worker queue.
int rustshot_decode_still(NSData *data, uint64_t *remaining, CGImageRef *out);
int rsToolLoadStill(id input, ToolLimits limits, uint64_t *remaining, CGImageRef *out);
void rsOpenAdjustment(id input, ToolLimits limits, dispatch_block_t finished);
NSString *rsImageToolError(int status);
typedef bool (*RSImageCancelled)(void *);
int rsFinishPixels(CGContextRef context, uint16_t amount, BOOL jpeg, void *job, RSImageCancelled cancelled);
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
