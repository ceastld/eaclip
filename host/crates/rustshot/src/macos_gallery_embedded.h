#pragma once
// Private to macos_gallery.m. Only the catalog queue owns the snapshot.
// AppKit owns the single pending command and delivery. The worker ABI
// accepts fixed-length opaque keys, never filenames or arbitrary URLs.
#import <CommonCrypto/CommonDigest.h>

typedef bool (*GERowSink)(void *,const uint8_t *,const uint8_t *,size_t,uint32_t,int64_t,uint64_t,bool);
typedef void (*GEDataSink)(void *,const uint8_t *,size_t);
enum { GEWrongThread=1, GEUnavailable, GEChanged, GEUnsupported, GEBusy, GEClipboard,
       GEStarFailed, GEFailed, GESelection, GEImageLimit, GEImageRead, GEVideoLimit };
enum { GEStar=100, GESetStar, GEClearStar };
typedef struct {
    uint8_t key[64];
    uint64_t size;
    int64_t added;
    uint32_t kind, starred;
} GEBatchItem;

@interface RSGEmbedded : NSObject {
@public
    atomic_uint_fast64_t epoch, revision, command;
}
@property(nonatomic,copy) NSString *path, *stamp;
@property(nonatomic,strong) NSFileHandle *folder;
@property(nonatomic) RSGFileID parent, catalogID;
@property(nonatomic,strong) dispatch_queue_t queue, thumbnails;
@property(nonatomic,copy) NSDictionary<NSString *,GalleryEntry> *items;
@property(nonatomic,strong) NSCache *pixelSizes;
@property(nonatomic) uint64_t listed;
@property(nonatomic) BOOL active;
@property(nonatomic) int result;
@end
@implementation RSGEmbedded
@end

static RSGEmbedded *geHost;
static RSGEmbedded *geInstalled(void) {
    @synchronized(RSGEmbedded.class) { return geHost; }
}

static RSGEmbedded *geBind(NSString *root, int directory, dispatch_queue_t queue) {
    struct stat parent, catalog;
    if (fstat(directory,&catalog) || fstatat(directory,"..",&parent,AT_SYMLINK_NOFOLLOW)) return nil;
    RSGEmbedded *s = [RSGEmbedded new];
    s.parent = (RSGFileID){(uint64_t)parent.st_dev,(uint64_t)parent.st_ino};
    s.catalogID = (RSGFileID){(uint64_t)catalog.st_dev,(uint64_t)catalog.st_ino};
    s.path = [root stringByAppendingPathComponent:@"RustShotGallery"];
    s.queue = queue;
    s.pixelSizes = [NSCache new];
    s.pixelSizes.countLimit = MaxEntries;
    s.thumbnails = dispatch_queue_create("cc.alinko.gallery.host.thumbnails",DISPATCH_QUEUE_SERIAL);
    int copy = fcntl(directory,F_DUPFD_CLOEXEC,0);
    if (copy < 0) return nil;
    s.folder = [[NSFileHandle alloc] initWithFileDescriptor:copy closeOnDealloc:YES];
    if (!s.folder) { close(copy); return nil; }
    atomic_init(&s->epoch,1);
    atomic_init(&s->revision,1);
    atomic_init(&s->command,1);
    s.result = -1;
    return s;
}

// Validate every directory component anew without mkdir. Keeping an open
// directory descriptor also prevents reuse of a deleted catalog's inode.
static BOOL geBound(RSGEmbedded *s) {
    int fd = gLocal(s.path,YES);
    if (fd < 0) return NO;
    struct stat original, current, parent;
    BOOL ok = !fstat(s.folder.fileDescriptor,&original) && !fstat(fd,&current) &&
        current.st_dev == original.st_dev && current.st_ino == original.st_ino &&
        current.st_uid == geteuid() && !(current.st_mode & 0022) &&
        !fstatat(fd,"..",&parent,AT_SYMLINK_NOFOLLOW) &&
        (uint64_t)parent.st_dev == s.parent.device && (uint64_t)parent.st_ino == s.parent.inode;
    close(fd);
    return ok;
}

