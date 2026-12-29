// One verified local video at a time. Only the final, exclusive rename commits
// an export. Preview and export never open source media by its pathname.
#import "macos_gallery_gif.h"
#import "macos_local_file.h"
#import <ImageIO/ImageIO.h>
#import <CoreVideo/CoreVideo.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <QuartzCore/QuartzCore.h>
#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

enum { GIFClock = 60000, GIFMaxBytes = 64*1024*1024 };
typedef struct { uint32_t frames, step, side; } RSGifPlan;
extern RSGifPlan rustshot_gallery_gif_plan(uint64_t, uint64_t, uint64_t, uint32_t, uint32_t, uint32_t, uint32_t);
typedef struct { int64_t start, end; uint32_t fps, side; } RSGifRange;
typedef void (^RSGifProgress)(uint32_t, uint32_t);
typedef NS_ENUM(int, RSGifCode) {
    GifOK, GifSource, GifLimit, GifDecode, GifWrite, GifExists, GifCancel, GifChanged, GifTimeout,
    GifDestinationChanged, GifFrameSize, GifFrameChanged, GifClipboardChanged, GifActionFailed
};
typedef NS_ENUM(NSInteger, RSGFrameAction) { RSGSavePNG, RSGCopyPNG, RSGPinPNG, RSGEditPNG };

static NSString *gifText(NSString *zh, NSString *en) {
    return [NSLocale.preferredLanguages.firstObject hasPrefix:@"zh"] ? zh : en;
}

static NSString *gifMessage(RSGifCode code) {
    switch (code) {
        case GifSource: return gifText(@"请选择本机 MP4、MOV 或 M4V，最大 512 MiB、6 小时。",
            @"Choose a local MP4, MOV or M4V up to 512 MiB and 6 hours.");
        case GifLimit: return gifText(@"请缩短片段或降低帧率、最长边。上限 30 秒、300 帧、总计 6400 万像素。",
            @"Shorten the clip or reduce FPS or size. Use up to 30 s, 300 frames and 64 MP total.");
        case GifDecode: return gifText(@"无法解码所选画面。请尝试其他时间或文件。", @"Could not decode the selected frame. Try a different time or file.");
        case GifWrite: return gifText(@"无法导出。请检查本地文件夹权限，输出最大 64 MiB。",
            @"Could not export. Check folder permissions and the 64 MiB output limit.");
        case GifExists: return gifText(@"文件已存在，请换一个文件名。", @"File exists. Choose another name.");
        case GifCancel: return gifText(@"已取消，未写入目标文件。", @"Cancelled. No destination file was written.");
        case GifChanged: return gifText(@"源文件已变化，请重新添加到图库。", @"Source changed. Add it to the gallery again.");
        case GifTimeout: return gifText(@"解码或导出超时，请重试。", @"Decoding or export timed out. Please retry.");
        case GifFrameSize: return gifText(@"无法按原始尺寸解码此帧。",@"Cannot decode this frame at its original dimensions.");
        case GifFrameChanged: return gifText(@"当前帧已变化，请重新定位。",@"The frame changed. Seek again.");
        case GifClipboardChanged: return gifText(@"剪贴板已变化，已取消复制。",@"Clipboard changed. Copy cancelled.");
        case GifActionFailed: return gifText(@"操作未完成，请检查可用空间或关闭其他工具。",
            @"Action unavailable. Check available space or close other tools.");
        case GifDestinationChanged: return gifText(@"保存位置已变化，请检查原文件夹后重试。",
            @"The destination changed. Check the original folder before retrying.");
        default: return @"";
    }
}

static int64_t gifTicks(CMTime time) {
    if (!CMTIME_IS_NUMERIC(time) || time.epoch != 0) return -1;
    // Re-seeking the marked frame must never precede its actual PTS. Use
    // the same ceiling for preview, range limits and decoded export frames.
    CMTime converted = CMTimeConvertScale(time,GIFClock,kCMTimeRoundingMethod_RoundTowardPositiveInfinity);
    return CMTIME_IS_NUMERIC(converted) ? converted.value : -1;
}

static BOOL gifIncludes(RSGifRange range, int64_t shown) {
    return shown >= range.start && shown < range.end;
}

@interface RSGifMovie : NSObject
@property(nonatomic,strong) NSDictionary *entry;
@property(nonatomic,strong) id lease;
@property(nonatomic,strong) AVURLAsset *asset;
@property(nonatomic,strong) AVAssetTrack *video;
@property(nonatomic) int64_t first, duration;
@property(nonatomic) uint32_t width, height;
@end
@implementation RSGifMovie
- (void)dealloc { [_asset.resourceLoader setDelegate:nil queue:NULL]; }
@end

@interface RSGifJob : NSObject
@property(atomic) BOOL cancelled;
@property(nonatomic) BOOL published;
@property(nonatomic) struct stat outputIdentity;
@property(nonatomic) BOOL committing;
@property(nonatomic) BOOL diagnostic;
@property(nonatomic) NSTimeInterval deadline;
- (void)cancel;
@end
@implementation RSGifJob
- (instancetype)init {
    if ((self = [super init])) _deadline = NSProcessInfo.processInfo.systemUptime + 180;
    return self;
}
- (void)cancel {
    @synchronized (self) { if (!_committing) self.cancelled = YES; }
}
@end

static RSGifCode gifProceed(RSGifJob *job) {
    if (job.cancelled) return GifCancel;
    return NSProcessInfo.processInfo.systemUptime < job.deadline ? GifOK : GifTimeout;
}

// All media operations are called only on worker queues. Keep individual
// waits bounded, and retire pending requests on cancellation.
static RSGifCode gifWait(dispatch_semaphore_t signal, RSGifJob *job) {
    for (int i=0; i<200; ++i) {
        RSGifCode code = gifProceed(job);
        if (code) return code;
        if (!dispatch_semaphore_wait(signal,dispatch_time(DISPATCH_TIME_NOW,50*NSEC_PER_MSEC)))
            return gifProceed(job);
    }
    return GifTimeout;
}

static RSGifCode gifLoad(RSGifMovie *movie, NSDictionary *entry, RSGifJob *job) {
    id lease = nil;
    AVURLAsset *asset = rsgVideoAsset(entry,&lease);
    if (!asset) return GifSource;
    movie.lease = lease;
    movie.asset = asset;
    movie.entry = entry;
    NSArray *keys = @[@"duration",@"tracks",@"hasProtectedContent"];
    dispatch_semaphore_t ready = dispatch_semaphore_create(0);
    [asset loadValuesAsynchronouslyForKeys:keys completionHandler:^{ dispatch_semaphore_signal(ready); }];
    RSGifCode code = gifWait(ready,job);
    if (code) { [asset cancelLoading]; return code; }
    for (NSString *key in keys)
        if ([asset statusOfValueForKey:key error:NULL] != AVKeyValueStatusLoaded) return GifSource;
    NSArray<AVAssetTrack *> *tracks = [asset tracksWithMediaType:AVMediaTypeVideo];
    if (tracks.count != 1 || asset.hasProtectedContent) return GifSource;
    AVAssetTrack *track = tracks.firstObject;
    movie.video = track;
    int64_t duration = MIN(gifTicks(asset.duration),gifTicks(CMTimeRangeGetEnd(track.timeRange)));
    if (duration <= 0 || duration > 6LL*3600*GIFClock) return GifSource;
    movie.first = MAX(0,gifTicks(track.timeRange.start));
    if (movie.first >= duration) return GifSource;
    CGSize native = track.naturalSize;
    if (!(native.width > 0 && native.height > 0 && native.width <= 8192 && native.height <= 8192 &&
          native.width*native.height <= 32000000)) return GifSource;
    CGRect bounds = CGRectApplyAffineTransform((CGRect){CGPointZero,native},track.preferredTransform);
    double w = round(bounds.size.width), h = round(bounds.size.height);
    if (!(w >= 1 && h >= 1 && w <= 8192 && h <= 8192 && w*h <= 32000000)) return GifSource;
    movie.duration = duration;
    movie.width = (uint32_t)w;
    movie.height = (uint32_t)h;
    return rsgVideoCurrent(entry) ? GifOK : GifChanged;
}

static RSGifPlan gifPlan(RSGifMovie *movie, RSGifRange range) {
    if (range.start < movie.first) return (RSGifPlan){0};
    return rustshot_gallery_gif_plan(movie.duration,range.start,range.end,range.fps,range.side,
                                     movie.width,movie.height);
}

// Resolve the sample on the track's own clock before asking ImageGenerator
// for its pixels. A 60 kHz mark may be only 1/90000 s past a sample boundary.
// Preview and export each cache a bounded window of compressed timestamps.
@interface RSGifFrames : NSObject
@property(nonatomic,strong) RSGifMovie *movie;
@property(nonatomic,strong) AVAssetImageGenerator *generator;
@property(nonatomic,copy) NSArray<NSValue *> *times;
@property(nonatomic) int64_t from, until;
@end
@implementation RSGifFrames
@end

