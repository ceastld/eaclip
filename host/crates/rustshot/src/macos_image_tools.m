// Local, static ImageIO sources only. The Rust planner validates and positions
// every image before any full-size output bitmap or destination is created.
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import "macos_image_adjust.h"
#import "macos_gallery_gif.h"
#import "macos_language.h"
#include <limits.h>
#include <math.h>
#include <stdlib.h>
#include <errno.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdio.h>
#include <sys/stat.h>
#include <unistd.h>

extern void rustshot_gallery_saved_if_current(NSURL *, uint64_t, uint64_t);

typedef struct { uint32_t x, y, width, height; } ToolPlacement;
typedef bool (*Planner)(const ToolSize *, size_t, uint32_t, uint32_t, uint32_t, uint32_t, uint32_t,
                        ToolPlacement *, ToolSize *);
typedef struct {
    uint32_t mode, columns, gap;
    double seconds;
    uint32_t colors, sizing, alignment, background, filter;
} ToolOptions;
enum { RSVertical, RSHorizontal, RSGrid, RSLongImage, RSAnimation, RSPdf };

NSString *rsImageToolError(int status) {
    if (!rsUIIsChinese()) {
        switch (status) {
            case ToolCount: return @"Select 2 to 4096 local still images.";
            case ToolPdfCount: return @"Select 1 to 128 local still images.";
            case ToolPdfSize: return @"PDF pages are limited to 32 megapixels each and 256 megapixels in total.";
            case ToolInput: return @"Could not open a local still image. Check the format and make sure it is available offline.";
            case ToolSizeError: return @"Input and output are each limited to 32 megapixels and 65535 pixels per side. All GIF frames count toward the limit.";
            case ToolExists: return @"The file already exists. Choose another name.";
            case ToolOutputLimit: return @"The file exceeds 64 MiB. Reduce its dimensions or use JPEG.";
            default: return @"Could not export the image. Check the destination and available space.";
        }
    }
    switch (status) {
        case ToolCount: return @"请选择 2 至 4096 张本地静态图片。";
        case ToolPdfCount: return @"请选择 1 至 128 张本地静态图片。";
        case ToolPdfSize: return @"PDF 每页最多 3200 万像素，全部图片合计最多 2.56 亿像素。";
        case ToolInput: return @"无法打开图片，请检查文件是否已下载到本地、格式是否受支持，且不是动图或多页文件。";
        case ToolSizeError: return @"图片过大。输入和输出各限 3200 万像素，单边最多 65535 像素。GIF 按全部帧合计。";
        case ToolExists: return @"文件已存在，请选择其他文件名。";
        case ToolOutputLimit: return @"文件超过 64 MiB，请减小尺寸或改用 JPEG。";
        default: return @"图片导出失败，请检查可用空间和文件夹的写入权限。";
    }
}

// Managed history inputs are already checked snapshots. Never re-open their
// original paths, materialize temporary input files or stage a pasteboard.
typedef struct { const uint8_t *bytes; size_t len; } RSHistoryBytes;
@interface RSHistoryImage : NSObject
@property(nonatomic,strong) NSData *data;
@property(nonatomic,strong) id preview;
@property(nonatomic) NSUInteger index;
@property(nonatomic,copy) NSString *title;
@end
@implementation RSHistoryImage
@end

static int decodeStaticImage(CGImageSourceRef source, ToolLimits limits, uint64_t *remaining,
                             NSMutableArray *images, ToolSize *size, RSHistoryImage *preview) {
    if (!source) return ToolInput;
    if (CGImageSourceGetCount(source) != 1) return ToolInput;
    NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
    uint64_t w = [props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedLongLongValue];
    uint64_t h = [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedLongLongValue];
    if (!w || !h || w > limits.side || h > limits.side || w * h > *remaining || w * h > 32000000)
        return ToolSizeError;
    NSDictionary *options = @{
        (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(preview ? MIN(64,MAX(w,h)) : MAX(w,h)),
        (__bridge NSString *)kCGImageSourceShouldCacheImmediately: @YES
    };
    CGImageRef image = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)options);
    if (!image) return ToolInput;
    id pixels = CFBridgingRelease(image);
    size_t width = CGImageGetWidth((__bridge CGImageRef)pixels), height = CGImageGetHeight((__bridge CGImageRef)pixels);
    if (!width || !height || CGImageSourceGetStatus(source) != kCGImageStatusComplete) return ToolInput;
    if (preview) {
        if (width > 64 || height > 64) return ToolSizeError;
        preview.preview = pixels;
        NSInteger orientation = [props[(__bridge NSString *)kCGImagePropertyOrientation] integerValue];
        BOOL rotated = orientation >= 5 && orientation <= 8;
        preview.title = [NSString stringWithFormat:rsUIIsChinese() ? @"图片 %lu    %llu × %llu px" : @"Image %lu    %llu × %llu px",
            (unsigned long)preview.index + 1, (unsigned long long)(rotated ? h : w),
            (unsigned long long)(rotated ? w : h)];
    } else {
        if (width * height != w * h) return ToolInput;
        *size = (ToolSize){(uint32_t)width, (uint32_t)height};
        [images addObject:pixels];
    }
    *remaining -= w * h;
    return ToolOK;
}

static BOOL sameCollageFile(const struct stat *a, const struct stat *b) {
    return a->st_dev == b->st_dev && a->st_ino == b->st_ino && a->st_size == b->st_size &&
        a->st_mtimespec.tv_sec == b->st_mtimespec.tv_sec && a->st_mtimespec.tv_nsec == b->st_mtimespec.tv_nsec &&
        a->st_ctimespec.tv_sec == b->st_ctimespec.tv_sec && a->st_ctimespec.tv_nsec == b->st_ctimespec.tv_nsec;
}

static int readStampedImage(id input, ToolLimits limits, uint64_t *remaining,
                            NSMutableArray *images, ToolSize *size, struct stat *stamp) {
    if ([input isKindOfClass:RSHistoryImage.class]) {
        RSHistoryImage *item = input;
        CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)item.data,NULL);
        if (!source) return ToolInput;
        @try {
            return decodeStaticImage(source,limits,remaining,images,size,images ? nil : item);
        } @finally { CFRelease(source); }
    }
    NSURL *url = input;
    if (!url.isFileURL) return ToolInput;
    int fd = gLocal(url.path, NO);
    if (fd < 0) return ToolInput;
    struct stat st;
    NSData *data = nil;
    @try {
        if (fstat(fd,&st) || st.st_size <= 0 || st.st_size > 128000000 + 1024*1024) return ToolInput;
        NSFileHandle *file = [[NSFileHandle alloc] initWithFileDescriptor:fd closeOnDealloc:NO];
        data = [file readDataUpToLength:(NSUInteger)st.st_size error:NULL];
        if (data.length != (NSUInteger)st.st_size) return ToolInput;
        if (stamp && (fstat(fd,stamp) || !sameCollageFile(&st,stamp))) return ToolInput;
    } @finally { close(fd); }
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
    if (!source) return ToolInput;
    @try {
        return decodeStaticImage(source,limits,remaining,images,size,nil);
    } @finally {
        CFRelease(source);
    }
}

static int readStaticImage(id input, ToolLimits limits, uint64_t *remaining,
                           NSMutableArray *images, ToolSize *size) {
    return readStampedImage(input,limits,remaining,images,size,NULL);
}

int rsToolLoadStill(id input, ToolLimits limits, uint64_t *remaining, CGImageRef *out) {
    if (!out) return ToolInput;
    *out = NULL;
    if (!input || !remaining) return ToolInput;
    @autoreleasepool {
        @try {
            NSMutableArray *images = [NSMutableArray arrayWithCapacity:1];
            uint64_t budget = MIN(*remaining,limits.pixels);
            uint64_t available = budget;
            ToolSize size;
            int status = readStaticImage(input,limits,&available,images,&size);
            if (status) return status;
            if (images.count != 1 || available >= budget) return ToolInput;
            *out = CGImageRetain((__bridge CGImageRef)images.firstObject);
            *remaining -= budget - available;
            return ToolOK;
        } @catch (NSException *error) { return ToolInput; }
    }
}

int rustshot_decode_still(NSData *data, uint64_t *remaining, CGImageRef *out) {
    if (!out) return ToolInput;
    *out = NULL;
    if (!data.length || data.length > 128000000 + 1024*1024) return ToolInput;
    RSHistoryImage *source = [RSHistoryImage new];
    source.data = data;
    return rsToolLoadStill(source,(ToolLimits){1,32000000,65535},remaining,out);
}

