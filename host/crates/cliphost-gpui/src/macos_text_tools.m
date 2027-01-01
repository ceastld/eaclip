// One sheet per actual menu lease. No URLs, executable actions, synthetic
// keystrokes or pasteboard transfers occur in the view.
#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <stdint.h>

typedef void (*ECToolSend)(uint64_t, uint32_t, int32_t, uint64_t);
enum { ECCancel, ECPreview, ECCopyResult, ECManage, ECPasteResult, ECToggleCommon };
typedef NSDictionary<NSString *, id> *ECRuleLabel;

#ifdef EACLIP_RULES_SMOKE
// The return workflow has its own offscreen state-machine smoke. This
// fixture never captures a target, polls AX, or touches a pasteboard.
static uint64_t simulated;
static bool ec_return_rules_attach(uint64_t token, NSWindow *parent, NSWindow *sheet) { return false; }
static bool ec_return_rules_front(uint64_t token, NSWindow *sheet) { return token && token == simulated; }
static bool ec_return_rules_leave(uint64_t token, NSWindow *sheet) { return ec_return_rules_front(token, sheet); }
static void ec_return_end(uint64_t token) {}
#else
extern bool ec_return_rules_attach(uint64_t, NSWindow *, NSWindow *);
extern bool ec_return_rules_front(uint64_t, NSWindow *);
extern bool ec_return_rules_leave(uint64_t, NSWindow *);
extern void ec_return_end(uint64_t);
#endif

@interface ECTextTools : NSPanel <NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate>
@property(nonatomic) ECToolSend send;
@property(nonatomic) uint64_t lease, serial;
@property(nonatomic) BOOL english, refreshing, ready, finished, committing, starring;
@property(nonatomic) BOOL pasting, handoff;
@property(nonatomic) uint64_t returnToken;
@property(nonatomic,copy) NSString *destination;
@property(nonatomic,strong) NSArray<ECRuleLabel> *rules;
@property(nonatomic,strong) NSArray<NSNumber *> *rows;
@property(nonatomic,strong) NSTableView *table;
@property(nonatomic,strong) NSSearchField *search;
@property(nonatomic,strong) NSPopUpButton *filter;
@property(nonatomic,strong) NSTextField *status, *empty;
@property(nonatomic,strong) NSTextView *input, *output;
@property(nonatomic,strong) NSButton *applyButton, *cancelButton, *manageButton, *pasteButton, *starButton;
- (void)build:(NSUInteger)count;
- (void)reloadFilters;
- (void)filterKeepingSelection:(NSInteger)old;
- (void)stop:(uint32_t)command;
- (NSInteger)selected;
@end

static __weak NSWindow *owner;
static __weak NSWindow *keyAtArm;
static uint64_t currentLease;
static ECTextTools *active;

static NSTextView *readOnlyPane(NSView *container, NSRect frame) {
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:frame];
    scroll.borderType = NSBezelBorder;
    scroll.hasVerticalScroller = YES;
    scroll.autohidesScrollers = YES;
    NSTextView *text = [[NSTextView alloc] initWithFrame:(NSRect){NSZeroPoint,scroll.contentSize}];
    text.autoresizingMask = NSViewWidthSizable;
    text.minSize = NSZeroSize;
    text.maxSize = NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    text.verticallyResizable = YES;
    text.horizontallyResizable = NO;
    text.textContainer.containerSize = NSMakeSize(scroll.contentSize.width,CGFLOAT_MAX);
    text.textContainer.widthTracksTextView = YES;
    text.textContainerInset = NSMakeSize(7,9);
    text.richText = NO;
    text.importsGraphics = NO;
    text.editable = NO;
    text.selectable = NO;
    text.automaticLinkDetectionEnabled = NO;
    text.automaticDataDetectionEnabled = NO;
    text.automaticTextReplacementEnabled = NO;
    text.continuousSpellCheckingEnabled = NO;
    text.grammarCheckingEnabled = NO;
    text.font = [NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular];
    text.textColor = NSColor.textColor;
    text.backgroundColor = NSColor.textBackgroundColor;
    scroll.documentView = text;
    [container addSubview:scroll];
    return text;
}

static NSTextField *label(NSView *container, NSString *title, NSRect frame, BOOL emphasis) {
    NSTextField *field = [NSTextField labelWithString:title];
    field.frame = frame;
    field.usesSingleLineMode = YES;
    field.lineBreakMode = NSLineBreakByTruncatingTail;
    field.font = [NSFont systemFontOfSize:emphasis ? 13 : 12
        weight:emphasis ? NSFontWeightSemibold : NSFontWeightRegular];
    field.textColor = emphasis ? NSColor.labelColor : NSColor.secondaryLabelColor;
    [container addSubview:field];
    return field;
}

// Match filter_actions' all-terms rule using the native label-only projection.
static NSArray<NSString *> *queryWords(NSString *query) {
    if (!query.length) return @[];
    // Very long pasted strings keep the original single-query search cost.
    if (query.length > 4096) return @[query];
    NSArray<NSString *> *parts = [query componentsSeparatedByCharactersInSet:
        NSCharacterSet.whitespaceAndNewlineCharacterSet];
    NSMutableOrderedSet<NSString *> *terms = [NSMutableOrderedSet orderedSet];
    for (NSString *word in parts) {
        if (word.length) [terms addObject:word];
        if (terms.count > 64) return @[query];
    }
    return terms.array;
}

