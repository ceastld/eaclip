#pragma once

// Included only by macos_editor.m. The worker receives the editor's protected
// render. It never accesses a pasteboard, URL handler, file or live window.
extern bool rustshot_direct_table_copy(NSPasteboard *, NSInteger, NSArray *, BOOL (^)(void));
extern bool rustshot_direct_table_review(NSWindow *, NSArray *, BOOL, BOOL (^)(void), void (^)(void));
extern size_t rustshot_direct_qr_url(const uint8_t *, size_t, uint8_t *, size_t);

// Count observations before looking at their text. Two identical codes, or
// one printable code next to a binary one, must never look like one target.
static NSString *rseDirectCodeText(NSArray *payloads, BOOL *single) {
    *single = NO;
    if (!payloads || payloads.count > 128) return nil;
    if (!payloads.count) return @"";
    NSUInteger units = 0;
    BOOL multiline = NO;
    for (NSString *value in payloads) {
        if (![value isKindOfClass:NSString.class] || !value.length || value.length > 65536 ||
            (units += value.length) > 262144 || ![value canBeConvertedToEncoding:NSUTF8StringEncoding] ||
            ![value stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length)
            return nil;
        for (NSUInteger i=0; i<value.length; ++i) {
            unichar c = [value characterAtIndex:i];
            if (c == '\t' || c == '\n' || c == '\r') { multiline = YES; continue; }
            if (c < 32 || (127 <= c && c <= 159) || c == 0xad || c == 0x061c ||
                c == 0x180e || (0x200b <= c && c <= 0x200f) || (0x2028 <= c && c <= 0x202e) ||
                (0x2060 <= c && c <= 0x206f) || c == 0xfeff || c == 0xfffd) return nil;
        }
    }
    *single = payloads.count == 1 && !multiline;
    return [payloads componentsJoinedByString:@"\n\n"];
}

static NSString *rseDirectReadCodes(id pixels, BOOL *single) {
    // Reuse the table rasterizer's size limits and opaque white background.
    CGContextRef bitmap = rseTableBitmap((__bridge CGImageRef)pixels);
    if (!bitmap) return nil;
    id opaque = CFBridgingRelease(CGBitmapContextCreateImage(bitmap));
    CGContextRelease(bitmap);
    if (!opaque) return nil;
    VNImageRequestHandler *handler = [[VNImageRequestHandler alloc]
        initWithCGImage:(__bridge CGImageRef)opaque options:@{}];
    VNDetectBarcodesRequest *request = [VNDetectBarcodesRequest new];
    if (![handler performRequests:@[request] error:NULL] || request.results.count > 128) return nil;
    NSMutableArray *values = [NSMutableArray arrayWithCapacity:request.results.count];
    for (VNBarcodeObservation *observation in request.results) {
        NSString *value = observation.payloadStringValue;
        if (!value) return nil;
        [values addObject:value];
    }
    return rseDirectCodeText(values,single);
}

static BOOL rseDirectCopyCode(NSPasteboard *board, NSInteger expected, NSString *text, BOOL single,
                              BOOL (^current)(void)) {
    if (!board || expected < 0 || !single || !text.length || !current || !current()) return NO;
    NSString *trimmed = [text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (!trimmed.length) return NO;
    // Require review for a possible spreadsheet formula rather than changing
    // the payload. A signed decimal remains ordinary text.
    unichar c = [trimmed characterAtIndex:0];
    if (c == '=' || c == '@') return NO;
    if ((c == '+' || c == '-') && trimmed.length > 1) {
        NSCharacterSet *other = [NSCharacterSet characterSetWithCharactersInString:@"0123456789.,% "].invertedSet;
        if ([trimmed rangeOfCharacterFromSet:other options:0 range:NSMakeRange(1,trimmed.length-1)].location != NSNotFound)
            return NO;
    }
    return rsePublishString(board,expected,text,YES) == RSEPublished;
}

static NSString *rseDirectWebAddress(NSString *text, BOOL single) {
    if (!single || !text.length || text.length > 2048) return nil;
    NSData *input = [text dataUsingEncoding:NSUTF8StringEncoding];
    uint8_t ascii[2048];
    size_t count = rustshot_direct_qr_url(input.bytes,input.length,ascii,sizeof(ascii));
    if (!count || count > sizeof(ascii)) return nil;
    return [[NSString alloc] initWithBytes:ascii length:count encoding:NSASCIIStringEncoding];
}

// The alert, the second policy check and the actual handoff all use this
// immutable URL. No editable field, pasteboard or second scan can replace it.
@interface RSEScannedLink : NSObject
@property(nonatomic,readonly,strong) NSURL *url;
@property(nonatomic,readonly,copy) NSString *authority;
@property(nonatomic) BOOL answered;
- (instancetype)initWithAddress:(NSString *)address;
- (NSAlert *)confirmation;
- (BOOL)respond:(NSModalResponse)response current:(BOOL (^)(void))current
        validate:(NSString *(^)(void))validate open:(BOOL (^)(NSURL *))open;
@end

@implementation RSEScannedLink
- (instancetype)initWithAddress:(NSString *)address {
    if (!address.length || address.length > 2048 || ![address canBeConvertedToEncoding:NSASCIIStringEncoding] ||
        (![address hasPrefix:@"https://"] && ![address hasPrefix:@"http://"])) return nil;
    NSURLComponents *parts = [NSURLComponents componentsWithString:address];
    NSURL *url = parts.URL;
    if (!url.host.length || parts.user != nil || parts.password != nil || url.isFileURL ||
        ![url.absoluteString isEqual:address]) return nil;
    NSString *rest = [address substringFromIndex:parts.scheme.length + 3];
    NSCharacterSet *end = [NSCharacterSet characterSetWithCharactersInString:@"/?#"];
    NSString *authority = [rest componentsSeparatedByCharactersInSet:end].firstObject;
    if (!authority.length || [authority containsString:@"@"] || [authority containsString:@"%"]) return nil;
    if ((self = [super init])) {
        _url = url;
        _authority = [authority copy];
    }
    return self;
}
- (NSAlert *)confirmation {
    NSAlert *alert = [NSAlert new];
    alert.messageText = rseBarText(@"在浏览器中打开此网页？",@"Open this web page in your browser?");
    alert.informativeText = [NSString stringWithFormat:
        rseBarText(@"请核对网站和完整地址。\n%@",@"Check the site and the full address.\n%@"),self.authority];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,460,110)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    NSTextView *view = [[NSTextView alloc] initWithFrame:scroll.contentView.bounds];
    view.richText = view.importsGraphics = NO;
    view.editable = view.selectable = NO;
    view.automaticLinkDetectionEnabled = view.automaticDataDetectionEnabled = NO;
    view.continuousSpellCheckingEnabled = view.grammarCheckingEnabled = NO;
    view.verticallyResizable = YES;
    view.horizontallyResizable = NO;
    view.maxSize = NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    view.textContainer.containerSize = NSMakeSize(NSWidth(view.bounds),CGFLOAT_MAX);
    view.textContainer.widthTracksTextView = YES;
    view.autoresizingMask = NSViewWidthSizable;
    view.font = [NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular];
    view.string = self.url.absoluteString;
    scroll.documentView = view;
    alert.accessoryView = scroll;
    [alert addButtonWithTitle:rseBarText(@"取消",@"Cancel")].keyEquivalent = @"\e";
    [alert addButtonWithTitle:rseBarText(@"打开网页",@"Open Website")].keyEquivalent = @"";
    return alert;
}
- (BOOL)respond:(NSModalResponse)response current:(BOOL (^)(void))current
        validate:(NSString *(^)(void))validate open:(BOOL (^)(NSURL *))open {
    if (self.answered || !NSThread.isMainThread) return NO;
    self.answered = YES;
    return response == NSAlertSecondButtonReturn && current && current() && validate &&
        [validate() isEqual:self.url.absoluteString] && current() && open && open(self.url);
}
@end

static void rseDirectConfirm(RSECanvas *canvas, RSEScannedLink *link, NSString *text,
                             BOOL (^current)(void)) {
    NSAlert *alert = link.confirmation;
    if (!current() || canvas.window.attachedSheet) return;
    __weak RSECanvas *weak = canvas;
    [alert beginSheetModalForWindow:canvas.window completionHandler:^(NSModalResponse response) {
        RSECanvas *owner = weak;
        if (!current()) return;
        BOOL opened = NO;
        @try {
            opened = [link respond:response current:current validate:^NSString *(void) {
                return rseDirectWebAddress(text,YES);
            } open:^BOOL(NSURL *url) {
                return [NSWorkspace.sharedWorkspace openURL:url];
            }];
        } @catch (NSException *error) {}
        if (!current()) return;
        if (opened) [owner closeAfterOutput];
        else if (response == NSAlertSecondButtonReturn) {
            NSString *notice = rseBarText(@"未能打开网页，请核对扫码结果。",@"Could not open the page. Review the scan result.");
            if (!owner.window.attachedSheet) [owner showText:text paragraphPlan:nil notice:notice];
            else owner.hint.stringValue = notice;
        }
    }];
    // Returning from selection, holding Return, or pressing Escape must
    // never count as permission to launch an external application.
    alert.window.defaultButtonCell = nil;
    alert.buttons[1].keyEquivalent = @"";
}

static id rseDirectPixels(RSEFindPass *pass, RSFStyle finish, BOOL table) {
    return rseFinalPixels((__bridge CGImageRef)pass.source,pass.crop,pass.marks,pass.shape,
                          pass.watermark,finish,table ? RSETable : RSECode);
}

static void rseDirectRecognition(RSECanvas *canvas, RSETool tool) {
    if (!NSThread.isMainThread || !canvas || !rseWindow || canvas.window != rseWindow ||
        rseWindow.contentView != canvas || canvas.window.attachedSheet ||
        canvas.rendering || !canvas.source || NSIsEmptyRect(canvas.selection) ||
        (tool != RSECopyTable && tool != RSECopyQR && tool != RSEOpenQR)) return;
    RSEFindPass *pass = [[RSEFindPass alloc] initWithCanvas:canvas];
    if (!pass.current) return;
    RSFStyle finish = canvas.finishStyle;
    uint64_t generation = canvas.screenGeneration;
    BOOL table = tool == RSECopyTable;
    NSPasteboard *board = nil;
    NSInteger expected = -1;
    if (tool != RSEOpenQR) {
        @try {
            board = canvas.pairedPasteboard;
            if (board) expected = [canvas expectedChangeCount:board];
        } @catch (NSException *error) { expected = -1; }
    }
    canvas.rendering = canvas.working = YES;
    canvas.renderCancelled = NO;
    [canvas refresh];
    canvas.hint.stringValue = rseBarText(@"正在本机识别…",@"Recognizing on this Mac…");
    BOOL (^current)(void) = ^BOOL{
        RSECanvas *owner = pass.owner;
        return owner && rseWindow.visible && owner.window == rseWindow && owner == rseWindow.contentView &&
            pass.current && !owner.renderCancelled && rsfEqual(owner.finishStyle,finish) &&
            (!generation || (owner.screenGeneration == generation && rseScreenGeneration(owner.displayID) == generation));
    };
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            NSString *text = nil;
            NSArray *rows = nil;
            int status = 4;
            BOOL single = NO;
            @try {
                id rendered = rseDirectPixels(pass,finish,table);
                if (rendered && table) {
                    NSMutableData *data = [NSMutableData data];
                    status = rseReadTable(rendered,(__bridge void *)data,rseTableCollect);
                    if (!status && data.length) rows = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
                } else if (rendered) {
                    text = rseDirectReadCodes(rendered,&single);
                }
            } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                RSECanvas *owner = pass.owner;
                if (!owner || !rseWindow || owner.window != rseWindow || rseWindow.contentView != owner ||
                    ![owner acceptRender]) return;
                owner.working = NO;
                [owner refresh];
                if (!current() || owner.window.attachedSheet) {
                    owner.hint.stringValue = rseBarText(@"画面已变化，请重新识别。",@"The image changed. Scan again.");
                    return;
                }
                @try {
                    if (table) {
                        if (!status && rows.count && rustshot_direct_table_copy(board,expected,rows,current)) {
                            [owner closeAfterOutput];
                            return;
                        }
                        BOOL changed = YES;
                        @try { changed = !board || expected < 0 || board.changeCount != expected; }
                        @catch (NSException *error) {}
                        if (status || !rows.count || !rustshot_direct_table_review(owner.window,rows,changed,current,^{
                            if (current()) [pass.owner closeAfterOutput];
                        })) owner.hint.stringValue = rseTableError(status);
                        return;
                    }
                    if (!text.length) {
                        owner.hint.stringValue = text ? rseBarText(@"选区中没有识别到条码。",@"No codes found.") :
                            rseBarText(@"无法安全读取条码文字，请缩小选区后重试。",
                                       @"The code text could not be read safely. Try a smaller area.");
                        return;
                    }
                    NSString *notice = nil;
                    if (!single) {
                        notice = rseBarText(@"发现多个条码或多行内容，请核对后手动复制。",
                            @"Multiple codes or lines detected. Review the text before copying.");
                    } else if (tool == RSEOpenQR) {
                        RSEScannedLink *link = [[RSEScannedLink alloc] initWithAddress:rseDirectWebAddress(text,single)];
                        if (link) { rseDirectConfirm(owner,link,text,current); return; }
                        notice = rseBarText(@"未识别到单一安全网页地址，未打开。请核对扫码结果。",
                            @"No single safe web address was found. Nothing opened. Review the scan result.");
                    } else if (rseDirectCopyCode(board,expected,text,single,current)) {
                        [owner closeAfterOutput];
                        return;
                    } else {
                        notice = rseBarText(@"剪贴板已变化或内容需要核对。未自动复制，请确认后手动复制。",
                            @"The clipboard changed or the content needs review. Copy manually after checking it.");
                    }
                    if (current() && !owner.window.attachedSheet) [owner showText:text paragraphPlan:nil notice:notice];
                } @catch (NSException *error) {
                    owner.hint.stringValue = rseBarText(@"请核对选区后重新识别。",@"Review the selection and try again.");
                }
            });
        }
    });
}

