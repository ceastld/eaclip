// Local, static ImageIO sources only. The Rust planner validates and positions
// every image before any full-size output bitmap or destination is created.
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <errno.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdio.h>
#include <sys/stat.h>
#include <unistd.h>

extern void rustshot_gallery_saved(NSURL *);

typedef struct { size_t items; uint64_t pixels; uint32_t side; } ToolLimits;
typedef struct { uint32_t width, height; } ToolSize;
typedef struct { uint32_t x, y, width, height; } ToolPlacement;
typedef bool (*Planner)(const ToolSize *, size_t, uint32_t, uint32_t, uint32_t,
                        ToolPlacement *, ToolSize *);
typedef struct { uint32_t mode, columns, gap; double seconds; } ToolOptions;
enum { RSVertical, RSHorizontal, RSGrid, RSLongImage, RSAnimation };
enum { ToolOK, ToolCount, ToolInput, ToolSizeError, ToolExists, ToolSave, ToolCancel };

static NSString *toolError(int status) {
    switch (status) {
        case ToolCount: return @"请选择 2 至 4096 张本地静态图片。";
        case ToolInput: return @"无法打开图片，请检查文件是否已下载到本地、格式是否受支持，且不是动图或多页文件。";
        case ToolSizeError: return @"图片过大。输入和输出各限 3200 万像素，单边最多 65535 像素。GIF 按全部帧合计。";
        case ToolExists: return @"文件已存在，请选择其他文件名。";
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
    if (!w || !h || w > limits.side || h > limits.side || w * h > *remaining) return ToolSizeError;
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
        preview.title = [NSString stringWithFormat:@"历史图片 %lu    %llu × %llu px",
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

static int readStaticImage(id input, ToolLimits limits, uint64_t *remaining,
                           NSMutableArray *images, ToolSize *size) {
    if ([input isKindOfClass:RSHistoryImage.class]) {
        RSHistoryImage *item = input;
        CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)item.data,NULL);
        if (!source) return ToolInput;
        @try {
            return decodeStaticImage(source,limits,remaining,images,size,images ? nil : item);
        } @finally { CFRelease(source); }
    }
    NSURL *url = input;
    struct stat st;
    NSNumber *local = nil;
    if (!url.isFileURL || ![url getResourceValue:&local forKey:NSURLVolumeIsLocalKey error:NULL] ||
        !local.boolValue || lstat(url.fileSystemRepresentation, &st) || !S_ISREG(st.st_mode) ||
        st.st_size <= 0 || (uint64_t)st.st_size > limits.pixels * 4 + 1024 * 1024) return ToolInput;
#ifdef SF_DATALESS
    if (st.st_flags & SF_DATALESS) return ToolInput;
#endif
    CGImageSourceRef source = CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL);
    if (!source) return ToolInput;
    @try {
        return decodeStaticImage(source,limits,remaining,images,size,nil);
    } @finally {
        CFRelease(source);
    }
}

