// Included by macos_pin.m after the panel and canvas declarations. Both
// recognizers consume the same flattened PNG used by Copy on the current pin.
typedef void (*RSPinScanSink)(void *, const uint8_t *, size_t);
extern int rustshot_macos_pin_barcodes(const uint8_t *, size_t, void *, RSPinScanSink);
extern int rustshot_macos_recognize_table(const uint8_t *, size_t, void *, RSPinScanSink);
extern bool rustshot_macos_pin_table_preview(NSWindow *, NSArray<NSArray<NSString *> *> *,
                                            BOOL (^)(void), void (^)(void));
static BOOL pinPublishText(NSPasteboard *, NSInteger, NSString *);

static void pinScanCollect(void *context, const uint8_t *bytes, size_t length) {
    if (!context || !bytes || !length || length > 4*MaxText) return;
    NSMutableData *data = (__bridge NSMutableData *)context;
    @try { if (!data.length) [data appendBytes:bytes length:length]; }
    @catch (NSException *exception) {}
}

static id pinScanResult(BOOL table, NSData *data) {
    if (!data.length || data.length > (table ? 4*MaxText : MaxText)) return nil;
    if (table) return [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
    return [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
}

static NSString *pinScanError(BOOL table, int status) {
    if (table) {
        if (status == 2) return label(@"未找到可靠的行列。请裁剪到表格区域，或改用选字。",
            @"No reliable rows and columns. Crop to the table or use text selection.");
        if (status == 1 || status == 3) return label(@"图片或表格过大，请先裁剪到表格区域。",
            @"The image or table is too large. Crop to the table first.");
        return label(@"无法识别或预览表格，请重试。",@"Could not recognize or preview the table. Try again.");
    }
    if (status == 2) return label(@"正在识别其他条码，请稍后重试。",@"Another scan is in progress. Try again shortly.");
    if (status == 3) return label(@"无法读取图片，请先裁剪到条码区域。",@"Could not read the image. Crop to the code first.");
    if (status == 5) return label(@"条码文字过长或含不安全字符。",@"Code text is too long or contains unsafe characters.");
    if (status == 6) return label(@"没有找到含文字的二维码或条形码。",@"No QR codes or barcodes containing text found.");
    return label(@"无法识别或预览条码，请重试。",@"Could not scan or preview codes. Try again.");
}

static NSAlert *pinCodeReview(NSString *text) {
    NSAlert *alert = [NSAlert new];
    alert.messageText = label(@"二维码和条形码",@"QR Codes and Barcodes");
    alert.informativeText = label(@"请核对后复制。链接仅显示为文字。",
                                  @"Review before copying. Links are shown as plain text.");
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,400,160)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    NSTextView *view = [[NSTextView alloc] initWithFrame:scroll.contentView.bounds];
    view.richText = view.importsGraphics = NO;
    view.editable = NO;
    view.selectable = NO;
    view.automaticLinkDetectionEnabled = view.automaticDataDetectionEnabled = NO;
    view.continuousSpellCheckingEnabled = view.grammarCheckingEnabled = NO;
    view.verticallyResizable = YES;
    view.horizontallyResizable = NO;
    view.maxSize = NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    view.textContainer.containerSize = NSMakeSize(NSWidth(view.bounds),CGFLOAT_MAX);
    view.textContainer.widthTracksTextView = YES;
    view.autoresizingMask = NSViewWidthSizable;
    view.font = [NSFont systemFontOfSize:13];
    view.string = text;
    scroll.documentView = view;
    alert.accessoryView = scroll;
    [alert addButtonWithTitle:label(@"取消",@"Cancel")].keyEquivalent = @"\033";
    [alert addButtonWithTitle:label(@"复制文字",@"Copy Text")].keyEquivalent = @"";
    return alert;
}

// The menu, worker reply, and sheet use one identity. Weak references keep
// stale menus from retaining images or any prior text selection.
@interface RSPinScan : NSObject
@property(nonatomic,weak) RSPinPanel *pin;
@property(nonatomic,weak) RSPinCanvas *canvas;
@property(nonatomic,weak) NSImage *picture;
@property(nonatomic,weak) NSData *png;
@property(nonatomic,weak) RSPinReading *reading;
@property(nonatomic,weak) NSWindow *sheet;
@property(nonatomic) NSUInteger epoch, generation;
@property(nonatomic) RSPinOperation tool;
@property(nonatomic) BOOL started, presenting;
- (BOOL)canStart;
- (BOOL)current;
- (BOOL)begin;
- (void)cancel;
- (void)run:(NSMenuItem *)item;
@end

static void pinScanSwitch(RSPinPanel *current) {
    for (RSPinPanel *other in shelf().pins.copy)
        if (other != current) [other.scan cancel];
}

static void pinScanMenu(RSPinPanel *pin, NSMenu *menu) {
    if (!pin.png || !pin.picture) return;
    RSPinScan *scan = [RSPinScan new];
    scan.pin = pin;
    scan.picture = pin.picture;
    scan.png = pin.png;
    scan.canvas = (RSPinCanvas *)pin.contentView;
    scan.reading = scan.canvas.reading;
    scan.tool = scan.canvas.tool;
    scan.epoch = pin.contentEpoch;
    scan.generation = shelf().generation;
    NSArray *titles = @[label(@"识别二维码和条形码…",@"Scan QR Codes and Barcodes…"),
                        label(@"识别表格…",@"Recognize Table…")];
    for (NSUInteger i=0; i<titles.count; ++i) {
        NSMenuItem *item = menuAction(menu,titles[i],scan,@selector(run:));
        item.representedObject = scan;
        item.tag = i;
        item.enabled = scan.canStart;
        item.toolTip = label(@"在本机识别整张图片，核对后复制。",@"Read the entire image on device and review before copying.");
    }
}

@implementation RSPinScan
- (BOOL)matchesSource {
    RSPinPanel *pin = self.pin;
    RSPinCanvas *view = self.canvas;
    return pin && view && pin.contentView == view && pin.picture && pin.picture == self.picture &&
        pin.png.length && pin.png == self.png && !pin.text && !pin.input && !pin.finishingPin &&
        pin.visible && !pin.comparison && !pin.ignoresMouseEvents && !pin.redacting && !pin.privacy.current &&
        pin.contentEpoch == self.epoch && shelf().generation == self.generation &&
        [shelf().pins containsObject:pin] && !shelf().confirming && !shelf().recent.terminating &&
        !view.find && !view.textTracking && !view.readingRequest && !view.reading.reviewing &&
        view.tool == self.tool && view.reading == self.reading &&
        (view.tool == RSNone || (view.tool == RSReadText && view.reading));
}
- (BOOL)canStart {
    return !self.started && self.matchesSource && !self.pin.working && !self.pin.scan &&
        !self.pin.attachedSheet && !shelf().batchActive && shelf().pending < MaxPending;
}
- (BOOL)current {
    return self.pin.scan == self && self.pin.working && self.matchesSource &&
        (self.presenting || (self.pin.keyWindow && !self.pin.attachedSheet));
}
- (BOOL)begin {
    if (!self.canStart) return NO;
    RSPinPanel *pin = self.pin;
    [pin makeKeyWindow];
    if (!pin.keyWindow || !self.canStart) return NO;
    self.started = YES;
    pin.scan = self;
    pin.working = YES;
    ++pendingPinEdits;
    self.canvas.selectionMenuToken = nil;
    self.canvas.needsDisplay = YES;
    return YES;
}
- (void)finish {
    RSPinPanel *pin = self.pin;
    if (pin.scan != self) return;
    pin.scan = nil;
    pin.working = NO;
    --pendingPinEdits;
    pin.contentView.needsDisplay = YES;
    [shelf() refresh];
}
- (void)cancel {
    if (self.pin.scan != self) return;
    NSWindow *sheet = self.sheet;
    RSPinPanel *pin = self.pin;
    [self finish];
    if (sheet && sheet.sheetParent == pin) [pin endSheet:sheet returnCode:NSModalResponseCancel];
}
- (BOOL)copyCodes:(NSString *)text to:(NSPasteboard *)board {
    NSInteger expected = board.changeCount;
    return self.current && pinPublishText(board,expected,text);
}
- (void)review:(id)value table:(BOOL)table status:(int)status {
    if (!self.current) { [self finish]; return; }
    RSPinPanel *pin = self.pin;
    @try {
        self.presenting = YES; // resignation to our own sheet is expected
        if (!status && table && [value isKindOfClass:NSArray.class] &&
            rustshot_macos_pin_table_preview(pin,value,^BOOL{ return self.current; },^{ [self finish]; })) {
            self.sheet = pin.attachedSheet;
            return;
        }
        if (!status && !table && [value isKindOfClass:NSString.class] && [value length]) {
            NSAlert *alert = pinCodeReview(value);
            if (!self.current) { [self finish]; return; }
            [alert beginSheetModalForWindow:pin completionHandler:^(NSModalResponse response) {
                BOOL failed = NO;
                @try {
                    if (response == NSAlertSecondButtonReturn && self.current)
                        failed = ![self copyCodes:value to:NSPasteboard.generalPasteboard];
                } @catch (NSException *exception) { failed = YES; }
                [self finish];
                if (failed) [shelf() report:label(@"无法复制条码文字，请重试。",@"Could not copy code text. Try again.")];
            }];
            self.sheet = pin.attachedSheet;
            return;
        }
    } @catch (NSException *exception) {}
    BOOL report = self.current;
    [self finish];
    if (report) [shelf() report:pinScanError(table,status)];
}
- (void)run:(NSMenuItem *)item {
    if (item.representedObject != self || (item.tag != 0 && item.tag != 1) || ![self begin]) return;
    BOOL table = item.tag == 1;
    NSData *png = self.pin.png;
    ++shelf().pending;
    [shelf() refresh];
    dispatch_async(pinDecoder(), ^{
        @autoreleasepool {
            int status = 4;
            id value = nil;
            @try {
                NSMutableData *data = [NSMutableData data];
                status = (table ? rustshot_macos_recognize_table : rustshot_macos_pin_barcodes)
                    (png.bytes,png.length,(__bridge void *)data,pinScanCollect);
                if (!status) value = pinScanResult(table,data);
            } @catch (NSException *exception) { status = 4; }
            dispatch_async(dispatch_get_main_queue(), ^{
                --shelf().pending;
                [shelf() refresh];
                [self review:value table:table status:status];
            });
        }
    });
}
@end
