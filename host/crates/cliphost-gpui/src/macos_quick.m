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
static ECQuickKeys readQuickKeys;
static bool english;
static uint64_t serial;
static uint64_t queueToken;
static uint32_t queueNext, queueTotal;
static bool queueBusy;

static const OSType signature = 0x45435150; // ECQP
static EventHandlerRef handler;
static EventHotKeyRef trigger;
enum { ECKeyNext = 1, ECKeyUp, ECKeyDown, ECKeyEscape, ECKeyArm, ECKeyDelete,
       ECKeyPreviousAlias, ECKeyNextAlias, ECKeyPrimary, ECKeySecondary, ECKeyOne, ECKeyLast = ECKeyOne + 9 };
_Static_assert(ECKeyLast < 32, "Temporary commands must fit in the event ID");
static const UInt32 digits[] = {
    kVK_ANSI_1,kVK_ANSI_2,kVK_ANSI_3,kVK_ANSI_4,kVK_ANSI_5,
    kVK_ANSI_6,kVK_ANSI_7,kVK_ANSI_8,kVK_ANSI_9,kVK_ANSI_0
};
static EventHotKeyRef temporary[ECKeyLast+1];
static const NSTimeInterval timeout = 30.;
static const NSTimeInterval releaseGrace = .035;
// A tap uses the existing single-step path, without reading the other rows.
static const NSTimeInterval queueHold = .12;
static const NSTimeInterval maxWaitAfterRelease = .35;

@interface ECQuickGesture : NSObject
@property uint64_t session, queue;
@property uint64_t keySnapshot;
@property int64_t version;
@property int32_t pid;
@property void *target;
@property BOOL paste, requested, ready, canArm, canDelete, armed, submitting, openingLink;
@property uint32_t count, selected, actionSlot, rowAction;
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
static UInt32 mockCode[ECKeyLast+1], mockConflict = UINT32_MAX;
static uint64_t mockKeys = 'D' | ('F' << 8) | ('Q' << 16) | (0x28u << 24);
static uint64_t fixtureKeys(void) { return mockKeys; }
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

// WPF VKs are not Carbon key codes. In particular Carbon A is zero.
static UInt32 physicalKey(uint8_t vk) {
    static const UInt32 letters[] = {
        kVK_ANSI_A,kVK_ANSI_B,kVK_ANSI_C,kVK_ANSI_D,kVK_ANSI_E,kVK_ANSI_F,
        kVK_ANSI_G,kVK_ANSI_H,kVK_ANSI_I,kVK_ANSI_J,kVK_ANSI_K,kVK_ANSI_L,
        kVK_ANSI_M,kVK_ANSI_N,kVK_ANSI_O,kVK_ANSI_P,kVK_ANSI_Q,kVK_ANSI_R,
        kVK_ANSI_S,kVK_ANSI_T,kVK_ANSI_U,kVK_ANSI_V,kVK_ANSI_W,kVK_ANSI_X,
        kVK_ANSI_Y,kVK_ANSI_Z
    };
    static const UInt32 functions[] = {
        kVK_F1,kVK_F2,kVK_F3,kVK_F4,kVK_F5,kVK_F6,kVK_F7,kVK_F8,kVK_F9,kVK_F10,
        kVK_F11,kVK_F12,kVK_F13,kVK_F14,kVK_F15,kVK_F16,kVK_F17,kVK_F18,kVK_F19,kVK_F20
    };
    if (vk >= 'A' && vk <= 'Z') return letters[vk - 'A'];
    if (vk >= 0x70 && vk <= 0x83) return functions[vk - 0x70];
    return UINT32_MAX;
}

// Called synchronously by the focused settings recorder only. GPUI reports
// the layout character, whereas Carbon registers a physical ANSI position.
static uint8_t letterAt(UInt32 code) {
    for (uint8_t vk = 'A'; vk <= 'Z'; ++vk)
        if (physicalKey(vk) == code) return vk;
    return 0;
}

uint8_t ec_quick_record_letter(void) {
    if (!NSThread.isMainThread) return 0;
    NSEvent *event = NSApp.currentEvent;
    return event.type == NSEventTypeKeyDown && !event.isARepeat && !flags() ? letterAt(event.keyCode) : 0;
}