@implementation ECTextTools
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return self.rows.count; }
- (NSInteger)selected {
    NSInteger index = self.table.selectedRow;
    return index < 0 || index >= (NSInteger)self.rows.count ? -1 : self.rows[index].integerValue;
}
- (NSView *)tableView:(NSTableView *)view viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    if (row < 0 || row >= (NSInteger)self.rows.count) return nil;
    ECRuleLabel item = self.rules[self.rows[row].unsignedIntegerValue];
    NSView *cell = [view makeViewWithIdentifier:@"action" owner:self];
    if (!cell) {
        cell = [[NSView alloc] initWithFrame:NSMakeRect(0,0,column.width,45)];
        cell.identifier = @"action";
        label(cell,@"",NSMakeRect(7,22,column.width-14,19),YES).autoresizingMask = NSViewWidthSizable;
        label(cell,@"",NSMakeRect(7,3,column.width-14,17),NO).autoresizingMask = NSViewWidthSizable;
    }
    NSString *title = item[@"title"], *group = item[@"group"], *kind = item[@"kind"];
    if ([item[@"common"] boolValue]) title = [@"★  " stringByAppendingString:title];
    NSString *summary = group.length ? [NSString stringWithFormat:@"%@  ·  %@",group,kind] : kind;
    ((NSTextField *)cell.subviews[0]).stringValue = title;
    ((NSTextField *)cell.subviews[1]).stringValue = summary;
    cell.toolTip = [NSString stringWithFormat:@"%@\n%@",title,summary];
    return cell;
}
- (void)retirePreview {
    self.ready = NO;
    self.applyButton.enabled = NO;
    self.pasteButton.enabled = NO;
    self.pasteButton.hidden = YES;
    self.status.hidden = NO;
    self.input.string = @"";
    self.output.string = @"";
    self.serial++;
}
- (void)choose {
    if (self.refreshing || self.finished || self.committing || self.starring) return;
    [self retirePreview];
    NSInteger selected = [self selected];
    ECRuleLabel rule = selected < 0 ? nil : self.rules[selected];
    self.starButton.enabled = rule && ![rule[@"builtin"] boolValue];
    self.starButton.hidden = !self.starButton.enabled;
    self.starButton.title = [rule[@"common"] boolValue]
        ? (self.english ? @"★ Unstar" : @"★ 取消常用")
        : (self.english ? @"☆ Star" : @"☆ 设为常用");
    self.status.stringValue = selected < 0 ? @"" : (self.english ? @"Preparing preview…" : @"正在生成预览…");
    self.status.textColor = NSColor.secondaryLabelColor;
    self.send(self.lease,ECPreview,(int32_t)selected,self.serial);
}
- (void)toggleCommon:(id)sender {
    NSInteger row = [self selected];
    if (sender != self.starButton || !self.starButton.enabled || self.refreshing ||
        self.finished || self.committing || self.starring || row < 0 ||
        [self.rules[row][@"builtin"] boolValue] ||
        ([self.firstResponder isKindOfClass:NSTextView.class] && [(NSTextView *)self.firstResponder hasMarkedText])) return;
    self.starring = YES;
    [self retirePreview];
    self.starButton.enabled = self.manageButton.enabled = NO;
    self.search.enabled = self.filter.enabled = self.table.enabled = NO;
    self.status.stringValue = self.english ? @"Saving…" : @"正在保存…";
    self.send(self.lease,ECToggleCommon,(int32_t)row,self.serial);
}
- (void)tableViewSelectionDidChange:(NSNotification *)note { [self choose]; }
- (void)filterChanged:(id)sender {
    [self filterKeepingSelection:[self selected]];
}
- (void)filterKeepingSelection:(NSInteger)old {
    if (self.finished || self.committing || self.starring) return;
    NSString *query = [self.search.stringValue stringByTrimmingCharactersInSet:
        NSCharacterSet.whitespaceAndNewlineCharacterSet];
    NSArray<NSString *> *words = queryWords(query);
    NSMenuItem *option = self.filter.selectedItem;
    NSMutableArray<NSNumber *> *matches = [NSMutableArray array];
    for (NSUInteger i=0; i<self.rules.count; i++) {
        ECRuleLabel item = self.rules[i];
        if ((option.tag == 1 && ![item[@"common"] boolValue]) ||
            (option.tag == 2 && ![item[@"builtin"] boolValue]) ||
            (option.representedObject && ![item[@"group"] isEqual:option.representedObject])) continue;
        BOOL found = YES;
        for (NSString *word in words) {
            if (![item[@"title"] localizedStandardContainsString:word] &&
                ![item[@"group"] localizedStandardContainsString:word] &&
                ![item[@"kind"] localizedStandardContainsString:word]) {
                found = NO;
                break;
            }
        }
        if (found) [matches addObject:@(i)];
    }
    self.refreshing = YES;
    self.rows = matches;
    [self.table reloadData];
    self.empty.hidden = matches.count != 0;
    if (matches.count) {
        NSUInteger next = [matches indexOfObject:@(old)];
        if (next == NSNotFound) next = 0;
        [self.table selectRowIndexes:[NSIndexSet indexSetWithIndex:next] byExtendingSelection:NO];
        [self.table scrollRowToVisible:next];
    } else {
        [self.table deselectAll:nil];
    }
    self.refreshing = NO;
    [self choose];
}
- (void)controlTextDidChange:(NSNotification *)note { [self filterChanged:nil]; }
- (BOOL)control:(NSControl *)control textView:(NSTextView *)editor doCommandBySelector:(SEL)command {
    if (editor.hasMarkedText) return NO;
    if (command == @selector(cancelOperation:)) { [self stop:ECCancel]; return YES; }
    if (command == @selector(moveDown:) || command == @selector(moveUp:)) {
        NSInteger next = self.table.selectedRow + (command == @selector(moveDown:) ? 1 : -1);
        if (!self.committing && !self.starring && next >= 0 && next < (NSInteger)self.rows.count) {
            [self.table selectRowIndexes:[NSIndexSet indexSetWithIndex:next] byExtendingSelection:NO];
            [self.table scrollRowToVisible:next];
        }
        return YES;
    }
    return NO;
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    NSEventModifierFlags keys = event.modifierFlags & (NSEventModifierFlagCommand |
        NSEventModifierFlagShift | NSEventModifierFlagOption | NSEventModifierFlagControl);
    NSTextView *field = [self.firstResponder isKindOfClass:NSTextView.class] ? (id)self.firstResponder : nil;
    if (field.hasMarkedText) return NO;
    if (!keys && event.keyCode == 53) { [self stop:ECCancel]; return YES; }
    if (keys == NSEventModifierFlagCommand && !self.committing && !self.starring) {
        NSString *key = event.charactersIgnoringModifiers.lowercaseString;
        if ([key isEqual:@"w"]) { [self stop:ECCancel]; return YES; }
        if ([key isEqual:@"f"]) { [self.search selectText:nil]; return YES; }
        if (event.keyCode == 36 || event.keyCode == 76) { [self confirm:nil]; return YES; }
        if (field && [key isEqual:@"a"]) { [field selectAll:nil]; return YES; }
        if (field && [key isEqual:@"v"]) { [field pasteAsPlainText:nil]; return YES; }
        if (field && [key isEqual:@"c"]) { [field copy:nil]; return YES; }
    }
    return [super performKeyEquivalent:event];
}
- (void)stop:(uint32_t)command {
    if (self.finished || self.committing) return;
    self.finished = YES;
    self.send(self.lease,command,-1,self.serial);
}
- (void)cancelOperation:(id)sender { [self stop:ECCancel]; }
- (void)manage:(id)sender { if (!self.starring) [self stop:ECManage]; }
- (void)submit:(BOOL)paste {
    NSInteger row = [self selected];
    if (self.finished || self.committing || self.starring || !self.ready || row < 0 || !self.applyButton.enabled ||
        ([self.firstResponder isKindOfClass:NSTextView.class] && [(NSTextView *)self.firstResponder hasMarkedText])) return;
    if (paste && (!self.pasteButton.enabled || self.pasteButton.hidden)) return;
    if (paste && !ec_return_rules_front(self.returnToken,self)) {
        self.pasteButton.hidden = YES;
        self.pasteButton.enabled = NO;
        self.status.hidden = NO;
        self.status.stringValue = self.english ? @"Destination unavailable" : @"粘贴目标已失效";
        return;
    }
    self.pasting = paste;
    self.committing = YES;
    self.pasteButton.hidden = YES;
    self.pasteButton.enabled = NO;
    self.status.hidden = NO;
    self.starButton.enabled = self.manageButton.enabled = self.applyButton.enabled = self.cancelButton.enabled = NO;
    self.search.enabled = self.filter.enabled = self.table.enabled = NO;
    self.status.stringValue = paste ? (self.english ? @"Checking destination…" : @"正在检查粘贴目标…")
                                   : (self.english ? @"Copying…" : @"正在复制…");
    self.send(self.lease,paste ? ECPasteResult : ECCopyResult,(int32_t)row,self.serial);
}
- (void)confirm:(id)sender { [self submit:NO]; }
- (void)pasteResult:(id)sender {
    if (sender && sender == self.pasteButton) [self submit:YES];
}
- (NSButton *)button:(NSString *)title action:(SEL)action frame:(NSRect)frame {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = frame;
    [self.contentView addSubview:button];
    return button;
}
- (void)reloadFilters {
    BOOL en = self.english;
    NSString *selectedGroup = self.filter.selectedItem.representedObject;
    NSInteger selected = selectedGroup ? 0 : self.filter.selectedItem.tag;
    [self.filter removeAllItems];
    [self.filter addItemsWithTitles:en ? @[@"All actions",@"Starred",@"Built-in"]
        : @[@"全部操作",@"常用",@"内置"]];
    for (NSInteger i=0; i<3; i++) [self.filter itemAtIndex:i].tag = i;
    NSMutableOrderedSet<NSString *> *groups = [NSMutableOrderedSet orderedSet];
    for (ECRuleLabel item in self.rules) {
        NSString *group = item[@"group"];
        if (group.length && ![item[@"builtin"] boolValue]) [groups addObject:group];
    }
    if (groups.count) [self.filter.menu addItem:NSMenuItem.separatorItem];
    for (NSString *group in groups) {
        NSString *title = [NSString stringWithFormat:en ? @"Group · %@" : @"分组 · %@",group];
        NSMenuItem *entry = [self.filter.menu addItemWithTitle:title action:NULL keyEquivalent:@""];
        entry.representedObject = group;
        if ([group isEqual:selectedGroup]) selected = self.filter.numberOfItems - 1;
    }
    [self.filter selectItemAtIndex:selected];
}
- (void)build:(NSUInteger)count {
    BOOL en = self.english;
    self.title = en ? @"Text Actions" : @"文本操作";
    self.releasedWhenClosed = NO;
    self.restorable = NO;
    self.hidesOnDeactivate = NO;
    self.becomesKeyOnlyIfNeeded = NO;
    NSView *view = self.contentView;
    label(view,self.title,NSMakeRect(18,426,108,22),YES);
    self.starButton = [self button:@"" action:@selector(toggleCommon:) frame:NSMakeRect(126,422,140,30)];
    NSString *note = count > 1 ? [NSString stringWithFormat:
        en ? @"%zu items joined in order, one per line" : @"已选 %zu 条，按选择顺序换行合并",(size_t)count] :
        (en ? @"Preview changes without editing the original" : @"查看处理前后的文字，保留原记录");
    label(view,note,NSMakeRect(276,426,442,22),NO);
    self.search = [[NSSearchField alloc] initWithFrame:NSMakeRect(16,390,246,27)];
    self.search.placeholderString = en ? @"Find by name, group or type" : @"搜索名称、分组或类型，空格分词";
    self.search.maximumRecents = 0;
    self.search.delegate = self;
    [view addSubview:self.search];
    self.filter = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(13,356,252,28) pullsDown:NO];
    [self reloadFilters];
    self.filter.target = self;
    self.filter.action = @selector(filterChanged:);
    [view addSubview:self.filter];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(16,60,246,288)];
    scroll.borderType = NSBezelBorder;
    scroll.hasVerticalScroller = YES;
    scroll.autohidesScrollers = YES;
    self.table = [[NSTableView alloc] initWithFrame:scroll.contentView.bounds];
    self.table.dataSource = self;
    self.table.delegate = self;
    self.table.headerView = nil;
    self.table.rowHeight = 45;
    self.table.allowsMultipleSelection = NO;
    self.table.allowsEmptySelection = YES;
    self.table.columnAutoresizingStyle = NSTableViewLastColumnOnlyAutoresizingStyle;
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"rule"];
    column.width = NSWidth(scroll.contentView.bounds)-5;
    [self.table addTableColumn:column];
    scroll.documentView = self.table;
    [view addSubview:scroll];
    self.empty = label(view,en ? @"No matching actions" : @"没有匹配的操作",NSMakeRect(24,190,228,24),NO);
    self.empty.alignment = NSTextAlignmentCenter;

    label(view,en ? @"Original" : @"原文",NSMakeRect(276,392,430,20),YES);
    self.input = readOnlyPane(view,NSMakeRect(276,264,442,125));
    label(view,en ? @"Plain text result" : @"处理结果 · 纯文本",NSMakeRect(276,234,430,20),YES);
    self.output = readOnlyPane(view,NSMakeRect(276,60,442,171));
    self.manageButton = [self button:en ? @"Manage rules…" : @"管理规则…"
        action:@selector(manage:) frame:NSMakeRect(10,12,148,32)];
    self.status = label(view,@"",NSMakeRect(164,17,320,21),NO);
    if (self.destination.length && self.returnToken) {
        NSString *title = [NSString stringWithFormat:en ? @"Paste Result to %@" : @"粘贴结果到 %@", self.destination];
        NSButton *paste = [self button:title action:@selector(pasteResult:) frame:NSMakeRect(160,12,324,32)];
        // Never let a clipped app name identify the destination.
        NSFont *font = paste.font ?: [NSFont systemFontOfSize:13];
        if ([title sizeWithAttributes:@{NSFontAttributeName:font}].width + 48 <= NSWidth(paste.frame)) {
            self.pasteButton = paste;
            paste.hidden = YES;
            paste.enabled = NO;
        } else {
            [paste removeFromSuperview];
        }
    }
    self.cancelButton = [self button:en ? @"Cancel" : @"取消"
        action:@selector(cancelOperation:) frame:NSMakeRect(486,12,88,32)];
    self.cancelButton.keyEquivalent = @"\e";
    self.applyButton = [self button:en ? @"Copy Result" : @"复制结果"
        action:@selector(confirm:) frame:NSMakeRect(574,12,150,32)];
    self.applyButton.keyEquivalent = @"\r";
    self.applyButton.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    self.applyButton.bezelColor = NSColor.controlAccentColor;
    self.initialFirstResponder = self.search;
    [self filterChanged:nil];
}
@end