static NSString *geStamp(RSGEmbedded *s) {
    if (!geBound(s)) return nil;
    struct stat info;
    if (fstatat(s.folder.fileDescriptor,IndexName,&info,AT_SYMLINK_NOFOLLOW))
        return errno == ENOENT ? @"empty" : nil;
    if (!S_ISREG(info.st_mode) || !gResident(&info) || info.st_uid != geteuid() || info.st_nlink != 1 ||
        info.st_size <= 0 || info.st_size > MaxIndex) return nil;
    return [NSString stringWithFormat:@"%lld:%llu:%lld:%lld:%ld:%lld:%ld",
        (long long)info.st_dev,(unsigned long long)info.st_ino,(long long)info.st_size,
        (long long)info.st_mtimespec.tv_sec,info.st_mtimespec.tv_nsec,
        (long long)info.st_ctimespec.tv_sec,info.st_ctimespec.tv_nsec];
}

// Star state is mutable. A file replacement, reimport or a different
// installed profile must not inherit the previous row's UI identity.
static NSString *geKey(RSGEmbedded *s, GalleryEntry row) {
    NSString *record = row[@"recordID"] ?: @"";
    if (![record isKindOfClass:NSString.class] || record.length > 64) return nil;
    NSData *data = [NSJSONSerialization dataWithJSONObject:@[s.path,@(s.parent.device),@(s.parent.inode),
        @(s.catalogID.device),@(s.catalogID.inode),
        row[@"path"],row[@"identity"],row[@"added"],row[@"kind"],row[@"size"],record] options:0 error:NULL];
    if (!data.length || data.length > MaxIndex) return nil;
    uint8_t digest[CC_SHA256_DIGEST_LENGTH], key[CC_SHA256_DIGEST_LENGTH*2];
    CC_SHA256(data.bytes,(CC_LONG)data.length,digest);
    const char hex[] = "0123456789abcdef";
    for (size_t i=0; i<sizeof(digest); ++i) {
        key[i*2] = hex[digest[i]>>4];
        key[i*2+1] = hex[digest[i]&15];
    }
    return [[NSString alloc] initWithBytes:key length:sizeof(key) encoding:NSASCIIStringEncoding];
}

static uint32_t geKind(GalleryEntry row) {
    return gVideo(row) ? 2 : [row[@"kind"] isEqual:@"GIF"] ? 1 : 0;
}

static int geList(RSGEmbedded *s, uint64_t epoch, void *context, GERowSink sink) {
    if (epoch != atomic_load(&s->epoch)) return GEChanged;
    NSString *stamp = geStamp(s);
    NSArray<GalleryEntry> *rows = stamp ? gLoad(s.folder.fileDescriptor) : nil;
    if (!rows) return GEUnavailable;
    NSMutableDictionary *items = [NSMutableDictionary dictionaryWithCapacity:rows.count];
    for (GalleryEntry row in rows) @autoreleasepool {
        if (epoch != atomic_load(&s->epoch)) return GEChanged;
        NSString *key = geKey(s,row);
        NSData *name = [[row[@"path"] lastPathComponent] dataUsingEncoding:NSUTF8StringEncoding];
        if (!key || items[key] || !name.length ||
            !sink(context,(const uint8_t *)key.UTF8String,name.bytes,name.length,geKind(row),
                  [row[@"added"] longLongValue],[row[@"size"] unsignedLongLongValue],[row[@"star"] boolValue]))
            return GEUnavailable;
        items[key] = row;
    }
    if (epoch != atomic_load(&s->epoch) || ![stamp isEqual:geStamp(s)]) return GEChanged;
    s.items = items;
    s.stamp = stamp;
    s.listed = epoch;
    return 0;
}

static NSDictionary<NSString *,GalleryEntry> *geSnapshot(RSGEmbedded *s, uint64_t epoch) {
    if (epoch != atomic_load(&s->epoch) || s.listed != epoch) return nil;
    if (![s.stamp isEqual:geStamp(s)]) {
        // A changed index invalidates all old lookups, even for unchanged
        // paths. Issue one refresh signal for this obsolete snapshot.
        s.items = nil;
        s.listed = 0;
        atomic_fetch_add(&s->revision,1);
        return nil;
    }
    return s.items;
}

