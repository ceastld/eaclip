// ScreenCaptureKit owns both the audio/video clock and the MP4 writer.
// All waits are on workers. The AppKit controller never blocks the main queue.
#import <AppKit/AppKit.h>
#import "macos_language.h"
#import <AVFoundation/AVFoundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreVideo/CoreVideo.h>
#import <ImageIO/ImageIO.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import "macos_display_filter.h"
#import "macos_local_file.h"
#import "macos_record_overlay.h"
#import "macos_gallery_gif.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <math.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdio.h>
#include <errno.h>
#include <limits.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/stat.h>

enum {
    MovieOK = 0, MovieUnsupported, MovieThread, MovieAccess, MovieDisplay,
    MoviePath, MovieExists, MovieCodec, MovieStart, MovieTimeout, MovieFailed,
    MovieInvalid, MoviePublish, MovieBusy, MovieIdle, MovieRegionInvalid,
    MovieMicDenied, MovieMicUsage, MovieNoMic, MovieStartupCancelled, MovieOverlayUnavailable,
    MovieExclusionUnavailable, MovieJoin, MovieCleanup, MovieSavedCleanup, MovieChanged, MovieTransition,
    MovieGifFailed, MovieGifCancelled, MovieRepeatExpired
};

const char *rustshot_movie_message(int code) {
    BOOL zh = rsUIIsChinese();
    switch (code) {
        case MovieUnsupported: return zh ? "录屏需要 macOS 15 或更高版本。" :
            "Recording requires macOS 15 or later.";
        case MovieThread: return zh ? "录屏操作所在的线程不正确。" :
            "Recording was called from the wrong thread.";
        case MovieAccess: return zh ? "请在系统设置的“隐私与安全性”中允许 EaClip 录制屏幕，再重新启动应用。" :
            "Allow EaClip to record the screen in System Settings → Privacy & Security, then restart EaClip.";
        case MovieDisplay: return zh ? "所选显示器不可用，请重新选择。" :
            "The selected display is no longer available. Choose another display.";
        case MoviePath: return zh ? "无法创建录屏文件，请选择可写的本地文件夹并核对文件格式。" :
            "Could not create a recording. Choose a writable local folder and check the file format.";
        case MovieExists: return zh ? "目标文件已存在，请换一个文件名。" :
            "That file already exists. Choose another name.";
        case MovieCodec: return zh ? "当前设备无法录制 H.264 格式的 MP4 视频。" :
            "This device cannot record H.264 video in an MP4 file.";
        case MovieStart: return zh ? "ScreenCaptureKit 未能开始录屏。" :
            "ScreenCaptureKit could not start recording.";
        case MovieTimeout: return zh ? "等待系统录屏服务超时。" :
            "The screen recording service timed out.";
        case MovieFailed: return zh ? "录屏中断，请检查屏幕录制权限与磁盘可用空间。" :
            "Recording stopped unexpectedly. Check your screen recording permission and available disk space.";
        case MovieInvalid: return zh ? "未能读取有效视频帧，请延长录制时间后重试。" :
            "No valid frames were found. Try a longer recording.";
        case MoviePublish: return zh ? "无法发布到目标位置，已保留录制文件。" :
            "Could not save to that location. The recording has been kept.";
        case MovieBusy: return zh ? "正在录屏或保存文件，请先结束当前录屏。" :
            "Recording or saving is in progress. Finish the current recording first.";
        case MovieIdle: return zh ? "当前没有正在进行的录屏。" :
            "There is no active recording.";
        case MovieRegionInvalid: return zh ? "录屏选区无效或显示器尺寸已变化，请重新框选。" :
            "The region is invalid or the display size changed. Select the region again.";
        case MovieMicDenied: return zh ? "未取得麦克风权限。请在系统设置的“隐私与安全性”中允许 EaClip 使用麦克风，或取消勾选麦克风。" :
            "Allow EaClip to use the microphone in System Settings → Privacy & Security, or turn off Microphone.";
        case MovieMicUsage: return zh ? "当前程序包缺少麦克风用途声明，无法启用麦克风。" :
            "The app bundle is missing a microphone usage description. Microphone recording is unavailable.";
        case MovieNoMic: return zh ? "没有可用的麦克风，请连接输入设备或取消勾选麦克风。" :
            "No microphone is available. Connect an input device or turn off Microphone.";
        case MovieOverlayUnavailable: return zh ? "无法单独录制标注画布。请重试，或取消勾选实时标注。" :
            "Could not capture the annotation layer separately. Try again or turn off Annotate.";
        case MovieExclusionUnavailable: return zh ? "无法排除 EaClip 窗口，已停止录屏。请打开主窗口后重试。" :
            "Recording stopped because EaClip windows could not be excluded. Open the main window and try again.";
        case MovieJoin: return zh ? "无法合并录屏片段，已保留原始片段。" :
            "Could not merge the recording. The original segments have been kept.";
        case MovieCleanup: return zh ? "未能确认所有临时录屏都已删除，请检查保存目录。" :
            "Some temporary recordings may remain. Check the destination folder.";
        case MovieSavedCleanup: return zh ? "录屏已保存，部分临时片段未能清理。请检查保存目录。" :
            "Recording saved. Some temporary files could not be removed. Check the destination folder.";
        case MovieChanged: return zh ? "保存位置已变化，无法确认录屏文件，请检查目标目录。" :
            "The destination changed. Check the folder to confirm that the recording was saved.";
        case MovieTransition: return zh ? "正在切换录屏状态，暂停或继续未生效。请查看菜单栏状态并重试。" :
            "Recording is changing state. Check the menu bar before trying to pause or resume again.";
        case MovieGifFailed: return zh ? "未能保存 GIF，请检查本地保存位置或缩短录制时间。" :
            "Could not save the GIF. Check the destination or try a shorter recording.";
        case MovieRepeatExpired: return zh ? "原视频或预览已变化，请重新选择录制范围。" :
            "The original recording or preview changed. Select the recording area again.";
        default: return zh ? "系统录屏服务出错。" :
            "The screen recording service encountered an error.";
    }
}

typedef struct {
    bool enabled;
    CGRect selection;
    CGSize imageSize;
} MovieRegion;

// A display ID can be reassigned after reconnecting a monitor. Scope reuse
// to the same physical display, desktop position, orientation and scale.
typedef struct {
    uint32_t display;
    CFUUIDBytes uuid;
    CGRect bounds;
    size_t width, height;
    double rotation;
} MovieScreen;

static MovieScreen movieScreenState(uint32_t display) {
    if (!display || !CGDisplayIsOnline(display) || !CGDisplayIsActive(display)) return (MovieScreen){0};
    CFUUIDRef uuid = CGDisplayCreateUUIDFromDisplayID(display);
    if (!uuid) return (MovieScreen){0};
    MovieScreen result = {.display=display,.uuid=CFUUIDGetUUIDBytes(uuid),
        .bounds=CGDisplayBounds(display),.rotation=CGDisplayRotation(display)};
    CFRelease(uuid);
    CGDisplayModeRef mode = CGDisplayCopyDisplayMode(display);
    if (!mode) return (MovieScreen){0};
    result.width = CGDisplayModeGetPixelWidth(mode);
    result.height = CGDisplayModeGetPixelHeight(mode);
    CGDisplayModeRelease(mode);
    return result;
}

static BOOL validMovieScreen(MovieScreen screen) {
    CFUUIDBytes empty = {0};
    return screen.display && screen.width && screen.height && isfinite(screen.rotation) &&
        !CGRectIsEmpty(screen.bounds) && memcmp(&screen.uuid,&empty,sizeof empty) != 0;
}

static BOOL sameMovieScreen(MovieScreen expected, MovieScreen current) {
    return validMovieScreen(expected) && expected.display == current.display &&
        !memcmp(&expected.uuid,&current.uuid,sizeof expected.uuid) &&
        CGRectEqualToRect(expected.bounds,current.bounds) && expected.rotation == current.rotation &&
        expected.width == current.width && expected.height == current.height;
}

typedef struct {
    MovieRegion region;
    int fps, shortSide, startDelay;
    uint32_t gifColors;
    bool systemAudio, microphone, cursor, annotate, gif;
    CGWindowID inkWindow;
    CGSize expectedPixels;
    MovieScreen lockedScreen;
} MovieOptions;

// Wire layout of RecordingDefaults. No audio choices, path, region or screen
// identity are supplied by a saved profile. Keep the hidden MP4 choices intact
// until the final format is confirmed, even when the initial selection is GIF.
typedef struct {
    uint32_t fps, shortSide, delay, gifColors;
    bool showCursor, gif, annotate;
} RSRDefaults;
extern RSRDefaults rustshot_record_defaults(bool interactive);
extern int32_t rustshot_record_choice(int32_t kind, size_t index);
#ifdef RUSTSHOT_SMOKE
extern bool rustshot_record_defaults_fixture(const uint8_t *, size_t, RSRDefaults *);
#endif
enum { RSRFrameRate, RSRShortSide, RSRDelay, RSRColor };

static MovieOptions movieFromDefaults(RSRDefaults value) {
    return (MovieOptions){.fps=(int)value.fps, .shortSide=(int)value.shortSide,
        .startDelay=(int)value.delay, .gifColors=value.gifColors, .cursor=value.showCursor,
        .gif=value.gif, .annotate=value.annotate};
}

static MovieOptions movieDefaults(void) {
    return movieFromDefaults(rustshot_record_defaults(false));
}

static NSString *movieText(NSString *zh, NSString *en) {
    return rsUIIsChinese() ? zh : en;
}

static int movieDelay(NSInteger index) {
    return index < 0 ? -1 : rustshot_record_choice(RSRDelay,(size_t)index);
}

static int movieCountdownLeft(int seconds, NSTimeInterval since, NSTimeInterval now) {
    if (seconds <= 0 || seconds > 10 || !isfinite(since) || !isfinite(now) || now < since)
        return -1;
    // Compare the clock with each absolute boundary. At a change in the
    // clock's floating-point precision (since + 3) - since can be < 3.
    for (int tick = 1; tick <= seconds; ++tick) {
        if (now < since + tick) return seconds - tick + 1;
    }
    return 0;
}

static NSPopUpButton *movieDelayPicker(NSString *label) {
    NSPopUpButton *picker = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(363,83,97,28) pullsDown:NO];
    for (NSUInteger index = 0; index < 16; ++index) {
        int seconds = movieDelay(index);
        if (seconds < 0) break;
        [picker addItemWithTitle:seconds ?
            [NSString stringWithFormat:movieText(@"%d 秒",@"%d s"),seconds] :
            movieText(@"立即",@"Now")];
    }
    [picker selectItemAtIndex:0];
    picker.accessibilityLabel = label;
    picker.toolTip = movieText(@"授权后倒计时。开始前可以取消，暂停后继续不再倒数。",
        @"Count down after permission is granted. Cancel before recording starts. Resuming skips this delay.");
    return picker;
}

// Apply before any authorization query, not just at the encoder.
static MovieOptions movieFormat(MovieOptions options, BOOL gif) {
    options.gif = gif;
    if (gif) {
        options.systemAudio = options.microphone = false;
        options.shortSide = 720;
        options.fps = RSGRecordFPS;
    }
    return options;
}

// Keep H.264 dimensions even and fit both portrait and landscape screens.
static bool movieSize(double width, double height, double scale, int shortSide,
                      uint32_t *w, uint32_t *h) {
    width *= scale;
    height *= scale;
    if (!isfinite(width) || !isfinite(height) || width < 2 || height < 2 || scale <= 0) return false;
    double longSide = shortSide * 16.0 / 9.0;
    double factor = fmin(1, fmin(longSide / fmax(width, height), shortSide / fmin(width, height)));
    *w = 2 * (uint32_t)floor(width * factor / 2);
    *h = 2 * (uint32_t)floor(height * factor / 2);
    return *w && *h;
}

bool rustshot_movie_size(double width, double height, double scale,
                         uint32_t *w, uint32_t *h) {
    return movieSize(width, height, scale, movieDefaults().shortSide, w, h);
}

static bool validRegion(MovieRegion region) {
    CGRect rect = region.selection;
    CGSize size = region.imageSize;
    return isfinite(size.width) && isfinite(size.height) &&
           rect.origin.x >= 0 && rect.origin.y >= 0 &&
           rect.size.width >= 2 && rect.size.height >= 2 &&
           rect.origin.x + rect.size.width <= size.width &&
           rect.origin.y + rect.size.height <= size.height;
}

static BOOL repeatOptions(MovieOptions captured, MovieScreen screen, int delay, MovieOptions *result) {
    if (captured.gif || !validMovieScreen(screen) ||
        !(captured.expectedPixels.width >= 2 && captured.expectedPixels.height >= 2) ||
        !isfinite(captured.expectedPixels.width) || !isfinite(captured.expectedPixels.height) ||
        (captured.region.enabled && (!validRegion(captured.region) ||
         !CGSizeEqualToSize(captured.region.imageSize,captured.expectedPixels)))) return NO;
    captured.lockedScreen = screen;
    captured.startDelay = delay; // the countdown consumes its own copy before the first frame
    captured.inkWindow = kCGNullWindowID; // no previous drawing surface or marks survive
    *result = captured;
    return YES;
}

static BOOL movieScreenStillValid(MovieOptions options, uint32_t display) {
    return !options.lockedScreen.display ||
        sameMovieScreen(options.lockedScreen,movieScreenState(display));
}

static int configureStream(SCStreamConfiguration *config, MovieOptions options,
                           CGSize displayPoints, double scale) API_AVAILABLE(macos(15.0)) {
    CGSize pixels = CGSizeMake(round(displayPoints.width * scale), round(displayPoints.height * scale));
    if (options.expectedPixels.width && !CGSizeEqualToSize(pixels,options.expectedPixels))
        return MovieRegionInvalid;
    if (options.region.enabled) {
        if (!validRegion(options.region) || !CGSizeEqualToSize(pixels, options.region.imageSize))
            return MovieRegionInvalid;
        // The editor reports top-left pixels on this specific display. SCK
        // needs top-left display-local points, not AppKit global coordinates.
        CGRect crop = options.region.selection;
        double x = displayPoints.width / pixels.width, y = displayPoints.height / pixels.height;
        config.sourceRect = CGRectMake(crop.origin.x * x, crop.origin.y * y,
                                       crop.size.width * x, crop.size.height * y);
        pixels = crop.size;
    }
    uint32_t width, height;
    if (!movieSize(pixels.width, pixels.height, 1, options.shortSide, &width, &height))
        return options.region.enabled ? MovieRegionInvalid : MovieDisplay;
    config.width = width;
    config.height = height;
    config.minimumFrameInterval = CMTimeMake(1, options.fps);
    config.showsCursor = options.cursor;
    config.capturesAudio = options.systemAudio;
    config.excludesCurrentProcessAudio = YES;
    config.captureMicrophone = options.microphone;
    return MovieOK;
}

// Never let a writer truncate the requested path. The private sibling folder
// keeps the final exclusive rename on the same volume.
static int stageMovie(NSURL *target, NSURL **temporary) {
    if (!target.isFileURL || !target.path.isAbsolutePath ||
        ![target.pathExtension.lowercaseString isEqualToString:@"mp4"]) return MoviePath;
    int parent = gLocal(target.URLByDeletingLastPathComponent.path, YES);
    if (parent < 0) return MoviePath;
    close(parent);
    struct stat metadata;
    if (!lstat(target.fileSystemRepresentation, &metadata)) return MovieExists;
    if (errno != ENOENT) return MoviePath;
    NSString *name = [@".eaclip-recording-" stringByAppendingString:NSUUID.UUID.UUIDString];
    NSURL *dir = [target.URLByDeletingLastPathComponent URLByAppendingPathComponent:name isDirectory:YES];
    if (![NSFileManager.defaultManager createDirectoryAtURL:dir withIntermediateDirectories:NO
        attributes:@{NSFilePosixPermissions: @(0700)} error:NULL]) return MoviePath;
    *temporary = [dir URLByAppendingPathComponent:@"recording.mp4"];
    return MovieOK;
}

// GIF output can be on a different volume. Keep the intermediate H.264
// segments out of that folder, including when it is moved or replaced.
static int stageGifMovie(NSURL **temporary) {
    char path[PATH_MAX];
    if (!realpath(NSTemporaryDirectory().fileSystemRepresentation, path)) return MoviePath;
    NSURL *base = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:YES relativeToURL:nil];
    int parent = gLocal(base.path,YES);
    if (parent < 0) return MoviePath;
    NSString *leaf = [@".eaclip-recording-" stringByAppendingString:NSUUID.UUID.UUIDString];
    if (mkdirat(parent,leaf.fileSystemRepresentation,0700)) {
        close(parent);
        return MoviePath;
    }
    int dir = gChild(parent,leaf.fileSystemRepresentation,YES);
    struct stat info;
    BOOL valid = dir >= 0 && !fstat(dir,&info) && info.st_uid == geteuid() && !(info.st_mode & 0077);
    if (dir >= 0) close(dir);
    if (!valid) unlinkat(parent,leaf.fileSystemRepresentation,AT_REMOVEDIR);
    close(parent);
    if (!valid) return MoviePath;
    *temporary = [[base URLByAppendingPathComponent:leaf isDirectory:YES]
                  URLByAppendingPathComponent:@"recording.mp4" isDirectory:NO];
    return MovieOK;
}

// Hold the actual chosen destination directory through the last rename.
static NSFileHandle *gifOutputFolder(NSURL *url, struct stat *folder) {
    if (!url.isFileURL || (url.host.length && ![url.host.lowercaseString isEqual:@"localhost"]) ||
        url.user || url.password || url.port || url.query || url.fragment || !gPathOK(url.path) ||
        ![url.pathExtension.lowercaseString isEqual:@"gif"]) return nil;
    int dir = gLocal(url.URLByDeletingLastPathComponent.path,YES);
    if (dir < 0) return nil;
    struct stat entry;
    if (fstat(dir,folder) ||
        !fstatat(dir,url.lastPathComponent.fileSystemRepresentation,&entry,AT_SYMLINK_NOFOLLOW) ||
        errno != ENOENT) {
        close(dir);
        return nil;
    }
    return [[NSFileHandle alloc] initWithFileDescriptor:dir closeOnDealloc:YES];
}

static BOOL sameMovieFile(const struct stat *a, const struct stat *b) {
    return a->st_ino && a->st_dev == b->st_dev && a->st_ino == b->st_ino;
}

