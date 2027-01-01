// Split one managed snapshot or export an ordered batch. Only the new
// directory becomes visible. Never reopen source files or use a pasteboard.
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import "macos_language.h"
#import "macos_image_adjust.h"
#import "macos_watermark.h"
#include <dirent.h>
#include <errno.h>
#include <limits.h>
#include <math.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { RSMaxPieces = 128, RSBatchPixelLimit = 256000000 };
enum { BatchFixed1024 = 5, BatchFixed1920, BatchCustom };
extern ToolSize rustshot_batch_exact_size(const char *,const char *,size_t);
typedef struct { uint32_t x, y, width, height, row, column; } RSCell;
typedef size_t (*RSPlanner)(uint32_t, uint32_t, uint32_t, const char *, const char *, RSCell *, size_t);
extern size_t rustshot_adjust_split_plan(uint32_t,uint32_t,uint32_t,const char *,const char *,
                                         RSCell *,size_t);
typedef struct { const uint8_t *bytes; size_t len; } RSBatchPart;
typedef struct {
    RSStillFormat format;
    double quality;
    uint32_t longest;
    BOOL exact;
    ToolSize target; // Final axes after EXIF correction, rotation and flips.
    uint16_t sharpen;
    RSImageEdits edits;
    uint64_t splitBytes; // A subimage retains the whole split source.
} RSBatchOptions;

static BOOL batchHasEdits(RSImageEdits e) {
    return e.turns || e.mirrorX || e.mirrorY || e.grayscale || e.invert ||
           e.brightness || e.contrast || e.saturation;
}

static NSString *batchText(NSString *zh, NSString *en) {
    return rsUIIsChinese() ? zh : en;
}

static bool batchCancelled(void *job) {
    return atomic_load((atomic_int *)job) != 0;
}

static ToolSize batchOutputSize(size_t w, size_t h, RSBatchOptions options) {
    if (options.exact) return options.target;
    double scale = options.longest ? MIN(1., (double)options.longest / MAX(w,h)) : 1.;
    ToolSize scaled = {MAX(1,lround(w*scale)),MAX(1,lround(h*scale))};
    return rsOrientedSize(scaled,options.edits.turns);
}

static ToolSize batchSize(CGImageRef source, RSBatchOptions options) {
    return batchOutputSize(CGImageGetWidth(source),CGImageGetHeight(source),options);
}

// Recheck both the picker plan and the actual render before any allocation.
// Only exact sizes can enlarge an image, so input accounting alone is insufficient.
static int batchCheckSize(RSBatchOptions options, ToolSize size, uint64_t allowance) {
    uint64_t pixels = (uint64_t)size.width*size.height;
    if ((options.exact && options.longest) || !pixels || size.width > 65535 || size.height > 65535 ||
        pixels > 32000000 || pixels > allowance) return ToolSizeError;
    if (rsWebP(options.format) && !rsWebPSizeOK(options.format,size)) return ToolWebP;
    return ToolOK;
}

static NSString *batchSizeHint(int status) {
    return status == ToolWebP ?
        batchText(@"WebP 单边最多 16383 像素，无损最多 16384 像素。",
                  @"WebP limit per side is 16,383 px or 16,384 px for lossless.") :
        batchText(@"宽高请输入 1 至 65535 的整数。单张最多 3200 万像素，整批最多 2.56 亿。",
                  @"Use 1–65,535 px per side, up to 32 MP each and 256 MP total.");
}

// Metadata only, once per batch on the serial worker. Match ImageIO's EXIF
// transform before applying user rotation. Decoding still verifies each item.
static int batchDimensions(NSArray<NSData *> *images, atomic_int *cancel, NSData *__strong *out) {
    if (images.count < 2 || images.count > RSMaxPieces) return ToolInput;
    uint64_t remaining = RSBatchPixelLimit;
    ToolSize sizes[RSMaxPieces];
    size_t i = 0;
    for (NSData *bytes in images) @autoreleasepool {
        if (atomic_load(cancel)) return ToolCancel;
        CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)bytes,NULL);
        if (!src) return ToolInput;
        @try {
            if (CGImageSourceGetCount(src) != 1) return ToolInput;
            NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src,0,NULL));
            uint64_t w = [props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedLongLongValue];
            uint64_t h = [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedLongLongValue];
            if (!w || !h || w > 65535 || h > 65535 || w*h > 32000000 || w*h > remaining)
                return ToolSizeError;
            remaining -= w*h;
            NSInteger exif = [props[(__bridge NSString *)kCGImagePropertyOrientation] integerValue];
            sizes[i++] = rsOrientedSize((ToolSize){(uint32_t)w,(uint32_t)h},exif >= 5 && exif <= 8);
        } @finally { CFRelease(src); }
    }
    *out = [NSData dataWithBytes:sizes length:i*sizeof(ToolSize)];
    return ToolOK;
}

// Match save_options::SaveMoment. Freeze the local clock for the picker,
// watermark sheet and every item in the final background export.
typedef struct {
    uint16_t year;
    uint8_t month, day, hour, minute, second;
    uint16_t millisecond;
} RSBatchMoment;
extern bool rustshot_batch_filename(const uint8_t *, size_t, const uint8_t *, size_t,
    RSBatchMoment, uint32_t, uint32_t, uint32_t, size_t, uint8_t *, size_t);

static RSBatchMoment batchMoment(void) {
    NSCalendar *calendar = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
    NSDateComponents *c = [calendar components:NSCalendarUnitYear | NSCalendarUnitMonth |
        NSCalendarUnitDay | NSCalendarUnitHour | NSCalendarUnitMinute | NSCalendarUnitSecond |
        NSCalendarUnitNanosecond fromDate:NSDate.date];
    return (RSBatchMoment){c.year,c.month,c.day,c.hour,c.minute,c.second,c.nanosecond/1000000};
}

enum { BatchNumbers, BatchTemplate, BatchSource };
@interface RSBatchNaming : NSObject
@property(nonatomic) NSInteger mode;
@property(nonatomic) RSBatchMoment moment;
@property(nonatomic,copy) NSString *rule;
@property(nonatomic,copy) NSArray<NSString *> *leaves, *preview;
@property(nonatomic,copy) NSData *outputSizes;
@end
@implementation RSBatchNaming
@end

static BOOL batchSafeName(NSString *name) {
    return name.length && ![name hasPrefix:@"."] && [name isEqualToString:name.lastPathComponent] &&
        [name rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"/\\:"]].location == NSNotFound &&
        gPathOK([@"/" stringByAppendingString:name]) && name.fileSystemRepresentation &&
        strlen(name.fileSystemRepresentation) <= NAME_MAX;
}

static NSString *batchName(RSBatchNaming *rules, RSStillFormat format, ToolSize size, size_t index, NSString **failure) {
    if (format > RSStillWebPLossy) return nil;
    if (rules.mode == BatchNumbers)
        return [NSString stringWithFormat:@"%03zu.%@",index+1,rsStillExtension(format)];
    if (failure) *failure = batchText(@"请检查命名规则和长度。",@"Check the naming rule and its length.");
    if (rules.rule.length > 1024) return nil;
    NSData *rule = [rules.rule dataUsingEncoding:NSUTF8StringEncoding];
    NSData *source = nil;
    if (rules.mode == BatchSource) {
        if (index >= rules.leaves.count) return nil;
        source = [rules.leaves[index] dataUsingEncoding:NSUTF8StringEncoding];
        if (!source.length) return nil;
    } else if (rules.mode != BatchTemplate) return nil;
    uint8_t output[1024] = {0};
    if (!rule) return nil;
    bool ok = rustshot_batch_filename(rule.bytes,rule.length,source.bytes,source.length,rules.moment,
        format,size.width,size.height,index+1,output,sizeof output);
    NSString *result = [NSString stringWithUTF8String:(const char *)output];
    if (!ok) {
        if (failure && result.length) *failure = result;
        return nil;
    }
    if (!batchSafeName(result)) {
        if (failure) *failure = batchText(@"请使用较短的普通文件名，避开云盘名称。",
            @"Use a shorter local file name and avoid cloud folder names.");
        return nil;
    }
    return result;
}

// The UI replaces the whole plan on edits. No mutable controls are read by
// the background writer. Names are recomputed against decoded output sizes.
static RSBatchNaming *batchNames(NSData *sizes, RSBatchOptions options, NSInteger mode, NSString *rule,
                                NSArray<NSString *> *leaves, RSBatchMoment moment, NSString **failure) {
    size_t count = sizes.length / sizeof(ToolSize);
    if (count < 2 || count > RSMaxPieces || sizes.length != count*sizeof(ToolSize) ||
        (mode == BatchSource && leaves.count != count)) return nil;
    RSBatchNaming *rules = [RSBatchNaming new];
    rules.mode = mode;
    rules.rule = rule;
    rules.leaves = mode == BatchSource ? leaves : nil;
    rules.moment = moment;
    NSMutableArray<NSString *> *names = [NSMutableArray arrayWithCapacity:count];
    ToolSize outputs[RSMaxPieces];
    uint64_t remaining = RSBatchPixelLimit;
    for (size_t i=0; i<count; ++i) {
        ToolSize source;
        [sizes getBytes:&source range:NSMakeRange(i*sizeof(source),sizeof(source))];
        if (!source.width || !source.height) return nil;
        ToolSize output = batchOutputSize(source.width,source.height,options);
        int status = batchCheckSize(options,output,remaining);
        if (status) {
            if (failure) *failure = batchSizeHint(status);
            return nil;
        }
        outputs[i] = output;
        remaining -= (uint64_t)output.width*output.height;
        NSString *problem = nil;
        NSString *name = batchName(rules,options.format,output,i,&problem);
        if (!name) {
            if (failure && problem) *failure = [NSString stringWithFormat:@"%zu · %@",i+1,problem];
            return nil;
        }
        [names addObject:name];
    }
    rules.outputSizes = [NSData dataWithBytes:outputs length:count*sizeof(ToolSize)];
    rules.preview = names;
    return rules;
}

// The preview and final output both use a top-left origin and the final
// scaled pixel dimensions. A preprocessed frame already has any JPEG matte.
static void batchDraw(CGContextRef ctx, CGImageRef source, ToolSize size, BOOL jpeg, RSWatermark *mark) {
    CGRect box = CGRectMake(0,0,size.width,size.height);
    CGContextSaveGState(ctx);
    if (jpeg) {
        CGContextSetRGBFillColor(ctx,1,1,1,1);
        CGContextFillRect(ctx,box);
    } else CGContextClearRect(ctx,box);
    CGContextSetInterpolationQuality(ctx,kCGInterpolationHigh);
    CGContextTranslateCTM(ctx,0,size.height);
    CGContextScaleCTM(ctx,1,-1);
    CGContextDrawImage(ctx,box,source);
    CGContextRestoreGState(ctx);
    rswDraw(ctx,box,mark);
}

// A single full-size render path feeds the accessory preview, watermark
// editor and export. Never sharpen the watermark or a downscaled thumbnail.
static int batchRender(CGImageRef source, RSBatchOptions options, RSWatermark *mark,
                       atomic_int *cancel, CGImageRef *out, NSMutableData *webp) {
    if (atomic_load(cancel)) return ToolCancel;
    if (options.format > RSStillWebPLossy || !isfinite(options.quality) ||
        options.quality < 0 || options.quality > 1 || !rsEditsValid(options.edits) ||
        options.sharpen > 200 || (!out && !webp)) return ToolSizeError;
    BOOL apply = batchHasEdits(options.edits) || options.sharpen;
    BOOL jpeg = options.format == RSStillJPEG;
    ToolSize size = batchSize(source,options);
    int check = batchCheckSize(options,size,RSBatchPixelLimit);
    if (check) return check;
    if (!webp && !jpeg && !apply && !mark && CGImageGetWidth(source) == size.width &&
        CGImageGetHeight(source) == size.height) {
        *out = CGImageRetain(source);
        return ToolOK;
    }
    CGContextRef context = newBitmap(size);
    if (!context) return ToolSizeError;
    @try {
        if (apply) {
            int status = rsRenderAdjusted(context,source,options.edits,options.sharpen,
                                          jpeg,cancel,batchCancelled);
            if (status) return status;
        }
        CGContextTranslateCTM(context,0,size.height);
        CGContextScaleCTM(context,1,-1);
        // Preserve the existing plain split and resize path. The mark lives in
        // final image coordinates and is never mirrored, recolored or sharpened.
        if (!apply) batchDraw(context,source,size,jpeg,nil);
        if (atomic_load(cancel)) return ToolCancel;
        rswDraw(context,CGRectMake(0,0,size.width,size.height),mark);
        // WebP consumes the final bitmap directly. Never borrow a source
        // provider: a crop may have a different stride or retain other cells.
        if (webp) return rsEncodeWebP(context,MAX(options.splitBytes,rsImageBytes(source)),options.format,
                                     (int)MAX(1,lround(options.quality*100)),cancel,batchCancelled,webp);
        *out = CGBitmapContextCreateImage(context);
        return *out ? ToolOK : ToolSizeError;
    } @finally { CGContextRelease(context); }
}

static int batchFrame(CGImageRef source, RSBatchOptions options, RSWatermark *mark,
                      atomic_int *cancel, CGImageRef *out) {
    return batchRender(source,options,mark,cancel,out,nil);
}

