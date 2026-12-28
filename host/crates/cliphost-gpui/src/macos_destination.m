// The host owns the folder IDs, occurrence paths and revision. Only display
// labels go to AppKit, and a confirmed row returns its original array index.
#import <AppKit/AppKit.h>
#include <stdbool.h>

typedef void (*DestinationReply)(void *, int32_t);
// Bind to the requesting host before reading the tree. Never attach a
// delayed sheet to another window the user switched to in the meantime.
static __weak NSWindow *destinationOwner;
static __weak NSWindow *destinationSheet;
static uint64_t destinationLease;

bool eaclip_destination_begin(uint64_t lease) {
    if (!NSThread.isMainThread || !lease || destinationLease) return false;
    NSWindow *owner = NSApp.keyWindow;
    if (!owner.visible || owner.attachedSheet) return false;
    destinationOwner = owner;
    destinationLease = lease;
    return true;
}

void eaclip_destination_close(uint64_t lease) {
    if (!NSThread.isMainThread || !lease || lease != destinationLease) return;
    NSWindow *sheet = destinationSheet, *owner = destinationOwner;
    destinationLease = 0;
    destinationOwner = nil;
    destinationSheet = nil;
    if (owner && sheet) dispatch_async(dispatch_get_main_queue(), ^{
        if (owner.attachedSheet == sheet) [owner endSheet:sheet returnCode:NSModalResponseCancel];
    });
}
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
    self.reply = NULL;
    if (callback) callback(self.context,index);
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

bool eaclip_pick_destination(uint64_t lease, const uint8_t *data, size_t length, bool chinese, bool limited,
                             void *context, DestinationReply reply) {
    if (!NSThread.isMainThread || !data || !length || length > 32*1024*1024 || !reply) return false;
    @autoreleasepool {
        @try {
            NSWindow *owner = destinationOwner;
            if (!owner || owner != NSApp.keyWindow || owner.attachedSheet || destinationLease != lease) return false;
            NSArray *labels = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:data length:length]
                options:0 error:NULL];
            if (![labels isKindOfClass:NSArray.class] || !labels.count || labels.count > 20001) return false;
            for (id label in labels)
                if (![label isKindOfClass:NSString.class] || ![label length]) return false;
            ECFavoriteDestination *picker = [ECFavoriteDestination new];
            picker.labels = labels;
            picker.context = context;
            picker.reply = reply;
            dispatch_async(dispatch_get_main_queue(), ^{
                if (destinationLease != lease) { [picker finish:-1]; return; }
                @try { [picker present:owner chinese:chinese limited:limited]; }
                @catch (NSException *error) { [picker finish:-2]; }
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
