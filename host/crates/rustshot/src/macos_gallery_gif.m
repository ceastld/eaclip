// One verified local video at a time. Only the final, exclusive rename commits
// an export. Preview and export never open source media by its pathname.
#import "macos_gallery_gif.h"
#import "macos_language.h"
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
typedef struct { int64_t start, end; uint32_t fps, side, colors; } RSGifRange;
typedef void (^RSGifProgress)(uint32_t, uint32_t);
typedef NS_ENUM(int, RSGifCode) {
    GifOK, GifSource, GifLimit, GifDecode, GifWrite, GifExists, GifCancel, GifChanged, GifTimeout,
    GifDestinationChanged, GifFrameSize, GifFrameChanged, GifClipboardChanged, GifActionFailed, MovieCopyFailed
};
typedef NS_ENUM(NSInteger, RSGFrameAction) { RSGSavePNG, RSGCopyPNG, RSGPinPNG, RSGEditPNG };

static NSString *gifText(NSString *zh, NSString *en) {
    return rsUIIsChinese() ? zh : en;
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
        case MovieCopyFailed: return gifText(@"无法保存视频副本，请检查本地目录权限和可用空间。",
            @"Could not save the video copy. Check local folder permissions and free space.");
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
@property(nonatomic) BOOL recording;
@end
@implementation RSGifMovie
- (void)dealloc { [_asset.resourceLoader setDelegate:nil queue:NULL]; }
@end

@interface RSGifJob ()
@property(atomic, readwrite) BOOL cancelled;
@property(nonatomic) BOOL published;
@property(nonatomic) struct stat outputIdentity;
@property(nonatomic) struct stat destinationFolder;
@property(nonatomic) BOOL committing;
@property(nonatomic) BOOL diagnostic;
@property(nonatomic) NSTimeInterval deadline;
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
    id lease = movie.lease;
    AVURLAsset *asset = movie.asset;
    if (!asset && !lease) asset = rsgVideoAsset(entry,&lease);
    if (!asset || !lease) return GifSource;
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
    if (range.start < movie.first ||
        (range.colors != 64 && range.colors != 128 && range.colors != 256)) return (RSGifPlan){0};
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
    // A static desktop may have no new samples for many seconds. Keep the
    // full bounded capture interval so a later seek can reuse its last frame.
    int64_t window = movie.recording ? RSGRecordSeconds : 5;
    int64_t from = MAX(0,tick-GIFClock), until = MIN(movie.duration,tick+window*GIFClock);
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

extern bool rustshot_gif_write(RSGifSpec, int, void *, bool (*)(void *, uint32_t, uint8_t *),
                               void *, bool (*)(void *, uint32_t));

// No Objective-C exceptions may unwind through Rust. Each decoded frame
// and any temporary AVFoundation references expire before the next one.
static bool gifReadCallback(void *reader, uint32_t index, uint8_t *pixels) {
    @autoreleasepool {
        @try { return ((__bridge RSGifReader)reader)(index,pixels); }
        @catch (NSException *exception) { return false; }
    }
}

static bool gifCheckCallback(void *observer, uint32_t completed) {
    @try { return ((__bridge RSGifCheck)observer)(completed); }
    @catch (NSException *exception) { return false; }
}

bool rsgWriteGIF(int fd, RSGifSpec spec, RSGifReader readFrame, RSGifCheck check) {
    return rustshot_gif_write(spec,fd,(__bridge void *)readFrame,gifReadCallback,
                              (__bridge void *)check,gifCheckCallback);
}

// Use explicit sRGB and byte order. Composite transparent image inputs on
// white, just as the existing still-image sequence export does.
bool rsgDrawGIF(RSGifSpec spec, uint8_t *rgba, CGImageRef frame, CGRect rect) {
    if (!frame || !rgba) return false;
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return false;
    CGContextRef ctx = CGBitmapContextCreate(rgba,spec.width,spec.height,8,spec.width*4,space,
        kCGImageAlphaNoneSkipLast|kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(space);
    if (!ctx) return false;
    CGContextSetRGBFillColor(ctx,1,1,1,1);
    CGContextFillRect(ctx,CGRectMake(0,0,spec.width,spec.height));
    CGContextSetInterpolationQuality(ctx,kCGInterpolationHigh);
    CGContextDrawImage(ctx,rect,frame);
    CGContextRelease(ctx);
    return true;
}

static RSGifCode gifEncode(RSGifMovie *movie, RSGifRange range, RSGifPlan plan, int fd,
                           RSGifJob *job, RSGifProgress progress) {
    RSGifFrames *gen = gifGenerator(movie,plan.side);
    double scale = MIN(1.,(double)plan.side/MAX(movie.width,movie.height));
    uint32_t width = MAX(1,llround(movie.width*scale)), height = MAX(1,llround(movie.height*scale));
    if ((uint64_t)width*height*plan.frames > 64000000) return GifLimit;
    RSGifSpec spec = {width,height,plan.frames,range.colors,plan.step,(uint32_t)(range.end-range.start)};
    __block RSGifCode error = GifOK;
    bool ok = rsgWriteGIF(fd,spec,^bool(uint32_t index, uint8_t *pixels) {
        // Both passes request exactly the same [start,end) sample positions.
        if (!index && !rsgVideoCurrent(movie.entry)) { error = GifChanged; return false; }
        id image = nil;
        int64_t shown = 0;
        error = gifFrame(gen,range.start+(int64_t)index*plan.step,job,&image,&shown);
        if (error) return false;
        if (!gifIncludes(range,shown)) { error = GifDecode; return false; }
        CGImageRef frame = (__bridge CGImageRef)image;
        size_t w = CGImageGetWidth(frame), h = CGImageGetHeight(frame);
        if (!w || !h || w > plan.side || h > plan.side || w*h*plan.frames > 64000000) {
            error = GifLimit;
            return false;
        }
        return rsgDrawGIF(spec,pixels,frame,CGRectMake(0,0,width,height));
    },^bool(uint32_t completed) {
        if (completed && progress) progress(completed,plan.frames*2);
        error = gifProceed(job);
        return error == GifOK;
    });
    if (error) return error;
    return ok ? gifProceed(job) : GifWrite;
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

static RSGifCode gifPublish(NSDictionary *entry, NSURL *url, RSGifJob *job, NSString *extension,
                            RSGifCode (^encode)(int)) {
    if (!url.isFileURL || (url.host.length && ![url.host.lowercaseString isEqual:@"localhost"]) ||
        url.user || url.password || url.port || url.query || url.fragment ||
        !gPathOK(url.path) || ![url.pathExtension.lowercaseString isEqual:extension])
        return GifWrite;
    RSGifCode pending = gifProceed(job);
    if (pending) return pending;
    if (!rsgVideoCurrent(entry)) return GifChanged;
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
        struct stat expected = job.destinationFolder;
        if (expected.st_ino && (expected.st_dev != original.st_dev || expected.st_ino != original.st_ino))
            return GifDestinationChanged;
        if (!fstatat(dir,name.fileSystemRepresentation,&s,AT_SYMLINK_NOFOLLOW)) return GifExists;
        if (errno != ENOENT) return GifWrite;
        fd = openat(dir,temp.fileSystemRepresentation,O_RDWR|O_NOFOLLOW|O_CLOEXEC|O_CREAT|O_EXCL,0600);
        if (fd < 0 || fstat(fd,&s)) return GifWrite;
        staged = YES;
        RSGifCode code = encode(fd);
        if (code) return code;
        if (fsync(fd)) return GifWrite;
        if (!rsgVideoCurrent(entry)) return GifChanged;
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
    return gifPublish(movie.entry,url,job,@"gif",^RSGifCode(int fd) {
        RSGifCode code = gifEncode(movie,range,plan,fd,job,progress);
        if (code) return code;
        return gifVerified(fd,plan.frames,nil) ? GifOK : GifWrite;
    });
}

// Scale long recordings to fit the existing per-frame and aggregate limits.
// Also leave room for the worst-case 12-bit GIF codes and block headers.
static RSGifRange recordingRange(RSGifMovie *movie, int64_t first, uint32_t colors) {
    RSGifRange range = {first, MIN(movie.duration, first + (int64_t)RSGRecordSeconds * GIFClock),
                       RSGRecordFPS, RSGRecordSide, colors};
    for (; range.side >= 128; range.side -= 32) {
        RSGifPlan plan = gifPlan(movie, range);
        if (!plan.frames) continue;
        uint64_t longest = MAX(movie.width,movie.height);
        uint64_t shortest = MIN(movie.width,movie.height);
        uint64_t other = (shortest * plan.side + longest - 1) / longest;
        if (other * plan.side * plan.frames <= 40000000) return range;
    }
    return (RSGifRange){0};
}

// Worker only. Reuse the descriptor-backed movie reader and the gallery's
// cancellable 0600 writer, verification and exclusive same-directory rename.
NSString *rsgExportRecordingGIF(RSGifJob *job, NSURL *source, struct stat expected,
                                NSURL *target, struct stat folder, uint32_t colors, struct stat *published,
                                RSGifProgress progress) {
    if (!job || !published || NSThread.isMainThread || !S_ISDIR(folder.st_mode) || !folder.st_ino)
        return gifMessage(GifWrite);
    RSGifCode code = gifProceed(job);
    if (code) return gifMessage(code);
    NSDictionary *entry = rsgVideoEntry(source);
    if (!entry || !gifSamePath(source.path,expected)) return gifMessage(GifChanged);
    job.destinationFolder = folder;
    RSGifMovie *movie = [RSGifMovie new];
    movie.recording = YES;
    code = gifLoad(movie,entry,job);
    if (code) return gifMessage(code);
    // A track edit can put its first presentation timestamp after time zero.
    RSGifFrames *frames = gifGenerator(movie,0);
    code = gifReadTimes(frames,movie.first,job);
    if (code) return gifMessage(code);
    int64_t first = -1;
    for (NSValue *value in frames.times) {
        int64_t tick = gifTicks(value.CMTimeValue);
        if (tick >= movie.first) { first = tick; break; }
    }
    if (first < 0) return gifMessage(GifDecode);
    RSGifRange range = recordingRange(movie,first,colors);
    if (!range.side) return gifMessage(GifLimit);
    code = gifExport(movie,range,target,job,progress);
    if (code) return gifMessage(code);
    if (!gifPublishedCurrent(job,target)) return gifMessage(GifDestinationChanged);
    *published = job.outputIdentity;
    return nil;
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
    return gifPublish(movie.entry,url,job,@"png",^RSGifCode(int fd) {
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
NSPopUpButton *rsgGIFColorPicker(NSRect frame, NSString *label) {
    NSPopUpButton *picker = [[NSPopUpButton alloc] initWithFrame:frame pullsDown:NO];
    [picker addItemsWithTitles:@[@"64", @"128", @"256"]];
    [picker selectItemAtIndex:2];
    picker.accessibilityLabel = label;
    return picker;
}

@interface RSGifSession : NSObject <NSWindowDelegate, NSOpenSavePanelDelegate>
@property(nonatomic,readonly) BOOL readOnly;
- (instancetype)initReadOnly:(BOOL)readOnly;
@property(nonatomic,strong) NSWindow *window;
@property(nonatomic,copy) NSDictionary *sourceEntry;
@property(nonatomic) int64_t initialTick;
@property(nonatomic,strong) RSGifMovie *movie;
@property(nonatomic,strong) RSGifJob *loading, *reading, *writing;
@property(nonatomic,strong) RSGifFrames *preview;
@property(nonatomic,strong) NSImageView *image;
@property(nonatomic,strong) NSSlider *timeline;
@property(nonatomic,strong) NSTextField *position, *timeLabel, *rangeLabel, *status;
@property(nonatomic,strong) NSButton *play, *save, *cancel, *back, *forward;
@property(nonatomic,strong) NSButton *go, *startButton, *endButton, *fullButton;
@property(nonatomic,strong) NSTextField *fpsLabel, *sideLabel, *colorLabel, *endHint;
@property(nonatomic,copy) NSString *rangeSummary;
@property(nonatomic,copy) NSArray<NSButton *> *frameButtons;
@property(nonatomic,strong) NSPopUpButton *fps, *side, *colors;
@property(nonatomic,strong) NSProgressIndicator *progress;
@property(nonatomic,strong) NSTimer *timer;
@property(nonatomic,strong) NSSavePanel *panel;
@property(nonatomic) int64_t shown, wanted, start, end;
@property(nonatomic) BOOL closeWhenDone, savingFrame;
- (void)seek:(int64_t)tick;
- (void)open:(NSDictionary *)entry asset:(AVURLAsset *)asset lease:(id)lease;
@end

static RSGifSession *gifSession;

static NSString *gifTime(int64_t tick) {
    int64_t ms = (tick+30)/60;
    return [NSString stringWithFormat:@"%02lld:%02lld.%03lld",ms/60000,ms/1000%60,ms%1000];
}

@implementation RSGifSession
- (instancetype)initReadOnly:(BOOL)readOnly {
    if ((self = [super init])) _readOnly = readOnly;
    return self;
}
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
    return (RSGifRange){_start,_end,_fps.titleOfSelectedItem.intValue,
        _side.titleOfSelectedItem.intValue,_colors.titleOfSelectedItem.intValue};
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
    if (!_readOnly) _save.enabled = settled && gifPlan(_movie,self.range).frames;
    for (NSButton *button in _frameButtons) button.enabled = settled;
    _cancel.enabled = !_panel && !_writing.cancelled;
    _cancel.title = _writing ? gifText(@"取消导出",@"Cancel Export") : gifText(@"关闭",@"Close");
    _play.title = _timer ? gifText(@"暂停",@"Pause") : gifText(@"播放",@"Play");
}
- (void)settings:(id)sender {
    if (!_movie || _writing) return;
    if (_readOnly) {
        _rangeSummary = gifText(@"只读预览 · 拖动进度条或输入秒数定位", @"Read-only preview · Scrub or enter a time in seconds");
        _status.stringValue = _rangeSummary;
        [self controls];
        return;
    }
    _rangeLabel.stringValue = [NSString stringWithFormat:@"%@ – %@",gifTime(_start),gifTime(_end)];
    RSGifPlan plan = gifPlan(_movie,self.range);
    _rangeSummary = plan.frames ? [NSString stringWithFormat:
        gifText(@"所选 %.3f 秒 · %u 帧 · GIF 不含声音和终点画面", @"%.3f s selected · %u frames · Silent GIF, end frame excluded"),
        (double)(_end-_start)/GIFClock,plan.frames] :
        gifText(@"当前帧可单独导出。GIF 请缩短片段或降低帧率和尺寸。",
                @"Frame actions are available separately. For GIF, shorten the clip or reduce FPS or size.");
    _status.stringValue = _rangeSummary;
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
    if (_readOnly || _shown < 0) return;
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
    if (_readOnly || _panel || _writing || _reading || _timer || !_movie || stamp < 0 || stamp != _shown) return;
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
    if (_readOnly) return;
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
                        uint32_t count = total/2;
                        NSString *phase = done <= count ? gifText(@"分析颜色",@"Analyzing colors") :
                            gifText(@"编码 GIF",@"Encoding GIF");
                        self.status.stringValue = [NSString stringWithFormat:
                            gifText(@"%@ · %u / %u 帧",@"%@ · %u / %u frames"),phase,
                            done <= count ? done : done-count,count];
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
    if (_readOnly || _panel || _writing || !_movie || _reading || _timer || _shown < 0) return;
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
- (void)languageChanged:(NSNotification *)notification {
    _window.title = [NSString stringWithFormat:@"%@ · %@",
        _readOnly ? gifText(@"视频预览",@"Video Preview") : gifText(@"截帧 / GIF",@"Frame / GIF"),
        [_sourceEntry[@"path"] lastPathComponent]];
    _back.title = gifText(@"上一帧",@"Prev");
    _forward.title = gifText(@"下一帧",@"Next");
    _back.toolTip = _forward.toolTip = gifText(@"暂停后按相邻画面的实际时间定位。",
        @"Pause to step by the presentation times of adjacent frames.");
    _position.placeholderString = gifText(@"秒数",@"Seconds");
    _go.title = gifText(@"定位",@"Go");
    if (!_readOnly) [self updateOutputLanguage];
    if (!notification || _loading) _status.stringValue = gifText(@"正在加载本地视频…",@"Loading local video…");
    if (_movie && !_writing && [_status.stringValue isEqual:_rangeSummary]) [self settings:nil];
    else [self controls];
}
- (void)updateOutputLanguage {
    _startButton.title = gifText(@"画面设为起点",@"Set Frame as Start");
    _endButton.title = gifText(@"画面设为终点",@"Set Frame as End");
    _fullButton.title = gifText(@"整段",@"Full Movie");
    _fpsLabel.stringValue = gifText(@"帧率",@"FPS");
    _sideLabel.stringValue = gifText(@"最长边",@"Max side");
    _colorLabel.stringValue = _colors.accessibilityLabel = gifText(@"颜色上限",@"Color limit");
    _endHint.stringValue = gifText(@"不包含终点帧",@"End frame excluded");
    _frameButtons[0].title = gifText(@"另存帧 PNG…",@"Save PNG…");
    _frameButtons[1].title = gifText(@"复制帧",@"Copy Frame");
    _frameButtons[2].title = gifText(@"贴图",@"Pin");
    _frameButtons[3].title = gifText(@"标注…",@"Annotate…");
    for (NSButton *button in _frameButtons)
        button.toolTip = gifText(@"暂停后使用当前帧的原始尺寸，不受 GIF 设置影响。",
            @"Pause to use the current frame at full size. GIF settings do not affect it.");
    _save.title = gifText(@"另存 GIF…",@"Save GIF As…");
}
- (void)prepareWindow:(NSDictionary *)entry {
    _sourceEntry = [entry copy];
    CGFloat offset = _readOnly ? 140 : 0;
    _window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,720,624-offset)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable
        backing:NSBackingStoreBuffered defer:NO];
    _window.releasedWhenClosed = NO;
    _window.restorable = NO;
    _window.delegate = self;
    _image = [[NSImageView alloc] initWithFrame:NSMakeRect(20,268-offset,680,338)];
    _image.imageScaling = NSImageScaleProportionallyUpOrDown;
    _image.wantsLayer = YES;
    _image.layer.backgroundColor = NSColor.blackColor.CGColor;
    [_window.contentView addSubview:_image];
    _timeline = [NSSlider sliderWithValue:0 minValue:0 maxValue:1 target:self action:@selector(scrub:)];
    _timeline.continuous = YES;
    _timeline.frame = NSMakeRect(19,235-offset,682,25);
    [_window.contentView addSubview:_timeline];
    _play = [self button:@"" frame:NSMakeRect(14,196-offset,82,32) action:@selector(togglePlay:)];
    _back = [self button:@"" frame:NSMakeRect(94,196-offset,86,32) action:@selector(step:)];
    _forward = [self button:@"" frame:NSMakeRect(178,196-offset,82,32) action:@selector(step:)];
    _position = [[NSTextField alloc] initWithFrame:NSMakeRect(269,201-offset,86,23)];
    _position.target = self;
    _position.action = @selector(jump:);
    [_window.contentView addSubview:_position];
    _go = [self button:@"" frame:NSMakeRect(358,196-offset,65,32) action:@selector(jump:)];
    _timeLabel = [self label:@"" frame:NSMakeRect(430,201-offset,270,21)];
    _timeLabel.alignment = NSTextAlignmentRight;
    if (_readOnly) {
        // Build no export controls, key equivalents or save panel delegates.
        _status = [self label:@"" frame:NSMakeRect(20,17,540,22)];
        _cancel = [self button:@"" frame:NSMakeRect(572,12,126,32) action:@selector(cancel:)];
    } else {
        [self addOutputControls];
    }
    _shown = -1;
    [self languageChanged:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(languageChanged:)
        name:RSUILanguageDidChange object:nil];
}
- (void)addOutputControls {
    _startButton = [self button:@"" frame:NSMakeRect(14,156,158,32) action:@selector(mark:)];
    _startButton.tag = 1;
    _endButton = [self button:@"" frame:NSMakeRect(172,156,158,32) action:@selector(mark:)];
    _endButton.tag = 2;
    _fullButton = [self button:@"" frame:NSMakeRect(330,156,112,32) action:@selector(mark:)];
    _rangeLabel = [self label:@"" frame:NSMakeRect(445,161,255,21)];
    _rangeLabel.alignment = NSTextAlignmentRight;
    _fpsLabel = [self label:@"" frame:NSMakeRect(20,122,48,22)];
    _fps = [self picker:@[@"5",@"10",@"15"] frame:NSMakeRect(64,118,85,28)];
    _sideLabel = [self label:@"" frame:NSMakeRect(166,122,68,22)];
    _side = [self picker:@[@"320",@"640",@"960",@"1280"] frame:NSMakeRect(230,118,95,28)];
    _colorLabel = [self label:@"" frame:NSMakeRect(344,122,77,22)];
    _colors = rsgGIFColorPicker(NSMakeRect(418,118,94,28),@"");
    _colors.target = self;
    _colors.action = @selector(settings:);
    [_window.contentView addSubview:_colors];
    _endHint = [self label:@"" frame:NSMakeRect(527,122,173,22)];
    _progress = [[NSProgressIndicator alloc] initWithFrame:NSMakeRect(20,90,680,12)];
    _progress.indeterminate = NO;
    _progress.maxValue = 1;
    [_window.contentView addSubview:_progress];
    _status = [self label:@"" frame:NSMakeRect(20,57,680,22)];
    _frameButtons = @[
        [self button:@"" frame:NSMakeRect(14,12,116,32) action:@selector(useFrame:)],
        [self button:@"" frame:NSMakeRect(130,12,110,32) action:@selector(useFrame:)],
        [self button:@"" frame:NSMakeRect(240,12,68,32) action:@selector(useFrame:)],
        [self button:@"" frame:NSMakeRect(308,12,108,32) action:@selector(useFrame:)]
    ];
    for (NSUInteger i=0; i<_frameButtons.count; ++i) _frameButtons[i].tag = i;
    _cancel = [self button:@"" frame:NSMakeRect(428,12,126,32) action:@selector(cancel:)];
    _save = [self button:@"" frame:NSMakeRect(554,12,150,32) action:@selector(saveClip:)];
}
- (void)open:(NSDictionary *)entry asset:(AVURLAsset *)asset lease:(id)lease {
    [self prepareWindow:entry];
    [_window center];
    [_window makeKeyAndOrderFront:nil];
    RSGifJob *job = [RSGifJob new];
    _loading = job;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            RSGifMovie *movie = [RSGifMovie new];
            movie.asset = asset;
            movie.lease = lease;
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
                [self seek:MAX(movie.first,self.initialTick)];
            });
        }
    });
}
@end