static GalleryEntry geLookup(RSGEmbedded *s, uint64_t epoch, NSString *key) {
    return key ? geSnapshot(s,epoch)[key] : nil;
}

int rustshot_embedded_list(void *context, GERowSink sink) {
    if (NSThread.isMainThread) return GEWrongThread;
    @autoreleasepool {
        RSGEmbedded *s = geInstalled();
        if (!s || !context || !sink) return GEUnavailable;
        uint64_t epoch = atomic_load(&s->epoch);
        __block int code = GEUnavailable;
        dispatch_sync(s.queue,^{
            @autoreleasepool {
                @try { code = geList(s,epoch,context,sink); }
                @catch (NSException *e) { code = GEUnavailable; }
            }
        });
        return code;
    }
}

static NSData *gePNG(id pixels, size_t limit) {
    CGImageRef image = (__bridge CGImageRef)pixels;
    if (!image || CGImageGetWidth(image)>limit || CGImageGetHeight(image)>limit) return nil;
    NSMutableData *png = [NSMutableData data];
    CGImageDestinationRef dest = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)png,
        CFSTR("public.png"),1,NULL);
    if (!dest) return nil;
    CGImageDestinationAddImage(dest,image,NULL);
    BOOL ok = CGImageDestinationFinalize(dest);
    CFRelease(dest);
    return ok && png.length ? png : nil;
}

static NSString *geDecodeKey(const uint8_t *key) {
    return key ? [[NSString alloc] initWithBytes:key length:64 encoding:NSASCIIStringEncoding] : nil;
}

// Keep orientation, metadata limits and resident file checks identical
// to the full gallery. A cache hit cannot authorize a replaced file.
static uint64_t geDimensions(RSGEmbedded *s, NSString *key, uint64_t epoch) {
    __block GalleryEntry row = nil;
    dispatch_sync(s.queue,^{ row = geLookup(s,epoch,key); });
    if (!row || epoch != atomic_load(&s->epoch)) return 0;
    NSString *size = gPixelSize(row,nil,s.pixelSizes);
    NSArray<NSString *> *pair = [size componentsSeparatedByString:@"x"];
    if (pair.count != 2 || epoch != atomic_load(&s->epoch) || !gStillCurrent(row)) return 0;
    NSInteger width = pair.firstObject.integerValue, height = pair.lastObject.integerValue;
    if (width <= 0 || height <= 0 || width > 65536 || height > 65536) return 0;
    __block BOOL current = NO;
    dispatch_sync(s.queue,^{ current = [row isEqual:geLookup(s,epoch,key)]; });
    return current ? ((uint64_t)width << 32) | (uint64_t)height : 0;
}

uint64_t rustshot_embedded_dimensions(const uint8_t *bytes, uint64_t *observed) {
    if (NSThread.isMainThread || !observed) return 0;
    @autoreleasepool {
        RSGEmbedded *s = geInstalled();
        NSString *key = geDecodeKey(bytes);
        if (!s || !key) return 0;
        uint64_t epoch = atomic_load(&s->epoch);
        __block uint64_t size = 0;
        dispatch_sync(s.thumbnails,^{
            @autoreleasepool {
                @try { size = geDimensions(s,key,epoch); }
                @catch (NSException *error) { size = 0; }
            }
        });
        if (!size || epoch != atomic_load(&s->epoch)) return 0;
        *observed = epoch;
        return size;
    }
}

