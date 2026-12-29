// An existing search window is reusable. Order it out without closing the
// GPUI view or minimizing every other EaClip window.
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

static char searchTransition;

bool eaclip_ceabox_window(void *rawView, uint32_t operation) {
    if (!rawView || !NSThread.isMainThread || operation > 2) return false;
    @autoreleasepool {
        NSView *view = (__bridge NSView *)rawView;
        NSWindow *window = view.window;
        if (!window) return false;
        if (operation == 2) {
            // Only the initial press on this view's caption can start a drag.
            NSEvent *event = NSApp.currentEvent;
            if (event.window != window || event.type != NSEventTypeLeftMouseDown ||
                !window.visible || ![window isKeyWindow]) return false;
            [window performWindowDragWithEvent:event];
            return true;
        }
        // Ordering a window can synchronously deliver focus callbacks. Defer
        // until GPUI releases the app borrow, keeping only the latest request.
        NSObject *transition = [NSObject new];
        objc_setAssociatedObject(window, &searchTransition, transition, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        __weak NSView *owner = view;
        __weak NSWindow *destination = window;
        dispatch_async(dispatch_get_main_queue(), ^{
            NSWindow *w = destination;
            if (!w || owner.window != w || objc_getAssociatedObject(w, &searchTransition) != transition)
                return;
            objc_setAssociatedObject(w, &searchTransition, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
            if (operation == 1) {
                if ([w isMiniaturized]) [w deminiaturize:nil];
                [w makeKeyAndOrderFront:nil];
            } else {
                [w orderOut:nil];
            }
        });
        return true;
    }
}

// The settings picker only needs a snapshot when the user opens it. No
// window enumeration, Accessibility, paths or app icons. The sink copies
// both strings synchronously before this autorelease pool drains.
void eaclip_settings_running_apps(void *context,
    void (*emit)(void *, const uint8_t *, size_t, const uint8_t *, size_t)) {
    if (!NSThread.isMainThread || !context || !emit) return;
    @autoreleasepool {
        @try {
            for (NSRunningApplication *app in NSWorkspace.sharedWorkspace.runningApplications) {
                if (app.terminated || app.activationPolicy != NSApplicationActivationPolicyRegular)
                    continue;
                NSString *name = app.localizedName;
                NSString *identifier = app.bundleIdentifier;
                NSData *label = name.length <= 1024 ? [name dataUsingEncoding:NSUTF8StringEncoding] : nil;
                NSData *bundle = identifier.length <= 1024 ? [identifier dataUsingEncoding:NSUTF8StringEncoding] : nil;
                if (label.length || bundle.length)
                    emit(context, label.bytes, label.length, bundle.bytes, bundle.length);
            }
        } @catch (NSException *exception) {
            // A partial list still leaves history and manual input available.
        }
    }
}

// The list filter follows the last external app, even when clipboard capture
// is paused. No window titles, pasteboard, Accessibility or executable paths.
typedef void (*EaForegroundCallback)(uint32_t, const uint8_t *, size_t, const uint8_t *, size_t);
static id activationObserver;
static EaForegroundCallback foregroundCallback;

static void notifyExternalApp(NSRunningApplication *app) {
    @try {
        if (!foregroundCallback || !app || app.terminated || app.processIdentifier <= 0 ||
            app.processIdentifier == NSProcessInfo.processInfo.processIdentifier ||
            app.activationPolicy == NSApplicationActivationPolicyProhibited) return;
        NSString *name = app.localizedName;
        NSString *identifier = app.bundleIdentifier;
        NSData *label = name.length <= 1024 ? [name dataUsingEncoding:NSUTF8StringEncoding] : nil;
        NSData *bundle = identifier.length <= 1024 ? [identifier dataUsingEncoding:NSUTF8StringEncoding] : nil;
        foregroundCallback((uint32_t)app.processIdentifier, label.bytes, label.length, bundle.bytes, bundle.length);
    } @catch (NSException *exception) {}
}

void eaclip_observe_foreground(EaForegroundCallback callback) {
    if (!NSThread.isMainThread) return;
    @autoreleasepool {
        foregroundCallback = NULL;
        @try {
            NSWorkspace *workspace = NSWorkspace.sharedWorkspace;
            NSNotificationCenter *center = workspace.notificationCenter;
            if (activationObserver) [center removeObserver:activationObserver];
            activationObserver = nil;
            if (!callback) return;
            foregroundCallback = callback;
            activationObserver = [center addObserverForName:NSWorkspaceDidActivateApplicationNotification
                object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
                    notifyExternalApp(note.userInfo[NSWorkspaceApplicationKey]);
                }];
            notifyExternalApp(workspace.frontmostApplication);
        } @catch (NSException *exception) { foregroundCallback = NULL; }
    }
}

#ifdef EACLIP_CEABOX_SMOKE
// Standalone CI fixture. No desktop capture, clipboard operation or host.
int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(-5000,-5000,160,100)
            styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        window.alphaValue = 0;
        void *view = (__bridge void *)window.contentView;
        if (eaclip_ceabox_window(NULL,1) || eaclip_ceabox_window(view,3) ||
            eaclip_ceabox_window(view,2)) return 1;
        if (!eaclip_ceabox_window(view,1) || !eaclip_ceabox_window(view,0)) return 2;
        dispatch_async(dispatch_get_main_queue(), ^{
            if (window.visible || !eaclip_ceabox_window(view,1)) exit(3);
            dispatch_async(dispatch_get_main_queue(), ^{
                if (!window.visible || !eaclip_ceabox_window(view,0)) exit(4);
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (window.visible) exit(5);
                    [window close];
                    puts("Search window reopened and hid without closing its view");
                    exit(0);
                });
            });
        });
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 10*NSEC_PER_SEC),
                       dispatch_get_main_queue(), ^{ exit(6); });
        [NSApp run];
    }
    return 7;
}
#endif