// Called synchronously from the row's mouse-down handler. A right click can
// target an inactive window, so the key window is never a substitute owner.
static NSWindow *contextWindow(NSEventType type, NSEventModifierFlags flags, NSWindow *target) {
    if (type == NSEventTypeRightMouseDown ||
        (type == NSEventTypeLeftMouseDown && (flags & NSEventModifierFlagControl)))
        return target;
    return nil;
}

static BOOL canPresent(NSWindow *parent) {
    NSWindow *key = NSApp.keyWindow;
    return parent.visible && !parent.attachedSheet && key &&
        (key == parent || (key == keyAtArm && NSApp.isActive));
}

bool ec_rules_arm(uint64_t lease) {
    if (!NSThread.isMainThread || !lease || currentLease) return false;
    NSEvent *event = NSApp.currentEvent;
    NSWindow *window = event ? contextWindow(event.type,event.modifierFlags,event.window) : nil;
    if (!window.visible || window.attachedSheet) return false;
    owner = window;
    keyAtArm = NSApp.keyWindow;
    currentLease = lease;
    return true;
}

void ec_rules_close(uint64_t lease) {
    if (!NSThread.isMainThread || !lease || lease != currentLease) return;
    ECTextTools *sheet = active;
    NSWindow *parent = owner;
    active = nil;
    owner = nil;
    keyAtArm = nil;
    currentLease = 0;
    if (!sheet) return;
    if (sheet.returnToken && !sheet.handoff) ec_return_end(sheet.returnToken);
    sheet.finished = YES;
    sheet.input.string = sheet.output.string = sheet.search.stringValue = @"";
    if (parent && parent.attachedSheet == sheet) {
        [parent endSheet:sheet returnCode:NSModalResponseCancel];
    } else {
        [sheet orderOut:nil];
    }
}

