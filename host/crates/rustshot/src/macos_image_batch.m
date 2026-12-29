// Split one managed snapshot or export an ordered batch. Only the new
// directory becomes visible. Never reopen source files or use a pasteboard.
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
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

enum { RSMaxPieces = 128 };
typedef struct { uint32_t x, y, width, height, row, column; } RSCell;
typedef size_t (*RSPlanner)(uint32_t, uint32_t, uint32_t, const char *, const char *, RSCell *, size_t);
typedef struct { const uint8_t *bytes; size_t len; } RSBatchPart;
typedef struct { BOOL jpeg; double quality; uint32_t longest; } RSBatchOptions;

static ToolSize batchSize(CGImageRef source, RSBatchOptions options) {
    size_t w = CGImageGetWidth(source), h = CGImageGetHeight(source);
    double scale = options.longest ? MIN(1., (double)options.longest / MAX(w,h)) : 1.;
    return (ToolSize){MAX(1,lround(w*scale)),MAX(1,lround(h*scale))};
}

// The preview and final output both use a top-left origin and the final
// scaled pixel dimensions. JPEG gets its opaque white background first.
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

static NSData *batchEncode(CGImageRef source, RSBatchOptions options, RSWatermark *mark) {
    ToolSize size = batchSize(source,options);
    CGContextRef context = NULL;
    CGImageRef converted = NULL;
    CGImageDestinationRef dst = NULL;
    @try {
        if (options.jpeg || mark || CGImageGetWidth(source) != size.width || CGImageGetHeight(source) != size.height) {
            context = newBitmap(size);
            if (!context) return nil;
            CGContextTranslateCTM(context,0,size.height);
            CGContextScaleCTM(context,1,-1);
            batchDraw(context,source,size,options.jpeg,mark);
            converted = CGBitmapContextCreateImage(context);
            if (!converted) return nil;
        }
        NSMutableData *data = [NSMutableData data];
        dst = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)data,
            options.jpeg ? CFSTR("public.jpeg") : CFSTR("public.png"),1,NULL);
        if (!dst) return nil;
        NSDictionary *props = options.jpeg ?
            @{(__bridge NSString *)kCGImageDestinationLossyCompressionQuality:@(options.quality)} : @{};
        CGImageDestinationAddImage(dst,converted ?: source,(__bridge CFDictionaryRef)props);
        if (!CGImageDestinationFinalize(dst) || !data.length) return nil;
        return data;
    } @finally {
        if (dst) CFRelease(dst);
        if (converted) CGImageRelease(converted);
        if (context) CGContextRelease(context);
    }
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
                         NSURL *__strong *recovery, RSWatermark *mark, const struct stat *expectedParent) {
    BOOL slicing = split != NULL;
    size_t count = slicing ? plan.length / sizeof(RSCell) : images.count;
    if (count < 2 || count > RSMaxPieces || (slicing && count*sizeof(RSCell) != plan.length) ||
        !isfinite(options.quality) || options.quality < 0 || options.quality > 1 ||
        !destination.isFileURL || !gPathOK(destination.path)) return ToolInput;
    if (atomic_load(cancel)) return ToolCancel;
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
        uint64_t remaining = 256000000, space = 512ULL * 1024 * 1024;
        for (size_t i=0; i<count; ++i) {
            @autoreleasepool {
                if (atomic_load(cancel)) return ToolCancel;
                CGImageRef image = NULL;
                @try {
                    NSString *ext = options.jpeg ? @"jpg" : @"png";
                    NSString *name;
                    if (slicing) {
                        RSCell cell;
                        [plan getBytes:&cell range:NSMakeRange(i*sizeof(cell),sizeof(cell))];
                        if (!cell.width || !cell.height || (uint64_t)cell.x+cell.width > CGImageGetWidth(split) ||
                            (uint64_t)cell.y+cell.height > CGImageGetHeight(split)) return ToolInput;
                        image = CGImageCreateWithImageInRect(split,CGRectMake(cell.x,cell.y,cell.width,cell.height));
                        if (!image) return ToolInput;
                        name = [NSString stringWithFormat:@"%03zu-r%03u-c%03u.%@",i+1,cell.row,cell.column,ext];
                    } else {
                        int result = rustshot_decode_still(images[i],&remaining,&image);
                        if (result) return result;
                        name = [NSString stringWithFormat:@"%03zu.%@",i+1,ext];
                    }
                    if (atomic_load(cancel)) return ToolCancel;
                    NSData *encoded = batchEncode(image,options,mark);
                    if (!encoded) return ToolSave;
                    if (encoded.length > space) return ToolOutputLimit;
                    space -= encoded.length;
                    [names addObject:name];
                    if (!batchFile(work,name,encoded,&records[i],cancel))
                        return atomic_load(cancel) ? ToolCancel : ToolSave;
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
@interface RSBatchPanel : NSObject <NSTextFieldDelegate,NSOpenSavePanelDelegate>
- (void)start:(NSArray<NSData *> *)sources planner:(RSPlanner)planner;
@end

@implementation RSBatchPanel {
    NSArray<NSData *> *_sources;
    RSPlanner _planner;
    NSOpenPanel *_panel;
    RSGridPreview *_preview;
    NSTextField *_columns, *_rows, *_status;
    NSPopUpButton *_mode, *_format, *_size;
    NSSlider *_quality;
    NSButton *_includeMark;
    struct stat _watermarkParent;
    NSStatusItem *_progress;
    atomic_int _cancel;
    NSURL *_recovery;
}

- (void)cancel:(id)sender {
    if (batchClaim(&_cancel,BatchCancelled)) _progress.button.title = @"正在取消…";
    else if (atomic_load(&_cancel) == BatchPublishing) _progress.button.title = @"正在完成导出…";
}

- (void)progress:(NSString *)text {
    _progress = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    _progress.button.title = text;
    NSMenu *menu = [NSMenu new];
    [menu addItemWithTitle:@"取消导出" action:@selector(cancel:) keyEquivalent:@""].target = self;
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
    atomic_store(&batchBusy,false);
    if (!result && folder) [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[folder]];
    else if (result != ToolCancel || _recovery) {
        NSAlert *alert = [NSAlert new];
        alert.messageText = @"图片导出未完成";
        alert.informativeText = _recovery ? [NSString stringWithFormat:
            @"无法确认临时图片已全部移除，请检查原保存位置。\n%@",_recovery.path] : result == ToolSizeError ?
            @"每张图片最多 3200 万像素，整批最多 2.56 亿像素。" :
            result == ToolOutputLimit ? @"导出结果合计不能超过 512 MiB。" : rsImageToolError(result);
        [alert runModal];
    }
}

- (void)controlTextDidChange:(NSNotification *)notification { [self refresh:nil]; }

- (void)refresh:(id)sender {
    _quality.enabled = _format.indexOfSelectedItem == 1;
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
        [NSString stringWithFormat:@"%zu × %zu px   ·   %zu 块，按行编号",CGImageGetWidth(image),CGImageGetHeight(image),count]
        : @"请分成 2 至 128 块，每块至少 1 像素。比例可填 1:2。";
    _status.textColor = count ? NSColor.secondaryLabelColor : NSColor.systemRedColor;
}

- (BOOL)panel:(id)sender validateURL:(NSURL *)url error:(NSError **)error {
    [self refresh:nil];
    if (_preview && !_preview.cells.length) {
        if (error) *error = [NSError errorWithDomain:@"EaClip.ImageSplit" code:1
            userInfo:@{NSLocalizedDescriptionKey:_status.stringValue}];
        return NO;
    }
    return YES;
}

- (RSBatchOptions)options {
    RSBatchOptions options = {_format.indexOfSelectedItem == 1,_quality.doubleValue,0};
    if (_size) {
        uint32_t sizes[] = {0,640,1280,1920,2560};
        NSInteger index = _size.indexOfSelectedItem;
        if (index>0 && index<=4) options.longest = sizes[index];
    }
    return options;
}

- (void)export:(NSURL *)parent watermark:(RSWatermark *)mark {
    [self refresh:nil];
    if ((_preview && !_preview.cells.length) || !parent.isFileURL) { [self finish:ToolInput at:nil]; return; }
    RSBatchOptions options = self.options;
    NSString *name = [NSString stringWithFormat:@"EaClip-%@-%@",_preview ? @"Split":@"Batch",
                      [NSUUID.UUID.UUIDString substringToIndex:8]];
    NSURL *target = [parent URLByAppendingPathComponent:name isDirectory:YES];
    NSData *plan = _preview.cells;
    id raster = _preview.raster;
    [self progress:@"正在导出图片…"];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            int result;
            struct stat folder = {0};
            NSURL *recovery = nil;
            @try { result = batchExportTo(self->_sources,(__bridge CGImageRef)raster,plan,options,
                target,&self->_cancel,&folder,&recovery,mark,mark ? &self->_watermarkParent : NULL); }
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
    [self progress:@"正在准备水印预览…"];
    RSBatchOptions options = self.options;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            uint64_t remaining = 32000000;
            CGImageRef image = NULL;
            int result = ToolInput;
            @try { result = rustshot_decode_still(self->_sources.firstObject,&remaining,&image); }
            @catch (NSException *e) {}
            id pixels = CFBridgingRelease(image);
            dispatch_async(dispatch_get_main_queue(), ^{
                [self removeProgress];
                if (atomic_load(&self->_cancel)) { [self finish:ToolCancel at:nil]; return; }
                if (result || !pixels) { [self finish:result ?: ToolInput at:nil]; return; }
                ToolSize size = batchSize((__bridge CGImageRef)pixels,options);
                BOOL opened = rswEdit(nil,CGSizeMake(size.width,size.height),nil,
                    ^(CGContextRef ctx, RSWatermark *draft) {
                        batchDraw(ctx,(__bridge CGImageRef)pixels,size,options.jpeg,draft);
                    }, ^(BOOL applied, RSWatermark *mark) {
                        if (!applied || !mark) [self finish:ToolCancel at:nil];
                        else [self export:parent watermark:mark];
                    });
                if (!opened) [self finish:ToolInput at:nil];
            });
        }
    });
}

- (void)choose:(id)raster {
    _panel = [NSOpenPanel openPanel];
    _panel.title = raster ? @"分割图片" : @"批量导出";
    _panel.prompt = @"导出";
    _panel.message = @"选择保存位置，结果将放入新的子文件夹。JPEG 使用白色背景。";
    _panel.canChooseFiles = NO;
    _panel.canChooseDirectories = YES;
    _panel.canCreateDirectories = YES;
    _panel.resolvesAliases = NO;
    _panel.delegate = self;
    NSView *view = [[NSView alloc] initWithFrame:NSMakeRect(0,0,458,raster ? 253:108)];
    void (^caption)(NSString *,CGFloat,CGFloat) = ^(NSString *text,CGFloat x,CGFloat y) {
        NSTextField *label = [NSTextField labelWithString:text];
        [label sizeToFit];
        [label setFrameOrigin:NSMakePoint(x,y)];
        [view addSubview:label];
    };
    _format = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(70,4,96,28) pullsDown:NO];
    [_format addItemsWithTitles:@[@"PNG",@"JPEG"]];
    _format.action = @selector(refresh:);
    _format.target = self;
    caption(@"格式",16,10);
    [view addSubview:_format];
    caption(@"JPEG 质量",187,10);
    _quality = [NSSlider sliderWithValue:0.9 minValue:0.1 maxValue:1 target:nil action:NULL];
    _quality.frame = NSMakeRect(275,6,155,24);
    [view addSubview:_quality];
    if (raster) {
        _preview = [[RSGridPreview alloc] initWithFrame:NSMakeRect(10,81,211,164)];
        _preview.raster = raster;
        [view addSubview:_preview];
        _mode = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(235,207,201,28) pullsDown:NO];
        [_mode addItemsWithTitles:@[@"等分（列数 / 行数）",@"像素（每块宽 / 高）",@"比例（例如 1:2）"]];
        _mode.action = @selector(refresh:);
        _mode.target = self;
        [view addSubview:_mode];
        caption(@"列 / 宽",242,164);
        caption(@"行 / 高",242,121);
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
        caption([NSString stringWithFormat:@"按选择顺序导出 %lu 张图片，不放大小图。",(unsigned long)_sources.count],16,80);
        caption(@"最长边",16,46);
        _size = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(70,40,145,28) pullsDown:NO];
        [_size addItemsWithTitles:@[@"保留原尺寸",@"640 px",@"1280 px",@"1920 px",@"2560 px"]];
        [view addSubview:_size];
        _includeMark = [NSButton checkboxWithTitle:@"为整批添加水印…" target:nil action:NULL];
        _includeMark.frame = NSMakeRect(236,41,205,26);
        [view addSubview:_includeMark];
    }
    [self refresh:nil];
    _panel.accessoryView = view;
    [_panel setAccessoryViewDisclosed:YES];
    [_panel beginWithCompletionHandler:^(NSModalResponse response) {
        NSURL *parent = self->_panel.URL;
        self->_panel.delegate = nil;
        self->_panel = nil;
        if (response != NSModalResponseOK) [self finish:ToolCancel at:nil];
        else if (self->_includeMark.state == NSControlStateValueOn) [self prepareWatermark:parent];
        else [self export:parent watermark:nil];
    }];
}

