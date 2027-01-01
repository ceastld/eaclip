// Created only by an interactive instance. Hot keys are optional per launch.
// The extra queue shortcut exists only during an armed session.
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import "macos_quick.h"
#include <stdbool.h>

// A non-NULL snapshot is owned by the callback even if its queue is full.
typedef void (*EaClipAction)(uint32_t action, uint64_t token, void *snapshot);
extern void *eaclip_queue_snapshot(int32_t pid);
extern void eaclip_queue_release(void *snapshot);
extern bool ec_return_enable(bool enabled);
extern bool ec_notice_paste_enable(bool enabled);
extern uint64_t ec_return_capture(void);
extern void ec_return_clear(void);
enum { ECShow = 1, ECRegion, ECPin, ECAnnotate, ECManage, ECRecord, ECStop, ECQuit,
       ECMultiscreen, ECGallery, ECQuickSave, ECFavorites,
       ECQueueCopy, ECQueuePaste, ECQueueCancel, ECSettings, ECSearch, ECSavePreferences, ECResume,
       ECCopyRegion = 20, ECPinRegion, ECCopyRegionText, ECWorkspace, ECCopySaveRegion };
// Commands 25 through 89 are snapshots of RustShot presets and user actions.
enum { ECFlowFirst = 25, ECFlowLimit = 65, ECFlows = ECFlowFirst + ECFlowLimit,
       ECFastCopy = ECFlows + 1, // handled entirely inside AppKit
       ECPanel = ECFlows + 2, ECPanelChordSlot = 25 };
_Static_assert(ECPanel == 92, "Keep the favorites panel command in sync with macos_workspace");
static BOOL ecFlowUses(UInt32 chord);
static OSStatus ecFlowDispatch(UInt32 identifier, BOOL pressed, EventTime when);
static EaClipAction ecSend;
static const OSType ecSignature = 0x4541434C; // EACL
static BOOL ecCaptureEnabled = YES;
static BOOL ecCaptureAction(UInt32 action) {
    if (action >= ECFlowFirst && action <= ECFlows) return YES;
    switch (action) {
        case ECRegion: case ECPin: case ECAnnotate: case ECManage:
        case ECRecord: case ECStop: case ECMultiscreen: case ECGallery:
        case ECQuickSave: case ECSavePreferences: case ECCopyRegion:
        case ECPinRegion: case ECCopyRegionText: case ECCopySaveRegion:
            return YES;
        default: return NO;
    }
}
#import "macos_shortcuts.h"
static BOOL ecEditingKeys;
static void ecRecordRegisteredKey(UInt32 identifier);
static EventHandlerRef ecHandler;
static EventHotKeyRef ecNext;
static uint64_t ecToken, ecDown;
static int32_t ecReceiver;
static void *ecHeldTarget;
static BOOL ecWorking;

static void ecOpen(uint32_t action) {
    if (!ecSend || (!ecCaptureEnabled && ecCaptureAction(action))) return;
    uint64_t token = 0;
    if (action == ECShow || action == ECFavorites || action == ECResume ||
        (action == ECSearch && !ecToken)) token = ec_return_capture();
    else ec_return_clear();
    if (action == ECFastCopy) ec_quick_copy();
    else ecSend(action, token, NULL);
}

// The status item owns the FIFO capability. Reuse its exact, single-step
// callback if the optional quick shortcut began during an armed queue.
void ec_quick_queue_action(uint64_t token, bool cancel, void *target) {
    if (!ecSend || !token || token != ecToken || (ecWorking && !cancel)) {
        eaclip_queue_release(target);
        return;
    }
    ecSend(cancel ? ECQueueCancel : ECQueuePaste, token, target);
}

static void ecClearHeld(void) {
    ecDown = 0;
    if (ecHeldTarget) eaclip_queue_release(ecHeldTarget);
    ecHeldTarget = NULL;
}

static int32_t ecFront(void) {
    NSRunningApplication *app = NSWorkspace.sharedWorkspace.frontmostApplication;
    if (!app || app.terminated || app.processIdentifier == NSProcessInfo.processInfo.processIdentifier) return 0;
    return app.processIdentifier;
}

static void ecQueueShortcut(void) {
    if (ecNext && (!ecToken || !ecHandler)) {
        UnregisterEventHotKey(ecNext);
        ecNext = NULL;
        ecClearHeld();
    }
    if (ecHandler && ecToken && !ecNext) {
        EventHotKeyID key = {ecSignature, ECQueuePaste};
        if (RegisterEventHotKey(kVK_ANSI_N, cmdKey | optionKey, key,
            GetApplicationEventTarget(),0,&ecNext) != noErr) ecNext = NULL;
    }
}

static OSStatus ecShortcutEvent(UInt32 action, BOOL pressed) {
    for (int i = 0; i < ECKeyCount; ++i) {
        if (ecKeys[i].action != action || !ecKeys[i].registration || !ecShortcutWanted(ecKeys[i])) continue;
        if (pressed) {
            ec_quick_interrupt();
            ecOpen(action);
        }
        return noErr;
    }
    return eventNotHandledErr;
}

static OSStatus ecDispatchChord(UInt32 identifier, BOOL pressed) {
    for (int i = 0; i < ECKeyCount; ++i) {
        if (ecKeys[i].registration && ecKeys[i].eventID == identifier)
            return ecShortcutEvent(ecKeys[i].action, pressed);
    }
    return eventNotHandledErr;
}

static OSStatus ecPressed(EventHandlerCallRef next, EventRef event, void *unused) {
    (void)next;
    (void)unused;
    EventHotKeyID key = {0};
    if (GetEventParameter(event, kEventParamDirectObject, typeEventHotKeyID, NULL,
                          sizeof(key), NULL, &key) != noErr || key.signature != ecSignature || !ecSend)
        return eventNotHandledErr;
    if (ecEditingKeys) {
        if (GetEventKind(event) == kEventHotKeyPressed) ecRecordRegisteredKey(key.id);
        return noErr;
    }
    if (key.id == ECQueuePaste && ecNext) {
        if (GetEventKind(event) == kEventHotKeyPressed) {
            if (!ecDown && !ecWorking) {
                ecDown = ecToken;
                ecReceiver = ecFront();
                void *snapshot = eaclip_queue_snapshot(ecReceiver);
                if (ecDown && ecDown == ecToken && !ecWorking) ecHeldTarget = snapshot;
                else eaclip_queue_release(snapshot);
            }
        } else {
            uint64_t held = ecDown;
            BOOL active = held && held == ecToken && !ecWorking;
            void *target = NULL;
            if (active && ecReceiver == ecFront()) {
                target = ecHeldTarget;
                ecHeldTarget = NULL;
            }
            ecClearHeld();
            if (active) ecSend(ECQueuePaste,held,target);
        }
        return noErr;
    }
    BOOL pressed = GetEventKind(event) == kEventHotKeyPressed;
    if (ecFlowDispatch(key.id, pressed, GetEventTime(event)) == noErr) return noErr;
    return ecDispatchChord(key.id, pressed);
}

#ifdef EACLIP_STATUS_SMOKE
static ECReserveKey ecReserveShortcut;
static ECReleaseKey ecReleaseShortcut;
static NSString *ecSmokeAlert;
#else
static ECReserveKey const ecReserveShortcut = ^EventHotKeyRef(ECShortcut key) {
    EventHotKeyID hotkey = {ecSignature, key.eventID};
    EventHotKeyRef ref = NULL;
    if (RegisterEventHotKey(key.key, key.modifiers, hotkey,
                            GetApplicationEventTarget(), 0, &ref) != noErr) return NULL;
    return ref;
};
static ECReleaseKey const ecReleaseShortcut = ^(EventHotKeyRef ref) {
    UnregisterEventHotKey(ref);
};
#endif

static void ecReleaseBinding(ECShortcut *key) {
    if (key->registration) ecReleaseShortcut(key->registration);
    key->registration = NULL;
    key->eventID = 0;
}

#import "macos_capture_flows.h"

static void ecDisable(void) {
    ecFlowRegister(NO);
    for (int i = 0; i < ECKeyCount; i++) ecReleaseBinding(&ecKeys[i]);
    if (ecHandler) RemoveEventHandler(ecHandler);
    ecHandler = NULL;
    ecQueueShortcut();
}

// Registration is independent so one busy chord cannot disable the others.
static BOOL ecRegisterKeys(ECReserveKey registerKey) {
    BOOL any = NO;
    for (int i = 0; i < ECKeyCount; i++) {
        ecAcquireBinding(&ecKeys[i], ecKeys, registerKey);
        if (ecKeys[i].registration) any = YES;
    }
    return any;
}

// The enable and save paths must agree about dormant capture bindings.
// Preserve hidden choices without leaving the session enabled on their behalf.
static BOOL ecRequestsShortcuts(const ECShortcut *keys) {
    for (int i = 0; i < ECKeyCount; ++i) if (ecShortcutWanted(keys[i])) return YES;
    return ecFlowWanted();
}

static BOOL ecInstallHandler(void) {
    EventTypeSpec types[] = {{kEventClassKeyboard,kEventHotKeyPressed},{kEventClassKeyboard,kEventHotKeyReleased}};
    EventHandlerRef handler = NULL;
    if (InstallApplicationEventHandler(ecPressed, 2, types, NULL, &handler) != noErr) return NO;
    ecHandler = handler;
    return YES;
}

static BOOL ecEnable(void) {
    if (!ecRequestsShortcuts(ecKeys) || !ecInstallHandler()) return NO;
    BOOL any = ecRegisterKeys(ecReserveShortcut);
    if (ecFlowRegister(YES)) any = YES;
    if (!any) {
        ecDisable();
        return NO;
    }
    ecQueueShortcut();
    return YES;
}

static NSString *ecCommitShortcutForm(const ECShortcut *draft, BOOL enable, BOOL zh, ECStoreKeys save) {
    ECShortcutMode mode = ecHandler ? ECEditLive : ECStoreOnly;
    if (!ecHandler && enable && ecRequestsShortcuts(draft)) {
        if (!ecInstallHandler()) return zh ? @"无法启用全局快捷键，未保存。" :
            @"Could not enable global shortcuts. Changes were not saved.";
        mode = ECStartLive;
    }
    NSString *error = ecApplyShortcuts(draft,mode,zh,ecReserveShortcut,ecReleaseShortcut,save);
    if (error) {
        if (mode == ECStartLive) ecDisable();
        return error;
    }
    // Reclaim released chords for capture actions only after persistence succeeds.
    if (ecHandler) {
        BOOL any = ecFlowRegister(YES);
        for (int i = 0; i < ECKeyCount; ++i) if (ecKeys[i].registration) any = YES;
        if (any) ecQueueShortcut();
        else ecDisable();
    }
    return nil;
}

@interface EaClipStatus : NSObject
@property(strong) NSStatusItem *item;
@property(strong) NSMenu *menu;
@property BOOL chinese;
@property(strong) NSMenuItem *queueCopy, *queuePaste, *queueCancel, *queueSeparator;
@property(strong) NSMenuItem *recordSeparator;
@property(weak) ECShortcutForm *shortcutForm;
@property(strong) NSArray<NSMenuItem *> *shortcutHints;
@property(strong) NSMenuItem *keysToggle, *quickToggle, *noticeToggle;
@property(strong) NSMenuItem *returnToggle, *historyActions, *numberReturn, *doubleReturn, *singleReturn, *enterReturn;
@property NSUInteger next, total;
@end

