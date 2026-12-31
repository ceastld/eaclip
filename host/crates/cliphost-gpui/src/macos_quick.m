// No event tap, synthetic key or keyboard recording. Only the user's optional
// Option-grave shortcut and the commands of an active preview are registered.
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import "macos_quick.h"
#import "macos_quick_panel.h"
#include <unistd.h>

extern void *eaclip_queue_snapshot(int32_t pid);
extern void eaclip_queue_release(void *target);
extern int64_t eaclip_write_version(uint64_t scope);
static ECQuickSend sendQuick;
static bool english;
static uint64_t serial;
static uint64_t queueToken;
static uint32_t queueNext, queueTotal;
static bool queueBusy;

static const OSType signature = 0x45435150; // ECQP
static EventHandlerRef handler;
static EventHotKeyRef trigger;
enum { ECKeyNext = 1, ECKeyUp, ECKeyDown, ECKeyEscape, ECKeyArm, ECKeyDelete, ECKeyOne, ECKeyLast = ECKeyOne + 9 };
static const UInt32 commands[] = {
    kVK_UpArrow,kVK_DownArrow,kVK_Escape,kVK_ANSI_F,kVK_ANSI_D,
    kVK_ANSI_1,kVK_ANSI_2,kVK_ANSI_3,kVK_ANSI_4,kVK_ANSI_5,
    kVK_ANSI_6,kVK_ANSI_7,kVK_ANSI_8,kVK_ANSI_9,kVK_ANSI_0
};
static EventHotKeyRef temporary[ECKeyLast+1];
static const NSTimeInterval timeout = 30.;
static const NSTimeInterval releaseGrace = .035;
static const NSTimeInterval maxWaitAfterRelease = .35;

@interface ECQuickGesture : NSObject
@property uint64_t session, queue;
@property int64_t version;
@property int32_t pid;
@property void *target;
@property BOOL paste, ready, canArm, canDelete, armed, submitting, openingLink;
@property uint32_t count, selected;
@property NSInteger offset;
@property NSTimeInterval began, lastTick, optionUpAt, checked;
@property(strong) NSTimer *timer;
@end
@implementation ECQuickGesture
- (void)dealloc {
    if (_target) eaclip_queue_release(_target);
}
@end

static ECQuickGesture *active;
static void panelEvent(uint64_t session, uint32_t action, uint32_t index);
static void quickTick(ECQuickGesture *g);

static NSString *label(NSString *zh, NSString *en) { return english ? en : zh; }
#ifdef EACLIP_QUICK_INPUT_SMOKE
// The standalone smoke executable substitutes only external event sources.
static int32_t mockPID = 991;
static int64_t mockVersion = 42;
static NSTimeInterval mockNow = 100;
static NSEventModifierFlags mockFlags = NSEventModifierFlagOption;
static int errors;
static bool mockBound[ECKeyLast+1];
static void report(NSString *message) { errors++; }
static int32_t foreground(void) { return mockPID; }
static NSTimeInterval now(void) { return mockNow; }
static NSEventModifierFlags flags(void) { return mockFlags; }
#else
static void report(NSString *message) {
    if (!message.length) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSAlert *alert = [NSAlert new];
        alert.messageText = label(@"便捷粘贴", @"Quick Paste");
        alert.informativeText = message;
        [alert runModal];
    });
}
static int32_t foreground(void) {
    NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
    return !front || front.terminated ? 0 : front.processIdentifier;
}
static NSTimeInterval now(void) { return NSProcessInfo.processInfo.systemUptime; }
static NSEventModifierFlags flags(void) {
    return NSEvent.modifierFlags & (NSEventModifierFlagOption | NSEventModifierFlagCommand |
                                    NSEventModifierFlagShift | NSEventModifierFlagControl);
}
#endif

static void uninstallTemporary(void) {
    for (NSUInteger i = ECKeyUp; i <= ECKeyLast; ++i) {
#ifdef EACLIP_QUICK_INPUT_SMOKE
        mockBound[i] = false;
#else
        if (temporary[i]) UnregisterEventHotKey(temporary[i]);
        temporary[i] = NULL;
#endif
    }
}

static UInt32 eventBase(uint64_t identifier) {
    // A delayed event from a previous preview cannot address the current one.
    return ((UInt32)(identifier % 0x03ffffff) + 1) << 5;
}

