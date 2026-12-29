// All state here belongs to AppKit's main thread. Only a one-shot AX snapshot
// crosses to the worker, after the original running application is frontmost.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <QuartzCore/CALayer.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

extern void *eaclip_list_snapshot(int32_t pid);
extern void eaclip_queue_release(void *snapshot);

enum { ECExpired, ECOpening, ECChoosing, ECReturning, ECArrived, ECSent };
typedef void (*ECInvalidate)(uint64_t);

@interface ECListReturn : NSObject
@property(nonatomic) uint64_t token;
@property(nonatomic) NSInteger version;
@property(nonatomic) NSTimeInterval deadline;
@property(nonatomic,strong) NSRunningApplication *app;
@property(nonatomic,weak) NSWindow *window;
@property(nonatomic) ECInvalidate invalidate;
@property(nonatomic) void *receiver;
@property(nonatomic) int stage;
@end
@implementation ECListReturn
- (void)dealloc { if (_receiver) eaclip_queue_release(_receiver); }
@end

static ECListReturn *current;
static uint64_t serial;
static BOOL enabled;

static NSTimeInterval now(void) { return NSProcessInfo.processInfo.systemUptime; }

void ec_return_clear(void) {
    if (!NSThread.isMainThread || !current) return;
    ECListReturn *s = current;
    current = nil;
    if (s.invalidate) s.invalidate(s.token);
}

void ec_return_end(uint64_t token) {
    if (NSThread.isMainThread && token && current.token == token) ec_return_clear();
}

static BOOL allowed(int stage, BOOL list, BOOL target) {
    switch (stage) {
        case ECOpening: case ECReturning: return list || target;
        case ECChoosing: return list;
        case ECArrived: case ECSent: return target;
        default: return NO;
    }
}

static BOOL accepts(ECListReturn *s, NSRunningApplication *app) {
    return allowed(s.stage, [app isEqual:NSRunningApplication.currentApplication],
                   [app isEqual:s.app]);
}

static void observe(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSNotificationCenter *workspace = NSWorkspace.sharedWorkspace.notificationCenter;
        for (NSString *name in @[NSWorkspaceWillSleepNotification, NSWorkspaceScreensDidSleepNotification,
                                NSWorkspaceSessionDidResignActiveNotification, NSWorkspaceActiveSpaceDidChangeNotification]) {
            [workspace addObserverForName:name object:nil queue:NSOperationQueue.mainQueue
                usingBlock:^(NSNotification *note) { ec_return_clear(); }];
        }
        [workspace addObserverForName:NSWorkspaceDidActivateApplicationNotification object:nil
            queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
                if (current && !accepts(current,note.userInfo[NSWorkspaceApplicationKey])) ec_return_clear();
            }];
        NSNotificationCenter *local = NSNotificationCenter.defaultCenter;
        [local addObserverForName:NSWindowDidResignKeyNotification object:nil
            queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
                if (current.stage == ECChoosing && current.window == note.object) ec_return_clear();
            }];
        [local addObserverForName:NSApplicationWillTerminateNotification object:nil
            queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) { ec_return_clear(); }];
    });
}

// Only this explicit menu toggle can ask the OS for access. Nothing persists.
bool ec_return_enable(bool on) {
    if (!NSThread.isMainThread) return false;
    ec_return_clear();
    enabled = NO;
    if (!on) return true;
    if (!AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)@{(__bridge NSString *)kAXTrustedCheckOptionPrompt:@YES}))
        return false;
    observe();
    enabled = YES;
    return true;
}

uint64_t ec_return_capture(void) {
    if (!NSThread.isMainThread) return 0;
    ec_return_clear();
    if (!enabled || !AXIsProcessTrusted()) return 0;
    @autoreleasepool {
        @try {
            ECListReturn *s = [ECListReturn new];
            s.app = NSWorkspace.sharedWorkspace.frontmostApplication;
            if (!s.app || s.app.terminated || [s.app isEqual:NSRunningApplication.currentApplication]) return 0;
            NSPasteboard *board = NSPasteboard.generalPasteboard;
            if (!board) return 0;
            s.version = board.changeCount;
            s.receiver = eaclip_list_snapshot(s.app.processIdentifier);
            if (!s.receiver || ![s.app isEqual:NSWorkspace.sharedWorkspace.frontmostApplication]) return 0;
            s.token = ++serial;
            s.stage = ECOpening;
            s.deadline = now()+3;
            current = s;
            // A saturated or closed GPUI command channel must release the snapshot too.
            uint64_t token = s.token;
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 3*NSEC_PER_SEC), dispatch_get_main_queue(), ^{
                if (current.stage == ECOpening) ec_return_end(token);
            });
            return token;
        } @catch (NSException *exception) { return 0; }
    }
}