// Later videos can take seconds to measure. Check the matched originals
// together just before publication. Only file identity is needed here, not
// another ImageIO/AVFoundation pass. Keep I/O off the catalog writer queue.
static bool geCheckDimensionHits(RSGEmbedded *s, uint64_t epoch, const uint8_t *keys,
                                 size_t count, uint8_t *valid) {
    if (!s || !keys || !valid || !count || count > MaxEntries || epoch != atomic_load(&s->epoch))
        return false;
    __block NSDictionary<NSString *,GalleryEntry> *snapshot = nil;
    __block NSString *stamp = nil;
    dispatch_sync(s.queue,^{
        snapshot = geSnapshot(s,epoch);
        stamp = s.stamp;
    });
    if (!snapshot) return false;
    for (size_t i=0; i<count; ++i) @autoreleasepool {
        if (epoch != atomic_load(&s->epoch)) return false;
        NSString *key = geDecodeKey(keys + 64*i);
        GalleryEntry row = key ? snapshot[key] : nil;
        valid[i] = row && gStillCurrent(row) ? 1 : 0;
    }
    __block BOOL current = NO;
    dispatch_sync(s.queue,^{
        current = geSnapshot(s,epoch) && [stamp isEqual:s.stamp];
    });
    return current && epoch == atomic_load(&s->epoch);
}

bool rustshot_embedded_check_dimensions(uint64_t epoch, const uint8_t *keys, size_t count, uint8_t *valid) {
    if (NSThread.isMainThread) return false;
    @autoreleasepool {
        RSGEmbedded *s = geInstalled();
        if (!s) return false;
        @try { return geCheckDimensionHits(s,epoch,keys,count,valid); }
        @catch (NSException *error) { return false; }
    }
}

static NSData *geThumbnail(RSGEmbedded *s, NSString *key, uint64_t epoch) {
    __block GalleryEntry row = nil;
    dispatch_sync(s.queue,^{ row = geLookup(s,epoch,key); });
    if (!row || epoch != atomic_load(&s->epoch)) return nil;
    NSData *png = gePNG(gThumbnail(row),240);
    if (!png || png.length > 512*1024 || !gStillCurrent(row)) return nil;
    __block BOOL current = NO;
    dispatch_sync(s.queue,^{ current = [row isEqual:geLookup(s,epoch,key)]; });
    return current ? png : nil;
}

void rustshot_embedded_thumbnail(const uint8_t *bytes, void *context, GEDataSink sink) {
    if (NSThread.isMainThread || !context || !sink) return;
    @autoreleasepool {
        RSGEmbedded *s = geInstalled();
        NSString *key = geDecodeKey(bytes);
        if (!s || !key) return;
        uint64_t epoch = atomic_load(&s->epoch);
        // Only one image or AVAsset decoder per embedded page at a time.
        dispatch_sync(s.thumbnails,^{
            @autoreleasepool {
                @try {
                    NSData *png = geThumbnail(s,key,epoch);
                    if (png && epoch == atomic_load(&s->epoch)) sink(context,png.bytes,png.length);
                } @catch (NSException *error) {}
            }
        });
    }
}

@interface GERequest : NSObject
@property(nonatomic) uint64_t epoch, revision, command, size;
@property(nonatomic) int64_t added;
@property(nonatomic) uint32_t action, kind;
@property(nonatomic) BOOL starred;
@property(nonatomic) int64_t pasteboard;
@property(nonatomic,copy) NSString *key, *type;
@property(nonatomic,copy) GalleryEntry row;
@property(nonatomic,strong) NSData *bytes;
@property(nonatomic,strong) NSFileHandle *file;
@property(nonatomic,strong) AVURLAsset *asset;
@property(nonatomic,strong) id lease;
@property(nonatomic,copy) NSData *batch;
@property(nonatomic,copy) NSString *stamp;
@property(nonatomic,copy) NSArray<GalleryEntry> *chosen;
@property(nonatomic,copy) NSArray<NSData *> *images;
@property(nonatomic,copy) NSArray<NSURL *> *urls;
@end
@implementation GERequest
@end

static BOOL geSupported(uint32_t kind, uint32_t action) {
    if (kind > 2) return NO;
    return action == GOpen || action == GCopy || action == GEStar ||
        (kind == 2 && (action == GConvert || action == GSaveMovie)) ||
        (!kind && (action == GPin || action == GEdit));
}

static GERequest *geSingleRequest(RSGEmbedded *s, const GEBatchItem *item, uint32_t action) {
    if (!item || !geSupported(item->kind,action) || item->starred > 1 ||
        !item->size || item->size > INT64_MAX) return nil;
    GERequest *request = [GERequest new];
    request.key = geDecodeKey(item->key);
    if (!request.key) return nil;
    request.command = atomic_load(&s->command);
    request.epoch = atomic_load(&s->epoch);
    request.revision = atomic_load(&s->revision);
    request.kind = item->kind;
    request.size = item->size;
    request.added = item->added;
    request.starred = item->starred;
    request.action = action;
    return request;
}

