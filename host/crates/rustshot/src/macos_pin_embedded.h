#pragma once
// Private to macos_pin.m. Opaque, per-version UUIDs are the only links
// between the clipboard page and this process's live and recent windows.
// Neither the public index nor a pending request keeps a window alive.
typedef void (*RSPinVisit)(void *,const uint8_t *,int64_t,bool,bool,uint32_t,uint32_t);
typedef void (*RSPinThumbnailReply)(void *,const uint8_t *,size_t);
enum { RSPinLocate = 1, RSPinDuplicate, RSPinRestore, RSPinCopy };

static NSUUID *pinEmbeddedOpenKey(RSPinPanel *pin) {
    RSPinCanvas *view = (RSPinCanvas *)pin.contentView;
    if (![view isKindOfClass:RSPinCanvas.class] || !pinCanLocate(pin) ||
        pin.working || pin.finishingPin || pin.input || pin.editingAccess || pin.comparison ||
        pin.attachedSheet || pin.scan || view.tool || view.find || view.draggingCrop ||
        view.textTracking || view.readingRequest || view.reading ||
        (pin.picture ? !pin.png.length || pin.text : !pin.text.length || pin.png)) {
        pin.embeddedKey = nil;
        return nil;
    }
    NSUInteger state = (pin.locked ? 1 : 0) | (pin.ignoresMouseEvents ? 2 : 0);
    if (!pin.embeddedKey || pin.embeddedEpoch != pin.contentEpoch || pin.embeddedState != state) {
        pin.embeddedKey = NSUUID.UUID;
        pin.embeddedEpoch = pin.contentEpoch;
        pin.embeddedState = state;
    }
    return pin.embeddedKey;
}

static NSUUID *pinEmbeddedClosedKey(RSSessionPin *record) {
    if (record.recordID <= 0 || !record.closedAt || !record.residentCost ||
        (record.layout.flags & SessionText ? !record.text.length : !record.pixels || !record.png.length))
        return nil;
    if (!record.embeddedKey) record.embeddedKey = NSUUID.UUID;
    return record.embeddedKey;
}

static BOOL pinEmbeddedHidden(RSSessionPin *record) {
    return (record.layout.flags & SessionHidden) != 0;
}

// Resolve against membership, not a window number, a row index or a recent
// record ID. A hidden panel that becomes visible again has a new contentEpoch.
static id pinEmbeddedResolve(NSUUID *key) {
    RSPinShelf *owner = pinShelf;
    if (!key || !owner || owner.recent.terminating) return nil;
    for (RSPinPanel *pin in owner.pins) {
        if ([pin.embeddedKey isEqual:key])
            return [pinEmbeddedOpenKey(pin) isEqual:key] ? pin : nil;
    }
    for (RSSessionPin *record in owner.recent.entries) {
        if (record != owner.recent.transfer && [record.embeddedKey isEqual:key])
            return [pinEmbeddedClosedKey(record) isEqual:key] ? record : nil;
    }
    return nil;
}

static void pinEmbeddedVisit(NSUUID *key, int64_t added, BOOL closed, BOOL image, NSSize size,
                             void *context, RSPinVisit visit) {
    uint8_t bytes[16];
    [key getUUIDBytes:bytes];
    visit(context,bytes,added,closed,image,(uint32_t)size.width,(uint32_t)size.height);
}

