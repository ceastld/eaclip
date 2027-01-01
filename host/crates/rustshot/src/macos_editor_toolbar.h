#import "macos_language.h"

// Stable IDs are saved per user. AppKit tags, localized captions, grouping's
// preferred tools and the active editor selection are all session-local.
enum { RSEToolbarMore = 48000 };
enum { RSEBarDeleteVertex = 48100, RSEBarEditText, RSEBarClearMarks };
enum { RSEBarLineSolid = 48104, RSEBarLineDash };
enum { RSEBarFillChoice = 48160, RSEBarOutlineShape, RSEBarSolidShape, RSEBarCheck, RSEBarOpacity };
enum {
    RSEBarArrowPreset = 48170, RSEBarStraighten,
    RSEBarEndNone, RSEBarEndSingle, RSEBarEndBoth, RSEBarHeadOpen, RSEBarHeadSolid, RSEBarHeadDart,
    RSEBarSolidLine, RSEBarDashedLine
};
static BOOL rseArrowButton(NSInteger tag) {
    return tag >= RSEBarArrowPreset && tag <= RSEBarDashedLine;
}
enum { RSEBarMultiply = 48110, RSEBarAlpha, RSEBarBlend };
enum { RSEBarFreehand = 48120, RSEBarStraight, RSEBarStroke };
enum { RSEViewGuides = 48130, RSEViewHints, RSEViewHelp, RSEViewResetToolbar };
enum { RSEBarAngle = 48140, RSEBarAngleCaret, RSEBarAngleFirst = 48150 };
static BOOL rseChoiceOwner(NSInteger tag) {
    return tag == RSEArrowStyle || tag == RSEBarArrowPreset ||
        tag == RSEBarFillChoice || tag == RSEBarBlend || tag == RSEBarStroke;
}
static BOOL rseHighlighterCommand(NSInteger tag) {
    return (tag >= RSEBarMultiply && tag <= RSEBarBlend) ||
        (tag >= RSEBarFreehand && tag <= RSEBarStroke);
}
enum { RSEBarGrip = 48002, RSEBarSize, RSEBarStyle, RSEBarSwatch, RSEBarSeparator,
       RSEBarOpen, RSEBarFit, RSEBarActual, RSEBarZoomOut, RSEBarZoomIn, RSEBarScale,
       RSEBarReset, RSEBarDimensions, RSEBarChevron,
       RSEBarFamily, RSEBarBold, RSEBarItalic, RSEBarUnderline, RSEBarStrike, RSEBarTypography, RSEBarSmooth };
#ifdef RUSTSHOT_SMOKE
static NSDictionary *rseTestToolbarSettings;
static NSNumber *rseTestToolbarChinese;
static NSNumber *rseTestKeyHints;
#endif

static NSString *rseBarText(NSString *zh, NSString *en) {
#ifdef RUSTSHOT_SMOKE
    if (rseTestToolbarChinese) return rseTestToolbarChinese.boolValue ? zh : en;
#endif
    return rsUIIsChinese() ? zh : en;
}

#ifdef RUSTSHOT_SMOKE
static NSArray<NSNumber *> *rseLegacyTools(void) {
    // Explicit ungrouped profiles saved before the shared defaults.
    return @[@(RSEPen),@(RSEHighlight),@(RSEPixelEraser),@(RSEEraser),@(RSELine),
             @(RSEArrow),@(RSEBox),@(RSEOval),@(RSESpotlight),@(RSELens),@(RSEText),
             @(RSENumber),@(RSEMosaic),@(RSEMosaicBrush),@(RSEBlur),@(RSEBlurBrush),
             @(RSECover),@(RSELocalFill),@(RSEFillBrush),@(RSEPicker)];
}

#endif