static BOOL installTemporary(ECQuickGesture *g) {
    // Capture D from the start. A press before the list is visible (or
    // while deletion is disabled) cancels instead of leaking ⌥D + paste.
    for (UInt32 i = ECKeyUp; i <= ECKeyLast; ++i) {
        if (g.queue && i != ECKeyEscape) continue;
#ifdef EACLIP_QUICK_INPUT_SMOKE
        mockBound[i] = true;
#else
        EventHotKeyID key = {signature, eventBase(g.session) | i};
        if (RegisterEventHotKey(commands[i-ECKeyUp], optionKey, key, GetApplicationEventTarget(),
                                0, &temporary[i]) != noErr) {
            uninstallTemporary();
            return NO;
        }
#endif
    }
    return YES;
}

static void closePanel(ECQuickGesture *g) {
    if (active != g) return;
    uninstallTemporary();
    ec_quick_panel_close(g.session);
}

static void stop(ECQuickGesture *g, BOOL remember) {
    if (!g || active != g) return;
    [g.timer invalidate];
    g.timer = nil;
    active = nil;
    uninstallTemporary();
    ec_quick_panel_close(g.session);
    if (!g.queue && sendQuick) {
        sendQuick(g.session, remember && g.ready && !g.submitting ? ECQuickRemember : ECQuickCancel,
                  g.selected, g.version, NULL);
    }
}

void ec_quick_interrupt(void) {
    if (NSThread.isMainThread) stop(active, NO);
}

static void cancelByUser(ECQuickGesture *g) {
    if (!g || active != g || g.submitting) return;
    stop(g, YES);
    if (g.queue && g.queue == queueToken) ec_quick_queue_action(g.queue, true, NULL);
}

static BOOL valid(ECQuickGesture *g, BOOL checkBoard) {
    if (!g || g != active || now()-g.began >= timeout || !g.pid || foreground() != g.pid)
        return NO;
    if (g.queue != queueToken || queueBusy) return NO;
    if (checkBoard) {
        g.checked = now();
        if (eaclip_write_version(0) != g.version) return NO;
    }
    return active == g;
}

bool ec_quick_link_current(uint64_t session, uint32_t index, int64_t version) {
    if (!NSThread.isMainThread) return false;
    ECQuickGesture *g = active;
    return g && g.openingLink && g.submitting && !g.queue && g.session == session &&
        g.selected == index && g.version == version && valid(g, YES);
}

static void submit(ECQuickGesture *g, uint32_t action) {
    if (!g || active != g || g.submitting || !g.ready) return;
    if (!valid(g, YES) || g.selected >= g.count ||
        (action == ECQuickArm && (!g.canArm || !g.paste || g.queue)) ||
        (action == ECQuickDelete && (!g.canDelete || !g.paste || g.queue))) {
        stop(g, NO);
        return;
    }
    g.submitting = YES;
    g.armed = action == ECQuickArm;
    g.openingLink = action == ECQuickOpenLink;
    closePanel(g);
    if (active != g) return;
    if (g.queue) {
        void *target = g.target;
        g.target = NULL;
        stop(g, NO);
        ec_quick_queue_action(g.queue, false, target);
        return;
    }
    void *target = NULL;
    if (action == ECQuickPaste) {
        target = g.target;
        g.target = NULL;
    }
    if (!sendQuick(g.session, action, g.selected, g.version, target)) {
        stop(g, NO);
        report(label(@"操作已过期，请重试。",@"This selection expired. Try again."));
    }
}

static void preview(ECQuickGesture *g) {
    if (!g.queue && !sendQuick(g.session, ECQuickPreview, g.selected, g.version, NULL)) {
        stop(g, NO);
    }
}