static BOOL sameMovie(NSDictionary *a, NSDictionary *b) {
    return [a[@"path"] isEqual:b[@"path"]] && [a[@"identity"] isEqual:b[@"identity"]];
}

static BOOL canReuseFrames(RSGifSession *session, NSDictionary *entry, BOOL readOnly) {
    return session.readOnly == readOnly && sameMovie(session.sourceEntry,entry);
}

#ifdef RUSTSHOT_SMOKE
// Build the real windows without ordering them front or starting a file read.
int rustshot_read_only_video_smoke(void) {
    @autoreleasepool {
        if (!NSThread.isMainThread || !NSApp || gifSession) return 1;
        NSDictionary *entry = @{@"path":@"Synthetic.mp4", @"identity":@"fixture"};
        RSGifSession *viewer = [[RSGifSession alloc] initReadOnly:YES];
        RSGifSession *full = [[RSGifSession alloc] initReadOnly:NO];
        @try {
            [viewer prepareWindow:entry];
            [full prepareWindow:entry];
            if (!viewer.window || viewer.window.visible || !full.window || full.window.visible) return 2;
            if (!canReuseFrames(viewer,entry,YES) || canReuseFrames(viewer,entry,NO) ||
                canReuseFrames(full,entry,YES) || !canReuseFrames(full,entry,NO)) return 3;
            if (!full.save || full.frameButtons.count != 4 || !full.startButton || !full.fps) return 4;
            if (viewer.colors || full.colors.numberOfItems != 3 || full.range.colors != 256 ||
                !full.colors.accessibilityLabel.length) return 10;
            for (NSInteger i=0; i<3; ++i) {
                [full.colors selectItemAtIndex:i];
                [full languageChanged:[NSNotification notificationWithName:RSUILanguageDidChange object:nil]];
                if (full.range.colors != (64u << i)) return 11;
            }
            viewer.movie = [RSGifMovie new];
            viewer.movie.duration = viewer.end = GIFClock;
            viewer.shown = GIFClock/2;
            [viewer settings:nil];
            [viewer languageChanged:[NSNotification notificationWithName:RSUILanguageDidChange object:nil]];
            if (!viewer.play.enabled || !viewer.cancel.enabled || !viewer.timeline.enabled ||
                !viewer.go.enabled || !viewer.position.enabled || !viewer.back || !viewer.forward) return 5;
            if (viewer.frameButtons.count || viewer.startButton || viewer.endButton || viewer.save ||
                viewer.fps || viewer.side || viewer.panel || !viewer.rangeSummary.length) return 6;
            for (NSView *child in viewer.window.contentView.subviews) {
                if (![child isKindOfClass:NSControl.class]) continue;
                SEL action = ((NSControl *)child).action;
                if (action == @selector(useFrame:) || action == @selector(saveClip:) ||
                    action == @selector(mark:)) return 7;
            }
            [viewer mark:full.startButton];
            [viewer outputFrame:RSGPinPNG stamp:viewer.shown target:nil];
            if (viewer.start || viewer.writing || ![viewer windowShouldClose:viewer.window]) return 8;
            return 0;
        } @catch (NSException *error) { return 9; }
        @finally { [viewer.window close]; [full.window close]; }
    }
}
#endif