static int batchEncode(CGImageRef source, RSBatchOptions options, RSWatermark *mark,
                       atomic_int *cancel, NSData *__strong *output) {
    CGImageRef converted = NULL;
    CGImageDestinationRef dst = NULL;
    @try {
        NSMutableData *data = [NSMutableData data];
        if (rsWebP(options.format)) {
            int status = batchRender(source,options,mark,cancel,NULL,data);
            if (status || atomic_load(cancel)) return status ?: ToolCancel;
            *output = data;
            return ToolOK;
        }
        int status = batchFrame(source,options,mark,cancel,&converted);
        if (status || atomic_load(cancel)) return status ?: ToolCancel;
        dst = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)data,
            options.format == RSStillJPEG ? CFSTR("public.jpeg") : CFSTR("public.png"),1,NULL);
        if (!dst) return ToolSave;
        NSDictionary *props = options.format == RSStillJPEG ?
            @{(__bridge NSString *)kCGImageDestinationLossyCompressionQuality:@(options.quality)} : @{};
        CGImageDestinationAddImage(dst,converted,(__bridge CFDictionaryRef)props);
        if (!CGImageDestinationFinalize(dst) || !data.length) return ToolSave;
        if (atomic_load(cancel)) return ToolCancel;
        *output = data;
        return ToolOK;
    } @finally {
        if (dst) CFRelease(dst);
        if (converted) CGImageRelease(converted);
    }
}

static int batchFirstPreview(NSData *bytes, RSBatchOptions options, atomic_int *cancel,
                             id __strong *thumbnail, ToolSize *size) {
    if (atomic_load(cancel)) return ToolCancel;
    uint64_t remaining = 32000000;
    CGImageRef input = NULL;
    NSData *encoded = nil;
    @try {
        int code = rustshot_decode_still(bytes,&remaining,&input);
        if (code) return code;
        *size = batchSize(input,options);
        code = batchEncode(input,options,nil,cancel,&encoded);
        if (code) return code;
    } @finally { if (input) CGImageRelease(input); }
    if (atomic_load(cancel)) return ToolCancel;
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)encoded,NULL);
    if (!source) return ToolSave;
    @try {
        NSDictionary *props = @{
            (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways:@YES,
            (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize:@(MIN(512,MAX(size->width,size->height))),
            (__bridge NSString *)kCGImageSourceShouldCacheImmediately:@YES
        };
        *thumbnail = CFBridgingRelease(CGImageSourceCreateThumbnailAtIndex(source,0,(__bridge CFDictionaryRef)props));
        return *thumbnail && CGImageSourceGetStatus(source) == kCGImageStatusComplete ? ToolOK : ToolSave;
    } @finally { CFRelease(source); }
}

enum { BatchWorking, BatchCancelled, BatchPublishing };
static bool batchClaim(atomic_int *state, int claim) {
    int expected = BatchWorking;
    return atomic_compare_exchange_strong(state,&expected,claim);
}

static BOOL batchFile(int dir, NSString *name, NSData *data, struct stat *identity, atomic_int *cancel) {
    int fd = openat(dir,name.fileSystemRepresentation,O_CREAT|O_EXCL|O_WRONLY|O_CLOEXEC|O_NOFOLLOW,0600);
    if (fd < 0) return NO;
    BOOL ok = fstat(fd,identity) == 0;
    const uint8_t *bytes = data.bytes;
    size_t offset = 0;
    while (ok && offset < data.length && !atomic_load(cancel)) {
        ssize_t n = write(fd,bytes+offset,MIN(data.length-offset,1024*1024));
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        offset += n;
    }
    ok = ok && offset == data.length && !fstat(fd,identity) && identity->st_size == (off_t)offset;
    return close(fd) == 0 && ok;
}

static BOOL batchMatches(int dir, NSString *name, const struct stat *expected, BOOL checkSize) {
    struct stat actual;
    return expected->st_ino && !fstatat(dir,name.fileSystemRepresentation,&actual,AT_SYMLINK_NOFOLLOW) &&
        actual.st_dev == expected->st_dev && actual.st_ino == expected->st_ino &&
        (!checkSize || (actual.st_size == expected->st_size && actual.st_nlink == 1 &&
         actual.st_mtimespec.tv_sec == expected->st_mtimespec.tv_sec &&
         actual.st_mtimespec.tv_nsec == expected->st_mtimespec.tv_nsec &&
         S_ISREG(actual.st_mode) && gResident(&actual)));
}

// A foreign entry in the working directory must never be included in a
// successful batch or removed as part of our own cancellation cleanup.
static BOOL batchCountMatches(int work, size_t expected) {
    int copy = dup(work);
    if (copy < 0) return NO;
    DIR *dir = fdopendir(copy);
    if (!dir) { close(copy); return NO; }
    size_t count = 0;
    struct dirent *entry;
    errno = 0;
    while ((entry = readdir(dir))) {
        if (strcmp(entry->d_name,".") && strcmp(entry->d_name,"..") && ++count > expected) break;
    }
    BOOL ok = !errno && count == expected;
    closedir(dir);
    return ok;
}

// A split holds one oriented source. A batch decodes sequentially, including
// validation of the last item, before the exclusive directory rename.
static int batchExportTo(NSArray<NSData *> *images, CGImageRef split, NSData *plan, RSBatchOptions options,
                         NSURL *destination, atomic_int *cancel, struct stat *publishedFolder,
                         NSURL *__strong *recovery, RSWatermark *mark, const struct stat *expectedParent,
                         RSBatchNaming *rules, void (^didWrite)(size_t)) {
    BOOL slicing = split != NULL;
    options.splitBytes = slicing ? rsImageBytes(split) : 0;
    size_t count = slicing ? plan.length / sizeof(RSCell) : images.count;
    if (count < 2 || count > RSMaxPieces || (slicing && count*sizeof(RSCell) != plan.length) ||
        !isfinite(options.quality) || options.quality < 0 || options.quality > 1 || options.sharpen > 200 ||
        options.format > RSStillWebPLossy || !rsEditsValid(options.edits) ||
        (slicing && (options.exact || batchHasEdits(options.edits))) ||
        !destination.isFileURL || !gPathOK(destination.path)) return ToolInput;
    if (atomic_load(cancel)) return ToolCancel;
    if (options.exact) {
        int check = batchCheckSize(options,options.target,RSBatchPixelLimit/count);
        if (check) return check;
    }
    if (rules) {
        if (slicing || rules.preview.count != count || rules.outputSizes.length != count*sizeof(ToolSize))
            return ToolInput;
        NSMutableSet<NSString *> *seen = [NSMutableSet setWithCapacity:count];
        for (NSString *name in rules.preview) {
            if (!batchSafeName(name)) return ToolInput;
            NSString *key = name.precomposedStringWithCanonicalMapping.lowercaseString;
            if ([seen containsObject:key]) return ToolExists;
            [seen addObject:key];
        }
    }
    NSString *leaf = destination.lastPathComponent;
    NSURL *parent = destination.URLByDeletingLastPathComponent;
    NSString *stage = [@".eaclip-batch-" stringByAppendingString:NSUUID.UUID.UUIDString];
    NSMutableArray<NSString *> *names = [NSMutableArray arrayWithCapacity:count];
    struct stat root = {0}, folder = {0}, records[RSMaxPieces] = {0};
    BOOL published = NO, created = NO;
    int dir = gLocal(parent.path,YES);
    if (dir < 0) return ToolSave;
    int work = -1;
    @try {
        if (fstat(dir,&root) || (expectedParent && (root.st_dev != expectedParent->st_dev ||
            root.st_ino != expectedParent->st_ino)) || mkdirat(dir,stage.fileSystemRepresentation,0700)) return ToolSave;
        created = YES;
        work = gChild(dir,stage.fileSystemRepresentation,YES);
        if (work < 0 || fstat(work,&folder)) return ToolSave;
        uint64_t remaining = RSBatchPixelLimit, outputLeft = RSBatchPixelLimit, space = 512ULL * 1024 * 1024;
        for (size_t i=0; i<count; ++i) {
            @autoreleasepool {
                if (atomic_load(cancel)) return ToolCancel;
                CGImageRef image = NULL;
                @try {
                    NSString *name;
                    if (slicing) {
                        RSCell cell;
                        [plan getBytes:&cell range:NSMakeRange(i*sizeof(cell),sizeof(cell))];
                        if (!cell.width || !cell.height || (uint64_t)cell.x+cell.width > CGImageGetWidth(split) ||
                            (uint64_t)cell.y+cell.height > CGImageGetHeight(split)) return ToolInput;
                        image = CGImageCreateWithImageInRect(split,CGRectMake(cell.x,cell.y,cell.width,cell.height));
                        if (!image) return ToolInput;
                        name = [NSString stringWithFormat:@"%03zu-r%03u-c%03u.%@",i+1,cell.row,cell.column,
                            rsStillExtension(options.format)];
                    } else {
                        int result = rustshot_decode_still(images[i],&remaining,&image);
                        if (result) return result;
                        ToolSize output = batchSize(image,options);
                        int check = batchCheckSize(options,output,outputLeft);
                        if (check) return check;
                        outputLeft -= (uint64_t)output.width*output.height;
                        if (rules) {
                            ToolSize expected;
                            [rules.outputSizes getBytes:&expected range:NSMakeRange(i*sizeof(expected),sizeof(expected))];
                            if (output.width != expected.width || output.height != expected.height) return ToolInput;
                        }
                        name = batchName(rules,options.format,output,i,NULL);
                        if (!name || (rules && ![name isEqualToString:rules.preview[i]])) return ToolInput;
                    }
                    if (atomic_load(cancel)) return ToolCancel;
                    NSData *encoded = nil;
                    int code = batchEncode(image,options,mark,cancel,&encoded);
                    if (code) return code;
                    if (encoded.length > space) return ToolOutputLimit;
                    space -= encoded.length;
                    [names addObject:name];
                    if (!batchFile(work,name,encoded,&records[i],cancel))
                        return atomic_load(cancel) ? ToolCancel : ToolSave;
                    if (didWrite) didWrite(i+1);
                } @finally { if (image) CGImageRelease(image); }
            }
        }
        if (!batchCountMatches(work,count)) return ToolSave;
        for (size_t i=0; i<count; ++i)
            if (!batchMatches(work,names[i],&records[i],YES)) return ToolSave;
        if (atomic_load(cancel)) return ToolCancel;
        if (!currentToolPath(parent,YES,&root) || !batchMatches(dir,stage,&folder,NO)) return ToolSave;
        if (!batchClaim(cancel,BatchPublishing)) return ToolCancel;
        if (renameatx_np(dir,stage.fileSystemRepresentation,dir,leaf.fileSystemRepresentation,RENAME_EXCL))
            return (errno == EEXIST || errno == ENOTEMPTY) ? ToolExists : ToolSave;
        published = YES;
        if (publishedFolder) *publishedFolder = folder;
        return currentToolPath(destination,YES,&folder) ? ToolOK : ToolSave;
    } @finally {
        if (created && !published) {
            BOOL clean = work >= 0;
            for (NSUInteger i=0; i<names.count; ++i) {
                if (!batchMatches(work,names[i],&records[i],NO) ||
                    unlinkat(work,names[i].fileSystemRepresentation,0)) clean = NO;
            }
            if (!batchMatches(dir,stage,&folder,NO) ||
                unlinkat(dir,stage.fileSystemRepresentation,AT_REMOVEDIR)) clean = NO;
            if (!clean && recovery) *recovery = [parent URLByAppendingPathComponent:stage isDirectory:YES];
        }
        if (work >= 0) close(work);
        close(dir);
    }
}

@interface RSGridPreview : NSView
@property(nonatomic,strong) id raster;
@property(nonatomic,copy) NSData *cells;
@end

@implementation RSGridPreview
- (BOOL)isFlipped { return YES; }
- (void)drawRect:(NSRect)dirty {
    CGImageRef img = (__bridge CGImageRef)self.raster;
    if (!img) return;
    CGFloat width = CGImageGetWidth(img), height = CGImageGetHeight(img);
    CGFloat scale = MIN(self.bounds.size.width/width,self.bounds.size.height/height);
    NSRect rect = NSMakeRect((self.bounds.size.width-width*scale)/2,(self.bounds.size.height-height*scale)/2,
                             width*scale,height*scale);
    [NSColor.controlBackgroundColor setFill];
    NSRectFill(rect);
    NSImage *picture = [[NSImage alloc] initWithCGImage:img size:NSMakeSize(width,height)];
    [picture drawInRect:rect fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
               fraction:1 respectFlipped:YES hints:nil];
    for (NSUInteger i=0;i<self.cells.length/sizeof(RSCell);i++) {
        RSCell piece;
        [self.cells getBytes:&piece range:NSMakeRange(i*sizeof(piece),sizeof(piece))];
        NSRect frame = NSMakeRect(rect.origin.x+piece.x*scale,rect.origin.y+piece.y*scale,
                                  piece.width*scale,piece.height*scale);
        [NSColor.blackColor setFill];
        NSFrameRectWithWidth(frame,1.5);
        [NSColor.whiteColor setFill];
        NSFrameRectWithWidth(frame,0.7);
        if (frame.size.width>32 && frame.size.height>18) {
            NSString *number = [NSString stringWithFormat:@" %lu ",(unsigned long)i+1];
            [number drawAtPoint:NSMakePoint(frame.origin.x+2,frame.origin.y+2) withAttributes:@{
                NSForegroundColorAttributeName:NSColor.whiteColor,
                NSBackgroundColorAttributeName:[NSColor.blackColor colorWithAlphaComponent:0.7],
                NSFontAttributeName:[NSFont monospacedDigitSystemFontOfSize:10 weight:NSFontWeightMedium]}];
        }
    }
}
@end

static atomic_bool batchBusy;
bool rustshot_batch_busy(void) { return atomic_load(&batchBusy); }

@interface RSBatchPreviewJob : NSObject {
@public atomic_int cancel;
}
@end
@implementation RSBatchPreviewJob
@end

@interface RSBatchPanel : NSObject <NSTextFieldDelegate,NSOpenSavePanelDelegate>
- (void)start:(NSArray<NSData *> *)sources planner:(RSPlanner)planner leaves:(NSArray<NSString *> *)leaves;
- (void)splitAdjustment:(id)pixels owner:(NSWindow *)owner done:(RSAdjustmentDone)done;
- (void)clearSample;
- (void)updateSample;
- (RSBatchOptions)options;
- (NSView *)accessory:(id)raster;
@end

@implementation RSBatchPanel {
    NSArray<NSData *> *_sources;
    RSPlanner _planner;
    NSOpenPanel *_panel;
    RSGridPreview *_preview;
    NSTextField *_columns, *_rows, *_status;
    NSView *_customBox;
    NSTextField *_customWidth, *_customHeight, *_sizeHint;
    NSUInteger _sampleRevision;
    NSPopUpButton *_mode, *_format, *_size, *_sharpen, *_rotation;
    NSButton *_mirrorX, *_mirrorY, *_gray, *_invert;
    NSMutableArray<NSSlider *> *_tones;
    NSMutableArray<NSTextField *> *_readouts;
    NSImageView *_sample;
    NSTextField *_sampleStatus;
    RSBatchPreviewJob *_sampleJob;
    RSBatchOptions _submitted;
    NSArray<NSString *> *_leaves;
    NSData *_dimensions;
    RSBatchMoment _moment;
    RSBatchNaming *_naming;
    NSPopUpButton *_nameMode, *_names;
    NSTextField *_rule, *_nameHint;
    NSString *_templateText, *_suffixText;
    NSInteger _lastMode, _nameIndex;
    dispatch_queue_t _queue;
    NSSlider *_quality;
    NSTextField *_qualityValue;
    RSQualityMemory _qualityMemory;
    NSButton *_includeMark;
    struct stat _watermarkParent;
    NSStatusItem *_progress;
    atomic_int _cancel;
    NSURL *_recovery;
    __weak NSWindow *_adjustOwner;
    RSAdjustmentDone _adjustDone;
}

- (void)cancel:(id)sender {
    if (batchClaim(&_cancel,BatchCancelled)) _progress.button.title = batchText(@"正在取消…",@"Canceling…");
    else if (atomic_load(&_cancel) == BatchPublishing)
        _progress.button.title = batchText(@"正在完成导出…",@"Finishing export…");
}

- (void)progress:(NSString *)text {
    _progress = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    _progress.button.title = text;
    NSMenu *menu = [NSMenu new];
    [menu addItemWithTitle:batchText(@"取消导出",@"Cancel export") action:@selector(cancel:) keyEquivalent:@""].target = self;
    _progress.menu = menu;
}

- (void)removeProgress {
    if (_progress) [NSStatusBar.systemStatusBar removeStatusItem:_progress];
    _progress = nil;
}

- (void)finish:(int)result at:(NSURL *)folder {
    [self removeProgress];
    _panel.delegate = nil;
    _panel = nil;
    // A dismissed picker may have a decoding preview in flight. Hold the
    // busy flag until all worker-owned full-size pixels have been released.
    RSAdjustmentDone done = _adjustDone;
    _adjustDone = nil;
    dispatch_async(_queue, ^{
        atomic_store(&batchBusy,false);
        if (done) dispatch_async(dispatch_get_main_queue(), ^{ done(result); });
    });
    if (!result && folder) [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[folder]];
    else if (result != ToolCancel || _recovery) {
        NSAlert *alert = [NSAlert new];
        alert.messageText = batchText(@"图片导出未完成",@"Image export failed");
        alert.informativeText = _recovery ? [NSString stringWithFormat:
            batchText(@"无法确认临时图片已全部移除，请检查原保存位置。\n%@",
                      @"Some temporary images may remain. Check the selected folder.\n%@"),_recovery.path] :
            result == ToolSizeError ? batchText(@"每张图片最多 3200 万像素，整批最多 2.56 亿像素。",
                @"Choose images of up to 32 MP each and 256 MP in total.") :
            result == ToolWebP ? rsWebPError(rsUIIsChinese()) :
            result == ToolOutputLimit ? batchText(@"导出结果合计不能超过 512 MiB。",@"Combined output is limited to 512 MiB.") :
            result == ToolInput ? batchText(@"请选择支持的本地静态图片。",@"Choose supported local still images.") :
            result == ToolExists ? batchText(@"文件或文件夹重名，请更换名称或位置。",@"A file or folder already exists. Choose another name or location.") :
            batchText(@"导出失败，请检查可用空间和写入权限。",@"Check free space and write access to the selected folder.");
        [alert runModal];
    }
}

- (void)controlTextDidChange:(NSNotification *)notification {
    [self refresh:nil];
    if (!_sample || (notification.object != _customWidth && notification.object != _customHeight)) return;
    // Names and validation update immediately. Cancel a stale full-size encode
    // now and wait for a short typing pause before requesting another.
    [self clearSample];
    if (!_panel) return;
    _sampleStatus.stringValue = batchText(@"正在更新预览…",@"Updating preview…");
    NSUInteger revision = _sampleRevision;
    __weak RSBatchPanel *weak = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,180*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        RSBatchPanel *owner = weak;
        if (owner && owner->_sampleRevision == revision && owner->_panel) [owner updateSample];
    });
}

