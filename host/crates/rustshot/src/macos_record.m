// ScreenCaptureKit owns both the audio/video clock and the MP4 writer.
// All waits are on workers. The AppKit controller never blocks the main queue.
#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreVideo/CoreVideo.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import "macos_display_filter.h"
#import "macos_record_overlay.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <math.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdio.h>
#include <errno.h>
#include <string.h>
#include <unistd.h>
#include <sys/stat.h>

extern void rustshot_gallery_saved(NSURL *url);

enum {
    MovieOK = 0, MovieUnsupported, MovieThread, MovieAccess, MovieDisplay,
    MoviePath, MovieExists, MovieCodec, MovieStart, MovieTimeout, MovieFailed,
    MovieInvalid, MoviePublish, MovieBusy, MovieIdle, MovieRegionInvalid,
    MovieMicDenied, MovieMicUsage, MovieNoMic, MovieStartupCancelled, MovieOverlayUnavailable,
    MovieExclusionUnavailable
};

const char *rustshot_movie_message(int code) {
    switch (code) {
        case MovieUnsupported: return "录屏需要 macOS 15 或更高版本。";
        case MovieThread: return "录屏操作所在的线程不正确。";
        case MovieAccess: return "请在系统设置的“隐私与安全性”中允许 EaClip 录制屏幕，再重新启动应用。";
        case MovieDisplay: return "所选显示器不可用，请重新选择。";
        case MoviePath: return "无法创建录屏文件，请选择可写的本地文件夹和 MP4 文件名。";
        case MovieExists: return "目标文件已存在，请换一个文件名。";
        case MovieCodec: return "当前设备无法录制 H.264 格式的 MP4 视频。";
        case MovieStart: return "ScreenCaptureKit 未能开始录屏。";
        case MovieTimeout: return "等待系统录屏服务超时。";
        case MovieFailed: return "录屏中断，请检查屏幕录制权限与磁盘可用空间。";
        case MovieInvalid: return "未能读取有效视频帧，请延长录制时间后重试。";
        case MoviePublish: return "无法发布到目标位置，已保留录制文件。";
        case MovieBusy: return "正在录屏或保存文件，请先结束当前录屏。";
        case MovieIdle: return "当前没有正在进行的录屏。";
        case MovieRegionInvalid: return "录屏选区无效或显示器尺寸已变化，请重新框选。";
        case MovieMicDenied: return "未取得麦克风权限。请在系统设置的“隐私与安全性”中允许 EaClip 使用麦克风，或取消勾选麦克风。";
        case MovieMicUsage: return "当前程序包缺少麦克风用途声明，无法启用麦克风。";
        case MovieNoMic: return "没有可用的麦克风，请连接输入设备或取消勾选麦克风。";
        case MovieOverlayUnavailable: return "无法单独录制标注画布。请重试，或取消勾选实时标注。";
        case MovieExclusionUnavailable: return "无法排除 EaClip 窗口，已停止录屏。请打开主窗口后重试。";
        default: return "系统录屏服务出错。";
    }
}

typedef struct {
    bool enabled;
    CGRect selection;
    CGSize imageSize;
} MovieRegion;

typedef struct {
    MovieRegion region;
    int fps, shortSide;
    bool systemAudio, microphone, cursor, annotate;
    CGWindowID inkWindow;
} MovieOptions;