bool ec_quick_check_key(uint8_t vk) {
    if (!NSThread.isMainThread) return false;
    if (!vk || vk == 0x26 || vk == 0x28) return true;
    UInt32 code = physicalKey(vk);
    if (code == UINT32_MAX || active.paste) return false;
#ifdef EACLIP_QUICK_INPUT_SMOKE
    return code != mockConflict;
#else
    // ID zero can never address a session, even if the event arrives late.
    EventHotKeyRef probe = NULL;
    EventHotKeyID key = {signature, 0};
    if (RegisterEventHotKey(code, optionKey, key, GetApplicationEventTarget(), 0, &probe) != noErr)
        return false;
    return UnregisterEventHotKey(probe) == noErr;
#endif
}

static BOOL installTemporary(ECQuickGesture *g) {
    UInt32 commands[ECKeyLast + 1] = {
        [ECKeyUp] = kVK_UpArrow, [ECKeyDown] = kVK_DownArrow, [ECKeyEscape] = kVK_Escape
    };
    g.keySnapshot = readQuickKeys();
    if (g.keySnapshot == UINT64_MAX) return NO;
    const UInt32 slots[] = {ECKeyDelete, ECKeyArm, ECKeyPreviousAlias, ECKeyNextAlias,
                            ECKeyPrimary, ECKeySecondary};
    const NSUInteger count = sizeof(slots) / sizeof(slots[0]);
    for (NSUInteger index = 0; index < count; ++index) {
        uint8_t vk = (uint8_t)(g.keySnapshot >> (8 * index));
        if (!vk || (index == 2 && vk == 0x26) || (index == 3 && vk == 0x28)) {
            commands[slots[index]] = UINT32_MAX;
            continue;
        }
        UInt32 code = physicalKey(vk);
        if (code == UINT32_MAX) return NO;
        for (NSUInteger j = 0; j < index; ++j)
            if (commands[slots[j]] == code) return NO;
        commands[slots[index]] = code;
    }
    // Disabled D/F still cancel the gesture instead of leaking a literal
    // Option chord followed by a paste. Never shadow another assignment.
    for (NSUInteger index = 0; index < 2; ++index) {
        if (commands[slots[index]] != UINT32_MAX) continue;
        UInt32 guard = index == 0 ? kVK_ANSI_D : kVK_ANSI_F;
        BOOL taken = NO;
        for (NSUInteger j = 0; j < count; ++j) taken |= commands[slots[j]] == guard;
        if (!taken) commands[slots[index]] = guard;
    }
    for (UInt32 i = ECKeyOne; i <= ECKeyLast; ++i) commands[i] = digits[i - ECKeyOne];
    for (UInt32 i = ECKeyUp; i <= ECKeyLast; ++i) {
        if (commands[i] == UINT32_MAX) continue;
#ifdef EACLIP_QUICK_INPUT_SMOKE
        if (commands[i] == mockConflict) { uninstallTemporary(); return NO; }
        mockCode[i] = commands[i];
        mockBound[i] = true;
#else
        EventHotKeyID key = {signature, eventBase(g.session) | i};
        if (RegisterEventHotKey(commands[i], optionKey, key, GetApplicationEventTarget(),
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
    if (g.requested && sendQuick) {
        BOOL rememberRow = remember && !g.queue && g.ready && !g.submitting;
        sendQuick(g.session, rememberRow ? ECQuickRemember : ECQuickCancel,
                  g.selected, g.version, g.queue, NULL);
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
        if (g.paste) {
            uint64_t current = readQuickKeys();
            // A temporary lock owner must not spuriously cancel a gesture.
            // The worker compares the original generation before every write.
            if (current != UINT64_MAX && current != g.keySnapshot) return NO;
        }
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
        (g.queue && (action != ECQuickPaste || !g.target)) ||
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
    void *target = NULL;
    if (action == ECQuickPaste) {
        target = g.target;
        g.target = NULL;
    }
    if (!sendQuick(g.session, action, g.selected, g.version, g.queue, target)) {
        stop(g, NO);
        report(label(@"操作已过期，请重试。",@"This selection expired. Try again."));
    }
}

// Both a button and a release use the same checked worker command. Never
// pass the receiver to a row action, even if the worker rejects the request.
static void submitRowAction(ECQuickGesture *g, uint32_t action) {
    uint32_t command;
    switch (action) {
        case ECQuickRowPin: command = ECQuickPin; break;
        case ECQuickRowLink: command = ECQuickOpenLink; break;
        case ECQuickRowReveal: command = ECQuickReveal; break;
        default: stop(g, NO); return;
    }
    if (g.target) { eaclip_queue_release(g.target); g.target = NULL; }
    submit(g, command);
}

static void preview(ECQuickGesture *g) {
    if (!sendQuick(g.session, ECQuickPreview, g.selected, g.version, g.queue, NULL)) {
        stop(g, NO);
    }
}

static void panelEvent(uint64_t session, uint32_t action, uint32_t index) {
    ECQuickGesture *g = active;
    if (!g || g.session != session || g.submitting || !g.ready) return;
    if (action == ECQuickPanelCancel) { cancelByUser(g); return; }
    if (g.actionSlot || index >= g.count || !valid(g, NO)) { stop(g, NO); return; }
    if (action == ECQuickPanelPreviewFile || action == ECQuickPanelHideFile) {
        // An inline preview does not confirm a row or give up its original
        // target. Ignore a late click once Option has already been released.
        if (g.queue || g.selected != index || !valid(g, YES)) { stop(g, NO); return; }
        if (g.paste && (g.optionUpAt || flags() != NSEventModifierFlagOption)) {
            quickTick(g);
            return;
        }
        uint32_t command = action == ECQuickPanelPreviewFile ? ECQuickPreviewFile : ECQuickHideFile;
        if (!sendQuick(g.session, command, index, g.version, 0, NULL)) stop(g, NO);
        return;
    }
    if (action == ECQuickPanelPin || action == ECQuickPanelOpenLink || action == ECQuickPanelReveal) {
        // These clicks consume the gesture even when Option was released between
        // drawing the button and the click. Never fall through to a paste.
        if (g.queue || g.selected != index ||
            (g.paste && (g.optionUpAt || flags() != NSEventModifierFlagOption))) {
            stop(g, NO);
            return;
        }
        submitRowAction(g, action == ECQuickPanelPin ? ECQuickRowPin :
                           action == ECQuickPanelOpenLink ? ECQuickRowLink : ECQuickRowReveal);
        return;
    }
    // Pointer delivery can race the first modifier poll. Keep the displayed
    // and accepted row identical, even during the Escape grace period.
    if (g.paste && (g.optionUpAt || flags() != NSEventModifierFlagOption)) {
        // A queued click can arrive after Option-up. Never consume the head
        // if the panel and the original candidate no longer agree.
        if ((g.queue && index != g.selected) || !ec_quick_panel_select(g.session, g.selected))
            stop(g, NO);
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

static void requestList(ECQuickGesture *g) {
    if (g.requested || g.submitting || active != g) return;
    if (!valid(g, YES)) { stop(g, NO); return; }
    g.requested = YES;
    if (!sendQuick(g.session, ECQuickStart, 0, g.version, g.queue, NULL)) {
        stop(g, NO);
        report(label(@"剪贴板已变化或操作正忙。请重新选择。", @"Clipboard changed or busy. Try again."));
    }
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
        if (g.queue && !g.requested && t-g.began >= queueHold) requestList(g);
        return;
    }
    if (held != 0) { stop(g, NO); return; }
    // A stalled run loop can discover a key-up much later than it happened.
    // Bound the delay from the last observed hold, not the first release poll.
    if (t-g.lastTick > maxWaitAfterRelease) { stop(g, NO); return; }
    if (!g.optionUpAt) g.optionUpAt = t;
    // Give an Escape queued immediately before key-up a chance to cancel.
    if (t-g.optionUpAt < releaseGrace) return;
    if (g.queue && !g.requested) {
        if (!g.target || !valid(g, YES)) { stop(g, NO); return; }
        void *target = g.target;
        g.target = NULL;
        stop(g, NO);
        ec_quick_queue_action(g.queue, false, target);
    } else if (g.actionSlot) {
        uint32_t action = ec_quick_panel_action(g.session, g.selected, g.actionSlot, false);
        if (!action || action != g.rowAction) { stop(g, NO); return; }
        submitRowAction(g, action);
    } else if (g.ready) {
        submit(g, ECQuickPaste);
    }
}

void ec_quick_ready(uint64_t session, const uint8_t *bytes, size_t length,
                    uint32_t count, uint32_t selected, bool canArm, bool canDelete, uint64_t keySnapshot) {
    ECQuickGesture *g = active;
    if (!g || g.session != session || !g.requested || g.ready || g.submitting) return;
    if (!valid(g, YES) || (g.paste && keySnapshot != g.keySnapshot) ||
        (g.queue && (canArm || canDelete || selected || !queueNext || queueNext > queueTotal ||
                     count != queueTotal - queueNext + 1)) ||
        !count || count > 256 || selected >= count ||
        !bytes || !length || length > 8*1024*1024) {
        stop(g, NO);
        return;
    }
    g.ready = YES;
    g.count = count;
    g.selected = stepIndex(selected, g.offset, count);
    g.canArm = g.paste && !g.queue && canArm && (uint8_t)(keySnapshot >> 8) != 0;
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
    g.canDelete = g.paste && !g.queue && canDelete && (uint8_t)keySnapshot != 0;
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
    BOOL changed = queueToken != token || queueNext != next || queueTotal != total;
    queueToken = token;
    queueNext = next;
    queueTotal = total;
    queueBusy = busy;
    ECQuickGesture *g = active;
    // A queue paste itself sets busy and rotates the token. Its worker
    // validates the original selection until the final AX acknowledgement.
    if (g && !g.armed && !(g.queue && g.submitting) && (changed || busy)) stop(g, NO);
}

// Start on the actual trigger, before any background hop. Only the paste
// gesture takes an AX focus snapshot. The menu never sends a paste.
static void beginGesture(BOOL paste) {
    if (!sendQuick || !NSThread.isMainThread || active || queueBusy) return;
    if (paste && flags() != NSEventModifierFlagOption) return;
    if (queueToken && (!queueNext || queueNext > queueTotal || queueTotal > 50)) return;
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
            report(g.queue ? label(@"预览操作键已被占用，请从菜单栏选择“粘贴下一项”。",
                                   @"A preview shortcut is in use. Choose Paste Next from the menu bar.") :
                             label(@"预览操作键已被占用，本次未粘贴。请使用便捷复制。",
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
    if (!g.queue) requestList(g);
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
    if (code == ECKeyPrimary || code == ECKeySecondary) {
        uint32_t slot = code == ECKeyPrimary ? 1 : 2;
        if (g.queue || !g.ready || !valid(g, YES) || (g.actionSlot && g.actionSlot != slot)) {
            stop(g, NO);
            return;
        }
        uint32_t action = ec_quick_panel_action(g.session, g.selected, slot, true);
        if (!action || (g.actionSlot && g.rowAction != action)) { stop(g, NO); return; }
        g.actionSlot = slot;
        g.rowAction = action;
        return;
    }
    // A second command or a selection change invalidates the armed row.
    if (g.actionSlot) { stop(g, NO); return; }
    if (code == ECKeyArm || code == ECKeyDelete) {
        // Reserve these keys in queue mode too. An unsupported command must
        // not type into the receiver or lead to a paste on Option-up.
        if (g.queue) { stop(g, NO); return; }
        if (g.ready) submit(g, code == ECKeyDelete ? ECQuickDelete : ECQuickArm);
        else stop(g, NO);
        return;
    }
    if (code < ECKeyNext || code > ECKeyLast) return;
    if (code == ECKeyPreviousAlias) code = ECKeyUp;
    if (code == ECKeyNextAlias) code = ECKeyDown;
    if (!g.ready) {
        if (g.queue) {
            // Queue navigation is relative to the remaining list, even when
            // the first keystroke arrives before its model is loaded.
            uint32_t remaining = queueTotal - queueNext + 1;
            if (code >= ECKeyOne) {
                if (code - ECKeyOne >= remaining) { stop(g, NO); return; }
                g.offset = code - ECKeyOne;
            } else {
                g.offset = stepIndex((uint32_t)g.offset, code == ECKeyUp ? -1 : 1, remaining);
            }
            requestList(g);
        } else if (code < ECKeyOne) g.offset += code == ECKeyUp ? -1 : 1;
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

void ec_quick_install(ECQuickSend send, ECQuickKeys keys, bool en) {
    if (!NSThread.isMainThread || sendQuick || !send || !keys) return;
    sendQuick = send;
    readQuickKeys = keys;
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
static unsigned pins, links, reveals, fileRequests, fileHides;
static unsigned queueLists, queuePastes, queueStops;
static uint64_t pastedToken;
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
static uint32_t mockAction;
uint32_t ec_quick_panel_action(uint64_t id, uint32_t index, uint32_t slot, bool arm) {
    if (!shown || id != shown || index != active.selected || !slot || slot > 2) return 0;
    return mockAction;
}
static bool deliver(uint64_t id, uint32_t action, uint32_t index, int64_t version,
                    uint64_t queue, void *target) {
    if (!!target != (action == ECQuickPaste)) abort();
    eaclip_queue_release(target);
    if (queue) {
        if (action == ECQuickCancel) { ++queueStops; return true; }
        if (queue != queueToken || queueBusy || version != mockVersion) abort();
        switch (action) {
            case ECQuickStart: ++queueLists; break;
            case ECQuickPreview: row = index; break;
            case ECQuickPaste: ++queuePastes; row = index; pastedToken = queue; break;
            default: abort();
        }
        return true;
    }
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
        case ECQuickReveal: ++reveals; row = index; break;
        case ECQuickPreviewFile: ++fileRequests; row = index; break;
        case ECQuickHideFile: ++fileHides; row = index; break;
        default: abort();
    }
    return true;
}
static void list(uint64_t id) {
    ec_quick_ready(id, (const uint8_t *)"{}", 2, 12, 1, true, true, mockKeys);
}
static void releaseOption(void) {
    mockFlags = 0;
    quickTick(active);
    mockNow += .05;
    quickTick(active);
}
static void queueList(uint64_t id, uint32_t count) {
    ec_quick_ready(id, (const uint8_t *)"{}", 2, count, 0, false, false, mockKeys);
}
static BOOL checkQueueSelection(void) {
    // The status item and a tap know only progress. Navigation can request
    // a list before the hold threshold, but never transfer the paste target.
    mockFlags = NSEventModifierFlagOption;
    mockKeys = 'D' | ('F' << 8) | ('J' << 16) | ('K' << 24);
    mockPID = getpid()+1;
    ec_quick_queue_sync(300,3,6,false);
    unsigned fast = steps, sent = queuePastes, cancelled = aborts, lists = queueLists;
    unsigned retired = queueStops, saved = remembers;
    useCommand(ECKeyNext);
    if (active.requested || shown || !active.target || !mockBound[ECKeyDelete] || !mockBound[ECKeyArm])
        return NO;
    releaseOption();
    if (steps != fast+1 || active || shown || queueLists != lists) return NO;

    mockFlags = NSEventModifierFlagOption;
    useCommand(ECKeyNext);
    if (!mockBound[ECKeyPreviousAlias] || !mockBound[ECKeyNextAlias] ||
        mockCode[ECKeyNextAlias] != kVK_ANSI_K || !mockBound[ECKeyOne+3]) return NO;
    useCommand(ECKeyPreviousAlias);
    uint64_t session = active.session;
    if (!session || queueLists != lists+1 || active.offset != 3 || !active.target) return NO;
    queueList(session,4);
    if (shown != session || active.canArm || active.canDelete || row != 3 || !active.target) return NO;
    useCommand(ECKeyNextAlias);
    if (row != 0) return NO;
    useCommand(ECKeyOne+1);
    if (active.selected != 1) return NO;
    panelEvent(session,ECQuickPanelChanged,2);
    if (active.selected != 2 || !active.target || queuePastes != sent) return NO;
    releaseOption();
    if (shown || !active.submitting || active.target || queuePastes != sent+1 ||
        row != 2 || pastedToken != 300 || steps != fast+1) return NO;
    ec_quick_queue_sync(300,3,6,true);
    ec_quick_queue_sync(301,3,6,false);
    releaseOption();
    if (!active.submitting || queueStops != retired || queuePastes != sent+1) return NO;
    ec_quick_finish(session,NULL,0);
    if (active || queueStops != retired+1) return NO;

    // Stale completions and a changed board cannot select the replacement.
    mockFlags = NSEventModifierFlagOption;
    useCommand(ECKeyNext);
    useCommand(ECKeyOne+2);
    uint64_t old = active.session;
    ec_quick_queue_sync(302,3,6,false);
    if (active || queueStops != retired+2 || aborts != cancelled) return NO;
    useCommand(ECKeyNext);
    mockNow += .16;
    quickTick(active);
    queueList(old,4);
    if (shown || !active || !active.requested) return NO;
    queueList(active.session,3);
    if (active || shown || queueStops != retired+3) return NO;
    useCommand(ECKeyNext);
    useCommand(ECKeyOne+1);
    queueList(active.session,4);
    mockVersion++;
    releaseOption();
    if (active || shown || queuePastes != sent+1 || steps != fast+1) return NO;

    // A digit before loading binds to the requested row. Failure or a late
    // response may never fall back to the head.
    mockFlags = NSEventModifierFlagOption;
    useCommand(ECKeyNext);
    useCommand(ECKeyOne+3);
    old = active.session;
    releaseOption();
    mockNow += .5;
    queueList(old,4);
    if (active || shown || steps != fast+1 || queuePastes != sent+1) return NO;
    mockFlags = NSEventModifierFlagOption;
    useCommand(ECKeyNext);
    useCommand(ECKeyOne+4);
    if (active || shown) return NO;
    useCommand(ECKeyNext);
    useCommand(ECKeyNext);
    queueList(active.session,4);
    if (!shown || active.selected != 1) return NO;
    useCommand(ECKeyEscape);
    releaseOption();
    if (active || shown || aborts != cancelled+1 || remembers != saved ||
        queuePastes != sent+1 || steps != fast+1) return NO;
    unsigned deleted = deletes, armed = arms;
    for (UInt32 key = ECKeyArm; key <= ECKeyDelete; ++key) {
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        if (key == ECKeyArm) {
            mockNow += .18;
            quickTick(active);
            queueList(active.session,4);
        }
        useCommand(key);
        releaseOption();
        if (active || shown || deletes != deleted || arms != armed || queuePastes != sent+1 ||
            steps != fast+1 || aborts != cancelled+1) return NO;
    }
    mockFlags = NSEventModifierFlagOption;
    useCommand(ECKeyNext);
    mockNow += .16;
    quickTick(active);
    queueList(active.session,4);
    if (!shown || active.selected) return NO;
    mockFlags = 0;
    panelEvent(active.session,ECQuickPanelChanged,2);
    releaseOption();
    if (active || shown || queuePastes != sent+1 || steps != fast+1 || aborts != cancelled+1) return NO;
    // Even a malformed same-token update must retire the pending selection
    // before navigation can try to wrap within an empty remaining list.
    mockFlags = NSEventModifierFlagOption;
    useCommand(ECKeyNext);
    useCommand(ECKeyNext);
    if (!active.requested) return NO;
    ec_quick_queue_sync(302,7,6,false);
    if (active || shown || queuePastes != sent+1 || aborts != cancelled+1) return NO;
    ec_quick_queue_sync(0,0,0,false);
    return YES;
}

static BOOL checkQuickKeys(void) {
    unsigned beforeDelete = deletes, beforeArm = arms, beforePaste = pastes, beforeCopy = copies;
    mockPID = getpid() + 1;
    mockFlags = NSEventModifierFlagOption;
    mockKeys = 'A' | (0x83u << 8) | ('J' << 16) | (0x70u << 24);
    if (letterAt(kVK_ANSI_A) != 'A' || letterAt(kVK_ANSI_Z) != 'Z' || letterAt(kVK_ANSI_1) ||
        !ec_quick_check_key('A') || !ec_quick_check_key(0x83) ||
        ec_quick_check_key('1') || ec_quick_check_key(0xc0) || ec_quick_check_key(0x84)) return NO;
    // Cancel a partially registered set, including Carbon key code zero.
    mockConflict = kVK_ANSI_A;
    if (ec_quick_check_key('A')) return NO;
    int beforeError = errors;
    useCommand(ECKeyNext);
    if (active || shown || errors != beforeError + 1) return NO;
    errors = beforeError;
    for (UInt32 i = ECKeyUp; i <= ECKeyLast; ++i) if (mockBound[i]) return NO;
    mockConflict = UINT32_MAX;
    useCommand(ECKeyNext);
    if (!active || !mockBound[ECKeyDelete] || mockCode[ECKeyDelete] != kVK_ANSI_A ||
        mockCode[ECKeyArm] != kVK_F20 || mockCode[ECKeyPreviousAlias] != kVK_ANSI_J ||
        mockCode[ECKeyNextAlias] != kVK_F1 || mockCode[ECKeyOne + 9] != kVK_ANSI_0) return NO;
    useCommand(ECKeyPreviousAlias);
    list(active.session);
    if (!shown || active.selected != 0) return NO;
    useCommand(ECKeyNextAlias);
    if (active.selected != 1) return NO;
    useCommand(ECKeyOne+9);
    useCommand(ECKeyUp);
    useCommand(ECKeyDelete);
    releaseOption();
    if (deletes != beforeDelete + 1 || row != 8 || !active.submitting) return NO;
    ec_quick_finish(active.session,NULL,0);
    mockFlags = NSEventModifierFlagOption;
    useCommand(ECKeyNext);
    list(active.session);
    useCommand(ECKeyArm);
    if (arms != beforeArm + 1 || !active.armed) return NO;
    ec_quick_finish(active.session,NULL,0);
    // A settings edit races with the initial load or the displayed selection.
    useCommand(ECKeyNext);
    ec_quick_ready(active.session,(const uint8_t *)"{}",2,12,1,true,true,mockKeys ^ 1);
    if (active || shown) return NO;
    useCommand(ECKeyNext);
    list(active.session);
    mockKeys += UINT64_C(1) << 48;
    useCommand(ECKeyDelete);
    if (active || shown || deletes != beforeDelete + 1) return NO;
    mockKeys = ('D' << 16) | (0x28u << 24);
    useCommand(ECKeyNext);
    if (!active || mockBound[ECKeyDelete] || mockBound[ECKeyNextAlias] ||
        !mockBound[ECKeyPreviousAlias] || mockCode[ECKeyPreviousAlias] != kVK_ANSI_D) return NO;
    list(active.session);
    useCommand(ECKeyPreviousAlias);
    if (active.selected != 0 || active.canDelete || active.canArm) return NO;
    useCommand(ECKeyEscape);
    ec_quick_copy();
    list(active.session);
    for (UInt32 i = ECKeyUp; i <= ECKeyLast; ++i) if (mockBound[i]) return NO;
    if (!shown || active.paste) return NO;
    ec_quick_interrupt();
    return !active && !shown && pastes == beforePaste && copies == beforeCopy;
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
static BOOL checkRowActions(void) {
    unsigned pasted = pastes, copied = copies, pinned = pins, opened = links, located = reveals;
    unsigned fast = steps, sent = queuePastes;
    mockKeys = 'D' | ('F' << 8) | ('J' << 16) | ('K' << 24) |
               ((uint64_t)'P' << 32) | ((uint64_t)'O' << 40);
    for (unsigned action = ECQuickRowPin; action <= ECQuickRowReveal; ++action) {
        mockAction = action;
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        list(active.session);
        if (!shown || !mockBound[ECKeyPrimary] || mockCode[ECKeyPrimary] != kVK_ANSI_P ||
            !mockBound[ECKeySecondary] || mockCode[ECKeySecondary] != kVK_ANSI_O) return NO;
        UInt32 key = action == ECQuickRowLink ? ECKeySecondary : ECKeyPrimary;
        useCommand(key);
        useCommand(key);
        if (!shown || active.submitting || !active.target || active.rowAction != action ||
            active.actionSlot != (key == ECKeyPrimary ? 1 : 2)) return NO;
        releaseOption();
        if (shown || !active.submitting || active.target || row != 1 ||
            active.openingLink != (action == ECQuickRowLink)) return NO;
        ec_quick_finish(active.session,NULL,0);
    }
    ec_quick_copy();
    list(active.session);
    panelEvent(active.session, ECQuickPanelReveal, 1);
    if (!active.submitting || shown) return NO;
    ec_quick_finish(active.session,NULL,0);
    for (unsigned mode = 0; mode < 10; ++mode) {
        mockAction = mode == 1 ? 0 : ECQuickRowPin;
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        if (mode) list(active.session);
        useCommand(ECKeyPrimary);
        switch (mode) {
            case 2: useCommand(ECKeyEscape); break;
            case 3: useCommand(ECKeyDown); break;
            case 4: panelEvent(active.session, ECQuickPanelChanged, 2); break;
            case 5: ++mockVersion; break;
            case 6: ++mockPID; break;
            case 7: mockKeys ^= UINT64_C(1) << 48; break;
            case 8: mockAction = ECQuickRowLink; break;
            case 9: mockAction = 0; break;
        }
        releaseOption();
        if (active || shown) return NO;
    }
    ec_quick_queue_sync(310,1,2,false);
    mockFlags = NSEventModifierFlagOption;
    useCommand(ECKeyNext);
    useCommand(ECKeySecondary);
    releaseOption();
    ec_quick_queue_sync(0,0,0,false);
    return !active && !shown && pins == pinned+1 && links == opened+1 && reveals == located+2 &&
           pastes == pasted && copies == copied && steps == fast && queuePastes == sent;
}

int main(void) {
    @autoreleasepool {
        mockPID = getpid()+1;
        ec_quick_install(deliver, fixtureKeys, true);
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
        if (!mockBound[ECKeyDelete] || active.canDelete || shown || queueLists) return 25;
        mockNow += .16;
        quickTick(active);
        if (!active.requested || queueLists != 1 || shown) return 46;
        queueList(active.session,3);
        ec_quick_language(true);
        if (!shownEnglish || shown != active.session || active.queue != 101 || queueNext != 1 ||
            queueTotal != 3 || steps || aborts || languageChanges != 3) return 33;
        releaseOption();
        if (queuePastes != 1 || pastedToken != 101 || row || !active.submitting || shown || pastes != 2) return 13;
        ec_quick_finish(active.session,NULL,0);
        mockFlags = NSEventModifierFlagOption;
        useCommand(ECKeyNext);
        releaseOption();
        if (steps != 1 || active || shown || queueLists != 1 || pastes != 2) return 47;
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
        ec_quick_ready(active.session,(const uint8_t *)"{}",2,12,1,true,false,mockKeys);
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
        if (!checkQuickKeys()) return 45;
        if (!checkQueueSelection()) return 48;
        if (!checkRowActions()) return 49;
        puts("Quick Paste row actions ran once on release and rejected stale selections without pasting.");
        puts("Quick Paste kept taps private, selected remaining queue rows and retired stale gestures.");
        if (opens != closes || allocations != releases || errors || !previews || !cancels) return 16;
        puts("Quick Paste custom keys passed registration, rollback, navigation and stale gesture checks.");
        puts("Mask changes retired pending and visible Quick Copy and Paste sessions.");
        puts("Quick file preview kept the original copy and Option-release paste targets.");
        puts("Quick paste passed isolated focus, key-up, selection, cancellation, copy and FIFO checks");
        puts("Quick Paste language changes preserved gestures, selections and queue targets.");
        puts("Quick link clicks consumed the gesture and rejected stale sessions and pasteboards.");
    }
    return 0;
}
#endif