@implementation EaClipStatus
- (void)performItem:(NSMenuItem *)sender {
    if (!ecSend || (!ecCaptureEnabled && ecCaptureAction((UInt32)sender.tag))) return;
    if (sender.tag == ECFlows) return;
    if (sender.tag >= ECFlowFirst && sender.tag < ECFlows) {
        NSMenuItem *root = [self.menu itemWithTag:ECFlows];
        if (sender.menu == root.submenu && sender.enabled &&
            [sender.representedObject isKindOfClass:NSNumber.class]) {
            ecFlowSend(sender.tag - ECFlowFirst,[sender.representedObject unsignedLongLongValue]);
        }
        return;
    }
    ec_quick_interrupt();
    if (sender.tag >= ECQueueCopy && sender.tag <= ECQueueCancel) {
        if (!ecToken || (ecWorking && sender.tag != ECQueueCancel)) return;
        uint64_t token = ecToken;
        void *target = sender.tag == ECQueuePaste ? eaclip_queue_snapshot(ecFront()) : NULL;
        ecSend((uint32_t)sender.tag,token,target);
    } else ecOpen((uint32_t)sender.tag);
}
- (void)renderShortcuts {
    ecFlowMenu(self.menu,self.chinese);
    self.keysToggle.state = ecHandler ? NSControlStateValueOn : NSControlStateValueOff;
    for (int i = 0; i < ECKeyCount; ++i) {
        ECShortcut key = ecKeys[i];
        NSMenuItem *hint = self.shortcutHints[i];
        // Add the chord to the actual menu item. Keep inactive optional
        // entries out of the hints to keep the menu short.
        hint.hidden = (!ecCaptureEnabled && ecCaptureAction(key.action)) ||
            (i >= ECLegacyKeyCount && (key.disabled || key.registration));
        NSString *name = ecShortcutName(key.action, self.chinese);
        NSString *chord = key.disabled ? (self.chinese ? @"已关闭" : @"Off") : ecChord(key);
        NSString *suffix = (ecHandler || ecClipboardConflict(ecKeys, key)) && !key.disabled && !key.registration ?
            (self.chinese ? @"（不可用）" : @" (unavailable)") : @"";
        hint.title = [NSString stringWithFormat:@"%@    %@%@", chord, name, suffix];
        if (key.action != ECResume) {
            NSMenuItem *item = [self.menu itemWithTag:key.action];
            item.title = key.registration ? [NSString stringWithFormat:@"%@    %@", name, chord] : name;
        }
    }
}
- (void)renderCapture {
    for (NSMenuItem *item in self.menu.itemArray) {
        if (!ecCaptureAction((UInt32)item.tag)) continue;
        item.hidden = !ecCaptureEnabled;
        item.enabled = ecCaptureEnabled;
    }
    self.recordSeparator.hidden = !ecCaptureEnabled;
    [self renderShortcuts];
}
- (void)renderQueue {
    for (NSMenuItem *item in @[_queueCopy,_queuePaste,_queueCancel,_queueSeparator])
        item.hidden = !ecToken;
    _queueCopy.enabled = _queuePaste.enabled = !ecWorking;
    NSString *progress = ecToken ? [NSString stringWithFormat:@"%lu/%lu",(unsigned long)_next,(unsigned long)_total] : @"";
    NSString *label = self.chinese ? @"粘贴下一项" : @"Paste Next";
    if (ecWorking) label = self.chinese ? @"正在处理…" : @"Working…";
    _queuePaste.title = [NSString stringWithFormat:@"%@   %@%@",label,progress,ecNext ? @"   ⌥⌘N" : @""];
    NSString *icon = self.item.button.image ? @"" : @"EaClip";
    self.item.button.title = ecToken ? [icon stringByAppendingFormat:@" %@",progress] : icon;
    self.item.button.imagePosition = self.item.button.image ? (ecToken ? NSImageLeft : NSImageOnly) : NSNoImage;
}
- (NSString *)shortcutFailuresForCaptureOnly:(BOOL)captureOnly {
    NSMutableArray *busy = [NSMutableArray array];
    for (int i = 0; i < ECKeyCount; ++i) {
        ECShortcut key = ecKeys[i];
        if (!ecShortcutWanted(key) || key.registration || (captureOnly && !ecCaptureAction(key.action))) continue;
        const ECShortcut *owner = ecClipboardConflict(ecKeys, key);
        if (owner) {
            [busy addObject:[NSString stringWithFormat:self.chinese ?
                @"%@  %@（已用于“%@”，请修改重复的快捷键）" :
                @"%@  %@ (assigned to %@, change one of these shortcuts)",
                ecChord(key), ecShortcutName(key.action, self.chinese), ecShortcutName(owner->action, self.chinese)]];
            continue;
        }
        if (captureOnly && !ecHandler) continue;
        [busy addObject:[NSString stringWithFormat:@"%@  %@", ecChord(key),
                         ecShortcutName(key.action, self.chinese)]];
    }
    for (NSUInteger i=0; ecCaptureEnabled && i<ecFlowRows.count; ++i) {
        ECShortcut key = ecFlowKeys[i];
        if (key.disabled || key.registration || (captureOnly && !ecHandler)) continue;
        [busy addObject:[NSString stringWithFormat:@"%@  %@",ecChord(key),ecFlowRows[i][self.chinese ? 0 : 1]]];
    }
    if (!busy.count) return nil;
    NSString *note = ecHandler || captureOnly ?
        (self.chinese ? @"以下快捷键不可用，其他可用快捷键不受影响。" :
         @"These shortcuts are unavailable. Other available shortcuts are unaffected.") :
        (self.chinese ? @"以下快捷键不可用，本次未启用全局快捷键。" :
         @"These shortcuts are unavailable. No global shortcuts were enabled.");
    return [NSString stringWithFormat:@"%@\n\n%@", note, [busy componentsJoinedByString:@"\n"]];
}
- (void)showShortcutMessage:(NSString *)message {
    if (!message.length) return;
#ifdef EACLIP_STATUS_SMOKE
    ecSmokeAlert = message;
#else
    NSAlert *alert = [NSAlert new];
    alert.messageText = self.chinese ? @"全局快捷键" : @"Global Shortcuts";
    alert.informativeText = message;
    [alert runModal];
#endif
}
- (void)toggleKeys:(NSMenuItem *)sender {
    (void)sender;
    if (ecEditingKeys) return;
    NSString *message = nil;
    if (ecHandler) {
        ecDisable();
    } else {
        BOOL active = ecEnable();
        message = [self shortcutFailuresForCaptureOnly:NO];
        if (!active && !message) {
            message = self.chinese ? @"请先在“自定义全局快捷键…”中勾选至少一项。" :
                @"Select at least one action in Customize Global Shortcuts first.";
        }
    }
    [self renderShortcuts];
    [self renderQueue];
    [self showShortcutMessage:message];
}
- (void)customizeKeys:(NSMenuItem *)sender {
    (void)sender;
    [self customizeAction:0];
}
- (void)customizeAction:(UInt32)action {
    if (!ecSend || ecEditingKeys) return;
    ecEditingKeys = YES;
    @try {
        ecClearHeld();
        ec_quick_interrupt();
        ec_return_clear();
        BOOL zh = self.chinese;
        NSAlert *alert = [NSAlert new];
        alert.messageText = zh ? @"自定义全局快捷键" : @"Customize Global Shortcuts";
        alert.informativeText = zh ?
            @"启用后，勾选的快捷键立即生效。退出后保留键位，下次启动需重新开启全局快捷键。" :
            @"Checked shortcuts work as soon as enabled. Your choices are kept. Enable global shortcuts again after relaunch.";
        NSButton *save = [alert addButtonWithTitle:ecHandler ? (zh ? @"保存" : @"Save") :
            (zh ? @"保存并启用" : @"Save and Enable")];
        [alert addButtonWithTitle:zh ? @"取消" : @"Cancel"].keyEquivalent = @"\033";
        ECShortcutForm *form = [[ECShortcutForm alloc] initWithChinese:zh save:save];
        if (!ecHandler) form.saveOnly = [alert addButtonWithTitle:zh ? @"仅保存" : @"Save Only"];
        self.shortcutForm = form;
        alert.accessoryView = form.view;
        if (@available(macOS 14.0, *)) [NSApp activate];
        else [NSApp activateIgnoringOtherApps:YES];
        if (action) [form recordAction:action];
        else [form changed:nil];
        while (YES) {
            NSModalResponse response = [alert runModal];
            BOOL enable = response == NSAlertFirstButtonReturn;
            if (!enable && !(form.saveOnly && response == NSAlertThirdButtonReturn)) break;
            ECShortcut draft[ECKeyCount];
            [form read:draft];
            NSString *error = ecCommitShortcutForm(draft,enable,zh,
                ^BOOL(NSArray *rows) { return ecWriteShortcuts(rows); });
            if (error) {
                form.feedback.textColor = NSColor.systemRedColor;
                form.feedback.stringValue = error;
                continue;
            }
            [self renderShortcuts];
            [self renderQueue];
            if (enable && ecRequestsShortcuts(ecKeys))
                [self showShortcutMessage:[self shortcutFailuresForCaptureOnly:NO]];
            break;
        }
    } @finally {
        [self.shortcutForm stopRecording];
        self.shortcutForm = nil;
        ecEditingKeys = NO;
    }
}
- (void)toggleReturn:(NSMenuItem *)sender {
    if (!sender || (sender != self.returnToggle && sender != self.noticeToggle)) return;
    bool enabled = sender.state != NSControlStateValueOn;
    if (sender == self.noticeToggle ? ec_notice_paste_enable(enabled) : ec_return_enable(enabled)) {
        sender.state = enabled ? NSControlStateValueOn : NSControlStateValueOff;
        if (sender == self.returnToggle) {
            self.historyActions.enabled = enabled;
            self.numberReturn.state = self.doubleReturn.state = NSControlStateValueOff;
            self.singleReturn.state = self.enterReturn.state = NSControlStateValueOff;
        }
    } else {
        NSAlert *alert = [NSAlert new];
        alert.messageText = self.chinese ? @"请允许辅助功能访问" : @"Allow Accessibility access";
        alert.informativeText = self.chinese ?
            @"请在系统设置中允许 EaClip 使用辅助功能，然后重新勾选此项。仍可正常复制。" :
            @"Allow EaClip in System Settings → Privacy & Security → Accessibility, then choose this option again. Copy still works.";
        [alert runModal];
    }
}
- (void)toggleHistoryAction:(NSMenuItem *)sender {
    if (self.returnToggle.state != NSControlStateValueOn ||
        !sender || (sender != self.numberReturn && sender != self.doubleReturn &&
                    sender != self.singleReturn && sender != self.enterReturn)) return;
    // A change applies to the next invocation only. Don't turn a click on
    // the still-visible list into a paste by changing an open session.
    ec_return_clear();
    sender.state = sender.state == NSControlStateValueOn ? NSControlStateValueOff : NSControlStateValueOn;
    if (sender.state == NSControlStateValueOn) {
        if (sender == self.singleReturn) self.doubleReturn.state = NSControlStateValueOff;
        if (sender == self.doubleReturn) self.singleReturn.state = NSControlStateValueOff;
    }
}
- (void)toggleQuick:(NSMenuItem *)sender {
    bool enabled = sender.state != NSControlStateValueOn;
    if (ec_quick_enable(enabled)) {
        sender.state = enabled ? NSControlStateValueOn : NSControlStateValueOff;
    }
}
- (NSMenuItem *)entry:(NSInteger)tag action:(SEL)action zh:(NSString *)zh en:(NSString *)en {
    NSMenuItem *item = [self.menu addItemWithTitle:self.chinese ? zh : en action:action keyEquivalent:@""];
    item.target = self;
    item.tag = tag;
    item.enabled = YES;
    item.representedObject = @[zh, en];
    return item;
}
- (void)renderLanguage {
    // Keep the original items, including session-only checkmarks and any
    // command that is currently tracking. No hotkey or target changes here.
    for (NSMenuItem *item in self.menu.itemArray) {
        if (![item.representedObject isKindOfClass:NSArray.class]) continue;
        NSArray *titles = item.representedObject;
        item.title = titles[self.chinese ? 0 : 1];
        if (item == self.noticeToggle)
            item.toolTip = self.chinese ? @"在新的复制提示上点“粘贴”，将内容粘贴到其他应用当前的文本框。" :
                @"Click Paste on a new copy notice to paste into the focused text field in another app.";
        if (item == self.returnToggle)
            item.toolTip = self.chinese ? @"从其他应用打开历史、收藏或聚合搜索，选中后按 ⌘↩ 粘贴到原输入框。" :
                @"Open History, Favorites or Search from another app. Select an item and press ⌘↩ to paste back.";
        if (item.action == @selector(toggleQuick:))
            item.toolTip = self.chinese ? @"会占用重音键组合。按住 ⌥ 并按一下 `，松开 ⌥ 粘贴。" :
                @"Uses the grave accent shortcut. Hold Option, tap `, then release Option to paste.";
    }
    self.numberReturn.title = self.chinese ? @"按数字键回贴" : @"Paste Back with Number Keys";
    self.numberReturn.toolTip = self.chinese ?
        @"需开启数字键复制。聚焦历史列表并清空搜索后，按 1–9 或 0 回贴到上方显示的应用。" :
        @"Requires number-key copy. With history focused and search empty, press 1–9 or 0 to paste to the app shown above the list.";
    self.enterReturn.title = self.chinese ? @"回车回贴" : @"Paste Back with Return";
    self.enterReturn.toolTip = self.chinese ?
        @"聚焦历史列表且上方显示目标应用时，按回车按选择顺序回贴，最多 50 条。" :
        @"With history focused and a destination shown, press Return to paste up to 50 items in selection order.";
    self.singleReturn.title = self.chinese ? @"单击回贴" : @"Single-Click to Paste Back";
    self.singleReturn.toolTip = self.chinese ?
        @"上方显示目标应用时，单击一条历史即可回贴。按住 ⌘ 或 ⇧ 选择多条。启用时会关闭双击回贴。" :
        @"Click one history item to paste to the app shown. Use ⌘ or ⇧ to select multiple items. Turns off double-click paste.";
    self.doubleReturn.title = self.chinese ? @"双击回贴" : @"Double-Click to Paste Back";
    self.doubleReturn.toolTip = self.chinese ?
        @"上方显示目标应用时，单击选择历史记录，双击回贴。其他时候仍按列表复制方式操作。" :
        @"With a destination shown, click to select a history item and double-click to paste. Otherwise the usual copy setting applies.";
    [self renderCapture];
    [self renderQueue];
}
- (void)shortcutEntry:(NSInteger)tag {
    [self entry:tag action:@selector(performItem:) zh:ecShortcutName((UInt32)tag, YES)
             en:ecShortcutName((UInt32)tag, NO)];
}
- (void)buildMenu {
    self.menu = [[NSMenu alloc] initWithTitle:@"EaClip"];
    self.menu.autoenablesItems = NO;
    SEL run = @selector(performItem:);
    [self shortcutEntry:ECShow];
    [self shortcutEntry:ECFavorites];
    [self shortcutEntry:ECPanel];
    [self shortcutEntry:ECSearch];
    [self shortcutEntry:ECFastCopy];
    _queueSeparator = NSMenuItem.separatorItem;
    [self.menu addItem:_queueSeparator];
    _queuePaste = [self entry:ECQueuePaste action:run zh:@"" en:@""];
    _queueCopy = [self entry:ECQueueCopy action:run zh:@"复制下一项" en:@"Copy Next"];
    _queueCancel = [self entry:ECQueueCancel action:run zh:@"取消连续粘贴" en:@"Cancel Paste Queue"];
    [self shortcutEntry:ECRegion];
    [self shortcutEntry:ECCopyRegion];
    [self shortcutEntry:ECPinRegion];
    [self shortcutEntry:ECCopyRegionText];
    [self shortcutEntry:ECQuickSave];
    [self shortcutEntry:ECCopySaveRegion];
    [self entry:ECFlows action:run zh:@"截图动作流程" en:@"Capture Actions"];
    [self shortcutEntry:ECSavePreferences];
    [self shortcutEntry:ECMultiscreen];
    [self shortcutEntry:ECPin];
    [self shortcutEntry:ECAnnotate];
    [self shortcutEntry:ECManage];
    [self shortcutEntry:ECGallery];
    self.recordSeparator = NSMenuItem.separatorItem;
    [self.menu addItem:self.recordSeparator];
    [self shortcutEntry:ECRecord];
    [self shortcutEntry:ECStop];
    [self.menu addItem:NSMenuItem.separatorItem];
    self.returnToggle = [self entry:0 action:@selector(toggleReturn:) zh:@"本次启用列表回贴    ⌘↩"
             en:@"Enable Paste Back from Lists for This Session    ⌘↩"];
    self.historyActions = [self entry:0 action:NULL zh:@"历史快捷回贴" en:@"History Paste Back Shortcuts"];
    self.historyActions.enabled = NO;
    NSMenu *actions = [[NSMenu alloc] initWithTitle:self.historyActions.title];
    actions.autoenablesItems = NO;
    self.numberReturn = [actions addItemWithTitle:@"" action:@selector(toggleHistoryAction:) keyEquivalent:@""];
    self.enterReturn = [actions addItemWithTitle:@"" action:@selector(toggleHistoryAction:) keyEquivalent:@""];
    self.singleReturn = [actions addItemWithTitle:@"" action:@selector(toggleHistoryAction:) keyEquivalent:@""];
    self.doubleReturn = [actions addItemWithTitle:@"" action:@selector(toggleHistoryAction:) keyEquivalent:@""];
    self.numberReturn.target = self.doubleReturn.target = self;
    self.enterReturn.target = self.singleReturn.target = self;
    self.historyActions.submenu = actions;
    self.noticeToggle = [self entry:0 action:@selector(toggleReturn:) zh:@"本次启用复制提示粘贴"
             en:@"Enable Paste from Copy Notices for This Session"];
    self.quickToggle = [self entry:0 action:@selector(toggleQuick:) zh:@"本次启用便捷粘贴    ⌥`"
             en:@"Enable Quick Paste for This Session    ⌥`"];
    [self shortcutEntry:ECWorkspace];
    [self shortcutEntry:ECSettings];
    self.keysToggle = [self entry:0 action:@selector(toggleKeys:) zh:@"本次启用全局快捷键"
                              en:@"Enable Global Shortcuts for This Session"];
    [self entry:0 action:@selector(customizeKeys:) zh:@"自定义全局快捷键…" en:@"Customize Global Shortcuts…"];
    NSMutableArray *hints = [NSMutableArray array];
    for (int i = 0; i < ECKeyCount; i++) {
        NSMenuItem *hint = [self.menu addItemWithTitle:@"" action:NULL keyEquivalent:@""];
        hint.indentationLevel = 1;
        hint.enabled = NO;
        [hints addObject:hint];
    }
    self.shortcutHints = hints;
    [self.menu addItem:NSMenuItem.separatorItem];
    [self entry:ECQuit action:run zh:@"退出 EaClip" en:@"Quit EaClip"];
    [self renderLanguage];
}
- (void)install {
    self.item = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    NSImage *icon = [NSImage imageWithSystemSymbolName:@"clipboard" accessibilityDescription:@"EaClip"];
    if (icon) self.item.button.image = icon;
    else self.item.button.title = @"EaClip";
    self.item.button.toolTip = @"EaClip";
    [self buildMenu];
    self.item.menu = self.menu;
}
@end