static MovieOptions movieDefaults(void) {
    return (MovieOptions){ .fps = 30, .shortSide = 2160, .cursor = true };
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

static int configureStream(SCStreamConfiguration *config, MovieOptions options,
                           CGSize displayPoints, double scale) API_AVAILABLE(macos(15.0)) {
    CGSize pixels = CGSizeMake(round(displayPoints.width * scale), round(displayPoints.height * scale));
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

static void discardMovie(NSURL *temporary) {
    if (!temporary) return;
    unlink(temporary.fileSystemRepresentation);
    rmdir(temporary.URLByDeletingLastPathComponent.fileSystemRepresentation);
}

static int publishMovie(NSURL *temporary, NSURL *target) {
    if (renamex_np(temporary.fileSystemRepresentation, target.fileSystemRepresentation, RENAME_EXCL))
        return MoviePublish;
    rmdir(temporary.URLByDeletingLastPathComponent.fileSystemRepresentation);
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
@property(nonatomic, strong) NSURL *target;
@property(nonatomic, strong) NSURL *temporary;
- (int)begin:(uint32_t)displayID options:(MovieOptions)options;
- (BOOL)running;
- (int)finish:(BOOL)cancel;
- (void)cancelStartup;
- (void)abortStart;
@end

@implementation EaClipMovie {
    SCStream *_stream;
    SCRecordingOutput *_output;
    dispatch_semaphore_t _changed, _contentReady;
    BOOL _started, _streamStarted, _interrupted, _finished, _stopping;
    BOOL _startupCancelled, _submitted;
    int _failure;
}

- (instancetype)init {
    if ((self = [super init])) {
        _changed = dispatch_semaphore_create(0);
        _contentReady = dispatch_semaphore_create(0);
    }
    return self;
}

- (void)cancelStartup {
    @synchronized (self) { _startupCancelled = YES; }
    // Either wait may be pending on the worker. No AppKit or SCStream calls
    // under the state lock, and cancelling never waits on the main thread.
    dispatch_semaphore_signal(_contentReady);
    dispatch_semaphore_signal(_changed);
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

- (int)begin:(uint32_t)displayID options:(MovieOptions)options {
    if ([self startupCancelled]) return MovieStartupCancelled;
    if (!CGPreflightScreenCaptureAccess()) return MovieAccess;
    if (!displayID) displayID = CGMainDisplayID();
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
    SCRecordingOutputConfiguration *movie = [SCRecordingOutputConfiguration new];
    if (![movie.availableOutputFileTypes containsObject:AVFileTypeMPEG4] ||
        ![movie.availableVideoCodecTypes containsObject:AVVideoCodecTypeH264]) return MovieCodec;
    if ([self startupCancelled]) return MovieStartupCancelled;
    NSURL *temporary;
    int result = stageMovie(self.target, &temporary);
    if (result) return result;
    self.temporary = temporary;
    if ([self startupCancelled]) return MovieStartupCancelled;
    movie.outputURL = temporary;
    movie.outputFileType = AVFileTypeMPEG4;
    movie.videoCodecType = AVVideoCodecTypeH264;
    _stream = [[SCStream alloc] initWithFilter:filter configuration:config delegate:self];
    _output = [[SCRecordingOutput alloc] initWithConfiguration:movie delegate:self];
    if (!_output || ![_stream addRecordingOutput:_output error:NULL]) return MovieStart;
    SCStream *stream = _stream;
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
    return [self waitForStart:YES deadline:deadline];
}

- (int)finish:(BOOL)cancel {
    [self stopStream];
    int status = [self waitForStart:NO deadline:dispatch_time(DISPATCH_TIME_NOW, 30 * NSEC_PER_SEC)];
    _stream = nil;
    _output = nil;
    if (cancel) {
        discardMovie(self.temporary);
        return status;
    }
    if (!status && !hasVideo(self.temporary)) status = MovieInvalid;
    if (!status) {
        NSURL *target = self.target;
        status = publishMovie(self.temporary, target);
        if (!status) dispatch_async(dispatch_get_main_queue(), ^{ rustshot_gallery_saved(target); });
        return status;
    }
    // Keep nonempty data on disk for manual recovery after disk/encoder errors.
    struct stat info;
    if (lstat(self.temporary.fileSystemRepresentation, &info) || !info.st_size)
        discardMovie(self.temporary);
    return status;
}

- (void)abortStart {
    [self stopStream];
    // If submission won the race, stopStream and the late start callback
    // jointly send one stop. Allow the writer to close before discarding it.
    // Do not extend the normal programmatic startup timeout.
    if (_submitted && [self startupCancelled]) {
        [self waitForStart:NO deadline:dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)];
    }
    _stream = nil;
    _output = nil;
    discardMovie(self.temporary);
}
@end

static int startMovie(EaClipMovie *movie, uint32_t display, MovieOptions options) API_AVAILABLE(macos(15.0)) {
    int status;
    @try {
        status = [movie begin:display options:options];
    } @catch (NSException *exception) {
        status = MovieStart;
    }
    if (status) [movie abortStart];
    return status;
}

static int finishMovie(EaClipMovie *movie, BOOL cancel) API_AVAILABLE(macos(15.0)) {
    @try {
        return [movie finish:cancel];
    } @catch (NSException *exception) {
        return MovieFailed;
    }
}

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
            int result = startMovie(movie, display, options);
            if (!result) *out = (__bridge_retained void *)movie;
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
                    @autoreleasepool { finishMovie(movie, cancel); }
                });
                return detached ? MovieOK : MovieThread;
            }
            return finishMovie(movie, cancel);
        }
        return MovieUnsupported;
    }
}

