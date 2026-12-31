// ScreenCaptureKit owns its completion blocks. Rust receives borrowed data only
// on the calling thread, after a successful wait, never from a late completion.
#import <Foundation/Foundation.h>
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ImageIO/ImageIO.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import "macos_display_filter.h"
#import "macos_language.h"
#import <dispatch/dispatch.h>
#include <math.h>
#include <stdatomic.h>
#include <stdbool.h>

// Keep in sync with Display and CaptureError in macos_capture.rs.
typedef struct {
    uint32_t displayID;
    bool is_main;
    double x, y;
    uint32_t width, height;
    double scale;
} RustshotDisplay;

enum {
    RSSuccess = 0, RSUnsupported, RSMainThread, RSPermissionDenied, RSNoDisplays,
    RSDisplayNotFound, RSTimeout, RSInvalidSize, RSCaptureFailed, RSEncodingFailed,
    RSClipboardChanged, RSClipboardUnavailable, RSInvalidPNG, RSClipboardWriteFailed,
    RSClipboardMainThread
};

bool rustshot_macos_prefers_chinese(void) {
    @autoreleasepool {
        return [NSLocale.preferredLanguages.firstObject.lowercaseString hasPrefix:@"zh"];
    }
}

void rustshot_macos_language_changed(void) {
    dispatch_block_t refresh = ^{
        @autoreleasepool {
            [NSNotificationCenter.defaultCenter postNotificationName:RSUILanguageDidChange object:nil];
        }
    };
    if (NSThread.isMainThread) refresh();
    else dispatch_async(dispatch_get_main_queue(), refresh);
}

// A granted operation may be waiting for ScreenCaptureKit on a worker.
// A permission dialog can also run the main loop before returning.
static atomic_uint captureRequests;

bool rustshot_capture_idle_on_main(void) {
    return NSThread.isMainThread && !atomic_load(&captureRequests);
}

bool rustshot_macos_permission(bool request) {
    if (@available(macOS 14.0, *)) {
        if (!request) return CGPreflightScreenCaptureAccess();
        atomic_fetch_add(&captureRequests,1);
        @try { return CGRequestScreenCaptureAccess(); }
        @finally { atomic_fetch_sub(&captureRequests,1); }
    }
    return false;
}

uint32_t rustshot_macos_pixels(double points, double scale) {
    double pixels = round(points * scale);
    if (!(points > 0 && scale > 0 && pixels >= 1 && pixels <= UINT32_MAX)) return 0;
    return (uint32_t)pixels;
}

static int failure(NSError *error) API_AVAILABLE(macos(14.0)) {
    if ([error.domain isEqualToString:SCStreamErrorDomain] &&
        error.code == SCStreamErrorUserDeclined) return RSPermissionDenied;
    return RSCaptureFailed;
}

static NSData *encodePNG(CGImageRef image) {
    NSMutableData *bytes = [NSMutableData data];
    CGImageDestinationRef dest = CGImageDestinationCreateWithData(
        (__bridge CFMutableDataRef)bytes, CFSTR("public.png"), 1, NULL);
    if (!dest) return nil;
    CGImageDestinationAddImage(dest, image, NULL);
    bool ok = CGImageDestinationFinalize(dest);
    CFRelease(dest);
    return ok && bytes.length ? bytes : nil;
}

typedef void (*DisplaySink)(void *, RustshotDisplay);
typedef void (*ImageSink)(void *, const uint8_t *, size_t);

static int readContent(uint32_t requested, void *output, DisplaySink list, ImageSink image)
    API_AVAILABLE(macos(14.0)) {
    if ([NSThread isMainThread]) return RSMainThread;
    if (!CGPreflightScreenCaptureAccess()) return RSPermissionDenied;
    dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW, 15 * NSEC_PER_SEC);
    dispatch_semaphore_t ready = dispatch_semaphore_create(0);
    __block SCShareableContent *available = nil;
    __block NSError *queryError = nil;
    [SCShareableContent getShareableContentExcludingDesktopWindows:YES
        onScreenWindowsOnly:NO completionHandler:^(SCShareableContent *content, NSError *error) {
            available = content;
            queryError = error;
            dispatch_semaphore_signal(ready);
        }];
    if (dispatch_semaphore_wait(ready, deadline)) return RSTimeout;
    if (queryError) return failure(queryError);
    if (!available.displays.count) return RSNoDisplays;

    CGDirectDisplayID main = CGMainDisplayID();
    for (SCDisplay *screen in available.displays) {
        if (!list && screen.displayID != (requested ? requested : main)) continue;
        SCContentFilter *filter = rustshotDisplayFilter(available,screen);
        if (!filter) return RSCaptureFailed;
        CGSize size = filter.contentRect.size;
        double scale = filter.pointPixelScale;
        uint32_t width = rustshot_macos_pixels(size.width, scale);
        uint32_t height = rustshot_macos_pixels(size.height, scale);
        if (!width || !height) return RSInvalidSize;
        if (list) {
            CGPoint origin = screen.frame.origin;
            list(output, (RustshotDisplay){screen.displayID, screen.displayID == main,
                                         origin.x, origin.y, width, height, scale});
            continue;
        }
        SCStreamConfiguration *config = [SCStreamConfiguration new];
        config.width = width;
        config.height = height;
        config.showsCursor = NO;
        __block NSData *png = nil;
        __block int status = RSCaptureFailed;
        [SCScreenshotManager captureImageWithFilter:filter configuration:config
            completionHandler:^(CGImageRef frame, NSError *error) {
                @autoreleasepool {
                    if (error || !frame) {
                        status = failure(error);
                    } else {
                        png = encodePNG(frame);
                        status = png ? RSSuccess : RSEncodingFailed;
                    }
                    dispatch_semaphore_signal(ready);
                }
            }];
        if (dispatch_semaphore_wait(ready, deadline)) return RSTimeout;
        if (status == RSSuccess) image(output, png.bytes, png.length);
        return status;
    }
    return list ? RSSuccess : RSDisplayNotFound;
}