- (void)start:(NSArray<NSData *> *)sources planner:(RSPlanner)planner {
    atomic_init(&_cancel,BatchWorking);
    _planner = planner;
    _sources = sources;
    if (sources.count > 1) { [self choose:nil]; return; }
    [self progress:@"正在准备分割预览…"];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            uint64_t remaining = 32000000;
            CGImageRef image = NULL;
            int result;
            @try { result = rustshot_decode_still(sources.firstObject,&remaining,&image); }
            @catch (NSException *error) { result = ToolInput; }
            id raster = CFBridgingRelease(image);
            dispatch_async(dispatch_get_main_queue(), ^{
                [self removeProgress];
                self->_sources = nil;
                if (atomic_load(&self->_cancel)) [self finish:ToolCancel at:nil];
                else if (result || !raster) [self finish:result ?: ToolInput at:nil];
                else {
                    @try { [self choose:raster]; }
                    @catch (NSException *error) { [self finish:ToolInput at:nil]; }
                }
            });
        }
    });
}
@end

int rustshot_batch_open(const RSBatchPart *parts, size_t count, RSPlanner planner) {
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
            [[RSBatchPanel new] start:items planner:planner];
            return 0;
        } @catch (NSException *error) {
            atomic_store(&batchBusy,false);
            return 3;
        }
    }
}