static void panelEvent(uint64_t session, uint32_t action, uint32_t index) {
    ECQuickGesture *g = active;
    if (!g || g.session != session || g.submitting || !g.ready) return;
    if (action == ECQuickPanelCancel) { cancelByUser(g); return; }
    if (index >= g.count || !valid(g, NO)) { stop(g, NO); return; }
    if (action == ECQuickPanelPreviewFile || action == ECQuickPanelHideFile) {
        // An inline preview does not confirm a row or give up its original
        // target. Ignore a late click once Option has already been released.
        if (g.queue || g.selected != index || !valid(g, YES)) { stop(g, NO); return; }
        if (g.paste && (g.optionUpAt || flags() != NSEventModifierFlagOption)) {
            quickTick(g);
            return;
        }
        uint32_t command = action == ECQuickPanelPreviewFile ? ECQuickPreviewFile : ECQuickHideFile;
        if (!sendQuick(g.session, command, index, g.version, NULL)) stop(g, NO);
        return;
    }
    if (action == ECQuickPanelPin || action == ECQuickPanelOpenLink) {
        // These clicks consume the gesture even when Option was released between
        // drawing the button and the click. Never fall through to a paste.
        if (g.queue || g.selected != index ||
            (g.paste && (g.optionUpAt || flags() != NSEventModifierFlagOption))) {
            stop(g, NO);
            return;
        }
        if (g.target) { eaclip_queue_release(g.target); g.target = NULL; }
        submit(g, action == ECQuickPanelPin ? ECQuickPin : ECQuickOpenLink);
        return;
    }
    // Pointer delivery can race the first modifier poll. Keep the displayed
    // and accepted row identical, even during the Escape grace period.
    if (g.paste && (g.optionUpAt || flags() != NSEventModifierFlagOption)) {
        if (!ec_quick_panel_select(g.session, g.selected)) stop(g, NO);
        else quickTick(g);
        return;
    }
    g.selected = index;
    if (action == ECQuickPanelChanged || (action == ECQuickPanelConfirm && g.paste)) preview(g);
    else if (action == ECQuickPanelConfirm) submit(g, ECQuickCopy);
    else stop(g, NO);
}

static uint32_t stepIndex(uint32_t index, NSInteger delta, uint32_t count) {
    NSInteger n = count;
    return (uint32_t)(((NSInteger)index + delta % n + n) % n);
}

static void quickTick(ECQuickGesture *g) {
    if (!g || active != g) return;
    NSTimeInterval t = now();
    if (g.submitting) {
        // A successful write advances changeCount. The worker now checks the
        // final target and may be waiting for the target's AX response.
        if (t-g.began >= timeout) stop(g, NO);
        return;
    }
    if (!valid(g, t-g.checked >= .20) || (g.paste && t-g.lastTick > .75)) {
        stop(g, NO);
        return;
    }
    if (!g.paste) return;
    NSEventModifierFlags held = flags();
    if (held == NSEventModifierFlagOption && !g.optionUpAt) {
        g.lastTick = t;
        return;
    }
    if (held != 0) { stop(g, NO); return; }
    // A stalled run loop can discover a key-up much later than it happened.
    // Bound the delay from the last observed hold, not the first release poll.
    if (t-g.lastTick > maxWaitAfterRelease) { stop(g, NO); return; }
    if (!g.optionUpAt) g.optionUpAt = t;
    // Give an Escape queued immediately before key-up a chance to cancel.
    if (g.ready && t-g.optionUpAt >= releaseGrace) submit(g, ECQuickPaste);
}

void ec_quick_ready(uint64_t session, const uint8_t *bytes, size_t length,
                    uint32_t count, uint32_t selected, bool canArm, bool canDelete) {
    ECQuickGesture *g = active;
    if (!g || g.session != session || g.ready || g.submitting) return;
    if (!valid(g, YES) || !count || count > 256 || selected >= count ||
        !bytes || !length || length > 8*1024*1024) {
        stop(g, NO);
        return;
    }
    g.ready = YES;
    g.count = count;
    g.selected = stepIndex(selected, g.offset, count);
    g.canArm = canArm;
    // A quick tap may complete before storage returns. Never pop a stale
    // preview or dispatch a delayed paste after the short handoff timeout.
    quickTick(g);
    if (active != g || g.submitting || g.optionUpAt) return;
    if (!ec_quick_panel_show(session, bytes, length, english, g.paste, panelEvent)) {
        stop(g, NO);
        report(label(@"无法打开预览，请从历史中选择。",@"Preview unavailable. Use history to select an item."));
        return;
    }
    if (active != g || g.submitting) return;
    if (g.selected != selected && !ec_quick_panel_select(session,g.selected)) {
        stop(g, NO);
        return;
    }
    g.canDelete = g.paste && !g.queue && canDelete;
    preview(g);
}

