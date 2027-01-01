// One immutable, EXIF-oriented input. Every edit starts from those pixels.
// The preview is decoded from the exact byte stream that Save Copy publishes.
#import <AppKit/AppKit.h>
#import "macos_language.h"
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import "macos_image_adjust.h"
#ifdef RUSTSHOT_SMOKE
#import "../../../scripts/macos_demo/frames.h"
#endif
#include <errno.h>
#include <math.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>

extern void rustshot_gallery_saved_if_current(NSURL *, uint64_t, uint64_t);
extern int rustshot_sharpen_rgba(uint8_t *,size_t,uint32_t,uint32_t,uint16_t,void *,RSImageCancelled);

enum { AdjustMaxBytes = 64*1024*1024 };
// Keep in sync with rustshot_adjust_handoff_allowed in macos_image_batch.rs.
typedef NS_ENUM(uint32_t, RSOutputTool) {
    RSOutputCompare, RSOutputSplit, RSOutputMeasure, RSOutputCodes, RSOutputPDF
};
extern bool rustshot_adjust_handoff_allowed(uint32_t,uint32_t,uint32_t,size_t);
typedef struct {
    ToolSize size;
    RSImageEdits edits;
    RSStillFormat format;
    int quality;
    uint16_t sharpen;
} RSAdjustment;

static BOOL adjustValid(RSAdjustment p, ToolLimits limits) {
    return p.size.width && p.size.height && p.size.width <= limits.side && p.size.height <= limits.side &&
        (uint64_t)p.size.width*p.size.height <= limits.pixels && rsEditsValid(p.edits) &&
        p.format <= RSStillWebPLossy && p.quality >= 1 && p.quality <= 100 && p.sharpen <= 200;
}

// Always use the source ratio. Repeated changes must not accumulate rounding.
static uint32_t adjustLinked(uint32_t value, uint32_t from, uint32_t to) {
    return (uint32_t)MAX(1,((uint64_t)value*to + from/2)/from);
}

@interface RSAdjustJob : NSObject
@property(atomic) BOOL cancelled;
@property(nonatomic) RSOutputTool tool;
@property(nonatomic) BOOL committing, overflow;
@property(nonatomic,strong) NSMutableData *buffer;
- (void)cancel;
- (BOOL)claimPublication;
@end
@implementation RSAdjustJob
- (void)cancel {
    @synchronized (self) { if (!_committing) self.cancelled = YES; }
}
- (BOOL)claimPublication {
    @synchronized (self) {
        if (self.cancelled || _committing) return NO;
        _committing = YES;
        return YES;
    }
}
@end

@interface RSAdjustResult : NSObject
@property(nonatomic,strong) NSData *data;
@property(nonatomic,strong) id preview;
@property(nonatomic,strong) NSObject *menuToken;
@property(nonatomic) RSAdjustment options;
@end
@implementation RSAdjustResult
@end

// Operate directly on the sRGB premultiplied channels. The neutral point and
// brightness offset scale with alpha. JPEG gets a white matte *after* edits.
static int adjustColors(CGContextRef context, ToolSize size, RSImageEdits e,
                        void *job, RSImageCancelled cancelled) {
    if (!e.brightness && !e.contrast && !e.saturation && !e.grayscale && !e.invert) return ToolOK;
    CGContextFlush(context);
    uint8_t *base = CGBitmapContextGetData(context);
    if (!base) return ToolInput;
    size_t stride = CGBitmapContextGetBytesPerRow(context);
    float contrast = (100+e.contrast)/100.f, saturation = e.grayscale ? 0 : (100+e.saturation)/100.f;
    float offset = (1.f-contrast)*.5f + e.brightness/100.f;
    for (uint32_t y=0; y<size.height; ++y) {
        if (cancelled(job)) return ToolCancel;
        uint8_t *pixel = base + stride*y;
        for (uint32_t x=0; x<size.width; ++x, pixel+=4) {
            int alpha = pixel[3];
            if (!alpha) continue;
            float luma = .2126f*pixel[0] + .7152f*pixel[1] + .0722f*pixel[2];
            for (int c=0; c<3; ++c) {
                float value = luma+(pixel[c]-luma)*saturation;
                if (e.invert) value = alpha-value;
                float v = value*contrast + offset*alpha;
                pixel[c] = (uint8_t)MIN(alpha,MAX(0,(int)(v+.5f)));
            }
        }
    }
    return ToolOK;
}

static bool adjustCancelled(void *context) {
    return ((__bridge RSAdjustJob *)context).cancelled;
}

// Geometry, color and sharpening run on the worker. Composite onto white
// only after sharpening, so transparent edges never pick up white fringes.
int rsRenderAdjusted(CGContextRef context, CGImageRef input, RSImageEdits edits, uint16_t amount,
                     BOOL jpeg, void *job, RSImageCancelled cancelled) {
    if (!context || !input || !job || !cancelled) return ToolInput;
    if (!rsEditsValid(edits) || amount > 200) return ToolSizeError;
    if (cancelled(job)) return ToolCancel;
    size_t w = CGBitmapContextGetWidth(context), h = CGBitmapContextGetHeight(context);
    if (!w || !h || w > 65535 || h > 65535 || w*h > 32000000 ||
        CGBitmapContextGetBytesPerRow(context) != w*4) return ToolSizeError;
    ToolSize size = {(uint32_t)w,(uint32_t)h};
    // Integer quarter turns avoid interpolation at a half-pixel boundary
    // on odd-sized images. Keep the output axes for the watermark pass.
    const int cosines[] = {1,0,-1,0}, sines[] = {0,-1,0,1};
    int c = cosines[edits.turns], s = sines[edits.turns];
    CGContextSaveGState(context);
    CGContextTranslateCTM(context,w/2.,h/2.);
    CGContextScaleCTM(context,edits.mirrorX ? -1 : 1,edits.mirrorY ? -1 : 1);
    CGContextConcatCTM(context,CGAffineTransformMake(c,s,-s,c,0,0));
    ToolSize draw = rsOrientedSize(size,edits.turns);
    CGContextSetBlendMode(context,kCGBlendModeCopy);
    CGContextSetInterpolationQuality(context,kCGInterpolationHigh);
    CGContextDrawImage(context,CGRectMake(-(draw.width/2.),-(draw.height/2.),draw.width,draw.height),input);
    CGContextRestoreGState(context);
    if (cancelled(job)) return ToolCancel;
    int color = adjustColors(context,size,edits,job,cancelled);
    if (color || (!amount && !jpeg)) return color;
    CGContextFlush(context);
    uint8_t *base = CGBitmapContextGetData(context);
    if (!base) return ToolInput;
    if (amount) {
        int status = rustshot_sharpen_rgba(base,w*h*4,(uint32_t)w,(uint32_t)h,amount,job,cancelled);
        if (status) return status;
    }
    if (jpeg) for (size_t y=0; y<h; ++y) {
        if (cancelled(job)) return ToolCancel;
        uint8_t *p = base + y*w*4;
        for (size_t x=0; x<w; ++x,p+=4) {
            if (p[3] == 255) continue;
            for (int c=0; c<3; ++c) p[c] = (uint8_t)MIN(255,p[c]+255-p[3]);
            p[3] = 255;
        }
    }
    return cancelled(job) ? ToolCancel : ToolOK;
}

static size_t adjustAppend(void *context, const void *bytes, size_t length) {
    RSAdjustJob *job = (__bridge RSAdjustJob *)context;
    if (job.cancelled || job.overflow) return 0;
    if (length > AdjustMaxBytes-job.buffer.length) { job.overflow = YES; return 0; }
    [job.buffer appendBytes:bytes length:length];
    return length;
}

extern bool rustshot_webp_encode(const uint8_t *,size_t,uint32_t,uint32_t,uint64_t,bool,uint32_t,
    void *,RSImageCancelled,void *,bool (*)(void *,const uint8_t *,size_t));
static bool storeWebP(void *sink, const uint8_t *bytes, size_t length) {
    NSMutableData *buffer = (__bridge NSMutableData *)sink;
    if (!buffer || buffer.length || !bytes || !length || length > AdjustMaxBytes) return false;
    // Never unwind an Objective-C exception through the Rust codec.
    @try { [buffer appendBytes:bytes length:length]; return true; }
    @catch (NSException *error) { return false; }
}

// The context always comes from newBitmap. Read its premultiplied RGBA
// directly while the worker owns it, after all edits and any watermark.
int rsEncodeWebP(CGContextRef context, uint64_t sourceBytes, RSStillFormat format, int quality,
                 void *job, RSImageCancelled cancelled, NSMutableData *result) {
    if (!context || !sourceBytes || !rsWebP(format) || !cancelled || !job || !result || result.length)
        return ToolInput;
    if (cancelled(job)) return ToolCancel;
    size_t w = CGBitmapContextGetWidth(context), h = CGBitmapContextGetHeight(context);
    if (!w || !h || w > 16384 || h > 16384 || w*h > 32000000 ||
        CGBitmapContextGetBytesPerRow(context) != 4*w) return ToolWebP;
    CGContextFlush(context);
    bool ok = rustshot_webp_encode(CGBitmapContextGetData(context),4*w*h,(uint32_t)w,(uint32_t)h,
        sourceBytes,format==RSStillWebPLossy,quality,job,cancelled,
        (__bridge void *)result,storeWebP);
    if (cancelled(job)) return ToolCancel;
    if (!ok || !result.length) return ToolWebP;
    CGImageSourceRef check = CGImageSourceCreateWithData((__bridge CFDataRef)result,NULL);
    if (!check) return ToolWebP;
    @try {
        CFStringRef type = CGImageSourceGetType(check);
        if (!type || !CFEqual(type,CFSTR("org.webmproject.webp")) || CGImageSourceGetCount(check) != 1)
            return ToolWebP;
        NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(check,0,NULL));
        if ([props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedLongLongValue] != w ||
            [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedLongLongValue] != h ||
            CGImageSourceGetStatus(check) != kCGImageStatusComplete) return ToolWebP;
    } @finally { CFRelease(check); }
    return cancelled(job) ? ToolCancel : ToolOK;
}