static RSGifFrames *gifGenerator(RSGifMovie *movie, uint32_t side) {
    AVAssetImageGenerator *g = [AVAssetImageGenerator assetImageGeneratorWithAsset:movie.asset];
    g.appliesPreferredTrackTransform = YES;
    if (side) g.maximumSize = CGSizeMake(side,side); // zero requests source pixels
    g.requestedTimeToleranceBefore = kCMTimeZero;
    g.requestedTimeToleranceAfter = kCMTimeZero;
    RSGifFrames *frames = [RSGifFrames new];
    frames.movie = movie;
    frames.generator = g;
    return frames;
}

static RSGifCode gifReadTimes(RSGifFrames *frames, int64_t tick, RSGifJob *job) {
    RSGifMovie *movie = frames.movie;
    NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 10;
    if (tick < movie.first || tick >= movie.duration) return GifDecode;
    int64_t from = MAX(0,tick-GIFClock), until = MIN(movie.duration,tick+5*GIFClock);
    int64_t through = MIN(movie.duration,until+GIFClock);
    AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:movie.asset error:NULL];
    AVAssetReaderTrackOutput *track = [AVAssetReaderTrackOutput
        assetReaderTrackOutputWithTrack:movie.video outputSettings:nil];
    track.alwaysCopiesSampleData = NO;
    if (![reader canAddOutput:track]) return GifDecode;
    [reader addOutput:track];
    reader.timeRange = CMTimeRangeMake(CMTimeMake(from,GIFClock),CMTimeMake(through-from,GIFClock));
    if (![reader startReading]) {
        if (job.diagnostic) fprintf(stderr,"GIF fixture reader start error=%ld\n",(long)reader.error.code);
        return GifDecode;
    }
    NSMutableArray<NSValue *> *times = [NSMutableArray array];
    NSUInteger packets = 0;
    @try {
        for (;;) {
            RSGifCode code = gifProceed(job);
            if (code) return code;
            if (NSProcessInfo.processInfo.systemUptime >= deadline) return GifTimeout;
            CMSampleBufferRef sample = [track copyNextSampleBuffer];
            if (!sample) break;
            @try {
                CMItemCount count = CMSampleBufferGetNumSamples(sample);
                if (++packets > 8192 || count < 0 || (NSUInteger)count > 8192-times.count) return GifLimit;
                for (CMItemIndex n=0; n<count; ++n) {
                    CMSampleTimingInfo timing;
                    if (CMSampleBufferGetSampleTimingInfo(sample,n,&timing)) return GifDecode;
                    CMTime pts = timing.presentationTimeStamp;
                    int64_t shown = gifTicks(pts);
                    if (shown >= 0 && shown < movie.duration)
                        [times addObject:[NSValue valueWithCMTime:pts]];
                }
            } @finally { CFRelease(sample); }
        }
        if (reader.status != AVAssetReaderStatusCompleted || !times.count) {
            if (job.diagnostic) fprintf(stderr,"GIF fixture reader status=%ld error=%ld samples=%zu\n",
                (long)reader.status,(long)reader.error.code,(size_t)times.count);
            return GifDecode;
        }
    } @finally {
        if (reader.status == AVAssetReaderStatusReading) [reader cancelReading];
    }
    // Compressed B-frames arrive in decode order.
    [times sortUsingComparator:^NSComparisonResult(NSValue *a,NSValue *b) {
        return (NSComparisonResult)CMTimeCompare(a.CMTimeValue,b.CMTimeValue);
    }];
    frames.times = times;
    frames.from = tick;
    frames.until = until;
    return GifOK;
}

static NSUInteger gifAfter(NSArray<NSValue *> *times, int64_t tick) {
    NSUInteger lo = 0, hi = times.count;
    while (lo < hi) {
        NSUInteger mid = lo + (hi-lo)/2;
        if (gifTicks(times[mid].CMTimeValue) <= tick) lo = mid+1;
        else hi = mid;
    }
    return lo;
}

// Read the bounded preview cache only after its worker has completed. Never
// guess an adjacent frame from nominal FPS or jump to a preroll keyframe.
static int64_t gifAdjacent(RSGifFrames *frames, int64_t shown, BOOL next) {
    NSArray<NSValue *> *times = frames.times;
    if (shown < 0 || !times.count) return -1;
    NSUInteger lo = gifAfter(times,shown);
    if (!lo || gifTicks(times[lo-1].CMTimeValue) != shown) return -1;
    if (!next) {
        lo = gifAfter(times,shown-1);
        if (!lo) return -1;
        --lo;
    }
    if (lo >= times.count) return -1;
    int64_t tick = gifTicks(times[lo].CMTimeValue);
    if (tick < MAX(frames.movie.first,frames.from-GIFClock) ||
        tick >= MIN(frames.movie.duration,frames.until+GIFClock)) return -1;
    return tick;
}

static RSGifCode gifFrame(RSGifFrames *frames, int64_t tick, RSGifJob *job,
                          id *pixels, int64_t *displayTime) {
    if (tick < frames.from || tick >= frames.until) {
        RSGifCode loaded = gifReadTimes(frames,tick,job);
        if (loaded) return loaded;
    }
    NSArray<NSValue *> *times = frames.times;
    NSUInteger lo = gifAfter(times,tick);
    if (!lo) return GifDecode;
    int64_t start = gifTicks(times[lo-1].CMTimeValue);
    int64_t end = lo < times.count ? gifTicks(times[lo].CMTimeValue) : frames.movie.duration;
    if (end <= start) return GifDecode;
    // Stay strictly inside this sample, away from timescale conversions at
    // its leading edge. Report the sample PTS, never this interior seek time.
    int64_t seek = start + MIN((end-start)/2,GIFClock/100);
    AVAssetImageGenerator *generator = frames.generator;
    dispatch_semaphore_t ready = dispatch_semaphore_create(0);
    __block id result = nil;
    __block int64_t shown = -1;
    [generator generateCGImagesAsynchronouslyForTimes:@[[NSValue valueWithCMTime:CMTimeMake(seek,GIFClock)]]
        completionHandler:^(CMTime asked, CGImageRef frame, CMTime actual, AVAssetImageGeneratorResult status, NSError *error) {
            if (frame && status == AVAssetImageGeneratorSucceeded) {
                result = CFBridgingRelease(CGImageRetain(frame));
                shown = gifTicks(actual);
            }
            dispatch_semaphore_signal(ready);
        }];
    RSGifCode code = gifWait(ready,job);
    if (code) { [generator cancelAllCGImageGeneration]; return code; }
    if (job.diagnostic) fprintf(stderr,
        "GIF fixture requested=%lld sample=[%lld,%lld) seek=%lld actual=%lld\n",
        (long long)tick,(long long)start,(long long)end,(long long)seek,(long long)shown);
    if (!result || shown < start || shown >= end) return GifDecode;
    *pixels = result;
    *displayTime = start;
    return GifOK;
}

typedef struct {
    int fd;
    size_t bytes;
    void *job;
    RSGifCode error;
    void *memory;
} RSGifSink;

static size_t gifWriteBytes(void *context, const void *bytes, size_t length) {
    RSGifSink *sink = context;
    if (sink->error) return 0;
    sink->error = gifProceed((__bridge RSGifJob *)sink->job);
    if (!sink->error && length > GIFMaxBytes-sink->bytes) sink->error = GifWrite;
    if (sink->error) return 0;
    if (sink->memory) {
        [(__bridge NSMutableData *)sink->memory appendBytes:bytes length:length];
        sink->bytes += length;
        return length;
    }
    size_t done = 0;
    while (done < length) {
        ssize_t n = write(sink->fd,(const uint8_t *)bytes+done,length-done);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) { sink->error = GifWrite; break; }
        done += n;
    }
    sink->bytes += done;
    return done;
}