static BOOL openFramesFromAsset(NSDictionary *entry, int64_t tick, BOOL readOnly, AVURLAsset *asset, id lease) {
    if (!NSThread.isMainThread || !entry || rsgMovieBusy()) return NO;
    if (gifSession) {
        // Gallery entries include catalog fields (e.g. star and import date)
        // which a transient clipboard preview deliberately does not retain.
        if (!canReuseFrames(gifSession,entry,readOnly)) return NO;
        if (tick >= 0 && !rsgGIFBusy()) {
            [gifSession pause];
            gifSession.initialTick = tick;
            [gifSession seek:tick];
        }
        if (gifSession.window.miniaturized) [gifSession.window deminiaturize:nil];
        [gifSession.window makeKeyAndOrderFront:nil];
        return YES;
    }
    @try {
        gifSession = [[RSGifSession alloc] initReadOnly:readOnly];
        gifSession.initialTick = MAX(0,tick);
        [gifSession open:entry asset:asset lease:lease];
        return YES;
    } @catch (NSException *error) { gifSession = nil; return NO; }
}

static BOOL openFramesAt(NSDictionary *entry, int64_t tick, BOOL readOnly) {
    return openFramesFromAsset(entry,tick,readOnly,nil,nil);
}

BOOL rsgOpenGIF(NSDictionary *entry) { return openFramesAt(entry,-1,NO); }

BOOL rsgOpenHeldGIF(NSDictionary *entry, AVURLAsset *asset, id lease) {
    return asset && lease && [entry[@"size"] unsignedLongLongValue] <= 512ULL*1024*1024 &&
        openFramesFromAsset(entry,-1,NO,asset,lease);
}

bool rustshot_gallery_preview_only(const uint8_t *path, size_t len, int pinned) {
    if (!NSThread.isMainThread) return false;
    @autoreleasepool {
        @try { return openFramesAt(rsgPinnedVideo(path,len,pinned),-1,YES); }
        @catch (NSException *error) { return false; }
    }
}

BOOL rsgGIFBusy(void) { return gifSession.panel != nil || gifSession.writing != nil; }

// Playback is separate from frame extraction. Keep the original file open
// through every operation, including the sheet and the final publication.
// A copy preserves every track and the container, without a second encode.
extern bool rustshot_movie_busy(void);

static RSGifCode copyMovieFile(NSDictionary *entry, NSFileHandle *source, NSURL *target,
                               RSGifJob *job, RSGifProgress progress) {
    // File copies have no decode deadline or GIF size cap. Large recordings
    // on a slower local disk must remain cancellable through the final fsync.
    job.deadline = INFINITY;
    if (!rsgHeldMovieCurrent(entry,source)) return GifChanged;
    NSString *extension = [entry[@"path"] pathExtension].lowercaseString;
    RSGifCode result = gifPublish(entry,target,job,extension,^RSGifCode(int destination) {
        off_t size = [entry[@"size"] longLongValue], offset = 0;
        const NSUInteger chunk = 1024 * 1024;
        NSMutableData *buffer = [NSMutableData dataWithLength:chunk];
        int fd = source.fileDescriptor;
        uint32_t reported = 0;
        while (offset < size) {
            RSGifCode pending = gifProceed(job);
            if (pending) return pending;
            ssize_t count = pread(fd,buffer.mutableBytes,(size_t)MIN(size-offset,(off_t)chunk),offset);
            if (count < 0 && errno == EINTR) continue;
            if (count <= 0) return GifChanged;
            for (size_t written = 0; written < (size_t)count;) {
                if (job.cancelled) return GifCancel;
                ssize_t n = write(destination,(const uint8_t *)buffer.bytes+written,(size_t)count-written);
                if (n < 0 && errno == EINTR) continue;
                if (n <= 0) return MovieCopyFailed;
                written += n;
            }
            offset += count;
            uint32_t percent = (uint32_t)(100.0 * offset / size);
            if (progress && percent > reported) {
                reported = percent;
                progress(percent,100);
            }
        }
        if (!rsgHeldMovieCurrent(entry,source)) return GifChanged;
        struct stat saved;
        return !fstat(destination,&saved) && saved.st_size == size ? GifOK : MovieCopyFailed;
    });
    return result == GifWrite ? MovieCopyFailed : result;
}

static BOOL newMovieTarget(NSURL *target, NSDictionary *entry, struct stat *folder) {
    if (!target.isFileURL || target.host.length || !gPathOK(target.path) ||
        ![target.pathExtension.lowercaseString isEqual:[entry[@"path"] pathExtension].lowercaseString]) return NO;
    int fd = gLocal(target.URLByDeletingLastPathComponent.path,YES);
    if (fd < 0) return NO;
    struct stat found;
    BOOL free = !fstat(fd,folder) && fstatat(fd,target.lastPathComponent.fileSystemRepresentation,
                                           &found,AT_SYMLINK_NOFOLLOW) && errno == ENOENT;
    close(fd);
    return free;
}

// The recording worker must be able to reject a retired preview without
// waiting on AppKit or touching the player/window on a background queue.
@interface RSGRecordingLease : NSObject
@property(atomic) BOOL expired;
@end
@implementation RSGRecordingLease
@end

@class RSGMovieSubtitles;
@interface RSGMovieSession : NSObject <NSWindowDelegate, NSOpenSavePanelDelegate> {
    struct stat _folder;
}
@property(nonatomic,copy) NSDictionary *entry;
@property(nonatomic,strong) NSFileHandle *file;
@property(nonatomic,strong) NSWindow *window;
@property(nonatomic,strong) NSButton *play, *mute, *finish;
@property(nonatomic,strong) NSPopUpButton *speed;
@property(nonatomic,strong) NSButton *loopButton;
@property(nonatomic,strong) NSSlider *volume;
@property(nonatomic,strong) NSTextField *volumeLabel, *volumeValue, *speedLabel;
@property(nonatomic,strong) NSButton *fileCopyButton, *saveButton, *revealButton, *framesButton, *externalButton;
@property(nonatomic,strong) NSButton *againButton;
@property(nonatomic,copy) RSGRecordAgain again;
@property(nonatomic,strong) RSGRecordingLease *againLease;
@property(nonatomic,strong) RSGMovieSubtitles *subtitles;
@property(nonatomic,strong) NSView *movieCanvas, *controlsView;
@property(nonatomic,copy) NSArray<NSButton *> *transportButtons;
@property(nonatomic) BOOL changingScreen, draggingTime, resumeAfterDrag;
@property(nonatomic) int64_t seekTarget;
@property(nonatomic,strong) RSGifJob *frameRead;
@property(nonatomic,copy) NSArray<NSValue *> *frameTimes;
@property(nonatomic) int64_t frameFrom, frameUntil;
@property(nonatomic,copy) NSString *playbackHint;
@property(nonatomic,strong) NSTextField *timeLabel, *status;
@property(nonatomic,strong) NSSlider *timeline;
@property(nonatomic,strong) NSProgressIndicator *progress;
@property(nonatomic,strong) AVPlayerLayer *layer;
@property(nonatomic,strong) AVPlayer *player;
@property(nonatomic,strong) id lease;
@property(nonatomic,strong) id playbackFailure;
@property(nonatomic,strong) id playbackEnd;
@property(nonatomic) NSUInteger transportRevision;
@property(nonatomic) BOOL wantsPlay, reachedEnd, loopSeeking, hasAudio;
@property(nonatomic,strong) NSSavePanel *panel;
@property(nonatomic,strong) NSURL *checkedTarget;
@property(nonatomic,strong) RSGifJob *writing;
@property(nonatomic,strong) NSTimer *clock;
@property(nonatomic) BOOL stale, closeAfter, checking, ready, failed, seeking;
@property(nonatomic) NSTimeInterval lastCheck, began;
- (void)open;
- (BOOL)canReuse:(NSDictionary *)candidate;
- (void)openAsset:(AVURLAsset *)prepared lease:(id)source;
- (void)offerRecordAgain:(RSGRecordAgain)again;
- (BOOL)hasSubtitleFocus;
- (BOOL)hasPlaybackFocus;
- (BOOL)canPlay;
- (BOOL)available;
- (void)message:(NSString *)text;
- (void)pausePlayback;
- (void)playbackEnded;
- (void)seekTick:(int64_t)tick resume:(BOOL)resume looping:(BOOL)looping;
- (void)toggleMute:(id)sender;
- (void)changeVolume:(NSSlider *)sender;
- (void)pulse;
- (void)saveCopy:(id)sender;
- (void)controls;
- (void)dispose;
@end
static RSGMovieSession *movieSession;
#import "macos_movie_subtitles.h"
#import "macos_movie_controls.h"

BOOL rsgMovieBusy(void) { return movieSession.panel != nil || movieSession.writing != nil; }

// An idle player or trim window must remain usable until explicitly closed.
bool rustshot_gallery_media_idle(void) {
    return NSThread.isMainThread && !movieSession && (!gifSession || gifSession.readOnly);
}
void rsgPauseMovie(void) {
    [movieSession pausePlayback];
    [movieSession.subtitles suspend];
    [gifSession pause];
}

void rsgRetireRecordAgain(void) {
    if (NSThread.isMainThread && movieSession.again) [movieSession offerRecordAgain:nil];
}

