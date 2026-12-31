// Explicit local media only. The catalog holds metadata, never thumbnails,
// pasteboard contents, drafts, recordings in progress or automatic captures.
#import <AppKit/AppKit.h>
#import "macos_language.h"
#import <AVFoundation/AVFoundation.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import "macos_local_file.h"
#import "macos_gallery_gif.h"
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <stdbool.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <unistd.h>

typedef struct { const uint8_t *bytes; size_t len; } RSGImage;
extern int rustshot_gallery_image_action(uint32_t action, const RSGImage *parts, size_t count,
                                         const void *leaves);
typedef NSDictionary<NSString *, id> *GalleryEntry;
typedef struct { uint64_t device, inode; } RSGFileID;
typedef NS_ENUM(NSInteger, GalleryChange) { GReload, GImport, GStar, GRemove, GClear };
typedef NS_ENUM(NSInteger, GalleryAction) {
    GOpen, GReveal, GCopy, GEdit, GPin = 4, GConvert, GSaveMovie,
    GStitch = 10, GPdf, GExport, GInspect, GAdjust, GMakeGIF
};
enum { MaxEntries = 2000, MaxIndex = 8 * 1024 * 1024, MaxImage = 64 * 1024 * 1024,
       MaxGroup = 128, MaxPins = 24 };
static const char *IndexName = "index.json";