static NSDictionary<NSNumber *,NSArray<NSString *> *> *rseDrawingTools(void) {
    static NSDictionary *tools;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        tools = @{
            @(RSEPen):@[@"pen", @"画笔", @"Pen"],
            @(RSEHighlight):@[@"highlighter", @"荧光笔", @"Highlighter"],
            @(RSEHighlightBox):@[@"highlight-box", @"矩形荧光", @"Rectangle highlighter", @"rectangle.inset.filled"],
            @(RSEPixelEraser):@[@"pixel-eraser", @"擦局部", @"Partial eraser", @"eraser"],
            @(RSEEraser):@[@"eraser", @"擦对象", @"Object eraser", @"eraser.fill"],
            @(RSELine):@[@"line", @"直线", @"Line"],
            @(RSEArrow):@[@"arrow", @"箭头", @"Arrow"],
            @(RSEPolyline):@[@"polyline", @"折线", @"Polyline", @"point.3.connected.trianglepath.dotted"],
            @(RSEBox):@[@"rectangle", @"矩形", @"Rectangle"],
            @(RSEOval):@[@"ellipse", @"椭圆", @"Ellipse"],
            @(RSETriangle):@[@"triangle", @"三角形", @"Triangle", @"triangle"],
            @(RSEDiamond):@[@"diamond", @"菱形", @"Diamond", @"diamond"],
            @(RSEStar):@[@"star", @"五角星", @"Star", @"star"],
            @(RSESpotlight):@[@"spotlight", @"聚光灯", @"Spotlight"],
            @(RSELens):@[@"lens", @"放大镜", @"Magnifier"],
            @(RSEText):@[@"text", @"文字", @"Text"],
            @(RSENumber):@[@"number", @"序号", @"Number"],
            @(RSEMosaic):@[@"mosaic", @"马赛克", @"Mosaic"],
            @(RSEMosaicBrush):@[@"mosaic-brush", @"打码笔", @"Mosaic brush", @"square.grid.2x2"],
            @(RSEBlur):@[@"blur", @"模糊", @"Blur", @"drop"],
            @(RSEBlurBrush):@[@"blur-brush", @"模糊笔", @"Blur brush", @"drop.fill"],
            @(RSECover):@[@"cover", @"实心遮盖", @"Solid cover"],
            @(RSELocalFill):@[@"local-fill", @"局部填充", @"Local fill"],
            @(RSEFillBrush):@[@"fill-brush", @"填充笔", @"Fill brush"],
            @(RSEPicker):@[@"picker", @"取色", @"Color picker"]
        };
    });
    return tools;
}

extern const char *rustshot_toolbar_default(size_t index);
extern bool rustshot_toolbar_grouped(void);
extern bool rustshot_toolbar_rgba(const uint8_t *name, size_t count, uint8_t *out, size_t size);
extern bool rustshot_arrow_preview(uint32_t,uint8_t *,size_t);
extern bool rustshot_text_glyph(size_t, bool, bool, uint8_t *, size_t);

static NSString *rseGlyphName(NSInteger tag, BOOL label) {
    uint8_t buf[32];
    BOOL chinese = label && rsUIIsChinese();
#ifdef RUSTSHOT_SMOKE
    if (rseTestToolbarChinese) chinese = rseTestToolbarChinese.boolValue;
#endif
    if (tag < RSEBarBold || tag > RSEBarStrike ||
        !rustshot_text_glyph(tag-RSEBarBold,label,chinese,buf,sizeof(buf))) return @"";
    return [NSString stringWithUTF8String:(const char *)buf];
}

// The factory order comes from the same Rust declaration as ToolbarConfig.
// Persisted Mac IDs and user-selected groups continue to take precedence.
static NSArray<NSNumber *> *rseDefaultTools(void) {
    static NSArray<NSNumber *> *order;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSDictionary *tools = rseDrawingTools();
        NSMutableArray *items = [NSMutableArray array];
        const char *key;
        for (NSUInteger i=0; (key = rustshot_toolbar_default(i)); ++i) {
            NSString *name = [NSString stringWithUTF8String:key];
            for (NSNumber *tag in tools) {
                if ([tools[tag][0] isEqual:name]) { [items addObject:tag]; break; }
            }
        }
        order = items.copy;
    });
    return order;
}

