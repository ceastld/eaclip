// A user-selected area, pass-through outline and movable nonactivating panel.
// Only the stream's serial delivery queue owns the Rust stitcher. No event tap,
// input injection, clipboard read, file output or audio capture is involved.
#import <AppKit/AppKit.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <QuartzCore/QuartzCore.h>
#import "macos_display_filter.h"
#include <stdbool.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

typedef struct { uint32_t width, height, offset, length, undo; } RSSProgress;
typedef void (*RSSSink)(void *, const uint8_t *, uint32_t, uint32_t, void *);
extern void *rustshot_scroll_create(uint32_t, uint32_t, bool, bool);
extern int rustshot_scroll_push(void *, const uint8_t *, size_t, size_t, uint32_t, uint32_t, RSSProgress *);
extern bool rustshot_scroll_render(void *, bool, void *, RSSSink);
extern bool rustshot_scroll_undo(void *, RSSProgress *);
extern bool rustshot_scroll_current(const void *, RSSProgress *);
extern void rustshot_scroll_destroy(void *);
extern void rustshot_scroll_release_pixels(void *);

static int rssRead(void *engine, CVPixelBufferRef buffer, RSSProgress *progress) {
    if (!engine || !buffer || CVPixelBufferIsPlanar(buffer) ||
        CVPixelBufferGetPixelFormatType(buffer) != kCVPixelFormatType_32BGRA) return -1;
    if (CVPixelBufferLockBaseAddress(buffer,kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess) return -1;
    int result = rustshot_scroll_push(engine, CVPixelBufferGetBaseAddress(buffer),
        CVPixelBufferGetDataSize(buffer), CVPixelBufferGetBytesPerRow(buffer),
        (uint32_t)CVPixelBufferGetWidth(buffer), (uint32_t)CVPixelBufferGetHeight(buffer), progress);
    CVPixelBufferUnlockBaseAddress(buffer,kCVPixelBufferLock_ReadOnly);
    return result;
}

static void rssRelease(void *owner, const void *bytes, size_t length) {
    (void)bytes;
    (void)length;
    rustshot_scroll_release_pixels(owner);
}
static void rssPixels(void *context, const uint8_t *bytes, uint32_t width, uint32_t height, void *owner) {
    if (!width || !height || (uint64_t)width*height > 32000000) {
        rustshot_scroll_release_pixels(owner);
        return;
    }
    CGDataProviderRef provider = CGDataProviderCreateWithData(owner,bytes,(size_t)width*height*4,rssRelease);
    if (!provider) { rustshot_scroll_release_pixels(owner); return; }
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGImageRef image = CGImageCreate(width,height,8,32,width*4,space,
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst,provider,NULL,false,
        kCGRenderingIntentDefault);
    CGColorSpaceRelease(space);
    CGDataProviderRelease(provider);
    *(CGImageRef *)context = image;
}

static id rssRender(void *engine, bool full) {
    CGImageRef output = NULL;
    rustshot_scroll_render(engine,full,&output,rssPixels);
    return CFBridgingRelease(output);
}

#import "macos_scroll_trim.h"

// NSWindow uses a bottom-left global origin, even for negative display origins.
// SCStreamConfiguration.sourceRect is top-left and local to the selected screen.
static CGRect rssLocalRect(CGRect selection, CGSize pixels, CGSize points) {
    return CGRectMake(selection.origin.x * points.width / pixels.width,
                      selection.origin.y * points.height / pixels.height,
                      selection.size.width * points.width / pixels.width,
                      selection.size.height * points.height / pixels.height);
}
static NSRect rssGlobalRect(CGRect selection, CGSize pixels, NSRect screen) {
    CGRect local = rssLocalRect(selection,pixels,screen.size);
    return NSMakeRect(NSMinX(screen)+CGRectGetMinX(local),NSMaxY(screen)-CGRectGetMaxY(local),
                      local.size.width,local.size.height);
}

@interface RSSPreview : NSView
@property(strong) NSImage *thumbnail;
@property RSSProgress progress;
@property BOOL horizontal;
@end

@implementation RSSPreview
- (void)drawRect:(NSRect)dirty {
    [NSColor.controlBackgroundColor setFill];
    NSRectFill(dirty);
    if (!self.thumbnail || !self.progress.width || !self.progress.height) return;
    NSSize size = NSMakeSize(self.progress.width,self.progress.height);
    CGFloat scale = MIN(NSWidth(self.bounds)/size.width, NSHeight(self.bounds)/size.height);
    NSRect rect = NSMakeRect((NSWidth(self.bounds)-size.width*scale)/2,
                             (NSHeight(self.bounds)-size.height*scale)/2,
                             size.width*scale,size.height*scale);
    [self.thumbnail drawInRect:rect fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
                      fraction:1.0 respectFlipped:YES hints:nil];
    if (self.horizontal) {
        rect.origin.x += self.progress.offset*scale;
        rect.size.width = self.progress.length*scale;
    } else {
        rect.origin.y = NSMaxY(rect)-(self.progress.offset+self.progress.length)*scale;
        rect.size.height = self.progress.length*scale;
    }
    [NSColor.systemGreenColor setStroke];
    NSBezierPath *border = [NSBezierPath bezierPathWithRect:rect];
    border.lineWidth = 2;
    [border stroke];
}
@end

typedef void (^RSSCompletion)(id, NSString *);
@interface RSSSession : NSObject <SCStreamOutput, SCStreamDelegate>
@property(atomic, strong) SCStream *stream;
@property(nonatomic, strong) NSPanel *panel, *outline;
@property(nonatomic, strong) RSSPreview *preview;
@property(nonatomic, strong) NSTextField *status, *size;
@property(nonatomic, strong) NSButton *pause, *undo, *done, *trimButton;
@property(nonatomic, strong) RSSTrimView *trimView;
@property(nonatomic) BOOL trimRequested;
@property(nonatomic, copy) RSSCompletion completion;
@property(nonatomic, strong) dispatch_queue_t queue;
@property(nonatomic) CGRect region;
@property(nonatomic) CGSize pixels;
@property(nonatomic) uint32_t displayID;
@property(atomic) BOOL paused, closing, stopped;
@property(nonatomic) BOOL changing;
@property(nonatomic) NSUInteger generation;
@property(nonatomic) void *engine;
- (void)requestStream;
@end

static RSSSession *rssActive;

bool rustshot_scroll_idle(void) { return NSThread.isMainThread && !rssActive; }

static NSButton *rssButton(NSView *view, NSString *label, id target, SEL action, CGFloat x) {
    NSButton *button = [NSButton buttonWithTitle:label target:target action:action];
    button.frame = NSMakeRect(x,9,80,30);
    [view addSubview:button];
    return button;
}

@implementation RSSSession
- (void)buildPanel:(NSScreen *)screen horizontal:(BOOL)horizontal {
    NSRect area = rssGlobalRect(self.region,self.pixels,screen.frame);
    self.outline = [[NSPanel alloc] initWithContentRect:NSInsetRect(area,-2,-2)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    self.outline.backgroundColor = NSColor.clearColor;
    self.outline.opaque = NO;
    self.outline.hasShadow = NO;
    self.outline.ignoresMouseEvents = YES;
    self.outline.contentView.wantsLayer = YES;
    self.outline.contentView.layer.borderColor = NSColor.systemTealColor.CGColor;
    self.outline.contentView.layer.borderWidth = 2;

    NSRect work = screen.visibleFrame;
    CGFloat w = 350, h = 249;
    CGFloat x = NSMaxX(area)+12;
    if (x+w > NSMaxX(work)) x = NSMinX(area)-12-w;
    if (x < NSMinX(work)) x = NSMaxX(work)-w-8;
    CGFloat y = NSMaxY(area)-h;
    if (NSContainsRect(work,NSMakeRect(x,NSMinY(area)-h-14,w,h))) y = NSMinY(area)-h-14;
    y = MAX(NSMinY(work),MIN(y,NSMaxY(work)-h));
    self.panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(x,y,w,h)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    self.panel.movableByWindowBackground = YES;
    self.panel.opaque = NO;
    self.panel.backgroundColor = NSColor.clearColor;
    self.panel.hasShadow = YES;
    for (NSPanel *panel in @[self.outline,self.panel]) {
        panel.releasedWhenClosed = NO;
        panel.level = NSFloatingWindowLevel+2;
        panel.hidesOnDeactivate = NO;
        panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                                   NSWindowCollectionBehaviorFullScreenAuxiliary;
    }
    NSView *view = self.panel.contentView;
    view.wantsLayer = YES;
    view.layer.backgroundColor = NSColor.windowBackgroundColor.CGColor;
    view.layer.cornerRadius = 12;
    self.size = [NSTextField labelWithString:horizontal ? rssText(@"横向长截图",@"Horizontal capture")
                                                       : rssText(@"纵向长截图",@"Vertical capture")];
    self.size.frame = NSMakeRect(14,217,w-116,22);
    self.size.font = [NSFont boldSystemFontOfSize:14];
    [view addSubview:self.size];
    self.trimButton = rssButton(view,rssText(@"裁剪…",@"Trim…"),self,@selector(trimCapture:),w-89);
    self.trimButton.frame = NSMakeRect(w-89,214,80,30);
    self.trimButton.toolTip = rssText(@"停止采集，删除中段或裁边后再标注。",
        @"Stop capturing and remove sections or crop edges before annotating.");
    self.preview = [[RSSPreview alloc] initWithFrame:NSMakeRect(14,76,w-28,135)];
    self.preview.horizontal = horizontal;
    [view addSubview:self.preview];
    self.status = [NSTextField labelWithString:rssText(@"正在准备选区…",@"Preparing selection…")];
    self.status.frame = NSMakeRect(14,46,w-28,22);
    [view addSubview:self.status];
    self.pause = rssButton(view,rssText(@"暂停",@"Pause"),self,@selector(togglePause:),9);
    self.undo = rssButton(view,rssText(@"撤销",@"Undo"),self,@selector(undoLast:),93);
    rssButton(view,rssText(@"取消",@"Cancel"),self,@selector(cancel:),177);
    self.done = rssButton(view,rssText(@"完成",@"Done"),self,@selector(finish:),261);
    self.pause.enabled = self.undo.enabled = self.done.enabled = self.trimButton.enabled = NO;
    [self.outline orderFrontRegardless];
    [self.panel orderFrontRegardless];
}
- (void)publish:(RSSProgress)p thumbnail:(id)image status:(int)status {
    if (self.closing || self.stopped || self.changing) return;
    if (image) {
        self.preview.thumbnail = [[NSImage alloc] initWithCGImage:(__bridge CGImageRef)image size:NSZeroSize];
    }
    self.preview.progress = p;
    self.preview.needsDisplay = YES;
    self.size.stringValue = [NSString stringWithFormat:@"%@   %u × %u px",
        self.preview.horizontal ? rssText(@"横向长截图",@"Horizontal") : rssText(@"纵向长截图",@"Vertical"),p.width,p.height];
    self.done.enabled = self.trimButton.enabled = YES;
    self.pause.enabled = YES;
    self.undo.enabled = p.undo != 0;
    if (status == 5) {
        [self interrupt:rssText(@"达到上限，可裁剪、完成或取消。",@"Limit reached. Trim, finish or cancel.")];
    } else if (self.paused) self.status.stringValue = rssText(@"已暂停。请回到绿框对应位置再继续。",@"Resume at the green outline.");
    else if (status == 4) self.status.stringValue = rssText(@"重叠不足，请往回滚动一点。",@"Not enough overlap. Scroll back a little.");
    else if (status == 2) self.status.stringValue = rssText(@"当前位置已拼入，可以继续滚动。",@"Already captured. Keep scrolling.");
    else self.status.stringValue = self.preview.horizontal ?
        rssText(@"请在选区内缓慢左右滚动，保留重叠内容。",@"Scroll slowly left or right with overlap.") :
        rssText(@"请在选区内缓慢上下滚动，保留重叠内容。",@"Scroll slowly up or down with overlap.");
}
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)type {
    @autoreleasepool {
        if (self.closing || self.paused || self.stopped || self.stream != stream || type != SCStreamOutputTypeScreen ||
            !CMSampleBufferIsValid(sample) || !CMSampleBufferDataIsReady(sample)) return;
        NSArray *attachments = (__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample,false);
        NSNumber *frameStatus = [attachments.firstObject objectForKey:SCStreamFrameInfoStatus];
        if (!frameStatus || frameStatus.integerValue != SCFrameStatusComplete) return;
        RSSProgress p = {0};
        int result = rssRead(self.engine,CMSampleBufferGetImageBuffer(sample),&p);
        if (result == 1 || self.closing) return;
        if (result < 0) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (self.stream == stream) [self interrupt:@"选区尺寸已变化，无法继续采集。"];
            });
            return;
        }
        id image = result == 0 || result == 3 ? rssRender(self.engine,false) : nil;
        dispatch_async(dispatch_get_main_queue(), ^{
            if (self.stream != stream || self.paused) return;
            self.changing = NO;
            [self publish:p thumbnail:image status:result];
        });
    }
}