static BOOL discardMovieMatching(NSURL *temporary, const struct stat *directory, const struct stat *file) {
    if (!temporary) return YES;
    NSURL *folder = temporary.URLByDeletingLastPathComponent;
    if (![folder.lastPathComponent hasPrefix:@".eaclip-recording-"] ||
        ![temporary.lastPathComponent isEqual:@"recording.mp4"]) return NO;
    int dir = gLocal(folder.path,YES);
    if (dir < 0) return NO;
    struct stat info;
    if (directory && (fstat(dir, &info) || !sameMovieFile(directory, &info))) {
        close(dir);
        return NO;
    }
    BOOL removed = !fstatat(dir,"recording.mp4",&info,AT_SYMLINK_NOFOLLOW)
        ? (S_ISREG(info.st_mode) && info.st_nlink == 1 && (!file || sameMovieFile(file, &info)) &&
           !unlinkat(dir,"recording.mp4",0))
        : errno == ENOENT && (!file || !file->st_ino);
    close(dir);
    if (removed) rmdir(folder.fileSystemRepresentation);
    return removed;
}

static BOOL discardMovie(NSURL *temporary) {
    return discardMovieMatching(temporary, NULL, NULL);
}

static BOOL movieIdentity(NSURL *url, struct stat *info);
static int publishMovie(NSURL *temporary, NSURL *target, struct stat *published) {
    struct stat staged, final;
    if (!movieIdentity(temporary, &staged)) return MoviePublish;
    if (renamex_np(temporary.fileSystemRepresentation, target.fileSystemRepresentation, RENAME_EXCL))
        return MoviePublish;
    rmdir(temporary.URLByDeletingLastPathComponent.fileSystemRepresentation);
    if (!movieIdentity(target,&final) || staged.st_dev != final.st_dev || staged.st_ino != final.st_ino)
        return MovieChanged;
    if (published) *published = final;
    return MovieOK;
}

// A completed capture request is not proof of a playable movie. Reopen the
// finalized container and require AVFoundation to read a real video sample.
static bool hasVideo(NSURL *url) {
    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block BOOL valid = NO;
    [asset loadTracksWithMediaType:AVMediaTypeVideo
        completionHandler:^(NSArray<AVAssetTrack *> *tracks, NSError *error) {
            if (!error && tracks.count) {
                NSError *readError = nil;
                AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:asset error:&readError];
                NSDictionary *decoded = @{
                    (__bridge NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA)
                };
                AVAssetReaderTrackOutput *output =
                    [AVAssetReaderTrackOutput assetReaderTrackOutputWithTrack:tracks.firstObject
                                                               outputSettings:decoded];
                output.alwaysCopiesSampleData = NO;
                if ([reader canAddOutput:output]) {
                    [reader addOutput:output];
                    if ([reader startReading]) {
                        // Track edits may precede the first visible frame. Verify
                        // decoded pixels instead of assuming the first packet
                        // has a nonempty compressed sample-size table.
                        for (int i = 0; i < 32 && !valid; i++) {
                            CMSampleBufferRef sample = [output copyNextSampleBuffer];
                            if (!sample) break;
                            CVPixelBufferRef frame = CMSampleBufferGetImageBuffer(sample);
                            valid = frame && CVPixelBufferGetWidth(frame) && CVPixelBufferGetHeight(frame);
                            CFRelease(sample);
                        }
                        if (reader.status == AVAssetReaderStatusReading) [reader cancelReading];
                    }
                }
                if (!valid) NSLog(@"EaClip movie validation failed (reader %ld, code %ld)",
                    (long)reader.status, (long)(reader.error ?: readError).code);
            } else {
                NSLog(@"EaClip movie has no video track (code %ld)", (long)error.code);
            }
            dispatch_semaphore_signal(done);
        }];
    return !dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC)) && valid;
}

API_AVAILABLE(macos(15.0))
@interface EaClipMovie : NSObject <SCRecordingOutputDelegate, SCStreamDelegate>
@property(nonatomic, copy) RSGRecordingCurrent repeatCurrent;
@property(nonatomic, strong) NSURL *target;
@property(nonatomic, strong) NSURL *temporary;
@property(nonatomic) CGSize capturedPixels;
- (int)begin:(uint32_t)displayID options:(MovieOptions)options;
- (BOOL)running;
- (int)seal:(BOOL)cancel;
- (int)finish:(BOOL)cancel;
- (BOOL)cancelStartup;
- (BOOL)abortStart;
- (BOOL)bindTemporary:(NSURL *)temporary;
- (BOOL)discardGifInput;
- (void)rememberOutput;
@end

@implementation EaClipMovie {
    SCStream *_stream;
    SCRecordingOutput *_output;
    dispatch_semaphore_t _changed, _contentReady;
    BOOL _started, _streamStarted, _interrupted, _finished, _stopping;
    BOOL _startupCancelled, _submitted;
    struct stat _workingDirectory, _workingFile;
    int _failure;
}

- (instancetype)init {
    if ((self = [super init])) {
        _changed = dispatch_semaphore_create(0);
        _contentReady = dispatch_semaphore_create(0);
    }
    return self;
}

- (BOOL)cancelStartup {
    @synchronized (self) {
        // A live writer belongs to the session even if the main queue has
        // not received the worker's successful start reply yet.
        if (_started) return NO;
        _startupCancelled = YES;
    }
    // Either wait may be pending on the worker. No AppKit or SCStream calls
    // under the state lock, and cancelling never waits on the main thread.
    dispatch_semaphore_signal(_contentReady);
    dispatch_semaphore_signal(_changed);
    return YES;
}

- (BOOL)startupCancelled {
    @synchronized (self) { return _startupCancelled; }
}

- (int)waitForContent:(dispatch_time_t)deadline {
    long timeout = dispatch_semaphore_wait(_contentReady, deadline);
    // A cancellation signal doesn't publish the content query's result.
    // Never inspect its captured variables on this path.
    if ([self startupCancelled]) return MovieStartupCancelled;
    return timeout ? MovieTimeout : MovieOK;
}

- (BOOL)claimStart {
    @synchronized (self) {
        if (_startupCancelled || _submitted) return NO;
        _submitted = YES;
        return YES;
    }
}

- (void)recordingOutputDidStartRecording:(SCRecordingOutput *)output {
    @synchronized (self) { _started = YES; }
    dispatch_semaphore_signal(_changed);
}

- (void)recordingOutputDidFinishRecording:(SCRecordingOutput *)output {
    @synchronized (self) { _finished = YES; }
    dispatch_semaphore_signal(_changed);
}

- (void)recordingOutput:(SCRecordingOutput *)output didFailWithError:(NSError *)error {
    @synchronized (self) { _failure = MovieFailed; }
    dispatch_semaphore_signal(_changed);
}

- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    // System stop controls can end the stream before the MP4 trailer is ready.
    @synchronized (self) { _interrupted = YES; }
    dispatch_semaphore_signal(_changed);
}

- (BOOL)running {
    @synchronized (self) {
        return _started && _streamStarted && !_failure && !_interrupted && !_finished &&
               !_stopping && !_startupCancelled;
    }
}

- (int)waitForStart:(BOOL)start deadline:(dispatch_time_t)deadline {
    for (;;) {
        @synchronized (self) {
            if (start && _startupCancelled) return MovieStartupCancelled;
            if (_failure) return _failure;
            if (start && (_interrupted || _finished)) return MovieStart;
            if (start ? (_started && _streamStarted) : _finished) return MovieOK;
        }
        if (dispatch_semaphore_wait(_changed, deadline)) return MovieTimeout;
    }
}

- (void)stopStream {
    SCStream *stream;
    @synchronized (self) {
        if (_stopping) return;
        _stopping = YES;
        if (!_streamStarted || _interrupted) return;
        stream = _stream;
    }
    [stream stopCaptureWithCompletionHandler:^(NSError *error) {
        if (error) {
            @synchronized (self) {
                if (!self->_finished && !self->_interrupted) self->_failure = MovieFailed;
            }
            dispatch_semaphore_signal(self->_changed);
        }
    }];
}

- (BOOL)bindTemporary:(NSURL *)temporary {
    self.temporary = temporary;
    int directory = gLocal(temporary.URLByDeletingLastPathComponent.path,YES);
    if (directory < 0) return NO;
    int failed = fstat(directory,&_workingDirectory);
    close(directory);
    return !failed;
}

- (int)begin:(uint32_t)displayID options:(MovieOptions)options {
    if (options.gif) options = movieFormat(options, YES);
    if ([self startupCancelled]) return MovieStartupCancelled;
    if (!CGPreflightScreenCaptureAccess()) return MovieAccess;
    if (!displayID) displayID = CGMainDisplayID();
    if (!movieScreenStillValid(options,displayID)) return MovieDisplay;
    dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_SEC);
    __block SCContentFilter *filter = nil;
    // The application or a newly ordered panel can be missing from the
    // WindowServer snapshot. Never substitute a less restrictive filter.
    for (int attempt = 0; attempt < 3 && !filter; ++attempt) {
        if (attempt) usleep(50000);
        if ([self startupCancelled]) return MovieStartupCancelled;
        dispatch_semaphore_t ready = _contentReady;
        __block int query = MovieDisplay;
        [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:NO
            completionHandler:^(SCShareableContent *content, NSError *error) {
                @try {
                    if (error) {
                        query = error.code == SCStreamErrorUserDeclined ? MovieAccess : MovieStart;
                        return;
                    }
                    for (SCDisplay *candidate in content.displays) {
                        if (candidate.displayID != displayID) continue;
                        if (options.annotate) {
                            query = MovieOverlayUnavailable;
                            filter = rustshotMovieOverlayFilter(content, candidate, options.inkWindow);
                        } else {
                            query = MovieExclusionUnavailable;
                            filter = rustshotDisplayFilter(content, candidate);
                        }
                        break;
                    }
                } @catch (NSException *exception) {
                    query = MovieStart;
                } @finally {
                    dispatch_semaphore_signal(ready);
                }
            }];
        int queryResult = [self waitForContent:deadline];
        if (queryResult) return queryResult;
        if (!filter && query != MovieOverlayUnavailable && query != MovieExclusionUnavailable) return query;
    }
    if (!filter) return options.annotate ? MovieOverlayUnavailable : MovieExclusionUnavailable;
    if (options.microphone) {
        if ([AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio] != AVAuthorizationStatusAuthorized)
            return MovieMicDenied;
        if (![AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeAudio]) return MovieNoMic;
    }
    SCStreamConfiguration *config = [SCStreamConfiguration new];
    int configured = configureStream(config, options, filter.contentRect.size, filter.pointPixelScale);
    if (configured) return configured;
    self.capturedPixels = CGSizeMake(round(filter.contentRect.size.width * filter.pointPixelScale),
                                     round(filter.contentRect.size.height * filter.pointPixelScale));
    SCRecordingOutputConfiguration *movie = [SCRecordingOutputConfiguration new];
    if (![movie.availableOutputFileTypes containsObject:AVFileTypeMPEG4] ||
        ![movie.availableVideoCodecTypes containsObject:AVVideoCodecTypeH264]) return MovieCodec;
    if ([self startupCancelled]) return MovieStartupCancelled;
    NSURL *temporary;
    int result = options.gif ? stageGifMovie(&temporary) : stageMovie(self.target, &temporary);
    if (result) return result;
    if (![self bindTemporary:temporary]) return MoviePath;
    if ([self startupCancelled]) return MovieStartupCancelled;
    movie.outputURL = temporary;
    movie.outputFileType = AVFileTypeMPEG4;
    movie.videoCodecType = AVVideoCodecTypeH264;
    _stream = [[SCStream alloc] initWithFilter:filter configuration:config delegate:self];
    _output = [[SCRecordingOutput alloc] initWithConfiguration:movie delegate:self];
    if (!_output || ![_stream addRecordingOutput:_output error:NULL]) return MovieStart;
    SCStream *stream = _stream;
    if (_repeatCurrent && !_repeatCurrent()) return MovieRepeatExpired;
    if (!movieScreenStillValid(options,displayID)) return MovieDisplay;
    if (![self claimStart]) return MovieStartupCancelled;
    [stream startCaptureWithCompletionHandler:^(NSError *error) {
        BOOL late;
        @synchronized (self) {
            if (error) self->_failure = error.code == SCStreamErrorUserDeclined ? MovieAccess : MovieStart;
            else self->_streamStarted = YES;
            late = self->_stopping;
        }
        if (late && !error) [stream stopCaptureWithCompletionHandler:nil];
        dispatch_semaphore_signal(self->_changed);
    }];
    int started = [self waitForStart:YES deadline:deadline];
    if (!started) [self rememberOutput];
    return started;
}

// The writer may initially expose a zero-length file. Bind to its identity,
// never to its changing size. An unknown file cannot be silently discarded.
- (void)rememberOutput {
    int fd = gLocal(self.temporary.path,NO);
    if (fd < 0) return;
    struct stat opened;
    if (!fstat(fd,&opened) && opened.st_nlink == 1) _workingFile = opened;
    close(fd);
}

- (BOOL)discardGifInput {
    if (!self.temporary) return YES;
    struct stat info;
    if (lstat(self.temporary.fileSystemRepresentation,&info) && errno == ENOENT) {
        NSURL *dir = self.temporary.URLByDeletingLastPathComponent;
        if (lstat(dir.fileSystemRepresentation,&info)) return errno == ENOENT;
        return sameMovieFile(&_workingDirectory,&info) && !rmdir(dir.fileSystemRepresentation);
    }
    return discardMovieMatching(self.temporary,&_workingDirectory,_workingFile.st_ino ? &_workingFile : NULL);
}

- (int)seal:(BOOL)cancel {
    [self stopStream];
    int status = [self waitForStart:NO deadline:dispatch_time(DISPATCH_TIME_NOW, 30 * NSEC_PER_SEC)];
    _stream = nil;
    _output = nil;
    if (cancel) return discardMovieMatching(self.temporary,&_workingDirectory,&_workingFile) ? status : MovieCleanup;
    struct stat current;
    if (_workingFile.st_ino && (!movieIdentity(self.temporary,&current) ||
        !sameMovieFile(&_workingFile,&current))) return MovieChanged;
    if (!status && !hasVideo(self.temporary)) status = MovieInvalid;
    if (!status) return MovieOK;
    // Keep nonempty data on disk for manual recovery after disk/encoder errors.
    struct stat info;
    if (lstat(self.temporary.fileSystemRepresentation, &info) || !info.st_size)
        discardMovieMatching(self.temporary,&_workingDirectory,&_workingFile);
    return status;
}

- (int)finish:(BOOL)cancel {
    int status = [self seal:cancel];
    if (status || cancel) return status;
    NSURL *target = self.target;
    struct stat output = {0};
    status = publishMovie(self.temporary, target, &output);
    if (!status) dispatch_async(dispatch_get_main_queue(), ^{
        rustshot_gallery_saved_if_current(target,output.st_dev,output.st_ino);
    });
    return status;
}

- (BOOL)abortStart {
    [self stopStream];
    // If submission won the race, stopStream and the late start callback
    // jointly send one stop. Allow the writer to close before discarding it.
    // Do not extend the normal programmatic startup timeout.
    BOOL closed = YES;
    if (_submitted && [self startupCancelled])
        closed = [self waitForStart:NO deadline:dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)] == MovieOK;
    _stream = nil;
    _output = nil;
    return discardMovieMatching(self.temporary,&_workingDirectory,&_workingFile) && closed;
}
@end

static int startMovie(EaClipMovie *movie, uint32_t display, MovieOptions options) API_AVAILABLE(macos(15.0)) {
    int status;
    @try {
        status = [movie begin:display options:options];
    } @catch (NSException *exception) {
        status = MovieStart;
    }
    if (status && ![movie abortStart]) {
        if (options.gif) [movie discardGifInput];
        return MovieCleanup;
    }
    return status;
}

static int finishMovie(EaClipMovie *movie, BOOL cancel) API_AVAILABLE(macos(15.0)) {
    @try {
        return [movie finish:cancel];
    } @catch (NSException *exception) {
        return MovieFailed;
    }
}

// Programmatic recordings do not have an interactive menu. Keep their slot
// until finalization actually ends, including a detached Recording::drop.
static atomic_uint programmaticMovies;

int rustshot_movie_start(uint32_t display, const char *path, bool audio, void **out) {
    @autoreleasepool {
        if (@available(macOS 15.0, *)) {
            if (NSThread.isMainThread) return MovieThread;
            NSString *name = [NSString stringWithUTF8String:path];
            if (!name.isAbsolutePath) return MoviePath;
            EaClipMovie *movie = [EaClipMovie new];
            movie.target = [NSURL fileURLWithPath:name isDirectory:NO];
            MovieOptions options = movieDefaults();
            options.systemAudio = audio;
            atomic_fetch_add(&programmaticMovies,1);
            int result = startMovie(movie, display, options);
            if (!result) *out = (__bridge_retained void *)movie;
            else atomic_fetch_sub(&programmaticMovies,1);
            return result;
        }
        return MovieUnsupported;
    }
}

bool rustshot_movie_running(void *handle) {
    if (@available(macOS 15.0, *)) return [(__bridge EaClipMovie *)handle running];
    return false;
}

// Consume the retained handle once, including on a wrong-thread call. A
// forgotten handle requests finalization without ever blocking the UI.
int rustshot_movie_finish(void *handle, bool cancel, bool detached) {
    @autoreleasepool {
        if (@available(macOS 15.0, *)) {
            EaClipMovie *movie = (__bridge_transfer EaClipMovie *)handle;
            if (detached || NSThread.isMainThread) {
                dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
                    @autoreleasepool {
                        finishMovie(movie, cancel);
                        atomic_fetch_sub(&programmaticMovies,1);
                    }
                });
                return detached ? MovieOK : MovieThread;
            }
            int result = finishMovie(movie, cancel);
            atomic_fetch_sub(&programmaticMovies,1);
            return result;
        }
        return MovieUnsupported;
    }
}

// Pausing closes the entire capture, including both audio inputs. Keep each
// finalized MP4 private until the user saves or discards the whole session.
@interface RSMoviePart : NSObject
@property(nonatomic, readonly) NSURL *url;
@property(nonatomic, readonly) CMTime duration;
@property(nonatomic, readonly) struct stat identity;
- (instancetype)initWithSealedURL:(NSURL *)url;
- (BOOL)unchanged;
- (BOOL)discard;
@end

