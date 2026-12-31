// AppKit supplies screen-local point coordinates and applies native chrome to
// the clipboard NSWindow. GPUI retains the content view, layout and all input.
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <objc/runtime.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

typedef struct {
    double x, y, width, height;
    uint32_t screen;
} ECListFrame;
typedef struct {
    double x, y, width, height;
    uint8_t uuid[16];
} ECListArea;

static uint32_t ecScreenNumber(NSScreen *screen) {
    return [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
}

static NSRect ecWorkArea(NSScreen *screen) {
    return NSIntersectionRect(screen.frame,screen.visibleFrame);
}

bool eaclip_list_area(uint32_t display, ECListArea *out) {
    if (!NSThread.isMainThread || !out || !display) return false;
    @autoreleasepool {
        for (NSScreen *screen in NSScreen.screens) {
            if (ecScreenNumber(screen) != display) continue;
            NSRect work = ecWorkArea(screen);
            if (NSIsEmptyRect(work)) return false;
            *out = (ECListArea){ NSMinX(work) - NSMinX(screen.frame),
                NSMaxY(screen.frame) - NSMaxY(work), NSWidth(work), NSHeight(work), {0} };
            CFUUIDRef uuid = CGDisplayCreateUUIDFromDisplayID(display);
            if (uuid) {
                CFUUIDBytes bytes = CFUUIDGetUUIDBytes(uuid);
                memcpy(out->uuid,&bytes,sizeof(out->uuid));
                CFRelease(uuid);
            }
            return true;
        }
    }
    return false;
}

@interface ECListChrome : NSObject
@property BOOL pending, installed, collapsed, wantsCollapse, pinned;
@property NSSize expanded, minimum;
@property NSWindowLevel originalLevel;
@end
@implementation ECListChrome
@end
static char ecListChromeKey;

static BOOL ecCanResize(NSWindow *window) {
    return window && window.screen && !window.miniaturized && !window.inLiveResize &&
        !(window.styleMask & NSWindowStyleMaskFullScreen);
}

// GPUI's Mac hover flag follows key-window status. Only a hit on the
// frontmost window at this point should expand a background title bar.
// 0 = hold current state, 1 = outside, 2 = inside. Local points are for
// isolated window tests, which never warp the system cursor or post events.
uint8_t eaclip_list_pointer(void *rawView, bool fold, const double *localPoint) {
    if (!NSThread.isMainThread || !rawView) return 0;
    @autoreleasepool {
        NSView *view = (__bridge NSView *)rawView;
        NSWindow *window = view.window;
        if (!ecCanResize(window) || !window.visible || ![window isOnActiveSpace] ||
            window.attachedSheet || NSApp.modalWindow || NSEvent.pressedMouseButtons) return 0;
        ECListChrome *state = objc_getAssociatedObject(window,&ecListChromeKey);
        if (!state.installed || state.pending || state.collapsed != fold ||
            state.wantsCollapse != fold) return 0;
        NSRect frame = window.frame;
        NSPoint point = localPoint ? NSMakePoint(NSMinX(frame)+localPoint[0],
            NSMaxY(frame)-localPoint[1]) : NSEvent.mouseLocation;
        if (!NSPointInRect(point,frame)) {
            // Let the user grab the resize handles just outside the content.
            if (!fold && [window isKeyWindow] && NSPointInRect(point,NSInsetRect(frame,-6,-6))) return 0;
            return 1;
        }
        NSInteger top = [NSWindow windowNumberAtPoint:point belowWindowWithWindowNumber:0];
        if (top <= 0) return 0;
        return top == window.windowNumber ? 2 : 1;
    }
}

// GPUI's titlebar: None leaves the NSWindow fixed-size. Preserve the
// shared custom title bar and first responder when enabling edge resizing.
static void ecSetSharedChrome(NSWindow *window, BOOL fold) {
    NSWindowStyleMask style = window.styleMask | NSWindowStyleMaskMiniaturizable;
    style = fold ? style & ~NSWindowStyleMaskResizable : style | NSWindowStyleMaskResizable;
    if (window.styleMask != style) window.styleMask = style;
    [window standardWindowButton:NSWindowCloseButton].hidden = YES;
    [window standardWindowButton:NSWindowMiniaturizeButton].hidden = YES;
    [window standardWindowButton:NSWindowZoomButton].hidden = YES;
    window.titlebarAppearsTransparent = YES;
    window.titleVisibility = NSWindowTitleHidden;
}

// Only requested by independently resizable GPUI windows, never by menus
// or previews. Do not attach the clipboard's folding or level policy.
void eaclip_prepare_tool_window(void *rawView) {
    if (!NSThread.isMainThread || !rawView) return;
    __weak NSView *owner = (__bridge NSView *)rawView;
    __weak NSWindow *destination = owner.window;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSView *view = owner;
        NSWindow *window = destination;
        if (!view || !window || view.window != window || window.inLiveResize ||
            (window.styleMask & NSWindowStyleMaskFullScreen)) return;
        NSSize minimum = window.minSize;
        NSRect frame = window.frame;
        BOOL focused = window.firstResponder == view;
        ecSetSharedChrome(window, NO);
        window.minSize = minimum;
        if (!NSEqualRects(frame,window.frame)) [window setFrame:frame display:YES animate:NO];
        if (focused && window.firstResponder != view) [window makeFirstResponder:view];
    });
}

