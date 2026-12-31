// Table results have no paths or live image handles. The only system
// pasteboard access is the Copy action on a reviewed, editable grid.
#import <AppKit/AppKit.h>
#import "macos_language.h"
#include <math.h>
#include <stdio.h>
#include <stdint.h>
#include <dispatch/dispatch.h>
#include <stdbool.h>

static NSString *rsTableLabel(NSString *zh, NSString *en) {
    return rsUIIsChinese() ? zh : en;
}

typedef NSArray<NSArray<NSString *> *> *RSTableRows;
enum { RSTableBudget = 1024 * 1024 };

typedef void (*RSTableSink)(void *, const uint8_t *, size_t);
extern bool rustshot_macos_table_markdown(const uint8_t *, size_t, size_t, size_t, void *, RSTableSink);

static void rsTableReceiveMarkdown(void *ctx, const uint8_t *bytes, size_t count) {
    // GFM entities expand an input byte at most sixfold, plus cell delimiters.
    if (!ctx || !bytes || !count || count > 7 * RSTableBudget) return;
    @try {
        NSMutableData *output = (__bridge NSMutableData *)ctx;
        [output appendBytes:bytes length:count];
    } @catch (NSException *exception) {}
}

static BOOL rsTableCell(NSString *s) {
    if (![s isKindOfClass:NSString.class] || s.length > 4096 ||
        [s lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > 4096 ||
        ![s canBeConvertedToEncoding:NSUTF8StringEncoding]) return NO;
    for (NSUInteger i=0; i<s.length; ++i) {
        unichar c = [s characterAtIndex:i];
        if (c < 32 || (127 <= c && c <= 159) || c == 0x2028 || c == 0x2029) return NO;
    }
    return YES;
}

static BOOL rsTableValid(RSTableRows rows) {
    if (![rows isKindOfClass:NSArray.class] || !rows.count || rows.count > 256) return NO;
    NSUInteger columns = 0, bytes = 0;
    for (NSArray *row in rows) {
        if (![row isKindOfClass:NSArray.class] || !row.count || row.count > 16 ||
            (columns && columns != row.count)) return NO;
        columns = row.count;
        for (NSString *cell in row) {
            if (!rsTableCell(cell)) return NO;
            bytes += [cell lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
            if (bytes > RSTableBudget) return NO;
        }
    }
    return YES;
}

// A spreadsheet can interpret an OCR mistake or an untrusted screenshot as
// a formula. Quote potentially executable cells, keeping signed numbers intact.
static BOOL rsTableLiteral(NSString *cell) {
    NSString *s = [cell stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (!s.length) return NO;
    unichar first = [s characterAtIndex:0];
    if (first == '=' || first == '@') return YES;
    if (first != '+' && first != '-') return NO;
    if (s.length == 1) return NO;
    NSCharacterSet *other = [NSCharacterSet characterSetWithCharactersInString:@"0123456789.,% "].invertedSet;
    return [s rangeOfCharacterFromSet:other options:0 range:NSMakeRange(1,s.length-1)].location != NSNotFound;
}

static NSString *rsTableEscape(NSString *cell) {
    NSString *escaped = [cell stringByReplacingOccurrencesOfString:@"&" withString:@"&amp;"];
    escaped = [escaped stringByReplacingOccurrencesOfString:@"<" withString:@"&lt;"];
    escaped = [escaped stringByReplacingOccurrencesOfString:@">" withString:@"&gt;"];
    escaped = [escaped stringByReplacingOccurrencesOfString:@"\"" withString:@"&quot;"];
    return [escaped stringByReplacingOccurrencesOfString:@"'" withString:@"&#39;"];
}

static NSPasteboardItem *rsTableFormat(RSTableRows rows, NSIndexSet *indexes, BOOL markdown) {
    if (!indexes.count || indexes.lastIndex >= rows.count || !rsTableValid(rows)) return nil;
    NSMutableString *text = [NSMutableString string];
    NSMutableString *html = markdown ? nil : [NSMutableString stringWithString:
        @"<html><head><meta charset=\"utf-8\"></head><body><table><tbody>"];
    [indexes enumerateIndexesUsingBlock:^(NSUInteger i, BOOL *stop) {
        if (!markdown && i != indexes.firstIndex) [text appendString:@"\r\n"];
        [html appendString:@"<tr>"];
        NSUInteger col = 0;
        for (NSString *source in rows[i]) {
            if (col++) [text appendString:@"\t"];
            NSString *cell = rsTableLiteral(source) ? [@"'" stringByAppendingString:source] : source;
            if (markdown) {
                [text appendString:cell];
                continue;
            }
            if ([cell containsString:@"\""]) {
                [text appendFormat:@"\"%@\"",[cell stringByReplacingOccurrencesOfString:@"\"" withString:@"\"\""]];
            } else {
                [text appendString:cell];
            }
            [html appendFormat:@"<td style=\"white-space:pre-wrap;mso-number-format:'\\@'\">%@</td>",rsTableEscape(cell)];
        }
        [html appendString:@"</tr>"];
        if (markdown) [text appendString:@"\n"];
    }];
    NSPasteboardItem *item = [NSPasteboardItem new];
    if (markdown) {
        // Publish just the reviewed GFM text. Offering spreadsheet flavors
        // alongside it can cause rich-text editors to paste a rendered table.
        NSData *wire = [text dataUsingEncoding:NSUTF8StringEncoding];
        NSMutableData *output = [NSMutableData data];
        if (!rustshot_macos_table_markdown(wire.bytes,wire.length,indexes.count,rows.firstObject.count,
                                          (__bridge void *)output,rsTableReceiveMarkdown) || !output.length) return nil;
        NSString *gfm = [[NSString alloc] initWithData:output encoding:NSUTF8StringEncoding];
        if (!gfm || ![item setString:gfm forType:NSPasteboardTypeString]) return nil;
    } else {
        [html appendString:@"</tbody></table></body></html>"];
        if (![item setString:text forType:NSPasteboardTypeTabularText] ||
            ![item setString:text forType:NSPasteboardTypeString] ||
            ![item setData:[html dataUsingEncoding:NSUTF8StringEncoding] forType:NSPasteboardTypeHTML]) return nil;
    }
    if (![item setData:NSData.data forType:@"org.nspasteboard.AutoGeneratedType"] ||
        ![item setString:@"1" forType:@"cc.alinko.eaclip.internal"]) return nil;
    return item;
}

@class RSTableReview;
static RSTableReview *rsTableHistory;

bool rustshot_macos_table_preview_active(void) {
    return NSThread.isMainThread && rsTableHistory != nil;
}
@interface RSTableReview : NSWindowController <NSTableViewDataSource,NSTableViewDelegate,NSWindowDelegate>
@property(strong) NSMutableArray<NSMutableArray<NSString *> *> *values;
@property(strong) NSTableView *grid;
@property(strong) NSButton *allButton;
@property(strong) NSButton *rowsButton;
@property(strong) NSButton *cancelButton;
@property(strong) NSPopUpButton *format;
@property(strong) NSTextField *instructions;
@property(strong) NSTextField *message;
@property BOOL lastCopyFailed;
@property(copy) BOOL (^sourceCurrent)(void);
- (instancetype)initWithRows:(RSTableRows)rows;
- (NSIndexSet *)prepareCopy:(id)sender;
- (BOOL)publishTo:(NSPasteboard *)board expected:(NSInteger)expected indexes:(NSIndexSet *)indexes;
- (void)copyTable:(id)sender;
- (void)cancelTable:(id)sender;
@end

@interface RSTablePanel : NSPanel
@end
@implementation RSTablePanel
- (BOOL)canBecomeKeyWindow { return YES; }
- (void)cancelOperation:(id)sender {
    [(RSTableReview *)self.windowController cancelTable:sender];
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    RSTableReview *review = (RSTableReview *)self.windowController;
    if (review.sourceCurrent && !review.sourceCurrent()) return YES;
    NSEventModifierFlags flags = event.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
    // Preserve the field editor's native copy/undo shortcuts while editing.
    if (flags == NSEventModifierFlagCommand && [event.charactersIgnoringModifiers.lowercaseString isEqual:@"c"] &&
        self.firstResponder == review.grid) {
        [review copyTable:review.grid.numberOfSelectedRows ? review.rowsButton : review.allButton];
        return YES;
    }
    return [super performKeyEquivalent:event];
}
@end

@implementation RSTableReview
- (instancetype)initWithRows:(RSTableRows)rows {
    if (!rsTableValid(rows)) return nil;
    NSPanel *panel = [[RSTablePanel alloc] initWithContentRect:NSMakeRect(0,0,780,450)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable
        backing:NSBackingStoreBuffered defer:NO];
    self = [super initWithWindow:panel];
    if (!self) return nil;
    panel.releasedWhenClosed = NO;
    panel.hidesOnDeactivate = NO;
    panel.delegate = self;
    panel.contentMinSize = NSMakeSize(590,288);
    panel.restorable = NO;
    self.values = [NSMutableArray arrayWithCapacity:rows.count];
    for (NSArray *row in rows) [self.values addObject:[row mutableCopy]];

    NSView *content = panel.contentView;
    NSTextField *title = [NSTextField labelWithString:@""];
    self.instructions = title;
    title.font = [NSFont systemFontOfSize:13 weight:NSFontWeightMedium];
    title.frame = NSMakeRect(18,410,744,22);
    title.autoresizingMask = NSViewWidthSizable|NSViewMinYMargin;
    [content addSubview:title];

    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(16,90,748,312)];
    scroll.autoresizingMask = NSViewWidthSizable|NSViewHeightSizable;
    scroll.hasVerticalScroller = YES;
    scroll.hasHorizontalScroller = YES;
    scroll.borderType = NSBezelBorder;
    NSTableView *table = [[NSTableView alloc] initWithFrame:scroll.contentView.bounds];
    self.grid = table;
    table.rowHeight = 26;
    table.intercellSpacing = NSMakeSize(8,2);
    table.usesAlternatingRowBackgroundColors = YES;
    table.gridStyleMask = NSTableViewSolidVerticalGridLineMask|NSTableViewSolidHorizontalGridLineMask;
    table.allowsMultipleSelection = YES;
    table.allowsEmptySelection = YES;
    table.allowsColumnReordering = NO;
    table.columnAutoresizingStyle = NSTableViewNoColumnAutoresizing;
    for (NSUInteger i=0; i<=rows.firstObject.count; ++i) {
        NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@(i).stringValue];
        column.title = i ? [NSString stringWithFormat:@"%C",(unichar)('A'+i-1)] : @"#";
        column.editable = i != 0;
        column.minWidth = i ? 60 : 36;
        column.maxWidth = i ? 1600 : 52;
        NSTextFieldCell *cell = [[NSTextFieldCell alloc] initTextCell:@""];
        cell.editable = i != 0;
        cell.selectable = i != 0;
        cell.lineBreakMode = NSLineBreakByTruncatingTail;
        cell.usesSingleLineMode = YES;
        cell.font = [NSFont systemFontOfSize:13];
        cell.textColor = i ? NSColor.labelColor : NSColor.secondaryLabelColor;
        if (!i) cell.alignment = NSTextAlignmentRight;
        column.dataCell = cell;
        CGFloat width = 38;
        if (i) {
            width = MAX(96,MIN(340,680 / (CGFloat)rows.firstObject.count-8));
            for (NSArray<NSString *> *row in rows) {
                CGFloat measured = [row[i-1] sizeWithAttributes:@{NSFontAttributeName:cell.font}].width;
                width = MAX(width,MIN(340,ceil(measured)+18));
                if (width >= 340) break;
            }
        }
        column.width = width;
        [table addTableColumn:column];
    }
    table.dataSource = self;
    table.delegate = self;
    scroll.documentView = table;
    [content addSubview:scroll];
    panel.initialFirstResponder = table;
    [table reloadData];

    self.message = [NSTextField labelWithString:@""];
    self.message.font = [NSFont systemFontOfSize:12];
    self.message.frame = NSMakeRect(18,60,744,21);
    self.message.autoresizingMask = NSViewWidthSizable|NSViewMaxYMargin;
    [content addSubview:self.message];
    NSButton *cancel = [NSButton buttonWithTitle:@"" target:self action:@selector(cancelTable:)];
    self.cancelButton = cancel;
    cancel.keyEquivalent = @"\x1b";
    cancel.frame = NSMakeRect(12,14,100,34);
    cancel.autoresizingMask = NSViewMaxXMargin|NSViewMaxYMargin;
    self.format = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(116,16,132,28) pullsDown:NO];
    [self.format addItemsWithTitles:@[@"TSV", @"Markdown"]];
    [self.format selectItemAtIndex:0];
    self.format.target = self;
    self.format.action = @selector(formatChanged:);
    self.format.autoresizingMask = NSViewMaxXMargin|NSViewMaxYMargin;
    self.rowsButton = [NSButton buttonWithTitle:@"" target:self action:@selector(copyTable:)];
    self.rowsButton.frame = NSMakeRect(448,14,164,34);
    self.allButton = [NSButton buttonWithTitle:@"" target:self action:@selector(copyTable:)];
    self.allButton.frame = NSMakeRect(612,14,156,34);
    self.allButton.keyEquivalent = @"\r";
    self.allButton.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    self.rowsButton.autoresizingMask = self.allButton.autoresizingMask = NSViewMinXMargin|NSViewMaxYMargin;
    [content addSubview:cancel];
    [content addSubview:self.format];
    [content addSubview:self.rowsButton];
    [content addSubview:self.allButton];
    [self languageChanged:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(languageChanged:)
        name:RSUILanguageDidChange object:nil];
    return self;
}
- (void)languageChanged:(NSNotification *)note {
    self.window.title = rsTableLabel(@"识别表格",@"Recognized Table");
    self.instructions.stringValue = [NSString stringWithFormat:
        rsTableLabel(@"%lu 行 × %lu 列    双击单元格修改，按住 ⌘ 可选多行。",
                     @"%lu rows × %lu columns    Double-click to edit. ⌘-click to select more rows."),
        (unsigned long)self.values.count,(unsigned long)self.values.firstObject.count];
    self.cancelButton.title = rsTableLabel(@"取消",@"Cancel");
    [self.format itemAtIndex:0].title = rsTableLabel(@"电子表格",@"Spreadsheet");
    self.format.accessibilityLabel = rsTableLabel(@"复制格式",@"Copy format");
    self.format.toolTip = rsTableLabel(@"电子表格使用 TSV 和 HTML。Markdown 以复制范围的第一行为表头。",
        @"Spreadsheet copies TSV and HTML. Markdown uses the first copied row as the header.");
    self.rowsButton.title = rsTableLabel(@"复制选中行",@"Copy Selected Rows");
    self.allButton.title = rsTableLabel(@"复制整个表格",@"Copy Table");
    if (self.lastCopyFailed) [self showCopyFailure];
    else [self updateStatus];
}

