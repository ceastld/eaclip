#pragma once
// Included only by the movie player. The read-only clipboard viewer and
// the Frame/GIF dialog keep their own slider and keyboard handling.
typedef struct { uint32_t kind; int32_t value; } RSGMovieCommand;
extern RSGMovieCommand rustshot_movie_key(const uint8_t *, size_t, bool);
extern int64_t rustshot_movie_seek(int64_t, int64_t, int32_t, int32_t);
enum {
    RSGSeekSeconds = 1, RSGToStart, RSGToEnd, RSGNextFrame,
    RSGVolume, RSGMute, RSGToggleFullScreen, RSGExitFullScreen
};

static NSString *rsgPlayerKey(NSEvent *event) {
    if (event.type != NSEventTypeKeyDown ||
        (event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagOption |
            NSEventModifierFlagShift | NSEventModifierFlagControl))) return nil;
    NSString *key = event.charactersIgnoringModifiers;
    if (key.length != 1) return nil;
    // AppKit sets Function and NumericPad on navigation keys, including
    // the Home and End characters produced by Fn + left/right.
    switch ([key characterAtIndex:0]) {
        case NSLeftArrowFunctionKey: return @"left";
        case NSRightArrowFunctionKey: return @"right";
        case NSUpArrowFunctionKey: return @"up";
        case NSDownArrowFunctionKey: return @"down";
        case NSHomeFunctionKey: return @"home";
        case NSEndFunctionKey: return @"end";
        case NSF11FunctionKey: return @"f11";
    }
    if (event.modifierFlags & NSEventModifierFlagFunction) return nil;
    return [key characterAtIndex:0] == 27 ? @"escape" : key.lowercaseString;
}

static RSGMovieCommand rsgTransportCommand(NSString *key, BOOL repeat) {
    return rustshot_movie_key((const uint8_t *)key.UTF8String,
        [key lengthOfBytesUsingEncoding:NSUTF8StringEncoding],repeat);
}

@interface RSGMovieSession (Transport)
- (BOOL)movieFullScreen;
- (void)toggleMovieScreen;
- (void)finishScreenChange;
- (void)layoutMovie;
- (void)installTransport;
- (void)labelTransport;
- (void)updateTransport;
- (BOOL)handleMovieKey:(NSEvent *)event;
- (BOOL)beginTimeDrag;
- (void)endTimeDrag;
- (void)seekSliderResuming:(BOOL)resume;
@end

// Intercept only this window's own key events. No global or app monitor
// and no synthetic event dispatch into another window or field editor.
@interface RSGMovieWindow : NSWindow
@property(nonatomic,weak) RSGMovieSession *movie;
@end
@implementation RSGMovieWindow
- (void)sendEvent:(NSEvent *)event {
    if (event.type == NSEventTypeKeyDown && event.window == self && [_movie handleMovieKey:event]) return;
    [super sendEvent:event];
}
@end

@interface RSGMovieTimeline : NSSlider
@property(nonatomic) BOOL trackingTime;
@end
@implementation RSGMovieTimeline
- (void)mouseDown:(NSEvent *)event {
    RSGMovieSession *owner = self.target;
    if (!self.enabled || owner.timeline != self || ![owner beginTimeDrag]) return;
    _trackingTime = YES;
    @try { [super mouseDown:event]; }
    @finally {
        _trackingTime = NO;
        [owner endTimeDrag];
    }
}
@end

// Only one timestamp scan, including one from a closed player still unwinding.
// The cache belongs to this particular session and never holds decoded pixels.
static BOOL rsgMovieReadingStep;
static RSGifFrames *rsgMovieStepTimes(NSDictionary *entry, NSFileHandle *file, int64_t position,
                                      RSGifJob *job) {
    if (gifProceed(job) || !rsgHeldMovieCurrent(entry,file)) return nil;
    RSGifMovie *movie = [RSGifMovie new];
    id lease = nil;
    movie.asset = rsgPlaybackAsset(entry,file,&lease);
    movie.lease = lease;
    if (!movie.asset || !movie.lease || gifLoad(movie,entry,job)) return nil;
    RSGifFrames *frames = [RSGifFrames new];
    frames.movie = movie;
    if (gifReadTimes(frames,MAX(position,movie.first),job) ||
        !rsgHeldMovieCurrent(entry,file) || gifProceed(job)) return nil;
    return frames;
}