- (void)detach {
    self.generation++;
    SCStream *stream = self.stream;
    self.stream = nil;
    if (stream) {
        [stream removeStreamOutput:self type:SCStreamOutputTypeScreen error:NULL];
        [stream stopCaptureWithCompletionHandler:nil];
    }
    [self.outline orderOut:nil];
}
- (void)deliver:(id)image message:(NSString *)message {
    RSSCompletion callback = self.completion;
    self.completion = nil;
    self.trimView = nil;
    if (rssActive == self) rssActive = nil;
    if (callback) callback(image,message);
}
- (void)end:(BOOL)keep message:(NSString *)message {
    if (self.closing) return;
    self.closing = YES;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [self detach];
    [self.outline close];
    [self.panel close];
    BOOL trim = keep && self.trimRequested;
    // Drain any callback already holding a locked buffer before destroying
    // the engine. Late ScreenCaptureKit messages see closing and do nothing.
    dispatch_async(self.queue, ^{
        @autoreleasepool {
            CGImageRef source = NULL;
            void *document = trim ? rustshot_scroll_trim_create(self.engine,&source,rssPixels) : NULL;
            id image = trim ? CFBridgingRelease(source) : (keep ? rssRender(self.engine,true) : nil);
            rustshot_scroll_destroy(self.engine);
            self.engine = NULL;
            dispatch_async(dispatch_get_main_queue(), ^{
                if (trim) {
                    // Keep rssActive set through the trim and final render, including
                    // cancellation, so capture cannot be disabled or reentered midway.
                    self.trimView = [[RSSTrimView alloc] initWithSource:image document:document];
                    if (self.trimView) {
                        __weak RSSSession *weak = self;
                        self.trimView.completion = ^(id output){ [weak deliver:output message:nil]; };
                        @try { [self.trimView present]; }
                        @catch (NSException *error) { [self.trimView completeWith:nil]; }
                        return;
                    }
                }
                [self deliver:image message:keep && !image ?
                    rssText(@"长图生成失败，已返回原选区。",@"Could not compose. Returned to the selection.") : message];
            });
        }
    });
}
- (void)interrupt:(NSString *)message {
    if (self.closing || self.stopped) return;
    if (!self.preview.progress.width) { [self end:NO message:message]; return; }
    self.stopped = YES;
    [self detach];
    self.status.stringValue = message;
    self.done.enabled = self.trimButton.enabled = YES;
    self.pause.enabled = self.undo.enabled = NO;
}
- (void)finish:(id)sender { [self end:YES message:nil]; }
- (void)trimCapture:(id)sender {
    if (self.closing || !self.trimButton.enabled) return;
    self.trimRequested = YES;
    [self end:YES message:nil];
}
- (void)cancel:(id)sender { [self end:NO message:nil]; }
- (void)displayChanged:(NSNotification *)note { [self interrupt:@"显示器已变更，可保存已拼接部分。"]; }
- (void)pauseAndUndo:(BOOL)undo {
    if (self.closing || self.stopped || self.changing) return;
    self.changing = self.paused = YES;
    self.undo.enabled = self.pause.enabled = self.done.enabled = self.trimButton.enabled = NO;
    self.status.stringValue = undo ? rssText(@"正在撤销…",@"Undoing…") : rssText(@"正在暂停…",@"Pausing…");
    // Invalidate old callbacks first. The queue barrier commits only work
    // already in progress. Resuming always creates a fresh SCStream.
    [self detach];
    [self.outline orderFrontRegardless];
    NSUInteger generation = self.generation;
    dispatch_async(self.queue, ^{
        RSSProgress p = {0};
        if (self.closing) return;
        BOOL ok = (undo && rustshot_scroll_undo(self.engine,&p)) ||
            rustshot_scroll_current(self.engine,&p);
        id image = ok ? rssRender(self.engine,false) : nil;
        dispatch_async(dispatch_get_main_queue(), ^{
            if (self.closing || self.stopped || self.generation != generation) return;
            self.changing = NO;
            self.pause.title = rssText(@"继续",@"Resume");
            if (!ok) [self interrupt:@"无法恢复拼接状态。"];
            else [self publish:p thumbnail:image status:0];
        });
    });
}
- (void)togglePause:(id)sender {
    if (self.closing || self.stopped || self.changing) return;
    if (!self.paused) { [self pauseAndUndo:NO]; return; }
    self.changing = YES;
    self.paused = NO;
    self.undo.enabled = self.pause.enabled = NO;
    self.pause.title = rssText(@"暂停",@"Pause");
    self.status.stringValue = rssText(@"正在恢复长截图…",@"Resuming…");
    [self requestStream];
}
- (void)undoLast:(id)sender { [self pauseAndUndo:YES]; }
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self.stream == stream) [self interrupt:@"采集已中断，请检查屏幕录制权限。"];
    });
}
- (void)prepareStream:(SCShareableContent *)content {
    if (self.closing || self.stopped) return;
    SCDisplay *screen = nil;
    for (SCDisplay *candidate in content.displays) {
        if (candidate.displayID == self.displayID) { screen = candidate; break; }
    }
    if (!screen) { [self interrupt:@"未找到原显示器，请重新选择。"]; return; }
    SCContentFilter *filter = rustshotDisplayFilter(content,screen);
    if (!filter) { [self interrupt:@"无法排除 EaClip 窗口，请重新截图。"]; return; }
    CGSize points = filter.contentRect.size;
    if (round(points.width*filter.pointPixelScale) != self.pixels.width ||
        round(points.height*filter.pointPixelScale) != self.pixels.height) {
        [self interrupt:@"屏幕缩放已变更，请重新截图。"];
        return;
    }
    SCStreamConfiguration *config = [SCStreamConfiguration new];
    config.sourceRect = rssLocalRect(self.region,self.pixels,points);
    config.width = self.region.size.width;
    config.height = self.region.size.height;
    config.minimumFrameInterval = CMTimeMake(1,10);
    config.queueDepth = 3;
    config.showsCursor = NO;
    config.capturesAudio = NO;
    config.pixelFormat = kCVPixelFormatType_32BGRA;
    config.colorSpaceName = kCGColorSpaceSRGB;
    SCStream *stream = [[SCStream alloc] initWithFilter:filter configuration:config delegate:self];
    if (![stream addStreamOutput:self type:SCStreamOutputTypeScreen sampleHandlerQueue:self.queue error:NULL]) {
        [self interrupt:@"无法准备长截图。"];
        return;
    }
    self.stream = stream;
    [stream startCaptureWithCompletionHandler:^(NSError *error) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (self.closing || self.stopped || self.stream != stream) {
                if (!error) [stream stopCaptureWithCompletionHandler:nil];
            } else if (error) {
                [self interrupt:@"无法采集，请检查屏幕录制权限。"];
            } else if (self.changing && self.preview.progress.width) {
                self.changing = NO;
                [self publish:self.preview.progress thumbnail:nil status:0];
            }
        });
    }];
}
- (void)begin {
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(displayChanged:)
        name:NSApplicationDidChangeScreenParametersNotification object:nil];
    [self requestStream];
}
- (void)requestStream {
    self.generation++;
    NSUInteger generation = self.generation;
    [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:NO
        completionHandler:^(SCShareableContent *content, NSError *error) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (self.generation != generation || self.closing || self.paused || self.stopped) return;
                @try {
                    if (error || !content) [self interrupt:@"无法访问屏幕，请检查屏幕录制权限。"];
                    else [self prepareStream:content];
                } @catch (NSException *e) { [self interrupt:@"无法启动长截图。"]; }
            });
        }];
    __weak RSSSession *weak = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,15*NSEC_PER_SEC),dispatch_get_main_queue(), ^{
        RSSSession *session = weak;
        if (session && session.generation == generation && (session.changing || !session.preview.progress.width))
            [session interrupt:@"读取屏幕超时，请检查权限。"];
    });
}
@end

