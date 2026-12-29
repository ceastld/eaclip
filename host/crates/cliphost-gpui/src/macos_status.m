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
       ECQueueCopy, ECQueuePaste, ECQueueCancel, ECSettings, ECSearch, ECSavePreferences };
static EaClipAction ecSend;
static const OSType ecSignature = 0x4541434C; // EACL
static EventHotKeyRef ecKeys[3];
static EventHandlerRef ecHandler;
static EventHotKeyRef ecNext;
static EventHotKeyRef ecSearch;
static uint64_t ecToken, ecDown;
static int32_t ecReceiver;
static void *ecHeldTarget;
static BOOL ecWorking;

static void ecOpen(uint32_t action) {
    uint64_t token = 0;
    if (action == ECShow || action == ECFavorites) token = ec_return_capture();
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

static OSStatus ecPressed(EventHandlerCallRef next, EventRef event, void *unused) {
    (void)next;
    (void)unused;
    EventHotKeyID key = {0};
    if (GetEventParameter(event, kEventParamDirectObject, typeEventHotKeyID, NULL,
                          sizeof(key), NULL, &key) != noErr || key.signature != ecSignature || !ecSend)
        return eventNotHandledErr;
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
    if (key.id == ECSearch && ecSearch) {
        if (GetEventKind(event) == kEventHotKeyPressed) ecOpen(ECSearch);
        return noErr;
    }
    if (key.id < ECShow || key.id > ECPin || !ecKeys[key.id-1]) return eventNotHandledErr;
    if (GetEventKind(event) == kEventHotKeyPressed) ecOpen(key.id);
    return noErr;
}

static void ecDisable(void) {
    if (ecSearch) UnregisterEventHotKey(ecSearch);
    ecSearch = NULL;
    for (int i = 0; i < 3; i++) {
        if (ecKeys[i]) UnregisterEventHotKey(ecKeys[i]);
        ecKeys[i] = NULL;
    }
    if (ecHandler) RemoveEventHandler(ecHandler);
    ecHandler = NULL;
    ecQueueShortcut();
}

static BOOL ecEnable(void) {
    EventTypeSpec types[] = {{kEventClassKeyboard,kEventHotKeyPressed},{kEventClassKeyboard,kEventHotKeyReleased}};
    if (InstallApplicationEventHandler(ecPressed, 2, types, NULL, &ecHandler) != noErr) return NO;
    UInt32 codes[] = {kVK_ANSI_V, kVK_ANSI_S, kVK_ANSI_P};
    for (int i = 0; i < 3; i++) {
        EventHotKeyID hotkey = {ecSignature, (UInt32)i+1};
        if (RegisterEventHotKey(codes[i], cmdKey | optionKey, hotkey,
                                GetApplicationEventTarget(), 0, &ecKeys[i]) != noErr) {
            ecDisable();
            return NO;
        }
    }
    // A busy search shortcut must not take the other three shortcuts away.
    EventHotKeyID search = {ecSignature, ECSearch};
    if (RegisterEventHotKey(kVK_ANSI_B, cmdKey | optionKey, search,
                            GetApplicationEventTarget(), 0, &ecSearch) != noErr) ecSearch = NULL;
    ecQueueShortcut();
    return YES;
}

@interface EaClipStatus : NSObject
@property(strong) NSStatusItem *item;
@property BOOL chinese;
@property(strong) NSMenuItem *queueCopy, *queuePaste, *queueCancel, *queueSeparator;
@property(strong) NSMenuItem *search;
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
- (void)renderQueue {
    NSString *search = self.chinese ? @"搜索历史与收藏…" : @"Search History and Favorites…";
    self.search.title = ecSearch ? [search stringByAppendingString:@"    ⌥⌘B"] : search;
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
    if (ecHandler) {
        ecDisable();
    } else if (!ecEnable()) {
        NSAlert *alert = [NSAlert new];
        alert.messageText = self.chinese ? @"全局快捷键注册失败" : @"Shortcuts unavailable";
        alert.informativeText = self.chinese ?
            @"快捷键可能已被占用。本次没有启用快捷键，仍可从菜单栏操作。" :
            @"A shortcut may already be in use. No shortcuts were enabled. The menu remains available.";
        [alert runModal];
    }
    sender.state = ecHandler ? NSControlStateValueOn : NSControlStateValueOff;
    [self renderQueue];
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
            back.toolTip = self.chinese ? @"从其他应用打开历史或收藏，选中后按 ⌘↩ 粘贴到原输入框。" :
                @"Open History or Favorites from another app. Select an item and press ⌘↩ to paste back.";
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
            for (NSUInteger i = 0; i < 3; i++) {
                NSString *label = [NSString stringWithFormat:@"⌥⌘%@    %@", (@[@"V",@"S",@"P"])[i], titles[i]];
                NSMenuItem *hint = [menu addItemWithTitle:label action:NULL keyEquivalent:@""];
                hint.indentationLevel = 1;
                hint.enabled = NO;
            }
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
            _search = [menu addItemWithTitle:@"" action:@selector(performItem:) keyEquivalent:@""];
            _search.target = self;
            _search.tag = ECSearch;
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