static BOOL movieIdentity(NSURL *url, struct stat *info) {
    int fd = gLocal(url.path, NO);
    if (fd < 0) return NO;
    BOOL valid = !fstat(fd, info) && info->st_nlink == 1 && info->st_size > 0;
    close(fd);
    return valid;
}

@implementation RSMoviePart {
    struct stat _identity;
}
- (instancetype)initWithSealedURL:(NSURL *)url {
    if ((self = [super init])) {
        if (!movieIdentity(url, &_identity)) return nil;
        _url = url;
        _duration = [AVURLAsset URLAssetWithURL:url options:nil].duration;
        if (!CMTIME_IS_NUMERIC(_duration) || _duration.value <= 0) return nil;
    }
    return self;
}
- (BOOL)unchanged {
    struct stat s;
    return movieIdentity(_url, &s) && s.st_dev == _identity.st_dev && s.st_ino == _identity.st_ino &&
        s.st_size == _identity.st_size && s.st_mtimespec.tv_sec == _identity.st_mtimespec.tv_sec &&
        s.st_mtimespec.tv_nsec == _identity.st_mtimespec.tv_nsec;
}
- (BOOL)discard {
    return self.unchanged && discardMovieMatching(_url,NULL,&_identity);
}
@end

static BOOL discardParts(NSArray<RSMoviePart *> *parts) {
    BOOL complete = YES;
    for (RSMoviePart *part in parts) {
        if (![part discard]) complete = NO;
    }
    return complete;
}

// A whole-file duration can be correct even if one track stops midway.
// Check that each input track is present throughout the intended interval.
static BOOL movieTrackCovers(AVAssetTrack *track, double start, double end) {
    const double tolerance = .12;
    CMTimeRange range = track.timeRange;
    double first = CMTimeGetSeconds(range.start);
    double last = CMTimeGetSeconds(CMTimeRangeGetEnd(range));
    if (!isfinite(first) || !isfinite(last) || first > start+tolerance || last < end-tolerance ||
        last <= first) return NO;
    for (AVAssetTrackSegment *segment in track.segments) {
        if (![segment isEmpty]) continue;
        CMTimeRange gap = segment.timeMapping.target;
        double a = CMTimeGetSeconds(gap.start), b = CMTimeGetSeconds(CMTimeRangeGetEnd(gap));
        if (!isfinite(a) || !isfinite(b) || MIN(end,b) - MAX(start,a) > tolerance) return NO;
    }
    return YES;
}

// Worker only. Append all tracks of each segment at the accumulated media
// time. Wall time spent paused, opening the next stream or saving is absent.
static int joinMovie(NSArray<RSMoviePart *> *parts, NSURL *output, RSGifJob *job) {
    AVMutableComposition *sequence = [AVMutableComposition composition];
    CMTime cursor = kCMTimeZero;
    NSUInteger audioCount = NSNotFound;
    CGSize size = CGSizeZero;
    for (RSMoviePart *part in parts) {
        if (job.cancelled) return MovieGifCancelled;
        if (!part.unchanged) return MovieJoin;
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:part.url options:nil];
        NSArray<AVAssetTrack *> *video = [asset tracksWithMediaType:AVMediaTypeVideo];
        if (video.count != 1) return MovieJoin;
        if (size.width && !CGSizeEqualToSize(size,video.firstObject.naturalSize)) return MovieJoin;
        size = video.firstObject.naturalSize;
        NSArray<AVAssetTrack *> *audio = [asset tracksWithMediaType:AVMediaTypeAudio];
        if (audioCount != NSNotFound && audioCount != audio.count) return MovieJoin;
        audioCount = audio.count;
        for (AVAssetTrack *track in audio) {
            if (!movieTrackCovers(track,0,CMTimeGetSeconds(part.duration))) return MovieJoin;
        }
        CMTimeRange range = CMTimeRangeMake(kCMTimeZero, part.duration);
        if (![sequence insertTimeRange:range ofAsset:asset atTime:cursor error:NULL]) return MovieJoin;
        cursor = CMTimeAdd(cursor, part.duration);
        if (!CMTIME_IS_NUMERIC(cursor)) return MovieJoin;
    }
    AVAssetExportSession *exporter = [[AVAssetExportSession alloc]
        initWithAsset:sequence presetName:AVAssetExportPresetPassthrough];
    if (![exporter.supportedFileTypes containsObject:AVFileTypeMPEG4]) return MovieJoin;
    exporter.outputFileType = AVFileTypeMPEG4;
    exporter.outputURL = output;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    [exporter exportAsynchronouslyWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
    if (job) {
        NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 120;
        while (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 100*NSEC_PER_MSEC))) {
            if (!job.cancelled && NSProcessInfo.processInfo.systemUptime < deadline) continue;
            [exporter cancelExport];
            dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 5*NSEC_PER_SEC));
            return job.cancelled ? MovieGifCancelled : MovieTimeout;
        }
        if (job.cancelled) return MovieGifCancelled;
    } else if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 600LL*NSEC_PER_SEC))) {
        [exporter cancelExport];
        return MovieTimeout;
    }
    if (exporter.status != AVAssetExportSessionStatusCompleted || !hasVideo(output)) return MovieJoin;
    AVURLAsset *result = [AVURLAsset URLAssetWithURL:output options:nil];
    NSArray<AVAssetTrack *> *audio = [result tracksWithMediaType:AVMediaTypeAudio];
    NSArray<AVAssetTrack *> *video = [result tracksWithMediaType:AVMediaTypeVideo];
    if (video.count != 1 || audio.count != audioCount ||
        !CGSizeEqualToSize(size,video.firstObject.naturalSize) ||
        !movieTrackCovers(video.firstObject,0,CMTimeGetSeconds(cursor)) ||
        !CMTIME_IS_NUMERIC(result.duration) ||
        fabs(CMTimeGetSeconds(CMTimeSubtract(cursor,result.duration))) > .12) return MovieJoin;
    for (AVAssetTrack *track in audio)
        if (!movieTrackCovers(track,0,CMTimeGetSeconds(cursor))) return MovieJoin;
    for (RSMoviePart *part in parts) if (!part.unchanged) return MovieJoin;
    return MovieOK;
}

// A successful video export does not establish that the requested audio
// was actually recorded. Decode a sample on the worker before publication.
// Silent PCM is valid. Never infer a muted microphone from signal levels.
static BOOL movieReadableAudio(NSURL *url) {
    @try {
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
        NSArray<AVAssetTrack *> *tracks = [asset tracksWithMediaType:AVMediaTypeAudio];
        if (!tracks.count) return NO;
        for (AVAssetTrack *track in tracks) {
            AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:asset error:NULL];
            AVAssetReaderTrackOutput *out = [AVAssetReaderTrackOutput
                assetReaderTrackOutputWithTrack:track outputSettings:@{AVFormatIDKey:@(kAudioFormatLinearPCM)}];
            if (![reader canAddOutput:out]) return NO;
            [reader addOutput:out];
            if (![reader startReading]) return NO;
            BOOL found = NO;
            for (int i=0; i<32 && !found; ++i) {
                CMSampleBufferRef sample = [out copyNextSampleBuffer];
                if (!sample) break;
                found = CMSampleBufferGetNumSamples(sample) > 0 && CMSampleBufferGetTotalSampleSize(sample) > 0;
                CFRelease(sample);
            }
            if (reader.status == AVAssetReaderStatusReading) [reader cancelReading];
            if (!found) return NO;
        }
        return YES;
    } @catch (NSException *e) { return NO; }
}

// Even if the device did not deliver an audio track, preserve the video
// and report the missing audio separately from any publication failure.
static int saveParts(NSArray<RSMoviePart *> *parts, NSURL *target, struct stat *published,
                     BOOL *missingAudio) {
    if (missingAudio) *missingAudio = NO;
    if (!parts.count) return MovieInvalid;
    if (parts.count == 1) {
        RSMoviePart *part = parts.firstObject;
        if (!part.unchanged) return MovieJoin;
        BOOL missing = missingAudio && !movieReadableAudio(part.url);
        if (missingAudio && !part.unchanged) return MovieJoin;
        int status = publishMovie(part.url,target,published);
        if (!status && missingAudio) *missingAudio = missing;
        return status;
    }
    NSURL *joined = nil;
    int status = stageMovie(target, &joined);
    if (status) return status;
    @try {
        status = joinMovie(parts, joined, nil);
        BOOL missing = !status && missingAudio && !movieReadableAudio(joined);
        if (!status) status = publishMovie(joined, target, published);
        if (!status) {
            if (missingAudio) *missingAudio = missing;
            joined = nil;
            if (!discardParts(parts)) return MovieSavedCleanup;
        }
        return status;
    } @catch (NSException *exception) {
        return MovieJoin;
    } @finally {
        discardMovie(joined);
    }
}

// GIF sessions own all their intermediate movies. Unlike MP4 recovery,
// conversion failure or cancellation also retires every sealed segment.
static int saveGifParts(NSArray<RSMoviePart *> *parts, NSURL *target, struct stat folder,
                        uint32_t colors, RSGifJob *job, struct stat *published, NSString **failure,
                        void (^progress)(uint32_t, uint32_t)) {
    NSURL *joined = nil;
    RSMoviePart *source = parts.firstObject;
    int status = MovieGifFailed;
    @try {
        if (source && !job.cancelled) {
            if (parts.count > 1) {
                source = nil;
                if (!stageGifMovie(&joined) && !joinMovie(parts,joined,job))
                    source = [[RSMoviePart alloc] initWithSealedURL:joined];
            }
            if (source.unchanged && !job.cancelled) {
                NSString *error = rsgExportRecordingGIF(job,source.url,source.identity,
                                                       target,folder,colors,published,progress);
                if (!error) status = MovieOK;
                else if (failure) *failure = error;
            }
        }
    } @catch (NSException *exception) {
        status = MovieGifFailed;
    }
    BOOL removed = discardParts(parts);
    if (joined && !(source ? [source discard] : discardMovie(joined))) removed = NO;
    if (!removed) return status ? MovieCleanup : MovieSavedCleanup;
    if (status && job.cancelled) return MovieGifCancelled;
    return status;
}

extern bool rustshot_macos_editor_active(void);
bool rustshot_movie_idle(void);

// Never restore a filename, an authorization decision or a running stream.
static NSPopUpButton *movieOptionPicker(int kind, NSRect frame) {
    NSPopUpButton *picker = [[NSPopUpButton alloc] initWithFrame:frame pullsDown:NO];
    for (size_t i=0; i<16; ++i) {
        int value = rustshot_record_choice(kind,i);
        if (value <= 0) break;
        NSString *title = kind == RSRFrameRate ?
            [NSString stringWithFormat:movieText(@"%d 帧/秒",@"%d fps"),value] :
            value == 2160 ? movieText(@"原始尺寸（最高 4K）",@"Original (up to 4K)") :
            [NSString stringWithFormat:@"%dp",value];
        [picker addItemWithTitle:title];
        picker.lastItem.representedObject = @(value);
    }
    picker.accessibilityLabel = kind == RSRFrameRate ? movieText(@"帧率",@"Frame rate") :
        movieText(@"分辨率上限",@"Resolution limit");
    return picker;
}

static BOOL applyMovieChoices(MovieOptions choices, NSPopUpButton *rate, NSPopUpButton *resolution,
                              NSPopUpButton *delay, NSPopUpButton *colors, NSArray<NSButton *> *checks) {
    NSInteger frameRate = [rate indexOfItemWithRepresentedObject:@(choices.fps)];
    NSInteger size = [resolution indexOfItemWithRepresentedObject:@(choices.shortSide)];
    NSInteger color = -1;
    for (NSInteger i=0; i<colors.numberOfItems; ++i) {
        int value = rustshot_record_choice(RSRColor,i);
        if (value <= 0 || [colors itemAtIndex:i].title.intValue != value) return NO;
        if ((uint32_t)value == choices.gifColors) color = i;
    }
    NSInteger wait = 0;
    while (wait < delay.numberOfItems && movieDelay(wait) != choices.startDelay) ++wait;
    if (frameRate < 0 || frameRate >= rate.numberOfItems || size < 0 || size >= resolution.numberOfItems ||
        color < 0 || rustshot_record_choice(RSRColor,colors.numberOfItems) >= 0 ||
        wait >= delay.numberOfItems || checks.count != 4) return NO;
    [rate selectItemAtIndex:frameRate];
    [resolution selectItemAtIndex:size];
    [delay selectItemAtIndex:wait];
    [colors selectItemAtIndex:color];
    BOOL values[] = {choices.systemAudio, choices.microphone, choices.cursor, choices.annotate};
    for (NSUInteger i=0; i<checks.count; ++i)
        checks[i].state = values[i] ? NSControlStateValueOn : NSControlStateValueOff;
    return YES;
}

static BOOL readMovieChoices(MovieOptions *value, NSPopUpButton *rate, NSPopUpButton *resolution,
                             NSPopUpButton *delay, NSPopUpButton *colors, NSArray<NSButton *> *checks) {
    int fps = rustshot_record_choice(RSRFrameRate,rate.indexOfSelectedItem);
    int side = rustshot_record_choice(RSRShortSide,resolution.indexOfSelectedItem);
    int wait = movieDelay(delay.indexOfSelectedItem);
    int palette = rustshot_record_choice(RSRColor,colors.indexOfSelectedItem);
    if (fps <= 0 || side <= 0 || wait < 0 || palette <= 0 || checks.count != 4 ||
        fps != [rate.selectedItem.representedObject intValue] ||
        side != [resolution.selectedItem.representedObject intValue] ||
        palette != colors.titleOfSelectedItem.intValue) return NO;
    value->fps = fps;
    value->shortSide = side;
    value->startDelay = wait;
    value->gifColors = (uint32_t)palette;
    value->systemAudio = checks[0].state == NSControlStateValueOn;
    value->microphone = checks[1].state == NSControlStateValueOn;
    value->cursor = checks[2].state == NSControlStateValueOn;
    value->annotate = checks[3].state == NSControlStateValueOn;
    return YES;
}

static NSString *repeatMessage(MovieOptions options) {
    CGRect crop = options.region.selection;
    NSString *area = options.region.enabled ? [NSString stringWithFormat:
        movieText(@"选区 %.0f, %.0f · %.0f × %.0f 像素",@"Area %.0f, %.0f · %.0f × %.0f px"),
        crop.origin.x,crop.origin.y,crop.size.width,crop.size.height] :
        movieText(@"整个显示器",@"Full display");
    return [area stringByAppendingString:options.microphone ?
        movieText(@"。上次启用了麦克风，请确认本次声音设置。新录屏将另存，不会替换原件。",
                  @". Microphone was on. Review audio before starting. The original video will be kept.") :
        movieText(@"。请确认声音设置并另选文件名，原视频会保留。",
                  @". Review audio and choose a new filename. The original video will be kept.")];
}

// User-initiated UI. AppKit controls and their callbacks stay on the main
// thread. The controller remains busy until the encoder and file are closed.
API_AVAILABLE(macos(15.0))
@interface EaClipRecordMenu : NSObject <NSOpenSavePanelDelegate, EaClipRecordKeyTarget>
- (void)chooseOutput:(uint32_t)displayID region:(MovieRegion)region;
- (MovieScreen)readScreen:(uint32_t)display;
- (BOOL)captureAllowed;
- (void)stop:(id)sender;
- (void)togglePause:(id)sender;
- (int)requestPauseChange;
- (void)startPart;
- (void)confirmRecording;
- (void)sealPartDiscarding:(BOOL)discard;
- (void)finalizeSession;
- (void)complete:(int)status;
@end

#ifdef RUSTSHOT_SMOKE
// Exercise the real controls, countdown and cancellation paths on AppKit's
// main thread. Stop at the capture boundary, with no permission or file I/O.
API_AVAILABLE(macos(15.0))
@interface RSCountdownProbe : EaClipRecordMenu
@property(nonatomic) int starts;
@property(nonatomic) int confirms;
@property(nonatomic) int seals;
@property(nonatomic) int finishes;
@end
@implementation RSCountdownProbe
- (void)startPart { ++_starts; }
- (void)confirmRecording { ++_confirms; }
- (void)sealPartDiscarding:(BOOL)discard { _seals += discard ? -1 : 1; }
- (void)finalizeSession { ++_finishes; }
- (void)complete:(int)status {
    if (status) _starts = -1;
    [super complete:MovieOK]; // Never present an error alert in the offscreen test.
}
@end
API_AVAILABLE(macos(15.0))
@interface RSRunningMovieProbe : EaClipMovie
@end
@implementation RSRunningMovieProbe
- (BOOL)running { return YES; }
@end

API_AVAILABLE(macos(15.0))
@interface RSRepeatProbe : RSCountdownProbe
@property(nonatomic) MovieScreen screen;
@property(nonatomic) BOOL denied;
@property(nonatomic) int panels;
@property(nonatomic) int result;
@property(nonatomic) uint32_t selectedDisplay;
@property(nonatomic) MovieRegion requested;
@end
@implementation RSRepeatProbe
- (MovieScreen)readScreen:(uint32_t)display { return _screen; }
- (BOOL)captureAllowed { return !_denied; }
- (void)chooseOutput:(uint32_t)displayID region:(MovieRegion)region {
    ++_panels;
    _selectedDisplay = displayID;
    _requested = region;
}
- (void)complete:(int)status {
    _result = status;
    [super complete:MovieOK];
}
@end
#endif

static EaClipRecordMenu *activeMenu API_AVAILABLE(macos(15.0));
static atomic_bool interactiveBusy;

// Only the same, still-pending menu can consume one permission response.
// This state lives on the main queue, including the handoff from AVFoundation.
static BOOL claimMicrophoneReply(BOOL current, BOOL cancelled, BOOL *waiting) {
    if (!current || cancelled || !*waiting) return NO;
    *waiting = NO;
    return YES;
}

