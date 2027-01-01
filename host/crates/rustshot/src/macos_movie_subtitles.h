#pragma once
// Private to RSGMovieSession. This is a view above the player, never part of
// the AVAsset or of the separate read-only, frame and GIF sessions.
extern void *rustshot_movie_subtitle_new(void);
extern void rustshot_movie_subtitle_free(void *);
extern void rustshot_movie_subtitle_cancel(const void *);
extern bool rustshot_movie_subtitle_read(const void *, int, size_t);
extern int32_t rustshot_movie_subtitle_adjust(const void *, int32_t);
extern size_t rustshot_movie_subtitle_text(const void *, int64_t, int32_t, uint8_t *, size_t);

// Main-thread state. No subtitle action until GPUI has supplied its initial
// privacy setting. A retired player cannot queue work behind another player.
static BOOL rsgSubtitleMasked = YES;
static BOOL rsgSubtitleWorking;

@interface RSGSubtitleTrack : NSObject
@property(nonatomic,readonly) void *handle;
@end
@implementation RSGSubtitleTrack
- (instancetype)init {
    if (!(self = [super init])) return nil;
    _handle = rustshot_movie_subtitle_new();
    return _handle ? self : nil;
}
- (void)dealloc { rustshot_movie_subtitle_free(_handle); }
@end

// Retained only between the explicit panel confirmation and job completion.
// Neither the original URL nor a bookmark is stored in the gallery.
@interface RSGSubtitleFile : NSObject {
    struct stat _identity;
}
@property(nonatomic,strong) NSFileHandle *file;
@property(nonatomic,copy) NSURL *url;
@property(nonatomic) BOOL scoped;
+ (instancetype)hold:(NSURL *)url;
- (BOOL)current;
- (BOOL)readInto:(RSGSubtitleTrack *)track;
@end

@implementation RSGSubtitleFile
+ (instancetype)hold:(NSURL *)url {
    if (!url.isFileURL || [url isFileReferenceURL] ||
        (url.host.length && ![url.host.lowercaseString isEqual:@"localhost"]) ||
        url.user || url.password || url.port || url.query || url.fragment || !gPathOK(url.path) ||
        ![@[@"srt",@"vtt",@"webvtt"] containsObject:url.pathExtension.lowercaseString]) return nil;
    for (NSString *part in url.path.stringByDeletingLastPathComponent.pathComponents)
        if ([part.lowercaseString hasPrefix:@"dropbox"]) return nil;
    RSGSubtitleFile *source = [self new];
    source.url = url;
    source.scoped = [url startAccessingSecurityScopedResource];
    int fd = gLocal(url.path,NO);
    if (fd < 0) return nil;
    source.file = [[NSFileHandle alloc] initWithFileDescriptor:fd closeOnDealloc:YES];
    if (!source.file) { close(fd); return nil; }
    struct stat s;
    if (fstat(fd,&s) || !S_ISREG(s.st_mode) || !gResident(&s) ||
        s.st_nlink != 1 || s.st_size <= 0 || s.st_size > 4*1024*1024) return nil;
    source->_identity = s;
    return source;
}
- (void)dealloc {
    if (_scoped) [_url stopAccessingSecurityScopedResource];
}
- (BOOL)current {
    struct stat s;
    return _file && !fstat(_file.fileDescriptor,&s) && gResident(&s) &&
        s.st_nlink == 1 && s.st_dev == _identity.st_dev && s.st_ino == _identity.st_ino &&
        s.st_size == _identity.st_size && s.st_ctimespec.tv_sec == _identity.st_ctimespec.tv_sec &&
        s.st_ctimespec.tv_nsec == _identity.st_ctimespec.tv_nsec && gifSamePath(_url.path,_identity);
}
- (BOOL)readInto:(RSGSubtitleTrack *)track {
    return self.current && rustshot_movie_subtitle_read(track.handle,_file.fileDescriptor,
        (size_t)_identity.st_size) && self.current;
}
@end

