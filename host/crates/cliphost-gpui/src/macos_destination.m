// The host owns the folder IDs, occurrence paths and revision. Only display
// labels go to AppKit, and a confirmed row returns its original array index.
#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <math.h>

typedef void (*DestinationReply)(void *, int32_t);
@class ECFavoriteDestination;
// Bind to the requesting host before reading the tree. Never attach a
// delayed sheet to another window the user switched to in the meantime.
static __weak NSWindow *destinationOwner;
static __weak NSWindow *destinationSheet;
static uint64_t destinationLease;
static bool destinationQueued;
static ECFavoriteDestination *destinationPending;

static NSArray<NSNumber *> *matchingRows(NSArray<NSString *> *labels, NSString *text) {
    NSString *query = [text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    NSMutableArray *rows = [NSMutableArray array];
    for (NSUInteger i=0; i<labels.count; i++) {
        if (!query.length || [labels[i] localizedStandardContainsString:query]) [rows addObject:@(i)];
    }
    return rows;
}

@interface ECFavoriteDestination : NSObject <NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate>
@property(nonatomic,strong) NSArray<NSString *> *labels;
@property(nonatomic,strong) NSArray<NSNumber *> *visible;
@property(nonatomic,strong) NSSearchField *search;
@property(nonatomic,strong) NSTableView *table;
@property(nonatomic,strong) NSTextField *empty;
@property(nonatomic,strong) NSButton *save;
@property(nonatomic) DestinationReply reply;
@property(nonatomic) void *context;
@property(nonatomic) uint64_t lease;
- (void)finish:(int32_t)index;
- (void)present:(NSWindow *)window chinese:(BOOL)zh limited:(BOOL)limited;
@end

@implementation ECFavoriteDestination
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table {
    return self.visible.count;
}
- (NSInteger)selected {
    NSInteger index = self.table.selectedRow;
    if (index < 0 || index >= (NSInteger)self.visible.count) return -1;
    return self.visible[index].integerValue;
}
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    if (row < 0 || row >= (NSInteger)self.visible.count) return nil;
    NSTextField *label = [table makeViewWithIdentifier:@"destination" owner:self];
    if (!label) {
        label = [NSTextField labelWithString:@""];
        label.identifier = @"destination";
        label.lineBreakMode = NSLineBreakByTruncatingMiddle;
        label.usesSingleLineMode = YES;
    }
    label.stringValue = self.labels[self.visible[row].unsignedIntegerValue];
    label.toolTip = label.stringValue;
    return label;
}
- (void)tableViewSelectionDidChange:(NSNotification *)notification {
    self.save.enabled = [self selected] >= 0;
}
- (void)controlTextDidChange:(NSNotification *)notification {
    self.visible = matchingRows(self.labels,self.search.stringValue);
    [self.table reloadData];
    self.empty.hidden = self.visible.count != 0;
    if (self.visible.count) {
        [self.table selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
        [self.table scrollRowToVisible:0];
    } else [self.table deselectAll:nil];
    self.save.enabled = [self selected] >= 0;
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)editor doCommandBySelector:(SEL)command {
    if (editor.hasMarkedText) return NO;
    if (command == @selector(moveDown:) || command == @selector(moveUp:)) {
        if (self.visible.count) {
            NSInteger next = self.table.selectedRow + (command == @selector(moveDown:) ? 1 : -1);
            next = MAX(0,MIN(next,(NSInteger)self.visible.count-1));
            [self.table selectRowIndexes:[NSIndexSet indexSetWithIndex:next] byExtendingSelection:NO];
            [self.table scrollRowToVisible:next];
        }
        return YES;
    }
    if (command == @selector(insertNewline:)) { [self.save performClick:nil]; return YES; }
    return NO;
}
- (void)confirm:(id)sender {
    if (self.table.clickedRow >= 0 && self.table.clickedRow == self.table.selectedRow)
        [self.save performClick:nil];
}
- (void)finish:(int32_t)index {
    DestinationReply callback = self.reply;
    if (!callback) return;
    void *context = self.context;
    self.reply = NULL;
    self.context = NULL;
    if (self.lease != destinationLease) index = -1;
    if (index >= (int32_t)self.labels.count) index = -2;
    if (destinationPending == self) destinationPending = nil;
    callback(context,index);
}
- (void)present:(NSWindow *)window chinese:(BOOL)zh limited:(BOOL)limited {
    if (!window.visible || window.attachedSheet || window != NSApp.keyWindow) {
        [self finish:-2];
        return;
    }
    NSAlert *sheet = [NSAlert new];
    sheet.messageText = zh ? @"收藏到…" : @"Save to Favorites";
    sheet.informativeText = limited ?
        (zh ? @"目录太多，仅显示部分路径。请选择目标后保存。" : @"Only some paths are shown. Choose a destination.") :
        (zh ? @"按名称或路径搜索收藏夹。" : @"Search by folder name or path.");
    self.save = [sheet addButtonWithTitle:zh ? @"收藏" : @"Save"];
    [sheet addButtonWithTitle:zh ? @"取消" : @"Cancel"].keyEquivalent = @"\e";

    CGFloat width = MAX(285,MIN(470,window.frame.size.width-118));
    NSView *body = [[NSView alloc] initWithFrame:NSMakeRect(0,0,width,264)];
    self.search = [[NSSearchField alloc] initWithFrame:NSMakeRect(0,234,width,26)];
    self.search.placeholderString = zh ? @"搜索收藏夹" : @"Search folders";
    self.search.delegate = self;
    [body addSubview:self.search];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,width,224)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    self.table = [[NSTableView alloc] initWithFrame:scroll.contentView.bounds];
    self.table.headerView = nil;
    self.table.rowHeight = 25;
    self.table.allowsMultipleSelection = NO;
    self.table.columnAutoresizingStyle = NSTableViewLastColumnOnlyAutoresizingStyle;
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"path"];
    column.width = NSWidth(self.table.bounds)-4;
    [self.table addTableColumn:column];
    self.table.dataSource = self;
    self.table.delegate = self;
    self.table.target = self;
    self.table.doubleAction = @selector(confirm:);
    scroll.documentView = self.table;
    [body addSubview:scroll];
    self.empty = [NSTextField labelWithString:zh ? @"未找到收藏夹" : @"No matching folders"];
    self.empty.frame = NSMakeRect(8,100,width-16,22);
    self.empty.alignment = NSTextAlignmentCenter;
    self.empty.textColor = NSColor.secondaryLabelColor;
    [body addSubview:self.empty];
    sheet.accessoryView = body;
    sheet.window.initialFirstResponder = self.search;
    [self controlTextDidChange:nil];
    destinationSheet = sheet.window;
    [sheet beginSheetModalForWindow:window completionHandler:^(NSModalResponse result) {
        [self finish:result == NSAlertFirstButtonReturn ? (int32_t)[self selected] : -1];
    }];
}
@end

