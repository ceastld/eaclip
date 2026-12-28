// Created only by an interactive instance. Hot keys are optional per launch.
// Register three discrete shortcuts, never a keyboard event tap.
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#include <stdbool.h>

typedef void (*EaClipAction)(uint32_t action);
enum { ECShow = 1, ECRegion, ECPin, ECAnnotate, ECManage, ECRecord, ECStop, ECQuit,
       ECMultiscreen, ECGallery, ECQuickSave, ECFavorites };
static EaClipAction ecSend;
static const OSType ecSignature = 0x4541434C; // EACL
static EventHotKeyRef ecKeys[3];
static EventHandlerRef ecHandler;

static OSStatus ecPressed(EventHandlerCallRef next, EventRef event, void *unused) {
    (void)next;
    (void)unused;
    EventHotKeyID key = {0};
    if (GetEventParameter(event, kEventParamDirectObject, typeEventHotKeyID, NULL,
                          sizeof(key), NULL, &key) != noErr || key.signature != ecSignature ||
        key.id < ECShow || key.id > ECPin || !ecKeys[key.id-1] || !ecSend)
        return eventNotHandledErr;
    ecSend(key.id);
    return noErr;
}

static void ecDisable(void) {
    for (int i = 0; i < 3; i++) {
        if (ecKeys[i]) UnregisterEventHotKey(ecKeys[i]);
        ecKeys[i] = NULL;
    }
    if (ecHandler) RemoveEventHandler(ecHandler);
    ecHandler = NULL;
}

static BOOL ecEnable(void) {
    EventTypeSpec type = {kEventClassKeyboard, kEventHotKeyPressed};
    if (InstallApplicationEventHandler(ecPressed, 1, &type, NULL, &ecHandler) != noErr) return NO;
    UInt32 codes[] = {kVK_ANSI_V, kVK_ANSI_S, kVK_ANSI_P};
    for (int i = 0; i < 3; i++) {
        EventHotKeyID hotkey = {ecSignature, (UInt32)i+1};
        if (RegisterEventHotKey(codes[i], cmdKey | optionKey, hotkey,
                                GetApplicationEventTarget(), 0, &ecKeys[i]) != noErr) {
            ecDisable();
            return NO;
        }
    }
    return YES;
}

@interface EaClipStatus : NSObject
@property(strong) NSStatusItem *item;
@property BOOL chinese;
@end

@implementation EaClipStatus
- (void)performItem:(NSMenuItem *)sender {
    if (ecSend) ecSend((uint32_t)sender.tag);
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
}
- (void)install {
    self.item = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    NSImage *icon = [NSImage imageWithSystemSymbolName:@"clipboard" accessibilityDescription:@"EaClip"];
    if (icon) self.item.button.image = icon;
    else self.item.button.title = @"EaClip";
    self.item.button.toolTip = @"EaClip";
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"EaClip"];
    NSArray *titles = self.chinese ?
        @[@"显示剪贴板历史", @"选区截图与标注", @"贴出剪贴板内容", @"标注剪贴板图片",
          @"管理贴图", @"录制屏幕…", @"停止录屏", @"退出 EaClip"] :
        @[@"Show Clipboard History", @"Capture Region", @"Pin Clipboard", @"Annotate Clipboard Image",
          @"Manage Pins", @"Record Display…", @"Stop Recording", @"Quit EaClip"];
    for (NSInteger tag = ECShow; tag <= ECQuit; tag++) {
        if (tag == ECRecord || tag == ECQuit) [menu addItem:NSMenuItem.separatorItem];
        if (tag == ECQuit) {
            NSMenuItem *toggle = [menu addItemWithTitle:self.chinese ?
                @"本次启用全局快捷键" : @"Enable Global Shortcuts for This Session"
                action:@selector(toggleKeys:) keyEquivalent:@""];
            toggle.target = self;
            for (NSUInteger i = 0; i < 3; i++) {
                NSString *label = [NSString stringWithFormat:@"⌥⌘%@    %@", (@[@"V",@"S",@"P"])[i], titles[i]];
                NSMenuItem *hint = [menu addItemWithTitle:label action:NULL keyEquivalent:@""];
                hint.indentationLevel = 1;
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
        }
        if (tag == ECRegion) {
            NSMenuItem *quick = [menu addItemWithTitle:self.chinese ? @"框选后直接保存" : @"Capture Region and Save"
                action:@selector(performItem:) keyEquivalent:@""];
            quick.target = self;
            quick.tag = ECQuickSave;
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
}
@end

static EaClipStatus *ecStatus;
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