// Match GPUI's 20 point icon size at Retina scale. Cache only fixed bundled
// images and let AppKit tint their alpha masks for the current state.
static NSImage *rseSharedIcon(NSNumber *tag) {
    static NSDictionary<NSNumber *, NSString *> *aliases;
    static NSMutableDictionary<NSString *, NSImage *> *templates;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        aliases = @{
            @(RSESelect):@"crop", @(RSEEdit):@"edit", @(RSELasso):@"lasso",
            @(RSEPixelEraser):@"eraser", @(RSEEraser):@"object-eraser",
            @(RSEHighlightBox):@"highlighter-rect", @(RSENumber):@"serial",
            @(RSEPicker):@"eyedropper", @(RSEUndo):@"undo", @(RSERedo):@"redo",
            @(RSEScroll):@"long-capture", @(RSEMovie):@"video",
            @(RSEBarGrip):@"grip", @(RSEPolygon):@"polyline", @(RSEBarStyle):@"sliders",
            @(RSERecognize):@"ocr", @(RSECode):@"qr", @(RSETable):@"table",
            @(RSESmart):@"smart-mosaic", @(RSEPin):@"pin", @(RSESave):@"save",
            @(RSEWatermark):@"watermark", @(RSECopy):@"copy", @(RSECancel):@"close",
            @(RSEToolbarMore):@"more", @(RSEComplete):@"confirm",
            @(RSEObjects):@"layers", @(RSEBarOpen):@"folder", @(RSEBarFit):@"fit",
            @(RSEBarChevron):@"chevron-up", @(RSEApplyPin):@"confirm",
            @(RSEBarSmooth):@"smooth",
            @(RSEBarDeleteVertex):@"delete-vertex",
            @(RSEBarEditText):@"pen", @(RSEBarClearMarks):@"eraser",
            @(RSEViewGuides):@"guides", @(RSEViewHelp):@"keyboard",
            @(RSEBarMultiply):@"blend-multiply", @(RSEBarAlpha):@"blend-alpha",
            @(RSEBarFreehand):@"smooth", @(RSEBarStraight):@"line",
            @(RSEBarLineSolid):@"line-solid", @(RSEBarLineDash):@"line-dash",
            @(RSEBarEndNone):@"end-none", @(RSEBarEndSingle):@"end-single", @(RSEBarEndBoth):@"end-both",
            @(RSEBarHeadOpen):@"head-open", @(RSEBarHeadSolid):@"head-triangle", @(RSEBarHeadDart):@"head-dart",
            @(RSEBarStraighten):@"line", @(RSEBarSolidLine):@"line-solid", @(RSEBarDashedLine):@"line-dash",
            @(RSEBarOutlineShape):@"fill-stroke", @(RSEBarSolidShape):@"fill-solid",
            @(RSEBarCheck):@"check", @(RSEBarOpacity):@"opacity",
            @(RSEBarAngle):@"rotate-right", @(RSEBarAngleCaret):@"chevron",
            @(RSEBarAngleFirst+5):@"rotate-left", @(RSEBarAngleFirst+6):@"rotate-right",
            @(RSEBarTypography):@"text-style", @(RSEBarBold):rseGlyphName(RSEBarBold,NO),
            @(RSEBarItalic):rseGlyphName(RSEBarItalic,NO), @(RSEBarUnderline):rseGlyphName(RSEBarUnderline,NO),
            @(RSEBarStrike):rseGlyphName(RSEBarStrike,NO)
        };
        templates = [NSMutableDictionary dictionary];
    });
    NSString *name = aliases[tag] ?: rseDrawingTools()[tag][0];
    if (!name) return nil;
    if (templates[name]) return templates[name];
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
        pixelsWide:40 pixelsHigh:40 bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
        colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:160 bitsPerPixel:32];
    if (!rep || !rustshot_toolbar_rgba((const uint8_t *)name.UTF8String,
        [name lengthOfBytesUsingEncoding:NSUTF8StringEncoding], rep.bitmapData, rep.bytesPerPlane)) return nil;
    rep.size = NSMakeSize(20,20);
    NSImage *image = [[NSImage alloc] initWithSize:rep.size];
    [image addRepresentation:rep];
    image.template = YES;
    templates[name] = image;
    return image;
}

