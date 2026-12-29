// Explicit local media only. The catalog holds metadata, never thumbnails,
// pasteboard contents, drafts, recordings in progress or automatic captures.
#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import "macos_local_file.h"
#import "macos_gallery_gif.h"
#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <unistd.h>

extern int rustshot_macos_pin_image(const uint8_t *, size_t);
extern int rustshot_macos_edit_image(const uint8_t *, size_t);
extern int rustshot_macos_clipboard_version(int64_t *);

typedef NSDictionary<NSString *, id> *GalleryEntry;
typedef struct { uint64_t device, inode; } RSGFileID;
typedef NS_ENUM(NSInteger, GalleryChange) { GReload, GImport, GStar, GRemove, GClear };
typedef NS_ENUM(NSInteger, GalleryAction) { GOpen, GReveal, GCopy, GEdit, GPin, GConvert };
enum { MaxEntries = 2000, MaxIndex = 8 * 1024 * 1024, MaxImage = 64 * 1024 * 1024 };
static const char *IndexName = "index.json";

static NSString *gText(NSString *zh, NSString *en) {
    return [NSLocale.preferredLanguages.firstObject hasPrefix:@"zh"] ? zh : en;
}

static NSString *gKind(NSString *path) {
    if (!path.length) return nil;
    NSString *ext = path.pathExtension.lowercaseString;
    if ([ext isEqual:@"gif"]) return @"GIF";
    if ([@[@"mp4", @"mov", @"m4v"] containsObject:ext]) return @"Movie";
    if ([@[@"png", @"jpg", @"jpeg", @"bmp", @"tif", @"tiff", @"heic", @"heif", @"webp"]
            containsObject:ext]) return @"Image";
    return nil;
}

static int gCatalog(NSString *root) {
    int base = gLocal(root, YES);
    if (base < 0) return -1;
    const char *name = "RustShotGallery";
    int dir = -1;
    if (!mkdirat(base, name, 0700) || errno == EEXIST) dir = gChild(base, name, YES);
    close(base);
    if (dir < 0) return -1;
    struct stat info;
    if (fstat(dir, &info) || info.st_uid != geteuid() || (info.st_mode & 0022)) {
        close(dir);
        return -1;
    }
    return dir;
}

static NSString *gIdentity(int fd) {
    struct stat s;
    if (fstat(fd, &s) || !gResident(&s) || !S_ISREG(s.st_mode) || s.st_size <= 0) return nil;
    return [NSString stringWithFormat:@"%lld:%llu:%lld:%lld:%ld", (long long)s.st_dev,
        (unsigned long long)s.st_ino, (long long)s.st_size,
        (long long)s.st_mtimespec.tv_sec, s.st_mtimespec.tv_nsec];
}

static int gCurrent(GalleryEntry entry) {
    int fd = gLocal(entry[@"path"], NO);
    if (fd >= 0 && ![gIdentity(fd) isEqual:entry[@"identity"]]) {
        close(fd);
        return -1;
    }
    return fd;
}

static NSData *gRead(int fd, NSUInteger limit) {
    struct stat s;
    if (fstat(fd, &s) || !gResident(&s) || s.st_size <= 0 || s.st_size > (off_t)limit) return nil;
    NSMutableData *bytes = [NSMutableData dataWithLength:(NSUInteger)s.st_size];
    NSUInteger done = 0;
    while (done < bytes.length) {
        ssize_t n = pread(fd, (uint8_t *)bytes.mutableBytes + done, bytes.length - done, done);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return nil;
        done += n;
    }
    return bytes;
}

static BOOL gValidEntry(GalleryEntry row) {
    return [row isKindOfClass:NSDictionary.class] && gPathOK(row[@"path"]) &&
        [gKind(row[@"path"]) isEqual:row[@"kind"]] &&
        [row[@"identity"] isKindOfClass:NSString.class] &&
        [row[@"size"] isKindOfClass:NSNumber.class] && [row[@"size"] longLongValue] > 0 &&
        [row[@"added"] isKindOfClass:NSNumber.class] &&
        [row[@"star"] isKindOfClass:NSNumber.class];
}

static NSArray<GalleryEntry> *gLoad(int dir) {
    struct stat s;
    if (fstatat(dir, IndexName, &s, AT_SYMLINK_NOFOLLOW)) return errno == ENOENT ? @[] : nil;
    if (s.st_uid != geteuid() || s.st_nlink != 1) return nil;
    int fd = gChild(dir, IndexName, NO);
    if (fd < 0) return nil;
    NSData *data = gRead(fd, MaxIndex);
    close(fd);
    NSDictionary *json = data ? [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL] : nil;
    if (![json isKindOfClass:NSDictionary.class] || ![json[@"version"] isEqual:@1]) return nil;
    NSArray *rows = json[@"items"];
    if (![rows isKindOfClass:NSArray.class] || rows.count > MaxEntries) return nil;
    NSMutableSet *paths = [NSMutableSet set];
    for (GalleryEntry row in rows) {
        if (!gValidEntry(row) || [paths containsObject:row[@"path"]]) return nil;
        [paths addObject:row[@"path"]];
    }
    return rows;
}

static BOOL gStore(int dir, NSArray<GalleryEntry> *rows) {
    if (rows.count > MaxEntries) return NO;
    NSData *data = [NSJSONSerialization dataWithJSONObject:@{@"version":@1, @"items":rows}
        options:0 error:NULL];
    if (!data.length || data.length > MaxIndex) return NO;
    NSString *name = [@"." stringByAppendingString:NSUUID.UUID.UUIDString];
    const char *temporary = name.fileSystemRepresentation;
    int fd = openat(dir, temporary, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, 0600);
    if (fd < 0) return NO;
    NSUInteger written = 0;
    while (written < data.length) {
        ssize_t n = write(fd, (const uint8_t *)data.bytes + written, data.length - written);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        written += n;
    }
    BOOL ok = written == data.length && fsync(fd) == 0;
    if (close(fd)) ok = NO;
    if (ok && !renameat(dir, temporary, dir, IndexName)) return YES;
    unlinkat(dir, temporary, 0);
    return NO;
}