static int adjustEncode(CGImageRef frame, RSAdjustment p, RSAdjustJob *job) {
    job.buffer = [NSMutableData data];
    CGDataConsumerCallbacks callbacks = {adjustAppend,NULL};
    CGDataConsumerRef sink = CGDataConsumerCreate((__bridge void *)job,&callbacks);
    if (!sink) return ToolSave;
    CFStringRef type = p.format == RSStillJPEG ? CFSTR("public.jpeg") : CFSTR("public.png");
    CGImageDestinationRef dest = CGImageDestinationCreateWithDataConsumer(sink,type,1,NULL);
    CGDataConsumerRelease(sink);
    if (!dest) return ToolSave;
    @try {
        NSDictionary *options = p.format == RSStillJPEG ? @{
            (__bridge NSString *)kCGImageDestinationLossyCompressionQuality:@(p.quality/100.0)
        } : nil;
        CGImageDestinationAddImage(dest,frame,(__bridge CFDictionaryRef)options);
        BOOL ok = CGImageDestinationFinalize(dest);
        if (job.cancelled) return ToolCancel;
        if (job.overflow) return ToolOutputLimit;
        return ok && job.buffer.length ? ToolOK : ToolSave;
    } @finally { CFRelease(dest); }
}

static int adjustRender(CGImageRef input, RSAdjustment p, ToolLimits limits,
                        RSAdjustJob *job, RSAdjustResult *result) {
    if (!input) return ToolInput;
    if (!adjustValid(p,limits)) return ToolSizeError;
    if (job.cancelled) return ToolCancel;
    if (rsWebP(p.format) && !rsWebPSizeOK(p.format,p.size)) return ToolWebP;
    CGContextRef context = newBitmap(p.size);
    if (!context) return ToolSizeError;
    @try {
        int status = rsRenderAdjusted(context,input,p.edits,p.sharpen,p.format==RSStillJPEG,(__bridge void *)job,adjustCancelled);
        if (status || job.cancelled) return status ?: ToolCancel;
        if (rsWebP(p.format)) {
            job.buffer = [NSMutableData data];
            status = rsEncodeWebP(context,rsImageBytes(input),p.format,p.quality,
                                  (__bridge void *)job,adjustCancelled,job.buffer);
        } else {
            CGImageRef frame = CGBitmapContextCreateImage(context);
            if (!frame) return ToolSizeError;
            @try { status = adjustEncode(frame,p,job); }
            @finally { CGImageRelease(frame); }
        }
        if (status) return status;
    } @finally { CGContextRelease(context); }

    if (job.cancelled) return ToolCancel;
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)job.buffer,NULL);
    if (!source) return ToolSave;
    @try {
        CFStringRef type = CGImageSourceGetType(source);
        CFStringRef expected = rsWebP(p.format) ? CFSTR("org.webmproject.webp") :
            p.format == RSStillJPEG ? CFSTR("public.jpeg") : CFSTR("public.png");
        if (!type || !CFEqual(type,expected) ||
            CGImageSourceGetCount(source) != 1) return ToolSave;
        NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source,0,NULL));
        if ([props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedLongLongValue] != p.size.width ||
            [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedLongLongValue] != p.size.height)
            return ToolSave;
        NSDictionary *options = @{
            (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways:@YES,
            (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize:@(MIN(1100,MAX(p.size.width,p.size.height))),
            (__bridge NSString *)kCGImageSourceShouldCacheImmediately:@YES
        };
        id preview = CFBridgingRelease(CGImageSourceCreateThumbnailAtIndex(source,0,(__bridge CFDictionaryRef)options));
        if (!preview || CGImageSourceGetStatus(source) != kCGImageStatusComplete) return ToolSave;
        if (job.cancelled) return ToolCancel;
        result.preview = preview;
        // Hand off the final stream exclusively. The encoder and its sink
        // are gone; neither Save Copy nor Compare may mutate these bytes.
        result.data = job.buffer;
        result.options = p;
        job.buffer = nil;
        return ToolOK;
    } @finally { CFRelease(source); }
}

// Decode the entire encoded result, never the 1100px preview or the
// pre-compression render. The worker uses only in-memory, immutable inputs.
static id adjustComparedPixels(NSData *data, RSAdjustment p, ToolLimits limits, RSAdjustJob *job) {
    if (job.cancelled || !adjustValid(p,limits) || !data.length || data.length > AdjustMaxBytes) return nil;
    if (rsWebP(p.format)) {
        if (data.length < 12 || memcmp(data.bytes,"RIFF",4) ||
            memcmp((const uint8_t *)data.bytes+8,"WEBP",4)) return nil;
    } else if (p.format == RSStillJPEG ? (data.length < 2 || memcmp(data.bytes,"\xff\xd8",2)) :
               (data.length < 8 || memcmp(data.bytes,"\x89PNG\r\n\x1a\n",8))) return nil;
    uint64_t budget = (uint64_t)p.size.width*p.size.height;
    CGImageRef frame = NULL;
    int code = rustshot_decode_still(data,&budget,&frame);
    id pixels = CFBridgingRelease(frame);
    if (code || job.cancelled || !pixels || budget ||
        CGImageGetWidth((__bridge CGImageRef)pixels) != p.size.width ||
        CGImageGetHeight((__bridge CGImageRef)pixels) != p.size.height) return nil;
    return pixels;
}

static BOOL adjustLocalURL(NSURL *url) {
    return url.isFileURL && (!url.host.length || [url.host.lowercaseString isEqual:@"localhost"]) &&
        !url.user && !url.password && !url.port && !url.query && !url.fragment && gPathOK(url.path);
}

static int adjustTarget(NSURL *target, RSStillFormat format, struct stat *parent) {
    NSString *ext = target.pathExtension.lowercaseString;
    BOOL match = format <= RSStillWebPLossy && ([ext isEqual:rsStillExtension(format)] ||
        (format == RSStillJPEG && [ext isEqual:@"jpeg"]));
    if (!match || !adjustLocalURL(target)) return ToolSave;
    int dir = gLocal(target.URLByDeletingLastPathComponent.path,YES);
    if (dir < 0) return ToolSave;
    struct stat found;
    int status = ToolSave;
    if (!fstat(dir,parent)) {
        if (!fstatat(dir,target.lastPathComponent.fileSystemRepresentation,&found,AT_SYMLINK_NOFOLLOW))
            status = ToolExists;
        else if (errno == ENOENT) status = ToolOK;
    }
    close(dir);
    return status;
}

// Stage under an unguessable name in the selected directory, using its open
// descriptor throughout. No existing entry can be followed or overwritten.
static int adjustSave(RSAdjustResult *result, NSURL *target, struct stat expected,
                      RSAdjustJob *job, struct stat *published) {
    if (job.cancelled) return ToolCancel;
    NSData *data = result.data;
    if (!data.length || data.length > AdjustMaxBytes) return ToolOutputLimit;
    struct stat parent;
    int status = adjustTarget(target,result.options.format,&parent);
    if (status) return status;
    if (parent.st_dev != expected.st_dev || parent.st_ino != expected.st_ino) return ToolSave;
    NSURL *folder = target.URLByDeletingLastPathComponent;
    int dir = gLocal(folder.path,YES);
    if (dir < 0) return ToolSave;
    NSString *temporary = [@".eaclip-adjust-" stringByAppendingString:NSUUID.UUID.UUIDString];
    const char *temp = temporary.fileSystemRepresentation;
    const char *name = target.lastPathComponent.fileSystemRepresentation;
    int fd = -1;
    BOOL staged = NO;
    struct stat identity;
    @try {
        if (fstat(dir,&parent) || parent.st_dev != expected.st_dev || parent.st_ino != expected.st_ino)
            return ToolSave;
        fd = openat(dir,temp,O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW|O_CLOEXEC,0600);
        if (fd < 0 || fstat(fd,&identity)) return ToolSave;
        staged = YES;
        for (size_t done=0; done<data.length;) {
            if (job.cancelled) return ToolCancel;
            ssize_t n = write(fd,(const uint8_t *)data.bytes+done,MIN(data.length-done,1024*1024));
            if (n < 0 && errno == EINTR) continue;
            if (n <= 0) return ToolSave;
            done += n;
        }
        if (fsync(fd)) return ToolSave;
        int failed = close(fd);
        fd = -1;
        struct stat current;
        if (failed || !currentToolPath(folder,YES,&expected) ||
            fstatat(dir,temp,&current,AT_SYMLINK_NOFOLLOW) || current.st_dev != identity.st_dev ||
            current.st_ino != identity.st_ino || current.st_nlink != 1 || current.st_size != (off_t)data.length)
            return ToolSave;
        if (![job claimPublication]) return ToolCancel;
        if (renameatx_np(dir,temp,dir,name,RENAME_EXCL)) return errno == EEXIST ? ToolExists : ToolSave;
        staged = NO;
        if (!currentToolPath(target,NO,&current)) return ToolSave;
        *published = current;
        return ToolOK;
    } @finally {
        struct stat left;
        if (staged && !fstatat(dir,temp,&left,AT_SYMLINK_NOFOLLOW) &&
            left.st_dev == identity.st_dev && left.st_ino == identity.st_ino)
            unlinkat(dir,temp,0);
        if (fd >= 0) close(fd);
        close(dir);
    }
}

static NSString *adjustText(NSString *zh, NSString *en) {
    return rsUIIsChinese() ? zh : en;
}

NSPopUpButton *rsSharpenControl(NSRect frame, id target, SEL changed) {
    NSPopUpButton *control = [[NSPopUpButton alloc] initWithFrame:frame pullsDown:NO];
    for (NSNumber *amount in @[@0,@25,@50,@100]) {
        [control addItemWithTitle:amount.intValue ? [NSString stringWithFormat:@"%@%%",amount] :
            adjustText(@"关",@"Off")];
        control.lastItem.tag = amount.integerValue;
    }
    [control selectItemAtIndex:0];
    [control setAccessibilityLabel:adjustText(@"锐化",@"Sharpen")];
    control.toolTip = adjustText(@"按最终尺寸增强边缘，保留透明度。",@"Sharpen edges at the output size and preserve alpha.");
    control.target = target;
    control.action = changed;
    return control;
}