static EaClipStatus *ecStatus;

// Carbon delivers our own reserved chords instead of a local keyDown.
// Feed the editor without invoking commands or dropping live reservations.
static void ecRecordRegisteredKey(UInt32 identifier) {
    ECShortcutForm *form = ecStatus.shortcutForm;
    if (!form.recording || !form.view.window.isKeyWindow) return;
    if (identifier == ECQueuePaste && ecNext) {
        [form recordKey:kVK_ANSI_N modifiers:cmdKey | optionKey];
        return;
    }
    for (int i = 0; i < ECKeyCount; ++i) {
        ECShortcut key = ecKeys[i];
        if (key.registration && key.eventID == identifier) {
            [form recordKey:key.key modifiers:key.modifiers];
            return;
        }
    }
    for (NSUInteger i = 0; i < ecFlowRows.count; ++i) {
        ECShortcut key = ecFlowKeys[i];
        if (key.registration && key.eventID == identifier) {
            [form recordKey:key.key modifiers:key.modifiers];
            return;
        }
    }
}

static void ecFlowRenderCurrent(void) {
    if (ecStatus.menu) ecFlowMenu(ecStatus.menu,ecStatus.chinese);
}

// Keep the menu as the single owner of registrations and paste permissions.
// GPUI can read status without resolving a pasteboard item or prompting.
enum { ECWorkspaceKeys = 1, ECWorkspaceQuick = 2, ECWorkspaceReturn = 4,
       ECWorkspaceNumbers = 8, ECWorkspaceDouble = 16, ECWorkspaceCustomize = 32, ECWorkspaceNotice = 64,
       ECWorkspaceSingle = 128, ECWorkspaceEnter = 256 };
typedef struct {
    uint32_t flags;
    // Chord storage uses menu tags through 24. Capture presets occupy the
    // next tags, so the panel uses a compact slot after the original array.
    uint8_t chords[ECPanelChordSlot + 1];
} ECWorkspaceState;
_Static_assert(sizeof(ECWorkspaceState) == 32 && ECMaskCount * ECCodeCount <= UINT8_MAX,
               "Keep macos_workspace_controls::Session and the action key table in sync");

static uint8_t ecWorkspaceChord(ECShortcut key) {
    for (int m = 0; m < ECMaskCount; ++m) {
        if (ecMasks[m] != key.modifiers) continue;
        for (int c = 0; c < ECCodeCount; ++c) {
            if (ecCodes[c] == key.key) return (uint8_t)(1 + m * ECCodeCount + c);
        }
    }
    return 0;
}

bool eaclip_workspace_state(ECWorkspaceState *state) {
    if (!NSThread.isMainThread || !ecSend || !ecStatus.menu || !state) return false;
    *state = (ECWorkspaceState){0};
    if (ecHandler) state->flags |= ECWorkspaceKeys;
    if (ecStatus.noticeToggle.state == NSControlStateValueOn) state->flags |= ECWorkspaceNotice;
    if (ecStatus.quickToggle.state == NSControlStateValueOn) state->flags |= ECWorkspaceQuick;
    if (ecStatus.returnToggle.state == NSControlStateValueOn) {
        state->flags |= ECWorkspaceReturn;
        if (ecStatus.numberReturn.state == NSControlStateValueOn) state->flags |= ECWorkspaceNumbers;
        if (ecStatus.doubleReturn.state == NSControlStateValueOn) state->flags |= ECWorkspaceDouble;
        if (ecStatus.singleReturn.state == NSControlStateValueOn) state->flags |= ECWorkspaceSingle;
        if (ecStatus.enterReturn.state == NSControlStateValueOn) state->flags |= ECWorkspaceEnter;
    }
    for (int i = 0; ecHandler && i < ECKeyCount; ++i) {
        ECShortcut key = ecKeys[i];
        if (!key.registration || !ecShortcutWanted(key)) continue;
        UInt32 index = key.action == ECFastCopy ? 0 :
            key.action == ECPanel ? ECPanelChordSlot : key.action;
        if (index < sizeof(state->chords)) state->chords[index] = ecWorkspaceChord(key);
    }
    return true;
}

static bool ecWorkspaceMatches(uint32_t action, uint32_t expected) {
    ECWorkspaceState state;
    if (ecEditingKeys || !eaclip_workspace_state(&state) || state.flags != expected) return false;
    switch (action) {
        case ECWorkspaceKeys: case ECWorkspaceQuick: case ECWorkspaceReturn: case ECWorkspaceCustomize:
        case ECWorkspaceNotice:
            return true;
        case ECWorkspaceNumbers: case ECWorkspaceDouble: case ECWorkspaceSingle: case ECWorkspaceEnter:
            return (state.flags & ECWorkspaceReturn) != 0;
        default: return false;
    }
}

bool eaclip_workspace_customize(uint32_t action, uint32_t expected) {
    if (!NSThread.isMainThread || !ecWorkspaceMatches(ECWorkspaceCustomize, expected)) return false;
    switch (action) {
        case ECResume: case ECShow: case ECPanel: break;
        case ECRegion: case ECRecord: if (!ecCaptureEnabled) return false; break;
        default: return false;
    }
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!ecWorkspaceMatches(ECWorkspaceCustomize, expected) ||
            (!ecCaptureEnabled && ecCaptureAction(action))) return;
        [ecStatus customizeAction:action];
    });
    return true;
}

bool eaclip_workspace_action(uint32_t action, uint32_t expected) {
    if (!NSThread.isMainThread || !ecWorkspaceMatches(action, expected)) return false;
    // Do not run a modal alert while the GPUI view is borrowed. A stale
    // second click cannot turn a permission back on after it was revoked.
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!ecWorkspaceMatches(action, expected)) return;
        switch (action) {
            case ECWorkspaceKeys: [ecStatus toggleKeys:ecStatus.keysToggle]; break;
            case ECWorkspaceQuick: [ecStatus toggleQuick:ecStatus.quickToggle]; break;
            case ECWorkspaceReturn: [ecStatus toggleReturn:ecStatus.returnToggle]; break;
            case ECWorkspaceNotice: [ecStatus toggleReturn:ecStatus.noticeToggle]; break;
            case ECWorkspaceNumbers: [ecStatus toggleHistoryAction:ecStatus.numberReturn]; break;
            case ECWorkspaceDouble: [ecStatus toggleHistoryAction:ecStatus.doubleReturn]; break;
            case ECWorkspaceSingle: [ecStatus toggleHistoryAction:ecStatus.singleReturn]; break;
            case ECWorkspaceEnter: [ecStatus toggleHistoryAction:ecStatus.enterReturn]; break;
            case ECWorkspaceCustomize: [ecStatus customizeKeys:nil]; break;
        }
    });
    return true;
}