bool eaclip_tool_window_resizable(void *rawView) {
    if (!NSThread.isMainThread || !rawView) return false;
    NSWindow *window = ((__bridge NSView *)rawView).window;
    NSButton *zoom = [window standardWindowButton:NSWindowZoomButton];
    return (window.styleMask & NSWindowStyleMaskResizable) && (!zoom || zoom.hidden) &&
        window.titleVisibility == NSWindowTitleHidden && window.titlebarAppearsTransparent;
}

// Resizing can synchronously invoke the platform delegate. Never do this from
// inside a GPUI entity update, never retain a closed or replaced window.
static void ecScheduleChrome(NSView *view, ECListChrome *state) {
    if (state.pending) return;
    state.pending = YES;
    __weak NSWindow *weakWindow = view.window;
    __weak NSView *weakView = view;
    dispatch_async(dispatch_get_main_queue(), ^{
        state.pending = NO;
        NSWindow *window = weakWindow;
        if (!ecCanResize(window) || weakView.window != window ||
            objc_getAssociatedObject(window,&ecListChromeKey) != state) return;
        NSRect frame = window.frame, work = ecWorkArea(window.screen);
        if (NSIsEmptyRect(work)) return;
        BOOL fold = state.wantsCollapse;
        if (!state.installed) {
            state.originalLevel = window.level;
            state.minimum = window.minSize;
            state.expanded = frame.size;
        }
        if (!state.installed || fold != state.collapsed) {
            CGFloat top = NSMaxY(frame);
            if (fold) {
                state.expanded = frame.size;
                frame.size.height = 36;
                window.minSize = NSMakeSize(state.minimum.width,36);
            } else if (state.collapsed) {
                frame.size = state.expanded;
            }
            NSResponder *responder = window.firstResponder;
            ecSetSharedChrome(window, fold);
            window.minSize = fold ? NSMakeSize(state.minimum.width,36) : state.minimum;
            frame.size.width = MIN(frame.size.width,NSWidth(work));
            frame.size.height = MIN(frame.size.height,NSHeight(work));
            frame.origin.x = MAX(NSMinX(work),MIN(NSMinX(frame),NSMaxX(work)-NSWidth(frame)));
            frame.origin.y = MAX(NSMinY(work),MIN(top,NSMaxY(work))-NSHeight(frame));
            if (!NSEqualRects(window.frame,frame)) [window setFrame:frame display:YES animate:NO];
            if (responder == weakView && window.firstResponder != responder)
                [window makeFirstResponder:responder];
            state.collapsed = fold;
            state.installed = YES;
        }
        window.level = state.pinned ? NSFloatingWindowLevel : state.originalLevel;
    });
}

// Return only settled visible bounds. A temporary hide, live resize, zoom or
// full-screen transition is not a new default for the next application launch.
bool eaclip_list_frame(void *rawView, bool fold, bool pin, ECListFrame *out) {
    if (!NSThread.isMainThread || !rawView || !out) return false;
    @autoreleasepool {
        NSView *view = (__bridge NSView *)rawView;
        NSWindow *window = view.window;
        if (!window) return false;
        ECListChrome *state = objc_getAssociatedObject(window,&ecListChromeKey);
        if (!state) {
            state = [ECListChrome new];
            objc_setAssociatedObject(window,&ecListChromeKey,state,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        }
        state.wantsCollapse = fold;
        state.pinned = pin;
        if (!ecCanResize(window) || !window.visible) return false;
        if (!state.installed || state.collapsed != fold ||
            window.level != (pin ? NSFloatingWindowLevel : state.originalLevel)) {
            ecScheduleChrome(view,state);
            return false;
        }
        if (state.pending || (!fold && window.zoomed) ||
            ((window.styleMask & NSWindowStyleMaskResizable) != 0) == fold) return false;
        NSScreen *screen = window.screen;
        NSRect frame = window.frame;
        if (NSIsEmptyRect(frame) || NSIsEmptyRect(NSIntersectionRect(frame,screen.frame))) return false;
        *out = (ECListFrame){ NSMinX(frame) - NSMinX(screen.frame), NSMaxY(screen.frame) - NSMaxY(frame),
            NSWidth(frame), NSHeight(frame), ecScreenNumber(screen) };
        return out->screen != 0;
    }
}