static NSString *adjustError(int status) {
    if (status == ToolWebP) return rsWebPError(rsUIIsChinese());
    if (status == ToolSizeError) return adjustText(@"宽高各限 1 至 65535 像素，总计最多 3200 万像素。",
        @"Choose dimensions up to 65,535 px per side and 32 MP total.");
    if (rsUIIsChinese()) return rsImageToolError(status);
    switch (status) {
        case ToolInput: return @"Choose one downloaded local still image. Animated or multi-page files cannot be opened.";
        case ToolExists: return @"This file already exists. Choose a different name.";
        case ToolOutputLimit: return @"Output exceeds 64 MiB. Reduce the dimensions or choose JPEG.";
        default: return @"Could not save. Check the folder, available space and file permissions.";
    }
}

@interface RSAdjustPreview : NSImageView
@end
@implementation RSAdjustPreview
- (void)drawRect:(NSRect)dirty {
    [NSColor.controlBackgroundColor setFill];
    NSRectFill(dirty);
    [[NSColor.labelColor colorWithAlphaComponent:.075] setFill];
    for (int y=0; y<self.bounds.size.height; y+=16)
        for (int x=(y%32 ? 16 : 0); x<self.bounds.size.width; x+=32)
            NSRectFill(NSMakeRect(x,y,16,16));
    [super drawRect:dirty];
}
@end

static uint32_t adjustDimension(NSTextField *field) {
    NSString *value = field.stringValue;
    if (!value.length || value.length > 5 ||
        [value rangeOfCharacterFromSet:NSCharacterSet.decimalDigitCharacterSet.invertedSet].location != NSNotFound)
        return 0;
    return value.intValue;
}

static NSAlert *adjustCodeReview(NSString *text) {
    NSAlert *alert = [NSAlert new];
    alert.messageText = adjustText(@"二维码和条形码",@"QR Codes and Barcodes");
    alert.informativeText = adjustText(@"请核对文字。不会自动打开链接或复制。",
        @"Review the text. Nothing is opened or copied automatically.");
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,420,180)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    NSTextView *view = [[NSTextView alloc] initWithFrame:scroll.contentView.bounds];
    view.richText = view.importsGraphics = view.editable = view.selectable = NO;
    view.automaticLinkDetectionEnabled = view.automaticDataDetectionEnabled = NO;
    view.continuousSpellCheckingEnabled = view.grammarCheckingEnabled = NO;
    view.verticallyResizable = YES;
    view.horizontallyResizable = NO;
    view.maxSize = NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    view.textContainer.containerSize = NSMakeSize(NSWidth(view.bounds),CGFLOAT_MAX);
    view.textContainer.widthTracksTextView = YES;
    view.autoresizingMask = NSViewWidthSizable;
    view.font = [NSFont systemFontOfSize:13];
    view.string = text;
    scroll.documentView = view;
    alert.accessoryView = scroll;
    [alert addButtonWithTitle:adjustText(@"取消",@"Cancel")].keyEquivalent = @"\e";
    [alert addButtonWithTitle:adjustText(@"复制文字",@"Copy Text")].keyEquivalent = @"";
    return alert;
}

@interface RSAdjustmentWindow : NSObject <NSWindowDelegate,NSTextFieldDelegate,NSOpenSavePanelDelegate>
- (void)open:(id)input limits:(ToolLimits)limits completion:(dispatch_block_t)completion;
- (void)finish;
- (void)startOutput:(RSOutputTool)tool;
@end
static RSAdjustmentWindow *adjustSession;

#ifdef RUSTSHOT_SMOKE
static CGImageRef adjustFixtureImage(void);
static BOOL adjustPixel(RSAdjustResult *result, unsigned quadrant, int red, int green, int blue, int alpha);

// Code 128-B "AB12", matching the Rust Vision fixture. The adjustment
// source used by the window below has no barcode, so only the output works.
static BOOL adjustCodeOutput(RSAdjustResult *output, ToolLimits limits) {
    const char *modules = "211214" "111323" "131123" "123221" "223211" "221132" "2331112";
    uint32_t width = 192;
    for (size_t i=0; modules[i]; ++i) width += (modules[i]-'0')*6;
    RSAdjustment options = {.size={width,288},.quality=90};
    CGContextRef surface = newBitmap(options.size);
    if (!surface) return NO;
    CGContextSetRGBFillColor(surface,1,1,1,1);
    CGContextFillRect(surface,CGRectMake(0,0,width,288));
    CGContextSetRGBFillColor(surface,0,0,0,1);
    uint32_t x = 96;
    for (size_t i=0; modules[i]; ++i) {
        uint32_t step = (modules[i]-'0')*6;
        if (!(i%2)) CGContextFillRect(surface,CGRectMake(x,48,step,192));
        x += step;
    }
    id picture = CFBridgingRelease(CGBitmapContextCreateImage(surface));
    CGContextRelease(surface);
    return picture && !adjustRender((__bridge CGImageRef)picture,options,limits,[RSAdjustJob new],output);
}
#endif

@implementation RSAdjustmentWindow {
    ToolLimits _limits;
    ToolSize _original;
    id _source;
    dispatch_queue_t _queue;
    dispatch_block_t _finished;
    RSAdjustJob *_job;
    RSAdjustJob *_comparisonJob;
    RSAdjustJob *_sheetJob;
    RSOutputTool _childTool;
    RSAdjustResult *_ready;
    NSTimer *_delay;
    NSWindow *_window;
    NSWindow *_comparison;
    NSSavePanel *_panel;
    RSAdjustPreview *_image;
    NSTextField *_sourceLabel, *_status, *_width, *_height, *_angle, *_note;
    NSButton *_lock, *_mirrorX, *_mirrorY, *_save, *_cancel, *_compare, *_next;
    NSPopUpButton *_format, *_sharpen;
    RSQualityMemory _qualityMemory;
    NSMutableArray<NSSlider *> *_sliders;
    NSMutableArray<NSTextField *> *_values;
    int _turns;
    BOOL _heightEdited, _saving, _closeAfterSave, _deferredFinish;
#ifdef RUSTSHOT_SMOKE
    BOOL _offscreen;
    void (^_handoff)(dispatch_block_t);
    RSAdjustmentDone _sheetReply;
    NSAlert *_testReview;
    NSPasteboard *_testBoard;
#endif
}

- (NSTextField *)label:(NSString *)title rect:(NSRect)rect {
    NSTextField *label = [NSTextField labelWithString:title];
    label.frame = rect;
    label.lineBreakMode = NSLineBreakByTruncatingMiddle;
    [_window.contentView addSubview:label];
    return label;
}

- (NSButton *)button:(NSString *)title rect:(NSRect)rect action:(SEL)action {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = rect;
    [_window.contentView addSubview:button];
    return button;
}

- (NSButton *)check:(NSString *)title rect:(NSRect)rect {
    NSButton *check = [NSButton checkboxWithTitle:title target:self action:@selector(changed:)];
    check.frame = rect;
    [_window.contentView addSubview:check];
    return check;
}

- (NSTextField *)dimension:(NSString *)label x:(CGFloat)x {
    [self label:label rect:NSMakeRect(x,478,50,22)];
    NSTextField *field = [NSTextField textFieldWithString:@""];
    field.frame = NSMakeRect(x+51,478,88,24);
    field.delegate = self;
    field.alignment = NSTextAlignmentRight;
    [field setAccessibilityLabel:label];
    [_window.contentView addSubview:field];
    return field;
}

- (void)slider:(NSString *)label y:(CGFloat)y min:(double)min max:(double)max {
    [self label:label rect:NSMakeRect(526,y,88,22)];
    NSSlider *slider = [NSSlider sliderWithValue:max/2 minValue:min maxValue:max
                                         target:self action:@selector(changed:)];
    slider.frame = NSMakeRect(612,y,156,24);
    slider.continuous = YES;
    [slider setAccessibilityLabel:label];
    [_window.contentView addSubview:slider];
    [_sliders addObject:slider];
    NSTextField *value = [self label:@"" rect:NSMakeRect(768,y,54,22)];
    value.alignment = NSTextAlignmentRight;
    [_values addObject:value];
}

- (void)buildWindow {
    _window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,844,554)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable
        backing:NSBackingStoreBuffered defer:NO];
    _window.title = adjustText(@"调整大小与格式",@"Resize and Format");
    _window.releasedWhenClosed = NO;
    _window.delegate = self;
    _sourceLabel = [self label:adjustText(@"输出预览",@"Output preview") rect:NSMakeRect(18,512,486,22)];
    _image = [[RSAdjustPreview alloc] initWithFrame:NSMakeRect(18,96,486,406)];
    // A dirty rect can extend past an AppKit view, including the size
    // label above it. Keep the preview background and partial tiles inside.
    _image.clipsToBounds = YES;
    _image.imageScaling = NSImageScaleProportionallyUpOrDown;
    [_window.contentView addSubview:_image];
    [self label:adjustText(@"输出尺寸（像素）",@"Output size (pixels)") rect:NSMakeRect(526,512,295,22)];
    _width = [self dimension:adjustText(@"宽度",@"Width") x:526];
    _height = [self dimension:adjustText(@"高度",@"Height") x:682];
    _lock = [self check:adjustText(@"锁定原始比例",@"Lock aspect ratio") rect:NSMakeRect(526,441,162,24)];
    NSPopUpButton *scale = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(690,440,135,26) pullsDown:NO];
    [scale addItemsWithTitles:@[adjustText(@"缩放到…",@"Scale to…"),@"25%",@"50%",@"75%",@"100%",@"150%",@"200%"]];
    scale.target = self;
    scale.action = @selector(scale:);
    [_window.contentView addSubview:scale];
    [self button:adjustText(@"向左旋转",@"Rotate left") rect:NSMakeRect(522,398,116,32)
        action:@selector(rotate:)].tag = -1;
    [self button:adjustText(@"向右旋转",@"Rotate right") rect:NSMakeRect(640,398,120,32)
        action:@selector(rotate:)].tag = 1;
    _angle = [self label:@"" rect:NSMakeRect(773,403,52,22)];
    _angle.alignment = NSTextAlignmentRight;
    _mirrorX = [self check:adjustText(@"水平镜像",@"Flip horizontally") rect:NSMakeRect(526,365,155,24)];
    _mirrorY = [self check:adjustText(@"垂直镜像",@"Flip vertically") rect:NSMakeRect(682,365,145,24)];
    _sliders = [NSMutableArray array];
    _values = [NSMutableArray array];
    [self slider:adjustText(@"亮度",@"Brightness") y:329 min:-100 max:100];
    [self slider:adjustText(@"对比度",@"Contrast") y:295 min:0 max:200];
    [self slider:adjustText(@"饱和度",@"Saturation") y:261 min:0 max:200];
    [self label:adjustText(@"锐化",@"Sharpen") rect:NSMakeRect(526,227,82,20)];
    _sharpen = rsSharpenControl(NSMakeRect(612,225,212,27),self,@selector(changed:));
    [_window.contentView addSubview:_sharpen];
    [self label:adjustText(@"格式",@"Format") rect:NSMakeRect(526,192,82,20)];
    _format = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(612,190,212,27) pullsDown:NO];
    [_format addItemsWithTitles:rsStillFormats(rsUIIsChinese())];
    _format.target = self;
    _format.action = @selector(changed:);
    [_window.contentView addSubview:_format];
    [self slider:adjustText(@"质量",@"Quality") y:153 min:1 max:100];
    _note = [self label:@"" rect:NSMakeRect(526,96,296,44)];
    _note.lineBreakMode = NSLineBreakByWordWrapping;
    _note.maximumNumberOfLines = 2;
    _note.textColor = NSColor.secondaryLabelColor;
    _status = [self label:adjustText(@"正在读取图片…",@"Opening image…") rect:NSMakeRect(18,55,805,23)];
    [self button:adjustText(@"重置",@"Reset") rect:NSMakeRect(13,10,96,32) action:@selector(reset:)];
    _compare = [self button:@"" rect:NSMakeRect(114,10,150,32) action:@selector(compareOutput:)];
    _next = [self button:@"" rect:NSMakeRect(270,10,240,32) action:@selector(chooseOutputTool:)];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(compareLanguage:)
        name:RSUILanguageDidChange object:nil];
    _cancel = [self button:@"" rect:NSMakeRect(541,10,126,32) action:@selector(cancel:)];
    _cancel.keyEquivalent = @"\e";
    _save = [self button:adjustText(@"另存副本…",@"Save Copy…") rect:NSMakeRect(667,10,163,32) action:@selector(save:)];
    _save.keyEquivalent = @"\r";
    [self controls];
