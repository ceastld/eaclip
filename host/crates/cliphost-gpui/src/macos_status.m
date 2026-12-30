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
extern uint64_t ec_return_capture(void);
extern void ec_return_clear(void);
enum { ECShow = 1, ECRegion, ECPin, ECAnnotate, ECManage, ECRecord, ECStop, ECQuit,
       ECMultiscreen, ECGallery, ECQuickSave, ECFavorites,
       ECQueueCopy, ECQueuePaste, ECQueueCancel, ECSettings, ECSearch, ECSavePreferences, ECResume,
       ECCopyRegion = 20, ECPinRegion, ECCopyRegionText, ECWorkspace };
static EaClipAction ecSend;
static const OSType ecSignature = 0x4541434C; // EACL
#import "macos_shortcuts.h"
static BOOL ecEditingKeys;
static EventHandlerRef ecHandler;
static EventHotKeyRef ecNext;
static uint64_t ecToken, ecDown;
static int32_t ecReceiver;
static void *ecHeldTarget;
static BOOL ecWorking;

static void ecOpen(uint32_t action) {
    uint64_t token = 0;
    if (action == ECShow || action == ECFavorites || action == ECResume ||
        (action == ECSearch && !ecToken)) token = ec_return_capture();
    else ec_return_clear();
    ecSend(action, token, NULL);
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
        if (ecKeys[i].action != action || !ecKeys[i].registration) continue;
        if (pressed) ecOpen(action);
        return noErr;
    }
    return eventNotHandledErr;
}