static int encodeImageGIF(NSArray *images, ToolOptions options, ToolSize canvas,
                          const ToolPlacement *positions, int directory, const char *leaf,
                          atomic_bool *cancel, struct stat *sealed) {
    if (!isfinite(options.seconds) || options.seconds < .1 || options.seconds > 2) return ToolInput;
    RSGifSpec spec = {canvas.width,canvas.height,(uint32_t)images.count,options.colors,
                      (uint32_t)llround(options.seconds*60000),0};
    int fd = openat(directory,leaf,O_CREAT|O_EXCL|O_NOFOLLOW|O_CLOEXEC|O_WRONLY,0600);
    if (fd < 0) return ToolSave;
    @try {
        if (fstat(fd,sealed)) return ToolSave;
        bool ok = rsgWriteGIF(fd,spec,^bool(uint32_t i, uint8_t *rgba) {
            if (atomic_load(cancel) || i >= images.count) return false;
            ToolPlacement p = positions[i];
            CGRect rect = CGRectMake(p.x,canvas.height-p.y-p.height,p.width,p.height);
            return rsgDrawGIF(spec,rgba,(__bridge CGImageRef)images[i],rect);
        },^bool(uint32_t completed) { return !atomic_load(cancel); });
        if (atomic_load(cancel)) return ToolCancel;
        return ok && !fsync(fd) && !fstat(fd,sealed) ? ToolOK : ToolSave;
    } @finally { close(fd); }
}

#import "macos_image_tools_collage.h"

static int encodeImages(CGImageRef image, NSURL *file, atomic_bool *cancel) {
    if (atomic_load(cancel)) return ToolCancel;
    if (!image) return ToolInput;
    CGImageDestinationRef destination = CGImageDestinationCreateWithURL((__bridge CFURLRef)file,
        CFSTR("public.png"), 1, NULL);
    if (!destination) return ToolSave;
    @try {
        CGImageDestinationAddImage(destination, image, NULL);
        return CGImageDestinationFinalize(destination) ? ToolOK : ToolSave;
    } @finally {
        CFRelease(destination);
    }
}

// The PDF path never builds a stitched bitmap. One oriented image per page
// allows mixed aspect ratios and bounds the live decode to a single raster.
static int encodePdf(NSArray *sources, NSURL *file, ToolLimits limits,
                     NSUInteger paper, CGFloat margin, atomic_bool *cancel) {
    if (paper > 2 || !isfinite(margin) || margin < 0 || margin > 72) return ToolInput;
    CGContextRef pdf = CGPDFContextCreateWithURL((__bridge CFURLRef)file, NULL, NULL);
    if (!pdf) return ToolSave;
    uint64_t remaining = limits.pixels;
    @try {
        for (id source in sources) {
            @autoreleasepool {
                if (atomic_load(cancel)) return ToolCancel;
                NSMutableArray *page = [NSMutableArray arrayWithCapacity:1];
                ToolSize size = {0};
                int result = readStaticImage(source,limits,&remaining,page,&size);
                if (result) return result == ToolSizeError ? ToolPdfSize : result;
                if (atomic_load(cancel)) return ToolCancel;
                CGFloat w = size.width, h = size.height;
                CGSize sheet;
                if (paper == 0) {
                    CGFloat factor = MIN(1.,(14400.-2*margin)/MAX(w,h));
                    sheet = CGSizeMake(w*factor+2*margin,h*factor+2*margin);
                } else {
                    sheet = paper == 1 ? CGSizeMake(595.276,841.890) : CGSizeMake(612,792);
                    if (w > h) sheet = CGSizeMake(sheet.height,sheet.width);
                }
                CGRect box = (CGRect){CGPointZero,sheet};
                CGFloat scale = MIN((sheet.width-2*margin)/w,(sheet.height-2*margin)/h);
                CGRect dest = CGRectMake((sheet.width-w*scale)/2,(sheet.height-h*scale)/2,
                                         w*scale,h*scale);
                NSDictionary *settings = @{(__bridge NSString *)kCGPDFContextMediaBox:
                    [NSData dataWithBytes:&box length:sizeof(box)]};
                CGPDFContextBeginPage(pdf,(__bridge CFDictionaryRef)settings);
                CGContextSetRGBFillColor(pdf,1,1,1,1);
                CGContextFillRect(pdf,box);
                CGContextDrawImage(pdf,dest,(__bridge CGImageRef)page.firstObject);
                CGPDFContextEndPage(pdf);
            }
        }
    } @finally {
        CGPDFContextClose(pdf);
        CGContextRelease(pdf);
    }
    if (atomic_load(cancel)) return ToolCancel;
    CGPDFDocumentRef doc = CGPDFDocumentCreateWithURL((__bridge CFURLRef)file);
    if (!doc) return ToolSave;
    BOOL complete = CGPDFDocumentGetNumberOfPages(doc) == sources.count;
    for (size_t i=1; complete && i<=sources.count; ++i) {
        CGPDFPageRef page = CGPDFDocumentGetPage(doc,i);
        complete = page && !CGRectIsEmpty(CGPDFPageGetBoxRect(page,kCGPDFMediaBox));
    }
    CGPDFDocumentRelease(doc);
    return complete ? ToolOK : ToolSave;
}

// One session exports once. Before the final rename, true means cancellation.
// After publication claims the same flag, the worker never polls it again
// and a late menu click must not announce cancellation.
static bool retireImageExport(atomic_bool *retired) {
    return !atomic_exchange(retired,true);
}

static int publishImageFile(int staging, const char *name, int directory, const char *leaf,
                            atomic_bool *retired) {
    if (!retireImageExport(retired)) return ToolCancel;
    if (renameatx_np(staging,name,directory,leaf,RENAME_EXCL))
        return errno == EEXIST ? ToolExists : ToolSave;
    return ToolOK;
}

static int exportImagesTo(NSArray *urls, NSURL *target, ToolOptions options,
                          Planner planner, ToolLimits limits, atomic_bool *cancel, struct stat *published,
                          RSCollage *preview) {
    BOOL pdf = options.mode == RSPdf;
    if (pdf && (!urls.count || urls.count > 128)) return ToolPdfCount;
    if (!pdf && (urls.count < 2 || urls.count > limits.items)) return ToolCount;
    if (atomic_load(cancel)) return ToolCancel;
    struct stat st;
    if (!target.isFileURL || !gPathOK(target.path)) return ToolSave;
    int dir = gLocal(target.URLByDeletingLastPathComponent.path, YES);
    if (dir < 0) return ToolSave;
    struct stat destination;
    int error = fstat(dir,&destination);
    close(dir);
    if (error) return ToolSave;
    if (!lstat(target.fileSystemRepresentation, &st)) return ToolExists;
    if (errno != ENOENT) return ToolSave;
    NSMutableArray *images = nil;
    NSMutableData *cells = nil;
    ToolSize canvas = {0};
    if (options.mode == RSAnimation) {
        images = [NSMutableArray arrayWithCapacity:urls.count];
        cells = [NSMutableData dataWithLength:urls.count*sizeof(ToolPlacement)];
        int status = planImages(urls,options,planner,limits,cancel,images,cells.mutableBytes,&canvas,NULL);
        if (status) return status;
    } else if (!pdf && (![preview matches:urls options:options] || ![preview unchanged:cancel])) {
        return atomic_load(cancel) ? ToolCancel : ToolInput;
    }
    NSURL *parent = target.URLByDeletingLastPathComponent;
    NSString *name = [@".eaclip-images-" stringByAppendingString:NSUUID.UUID.UUIDString];
    NSURL *folder = [parent URLByAppendingPathComponent:name isDirectory:YES];
    dir = gLocal(parent.path,YES);
    if (dir < 0) return ToolSave;
    NSString *filename = target.lastPathComponent;
    NSURL *file = [folder URLByAppendingPathComponent:filename];
    int staging = -1;
    const char *leaf = filename.fileSystemRepresentation;
    const char *stage = name.fileSystemRepresentation;
    struct stat sealed = {0};
    @try {
        if (fstat(dir,&st) || st.st_dev != destination.st_dev || st.st_ino != destination.st_ino ||
            mkdirat(dir,stage,0700)) return ToolSave;
        staging = gChild(dir,stage,YES);
        if (staging < 0 || fstat(staging,&st) || !currentToolPath(folder,YES,&st)) return ToolSave;
        int status = pdf ? encodePdf(urls,file,limits,options.columns,options.gap,cancel)
            : options.mode == RSAnimation ? encodeImageGIF(images,options,canvas,cells.bytes,staging,leaf,cancel,&sealed)
            : encodeImages((__bridge CGImageRef)preview.pixels,file,cancel);
        if (status) return status;
        if (atomic_load(cancel)) return ToolCancel;
        // Also protect an existing destination created while encoding.
        if (!currentToolPath(parent,YES,&destination) || !currentToolPath(folder,YES,&st) ||
            fstatat(staging,leaf,&st,AT_SYMLINK_NOFOLLOW) || !S_ISREG(st.st_mode) ||
            st.st_nlink != 1 || !st.st_size) return ToolSave;
        if (options.mode == RSAnimation && (st.st_ino != sealed.st_ino ||
            st.st_dev != sealed.st_dev || st.st_size != sealed.st_size)) return ToolSave;
        if (preview && ![preview unchanged:cancel]) return atomic_load(cancel) ? ToolCancel : ToolInput;
        status = publishImageFile(staging,leaf,dir,leaf,cancel);
        if (status) return status;
        if (!currentToolPath(target,NO,&st)) return ToolSave;
        if (published) *published = st;
        return ToolOK;
    } @finally {
        if (staging >= 0) {
            struct stat remaining;
            if (options.mode != RSAnimation ||
                (!fstatat(staging,leaf,&remaining,AT_SYMLINK_NOFOLLOW) &&
                remaining.st_dev == sealed.st_dev && remaining.st_ino == sealed.st_ino))
                unlinkat(staging,leaf,0);
            close(staging);
            unlinkat(dir,stage,AT_REMOVEDIR);
        }
        close(dir);
    }
}

