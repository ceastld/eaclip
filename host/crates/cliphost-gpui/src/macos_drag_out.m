// The system's drag pasteboard is separate from the general clipboard. Expose
// only the approved representations, never a private row ID or a move token.
#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>
#include <stdint.h>
#include <stdbool.h>

typedef struct {
    size_t index;
    const char *kind;
    const uint8_t *bytes;
    size_t length;
} ECDragPart;
enum { ECCheckLive = 0, ECCheckWorker = 1, ECCheckMainProvider = 2 };
typedef bool (*ECDragVerify)(void *,uint8_t);
typedef bool (*ECDragBegin)(void *);
typedef void (*ECDragRelease)(void *);

@class ECOutgoing;
@interface ECDragProvider : NSObject <NSPasteboardItemDataProvider>
@property (weak) ECOutgoing *source;
@property (copy) NSDictionary<NSString *, NSData *> *values;
@end

@interface ECOutgoing : NSObject <NSDraggingSource>
@property void *context;
@property ECDragVerify verify;
@property ECDragBegin begin;
@property ECDragRelease releaseContext;
@property BOOL checking, finished, started;
@property (strong) NSEvent *dragEvent;
@property (strong) NSArray<ECDragProvider *> *providers;
@property (weak) NSView *view;
@property (weak) NSWindow *window;
@property (strong) NSDraggingSession *session;
@property (strong) NSTimer *timer;
@property (strong) id monitor;
@property NSInteger boardVersion;
- (BOOL)current:(BOOL)full;
- (BOOL)claimSession;
// Neither callback reads the session. Offscreen checks use the same paths.
- (BOOL)ignoreModifierKeysForDraggingSession:(nullable NSDraggingSession *)session;
- (NSDragOperation)draggingSession:(nullable NSDraggingSession *)session
    sourceOperationMaskForDraggingContext:(NSDraggingContext)context;
- (void)finish;
- (NSArray<NSDraggingItem *> *)items:(const ECDragPart *)parts count:(size_t)n point:(NSPoint)p;
@end

static ECOutgoing *ecOutgoing;

static BOOL ecOwnWindowAtPointer(void) {
    NSPoint point = NSEvent.mouseLocation;
    NSInteger top = [NSWindow windowNumberAtPoint:point belowWindowWithWindowNumber:0];
    if (top <= 0) return NO;
    for (NSWindow *window in NSApp.windows)
        if (window.visible && window.windowNumber == top && !window.ignoresMouseEvents) return YES;
    return NO;
}

// These buffers borrow the immutable Rust snapshot until finish. Only hand
// AppKit its own copy after checking the whole batch again on the worker.
@implementation ECDragProvider
- (void)pasteboard:(NSPasteboard *)board item:(NSPasteboardItem *)item
    provideDataForType:(NSPasteboardType)type {
    @autoreleasepool {
        ECOutgoing *source = self.source;
        if (!source || !item || !type) return;
        if (board && [board.name isEqualToString:NSPasteboardNameGeneral]) return;
        if (board && NSThread.isMainThread &&
            (!source.window.visible || source.window.miniaturized || ecOwnWindowAtPointer())) return;
        @synchronized (source) {
            @try {
                if (!source.started || ![source current:NO]) return;
                NSData *value = self.values[type];
                if (!value.length) return;
                NSData *copy = [NSData dataWithBytes:value.bytes length:value.length];
                if ([source current:YES]) [item setData:copy forType:type];
            } @catch (NSException *exception) {}
        }
    }
}
@end