@implementation EaClipRecordMenu {
    NSSavePanel *_panel;
    __weak EaClipRecordAccessory *_settings;
    BOOL _confirming;
    EaClipRecordBar *_bar;
    NSMenuItem *_showBar;
    NSPopUpButton *_format, *_rate, *_resolution, *_gifColors;
    NSButton *_audio, *_mic;
    NSTextField *_quality, *_gifHint, *_gifColorLabel;
    BOOL _savedAudio, _savedMic;
    RSGifJob *_gifJob;
    NSFileHandle *_gifDirectory;
    struct stat _gifFolder;
    NSString *_gifFailure;
    BOOL _missingAudio;
    NSStatusItem *_indicator;
    NSMenuItem *_save;
    NSMenuItem *_cancel;
    NSMenuItem *_pause;
    NSMenuItem *_showTools, *_hideTools;
    EaClipRecordOverlay *_overlay;
    NSTimer *_timer;
    EaClipRecordCountdown *_countdown;
    NSTimeInterval _countdownStart;
    int _remaining;
    EaClipMovie *_movie;
    NSMutableArray<RSMoviePart *> *_parts;
    NSURL *_target;
    NSMutableArray<NSURL *> *_unconfirmed;
    uint32_t _displayID;
    MovieOptions _options;
    MovieScreen _recordedScreen;
    int _requestedDelay;
    NSURL *_originalOutput;
    RSGRecordingCurrent _repeatCurrent;
    NSTimeInterval _startTime, _elapsed;
    BOOL _starting, _pausing, _paused, _stopping, _finishRequested, _cancelled, _waitingForMic;
}

- (MovieScreen)readScreen:(uint32_t)display { return movieScreenState(display); }
- (BOOL)captureAllowed { return CGPreflightScreenCaptureAccess(); }
- (int)repeatStatus {
    if (!_repeatCurrent) return MovieOK;
    if (atomic_load(&programmaticMovies) || rsgMovieBusy() || rsgGIFBusy() ||
        rustshot_macos_editor_active()) return MovieBusy;
    if (!_repeatCurrent()) return MovieRepeatExpired;
    if (!sameMovieScreen(_options.lockedScreen,[self readScreen:_options.lockedScreen.display])) return MovieDisplay;
    return [self captureAllowed] ? MovieOK : MovieAccess;
}

- (int)prepareRepeat:(MovieOptions)seed original:(NSURL *)original current:(RSGRecordingCurrent)current {
    if (!NSThread.isMainThread) return MovieThread;
    if (activeMenu || !rustshot_movie_idle() || NSApp.modalWindow) return MovieBusy;
    if (!current || !original.isFileURL || !seed.lockedScreen.display) return MovieRepeatExpired;
    _originalOutput = original;
    _repeatCurrent = [current copy];
    _options = seed;
    int status = [self repeatStatus];
    if (status) return status;
    activeMenu = self;
    atomic_store(&interactiveBusy,true);
    @try {
        rsgPauseMovie();
        [self chooseOutput:seed.lockedScreen.display region:seed.region];
    } @catch (NSException *exception) {
        _panel.delegate = nil;
        [_panel orderOut:nil];
        _panel = nil;
        [self complete:MovieOK];
        return MoviePath;
    }
    return MovieOK;
}

- (RSGRecordAgain)repeatActionFor:(NSURL *)original {
    MovieOptions seed;
    if (!repeatOptions(_options,_recordedScreen,_requestedDelay,&seed)) return nil;
    // The preview retains only immutable settings. No controller or temporary
    // data from the completed recording is carried into the next session.
    return ^NSString *(RSGRecordingCurrent current) {
        EaClipRecordMenu *next = [EaClipRecordMenu new];
        int status = [next prepareRepeat:seed original:original current:current];
        return status ? [NSString stringWithUTF8String:rustshot_movie_message(status)] : nil;
    };
}

- (void)confirmRecording {
    // Ask the system save panel to validate exactly as for its Start button.
    [_panel ok:self];
}

- (void)syncRecordBar {
    BOOL ready = !_starting && !_pausing && !_stopping && !_finishRequested && !_cancelled;
    [_bar updatePaused:_paused pauseEnabled:ready && _pause.enabled stopEnabled:ready && _save.enabled];
    _showBar.enabled = _bar && !_stopping && !_finishRequested;
}

- (void)showRecordBar:(id)sender {
    if (activeMenu != self || !_bar || _stopping || _finishRequested || _cancelled) return;
    [_bar showOnDisplay:_displayID pixels:_options.region.selection imageSize:_options.region.imageSize];
    if (_bar.visible && !NSApp.modalWindow) [_bar makeKeyWindow];
}

- (void)closeRecordBar {
    _showBar.enabled = NO;
    _bar.recordTarget = nil;
    [_bar orderOut:nil];
    [_bar close];
    _bar = nil;
}

- (BOOL)recordKey:(EaClipRecordKey)key inWindow:(NSWindow *)window {
    if (!NSThread.isMainThread || activeMenu != self || !window || _confirming ||
        _cancelled || _finishRequested || _waitingForMic || _stopping || _starting || _pausing) return NO;
    if (_settings.window == window) {
        if (key != RSRecordF9) return NO;
        _confirming = YES;
        @try { [self confirmRecording]; }
        @finally { _confirming = NO; }
        return YES;
    }
    if (_countdown) {
        if (_countdown.window != window || key != RSRecordF9) return NO;
        [self stop:nil];
        return YES;
    }
    BOOL fromInk = [_overlay acceptsRecordKeyInWindow:window];
    if ((_bar != window && !fromInk) || !_target || (!_paused && ![_movie running])) return NO;
    if (key == RSRecordF9 && _save.enabled) {
        [self stop:nil];
        return YES;
    }
    if (key == RSRecordF10) {
        int status = [self requestPauseChange];
        // A changed display already stopped the session and closed the bar.
        // Consume this event instead of sending it on to the retired window.
        if (status == MovieDisplay) return YES;
        if (status != MovieOK) return NO;
        // Pausing retires the input window. Keep F10 usable in the controls
        // when the user paused from that window, never on background changes.
        if (fromInk && _pausing) [self showRecordBar:nil];
        return YES;
    }
    return NO;
}

- (void)clearCountdown {
    if (!_countdown) return;
    [_timer invalidate];
    _timer = nil;
    [NSWorkspace.sharedWorkspace.notificationCenter removeObserver:self];
    if (!_overlay && !_options.lockedScreen.display)
        [NSNotificationCenter.defaultCenter removeObserver:self
            name:NSApplicationDidChangeScreenParametersNotification object:nil];
    EaClipRecordCountdown *previous = _countdown;
    _countdown = nil;
    [previous close];
}

- (void)complete:(int)status {
    if (activeMenu != self) return;
    _repeatCurrent = nil;
    _originalOutput = nil;
    [self closeRecordBar];
    [self clearCountdown];
    _gifJob = nil;
    _gifDirectory = nil;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [_overlay close];
    _overlay = nil;
    [_timer invalidate];
    _timer = nil;
    if (_indicator) [NSStatusBar.systemStatusBar removeStatusItem:_indicator];
    _indicator = nil;
    NSMutableArray<NSURL *> *recovery = [NSMutableArray array];
    if (status) {
        for (RSMoviePart *p in _parts) {
            if (!_options.gif && status != MovieCleanup && status != MovieSavedCleanup) [recovery addObject:p.url];
            else if ([NSFileManager.defaultManager fileExistsAtPath:p.url.path]) [recovery addObject:p.url];
        }
        if (_unconfirmed.count) [recovery addObjectsFromArray:_unconfirmed];
        if (_movie.temporary && ![recovery containsObject:_movie.temporary] &&
            [NSFileManager.defaultManager fileExistsAtPath:_movie.temporary.path])
            [recovery addObject:_movie.temporary];
    }
    _movie = nil;
    if (status || _missingAudio) {
        NSAlert *alert = [NSAlert new];
        alert.messageText = movieText(@"EaClip 录屏", @"EaClip Recording");
        NSString *message = status ? (_gifFailure ?: [NSString stringWithUTF8String:rustshot_movie_message(status)]) : @"";
        if (_missingAudio) {
            NSString *warning = movieText(
                @"视频已保存，但未能读取所选音频。请检查成片声音、录音设备和系统权限。",
                @"Video saved, but the requested audio could not be verified. Check playback, audio devices and permissions.");
            message = message.length ? [NSString stringWithFormat:@"%@\n%@",warning,message] : warning;
        }
        alert.informativeText = message;
        if (_options.gif && (status == MovieCleanup || status == MovieSavedCleanup))
            alert.informativeText = movieText(@"请检查临时录屏目录，未能确认所有片段都已清理。",
                                              @"Some private recording segments could not be removed.");
        if (recovery.count) {
            NSString *label = (status == MovieCleanup || status == MovieSavedCleanup) ?
                movieText(@"请核对临时文件路径",@"Check these temporary files") :
                movieText(@"可尝试按以下顺序恢复片段",@"Try recovering the segments in this order");
            alert.informativeText = [alert.informativeText stringByAppendingFormat:
                @"\n\n%@\n%@",label,[[recovery valueForKey:@"path"] componentsJoinedByString:@"\n"]];
            [alert addButtonWithTitle:movieText(@"在访达中显示",@"Show in Finder")];
            [alert addButtonWithTitle:movieText(@"关闭",@"Close")];
            if ([alert runModal] == NSAlertFirstButtonReturn)
                [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:recovery];
        } else {
            [alert runModal];
        }
    }
    activeMenu = nil;
    atomic_store(&interactiveBusy, false);
}

- (void)cancel:(id)sender {
    if (_stopping) {
        [_gifJob cancel];
        if (_gifJob.cancelled) {
            _cancel.enabled = NO;
            _indicator.button.title = movieText(@"正在取消 GIF…", @"Cancelling GIF…");
        }
        return;
    }
    _cancelled = YES;
    [self stop:sender];
}

- (void)displayChanged:(NSNotification *)notification {
    if (!movieScreenStillValid(_options,_displayID) ||
        (_countdown && ![_countdown matchesDisplay]) || (_overlay && ![_overlay matchesDisplay]))
        [self stop:nil];
}

- (void)interruptCountdown:(NSNotification *)notification {
    if (!NSThread.isMainThread) {
        dispatch_async(dispatch_get_main_queue(), ^{ [self interruptCountdown:notification]; });
        return;
    }
    if (activeMenu == self && _countdown) [self stop:nil];
}

- (void)showTools:(id)sender {
    if (!_countdown && !_starting && !_stopping && !_pausing && !_paused) [_overlay showControls];
}

- (void)hideTools:(id)sender {
    [_overlay deactivate];
}

- (NSString *)finishingTitle {
    return _cancelled ? movieText(@"正在取消录屏…",@"Cancelling Recording…") :
        movieText(@"正在保存录屏…",@"Saving Recording…");
}
- (NSString *)startingTitle {
    return _parts.count ? movieText(@"正在继续录屏…",@"Resuming…") :
        movieText(@"正在准备录屏…",@"Preparing to Record…");
}
- (void)showCountdown {
    [_countdown updateSeconds:_remaining];
    _indicator.button.title = [NSString stringWithFormat:movieText(@"%d 秒后录屏",@"REC in %d s"),_remaining];
    _cancel.title = movieText(@"取消倒计时",@"Cancel Countdown");
}
- (void)languageChanged:(NSNotification *)notification {
    _indicator.button.toolTip = _options.gif ? movieText(@"EaClip GIF 录屏 · 静音",@"EaClip GIF · Silent") :
        (_options.microphone ? movieText(@"EaClip 录屏 · 麦克风已启用",@"EaClip Recording · Microphone On") :
                               movieText(@"EaClip 录屏",@"EaClip Recording"));
    _pause.title = _paused ? movieText(@"继续录屏",@"Resume Recording") : movieText(@"暂停录屏",@"Pause Recording");
    _save.title = _options.gif ? movieText(@"停止并保存 GIF",@"Stop and Save GIF") :
        movieText(@"停止并保存",@"Stop and Save");
    _cancel.title = _gifJob ? movieText(@"取消 GIF 导出",@"Cancel GIF Export") :
        movieText(@"取消并丢弃录屏",@"Cancel and Discard Recording");
    _showTools.title = movieText(@"显示标注工具",@"Show Annotation Tools");
    _hideTools.title = movieText(@"隐藏工具并穿透",@"Hide Tools and Pass Clicks Through");
    _showBar.title = movieText(@"显示录屏控制条",@"Show Recording Controls");
    [self syncRecordBar];
    // The timer and the encoder own their numeric progress. Do not restart either.
    if (_countdown) [self showCountdown];
    else if (_gifJob) {
        if (_gifJob.cancelled) _indicator.button.title = movieText(@"正在取消 GIF…",@"Cancelling GIF…");
        else if (![_indicator.button.title hasPrefix:@"GIF · "])
            _indicator.button.title = movieText(@"正在保存 GIF…",@"Saving GIF…");
    } else if (_stopping || _finishRequested) _indicator.button.title = self.finishingTitle;
    else if (_starting) _indicator.button.title = self.startingTitle;
    else if (_pausing) _indicator.button.title = movieText(@"正在暂停…",@"Pausing…");
}

- (void)finalizeSession {
    if (_stopping) return;
    _stopping = YES;
    [self closeRecordBar];
    _pause.enabled = _cancel.enabled = _save.enabled = NO;
    _indicator.button.title = self.finishingTitle;
    NSArray<RSMoviePart *> *parts = [_parts copy];
    NSURL *target = _target;
    BOOL cancel = _cancelled;
    BOOL gif = _options.gif;
    BOOL checkAudio = !gif && (_options.systemAudio || _options.microphone);
    uint32_t colors = _options.gifColors;
    RSGifJob *job = _gifJob = gif && !cancel ? [RSGifJob new] : nil;
    struct stat folder = _gifFolder;
    if (job) {
        _indicator.button.title = movieText(@"正在保存 GIF…", @"Saving GIF…");
        _cancel.title = movieText(@"取消 GIF 导出", @"Cancel GIF Export");
        _cancel.enabled = YES;
    }
    BOOL unconfirmed = _unconfirmed.count > 0;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            int status = MovieOK;
            struct stat output = {0};
            NSString *failure = nil;
            BOOL missingAudio = NO;
            if (cancel) {
                if (!discardParts(parts) || unconfirmed) status = MovieCleanup;
            } else {
                if (gif) {
                    status = saveGifParts(parts,target,folder,colors,job,&output,&failure,
                        ^(uint32_t completed, uint32_t total) {
                            dispatch_async(dispatch_get_main_queue(), ^{
                                if (activeMenu != self || self->_gifJob != job || job.cancelled) return;
                                self->_indicator.button.title = [NSString stringWithFormat:
                                    @"GIF · %u%%",completed*100/total];
                            });
                        });
                } else {
                    status = saveParts(parts, target, &output, checkAudio ? &missingAudio : NULL);
                }
                if (!status && unconfirmed) status = MovieSavedCleanup;
                else if (gif && status && unconfirmed) status = MovieCleanup;
            }
            dispatch_async(dispatch_get_main_queue(), ^{
                if (activeMenu != self || self->_gifJob != job) return;
                if (status == MovieGifFailed) self->_gifFailure = failure;
                self->_missingAudio = missingAudio;
                BOOL saved = !cancel && (!status || status == MovieSavedCleanup);
                if (saved)
                    rustshot_gallery_saved_if_current(target,output.st_dev,output.st_ino);
                [self complete:status == MovieGifCancelled ? MovieOK : status];
                if (saved && !gif) rsgPreviewRecording(target,output,[self repeatActionFor:target]);
            });
        }
    });
}

- (void)displayPaused {
    _paused = YES;
    _save.enabled = _cancel.enabled = _pause.enabled = YES;
    _pause.title = movieText(@"继续录屏",@"Resume Recording");
    [self syncRecordBar];
    unsigned seconds = (unsigned)_elapsed;
    _indicator.button.title = [NSString stringWithFormat:@"Ⅱ %02u:%02u", seconds/60, seconds%60];
}

// Executed only once per capture. A stop or quit requested while the writer
// closes must wait for its trailer, then save all the completed segments.
- (void)sealPartDiscarding:(BOOL)discard {
    _pausing = YES;
    _pause.enabled = _showTools.enabled = _hideTools.enabled = NO;
    [self syncRecordBar];
    [_overlay deactivate];
    [_timer invalidate];
    _timer = nil;
    if (!_finishRequested) _indicator.button.title = movieText(@"正在暂停…",@"Pausing…");
    EaClipMovie *movie = _movie;
    BOOL gif = _options.gif;
    NSArray<RSMoviePart *> *previous = gif ? [_parts copy] : nil;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            int status;
            RSMoviePart *part = nil;
            @try {
                status = [movie seal:discard];
                if (!status && !discard) {
                    part = [[RSMoviePart alloc] initWithSealedURL:movie.temporary];
                    if (!part) status = MovieInvalid;
                }
            } @catch (NSException *exception) {
                status = MovieFailed;
            }
            if (status && gif) {
                BOOL cleaned = [movie discardGifInput];
                if (discard) status = cleaned ? MovieOK : MovieCleanup;
                else if (!discardParts(previous) || !cleaned) status = MovieCleanup;
            }
            dispatch_async(dispatch_get_main_queue(), ^{
                if (activeMenu != self || self->_movie != movie) return;
                self->_pausing = NO;
                if (gif && status && !discard) {
                    [self complete:status];
                    return;
                }
                if (self->_cancelled || discard) {
                    if (discard ? status != MovieOK :
                        ![part discard])
                        [self->_unconfirmed addObject:movie.temporary];
                } else if (status) {
                    [self complete:status];
                    return;
                } else {
                    [self->_parts addObject:part];
                    self->_elapsed += CMTimeGetSeconds(part.duration);
                    if (gif && self->_elapsed >= RSGRecordSeconds) self->_finishRequested = YES;
                }
                self->_movie = nil;
                if (self->_finishRequested) [self finalizeSession];
                else [self displayPaused];
            });
        }
    });
}

- (void)togglePause:(id)sender {
    [self requestPauseChange];
}

- (int)requestPauseChange {
    if (_countdown || _stopping || _starting || _pausing || _finishRequested || !_pause.enabled)
        return MovieTransition;
    if (_paused) {
        if (!movieScreenStillValid(_options,_displayID) || (_overlay && ![_overlay matchesDisplay])) {
            [self stop:nil];
            return MovieDisplay;
        }
        [self startPart];
    } else if ([_movie running]) {
        [self sealPartDiscarding:NO];
    } else return MovieTransition;
    return MovieOK;
}