void rustshot_start_scroll(uint32_t display, CGRect rect, CGSize pixels, BOOL horizontal,
                           BOOL borders, RSSCompletion completion) {
    if (!NSThread.isMainThread || rssActive || !CGPreflightScreenCaptureAccess() ||
        CGRectIsEmpty(rect) || !CGRectContainsRect((CGRect){CGPointZero,pixels},rect)) {
        completion(nil,@"长截图不可用，请检查选区或屏幕录制权限。");
        return;
    }
    NSScreen *screen = nil;
    for (NSScreen *candidate in NSScreen.screens)
        if ([candidate.deviceDescription[@"NSScreenNumber"] unsignedIntValue] == display) screen = candidate;
    if (!screen) { completion(nil,@"屏幕已断开。"); return; }
    RSSSession *session = [RSSSession new];
    session.engine = rustshot_scroll_create(rect.size.width,rect.size.height,horizontal,borders);
    if (!session.engine) { completion(nil,@"请调整选区，滚动方向至少 64 px，另一边至少 32 px，上限 1600 万像素。"); return; }
    session.region = rect;
    session.pixels = pixels;
    session.displayID = display;
    session.completion = completion;
    session.queue = dispatch_queue_create("cc.alinko.eaclip.scroll",DISPATCH_QUEUE_SERIAL);
    rssActive = session;
    @try {
        [session buildPanel:screen horizontal:horizontal];
        [session begin];
    } @catch (NSException *e) { [session end:NO message:@"长截图初始化失败。"]; }
}