// AVFoundation may hand back a decoder-native color space and row layout.
// Give the GIF palette encoder an owned, opaque, fixed-size sRGB image.
static CGImageRef gifRaster(CGImageRef frame, size_t w, size_t h) {
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return NULL;
    CGContextRef ctx = CGBitmapContextCreate(NULL,w,h,8,w*4,space,
        kCGImageAlphaNoneSkipLast|kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(space);
    if (!ctx) return NULL;
    CGContextSetInterpolationQuality(ctx,kCGInterpolationHigh);
    CGContextDrawImage(ctx,CGRectMake(0,0,w,h),frame);
    CGImageRef raster = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    return raster;
}

static RSGifCode gifEncode(RSGifMovie *movie, RSGifRange range, RSGifPlan plan, int fd,
                           RSGifJob *job, RSGifProgress progress) {
    RSGifSink sink = {fd,0,(__bridge void *)job,GifOK,NULL};
    CGDataConsumerCallbacks callbacks = {gifWriteBytes,NULL};
    CGDataConsumerRef consumer = CGDataConsumerCreate(&sink,&callbacks);
    if (!consumer) return GifWrite;
    CGImageDestinationRef dest = CGImageDestinationCreateWithDataConsumer(consumer,
        CFSTR("com.compuserve.gif"),plan.frames,NULL);
    CGDataConsumerRelease(consumer);
    if (!dest) return GifWrite;
    @try {
        NSDictionary *loop = @{(__bridge NSString *)kCGImagePropertyGIFDictionary:
            @{(__bridge NSString *)kCGImagePropertyGIFLoopCount:@0}};
        CGImageDestinationSetProperties(dest,(__bridge CFDictionaryRef)loop);
        RSGifFrames *gen = gifGenerator(movie,plan.side);
        double scale = MIN(1.,(double)plan.side/MAX(movie.width,movie.height));
        size_t width = MAX(1,llround(movie.width*scale)), height = MAX(1,llround(movie.height*scale));
        if (width*height*plan.frames > 64000000) return GifLimit;
        for (uint32_t i=0; i<plan.frames; ++i) {
            @autoreleasepool {
                RSGifCode status = gifProceed(job);
                if (status) return status;
                int64_t a = (int64_t)i*plan.step;
                int64_t b = MIN(a+plan.step,range.end-range.start);
                id pixels = nil;
                int64_t shown = 0;
                status = gifFrame(gen,range.start+a,job,&pixels,&shown);
                if (status) return status;
                if (!gifIncludes(range,shown)) return GifDecode;
                CGImageRef frame = (__bridge CGImageRef)pixels;
                size_t w = CGImageGetWidth(frame), h = CGImageGetHeight(frame);
                if (!w || !h || w > plan.side || h > plan.side || w*h*plan.frames > 64000000) return GifLimit;
                // Round cumulative times, not each 1/15 s delay independently.
                long long cs = MAX(2,(b+300)/600-(a+300)/600);
                NSDictionary *delay = @{(__bridge NSString *)kCGImagePropertyGIFDictionary:
                    @{(__bridge NSString *)kCGImagePropertyGIFDelayTime:@(cs/100.0)}};
                CGImageRef raster = gifRaster(frame,width,height);
                if (!raster) return GifWrite;
                @try { CGImageDestinationAddImage(dest,raster,(__bridge CFDictionaryRef)delay); }
                @finally { CGImageRelease(raster); }
                if (sink.error) return sink.error;
                if (progress) progress(i+1,plan.frames);
            }
        }
        RSGifCode code = gifProceed(job);
        if (code) return code;
        BOOL ok = CGImageDestinationFinalize(dest);
        if (sink.error) return sink.error;
        return ok && sink.bytes ? GifOK : GifWrite;
    } @finally { CFRelease(dest); }
}

static BOOL gifVerifiedData(NSData *data, uint32_t frames, RSGifMovie *still) {
    if (!data.length || data.length > GIFMaxBytes) return NO;
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data,NULL);
    if (!src) return NO;
    @try {
        if (CGImageSourceGetStatus(src) != kCGImageStatusComplete || CGImageSourceGetCount(src) != frames ||
            !CGImageSourceGetType(src) ||
            !CFEqual(CGImageSourceGetType(src),still ? CFSTR("public.png") : CFSTR("com.compuserve.gif")))
            return NO;
        if (!still) return YES;
        NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src,0,NULL));
        return [props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedLongLongValue] == still.width &&
               [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedLongLongValue] == still.height;
    } @finally { CFRelease(src); }
}

static BOOL gifVerified(int fd, uint32_t frames, RSGifMovie *still) {
    struct stat s;
    if (fstat(fd,&s) || s.st_size <= 0 || s.st_size > GIFMaxBytes) return NO;
    NSMutableData *data = [NSMutableData dataWithLength:(NSUInteger)s.st_size];
    if (pread(fd,data.mutableBytes,data.length,0) != s.st_size) return NO;
    return gifVerifiedData(data,frames,still);
}

static BOOL gifSamePath(NSString *path, struct stat expected) {
    BOOL directory = S_ISDIR(expected.st_mode);
    int current = gLocal(path,directory);
    if (current < 0) return NO;
    struct stat s;
    BOOL same = !fstat(current,&s) && s.st_dev == expected.st_dev && s.st_ino == expected.st_ino;
    close(current);
    return same && (directory || (s.st_nlink == 1 && s.st_size == expected.st_size &&
        s.st_mtimespec.tv_sec == expected.st_mtimespec.tv_sec &&
        s.st_mtimespec.tv_nsec == expected.st_mtimespec.tv_nsec));
}

static BOOL gifPublishedCurrent(RSGifJob *job, NSURL *target) {
    return job.published && gifSamePath(target.path,job.outputIdentity);
}

static RSGifCode gifPublish(RSGifMovie *movie, NSURL *url, RSGifJob *job, NSString *extension,
                            RSGifCode (^encode)(int)) {
    if (!url.isFileURL || (url.host.length && ![url.host.lowercaseString isEqual:@"localhost"]) ||
        url.user || url.password || url.port || url.query || url.fragment ||
        !gPathOK(url.path) || ![url.pathExtension.lowercaseString isEqual:extension])
        return GifWrite;
    RSGifCode pending = gifProceed(job);
    if (pending) return pending;
    if (!rsgVideoCurrent(movie.entry)) return GifChanged;
    NSString *parent = url.URLByDeletingLastPathComponent.path;
    int dir = gLocal(parent,YES);
    if (dir < 0) return GifWrite;
    NSString *name = url.lastPathComponent;
    NSString *temp = [@".eaclip-gif-" stringByAppendingString:NSUUID.UUID.UUIDString];
    int fd = -1;
    BOOL staged = NO;
    struct stat original, s;
    @try {
        if (fstat(dir,&original)) return GifWrite;
        if (!fstatat(dir,name.fileSystemRepresentation,&s,AT_SYMLINK_NOFOLLOW)) return GifExists;
        if (errno != ENOENT) return GifWrite;
        fd = openat(dir,temp.fileSystemRepresentation,O_RDWR|O_NOFOLLOW|O_CLOEXEC|O_CREAT|O_EXCL,0600);
        if (fd < 0 || fstat(fd,&s)) return GifWrite;
        staged = YES;
        RSGifCode code = encode(fd);
        if (code) return code;
        if (fsync(fd)) return GifWrite;
        if (!rsgVideoCurrent(movie.entry)) return GifChanged;
        // The directory descriptor is still valid if the folder was moved.
        // Refuse to publish there once the requested pathname has changed.
        if (!gifSamePath(parent,original)) return GifDestinationChanged;
        struct stat sealed, current;
        if (fstat(fd,&sealed) || fstatat(dir,temp.fileSystemRepresentation,&current,AT_SYMLINK_NOFOLLOW) ||
            current.st_dev != sealed.st_dev || current.st_ino != sealed.st_ino || current.st_nlink != 1)
            return GifWrite;
        int failed = close(fd);
        fd = -1;
        if (failed) return GifWrite;
        // The last cancellation check claims publication. Never hold the lock
        // during disk I/O: the cancel action is on the AppKit main thread.
        @synchronized(job) {
            code = gifProceed(job);
            if (code) return code;
            job.committing = YES;
        }
        if (renameatx_np(dir,temp.fileSystemRepresentation,dir,name.fileSystemRepresentation,RENAME_EXCL))
            return errno == EEXIST ? GifExists : GifWrite;
        staged = NO;
        if (!gifSamePath(url.path,sealed)) return GifDestinationChanged;
        job.outputIdentity = sealed;
        job.published = YES;
        return GifOK;
    } @finally {
        if (fd >= 0) close(fd);
        struct stat remaining;
        if (staged && !fstatat(dir,temp.fileSystemRepresentation,&remaining,AT_SYMLINK_NOFOLLOW) &&
            remaining.st_dev == s.st_dev && remaining.st_ino == s.st_ino)
            unlinkat(dir,temp.fileSystemRepresentation,0);
        close(dir);
    }
}

static RSGifCode gifExport(RSGifMovie *movie, RSGifRange range, NSURL *url, RSGifJob *job,
                           RSGifProgress progress) {
    RSGifPlan plan = gifPlan(movie,range);
    if (!plan.frames) return GifLimit;
    return gifPublish(movie,url,job,@"gif",^RSGifCode(int fd) {
        RSGifCode code = gifEncode(movie,range,plan,fd,job,progress);
        if (code) return code;
        return gifVerified(fd,plan.frames,nil) ? GifOK : GifWrite;
    });
}

// Only a settled preview PTS is eligible. A slider position between two
// frames, or a changed source at the old path, is not an exportable snapshot.
static RSGifCode frameCurrent(RSGifMovie *movie, int64_t stamp, RSGifJob *job) {
    RSGifCode code = gifProceed(job);
    if (code) return code;
    if (!movie || stamp < movie.first || stamp >= movie.duration) return GifFrameChanged;
    if (!movie.width || !movie.height || movie.width > 8192 || movie.height > 8192 ||
        (uint64_t)movie.width*movie.height > 32000000) return GifFrameSize;
    return rsgVideoCurrent(movie.entry) ? GifOK : GifChanged;
}