// Indexing reads only the selected file's metadata. The first thumbnail or
// explicit action validates content separately against the recorded identity.
static GalleryEntry gEntryChecked(NSURL *url, RSGFileID expected) {
    if (!url.isFileURL || (url.host.length && ![url.host.lowercaseString isEqual:@"localhost"]) ||
        url.user || url.password || url.port || url.query || url.fragment) return nil;
    NSString *path = url.path, *kind = gKind(path);
    if (!kind) return nil;
    int fd = gLocal(path, NO);
    if (fd < 0) return nil;
    struct stat s;
    NSString *identity = gIdentity(fd);
    BOOL valid = identity && fstat(fd, &s) == 0;
    close(fd);
    if (!valid || (expected.inode && (expected.device != (uint64_t)s.st_dev ||
                                      expected.inode != (uint64_t)s.st_ino))) return nil;
    return @{@"path":path, @"kind":kind, @"identity":identity, @"size":@(s.st_size),
             @"added":@((long long)NSDate.date.timeIntervalSince1970), @"star":@NO};
}

static GalleryEntry gEntry(NSURL *url) {
    return gEntryChecked(url, (RSGFileID){0});
}

static BOOL gMatches(GalleryEntry row, NSInteger filter, NSString *query) {
    if (filter == 4 && ![row[@"star"] boolValue]) return NO;
    if (filter >= 1 && filter <= 3 && ![row[@"kind"] isEqual:@[@"Image", @"GIF", @"Movie"][filter - 1]]) return NO;
    return !query.length || [row[@"path"] localizedStandardContainsString:query];
}

// AVFoundation sees a private, read-only source, never a pathname or network
// URL. Decoder range requests share a small budget on a serial delegate queue.
@interface RSGFilmSource : NSObject <AVAssetResourceLoaderDelegate>
@property(nonatomic) int handle;
@property(nonatomic) off_t size;
@property(nonatomic) NSUInteger remaining;
@property(nonatomic, copy) NSString *type;
@property(nonatomic, strong) NSURL *url;
@end

@implementation RSGFilmSource
- (void)dealloc { if (_handle >= 0) close(_handle); }
- (BOOL)resourceLoader:(AVAssetResourceLoader *)loader
    shouldWaitForLoadingOfRequestedResource:(AVAssetResourceLoadingRequest *)request {
    if (![request.request.URL isEqual:self.url]) return NO;
    AVAssetResourceLoadingContentInformationRequest *info = request.contentInformationRequest;
    info.contentType = self.type;
    info.contentLength = self.size;
    info.byteRangeAccessSupported = YES;
    AVAssetResourceLoadingDataRequest *data = request.dataRequest;
    if (data) {
        off_t pos = data.currentOffset;
        off_t start = data.requestedOffset;
        if (start < 0 || start > self.size || pos < start || data.requestedLength < 0) return NO;
        off_t end = data.requestsAllDataToEndOfResource ? self.size :
            start + MIN(self.size - start, (off_t)data.requestedLength);
        if (pos > end || end - pos > (off_t)self.remaining) return NO;
        while (pos < end && ![request isCancelled]) @autoreleasepool {
            NSUInteger wanted = (NSUInteger)MIN(end - pos, 128 * 1024);
            NSMutableData *part = [NSMutableData dataWithLength:wanted];
            ssize_t n = pread(self.handle, part.mutableBytes, wanted, pos);
            if (n < 0 && errno == EINTR) continue;
            if (n <= 0) {
                [request finishLoadingWithError:[NSError errorWithDomain:NSPOSIXErrorDomain code:EIO userInfo:nil]];
                return YES;
            }
            part.length = n;
            [data respondWithData:part];
            pos += n;
            self.remaining -= n;
        }
    }
    if (![request isCancelled]) [request finishLoading];
    return YES;
}
@end

static BOOL gMovieHeader(int fd) {
    uint8_t header[12];
    return pread(fd, header, sizeof(header), 0) == sizeof(header) &&
        (!memcmp(header + 4, "ftyp", 4) || !memcmp(header + 4, "moov", 4) ||
         !memcmp(header + 4, "mdat", 4) || !memcmp(header + 4, "wide", 4));
}

static AVURLAsset *gMovieAsset(int fd, GalleryEntry row, NSUInteger budget, id *lease) {
    if (!gMovieHeader(fd)) return nil;
    RSGFilmSource *source = [RSGFilmSource new];
    source.handle = dup(fd);
    if (source.handle < 0) return nil;
    source.size = [row[@"size"] longLongValue];
    source.remaining = budget;
    BOOL mov = [[row[@"path"] pathExtension].lowercaseString isEqual:@"mov"];
    source.type = mov ? UTTypeQuickTimeMovie.identifier : UTTypeMPEG4Movie.identifier;
    NSString *url = [NSString stringWithFormat:@"eaclip-media://local/%@.%@",NSUUID.UUID.UUIDString,mov ? @"mov" : @"mp4"];
    source.url = [NSURL URLWithString:url];
    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:source.url options:@{
        AVURLAssetReferenceRestrictionsKey: @(AVAssetReferenceRestrictionForbidAll),
        AVURLAssetPreferPreciseDurationAndTimingKey: @YES
    }];
    dispatch_queue_t reader = dispatch_queue_create("cc.alinko.gallery.movie", DISPATCH_QUEUE_SERIAL);
    [asset.resourceLoader setDelegate:source queue:reader];
    *lease = source;
    return asset;
}

static BOOL gMP4(GalleryEntry row) {
    return [row[@"kind"] isEqual:@"Movie"] && [[row[@"path"] pathExtension].lowercaseString isEqual:@"mp4"];
}

NSDictionary *rsgMP4Entry(NSURL *url) {
    GalleryEntry row = gEntry(url);
    return gMP4(row) ? row : nil;
}

BOOL rsgMP4Current(NSDictionary *entry) {
    int fd = gCurrent(entry);
    if (fd < 0) return NO;
    close(fd);
    return YES;
}

AVURLAsset *rsgMP4Asset(NSDictionary *entry, id *lease) {
    if (!gMP4(entry) || [entry[@"size"] unsignedLongLongValue] > 512ULL*1024*1024) return nil;
    int fd = gCurrent(entry);
    if (fd < 0) return nil;
    @try { return gMovieAsset(fd,entry,4ULL*1024*1024*1024,lease); }
    @finally { close(fd); }
}