static NSString *gText(NSString *zh, NSString *en) {
    return rsUIIsChinese() ? zh : en;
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

typedef BOOL (^GMayPublish)(void);
static BOOL gStore(int dir, NSArray<GalleryEntry> *rows, GMayPublish current) {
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
    if (ok && (!current || current()) && !renameat(dir, temporary, dir, IndexName)) return YES;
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

static BOOL gInFilter(GalleryEntry row, NSInteger filter) {
    if (filter == 4 && ![row[@"star"] boolValue]) return NO;
    if (filter >= 1 && filter <= 3 && ![row[@"kind"] isEqual:@[@"Image", @"GIF", @"Movie"][filter - 1]]) return NO;
    return YES;
}

// AVFoundation sees a private, read-only source, never a pathname or network
// URL. Decoder range requests share a small budget on a serial delegate queue.
@interface RSGMediaSource : NSObject <AVAssetResourceLoaderDelegate>
@property(nonatomic) int handle;
@property(nonatomic) off_t size;
@property(nonatomic) NSUInteger remaining;
@property(nonatomic, copy) NSString *type;
@property(nonatomic, copy) NSString *identity;
@property(nonatomic, strong) NSURL *url;
@end

@implementation RSGMediaSource
- (void)dealloc { if (_handle >= 0) close(_handle); }
- (BOOL)resourceLoader:(AVAssetResourceLoader *)loader
    shouldWaitForLoadingOfRequestedResource:(AVAssetResourceLoadingRequest *)request {
    if (![request.request.URL isEqual:self.url] || ![gIdentity(self.handle) isEqual:self.identity]) return NO;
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
        if (pos > end || (uint64_t)(end - pos) > self.remaining) return NO;
        while (pos < end && ![request isCancelled]) @autoreleasepool {
            NSUInteger wanted = (NSUInteger)MIN(end - pos, 128 * 1024);
            NSMutableData *part = [NSMutableData dataWithLength:wanted];
            ssize_t n = pread(self.handle, part.mutableBytes, wanted, pos);
            if (n < 0 && errno == EINTR) continue;
            if (n <= 0 || ![gIdentity(self.handle) isEqual:self.identity]) {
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

static RSGMediaSource *gMediaSource(int fd, GalleryEntry row, NSUInteger budget) {
    RSGMediaSource *source = [RSGMediaSource new];
    source.handle = fcntl(fd,F_DUPFD_CLOEXEC,0);
    if (source.handle < 0) return nil;
    source.size = [row[@"size"] longLongValue];
    source.identity = row[@"identity"];
    source.remaining = budget;
    return source;
}

static AVURLAsset *gMovieAsset(int fd, GalleryEntry row, NSUInteger budget, id *lease) {
    if (!gMovieHeader(fd)) return nil;
    RSGMediaSource *source = gMediaSource(fd,row,budget);
    if (!source) return nil;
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

static BOOL gVideo(GalleryEntry row) {
    return [row[@"kind"] isEqual:@"Movie"] && [gKind(row[@"path"]) isEqual:@"Movie"];
}

NSDictionary *rsgVideoEntry(NSURL *url) {
    GalleryEntry row = gEntry(url);
    return gVideo(row) ? row : nil;
}

// GPUI retains the handle through this call. Snapshot its identity without
// opening any paths on the main thread. The worker's gCurrent must match it
// before reading even the movie header. This entry never enters the catalog.
NSDictionary *rsgPinnedVideo(const uint8_t *path, size_t len, int pinned) {
    if (!path || !len || len > 16384 || pinned < 0) return nil;
    NSString *name = [[NSString alloc] initWithBytes:path length:len encoding:NSUTF8StringEncoding];
    if (!gPathOK(name) || ![gKind(name) isEqual:@"Movie"]) return nil;
    struct stat info;
    NSString *identity = gIdentity(pinned);
    if (!identity || fstat(pinned, &info) || info.st_size <= 0 ||
        info.st_size > 512LL * 1024 * 1024 || ![gIdentity(pinned) isEqual:identity]) return nil;
    return @{@"path":name, @"kind":@"Movie", @"identity":identity, @"size":@(info.st_size)};
}

bool rustshot_gallery_open_video(const uint8_t *path, size_t len, int pinned) {
    if (!NSThread.isMainThread) return false;
    @autoreleasepool {
        @try { return rsgOpenGIF(rsgPinnedVideo(path, len, pinned)); }
        @catch (NSException *error) { return false; }
    }
}

static BOOL gStillCurrent(GalleryEntry entry) {
    int fd = gCurrent(entry);
    if (fd < 0) return NO;
    close(fd);
    return YES;
}

BOOL rsgVideoCurrent(NSDictionary *entry) {
    return gVideo(entry) && gStillCurrent(entry);
}

NSFileHandle *rsgHoldMovie(NSDictionary *entry) {
    if (!gVideo(entry)) return nil;
    int fd = gCurrent(entry);
    if (fd < 0) return nil;
    struct stat s;
    if (fstat(fd,&s) || s.st_size != [entry[@"size"] longLongValue] || !gMovieHeader(fd) ||
        ![gIdentity(fd) isEqual:entry[@"identity"]]) {
        close(fd);
        return nil;
    }
    return [[NSFileHandle alloc] initWithFileDescriptor:fd closeOnDealloc:YES];
}

BOOL rsgHeldMovieCurrent(NSDictionary *entry, NSFileHandle *file) {
    return file && [gIdentity(file.fileDescriptor) isEqual:entry[@"identity"]] && rsgVideoCurrent(entry);
}

// Playback and GIF decoding have separate delegates and read budgets. A long
// recording can be played or copied even when it exceeds the GIF tool limit.
AVURLAsset *rsgPlaybackAsset(NSDictionary *entry, NSFileHandle *file, id *lease) {
    if (!rsgHeldMovieCurrent(entry,file)) return nil;
    uint64_t bytes = [entry[@"size"] unsignedLongLongValue];
    return gMovieAsset(file.fileDescriptor,entry,MAX(4ULL*1024*1024*1024,bytes*2),lease);
}

AVURLAsset *rsgVideoAsset(NSDictionary *entry, id *lease) {
    if (!gVideo(entry) || [entry[@"size"] unsignedLongLongValue] > 512ULL*1024*1024) return nil;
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
static NSString *gImageDimensions(NSUInteger w, NSUInteger h, NSNumber *orientation) {
    NSInteger turn = orientation ? orientation.integerValue : 1;
    if (turn < 1 || turn > 8) return nil;
    return [NSString stringWithFormat:@"%lux%lu",(unsigned long)(turn >= 5 ? h : w),
        (unsigned long)(turn >= 5 ? w : h)];
}

// Consumes the source. Search uses the same format and size limits as previews.
static id gConsumeRaster(CGImageSourceRef src, BOOL gif, BOOL preview, NSString **dimensions) {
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
        if (dimensions) *dimensions = gImageDimensions(w,h,props[(__bridge NSString *)kCGImagePropertyOrientation]);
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

static id gRaster(NSData *bytes, BOOL gif, BOOL preview) {
    if (!bytes.length) return nil;
    return gConsumeRaster(CGImageSourceCreateWithData((__bridge CFDataRef)bytes, NULL),gif,preview,NULL);
}

#import "macos_gallery_search.h"

static id gThumbnail(GalleryEntry entry) {
    int fd = gCurrent(entry);
    if (fd < 0) return nil;
    @try {
        id image = [entry[@"kind"] isEqual:@"Movie"] ? gMoviePreview(fd, entry) :
            gRaster(gRead(fd, MaxImage), [entry[@"kind"] isEqual:@"GIF"], YES);
        return image && [gIdentity(fd) isEqual:entry[@"identity"]] && gStillCurrent(entry) ? image : nil;
    } @finally {
        close(fd);
    }
}

GalleryCopyResult rsgCopyData(NSPasteboard *board, NSData *bytes, NSString *type, int64_t expected) {
    if (!board || expected < 0 || !bytes.length || !type.length) return GCopyFailed;
    NSPasteboardItem *item = [NSPasteboardItem new];
    // A user-initiated image copy can be saved explicitly in Favorites.
    // Match the host's own output marker to avoid a new history entry.
    if (![item setData:bytes forType:type] ||
        ![item setString:@"1" forType:@"cc.alinko.eaclip.internal"]) return GCopyFailed;
    NSArray *items = @[item];
    // Prepare every representation before the last check. AppKit has no
    // atomic replace, so verify ownership after clearing and never retry.
    if (board.changeCount != expected) return GCopyChanged;
    NSInteger owner = [board clearContents];
    if (owner < 0 || owner == expected) return GCopyFailed;
    if (board.changeCount != owner) return GCopyChanged;
    if (![board writeObjects:items]) return GCopyFailed;
    return board.changeCount == owner ? GCopyDone : GCopyChanged;
}

GalleryCopyResult rsgCopyMovie(NSPasteboard *board, NSDictionary *entry, NSFileHandle *file, int64_t expected) {
    if (!rsgHeldMovieCurrent(entry,file)) return GCopyFailed;
    NSURL *url = [NSURL fileURLWithPath:entry[@"path"] isDirectory:NO];
    NSData *reference = [url.absoluteString dataUsingEncoding:NSUTF8StringEncoding];
    return rsgCopyData(board,reference,NSPasteboardTypeFileURL,expected);
}

static NSUInteger gFind(NSArray<GalleryEntry> *rows, NSString *path) {
    return [rows indexOfObjectPassingTest:^BOOL(GalleryEntry row, NSUInteger idx, BOOL *stop) {
        return [row[@"path"] isEqual:path];
    }];
}

// Project the old selection onto the new rows. Neither row offsets nor a
// reused pathname are sufficient: a replacement must be selected explicitly.
static NSArray<GalleryEntry> *gRestore(NSArray<GalleryEntry> *rows, NSArray<GalleryEntry> *chosen,
                                       NSMutableIndexSet *indexes) {
    NSMutableDictionary<NSString *,NSNumber *> *positions = [NSMutableDictionary dictionary];
    for (NSUInteger i=0; i<rows.count; ++i) positions[rows[i][@"path"]] = @(i);
    NSMutableArray<GalleryEntry> *restored = [NSMutableArray array];
    for (GalleryEntry entry in chosen) {
        NSNumber *index = positions[entry[@"path"]];
        if (!index) continue;
        GalleryEntry current = rows[index.unsignedIntegerValue];
        if (![current[@"identity"] isEqual:entry[@"identity"]]) continue;
        [indexes addIndex:index.unsignedIntegerValue];
        [restored addObject:current];
    }
    return [restored copy];
}

// Command-click appends new items in click order. Shift and Select All
// start a fresh sequence in visible table order, matching the Windows tools.
static NSArray<GalleryEntry> *gSelection(NSArray<GalleryEntry> *rows, NSIndexSet *indexes,
                                         NSArray<GalleryEntry> *previous) {
    if (!indexes.count || indexes.lastIndex >= rows.count) return @[];
    NSArray<GalleryEntry> *selected = [rows objectsAtIndexes:indexes];
    if (!previous.count || selected.count < 2) return selected;
    NSMutableIndexSet *kept = [NSMutableIndexSet indexSet];
    NSArray<GalleryEntry> *ordered = gRestore(selected,previous,kept);
    NSMutableArray *added = [selected mutableCopy];
    [added removeObjectsAtIndexes:kept];
    return [ordered arrayByAddingObjectsFromArray:added];
}

static BOOL gStarred(NSArray<GalleryEntry> *chosen) {
    if (!chosen.count) return NO;
    for (GalleryEntry row in chosen) if (![row[@"star"] boolValue]) return NO;
    return YES;
}

// Serial read/modify/replace. A stale star/remove/clear never applies to newly
// imported objects. None of these operations unlinks or rewrites the media.
static NSArray<GalleryEntry> *gUpdateGuarded(int dir, GalleryChange change, NSArray<NSURL *> *urls,
    NSArray<GalleryEntry> *chosen, NSArray *shown, NSUInteger *skipped, RSGFileID expected, GMayPublish mayPublish) {
    NSArray *before = gLoad(dir);
    if (!before || change == GReload) return before;
    NSMutableArray<GalleryEntry> *rows = [before mutableCopy];
    if (change == GImport) {
        for (NSURL *url in urls.reverseObjectEnumerator) {
            // The queued catalog transaction may run well after publication.
            // Verify the item against the writer's descriptor at indexing time.
            NSMutableDictionary *row = [gEntryChecked(url, expected) mutableCopy];
            if (!row) { ++*skipped; continue; }
            // Reimporting the same inode in the same second starts a new
            // catalog record. Older catalogs without this field still load.
            row[@"recordID"] = NSUUID.UUID.UUIDString;
            NSUInteger index = gFind(rows, row[@"path"]);
            if (index != NSNotFound) {
                row[@"star"] = rows[index][@"star"];
                [rows removeObjectAtIndex:index];
            }
            if (rows.count >= MaxEntries) { ++*skipped; continue; }
            [rows insertObject:row atIndex:0];
        }
    } else if (change == GClear) {
        if (![before isEqualToArray:shown]) return nil;
        [rows removeAllObjects];
    } else {
        if (!chosen.count || chosen.count > rows.count) return nil;
        NSMutableIndexSet *indexes = [NSMutableIndexSet indexSet];
        NSArray *current = gRestore(rows,chosen,indexes);
        if (indexes.count != chosen.count || ![current isEqualToArray:chosen]) return nil;
        if (change == GRemove) [rows removeObjectsAtIndexes:indexes];
        else if (change == GStar) {
            BOOL star = !gStarred(chosen);
            [indexes enumerateIndexesUsingBlock:^(NSUInteger index, BOOL *stop) {
                NSMutableDictionary *updated = [rows[index] mutableCopy];
                updated[@"star"] = @(star);
                rows[index] = updated;
            }];
        } else return nil;
    }
    if (![rows isEqualToArray:before] && !gStore(dir, rows, mayPublish)) return nil;
    return [rows copy];
}

static NSArray<GalleryEntry> *gUpdateChecked(int dir, GalleryChange change, NSArray<NSURL *> *urls,
    NSArray<GalleryEntry> *chosen, NSArray *shown, NSUInteger *skipped, RSGFileID expected) {
    return gUpdateGuarded(dir,change,urls,chosen,shown,skipped,expected,nil);
}

static BOOL gAllowsImages(NSArray<GalleryEntry> *chosen, GalleryAction action) {
    NSUInteger n = chosen.count;
    if (!n || n > MaxGroup) return NO;
    switch (action) {
        case GPin: if (n > MaxPins) return NO; break;
        case GStitch: case GMakeGIF: if (n < 2) return NO; break;
        case GAdjust: if (n != 1) return NO; break;
        case GInspect: if (n > 2) return NO; break;
        case GPdf: case GExport: break;
        default: return NO;
    }
    NSUInteger remaining = MaxImage;
    for (GalleryEntry row in chosen) {
        unsigned long long size = [row[@"size"] unsignedLongLongValue];
        if (![row[@"kind"] isEqual:@"Image"] || !size || size > remaining ||
            (action == GExport && size > 32*1024*1024)) return NO;
        remaining -= (NSUInteger)size;
    }
    return YES;
}

// Only the explicit batch naming option needs the original leaves. Paths
// stay in the gallery, including when two selected names are identical.
static NSArray<NSString *> *gBatchLeaves(NSArray<GalleryEntry> *chosen, GalleryAction action) {
    if (action != GExport || chosen.count < 2) return nil;
    NSMutableArray<NSString *> *names = [NSMutableArray arrayWithCapacity:chosen.count];
    for (GalleryEntry row in chosen) {
        NSString *leaf = [row[@"path"] lastPathComponent];
        if (!leaf.length) return nil;
        [names addObject:leaf];
    }
    return [names copy];
}

// Worker only. Reject the entire selection if one item is stale, unavailable,
// animated, too large or mislabelled. Never reopen source files in the tools.
static NSArray<NSData *> *gSnapshotsWhile(NSArray<GalleryEntry> *chosen, GalleryAction action,
                                         GMayPublish current) {
    if (!gAllowsImages(chosen,action)) return nil;
    NSMutableArray<NSData *> *images = [NSMutableArray arrayWithCapacity:chosen.count];
    NSUInteger remaining = MaxImage;
    for (GalleryEntry entry in chosen) @autoreleasepool {
        if (current && !current()) return nil;
        int fd = gCurrent(entry);
        if (fd < 0) return nil;
        @try {
            NSData *bytes = gRead(fd,MIN(remaining,[entry[@"size"] unsignedIntegerValue]));
            if ((current && !current()) || bytes.length != [entry[@"size"] unsignedIntegerValue] ||
                !gRaster(bytes,NO,NO) ||
                ![gIdentity(fd) isEqual:entry[@"identity"]]) return nil;
            remaining -= bytes.length;
            [images addObject:bytes];
        } @finally { close(fd); }
    }
    return [images copy];
}

static NSArray<NSData *> *gSnapshots(NSArray<GalleryEntry> *chosen, GalleryAction action) {
    return gSnapshotsWhile(chosen,action,nil);
}

// For a group from one folder, walk each directory component just twice
// (before and after), not once per image on the AppKit handoff. Each leaf
// still passes the same local, resident, regular-file and identity checks.
static BOOL gCurrentInFolder(NSArray<GalleryEntry> *chosen, NSString *folder, GMayPublish current) {
    int parent = gLocal(folder,YES);
    if (parent < 0) return NO;
    @try {
        for (GalleryEntry entry in chosen) @autoreleasepool {
            if (current && !current()) return NO;
            NSString *path = entry[@"path"];
            if (!gPathOK(path)) return NO;
            int fd = gChild(parent,path.lastPathComponent.fileSystemRepresentation,NO);
            if (fd < 0) return NO;
            struct stat info;
            BOOL valid = [gIdentity(fd) isEqual:entry[@"identity"]] && !fstat(fd,&info) &&
                (uint64_t)info.st_size == [entry[@"size"] unsignedLongLongValue];
            close(fd);
            if (!valid) return NO;
        }
        int again = gLocal(folder,YES);
        if (again < 0) return NO;
        struct stat a, b;
        BOOL same = !fstat(parent,&a) && !fstat(again,&b) && a.st_dev == b.st_dev && a.st_ino == b.st_ino;
        close(again);
        return same && (!current || current());
    } @finally { close(parent); }
}

static BOOL gAllCurrentWhile(NSArray<GalleryEntry> *chosen, GMayPublish current) {
    if (!chosen.count || chosen.count > MaxGroup) return NO;
    if (chosen.count >= 3) {
        NSString *folder = [chosen.firstObject[@"path"] stringByDeletingLastPathComponent];
        BOOL shared = folder.length > 1;
        for (GalleryEntry row in chosen) {
            if (![[row[@"path"] stringByDeletingLastPathComponent] isEqual:folder]) {
                shared = NO;
                break;
            }
        }
        if (shared) return gCurrentInFolder(chosen,folder,current);
    }
    for (GalleryEntry entry in chosen) @autoreleasepool {
        if (current && !current()) return NO;
        int fd = gCurrent(entry);
        if (fd < 0) return NO;
        struct stat info;
        BOOL valid = !fstat(fd,&info) && (uint64_t)info.st_size == [entry[@"size"] unsignedLongLongValue];
        close(fd);
        if (!valid) return NO;
    }
    return YES;
}

static BOOL gAllCurrent(NSArray<GalleryEntry> *chosen) { return gAllCurrentWhile(chosen,nil); }

// Both gallery surfaces use exactly one ordered handoff. No tool receives
// partially loaded input, filesystem paths or a caller-provided output name.
static BOOL gOpenImages(NSArray<GalleryEntry> *chosen, NSArray<NSData *> *images, GalleryAction action) {
    if (images.count != chosen.count || !gAllowsImages(chosen,action)) return NO;
    RSGImage parts[MaxGroup];
    for (NSUInteger i=0; i<images.count; ++i) {
        if (images[i].length != [chosen[i][@"size"] unsignedLongLongValue]) return NO;
        parts[i] = (RSGImage){images[i].bytes,images[i].length};
    }
    __attribute__((objc_precise_lifetime)) NSArray *leaves = gBatchLeaves(chosen,action);
    if (action == GExport && images.count > 1 && leaves.count != images.count) return NO;
    return !rustshot_gallery_image_action((uint32_t)action,parts,images.count,(__bridge const void *)leaves);
}

static NSArray<NSURL *> *gRevealURLs(NSArray<GalleryEntry> *chosen) {
    NSMutableArray<NSURL *> *urls = [NSMutableArray arrayWithCapacity:chosen.count];
    for (GalleryEntry row in chosen)
        [urls addObject:[NSURL fileURLWithPath:row[@"path"] isDirectory:NO]];
    return urls.copy;
}

@interface RSGWindow : NSWindow
@property(nonatomic,weak) NSButton *selectVisible;
@end
@implementation RSGWindow
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    NSEventModifierFlags modifiers = event.modifierFlags &
        (NSEventModifierFlagCommand|NSEventModifierFlagShift|NSEventModifierFlagControl|NSEventModifierFlagOption);
    if (!self.attachedSheet && ![self.firstResponder isKindOfClass:NSTextView.class] &&
        modifiers == NSEventModifierFlagCommand && [event.charactersIgnoringModifiers.lowercaseString isEqual:@"a"]) {
        [self.selectVisible performClick:nil];
        return YES;
    }
    return [super performKeyEquivalent:event];
}
@end

@interface RSGCell : NSTableCellView
@property(nonatomic, strong) NSTextField *detail;
@property(nonatomic, strong) NSTextField *folder;
@end
@implementation RSGCell
@end

@interface RSGallery : NSObject <NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate, NSWindowDelegate>
@property(nonatomic, copy) NSString *root;
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic) BOOL opened;
@property(nonatomic) NSUInteger reloads;
@property(nonatomic, strong) NSTableView *table;
@property(nonatomic, strong) NSSearchField *search;
@property(nonatomic, strong) NSPopUpButton *filter;
@property(nonatomic, strong) NSTextField *status;
@property(nonatomic, strong) NSTextField *empty;
@property(nonatomic, strong) NSButton *addButton, *refreshButton;
@property(nonatomic, copy) NSString *selectionSummary;
@property(nonatomic, strong) NSButton *star;
@property(nonatomic, strong) NSButton *remove;
@property(nonatomic, strong) NSButton *clear;
@property(nonatomic, strong) NSButton *selectVisible;
@property(nonatomic, strong) NSPopUpButton *tools;
@property(nonatomic, strong) NSArray<NSButton *> *actions;
@property(nonatomic, copy) NSArray<GalleryEntry> *all;
@property(nonatomic, copy) NSArray<GalleryEntry> *rows;
@property(nonatomic, copy) NSArray<GalleryEntry> *chosen;
@property(nonatomic) BOOL restoring;
@property(nonatomic, strong) NSCache<NSArray *, id> *cache;
@property(nonatomic, strong) NSMutableSet<NSArray *> *loading;
@property(nonatomic, strong) NSOperationQueue *previews;
@property(nonatomic, strong) NSOperationQueue *searches;
@property(nonatomic, strong) NSCache<NSArray *, NSString *> *pixelSizes;
@property(nonatomic, copy) NSDictionary<NSString *, NSString *> *sizeLabels;
@property(nonatomic, copy) NSArray<GalleryEntry> *searchSelection;
@property(nonatomic) BOOL searchInitial;
@property(nonatomic, strong) dispatch_queue_t catalog;
@property(nonatomic) NSUInteger generation;
@property(nonatomic) NSUInteger pending;
@property(nonatomic) BOOL acting;
- (void)update:(GalleryChange)change urls:(NSArray<NSURL *> *)urls;
- (void)update:(GalleryChange)change urls:(NSArray<NSURL *> *)urls expected:(RSGFileID)expected;
- (void)show;
@end

static RSGallery *gallery;
#import "macos_gallery_embedded.h"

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
        _searches = [NSOperationQueue new];
        _searches.maxConcurrentOperationCount = 1;
        _searches.qualityOfService = NSQualityOfServiceUserInitiated;
        _cache = [NSCache new];
        _cache.countLimit = 150;
        _loading = [NSMutableSet set];
        _all = _rows = _chosen = @[];
    }
    return self;
}
- (GalleryEntry)selected {
    return self.chosen.count == 1 ? self.chosen.firstObject : nil;
}
- (NSButton *)button:(NSString *)title x:(CGFloat)x y:(CGFloat)y width:(CGFloat)width action:(SEL)action {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = NSMakeRect(x, y, width, 32);
    button.autoresizingMask = y > 100 ? NSViewMinYMargin : NSViewMaxYMargin;
    [self.window.contentView addSubview:button];
    return button;
}
- (void)makeWindow {
    RSGWindow *window = [[RSGWindow alloc] initWithContentRect:NSMakeRect(0,0,850,555)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                  NSWindowStyleMaskResizable | NSWindowStyleMaskMiniaturizable
        backing:NSBackingStoreBuffered defer:NO];
    self.window = window;
    window.releasedWhenClosed = NO;
    window.restorable = NO;
    window.delegate = self;
    window.contentMinSize = NSMakeSize(850, 355);
    NSView *root = window.contentView;
    self.addButton = [self button:@"" x:12 y:510 width:111 action:@selector(addFiles:)];
    self.filter = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(129,510,125,32) pullsDown:NO];
    self.filter.target = self;
    self.filter.action = @selector(filterRows:);
    self.filter.autoresizingMask = NSViewMinYMargin;
    [root addSubview:self.filter];
    self.search = [[NSSearchField alloc] initWithFrame:NSMakeRect(267,514,364,25)];
    self.search.delegate = self;
    self.search.autoresizingMask = NSViewWidthSizable | NSViewMinYMargin;
    [root addSubview:self.search];
    self.refreshButton = [self button:@"" x:641 y:510 width:81 action:@selector(reload:)];
    self.clear = [self button:@"" x:725 y:510 width:115 action:@selector(clearIndex:)];
    self.clear.autoresizingMask = self.refreshButton.autoresizingMask = NSViewMinXMargin | NSViewMinYMargin;
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 78, 850, 422)];
    scroll.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSNoBorder;
    NSTableView *table = [[NSTableView alloc] initWithFrame:scroll.contentView.bounds];
    self.table = table;
    table.headerView = nil;
    table.allowsMultipleSelection = YES;
    table.allowsEmptySelection = YES;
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
    self.status = gLabel(root, NSMakeRect(20,47,535,21), 12, NO);
    self.status.autoresizingMask = NSViewWidthSizable | NSViewMaxYMargin;
    self.selectVisible = [self button:@"" x:558 y:43 width:119
                               action:@selector(selectVisibleItems:)];
    window.selectVisible = self.selectVisible;
    self.tools = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(681,43,155,30) pullsDown:YES];
    self.tools.autoresizingMask = self.selectVisible.autoresizingMask = NSViewMinXMargin | NSViewMaxYMargin;
    self.tools.menu.autoenablesItems = NO;
    [root addSubview:self.tools];
    self.actions = @[
        [self button:@"" x:12 y:9 width:90 action:@selector(media:)],
        [self button:@"" x:106 y:9 width:145 action:@selector(media:)],
        [self button:@"" x:255 y:9 width:115 action:@selector(media:)],
        [self button:@"" x:374 y:9 width:104 action:@selector(media:)],
        [self button:@"" x:482 y:9 width:119 action:@selector(media:)],
        [self button:@"" x:374 y:9 width:104 action:@selector(media:)],
        [self button:@"" x:482 y:9 width:119 action:@selector(media:)]
    ];
    for (NSUInteger i = 0; i < self.actions.count; i++) self.actions[i].tag = i;
    self.star = [self button:@"" x:606 y:9 width:97 action:@selector(starItem:)];
    self.remove = [self button:@"" x:711 y:9 width:125 action:@selector(removeItem:)];
    [self languageChanged:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(languageChanged:)
        name:RSUILanguageDidChange object:nil];
    [window center];
}
- (void)languageChanged:(NSNotification *)note {
    // Keep the table, selection order, search field editor and preview jobs alive.
    self.window.title = gText(@"EaClip · 图库", @"EaClip · Gallery");
    self.addButton.title = gText(@"添加文件…", @"Add Files…");
    self.refreshButton.title = gText(@"刷新", @"Refresh");
    self.clear.title = gText(@"清空索引…", @"Clear Index…");
    self.search.placeholderString = gText(@"文件、目录、日期、尺寸 · 昨天 1920×1080",
                                         @"File, folder, date, size · Yesterday 1920×1080");
    self.search.toolTip = gText(@"空格分隔关键词，按添加日期和显示尺寸检索，例如 2026/12/28 图片 1920×1080",
                                @"Combine words, date added and display size, e.g. 2026/12/28 image 1920×1080");
    self.selectVisible.title = gText(@"全选 ⌘A",@"Select All ⌘A");
    self.actions[GReveal].title = gText(@"在 Finder 中显示", @"Show in Finder");
    self.actions[GEdit].title = gText(@"标注…", @"Annotate…");
    self.actions[GPin].title = gText(@"贴到屏幕", @"Pin to Screen");
    self.actions[GConvert].title = gText(@"截帧 / GIF…", @"Frame / GIF…");
    self.actions[GSaveMovie].title = gText(@"另存副本…", @"Save Copy…");
    self.remove.title = gText(@"移出图库…", @"Remove…");
    self.remove.toolTip = gText(@"仅移除索引，保留原文件", @"Remove from the index and keep the original file");
    NSArray *filters = @[gText(@"全部", @"All"), gText(@"图片", @"Images"), @"GIF",
        gText(@"录屏和视频", @"Videos"), gText(@"星标", @"Starred")];
    if (!self.filter.numberOfItems) [self.filter addItemsWithTitles:filters];
    else {
        for (NSUInteger i=0; i<filters.count; ++i) [self.filter itemAtIndex:i].title = filters[i];
        [self.filter synchronizeTitleAndSelectedItem];
    }
    NSArray *tools = @[gText(@"图片工具…",@"Image Tools…"), gText(@"拼接图片…",@"Combine Images…"),
        gText(@"转为 PDF…",@"Create PDF…"), gText(@"批量导出…",@"Batch Export…"),
        gText(@"对比两张图片…",@"Compare Two Images…"), gText(@"调整大小与格式…",@"Resize and Format…"),
        gText(@"制作 GIF…",@"Make GIF…")];
    if (!note) {
        [self.tools addItemWithTitle:tools[0]];
        for (NSUInteger i=1; i<tools.count; ++i) {
            NSMenuItem *item = [self.tools.menu addItemWithTitle:tools[i] action:@selector(media:) keyEquivalent:@""];
            item.target = self;
            item.tag = GStitch+i-1;
        }
    } else {
        for (NSUInteger i=0; i<tools.count; ++i) [self.tools itemAtIndex:i].title = tools[i];
        [self.tools synchronizeTitleAndSelectedItem];
    }
    [self updateEmptyMessage];
    if (!note || [self.status.stringValue isEqualToString:self.selectionSummary]) [self showSelection];
    else [self buttons]; // Preserve an outstanding warning or in-progress action.
}
- (void)buttons {
    GalleryEntry entry = self.selected;
    NSArray<GalleryEntry> *chosen = self.chosen;
    BOOL available = chosen.count && !self.acting;
    BOOL ready = entry && available;
    BOOL image = [entry[@"kind"] isEqual:@"Image"];
    BOOL movie = [entry[@"kind"] isEqual:@"Movie"];
    self.actions[GOpen].title = movie ? gText(@"预览", @"Preview") : gText(@"打开", @"Open");
    self.actions[GOpen].enabled = ready;
    self.actions[GReveal].enabled = available && chosen.count <= MaxGroup;
    self.actions[GReveal].toolTip = gText(@"一次最多显示 128 项。",@"Reveal up to 128 files at once.");
    self.actions[GCopy].title = movie ? gText(@"复制文件",@"Copy File") : gText(@"复制图片",@"Copy Image");
    self.actions[GCopy].enabled = ready;
    self.actions[GEdit].hidden = self.actions[GPin].hidden = movie;
    self.actions[GSaveMovie].hidden = !movie;
    self.actions[GSaveMovie].enabled = ready && movie;
    self.actions[GConvert].hidden = !gVideo(entry);
    self.actions[GConvert].enabled = ready && gVideo(entry);
    self.actions[GConvert].toolTip = gText(@"从本机 MP4、MOV 或 M4V 截取原尺寸画面或制作无声 GIF。",
        @"Take a full-size frame or create a silent GIF from a local MP4, MOV or M4V.");
    self.actions[GEdit].enabled = ready && image;
    self.actions[GPin].enabled = available && gAllowsImages(chosen,GPin);
    self.actions[GPin].toolTip = gText(@"最多 24 张静态图片，合计 64 MiB。",@"Up to 24 still images, 64 MiB total.");
    self.selectVisible.enabled = self.rows.count > 0;
    self.tools.enabled = NO;
    self.tools.toolTip = gText(@"按选择顺序处理静态图片，最多 128 张，合计 64 MiB。",
        @"Up to 128 still images in selection order, 64 MiB total.");
    for (NSMenuItem *item in self.tools.menu.itemArray) {
        if (item.tag < GStitch) continue;
        if (item.tag == GInspect) item.title = entry ? gText(@"查看与测量…",@"Inspect and Measure…") :
            gText(@"对比两张图片…",@"Compare Two Images…");
        if (item.tag == GExport) item.title = entry ? gText(@"分割图片…",@"Split Image…") :
            gText(@"批量导出…",@"Batch Export…");
        item.enabled = available && gAllowsImages(chosen,item.tag);
        if (item.enabled) self.tools.enabled = YES;
    }
    self.star.title = gStarred(chosen) ? gText(@"取消星标", @"Unstar") : gText(@"加星", @"Star");
    self.star.enabled = self.remove.enabled = available && !self.pending;
    self.clear.enabled = self.all.count && !self.pending && !self.acting;
}
- (NSString *)titleFor:(GalleryEntry)row {
    NSUInteger order = self.chosen.count > 1 ? [self.chosen indexOfObjectIdenticalTo:row] : NSNotFound;
    NSString *prefix = order == NSNotFound ? @"" : [NSString stringWithFormat:@"%lu.  ",(unsigned long)order+1];
    return [NSString stringWithFormat:@"%@%@%@",prefix,[row[@"star"] boolValue] ? @"★  " : @"",
        [row[@"path"] lastPathComponent]];
}
- (void)showSelection {
    NSRange visible = [self.table rowsInRect:self.table.visibleRect];
    for (NSUInteger i=visible.location; i<NSMaxRange(visible) && i<self.rows.count; ++i) {
        RSGCell *cell = (RSGCell *)[self.table viewAtColumn:0 row:(NSInteger)i makeIfNecessary:NO];
        cell.textField.stringValue = [self titleFor:self.rows[i]];
    }
    self.selectionSummary = [NSString stringWithFormat:
        gText(@"已选 %lu 项 · 显示 %lu/%lu · ⌘ 增减选择，Shift 连选",
              @"%lu selected · Showing %lu of %lu · ⌘ toggles, Shift selects a range"),
        (unsigned long)self.chosen.count,(unsigned long)self.rows.count,(unsigned long)self.all.count];
    self.status.stringValue = self.selectionSummary;
    [self buttons];
}
- (void)selectVisibleItems:(id)sender {
    if (!self.rows.count || self.window.attachedSheet) return;
    [self.window makeFirstResponder:self.table];
    self.restoring = YES;
    [self.table selectRowIndexes:[NSIndexSet indexSetWithIndexesInRange:NSMakeRange(0,self.rows.count)]
           byExtendingSelection:NO];
    self.restoring = NO;
    self.chosen = gSelection(self.rows,self.table.selectedRowIndexes,nil);
    [self showSelection];
}
- (void)applySearch:(NSArray<GalleryEntry> *)filtered labels:(NSDictionary *)labels generation:(NSUInteger)generation {
    if (generation != self.generation || !self.searchSelection) return;
    NSString *warning = [self.status.stringValue isEqual:self.selectionSummary] ? nil : self.status.stringValue;
    self.restoring = YES;
    self.rows = filtered;
    self.sizeLabels = labels;
    NSMutableIndexSet *indexes = [NSMutableIndexSet indexSet];
    self.chosen = gRestore(self.rows,self.searchSelection,indexes);
    self.searchSelection = nil;
    if (self.searchInitial && self.rows.count) {
        [indexes addIndex:0];
        self.chosen = @[self.rows.firstObject];
    }
    [self.table reloadData];
    [self.table selectRowIndexes:indexes byExtendingSelection:NO];
    if (indexes.count) [self.table scrollRowToVisible:indexes.firstIndex];
    self.restoring = NO;
    self.empty.hidden = self.rows.count > 0;
    [self updateEmptyMessage];
    [self showSelection];
    if (warning.length) self.status.stringValue = warning;
}
- (void)filterRows:(id)sender {
    NSUInteger generation = ++self.generation;
    [self.previews cancelAllOperations];
    [self.searches cancelAllOperations];
    [self.loading removeAllObjects];
    if (!self.searchSelection) {
        self.searchSelection = self.chosen;
        self.searchInitial = !self.rows.count && !self.chosen.count;
    }
    NSArray *all = self.all;
    NSInteger filter = self.filter.indexOfSelectedItem;
    NSString *query = [self.search.stringValue copy];
    if (!query.length || !all.count) {
        [self applySearch:gSearchRows(all,filter,@"",nil,nil,nil,nil,nil) labels:nil generation:generation];
        return;
    }
    // While typing, retain the pre-search selection only for restoration. No
    // command should target an item left over from the preceding results.
    self.restoring = YES;
    self.rows = self.chosen = @[];
    self.sizeLabels = nil;
    [self.table reloadData];
    self.restoring = NO;
    self.empty.hidden = NO;
    [self updateEmptyMessage];
    [self showSelection];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,120*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        if (self.generation != generation || !self.searchSelection) return;
        if (!self.pixelSizes) {
            self.pixelSizes = [NSCache new];
            self.pixelSizes.countLimit = MaxEntries;
        }
        NSCache *sizes = self.pixelSizes;
        NSBlockOperation *operation = [NSBlockOperation new];
        __weak NSOperation *weakJob = operation;
        [operation addExecutionBlock:^{
            @autoreleasepool {
                NSOperation *job = weakJob;
                if (!job || job.cancelled) return;
                NSCalendar *calendar = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
                NSMutableDictionary *labels = [NSMutableDictionary dictionary];
                NSArray *hits = gSearchRows(all,filter,query,calendar,NSDate.date,job,^NSString *(GalleryEntry row) {
                    return gPixelSize(row,job,sizes);
                },labels);
                NSArray *rows = gCurrentSizeHits(hits,labels,job);
                if (job.cancelled) return;
                dispatch_async(dispatch_get_main_queue(),^{
                    [self applySearch:rows labels:labels generation:generation];
                });
            }
        }];
        [self.searches addOperation:operation];
    });
}
- (void)updateEmptyMessage {
    self.empty.stringValue = self.searchSelection ? gText(@"正在检索图库…",@"Searching the gallery…") :
        self.all.count ? gText(@"没有匹配的项目", @"No matches") :
        gText(@"添加图片或录屏，或在 EaClip 中保存文件后回到这里。", @"Add images or recordings, or save a file in EaClip.");
}
- (void)controlTextDidChange:(NSNotification *)notification { [self filterRows:nil]; }
- (void)tableViewSelectionDidChange:(NSNotification *)notification {
    if (self.restoring) return;
    NSEventModifierFlags flags = NSApp.currentEvent.modifierFlags;
    BOOL append = (flags & NSEventModifierFlagCommand) && !(flags & NSEventModifierFlagShift);
    self.chosen = gSelection(self.rows,self.table.selectedRowIndexes,append ? self.chosen : nil);
    [self showSelection];
}
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return self.rows.count; }
- (void)preview:(GalleryEntry)entry index:(NSInteger)index {
    NSArray *key = @[entry[@"path"],entry[@"identity"]];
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
    id image = [self.cache objectForKey:@[path,entry[@"identity"]]];
    if (!image) [self preview:entry index:index];
    NSString *symbol = [entry[@"kind"] isEqual:@"Movie"] ? @"play.rectangle" : @"photo";
    cell.imageView.image = image && image != NSNull.null ? image :
        [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:nil];
    cell.textField.stringValue = [self titleFor:entry];
    NSString *added = [NSDateFormatter localizedStringFromDate:
        [NSDate dateWithTimeIntervalSince1970:[entry[@"added"] doubleValue]]
        dateStyle:NSDateFormatterMediumStyle timeStyle:NSDateFormatterShortStyle];
    NSString *size = [NSByteCountFormatter stringFromByteCount:[entry[@"size"] longLongValue]
        countStyle:NSByteCountFormatterCountStyleFile];
    NSString *pixels = self.sizeLabels[path];
    cell.detail.stringValue = [NSString stringWithFormat:@"%@   ·   %@%@   ·   %@%@",
        path.pathExtension.uppercaseString, pixels ? [pixels stringByAppendingString:@"   ·   "] : @"",size, added,
        image == NSNull.null ? gText(@"   ·   预览不可用", @"   ·   Preview unavailable") : @""];
    cell.folder.stringValue = path.stringByDeletingLastPathComponent;
    cell.toolTip = path;
    return cell;
}
- (void)update:(GalleryChange)change urls:(NSArray<NSURL *> *)urls {
    [self update:change urls:urls expected:(RSGFileID){0}];
}
- (void)update:(GalleryChange)change urls:(NSArray<NSURL *> *)urls expected:(RSGFileID)expected {
    NSArray<GalleryEntry> *chosen = self.chosen;
    NSArray *shown = self.all;
    RSGEmbedded *bound = geInstalled();
    if (change != GReload) ++self.pending;
    else ++self.reloads;
    [self buttons];
    dispatch_async(self.catalog, ^{
        @autoreleasepool {
            NSUInteger skipped = 0;
            NSArray *rows = nil;
            if (bound && geBound(bound)) {
                @try {
                    rows = gUpdateGuarded(bound.folder.fileDescriptor,change,urls,chosen,shown,&skipped,expected,
                                          ^BOOL{ return geBound(bound); });
                    if (rows && change != GReload) geCatalogChanged(bound);
                }
                @catch (NSException *error) {}
            }
            dispatch_async(dispatch_get_main_queue(), ^{
                if (change != GReload) --self.pending;
                else --self.reloads;
                if (!self.window.visible) return;
                if (!rows) {
                    self.status.stringValue = gText(@"记录已变化或图库不可写，请刷新。未修改原文件。",
                        @"Entries changed or the gallery is read-only. Refresh and try again. Originals kept.");
                    [self buttons];
                    return;
                }
                if (change == GReload || change == GRemove || change == GClear || change == GImport) {
                    [self.cache removeAllObjects];
                    self.pixelSizes = nil;
                }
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
- (void)starItem:(id)sender {
    if (self.chosen.count && !self.pending && !self.acting) [self update:GStar urls:nil];
}
- (void)removeItem:(id)sender {
    if (self.window.attachedSheet || self.pending || self.acting || !self.chosen.count) return;
    NSArray *snapshot = self.chosen;
    NSAlert *alert = [NSAlert new];
    alert.messageText = [NSString stringWithFormat:gText(@"从图库移出所选 %lu 项？",
        @"Remove %lu selected item(s) from the gallery?"),(unsigned long)snapshot.count];
    alert.informativeText = gText(@"只会移出这些图库记录及其星标。保留所有原文件。",
        @"Only these entries and their stars will be removed. All original files will be kept.");
    [alert addButtonWithTitle:gText(@"取消",@"Cancel")];
    [alert addButtonWithTitle:gText(@"移出图库",@"Remove")];
    [alert beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result) {
        if (result != NSAlertSecondButtonReturn) return;
        if (self.pending || self.acting || ![snapshot isEqualToArray:self.chosen]) {
            self.status.stringValue = gText(@"所选项目已变化，请重新确认。",@"Selection changed. Please confirm again.");
            return;
        }
        [self update:GRemove urls:nil];
    }];
}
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
- (void)selectionAction:(GalleryAction)action {
    NSArray<GalleryEntry> *chosen = self.chosen;
    BOOL reveal = action == GReveal;
    if (self.acting || !chosen.count || chosen.count > MaxGroup ||
        (!reveal && !gAllowsImages(chosen,action))) return;
    NSUInteger generation = self.generation;
    self.acting = YES;
    self.status.stringValue = gText(@"正在核对所选文件…",@"Checking selected files…");
    [self buttons];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            NSArray<NSData *> *images = nil;
            BOOL valid = NO;
            @try {
                if (!reveal) images = gSnapshots(chosen,action);
                valid = reveal ? gAllCurrent(chosen) : images.count == chosen.count;
            } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                self.acting = NO;
                [self buttons];
                if (!self.window.visible || generation != self.generation) return;
                if (![self.chosen isEqualToArray:chosen]) {
                    self.status.stringValue = gText(@"选择已变化，操作已取消。",@"Selection changed. Action cancelled.");
                    return;
                }
                if (!valid || !gAllCurrent(chosen)) {
                    self.status.stringValue = gText(@"所选文件已变化、不可用或不支持。操作已取消，请重新添加。",
                        @"A file changed or is unsupported. Nothing was opened. Add the local files again.");
                    return;
                }
                @try {
                    if (reveal) {
                        [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:gRevealURLs(chosen)];
                    } else if (!gOpenImages(chosen,images,action)) {
                        self.status.stringValue = gText(@"无法打开工具，请检查图片数量、大小或稍后重试。",
                            @"Tool unavailable. Check the image count and size or try again later.");
                        return;
                    }
                    [self showSelection];
                } @catch (NSException *error) {
                    self.status.stringValue = gText(@"操作失败，请重试。",@"Could not complete the action.");
                }
            });
        }
    });
}
- (void)media:(id)sender {
    GalleryAction action = [sender tag];
    if (action >= GStitch || (self.chosen.count > 1 && (action == GPin || action == GReveal))) {
        [self selectionAction:action];
        return;
    }
    GalleryEntry entry = self.selected;
    if (!entry || self.acting) return;
    BOOL movie = [entry[@"kind"] isEqual:@"Movie"];
    BOOL gif = [entry[@"kind"] isEqual:@"GIF"];
    if (action == GConvert || action == GSaveMovie) {
        if (!gVideo(entry)) return;
    } else if ((movie && action > GCopy) || (gif && action >= GEdit)) return;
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
                    if (action == GOpen || action == GReveal || movie) {
                        int current = gCurrent(entry);
                        if (current < 0) {
                            self.status.stringValue = gText(@"文件已变化，请重新添加。", @"File changed. Add it again.");
                            return;
                        }
                        close(current);
                    }
                    switch (action) {
                        case GOpen: ok = movie ? rsgOpenMovie(entry,NO) : [NSWorkspace.sharedWorkspace openURL:url]; break;
                        case GSaveMovie: ok = rsgOpenMovie(entry,YES); break;
                        case GReveal: [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[url]]; ok = YES; break;
                        case GCopy: {
                            GalleryCopyResult result = movie ?
                                rsgCopyMovie(NSPasteboard.generalPasteboard,entry,rsgHoldMovie(entry),version) :
                                rsgCopyData(NSPasteboard.generalPasteboard,bytes,type,version);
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
                        default: break;
                    }
                } @catch (NSException *error) {}
                if (ok) self.status.stringValue = action == GCopy ?
                    (movie ? gText(@"已复制视频文件",@"Video file copied") : gText(@"已复制图片", @"Image copied")) :
                    [entry[@"path"] lastPathComponent];
                else self.status.stringValue = movie ?
                    gText(@"视频不可用或正在处理另一段视频。请完成当前操作后重试。",
                          @"Video unavailable or another video is in use. Finish that operation and retry.") :
                    gText(@"操作失败，请重试。", @"Could not complete the action.");
            });
        }
    });
}
- (void)show {
    if (!self.window) [self makeWindow];
    if (self.window.miniaturized) [self.window deminiaturize:nil];
    [NSApp activateIgnoringOtherApps:YES];
    [self.window makeKeyAndOrderFront:nil];
    self.opened = YES;
    [self reload:nil];
}
- (void)windowWillClose:(NSNotification *)notification {
    self.opened = NO;
    ++self.generation;
    [self.searches cancelAllOperations];
    self.searchSelection = nil;
    self.pixelSizes = nil;
    self.sizeLabels = nil;
    [self.previews cancelAllOperations];
    [self.loading removeAllObjects];
    [self.cache removeAllObjects];
    self.all = self.rows = self.chosen = @[];
    self.search.stringValue = @"";
    [self.filter selectItemAtIndex:0];
    [self.table reloadData];
}
@end