static atomic_bool toolsBusy;
bool rustshot_image_tools_busy(void) { return atomic_load(&toolsBusy); }

static NSMutableArray<RSHistoryImage *> *copyHistory(const RSHistoryBytes *parts, size_t count, ToolLimits limits) {
    if (!parts || !count || count>limits.items) return nil;
    NSUInteger remaining = 64*1024*1024;
    NSMutableArray *items = [NSMutableArray arrayWithCapacity:count];
    for (size_t i=0; i<count; i++) {
        if (!parts[i].bytes || !parts[i].len || parts[i].len>remaining) return nil;
        remaining -= parts[i].len;
        RSHistoryImage *item = [RSHistoryImage new];
        item.index = i;
        item.data = [NSData dataWithBytes:parts[i].bytes length:parts[i].len];
        [items addObject:item];
    }
    return items;
}

static int prepareHistory(NSArray<RSHistoryImage *> *items, ToolLimits limits, atomic_bool *cancel) {
    if (!items.count || items.count>limits.items) return ToolCount;
    uint64_t remaining = limits.pixels;
    for (RSHistoryImage *item in items) {
        @autoreleasepool {
            if (atomic_load(cancel)) return ToolCancel;
            int status = readStaticImage(item,limits,&remaining,nil,NULL);
            if (status) return status;
        }
    }
    return ToolOK;
}

@interface EaClipImageTools : NSObject <NSTableViewDataSource, NSTableViewDelegate, NSOpenSavePanelDelegate>
@property(nonatomic) BOOL pdf;
@property(nonatomic) BOOL startWithGIF;
- (void)choose:(Planner)planner limits:(ToolLimits)limits;
- (void)chooseHistory:(NSMutableArray<RSHistoryImage *> *)items planner:(Planner)planner limits:(ToolLimits)limits;
- (void)chooseOutput;
- (void)adjustedPDF:(NSData *)encoded thumbnail:(id)thumbnail size:(ToolSize)size
             limits:(ToolLimits)limits owner:(NSWindow *)owner done:(RSAdjustmentDone)done;
- (void)refreshPreview:(id)sender;
- (ToolOptions)options;
@end

@implementation EaClipImageTools {
    Planner _planner;
    ToolLimits _limits;
    NSMutableArray *_sources;
    BOOL _history;
    NSSavePanel *_save;
    NSTableView *_table;
    NSPopUpButton *_mode, *_columns, *_gap, *_speed, *_colors;
    NSPopUpButton *_sizing, *_alignment, *_background, *_filter;
    RSCollageView *_result;
    NSTextField *_summary;
    RSCollage *_pending, *_ready;
    NSTextField *_gapTitle;
    NSStatusItem *_progress;
    atomic_bool _cancel;
    __weak NSWindow *_adjustOwner;
    RSAdjustmentDone _adjustDone;
    BOOL _adjustment;
}

- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return _sources.count; }

- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column
                  row:(NSInteger)row {
    if (row < 0 || row >= (NSInteger)_sources.count) return nil;
    if (_history) {
        RSHistoryImage *item = _sources[row];
        NSView *line = [[NSView alloc] initWithFrame:NSMakeRect(0,0,column.width,34)];
        NSImageView *thumb = [[NSImageView alloc] initWithFrame:NSMakeRect(3,1,42,32)];
        thumb.imageScaling = NSImageScaleProportionallyUpOrDown;
        CGImageRef image = (__bridge CGImageRef)item.preview;
        thumb.image = [[NSImage alloc] initWithCGImage:image size:NSMakeSize(CGImageGetWidth(image),CGImageGetHeight(image))];
        [line addSubview:thumb];
        NSTextField *title = [NSTextField labelWithString:
            [NSString stringWithFormat:@"%ld.  %@", (long)row+1,item.title]];
        title.frame = NSMakeRect(54,7,column.width-60,20);
        [line addSubview:title];
        return line;
    }
    NSURL *url = _sources[row];
    NSString *name = [NSString stringWithFormat:@"%ld.  %@", (long)row + 1, url.lastPathComponent];
    NSTextField *label = [NSTextField labelWithString:name];
    label.toolTip = url.path;
    label.lineBreakMode = NSLineBreakByTruncatingMiddle;
    return label;
}

- (void)order:(NSButton *)sender {
    NSInteger row = _table.selectedRow;
    if (sender.tag == 0) {
        [_sources sortUsingComparator:^NSComparisonResult(id a, id b) {
            if (self->_history) return [@([(RSHistoryImage *)a index]) compare:@([(RSHistoryImage *)b index])];
            return [[a lastPathComponent] localizedStandardCompare:[b lastPathComponent]];
        }];
        row = 0;
    } else {
        NSInteger next = row + sender.tag;
        if (row < 0 || next < 0 || next >= (NSInteger)_sources.count) return;
        [_sources exchangeObjectAtIndex:row withObjectAtIndex:next];
        row = next;
    }
    [_table reloadData];
    [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:row] byExtendingSelection:NO];
    [_table scrollRowToVisible:row];
    if (!_pdf) [self refreshPreview:nil];
}

- (ToolOptions)options {
    ToolOptions options = {0};
    options.gap = (uint32_t)_gap.titleOfSelectedItem.intValue;
    if (_pdf) {
        options.mode = RSPdf;
        options.columns = (uint32_t)_columns.indexOfSelectedItem;
    } else {
        options.mode = (uint32_t)_mode.indexOfSelectedItem;
        options.columns = (uint32_t)_columns.titleOfSelectedItem.intValue;
        if (options.mode == RSAnimation) {
            options.seconds = _speed.titleOfSelectedItem.doubleValue;
            options.colors = _colors.titleOfSelectedItem.intValue;
        } else {
            options.sizing = options.mode == RSLongImage ? 0 : (uint32_t)_sizing.indexOfSelectedItem;
            options.alignment = (uint32_t)_alignment.indexOfSelectedItem;
            options.background = (uint32_t)_background.indexOfSelectedItem;
            options.filter = (options.sizing || options.mode == RSLongImage) ? (uint32_t)_filter.indexOfSelectedItem : 0;
        }
    }
    return options;
}

- (void)retirePreview {
    if (_pending) atomic_store(&_pending->cancelled,true);
    _pending = nil;
    _ready = nil;
    _result.image = nil;
    _result.needsDisplay = YES;
}

- (void)acceptPreview:(RSCollage *)job status:(int)status {
    if (!job || _pending != job || atomic_load(&job->cancelled)) return;
    _pending = nil;
    if (status || ![job matches:_sources options:self.options]) {
        _summary.stringValue = rsImageToolError(status ?: ToolInput);
        _summary.toolTip = _summary.stringValue;
        _summary.textColor = NSColor.systemRedColor;
        return;
    }
    CGImageRef thumb = (__bridge CGImageRef)job.thumbnail;
    _result.image = [[NSImage alloc] initWithCGImage:thumb size:NSMakeSize(CGImageGetWidth(thumb),CGImageGetHeight(thumb))];
    _result.needsDisplay = YES;
    _summary.stringValue = [NSString stringWithFormat:@"PNG    %u × %u px",job.canvas.width,job.canvas.height];
    _ready = job;
}