void ec_quick_finish(uint64_t session, const uint8_t *error, size_t length) {
    ECQuickGesture *g = active;
    if (!g || g.session != session) return;
    stop(g, NO);
    if (length && error) {
        NSString *message = [[NSString alloc] initWithBytes:error length:length encoding:NSUTF8StringEncoding];
        report(message ?: label(@"未完成操作，请重试。", @"Could not complete the action. Try again."));
    }
}

void ec_quick_queue_sync(uint64_t token, uint32_t next, uint32_t total, bool busy) {
    queueToken = token;
    queueNext = next;
    queueTotal = total;
    queueBusy = busy;
    ECQuickGesture *g = active;
    if (g && !g.armed && (g.queue != token || busy)) stop(g, NO);
}

// Start on the actual trigger, before any background hop. Only the paste
// gesture takes an AX focus snapshot. The menu never sends a paste.
static void beginGesture(BOOL paste) {
    if (!sendQuick || !NSThread.isMainThread || active || queueBusy) return;
    if (paste && flags() != NSEventModifierFlagOption) return;
    if (!paste && queueToken) {
        report(label(@"请先完成或取消连续粘贴。也可以选择“复制下一项”。",
                     @"Finish or cancel the paste queue first, or choose Copy Next."));
        return;
    }
    int32_t pid = foreground();
    if (pid <= 0 || (paste && pid == getpid())) {
        if (paste) report(label(@"请先点选其他应用中的输入框。", @"Focus a field in another app first."));
        return;
    }
    ECQuickGesture *g = [ECQuickGesture new];
    g.session = ++serial;
    g.began = g.lastTick = g.checked = now();
    g.version = eaclip_write_version(0);
    if (g.version < 0) return;
    g.pid = pid;
    g.paste = paste;
    g.queue = queueToken;
    active = g;
    if (paste) {
        if (!installTemporary(g)) {
            stop(g, NO);
            report(label(@"预览操作键已被占用，本次未粘贴。请使用便捷复制。",
                         @"A preview shortcut is unavailable. Use Quick Copy instead."));
            return;
        }
        g.target = eaclip_queue_snapshot(pid);
        if (!g.target || !valid(g, YES)) { stop(g, NO); return; }
    }
#ifndef EACLIP_QUICK_INPUT_SMOKE
    __weak ECQuickGesture *owner = g;
    g.timer = [NSTimer timerWithTimeInterval:paste ? .02 : .18 repeats:YES block:^(NSTimer *t) {
        ECQuickGesture *current = owner;
        if (current && current == active) quickTick(current);
        else [t invalidate];
    }];
    [NSRunLoop.mainRunLoop addTimer:g.timer forMode:NSRunLoopCommonModes];
#endif
    if (g.queue) {
        NSString *progress = [NSString stringWithFormat:@"%u/%u", queueNext, queueTotal];
        NSDictionary *model = @{@"selected":@0, @"canArm":@NO, @"items":@[
            @{@"kind":@"queue", @"pinned":@NO, @"title":progress, @"preview":@""}]};
        NSData *data = [NSJSONSerialization dataWithJSONObject:model options:0 error:NULL];
        ec_quick_ready(g.session, data.bytes, data.length, 1, 0, false, false);
    } else if (!sendQuick(g.session, ECQuickStart, 0, g.version, NULL)) {
        stop(g, NO);
        report(label(@"剪贴板已变化或操作正忙。请重新选择。", @"Clipboard changed or busy. Try again."));
    }
}

static void useCommand(UInt32 code) {
#ifdef EACLIP_QUICK_INPUT_SMOKE
    if (code != ECKeyNext && (code > ECKeyLast || !mockBound[code])) return;
#endif
    ECQuickGesture *g = active;
    if (!g) {
        if (code == ECKeyNext) beginGesture(YES);
        return;
    }
    if (!g.paste || g.submitting) return;
    if (code == ECKeyEscape) { cancelByUser(g); return; }
    if (g.optionUpAt || flags() != NSEventModifierFlagOption || !valid(g, NO)) {
        stop(g, NO);
        return;
    }
    if (g.queue) return;
    if (code == ECKeyArm || code == ECKeyDelete) {
        if (g.ready) submit(g, code == ECKeyDelete ? ECQuickDelete : ECQuickArm);
        else stop(g, NO);
        return;
    }
    if (code < ECKeyNext || code > ECKeyLast) return;
    if (!g.ready) {
        if (code < ECKeyOne) g.offset += code == ECKeyUp ? -1 : 1;
        else stop(g, NO);
        return;
    }
    uint32_t next = code >= ECKeyOne ? code-ECKeyOne : stepIndex(g.selected, code == ECKeyUp ? -1 : 1, g.count);
    if (next >= g.count) { stop(g, NO); return; }
    if (next == g.selected) return;
    if (!ec_quick_panel_select(g.session,next)) { stop(g, NO); return; }
    g.selected = next;
    preview(g);
}

