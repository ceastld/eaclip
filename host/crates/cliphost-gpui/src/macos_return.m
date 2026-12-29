// All state here belongs to AppKit's main thread. Only a one-shot AX snapshot
// crosses to the worker, after the original running application is frontmost.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

extern void *eaclip_list_snapshot(int32_t pid);
extern void eaclip_queue_release(void *snapshot);

enum { ECExpired, ECOpening, ECChoosing, ECReturning, ECArrived, ECSent };
enum { RulesOff, RulesOpening, RulesShown, RulesClosing, RulesInvalid };
typedef void (*ECInvalidate)(uint64_t);

@interface ECListReturn : NSObject
@property(nonatomic) uint64_t token;
@property(nonatomic) NSInteger version;
@property(nonatomic) NSTimeInterval deadline;
@property(nonatomic,strong) NSRunningApplication *app;
@property(nonatomic,weak) NSWindow *window;
@property(nonatomic,strong) NSWindow *rules;
@property(nonatomic) int rulesPhase;
@property(nonatomic) NSTimeInterval rulesDeadline;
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

// Permit exactly the sheet registered before beginSheet: and the short
// transitions between that sheet and its original parent. A different
// window, nested sheet or unrelated loss of focus retires the receiver.
static int rulesStep(int phase, BOOL timely, BOOL parentKey, BOOL sheetKey, BOOL attached, BOOL other) {
    if (other) return RulesInvalid;
    if (phase == RulesShown) return sheetKey && attached ? RulesShown : RulesInvalid;
    if (!timely) return RulesInvalid;
    if (phase == RulesOpening) return sheetKey && attached ? RulesShown : RulesOpening;
    if (phase == RulesClosing) return parentKey && !attached ? RulesOff : RulesClosing;
    return RulesInvalid;
}

static BOOL listKey(ECListReturn *s, NSWindow *window) {
    if (!window.visible || window.miniaturized || !NSApp.isActive) return NO;
    NSWindow *key = NSApp.keyWindow, *attached = window.attachedSheet;
    if (!s.rules) return key == window && !attached;
    BOOL other = (key && key != window && key != s.rules) ||
                 (attached && attached != s.rules) || s.rules.attachedSheet != nil;
    s.rulesPhase = rulesStep(s.rulesPhase, now() < s.rulesDeadline, key == window,
                             key == s.rules, attached == s.rules, other);
    if (s.rulesPhase == RulesOff) s.rules = nil;
    return s.rulesPhase != RulesInvalid;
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
                if (current.stage != ECChoosing) return;
                if ((current.window == note.object && current.rulesPhase != RulesOpening) ||
                    (current.rules == note.object && current.rulesPhase != RulesClosing)) ec_return_clear();
            }];
        [local addObserverForName:NSWindowDidBecomeKeyNotification object:nil
            queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
                if (current.stage == ECChoosing && current.rules &&
                    note.object != current.window && note.object != current.rules) ec_return_clear();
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
            BOOL key = listKey(s, window);
            // A foreground transition can briefly have no active application.
            // Only wait through that gap before a handoff, within the deadline.
            BOOL pending = (s.stage == ECOpening || s.stage == ECReturning) &&
                (!front || ([front isEqual:s.app] && !s.app.active));
            int next = pending ? s.stage : advance(s.stage,[front isEqual:NSRunningApplication.currentApplication],
                                                    [front isEqual:s.app] && s.app.active,key);
            if (!window || s.app.terminated || !next || now() >= s.deadline || current != s ||
                (s.rules && !AXIsProcessTrusted()) ||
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

// No new AX snapshot or extension of the original 90 second offer.
bool ec_return_rules_attach(uint64_t token, NSWindow *parent, NSWindow *sheet) {
    if (!token || !sheet || sheet == parent || ec_return_stage(token) != ECChoosing ||
        current.window != parent || current.rules || current.rulesDeadline > 0 || !AXIsProcessTrusted()) return false;
    current.rules = sheet;
    current.rulesPhase = RulesOpening;
    current.rulesDeadline = now() + 1.5;
    return true;
}

bool ec_return_rules_front(uint64_t token, NSWindow *sheet) {
    return token && ec_return_stage(token) == ECChoosing && current.rules == sheet &&
        current.rulesPhase == RulesShown && AXIsProcessTrusted();
}

bool ec_return_rules_leave(uint64_t token, NSWindow *sheet) {
    if (!ec_return_rules_front(token, sheet)) return false;
    current.rulesPhase = RulesClosing;
    current.rulesDeadline = now() + 1.5;
    return true;
}

bool ec_return_rules_restored(uint64_t token) {
    return token && ec_return_stage(token) == ECChoosing && !current.rules &&
        current.rulesDeadline > 0 && AXIsProcessTrusted();
}

// Run after preparation and only on an explicit user choice. Do not force
// activation, reopen documents or attempt to move the receiver's focus.
bool ec_return_activate(uint64_t token) {
    if (ec_return_stage(token) != ECChoosing || current.rules || !AXIsProcessTrusted()) return false;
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

bool ec_return_latest(uint64_t token) {
    return NSThread.isMainThread && token && token == serial;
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
        REQUIRE(rulesStep(RulesOpening,YES,NO,NO,YES,NO) == RulesOpening);
        REQUIRE(rulesStep(RulesOpening,YES,NO,YES,YES,NO) == RulesShown);
        REQUIRE(rulesStep(RulesShown,NO,NO,YES,YES,NO) == RulesShown);
        REQUIRE(rulesStep(RulesShown,YES,YES,NO,NO,NO) == RulesInvalid);
        REQUIRE(rulesStep(RulesClosing,YES,NO,YES,NO,NO) == RulesClosing);
        REQUIRE(rulesStep(RulesClosing,YES,YES,NO,NO,NO) == RulesOff);
        REQUIRE(rulesStep(RulesClosing,NO,YES,NO,NO,NO) == RulesInvalid);
        for (int phase=RulesOpening; phase<=RulesClosing; ++phase)
            REQUIRE(rulesStep(phase,YES,NO,YES,YES,YES) == RulesInvalid);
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
        serial = 12;
        REQUIRE(ec_return_latest(12) && !ec_return_latest(11) && !ec_return_latest(0));
        return 0;
    }
}
#endif