- (NSInteger)numberOfRowsInTableView:(NSTableView *)tableView {
    return (NSInteger)self.values.count;
}
- (id)tableView:(NSTableView *)table objectValueForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    NSInteger index = column.identifier.integerValue;
    if (row < 0 || row >= (NSInteger)self.values.count) return nil;
    if (!index) return @(row+1).stringValue;
    if (index < 1 || index > (NSInteger)self.values[row].count) return nil;
    return self.values[row][index-1];
}
- (BOOL)tableView:(NSTableView *)table shouldEditTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    return row >= 0 && row < (NSInteger)self.values.count && column.identifier.integerValue > 0;
}
- (void)tableView:(NSTableView *)table setObjectValue:(id)value forTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    NSInteger index = column.identifier.integerValue;
    if (row < 0 || row >= (NSInteger)self.values.count ||
        index < 1 || index > (NSInteger)self.values[row].count) return;
    self.values[row][index-1] = [value isKindOfClass:NSString.class] ? [value copy] : @"";
    [self updateStatus];
}
- (void)tableViewSelectionDidChange:(NSNotification *)notification {
    [self updateStatus];
}
- (void)formatChanged:(id)sender {
    [self updateStatus];
}
- (void)updateStatus {
    self.lastCopyFailed = NO;
    BOOL valid = rsTableValid(self.values);
    self.allButton.enabled = valid;
    self.rowsButton.enabled = valid && self.grid.numberOfSelectedRows > 0;
    self.message.textColor = valid ? NSColor.secondaryLabelColor : NSColor.systemRedColor;
    if (!valid) {
        self.message.stringValue = rsTableLabel(@"单元格不能换行或含制表符，单格最多 4 KiB，整表最多 1 MiB。",
            @"One line per cell, no tabs. Limit 4 KiB per cell and 1 MiB per table.");
        return;
    }
    for (NSArray *row in self.values) {
        for (NSString *value in row) {
            if (rsTableLiteral(value)) {
                self.message.stringValue = self.format.indexOfSelectedItem == 1 ?
                    rsTableLabel(@"Markdown 以复制范围的第一行为表头，疑似公式会加上单引号。",
                        @"First copied row is the Markdown header. Formula-like cells get an apostrophe.") :
                    rsTableLabel(@"疑似公式的值复制时会加上单引号，按文字处理。",
                        @"Formula-like values will be prefixed with an apostrophe to paste as text.");
                return;
            }
        }
    }
    self.message.stringValue = self.format.indexOfSelectedItem == 1 ?
        rsTableLabel(@"Markdown 使用复制范围的第一行作为表头。",@"Markdown uses the first copied row as the header.") :
        rsTableLabel(@"请核对识别结果。复制后可粘贴到电子表格。",
            @"Review the cells before copying them into your spreadsheet.");
}
- (void)finish:(NSModalResponse)result {
    NSWindow *parent = self.window.sheetParent;
    if (parent) [parent endSheet:self.window returnCode:result];
    else [self.window close];
}
- (void)cancelTable:(id)sender {
    [self finish:NSModalResponseCancel];
}
- (BOOL)windowShouldClose:(NSWindow *)sender {
    if (sender.sheetParent) {
        [self cancelTable:nil];
        return NO;
    }
    return YES;
}
- (void)windowWillClose:(NSNotification *)notification {
    if (rsTableHistory == self) rsTableHistory = nil;
}
- (NSIndexSet *)prepareCopy:(id)sender {
    if (self.sourceCurrent && !self.sourceCurrent()) return nil;
    id responder = self.window.firstResponder;
    if ([responder conformsToProtocol:@protocol(NSTextInputClient)] &&
        [(id<NSTextInputClient>)responder hasMarkedText]) return nil;
    if (![self.window makeFirstResponder:self.grid]) return nil;
    [self updateStatus];
    if (!self.allButton.enabled) return nil;
    return sender == self.rowsButton ? self.grid.selectedRowIndexes :
        [NSIndexSet indexSetWithIndexesInRange:NSMakeRange(0,self.values.count)];
}
- (BOOL)publishTo:(NSPasteboard *)board expected:(NSInteger)expected indexes:(NSIndexSet *)indexes {
    if (!board || expected < 0 || self.format.indexOfSelectedItem < 0) return NO;
    NSPasteboardItem *item = rsTableFormat(self.values,indexes,self.format.indexOfSelectedItem == 1);
    if (!item || (self.sourceCurrent && !self.sourceCurrent()) || board.changeCount != expected) return NO;
    NSInteger cleared = [board clearContents];
    return cleared >= 0 && cleared != expected && board.changeCount == cleared && [board writeObjects:@[item]];
}
- (void)copyTable:(id)sender {
    NSIndexSet *indexes = [self prepareCopy:sender];
    if (!indexes.count) return;
    @try {
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        if ([self publishTo:board expected:board.changeCount indexes:indexes]) {
            [self finish:NSModalResponseOK];
            return;
        }
    } @catch (NSException *exception) {}
    [self showCopyFailure];
}
- (void)showCopyFailure {
    self.lastCopyFailed = YES;
    self.message.textColor = NSColor.systemRedColor;
    self.message.stringValue = rsTableLabel(@"剪贴板已变化或无法写入，请重试。",@"The clipboard changed or is unavailable. Try again.");
}
@end