- (void)previewName:(id)sender {
    _nameIndex = MAX(0,_names.indexOfSelectedItem);
    _names.toolTip = _names.titleOfSelectedItem;
}

- (void)refreshNames {
    NSInteger mode = _nameMode.indexOfSelectedItem;
    NSString *rule = _rule.stringValue;
    NSString *error = nil;
    _naming = batchNames(_dimensions,self.options,mode,rule,_leaves,_moment,&error);
    [_names removeAllItems];
    _names.enabled = _naming != nil;
    if (_naming) {
        [_names addItemsWithTitles:_naming.preview];
        [_names selectItemAtIndex:MIN(_nameIndex,(NSInteger)_naming.preview.count-1)];
        [self previewName:nil];
    } else {
        [_names addItemWithTitle:batchText(@"无法预览文件名",@"File names unavailable")];
        _names.toolTip = nil;
    }
    _nameHint.textColor = _naming ? NSColor.secondaryLabelColor : NSColor.systemRedColor;
    NSString *hint = mode == BatchTemplate ?
        batchText(@"支持 {date} {time} {width} {height}，自动添加 _0001 和扩展名。",
                  @"Use {date} {time} {width} {height}. Number _0001 and extension added.") :
        mode == BatchSource ?
        batchText(@"原文件名后添加上方后缀，再加 _0001 和扩展名。后缀可留空。",
                  @"An optional suffix, _0001 and the extension follow each original name.") :
        batchText(@"按选择顺序编号。展开预览可查看所有文件名。",
                  @"Numbered in selection order. Open the preview to see all names.");
    _nameHint.stringValue = _naming ? hint : (error ?: batchText(@"请更换命名规则。",@"Change the naming rule."));
    _nameHint.toolTip = _nameHint.stringValue;
}

- (void)changeNaming:(id)sender {
    if (_lastMode == BatchTemplate) _templateText = [_rule.stringValue copy];
    if (_lastMode == BatchSource) _suffixText = [_rule.stringValue copy];
    _lastMode = _nameMode.indexOfSelectedItem;
    _rule.enabled = _lastMode != BatchNumbers;
    _rule.placeholderString = _lastMode == BatchNumbers ?
        batchText(@"按顺序编号 001、002…",@"Sequential numbers 001, 002…") :
        _lastMode == BatchTemplate ? batchText(@"文件名模板",@"File name template") :
        batchText(@"可选后缀",@"Optional suffix");
    [_rule setAccessibilityLabel:_rule.placeholderString];
    _rule.stringValue = _lastMode == BatchTemplate ? _templateText :
        _lastMode == BatchSource ? _suffixText : @"";
    [self refreshNames];
}

- (void)addNaming:(NSView *)view {
    _templateText = batchText(@"图片_{date}_{width}x{height}",@"Image_{date}_{width}x{height}");
    _suffixText = @"_processed";
    _nameMode = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(13,352,154,28) pullsDown:NO];
    [_nameMode addItemsWithTitles:@[batchText(@"序号",@"Numbers"),batchText(@"模板",@"Template")]];
    if (_leaves.count && _leaves.count == _sources.count)
        [_nameMode addItemWithTitle:batchText(@"原名 + 后缀",@"Name + suffix")];
    [_nameMode selectItemAtIndex:BatchNumbers];
    [_nameMode setAccessibilityLabel:batchText(@"文件命名",@"File naming")];
    _nameMode.target = self;
    _nameMode.action = @selector(changeNaming:);
    [view addSubview:_nameMode];
    _rule = [NSTextField textFieldWithString:@""];
    _rule.frame = NSMakeRect(174,354,316,24);
    _rule.delegate = self;
    _rule.usesSingleLineMode = YES;
    _rule.lineBreakMode = NSLineBreakByClipping;
    [view addSubview:_rule];
    NSTextField *label = [NSTextField labelWithString:batchText(@"文件名预览",@"File names")];
    label.frame = NSMakeRect(16,325,90,20);
    [view addSubview:label];
    _names = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(106,320,388,28) pullsDown:NO];
    [_names.cell setLineBreakMode:NSLineBreakByTruncatingMiddle];
    [_names setAccessibilityLabel:batchText(@"整批文件名预览",@"Preview all file names")];
    _names.target = self;
    _names.action = @selector(previewName:);
    [view addSubview:_names];
    _nameHint = [NSTextField labelWithString:@""];
    _nameHint.frame = NSMakeRect(16,298,474,19);
    _nameHint.font = [NSFont systemFontOfSize:12];
    _nameHint.lineBreakMode = NSLineBreakByTruncatingTail;
    [view addSubview:_nameHint];
    [self changeNaming:nil];
}