@implementation RSGMovieSession
- (BOOL)hasPlaybackFocus {
    return _window.isKeyWindow && !_window.miniaturized;
}
- (BOOL)hasSubtitleFocus {
    return self.hasPlaybackFocus && NSApp.active && _window.visible &&
        (_window.occlusionState & NSWindowOcclusionStateVisible) && !_window.attachedSheet;
}
- (BOOL)canPlay {
    return self == movieSession && _ready && !_failed && !_stale && !_panel && !_writing && !rustshot_movie_busy();
}
- (float)selectedSpeed {
    NSNumber *rate = _speed.selectedItem.representedObject;
    return rate ? rate.floatValue : 1;
}
- (BOOL)canReuse:(NSDictionary *)candidate {
    return !_failed && !_stale && sameMovie(_entry,candidate);
}
- (void)message:(NSString *)text {
    _status.stringValue = text;
    _status.toolTip = text;
}
- (NSButton *)button:(NSString *)title x:(CGFloat)x y:(CGFloat)y width:(CGFloat)w action:(SEL)action {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = NSMakeRect(x,y,w,32);
    [_controlsView addSubview:button];
    return button;
}
- (void)controls {
    BOOL enabled = !_stale && !_writing && !_panel;
    for (NSView *item in _controlsView.subviews)
        if ([item isKindOfClass:NSButton.class]) ((NSButton *)item).enabled = enabled;
    BOOL playable = [self canPlay];
    _againButton.enabled = _again && playable && !_seeking && !rsgGIFBusy();
    _timeline.enabled = playable && (!_seeking || _draggingTime);
    _speed.enabled = playable && !_seeking;
    _play.enabled = playable && (!_seeking || _wantsPlay);
    _loopButton.enabled = playable;
    _volume.enabled = _mute.enabled = playable && _hasAudio;
    _play.title = _wantsPlay ? gifText(@"暂停",@"Pause") : gifText(@"播放",@"Play");
    _mute.title = _ready && !_hasAudio ? gifText(@"无音轨",@"No Audio") :
        (_player.muted ? gifText(@"取消静音",@"Unmute") : gifText(@"静音",@"Mute"));
    NSInteger level = lroundf(_player.volume * 100);
    if (![_volume.cell isHighlighted]) _volume.integerValue = _hasAudio ? level : 0;
    _volumeValue.stringValue = _hasAudio ? [NSString stringWithFormat:@"%ld%%",(long)level] : @"—";
    _finish.title = _writing ? gifText(@"取消另存",@"Cancel Copy") : gifText(@"关闭",@"Close");
    _finish.enabled = !_panel && !_writing.cancelled;
    _finish.keyEquivalent = _writing ? @"" : @"\r";
    [_subtitles controls];
    [self updateTransport];
}
- (void)pausePlayback {
    // Revoke the intent first. An end notification or a completed rewind can
    // already be queued when the user pauses, closes or starts a recording.
    ++_transportRevision;
    [_frameRead cancel];
    _frameRead = nil;
    _draggingTime = _resumeAfterDrag = NO;
    _wantsPlay = NO;
    _loopSeeking = NO;
    if (_playbackEnd) [NSNotificationCenter.defaultCenter removeObserver:_playbackEnd];
    _playbackEnd = nil;
    [_player pause];
    if (_seeking) [_player.currentItem cancelPendingSeeks];
    _seeking = NO;
}
- (void)dispose {
    [_subtitles retire];
    _frameTimes = nil;
    _againLease.expired = YES;
    _againLease = nil;
    _again = nil;
    _againButton.hidden = YES;
    [_clock invalidate];
    _clock = nil;
    if (_playbackFailure) [NSNotificationCenter.defaultCenter removeObserver:_playbackFailure];
    _playbackFailure = nil;
    [self pausePlayback];
    AVAsset *asset = _player.currentItem.asset;
    _layer.player = nil;
    [_player replaceCurrentItemWithPlayerItem:nil];
    if ([asset isKindOfClass:AVURLAsset.class])
        [((AVURLAsset *)asset).resourceLoader setDelegate:nil queue:NULL];
    _player = nil;
    _lease = nil;
}
- (void)changed {
    if (_stale) return;
    _stale = YES;
    [self dispose];
    [_writing cancel];
    if (_panel) [_panel cancel:nil];
    [self message:gifMessage(GifChanged)];
    [self controls];
}
- (BOOL)available {
    if (movieSession != self || _writing || _panel || _stale) return NO;
    if (rsgHeldMovieCurrent(_entry,_file)) return YES;
    [self changed];
    return NO;
}
- (void)offerRecordAgain:(RSGRecordAgain)again {
    _againLease.expired = YES;
    _againLease = again ? [RSGRecordingLease new] : nil;
    self.again = again;
    _againButton.hidden = !again;
    _status.frame = NSMakeRect(18,62,again ? 528 : 704,23);
    [self controls];
}
- (void)recordAgain:(NSButton *)sender {
    if (sender != _againButton || !_again || ![self hasPlaybackFocus] || _seeking ||
        ![self canPlay] || rsgGIFBusy() || ![self available]) return;
    [self pausePlayback];
    RSGRecordAgain action = _again;
    RSGRecordingLease *lease = _againLease;
    NSDictionary *entry = _entry;
    NSFileHandle *file = _file;
    __weak RSGMovieSession *weak = self;
    NSString *problem = action(^BOOL{
        if (!lease || lease.expired) return NO;
        if (!NSThread.isMainThread) return rsgHeldMovieCurrent(entry,file) && !lease.expired;
        RSGMovieSession *session = weak;
        // A save panel or a permission prompt can outlive its originating
        // preview. Reopening the same path from the gallery is a new intent.
        return session && session.againLease == lease && session.again &&
            session.ready && !session.failed &&
            [session available];
    });
    if (problem && movieSession == self && !_stale) [self message:problem];
    [self controls];
}
- (void)playbackFailed {
    if (_failed || _stale) return;
    _failed = YES;
    [_subtitles retire];
    if (_again) [self offerRecordAgain:nil];
    _ready = NO;
    [self pausePlayback];
    if (!_writing) [self message:gifText(@"播放失败，可从图库重新打开或尝试系统播放器。仍可复制文件和另存副本。",
        @"Playback failed. Reopen from the gallery or try the system player. File actions are still available.")];
    [self controls];
}
- (void)pulse {
    if (movieSession != self || _stale) return;
    NSTimeInterval now = NSProcessInfo.processInfo.systemUptime;
    if (!_checking && now-_lastCheck >= 1) {
        _checking = YES;
        _lastCheck = now;
        NSDictionary *entry = _entry;
        NSFileHandle *file = _file;
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY,0), ^{
            @autoreleasepool {
                BOOL ok = rsgHeldMovieCurrent(entry,file);
                dispatch_async(dispatch_get_main_queue(), ^{
                    self.checking = NO;
                    if (movieSession == self && !ok) [self changed];
                });
            }
        });
    }
    AVPlayerItem *item = _player.currentItem;
    int64_t end = item ? gifTicks(item.duration) : -1;
    if (!_failed && (!item || item.status == AVPlayerItemStatusFailed ||
        _player.status == AVPlayerStatusFailed || (!_ready && now-_began > 15))) {
        [self playbackFailed];
    }
    if (!_failed && item.status == AVPlayerItemStatusReadyToPlay && end > 0) {
        if (!_ready) _hasAudio = [item.asset tracksWithMediaType:AVMediaTypeAudio].count != 0;
        if (!_ready && !_writing) [self message:_playbackHint];
        _ready = YES;
        int64_t time = _seeking && !_frameRead ? _seekTarget : MAX(0,MIN(end,gifTicks(item.currentTime)));
        if (!_draggingTime && ![_timeline.cell isHighlighted]) _timeline.doubleValue = (double)time/end;
        _timeLabel.stringValue = [NSString stringWithFormat:@"%@ / %@",gifTime(time),gifTime(end)];
    }
    [self controls];
}
- (void)beginPlayback {
    if (![self canPlay] || ![self hasPlaybackFocus] || ![self available]) {
        [self pausePlayback];
        return;
    }
    _reachedEnd = NO;
    _wantsPlay = YES;
    NSUInteger revision = ++_transportRevision;
    __weak RSGMovieSession *weak = self;
    _playbackEnd = [NSNotificationCenter.defaultCenter
        addObserverForName:AVPlayerItemDidPlayToEndTimeNotification object:_player.currentItem
        queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
            RSGMovieSession *session = weak;
            if (!session || movieSession != session || revision != session.transportRevision ||
                note.object != session.player.currentItem || !session.wantsPlay) return;
            [session playbackEnded];
        }];
    _player.rate = self.selectedSpeed;
}
- (void)playbackEnded {
    // Only the current play request can reach this method. Scrubbing near
    // the last frame, a failed decode and a manual pause are not loop events.
    [self pausePlayback];
    _reachedEnd = YES;
    if (_loopButton.state == NSControlStateValueOn && [self canPlay] && [self hasPlaybackFocus] &&
        ![_timeline.cell isHighlighted] && [self available])
        [self seekTick:0 resume:YES looping:YES];
    [self controls];
}
- (void)togglePlay:(id)sender {
    if (_wantsPlay) [self pausePlayback];
    else if ([self canPlay] && !_seeking && [self hasPlaybackFocus] && [self available]) {
        AVPlayerItem *item = _player.currentItem;
        if (_reachedEnd || gifTicks(item.currentTime) >= gifTicks(item.duration)-1)
            [self seekTick:0 resume:YES looping:NO];
        else [self beginPlayback];
    }
    [self controls];
}
- (void)changeSpeed:(NSPopUpButton *)sender {
    // A non-zero AVPlayer rate starts playback. Changing the preset while
    // paused must merely select the rate for the next explicit play request.
    if (sender != _speed || ![self canPlay] || _seeking) return;
    if (_wantsPlay && _player.rate > 0 && [self hasPlaybackFocus] && [self available])
        _player.rate = self.selectedSpeed;
}
- (void)changeLoop:(NSButton *)sender {
    if (sender != _loopButton) return;
    if (_loopSeeking && sender.state != NSControlStateValueOn) [self pausePlayback];
    [self controls];
}
- (void)toggleMute:(id)sender {
    if (!_hasAudio || ![self canPlay] || ![self available]) return;
    _player.muted = !_player.muted;
    [self controls];
}
- (void)changeVolume:(NSSlider *)sender {
    if (!_hasAudio || sender != _volume || ![self canPlay] || !isfinite(sender.floatValue)) return;
    if (_player.muted && ![self available]) return;
    _player.volume = MAX(0,MIN(100,sender.integerValue))/100.f;
    _player.muted = NO;
    [self controls];
}
- (void)scrub:(NSSlider *)sender {
    if (sender != _timeline || ([(RSGMovieTimeline *)sender trackingTime] && !_draggingTime)) return;
    [self seekSliderResuming:!_draggingTime && _wantsPlay];
}
- (void)seekTick:(int64_t)tick resume:(BOOL)resume looping:(BOOL)looping {
    _seekTarget = tick;
    _seeking = YES;
    [_subtitles suspend];
    _wantsPlay = resume;
    _loopSeeking = looping;
    NSUInteger revision = ++_transportRevision;
    [self controls];
    __weak RSGMovieSession *weak = self;
    [_player seekToTime:CMTimeMake(tick,GIFClock) toleranceBefore:kCMTimeZero
        toleranceAfter:kCMTimeZero completionHandler:^(BOOL finished) {
            dispatch_async(dispatch_get_main_queue(), ^{
                RSGMovieSession *session = weak;
                if (!session || movieSession != session || session.stale ||
                    session.transportRevision != revision) return;
                if (![session hasPlaybackFocus] || ![session canPlay] || ![session available]) {
                    [session pausePlayback];
                    [session controls];
                    return;
                }
                // Coalesce repeated arrows and scrub events into one pending
                // destination. A superseded completion must never start playback.
                BOOL play = session.wantsPlay;
                if (!looping && session.seekTarget != tick) {
                    [session seekTick:session.seekTarget resume:play looping:NO];
                    return;
                }
                session.seeking = session.loopSeeking = session.wantsPlay = NO;
                if (finished) {
                    session.reachedEnd = NO;
                    if (play && (!looping || session.loopButton.state == NSControlStateValueOn))
                        [session beginPlayback];
                } else [session message:gifMessage(GifDecode)];
                [session pulse];
            });
        }];
}
- (void)showFrames:(id)sender {
    if (![self available]) return;
    if (_seeking || rsgGIFBusy()) {
        [self message:gifText(@"请先等待定位或上一次导出完成。",@"Wait for the seek or export to finish.")];
        return;
    }
    if ([_entry[@"size"] unsignedLongLongValue] > 512ULL*1024*1024) {
        [self message:gifMessage(GifSource)];
        return;
    }
    [self pausePlayback];
    if (!openFramesAt(_entry,_ready ? MAX(0,gifTicks(_player.currentTime)) : 0,NO))
        [self message:gifText(@"请先关闭另一段视频的截帧窗口。",@"Close the other Frame / GIF window first.")];
}
- (void)copyFile:(id)sender {
    int64_t version = -1;
    if (rustshot_macos_clipboard_version(&version)) {
        [self message:gifText(@"剪贴板不可用。",@"Clipboard unavailable.")];
        return;
    }
    if (![self available]) return;
    @try {
        GalleryCopyResult status = rsgCopyMovie(NSPasteboard.generalPasteboard,_entry,_file,version);
        [self message:status == GCopyDone ? gifText(@"已复制视频文件。",@"Video file copied.") :
            gifMessage(status == GCopyChanged ? GifClipboardChanged : GifActionFailed)];
    } @catch (NSException *error) { [self message:gifMessage(GifActionFailed)]; }
}
- (void)external:(NSButton *)sender {
    if (![self available]) return;
    [self pausePlayback];
    NSURL *url = [NSURL fileURLWithPath:_entry[@"path"] isDirectory:NO];
    if (sender.tag == 1) [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[url]];
    else if (![NSWorkspace.sharedWorkspace openURL:url]) [self message:gifMessage(GifActionFailed)];
}
- (BOOL)panel:(id)sender validateURL:(NSURL *)url error:(NSError **)error {
    _checkedTarget = nil;
    if (sender == _panel && newMovieTarget(url,_entry,&_folder)) {
        _checkedTarget = url;
        return YES;
    }
    if (error) *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteFileExistsError
        userInfo:@{NSLocalizedDescriptionKey:gifText(@"请使用原扩展名，并选择本机文件夹中的新文件名。",
            @"Keep the original extension and choose a new file name in a local folder.")}];
    return NO;
}
- (void)startCopy:(NSURL *)url {
    if (![self available]) return;
    RSGifJob *job = [RSGifJob new];
    job.destinationFolder = _folder;
    _writing = job;
    _progress.doubleValue = 0;
    [self message:gifText(@"正在保存原始视频副本…",@"Saving original video copy…")];
    [self controls];
    NSDictionary *entry = _entry;
    NSFileHandle *file = _file;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            RSGifCode result = MovieCopyFailed;
            @try {
                result = copyMovieFile(entry,file,url,job,^(uint32_t done, uint32_t total) {
                    dispatch_async(dispatch_get_main_queue(), ^{
                        if (self.writing == job && !job.cancelled)
                            self.progress.doubleValue = .95*done/total;
                    });
                });
            } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                if (movieSession != self || self.writing != job) return;
                RSGifCode code = result;
                if (!code && !gifPublishedCurrent(job,url)) code = GifDestinationChanged;
                if (!code) {
                    struct stat s = job.outputIdentity;
                    rustshot_gallery_saved_if_current(url,s.st_dev,s.st_ino);
                }
                self.writing = nil;
                self.progress.doubleValue = code ? 0 : 1;
                [self controls];
                if (self.closeAfter && (!code || code == GifCancel)) { [self.window close]; return; }
                self.closeAfter = NO;
                [self message:code ? gifMessage(code) :
                    [NSString stringWithFormat:gifText(@"副本已保存到 %@",@"Copy saved to %@"),url.path]];
            });
        }
    });
}
- (void)saveCopy:(id)sender {
    if (![self available]) return;
    if (rsgGIFBusy()) {
        [self message:gifText(@"请先完成截帧或 GIF 导出。",@"Finish the frame or GIF export first.")];
        return;
    }
    [self pausePlayback];
    NSString *name = [_entry[@"path"] lastPathComponent];
    UTType *type = [UTType typeWithFilenameExtension:name.pathExtension.lowercaseString];
    if (!type) { [self message:gifMessage(MovieCopyFailed)]; return; }
    NSSavePanel *panel = [NSSavePanel savePanel];
    if (!panel) { [self message:gifMessage(MovieCopyFailed)]; return; }
    panel.title = gifText(@"另存视频副本",@"Save Video Copy");
    panel.allowedContentTypes = @[type];
    panel.canCreateDirectories = YES;
    panel.extensionHidden = NO;
    panel.nameFieldStringValue = [[name.stringByDeletingPathExtension stringByAppendingString:
        gifText(@"-副本",@"-copy")] stringByAppendingPathExtension:name.pathExtension];
    _panel = panel;
    _checkedTarget = nil;
    panel.delegate = self;
    [self controls];
    [panel beginSheetModalForWindow:_window completionHandler:^(NSModalResponse response) {
        if (movieSession != self || self.panel != panel) return;
        NSURL *target = panel.URL;
        panel.delegate = nil;
        self.panel = nil;
        [self controls];
        if (response != NSModalResponseOK || self.stale) return;
        if (![self.checkedTarget.path isEqual:target.path]) { [self message:gifMessage(GifDestinationChanged)]; return; }
        [self startCopy:target];
    }];
}
- (void)finish:(id)sender {
    if (_panel) return;
    if (!_writing) { [_window performClose:nil]; return; }
    [_writing cancel];
    if (_writing.cancelled) [self message:gifText(@"正在取消…",@"Cancelling…")];
    [self controls];
}
- (BOOL)windowShouldClose:(NSWindow *)window {
    if (_panel) return NO;
    if (!_writing) return YES;
    _closeAfter = YES;
    [self finish:nil];
    return NO;
}
- (void)windowDidResignKey:(NSNotification *)note {
    [_subtitles suspend];
    [self pausePlayback];
    [self controls];
}
- (void)windowWillMiniaturize:(NSNotification *)note {
    [_subtitles suspend];
    [self pausePlayback];
    [self controls];
}
- (void)windowDidBecomeKey:(NSNotification *)note { [_subtitles resume]; }
- (void)windowDidResize:(NSNotification *)note { [self layoutMovie]; }
- (void)windowWillEnterFullScreen:(NSNotification *)note { _changingScreen = YES; }
- (void)windowWillExitFullScreen:(NSNotification *)note { _changingScreen = YES; }
- (void)windowDidEnterFullScreen:(NSNotification *)note { [self finishScreenChange]; }
- (void)windowDidExitFullScreen:(NSNotification *)note { [self finishScreenChange]; }
- (void)windowDidFailToEnterFullScreen:(NSWindow *)window { [self finishScreenChange]; }
- (void)windowDidFailToExitFullScreen:(NSWindow *)window { [self finishScreenChange]; }
- (void)windowDidChangeOcclusionState:(NSNotification *)note {
    if (_window.occlusionState & NSWindowOcclusionStateVisible) [_subtitles resume];
    else [_subtitles suspend];
}
- (void)windowWillClose:(NSNotification *)note {
    [self dispose];
    [_writing cancel];
    _file = nil;
    if (movieSession == self) movieSession = nil;
}
- (void)languageChanged:(NSNotification *)notification {
    _window.title = [NSString stringWithFormat:@"%@ · %@",gifText(@"视频预览",@"Video Preview"),
        [_entry[@"path"] lastPathComponent]];
    _fileCopyButton.title = gifText(@"复制文件",@"Copy File");
    _saveButton.title = gifText(@"另存副本…",@"Save Copy…");
    _revealButton.title = gifText(@"在访达中显示",@"Show in Finder");
    _framesButton.title = gifText(@"截帧 / GIF…",@"Frame / GIF…");
    _externalButton.title = gifText(@"系统播放器",@"Open Externally");
    _againButton.title = gifText(@"原区域再录…",@"Record Again…");
    _againButton.toolTip = gifText(@"沿用本次显示器和录制范围，重新确认设置及新文件名。原视频保留。",
        @"Reuse this display and area. Review settings and choose a new filename. The original video is kept.");
    _speedLabel.stringValue = gifText(@"倍速",@"Speed");
    [_subtitles languageChanged];
    _speed.accessibilityLabel = gifText(@"播放速度",@"Playback speed");
    _speed.toolTip = gifText(@"仅调整预览速度，不改变原视频和 GIF 时间轴。",
        @"Preview speed only. The original video and GIF timing stay unchanged.");
    _loopButton.title = gifText(@"循环",@"Loop");
    _loopButton.toolTip = gifText(@"播完后从头播放。暂停或切换窗口会停止播放。",
        @"Replay at the end. Pausing or switching windows stops playback.");
    _volumeLabel.stringValue = _volume.accessibilityLabel = gifText(@"音量",@"Volume");
    _volume.toolTip = gifText(@"↑ ↓ 调节预览音量 5% 并解除静音，不改变系统音量。",
        @"↑ ↓ adjust preview volume by 5% and unmute without changing system volume.");
    _mute.toolTip = gifText(@"M · 静音时保留预览音量。",@"M · Mute without losing the volume level.");
    _timeline.accessibilityLabel = gifText(@"播放位置",@"Playback position");
    [self labelTransport];
    BOOL showingHint = [_status.stringValue isEqual:_playbackHint];
    _playbackHint = gifText(@"空格播放或暂停 · ← → 跳 5 秒 · N 下一帧 · F 全屏 · ⌘C 复制 · ⌘S 另存",
        @"Space play/pause · ← → jump 5s · N next frame · F full screen · ⌘C copy · ⌘S save");
    if (!notification || (!_ready && !_failed && !_stale && !_writing && !_status.toolTip))
        _status.stringValue = gifText(@"正在加载视频…",@"Loading video…");
    else if (showingHint) [self message:_playbackHint];
    [self controls];
}
- (void)open {
    [self openAsset:nil lease:nil];
}
- (void)openAsset:(AVURLAsset *)prepared lease:(id)source {
    RSGMovieWindow *window = [[RSGMovieWindow alloc] initWithContentRect:NSMakeRect(0,0,740,570)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable |
            NSWindowStyleMaskResizable
        backing:NSBackingStoreBuffered defer:NO];
    _window = window;
    window.movie = self;
    window.contentMinSize = NSMakeSize(740,460);
    window.collectionBehavior = NSWindowCollectionBehaviorFullScreenPrimary;
    _window.releasedWhenClosed = NO;
    _window.restorable = NO;
    _window.delegate = self;
    NSView *canvas = [[NSView alloc] initWithFrame:NSMakeRect(16,230,708,324)];
    id lease = source;
    AVURLAsset *asset = prepared ?: rsgPlaybackAsset(_entry,_file,&lease);
    _lease = lease;
    if (asset) {
        // Load both keys with the player so the readiness callback never
        // needs to wait on a synchronous track or duration load.
        AVPlayerItem *item = [[AVPlayerItem alloc] initWithAsset:asset
            automaticallyLoadedAssetKeys:@[@"tracks",@"duration"]];
        _player = [AVPlayer playerWithPlayerItem:item];
        _player.allowsExternalPlayback = NO;
        __weak RSGMovieSession *owner = self;
        _playbackFailure = [NSNotificationCenter.defaultCenter
            addObserverForName:AVPlayerItemFailedToPlayToEndTimeNotification object:item
            queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
                if (movieSession == owner) [owner playbackFailed];
            }];
    }
    _layer = [AVPlayerLayer playerLayerWithPlayer:_player];
    _layer.videoGravity = AVLayerVideoGravityResizeAspect;
    _layer.backgroundColor = NSColor.blackColor.CGColor;
    canvas.layer = _layer;
    canvas.wantsLayer = YES;
    [_window.contentView addSubview:canvas];
    _movieCanvas = canvas;
    _controlsView = [[NSView alloc] initWithFrame:NSMakeRect(0,0,740,190)];
    [_window.contentView addSubview:_controlsView];
    _subtitles = [[RSGMovieSubtitles alloc] initWithOwner:self video:canvas.frame];
    _play = [self button:@"" x:10 y:118 width:86 action:@selector(togglePlay:)];
    _play.keyEquivalent = @" ";
    _play.keyEquivalentModifierMask = 0;
    _speedLabel = [NSTextField labelWithString:@""];
    _speedLabel.frame = NSMakeRect(106,124,50,21);
    [_controlsView addSubview:_speedLabel];
    _speed = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(154,120,102,28) pullsDown:NO];
    for (NSNumber *rate in @[@0.5,@1,@1.25,@1.5,@2]) {
        [_speed addItemWithTitle:[rate.stringValue stringByAppendingString:@"×"]];
        _speed.lastItem.representedObject = rate;
    }
    [_speed selectItemAtIndex:1];
    _speed.target = self;
    _speed.action = @selector(changeSpeed:);
    [_controlsView addSubview:_speed];
    _loopButton = [NSButton checkboxWithTitle:@"" target:self action:@selector(changeLoop:)];
    _loopButton.frame = NSMakeRect(267,122,86,25);
    [_controlsView addSubview:_loopButton];
    _volumeLabel = [NSTextField labelWithString:@""];
    _volumeLabel.frame = NSMakeRect(363,124,60,21);
    [_controlsView addSubview:_volumeLabel];
    _volume = [NSSlider sliderWithValue:100 minValue:0 maxValue:100 target:self action:@selector(changeVolume:)];
    _volume.continuous = YES;
    _volume.frame = NSMakeRect(423,123,156,23);
    [_controlsView addSubview:_volume];
    _volumeValue = [NSTextField labelWithString:@""];
    _volumeValue.frame = NSMakeRect(584,124,48,21);
    _volumeValue.alignment = NSTextAlignmentRight;
    [_controlsView addSubview:_volumeValue];
    _mute = [self button:@"" x:638 y:118 width:94 action:@selector(toggleMute:)];
    _timeline = [[RSGMovieTimeline alloc] initWithFrame:NSMakeRect(182,195,328,23)];
    _timeline.minValue = 0;
    _timeline.maxValue = 1;
    _timeline.target = self;
    _timeline.action = @selector(scrub:);
    _timeline.continuous = YES;
    [_window.contentView addSubview:_timeline];
    _timeLabel = [NSTextField labelWithString:@""];
    _timeLabel.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightRegular];
    _timeLabel.alignment = NSTextAlignmentRight;
    [_window.contentView addSubview:_timeLabel];
    [self installTransport];
    _progress = [[NSProgressIndicator alloc] initWithFrame:NSMakeRect(18,96,704,11)];
    _progress.indeterminate = NO;
    _progress.maxValue = 1;
    [_controlsView addSubview:_progress];
    _status = [NSTextField labelWithString:@""];
    _status.frame = NSMakeRect(18,62,704,23);
    _status.lineBreakMode = NSLineBreakByTruncatingMiddle;
    [_controlsView addSubview:_status];
    _againButton = [self button:@"" x:554 y:57 width:178 action:@selector(recordAgain:)];
    _againButton.hidden = YES;
    _fileCopyButton = [self button:@"" x:10 y:15 width:104 action:@selector(copyFile:)];
    _fileCopyButton.keyEquivalent = @"c";
    _fileCopyButton.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    _saveButton = [self button:@"" x:114 y:15 width:116 action:@selector(saveCopy:)];
    _saveButton.keyEquivalent = @"s";
    _saveButton.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    _revealButton = [self button:@"" x:230 y:15 width:133 action:@selector(external:)];
    _revealButton.tag = 1;
    _framesButton = [self button:@"" x:363 y:15 width:126 action:@selector(showFrames:)];
    _externalButton = [self button:@"" x:489 y:15 width:132 action:@selector(external:)];
    _finish = [self button:@"" x:621 y:15 width:111 action:@selector(finish:)];
    _began = _lastCheck = NSProcessInfo.processInfo.systemUptime;
    [self languageChanged:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(languageChanged:)
        name:RSUILanguageDidChange object:nil];
    [_window center];
    __weak RSGMovieSession *weak = self;
    _clock = [NSTimer scheduledTimerWithTimeInterval:.2 repeats:YES block:^(NSTimer *timer) { [weak pulse]; }];
}
@end