static BOOL geOwnsCommand(RSGEmbedded *s, GERequest *request) {
    return request.epoch == atomic_load(&s->epoch) && request.command == atomic_load(&s->command);
}

static BOOL geCurrentRequest(RSGEmbedded *s, GERequest *request) {
    return geOwnsCommand(s,request) && request.revision == atomic_load(&s->revision);
}

static BOOL geStarAction(uint32_t action) {
    return action == GEStar || action == GESetStar || action == GEClearStar;
}

static GERequest *geBatchRequest(RSGEmbedded *s, const GEBatchItem *items, size_t count, uint32_t action) {
    if (!items || !count || count > MaxGroup) return nil;
    switch (action) {
        case GESetStar: case GEClearStar: case GReveal: case GPdf: case GExport: break;
        case GAdjust: if (count != 1) return nil; break;
        case GInspect: if (count > 2) return nil; break;
        case GStitch: case GMakeGIF: if (count < 2) return nil; break;
        case GPin: if (count > MaxPins) return nil; break;
        default: return nil;
    }
    GERequest *request = [GERequest new];
    request.command = atomic_load(&s->command);
    request.epoch = atomic_load(&s->epoch);
    request.revision = atomic_load(&s->revision);
    request.action = action;
    request.batch = [NSData dataWithBytes:items length:count*sizeof(*items)];
    return request;
}

// Immutable request state only. This also guards the last Finder handoff:
// Finder consumes live paths, unlike tools receiving detached image bytes.
static BOOL geBatchCurrent(RSGEmbedded *s, GERequest *request) {
    GMayPublish current = ^BOOL{ return geCurrentRequest(s,request); };
    return current() && [request.stamp isEqual:geStamp(s)] &&
        gAllCurrentWhile(request.chosen,current) && [request.stamp isEqual:geStamp(s)] && current();
}

static void geCatalogChanged(RSGEmbedded *s) {
    s.listed = 0;
    s.items = nil;
    atomic_fetch_add(&s->revision,1);
}

// Catalog queue. Resolve every opaque reference against a single live index.
// Selection order is independent of catalog sort order and filename order.
static int gePrepareBatch(RSGEmbedded *s, GERequest *request) {
    if (!geCurrentRequest(s,request)) return GEChanged;
    NSDictionary *snapshot = geSnapshot(s,request.epoch);
    if (!snapshot) return GEChanged;
    size_t count = request.batch.length / sizeof(GEBatchItem);
    if (!count || count > MaxGroup || count*sizeof(GEBatchItem) != request.batch.length) return GESelection;
    NSMutableSet *keys = [NSMutableSet setWithCapacity:count];
    NSMutableArray<GalleryEntry> *chosen = [NSMutableArray arrayWithCapacity:count];
    for (size_t i=0; i<count; ++i) {
        GEBatchItem item;
        [request.batch getBytes:&item range:NSMakeRange(i*sizeof(item),sizeof(item))];
        NSString *key = geDecodeKey(item.key);
        GalleryEntry row = key ? snapshot[key] : nil;
        if (!row || geKind(row) != item.kind || [row[@"star"] boolValue] != item.starred ||
            [row[@"size"] unsignedLongLongValue] != item.size || [row[@"added"] longLongValue] != item.added)
            return GEChanged;
        if ([keys containsObject:key]) return GESelection;
        [keys addObject:key];
        [chosen addObject:row];
    }
    request.stamp = s.stamp;
    request.chosen = chosen;
    uint32_t action = request.action;
    if (geStarAction(action)) {
        if (!geBatchCurrent(s,request)) return GEChanged;
        // The native transaction toggles a uniform group. Change only rows
        // needing the requested value, but still guard the entire selection,
        // including the unchanged rows, at the one atomic publication point.
        NSMutableArray *changed = [NSMutableArray array];
        for (GalleryEntry row in chosen)
            if ([row[@"star"] boolValue] != (action == GESetStar)) [changed addObject:row];
        if (!changed.count) return 0;
        NSUInteger skipped = 0;
        NSArray *result = gUpdateGuarded(s.folder.fileDescriptor,GStar,nil,changed,nil,&skipped,(RSGFileID){0},
                                         ^BOOL{ return geBatchCurrent(s,request); });
        if (!result) return GEStarFailed;
        geCatalogChanged(s);
        return 0;
    }
    if (action == GReveal) {
        if (!geBatchCurrent(s,request)) return GEChanged;
        request.urls = gRevealURLs(chosen);
        return request.urls.count == count ? 0 : GEFailed;
    }
    if (!gAllowsImages(chosen,action)) return GEImageLimit;
    NSArray *images = gSnapshotsWhile(chosen,action,^BOOL{ return geCurrentRequest(s,request); });
    if (!geBatchCurrent(s,request)) return GEChanged;
    if (images.count != count) return GEImageRead;
    request.images = images;
    return 0;
}

