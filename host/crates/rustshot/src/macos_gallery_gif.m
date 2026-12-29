// One verified local MP4 at a time. Only the final, exclusive rename commits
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
    GifDestinationChanged
};

static NSString *gifText(NSString *zh, NSString *en) {
    return [NSLocale.preferredLanguages.firstObject hasPrefix:@"zh"] ? zh : en;
}

static NSString *gifMessage(RSGifCode code) {
    switch (code) {
        case GifSource: return gifText(@"请选择本机 MP4，最大 512 MB、6 小时。", @"Choose a local MP4 up to 512 MB and 6 hours.");
        case GifLimit: return gifText(@"请缩短片段或降低帧率、最长边。上限 30 秒、300 帧、总计 6400 万像素。",
            @"Shorten the clip or reduce FPS or size. Use up to 30 s, 300 frames and 64 MP total.");
        case GifDecode: return gifText(@"无法解码所选画面。请尝试其他时间或文件。", @"Could not decode the selected frame. Try a different time or file.");
        case GifWrite: return gifText(@"无法保存。请检查本地文件夹权限，GIF 最大 64 MB。", @"Could not save locally. Check permissions and the 64 MB GIF limit.");
        case GifExists: return gifText(@"文件已存在，请换一个文件名。", @"File exists. Choose another name.");
        case GifCancel: return gifText(@"已取消，未写入目标文件。", @"Cancelled. No destination file was written.");
        case GifChanged: return gifText(@"源文件已变化，请重新添加到图库。", @"Source changed. Add it to the gallery again.");
        case GifTimeout: return gifText(@"转换超时，请缩短片段。", @"Timed out. Try a shorter clip.");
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
@property(nonatomic) int64_t first, duration, frameStep;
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
    AVURLAsset *asset = rsgMP4Asset(entry,&lease);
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
    float rate = track.nominalFrameRate;
    movie.frameStep = isfinite(rate) && rate >= 1 && rate <= 240 ? llround(GIFClock/rate) : GIFClock/30;
    movie.duration = duration;
    movie.width = (uint32_t)w;
    movie.height = (uint32_t)h;
    return rsgMP4Current(entry) ? GifOK : GifChanged;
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
    g.maximumSize = CGSizeMake(side,side);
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

static RSGifCode gifFrame(RSGifFrames *frames, int64_t tick, RSGifJob *job,
                          id *pixels, int64_t *displayTime) {
    if (tick < frames.from || tick >= frames.until) {
        RSGifCode loaded = gifReadTimes(frames,tick,job);
        if (loaded) return loaded;
    }
    NSArray<NSValue *> *times = frames.times;
    NSUInteger lo = 0, hi = times.count;
    while (lo < hi) {
        NSUInteger mid = lo + (hi-lo)/2;
        if (gifTicks(times[mid].CMTimeValue) <= tick) lo = mid+1;
        else hi = mid;
    }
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
} RSGifSink;

static size_t gifWriteBytes(void *context, const void *bytes, size_t length) {
    RSGifSink *sink = context;
    if (sink->error) return 0;
    sink->error = gifProceed((__bridge RSGifJob *)sink->job);
    if (!sink->error && length > GIFMaxBytes-sink->bytes) sink->error = GifWrite;
    if (sink->error) return 0;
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
    RSGifSink sink = {fd,0,(__bridge void *)job,GifOK};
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

static BOOL gifVerified(int fd, uint32_t frames) {
    struct stat s;
    if (fstat(fd,&s) || s.st_size <= 0 || s.st_size > GIFMaxBytes) return NO;
    NSMutableData *data = [NSMutableData dataWithLength:(NSUInteger)s.st_size];
    if (pread(fd,data.mutableBytes,data.length,0) != s.st_size) return NO;
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data,NULL);
    if (!src) return NO;
    BOOL valid = CGImageSourceGetStatus(src) == kCGImageStatusComplete &&
        CGImageSourceGetCount(src) == frames && CGImageSourceGetType(src) &&
        CFEqual(CGImageSourceGetType(src),CFSTR("com.compuserve.gif"));
    CFRelease(src);
    return valid;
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

static RSGifCode gifExport(RSGifMovie *movie, RSGifRange range, NSURL *url, RSGifJob *job,
                           RSGifProgress progress) {
    RSGifPlan plan = gifPlan(movie,range);
    if (!plan.frames) return GifLimit;
    if (!url.isFileURL || (url.host.length && ![url.host.lowercaseString isEqual:@"localhost"]) ||
        !gPathOK(url.path) || ![url.pathExtension.lowercaseString isEqual:@"gif"])
        return GifWrite;
    if (!rsgMP4Current(movie.entry)) return GifChanged;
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
        RSGifCode code = gifEncode(movie,range,plan,fd,job,progress);
        if (code) return code;
        if (fsync(fd) || !gifVerified(fd,plan.frames)) return GifWrite;
        if (!rsgMP4Current(movie.entry)) return GifChanged;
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
@property(nonatomic,strong) NSButton *play, *save, *cancel;
@property(nonatomic,strong) NSPopUpButton *fps, *side;
@property(nonatomic,strong) NSProgressIndicator *progress;
@property(nonatomic,strong) NSTimer *timer;
@property(nonatomic,strong) NSSavePanel *panel;
@property(nonatomic) int64_t shown, wanted, start, end;
@property(nonatomic) BOOL closeWhenDone;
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
    _save.enabled = enabled && _shown >= 0 && !_reading && !_timer && gifPlan(_movie,self.range).frames;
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
        (double)(_end-_start)/GIFClock,plan.frames] : gifMessage(GifLimit);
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
            @try { code = gifFrame(preview,requested,job,&pixels,&shown); } @catch (NSException *error) {}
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
- (void)previous:(id)sender { [self pause]; [self seek:_wanted-_movie.frameStep]; }
- (void)nextFrame:(id)sender { [self pause]; [self seek:_wanted+_movie.frameStep]; }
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
    if (url.isFileURL && [url.pathExtension.lowercaseString isEqual:@"gif"] && gPathOK(url.path)) {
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
        userInfo:@{NSLocalizedDescriptionKey:gifText(@"请选择本机文件夹中的新 GIF 文件名。",@"Choose a new GIF filename in a local folder.")}];
    return NO;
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
                RSGifCode status = code;
                if (!status && !gifPublishedCurrent(job,target)) status = GifDestinationChanged;
                if (!status) {
                    struct stat s = job.outputIdentity;
                    rustshot_gallery_saved_if_current(target,(uint64_t)s.st_dev,(uint64_t)s.st_ino);
                }
                self.writing = nil;
                self.progress.doubleValue = status ? 0 : 1;
                [self controls];
                if (self.closeWhenDone) { [self.window close]; return; }
                self.status.stringValue = status ? gifMessage(status) : [NSString stringWithFormat:
                    gifText(@"已保存到 %@",@"Saved to %@"),target.path];
                self.status.toolTip = self.status.stringValue;
            });
        }
    });
}
- (void)saveClip:(id)sender {
    if (_panel || _writing || !_movie || _reading || _timer) return;
    RSGifRange range = self.range;
    if (!gifPlan(_movie,range).frames) { [self settings:nil]; return; }
    _panel = [NSSavePanel savePanel];
    _panel.allowedContentTypes = @[UTTypeGIF];
    _panel.delegate = self;
    NSString *stem = [[_movie.entry[@"path"] lastPathComponent] stringByDeletingPathExtension];
    _panel.nameFieldStringValue = [stem stringByAppendingString:@"-clip.gif"];
    [self controls];
    [_panel beginSheetModalForWindow:_window completionHandler:^(NSModalResponse result) {
        NSURL *target = self.panel.URL;
        self.panel = nil;
        if (gifSession != self) return;
        if (result == NSModalResponseOK && target.isFileURL) [self exportTo:target range:range];
        else [self controls];
    }];
}
- (void)cancel:(id)sender {
    if (!_writing) { [_window performClose:nil]; return; }
    [_writing cancel];
    _status.stringValue = gifText(@"正在取消…",@"Cancelling…");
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
    if (gifSession == self) gifSession = nil;
}
- (void)open:(NSDictionary *)entry {
    _window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,720,624)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable
        backing:NSBackingStoreBuffered defer:NO];
    _window.title = [NSString stringWithFormat:@"MP4 → GIF · %@",[entry[@"path"] lastPathComponent]];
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
    NSString *stepTip = gifText(@"按标称帧间隔定位，变帧率视频请核对画面。",@"Step by the nominal frame interval. Check the preview for variable frame rates.");
    [self button:gifText(@"后退",@"Back") frame:NSMakeRect(94,196,86,32) action:@selector(previous:)].toolTip = stepTip;
    [self button:gifText(@"前进",@"Forward") frame:NSMakeRect(178,196,82,32) action:@selector(nextFrame:)].toolTip = stepTip;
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
        return [gifSession.movie.entry isEqual:entry];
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
static BOOL gifFixture(NSURL *url) {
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
            if (!gifFixture(input)) return 3;
            NSDictionary *entry = rsgMP4Entry(input);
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