// A fixed local midnight across New Year, synthetic catalog only. The matching
// row is outside the first screen and has no thumbnail or size in the index.
static BOOL gSearchFixture(void) {
    NSCalendar *calendar = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
    calendar.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
    NSDate *now = [NSDate dateWithTimeIntervalSince1970:1798761720]; // 2027-01-01 00:02
    GalleryEntry last = @{@"path":@"/Design/海报 Draft.PNG", @"kind":@"Image", @"added":@1798761480,
                          @"star":@YES, @"identity":@"last"};
    NSMutableArray *rows = [NSMutableArray array];
    for (int i=0; i<30; i++) {
        [rows addObject:@{@"kind":@"Image", @"path":[NSString stringWithFormat:@"/Design/%d.png",i],
                          @"added":@1798761720, @"star":@NO}];
    }
    [rows addObject:last];
    __block NSInteger reads = 0;
    GSizeReader reader = ^NSString *(GalleryEntry row) {
        ++reads;
        return row == last ? @"1920x1080" : nil;
    };
    NSMutableDictionary *labels = [NSMutableDictionary dictionary];
    if (gSearchRows(rows,0,@"x",calendar,now,nil,reader,nil).count ||
        gSearchRows(rows,0,@"xx",calendar,now,nil,reader,nil).count ||
        gSearchRows(rows,0,@"1x2x3",calendar,now,nil,reader,nil).count || reads ||
        !gDimensionWord(@"1920x") || !gDimensionWord(@"x1080")) return NO;
    NSArray *hits = gSearchRows(rows,0,@" 昨天  1920×1080 ",calendar,now,nil,reader,labels);
    if (![hits isEqualToArray:@[last]] || reads != 1 || ![labels[last[@"path"]] isEqual:@"1920×1080"]) return NO;
    if (gSearchRows(rows,1,@"DESIGN/海报\tdraft 2026/12/31 Yesterday 图片",calendar,now,nil,reader,nil).count != 1 ||
        gSearchRows(rows,2,@"1920x1080",calendar,now,nil,reader,nil).count ||
        gSearchRows(rows,0,@"1920x1080 absent",calendar,now,nil,reader,nil).count ||
        gSearchRows(rows,0,@"今天 Today",calendar,now,nil,reader,nil).count != 30 || reads != 1) return NO;
    if (gSearchRows(rows,4,@"1920X1080 1080",calendar,now,nil,reader,labels).count != 1 ||
        gSearchRows(rows,3,@"movie",calendar,now,nil,reader,nil).count ||
        gSearchRows(rows,4,@"1080x1920",calendar,now,nil,reader,nil).count || reads != 3) return NO;
    NSBlockOperation *cancelled = [NSBlockOperation new];
    [cancelled cancel];
    if (gSearchRows(rows,0,@"1920×1080",calendar,now,cancelled,reader,nil) || reads != 3) return NO;
    NSDate *today = [calendar startOfDayForDate:now];
    return [gDateTerms(@1798624800,calendar,today) containsString:@"周三 wednesday"] &&
        [gDateTerms(@1794736800,calendar,today) containsString:@"2026年11月15日 nov 15, 2026"] &&
        [gImageDimensions(1080,1920,@6) isEqual:@"1920x1080"] &&
        [gImageDimensions(1080,1920,@5) isEqual:@"1920x1080"] &&
        [gImageDimensions(1080,1920,@3) isEqual:@"1080x1920"] &&
        !gImageDimensions(1080,1920,@9) &&
        [gMovieDimensions(CGSizeMake(1080,1920),CGAffineTransformMake(0,1,-1,0,1920,0))
            isEqual:@"1920x1080"] && !gMovieDimensions(CGSizeZero,CGAffineTransformIdentity);
}

