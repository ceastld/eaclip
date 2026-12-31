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
extern bool rustshot_macos_table_markdown(const uint8_t *, size_t, size_t, size_t,
                                          const uint8_t *, size_t, void *, RSTableSink);

static void rsTableReceiveMarkdown(void *ctx, const uint8_t *bytes, size_t count) {
    // GFM entities expand an input byte at most sixfold, plus cell delimiters.
    if (!ctx || !bytes || !count || count > 7 * RSTableBudget) return;
    @try {
        NSMutableData *output = (__bridge NSMutableData *)ctx;
        [output appendBytes:bytes length:count];
    } @catch (NSException *exception) {}
}

static BOOL rsTableText(NSString *s, BOOL multiline) {
    NSUInteger limit = multiline ? RSTableBudget : 4096;
    if (![s isKindOfClass:NSString.class] || s.length > limit ||
        [s lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > limit ||
        ![s canBeConvertedToEncoding:NSUTF8StringEncoding]) return NO;
    NSUInteger lines = 1;
    for (NSUInteger i=0; i<s.length; ++i) {
        unichar c = [s characterAtIndex:i];
        if (multiline && c == '\n') {
            if (++lines > 4096) return NO;
            continue;
        }
        if (c < 32 || (127 <= c && c <= 159) || c == 0x061c || c == 0x200e || c == 0x200f ||
            (0x2028 <= c && c <= 0x202e) || (0x2066 <= c && c <= 0x2069)) return NO;
    }
    return YES;
}

static BOOL rsTableFits(RSTableRows rows, NSUInteger bytes) {
    if (![rows isKindOfClass:NSArray.class] || !rows.count || rows.count > 256) return NO;
    NSUInteger columns = 0;
    for (NSArray *row in rows) {
        if (![row isKindOfClass:NSArray.class] || !row.count || row.count > 16 ||
            (columns && columns != row.count)) return NO;
        columns = row.count;
        for (NSString *cell in row) {
            if (!rsTableText(cell,NO)) return NO;
            bytes += [cell lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
            if (bytes > RSTableBudget) return NO;
        }
    }
    return YES;
}

static BOOL rsTableValid(RSTableRows rows) { return rsTableFits(rows,0); }

static BOOL rsTableMixedValid(NSString *before, RSTableRows rows, NSString *after) {
    if (!rsTableText(before,YES) || !rsTableText(after,YES)) return NO;
    return rsTableFits(rows,[before lengthOfBytesUsingEncoding:NSUTF8StringEncoding] +
                            [after lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
}

static BOOL rsTableDocumentValid(NSArray *result) {
    if (![result isKindOfClass:NSArray.class]) return NO;
    if (![result.firstObject isKindOfClass:NSString.class]) return rsTableValid(result);
    return result.count == 3 && rsTableMixedValid(result[0],result[1],result[2]);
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

static NSPasteboardItem *rsTableFormat(RSTableRows rows, NSIndexSet *indexes, BOOL markdown, NSData *prose) {
    if (!indexes.count || indexes.lastIndex >= rows.count || !rsTableValid(rows)) return nil;
    if (prose && (!markdown || !prose.length || indexes.count != rows.count)) return nil;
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
                                          prose.bytes,prose.length,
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

static BOOL rsTableWrite(NSPasteboard *board, NSInteger expected, NSPasteboardItem *item,
                         BOOL (^current)(void)) {
    if (!board || expected < 0 || !item || (current && !current()) || board.changeCount != expected)
        return NO;
    NSInteger cleared = [board clearContents];
    return cleared >= 0 && cleared != expected && board.changeCount == cleared && [board writeObjects:@[item]];
}

// Only a complete plain grid can bypass review. Blank slots may represent a
// merged header or a missed observation. Never omit prose or silently change
// a formula-like cell while running the direct action.
bool rustshot_direct_table_copy(NSPasteboard *board, NSInteger expected, NSArray *document,
                                BOOL (^current)(void)) {
    if (!NSThread.isMainThread || !board || expected < 0 || !current) return false;
    @try {
        if (!current() || !rsTableValid(document) || document.count < 2 ||
            [document.firstObject count] < 2) return false;
        for (NSArray *row in document) {
            for (NSString *cell in row) {
                if (![cell stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length ||
                    rsTableLiteral(cell)) return false;
            }
        }
        NSIndexSet *all = [NSIndexSet indexSetWithIndexesInRange:NSMakeRange(0,document.count)];
        return rsTableWrite(board,expected,rsTableFormat(document,all,NO,nil),current);
    } @catch (NSException *error) { return false; }
}

@class RSTableReview;
static RSTableReview *rsTableHistory;

bool rustshot_macos_table_preview_active(void) {
    return NSThread.isMainThread && rsTableHistory != nil;
}
@interface RSTableReview : NSWindowController <NSTableViewDataSource,NSTableViewDelegate,NSWindowDelegate,NSTextViewDelegate>
@property(strong) NSMutableArray<NSMutableArray<NSString *> *> *values;
@property(strong) NSTableView *grid;
@property(strong) NSButton *allButton;
@property(strong) NSButton *rowsButton;
@property(strong) NSButton *cancelButton;
@property(strong) NSPopUpButton *format;
@property(strong) NSTextView *before, *after;
@property(strong) NSTextField *beforeLabel, *afterLabel;
@property(readonly) BOOL mixed;
@property(strong) NSTextField *instructions;
@property(strong) NSTextField *message;
@property BOOL lastCopyFailed;
@property BOOL directReview;
@property BOOL changedBoard;
@property(copy) BOOL (^sourceCurrent)(void);
- (instancetype)initWithRows:(NSArray *)document;
- (NSIndexSet *)prepareCopy:(id)sender;
- (BOOL)publishTo:(NSPasteboard *)board expected:(NSInteger)expected indexes:(NSIndexSet *)indexes from:(id)sender;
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

// Text from the capture stays in plain, local editors. Disable automatic
// links, correction and substitutions that could change the OCR transcript.
static NSTextView *rsTableBody(NSView *content, NSString *text, BOOL above, NSTextField *caption) {
    CGFloat y = above ? NSHeight(content.bounds)-120 : 90;
    NSUInteger margin = above ? NSViewMinYMargin : NSViewMaxYMargin;
    caption.frame = NSMakeRect(18,y+46,90,20);
    caption.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
    caption.autoresizingMask = margin|NSViewMaxXMargin;
    [content addSubview:caption];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(110,y,654,72)];
    scroll.autoresizingMask = margin|NSViewWidthSizable;
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    NSTextView *editor = [[NSTextView alloc] initWithFrame:scroll.contentView.bounds];
    editor.richText = editor.importsGraphics = NO;
    editor.automaticLinkDetectionEnabled = editor.automaticDataDetectionEnabled = NO;
    editor.automaticQuoteSubstitutionEnabled = editor.automaticDashSubstitutionEnabled = NO;
    editor.automaticTextReplacementEnabled = editor.automaticSpellingCorrectionEnabled = NO;
    editor.continuousSpellCheckingEnabled = editor.grammarCheckingEnabled = NO;
    editor.verticallyResizable = YES;
    editor.horizontallyResizable = NO;
    editor.maxSize = NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    editor.textContainer.containerSize = NSMakeSize(NSWidth(editor.bounds),CGFLOAT_MAX);
    editor.textContainer.widthTracksTextView = YES;
    editor.autoresizingMask = NSViewWidthSizable;
    editor.layoutManager.allowsNonContiguousLayout = YES;
    editor.font = [NSFont systemFontOfSize:13];
    editor.textContainerInset = NSMakeSize(2,4);
    editor.string = text;
    scroll.documentView = editor;
    [content addSubview:scroll];
    return editor;
}

@implementation RSTableReview
- (instancetype)initWithRows:(NSArray *)document {
    if (!rsTableDocumentValid(document)) return nil;
    BOOL mixed = [document.firstObject isKindOfClass:NSString.class];
    RSTableRows rows = mixed ? document[1] : document;
    CGFloat height = mixed ? 566 : 450;
    NSPanel *panel = [[RSTablePanel alloc] initWithContentRect:NSMakeRect(0,0,780,height)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable
        backing:NSBackingStoreBuffered defer:NO];
    self = [super initWithWindow:panel];
    if (!self) return nil;
    panel.releasedWhenClosed = NO;
    panel.hidesOnDeactivate = NO;
    panel.delegate = self;
    panel.contentMinSize = mixed ? NSMakeSize(654,438) : NSMakeSize(590,288);
    panel.restorable = NO;
    self.values = [NSMutableArray arrayWithCapacity:rows.count];
    for (NSArray *row in rows) [self.values addObject:[row mutableCopy]];

    NSView *content = panel.contentView;
    NSTextField *title = [NSTextField labelWithString:@""];
    self.instructions = title;
    title.font = [NSFont systemFontOfSize:13 weight:NSFontWeightMedium];
    title.frame = NSMakeRect(18,height-40,744,22);
    title.autoresizingMask = NSViewWidthSizable|NSViewMinYMargin;
    [content addSubview:title];

    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(16,90,748,height-138)];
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

    if (mixed) {
        self.beforeLabel = [NSTextField labelWithString:@""];
        self.afterLabel = [NSTextField labelWithString:@""];
        self.before = rsTableBody(content,document[0],YES,self.beforeLabel);
        self.after = rsTableBody(content,document[2],NO,self.afterLabel);
        self.before.delegate = self.after.delegate = self;
    }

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
    self.format = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(116,16,mixed ? 188 : 132,28) pullsDown:NO];
    [self.format addItemsWithTitles:@[@"TSV", @"Markdown"]];
    if (mixed) [self.format addItemWithTitle:@"Mixed Markdown"];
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
- (BOOL)mixed {
    return self.before && self.after && self.format.indexOfSelectedItem == 2;
}
- (void)updateMode {
    BOOL mixed = self.mixed;
    self.allButton.title = mixed ? rsTableLabel(@"复制全文",@"Copy All") :
                                  rsTableLabel(@"复制整个表格",@"Copy Table");
    self.rowsButton.toolTip = mixed ? rsTableLabel(@"只复制选中的表格行，不含上方或下方正文。",
        @"Copy only selected table rows, without the surrounding text.") : nil;
    if (!self.before) return;
    self.beforeLabel.hidden = self.afterLabel.hidden = !mixed;
    self.before.enclosingScrollView.hidden = self.after.enclosingScrollView.hidden = !mixed;
    NSRect bounds = self.window.contentView.bounds;
    CGFloat inset = mixed ? 80 : 0;
    NSRect frame = NSMakeRect(16,90+inset,NSWidth(bounds)-32,NSHeight(bounds)-138-2*inset);
    if (!NSEqualRects(self.grid.enclosingScrollView.frame,frame)) self.grid.enclosingScrollView.frame = frame;
    self.instructions.stringValue = mixed ?
        rsTableLabel(@"可编辑表格上下的正文。双击单元格校对。复制选中行不包含正文。",
            @"Edit the text or double-click cells. Copy Selected Rows omits the surrounding text.") :
        rsTableLabel(@"检测到表格外的正文。选择“混排 Markdown”一起校对和复制。",
            @"Text was found outside the table. Choose Mixed Markdown to review and copy it too.");
}
- (void)languageChanged:(NSNotification *)note {
    self.window.title = self.changedBoard ? rsTableLabel(@"剪贴板已变化或不可用 · 请核对后复制",
        @"Clipboard Changed or Unavailable · Review Before Copying") :
        self.directReview ? rsTableLabel(@"未自动复制 · 请核对表格",@"Review Table Before Copying") :
        rsTableLabel(@"识别表格",@"Recognized Table");
    self.instructions.stringValue = [NSString stringWithFormat:
        rsTableLabel(@"%lu 行 × %lu 列    双击单元格修改，按住 ⌘ 可选多行。",
                     @"%lu rows × %lu columns    Double-click to edit. ⌘-click to select more rows."),
        (unsigned long)self.values.count,(unsigned long)self.values.firstObject.count];
    self.cancelButton.title = rsTableLabel(@"取消",@"Cancel");
    [self.format itemAtIndex:0].title = rsTableLabel(@"电子表格",@"Spreadsheet");
    if (self.before) {
        [self.format itemAtIndex:2].title = rsTableLabel(@"混排 Markdown",@"Mixed Markdown");
        self.before.accessibilityLabel = self.beforeLabel.stringValue = rsTableLabel(@"表格上方",@"Before table");
        self.after.accessibilityLabel = self.afterLabel.stringValue = rsTableLabel(@"表格下方",@"After table");
    }
    self.format.accessibilityLabel = rsTableLabel(@"复制格式",@"Copy format");
    self.format.toolTip = rsTableLabel(@"电子表格使用 TSV 和 HTML。Markdown 以复制范围的第一行为表头。",
        @"Spreadsheet copies TSV and HTML. Markdown uses the first copied row as the header.");
    self.rowsButton.title = rsTableLabel(@"复制选中行",@"Copy Selected Rows");
    [self updateMode];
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
- (BOOL)textView:(NSTextView *)view shouldChangeTextInRange:(NSRange)range replacementString:(NSString *)replacement {
    if ((view != self.before && view != self.after) || !self.mixed ||
        (self.sourceCurrent && !self.sourceCurrent())) return NO;
    if (!replacement) return YES;
    NSUInteger length = view.string.length;
    if (range.location > length || range.length > length-range.location ||
        replacement.length > RSTableBudget || length-range.length > RSTableBudget-replacement.length ||
        (replacement.length >= 4096 && !rsTableText(replacement,YES))) return NO;
    return YES;
}
- (void)textDidChange:(NSNotification *)note {
    if (note.object == self.before || note.object == self.after) [self updateStatus];
}
- (void)formatChanged:(id)sender {
    id responder = self.window.firstResponder;
    if (self.before && !self.mixed && (responder == self.before || responder == self.after) &&
        ([(NSTextView *)responder hasMarkedText] || ![self.window makeFirstResponder:self.grid]))
        [self.format selectItemAtIndex:2];
    [self updateMode];
    [self updateStatus];
}
- (void)updateStatus {
    self.lastCopyFailed = NO;
    BOOL valid = rsTableValid(self.values);
    self.allButton.enabled = valid && (!self.mixed ||
        rsTableMixedValid(self.before.string,self.values,self.after.string));
    self.rowsButton.enabled = valid && self.grid.numberOfSelectedRows > 0;
    self.message.textColor = self.allButton.enabled ? NSColor.secondaryLabelColor : NSColor.systemRedColor;
    if (!valid) {
        self.message.stringValue = rsTableLabel(@"单元格不能含换行、制表符或控制字符。单格最多 4 KiB，整表最多 1 MiB。",
            @"No line breaks, tabs or control characters. Limit 4 KiB per cell and 1 MiB per table.");
        return;
    }
    if (!self.allButton.enabled) {
        self.message.stringValue = rsTableLabel(@"正文不能含制表符或控制字符。每段最多 4096 行，全文含表格最多 1 MiB。",
            @"No tabs or control characters. Limit 4096 lines per block and 1 MiB including the table.");
        return;
    }
    for (NSArray *row in self.values) {
        for (NSString *value in row) {
            if (rsTableLiteral(value)) {
                self.message.stringValue = self.format.indexOfSelectedItem > 0 ?
                    rsTableLabel(@"Markdown 以复制范围的第一行为表头，疑似公式会加上单引号。",
                        @"First copied row is the Markdown header. Formula-like cells get an apostrophe.") :
                    rsTableLabel(@"疑似公式的值复制时会加上单引号，按文字处理。",
                        @"Formula-like values will be prefixed with an apostrophe to paste as text.");
                return;
            }
        }
    }
    self.message.stringValue = self.format.indexOfSelectedItem > 0 ?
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
    if (sender == self.rowsButton ? !self.rowsButton.enabled : !self.allButton.enabled) return nil;
    return sender == self.rowsButton ? self.grid.selectedRowIndexes :
        [NSIndexSet indexSetWithIndexesInRange:NSMakeRange(0,self.values.count)];
}
- (BOOL)publishTo:(NSPasteboard *)board expected:(NSInteger)expected indexes:(NSIndexSet *)indexes from:(id)sender {
    if (!board || expected < 0 || self.format.indexOfSelectedItem < 0 ||
        (sender != self.allButton && sender != self.rowsButton)) return NO;
    // Selecting every row still means "only the selected rows". Only the
    // explicit full-document action may send any surrounding text to Rust.
    NSData *prose = nil;
    if (self.mixed && sender == self.allButton) {
        if (indexes.count != self.values.count ||
            !rsTableMixedValid(self.before.string,self.values,self.after.string)) return NO;
        prose = [NSJSONSerialization dataWithJSONObject:@[self.before.string,self.after.string] options:0 error:NULL];
        if (!prose.length) return NO;
    }
    NSPasteboardItem *item = rsTableFormat(self.values,indexes,self.format.indexOfSelectedItem > 0,prose);
    return rsTableWrite(board,expected,item,self.sourceCurrent);
}
- (void)copyTable:(id)sender {
    NSIndexSet *indexes = [self prepareCopy:sender];
    if (!indexes.count) return;
    @try {
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        if ([self publishTo:board expected:board.changeCount indexes:indexes from:sender]) {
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

static bool rsTablePreview(NSWindow *owner, NSArray *rows, BOOL (^sourceCurrent)(void),
                           void (^pinFinished)(void), void (^directCopied)(void), BOOL changedBoard) {
    if (!NSThread.isMainThread || !NSApp || !rsTableDocumentValid(rows)) return false;
    if (owner && (owner.attachedSheet || !owner.isVisible)) return false;
    if (!owner && rsTableHistory) return false;
    @try {
        RSTableReview *review = [[RSTableReview alloc] initWithRows:rows];
        if (!review) return false;
        if (owner) {
            if (directCopied) {
                review.directReview = YES;
                review.changedBoard = changedBoard;
                [review languageChanged:nil];
            }
            review.sourceCurrent = sourceCurrent;
            if (sourceCurrent && !sourceCurrent()) return false;
            __weak NSWindow *parent = owner;
            [owner beginSheet:review.window completionHandler:^(NSModalResponse result) {
                [review.window orderOut:nil];
                if (pinFinished) pinFinished();
                else if (directCopied) { if (result == NSModalResponseOK) directCopied(); }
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

bool rustshot_macos_table_preview(NSWindow *owner, NSArray *rows) {
    return rsTablePreview(owner,rows,nil,nil,nil,NO);
}

bool rustshot_direct_table_review(NSWindow *owner, NSArray *document, BOOL changedBoard,
                                  BOOL (^current)(void), void (^copied)(void)) {
    return owner && current && copied && rsTablePreview(owner,document,current,nil,copied,changedBoard);
}

// A pin is a persistent reference. Only dismiss the review, even after Copy.
bool rustshot_macos_pin_table_preview(NSWindow *owner, NSArray *rows,
                                     BOOL (^sourceCurrent)(void), void (^finished)(void)) {
    return owner && sourceCurrent && finished && rsTablePreview(owner,rows,sourceCurrent,finished,nil,NO);
}

static NSArray *rsTableRead(const uint8_t *bytes, size_t count) {
    if (!bytes || !count || count > 3*RSTableBudget) return nil;
    id result = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:bytes length:count]
        options:0 error:NULL];
    return rsTableDocumentValid(result) ? result : nil;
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

static int rsTableMixedSmoke(NSPasteboard *board, RSUITestSwitch choose) {
    RSTableRows rows = @[@[@"姓名",@"金额"],@[@"甲",@"=9"]];
    NSArray *document = @[@"原上文",rows,@"原下文"];
    NSData *data = [NSJSONSerialization dataWithJSONObject:document options:0 error:NULL];
    NSArray *value = rsTableRead(data.bytes,data.length);
    if (![value isEqual:document] ||
        rsTableDocumentValid(@[@"上文",rows]) || rsTableDocumentValid(@[@"a\tb",rows,@""]) ||
        rsTableDocumentValid(@[@"",rows,NSNull.null]) || rsTableDocumentValid(@[@"",rows,@"a\u202eb"]) ||
        rsTableDocumentValid(@[@"",@[@[@"a"],@[@"b",@"c"]],@""])) return 40;
    RSTableReview *review = [[RSTableReview alloc] initWithRows:value];
    if (!review || review.window.visible || review.format.numberOfItems != 3 ||
        review.format.indexOfSelectedItem != 0 || !review.before.enclosingScrollView.hidden ||
        !review.after.enclosingScrollView.hidden || ![review.before.string isEqual:@"原上文"] ||
        ![review.after.string isEqual:@"原下文"]) return 41;
    __block BOOL current = YES;
    review.sourceCurrent = ^BOOL{ return current; };
    [review.format selectItemAtIndex:2];
    [review formatChanged:review.format];
    NSRect cells = review.grid.enclosingScrollView.frame;
    if (!review.mixed || review.before.richText || review.after.importsGraphics ||
        review.before.automaticLinkDetectionEnabled || review.after.automaticDataDetectionEnabled ||
        review.before.enclosingScrollView.hidden || review.after.enclosingScrollView.hidden ||
        NSMaxY(cells) > NSMinY(review.before.enclosingScrollView.frame) ||
        NSMinY(cells) < NSMaxY(review.after.enclosingScrollView.frame)) return 42;
    if (![review.window makeFirstResponder:review.before]) return 43;
    [review.before insertText:@"说明\n\n![图](x)" replacementRange:NSMakeRange(0,review.before.string.length)];
    review.after.string = @"A & B";
    [review tableView:review.grid setObjectValue:@"甲|乙" forTableColumn:review.grid.tableColumns[1] row:1];
    BOOL zh = choose(true);
    if (![review.allButton.title isEqual:(zh ? @"复制全文" : @"Copy All")] ||
        ![review.format.selectedItem.title isEqual:(zh ? @"混排 Markdown" : @"Mixed Markdown")] ||
        ![review.before.string isEqual:@"说明\n\n![图](x)"] || ![review.after.string isEqual:@"A & B"]) return 44;
    NSIndexSet *all = [review prepareCopy:review.allButton];
    NSInteger expected = board.changeCount;
    NSString *grid = @"| 姓名 | 金额 |\n| --- | --- |\n| 甲\\|乙 | '=9 |";
    NSString *full = [NSString stringWithFormat:@"说明\n\n!&#91;图&#93;(x)\n\n%@\n\nA &amp; B",grid];
    if (all.count != 2 || ![review publishTo:board expected:expected indexes:all from:review.allButton] ||
        ![[board stringForType:NSPasteboardTypeString] isEqual:full] ||
        [board.types containsObject:NSPasteboardTypeTabularText] || [board.types containsObject:NSPasteboardTypeHTML] ||
        ![board.types containsObject:@"org.nspasteboard.AutoGeneratedType"] ||
        ![board.types containsObject:@"cc.alinko.eaclip.internal"]) return 45;
    NSInteger unchanged = board.changeCount;
    if ([review publishTo:board expected:expected indexes:all from:review.allButton]) return 46;
    current = NO;
    if ([review prepareCopy:review.allButton] ||
        [review publishTo:board expected:unchanged indexes:all from:review.allButton] ||
        board.changeCount != unchanged || ![[board stringForType:NSPasteboardTypeString] isEqual:full]) return 47;
    current = YES;
    [review.grid selectRowIndexes:all byExtendingSelection:NO];
    NSIndexSet *selected = [review prepareCopy:review.rowsButton];
    if (![selected isEqual:all] || ![review publishTo:board expected:unchanged indexes:selected from:review.rowsButton] ||
        ![[board stringForType:NSPasteboardTypeString] isEqual:grid]) return 48;
    [review.grid selectRowIndexes:[NSIndexSet indexSetWithIndex:1] byExtendingSelection:NO];
    selected = [review prepareCopy:review.rowsButton];
    if (selected.count != 1 || [review publishTo:board expected:board.changeCount indexes:selected from:review.allButton] ||
        ![review publishTo:board expected:board.changeCount indexes:selected from:review.rowsButton] ||
        ![[board stringForType:NSPasteboardTypeString] isEqual:@"| 甲\\|乙 | '=9 |\n| --- | --- |"]) return 49;
    [review.format selectItemAtIndex:1];
    [review formatChanged:review.format];
    if (!review.before.enclosingScrollView.hidden ||
        ![review publishTo:board expected:board.changeCount indexes:all from:review.allButton] ||
        ![[board stringForType:NSPasteboardTypeString] isEqual:grid]) return 50;
    [review.format selectItemAtIndex:0];
    [review formatChanged:review.format];
    if (![review publishTo:board expected:board.changeCount indexes:all from:review.allButton] ||
        ![[board stringForType:NSPasteboardTypeTabularText] isEqual:@"姓名\t金额\r\n甲|乙\t'=9"] ||
        ![board.types containsObject:NSPasteboardTypeHTML]) return 51;
    [review.format selectItemAtIndex:2];
    [review formatChanged:review.format];
    if (![review.before.string isEqual:@"说明\n\n![图](x)"] || ![review.after.string isEqual:@"A & B"]) return 52;
    unchanged = board.changeCount;
    review.after.string = @"no\ttabs";
    if ([review prepareCopy:review.allButton] || review.allButton.enabled ||
        [review publishTo:board expected:unchanged indexes:all from:review.allButton] ||
        board.changeCount != unchanged) return 53;
    [review.window close];
    return 0;
}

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
            if ([review publishTo:board expected:old indexes:subset from:review.rowsButton] ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:@"other"]) return 8;
            __block BOOL current = NO;
            review.sourceCurrent = ^BOOL{ return current; };
            NSInteger unchanged = board.changeCount;
            if ([review prepareCopy:review.rowsButton] ||
                [review publishTo:board expected:unchanged indexes:subset from:review.rowsButton] ||
                board.changeCount != unchanged ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:@"other"]) return 22;
            current = YES;
            if (![review publishTo:board expected:unchanged indexes:subset from:review.rowsButton]) return 9;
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
            if (![review publishTo:board expected:board.changeCount indexes:all from:review.allButton] ||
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
                [review publishTo:board expected:old indexes:all from:review.allButton] || board.changeCount != unchanged ||
                ![review publishTo:board expected:unchanged indexes:all from:review.allButton]) return 31;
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
                [review publishTo:board expected:unchanged indexes:picked from:review.rowsButton] || board.changeCount != unchanged) return 33;
            current = YES;
            if (![review publishTo:board expected:unchanged indexes:picked from:review.rowsButton] ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:[header stringByAppendingString:tail]]) return 34;
            [review.grid selectRowIndexes:[NSIndexSet indexSetWithIndex:1] byExtendingSelection:NO];
            [review tableView:review.grid setObjectValue:@" +SUM(4)" forTableColumn:name row:1];
            [review tableView:review.grid setObjectValue:@"@item" forTableColumn:review.grid.tableColumns[2] row:1];
            [review tableView:review.grid setObjectValue:@"x\"y" forTableColumn:review.grid.tableColumns[3] row:1];
            picked = [review prepareCopy:review.rowsButton];
            if (![review publishTo:board expected:board.changeCount indexes:picked from:review.rowsButton] ||
                ![[board stringForType:NSPasteboardTypeString] isEqual:@"| ' +SUM(4) | '@item | x\"y |\n| --- | --- | --- |"]) return 35;
            [review.format selectItemAtIndex:0];
            [review formatChanged:review.format];
            if (![review publishTo:board expected:board.changeCount indexes:picked from:review.rowsButton] ||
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
                [sheet publishTo:board expected:previous indexes:selected from:sheet.allButton] ||
                board.changeCount != previous) return 24;
            current = YES;
            if (![sheet publishTo:board expected:previous indexes:selected from:sheet.allButton] ||
                ![[board stringForType:NSPasteboardTypeString] hasPrefix:@"编号\t金额\t说明\r\n003\t"]) return 25;
            pin.reply(NSModalResponseOK);
            if (pin.closeRequested || !pin.visible || finished != 1) return 26;
            pin.reply = nil;
            // A stale direct action retains the result for an explicit review.
            // Cancelling that review must neither close the owner nor publish.
            __block NSUInteger copied = 0;
            unchanged = board.changeCount;
            if (!rustshot_direct_table_review(pin,rows,YES,^BOOL{ return current; },^{ ++copied; }) ||
                !pin.review.changedBoard || !pin.review.directReview || !pin.reply ||
                ![pin.review.values isEqual:rows] || pin.review.window.visible) return 54;
            pin.reply(NSModalResponseCancel);
            pin.reply = nil;
            if (copied || pin.closeRequested || board.changeCount != unchanged) return 55;
            if (!rustshot_direct_table_review(pin,rows,NO,^BOOL{ return current; },^{ ++copied; }) ||
                pin.review.changedBoard || !pin.reply) return 56;
            selected = [pin.review prepareCopy:pin.review.allButton];
            if (![pin.review publishTo:board expected:unchanged indexes:selected from:pin.review.allButton] ||
                ![[board stringForType:NSPasteboardTypeString] containsString:@"'=B2"]) return 57;
            pin.reply(NSModalResponseOK);
            pin.reply = nil;
            if (copied != 1 || pin.closeRequested) return 58;
            int mixed = rsTableMixedSmoke(board,choose);
            if (mixed) return mixed;
            puts("Table preview edited cells and copied selected rows and the full table on a private pasteboard");
            puts("Table preview copied edited Markdown and selected rows on a private pasteboard");
            puts("Mixed OCR Markdown kept edited paragraphs around the table and excluded them from selected rows.");
            return 0;
        } @finally {
            [board releaseGlobally];
            choose(original);
        }
    }
}
#endif