static CGContextRef newBitmap(ToolSize size) {
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return NULL;
    CGContextRef context = CGBitmapContextCreate(NULL, size.width, size.height, 8, size.width * 4,
        space, kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(space);
    return context;
}

static int encodeImages(NSArray *images, ToolOptions options, ToolSize canvas,
                        const ToolPlacement *positions, NSURL *file, atomic_bool *cancel) {
    BOOL gif = options.mode == RSAnimation;
    CGContextRef context = newBitmap(canvas);
    if (!context) return ToolSizeError;
    CGImageDestinationRef destination = CGImageDestinationCreateWithURL((__bridge CFURLRef)file,
        gif ? CFSTR("com.compuserve.gif") : CFSTR("public.png"), gif ? images.count : 1, NULL);
    if (!destination) {
        CGContextRelease(context);
        return ToolSave;
    }
    @try {
        NSDictionary *timing = nil;
        if (gif) {
            NSDictionary *loop = @{(__bridge NSString *)kCGImagePropertyGIFDictionary:
                @{(__bridge NSString *)kCGImagePropertyGIFLoopCount: @0}};
            CGImageDestinationSetProperties(destination, (__bridge CFDictionaryRef)loop);
            timing = @{(__bridge NSString *)kCGImagePropertyGIFDictionary:
                @{(__bridge NSString *)kCGImagePropertyGIFDelayTime: @(options.seconds)}};
        }
        CGRect bounds = CGRectMake(0, 0, canvas.width, canvas.height);
        CGContextClearRect(context, bounds);
        CGContextSetInterpolationQuality(context, kCGInterpolationHigh);
        for (NSUInteger i = 0; i < images.count; i++) {
            if (atomic_load(cancel)) return ToolCancel;
            if (gif) {
                CGContextSetRGBFillColor(context, 1, 1, 1, 1);
                CGContextFillRect(context, bounds);
            }
            ToolPlacement p = positions[i];
            // The layout uses top-left pixel coordinates. Quartz starts at the bottom.
            CGRect rect = CGRectMake(p.x, canvas.height - p.y - p.height, p.width, p.height);
            CGContextDrawImage(context, rect, (__bridge CGImageRef)images[i]);
            if (gif || i + 1 == images.count) {
                CGImageRef frame = CGBitmapContextCreateImage(context);
                if (!frame) return ToolSave;
                CGImageDestinationAddImage(destination, frame, (__bridge CFDictionaryRef)timing);
                CGImageRelease(frame);
            }
        }
        return CGImageDestinationFinalize(destination) ? ToolOK : ToolSave;
    } @finally {
        CFRelease(destination);
        CGContextRelease(context);
    }
}

static int exportImages(NSArray *urls, NSURL *target, ToolOptions options,
                        Planner planner, ToolLimits limits, atomic_bool *cancel) {
    if (urls.count < 2 || urls.count > limits.items) return ToolCount;
    struct stat st;
    if (!target.isFileURL) return ToolSave;
    if (!lstat(target.fileSystemRepresentation, &st)) return ToolExists;
    if (errno != ENOENT) return ToolSave;
    NSMutableArray *images = [NSMutableArray arrayWithCapacity:urls.count];
    NSMutableData *sizes = [NSMutableData dataWithLength:urls.count * sizeof(ToolSize)];
    NSMutableData *cells = [NSMutableData dataWithLength:urls.count * sizeof(ToolPlacement)];
    ToolSize *input = sizes.mutableBytes;
    uint64_t remaining = limits.pixels;
    for (NSUInteger i = 0; i < urls.count; ++i) {
        @autoreleasepool {
            if (atomic_load(cancel)) return ToolCancel;
            int status = readStaticImage(urls[i], limits, &remaining, images, &input[i]);
            if (status) return status;
        }
    }
    ToolSize canvas;
    if (!planner(sizes.bytes, urls.count, options.mode, options.columns, options.gap,
                 cells.mutableBytes, &canvas)) return ToolSizeError;
    NSURL *parent = target.URLByDeletingLastPathComponent;
    NSString *name = [@".eaclip-images-" stringByAppendingString:NSUUID.UUID.UUIDString];
    NSURL *folder = [parent URLByAppendingPathComponent:name isDirectory:YES];
    if (![NSFileManager.defaultManager createDirectoryAtURL:folder withIntermediateDirectories:NO
        attributes:@{NSFilePosixPermissions: @(0700)} error:NULL]) return ToolSave;
    NSURL *file = [folder URLByAppendingPathComponent:target.lastPathComponent];
    @try {
        int status = encodeImages(images, options, canvas, cells.bytes, file, cancel);
        if (status) return status;
        if (atomic_load(cancel)) return ToolCancel;
        // Also protect an existing destination created while encoding.
        if (renamex_np(file.fileSystemRepresentation, target.fileSystemRepresentation, RENAME_EXCL))
            return errno == EEXIST ? ToolExists : ToolSave;
        return ToolOK;
    } @finally {
        unlink(file.fileSystemRepresentation);
        rmdir(folder.fileSystemRepresentation);
    }
}

static atomic_bool toolsBusy;
bool rustshot_image_tools_busy(void) { return atomic_load(&toolsBusy); }

static NSMutableArray<RSHistoryImage *> *copyHistory(const RSHistoryBytes *parts, size_t count, ToolLimits limits) {
    if (!parts || count<2 || count>limits.items) return nil;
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
    if (items.count<2 || items.count>limits.items) return ToolCount;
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
- (void)choose:(Planner)planner limits:(ToolLimits)limits;
- (void)chooseHistory:(NSMutableArray<RSHistoryImage *> *)items planner:(Planner)planner limits:(ToolLimits)limits;
- (void)chooseOutput;
@end

@implementation EaClipImageTools {
    Planner _planner;
    ToolLimits _limits;
    NSMutableArray *_sources;
    BOOL _history;
    NSSavePanel *_save;
    NSTableView *_table;
    NSPopUpButton *_mode, *_columns, *_gap, *_speed;
    NSStatusItem *_progress;
    atomic_bool _cancel;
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
}

- (void)modeChanged:(id)sender {
    BOOL gif = _mode.indexOfSelectedItem == RSAnimation;
    _columns.enabled = _mode.indexOfSelectedItem == RSGrid;
    _gap.enabled = !gif;
    _speed.enabled = gif;
    NSString *name = _save.nameFieldStringValue.stringByDeletingPathExtension;
    _save.allowedContentTypes = gif ? @[UTTypeGIF] : @[UTTypePNG];
    _save.nameFieldStringValue = [name stringByAppendingPathExtension:gif ? @"gif" : @"png"];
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
    NSView *box = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 440, 272)];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 110, 440, 158)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    _table = [[NSTableView alloc] initWithFrame:NSMakeRect(0, 0, 416, 158)];
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"source"];
    column.width = 410;
    [_table addTableColumn:column];
    _table.headerView = nil;
    _table.rowHeight = _history ? 34 : 22;
    _table.dataSource = self;
    _table.delegate = self;
    scroll.documentView = _table;
    [box addSubview:scroll];
    [_table reloadData];
    [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
    NSArray *labels = @[@"上移", _history ? @"恢复选择顺序" : @"按文件名排序", @"下移"];
    for (NSInteger i = 0; i < 3; ++i) {
        NSButton *button = [NSButton buttonWithTitle:labels[i] target:self action:@selector(order:)];
        button.tag = i - 1;
        button.frame = NSMakeRect(i * 148, 76, 144, 28);
        [box addSubview:button];
    }
    _mode = [self picker:@[@"纵向拼接", @"横向拼接", @"网格拼图", @"等宽长图", @"GIF 动图"]
        title:@"布局" frame:NSMakeRect(52, 39, 162, 28) view:box];
    _mode.target = self;
    _mode.action = @selector(modeChanged:);
    _columns = [self picker:@[@"2", @"3", @"4", @"5", @"6", @"7", @"8"]
        title:@"列数" frame:NSMakeRect(281, 39, 156, 28) view:box];
    _gap = [self picker:@[@"0 px", @"4 px", @"8 px", @"16 px", @"32 px"]
        title:@"间距" frame:NSMakeRect(52, 5, 162, 28) view:box];
    _speed = [self picker:@[@"0.1 秒", @"0.25 秒", @"0.5 秒", @"1 秒", @"2 秒"]
        title:@"每帧" frame:NSMakeRect(281, 5, 156, 28) view:box];
    [_speed selectItemAtIndex:2];
    return box;
}