static id gMoviePreview(int fd, GalleryEntry row) {
    __attribute__((objc_precise_lifetime)) id source = nil;
    AVURLAsset *asset = gMovieAsset(fd,row,32*1024*1024,&source);
    if (!asset) return nil;
    AVAssetImageGenerator *generator = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
    generator.appliesPreferredTrackTransform = YES;
    generator.maximumSize = CGSizeMake(224, 144);
    dispatch_semaphore_t signal = dispatch_semaphore_create(0);
    __block id result = nil;
    [generator generateCGImagesAsynchronouslyForTimes:@[[NSValue valueWithCMTime:kCMTimeZero]]
        completionHandler:^(CMTime time, CGImageRef frame, CMTime actual, AVAssetImageGeneratorResult status, NSError *error) {
            if (frame && status == AVAssetImageGeneratorSucceeded) result = CFBridgingRelease(CGImageRetain(frame));
            dispatch_semaphore_signal(signal);
        }];
    BOOL ready = !dispatch_semaphore_wait(signal, dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC));
    if (!ready) [generator cancelAllCGImageGeneration];
    [asset.resourceLoader setDelegate:nil queue:NULL];
    return ready ? result : nil;
}

// ImageIO receives bounded data from the checked descriptor. Exclude vector,
// PDF and multi-image formats from editing; a GIF thumbnail shows frame one.
static id gRaster(NSData *bytes, BOOL gif, BOOL preview) {
    if (!bytes.length) return nil;
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)bytes, NULL);
    if (!src) return nil;
    @try {
        NSString *type = (__bridge NSString *)CGImageSourceGetType(src);
        if (!type || CGImageSourceGetStatus(src) != kCGImageStatusComplete ||
            !CGImageSourceGetCount(src)) return nil;
        if (gif) {
            if (![type isEqual:@"com.compuserve.gif"]) return nil;
        } else if (CGImageSourceGetCount(src) != 1 ||
            ![@[@"public.png", @"public.jpeg", @"public.heic", @"public.heif", @"public.tiff",
                 @"com.microsoft.bmp", @"org.webmproject.webp"] containsObject:type]) return nil;
        NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src, 0, NULL));
        NSUInteger w = [props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntegerValue];
        NSUInteger h = [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntegerValue];
        if (!w || !h || w > 65536 || h > 65536 || w > 80000000 / h) return nil;
        if (!preview) return type;
        NSDictionary *opts = @{
            (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways:@YES,
            (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform:@YES,
            (__bridge NSString *)kCGImageSourceShouldCacheImmediately:@YES,
            (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize:@224
        };
        return CFBridgingRelease(CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)opts));
    } @finally {
        CFRelease(src);
    }
}

static id gThumbnail(GalleryEntry entry) {
    int fd = gCurrent(entry);
    if (fd < 0) return nil;
    @try {
        id image = [entry[@"kind"] isEqual:@"Movie"] ? gMoviePreview(fd, entry) :
            gRaster(gRead(fd, MaxImage), [entry[@"kind"] isEqual:@"GIF"], YES);
        return [gIdentity(fd) isEqual:entry[@"identity"]] ? image : nil;
    } @finally {
        close(fd);
    }
}

typedef NS_ENUM(NSInteger, GalleryCopyResult) { GCopyDone, GCopyChanged, GCopyFailed };

static GalleryCopyResult gCopyData(NSPasteboard *board, NSData *bytes, NSString *type, int64_t expected) {
    if (!board || expected < 0 || !bytes.length || !type.length) return GCopyFailed;
    NSPasteboardItem *item = [NSPasteboardItem new];
    if (![item setData:bytes forType:type] ||
        ![item setString:@"1" forType:@"org.nspasteboard.AutoGeneratedType"]) return GCopyFailed;
    NSArray *items = @[item];
    // Prepare every representation before the last check. AppKit has no
    // atomic replace, so verify ownership after clearing and never retry.
    if (board.changeCount != expected) return GCopyChanged;
    NSInteger owner = [board clearContents];
    if (owner < 0 || owner == expected) return GCopyFailed;
    if (board.changeCount != owner) return GCopyChanged;
    return [board writeObjects:items] ? GCopyDone : GCopyFailed;
}

static NSUInteger gFind(NSArray<GalleryEntry> *rows, NSString *path) {
    return [rows indexOfObjectPassingTest:^BOOL(GalleryEntry row, NSUInteger idx, BOOL *stop) {
        return [row[@"path"] isEqual:path];
    }];
}

// Serial read/modify/replace. A stale star/remove/clear never applies to newly
// imported objects. None of these operations unlinks or rewrites the media.
static NSArray<GalleryEntry> *gUpdateChecked(int dir, GalleryChange change, NSArray<NSURL *> *urls,
    GalleryEntry selected, NSArray *shown, NSUInteger *skipped, RSGFileID expected) {
    NSArray *before = gLoad(dir);
    if (!before || change == GReload) return before;
    NSMutableArray<GalleryEntry> *rows = [before mutableCopy];
    if (change == GImport) {
        for (NSURL *url in urls.reverseObjectEnumerator) {
            // The queued catalog transaction may run well after publication.
            // Verify the item against the writer's descriptor at indexing time.
            GalleryEntry row = gEntryChecked(url, expected);
            if (!row) { ++*skipped; continue; }
            NSUInteger index = gFind(rows, row[@"path"]);
            if (index != NSNotFound) {
                NSMutableDictionary *replacement = [row mutableCopy];
                replacement[@"star"] = rows[index][@"star"];
                row = replacement;
                [rows removeObjectAtIndex:index];
            }
            if (rows.count >= MaxEntries) { ++*skipped; continue; }
            [rows insertObject:row atIndex:0];
        }
    } else if (change == GClear) {
        if (![before isEqualToArray:shown]) return nil;
        [rows removeAllObjects];
    } else {
        NSUInteger index = gFind(rows, selected[@"path"]);
        if (index == NSNotFound || ![rows[index] isEqual:selected]) return nil;
        if (change == GRemove) [rows removeObjectAtIndex:index];
        else if (change == GStar) {
            NSMutableDictionary *starred = [selected mutableCopy];
            starred[@"star"] = @(![selected[@"star"] boolValue]);
            rows[index] = starred;
        }
    }
    if (![rows isEqualToArray:before] && !gStore(dir, rows)) return nil;
    return [rows copy];
}

@interface RSGCell : NSTableCellView
@property(nonatomic, strong) NSTextField *detail;
@property(nonatomic, strong) NSTextField *folder;
@end
@implementation RSGCell
@end

