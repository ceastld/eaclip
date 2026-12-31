#pragma once
// Private to macos_pin.m. All scheduling and ownership changes are on main.
// No OCR text, glyphs or source images enter the preferences or pin snapshots.
@interface RSPinDirect : NSObject
@property(nonatomic,weak) NSImage *image;
@property(nonatomic) NSUInteger epoch, generation;
@property(nonatomic,strong) VNRecognizeTextRequest *request;
@property(nonatomic,strong) RSPinReading *result;
@property(atomic) BOOL cancelled;
@end
@implementation RSPinDirect
@end

static NSString *const pinDirectKey = @"cc.alinko.rustshot.pin.selectText";
#ifdef RUSTSHOT_SMOKE
// Only set around the synthetic responder test; never load user defaults or
// enqueue an OCR operation while exercising the fake panels.
static BOOL pinDirectFixture;
#endif
static BOOL pinDirectEnabled(void) {
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) return YES;
#endif
    id value = [NSUserDefaults.standardUserDefaults objectForKey:pinDirectKey];
    return !value || [value boolValue];
}

static BOOL pinDirectSize(NSSize size) {
    return size.width >= 1 && size.height >= 1 && size.width <= 4096 &&
           size.height <= 4096 && size.width * size.height <= 4000000;
}

static BOOL pinDirectAllowed(RSPinPanel *pin) {
    return pin.picture && pin.png && !pin.text && !pin.working && !pin.finishingPin &&
           !pin.compact && !pin.comparison && !pin.redacting && !pin.privacy.current && !pin.ignoresMouseEvents &&
           pin.visible && pinDirectSize(pin.picture.size) && !shelf().recent.terminating &&
           [shelf().pins containsObject:pin] && pinDirectEnabled();
}

static BOOL pinDirectCurrent(RSPinCanvas *canvas, RSPinDirect *ticket) {
    RSPinPanel *pin = (RSPinPanel *)canvas.window;
    return ticket && !ticket.cancelled && canvas.direct == ticket && pin.contentView == canvas && ticket.image &&
           ticket.image == pin.picture && ticket.epoch == pin.contentEpoch &&
           ticket.generation == shelf().generation && pinDirectAllowed(pin);
}

static RSPinDirect *pinDirectTicket(RSPinPanel *pin) {
    RSPinDirect *ticket = [RSPinDirect new];
    ticket.image = pin.picture;
    ticket.epoch = pin.contentEpoch;
    ticket.generation = shelf().generation;
    return ticket;
}

static VNRecognizeTextRequest *pinReadRequest(void) {
    VNRecognizeTextRequest *request = [VNRecognizeTextRequest new];
    request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
    request.recognitionLanguages = @[@"zh-Hans",@"en-US"];
    request.usesLanguageCorrection = NO;
    return request;
}

static void pinDirectFinish(RSPinCanvas *canvas, RSPinDirect *ticket, RSPinReading *reading) {
    if (!ticket || canvas.direct != ticket) return;
    ticket.request = nil;
    BOOL finding = canvas.find && canvas.tool == RSReadText && !canvas.reading && !canvas.readingRequest;
    if ((canvas.tool && !finding) || !pinDirectCurrent(canvas,ticket)) {
        if (finding) [canvas selectTool:RSNone];
        else [canvas discardDirect];
        return;
    }
    // Keep a completed ticket even for an empty result so repainting won't
    // spin the recognizer on a photo. E remains an explicit retry.
    ticket.result = reading;
    if (finding) [canvas finishFindReading:reading];
    if (!reading) return;
    canvas.window.acceptsMouseMovedEvents = YES;
    [canvas.window invalidateCursorRectsForView:canvas];
    canvas.needsDisplay = YES;
}

// At most one visible pin lends the local Vision worker a retained CGImage.
// Other windows do not retain queued bitmaps. Speculative reads never occupy
// the serial decoder, edit slots, save guard or session-snapshot lock.
static BOOL pinDirectRunning, pinDirectQueued;
static void pinScheduleDirect(void) {
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) return;
#endif
    if (pinDirectRunning || pinDirectQueued || !pinDirectEnabled()) return;
    pinDirectQueued = YES;
    dispatch_async(dispatch_get_main_queue(), ^{
        pinDirectQueued = NO;
        for (RSPinPanel *pin in shelf().pins.copy) {
            RSPinCanvas *view = (RSPinCanvas *)pin.contentView;
            if (![view isKindOfClass:RSPinCanvas.class] || view.direct || view.tool ||
                !pinDirectAllowed(pin)) continue;
            RSPinDirect *ticket = pinDirectTicket(pin);
            view.direct = ticket;
            CGImageRef image = [pin.picture CGImageForProposedRect:NULL context:nil hints:nil];
            if (!image || !pinDirectSize(NSMakeSize(CGImageGetWidth(image),CGImageGetHeight(image))) ||
                !pinDirectCurrent(view,ticket)) continue;
            id pixels = CFBridgingRelease(CGImageRetain(image));
            VNRecognizeTextRequest *request = pinReadRequest();
            ticket.request = request;
            __weak RSPinCanvas *owner = view;
            pinDirectRunning = YES;
            dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY,0), ^{
                @autoreleasepool {
                    RSPinReading *reading = nil;
                    @try { if (!ticket.cancelled) reading = rsPinRead((__bridge CGImageRef)pixels,request); }
                    @catch (NSException *exception) {}
                    dispatch_async(dispatch_get_main_queue(), ^{
                        pinDirectRunning = NO;
                        pinDirectFinish(owner,ticket,reading);
                        pinScheduleDirect();
                    });
                }
            });
            break;
        }
    });
}