- (void)refreshPreview:(id)sender {
    [self retirePreview];
    ToolOptions options = self.options;
    BOOL gif = options.mode == RSAnimation;
    _filter.enabled = !gif && (options.sizing || options.mode == RSLongImage);
    _summary.toolTip = nil;
    _summary.textColor = NSColor.secondaryLabelColor;
    if (gif) {
        _summary.stringValue = rsUIIsChinese() ? @"GIF 按列表顺序逐帧播放。\n选择每帧时长和颜色上限。" :
            @"GIF frames follow the list order.\nChoose a duration and color limit.";
        return;
    }
    _summary.stringValue = rsUIIsChinese() ? @"正在生成预览…" : @"Generating preview…";
    if (!_planner) return; // Offscreen controls without any input file access.
    RSCollage *job = [[RSCollage alloc] initWithSources:_sources options:options];
    _pending = job;
    Planner planner = _planner;
    ToolLimits limits = _limits;
    __weak EaClipImageTools *owner = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 300*NSEC_PER_MSEC),collageQueue(),^{
        @autoreleasepool {
            if (atomic_load(&job->cancelled)) return;
            int status = ToolInput;
            @try { status = [job prepare:planner limits:limits]; }
            @catch (NSException *error) { status = ToolInput; }
            if (atomic_load(&job->cancelled)) return;
            dispatch_async(dispatch_get_main_queue(), ^{ [owner acceptPreview:job status:status]; });
        }
    });
}

- (void)modeChanged:(id)sender {
    if (_pdf) {
        _save.allowedContentTypes = @[UTTypePDF];
        _save.nameFieldStringValue = @"EaClip.pdf";
        return;
    }
    BOOL gif = _mode.indexOfSelectedItem == RSAnimation;
    BOOL longImage = _mode.indexOfSelectedItem == RSLongImage;
    BOOL zh = rsUIIsChinese();
    _sizing.enabled = !gif && !longImage;
    _alignment.enabled = !gif && !longImage;
    _background.enabled = !gif;
    _result.hidden = gif;
    _summary.frame = gif ? NSMakeRect(342,170,234,48) : NSMakeRect(342,98,234,32);
    NSInteger selected = _alignment.indexOfSelectedItem;
    NSArray *alignment = _mode.indexOfSelectedItem == RSGrid ?
        (zh ? @[@"居中",@"左上",@"右下"] : @[@"Center",@"Top left",@"Bottom right"]) :
        _mode.indexOfSelectedItem == RSHorizontal ?
        (zh ? @[@"居中",@"顶部",@"底部"] : @[@"Center",@"Top",@"Bottom"]) :
        (zh ? @[@"居中",@"左侧",@"右侧"] : @[@"Center",@"Left",@"Right"]);
    [_alignment removeAllItems];
    [_alignment addItemsWithTitles:alignment];
    [_alignment selectItemAtIndex:MAX(0,selected)];
    _columns.enabled = _mode.indexOfSelectedItem == RSGrid;
    _gap.hidden = gif;
    _colors.hidden = !gif;
    _gapTitle.stringValue = gif ? _colors.accessibilityLabel : (rsUIIsChinese() ? @"间距" : @"Gap");
    _speed.enabled = gif;
    NSString *name = _save.nameFieldStringValue.stringByDeletingPathExtension;
    _save.allowedContentTypes = gif ? @[UTTypeGIF] : @[UTTypePNG];
    _save.nameFieldStringValue = [name stringByAppendingPathExtension:gif ? @"gif" : @"png"];
    [self refreshPreview:nil];
}

- (NSPopUpButton *)picker:(NSArray<NSString *> *)values title:(NSString *)title
                   frame:(NSRect)frame view:(NSView *)view {
    NSTextField *label = [NSTextField labelWithString:title];
    [label sizeToFit];
    [label setFrameOrigin:NSMakePoint(frame.origin.x - 52, frame.origin.y + 5)];
    [view addSubview:label];
    NSPopUpButton *button = [[NSPopUpButton alloc] initWithFrame:frame pullsDown:NO];
    [button addItemsWithTitles:values];
    [view addSubview:button];
    return button;
}

- (NSView *)controls {
    CGFloat width = _pdf ? 440 : 330;
    NSView *box = [[NSView alloc] initWithFrame:_pdf ? NSMakeRect(0,0,440,272) : NSMakeRect(0,0,578,290)];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,_pdf ? 110 : 134,width,_pdf ? 158 : 152)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    _table = [[NSTableView alloc] initWithFrame:NSMakeRect(0,0,width-24,152)];
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"source"];
    column.width = width-28;
    [_table addTableColumn:column];
    _table.headerView = nil;
    _table.rowHeight = _history ? 34 : 22;
    _table.dataSource = self;
    _table.delegate = self;
    scroll.documentView = _table;
    [box addSubview:scroll];
    [_table reloadData];
    [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
    BOOL zh = rsUIIsChinese();
    NSArray *labels = zh ? @[@"上移", _history ? @"恢复选择顺序" : @"按文件名排序", @"下移"] :
        @[@"Move Up", _history ? @"Restore Order" : @"Sort by Name", @"Move Down"];
    for (NSInteger i = 0; i < 3; ++i) {
        NSButton *button = [NSButton buttonWithTitle:labels[i] target:self action:@selector(order:)];
        button.tag = i - 1;
        button.enabled = _sources.count > 1;
        button.frame = NSMakeRect(i*(width+4)/3,_pdf ? 76 : 101,(width+4)/3-4,28);
        [box addSubview:button];
    }
    if (_pdf) {
        _columns = [self picker:@[zh ? @"适合原图" : @"Fit image", @"A4", @"Letter"] title:zh ? @"纸张" : @"Paper"
            frame:NSMakeRect(52,39,162,28) view:box];
        _gap = [self picker:@[@"0 pt", @"12 pt", @"24 pt", @"36 pt"] title:zh ? @"页边距" : @"Margin"
            frame:NSMakeRect(281,39,156,28) view:box];
        NSTextField *tip = [NSTextField labelWithString:zh ?
            @"每张图片一页，按上方顺序导出。纸张随图片方向自动旋转。" :
            @"One page per image, in the order above. Pages rotate to fit."];
        tip.frame = NSMakeRect(0,6,440,22);
        [box addSubview:tip];
        return box;
    }
    _result = [[RSCollageView alloc] initWithFrame:NSMakeRect(342,134,234,152)];
    _summary = [NSTextField wrappingLabelWithString:@""];
    _summary.frame = NSMakeRect(342,98,234,32);
    _summary.font = [NSFont systemFontOfSize:12];
    _summary.alignment = NSTextAlignmentCenter;
    _summary.maximumNumberOfLines = 2;
    [box addSubview:_result];
    [box addSubview:_summary];
    _mode = [self picker:zh ? @[@"纵向拼接", @"横向拼接", @"网格拼图", @"等宽长图", @"GIF 动图"] :
            @[@"Vertical",@"Horizontal",@"Grid",@"Fit narrowest",@"Animated GIF"]
        title:zh ? @"布局" : @"Layout" frame:NSMakeRect(52,68,139,28) view:box];
    _mode.target = self;
    _mode.action = @selector(modeChanged:);
    if (_startWithGIF) [_mode selectItemAtIndex:RSAnimation];
    _columns = [self picker:@[@"2", @"3", @"4", @"5", @"6", @"7", @"8"]
        title:zh ? @"列数" : @"Cols" frame:NSMakeRect(250,68,131,28) view:box];
    NSRect lower = NSMakeRect(460,68,116,28);
    _gapTitle = [NSTextField labelWithString:@""];
    _gapTitle.frame = NSMakeRect(389,72,71,21);
    _gap = [[NSPopUpButton alloc] initWithFrame:lower pullsDown:NO];
    [_gap addItemsWithTitles:@[@"0 px", @"4 px", @"8 px", @"16 px", @"24 px", @"32 px"]];
    _gap.accessibilityLabel = zh ? @"间距" : @"Gap";
    _colors = rsgGIFColorPicker(lower,zh ? @"颜色上限" : @"Color limit");
    [box addSubview:_gapTitle];
    [box addSubview:_gap];
    [box addSubview:_colors];
    _sizing = [self picker:zh ? @[@"原尺寸",@"等宽 720 px",@"等高 480 px"] :
        @[@"Original",@"Width 720 px",@"Height 480 px"] title:zh ? @"尺寸" : @"Size"
        frame:NSMakeRect(52,35,139,28) view:box];
    _alignment = [self picker:@[] title:zh ? @"对齐" : @"Align" frame:NSMakeRect(250,35,131,28) view:box];
    _background = [self picker:zh ? @[@"透明",@"白色",@"深色"] : @[@"Clear",@"White",@"Dark"]
        title:zh ? @"背景" : @"Canvas" frame:NSMakeRect(441,35,135,28) view:box];
    _filter = [self picker:zh ? @[@"平滑",@"像素"] : @[@"Smooth",@"Pixel"]
        title:zh ? @"缩放" : @"Scale" frame:NSMakeRect(52,2,139,28) view:box];
    for (NSPopUpButton *option in @[_columns,_gap,_sizing,_alignment,_background,_filter]) {
        option.target = self;
        option.action = @selector(refreshPreview:);
    }
    _speed = [self picker:zh ? @[@"0.1 秒", @"0.25 秒", @"0.5 秒", @"1 秒", @"2 秒"] :
            @[@"0.1 s", @"0.25 s", @"0.5 s", @"1 s", @"2 s"]
        title:zh ? @"每帧" : @"Frame" frame:NSMakeRect(250,2,131,28) view:box];
    [_speed selectItemAtIndex:2];
    return box;
}