static RSGifCode frameEncode(RSGifMovie *movie, int64_t stamp, RSGifJob *job,
                             int fd, NSMutableData *memory) {
    RSGifCode code = frameCurrent(movie,stamp,job);
    if (code) return code;
    @autoreleasepool {
        // Decode a single transformed, full-resolution source frame. Do not
        // scale up the preview or apply any of the GIF export settings.
        RSGifFrames *frames = gifGenerator(movie,0);
        __attribute__((objc_precise_lifetime)) id pixels = nil;
        int64_t displayed = -1;
        code = gifFrame(frames,stamp,job,&pixels,&displayed);
        if (code) return code;
        if (displayed != stamp) return GifFrameChanged;
        CGImageRef frame = (__bridge CGImageRef)pixels;
        if (!frame || CGImageGetWidth(frame) != movie.width || CGImageGetHeight(frame) != movie.height ||
            !CGImageGetBytesPerRow(frame) || CGImageGetBytesPerRow(frame) > 256*1024*1024/movie.height)
            return GifFrameSize;
        code = frameCurrent(movie,stamp,job);
        if (code) return code;
        RSGifSink sink = {fd,0,(__bridge void *)job,GifOK,(__bridge void *)memory};
        CGDataConsumerCallbacks callbacks = {gifWriteBytes,NULL};
        CGDataConsumerRef consumer = CGDataConsumerCreate(&sink,&callbacks);
        if (!consumer) return GifWrite;
        CGImageDestinationRef dest = CGImageDestinationCreateWithDataConsumer(
            consumer,CFSTR("public.png"),1,NULL);
        CGDataConsumerRelease(consumer);
        if (!dest) return GifWrite;
        BOOL ok = NO;
        @try {
            CGImageDestinationAddImage(dest,frame,NULL);
            ok = CGImageDestinationFinalize(dest);
        } @finally { CFRelease(dest); }
        if (sink.error) return sink.error;
        if (!ok || !sink.bytes) return GifWrite;
    }
    code = frameCurrent(movie,stamp,job);
    if (code) return code;
    BOOL valid = memory ? gifVerifiedData(memory,1,movie) : gifVerified(fd,1,movie);
    return valid ? GifOK : GifWrite;
}

static RSGifCode frameSave(RSGifMovie *movie, int64_t stamp, NSURL *url, RSGifJob *job) {
    return gifPublish(movie,url,job,@"png",^RSGifCode(int fd) {
        return frameEncode(movie,stamp,job,fd,nil);
    });
}

// A delayed clipboard copy has its own generation guard, independent of the
// panel's job identity. The synthetic test supplies a private pasteboard.
static RSGifCode frameDeliver(RSGifMovie *movie, int64_t stamp, int64_t shown, RSGifJob *job,
                              NSData *png, RSGFrameAction action, NSPasteboard *board, int64_t version) {
    if (stamp != shown) return GifFrameChanged;
    RSGifCode code = frameCurrent(movie,stamp,job);
    if (code) return code;
    if (!png.length || png.length > GIFMaxBytes) return GifWrite;
    switch (action) {
        case RSGCopyPNG: {
            GalleryCopyResult result = rsgCopyData(board,png,NSPasteboardTypePNG,version);
            if (result == GCopyChanged) return GifClipboardChanged;
            return result == GCopyDone ? GifOK : GifActionFailed;
        }
        case RSGPinPNG:
            return rustshot_macos_pin_image(png.bytes,png.length) ? GifActionFailed : GifOK;
        case RSGEditPNG:
            return rustshot_macos_edit_image(png.bytes,png.length) ? GifActionFailed : GifOK;
        default: return GifActionFailed;
    }
}

// Main-thread preview. At most one seek is outstanding. A drag overwrites
// the pending time, never the timestamp of the frame currently on screen.
@interface RSGifSession : NSObject <NSWindowDelegate, NSOpenSavePanelDelegate>
@property(nonatomic,strong) NSWindow *window;
@property(nonatomic,strong) RSGifMovie *movie;
@property(nonatomic,strong) RSGifJob *loading, *reading, *writing;
@property(nonatomic,strong) RSGifFrames *preview;
@property(nonatomic,strong) NSImageView *image;
@property(nonatomic,strong) NSSlider *timeline;
@property(nonatomic,strong) NSTextField *position, *timeLabel, *rangeLabel, *status;
@property(nonatomic,strong) NSButton *play, *save, *cancel, *back, *forward;
@property(nonatomic,copy) NSArray<NSButton *> *frameButtons;
@property(nonatomic,strong) NSPopUpButton *fps, *side;
@property(nonatomic,strong) NSProgressIndicator *progress;
@property(nonatomic,strong) NSTimer *timer;
@property(nonatomic,strong) NSSavePanel *panel;
@property(nonatomic) int64_t shown, wanted, start, end;
@property(nonatomic) BOOL closeWhenDone, savingFrame;
- (void)seek:(int64_t)tick;
- (void)open:(NSDictionary *)entry;
@end

static RSGifSession *gifSession;

static NSString *gifTime(int64_t tick) {
    int64_t ms = (tick+30)/60;
    return [NSString stringWithFormat:@"%02lld:%02lld.%03lld",ms/60000,ms/1000%60,ms%1000];
}