static OSStatus ecDispatchChord(UInt32 identifier, BOOL pressed) {
    for (int i = 0; i < ECKeyCount; ++i) {
        if (ecKeys[i].registration && ecChordID(ecKeys[i]) == identifier)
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
    if (ecEditingKeys) return noErr;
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
    return ecDispatchChord(key.id, GetEventKind(event) == kEventHotKeyPressed);
}

static void ecDisable(void) {
    for (int i = 0; i < ECKeyCount; i++) {
        if (ecKeys[i].registration) UnregisterEventHotKey(ecKeys[i].registration);
        ecKeys[i].registration = NULL;
    }
    if (ecHandler) RemoveEventHandler(ecHandler);
    ecHandler = NULL;
    ecQueueShortcut();
}

// Registration is independent so one busy chord cannot disable the others.
static BOOL ecRegisterKeys(ECReserveKey registerKey) {
    BOOL any = NO;
    for (int i = 0; i < ECKeyCount; i++) {
        ecKeys[i].registration = ecKeys[i].disabled ? NULL : registerKey(ecKeys[i]);
        if (ecKeys[i].registration) any = YES;
    }
    return any;
}

static EventHotKeyRef ecReserveShortcut(ECShortcut key) {
    EventHotKeyID hotkey = {ecSignature, ecChordID(key)};
    EventHotKeyRef ref = NULL;
    if (RegisterEventHotKey(key.key, key.modifiers, hotkey,
                            GetApplicationEventTarget(), 0, &ref) != noErr) return NULL;
    return ref;
}

static BOOL ecEnable(void) {
    BOOL requested = NO;
    for (int i = 0; i < ECKeyCount; ++i) requested |= !ecKeys[i].disabled;
    if (!requested) return NO;
    EventTypeSpec types[] = {{kEventClassKeyboard,kEventHotKeyPressed},{kEventClassKeyboard,kEventHotKeyReleased}};
    EventHandlerRef handler = NULL;
    if (InstallApplicationEventHandler(ecPressed, 2, types, NULL, &handler) != noErr) return NO;
    ecHandler = handler;
    BOOL any = ecRegisterKeys(^EventHotKeyRef(ECShortcut key) { return ecReserveShortcut(key); });
    if (!any) {
        ecDisable();
        return NO;
    }
    ecQueueShortcut();
    return YES;
}

@interface EaClipStatus : NSObject
@property(strong) NSStatusItem *item;
@property(strong) NSMenu *menu;
@property BOOL chinese;
@property(strong) NSMenuItem *queueCopy, *queuePaste, *queueCancel, *queueSeparator;
@property(strong) NSArray<NSMenuItem *> *shortcutHints;
@property(strong) NSMenuItem *keysToggle, *quickToggle;
@property(strong) NSMenuItem *returnToggle, *historyActions, *numberReturn, *doubleReturn;
@property NSUInteger next, total;
@end

@implementation EaClipStatus
- (void)performItem:(NSMenuItem *)sender {
    if (!ecSend) return;
    ec_quick_interrupt();
    if (sender.tag >= ECQueueCopy && sender.tag <= ECQueueCancel) {
        if (!ecToken || (ecWorking && sender.tag != ECQueueCancel)) return;
        uint64_t token = ecToken;
        void *target = sender.tag == ECQueuePaste ? eaclip_queue_snapshot(ecFront()) : NULL;
        ecSend((uint32_t)sender.tag,token,target);
    } else ecOpen((uint32_t)sender.tag);
}
- (void)renderShortcuts {
    self.keysToggle.state = ecHandler ? NSControlStateValueOn : NSControlStateValueOff;
    for (int i = 0; i < ECKeyCount; ++i) {
        ECShortcut key = ecKeys[i];
        NSMenuItem *hint = self.shortcutHints[i];
        NSString *name = ecShortcutName(key.action, self.chinese);
        NSString *chord = key.disabled ? (self.chinese ? @"已关闭" : @"Off") : ecChord(key);
        NSString *suffix = ecHandler && !key.disabled && !key.registration ?
            (self.chinese ? @"（不可用）" : @" (unavailable)") : @"";
        hint.title = [NSString stringWithFormat:@"%@    %@%@", chord, name, suffix];
        if (key.action != ECResume) {
            NSMenuItem *item = [self.menu itemWithTag:key.action];
            item.title = key.registration ? [NSString stringWithFormat:@"%@    %@", name, chord] : name;
        }
    }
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
- (void)toggleKeys:(NSMenuItem *)sender {
    (void)sender;
    if (ecEditingKeys) return;
    NSString *message = nil;
    if (ecHandler) {
        ecDisable();
    } else {
        BOOL active = ecEnable();
        NSMutableArray *busy = [NSMutableArray array];
        for (int i = 0; i < ECKeyCount; ++i) {
            if (ecKeys[i].disabled || ecKeys[i].registration) continue;
            [busy addObject:[NSString stringWithFormat:@"%@  %@", ecChord(ecKeys[i]),
                            ecShortcutName(ecKeys[i].action, self.chinese)]];
        }
        if (busy.count) {
            NSString *note = active ?
                (self.chinese ? @"以下快捷键可能已被占用，其余已启用。" :
                 @"These shortcuts may be in use. The others are enabled.") :
                (self.chinese ? @"以下快捷键不可用，本次未启用全局快捷键。" :
                 @"These shortcuts are unavailable. No global shortcuts were enabled.");
            message = [NSString stringWithFormat:@"%@\n\n%@", note, [busy componentsJoinedByString:@"\n"]];
        } else if (!active) {
            message = self.chinese ? @"请先在“自定义全局快捷键…”中勾选至少一项。" :
                @"Select at least one action in Customize Global Shortcuts first.";
        }
    }
    [self renderShortcuts];
    [self renderQueue];
    if (message) {
        NSAlert *alert = [NSAlert new];
        alert.messageText = self.chinese ? @"全局快捷键" : @"Global Shortcuts";
        alert.informativeText = message;
        [alert runModal];
    }
}
- (void)customizeKeys:(NSMenuItem *)sender {
    (void)sender;
    if (!ecSend || ecEditingKeys) return;
    ecEditingKeys = YES;
    @try {
        ecClearHeld();
        ec_quick_interrupt();
        ec_return_clear();
        BOOL zh = self.chinese;
        NSAlert *alert = [NSAlert new];
        alert.messageText = zh ? @"自定义全局快捷键" : @"Customize Global Shortcuts";
        alert.informativeText = ecHandler ?
            (zh ? @"保存后立即生效。下次启动仍需手动启用。全部取消勾选会关闭本次全局快捷键。" :
                  @"Changes take effect when saved. Enable again after relaunch. Unchecking all turns off global shortcuts for this session.") :
            (zh ? @"仅保存键位。勾选菜单栏的“本次启用全局快捷键”后才会检查系统占用并生效。" :
                  @"Saving keeps shortcuts off. Choose Enable Global Shortcuts for This Session to check availability and activate them.");
        NSButton *save = [alert addButtonWithTitle:zh ? @"保存" : @"Save"];
        [alert addButtonWithTitle:zh ? @"取消" : @"Cancel"].keyEquivalent = @"\033";
        ECShortcutForm *form = [[ECShortcutForm alloc] initWithChinese:zh save:save];
        alert.accessoryView = form.view;
        if (@available(macOS 14.0, *)) [NSApp activate];
        else [NSApp activateIgnoringOtherApps:YES];
        while ([alert runModal] == NSAlertFirstButtonReturn) {
            ECShortcut draft[ECKeyCount];
            [form read:draft];
            NSString *error = ecApplyShortcuts(draft, ecHandler != NULL, zh,
                ^EventHotKeyRef(ECShortcut key) { return ecReserveShortcut(key); },
                ^(EventHotKeyRef ref) { UnregisterEventHotKey(ref); },
                ^BOOL(NSArray *rows) { return ecWriteShortcuts(rows); });
            if (error) {
                form.feedback.textColor = NSColor.systemRedColor;
                form.feedback.stringValue = error;
                continue;
            }
            BOOL any = NO;
            for (int i = 0; i < ECKeyCount; ++i) any |= !ecKeys[i].disabled;
            if (!any && ecHandler) ecDisable();
            [self renderShortcuts];
            [self renderQueue];
            break;
        }
    } @finally {
        ecEditingKeys = NO;
    }
}
- (void)quickCopy:(NSMenuItem *)sender {
    ec_return_clear();
    ec_quick_copy();
}
- (void)toggleReturn:(NSMenuItem *)sender {
    if (sender != self.returnToggle) return;
    bool enabled = sender.state != NSControlStateValueOn;
    if (ec_return_enable(enabled)) {
        sender.state = enabled ? NSControlStateValueOn : NSControlStateValueOff;
        self.historyActions.enabled = enabled;
        self.numberReturn.state = self.doubleReturn.state = NSControlStateValueOff;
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
        (sender != self.numberReturn && sender != self.doubleReturn)) return;
    // A change applies to the next invocation only. Don't turn a click on
    // the still-visible list into a paste by changing an open session.
    ec_return_clear();
    sender.state = sender.state == NSControlStateValueOn ? NSControlStateValueOff : NSControlStateValueOn;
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
        if (item.action == @selector(toggleReturn:))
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
    self.doubleReturn.title = self.chinese ? @"双击回贴" : @"Double-Click to Paste Back";
    self.doubleReturn.toolTip = self.chinese ?
        @"上方显示目标应用时，单击选择历史记录，双击回贴。其他时候仍按列表复制方式操作。" :
        @"With a destination shown, click to select a history item and double-click to paste. Otherwise the usual copy setting applies.";
    [self renderShortcuts];
    [self renderQueue];
}
- (void)buildMenu {
    self.menu = [[NSMenu alloc] initWithTitle:@"EaClip"];
    self.menu.autoenablesItems = NO;
    SEL run = @selector(performItem:);
    [self entry:ECShow action:run zh:@"显示剪贴板历史" en:@"Show Clipboard History"];
    [self entry:ECFavorites action:run zh:@"显示收藏" en:@"Show Favorites"];
    [self entry:ECSearch action:run zh:@"搜索历史与收藏…" en:@"Search History and Favorites…"];
    [self entry:0 action:@selector(quickCopy:) zh:@"便捷复制…" en:@"Quick Copy…"];
    _queueSeparator = NSMenuItem.separatorItem;
    [self.menu addItem:_queueSeparator];
    _queuePaste = [self entry:ECQueuePaste action:run zh:@"" en:@""];
    _queueCopy = [self entry:ECQueueCopy action:run zh:@"复制下一项" en:@"Copy Next"];
    _queueCancel = [self entry:ECQueueCancel action:run zh:@"取消连续粘贴" en:@"Cancel Paste Queue"];
    [self entry:ECRegion action:run zh:@"选区截图与标注" en:@"Capture Region"];
    [self entry:ECCopyRegion action:run zh:@"框选即复制" en:@"Select and Copy Image"];
    [self entry:ECPinRegion action:run zh:@"框选即贴图" en:@"Select and Pin"];
    [self entry:ECCopyRegionText action:run zh:@"框选识别并复制" en:@"Select and Copy Recognized Text"];
    [self entry:ECQuickSave action:run zh:@"框选后直接保存" en:@"Capture Region and Save"];
    [self entry:ECSavePreferences action:run zh:@"保存与输出…" en:@"Save & Output…"];
    [self entry:ECMultiscreen action:run zh:@"跨屏截图与标注" en:@"Capture Across Displays"];
    [self entry:ECPin action:run zh:@"贴出剪贴板内容" en:@"Pin Clipboard"];
    [self entry:ECAnnotate action:run zh:@"标注剪贴板图片" en:@"Annotate Clipboard Image"];
    [self entry:ECManage action:run zh:@"管理贴图" en:@"Manage Pins"];
    [self entry:ECGallery action:run zh:@"本地图库" en:@"Local Gallery"];
    [self.menu addItem:NSMenuItem.separatorItem];
    [self entry:ECRecord action:run zh:@"录制屏幕…" en:@"Record Display…"];
    [self entry:ECStop action:run zh:@"停止录屏" en:@"Stop Recording"];
    [self.menu addItem:NSMenuItem.separatorItem];
    self.returnToggle = [self entry:0 action:@selector(toggleReturn:) zh:@"本次启用列表回贴    ⌘↩"
             en:@"Enable Paste Back from Lists for This Session    ⌘↩"];
    self.historyActions = [self entry:0 action:NULL zh:@"历史快捷回贴" en:@"History Paste Back Shortcuts"];
    self.historyActions.enabled = NO;
    NSMenu *actions = [[NSMenu alloc] initWithTitle:self.historyActions.title];
    actions.autoenablesItems = NO;
    self.numberReturn = [actions addItemWithTitle:@"" action:@selector(toggleHistoryAction:) keyEquivalent:@""];
    self.doubleReturn = [actions addItemWithTitle:@"" action:@selector(toggleHistoryAction:) keyEquivalent:@""];
    self.numberReturn.target = self.doubleReturn.target = self;
    self.historyActions.submenu = actions;
    self.quickToggle = [self entry:0 action:@selector(toggleQuick:) zh:@"本次启用便捷粘贴    ⌥`"
             en:@"Enable Quick Paste for This Session    ⌥`"];
    [self entry:ECWorkspace action:run zh:@"工作台…" en:@"Workspace…"];
    [self entry:ECSettings action:run zh:@"设置…" en:@"Settings…"];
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

// Keep the menu as the single owner of registrations and paste permissions.
// GPUI can read status without resolving a pasteboard item or prompting.
enum { ECWorkspaceKeys = 1, ECWorkspaceQuick = 2, ECWorkspaceReturn = 4,
       ECWorkspaceNumbers = 8, ECWorkspaceDouble = 16, ECWorkspaceCustomize = 32 };
typedef struct {
    uint32_t flags;
    char clipboard[32], capture[32];
} ECWorkspaceState;

bool eaclip_workspace_state(ECWorkspaceState *state) {
    if (!NSThread.isMainThread || !ecSend || !ecStatus.menu || !state) return false;
    *state = (ECWorkspaceState){0};
    if (ecHandler) state->flags |= ECWorkspaceKeys;
    if (ecStatus.quickToggle.state == NSControlStateValueOn) state->flags |= ECWorkspaceQuick;
    if (ecStatus.returnToggle.state == NSControlStateValueOn) {
        state->flags |= ECWorkspaceReturn;
        if (ecStatus.numberReturn.state == NSControlStateValueOn) state->flags |= ECWorkspaceNumbers;
        if (ecStatus.doubleReturn.state == NSControlStateValueOn) state->flags |= ECWorkspaceDouble;
    }
    for (int i = 0; ecHandler && i < ECKeyCount; ++i) {
        ECShortcut key = ecKeys[i];
        if (!key.registration || key.disabled) continue;
        char *label = key.action == ECResume ? state->clipboard : key.action == ECRegion ? state->capture : NULL;
        if (label && ![ecChord(key) getCString:label maxLength:32 encoding:NSUTF8StringEncoding]) label[0] = 0;
    }
    return true;
}

static bool ecWorkspaceMatches(uint32_t action, uint32_t expected) {
    ECWorkspaceState state;
    if (ecEditingKeys || !eaclip_workspace_state(&state) || state.flags != expected) return false;
    switch (action) {
        case ECWorkspaceKeys: case ECWorkspaceQuick: case ECWorkspaceReturn: case ECWorkspaceCustomize:
            return true;
        case ECWorkspaceNumbers: case ECWorkspaceDouble:
            return (state.flags & ECWorkspaceReturn) != 0;
        default: return false;
    }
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
            case ECWorkspaceNumbers: [ecStatus toggleHistoryAction:ecStatus.numberReturn]; break;
            case ECWorkspaceDouble: [ecStatus toggleHistoryAction:ecStatus.doubleReturn]; break;
            case ECWorkspaceCustomize: [ecStatus customizeKeys:nil]; break;
        }
    });
    return true;
}