#ifdef RUSTSHOT_SMOKE
    if (_offscreen) return;
#endif
    [_window center];
    [_window makeKeyAndOrderFront:nil];
}

- (void)compareLanguage:(NSNotification *)notification {
    _compare.title = _comparisonJob && _comparisonJob.tool == RSOutputCompare ? adjustText(@"正在解码…",@"Decoding…") :
        adjustText(@"前后对比",@"Compare");
    _compare.toolTip = adjustText(@"对比原图与实际编码后的副本，可拖动分界线或并排缩放。",
        @"Compare the original with the encoded copy. Drag the divider or zoom side by side.");
    _next.title = adjustText(@"用结果继续 ▾",@"Continue with Result ▾");
    _next.toolTip = adjustText(@"对当前成品分割、取色与测量、识别条码或转 PDF。",
        @"Split, sample colors, measure, scan codes or export the encoded output to PDF.");
}

- (void)controls {
    BOOL enabled = _source && !_panel && !_saving && !_sheetJob;
    for (NSView *item in _window.contentView.subviews) {
        if ([item isKindOfClass:NSButton.class] || [item isKindOfClass:NSSlider.class] ||
            item == _width || item == _height) ((NSControl *)item).enabled = enabled;
    }
    RSStillFormat format = (RSStillFormat)_format.indexOfSelectedItem;
    _sliders[3].enabled = enabled && rsHasQuality(format);
    _values[3].hidden = !rsHasQuality(format);
    _save.enabled = enabled && _ready != nil;
    _next.enabled = _compare.enabled = _save.enabled && !_comparisonJob && !_job && !_delay;
    [self compareLanguage:nil];
    _cancel.enabled = !_sheetJob && !_panel && !(_saving && _job.cancelled);
    _cancel.title = _saving ? adjustText(@"取消保存",@"Cancel Save") : adjustText(@"关闭",@"Close");
    _note.stringValue = format == RSStillJPEG
        ? adjustText(@"有损压缩，透明区域填充为白色。",@"Lossy compression. Transparent areas become white.")
        : format == RSStillWebPLossy
        ? adjustText(@"有损压缩颜色，保留透明度。",@"Lossy color compression preserves transparency.")
        : adjustText(@"无损压缩，保留透明区域。",@"Lossless compression preserves transparency.");
}

- (void)showOutputStatus {
    RSAdjustment p = _ready.options;
    NSString *bytes = [NSByteCountFormatter stringFromByteCount:(int64_t)_ready.data.length
                                                     countStyle:NSByteCountFormatterCountStyleFile];
    _status.stringValue = [NSString stringWithFormat:@"%@   ·   %u × %u px   ·   %@",
        rsStillName(p.format),p.size.width,p.size.height,bytes];
}

- (void)retireComparison {
    [_comparisonJob cancel];
    _comparisonJob = nil;
    NSWindow *window = _comparison;
    _comparison = nil;
    window.delegate = nil;
    rsRetireAdjustmentComparison(window);
    [window close];
}

- (BOOL)canContinue {
    return _finished && _source && _ready.data.length && _ready.preview && !_panel &&
        !_saving && !_job && !_delay && !_comparisonJob && !_sheetJob && !_window.attachedSheet;
}

- (void)continueItem:(NSMenuItem *)item {
    if (item.tag < RSOutputSplit || item.tag > RSOutputPDF || !_ready.menuToken ||
        item.representedObject != _ready.menuToken) return;
    _ready.menuToken = nil;
    [self startOutput:(RSOutputTool)item.tag];
}

- (NSMenu *)outputMenu {
    if (![self canContinue]) return nil;
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    // Keep only a revision token in AppKit's menu, never the encoded data.
    _ready.menuToken = [NSObject new];
    NSArray *names = @[adjustText(@"分割图片…",@"Split Image…"),
                       adjustText(@"取色与测量…",@"Color & Measure…"),
                       adjustText(@"识别二维码和条形码…",@"Scan QR Codes and Barcodes…"),
                       adjustText(@"转 PDF…",@"Convert to PDF…")];
    for (NSUInteger i = 0; i < names.count; ++i) {
        NSMenuItem *item = [menu addItemWithTitle:names[i] action:@selector(continueItem:) keyEquivalent:@""];
        item.tag = RSOutputSplit+i;
        item.target = self;
        item.representedObject = _ready.menuToken;
    }
    return menu;
}

- (void)chooseOutputTool:(id)sender {
    NSMenu *menu = [self outputMenu];
    if (menu) [menu popUpMenuPositioningItem:nil atLocation:NSMakePoint(0,NSMinY(_next.bounds)) inView:_next];
}

- (void)endSheetJob:(RSAdjustJob *)job status:(int)status {
    if (!job || _sheetJob != job) return;
    _sheetJob = nil;
    if (_deferredFinish) { [self finish]; return; }
    [self controls];
    if (!status && job.tool == RSOutputCodes)
        _status.stringValue = adjustText(@"已复制条码文字。",@"Code text copied.");
    else if (!status || status == ToolCancel) [self showOutputStatus];
    else if (job.tool == RSOutputCodes)
        _status.stringValue = adjustText(@"无法复制条码文字，请重试。",@"Could not copy the code text. Try again.");
    else _status.stringValue = adjustError(status);
}

- (void)reviewCodes:(NSString *)codes job:(RSAdjustJob *)job result:(RSAdjustResult *)result {
    NSAlert *alert = adjustCodeReview(codes);
    __weak RSAdjustmentWindow *owner = self;
    void (^answer)(NSModalResponse) = ^(NSModalResponse response) {
        RSAdjustmentWindow *window = owner;
        if (!window || window->_sheetJob != job) return;
        int status = ToolCancel;
        @try {
            if (response == NSAlertSecondButtonReturn && window->_finished && !window->_deferredFinish &&
                !job.cancelled && window->_ready == result) {
#ifdef RUSTSHOT_SMOKE
                NSPasteboard *board = window->_offscreen ? window->_testBoard : NSPasteboard.generalPasteboard;
#else
                NSPasteboard *board = NSPasteboard.generalPasteboard;
#endif
                status = rsAdjustmentCopyCodes(board,codes) ? ToolOK : ToolSave;
            }
        } @catch (NSException *error) { status = ToolSave; }
        [window endSheetJob:job status:status];
    };
#ifdef RUSTSHOT_SMOKE
    if (_offscreen) {
        _testReview = alert;
        _sheetReply = ^(int status) { answer(status == ToolOK ? NSAlertSecondButtonReturn : NSAlertFirstButtonReturn); };
        return;
    }
#endif
    [alert beginSheetModalForWindow:_window completionHandler:answer];
}

- (void)continueExport:(RSAdjustJob *)job result:(RSAdjustResult *)result pixels:(id)pixels {
    __weak RSAdjustmentWindow *owner = self;
    RSAdjustmentDone done = ^(int status) { [owner endSheetJob:job status:status]; };
    BOOL split = job.tool == RSOutputSplit;
    BOOL accepted;
#ifdef RUSTSHOT_SMOKE
    if (_offscreen) {
        accepted = split ? rsCheckAdjustmentSplit(pixels,result.options.size) :
            rsCheckAdjustmentPDF(result.data,result.preview,result.options.size,_limits);
        if (accepted) _sheetReply = [done copy];
    } else
#endif
    {
        accepted = split ? rsAdjustmentSplit(_window,pixels,done) :
            rsAdjustmentPDF(_window,result.data,result.preview,result.options.size,_limits,done);
    }
    if (!accepted) {
        [self endSheetJob:job status:ToolCancel];
        _status.stringValue = adjustText(@"无法打开导出面板，请先完成其他导出后重试。",
            @"Cannot start this export. Finish any other export and try again.");
    } else if (_sheetJob == job) {
        _status.stringValue = adjustText(@"导出期间可在菜单栏的进度菜单中取消，调整内容会保留。",
            @"Once export starts, cancel from the progress menu in the menu bar. Your edits will be kept.");
    }
}