// The legacy Mac head retains its original outline. All six GPUI
// previews come from the same Rust path as the Windows menu.
static NSImage *rseArrowPreview(RSEArrowKind kind) {
    static NSImage *masks[RSEADart+1];
    if (kind < RSEAClassic || kind > RSEADart) return nil;
    if (masks[kind]) return masks[kind];
    NSSize size = NSMakeSize(30,16);
    NSImage *mask;
    if (kind == RSEAClassic) {
        mask = [NSImage imageWithSize:size flipped:NO drawingHandler:^BOOL(NSRect rect) {
            CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
            [NSColor.blackColor set];
            CGContextSetLineWidth(ctx,1.6);
            RSEArrowPaths paths = rseaPaths((RSEAxis){{3,8},{27,8},{0,0}},RSEAClassic,2);
            rseaDraw(ctx,paths,2,NO);
            rseaRelease(paths);
            return YES;
        }];
    } else {
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
            pixelsWide:60 pixelsHigh:32 bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
            colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:240 bitsPerPixel:32];
        if (!rep || !rustshot_arrow_preview((uint32_t)kind,rep.bitmapData,rep.bytesPerPlane)) return nil;
        rep.size = size;
        mask = [[NSImage alloc] initWithSize:size];
        [mask addRepresentation:rep];
    }
    mask.template = YES;
    masks[kind] = mask;
    return mask;
}

static NSString *rseToolLabel(NSNumber *tool) {
    NSArray *entry = rseDrawingTools()[tool];
    return rseBarText(entry[1],entry[2]);
}

static NSArray<NSArray<NSNumber *> *> *rseDrawingGroups(void) {
    static NSArray *groups;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        // Only persistent drawing modes can be cycled. Opening a sheet or
        // starting recognition must always be a separate explicit command.
        groups = @[
            @[@(RSEBox),@(RSEOval),@(RSETriangle),@(RSEDiamond),@(RSEStar)],
            @[@(RSEArrow),@(RSELine),@(RSEPolyline)],
            @[@(RSEPen),@(RSEHighlight),@(RSEHighlightBox),@(RSESpotlight)],
            @[@(RSEText),@(RSENumber)],
            @[@(RSEMosaic),@(RSEBlur),@(RSEMosaicBrush),@(RSEBlurBrush),@(RSECover),@(RSELocalFill),@(RSEFillBrush)],
            @[@(RSEPixelEraser),@(RSEEraser)],
            @[@(RSELens)], @[@(RSEPicker)]];
    });
    return groups;
}

static NSArray<NSNumber *> *rseToolFamily(NSNumber *tool) {
    for (NSArray *members in rseDrawingGroups()) if ([members containsObject:tool]) return members;
    return nil;
}

static NSString *rseFamilyLabel(NSNumber *first) {
    switch (first.integerValue) {
        case RSEBox: return rseBarText(@"形状",@"Shapes");
        case RSEArrow: return rseBarText(@"线条",@"Lines");
        case RSEPen: return rseBarText(@"标记",@"Markup");
        case RSEText: return rseBarText(@"文字与序号",@"Text and numbers");
        case RSEMosaic: return rseBarText(@"打码",@"Redaction");
        case RSEPixelEraser: return rseBarText(@"橡皮擦",@"Erasers");
        default: return rseToolLabel(first);
    }
}