static NSArray<ECRuleLabel> *decodeLabels(const uint8_t *json, size_t len) {
    if (!json || !len || len > 8*1024*1024) return nil;
    NSArray *rows = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:json length:len]
        options:0 error:NULL];
    if (![rows isKindOfClass:NSArray.class] || !rows.count || rows.count > 4096) return nil;
    for (ECRuleLabel row in rows) {
        if (![row isKindOfClass:NSDictionary.class] ||
            ![row[@"title"] isKindOfClass:NSString.class] || ![row[@"title"] length] ||
            ![row[@"group"] isKindOfClass:NSString.class] ||
            ![row[@"kind"] isKindOfClass:NSString.class] ||
            ![row[@"common"] isKindOfClass:NSNumber.class] ||
            ![row[@"builtin"] isKindOfClass:NSNumber.class]) return nil;
    }
    return rows;
}

bool ec_rules_open(uint64_t lease, const uint8_t *json, size_t len, size_t count, bool english,
                   uint64_t token, const uint8_t *appName, size_t nameLength, ECToolSend send) {
    if (!NSThread.isMainThread || !send || !lease || currentLease != lease || active ||
        !count || count > 50) return false;
    @autoreleasepool {
        @try {
            NSWindow *parent = owner;
            if (!canPresent(parent)) return false;
            NSArray<ECRuleLabel> *rows = decodeLabels(json,len);
            if (!rows) return false;
            ECTextTools *panel = [[ECTextTools alloc] initWithContentRect:NSMakeRect(0,0,734,466)
                styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
            if (!panel) return false;
            active = panel;
            panel.rules = rows;
            panel.lease = lease;
            panel.send = send;
            panel.english = english;
            if (token && appName && nameLength && nameLength <= 512) {
                panel.destination = [[NSString alloc] initWithBytes:appName length:nameLength encoding:NSUTF8StringEncoding];
                if (panel.destination.length) panel.returnToken = token;
            }
            dispatch_async(dispatch_get_main_queue(), ^{
                if (active != panel || currentLease != lease) return;
                @try {
                    if (!canPresent(parent)) {
                        [panel stop:ECCancel];
                        return;
                    }
                    // Only the explicit Text Actions choice may raise the clicked window.
                    if (NSApp.keyWindow != parent) [parent makeKeyAndOrderFront:nil];
                    if (active != panel || currentLease != lease) return;
                    if (!parent.visible || parent.attachedSheet || NSApp.keyWindow != parent) {
                        [panel stop:ECCancel];
                        return;
                    }
                    [panel build:count];
                    if (!panel.pasteButton || !ec_return_rules_attach(panel.returnToken,parent,panel))
                        panel.returnToken = 0;
                    [parent beginSheet:panel completionHandler:^(NSModalResponse result) {
                        [panel stop:ECCancel];
                    }];
                } @catch (NSException *error) { [panel stop:ECCancel]; }
            });
            return true;
        } @catch (NSException *error) { return false; }
    }
}

static BOOL matches(uint64_t lease, size_t row, uint64_t serial) {
    if (!NSThread.isMainThread || !lease || lease != currentLease || !serial ||
        active.finished || active.serial != serial || row >= active.rules.count ||
        active.selected != (NSInteger)row) return NO;
#ifndef EACLIP_RULES_SMOKE
    if (!owner.visible || !active.visible || owner.attachedSheet != active) return NO;
#endif
    return YES;
}

bool ec_rules_starring(uint64_t lease, size_t row, uint64_t serial) {
    return matches(lease,row,serial) && active.starring && !active.committing &&
        ![active.rules[row][@"builtin"] boolValue];
}

bool ec_rules_updated(uint64_t lease, size_t row, uint64_t serial,
                      const uint8_t *json, size_t len, size_t selected) {
    if (!ec_rules_starring(lease,row,serial)) return false;
    @autoreleasepool {
        @try {
            NSArray<ECRuleLabel> *rows = decodeLabels(json,len);
            if (selected >= rows.count || [rows[selected][@"builtin"] boolValue] ||
                [rows[selected][@"common"] boolValue] == [active.rules[row][@"common"] boolValue]) return false;
            // AppKit may ask for cells while the controls are re-enabled.
            // Old filtered indices cannot address the new rule collection.
            active.rows = @[];
            active.rules = rows;
            [active reloadFilters];
            active.manageButton.enabled = YES;
            active.search.enabled = active.filter.enabled = active.table.enabled = YES;
            active.starring = NO;
            [active filterKeepingSelection:(NSInteger)selected];
            return true;
        } @catch (NSException *error) { return false; }
    }
}

bool ec_rules_result(uint64_t lease, size_t row, uint64_t serial,
                     const uint8_t *input, size_t inLen, const uint8_t *output, size_t outLen, bool ok) {
    if (!matches(lease,row,serial) || active.committing || active.starring || !input || !output ||
        inLen > 256*1024 || outLen > 256*1024) return false;
    @autoreleasepool {
        @try {
            NSString *original = [[NSString alloc] initWithBytes:input length:inLen encoding:NSUTF8StringEncoding];
            NSString *result = [[NSString alloc] initWithBytes:output length:outLen encoding:NSUTF8StringEncoding];
            if (!original || !result) return false;
            active.input.string = original;
            active.output.string = result;
            active.output.textColor = ok ? NSColor.textColor : NSColor.systemRedColor;
            [active.input scrollRangeToVisible:NSMakeRange(0,0)];
            [active.output scrollRangeToVisible:NSMakeRange(0,0)];
            active.ready = ok && result.length;
            active.applyButton.enabled = active.ready;
            BOOL paste = active.ready && active.returnToken && active.pasteButton;
            active.pasteButton.hidden = !paste;
            active.pasteButton.enabled = paste;
            active.status.hidden = paste;
            NSString *status = active.ready ? (active.english ? @"Copy as plain text with ⌘↩" : @"按 ⌘↩ 复制纯文本结果") :
                (active.english ? @"No result to copy" : @"没有可复制的结果");
            active.status.stringValue = status;
            return active.ready;
        } @catch (NSException *error) { return false; }
    }
}

bool ec_rules_confirmed(uint64_t lease, size_t row, uint64_t serial) {
    return matches(lease,row,serial) && active.ready && active.committing && !active.pasting;
}

void ec_rules_disable_paste(uint64_t lease) {
    if (!NSThread.isMainThread || !lease || lease != currentLease || !active || active.committing) return;
    active.returnToken = 0;
    active.pasteButton.enabled = NO;
    active.pasteButton.hidden = YES;
    active.status.hidden = NO;
}

bool ec_rules_paste_confirmed(uint64_t lease, size_t row, uint64_t serial, uint64_t token, bool leave) {
    if (!matches(lease,row,serial) || !active.ready || !active.committing ||
        !active.pasting || active.handoff || !token || token != active.returnToken) return false;
    if (!leave) return ec_return_rules_front(token,active);
    if (!ec_return_rules_leave(token,active)) return false;
    active.handoff = YES;
    return true;
}

void ec_rules_copied(uint64_t lease) {
    if (!NSThread.isMainThread || !lease || lease != currentLease || !active.committing) return;
    active.status.stringValue = active.english ? @"Copied" : @"已复制";
}

#ifdef EACLIP_RULES_SMOKE
// Exercise the actual controls without touching any live record, display
// or pasteboard. Results are deliberately delivered out of order.
#define REQUIRE(predicate) do { if (!(predicate)) { fprintf(stderr,"Text action panel check failed at %d\n", __LINE__); return 1; } } while (0)
static uint64_t sentLease, sentSerial;
static uint32_t sent, copies, pastes;
static int32_t sentRow;
static void receive(uint64_t lease, uint32_t code, int32_t index, uint64_t serial) {
    sentLease = lease; sent = code; sentRow = index; sentSerial = serial;
    if (code == ECCopyResult) copies++;
    if (code == ECPasteResult) pastes++;
}
static ECTextTools *fixture(uint64_t lease, BOOL english) {
    ECTextTools *panel = [[ECTextTools alloc] initWithContentRect:NSMakeRect(0,0,734,466)
        styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
    currentLease = lease;
    active = panel;
    panel.lease = lease;
    panel.english = english;
    panel.send = receive;
    if (simulated) {
        panel.returnToken = simulated;
        panel.destination = @"Notes";
    }
    panel.rules = @[
        @{@"title":@"Prefix",@"kind":@"Wrap",@"group":@"Work",@"common":@YES,@"builtin":@NO},
        @{@"title":@"前后缀",@"kind":@"Wrap",@"group":@"编辑",@"common":@NO,@"builtin":@NO},
        @{@"title":@"Format JSON",@"kind":@"JSON",@"group":@"Built-in",@"common":@NO,@"builtin":@YES},
        @{@"title":@"摘要",@"kind":@"本地表达式",@"group":@"Work",@"common":@NO,@"builtin":@NO}
    ];
    [panel build:2];
    return panel;
}
int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        ECTextTools *panel = fixture(77,NO);
        REQUIRE(contextWindow(NSEventTypeRightMouseDown,0,panel) == panel);
        REQUIRE(contextWindow(NSEventTypeLeftMouseDown,NSEventModifierFlagControl,panel) == panel);
        REQUIRE(!contextWindow(NSEventTypeLeftMouseDown,0,panel));
        REQUIRE(!contextWindow(NSEventTypeRightMouseUp,0,panel));
        REQUIRE(!contextWindow(NSEventTypeRightMouseDown,0,nil));
        REQUIRE(!panel.visible && !panel.restorable && !panel.input.editable && !panel.output.selectable);
        REQUIRE(panel.rows.count == 4 && sent == ECPreview && sentRow == 0 && !panel.applyButton.enabled);
        [panel confirm:nil];
        REQUIRE(!copies);
        NSData *text = [@"中文🧭\n<em>plain</em>" dataUsingEncoding:NSUTF8StringEncoding];
        uint64_t first = sentSerial;
        panel.search.stringValue = @"  本地表达式　work  摘要 ";
        [panel filterChanged:nil];
        REQUIRE(panel.rows.count == 1 && sentRow == 3 && sentSerial != first);
        NSData *result = [@"摘要 中文🧭" dataUsingEncoding:NSUTF8StringEncoding];
        REQUIRE(ec_rules_result(77,3,sentSerial,text.bytes,text.length,result.bytes,result.length,true));
        REQUIRE(panel.applyButton.enabled && [panel.output.string isEqual:@"摘要 中文🧭"]);
        uint64_t reviewed = sentSerial;
        panel.search.stringValue = @"后缀  WRAP 编辑";
        [panel filterChanged:nil];
        REQUIRE(panel.rows.count == 1 && sentRow == 1 && sentSerial != first);
        REQUIRE(!panel.applyButton.enabled && !panel.output.string.length);
        REQUIRE(!ec_rules_result(77,3,reviewed,text.bytes,text.length,result.bytes,result.length,true));
        REQUIRE(!ec_rules_result(77,0,first,text.bytes,text.length,text.bytes,text.length,true));
        panel.search.stringValue = @"Work 编辑";
        [panel filterChanged:nil];
        REQUIRE(!panel.rows.count && sentRow == -1 && !panel.empty.hidden);
        panel.search.stringValue = @" \t　";
        [panel.filter selectItemAtIndex:2];
        [panel filterChanged:nil];
        REQUIRE(panel.rows.count == 1 && sentRow == 2);
        REQUIRE(!ec_rules_result(77,2,sentSerial,text.bytes,text.length,text.bytes,text.length,false));
        REQUIRE(!panel.applyButton.enabled && !panel.input.selectable);
        [panel.filter selectItemAtIndex:1];
        [panel filterChanged:nil];
        REQUIRE(panel.rows.count == 1 && sentRow == 0 && sentSerial != first);
        REQUIRE(!ec_rules_result(77,0,first,text.bytes,text.length,text.bytes,text.length,true));
        REQUIRE(!ec_rules_result(78,0,sentSerial,text.bytes,text.length,text.bytes,text.length,true));
        REQUIRE(!ec_rules_result(77,0,sentSerial,text.bytes,text.length,text.bytes,256*1024+1,true));
        REQUIRE(ec_rules_result(77,0,sentSerial,text.bytes,text.length,text.bytes,text.length,true));
        REQUIRE(panel.applyButton.enabled && [panel.output.string isEqual:@"中文🧭\n<em>plain</em>"]);
        REQUIRE(!panel.pasteButton);
        [panel pasteResult:nil];
        REQUIRE(!pastes && !panel.committing);
        REQUIRE(!ec_rules_confirmed(77,0,sentSerial));
        [panel confirm:nil];
        [panel confirm:nil];
        REQUIRE(sent == ECCopyResult && copies == 1 && sentLease == 77 && ec_rules_confirmed(77,0,sentSerial));
        ec_rules_copied(77);
        ec_rules_close(76);
        REQUIRE(active == panel);
        ec_rules_close(77);
        REQUIRE(!active && !panel.output.string.length && !panel.input.string.length);
        panel = fixture(78,YES);
        panel.search.stringValue = @"wrap  Work Prefix";
        [panel filterChanged:nil];
        REQUIRE(panel.rows.count == 1 && sentRow == 0);
        [panel.filter selectItemAtIndex:2];
        [panel filterChanged:nil];
        REQUIRE(!panel.rows.count && sentRow == -1 && !panel.applyButton.enabled);
        printf("Text action search matched all terms across visible labels and retired stale previews.\n");
        [panel manage:nil];
        REQUIRE(sent == ECManage && sentLease == 78);
        ec_rules_close(78);
        panel = fixture(79,YES);
        uint64_t pending = sentSerial;
        [panel cancelOperation:nil];
        [panel manage:nil];
        REQUIRE(sent == ECCancel && sentLease == 79);
        REQUIRE(!ec_rules_result(79,0,pending,text.bytes,text.length,text.bytes,text.length,true));
        REQUIRE(!panel.applyButton.enabled && !panel.input.string.length);
        ec_rules_close(79);
        simulated = 100;
        panel = fixture(80,YES);
        REQUIRE(!panel.pasteButton.enabled && [panel.pasteButton.title isEqual:@"Paste Result to Notes"]);
        REQUIRE(ec_rules_result(80,0,sentSerial,text.bytes,text.length,text.bytes,text.length,true));
        REQUIRE(panel.pasteButton.enabled && !panel.pasteButton.hidden && !panel.pasteButton.keyEquivalent.length);
        simulated = 101;
        [panel pasteResult:panel.pasteButton];
        REQUIRE(!panel.committing && !pastes && copies == 1);
        ec_rules_disable_paste(80);
        REQUIRE(panel.pasteButton.hidden && !panel.pasteButton.enabled && panel.applyButton.enabled);
        ec_rules_close(80);
        panel = fixture(81,NO);
        REQUIRE(ec_rules_result(81,0,sentSerial,text.bytes,text.length,text.bytes,text.length,true));
        [panel pasteResult:panel.pasteButton];
        [panel confirm:nil];
        [panel pasteResult:panel.pasteButton];
        REQUIRE(sent == ECPasteResult && pastes == 1 && copies == 1 && sentLease == 81);
        REQUIRE(!ec_rules_confirmed(81,0,sentSerial));
        REQUIRE(!ec_rules_paste_confirmed(81,0,sentSerial,100,false));
        REQUIRE(!ec_rules_paste_confirmed(81,0,sentSerial+1,101,false));
        REQUIRE(ec_rules_paste_confirmed(81,0,sentSerial,101,false));
        REQUIRE(ec_rules_paste_confirmed(81,0,sentSerial,101,true));
        REQUIRE(!ec_rules_paste_confirmed(81,0,sentSerial,101,true));
        ec_rules_close(81);

        panel = fixture(82,NO);
        NSArray<ECRuleLabel> *original = panel.rules;
        [panel.filter selectItemAtIndex:2];
        [panel filterChanged:nil];
        REQUIRE(sentRow == 2 && panel.starButton.hidden && !panel.starButton.enabled);
        [panel toggleCommon:panel.starButton];
        REQUIRE(!panel.starring && sent == ECPreview);
        [panel.filter selectItemAtIndex:4]; // Work
        panel.search.stringValue = @"摘要";
        [panel filterChanged:nil];
        REQUIRE(sentRow == 3 && panel.starButton.enabled && !panel.starButton.hidden);
        REQUIRE(ec_rules_result(82,3,sentSerial,text.bytes,text.length,result.bytes,result.length,true));
        uint64_t beforeStar = sentSerial;
        [panel toggleCommon:panel.starButton];
        uint64_t saving = sentSerial;
        REQUIRE(sent == ECToggleCommon && saving != beforeStar && ec_rules_starring(82,3,saving));
        REQUIRE(!panel.applyButton.enabled && !panel.pasteButton.enabled && panel.pasteButton.hidden);
        REQUIRE(!panel.input.string.length && !panel.output.string.length && !panel.starButton.enabled);
        [panel toggleCommon:panel.starButton];
        [panel confirm:nil];
        [panel pasteResult:panel.pasteButton];
        REQUIRE(sentSerial == saving && sent == ECToggleCommon && pastes == 1 && copies == 1);
        REQUIRE(!ec_rules_result(82,3,beforeStar,text.bytes,text.length,result.bytes,result.length,true));
        REQUIRE(!ec_rules_result(82,3,saving,text.bytes,text.length,result.bytes,result.length,true));
        NSMutableDictionary *star = original[3].mutableCopy;
        star[@"common"] = @YES;
        NSArray *stored = @[original[0],star,original[1],original[2]];
        NSData *changed = [NSJSONSerialization dataWithJSONObject:stored options:0 error:NULL];
        REQUIRE(!ec_rules_updated(81,3,saving,changed.bytes,changed.length,1));
        REQUIRE(!ec_rules_updated(82,3,beforeStar,changed.bytes,changed.length,1));
        REQUIRE(!ec_rules_updated(82,3,saving,changed.bytes,changed.length,3));
        REQUIRE(ec_rules_updated(82,3,saving,changed.bytes,changed.length,1));
        REQUIRE(sent == ECPreview && sentRow == 1 && sentSerial != saving && !panel.applyButton.enabled);
        REQUIRE([panel.filter.selectedItem.representedObject isEqual:@"Work"]);
        REQUIRE([panel.search.stringValue isEqual:@"摘要"] && [panel.starButton.title containsString:@"取消常用"]);
        REQUIRE(!ec_rules_updated(82,3,saving,changed.bytes,changed.length,1));
        [panel.filter selectItemAtIndex:1]; // Unstar the only filtered match.
        [panel filterChanged:nil];
        REQUIRE(panel.rows.count == 1 && sentRow == 1);
        REQUIRE(ec_rules_result(82,1,sentSerial,text.bytes,text.length,result.bytes,result.length,true));
        beforeStar = sentSerial;
        [panel toggleCommon:panel.starButton];
        REQUIRE(sent == ECToggleCommon && sentRow == 1);
        NSData *restored = [NSJSONSerialization dataWithJSONObject:original options:0 error:NULL];
        REQUIRE(ec_rules_updated(82,1,sentSerial,restored.bytes,restored.length,3));
        REQUIRE(sent == ECPreview && sentRow < 0 && !panel.rows.count && !panel.empty.hidden);
        REQUIRE(!panel.ready && !panel.applyButton.enabled && panel.starButton.hidden);
        REQUIRE(!ec_rules_result(82,1,beforeStar,text.bytes,text.length,result.bytes,result.length,true));
        ec_rules_close(82);
        panel = fixture(83,YES);
        REQUIRE([panel.starButton.title containsString:@"Unstar"]);
        [panel toggleCommon:panel.starButton];
        saving = sentSerial;
        [panel cancelOperation:nil];
        REQUIRE(sent == ECCancel && !ec_rules_starring(83,0,saving));
        REQUIRE(!ec_rules_updated(83,0,saving,restored.bytes,restored.length,1));
        ec_rules_close(83);
        printf("Text action stars kept the selected rule through sorting and retired stale previews.\n");
        return 0;
    }
}
#endif