- (void)acceptOutput:(RSAdjustJob *)job source:(id)source result:(RSAdjustResult *)result
              pixels:(id)pixels codes:(NSString *)codes scanStatus:(int)scanStatus {
    if (!job || _comparisonJob != job) return;
    _comparisonJob = nil;
    [self controls];
    if (job.cancelled || !_finished || _source != source || _ready != result ||
        _saving || _panel || _comparison || _sheetJob || _window.attachedSheet) return;
#ifdef RUSTSHOT_SMOKE
    if (!_offscreen)
#endif
    {
        if (!_window.isVisible || _window.isMiniaturized || NSApp.isHidden) {
            [self showOutputStatus];
            return;
        }
    }
    if (!pixels && job.tool != RSOutputCompare) {
        _status.stringValue = adjustText(@"无法读取当前成品。请重新调整图片后重试。",
            @"Cannot decode this output. Adjust the image and try again.");
        return;
    }
    if (job.tool == RSOutputCodes && (scanStatus || !codes.length)) {
        _status.stringValue = scanStatus == 6 ? adjustText(@"未找到含文字的二维码或条形码。",
                @"No QR codes or barcodes with text found.") :
            scanStatus == 5 ? adjustText(@"条码文字过长或含不安全字符。",
                @"Code text is too long or contains unsafe characters.") :
            scanStatus == 2 ? adjustText(@"正在识别其他条码，请稍后重试。",
                @"Another scan is in progress. Try again shortly.") :
            adjustText(@"无法识别条码，请重试。",@"Cannot scan codes. Try again.");
        return;
    }
    if (job.tool == RSOutputSplit || job.tool == RSOutputPDF || job.tool == RSOutputCodes) {
        _sheetJob = job;
        [self controls];
        [self showOutputStatus];
        @try {
            if (job.tool == RSOutputCodes) [self reviewCodes:codes job:job result:result];
            else [self continueExport:job result:result pixels:pixels];
        } @catch (NSException *exception) {
            [self endSheetJob:job status:ToolCancel];
            _status.stringValue = adjustText(@"无法打开工具，请重试。",@"Cannot open this tool. Try again.");
        }
        return;
    }
#ifdef RUSTSHOT_SMOKE
    NSRect visible = _offscreen ? NSMakeRect(-960,-600,960,600) :
        (_window.screen ?: NSScreen.mainScreen).visibleFrame;
#else
    NSRect visible = (_window.screen ?: NSScreen.mainScreen).visibleFrame;
#endif
    NSWindow *window = job.tool == RSOutputMeasure ?
        rsAdjustmentMeasure(pixels,result.options.format,visible) :
        rsAdjustmentComparison(source,pixels,result.options.format,visible);
    if (!window) {
        _status.stringValue = job.tool == RSOutputMeasure ?
            adjustText(@"无法打开取色与测量，请重试。",@"Cannot open Color & Measure. Try again.") :
            adjustText(@"无法对比当前成品。仍可另存副本或重试。",
            @"Cannot compare the current output. Save a copy or try again.");
        return;
    }
    [self showOutputStatus];
    _comparison = window;
    _childTool = job.tool;
    window.delegate = self;
#ifdef RUSTSHOT_SMOKE
    if (_offscreen) return;
#endif
    [window makeKeyAndOrderFront:nil];
    [window makeFirstResponder:window.contentView];
}

- (void)compareOutput:(id)sender {
    [self startOutput:RSOutputCompare];
}

- (void)startOutput:(RSOutputTool)tool {
    if (![self canContinue]) return;
    ToolSize size = _ready.options.size;
    if (tool != RSOutputCompare && !rustshot_adjust_handoff_allowed(tool,size.width,size.height,_ready.data.length)) {
        _status.stringValue = tool == RSOutputSplit && size.width == 1 && size.height == 1 ?
            adjustText(@"分割至少需要两个像素。",@"Splitting requires at least two pixels.") :
            adjustText(@"此工具最多接受 32 MiB 的成品，请减小尺寸或调整质量。",
                @"This tool accepts up to 32 MiB. Reduce the size or adjust the quality.");
        return;
    }
    if (_comparison && _childTool == tool) {
#ifdef RUSTSHOT_SMOKE
        if (_offscreen) return;
#endif
        [_comparison makeKeyAndOrderFront:nil];
        return;
    }
    [self retireComparison];
    RSAdjustJob *job = [RSAdjustJob new];
    job.tool = tool;
    _comparisonJob = job;
    [self controls];
    _status.stringValue = tool == RSOutputCodes ?
        adjustText(@"正在本机识别条码…",@"Scanning codes on this Mac…") :
        adjustText(@"正在读取成品…",@"Reading output…");
    // Retain the exact oriented source and encoded revision. A stale
    // completion must never borrow a newer result or reopen a closed window.
    id source = _source;
    RSAdjustResult *result = _ready;
    NSData *data = result.data;
    RSAdjustment options = result.options;
    ToolLimits limits = _limits;
    __weak RSAdjustmentWindow *owner = self;
#ifdef RUSTSHOT_SMOKE
    void (^handoff)(dispatch_block_t) = _handoff;
#endif
    dispatch_async(_queue, ^{
        @autoreleasepool {
            id pixels = nil;
            NSString *codes = nil;
            int scanStatus = 0;
            @try {
                pixels = adjustComparedPixels(data,options,limits,job);
                if (pixels && tool == RSOutputCodes && !job.cancelled)
                    scanStatus = rsAdjustmentReadCodes(pixels,&codes);
            } @catch (NSException *exception) { pixels = nil; }
            dispatch_block_t present = ^{
                [owner acceptOutput:job source:source result:result pixels:pixels codes:codes scanStatus:scanStatus];
            };
#ifdef RUSTSHOT_SMOKE
            if (handoff) { handoff(present); return; }
#endif
            dispatch_async(dispatch_get_main_queue(),present);
        }
    });
}

- (void)linked {
    if (_lock.state != NSControlStateValueOn) return;
    ToolSize base = rsOrientedSize(_original,_turns);
    uint32_t value = adjustDimension(_heightEdited ? _height : _width);
    if (!value || value > _limits.side) return;
    if (_heightEdited) _width.stringValue = @(adjustLinked(value,base.height,base.width)).stringValue;
    else _height.stringValue = @(adjustLinked(value,base.width,base.height)).stringValue;
}

- (void)controlTextDidChange:(NSNotification *)notification {
    _heightEdited = notification.object == _height;
    [self linked];
    [self changed:nil];
}

- (void)rotate:(NSButton *)sender {
    _turns = (_turns + (int)sender.tag + 4)%4;
    NSString *old = _width.stringValue;
    _width.stringValue = _height.stringValue;
    _height.stringValue = old;
    _heightEdited = !_heightEdited;
    [self changed:nil];
}

- (void)scale:(NSPopUpButton *)sender {
    int percent = sender.selectedItem.title.intValue;
    [sender selectItemAtIndex:0];
    if (!percent) return;
    ToolSize size = rsOrientedSize(_original,_turns);
    _width.stringValue = @(adjustLinked(percent,100,size.width)).stringValue;
    _height.stringValue = @(adjustLinked(percent,100,size.height)).stringValue;
    _heightEdited = NO;
    [self changed:nil];
}

- (void)reset:(id)sender {
    _turns = 0;
    _heightEdited = NO;
    _width.stringValue = @(_original.width).stringValue;
    _height.stringValue = @(_original.height).stringValue;
    _lock.state = NSControlStateValueOn;
    _mirrorX.state = _mirrorY.state = NSControlStateValueOff;
    [_format selectItemAtIndex:0];
    [_sharpen selectItemAtIndex:0];
    _sliders[0].intValue = 0;
    _sliders[1].intValue = _sliders[2].intValue = 100;
    _sliders[3].intValue = 90;
    _qualityMemory = (RSQualityMemory){0};
    [self changed:nil];
}

- (void)changed:(id)sender {
    if (!_source || _panel || _saving || _sheetJob) return;
    [self retireComparison];
    if (sender == _lock) [self linked];
    rsSelectQuality(&_qualityMemory,(RSStillFormat)_format.indexOfSelectedItem,_sliders[3]);
    [_delay invalidate];
    _delay = nil;
    [_job cancel];
    _job = nil;
    _ready = nil;
    _image.alphaValue = .45;
    _angle.stringValue = [NSString stringWithFormat:@"%d°",90*_turns];
    for (NSUInteger i=0; i<_sliders.count; ++i)
        _values[i].stringValue = [NSString stringWithFormat:@"%d%%",_sliders[i].intValue];
    RSAdjustment p = {
        .size={adjustDimension(_width),adjustDimension(_height)},
        .edits={.turns=_turns,.mirrorX=_mirrorX.state == NSControlStateValueOn,
                .mirrorY=_mirrorY.state == NSControlStateValueOn,.brightness=_sliders[0].intValue,
                .contrast=_sliders[1].intValue-100,.saturation=_sliders[2].intValue-100},
        .format=(RSStillFormat)_format.indexOfSelectedItem,.quality=_sliders[3].intValue,
        .sharpen=(uint16_t)_sharpen.selectedItem.tag
    };
    [self controls];
    if (!adjustValid(p,_limits)) {
        _status.stringValue = adjustError(ToolSizeError);
        return;
    }
    _status.stringValue = adjustText(@"正在更新预览…",@"Updating preview…");
    // Coalesce typing and slider drags. Serial work also bounds the number
    // of full-size bitmaps and encoders alive at any one time.
    _delay = [NSTimer scheduledTimerWithTimeInterval:.18 repeats:NO block:^(NSTimer *timer) {
        if (self->_delay != timer) return;
        self->_delay = nil;
        RSAdjustJob *job = [RSAdjustJob new];
        self->_job = job;
        id input = self->_source;
        ToolLimits limits = self->_limits;
        dispatch_async(self->_queue, ^{
            @autoreleasepool {
                RSAdjustResult *output = [RSAdjustResult new];
                int status = ToolSave;
                @try { status = adjustRender((__bridge CGImageRef)input,p,limits,job,output); }
                @catch (NSException *exception) {}
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (self->_job != job || job.cancelled) return;
                    self->_job = nil;
                    if (status) self->_status.stringValue = adjustError(status);
                    else {
                        self->_ready = output;
                        self->_image.image = [[NSImage alloc] initWithCGImage:(__bridge CGImageRef)output.preview
                                                                         size:NSZeroSize];
                        self->_image.alphaValue = 1;
                        [self showOutputStatus];
                    }
                    [self controls];
                });
            }
        });
    }];
}

