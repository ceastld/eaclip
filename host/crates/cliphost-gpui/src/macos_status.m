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
       ECQueueCopy, ECQueuePaste, ECQueueCancel, ECSettings, ECSearch, ECSavePreferences, ECResume };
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
@property BOOL chinese;
@property(strong) NSMenuItem *queueCopy, *queuePaste, *queueCancel, *queueSeparator;
@property(strong) NSArray<NSMenuItem *> *shortcutHints;
@property(strong) NSMenuItem *keysToggle;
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
        NSString *chord = key.disabled ? (self.chinese ? @"已关闭" : @"Off") : ecChord(key);
        NSString *suffix = ecHandler && !key.disabled && !key.registration ?
            (self.chinese ? @"（不可用）" : @" (unavailable)") : @"";
        hint.title = [NSString stringWithFormat:@"%@    %@%@", chord, hint.representedObject, suffix];
        if (key.action != ECResume) {
            NSMenuItem *item = [self.item.menu itemWithTag:key.action];
            item.title = key.registration ?
                [NSString stringWithFormat:@"%@    %@", hint.representedObject, chord] : hint.representedObject;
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
    bool enabled = sender.state != NSControlStateValueOn;
    if (ec_return_enable(enabled)) {
        sender.state = enabled ? NSControlStateValueOn : NSControlStateValueOff;
    } else {
        NSAlert *alert = [NSAlert new];
        alert.messageText = self.chinese ? @"请允许辅助功能访问" : @"Allow Accessibility access";
        alert.informativeText = self.chinese ?
            @"请在系统设置中允许 EaClip 使用辅助功能，然后重新勾选此项。仍可正常复制。" :
            @"Allow EaClip in System Settings → Privacy & Security → Accessibility, then choose this option again. Copy still works.";
        [alert runModal];
    }
}
- (void)toggleQuick:(NSMenuItem *)sender {
    bool enabled = sender.state != NSControlStateValueOn;
    if (ec_quick_enable(enabled)) {
        sender.state = enabled ? NSControlStateValueOn : NSControlStateValueOff;
    }
}
- (void)install {
    self.item = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    NSImage *icon = [NSImage imageWithSystemSymbolName:@"clipboard" accessibilityDescription:@"EaClip"];
    if (icon) self.item.button.image = icon;
    else self.item.button.title = @"EaClip";
    self.item.button.toolTip = @"EaClip";
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"EaClip"];
    menu.autoenablesItems = NO;
    NSArray *titles = self.chinese ?
        @[@"显示剪贴板历史", @"选区截图与标注", @"贴出剪贴板内容", @"标注剪贴板图片",
          @"管理贴图", @"录制屏幕…", @"停止录屏", @"退出 EaClip"] :
        @[@"Show Clipboard History", @"Capture Region", @"Pin Clipboard", @"Annotate Clipboard Image",
          @"Manage Pins", @"Record Display…", @"Stop Recording", @"Quit EaClip"];
    for (NSInteger tag = ECShow; tag <= ECQuit; tag++) {
        if (tag == ECRecord || tag == ECQuit) [menu addItem:NSMenuItem.separatorItem];
        if (tag == ECQuit) {
            NSMenuItem *back = [menu addItemWithTitle:self.chinese ?
                @"本次启用列表回贴    ⌘↩" : @"Enable Paste Back from Lists for This Session    ⌘↩"
                action:@selector(toggleReturn:) keyEquivalent:@""];
            back.target = self;
            back.toolTip = self.chinese ? @"从其他应用打开历史、收藏或聚合搜索，选中后按 ⌘↩ 粘贴到原输入框。" :
                @"Open History, Favorites or Search from another app. Select an item and press ⌘↩ to paste back.";
            NSMenuItem *quickKey = [menu addItemWithTitle:self.chinese ?
                @"本次启用便捷粘贴    ⌥`" : @"Enable Quick Paste for This Session    ⌥`"
                action:@selector(toggleQuick:) keyEquivalent:@""];
            quickKey.target = self;
            quickKey.toolTip = self.chinese ? @"会占用重音键组合。按住 ⌥ 并按一下 `，松开 ⌥ 粘贴。" :
                @"Uses the grave accent shortcut. Hold Option, tap `, then release Option to paste.";
            NSMenuItem *settings = [menu addItemWithTitle:self.chinese ? @"设置…" : @"Settings…"
                action:@selector(performItem:) keyEquivalent:@""];
            settings.target = self;
            settings.tag = ECSettings;
            NSMenuItem *toggle = [menu addItemWithTitle:self.chinese ?
                @"本次启用全局快捷键" : @"Enable Global Shortcuts for This Session"
                action:@selector(toggleKeys:) keyEquivalent:@""];
            toggle.target = self;
            self.keysToggle = toggle;
            NSMenuItem *customize = [menu addItemWithTitle:self.chinese ?
                @"自定义全局快捷键…" : @"Customize Global Shortcuts…"
                action:@selector(customizeKeys:) keyEquivalent:@""];
            customize.target = self;
            NSMutableArray *hints = [NSMutableArray array];
            for (int i = 0; i < ECKeyCount; i++) {
                UInt32 action = ecKeys[i].action;
                NSMenuItem *hint = [menu addItemWithTitle:@"" action:NULL keyEquivalent:@""];
                hint.representedObject = ecShortcutName(action, self.chinese);
                hint.indentationLevel = 1;
                hint.enabled = NO;
                [hints addObject:hint];
            }
            self.shortcutHints = hints;
            [menu addItem:NSMenuItem.separatorItem];
        }
        NSMenuItem *item = [menu addItemWithTitle:titles[tag-1] action:@selector(performItem:) keyEquivalent:@""];
        item.target = self;
        item.tag = tag;
        if (tag == ECShow) {
            NSMenuItem *favorites = [menu addItemWithTitle:self.chinese ? @"显示收藏" : @"Show Favorites"
                action:@selector(performItem:) keyEquivalent:@""];
            favorites.target = self;
            favorites.tag = ECFavorites;
            NSMenuItem *search = [menu addItemWithTitle:self.chinese ? @"搜索历史与收藏…" : @"Search History and Favorites…"
                action:@selector(performItem:) keyEquivalent:@""];
            search.target = self;
            search.tag = ECSearch;
            NSMenuItem *quickCopy = [menu addItemWithTitle:self.chinese ? @"便捷复制…" : @"Quick Copy…"
                action:@selector(quickCopy:) keyEquivalent:@""];
            quickCopy.target = self;
            _queueSeparator = NSMenuItem.separatorItem;
            [menu addItem:_queueSeparator];
            _queuePaste = [menu addItemWithTitle:@"" action:@selector(performItem:) keyEquivalent:@""];
            _queueCopy = [menu addItemWithTitle:self.chinese ? @"复制下一项" : @"Copy Next"
                action:@selector(performItem:) keyEquivalent:@""];
            _queueCancel = [menu addItemWithTitle:self.chinese ? @"取消连续粘贴" : @"Cancel Paste Queue"
                action:@selector(performItem:) keyEquivalent:@""];
            _queueCopy.tag = ECQueueCopy;
            _queuePaste.tag = ECQueuePaste;
            _queueCancel.tag = ECQueueCancel;
            _queuePaste.target = _queueCopy.target = _queueCancel.target = self;
        }
        if (tag == ECRegion) {
            NSMenuItem *quick = [menu addItemWithTitle:self.chinese ? @"框选后直接保存" : @"Capture Region and Save"
                action:@selector(performItem:) keyEquivalent:@""];
            quick.target = self;
            quick.tag = ECQuickSave;
            NSMenuItem *output = [menu addItemWithTitle:self.chinese ? @"保存与输出…" : @"Save & Output…"
                action:@selector(performItem:) keyEquivalent:@""];
            output.target = self;
            output.tag = ECSavePreferences;
        }
        if (tag == ECRegion || tag == ECManage) {
            BOOL region = tag == ECRegion;
            NSString *name = region ? (self.chinese ? @"跨屏截图与标注" : @"Capture Across Displays")
                                    : (self.chinese ? @"本地图库" : @"Local Gallery");
            NSMenuItem *extra = [menu addItemWithTitle:name action:@selector(performItem:) keyEquivalent:@""];
            extra.target = self;
            extra.tag = region ? ECMultiscreen : ECGallery;
        }
    }
    self.item.menu = menu;
    [self renderShortcuts];
    [self renderQueue];
}
@end

static EaClipStatus *ecStatus;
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
bool ec_return_enable(bool enabled) { return false; }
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
    EaClipStatus *status = [EaClipStatus new];
    NSMutableArray *hints = [NSMutableArray array];
    for (int i = 0; i < ECKeyCount; ++i) {
        NSMenuItem *hint = [[NSMenuItem alloc] initWithTitle:@"" action:NULL keyEquivalent:@""];
        hint.representedObject = ecShortcutName(ecKeys[i].action, NO);
        [hints addObject:hint];
    }
    status.shortcutHints = hints;
    [status renderShortcuts];
    if (![status.shortcutHints[2].title containsString:@"Off"] ||
        ![status.shortcutHints[3].title containsString:@"⌥⌘G"]) return 39;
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
    }
    return 0;
}
#endif