@implementation RSGMovieSession (Transport)
- (BOOL)movieFullScreen {
    return (self.window.styleMask & NSWindowStyleMaskFullScreen) != 0;
}
- (void)toggleMovieScreen {
    [self.window toggleFullScreen:nil];
}
- (void)finishScreenChange {
    self.changingScreen = NO;
    [self layoutMovie];
    [self labelTransport];
    [self controls];
}
- (void)layoutMovie {
    if (!self.movieCanvas || !self.transportButtons.count) return;
    NSSize size = self.window.contentView.bounds.size;
    CGFloat w = size.width, h = size.height;
    self.controlsView.frame = NSMakeRect(floor((w-740)/2),0,740,190);
    self.movieCanvas.frame = NSMakeRect(16,230,MAX(1,w-32),MAX(1,h-246));
    NSTextField *overlay = self.subtitles.overlay;
    CGFloat captionWidth = MIN(1100,MAX(1,w-64));
    if (overlay.frame.size.width != captionWidth) [self.subtitles hide];
    overlay.frame = NSMakeRect(floor((w-captionWidth)/2),240,captionWidth,overlay.frame.size.height);
    self.timeline.frame = NSMakeRect(182,195,MAX(1,w-412),23);
    self.timeLabel.frame = NSMakeRect(w-225,195,172,22);
    [self.transportButtons enumerateObjectsUsingBlock:^(NSButton *button, NSUInteger i, BOOL *stop) {
        button.frame = NSMakeRect(i == 5 ? w-45 : 13+32*i,191,31,30);
    }];
    [self.subtitles refresh];
}
- (void)installTransport {
    NSMutableArray *buttons = [NSMutableArray array];
    for (NSString *key in @[@"home",@"left",@"right",@"n",@"end",@"f"]) {
        NSButton *button = [NSButton buttonWithTitle:@"" target:self action:@selector(transportClick:)];
        button.identifier = key;
        button.bezelStyle = NSBezelStyleTexturedRounded;
        [self.window.contentView addSubview:button];
        [buttons addObject:button];
    }
    self.transportButtons = buttons;
    [self layoutMovie];
}
- (void)labelTransport {
    BOOL full = self.movieFullScreen;
    NSArray *symbols = @[@"backward.end.fill",@"gobackward.5",@"goforward.5",
        @"forward.frame.fill",@"forward.end.fill",
        full ? @"arrow.down.right.and.arrow.up.left" : @"arrow.up.left.and.arrow.down.right"];
    NSArray *titles = @[
        gifText(@"回到片头 · Home",@"Start · Home"),
        gifText(@"后退 5 秒 · ←",@"Back 5 seconds · ←"),
        gifText(@"前进 5 秒 · →",@"Forward 5 seconds · →"),
        gifText(@"暂停并前进一帧 · N",@"Pause and step one frame · N"),
        gifText(@"跳到片尾 · End",@"Jump to end · End"),
        full ? gifText(@"退出全屏 · Esc",@"Exit full screen · Esc") :
               gifText(@"全屏 · F / F11",@"Full screen · F / F11")];
    NSArray *fallbacks = @[@"|‹",@"−5",@"+5",@"▷|",@"›|",full ? @"↙" : @"↗"];
    [self.transportButtons enumerateObjectsUsingBlock:^(NSButton *button, NSUInteger i, BOOL *stop) {
        button.image = [NSImage imageWithSystemSymbolName:symbols[i] accessibilityDescription:titles[i]];
        button.title = button.image ? @"" : fallbacks[i];
        button.imagePosition = button.image ? NSImageOnly : NSNoImage;
        button.toolTip = button.accessibilityLabel = titles[i];
    }];
}
- (void)updateTransport {
    BOOL available = !self.changingScreen && !self.panel && !self.writing && !self.draggingTime;
    BOOL ready = available && self.canPlay && !self.frameRead;
    for (NSButton *button in self.transportButtons) {
        if ([button.identifier isEqual:@"f"]) button.enabled = available && (self.movieFullScreen || ready);
        else if ([button.identifier isEqual:@"n"]) button.enabled = ready && !self.seeking && !rsgMovieReadingStep;
        else button.enabled = ready;
    }
}