#ifdef RUSTSHOT_SMOKE
extern BOOL rustshot_gallery_mode_controls(void);
int rustshot_gallery_language_smoke(RSUITestSwitch choose) {
    @autoreleasepool {
        RSGallery *fixture = [RSGallery new];
        @try {
            [fixture makeWindow];
            [fixture.filter selectItemAtIndex:3];
            fixture.search.stringValue = @"搜索 Fixture";
            // A synthetic selection only; do not load the catalog or request previews.
            GalleryEntry movie = @{@"kind":@"Movie", @"path":@"Fixture.mp4", @"star":@YES};
            fixture.chosen = @[movie];
            [fixture showSelection];
            NSUInteger generation = fixture.generation;
            for (int i = 0; i < 3; ++i) {
                BOOL zh = choose(i != 1);
                if (rsUIIsChinese() != zh || fixture.window.visible ||
                    ![fixture.window.title isEqual:(zh ? @"EaClip · 图库" : @"EaClip · Gallery")]) return 1;
                if (fixture.filter.indexOfSelectedItem != 3 ||
                    ![fixture.filter.titleOfSelectedItem isEqual:(zh ? @"录屏和视频" : @"Videos")] ||
                    ![fixture.search.stringValue isEqual:@"搜索 Fixture"] || fixture.selected != movie ||
                    fixture.generation != generation) return 2;
                if (![fixture.actions[GCopy].title isEqual:(zh ? @"复制文件" : @"Copy File")] ||
                    ![fixture.star.title isEqual:(zh ? @"取消星标" : @"Unstar")] ||
                    ![fixture.status.stringValue hasPrefix:(zh ? @"已选 1 项" : @"1 selected")] ||
                    ![[fixture.tools.menu itemWithTag:GInspect].title isEqual:
                        (zh ? @"查看与测量…" : @"Inspect and Measure…")]) return 3;
                NSMenuItem *gif = [fixture.tools.menu itemWithTag:GMakeGIF];
                if (![gif.title isEqual:(zh ? @"制作 GIF…" : @"Make GIF…")] || gif.enabled ||
                    !rustshot_gallery_mode_controls()) return 9;
            }
            if (!gSearchFixture() || ![fixture.search.placeholderString containsString:@"1920×1080"]) return 5;
            fixture.all = @[movie];
            [fixture filterRows:nil];
            NSUInteger stale = fixture.generation;
            if (!fixture.searchSelection || fixture.selected || fixture.actions[GCopy].enabled) return 6;
            fixture.search.stringValue = @"昨天 1920×1080";
            [fixture filterRows:nil];
            [fixture applySearch:@[] labels:nil generation:stale];
            if (fixture.searchSelection.firstObject != movie || fixture.selected || fixture.rows.count) return 7;
            [fixture applySearch:@[] labels:nil generation:fixture.generation];
            if (fixture.searchSelection || fixture.selected || fixture.empty.hidden || fixture.window.visible) return 8;
            puts("Gallery search matched dates, dimensions and multiple keywords without stale results.");
            puts("Gallery tools opened GIF controls directly and kept the original combine layout.");
            return 0;
        } @catch (NSException *error) { return 4; }
        @finally { [fixture.window close]; }
    }
}
#endif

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
            @try {
                RSGallery *owner = [RSGallery new];
                owner.root = root;
                RSGEmbedded *bound = owner ? geBind(root,dir,owner.catalog) : nil;
                if (!bound) return 2;
                gallery = owner;
                @synchronized(RSGEmbedded.class) { geHost = bound; }
                return 0;
            } @finally { close(dir); }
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
    return NSThread.isMainThread && (gallery.pending != 0 || gallery.acting || geInstalled().active ||
                                    rsgGIFBusy() || rsgMovieBusy());
}

