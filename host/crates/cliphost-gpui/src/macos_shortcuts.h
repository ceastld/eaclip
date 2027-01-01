// Private to macos_status.m. A saved binding never implies registration,
// permission to paste, or permission to start recording.
#pragma once
#include <string.h>

typedef struct {
    UInt32 action, key, modifiers;
    BOOL disabled;
    EventHotKeyRef registration;
    UInt32 eventID;
} ECShortcut;

static const ECShortcut ecDefaults[] = {
    {ECResume,    kVK_ANSI_V, cmdKey | optionKey,              NO, NULL, 0},
    {ECFavorites, kVK_ANSI_V, cmdKey | optionKey | controlKey, NO, NULL, 0},
    {ECRegion,    kVK_ANSI_S, cmdKey | optionKey,              NO, NULL, 0},
    {ECPin,       kVK_ANSI_P, cmdKey | optionKey,              NO, NULL, 0},
    {ECSearch,    kVK_ANSI_B, cmdKey | optionKey,              NO, NULL, 0},
    // Preserve the first five positions for v1 profiles. New bindings are
    // suggestions only, including Record, which opens the same setup dialog.
    {ECShow,             kVK_ANSI_L, cmdKey | optionKey,              YES, NULL, 0},
    {ECFastCopy,         kVK_ANSI_C, cmdKey | optionKey,              YES, NULL, 0},
    // Region and clipboard image commands
    {ECCopyRegion,       kVK_ANSI_A, cmdKey | optionKey,              YES, NULL, 0},
    {ECPinRegion,        kVK_ANSI_I, cmdKey | optionKey,              YES, NULL, 0},
    {ECCopyRegionText,   kVK_ANSI_O, cmdKey | optionKey,              YES, NULL, 0},
    {ECQuickSave,        kVK_ANSI_K, cmdKey | optionKey,              YES, NULL, 0},
    {ECCopySaveRegion,   kVK_ANSI_E, cmdKey | optionKey,              YES, NULL, 0},
    {ECMultiscreen,      kVK_ANSI_M, cmdKey | optionKey,              YES, NULL, 0},
    {ECAnnotate,         kVK_ANSI_T, cmdKey | optionKey,              YES, NULL, 0},
    // Tools and workspace
    {ECManage,           kVK_ANSI_U, cmdKey | optionKey,              YES, NULL, 0},
    {ECGallery,          kVK_ANSI_G, cmdKey | optionKey,              YES, NULL, 0},
    {ECRecord,           kVK_ANSI_R, cmdKey | optionKey,              YES, NULL, 0},
    {ECStop,             kVK_ANSI_R, cmdKey | optionKey | controlKey, YES, NULL, 0},
    {ECSavePreferences,  kVK_ANSI_Y, cmdKey | optionKey,              YES, NULL, 0},
    {ECWorkspace,        kVK_ANSI_W, cmdKey | optionKey,              YES, NULL, 0},
    {ECSettings,         kVK_ANSI_J, cmdKey | optionKey,              YES, NULL, 0},
    // Append new profile rows without changing saved positions. Display
    // this optional action beside Favorites in the General group.
    {ECPanel,            kVK_ANSI_P, cmdKey | optionKey | controlKey, YES, NULL, 0},
};
enum { ECLegacyKeyCount = 5, ECV2KeyCount = 21, ECKeyPageRows = 7,
       ECKeyCount = sizeof(ecDefaults) / sizeof(ecDefaults[0]) };
_Static_assert(ECKeyCount == ECV2KeyCount + 1, "Assign new shortcuts to a visible group");
static int ecKeyPage(int index) {
    return ecDefaults[index].action == ECPanel ? 0 : index / ECKeyPageRows;
}
static ECShortcut ecKeys[ECKeyCount];

static BOOL ecShortcutWanted(ECShortcut key) {
    return !key.disabled && (ecCaptureEnabled || !ecCaptureAction(key.action));
}

