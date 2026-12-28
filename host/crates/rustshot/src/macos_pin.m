// Session-only pins. The manager owns every panel, including hidden and
// click-through panels. AppKit objects never cross the image decoding queue.
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <dispatch/dispatch.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

extern int rustshot_macos_edit_image(const uint8_t *bytes, size_t length);

// Keep in sync with PinError and check() in macos_pin.rs.
enum {
    PinOK, PinMainThread, PinInvalid, PinTooLarge, PinLimit,
    PinNoClipboard, PinNoScreen, PinUnavailable
};
enum {
    MaxPins = 24, MaxPending = 2, MaxEncoded = 64 * 1024 * 1024,
    MaxPixels = 40000000, MaxResident = 512 * 1024 * 1024,
    MaxText = 1024 * 1024
};

static NSString *label(NSString *zh, NSString *en) {
    return [NSLocale.preferredLanguages.firstObject hasPrefix:@"zh"] ? zh : en;
}

static CGFloat clampValue(CGFloat value, CGFloat low, CGFloat high) {
    return MIN(high, MAX(low, value));
}

// Work entirely in points. A monitor to the left or below the primary display
// has a negative origin. Refit when a pin is recovered on a smaller display.
static NSRect fittedFrame(NSSize natural, CGFloat zoom, NSPoint center, NSRect work) {
    CGFloat maxW = MAX(1, work.size.width), maxH = MAX(1, work.size.height);
    CGFloat scale = MIN(zoom, MIN(maxW / natural.width, maxH / natural.height));
    CGFloat w = MIN(maxW, MAX(86, round(natural.width * scale)));
    CGFloat h = MIN(maxH, MAX(44, round(natural.height * scale)));
    return NSMakeRect(clampValue(round(center.x - w / 2), NSMinX(work), NSMaxX(work) - w),
                      clampValue(round(center.y - h / 2), NSMinY(work), NSMaxY(work) - h), w, h);
}

static NSScreen *pointerScreen(void) {
    NSPoint point = NSEvent.mouseLocation;
    for (NSScreen *screen in NSScreen.screens) {
        if (NSPointInRect(point, screen.frame)) return screen;
    }
    return NSScreen.mainScreen ?: NSScreen.screens.firstObject;
}

static NSData *pngData(CGImageRef image) {
    NSMutableData *result = [NSMutableData data];
    CGImageDestinationRef dest = CGImageDestinationCreateWithData(
        (__bridge CFMutableDataRef)result, CFSTR("public.png"), 1, NULL);
    if (!dest) return nil;
    CGImageDestinationAddImage(dest, image, NULL);
    BOOL ok = CGImageDestinationFinalize(dest);
    CFRelease(dest);
    return ok && result.length && result.length <= MaxEncoded ? result : nil;
}

static NSArray<NSPasteboardType> *rasterTypes(void) {
    return @[NSPasteboardTypePNG, NSPasteboardTypeTIFF, @"public.jpeg", @"public.heic",
             @"public.heif", @"org.webmproject.webp", @"com.compuserve.gif", @"com.microsoft.bmp"];
}