// User-initiated UI. Only the system save panel and the status menu touch
// AppKit. The controller remains busy until the encoder and file are closed.
API_AVAILABLE(macos(15.0))
@interface EaClipRecordMenu : NSObject <NSOpenSavePanelDelegate>
- (void)chooseOutput:(uint32_t)displayID region:(MovieRegion)region;
- (void)stop:(id)sender;
@end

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
    NSStatusItem *_indicator;
    NSMenuItem *_save;
    NSMenuItem *_cancel;
    NSMenuItem *_showTools, *_hideTools;
    EaClipRecordOverlay *_overlay;
    NSTimer *_timer;
    EaClipMovie *_movie;
    NSTimeInterval _startTime;
    BOOL _starting, _stopping, _cancelled, _waitingForMic;
}

- (void)complete:(int)status {
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [_overlay close];
    _overlay = nil;
    [_timer invalidate];
    _timer = nil;
    if (_indicator) [NSStatusBar.systemStatusBar removeStatusItem:_indicator];
    _indicator = nil;
    NSURL *target = _movie.target;
    NSURL *recovery = _movie.temporary;
    _movie = nil;
    if (status) {
        NSAlert *alert = [NSAlert new];
        alert.messageText = @"EaClip 录屏";
        alert.informativeText = [NSString stringWithUTF8String:rustshot_movie_message(status)];
        if (recovery && [NSFileManager.defaultManager fileExistsAtPath:recovery.path]) {
            alert.informativeText = [alert.informativeText stringByAppendingFormat:@"\n\n可尝试恢复\n%@", recovery.path];
            [alert addButtonWithTitle:@"在访达中显示"];
            [alert addButtonWithTitle:@"关闭"];
            if ([alert runModal] == NSAlertFirstButtonReturn)
                [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[recovery]];
        } else {
            [alert runModal];
        }
    } else if (!_cancelled && target) {
        [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[target]];
    }
    activeMenu = nil;
    atomic_store(&interactiveBusy, false);
}

- (void)cancel:(id)sender {
    if (_stopping) return;
    _cancelled = YES;
    [self stop:sender];
}

- (void)displayChanged:(NSNotification *)notification {
    if (_overlay && ![_overlay matchesDisplay]) [self stop:nil];
}

- (void)showTools:(id)sender {
    if (!_starting && !_stopping) [_overlay showControls];
}

- (void)hideTools:(id)sender {
    [_overlay deactivate];
}

- (void)stop:(id)sender {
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
    if (_stopping || !_movie) return;
    _cancel.enabled = _save.enabled = NO;
    _showTools.enabled = _hideTools.enabled = NO;
    [_overlay deactivate];
    [_timer invalidate];
    _timer = nil;
    if (_starting) {
        _cancelled = YES;
        [_movie cancelStartup];
        _indicator.button.title = @"正在取消录屏…";
        return;
    }
    _stopping = YES;
    _indicator.button.title = _cancelled ? @"正在取消录屏…" : @"正在保存录屏…";
    BOOL cancel = _cancelled;
    EaClipMovie *movie = _movie;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            int status = finishMovie(movie, cancel);
            dispatch_async(dispatch_get_main_queue(), ^{ [self complete:status]; });
        }
    });
}