- (void)complete:(int)status target:(NSURL *)target {
    if (_progress) [NSStatusBar.systemStatusBar removeStatusItem:_progress];
    _progress = nil;
    if (status == ToolOK) {
        rustshot_gallery_saved(target);
        [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[target]];
    } else if (status != ToolCancel) {
        NSAlert *alert = [NSAlert new];
        alert.messageText = @"EaClip 图片工具";
        alert.informativeText = toolError(status);
        [alert runModal];
    }
    atomic_store(&toolsBusy, false);
}

- (void)cancel:(id)sender {
    atomic_store(&_cancel, true);
    _progress.button.title = @"正在取消…";
}

- (void)progress:(NSString *)title {
    _progress = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    _progress.button.title = title;
    NSMenu *menu = [NSMenu new];
    [menu addItemWithTitle:@"取消" action:@selector(cancel:) keyEquivalent:@""].target = self;
    _progress.menu = menu;
}

- (void)exportTo:(NSURL *)target {
    ToolOptions options = {(uint32_t)_mode.indexOfSelectedItem,
                           (uint32_t)_columns.titleOfSelectedItem.intValue,
                           (uint32_t)_gap.titleOfSelectedItem.intValue,
                           _speed.titleOfSelectedItem.doubleValue};
    NSArray *ordered = [_sources copy];
    [self progress:@"正在合成图片…"];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            int status;
            @try {
                status = exportImages(ordered, target, options, self->_planner, self->_limits, &self->_cancel);
            } @catch (NSException *exception) {
                status = ToolSave;
            }
            dispatch_async(dispatch_get_main_queue(), ^{ [self complete:status target:target]; });
        }
    });
}