@interface RSEToolLayout : NSObject
@property(copy) NSArray<NSNumber *> *order;
@property BOOL grouped;
@property(strong) NSMutableDictionary<NSNumber *,NSNumber *> *recent;
+ (BOOL)keyHints;
+ (void)setKeyHints:(BOOL)visible;
+ (instancetype)loadLayout;
+ (instancetype)fromProfile:(id)value;
- (NSDictionary *)profile;
- (void)save;
- (NSArray<NSNumber *> *)slots;
- (NSArray<NSNumber *> *)available;
- (NSArray<NSNumber *> *)members:(NSNumber *)slot;
- (NSNumber *)preferred:(NSNumber *)slot;
- (void)remember:(RSETool)tool;
- (void)toggle:(NSNumber *)slot;
- (BOOL)move:(NSNumber *)slot to:(NSUInteger)position;
@end

@implementation RSEToolLayout
+ (BOOL)keyHints {
#ifdef RUSTSHOT_SMOKE
    id value = rseTestKeyHints;
#else
    id value = [NSUserDefaults.standardUserDefaults objectForKey:@"cc.alinko.rustshot.editor.keyHints"];
#endif
    return ![value isKindOfClass:NSNumber.class] || [value boolValue];
}
+ (void)setKeyHints:(BOOL)visible {
#ifdef RUSTSHOT_SMOKE
    rseTestKeyHints = @(visible);
#else
    // Independent of the order/grouping draft, just like the GPUI F1 preference.
    [NSUserDefaults.standardUserDefaults setBool:visible forKey:@"cc.alinko.rustshot.editor.keyHints"];
#endif
}
+ (instancetype)loadLayout {
#ifdef RUSTSHOT_SMOKE
    return [self fromProfile:rseTestToolbarSettings];
#else
    return [self fromProfile:[NSUserDefaults.standardUserDefaults objectForKey:@"cc.alinko.rustshot.editor.toolbar.v1"]];
#endif
}
+ (instancetype)fromProfile:(id)value {
    RSEToolLayout *layout = [self new];
    layout.recent = [NSMutableDictionary dictionary];
    layout.order = rseDefaultTools();
    layout.grouped = rustshot_toolbar_grouped();
    if (![value isKindOfClass:NSDictionary.class] || ![value[@"tools"] isKindOfClass:NSArray.class] ||
        [value[@"tools"] count] > 128 || ![value[@"grouped"] isKindOfClass:NSNumber.class]) return layout;
    NSMutableDictionary *lookup = [NSMutableDictionary dictionary];
    for (NSNumber *tool in rseDrawingTools()) lookup[rseDrawingTools()[tool][0]] = tool;
    NSMutableArray *order = [NSMutableArray array];
    for (id key in value[@"tools"]) {
        if (![key isKindOfClass:NSString.class]) return layout;
        NSNumber *tool = lookup[key];
        if (tool && ![order containsObject:tool]) [order addObject:tool];
    }
    // [] means "hide all". A profile containing only unrecognized keys is
    // different: fall back without overwriting a newer app's preferences.
    if (order.count || ![value[@"tools"] count]) {
        layout.order = order;
        layout.grouped = [value[@"grouped"] boolValue];
    }
    return layout;
}
- (NSDictionary *)profile {
    NSMutableArray *keys = [NSMutableArray array];
    for (NSNumber *tool in self.order) [keys addObject:rseDrawingTools()[tool][0]];
    return @{@"tools":keys.copy, @"grouped":@(self.grouped)};
}
- (void)save {
#ifdef RUSTSHOT_SMOKE
    rseTestToolbarSettings = self.profile;
#else
    [NSUserDefaults.standardUserDefaults setObject:self.profile forKey:@"cc.alinko.rustshot.editor.toolbar.v1"];
#endif
}
- (NSArray<NSNumber *> *)slots {
    if (!self.grouped) return self.order;
    NSMutableArray *slots = [NSMutableArray array];
    for (NSNumber *tool in self.order) {
        NSNumber *slot = rseToolFamily(tool).firstObject;
        if (slot && ![slots containsObject:slot]) [slots addObject:slot];
    }
    return slots;
}
- (NSArray<NSNumber *> *)available {
    NSMutableArray *entries = self.slots.mutableCopy;
    for (NSArray *family in rseDrawingGroups())
        for (NSNumber *slot in (self.grouped ? @[family.firstObject] : family))
            if (![entries containsObject:slot]) [entries addObject:slot];
    return entries;
}
- (NSArray<NSNumber *> *)members:(NSNumber *)slot {
    return self.grouped ? rseToolFamily(slot) : @[slot];
}
- (void)remember:(RSETool)tool {
    NSArray *family = rseToolFamily(@(tool));
    if (family.count > 1) self.recent[family.firstObject] = @(tool);
}
- (NSNumber *)preferred:(NSNumber *)slot {
    return self.grouped ? (self.recent[slot] ?: slot) : slot;
}
- (void)toggle:(NSNumber *)slot {
    if (!rseDrawingTools()[slot]) return;
    NSMutableArray *order = self.order.mutableCopy;
    if ([self.slots containsObject:slot]) [order removeObjectsInArray:[self members:slot]];
    else [order addObject:slot];
    self.order = order;
}
- (BOOL)move:(NSNumber *)slot to:(NSUInteger)position {
    // Move all visible tools of a family as a unit. Ungrouping preserves
    // which members were individually visible and their relative order.
    if (!rseDrawingTools()[slot]) return NO;
    NSMutableArray *slots = self.slots.mutableCopy;
    NSUInteger index = [slots indexOfObject:slot];
    if (position > slots.count || index == position) return NO;
    NSMutableArray *tools = self.order.mutableCopy;
    if (index == NSNotFound) [tools addObject:slot];
    else [slots removeObjectAtIndex:index];
    [slots insertObject:slot atIndex:MIN(position,slots.count)];
    NSMutableArray *order = [NSMutableArray array];
    for (NSNumber *key in slots) {
        NSArray *members = [self members:key];
        for (NSNumber *tool in tools) if ([members containsObject:tool]) [order addObject:tool];
    }
    self.order = order;
    return YES;
}
@end