#ifdef RUSTSHOT_SMOKE
// Exercise the same CoreVideo lock, Rust handoff and CoreGraphics channel order
// used for real frames, without creating a stream or requesting permissions.
bool rustshot_scroll_check(void) {
    CGRect crop = CGRectMake(20,40,640,240);
    NSRect screen = NSMakeRect(-1440,-200,1440,900);
    if (!NSEqualRects(rssGlobalRect(crop,CGSizeMake(2880,1800),screen),
                      NSMakeRect(-1430,560,320,120))) return false;
    CVPixelBufferRef buffer = NULL;
    if (CVPixelBufferCreate(NULL,129,160,kCVPixelFormatType_32BGRA,NULL,&buffer) != kCVReturnSuccess)
        return false;
    bool passed = false;
    void *engine = rustshot_scroll_create(129,160,false,true);
    @try {
        if (CVPixelBufferLockBaseAddress(buffer,0) != kCVReturnSuccess) return false;
        uint8_t *data = CVPixelBufferGetBaseAddress(buffer);
        for (int y = 0; y < 160; y++) {
            uint8_t *row = data+y*CVPixelBufferGetBytesPerRow(buffer);
            for (int x = 0; x < 129; x++) {
                row[4*x] = 37; row[4*x+1] = y; row[4*x+2] = x; row[4*x+3] = 255;
            }
        }
        CVPixelBufferUnlockBaseAddress(buffer,0);
        RSSProgress p = {0};
        if (rssRead(engine,buffer,&p) != 0 || p.width != 129 || p.height != 160 ||
            rssRead(engine,buffer,&p) != 1) return false;
        id result = rssRender(engine,true);
        rustshot_scroll_destroy(engine);
        engine = NULL;
        CGImageRef image = (__bridge CGImageRef)result;
        if (!image || CGImageGetWidth(image)!=129 || CGImageGetHeight(image)!=160) return false;
        CFDataRef bytes = CGDataProviderCopyData(CGImageGetDataProvider(image));
        if (!bytes) return false;
        const uint8_t *last = CFDataGetBytePtr(bytes)+(159*129+128)*4;
        passed = last[0] == 37 && last[1] == 159 && last[2] == 128 && last[3] == 255;
        CFRelease(bytes);
        if (passed) passed = rssTrimCheck(buffer,NO) && rssTrimCheck(buffer,YES);
        if (passed) puts("Scrolling capture trimmed both axes, restored cuts and checked output pixels without screen access.");
    } @finally {
        CVPixelBufferRelease(buffer);
        rustshot_scroll_destroy(engine);
    }
    return passed;
}
#endif