- (BOOL)panel:(id)sender validateURL:(NSURL *)url error:(NSError **)error {
    struct stat info;
    if (lstat(url.fileSystemRepresentation, &info) && errno == ENOENT) return YES;
    if (error) *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteFileExistsError
        userInfo:@{NSLocalizedDescriptionKey:toolError(ToolExists)}];
    return NO;
}

- (void)chooseOutput {
    _save = [NSSavePanel savePanel];
    _save.title = @"拼接图片与制作 GIF";
    _save.prompt = @"导出";
    _save.delegate = self;
    _save.canCreateDirectories = YES;
    _save.nameFieldStringValue = @"EaClip";
    _save.accessoryView = [self controls];
    [self modeChanged:nil];
    [_save beginWithCompletionHandler:^(NSModalResponse response) {
        NSURL *target = self->_save.URL;
        self->_save = nil;
        if (response != NSModalResponseOK || !target) {
            [self complete:ToolCancel target:nil];
        } else {
            [self exportTo:target];
        }
    }];
}

- (void)chooseHistory:(NSMutableArray<RSHistoryImage *> *)items planner:(Planner)planner limits:(ToolLimits)limits {
    _planner = planner;
    _limits = limits;
    _history = YES;
    atomic_init(&_cancel,false);
    [self progress:@"正在准备选中的图片…"];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            int status = ToolInput;
            @try { status = prepareHistory(items,limits,&self->_cancel); }
            @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                if (atomic_load(&self->_cancel)) { [self complete:ToolCancel target:nil]; return; }
                if (status) { [self complete:status target:nil]; return; }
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
    panel.title = @"选择两张或更多本地静态图片";
    panel.prompt = @"排列图片";
    panel.allowedContentTypes = @[UTTypeImage];
    panel.allowsMultipleSelection = YES;
    panel.canChooseDirectories = NO;
    panel.resolvesAliases = NO;
    [panel beginWithCompletionHandler:^(NSModalResponse response) {
        if (response != NSModalResponseOK) {
            [self complete:ToolCancel target:nil];
        } else if (panel.URLs.count < 2 || panel.URLs.count > limits.items) {
            [self complete:ToolCount target:nil];
        } else {
            self->_sources = [panel.URLs mutableCopy];
            dispatch_async(dispatch_get_main_queue(), ^{ [self chooseOutput]; });
        }
    }];
}
@end

int rustshot_image_tools_history(Planner planner, ToolLimits limits, const RSHistoryBytes *parts, size_t count) {
    @autoreleasepool {
        if (!NSThread.isMainThread) return 1;
        if (atomic_exchange(&toolsBusy,true)) return 2;
        @try {
            NSMutableArray *items = copyHistory(parts,count,limits);
            if (!items) { atomic_store(&toolsBusy,false); return 3; }
            [[EaClipImageTools new] chooseHistory:items planner:planner limits:limits];
            return 0;
        } @catch (NSException *error) {
            atomic_store(&toolsBusy,false);
            return 3;
        }
    }
}