- (void)complete:(int)status target:(NSURL *)target {
    [self retirePreview];
    if (_progress) [NSStatusBar.systemStatusBar removeStatusItem:_progress];
    _progress = nil;
    if (_adjustment) {
        // The adjustment window owns toolsBusy until its own queue drains.
        RSAdjustmentDone done = _adjustDone;
        if (!done) return;
        _adjustDone = nil;
        done(status);
        if (!status && target) [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[target]];
        return;
    }
    if (status == ToolOK) {
        [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[target]];
    } else if (status != ToolCancel) {
        NSAlert *alert = [NSAlert new];
        alert.messageText = rsUIIsChinese() ? @"EaClip 图片工具" : @"EaClip Image Tools";
        alert.informativeText = rsImageToolError(status);
        [alert runModal];
    }
    atomic_store(&toolsBusy, false);
}

- (void)cancel:(id)sender {
    if (!retireImageExport(&_cancel)) return;
    _progress.button.title = rsUIIsChinese() ? @"正在取消…" : @"Cancelling…";
}

- (void)progress:(NSString *)title {
    _progress = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    _progress.button.title = title;
    NSMenu *menu = [NSMenu new];
    [menu addItemWithTitle:rsUIIsChinese() ? @"取消" : @"Cancel" action:@selector(cancel:) keyEquivalent:@""].target = self;
    _progress.menu = menu;
}

- (void)exportTo:(NSURL *)target {
    ToolOptions options = self.options;
    NSArray *ordered = [_sources copy];
    RSCollage *preview = _ready;
    [self retirePreview];
    if (options.mode <= RSLongImage && ![preview matches:ordered options:options]) {
        [self complete:ToolInput target:nil];
        return;
    }
    [self progress:_pdf ? (rsUIIsChinese() ? @"正在导出 PDF…" : @"Exporting PDF…")
                        : (rsUIIsChinese() ? @"正在合成图片…" : @"Combining images…")];
    dispatch_async(collageQueue(), ^{
        @autoreleasepool {
            int status;
            struct stat output = {0};
            @try {
                status = exportImagesTo(ordered,target,options,self->_planner,self->_limits,
                                        &self->_cancel,&output,preview);
            } @catch (NSException *exception) {
                status = ToolSave;
            }
            dispatch_async(dispatch_get_main_queue(), ^{
                if (!status && !self->_pdf) rustshot_gallery_saved_if_current(target,output.st_dev,output.st_ino);
                [self complete:status target:target];
            });
        }
    });
}

- (BOOL)panel:(id)sender validateURL:(NSURL *)url error:(NSError **)error {
    if (!_pdf && _mode.indexOfSelectedItem != RSAnimation && ![_ready matches:_sources options:self.options]) {
        NSString *message = _pending ?
            (rsUIIsChinese() ? @"请等待拼图预览完成后再导出。" : @"Wait for the collage preview before exporting.") :
            (_summary.toolTip ?: rsImageToolError(ToolInput));
        if (error) *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteUnknownError
            userInfo:@{NSLocalizedDescriptionKey:message}];
        return NO;
    }
    struct stat info;
    if (lstat(url.fileSystemRepresentation, &info) && errno == ENOENT) return YES;
    if (error) *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteFileExistsError
        userInfo:@{NSLocalizedDescriptionKey:rsImageToolError(ToolExists)}];
    return NO;
}

- (void)chooseOutput {
    _save = [NSSavePanel savePanel];
    _save.title = _pdf ? (rsUIIsChinese() ? @"将图片转为 PDF" : @"Convert Images to PDF") :
        (rsUIIsChinese() ? @"拼接图片与制作 GIF" : @"Combine Images or Make GIF");
    _save.prompt = rsUIIsChinese() ? @"导出" : @"Export";
    _save.delegate = self;
    _save.canCreateDirectories = YES;
    _save.nameFieldStringValue = @"EaClip";
    _save.accessoryView = [self controls];
    [self modeChanged:nil];
    void (^answered)(NSModalResponse) = ^(NSModalResponse response) {
        NSURL *target = self->_save.URL;
        self->_save.delegate = nil;
        self->_save = nil;
        if (response != NSModalResponseOK || !target) {
            [self complete:ToolCancel target:nil];
        } else {
            [self exportTo:target];
        }
    };
    if (_adjustDone) [_save beginSheetModalForWindow:_adjustOwner completionHandler:answered];
    else [_save beginWithCompletionHandler:answered];
}

- (void)adjustedPDF:(NSData *)encoded thumbnail:(id)thumbnail size:(ToolSize)size
             limits:(ToolLimits)limits owner:(NSWindow *)owner done:(RSAdjustmentDone)done {
    _pdf = YES;
    _history = YES;
    _limits = limits;
    _adjustOwner = owner;
    _adjustment = YES;
    _adjustDone = [done copy];
    atomic_init(&_cancel,false);
    RSHistoryImage *source = [RSHistoryImage new];
    source.data = encoded; // PDF rendering decodes this stream, never the thumbnail.
    source.preview = thumbnail;
    source.title = [NSString stringWithFormat:rsUIIsChinese() ? @"成品   %u × %u px" : @"Output   %u × %u px",
                    size.width,size.height];
    _sources = [NSMutableArray arrayWithObject:source];
}

- (void)chooseHistory:(NSMutableArray<RSHistoryImage *> *)items planner:(Planner)planner limits:(ToolLimits)limits {
    _planner = planner;
    _limits = limits;
    _history = YES;
    atomic_init(&_cancel,false);
    [self progress:rsUIIsChinese() ? @"正在准备选中的图片…" : @"Preparing selected images…"];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            int status = ToolInput;
            @try { status = prepareHistory(items,limits,&self->_cancel); }
            @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                if (atomic_load(&self->_cancel)) { [self complete:ToolCancel target:nil]; return; }
                if (status) {
                    [self complete:self->_pdf && status == ToolSizeError ? ToolPdfSize : status target:nil];
                    return;
                }
                @try {
                    if (self->_progress) [NSStatusBar.systemStatusBar removeStatusItem:self->_progress];
                    self->_progress = nil;
                    self->_sources = items;
                    [self chooseOutput];
                } @catch (NSException *error) { [self complete:ToolInput target:nil]; }
            });
        }
    });
}

- (void)choose:(Planner)planner limits:(ToolLimits)limits {
    _planner = planner;
    _limits = limits;
    atomic_init(&_cancel, false);
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.title = _pdf ? @"选择要转为 PDF 的本地静态图片" :
        (rsUIIsChinese() ? @"选择两张或更多本地静态图片" : @"Select two or more local still images");
    panel.prompt = rsUIIsChinese() ? @"排列图片" : @"Arrange Images";
    panel.allowedContentTypes = @[UTTypeImage];
    panel.allowsMultipleSelection = YES;
    panel.canChooseDirectories = NO;
    panel.resolvesAliases = NO;
    [panel beginWithCompletionHandler:^(NSModalResponse response) {
        if (response != NSModalResponseOK) {
            [self complete:ToolCancel target:nil];
        } else if (panel.URLs.count < (self->_pdf ? 1 : 2) || panel.URLs.count > limits.items) {
            [self complete:self->_pdf ? ToolPdfCount : ToolCount target:nil];
        } else {
            self->_sources = [panel.URLs mutableCopy];
            dispatch_async(dispatch_get_main_queue(), ^{ [self chooseOutput]; });
        }
    }];
}