@interface RSGallery : NSObject <NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate, NSWindowDelegate>
@property(nonatomic, copy) NSString *root;
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic, strong) NSTableView *table;
@property(nonatomic, strong) NSSearchField *search;
@property(nonatomic, strong) NSPopUpButton *filter;
@property(nonatomic, strong) NSTextField *status;
@property(nonatomic, strong) NSTextField *empty;
@property(nonatomic, strong) NSButton *star;
@property(nonatomic, strong) NSButton *remove;
@property(nonatomic, strong) NSButton *clear;
@property(nonatomic, strong) NSArray<NSButton *> *actions;
@property(nonatomic, copy) NSArray<GalleryEntry> *all;
@property(nonatomic, copy) NSArray<GalleryEntry> *rows;
@property(nonatomic, strong) NSCache<NSString *, id> *cache;
@property(nonatomic, strong) NSMutableSet<NSString *> *loading;
@property(nonatomic, strong) NSOperationQueue *previews;
@property(nonatomic, strong) dispatch_queue_t catalog;
@property(nonatomic) NSUInteger generation;
@property(nonatomic) NSUInteger pending;
@property(nonatomic) BOOL acting;
- (void)update:(GalleryChange)change urls:(NSArray<NSURL *> *)urls;
- (void)update:(GalleryChange)change urls:(NSArray<NSURL *> *)urls expected:(RSGFileID)expected;
- (void)show;
@end

static NSTextField *gLabel(NSView *parent, NSRect frame, CGFloat size, BOOL prominent) {
    NSTextField *field = [NSTextField labelWithString:@""];
    field.frame = frame;
    field.font = [NSFont systemFontOfSize:size weight:prominent ? NSFontWeightSemibold : NSFontWeightRegular];
    field.textColor = prominent ? NSColor.labelColor : NSColor.secondaryLabelColor;
    field.lineBreakMode = NSLineBreakByTruncatingMiddle;
    field.autoresizingMask = NSViewWidthSizable;
    [parent addSubview:field];
    return field;
}