// Decode on a serial worker. Only single-frame raster images are accepted.
// Keep the original PNG for Copy and Edit. No filesystem paths or lazy pasteboard
// providers are retained by a pin.
static CGImageRef decodeImage(NSData *data, BOOL allowOther, NSData **png) CF_RETURNS_RETAINED;
static CGImageRef decodeImage(NSData *data, BOOL allowOther, NSData **png) {
    if (!data.length || data.length > MaxEncoded) return NULL;
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
    if (!source) return NULL;
    @try {
        CFStringRef type = CGImageSourceGetType(source);
        if (!type || CGImageSourceGetCount(source) != 1 ||
            CGImageSourceGetStatus(source) != kCGImageStatusComplete) return NULL;
        BOOL isPNG = CFEqual(type, CFSTR("public.png"));
        if (!isPNG && (!allowOther || ![rasterTypes() containsObject:(__bridge NSString *)type]))
            return NULL;
        NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
        NSUInteger width = [props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntegerValue];
        NSUInteger height = [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntegerValue];
        if (!width || !height || width > 32768 || height > 32768 || width > MaxPixels / height)
            return NULL;
        NSDictionary *options = @{
            (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
            (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
            (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(MAX(width, height)),
            (__bridge NSString *)kCGImageSourceShouldCacheImmediately: @YES
        };
        CGImageRef image = CGImageSourceCreateThumbnailAtIndex(
            source, 0, (__bridge CFDictionaryRef)options);
        if (!image) return NULL;
        *png = isPNG ? data : pngData(image);
        if (!*png) {
            CGImageRelease(image);
            return NULL;
        }
        return image;
    } @finally {
        CFRelease(source);
    }
}

@class RSPinPanel;
@interface RSPinShelf : NSObject <NSWindowDelegate>
@property(nonatomic, strong) NSMutableArray<RSPinPanel *> *pins;
@property(nonatomic, strong) NSPanel *manager;
@property(nonatomic, strong) NSScrollView *list;
@property(nonatomic, strong) NSTextField *message;
@property(nonatomic) NSUInteger pending;
@property(nonatomic) NSUInteger generation;
@property(nonatomic) NSUInteger latestTicket;
@property(nonatomic) NSUInteger hiddenThrough;
@property(nonatomic) BOOL confirming;
@property(nonatomic) BOOL refreshing;
- (int)queueImage:(NSData *)data allowOther:(BOOL)allowOther;
- (int)addText:(NSString *)text;
- (void)showManager:(id)sender;
- (void)hideAll:(id)sender;
- (void)showAll:(id)sender;
- (void)restoreAll:(id)sender;
- (void)closeAll:(id)sender;
- (void)refresh;
- (void)report:(NSString *)message;
@end

static RSPinShelf *shelf(void) {
    // All entry points and AppKit callbacks are confined to the main thread.
    static RSPinShelf *instance;
    if (!instance) instance = [RSPinShelf new];
    return instance;
}

@interface RSPinPanel : NSPanel
@property(nonatomic, strong) NSImage *picture;
@property(nonatomic, copy) NSData *png;
@property(nonatomic, copy) NSString *text;
@property(nonatomic, copy) NSString *preview;
@property(nonatomic) NSUInteger cost;
@property(nonatomic) NSSize natural;
@property(nonatomic) CGFloat zoom;
@property(nonatomic) BOOL locked;
- (void)placeAt:(NSPoint)center screen:(NSScreen *)screen zoom:(CGFloat)zoom;
- (void)zoomBy:(CGFloat)ratio;
- (void)recover:(id)sender;
- (void)copyContent:(id)sender;
- (void)toggleVisible:(id)sender;
- (void)closePin:(id)sender;
- (NSMenu *)pinMenu;
@end

@interface RSPinCanvas : NSView
@property(nonatomic, strong) NSTrackingArea *tracking;
@property(nonatomic) BOOL hovering;
@end

static NSDictionary *textStyle(CGFloat size) {
    return @{
        NSFontAttributeName: [NSFont systemFontOfSize:size],
        NSForegroundColorAttributeName: NSColor.labelColor
    };
}

@implementation RSPinCanvas
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (self.tracking) [self removeTrackingArea:self.tracking];
    self.tracking = [[NSTrackingArea alloc] initWithRect:NSZeroRect
        options:NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect
        owner:self userInfo:nil];
    [self addTrackingArea:self.tracking];
}
- (void)mouseEntered:(NSEvent *)event { self.hovering = YES; self.needsDisplay = YES; }
- (void)mouseExited:(NSEvent *)event { self.hovering = NO; self.needsDisplay = YES; }
- (NSRect)controlAt:(NSInteger)index {
    return NSMakeRect(NSMaxX(self.bounds) - 28 - 26 * index, NSMaxY(self.bounds) - 28, 23, 23);
}
- (void)drawRect:(NSRect)dirtyRect {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    if (!pin) return;
    NSRect rect = self.bounds;
    NSBezierPath *edge = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(rect, 0.5, 0.5)
                                                         xRadius:5 yRadius:5];
    [edge addClip];
    [NSColor.textBackgroundColor setFill];
    [edge fill];
    if (pin.picture) {
        NSSize size = pin.picture.size;
        CGFloat factor = MIN(rect.size.width / size.width, rect.size.height / size.height);
        NSRect dest = NSMakeRect((rect.size.width - size.width * factor) / 2,
                                 (rect.size.height - size.height * factor) / 2,
                                 size.width * factor, size.height * factor);
        [pin.picture drawInRect:dest];
    } else {
        CGFloat scale = MIN(rect.size.width / pin.natural.width, rect.size.height / pin.natural.height);
        [pin.preview drawWithRect:NSInsetRect(rect, 14 * scale, 12 * scale)
            options:NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingTruncatesLastVisibleLine
            attributes:textStyle(16 * scale) context:nil];
    }
    [NSColor.separatorColor setStroke];
    [edge stroke];
    if (self.hovering && !pin.ignoresMouseEvents) {
        NSArray *icons = @[@"xmark", @"ellipsis", pin.locked ? @"lock.fill" : @"lock.open"];
        for (NSUInteger i = 0; i < icons.count; ++i) {
            NSRect control = [self controlAt:i];
            [[NSColor.windowBackgroundColor colorWithAlphaComponent:0.94] setFill];
            [[NSBezierPath bezierPathWithOvalInRect:control] fill];
            NSImage *icon = [NSImage imageWithSystemSymbolName:icons[i] accessibilityDescription:nil];
            [icon drawInRect:NSInsetRect(control, 5, 5)];
        }
    }
}
- (NSMenu *)menuForEvent:(NSEvent *)event {
    return [(RSPinPanel *)self.window pinMenu];
}
- (void)mouseDown:(NSEvent *)event {
    RSPinPanel *pin = (RSPinPanel *)self.window;
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    if (self.hovering && NSPointInRect(p, [self controlAt:0])) {
        [pin closePin:self];
    } else if ((self.hovering && NSPointInRect(p, [self controlAt:1])) ||
               (event.modifierFlags & NSEventModifierFlagControl)) {
        [NSMenu popUpContextMenu:pin.pinMenu withEvent:event forView:self];
    } else if (self.hovering && NSPointInRect(p, [self controlAt:2])) {
        pin.locked = !pin.locked;
        self.needsDisplay = YES;
        [shelf() refresh];
    } else if (!pin.locked) {
        if (event.clickCount == 2) [pin recover:self];
        else [pin performWindowDragWithEvent:event];
    }
}
- (void)scrollWheel:(NSEvent *)event {
    CGFloat delta = event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? .006 : .10);
    [(RSPinPanel *)self.window zoomBy:exp(clampValue(delta, -.25, .25))];
}
- (void)magnifyWithEvent:(NSEvent *)event {
    [(RSPinPanel *)self.window zoomBy:1 + clampValue(event.magnification, -.5, .5)];
}
@end