- (void)stop:(id)sender {
    if (_countdown) {
        // No stream, segment directory or output was created yet. Quitting,
        // stopping and the Cancel button all retire the same timer.
        _cancelled = YES;
        [self complete:MovieOK];
        return;
    }
    if (_waitingForMic) {
        // The system prompt cannot be dismissed by us. Retire its callback so
        // a delayed grant cannot begin recording after cancellation or quit.
        _cancelled = YES;
        _waitingForMic = NO;
        [self complete:MovieOK];
        return;
    }
    if (_panel) {
        [_panel cancel:nil];
        return;
    }
    if (_stopping || _finishRequested || !_target) return;
    _finishRequested = YES;
    [self closeRecordBar];
    _pause.enabled = _cancel.enabled = _save.enabled = NO;
    _indicator.button.title = self.finishingTitle;
    if (_pausing) return;
    if (_starting) {
        if ([_movie cancelStartup] && !_parts.count) _cancelled = YES;
        return;
    }
    if (_paused) [self finalizeSession];
    else [self sealPartDiscarding:_cancelled];
}

- (void)refresh {
    if (![_movie running]) {
        [self stop:nil];
        return;
    }
    unsigned seconds = (unsigned)(_elapsed + NSProcessInfo.processInfo.systemUptime - _startTime);
    if (_options.gif && seconds >= RSGRecordSeconds) {
        [self stop:nil];
        return;
    }
    if (_options.gif) {
        _indicator.button.title = [NSString stringWithFormat:@"● GIF %02u/%ds",seconds,RSGRecordSeconds];
        return;
    }
    _indicator.button.title = [NSString stringWithFormat:@"● %02u:%02u", seconds / 60, seconds % 60];
}

- (void)tickCountdown:(NSTimer *)timer now:(NSTimeInterval)now {
    if (activeMenu != self || !_countdown || timer != _timer || _cancelled || _finishRequested) return;
    int left = movieCountdownLeft(_options.startDelay, _countdownStart, now);
    if (left < 0 || left > _remaining || ![_countdown matchesDisplay]) {
        [self stop:nil];
        return;
    }
    if (left == _remaining) return;
    _remaining = left;
    if (left) {
        [self showCountdown];
        return;
    }
    [self clearCountdown];
    _options.startDelay = 0;
    [self languageChanged:nil];
    [self startPart];
}

- (void)beginRecording:(EaClipRecordCountdown *)panel {
    if (activeMenu != self || _countdown || _cancelled || _finishRequested || _movie) return;
    if (!_options.startDelay) {
        [self startPart];
        return;
    }
    _countdown = panel;
    _remaining = _options.startDelay;
    if (![panel showOnDisplay:_displayID pixels:_options.region.selection imageSize:_options.region.imageSize
                      seconds:_remaining target:self cancel:@selector(cancel:)]) {
        [self complete:MovieDisplay];
        return;
    }
    if (activeMenu != self || _countdown != panel) return;
    [self showCountdown];
    NSNotificationCenter *workspace = NSWorkspace.sharedWorkspace.notificationCenter;
    for (NSString *name in @[NSWorkspaceWillSleepNotification, NSWorkspaceScreensDidSleepNotification,
                             NSWorkspaceSessionDidResignActiveNotification]) {
        [workspace addObserver:self selector:@selector(interruptCountdown:) name:name object:nil];
    }
    if (!_overlay && !_options.lockedScreen.display)
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(displayChanged:)
            name:NSApplicationDidChangeScreenParametersNotification object:nil];
    _countdownStart = NSProcessInfo.processInfo.systemUptime;
    __weak EaClipRecordMenu *owner = self;
    _timer = [NSTimer timerWithTimeInterval:.1 repeats:YES block:^(NSTimer *timer) {
        [owner tickCountdown:timer now:NSProcessInfo.processInfo.systemUptime];
    }];
    [NSRunLoop.mainRunLoop addTimer:_timer forMode:NSRunLoopCommonModes];
}

- (void)launch:(uint32_t)displayID url:(NSURL *)target options:(MovieOptions)options {
    int check = [self repeatStatus];
    if (check) { [self complete:check]; return; }
    _recordedScreen = options.lockedScreen.display ? options.lockedScreen : [self readScreen:displayID];
    _requestedDelay = options.startDelay;
    if (options.annotate) {
        _overlay = [EaClipRecordOverlay new];
        _overlay.recordTarget = self;
        @try {
            if (![_overlay prepareOnDisplay:displayID pixels:options.region.selection
                                   imageSize:options.region.imageSize]) {
                [self complete:MovieOverlayUnavailable];
                return;
            }
            options.inkWindow = _overlay.windowID;
            [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(displayChanged:)
                name:NSApplicationDidChangeScreenParametersNotification object:nil];
        } @catch (NSException *exception) {
            [self complete:MovieOverlayUnavailable];
            return;
        }
    }
    _indicator = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    _pause = [menu addItemWithTitle:@"" action:@selector(togglePause:) keyEquivalent:@""];
    _pause.target = self;
    _pause.enabled = NO;
    _save = [menu addItemWithTitle:@"" action:@selector(stop:) keyEquivalent:@""];
    _cancel = [menu addItemWithTitle:@"" action:@selector(cancel:) keyEquivalent:@""];
    _cancel.target = _save.target = self;
    _save.enabled = NO;
    _showBar = [menu addItemWithTitle:@"" action:@selector(showRecordBar:) keyEquivalent:@""];
    _showBar.target = self;
    _showBar.enabled = NO;
    if (_overlay) {
        [menu addItem:NSMenuItem.separatorItem];
        _showTools = [menu addItemWithTitle:@"" action:@selector(showTools:) keyEquivalent:@""];
        _hideTools = [menu addItemWithTitle:@"" action:@selector(hideTools:) keyEquivalent:@""];
        _showTools.target = _hideTools.target = self;
        _showTools.enabled = _hideTools.enabled = NO;
    }
    _indicator.menu = menu;
    _options = options;
    [self languageChanged:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(languageChanged:)
        name:RSUILanguageDidChange object:nil];
    _displayID = displayID;
    if (!_overlay && options.lockedScreen.display)
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(displayChanged:)
            name:NSApplicationDidChangeScreenParametersNotification object:nil];
    _parts = [NSMutableArray array];
    _unconfirmed = [NSMutableArray array];
    _target = target;
    [self beginRecording:options.startDelay ? [EaClipRecordCountdown new] : nil];
}

- (void)startPart {
    int check = [self repeatStatus];
    if (check) { [self complete:check]; return; }
    _starting = YES;
    _paused = NO;
    _pause.enabled = NO;
    [self syncRecordBar];
    _indicator.button.title = self.startingTitle;
    MovieOptions options = _options;
    uint32_t displayID = _displayID;
    _movie = [EaClipMovie new];
    _movie.target = _target;
    _movie.repeatCurrent = _repeatCurrent;
    _repeatCurrent = nil;
    _originalOutput = nil;
    EaClipMovie *movie = _movie;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            int result = startMovie(movie, displayID, options);
            movie.repeatCurrent = nil;
            dispatch_async(dispatch_get_main_queue(), ^{
                if (activeMenu != self || self->_movie != movie) return;
                self->_starting = NO;
                if (!result) {
                    self->_options.expectedPixels = movie.capturedPixels;
                    if (!self->_parts.count) rsgRetireRecordAgain();
                }
                if (result == MovieCleanup && movie.temporary) [self->_unconfirmed addObject:movie.temporary];
                if (self->_finishRequested) {
                    if (!result) [self sealPartDiscarding:self->_cancelled];
                    else if (!self->_cancelled && !self->_parts.count) [self complete:result];
                    else [self finalizeSession];
                } else if (result && self->_parts.count) {
                    // The previous recording is still usable when a device
                    // disappears, the microphone is denied, or resume fails.
                    self->_movie = nil;
                    [self displayPaused];
                    NSAlert *alert = [NSAlert new];
                    alert.messageText = movieText(@"无法继续录屏，已录内容仍可保存",
                        @"Could not resume. You can still save the recording.");
                    alert.informativeText = [NSString stringWithUTF8String:rustshot_movie_message(result)];
                    [alert runModal];
                } else if (result) {
                    [self complete:result];
                } else {
                    self->_pause.enabled = YES;
                    self->_pause.title = movieText(@"暂停录屏",@"Pause Recording");
                    self->_save.enabled = YES;
                    if (!self->_bar) {
                        self->_bar = [[EaClipRecordBar alloc] initForRecording:self];
                        [self->_bar showOnDisplay:self->_displayID pixels:options.region.selection
                            imageSize:options.region.imageSize];
                        if (self->_bar.visible && NSApp.isActive && !NSApp.keyWindow && !NSApp.modalWindow)
                            [self->_bar makeKeyWindow];
                    }
                    [self syncRecordBar];
                    self->_showTools.enabled = self->_hideTools.enabled = YES;
                    [self->_overlay showControls];
                    self->_startTime = NSProcessInfo.processInfo.systemUptime;
                    self->_timer = [NSTimer timerWithTimeInterval:options.gif ? .2 : 1 repeats:YES
                        block:^(NSTimer *timer) {
                            if (activeMenu == self && timer == self->_timer) [self refresh];
                        }];
                    [NSRunLoop.mainRunLoop addTimer:self->_timer
                        forMode:options.gif ? NSRunLoopCommonModes : NSDefaultRunLoopMode];
                    [self refresh];
                }
            });
        }
    });
}

- (void)authorizeAndLaunch:(uint32_t)displayID url:(NSURL *)target options:(MovieOptions)options {
    // A save-panel cancellation or the default unchecked box never queries or
    // requests microphone access. Never start a silent capture after a denial.
    if (!options.microphone) {
        [self launch:displayID url:target options:options];
        return;
    }
    id usage = [NSBundle.mainBundle objectForInfoDictionaryKey:@"NSMicrophoneUsageDescription"];
    if (![usage isKindOfClass:NSString.class] || ![usage length]) {
        [self complete:MovieMicUsage];
        return;
    }
    AVAuthorizationStatus access = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
    if (access == AVAuthorizationStatusAuthorized) {
        [self launch:displayID url:target options:options];
    } else if (access == AVAuthorizationStatusNotDetermined) {
        _waitingForMic = YES;
        [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL granted) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (!claimMicrophoneReply(activeMenu == self, self->_cancelled, &self->_waitingForMic))
                    return;
                if (granted) [self launch:displayID url:target options:options];
                else [self complete:MovieMicDenied];
            });
        }];
    } else {
        [self complete:MovieMicDenied];
    }
}

- (BOOL)panel:(id)sender validateURL:(NSURL *)url error:(NSError **)error {
    if (_originalOutput && [_originalOutput.path isEqual:url.path]) {
        if (error) *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteFileExistsError
            userInfo:@{NSLocalizedDescriptionKey:movieText(@"请另选文件名，原录屏会保留。",
                @"Choose a different filename. The original video will be kept.")}];
        return NO;
    }
    if (_format.indexOfSelectedItem == 1) {
        _gifDirectory = gifOutputFolder(url,&_gifFolder);
        if (_gifDirectory) return YES;
        if (error) *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteUnknownError
            userInfo:@{NSLocalizedDescriptionKey: movieText(
                @"请在本地文件夹中选择未使用的 .gif 文件名。",
                @"Choose a new .gif filename in a local folder.")}];
        return NO;
    }
    struct stat info;
    if (lstat(url.fileSystemRepresentation, &info) && errno == ENOENT) return YES;
    if (error) {
        *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteFileExistsError
            userInfo:@{NSLocalizedDescriptionKey: movieText(@"请选择尚未使用的文件名，录屏不会替换已有文件。",
                @"Choose a new filename. Recordings do not replace existing files.")}];
    }
    return NO;
}

- (void)showFormatControls:(BOOL)gif {
    _gifDirectory = nil;
    _gifHint.hidden = _gifColorLabel.hidden = _gifColors.hidden = !gif;
    _quality.hidden = _resolution.hidden = _rate.hidden = gif;
    if (gif && _audio.enabled) {
        _savedAudio = _audio.state == NSControlStateValueOn;
        _savedMic = _mic.state == NSControlStateValueOn;
    }
    _audio.enabled = _mic.enabled = !gif;
    _audio.state = !gif && _savedAudio ? NSControlStateValueOn : NSControlStateValueOff;
    _mic.state = !gif && _savedMic ? NSControlStateValueOn : NSControlStateValueOff;
}

- (void)formatChanged:(NSPopUpButton *)sender {
    if (activeMenu != self || !_panel || sender != _format) return;
    [_settings focusOptions:sender];
    BOOL gif = sender.indexOfSelectedItem == 1;
    [self showFormatControls:gif];
    NSString *name = _panel.nameFieldStringValue;
    if ([@[@"gif", @"mp4"] containsObject:name.pathExtension.lowercaseString])
        name = name.stringByDeletingPathExtension;
    NSString *ext = gif ? @"gif" : @"mp4";
    _panel.allowedContentTypes = @[[UTType typeWithFilenameExtension:ext]];
    if (name.length) _panel.nameFieldStringValue = [name stringByAppendingPathExtension:ext];
}

- (BOOL)acceptRecordingChoice:(NSModalResponse)result target:(NSURL *)target
                    selected:(uint32_t)selected required:(uint32_t)required {
    if (activeMenu != self) return NO;
    if (_cancelled || result != NSModalResponseOK || !target) {
        _cancelled = YES;
        [self complete:MovieOK];
        return NO;
    }
    int status = !selected || (required && selected != required) ? MovieDisplay :
        (_originalOutput && [_originalOutput.path isEqual:target.path]) ? MovieExists : [self repeatStatus];
    if (status) { [self complete:status]; return NO; }
    return YES;
}

