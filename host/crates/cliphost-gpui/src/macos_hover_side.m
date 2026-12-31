// One non-key, child panel. GPUI owns the media, validation and all actions.
// This adapter only paints the current bounded BGRA frame and returns a click.
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#include <stdbool.h>
#include <stdint.h>

typedef struct { double x, y, w, h; } ECHRect;
typedef struct { ECHRect frame, image; } ECHPlacement;
typedef struct {
    ECHRect owner, screen, image;
    double cursorX, cursorY, localX, localY;
    uint32_t hit, clicked;
} ECHSample;

static ECHRect ecRect(NSRect r) {
    return (ECHRect){NSMinX(r), NSMinY(r), NSWidth(r), NSHeight(r)};
}
static NSRect rectOf(ECHRect r) { return NSMakeRect(r.x, r.y, r.w, r.h); }

@interface ECHImagePanel : NSPanel
@property(nonatomic,weak) NSWindow *source;
@property(nonatomic) uint64_t token;
@property(nonatomic,strong) NSTextField *caption;
@property(nonatomic,strong) NSImageView *preview;
@property(nonatomic,strong) NSArray<NSButton *> *buttons;
@property(nonatomic) uint32_t clicked;
@property(nonatomic) NSTimeInterval time;
@property(nonatomic) BOOL retired;
@end

@implementation ECHImagePanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
- (void)choose:(NSButton *)sender {
    if (!self.retired && !self.clicked && sender.enabled && [self.buttons containsObject:sender]) {
        self.clicked = (uint32_t)sender.tag;
        self.time = NSProcessInfo.processInfo.systemUptime;
    }
}
- (void)retire:(NSNotification *)note {
    if (self.retired) return;
    self.retired = YES;
    self.clicked = 0;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [self orderOut:nil];
    [self.parentWindow removeChildWindow:self];
    self.preview.image = nil;
}
- (void)scrollWheel:(NSEvent *)event { [self retire:nil]; }
@end

static ECHImagePanel *hoverPanel;

static bool ecOwnerReady(NSWindow *window) {
    return NSApp.isActive && window.isVisible && window.isKeyWindow && !window.isMiniaturized
        && window.isOnActiveSpace && !window.attachedSheet && window.screen
        && (window.occlusionState & NSWindowOcclusionStateVisible) != 0;
}

bool eaclip_hover_sample(void *pointer, uint64_t token, bool consume, ECHSample *out) {
    if (!NSThread.isMainThread || !pointer || !out) return false;
    @autoreleasepool {
        @try {
            NSView *view = (__bridge NSView *)pointer;
            NSWindow *window = view.window;
            if (!ecOwnerReady(window)) return false;
            ECHImagePanel *panel = hoverPanel;
            if (token && (!panel || panel.token != token || panel.source != window ||
                          panel.retired || !panel.isVisible || panel.parentWindow != window)) return false;
            NSPoint cursor = NSEvent.mouseLocation;
            NSPoint p = [view convertPoint:[window convertPointFromScreen:cursor] fromView:nil];
            NSInteger top = [NSWindow windowNumberAtPoint:cursor belowWindowWithWindowNumber:0];
            uint32_t hit = top == window.windowNumber ? 1 :
                (token && top == panel.windowNumber ? 2 : 0);
            uint32_t clicked = 0;
            if (token && consume && panel.clicked) {
                if (hit == 2 && NSProcessInfo.processInfo.systemUptime - panel.time < 0.6)
                    clicked = panel.clicked;
                panel.clicked = 0;
            }
            NSRect image = token ? [panel convertRectToScreen:
                [panel.preview convertRect:panel.preview.bounds toView:nil]] : NSZeroRect;
            *out = (ECHSample){ecRect(window.frame), ecRect(window.screen.visibleFrame), ecRect(image),
                cursor.x, cursor.y, p.x - NSMinX(view.bounds),
                view.isFlipped ? p.y - NSMinY(view.bounds) : NSMaxY(view.bounds) - p.y, hit, clicked};
            return true;
        } @catch (NSException *e) { return false; }
    }
}