// Command plus Control or Option keeps typing, Quick Paste (Option), and
// local Command / Shift-Command equivalents outside the configurable set.
static const UInt32 ecMasks[] = {
    optionKey | cmdKey, controlKey | cmdKey, controlKey | optionKey | cmdKey,
    optionKey | shiftKey | cmdKey, controlKey | shiftKey | cmdKey,
    controlKey | optionKey | shiftKey | cmdKey
};
static const UInt32 ecCodes[] = {
    kVK_ANSI_A, kVK_ANSI_B, kVK_ANSI_C, kVK_ANSI_D, kVK_ANSI_E, kVK_ANSI_F,
    kVK_ANSI_G, kVK_ANSI_H, kVK_ANSI_I, kVK_ANSI_J, kVK_ANSI_K, kVK_ANSI_L,
    kVK_ANSI_M, kVK_ANSI_N, kVK_ANSI_O, kVK_ANSI_P, kVK_ANSI_Q, kVK_ANSI_R,
    kVK_ANSI_S, kVK_ANSI_T, kVK_ANSI_U, kVK_ANSI_V, kVK_ANSI_W, kVK_ANSI_X,
    kVK_ANSI_Y, kVK_ANSI_Z, kVK_ANSI_0, kVK_ANSI_1, kVK_ANSI_2, kVK_ANSI_3,
    kVK_ANSI_4, kVK_ANSI_5, kVK_ANSI_6, kVK_ANSI_7, kVK_ANSI_8, kVK_ANSI_9
};
enum { ECMaskCount = sizeof(ecMasks) / sizeof(ecMasks[0]),
       ECCodeCount = sizeof(ecCodes) / sizeof(ecCodes[0]) };

static NSString *ecShortcutName(UInt32 action, BOOL zh) {
    switch (action) {
        case ECResume: return zh ? @"剪贴板（上次的页签）" : @"Clipboard (last tab)";
        case ECFavorites: return zh ? @"显示收藏" : @"Show Favorites";
        case ECPanel: return zh ? @"打开收藏面板" : @"Open Favorites Panel";
        case ECRegion: return zh ? @"选区截图与标注" : @"Capture Region";
        case ECPin: return zh ? @"贴出剪贴板内容" : @"Pin Clipboard";
        case ECSearch: return zh ? @"搜索历史与收藏…" : @"Search History and Favorites…";
        case ECShow: return zh ? @"显示剪贴板历史" : @"Show Clipboard History";
        case ECFastCopy: return zh ? @"便捷复制…" : @"Quick Copy…";
        case ECCopyRegion: return zh ? @"框选即复制" : @"Select and Copy Image";
        case ECPinRegion: return zh ? @"框选即贴图" : @"Select and Pin";
        case ECCopyRegionText: return zh ? @"框选识别并复制" : @"Select and Copy Recognized Text";
        case ECQuickSave: return zh ? @"框选后直接保存" : @"Capture Region and Save";
        case ECCopySaveRegion: return zh ? @"框选复制并快存" : @"Copy and Quick Save Region";
        case ECMultiscreen: return zh ? @"跨屏截图与标注" : @"Capture Across Displays";
        case ECAnnotate: return zh ? @"标注剪贴板图片" : @"Annotate Clipboard Image";
        case ECManage: return zh ? @"管理贴图" : @"Manage Pins";
        case ECGallery: return zh ? @"本地图库" : @"Local Gallery";
        case ECRecord: return zh ? @"录制屏幕…" : @"Record Display…";
        case ECStop: return zh ? @"停止录屏" : @"Stop Recording";
        case ECSavePreferences: return zh ? @"保存与输出…" : @"Save & Output…";
        case ECWorkspace: return zh ? @"工作台…" : @"Workspace…";
        case ECSettings: return zh ? @"设置…" : @"Settings…";
        default: return @"";
    }
}

static NSString *ecMainKey(UInt32 code) {
    for (int i = 0; i < ECCodeCount; ++i) {
        if (ecCodes[i] == code) return [@"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
            substringWithRange:NSMakeRange(i, 1)];
    }
    return nil;
}

static NSString *ecMaskLabel(UInt32 mask) {
    for (int i = 0; i < ECMaskCount; ++i) {
        if (mask == ecMasks[i]) return [NSString stringWithFormat:@"%@%@%@⌘",
            mask & controlKey ? @"⌃" : @"", mask & optionKey ? @"⌥" : @"",
            mask & shiftKey ? @"⇧" : @""];
    }
    return nil;
}