uint32_t ec_history_return_shortcuts(void) {
    if (!NSThread.isMainThread || ecToken || ecStatus.returnToggle.state != NSControlStateValueOn)
        return 0;
    return (ecStatus.numberReturn.state == NSControlStateValueOn ? 1u : 0u) |
           (ecStatus.doubleReturn.state == NSControlStateValueOn ? 2u : 0u) |
           (ecStatus.singleReturn.state == NSControlStateValueOn ? 4u : 0u) |
           (ecStatus.enterReturn.state == NSControlStateValueOn ? 8u : 0u);
}

void eaclip_macos_status_language(bool chinese) {
    if (!NSThread.isMainThread || !ecStatus || ecStatus.chinese == chinese) return;
    ecStatus.chinese = chinese;
    [ecStatus renderLanguage];
}

void eaclip_macos_status_capture(bool enabled) {
    if (!NSThread.isMainThread || ecCaptureEnabled == enabled) return;
    ecCaptureEnabled = enabled;
    if (!ecStatus) return; // The first menu render uses the current setting.
    static uint64_t revision;
    uint64_t current = ++revision;
    BOOL failed = NO;
    for (int i = 0; i < ECKeyCount; ++i) {
        ECShortcut *key = &ecKeys[i];
        if (!ecCaptureAction(key->action)) continue;
        if (!enabled) {
            ecReleaseBinding(key);
        } else if (ecShortcutWanted(*key) && !key->registration) {
            if (ecHandler) ecAcquireBinding(key, ecKeys, ecReserveShortcut);
            if (!key->registration && (ecHandler || ecClipboardConflict(ecKeys, *key))) failed = YES;
        }
    }
    ecFlowRegister(enabled);
    for (NSUInteger i=0; enabled && ecHandler && i<ecFlowRows.count; ++i)
        if (!ecFlowKeys[i].disabled && !ecFlowKeys[i].registration) failed = YES;
    [ecStatus renderCapture];
    [ecStatus.shortcutForm refreshCapture];
    if (failed) {
        // Never enter an AppKit modal loop while GPUI is updating settings.
        void (^report)(void) = ^{
            if (revision != current || !ecCaptureEnabled) return;
            [ecStatus showShortcutMessage:[ecStatus shortcutFailuresForCaptureOnly:YES]];
        };
#ifdef EACLIP_STATUS_SMOKE
        report();
#else
        dispatch_async(dispatch_get_main_queue(), report);
#endif
    }
}

bool eaclip_macos_queue_available(void) {
    return NSThread.isMainThread && ecStatus.item != nil;
}

void eaclip_macos_queue_sync(uint64_t token,uint32_t next,uint32_t total,bool busy) {
    if (!NSThread.isMainThread || !ecStatus) return;
    if (token) ec_return_clear();
    if (ecToken != token || busy) ecClearHeld();
    ecToken = token;
    ecWorking = busy;
    ec_quick_queue_sync(token, next, total, busy);
    ecStatus.next = next;
    ecStatus.total = total;
    ecQueueShortcut();
    [ecStatus renderQueue];
}

void eaclip_macos_queue_error(const uint8_t *bytes,size_t len) {
    @autoreleasepool {
        NSString *text = [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!text.length || !ecStatus) return;
            NSAlert *alert = [NSAlert new];
            alert.messageText = ecStatus.chinese ? @"连续粘贴未完成" : @"Paste Queue";
            alert.informativeText = text;
            [alert runModal];
        });
    }
}

bool eaclip_macos_status_install(EaClipAction send, bool chinese) {
    if (!NSThread.isMainThread || !send || ecStatus) return false;
    @try {
        NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
        id saved = [defaults objectForKey:ecShortcutPreference];
        id previous = [defaults objectForKey:ecV2Preference];
        id legacy = [defaults objectForKey:ecLegacyPreference];
        if ([defaults objectIsForcedForKey:ecLegacyPreference]) {
            saved = nil;
            previous = nil;
        } else if ([defaults objectIsForcedForKey:ecV2Preference]) {
            saved = nil;
        }
        if (!ecLoadProfile(saved, previous, legacy, ecKeys)) memcpy(ecKeys, ecDefaults, sizeof(ecKeys));
        ecSend = send;
        ecStatus = [EaClipStatus new];
        ecStatus.chinese = chinese;
        [ecStatus install];
        return ecStatus.item != nil;
    } @catch (NSException *exception) {
        ecSend = NULL;
        ecStatus = nil;
        return false;
    }
}

#ifdef EACLIP_STATUS_SMOKE
#include <stdio.h>
// No system hotkeys, live clipboard, windows or Accessibility objects.
static UInt32 sent, sends, captures, clears, interrupts, quickCopies;
static uint64_t lastToken;
static void receive(UInt32 action, uint64_t token, void *unused) {
    sent = action;
    lastToken = token;
    sends++;
}
uint64_t ec_return_capture(void) { return ++captures; }
void ec_return_clear(void) { clears++; }
bool ec_return_enable(bool enabled) { ec_return_clear(); return true; }
static bool noticeEnabled;
bool ec_notice_paste_enable(bool enabled) { noticeEnabled = enabled; return true; }
void *eaclip_queue_snapshot(int32_t pid) { return NULL; }
void eaclip_queue_release(void *snapshot) {}
void ec_quick_interrupt(void) { interrupts++; }
void ec_quick_copy(void) { ++quickCopies; }
bool ec_quick_enable(bool enabled) { return false; }
void ec_quick_queue_sync(uint64_t token, uint32_t next, uint32_t total, bool busy) {}