static ECHImagePanel *ecBuildPanel(uint64_t token, ECHPlacement box, uint32_t actions,
                                  bool english, bool dark) {
    NSRect frame = rectOf(box.frame);
    if (!token || !(actions & 1) || NSWidth(frame) < 224 || NSWidth(frame) > 480 ||
        NSHeight(frame) < 74 || NSHeight(frame) > 542 ||
        !NSContainsRect(frame, rectOf(box.image))) return nil;
    ECHImagePanel *panel = [[ECHImagePanel alloc] initWithContentRect:frame
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    panel.token = token;
    panel.releasedWhenClosed = NO;
    panel.becomesKeyOnlyIfNeeded = YES;
    panel.hidesOnDeactivate = YES;
    panel.excludedFromWindowsMenu = YES;
    panel.animationBehavior = NSWindowAnimationBehaviorNone;
    panel.collectionBehavior = NSWindowCollectionBehaviorTransient | NSWindowCollectionBehaviorIgnoresCycle |
        NSWindowCollectionBehaviorFullScreenAuxiliary;
    panel.sharingType = NSWindowSharingNone;
    panel.appearance = [NSAppearance appearanceNamed:dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    panel.opaque = NO;
    panel.hasShadow = YES;
    panel.backgroundColor = NSColor.clearColor;
    NSView *root = panel.contentView;
    root.wantsLayer = YES;
    root.layer.cornerRadius = 9;
    root.layer.masksToBounds = YES;
    root.layer.backgroundColor = [NSColor colorWithWhite:dark ? 0.155 : 0.995 alpha:1].CGColor;
    root.layer.borderColor = [NSColor colorWithWhite:dark ? 0.9 : 0.08 alpha:0.17].CGColor;
    root.layer.borderWidth = 0.7;
    panel.preview = [[NSImageView alloc] initWithFrame:NSOffsetRect(rectOf(box.image), -box.frame.x, -box.frame.y)];
    panel.preview.imageScaling = NSImageScaleAxesIndependently;
    panel.preview.editable = NO;
    [root addSubview:panel.preview];
    NSArray<NSString *> *labels = english ? @[@"Copy",@"Pin",@"Annotate"] : @[@"复制",@"贴图",@"标注"];
    NSArray<NSString *> *symbols = @[@"doc.on.doc",@"pin",@"pencil"];
    NSMutableArray *buttons = [NSMutableArray array];
    // Leave the controls on the edge closest to the hovered list.
    for (NSUInteger i = 0; i < 3; ++i) {
        if (!(actions & (1u << i))) continue;
        NSImage *icon = [NSImage imageWithSystemSymbolName:symbols[i] accessibilityDescription:labels[i]];
        NSButton *button = icon ? [NSButton buttonWithImage:icon target:panel action:@selector(choose:)]
            : [NSButton buttonWithTitle:labels[i] target:panel action:@selector(choose:)];
        button.bordered = NO;
        button.focusRingType = NSFocusRingTypeNone;
        button.tag = 1u << i;
        button.toolTip = labels[i];
        button.contentTintColor = NSColor.controlAccentColor;
        button.font = [NSFont systemFontOfSize:11];
        [buttons addObject:button];
        [root addSubview:button];
    }
    panel.buttons = buttons;
    panel.caption = [NSTextField labelWithString:@""];
    panel.caption.textColor = NSColor.secondaryLabelColor;
    panel.caption.font = [NSFont monospacedDigitSystemFontOfSize:11 weight:NSFontWeightRegular];
    panel.caption.lineBreakMode = NSLineBreakByTruncatingTail;
    [root addSubview:panel.caption];
    return panel;
}

static void ecHoverToolbar(ECHImagePanel *panel, BOOL panelOnLeft) {
    NSRect bounds = panel.contentView.bounds;
    CGFloat width = NSWidth(bounds), height = NSHeight(bounds), total = 30. * panel.buttons.count;
    CGFloat x = panelOnLeft ? width - total - 6. : 6.;
    for (NSButton *button in panel.buttons) {
        button.frame = NSMakeRect(x, height - 30., 29., 26.);
        x += 30.;
    }
    panel.caption.frame = NSMakeRect(panelOnLeft ? 9. : total + 9., height - 25.,
        width - total - 18., 16.);
    panel.caption.alignment = panelOnLeft ? NSTextAlignmentLeft : NSTextAlignmentRight;
}

void eaclip_hover_close(uint64_t token) {
    if (!NSThread.isMainThread || !token || hoverPanel.token != token) return;
    @autoreleasepool {
        ECHImagePanel *panel = hoverPanel;
        hoverPanel = nil;
        @try { [panel retire:nil]; [panel close]; }
        @catch (NSException *e) {}
    }
}

bool eaclip_hover_open(void *pointer, uint64_t token, const ECHPlacement *placement,
                       uint32_t actions, bool english, bool dark) {
    if (!NSThread.isMainThread || !pointer || !placement || !token) return false;
    @autoreleasepool {
        @try {
            NSWindow *owner = ((__bridge NSView *)pointer).window;
            if (!ecOwnerReady(owner)) return false;
            eaclip_hover_close(hoverPanel.token);
            ECHImagePanel *panel = ecBuildPanel(token, *placement, actions, english, dark);
            if (!panel) return false;
            hoverPanel = panel;
            panel.source = owner;
            panel.level = owner.level;
            ecHoverToolbar(panel, placement->frame.x < NSMinX(owner.frame));
            NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
            for (NSString *event in @[NSWindowDidResignKeyNotification, NSWindowWillCloseNotification,
                NSWindowWillMiniaturizeNotification, NSWindowDidResizeNotification, NSWindowDidMoveNotification]) {
                [center addObserver:panel selector:@selector(retire:) name:event object:owner];
            }
            [center addObserver:panel selector:@selector(retire:) name:NSApplicationWillResignActiveNotification object:NSApp];
            return true;
        } @catch (NSException *e) { eaclip_hover_close(token); return false; }
    }
}

static NSImage *ecHoverImage(const uint8_t *pixels, uint32_t w, uint32_t h) {
    if (!pixels || !w || !h || w > 960 || h > 960) return nil;
    NSData *data = [NSData dataWithBytes:pixels length:(NSUInteger)w * h * 4];
    CGDataProviderRef provider = CGDataProviderCreateWithCFData((__bridge CFDataRef)data);
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGImageRef cg = provider && space ? CGImageCreate(w, h, 8, 32, w * 4, space,
        kCGBitmapByteOrder32Little | kCGImageAlphaFirst, provider, NULL, false, kCGRenderingIntentDefault) : NULL;
    if (provider) CGDataProviderRelease(provider);
    if (space) CGColorSpaceRelease(space);
    if (!cg) return nil;
    NSImage *image = [[NSImage alloc] initWithCGImage:cg size:NSMakeSize(w, h)];
    CGImageRelease(cg);
    return image;
}

bool eaclip_hover_update(uint64_t token, const ECHPlacement *placement, const uint8_t *caption,
                         size_t len, bool busy, const uint8_t *pixels, uint32_t width, uint32_t height) {
    if (!NSThread.isMainThread || !placement || !caption || !len || len > 256) return false;
    @autoreleasepool {
        @try {
            ECHImagePanel *panel = hoverPanel;
            if (!token || token != panel.token || panel.retired || !ecOwnerReady(panel.source)) return false;
            if (pixels) {
                NSImage *image = ecHoverImage(pixels, width, height);
                if (!image) return false;
                panel.preview.image = image;
            }
            NSString *text = [[NSString alloc] initWithBytes:caption length:len encoding:NSUTF8StringEncoding];
            if (!text.length || !panel.preview.image) return false;
            if (![panel.caption.stringValue isEqualToString:text]) panel.caption.stringValue = text;
            for (NSButton *button in panel.buttons) button.enabled = !busy;
            NSRect frame = rectOf(placement->frame);
            if (!NSEqualPoints(frame.origin, panel.frame.origin)) [panel setFrameOrigin:frame.origin];
            if (!panel.parentWindow) {
                [panel.source addChildWindow:panel ordered:NSWindowAbove];
                [panel orderFront:nil];
            }
            return panel.isVisible && !panel.retired && ecOwnerReady(panel.source);
        } @catch (NSException *e) { return false; }
    }
}

int eaclip_hover_smoke(void) {
    if (!NSThread.isMainThread) return 1;
    @autoreleasepool {
        @try {
            NSWindow *key = NSApp.keyWindow;
            ECHPlacement test = {{-900, 500, 240, 170}, {-892,508,224,128}};
            const uint8_t pixels[] = {30,80,220,255, 70,200,90,255};
            for (NSUInteger i=0; i<2; ++i) {
                ECHImagePanel *panel = ecBuildPanel(44+i, test, i ? 7 : 1, i, i);
                if (!panel || panel.canBecomeKeyWindow || panel.canBecomeMainWindow ||
                    panel.buttons.count != (i ? 3 : 1)) return 2;
                ecHoverToolbar(panel, i);
                panel.preview.image = ecHoverImage(pixels,2,1);
                if (!panel.preview.image || !NSEqualRects(panel.preview.frame, NSMakeRect(8,8,224,128))) return 3;
                for (NSButton *button in panel.buttons) {
                    if (NSIntersectsRect(button.frame, panel.caption.frame) ||
                        !NSContainsRect(panel.contentView.bounds,button.frame)) return 4;
                    [panel choose:button];
                    if (panel.clicked != button.tag) return 5;
                    panel.clicked = 0;
                }
                [panel retire:nil];
                [panel choose:panel.buttons.firstObject];
                if (panel.clicked || panel.preview.image || panel.isVisible || NSApp.keyWindow != key) return 6;
                [panel close];
            }
            return 0;
        } @catch (NSException *e) { return 7; }
    }
}