static OSStatus quickPressed(EventHandlerCallRef next, EventRef event, void *unused) {
    (void)next; (void)unused;
    EventHotKeyID key = {0};
    if (!trigger || GetEventParameter(event, kEventParamDirectObject, typeEventHotKeyID,
            NULL, sizeof(key), NULL, &key) != noErr || key.signature != signature)
        return eventNotHandledErr;
    UInt32 code = key.id & 31;
    if (key.id != ECKeyNext && (!active || eventBase(active.session) != (key.id & ~31u) ||
                            code < ECKeyUp || code > ECKeyLast || !temporary[code])) return noErr;
    if (GetEventKind(event) == kEventHotKeyPressed) useCommand(code);
    return noErr;
}

bool ec_quick_enable(bool enabled) {
    if (!NSThread.isMainThread || !sendQuick) return false;
    if (!enabled) {
        ec_quick_interrupt();
        if (trigger) UnregisterEventHotKey(trigger);
        if (handler) RemoveEventHandler(handler);
        trigger = NULL;
        handler = NULL;
        return true;
    }
    if (trigger) return true;
    EventTypeSpec press = {kEventClassKeyboard, kEventHotKeyPressed};
    EventHotKeyID key = {signature, ECKeyNext};
    if (InstallApplicationEventHandler(quickPressed, 1, &press, NULL, &handler) != noErr ||
        RegisterEventHotKey(kVK_ANSI_Grave, optionKey, key, GetApplicationEventTarget(), 0, &trigger) != noErr) {
        ec_quick_enable(false);
        report(label(@"快捷键正被其他应用使用。仍可从菜单栏选择便捷复制。",
                     @"This shortcut is unavailable. Quick Copy is still available from the menu bar."));
        return false;
    }
    return true;
}

void ec_quick_copy(void) {
    if (!NSThread.isMainThread) return;
    if (active) { ec_quick_interrupt(); return; }
    beginGesture(NO);
}

void ec_quick_language(bool en) {
    if (!NSThread.isMainThread || !sendQuick || english == en) return;
    english = en;
    ECQuickGesture *g = active;
    if (g && g.ready && !g.submitting) ec_quick_panel_language(g.session, en);
}

void ec_quick_install(ECQuickSend send, bool en) {
    if (!NSThread.isMainThread || sendQuick || !send) return;
    sendQuick = send;
    english = en;
#ifndef EACLIP_QUICK_INPUT_SMOKE
    NSNotificationCenter *workspace = NSWorkspace.sharedWorkspace.notificationCenter;
    for (NSString *name in @[NSWorkspaceWillSleepNotification,
                            NSWorkspaceSessionDidResignActiveNotification,
                            NSWorkspaceScreensDidSleepNotification,
                            NSWorkspaceActiveSpaceDidChangeNotification]) {
        [workspace addObserverForName:name object:nil queue:NSOperationQueue.mainQueue
                           usingBlock:^(NSNotification *note) { ec_quick_interrupt(); }];
    }
    [workspace addObserverForName:NSWorkspaceDidActivateApplicationNotification
                           object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
        ECQuickGesture *g = active;
        if (!g) return;
        NSRunningApplication *app = note.userInfo[NSWorkspaceApplicationKey];
        if (app.processIdentifier != g.pid) stop(g, NO);
    }];
    [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationWillTerminateNotification
        object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
            ec_quick_enable(false);
        }];
#endif
}