#ifdef RUSTSHOT_SMOKE
- (BOOL)checkAdjustedPDF:(NSData *)encoded preview:(id)thumbnail {
    NSView *box = [self controls];
    RSHistoryImage *source = _sources.firstObject;
    if (!box || !_pdf || _sources.count != 1 || source.data != encoded || source.preview != thumbnail ||
        self.options.mode != RSPdf || _table.numberOfRows != 1) return NO;
    [_columns selectItemAtIndex:1];
    [_gap selectItemAtIndex:2];
    return self.options.columns == 1 && self.options.gap == 24;
}

// Exercise the real accessory view without a save panel, path read or export.
- (BOOL)checkGalleryMode {
    _sources = [@[[NSURL fileURLWithPath:@"/synthetic/one.png" isDirectory:NO],
                  [NSURL fileURLWithPath:@"/synthetic/two.png" isDirectory:NO]] mutableCopy];
    NSView *controls = [self controls];
    [self modeChanged:nil];
    if (!controls || controls.window || _table.numberOfRows != 2 ||
        _mode.indexOfSelectedItem != (_startWithGIF ? RSAnimation : RSVertical) ||
        _gap.hidden != _startWithGIF || _colors.hidden == _startWithGIF ||
        _speed.enabled != _startWithGIF || _columns.enabled ||
        _sizing.enabled == _startWithGIF || _background.enabled == _startWithGIF ||
        _alignment.enabled == _startWithGIF || _filter.enabled ||
        _result.hidden != _startWithGIF || _alignment.numberOfItems != 3 ||
        _colors.titleOfSelectedItem.intValue != 256 || _speed.titleOfSelectedItem.doubleValue != .5) return NO;
    [_mode selectItemAtIndex:RSGrid];
    [self modeChanged:nil];
    if (!_columns.enabled || _speed.enabled || !_colors.hidden || _gap.hidden || _result.hidden) return NO;
    [_sizing selectItemAtIndex:2];
    [_alignment selectItemAtIndex:1];
    [_background selectItemAtIndex:2];
    [_filter selectItemAtIndex:1];
    [_gap selectItemAtIndex:2];
    [self refreshPreview:nil];
    ToolOptions settings = self.options;
    if (!_filter.enabled || settings.mode != RSGrid || settings.columns != 2 || settings.gap != 8 ||
        settings.sizing != 2 || settings.alignment != 1 || settings.background != 2 || settings.filter != 1)
        return NO;
    RSCollage *old = [[RSCollage alloc] initWithSources:_sources options:settings];
    _pending = old;
    NSButton *down = [NSButton buttonWithTitle:@"↓" target:self action:@selector(order:)];
    down.tag = 1;
    [self order:down];
    if (!atomic_load(&old->cancelled) || _ready || _table.selectedRow != 1 ||
        _sources.firstObject != old.sources.lastObject) return NO;
    RSCollage *active = [[RSCollage alloc] initWithSources:_sources options:self.options];
    _pending = active;
    [self acceptPreview:old status:ToolInput];
    if (_pending != active || _ready || _result.image) return NO;
    active.canvas = (ToolSize){4,3};
    CGContextRef context = newBitmap(active.canvas);
    if (!context) return NO;
    CGContextSetRGBFillColor(context,1,0,0,1);
    CGContextFillRect(context,CGRectMake(0,0,4,3));
    active.pixels = CFBridgingRelease(CGBitmapContextCreateImage(context));
    CGContextRelease(context);
    active.thumbnail = collageThumbnail((__bridge CGImageRef)active.pixels);
    [self acceptPreview:active status:ToolOK];
    if (_pending || _ready != active || !_result.image || ![_summary.stringValue containsString:@"4 × 3"]) return NO;
    [_mode selectItemAtIndex:RSLongImage];
    [self modeChanged:nil];
    if (_sizing.enabled || _alignment.enabled || !_filter.enabled || self.options.sizing ||
        _ready || _result.image) return NO;
    [_mode selectItemAtIndex:RSAnimation];
    [self modeChanged:nil];
    return !_filter.enabled && _result.hidden && _speed.enabled && self.options.colors == 256 &&
        self.options.seconds == .5 && !self.options.sizing && !self.options.filter;
}
#endif
@end

BOOL rsAdjustmentPDF(NSWindow *owner, NSData *encoded, id thumbnail, ToolSize size,
                     ToolLimits limits, RSAdjustmentDone done) {
    if (!NSThread.isMainThread || !owner || owner.attachedSheet || !encoded.length ||
        !thumbnail || !done || !atomic_load(&toolsBusy)) return NO;
    @try {
        EaClipImageTools *tools = [EaClipImageTools new];
        if (!tools) return NO;
        [tools adjustedPDF:encoded thumbnail:thumbnail size:size limits:limits owner:owner done:done];
        [tools chooseOutput];
        return YES;
    } @catch (NSException *error) { return NO; }
}

#ifdef RUSTSHOT_SMOKE
BOOL rsCheckAdjustmentPDF(NSData *encoded, id thumbnail, ToolSize size, ToolLimits limits) {
    EaClipImageTools *tools = [EaClipImageTools new];
    __block int result = -1;
    [tools adjustedPDF:encoded thumbnail:thumbnail size:size limits:limits owner:nil
                done:^(int status) { result = status; }];
    BOOL valid = [tools checkAdjustedPDF:encoded preview:thumbnail];
    bool busy = atomic_load(&toolsBusy);
    [tools complete:ToolCancel target:nil];
    return valid && result == ToolCancel && busy == atomic_load(&toolsBusy);
}

BOOL rustshot_gallery_mode_controls(void) {
    EaClipImageTools *combine = [EaClipImageTools new], *gif = [EaClipImageTools new];
    gif.startWithGIF = YES;
    if (![combine checkGalleryMode] || ![gif checkGalleryMode]) return NO;
    puts("Collage controls checked sizing, alignment, backgrounds, reordering and stale previews.");
    return YES;
}
#endif

int rustshot_image_tools_adjust(ToolLimits limits, const uint8_t *bytes, size_t len) {
    @autoreleasepool {
        if (!NSThread.isMainThread) return 1;
        if (atomic_exchange(&toolsBusy,true)) return 2;
        @try {
            RSHistoryImage *source = nil;
            if (bytes || len) {
                RSHistoryBytes part = {bytes,len};
                source = copyHistory(&part,1,limits).firstObject;
                if (!source) { atomic_store(&toolsBusy,false); return 3; }
            }
            rsOpenAdjustment(source,limits,^{ atomic_store(&toolsBusy,false); });
            return 0;
        } @catch (NSException *error) {
            atomic_store(&toolsBusy,false);
            return 3;
        }
    }
}

int rustshot_image_tools_history(Planner planner, ToolLimits limits, const RSHistoryBytes *parts,
                                 size_t count, uint32_t initialMode) {
    @autoreleasepool {
        if (!NSThread.isMainThread) return 1;
        if (initialMode != RSVertical && initialMode != RSAnimation && initialMode != RSPdf) return 3;
        BOOL pdf = initialMode == RSPdf;
        if (atomic_exchange(&toolsBusy,true)) return 2;
        @try {
            NSMutableArray *items = copyHistory(parts,count,limits);
            if (!items || (!pdf && count < 2)) { atomic_store(&toolsBusy,false); return 3; }
            EaClipImageTools *tools = [EaClipImageTools new];
            tools.pdf = pdf;
            tools.startWithGIF = initialMode == RSAnimation;
            [tools chooseHistory:items planner:planner limits:limits];
            return 0;
        } @catch (NSException *error) {
            atomic_store(&toolsBusy,false);
            return 3;
        }
    }
}

int rustshot_image_tools_open(Planner planner, ToolLimits limits, bool pdf) {
    @autoreleasepool {
        if (!NSThread.isMainThread) return 1;
        if (atomic_exchange(&toolsBusy, true)) return 2;
        @try {
            EaClipImageTools *tools = [EaClipImageTools new];
            tools.pdf = pdf;
            [tools choose:planner limits:limits];
            return 0;
        } @catch (NSException *exception) {
            atomic_store(&toolsBusy, false);
            return 3;
        }
    }
}