// No windows, source files, system pasteboard or gallery writes in this test.
static int batchExport(NSArray<NSData *> *images, CGImageRef split, NSData *plan, RSBatchOptions options,
                       NSURL *destination, atomic_int *cancel) {
    return batchExportTo(images,split,plan,options,destination,cancel,NULL,NULL,nil,NULL);
}

enum { BatchRed, BatchWhite, BatchClear };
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
        return pixel[0] > 220 && pixel[3] == 255 &&
            (expected == BatchWhite ? pixel[1] > 220 && pixel[2] > 220 : pixel[1] < 40 && pixel[2] < 40);
    } @finally {
        if (canvas) CGContextRelease(canvas);
        CGImageRelease(image);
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
        NSURL *one = [folder URLByAppendingPathComponent:@"001-r001-c001.png"];
        NSURL *two = [folder URLByAppendingPathComponent:@"002-r001-c002.png"];
        NSURL *a = [other URLByAppendingPathComponent:@"001.jpg"];
        NSURL *b = [other URLByAppendingPathComponent:@"002.jpg"];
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
            RSBatchOptions png = {NO,1,0}, jpg = {YES,.88,3};
            struct stat identity;
            if (batchExportTo(nil,image,plan,png,folder,&cancel,&identity,NULL,nil,NULL) ||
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
            if (!batchSample(batchEncode((__bridge CGImageRef)blank,png,mark),4,3,BatchClear) ||
                !batchSample(batchEncode((__bridge CGImageRef)blank,jpg,mark),3,2,BatchRed)) return 19;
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
            return [NSFileManager.defaultManager contentsOfDirectoryAtPath:parent.path error:NULL].count == 2 ? 0 : 13;
        } @catch (NSException *error) {
            return 14;
        } @finally {
            if (context) CGContextRelease(context);
            if (image) CGImageRelease(image);
            for (NSURL *file in @[one,two,a,b]) unlink(file.fileSystemRepresentation);
            rmdir(folder.fileSystemRepresentation);
            rmdir(other.fileSystemRepresentation);
            rmdir(parent.fileSystemRepresentation);
        }
    }
}
