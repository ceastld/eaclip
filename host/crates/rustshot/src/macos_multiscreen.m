// One frozen borderless window per display. AppKit keeps mouse tracking in
// the original view during a drag; all views share one global selection.
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import "macos_display_filter.h"
#import "macos_language.h"
#include <math.h>
#include <stdio.h>
#include <stdbool.h>

enum { RSMMaxScreens = 16 };
typedef struct { CGRect points; uint32_t width, height; } RSMDisplay;
typedef struct { CGRect source, destination; } RSMTile;
typedef struct { uint32_t width, height, pieces; double scale; } RSMCanvas;
extern int rustshot_multiscreen_plan(const RSMDisplay *, size_t, CGRect, RSMTile *, RSMCanvas *);
typedef void (^RSMReply)(id,NSString *);
extern NSData *rustshot_favorite_encode(id);

static NSString *rsmText(NSString *zh, NSString *en) {
    return rsUIIsChinese() ? zh : en;
}

static uint32_t rsmID(NSScreen *screen) {
    return [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
}

static id rsmComposite(NSArray *images, const RSMTile *tiles, RSMCanvas canvas) {
    if (!canvas.width || !canvas.height || !canvas.pieces || images.count > RSMMaxScreens) return nil;
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c = CGBitmapContextCreate(NULL,canvas.width,canvas.height,8,(size_t)canvas.width*4,rgb,
        kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(rgb);
    if (!c) return nil;
    CGContextClearRect(c,CGRectMake(0,0,canvas.width,canvas.height));
    CGContextSetShouldAntialias(c,false);
    uint32_t drawn = 0;
    for (NSUInteger i=0; i<images.count; ++i) {
        RSMTile tile = tiles[i];
        if (CGRectIsEmpty(tile.destination)) continue;
        CGImageRef frame = (__bridge CGImageRef)images[i];
        if (!frame || CGRectIsEmpty(tile.source) ||
            !CGRectContainsRect(CGRectMake(0,0,CGImageGetWidth(frame),CGImageGetHeight(frame)),tile.source))
            break;
        CGImageRef piece = CGImageCreateWithImageInRect(frame,tile.source);
        if (!piece) break;
        CGContextSetInterpolationQuality(c,CGSizeEqualToSize(tile.source.size,tile.destination.size)
            ? kCGInterpolationNone : kCGInterpolationHigh);
        CGContextDrawImage(c,tile.destination,piece);
        CGImageRelease(piece);
        ++drawn;
    }
    CGImageRef result = drawn == canvas.pieces ? CGBitmapContextCreateImage(c) : NULL;
    CGContextRelease(c);
    return CFBridgingRelease(result);
}

static id rsmRender(NSArray *images, const RSMTile *tiles, RSMCanvas canvas, BOOL favorite) {
    @try {
        id image = rsmComposite(images,tiles,canvas);
        return image && favorite ? rustshot_favorite_encode(image) : image;
    } @catch (NSException *exception) { return nil; }
}

@interface RSMPanel : NSPanel
@end
@implementation RSMPanel
- (BOOL)canBecomeKeyWindow { return YES; }
@end

@interface RSMScreen : NSObject
@property(nonatomic) uint32_t number;
@property(nonatomic) NSRect frame;
@property(nonatomic) uint32_t width, height;
@property(nonatomic,strong) id pixels;
@end
@implementation RSMScreen
@end

@interface RSMSession : NSObject
@property(nonatomic,strong) NSArray<RSMScreen *> *screens;
@property(nonatomic,strong) NSMutableArray<RSMPanel *> *panels;
@property(nonatomic,copy) RSMReply reply;
@property(nonatomic) NSPoint anchor, pointer;
@property(nonatomic) NSRect selection;
@property(nonatomic) BOOL dragging, rendering, ready, favorite;
@property(nonatomic,copy) NSString *message;
@property(nonatomic) NSInteger remaining;
- (void)closeWithImage:(id)image error:(NSString *)error;
- (void)refresh;
- (void)captureSelection;
- (void)selectDesktop;
@end

static RSMSession *rsmCurrent;

bool rustshot_multiscreen_idle(void) { return NSThread.isMainThread && !rsmCurrent; }

@interface RSMView : NSView
@property(nonatomic,weak) RSMSession *session;
@property(nonatomic,strong) NSImage *snapshot;
@property(nonatomic) NSRect desktop;
@end

@implementation RSMView
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (void)resetCursorRects { [self addCursorRect:self.bounds cursor:NSCursor.crosshairCursor]; }
- (void)drawRect:(NSRect)dirty {
    [self.snapshot drawInRect:self.bounds fromRect:NSZeroRect operation:NSCompositingOperationCopy
        fraction:1 respectFlipped:NO hints:nil];
    RSMSession *session = self.session;
    if (!session) return;
    NSRect selected = NSOffsetRect(session.selection,-NSMinX(self.desktop),-NSMinY(self.desktop));
    NSRect part = NSIntersectionRect(self.bounds,selected);
    NSBezierPath *shade = [NSBezierPath bezierPathWithRect:self.bounds];
    shade.windingRule = NSWindingRuleEvenOdd;
    if (!NSIsEmptyRect(part)) [shade appendBezierPathWithRect:part];
    [[NSColor colorWithWhite:0 alpha:.4] setFill];
    [shade fill];
    if (!NSIsEmptyRect(part)) {
        [NSColor.systemTealColor setStroke];
        NSBezierPath *line = [NSBezierPath bezierPathWithRect:selected];
        line.lineWidth = 2;
        [line stroke];
    }
    NSDictionary *style = @{ NSForegroundColorAttributeName:NSColor.whiteColor,
        NSFontAttributeName:[NSFont systemFontOfSize:14 weight:NSFontWeightMedium] };
    NSString *text = session.message ?: (session.favorite ?
        rsmText(@"拖选区域，松开收藏    ⌘A 全屏    Esc 取消",
                @"Drag and release to save to Favorites    ⌘A Full screen    Esc Cancel") :
        rsmText(@"跨屏拖选，松开标注    ⌘A 全部屏幕    Esc 取消",
                @"Drag across screens to annotate    ⌘A All screens    Esc Cancel"));
    NSSize size = [text sizeWithAttributes:style];
    CGFloat y = NSHeight(self.bounds)-89;
    if (NSMouseInRect(session.pointer,self.desktop,NO) && session.pointer.y-NSMinY(self.desktop) > y-30) y = 44;
    NSRect pill = NSMakeRect(round((NSWidth(self.bounds)-size.width)/2)-15,y,size.width+30,size.height+18);
    [[NSColor colorWithWhite:.07 alpha:.92] setFill];
    [[NSBezierPath bezierPathWithRoundedRect:pill xRadius:12 yRadius:12] fill];
    [text drawAtPoint:NSMakePoint(NSMinX(pill)+15,NSMinY(pill)+9) withAttributes:style];
}
- (void)mouseDown:(NSEvent *)event {
    RSMSession *session = self.session;
    if (!session || session.rendering) return;
    session.dragging = YES;
    session.anchor = [event.window convertPointToScreen:event.locationInWindow];
    session.pointer = session.anchor;
    session.selection = NSZeroRect;
    if (event.clickCount == 2 && !session.favorite) {
        session.dragging = NO;
        session.selection = self.desktop;
        [session captureSelection];
    } else [session refresh];
}
- (void)mouseDragged:(NSEvent *)event {
    RSMSession *session = self.session;
    if (!session.dragging || session.rendering) return;
    NSPoint end = [event.window convertPointToScreen:event.locationInWindow];
    session.pointer = end;
    session.selection = CGRectStandardize(CGRectMake(session.anchor.x,session.anchor.y,
        end.x-session.anchor.x,end.y-session.anchor.y));
    [session refresh];
}
- (void)mouseUp:(NSEvent *)event {
    RSMSession *session = self.session;
    if (!session.dragging || session.rendering) return;
    [self mouseDragged:event];
    session.dragging = NO;
    [session captureSelection];
}
- (void)rightMouseDown:(NSEvent *)event { [self.session closeWithImage:nil error:nil]; }
- (void)cancelOperation:(id)sender { [self.session closeWithImage:nil error:nil]; }
- (void)keyDown:(NSEvent *)event {
    if (event.keyCode == 53) [self cancelOperation:nil];
    else if (event.keyCode == 36 || event.keyCode == 76) [self.session captureSelection];
    else [super keyDown:event];
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if (event.modifierFlags & NSEventModifierFlagCommand) {
        NSString *key = event.charactersIgnoringModifiers.lowercaseString;
        if ([key isEqualToString:@"a"]) { [self.session selectDesktop]; return YES; }
        if ([key isEqualToString:@"w"]) { [self cancelOperation:nil]; return YES; }
    }
    return [super performKeyEquivalent:event];
}
@end

@implementation RSMSession
- (void)closeWithImage:(id)image error:(NSString *)error {
    if (self != rsmCurrent) return;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    RSMReply reply = self.reply;
    self.reply = nil;
    for (RSMPanel *panel in self.panels) {
        ((RSMView *)panel.contentView).session = nil;
        [panel close];
    }
    self.panels = nil;
    self.screens = nil;
    rsmCurrent = nil;
    if (reply) reply(image,error);
}
- (void)changed:(NSNotification *)notification {
    [self closeWithImage:nil error:@"显示器布局已变化，请重新截图。"];
}
- (void)deactivated:(NSNotification *)notification {
    if (self.ready && !self.rendering) [self closeWithImage:nil error:nil];
}
- (int)layoutTiles:(RSMTile *)tiles canvas:(RSMCanvas *)canvas {
    RSMDisplay screens[RSMMaxScreens] = {0};
    if (self.screens.count > RSMMaxScreens) return 3;
    for (NSUInteger i=0; i<self.screens.count; ++i) {
        RSMScreen *screen = self.screens[i];
        screens[i] = (RSMDisplay){screen.frame,screen.width,screen.height};
    }
    NSRect selection = self.selection;
    if (self.favorite) {
        if (self.screens.count != 1) return 3;
        selection = NSIntersectionRect(selection,self.screens.firstObject.frame);
    }
    int status = rustshot_multiscreen_plan(screens,self.screens.count,selection,tiles,canvas);
    if (!status && self.favorite && (uint64_t)canvas->width * canvas->height > 32000000) return 2;
    return status;
}
- (void)refresh {
    if (!self.ready) return;
    RSMCanvas canvas = {0};
    RSMTile tiles[RSMMaxScreens] = {0};
    int status = [self layoutTiles:tiles canvas:&canvas];
    if (self.rendering) self.message = rsmText(@"正在合成选区…",@"Rendering selection…");
    else if (status == 1) self.message = nil;
    else if (status == 2 && self.favorite) self.message = rsmText(@"收藏选区过大，请缩小到 3200 万像素以内。",
                                                @"Select up to 32 megapixels for Favorites.");
    else if (status == 2) self.message = rsmText(@"选区过大，请缩小到 4000 万像素以内。",
                                                @"Select an area up to 40 megapixels.");
    else if (status) self.message = rsmText(@"无法匹配显示器坐标，请检查显示设置。",
                                             @"Check the display layout and try again.");
    else if (self.favorite) {
        NSString *action = self.dragging ? rsmText(@"松开收藏",@"Release to save to Favorites")
                                         : rsmText(@"回车收藏",@"Return to save to Favorites");
        self.message = [NSString stringWithFormat:@"%@ × %@ px    %@    %@",
                        @(canvas.width),@(canvas.height),action,rsmText(@"Esc 取消",@"Esc Cancel")];
    } else {
        NSString *action = self.dragging ? rsmText(@"松开标注",@"Release to annotate")
                                         : rsmText(@"回车标注",@"Return to annotate");
        self.message = [NSString stringWithFormat:rsmText(@"%u × %u px    %u 块屏幕    %@    Esc 取消",
                         @"%u × %u px    %u display(s)    %@    Esc Cancel"),
                         canvas.width,canvas.height,canvas.pieces,action];
    }
    for (NSPanel *panel in self.panels) panel.contentView.needsDisplay = YES;
}
- (void)selectDesktop {
    if (!self.ready || self.rendering) return;
    self.dragging = NO;
    CGRect all = CGRectNull;
    for (RSMScreen *screen in self.screens) all = CGRectUnion(all,screen.frame);
    self.selection = all;
    [self refresh];
}
- (void)captureSelection {
    if (!self.ready || self.rendering || self != rsmCurrent) return;
    RSMCanvas canvas = {0};
    NSMutableData *data = [NSMutableData dataWithLength:sizeof(RSMTile)*self.screens.count];
    if ([self layoutTiles:data.mutableBytes canvas:&canvas]) { [self refresh]; return; }
    NSMutableArray *images = [NSMutableArray array];
    for (RSMScreen *screen in self.screens) [images addObject:screen.pixels];
    BOOL favorite = self.favorite;
    self.rendering = YES;
    [self refresh];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            id image = rsmRender(images,data.bytes,canvas,favorite);
            dispatch_async(dispatch_get_main_queue(), ^{
                [self closeWithImage:image error:image ? nil : @"无法合成截图，请缩小选区。"];
            });
        }
    });
}