@implementation RSGallery
- (instancetype)init {
    if ((self = [super init])) {
        _catalog = dispatch_queue_create("cc.alinko.gallery.catalog", DISPATCH_QUEUE_SERIAL);
        _previews = [NSOperationQueue new];
        _previews.maxConcurrentOperationCount = 2;
        _previews.qualityOfService = NSQualityOfServiceUtility;
        _cache = [NSCache new];
        _cache.countLimit = 150;
        _loading = [NSMutableSet set];
        _all = _rows = @[];
    }
    return self;
}
- (GalleryEntry)selected {
    NSInteger index = self.table.selectedRow;
    return index >= 0 && index < (NSInteger)self.rows.count ? self.rows[index] : nil;
}
- (NSButton *)button:(NSString *)title x:(CGFloat)x y:(CGFloat)y width:(CGFloat)width action:(SEL)action {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = NSMakeRect(x, y, width, 32);
    button.autoresizingMask = y > 100 ? NSViewMinYMargin : NSViewMaxYMargin;
    [self.window.contentView addSubview:button];
    return button;
}
- (void)makeWindow {
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,850,555)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                  NSWindowStyleMaskResizable | NSWindowStyleMaskMiniaturizable
        backing:NSBackingStoreBuffered defer:NO];
    self.window = window;
    window.title = gText(@"EaClip · 图库", @"EaClip · Gallery");
    window.releasedWhenClosed = NO;
    window.restorable = NO;
    window.delegate = self;
    window.contentMinSize = NSMakeSize(850, 355);
    NSView *root = window.contentView;
    [self button:gText(@"添加文件…", @"Add Files…") x:12 y:510 width:111 action:@selector(addFiles:)];
    self.filter = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(129,510,125,32) pullsDown:NO];
    [self.filter addItemsWithTitles:@[gText(@"全部", @"All"), gText(@"图片", @"Images"), @"GIF",
        gText(@"录屏和视频", @"Videos"), gText(@"星标", @"Starred")]];
    self.filter.target = self;
    self.filter.action = @selector(filterRows:);
    self.filter.autoresizingMask = NSViewMinYMargin;
    [root addSubview:self.filter];
    self.search = [[NSSearchField alloc] initWithFrame:NSMakeRect(267,514,364,25)];
    self.search.placeholderString = gText(@"搜索文件名或目录", @"Search filenames and folders");
    self.search.delegate = self;
    self.search.autoresizingMask = NSViewWidthSizable | NSViewMinYMargin;
    [root addSubview:self.search];
    NSButton *refresh = [self button:gText(@"刷新", @"Refresh") x:641 y:510 width:81 action:@selector(reload:)];
    self.clear = [self button:gText(@"清空索引…", @"Clear Index…") x:725 y:510 width:115 action:@selector(clearIndex:)];
    self.clear.autoresizingMask = refresh.autoresizingMask = NSViewMinXMargin | NSViewMinYMargin;
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 78, 850, 422)];
    scroll.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSNoBorder;
    NSTableView *table = [[NSTableView alloc] initWithFrame:scroll.contentView.bounds];
    self.table = table;
    table.headerView = nil;
    table.allowsMultipleSelection = NO;
    table.rowHeight = 84;
    table.intercellSpacing = NSMakeSize(0, 2);
    table.usesAlternatingRowBackgroundColors = YES;
    table.columnAutoresizingStyle = NSTableViewLastColumnOnlyAutoresizingStyle;
    table.autoresizingMask = NSViewWidthSizable;
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"Media"];
    column.width = NSWidth(scroll.contentView.bounds);
    column.resizingMask = NSTableColumnAutoresizingMask;
    [table addTableColumn:column];
    table.delegate = self;
    table.dataSource = self;
    table.target = self;
    table.doubleAction = @selector(openDoubleClick:);
    scroll.documentView = table;
    [root addSubview:scroll];
    self.empty = gLabel(root, NSMakeRect(18,278,814,28), 14, NO);
    self.empty.alignment = NSTextAlignmentCenter;
    self.empty.autoresizingMask = NSViewWidthSizable | NSViewMaxYMargin | NSViewMinYMargin;
    self.status = gLabel(root, NSMakeRect(20,47,810,21), 12, NO);
    self.actions = @[
        [self button:gText(@"打开", @"Open") x:12 y:9 width:90 action:@selector(media:)],
        [self button:gText(@"在 Finder 中显示", @"Show in Finder") x:106 y:9 width:145 action:@selector(media:)],
        [self button:gText(@"复制图片", @"Copy Image") x:255 y:9 width:115 action:@selector(media:)],
        [self button:gText(@"标注…", @"Annotate…") x:374 y:9 width:104 action:@selector(media:)],
        [self button:gText(@"贴到屏幕", @"Pin to Screen") x:482 y:9 width:119 action:@selector(media:)],
        [self button:gText(@"转 GIF…", @"To GIF…") x:255 y:9 width:115 action:@selector(media:)]
    ];
    for (NSUInteger i = 0; i < self.actions.count; i++) self.actions[i].tag = i;
    self.star = [self button:gText(@"加星", @"Star") x:606 y:9 width:97 action:@selector(starItem:)];
    self.remove = [self button:gText(@"移出图库", @"Remove") x:711 y:9 width:125 action:@selector(removeItem:)];
    self.remove.toolTip = gText(@"仅移除索引，保留原文件", @"Remove from the index and keep the original file");
    [window center];
}
- (void)buttons {
    GalleryEntry entry = self.selected;
    BOOL ready = entry && !self.acting;
    BOOL image = [entry[@"kind"] isEqual:@"Image"];
    BOOL movie = [entry[@"kind"] isEqual:@"Movie"];
    self.actions[GOpen].title = movie ? gText(@"播放", @"Play") : gText(@"打开", @"Open");
    self.actions[GOpen].enabled = self.actions[GReveal].enabled = ready;
    self.actions[GCopy].enabled = ready && !movie;
    self.actions[GCopy].hidden = gMP4(entry);
    self.actions[GConvert].hidden = !gMP4(entry);
    self.actions[GConvert].enabled = ready && gMP4(entry);
    self.actions[GConvert].toolTip = gText(@"选择一段本机 MP4 转为无声 GIF（源文件最多 512 MB）。",
        @"Convert a local MP4 up to 512 MB to a silent GIF clip.");
    self.actions[GEdit].enabled = self.actions[GPin].enabled = ready && image;
    self.star.title = [entry[@"star"] boolValue] ? gText(@"取消星标", @"Unstar") : gText(@"加星", @"Star");
    self.star.enabled = self.remove.enabled = ready && !self.pending;
    self.clear.enabled = self.all.count && !self.pending && !self.acting;
}
- (void)filterRows:(id)sender {
    NSString *selected = self.selected[@"path"];
    ++self.generation;
    [self.previews cancelAllOperations];
    [self.loading removeAllObjects];
    NSMutableArray *filtered = [NSMutableArray array];
    for (GalleryEntry row in self.all) {
        if (gMatches(row, self.filter.indexOfSelectedItem, self.search.stringValue)) [filtered addObject:row];
    }
    self.rows = filtered;
    [self.table reloadData];
    NSUInteger index = selected ? gFind(self.rows, selected) : NSNotFound;
    if (self.rows.count) {
        if (index == NSNotFound) index = 0;
        [self.table selectRowIndexes:[NSIndexSet indexSetWithIndex:index] byExtendingSelection:NO];
        [self.table scrollRowToVisible:index];
    }
    self.empty.hidden = self.rows.count > 0;
    self.empty.stringValue = self.all.count ? gText(@"没有匹配的项目", @"No matches") :
        gText(@"添加图片或录屏，或在 EaClip 中保存文件后回到这里。", @"Add images or recordings, or save a file in EaClip.");
    self.status.stringValue = [NSString stringWithFormat:
        gText(@"%lu / %lu 项 · 双击打开 · 移除和清空只影响索引", @"%lu of %lu items · Double-click to open · Removing entries keeps the files"),
        (unsigned long)self.rows.count, (unsigned long)self.all.count];
    [self buttons];
}
- (void)controlTextDidChange:(NSNotification *)notification { [self filterRows:nil]; }
- (void)tableViewSelectionDidChange:(NSNotification *)notification { [self buttons]; }
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return self.rows.count; }
- (void)preview:(GalleryEntry)entry index:(NSInteger)index {
    NSString *key = entry[@"identity"];
    if ([self.loading containsObject:key]) return;
    [self.loading addObject:key];
    NSUInteger generation = self.generation;
    [self.previews addOperationWithBlock:^{
        @autoreleasepool {
            id pixels = nil;
            @try { pixels = gThumbnail(entry); } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                if (self.generation != generation) return;
                [self.loading removeObject:key];
                NSImage *image = pixels ? [[NSImage alloc] initWithCGImage:(__bridge CGImageRef)pixels
                    size:NSZeroSize] : nil;
                [self.cache setObject:image ?: NSNull.null forKey:key];
                if (index < (NSInteger)self.rows.count && [self.rows[index] isEqual:entry]) {
                    [self.table reloadDataForRowIndexes:[NSIndexSet indexSetWithIndex:index]
                        columnIndexes:[NSIndexSet indexSetWithIndex:0]];
                }
            });
        }
    }];
}
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column row:(NSInteger)index {
    RSGCell *cell = (RSGCell *)[table makeViewWithIdentifier:@"GalleryRow" owner:self];
    if (!cell) {
        cell = [[RSGCell alloc] initWithFrame:NSMakeRect(0,0,column.width,84)];
        cell.identifier = @"GalleryRow";
        NSImageView *thumb = [[NSImageView alloc] initWithFrame:NSMakeRect(14,6,112,72)];
        thumb.imageScaling = NSImageScaleProportionallyUpOrDown;
        [cell addSubview:thumb];
        cell.imageView = thumb;
        cell.textField = gLabel(cell, NSMakeRect(143,52,column.width - 164,22), 14, YES);
        cell.detail = gLabel(cell, NSMakeRect(143,30,column.width - 164,18), 12, NO);
        cell.folder = gLabel(cell, NSMakeRect(143,9,column.width - 164,18), 12, NO);
    }
    GalleryEntry entry = self.rows[index];
    NSString *path = entry[@"path"];
    id image = [self.cache objectForKey:entry[@"identity"]];
    if (!image) [self preview:entry index:index];
    NSString *symbol = [entry[@"kind"] isEqual:@"Movie"] ? @"play.rectangle" : @"photo";
    cell.imageView.image = image && image != NSNull.null ? image :
        [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:nil];
    cell.textField.stringValue = [NSString stringWithFormat:@"%@%@", [entry[@"star"] boolValue] ? @"★  " : @"",
                                  path.lastPathComponent];
    NSString *added = [NSDateFormatter localizedStringFromDate:
        [NSDate dateWithTimeIntervalSince1970:[entry[@"added"] doubleValue]]
        dateStyle:NSDateFormatterMediumStyle timeStyle:NSDateFormatterShortStyle];
    NSString *size = [NSByteCountFormatter stringFromByteCount:[entry[@"size"] longLongValue]
        countStyle:NSByteCountFormatterCountStyleFile];
    cell.detail.stringValue = [NSString stringWithFormat:@"%@   ·   %@   ·   %@%@",
        path.pathExtension.uppercaseString, size, added,
        image == NSNull.null ? gText(@"   ·   预览不可用", @"   ·   Preview unavailable") : @""];
    cell.folder.stringValue = path.stringByDeletingLastPathComponent;
    cell.toolTip = path;
    return cell;
}
- (void)update:(GalleryChange)change urls:(NSArray<NSURL *> *)urls {
    [self update:change urls:urls expected:(RSGFileID){0}];
}
- (void)update:(GalleryChange)change urls:(NSArray<NSURL *> *)urls expected:(RSGFileID)expected {
    GalleryEntry selected = self.selected;
    NSArray *shown = self.all;
    NSString *root = self.root;
    if (change != GReload) ++self.pending;
    [self buttons];
    dispatch_async(self.catalog, ^{
        @autoreleasepool {
            int dir = gCatalog(root);
            NSUInteger skipped = 0;
            NSArray *rows = nil;
            if (dir >= 0) {
                @try { rows = gUpdateChecked(dir, change, urls, selected, shown, &skipped, expected); }
                @catch (NSException *error) {}
                @finally { close(dir); }
            }
            dispatch_async(dispatch_get_main_queue(), ^{
                if (change != GReload) --self.pending;
                if (!self.window.visible) return;
                if (!rows) {
                    self.status.stringValue = gText(@"图库未更新。请检查本地目录权限并刷新，原件未修改。",
                        @"Gallery unchanged. Check local permissions and refresh. Originals were not modified.");
                    [self buttons];
                    return;
                }
                if (change == GReload || change == GRemove || change == GClear || change == GImport)
                    [self.cache removeAllObjects];
                self.all = rows;
                [self filterRows:nil];
                if (skipped) self.status.stringValue = [NSString stringWithFormat:
                    gText(@"跳过 %lu 项，请使用本机图片或视频文件，图库上限 2000 项。",
                          @"Skipped %lu items. Use local images or videos. Limit 2,000 entries."), (unsigned long)skipped];
            });
        }
    });
}
- (void)reload:(id)sender { [self update:GReload urls:nil]; }
- (void)starItem:(id)sender { if (self.selected) [self update:GStar urls:nil]; }
- (void)removeItem:(id)sender { if (self.selected) [self update:GRemove urls:nil]; }
- (void)addFiles:(id)sender {
    if (self.window.attachedSheet) return;
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.canChooseFiles = YES;
    panel.canChooseDirectories = NO;
    panel.allowsMultipleSelection = YES;
    panel.resolvesAliases = NO;
    panel.allowedContentTypes = @[UTTypeImage, UTTypeMovie];
    [panel beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result) {
        if (result != NSModalResponseOK || !panel.URLs.count) return;
        if (panel.URLs.count > MaxEntries) {
            self.status.stringValue = gText(@"请一次选择不超过 2000 个文件。", @"Select at most 2,000 files at a time.");
            return;
        }
        self.search.stringValue = @"";
        [self.filter selectItemAtIndex:0];
        [self update:GImport urls:[panel.URLs copy]];
    }];
}
- (void)clearIndex:(id)sender {
    if (self.window.attachedSheet || !self.all.count) return;
    NSArray *snapshot = self.all;
    NSAlert *alert = [NSAlert new];
    alert.messageText = gText(@"清空全部图库索引？", @"Clear the entire gallery index?");
    alert.informativeText = gText(@"包括星标和筛选外的项目。保留所有原文件。",
        @"Includes starred and filtered-out entries. All original files will be kept.");
    [alert addButtonWithTitle:gText(@"取消", @"Cancel")];
    [alert addButtonWithTitle:gText(@"清空索引", @"Clear Index")];
    [alert beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result) {
        if (result != NSAlertSecondButtonReturn) return;
        if (![snapshot isEqualToArray:self.all] || self.pending) {
            self.status.stringValue = gText(@"列表已变化，请重新确认。", @"The list changed. Please confirm again.");
            return;
        }
        [self update:GClear urls:nil];
    }];
}
- (void)openDoubleClick:(NSTableView *)table {
    if (table.clickedRow >= 0 && table.clickedRow == table.selectedRow) [self media:self.actions[GOpen]];
}
- (void)media:(NSButton *)sender {
    GalleryEntry entry = self.selected;
    if (!entry || self.acting) return;
    GalleryAction action = sender.tag;
    BOOL movie = [entry[@"kind"] isEqual:@"Movie"];
    BOOL gif = [entry[@"kind"] isEqual:@"GIF"];
    if (action == GConvert) {
        if (!gMP4(entry)) return;
    } else if ((movie && action >= GCopy) || (gif && action >= GEdit)) return;
    int64_t version = -1;
    if (action == GCopy && rustshot_macos_clipboard_version(&version) != 0) {
        self.status.stringValue = gText(@"剪贴板不可用。", @"Clipboard unavailable.");
        return;
    }
    NSUInteger generation = self.generation;
    self.acting = YES;
    self.status.stringValue = gText(@"正在读取本地文件…", @"Reading local file…");
    [self buttons];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            int fd = gCurrent(entry);
            NSData *bytes = nil;
            NSString *type = nil;
            BOOL valid = NO;
            if (fd >= 0) {
                @try {
                    if (action == GReveal) valid = YES;
                    else if (movie) valid = gMovieHeader(fd);
                    else {
                        bytes = gRead(fd, MaxImage);
                        type = gRaster(bytes, gif, NO);
                        valid = type != nil;
                    }
                    valid = valid && [gIdentity(fd) isEqual:entry[@"identity"]];
                } @catch (NSException *error) { valid = NO; }
                @finally { close(fd); }
            }
            dispatch_async(dispatch_get_main_queue(), ^{
                self.acting = NO;
                [self buttons];
                if (self.generation != generation || !self.window.visible) return;
                if (![self.selected isEqual:entry]) {
                    self.status.stringValue = gText(@"所选项目已变化，操作已取消。", @"Selection changed. Action cancelled.");
                    return;
                }
                if (!valid) {
                    self.status.stringValue = gText(@"原文件不可用、已变化或超出限制。请重新添加本地文件。",
                        @"Missing, changed or unsupported file. Add the local file again.");
                    return;
                }
                BOOL ok = NO;
                @try {
                    NSURL *url = [NSURL fileURLWithPath:entry[@"path"] isDirectory:NO];
                    if (action == GOpen || action == GReveal) {
                        int current = gCurrent(entry);
                        if (current < 0) {
                            self.status.stringValue = gText(@"文件已变化，请重新添加。", @"File changed. Add it again.");
                            return;
                        }
                        close(current);
                    }
                    switch (action) {
                        case GOpen: ok = [NSWorkspace.sharedWorkspace openURL:url]; break;
                        case GReveal: [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[url]]; ok = YES; break;
                        case GCopy: {
                            GalleryCopyResult result = gCopyData(NSPasteboard.generalPasteboard, bytes, type, version);
                            if (result == GCopyChanged) {
                                self.status.stringValue = gText(@"剪贴板已变化，已取消复制。",
                                    @"Clipboard changed. Copy cancelled.");
                                return;
                            }
                            ok = result == GCopyDone;
                            break;
                        }
                        case GEdit: ok = !rustshot_macos_edit_image(bytes.bytes, bytes.length); break;
                        case GPin: ok = !rustshot_macos_pin_image(bytes.bytes, bytes.length); break;
                        case GConvert: ok = rsgOpenGIF(entry); break;
                    }
                } @catch (NSException *error) {}
                self.status.stringValue = ok ? (action == GCopy ? gText(@"已复制图片", @"Image copied") :
                    [entry[@"path"] lastPathComponent]) : gText(@"操作失败，请重试。", @"Could not complete the action.");
            });
        }
    });
}
- (void)show {
    if (!self.window) [self makeWindow];
    if (self.window.miniaturized) [self.window deminiaturize:nil];
    [NSApp activateIgnoringOtherApps:YES];
    [self.window makeKeyAndOrderFront:nil];
    [self reload:nil];
}
- (void)windowWillClose:(NSNotification *)notification {
    ++self.generation;
    [self.previews cancelAllOperations];
    [self.loading removeAllObjects];
    [self.cache removeAllObjects];
    self.all = self.rows = @[];
    self.search.stringValue = @"";
    [self.filter selectItemAtIndex:0];
    [self.table reloadData];
}
@end