- (void)refresh:(id)sender {
    RSStillFormat format = (RSStillFormat)_format.indexOfSelectedItem;
    rsSelectQuality(&_qualityMemory,format,_quality);
    _quality.enabled = rsHasQuality(format);
    _qualityValue.stringValue = _quality.enabled ?
        [NSString stringWithFormat:@"%ld%%",lround(100*_quality.doubleValue)] : @"";
    if (_sample) {
        NSInteger size = _size.indexOfSelectedItem;
        _customBox.hidden = size != BatchCustom;
        _sizeHint.hidden = !_customBox.hidden;
        _sizeHint.stringValue = size >= BatchFixed1024 ?
            batchText(@"按指定宽高缩放，可能改变比例。",@"Exact size may change aspect ratio.") :
            size ? batchText(@"保持比例，不放大小图。",@"Shrink to fit without enlarging.") :
                   batchText(@"保留每张图片的原尺寸。",@"Keep each image’s original size.");
        BOOL gray = _gray.state == NSControlStateValueOn;
        _tones[2].enabled = !gray;
        for (NSUInteger i=0; i<_tones.count; ++i) {
            int value = i==2 && gray ? 0 : _tones[i].intValue;
            _readouts[i].stringValue = [NSString stringWithFormat:@"%d%%",value];
        }
        [self refreshNames];
        if (sender) [self updateSample];
    }
    if (!_preview) return;
    CGImageRef image = (__bridge CGImageRef)_preview.raster;
    RSCell cells[RSMaxPieces];
    NSString *x = _columns.stringValue, *y = _rows.stringValue;
    size_t count = (!x.length || !y.length || x.length > 512 || y.length > 512 ||
                    [x rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location != NSNotFound ||
                    [y rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location != NSNotFound) ? 0 :
        _planner((uint32_t)CGImageGetWidth(image),(uint32_t)CGImageGetHeight(image),
                 (uint32_t)_mode.indexOfSelectedItem,x.UTF8String,y.UTF8String,cells,RSMaxPieces);
    _preview.cells = [NSData dataWithBytes:cells length:count*sizeof(RSCell)];
    [_preview setNeedsDisplay:YES];
    _status.stringValue = count ?
        [NSString stringWithFormat:batchText(@"%zu × %zu px   ·   %zu 块，按行编号",@"%zu × %zu px   ·   %zu pieces in row order"),
            CGImageGetWidth(image),CGImageGetHeight(image),count]
        : batchText(@"请分成 2 至 128 块，每块至少 1 像素。比例可填 1:2。",
            @"Use 2–128 pieces, 1 px minimum. Try a ratio such as 1:2.");
    _status.textColor = count ? NSColor.secondaryLabelColor : NSColor.systemRedColor;
}

- (BOOL)panel:(id)sender validateURL:(NSURL *)url error:(NSError **)error {
    [self refresh:nil];
    if (_sample && !_naming) {
        if (error) *error = [NSError errorWithDomain:@"EaClip.BatchNaming" code:1
            userInfo:@{NSLocalizedDescriptionKey:_nameHint.stringValue}];
        return NO;
    }
    if (_preview && !_preview.cells.length) {
        if (error) *error = [NSError errorWithDomain:@"EaClip.ImageSplit" code:1
            userInfo:@{NSLocalizedDescriptionKey:_status.stringValue}];
        return NO;
    }
    return YES;
}

- (RSBatchOptions)options {
    RSBatchOptions options = {.format=(RSStillFormat)_format.indexOfSelectedItem,.quality=_quality.doubleValue,
                              .sharpen=(uint16_t)_sharpen.selectedItem.tag};
    if (_size) {
        uint32_t sizes[] = {0,640,1280,1920,2560};
        NSInteger index = _size.indexOfSelectedItem;
        if (index>0 && index<=4) options.longest = sizes[index];
        else if (index != 0) {
            options.exact = YES;
            if (index == BatchFixed1024) options.target = (ToolSize){1024,768};
            else if (index == BatchFixed1920) options.target = (ToolSize){1920,1080};
            else if (index == BatchCustom) {
                NSString *w = _customWidth.stringValue, *h = _customHeight.stringValue;
                if (w.length && h.length && w.length <= 32 && h.length <= 32 &&
                    [w rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location == NSNotFound &&
                    [h rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location == NSNotFound)
                    options.target = rustshot_batch_exact_size(w.UTF8String,h.UTF8String,_sources.count);
            }
        }
        options.edits = (RSImageEdits){
            .turns=(int)_rotation.indexOfSelectedItem,
            .mirrorX=_mirrorX.state == NSControlStateValueOn,
            .mirrorY=_mirrorY.state == NSControlStateValueOn,
            .grayscale=_gray.state == NSControlStateValueOn,
            .invert=_invert.state == NSControlStateValueOn,
            .brightness=_tones[0].intValue,
            .contrast=_tones[1].intValue-100,
            .saturation=_tones[2].intValue-100
        };
    }
    return options;
}

- (void)clearSample {
    ++_sampleRevision;
    if (_sampleJob) atomic_store(&_sampleJob->cancel,BatchCancelled);
    _sampleJob = nil;
    _sample.image = nil;
}

- (void)updateSample {
    [self clearSample];
    if (!_panel || !_sample) return;
    RSBatchOptions options = self.options;
    if (options.exact && (!_sources.count ||
        batchCheckSize(options,options.target,RSBatchPixelLimit/_sources.count))) {
        _sampleStatus.stringValue = batchText(@"请检查成品尺寸",@"Check output size");
        return;
    }
    _sampleStatus.stringValue = batchText(@"正在更新预览…",@"Updating preview…");
    RSBatchPreviewJob *job = [RSBatchPreviewJob new];
    atomic_init(&job->cancel,BatchWorking);
    _sampleJob = job;
    NSData *bytes = _sources.firstObject;
    // The same serial queue runs export. A canceled preview never competes
    // with it for a decoded full-size frame or a second sharpening buffer.
    dispatch_async(_queue, ^{
        @autoreleasepool {
            id thumb = nil;
            ToolSize size = {0};
            int code = ToolInput;
            @try { code = batchFirstPreview(bytes,options,&job->cancel,&thumb,&size); }
            @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                if (self->_sampleJob != job || !self->_panel || atomic_load(&job->cancel)) return;
                self->_sampleJob = nil;
                if (code || !thumb) {
                    self->_sampleStatus.stringValue = code == ToolWebP ?
                        batchText(@"请缩小 WebP 尺寸",@"Reduce WebP size") :
                        batchText(@"无法生成预览",@"Preview unavailable");
                    return;
                }
                CGImageRef raster = (__bridge CGImageRef)thumb;
                self->_sample.image = [[NSImage alloc] initWithCGImage:raster
                    size:NSMakeSize(CGImageGetWidth(raster),CGImageGetHeight(raster))];
                self->_sampleStatus.stringValue = [NSString stringWithFormat:@"%u × %u px",size.width,size.height];
            });
        }
    });
}

- (void)export:(NSURL *)parent watermark:(RSWatermark *)mark {
    [self refresh:nil];
    if ((_preview ? !_preview.cells.length : !_naming) || !parent.isFileURL) {
        [self finish:ToolInput at:nil];
        return;
    }
    RSBatchOptions options = _submitted;
    RSBatchNaming *rules = _naming;
    size_t count = _preview ? _preview.cells.length / sizeof(RSCell) : _sources.count;
    NSString *name = [NSString stringWithFormat:@"EaClip-%@-%@",_preview ? @"Split":@"Batch",
                      [NSUUID.UUID.UUIDString substringToIndex:8]];
    NSURL *target = [parent URLByAppendingPathComponent:name isDirectory:YES];
    NSData *plan = _preview.cells;
    id raster = _preview.raster;
    [self progress:batchText(@"正在导出图片…",@"Exporting images…")];
    dispatch_async(_queue, ^{
        @autoreleasepool {
            int result;
            struct stat folder = {0};
            NSURL *recovery = nil;
            @try { result = batchExportTo(self->_sources,(__bridge CGImageRef)raster,plan,options,
                target,&self->_cancel,&folder,&recovery,mark,mark ? &self->_watermarkParent : NULL,rules,
                ^(size_t done) {
                    dispatch_async(dispatch_get_main_queue(), ^{
                        if (!atomic_load(&self->_cancel)) self->_progress.button.title =
                            [NSString stringWithFormat:batchText(@"正在导出 %zu/%zu",@"Exporting %zu/%zu"),done,count];
                    });
                }); }
            @catch (NSException *error) { result = ToolSave; }
            dispatch_async(dispatch_get_main_queue(), ^{
                self->_recovery = recovery;
                [self finish:(!result && !currentToolPath(target,YES,&folder)) ? ToolSave : result at:target];
            });
        }
    });
}

- (void)prepareWatermark:(NSURL *)parent {
    int fd = parent.isFileURL ? gLocal(parent.path,YES) : -1;
    BOOL valid = fd >= 0 && !fstat(fd,&_watermarkParent);
    if (fd >= 0) close(fd);
    if (!valid) { [self finish:ToolSave at:nil]; return; }
    [self progress:batchText(@"正在准备水印预览…",@"Preparing watermark preview…")];
    RSBatchOptions options = _submitted;
    dispatch_async(_queue, ^{
        @autoreleasepool {
            uint64_t remaining = 32000000;
            CGImageRef image = NULL, frame = NULL;
            int result = ToolInput;
            @try {
                result = atomic_load(&self->_cancel) ? ToolCancel :
                    rustshot_decode_still(self->_sources.firstObject,&remaining,&image);
                if (!result) result = batchFrame(image,options,nil,&self->_cancel,&frame);
            } @catch (NSException *e) { result = ToolInput; }
            @finally { if (image) CGImageRelease(image); }
            id pixels = CFBridgingRelease(frame);
            dispatch_async(dispatch_get_main_queue(), ^{
                [self removeProgress];
                if (atomic_load(&self->_cancel)) { [self finish:ToolCancel at:nil]; return; }
                if (result || !pixels) { [self finish:result ?: ToolInput at:nil]; return; }
                ToolSize size = {(uint32_t)CGImageGetWidth((__bridge CGImageRef)pixels),
                                 (uint32_t)CGImageGetHeight((__bridge CGImageRef)pixels)};
                BOOL opened = rswEdit(nil,CGSizeMake(size.width,size.height),nil,
                    ^(CGContextRef ctx, RSWatermark *draft) {
                        batchDraw(ctx,(__bridge CGImageRef)pixels,size,NO,draft);
                    }, ^(BOOL applied, RSWatermark *mark) {
                        if (!applied || !mark) [self finish:ToolCancel at:nil];
                        else [self export:parent watermark:mark];
                    });
                if (!opened) [self finish:ToolInput at:nil];
            });
        }
    });
}

- (void)resetEdits:(id)sender {
    if (!_sample || !_panel) return;
    [_rotation selectItemAtIndex:0];
    [_sharpen selectItemAtIndex:0];
    _mirrorX.state = _mirrorY.state = _gray.state = _invert.state = NSControlStateValueOff;
    _tones[0].intValue = 0;
    _tones[1].intValue = _tones[2].intValue = 100;
    [self refresh:sender];
}

- (void)addBatchEdits:(NSView *)view {
    NSTextField *title = [NSTextField labelWithString:batchText(@"旋转",@"Rotation")];
    title.frame = NSMakeRect(238,262,84,22);
    [view addSubview:title];
    _rotation = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(324,259,167,28) pullsDown:NO];
    [_rotation setAccessibilityLabel:title.stringValue];
    [_rotation addItemsWithTitles:@[batchText(@"不旋转",@"None"),batchText(@"右转 90°",@"Right 90°"),
        batchText(@"旋转 180°",@"Rotate 180°"),batchText(@"左转 90°",@"Left 90°")]];
    [_rotation selectItemAtIndex:0];
    _rotation.target = self;
    _rotation.action = @selector(refresh:);
    [view addSubview:_rotation];
    NSButton *(^check)(NSString *,CGFloat,CGFloat) = ^NSButton *(NSString *name,CGFloat x,CGFloat y) {
        NSButton *button = [NSButton checkboxWithTitle:name target:self action:@selector(refresh:)];
        button.frame = NSMakeRect(x,y,126,24);
        [view addSubview:button];
        return button;
    };
    _mirrorX = check(batchText(@"水平镜像",@"Flip horizontally"),238,227);
    _mirrorY = check(batchText(@"垂直镜像",@"Flip vertically"),367,227);
    _mirrorX.toolTip = _mirrorY.toolTip = batchText(@"先旋转，再按成品方向镜像。",@"Flip along the output axes after rotating.");
    _gray = check(batchText(@"灰度",@"Grayscale"),238,195);
    _invert = check(batchText(@"反色",@"Invert colors"),367,195);
    _tones = [NSMutableArray array];
    _readouts = [NSMutableArray array];
    for (NSString *name in @[batchText(@"亮度",@"Brightness"),batchText(@"对比度",@"Contrast"),
                             batchText(@"饱和度",@"Saturation")]) {
        CGFloat y = 161-29*(CGFloat)_tones.count;
        NSTextField *label = [NSTextField labelWithString:name];
        label.frame = NSMakeRect(238,y,84,22);
        [view addSubview:label];
        BOOL bright = !_tones.count;
        NSSlider *slider = [NSSlider sliderWithValue:bright ? 0 : 100 minValue:bright ? -100 : 0
            maxValue:bright ? 100 : 200 target:self action:@selector(refresh:)];
        slider.frame = NSMakeRect(324,y,114,24);
        slider.continuous = NO;
        [slider setAccessibilityLabel:name];
        [view addSubview:slider];
        [_tones addObject:slider];
        NSTextField *number = [NSTextField labelWithString:@""];
        number.frame = NSMakeRect(438,y,53,22);
        number.alignment = NSTextAlignmentRight;
        [view addSubview:number];
        [_readouts addObject:number];
    }
    NSButton *reset = [NSButton buttonWithTitle:batchText(@"重置调整",@"Reset edits")
        target:self action:@selector(resetEdits:)];
    reset.frame = NSMakeRect(379,37,116,32);
    reset.toolTip = batchText(@"重置旋转、镜像、调色和锐化。保留尺寸、格式和水印选项。",
        @"Reset rotation, flips, colors and sharpening. Keep size, format and watermark settings.");
    [view addSubview:reset];
}

- (void)choose:(id)raster {
    _panel = [NSOpenPanel openPanel];
    _panel.title = raster ? batchText(@"分割图片",@"Split Image") : batchText(@"批量导出",@"Batch Export");
    _panel.prompt = batchText(@"导出",@"Export");
    _panel.message = raster ? batchText(@"选择保存位置，结果将放入新的子文件夹。JPEG 使用白色背景。",
        @"Choose a location for a new output folder. JPEG uses a white background.") :
        [NSString stringWithFormat:batchText(@"按顺序将 %lu 张图片存入新文件夹。指定宽高会放大或拉伸图片，最长边仅缩小。JPEG 使用白底。",
            @"Export %lu images in order to a new folder. Exact sizes can stretch or enlarge images. Longest side only shrinks. JPEG uses white."),
            (unsigned long)_sources.count];
    _panel.canChooseFiles = NO;
    _panel.canChooseDirectories = YES;
    _panel.canCreateDirectories = YES;
    _panel.resolvesAliases = NO;
    _panel.delegate = self;
    _panel.accessoryView = [self accessory:raster];
    [_panel setAccessoryViewDisclosed:YES];
    if (_sample) [self updateSample];
    void (^answered)(NSModalResponse) = ^(NSModalResponse response) {
        NSURL *parent = self->_panel.URL;
        if (response == NSModalResponseOK && self->_sample) [self refreshNames];
        self->_submitted = self.options;
        [self clearSample];
        self->_sample = nil;
        self->_panel.delegate = nil;
        self->_panel = nil;
        if (response != NSModalResponseOK) [self finish:ToolCancel at:nil];
        else if (!self->_preview && !self->_naming) [self finish:ToolInput at:nil];
        else if (self->_includeMark.state == NSControlStateValueOn) [self prepareWatermark:parent];
        else [self export:parent watermark:nil];
    };
    if (_adjustDone) [_panel beginSheetModalForWindow:_adjustOwner completionHandler:answered];
    else [_panel beginWithCompletionHandler:answered];
}

// The caller decoded the exact encoded result on its serial worker. Use that
// raster directly, without another full-size decode or a second picker.
- (void)splitAdjustment:(id)pixels owner:(NSWindow *)owner done:(RSAdjustmentDone)done {
    atomic_init(&_cancel,BatchWorking);
    _queue = dispatch_queue_create("cc.alinko.rustshot.adjust-split",DISPATCH_QUEUE_SERIAL);
    _planner = rustshot_adjust_split_plan;
    _adjustOwner = owner;
    _adjustDone = [done copy];
    [self choose:pixels];
}

- (void)addSizeControls:(NSView *)view {
    NSTextField *title = [NSTextField labelWithString:batchText(@"尺寸",@"Size")];
    title.frame = NSMakeRect(16,80,46,22);
    [view addSubview:title];
    _size = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(66,76,156,28) pullsDown:NO];
    [_size setAccessibilityLabel:title.stringValue];
    [_size addItemWithTitle:batchText(@"保留原尺寸",@"Original")];
    for (NSNumber *side in @[@640,@1280,@1920,@2560])
        [_size addItemWithTitle:[NSString stringWithFormat:batchText(@"最长边 %@ px",@"Max side %@ px"),side]];
    [_size addItemsWithTitles:@[@"1024 × 768 px",@"1920 × 1080 px",batchText(@"自定义宽高",@"Custom size")]];
    [_size selectItemAtIndex:0];
    _size.target = self;
    _size.action = @selector(refresh:);
    [view addSubview:_size];
    _sizeHint = [NSTextField labelWithString:@""];
    _sizeHint.frame = NSMakeRect(238,78,253,21);
    _sizeHint.font = [NSFont systemFontOfSize:12];
    _sizeHint.textColor = NSColor.secondaryLabelColor;
    [view addSubview:_sizeHint];
    _customBox = [[NSView alloc] initWithFrame:NSMakeRect(238,74,253,26)];
    [view addSubview:_customBox];
    NSTextField *label = [NSTextField labelWithString:batchText(@"成品 (px)",@"W × H (px)")];
    label.frame = NSMakeRect(0,3,80,20);
    [_customBox addSubview:label];
    NSTextField *times = [NSTextField labelWithString:@"×"];
    times.frame = NSMakeRect(162,3,16,20);
    [_customBox addSubview:times];
    _customWidth = [NSTextField textFieldWithString:@"1024"];
    _customHeight = [NSTextField textFieldWithString:@"768"];
    for (NSTextField *field in @[_customWidth,_customHeight]) {
        BOOL width = field == _customWidth;
        field.frame = NSMakeRect(width ? 85 : 180,1,72,24);
        field.delegate = self;
        field.usesSingleLineMode = YES;
        field.alignment = NSTextAlignmentRight;
        field.toolTip = width ? batchText(@"旋转后的成品宽度",@"Final width after rotation") :
                                batchText(@"旋转后的成品高度",@"Final height after rotation");
        [field setAccessibilityLabel:field.toolTip];
        [_customBox addSubview:field];
    }
}