// The list is bounded by MaxPins + MaxClosedPins. A revision poll only
// inspects state and compares UUIDs. It does not touch image data or text.
static uint64_t pinEmbeddedIndex(void *context, RSPinVisit visit) {
    static uint64_t revision;
    static NSArray<NSUUID *> *last;
    static BOOL chinese;
    RSPinShelf *owner = pinShelf; // Never instantiate a shelf or run startup restore.
    NSMutableArray<NSUUID *> *keys = [NSMutableArray array];
    if (owner && !owner.recent.terminating) {
        for (RSPinPanel *pin in owner.pins.reverseObjectEnumerator) {
            NSUUID *key = pinEmbeddedOpenKey(pin);
            if (!key) continue;
            [keys addObject:key];
            if (visit) pinEmbeddedVisit(key,pin.embeddedAdded,NO,pin.picture != nil,
                                        pin.picture ? pin.picture.size : NSZeroSize,context,visit);
        }
        for (RSSessionPin *record in owner.recent.entries) {
            if (record == owner.recent.transfer) continue;
            NSUUID *key = pinEmbeddedClosedKey(record);
            if (!key) continue;
            [keys addObject:key];
            if (visit) {
                BOOL image = !(record.layout.flags & SessionText);
                NSSize size = NSZeroSize;
                if (image && !pinEmbeddedHidden(record)) {
                    CGImageRef pixels = (__bridge CGImageRef)record.pixels;
                    size = NSMakeSize(CGImageGetWidth(pixels),CGImageGetHeight(pixels));
                }
                pinEmbeddedVisit(key,(int64_t)record.closedAt.timeIntervalSince1970,YES,image,size,context,visit);
            }
        }
    }
    BOOL language = rsUIIsChinese();
    if (language != chinese || ![last isEqualToArray:keys]) {
        last = keys.copy;
        chinese = language;
        ++revision;
    }
    return revision;
}

uint64_t rustshot_embedded_pins_revision(void) {
    if (!NSThread.isMainThread) return 0;
    @autoreleasepool {
        @try { return pinEmbeddedIndex(NULL,NULL); }
        @catch (NSException *exception) { return 0; }
    }
}

bool rustshot_embedded_pins(void *context, RSPinVisit visit) {
    if (!NSThread.isMainThread || !context || !visit) return false;
    @autoreleasepool {
        @try { pinEmbeddedIndex(context,visit); return true; }
        @catch (NSException *exception) { return false; }
    }
}

static int pinEmbeddedPerform(NSUUID *key, uint32_t action, NSPasteboard *board) {
    RSPinShelf *owner = pinShelf;
    id item = pinEmbeddedResolve(key);
    if (!item) return PinInvalid;
    if (!resumeIdle(owner) || resumePending) return PinLimit;
    if ([item isKindOfClass:RSSessionPin.class]) {
        if (action != RSPinRestore) return PinInvalid;
        return reopenClosedPin(owner,((RSSessionPin *)item).recordID);
    }
    RSPinPanel *pin = item;
    switch (action) {
        case RSPinLocate:
            if (!pinShowLocation(owner,pin)) return PinNoScreen;
            if (pinEmbeddedResolve(key) != pin) { pinEndLocation(owner); return PinInvalid; }
            owner.locationMarker.level = MAX(owner.locationMarker.level,pin.level + 1);
            return PinOK;
        case RSPinDuplicate:
            return pinCanDuplicate(pin) ? pinDuplicate(pin) : PinInvalid;
        case RSPinCopy: {
            if (!board) board = NSPasteboard.generalPasteboard;
            NSInteger version = board.changeCount;
            if (!board || version < 0 || pinEmbeddedResolve(key) != pin) return PinInvalid;
            // Write the full committed text or the exact annotated PNG. The
            // established publishers reject changed boards and tag internal writes.
            BOOL ok = pin.text ? pinPublishText(board,version,pin.text)
                               : rustshot_publish_pin_png(board,pin.png,version) == 0;
            return ok ? PinOK : PinNoClipboard;
        }
        default: return PinInvalid;
    }
}

int rustshot_embedded_pin_perform(const uint8_t *token, uint32_t action) {
    if (!NSThread.isMainThread) return PinMainThread;
    if (!token) return PinInvalid;
    @autoreleasepool {
        @try { return pinEmbeddedPerform([[NSUUID alloc] initWithUUIDBytes:token],action,nil); }
        @catch (NSException *exception) { return PinUnavailable; }
    }
}

// Never sample the original layer, an OCR overlay or the H comparison image.
// Only the job at the head of the queue borrows immutable, decoded pixels.
static id pinEmbeddedPixels(NSUUID *key) {
    id item = pinEmbeddedResolve(key);
    if ([item isKindOfClass:RSSessionPin.class]) {
        RSSessionPin *record = item;
        if (!pinEmbeddedHidden(record) && !(record.layout.flags & SessionText)) return record.pixels;
    } else if ([item isKindOfClass:RSPinPanel.class]) {
        RSPinPanel *pin = item;
        CGImageRef pixels = [pin.picture CGImageForProposedRect:NULL context:nil hints:nil];
        if (pixels && pinEmbeddedResolve(key) == pin) return CFBridgingRelease(CGImageRetain(pixels));
    }
    return nil;
}