@implementation RSGifSession
- (NSButton *)button:(NSString *)title frame:(NSRect)frame action:(SEL)action {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = frame;
    [_window.contentView addSubview:button];
    return button;
}
- (NSTextField *)label:(NSString *)title frame:(NSRect)frame {
    NSTextField *label = [NSTextField labelWithString:title];
    label.frame = frame;
    label.lineBreakMode = NSLineBreakByTruncatingTail;
    [_window.contentView addSubview:label];
    return label;
}
- (NSPopUpButton *)picker:(NSArray<NSString *> *)options frame:(NSRect)frame {
    NSPopUpButton *box = [[NSPopUpButton alloc] initWithFrame:frame pullsDown:NO];
    [box addItemsWithTitles:options];
    [box selectItemAtIndex:1];
    box.target = self;
    box.action = @selector(settings:);
    [_window.contentView addSubview:box];
    return box;
}
- (RSGifRange)range {
    return (RSGifRange){_start,_end,_fps.titleOfSelectedItem.intValue,_side.titleOfSelectedItem.intValue};
}
- (void)controls {
    BOOL enabled = _movie && !_panel && !_writing;
    for (NSView *item in _window.contentView.subviews) {
        if ([item isKindOfClass:NSButton.class] || item == _timeline || item == _position)
            ((NSControl *)item).enabled = enabled;
    }
    BOOL settled = enabled && _shown >= 0 && !_reading && !_timer;
    _back.enabled = settled && gifAdjacent(_preview,_shown,NO) >= 0;
    _forward.enabled = settled && gifAdjacent(_preview,_shown,YES) >= 0;
    _save.enabled = settled && gifPlan(_movie,self.range).frames;
    for (NSButton *button in _frameButtons) button.enabled = settled;
    _cancel.enabled = !_panel && !_writing.cancelled;
    _cancel.title = _writing ? gifText(@"取消导出",@"Cancel Export") : gifText(@"关闭",@"Close");
    _play.title = _timer ? gifText(@"暂停",@"Pause") : gifText(@"播放",@"Play");
}
- (void)settings:(id)sender {
    if (!_movie || _writing) return;
    _rangeLabel.stringValue = [NSString stringWithFormat:@"%@ – %@",gifTime(_start),gifTime(_end)];
    RSGifPlan plan = gifPlan(_movie,self.range);
    _status.stringValue = plan.frames ? [NSString stringWithFormat:
        gifText(@"所选 %.3f 秒 · %u 帧 · GIF 不含声音和终点画面", @"%.3f s selected · %u frames · Silent GIF, end frame excluded"),
        (double)(_end-_start)/GIFClock,plan.frames] :
        gifText(@"当前帧可单独导出。GIF 请缩短片段或降低帧率和尺寸。",
                @"Frame actions are available separately. For GIF, shorten the clip or reduce FPS or size.");
    [self controls];
}
- (void)pause {
    [_timer invalidate];
    _timer = nil;
    [self controls];
}
- (void)seek:(int64_t)tick {
    if (!_movie || _writing || _panel) return;
    _wanted = MAX(_movie.first,MIN(tick,_movie.duration-1));
    _timeline.doubleValue = (double)_wanted/GIFClock;
    if (_reading) return;
    int64_t requested = _wanted;
    RSGifFrames *preview = _preview;
    RSGifJob *job = [RSGifJob new];
    _reading = job;
    [self controls];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            id pixels = nil;
            int64_t shown = -1;
            RSGifCode code = GifDecode;
            @try {
                code = rsgVideoCurrent(preview.movie.entry) ?
                    gifFrame(preview,requested,job,&pixels,&shown) : GifChanged;
                if (!code && !rsgVideoCurrent(preview.movie.entry)) code = GifChanged;
            } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                if (gifSession != self || self.reading != job) return;
                self.reading = nil;
                if (requested != self.wanted) { [self seek:self.wanted]; return; }
                if (code || !pixels || shown >= self.movie.duration) {
                    self.shown = -1;
                    self.image.image = nil;
                    [self pause];
                    self.status.stringValue = gifMessage(code ?: GifDecode);
                    return;
                }
                self.image.image = [[NSImage alloc] initWithCGImage:(__bridge CGImageRef)pixels size:NSZeroSize];
                self.shown = shown;
                self.timeLabel.stringValue = [NSString stringWithFormat:@"%@ / %@",gifTime(shown),gifTime(self.movie.duration)];
                [self controls];
            });
        }
    });
}
- (void)togglePlay:(id)sender {
    if (_timer) { [self pause]; [self seek:_shown]; return; }
    int64_t initial = _wanted >= _movie.duration-1 ? _movie.first : _wanted;
    NSTimeInterval began = NSProcessInfo.processInfo.systemUptime;
    __weak RSGifSession *weak = self;
    _timer = [NSTimer scheduledTimerWithTimeInterval:.1 repeats:YES block:^(NSTimer *timer) {
        RSGifSession *view = weak;
        if (!view || view.timer != timer) { [timer invalidate]; return; }
        if (view.reading) return;
        int64_t tick = initial + llround((NSProcessInfo.processInfo.systemUptime-began)*GIFClock);
        if (tick >= view.movie.duration) [view pause];
        [view seek:tick];
    }];
    [self controls];
}
- (void)scrub:(NSSlider *)sender { [self pause]; [self seek:llround(sender.doubleValue*GIFClock)]; }
- (void)step:(NSButton *)sender {
    if (_reading || _timer || _writing || _panel) return;
    int64_t tick = gifAdjacent(_preview,_shown,sender == _forward);
    if (tick >= 0) [self seek:tick];
}
- (void)jump:(id)sender {
    NSScanner *scanner = [NSScanner scannerWithString:_position.stringValue];
    double seconds = 0;
    if (![scanner scanDouble:&seconds] || !scanner.isAtEnd || !isfinite(seconds) ||
        seconds < 0 || seconds > (double)_movie.duration/GIFClock) {
        _status.stringValue = gifText(@"请输入片长以内的秒数。",@"Enter seconds within the movie.");
        return;
    }
    [self pause];
    [self seek:llround(seconds*GIFClock)];
}
- (void)mark:(NSButton *)sender {
    if (_shown < 0) return;
    [self pause];
    if (_reading) [self seek:_shown];
    if (sender.tag == 0) { _start = _movie.first; _end = _movie.duration; }
    else if (sender.tag == 1 && _shown < _end) _start = _shown;
    else if (sender.tag == 2 && _shown > _start) _end = _shown;
    else {
        _status.stringValue = gifText(@"终点必须晚于起点。",@"The end must follow the start.");
        return;
    }
    [self settings:nil];
}
- (BOOL)panel:(id)sender validateURL:(NSURL *)url error:(NSError **)error {
    NSString *extension = _savingFrame ? @"png" : @"gif";
    if (url.isFileURL && [url.pathExtension.lowercaseString isEqual:extension] && gPathOK(url.path)) {
        int dir = gLocal(url.URLByDeletingLastPathComponent.path,YES);
        if (dir >= 0) {
            struct stat info;
            BOOL unused = fstatat(dir,url.lastPathComponent.fileSystemRepresentation,&info,AT_SYMLINK_NOFOLLOW)
                && errno == ENOENT;
            close(dir);
            if (unused) return YES;
        }
    }
    if (error) *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteFileExistsError
        userInfo:@{NSLocalizedDescriptionKey:gifText(@"请选择本机文件夹中的新文件名。",@"Choose a new filename in a local folder.")}];
    return NO;
}
- (void)finishOutput:(RSGifJob *)job code:(RSGifCode)status target:(NSURL *)target message:(NSString *)message {
    if (gifSession != self || _writing != job) return;
    if (!status && target) {
        if (!gifPublishedCurrent(job,target)) status = GifDestinationChanged;
        else {
            struct stat s = job.outputIdentity;
            rustshot_gallery_saved_if_current(target,(uint64_t)s.st_dev,(uint64_t)s.st_ino);
            message = [NSString stringWithFormat:gifText(@"已保存到 %@",@"Saved to %@"),target.path];
        }
    }
    _writing = nil;
    _progress.doubleValue = status ? 0 : 1;
    [self controls];
    if (_closeWhenDone) { [_window close]; return; }
    _status.stringValue = status ? gifMessage(status) : message;
    _status.toolTip = _status.stringValue;
}
- (void)outputFrame:(RSGFrameAction)action stamp:(int64_t)stamp target:(NSURL *)target {
    if (_panel || _writing || _reading || _timer || !_movie || stamp < 0 || stamp != _shown) return;
    int64_t version = -1;
    if (action == RSGCopyPNG && rustshot_macos_clipboard_version(&version)) {
        _status.stringValue = gifText(@"剪贴板不可用。",@"Clipboard unavailable.");
        return;
    }
    RSGifMovie *movie = _movie;
    RSGifJob *job = [RSGifJob new];
    _writing = job;
    _progress.doubleValue = 0;
    _status.stringValue = gifText(@"正在提取原尺寸画面…",@"Extracting full-size frame…");
    [self controls];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            NSMutableData *png = nil;
            RSGifCode code = GifDecode;
            @try {
                if (action == RSGSavePNG) code = frameSave(movie,stamp,target,job);
                else {
                    png = [NSMutableData data];
                    code = frameEncode(movie,stamp,job,-1,png);
                }
            } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                if (gifSession != self || self.writing != job || self.movie != movie) return;
                RSGifCode status = code;
                NSString *message = nil;
                if (!status && action != RSGSavePNG) {
                    if (self.closeWhenDone || job.cancelled) status = GifCancel;
                    else {
                        @try {
                            NSPasteboard *board = action == RSGCopyPNG ? NSPasteboard.generalPasteboard : nil;
                            status = frameDeliver(movie,stamp,self.shown,job,png,action,board,version);
                            NSString *verb = action == RSGCopyPNG ? gifText(@"已复制",@"Copied") :
                                action == RSGPinPNG ? gifText(@"正在创建贴图",@"Pinning") :
                                    gifText(@"正在打开标注",@"Opening editor");
                            message = [NSString stringWithFormat:@"%@ · %u × %u · %@",
                                gifTime(stamp),movie.width,movie.height,verb];
                        } @catch (NSException *error) { status = GifActionFailed; }
                    }
                }
                [self finishOutput:job code:status target:target message:message];
            });
        }
    });
}
- (void)exportTo:(NSURL *)target range:(RSGifRange)range {
    RSGifJob *job = [RSGifJob new];
    _writing = job;
    _progress.doubleValue = 0;
    _status.stringValue = gifText(@"正在转换…",@"Converting…");
    [self controls];
    RSGifMovie *movie = _movie;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            RSGifCode code = GifWrite;
            @try {
                code = gifExport(movie,range,target,job,^(uint32_t done, uint32_t total) {
                    dispatch_async(dispatch_get_main_queue(), ^{
                        if (self.writing != job || job.cancelled) return;
                        self.progress.doubleValue = .95*done/total;
                        self.status.stringValue = [NSString stringWithFormat:
                            gifText(@"正在转换 · %u / %u 帧",@"Converting · %u / %u frames"),done,total];
                    });
                });
            } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                [self finishOutput:job code:code target:target message:nil];
            });
        }
    });
}
- (void)chooseOutput:(BOOL)frame {
    if (_panel || _writing || !_movie || _reading || _timer || _shown < 0) return;
    int64_t stamp = _shown;
    RSGifRange range = self.range;
    if (!frame && !gifPlan(_movie,range).frames) { [self settings:nil]; return; }
    NSSavePanel *panel = [NSSavePanel savePanel];
    _savingFrame = frame;
    _panel = panel;
    panel.allowedContentTypes = @[frame ? UTTypePNG : UTTypeGIF];
    panel.canCreateDirectories = YES;
    panel.delegate = self;
    NSString *stem = [[_movie.entry[@"path"] lastPathComponent] stringByDeletingPathExtension];
    panel.nameFieldStringValue = frame ?
        [stem stringByAppendingFormat:@"-%lldms.png",(long long)((stamp+30)/60)] :
        [stem stringByAppendingString:@"-clip.gif"];
    [self controls];
    [panel beginSheetModalForWindow:_window completionHandler:^(NSModalResponse result) {
        if (gifSession != self || self.panel != panel) return;
        NSURL *target = panel.URL;
        panel.delegate = nil;
        self.panel = nil;
        self.savingFrame = NO;
        [self controls];
        if (result != NSModalResponseOK || !target.isFileURL) return;
        if (frame) [self outputFrame:RSGSavePNG stamp:stamp target:target];
        else [self exportTo:target range:range];
    }];
}
- (void)saveClip:(id)sender { [self chooseOutput:NO]; }
- (void)useFrame:(NSButton *)sender {
    if (sender.tag == RSGSavePNG) [self chooseOutput:YES];
    else [self outputFrame:sender.tag stamp:_shown target:nil];
}
- (void)cancel:(id)sender {
    if (!_writing) { [_window performClose:nil]; return; }
    [_writing cancel];
    if (_writing.cancelled) _status.stringValue = gifText(@"正在取消…",@"Cancelling…");
    [self controls];
}
- (BOOL)windowShouldClose:(NSWindow *)sender {
    if (_panel) return NO;
    if (!_writing) return YES;
    _closeWhenDone = YES;
    [self cancel:nil];
    return NO;
}
- (void)windowWillClose:(NSNotification *)notification {
    [_timer invalidate];
    [_loading cancel];
    [_reading cancel];
    [_writing cancel];
    if (gifSession == self) gifSession = nil;
}
- (void)open:(NSDictionary *)entry {
    _window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,720,624)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable
        backing:NSBackingStoreBuffered defer:NO];
    _window.title = [NSString stringWithFormat:@"%@ · %@",gifText(@"截帧 / GIF",@"Frame / GIF"),
        [entry[@"path"] lastPathComponent]];
    _window.releasedWhenClosed = NO;
    _window.restorable = NO;
    _window.delegate = self;
    _image = [[NSImageView alloc] initWithFrame:NSMakeRect(20,268,680,338)];
    _image.imageScaling = NSImageScaleProportionallyUpOrDown;
    _image.wantsLayer = YES;
    _image.layer.backgroundColor = NSColor.blackColor.CGColor;
    [_window.contentView addSubview:_image];
    _timeline = [NSSlider sliderWithValue:0 minValue:0 maxValue:1 target:self action:@selector(scrub:)];
    _timeline.continuous = YES;
    _timeline.frame = NSMakeRect(19,235,682,25);
    [_window.contentView addSubview:_timeline];
    _play = [self button:@"" frame:NSMakeRect(14,196,82,32) action:@selector(togglePlay:)];
    _back = [self button:gifText(@"上一帧",@"Prev") frame:NSMakeRect(94,196,86,32) action:@selector(step:)];
    _forward = [self button:gifText(@"下一帧",@"Next") frame:NSMakeRect(178,196,82,32) action:@selector(step:)];
    _back.toolTip = _forward.toolTip = gifText(@"暂停后按相邻画面的实际时间定位。",
        @"Pause to step by the presentation times of adjacent frames.");
    _position = [[NSTextField alloc] initWithFrame:NSMakeRect(269,201,86,23)];
    _position.placeholderString = gifText(@"秒数",@"Seconds");
    _position.target = self;
    _position.action = @selector(jump:);
    [_window.contentView addSubview:_position];
    [self button:gifText(@"定位",@"Go") frame:NSMakeRect(358,196,65,32) action:@selector(jump:)];
    _timeLabel = [self label:@"" frame:NSMakeRect(430,201,270,21)];
    _timeLabel.alignment = NSTextAlignmentRight;
    [self button:gifText(@"画面设为起点",@"Set Frame as Start") frame:NSMakeRect(14,156,158,32) action:@selector(mark:)].tag = 1;
    [self button:gifText(@"画面设为终点",@"Set Frame as End") frame:NSMakeRect(172,156,158,32) action:@selector(mark:)].tag = 2;
    [self button:gifText(@"整段",@"Full Movie") frame:NSMakeRect(330,156,112,32) action:@selector(mark:)];
    _rangeLabel = [self label:@"" frame:NSMakeRect(445,161,255,21)];
    _rangeLabel.alignment = NSTextAlignmentRight;
    [self label:gifText(@"帧率",@"FPS") frame:NSMakeRect(20,122,48,22)];
    _fps = [self picker:@[@"5",@"10",@"15"] frame:NSMakeRect(64,118,85,28)];
    [self label:gifText(@"最长边",@"Max side") frame:NSMakeRect(166,122,68,22)];
    _side = [self picker:@[@"320",@"640",@"960",@"1280"] frame:NSMakeRect(230,118,95,28)];
    [self label:gifText(@"像素    ·    终点帧不包含在 GIF 内",@"px    ·    The end frame is excluded") frame:NSMakeRect(332,122,367,22)];
    _progress = [[NSProgressIndicator alloc] initWithFrame:NSMakeRect(20,90,680,12)];
    _progress.indeterminate = NO;
    _progress.maxValue = 1;
    [_window.contentView addSubview:_progress];
    _status = [self label:gifText(@"正在加载本地视频…",@"Loading local video…") frame:NSMakeRect(20,57,680,22)];
    _frameButtons = @[
        [self button:gifText(@"另存帧 PNG…",@"Save PNG…") frame:NSMakeRect(14,12,116,32) action:@selector(useFrame:)],
        [self button:gifText(@"复制帧",@"Copy Frame") frame:NSMakeRect(130,12,110,32) action:@selector(useFrame:)],
        [self button:gifText(@"贴图",@"Pin") frame:NSMakeRect(240,12,68,32) action:@selector(useFrame:)],
        [self button:gifText(@"标注…",@"Annotate…") frame:NSMakeRect(308,12,108,32) action:@selector(useFrame:)]
    ];
    for (NSUInteger i=0; i<_frameButtons.count; ++i) {
        _frameButtons[i].tag = i;
        _frameButtons[i].toolTip = gifText(@"暂停后使用当前帧的原始尺寸，不受 GIF 设置影响。",
            @"Pause to use the current frame at full size. GIF settings do not affect it.");
    }
    _cancel = [self button:@"" frame:NSMakeRect(428,12,126,32) action:@selector(cancel:)];
    _save = [self button:gifText(@"另存 GIF…",@"Save GIF As…") frame:NSMakeRect(554,12,150,32) action:@selector(saveClip:)];
    _shown = -1;
    [self controls];
    [_window center];
    [_window makeKeyAndOrderFront:nil];
    RSGifJob *job = [RSGifJob new];
    _loading = job;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            RSGifMovie *movie = [RSGifMovie new];
            RSGifCode code = GifSource;
            @try { code = gifLoad(movie,entry,job); } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                if (gifSession != self) return;
                self.loading = nil;
                if (code) { self.status.stringValue = gifMessage(code); return; }
                self.movie = movie;
                self.start = movie.first;
                self.end = movie.duration;
                self.timeline.minValue = (double)movie.first/GIFClock;
                self.timeline.maxValue = (double)movie.duration/GIFClock;
                self.preview = gifGenerator(movie,680);
                [self settings:nil];
                [self seek:movie.first];
            });
        }
    });
}
@end