- (void)chooseOutput:(uint32_t)displayID region:(MovieRegion)region {
    // Freeze only new screen/region requests. Resume and Record Again must
    // preserve their own confirmed recipe, including the original MP4 mode.
    MovieOptions initial = _repeatCurrent ? _options : movieFromDefaults(rustshot_record_defaults(true));
    BOOL locked = region.enabled || initial.lockedScreen.display;
    _panel = [NSSavePanel savePanel];
    _panel.title = region.enabled ? movieText(@"录制选区",@"Record Region") : movieText(@"录制屏幕",@"Record Screen");
    if (_repeatCurrent) {
        _panel.title = movieText(@"原区域再录",@"Record Again");
        _panel.message = repeatMessage(initial);
    }
    _panel.prompt = movieText(@"开始录屏",@"Start Recording");
    _panel.allowedContentTypes = @[[UTType typeWithFilenameExtension:@"mp4"]];
    _panel.canCreateDirectories = YES;
    _panel.delegate = self;
    NSDateFormatter *format = [NSDateFormatter new];
    format.locale = [NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"];
    format.dateFormat = _repeatCurrent ? @"yyyyMMdd-HHmmss-SSS" : @"yyyyMMdd-HHmmss";
    _panel.nameFieldStringValue = [NSString stringWithFormat:@"EaClip-%@.mp4",
                                   [format stringFromDate:NSDate.date]];
    EaClipRecordAccessory *options = [[EaClipRecordAccessory alloc] initWithFrame:NSMakeRect(0, 0, 460, 174)];
    _settings = options;
    options.recordTarget = self;
    NSButton *keys = [NSButton buttonWithTitle:movieText(
        @"点此聚焦 · F9 开始、取消倒计时或停止 · F10 暂停或继续",
        @"Click to focus · F9 Start, cancel countdown or stop · F10 Pause/resume")
        target:options action:@selector(focusOptions:)];
    keys.frame = NSMakeRect(0,150,460,20);
    keys.font = [NSFont systemFontOfSize:12];
    keys.bordered = NO;
    keys.alignment = NSTextAlignmentLeft;
    [options addSubview:keys];
    NSTextField *label = [NSTextField labelWithString:region.enabled ?
        movieText(@"选区",@"Region") : movieText(@"显示器",@"Display")];
    [label sizeToFit];
    [label setFrameOrigin:NSMakePoint(0, 123)];
    [options addSubview:label];
    NSPopUpButton *screens = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(63, 117, 397, 28)
                                                         pullsDown:NO];
    if (!displayID) displayID = CGMainDisplayID();
    NSInteger selected = -1;
    for (NSScreen *screen in NSScreen.screens) {
        NSNumber *number = screen.deviceDescription[@"NSScreenNumber"];
        if (!number.unsignedIntValue) continue;
        NSInteger index = screens.numberOfItems;
        NSString *title = [NSString stringWithFormat:@"%ld · %@", (long)index + 1, screen.localizedName];
        if (region.enabled && number.unsignedIntValue == displayID) {
            title = [NSString stringWithFormat:@"%.0f × %.0f px · %@", region.selection.size.width,
                     region.selection.size.height, screen.localizedName];
        }
        [screens addItemWithTitle:title];
        screens.lastItem.representedObject = number;
        if (number.unsignedIntValue == displayID) selected = index;
    }
    if (locked && selected < 0) { _panel = nil; [self complete:MovieDisplay]; return; }
    [screens selectItemAtIndex:selected];
    screens.enabled = !locked;
    [options addSubview:screens];
    NSTextField *formatLabel = [NSTextField labelWithString:movieText(@"格式",@"Format")];
    [formatLabel sizeToFit];
    [formatLabel setFrameOrigin:NSMakePoint(0, 89)];
    [options addSubview:formatLabel];
    _format = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(63,83,206,28) pullsDown:NO];
    [_format addItemsWithTitles:@[movieText(@"MP4 视频",@"MP4 Video"),movieText(@"GIF 动图（静音）",@"Animated GIF (silent)")]];
    _format.accessibilityLabel = formatLabel.stringValue;
    _format.target = self;
    _format.action = @selector(formatChanged:);
    [options addSubview:_format];
    NSTextField *delayLabel = [NSTextField labelWithString:movieText(@"倒计时",@"Start in")];
    [delayLabel sizeToFit];
    [delayLabel setFrameOrigin:NSMakePoint(286,89)];
    NSPopUpButton *delay = movieDelayPicker(delayLabel.stringValue);
    [options addSubview:delayLabel];
    [options addSubview:delay];
    _gifHint = [NSTextField wrappingLabelWithString:[NSString stringWithFormat:movieText(
        @"静音，录满 %d 秒自动停止（不含暂停）。%d 帧/秒，最长边自动缩放至 %d 像素内。仅保存 GIF，最大 64 MiB。",
        @"Silent GIF only. Stops at %d s excluding pauses. %d fps, auto-scaled up to %d px. Max 64 MiB."),
        RSGRecordSeconds,RSGRecordFPS,RSGRecordSide]];
    _gifHint.frame = NSMakeRect(164,33,296,47);
    _gifHint.font = [NSFont systemFontOfSize:12];
    _gifHint.hidden = YES;
    [options addSubview:_gifHint];
    _gifColorLabel = [NSTextField labelWithString:movieText(@"颜色上限",@"Color limit")];
    _gifColorLabel.frame = NSMakeRect(0,49,74,22);
    _gifColors = rsgGIFColorPicker(NSMakeRect(72,45,84,28),_gifColorLabel.stringValue);
    _gifColorLabel.hidden = _gifColors.hidden = YES;
    [options addSubview:_gifColorLabel];
    [options addSubview:_gifColors];
    NSTextField *quality = [NSTextField labelWithString:movieText(@"上限",@"Limit")];
    [quality sizeToFit];
    [quality setFrameOrigin:NSMakePoint(0, 51)];
    [options addSubview:quality];
    NSPopUpButton *resolution = movieOptionPicker(RSRShortSide,NSMakeRect(63,45,222,28));
    [options addSubview:resolution];
    NSPopUpButton *rate = movieOptionPicker(RSRFrameRate,NSMakeRect(291,45,169,28));
    [options addSubview:rate];
    NSButton *audio = [NSButton checkboxWithTitle:movieText(@"系统音频",@"System audio") target:nil action:nil];
    NSButton *mic = [NSButton checkboxWithTitle:movieText(@"麦克风",@"Microphone") target:nil action:nil];
    NSButton *cursor = [NSButton checkboxWithTitle:movieText(@"显示光标",@"Show cursor") target:nil action:nil];
    NSButton *annotate = [NSButton checkboxWithTitle:movieText(@"实时标注",@"Annotate") target:nil action:nil];
    annotate.toolTip = movieText(@"录入画笔、荧光笔、箭头、直线、矩形和椭圆，不录入工具栏。绘图时按 Esc 或右键恢复穿透。",
                                 @"Record pen, highlighter, arrows, lines, rectangles and ellipses without the toolbar. Press Esc or right-click while drawing for click-through.");
    _audio = audio;
    _mic = mic;
    _quality = quality;
    _rate = rate;
    _resolution = resolution;
    NSArray<NSButton *> *checks = @[audio, mic, cursor, annotate];
    if (!applyMovieChoices(initial,rate,resolution,delay,_gifColors,checks)) {
        _panel = nil;
        [self complete:_repeatCurrent ? MovieRepeatExpired : MovieInvalid];
        return;
    }
    for (NSUInteger i = 0; i < checks.count; i++) {
        [checks[i] sizeToFit];
        [checks[i] setFrameOrigin:NSMakePoint(4 + 117 * i, 8)];
        [options addSubview:checks[i]];
    }
    for (NSControl *control in @[screens, delay, resolution, rate, _gifColors, audio, mic, cursor, annotate]) {
        control.target = options;
        control.action = @selector(focusOptions:);
    }
    _panel.accessoryView = options;
    if (initial.gif) {
        [_format selectItemAtIndex:1];
        [self formatChanged:_format];
    }
    [_panel beginWithCompletionHandler:^(NSModalResponse result) {
        if (activeMenu != self || !self->_panel) return;
        NSURL *target = self->_panel.URL;
        NSNumber *selectedDisplay = screens.selectedItem.representedObject;
        self->_settings.recordTarget = nil;
        self->_settings = nil;
        self->_panel = nil;
        if ([self acceptRecordingChoice:result target:target selected:selectedDisplay.unsignedIntValue
                               required:locked ? displayID : 0]) {
            BOOL gif = self->_format.indexOfSelectedItem == 1;
            if (gif) {
                struct stat current;
                NSFileHandle *directory = gifOutputFolder(target,&current);
                if (!directory || (self->_gifDirectory && !sameMovieFile(&self->_gifFolder,&current))) {
                    [self complete:MovieChanged];
                    return;
                }
                self->_gifDirectory = directory;
                self->_gifFolder = current;
            }
            MovieOptions settings = initial;
            settings.region = region;
            if (!readMovieChoices(&settings,rate,resolution,delay,self->_gifColors,checks)) {
                [self complete:MovieInvalid];
                return;
            }
            [self authorizeAndLaunch:selectedDisplay.unsignedIntValue url:target
                             options:movieFormat(settings,gif)];
        }
    }];
}
#ifdef RUSTSHOT_SMOKE
+ (int)checkRecordingKeys {
    RSCountdownProbe *probe = [RSCountdownProbe new];
    EaClipRecordMenu *menu = probe;
    activeMenu = menu;
    atomic_store(&interactiveBusy, true);
    NSPanel *settings = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,460,174)
        styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
    settings.releasedWhenClosed = NO;
    @try {
        const unsigned short f9 = 0x65, f10 = 0x6d;
        EaClipRecordAccessory *accessory = [[EaClipRecordAccessory alloc] initWithFrame:settings.contentView.bounds];
        settings.contentView = accessory;
        accessory.recordTarget = menu;
        menu->_settings = accessory;
        NSTextView *editor = [[NSTextView alloc] initWithFrame:NSMakeRect(0,0,80,20)];
        if (rustshotTestRecordKey(settings,f9,0,NO,NO,accessory) ||
            rustshotTestRecordKey(settings,f9,0,NO,YES,settings) ||
            rustshotTestRecordKey(settings,f9,0,NO,YES,editor) ||
            rustshotTestRecordKey(settings,f9,NSEventModifierFlagCommand,NO,YES,accessory) ||
            rustshotTestRecordKey(settings,0x64,0,NO,YES,accessory) ||
            rustshotTestRecordKey(settings,f10,0,NO,YES,accessory) ||
            !rustshotTestRecordKey(settings,f9,0,YES,YES,accessory) || probe.confirms) return 31;
        if (!rustshotTestRecordKey(settings,f9,NSEventModifierFlagFunction,NO,YES,accessory) ||
            probe.confirms != 1) return 32;
        menu->_settings = nil;
        if (rustshotTestRecordKey(settings,f9,0,NO,YES,accessory) || probe.confirms != 1) return 33;

        menu->_target = [NSURL fileURLWithPath:@"/synthetic-recording.mp4"];
        menu->_movie = [RSRunningMovieProbe new];
        menu->_save = [NSMenuItem new];
        menu->_pause = [NSMenuItem new];
        menu->_pause.enabled = menu->_save.enabled = YES;
        EaClipRecordBar *bar = [[EaClipRecordBar alloc] initForRecording:menu];
        menu->_bar = bar;
        [menu syncRecordBar];
        if (![bar checkOffscreenPaused:NO enabled:YES]) return 34;
        activeMenu = [RSCountdownProbe new];
        BOOL stale = rustshotTestRecordKey(bar,f9,0,NO,YES,nil);
        activeMenu = menu;
        if (stale || probe.seals || menu->_finishRequested) return 41;
        EaClipOffscreenRecordOverlay *overlay = [EaClipOffscreenRecordOverlay new];
        menu->_overlay = overlay;
        overlay.recordTarget = menu;
        NSWindow *ink = [overlay offscreenInputWithDraft:YES];
        if (!ink || overlay.displayReads != 1 || rustshotTestRecordKey(ink,f9,0,NO,YES,nil) ||
            rustshotTestRecordKey(ink,f10,0,NO,YES,nil) || probe.seals) return 35;
        [menu->_overlay offscreenInputWithDraft:NO];
        if (!rustshotTestRecordKey(ink,f10,0,NO,YES,nil) || probe.seals != 1 ||
            menu->_finishRequested || menu->_cancelled) return 36;
        [menu->_overlay deactivate];
        menu->_pausing = YES;
        [menu syncRecordBar];
        if (![bar checkOffscreenPaused:NO enabled:NO] ||
            rustshotTestRecordKey(ink,f9,0,NO,YES,nil) ||
            rustshotTestRecordKey(bar,f10,0,NO,YES,nil) ||
            rustshotTestRecordKey(bar,f9,0,NO,YES,nil) || probe.seals != 1) return 37;
        menu->_pausing = NO;
        menu->_movie = nil;
        [menu displayPaused];
        [menu languageChanged:nil];
        if (![bar checkOffscreenPaused:YES enabled:YES]) return 43;
        if (rustshotTestRecordKey(ink,f10,0,NO,YES,nil)) return 44;
        if (!rustshotTestRecordKey(bar,f10,0,YES,YES,nil) || probe.starts ||
            overlay.displayReads != 1) return 45;
        if (!rustshotTestRecordKey(bar,f10,0,NO,YES,nil) || probe.starts != 1 ||
            overlay.displayReads != 2 || menu->_finishRequested || probe.finishes || menu->_bar != bar) return 38;
        menu->_paused = NO;
        menu->_movie = [RSRunningMovieProbe new];
        menu->_starting = YES;
        if (rustshotTestRecordKey(bar,f9,0,NO,YES,nil) || menu->_finishRequested) return 39;
        menu->_starting = NO;
        if (rustshotTestRecordKey(bar,f9,0,NO,NO,nil) ||
            !rustshotTestRecordKey(bar,f9,0,NO,YES,nil) || !menu->_finishRequested ||
            menu->_cancelled || probe.seals != 2 || menu->_bar || bar.recordTarget ||
            rustshotTestRecordKey(bar,f9,0,NO,YES,nil)) return 40;
        return 0;
    } @finally {
        [settings close];
        [menu complete:MovieOK];
    }
}

+ (int)checkRecordAgain {
    MovieScreen screen = {.display=73,.width=2880,.height=1800,.uuid={1,2,3},
        .bounds=CGRectMake(-1440,0,1440,900)};
    MovieOptions captured = movieDefaults(), seed;
    captured.region = (MovieRegion){true,CGRectMake(200,80,1920,1080),CGSizeMake(2880,1800)};
    captured.expectedPixels = captured.region.imageSize;
    captured.fps = 60;
    captured.shortSide = 1080;
    captured.cursor = false;
    captured.systemAudio = captured.microphone = captured.annotate = true;
    captured.inkWindow = 123;
    if (repeatOptions(movieFormat(captured,YES),screen,3,&seed) ||
        repeatOptions(captured,(MovieScreen){0},3,&seed)) return 60;
    MovieOptions full = captured;
    full.region = (MovieRegion){0};
    if (!repeatOptions(full,screen,3,&seed) || seed.region.enabled || seed.inkWindow) return 61;
    full = captured;
    full.expectedPixels.width -= 1;
    if (repeatOptions(full,screen,3,&seed) || !repeatOptions(captured,screen,3,&seed) ||
        !seed.region.enabled || seed.inkWindow || seed.startDelay != 3 ||
        !sameMovieScreen(screen,seed.lockedScreen) || !repeatMessage(seed).length) return 62;
    SCStreamConfiguration *config = [SCStreamConfiguration new];
    if (configureStream(config,seed,screen.bounds.size,2) ||
        !CGRectEqualToRect(config.sourceRect,CGRectMake(100,40,960,540)) ||
        config.width != 1920 || config.height != 1080 || config.showsCursor ||
        !config.capturesAudio || !config.captureMicrophone ||
        configureStream(config,seed,screen.bounds.size,1) != MovieRegionInvalid) return 63;
    NSPopUpButton *rate = movieOptionPicker(RSRFrameRate,NSZeroRect);
    NSPopUpButton *size = movieOptionPicker(RSRShortSide,NSZeroRect);
    NSPopUpButton *delay = movieDelayPicker(@"Delay");
    NSPopUpButton *colors = rsgGIFColorPicker(NSZeroRect,@"Colors");
    NSMutableArray<NSButton *> *checks = [NSMutableArray array];
    for (int i=0; i<4; ++i)
        [checks addObject:[NSButton checkboxWithTitle:@"" target:nil action:nil]];
    if (!applyMovieChoices(seed,rate,size,delay,colors,checks) || rate.titleOfSelectedItem.intValue != 60 ||
        size.indexOfSelectedItem != 1 || movieDelay(delay.indexOfSelectedItem) != 3 ||
        !checks[0].state || !checks[1].state || checks[2].state || !checks[3].state) return 64;
    if (!applyMovieChoices(movieDefaults(),rate,size,delay,colors,checks) || rate.titleOfSelectedItem.intValue != 30 ||
        size.indexOfSelectedItem != 2 || delay.indexOfSelectedItem ||
        checks[0].state || checks[1].state || !checks[2].state || checks[3].state) return 65;

    NSURL *original = [NSURL fileURLWithPath:@"/synthetic-original.mp4" isDirectory:NO];
    NSURL *target = [NSURL fileURLWithPath:@"/synthetic-another.mp4" isDirectory:NO];
    for (int action=0; action<11; ++action) {
        RSRepeatProbe *probe = [RSRepeatProbe new];
        EaClipRecordMenu *menu = probe;
        MovieScreen now = screen;
        if (action == 0) now.uuid.byte2 ^= 1;
        if (action == 1) now.bounds.origin.x += 1;
        if (action == 2) now.rotation = 180;
        if (action == 3) now.width = 1440;
        probe.screen = now;
        probe.denied = action == 4;
        __block BOOL live = action != 5;
        RSGRecordingCurrent current = ^BOOL{ return live; };
        @try {
            int code = [menu prepareRepeat:seed original:original current:current];
            if (action < 6) {
                int expected = action < 4 ? MovieDisplay : action == 4 ? MovieAccess : MovieRepeatExpired;
                if (code != expected || probe.panels || activeMenu || probe.starts) return 66;
                continue;
            }
            if (code || probe.panels != 1 || probe.selectedDisplay != screen.display ||
                !CGRectEqualToRect(probe.requested.selection,captured.region.selection) ||
                !CGSizeEqualToSize(probe.requested.imageSize,captured.region.imageSize) ||
                probe.starts || activeMenu != menu || !atomic_load(&interactiveBusy)) return 67;
            if ([menu prepareRepeat:seed original:original current:current] != MovieBusy ||
                probe.panels != 1 || [menu panel:nil validateURL:original error:NULL]) return 68;
            if (action == 7) live = NO;
            if (action == 8) { now.display++; probe.screen = now; }
            BOOL accepted = [menu acceptRecordingChoice:action == 6 ? NSModalResponseCancel : NSModalResponseOK
                target:action == 9 ? original : target selected:screen.display required:screen.display];
            if (action == 10) {
                if (!accepted || probe.starts) return 69;
                live = NO; // source retired during the microphone prompt
                if ([menu repeatStatus] != MovieRepeatExpired) return 70;
                [menu complete:MovieOK];
            } else {
                int expected = action == 6 ? MovieOK : action == 7 ? MovieRepeatExpired :
                    action == 8 ? MovieDisplay : MovieExists;
                if (accepted || probe.result != expected || menu->_cancelled != (action == 6)) return 71;
            }
            if (activeMenu || atomic_load(&interactiveBusy) || probe.starts || menu->_repeatCurrent ||
                menu->_originalOutput) return 72;
        } @finally {
            if (activeMenu == menu) [menu complete:MovieOK];
        }
    }
    puts("Record Again restored screen, region and recording choices without auto-start");
    return 0;
}

+ (int)checkRecordingDefaults {
    // The same Rust decoder and native controls as a new recording, using
    // no installed preferences, save panel, display, permission or device.
    static const char json[] =
        "{\"version\":1,\"format\":\"gif\",\"fps\":16,\"shortSide\":1080,\"delay\":5,"
        "\"gifColors\":128,\"showCursor\":false,\"annotate\":true}";
    RSRDefaults saved = {0};
    if (!rustshot_record_defaults_fixture((const uint8_t *)json,sizeof(json)-1,&saved)) return 80;
    MovieOptions initial = movieFromDefaults(saved);
    if (!initial.gif || initial.fps != 16 || initial.shortSide != 1080 || initial.startDelay != 5 ||
        initial.gifColors != 128 || initial.cursor || !initial.annotate || initial.systemAudio ||
        initial.microphone || initial.inkWindow || initial.lockedScreen.display || initial.region.enabled) return 81;
    EaClipRecordMenu *menu = [EaClipRecordMenu new];
    menu->_rate = movieOptionPicker(RSRFrameRate,NSMakeRect(291,45,169,28));
    menu->_resolution = movieOptionPicker(RSRShortSide,NSMakeRect(63,45,222,28));
    menu->_gifColors = rsgGIFColorPicker(NSMakeRect(72,45,84,28),@"Colors");
    NSPopUpButton *delay = movieDelayPicker(@"Start in");
    NSMutableArray<NSButton *> *checks = [NSMutableArray array];
    for (int i=0; i<4; ++i)
        [checks addObject:[NSButton checkboxWithTitle:@"" target:nil action:nil]];
    menu->_audio = checks[0];
    menu->_mic = checks[1];
    if (!applyMovieChoices(initial,menu->_rate,menu->_resolution,delay,menu->_gifColors,checks)) return 82;
    [menu showFormatControls:initial.gif];
    if (!menu->_rate.hidden || !menu->_resolution.hidden || menu->_gifColors.hidden ||
        menu->_gifColors.titleOfSelectedItem.intValue != 128 || movieDelay(delay.indexOfSelectedItem) != 5 ||
        menu->_audio.enabled || menu->_mic.enabled || checks[0].state || checks[1].state ||
        checks[2].state || !checks[3].state) return 83;
    SCStreamConfiguration *config = [SCStreamConfiguration new];
    CGSize size = CGSizeMake(1920,1080);
    MovieOptions current = initial;
    if (!readMovieChoices(&current,menu->_rate,menu->_resolution,delay,menu->_gifColors,checks)) return 84;
    MovieOptions gif = movieFormat(current,YES);
    if (configureStream(config,gif,size,2) || config.width != 1280 || config.height != 720 ||
        config.capturesAudio || config.captureMicrophone || config.showsCursor ||
        CMTimeCompare(config.minimumFrameInterval,CMTimeMake(1,RSGRecordFPS)) ||
        gif.startDelay != 5 || gif.gifColors != 128 || !gif.annotate) return 85;

    // Switching back to MP4 restores the MP4 rate and resolution, with
    // both audio inputs still unchecked until the user opts in.
    [menu showFormatControls:NO];
    if (menu->_rate.hidden || menu->_resolution.hidden || !menu->_gifColors.hidden ||
        !menu->_audio.enabled || !menu->_mic.enabled || checks[0].state || checks[1].state ||
        !readMovieChoices(&current,menu->_rate,menu->_resolution,delay,menu->_gifColors,checks)) return 86;
    MovieOptions mp4 = movieFormat(current,NO);
    if (mp4.gif || configureStream(config,mp4,size,2) || config.width != 1920 || config.height != 1080 ||
        config.capturesAudio || config.captureMicrophone || config.showsCursor ||
        CMTimeCompare(config.minimumFrameInterval,CMTimeMake(1,16))) return 87;

    [menu->_rate selectItemAtIndex:1]; // Original Mac 15 fps setting.
    [menu->_resolution selectItemAtIndex:0];
    [delay selectItemAtIndex:0];
    checks[0].state = checks[1].state = checks[2].state = NSControlStateValueOn;
    checks[3].state = NSControlStateValueOff;
    if (!readMovieChoices(&current,menu->_rate,menu->_resolution,delay,menu->_gifColors,checks) ||
        current.fps != 15 || current.shortSide != 720 || current.startDelay ||
        !current.systemAudio || !current.microphone || !current.cursor || current.annotate) return 88;
    [menu showFormatControls:YES];
    if (checks[0].state || checks[1].state || movieFormat(current,YES).microphone ||
        movieFormat(current,YES).systemAudio) return 89;
    [menu showFormatControls:NO];
    if (!checks[0].state || !checks[1].state) return 90;
    if (!applyMovieChoices(initial,menu->_rate,menu->_resolution,delay,menu->_gifColors,checks) ||
        checks[0].state || checks[1].state || menu->_rate.titleOfSelectedItem.intValue != 16 ||
        movieDelay(delay.indexOfSelectedItem) != 5 || activeMenu || atomic_load(&interactiveBusy)) return 91;
    puts("Recording defaults checked saved choices, MP4 and silent GIF settings without starting capture.");
    return 0;
}

