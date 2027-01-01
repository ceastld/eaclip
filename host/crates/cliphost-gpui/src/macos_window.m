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

// Pick from the full screen frame so a pointer on the Dock or menu bar
// still names the correct screen. Do not activate a window to query it.
uint32_t eaclip_tool_pointer(double *local) {
    if (!NSThread.isMainThread) return 0;
    @autoreleasepool {
        NSPoint pointer = NSEvent.mouseLocation;
        for (NSScreen *screen in NSScreen.screens) {
            if (!NSPointInRect(pointer,screen.frame)) continue;
            if (local) {
                local[0] = pointer.x - NSMinX(screen.frame);
                local[1] = NSMaxY(screen.frame) - pointer.y;
            }
            return ecScreenNumber(screen);
        }
        return 0;
    }
}

uint32_t eaclip_pointer_display(void) {
    return eaclip_tool_pointer(NULL);
}

// GPUI adds the chosen screen's global origin itself. Convert AppKit's
// bottom-left coordinate system exactly once, retaining visible edge insets.
static bool ecLocalWorkArea(NSRect screen, NSRect visible, ECListArea *out) {
    NSRect work = NSIntersectionRect(screen,visible);
    if (!out || NSIsEmptyRect(work)) return false;
    *out = (ECListArea){ NSMinX(work) - NSMinX(screen),
        NSMaxY(screen) - NSMaxY(work), NSWidth(work), NSHeight(work), {0} };
    return true;
}