- (NSView *)accessory:(id)raster {
    NSView *view = [[NSView alloc] initWithFrame:raster ? NSMakeRect(0,0,478,253) : NSMakeRect(0,0,506,386)];
    void (^caption)(NSString *,CGFloat,CGFloat) = ^(NSString *text,CGFloat x,CGFloat y) {
        NSTextField *label = [NSTextField labelWithString:text];
        [label sizeToFit];
        [label setFrameOrigin:NSMakePoint(x,y)];
        [view addSubview:label];
    };
    _format = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(76,4,148,28) pullsDown:NO];
    [_format addItemsWithTitles:rsStillFormats(rsUIIsChinese())];
    _format.action = @selector(refresh:);
    _format.target = self;
    caption(batchText(@"格式",@"Format"),16,10);
    [view addSubview:_format];
    caption(batchText(@"质量",@"Quality"),238,10);
    _quality = [NSSlider sliderWithValue:0.9 minValue:0.1 maxValue:1 target:self action:@selector(refresh:)];
    _quality.continuous = NO;
    _quality.frame = NSMakeRect(294,6,122,24);
    [view addSubview:_quality];
    _qualityValue = [NSTextField labelWithString:@""];
    _qualityValue.frame = NSMakeRect(419,9,47,18);
    _qualityValue.alignment = NSTextAlignmentRight;
    [view addSubview:_qualityValue];
    if (raster) {
        _preview = [[RSGridPreview alloc] initWithFrame:NSMakeRect(10,81,211,164)];
        _preview.raster = raster;
        [view addSubview:_preview];
        _mode = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(235,207,201,28) pullsDown:NO];
        [_mode addItemsWithTitles:@[batchText(@"等分（列数 / 行数）",@"Equal rows and columns"),
            batchText(@"像素（每块宽 / 高）",@"Pixels per piece"),batchText(@"比例（例如 1:2）",@"Ratio (e.g. 1:2)")]];
        _mode.action = @selector(refresh:);
        _mode.target = self;
        [view addSubview:_mode];
        caption(batchText(@"列 / 宽",@"Cols / W"),242,164);
        caption(batchText(@"行 / 高",@"Rows / H"),242,121);
        BOOL wide = CGImageGetWidth((__bridge CGImageRef)raster)>1;
        _columns = [NSTextField textFieldWithString:wide ? @"2" : @"1"];
        _rows = [NSTextField textFieldWithString:wide ? @"1" : @"2"];
        _columns.frame = NSMakeRect(314,161,114,24);
        _rows.frame = NSMakeRect(314,118,114,24);
        _columns.delegate = self;
        _rows.delegate = self;
        [view addSubview:_columns];
        [view addSubview:_rows];
        _status = [NSTextField labelWithString:@""];
        _status.frame = NSMakeRect(14,44,436,23);
        [view addSubview:_status];
    } else {
        _sample = [[NSImageView alloc] initWithFrame:NSMakeRect(16,139,204,118)];
        _sample.imageScaling = NSImageScaleProportionallyUpOrDown;
        _sample.imageFrameStyle = NSImageFrameGrayBezel;
        [view addSubview:_sample];
        caption(batchText(@"首张输出预览（加水印前）",@"First output before watermark"),16,265);
        _sampleStatus = [NSTextField labelWithString:@""];
        _sampleStatus.frame = NSMakeRect(16,109,204,23);
        _sampleStatus.alignment = NSTextAlignmentCenter;
        _sampleStatus.textColor = NSColor.secondaryLabelColor;
        [view addSubview:_sampleStatus];
        [self addBatchEdits:view];
        [self addSizeControls:view];
        caption(batchText(@"锐化",@"Sharpen"),16,46);
        _sharpen = rsSharpenControl(NSMakeRect(108,40,112,28),self,@selector(refresh:));
        [view addSubview:_sharpen];
        _includeMark = [NSButton checkboxWithTitle:batchText(@"整批添加水印…",@"Watermark…")
            target:nil action:NULL];
        _includeMark.frame = NSMakeRect(238,41,139,26);
        [view addSubview:_includeMark];
        [self addNaming:view];
    }
    [self refresh:nil];
    return view;
}

#ifdef RUSTSHOT_SMOKE
- (BOOL)checkAdjustedSplit:(id)pixels expected:(ToolSize)expected {
    _planner = rustshot_adjust_split_plan;
    NSView *view = [self accessory:pixels];
    if (!view || _preview.raster != pixels || _preview.cells.length != 2*sizeof(RSCell)) return NO;
    const RSCell *cells = _preview.cells.bytes;
    return cells[0].x == 0 && cells[0].y == 0 &&
        cells[1].x+cells[1].width == expected.width && cells[1].y+cells[1].height == expected.height &&
        (uint64_t)cells[0].width*cells[0].height+(uint64_t)cells[1].width*cells[1].height ==
            (uint64_t)expected.width*expected.height;
}

// Exercise the real accessory without creating a save panel, decoding any
// user images, or submitting a write. The renderer runs in separate fixtures.
- (int)checkNaming:(BOOL)gallery {
    _sources = @[[NSData data],[NSData data]];
    if (gallery) _leaves = @[@"封面 A.JPG",@"封面 A.JPG"];
    ToolSize sizes[] = {{1600,900},{15,31}};
    _dimensions = [NSData dataWithBytes:sizes length:sizeof(sizes)];
    _moment = (RSBatchMoment){2026,2,3,4,5,6,7};
    NSView *accessory = [self accessory:nil];
    if (accessory.window || _panel || _nameMode.numberOfItems != (gallery ? 3 : 2) ||
        _rule.enabled || ![_names.itemTitles isEqualToArray:@[@"001.png",@"002.png"]]) return 1;
    if (![[_nameMode itemTitleAtIndex:BatchTemplate] isEqual:(rsUIIsChinese() ? @"模板" : @"Template")])
        return 2;
    BOOL (^choose)(NSPopUpButton *,NSInteger) = ^BOOL(NSPopUpButton *button, NSInteger index) {
        [button selectItemAtIndex:index];
        return [button sendAction:button.action to:button.target];
    };
    if (!choose(_format,RSStillWebP) || _quality.enabled ||
        ![_names.itemTitles isEqualToArray:@[@"001.webp",@"002.webp"]]) return 22;
    if (!choose(_format,RSStillWebPLossy) || !_quality.enabled) return 23;
    _quality.doubleValue = .48;
    if (!choose(_format,RSStillJPEG) || fabs(_quality.doubleValue-.9)>.001 ||
        !choose(_format,RSStillWebPLossy) || fabs(_quality.doubleValue-.48)>.001 ||
        !choose(_format,RSStillPNG) || _quality.enabled) return 24;
    if (!choose(_nameMode,BatchTemplate) || !_rule.enabled || _rule.delegate != self) return 3;
    NSNotification *changed = [NSNotification notificationWithName:NSControlTextDidChangeNotification
                                                             object:_rule];
    NSURL *folder = [NSURL fileURLWithPath:NSTemporaryDirectory() isDirectory:YES];
    NSString *text = @"青屿_{date}_{width}x{height}";
    _rule.stringValue = text;
    [_rule.delegate controlTextDidChange:changed];
    if (![_names.titleOfSelectedItem isEqual:@"青屿_20260203_1600x900_0001.png"] ||
        !choose(_names,1) || !choose(_rotation,1) || !choose(_size,1) || !choose(_format,1)) return 4;
    NSArray *edited = @[@"青屿_20260203_360x640_0001.jpg",@"青屿_20260203_31x15_0002.jpg"];
    if (![_names.itemTitles isEqualToArray:edited] || ![_naming.preview isEqualToArray:edited] ||
        _names.indexOfSelectedItem != 1 || ![_names.toolTip isEqual:edited[1]]) return 5;
    // The first source is rotated 90 degrees, the second is tiny. Fixed
    // dimensions describe the final axes and must apply to both sources.
    if (_size.numberOfItems != 8 || !_customBox.hidden || !choose(_size,BatchFixed1024) ||
        ![_names.itemTitles isEqualToArray:@[@"青屿_20260203_1024x768_0001.jpg",
                                              @"青屿_20260203_1024x768_0002.jpg"]] ||
        !choose(_size,BatchFixed1920) || ![_names.titleOfSelectedItem isEqual:@"青屿_20260203_1920x1080_0002.jpg"])
        return 30;
    if (!choose(_size,BatchCustom) || _customBox.hidden || !_sizeHint.hidden ||
        _customWidth.delegate != self || _customHeight.delegate != self ||
        !NSContainsRect(accessory.bounds,_customBox.frame) ||
        NSIntersectsRect(_customBox.frame,_tones.lastObject.frame) ||
        NSIntersectsRect(_customBox.frame,_includeMark.frame)) return 31;
    void (^type)(NSTextField *,NSString *) = ^(NSTextField *field,NSString *value) {
        field.stringValue = value;
        [field.delegate controlTextDidChange:[NSNotification notificationWithName:
            NSControlTextDidChangeNotification object:field]];
    };
    type(_customWidth,@" 901 ");
    type(_customHeight,@"603");
    if (![self panel:accessory validateURL:folder error:NULL] ||
        ![_names.itemTitles isEqualToArray:@[@"青屿_20260203_901x603_0001.jpg",
                                              @"青屿_20260203_901x603_0002.jpg"]]) return 32;
    RSBatchPreviewJob *old = [RSBatchPreviewJob new];
    atomic_init(&old->cancel,BatchWorking);
    _sampleJob = old;
    for (NSString *bad in @[@"",@"-1",@"0",@"1.5",@"65536",@"60000"]) {
        type(_customWidth,bad);
        NSError *problem = nil;
        if (_naming || _names.enabled || [self panel:accessory validateURL:folder error:&problem] ||
            !problem.localizedDescription.length || atomic_load(&old->cancel) != BatchCancelled || _sampleJob)
            return 33;
    }
    type(_customWidth,@"16384");
    type(_customHeight,@"1");
    if (!choose(_format,RSStillWebPLossy) || _naming || !choose(_format,RSStillWebP) ||
        !_naming || !choose(_format,RSStillJPEG)) return 34;
    type(_customHeight,@"0");
    if (_naming || !choose(_size,1) || !_customBox.hidden || _sizeHint.hidden ||
        ![_names.itemTitles isEqualToArray:edited]) return 35;
    if (gallery) {
        if (!choose(_nameMode,BatchSource) || ![_rule.stringValue isEqual:@"_processed"]) return 6;
        _rule.stringValue = @"_完成";
        [_rule.delegate controlTextDidChange:changed];
        if (![_names.itemTitles isEqualToArray:@[@"封面 A_完成_0001.jpg",@"封面 A_完成_0002.jpg"]] ||
            !choose(_nameMode,BatchTemplate) || ![_rule.stringValue isEqual:text]) return 7;
    }
    _rule.stringValue = @"../invalid";
    [_rule.delegate controlTextDidChange:changed];
    NSError *error = nil;
    if (_naming || _names.enabled || [self panel:accessory validateURL:folder error:&error] ||
        !error.localizedDescription.length) return 8;
    if (!choose(_nameMode,BatchNumbers) || ![self panel:accessory validateURL:folder error:NULL] ||
        !_names.enabled || _names.indexOfSelectedItem != 1 ||
        ![_names.itemTitles isEqualToArray:@[@"001.jpg",@"002.jpg"]]) return 9;
    return 0;
}
#endif