static BOOL rsgShowMovie(NSDictionary *entry, BOOL saveCopy, NSFileHandle *held,
                         AVURLAsset *prepared, id lease, RSGRecordAgain again) {
    if (!NSThread.isMainThread || !entry || rustshot_movie_busy() || rsgGIFBusy()) return NO;
    @try {
        if (![movieSession canReuse:entry]) {
            if (rsgMovieBusy()) return NO;
            NSFileHandle *file = held ?: rsgHoldMovie(entry);
            if (!file) return NO;
            RSGMovieSession *session = [RSGMovieSession new];
            session.entry = entry;
            session.file = file;
            @try {
                [session openAsset:prepared lease:lease];
                if (!session.window || (!held && !rsgHeldMovieCurrent(entry,file))) { [session dispose]; return NO; }
            } @catch (NSException *error) { [session dispose]; return NO; }
            [movieSession.window close];
            movieSession = session;
        }
        if (movieSession.stale || (!held && !rsgHeldMovieCurrent(entry,movieSession.file))) return NO;
        [movieSession offerRecordAgain:again];
        [gifSession pause];
        [NSApp activateIgnoringOtherApps:YES];
        if (movieSession.window.miniaturized) [movieSession.window deminiaturize:nil];
        [movieSession.window makeKeyAndOrderFront:nil];
        if (saveCopy) {
            if (rsgMovieBusy()) return NO;
            [movieSession saveCopy:nil];
        }
        return YES;
    } @catch (NSException *error) { return NO; }
}