// AppKit controls stay offscreen. Registration and storage are entirely fake.
static int ecShortcutSmoke(void) {
    [NSApplication sharedApplication];
    memcpy(ecKeys, ecDefaults, sizeof(ecKeys));
    NSArray *labels = @[@"⌥⌘V", @"⌃⌥⌘V", @"⌥⌘S", @"⌥⌘P", @"⌥⌘B"];
    for (int i = 0; i < ECLegacyKeyCount; ++i) {
        if (![ecChord(ecKeys[i]) isEqualToString:labels[i]]) return 20;
    }
    NSButton *saveButton = [NSButton new];
    ECShortcutForm *form = [[ECShortcutForm alloc] initWithChinese:YES save:saveButton];
    ECShortcut draft[ECKeyCount], decoded[ECKeyCount];
    [form read:draft];
    if (!saveButton.enabled || ![ecEncodeShortcuts(draft) isEqual:ecEncodeShortcuts(ecDefaults)]) return 21;
    [form.codes[0] selectItemWithTag:kVK_ANSI_S];
    [form changed:nil];
    if (saveButton.enabled || ![form.feedback.stringValue containsString:@"⌥⌘S"]) return 22;
    form.boxes[2].state = NSControlStateValueOff;
    [form changed:nil];
    if (!saveButton.enabled || form.masks[2].enabled || form.codes[2].enabled) return 23;
    [form.codes[0] selectItemWithTag:kVK_ANSI_N];
    [form changed:nil];
    if (saveButton.enabled) return 24;
    [form.codes[0] selectItemWithTag:kVK_ANSI_V];
    [form.masks[0] selectItemWithTag:cmdKey | optionKey | shiftKey];
    [form changed:nil];
    if (saveButton.enabled) return 25;
    [form reset:nil];
    [form read:draft];
    if (!saveButton.enabled || ![ecEncodeShortcuts(draft) isEqual:ecEncodeShortcuts(ecDefaults)]) return 26;
    draft[0].key = kVK_ANSI_A; // zero is a valid ANSI key
    draft[2].disabled = YES;
    NSArray *profile = ecEncodeShortcuts(draft);
    if (!ecDecodeShortcuts(profile, decoded) || !decoded[2].disabled || decoded[0].key != kVK_ANSI_A)
        return 27;
    for (id bad in @[@[], @[@(ECQuit), @0, @(cmdKey|optionKey), @0],
                     @[@(ECResume), @0, @(optionKey), @0],
                     @[@(ECResume), @(kVK_ANSI_Grave), @(cmdKey|optionKey), @0],
                     @[@(ECResume), @"V", @(cmdKey|optionKey), @0]]) {
        NSMutableArray *broken = [profile mutableCopy];
        broken[0] = bad;
        if (ecDecodeShortcuts(broken, decoded)) return 28;
    }
    if (![ecEncodeShortcuts(decoded) isEqual:profile]) return 29;
    static int refs[64];
    __block int requests = 0, releases = 0, saves = 0;
    __block BOOL blocked = NO, writeFailure = NO;
    __block NSArray *stored = nil;
    ECReserveKey reserve = ^EventHotKeyRef(ECShortcut key) {
        ++requests;
        if (blocked && key.key == kVK_ANSI_G) return NULL;
        return (EventHotKeyRef)&refs[requests];
    };
    ECReleaseKey releaseKey = ^(EventHotKeyRef ref) { if (ref) ++releases; };
    ECStoreKeys persist = ^BOOL(NSArray *rows) {
        if (writeFailure) return NO;
        ++saves;
        stored = rows;
        return YES;
    };
    if (ecApplyShortcuts(draft, ECStoreOnly, NO, reserve, releaseKey, persist) ||
        requests || releases || saves != 1 || ![stored isEqual:profile]) return 30;
    if (!ecRegisterKeys(reserve) || requests != ECLegacyKeyCount - 1 || ecKeys[2].registration) return 31;
    // Reset is a draft until Save. Duplicate/reserved bindings cannot become active.
    [form reset:nil];
    [form read:draft];
    if (![ecEncodeShortcuts(ecKeys) isEqual:profile]) return 32;
    if (ecApplyShortcuts(draft, ECEditLive, YES, reserve, releaseKey, persist) ||
        requests != ECLegacyKeyCount + 1 || releases != 1 || saves != 2) return 33;
    EventHotKeyRef first = ecKeys[0].registration;
    UInt32 firstID = ecKeys[0].eventID;
    draft[0].modifiers = ecDefaults[1].modifiers;
    draft[1].modifiers = ecDefaults[0].modifiers;
    if (ecApplyShortcuts(draft, ECEditLive, YES, reserve, releaseKey, persist) ||
        ecKeys[1].registration != first || requests != ECLegacyKeyCount + 1 ||
        releases != 1 || saves != 3) return 34;
    if (ecDispatchChord(firstID, YES) != noErr || sent != ECFavorites) return 35;
    NSArray *unchanged = stored;
    EventHotKeyRef oldRegion = ecKeys[2].registration, oldPin = ecKeys[3].registration;
    UInt32 oldPinID = ecKeys[3].eventID;
    draft[2].key = kVK_ANSI_K;
    draft[3].key = kVK_ANSI_G;
    blocked = YES;
    NSString *error = ecApplyShortcuts(draft, ECEditLive, NO, reserve, releaseKey, persist);
    if (![error containsString:@"⌥⌘G"] || saves != 3 || releases != 2 ||
        ecKeys[2].registration != oldRegion || ecKeys[3].registration != oldPin ||
        ![ecEncodeShortcuts(ecKeys) isEqual:unchanged]) return 36;
    blocked = NO;
    writeFailure = YES;
    if (!ecApplyShortcuts(draft, ECEditLive, NO, reserve, releaseKey, persist) || releases != 4 ||
        saves != 3 || ![ecEncodeShortcuts(ecKeys) isEqual:unchanged]) return 37;
    writeFailure = NO;
    draft[2].disabled = YES;
    if (ecApplyShortcuts(draft, ECEditLive, NO, reserve, releaseKey, persist) || releases != 6 ||
        saves != 4 || ecKeys[2].registration || !ecKeys[3].registration ||
        ecDispatchChord(oldPinID, YES) != eventNotHandledErr ||
        ecDispatchChord(ecKeys[3].eventID, YES) != noErr || sent != ECPin) return 38;
    // Exercise the real menu without installing a system status item.
    EaClipStatus *status = ecStatus = [EaClipStatus new];
    ecHandler = (EventHandlerRef)&refs[0];
    ecNext = (EventHotKeyRef)&refs[63];
    ecDown = ecToken;
    ecHeldTarget = &refs[62];
    status.next = 2;
    status.total = 5;
    [status buildMenu];
    if (![status.shortcutHints[2].title containsString:@"Off"] ||
        ![status.shortcutHints[3].title containsString:@"⌥⌘G"]) return 39;
    NSMenu *menu = status.menu;
    NSArray *items = menu.itemArray;
    NSInteger back = [menu indexOfItemWithTarget:status andAction:@selector(toggleReturn:)];
    NSInteger quick = [menu indexOfItemWithTarget:status andAction:@selector(toggleQuick:)];
    if (back < 0 || quick < 0 || ![[menu itemWithTag:ECGallery].title isEqual:@"Local Gallery"]) return 40;
    NSMenuItem *pasteBack = [menu itemAtIndex:back], *quickKey = [menu itemAtIndex:quick];
    pasteBack.state = quickKey.state = NSControlStateValueOn;
    ECWorkspaceState registered;
    if (!eaclip_workspace_state(&registered) || !(registered.flags & ECWorkspaceKeys) ||
        !(registered.flags & ECWorkspaceQuick) || registered.chords[ECRegion] ||
        !registered.chords[ECResume]) return 60;
    ECShortcut before[ECKeyCount];
    memcpy(before, ecKeys, sizeof(before));
    UInt32 calls = sends, captured = captures, cleared = clears;
    if (![[menu itemWithTag:20].title isEqual:@"Select and Copy Image"] ||
        ![[menu itemWithTag:21].title isEqual:@"Select and Pin"] ||
        ![[menu itemWithTag:22].title isEqual:@"Select and Copy Recognized Text"]) return 45;
    eaclip_macos_status_language(true);
    eaclip_macos_status_language(true);
    if (![pasteBack.title hasPrefix:@"本次启用列表回贴"] || ![pasteBack.toolTip containsString:@"历史"] ||
        ![quickKey.title hasPrefix:@"本次启用便捷粘贴"] || ![quickKey.toolTip containsString:@"重音"] ||
        ![status.shortcutHints[2].title containsString:@"已关闭"] ||
        ![[menu itemWithTag:ECPin].title isEqual:@"贴出剪贴板内容    ⌥⌘G"] ||
        ![[menu itemWithTag:ECSettings].title isEqual:@"设置…"] ||
        ![status.queuePaste.title isEqual:@"粘贴下一项   2/5   ⌥⌘N"] ||
        status.queuePaste.hidden || !status.queuePaste.enabled) return 41;
    ecWorking = YES;
    eaclip_macos_status_language(false);
    if (status.menu != menu || ![items isEqual:menu.itemArray] ||
        pasteBack.state != NSControlStateValueOn || quickKey.state != NSControlStateValueOn ||
        status.keysToggle.state != NSControlStateValueOn ||
        ![pasteBack.title hasPrefix:@"Enable Paste Back"] || ![quickKey.title hasPrefix:@"Enable Quick Paste"] ||
        ![status.queuePaste.title isEqual:@"Working…   2/5   ⌥⌘N"] ||
        status.queuePaste.enabled || status.queueCopy.enabled || !status.queueCancel.enabled ||
        ![status.queueCancel.title isEqual:@"Cancel Paste Queue"]) return 42;
    if (ecToken != 7 || ecDown != ecToken || ecHeldTarget != &refs[62] ||
        ecHandler != (EventHandlerRef)&refs[0] || ecNext != (EventHotKeyRef)&refs[63] ||
        memcmp(before, ecKeys, sizeof(before)) || sends != calls || captures != captured || clears != cleared)
        return 43;
    ecWorking = NO;
    ecDown = ecToken = 0;
    ecHeldTarget = NULL;
    ecHandler = NULL;
    ecNext = NULL;
    eaclip_macos_status_language(true);
    if (!status.queuePaste.hidden || !status.queueCancel.hidden || status.keysToggle.state != NSControlStateValueOff)
        return 44;
    NSArray *direct = @[@"框选即复制",@"框选即贴图",@"框选识别并复制",@"框选复制并快存"];
    const NSInteger commands[] = {20,21,22,24};
    for (NSInteger i=0; i<4; ++i) {
        NSMenuItem *item = [menu itemWithTag:commands[i]];
        if (![item.title isEqual:direct[i]] || item.target != status || item.action != @selector(performItem:))
            return 46;
        [status performItem:item];
        if (sent != commands[i] || lastToken || sends != calls+i+1 || captures != captured) return 47;
    }
    [status toggleReturn:pasteBack];
    if (status.historyActions.enabled || ec_history_return_shortcuts()) return 48;
    [status toggleHistoryAction:status.numberReturn];
    if (status.numberReturn.state == NSControlStateValueOn) return 49;
    [status toggleReturn:pasteBack];
    if (!status.historyActions.enabled || ec_history_return_shortcuts() ||
        status.historyActions.submenu.numberOfItems != 4) return 50;
    calls = sends;
    captured = captures;
    cleared = clears;
    [status toggleHistoryAction:status.numberReturn];
    if (ec_history_return_shortcuts() != 1 || clears != cleared+1) return 51;
    [status toggleHistoryAction:status.doubleReturn];
    if (ec_history_return_shortcuts() != 3 || ![status.doubleReturn.title isEqual:@"双击回贴"]) return 52;
    ECWorkspaceState state;
    if (ECWorkspace != 23 || ![[menu itemWithTag:ECWorkspace].title isEqual:@"工作台…"] ||
        !eaclip_workspace_state(&state) || !(state.flags & ECWorkspaceReturn) ||
        !(state.flags & ECWorkspaceNumbers) || !(state.flags & ECWorkspaceDouble) ||
        !ecWorkspaceMatches(ECWorkspaceNumbers, state.flags) ||
        eaclip_workspace_action(ECWorkspaceQuick, state.flags ^ ECWorkspaceQuick) ||
        eaclip_workspace_action(77, state.flags)) return 57;
    uint32_t beforeNotice = state.flags;
    if (noticeEnabled || (state.flags & ECWorkspaceNotice) ||
        !ecWorkspaceMatches(ECWorkspaceNotice, state.flags) ||
        ![status.noticeToggle.title isEqual:@"本次启用复制提示粘贴"]) return 111;
    [status toggleReturn:status.noticeToggle];
    if (!noticeEnabled || !eaclip_workspace_state(&state) ||
        state.flags != (beforeNotice | ECWorkspaceNotice) ||
        eaclip_workspace_action(ECWorkspaceNotice, beforeNotice)) return 112;
    eaclip_macos_status_language(false);
    if (ec_history_return_shortcuts() != 3 || ![status.doubleReturn.title hasPrefix:@"Double-Click"] ||
        ![status.numberReturn.title containsString:@"Number Keys"] || clears != cleared+2) return 53;
    ecToken = 1;
    if (ec_history_return_shortcuts()) return 54;
    ecToken = 0;
    [status toggleHistoryAction:status.numberReturn];
    if (ec_history_return_shortcuts() != 2 || clears != cleared+3) return 55;
    if (![status.singleReturn.title hasPrefix:@"Single-Click"] ||
        ![status.enterReturn.title hasSuffix:@"Return"]) return 120;
    [status toggleHistoryAction:status.enterReturn];
    if (ec_history_return_shortcuts() != 10 || !eaclip_workspace_state(&state) ||
        !(state.flags & ECWorkspaceEnter) || !ecWorkspaceMatches(ECWorkspaceSingle,state.flags))
        return 121;
    [status toggleHistoryAction:status.singleReturn];
    if (ec_history_return_shortcuts() != 12 || clears != cleared+5 ||
        eaclip_workspace_action(ECWorkspaceEnter,state.flags) ||
        !eaclip_workspace_state(&state) || !(state.flags & ECWorkspaceSingle) ||
        state.flags & ECWorkspaceDouble) return 122;
    [status toggleHistoryAction:status.doubleReturn];
    if (ec_history_return_shortcuts() != 10 || clears != cleared+6) return 123;
    ecToken = 42;
    if (ec_history_return_shortcuts()) return 124;
    ecToken = 0;
    [status toggleReturn:pasteBack];
    if (!eaclip_workspace_state(&state) || ecWorkspaceMatches(ECWorkspaceNumbers, state.flags) ||
        (state.flags & (ECWorkspaceReturn | ECWorkspaceNumbers | ECWorkspaceDouble | ECWorkspaceSingle | ECWorkspaceEnter)) ||
        state.chords[ECResume] || state.chords[ECRegion] ||
        ![[menu itemWithTag:ECWorkspace].title isEqual:@"Workspace…"] ||
        ![[menu itemWithTag:ECCopySaveRegion].title isEqual:@"Copy and Quick Save Region"]) return 58;
    if (!(state.flags & ECWorkspaceNotice) || ![status.noticeToggle.title hasPrefix:@"Enable Paste from Copy"] ||
        ![status.noticeToggle.toolTip containsString:@"text field"]) return 113;
    [status toggleReturn:status.noticeToggle];
    if (noticeEnabled || !eaclip_workspace_state(&state) ||
        (state.flags & (ECWorkspaceNotice | ECWorkspaceReturn))) return 114;
    puts("Copy notice paste stayed independent of list shortcuts and rejected stale toggles.");
    [status toggleHistoryAction:status.enterReturn];
    [status toggleHistoryAction:status.singleReturn];
    if (ec_history_return_shortcuts() || ecWorkspaceMatches(ECWorkspaceEnter,state.flags) ||
        ecWorkspaceMatches(ECWorkspaceSingle,state.flags)) return 125;
    // Re-enabling the parent never restores opt-in history actions.
    [status toggleReturn:pasteBack];
    if (ec_history_return_shortcuts() || calls != sends || captured != captures) return 56;
    if (!eaclip_workspace_state(&state) || !(state.flags & ECWorkspaceReturn) ||
        (state.flags & (ECWorkspaceNumbers | ECWorkspaceDouble)) ||
        !ecWorkspaceMatches(ECWorkspaceDouble, state.flags)) return 61;
    ecStatus = nil;
    if (eaclip_workspace_state(&state) || eaclip_workspace_action(ECWorkspaceReturn, 0)) return 59;
    puts("Single-click and Return paste back required explicit session choices and rejected stale changes.");
    puts("Workspace mirrors the active Mac session and rejects stale shortcut changes.");
    return 0;
}