// Integration test uses only two generated colour swatches and a unique
// temporary directory. No panels, user files, screen access or pasteboard.
static bool colourSource(NSURL *file, BOOL red) {
    CGContextRef context = newBitmap((ToolSize){8, 8});
    if (!context) return false;
    CGContextSetRGBFillColor(context, red, 0, !red, 1);
    CGContextFillRect(context, CGRectMake(0, 0, 8, 8));
    CGImageRef image = CGBitmapContextCreateImage(context);
    CGContextRelease(context);
    if (!image) return false;
    CGImageDestinationRef dest = CGImageDestinationCreateWithURL((__bridge CFURLRef)file,
        CFSTR("public.png"), 1, NULL);
    if (dest) CGImageDestinationAddImage(dest, image, NULL);
    bool ok = dest && CGImageDestinationFinalize(dest);
    if (dest) CFRelease(dest);
    CGImageRelease(image);
    return ok;
}

static bool expectedPixel(CGImageSourceRef source, size_t index, size_t x, size_t y, bool red) {
    CGImageRef frame = CGImageSourceCreateImageAtIndex(source, index, NULL);
    if (!frame) return false;
    CGImageRef sample = CGImageCreateWithImageInRect(frame, CGRectMake(x, y, 1, 1));
    CGImageRelease(frame);
    if (!sample) return false;
    CGContextRef context = newBitmap((ToolSize){1, 1});
    bool ok = false;
    if (context) {
        CGContextDrawImage(context, CGRectMake(0, 0, 1, 1), sample);
        uint8_t *pixel = CGBitmapContextGetData(context);
        ok = pixel[red ? 0 : 2] > 200 && pixel[red ? 2 : 0] < 50;
        CGContextRelease(context);
    }
    CGImageRelease(sample);
    return ok;
}

static int exportImages(NSArray *urls, NSURL *target, ToolOptions options,
                        Planner planner, ToolLimits limits, atomic_bool *cancel) {
    struct stat output = {0};
    // Each synthetic export owns the same one-shot gate as a fresh session.
    atomic_bool retired = atomic_load(cancel);
    RSCollage *preview = nil;
    if (options.mode <= RSLongImage && !atomic_load(cancel)) {
        preview = [[RSCollage alloc] initWithSources:urls options:options];
        int prepared = [preview prepare:planner limits:limits];
        if (prepared) return prepared;
    }
    int status = exportImagesTo(urls,target,options,planner,limits,&retired,&output,preview);
    if (!status && (retireImageExport(&retired) || !currentToolPath(target,NO,&output))) return ToolSave;
    return status;
}

static BOOL pdfMatches(NSURL *url, size_t count, BOOL firstRed, BOOL originalSize) {
    CGPDFDocumentRef pdf = CGPDFDocumentCreateWithURL((__bridge CFURLRef)url);
    if (!pdf) return NO;
    BOOL valid = CGPDFDocumentGetNumberOfPages(pdf) == count;
    for (size_t i=1; valid && i<=count; i++) {
        CGPDFPageRef page = CGPDFDocumentGetPage(pdf,i);
        if (!page) { valid = NO; break; }
        CGRect box = CGPDFPageGetBoxRect(page,kCGPDFMediaBox);
        if (originalSize ? (box.size.width != 8 || box.size.height != 8) :
            (fabs(box.size.width-595.) > 1. || fabs(box.size.height-842.) > 1.)) {
            valid = NO;
            break;
        }
        CGContextRef raster = newBitmap((ToolSize){32,32});
        if (!raster) { valid = NO; break; }
        CGContextScaleCTM(raster,32./box.size.width,32./box.size.height);
        CGContextDrawPDFPage(raster,page);
        const uint8_t *bytes = CGBitmapContextGetData(raster);
        const uint8_t *p = bytes + 4*(16*32+16);
        BOOL red = i == 1 ? firstRed : !firstRed;
        valid = p[red?0:2] > 200 && p[red?2:0] < 50 && p[3] == 255;
        CGContextRelease(raster);
    }
    CGPDFDocumentRelease(pdf);
    return valid;
}

static BOOL gifFixtureOptions(NSURL *url, CGImageSourceRef source, NSUInteger colors, double seconds) {
    NSData *data = [NSData dataWithContentsOfURL:url];
    if (data.length < 13 || CGImageSourceGetCount(source) != 2) return NO;
    uint8_t packed = ((const uint8_t *)data.bytes)[10];
    if (!(packed & 0x80) || (2u << (packed & 7)) != colors) return NO;
    for (size_t i=0; i<2; ++i) {
        NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source,i,NULL));
        NSDictionary *gif = props[(__bridge NSString *)kCGImagePropertyGIFDictionary];
        double value = [gif[(__bridge NSString *)kCGImagePropertyGIFDelayTime] doubleValue];
        if (!isfinite(value) || fabs(value-seconds) > .011) return NO;
    }
    return YES;
}

static BOOL matchesCollagePixel(CGImageRef frame, NSUInteger x, NSUInteger y,
                                int red, int green, int blue, int alpha) {
    if (!frame || x >= CGImageGetWidth(frame) || y >= CGImageGetHeight(frame)) return NO;
    CGImageRef part = CGImageCreateWithImageInRect(frame,CGRectMake(x,y,1,1));
    if (!part) return NO;
    CGContextRef bitmap = newBitmap((ToolSize){1,1});
    if (!bitmap) { CGImageRelease(part); return NO; }
    CGContextSetBlendMode(bitmap,kCGBlendModeCopy);
    CGContextDrawImage(bitmap,CGRectMake(0,0,1,1),part);
    CGImageRelease(part);
    const uint8_t *p = CGBitmapContextGetData(bitmap);
    BOOL ok = abs((int)p[0]-red)<=2 && abs((int)p[1]-green)<=2 &&
              abs((int)p[2]-blue)<=2 && abs((int)p[3]-alpha)<=2;
    CGContextRelease(bitmap);
    return ok;
}

// Two opaque 8×8 images, then a 2×1 image with one translucent and one clear
// pixel. The last row is incomplete and its image is right-aligned.
static int collageFixture(NSArray *history, NSURL *png, Planner planner, ToolLimits limits) {
    CGContextRef ctx = newBitmap((ToolSize){2,1});
    if (!ctx) return 110;
    CGContextClearRect(ctx,CGRectMake(0,0,2,1));
    CGContextSetRGBFillColor(ctx,1,0,0,.5);
    CGContextFillRect(ctx,CGRectMake(0,0,1,1));
    CGImageRef input = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!input) return 111;
    NSMutableData *bytes = [NSMutableData data];
    CGImageDestinationRef dest = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)bytes,
                                                                   CFSTR("public.png"),1,NULL);
    if (dest) CGImageDestinationAddImage(dest,input,NULL);
    CGImageRelease(input);
    BOOL ok = dest && CGImageDestinationFinalize(dest);
    if (dest) CFRelease(dest);
    if (!ok) return 112;
    RSHistoryImage *last = [RSHistoryImage new];
    last.data = [bytes copy];
    NSArray *sources = [history arrayByAddingObject:last];
    for (uint32_t bg=0; bg<3; ++bg) @autoreleasepool {
        ToolOptions options = {.mode=RSGrid,.columns=2,.gap=4,.alignment=2,.background=bg};
        RSCollage *preview = [[RSCollage alloc] initWithSources:sources options:options];
        if ([preview prepare:planner limits:limits] || preview.canvas.width != 20 ||
            preview.canvas.height != 13 || ![preview matches:sources options:options]) return 113;
        ToolOptions changed = options;
        changed.sizing = 1;
        if ([preview matches:sources options:changed] ||
            [preview matches:sources.reverseObjectEnumerator.allObjects options:options]) return 114;
        int base = bg == 0 ? 0 : bg == 1 ? 255 : 32;
        int alpha = bg ? 255 : 0;
        BOOL (^check)(CGImageRef) = ^BOOL(CGImageRef image) {
            return matchesCollagePixel(image,9,4,base,base,base,alpha) &&
                   matchesCollagePixel(image,5,12,base,base,base,alpha) &&
                   matchesCollagePixel(image,6,12,128+base/2,base/2,base/2,bg ? 255 : 128) &&
                   matchesCollagePixel(image,7,12,base,base,base,alpha);
        };
        if (!check((__bridge CGImageRef)preview.pixels) ||
            !check((__bridge CGImageRef)preview.thumbnail)) return 115;
        atomic_bool cancelled = false;
        if (exportImagesTo(sources,png,changed,planner,limits,&cancelled,NULL,preview) != ToolInput ||
            exportImagesTo(sources,png,options,planner,limits,&cancelled,NULL,preview)) return 116;
        CGImageSourceRef out = CGImageSourceCreateWithURL((__bridge CFURLRef)png,NULL);
        CGImageRef saved = out ? CGImageSourceCreateImageAtIndex(out,0,NULL) : NULL;
        BOOL matches = check(saved);
        if (saved) CGImageRelease(saved);
        if (out) CFRelease(out);
        if (!matches || unlink(png.fileSystemRepresentation)) return 117;
        atomic_store(&preview->cancelled,true);
        if ([preview matches:sources options:options] || [preview prepare:planner limits:limits] != ToolCancel)
            return 118;
    }
    return ToolOK;
}