// GIF previews are deliberately still. Preserve the original animation on
// copy and never hand animated content to a static editor or pin.
static NSData *geFirstFrame(NSData *bytes) {
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)bytes,NULL);
    if (!src) return nil;
    NSDictionary *options = @{
        (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways:@YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform:@YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize:@2048
    };
    id image = CFBridgingRelease(CGImageSourceCreateThumbnailAtIndex(src,0,(__bridge CFDictionaryRef)options));
    CFRelease(src);
    return gePNG(image,2048);
}

// Catalog queue. All filesystem work, including the movie file URL and
// playback asset, finishes before the main-queue presentation block.
static int gePrepare(RSGEmbedded *s, GERequest *request) {
    if (request.batch) return gePrepareBatch(s,request);
    if (!geCurrentRequest(s,request)) return GEChanged;
    GalleryEntry row = geLookup(s,request.epoch,request.key);
    if (!row || geKind(row) != request.kind || [row[@"star"] boolValue] != request.starred ||
        [row[@"size"] unsignedLongLongValue] != request.size ||
        [row[@"added"] longLongValue] != request.added) return GEChanged;
    uint32_t action = request.action;
    if (!geSupported(request.kind,action)) return GEUnsupported;
    request.row = row;
    request.stamp = s.stamp;
    if (action == GEStar) {
        if (!gStillCurrent(row)) return GEChanged;
        NSUInteger skipped = 0;
        // Validate again after the temporary index has been flushed, at
        // the publication boundary. Cancellation cannot undo a committed star.
        NSArray *rows = gUpdateGuarded(s.folder.fileDescriptor,GStar,nil,@[row],nil,&skipped,(RSGFileID){0},^BOOL{
            return [row isEqual:geLookup(s,request.epoch,request.key)] && gStillCurrent(row) &&
                   geCurrentRequest(s,request);
        });
        if (!rows) return GEStarFailed;
        geCatalogChanged(s);
        return 0;
    }
    if (request.kind == 2) {
        if (action == GConvert && request.size > 512ULL*1024*1024) return GEVideoLimit;
        request.file = rsgHoldMovie(row);
        if (!request.file || !geCurrentRequest(s,request)) return GEChanged;
        if (action == GOpen || action == GSaveMovie || action == GConvert) {
            // Each invocation owns a fresh loader and budget. For conversion
            // the 512 MiB input cap also bounds playback's loader to 4 GiB.
            id lease = nil;
            request.asset = rsgPlaybackAsset(row,request.file,&lease);
            request.lease = lease;
            if (!request.asset || !lease) return GEFailed;
        }
        if (!rsgHeldMovieCurrent(row,request.file)) return GEChanged;
    } else {
        if (request.size > MaxImage) return GEImageLimit;
        int fd = gCurrent(row);
        if (fd < 0) return GEChanged;
        @try {
            if (!geCurrentRequest(s,request)) return GEChanged;
            NSData *bytes = gRead(fd,request.size);
            if (!geCurrentRequest(s,request)) return GEChanged;
            NSString *type = gRaster(bytes,request.kind == 1,NO);
            if (!type || bytes.length != [row[@"size"] unsignedLongLongValue]) return GEFailed;
            request.bytes = request.kind == 1 && action == GOpen ? geFirstFrame(bytes) : bytes;
            request.type = type;
            if (!request.bytes || ![gIdentity(fd) isEqual:row[@"identity"]]) return GEChanged;
        } @finally { close(fd); }
    }
    if (![row isEqual:geLookup(s,request.epoch,request.key)] || !gStillCurrent(row) ||
        !geCurrentRequest(s,request)) return GEChanged;
    return 0;
}