- (void)refresh {
    if (![_movie running]) {
        [self stop:nil];
        return;
    }
    unsigned seconds = (unsigned)(NSProcessInfo.processInfo.systemUptime - _startTime);
    _indicator.button.title = [NSString stringWithFormat:@"● %02u:%02u", seconds / 60, seconds % 60];
}

- (void)launch:(uint32_t)displayID url:(NSURL *)target options:(MovieOptions)options {
    if (options.annotate) {
        _overlay = [EaClipRecordOverlay new];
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
    _indicator.button.title = @"正在准备录屏…";
    _indicator.button.toolTip = options.microphone ? @"EaClip 录屏 · 麦克风已启用" : @"EaClip 录屏";
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    _save = [menu addItemWithTitle:@"停止并保存" action:@selector(stop:) keyEquivalent:@""];
    _cancel = [menu addItemWithTitle:@"取消并丢弃录屏" action:@selector(cancel:) keyEquivalent:@""];
    _cancel.target = _save.target = self;
    _save.enabled = NO;
    if (_overlay) {
        [menu addItem:NSMenuItem.separatorItem];
        _showTools = [menu addItemWithTitle:@"显示标注工具" action:@selector(showTools:) keyEquivalent:@""];
        _hideTools = [menu addItemWithTitle:@"隐藏工具并穿透" action:@selector(hideTools:) keyEquivalent:@""];
        _showTools.target = _hideTools.target = self;
        _showTools.enabled = _hideTools.enabled = NO;
    }
    _indicator.menu = menu;
    _starting = YES;
    _movie = [EaClipMovie new];
    _movie.target = target;
    EaClipMovie *movie = _movie;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            int result = startMovie(movie, displayID, options);
            dispatch_async(dispatch_get_main_queue(), ^{
                self->_starting = NO;
                if (result) {
                    [self complete:self->_cancelled ? MovieOK : result];
                } else if (self->_cancelled) {
                    [self stop:nil];
                } else {
                    self->_save.enabled = YES;
                    self->_showTools.enabled = self->_hideTools.enabled = YES;
                    [self->_overlay showControls];
                    self->_startTime = NSProcessInfo.processInfo.systemUptime;
                    self->_timer = [NSTimer scheduledTimerWithTimeInterval:1 repeats:YES
                        block:^(NSTimer *timer) { (void)timer; [self refresh]; }];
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
    struct stat info;
    if (lstat(url.fileSystemRepresentation, &info) && errno == ENOENT) return YES;
    if (error) {
        *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteFileExistsError
            userInfo:@{NSLocalizedDescriptionKey: @"请选择尚未使用的文件名，录屏不会替换已有文件。"}];
    }
    return NO;
}

- (void)chooseOutput:(uint32_t)displayID region:(MovieRegion)region {
    _panel = [NSSavePanel savePanel];
    _panel.title = region.enabled ? @"录制选区" : @"录制屏幕";
    _panel.prompt = @"开始录屏";
    _panel.allowedContentTypes = @[[UTType typeWithFilenameExtension:@"mp4"]];
    _panel.canCreateDirectories = YES;
    _panel.delegate = self;
    NSDateFormatter *format = [NSDateFormatter new];
    format.locale = [NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"];
    format.dateFormat = @"yyyyMMdd-HHmmss";
    _panel.nameFieldStringValue = [NSString stringWithFormat:@"EaClip-%@.mp4",
                                   [format stringFromDate:NSDate.date]];
    NSView *options = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 420, 106)];
    NSTextField *label = [NSTextField labelWithString:region.enabled ? @"选区" : @"显示器"];
    [label sizeToFit];
    [label setFrameOrigin:NSMakePoint(0, 78)];
    [options addSubview:label];
    NSPopUpButton *screens = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(56, 72, 364, 28)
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
    [screens selectItemAtIndex:selected];
    screens.enabled = !region.enabled;
    [options addSubview:screens];
    NSTextField *quality = [NSTextField labelWithString:@"上限"];
    [quality sizeToFit];
    [quality setFrameOrigin:NSMakePoint(0, 43)];
    [options addSubview:quality];
    NSPopUpButton *resolution = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(56, 37, 200, 28)
                                                            pullsDown:NO];
    [resolution addItemsWithTitles:@[@"720p", @"1080p", @"原始尺寸（最高 4K）"]];
    [resolution selectItemAtIndex:2];
    [options addSubview:resolution];
    NSPopUpButton *rate = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(262, 37, 158, 28)
                                                      pullsDown:NO];
    [rate addItemsWithTitles:@[@"15 帧/秒", @"24 帧/秒", @"30 帧/秒", @"60 帧/秒"]];
    [rate selectItemAtIndex:2];
    [options addSubview:rate];
    NSButton *audio = [NSButton checkboxWithTitle:@"系统音频" target:nil action:nil];
    NSButton *mic = [NSButton checkboxWithTitle:@"麦克风" target:nil action:nil];
    NSButton *cursor = [NSButton checkboxWithTitle:@"显示光标" target:nil action:nil];
    NSButton *annotate = [NSButton checkboxWithTitle:@"实时标注" target:nil action:nil];
    annotate.toolTip = @"录制画笔、箭头和矩形，不录制标注工具栏。右键可恢复鼠标穿透。";
    audio.state = mic.state = NSControlStateValueOff;
    annotate.state = NSControlStateValueOff;
    cursor.state = NSControlStateValueOn;
    NSArray<NSButton *> *checks = @[audio, mic, cursor, annotate];
    for (NSUInteger i = 0; i < checks.count; i++) {
        [checks[i] sizeToFit];
        [checks[i] setFrameOrigin:NSMakePoint(8 + 103 * i, 8)];
        [options addSubview:checks[i]];
    }
    _panel.accessoryView = options;
    [_panel beginWithCompletionHandler:^(NSModalResponse result) {
        NSURL *target = self->_panel.URL;
        NSNumber *selectedDisplay = screens.selectedItem.representedObject;
        self->_panel = nil;
        if (result != NSModalResponseOK || !target) {
            self->_cancelled = YES;
            [self complete:MovieOK];
        } else if (!selectedDisplay.unsignedIntValue ||
                   (region.enabled && selectedDisplay.unsignedIntValue != displayID)) {
            [self complete:MovieDisplay];
        } else {
            MovieOptions settings = movieDefaults();
            settings.region = region;
            settings.fps = rate.titleOfSelectedItem.intValue;
            settings.shortSide = resolution.indexOfSelectedItem == 0 ? 720 :
                                 resolution.indexOfSelectedItem == 1 ? 1080 : 2160;
            settings.systemAudio = audio.state == NSControlStateValueOn;
            settings.microphone = mic.state == NSControlStateValueOn;
            settings.cursor = cursor.state == NSControlStateValueOn;
            settings.annotate = annotate.state == NSControlStateValueOn;
            [self authorizeAndLaunch:selectedDisplay.unsignedIntValue url:target options:settings];
        }
    }];
}
@end