#import "macos_star_panel.h"

void eaclip_destination_close(uint64_t lease) {
    if (!NSThread.isMainThread || !lease || lease != destinationLease) return;
    NSWindow *sheet = destinationSheet, *owner = destinationOwner;
    ECStarHover *hover = destinationHover;
    ECFavoriteDestination *pending = destinationPending;
    destinationLease = 0;
    destinationQueued = false;
    destinationPending = nil;
    destinationOwner = nil;
    destinationSheet = nil;
    destinationHover = nil;
    [destinationClick dismiss];
    destinationClick = nil;
    [hover finish:-1];
    if (pending || sheet) dispatch_async(dispatch_get_main_queue(), ^{
        @try {
            if (sheet && owner.attachedSheet == sheet) [owner endSheet:sheet returnCode:NSModalResponseCancel];
        } @catch (NSException *error) {}
        // An owner can disappear before its sheet completion runs. finish:
        // consumes the reply once across the queued, popup and sheet paths.
        [pending finish:-1];
    });
}

bool eaclip_pick_destination(uint64_t lease, const uint8_t *data, size_t length, bool chinese, bool limited,
                             void *context, DestinationReply reply) {
    if (!NSThread.isMainThread || !data || !length || length > 32*1024*1024 || !reply) return false;
    @autoreleasepool {
        @try {
            NSWindow *owner = destinationOwner;
            ECStarHover *hover = destinationHover;
            if (!lease || destinationLease != lease || destinationQueued) return false;
            if (!hover && (!owner || owner != NSApp.keyWindow || owner.attachedSheet ||
                (destinationClick && ![destinationClick contextCurrent]))) return false;
            NSArray *labels = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:data length:length]
                options:0 error:NULL];
            if (![labels isKindOfClass:NSArray.class] || !labels.count || labels.count > 20001) return false;
            for (id label in labels)
                if (![label isKindOfClass:NSString.class] || ![label length]) return false;
            ECFavoriteDestination *picker = [ECFavoriteDestination new];
            picker.labels = labels;
            picker.lease = lease;
            picker.context = context;
            picker.reply = reply;
            // The native search sheet owns input for a large or truncated tree.
            // A retired click must never be converted into a brand new sheet.
            [destinationClick dismiss];
            destinationClick = nil;
            destinationQueued = true;
            destinationPending = picker;
            dispatch_async(dispatch_get_main_queue(), ^{
                if (destinationLease != lease || hover != destinationHover || picker != destinationPending) {
                    [picker finish:-1];
                    return;
                }
                @try {
                    if (hover) [hover show:picker chinese:chinese limited:limited];
                    else [picker present:owner chinese:chinese limited:limited];
                } @catch (NSException *error) {
                    [hover finish:-2];
                    [picker finish:-2];
                }
            });
            return true;
        } @catch (NSException *error) { return false; }
    }
}