@implementation ECOutgoing
- (BOOL)current:(BOOL)full {
    @synchronized (self) {
        uint8_t mode = !full ? ECCheckLive :
            (NSThread.isMainThread ? ECCheckMainProvider : ECCheckWorker);
        return !_finished && _context && _verify && _verify(_context,mode);
    }
}
- (BOOL)claimSession {
    @synchronized (self) {
        if (_finished || _checking || !_context || !_begin) return NO;
        if (!_started) _started = _begin(_context);
        return _started;
    }
}
- (void)draggingSession:(NSDraggingSession *)session willBeginAtPoint:(NSPoint)point {
    // Some AppKit paths enter a nested run loop before begin... returns.
    // Claim only once a real session exists, never while doing preflight.
    if (![self claimSession]) [self finish];
}
- (void)finish {
    if (_monitor) {
        [NSEvent removeMonitor:_monitor];
        _monitor = nil;
    }
    [_timer invalidate];
    _timer = nil;
    @synchronized (self) {
        _finished = YES;
        // An abandoned verification may still be using the Rust pointer.
        // It will return to main and finish the release without any join.
        if (!_checking && _context) {
            void *context = _context;
            _context = NULL;
            _releaseContext(context);
        }
    }
    _providers = nil;
    _session = nil;
    _dragEvent = nil;
    if (ecOutgoing == self) ecOutgoing = nil;
}
- (NSDragOperation)draggingSession:(nullable NSDraggingSession *)session
    sourceOperationMaskForDraggingContext:(NSDraggingContext)context {
    return context == NSDraggingContextOutsideApplication && [self current:NO]
        ? NSDragOperationCopy : NSDragOperationNone;
}
- (BOOL)ignoreModifierKeysForDraggingSession:(nullable NSDraggingSession *)session { return YES; }
- (void)draggingSession:(NSDraggingSession *)session endedAtPoint:(NSPoint)point
    operation:(NSDragOperation)operation {
    [self finish];
}
- (NSArray<NSDraggingItem *> *)items:(const ECDragPart *)parts count:(size_t)n point:(NSPoint)p {
    if (!parts || !n || n > 200) return nil;
    NSSet *allowed = [NSSet setWithArray:@[NSPasteboardTypeString, NSPasteboardTypeHTML,
        NSPasteboardTypeRTF, NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardTypeTIFF,
        @"public.jpeg", @"com.compuserve.gif", @"org.webmproject.webp", @"com.microsoft.bmp"]];
    NSMutableArray *items = [NSMutableArray array];
    NSMutableArray *providers = [NSMutableArray array];
    size_t offset = 0, budget = 64 * 1024 * 1024;
    while (offset < n) {
        NSUInteger index = items.count;
        if (index >= 50 || parts[offset].index != index) return nil;
        NSMutableDictionary *formats = [NSMutableDictionary dictionary];
        NSMutableArray *types = [NSMutableArray array];
        while (offset < n && parts[offset].index == index) {
            const ECDragPart *part = parts + offset++;
            if (!part->kind || !part->bytes || !part->length || part->length > budget) return nil;
            NSString *type = [NSString stringWithUTF8String:part->kind];
            if (!type || ![allowed containsObject:type] || formats[type]) return nil;
            budget -= part->length;
            formats[type] = [NSData dataWithBytesNoCopy:(void *)part->bytes
                                                 length:part->length freeWhenDone:NO];
            [types addObject:type];
        }
        ECDragProvider *provider = [ECDragProvider new];
        provider.source = self;
        provider.values = formats;
        [providers addObject:provider];
        NSPasteboardItem *writer = [NSPasteboardItem new];
        if (![writer setDataProvider:provider forTypes:types]) return nil;
        NSDraggingItem *item = [[NSDraggingItem alloc] initWithPasteboardWriter:writer];
        NSString *name = formats[NSPasteboardTypeFileURL] ? @"doc" :
            (formats[NSPasteboardTypeString] ? @"doc.text" : @"photo");
        NSImage *image = [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
        if (!item || !image) return nil;
        // A generic icon avoids leaking filenames, thumbnails and secrets.
        CGFloat shift = 3 * MIN(index, 4);
        [item setDraggingFrame:NSMakeRect(p.x-14+shift,p.y-14-shift,28,28) contents:image];
        [items addObject:item];
    }
    self.providers = providers;
    return items;
}
- (void)check {
    if ([self current:NO] && _window && _view.window == _window &&
        _window.visible && !_window.miniaturized) return;
    // A receiver may have requested formats eagerly. Invalidate only this
    // session's drag board while it still belongs to us.
    @try {
        NSPasteboard *board = _session.draggingPasteboard;
        if (ecOutgoing == self && board && board.changeCount == _boardVersion &&
            board.name.length && ![board.name isEqualToString:NSPasteboardNameGeneral])
            [board clearContents];
    } @catch (NSException *exception) {}
    [self finish];
}
@end

static BOOL ecLeftDrag(NSEventType type, NSUInteger buttons, NSTimeInterval eventTime,
                       NSTimeInterval uptime) {
    // Event timestamps and systemUptime both count seconds since boot. GPUI
    // also replays drag positions for auto-scroll; require a physical gesture.
    return type == NSEventTypeLeftMouseDragged && (buttons & 1u) != 0 &&
        eventTime > 0 && uptime >= eventTime && uptime-eventTime <= 1.5;
}

static BOOL ecCanDrag(NSView *view, NSEvent *event) {
    NSWindow *window = view.window;
    return window && window == event.window && window.visible && window.isKeyWindow &&
        !window.attachedSheet && !window.miniaturized && NSApp.isActive &&
        ecLeftDrag(event.type,NSEvent.pressedMouseButtons,event.timestamp,NSProcessInfo.processInfo.systemUptime) &&
        !NSPointInRect(NSEvent.mouseLocation,NSInsetRect(window.frame,-4,-4)) &&
        !ecOwnWindowAtPointer();
}

bool ec_drag_out_crossed(void *rawView) {
    if (!NSThread.isMainThread || !rawView || ecOutgoing) return false;
    @try { return ecCanDrag((__bridge NSView *)rawView,NSApp.currentEvent); }
    @catch (NSException *exception) { return false; }
}

// Always consume the Rust box exactly once. AppKit may enter a nested event
// loop, so defer the session start until GPUI has released all its borrows.
void ec_drag_out_start(void *rawView, const ECDragPart *parts, size_t count,
                       void *context, ECDragVerify verify, ECDragBegin begin, ECDragRelease release) {
    if (!context || !release) return;
    if (!verify || !begin || !ec_drag_out_crossed(rawView)) { release(context); return; }
    ECOutgoing *source = [ECOutgoing new];
    source.context = context;
    source.verify = verify;
    source.begin = begin;
    source.releaseContext = release;
    @try {
        NSView *view = (__bridge NSView *)rawView;
        source.view = view;
        source.window = view.window;
        NSEvent *event = NSApp.currentEvent;
        source.dragEvent = event;
        NSPoint p = [view convertPoint:event.locationInWindow fromView:nil];
        NSArray *items = [source items:parts count:count point:p];
        if (!items.count) { [source finish]; return; }
        ecOutgoing = source;
        // Any new click, release or Escape before the deferred start retires
        // the captured event. Never reuse it while a later gesture is down.
        __weak ECOutgoing *awaiting = source;
        source.monitor = [NSEvent addLocalMonitorForEventsMatchingMask:
            NSEventMaskLeftMouseUp | NSEventMaskLeftMouseDown | NSEventMaskKeyDown | NSEventMaskLeftMouseDragged
            handler:^NSEvent *(NSEvent *next) {
                ECOutgoing *pending = awaiting;
                @try {
                    if (next.type == NSEventTypeLeftMouseDragged && ecCanDrag(pending.view,next))
                        pending.dragEvent = next;
                    else if (next.type != NSEventTypeKeyDown || next.keyCode == 53)
                        [pending finish];
                } @catch (NSException *error) { [pending finish]; }
                return next;
            }];
        if (!source.monitor) { [source finish]; return; }
        source.checking = YES;
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
            // Do not hold the provider lock or a GPUI borrow over filesystem
            // and SQLite validation. Mouse moves and internal drops continue.
            BOOL ready = verify(context,ECCheckWorker);
            dispatch_async(dispatch_get_main_queue(), ^{
                source.checking = NO;
                @try {
                    NSView *owner = source.view;
                    NSEvent *latest = source.dragEvent;
                    if (!ready || ecOutgoing != source || !owner || owner.window != source.window ||
                        !latest || ![source current:NO] || !ecCanDrag(owner,latest)) {
                        [source finish];
                        return;
                    }
                    [NSEvent removeMonitor:source.monitor];
                    source.monitor = nil;
                    NSPoint start = [owner convertPoint:latest.locationInWindow fromView:nil];
                    for (NSDraggingItem *item in items)
                        item.draggingFrame = NSOffsetRect(item.draggingFrame,start.x-p.x,start.y-p.y);
                    NSDraggingSession *session = [owner beginDraggingSessionWithItems:items
                                                                                event:latest source:source];
                    if (!session || ecOutgoing != source || ![source claimSession]) { [source finish]; return; }
                    source.dragEvent = nil;
                    source.session = session;
                    source.boardVersion = session.draggingPasteboard.changeCount;
                    __weak ECOutgoing *weak = source;
                    source.timer = [NSTimer timerWithTimeInterval:0.1 repeats:YES block:^(NSTimer * __unused timer) {
                        [weak check];
                    }];
                    [NSRunLoop.mainRunLoop addTimer:source.timer forMode:NSRunLoopCommonModes];
                } @catch (NSException *exception) { [source finish]; }
            });
        });
    } @catch (NSException *exception) { [source finish]; }
}