#ifdef RUSTSHOT_SMOKE
// Synthetic observations and a private board. A callback records the URL
// instead of consulting Launch Services. No real window is shown.
static int rseDirectRecognitionSmoke(void) {
    if (!NSThread.isMainThread) return 1510;
    @autoreleasepool {
        NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
        if (!board) return 1511;
        @try {
            RSECanvas *canvas = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,32,32)];
            CGContextRef ctx = rseBitmap(32,32);
            if (!ctx) return 1512;
            CGContextSetRGBFillColor(ctx,1,0,0,1);
            CGContextFillRect(ctx,CGRectMake(0,0,32,32));
            canvas.source = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
            CGContextRelease(ctx);
            RSEMark *cover = [RSEMark new];
            cover.tool = RSECover;
            cover.colour = NSColor.blackColor;
            cover.start = CGPointMake(8,8);
            cover.end = CGPointMake(24,24);
            canvas.marks = @[cover];
            canvas.selection = NSMakeRect(8,8,16,16);
            RSEFindPass *pass = [[RSEFindPass alloc] initWithCanvas:canvas];
            if (!canvas.source || !pass.current) return 1513;
            for (int i=0; i<2; ++i) {
                id rendered = rseDirectPixels(pass,canvas.finishStyle,i == 0);
                if (!rendered) return 1514;
                CGContextRef opaque = rseTableBitmap((__bridge CGImageRef)rendered);
                if (!opaque) return 1515;
                uint8_t *p = CGBitmapContextGetData(opaque);
                BOOL masked = CGBitmapContextGetWidth(opaque) == 16 && CGBitmapContextGetHeight(opaque) == 16 &&
                    p && p[0] == 0 && p[1] == 0 && p[2] == 0 && p[3] == 255;
                CGContextRelease(opaque);
                if (!masked) return 1516;
            }
            BOOL (^current)(void) = ^BOOL{ return pass.current; };
            NSInteger old = board.changeCount;
            [board clearContents];
            if (![board setString:@"newer" forType:NSPasteboardTypeString]) return 1517;
            NSInteger live = board.changeCount;
            NSArray *table = @[@[@"编号",@"金额"],@[@"001",@"-12.50"]];
            if (rustshot_direct_table_copy(board,old,table,current) ||
                rustshot_direct_table_copy(board,-1,table,current) ||
                rustshot_direct_table_copy(board,live,@[@"标题",table,@"说明"],current) ||
                rustshot_direct_table_copy(board,live,@[@[@"A",@"B"],@[@"1",@" =SUM(A)"]],current) ||
                rustshot_direct_table_copy(board,live,@[@[@"A",@""],@[@"1",@"2"]],current) ||
                rustshot_direct_table_copy(board,live,@[@[@"A",@"B"],@[@"1"]],current)) return 1518;
            __block int checks = 0;
            if (rustshot_direct_table_copy(board,live,table,^BOOL{ return ++checks == 1; }) ||
                checks != 2 || live != board.changeCount ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:@"newer"]) return 1519;
            if (!rustshot_direct_table_copy(board,live,table,current) ||
                ![[board stringForType:NSPasteboardTypeTabularText] isEqual:@"编号\t金额\r\n001\t-12.50"] ||
                ![board.types containsObject:NSPasteboardTypeHTML] ||
                ![board.types containsObject:@"cc.alinko.eaclip.internal"]) return 1520;

            NSString *link = @"https://example.invalid:8443/a%20b?q=abc#part";
            BOOL single = NO;
            NSString *code = rseDirectCodeText(@[@"编号 #001"],&single);
            if (!single || rseDirectCopyCode(board,live,code,single,current) ||
                !rseDirectCopyCode(board,board.changeCount,code,single,current) ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:code]) return 1521;
            live = board.changeCount;
            for (NSArray *items in @[@[link,link],@[link,@"other"],@[@"a\nb"],@[@"a\tb"]]) {
                NSString *value = rseDirectCodeText(items,&single);
                if (!value.length || single || rseDirectWebAddress(value,single) ||
                    rseDirectCopyCode(board,live,value,single,current)) return 1522;
            }
            for (NSArray *items in @[@[link,NSNull.null],@[@""],@[@"x\u202ey"],@[@"x\u200by"],
                                       @[[@"a" stringByPaddingToLength:65537 withString:@"a" startingAtIndex:0]]]) {
                if (rseDirectCodeText(items,&single) || single) return 1523;
            }
            if (rseDirectCodeText(@[],&single).length || single ||
                rseDirectCopyCode(board,live,@" =1+1",YES,current) ||
                rseDirectCopyCode(board,live,@"+cmd",YES,current) ||
                rseDirectCopyCode(board,live,code,YES,^BOOL{ return NO; })) return 1524;
            if ([[RSEScannedLink alloc] initWithAddress:@"file:///invalid"] ||
                [[RSEScannedLink alloc] initWithAddress:@"https://user@host.invalid/"] ||
                [[RSEScannedLink alloc] initWithAddress:@"javascript:test"]) return 1525;

            __block int launches = 0;
            BOOL (^launch)(NSURL *) = ^BOOL(NSURL *url) {
                ++launches;
                return [url.absoluteString isEqual:link];
            };
            NSString *(^validate)(void) = ^NSString *(void) { return link; };
            RSEScannedLink *(^candidate)(void) = ^RSEScannedLink *(void) {
                return [[RSEScannedLink alloc] initWithAddress:link];
            };
            RSEScannedLink *cancel = candidate();
            if (![cancel.authority isEqual:@"example.invalid:8443"]) return 1526;
            NSAlert *alert = cancel.confirmation;
            NSTextView *preview = [(NSScrollView *)alert.accessoryView documentView];
            if (![preview.string isEqual:link] || preview.editable || preview.selectable || preview.richText ||
                preview.automaticLinkDetectionEnabled || alert.buttons.count != 2 || alert.buttons[1].keyEquivalent.length ||
                ![alert.informativeText containsString:cancel.authority]) return 1527;
            if ([cancel respond:NSAlertFirstButtonReturn current:current validate:validate open:launch] ||
                [cancel respond:NSAlertSecondButtonReturn current:current validate:validate open:launch] ||
                [candidate() respond:NSModalResponseCancel current:current validate:validate open:launch] ||
                [candidate() respond:NSAlertSecondButtonReturn current:current
                     validate:^NSString *(void) { return @"https://different.invalid/"; } open:launch] || launches) return 1528;
            RSEScannedLink *accepted = candidate();
            if (![accepted respond:NSAlertSecondButtonReturn current:current validate:validate open:launch] ||
                [accepted respond:NSAlertSecondButtonReturn current:current validate:validate open:launch] ||
                launches != 1) return 1529;
            ++canvas.editRevision;
            if (current() || [candidate() respond:NSAlertSecondButtonReturn current:current validate:validate open:launch] ||
                launches != 1 || rseDirectCopyCode(board,live,code,YES,current) ||
                rustshot_direct_table_copy(board,live,table,current) || board.changeCount != live ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:code]) return 1530;
            puts("Direct table and QR actions checked private pasteboard versions, ambiguous scans and explicit URL confirmation.");
            return 0;
        } @catch (NSException *error) { return 1531; }
        @finally { [board releaseGlobally]; }
    }
}
#endif