BOOL rsgOpenGIF(NSDictionary *entry) {
    if (!NSThread.isMainThread || !entry) return NO;
    if (gifSession) {
        [gifSession.window makeKeyAndOrderFront:nil];
        // Gallery entries include catalog fields (e.g. star and import date)
        // which a transient clipboard preview deliberately does not retain.
        NSDictionary *shown = gifSession.movie.entry;
        return [shown[@"path"] isEqual:entry[@"path"]] && [shown[@"identity"] isEqual:entry[@"identity"]];
    }
    @try {
        gifSession = [RSGifSession new];
        [gifSession open:entry];
        return YES;
    } @catch (NSException *error) { gifSession = nil; return NO; }
}

BOOL rsgGIFBusy(void) { return gifSession.panel != nil || gifSession.writing != nil; }

// With a 90 kHz source, the first green frame begins at 12001 + 1/3 GIF
// ticks. Rounding it down re-selects red. All later frames are 200 ms apart.
static CMTime gifFixtureTime(int frame) {
    return CMTimeMake(frame ? frame*18000+2 : 0,90000);
}

// No window, screen permission, user media, pasteboard or live catalog.
static BOOL gifFixture(NSURL *url, BOOL portrait) {
    AVAssetWriter *writer = [[AVAssetWriter alloc] initWithURL:url fileType:AVFileTypeMPEG4 error:NULL];
    NSDictionary *settings = @{AVVideoCodecKey:AVVideoCodecTypeH264, AVVideoWidthKey:@160,
        AVVideoHeightKey:@96, AVVideoCompressionPropertiesKey:@{AVVideoAllowFrameReorderingKey:@NO},
        AVVideoColorPropertiesKey:@{AVVideoColorPrimariesKey:AVVideoColorPrimaries_ITU_R_709_2,
            AVVideoTransferFunctionKey:AVVideoTransferFunction_ITU_R_709_2,
            AVVideoYCbCrMatrixKey:AVVideoYCbCrMatrix_ITU_R_709_2}};
    writer.movieTimeScale = 90000;
    AVAssetWriterInput *input = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo
                                                               outputSettings:settings];
    input.mediaTimeScale = 90000;
    if (portrait) input.transform = CGAffineTransformMake(0,1,-1,0,96,0);
    AVAssetWriterInputPixelBufferAdaptor *adaptor =
        [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:input
                                                                      sourcePixelBufferAttributes:nil];
    if (![writer canAddInput:input]) return NO;
    [writer addInput:input];
    if (![writer startWriting]) return NO;
    [writer startSessionAtSourceTime:kCMTimeZero];
    const uint32_t colors[] = {0xffff0000,0xff00ff00,0xff0000ff,0xffffff00,0xffff00ff,0xff00ffff};
    for (int i=0; i<6; ++i) {
        CVPixelBufferRef buffer = NULL;
        if (CVPixelBufferCreate(NULL,160,96,kCVPixelFormatType_32BGRA,NULL,&buffer) != kCVReturnSuccess) {
            [writer cancelWriting];
            return NO;
        }
        BOOL ok = CVPixelBufferLockBaseAddress(buffer,0) == kCVReturnSuccess;
        if (ok) {
            uint8_t *base = CVPixelBufferGetBaseAddress(buffer);
            for (size_t y=0; y<96; ++y) {
                uint32_t *row = (uint32_t *)(base+y*CVPixelBufferGetBytesPerRow(buffer));
                for (size_t x=0; x<160; ++x) row[x] = colors[i];
            }
            CVPixelBufferUnlockBaseAddress(buffer,0);
            for (int wait=0; wait<200 && !input.readyForMoreMediaData; ++wait) usleep(10000);
            ok = input.readyForMoreMediaData && [adaptor appendPixelBuffer:buffer withPresentationTime:gifFixtureTime(i)];
        }
        CVPixelBufferRelease(buffer);
        if (!ok) { [writer cancelWriting]; return NO; }
    }
    [writer endSessionAtSourceTime:gifFixtureTime(6)];
    [input markAsFinished];
    dispatch_semaphore_t signal = dispatch_semaphore_create(0);
    [writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(signal); }];
    if (dispatch_semaphore_wait(signal,dispatch_time(DISPATCH_TIME_NOW,20*NSEC_PER_SEC))) {
        [writer cancelWriting];
        return NO;
    }
    return writer.status == AVAssetWriterStatusCompleted;
}