- (BOOL)panel:(id)sender validateURL:(NSURL *)url error:(NSError **)error {
    struct stat parent;
    int status = adjustTarget(url,_ready.options.format,&parent);
    if (!status) return YES;
    if (error) *error = [NSError errorWithDomain:NSCocoaErrorDomain
        code:status == ToolExists ? NSFileWriteFileExistsError : NSFileWriteNoPermissionError
        userInfo:@{NSLocalizedDescriptionKey:adjustError(status)}];
    return NO;
}

- (void)publish:(NSURL *)target {
    RSAdjustResult *output = _ready;
    struct stat parent;
    int check = adjustTarget(target,output.options.format,&parent);
    if (check) {
        _status.stringValue = adjustError(check);
        [self controls];
        return;
    }
    _saving = YES;
    _status.stringValue = adjustText(@"正在保存副本…",@"Saving copy…");
    RSAdjustJob *job = [RSAdjustJob new];
    _job = job;
    [self controls];
    dispatch_async(_queue, ^{
        @autoreleasepool {
            struct stat published = {0};
            int status = ToolSave;
            @try { status = adjustSave(output,target,parent,job,&published); }
            @catch (NSException *exception) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                self->_saving = NO;
                self->_job = nil;
                if (!status && currentToolPath(target,NO,&published)) {
                    rustshot_gallery_saved_if_current(target,published.st_dev,published.st_ino);
                    if (!self->_closeAfterSave)
                        [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[target]];
                    [self->_window close];
                    return;
                }
                if (self->_closeAfterSave) { [self->_window close]; return; }
                self->_status.stringValue = status == ToolCancel
                    ? adjustText(@"已取消，未保存副本。",@"Cancelled. No copy was saved.")
                    : adjustError(status ?: ToolSave);
                [self controls];
            });
        }
    });
}

- (void)save:(id)sender {
    if (!_ready || _saving || _panel || _sheetJob) return;
    [self retireComparison];
    [self showOutputStatus];
    RSStillFormat format = _ready.options.format;
    UTType *type = rsWebP(format) ? [UTType typeWithFilenameExtension:@"webp"] :
        format == RSStillJPEG ? UTTypeJPEG : UTTypePNG;
    if (!type) { _status.stringValue = adjustError(ToolWebP); return; }
    _panel = [NSSavePanel savePanel];
    _panel.title = adjustText(@"另存图片副本",@"Save Image Copy");
    _panel.allowedContentTypes = @[type];
    _panel.canCreateDirectories = YES;
    _panel.nameFieldStringValue = [@"EaClip-copy" stringByAppendingPathExtension:rsStillExtension(format)];
    _panel.delegate = self;
    [self controls];
    [_panel beginSheetModalForWindow:_window completionHandler:^(NSModalResponse response) {
        NSURL *url = self->_panel.URL;
        self->_panel = nil;
        if (response == NSModalResponseOK && url) [self publish:url];
        else [self controls];
    }];
}

- (void)cancel:(id)sender {
    if (!_saving) { [_window performClose:nil]; return; }
    [_job cancel];
    if (_job.cancelled) _status.stringValue = adjustText(@"正在取消…",@"Cancelling…");
    [self controls];
}

- (BOOL)windowShouldClose:(NSWindow *)sender {
    if (sender == _comparison) return YES;
    if (_panel || _sheetJob) return NO;
    if (!_saving) return YES;
    _closeAfterSave = YES;
    [self cancel:nil];
    return NO;
}

- (void)finish {
    if (!_finished) return;
    if (_sheetJob) {
        // A forcibly closed owner must not release the tools lock under a
        // running export. The normal close button is disabled during a sheet.
        _deferredFinish = YES;
        return;
    }
    [NSNotificationCenter.defaultCenter removeObserver:self name:RSUILanguageDidChange object:nil];
    [self retireComparison];
    [_delay invalidate];
    _delay = nil;
    [_job cancel];
    _job = nil;
    _source = nil;
    _ready = nil;
    _image.image = nil;
    dispatch_block_t done = _finished;
    _finished = nil;
    // A close while decoding must not release the shared busy flag until
    // that worker has relinquished its image and left the serial queue.
    dispatch_async(_queue, ^{ dispatch_async(dispatch_get_main_queue(),done); });
    if (adjustSession == self) adjustSession = nil;
}

- (void)windowWillClose:(NSNotification *)notification {
    if (_comparison && notification.object == _comparison) {
        _comparison.delegate = nil;
        rsRetireAdjustmentComparison(_comparison);
        _comparison = nil;
    } else if (notification.object == _window) {
        [self finish];
    }
}

- (void)load:(id)input {
    [self buildWindow];
    RSAdjustJob *job = [RSAdjustJob new];
    _job = job;
    ToolLimits limits = _limits;
    dispatch_async(_queue, ^{
        @autoreleasepool {
            uint64_t remaining = limits.pixels;
            CGImageRef image = NULL;
            int status = job.cancelled ? ToolCancel : rsToolLoadStill(input,limits,&remaining,&image);
            id pixels = CFBridgingRelease(image);
            dispatch_async(dispatch_get_main_queue(), ^{
                if (self->_job != job || job.cancelled) return;
                self->_job = nil;
                if (status || !pixels) {
                    self->_status.stringValue = adjustError(status ?: ToolInput);
                    return;
                }
                self->_source = pixels;
                self->_original = (ToolSize){(uint32_t)CGImageGetWidth((__bridge CGImageRef)pixels),
                                             (uint32_t)CGImageGetHeight((__bridge CGImageRef)pixels)};
                self->_sourceLabel.stringValue = [NSString stringWithFormat:
                    adjustText(@"输出预览    ·    原图 %u × %u px",@"Output preview    ·    Source %u × %u px"),
                    self->_original.width,self->_original.height];
                [self reset:nil];
            });
        }
    });
}

- (void)open:(id)input limits:(ToolLimits)limits completion:(dispatch_block_t)completion {
    _limits = limits;
    _finished = [completion copy];
    _queue = dispatch_queue_create("cc.alinko.eaclip.adjust",DISPATCH_QUEUE_SERIAL);
    if (input) { [self load:input]; return; }
    NSOpenPanel *picker = [NSOpenPanel openPanel];
    picker.title = adjustText(@"选择一张本地静态图片",@"Choose a local still image");
    picker.prompt = adjustText(@"调整图片",@"Adjust");
    picker.allowedContentTypes = @[UTTypeImage];
    picker.resolvesAliases = NO;
    picker.canChooseDirectories = NO;
    picker.allowsMultipleSelection = NO;
    [picker beginWithCompletionHandler:^(NSModalResponse response) {
        if (response != NSModalResponseOK) { [self finish]; return; }
        @try { [self load:adjustLocalURL(picker.URL) ? picker.URL : nil]; }
        @catch (NSException *exception) { [self finish]; }
    }];
}

#ifdef RUSTSHOT_SMOKE
#import "../../../scripts/macos_demo/adjust.h"