static bool rsTablePreview(NSWindow *owner, RSTableRows rows, BOOL (^sourceCurrent)(void),
                           void (^pinFinished)(void)) {
    if (!NSThread.isMainThread || !NSApp || !rsTableValid(rows)) return false;
    if (owner && (owner.attachedSheet || !owner.isVisible)) return false;
    if (!owner && rsTableHistory) return false;
    @try {
        RSTableReview *review = [[RSTableReview alloc] initWithRows:rows];
        if (!review) return false;
        if (owner) {
            review.sourceCurrent = sourceCurrent;
            if (sourceCurrent && !sourceCurrent()) return false;
            __weak NSWindow *parent = owner;
            [owner beginSheet:review.window completionHandler:^(NSModalResponse result) {
                [review.window orderOut:nil];
                if (pinFinished) pinFinished();
                else if (result == NSModalResponseOK) [parent close];
            }];
        } else {
            // Defer the focus transition until the GPUI update has returned.
            rsTableHistory = review;
            dispatch_async(dispatch_get_main_queue(), ^{
                if (rsTableHistory != review) return;
                @try {
                    [review.window center];
                    [review.window makeKeyAndOrderFront:nil];
                } @catch (NSException *exception) {
                    if (rsTableHistory == review) rsTableHistory = nil;
                    [review.window orderOut:nil];
                }
            });
        }
        return true;
    } @catch (NSException *exception) { return false; }
}