bool rustshot_gallery_idle(void) {
    // The reusable gallery object outlives its window. Hidden or minimized
    // windows remain live until the delegate receives windowWillClose.
    return NSThread.isMainThread && !gallery.opened && !gallery.window.visible &&
        !gallery.window.attachedSheet && !gallery.reloads && !gallery.previews.operationCount &&
        !gallery.searches.operationCount &&
        !rustshot_gallery_busy();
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
static NSData *gFixtureSized(CGFloat red, size_t w, size_t h) {
    CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
    CGContextRef canvas = CGBitmapContextCreate(NULL, w, h, 8, w*4, rgb, kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(rgb);
    if (!canvas) return nil;
    CGContextSetRGBFillColor(canvas, red,.3,.6,1);
    CGContextFillRect(canvas, CGRectMake(0,0,w,h));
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

static NSData *gFixtureColor(CGFloat red) { return gFixtureSized(red,8,4); }
static NSData *gFixturePNG(void) { return gFixtureColor(.1); }

static bool geIgnore(void *ctx,const uint8_t *key,const uint8_t *name,size_t n,uint32_t kind,
                     int64_t added,uint64_t size,bool star) { return true; }

static GEBatchItem geFixtureItem(RSGEmbedded *s, NSString *key) {
    GEBatchItem item = {0};
    GalleryEntry row = s.items[key];
    if (key.length != 64 || !row) return item;
    memcpy(item.key,key.UTF8String,64);
    item.size = [row[@"size"] unsignedLongLongValue];
    item.added = [row[@"added"] longLongValue];
    item.kind = geKind(row);
    item.starred = [row[@"star"] boolValue];
    return item;
}

// Reuse the synthetic MP4 from the video file-action test. Exercise the
// private catalog, worker and final checks without presenting either window.
BOOL rsgCheckEmbeddedMovie(NSURL *input, BOOL (^check)(NSDictionary *, AVURLAsset *, id)) {
    char root[] = "/private/tmp/eaclip-embedded-video-XXXXXX";
    if (!mkdtemp(root)) return NO;
    NSString *base = [NSString stringWithUTF8String:root];
    int parent = gLocal(base,YES), dir = gCatalog(base);
    @try {
        if (parent < 0 || dir < 0) return NO;
        dispatch_queue_t queue = dispatch_queue_create("cc.alinko.gallery.video.test",DISPATCH_QUEUE_SERIAL);
        RSGEmbedded *s = geBind(base,dir,queue);
        NSUInteger skipped = 0;
        if (!s || !gUpdateChecked(dir,GImport,@[input],nil,nil,&skipped,(RSGFileID){0}) ||
            skipped || geList(s,1,NULL,geIgnore) || s.items.count != 1) return NO;
        GEBatchItem item = geFixtureItem(s,s.items.allKeys.firstObject);
        if (item.kind != 2 || geSingleRequest(s,&item,GEdit) || geSingleRequest(s,&item,GPin)) return NO;
        GERequest *save = geSingleRequest(s,&item,GSaveMovie);
        GERequest *convert = geSingleRequest(s,&item,GConvert);
        if (gePrepare(s,save) || gePrepare(s,convert) || !geSingleCurrent(s,save) ||
            !geSingleCurrent(s,convert) || save.asset.URL.isFileURL || convert.asset.URL.isFileURL ||
            !save.file || !convert.file || !save.lease || !convert.lease || save.lease == convert.lease ||
            !check(convert.row,convert.asset,convert.lease)) return NO;
        // A byte-for-byte rewrite invalidates the old request even without
        // a list refresh or a change to the source video.
        if (!gStore(dir,gLoad(dir),nil) || geSingleCurrent(s,save) || geSingleCurrent(s,convert) ||
            geList(s,1,NULL,geIgnore)) return NO;
        save = geSingleRequest(s,&item,GSaveMovie);
        if (gePrepare(s,save) || !geSingleCurrent(s,save)) return NO;
        geCancel(s);
        dispatch_sync(queue,^{});
        return !geSingleCurrent(s,save) && gePrepare(s,convert) == GEChanged;
    } @catch (NSException *error) { return NO; }
    @finally {
        if (dir >= 0) { unlinkat(dir,IndexName,0); close(dir); }
        if (parent >= 0) { unlinkat(parent,"RustShotGallery",AT_REMOVEDIR); close(parent); }
        rmdir(root);
    }
}

// One private binding, never installed. All calls complete synchronously
// on the test worker, with the catalog queue idle between operations.
int rustshot_embedded_fixture(void *context, GERowSink sink, void *output, GEDataSink pngSink) {
    @autoreleasepool {
        char root[] = "/private/tmp/eaclip-embedded-XXXXXX";
        if (!mkdtemp(root)) return 1;
        NSString *base = [NSString stringWithUTF8String:root];
        int parent = gLocal(base,YES), dir = gCatalog(base), other = -1;
        @try {
            if (parent < 0 || dir < 0) return 2;
            dispatch_queue_t queue = dispatch_queue_create("cc.alinko.gallery.test",DISPATCH_QUEUE_SERIAL);
            RSGEmbedded *s = geBind(base,dir,queue);
            NSURL *url = [NSURL fileURLWithPath:[base stringByAppendingPathComponent:@"Sample.png"] isDirectory:NO];
            NSData *source = gFixtureSized(.8,600,300);
            if (!s || ![source writeToURL:url options:NSDataWritingWithoutOverwriting error:NULL]) return 3;
            NSUInteger skipped = 0;
            if (!gUpdateChecked(dir,GImport,@[url],nil,nil,&skipped,(RSGFileID){0}) ||
                skipped || geList(s,1,context,sink) || s.items.count != 1) return 4;
            NSString *key = s.items.allKeys.firstObject;
            NSData *thumb = geThumbnail(s,key,1);
            if (!thumb || geThumbnail(s,url.path,1) || geThumbnail(s,@"unknown",1)) return 5;
            uint64_t size = (600ull << 32) | 300;
            if (geDimensions(s,key,1) != size || geDimensions(s,key,1) != size ||
                geDimensions(s,url.path,1) || geDimensions(s,key,2)) return 38;
            pngSink(output,thumb.bytes,thumb.length);
            GEBatchItem item = geFixtureItem(s,key);
            GERequest *request = geSingleRequest(s,&item,GCopy);
            if (gePrepare(s,request) || ![source isEqual:request.bytes] ||
                ![request.type isEqual:@"public.png"] || !geSingleCurrent(s,request)) return 6;
            GEBatchItem altered = item;
            ++altered.size;
            if (gePrepare(s,geSingleRequest(s,&altered,GCopy)) != GEChanged ||
                geSingleRequest(s,&item,GSaveMovie) || geSingleRequest(s,&item,GConvert)) return 22;
            altered = item;
            ++altered.added;
            if (gePrepare(s,geSingleRequest(s,&altered,GOpen)) != GEChanged) return 23;
            geCancel(s);
            dispatch_sync(queue,^{});
            if (geCurrentRequest(s,request) || geThumbnail(s,key,1) || atomic_load(&s->revision) != 2) return 7;
            request.action = GEStar;
            if (!gePrepare(s,request) || gStarred(gLoad(dir)) || geList(s,2,NULL,geIgnore)) return 8;
            request = geSingleRequest(s,&item,GEStar);
            if (gePrepare(s,request) || !gStarred(gLoad(dir)) || atomic_load(&s->revision) != 3 ||
                geList(s,2,NULL,geIgnore) || !s.items[key] || !gePrepare(s,request)) return 9;
            item.starred = 1;
            request = geSingleRequest(s,&item,GEStar);
            if (gUpdateGuarded(dir,GStar,nil,@[s.items[key]],nil,&skipped,(RSGFileID){0},
                               ^BOOL{ return NO; }) || !gStarred(gLoad(dir))) return 10;
            if (gePrepare(s,request) || gStarred(gLoad(dir)) || geList(s,2,NULL,geIgnore)) return 11;
            // Same file, same instant, different record. Old controls cannot
            // walk through the new registration or recover arbitrary paths.
            if (!gUpdateChecked(dir,GImport,@[url],nil,nil,&skipped,(RSGFileID){0}) ||
                geThumbnail(s,key,2) || geList(s,2,NULL,geIgnore) || s.items[key] || !gePrepare(s,request))
                return 12;
            key = s.items.allKeys.firstObject;
            item = geFixtureItem(s,key);
            request = geSingleRequest(s,&item,GEStar);
            GERequest *pending = geSingleRequest(s,&item,GOpen);
            if (gePrepare(s,pending) || !geSingleCurrent(s,pending)) return 24;
            if (renameat(parent,"Sample.png",parent,"Original.png") ||
                ![source writeToURL:url options:NSDataWritingWithoutOverwriting error:NULL]) return 13;
            if (geSingleCurrent(s,pending) || geThumbnail(s,key,2) || geDimensions(s,key,2) ||
                !gePrepare(s,request) || gStarred(gLoad(dir))) return 14;
            if (unlinkat(parent,"Sample.png",0) || symlinkat("Original.png",parent,"Sample.png") ||
                geThumbnail(s,key,2) || geDimensions(s,key,2) || !gePrepare(s,request)) return 15;
            if (unlinkat(parent,"Sample.png",0) || renameat(parent,"Original.png",parent,"Sample.png") ||
                !geThumbnail(s,key,2) || geDimensions(s,key,2) != size) return 16;
            // Even a byte-for-byte index at the same pathname cannot replace
            // the installed directory. Never recreate it during a lookup.
            if (renameat(parent,"RustShotGallery",parent,"old") || geBound(s)) return 17;
            struct stat absent;
            if (!fstatat(parent,"RustShotGallery",&absent,AT_SYMLINK_NOFOLLOW) || errno != ENOENT) return 18;
            other = gCatalog(base);
            uint8_t currentHit = 0;
            if (other < 0 || !gStore(other,gLoad(dir),nil) || geBound(s) ||
                geCheckDimensionHits(s,2,item.key,1,&currentHit) ||
                !geList(s,2,NULL,geIgnore) || geThumbnail(s,key,2) || !gePrepare(s,request) ||
                gStarred(gLoad(dir)) || gStarred(gLoad(other))) return 19;
            RSGEmbedded *replacement = geBind(base,other,queue);
            if (!replacement || geList(replacement,1,NULL,geIgnore) || replacement.items.count != 1 ||
                replacement.items[key] || geThumbnail(replacement,key,1)) return 21;
            return 0;
        } @catch (NSException *e) { return 20; }
        @finally {
            if (dir >= 0) { unlinkat(dir,IndexName,0); close(dir); }
            if (other >= 0) { unlinkat(other,IndexName,0); close(other); }
            if (parent >= 0) {
                unlinkat(parent,"Sample.png",0);
                unlinkat(parent,"Original.png",0);
                unlinkat(parent,"RustShotGallery",AT_REMOVEDIR);
                unlinkat(parent,"old",AT_REMOVEDIR);
                close(parent);
            }
            rmdir(root);
        }
    }
}

// Private catalog and synthetic media only. Run the real selection ABI and
// worker stages, stopping before any AppKit, Finder or tool presentation.
int rustshot_embedded_batch_fixture(void *context, GERowSink sink,
                                    bool (*selectPair)(const void *,GEBatchItem *,size_t)) {
    @autoreleasepool {
        char root[] = "/private/tmp/eaclip-gallery-batch-XXXXXX";
        if (!mkdtemp(root)) return 1;
        NSString *base = [NSString stringWithUTF8String:root];
        int parent = gLocal(base,YES), dir = gCatalog(base);
        @try {
            if (parent < 0 || dir < 0) return 2;
            dispatch_queue_t queue = dispatch_queue_create("cc.alinko.gallery.batch.test",DISPATCH_QUEUE_SERIAL);
            RSGEmbedded *s = geBind(base,dir,queue);
            NSURL *folder = [NSURL fileURLWithPath:base isDirectory:YES];
            NSURL *a = [folder URLByAppendingPathComponent:@"a.png"];
            NSURL *b = [folder URLByAppendingPathComponent:@"b.png"];
            NSURL *c = [folder URLByAppendingPathComponent:@"c.png"];
            NSData *first = gFixtureColor(.1), *last = gFixtureColor(.9);
            NSData *bad = [@"not an image" dataUsingEncoding:NSUTF8StringEncoding];
            if (!s || [first isEqual:last] ||
                ![first writeToURL:a options:NSDataWritingWithoutOverwriting error:NULL] ||
                ![bad writeToURL:b options:NSDataWritingWithoutOverwriting error:NULL] ||
                ![last writeToURL:c options:NSDataWritingWithoutOverwriting error:NULL]) return 3;
            NSUInteger skipped = 0;
            RSGFileID any = {0};
            NSArray<GalleryEntry> *rows = gUpdateChecked(dir,GImport,@[a,b,c],nil,nil,&skipped,any);
            if (rows.count != 3 || skipped || !gUpdateChecked(dir,GStar,nil,@[rows[0]],nil,&skipped,any) ||
                geList(s,1,context,sink)) return 4;
            __block NSUInteger checked = 0;
            if (!gAllCurrent(rows) || gAllCurrentWhile(rows,^BOOL{ return ++checked < 2; }) ||
                checked != 2) return 26;
            GEBatchItem pair[3] = {0}; // Reserve a third slot for the rejected three-image comparison.
            if (!selectPair(context,pair,2) || pair[0].starred || !pair[1].starred) return 5;
            if (geBatchRequest(s,pair,3,GInspect) || geBatchRequest(s,pair,MaxGroup+1,GReveal) ||
                geBatchRequest(s,pair,2,GCopy) || geBatchRequest(s,pair,2,GAdjust) ||
                geBatchRequest(s,pair,1,GMakeGIF)) return 6;
            for (NSNumber *action in @[@(GInspect),@(GAdjust),@(GExport)]) {
                GERequest *one = geBatchRequest(s,pair,1,action.unsignedIntValue);
                if (!one || gePrepare(s,one) || ![one.images isEqualToArray:@[last]] ||
                    !geBatchCurrent(s,one) || gBatchLeaves(one.chosen,one.action)) return 28;
            }
            GERequest *reveal = geBatchRequest(s,pair,2,GReveal);
            if (gePrepare(s,reveal) || reveal.urls.count != 2 || ![reveal.urls[0].path isEqual:c.path] ||
                ![reveal.urls[1].path isEqual:a.path] || reveal.images ||
                !geBatchCurrent(s,reveal)) return 7;
            for (NSNumber *action in @[@(GExport),@(GPdf),@(GInspect),@(GStitch),@(GMakeGIF),@(GPin)]) {
                GERequest *images = geBatchRequest(s,pair,2,action.unsignedIntValue);
                if (gePrepare(s,images) || ![images.images isEqualToArray:@[last,first]] ||
                    ![images.chosen isEqualToArray:reveal.chosen] || images.urls) return 8;
                if (images.action == GExport && ![gBatchLeaves(images.chosen,GExport)
                    isEqualToArray:@[@"c.png",@"a.png"]]) return 9;
            }
            __block NSUInteger reads = 0;
            if (gSnapshotsWhile(reveal.chosen,GPdf,^BOOL{ return ++reads < 3; }) || reads != 3) return 10;
            GEBatchItem changed[2] = {pair[0],pair[0]};
            if (gePrepare(s,geBatchRequest(s,changed,2,GESetStar)) != GESelection) return 11;
            changed[1] = pair[1];
            ++changed[1].size;
            if (gePrepare(s,geBatchRequest(s,changed,2,GPdf)) != GEChanged) return 12;
            // A bad second image leaves no partial snapshot to hand off.
            changed[1] = pair[0];
            changed[1].size = bad.length;
            changed[1].added = [rows[1][@"added"] longLongValue];
            NSString *badKey = geKey(s,rows[1]);
            if (badKey.length != 64) return 13;
            memcpy(changed[1].key,badKey.UTF8String,64);
            GERequest *invalid = geBatchRequest(s,changed,2,GPdf);
            if (gePrepare(s,invalid) != GEImageRead || invalid.images) return 14;
            invalid = geBatchRequest(s,changed,2,GMakeGIF);
            if (gePrepare(s,invalid) != GEImageRead || invalid.images) return 29;
            // A mixed selection can explicitly unstar. No-op requests do
            // not toggle or publish a second index. The middle row stays out.
            GERequest *stale = geBatchRequest(s,pair,2,GESetStar);
            if (gePrepare(s,geBatchRequest(s,pair,2,GEClearStar)) ||
                geCurrentRequest(s,reveal) || gePrepare(s,stale) != GEChanged ||
                ![gLoad(dir) isEqualToArray:rows] || geList(s,1,NULL,geIgnore)) return 15;
            if (gePrepare(s,geBatchRequest(s,pair,2,GESetStar)) != GEChanged) return 16;
            pair[1].starred = 0;
            NSString *stamp = geStamp(s);
            if (gePrepare(s,geBatchRequest(s,pair,2,GEClearStar)) || ![geStamp(s) isEqual:stamp]) return 17;
            if (gePrepare(s,geBatchRequest(s,pair,2,GESetStar)) || geList(s,1,NULL,geIgnore)) return 18;
            NSArray<GalleryEntry> *starred = gLoad(dir);
            if (starred.count != 3 || !gStarred(@[starred[0],starred[2]]) ||
                ![starred[1] isEqual:rows[1]] || atomic_load(&s->revision) != 3) return 19;
            pair[0].starred = pair[1].starred = 1;
            GERequest *cancel = geBatchRequest(s,pair,2,GEClearStar);
            GERequest *pending = geBatchRequest(s,pair,2,GMakeGIF);
            if (gePrepare(s,pending)) return 20;
            geCancel(s);
            dispatch_sync(queue,^{});
            if (geBatchCurrent(s,pending) || gePrepare(s,cancel) != GEChanged ||
                ![gLoad(dir) isEqualToArray:starred] || geList(s,2,NULL,geIgnore)) return 21;
            // A matches first. It can be replaced while C is still being
            // measured, without any change to the index or the search epoch.
            uint8_t hitKeys[128], currentHits[2] = {0};
            memcpy(hitKeys,pair[1].key,64);
            memcpy(hitKeys+64,pair[0].key,64);
            uint64_t expectedSize = ((uint64_t)8 << 32) | 4;
            if (geCheckDimensionHits(s,1,hitKeys,2,currentHits) ||
                geDimensions(s,geDecodeKey(hitKeys),2) != expectedSize ||
                !geCheckDimensionHits(s,2,hitKeys,2,currentHits) || !currentHits[0] || !currentHits[1])
                return 30;
            reveal = geBatchRequest(s,pair,2,GReveal);
            pending = geBatchRequest(s,pair,2,GPdf);
            if (gePrepare(s,reveal) || gePrepare(s,pending) || renameat(parent,"a.png",parent,"original.png") ||
                ![first writeToURL:a options:NSDataWritingWithoutOverwriting error:NULL]) return 22;
            if (geDimensions(s,geDecodeKey(hitKeys+64),2) != expectedSize ||
                !geCheckDimensionHits(s,2,hitKeys,2,currentHits) || currentHits[0] || !currentHits[1])
                return 31;
            if (gAllCurrent(rows) || geBatchCurrent(s,reveal) || geBatchCurrent(s,pending) ||
                gePrepare(s,geBatchRequest(s,pair,2,GEClearStar)) != GEChanged ||
                gePrepare(s,geBatchRequest(s,pair,2,GExport)) != GEChanged ||
                ![gLoad(dir) isEqualToArray:starred]) return 23;
            if (unlinkat(parent,"a.png",0) || symlinkat("original.png",parent,"a.png") ||
                !gePrepare(s,geBatchRequest(s,pair,2,GReveal)) ||
                !gePrepare(s,geBatchRequest(s,pair,2,GEClearStar))) return 24;
            if (!geCheckDimensionHits(s,2,hitKeys,2,currentHits) || currentHits[0] || !currentHits[1])
                return 32;
            if (unlinkat(parent,"a.png",0) || renameat(parent,"original.png",parent,"a.png") ||
                !gUpdateChecked(dir,GImport,@[a],nil,nil,&skipped,any) || geList(s,2,NULL,geIgnore) ||
                gePrepare(s,geBatchRequest(s,pair,2,GEClearStar)) != GEChanged) return 25;
            if (!geCheckDimensionHits(s,2,hitKeys,2,currentHits) || currentHits[0] || !currentHits[1])
                return 33;
            if (![first isEqual:[NSData dataWithContentsOfURL:a]] ||
                ![last isEqual:[NSData dataWithContentsOfURL:c]]) return 26;
            return 0;
        } @catch (NSException *error) { return 27; }
        @finally {
            if (dir >= 0) { unlinkat(dir,IndexName,0); close(dir); }
            if (parent >= 0) {
                unlinkat(parent,"a.png",0);
                unlinkat(parent,"b.png",0);
                unlinkat(parent,"c.png",0);
                unlinkat(parent,"original.png",0);
                unlinkat(parent,"RustShotGallery",AT_REMOVEDIR);
                close(parent);
            }
            rmdir(root);
        }
    }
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
            if (current == initial || rsgCopyData(board, png, NSPasteboardTypePNG, initial) != GCopyChanged ||
                rsgCopyData(board, nil, NSPasteboardTypePNG, current) != GCopyFailed ||
                board.changeCount != current || ![[board stringForType:NSPasteboardTypeString] isEqual:@"newer text"])
                return false;
            if (rsgCopyData(board, png, NSPasteboardTypePNG, current) != GCopyDone) return false;
            NSArray<NSPasteboardItem *> *items = board.pasteboardItems;
            return items.count == 1 && [[items.firstObject dataForType:NSPasteboardTypePNG] isEqualToData:png] &&
                [[items.firstObject stringForType:@"cc.alinko.eaclip.internal"] isEqual:@"1"] &&
                ![items.firstObject.types containsObject:@"org.nspasteboard.AutoGeneratedType"];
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
        return gSearchFixture() && gSearchRows(@[row],1,@"board",nil,nil,nil,nil,nil).count == 1 &&
            !gInFilter(row,2) && gSearchRows(@[row],4,@"sample",nil,nil,nil,nil,nil).count == 1 &&
            !gInFilter(row,3) && !gSearchRows(@[row],0,@"missing",nil,nil,nil,nil,nil).count &&
            [gKind(@"a.mov") isEqual:@"Movie"] &&
            [gKind(@"a.GIF") isEqual:@"GIF"] && !gKind(@"a.txt");
    }
}

static NSArray<GalleryEntry> *gUpdate(int dir, GalleryChange change, NSArray<NSURL *> *urls,
                                      GalleryEntry selected, NSArray *shown, NSUInteger *skipped) {
    return gUpdateChecked(dir, change, urls, selected ? @[selected] : nil, shown, skipped, (RSGFileID){0});
}

// No live catalog, windows, pasteboard, Finder or pin manager. Exercise
// selection and the actual transaction and file readers on a private index.
int rustshot_gallery_test_selection(void) {
    @autoreleasepool {
        char root[] = "/private/tmp/eaclip-selection-XXXXXX";
        if (!mkdtemp(root)) return 1;
        NSString *base = [NSString stringWithUTF8String:root];
        int dir = gCatalog(base), parent = gLocal(base,YES);
        @try {
            if (dir < 0 || parent < 0) return 2;
            NSURL *folder = [NSURL fileURLWithPath:base isDirectory:YES];
            NSURL *a = [folder URLByAppendingPathComponent:@"a.png"];
            NSURL *b = [folder URLByAppendingPathComponent:@"b.png"];
            NSURL *c = [folder URLByAppendingPathComponent:@"c.png"];
            NSData *first = gFixtureColor(0), *last = gFixtureColor(1);
            if ([first isEqual:last] || ![first writeToURL:a options:NSDataWritingWithoutOverwriting error:NULL] ||
                ![first writeToURL:b options:NSDataWritingWithoutOverwriting error:NULL] ||
                ![last writeToURL:c options:NSDataWritingWithoutOverwriting error:NULL]) return 3;
            NSUInteger skipped = 0;
            NSArray<GalleryEntry> *rows = gUpdate(dir,GImport,@[a,b,c],nil,nil,&skipped);
            if (skipped || rows.count != 3) return 4;
            NSMutableIndexSet *indexes = [NSMutableIndexSet indexSetWithIndex:2];
            NSArray *chosen = gSelection(rows,indexes,nil);
            [indexes addIndex:0];
            chosen = gSelection(rows,indexes,chosen);
            if (![chosen isEqualToArray:@[rows[2],rows[0]]] ||
                ![gSelection(rows,indexes,nil) isEqualToArray:@[rows[0],rows[2]]]) return 5;
            if (![gSelection(rows,[NSIndexSet indexSetWithIndexesInRange:NSMakeRange(0,3)],nil) isEqual:rows] ||
                gSelection(rows,[NSIndexSet indexSetWithIndex:3],nil).count) return 6;
            if (![gSnapshots(chosen,GPin) isEqualToArray:@[last,first]] || !gAllCurrent(chosen)) return 7;
            if (![gBatchLeaves(chosen,GExport) isEqualToArray:@[@"c.png",@"a.png"]] ||
                gBatchLeaves(chosen,GPin) || gBatchLeaves(@[rows[0]],GExport) ||
                gBatchLeaves(@[rows[0],@{}],GExport)) return 19;
            if (gAllowsImages(rows,GInspect) || gAllowsImages(chosen,GAdjust) ||
                !gAllowsImages(chosen,GInspect) || !gAllowsImages(rows,GStitch)) return 8;
            NSMutableDictionary *movie = [rows[0] mutableCopy];
            movie[@"kind"] = @"Movie";
            if (gSnapshots(@[rows[2],movie],GPdf)) return 9;
            [indexes removeAllIndexes];
            NSArray *filtered = gRestore(@[rows[1],rows[2]],chosen,indexes);
            if (![filtered isEqualToArray:@[rows[2]]] || indexes.count != 1 || indexes.firstIndex != 1) return 10;
            // One changed row invalidates the whole old selection. A mixed
            // selection is first starred uniformly and can then be unstarred.
            NSArray *mixed = gUpdate(dir,GStar,nil,rows[0],nil,&skipped);
            RSGFileID anyFile = {0};
            if (!mixed || gUpdateChecked(dir,GRemove,nil,chosen,nil,&skipped,anyFile) ||
                gUpdateChecked(dir,GStar,nil,chosen,nil,&skipped,anyFile) ||
                ![gLoad(dir) isEqualToArray:mixed]) return 11;
            NSArray *updated = gRestore(mixed,chosen,nil);
            NSArray *starred = gUpdateChecked(dir,GStar,nil,updated,nil,&skipped,anyFile);
            updated = gRestore(starred,chosen,nil);
            if (updated.count != 2 || !gStarred(updated) || [starred[1][@"star"] boolValue] ||
                ![gSnapshots(updated,GInspect) isEqualToArray:@[last,first]]) return 12;
            NSArray *unstarred = gUpdateChecked(dir,GStar,nil,updated,nil,&skipped,anyFile);
            if (![unstarred isEqualToArray:rows]) return 13;
            if (renameat(parent,"c.png",parent,"old.png") ||
                ![last writeToURL:c options:NSDataWritingWithoutOverwriting error:NULL]) return 14;
            if (gSnapshots(chosen,GPin) || gAllCurrent(chosen)) return 15;
            NSArray *replaced = gUpdate(dir,GImport,@[c],nil,nil,&skipped);
            if (replaced.count != 3 || ![gRestore(replaced,chosen,nil) isEqualToArray:@[rows[0]]] ||
                gUpdateChecked(dir,GRemove,nil,chosen,nil,&skipped,anyFile)) return 16;
            NSArray *remove = @[rows[0],rows[1]];
            NSArray *left = gUpdateChecked(dir,GRemove,nil,remove,nil,&skipped,anyFile);
            if (![left isEqualToArray:@[replaced[0]]] || ![gLoad(dir) isEqualToArray:left] ||
                ![gSnapshots(remove,GPdf) isEqualToArray:@[first,first]] ||
                ![[NSData dataWithContentsOfURL:c] isEqualToData:last]) return 17;
            return 0;
        } @catch (NSException *error) { return 18; }
        @finally {
            if (dir >= 0) { unlinkat(dir,IndexName,0); close(dir); }
            if (parent >= 0) {
                unlinkat(parent,"a.png",0);
                unlinkat(parent,"b.png",0);
                unlinkat(parent,"c.png",0);
                unlinkat(parent,"old.png",0);
                unlinkat(parent,"RustShotGallery",AT_REMOVEDIR);
                close(parent);
            }
            rmdir(root);
        }
    }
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
            NSCache *sizes = [NSCache new];
            if (![gPixelSize(initial,nil,sizes) isEqual:@"8x4"]) return false;
            NSArray *hits = rows;
            NSMutableDictionary *labels = [@{initial[@"path"]:@"8×4"} mutableCopy];
            if (![gCurrentSizeHits(hits,labels,nil) isEqualToArray:rows]) return false;
            NSMutableDictionary *alias = [initial mutableCopy];
            alias[@"path"] = [base stringByAppendingPathComponent:@"link.png"];
            if (gPixelSize(alias,nil,sizes)) return false;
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
            if (gPixelSize(initial,nil,sizes) || gPixelSize(initial,nil,nil)) return false;
            if (gCurrentSizeHits(hits,labels,nil).count || labels.count) return false;
            NSArray *delayed = gUpdateChecked(dir, GImport, @[url], nil, nil, &skipped, expected);
            if (skipped != 1 || ![delayed isEqualToArray:rows] || ![gLoad(dir) isEqualToArray:rows])
                return false;
            skipped = 0;
            rows = gUpdate(dir, GImport, @[url], nil, nil, &skipped);
            if (rows.count != 1 || ![rows.firstObject[@"star"] boolValue] ||
                !gThumbnail(rows.firstObject) || ![gPixelSize(rows.firstObject,nil,sizes) isEqual:@"8x4"]) return false;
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