#import "macos_editor_strip.h"

@interface RSEToolButton : RSEBarButton
@property NSUInteger digit;
@property(copy) NSString *baseHint;
@property(copy) NSMenu *(^choices)(void);
@end
@implementation RSEToolButton
- (void)showChoices {
    NSMenu *menu = self.choices ? self.choices() : nil;
    [menu popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:self];
}
- (void)mouseDown:(NSEvent *)event {
    if (self.choices && (event.modifierFlags & NSEventModifierFlagControl)) {
        [self showChoices];
        return;
    }
    [super mouseDown:event];
}
- (void)rightMouseDown:(NSEvent *)event {
    if (self.choices) [self showChoices];
    else [super rightMouseDown:event];
}
@end

// The draft never changes the toolbar until Apply. Dragging uses only
// our own NSTableView's private drag pasteboard, never the system clipboard.
static NSString *const RSEToolRowType = @"cc.alinko.rustshot.editor.toolbar-row";
@interface RSELayoutForm : NSView <NSTableViewDataSource, NSTableViewDelegate>
@property(strong) RSEToolLayout *draft;
@property(strong) NSTableView *table;
@property(strong) NSButton *groupSwitch, *earlier, *later, *toggle;
@property(copy) NSArray<NSNumber *> *rows;
@property NSUInteger shown;
- (instancetype)initWithProfile:(NSDictionary *)profile height:(CGFloat)h;
@end