static int ecCaptureToggleSmoke(void) {
    // Use the exported setter, the offscreen menu and the real preference
    // transaction. Only the Carbon calls, alert and preference store are fake.
    static int refs[32];
    __block int requests = 0, releases = 0, pinAttempts = 0;
    __block BOOL blockPin = NO;
    __block NSArray *profile = nil;
    ecReserveShortcut = ^EventHotKeyRef(ECShortcut key) {
        ++requests;
        if (key.action == ECPin) {
            ++pinAttempts;
            if (blockPin) return NULL;
        }
        return key.eventID && requests < 30 ? (EventHotKeyRef)&refs[requests] : NULL;
    };
    ecReleaseShortcut = ^(EventHotKeyRef ref) { if (ref) ++releases; };
    ECStoreKeys save = ^BOOL(NSArray *rows) { profile = rows; return YES; };
    memcpy(ecKeys, ecDefaults, sizeof(ecKeys));
    ecKeys[2].key = kVK_ANSI_K;
    ecKeys[3].key = kVK_ANSI_G;
    NSArray *original = ecEncodeShortcuts(ecKeys);
    eaclip_macos_status_capture(false);
    EaClipStatus *status = ecStatus = [EaClipStatus new];
    [status buildMenu];
    NSMenu *menu = status.menu;
    if (![menu itemWithTag:ECRegion].hidden || !status.shortcutHints[3].hidden ||
        !status.recordSeparator.hidden || [menu itemWithTag:ECWorkspace].hidden) return 62;
    eaclip_macos_status_capture(true);
    if (requests || releases || [menu itemWithTag:ECRegion].hidden || ecHandler) return 63;
    eaclip_macos_status_capture(false);
    ecHandler = (EventHandlerRef)&refs[0];
    ecNext = (EventHotKeyRef)&refs[30];
    ecDown = ecToken = 17;
    ecHeldTarget = &refs[31];
    status.returnToggle.state = status.numberReturn.state = status.quickToggle.state = NSControlStateValueOn;
    if (!ecRegisterKeys(ecReserveShortcut) || requests != 3 ||
        [status shortcutFailuresForCaptureOnly:NO] || ecKeys[2].registration || ecKeys[3].registration)
        return 64;
    EventHotKeyRef resume = ecKeys[0].registration, favorites = ecKeys[1].registration;
    eaclip_macos_status_capture(true);
    UInt32 oldRegion = ecKeys[2].eventID, oldPin = ecKeys[3].eventID;
    if (requests != 5 || !oldRegion || !oldPin || ecSmokeAlert ||
        ecDispatchChord(oldRegion, YES) != noErr || sent != ECRegion) return 65;
    NSButton *saveButton = [NSButton new];
    ECShortcutForm *form = [[ECShortcutForm alloc] initWithChinese:NO save:saveButton];
    status.shortcutForm = form;
    UInt32 calls = sends, captured = captures, cleared = clears, interrupted = interrupts;
    eaclip_macos_status_capture(false);
    eaclip_macos_status_capture(false);
    eaclip_macos_status_language(true);
    for (NSNumber *action in @[@(ECRegion), @(ECPin), @(ECAnnotate), @(ECManage), @(ECRecord),
        @(ECStop), @(ECMultiscreen), @(ECGallery), @(ECQuickSave), @(ECSavePreferences),
        @(ECCopyRegion), @(ECPinRegion), @(ECCopyRegionText), @(ECCopySaveRegion)]) {
        NSMenuItem *item = [menu itemWithTag:action.integerValue];
        if (!item.hidden || item.enabled) return 66;
        [status performItem:item];
        ecOpen(action.unsignedIntValue);
    }
    ECWorkspaceState state;
    if (requests != 5 || releases != 2 || sends != calls || captures != captured || clears != cleared ||
        interrupts != interrupted || ecKeys[2].registration || ecKeys[3].registration ||
        ecDispatchChord(oldPin, YES) != eventNotHandledErr ||
        ecShortcutEvent(ECRegion, YES) != eventNotHandledErr ||
        !eaclip_workspace_state(&state) || state.chords[ECRegion] || !state.chords[ECResume] ||
        state.flags != (ECWorkspaceKeys | ECWorkspaceQuick | ECWorkspaceReturn | ECWorkspaceNumbers) ||
        ![ecEncodeShortcuts(ecKeys) isEqual:original]) return 67;
    if (!form.boxes[2].hidden || !form.codes[3].hidden || !form.masks[2].hidden ||
        form.boxes[4].hidden || status.shortcutHints[4].hidden || !status.shortcutHints[2].hidden ||
        status.queuePaste.hidden || ![[menu itemWithTag:ECSearch].title containsString:@"搜索"]) return 68;
    ECShortcut draft[ECKeyCount];
    [form reset:nil];
    [form read:draft];
    if (![ecEncodeShortcuts(draft) isEqual:original]) return 69;
    [form.codes[4] selectItemWithTag:kVK_ANSI_V];
    [form changed:nil];
    if (saveButton.enabled) return 70; // Reject two active clipboard commands sharing a key.
    [form.codes[4] selectItemWithTag:kVK_ANSI_C];
    [form changed:nil];
    [form read:draft];
    if (!saveButton.enabled || ecApplyShortcuts(draft, ECEditLive, NO, ecReserveShortcut, ecReleaseShortcut, save) ||
        requests != 6 || releases != 3 || ![profile isEqual:ecEncodeShortcuts(ecKeys)] ||
        ecKeys[2].registration || ecKeys[3].registration || ecKeys[4].key != kVK_ANSI_C) return 71;
    EventHotKeyRef search = ecKeys[4].registration;
    blockPin = YES;
    eaclip_macos_status_capture(true);
    eaclip_macos_status_capture(true);
    if (requests != 8 || releases != 3 || !ecKeys[2].registration || ecKeys[3].registration ||
        ![ecSmokeAlert containsString:@"⌥⌘G"] || ![ecSmokeAlert containsString:@"贴出剪贴板内容"] ||
        ![status.shortcutHints[3].title containsString:@"不可用"] || status.shortcutHints[3].hidden ||
        !eaclip_workspace_state(&state) || !state.chords[ECRegion] || form.boxes[2].hidden ||
        [menu itemWithTag:ECRecord].hidden || [menu itemWithTag:ECCopySaveRegion].hidden ||
        status.recordSeparator.hidden) return 72;
    blockPin = NO;
    ecSmokeAlert = nil;
    eaclip_macos_status_capture(false);
    eaclip_macos_status_capture(true);
    if (requests != 10 || releases != 4 || pinAttempts != 3 || ecSmokeAlert ||
        ecDispatchChord(oldRegion, YES) != eventNotHandledErr ||
        ecDispatchChord(oldPin, YES) != eventNotHandledErr || sends != calls ||
        ecKeys[0].registration != resume || ecKeys[1].registration != favorites ||
        ecKeys[4].registration != search || ecDown != 17 || ecToken != 17 ||
        ecHeldTarget != &refs[31] || ecNext != (EventHotKeyRef)&refs[30] ||
        ecHandler != (EventHandlerRef)&refs[0] || clears != cleared ||
        ![profile isEqual:ecEncodeShortcuts(ecKeys)]) return 73;
    for (int i = 0; i < ECKeyCount; ++i) {
        if (ecKeys[i].disabled) {
            if (ecKeys[i].registration || ecKeys[i].eventID) return 74;
            continue;
        }
        if (ecDispatchChord(ecKeys[i].eventID, YES) != noErr || sent != ecKeys[i].action) return 74;
    }
    form.boxes[3].state = NSControlStateValueOff;
    [form read:draft];
    if (ecApplyShortcuts(draft, ECEditLive, NO, ecReserveShortcut, ecReleaseShortcut, save)) return 75;
    eaclip_macos_status_capture(false);
    eaclip_macos_status_capture(true);
    if (requests != 11 || releases != 6 || pinAttempts != 3 || ecKeys[3].registration ||
        !ecKeys[3].disabled || ecSmokeAlert || ![profile isEqual:ecEncodeShortcuts(ecKeys)]) return 76;
    ecToken = ecDown = 0;
    ecHeldTarget = NULL;
    ecHandler = NULL;
    ecNext = NULL;
    ecStatus = nil;
    ecReserveShortcut = nil;
    ecReleaseShortcut = nil;
    puts("Copy and Quick Save dispatched from the status menu and respected the capture switch.");
    puts("Capture toggle preserved clipboard shortcuts and rejected stale Mac actions.");
    return 0;
}

static int ecCaptureConflictSmoke(void) {
    static int refs[16];
    __block int requests = 0, releases = 0, captureRequests = 0;
    __block NSArray *profile = nil;
    ecReserveShortcut = ^EventHotKeyRef(ECShortcut key) {
        if (ecCaptureAction(key.action)) ++captureRequests;
        return ++requests < 16 ? (EventHotKeyRef)&refs[requests] : NULL;
    };
    ecReleaseShortcut = ^(EventHotKeyRef ref) { if (ref) ++releases; };
    ECStoreKeys save = ^BOOL(NSArray *rows) { profile = rows; return YES; };
    eaclip_macos_status_capture(false);
    memcpy(ecKeys, ecDefaults, sizeof(ecKeys));
    ecHandler = (EventHandlerRef)&refs[0];
    if (!ecRegisterKeys(ecReserveShortcut) || requests != 3) return 77;
    EaClipStatus *status = ecStatus = [EaClipStatus new];
    [status buildMenu];
    NSButton *saveButton = [NSButton new];
    ECShortcutForm *form = [[ECShortcutForm alloc] initWithChinese:NO save:saveButton];
    status.shortcutForm = form;
    // Resume precedes Pin in the saved profile, Search follows Region.
    // Neither choice may be erased when it takes a released capture shortcut.
    [form.codes[0] selectItemWithTag:kVK_ANSI_P];
    [form.codes[4] selectItemWithTag:kVK_ANSI_S];
    [form changed:nil];
    ECShortcut draft[ECKeyCount], decoded[ECKeyCount];
    [form read:draft];
    if (!saveButton.enabled || ecApplyShortcuts(draft, ECEditLive, NO, ecReserveShortcut, ecReleaseShortcut, save) ||
        requests != 5 || releases != 2 || captureRequests || !ecDecodeShortcuts(profile, decoded) ||
        decoded[0].key != kVK_ANSI_P || decoded[3].key != kVK_ANSI_P ||
        decoded[4].key != kVK_ANSI_S || decoded[2].key != kVK_ANSI_S) return 78;
    decoded[2].key = decoded[3].key;
    if (ecDecodeShortcuts(ecEncodeShortcuts(decoded), decoded)) return 79;
    memcpy(decoded, draft, sizeof(decoded));
    decoded[0].key = decoded[4].key;
    if (ecDecodeShortcuts(ecEncodeShortcuts(decoded), decoded)) return 80;
    eaclip_macos_status_capture(true);
    if (saveButton.enabled || form.boxes[2].hidden || ![form.feedback.stringValue containsString:@"⌥⌘P"] ||
        !ecApplyShortcuts(draft, ECEditLive, NO, ecReserveShortcut, ecReleaseShortcut, save) ||
        ![ecSmokeAlert containsString:@"Search"] || ![ecSmokeAlert containsString:@"Clipboard (last tab)"] ||
        ![status.shortcutHints[2].title containsString:@"unavailable"] ||
        ![status.shortcutHints[3].title containsString:@"unavailable"] ||
        requests != 5 || releases != 2 || captureRequests ||
        ecDispatchChord(ecKeys[4].eventID, YES) != noErr || sent != ECSearch ||
        ecDispatchChord(ecKeys[0].eventID, YES) != noErr || sent != ECResume) return 81;
    // Simulate a restart with capture already on and no session permission.
    for (int i = 0; i < ECKeyCount; ++i) ecReleaseBinding(&ecKeys[i]);
    ecHandler = NULL;
    ecSmokeAlert = nil;
    if (!ecDecodeShortcuts(profile, ecKeys)) return 82;
    status = ecStatus = [EaClipStatus new];
    [status buildMenu];
    if (requests != 5 || releases != 5 || ![status.shortcutHints[2].title containsString:@"unavailable"])
        return 83;
    ecHandler = (EventHandlerRef)&refs[0];
    if (!ecRegisterKeys(ecReserveShortcut) || requests != 8 || captureRequests ||
        ecKeys[2].registration || ecKeys[3].registration ||
        ![[status shortcutFailuresForCaptureOnly:NO] containsString:@"Search"] ||
        ecDispatchChord(ecKeys[4].eventID, YES) != noErr || sent != ECSearch) return 84;
    // Resolve one collision by editing capture, the other by moving Resume.
    draft[2].key = kVK_ANSI_K;
    draft[0].key = kVK_ANSI_V;
    if (ecApplyShortcuts(draft, ECEditLive, NO, ecReserveShortcut, ecReleaseShortcut, save) ||
        requests != 10 || captureRequests != 1 || releases != 5 || [status shortcutFailuresForCaptureOnly:NO] ||
        ecDispatchChord(ecKeys[2].eventID, YES) != noErr || sent != ECRegion ||
        ecDispatchChord(ecKeys[3].eventID, YES) != noErr || sent != ECPin) return 85;
    for (int i = 0; i < ECKeyCount; ++i) ecReleaseBinding(&ecKeys[i]);
    ecHandler = NULL;
    ecStatus = nil;
    ecReserveShortcut = nil;
    ecReleaseShortcut = nil;
    puts("Clipboard shortcuts took priority over saved capture conflicts after restart.");
    return 0;
}