static NSMenuItem *menuAction(NSMenu *menu, NSString *title, id target, SEL action) {
    NSMenuItem *item = [menu addItemWithTitle:title action:action keyEquivalent:@""];
    item.target = target;
    return item;
}

@implementation RSPinPanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
- (void)placeAt:(NSPoint)center screen:(NSScreen *)screen zoom:(CGFloat)zoom {
    if (!screen) return;
    NSRect work = screen.visibleFrame;
    CGFloat maxScale = MIN(5, MIN(work.size.width / self.natural.width,
                                  work.size.height / self.natural.height));
    self.zoom = MIN(maxScale, MAX(0.05, zoom));
    NSRect frame = fittedFrame(self.natural, self.zoom, center, work);
    [self setFrame:frame display:YES];
    [self invalidateShadow];
    [shelf() refresh];
}
- (void)zoomBy:(CGFloat)ratio {
    if (self.locked || !isfinite(ratio)) return;
    NSRect frame = self.frame;
    [self placeAt:NSMakePoint(NSMidX(frame), NSMidY(frame))
           screen:self.screen ?: pointerScreen() zoom:self.zoom * ratio];
}
- (void)zoomIn:(id)sender { [self zoomBy:1.2]; }
- (void)zoomOut:(id)sender { [self zoomBy:1 / 1.2]; }
- (void)resetZoom:(id)sender { [self zoomBy:1 / self.zoom]; }
- (void)recover:(id)sender {
    self.locked = NO;
    self.ignoresMouseEvents = NO;
    self.alphaValue = 1;
    NSRect frame = self.frame;
    [self placeAt:NSMakePoint(NSMidX(frame), NSMidY(frame))
           screen:self.screen ?: pointerScreen() zoom:1];
    self.contentView.needsDisplay = YES;
    [self orderFrontRegardless];
    [shelf() refresh];
}
- (void)toggleLock:(id)sender {
    self.locked = !self.locked;
    self.contentView.needsDisplay = YES;
    [shelf() refresh];
}
- (void)togglePassThrough:(id)sender {
    self.ignoresMouseEvents = !self.ignoresMouseEvents;
    ((RSPinCanvas *)self.contentView).hovering = NO;
    self.contentView.needsDisplay = YES;
    // An ignored panel cannot receive another right click. Always leave a
    // reachable recovery button, even if the app menu isn't installed.
    if (self.ignoresMouseEvents) [shelf() showManager:nil];
    [shelf() refresh];
}
- (void)changeOpacity:(NSMenuItem *)item {
    self.alphaValue = clampValue(item.tag / 100.0, .20, 1);
    [shelf() refresh];
}
- (void)toggleVisible:(id)sender {
    if (self.visible) [self orderOut:nil];
    else [self orderFrontRegardless];
    [shelf() refresh];
}
- (void)closePin:(id)sender {
    dispatch_block_t finish = ^{ [self close]; };
    [self orderOut:nil];
    [shelf().pins removeObjectIdenticalTo:self];
    // Retain the window through AppKit's current menu or mouse dispatch.
    [shelf() refresh];
    dispatch_async(dispatch_get_main_queue(), finish);
}
- (void)copyContent:(id)sender {
    @try {
        NSPasteboardItem *item = [NSPasteboardItem new];
        BOOL ready = self.png ? [item setData:self.png forType:NSPasteboardTypePNG]
                              : [item setString:self.text forType:NSPasteboardTypeString];
        if (ready && [item setData:[NSData data] forType:@"org.nspasteboard.AutoGeneratedType"]) {
            NSPasteboard *board = NSPasteboard.generalPasteboard;
            NSInteger version = [board clearContents];
            if (board && version >= 0 && version == board.changeCount &&
                [board writeObjects:@[item]]) return;
        }
    } @catch (NSException *exception) {}
    [shelf() report:label(@"未能复制贴图。", @"Could not copy this pin.")];
}
- (void)editImage:(id)sender {
    if (!self.png || rustshot_macos_edit_image(self.png.bytes, self.png.length))
        [shelf() report:label(@"未能打开标注窗口。", @"Could not open the annotation editor.")];
}
- (NSMenu *)pinMenu {
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@""];
    menu.autoenablesItems = NO;
    menuAction(menu, label(@"复制", @"Copy"), self, @selector(copyContent:));
    if (self.png)
        menuAction(menu, label(@"标注图片…", @"Annotate Image…"), self, @selector(editImage:));
    [menu addItem:NSMenuItem.separatorItem];
    menuAction(menu, label(@"放大", @"Zoom In"), self, @selector(zoomIn:)).enabled = !self.locked;
    menuAction(menu, label(@"缩小", @"Zoom Out"), self, @selector(zoomOut:)).enabled = !self.locked;
    NSString *scale = [NSString stringWithFormat:label(@"原始大小（当前 %.0f%%）", @"Actual Size (now %.0f%%)"),
                                                self.zoom * 100];
    menuAction(menu, scale, self, @selector(resetZoom:)).enabled = !self.locked;
    NSMenuItem *opacity = menuAction(menu, label(@"不透明度", @"Opacity"), nil, NULL);
    NSMenu *levels = [[NSMenu alloc] initWithTitle:opacity.title];
    for (NSInteger i = 100; i >= 20; i -= 20) {
        NSMenuItem *item = menuAction(levels, [NSString stringWithFormat:@"%ld%%", (long)i],
                                      self, @selector(changeOpacity:));
        item.tag = i;
        if (lround(self.alphaValue * 100) == i) item.state = NSControlStateValueOn;
    }
    opacity.submenu = levels;
    menuAction(menu, label(@"锁定位置和大小", @"Lock Position and Size"), self, @selector(toggleLock:))
        .state = self.locked ? NSControlStateValueOn : NSControlStateValueOff;
    menuAction(menu, label(@"鼠标穿透", @"Click Through"), self, @selector(togglePassThrough:));
    [menu addItem:NSMenuItem.separatorItem];
    menuAction(menu, label(@"贴图管理…", @"Manage Pins…"), shelf(), @selector(showManager:));
    menuAction(menu, label(@"隐藏", @"Hide"), self, @selector(toggleVisible:));
    menuAction(menu, label(@"关闭", @"Close"), self, @selector(closePin:));
    return menu;
}
@end