- (void)present {
    self.panels = [NSMutableArray array];
    self.pointer = NSEvent.mouseLocation;
    RSMPanel *key = nil;
    for (RSMScreen *screen in self.screens) {
        RSMPanel *panel = [[RSMPanel alloc] initWithContentRect:screen.frame styleMask:NSWindowStyleMaskBorderless
            backing:NSBackingStoreBuffered defer:NO];
        panel.releasedWhenClosed = NO;
        panel.hidesOnDeactivate = NO;
        panel.opaque = YES;
        panel.hasShadow = NO;
        panel.level = NSMainMenuWindowLevel + 1;
        panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                                   NSWindowCollectionBehaviorFullScreenAuxiliary;
        [panel setFrame:screen.frame display:NO];
        RSMView *view = [[RSMView alloc] initWithFrame:panel.contentView.bounds];
        view.session = self;
        view.desktop = screen.frame;
        view.snapshot = [[NSImage alloc] initWithCGImage:(__bridge CGImageRef)screen.pixels
                                                   size:screen.frame.size];
        panel.contentView = view;
        [panel makeFirstResponder:view];
        [self.panels addObject:panel];
        if (NSMouseInRect(self.pointer,screen.frame,NO)) key = panel;
    }
    [NSApp activateIgnoringOtherApps:YES];
    for (NSPanel *panel in self.panels) [panel orderFront:nil];
    [(key ?: self.panels.firstObject) makeKeyAndOrderFront:nil];
    self.ready = YES;
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(deactivated:)
        name:NSApplicationDidResignActiveNotification object:nil];
    [self refresh];
}
- (void)capture:(SCShareableContent *)content {
    NSMutableArray<SCContentFilter *> *filters = [NSMutableArray array];
    uint64_t total = 0;
    for (RSMScreen *screen in self.screens) {
        SCContentFilter *filter = nil;
        for (SCDisplay *display in content.displays) {
            if (display.displayID != screen.number) continue;
            filter = rustshotDisplayFilter(content,display);
            break;
        }
        CGSize points = filter.contentRect.size;
        double scale = filter.pointPixelScale;
        if (!filter || !isfinite(scale) || scale <= 0 ||
            fabs(points.width-screen.frame.size.width) > 1 ||
            fabs(points.height-screen.frame.size.height) > 1) {
            [self closeWithImage:nil error:@"无法匹配显示器，请检查屏幕录制权限和显示设置。"];
            return;
        }
        double w = round(points.width*scale), h = round(points.height*scale);
        if (!(w >= 1 && h >= 1 && w <= 32768 && h <= 32768) ||
            (total += (uint64_t)w*(uint64_t)h) > 80000000) {
            [self closeWithImage:nil error:@"所有屏幕总分辨率过高，请使用单屏截图。"];
            return;
        }
        screen.width = (uint32_t)w;
        screen.height = (uint32_t)h;
        [filters addObject:filter];
    }
    self.remaining = filters.count;
    for (NSUInteger i=0; i<filters.count; ++i) {
        RSMScreen *screen = self.screens[i];
        SCStreamConfiguration *config = [SCStreamConfiguration new];
        config.width = screen.width;
        config.height = screen.height;
        config.showsCursor = NO;
        [SCScreenshotManager captureImageWithFilter:filters[i] configuration:config
            completionHandler:^(CGImageRef image, NSError *error) {
                id frame = image && !error && CGImageGetWidth(image)==screen.width &&
                    CGImageGetHeight(image)==screen.height ? CFBridgingRelease(CGImageRetain(image)) : nil;
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (self != rsmCurrent || self.ready) return;
                    if (!frame) {
                        [self closeWithImage:nil error:@"未能截取所有屏幕，请确认屏幕录制权限后重试。"];
                        return;
                    }
                    screen.pixels = frame;
                    if (--self.remaining == 0) {
                        @try { [self present]; }
                        @catch (NSException *e) { [self closeWithImage:nil error:@"无法显示跨屏选区。"]; }
                    }
                });
            }];
    }
}
@end