@implementation RSELayoutForm
- (NSButton *)button:(NSString *)title x:(CGFloat)x y:(CGFloat)y width:(CGFloat)width action:(SEL)action {
    NSButton *b = [NSButton buttonWithTitle:title target:self action:action];
    b.frame = NSMakeRect(x,y,width,30);
    [self addSubview:b];
    return b;
}
- (instancetype)initWithProfile:(NSDictionary *)profile height:(CGFloat)h {
    if (!(self = [super initWithFrame:NSMakeRect(0,0,414,h)])) return nil;
    self.draft = [RSEToolLayout fromProfile:profile];
    self.groupSwitch = [NSButton checkboxWithTitle:rseBarText(@"同类绘制工具分组",@"Group related drawing tools")
                              target:self action:@selector(changeGroups:)];
    self.groupSwitch.frame = NSMakeRect(16,h-36,385,22);
    [self addSubview:self.groupSwitch];
    NSTextField *hint = [NSTextField labelWithString:rseBarText(
        @"拖动排序，双击增删。数字 1–9 可选择或轮换工具。",
        @"Drag to reorder. Double-click to add or hide. Keys 1–9 cycle.")];
    hint.frame = NSMakeRect(17,h-58,380,18);
    hint.font = [NSFont systemFontOfSize:11];
    hint.textColor = NSColor.secondaryLabelColor;
    [self addSubview:hint];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(16,93,382,h-160)];
    scroll.borderType = NSBezelBorder;
    scroll.hasVerticalScroller = YES;
    self.table = [[NSTableView alloc] initWithFrame:scroll.contentView.bounds];
    self.table.headerView = nil;
    self.table.rowHeight = 25;
    self.table.usesAlternatingRowBackgroundColors = YES;
    self.table.allowsMultipleSelection = NO;
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"tool"];
    column.width = 354;
    column.resizingMask = NSTableColumnAutoresizingMask;
    [self.table addTableColumn:column];
    self.table.delegate = self;
    self.table.dataSource = self;
    self.table.target = self;
    self.table.doubleAction = @selector(toggleSlot:);
    [self.table registerForDraggedTypes:@[RSEToolRowType]];
    [self.table setDraggingSourceOperationMask:NSDragOperationMove forLocal:YES];
    [self.table setDraggingSourceOperationMask:NSDragOperationNone forLocal:NO];
    scroll.documentView = self.table;
    [self addSubview:scroll];
    self.earlier = [self button:rseBarText(@"上移",@"Move up") x:12 y:52 width:98 action:@selector(moveRow:)];
    self.later = [self button:rseBarText(@"下移",@"Move down") x:114 y:52 width:108 action:@selector(moveRow:)];
    self.toggle = [self button:@"" x:226 y:52 width:176 action:@selector(toggleSlot:)];
    [self button:rseBarText(@"恢复默认",@"Restore defaults") x:12 y:12 width:150 action:@selector(reset:)];
    NSButton *cancel = [self button:rseBarText(@"取消",@"Cancel") x:208 y:12 width:94 action:@selector(cancel:)];
    NSButton *save = [self button:rseBarText(@"应用",@"Apply") x:303 y:12 width:99 action:@selector(apply:)];
    cancel.keyEquivalent = @"\x1b";
    save.keyEquivalent = @"\r";
    [self reloadSelecting:nil];
    return self;
}
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return (NSInteger)self.rows.count; }
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    NSNumber *slot = self.rows[row];
    NSString *name = self.draft.grouped ? rseFamilyLabel(slot) : rseToolLabel(slot);
    BOOL visible = row < (NSInteger)self.shown;
    NSString *where = !visible ? rseBarText(@"更多",@"More")
        : row < 9 ? @(row+1).stringValue : @"•";
    NSTextField *label = [NSTextField labelWithString:[NSString stringWithFormat:@"  %@     %@",where,name]];
    label.textColor = visible ? NSColor.labelColor : NSColor.secondaryLabelColor;
    label.lineBreakMode = NSLineBreakByTruncatingTail;
    if (self.draft.grouped) {
        NSMutableArray *names = [NSMutableArray array];
        for (NSNumber *tool in [self.draft members:slot]) [names addObject:rseToolLabel(tool)];
        label.toolTip = [names componentsJoinedByString:@" · "];
    }
    return label;
}
- (void)tableViewSelectionDidChange:(NSNotification *)note {
    NSInteger row = self.table.selectedRow;
    BOOL valid = row >= 0 && row < (NSInteger)self.rows.count;
    BOOL visible = valid && row < (NSInteger)self.shown;
    self.earlier.enabled = visible && row > 0;
    self.later.enabled = visible && row+1 < (NSInteger)self.shown;
    self.toggle.enabled = valid;
    self.toggle.title = visible ? rseBarText(@"移到更多",@"Move to More") :
                                  rseBarText(@"添加到工具栏",@"Add to toolbar");
}
- (void)reloadSelecting:(NSNumber *)slot {
    self.groupSwitch.state = self.draft.grouped ? NSControlStateValueOn : NSControlStateValueOff;
    self.rows = self.draft.available;
    self.shown = self.draft.slots.count;
    [self.table reloadData];
    NSUInteger row = slot ? [self.rows indexOfObject:slot] : NSNotFound;
    if (row == NSNotFound) row = 0;
    [self.table selectRowIndexes:[NSIndexSet indexSetWithIndex:row] byExtendingSelection:NO];
    [self.table scrollRowToVisible:(NSInteger)row];
    [self tableViewSelectionDidChange:nil];
}
- (void)changeGroups:(id)sender {
    self.draft.grouped = self.groupSwitch.state == NSControlStateValueOn;
    [self reloadSelecting:nil];
}
- (void)reset:(id)sender {
    self.draft = [RSEToolLayout fromProfile:nil];
    [self reloadSelecting:nil];
}
- (void)toggleSlot:(id)sender {
    NSInteger row = sender == self.table ? self.table.clickedRow : self.table.selectedRow;
    if (row < 0 || row >= (NSInteger)self.rows.count) return;
    NSNumber *slot = self.rows[row];
    [self.draft toggle:slot];
    [self reloadSelecting:slot];
}
- (void)moveRow:(NSButton *)sender {
    NSInteger row = self.table.selectedRow;
    if (row < 0 || row >= (NSInteger)self.shown || !sender.enabled) return;
    NSNumber *slot = self.rows[row];
    if ([self.draft move:slot to:row+(sender == self.earlier ? -1 : 1)])
        [self reloadSelecting:slot];
}
- (id<NSPasteboardWriting>)tableView:(NSTableView *)table pasteboardWriterForRow:(NSInteger)row {
    if (row < 0 || row >= (NSInteger)self.rows.count) return nil;
    NSPasteboardItem *item = [NSPasteboardItem new];
    [item setString:self.rows[row].stringValue forType:RSEToolRowType];
    return item;
}
- (NSDragOperation)tableView:(NSTableView *)table validateDrop:(id<NSDraggingInfo>)info
                 proposedRow:(NSInteger)row proposedDropOperation:(NSTableViewDropOperation)op {
    if (info.draggingSource != table || row < 0 || row > (NSInteger)self.shown) return NSDragOperationNone;
    [table setDropRow:row dropOperation:NSTableViewDropAbove];
    return NSDragOperationMove;
}
- (BOOL)tableView:(NSTableView *)table acceptDrop:(id<NSDraggingInfo>)info row:(NSInteger)row
    dropOperation:(NSTableViewDropOperation)op {
    if (info.draggingSource != table || row < 0 || row > (NSInteger)self.shown) return NO;
    NSNumber *slot = @([info.draggingPasteboard stringForType:RSEToolRowType].integerValue);
    NSUInteger source = [self.rows indexOfObject:slot];
    if (source == NSNotFound) return NO;
    if (source < (NSUInteger)row) --row;
    if (![self.draft move:slot to:(NSUInteger)row]) return NO;
    [self reloadSelecting:slot];
    return YES;
}
- (void)apply:(id)sender { [self.window.sheetParent endSheet:self.window returnCode:NSModalResponseOK]; }
- (void)cancel:(id)sender { [self.window.sheetParent endSheet:self.window returnCode:NSModalResponseCancel]; }
- (void)cancelOperation:(id)sender { [self cancel:sender]; }
@end