- (void)start:(NSArray<NSData *> *)sources planner:(RSPlanner)planner leaves:(NSArray<NSString *> *)leaves {
    atomic_init(&_cancel,BatchWorking);
    _queue = dispatch_queue_create("cc.alinko.rustshot.batch",DISPATCH_QUEUE_SERIAL);
    _planner = planner;
    _sources = sources;
    BOOL batch = sources.count > 1;
    _leaves = [leaves copy];
    [self progress:batch ? batchText(@"正在检查图片尺寸…",@"Checking image dimensions…") :
        batchText(@"正在准备分割预览…",@"Preparing split preview…")];
    dispatch_async(_queue, ^{
        @autoreleasepool {
            uint64_t remaining = 32000000;
            CGImageRef image = NULL;
            NSData *dimensions = nil;
            int result;
            @try {
                result = batch ? batchDimensions(sources,&self->_cancel,&dimensions) :
                    rustshot_decode_still(sources.firstObject,&remaining,&image);
            }
            @catch (NSException *error) { result = ToolInput; }
            id raster = CFBridgingRelease(image);
            dispatch_async(dispatch_get_main_queue(), ^{
                [self removeProgress];
                if (!batch) self->_sources = nil;
                if (atomic_load(&self->_cancel)) [self finish:ToolCancel at:nil];
                else if (result || (batch ? !dimensions : !raster)) [self finish:result ?: ToolInput at:nil];
                else {
                    @try {
                        self->_dimensions = dimensions;
                        if (batch) self->_moment = batchMoment();
                        [self choose:raster];
                    }
                    @catch (NSException *error) { [self finish:ToolInput at:nil]; }
                }
            });
        }
    });
}
@end

#ifdef RUSTSHOT_SMOKE
BOOL rsCheckAdjustmentSplit(id pixels, ToolSize expected) {
    return [[RSBatchPanel new] checkAdjustedSplit:pixels expected:expected];
}

int rustshot_batch_naming_controls_smoke(void) {
    @autoreleasepool {
        if (!NSThread.isMainThread || !NSApp) return 20;
        @try {
            int result = [[RSBatchPanel new] checkNaming:NO];
            if (result) return result;
            result = [[RSBatchPanel new] checkNaming:YES];
            if (!result) {
                puts("WebP batch controls preserved format, quality and output names.");
                puts("Batch exact sizes checked presets, custom dimensions, rotation and invalid input.");
            }
            return result ? 10+result : 0;
        } @catch (NSException *error) { return 21; }
    }
}
#endif

BOOL rsAdjustmentSplit(NSWindow *owner, id pixels, RSAdjustmentDone done) {
    if (!NSThread.isMainThread || !owner || owner.attachedSheet || !pixels || !done ||
        atomic_exchange(&batchBusy,true)) return NO;
    @try {
        RSBatchPanel *panel = [RSBatchPanel new];
        if (panel) {
            [panel splitAdjustment:pixels owner:owner done:done];
            return YES;
        }
    } @catch (NSException *error) {}
    atomic_store(&batchBusy,false);
    return NO;
}

int rustshot_batch_open(const RSBatchPart *parts, size_t count, RSPlanner planner, const void *names) {
    if (!NSThread.isMainThread) return 1;
    if (!count || count>RSMaxPieces || !parts || !planner) return 3;
    if (atomic_exchange(&batchBusy,true)) return 2;
    @autoreleasepool {
        @try {
            NSMutableArray *items = [NSMutableArray arrayWithCapacity:count];
            size_t remaining = 64*1024*1024;
            for (size_t i=0;i<count;i++) {
                size_t len = parts[i].len;
                if (!len || len > 32*1024*1024 || len > remaining || !parts[i].bytes) {
                    atomic_store(&batchBusy,false);
                    return 3;
                }
                remaining -= len;
                [items addObject:[NSData dataWithBytes:parts[i].bytes length:len]];
            }
            NSArray<NSString *> *leaves = (__bridge NSArray *)names;
            if (leaves) {
                if (![leaves isKindOfClass:NSArray.class] || leaves.count != count || count < 2) {
                    atomic_store(&batchBusy,false);
                    return 3;
                }
                for (NSString *leaf in leaves) {
                    if (![leaf isKindOfClass:NSString.class] || !leaf.length || leaf.length > 1024 ||
                        ![leaf isEqualToString:leaf.lastPathComponent]) {
                        atomic_store(&batchBusy,false);
                        return 3;
                    }
                }
            }
            [[RSBatchPanel new] start:items planner:planner leaves:leaves];
            return 0;
        } @catch (NSException *error) {
            atomic_store(&batchBusy,false);
            return 3;
        }
    }
}

// No windows, source files, system pasteboard or gallery writes in this test.
extern int rsSingleSharpenFixture(CGImageRef,ToolSize,RSImageEdits,uint16_t,id __strong *,NSData *__strong *);

static NSData *batchTestPixels(CGImageRef image, ToolSize size) {
    if (!image || CGImageGetWidth(image) != size.width || CGImageGetHeight(image) != size.height) return nil;
    CGContextRef ctx = newBitmap(size);
    if (!ctx) return nil;
    CGContextSetBlendMode(ctx,kCGBlendModeCopy);
    CGContextDrawImage(ctx,CGRectMake(0,0,size.width,size.height),image);
    CGContextFlush(ctx);
    NSData *rgba = [NSData dataWithBytes:CGBitmapContextGetData(ctx) length:size.width*size.height*4];
    CGContextRelease(ctx);
    return rgba;
}

static NSData *batchTestDecode(NSData *bytes, ToolSize size) {
    uint64_t remaining = 32000000;
    CGImageRef image = NULL;
    if (!bytes || rustshot_decode_still(bytes,&remaining,&image)) return nil;
    NSData *pixels = batchTestPixels(image,size);
    CGImageRelease(image);
    return pixels;
}

static BOOL batchTestSame(NSData *actual, NSData *expected) {
    if (!actual.length || actual.length != expected.length) return NO;
    const uint8_t *a = actual.bytes, *b = expected.bytes;
    for (NSUInteger i=0; i<actual.length; ++i)
        if (abs(a[i]-b[i]) > (i%4 == 3 ? 0 : 1)) return NO;
    return YES;
}

static NSData *batchEditedPixels(CGImageRef source, RSBatchOptions options, ToolSize expected,
                                 RSWatermark *mark, atomic_int *state) {
    CGImageRef frame = NULL;
    if (batchFrame(source,options,mark,state,&frame)) return nil;
    NSData *pixels = batchTestPixels(frame,expected);
    CGImageRelease(frame);
    return pixels;
}

static bool batchCancelDuringColor(void *context) {
    return ++*(int *)context >= 7;
}

// Asymmetric, odd-sized input. Each quarter has a distinct color and the
// lower half also distinguishes a premultiplied edge from a transparent one.
int rustshot_batch_edits_test(void) {
    @autoreleasepool {
        const uint8_t colors[4][4] = {{205,40,20,255},{35,180,40,255},{12,34,100,128},{0,0,0,0}};
        const unsigned from[4][4] = {{0,1,2,3},{2,0,3,1},{3,2,1,0},{1,3,0,2}};
        ToolSize original = {81,49};
        CGContextRef surface = newBitmap(original);
        if (!surface) return 1;
        uint8_t *base = CGBitmapContextGetData(surface);
        for (size_t y=0;y<49;++y) for (size_t x=0;x<81;++x)
            memcpy(base+(81*y+x)*4,colors[(y>=24 ? 2 : 0)+(x>=40)],4);
        id fixture = CFBridgingRelease(CGBitmapContextCreateImage(surface));
        CGContextRelease(surface);
        if (!fixture) return 2;
        atomic_int state;
        atomic_init(&state,BatchWorking);
        RSBatchOptions p = {.quality=.9};
        NSData *png = nil;
        if (batchEncode((__bridge CGImageRef)fixture,p,nil,&state,&png)) return 3;
        uint64_t remaining = 32000000;
        CGImageRef image = NULL;
        if (rustshot_decode_still(png,&remaining,&image)) return 4;
        @try {
            p.longest = 41;
            for (int turn=0;turn<4;++turn) for (unsigned flip=0;flip<4;++flip) {
                p.edits = (RSImageEdits){.turns=turn,.mirrorX=(flip&1)!=0,.mirrorY=(flip&2)!=0};
                ToolSize size = turn%2 ? (ToolSize){25,41} : (ToolSize){41,25};
                NSData *pixels = batchEditedPixels(image,p,size,nil,&state);
                if (!pixels) return 5;
                for (unsigned q=0;q<4;++q) {
                    unsigned x = size.width*(q&1 ? 3 : 1)/4, y = size.height*(q&2 ? 3 : 1)/4;
                    const uint8_t *pixel = (const uint8_t *)pixels.bytes+(y*size.width+x)*4;
                    for (int c=0;c<4;++c)
                        if (abs(pixel[c]-colors[from[turn][q^flip]][c])>2) return 10+4*turn+flip;
                }
                // The whole rotated source is stretched onto the final axes.
                // Check all four possible source corners, including alpha.
                RSBatchOptions exact = {.quality=.9,.exact=YES,.target={103,67},.edits=p.edits};
                NSData *scaled = batchEditedPixels(image,exact,exact.target,nil,&state);
                if (!scaled) return 41;
                const uint8_t *corner = (const uint8_t *)scaled.bytes+(16*103+25)*4;
                for (int c=0;c<4;++c)
                    if (abs(corner[c]-colors[from[turn][flip]][c])>2) return 42;
            }
            // A same-size PNG must not bypass color processing. Inversion
            // reflects premultiplied components about alpha, not 255.
            p.longest = 0;
            p.edits = (RSImageEdits){.invert=YES};
            NSData *inverted = batchEditedPixels(image,p,original,nil,&state);
            if (!inverted) return 26;
            const uint8_t *edge = (const uint8_t *)inverted.bytes+(81*37+17)*4;
            if (abs(edge[0]-116)>1 || abs(edge[1]-94)>1 || abs(edge[2]-28)>1 || edge[3]!=128 ||
                edge[40*4+3]) return 27;
            p.edits = (RSImageEdits){.brightness=20,.contrast=-50,.saturation=-100};
            NSData *tone = batchEditedPixels(image,p,original,nil,&state);
            const uint8_t *gray = tone.bytes;
            if (!gray || abs(gray[0]-152)>1 || gray[0]!=gray[1] || gray[1]!=gray[2] || gray[3]!=255) return 28;
            p.edits.saturation = 80;
            p.edits.grayscale = YES;
            if (!batchTestSame(batchEditedPixels(image,p,original,nil,&state),tone)) return 29;

            p.edits.turns = 1;
            p.edits.mirrorX = p.edits.invert = YES;
            p.longest = 41;
            p.sharpen = 100;
            ToolSize size = {25,41}, out = {0};
            id preview = nil, single = nil;
            NSData *batch = nil, *saved = nil;
            if (batchFirstPreview(png,p,&state,&preview,&out) || out.width!=25 || out.height!=41 ||
                batchEncode(image,p,nil,&state,&batch) ||
                rsSingleSharpenFixture(image,size,p.edits,p.sharpen,&single,&saved)) return 30;
            NSData *reference = batchTestDecode(batch,size);
            if (!batchTestSame(batchTestPixels((__bridge CGImageRef)preview,size),reference) ||
                !batchTestSame(batchTestPixels((__bridge CGImageRef)single,size),reference) ||
                !batchTestSame(batchTestDecode(saved,size),reference)) return 31;
            id logo = CFBridgingRelease(CGImageCreateWithImageInRect(image,CGRectMake(0,0,8,8)));
            RSWatermark *mark = rswMake(nil,logo,0,8,100,0,0,RSWTopLeft);
            if (!mark || batchEncode(image,p,mark,&state,&batch)) return 32;
            NSData *stamped = batchTestDecode(batch,size);
            if (!stamped) return 33;
            const uint8_t *logoPixel = (const uint8_t *)stamped.bytes+(25*3+3)*4;
            if (logoPixel[0]<190 || logoPixel[1]>60 || logoPixel[2]>45 || logoPixel[3]!=255 ||
                ((const uint8_t *)stamped.bytes)[(25*35+21)*4+3]) return 34;
            p.format = RSStillJPEG;
            NSData *white = batchEditedPixels(image,p,size,nil,&state);
            if (!white) return 35;
            const uint8_t *matte = (const uint8_t *)white.bytes+(25*35+21)*4;
            if (matte[0]!=255 || matte[1]!=255 || matte[2]!=255 || matte[3]!=255) return 36;
            int checks = 0;
            CGContextRef work = newBitmap(size);
            if (!work) return 37;
            int status = rsRenderAdjusted(work,image,p.edits,100,YES,&checks,batchCancelDuringColor);
            CGContextRelease(work);
            if (status != ToolCancel || checks != 7) return 38;
            p.edits.turns = 4;
            if (batchEncode(image,p,nil,&state,&batch) != ToolSizeError) return 39;
            p.edits = (RSImageEdits){.brightness=101};
            if (batchEncode(image,p,nil,&state,&batch) != ToolSizeError) return 40;
            return 0;
        } @finally { CGImageRelease(image); }
    }
}