#ifdef EACLIP_DRAG_OUT_SMOKE
#include <stdio.h>
static int retired;
static int claimed;
static bool ecTestDrag(void *ctx, uint8_t mode) { return *(bool *)ctx; }
static bool ecTestBegin(void *ctx) { claimed++; return *(bool *)ctx; }
static void ecTestRelease(void *ctx) { retired++; }

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        if (!ecLeftDrag(NSEventTypeLeftMouseDragged,1,12,12.1) ||
            ecLeftDrag(NSEventTypeLeftMouseDragged,0,12,12.1) ||
            ecLeftDrag(NSEventTypeLeftMouseDragged,2,12,12.1) ||
            ecLeftDrag(NSEventTypeLeftMouseDragged,1,10,12.1) ||
            ecLeftDrag(NSEventTypeMouseMoved,1,12,12.1)) return 10;
        bool live = true;
        ECOutgoing *source = [ECOutgoing new];
        source.context = &live;
        source.verify = ecTestDrag;
        source.begin = ecTestBegin;
        source.releaseContext = ecTestRelease;
        NSData *text = [@"青屿设计周 🦀" dataUsingEncoding:NSUTF8StringEncoding];
        NSData *file = [@"file:///private/tmp/example%20file" dataUsingEncoding:NSUTF8StringEncoding];
        ECDragPart parts[] = {
            {0,"public.utf8-plain-text",text.bytes,text.length},
            {1,"public.file-url",file.bytes,file.length},
        };
        if ([source items:parts count:2 point:NSZeroPoint].count != 2 ||
            ![source ignoreModifierKeysForDraggingSession:nil] ||
            [source draggingSession:nil sourceOperationMaskForDraggingContext:NSDraggingContextOutsideApplication] != NSDragOperationCopy ||
            [source draggingSession:nil sourceOperationMaskForDraggingContext:NSDraggingContextWithinApplication] != NSDragOperationNone)
            return 11;
        // Exercise AppKit's actual data-provider callback with unowned items.
        // No system pasteboard, input event or receiving application is used.
        NSPasteboardItem *one = [NSPasteboardItem new], *two = [NSPasteboardItem new];
        [source.providers[0] pasteboard:nil item:one provideDataForType:NSPasteboardTypeString];
        if (one.types.count || claimed || ![source claimSession] || ![source claimSession] || claimed != 1)
            return 18;
        [source.providers[0] pasteboard:nil item:one provideDataForType:NSPasteboardTypeString];
        [source.providers[1] pasteboard:nil item:two provideDataForType:NSPasteboardTypeFileURL];
        if (![[one dataForType:NSPasteboardTypeString] isEqual:text] ||
            ![[two dataForType:NSPasteboardTypeFileURL] isEqual:file]) return 12;
        live = false;
        NSPasteboardItem *stale = [NSPasteboardItem new];
        ECDragProvider *retained = source.providers.firstObject;
        [retained pasteboard:nil item:stale provideDataForType:NSPasteboardTypeString];
        if (stale.types.count ||
            [source draggingSession:nil sourceOperationMaskForDraggingContext:NSDraggingContextOutsideApplication]) return 13;
        parts[0].kind = "private.unknown";
        if ([source items:parts count:2 point:NSZeroPoint]) return 14;
        parts[0].kind = "public.png";
        parts[0].length = 64*1024*1024+1;
        if ([source items:parts count:2 point:NSZeroPoint]) return 15;
        [source finish];
        [source finish];
        live = true;
        [retained pasteboard:nil item:stale provideDataForType:NSPasteboardTypeString];
        if (stale.types.count || retired != 1) return 16;
        ec_drag_out_start(NULL,NULL,0,&live,ecTestDrag,ecTestBegin,ecTestRelease);
        if (retired != 2 || claimed != 1) return 17;
        // Return to an internal target while a check is in flight. The
        // pending source cannot claim, publish or prematurely free its state.
        ECOutgoing *pending = [ECOutgoing new];
        pending.context = &live;
        pending.verify = ecTestDrag;
        pending.begin = ecTestBegin;
        pending.releaseContext = ecTestRelease;
        pending.checking = YES;
        if ([pending claimSession]) return 19;
        [pending finish];
        if (retired != 2 || [pending current:NO]) return 20;
        pending.checking = NO;
        if ([pending claimSession]) return 21;
        [pending finish];
        [pending finish];
        if (retired != 3 || claimed != 1) return 22;
        puts("Outgoing drag verified copy-only items, deferred data and stale sessions offscreen.");
        return 0;
    }
}
#endif