bool rustshot_movie_busy(void) { return atomic_load(&interactiveBusy); }

static int interactiveMovie(bool start, uint32_t displayID, MovieRegion region) {
    @autoreleasepool {
        if (@available(macOS 15.0, *)) {
            if (!NSThread.isMainThread) return MovieThread;
            if (!start) {
                if (!activeMenu) return MovieIdle;
                [activeMenu stop:nil];
                return MovieOK;
            }
            if (activeMenu) return MovieBusy;
            if (region.enabled && (!displayID || !validRegion(region))) return MovieRegionInvalid;
            if (!CGPreflightScreenCaptureAccess() && !CGRequestScreenCaptureAccess()) return MovieAccess;
            activeMenu = [EaClipRecordMenu new];
            atomic_store(&interactiveBusy, true);
            [activeMenu chooseOutput:displayID region:region];
            return MovieOK;
        }
        return MovieUnsupported;
    }
}

int rustshot_movie_interactive(bool start, uint32_t displayID) {
    return interactiveMovie(start, displayID, (MovieRegion){0});
}

int rustshot_movie_region(uint32_t displayID, CGRect selectionPixels, CGSize imagePixels) {
    return interactiveMovie(true, displayID, (MovieRegion){true, selectionPixels, imagePixels});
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
            return 0;
        }
        return -1;
    }
}