int rustshot_batch_sharpen_test(void) {
    @autoreleasepool {
        ToolSize size = {512,32};
        CGContextRef ctx = newBitmap(size);
        if (!ctx) return 1;
        uint8_t *raw = CGBitmapContextGetData(ctx);
        for (unsigned y=0; y<size.height; ++y) for (unsigned x=0; x<size.width; ++x) {
            uint8_t *p = raw + (y*size.width+x)*4;
            p[3] = x<8 ? 0 : x<32 ? 128 : 255;
            p[0] = (x<256 ? 64 : 192)*p[3]/255;
            p[1] = (y<16 ? 80 : 140)*p[3]/255;
            p[2] = 34*p[3]/255;
        }
        id fixture = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
        CGContextRelease(ctx);
        if (!fixture) return 2;
        atomic_int state;
        atomic_init(&state,BatchWorking);
        NSData *png = nil;
        RSBatchOptions options = {.quality=.9};
        if (batchEncode((__bridge CGImageRef)fixture,options,nil,&state,&png)) return 3;
        // As in real use, all entry points start from the same decoded PNG.
        uint64_t remaining = 32000000;
        CGImageRef input = NULL;
        if (rustshot_decode_still(png,&remaining,&input)) return 3;
        __attribute__((objc_precise_lifetime)) id owner = CFBridgingRelease(input);
        if (!owner) return 3;
        int previous = 256;
        for (NSNumber *amount in @[@0,@25,@50,@100]) {
            options.sharpen = amount.unsignedShortValue;
            id single = nil, sample = nil;
            NSData *saved = nil, *batch = nil;
            ToolSize out = {0};
            if (rsSingleSharpenFixture(input,size,options.edits,options.sharpen,&single,&saved) ||
                batchFirstPreview(png,options,&state,&sample,&out) ||
                out.width != size.width || out.height != size.height ||
                batchEncode(input,options,nil,&state,&batch)) return 4;
            NSData *pixels = batchTestDecode(saved,size);
            if (!batchTestSame(batchTestPixels((__bridge CGImageRef)single,size),pixels) ||
                !batchTestSame(batchTestPixels((__bridge CGImageRef)sample,size),pixels) ||
                !batchTestSame(batchTestDecode(batch,size),pixels)) return 5;
            const uint8_t *p = pixels.bytes;
            if (p[3] || p[16*4+3] != 128 || p[255*4+3] != 255 ||
                abs(p[64*4+2]-34)>1 || abs(p[(24*512+64)*4+1]-140)>1) return 6;
            if (p[255*4] >= previous || (!options.sharpen && abs(p[255*4]-64)>1) ||
                (options.sharpen && p[256*4] <= 192)) return 7;
            previous = p[255*4];
        }
        // Scaling is done before sharpening in both paths. The watermark
        // editor receives this same final-size frame.
        options.longest = 256;
        ToolSize half = {256,16}, out = {0};
        id single = nil, sample = nil;
        NSData *saved = nil;
        CGImageRef base = NULL;
        if (rsSingleSharpenFixture(input,half,options.edits,100,&single,&saved) ||
            batchFirstPreview(png,options,&state,&sample,&out) ||
            out.width != half.width || out.height != half.height ||
            batchFrame(input,options,nil,&state,&base)) return 8;
        id held = CFBridgingRelease(base);
        NSData *pixels = batchTestPixels((__bridge CGImageRef)held,half);
        if (!batchTestSame(batchTestDecode(saved,half),pixels) ||
            !batchTestSame(batchTestPixels((__bridge CGImageRef)sample,half),pixels)) return 9;
        options.format = RSStillJPEG;
        if (batchFrame(input,options,nil,&state,&base)) return 10;
        held = CFBridgingRelease(base);
        pixels = batchTestPixels((__bridge CGImageRef)held,half);
        const uint8_t *p = pixels.bytes;
        if (!p || p[0] < 250 || p[1] < 250 || p[2] < 250 || p[3] != 255) return 11;
        options.sharpen = 201;
        if (batchEncode(input,options,nil,&state,&saved) != ToolSizeError ||
            rsSingleSharpenFixture(input,size,options.edits,201,&single,&saved) != ToolSizeError) return 12;
        atomic_store(&state,BatchCancelled);
        options.sharpen = 100;
        return batchFirstPreview(png,options,&state,&sample,&out) == ToolCancel ? 0 : 13;
    }
}

static int batchExport(NSArray<NSData *> *images, CGImageRef split, NSData *plan, RSBatchOptions options,
                       NSURL *destination, atomic_int *cancel) {
    return batchExportTo(images,split,plan,options,destination,cancel,NULL,NULL,nil,NULL,nil,nil);
}

enum { BatchRed, BatchWhite, BatchClear, BatchCyan };
static BOOL batchSample(NSData *encoded, size_t width, size_t height, int expected) {
    CGImageRef image = NULL;
    uint64_t remaining = 32000000;
    if (!encoded || rustshot_decode_still(encoded,&remaining,&image)) return NO;
    CGContextRef canvas = newBitmap((ToolSize){1,1});
    @try {
        if (!canvas || CGImageGetWidth(image) != width || CGImageGetHeight(image) != height) return NO;
        CGContextClearRect(canvas,CGRectMake(0,0,1,1));
        CGContextDrawImage(canvas,CGRectMake(0,0,1,1),image);
        const uint8_t *pixel = CGBitmapContextGetData(canvas);
        if (expected == BatchClear) return pixel[3] == 0;
        if (expected == BatchCyan) return pixel[0] < 40 && pixel[1] > 220 && pixel[2] > 220 && pixel[3] == 255;
        return pixel[0] > 220 && pixel[3] == 255 &&
            (expected == BatchWhite ? pixel[1] > 220 && pixel[2] > 220 : pixel[1] < 40 && pixel[2] < 40);
    } @finally {
        if (canvas) CGContextRelease(canvas);
        CGImageRelease(image);
    }
}

// Exercise the same frozen plans, worker and exclusive rename as the picker,
// using synthetic PNGs in a unique private folder. Never open UI or Finder.
static NSData *batchNamingFixture(ToolSize size, BOOL white) {
    CGContextRef ctx = newBitmap(size);
    if (!ctx) return nil;
    CGContextSetRGBFillColor(ctx,1,white,white,1);
    CGContextFillRect(ctx,CGRectMake(0,0,size.width,size.height));
    CGImageRef image = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!image) return nil;
    @try {
        atomic_int cancel;
        atomic_init(&cancel,BatchWorking);
        NSData *bytes = nil;
        int code = batchEncode(image,(RSBatchOptions){.quality=1},nil,&cancel,&bytes);
        return code ? nil : bytes;
    } @finally { CGImageRelease(image); }
}

int rustshot_batch_exact_test(void) {
    @autoreleasepool {
        NSData *white = batchNamingFixture((ToolSize){17,9},YES);
        NSData *red = batchNamingFixture((ToolSize){11,23},NO);
        if (!white || !red) return 1;
        NSArray *images = @[white,red];
        atomic_int state;
        atomic_init(&state,BatchWorking);
        NSData *sizes = nil;
        if (batchDimensions(images,&state,&sizes)) return 2;
        RSBatchOptions p = {.quality=.9,.exact=YES,.target=rustshot_batch_exact_size("84","47",2),
                            .edits={.turns=1,.mirrorX=YES}};
        RSBatchMoment moment = {2026,2,3,4,5,6,7};
        RSBatchNaming *rules = batchNames(sizes,p,BatchTemplate,@"W{width}_H{height}",nil,moment,NULL);
        if (![rules.preview isEqualToArray:@[@"W84_H47_0001.png",@"W84_H47_0002.png"]]) return 3;
        ToolSize output = {0};
        id sample = nil;
        if (batchFirstPreview(white,p,&state,&sample,&output) || output.width != 84 || output.height != 47 ||
            !batchTestPixels((__bridge CGImageRef)sample,output)) return 4;
        uint64_t remaining = 32000000;
        CGImageRef logo = NULL;
        if (rustshot_decode_still(red,&remaining,&logo)) return 5;
        RSWatermark *mark = rswMake(nil,CFBridgingRelease(logo),0,23,100,0,0,RSWTopLeft);
        if (!mark) return 6;
        char root[] = "/private/tmp/eaclip-exact-batch-XXXXXX";
        if (!mkdtemp(root)) return 7;
        NSURL *parent = [NSURL fileURLWithFileSystemRepresentation:root isDirectory:YES relativeToURL:nil];
        NSURL *folder = [parent URLByAppendingPathComponent:@"result" isDirectory:YES];
        NSURL *a = [folder URLByAppendingPathComponent:rules.preview[0]];
        NSURL *b = [folder URLByAppendingPathComponent:rules.preview[1]];
        @try {
            RSBatchOptions invalid = p;
            invalid.target = (ToolSize){8000,4000};
            if (batchExport(@[white,white,white,white,white,white,white,white,white],
                            NULL,nil,invalid,folder,&state) != ToolSizeError) return 8;
            invalid.target = (ToolSize){0,47};
            if (batchExport(images,NULL,nil,invalid,folder,&state) != ToolSizeError) return 9;
            invalid.target = (ToolSize){16384,1};
            invalid.format = RSStillWebPLossy;
            if (batchExport(images,NULL,nil,invalid,folder,&state) != ToolWebP) return 10;
            // Even a name with no size tokens cannot commit a stale size.
            RSBatchNaming *numbers = batchNames(sizes,p,BatchNumbers,@"",nil,moment,NULL);
            invalid = p;
            ++invalid.target.width;
            if (!numbers || batchExportTo(images,NULL,nil,invalid,folder,&state,NULL,NULL,
                nil,NULL,numbers,nil) != ToolInput) return 11;
            atomic_int *job = &state;
            int code = batchExportTo(images,NULL,nil,p,folder,job,NULL,NULL,mark,NULL,rules,
                ^(size_t done) { if (done == 1) batchClaim(job,BatchCancelled); });
            NSArray *after = [NSFileManager.defaultManager contentsOfDirectoryAtPath:parent.path error:NULL];
            if (code != ToolCancel || !after || after.count) return 12;
            atomic_store(&state,BatchWorking);
            if (batchExportTo(images,NULL,nil,p,folder,&state,NULL,NULL,mark,NULL,rules,nil)) return 13;
            NSData *rgba = batchTestDecode([NSData dataWithContentsOfURL:a],output);
            if (!rgba || !batchSample([NSData dataWithContentsOfURL:b],84,47,BatchRed)) return 14;
            const uint8_t *stamp = (const uint8_t *)rgba.bytes+(84*4+4)*4;
            const uint8_t *body = (const uint8_t *)rgba.bytes+(84*34+64)*4;
            if (stamp[0]<230 || stamp[1]>25 || stamp[2]>25 || stamp[3]!=255 ||
                body[0]<230 || body[1]<230 || body[2]<230 || body[3]!=255) return 15;
            return 0;
        } @catch (NSException *error) { return 16; }
        @finally {
            unlink(a.fileSystemRepresentation);
            unlink(b.fileSystemRepresentation);
            rmdir(folder.fileSystemRepresentation);
            rmdir(root);
        }
    }
}

int rustshot_batch_webp_test(void) {
    @autoreleasepool {
        char root[] = "/private/tmp/eaclip-webp-batch-XXXXXX";
        if (!mkdtemp(root)) return 1;
        NSURL *parent = [NSURL fileURLWithFileSystemRepresentation:root isDirectory:YES relativeToURL:nil];
        NSURL *batch = [parent URLByAppendingPathComponent:@"named" isDirectory:YES];
        NSURL *pieces = [parent URLByAppendingPathComponent:@"split" isDirectory:YES];
        NSURL *a = [batch URLByAppendingPathComponent:@"A_0001.webp"];
        NSURL *b = [batch URLByAppendingPathComponent:@"B_0002.webp"];
        NSURL *left = [pieces URLByAppendingPathComponent:@"001-r001-c001.webp"];
        NSURL *right = [pieces URLByAppendingPathComponent:@"002-r001-c002.webp"];
        CGContextRef canvas = newBitmap((ToolSize){64,32});
        CGImageRef source = NULL;
        atomic_int state;
        atomic_init(&state,BatchWorking);
        @try {
            if (!canvas) return 2;
            CGContextClearRect(canvas,CGRectMake(0,0,64,32));
            CGContextSetRGBFillColor(canvas,1,0,0,1);
            CGContextFillRect(canvas,CGRectMake(0,0,32,32));
            source = CGBitmapContextCreateImage(canvas);
            NSData *png = nil;
            if (!source || batchEncode(source,(RSBatchOptions){.quality=.9},nil,&state,&png)) return 3;
            NSData *red = batchNamingFixture((ToolSize){31,19},NO);
            if (!red) return 4;
            NSArray *images = @[png,red];
            RSBatchOptions options = {.format=RSStillWebPLossy,.quality=.88,
                .edits={.turns=1,.invert=YES}};
            NSData *sizes = nil;
            if (batchDimensions(images,&state,&sizes)) return 5;
            RSBatchNaming *rules = batchNames(sizes,options,BatchSource,@"",@[@"A.png",@"B.jpg"],
                (RSBatchMoment){2026,2,3,4,5,6,7},NULL);
            if (![rules.preview isEqualToArray:@[a.lastPathComponent,b.lastPathComponent]]) return 6;
            id sample = nil;
            ToolSize size = {0};
            if (batchFirstPreview(png,options,&state,&sample,&size) ||
                size.width != 32 || size.height != 64) return 7;
            atomic_int *token = &state;
            int cancelled = batchExportTo(images,NULL,nil,options,batch,token,NULL,NULL,nil,NULL,rules,
                ^(size_t done) { if (done == 1) batchClaim(token,BatchCancelled); });
            NSArray *after = [NSFileManager.defaultManager contentsOfDirectoryAtPath:parent.path error:NULL];
            if (cancelled != ToolCancel || !after || after.count) return 8;
            atomic_store(&state,BatchWorking);
            if (batchExportTo(images,NULL,nil,options,batch,&state,NULL,NULL,nil,NULL,rules,nil)) return 9;
            NSData *first = [NSData dataWithContentsOfURL:a];
            if (!batchTestSame(batchTestPixels((__bridge CGImageRef)sample,size),batchTestDecode(first,size)) ||
                !batchSample([NSData dataWithContentsOfURL:b],19,31,BatchCyan)) return 10;
            atomic_store(&state,BatchWorking);
            if (batchExportTo(images,NULL,nil,options,batch,&state,NULL,NULL,nil,NULL,rules,nil) != ToolExists ||
                ![first isEqual:[NSData dataWithContentsOfURL:a]]) return 11;
            atomic_store(&state,BatchWorking);
            RSCell cells[] = {{0,0,32,32,1,1},{32,0,32,32,1,2}};
            NSData *plan = [NSData dataWithBytes:cells length:sizeof cells];
            RSBatchOptions split = {.format=RSStillWebP,.quality=.9};
            if (batchExport(nil,source,plan,split,pieces,&state) ||
                !batchSample([NSData dataWithContentsOfURL:left],32,32,BatchRed) ||
                !batchSample([NSData dataWithContentsOfURL:right],32,32,BatchClear)) return 12;
            return 0;
        } @catch (NSException *error) { return 13; }
        @finally {
            if (source) CGImageRelease(source);
            if (canvas) CGContextRelease(canvas);
            for (NSURL *file in @[a,b,left,right]) unlink(file.fileSystemRepresentation);
            rmdir(batch.fileSystemRepresentation);
            rmdir(pieces.fileSystemRepresentation);
            rmdir(root);
        }
    }
}