// Bind the actual GPUI content view, never a key window from another command.
size_t ec_return_bind(uint64_t token, void *view, ECInvalidate invalidate,
                      int64_t *version, uint8_t *name, size_t capacity) {
    if (!NSThread.isMainThread || !token || !view || !invalidate || !version || !name) return 0;
    ECListReturn *s = current;
    if (s.token != token || s.stage != ECOpening || s.invalidate || now() >= s.deadline ||
        ![s.app isEqual:NSWorkspace.sharedWorkspace.frontmostApplication]) return 0;
    s.window = ((__bridge NSView *)view).window;
    NSData *data = [s.app.localizedName dataUsingEncoding:NSUTF8StringEncoding];
    if (!s.window || !data.length || data.length > capacity) return 0;
    [data getBytes:name length:data.length];
    *version = s.version;
    s.invalidate = invalidate;
    return data.length;
}

static int advance(int stage, BOOL list, BOOL target, BOOL key) {
    if (!allowed(stage,list,target)) return ECExpired;
    if (stage == ECOpening && list && key) return ECChoosing;
    if (stage == ECChoosing && !key) return ECExpired;
    if (stage == ECReturning && target) return ECArrived;
    return stage;
}

int ec_return_stage(uint64_t token) {
    if (!NSThread.isMainThread || !token || token != current.token) return ECExpired;
    @autoreleasepool {
        @try {
            ECListReturn *s = current;
            NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
            NSWindow *window = s.window;
            BOOL key = window.visible && !window.miniaturized && NSApp.keyWindow == window &&
                !window.attachedSheet && NSApp.isActive;
            // A foreground transition can briefly have no active application.
            // Only wait through that gap before a handoff, within the deadline.
            BOOL pending = (s.stage == ECOpening || s.stage == ECReturning) &&
                (!front || ([front isEqual:s.app] && !s.app.active));
            int next = pending ? s.stage : advance(s.stage,[front isEqual:NSRunningApplication.currentApplication],
                                                    [front isEqual:s.app] && s.app.active,key);
            if (!window || s.app.terminated || !next || now() >= s.deadline || current != s ||
                (s.stage < ECSent && NSPasteboard.generalPasteboard.changeCount != s.version)) {
                ec_return_end(token);
                return ECExpired;
            }
            if (next != s.stage) s.deadline = now() + (next == ECChoosing ? 90 : 10);
            s.stage = next;
            return next;
        } @catch (NSException *exception) { ec_return_end(token); return ECExpired; }
    }
}

// Run after preparation and only on an explicit user choice. Do not force
// activation, reopen documents or attempt to move the receiver's focus.
bool ec_return_activate(uint64_t token) {
    if (ec_return_stage(token) != ECChoosing) return false;
    @try {
        ECListReturn *s = current;
        s.stage = ECReturning;
        s.deadline = now()+1.5;
        if ([s.app activateWithOptions:0] && current == s) return true;
    } @catch (NSException *exception) {}
    ec_return_end(token);
    return false;
}

static void *handoff(uint64_t token) {
    if (!token || current.token != token || current.stage != ECArrived) return NULL;
    void *snapshot = current.receiver;
    current.receiver = NULL;
    current.stage = ECSent;
    return snapshot;
}

void *ec_return_take(uint64_t token) {
    return ec_return_stage(token) == ECArrived ? handoff(token) : NULL;
}