// No OS registrations, real preferences, screen access or live pasteboard.
static int ecFlowSmoke(void) {
    static int refs[12];
    __block unsigned requests = 0, released = 0;
    ecReserveShortcut = ^EventHotKeyRef(ECShortcut key) {
        ++requests;
        return key.key == kVK_ANSI_X ? NULL : (EventHotKeyRef)&refs[requests%12];
    };
    ecReleaseShortcut = ^(EventHotKeyRef ref) { if (ref) ++released; };
    ecHandler = NULL;
    ecEditingKeys = NO;
    ecCaptureEnabled = YES;
    ecSend = receive;
    memcpy(ecKeys,ecDefaults,sizeof(ecKeys));
    ecStatus = [EaClipStatus new];
    ecStatus.chinese = YES;
    [ecStatus buildMenu];
    NSMenuItem *root = [ecStatus.menu itemWithTag:ECFlows];
    uint8_t scratch[32];
    if (!root || !root.hidden || eaclip_capture_flows_read(scratch,sizeof(scratch))) return 90;
    NSArray *first = @[@[@"复制贴图",@"Copy and pin",@YES,@1],@[@"隐藏",@"Hidden",@NO,@0]];
    NSData *(^wire)(NSArray *) = ^NSData *(NSArray *rows) {
        return [NSJSONSerialization dataWithJSONObject:rows options:0 error:NULL];
    };
    NSData *menu = wire(first);
    if (eaclip_capture_flows_set(menu.bytes,menu.length,NULL,0,0,1) ||
        root.hidden || root.submenu.numberOfItems != 1 || requests || ecFlowMemory) return 91;
    NSMenuItem *old = [root.submenu itemAtIndex:0];
    [ecStatus performItem:old];
    if (sent != ECFlowFirst || lastToken != 1) return 92;
    ecHandler = (EventHandlerRef)&refs[0];
    if (!ecFlowRegister(YES) || requests != 1 || !ecFlowUses(ecChordID(ecFlowKeys[0]))) return 93;
    [ecStatus renderShortcuts];
    UInt32 event = ecFlowKeys[0].eventID, calls = sends;
    if (ecFlowDispatch(event,NO,ecFlowEffective) != noErr ||
        ecFlowDispatch(event,YES,ecFlowEffective-1) != eventNotHandledErr || sends != calls) return 94;
    if (ecFlowDispatch(event,YES,ecFlowEffective) != noErr || sends != calls+1 || lastToken != 1) return 95;
    const uint8_t data[] = {1,2,3};
    int (^apply)(NSArray *) = ^int(NSArray *rows) {
        NSData *bytes = wire(rows);
        return eaclip_capture_flows_set(bytes.bytes,bytes.length,(const uint8_t *)"abc",3,1,2);
    };
    if (apply(@[@[@"重名",@"Duplicate",@YES,@1],first[0]]) != 1 ||
        apply(@[@[@"历史",@"History",@YES,@22]]) != 2 ||
        apply(@[@[@"忙",@"Busy",@YES,@24]]) != 2 ||
        ecFlowRevision != 1 || ecFlowKeys[0].eventID != event || ecFlowMemory) return 96;
    ECShortcut draft[ECKeyCount];
    memcpy(draft,ecKeys,sizeof(draft));
    draft[2].key = kVK_ANSI_A;
    if (!ecShortcutProblem(draft,NO,YES)) return 97;
    NSArray *changed = @[@[@"新",@"New",@YES,@3],first[0]];
    ecFlowWriteFails = YES;
    if (apply(changed) != 3 || released != 1 || ecFlowKeys[0].eventID != event ||
        ecFlowRevision != 1 || ecFlowMemory) return 98;
    ecFlowWriteFails = NO;
    if (apply(changed) != 0 || ecFlowKeys[1].eventID != event ||
        ecFlowRevision != 2 || !ecFlowMemory || root.submenu.numberOfItems != 2 ||
        eaclip_capture_flows_set(menu.bytes,menu.length,data,sizeof(data),1,2) != 1) return 99;
    calls = sends;
    [ecStatus performItem:old];
    if (sends != calls) return 100;
    [ecStatus performItem:[root.submenu itemAtIndex:1]];
    if (sends != calls+1 || sent != ECFlowFirst+1 || lastToken != 2) return 101;
    eaclip_macos_status_language(false);
    if (![[root.submenu itemAtIndex:0].title hasPrefix:@"New"]) return 102;
    ecCaptureEnabled = NO;
    ecFlowRegister(NO);
    [ecStatus renderCapture];
    if (released != 3 || !root.hidden || ecFlowDispatch(event,YES,ecFlowEffective) != eventNotHandledErr)
        return 103;
    ecCaptureEnabled = YES;
    if (!ecFlowRegister(YES) || ecFlowKeys[1].eventID == event) return 104;

    // Give Resume the flow's chord while capture is disabled, then release
    // it by editing Resume, without resaving the flow or cycling hotkeys.
    UInt32 former = ecFlowKeys[1].eventID;
    if (!ecRegisterKeys(ecReserveShortcut)) return 105;
    eaclip_macos_status_capture(false);
    memcpy(draft,ecKeys,sizeof(draft));
    draft[0].key = kVK_ANSI_A;
    ECStoreKeys store = ^BOOL(NSArray *rows) { return rows.count == ECKeyCount; };
    if (ecCommitShortcutForm(draft,YES,NO,store) || !ecKeys[0].registration ||
        ecFlowKeys[0].registration || ecFlowKeys[1].registration) return 106;
    UInt32 clipboard = ecKeys[0].eventID;
    eaclip_macos_status_capture(true);
    UInt32 unaffected = ecFlowKeys[0].eventID;
    if (!unaffected || ecFlowKeys[1].registration ||
        ![[root.submenu itemAtIndex:1].title containsString:@"Shortcut unavailable"]) return 107;
    memcpy(draft,ecKeys,sizeof(draft));
    draft[0].key = kVK_ANSI_V;
    if (!ecCommitShortcutForm(draft,YES,NO,^BOOL(NSArray *rows) { return NO; }) ||
        ecKeys[0].eventID != clipboard || ecFlowKeys[1].registration) return 108;
    if (ecCommitShortcutForm(draft,YES,NO,store)) return 109;
    [ecStatus renderShortcuts];
    UInt32 restored = ecFlowKeys[1].eventID;
    if (!restored || restored == former || restored == clipboard || ecFlowKeys[0].eventID != unaffected ||
        ![[root.submenu itemAtIndex:1].title hasSuffix:@"⌥⌘A"] ||
        ecFlowDispatch(former,YES,ecFlowEffective) != eventNotHandledErr ||
        ecFlowDispatch(clipboard,YES,ecFlowEffective) != eventNotHandledErr ||
        ecDispatchChord(clipboard,YES) != eventNotHandledErr) return 110;
    calls = sends;
    if (ecFlowDispatch(restored,YES,ecFlowEffective) != noErr || sends != calls+1 ||
        sent != ECFlowFirst+1 || lastToken != 2) return 111;

    // With two conflicts, fixing either flow must leave the other dormant
    // and the two clipboard commands operational. A new conflict still fails.
    eaclip_macos_status_capture(false);
    memcpy(draft,ecKeys,sizeof(draft));
    draft[0].key = kVK_ANSI_A;
    draft[4].key = kVK_ANSI_C;
    if (ecCommitShortcutForm(draft,YES,NO,store)) return 112;
    eaclip_macos_status_capture(true);
    if (ecFlowKeys[0].registration || ecFlowKeys[1].registration) return 113;
    NSArray *partial = @[@[@"新",@"New",@YES,@0],first[0]];
    if (ecFlowCommit(partial,wire(partial),3) != 0 || ecFlowKeys[1].registration ||
        !ecKeys[0].registration || !ecKeys[4].registration) return 114;
    if (ecFlowCommit(changed,wire(changed),4) != 2 || ecFlowRevision != 3) return 115;
    NSArray *cleared = @[partial[0],@[@"复制贴图",@"Copy and pin",@YES,@0]];
    if (ecFlowCommit(cleared,wire(cleared),4) != 0 || ecFlowWanted()) return 116;
    for (int i=0; i<ECKeyCount; ++i) ecReleaseBinding(&ecKeys[i]);
    ecFlowRegister(NO);
    ecHandler = NULL;
    ecReserveShortcut = nil;
    ecReleaseShortcut = nil;
    ecStatus = nil;
    puts("Capture action menus rejected stale clicks, rolled back shortcut conflicts and retired old registrations.");
    puts("Releasing a clipboard shortcut restored the capture action without accepting stale events.");
    return 0;
}