static RSGallery *gallery;

int rustshot_gallery_install(const uint8_t *path, size_t len) {
    if (!NSThread.isMainThread) return 1;
    if (!path || !len || len > 16384) return 2;
    @autoreleasepool {
        @try {
            NSString *root = [[NSString alloc] initWithBytes:path length:len encoding:NSUTF8StringEncoding];
            while (root.length > 1 && [root hasSuffix:@"/"]) root = [root substringToIndex:root.length - 1];
            if (gallery) return [gallery.root isEqual:root] ? 0 : 3;
            int dir = gCatalog(root);
            if (dir < 0) return 2;
            close(dir);
            gallery = [RSGallery new];
            gallery.root = root;
            return gallery ? 0 : 4;
        } @catch (NSException *error) { return 2; }
    }
}

int rustshot_gallery_show(void) {
    if (!NSThread.isMainThread) return 1;
    if (!gallery) return 4;
    @autoreleasepool {
        @try { [gallery show]; return 0; }
        @catch (NSException *error) { return 4; }
    }
}

bool rustshot_gallery_busy(void) {
    return NSThread.isMainThread && (gallery.pending != 0 || rsgGIFBusy());
}

// Called exclusively after a successful user-initiated save, on AppKit's queue.
static void gSaved(NSURL *url, RSGFileID expected) {
    if (!NSThread.isMainThread || !gallery || !url.isFileURL || !gKind(url.path)) return;
    @try { [gallery update:GImport urls:@[[url copy]] expected:expected]; }
    @catch (NSException *error) {}
}