+ (int)checkCountdown {
    if (!NSThread.isMainThread || activeMenu) return 1;
    int defaults = [self checkRecordingDefaults];
    if (defaults) return defaults;
    NSPopUpButton *colors = rsgGIFColorPicker(NSMakeRect(72,45,84,28),@"Colors");
    if (colors.numberOfItems != 3 || colors.titleOfSelectedItem.intValue != 256 ||
        movieFormat(movieDefaults(),YES).gifColors != 256) return 21;
    MovieOptions limited = movieDefaults();
    [colors selectItemAtIndex:0];
    limited.gifColors = colors.titleOfSelectedItem.intValue;
    if (movieFormat(limited,YES).gifColors != 64) return 22;
    NSPopUpButton *picker = movieDelayPicker(@"Test");
    if (picker.numberOfItems != 6 || picker.indexOfSelectedItem != 0) return 2;
    for (NSInteger i = 0; i < picker.numberOfItems; ++i) {
        [picker selectItemAtIndex:i];
        if (movieDelay(picker.indexOfSelectedItem) != picker.titleOfSelectedItem.intValue) return 3;
    }
    for (int action = 0; action < 10; ++action) {
        RSCountdownProbe *probe = [RSCountdownProbe new];
        EaClipRecordMenu *menu = probe;
        activeMenu = menu;
        atomic_store(&interactiveBusy, true);
        menu->_options = movieFormat(movieDefaults(), action % 2);
        menu->_options.startDelay = action == 0 ? 0 : 3;
        EaClipOffscreenCountdown *panel = [EaClipOffscreenCountdown new];
        [menu beginRecording:panel];
        if (action == 0) {
            if (probe.starts != 1 || menu->_timer || menu->_countdown) return 4;
            [menu complete:MovieOK];
            continue;
        }
        NSTimer *tick = menu->_timer;
        NSTimeInterval since = menu->_countdownStart;
        if (![panel checkOffscreenSeconds:3] || !tick.valid || probe.starts ||
            [menu requestPauseChange] != MovieTransition || menu->_movie) return 5;
        [menu tickCountdown:nil now:since+5];
        [menu tickCountdown:tick now:since+1.25];
        [menu languageChanged:nil];
        if (![panel checkOffscreenSeconds:2] || menu->_countdownStart != since) return 6;
        [menu tickCountdown:tick now:since+2.99];
        if (![panel checkOffscreenSeconds:1] || probe.starts) return 7;
        if (action == 1) {
            if (![panel pressCancelForTest]) return 8;
        } else if (action == 2) {
            [menu stop:nil];
        } else if (action == 3) {
            [menu interruptCountdown:nil];
        } else if (action == 4) {
            panel.displayGone = YES;
            [menu displayChanged:nil];
        } else if (action == 7) {
            NSWindow *window = panel.window;
            if (rustshotTestRecordKey(window,0x6d,0,NO,YES,nil) ||
                !rustshotTestRecordKey(window,0x65,0,YES,YES,nil) || !tick.valid ||
                !rustshotTestRecordKey(window,0x65,0,NO,YES,nil) || !menu->_cancelled ||
                rustshotTestRecordKey(window,0x65,0,NO,YES,nil)) return 30;
        } else {
            [menu tickCountdown:tick now:since+3];
            if (probe.starts != 1 || menu->_countdown || menu->_options.startDelay ||
                menu->_elapsed != 0 || menu->_startTime != 0) return 9;
            [menu tickCountdown:tick now:since+4];
            if (probe.starts != 1) return 10;
            menu->_pause = [NSMenuItem new];
            menu->_pause.enabled = YES;
            if (action == 8 || action == 9) {
                menu->_target = [NSURL fileURLWithPath:@"/synthetic-paused.mp4"];
                menu->_bar = [[EaClipRecordBar alloc] initForRecording:menu];
                menu->_save = [NSMenuItem new];
                EaClipOffscreenRecordOverlay *overlay = nil;
                if (action == 9) {
                    overlay = [EaClipOffscreenRecordOverlay new];
                    menu->_overlay = overlay;
                    overlay.recordTarget = menu;
                    if (![overlay offscreenInputWithDraft:NO] || overlay.displayReads != 1) return 46;
                    [overlay deactivate];
                    overlay.changedScale = YES;
                }
                [menu displayPaused];
                // F9 while paused saves the movie. F10 after a scale change
                // must also preserve completed parts, never resume recording.
                if (!rustshotTestRecordKey(menu->_bar,action == 8 ? 0x65 : 0x6d,0,NO,YES,nil) ||
                    !menu->_finishRequested || menu->_cancelled || probe.finishes != 1 ||
                    menu->_bar || probe.seals || probe.starts != 1) return action == 8 ? 42 : 47;
                if (overlay && overlay.displayReads != 2) return 48;
            } else {
                menu->_paused = YES;
                if ([menu requestPauseChange] || probe.starts != 2 || menu->_timer) return 11;
            }
            [menu complete:MovieOK];
        }
        [menu tickCountdown:tick now:since+10];
        int expectedStarts = action >= 8 ? 1 : (action == 5 || action == 6 ? 2 : 0);
        if (activeMenu || atomic_load(&interactiveBusy) || menu->_countdown || menu->_timer ||
            tick.valid || [panel pressCancelForTest] || probe.starts != expectedStarts)
            return 12;
    }
    int keys = [self checkRecordingKeys];
    if (!keys) puts("Offscreen recording F9/F10 focus, countdown, pause and stale shortcuts passed");
    return keys ?: [self checkRecordAgain];
}
#endif
@end

#ifdef RUSTSHOT_SMOKE
int rustshot_movie_countdown_smoke(void) {
    @autoreleasepool {
        if (@available(macOS 15.0, *)) return [EaClipRecordMenu checkCountdown];
        return -1;
    }
}
#endif

bool rustshot_movie_busy(void) { return atomic_load(&interactiveBusy); }

static BOOL moviePrompt;
bool rustshot_movie_idle(void) {
    return NSThread.isMainThread && !moviePrompt && !rustshot_movie_busy() &&
        !atomic_load(&programmaticMovies);
}

static int interactiveMovie(bool start, uint32_t displayID, MovieRegion region) {
    @autoreleasepool {
        if (@available(macOS 15.0, *)) {
            if (!NSThread.isMainThread) return MovieThread;
            if (!start) {
                if (!activeMenu) return MovieIdle;
                [activeMenu stop:nil];
                return MovieOK;
            }
            if (activeMenu || moviePrompt) return MovieBusy;
            if (region.enabled && (!displayID || !validRegion(region))) return MovieRegionInvalid;
            if (!CGPreflightScreenCaptureAccess()) {
                moviePrompt = YES;
                @try { if (!CGRequestScreenCaptureAccess()) return MovieAccess; }
                @finally { moviePrompt = NO; }
            }
            activeMenu = [EaClipRecordMenu new];
            atomic_store(&interactiveBusy, true);
            rsgPauseMovie();
            [activeMenu chooseOutput:displayID region:region];
            return MovieOK;
        }
        return MovieUnsupported;
    }
}

int rustshot_movie_interactive(bool start, uint32_t displayID) {
    return interactiveMovie(start, displayID, (MovieRegion){0});
}

int rustshot_movie_toggle_pause(void) {
    @autoreleasepool {
        if (@available(macOS 15.0, *)) {
            if (!NSThread.isMainThread) return MovieThread;
            if (!activeMenu) return MovieIdle;
            return [activeMenu requestPauseChange];
        }
        return MovieUnsupported;
    }
}

int rustshot_movie_region(uint32_t displayID, CGRect selectionPixels, CGSize imagePixels) {
    return interactiveMovie(true, displayID, (MovieRegion){true, selectionPixels, imagePixels});
}

int rustshot_movie_countdown_test(void) {
    const int expected[] = {0,1,2,3,5,10};
    if (movieDefaults().startDelay || movieDelay(-1) != -1 || movieDelay(6) != -1) return 1;
    for (int i = 0; i < 6; ++i) {
        MovieOptions options = movieDefaults();
        int seconds = options.startDelay = movieDelay(i);
        if (seconds != expected[i] || movieFormat(options,YES).startDelay != seconds ||
            movieFormat(options,NO).startDelay != seconds) return 2;
        if (!seconds) continue;
        for (int t = 0; t < seconds; ++t) {
            if (movieCountdownLeft(seconds,100,100+t) != seconds-t ||
                movieCountdownLeft(seconds,100,100+t+.999) != seconds-t) return 3;
        }
        if (movieCountdownLeft(seconds,100,100+seconds) ||
            movieCountdownLeft(seconds,100,110+seconds)) return 4;
    }
    if (movieCountdownLeft(3,10,9) != -1 || movieCountdownLeft(3,10,NAN) != -1 ||
        movieCountdownLeft(3,INFINITY,1) != -1 || movieCountdownLeft(0,10,11) != -1) return 5;
    // Force a change of binary exponent during the countdown. Check the
    // previous representable instant too, so we can't start a tick early.
    NSTimeInterval start = nextafter(126., INFINITY);
    for (int tick = 1; tick <= 10; ++tick) {
        NSTimeInterval boundary = start + tick;
        if (movieCountdownLeft(10,start,nextafter(boundary,-INFINITY)) != 11-tick ||
            movieCountdownLeft(10,start,boundary) != 10-tick) return 6;
    }
    if (movieCountdownLeft(3,start,start+3) != 0) return 7;
    return 0;
}

// Exercise both cancellation waits with no screen query, live stream,
// authorization prompt, microphone or file. A wakeup must beat the deadline.
int rustshot_movie_cancel_test(void) {
    @autoreleasepool {
        if (@available(macOS 15.0, *)) {
            BOOL waiting = YES;
            if (claimMicrophoneReply(NO, NO, &waiting) || claimMicrophoneReply(YES, YES, &waiting))
                return 1;
            if (!claimMicrophoneReply(YES, NO, &waiting) || claimMicrophoneReply(YES, NO, &waiting))
                return 2;
            for (int phase = 0; phase < 2; phase++) {
                EaClipMovie *movie = [EaClipMovie new];
                if (phase && ![movie claimStart]) return 3;
                dispatch_semaphore_t entered = dispatch_semaphore_create(0);
                dispatch_semaphore_t done = dispatch_semaphore_create(0);
                __block int result = MovieOK;
                dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
                    @autoreleasepool {
                        dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_SEC);
                        dispatch_semaphore_signal(entered);
                        result = phase ? [movie waitForStart:YES deadline:deadline]
                                       : [movie waitForContent:deadline];
                        dispatch_semaphore_signal(done);
                    }
                });
                if (dispatch_semaphore_wait(entered, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC))) {
                    [movie cancelStartup];
                    return 4;
                }
                [movie cancelStartup];
                if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)))
                    return 5 + phase;
                if (result != MovieStartupCancelled || [movie claimStart] || [movie running])
                    return 7 + phase;
            }
            // A successful resume can precede delivery of the main-thread
            // reply. Stop must seal the new recording instead of cancelling it.
            EaClipMovie *resuming = [EaClipMovie new];
            if (![resuming claimStart]) return 9;
            [resuming recordingOutputDidStartRecording:nil];
            if ([resuming cancelStartup] || [resuming startupCancelled]) return 10;
            if ([[EaClipRecordMenu new] requestPauseChange] != MovieTransition) return 11;
            return 0;
        }
        return -1;
    }
}

// Isolated tests construct only a configuration object. No SCStream, display
// enumeration, device lookup, TCC prompt or live input is involved.
int rustshot_movie_config_test(void) {
    @autoreleasepool {
        if (@available(macOS 15.0, *)) {
            SCStreamConfiguration *config = [SCStreamConfiguration new];
            MovieOptions options = movieDefaults();
            CGSize points = CGSizeMake(1440, 900);
            if (configureStream(config, options, points, 2) || config.width != 2880 ||
                config.height != 1800 || !config.showsCursor || config.captureMicrophone ||
                config.capturesAudio || CMTimeCompare(config.minimumFrameInterval, CMTimeMake(1, 30)))
                return 1;
            options.fps = 60;
            options.shortSide = 720;
            options.systemAudio = true;
            options.cursor = false;
            options.region = (MovieRegion){true, CGRectMake(200, 80, 1920, 1080), CGSizeMake(2880, 1800)};
            if (configureStream(config, options, points, 2) || config.width != 1280 ||
                config.height != 720 || config.showsCursor || !config.capturesAudio ||
                config.captureMicrophone || CMTimeCompare(config.minimumFrameInterval, CMTimeMake(1, 60)) ||
                !CGRectEqualToRect(config.sourceRect, CGRectMake(100, 40, 960, 540))) return 2;
            if (configureStream(config, options, points, 1) != MovieRegionInvalid) return 3;
            options.region.selection = CGRectMake(2800, 0, 128, 96);
            if (configureStream(config, options, points, 2) != MovieRegionInvalid) return 4;
            options.region.selection = CGRectZero;
            if (configureStream(config, options, points, 2) != MovieRegionInvalid) return 5;
            options.region.selection = CGRectMake(NAN, 0, 200, 100);
            if (configureStream(config, options, points, 2) != MovieRegionInvalid) return 6;
            options.region.selection = CGRectMake(3, 5, 201, 101);
            if (configureStream(config, options, points, 2) || config.width != 200 ||
                config.height != 100 || !CGRectEqualToRect(config.sourceRect, CGRectMake(1.5, 2.5, 100.5, 50.5)))
                return 7;
            options.region.enabled = NO;
            options.expectedPixels = CGSizeMake(2880,1800);
            if (configureStream(config, options, points, 1) != MovieRegionInvalid ||
                configureStream(config, options, points, 2)) return 8;
            options.microphone = options.systemAudio = YES;
            MovieOptions gif = movieFormat(options, YES);
            if (!gif.gif || gif.microphone || gif.systemAudio || gif.fps != 10 ||
                configureStream(config,gif,points,2) || config.captureMicrophone || config.capturesAudio ||
                CMTimeCompare(config.minimumFrameInterval,CMTimeMake(1,10)) ||
                !options.microphone || !options.systemAudio || options.gif) return 9;
            return 0;
        }
        return -1;
    }
}

static NSURL *movieTestFolder(void) {
    char path[PATH_MAX];
    if (!realpath(NSTemporaryDirectory().fileSystemRepresentation, path)) return nil;
    NSURL *tmp = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:YES relativeToURL:nil];
    NSURL *base = [tmp URLByAppendingPathComponent:NSUUID.UUID.UUIDString isDirectory:YES];
    if (![NSFileManager.defaultManager createDirectoryAtURL:base withIntermediateDirectories:NO
        attributes:@{NSFilePosixPermissions: @(0700)} error:NULL]) return nil;
    return base;
}

// One 30 fps frame of 48 kHz PCM. The sync fixture uses a short 1200 Hz
// test pulse. All other fixtures keep a silent track or omit audio entirely.
static BOOL writeFixturePCM(AVAssetWriterInput *audio, int index, BOOL pulse) {
    AudioStreamBasicDescription pcm = {
        .mSampleRate = 48000, .mFormatID = kAudioFormatLinearPCM,
        .mFormatFlags = kLinearPCMFormatFlagIsSignedInteger | kLinearPCMFormatFlagIsPacked,
        .mFramesPerPacket = 1, .mBytesPerPacket = 2, .mBytesPerFrame = 2,
        .mChannelsPerFrame = 1, .mBitsPerChannel = 16
    };
    CMAudioFormatDescriptionRef format = NULL;
    CMBlockBufferRef data = NULL;
    CMSampleBufferRef buffer = NULL;
    BOOL ok = NO;
    int16_t samples[1600] = {0};
    if (pulse) {
        for (int i=0; i<1600; ++i) samples[i] = (int16_t)lrint(10000*sin(2*M_PI*i/40.));
    }
    if (!CMAudioFormatDescriptionCreate(NULL,&pcm,0,NULL,0,NULL,NULL,&format) &&
        !CMBlockBufferCreateWithMemoryBlock(NULL,NULL,sizeof(samples),NULL,NULL,0,sizeof(samples),0,&data) &&
        !CMBlockBufferReplaceDataBytes(samples,data,0,sizeof(samples)) &&
        !CMAudioSampleBufferCreateReadyWithPacketDescriptions(NULL,data,format,1600,
                CMTimeMake(index*1600,48000),NULL,&buffer)) {
        ok = [audio appendSampleBuffer:buffer];
    }
    if (buffer) CFRelease(buffer);
    if (data) CFRelease(data);
    if (format) CFRelease(format);
    return ok;
}