bool eaclip_destination_test(void) {
    @autoreleasepool {
        NSArray *labels = @[@"总目录", @"文章 / 茶馆", @"Study / Notes", @"收藏 / 茶馆"];
        return [matchingRows(labels,@" 茶馆 ") isEqual:@[@1,@3]] &&
            [matchingRows(labels,@"NOTES") isEqual:@[@2]] &&
            !matchingRows(labels,@"absent").count && matchingRows(labels,@"").count == labels.count;
    }
}

#ifdef EACLIP_DESTINATION_SMOKE
@interface ECStarMarkedInput : NSTextView
@end
@implementation ECStarMarkedInput
- (BOOL)hasMarkedText { return YES; }
@end

typedef struct { int calls; int32_t index; } StarProbe;
static void starReply(void *context, int32_t index) {
    StarProbe *probe = context;
    probe->calls++;
    probe->index = index;
}
static ECFavoriteDestination *starPicker(StarProbe *probe, NSArray<NSString *> *labels) {
    ECFavoriteDestination *picker = [ECFavoriteDestination new];
    picker.labels = labels;
    picker.visible = matchingRows(labels,@"");
    picker.lease = destinationLease;
    picker.reply = starReply;
    picker.context = probe;
    return picker;
}

// No window is ordered in, no event is posted and no keyboard monitor is
// installed. Use the same geometry, AppKit panel ownership and queue as a click.
static BOOL ecContextSmoke(void) {
    NSRect screen = NSMakeRect(-1440,-300,1440,900), work = NSMakeRect(-1440,-260,1440,836);
    ECPopupAnchor a;
    if (!ecPopupClick(screen,work,NSMakePoint(-1189.5,519.25),29,&a) ||
        a.display != 29 || a.trigger.x != 250 || a.trigger.y != 80 ||
        a.trigger.width != 1 || a.trigger.height != 1 || a.work.y != 24 ||
        !ecPopupClick(screen,work,NSMakePoint(-1,-260),29,&a) ||
        a.trigger.x != 1439 || a.trigger.y != 859 ||
        ecPopupClick(screen,work,NSMakePoint(-20,578),29,&a) ||
        ecPopupClick(screen,work,NSMakePoint(NAN,460),29,&a) ||
        ecPopupClick(screen,work,NSZeroPoint,0,&a) ||
        !NSEqualPoints(ecPopupPoint(screen,NSMakePoint(-1450,640)),NSMakePoint(-10,-40))) return NO;
    NSScreen *current = NSScreen.screens.firstObject;
    if (current) {
        uint32_t display = [current.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
        if (!ecPopupDisplayMatches(current.frame,current.visibleFrame,display,current) ||
            ecPopupDisplayMatches(current.frame,NSOffsetRect(current.visibleFrame,1,0),display,current) ||
            ecPopupDisplayMatches(current.frame,current.visibleFrame,display+1,current)) return NO;
    }
    if (ecPopupKey(124,NSEventModifierFlagFunction,@"") != ECPopupRight ||
        ecPopupKey(36,0,@"") != ECPopupEnter || ecPopupKey(76,0,@"") != ECPopupEnter ||
        ecPopupKey(51,0,@"") != ECPopupDelete || ecPopupKey(117,NSEventModifierFlagFunction,@"") != ECPopupDelete ||
        ecPopupKey(53,0,@"") != ECPopupEscape || ecPopupKey(48,NSEventModifierFlagShift,@"") != ECPopupTab ||
        ecPopupKey(8,NSEventModifierFlagCommand,@"c") != ECPopupCopy ||
        ecPopupKey(35,NSEventModifierFlagCommand,@"P") != ECPopupPin ||
        ecPopupKey(8,NSEventModifierFlagControl,@"c") || ecPopupKey(8,0,@"c") ||
        ecPopupKey(8,NSEventModifierFlagCommand|NSEventModifierFlagOption,@"c") ||
        ecPopupKey(36,NSEventModifierFlagShift,@"") ||
        !ecPopupMarked([[ECStarMarkedInput alloc] initWithFrame:NSZeroRect])) return NO;
    NSWindow *previousKey = NSApp.keyWindow;
    NSPanel *menu = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,240,250)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    menu.releasedWhenClosed = NO;
    NSView *view = [[NSView alloc] initWithFrame:menu.contentView.bounds];
    menu.contentView = view;
    void *raw = (__bridge void *)view;
    NSRect frame = NSMakeRect(-1200,70,240,250);
    ECAttachedPopup *popup = [ECAttachedPopup new];
    popup.context = YES;
    popup.work = work;
    popup.keys = [NSMutableArray array];
    if ([popup bind:view frame:screen] || ![popup bind:view frame:frame] ||
        [popup bind:view frame:frame] || !menu.becomesKeyOnlyIfNeeded || menu.visible ||
        NSApp.keyWindow != previousKey || eaclip_popup_focus(raw) ||
        eaclip_popup_fixture_panel_id(raw) != 0 || eaclip_popup_fixture_panel_id(NULL) != 0) return NO;
    ECAttachedPopup *other = [ECAttachedPopup new];
    other.work = work;
    if ([other bind:view frame:frame]) return NO;
    eaclip_context_release((__bridge_retained void *)popup);
    if (popup.invalid || ecPopupFor(raw) != popup) return NO;
    [popup enqueue:ECPopupDown repeat:YES];
    [popup enqueue:ECPopupEnter repeat:YES];
    [popup enqueue:ECPopupDelete repeat:YES];
    [popup enqueue:ECPopupPin repeat:YES];
    [popup enqueue:ECPopupSpace repeat:NO];
    if ([popup nextKey] != ECPopupDown || [popup nextKey] != ECPopupSpace || [popup nextKey]) return NO;
    [popup enqueue:ECPopupDelete repeat:NO];
    eaclip_popup_clear_keys(raw);
    if ([popup nextKey]) return NO;
    [popup enqueue:ECPopupCopy repeat:NO];
    [popup retire:nil];
    eaclip_popup_dismiss(raw);
    int32_t x, y;
    if (!popup.invalid || popup.keys.count || eaclip_popup_take_key(raw) ||
        eaclip_popup_local_pointer(raw,&x,&y) || menu.visible || NSApp.keyWindow != previousKey) return NO;
    [menu close];
    eaclip_context_release((__bridge_retained void *)other);
    return other.invalid;
}

