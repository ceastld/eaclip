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
            NSWindowStyleMask style = window.styleMask | NSWindowStyleMaskMiniaturizable;
            style = fold ? style & ~NSWindowStyleMaskResizable : style | NSWindowStyleMaskResizable;
            NSResponder *responder = window.firstResponder;
            if (window.styleMask != style) window.styleMask = style;
            // The controls are drawn by the shared title bar.
            [window standardWindowButton:NSWindowCloseButton].hidden = YES;
            [window standardWindowButton:NSWindowMiniaturizeButton].hidden = YES;
            [window standardWindowButton:NSWindowZoomButton].hidden = YES;
            window.titlebarAppearsTransparent = YES;
            window.titleVisibility = NSWindowTitleHidden;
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