int rustshot_image_tools_fixture(Planner planner, ToolLimits limits) {
    @autoreleasepool {
        char root[PATH_MAX];
        if (!realpath(NSTemporaryDirectory().fileSystemRepresentation, root)) return ToolSave;
        NSURL *dir = [[NSURL fileURLWithFileSystemRepresentation:root isDirectory:YES relativeToURL:nil]
                       URLByAppendingPathComponent:NSUUID.UUID.UUIDString isDirectory:YES];
        if (![NSFileManager.defaultManager createDirectoryAtURL:dir withIntermediateDirectories:NO
            attributes:@{NSFilePosixPermissions: @(0700)} error:NULL]) return ToolSave;
        NSURL *first = [dir URLByAppendingPathComponent:@"z.png"];
        NSURL *second = [dir URLByAppendingPathComponent:@"a.png"];
        NSArray *sources = @[first, second];
        NSURL *png = [dir URLByAppendingPathComponent:@"collage.png"];
        NSURL *gif = [dir URLByAppendingPathComponent:@"animation.gif"];
        NSURL *pdf = [dir URLByAppendingPathComponent:@"book.pdf"];
        atomic_bool cancel = false;
        @try {
            if (!colourSource(first, YES) || !colourSource(second, NO)) return ToolInput;
            // Cancel exactly at the publication boundary, after the source
            // exists. No timing dependency or interaction with the status bar.
            int parent = gLocal(dir.path,YES);
            if (parent < 0) return 97;
            atomic_bool retired = false;
            bool stopped = retireImageExport(&retired) &&
                publishImageFile(parent,first.lastPathComponent.fileSystemRepresentation,
                    parent,png.lastPathComponent.fileSystemRepresentation,&retired) == ToolCancel;
            close(parent);
            if (!stopped || ![NSFileManager.defaultManager fileExistsAtPath:first.path] ||
                [NSFileManager.defaultManager fileExistsAtPath:png.path]) return 98;
            ToolOptions pages = {.mode=RSPdf};
            if (exportImages(@[first],pdf,pages,planner,limits,&cancel) ||
                !pdfMatches(pdf,1,YES,YES)) return 91;
            if (exportImages(sources,pdf,pages,planner,limits,&cancel) != ToolExists ||
                !pdfMatches(pdf,1,YES,YES) || unlink(pdf.fileSystemRepresentation)) return 92;
            for (uint32_t mode = RSVertical; mode <= RSAnimation; ++mode) {
                ToolOptions options = {.mode=mode,.columns=2,.seconds=.25,.colors=256};
                NSURL *target = mode == RSAnimation ? gif : png;
                int result = exportImages(sources, target, options, planner, limits, &cancel);
                if (result) return 10 * (mode + 1) + result;
                if (exportImages(sources, target, options, planner, limits, &cancel) != ToolExists)
                    return 60;
                CGImageSourceRef source = CGImageSourceCreateWithURL((__bridge CFURLRef)target, NULL);
                if (!source) return 61;
                bool horizontal = mode == RSHorizontal || mode == RSGrid;
                bool animated = mode == RSAnimation;
                bool ok = CGImageSourceGetCount(source) == (animated ? 2 : 1) &&
                    (!animated || gifFixtureOptions(target,source,options.colors,options.seconds)) &&
                    expectedPixel(source, 0, 1, 1, true) &&
                    expectedPixel(source, animated ? 1 : 0, horizontal ? 9 : 1,
                                  horizontal || animated ? 1 : 9, false);
                CFRelease(source);
                if (!ok) return 70 + mode;
                unlink(target.fileSystemRepresentation);
            }
            ToolOptions localOptions = {.mode=RSHorizontal,.columns=2,.sizing=2,.filter=1};
            RSCollage *local = [[RSCollage alloc] initWithSources:sources options:localOptions];
            if ([local prepare:planner limits:limits] || local.canvas.width != 960 ||
                local.canvas.height != 480 || ![local unchanged:&cancel]) return 104;
            // Repeat with in-memory history, after removing both input paths.
            // Exchange order before export. No pasteboard or window is used.
            NSData *red = [NSData dataWithContentsOfURL:first], *blue = [NSData dataWithContentsOfURL:second];
            RSHistoryBytes parts[] = {{red.bytes,red.length},{blue.bytes,blue.length}};
            NSMutableArray<RSHistoryImage *> *history = copyHistory(parts,2,limits);
            if (!history || unlink(first.fileSystemRepresentation) || unlink(second.fileSystemRepresentation)) return 81;
            if (exportImagesTo(sources,png,localOptions,planner,limits,&cancel,NULL,local) != ToolInput ||
                [NSFileManager.defaultManager fileExistsAtPath:png.path]) return 105;
            int composed = collageFixture(history,png,planner,limits);
            if (composed) return composed;
            if (prepareHistory(history,limits,&cancel) || !history[0].preview || !history[1].preview) return 82;
            [history exchangeObjectAtIndex:0 withObjectAtIndex:1];
            if (history[0].index != 1 || history[1].index != 0) return 83;
            pages.columns = 1;
            pages.gap = 24;
            if (exportImages(history,pdf,pages,planner,limits,&cancel) ||
                !pdfMatches(pdf,2,NO,NO) || unlink(pdf.fileSystemRepresentation)) return 93;
            for (int n=0; n<2; ++n) {
                NSURL *target = n ? gif : png;
                ToolOptions layout = {.mode=n ? RSAnimation : RSHorizontal,.columns=2,.seconds=.25,.colors=64};
                if (exportImages(history,target,layout,planner,limits,&cancel)) return 84;
                CGImageSourceRef out = CGImageSourceCreateWithURL((__bridge CFURLRef)target,NULL);
                if (!out) return 85;
                bool match = (!n || gifFixtureOptions(target,out,layout.colors,layout.seconds)) &&
                    expectedPixel(out,0,1,1,false) && expectedPixel(out,n,n ? 1 : 9,1,true);
                CFRelease(out);
                if (!match || unlink(target.fileSystemRepresentation)) return 86;
            }
            ToolOptions invalid = {.mode=RSAnimation,.columns=2,.seconds=.25,.colors=96};
            if (exportImages(history,gif,invalid,planner,limits,&cancel) != ToolSave ||
                [NSFileManager.defaultManager fileExistsAtPath:gif.path]) return 96;
            history[1].data = [@"invalid" dataUsingEncoding:NSUTF8StringEncoding];
            if (exportImages(history,pdf,pages,planner,limits,&cancel) != ToolInput ||
                [NSFileManager.defaultManager fileExistsAtPath:pdf.path]) return 94;
            if (prepareHistory(history,limits,&cancel) != ToolInput) return 87;
            atomic_store(&cancel, true);
            if (prepareHistory(history,limits,&cancel) != ToolCancel) return 88;
            if (exportImages(history,pdf,pages,planner,limits,&cancel) != ToolCancel ||
                [NSFileManager.defaultManager fileExistsAtPath:pdf.path]) return 95;
            ToolOptions options = {.mode=RSVertical,.columns=1,.seconds=.25};
            if (exportImages(sources, png, options, planner, limits, &cancel) != ToolCancel ||
                [NSFileManager.defaultManager fileExistsAtPath:png.path]) return 80;
            return ToolOK;
        } @catch (NSException *exception) {
            return 90;
        } @finally {
            for (NSURL *url in @[first, second, png, gif, pdf]) unlink(url.fileSystemRepresentation);
            rmdir(dir.fileSystemRepresentation);
        }
    }
}