static NSString *ecChord(ECShortcut key) {
    return [ecMaskLabel(key.modifiers) stringByAppendingString:ecMainKey(key.key)];
}

// Carbon registrations belong to a chord, not a command. Exchanging two
// live shortcuts must not require dropping either OS reservation first.
static UInt32 ecChordID(ECShortcut key) {
    return 0x80000000u | (key.modifiers << 8) | key.key;
}

// The saved order puts Search after both capture rows. Resolve precedence
// from the complete profile before asking Carbon to register anything.
static const ECShortcut *ecClipboardConflict(const ECShortcut *keys, ECShortcut key) {
    if (!ecCaptureAction(key.action) || key.disabled) return NULL;
    for (int i = 0; i < ECKeyCount; ++i) {
        if (!keys[i].disabled && !ecCaptureAction(keys[i].action) && ecChordID(keys[i]) == ecChordID(key))
            return &keys[i];
    }
    return NULL;
}

static NSString *ecShortcutProblem(const ECShortcut *keys, BOOL zh, BOOL captureActive) {
    for (int i = 0; i < ECKeyCount; ++i) {
        ECShortcut k = keys[i];
        if (k.action != ecDefaults[i].action || !ecMainKey(k.key) || !ecMaskLabel(k.modifiers))
            return zh ? @"快捷键格式无效。" : @"Invalid shortcut.";
        if (k.disabled) continue;
        if (captureActive && ecFlowUses(ecChordID(k))) {
            return [NSString stringWithFormat:zh ? @"%@ 已用于截图动作流程。" :
                @"%@ is used by a capture action.", ecChord(k)];
        }
        if (k.modifiers == (cmdKey | optionKey) && k.key == kVK_ANSI_N)
            return zh ? @"⌥⌘N 已为连续粘贴保留。" : @"⌥⌘N is reserved for the paste queue.";
        if ((k.modifiers == (cmdKey | shiftKey | optionKey) && k.key == kVK_ANSI_V) ||
            (k.modifiers == (cmdKey | controlKey) && (k.key == kVK_ANSI_Q || k.key == kVK_ANSI_F)) ||
            (k.modifiers == (cmdKey | optionKey) && (k.key == kVK_ANSI_H || k.key == kVK_ANSI_D)))
            return [NSString stringWithFormat:zh ? @"%@ 是系统常用快捷键，请换一个。" :
                @"%@ is reserved for macOS. Choose a different shortcut.", ecChord(k)];
        for (int j = 0; j < i; ++j) {
            if (!captureActive && ecCaptureAction(k.action) != ecCaptureAction(keys[j].action)) continue;
            if (!keys[j].disabled && ecChordID(k) == ecChordID(keys[j]))
                return [NSString stringWithFormat:zh ? @"%@ 同时用于“%@”和“%@”。" :
                    @"%@ is assigned to both %@ and %@.", ecChord(k),
                    ecShortcutName(keys[j].action, zh), ecShortcutName(k.action, zh)];
        }
    }
    return nil;
}

static NSString *const ecLegacyPreference = @"EaClip.GlobalShortcuts.v1";
static NSString *const ecV2Preference = @"EaClip.GlobalShortcuts.v2";
static NSString *const ecShortcutPreference = @"EaClip.GlobalShortcuts.v3";

static NSArray *ecEncodeShortcuts(const ECShortcut *keys) {
    NSMutableArray *rows = [NSMutableArray arrayWithCapacity:ECKeyCount];
    for (int i = 0; i < ECKeyCount; ++i) {
        ECShortcut k = keys[i];
        [rows addObject:@[@(k.action), @(k.key), @(k.modifiers), @(k.disabled)]];
    }
    return rows;
}