void rustshot_gallery_saved(NSURL *url) {
    gSaved(url, (RSGFileID){0});
}

void rustshot_gallery_saved_if_current(NSURL *url, uint64_t device, uint64_t inode) {
    if (inode) gSaved(url, (RSGFileID){device, inode});
}

// Synthetic off-screen tests. No entry point touches the live catalog,
// creates a window, accesses the general pasteboard or launches another app.
static NSData *gFixturePNG(void) {
    CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
    CGContextRef canvas = CGBitmapContextCreate(NULL, 8, 4, 8, 32, rgb, kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(rgb);
    if (!canvas) return nil;
    CGContextSetRGBFillColor(canvas, .1,.3,.6,1);
    CGContextFillRect(canvas, CGRectMake(0,0,8,4));
    CGImageRef image = CGBitmapContextCreateImage(canvas);
    CGContextRelease(canvas);
    if (!image) return nil;
    NSMutableData *bytes = [NSMutableData data];
    CGImageDestinationRef dest = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)bytes,
        CFSTR("public.png"), 1, NULL);
    if (dest) CGImageDestinationAddImage(dest, image, NULL);
    BOOL valid = dest && CGImageDestinationFinalize(dest);
    if (dest) CFRelease(dest);
    CGImageRelease(image);
    return valid ? bytes : nil;
}

bool rustshot_gallery_test_copy(void) {
    @autoreleasepool {
        NSPasteboard *board = nil;
        @try {
            board = [NSPasteboard pasteboardWithUniqueName];
            if (!board) return false;
            NSInteger initial = board.changeCount;
            NSData *png = gFixturePNG();
            // Another application copies text while the gallery reads the image.
            [board clearContents];
            if (![board setString:@"newer text" forType:NSPasteboardTypeString]) return false;
            NSInteger current = board.changeCount;
            if (current == initial || gCopyData(board, png, NSPasteboardTypePNG, initial) != GCopyChanged ||
                gCopyData(board, nil, NSPasteboardTypePNG, current) != GCopyFailed ||
                board.changeCount != current || ![[board stringForType:NSPasteboardTypeString] isEqual:@"newer text"])
                return false;
            if (gCopyData(board, png, NSPasteboardTypePNG, current) != GCopyDone) return false;
            NSArray<NSPasteboardItem *> *items = board.pasteboardItems;
            return items.count == 1 && [[items.firstObject dataForType:NSPasteboardTypePNG] isEqualToData:png] &&
                [[items.firstObject stringForType:@"org.nspasteboard.AutoGeneratedType"] isEqual:@"1"];
        } @catch (NSException *error) {
            return false;
        } @finally {
            [board releaseGlobally];
        }
    }
}