int rustshot_macos_read(uint32_t requested, void *output, DisplaySink list, ImageSink image) {
    @autoreleasepool {
        if (@available(macOS 14.0, *)) {
            atomic_fetch_add(&captureRequests,1);
            @try { return readContent(requested, output, list, image); }
            @finally { atomic_fetch_sub(&captureRequests,1); }
        }
        return RSUnsupported;
    }
}

int rustshot_macos_clipboard_version(int64_t *version) {
    @autoreleasepool {
        if (![NSThread isMainThread]) return RSClipboardMainThread;
        @try {
            NSPasteboard *board = [NSPasteboard generalPasteboard];
            if (!board) return RSClipboardUnavailable;
            *version = board.changeCount;
            return *version < 0 ? RSClipboardUnavailable : RSSuccess;
        } @catch (NSException *exception) {
            return RSClipboardUnavailable;
        }
    }
}

static int publishPNG(NSPasteboard *board, NSData *png, NSInteger expected, BOOL internal) {
    if (!board) return RSClipboardUnavailable;
    if (!png.length) return RSInvalidPNG;
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)png, NULL);
    if (!source) return RSInvalidPNG;
    CFStringRef type = CGImageSourceGetType(source);
    bool valid = type && CFEqual(type, CFSTR("public.png")) &&
                 CGImageSourceGetCount(source) == 1 &&
                 CGImageSourceGetStatus(source) == kCGImageStatusComplete;
    CFRelease(source);
    if (!valid) return RSInvalidPNG;

    NSPasteboardItem *item = [NSPasteboardItem new];
    if (![item setData:png forType:NSPasteboardTypePNG]) return RSClipboardWriteFailed;
    if (internal && ![item setString:@"1" forType:@"cc.alinko.eaclip.internal"])
        return RSClipboardWriteFailed;
    NSArray *items = @[item];
    // AppKit has no atomic compare-and-replace. Finish preparation before the
    // last check, check ownership again after clearing and never retry a write.
    if (board.changeCount != expected) return RSClipboardChanged;
    NSInteger owner = [board clearContents];
    if (owner < 0 || owner == expected) return RSClipboardWriteFailed;
    if (board.changeCount != owner) return RSClipboardChanged;
    return [board writeObjects:items] ? RSSuccess : RSClipboardWriteFailed;
}

// A pin is already local. Permit explicit user actions without feeding
// the rendered text image back into automatic clipboard history.
int rustshot_publish_pin_png(NSPasteboard *board, NSData *png, NSInteger expected) {
    return publishPNG(board,png,expected,YES);
}

// The editor owns immutable, already encoded pixels. Use the same guarded
// publication for combined output and isolated pasteboard checks.
int rustshot_publish_capture_png(NSPasteboard *board, NSData *png, NSInteger expected) {
    if (!NSThread.isMainThread) return RSClipboardMainThread;
    @try { return publishPNG(board,png,expected,NO); }
    @catch (NSException *error) { return RSClipboardWriteFailed; }
}

int rustshot_macos_copy_png(const uint8_t *bytes, size_t length, int64_t expected) {
    @autoreleasepool {
        if (![NSThread isMainThread]) return RSClipboardMainThread;
        if (!length) return RSInvalidPNG;
        @try {
            NSData *png = [NSData dataWithBytes:bytes length:length];
            return rustshot_publish_capture_png([NSPasteboard generalPasteboard], png, expected);
        } @catch (NSException *exception) {
            return RSClipboardWriteFailed;
        }
    }
}

// Test entry point. The only pasteboard it can access is created here.
int rustshot_macos_private_roundtrip(void) {
    @autoreleasepool {
        NSPasteboard *board = nil;
        @try {
            board = [NSPasteboard pasteboardWithUniqueName];
            if (!board) return RSClipboardUnavailable;
            CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
            CGContextRef bitmap = CGBitmapContextCreate(NULL, 1, 1, 8, 4, space,
                                                       kCGImageAlphaPremultipliedLast);
            CGColorSpaceRelease(space);
            if (!bitmap) return RSEncodingFailed;
            CGContextSetRGBFillColor(bitmap, 0.2, 0.6, 0.8, 1);
            CGContextFillRect(bitmap, CGRectMake(0, 0, 1, 1));
            CGImageRef image = CGBitmapContextCreateImage(bitmap);
            CGContextRelease(bitmap);
            if (!image) return RSEncodingFailed;
            NSData *png = encodePNG(image);
            CGImageRelease(image);
            if (!png) return RSEncodingFailed;
            NSInteger before = board.changeCount;
            int status = publishPNG(board, png, before, NO);
            if (status != RSSuccess) return status;
            NSInteger after = board.changeCount;
            if (publishPNG(board, png, before, NO) != RSClipboardChanged ||
                publishPNG(board, [NSData data], after, NO) != RSInvalidPNG ||
                board.changeCount != after) return RSClipboardWriteFailed;
            NSArray<NSPasteboardItem *> *items = board.pasteboardItems;
            if (items.count != 1 || items.firstObject.types.count != 1 ||
                ![[items.firstObject dataForType:NSPasteboardTypePNG] isEqualToData:png])
                return RSClipboardWriteFailed;
            return RSSuccess;
        } @catch (NSException *exception) {
            return RSClipboardUnavailable;
        } @finally {
            [board releaseGlobally];
        }
    }
}