// Accept the entire typed, validated profile or none of it. Never derive
// actions, session enablement or registration handles from a preference.
static BOOL ecReadProfile(id saved, NSUInteger count, ECShortcut *out) {
    if ((count != ECLegacyKeyCount && count != ECV2KeyCount && count != ECKeyCount) ||
        ![saved isKindOfClass:NSArray.class] || [saved count] != count) return NO;
    ECShortcut draft[ECKeyCount];
    memcpy(draft, ecDefaults, sizeof(draft));
    for (NSUInteger i = 0; i < count; ++i) {
        NSArray *row = [saved objectAtIndex:i];
        if (![row isKindOfClass:NSArray.class] || row.count != 4) return NO;
        for (id n in row) {
            if (![n isKindOfClass:NSNumber.class] || ![n isEqualToNumber:@([n unsignedIntValue])]) return NO;
        }
        if ([row[0] unsignedIntValue] != draft[i].action || [row[3] unsignedIntValue] > 1) return NO;
        draft[i].key = [row[1] unsignedIntValue];
        draft[i].modifiers = [row[2] unsignedIntValue];
        draft[i].disabled = [row[3] boolValue];
    }
    // Clipboard may have taken a capture chord while capture was off.
    // Keep both choices across restarts, still rejecting duplicates within a group.
    if (ecShortcutProblem(draft, NO, NO)) return NO;
    memcpy(out, draft, sizeof(draft));
    return YES;
}

static BOOL ecDecodeShortcuts(id saved, ECShortcut *out) {
    return ecReadProfile(saved, ECKeyCount, out);
}

// The key determines the exact row count. A damaged current profile must
// never silently enable older bindings. Saving leaves both old keys intact.
static BOOL ecLoadProfile(id profile, id previous, id legacy, ECShortcut *out) {
    if (profile) return ecDecodeShortcuts(profile, out);
    if (previous) return ecReadProfile(previous, ECV2KeyCount, out);
    return ecReadProfile(legacy, ECLegacyKeyCount, out);
}

static BOOL ecWriteShortcuts(NSArray *rows) {
    @try {
        NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
        if ([defaults objectIsForcedForKey:ecShortcutPreference] ||
            [defaults objectIsForcedForKey:ecV2Preference] ||
            [defaults objectIsForcedForKey:ecLegacyPreference]) return NO;
        [defaults setObject:rows forKey:ecShortcutPreference];
        return YES;
    } @catch (NSException *exception) {
        return NO;
    }
}

typedef EventHotKeyRef (^ECReserveKey)(ECShortcut);
typedef void (^ECReleaseKey)(EventHotKeyRef);
typedef BOOL (^ECStoreKeys)(NSArray *);

// Event IDs belong to the lifetime of a Carbon reservation. A queued event
// from before capture was disabled must not trigger its replacement binding.
static void ecAcquireBinding(ECShortcut *key, const ECShortcut *profile, ECReserveKey reserve) {
    static UInt32 sequence;
    key->registration = NULL;
    key->eventID = 0;
    if (!ecShortcutWanted(*key) || ecClipboardConflict(profile, *key)) return;
    key->eventID = 0x80000000u | ++sequence;
    key->registration = reserve(*key);
    if (!key->registration) key->eventID = 0;
}

// A new session needs reservations even for unchanged default bindings.
typedef NS_ENUM(NSInteger, ECShortcutMode) { ECStoreOnly, ECEditLive, ECStartLive };

// Keep old registrations until every changed chord and the preferences
// write have succeeded. No Carbon probe for Save Only.
static NSString *ecApplyShortcuts(const ECShortcut *draft, ECShortcutMode mode, BOOL zh,
                                  ECReserveKey reserve, ECReleaseKey releaseKey, ECStoreKeys save) {
    NSString *error = ecShortcutProblem(draft, zh, ecCaptureEnabled);
    if (error) return error;
    ECShortcut next[ECKeyCount];
    BOOL acquired[ECKeyCount] = {0}, reused[ECKeyCount] = {0};
    memcpy(next, draft, sizeof(next));
    for (int i = 0; i < ECKeyCount; ++i) {
        next[i].registration = NULL;
        next[i].eventID = 0;
        if (mode == ECStoreOnly || !ecShortcutWanted(next[i])) continue;
        for (int j = 0; j < ECKeyCount; ++j) {
            if (ecKeys[j].registration && ecChordID(ecKeys[j]) == ecChordID(next[i])) {
                next[i].registration = ecKeys[j].registration;
                next[i].eventID = ecKeys[j].eventID;
                reused[j] = YES;
                break;
            }
        }
        if (next[i].registration) continue;
        // An unrelated, unchanged shortcut that was unavailable at session
        // start should not block fixing other rows.
        ecAcquireBinding(&next[i], next, reserve);
        if (!next[i].registration) {
            if (mode == ECEditLive && !ecKeys[i].disabled && ecChordID(ecKeys[i]) == ecChordID(next[i]) &&
                !ecClipboardConflict(ecKeys, ecKeys[i])) continue;
            error = [NSString stringWithFormat:zh ? @"%@（%@）可能已被占用。未保存，原快捷键仍有效。" :
                @"%@ (%@) may be in use. Not saved. Previous shortcuts are unchanged.",
                ecChord(next[i]), ecShortcutName(next[i].action, zh)];
            break;
        }
        acquired[i] = YES;
    }
    if (!error && !save(ecEncodeShortcuts(next)))
        error = zh ? @"无法保存偏好，原快捷键未变。" :
            @"Could not save preferences. Previous shortcuts are unchanged.";
    for (int i = 0; i < ECKeyCount; ++i) {
        if (error) {
            if (acquired[i]) releaseKey(next[i].registration);
        } else if (ecKeys[i].registration && !reused[i]) {
            releaseKey(ecKeys[i].registration);
        }
    }
    if (!error) memcpy(ecKeys, next, sizeof(next));
    return error;
}