// Keep at most one seek outstanding. A new destination invalidates only
// the pending target, not the user's pre-drag play/pause intent.
- (void)requestPosition:(int64_t)target resume:(BOOL)resume {
    int64_t end = gifTicks(self.player.currentItem.duration);
    if (target < 0 || end <= 0 || !self.canPlay || !self.hasPlaybackFocus || self.frameRead) return;
    target = MIN(end-1,target);
    if (self.seeking && !self.loopSeeking) {
        self.seekTarget = target;
        self.wantsPlay = resume;
        return;
    }
    if (!self.draggingTime) [self pausePlayback];
    [self seekTick:target resume:resume looping:NO];
}
- (BOOL)beginTimeDrag {
    if (!self.canPlay || !self.hasPlaybackFocus || self.seeking || self.changingScreen ||
        self.draggingTime || ![self available]) return NO;
    BOOL resume = self.wantsPlay;
    [self pausePlayback];
    self.resumeAfterDrag = resume;
    self.draggingTime = YES;
    [self controls];
    return YES;
}
- (void)endTimeDrag {
    if (!self.draggingTime) return; // A focus change or cancellation retired this gesture.
    BOOL resume = self.resumeAfterDrag;
    self.draggingTime = self.resumeAfterDrag = NO;
    [self seekSliderResuming:resume];
    [self controls];
}
- (void)seekSliderResuming:(BOOL)resume {
    if (!self.canPlay || !self.hasPlaybackFocus || self.frameRead) return;
    int64_t end = gifTicks(self.player.currentItem.duration);
    double ratio = self.timeline.doubleValue;
    if (end <= 0 || !isfinite(ratio) || ratio < 0 || ratio > 1) return;
    if (!self.draggingTime && ![self available]) return;
    int64_t tick = ratio >= 1 ? end-1 : llround(ratio*end);
    self.timeLabel.stringValue = [NSString stringWithFormat:@"%@ / %@",gifTime(tick),gifTime(end)];
    [self requestPosition:tick resume:resume];
}
- (void)advanceFrom:(int64_t)position {
    NSUInteger next = gifAfter(self.frameTimes,position);
    if (next < self.frameTimes.count) {
        int64_t tick = gifTicks(self.frameTimes[next].CMTimeValue);
        if (tick > position && tick < gifTicks(self.player.currentItem.duration)) {
            [self requestPosition:tick resume:NO];
            return;
        }
    }
    [self message:gifText(@"这段时间内没有下一帧。",@"No next frame in this interval.")];
    [self controls];
}
- (void)stepMovie {
    if (self.seeking || rsgMovieReadingStep) return;
    [self pausePlayback];
    int64_t position = gifTicks(self.player.currentItem.currentTime);
    if (position < 0 || position >= gifTicks(self.player.currentItem.duration)) return;
    if (position >= self.frameFrom && position < self.frameUntil && self.frameTimes.count) {
        [self advanceFrom:position];
        return;
    }
    RSGifJob *job = [RSGifJob new];
    job.deadline = NSProcessInfo.processInfo.systemUptime + 10;
    rsgMovieReadingStep = YES;
    self.frameRead = job;
    self.seeking = YES;
    [self.subtitles suspend];
    [self controls];
    NSDictionary *entry = self.entry;
    NSFileHandle *file = self.file;
    __weak RSGMovieSession *weak = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            RSGifFrames *frames = nil;
            @try { frames = rsgMovieStepTimes(entry,file,position,job); }
            @catch (NSException *error) { frames = nil; }
            NSArray *times = frames.times;
            int64_t first = frames.from, until = frames.until;
            dispatch_async(dispatch_get_main_queue(), ^{
                rsgMovieReadingStep = NO;
                RSGMovieSession *s = weak;
                if (!s || s != movieSession || s.frameRead != job) return;
                s.frameRead = nil;
                s.seeking = NO;
                if (!s.canPlay || !s.hasPlaybackFocus || ![s available]) { [s controls]; return; }
                if (!times.count || gifProceed(job)) {
                    [s message:gifText(@"无法确定下一帧，请拖动进度条。",
                        @"Could not locate the next frame. Use the timeline.")];
                    [s controls];
                    return;
                }
                s.frameTimes = times;
                s.frameFrom = first;
                s.frameUntil = until;
                [s advanceFrom:position];
            });
        }
    });
}
- (BOOL)applyTransport:(RSGMovieCommand)command {
    if (!command.kind || self != movieSession || !self.hasPlaybackFocus || self.panel ||
        self.window.attachedSheet || self.writing || self.changingScreen || self.draggingTime) return NO;
    if (command.kind == RSGExitFullScreen && self.subtitles.pending) {
        [self.subtitles choose:self.subtitles.load];
        return YES;
    }
    if ((command.kind == RSGExitFullScreen || command.kind == RSGToggleFullScreen) && self.movieFullScreen) {
        [self toggleMovieScreen];
        return YES;
    }
    if (command.kind == RSGExitFullScreen) return NO;
    if (!self.canPlay || self.frameRead || ![self available]) return YES;
    switch (command.kind) {
        case RSGToStart:
        case RSGToEnd:
        case RSGSeekSeconds: {
            AVPlayerItem *item = self.player.currentItem;
            int64_t end = gifTicks(item.duration);
            int64_t position = self.seeking ? self.seekTarget : gifTicks(item.currentTime);
            int64_t target = command.kind == RSGToStart ? 0 : command.kind == RSGToEnd ? end :
                rustshot_movie_seek(position,end,GIFClock,command.value);
            [self requestPosition:target resume:self.wantsPlay];
            break;
        }
        case RSGNextFrame: [self stepMovie]; break;
        case RSGToggleFullScreen: [self toggleMovieScreen]; break;
        case RSGMute: [self toggleMute:self.mute]; break;
        case RSGVolume:
            if (self.hasAudio) {
                self.volume.integerValue = MAX(0,MIN(100,lroundf(self.player.volume*100)+command.value));
                [self changeVolume:self.volume];
            }
            break;
    }
    return YES;
}
- (void)transportClick:(NSButton *)sender {
    if (sender.enabled && [self.transportButtons containsObject:sender])
        [self applyTransport:rsgTransportCommand(sender.identifier,NO)];
}
- (BOOL)handleMovieKey:(NSEvent *)event {
    NSResponder *first = self.window.firstResponder;
    if (NSApp.modalWindow || [first isKindOfClass:NSText.class] ||
        ([first respondsToSelector:@selector(hasMarkedText)] && [(id<NSTextInputClient>)first hasMarkedText]) ||
        [self.speed.cell isHighlighted] || [self.volume.cell isHighlighted]) return NO;
    NSString *key = rsgPlayerKey(event);
    return key && [self applyTransport:rsgTransportCommand(key,event.isARepeat)];
}
@end