+ (int)checkComparison {
    // Hold the worker's reply until the simulated click is complete. The
    // fixture uses a private pasteboard and no visible picker or user file.
    RSAdjustmentWindow *owner = [self new];
    owner->_offscreen = YES;
    owner->_queue = dispatch_queue_create("cc.alinko.eaclip.adjust-fixture",DISPATCH_QUEUE_SERIAL);
    owner->_finished = ^{};
    ToolLimits limits = owner->_limits = (ToolLimits){1,32000000,65535};
    id original = CFBridgingRelease(adjustFixtureImage());
    if (!original) return 30;
    RSAdjustResult *png = [RSAdjustResult new], *jpeg = [RSAdjustResult new];
    RSAdjustResult *webp = [RSAdjustResult new];
    RSAdjustResult *barcode = [RSAdjustResult new];
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block dispatch_block_t reply = nil;
    __block BOOL worker = NO;
    owner->_handoff = ^(dispatch_block_t present) {
        worker = !NSThread.isMainThread;
        reply = [present copy];
        dispatch_semaphore_signal(done);
    };
    BOOL (^wait)(void) = ^BOOL{
        return !dispatch_semaphore_wait(done,dispatch_time(DISPATCH_TIME_NOW,10*NSEC_PER_SEC));
    };
    @try {
        __block BOOL valid = NO;
        dispatch_async(owner->_queue, ^{
            @autoreleasepool {
                @try {
                    CGImageRef input = (__bridge CGImageRef)original;
                    RSAdjustment a = {.size={24,40},.edits={.turns=1},.quality=90};
                    RSAdjustment b = {.size={1200,720},.format=RSStillJPEG,.quality=25};
                    if (!adjustCodeOutput(barcode,limits) ||
                        adjustRender(input,a,limits,[RSAdjustJob new],png) ||
                        adjustRender(input,b,limits,[RSAdjustJob new],jpeg)) return;
                    RSAdjustment c = a;
                    c.format = RSStillWebPLossy;
                    if (adjustRender(input,c,limits,[RSAdjustJob new],webp) ||
                        !adjustPixel(webp,0,0,0,255,255) || !adjustPixel(webp,2,0,0,0,0)) return;
                    // Both the low-quality JPEG matte and the rotated PNG
                    // must survive full decoding. Neither can use the thumbnail.
                    if (CGImageGetWidth((__bridge CGImageRef)jpeg.preview) > 1100) return;
                    RSAdjustResult *decoded = [RSAdjustResult new];
                    decoded.options = b;
                    decoded.preview = adjustComparedPixels(jpeg.data,b,limits,[RSAdjustJob new]);
                    if (!adjustPixel(decoded,3,255,255,255,255) ||
                        !adjustPixel(decoded,0,255,0,0,255)) return;
                    decoded.options = a;
                    decoded.preview = adjustComparedPixels(png.data,a,limits,[RSAdjustJob new]);
                    if (!adjustPixel(decoded,0,0,0,255,255) || !adjustPixel(decoded,2,0,0,0,0)) return;
                    RSAdjustJob *cancelled = [RSAdjustJob new];
                    [cancelled cancel];
                    if (adjustComparedPixels(png.data,a,limits,cancelled) ||
                        adjustComparedPixels(png.data,b,limits,[RSAdjustJob new])) return;
                    a.size = (ToolSize){40,24};
                    if (adjustComparedPixels(png.data,a,limits,[RSAdjustJob new])) return;
                    valid = YES;
                } @catch (NSException *exception) { valid = NO; }
                @finally { dispatch_semaphore_signal(done); }
            }
        });
        if (!wait() || !valid) return 31;
        [owner buildWindow];
        if (!owner->_image.clipsToBounds ||
            NSIntersectsRect(owner->_image.frame,owner->_sourceLabel.frame)) return 96;
        if (owner->_next.enabled || [owner outputMenu] ||
            NSIntersectsRect(owner->_next.frame,owner->_compare.frame) ||
            NSIntersectsRect(owner->_next.frame,owner->_cancel.frame) ||
            NSWidth(owner->_next.frame) < owner->_next.intrinsicContentSize.width) return 70;
        if (owner->_window.visible || owner->_compare.enabled || owner->_save.enabled ||
            ![owner->_compare.title isEqual:adjustText(@"前后对比",@"Compare")] ||
            NSIntersectsRect(owner->_compare.frame,owner->_save.frame) ||
            NSIntersectsRect(owner->_compare.frame,owner->_cancel.frame)) return 32;
        owner->_source = original;
        owner->_original = (ToolSize){80,48};
        if (owner->_format.numberOfItems != 4) return 61;
        [owner->_format selectItemAtIndex:RSStillWebP];
        [owner controls];
        if (owner->_sliders[3].enabled || !owner->_values[3].hidden) return 62;
        [owner->_format selectItemAtIndex:RSStillWebPLossy];
        [owner controls];
        if (!owner->_sliders[3].enabled || owner->_values[3].hidden) return 63;
        BOOL (^request)(RSAdjustResult *) = ^BOOL(RSAdjustResult *output) {
            owner->_ready = output;
            [owner controls];
            worker = NO;
            reply = nil;
            NSButton *button = owner->_compare;
            if (!button.enabled || ![button sendAction:button.action to:button.target] ||
                button.enabled || !owner->_comparisonJob || !wait()) return NO;
            return worker && reply != nil;
        };
        RSAdjustResult *bad = [RSAdjustResult new];
        bad.options = png.options;
        bad.preview = png.preview;
        bad.data = jpeg.data;
        if (!request(bad)) return 43;
        reply();
        if (owner->_comparison || !owner->_compare.enabled || !owner->_save.enabled ||
            ![owner->_status.stringValue containsString:adjustText(@"无法对比",@"Cannot compare")]) return 44;
        for (RSAdjustResult *output in @[png,webp,jpeg]) {
            NSData *bytes = output.data;
            if (!request(output)) return 33;
            reply();
            reply = nil;
            NSWindow *child = owner->_comparison;
            if (!child || !owner->_save.enabled || !owner->_compare.enabled ||
                owner->_ready != output || output.data != bytes ||
                ![owner->_status.stringValue hasPrefix:rsStillName(output.options.format)]) return 34;
            int code = rsCheckAdjustmentComparison(child,original,output.options.format,output.options.size);
            if (code) return code;
            if (output != jpeg) {
                [child close];
                if (!owner->_ready || !owner->_finished) return 35;
            } else {
                owner->_width.stringValue = @"0";
                [owner changed:nil];
                if (owner->_compare.enabled || owner->_ready) return 36;
            }
            if (owner->_comparison || rsCheckAdjustmentComparison(child,nil,RSStillPNG,(ToolSize){0})) return 37;
        }
        // Drive the actual menu commands, but replace sheet presentation
        // with hidden controls and hold the asynchronous completion.
        BOOL (^invoke)(RSAdjustResult *,RSOutputTool) = ^BOOL(RSAdjustResult *output, RSOutputTool tool) {
            owner->_ready = output;
            owner->_sheetReply = nil;
            [owner controls];
            worker = NO;
            reply = nil;
            NSMenu *menu = [owner outputMenu];
            NSMenuItem *item = [menu itemWithTag:tool];
            if (!owner->_next.enabled || menu.numberOfItems != 4 || !item || item.target != owner ||
                !output.menuToken || item.representedObject != output.menuToken ||
                ![NSApp sendAction:item.action to:item.target from:item] ||
                owner->_next.enabled || !owner->_comparisonJob || owner->_comparisonJob.tool != tool ||
                [owner outputMenu] || !wait()) return NO;
            return worker && reply != nil;
        };
        owner->_ready = png;
        [owner controls];
        NSMenu *oldMenu = [owner outputMenu];
        owner->_ready = jpeg;
        [owner continueItem:[oldMenu itemWithTag:RSOutputPDF]];
        if (owner->_comparisonJob || owner->_sheetJob) return 71;
        if (!invoke(bad,RSOutputSplit)) return 72;
        reply();
        if (owner->_sheetJob || owner->_ready != bad || !owner->_save.enabled || !owner->_next.enabled) return 73;
        if (!invoke(png,RSOutputPDF)) return 74;
        dispatch_block_t retired = reply;
        [owner changed:nil];
        if (!invoke(png,RSOutputMeasure)) return 75;
        retired();
        if (!owner->_comparisonJob || owner->_sheetJob) return 76;
        reply();
        NSWindow *measurement = owner->_comparison;
        if (!rsCheckAdjustmentMeasure(measurement,png.options.size)) return 77;
        if (!invoke(jpeg,RSOutputSplit) || owner->_comparison ||
            rsCheckAdjustmentComparison(measurement,nil,RSStillPNG,(ToolSize){0})) return 78;
        reply();
        if (!owner->_sheetReply || !owner->_sheetJob || owner->_save.enabled || owner->_next.enabled ||
            [owner windowShouldClose:owner->_window]) return 79;
        RSAdjustmentDone cancelled = owner->_sheetReply;
        [owner changed:nil];
        cancelled(ToolCancel);
        if (owner->_ready != jpeg || !owner->_save.enabled || !owner->_next.enabled) return 80;
        if (!invoke(webp,RSOutputPDF)) return 81;
        reply();
        cancelled(ToolOK);
        if (!owner->_sheetReply || !owner->_sheetJob || owner->_next.enabled) return 82;
        owner->_sheetReply(ToolSave);
        if (owner->_sheetJob || owner->_ready != webp || !owner->_save.enabled || !owner->_next.enabled) return 83;
        owner->_testBoard = [NSPasteboard pasteboardWithUniqueName];
        if (!owner->_testBoard) return 84;
        NSInteger version = owner->_testBoard.changeCount;
        if (!invoke(barcode,RSOutputCodes)) return 85;
        reply();
        NSScrollView *scroll = (NSScrollView *)owner->_testReview.accessoryView;
        NSTextView *codes = (NSTextView *)scroll.documentView;
        if (!owner->_sheetReply || ![codes isKindOfClass:NSTextView.class] ||
            ![codes.string isEqual:@"AB12"] || codes.editable || codes.automaticLinkDetectionEnabled ||
            owner->_testBoard.changeCount != version) return 86;
        RSAdjustmentDone dismiss = owner->_sheetReply;
        dismiss(ToolCancel);
        dismiss(ToolOK);
        if (owner->_testBoard.changeCount != version || owner->_ready != barcode || !owner->_save.enabled) return 87;
        if (!invoke(barcode,RSOutputCodes)) return 88;
        reply();
        if (!owner->_sheetReply) return 89;
        owner->_sheetReply(ToolOK);
        if (![[owner->_testBoard stringForType:NSPasteboardTypeString] isEqual:@"AB12"] ||
            owner->_ready != barcode || !owner->_next.enabled) return 90;
        // The exact same ready object can be selected again. The old job
        // cannot claim the new action even if its inputs compare equal.
        if (!request(png)) return 38;
        dispatch_block_t late = reply;
        [owner changed:nil];
        if (!request(png)) return 39;
        late();
        if (owner->_comparison || !owner->_comparisonJob) return 40;
        [owner finish];
        reply();
        if (owner->_source || owner->_ready || owner->_comparison || owner->_comparisonJob) return 41;
        return 0;
    } @finally {
        [owner->_testBoard releaseGlobally];
        owner->_sheetJob = nil;
        [owner finish];
        owner->_window.delegate = nil;
        [owner->_window close];
    }
}
#endif
@end

#ifdef RUSTSHOT_SMOKE
int rsAdjustmentDemo(id source) {
    return [RSAdjustmentWindow recordAdjustment:source];
}

int rsAdjustmentComparisonSmoke(void) {
    if (!NSThread.isMainThread || !NSApp) return 42;
    int status = [RSAdjustmentWindow checkComparison];
    if (!status) puts("Image adjustments compared the original with the encoded PNG or JPEG and retired stale previews.");
    if (!status) puts("WebP adjustment previews and comparisons used the encoded bytes.");
    if (!status) puts("Adjusted outputs continued to split, color and measure, barcode review and PDF without losing the draft.");
    return status;
}
#endif

void rsOpenAdjustment(id input, ToolLimits limits, dispatch_block_t finished) {
    RSAdjustmentWindow *session = [RSAdjustmentWindow new];
    [session open:input limits:limits completion:finished];
    adjustSession = session;
}

// Synthetic pixels only. The fixture never opens a window, consults a screen,
// requests permissions, reads the general pasteboard or updates the gallery.
int rsSingleSharpenFixture(CGImageRef input, ToolSize size, RSImageEdits edits, uint16_t amount, id __strong *preview,
                           NSData *__strong *encoded) {
    ToolLimits limits = {1,32000000,65535};
    RSAdjustment p = {.size=size,.edits=edits,.quality=90,.sharpen=amount};
    RSAdjustResult *result = [RSAdjustResult new];
    int code = adjustRender(input,p,limits,[RSAdjustJob new],result);
    if (!code) {
        *preview = result.preview;
        *encoded = result.data;
    }
    return code;
}

static CGImageRef adjustFixtureImage(void) {
    CGContextRef surface = newBitmap((ToolSize){80,48});
    if (!surface) return NULL;
    uint8_t *base = CGBitmapContextGetData(surface);
    const uint8_t colors[][4] = {{255,0,0,255},{0,255,0,255},{0,0,255,255},{0,0,0,0}};
    for (size_t y=0; y<48; ++y) {
        for (size_t x=0; x<80; ++x) {
            unsigned quadrant = (y>=24 ? 2 : 0) + (x>=40);
            memcpy(base+y*CGBitmapContextGetBytesPerRow(surface)+4*x,colors[quadrant],4);
        }
    }
    CGImageRef image = CGBitmapContextCreateImage(surface);
    CGContextRelease(surface);
    return image;
}