int main(void) {
    @autoreleasepool {
        @try {
            [NSApplication sharedApplication];
            if (!eaclip_destination_test()) return 1;
            NSRect bounds = NSMakeRect(5,9,400,260), button = NSMakeRect(30,20,22,18);
            if (!NSEqualRects(starLocalRect(bounds,YES,button),NSMakeRect(35,29,22,18)) ||
                !NSEqualRects(starLocalRect(bounds,NO,button),NSMakeRect(35,231,22,18)) ||
                !NSIsEmptyRect(starLocalRect(bounds,YES,NSMakeRect(395,0,8,8))) ||
                !NSIsEmptyRect(starLocalRect(bounds,NO,NSMakeRect(NAN,0,8,8)))) return 2;
            NSRect screen = NSMakeRect(-1440,-300,1440,900);
            NSRect bottom = NSMakeRect(-1438,-296,28,28), top = NSMakeRect(-32,550,28,28);
            NSRect up = starPanelFrame(bottom,screen,20001), down = starPanelFrame(top,screen,3);
            if (!NSContainsRect(screen,up) || !NSContainsRect(screen,down) ||
                NSMinY(up) <= NSMaxY(bottom) || NSMaxY(down) >= NSMinY(top) ||
                !NSIsEmptyRect(starPanelFrame(button,NSMakeRect(0,0,320,120),2))) return 3;
            // No monitor or presentation in this test. Check the same
            // coordinate conversion and hit regions used by GPUI panels.
            ECPopupRect local = ecPopupLocal(screen,down);
            if (!NSEqualRects(ecPopupScreen(screen,local),down)) return 18;
            NSPanel *menu = [[NSPanel alloc] initWithContentRect:screen
                styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                backing:NSBackingStoreBuffered defer:NO];
            menu.releasedWhenClosed = NO;
            ECAttachedPopup *binding = [ECAttachedPopup new];
            binding.view = menu.contentView;
            binding.panel = menu;
            binding.frame = screen;
            objc_setAssociatedObject(menu,&ecPopupAssociation,binding,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
            void *raw = (__bridge void *)menu.contentView;
            const float root[] = {8,8,260,340,272,68,210,190};
            const float bad[] = {NAN,2,180,120};
            NSPoint child = NSMakePoint(-1120,480);
            if (eaclip_popup_regions(raw,bad,1) || eaclip_popup_regions(raw,root,0) ||
                !eaclip_popup_regions(raw,root,1) || [binding inside:child] ||
                ![binding inside:NSMakePoint(-1400,540)] || !eaclip_popup_regions(raw,root,2) ||
                ![binding inside:child] || [binding inside:NSMakePoint(-1100,555)] ||
                !eaclip_popup_regions(raw,root,1) || [binding inside:child] || menu.visible) return 19;
            [binding dismiss];
            if (!binding.invalid || eaclip_popup_pointer(raw) != -1 || eaclip_popup_focus(raw) ||
                eaclip_popup_regions(raw,root,1) || menu.visible) return 20;
            [menu close];
            puts("Mac GPUI popup tracked only painted cards and ignored stale input on a secondary screen.");
            if (!ecContextSmoke()) return 21;
            puts("Mac context popup preserved owner focus, scoped navigation and retired stale bindings offscreen.");

            NSTimeInterval left = 0;
            if (starDeparture(NSZeroPoint,bottom,up,1,&left) ||
                starDeparture(NSZeroPoint,bottom,up,1.35,&left) ||
                starDeparture(NSMakePoint(NSMidX(up),NSMidY(up)),bottom,up,1.4,&left) || left ||
                starDeparture(NSZeroPoint,bottom,up,2,&left) ||
                !starDeparture(NSZeroPoint,bottom,up,2.37,&left)) return 4;
            NSView *detached = [[NSView alloc] initWithFrame:bounds];
            if (eaclip_destination_begin(45,NULL) ||
                eaclip_destination_begin(45,(__bridge void *)detached) || destinationLease) return 22;
            // No application data, active window, editor, monitor or pasteboard.
            // Exercise lease retirement while waiting for a shared tree reply.
            ECAttachedPopup *click = [ECAttachedPopup new];
            click.folderPicker = YES;
            click.context = YES;
            click.keys = [NSMutableArray array];
            [click enqueue:ECPopupDown repeat:YES];
            [click enqueue:ECPopupEnter repeat:YES];
            [click enqueue:ECPopupDelete repeat:NO];
            [click enqueue:ECPopupCopy repeat:NO];
            [click enqueue:ECPopupEnter repeat:NO];
            if ([click nextKey] != ECPopupDown || [click nextKey] != ECPopupEnter ||
                [click nextKey] || click.searchRequested) return 23;
            destinationLease = 45;
            destinationClick = click;
            ECPopupAnchor missing;
            if (eaclip_destination_anchor(45,&missing) || destinationHover) return 24;
            eaclip_destination_close(44);
            if (destinationClick != click || click.invalid) return 25;
            eaclip_destination_close(45);
            if (destinationClick || !click.invalid || destinationLease) return 26;
            if (eaclip_destination_hover(1,NULL,0,0,22,22,1) ||
                eaclip_destination_hover(1,(__bridge void *)detached,0,0,22,22,500)) return 5;

            // Create a real table and buttons without ordering a window or
            // installing event handlers. A selection change alone cannot save.
            NSArray *labels = @[@"Root",@"Recent  ·  Home / Tea",@"Work / Tea",@"Work / Notes"];
            StarProbe probe = {0};
            destinationLease = 41;
            ECStarHover *hover = [ECStarHover new];
            destinationHover = hover;
            hover.picker = starPicker(&probe,labels);
            hover.count = 500;
            [hover build:down];
            if (hover.panel.visible || hover.panel.canBecomeKeyWindow || hover.panel.canBecomeMainWindow ||
                hover.table.numberOfRows != 4 || hover.table.selectedRow != -1 ||
                hover.table.action != @selector(choose:)) return 6;
            [hover.table selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
            [hover confirmRow:-1 selected:0 hit:0];
            [hover confirmRow:1 selected:1 hit:2];
            [hover confirmRow:4 selected:4 hit:4];
            if (probe.calls) return 7;
            [hover confirmRow:0 selected:0 hit:0];
            [hover cancel:nil];
            eaclip_destination_close(41);
            if (probe.calls != 1 || probe.index != 0 || hover.panel || destinationLease) return 8;

            probe = (StarProbe){0};
            destinationLease = 42;
            hover = [ECStarHover new];
            destinationHover = hover;
            hover.picker = starPicker(&probe,labels);
            ECFavoriteDestination *search = hover.picker;
            search.table = [[NSTableView alloc] initWithFrame:bounds];
            [search.table addTableColumn:[[NSTableColumn alloc] initWithIdentifier:@"search"]];
            search.table.dataSource = search;
            search.table.delegate = search;
            search.search = [[NSSearchField alloc] initWithFrame:button];
            search.search.stringValue = @"work /";
            [search controlTextDidChange:nil];
            if (![hover.picker.visible isEqual:@[@2,@3]]) return 9;
            if ([search selected] != 2 ||
                ![search control:search.search textView:[[NSTextView alloc] initWithFrame:bounds]
                         doCommandBySelector:@selector(moveDown:)] ||
                [search selected] != 3) return 16;
            if ([search control:search.search textView:[[ECStarMarkedInput alloc] initWithFrame:bounds]
                        doCommandBySelector:@selector(insertNewline:)] || probe.calls) return 17;
            [hover confirmRow:1 selected:1 hit:1];
            [hover confirmRow:0 selected:0 hit:0];
            eaclip_destination_close(42);
            if (probe.calls != 1 || probe.index != 3) return 10;

            probe = (StarProbe){0};
            destinationLease = 43;
            hover = [ECStarHover new];
            destinationHover = hover;
            hover.picker = starPicker(&probe,labels);
            eaclip_destination_close(42);
            if (probe.calls || hover.closed || destinationLease != 43) return 11;
            eaclip_destination_close(43);
            [hover cancel:nil];
            if (probe.calls != 1 || probe.index != -1) return 12;

            // Retire after ownership has passed to the queued main-thread
            // callback. Neither another enqueue nor a second reply is valid.
            static StarProbe queued;
            destinationLease = 44;
            destinationHover = [ECStarHover new];
            NSData *data = [NSJSONSerialization dataWithJSONObject:labels options:0 error:NULL];
            if (!eaclip_pick_destination(44,data.bytes,data.length,false,false,&queued,starReply) ||
                eaclip_pick_destination(44,data.bytes,data.length,false,false,&queued,starReply)) return 13;
            eaclip_destination_close(44);
            __block BOOL drained = NO;
            dispatch_async(dispatch_get_main_queue(), ^{ drained = YES; });
            for (int i=0; i<100 && !drained; ++i)
                [NSRunLoop.mainRunLoop runMode:NSDefaultRunLoopMode beforeDate:[NSDate dateWithTimeIntervalSinceNow:.01]];
            if (!drained || destinationPending || queued.calls != 1 || queued.index != -1) return 14;
            puts("Mac favorites destination separated explicit clicks from hover and retained the sheet fallback.");
            return 0;
        } @catch (NSException *error) { return 15; }
    }
}
#endif