bool rustshot_macos_table_preview(NSWindow *owner, RSTableRows rows) {
    return rsTablePreview(owner,rows,nil,nil);
}

// A pin is a persistent reference. Only dismiss the review, even after Copy.
bool rustshot_macos_pin_table_preview(NSWindow *owner, RSTableRows rows,
                                     BOOL (^sourceCurrent)(void), void (^finished)(void)) {
    return owner && sourceCurrent && finished && rsTablePreview(owner,rows,sourceCurrent,finished);
}

static RSTableRows rsTableRead(const uint8_t *bytes, size_t count) {
    if (!bytes || !count || count > 3*RSTableBudget) return nil;
    id result = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:bytes length:count]
        options:0 error:nil];
    return rsTableValid(result) ? result : nil;
}

int rustshot_macos_table_preview_json(const uint8_t *bytes, size_t count) {
    if (!NSThread.isMainThread) return 1;
    @autoreleasepool {
        @try {
            if (rsTableHistory) return 2;
            return rustshot_macos_table_preview(nil,rsTableRead(bytes,count)) ? 0 : 1;
        } @catch (NSException *exception) { return 1; }
    }
}

#ifdef RUSTSHOT_SMOKE
@interface RSTablePinFixture : NSPanel
@property(nonatomic,strong) RSTableReview *review;
@property(nonatomic,copy) void (^reply)(NSModalResponse);
@property(nonatomic) BOOL closeRequested;
@end
@implementation RSTablePinFixture
- (BOOL)isVisible { return !self.closeRequested; }
- (void)close { self.closeRequested = YES; }
- (void)beginSheet:(NSWindow *)sheet completionHandler:(void (^)(NSModalResponse))completion {
    self.review = (RSTableReview *)sheet.windowController;
    self.reply = completion;
}
@end