@interface RSGMovieSubtitles : NSObject <NSOpenSavePanelDelegate>
@property(nonatomic,weak) RSGMovieSession *owner;
@property(nonatomic,strong) NSButton *load, *clear, *earlier, *later, *reset;
@property(nonatomic,strong) NSTextField *delay, *overlay;
@property(nonatomic,strong) RSGSubtitleTrack *active, *pending;
@property(nonatomic,strong) RSGSubtitleFile *confirmed;
@property(nonatomic,strong) NSOpenPanel *picker;
@property(nonatomic,strong) id observation;
@property(nonatomic) int32_t offset;
@property(nonatomic) BOOL recheck;
- (instancetype)initWithOwner:(RSGMovieSession *)owner video:(NSRect)frame;
- (void)controls;
- (void)hide;
- (void)refresh;
- (void)languageChanged;
- (void)suspend;
- (void)resume;
- (void)retire;
- (void)choose:(NSButton *)sender;
- (void)remove:(NSButton *)sender;
- (void)adjust:(NSButton *)sender;
- (void)start:(RSGSubtitleFile *)source;
@end

@implementation RSGMovieSubtitles
- (NSButton *)button:(CGFloat)x width:(CGFloat)width key:(NSString *)key action:(SEL)action {
    NSButton *button = [NSButton buttonWithTitle:@"" target:self action:action];
    button.frame = NSMakeRect(x,155,width,32);
    button.keyEquivalent = key;
    button.keyEquivalentModifierMask = 0;
    [_owner.controlsView addSubview:button];
    return button;
}
- (instancetype)initWithOwner:(RSGMovieSession *)owner video:(NSRect)frame {
    if (!(self = [super init])) return nil;
    _owner = owner;
    _load = [self button:10 width:144 key:@"l" action:@selector(choose:)];
    _clear = [self button:154 width:112 key:@"" action:@selector(remove:)];
    _earlier = [self button:414 width:113 key:@"g" action:@selector(adjust:)];
    _later = [self button:527 width:113 key:@"h" action:@selector(adjust:)];
    _reset = [self button:640 width:92 key:@"" action:@selector(adjust:)];
    _delay = [NSTextField labelWithString:@""];
    _delay.frame = NSMakeRect(266,161,148,21);
    _delay.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightRegular];
    _delay.alignment = NSTextAlignmentCenter;
    [owner.controlsView addSubview:_delay];
    _overlay = [NSTextField wrappingLabelWithString:@""];
    _overlay.frame = NSMakeRect(frame.origin.x+16,frame.origin.y+10,frame.size.width-32,24);
    _overlay.hidden = YES;
    _overlay.wantsLayer = YES;
    _overlay.font = [NSFont systemFontOfSize:16 weight:NSFontWeightSemibold];
    _overlay.maximumNumberOfLines = 4;
    _overlay.alignment = NSTextAlignmentCenter;
    _overlay.textColor = NSColor.whiteColor;
    _overlay.drawsBackground = YES;
    _overlay.backgroundColor = [NSColor colorWithWhite:0 alpha:.78];
    [owner.window.contentView addSubview:_overlay];
    return self;
}
- (void)languageChanged {
    _load.toolTip = gifText(@"L · 只载入所选的本机 SRT 或 WebVTT，最大 4 MiB。仅用于预览。",
        @"L · Load one local SRT or WebVTT up to 4 MiB. Preview only.");
    _clear.title = gifText(@"关闭字幕",@"Clear");
    _earlier.title = gifText(@"提前 (G)",@"Earlier (G)");
    _later.title = gifText(@"延后 (H)",@"Later (H)");
    _reset.title = gifText(@"归零",@"Reset");
    _earlier.toolTip = gifText(@"字幕提前 0.5 秒",@"Show 0.5 seconds earlier");
    _later.toolTip = gifText(@"字幕延后 0.5 秒",@"Show 0.5 seconds later");
}
- (BOOL)allowed {
    RSGMovieSession *s = _owner;
    return !rsgSubtitleMasked && s && s == movieSession && s.hasSubtitleFocus &&
        s.canPlay && !s.seeking && s.player.currentItem;
}
- (void)hide {
    _overlay.hidden = YES;
    if (_overlay.stringValue.length) _overlay.stringValue = @"";
}
- (void)refresh {
    if (!_active || !self.allowed) { [self hide]; return; }
    if (_recheck) {
        if (![_owner available]) { [self hide]; return; }
        _recheck = NO;
    }
    CMTime t = _owner.player.currentItem.currentTime;
    if (!CMTIME_IS_NUMERIC(t) || t.epoch != 0) { [self hide]; return; }
    uint8_t bytes[4096];
    size_t n = rustshot_movie_subtitle_text(_active.handle,t.value,t.timescale,bytes,sizeof(bytes));
    if (!n || n > sizeof(bytes)) { [self hide]; return; }
    NSString *text = [[NSString alloc] initWithBytes:bytes length:n encoding:NSUTF8StringEncoding];
    if (!text.length) { [self hide]; return; }
    if (![_overlay.stringValue isEqual:text]) {
        _overlay.stringValue = text;
        NSRect frame = _overlay.frame;
        CGFloat height = [_overlay.cell cellSizeForBounds:NSMakeRect(0,0,frame.size.width,90)].height;
        frame.size.height = MAX(24,MIN(90,ceil(height)+2));
        _overlay.frame = frame;
    }
    _overlay.hidden = NO;
}
- (void)controls {
    BOOL allowed = self.allowed;
    _load.enabled = allowed && (_pending || (!rsgSubtitleWorking && !_confirmed));
    _load.title = _pending ? gifText(@"取消载入",@"Cancel load") : gifText(@"载入字幕…",@"Subtitles…");
    _clear.enabled = allowed && _active;
    BOOL timing = allowed && _active && !_pending;
    _earlier.enabled = timing && _offset > -600000;
    _later.enabled = timing && _offset < 600000;
    _reset.enabled = timing && _offset != 0;
    _delay.stringValue = rsgSubtitleMasked ? gifText(@"已开启遮罩",@"Masking on") :
        (_active ? [NSString stringWithFormat:gifText(@"延迟 %+.1f 秒",@"Delay %+.1fs"),_offset/1000.] :
        @"SRT / WebVTT");
    [self refresh];
}
- (void)suspend {
    _recheck = YES;
    [self hide];
    if (!_picker) _confirmed = nil;
    if (_pending) {
        rustshot_movie_subtitle_cancel(_pending.handle);
        _pending = nil;
        [_owner message:_owner.playbackHint ?: @""];
    }
}
- (void)resume {
    _recheck = YES;
    [self controls];
}
- (void)retire {
    [self suspend];
    _confirmed = nil;
    if (_picker) {
        NSOpenPanel *panel = _picker;
        _picker = nil;
        panel.delegate = nil;
        if (_owner.panel == panel) _owner.panel = nil;
        [panel cancel:nil];
    }
    if (_observation) [_owner.player removeTimeObserver:_observation];
    _observation = nil;
    _active = nil;
    _offset = 0;
    [self controls];
}
- (void)adjust:(NSButton *)sender {
    if (!self.allowed || !_active || _pending ||
        (sender != _earlier && sender != _later && sender != _reset) || ![_owner available]) return;
    _offset = rustshot_movie_subtitle_adjust(_active.handle,
        sender == _earlier ? -500 : sender == _later ? 500 : 0);
    [self controls];
}
- (void)remove:(NSButton *)sender {
    if (sender != _clear || !self.allowed) return;
    [self retire];
    [_owner message:_owner.playbackHint ?: @""];
}
- (void)start:(RSGSubtitleFile *)source {
    RSGMovieSession *s = _owner;
    if (!source || !self.allowed || _pending || rsgSubtitleWorking || ![s available]) return;
    RSGSubtitleTrack *ticket = [RSGSubtitleTrack new];
    if (!ticket) return;
    rsgSubtitleWorking = YES;
    _pending = ticket;
    [s message:gifText(@"正在载入本地字幕…",@"Loading local subtitles…")];
    [self controls];
    NSDictionary *entry = s.entry;
    NSFileHandle *file = s.file;
    AVPlayerItem *item = s.player.currentItem;
    __weak RSGMovieSubtitles *weak = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            BOOL ok = NO;
            @try {
                ok = rsgHeldMovieCurrent(entry,file) && [source readInto:ticket] &&
                    rsgHeldMovieCurrent(entry,file);
            } @catch (NSException *error) { ok = NO; }
            dispatch_async(dispatch_get_main_queue(), ^{
                rsgSubtitleWorking = NO;
                RSGMovieSubtitles *view = weak;
                if (view.pending != ticket) return;
                view.pending = nil;
                RSGMovieSession *owner = view.owner;
                if (!view.allowed || owner.player.currentItem != item || ![owner available]) return;
                if (!ok || !source.current) {
                    [owner message:gifText(@"字幕无效、过长或已变化。请检查 SRT / WebVTT 与编码。",
                        @"Invalid, oversized or changed subtitles. Check the SRT / WebVTT and encoding.")];
                } else {
                    view.active = ticket;
                    view.offset = 0;
                    if (!view.observation) {
                        view.observation = [owner.player addPeriodicTimeObserverForInterval:CMTimeMake(1,30)
                            queue:dispatch_get_main_queue() usingBlock:^(CMTime time) { [weak refresh]; }];
                    }
                    [owner message:gifText(@"字幕仅用于预览，不写入截帧、GIF 或视频。",
                        @"Preview only. Subtitles are excluded from frames, GIFs and video.")];
                }
                [view controls];
            });
        }
    });
}
- (BOOL)panel:(id)sender validateURL:(NSURL *)url error:(NSError **)error {
    _confirmed = nil;
    if (_picker && sender == _picker && _owner.panel == _picker && !rsgSubtitleMasked &&
        _owner == movieSession && !_owner.stale && !_owner.failed)
        _confirmed = [RSGSubtitleFile hold:url];
    if (_confirmed) return YES;
    if (error) *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileReadNoPermissionError
        userInfo:@{NSLocalizedDescriptionKey:gifText(@"请选本机 SRT 或 WebVTT，最大 4 MiB，不支持链接和云文件。",
            @"Choose a local SRT or WebVTT up to 4 MiB. Links and cloud files are unavailable.")}];
    return NO;
}
- (void)choose:(NSButton *)sender {
    if (sender != _load || !self.allowed || _picker || _confirmed) return;
    if (_pending) { [self suspend]; [self controls]; return; }
    if (rsgSubtitleWorking || ![_owner available]) return;
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    if (!panel) return;
    NSMutableArray<UTType *> *types = [NSMutableArray array];
    for (NSString *ext in @[@"srt",@"vtt",@"webvtt"]) {
        UTType *type = [UTType typeWithFilenameExtension:ext];
        if (type) [types addObject:type];
    }
    if (!types.count) return;
    [_owner pausePlayback];
    _picker = panel;
    _owner.panel = panel;
    panel.title = gifText(@"载入本地字幕 · SRT / WebVTT",@"Load Local Subtitles · SRT / WebVTT");
    panel.allowedContentTypes = types;
    panel.canChooseDirectories = NO;
    panel.canChooseFiles = YES;
    panel.allowsMultipleSelection = NO;
    panel.resolvesAliases = NO;
    panel.delegate = self;
    [_owner controls];
    [panel beginSheetModalForWindow:_owner.window completionHandler:^(NSModalResponse response) {
        panel.delegate = nil;
        if (self.picker != panel) return;
        self.picker = nil;
        if (self.owner.panel == panel) self.owner.panel = nil;
        [self.owner controls];
        RSGSubtitleFile *source = self.confirmed;
        if (response != NSModalResponseOK || !source || panel.URLs.count != 1 ||
            ![panel.URLs.firstObject isEqual:source.url]) {
            self.confirmed = nil;
            if (response == NSModalResponseOK && self.owner == movieSession && !self.owner.stale)
                [self.owner message:gifText(@"未能确认字幕文件，请重新选择。",
                    @"Could not confirm the subtitle file. Choose it again.")];
            return;
        }
        // AppKit restores key status after the sheet's completion callback.
        dispatch_async(dispatch_get_main_queue(), ^{
            if (source != self.confirmed) return;
            self.confirmed = nil;
            [self start:source];
        });
    }];
}
@end

void rustshot_movie_subtitle_mask(bool masked) {
    if (!NSThread.isMainThread || rsgSubtitleMasked == masked) return;
    rsgSubtitleMasked = masked;
    [movieSession.subtitles retire];
}