// A full second of generated frames exercises delayed H.264 encoders too.
// No display, microphone, screen permission or user's files are involved.
static int writeSyntheticMovie(NSURL *url) {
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
    if (![writer startWriting]) return MovieCodec;
    [writer startSessionAtSourceTime:kCMTimeZero];
    for (int frame = 0; frame < 30; ++frame) {
        CVPixelBufferRef pixels = NULL;
        if (CVPixelBufferCreate(NULL, 320, 180, kCVPixelFormatType_32BGRA, NULL, &pixels) != kCVReturnSuccess) {
            [writer cancelWriting];
            return MovieFailed;
        }
        if (CVPixelBufferLockBaseAddress(pixels, 0) != kCVReturnSuccess) {
            CVPixelBufferRelease(pixels);
            [writer cancelWriting];
            return MovieFailed;
        }
        memset(CVPixelBufferGetBaseAddress(pixels), 8*frame, CVPixelBufferGetDataSize(pixels));
        CVPixelBufferUnlockBaseAddress(pixels, 0);
        for (int i = 0; i < 200 && !input.readyForMoreMediaData; ++i) usleep(10000);
        BOOL ok = input.readyForMoreMediaData &&
            [adaptor appendPixelBuffer:pixels withPresentationTime:CMTimeMake(frame, 30)];
        CVPixelBufferRelease(pixels);
        if (!ok) {
            [writer cancelWriting];
            return MovieFailed;
        }
    }
    [writer endSessionAtSourceTime:CMTimeMake(30, 30)];
    [input markAsFinished];
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    [writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_SEC)))
        return MovieTimeout;
    return writer.status == AVAssetWriterStatusCompleted ? MovieOK : MovieFailed;
}

int rustshot_movie_isolated_test(void) {
    @autoreleasepool {
        NSURL *base = [[NSURL fileURLWithPath:NSTemporaryDirectory() isDirectory:YES]
                            URLByAppendingPathComponent:NSUUID.UUID.UUIDString isDirectory:YES];
        if (![NSFileManager.defaultManager createDirectoryAtURL:base withIntermediateDirectories:NO
            attributes:@{NSFilePosixPermissions: @(0700)} error:NULL]) return MoviePath;
        NSURL *target = [base URLByAppendingPathComponent:@"sample.mp4"];
        NSURL *temporary = nil;
        @try {
            int status = stageMovie(target, &temporary);
            if (status) return status;
            status = writeSyntheticMovie(temporary);
            if (status) return status;
            if (!hasVideo(temporary)) return MovieInvalid;

            // A second process created the destination after recording started.
            NSData *original = [@"original" dataUsingEncoding:NSUTF8StringEncoding];
            if (![original writeToURL:target options:NSDataWritingWithoutOverwriting error:NULL])
                return MoviePath;
            if (publishMovie(temporary, target) != MoviePublish ||
                ![[NSData dataWithContentsOfURL:target] isEqualToData:original]) return MovieExists;
            NSURL *unused;
            if (stageMovie(target, &unused) != MovieExists) return MovieExists;
            if (unlink(target.fileSystemRepresentation)) return MoviePath;
            if (publishMovie(temporary, target)) return MoviePublish;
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