// As for batches, verify the original index and file again after the main
// queue wait. Never let an old click inherit a newer revision or movie URL.
static BOOL geSingleCurrent(RSGEmbedded *s, GERequest *request) {
    if (!geCurrentRequest(s,request) || !request.row || ![request.stamp isEqual:geStamp(s)]) return NO;
    BOOL matches = request.kind == 2 ? rsgHeldMovieCurrent(request.row,request.file) : gStillCurrent(request.row);
    return matches && [request.stamp isEqual:geStamp(s)] && geCurrentRequest(s,request);
}

static int geDeliver(RSGEmbedded *s, GERequest *request, NSPasteboard *board) {
    if (!geSingleCurrent(s,request)) return GEChanged;
    NSData *bytes = request.bytes;
    switch (request.action) {
        case GConvert:
            return rsgOpenHeldGIF(request.row,request.asset,request.lease) ? 0 : GEFailed;
        case GSaveMovie:
            return rsgOpenHeldMovie(request.row,request.file,request.asset,request.lease,YES) ? 0 : GEFailed;
        case GOpen: {
            if (request.file)
                return rsgOpenHeldMovie(request.row,request.file,request.asset,request.lease,NO) ? 0 : GEFailed;
            RSGImage one = {bytes.bytes,bytes.length};
            return rustshot_gallery_image_action(GInspect,&one,1,NULL) ? GEFailed : 0;
        }
        case GCopy: {
            // Unlike in-memory images, copied movie URLs still address a live
            // file. Check the held descriptor against its name at publication.
            GalleryCopyResult code = request.file
                ? rsgCopyMovie(board, request.row, request.file, request.pasteboard)
                : rsgCopyData(board,bytes,request.type,request.pasteboard);
            return code == GCopyDone ? 0 : code == GCopyChanged ? GEClipboard : GEFailed;
        }
        case GPin: return rustshot_macos_pin_image(bytes.bytes,bytes.length) ? GEFailed : 0;
        case GEdit: return rustshot_macos_edit_image(bytes.bytes,bytes.length) ? GEFailed : 0;
        default: return GEUnsupported;
    }
}

static int geDeliverBatch(RSGEmbedded *s, GERequest *request) {
    // The main queue may have been delayed after the worker finished. Recheck
    // metadata at the handoff just as the native gallery does, never reread
    // image contents or re-resolve a new selection for an old click.
    if (!geBatchCurrent(s,request)) return GEChanged;
    if (request.action == GReveal) {
        if (request.urls.count != request.chosen.count) return GEChanged;
        [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:request.urls];
        return 0;
    }
    return gOpenImages(request.chosen,request.images,request.action) ? 0 : GEFailed;
}

static int geEnqueue(RSGEmbedded *s, GERequest *request) {
    if (s.active || gallery.acting || gallery.pending) return GEBusy;
    uint32_t action = request.action;
    s.active = YES;
    s.result = -1;
    dispatch_async(s.queue,^{
        @autoreleasepool {
            int code = GEChanged;
            @try { code = gePrepare(s,request); }
            @catch (NSException *e) { code = GEFailed; }
            dispatch_async(dispatch_get_main_queue(),^{
                if (!geOwnsCommand(s,request)) return;
                int result = code;
                @try {
                    if (!code && geStarAction(action)) {
                        if (gallery.window.visible) [gallery update:GReload urls:nil];
                    } else if (!code) {
                        if (!geCurrentRequest(s,request)) result = GEChanged;
                        else if (request.batch) result = geDeliverBatch(s,request);
                        else result = geDeliver(s,request,action == GCopy ? NSPasteboard.generalPasteboard : nil);
                    }
                } @catch (NSException *e) { result = GEFailed; }
                if (geOwnsCommand(s,request)) {
                    s.result = result;
                    s.active = NO;
                }
            });
        }
    });
    return 0;
}