BOOL rsgOpenMovie(NSDictionary *entry, BOOL saveCopy) {
    return rsgShowMovie(entry,saveCopy,nil,nil,nil,nil);
}

// The embedded gallery already checked the file and opened the descriptor-
// backed asset on its worker. Never reopen a path to present this window.
BOOL rsgOpenHeldMovie(NSDictionary *entry, NSFileHandle *file, AVURLAsset *asset, id lease, BOOL saveCopy) {
    return file && asset && lease && rsgShowMovie(entry,saveCopy,file,asset,lease,nil);
}

void rsgPreviewRecording(NSURL *url, struct stat published, RSGRecordAgain again) {
    if (!NSThread.isMainThread) return;
    @try {
        NSDictionary *entry = rsgVideoEntry(url);
        if (entry && gifSamePath(url.path,published)) {
            if (rsgShowMovie(entry,NO,nil,nil,nil,again)) return;
            // Never displace an existing export sheet. Reveal only the exact
            // recording we published and only if that identity is still live.
            if (rsgVideoCurrent(entry) && gifSamePath(url.path,published)) {
                [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[url]];
                return;
            }
        }
        NSAlert *alert = [NSAlert new];
        alert.messageText = gifText(@"无法确认刚保存的录屏文件",@"Could not verify the saved recording");
        alert.informativeText = gifText(@"文件已移动或发生变化。请检查保存目录。",
            @"The file moved or changed. Check the destination folder.");
        [alert runModal];
    } @catch (NSException *error) {}
}

// With a 90 kHz source, the first green frame begins at 12001 + 1/3 GIF
// ticks. Rounding it down re-selects red. All later frames are 200 ms apart.
static CMTime gifFixtureTime(int frame) {
    return CMTimeMake(frame ? frame*18000+2 : 0,90000);
}

// No window, screen permission, user media, pasteboard or live catalog.
typedef BOOL (*RSGMovieScene)(CVPixelBufferRef,int);
static BOOL movieFixture(NSURL *url, BOOL portrait, RSGMovieScene draw) {
    const size_t width = draw ? 960 : 160, height = draw ? 576 : 96;
    AVAssetWriter *writer = [[AVAssetWriter alloc] initWithURL:url fileType:AVFileTypeMPEG4 error:NULL];
    NSDictionary *settings = @{AVVideoCodecKey:AVVideoCodecTypeH264, AVVideoWidthKey:@(width),
        AVVideoHeightKey:@(height), AVVideoCompressionPropertiesKey:@{AVVideoAllowFrameReorderingKey:@NO},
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
        if (CVPixelBufferCreate(NULL,width,height,kCVPixelFormatType_32BGRA,NULL,&buffer) != kCVReturnSuccess) {
            [writer cancelWriting];
            return NO;
        }
        BOOL ok = CVPixelBufferLockBaseAddress(buffer,0) == kCVReturnSuccess;
        if (ok) {
            uint8_t *base = CVPixelBufferGetBaseAddress(buffer);
            if (draw) ok = draw(buffer,i);
            else for (size_t y=0; y<height; ++y) {
                uint32_t *row = (uint32_t *)(base+y*CVPixelBufferGetBytesPerRow(buffer));
                for (size_t x=0; x<width; ++x) row[x] = colors[i];
            }
            CVPixelBufferUnlockBaseAddress(buffer,0);
            for (int wait=0; wait<200 && !input.readyForMoreMediaData; ++wait) usleep(10000);
            ok = ok && input.readyForMoreMediaData && [adaptor appendPixelBuffer:buffer withPresentationTime:gifFixtureTime(i)];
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

static BOOL gifFixture(NSURL *url, BOOL portrait) {
    return movieFixture(url,portrait,NULL);
}

#ifdef RUSTSHOT_SMOKE
// The test window never becomes visible or key. Use the actual AVPlayer,
// descriptor lease, end notifications, seek callbacks and content view.
@interface RSGMovieProbe : RSGMovieSession
@property(nonatomic) BOOL focused;
@property(nonatomic) BOOL simulatedFullScreen;
@property(nonatomic) NSUInteger completions;
@end
@implementation RSGMovieProbe
- (BOOL)hasPlaybackFocus { return _focused; }
- (BOOL)hasSubtitleFocus { return _focused; }
// Exercise the real command, layout and subtitle overlay without opening a
// macOS space or showing the hidden test window.
- (BOOL)movieFullScreen { return _simulatedFullScreen; }
- (void)toggleMovieScreen { _simulatedFullScreen = !_simulatedFullScreen; [self finishScreenChange]; }
- (void)playbackEnded { ++_completions; [super playbackEnded]; }
@end

static BOOL movieProbeWait(RSGMovieProbe *s, BOOL (^ready)(void)) {
    NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 18;
    while (!ready()) {
        if (s.failed || s.stale || NSProcessInfo.processInfo.systemUptime >= deadline) {
            fprintf(stderr,"Movie probe: ready=%d failed=%d stale=%d seeking=%d ends=%lu rate=%g t=%g error=%s\n",
                    s.ready,s.failed,s.stale,s.seeking,(unsigned long)s.completions,s.player.rate,
                    CMTimeGetSeconds(s.player.currentTime),
                    s.player.currentItem.error.localizedDescription.UTF8String ?: "none");
            return NO;
        }
        @autoreleasepool { [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.01]]; }
    }
    return YES;
}

extern int rustshot_movie_silent_fixture(NSURL *url);

static BOOL repeatWorkerMatches(RSGRecordingCurrent current, BOOL expected) {
    if (!current) return NO;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block BOOL valid = NO;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            valid = current();
            dispatch_semaphore_signal(done);
        }
    });
    return !dispatch_semaphore_wait(done,dispatch_time(DISPATCH_TIME_NOW,5*NSEC_PER_SEC)) && valid == expected;
}

static BOOL movieProbeKey(RSGMovieProbe *s, unichar code, NSEventModifierFlags flags, BOOL repeat) {
    NSString *text = [NSString stringWithCharacters:&code length:1];
    NSEvent *key = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:flags timestamp:0 windowNumber:0 context:nil characters:text
        charactersIgnoringModifiers:text isARepeat:repeat keyCode:0];
    return [s handleMovieKey:key];
}

static int movieProbeSound(NSURL *url) {
    RSGMovieProbe *s = [RSGMovieProbe new];
    @try {
        if (rustshot_movie_silent_fixture(url)) return 24;
        s.entry = rsgVideoEntry(url);
        s.file = rsgHoldMovie(s.entry);
        if (!s.file) return 25;
        movieSession = s;
        [s open];
        s.focused = YES;
        if (!movieProbeWait(s,^BOOL{ return s.ready; })) return 26;
        if (!s.hasAudio || !s.mute.enabled || !s.volume.enabled || s.volume.integerValue != 100 ||
            s.volume.action != @selector(changeVolume:) || s.mute.action != @selector(toggleMute:) ||
            s.player.muted || s.window.isVisible) return 27;
        s.volume.integerValue = 42;
        [s changeVolume:s.volume];
        [s toggleMute:s.mute];
        if (!s.player.muted || fabs(s.player.volume-.42) > .001 || s.volume.integerValue != 42) return 8;
        [s toggleMute:s.mute];
        if (s.player.muted || fabs(s.player.volume-.42) > .001) return 9;
        [s toggleMute:s.mute];
        s.volume.integerValue = 65;
        [s changeVolume:s.volume];
        if (s.player.muted || ![s.volumeValue.stringValue isEqual:@"65%"] || s.player.rate) return 10;
        if (!movieProbeKey(s,'m',0,NO) || !s.player.muted || movieProbeKey(s,'m',0,YES) ||
            !movieProbeKey(s,NSUpArrowFunctionKey,NSEventModifierFlagFunction,NO) ||
            s.player.muted || s.volume.integerValue != 70 ||
            !movieProbeKey(s,NSDownArrowFunctionKey,NSEventModifierFlagFunction,YES) ||
            s.volume.integerValue != 65 || s.player.rate) return 69;
        return 0;
    } @finally {
        [s dispose];
        [s.window close];
        if (movieSession == s) movieSession = nil;
    }
}

static BOOL movieProbeSubtitleFile(int dir, const char *name, NSString *text) {
    int fd = openat(dir,name,O_CREAT|O_EXCL|O_WRONLY|O_CLOEXEC|O_NOFOLLOW,0600);
    if (fd < 0) return NO;
    NSData *bytes = [text dataUsingEncoding:NSUTF8StringEncoding];
    BOOL ok = bytes.length && write(fd,bytes.bytes,bytes.length) == (ssize_t)bytes.length;
    close(fd);
    return ok;
}

// Reuse the real, offscreen AVPlayer and the post-confirmation file path.
// No NSOpenPanel is displayed and no other directory is enumerated.
static int movieProbeSubtitles(RSGMovieProbe *s, NSURL *root, int dir) {
    RSGMovieSubtitles *v = s.subtitles;
    NSURL *srt = [root URLByAppendingPathComponent:@"local.srt"];
    NSURL *vtt = [root URLByAppendingPathComponent:@"local.vtt"];
    if (!movieProbeSubtitleFile(dir,"local.srt",
            @"1\n00:00:00,000 --> 00:00:00,400\n青屿\n\n2\n00:00:00,500 --> 00:00:00,900\nLater\n") ||
        !movieProbeSubtitleFile(dir,"local.vtt",
            @"WEBVTT\n\n00:00.000 --> 00:03.000\n<i>First</i>\n\n00:00.000 --> 00:03.000\nA &amp; B\n") ||
        symlinkat("local.srt",dir,"link.srt")) return 40;
    int big = openat(dir,"large.srt",O_CREAT|O_EXCL|O_WRONLY|O_CLOEXEC|O_NOFOLLOW,0600);
    if (big < 0) return 41;
    BOOL tooBig = ftruncate(big,4*1024*1024+1) == 0;
    close(big);
    if (!tooBig || [RSGSubtitleFile hold:[root URLByAppendingPathComponent:@"large.srt"]] ||
        [RSGSubtitleFile hold:[root URLByAppendingPathComponent:@"link.srt"]] ||
        [RSGSubtitleFile hold:[root URLByAppendingPathComponent:@"silent.mp4"]]) return 42;
    rustshot_movie_subtitle_mask(true);
    if (v.load.enabled || v.active || v.pending || v.overlay.stringValue.length) return 43;
    rustshot_movie_subtitle_mask(false);
    if (!v.load.enabled || !v.overlay.hidden || v.overlay.superview != s.window.contentView ||
        v.load.action != @selector(choose:) || ![v.load.keyEquivalent isEqual:@"l"] ||
        ![v.earlier.keyEquivalent isEqual:@"g"] || ![v.later.keyEquivalent isEqual:@"h"] ||
        NSIntersectsRect(v.load.frame,s.timeline.frame) || !v.clear.title.length || s.window.visible) return 44;
    BOOL (^loaded)(void) = ^BOOL{ return !rsgSubtitleWorking; };
    [s seekTick:0 resume:NO looping:NO];
    if (!movieProbeWait(s,^BOOL{ return !s.seeking; })) return 61;
    [v start:[RSGSubtitleFile hold:srt]];
    if (!v.pending || !movieProbeWait(s,loaded) || !v.active || !v.observation ||
        v.overlay.hidden || ![v.overlay.stringValue isEqual:@"青屿"] || s.player.rate) return 45;
    [v adjust:v.earlier];
    if (v.offset != -500 || ![v.overlay.stringValue isEqual:@"Later"]) return 46;
    [v adjust:v.reset];
    [v adjust:v.later];
    if (v.offset != 500 || !v.overlay.hidden || v.overlay.stringValue.length) return 47;
    [v adjust:v.reset];
    [s seekTick:36000 resume:NO looping:NO];
    if (!movieProbeWait(s,^BOOL{ return !s.seeking; }) ||
        ![v.overlay.stringValue isEqual:@"Later"]) return 48;
    [s seekTick:0 resume:NO looping:NO];
    if (!movieProbeWait(s,^BOOL{ return !s.seeking; }) ||
        ![v.overlay.stringValue isEqual:@"青屿"]) return 49;
    s.focused = NO;
    [s windowDidResignKey:nil];
    if (!v.overlay.hidden || v.overlay.stringValue.length || v.load.enabled) return 50;
    s.focused = YES;
    [s windowDidBecomeKey:nil];
    if (v.overlay.hidden || ![v.overlay.stringValue isEqual:@"青屿"]) return 51;
    [v remove:v.clear];
    if (v.active || v.observation || v.overlay.stringValue.length || v.clear.enabled) return 52;
    [v start:[RSGSubtitleFile hold:srt]];
    if (!v.pending) return 62;
    [v choose:v.load];
    if (!movieProbeWait(s,loaded) || v.pending || v.active || !v.overlay.hidden) return 63;
    [v start:[RSGSubtitleFile hold:vtt]];
    if (!v.pending) return 64;
    s.focused = NO;
    [s windowWillMiniaturize:nil];
    s.focused = YES;
    if (!movieProbeWait(s,loaded) || v.pending || v.active || !v.overlay.hidden) return 65;
    // Even an already parsed result cannot survive a mask on/off cycle.
    [v start:[RSGSubtitleFile hold:vtt]];
    if (!v.pending) return 53;
    rustshot_movie_subtitle_mask(true);
    rustshot_movie_subtitle_mask(false);
    if (!movieProbeWait(s,loaded) || v.pending || v.active || !v.overlay.hidden) return 54;
    RSGSubtitleFile *old = [RSGSubtitleFile hold:srt];
    if (!old || renameat(dir,"local.srt",dir,"previous.srt") ||
        !movieProbeSubtitleFile(dir,"local.srt",@"1\n00:00:00,000 --> 00:00:05,000\nWrong file\n")) return 55;
    [v start:old];
    if (!v.pending || !movieProbeWait(s,loaded) || v.active || v.overlay.stringValue.length) return 56;
    [v start:[RSGSubtitleFile hold:vtt]];
    if (!movieProbeWait(s,loaded) || ![v.overlay.stringValue isEqual:@"First\nA & B"] ||
        v.overlay.hidden || s.window.visible || s.layer.player != s.player) return 57;
    rustshot_movie_subtitle_mask(true);
    if (v.active || v.observation || !v.overlay.hidden || v.overlay.stringValue.length) return 58;
    rustshot_movie_subtitle_mask(false);
    [v start:[RSGSubtitleFile hold:vtt]];
    if (!movieProbeWait(s,loaded) || !v.active || v.overlay.hidden) return 59;
    return 0;
}