bool eaclip_list_area(uint32_t display, ECListArea *out) {
    if (!NSThread.isMainThread || !out || !display) return false;
    @autoreleasepool {
        for (NSScreen *screen in NSScreen.screens) {
            if (ecScreenNumber(screen) != display) continue;
            if (!ecLocalWorkArea(screen.frame,screen.visibleFrame,out)) return false;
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

// Retained tools can reopen on another screen. Apply one screen-local
// rectangle when presenting the window. Never resize inside a GPUI borrow.
static char ecToolPlacement;
bool eaclip_place_tool_window(void *rawView, const ECListFrame *requested) {
    if (!NSThread.isMainThread || !rawView) return false;
    __weak NSView *owner = (__bridge NSView *)rawView;
    __weak NSWindow *destination = owner.window;
    if (!destination) return false;
    if (!requested) {
        objc_setAssociatedObject(destination,&ecToolPlacement,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        return true;
    }
    if (!requested->screen) return false;
    ECListFrame frame = *requested;
    NSObject *ticket = [NSObject new];
    objc_setAssociatedObject(destination, &ecToolPlacement, ticket, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    dispatch_async(dispatch_get_main_queue(), ^{
        NSWindow *w = destination;
        if (!w || objc_getAssociatedObject(w,&ecToolPlacement) != ticket) return;
        objc_setAssociatedObject(w,&ecToolPlacement,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        if (owner.window != w) return;
        ECListChrome *chrome = objc_getAssociatedObject(w,&ecListChromeKey);
        if (w.inLiveResize || (!chrome.collapsed && w.zoomed) ||
            (w.styleMask & NSWindowStyleMaskFullScreen)) return;
        NSScreen *screen = nil;
        for (NSScreen *candidate in NSScreen.screens) {
            if (ecScreenNumber(candidate) == frame.screen) { screen = candidate; break; }
        }
        // A display may have disconnected since the request was queued.
        if (!screen) screen = NSScreen.mainScreen;
        if (!screen) return;
        NSRect work = ecWorkArea(screen);
        if (NSIsEmptyRect(work)) return;
        CGFloat width = MIN(NSWidth(work),MAX(w.minSize.width,frame.width));
        CGFloat height = MIN(NSHeight(work),MAX(w.minSize.height,frame.height));
        // When Show wakes a folded list, move its title bar first. The next
        // chrome pass restores the normal size from this same top edge.
        if (chrome.collapsed) height = NSHeight(w.frame);
        CGFloat x = NSMinX(screen.frame)+frame.x, y = NSMaxY(screen.frame)-frame.y-height;
        NSRect rect = NSMakeRect(MAX(NSMinX(work),MIN(x,NSMaxX(work)-width)),
                                 MAX(NSMinY(work),MIN(y,NSMaxY(work)-height)),width,height);
        if (!NSEqualRects(w.frame,rect)) [w setFrame:rect display:YES animate:NO];
    });
    return true;
}

bool eaclip_tool_window_resizable(void *rawView) {
    if (!NSThread.isMainThread || !rawView) return false;
    NSWindow *window = ((__bridge NSView *)rawView).window;
    NSButton *zoom = [window standardWindowButton:NSWindowZoomButton];
    return (window.styleMask & NSWindowStyleMaskResizable) && (!zoom || zoom.hidden) &&
        window.titleVisibility == NSWindowTitleHidden && window.titlebarAppearsTransparent;
}

// The item editor and LAN conversation share a single clipboard attachment.
// The GPUI owner ID is opaque. Both views must still belong to the same windows.
static __weak NSView *ecClipboardView;
static __weak NSWindow *ecClipboardWindow;
static uint64_t ecClipboardID;
static BOOL ecClipboardPresented;
static char ecEditorDockKey;
static char ecPreviousDockKey;

static NSRect ecEditorFrame(NSRect owner, NSRect work, NSSize minimum, CGFloat preferred,
                            NSRect manualOwner, NSRect manualEditor) {
    if (NSIsEmptyRect(work) || NSIsEmptyRect(owner)) return NSZeroRect;
    CGFloat gap = 6, right = NSMaxX(work) - NSMaxX(owner) - gap;
    CGFloat left = NSMinX(owner) - NSMinX(work) - gap;
    CGFloat width = MAX(preferred,minimum.width), height = NSHeight(owner);
    CGFloat x, top = NSMaxY(owner);
    if (!NSIsEmptyRect(manualOwner) && !NSIsEmptyRect(manualEditor)) {
        // Keep an explicit drag/resize relative to the same list edge.
        BOOL after = NSMinX(manualEditor) >= NSMaxX(manualOwner)-1;
        x = NSMinX(manualEditor) + (after ? NSMaxX(owner)-NSMaxX(manualOwner)
                                        : NSMinX(owner)-NSMinX(manualOwner));
        top += NSMaxY(manualEditor)-NSMaxY(manualOwner);
        width = NSWidth(manualEditor);
        height += NSHeight(manualEditor)-NSHeight(manualOwner);
    } else {
        BOOL after = right >= width || (left < width && right >= left);
        CGFloat room = after ? right : left;
        // If both sides are narrow, overlap only as much as the minimum
        // requires. Never displace the list or rewrite its persisted frame.
        width = MAX(minimum.width, MIN(width,room));
        x = after ? NSMaxX(owner)+gap : NSMinX(owner)-gap-width;
    }
    width = MIN(NSWidth(work),MAX(width,minimum.width));
    height = MIN(NSHeight(work),MAX(height,minimum.height));
    x = MAX(NSMinX(work),MIN(x,NSMaxX(work)-width));
    CGFloat y = MAX(NSMinY(work),MIN(top,NSMaxY(work))-height);
    return NSMakeRect(x,y,width,height);
}

@interface ECItemDock : NSObject
@property (weak) NSView *editorView, *ownerView;
@property (weak) NSWindow *editor, *owner;
@property uint64_t ownerID;
@property NSWindowLevel originalLevel;
@property BOOL pending, adjusting, retired, hiddenByOwner;
@property CGFloat preferred;
@property NSRect manualOwner, manualEditor, applied, lastOwner, lastWork;
- (void)schedule;
- (void)detach;
- (void)syncPresented:(BOOL)visible work:(NSRect)work;
@end

static __weak ECItemDock *ecItemDock;

@implementation ECItemDock
- (BOOL)current {
    return !_retired && ecItemDock == self && _ownerID == ecClipboardID &&
        _owner && _owner == ecClipboardWindow && _ownerView == ecClipboardView &&
        _ownerView.window == _owner && _editor && _editorView.window == _editor &&
        objc_getAssociatedObject(_editor,&ecEditorDockKey) == self;
}
- (void)detach {
    if (_retired) return;
    _retired = YES;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    NSWindow *editor = _editor;
    if (ecItemDock == self) ecItemDock = nil;
    if (editor && objc_getAssociatedObject(editor,&ecEditorDockKey) == self) {
        __weak NSView *weakView = _editorView;
        __weak NSWindow *weakEditor = editor;
        NSWindowLevel level = _originalLevel;
        objc_setAssociatedObject(editor,&ecEditorDockKey,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        // Detaching to open a copy-card edit must not leave the old pinned level.
        if (editor.level != level) dispatch_async(dispatch_get_main_queue(), ^{
            NSWindow *window = weakEditor;
            if (window && weakView.window == window && !objc_getAssociatedObject(window,&ecEditorDockKey))
                window.level = level;
        });
    }
}
- (void)closed:(NSNotification *)note {
    [self detach];
}
- (void)changed:(NSNotification *)note {
    if (![self current] || _adjusting) return;
    NSWindow *editor = _editor;
    if (note.object == editor && !NSIsEmptyRect(_applied) &&
        !editor.miniaturized && !editor.inLiveResize && !_hiddenByOwner &&
        !(editor.styleMask & NSWindowStyleMaskFullScreen) &&
        !NSEqualRects(_applied,editor.frame)) {
        _manualEditor = _applied = editor.frame;
        _manualOwner = _lastOwner = _owner.frame;
    }
    [self schedule];
}
- (void)schedule {
    if (_pending || _retired || _adjusting) return;
    _pending = YES;
    __weak ECItemDock *weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{
        ECItemDock *dock = weakSelf;
        dock.pending = NO;
        if (![dock current]) return;
        NSWindow *owner = dock.owner;
        BOOL visible = ecClipboardPresented && owner.visible && !owner.miniaturized;
        [dock syncPresented:visible work:ecWorkArea(owner.screen)];
    });
}
- (void)syncPresented:(BOOL)visible work:(NSRect)work {
    if (![self current]) return;
    NSWindow *editor = _editor, *owner = _owner;
    // Respect an editor minimized independently, live resizing, and system
    // transitions. Never promote a background window to the active Space.
    if (editor.miniaturized || editor.inLiveResize || [NSApp isHidden] ||
        (editor.styleMask & NSWindowStyleMaskFullScreen)) return;
    if (!visible) {
        if (editor.visible) {
            _hiddenByOwner = YES;
            [editor orderOut:nil];
        }
        return;
    }
    if (NSIsEmptyRect(work) || (owner.styleMask & NSWindowStyleMaskFullScreen)) return;
    NSWindowLevel level = MAX(_originalLevel,owner.level);
    if (editor.level != level) editor.level = level;
    if (![self current]) return;
    NSRect anchor = owner.frame;
    if (!NSEqualRects(anchor,_lastOwner) || !NSEqualRects(work,_lastWork)) {
        NSRect frame = ecEditorFrame(anchor,work,editor.minSize,_preferred,_manualOwner,_manualEditor);
        if (NSIsEmptyRect(frame)) return;
        _lastOwner = anchor;
        _lastWork = work;
        _adjusting = YES;
        @try {
            if (!NSEqualRects(editor.frame,frame)) [editor setFrame:frame display:YES animate:NO];
            _applied = editor.frame;
        } @finally {
            _adjusting = NO;
        }
    }
    if (_hiddenByOwner && [self current] && [owner isOnActiveSpace] && ![NSApp isHidden]) {
        _hiddenByOwner = NO;
        [editor orderFront:nil];
    }
}
@end

void eaclip_editor_owner(void *rawView, uint64_t ownerID, bool presented) {
    if (!NSThread.isMainThread || !rawView || !ownerID) return;
    NSView *view = (__bridge NSView *)rawView;
    NSWindow *window = view.window;
    if (!window) return;
    if (ownerID != ecClipboardID || view != ecClipboardView || window != ecClipboardWindow) {
        [ecItemDock detach];
        ecClipboardView = view;
        ecClipboardWindow = window;
        ecClipboardID = ownerID;
    }
    BOOL changed = ecClipboardPresented != presented;
    ecClipboardPresented = presented;
    ECItemDock *dock = ecItemDock;
    if (!dock) return;
    if (changed || ((window.miniaturized || !presented) && dock.editor.visible) ||
        (presented && !window.miniaturized &&
         (dock.hiddenByOwner || dock.editor.level != MAX(dock.originalLevel,window.level))))
        [dock schedule];
}

void eaclip_editor_dock(void *rawView, uint64_t ownerID) {
    if (!NSThread.isMainThread || !rawView) return;
    NSView *view = (__bridge NSView *)rawView;
    NSWindow *editor = view.window, *owner = ecClipboardWindow;
    if (!editor) return;
    ECItemDock *previous = objc_getAssociatedObject(editor,&ecEditorDockKey);
    if (!ownerID) {
        // Only release this particular tool. A queued close of the LAN pane
        // must never detach the item editor that has since taken its place.
        if (previous && previous.editorView == view) {
            [previous detach];
            // A retired binding has no observers or strong window references.
            // Its manual layout can be reused when this same pane reopens.
            objc_setAssociatedObject(editor,&ecPreviousDockKey,previous,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        }
        return;
    }
    if (ownerID != ecClipboardID || !owner || owner == editor ||
        ecClipboardView.window != owner) return;
    if (previous && [previous current] && previous.ownerID == ownerID && previous.editorView == view) {
        [previous schedule];
        return;
    }
    [previous detach];
    [ecItemDock detach];
    ECItemDock *saved = objc_getAssociatedObject(editor,&ecPreviousDockKey);
    objc_setAssociatedObject(editor,&ecPreviousDockKey,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    ECItemDock *dock = [ECItemDock new];
    dock.editorView = view;
    dock.editor = editor;
    dock.ownerView = ecClipboardView;
    dock.owner = owner;
    dock.ownerID = ownerID;
    dock.originalLevel = previous ? previous.originalLevel : editor.level;
    dock.preferred = NSWidth(editor.frame);
    if (saved.retired && saved.editorView == view && saved.editor == editor &&
        saved.ownerID == ownerID && saved.owner == owner && saved.ownerView == ecClipboardView) {
        dock.originalLevel = saved.originalLevel;
        if (NSEqualRects(editor.frame,saved.applied)) {
            dock.preferred = saved.preferred;
            dock.manualOwner = saved.manualOwner;
            dock.manualEditor = saved.manualEditor;
        }
    }
    objc_setAssociatedObject(editor,&ecEditorDockKey,dock,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    ecItemDock = dock;
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    for (NSWindow *window in @[owner,editor]) {
        [center addObserver:dock selector:@selector(closed:) name:NSWindowWillCloseNotification object:window];
        for (NSNotificationName event in @[NSWindowDidMoveNotification, NSWindowDidResizeNotification,
            NSWindowDidEndLiveResizeNotification, NSWindowDidChangeScreenNotification,
            NSWindowDidMiniaturizeNotification, NSWindowDidDeminiaturizeNotification,
            NSWindowDidExitFullScreenNotification]) {
            [center addObserver:dock selector:@selector(changed:) name:event object:window];
        }
    }
    [center addObserver:dock selector:@selector(changed:)
        name:NSApplicationDidChangeScreenParametersNotification object:nil];
    [center addObserver:dock selector:@selector(changed:) name:NSApplicationDidUnhideNotification object:nil];
    [dock schedule];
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
        // An old display or minimized frame must not replace the requested one.
        if (objc_getAssociatedObject(window,&ecToolPlacement)) return false;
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

#ifdef EACLIP_EDITOR_DOCK_SMOKE
#include <stdio.h>

// Use actual NSWindows and geometry notifications but simulate ordering:
// the test never shows a window, activates an application or posts input.
@interface ECOffscreenEditor : NSWindow
@property BOOL simulatedVisible;
@property NSUInteger restores, hides;
@end
@implementation ECOffscreenEditor
- (BOOL)isVisible { return _simulatedVisible; }
- (BOOL)isOnActiveSpace { return YES; }
- (void)orderOut:(id)sender { _simulatedVisible = NO; _hides++; }
- (void)orderFront:(id)sender { _simulatedVisible = YES; _restores++; }
@end

static ECOffscreenEditor *ecOffscreenEditor(NSRect frame) {
    ECOffscreenEditor *window = [[ECOffscreenEditor alloc] initWithContentRect:frame
        styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    window.minSize = NSMakeSize(320,250);
    return window;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        ECListArea local = {0};
        NSRect external = NSMakeRect(-1680,900,1680,1050);
        if (!ecLocalWorkArea(external,NSMakeRect(-1612,900,1612,1024),&local) ||
            local.x != 68 || local.y != 26 || local.width != 1612 || local.height != 1024 ||
            !ecLocalWorkArea(NSMakeRect(80,-900,1440,900),NSMakeRect(80,-844,1440,820),&local) ||
            local.x != 0 || local.y != 24 || local.width != 1440 || local.height != 820 ||
            ecLocalWorkArea(external,NSZeroRect,&local)) return 31;
        puts("GPUI tool windows converted external displays and Dock insets to screen-local work areas.");
        NSSize minimum = NSMakeSize(320,250);
        NSRect work = NSMakeRect(-1720,-610,1500,900);
        NSRect left = NSMakeRect(-1680,-400,400,580), right = NSMakeRect(-660,-400,400,580);
        NSRect a = ecEditorFrame(left,work,minimum,480,NSZeroRect,NSZeroRect);
        NSRect b = ecEditorFrame(right,work,minimum,480,NSZeroRect,NSZeroRect);
        if (NSMinX(a) != NSMaxX(left)+6 || NSMaxX(b) != NSMinX(right)-6 ||
            NSHeight(a) != NSHeight(left) || NSWidth(b) != 480 ||
            !NSContainsRect(work,a) || !NSContainsRect(work,b)) return 11;
        NSRect narrow = NSMakeRect(0,24,760,510);
        NSRect c = ecEditorFrame(NSMakeRect(170,-160,420,900),narrow,minimum,480,NSZeroRect,NSZeroRect);
        if (!NSContainsRect(narrow,c) || NSWidth(c) != 320 || NSHeight(c) != 510) return 12;
        NSRect tweaked = NSMakeRect(-1240,-370,450,530);
        NSRect moved = NSMakeRect(-1650,-360,430,600);
        NSRect follow = ecEditorFrame(moved,work,minimum,480,left,tweaked);
        if (NSMinX(follow) != -1180 || NSWidth(follow) != 450 ||
            NSMaxY(follow) != 220 || NSHeight(follow) != 550) return 13;

        ECOffscreenEditor *owner = ecOffscreenEditor(NSMakeRect(20,60,360,420));
        ECOffscreenEditor *tool = ecOffscreenEditor(NSMakeRect(200,70,440,330));
        void *listView = (__bridge void *)owner.contentView;
        void *editorView = (__bridge void *)tool.contentView;
        eaclip_editor_owner(listView,41,true);
        eaclip_editor_dock(editorView,42);
        eaclip_editor_dock(listView,41);
        if (ecItemDock) return 14;
        eaclip_editor_dock(editorView,41);
        ECItemDock *dock = ecItemDock;
        if (!dock || ![dock current] || !dock.pending) return 15;
        NSRect available = NSMakeRect(0,0,1900,1400);
        [dock syncPresented:YES work:available];
        if (NSMinX(tool.frame) != NSMaxX(owner.frame)+6 ||
            NSMaxY(tool.frame) != NSMaxY(owner.frame) || tool.visible || [tool isKeyWindow]) return 16;
        NSRect adjusted = tool.frame;
        adjusted.size.width = 390;
        adjusted.origin.x += 9;
        [tool setFrame:adjusted display:NO];
        [dock changed:[NSNotification notificationWithName:NSWindowDidResizeNotification object:tool]];
        NSRect next = owner.frame;
        next.origin.x += 36;
        next.size.height += 20;
        [owner setFrame:next display:NO];
        [dock syncPresented:YES work:available];
        if (NSMinX(tool.frame) != NSMinX(adjusted)+36 || NSWidth(tool.frame) != 390 ||
            NSHeight(tool.frame) != NSHeight(adjusted)+20) return 17;
        tool.simulatedVisible = YES;
        NSUInteger hides = tool.hides, restores = tool.restores;
        [dock syncPresented:NO work:available];
        [dock syncPresented:NO work:available];
        if (tool.visible || tool.hides != hides+1) return 18;
        [dock syncPresented:YES work:available];
        [dock syncPresented:YES work:available];
        if (!tool.visible || tool.restores != restores+1 || [tool isKeyWindow]) return 19;
        eaclip_editor_dock(editorView,0);
        [dock syncPresented:NO work:available];
        if (!dock.retired || ecItemDock || !tool.visible) return 20;
        eaclip_editor_dock(editorView,41);
        ECItemDock *second = ecItemDock;
        eaclip_editor_owner(listView,43,true);
        if (!second.retired || ecItemDock) return 21;
        eaclip_editor_dock(editorView,43);
        ECItemDock *last = ecItemDock;
        [NSNotificationCenter.defaultCenter postNotificationName:NSWindowWillCloseNotification object:tool];
        if (!last.retired || ecItemDock || [last current]) return 22;
        tool.simulatedVisible = NO;
        puts("Editor docking followed the clipboard without activation or stale callbacks offscreen.");

        ECOffscreenEditor *lan = ecOffscreenEditor(NSMakeRect(200,70,400,330));
        void *lanView = (__bridge void *)lan.contentView;
        eaclip_editor_dock(lanView,43);
        ECItemDock *chat = ecItemDock;
        [chat syncPresented:YES work:available];
        if (![chat current] || NSMinX(lan.frame) != NSMaxX(owner.frame)+6 ||
            NSHeight(lan.frame) != NSHeight(owner.frame) || NSWidth(lan.frame) != 400) return 32;
        NSRect manual = lan.frame;
        manual.origin.x += 10;
        manual.size.width += 50;
        [lan setFrame:manual display:NO];
        [chat changed:[NSNotification notificationWithName:NSWindowDidResizeNotification object:lan]];
        lan.simulatedVisible = YES;
        [chat syncPresented:NO work:available];
        if (lan.visible || !chat.hiddenByOwner) return 33;
        [chat syncPresented:YES work:available];
        if (!lan.visible || [lan isKeyWindow] || !NSEqualRects(lan.frame,manual)) return 34;
        [chat syncPresented:NO work:available];
        NSUInteger previousRestores = lan.restores;
        eaclip_editor_dock(lanView,0);
        eaclip_editor_dock(editorView,43);
        ECItemDock *replacement = ecItemDock;
        eaclip_editor_dock(lanView,0);
        [chat syncPresented:YES work:available];
        if (!chat.retired || ![replacement current] || lan.visible ||
            lan.restores != previousRestores) return 35;
        // Retargeting a reused editor to a notification detaches it. A
        // later LAN reopen preserves its manual offset without reactivation.
        eaclip_editor_dock(editorView,0);
        eaclip_editor_dock(lanView,43);
        ECItemDock *reopened = ecItemDock;
        eaclip_editor_dock(lanView,41);
        [reopened syncPresented:YES work:available];
        if (!replacement.retired || ![reopened current] || !NSEqualRects(lan.frame,manual) ||
            lan.visible || [lan isKeyWindow]) return 36;
        eaclip_editor_dock(lanView,0);
        if (ecItemDock || [reopened current]) return 37;
        puts("LAN and editor shared one clipboard dock without restoring a dismissed window.");
        return 0;
    }
}
#endif