// Use the same AppKit controls as the live accessory. Only the fixture's
// defaults and mock registrations are present, never system preferences.
static BOOL ecShortcutPreview(ECShortcutForm *form, NSInteger page) {
    NSString *folder = NSProcessInfo.processInfo.environment[@"EACLIP_SHORTCUT_DEMO"];
    if (!folder.length) return YES;
    NSView *view = form.view;
    NSRect bounds = NSMakeRect(0,0,NSWidth(view.bounds)+32,NSHeight(view.bounds)+28);
    NSWindow *window = [[NSWindow alloc] initWithContentRect:bounds
        styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return NO;
    CGContextRef cg = CGBitmapContextCreate(NULL,NSWidth(bounds)*2,NSHeight(bounds)*2,8,0,space,
        kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(space);
    if (!cg) return NO;
    NSData *png = nil;
    [NSGraphicsContext saveGraphicsState];
    @try {
        // The accessory inherits its background from the live NSAlert.
        // Give the hidden fixture the same opaque surface at Retina scale.
        [window.contentView addSubview:view];
        [view setFrameOrigin:NSMakePoint(16,14)];
        [view layoutSubtreeIfNeeded];
        if (window.visible) return NO;
        CGContextScaleCTM(cg,2,2);
        NSGraphicsContext *graphics = [NSGraphicsContext graphicsContextWithCGContext:cg flipped:NO];
        [NSGraphicsContext setCurrentContext:graphics];
        [[NSColor colorWithWhite:0.95 alpha:1] setFill];
        NSRectFill(bounds);
        [window.contentView displayRectIgnoringOpacity:bounds inContext:graphics];
        CGImageRef raster = CGBitmapContextCreateImage(cg);
        if (!raster) return NO;
        NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithCGImage:raster];
        CGImageRelease(raster);
        png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    } @finally {
        [NSGraphicsContext restoreGraphicsState];
        CGContextRelease(cg);
        [view removeFromSuperview];
        [view setFrameOrigin:NSZeroPoint];
        [window close];
    }
    NSString *file = [NSString stringWithFormat:@"shortcuts-%04ld.png", (long)page];
    return png.length && [png writeToFile:[folder stringByAppendingPathComponent:file] atomically:YES];
}

static int ecOptionalShortcutSmoke(void) {
    ecCaptureEnabled = YES;
    ecToken = 0;
    ecSend = receive;
    memcpy(ecKeys, ecDefaults, sizeof(ecKeys));
    ECShortcut draft[ECKeyCount], decoded[ECKeyCount];
    ecKeys[0].key = kVK_ANSI_A;
    ecKeys[2].disabled = YES;
    NSArray *legacy = [ecEncodeShortcuts(ecKeys) subarrayWithRange:NSMakeRange(0, ECLegacyKeyCount)];
    if (!ecLoadProfile(nil, nil, legacy, decoded) ||
        ![ecEncodeShortcuts(decoded) isEqual:ecEncodeShortcuts(ecKeys)] ||
        ecLoadProfile(legacy, nil, legacy, decoded) ||
        ecLoadProfile(nil, nil, @[], decoded)) return 140;
    for (int i=ECLegacyKeyCount; i<ECKeyCount; ++i) {
        if (!decoded[i].disabled || decoded[i].registration || decoded[i].eventID) return 141;
    }
    // A customized v2 row beyond the legacy five must survive migration.
    memcpy(draft,ecKeys,sizeof(draft));
    draft[19].key = kVK_ANSI_X;
    draft[19].disabled = NO;
    NSArray *previous = [ecEncodeShortcuts(draft) subarrayWithRange:NSMakeRange(0, ECV2KeyCount)];
    if (!ecLoadProfile(nil,previous,legacy,decoded) ||
        ![ecEncodeShortcuts(decoded) isEqual:ecEncodeShortcuts(draft)] ||
        !decoded[ECV2KeyCount].disabled || decoded[ECV2KeyCount].registration ||
        ecLoadProfile(previous,previous,legacy,decoded) ||
        ecLoadProfile(nil,legacy,legacy,decoded)) return 161;
    NSButton *save = [NSButton new];
    ECShortcutForm *form = [[ECShortcutForm alloc] initWithChinese:YES save:save];
    [form reset:nil];
    [form read:draft];
    if (!save.enabled || ![ecEncodeShortcuts(draft) isEqual:ecEncodeShortcuts(ecDefaults)]) return 142;
    for (int page=0; page<3; ++page) {
        form.pages.selectedSegment = page;
        [form changePage:nil];
        for (int i=0; i<ECKeyCount; ++i) {
            BOOL hidden = (i == ECV2KeyCount ? 0 : i / ECKeyPageRows) != page;
            if (form.boxes[i].hidden != hidden || form.masks[i].hidden != hidden ||
                form.codes[i].hidden != hidden || form.recorders[i].hidden != hidden) return 143;
            if (hidden) continue;
            if (!NSContainsRect(form.view.bounds,form.boxes[i].frame) ||
                !NSContainsRect(form.view.bounds,form.recorders[i].frame) ||
                NSIntersectsRect(form.codes[i].frame,form.recorders[i].frame) ||
                NSIntersectsRect(form.feedback.frame,form.codes[i].frame) ||
                NSIntersectsRect(form.pages.frame,form.masks[i].frame)) return 144;
        }
        if (!ecShortcutPreview(form,page)) return 145;
    }
    // Conflicts on a different page are still errors. Reset is global, not
    // limited to onscreen rows. Neither operation changes live bindings.
    form.boxes[16].state = NSControlStateValueOn;
    [form.codes[16] selectItemWithTag:kVK_ANSI_V];
    [form changed:nil];
    if (save.enabled || ![form.feedback.stringValue containsString:@"⌥⌘V"]) return 146;
    form.pages.selectedSegment = 0;
    [form changePage:nil];
    if (save.enabled) return 147;
    [form reset:nil];
    for (NSButton *box in form.boxes) box.state = NSControlStateValueOn;
    [form changed:nil];
    [form read:draft];
    NSArray *profile = ecEncodeShortcuts(draft);
    if (!save.enabled || !ecLoadProfile(profile,previous,legacy,decoded) ||
        ![ecEncodeShortcuts(decoded) isEqual:profile]) return 148;

    static int fake[64];
    __block int requested=0, released=0;
    ecReserveShortcut = ^EventHotKeyRef(ECShortcut key) {
        ++requested;
        return (EventHotKeyRef)&fake[requested];
    };
    ecReleaseShortcut = ^(EventHotKeyRef ref) { if (ref) ++released; };
    ecHandler = (EventHandlerRef)&fake[0];
    ecStatus = [EaClipStatus new];
    ecStatus.shortcutForm = form;
    [ecStatus buildMenu];
    // An activation failure near the end of the list rolls back all earlier
    // acquisitions and does not save a partially installed profile.
    memcpy(ecKeys,ecDefaults,sizeof(ecKeys));
    if (!ecRegisterKeys(ecReserveShortcut) || requested != ECLegacyKeyCount) return 149;
    __block int saves = 0;
    ECStoreKeys persist = ^BOOL(NSArray *rows) { ++saves; return [rows isEqual:profile]; };
    NSString *failure = ecApplyShortcuts(draft, ECEditLive, NO, ^EventHotKeyRef(ECShortcut key) {
        return key.action == ECRecord ? NULL : ecReserveShortcut(key);
    },ecReleaseShortcut,persist);
    if (!failure || saves || released != requested-ECLegacyKeyCount ||
        ![ecEncodeShortcuts(ecKeys) isEqual:ecEncodeShortcuts(ecDefaults)]) return 150;
    if (ecCommitShortcutForm(draft,YES,NO,persist) || saves != 1) return 151;
    [ecStatus renderShortcuts];
    ECWorkspaceState state;
    if (!eaclip_workspace_state(&state) || state.chords[ECRegion] != 19 ||
        state.chords[ECRecord] != 18 || state.chords[ECCopyRegionText] != 15 ||
        state.chords[ECPanelChordSlot] != 88 || state.chords[0] != 3 || state.chords[ECStop] != 90) return 152;
    UInt32 oldRecord = ecKeys[16].eventID;
    for (int i=0; i<ECKeyCount; ++i) {
        ECShortcut key = ecKeys[i];
        NSMenuItem *item = [ecStatus.menu itemWithTag:key.action];
        if (!key.registration || (key.action != ECResume && (!item || item.hidden ||
            ![item.title containsString:ecChord(key)]))) return 153;
        UInt32 before = sends, copied = quickCopies;
        if (ecDispatchChord(key.eventID,YES) != noErr || ecDispatchChord(key.eventID,NO) != noErr) return 154;
        if (key.action == ECFastCopy) {
            if (sends != before || quickCopies != copied + 1) return 155;
        } else if (sends != before + 1 || sent != key.action || quickCopies != copied) return 156;
    }
    form.pages.selectedSegment = 1;
    [form changePage:nil];
    eaclip_macos_status_capture(false);
    if (form.pages.selectedSegment != 0 || [form.pages isEnabledForSegment:1] ||
        !eaclip_workspace_state(&state) || state.chords[ECRecord] || !state.chords[0] ||
        state.chords[ECCopyRegionText] || ecDispatchChord(oldRecord,YES) != eventNotHandledErr) return 157;
    UInt32 beforePanel = sends, targets = captures;
    if ([ecStatus.menu itemWithTag:ECPanel].hidden || !state.chords[ECPanelChordSlot] ||
        ecDispatchChord(ecKeys[ECV2KeyCount].eventID,YES) != noErr ||
        sent != ECPanel || captures != targets || lastToken || sends != beforePanel + 1) return 162;
    [ecStatus performItem:[ecStatus.menu itemWithTag:ECPanel]];
    if (sent != ECPanel || captures != targets || lastToken || sends != beforePanel + 2) return 163;
    [form reset:nil];
    [form read:decoded];
    if (decoded[16].disabled || decoded[9].disabled || !decoded[6].disabled) return 158;
    for (int i = 0; i < ECKeyCount; ++i)
        if (!ecCaptureAction(decoded[i].action)) decoded[i].disabled = YES;
    if (ecRequestsShortcuts(decoded)) return 164;
    decoded[ECV2KeyCount].disabled = NO;
    if (!ecRequestsShortcuts(decoded)) return 165;
    eaclip_macos_status_capture(true);
    if (![form.pages isEnabledForSegment:1] || !eaclip_workspace_state(&state) ||
        !state.chords[ECRecord] || ecDispatchChord(oldRecord,YES) != eventNotHandledErr) return 159;
    for (int i=0; i<ECKeyCount; ++i) ecReleaseBinding(&ecKeys[i]);
    if (requested != released) return 160;
    ecHandler = NULL;
    ecReserveShortcut = nil;
    ecReleaseShortcut = nil;
    ecStatus = nil;
    puts("Global shortcuts migrated v1 and v2 profiles and exercised 17 optional commands, including the favorites panel without paste back.");
    return 0;
}

static int ecRecorderSmoke(void) {
    memcpy(ecKeys, ecDefaults, sizeof(ecKeys));
    NSButton *save = [NSButton new], *only = [NSButton new];
    ECShortcutForm *form = [[ECShortcutForm alloc] initWithChinese:YES save:save];
    form.saveOnly = only;
    void (^press)(unsigned short, NSEventModifierFlags) = ^(unsigned short key, NSEventModifierFlags flags) {
        [form recordEvent:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
            modifierFlags:flags timestamp:0 windowNumber:0 context:nil characters:@""
            charactersIgnoringModifiers:@"" isARepeat:NO keyCode:key]];
    };
    NSEventModifierFlags chord = NSEventModifierFlagControl | NSEventModifierFlagCommand;
    ECShortcut draft[ECKeyCount];
    [form recordAction:ECRecord];
    if (form.pages.selectedSegment != 2 || form.recording != form.recorders[16] ||
        !form.keyMonitor || save.enabled || only.enabled) return 170;
    press(kVK_ANSI_A,NSEventModifierFlagCommand);
    if (!form.recording || form.boxes[16].state || save.enabled) return 171;
    press(kVK_Escape,0);
    if (form.keyMonitor || form.recording || !save.enabled || !only.enabled || form.boxes[16].state) return 172;
    [form recordAction:ECPanel];
    press(kVK_ANSI_4,chord | NSEventModifierFlagShift | NSEventModifierFlagOption);
    [form read:draft];
    if (form.pages.selectedSegment || draft[ECV2KeyCount].disabled ||
        ![ecChord(draft[ECV2KeyCount]) isEqual:@"⌃⌥⇧⌘4"] || !save.enabled) return 173;
    [form recordAction:ECPanel];
    press(kVK_Delete,0);
    if (form.boxes[ECV2KeyCount].state || !save.enabled) return 174;
    [form recordAction:ECRegion];
    press(kVK_ANSI_V,NSEventModifierFlagOption | NSEventModifierFlagCommand);
    if (save.enabled || only.enabled || ![form.feedback.stringValue containsString:@"⌥⌘V"]) return 175;
    [form recordAction:ECRegion];
    form.pages.selectedSegment = 1;
    [form changePage:nil];
    if (form.recording || form.keyMonitor || save.enabled) return 176;
    [form reset:nil];
    [form recordAction:ECResume];
    press(kVK_ANSI_A,chord);
    [form read:draft];
    if (!save.enabled || ![ecChord(draft[0]) isEqual:@"⌃⌘A"] || ecKeys[0].key != kVK_ANSI_V) return 177;

    static int refs[ECKeyCount];
    __block int held = 0, saved = 0;
    __block BOOL busy = YES;
    ecReserveShortcut = ^EventHotKeyRef(ECShortcut key) {
        if (busy && key.action == ECFavorites) return NULL;
        return (EventHotKeyRef)&refs[held++];
    };
    ecReleaseShortcut = ^(EventHotKeyRef ref) { --held; };
    ECStoreKeys persist = ^BOOL(NSArray *rows) { ++saved; return YES; };
    if (!ecCommitShortcutForm(draft,YES,YES,persist) || held || saved || ecHandler ||
        ecKeys[0].key != kVK_ANSI_V) return 178;
    busy = NO;
    if (!ecCommitShortcutForm(draft,YES,NO,^BOOL(NSArray *rows) { return NO; }) ||
        held || ecHandler || ecKeys[0].key != kVK_ANSI_V) return 179;
    if (ecCommitShortcutForm(draft,NO,NO,persist) || held || ecHandler || saved != 1) return 180;
    if (ecCommitShortcutForm(draft,YES,NO,persist) || held != ECLegacyKeyCount || !ecHandler ||
        saved != 2 || ![ecChord(ecKeys[0]) isEqual:@"⌃⌘A"] ||
        ecDispatchChord(ecKeys[0].eventID,YES) != noErr || sent != ECResume) return 181;
    for (int i = 0; i < ECKeyCount; ++i) draft[i].disabled = YES;
    if (ecCommitShortcutForm(draft,YES,NO,persist) || ecHandler || held || saved != 3) return 182;
    ecReserveShortcut = nil;
    ecReleaseShortcut = nil;
    puts("Recorded Mac shortcuts, cancelled edits, rolled back activation and dispatched the newly enabled binding.");
    return 0;
}

int main(void) {
    @autoreleasepool {
        memcpy(ecKeys, ecDefaults, sizeof(ecKeys));
        ecSend = receive;
        if (ECResume != 19 || ECFavorites != 12 || ECShow != 1) return 1;
        if (ecRegisterKeys(^EventHotKeyRef(ECShortcut key) { return NULL; })) return 2;
        if (ecShortcutEvent(ECResume, YES) != eventNotHandledErr || sends || captures) return 3;
        if (!ecRegisterKeys(^EventHotKeyRef(ECShortcut key) {
            if (key.action != ECFavorites || key.key != kVK_ANSI_V ||
                key.modifiers != (cmdKey | optionKey | controlKey)) return NULL;
            return (EventHotKeyRef)&sent;
        })) return 4;
        if (ecShortcutEvent(ECResume, YES) != eventNotHandledErr || sends || captures) return 5;
        if (ecShortcutEvent(ECFavorites, YES) != noErr || sent != ECFavorites || lastToken != 1) return 6;
        if (ecShortcutEvent(ECFavorites, NO) != noErr || sends != 1 || captures != 1) return 7;
        if (!ecRegisterKeys(^EventHotKeyRef(ECShortcut key) {
            if (key.action == ECFavorites || key.modifiers != (cmdKey | optionKey)) return NULL;
            return (EventHotKeyRef)&sent;
        })) return 8;
        if (ecShortcutEvent(ECFavorites, YES) != eventNotHandledErr || captures != 1) return 9;
        if (ecShortcutEvent(ECResume, YES) != noErr || sent != ECResume || lastToken != 2) return 10;
        ecOpen(ECShow);
        if (sent != ECShow || lastToken != 3 || sends != 3 || clears) return 11;
        if (ecShortcutEvent(ECSearch, YES) != noErr || sent != ECSearch || lastToken != 4) return 15;
        ecToken = 7; // No return snapshot while a queue is armed.
        for (NSNumber *tag in @[@(ECSearch), @(ECRegion), @(ECPin)]) {
            if (ecShortcutEvent(tag.unsignedIntValue, YES) != noErr || lastToken != 0) return 12;
        }
        if (sends != 7 || clears != 3 || captures != 4) return 13;
        if (ecShortcutEvent(ECQuit, YES) != eventNotHandledErr || sends != 7) return 14;
        int result = ecShortcutSmoke();
        if (result) return result;
        result = ecCaptureToggleSmoke();
        if (result) return result;
        result = ecCaptureConflictSmoke();
        if (result) return result;
        result = ecFlowSmoke();
        if (result) return result;
        result = ecOptionalShortcutSmoke();
        if (result) return result;
        result = ecRecorderSmoke();
        if (result) return result;
        puts("History and Favorites passed independent shortcut and target checks.");
        puts("Shortcut editor, preferences, conflict rollback and dispatch passed.");
        puts("Status menu language changes preserved queue, checkmarks and shortcut registrations.");
        puts("History number and double-click paste back stayed opt-in and session-only.");
    }
    return 0;
}
#endif