@interface RSPinList : NSView
@end
@implementation RSPinList
- (BOOL)isFlipped { return YES; }
@end

static NSTextField *caption(NSView *parent, NSRect frame, NSString *text, CGFloat size) {
    NSTextField *field = [NSTextField labelWithString:text];
    field.font = [NSFont systemFontOfSize:size];
    field.frame = frame;
    field.lineBreakMode = NSLineBreakByTruncatingTail;
    [parent addSubview:field];
    return field;
}

static void button(NSView *parent, NSRect frame, NSString *title, id target, SEL action) {
    NSButton *button = [NSButton buttonWithTitle:title target:target action:action];
    button.frame = frame;
    [parent addSubview:button];
}

@implementation RSPinShelf
- (instancetype)init {
    if ((self = [super init])) {
        _pins = [NSMutableArray array];
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(screensChanged:)
            name:NSApplicationDidChangeScreenParametersNotification object:nil];
    }
    return self;
}
- (void)screensChanged:(NSNotification *)event {
    for (RSPinPanel *pin in self.pins.copy) {
        NSRect frame = pin.frame;
        [pin placeAt:NSMakePoint(NSMidX(frame), NSMidY(frame))
              screen:pin.screen ?: pointerScreen() zoom:pin.zoom];
    }
    if (self.manager.visible && !self.manager.screen) [self.manager center];
}
- (void)makeManager {
    NSPanel *panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0, 0, 580, 400)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
        backing:NSBackingStoreBuffered defer:NO];
    self.manager = panel;
    panel.title = label(@"EaClip · 贴图管理", @"EaClip · Pins");
    panel.releasedWhenClosed = NO;
    panel.delegate = self;
    panel.hidesOnDeactivate = NO;
    panel.restorable = NO;
    panel.level = NSFloatingWindowLevel + 1;
    panel.collectionBehavior = NSWindowCollectionBehaviorMoveToActiveSpace |
                               NSWindowCollectionBehaviorFullScreenAuxiliary;
    NSView *root = panel.contentView;
    button(root, NSMakeRect(12, 355, 130, 30), label(@"显示全部", @"Show All"), self, @selector(showAll:));
    button(root, NSMakeRect(148, 355, 130, 30), label(@"隐藏全部", @"Hide All"), self, @selector(hideAll:));
    button(root, NSMakeRect(284, 355, 144, 30), label(@"恢复可操作", @"Unlock and Restore"), self, @selector(restoreAll:));
    button(root, NSMakeRect(436, 355, 132, 30), label(@"关闭全部…", @"Close All…"), self, @selector(closeAll:));
    self.list = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 39, 580, 305)];
    self.list.hasVerticalScroller = YES;
    self.list.autohidesScrollers = YES;
    self.list.drawsBackground = NO;
    self.list.documentView = [[RSPinList alloc] initWithFrame:NSZeroRect];
    [root addSubview:self.list];
    self.message = caption(root, NSMakeRect(17, 10, 546, 18),
        label(@"拖动贴图移动，滚轮缩放，右键查看更多。恢复可解除穿透和锁定。",
              @"Drag to move, scroll to zoom, right-click for more. Restore unlocks click-through pins."), 12);
    self.message.textColor = NSColor.secondaryLabelColor;
    [panel center];
}
- (void)windowWillClose:(NSNotification *)note {
    NSView *doc = self.list.documentView;
    for (NSView *child in doc.subviews.copy) [child removeFromSuperview];
}
- (void)renderList {
    NSView *doc = self.list.documentView;
    for (NSView *child in doc.subviews.copy) [child removeFromSuperview];
    doc.frame = NSMakeRect(0, 0, 558, MAX(305, 62 * self.pins.count));
    if (!self.pins.count) {
        NSTextField *empty = caption(doc, NSMakeRect(15, 134, 530, 24),
            self.pending ? label(@"正在处理图片…", @"Preparing image…")
                         : label(@"暂无贴图", @"No pins yet"), 15);
        empty.alignment = NSTextAlignmentCenter;
        empty.textColor = NSColor.secondaryLabelColor;
    }
    CGFloat y = 0;
    for (RSPinPanel *pin in self.pins.reverseObjectEnumerator) {
        if (pin.picture) {
            NSImageView *thumb = [NSImageView imageViewWithImage:pin.picture];
            thumb.frame = NSMakeRect(16, y + 8, 46, 46);
            thumb.imageScaling = NSImageScaleProportionallyUpOrDown;
            [doc addSubview:thumb];
        } else {
            caption(doc, NSMakeRect(22, y + 14, 38, 32), @"Aa", 21).textColor = NSColor.secondaryLabelColor;
        }
        NSString *title = pin.picture ? [NSString stringWithFormat:@"%@  %.0f × %.0f",
            label(@"图片", @"Image"), pin.picture.size.width, pin.picture.size.height] :
            [pin.preview stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
        caption(doc, NSMakeRect(74, y + 12, 188, 19), title, 13);
        NSMutableArray<NSString *> *status = [NSMutableArray array];
        if (!pin.visible) [status addObject:label(@"已隐藏", @"Hidden")];
        if (pin.ignoresMouseEvents) [status addObject:label(@"穿透", @"Click-through")];
        if (pin.locked) [status addObject:label(@"已锁定", @"Locked")];
        [status addObject:[NSString stringWithFormat:label(@"不透明度 %.0f%%", @"Opacity %.0f%%"), pin.alphaValue * 100]];
        caption(doc, NSMakeRect(74, y + 32, 188, 18), [status componentsJoinedByString:@" · "], 11)
            .textColor = NSColor.secondaryLabelColor;
        button(doc, NSMakeRect(266, y + 16, 68, 30), pin.visible ? label(@"隐藏", @"Hide") : label(@"显示", @"Show"),
               pin, @selector(toggleVisible:));
        button(doc, NSMakeRect(334, y + 16, 74, 30), label(@"恢复", @"Restore"), pin, @selector(recover:));
        button(doc, NSMakeRect(410, y + 16, 72, 30), label(@"复制", @"Copy"), pin, @selector(copyContent:));
        button(doc, NSMakeRect(482, y + 16, 72, 30), label(@"关闭", @"Close"), pin, @selector(closePin:));
        NSBox *rule = [[NSBox alloc] initWithFrame:NSMakeRect(17, y + 60, 534, 1)];
        rule.boxType = NSBoxSeparator;
        [doc addSubview:rule];
        y += 62;
    }
}
- (void)refresh {
    if (!self.manager.visible || self.refreshing) return;
    self.refreshing = YES;
    dispatch_async(dispatch_get_main_queue(), ^{
        self.refreshing = NO;
        if (self.manager.visible) [self renderList];
    });
}
- (void)showManager:(id)sender {
    if (!self.manager) [self makeManager];
    [self renderList];
    if (!self.manager.screen) [self.manager center];
    [self.manager makeKeyAndOrderFront:nil];
}
- (void)report:(NSString *)message {
    [self showManager:nil];
    self.message.textColor = NSColor.systemRedColor;
    self.message.stringValue = message;
}
- (void)hideAll:(id)sender {
    self.hiddenThrough = self.latestTicket;
    for (RSPinPanel *pin in self.pins) [pin orderOut:nil];
    [self refresh];
}
- (void)showAll:(id)sender {
    self.hiddenThrough = 0;
    for (RSPinPanel *pin in self.pins) [pin orderFrontRegardless];
    [self refresh];
}
- (void)restoreAll:(id)sender {
    self.hiddenThrough = 0;
    for (RSPinPanel *pin in self.pins) [pin recover:nil];
    [self refresh];
}
- (void)closeAll:(id)sender {
    if (self.confirming || (!self.pins.count && !self.pending)) return;
    [self showManager:nil];
    self.confirming = YES;
    NSAlert *alert = [NSAlert new];
    alert.messageText = label(@"关闭全部贴图？", @"Close all pins?");
    alert.informativeText = label(@"隐藏的贴图也会关闭。本次贴图未保存到磁盘。",
                                  @"Hidden pins will close too. Pins are not saved to disk.");
    [alert addButtonWithTitle:label(@"取消", @"Cancel")];
    [alert addButtonWithTitle:label(@"关闭全部", @"Close All")];
    [alert beginSheetModalForWindow:self.manager completionHandler:^(NSModalResponse result) {
        self.confirming = NO;
        if (result != NSAlertSecondButtonReturn) return;
        // A delayed decode may still complete. Never recreate a closed pin.
        ++self.generation;
        for (RSPinPanel *pin in self.pins.copy) [pin closePin:nil];
        [self refresh];
    }];
}

- (int)presentText:(NSString *)text image:(CGImageRef)image png:(NSData *)png
            ticket:(NSUInteger)ticket {
    NSScreen *screen = pointerScreen();
    if (!screen) return PinNoScreen;
    NSUInteger cost = text.length * 2 + png.length;
    if (image) cost += CGImageGetBytesPerRow(image) * CGImageGetHeight(image);
    NSUInteger total = cost;
    for (RSPinPanel *pin in self.pins) total += pin.cost;
    if (total > MaxResident || self.pins.count >= MaxPins) return PinLimit;
    RSPinPanel *panel = [[RSPinPanel alloc] initWithContentRect:NSMakeRect(0, 0, 128, 64)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    if (!panel) return PinUnavailable;
    panel.cost = cost;
    panel.releasedWhenClosed = NO;
    panel.restorable = NO;
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    panel.hasShadow = YES;
    panel.hidesOnDeactivate = NO;
    panel.floatingPanel = YES;
    panel.level = NSFloatingWindowLevel;
    panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                               NSWindowCollectionBehaviorFullScreenAuxiliary |
                               NSWindowCollectionBehaviorIgnoresCycle;
    panel.contentView = [[RSPinCanvas alloc] initWithFrame:panel.contentView.bounds];
    if (image) {
        NSSize pixels = NSMakeSize(CGImageGetWidth(image), CGImageGetHeight(image));
        panel.png = png;
        panel.picture = [[NSImage alloc] initWithCGImage:image size:pixels];
        if (!panel.picture) return PinInvalid;
        CGFloat scale = MAX(1, screen.backingScaleFactor);
        panel.natural = NSMakeSize(pixels.width / scale, pixels.height / scale);
    } else {
        panel.text = text;
        // Bound each layout pass even if the clipboard contains a long document.
        panel.preview = text.length <= 2048 ? text :
            [[text substringWithRange:[text rangeOfComposedCharacterSequencesForRange:NSMakeRange(0, 2047)]]
                stringByAppendingString:@"…"];
        NSRect bounds = [panel.preview boundingRectWithSize:NSMakeSize(395, 340)
            options:NSStringDrawingUsesLineFragmentOrigin attributes:textStyle(16) context:nil];
        panel.natural = NSMakeSize(clampValue(ceil(bounds.size.width) + 32, 165, 430),
                                   clampValue(ceil(bounds.size.height) + 30, 60, 370));
    }
    NSRect work = screen.visibleFrame;
    CGFloat offset = ((NSInteger)(self.pins.count % 7) - 2) * 22;
    CGFloat zoom = MIN(1, MIN(.58 * work.size.width / panel.natural.width,
                              .58 * work.size.height / panel.natural.height));
    NSPoint center = NSMakePoint(NSMidX(work) + offset, NSMidY(work) - offset);
    [panel placeAt:center screen:screen zoom:zoom];
    [self.pins addObject:panel];
    if (ticket > self.hiddenThrough) [panel orderFrontRegardless];
    [self refresh];
    return PinOK;
}
- (int)addText:(NSString *)text {
    if (text.length > MaxText) return PinTooLarge;
    if (![text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length)
        return PinInvalid;
    if (self.confirming || self.pins.count + self.pending >= MaxPins) return PinLimit;
    return [self presentText:text image:NULL png:nil ticket:++self.latestTicket];
}
- (int)queueImage:(NSData *)data allowOther:(BOOL)allowOther {
    if (!data.length) return PinInvalid;
    if (data.length > MaxEncoded) return PinTooLarge;
    if (self.confirming || self.pending >= MaxPending || self.pins.count + self.pending >= MaxPins)
        return PinLimit;
    if (!pointerScreen()) return PinNoScreen;
    static dispatch_queue_t decoder;
    if (!decoder) decoder = dispatch_queue_create("cc.alinko.eaclip.pins", DISPATCH_QUEUE_SERIAL);
    NSUInteger generation = self.generation;
    NSUInteger ticket = ++self.latestTicket;
    ++self.pending;
    [self refresh];
    dispatch_async(decoder, ^{
        @autoreleasepool {
            NSData *png = nil;
            CGImageRef image = NULL;
            @try {
                image = decodeImage(data, allowOther, &png);
            } @catch (NSException *exception) {}
            // Transfer the +1 image to exactly one main-queue completion.
            dispatch_async(dispatch_get_main_queue(), ^{
                --self.pending;
                @try {
                    if (generation == self.generation) {
                        int result = image ? [self presentText:nil image:image png:png ticket:ticket] : PinInvalid;
                        if (result != PinOK)
                            [self report:label(@"无法贴图，请使用较小的静态图片或关闭其他贴图。",
                                               @"Could not pin the image. Try a smaller still image or close other pins.")];
                    }
                } @finally {
                    if (image) CGImageRelease(image);
                    [self refresh];
                }
            });
        }
    });
    return PinOK;
}
@end

int rustshot_macos_pin_png(const uint8_t *bytes, size_t length) {
    if (![NSThread isMainThread]) return PinMainThread;
    if (!bytes || length < 8 || memcmp(bytes, "\x89PNG\r\n\x1a\n", 8)) return PinInvalid;
    if (length > MaxEncoded) return PinTooLarge;
    @autoreleasepool {
        @try {
            return [shelf() queueImage:[NSData dataWithBytes:bytes length:length] allowOther:NO];
        } @catch (NSException *exception) { return PinUnavailable; }
    }
}

int rustshot_macos_pin_image(const uint8_t *bytes, size_t length) {
    if (![NSThread isMainThread]) return PinMainThread;
    if (!bytes || !length) return PinInvalid;
    if (length > MaxEncoded) return PinTooLarge;
    @autoreleasepool {
        @try {
            return [shelf() queueImage:[NSData dataWithBytes:bytes length:length] allowOther:YES];
        } @catch (NSException *exception) { return PinUnavailable; }
    }
}

int rustshot_macos_pin_text(const uint8_t *bytes, size_t length) {
    if (![NSThread isMainThread]) return PinMainThread;
    if (!bytes || !length) return PinInvalid;
    if (length > MaxText) return PinTooLarge;
    @autoreleasepool {
        @try {
            NSString *text = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
            return [shelf() addText:text];
        } @catch (NSException *exception) { return PinUnavailable; }
    }
}

static int pinClipboardItem(NSPasteboard *board, NSInteger version, NSUInteger generation) {
    if (!board || board.changeCount != version) return PinNoClipboard;
    NSArray<NSPasteboardType> *types = board.types;
    if ([types containsObject:@"org.nspasteboard.ConcealedType"] ||
        [types containsObject:@"org.nspasteboard.TransientType"] ||
        [types containsObject:@"com.agilebits.onepassword"] ||
        [types containsObject:NSPasteboardTypeFileURL]) return PinInvalid;
    NSArray<NSPasteboardItem *> *items = board.pasteboardItems;
    if (board.changeCount != version || !items.count) return PinNoClipboard;
    if (items.count != 1) return PinInvalid;
    NSPasteboardItem *item = items.firstObject;
    NSPasteboardType type = [item availableTypeFromArray:rasterTypes()];
    if (type) {
        NSData *data = [item dataForType:type];
        if (!data || board.changeCount != version) return PinNoClipboard;
        if (shelf().generation != generation) return PinOK;
        if (data.length > MaxEncoded) return PinTooLarge;
        return [shelf() queueImage:[data copy] allowOther:![type isEqualToString:NSPasteboardTypePNG]];
    }
    if (![item.types containsObject:NSPasteboardTypeString]) return PinInvalid;
    NSString *text = [item stringForType:NSPasteboardTypeString];
    if (!text || board.changeCount != version) return PinNoClipboard;
    if (shelf().generation != generation) return PinOK;
    return [shelf() addText:text];
}

int rustshot_macos_pin_clipboard(void) {
    if (![NSThread isMainThread]) return PinMainThread;
    @autoreleasepool {
        @try {
            NSPasteboard *board = NSPasteboard.generalPasteboard;
            if (!board) return PinNoClipboard;
            NSInteger version = board.changeCount;
            NSUInteger generation = shelf().generation;
            // Leave the host menu callback before asking AppKit for data.
            // A system privacy prompt may run a nested application event loop.
            dispatch_async(dispatch_get_main_queue(), ^{
                if (shelf().generation != generation) return;
                int status = PinNoClipboard;
                @try {
                    status = pinClipboardItem(board, version, generation);
                } @catch (NSException *exception) {}
                if (shelf().generation != generation) return;
                if (status == PinNoClipboard)
                    [shelf() report:label(@"剪贴板已变化或无法读取。请确认访问权限，再重新复制。",
                        @"Clipboard changed or unavailable. Check pasteboard access and copy again.")];
                else if (status != PinOK)
                    [shelf() report:label(@"请选择一张较小的静态图片或一段普通文本。",
                        @"Copy one small still image or a plain text selection.")];
            });
            return PinOK;
        } @catch (NSException *exception) { return PinNoClipboard; }
    }
}

int rustshot_macos_pin_command(int command) {
    if (![NSThread isMainThread]) return PinMainThread;
    @autoreleasepool {
        @try {
            switch (command) {
                case 0: [shelf() showManager:nil]; break;
                case 1: [shelf() hideAll:nil]; break;
                case 2: [shelf() showAll:nil]; break;
                case 3: [shelf() restoreAll:nil]; break;
                case 4: [shelf() closeAll:nil]; break;
                default: return PinInvalid;
            }
            return PinOK;
        } @catch (NSException *exception) { return PinUnavailable; }
    }
}

// GPUI's Windows context popups require HWNDs. Let AppKit track this compact
// menu after GPUI releases its event borrow. A dismissal still completes once.
@interface RSPinChoice : NSObject
@property(nonatomic) NSInteger selected;
@end
@implementation RSPinChoice
- (void)selectItem:(NSMenuItem *)item { self.selected = item.tag; }
@end

typedef void (*PinMenuReply)(void *, int);
bool rustshot_macos_pin_menu(uint32_t actions, void *context, PinMenuReply reply) {
    if (![NSThread isMainThread] || !reply) return false;
    @autoreleasepool {
        NSPoint point = NSEvent.mouseLocation;
        dispatch_async(dispatch_get_main_queue(), ^{
            int selection = 0;
            @try {
                RSPinChoice *choice = [RSPinChoice new];
                NSMenu *menu = [[NSMenu alloc] initWithTitle:@""];
                // Only the selected action flags cross the boundary. No row
                // contents or file paths are exposed to AppKit for the menu.
                void (^add)(uint32_t, NSString *, NSString *) = ^(uint32_t tag, NSString *zh, NSString *en) {
                    if (actions & tag)
                        menuAction(menu, label(zh, en), choice, @selector(selectItem:)).tag = tag;
                };
                add(1, @"复制", @"Copy");
                add(8, @"复制为纯文本", @"Copy as Plain Text");
                add(16, @"按选择顺序倒序复制", @"Copy in Reverse Selection Order");
                add(2, @"贴到屏幕", @"Pin to Screen");
                add(4, @"标注图片…", @"Annotate Image…");
                if (menu.numberOfItems && (actions & 512)) [menu addItem:NSMenuItem.separatorItem];
                add(32, @"编辑内容…", @"Edit Content…");
                add(1024, @"收藏到总目录", @"Save to Favorites");
                add(64, @"置顶", @"Move to Top");
                add(128, @"取消置顶", @"Unpin from Top");
                add(256, @"切换置顶", @"Toggle Pin to Top");
                if (actions & 512) [menu addItem:NSMenuItem.separatorItem];
                add(512, @"删除", @"Delete");
                [menu popUpMenuPositioningItem:nil atLocation:point inView:nil];
                selection = (int)choice.selected;
            } @catch (NSException *exception) {}
            reply(context, selection);
        });
    }
    return true;
}

// Pure geometry and synthetic pixels only. Safe to run without a WindowServer.
bool rustshot_macos_pin_test_geometry(void) {
    NSRect left = NSMakeRect(-1680, -480, 1680, 1024);
    NSRect big = fittedFrame(NSMakeSize(4096, 2160), 3, NSMakePoint(1900, 1000), left);
    NSRect small = fittedFrame(NSMakeSize(1, 2), .1, NSMakePoint(-4000, -1200), left);
    return NSContainsRect(left, big) && NSContainsRect(left, small)
        && NSWidth(big) == 1680 && NSWidth(small) == 86 && NSHeight(small) == 44
        && NSMinX(small) == NSMinX(left) && NSMinY(small) == NSMinY(left);
}

bool rustshot_macos_pin_test_image(void) {
    @autoreleasepool {
        CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
        CGContextRef ctx = CGBitmapContextCreate(NULL, 3, 2, 8, 12, rgb, kCGImageAlphaPremultipliedLast);
        CGColorSpaceRelease(rgb);
        if (!ctx) return false;
        CGContextSetRGBFillColor(ctx, .2, .5, .9, 1);
        CGContextFillRect(ctx, CGRectMake(0, 0, 3, 2));
        CGImageRef image = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (!image) return false;
        NSData *source = pngData(image);
        CGImageRelease(image);
        NSData *result = nil;
        CGImageRef restored = decodeImage(source, NO, &result);
        if (!restored) return false;
        bool ok = CGImageGetWidth(restored) == 3 && CGImageGetHeight(restored) == 2 &&
                  [source isEqualToData:result];
        CGImageRelease(restored);
        return ok;
    }
}