int rustshot_image_tools_open(Planner planner, ToolLimits limits) {
    @autoreleasepool {
        if (!NSThread.isMainThread) return 1;
        if (atomic_exchange(&toolsBusy, true)) return 2;
        @try {
            [[EaClipImageTools new] choose:planner limits:limits];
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

int rustshot_image_tools_fixture(Planner planner, ToolLimits limits) {
    @autoreleasepool {
        NSURL *dir = [[NSURL fileURLWithPath:NSTemporaryDirectory() isDirectory:YES]
                       URLByAppendingPathComponent:NSUUID.UUID.UUIDString isDirectory:YES];
        if (![NSFileManager.defaultManager createDirectoryAtURL:dir withIntermediateDirectories:NO
            attributes:@{NSFilePosixPermissions: @(0700)} error:NULL]) return ToolSave;
        NSURL *first = [dir URLByAppendingPathComponent:@"z.png"];
        NSURL *second = [dir URLByAppendingPathComponent:@"a.png"];
        NSArray *sources = @[first, second];
        NSURL *png = [dir URLByAppendingPathComponent:@"collage.png"];
        NSURL *gif = [dir URLByAppendingPathComponent:@"animation.gif"];
        atomic_bool cancel = false;
        @try {
            if (!colourSource(first, YES) || !colourSource(second, NO)) return ToolInput;
            for (uint32_t mode = RSVertical; mode <= RSAnimation; ++mode) {
                ToolOptions options = {mode, 2, 0, .25};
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
                    expectedPixel(source, 0, 1, 1, true) &&
                    expectedPixel(source, animated ? 1 : 0, horizontal ? 9 : 1,
                                  horizontal || animated ? 1 : 9, false);
                CFRelease(source);
                if (!ok) return 70 + mode;
                unlink(target.fileSystemRepresentation);
            }
            // Repeat with in-memory history, after removing both input paths.
            // Exchange order before export. No pasteboard or window is used.
            NSData *red = [NSData dataWithContentsOfURL:first], *blue = [NSData dataWithContentsOfURL:second];
            RSHistoryBytes parts[] = {{red.bytes,red.length},{blue.bytes,blue.length}};
            NSMutableArray<RSHistoryImage *> *history = copyHistory(parts,2,limits);
            if (!history || unlink(first.fileSystemRepresentation) || unlink(second.fileSystemRepresentation)) return 81;
            if (prepareHistory(history,limits,&cancel) || !history[0].preview || !history[1].preview) return 82;
            [history exchangeObjectAtIndex:0 withObjectAtIndex:1];
            if (history[0].index != 1 || history[1].index != 0) return 83;
            for (int n=0; n<2; ++n) {
                NSURL *target = n ? gif : png;
                ToolOptions layout = {n ? RSAnimation : RSHorizontal,2,0,.25};
                if (exportImages(history,target,layout,planner,limits,&cancel)) return 84;
                CGImageSourceRef out = CGImageSourceCreateWithURL((__bridge CFURLRef)target,NULL);
                if (!out) return 85;
                bool match = expectedPixel(out,0,1,1,false) && expectedPixel(out,n,n ? 1 : 9,1,true);
                CFRelease(out);
                if (!match || unlink(target.fileSystemRepresentation)) return 86;
            }
            history[1].data = [@"invalid" dataUsingEncoding:NSUTF8StringEncoding];
            if (prepareHistory(history,limits,&cancel) != ToolInput) return 87;
            atomic_store(&cancel, true);
            if (prepareHistory(history,limits,&cancel) != ToolCancel) return 88;
            ToolOptions options = {RSVertical, 1, 0, .25};
            if (exportImages(sources, png, options, planner, limits, &cancel) != ToolCancel ||
                [NSFileManager.defaultManager fileExistsAtPath:png.path]) return 80;
            return ToolOK;
        } @catch (NSException *exception) {
            return 90;
        } @finally {
            for (NSURL *url in @[first, second, png, gif]) unlink(url.fileSystemRepresentation);
            rmdir(dir.fileSystemRepresentation);
        }
    }
}