static int movieProbeControls(RSGMovieProbe *s) {
    if (s.window.visible || !(s.window.styleMask & NSWindowStyleMaskResizable) ||
        !(s.window.collectionBehavior & NSWindowCollectionBehaviorFullScreenPrimary) ||
        ![s.timeline isKindOfClass:RSGMovieTimeline.class] || !s.timeline.continuous ||
        s.transportButtons.count != 6) return 70;
    for (NSButton *b in s.transportButtons) {
        if (!b.enabled || b.target != s || b.action != @selector(transportClick:) ||
            !b.toolTip.length || NSIntersectsRect(b.frame,s.timeline.frame) ||
            NSIntersectsRect(b.frame,s.timeLabel.frame)) return 71;
    }
    for (NSView *v in s.controlsView.subviews) {
        if (!NSContainsRect(s.controlsView.bounds,v.frame)) return 72;
    }
    for (NSString *token in @[@"l",@"g",@"h",@"s",@"c",@" "])
        if (movieProbeKey(s,[token characterAtIndex:0],0,NO)) return 73;
    for (NSNumber *flag in @[@(NSEventModifierFlagOption),@(NSEventModifierFlagShift),
                            @(NSEventModifierFlagCommand),@(NSEventModifierFlagControl)])
        if (movieProbeKey(s,NSRightArrowFunctionKey,flag.unsignedIntegerValue,NO)) return 74;
    s.focused = NO;
    if (movieProbeKey(s,'f',0,NO)) return 75;
    s.focused = YES;
    s.writing = [RSGifJob new];
    if (movieProbeKey(s,'n',0,NO)) return 76;
    s.writing = nil;
    if (movieProbeKey(s,'n',0,YES) || movieProbeKey(s,'f',0,YES) ||
        !movieProbeKey(s,'f',0,NO) || !s.movieFullScreen) return 77;
    NSSize original = s.window.contentView.bounds.size;
    [s.window setContentSize:NSMakeSize(1010,694)];
    [s layoutMovie];
    if (s.movieCanvas.frame.size.width <= 708 || s.timeline.frame.size.width <= 328 ||
        !NSContainsRect(s.movieCanvas.frame,s.subtitles.overlay.frame) ||
        ![s.layer.videoGravity isEqual:AVLayerVideoGravityResizeAspect] ||
        s.subtitles.overlay.hidden || ![s.subtitles.overlay.stringValue isEqual:@"First\nA & B"] ||
        fabs(NSMidX(s.controlsView.frame)-NSMidX(s.window.contentView.bounds)) > .51 ||
        NSIntersectsRect(s.timeline.frame,s.timeLabel.frame) || s.window.visible) return 78;
    [s.window setContentSize:original];
    [s layoutMovie];
    NSEventModifierFlags fn = NSEventModifierFlagFunction;
    if (!movieProbeKey(s,27,0,NO) || s.movieFullScreen ||
        !movieProbeKey(s,NSF11FunctionKey,fn,NO) || !s.movieFullScreen ||
        !movieProbeKey(s,'f',0,NO) || s.movieFullScreen) return 79;

    // Cancel the initial frame lookup before any worker completion can
    // install a timestamp. A fresh N uses the source's actual 90 kHz PTS.
    if (!movieProbeKey(s,'n',0,NO) || !s.frameRead || !s.seeking) return 80;
    s.focused = NO;
    [s windowDidResignKey:nil];
    s.focused = YES;
    [s windowDidBecomeKey:nil];
    if (!movieProbeWait(s,^BOOL{ return !rsgMovieReadingStep; }) ||
        s.frameRead || s.seeking || s.wantsPlay || s.frameTimes.count) return 81;
    if (!movieProbeKey(s,'n',0,NO) || !movieProbeWait(s,^BOOL{ return !s.seeking; }) ||
        s.seekTarget != gifTicks(gifFixtureTime(1)) || s.wantsPlay || s.player.rate ||
        fabs(CMTimeGetSeconds(s.player.currentTime)-.2) > .02 || !s.frameTimes.count) return 82;
    int64_t end = gifTicks(s.player.currentItem.duration);
    if (!movieProbeKey(s,NSRightArrowFunctionKey,fn,NO) || s.seekTarget != end-1 ||
        !movieProbeKey(s,NSLeftArrowFunctionKey,fn,YES) || s.seekTarget ||
        !movieProbeWait(s,^BOOL{ return !s.seeking; }) || CMTimeGetSeconds(s.player.currentTime) > .05)
        return 83;
    if (!movieProbeKey(s,NSEndFunctionKey,fn,NO) || !movieProbeWait(s,^BOOL{ return !s.seeking; }) ||
        s.seekTarget != end-1 || CMTimeGetSeconds(s.player.currentTime) < .9) return 84;
    NSButton *start = s.transportButtons.firstObject;
    if (![start sendAction:start.action to:start.target] || !movieProbeWait(s,^BOOL{ return !s.seeking; }) ||
        s.seekTarget || s.wantsPlay || CMTimeGetSeconds(s.player.currentTime) > .05) return 85;

    [s togglePlay:s.play];
    if (![s beginTimeDrag] || !s.resumeAfterDrag || s.wantsPlay || s.player.rate) return 86;
    s.timeline.doubleValue = .2;
    [s scrub:s.timeline];
    s.timeline.doubleValue = .4;
    [s scrub:s.timeline];
    [s endTimeDrag];
    if (s.draggingTime || s.seekTarget != llround(.4*end) ||
        !movieProbeWait(s,^BOOL{ return !s.seeking && s.wantsPlay && s.player.rate > 0; })) return 87;
    if (![s beginTimeDrag]) return 88;
    s.timeline.doubleValue = .2;
    [s scrub:s.timeline];
    s.focused = NO;
    [s windowDidResignKey:nil];
    s.focused = YES;
    [s endTimeDrag];
    [s windowDidBecomeKey:nil];
    if (s.seeking || s.wantsPlay || s.player.rate || s.draggingTime ||
        !movieProbeKey(s,NSHomeFunctionKey,fn,NO) ||
        !movieProbeWait(s,^BOOL{ return !s.seeking; }) || s.player.rate ||
        CMTimeGetSeconds(s.player.currentTime) > .05) return 89;
    return 0;
}

#import "macos_movie_preview_smoke.h"

int rustshot_movie_playback_smoke(void) {
    if (!NSThread.isMainThread || movieSession || gifSession || rustshot_movie_busy()) return 1;
    @autoreleasepool {
        char directory[] = "/private/tmp/eaclip-playback-XXXXXX";
        if (!mkdtemp(directory)) return 2;
        NSURL *root = [NSURL fileURLWithPath:[NSString stringWithUTF8String:directory] isDirectory:YES];
        NSURL *input = [root URLByAppendingPathComponent:@"silent.mp4"];
        int dir = gLocal(root.path,YES);
        RSGMovieProbe *s = [RSGMovieProbe new];
        BOOL wasMasked = rsgSubtitleMasked;
        @try {
            // Check both a silent AAC track and a video with no audio track.
            NSString *snapshot = NSProcessInfo.processInfo.environment[@"EACLIP_MOVIE_PREVIEW_PNG"];
            if (dir < 0 || !movieFixture(input,NO,snapshot.length ? movieProbeScene : NULL)) return 3;
            int sound = movieProbeSound([root URLByAppendingPathComponent:@"with-audio.mp4"]);
            if (sound) return sound;
            s.entry = rsgVideoEntry(input);
            s.file = rsgHoldMovie(s.entry);
            if (!s.file) return 4;
            movieSession = s;
            [s open];
            s.focused = YES;
            if (!movieProbeWait(s,^BOOL{ return s.ready; })) return 5;
            if (s.window.isVisible || !s.speed.enabled || !s.loopButton.enabled || s.volume.enabled ||
                s.hasAudio || s.mute.enabled || ![s.mute.title isEqual:gifText(@"无音轨",@"No Audio")] ||
                s.loopButton.state != NSControlStateValueOff || s.speed.numberOfItems != 5 ||
                s.selectedSpeed != 1 || s.wantsPlay || s.player.rate) return 6;
            for (NSView *v in s.window.contentView.subviews)
                if (!NSContainsRect(s.window.contentView.bounds,v.frame)) return 7;
            int subtitle = movieProbeSubtitles(s,root,dir);
            if (subtitle) return subtitle;
            int transport = movieProbeControls(s);
            if (transport) return transport;
            if (snapshot.length) {
                int saved = movieProbePNG(s,root,dir,snapshot);
                if (saved) return saved;
            }
            float initial = s.player.volume;
            s.volume.integerValue = 25;
            [s changeVolume:s.volume];
            [s toggleMute:s.mute];
            if (s.player.muted || s.player.volume != initial || s.player.rate) return 28;
            NSArray<NSNumber *> *rates = @[@0.5,@1,@1.25,@1.5,@2];
            for (NSUInteger i=0; i<rates.count; ++i) {
                [s.speed selectItemAtIndex:i];
                [s changeSpeed:s.speed];
                if (s.player.rate || s.wantsPlay || s.selectedSpeed != rates[i].floatValue) return 11;
            }
            s.loopButton.state = NSControlStateValueOn;
            [s changeLoop:s.loopButton];
            [s togglePlay:s.play];
            // A real end must rewind and make forward progress on the second pass.
            if (!movieProbeWait(s,^BOOL{
                return s.completions > 0 && !s.seeking && s.wantsPlay && s.player.rate == 2 &&
                       CMTimeGetSeconds(s.player.currentTime) > .05;
            })) return 12;
            NSUInteger loops = s.completions;
            s.loopButton.state = NSControlStateValueOff;
            [s changeLoop:s.loopButton];
            if (!movieProbeWait(s,^BOOL{ return s.completions > loops && s.reachedEnd && !s.wantsPlay; })) return 13;
            // Revoke the pending play-from-start before the main queue can
            // deliver the seek completion. Regaining focus must not play.
            [s togglePlay:s.play];
            if (!s.seeking || !s.wantsPlay) return 14;
            s.focused = NO;
            [s windowDidResignKey:nil];
            s.focused = YES;
            [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.1]];
            if (s.seeking || s.wantsPlay || s.player.rate) return 15;
            s.timeline.doubleValue = .25;
            [s scrub:s.timeline];
            if (!movieProbeWait(s,^BOOL{ return !s.seeking; }) || s.wantsPlay || s.player.rate ||
                s.reachedEnd || !(CMTimeGetSeconds(s.player.currentTime) > .1)) return 16;
            [s.speed selectItemAtIndex:0];
            [s changeSpeed:s.speed];
            [s togglePlay:s.play];
            if (!movieProbeWait(s,^BOOL{ return s.player.rate == .5; })) return 17;
            [s.speed selectItemAtIndex:2];
            [s changeSpeed:s.speed];
            if (!movieProbeWait(s,^BOOL{ return s.player.rate == 1.25; })) return 18;
            [s togglePlay:s.play];
            if (s.wantsPlay || s.player.rate || s.playbackEnd) return 19;
            [s togglePlay:s.play];
            rsgPauseMovie();
            if (s.wantsPlay || s.player.rate || s.playbackEnd) return 20;
            if (!s.againButton.hidden || s.again || s.againButton.enabled) return 30;
            __block RSGRecordingCurrent check = nil;
            __block int requests = 0;
            RSGRecordAgain repeat = ^NSString *(RSGRecordingCurrent current) {
                ++requests;
                check = [current copy];
                return nil;
            };
            [s offerRecordAgain:repeat];
            [s languageChanged:nil];
            if (s.againButton.hidden || !s.againButton.enabled || !s.againButton.title.length ||
                NSIntersectsRect(s.status.frame,s.againButton.frame) ||
                s.againButton.action != @selector(recordAgain:) || s.againButton.target != s) return 31;
            s.focused = NO;
            [s recordAgain:s.againButton];
            s.focused = YES;
            s.writing = [RSGifJob new];
            [s recordAgain:s.againButton];
            s.writing = nil;
            if (requests || ![s.againButton sendAction:s.againButton.action to:s] ||
                requests != 1 || !check || !check() || s.wantsPlay || s.player.rate) return 32;
            RSGRecordingCurrent retired = check;
            rsgRetireRecordAgain();
            [s recordAgain:s.againButton];
            if (!s.againButton.hidden || s.againButton.enabled || retired() || requests != 1) return 33;
            [s offerRecordAgain:repeat];
            [s recordAgain:s.againButton];
            if (requests != 2 || retired() || !check() || !repeatWorkerMatches(retired,NO) ||
                !repeatWorkerMatches(check,YES)) return 34;
            if (renameat(dir,"silent.mp4",dir,"moved.mp4")) return 21;
            if (!repeatWorkerMatches(check,NO)) return 36;
            [s togglePlay:s.play];
            if (!s.stale || s.player || s.play.enabled || s.loopButton.enabled || s.volume.enabled ||
                s.speed.enabled || s.window.isVisible) return 22;
            if (s.subtitles.active || s.subtitles.observation || s.subtitles.overlay.stringValue.length ||
                !s.subtitles.overlay.hidden || s.subtitles.load.enabled) return 60;
            [s recordAgain:s.againButton];
            if (requests != 2 || check() || !s.againButton.hidden || s.againButton.enabled) return 35;
            puts("Record Again preview rejected busy, retired and replaced recordings");
            puts("Movie subtitles checked local SRT and WebVTT, timing, seeking, masking and stale loads.");
            puts("Movie controls checked timeline scrubbing, shortcuts, full-screen layout and real frame timestamps.");
            puts("Movie playback speed, volume, mute and loop checks passed.");
            return 0;
        } @catch (NSException *error) {
            fprintf(stderr,"Movie probe: %s\n",error.reason.UTF8String ?: "AppKit exception");
            return 23;
        } @finally {
            [s dispose];
            [s.window close];
            if (movieSession == s) movieSession = nil;
            rustshot_movie_subtitle_mask(wasMasked);
            if (dir >= 0) {
                unlinkat(dir,"local.srt",0);
                unlinkat(dir,"previous.srt",0);
                unlinkat(dir,"local.vtt",0);
                unlinkat(dir,"bay.vtt",0);
                unlinkat(dir,"large.srt",0);
                unlinkat(dir,"link.srt",0);
                unlinkat(dir,"silent.mp4",0);
                unlinkat(dir,"with-audio.mp4",0);
                unlinkat(dir,"moved.mp4",0);
                close(dir);
            }
            rmdir(directory);
        }
    }
}
#endif