int rustshot_embedded_perform(const GEBatchItem *item, uint32_t action) {
    if (!NSThread.isMainThread) return GEWrongThread;
    @autoreleasepool {
        RSGEmbedded *s = geInstalled();
        if (!s || !gallery || !NSApp) return GEUnavailable;
        if (!item || !geSupported(item->kind,action)) return GEUnsupported;
        if (s.active || gallery.acting || gallery.pending) return GEBusy;
        GERequest *request = geSingleRequest(s,item,action);
        if (!request) return GEChanged;
        int64_t version = -1;
        if (action == GCopy && rustshot_macos_clipboard_version(&version)) return GEFailed;
        request.pasteboard = version;
        return geEnqueue(s,request);
    }
}

int rustshot_embedded_batch(const GEBatchItem *items, size_t count, uint32_t action) {
    if (!NSThread.isMainThread) return GEWrongThread;
    @autoreleasepool {
        @try {
            RSGEmbedded *s = geInstalled();
            if (!s || !gallery || !NSApp) return GEUnavailable;
            GERequest *request = geBatchRequest(s,items,count,action);
            return request ? geEnqueue(s,request) : GESelection;
        } @catch (NSException *error) { return GEFailed; }
    }
}

uint64_t rustshot_embedded_revision(void) {
    RSGEmbedded *s = geInstalled();
    return s ? atomic_load(&s->revision) : 0;
}

int rustshot_embedded_result(void) {
    if (!NSThread.isMainThread) return -1;
    RSGEmbedded *s = geInstalled();
    if (!s) return -1;
    int result = s.result;
    s.result = -1;
    return result;
}

// One window can abandon its own command while a second window is still
// using the shared catalog, thumbnails and dimension measurements.
static void geCancelCommand(RSGEmbedded *s) {
    atomic_fetch_add(&s->command,1);
    s.active = NO;
    s.result = -1;
}

void rustshot_embedded_cancel_command(void) {
    if (!NSThread.isMainThread) return;
    RSGEmbedded *s = geInstalled();
    if (s) geCancelCommand(s);
}

static void geCancel(RSGEmbedded *s) {
    atomic_fetch_add(&s->epoch,1);
    atomic_fetch_add(&s->revision,1);
    geCancelCommand(s);
    dispatch_async(s.queue,^{
        if (s.listed != atomic_load(&s->epoch)) {
            s.items = nil;
            s.stamp = nil;
            s.listed = 0;
        }
    });
}

void rustshot_embedded_cancel(void) {
    if (!NSThread.isMainThread) return;
    RSGEmbedded *s = geInstalled();
    if (s) geCancel(s);
}

// An isolated command slot. No installed gallery, files, pasteboard or UI.
bool rustshot_embedded_window_fixture(void) {
    @autoreleasepool {
        RSGEmbedded *s = [RSGEmbedded new];
        atomic_init(&s->epoch,13);
        atomic_init(&s->revision,7);
        atomic_init(&s->command,1);
        s.listed = 13;
        s.active = YES;
        s.result = GEChanged;
        GEBatchItem item = {0};
        memset(item.key,'a',sizeof(item.key));
        item.size = 512;
        GERequest *first = geSingleRequest(s,&item,GCopy);
        GERequest *batch = geBatchRequest(s,&item,1,GReveal);
        if (!geCurrentRequest(s,first) || !geCurrentRequest(s,batch)) return false;
        geCancelCommand(s);
        GERequest *next = geSingleRequest(s,&item,GOpen);
        return !s.active && s.result == -1 && atomic_load(&s->revision) == 7 &&
            s.listed == atomic_load(&s->epoch) && !geOwnsCommand(s,first) &&
            !geOwnsCommand(s,batch) && geCurrentRequest(s,next);
    }
}