// Inspect a source pixel without minifying an indexed GIF into a single
// filtered pixel. Check the center and opposite quadrants independently.
static int gifCheckPixels(CGImageRef frame, size_t index, BOOL preview) {
    static const uint8_t expected[][3] = {{0,255,0},{0,0,255},{255,255,0}};
    size_t w = CGImageGetWidth(frame), h = CGImageGetHeight(frame);
    for (size_t point=1; point<=3; ++point) {
        CGImageRef sample = CGImageCreateWithImageInRect(frame,CGRectMake(w*point/4,h*point/4,1,1));
        if (!sample) return 80+(int)index;
        uint8_t rgba[4] = {0};
        CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef ctx = CGBitmapContextCreate(rgba,1,1,8,4,rgb,
            kCGImageAlphaPremultipliedLast|kCGBitmapByteOrder32Big);
        CGColorSpaceRelease(rgb);
        if (ctx) {
            CGContextSetBlendMode(ctx,kCGBlendModeCopy);
            CGContextDrawImage(ctx,CGRectMake(0,0,1,1),sample);
            CGContextRelease(ctx);
        }
        CGImageRelease(sample);
        if (!ctx) return 83+(int)index;
        int failure = rgba[3] < 240 ? 90+(int)index : 0;
        for (int j=0; j<3 && !failure; ++j)
            if (abs((int)rgba[j]-(int)expected[index][j]) > 48) failure = 100+10*j+(int)index;
        if (failure) {
            fprintf(stderr,"GIF fixture %s frame %zu point %zu: %zux%zu rgba=%u,%u,%u,%u expected=%u,%u,%u,255\n",
                preview ? "preview" : "output",index,point,w,h,rgba[0],rgba[1],rgba[2],rgba[3],
                expected[index][0],expected[index][1],expected[index][2]);
            return failure+(preview ? 100 : 0);
        }
    }
    return 0;
}

static int gifSampleColors(NSData *bytes) {
    if (!bytes.length) return 50;
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)bytes,NULL);
    if (!source) return 51;
    @try {
        if (CGImageSourceGetCount(source) != 3) return 52;
        for (size_t i=0; i<3; ++i) {
            NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source,i,NULL));
            NSDictionary *gif = props[(__bridge NSString *)kCGImagePropertyGIFDictionary];
            double delay = [gif[(__bridge NSString *)kCGImagePropertyGIFDelayTime] doubleValue];
            if (!isfinite(delay) || fabs(delay-.2) > .011) {
                fprintf(stderr,"GIF fixture frame %zu: delay=%.6f expected=0.200\n",i,delay);
                return 60+(int)i;
            }
            CGImageRef frame = CGImageSourceCreateImageAtIndex(source,i,NULL);
            if (!frame) return 70+(int)i;
            size_t w = CGImageGetWidth(frame), h = CGImageGetHeight(frame);
            int result = gifCheckPixels(frame,i,NO);
            CGImageRelease(frame);
            if (w != 128 || h != 77) {
                fprintf(stderr,"GIF fixture frame %zu: size=%zux%zu expected=128x77\n",i,w,h);
                return 73+(int)i;
            }
            if (result) return result;
        }
        return 0;
    } @finally { CFRelease(source); }
}

// The preview is intentionally smaller than the transformed original.
// A seek halfway through blue should export that same blue sample at its
// actual timestamp, including when its PTS isn't an integral GIFClock tick.
static int frameCheckPNG(NSData *png) {
    if (!png.length) return 50;
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)png,NULL);
    if (!source) return 51;
    CGImageRef frame = CGImageSourceCreateImageAtIndex(source,0,NULL);
    CFRelease(source);
    if (!frame) return 52;
    int result = CGImageGetWidth(frame) == 96 && CGImageGetHeight(frame) == 160 ?
        gifCheckPixels(frame,1,NO) : 53;
    CGImageRelease(frame);
    return result;
}