uint32_t ec_history_return_shortcuts(void) {
    if (!NSThread.isMainThread || ecToken || ecStatus.returnToggle.state != NSControlStateValueOn)
        return 0;
    return (ecStatus.numberReturn.state == NSControlStateValueOn ? 1u : 0u) |
           (ecStatus.doubleReturn.state == NSControlStateValueOn ? 2u : 0u);
}

void eaclip_macos_status_language(bool chinese) {
    if (!NSThread.isMainThread || !ecStatus || ecStatus.chinese == chinese) return;
    ecStatus.chinese = chinese;
    [ecStatus renderLanguage];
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
        id saved = [NSUserDefaults.standardUserDefaults objectForKey:ecShortcutPreference];
        if (!ecDecodeShortcuts(saved, ecKeys)) memcpy(ecKeys, ecDefaults, sizeof(ecKeys));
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
static UInt32 sent, sends, captures, clears;
static uint64_t lastToken;
static void receive(UInt32 action, uint64_t token, void *unused) {
    sent = action;
    lastToken = token;
    sends++;
}
uint64_t ec_return_capture(void) { return ++captures; }
void ec_return_clear(void) { clears++; }
bool ec_return_enable(bool enabled) { ec_return_clear(); return true; }
void *eaclip_queue_snapshot(int32_t pid) { return NULL; }
void eaclip_queue_release(void *snapshot) {}
void ec_quick_interrupt(void) {}
void ec_quick_copy(void) {}
bool ec_quick_enable(bool enabled) { return false; }
void ec_quick_queue_sync(uint64_t token, uint32_t next, uint32_t total, bool busy) {}

// AppKit controls stay offscreen. Registration and storage are entirely fake.
static int ecShortcutSmoke(void) {
    [NSApplication sharedApplication];
    memcpy(ecKeys, ecDefaults, sizeof(ecKeys));
    NSArray *labels = @[@"⌥⌘V", @"⌃⌥⌘V", @"⌥⌘S", @"⌥⌘P", @"⌥⌘B"];
    for (int i = 0; i < ECKeyCount; ++i) {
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
    if (ecApplyShortcuts(draft, NO, NO, reserve, releaseKey, persist) ||
        requests || releases || saves != 1 || ![stored isEqual:profile]) return 30;
    if (!ecRegisterKeys(reserve) || requests != ECKeyCount - 1 || ecKeys[2].registration) return 31;
    // Reset is a draft until Save. Duplicate/reserved bindings cannot become active.
    [form reset:nil];
    [form read:draft];
    if (![ecEncodeShortcuts(ecKeys) isEqual:profile]) return 32;
    if (ecApplyShortcuts(draft, YES, YES, reserve, releaseKey, persist) ||
        requests != ECKeyCount + 1 || releases != 1 || saves != 2) return 33;
    EventHotKeyRef first = ecKeys[0].registration;
    draft[0].modifiers = ecDefaults[1].modifiers;
    draft[1].modifiers = ecDefaults[0].modifiers;
    if (ecApplyShortcuts(draft, YES, YES, reserve, releaseKey, persist) ||
        ecKeys[1].registration != first || requests != ECKeyCount + 1 ||
        releases != 1 || saves != 3) return 34;
    if (ecDispatchChord(ecChordID(ecDefaults[0]), YES) != noErr || sent != ECFavorites) return 35;
    NSArray *unchanged = stored;
    EventHotKeyRef oldRegion = ecKeys[2].registration, oldPin = ecKeys[3].registration;
    draft[2].key = kVK_ANSI_K;
    draft[3].key = kVK_ANSI_G;
    blocked = YES;
    NSString *error = ecApplyShortcuts(draft, YES, NO, reserve, releaseKey, persist);
    if (![error containsString:@"⌥⌘G"] || saves != 3 || releases != 2 ||
        ecKeys[2].registration != oldRegion || ecKeys[3].registration != oldPin ||
        ![ecEncodeShortcuts(ecKeys) isEqual:unchanged]) return 36;
    blocked = NO;
    writeFailure = YES;
    if (!ecApplyShortcuts(draft, YES, NO, reserve, releaseKey, persist) || releases != 4 ||
        saves != 3 || ![ecEncodeShortcuts(ecKeys) isEqual:unchanged]) return 37;
    writeFailure = NO;
    draft[2].disabled = YES;
    if (ecApplyShortcuts(draft, YES, NO, reserve, releaseKey, persist) || releases != 6 ||
        saves != 4 || ecKeys[2].registration || !ecKeys[3].registration ||
        ecDispatchChord(ecChordID(ecDefaults[3]), YES) != eventNotHandledErr ||
        ecDispatchChord(ecChordID(draft[3]), YES) != noErr || sent != ECPin) return 38;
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
        !(registered.flags & ECWorkspaceQuick) || registered.capture[0] ||
        !registered.clipboard[0]) return 60;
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
    NSArray *direct = @[@"框选即复制",@"框选即贴图",@"框选识别并复制"];
    for (NSInteger i=0; i<3; ++i) {
        NSMenuItem *item = [menu itemWithTag:20+i];
        if (![item.title isEqual:direct[i]] || item.target != status || item.action != @selector(performItem:))
            return 46;
        [status performItem:item];
        if (sent != 20+i || lastToken || sends != calls+i+1 || captures != captured) return 47;
    }
    [status toggleReturn:pasteBack];
    if (status.historyActions.enabled || ec_history_return_shortcuts()) return 48;
    [status toggleHistoryAction:status.numberReturn];
    if (status.numberReturn.state == NSControlStateValueOn) return 49;
    [status toggleReturn:pasteBack];
    if (!status.historyActions.enabled || ec_history_return_shortcuts() ||
        status.historyActions.submenu.numberOfItems != 2) return 50;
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
    eaclip_macos_status_language(false);
    if (ec_history_return_shortcuts() != 3 || ![status.doubleReturn.title hasPrefix:@"Double-Click"] ||
        ![status.numberReturn.title containsString:@"Number Keys"] || clears != cleared+2) return 53;
    ecToken = 1;
    if (ec_history_return_shortcuts()) return 54;
    ecToken = 0;
    [status toggleHistoryAction:status.numberReturn];
    if (ec_history_return_shortcuts() != 2 || clears != cleared+3) return 55;
    [status toggleReturn:pasteBack];
    if (!eaclip_workspace_state(&state) || ecWorkspaceMatches(ECWorkspaceNumbers, state.flags) ||
        (state.flags & (ECWorkspaceReturn | ECWorkspaceNumbers | ECWorkspaceDouble)) ||
        state.clipboard[0] || state.capture[0] ||
        ![[menu itemWithTag:ECWorkspace].title isEqual:@"Workspace…"]) return 58;
    // Re-enabling the parent restores neither opt-in history action.
    [status toggleReturn:pasteBack];
    if (ec_history_return_shortcuts() || calls != sends || captured != captures) return 56;
    if (!eaclip_workspace_state(&state) || !(state.flags & ECWorkspaceReturn) ||
        (state.flags & (ECWorkspaceNumbers | ECWorkspaceDouble)) ||
        !ecWorkspaceMatches(ECWorkspaceDouble, state.flags)) return 61;
    ecStatus = nil;
    if (eaclip_workspace_state(&state) || eaclip_workspace_action(ECWorkspaceReturn, 0)) return 59;
    puts("Workspace mirrors the active Mac session and rejects stale shortcut changes.");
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
        puts("History and Favorites passed independent shortcut and target checks.");
        puts("Shortcut editor, preferences, conflict rollback and dispatch passed.");
        puts("Status menu language changes preserved queue, checkmarks and shortcut registrations.");
        puts("History number and double-click paste back stayed opt-in and session-only.");
    }
    return 0;
}
#endif