// GPUI's toast placement currently requires a Windows handle. Report a
// failed attempt without making the list or an alert the key window.
static NSPanel *notice;
static NSPanel *errorPanel(NSString *message) {
    NSPanel *panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,370,88)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    panel.hidesOnDeactivate = NO;
    panel.ignoresMouseEvents = YES;
    panel.restorable = NO;
    panel.releasedWhenClosed = NO;
    panel.level = NSFloatingWindowLevel;
    panel.hasShadow = YES;
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    NSVisualEffectView *view = [[NSVisualEffectView alloc] initWithFrame:panel.contentView.bounds];
    view.material = NSVisualEffectMaterialPopover;
    view.state = NSVisualEffectStateActive;
    view.wantsLayer = YES;
    view.layer.cornerRadius = 12;
    view.layer.masksToBounds = YES;
    NSTextField *text = [NSTextField wrappingLabelWithString:message];
    text.frame = NSInsetRect(view.bounds,15,10);
    text.font = [NSFont systemFontOfSize:13];
    [view addSubview:text];
    panel.contentView = view;
    return panel;
}

void ec_return_error(uint64_t token, const uint8_t *bytes, size_t len) {
    if (!NSThread.isMainThread || token != serial || !bytes || !len || len > 4096) return;
    @autoreleasepool {
        @try {
            NSString *message = [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
            NSScreen *screen = NSScreen.mainScreen;
            if (!message.length || !screen) return;
            [notice orderOut:nil];
            NSPanel *panel = errorPanel(message);
            notice = panel;
            NSRect area = screen.visibleFrame;
            [panel setFrameOrigin:NSMakePoint(NSMidX(area)-NSWidth(panel.frame)/2,NSMinY(area)+46)];
            [panel orderFrontRegardless];
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 5*NSEC_PER_SEC),dispatch_get_main_queue(),^{
                if (notice == panel) { [panel orderOut:nil]; notice = nil; }
            });
        } @catch (NSException *exception) {}
    }
}

#ifdef EACLIP_RETURN_SMOKE
// No app activation, AX query, board read or input. Exercise real ownership
// transitions with synthetic observations and a stand-in retained receiver.
static int receiver, releases, cancellations;
static uint64_t cancelled;
void *eaclip_list_snapshot(int32_t pid) { abort(); }
void eaclip_queue_release(void *p) { if (p != &receiver) abort(); ++releases; }
static void cancel(uint64_t token) { cancelled = token; ++cancellations; }
static void fixture(uint64_t token) {
    current = [ECListReturn new];
    current.token = token;
    current.receiver = &receiver;
    current.invalidate = cancel;
    current.stage = ECOpening;
}
#define REQUIRE(test) do { if (!(test)) { fprintf(stderr, "Return check failed at %d\n",__LINE__); return 1; } } while (0)
int main(void) {
    @autoreleasepool {
        REQUIRE(ec_return_capture() == 0);
        fixture(11);
        REQUIRE(!handoff(11));
        REQUIRE(advance(ECOpening,NO,YES,NO) == ECOpening);
        REQUIRE(advance(ECOpening,YES,NO,NO) == ECOpening);
        current.stage = advance(ECOpening,YES,NO,YES);
        REQUIRE(current.stage == ECChoosing && !handoff(11));
        REQUIRE(!advance(ECChoosing,YES,NO,NO));
        REQUIRE(!advance(ECChoosing,NO,YES,NO));
        for (int i=ECOpening; i<=ECSent; ++i) REQUIRE(!advance(i,NO,NO,NO));
        ec_return_end(10);
        REQUIRE(current && !cancelled && !releases);
        ec_return_end(11);
        REQUIRE(!current && cancelled == 11 && releases == 1);
        fixture(12);
        current.stage = advance(ECReturning,YES,NO,NO);
        REQUIRE(current.stage == ECReturning && !handoff(12));
        current.stage = advance(ECReturning,NO,YES,NO);
        REQUIRE(current.stage == ECArrived && !handoff(11));
        REQUIRE(handoff(12) == &receiver && !handoff(12));
        REQUIRE(advance(ECSent,NO,YES,NO) == ECSent && !advance(ECSent,YES,NO,YES));
        ec_return_end(12);
        ec_return_end(12);
        REQUIRE(cancelled == 12 && cancellations == 2 && releases == 1);
        eaclip_queue_release(&receiver);
        REQUIRE(releases == 2);
        [NSApplication sharedApplication];
        NSPanel *panel = errorPanel(@"回贴未完成\n目标已变化。");
        REQUIRE(panel && !panel.visible && panel.ignoresMouseEvents && !panel.hidesOnDeactivate &&
            (panel.styleMask & NSWindowStyleMaskNonactivatingPanel) && !panel.restorable);
        return 0;
    }
}
#endif