// Zero is reserved for the explicit multi-display annotation command. A
// favorite only freezes the display under the pointer at invocation.
void rustshot_start_selection(uint32_t display, RSMReply reply) {
    if (rsmCurrent || !NSThread.isMainThread) { reply(nil,@"请先结束当前截图。"); return; }
    RSMSession *session = [RSMSession new];
    session.favorite = display != 0;
    session.reply = reply;
    rsmCurrent = session;
    @try {
        if (!CGPreflightScreenCaptureAccess()) {
            [session closeWithImage:nil error:@"请在系统设置中允许 EaClip 录制屏幕。"];
            return;
        }
        [NSNotificationCenter.defaultCenter addObserver:session selector:@selector(changed:)
            name:NSApplicationDidChangeScreenParametersNotification object:nil];
        NSMutableArray *screens = [NSMutableArray array];
        for (NSScreen *native in NSScreen.screens) {
            uint32_t number = rsmID(native);
        if (display && number != display) continue;
            if (!number || CGDisplayMirrorsDisplay(number) != kCGNullDirectDisplay) continue;
            RSMScreen *screen = [RSMScreen new];
            screen.number = number;
            screen.frame = native.frame;
            [screens addObject:screen];
        }
        if (!screens.count || screens.count > RSMMaxScreens) {
            [session closeWithImage:nil error:@"没有可用屏幕或屏幕多于 16 块。"];
            return;
        }
        session.screens = screens;
        __weak RSMSession *pending = session;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,15*NSEC_PER_SEC),dispatch_get_main_queue(), ^{
            RSMSession *active = pending;
            if (active && active == rsmCurrent && !active.ready)
                [active closeWithImage:nil error:@"跨屏截图超时，请重试。"];
        });
        [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:NO
            completionHandler:^(SCShareableContent *content,NSError *error) {
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (session != rsmCurrent) return;
                    @try { [session capture:error ? nil : content]; }
                    @catch (NSException *e) { [session closeWithImage:nil error:@"无法启动跨屏截图。"]; }
                });
            }];
    } @catch (NSException *e) { [session closeWithImage:nil error:@"跨屏截图不可用。"]; }
}