@interface ECShortcutForm : NSObject
@property BOOL chinese;
@property(strong) NSView *view;
@property(strong) NSSegmentedControl *pages;
@property(strong) NSMutableArray<NSButton *> *boxes;
@property(strong) NSMutableArray<NSButton *> *recorders;
@property(weak) NSButton *recording;
@property(strong) id keyMonitor;
@property(strong) NSMutableArray<NSPopUpButton *> *masks, *codes;
@property(strong) NSTextField *feedback;
@property(weak) NSButton *save, *saveOnly;
- (instancetype)initWithChinese:(BOOL)chinese save:(NSButton *)save;
- (void)read:(ECShortcut *)draft;
- (void)load:(const ECShortcut *)keys;
- (void)changed:(id)sender;
- (void)refreshCapture;
- (void)reset:(id)sender;
- (void)recordAction:(UInt32)action;
- (void)recordKey:(UInt32)code modifiers:(UInt32)modifiers;
- (void)stopRecording;
@end

@implementation ECShortcutForm
- (instancetype)initWithChinese:(BOOL)chinese save:(NSButton *)save {
    if (!(self = [super init])) return nil;
    _chinese = chinese;
    _save = save;
    _view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 572, 350)];
    _pages = [NSSegmentedControl segmentedControlWithLabels:chinese ?
        @[@"常用", @"截图与标注", @"工具与工作台"] : @[@"General", @"Capture", @"Tools & workspace"]
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(changePage:)];
    _pages.frame = NSMakeRect(0, 315, 572, 30);
    _pages.selectedSegment = 0;
    _pages.accessibilityLabel = chinese ? @"快捷键分组" : @"Shortcut group";
    [_view addSubview:_pages];
    _boxes = [NSMutableArray array];
    _recorders = [NSMutableArray array];
    _masks = [NSMutableArray array];
    _codes = [NSMutableArray array];
    for (int i = 0; i < ECKeyCount; ++i) {
        NSString *name = ecShortcutName(ecDefaults[i].action, chinese);
        CGFloat y = 281 - (i % ECKeyPageRows) * 33;
        NSButton *box = [NSButton checkboxWithTitle:name target:self action:@selector(changed:)];
        box.frame = NSMakeRect(0, y, 270, 24);
        NSPopUpButton *mask = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(275,y-2,114,28) pullsDown:NO];
        NSPopUpButton *code = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(394,y-2,68,28) pullsDown:NO];
        NSButton *record = [NSButton buttonWithTitle:chinese ? @"录入" : @"Record"
                                               target:self action:@selector(toggleRecording:)];
        record.tag = i;
        record.frame = NSMakeRect(465,y-3,107,30);
        record.accessibilityLabel = [name stringByAppendingString:chinese ? @"，录入快捷键" : @", record shortcut"];
        for (int j = 0; j < ECMaskCount; ++j) {
            [mask addItemWithTitle:ecMaskLabel(ecMasks[j])];
            mask.lastItem.tag = ecMasks[j];
        }
        for (int j = 0; j < ECCodeCount; ++j) {
            [code addItemWithTitle:ecMainKey(ecCodes[j])];
            code.lastItem.tag = ecCodes[j];
        }
        mask.target = code.target = self;
        mask.action = code.action = @selector(changed:);
        mask.accessibilityLabel = [name stringByAppendingString:chinese ? @"，修饰键" : @", modifiers"];
        code.accessibilityLabel = [name stringByAppendingString:chinese ? @"，主键" : @", key"];
        [_boxes addObject:box];
        [_recorders addObject:record];
        [_masks addObject:mask];
        [_codes addObject:code];
        [_view addSubview:box];
        [_view addSubview:mask];
        [_view addSubview:code];
        [_view addSubview:record];
    }
    _feedback = [NSTextField wrappingLabelWithString:@""];
    _feedback.frame = NSMakeRect(1, 36, 570, 43);
    _feedback.font = [NSFont systemFontOfSize:12];
    [_view addSubview:_feedback];
    NSButton *reset = [NSButton buttonWithTitle:chinese ? @"恢复默认" : @"Restore Defaults"
                                         target:self action:@selector(reset:)];
    reset.frame = NSMakeRect(-5, 0, 151, 32);
    [_view addSubview:reset];
    [self refreshCapture];
    [self load:ecKeys];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(lostFocus:)
        name:NSWindowDidResignKeyNotification object:nil];
    return self;
}
- (void)dealloc {
    if (_keyMonitor) [NSEvent removeMonitor:_keyMonitor];
}
- (void)lostFocus:(NSNotification *)notification {
    if (self.recording && notification.object == self.view.window) [self changed:nil];
}
- (void)stopRecording {
    if (!self.recording) return;
    if (self.keyMonitor) [NSEvent removeMonitor:self.keyMonitor];
    self.keyMonitor = nil;
    self.recording.title = self.chinese ? @"录入" : @"Record";
    self.recording = nil;
}
- (void)recordKey:(UInt32)code modifiers:(UInt32)modifiers {
    if (!self.recording) return;
    NSInteger i = self.recording.tag;
    if (code == kVK_Escape) {
        [self changed:nil];
        return;
    }
    if (!modifiers && (code == kVK_Delete || code == kVK_ForwardDelete)) {
        self.boxes[i].state = NSControlStateValueOff;
    } else if (ecMainKey(code) && ecMaskLabel(modifiers)) {
        [self.codes[i] selectItemWithTag:code];
        [self.masks[i] selectItemWithTag:modifiers];
        self.boxes[i].state = NSControlStateValueOn;
    } else {
        self.feedback.textColor = NSColor.systemRedColor;
        self.feedback.stringValue = self.chinese ?
            @"请同时按 ⌘ 和 ⌥ 或 ⌃，再按字母或数字。可加 ⇧。按 Esc 取消。" :
            @"Hold ⌘ with ⌥ or ⌃, then press a letter or digit. Shift is optional. Esc cancels.";
        return;
    }
    [self changed:nil];
}
- (void)recordEvent:(NSEvent *)event {
    if (event.isARepeat) return;
    NSEventModifierFlags flags = event.modifierFlags;
    UInt32 modifiers = (flags & NSEventModifierFlagCommand ? cmdKey : 0) |
        (flags & NSEventModifierFlagOption ? optionKey : 0) |
        (flags & NSEventModifierFlagControl ? controlKey : 0) |
        (flags & NSEventModifierFlagShift ? shiftKey : 0);
    [self recordKey:event.keyCode modifiers:modifiers];
}
- (void)toggleRecording:(NSButton *)sender {
    BOOL cancel = self.recording == sender;
    [self changed:nil];
    if (cancel || sender.hidden) return;
    self.recording = sender;
    sender.title = self.chinese ? @"请按键…" : @"Press keys…";
    self.save.enabled = self.saveOnly.enabled = NO;
    self.feedback.textColor = NSColor.controlAccentColor;
    self.feedback.stringValue = self.chinese ?
        @"按下组合键，例如 ⌃⌘K 或 ⌥⌘8。Esc 取消录入，Delete 关闭此项。" :
        @"Press a shortcut such as ⌃⌘K or ⌥⌘8. Esc cancels. Delete disables this action.";
    // Local to the dialog. No global key monitor or Accessibility permission.
    __weak ECShortcutForm *weakForm = self;
    self.keyMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown
        handler:^NSEvent *(NSEvent *event) {
            ECShortcutForm *form = weakForm;
            if (!form.recording || !event.window.isKeyWindow || event.window != form.view.window) return event;
            [form recordEvent:event];
            return nil;
        }];
}
- (void)recordAction:(UInt32)action {
    for (int i = 0; i < ECKeyCount; ++i) {
        if (ecDefaults[i].action != action) continue;
        self.pages.selectedSegment = ecKeyPage(i);
        [self refreshCapture];
        [self toggleRecording:self.recorders[i]];
        return;
    }
}
- (void)read:(ECShortcut *)draft {
    memcpy(draft, ecDefaults, sizeof(ecDefaults));
    for (int i = 0; i < ECKeyCount; ++i) {
        if (!ecCaptureEnabled && ecCaptureAction(ecKeys[i].action)) {
            // Reset and Save must leave the user's hidden choices untouched.
            draft[i] = ecKeys[i];
            continue;
        }
        draft[i].disabled = self.boxes[i].state != NSControlStateValueOn;
        draft[i].key = (UInt32)self.codes[i].selectedItem.tag;
        draft[i].modifiers = (UInt32)self.masks[i].selectedItem.tag;
    }
}
- (void)changePage:(id)sender {
    (void)sender;
    [self refreshCapture];
}
- (void)refreshCapture {
    if (!ecCaptureEnabled && self.pages.selectedSegment == 1) self.pages.selectedSegment = 0;
    [self.pages setEnabled:ecCaptureEnabled forSegment:1];
    int row = 0;
    for (int i = 0; i < ECKeyCount; ++i) {
        BOOL hidden = ecKeyPage(i) != self.pages.selectedSegment ||
            (!ecCaptureEnabled && ecCaptureAction(ecDefaults[i].action));
        self.boxes[i].hidden = self.masks[i].hidden = self.codes[i].hidden = self.recorders[i].hidden = hidden;
        if (hidden) continue;
        CGFloat y = self.pages.selectedSegment == 0 && ecCaptureEnabled ?
            286 - 29 * row : 281 - 33 * row;
        ++row;
        [self.boxes[i] setFrameOrigin:NSMakePoint(0, y)];
        [self.masks[i] setFrameOrigin:NSMakePoint(275, y-2)];
        [self.codes[i] setFrameOrigin:NSMakePoint(394, y-2)];
        [self.recorders[i] setFrameOrigin:NSMakePoint(465, y-3)];
    }
    [self changed:nil];
}
- (void)changed:(id)sender {
    (void)sender;
    [self stopRecording];
    ECShortcut draft[ECKeyCount];
    [self read:draft];
    for (int i = 0; i < ECKeyCount; ++i) {
        self.masks[i].enabled = self.codes[i].enabled = !draft[i].disabled;
    }
    NSString *error = ecShortcutProblem(draft, self.chinese, ecCaptureEnabled);
    self.save.enabled = self.saveOnly.enabled = !error;
    self.feedback.textColor = error ? NSColor.systemRedColor : NSColor.secondaryLabelColor;
    self.feedback.stringValue = error ?: (self.chinese ?
        @"点“录入”后按组合键，或用下拉框选择。主键按美式键盘位置识别。取消勾选可关闭该项。" :
        @"Click Record and press a shortcut, or use the menus. Keys use US positions. Uncheck to disable.");
}
- (void)load:(const ECShortcut *)keys {
    for (int i = 0; i < ECKeyCount; ++i) {
        // A switch of pages must not drop unsaved edits or skip a reset.
        ECShortcut key = !ecCaptureEnabled && ecCaptureAction(ecDefaults[i].action) ? ecKeys[i] : keys[i];
        self.boxes[i].state = key.disabled ? NSControlStateValueOff : NSControlStateValueOn;
        [self.masks[i] selectItemWithTag:key.modifiers];
        [self.codes[i] selectItemWithTag:key.key];
    }
    [self changed:nil];
}
- (void)reset:(id)sender {
    (void)sender;
    [self load:ecDefaults];
}
@end