int rustshot_batch_naming_test(void) {
    @autoreleasepool {
        NSData *red = batchNamingFixture((ToolSize){7,3},NO);
        NSData *white = batchNamingFixture((ToolSize){4,9},YES);
        if (!red || !white) return 1;
        NSArray *images = @[red,white];
        RSBatchMoment moment = {2026,2,3,4,5,6,7};
        RSBatchOptions options = {.format=RSStillJPEG,.quality=1,.longest=4,.edits={.turns=1}};
        atomic_int state;
        atomic_init(&state,BatchWorking);
        NSData *sizes = nil;
        if (batchDimensions(images,&state,&sizes)) return 2;
        NSString *text = @"青屿_{date:yyyy-MM-dd}_{time}_{width}x{height}";
        NSArray *expected = @[@"青屿_2026-02-03_040506007_2x4_0001.jpg",
                              @"青屿_2026-02-03_040506007_4x2_0002.jpg"];
        RSBatchNaming *rules = batchNames(sizes,options,BatchTemplate,text,nil,moment,NULL);
        if (![rules.preview isEqualToArray:expected] ||
            ![batchNames(sizes,options,BatchNumbers,@"",nil,moment,NULL).preview
                isEqualToArray:@[@"001.jpg",@"002.jpg"]]) return 3;
        NSArray *leaves = @[@"海报 A.v2.png",@"海报 A.v2.png"];
        RSBatchOptions png = {.quality=1};
        RSBatchNaming *source = batchNames(sizes,png,BatchSource,@"_成品",leaves,moment,NULL);
        NSArray *originals = @[@"海报 A.v2_成品_0001.png",@"海报 A.v2_成品_0002.png"];
        if (![source.preview isEqualToArray:originals] ||
            ![batchNames(sizes,png,BatchSource,@"",leaves,moment,NULL).preview.firstObject
                isEqual:@"海报 A.v2_0001.png"] ||
            batchNames(sizes,png,BatchSource,@"",nil,moment,NULL) ||
            batchNames(sizes,png,BatchSource,@"",@[@"one.png",@"../two.png"],moment,NULL)) return 4;
        for (NSString *bad in @[@"../escape",@"\\server",@"a/b",@".hidden",@"{bad}",@"OneDrive"]) {
            NSString *error = nil;
            if (batchNames(sizes,png,BatchTemplate,bad,nil,moment,&error) || !error.length) return 5;
        }
        char root[] = "/private/tmp/eaclip-batch-names-XXXXXX";
        if (!mkdtemp(root)) return 6;
        NSURL *parent = [NSURL fileURLWithFileSystemRepresentation:root isDirectory:YES relativeToURL:nil];
        NSURL *folder = [parent URLByAppendingPathComponent:@"named" isDirectory:YES];
        NSURL *other = [parent URLByAppendingPathComponent:@"sources" isDirectory:YES];
        NSURL *a = [folder URLByAppendingPathComponent:expected[0]];
        NSURL *b = [folder URLByAppendingPathComponent:expected[1]];
        NSURL *c = [other URLByAppendingPathComponent:originals[0]];
        NSURL *d = [other URLByAppendingPathComponent:originals[1]];
        @try {
            NSURL *recovery = nil;
            RSBatchNaming *bad = batchNames(sizes,options,BatchTemplate,text,nil,moment,NULL);
            bad.preview = @[@"same.jpg",@"SAME.jpg"];
            if (batchExportTo(images,NULL,nil,options,folder,&state,NULL,&recovery,nil,NULL,bad,nil)
                != ToolExists) return 7;
            bad.preview = @[expected[0],@"../unsafe.jpg"];
            if (batchExportTo(images,NULL,nil,options,folder,&state,NULL,&recovery,nil,NULL,bad,nil)
                != ToolInput) return 8;
            // A stale second name must roll back the already written first file.
            bad.preview = @[expected[0],@"wrong-size_0002.jpg"];
            if (batchExportTo(images,NULL,nil,options,folder,&state,NULL,&recovery,nil,NULL,bad,nil)
                != ToolInput || recovery) return 9;
            atomic_int *job = &state;
            __block BOOL stopped = NO;
            int code = batchExportTo(images,NULL,nil,options,folder,job,NULL,&recovery,nil,NULL,rules,
                ^(size_t done) { if (done == 1) stopped = batchClaim(job,BatchCancelled); });
            NSArray *afterCancel = [NSFileManager.defaultManager contentsOfDirectoryAtPath:parent.path error:NULL];
            if (code != ToolCancel || !stopped || recovery || !afterCancel || afterCancel.count) return 10;
            atomic_store(&state,BatchWorking);
            if (batchExportTo(images,NULL,nil,options,folder,&state,NULL,&recovery,nil,NULL,rules,nil))
                return 11;
            NSData *first = [NSData dataWithContentsOfURL:a];
            if (!batchSample(first,2,4,BatchRed) ||
                !batchSample([NSData dataWithContentsOfURL:b],4,2,BatchWhite)) return 12;
            atomic_store(&state,BatchWorking);
            if (batchExportTo(images,NULL,nil,png,folder,&state,NULL,&recovery,nil,NULL,source,nil)
                != ToolExists || recovery || ![[NSData dataWithContentsOfURL:a] isEqual:first]) return 13;
            atomic_store(&state,BatchWorking);
            if (batchExportTo(images,NULL,nil,png,other,&state,NULL,&recovery,nil,NULL,source,nil) ||
                !batchSample([NSData dataWithContentsOfURL:c],7,3,BatchRed) ||
                !batchSample([NSData dataWithContentsOfURL:d],4,9,BatchWhite)) return 14;
            return [NSFileManager.defaultManager contentsOfDirectoryAtPath:parent.path error:NULL].count == 2 ? 0 : 15;
        } @catch (NSException *error) { return 16; }
        @finally {
            for (NSURL *file in @[a,b,c,d]) unlink(file.fileSystemRepresentation);
            rmdir(folder.fileSystemRepresentation);
            rmdir(other.fileSystemRepresentation);
            rmdir(root);
        }
    }
}

int rustshot_batch_test(RSPlanner planner) {
    @autoreleasepool {
        char root[PATH_MAX];
        if (!realpath(NSTemporaryDirectory().fileSystemRepresentation,root)) return 1;
        NSURL *parent = [[NSURL fileURLWithFileSystemRepresentation:root isDirectory:YES relativeToURL:nil]
                         URLByAppendingPathComponent:NSUUID.UUID.UUIDString isDirectory:YES];
        if (mkdir(parent.fileSystemRepresentation,0700)) return 2;
        NSURL *folder = [parent URLByAppendingPathComponent:@"split" isDirectory:YES];
        NSURL *other = [parent URLByAppendingPathComponent:@"batch" isDirectory:YES];
        NSURL *edited = [parent URLByAppendingPathComponent:@"edited" isDirectory:YES];
        NSURL *one = [folder URLByAppendingPathComponent:@"001-r001-c001.png"];
        NSURL *two = [folder URLByAppendingPathComponent:@"002-r001-c002.png"];
        NSURL *a = [other URLByAppendingPathComponent:@"001.jpg"];
        NSURL *b = [other URLByAppendingPathComponent:@"002.jpg"];
        NSURL *c = [edited URLByAppendingPathComponent:@"001.jpg"];
        NSURL *d = [edited URLByAppendingPathComponent:@"002.jpg"];
        CGContextRef context = newBitmap((ToolSize){7,3});
        CGImageRef image = NULL;
        atomic_int cancel;
        atomic_init(&cancel,BatchWorking);
        @try {
            if (!context) return 3;
            CGContextClearRect(context,CGRectMake(0,0,7,3));
            CGContextSetRGBFillColor(context,1,0,0,1);
            CGContextFillRect(context,CGRectMake(0,0,3,3));
            image = CGBitmapContextCreateImage(context);
            if (!image) return 4;
            RSCell cells[2] = {0};
            if (planner(7,3,0,"2","1",cells,2) != 2 || cells[1].width != 4) return 5;
            NSData *plan = [NSData dataWithBytes:cells length:sizeof(cells)];
            RSBatchOptions png = {.quality=1}, jpg = {.format=RSStillJPEG,.quality=.88,.longest=3};
            struct stat identity;
            RSBatchOptions invalidSplit = png;
            invalidSplit.edits.mirrorY = YES;
            if (batchExport(nil,image,plan,invalidSplit,folder,&cancel) != ToolInput ||
                [NSFileManager.defaultManager fileExistsAtPath:folder.path]) return 21;
            invalidSplit = (RSBatchOptions){.quality=1,.exact=YES,.target={100,50}};
            if (batchExport(nil,image,plan,invalidSplit,folder,&cancel) != ToolInput ||
                [NSFileManager.defaultManager fileExistsAtPath:folder.path]) return 22;
            if (batchExportTo(nil,image,plan,png,folder,&cancel,&identity,NULL,nil,NULL,nil,nil) ||
                !currentToolPath(folder,YES,&identity)) return 6;
            if (batchClaim(&cancel,BatchCancelled) || atomic_load(&cancel) != BatchPublishing) return 16;
            NSData *red = [NSData dataWithContentsOfURL:one];
            NSData *clear = [NSData dataWithContentsOfURL:two];
            if (!batchSample(red,3,3,BatchRed) || !batchSample(clear,4,3,BatchClear)) return 7;
            // Logo-only construction requires no AppKit text system or window.
            // A PNG preserves the transparent source while JPEG is white before
            // applying the same red watermark at its final, reduced dimensions.
            id logo = CFBridgingRelease(CGImageCreateWithImageInRect(image,CGRectMake(0,0,3,3)));
            id blank = CFBridgingRelease(CGImageCreateWithImageInRect(image,CGRectMake(3,0,4,3)));
            RSWatermark *mark = rswMake(nil,logo,0,3,100,0,0,RSWTile);
            if (!blank || !mark || rswMake(nil,blank,0,3,100,0,0,RSWTile)) return 18;
            NSData *marked = nil;
            atomic_store(&cancel,BatchWorking);
            if (batchEncode((__bridge CGImageRef)blank,png,mark,&cancel,&marked) ||
                !batchSample(marked,4,3,BatchClear) ||
                batchEncode((__bridge CGImageRef)blank,jpg,mark,&cancel,&marked) ||
                !batchSample(marked,3,2,BatchRed)) return 19;
            png.sharpen = jpg.sharpen = 100;
            if (batchEncode((__bridge CGImageRef)blank,png,mark,&cancel,&marked) ||
                !batchSample(marked,4,3,BatchClear) ||
                batchEncode((__bridge CGImageRef)blank,jpg,mark,&cancel,&marked) ||
                !batchSample(marked,3,2,BatchRed)) return 20;
            atomic_store(&cancel,BatchWorking);
            if (batchExport(nil,image,plan,png,folder,&cancel) != ToolExists ||
                ![[NSData dataWithContentsOfURL:one] isEqual:red]) return 8;
            atomic_store(&cancel,BatchWorking);
            if (!batchClaim(&cancel,BatchCancelled) || batchClaim(&cancel,BatchPublishing)) return 17;
            if (batchExport(@[red,clear],NULL,nil,jpg,other,&cancel) != ToolCancel) return 9;
            atomic_store(&cancel,BatchWorking);
            if (!batchExport(@[red,[NSData data]],NULL,nil,jpg,other,&cancel) ||
                [NSFileManager.defaultManager fileExistsAtPath:other.path]) return 10;
            if (batchExport(@[clear,red],NULL,nil,jpg,other,&cancel)) return 11;
            if (currentToolPath(other,YES,&identity)) return 15;
            if (!batchSample([NSData dataWithContentsOfURL:a],3,2,BatchWhite) ||
                !batchSample([NSData dataWithContentsOfURL:b],3,3,BatchRed)) return 12;
            atomic_store(&cancel,BatchWorking);
            jpg.edits = (RSImageEdits){.turns=1,.mirrorX=YES,.invert=YES};
            if (batchExport(@[clear,red],NULL,nil,jpg,edited,&cancel) ||
                !batchSample([NSData dataWithContentsOfURL:c],2,3,BatchWhite) ||
                !batchSample([NSData dataWithContentsOfURL:d],3,3,BatchCyan)) return 22;
            return [NSFileManager.defaultManager contentsOfDirectoryAtPath:parent.path error:NULL].count == 3 ? 0 : 13;
        } @catch (NSException *error) {
            return 14;
        } @finally {
            if (context) CGContextRelease(context);
            if (image) CGImageRelease(image);
            for (NSURL *file in @[one,two,a,b,c,d]) unlink(file.fileSystemRepresentation);
            rmdir(edited.fileSystemRepresentation);
            rmdir(folder.fileSystemRepresentation);
            rmdir(other.fileSystemRepresentation);
            rmdir(parent.fileSystemRepresentation);
        }
    }
}