static BOOL writeFixtureFrame(AVAssetWriterInputPixelBufferAdaptor *adaptor, int frame, int flashAt) {
    CVPixelBufferRef pixels = NULL;
    if (CVPixelBufferCreate(NULL, 320, 180, kCVPixelFormatType_32BGRA, NULL, &pixels) != kCVReturnSuccess) {
        return NO;
    }
    if (CVPixelBufferLockBaseAddress(pixels, 0) != kCVReturnSuccess) {
        CVPixelBufferRelease(pixels);
        return NO;
    }
    BOOL flash = flashAt >= 0 && frame >= flashAt && frame < flashAt+4;
    if (flashAt >= 0) {
        uint8_t *base = CVPixelBufferGetBaseAddress(pixels);
        for (size_t y=0; y<180; ++y) {
            uint32_t *row = (uint32_t *)(base+y*CVPixelBufferGetBytesPerRow(pixels));
            for (size_t x=0; x<320; ++x) row[x] = flash ? 0xffeeeeee : 0xff101010;
        }
    } else {
        memset(CVPixelBufferGetBaseAddress(pixels), 8*frame, CVPixelBufferGetDataSize(pixels));
    }
    CVPixelBufferUnlockBaseAddress(pixels, 0);
    BOOL ok = [adaptor appendPixelBuffer:pixels withPresentationTime:CMTimeMake(frame, 30)];
    CVPixelBufferRelease(pixels);
    return ok;
}

// No display, microphone, screen permission or user's files are involved.
static int writeMovieFixture(NSURL *url, BOOL includeAudio, int frameCount, int flashAt) {
    AVAssetWriter *writer = [[AVAssetWriter alloc] initWithURL:url
                                                     fileType:AVFileTypeMPEG4 error:NULL];
    NSDictionary *settings = @{ AVVideoCodecKey: AVVideoCodecTypeH264,
                                AVVideoWidthKey: @320, AVVideoHeightKey: @180,
                                AVVideoCompressionPropertiesKey: @{AVVideoAllowFrameReorderingKey: @NO} };
    AVAssetWriterInput *input = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo
                                                                  outputSettings:settings];
    AVAssetWriterInputPixelBufferAdaptor *adaptor =
        [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:input
                                                                  sourcePixelBufferAttributes:nil];
    if (![writer canAddInput:input]) return MovieCodec;
    [writer addInput:input];
    AVAssetWriterInput *audio = nil;
    if (includeAudio) {
        audio = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio
            outputSettings:@{AVFormatIDKey:@(kAudioFormatMPEG4AAC),AVSampleRateKey:@48000,
                             AVNumberOfChannelsKey:@1,AVEncoderBitRateKey:@64000}];
        if (![writer canAddInput:audio]) return MovieCodec;
        [writer addInput:audio];
    }
    if (![writer startWriting]) return MovieCodec;
    [writer startSessionAtSourceTime:kCMTimeZero];
    // AAC and H.264 may back-pressure each other after different amounts
    // of buffered data. Feed whichever input is ready with its own clock.
    int videoFrame = 0, audioFrame = audio ? 0 : frameCount;
    NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 15;
    while (videoFrame < frameCount || audioFrame < frameCount) {
        BOOL progress = NO, ok = YES;
        if (videoFrame < frameCount && input.readyForMoreMediaData) {
            ok = writeFixtureFrame(adaptor,videoFrame,flashAt);
            if (ok && ++videoFrame == frameCount && audioFrame < frameCount) [input markAsFinished];
            progress = YES;
        }
        if (ok && audioFrame < frameCount && audio.readyForMoreMediaData) {
            BOOL pulse = flashAt >= 0 && audioFrame >= flashAt && audioFrame < flashAt+4;
            ok = writeFixturePCM(audio,audioFrame,pulse);
            if (ok && ++audioFrame == frameCount && videoFrame < frameCount) [audio markAsFinished];
            progress = YES;
        }
        if (!ok || writer.status != AVAssetWriterStatusWriting ||
            NSProcessInfo.processInfo.systemUptime >= deadline) {
            fprintf(stderr,"RustShot fixture stopped: video=%d audio=%d frames=%d error=%ld\n",
                    videoFrame,audioFrame,frameCount,(long)writer.error.code);
            if (writer.status == AVAssetWriterStatusWriting) [writer cancelWriting];
            return MovieFailed;
        }
        if (!progress) usleep(2000);
    }
    [writer endSessionAtSourceTime:CMTimeMake(frameCount, 30)];
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    [writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_SEC)))
        return MovieTimeout;
    return writer.status == AVAssetWriterStatusCompleted ? MovieOK : MovieFailed;
}

static int writeSyntheticMovie(NSURL *url, BOOL silentTrack) {
    return writeMovieFixture(url,silentTrack,30,-1);
}

#import "macos_record_sync_test.h"

#ifdef RUSTSHOT_SMOKE
// The offscreen player test needs an actual AAC track, without using a
// microphone, the screen, or audible samples.
int rustshot_movie_silent_fixture(NSURL *url) { return writeSyntheticMovie(url,YES); }
#endif

static BOOL continuousSamples(AVURLAsset *asset, AVMediaType type) {
    NSArray<AVAssetTrack *> *tracks = [asset tracksWithMediaType:type];
    if (tracks.count != 1) return NO;
    // Verify playback, including edits trimming AAC priming and the video
    // splice. Compressed packets can include decoder-only samples and carry
    // no individual duration. The fixture is 30 fps and 48 kHz throughout.
    BOOL video = [type isEqualToString:AVMediaTypeVideo];
    NSDictionary *settings = video ?
        @{(__bridge NSString *)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA)} :
        @{AVFormatIDKey:@(kAudioFormatLinearPCM),AVLinearPCMBitDepthKey:@16,
          AVLinearPCMIsFloatKey:@NO,AVLinearPCMIsBigEndianKey:@NO};
    AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:asset error:NULL];
    AVAssetReaderTrackOutput *out = [AVAssetReaderTrackOutput
        assetReaderTrackOutputWithTrack:tracks.firstObject outputSettings:settings];
    if (![reader canAddOutput:out]) return NO;
    [reader addOutput:out];
    if (![reader startReading]) return NO;
    double previous = 0, lastStart = -1, decoded = 0;
    int count = 0;
    const char *track = video ? "video" : "audio";
    for (;;) {
        CMSampleBufferRef sample = [out copyNextSampleBuffer];
        if (!sample) break;
        CMItemCount samples = CMSampleBufferGetNumSamples(sample);
        if (!samples) {
            CFRelease(sample);
            continue;
        }
        double time = CMTimeGetSeconds(CMSampleBufferGetOutputPresentationTimeStamp(sample));
        double duration = CMTimeGetSeconds(CMSampleBufferGetOutputDuration(sample));
        double media = video ? 1./30. : samples/48000.;
        BOOL hasData = video ? CMSampleBufferGetImageBuffer(sample) != NULL :
            CMSampleBufferGetTotalSampleSize(sample) > 0;
        if (!isfinite(duration) || duration <= 0) duration = media;
        if (!hasData || !isfinite(time) || time + .001 < lastStart || time - previous > .10) {
            fprintf(stderr,"Joined fixture %s discontinuity #%d: previous=%.6f pts=%.6f duration=%.6f samples=%ld data=%d\n",
                    track,count,previous,time,duration,(long)samples,hasData);
            CFRelease(sample);
            return NO;
        }
        ++count;
        decoded += media;
        lastStart = time;
        previous = MAX(previous,time + duration);
        CFRelease(sample);
    }
    BOOL ok = previous > 1.9 && previous < 2.1 && decoded > 1.9 && decoded < 2.1 &&
              reader.status == AVAssetReaderStatusCompleted;
    if (!ok) fprintf(stderr,"Joined fixture %s: buffers=%d end=%.6f decoded=%.6f status=%ld error=%ld\n",
                     track,count,previous,decoded,(long)reader.status,(long)reader.error.code);
    return ok;
}

// Real H.264 + AAC clips, sealed and joined using the same worker paths as
// pause/resume. No stream, general pasteboard, microphone, screen or gallery.
int rustshot_movie_pause_test(void) {
    @autoreleasepool {
        if (@available(macOS 15.0, *)) {
            NSURL *base = movieTestFolder();
            if (!base) return 1;
            NSURL *target = [base URLByAppendingPathComponent:@"joined.mp4"];
            NSMutableArray<RSMoviePart *> *parts = [NSMutableArray array];
            NSURL *pending = nil;
            @try {
                for (int i=0; i<2; ++i) {
                    if (stageMovie(target,&pending)) return 2;
                    if (writeSyntheticMovie(pending,YES)) return 3;
                    EaClipMovie *movie = [EaClipMovie new];
                    movie.target = target;
                    if (![movie bindTemporary:pending]) return 21;
                    [movie rememberOutput];
                    [movie recordingOutputDidStartRecording:nil];
                    if ([movie cancelStartup]) return 22;
                    [movie recordingOutputDidFinishRecording:nil];
                    if ([movie seal:NO]) return 4;
                    RSMoviePart *part = [[RSMoviePart alloc] initWithSealedURL:pending];
                    if (!part || !part.unchanged) return 5;
                    [parts addObject:part];
                    pending = nil;
                }
                // A destination collision cannot discard the captured parts.
                NSData *existing = [@"keep" dataUsingEncoding:NSUTF8StringEncoding];
                if (![existing writeToURL:target options:NSDataWritingWithoutOverwriting error:NULL]) return 6;
                if (saveParts(parts,target,NULL,NULL) != MovieExists || !parts[0].unchanged || !parts[1].unchanged ||
                    ![[NSData dataWithContentsOfURL:target] isEqual:existing]) return 7;
                struct stat output, actual;
                BOOL missingAudio = YES;
                if (unlink(target.fileSystemRepresentation) || saveParts(parts,target,&output,&missingAudio)) return 8;
                if (missingAudio) return 27;
                if (!movieIdentity(target,&actual) || output.st_ino != actual.st_ino ||
                    output.st_dev != actual.st_dev) return 19;
                AVURLAsset *joined = [AVURLAsset URLAssetWithURL:target options:nil];
                if (!continuousSamples(joined,AVMediaTypeVideo)) return 9;
                if (!continuousSamples(joined,AVMediaTypeAudio)) return 10;
                if (parts[0].unchanged || parts[1].unchanged) return 11;
                // Simulate stopping from a paused state with just one segment.
                NSURL *single = [base URLByAppendingPathComponent:@"single.mp4"];
                if (stageMovie(single,&pending) ||
                    ![NSFileManager.defaultManager copyItemAtURL:target toURL:pending error:NULL]) return 12;
                RSMoviePart *part = [[RSMoviePart alloc] initWithSealedURL:pending];
                if (!part || saveParts(@[part],single,NULL,&missingAudio)) return 13;
                if (missingAudio) return 28;
                pending = nil;
                BOOL valid = hasVideo(single);
                unlink(single.fileSystemRepresentation);
                if (!valid) return 14;
                // Explicit discard removes only the session's own part.
                if (stageMovie(single,&pending) ||
                    ![NSFileManager.defaultManager copyItemAtURL:target toURL:pending error:NULL]) return 15;
                RSMoviePart *cancelled = [[RSMoviePart alloc] initWithSealedURL:pending];
                if (!cancelled) return 16;
                if (!discardParts(@[cancelled])) return 20;
                if (cancelled.unchanged || !hasVideo(target)) return 17;
                pending = nil;
                // Discarding a live part must not delete a replacement file.
                EaClipMovie *active = [EaClipMovie new];
                if (stageMovie(single,&pending) || ![active bindTemporary:pending] ||
                    ![NSFileManager.defaultManager copyItemAtURL:target toURL:pending error:NULL]) return 23;
                [active rememberOutput];
                if (renamex_np(pending.fileSystemRepresentation,single.fileSystemRepresentation,RENAME_EXCL))
                    return 24;
                @try {
                    if (![existing writeToURL:pending options:NSDataWritingWithoutOverwriting error:NULL]) return 25;
                    [active recordingOutputDidFinishRecording:nil];
                    if ([active seal:YES] != MovieCleanup || [active abortStart] ||
                        ![[NSData dataWithContentsOfURL:pending] isEqual:existing]) return 26;
                } @finally {
                    unlink(single.fileSystemRepresentation);
                }
                return 0;
            } @catch (NSException *exception) {
                return 18;
            } @finally {
                discardMovie(pending);
                discardParts(parts);
                unlink(target.fileSystemRepresentation);
                rmdir(base.fileSystemRepresentation);
            }
        }
        return -1;
    }
}

// Offscreen production path. Encode synthetic H.264 parts, join when paused,
// and verify the published GIF, a competing writer, cancellation and a
// replacement destination. Never start a stream, show a panel or index a file.
int rustshot_movie_gif_test(void) {
    @autoreleasepool {
        NSURL *base = movieTestFolder();
        if (!base) return 1;
        NSURL *folder = [base URLByAppendingPathComponent:@"output" isDirectory:YES];
        NSURL *moved = [base URLByAppendingPathComponent:@"old" isDirectory:YES];
        NSURL *target = [folder URLByAppendingPathComponent:@"recording.gif"];
        NSFileManager *fm = NSFileManager.defaultManager;
        NSURL *pending = nil;
        NSMutableArray<RSMoviePart *> *parts = [NSMutableArray array];
        @try {
            if (![fm createDirectoryAtURL:folder withIntermediateDirectories:NO attributes:nil error:NULL]) return 2;
            NSData *existing = [@"original" dataUsingEncoding:NSUTF8StringEncoding];
            for (int mode = 0; mode < 4; ++mode) {
                struct stat bound = {0}, published = {0}, actual = {0};
                __attribute__((objc_precise_lifetime)) NSFileHandle *hold = gifOutputFolder(target,&bound);
                if (!hold || !bound.st_ino) return 3;
                for (int i=0; i<(mode == 0 ? 2 : 1); ++i) {
                    if (stageGifMovie(&pending)) return 4;
                    if (stat(pending.URLByDeletingLastPathComponent.fileSystemRepresentation,&actual) ||
                        (actual.st_mode & 0777) != 0700 || actual.st_uid != geteuid()) return 5;
                    if (writeSyntheticMovie(pending,NO)) return 6;
                    RSMoviePart *part = [[RSMoviePart alloc] initWithSealedURL:pending];
                    if (!part) return 7;
                    [parts addObject:part];
                    pending = nil;
                }
                if (mode == 3 && (![fm moveItemAtURL:folder toURL:moved error:NULL] ||
                    ![fm createDirectoryAtURL:folder withIntermediateDirectories:NO attributes:nil error:NULL]))
                    return 9;
                RSGifJob *job = [RSGifJob new];
                __block uint32_t count = 0;
                NSString *failure = nil;
                int status = saveGifParts(parts,target,bound,64,job,&published,&failure,
                    ^(uint32_t done, uint32_t total) {
                        if (done <= total) count = done > total/2 ? done-total/2 : done;
                        // Race the final rename, after the initial existence check.
                        if (mode == 1 && done == 1)
                            [existing writeToURL:target options:NSDataWritingWithoutOverwriting error:NULL];
                        if (mode == 2 && done == 1) [job cancel];
                    });
                for (RSMoviePart *part in parts)
                    if ([fm fileExistsAtPath:part.url.URLByDeletingLastPathComponent.path]) return 10;
                [parts removeAllObjects];
                if (mode == 0) {
                    if (status || !movieIdentity(target,&actual) || !sameMovieFile(&published,&actual) ||
                        (actual.st_mode & 0077) || count < 19 || count > 21) {
                        fprintf(stderr,"GIF recording test: status=%d frames=%u detail=%s\n",
                            status,count,failure.UTF8String ?: "");
                        return 11;
                    }
                    NSData *bytes = [NSData dataWithContentsOfURL:target];
                    if (bytes.length < 13 || (((const uint8_t *)bytes.bytes)[10] & 0x87) != 0x85) return 12;
                    CGImageSourceRef gif = CGImageSourceCreateWithData((__bridge CFDataRef)bytes,NULL);
                    if (!gif) return 12;
                    BOOL valid = CGImageSourceGetCount(gif) == count && CGImageSourceGetType(gif) &&
                        CFEqual(CGImageSourceGetType(gif),CFSTR("com.compuserve.gif"));
                    CGImageRef frame = CGImageSourceCreateImageAtIndex(gif,count-1,NULL);
                    valid = valid && frame && CGImageGetWidth(frame) == 320 && CGImageGetHeight(frame) == 180;
                    if (frame) CGImageRelease(frame);
                    CFRelease(gif);
                    if (!valid) return 13;
                    [job cancel];
                    if (job.cancelled || ![fm removeItemAtURL:target error:NULL]) return 14;
                } else if (mode == 1) {
                    if (status != MovieGifFailed || ![[NSData dataWithContentsOfURL:target] isEqual:existing] ||
                        ![fm removeItemAtURL:target error:NULL]) return 15;
                } else if (mode == 2) {
                    if (status != MovieGifCancelled || count != 1 || published.st_ino) return 16;
                } else if (status != MovieGifFailed || published.st_ino ||
                    [fm contentsOfDirectoryAtPath:moved.path error:NULL].count) return 17;
                if ([fm contentsOfDirectoryAtPath:folder.path error:NULL].count) return 18;
            }
            return 0;
        } @catch (NSException *exception) {
            return 19;
        } @finally {
            discardMovie(pending);
            discardParts(parts);
            [fm removeItemAtURL:base error:NULL];
        }
    }
}

int rustshot_movie_isolated_test(void) {
    @autoreleasepool {
        NSURL *base = movieTestFolder();
        if (!base) return MoviePath;
        NSURL *target = [base URLByAppendingPathComponent:@"sample.mp4"];
        NSURL *temporary = nil;
        @try {
            int status = stageMovie(target, &temporary);
            if (status) return status;
            status = writeSyntheticMovie(temporary, NO);
            if (status) return status;
            if (!hasVideo(temporary)) return MovieInvalid;

            // A second process created the destination after recording started.
            NSData *original = [@"original" dataUsingEncoding:NSUTF8StringEncoding];
            if (![original writeToURL:target options:NSDataWritingWithoutOverwriting error:NULL])
                return MoviePath;
            if (publishMovie(temporary, target, NULL) != MoviePublish ||
                ![[NSData dataWithContentsOfURL:target] isEqualToData:original]) return MovieExists;
            NSURL *unused;
            if (stageMovie(target, &unused) != MovieExists) return MovieExists;
            if (unlink(target.fileSystemRepresentation)) return MoviePath;
            if (publishMovie(temporary, target, NULL)) return MoviePublish;
            temporary = nil;
            if (!hasVideo(target)) return MovieInvalid;
            return MovieOK;
        } @catch (NSException *exception) {
            return MovieFailed;
        } @finally {
            discardMovie(temporary);
            unlink(target.fileSystemRepresentation);
            rmdir(base.fileSystemRepresentation);
        }
    }
}