#ifdef EACLIP_QUICK_INPUT_SMOKE
#include <stdio.h>
// No global hotkey, general pasteboard, AX request, or visible window.
static unsigned starts, previews, copies, pastes, arms, deletes, remembers, cancels, steps, aborts;
static unsigned pins, links, fileRequests, fileHides;
static unsigned allocations, releases, opens, closes;
static uint64_t shown;
static bool shownEnglish;
static unsigned languageChanges;
static uint32_t row;
static char receiver;
int64_t eaclip_write_version(uint64_t scope) { return mockVersion; }
void *eaclip_queue_snapshot(int32_t pid) { ++allocations; return &receiver; }
void eaclip_queue_release(void *target) { if (target) ++releases; }
void ec_quick_queue_action(uint64_t token, bool cancel, void *target) {
    if (token != queueToken) abort();
    if (cancel) ++aborts;
    else if (target == &receiver) ++steps;
    eaclip_queue_release(target);
}
bool ec_quick_panel_show(uint64_t id, const uint8_t *bytes, size_t len,
                         bool en, bool paste, ECQuickPanelEvent event) {
    if (!id || !bytes || !len || shown || !event) return false;
    shown = id;
    shownEnglish = en;
    ++opens;
    return true;
}
void ec_quick_panel_language(uint64_t id, bool en) {
    if (!shown || shown != id) abort();
    shownEnglish = en;
    ++languageChanges;
}
void ec_quick_panel_close(uint64_t id) {
    if (shown == id) { ++closes; shown = 0; }
}
bool ec_quick_panel_select(uint64_t id, uint32_t index) {
    if (!shown || shown != id) return false;
    row = index;
    return true;
}
static bool deliver(uint64_t id, uint32_t action, uint32_t index, int64_t version, void *target) {
    if (!!target != (action == ECQuickPaste)) abort();
    eaclip_queue_release(target);
    switch (action) {
        case ECQuickStart: ++starts; break;
        case ECQuickCancel: ++cancels; break;
        case ECQuickRemember: ++remembers; break;
        case ECQuickPreview: ++previews; break;
        case ECQuickCopy: ++copies; row = index; break;
        case ECQuickPaste: ++pastes; row = index; break;
        case ECQuickArm: ++arms; row = index; break;
        case ECQuickDelete: ++deletes; row = index; break;
        case ECQuickPin: ++pins; row = index; break;
        case ECQuickOpenLink: ++links; row = index; break;
        case ECQuickPreviewFile: ++fileRequests; row = index; break;
        case ECQuickHideFile: ++fileHides; row = index; break;
        default: abort();
    }
    return true;
}
static void list(uint64_t id) {
    ec_quick_ready(id, (const uint8_t *)"{}", 2, 12, 1, true, true);
}
static void releaseOption(void) {
    mockFlags = 0;
    quickTick(active);
    mockNow += .05;
    quickTick(active);
}
static BOOL checkMaskInterrupt(void) {
    unsigned cancelled = cancels, copied = copies, pasted = pastes, remembered = remembers;
    for (int paste = 0; paste < 2; ++paste) {
        // Quick Copy can stay over EaClip's own settings, with no foreground
        // change to dismiss a preview when its privacy setting is changed.
        mockPID = getpid() + paste;
        for (int visible = 0; visible < 2; ++visible) {
            mockFlags = NSEventModifierFlagOption;
            if (paste) useCommand(ECKeyNext);
            else ec_quick_copy();
            uint64_t session = active.session;
            if (!session || shown) return NO;
            if (visible) {
                list(session);
                if (shown != session) return NO;
            }
            ec_quick_interrupt();
            ec_quick_interrupt();
            // Neither a late list nor a stale click or key-up may revive it.
            list(session);
            panelEvent(session, ECQuickPanelConfirm, 1);
            releaseOption();
            if (active || shown || mockBound[ECKeyDelete] || cancels != ++cancelled ||
                copies != copied || pastes != pasted || remembers != remembered) return NO;
        }
    }
    return YES;
}
int main(void) {
    @autoreleasepool {
        mockPID = getpid()+1;
        ec_quick_install(deliver, true);
        ec_quick_copy();
        if (mockBound[ECKeyDelete]) return 24;
        uint64_t first = active.session;
        ec_quick_language(false);
        list(first);
        if (shownEnglish || shown != first || languageChanges) return 30;
        panelEvent(first,1,3);
        ec_quick_language(true);
        ec_quick_language(true);
        if (!shownEnglish || shown != first || active.selected != 3 || languageChanges != 1 ||
            opens != 1 || closes || copies || pastes) return 31;
        panelEvent(first,2,3);
        panelEvent(first,2,5);
        if (pastes || copies != 1 || allocations || shown || row != 3) return 1;
        ec_quick_finish(first,NULL,0);
        useCommand(ECKeyNext);
        uint64_t second = active.session;
        useCommand(ECKeyUp);
        list(second);
        if (!shown || row != 0) return 2;
        useCommand(ECKeyUp);
        if (row != 11) return 3;
        useCommand(ECKeyOne+9);
        if (row != 9) return 4;
        void *target = active.target;
        ec_quick_language(false);
        if (shownEnglish || shown != second || active.selected != 9 || languageChanges != 2 ||
            !target || active.target != target || !mockBound[ECKeyDelete] || row != 9) return 32;
        panelEvent(first,2,0);
        panelEvent(second,2,9);
        if (pastes || !shown) return 17;
        mockFlags = 0;
        panelEvent(second,1,3);
        if (active.selected != 9 || row != 9 || pastes) return 18;
        releaseOption();
        releaseOption();
        if (shown || pastes != 1 || row != 9 || copies != 1) return 5;
        ec_quick_finish(second,NULL,0);

        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        list(active.session);
        useCommand(ECKeyEscape);
        releaseOption();
        if (active || pastes != 1 || remembers != 1) return 6;
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        uint64_t late = active.session;
        releaseOption();
        mockNow += .50;
        list(late);
        if (active || pastes != 1 || shown) return 7;
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        mockFlags = 0;
        mockNow += .50;
        list(active.session);
        if (active || pastes != 1 || shown) return 19;
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        uint64_t tap = active.session;
        releaseOption();
        list(tap);
        if (shown || pastes != 2 || row != 1) return 8;
        ec_quick_finish(tap,NULL,0);
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        list(active.session);
        mockPID++;
        releaseOption();
        if (pastes != 2 || active || shown) return 9;
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        list(active.session);
        mockVersion++;
        releaseOption();
        if (pastes != 2 || active || shown) return 10;
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        list(active.session);
        mockNow += 31;
        quickTick(active);
        if (pastes != 2 || active || shown) return 11;
        useCommand(ECKeyNext);
        list(active.session);
        useCommand(ECKeyDown);
        useCommand(ECKeyArm);
        if (!active.submitting || arms != 1 || row != 2 || shown) return 12;
        ec_quick_queue_sync(101,1,3,false);
        ec_quick_finish(active.session,NULL,0);
        useCommand(ECKeyNext);
        if (mockBound[ECKeyDelete]) return 25;
        ec_quick_language(true);
        if (!shownEnglish || shown != active.session || active.queue != 101 || queueNext != 1 ||
            queueTotal != 3 || steps || aborts || languageChanges != 3) return 33;
        releaseOption();
        if (steps != 1 || active || shown || pastes != 2) return 13;
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        useCommand(ECKeyEscape);
        if (aborts != 1 || steps != 1 || active || shown) return 14;
        useCommand(ECKeyNext);
        ec_quick_queue_sync(102,2,3,false);
        releaseOption();
        if (steps != 1 || active || shown) return 15;
        ec_quick_queue_sync(0,0,0,false);
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        useCommand(ECKeyDelete);
        if (active || deletes || mockBound[ECKeyDelete]) return 20;
        useCommand(ECKeyNext);
        ec_quick_ready(active.session,(const uint8_t *)"{}",2,12,1,true,false);
        useCommand(ECKeyDelete);
        if (active || deletes) return 21;
        useCommand(ECKeyNext);
        list(active.session);
        useCommand(ECKeyDown);
        useCommand(ECKeyDelete);
        useCommand(ECKeyDelete);
        releaseOption();
        if (!active.submitting || shown || row != 2 || deletes != 1 || pastes != 2 || copies != 1 ||
            mockBound[ECKeyDelete]) return 22;
        ec_quick_finish(active.session,NULL,0);
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        list(active.session);
        mockVersion++;
        useCommand(ECKeyDelete);
        if (active || shown || deletes != 1 || pastes != 2) return 23;
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        uint64_t pinSession = active.session;
        list(pinSession);
        panelEvent(pinSession, ECQuickPanelPin, active.selected);
        panelEvent(pinSession, ECQuickPanelPin, active.selected);
        releaseOption();
        if (!active.submitting || shown || active.target || pins != 1 || pastes != 2) return 28;
        ec_quick_finish(pinSession,NULL,0);
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        list(active.session);
        mockFlags = 0;
        panelEvent(active.session, ECQuickPanelPin, active.selected);
        releaseOption();
        if (active || shown || pins != 1 || pastes != 2) return 26;
        ec_quick_copy();
        list(active.session);
        panelEvent(pinSession, ECQuickPanelPin, active.selected);
        panelEvent(active.session, ECQuickPanelPin, active.selected);
        if (!active.submitting || shown || pins != 2 || copies != 1) return 27;
        ec_quick_finish(active.session,NULL,0);
        // A link consumes the held paste target without a copy, paste or
        // system URL open. The fake receiver observes only the row number.
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        uint64_t linkSession = active.session;
        list(linkSession);
        useCommand(ECKeyOne+2);
        if (ec_quick_link_current(linkSession,2,mockVersion)) return 34;
        panelEvent(linkSession,ECQuickPanelOpenLink,2);
        panelEvent(linkSession,ECQuickPanelOpenLink,2);
        releaseOption();
        if (shown || !active.submitting || active.target || row != 2 || links != 1 ||
            pastes != 2 || copies != 1 || !ec_quick_link_current(linkSession,2,mockVersion) ||
            ec_quick_link_current(linkSession,1,mockVersion) ||
            ec_quick_link_current(linkSession,2,mockVersion+1)) return 35;
        ++mockVersion;
        if (ec_quick_link_current(linkSession,2,mockVersion-1)) return 36;
        ec_quick_finish(linkSession,NULL,0);
        ec_quick_copy();
        list(active.session);
        panelEvent(linkSession,ECQuickPanelOpenLink,active.selected);
        if (links != 1 || !shown) return 37;
        panelEvent(active.session,ECQuickPanelOpenLink,active.selected);
        if (links != 2 || shown || copies != 1 || !active.submitting) return 38;
        ec_quick_finish(active.session,NULL,0);
        for (int late = 0; late < 3; ++late) {
            mockFlags = NSEventModifierFlagOption;
            useCommand(ECKeyNext);
            list(active.session);
            if (late == 0) mockFlags = 0;
            if (late == 1) ++mockVersion;
            panelEvent(active.session,ECQuickPanelOpenLink,active.selected + (late == 2));
            releaseOption();
            if (active || links != 2 || shown || pastes != 2 || copies != 1) return 39;
        }
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        uint64_t fileSession = active.session;
        list(fileSession);
        panelEvent(fileSession, ECQuickPanelPreviewFile, 1);
        if (!shown || active.submitting || !active.target || row != 1 || fileRequests != 1) return 41;
        releaseOption();
        if (shown || !active.submitting || active.target || row != 1 || pastes != 3) return 42;
        ec_quick_finish(fileSession,NULL,0);
        ec_quick_copy();
        list(active.session);
        panelEvent(fileSession, ECQuickPanelPreviewFile, 1);
        panelEvent(active.session, ECQuickPanelPreviewFile, 1);
        panelEvent(active.session, ECQuickPanelHideFile, 1);
        if (!shown || active.submitting || copies != 1 || fileRequests != 2 || fileHides != 1) return 43;
        panelEvent(active.session, ECQuickPanelConfirm, 1);
        if (shown || !active.submitting || row != 1 || copies != 2) return 44;
        ec_quick_finish(active.session,NULL,0);
        if (!checkMaskInterrupt()) return 40;
        if (opens != closes || allocations != releases || errors || !previews || !cancels) return 16;
        puts("Mask changes retired pending and visible Quick Copy and Paste sessions.");
        puts("Quick file preview kept the original copy and Option-release paste targets.");
        puts("Quick paste passed isolated focus, key-up, selection, cancellation, copy and FIFO checks");
        puts("Quick Paste language changes preserved gestures, selections and queue targets.");
        puts("Quick link clicks consumed the gesture and rejected stale sessions and pasteboards.");
    }
    return 0;
}
#endif