#ifdef RUSTSHOT_SMOKE
static id rsmTestFrame(size_t w, size_t h, BOOL left) {
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c = CGBitmapContextCreate(NULL,w,h,8,w*4,rgb,
        kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(rgb);
    if (!c) return nil;
    CGContextSetRGBFillColor(c,left, !left, 0, 1);
    CGContextFillRect(c,CGRectMake(0,0,w,h));
    if (!left) {
        CGContextSetRGBFillColor(c,0,0,1,1);
        CGContextFillRect(c,CGRectMake(0,0,w,1));
    }
    id frame = CFBridgingRelease(CGBitmapContextCreateImage(c));
    CGContextRelease(c);
    return frame;
}

static int rsmCheckFavoritePixels(NSData *png) {
    if (![png isKindOfClass:NSData.class] || !png.length) return 4;
    CGImageSourceRef reader = CGImageSourceCreateWithData((__bridge CFDataRef)png,NULL);
    if (!reader) return 5;
    CGImageRef image = CGImageSourceCreateImageAtIndex(reader,0,NULL);
    CFRelease(reader);
    if (!image) return 6;
    if (CGImageGetWidth(image) != 2 || CGImageGetHeight(image) != 1) {
        CGImageRelease(image);
        return 7;
    }
    uint8_t row[8] = {0};
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef context = CGBitmapContextCreate(row,2,1,8,sizeof(row),rgb,
        kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(rgb);
    if (context) {
        CGContextDrawImage(context,CGRectMake(0,0,2,1),image);
        CGContextRelease(context);
    }
    CGImageRelease(image);
    if (!context) return 8;
    for (int offset=0; offset<8; offset+=4) {
        const uint8_t *pixel = &row[offset];
        if (pixel[0] > 5 || pixel[1] > 5 || pixel[2] < 250 || pixel[3] != 255) {
            fprintf(stderr,"Favorite crop pixel %d: %u %u %u %u\n",offset/4,
                    pixel[0],pixel[1],pixel[2],pixel[3]);
            return 9;
        }
    }
    return 0;
}

static int rsmFavoriteCheck(void) {
    if (rsmCurrent || !NSThread.isMainThread) return 1;
    RSMScreen *screen = [RSMScreen new];
    screen.width = 4;
    screen.height = 4;
    screen.frame = NSMakeRect(-4,0,4,4);
    screen.pixels = rsmTestFrame(4,4,NO);
    if (!screen.pixels) return 2;
    RSMSession *session = [RSMSession new];
    session.favorite = YES;
    session.screens = @[screen];
    // Drag past the right edge. Only two pixels of the blue bottom row
    // belong to the chosen screen. Nothing from the green rows may escape.
    session.selection = NSMakeRect(-2,0,6,1);
    RSMTile tile = {0};
    RSMCanvas canvas = {0};
    int status = [session layoutTiles:&tile canvas:&canvas];
    if (status || canvas.width!=2 || canvas.height!=1 ||
        !CGRectEqualToRect(tile.source,CGRectMake(2,3,2,1))) {
        fprintf(stderr,"Favorite crop %d, %u x %u, source %s\n",
                status,canvas.width,canvas.height,NSStringFromRect(tile.source).UTF8String);
        return 3;
    }
    NSData *png = rsmRender(@[screen.pixels],&tile,canvas,YES);
    int pixels = rsmCheckFavoritePixels(png);
    if (pixels) return pixels;
    screen.width = 8000; screen.height = 4001;
    screen.frame = NSMakeRect(0,0,8000,4001);
    session.selection = screen.frame;
    if ([session layoutTiles:&tile canvas:&canvas] != 2) return 10;
    session.favorite = NO;
    if ([session layoutTiles:&tile canvas:&canvas] != 0) return 11;
    for (int cancel=0; cancel<=1; ++cancel) {
        RSMSession *attempt = [RSMSession new];
        __block NSUInteger replies = 0;
        __block BOOL valid = NO;
        attempt.reply = ^(id result, NSString *error) {
            ++replies;
            valid = !error && result == (cancel ? nil : png);
        };
        rsmCurrent = attempt;
        [attempt closeWithImage:cancel ? nil : png error:nil];
        [attempt closeWithImage:png error:nil];
        if (!valid || replies != 1 || rsmCurrent || attempt.reply) return 12 + cancel;
    }
    puts("Favorite capture cropped only the selected screen and delivered PNG or cancellation once.");
    return 0;
}

int rustshot_favorite_region_check(void) {
    @autoreleasepool {
        @try { return rsmFavoriteCheck(); }
        @catch (NSException *exception) { return 14; }
    }
}

bool rustshot_multiscreen_check(void) {
    RSMDisplay screens[] = {{{{-2,0},{2,2}},2,2},{{{0,1},{2,1}},4,2}};
    RSMTile tiles[2] = {0};
    RSMCanvas canvas = {0};
    if (rustshot_multiscreen_plan(screens,2,CGRectMake(-2,0,4,2),tiles,&canvas) ||
        canvas.pieces != 2 || canvas.width != 8 || canvas.height != 4) return false;
    id left = rsmTestFrame(2,2,YES), right = rsmTestFrame(4,2,NO);
    if (!left || !right) return false;
    id result = rsmComposite(@[left,right],tiles,canvas);
    if (!result) return false;
    CGImageRef image = (__bridge CGImageRef)result;
    size_t stride = CGImageGetBytesPerRow(image);
    NSData *data = CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider(image)));
    if (data.length < stride*4 || stride < 32) return false;
    for (size_t y=0; y<4; ++y) {
        for (size_t x=0; x<8; ++x) {
            const uint8_t *p = (const uint8_t *)data.bytes + y*stride + x*4;
            if (x<4) { if (p[0]<250 || p[3]!=255) return false; }
            else if (y==0) { if (p[1]<250 || p[3]!=255) return false; }
            else if (y==1) { if (p[2]<250 || p[3]!=255) return false; }
            else if (p[3]!=0) return false;
        }
    }
    return true;
}
#endif