// Use the same descriptor-backed AVURLAsset as the player, but never start
// playback, create a window or consult the user's pasteboard or catalog.
extern BOOL rsgCheckEmbeddedMovie(NSURL *, BOOL (^)(NSDictionary *, AVURLAsset *, id));
int rustshot_gallery_test_video_file_actions(void) {
    @autoreleasepool {
        char path[] = "/private/tmp/eaclip-video-actions-XXXXXX";
        if (!mkdtemp(path)) return 1;
        NSURL *base = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path] isDirectory:YES];
        NSURL *input = [base URLByAppendingPathComponent:@"Video #1.mp4"];
        NSURL *target = [base URLByAppendingPathComponent:@"copy.mp4"];
        NSURL *other = [base URLByAppendingPathComponent:@"other.mp4"];
        NSPasteboard *board = nil;
        int dir = gLocal(base.path,YES);
        @try {
            if (dir < 0 || !gifFixture(input,NO)) return 2;
            NSDictionary *entry = rsgVideoEntry(input);
            NSFileHandle *file = rsgHoldMovie(entry);
            if (!file || !rsgHeldMovieCurrent(entry,file) || !sameMovie(entry,rsgVideoEntry(input))) return 3;
            if (!rsgCheckEmbeddedMovie(input,^BOOL(NSDictionary *source, AVURLAsset *prepared, id held) {
                RSGifMovie *movie = [RSGifMovie new];
                movie.asset = prepared;
                movie.lease = held;
                return gifLoad(movie,source,[RSGifJob new]) == GifOK && movie.asset == prepared &&
                    movie.lease == held && movie.width == 160 && movie.height == 96;
            })) return 28;
            RSGMovieSession *session = [RSGMovieSession new];
            session.entry = entry;
            if (![session canReuse:entry]) return 25;
            session.failed = YES;
            if ([session canReuse:entry]) return 26;
            session.failed = NO;
            session.stale = YES;
            if ([session canReuse:entry]) return 27;
            NSData *original = [NSData dataWithContentsOfURL:input];
            if (!original.length) return 4;
            __attribute__((objc_precise_lifetime)) id lease = nil;
            AVURLAsset *asset = rsgPlaybackAsset(entry,file,&lease);
            if (!asset || !lease || asset.URL.isFileURL) return 5;
            dispatch_semaphore_t loaded = dispatch_semaphore_create(0);
            [asset loadValuesAsynchronouslyForKeys:@[@"tracks",@"duration"]
                completionHandler:^{ dispatch_semaphore_signal(loaded); }];
            if (gifWait(loaded,[RSGifJob new]) ||
                [asset statusOfValueForKey:@"tracks" error:NULL] != AVKeyValueStatusLoaded ||
                [asset statusOfValueForKey:@"duration" error:NULL] != AVKeyValueStatusLoaded ||
                [asset tracksWithMediaType:AVMediaTypeVideo].count != 1 || gifTicks(asset.duration) <= 0) return 6;
            [asset.resourceLoader setDelegate:nil queue:NULL];
            board = [NSPasteboard pasteboardWithUniqueName];
            [board clearContents];
            if (!board || ![board setString:@"prior" forType:NSPasteboardTypeString]) return 7;
            NSInteger stale = board.changeCount;
            [board clearContents];
            if (![board setString:@"newer" forType:NSPasteboardTypeString]) return 8;
            NSInteger version = board.changeCount;
            if (rsgCopyMovie(board,entry,file,stale) != GCopyChanged || board.changeCount != version ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:@"newer"]) return 9;
            if (rsgCopyMovie(board,entry,file,version) != GCopyDone || board.pasteboardItems.count != 1) return 10;
            NSPasteboardItem *item = board.pasteboardItems.firstObject;
            if (![[item stringForType:NSPasteboardTypeFileURL] isEqual:input.absoluteString] ||
                ![[item stringForType:@"cc.alinko.eaclip.internal"] isEqual:@"1"] ||
                [item.types containsObject:NSPasteboardTypePNG]) return 11;
            struct stat parent;
            if (!newMovieTarget(target,entry,&parent) || newMovieTarget(input,entry,&parent) ||
                newMovieTarget([base URLByAppendingPathComponent:@"wrong.mov"],entry,&parent)) return 12;
            RSGifJob *copy = [RSGifJob new];
            copy.deadline = 0;
            if (gifProceed(copy) != GifTimeout) return 24;
            copy.destinationFolder = parent;
            __block uint32_t done = 0;
            if (copyMovieFile(entry,file,target,copy,^(uint32_t progress,uint32_t total) {
                done = progress;
            }) || done != 100 || gifProceed(copy) != GifOK || !gifPublishedCurrent(copy,target) ||
                ![[NSData dataWithContentsOfURL:target] isEqualToData:original] ||
                ![[NSData dataWithContentsOfURL:input] isEqualToData:original]) return 13;
            if (copyMovieFile(entry,file,input,[RSGifJob new],nil) != GifExists ||
                copyMovieFile(entry,file,target,[RSGifJob new],nil) != GifExists ||
                ![[NSData dataWithContentsOfURL:input] isEqualToData:original]) return 14;
            RSGifMovie *saved = [RSGifMovie new];
            if (gifLoad(saved,rsgVideoEntry(target),[RSGifJob new]) || saved.width != 160 ||
                saved.height != 96 || sameMovie(saved.entry,entry)) return 15;
            RSGifJob *stop = [RSGifJob new];
            if (copyMovieFile(entry,file,other,stop,^(uint32_t progress,uint32_t total) {
                [stop cancel];
            }) != GifCancel || stop.published || !newMovieTarget(other,entry,&parent)) return 16;
            if (symlinkat("copy.mp4",dir,"other.mp4") ||
                copyMovieFile(entry,file,other,[RSGifJob new],nil) != GifExists ||
                unlinkat(dir,"other.mp4",0)) return 17;
            NSURL *nested = [base URLByAppendingPathComponent:@"out/another.mp4"];
            if (mkdirat(dir,"out",0700) || !newMovieTarget(nested,entry,&parent)) return 18;
            RSGifJob *swapped = [RSGifJob new];
            swapped.destinationFolder = parent;
            if (renameat(dir,"out",dir,"moved") || mkdirat(dir,"out",0700) ||
                copyMovieFile(entry,file,nested,swapped,nil) != GifDestinationChanged ||
                swapped.published || !newMovieTarget(nested,entry,&parent)) return 19;
            __block BOOL replaced = NO;
            RSGifJob *job = [RSGifJob new];
            RSGifCode code = copyMovieFile(entry,file,other,job,^(uint32_t progress,uint32_t total) {
                if (!replaced) replaced = !renameat(dir,"Video #1.mp4",dir,"old.mp4") &&
                    [original writeToURL:input options:NSDataWritingWithoutOverwriting error:NULL];
            });
            if (!replaced || code != GifChanged || job.published || !newMovieTarget(other,entry,&parent) ||
                rsgHeldMovieCurrent(entry,file) || rsgHoldMovie(entry) || sameMovie(entry,rsgVideoEntry(input)))
                return 20;
            version = board.changeCount;
            if (rsgCopyMovie(board,entry,file,version) != GCopyFailed || board.changeCount != version ||
                ![[NSData dataWithContentsOfURL:target] isEqualToData:original]) return 21;
            if ([NSFileManager.defaultManager contentsOfDirectoryAtPath:base.path error:NULL].count != 5)
                return 22;
            return 0;
        } @catch (NSException *error) { return 23; }
        @finally {
            [board releaseGlobally];
            if (dir >= 0) {
                unlinkat(dir,"Video #1.mp4",0);
                unlinkat(dir,"old.mp4",0);
                unlinkat(dir,"copy.mp4",0);
                unlinkat(dir,"other.mp4",0);
                unlinkat(dir,"out/another.mp4",0);
                unlinkat(dir,"moved/another.mp4",0);
                unlinkat(dir,"out",AT_REMOVEDIR);
                unlinkat(dir,"moved",AT_REMOVEDIR);
                close(dir);
            }
            rmdir(path);
        }
    }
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
        RSGifMovie *longCapture = [RSGifMovie new];
        longCapture.duration = 31 * GIFClock;
        longCapture.width = longCapture.height = 1280;
        RSGifRange direct = recordingRange(longCapture,0,64);
        RSGifPlan budget = gifPlan(longCapture,direct);
        if (direct.end != 30 * GIFClock || budget.frames != 300 ||
            !budget.side || (uint64_t)budget.side*budget.side*budget.frames > 40000000) return 160;
        longCapture.duration = GIFClock;
        if (direct.colors != 64 || recordingRange(longCapture,0,256).side != RSGRecordSide ||
            recordingRange(longCapture,0,32).side) return 161;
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
            RSGifRange range = {gifTicks(preview.times[1].CMTimeValue),gifTicks(preview.times[4].CMTimeValue),5,128,128};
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
                if (done == finished+1 && total == 6) finished = done;
            });
            if (code) return 20+code;
            if (finished != 6 || !gifPublishedCurrent(job,output)) return 30;
            NSData *data = [NSData dataWithContentsOfURL:output];
            if (data.length < 13 || (((const uint8_t *)data.bytes)[10] & 0x87) != 0x86) return 43;
            int check = gifSampleColors(data);
            if (check) return check;
            if (gifExport(movie,range,output,[RSGifJob new],nil) != GifExists ||
                ![[NSData dataWithContentsOfURL:output] isEqualToData:data]) return 32;
            RSGifJob *stop = [RSGifJob new];
            if (gifExport(movie,range,cancelled,stop,^(uint32_t done, uint32_t total) {
                if (done == 4) [stop cancel];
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