bool rustshot_gallery_test_media(void) {
    @autoreleasepool {
        GalleryEntry row = @{@"kind":@"Image", @"star":@YES, @"path":@"/sample/Board.PNG"};
        NSData *bytes = gFixturePNG();
        id thumb = gRaster(bytes, NO, YES);
        if (!thumb || !CGImageGetWidth((__bridge CGImageRef)thumb) ||
            CGImageGetWidth((__bridge CGImageRef)thumb) > 224) return false;
        if (![gRaster(bytes, NO, NO) isEqual:@"public.png"] || gRaster(bytes, YES, YES)) return false;
        if (gPathOK(@"/one/../two") || gPathOK(@"/one/OneDrive Personal/a") ||
            gPathOK(@"/one/Library/CloudStorage/a") || gPathOK(@"/one/Dropbox/b") ||
            gPathOK(@"/one/iCloud Store/c") || gPathOK(@"relative/abc")) return false;
#ifdef SF_DATALESS
        struct stat placeholder = {0};
        placeholder.st_flags = SF_DATALESS;
        if (gResident(&placeholder)) return false;
#endif
        return gMatches(row, 1, @"board") && !gMatches(row, 2, @"") &&
            gMatches(row, 4, @"sample") && !gMatches(row, 3, @"") &&
            !gMatches(row, 0, @"missing") && [gKind(@"a.mov") isEqual:@"Movie"] &&
            [gKind(@"a.GIF") isEqual:@"GIF"] && !gKind(@"a.txt");
    }
}

static NSArray<GalleryEntry> *gUpdate(int dir, GalleryChange change, NSArray<NSURL *> *urls,
                                      GalleryEntry selected, NSArray *shown, NSUInteger *skipped) {
    return gUpdateChecked(dir, change, urls, selected, shown, skipped, (RSGFileID){0});
}

bool rustshot_gallery_test_catalog(void) {
    @autoreleasepool {
        char root[] = "/private/tmp/eaclip-gallery-XXXXXX";
        if (!mkdtemp(root)) return false;
        NSString *base = [NSString stringWithUTF8String:root];
        int dir = gCatalog(base);
        int parent = gLocal(base, YES);
        @try {
            if (dir < 0 || parent < 0) return false;
            NSURL *url = [NSURL fileURLWithPath:[base stringByAppendingPathComponent:@"fixture.png"] isDirectory:NO];
            NSData *png = gFixturePNG();
            if (![png writeToURL:url options:NSDataWritingAtomic error:NULL]) return false;
            if (symlinkat("fixture.png", parent, "link.png") ||
                symlinkat(".", parent, "alias")) return false;
            for (NSString *relative in @[@"link.png", @"alias/fixture.png"]) {
                NSURL *other = [NSURL fileURLWithPath:[base stringByAppendingPathComponent:relative] isDirectory:NO];
                if (gEntry(other)) return false;
            }
            NSUInteger skipped = 0;
            NSArray *rows = gUpdate(dir, GImport, @[url,url], nil, nil, &skipped);
            if (skipped || rows.count != 1 || !gThumbnail(rows.firstObject)) return false;
            GalleryEntry initial = rows.firstObject;
            rows = gUpdate(dir, GStar, nil, initial, nil, &skipped);
            if (![rows.firstObject[@"star"] boolValue] || ![gLoad(dir) isEqualToArray:rows]) return false;
            if (gUpdate(dir, GRemove, nil, initial, nil, &skipped) ||
                gUpdate(dir, GStar, nil, initial, nil, &skipped) ||
                gUpdate(dir, GClear, nil, nil, @[initial], &skipped) ||
                ![gLoad(dir) isEqualToArray:rows]) return false;
            // All media actions use gCurrent. A replacement at the same path
            // must be rejected until the user explicitly imports it again.
            struct stat published;
            if (fstatat(parent, "fixture.png", &published, AT_SYMLINK_NOFOLLOW)) return false;
            RSGFileID expected = {(uint64_t)published.st_dev, (uint64_t)published.st_ino};
            if (!expected.inode || !gEntryChecked(url, expected)) return false;
            if (renameat(parent, "fixture.png", parent, "old.png") ||
                ![png writeToURL:url options:NSDataWritingAtomic error:NULL]) return false;
            int stale = gCurrent(initial);
            if (stale >= 0) { close(stale); return false; }
            NSArray *delayed = gUpdateChecked(dir, GImport, @[url], nil, nil, &skipped, expected);
            if (skipped != 1 || ![delayed isEqualToArray:rows] || ![gLoad(dir) isEqualToArray:rows])
                return false;
            skipped = 0;
            rows = gUpdate(dir, GImport, @[url], nil, nil, &skipped);
            if (rows.count != 1 || ![rows.firstObject[@"star"] boolValue] ||
                !gThumbnail(rows.firstObject)) return false;
            if (![gUpdate(dir, GRemove, nil, rows.firstObject, nil, &skipped) isEqualToArray:@[]]) return false;
            rows = gUpdate(dir, GImport, @[url], nil, nil, &skipped);
            if (rows.count != 1 || ![gUpdate(dir, GClear, nil, nil, rows, &skipped) isEqualToArray:@[]]) return false;
            if (![[NSData dataWithContentsOfURL:url] isEqualToData:png]) return false;
            if (unlinkat(dir, IndexName, 0) || symlinkat("../fixture.png", dir, IndexName)) return false;
            return !gLoad(dir) && !gUpdate(dir, GImport, @[url], nil, nil, &skipped);
        } @finally {
            if (dir >= 0) {
                unlinkat(dir, IndexName, 0);
                close(dir);
            }
            if (parent >= 0) {
                unlinkat(parent, "link.png", 0);
                unlinkat(parent, "alias", 0);
                unlinkat(parent, "old.png", 0);
                unlinkat(parent, "fixture.png", 0);
                unlinkat(parent, "RustShotGallery", AT_REMOVEDIR);
                close(parent);
            }
            rmdir(root);
        }
    }
}