// Keep the panel offscreen. All publishing, including the stale-version case,
// targets a fresh named pasteboard. No OCR, screen or user data is required.
int rustshot_table_markdown_smoke(RSUITestSwitch choose) {
    @autoreleasepool {
        if (!NSThread.isMainThread || !choose || rsTableHistory) return 27;
        [NSApplication sharedApplication];
        NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
        if (!board) return 1;
        BOOL original = rsUIIsChinese();
        @try {
            BOOL zh = choose(false);
            NSData *json = [@"[[\"编号\",\"金额\",\"说明\"],[\"003\",\"-12.50\",\"x\\\"y\"],[\"04\",\"=B2\",\"<A&B>\"]]"
                dataUsingEncoding:NSUTF8StringEncoding];
            RSTableRows rows = rsTableRead(json.bytes,json.length);
            if (!rows || rows.count != 3 || rsTableValid(@[]) || rsTableValid(@[@[@"a"],@[@"b",@"c"]]) ||
                rsTableValid(@[@[@"a\tb"]]) || rsTableValid(@[@[@"a\nb"]]) ||
                rsTableValid((id)@[@[NSNull.null]])) return 2;
            RSTableReview *review = [[RSTableReview alloc] initWithRows:rows];
            if (!review || review.window.visible || !review.allButton.enabled || review.rowsButton.enabled ||
                review.grid.numberOfRows != 3 || review.grid.numberOfColumns != 4) return 3;
            if (review.format.numberOfItems != 2 || review.format.indexOfSelectedItem != 0 ||
                review.format.target != review || review.format.action != @selector(formatChanged:) ||
                ![review.format.selectedItem.title isEqual:(zh ? @"电子表格" : @"Spreadsheet")]) return 28;
            NSTableColumn *name = review.grid.tableColumns[1];
            if ([review tableView:review.grid shouldEditTableColumn:review.grid.tableColumns[0] row:0] ||
                ![review tableView:review.grid shouldEditTableColumn:name row:1]) return 4;
            [review tableView:review.grid setObjectValue:@"invalid\nvalue" forTableColumn:name row:2];
            if (review.allButton.enabled) return 5;
            [review tableView:review.grid setObjectValue:@"" forTableColumn:name row:2];
            NSIndexSet *subset = [NSIndexSet indexSetWithIndexesInRange:NSMakeRange(1,2)];
            [review.grid selectRowIndexes:subset byExtendingSelection:NO];
            [review updateStatus];
            if (!review.rowsButton.enabled || ![rows[2][0] isEqualToString:@"04"]) return 6;
            NSInteger old = board.changeCount;
            [board clearContents];
            if (![board setString:@"other" forType:NSPasteboardTypeString]) return 7;
            if ([review publishTo:board expected:old indexes:subset] ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:@"other"]) return 8;
            __block BOOL current = NO;
            review.sourceCurrent = ^BOOL{ return current; };
            NSInteger unchanged = board.changeCount;
            if ([review prepareCopy:review.rowsButton] ||
                [review publishTo:board expected:unchanged indexes:subset] ||
                board.changeCount != unchanged ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:@"other"]) return 22;
            current = YES;
            if (![review publishTo:board expected:unchanged indexes:subset]) return 9;
            NSString *text = [board stringForType:NSPasteboardTypeString];
            if (![[board stringForType:NSPasteboardTypeTabularText] isEqual:text]) return 13;
            if (![text isEqual:@"003\t-12.50\t\"x\"\"y\"\r\n\t'=B2\t<A&B>"]) return 10;
            NSString *html = [[NSString alloc] initWithData:[board dataForType:NSPasteboardTypeHTML]
                encoding:NSUTF8StringEncoding];
            if (![html containsString:@"<table>"] || ![html containsString:@"&lt;A&amp;B&gt;"] ||
                ![html containsString:@"x&quot;y"] || [html containsString:@"编号"] ||
                ![board.types containsObject:@"org.nspasteboard.AutoGeneratedType"] ||
                ![board.types containsObject:@"cc.alinko.eaclip.internal"]) return 11;
            if (![[review prepareCopy:review.rowsButton] isEqual:subset]) return 17;
            [review.grid editColumn:1 row:1 withEvent:nil select:YES];
            NSText *editor = [review.window fieldEditor:NO forObject:review.grid];
            if (!editor || review.grid.editedRow != 1) return 18;
            editor.string = @"007";
            if (![review.allButton.title isEqual:(zh ? @"复制整个表格" : @"Copy Table")]) return 20;
            zh = choose(true);
            if (![review.allButton.title isEqual:(zh ? @"复制整个表格" : @"Copy Table")] ||
                ![review.window.title isEqual:(zh ? @"识别表格" : @"Recognized Table")] ||
                ![review.format.selectedItem.title isEqual:(zh ? @"电子表格" : @"Spreadsheet")] ||
                review.grid.editedRow != 1 || ![editor.string isEqual:@"007"]) return 21;
            NSIndexSet *all = [review prepareCopy:review.allButton];
            if (all.count != 3 || review.grid.editedRow != -1 ||
                ![review.values[1][0] isEqualToString:@"007"]) return 19;
            if (![review publishTo:board expected:board.changeCount indexes:all] ||
                ![[board stringForType:NSPasteboardTypeString] hasPrefix:@"编号\t金额\t说明\r\n007\t"]) return 12;
            [review.format selectItemAtIndex:1];
            [review formatChanged:review.format];
            [review.grid editColumn:3 row:1 withEvent:nil select:YES];
            editor = [review.window fieldEditor:NO forObject:review.grid];
            if (!editor || review.grid.editedRow != 1) return 29;
            editor.string = @"A|B\\C";
            zh = choose(false);
            if (![review.format.selectedItem.title isEqual:@"Markdown"] ||
                ![review.rowsButton.title isEqual:(zh ? @"复制选中行" : @"Copy Selected Rows")] ||
                ![editor.string isEqual:@"A|B\\C"]) return 30;
            all = [review prepareCopy:review.allButton];
            unchanged = board.changeCount;
            if (all.count != 3 || review.grid.editedRow != -1 ||
                [review publishTo:board expected:old indexes:all] || board.changeCount != unchanged ||
                ![review publishTo:board expected:unchanged indexes:all]) return 31;
            NSString *header = @"| 编号 | 金额 | 说明 |\n| --- | --- | --- |";
            NSString *tail = @"\n|  | '=B2 | &lt;A&amp;B&gt; |";
            NSString *expected = [NSString stringWithFormat:@"%@\n| 007 | -12.50 | A\\|B\\\\C |%@",header,tail];
            if (![[board stringForType:NSPasteboardTypeString] isEqual:expected] ||
                [board.types containsObject:NSPasteboardTypeTabularText] ||
                [board.types containsObject:NSPasteboardTypeHTML] ||
                ![board.types containsObject:@"org.nspasteboard.AutoGeneratedType"] ||
                ![board.types containsObject:@"cc.alinko.eaclip.internal"]) return 32;
            NSMutableIndexSet *sparse = [NSMutableIndexSet indexSet];
            [sparse addIndex:0];
            [sparse addIndex:2];
            [review.grid selectRowIndexes:sparse byExtendingSelection:NO];
            NSIndexSet *picked = [review prepareCopy:review.rowsButton];
            unchanged = board.changeCount;
            current = NO;
            if (![picked isEqual:sparse] || [review prepareCopy:review.rowsButton] ||
                [review publishTo:board expected:unchanged indexes:picked] || board.changeCount != unchanged) return 33;
            current = YES;
            if (![review publishTo:board expected:unchanged indexes:picked] ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:[header stringByAppendingString:tail]]) return 34;
            [review.grid selectRowIndexes:[NSIndexSet indexSetWithIndex:1] byExtendingSelection:NO];
            [review tableView:review.grid setObjectValue:@" +SUM(4)" forTableColumn:name row:1];
            [review tableView:review.grid setObjectValue:@"@item" forTableColumn:review.grid.tableColumns[2] row:1];
            [review tableView:review.grid setObjectValue:@"x\"y" forTableColumn:review.grid.tableColumns[3] row:1];
            picked = [review prepareCopy:review.rowsButton];
            if (![review publishTo:board expected:board.changeCount indexes:picked] ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:@"| ' +SUM(4) | '@item | x\"y |\n| --- | --- | --- |"]) return 35;
            [review.format selectItemAtIndex:0];
            [review formatChanged:review.format];
            if (![review publishTo:board expected:board.changeCount indexes:picked] ||
                ![[board stringForType:NSPasteboardTypeTabularText] isEqual:@"' +SUM(4)\t'@item\t\"x\"\"y\""] ||
                ![board.types containsObject:NSPasteboardTypeHTML]) return 36;
            if (rustshot_macos_table_preview_active()) return 14;
            rsTableHistory = review;
            if (!rustshot_macos_table_preview_active() ||
                rustshot_macos_table_preview_json(json.bytes,json.length) != 2 ||
                review.window.visible || rsTableHistory != review) return 15;
            [review.window close];
            if (rustshot_macos_table_preview_active()) return 16;
            RSTablePinFixture *pin = [[RSTablePinFixture alloc] initWithContentRect:NSMakeRect(0,0,200,100)
                styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
            __block NSUInteger finished = 0;
            if (!rustshot_macos_pin_table_preview(pin,rows,^BOOL{ return current; },^{ ++finished; }) ||
                !pin.reply || !pin.review || pin.review.window.visible || rustshot_macos_table_preview_active()) return 23;
            RSTableReview *sheet = pin.review;
            NSIndexSet *selected = [sheet prepareCopy:sheet.allButton];
            NSInteger previous = board.changeCount;
            current = NO;
            if (selected.count != rows.count || [sheet prepareCopy:sheet.allButton] ||
                [sheet publishTo:board expected:previous indexes:selected] ||
                board.changeCount != previous) return 24;
            current = YES;
            if (![sheet publishTo:board expected:previous indexes:selected] ||
                ![[board stringForType:NSPasteboardTypeString] hasPrefix:@"编号\t金额\t说明\r\n003\t"]) return 25;
            pin.reply(NSModalResponseOK);
            if (pin.closeRequested || !pin.visible || finished != 1) return 26;
            pin.reply = nil;
            puts("Table preview edited cells and copied selected rows and the full table on a private pasteboard");
            puts("Table preview copied edited Markdown and selected rows on a private pasteboard");
            return 0;
        } @finally {
            [board releaseGlobally];
            choose(original);
        }
    }
}
#endif