int rustshot_gallery_test_video_frame(void) {
    @autoreleasepool {
        char directory[] = "/private/tmp/eaclip-frame-XXXXXX";
        if (!mkdtemp(directory)) return 1;
        NSString *root = [NSString stringWithUTF8String:directory];
        int dir = gLocal(root,YES);
        NSPasteboard *board = nil;
        @try {
            if (dir < 0) return 2;
            NSURL *base = [NSURL fileURLWithPath:root isDirectory:YES];
            NSURL *input = [base URLByAppendingPathComponent:@"source.mp4"];
            NSURL *output = [base URLByAppendingPathComponent:@"frame.png"];
            NSURL *other = [base URLByAppendingPathComponent:@"cancelled.png"];
            if (!gifFixture(input,YES)) return 3;
            RSGifMovie *movie = [RSGifMovie new];
            RSGifJob *job = [RSGifJob new];
            job.diagnostic = YES;
            // Enter through the same metadata-only pin as the clipboard.
            int pinned = openat(dir,"source.mp4",O_EVTONLY|O_NOFOLLOW|O_CLOEXEC);
            if (pinned < 0) return 67;
            NSData *path = [input.path dataUsingEncoding:NSUTF8StringEncoding];
            NSData *bad = [output.path dataUsingEncoding:NSUTF8StringEncoding];
            NSDictionary *transient = rsgPinnedVideo(path.bytes,path.length,pinned);
            BOOL invalid = rsgPinnedVideo(bad.bytes,bad.length,pinned) ||
                rsgPinnedVideo(path.bytes,path.length,dir);
            close(pinned);
            if (!transient || transient[@"added"] || invalid || !rsgVideoCurrent(transient)) return 68;
            RSGifCode code = gifLoad(movie,transient,job);
            if (code) return 10+code;
            if (movie.width != 96 || movie.height != 160) return 4;
            RSGifFrames *preview = gifGenerator(movie,80);
            int64_t stamp = gifTicks(gifFixtureTime(2)), shown = -1;
            id pixels = nil;
            code = gifFrame(preview,stamp+GIFClock/10,job,&pixels,&shown);
            if (code) return 300+code;
            if (shown != stamp || !pixels || CGImageGetHeight((__bridge CGImageRef)pixels) > 80) return 5;
            if (gifAdjacent(preview,shown,NO) != gifTicks(gifFixtureTime(1)) ||
                gifAdjacent(preview,shown,YES) != gifTicks(gifFixtureTime(3)) ||
                gifAdjacent(preview,0,NO) != -1 || gifAdjacent(preview,0,YES) != 12002 ||
                gifAdjacent(preview,gifTicks(gifFixtureTime(5)),YES) != -1) return 67;
            int check = gifCheckPixels((__bridge CGImageRef)pixels,1,YES);
            if (check) return check;

            board = [NSPasteboard pasteboardWithUniqueName];
            if (!board) return 6;
            NSInteger initial = board.changeCount;
            NSMutableData *png = [NSMutableData data];
            if (frameEncode(movie,stamp+GIFClock/10,job,-1,png) != GifFrameChanged || png.length) return 7;
            code = frameEncode(movie,shown,job,-1,png);
            if (code) return 400+code;
            check = frameCheckPNG(png);
            if (check) return check;
            [board clearContents];
            if (![board setString:@"newer" forType:NSPasteboardTypeString]) return 8;
            NSInteger current = board.changeCount;
            if (frameDeliver(movie,stamp,shown+1,job,png,RSGCopyPNG,board,current) != GifFrameChanged ||
                frameDeliver(movie,stamp,shown,job,png,RSGCopyPNG,board,initial) != GifClipboardChanged ||
                board.changeCount != current || ![[board stringForType:NSPasteboardTypeString] isEqual:@"newer"])
                return 9;
            if (frameDeliver(movie,stamp,shown,job,png,RSGCopyPNG,board,current) ||
                ![[board dataForType:NSPasteboardTypePNG] isEqualToData:png]) return 60;

            RSGifJob *save = [RSGifJob new];
            code = frameSave(movie,shown,output,save);
            if (code) return 500+code;
            if (!gifPublishedCurrent(save,output)) return 61;
            NSData *saved = [NSData dataWithContentsOfURL:output];
            check = frameCheckPNG(saved);
            if (check) return 600+check;
            if (frameSave(movie,shown,output,[RSGifJob new]) != GifExists ||
                ![[NSData dataWithContentsOfURL:output] isEqualToData:saved]) return 62;
            RSGifJob *stop = [RSGifJob new];
            [stop cancel];
            if (frameSave(movie,shown,other,stop) != GifCancel || stop.published) return 63;
            current = board.changeCount;
            if (renameat(dir,"source.mp4",dir,"moved.mp4") ||
                frameSave(movie,shown,other,[RSGifJob new]) != GifChanged ||
                frameDeliver(movie,stamp,shown,job,png,RSGCopyPNG,board,current) != GifChanged ||
                board.changeCount != current) return 64;
            NSArray *files = [NSFileManager.defaultManager contentsOfDirectoryAtPath:root error:NULL];
            return files.count == 2 && [files containsObject:@"moved.mp4"] &&
                [files containsObject:@"frame.png"] ? 0 : 65;
        } @catch (NSException *error) { return 66; }
        @finally {
            [board releaseGlobally];
            if (dir >= 0) {
                unlinkat(dir,"source.mp4",0);
                unlinkat(dir,"moved.mp4",0);
                unlinkat(dir,"frame.png",0);
                unlinkat(dir,"cancelled.png",0);
                close(dir);
            }
            rmdir(directory);
        }
    }
}

int rustshot_gallery_test_movie_gif(void) {
    @autoreleasepool {
        char directory[] = "/private/tmp/eaclip-clip-XXXXXX";
        if (!mkdtemp(directory)) return 1;
        NSString *root = [NSString stringWithUTF8String:directory];
        int dir = gLocal(root,YES);
        @try {
            if (dir < 0) return 2;
            NSURL *base = [NSURL fileURLWithPath:root isDirectory:YES];
            NSURL *input = [base URLByAppendingPathComponent:@"source.mp4"];
            NSURL *output = [base URLByAppendingPathComponent:@"clip.gif"];
            NSURL *cancelled = [base URLByAppendingPathComponent:@"cancelled.gif"];
            if (!gifFixture(input,NO)) return 3;
            NSDictionary *entry = rsgVideoEntry(input);
            if (!entry) return 4;
            RSGifMovie *movie = [RSGifMovie new];
            RSGifCode loaded = gifLoad(movie,entry,[RSGifJob new]);
            if (loaded) return 10+loaded;
            RSGifFrames *preview = gifGenerator(movie,680);
            RSGifJob *read = [RSGifJob new];
            read.diagnostic = YES;
            RSGifCode measured = gifReadTimes(preview,0,read);
            if (measured || preview.times.count != 6) {
                fprintf(stderr,"GIF fixture timing status=%d samples=%zu expected=6\n",
                    (int)measured,(size_t)preview.times.count);
                return 42;
            }
            for (int i=0; i<6; ++i) {
                CMTime actual = preview.times[i].CMTimeValue, expected = gifFixtureTime(i);
                if (CMTimeCompare(actual,expected)) {
                    fprintf(stderr,"GIF fixture input %d: PTS=%lld/%d expected=%lld/%d\n",i,
                        (long long)actual.value,actual.timescale,(long long)expected.value,expected.timescale);
                    return 130+i;
                }
            }
            // Start on green, stop before magenta. The frame at end must not appear.
            RSGifRange range = {gifTicks(preview.times[1].CMTimeValue),gifTicks(preview.times[4].CMTimeValue),5,128};
            if (range.start != 12002 || range.end != 48002 ||
                gifIncludes(range,range.start-1) || !gifIncludes(range,range.start) ||
                !gifIncludes(range,range.end-1) || gifIncludes(range,range.end)) return 37;
            for (int i=0; i<3; ++i) {
                int64_t mark = range.start+i*GIFClock/5, shown = -1;
                id frame = nil;
                // Mark from inside the displayed frame, then export at its boundary.
                if (gifFrame(preview,mark+GIFClock/10,read,&frame,&shown) || shown != mark) return 140+i;
                int result = gifCheckPixels((__bridge CGImageRef)frame,i,YES);
                if (result) return result;
            }
            __block uint32_t finished = 0;
            RSGifJob *job = [RSGifJob new];
            job.diagnostic = YES;
            RSGifCode code = gifExport(movie,range,output,job,^(uint32_t done, uint32_t total) {
                if (done == finished+1 && total == 3) finished = done;
            });
            if (code) return 20+code;
            if (finished != 3 || !gifPublishedCurrent(job,output)) return 30;
            NSData *data = [NSData dataWithContentsOfURL:output];
            int check = gifSampleColors(data);
            if (check) return check;
            if (gifExport(movie,range,output,[RSGifJob new],nil) != GifExists ||
                ![[NSData dataWithContentsOfURL:output] isEqualToData:data]) return 32;
            RSGifJob *stop = [RSGifJob new];
            if (gifExport(movie,range,cancelled,stop,^(uint32_t done, uint32_t total) {
                if (done == 1) [stop cancel];
            }) != GifCancel || stop.published) return 33;
            // Replace the destination directory during encoding. Neither
            // the original nor the replacement should contain an export.
            if (mkdirat(dir,"out",0700)) return 38;
            NSURL *nested = [[base URLByAppendingPathComponent:@"out" isDirectory:YES]
                URLByAppendingPathComponent:@"nested.gif"];
            RSGifJob *shift = [RSGifJob new];
            __block BOOL changed = NO;
            code = gifExport(movie,range,nested,shift,^(uint32_t done, uint32_t total) {
                if (done == 1) changed = !renameat(dir,"out",dir,"previous") && !mkdirat(dir,"out",0700);
            });
            if (!changed || code != GifDestinationChanged || shift.published ||
                unlinkat(dir,"out",AT_REMOVEDIR) || unlinkat(dir,"previous",AT_REMOVEDIR)) return 39;
            // Even an identical replacement between publish and the main
            // queue callback must not receive a success message or import.
            if (renameat(dir,"clip.gif",dir,"own.gif") ||
                ![data writeToURL:output options:NSDataWritingWithoutOverwriting error:NULL] ||
                gifPublishedCurrent(job,output)) return 40;
            if (unlinkat(dir,"clip.gif",0) || renameat(dir,"own.gif",dir,"clip.gif")) return 41;
            if (renameat(dir,"source.mp4",dir,"moved.mp4") ||
                gifExport(movie,range,cancelled,[RSGifJob new],nil) != GifChanged) return 34;
            NSArray *files = [NSFileManager.defaultManager contentsOfDirectoryAtPath:root error:NULL];
            if (files.count != 2 || ![files containsObject:@"clip.gif"] || ![files containsObject:@"moved.mp4"])
                return 35;
            return 0;
        } @catch (NSException *error) { return 36; }
        @finally {
            if (dir >= 0) {
                unlinkat(dir,"source.mp4",0);
                unlinkat(dir,"moved.mp4",0);
                unlinkat(dir,"clip.gif",0);
                unlinkat(dir,"own.gif",0);
                unlinkat(dir,"cancelled.gif",0);
                unlinkat(dir,"out",AT_REMOVEDIR);
                unlinkat(dir,"previous",AT_REMOVEDIR);
                close(dir);
            }
            rmdir(directory);
        }
    }
}