static NSData *pinEmbeddedRender(id pixels) {
    if (!pixels || NSThread.isMainThread) return nil;
    CGImageRef image = (__bridge CGImageRef)pixels;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    if (!w || !h || w > 32768 || h > 32768 || w > MaxPixels/h) return nil;
    CGFloat factor = MIN(1.,240./MAX(w,h));
    w = MAX(1,lround(w*factor));
    h = MAX(1,lround(h*factor));
    CGContextRef context = pinBitmap(w,h,NULL);
    if (!context) return nil;
    @try {
        CGContextSetBlendMode(context,kCGBlendModeCopy);
        CGContextSetInterpolationQuality(context,kCGInterpolationHigh);
        CGContextDrawImage(context,CGRectMake(0,0,w,h),image);
        id bitmap = CFBridgingRelease(CGBitmapContextCreateImage(context));
        NSData *png = bitmap ? pngData((__bridge CGImageRef)bitmap) : nil;
        return png.length <= 512*1024 ? png : nil;
    } @finally { CGContextRelease(context); }
}

@interface RSPinThumbRequest : NSObject
@property(nonatomic,strong) NSUUID *key;
@property(nonatomic) void *context;
@property(nonatomic) RSPinThumbnailReply reply;
@end
@implementation RSPinThumbRequest
@end

static NSMutableArray<RSPinThumbRequest *> *pinThumbRequests;
static void pinEmbeddedStart(void);

typedef void (^RSPinThumbPost)(dispatch_block_t);
#ifdef RUSTSHOT_SMOKE
static RSPinThumbPost pinThumbTestPost;
#endif
static RSPinThumbPost pinEmbeddedPost(void) {
#ifdef RUSTSHOT_SMOKE
    if (pinThumbTestPost) return pinThumbTestPost;
#endif
    return ^(dispatch_block_t block){ dispatch_async(dispatch_get_main_queue(),block); };
}

static void pinEmbeddedReply(RSPinThumbRequest *request, NSData *png) {
    @try {
        if (png.length) {
            id item = pinEmbeddedResolve(request.key);
            if (!item || ([item isKindOfClass:RSSessionPin.class] && pinEmbeddedHidden(item))) png = nil;
        }
    } @catch (NSException *exception) { png = nil; }
    request.reply(request.context,png.bytes,png.length);
}

static void pinEmbeddedFinish(NSData *png) {
    RSPinThumbRequest *request = pinThumbRequests.firstObject;
    [pinThumbRequests removeObjectAtIndex:0];
    if (pinThumbRequests.count) pinEmbeddedPost()(^{ pinEmbeddedStart(); });
    pinEmbeddedReply(request,png);
}

static void pinEmbeddedStart(void) {
    id pixels = nil;
    @try { pixels = pinEmbeddedPixels(pinThumbRequests.firstObject.key); }
    @catch (NSException *exception) {}
    if (!pixels) { pinEmbeddedFinish(nil); return; }
    RSPinThumbPost post = pinEmbeddedPost();
    dispatch_async(pinDecoder(), ^{
        @autoreleasepool {
            NSData *png = nil;
            @try { png = pinEmbeddedRender(pixels); }
            @catch (NSException *exception) {}
            post(^{ pinEmbeddedFinish(png); });
        }
    });
}

bool rustshot_embedded_pin_thumbnail(const uint8_t *token, void *context, RSPinThumbnailReply reply) {
    if (!NSThread.isMainThread || !context || !reply) return false;
    @autoreleasepool {
        @try {
            if (!token || pinThumbRequests.count >= 2*(MaxPins+MaxClosedPins)) {
                pinEmbeddedPost()(^{ reply(context,NULL,0); });
                return true;
            }
            RSPinThumbRequest *request = [RSPinThumbRequest new];
            request.key = [[NSUUID alloc] initWithUUIDBytes:token];
            request.context = context;
            request.reply = reply;
            if (!pinThumbRequests) pinThumbRequests = [NSMutableArray array];
            [pinThumbRequests addObject:request];
            if (pinThumbRequests.count == 1)
                pinEmbeddedPost()(^{ pinEmbeddedStart(); });
            return true;
        } @catch (NSException *exception) { return false; }
    }
}