static BOOL adjustPixel(RSAdjustResult *result, unsigned quadrant, int red, int green, int blue, int alpha) {
    CGImageRef frame = (__bridge CGImageRef)result.preview;
    if (!frame) return NO;
    size_t x = CGImageGetWidth(frame)*(quadrant & 1 ? 3 : 1)/4;
    size_t y = CGImageGetHeight(frame)*(quadrant & 2 ? 3 : 1)/4;
    CGImageRef sample = CGImageCreateWithImageInRect(frame,CGRectMake(x,y,1,1));
    if (!sample) return NO;
    CGContextRef surface = newBitmap((ToolSize){1,1});
    if (!surface) { CGImageRelease(sample); return NO; }
    CGContextSetBlendMode(surface,kCGBlendModeCopy);
    CGContextDrawImage(surface,CGRectMake(0,0,1,1),sample);
    CGImageRelease(sample);
    uint8_t *pixel = CGBitmapContextGetData(surface);
    int tolerance = rsHasQuality(result.options.format) ? 20 : 5;
    BOOL match = abs(pixel[0]-red) <= tolerance && abs(pixel[1]-green) <= tolerance &&
                 abs(pixel[2]-blue) <= tolerance && abs(pixel[3]-alpha) <= 1;
    CGContextRelease(surface);
    return match;
}

static int adjustFixtureSave(RSAdjustResult *png, RSAdjustResult *jpeg, ToolLimits limits) {
    char path[] = "/private/tmp/eaclip-adjust-XXXXXX";
    if (!mkdtemp(path)) return 20;
    NSString *root = [NSString stringWithUTF8String:path];
    int dir = gLocal(root,YES);
    @try {
        if (dir < 0) return 21;
        NSURL *folder = [NSURL fileURLWithPath:root isDirectory:YES];
        NSURL *file = [folder URLByAppendingPathComponent:@"copy.png"];
        NSURL *photo = [folder URLByAppendingPathComponent:@"copy.jpg"];
        struct stat expected, published;
        if (adjustTarget(file,RSStillPNG,&expected) || adjustSave(png,file,expected,[RSAdjustJob new],&published) ||
            !currentToolPath(file,NO,&published) ||
            ![[NSData dataWithContentsOfURL:file] isEqualToData:png.data]) return 22;
        uint64_t remaining = limits.pixels;
        CGImageRef read = NULL;
        int decoded = rsToolLoadStill(file,limits,&remaining,&read);
        if (read) CGImageRelease(read);
        if (decoded || remaining != limits.pixels - 80*48) return 23;
        RSAdjustJob *cancelled = [RSAdjustJob new];
        [cancelled cancel];
        if (adjustSave(jpeg,photo,expected,cancelled,&published) != ToolCancel ||
            adjustTarget(photo,RSStillJPEG,&expected)) return 24;
        if (adjustSave(jpeg,photo,expected,[RSAdjustJob new],&published) ||
            ![[NSData dataWithContentsOfURL:photo] isEqualToData:jpeg.data]) return 25;
        if (renameat(dir,"copy.png",dir,"previous.png") ||
            ![jpeg.data writeToURL:file options:NSDataWritingWithoutOverwriting error:NULL] ||
            adjustSave(png,file,expected,[RSAdjustJob new],&published) != ToolExists ||
            ![[NSData dataWithContentsOfURL:file] isEqualToData:jpeg.data]) return 26;
        if (mkdirat(dir,"out",0700)) return 27;
        NSURL *nested = [[folder URLByAppendingPathComponent:@"out" isDirectory:YES]
            URLByAppendingPathComponent:@"try.png"];
        if (adjustTarget(nested,RSStillPNG,&expected) || renameat(dir,"out",dir,"moved") ||
            mkdirat(dir,"out",0700) || adjustSave(png,nested,expected,[RSAdjustJob new],&published) != ToolSave ||
            unlinkat(dir,"out",AT_REMOVEDIR) || unlinkat(dir,"moved",AT_REMOVEDIR)) return 28;
        NSArray *contents = [NSFileManager.defaultManager contentsOfDirectoryAtPath:root error:NULL];
        return contents.count == 3 ? 0 : 29;
    } @finally {
        if (dir >= 0) {
            unlinkat(dir,"out",AT_REMOVEDIR);
            unlinkat(dir,"moved",AT_REMOVEDIR);
            unlinkat(dir,"copy.jpg",0);
            unlinkat(dir,"copy.png",0);
            unlinkat(dir,"previous.png",0);
            close(dir);
        }
        rmdir(path);
    }
}

int rustshot_image_adjust_webp_fixture(ToolLimits limits) {
    @autoreleasepool {
        char root[] = "/private/tmp/eaclip-webp-adjust-XXXXXX";
        if (!mkdtemp(root)) return 1;
        CGImageRef input = adjustFixtureImage();
        NSURL *dir = [NSURL fileURLWithFileSystemRepresentation:root isDirectory:YES relativeToURL:nil];
        NSURL *target = [dir URLByAppendingPathComponent:@"result.webp"];
        @try {
            if (!input) return 2;
            RSAdjustment p = {.size={80,48},.format=RSStillWebP,.quality=90};
            RSAdjustResult *exact = [RSAdjustResult new], *photo = [RSAdjustResult new];
            if (adjustRender(input,p,limits,[RSAdjustJob new],exact) ||
                !adjustPixel(exact,0,255,0,0,255) || !adjustPixel(exact,2,0,0,255,255) ||
                !adjustPixel(exact,3,0,0,0,0) || !adjustComparedPixels(exact.data,p,limits,[RSAdjustJob new]))
                return 3;
            p.format = RSStillWebPLossy;
            if (adjustRender(input,p,limits,[RSAdjustJob new],photo) ||
                [photo.data isEqual:exact.data] || !adjustPixel(photo,0,255,0,0,255) ||
                !adjustPixel(photo,3,0,0,0,0)) return 4;
            RSAdjustJob *stop = [RSAdjustJob new];
            [stop cancel];
            struct stat parent, published;
            NSURL *wrong = [dir URLByAppendingPathComponent:@"result.jpg"];
            if (adjustTarget(wrong,RSStillWebP,&parent) != ToolSave ||
                adjustTarget(target,RSStillJPEG,&parent) != ToolSave ||
                adjustTarget(target,RSStillWebP,&parent)) return 5;
            if (adjustSave(exact,target,parent,stop,&published) != ToolCancel ||
                adjustSave(exact,target,parent,[RSAdjustJob new],&published) ||
                !currentToolPath(target,NO,&published) ||
                adjustSave(photo,target,parent,[RSAdjustJob new],&published) != ToolExists ||
                ![[NSData dataWithContentsOfURL:target] isEqual:exact.data]) return 6;
            p.size = (ToolSize){16384,1};
            if (adjustRender(input,p,limits,[RSAdjustJob new],[RSAdjustResult new]) != ToolWebP) return 7;
            return 0;
        } @catch (NSException *error) { return 8; }
        @finally {
            if (input) CGImageRelease(input);
            unlink(target.fileSystemRepresentation);
            rmdir(root);
        }
    }
}

int rustshot_image_adjust_fixture(ToolLimits limits) {
    @autoreleasepool {
        CGImageRef input = adjustFixtureImage();
        if (!input) return 1;
        @try {
            RSAdjustment p = {.size={80,48},.quality=90};
            RSAdjustResult *png = [RSAdjustResult new];
            if (adjustRender(input,p,limits,[RSAdjustJob new],png) ||
                !adjustPixel(png,0,255,0,0,255) || !adjustPixel(png,3,0,0,0,0)) return 2;
            CGImageRef read = NULL;
            uint64_t available = limits.pixels*2;
            int status = rustshot_decode_still(png.data,&available,&read);
            if (read) CGImageRelease(read);
            if (status || available != limits.pixels*2 - 80*48) return 3;
            available = 80*48 - 1;
            if (rustshot_decode_still(png.data,&available,&read) != ToolSizeError ||
                read || available != 80*48-1) return 4;
            if (adjustLinked(25,80,48) != 15 || adjustLinked(1,80,1) != 1) return 5;
            p.edits.turns = 1;
            p.size = rsOrientedSize((ToolSize){40,24},p.edits.turns);
            RSAdjustResult *edit = [RSAdjustResult new];
            if (p.size.width != 24 || p.size.height != 40 ||
                adjustRender(input,p,limits,[RSAdjustJob new],edit) ||
                !adjustPixel(edit,0,0,0,255,255) || !adjustPixel(edit,1,255,0,0,255) ||
                !adjustPixel(edit,2,0,0,0,0)) return 6;
            p.edits.mirrorX = YES;
            if (adjustRender(input,p,limits,[RSAdjustJob new],edit) ||
                !adjustPixel(edit,0,255,0,0,255)) return 7;
            p.edits.mirrorY = YES;
            if (adjustRender(input,p,limits,[RSAdjustJob new],edit) ||
                !adjustPixel(edit,0,0,255,0,255)) return 8;
            p = png.options;
            p.edits.brightness = 20;
            p.edits.contrast = -50;
            p.edits.saturation = -100;
            if (adjustRender(input,p,limits,[RSAdjustJob new],edit) ||
                !adjustPixel(edit,0,142,142,142,255) || !adjustPixel(edit,3,0,0,0,0)) return 9;
            p = png.options;
            p.format = RSStillJPEG;
            RSAdjustResult *jpeg = [RSAdjustResult new];
            if (adjustRender(input,p,limits,[RSAdjustJob new],jpeg) ||
                !adjustPixel(jpeg,0,255,0,0,255) || !adjustPixel(jpeg,3,255,255,255,255)) return 10;
            p.quality = 25;
            if (adjustRender(input,p,limits,[RSAdjustJob new],edit) ||
                [edit.data isEqualToData:jpeg.data]) return 11;
            RSAdjustJob *stop = [RSAdjustJob new];
            [stop cancel];
            if (adjustRender(input,p,limits,stop,edit) != ToolCancel) return 12;
            p.size = (ToolSize){8192,8192};
            if (adjustRender(input,p,limits,[RSAdjustJob new],edit) != ToolSizeError) return 13;
            p.size = (ToolSize){65536,1};
            if (adjustValid(p,limits)) return 14;
            return adjustFixtureSave(png,jpeg,limits);
        } @catch (NSException *error) { return 30; }
        @finally { CGImageRelease(input); }
    }
}
