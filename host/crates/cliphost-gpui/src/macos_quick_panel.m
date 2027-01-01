// View only. The caller owns input registration, deadlines and all effects.
#import "macos_quick_panel.h"
#import <AppKit/AppKit.h>
#import "macos_swatch.h"
#import <ImageIO/ImageIO.h>
#include <math.h>
#include <string.h>

static const CGFloat rowHeight = 40, rowsTop = 50;
static const NSInteger revealHit = -6, fileHit = -5, linkHit = -4, pinHit = -3, closeHit = -2, noHit = -1;
typedef NS_ENUM(NSInteger, ECWheelTarget) {
    ECWheelIdle, ECWheelList, ECWheelPreview, ECWheelCancelled,
};

@interface ECQuickPanel : NSPanel
@end

@implementation ECQuickPanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface ECQuickSurface : NSView
@property(nonatomic) uint64_t session;
@property(nonatomic) ECQuickPanelEvent callback;
@property(nonatomic, copy) NSArray<NSDictionary *> *items;
@property(nonatomic, copy) NSArray<NSNumber *> *actionKeys;
@property(nonatomic) uint64_t rowRevision;
@property(nonatomic, strong) NSMutableDictionary<NSNumber *, NSImage *> *rowImages;
@property(nonatomic) BOOL english, paste, canArm, canDelete, closeHovered;
@property(nonatomic) NSUInteger queueNext;
@property(nonatomic) BOOL pinHovered, allowPin;
@property(nonatomic) BOOL linkPainted, imagePainted, staleAction;
@property(nonatomic) BOOL filePainted, fileExpanded, revealPainted, revealHovered;
@property(nonatomic) NSUInteger actionSlot;
@property(nonatomic) NSInteger selected, first, visibleRows, pressed;
@property(nonatomic) NSPoint hoverAnchor;
@property(nonatomic) CGFloat scrollRemainder;
@property(nonatomic) ECWheelTarget wheelTarget;
@property(nonatomic) BOOL previewMomentum;
@property(nonatomic) CGFloat previewOffset, previewMaximum;
@property(nonatomic, strong) NSTextStorage *previewStorage;
@property(nonatomic, copy) NSString *pageText;
@property(nonatomic) NSUInteger page, pages, requestedPage;
@property(nonatomic) BOOL loadingPage, pagerPainted;
@property(nonatomic) ECQuickPageRequest requestPage;
@property(nonatomic, strong) NSTrackingArea *tracking;
@property(nonatomic) uint64_t imageRevision;
@property(nonatomic, strong) NSData *pendingImage;
@property(nonatomic, strong) NSImage *preview;
@property(nonatomic) BOOL animatedSource;
@property(nonatomic, copy) NSArray<NSImage *> *gifFrames;
@property(nonatomic, copy) NSArray<NSNumber *> *gifEnds;
@property(nonatomic) NSTimeInterval gifStart;
@property(nonatomic, strong) NSTimer *gifTimer;
@property(nonatomic, strong) NSAttributedString *richText;
@property(nonatomic, copy) NSArray<NSArray<NSDictionary *> *> *previewTable;
@property(nonatomic, copy) NSArray<NSNumber *> *rowHeights;
@property(nonatomic) CGFloat measuredColumnWidth;
@property(nonatomic) BOOL unavailable;
- (void)selectRow:(NSInteger)index;
- (void)clearPage;
- (void)resetPointer;
@end

static ECQuickPanel *activePanel;
static ECQuickSurface *surface(void) {
    return (ECQuickSurface *)activePanel.contentView;
}

static BOOL isFlag(id value) {
    return [value isKindOfClass:NSNumber.class] &&
        CFGetTypeID((__bridge CFTypeRef)value) == CFBooleanGetTypeID();
}

// Bounds match Rust's chars().count(), not NSString's UTF-16 length.
static BOOL validString(NSString *text, NSUInteger limit) {
    if (![text isKindOfClass:NSString.class] || text.length > 2 * limit) return NO;
    if (text.length <= limit) return YES;
    NSUInteger count = 0;
    for (NSUInteger i = 0; i < text.length; ++i) {
        if (!CFStringIsSurrogateLowCharacter([text characterAtIndex:i]) && ++count > limit)
            return NO;
    }
    return YES;
}

// The host validates the original and owns all navigation. Only allow the
// button on the corresponding unmasked text row, never a title or HTML.
static BOOL linkRow(NSDictionary *item) {
    if ([item[@"previewTruncated"] boolValue]) return NO;
    if (![item[@"kind"] isEqual:@"link"] && ![item[@"kind"] isEqual:@"text"]) return NO;
    NSString *body = item[@"preview"];
    if (!body.length || [body lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > 2048 ||
        [body rangeOfCharacterFromSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].location != NSNotFound)
        return NO;
    NSURLComponents *url = [NSURLComponents componentsWithString:body];
    NSString *scheme = url.scheme.lowercaseString;
    return ([scheme isEqual:@"https"] || [scheme isEqual:@"http"]) &&
        url.host.length && !url.user && !url.password;
}

static BOOL richNumber(id value, NSUInteger maximum);

// The non-empty page list, when present, consists of original positions
// in the bounded list of base names. Never infer membership by extension.
static BOOL validFileButtons(NSDictionary *item) {
    NSNumber *count = item[@"fileCount"];
    if (count && (![item[@"kind"] isEqual:@"file"] || !richNumber(count, 50) ||
                  !count.unsignedIntegerValue)) return NO;
    BOOL preview = [item[@"canPreviewFile"] boolValue];
    BOOL reveal = [item[@"canReveal"] boolValue];
    NSArray *pages = item[@"filePages"];
    if (!preview && pages) return NO;
    if (!preview && !reveal) return YES;
    NSString *text = item[@"preview"];
    if (![item[@"kind"] isEqual:@"file"] || [item[@"canOpen"] boolValue] ||
        [item[@"previewTruncated"] boolValue] || !text.length || [text containsString:@"/"] ||
        [text containsString:@"\r"] || (reveal && count.unsignedIntegerValue != 1)) return NO;
    NSArray<NSString *> *names = [text componentsSeparatedByString:@"\n"];
    if (names.count != (count ? count.unsignedIntegerValue : 1) || [names containsObject:@""]) return NO;
    if (!pages) return names.count == 1;
    if (![pages isKindOfClass:NSArray.class] || !pages.count || pages.count > names.count) return NO;
    NSUInteger firstAllowed = 0;
    for (NSNumber *n in pages) {
        if (!richNumber(n, names.count-1) || n.unsignedIntegerValue < firstAllowed) return NO;
        firstAllowed = n.unsignedIntegerValue + 1;
    }
    return YES;
}

static NSString *actionLabel(NSNumber *number) {
    NSUInteger vk = number.unsignedIntegerValue;
    if (vk >= 'A' && vk <= 'Z') return [NSString stringWithFormat:@"%c", (int)vk];
    if (vk >= 0x70 && vk <= 0x83) return [NSString stringWithFormat:@"F%u", (unsigned)(vk - 0x6f)];
    return @"";
}

static BOOL validActionKeys(NSArray *keys) {
    if (![keys isKindOfClass:NSArray.class] || (keys.count != 4 && keys.count != 6)) return NO;
    for (NSUInteger i = 0; i < keys.count; ++i) {
        if (!richNumber(keys[i], 0x83)) return NO;
        NSUInteger vk = [keys[i] unsignedIntegerValue];
        if (!vk || (i == 2 && vk == 0x26) || (i == 3 && vk == 0x28)) continue;
        if (!actionLabel(keys[i]).length || [keys indexOfObject:keys[i]] != i) return NO;
    }
    return YES;
}

static NSDictionary *readModel(const uint8_t *json, size_t len) {
    if (!json || !len || len > 8 * 1024 * 1024) return nil;
    NSData *bytes = [NSData dataWithBytes:json length:len];
    NSDictionary *model = [NSJSONSerialization JSONObjectWithData:bytes options:0 error:NULL];
    if (![model isKindOfClass:NSDictionary.class]) return nil;
    NSArray *items = model[@"items"];
    NSNumber *selected = model[@"selected"];
    if (![items isKindOfClass:NSArray.class] || !items.count || items.count > 256 ||
        ![selected isKindOfClass:NSNumber.class] || isFlag(selected) ||
        !isfinite(selected.doubleValue) || selected.doubleValue < 0 ||
        selected.doubleValue >= items.count || floor(selected.doubleValue) != selected.doubleValue ||
        (model[@"canArm"] && !isFlag(model[@"canArm"])) ||
        (model[@"canPin"] && !isFlag(model[@"canPin"])) ||
        (model[@"canDelete"] && !isFlag(model[@"canDelete"]))) return nil;
    NSArray *keys = model[@"actionKeys"];
    if (keys && (!validActionKeys(keys) ||
        ([model[@"canArm"] boolValue] && ![keys[1] unsignedIntegerValue]) ||
        ([model[@"canDelete"] boolValue] && ![keys[0] unsignedIntegerValue]))) return nil;
    NSNumber *next = model[@"queueNext"];
    if (next && (!richNumber(next,50) || next.unsignedIntegerValue < 1 ||
        next.unsignedIntegerValue + items.count - 1 > 50 || selected.unsignedIntegerValue ||
        [model[@"canArm"] boolValue] || [model[@"canDelete"] boolValue] ||
        [model[@"canPin"] boolValue] || !keys || [keys[0] unsignedIntegerValue] ||
        [keys[1] unsignedIntegerValue] ||
        (keys.count == 6 && ([keys[4] unsignedIntegerValue] || [keys[5] unsignedIntegerValue])))) return nil;
    NSArray *types = @[@"text", @"html", @"image", @"link", @"file", @"masked"];
    for (NSDictionary *item in items) {
        if (![item isKindOfClass:NSDictionary.class] || !isFlag(item[@"pinned"]) ||
            !validString(item[@"title"], 200) || !validString(item[@"preview"], 4096) ||
            ![item[@"kind"] isKindOfClass:NSString.class] || ![types containsObject:item[@"kind"]])
            return nil;
        if ((item[@"canOpen"] && !isFlag(item[@"canOpen"])) ||
            (item[@"canPreviewFile"] && !isFlag(item[@"canPreviewFile"])) ||
            (item[@"canReveal"] && !isFlag(item[@"canReveal"])) ||
            (item[@"previewTruncated"] && !isFlag(item[@"previewTruncated"]))) return nil;
        if (item[@"rowImage"] && (!isFlag(item[@"rowImage"]) ||
            ([item[@"rowImage"] boolValue] && (![item[@"kind"] isEqual:@"image"] ||
                [item[@"preview"] length] || [item[@"title"] length])))) return nil;
        BOOL reveal = [item[@"canReveal"] boolValue];
        if (!validFileButtons(item) || (next && reveal)) return nil;
        NSArray *slots = item[@"rowActions"];
        if (slots) {
            if (![slots isKindOfClass:NSArray.class] || slots.count != 2) return nil;
            for (NSNumber *action in slots) {
                if (!richNumber(action, ECQuickRowReveal)) return nil;
                if (!action.unsignedIntegerValue) continue;
                if (next || keys.count != 6) return nil;
                switch (action.unsignedIntegerValue) {
                    case ECQuickRowPin:
                        if (![model[@"canPin"] boolValue] || ![item[@"kind"] isEqual:@"image"]) return nil;
                        break;
                    case ECQuickRowLink:
                        if (![item[@"canOpen"] boolValue] || !linkRow(item)) return nil;
                        break;
                    case ECQuickRowReveal:
                        if (!reveal) return nil;
                        break;
                }
            }
        }
        NSArray *swatch = item[@"swatch"];
        if (swatch) {
            if (![swatch isKindOfClass:NSArray.class] || swatch.count != 4 ||
                ![item[@"kind"] isEqual:@"text"] || [item[@"previewTruncated"] boolValue] ||
                [item[@"canOpen"] boolValue] || ![item[@"preview"] length] ||
                [item[@"preview"] lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > 256) return nil;
            for (id channel in swatch) if (!richNumber(channel,255)) return nil;
        }
        if ([item[@"kind"] isEqual:@"masked"] &&
            ([item[@"title"] length] || [item[@"preview"] length])) return nil;
        if (next && ([item[@"canPreviewFile"] boolValue] || [item[@"canOpen"] boolValue])) return nil;
    }
    return model;
}

// Only the worker's bounded text runs cross this boundary. Do not use the
// AppKit HTML importer, which can resolve resource URLs during conversion.
static BOOL richNumber(id value, NSUInteger maximum) {
    if (![value isKindOfClass:NSNumber.class] || isFlag(value)) return NO;
    double n = [value doubleValue];
    return isfinite(n) && n >= 0 && n <= maximum && floor(n) == n;
}

static NSColor *richColor(NSNumber *number) {
    unsigned int color = number.unsignedIntValue;
    return [NSColor colorWithSRGBRed:((color >> 16) & 255) / 255.
        green:((color >> 8) & 255) / 255. blue:(color & 255) / 255. alpha:1];
}

static id richJSON(const uint8_t *bytes, size_t length) {
    if (!bytes || !length || length > 64 * 1024) return nil;
    NSData *data = [NSData dataWithBytes:bytes length:length];
    return [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
}

// Recheck the wire against the actual displayed TSV, including quotes and
// empty fields. No source markup, fonts, links or object attachments cross
// this boundary. Keep these limits in sync with macos_rich_preview.rs.
static NSArray *richTable(NSDictionary *data, NSString *body) {
    if (![data isKindOfClass:NSDictionary.class] || data.count != 1 ||
        !validString(body,4096) || !body.length) return nil;
    NSArray *rows = data[@"rows"];
    if (![rows isKindOfClass:NSArray.class] || !rows.count || rows.count > 64 ||
        ![rows.firstObject isKindOfClass:NSArray.class]) return nil;
    NSUInteger columns = [rows.firstObject count];
    if (!columns || columns > 8 || rows.count * columns < 2 || rows.count * columns > 128) return nil;
    NSString *source = [[body stringByReplacingOccurrencesOfString:@"\r\n" withString:@"\n"]
        stringByReplacingOccurrencesOfString:@"\r" withString:@"\n"];
    NSUInteger offset = 0;
    for (NSUInteger y = 0; y < rows.count; ++y) {
        NSArray *row = rows[y];
        if (![row isKindOfClass:NSArray.class] || row.count != columns) return nil;
        for (NSUInteger x = 0; x < columns; ++x) {
            NSDictionary *cell = row[x];
            if (![cell isKindOfClass:NSDictionary.class] || cell.count != 2 ||
                !isFlag(cell[@"header"]) || !validString(cell[@"text"],512)) return nil;
            NSString *text = cell[@"text"];
            for (NSUInteger i = 0; i < text.length; ++i) {
                unichar ch = [text characterAtIndex:i];
                if ((ch < 32 && ch != '\n') || (ch >= 127 && ch <= 159) ||
                    (ch >= 0x2028 && ch <= 0x202e) || (ch >= 0x2066 && ch <= 0x2069)) return nil;
            }
            if (offset < source.length && [source characterAtIndex:offset] == '"') {
                text = [NSString stringWithFormat:@"\"%@\"",
                    [text stringByReplacingOccurrencesOfString:@"\"" withString:@"\"\""]];
            } else if ([text containsString:@"\n"]) return nil;
            if (offset + text.length > source.length ||
                [source compare:text options:NSLiteralSearch range:NSMakeRange(offset,text.length)] != NSOrderedSame)
                return nil;
            offset += text.length;
            if (x + 1 < columns || y + 1 < rows.count) {
                unichar separator = x + 1 < columns ? '\t' : '\n';
                if (offset >= source.length || [source characterAtIndex:offset++] != separator) return nil;
            }
        }
    }
    if (offset < source.length && [source characterAtIndex:offset] == '\n') ++offset;
    return offset == source.length ? rows : nil;
}

// Only accept tightly packed RGBA from the preview worker. ImageIO, file
// wrappers with contents and HTML importers never see the original bytes.
static NSAttributedString *richPicture(NSDictionary *size, const uint8_t **pixels,
                                      size_t *remaining, CGFloat available) {
    if (![size isKindOfClass:NSDictionary.class] || size.count != 2 ||
        !richNumber(size[@"width"],320) || !richNumber(size[@"height"],240) ||
        !*pixels || !isfinite(available) || available < 1) return nil;
    NSUInteger w = [size[@"width"] unsignedIntegerValue], h = [size[@"height"] unsignedIntegerValue];
    size_t length = 4 * w * h;
    if (!length || length > *remaining) return nil;
    NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
        pixelsWide:w pixelsHigh:h bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
        colorSpaceName:NSDeviceRGBColorSpace bitmapFormat:NSBitmapFormatAlphaNonpremultiplied
        bytesPerRow:w*4 bitsPerPixel:32];
    if (!bitmap.bitmapData || bitmap.bytesPerRow != w * 4) return nil;
    memcpy(bitmap.bitmapData, *pixels, length);
    *pixels += length;
    *remaining -= length;
    CGFloat scale = MIN(1, available / w);
    NSImage *image = [[NSImage alloc] initWithSize:NSMakeSize(w*scale,MAX(1,h*scale))];
    [image addRepresentation:bitmap];
    NSTextAttachment *attachment = [[NSTextAttachment alloc] initWithFileWrapper:nil];
    attachment.attachmentCell = [[NSTextAttachmentCell alloc] initImageCell:image];
    return [NSAttributedString attributedStringWithAttachment:attachment];
}

static NSAttributedString *richPreview(NSArray *runs, const uint8_t *pixels,
                                       size_t remaining, CGFloat width) {
    if (![runs isKindOfClass:NSArray.class] || !runs.count || runs.count > 256) return nil;
    NSUInteger count = 0;
    NSMutableParagraphStyle *paragraph = [NSMutableParagraphStyle new];
    paragraph.lineSpacing = 3;
    paragraph.lineBreakMode = NSLineBreakByWordWrapping;
    NSMutableAttributedString *result = [[NSMutableAttributedString alloc] initWithString:@""];
    for (NSDictionary *run in runs) {
        if (![run isKindOfClass:NSDictionary.class] || !validString(run[@"text"],4096) ||
            !richNumber(run[@"flags"],15)) return nil;
        NSString *text = run[@"text"];
        if (text.length + result.length > 8192) return nil;
        NSUInteger flags = [run[@"flags"] unsignedIntegerValue];
        if (run[@"image"]) {
            if (run.count != 3 || text.length || flags || ++count > 4) return nil;
            NSAttributedString *picture = richPicture(run[@"image"], &pixels, &remaining, width);
            if (!picture) return nil;
            [result appendAttributedString:picture];
            continue;
        }
        if (!text.length) return nil;
        NSFont *font = [NSFont systemFontOfSize:14 weight:(flags & 1) ? NSFontWeightBold : NSFontWeightRegular];
        NSMutableDictionary *attributes = [@{NSFontAttributeName:font, NSParagraphStyleAttributeName:paragraph,
                                             NSForegroundColorAttributeName:NSColor.labelColor} mutableCopy];
        if (flags & 2) attributes[NSObliquenessAttributeName] = @0.2;
        if (flags & 4) attributes[NSUnderlineStyleAttributeName] = @(NSUnderlineStyleSingle);
        if (flags & 8) attributes[NSStrikethroughStyleAttributeName] = @(NSUnderlineStyleSingle);
        NSArray *colors = run[@"colors"];
        if (run.count != (colors ? 3 : 2)) return nil;
        if (colors) {
            if (![colors isKindOfClass:NSArray.class] || colors.count != 2 ||
                !richNumber(colors[0],0xffffff) || !richNumber(colors[1],0xffffff)) return nil;
            NSColor *light = richColor(colors[0]), *dark = richColor(colors[1]);
            attributes[NSForegroundColorAttributeName] = [NSColor colorWithName:nil dynamicProvider:^NSColor *(NSAppearance *a) {
                NSString *match = [a bestMatchFromAppearancesWithNames:@[NSAppearanceNameAqua,NSAppearanceNameDarkAqua]];
                return [match isEqual:NSAppearanceNameDarkAqua] ? dark : light;
            }];
        }
        [result appendAttributedString:[[NSAttributedString alloc] initWithString:text attributes:attributes]];
    }
    return !remaining && validString(result.string,4096) ? result : nil;
}

static NSRect usableArea(NSScreen *screen) {
    NSRect area = screen.visibleFrame;
    if (@available(macOS 12.0, *)) {
        NSEdgeInsets inset = screen.safeAreaInsets;
        NSRect safe = screen.frame;
        safe.origin.x += inset.left;
        safe.origin.y += inset.bottom;
        safe.size.width -= inset.left + inset.right;
        safe.size.height -= inset.top + inset.bottom;
        area = NSIntersectionRect(area, safe);
    }
    return area;
}

static CGFloat footerHeight(CGFloat width) {
    return width < 580 ? 62 : 42;
}

// AppKit screens use a bottom-left origin. The content view is flipped.
// Put the selected row at pointer height whenever the screen permits.
static NSRect panelFrame(NSRect area, NSPoint pointer, NSInteger count, NSInteger selected,
                         NSInteger *first, NSInteger *rows) {
    NSRect work = NSInsetRect(area, 10, 10);
    if (work.size.width < 350 || work.size.height < 215) return NSZeroRect;
    CGFloat width = MIN(706, floor(work.size.width));
    CGFloat chrome = rowsTop + 8 + footerHeight(width);
    NSInteger capacity = (NSInteger)floor((work.size.height - chrome) / rowHeight);
    *rows = MIN(capacity, MIN(9, MAX(4, count)));
    *first = MAX(0, MIN(selected - *rows / 2, count - *rows));
    CGFloat height = *rows * rowHeight + chrome;
    CGFloat top = pointer.y + rowsTop + (selected - *first + .5) * rowHeight;
    CGFloat x = MAX(NSMinX(work), MIN(floor(pointer.x - 29), NSMaxX(work) - width));
    CGFloat y = MAX(NSMinY(work), MIN(floor(top - height), NSMaxY(work) - height));
    return NSMakeRect(x, y, width, height);
}

static void fillRound(NSRect rect, CGFloat radius, NSColor *color) {
    [color setFill];
    [[NSBezierPath bezierPathWithRoundedRect:rect xRadius:radius yRadius:radius] fill];
}

static void drawLine(NSString *text, NSRect rect, NSFont *font, NSColor *color,
                     NSTextAlignment alignment) {
    NSMutableParagraphStyle *style = [NSMutableParagraphStyle new];
    style.alignment = alignment;
    style.lineBreakMode = NSLineBreakByTruncatingTail;
    CGFloat height = ceil(font.ascender - font.descender + font.leading);
    rect.origin.y = floor(NSMidY(rect) - height / 2);
    rect.size.height = height;
    [text drawInRect:rect withAttributes:@{NSFontAttributeName:font,
        NSForegroundColorAttributeName:color, NSParagraphStyleAttributeName:style}];
}

static void drawSymbol(NSString *name, NSRect box, NSColor *tint) {
    NSImage *image = [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
    if (@available(macOS 12.0, *)) {
        NSImageSymbolConfiguration *config =
            [NSImageSymbolConfiguration configurationWithHierarchicalColor:tint];
        image = [image imageWithSymbolConfiguration:config] ?: image;
    }
    if (!image || image.size.width <= 0 || image.size.height <= 0) return;
    CGFloat fit = MIN(box.size.width / image.size.width, box.size.height / image.size.height);
    CGFloat w = round(image.size.width * fit), h = round(image.size.height * fit);
    NSRect target = NSMakeRect(floor(NSMidX(box) - w/2), floor(NSMidY(box) - h/2), w, h);
    [image drawInRect:target fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
        fraction:1 respectFlipped:YES hints:nil];
}

static NSString *kindName(NSString *type, BOOL english) {
    if ([type isEqualToString:@"image"]) return english ? @"Image" : @"图片";
    if ([type isEqualToString:@"html"]) return english ? @"Rich text" : @"富文本";
    if ([type isEqualToString:@"link"]) return english ? @"Link" : @"链接";
    if ([type isEqualToString:@"file"]) return english ? @"File" : @"文件";
    return english ? @"Text" : @"文字";
}

// Derive UI strings from row types at draw time. Never infer them from a
// clipboard value that happens to match one of our localized captions.
static NSString *rowTitle(NSDictionary *item, BOOL english) {
    NSString *kind = item[@"kind"];
    if ([kind isEqual:@"masked"]) return english ? @"Hidden content" : @"已隐藏内容";
    NSUInteger count = [item[@"fileCount"] unsignedIntegerValue];
    if ([kind isEqual:@"file"] && count > 1)
        return [NSString stringWithFormat:english ? @"%lu files · %@" : @"%lu 个文件 · %@",
            (unsigned long)count, item[@"title"]];
    return [item[@"title"] length] ? item[@"title"] : kindName(kind,english);
}

static NSString *rowPreview(NSDictionary *item, BOOL english) {
    if ([item[@"kind"] isEqual:@"masked"])
        return english ? @"Sensitive text masking is on. Check this item in history." :
                         @"已开启敏感文字遮挡。请在历史里核对内容。";
    if ([item[@"preview"] length]) return item[@"preview"];
    if ([item[@"title"] length]) return item[@"title"];
    return english ? @"No preview" : @"暂无预览";
}

static NSString *previewHeading(NSDictionary *item, BOOL link, BOOL english) {
    if ([item[@"previewTruncated"] boolValue] && ![item[@"kind"] isEqual:@"masked"])
        return english ? @"Truncated" : @"预览已截断";
    return kindName(link ? @"link" : item[@"kind"], english);
}

static NSString *kindSymbol(NSString *type) {
    if ([type isEqualToString:@"image"]) return @"photo";
    if ([type isEqualToString:@"html"]) return @"doc.richtext";
    if ([type isEqualToString:@"link"]) return @"link";
    if ([type isEqualToString:@"file"]) return @"doc";
    return @"text.alignleft";
}

@implementation ECQuickSurface
- (BOOL)isFlipped { return YES; }
- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    self.needsDisplay = YES;
}
- (void)viewDidChangeBackingProperties {
    [super viewDidChangeBackingProperties];
    self.needsDisplay = YES;
}
- (BOOL)acceptsFirstResponder { return NO; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)needsPanelToBecomeKey { return NO; }
- (BOOL)mouseDownCanMoveWindow { return NO; }
- (NSMenu *)menuForEvent:(NSEvent *)event { return nil; }

- (CGFloat)split { return floor(self.bounds.size.width * .46); }
- (NSRect)previewRect {
    CGFloat width = NSWidth(self.bounds), bottom = NSHeight(self.bounds) - footerHeight(width);
    return NSMakeRect(self.split + 9, rowsTop + 2, width - self.split - 18, bottom - rowsTop - 12);
}
- (NSRect)closeRect { return NSMakeRect(NSMaxX(self.bounds) - 38, 9, 26, 26); }
- (NSRect)pinRect { return NSMakeRect(NSMinX(self.closeRect) - 68, 9, 60, 26); }
- (BOOL)revealRow {
    return _selected >= 0 && _selected < (NSInteger)_items.count &&
        [_items[_selected][@"canReveal"] boolValue];
}
- (BOOL)compactFiles { return self.revealRow && NSWidth(self.bounds) < 480; }
- (NSRect)fileRect {
    CGFloat width = self.compactFiles ? 60 : 90;
    return NSMakeRect(NSMinX(self.closeRect) - width - 8, 9, width, 26);
}
- (BOOL)fileRow {
    return _selected >= 0 && _selected < (NSInteger)_items.count &&
        [_items[_selected][@"kind"] isEqual:@"file"] &&
        [_items[_selected][@"canPreviewFile"] boolValue];
}
- (NSRect)revealRect {
    CGFloat width = self.compactFiles ? 52 : 74;
    CGFloat edge = NSMinX(self.fileRow ? self.fileRect : self.closeRect);
    return NSMakeRect(edge - width - 8, 9, width, 26);
}
- (BOOL)imageRow {
    return _selected >= 0 && _selected < (NSInteger)_items.count &&
        [_items[_selected][@"kind"] isEqual:@"image"];
}
- (BOOL)canPin {
    return _allowPin && _preview && !_animatedSource && !_unavailable && self.imageRow;
}

- (uint32_t)rowAction:(NSUInteger)slot {
    if (!_paste || _queueNext || _staleAction || _actionKeys.count != 6 || slot < 1 || slot > 2 ||
        ![_actionKeys[3 + slot] unsignedIntegerValue]) return ECQuickRowNone;
    NSArray *slots = _items[_selected][@"rowActions"];
    if (slots.count != 2) return ECQuickRowNone;
    uint32_t action = [slots[slot - 1] unsignedIntValue];
    if ((action == ECQuickRowPin && self.canPin && _imagePainted) ||
        (action == ECQuickRowLink && _linkPainted) ||
        (action == ECQuickRowReveal && self.revealRow && _revealPainted)) return action;
    return ECQuickRowNone;
}

- (void)clearImage {
    if (self.canPin) _staleAction = YES;
    _imagePainted = NO;
    ++_imageRevision;
    [_gifTimer invalidate];
    _gifTimer = nil;
    _gifFrames = nil;
    _gifEnds = nil;
    _animatedSource = NO;
    _pendingImage = nil;
    _preview = nil;
}

// A delayed tick skips to the correct frame instead of queuing redraws.
// This clock never handles keyboard input, selection or paste deadlines.
- (void)advanceGifAt:(NSTimeInterval)now {
    if (_gifFrames.count < 2 || surface() != self) return;
    [_gifTimer invalidate];
    NSTimeInterval cycle = _gifEnds.lastObject.doubleValue;
    NSTimeInterval t = fmod(MAX(0., now - _gifStart), cycle);
    NSUInteger frame = 0;
    while (frame + 1 < _gifEnds.count && t >= _gifEnds[frame].doubleValue) ++frame;
    if (_preview != _gifFrames[frame]) {
        _preview = _gifFrames[frame];
        [self setNeedsDisplayInRect:self.previewRect];
    }
    uint64_t revision = _imageRevision;
    __weak ECQuickSurface *owner = self;
    _gifTimer = [NSTimer timerWithTimeInterval:MAX(.01, _gifEnds[frame].doubleValue - t)
        repeats:NO block:^(NSTimer *timer) {
            ECQuickSurface *current = owner;
            if (current && current.gifTimer == timer && current.imageRevision == revision)
                [current advanceGifAt:NSProcessInfo.processInfo.systemUptime];
        }];
    [NSRunLoop.mainRunLoop addTimer:_gifTimer forMode:NSRunLoopCommonModes];
}

- (NSRect)rowRect:(NSInteger)index {
    return NSMakeRect(8, rowsTop + (index - _first) * rowHeight, self.split - 17, rowHeight);
}
- (NSInteger)hit:(NSPoint)point {
    if (NSPointInRect(point, self.closeRect)) return closeHit;
    if (_revealPainted && self.revealRow && NSPointInRect(point, self.revealRect)) return revealHit;
    if (_filePainted && self.fileRow && NSPointInRect(point, self.fileRect)) return fileHit;
    if (_linkPainted && NSPointInRect(point, self.pinRect)) return linkHit;
    if (_imagePainted && self.canPin && NSPointInRect(point, self.pinRect)) return pinHit;
    NSInteger slot = (NSInteger)floor((point.y - rowsTop) / rowHeight);
    NSInteger index = _first + slot;
    if (slot >= 0 && slot < _visibleRows && index < (NSInteger)_items.count &&
        NSPointInRect(point, [self rowRect:index])) return index;
    return noHit;
}

- (void)clearPage {
    _pageText = nil;
    _requestPage = NULL;
    _page = _pages = _requestedPage = 0;
    _loadingPage = _pagerPainted = NO;
    _previewStorage = nil;
    _previewOffset = _previewMaximum = 0;
}

- (void)selectRow:(NSInteger)index {
    if (index == _selected) return;
    [self clearImage];
    _selected = index;
    if (_linkPainted || _filePainted || _revealPainted) _staleAction = YES;
    _actionSlot = 0;
    _revealPainted = _revealHovered = NO;
    _filePainted = _fileExpanded = NO;
    _linkPainted = NO;
    _pinHovered = NO;
    _first = MAX(0, MAX(index - _visibleRows + 1, MIN(_first, index)));
    ++_rowRevision;
    for (NSNumber *key in _rowImages.allKeys) {
        if (key.integerValue < _first || key.integerValue >= _first + _visibleRows)
            [_rowImages removeObjectForKey:key];
    }
    _pressed = noHit;
    _richText = nil;
    _previewTable = nil;
    _rowHeights = nil;
    [self clearPage];
    _previewMomentum = NO;
    if (_wheelTarget == ECWheelPreview) _wheelTarget = ECWheelCancelled;
    _unavailable = NO;
    self.needsDisplay = YES;
}

- (void)emit:(uint32_t)action {
    if (!_callback || surface() != self) return;
    // Confirm/cancel may synchronously close the old window and open a new one.
    // Keep this receiver alive until the callback unwinds; never touch the
    // replacement's state on return.
    __attribute__((objc_precise_lifetime)) ECQuickPanel *owner = activePanel;
    ECQuickPanelEvent callback = _callback;
    // In Option mode a click may just update the candidate. Only close()
    // revokes events; the host decides when a gesture has finished.
    callback(_session, action, (uint32_t)_selected);
    (void)owner;
}

- (void)changeTo:(NSInteger)index {
    if (index == _selected || index < 0 || index >= (NSInteger)_items.count) return;
    [self selectRow:index];
    [self emit:ECQuickPanelChanged];
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_tracking) [self removeTrackingArea:_tracking];
    _tracking = [[NSTrackingArea alloc] initWithRect:NSZeroRect
        options:NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited |
                NSTrackingActiveAlways | NSTrackingInVisibleRect owner:self userInfo:nil];
    [self addTrackingArea:_tracking];
}

- (NSPoint)eventPoint:(NSEvent *)event {
    return [self convertPoint:event.locationInWindow fromView:nil];
}
- (void)resetPointer {
    _hoverAnchor = [self convertPoint:self.window.mouseLocationOutsideOfEventStream fromView:nil];
    _scrollRemainder = 0;
}
- (void)pointerMoved:(NSPoint)point {
    // Scrolling rows and keyboard selection can cause tracking area events even
    // when the pointer has not moved. They must not change the selection back.
    if (!_callback || surface() != self) return;
    if (hypot(point.x - _hoverAnchor.x, point.y - _hoverAnchor.y) < 3) return;
    _hoverAnchor = point;
    if (_wheelTarget == ECWheelPreview || _wheelTarget == ECWheelCancelled) return;
    _previewMomentum = NO;
    NSInteger hit = [self hit:point];
    BOOL actionHovered = hit == pinHit || hit == linkHit || hit == fileHit;
    if (_closeHovered != (hit == closeHit) || _pinHovered != actionHovered || _revealHovered != (hit == revealHit)) {
        _revealHovered = hit == revealHit;
        _pinHovered = actionHovered;
        _closeHovered = hit == closeHit;
        self.needsDisplay = YES;
    }
    if (hit >= 0 && _pressed == noHit) {
        _scrollRemainder = 0;
        [self changeTo:hit];
    }
}
- (void)mouseMoved:(NSEvent *)event { [self pointerMoved:[self eventPoint:event]]; }
- (void)mouseEntered:(NSEvent *)event { [self pointerMoved:[self eventPoint:event]]; }
- (void)mouseExited:(NSEvent *)event {
    _hoverAnchor = [self eventPoint:event];
    _closeHovered = _revealHovered = NO;
    _pinHovered = NO;
    self.needsDisplay = YES;
}

- (void)wheel:(CGFloat)amount precise:(BOOL)precise point:(NSPoint)point {
    _hoverAnchor = point;
    _pressed = noHit;
    if (!isfinite(amount) || amount == 0) return;
    BOOL inside = NSPointInRect(point, self.previewRect);
    // Keep an entire gesture in the pane where it began. Reaching a boundary
    // or crossing the divider cannot select a different item for Option-up.
    if (_wheelTarget == ECWheelCancelled || !NSPointInRect(point, self.bounds)) return;
    if (point.x >= self.split && !inside) {
        _scrollRemainder = 0;
        return;
    }
    if (inside || _wheelTarget == ECWheelPreview) {
        _scrollRemainder = 0;
        if (!inside || _wheelTarget == ECWheelList || _previewMaximum <= 0) return;
        CGFloat distance = precise ? amount : amount * 20;
        CGFloat next = MIN(_previewMaximum, MAX(0, _previewOffset - distance));
        if (next != _previewOffset) {
            _previewOffset = next;
            [self setNeedsDisplayInRect:self.previewRect];
        }
        return;
    }
    NSInteger step = amount < 0 ? 1 : -1;
    if (precise) {
        if (_scrollRemainder * amount < 0) _scrollRemainder = 0;
        _scrollRemainder += amount;
        if (fabs(_scrollRemainder) < 24) return;
        step *= (NSInteger)MIN(3, floor(fabs(_scrollRemainder) / 24));
        _scrollRemainder = fmod(_scrollRemainder, 24);
    } else {
        _scrollRemainder = 0;
    }
    NSInteger count = (NSInteger)_items.count;
    [self changeTo:((_selected + step) % count + count) % count];
}
- (void)scrollBy:(CGFloat)amount precise:(BOOL)precise point:(NSPoint)point
           phase:(NSEventPhase)phase momentum:(NSEventPhase)momentum {
    if (momentum != NSEventPhaseNone) {
        // Only the same preview may coast. In particular, inertial events
        // from the list or a previous panel can never change the selection.
        if (!NSPointInRect(point, self.previewRect) ||
            (momentum & (NSEventPhaseEnded | NSEventPhaseCancelled))) _previewMomentum = NO;
        if (_previewMomentum) [self wheel:amount precise:precise point:point];
        return;
    }
    _previewMomentum = NO;
    if (phase & (NSEventPhaseEnded | NSEventPhaseCancelled)) {
        _previewMomentum = _wheelTarget == ECWheelPreview && (phase & NSEventPhaseEnded) &&
            NSPointInRect(point, self.previewRect);
        _wheelTarget = ECWheelIdle;
        _hoverAnchor = point;
        _scrollRemainder = 0;
        return;
    }
    if (phase == NSEventPhaseNone) {
        _wheelTarget = ECWheelIdle;
    } else if ((phase & (NSEventPhaseBegan | NSEventPhaseMayBegin)) || _wheelTarget == ECWheelIdle) {
        _wheelTarget = point.x >= self.split ? ECWheelPreview : ECWheelList;
        _scrollRemainder = 0;
    }
    [self wheel:amount precise:precise point:point];
}
- (void)scrollWheel:(NSEvent *)event {
    [self scrollBy:event.scrollingDeltaY precise:event.hasPreciseScrollingDeltas
             point:[self eventPoint:event] phase:event.phase momentum:event.momentumPhase];
}
- (NSRect)pageButton:(NSInteger)i {
    NSRect area = self.previewRect;
    CGFloat x = i < 2 ? NSMinX(area)+6+i*24 : NSMaxX(area)-6-(4-i)*24;
    return NSMakeRect(x, NSMaxY(area)-27, 24, 24);
}

- (NSUInteger)pageDestination:(NSInteger)i {
    if (i == 0) return 0;
    if (i == 1) return _page ? _page-1 : 0;
    if (i == 2 && _page+1 < _pages) return _page+1;
    return _pages-1;
}

- (void)drawPager {
    NSRect area = self.previewRect;
    [NSColor.separatorColor setFill];
    NSRectFill(NSMakeRect(NSMinX(area)+6, NSMaxY(area)-31, NSWidth(area)-12, 1));
    NSArray *symbols = @[@"backward.end.fill", @"chevron.left", @"chevron.right", @"forward.end.fill"];
    for (NSInteger i=0; i<4; ++i) {
        BOOL enabled = !_loadingPage && [self pageDestination:i] != _page;
        NSRect button = [self pageButton:i];
        if (enabled) fillRound(NSInsetRect(button,1,1),5,[NSColor.controlAccentColor colorWithAlphaComponent:.10]);
        drawSymbol(symbols[i],NSInsetRect(button,5,5),
                   enabled ? NSColor.controlAccentColor : NSColor.disabledControlTextColor);
    }
    NSString *label = _loadingPage ? @"…" : [NSString stringWithFormat:@"%lu / %lu",
        (unsigned long)_page+1, (unsigned long)_pages];
    drawLine(label, NSMakeRect(NSMinX(area)+54,NSMaxY(area)-27,NSWidth(area)-108,24),
             [NSFont monospacedDigitSystemFontOfSize:11 weight:NSFontWeightMedium],
             NSColor.secondaryLabelColor, NSTextAlignmentCenter);
}

- (void)pressAt:(NSPoint)point {
    if (_pages > 1 && _pagerPainted && !_loadingPage && _requestPage && surface() == self) {
        for (NSInteger i=0; i<4; ++i) {
            if (!NSPointInRect(point,[self pageButton:i])) continue;
            _pressed = noHit;
            NSUInteger destination = [self pageDestination:i];
            if (destination == _page) return;
            _loadingPage = YES;
            _requestedPage = destination;
            if (_fileExpanded) {
                [self clearImage];
                _unavailable = NO;
            }
            if (!_requestPage(_session,(uint32_t)_selected,destination)) {
                if (_fileExpanded) {
                    // Keep the failed page's name and navigation. A busy
                    // worker must not relabel this member as the first one.
                    _page = destination;
                    _loadingPage = _pagerPainted = NO;
                    _unavailable = YES;
                } else {
                    [self clearPage];
                }
            }
            self.needsDisplay = YES;
            return;
        }
    }
    BOOL staleHeader = _staleAction && point.y >= 9 && point.y < 35 &&
        point.x >= MAX(self.split, NSMinX(self.closeRect) - 180) && point.x < NSMinX(self.closeRect);
    if (staleHeader || (self.revealRow && !_revealPainted && NSPointInRect(point, self.revealRect)) ||
        (self.fileRow && !_filePainted && NSPointInRect(point, self.fileRect)) ||
        (!_queueNext && NSPointInRect(point, self.pinRect) && self.imageRow && (!_imagePainted || !_allowPin))) {
        // Pin, Open, Reveal and Preview share this area. A click on an old button, or before
        // the matching image and button are painted, must consume the gesture
        // now so that a later Option-up cannot turn it into a paste. Reserve
        // the slot even after the tool was removed by a preference change.
        _pressed = noHit;
        [self emit:ECQuickPanelCancel];
        return;
    }
    _pressed = [self hit:point];
    // The Option release timer must never outrun a click on a later
    // queue row. Otherwise it could paste and consume the previous head.
    if (_queueNext && _pressed >= 0) {
        NSInteger row = _pressed;
        _pressed = noHit;
        [self changeTo:row];
        return;
    }
    // The Option release timer must never outrun an explicit close.
    if (_paste && _pressed == closeHit) {
        _pressed = noHit;
        [self emit:ECQuickPanelCancel];
        return;
    }
    if (_pressed == revealHit) {
        _pressed = noHit;
        [self emit:ECQuickPanelReveal];
        return;
    }
    if (_pressed == fileHit) {
        _pressed = noHit;
        _fileExpanded = !_fileExpanded;
        [self clearImage];
        [self clearPage];
        _unavailable = NO;
        self.needsDisplay = YES;
        [self emit:_fileExpanded ? ECQuickPanelPreviewFile : ECQuickPanelHideFile];
        return;
    }
    // Resolve on mouse down so a subsequent Option-up cannot paste instead.
    if (_pressed == pinHit || _pressed == linkHit) {
        uint32_t action = _pressed == linkHit ? ECQuickPanelOpenLink : ECQuickPanelPin;
        _pressed = noHit;
        [self emit:action];
    }
}
- (void)mouseDown:(NSEvent *)event { [self pressAt:[self eventPoint:event]]; }
- (void)releaseAt:(NSPoint)point {
    NSInteger hit = [self hit:point], pressed = _pressed;
    _pressed = noHit;
    if (hit != pressed || hit == noHit) return;
    if (hit >= 0) [self selectRow:hit];
    [self emit:hit == closeHit ? ECQuickPanelCancel : ECQuickPanelConfirm];
}
- (void)mouseUp:(NSEvent *)event { [self releaseAt:[self eventPoint:event]]; }
- (void)cancelAt:(NSPoint)point window:(NSWindow *)window {
    if (window && window == self.window && NSPointInRect(point, self.bounds))
        [self emit:ECQuickPanelCancel];
}
- (void)rightMouseDown:(NSEvent *)event {
    [self cancelAt:[self eventPoint:event] window:event.window];
}

- (void)drawRow:(NSInteger)index {
    NSRect row = [self rowRect:index];
    BOOL selected = index == _selected;
    NSDictionary *item = _items[index];
    NSColor *accent = NSColor.controlAccentColor;
    if (selected) {
        fillRound(NSInsetRect(row, 0, 2), 8, [accent colorWithAlphaComponent:.15]);
        fillRound(NSMakeRect(row.origin.x, NSMidY(row) - 8, 3, 16), 1.5, accent);
    }
    NSRect badge = NSMakeRect(row.origin.x + 9, NSMidY(row) - 11, 27, 22);
    fillRound(badge, 5, selected ? accent : [NSColor.labelColor colorWithAlphaComponent:.065]);
    NSString *number = [NSString stringWithFormat:@"%ld", (long)(index == 9 ? 0 : index + 1)];
    drawLine(number, badge, [NSFont monospacedDigitSystemFontOfSize:11 weight:NSFontWeightSemibold],
             selected ? NSColor.whiteColor : NSColor.secondaryLabelColor, NSTextAlignmentCenter);
    NSString *title = rowTitle(item, _english);
    title = [[title componentsSeparatedByCharactersInSet:NSCharacterSet.newlineCharacterSet]
        componentsJoinedByString:@" "];
    BOOL head = _queueNext && index == 0;
    BOOL pinned = [item[@"pinned"] boolValue] && (!head || row.size.width >= 198);
    CGFloat trailing = NSMaxX(row) - (pinned ? 26 : 8);
    if (head) {
        NSString *next = _english ? @"Next" : @"下一项";
        NSFont *font = [NSFont systemFontOfSize:10 weight:NSFontWeightSemibold];
        CGFloat w = ceil([next sizeWithAttributes:@{NSFontAttributeName:font}].width) + 12;
        NSRect label = NSMakeRect(trailing - w, NSMidY(row) - 10, w, 20);
        fillRound(label, 5, [accent colorWithAlphaComponent:.11]);
        drawLine(next,label,font,accent,NSTextAlignmentCenter);
        trailing -= w + 6;
    }
    CGFloat left = NSMaxX(badge) + 10;
    NSRect name = NSMakeRect(left,row.origin.y,MAX(0,trailing-left-2),rowHeight);
    if ([item[@"rowImage"] boolValue]) {
        // Reserve space while loading. Row height, pin, click and scroll
        // geometry are independent of late thumbnail delivery.
        NSRect box = NSMakeRect(NSMinX(name), floor(NSMidY(row)) - 13, 30, 26);
        NSImage *image = _rowImages[@(index)];
        fillRound(box, 4, [NSColor.labelColor colorWithAlphaComponent:.065]);
        if (image) {
            CGFloat scale = MIN(28 / image.size.width, 24 / image.size.height);
            NSSize size = NSMakeSize(MAX(1, floor(image.size.width * scale)),
                                     MAX(1, floor(image.size.height * scale)));
            NSRect target = NSMakeRect(floor(NSMidX(box) - size.width / 2),
                                       floor(NSMidY(box) - size.height / 2), size.width, size.height);
            [image drawInRect:target fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
                      fraction:1 respectFlipped:YES hints:nil];
        } else {
            drawSymbol(@"photo", NSInsetRect(box, 6, 5), NSColor.secondaryLabelColor);
        }
        name.origin.x += 36;
        name.size.width = MAX(0, name.size.width - 36);
    } else if (item[@"swatch"]) {
        drawSwatch(item[@"swatch"],NSMakeRect(NSMinX(name),floor(NSMidY(row))-10,20,20),5);
        name.origin.x += 27;
        name.size.width -= 27;
    }
    drawLine(title, name, [NSFont systemFontOfSize:13 weight:selected ? NSFontWeightSemibold : NSFontWeightRegular],
             NSColor.labelColor, NSTextAlignmentNatural);
    if (pinned) drawSymbol(@"pin.fill", NSMakeRect(NSMaxX(row) - 21, NSMidY(row) - 7, 14, 14),
                           NSColor.systemOrangeColor);
}

- (NSAttributedString *)linkFitting:(NSRect)area {
    NSDictionary *item = _items[_selected];
    if (![item[@"canOpen"] boolValue] || !linkRow(item)) return nil;
    NSRect inside = NSInsetRect(area, 14, 12);
    NSMutableParagraphStyle *style = [NSMutableParagraphStyle new];
    style.lineBreakMode = NSLineBreakByCharWrapping;
    style.baseWritingDirection = NSWritingDirectionLeftToRight;
    style.lineSpacing = 3;
    NSAttributedString *link = [[NSAttributedString alloc] initWithString:item[@"preview"]
        attributes:@{NSFontAttributeName:[NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular],
                     NSForegroundColorAttributeName:NSColor.labelColor, NSParagraphStyleAttributeName:style}];
    NSRect used = [link boundingRectWithSize:NSMakeSize(NSWidth(inside), CGFLOAT_MAX)
        options:NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingUsesFontLeading context:nil];
    return ceil(NSHeight(used)) <= NSHeight(inside) && ceil(NSWidth(used)) <= NSWidth(inside) ? link : nil;
}

- (void)clampPreview:(NSRect)inside height:(CGFloat)height {
    _previewMaximum = MAX(0, height - NSHeight(inside));
    _previewOffset = MIN(_previewOffset, _previewMaximum);
    if (_previewMaximum > 0) {
        CGFloat page = NSHeight(inside), thumb = MIN(page, MAX(16, floor(page * page / height)));
        CGFloat y = NSMinY(inside) + (page - thumb) * _previewOffset / _previewMaximum;
        fillRound(NSMakeRect(NSMaxX(inside) + 6, floor(y), 3, thumb), 1.5, NSColor.tertiaryLabelColor);
    }
}

- (BOOL)tableFits {
    return _previewTable.count && NSWidth(self.previewRect) - 28 >= 28 * _previewTable.firstObject.count;
}

- (void)drawTableInside:(NSRect)inside {
    CGFloat column = NSWidth(inside) / _previewTable.firstObject.count;
    NSMutableParagraphStyle *style = [NSMutableParagraphStyle new];
    style.lineBreakMode = NSLineBreakByCharWrapping;
    NSDictionary *normal = @{NSFontAttributeName:[NSFont systemFontOfSize:12],
        NSForegroundColorAttributeName:NSColor.labelColor, NSParagraphStyleAttributeName:style};
    NSDictionary *header = @{NSFontAttributeName:[NSFont boldSystemFontOfSize:12],
        NSForegroundColorAttributeName:NSColor.labelColor, NSParagraphStyleAttributeName:style};
    NSStringDrawingOptions options = NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingUsesFontLeading;
    if (!_rowHeights || column != _measuredColumnWidth) {
        NSMutableArray *heights = [NSMutableArray arrayWithCapacity:_previewTable.count];
        for (NSArray *row in _previewTable) {
            CGFloat height = 24;
            for (NSDictionary *cell in row) {
                NSDictionary *attributes = [cell[@"header"] boolValue] ? header : normal;
                NSRect used = [cell[@"text"] boundingRectWithSize:NSMakeSize(column-8, CGFLOAT_MAX)
                    options:options attributes:attributes context:nil];
                height = MAX(height, ceil(NSHeight(used))+8);
            }
            [heights addObject:@(height)];
        }
        _rowHeights = heights;
        _measuredColumnWidth = column;
    }
    CGFloat height = 0;
    for (NSNumber *value in _rowHeights) height += value.doubleValue;
    [self clampPreview:inside height:height];
    CGFloat y = NSMinY(inside) - _previewOffset;
    [NSGraphicsContext saveGraphicsState];
    NSRectClip(inside);
    for (NSUInteger i = 0; i < _previewTable.count && y < NSMaxY(inside); ++i) {
        CGFloat h = _rowHeights[i].doubleValue;
        if (y + h > NSMinY(inside)) {
            CGFloat x = NSMinX(inside);
            for (NSDictionary *cell in _previewTable[i]) {
                NSRect box = NSMakeRect(x,y,column,h);
                BOOL bold = [cell[@"header"] boolValue];
                if (bold) {
                    [[NSColor.controlAccentColor colorWithAlphaComponent:.09] setFill];
                    NSRectFillUsingOperation(box, NSCompositingOperationSourceOver);
                }
                [NSColor.separatorColor setFill];
                NSFrameRectWithWidth(box,.5);
                [cell[@"text"] drawWithRect:NSInsetRect(box,4,4) options:options
                    attributes:bold ? header : normal context:nil];
                x += column;
            }
        }
        y += h;
    }
    [NSGraphicsContext restoreGraphicsState];
}

// The preview only contains inert text and pixels. Keep one layout and
// draw just the visible glyphs, even for thousands of short lines. No text
// view, responder, data detector or HTML importer participates in scrolling.
- (void)drawTextPreview:(NSDictionary *)item inside:(NSRect)inside {
    if (!_previewStorage) {
        if (_richText && [item[@"kind"] isEqual:@"html"]) {
            _previewStorage = [[NSTextStorage alloc] initWithAttributedString:_richText];
        } else {
            NSMutableParagraphStyle *style = [NSMutableParagraphStyle new];
            style.lineSpacing = 3;
            style.lineBreakMode = NSLineBreakByWordWrapping;
            _previewStorage = [[NSTextStorage alloc] initWithString:(_pageText ?: rowPreview(item, _english))
                attributes:@{NSFontAttributeName:[NSFont systemFontOfSize:14],
                    NSForegroundColorAttributeName:NSColor.labelColor, NSParagraphStyleAttributeName:style}];
        }
        NSLayoutManager *layout = [NSLayoutManager new];
        NSTextContainer *container = [[NSTextContainer alloc] initWithContainerSize:
            NSMakeSize(NSWidth(inside), CGFLOAT_MAX)];
        container.lineFragmentPadding = 0;
        [layout addTextContainer:container];
        [_previewStorage addLayoutManager:layout];
    }
    NSLayoutManager *layout = _previewStorage.layoutManagers.firstObject;
    NSTextContainer *container = layout.textContainers.firstObject;
    if (container.containerSize.width != NSWidth(inside))
        container.containerSize = NSMakeSize(NSWidth(inside), CGFLOAT_MAX);
    [layout ensureLayoutForTextContainer:container];
    CGFloat height = ceil(NSMaxY([layout usedRectForTextContainer:container]));
    [self clampPreview:inside height:height];
    NSRect viewport = NSMakeRect(0, _previewOffset, NSWidth(inside), NSHeight(inside));
    NSRange visible = [layout glyphRangeForBoundingRect:viewport inTextContainer:container];
    [NSGraphicsContext saveGraphicsState];
    NSRectClip(inside);
    [layout drawGlyphsForGlyphRange:visible atPoint:NSMakePoint(NSMinX(inside), NSMinY(inside) - _previewOffset)];
    [NSGraphicsContext restoreGraphicsState];
}

- (NSString *)fileCaption {
    NSDictionary *item = _items[_selected];
    NSArray<NSNumber *> *members = item[@"filePages"];
    if ([item[@"fileCount"] unsignedIntegerValue] <= 1) return item[@"preview"];
    NSUInteger page = _loadingPage ? _requestedPage : _page;
    if (page >= members.count) return @"";
    NSUInteger offset = members[page].unsignedIntegerValue;
    NSArray<NSString *> *names = [item[@"preview"] componentsSeparatedByString:@"\n"];
    return offset < names.count ?
        [NSString stringWithFormat:@"#%lu   %@", (unsigned long)offset+1, names[offset]] : @"";
}

- (void)drawPreview:(NSRect)area link:(NSAttributedString *)link {
    NSDictionary *item = _items[_selected];
    fillRound(area, 9, NSColor.controlBackgroundColor);
    NSRect inside = NSInsetRect(area, 14, 12);
    if (item[@"swatch"]) {
        CGFloat side = MIN(60, MIN(NSHeight(inside), floor(NSWidth(inside)/3)));
        drawSwatch(item[@"swatch"], NSMakeRect(NSMinX(inside),NSMinY(inside),side,side),8);
        inside.origin.x += side + 10;
        inside.size.width -= side + 10;
    }
    if (_pages > 1) {
        [self drawPager];
        inside.size.height -= 26;
    }
    if (_fileExpanded && self.fileRow && NSHeight(inside) > 72) {
        drawLine(self.fileCaption, NSMakeRect(NSMinX(inside),NSMaxY(inside)-18,NSWidth(inside),18),
                 [NSFont systemFontOfSize:11], NSColor.secondaryLabelColor, NSTextAlignmentCenter);
        inside.size.height -= 24;
    }
    if (self.imageRow || (_fileExpanded && self.fileRow)) {
        if (!_preview) {
            NSString *status = _unavailable ?
                (_english ? @"Preview unavailable" : @"无法预览图片") :
                (_english ? @"Loading preview…" : @"正在加载预览…");
            drawLine(status, inside, [NSFont systemFontOfSize:12],
                     NSColor.secondaryLabelColor, NSTextAlignmentCenter);
            return;
        }
        NSSize image = _preview.size;
        CGFloat scale = MIN(1, MIN(inside.size.width / image.width, inside.size.height / image.height));
        CGFloat w = MAX(1, round(image.width * scale)), h = MAX(1, round(image.height * scale));
        NSRect frame = NSMakeRect(floor(NSMidX(inside)-w/2), floor(NSMidY(inside)-h/2), w, h);
        [NSGraphicsContext saveGraphicsState];
        NSGraphicsContext.currentContext.imageInterpolation = NSImageInterpolationHigh;
        [_preview drawInRect:frame fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
            fraction:1 respectFlipped:YES hints:nil];
        [NSGraphicsContext restoreGraphicsState];
        return;
    }
    if (link) {
        _previewMaximum = _previewOffset = 0;
        [NSGraphicsContext saveGraphicsState];
        NSRectClip(inside);
        [link drawWithRect:inside options:NSStringDrawingUsesLineFragmentOrigin |
            NSStringDrawingUsesFontLeading context:nil];
        [NSGraphicsContext restoreGraphicsState];
        return;
    }
    if (self.tableFits) [self drawTableInside:inside];
    else [self drawTextPreview:item inside:inside];
}

- (NSString *)actionLabelForSlot:(NSUInteger)slot {
    switch ([self rowAction:slot]) {
        case ECQuickRowPin: return _english ? @"Pin" : @"贴图";
        case ECQuickRowLink: return _english ? @"Open" : @"打开网址";
        case ECQuickRowReveal: return _english ? @"Reveal" : @"定位文件";
        default: return nil;
    }
}

- (NSString *)footerKeys:(BOOL)compact {
    if (_actionSlot) return _english ? @"Esc Cancel" : @"Esc 取消";
    if (!_paste) {
        if (_items.count == 1) return _english ? @"Right-click to cancel" : @"右键取消";
        return _english ? @"Scroll list to select     Right-click to cancel" : @"滚动列表选择     右键取消";
    }
    NSMutableArray *parts = [NSMutableArray array];
    for (NSUInteger slot = 1; slot <= 2; ++slot) {
        NSString *action = [self actionLabelForSlot:slot];
        if (action) [parts addObject:[NSString stringWithFormat:@"%@ %@", actionLabel(_actionKeys[3+slot]), action]];
    }
    if (_items.count > 1) {
        NSString *previous = actionLabel(_actionKeys[2]);
        NSString *next = actionLabel(_actionKeys[3]);
        [parts addObject:[NSString stringWithFormat:@"↑%@ ↓%@%@", previous, next,
            compact ? @"" : (_english ? @" Select" : @" 选择")]];
    }
    if (_queueNext && _selected && !compact)
        [parts addObject:_english ? @"Queue stays in place" : @"队列不前进"];
    if (_queueNext) [parts addObject:_english ? @"Esc Cancel queue" : @"Esc 取消队列"];
    else [parts addObject:_english ? @"Esc Cancel" : @"Esc 取消"];
    if (_canArm) [parts addObject:[actionLabel(_actionKeys[1]) stringByAppendingString:_english ? @" Queue" : @" 连续粘贴"]];
    if (_canDelete) [parts addObject:[actionLabel(_actionKeys[0]) stringByAppendingString:_english ? @" Delete" : @" 删除"]];
    return [parts componentsJoinedByString:compact ? @"  " : @"    "];
}

- (NSString *)primaryHint {
    if (_actionSlot) {
        NSString *action = [self actionLabelForSlot:_actionSlot];
        if (!action) return _english ? @"Action unavailable" : @"操作已失效";
        return [(_english ? @"Release ⌥ to " : @"松开 ⌥ ") stringByAppendingString:_english ? action.lowercaseString : action];
    }
    if (_queueNext && _selected) return _english ? @"Release ⌥ to paste once" : @"松开 ⌥ 仅粘贴此项";
    if (_queueNext) return _english ? @"Release ⌥ for next" : @"松开 ⌥ 粘贴下一项";
    return _paste ? (_english ? @"Release ⌥ to paste" : @"松开 ⌥ 粘贴") :
                    (_english ? @"Click an item to copy" : @"单击条目复制");
}

- (void)drawFooter:(NSRect)area {
    BOOL narrow = area.size.height > 50;
    NSString *main = self.primaryHint;
    NSRect leading = NSMakeRect(16, NSMinY(area), narrow ? area.size.width - 32 : 168, narrow ? 30 : 42);
    NSRect trailing = NSMakeRect(narrow ? 16 : 186, NSMinY(area) + (narrow ? 27 : 0),
                                area.size.width - (narrow ? 32 : 202), narrow ? 28 : 42);
    drawLine(main, leading, [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold],
             NSColor.labelColor, NSTextAlignmentLeft);
    NSFont *font = [NSFont systemFontOfSize:narrow ? 11 : 12];
    NSString *keys = [self footerKeys:NO];
    if ([keys sizeWithAttributes:@{NSFontAttributeName:font}].width > NSWidth(trailing))
        keys = [self footerKeys:YES];
    drawLine(keys, trailing, font, NSColor.secondaryLabelColor,
             narrow ? NSTextAlignmentLeft : NSTextAlignmentRight);
}

- (void)drawRect:(NSRect)dirty {
    NSRect bounds = self.bounds;
    CGFloat width = bounds.size.width, split = self.split;
    CGFloat hairline = 1 / MAX(1, self.window.backingScaleFactor);
    fillRound(bounds, 15, NSColor.windowBackgroundColor);
    NSBezierPath *border = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(bounds, hairline/2, hairline/2)
        xRadius:15 yRadius:15];
    [NSColor.separatorColor setStroke];
    border.lineWidth = hairline;
    [border stroke];
    NSString *mode = _queueNext ? (_english ? @"Paste Queue" : @"连续粘贴") :
                     _paste ? (_english ? @"Quick Paste" : @"便捷粘贴") :
                              (_english ? @"Quick Copy" : @"便捷复制");
    drawLine(mode, NSMakeRect(17, 0, split - 86, 44),
             [NSFont systemFontOfSize:14 weight:NSFontWeightSemibold], NSColor.labelColor, NSTextAlignmentLeft);
    NSInteger start = _queueNext ? (NSInteger)_queueNext : 1;
    NSString *count = [NSString stringWithFormat:@"%ld / %ld", (long)(start + _selected),
                       (long)(start + _items.count - 1)];
    drawLine(count, NSMakeRect(split - 78, 0, 63, 44),
             [NSFont monospacedDigitSystemFontOfSize:11 weight:NSFontWeightMedium],
             NSColor.secondaryLabelColor, NSTextAlignmentRight);
    CGFloat footer = footerHeight(width);
    CGFloat bottom = bounds.size.height - footer;
    NSRect area = self.previewRect;
    NSAttributedString *link = [self linkFitting:area];
    NSString *kind = link ? @"link" : _items[_selected][@"kind"];
    BOOL showKind = !(self.compactFiles && self.fileRow);
    if (showKind) drawSymbol(self.tableFits ? @"tablecells" : kindSymbol(kind), NSMakeRect(split + 16, 14, 16, 16), NSColor.controlAccentColor);
    CGFloat titleWidth = width - split - 84;
    if (self.revealRow) {
        NSRect button = self.revealRect;
        titleWidth -= NSWidth(button) + 8;
        NSColor *tint = NSColor.controlAccentColor;
        fillRound(button, 13, [tint colorWithAlphaComponent:_revealHovered ? .24 : .12]);
        if (!self.compactFiles) {
            drawSymbol(@"folder", NSMakeRect(NSMinX(button)+8,15,14,14), tint);
            button.origin.x += 21;
            button.size.width -= 23;
        }
        drawLine(_english ? @"Reveal" : @"定位", button,
                 [NSFont systemFontOfSize:12 weight:NSFontWeightMedium], tint, NSTextAlignmentCenter);
    }
    if (self.fileRow) {
        NSRect button = self.fileRect;
        titleWidth -= NSWidth(button) + 8;
        NSColor *tint = NSColor.controlAccentColor;
        fillRound(button, 13, [tint colorWithAlphaComponent:_pinHovered ? .24 : .12]);
        if (!self.compactFiles) {
            drawSymbol(_fileExpanded ? @"chevron.up" : @"photo", NSMakeRect(NSMinX(button)+8,15,14,14), tint);
            button.origin.x += 24;
            button.size.width -= 30;
        }
        NSString *action = _fileExpanded ? (_english ? @"Hide" : @"收起") :
                                            (_english ? @"Preview" : @"预览图片");
        drawLine(action, button,
                 [NSFont systemFontOfSize:12 weight:NSFontWeightMedium], tint, NSTextAlignmentCenter);
    } else if (self.canPin || link) {
        NSRect pin = self.pinRect;
        titleWidth -= 68;
        NSColor *tint = NSColor.controlAccentColor;
        fillRound(pin, 13, [tint colorWithAlphaComponent:_pinHovered ? .24 : .12]);
        drawSymbol(link ? @"arrow.up.right" : @"pin", NSMakeRect(pin.origin.x + 7, 15, 14, 14), tint);
        NSString *action = link ? (_english ? @"Open" : @"打开") : (_english ? @"Pin" : @"贴图");
        drawLine(action, NSMakeRect(pin.origin.x + 22, 9, 34, 26),
                 [NSFont systemFontOfSize:12 weight:NSFontWeightMedium], tint, NSTextAlignmentCenter);
    }
    NSString *heading = self.tableFits ? [NSString stringWithFormat:@"%@ · %lu × %lu",
        _english ? @"Table" : @"表格", (unsigned long)_previewTable.count,
        (unsigned long)_previewTable.firstObject.count] : previewHeading(_items[_selected], link != nil, _english);
    if (_animatedSource)
        heading = _gifFrames.count > 1 ? @"GIF" : (_english ? @"GIF · First frame" : @"GIF · 首帧");
    if (_pageText)
        heading = _pages > 1 ? (_english ? @"Paged text" : @"分页预览") : (_english ? @"Full text" : @"全文");
    if (_items[_selected][@"swatch"]) heading = _english ? @"Color" : @"颜色";
    if (titleWidth >= 28)
        drawLine(heading, NSMakeRect(split + 40, 0, titleWidth, 44),
                 [NSFont systemFontOfSize:13 weight:NSFontWeightMedium], NSColor.secondaryLabelColor, NSTextAlignmentLeft);
    NSRect close = self.closeRect;
    fillRound(close, 13, [NSColor.labelColor colorWithAlphaComponent:_closeHovered ? .15 : .07]);
    drawSymbol(@"xmark", NSInsetRect(close, 7, 7), NSColor.labelColor);
    [NSColor.separatorColor setFill];
    NSRectFill(NSMakeRect(1, 43, width-2, hairline));
    NSRectFill(NSMakeRect(split, 44, hairline, bottom-44));
    NSRectFill(NSMakeRect(1, bottom, width-2, hairline));
    NSInteger last = MIN((NSInteger)_items.count, _first + _visibleRows);
    for (NSInteger i = _first; i < last; ++i) [self drawRow:i];
    if (_visibleRows < (NSInteger)_items.count) {
        CGFloat height = rowHeight * _visibleRows;
        CGFloat thumb = MAX(22, floor(height * _visibleRows / _items.count));
        CGFloat top = floor((height - thumb) * _first / ((NSInteger)_items.count - _visibleRows));
        fillRound(NSMakeRect(split - 5, rowsTop + top, 3, thumb), 1.5, NSColor.tertiaryLabelColor);
    }
    [self drawPreview:area link:link];
    if (NSContainsRect(dirty, area)) _pagerPainted = _pages > 1;
    if (NSContainsRect(dirty, area) && NSContainsRect(dirty, self.pinRect) &&
        (!self.fileRow || NSContainsRect(dirty, self.fileRect)) &&
        (!self.revealRow || NSContainsRect(dirty, self.revealRect))) {
        _revealPainted = self.revealRow;
        _linkPainted = link != nil;
        _filePainted = self.fileRow;
        // A full redraw of the loading placeholder doesn't authorize the
        // subsequent asynchronous image. Only that result's own paint does.
        _imagePainted = self.imageRow && (_preview || _unavailable);
        _staleAction = NO;
    }
    [self drawFooter:NSMakeRect(0, bottom, width, footer)];
}
@end

void ec_quick_panel_disable_pin(uint64_t session) {
    if (!NSThread.isMainThread) return;
    ECQuickSurface *view = surface();
    if (!view.allowPin || (session && view.session != session)) return;
    if (view.canPin) {
        // Consume any click on the old button until the title is repainted.
        view.staleAction = YES;
        view.pinHovered = NO;
        view.needsDisplay = YES;
    }
    view.allowPin = NO;
}

// Rust supplies a reduced, static PNG, never a filename. Recheck size and
// image type here before asking ImageIO to materialize any pixels.
static CGImageRef decodePreview(NSData *data) CF_RETURNS_RETAINED;
static CGImageRef decodePreview(NSData *data) {
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
    if (!source) return NULL;
    CGImageRef result = NULL;
    CFStringRef type = CGImageSourceGetType(source);
    if (type && CFEqual(type, CFSTR("public.png")) && CGImageSourceGetCount(source) == 1 &&
        CGImageSourceGetStatus(source) == kCGImageStatusComplete) {
        NSDictionary *info = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
        NSUInteger w = [info[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntegerValue];
        NSUInteger h = [info[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntegerValue];
        if (w && h && w <= 640 && h <= 640) {
            NSDictionary *options = @{(__bridge NSString *)kCGImageSourceShouldCacheImmediately:@YES};
            result = CGImageSourceCreateImageAtIndex(source, 0, (__bridge CFDictionaryRef)options);
            if (result && (CGImageGetWidth(result) != w || CGImageGetHeight(result) != h ||
                           CGImageSourceGetStatusAtIndex(source, 0) != kCGImageStatusComplete)) {
                CGImageRelease(result);
                result = NULL;
            }
        }
    }
    CFRelease(source);
    return result;
}

// Bound work during rapid navigation to one decode and the latest pending
// payload. Apart from the actual ImageIO job, all state lives on the main thread.
static BOOL decoding;
static dispatch_queue_t imageQueue;

static void nextPreview(void) {
    ECQuickSurface *view = surface();
    if (decoding || !view.pendingImage) return;
    if (!imageQueue) imageQueue = dispatch_queue_create("cc.alinko.eaclip.quick-preview", DISPATCH_QUEUE_SERIAL);
    NSData *data = view.pendingImage;
    view.pendingImage = nil;
    uint64_t revision = view.imageRevision;
    NSInteger index = view.selected;
    __weak ECQuickSurface *owner = view;
    decoding = YES;
    dispatch_async(imageQueue, ^{
        @autoreleasepool {
            id image = CFBridgingRelease(decodePreview(data));
            dispatch_async(dispatch_get_main_queue(), ^{
                decoding = NO;
                ECQuickSurface *current = surface();
                if (current && owner == current && current.selected == index &&
                    current.imageRevision == revision) {
                    CGImageRef cg = (__bridge CGImageRef)image;
                    current.preview = cg ? [[NSImage alloc] initWithCGImage:cg
                        size:NSMakeSize(CGImageGetWidth(cg), CGImageGetHeight(cg))] : nil;
                    current.unavailable = current.preview == nil;
                    current.needsDisplay = YES;
                }
                nextPreview();
            });
        }
    });
}

void ec_quick_panel_language(uint64_t session, bool english) {
    if (!NSThread.isMainThread) return;
    ECQuickSurface *view = surface();
    if (!view || session != view.session || view.english == english) return;
    view.english = english;
    view.previewStorage = nil;
    view.needsDisplay = YES;
}

bool ec_quick_panel_select(uint64_t session, uint32_t index) {
    if (!NSThread.isMainThread) return false;
    ECQuickSurface *view = surface();
    if (!view || session != view.session || index >= view.items.count) return false;
    [view resetPointer];
    [view selectRow:index];
    return true;
}

uint32_t ec_quick_panel_action(uint64_t session, uint32_t index, uint32_t slot, bool arm) {
    if (!NSThread.isMainThread) return 0;
    ECQuickSurface *view = surface();
    if (!view || session != view.session || index != view.selected ||
        ((!arm || view.actionSlot) && view.actionSlot != slot)) return 0;
    uint32_t action = [view rowAction:slot];
    if (action && arm && !view.actionSlot) {
        view.actionSlot = slot;
        view.needsDisplay = YES;
    }
    return action;
}

bool ec_quick_panel_contains_pointer(uint64_t session) {
    if (!NSThread.isMainThread || !activePanel || surface().session != session) return false;
    return activePanel.visible && NSPointInRect(NSEvent.mouseLocation, activePanel.frame);
}

void ec_quick_panel_text(uint64_t session, uint32_t index, size_t page, size_t pages,
                         const uint8_t *text, size_t len, ECQuickPageRequest request) {
    if (!NSThread.isMainThread) return;
    ECQuickSurface *view = surface();
    if (!view || session != view.session || index != view.selected) return;
    NSDictionary *item = view.items[index];
    if (![item[@"previewTruncated"] boolValue] || [item[@"canOpen"] boolValue] ||
        ![@[@"text",@"link",@"html"] containsObject:item[@"kind"]]) return;
    if (view.loadingPage ? view.requestedPage != page : (page != 0 || view.pageText != nil)) return;

    // One plain-text page. No HTML parsing, link handling, files or changes
    // to the immutable chooser rows. Reject a reply for a different prefix.
    NSString *body = text && len && len <= 8192 * 4 && !memchr(text,0,len)
        ? [[NSString alloc] initWithBytes:text length:len encoding:NSUTF8StringEncoding] : nil;
    BOOL valid = pages && page < pages && (pages == 1 || request) &&
        (!view.pages || pages == view.pages) && validString(body,8192) &&
        (page == pages-1 || !validString(body,8191));
    if (valid && page == 0) {
        NSString *prefix = item[@"preview"];
        valid = [prefix hasSuffix:@"…"] && !validString(prefix,4094) &&
            !validString(body,4095) && body.length >= prefix.length-1 &&
            [body compare:[prefix substringToIndex:prefix.length-1] options:NSLiteralSearch
                    range:NSMakeRange(0,prefix.length-1)] == NSOrderedSame;
    }
    if (!valid) {
        [view clearPage];
        view.needsDisplay = YES;
        return;
    }
    // A reader may have already started scrolling the first 4095 characters.
    if (view.page != page) view.previewOffset = view.previewMaximum = 0;
    view.page = page;
    view.pages = pages;
    view.loadingPage = NO;
    view.pagerPainted = NO;
    view.requestPage = request;
    view.pageText = body;
    view.previewStorage = nil;
    view.needsDisplay = YES;
}

void ec_quick_panel_rich(uint64_t session, uint32_t index, const uint8_t *runs, size_t len) {
    if (!NSThread.isMainThread) return;
    ECQuickSurface *view = surface();
    if (!view || session != view.session || index != view.selected ||
        ![view.items[index][@"kind"] isEqual:@"html"] ||
        [view.items[index][@"previewTruncated"] boolValue]) return;
    // ECI1 + little-endian JSON length + JSON + consecutive RGBA planes.
    // Plain runs and tables continue to use just the bounded JSON form.
    const uint8_t *pixels = NULL;
    size_t remaining = 0;
    if (runs && len >= 8 && memcmp(runs,"ECI1",4) == 0) {
        uint32_t n;
        memcpy(&n, runs+4, sizeof(n));
        n = CFSwapInt32LittleToHost(n);
        runs += 8;
        if (n && n <= 64*1024 && n < len-8 && len-8-n <= 4*320*240*4) {
            pixels = runs+n;
            remaining = len-8-n;
            len = n;
        } else {
            len = 0;
        }
    }
    id data = richJSON(runs, len);
    view.richText = richPreview(data, pixels, remaining, NSWidth(view.previewRect)-28);
    view.previewTable = pixels ? nil : richTable(data, view.items[index][@"preview"]);
    view.rowHeights = nil;
    view.previewStorage = nil;
    view.needsDisplay = YES;
}

void ec_quick_panel_image(uint64_t session, uint32_t index, const uint8_t *png, size_t len) {
    if (!NSThread.isMainThread) return;
    ECQuickSurface *view = surface();
    if (!view || session != view.session || index != view.selected ||
        ![view.items[index][@"kind"] isEqualToString:@"image"]) return;
    [view clearImage];
    view.unavailable = !png || !len || len > 3 * 1024 * 1024;
    if (!view.unavailable) {
        view.pendingImage = [NSData dataWithBytes:png length:len];
        nextPreview();
    }
    view.needsDisplay = YES;
}

static NSImage *rgbaImage(uint32_t width, uint32_t height, const uint8_t *rgba, size_t len, uint32_t cap) {
    if (!rgba || !width || !height || width > cap || height > cap || len != width * height * 4) return nil;
    NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
        pixelsWide:width pixelsHigh:height bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
        colorSpaceName:NSDeviceRGBColorSpace bitmapFormat:NSBitmapFormatAlphaNonpremultiplied
        bytesPerRow:width * 4 bitsPerPixel:32];
    if (!bitmap.bitmapData || bitmap.bytesPerRow != width * 4) return nil;
    memcpy(bitmap.bitmapData, rgba, len);
    NSImage *image = [[NSImage alloc] initWithSize:NSMakeSize(width,height)];
    [image addRepresentation:bitmap];
    return image;
}

uint64_t ec_quick_panel_rows(uint64_t session, uint32_t *first, uint16_t *visible, uint16_t *loaded) {
    if (!NSThread.isMainThread || !first || !visible || !loaded) return 0;
    ECQuickSurface *view = surface();
    if (!view || view.session != session || view.first < 0 || view.visibleRows > 9 ||
        view.visibleRows <= 0 || view.first >= (NSInteger)view.items.count) return 0;
    *first = (uint32_t)view.first;
    *visible = *loaded = 0;
    NSInteger end = MIN(view.first + view.visibleRows, (NSInteger)view.items.count);
    for (NSInteger i = view.first; i < end; ++i) {
        if (![view.items[i][@"rowImage"] boolValue]) continue;
        uint16_t bit = (uint16_t)(1u << (i - view.first));
        *visible |= bit;
        if (view.rowImages[@(i)]) *loaded |= bit;
    }
    return view.rowRevision;
}

bool ec_quick_panel_row(uint64_t session, uint64_t revision, uint32_t index,
                        uint32_t width, uint32_t height, const uint8_t *rgba, size_t len) {
    if (!NSThread.isMainThread || !revision) return false;
    ECQuickSurface *view = surface();
    if (!view || session != view.session || revision != view.rowRevision ||
        index >= view.items.count || index < view.first || index >= view.first + view.visibleRows ||
        ![view.items[index][@"rowImage"] boolValue]) return false;
    if (!rgba && !len && !width && !height) {
        [view.rowImages removeObjectForKey:@(index)];
    } else {
        NSImage *image = rgbaImage(width, height, rgba, len, 64);
        if (!image) return false;
        view.rowImages[@(index)] = image;
    }
    [view setNeedsDisplayInRect:[view rowRect:index]];
    return true;
}

void ec_quick_panel_file(uint64_t session, uint32_t index, size_t page, uint32_t width, uint32_t height,
                         const uint8_t *rgba, size_t len, ECQuickPageRequest request) {
    if (!NSThread.isMainThread) return;
    ECQuickSurface *view = surface();
    if (!view || session != view.session || index != view.selected ||
        !view.fileRow || !view.fileExpanded) return;
    NSUInteger pages = MAX(1u, [view.items[index][@"filePages"] count]);
    if (page >= pages || (pages > 1 && !request) ||
        page != (view.loadingPage ? view.requestedPage : view.page)) return;
    [view clearImage];
    view.page = page;
    view.pages = pages;
    view.loadingPage = view.pagerPainted = NO;
    view.requestPage = request;
    view.preview = rgbaImage(width, height, rgba, len, 640);
    view.unavailable = !view.preview;
    view.needsDisplay = YES;
}

// The descriptors are borrowed only for this call. Each provider retains
// the immutable Rust allocation until its last Core Graphics user is gone.
typedef struct {
    const uint8_t *bgra;
    size_t bytes;
    uint32_t delayMs;
} ECQuickGifFrame;

static NSImage *gifImage(const ECQuickGifFrame *frame, uint32_t width, uint32_t height,
                         CGColorSpaceRef space, void *owner, void (*retainOwner)(void *),
                         CGDataProviderReleaseDataCallback releaseOwner) {
    retainOwner(owner);
    CGDataProviderRef provider = CGDataProviderCreateWithData(owner, frame->bgra, frame->bytes, releaseOwner);
    if (!provider) {
        releaseOwner(owner, frame->bgra, frame->bytes);
        return nil;
    }
    CGBitmapInfo format = kCGBitmapByteOrder32Little | (CGBitmapInfo)kCGImageAlphaPremultipliedFirst;
    CGImageRef cg = CGImageCreate(width, height, 8, 32, width * 4, space, format, provider,
                                  NULL, true, kCGRenderingIntentDefault);
    CGDataProviderRelease(provider);
    if (!cg) return nil;
    NSImage *image = [[NSImage alloc] initWithCGImage:cg size:NSMakeSize(width,height)];
    CGImageRelease(cg);
    return image;
}

void ec_quick_panel_gif(uint64_t session, uint32_t index, uint32_t width, uint32_t height,
                        const ECQuickGifFrame *frames, size_t count, size_t sourceFrames,
                        void *owner, void (*retainOwner)(void *),
                        CGDataProviderReleaseDataCallback releaseOwner) {
    if (!NSThread.isMainThread) return;
    ECQuickSurface *view = surface();
    if (!view || session != view.session || index != view.selected ||
        ![view.items[index][@"kind"] isEqual:@"image"]) return;
    [view clearImage];
    view.unavailable = YES;
    view.needsDisplay = YES;
    if (!frames || !owner || !retainOwner || !releaseOwner ||
        !width || !height || width > 640 || height > 640 || !count || count > 60 ||
        sourceFrames < count || sourceFrames > 1024 || (count > 1 && count != sourceFrames) ||
        (size_t)width * height * 4 * count > 12 * 1024 * 1024) return;
    for (size_t i = 0; i < count; ++i) {
        if (!frames[i].bgra || frames[i].bytes != (size_t)width * height * 4 ||
            frames[i].delayMs < 20 || frames[i].delayMs > 655350) return;
    }
    @autoreleasepool {
        NSMutableArray *images = [NSMutableArray arrayWithCapacity:count];
        NSMutableArray *ends = [NSMutableArray arrayWithCapacity:count];
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if (!space) return;
        NSTimeInterval elapsed = 0;
        for (size_t i = 0; i < count; ++i) {
            NSImage *image = gifImage(&frames[i], width, height, space, owner, retainOwner, releaseOwner);
            if (!image) break;
            elapsed += frames[i].delayMs / 1000.;
            [ends addObject:@(elapsed)];
            [images addObject:image];
        }
        CGColorSpaceRelease(space);
        if (images.count != count) return;
        view.animatedSource = sourceFrames > 1;
        view.preview = images.firstObject;
        view.unavailable = NO;
        if (count > 1) {
            view.gifFrames = images;
            view.gifEnds = ends;
            view.gifStart = NSProcessInfo.processInfo.systemUptime;
            [view advanceGifAt:view.gifStart];
        }
    }
}

void ec_quick_panel_close(uint64_t session) {
    if (!NSThread.isMainThread || !activePanel || surface().session != session) return;
    ECQuickPanel *retired = activePanel;
    activePanel = nil;
    ECQuickSurface *view = (ECQuickSurface *)retired.contentView;
    view.callback = NULL;
    [view.rowImages removeAllObjects];
    [view clearImage];
    view.richText = nil;
    view.previewTable = nil;
    view.rowHeights = nil;
    [view clearPage];
    [retired orderOut:nil];
    [retired close];
}

bool ec_quick_panel_show(uint64_t session, const uint8_t *json, size_t len,
                         bool english, bool paste, ECQuickPanelEvent event) {
    if (!NSThread.isMainThread || !event) return false;
    @autoreleasepool {
        NSDictionary *model = readModel(json, len);
        if (!model || (!paste && model[@"queueNext"])) return false;
        NSInteger selected = [model[@"selected"] integerValue];
        NSArray *items = model[@"items"];
        NSPoint pointer = NSEvent.mouseLocation;
        NSScreen *screen = NSScreen.mainScreen ?: NSScreen.screens.firstObject;
        for (NSScreen *candidate in NSScreen.screens) {
            if (NSPointInRect(pointer, candidate.frame)) { screen = candidate; break; }
        }
        if (!screen) return false;
        NSInteger first, rows;
        NSRect frame = panelFrame(usableArea(screen), pointer, items.count, selected, &first, &rows);
        if (NSIsEmptyRect(frame)) return false;
        ECQuickPanel *panel = [[ECQuickPanel alloc] initWithContentRect:frame
            styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
            backing:NSBackingStoreBuffered defer:NO screen:screen];
        if (!panel) return false;
        panel.releasedWhenClosed = NO;
        panel.hidesOnDeactivate = NO;
        panel.becomesKeyOnlyIfNeeded = YES;
        panel.acceptsMouseMovedEvents = YES;
        panel.opaque = NO;
        panel.backgroundColor = NSColor.clearColor;
        panel.hasShadow = YES;
        panel.animationBehavior = NSWindowAnimationBehaviorNone;
        panel.level = NSPopUpMenuWindowLevel;
        panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
        ECQuickSurface *view = [[ECQuickSurface alloc] initWithFrame:NSMakeRect(0, 0, frame.size.width, frame.size.height)];
        view.session = session;
        view.items = items;
        view.queueNext = [model[@"queueNext"] unsignedIntegerValue];
        view.rowRevision = 1;
        view.rowImages = [NSMutableDictionary dictionary];
        view.english = english;
        view.paste = paste;
        view.actionKeys = model[@"actionKeys"] ?: @[@68, @70, @81, @40];
        view.canArm = paste && [model[@"canArm"] boolValue];
        view.canDelete = paste && [model[@"canDelete"] boolValue];
        view.allowPin = [model[@"canPin"] boolValue];
        view.visibleRows = rows;
        view.first = first;
        view.selected = selected;
        view.pressed = noHit;
        panel.contentView = view;
        // initWithContentRect:...screen: takes screen-relative coordinates.
        // Explicit positioning here uses the global visible-frame coordinates.
        [panel setFrame:frame display:NO];
        if (activePanel) ec_quick_panel_close(surface().session);
        activePanel = panel;
#ifndef EACLIP_QUICK_PANEL_SMOKE
        [panel orderFrontRegardless];
        if (!panel.visible || activePanel != panel) {
            if (activePanel == panel) ec_quick_panel_close(session);
            return false;
        }
#endif
        [view resetPointer];
        view.callback = event;
        return true;
    }
}

#ifdef EACLIP_QUICK_PANEL_SMOKE
// Standalone AppKit checks. The test panel is never ordered in and all data,
// including the PNG, is generated in memory.
#include <stdio.h>

static uint64_t testSession;
static uint32_t testCount, testAction, testIndex;
static NSData *testModel;

static void fixtureEvent(uint64_t session, uint32_t action, uint32_t index) {
    ++testCount;
    testSession = session;
    testAction = action;
    testIndex = index;
    if (action != ECQuickPanelChanged && action != ECQuickPanelPreviewFile &&
        action != ECQuickPanelHideFile && !(session == 55 && action == ECQuickPanelConfirm)) {
        ec_quick_panel_close(session);
        if (session == 51 && action == ECQuickPanelConfirm) {
            ec_quick_panel_show(52, testModel.bytes, testModel.length, false, false, fixtureEvent);
        }
    }
}

static NSPoint fixturePoint(NSRect rect) { return NSMakePoint(NSMidX(rect), NSMidY(rect)); }

static NSBitmapImageRep *testBitmap(NSInteger width, NSInteger height) {
    return [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:width pixelsHigh:height
        bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
        bytesPerRow:width * 4 bitsPerPixel:32];
}

static NSMutableData *testPNG(NSInteger width) {
    NSBitmapImageRep *bitmap = testBitmap(width, 3);
    if (!bitmap.bitmapData) return nil;
    memset(bitmap.bitmapData, 0xff, bitmap.bytesPerRow * bitmap.pixelsHigh);
    return [[bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}] mutableCopy];
}

static BOOL waitForPreview(void) {
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:5];
    while (decoding && deadline.timeIntervalSinceNow > 0) {
        [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.01]];
    }
    return !decoding;
}

static NSBitmapImageRep *paintRegion(ECQuickSurface *view, NSAppearanceName appearance, NSRect dirty) {
    NSBitmapImageRep *bitmap = testBitmap((NSInteger)NSWidth(view.bounds), (NSInteger)NSHeight(view.bounds));
    NSGraphicsContext *context = [NSGraphicsContext graphicsContextWithBitmapImageRep:bitmap];
    if (!context) return nil;
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext = context;
    [[NSAppearance appearanceNamed:appearance] performAsCurrentDrawingAppearance:^{
        NSRectClip(dirty);
        [view drawRect:dirty];
    }];
    [NSGraphicsContext restoreGraphicsState];
    return bitmap;
}

static NSBitmapImageRep *paintBitmap(ECQuickSurface *view, NSAppearanceName appearance) {
    return paintRegion(view,appearance,view.bounds);
}

static BOOL paintFixture(ECQuickSurface *view, NSAppearanceName appearance) {
    return paintBitmap(view, appearance) != nil;
}

#define CHECK(x) do { if (!(x)) { fprintf(stderr,"Quick panel failure on line %d\n",__LINE__); return 1; } } while (0)

// Sample the middle column of the left image box in the actual rasterized
// panel. Scanning the column works with either bitmap coordinate origin.
static NSInteger greenThumbPixels(NSBitmapImageRep *bitmap) {
    NSInteger count = 0;
    for (NSInteger y = 0; y < bitmap.pixelsHigh; ++y) {
        NSColor *pixel = [[bitmap colorAtX:69 y:y] colorUsingColorSpace:NSColorSpace.deviceRGBColorSpace];
        if (pixel.greenComponent > .75 && pixel.redComponent < .25 && pixel.blueComponent < .35)
            ++count;
    }
    return count;
}

static int checkRowImages(void) {
    NSDictionary *picture = @{@"kind":@"image", @"title":@"", @"preview":@"", @"pinned":@NO, @"rowImage":@YES};
    NSDictionary *masked = @{@"kind":@"masked", @"title":@"", @"preview":@"", @"pinned":@NO};
    NSDictionary *file = @{@"kind":@"file", @"title":@"青屿.png", @"preview":@"青屿.png\n图例.pdf",
                           @"pinned":@NO, @"fileCount":@2};
    NSDictionary *denied = @{@"kind":@"image", @"title":@"", @"preview":@"", @"pinned":@NO, @"rowImage":@NO};
    NSDictionary *empty = @{@"kind":@"text", @"title":@"", @"preview":@"", @"pinned":@NO};
    CHECK([rowTitle(file,NO) hasPrefix:@"2 个文件"] && [rowTitle(file,YES) hasPrefix:@"2 files"]);
    CHECK(rowTitle(empty,YES).length && rowTitle(empty,NO).length);
    for (NSDictionary *other in @[masked, file, empty]) {
        NSMutableDictionary *forged = [other mutableCopy];
        forged[@"rowImage"] = @YES;
        NSData *bad = [NSJSONSerialization dataWithJSONObject:@{@"selected":@0, @"items":@[forged]}
            options:0 error:NULL];
        CHECK(!readModel(bad.bytes,bad.length));
    }
    NSMutableArray *items = [@[picture, masked, file, denied, empty] mutableCopy];
    while (items.count < 14) [items addObject:picture];
    NSData *data = [NSJSONSerialization dataWithJSONObject:@{@"selected":@0, @"items":items}
        options:0 error:NULL];
    uint8_t rgba[4*4*4];
    for (int i = 0; i < 16; ++i) {
        rgba[i*4] = 10; rgba[i*4+1] = 244; rgba[i*4+2] = 42; rgba[i*4+3] = 255;
    }
    NSWindow *key = NSApp.keyWindow;
    for (int mode = 0; mode < 2; ++mode) @autoreleasepool {
        uint64_t session = 301 + mode;
        CHECK(ec_quick_panel_show(session,data.bytes,data.length,true,mode != 0,fixtureEvent));
        ECQuickSurface *view = surface();
        uint32_t first = 99;
        uint16_t visible = 0, loaded = 0;
        uint64_t revision = ec_quick_panel_rows(session,&first,&visible,&loaded);
        CHECK(revision && first == 0 && (visible & 31) == 1 && !loaded && !(visible >> 9));
        for (int index = 1; index <= 4; ++index)
            CHECK(!ec_quick_panel_row(session,revision,index,4,4,rgba,sizeof(rgba)));
        CHECK(!ec_quick_panel_row(session,revision,13,4,4,rgba,sizeof(rgba)));
        CHECK(!ec_quick_panel_row(session,revision,0,65,1,rgba,sizeof(rgba)));
        CHECK(!ec_quick_panel_row(session,revision,0,4,4,rgba,sizeof(rgba)-1));
        CHECK(!ec_quick_panel_row(session-1,revision,0,4,4,rgba,sizeof(rgba)));
        NSInteger baseline = greenThumbPixels(paintBitmap(view,NSAppearanceNameAqua));
        CHECK(ec_quick_panel_row(session,revision,0,4,4,rgba,sizeof(rgba)));
        CHECK(greenThumbPixels(paintBitmap(view,NSAppearanceNameAqua)) >= baseline + 16);
        CHECK(ec_quick_panel_rows(session,&first,&visible,&loaded) == revision && loaded == 1);
        ec_quick_panel_language(session,false);
        CHECK(greenThumbPixels(paintBitmap(view,NSAppearanceNameDarkAqua)) >= 16);
        CHECK(view.rowImages.count == 1 && !view.preview && !view.canPin);
        uint32_t calls = testCount;
        [view wheel:1 precise:NO point:fixturePoint([view rowRect:0])];
        CHECK(view.selected == 13 && view.first > 0 && !view.rowImages.count);
        CHECK(testCount == calls+1 && testAction == ECQuickPanelChanged && testIndex == 13);
        uint64_t moved = ec_quick_panel_rows(session,&first,&visible,&loaded);
        CHECK(moved != revision && first > 0 && (visible & (1u << (13-first))) && !loaded);
        CHECK(ec_quick_panel_row(session,moved,13,4,4,rgba,sizeof(rgba)));
        CHECK(ec_quick_panel_select(session,0) && !view.rowImages.count);
        CHECK(!ec_quick_panel_row(session,revision,0,4,4,rgba,sizeof(rgba)));
        revision = ec_quick_panel_rows(session,&first,&visible,&loaded);
        CHECK(ec_quick_panel_row(session,revision,0,4,4,rgba,sizeof(rgba)));
        CHECK(ec_quick_panel_row(session,revision,0,0,0,NULL,0) && !view.rowImages.count);
        CHECK(ec_quick_panel_row(session,revision,0,4,4,rgba,sizeof(rgba)));
        ec_quick_panel_close(session);
        CHECK(!view.rowImages.count && !ec_quick_panel_row(session,revision,0,4,4,rgba,sizeof(rgba)));
        CHECK(NSApp.keyWindow == key);
    }
    return 0;
}

static int checkRowActions(void) {
    NSDictionary *file = @{@"kind":@"file", @"title":@"青屿.png", @"preview":@"青屿.png",
        @"pinned":@NO, @"canPreviewFile":@YES, @"canReveal":@YES, @"fileCount":@1, @"rowActions":@[@3,@0]};
    NSDictionary *link = @{@"kind":@"link", @"title":@"Site", @"preview":@"https://example.org",
        @"pinned":@NO, @"canOpen":@YES, @"rowActions":@[@0,@2]};
    NSDictionary *image = @{@"kind":@"image", @"title":@"", @"preview":@"", @"pinned":@NO,
        @"rowImage":@NO, @"rowActions":@[@1,@0]};
    NSDictionary *model = @{@"items":@[file, link, image], @"selected":@0, @"canPin":@YES,
        @"actionKeys":@[@68,@70,@81,@40,@80,@79]};
    NSData *data = [NSJSONSerialization dataWithJSONObject:model options:0 error:NULL];
    CHECK(!validActionKeys(@[@68,@70,@81,@40,@68,@79]));
    CHECK(!validActionKeys(@[@68,@70,@81,@40,@49,@79]));
    for (NSDictionary *patch in @[@{@"fileCount":@2}, @{@"preview":@"/demo/青屿.png"},
              @{@"rowActions":@[@1,@2]}, @{@"rowActions":@[@3]}, @{@"rowActions":@[@YES,@0]},
              @{@"canReveal":@NO}, @{@"previewTruncated":@YES}]) {
        NSMutableDictionary *row = [file mutableCopy], *invalid = [model mutableCopy];
        [row addEntriesFromDictionary:patch];
        invalid[@"items"] = @[row];
        NSData *bad = [NSJSONSerialization dataWithJSONObject:invalid options:0 error:NULL];
        CHECK(!readModel(bad.bytes,bad.length));
    }
    uint64_t id = 305;
    unsigned calls = testCount;
    CHECK(ec_quick_panel_show(id,data.bytes,data.length,true,true,fixtureEvent));
    ECQuickSurface *view = surface();
    CHECK(!ec_quick_panel_action(id,0,1,true) && paintFixture(view,NSAppearanceNameAqua));
    CHECK(!NSIntersectsRect(view.revealRect,view.fileRect));
    CHECK([[view footerKeys:NO] containsString:@"P Reveal"] && !ec_quick_panel_action(id,0,2,true));
    CHECK(!ec_quick_panel_action(id,0,1,false) && !ec_quick_panel_action(id+1,0,1,true));
    CHECK(ec_quick_panel_action(id,0,1,true) == ECQuickRowReveal);
    CHECK([view.primaryHint containsString:@"reveal"] && ec_quick_panel_action(id,0,1,false) == ECQuickRowReveal);
    CHECK(ec_quick_panel_select(id,1) && !ec_quick_panel_action(id,0,1,false));
    CHECK(!ec_quick_panel_action(id,1,2,true) && paintFixture(view,NSAppearanceNameDarkAqua));
    CHECK([[view footerKeys:NO] containsString:@"O Open"] && !ec_quick_panel_action(id,1,1,true));
    CHECK(ec_quick_panel_action(id,1,2,true) == ECQuickRowLink);
    ec_quick_panel_language(id,false);
    CHECK([view.primaryHint containsString:@"打开网址"] && ec_quick_panel_action(id,1,2,false) == ECQuickRowLink);
    CHECK(ec_quick_panel_select(id,2) && !ec_quick_panel_action(id,2,1,true));
    NSData *png = testPNG(2);
    ec_quick_panel_image(id,2,png.bytes,png.length);
    CHECK(waitForPreview() && view.preview && paintFixture(view,NSAppearanceNameAqua));
    CHECK(ec_quick_panel_action(id,2,1,true) == ECQuickRowPin);
    ec_quick_panel_disable_pin(id);
    CHECK(!ec_quick_panel_action(id,2,1,false) && testCount == calls);
    ec_quick_panel_close(id);
    for (int paste = 0; paste < 2; ++paste) {
        ++id;
        CHECK(ec_quick_panel_show(id,data.bytes,data.length,false,paste != 0,fixtureEvent));
        view = surface();
        CHECK(paintFixture(view,NSAppearanceNameAqua));
        if (!paste) CHECK(!ec_quick_panel_action(id,0,1,true));
        [view pressAt:fixturePoint(view.revealRect)];
        CHECK(testCount == ++calls && testAction == ECQuickPanelReveal && testIndex == 0 && !surface());
    }
    return 0;
}

static int checkFilePreviews(void) {
    NSDictionary *file = @{@"kind":@"file", @"title":@"青屿.png", @"preview":@"青屿.png",
                            @"pinned":@NO, @"canPreviewFile":@YES};
    NSDictionary *masked = @{@"kind":@"masked", @"title":@"", @"preview":@"", @"pinned":@NO};
    NSDictionary *list = @{@"kind":@"file", @"title":@"a.png", @"preview":@"a.png\nb.png", @"pinned":@NO};
    NSData *data = [NSJSONSerialization dataWithJSONObject:@{@"selected":@0, @"canPin":@YES,
        @"items":@[file, masked, list]} options:0 error:NULL];
    for (NSDictionary *invalid in @[masked, list]) {
        NSMutableDictionary *row = [invalid mutableCopy];
        row[@"canPreviewFile"] = @YES;
        NSData *bad = [NSJSONSerialization dataWithJSONObject:@{@"selected":@0, @"items":@[row]}
            options:0 error:NULL];
        CHECK(!readModel(bad.bytes,bad.length));
    }
    const uint8_t rgba[] = {0,80,255,255, 200,180,50,255};
    NSWindow *key = NSApp.keyWindow;
    for (int mode = 0; mode < 2; ++mode) @autoreleasepool {
        uint64_t session = 101 + mode;
        uint32_t calls = testCount;
        CHECK(ec_quick_panel_show(session,data.bytes,data.length,mode == 0,mode != 0,fixtureEvent));
        ECQuickSurface *view = surface();
        NSPoint button = fixturePoint(view.fileRect);
        CHECK(view.fileRow && !view.fileExpanded && !view.filePainted);
        ec_quick_panel_file(session,0,0,2,1,rgba,sizeof(rgba),NULL);
        CHECK(!view.preview && paintFixture(view,NSAppearanceNameAqua));
        CHECK(testCount == calls && [view hit:button] == fileHit);
        [view pressAt:button];
        [view releaseAt:button];
        CHECK(view.fileExpanded && !view.preview && testCount == ++calls &&
              testAction == ECQuickPanelPreviewFile && testSession == session && testIndex == 0);
        ec_quick_panel_file(session+1,0,0,2,1,rgba,sizeof(rgba),NULL);
        ec_quick_panel_file(session,1,0,2,1,rgba,sizeof(rgba),NULL);
        CHECK(!view.preview && !view.unavailable);
        ec_quick_panel_file(session,0,0,2,1,rgba,sizeof(rgba)-1,NULL);
        CHECK(!view.preview && view.unavailable);
        ec_quick_panel_file(session,0,0,641,1,rgba,sizeof(rgba),NULL);
        CHECK(!view.preview && view.unavailable);
        ec_quick_panel_file(session,0,0,2,1,rgba,sizeof(rgba),NULL);
        CHECK(view.preview && view.preview.size.width == 2 && !view.canPin && !view.unavailable);
        ec_quick_panel_language(session,mode != 0);
        CHECK(paintFixture(view,NSAppearanceNameDarkAqua) && view.fileExpanded && view.preview);
        [view pressAt:button];
        [view releaseAt:button];
        CHECK(testCount == ++calls && testAction == ECQuickPanelHideFile && !view.preview && !view.fileExpanded);
        ec_quick_panel_file(session,0,0,2,1,rgba,sizeof(rgba),NULL);
        CHECK(!view.preview);
        [view pressAt:button];
        CHECK(testCount == ++calls && testAction == ECQuickPanelPreviewFile);
        ec_quick_panel_file(session,0,0,2,1,rgba,sizeof(rgba),NULL);
        CHECK(view.preview);
        ec_quick_panel_file(session,0,0,0,0,NULL,0,NULL);
        CHECK(!view.preview && view.unavailable);
        CHECK(ec_quick_panel_select(session,1) && !view.fileExpanded && !view.unavailable);
        ec_quick_panel_file(session,0,0,2,1,rgba,sizeof(rgba),NULL);
        CHECK(!view.preview && paintFixture(view,NSAppearanceNameAqua) && [view hit:button] == noHit);
        CHECK(ec_quick_panel_select(session,2) && !view.fileRow);
        CHECK(ec_quick_panel_select(session,0) && !view.fileExpanded);
        ec_quick_panel_file(session,0,0,2,1,rgba,sizeof(rgba),NULL);
        CHECK(!view.preview && paintFixture(view,NSAppearanceNameAqua));
        CHECK(ec_quick_panel_select(session,1));
        [view pressAt:button];
        CHECK(testCount == ++calls && testAction == ECQuickPanelCancel && !activePanel && NSApp.keyWindow == key);
    }
    return 0;
}

static unsigned gifRetains, gifReleases;
static void retainFixtureGif(void *owner) {
    (void)owner;
    __atomic_add_fetch(&gifRetains, 1, __ATOMIC_RELAXED);
}
static void releaseFixtureGif(void *owner, const void *pixels, size_t count) {
    (void)owner;
    (void)pixels;
    (void)count;
    __atomic_add_fetch(&gifReleases, 1, __ATOMIC_RELAXED);
}

static int checkAnimatedPreview(void) {
    // Both modes use the same isolated panel, without an input hook or
    // pasteboard. Drive a synthetic clock so this check does not depend on FPS.
    static const uint8_t red[] = {0,0,255,255, 0,0,0,0};
    static const uint8_t blue[] = {255,0,0,255, 90,0,0,90};
    static char owner;
    ECQuickGifFrame frames[8] = {{red,sizeof(red),60}, {blue,sizeof(blue),120}};
    NSWindow *key = NSApp.keyWindow;
    uint32_t calls = testCount;
    for (int mode = 0; mode < 2; ++mode) @autoreleasepool {
        uint64_t session = 71 + mode;
        CHECK(ec_quick_panel_show(session, testModel.bytes, testModel.length, false, mode != 0, fixtureEvent));
        ECQuickSurface *view = surface();
        CHECK(ec_quick_panel_select(session, 1));
        void (^load)(size_t,size_t) = ^(size_t count, size_t total) {
            const ECQuickGifFrame fixture[] = {{red,sizeof(red),60}, {blue,sizeof(blue),120}};
            ec_quick_panel_gif(session, 1, 2, 1, fixture, count, total, &owner, retainFixtureGif, releaseFixtureGif);
        };
        ec_quick_panel_gif(session+1, 1, 2, 1, frames, 2, 2, &owner, retainFixtureGif, releaseFixtureGif);
        ec_quick_panel_gif(session, 2, 2, 1, frames, 2, 2, &owner, retainFixtureGif, releaseFixtureGif);
        CHECK(!view.preview && !view.gifTimer && !view.unavailable);
        ec_quick_panel_gif(session, 1, 640, 640, frames, 8, 8, &owner, retainFixtureGif, releaseFixtureGif);
        CHECK(view.unavailable && !view.canPin);
        frames[1].bytes = 7;
        ec_quick_panel_gif(session, 1, 2, 1, frames, 2, 2, &owner, retainFixtureGif, releaseFixtureGif);
        frames[1].bytes = sizeof(blue);
        CHECK(!view.preview && view.unavailable && !view.gifTimer);
        load(2, 3);
        CHECK(!view.preview && !view.canPin);
        // A static decode queued first must not overwrite the newer GIF.
        NSData *png = testPNG(3);
        ec_quick_panel_image(session, 1, png.bytes, png.length);
        load(2, 2);
        CHECK(waitForPreview() && view.gifTimer.valid && view.animatedSource && !view.canPin);
        CHECK(view.gifFrames.count == 2 && view.preview.size.width == 2);
        [view advanceGifAt:view.gifStart + .030];
        CHECK(view.preview == view.gifFrames[0] && paintFixture(view,NSAppearanceNameAqua));
        [view advanceGifAt:view.gifStart + .080];
        CHECK(view.preview == view.gifFrames[1] && paintFixture(view,NSAppearanceNameDarkAqua));
        [view advanceGifAt:view.gifStart + .190];
        CHECK(view.preview == view.gifFrames[0]);
        [view advanceGifAt:view.gifStart + 3.700];
        CHECK(view.preview == view.gifFrames[1] && [view hit:fixturePoint(view.pinRect)] == noHit);
        NSTimer *clock = view.gifTimer;
        ec_quick_panel_language(session, true);
        CHECK(view.gifTimer == clock && view.preview == view.gifFrames[1]);
        CHECK(ec_quick_panel_select(session, 0) && !clock.valid && !view.preview && !view.gifFrames);
        [clock fire];
        CHECK(!view.preview && !view.animatedSource && !view.gifTimer);
        CHECK(ec_quick_panel_select(session, 1));
        load(1,61);
        CHECK(view.preview && view.animatedSource && !view.canPin && !view.gifTimer);
        CHECK(paintFixture(view,NSAppearanceNameAqua));
        load(1,1);
        CHECK(view.preview && !view.animatedSource && view.canPin && !view.gifTimer);
        load(2,2);
        clock = view.gifTimer;
        CHECK(clock.valid && !view.canPin);
        ec_quick_panel_close(session);
        [clock fire];
        CHECK(!clock.valid && !view.gifTimer && !view.gifFrames && !view.preview && !activePanel);
        CHECK(NSApp.keyWindow == key && testCount == calls);
    }
    CHECK(__atomic_load_n(&gifRetains, __ATOMIC_RELAXED) == 12);
    CHECK(__atomic_load_n(&gifReleases, __ATOMIC_RELAXED) > 0);
    return 0;
}

static int checkPinPaintGate(void) {
    static const uint8_t red[] = {0,0,255,255}, blue[] = {255,0,0,255};
    static char owner;
    const ECQuickGifFrame frames[] = {{red,sizeof(red),60}, {blue,sizeof(blue),120}};
    NSData *disabled = [NSJSONSerialization dataWithJSONObject:@{
        @"selected":@0, @"canPin":@NO,
        @"items":@[@{@"kind":@"image", @"title":@"", @"pinned":@YES, @"preview":@""}]
    } options:0 error:NULL];
    for (int mode=0; mode<2; ++mode) {
        uint64_t disabledSession = 96 + mode;
        CHECK(ec_quick_panel_show(disabledSession,disabled.bytes,disabled.length,false,mode != 0,fixtureEvent));
        ec_quick_panel_gif(disabledSession,0,1,1,frames,1,1,&owner,retainFixtureGif,releaseFixtureGif);
        ECQuickSurface *preview = surface();
        CHECK(preview.preview && !preview.canPin && paintFixture(preview,NSAppearanceNameAqua));
        CHECK(preview.imagePainted && [preview hit:fixturePoint(preview.pinRect)] == noHit);
        [preview pressAt:fixturePoint(preview.pinRect)];
        CHECK(!activePanel && testSession == disabledSession && testAction == ECQuickPanelCancel);
        for (int scenario=0; scenario<7; ++scenario) @autoreleasepool {
            uint64_t session = 80 + 7*mode + scenario;
            uint32_t calls = testCount;
            CHECK(ec_quick_panel_show(session,testModel.bytes,testModel.length,false,mode != 0,fixtureEvent));
            CHECK(ec_quick_panel_select(session,1));
            ECQuickSurface *view = surface();
            NSPoint point = fixturePoint(view.pinRect);
            if (scenario == 1 || scenario == 5) {
                ec_quick_panel_gif(session,1,1,1,frames,2,2,&owner,retainFixtureGif,releaseFixtureGif);
                CHECK(paintFixture(view,NSAppearanceNameAqua) && !view.canPin);
                [view pressAt:point];
                [view releaseAt:point];
                CHECK(surface() == view && testCount == calls);
            }
            if (scenario == 0) {
                // Even a fully painted loading placeholder has no Pin button.
                CHECK(paintFixture(view,NSAppearanceNameAqua) && !view.imagePainted);
            } else {
                // Install an eligible still synchronously. Pumping the run
                // loop to decode a PNG may already paint the offscreen panel.
                ec_quick_panel_gif(session,1,1,1,frames,1,1,&owner,retainFixtureGif,releaseFixtureGif);
                CHECK(view.canPin && !view.imagePainted && [view hit:point] == noHit);
                CHECK(paintRegion(view,NSAppearanceNameAqua,view.previewRect) && [view hit:point] == noHit);
                if (scenario != 1) {
                    CHECK(paintFixture(view,NSAppearanceNameDarkAqua) && [view hit:point] == pinHit);
                }
                if (scenario == 2) {
                    ec_quick_panel_gif(session,1,1,1,frames,1,61,&owner,retainFixtureGif,releaseFixtureGif);
                } else if (scenario == 3) {
                    CHECK(ec_quick_panel_select(session,0));
                } else if (scenario == 4) {
                    // Same row, different result. Its old button is stale.
                    ec_quick_panel_gif(session,1,1,1,frames,1,1,&owner,retainFixtureGif,releaseFixtureGif);
                } else if (scenario == 6) {
                    ec_quick_panel_disable_pin(session + 1);
                    CHECK(view.canPin);
                    ec_quick_panel_disable_pin(mode == 0 ? 0 : session);
                    CHECK(!view.canPin && view.preview && view.staleAction);
                }
            }
            CHECK([view hit:point] == (scenario == 5 ? pinHit : noHit));
            [view pressAt:point];
            [view releaseAt:point];
            CHECK(!activePanel && testSession == session && testCount == calls+1);
            CHECK(testAction == (scenario == 5 ? ECQuickPanelPin : ECQuickPanelCancel));
        }
    }
    return 0;
}

static int checkEmbeddedPreview(ECQuickSurface *view) {
    NSArray *runs = @[@{@"text":@"甲🦀\n", @"flags":@1},
                      @{@"text":@"", @"flags":@0, @"image":@{@"width":@32,@"height":@16}},
                      @{@"text":@"二\nBlue", @"flags":@2}];
    NSData *json = [NSJSONSerialization dataWithJSONObject:runs options:0 error:NULL];
    uint32_t length = CFSwapInt32HostToLittle((uint32_t)json.length);
    NSMutableData *wire = [NSMutableData dataWithBytes:"ECI1" length:4];
    [wire appendBytes:&length length:4];
    [wire appendData:json];
    const uint8_t rgba[] = {255,0,255,255};
    for (NSUInteger i = 0; i < 32*16; ++i) [wire appendBytes:rgba length:4];
    ec_quick_panel_rich(51,3,wire.bytes,wire.length-1);
    CHECK(!view.richText);
    ec_quick_panel_rich(51,3,wire.bytes,wire.length);
    CHECK([view.richText.string isEqual:@"甲🦀\n\uFFFC二\nBlue"]);
    NSTextAttachment *image = [view.richText attribute:NSAttachmentAttributeName atIndex:4 effectiveRange:NULL];
    CHECK(image && !image.fileWrapper && !view.tableFits && !view.canPin);
    // AppKit must own the pixels after the Rust callback returns.
    [wire resetBytesInRange:NSMakeRange(8+json.length,32*16*4)];
    for (NSAppearanceName name in @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) {
        NSBitmapImageRep *painted = paintBitmap(view, name);
        CHECK(painted.bitmapData && painted.samplesPerPixel == 4);
        NSUInteger matches = 0;
        for (NSInteger y = 0; y < painted.pixelsHigh; ++y) {
            const uint8_t *row = painted.bitmapData + y*painted.bytesPerRow;
            for (NSInteger x = (NSInteger)view.split; x < painted.pixelsWide; ++x) {
                const uint8_t *p = row + x*4;
                if (p[0] > 210 && p[1] < 45 && p[2] > 210) ++matches;
            }
        }
        CHECK(matches > 100);
    }
    [wire appendBytes:rgba length:4];
    ec_quick_panel_rich(51,3,wire.bytes,wire.length);
    CHECK(!view.richText && !view.previewStorage);
    fprintf(stdout, "Rich previews displayed bounded embedded pixels in both appearances.\n");
    return 0;
}

static int checkTablePreviews(void) {
    NSMutableArray *rows = [NSMutableArray arrayWithObject:@[
        @{@"text":@"编号", @"header":@YES}, @{@"text":@"", @"header":@YES},
        @{@"text":@"备注", @"header":@YES}]];
    NSMutableString *body = [NSMutableString stringWithString:@"编号\t\t备注\r\n"];
    for (int i = 0; i < 18; ++i) {
        [rows addObject:@[@{@"text":@"001", @"header":@NO}, @{@"text":@"", @"header":@NO},
            @{@"text":@"中🦀\n\"甲\"", @"header":@NO}]];
        [body appendString:@"001\t\t\"中🦀\n\"\"甲\"\"\"\r\n"];
    }
    NSDictionary *data = @{@"rows":rows};
    NSData *wire = [NSJSONSerialization dataWithJSONObject:data options:0 error:NULL];
    CHECK([richTable(data,body) isEqual:rows]);
    CHECK(!richTable(data,[body stringByReplacingOccurrencesOfString:@"\t\t" withString:@"\t"]));
    CHECK(!richTable(data,[body stringByAppendingString:@"tail"]));
    for (id invalid in @[@{@"rows":@[]}, @{@"rows":@[@[]]}, @{@"rows":@[[NSNull null]]},
                         @{@"rows":rows, @"link":@"file:///never-read"}]) {
        CHECK(!richTable(invalid,body));
    }
    for (id invalid in @[@{@"text":@"甲",@"header":@1},
                         @{@"text":@"甲",@"header":@NO,@"url":@"https://example.invalid/"},
                         @{@"text":@"甲",@"header":NSNull.null}]) {
        NSDictionary *malformed = @{@"rows":@[@[invalid,invalid]]};
        CHECK(!richTable(malformed,@"甲\t甲"));
    }
    NSArray *items = @[
        @{@"kind":@"html", @"title":@"table", @"preview":body, @"pinned":@NO},
        @{@"kind":@"html", @"title":@"different", @"preview":@"A\tB", @"pinned":@YES},
        @{@"kind":@"masked", @"title":@"", @"preview":@"", @"pinned":@NO},
        @{@"kind":@"html", @"title":@"cut", @"preview":body, @"pinned":@NO, @"previewTruncated":@YES}
    ];
    NSData *model = [NSJSONSerialization dataWithJSONObject:@{@"selected":@0, @"items":items} options:0 error:NULL];
    NSWindow *key = NSApp.keyWindow;
    uint32_t calls = testCount;
    for (int mode = 0; mode < 2; ++mode) {
        uint64_t session = 63 + mode;
        CHECK(ec_quick_panel_show(session, model.bytes, model.length, mode == 0, mode != 0, fixtureEvent));
        ECQuickSurface *view = surface();
        ec_quick_panel_rich(session+1, 0, wire.bytes, wire.length);
        ec_quick_panel_rich(session, 1, wire.bytes, wire.length);
        CHECK(!view.previewTable && !view.richText);
        ec_quick_panel_rich(session, 0, wire.bytes, wire.length);
        CHECK(view.tableFits && !view.richText && paintFixture(view, NSAppearanceNameAqua));
        CHECK(view.previewTable.count == rows.count && view.rowHeights.count == rows.count);
        CHECK([view.previewTable[0][0][@"header"] boolValue] && [view.previewTable[1][1][@"text"] isEqual:@""]);
        CHECK(view.rowHeights[1].doubleValue > view.rowHeights[0].doubleValue && view.previewMaximum > 0);
        [view wheel:-1e6 precise:YES point:fixturePoint(view.previewRect)];
        ec_quick_panel_language(session, mode != 0);
        CHECK(paintFixture(view, NSAppearanceNameDarkAqua) && view.previewOffset == view.previewMaximum);
        CHECK(!view.linkPainted && !view.canPin && !view.previewStorage && view.selected == 0);
        for (uint32_t i = 1; i < items.count; ++i) {
            CHECK(ec_quick_panel_select(session, i) && !view.previewTable && !view.rowHeights);
            ec_quick_panel_rich(session, i, wire.bytes, wire.length);
            CHECK(!view.tableFits && view.previewOffset == 0 && paintFixture(view, NSAppearanceNameAqua));
            CHECK([view.previewStorage.string isEqual:rowPreview(items[i],view.english)]);
        }
        CHECK(!activePanel.visible && NSApp.keyWindow == key && testCount == calls);
        ec_quick_panel_close(session);
    }
    return 0;
}

static int checkPreviewScrolling(void) {
    NSString *body = [@"头\n" stringByPaddingToLength:3000 withString:@"A. 中 English\n" startingAtIndex:0];
    NSString *address = @"https://example.org/";
    NSString *longLink = [address stringByPaddingToLength:1900 withString:@"z" startingAtIndex:0];
    NSArray *rows = @[
        @{@"kind":@"text", @"title":@"较长", @"preview":body, @"pinned":@NO, @"previewTruncated":@YES},
        @{@"kind":@"html", @"title":@"Rich", @"preview":body, @"pinned":@YES},
        @{@"kind":@"masked", @"title":@"", @"preview":@"", @"pinned":@NO},
        @{@"kind":@"link", @"title":@"long", @"preview":longLink, @"pinned":@NO, @"canOpen":@YES},
        @{@"kind":@"text", @"title":@"cut", @"preview":address, @"pinned":@NO,
          @"previewTruncated":@YES, @"canOpen":@YES},
        @{@"kind":@"link", @"title":@"short", @"preview":address, @"pinned":@NO, @"canOpen":@YES}
    ];
    NSData *model = [NSJSONSerialization dataWithJSONObject:@{@"selected":@0, @"items":rows} options:0 error:NULL];
    NSData *rich = [NSJSONSerialization dataWithJSONObject:@[@{@"text":body, @"flags":@5}] options:0 error:NULL];
    NSWindow *key = NSApp.keyWindow;
    for (int mode = 0; mode < 2; ++mode) {
        uint64_t session = 61 + mode;
        uint32_t calls = testCount;
        CHECK(ec_quick_panel_show(session, model.bytes, model.length, true, mode != 0, fixtureEvent));
        ECQuickSurface *view = surface();
        NSPoint inside = fixturePoint(view.previewRect), list = fixturePoint([view rowRect:1]);
        CHECK(paintFixture(view, NSAppearanceNameAqua) && view.previewMaximum > 200);
        CHECK([previewHeading(view.items[0], NO, YES) isEqual:@"Truncated"]);
        [view pressAt:list];
        [view wheel:-1 precise:NO point:inside];
        [view releaseAt:list];
        CHECK(view.previewOffset == 20 && view.selected == 0 && testCount == calls);
        ec_quick_panel_language(session, false);
        CHECK(paintFixture(view, NSAppearanceNameDarkAqua) && view.previewOffset == 20);
        CHECK([previewHeading(view.items[0], NO, NO) isEqual:@"预览已截断"]);
        [view scrollBy:-12.5 precise:YES point:inside phase:NSEventPhaseBegan momentum:NSEventPhaseNone];
        [view pointerMoved:list];
        [view scrollBy:-40 precise:YES point:list phase:NSEventPhaseChanged momentum:NSEventPhaseNone];
        CHECK(view.previewOffset == 32.5 && view.selected == 0 && testCount == calls);
        [view scrollBy:0 precise:YES point:inside phase:NSEventPhaseEnded momentum:NSEventPhaseNone];
        [view scrollBy:-10 precise:YES point:inside phase:NSEventPhaseNone momentum:NSEventPhaseBegan];
        CHECK(view.previewOffset == 42.5);
        [view scrollBy:-100 precise:YES point:list phase:NSEventPhaseNone momentum:NSEventPhaseChanged];
        CHECK(view.previewOffset == 42.5 && view.selected == 0 && testCount == calls);
        [view wheel:-1e6 precise:YES point:inside];
        [view wheel:-1 precise:NO point:inside];
        CHECK(view.previewOffset == view.previewMaximum && paintFixture(view, NSAppearanceNameDarkAqua));
        [view wheel:1e6 precise:YES point:inside];
        CHECK(view.previewOffset == 0 && view.selected == 0 && testCount == calls);

        [view scrollBy:-48 precise:YES point:inside phase:NSEventPhaseBegan momentum:NSEventPhaseNone];
        CHECK(ec_quick_panel_select(session, 1) && !view.previewStorage && view.previewOffset == 0);
        CHECK(paintFixture(view, NSAppearanceNameAqua) && view.previewMaximum > 200);
        [view scrollBy:-96 precise:YES point:inside phase:NSEventPhaseChanged momentum:NSEventPhaseNone];
        [view scrollBy:0 precise:YES point:inside phase:NSEventPhaseEnded momentum:NSEventPhaseNone];
        [view scrollBy:-40 precise:YES point:inside phase:NSEventPhaseNone momentum:NSEventPhaseChanged];
        CHECK(view.previewOffset == 0);
        [view wheel:-30 precise:YES point:inside];
        ec_quick_panel_rich(session, 1, rich.bytes, rich.length);
        CHECK(paintFixture(view, NSAppearanceNameDarkAqua) && view.previewOffset == 30);
        CHECK([view.previewStorage attribute:NSUnderlineStyleAttributeName atIndex:1 effectiveRange:NULL]);
        [view wheel:-1 precise:NO point:inside];
        CHECK(view.previewOffset == 50 && view.selected == 1 && testCount == calls);
        CHECK(ec_quick_panel_select(session, 2) && paintFixture(view, NSAppearanceNameAqua));
        CHECK(view.previewOffset == 0 && [view.previewStorage.string isEqual:rowPreview(rows[2], NO)]);

        CHECK(ec_quick_panel_select(session, 3) && paintFixture(view, NSAppearanceNameAqua));
        [view wheel:-1e6 precise:YES point:inside];
        CHECK(view.previewOffset > 0 && paintFixture(view, NSAppearanceNameAqua) && !view.linkPainted);
        CHECK(ec_quick_panel_select(session, 4) && paintFixture(view, NSAppearanceNameAqua));
        CHECK(!view.linkPainted && view.previewOffset == 0 && testCount == calls);
        CHECK(ec_quick_panel_select(session, 5) && paintFixture(view, NSAppearanceNameAqua));
        [view wheel:-1 precise:NO point:inside];
        CHECK(view.linkPainted && view.previewOffset == 0 && testCount == calls && view.selected == 5);
        [view scrollBy:-24 precise:YES point:list phase:NSEventPhaseBegan momentum:NSEventPhaseNone];
        [view scrollBy:0 precise:YES point:list phase:NSEventPhaseEnded momentum:NSEventPhaseNone];
        [view scrollBy:-48 precise:YES point:list phase:NSEventPhaseNone momentum:NSEventPhaseBegan];
        CHECK(testCount == calls + 1 && testAction == ECQuickPanelChanged && view.selected == 0);
        CHECK(!activePanel.visible && NSApp.keyWindow == key);
        ec_quick_panel_close(session);
    }
    return 0;
}

static NSUInteger requestedFixturePage, fixturePages;

static bool fixtureTextRequest(uint64_t session, uint32_t index, size_t page) {
    if (surface().session != session || index != 0 || page >= 3) return false;
    requestedFixturePage = page;
    ++fixturePages;
    return true;
}

static void fixtureTextReply(uint64_t session, uint32_t index, size_t page, size_t pages, NSString *value) {
    NSData *data = [value dataUsingEncoding:NSUTF8StringEncoding];
    ec_quick_panel_text(session,index,page,pages,data.bytes,data.length,fixtureTextRequest);
}

static bool rejectFinderPage(uint64_t session, uint32_t index, size_t page) {
    return false;
}

static int checkFinderPages(void) {
    NSDictionary *row = @{@"kind":@"file", @"title":@"notes.txt", @"pinned":@NO, @"fileCount":@4,
        @"preview":@"notes.txt\n同名.png\nsecond\n同名.png", @"canPreviewFile":@YES, @"filePages":@[@1,@3]};
    NSDictionary *other = @{@"kind":@"text", @"title":@"other", @"preview":@"other", @"pinned":@NO};
    for (NSDictionary *patch in @[@{@"filePages":@[]}, @{@"filePages":@[@3,@1]}, @{@"filePages":@[@1,@1]},
              @{@"filePages":@[@4]}, @{@"filePages":@[@YES]}, @{@"filePages":@"one"},
              @{@"canReveal":@YES}, @{@"previewTruncated":@YES}, @{@"canPreviewFile":@NO},
              @{@"preview":@"one\ntwo"}, @{@"preview":@"a\nb\nc\n/private/pic"}]) {
        NSMutableDictionary *invalid = row.mutableCopy;
        [invalid addEntriesFromDictionary:patch];
        NSData *wire = [NSJSONSerialization dataWithJSONObject:@{@"selected":@0, @"items":@[invalid]}
                                                        options:0 error:NULL];
        CHECK(!readModel(wire.bytes,wire.length));
    }
    NSData *wire = [NSJSONSerialization dataWithJSONObject:@{@"selected":@0, @"items":@[row,other]}
                                                    options:0 error:NULL];
    const uint8_t bytes[] = {10,60,130,255, 90,110,210,255};
    NSWindow *key = NSApp.keyWindow;
    for (int mode=0; mode<2; ++mode) @autoreleasepool {
        uint64_t session = 361 + mode;
        uint32_t calls = testCount;
        fixturePages = 0;
        CHECK(ec_quick_panel_show(session,wire.bytes,wire.length,mode == 0,mode != 0,fixtureEvent));
        ECQuickSurface *view = surface();
        CHECK(paintFixture(view,NSAppearanceNameAqua) && testCount == calls && !view.preview);
        CHECK(!view.revealRow && !view.fileExpanded && view.fileRow && !view.pages);
        NSPoint button = fixturePoint(view.fileRect);
        [view pressAt:button];
        [view releaseAt:button];
        CHECK(testCount == ++calls && testAction == ECQuickPanelPreviewFile && !view.preview);
        ec_quick_panel_file(session,0,1,2,1,bytes,sizeof(bytes),fixtureTextRequest);
        CHECK(!view.preview);
        ec_quick_panel_file(session,0,0,2,1,bytes,sizeof(bytes),fixtureTextRequest);
        CHECK(view.preview && view.pages == 2 && [view.fileCaption isEqual:@"#2   同名.png"]);
        CHECK(paintFixture(view,NSAppearanceNameAqua) && view.pagerPainted);
        NSPoint next = fixturePoint([view pageButton:2]);
        [view pressAt:next];
        [view releaseAt:next];
        CHECK(view.loadingPage && !view.preview && fixturePages == 1 && requestedFixturePage == 1);
        CHECK(view.selected == 0 && testCount == calls && [view.fileCaption isEqual:@"#4   同名.png"]);
        ec_quick_panel_file(session,0,0,2,1,bytes,sizeof(bytes),fixtureTextRequest);
        ec_quick_panel_file(session+1,0,1,2,1,bytes,sizeof(bytes),fixtureTextRequest);
        CHECK(!view.preview && view.loadingPage);
        ec_quick_panel_file(session,0,1,1,2,bytes,sizeof(bytes),fixtureTextRequest);
        CHECK(view.preview.size.height == 2 && !view.loadingPage && view.page == 1);
        CHECK(paintFixture(view,NSAppearanceNameDarkAqua));
        [view pressAt:fixturePoint([view pageButton:0])];
        CHECK(fixturePages == 2 && requestedFixturePage == 0 && !view.preview);
        ec_quick_panel_file(session,0,0,0,0,NULL,0,fixtureTextRequest);
        CHECK(view.unavailable && view.pages == 2 && !view.loadingPage && testCount == calls);
        CHECK(paintFixture(view,NSAppearanceNameDarkAqua));
        view.requestPage = rejectFinderPage;
        [view pressAt:next];
        CHECK(view.unavailable && !view.loadingPage && !view.preview && view.pages == 2 &&
              [view.fileCaption isEqual:@"#4   同名.png"] && testCount == calls);
        view.requestPage = fixtureTextRequest;
        CHECK(paintFixture(view,NSAppearanceNameAqua));
        [view pressAt:fixturePoint([view pageButton:0])];
        CHECK(view.loadingPage && fixturePages == 3);
        [view pressAt:button];
        CHECK(!view.fileExpanded && !view.pages && testAction == ECQuickPanelHideFile && testCount == ++calls);
        ec_quick_panel_file(session,0,1,1,2,bytes,sizeof(bytes),fixtureTextRequest);
        CHECK(!view.preview && !view.pages && !view.requestPage && !view.selected && NSApp.keyWindow == key);
        ec_quick_panel_close(session);
    }
    return 0;
}

static int checkPagedTextAndSwatches(void) {
    NSString *first = [@"开头\n" stringByPaddingToLength:8192 withString:@"原文第一段\n" startingAtIndex:0];
    NSString *middle = [@"Middle\n" stringByPaddingToLength:8192 withString:@"正文\n" startingAtIndex:0];
    NSString *tail = @"最后一段 🦀";
    NSString *summary = [[first substringToIndex:4094] stringByAppendingString:@"…"];
    NSArray *items = @[
        @{@"kind":@"text", @"title":@"长文", @"preview":summary, @"pinned":@NO, @"previewTruncated":@YES},
        @{@"kind":@"text", @"title":@"#ff00ff80", @"preview":@"#ff00ff80", @"pinned":@YES,
          @"swatch":@[@255,@0,@255,@128]},
        @{@"kind":@"masked", @"title":@"", @"preview":@"", @"pinned":@NO}
    ];
    NSData *wire = [NSJSONSerialization dataWithJSONObject:@{@"selected":@0, @"items":items}
        options:0 error:NULL];
    for (NSUInteger i = 0; i < items.count; ++i) {
        NSMutableDictionary *row = [items[i] mutableCopy];
        row[@"swatch"] = i == 1 ? @[@256,@0,@0,@255] : @[@255,@0,@0,@255];
        NSData *invalid = [NSJSONSerialization dataWithJSONObject:@{@"selected":@0, @"items":@[row]}
            options:0 error:NULL];
        CHECK(!readModel(invalid.bytes,invalid.length));
    }
    NSWindow *key = NSApp.keyWindow;
    for (int mode = 0; mode < 2; ++mode) @autoreleasepool {
        uint64_t session = 121 + mode;
        uint32_t calls = testCount;
        fixturePages = 0;
        CHECK(ec_quick_panel_show(session,wire.bytes,wire.length,mode == 0,mode != 0,fixtureEvent));
        ECQuickSurface *view = surface();
        CHECK(paintFixture(view,NSAppearanceNameAqua) && [view.previewStorage.string isEqual:summary]);
        NSPoint inside = fixturePoint(view.previewRect);
        [view wheel:-1 precise:NO point:inside];
        CHECK(view.previewOffset == 20);
        fixtureTextReply(session+1,0,0,3,first);
        fixtureTextReply(session,1,0,3,first);
        CHECK(!view.pageText && !view.pages);
        fixtureTextReply(session,0,0,3,first);
        CHECK(view.pages == 3 && !view.pagerPainted);
        CHECK(paintFixture(view,NSAppearanceNameAqua) && view.pagerPainted && view.previewOffset == 20);
        CHECK([view.previewStorage.string isEqual:first] && [view.items[0][@"preview"] isEqual:summary]);
        // A page click must not confirm the selected record, even in copy mode.
        NSPoint next = fixturePoint([view pageButton:2]);
        [view pressAt:next];
        [view releaseAt:next];
        [view pressAt:next];
        CHECK(view.loadingPage && fixturePages == 1 && requestedFixturePage == 1 && testCount == calls);
        fixtureTextReply(session,0,0,3,first);
        fixtureTextReply(session,0,2,3,tail);
        CHECK(view.loadingPage && view.page == 0);
        fixtureTextReply(session,0,1,3,middle);
        CHECK(paintFixture(view,NSAppearanceNameDarkAqua) && view.page == 1 && !view.loadingPage);
        CHECK(view.previewOffset == 0 && [view.previewStorage.string isEqual:middle]);
        [view wheel:-1e6 precise:YES point:inside];
        CHECK(view.previewOffset == view.previewMaximum && view.previewMaximum > 100 && view.selected == 0);
        [view pressAt:fixturePoint([view pageButton:3])];
        CHECK(fixturePages == 2 && requestedFixturePage == 2);
        fixtureTextReply(session,0,2,3,tail);
        CHECK(paintFixture(view,NSAppearanceNameAqua) && view.page == 2 && view.previewOffset == 0);
        CHECK([view.previewStorage.string isEqual:tail] && !view.linkPainted && !view.canPin);
        [view pressAt:fixturePoint([view pageButton:1])];
        CHECK(fixturePages == 3 && requestedFixturePage == 1);
        fixtureTextReply(session,0,1,3,middle);
        CHECK(paintFixture(view,NSAppearanceNameAqua));
        [view pressAt:fixturePoint([view pageButton:0])];
        CHECK(fixturePages == 4 && requestedFixturePage == 0);
        CHECK(ec_quick_panel_select(session,2));
        fixtureTextReply(session,0,0,3,first);
        fixtureTextReply(session,2,0,3,first);
        CHECK(!view.pageText && !view.requestPage && !view.previewStorage && !view.loadingPage);
        CHECK(ec_quick_panel_select(session,0));
        fixtureTextReply(session,0,0,1,middle);
        CHECK(!view.pageText);
        ec_quick_panel_text(session,0,0,1,(const uint8_t *)"x",4*8192+1,fixtureTextRequest);
        CHECK(!view.pageText);
        NSString *single = [first substringToIndex:5000];
        fixtureTextReply(session,0,0,1,single);
        CHECK(paintFixture(view,NSAppearanceNameAqua) && !view.pagerPainted);
        CHECK([view.previewStorage.string isEqual:single]);
        CHECK(ec_quick_panel_select(session,1) && !view.pageText);
        for (NSAppearanceName appearance in @[NSAppearanceNameAqua,NSAppearanceNameDarkAqua]) {
            NSBitmapImageRep *bitmap = paintBitmap(view,appearance);
            CHECK(bitmap.bitmapData && bitmap.samplesPerPixel == 4);
            CHECK([view.previewStorage.string isEqual:@"#ff00ff80"]);
            // Magenta over a checkerboard must retain both background tones.
            NSUInteger list = 0, detail = 0;
            int low = 255, high = 0;
            for (NSInteger y=0; y<bitmap.pixelsHigh; ++y) {
                const uint8_t *row = bitmap.bitmapData + y*bitmap.bytesPerRow;
                for (NSInteger x=0; x<bitmap.pixelsWide; ++x) {
                    const uint8_t *p = row + x*4;
                    if (p[0] < p[1]+32 || p[2] < p[1]+32 || p[1] < 20) continue;
                    if (x < view.split) { ++list; continue; }
                    ++detail;
                    low = MIN(low,p[1]);
                    high = MAX(high,p[1]);
                }
            }
            CHECK(list > 100 && detail > 750 && high-low > 12);
        }
        CHECK(testCount == calls && NSApp.keyWindow == key);
        ec_quick_panel_close(session);
        CHECK(!view.pageText && !view.requestPage && !view.previewStorage);
    }
    return 0;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSWindow *key = NSApp.keyWindow;
        NSInteger first, rows;
        NSRect screen = NSMakeRect(-1600, -800, 1280, 720);
        NSRect frame = panelFrame(screen, NSMakePoint(-326, -798), 256, 255, &first, &rows);
        CHECK(NSContainsRect(screen, frame) && first + rows == 256);
        CHECK(NSIsEmptyRect(panelFrame(NSMakeRect(0,0,240,140), NSZeroPoint, 1, 0, &first, &rows)));
        CHECK(!ec_quick_panel_show(51, NULL, 0, true, false, fixtureEvent));
        CHECK(!readModel((const uint8_t *)"[]", 2));
        CHECK(!readModel((const uint8_t *)"{}", 8 * 1024 * 1024 + 1));
        NSMutableArray *items = [NSMutableArray array];
        for (NSInteger i = 0; i < 15; ++i) {
            [items addObject:@{@"kind":i == 1 ? @"image" : @"text",
                @"title":@"示例 🖊", @"pinned":i == 2 ? @YES : @NO, @"preview":@"Hello\n第二行"}];
        }
        items[1] = @{@"kind":@"image", @"title":@"", @"pinned":@NO, @"preview":@""};
        items[2] = @{@"kind":@"masked", @"title":@"", @"pinned":@YES, @"preview":@""};
        items[3] = @{@"kind":@"html", @"title":@"甲🦀", @"pinned":@NO, @"preview":@"甲🦀\n二\nBlue"};
        NSDictionary *model = @{@"selected":@2, @"items":items, @"canArm":@YES, @"canDelete":@YES,
                                 @"canPin":@YES, @"actionKeys":@[@65, @131, @74, @112]};
        CHECK(!validActionKeys(@[@49, @70, @81, @40]) && !validActionKeys(@[@65, @65, @81, @40]));
        CHECK(!validActionKeys(@[@65, @70, @40]) && validActionKeys(@[@0, @0, @38, @40]));
        testModel = [NSJSONSerialization dataWithJSONObject:model options:0 error:NULL];
        NSData *invalid = [NSJSONSerialization dataWithJSONObject:@{@"selected":@15, @"items":items}
                                                          options:0 error:NULL];
        CHECK(!readModel(invalid.bytes, invalid.length));
        CHECK(!ec_quick_panel_show(51, testModel.bytes, testModel.length, true, true, NULL));
        CHECK(ec_quick_panel_show(51, testModel.bytes, testModel.length, true, true, fixtureEvent));
        ECQuickSurface *view = surface();
        CHECK(view && !activePanel.canBecomeKeyWindow && !activePanel.canBecomeMainWindow);
        CHECK((activePanel.styleMask & NSWindowStyleMaskNonactivatingPanel) && !activePanel.visible);
        CHECK(!ec_quick_panel_contains_pointer(51) && NSApp.keyWindow == key);
        CHECK(testCount == 0 && view.canArm && view.canDelete && view.selected == 2);
        CHECK([[view footerKeys:NO] containsString:@"A Delete"] && [[view footerKeys:NO] containsString:@"F20 Queue"]);
        CHECK([[view footerKeys:YES] containsString:@"↑J ↓F1"]);
        CHECK([rowTitle(view.items[2],view.english) isEqual:@"Hidden content"]);
        ec_quick_panel_language(50, false);
        CHECK(view.english);
        ec_quick_panel_language(51, false);
        CHECK(!view.english && surface() == view && view.selected == 2 && view.canArm && view.canDelete);
        CHECK([[view footerKeys:NO] containsString:@"A 删除"] && [[view footerKeys:NO] containsString:@"F20 连续粘贴"]);
        CHECK([rowTitle(view.items[2],view.english) isEqual:@"已隐藏内容"] &&
              [rowPreview(view.items[2],view.english) containsString:@"敏感文字"] &&
              [rowTitle(view.items[1],view.english) isEqual:@"图片"] &&
              [rowTitle(view.items[0],view.english) isEqual:@"示例 🖊"]);
        CHECK(paintFixture(view, NSAppearanceNameAqua));
        ec_quick_panel_language(51, true);
        CHECK([rowTitle(view.items[1],view.english) isEqual:@"Image"] &&
              [rowPreview(view.items[0],view.english) isEqual:@"Hello\n第二行"] && testCount == 0);
        NSArray *runs = @[@{@"text":@"1. ",@"flags":@0}, @{@"text":@"甲🦀",@"flags":@1},
                          @{@"text":@"\n二\n2. ",@"flags":@2},
                          @{@"text":@"Blue",@"flags":@12,@"colors":@[@0x173f92,@0x91beef]}];
        NSData *wire = [NSJSONSerialization dataWithJSONObject:runs options:0 error:NULL];
        ec_quick_panel_rich(51, 2, wire.bytes, wire.length);
        CHECK(!view.richText && ec_quick_panel_select(51,3));
        ec_quick_panel_rich(52, 3, wire.bytes, wire.length);
        ec_quick_panel_rich(51, 2, wire.bytes, wire.length);
        CHECK(!view.richText && !richJSON(wire.bytes, 65537));
        ec_quick_panel_rich(51, 3, wire.bytes, wire.length);
        CHECK([view.richText.string isEqual:@"1. 甲🦀\n二\n2. Blue"] && !view.canPin);
        NSFont *bold = [view.richText attribute:NSFontAttributeName atIndex:3 effectiveRange:NULL];
        CHECK(([NSFontManager.sharedFontManager traitsOfFont:bold] & NSBoldFontMask) != 0);
        NSDictionary *lastStyle = [view.richText attributesAtIndex:view.richText.length-1 effectiveRange:NULL];
        CHECK(lastStyle[NSForegroundColorAttributeName] && lastStyle[NSUnderlineStyleAttributeName] &&
              lastStyle[NSStrikethroughStyleAttributeName] && !lastStyle[NSLinkAttributeName]);
        CHECK(paintFixture(view,NSAppearanceNameAqua) && paintFixture(view,NSAppearanceNameDarkAqua));
        CHECK(checkEmbeddedPreview(view) == 0);
        CHECK(ec_quick_panel_select(51,2) && !view.richText && testCount == 0 && NSApp.keyWindow == key);
        for (id malformed in @[@{@"text":@"bad",@"flags":@YES}, @{@"text":@"bad",@"flags":@16},
                               @{@"text":@"bad",@"flags":@0,@"colors":@[@1,@(-1)]},
                               @{@"text":@"bad",@"flags":@0,@"url":@"file:///never-read"}]) {
            NSData *bytes = [NSJSONSerialization dataWithJSONObject:@[malformed] options:0 error:NULL];
            CHECK(!richPreview(richJSON(bytes.bytes,bytes.length),NULL,0,320));
        }
        CHECK(!ec_quick_panel_select(50, 1) && !ec_quick_panel_select(51, 15));
        CHECK(ec_quick_panel_select(51, 14) && view.first + view.visibleRows == 15);
        CHECK(ec_quick_panel_select(51, 0) && view.first == 0 && testCount == 0);
        NSPoint p = fixturePoint([view rowRect:0]);
        [view wheel:1 precise:NO point:p];
        CHECK(testAction == ECQuickPanelChanged && testIndex == 14);
        [view wheel:-1 precise:NO point:p];
        CHECK(testCount == 2 && view.selected == 0);
        [view wheel:-12 precise:YES point:p];
        CHECK(testCount == 2);
        [view wheel:-12 precise:YES point:p];
        CHECK(testCount == 3 && testIndex == 1);
        [view pointerMoved:p];
        CHECK(testCount == 3 && view.selected == 1);
        [view pointerMoved:fixturePoint([view rowRect:3])];
        CHECK(testCount == 4 && testIndex == 3);
        CHECK(ec_quick_panel_select(51, 1));
        [view pointerMoved:view.hoverAnchor];
        CHECK(testCount == 4 && view.selected == 1);

        NSMutableData *png = testPNG(2);
        CHECK(png.length);
        ec_quick_panel_image(52, 1, NULL, 0);
        ec_quick_panel_image(51, 0, NULL, 0);
        CHECK(!view.unavailable);
        ec_quick_panel_image(51, 1, png.bytes, png.length);
        CHECK(ec_quick_panel_select(51, 0) && ec_quick_panel_select(51, 1));
        CHECK(waitForPreview() && !view.preview && !view.unavailable);
        ec_quick_panel_image(51, 1, png.bytes, png.length);
        memset(png.mutableBytes, 0, png.length);
        CHECK(waitForPreview() && view.preview && view.preview.size.width == 2);
        CHECK(paintFixture(view, NSAppearanceNameDarkAqua));
        NSData *wide = testPNG(641);
        CHECK(wide.length);
        ec_quick_panel_image(51, 1, wide.bytes, wide.length);
        CHECK(waitForPreview() && !view.preview && view.unavailable);
        ec_quick_panel_image(51, 1, NULL, 0);
        CHECK(view.unavailable && testCount == 4);

        view.pressed = 1;
        [view releaseAt:fixturePoint([view rowRect:2])];
        CHECK(testCount == 4);
        view.pressed = 2;
        [view releaseAt:fixturePoint([view rowRect:2])];
        CHECK(testCount == 5 && testSession == 51 && testAction == ECQuickPanelConfirm && testIndex == 2);
        CHECK(surface() && surface() != view && !surface().canArm && !surface().canDelete && !surface().paste);
        CHECK(![[surface() footerKeys:NO] containsString:@"F20"]);
        ec_quick_panel_close(51);
        CHECK(surface().session == 52 && !ec_quick_panel_select(51, 5));
        [view pointerMoved:fixturePoint([view rowRect:0])];
        CHECK(testCount == 5);
        ECQuickSurface *copy = surface();
        copy.pressed = closeHit;
        [copy releaseAt:fixturePoint(copy.closeRect)];
        CHECK(testCount == 6 && testAction == ECQuickPanelCancel && testSession == 52 && !activePanel);
        CHECK(ec_quick_panel_show(53, testModel.bytes, testModel.length, true, false, fixtureEvent));
        [surface() cancelAt:p window:copy.window];
        [surface() cancelAt:NSMakePoint(-2, -3) window:activePanel];
        CHECK(testCount == 6 && activePanel);
        [surface() cancelAt:p window:activePanel];
        CHECK(testCount == 7 && testAction == ECQuickPanelCancel && testSession == 53 && !activePanel);
        CHECK(ec_quick_panel_show(54, testModel.bytes, testModel.length, true, false, fixtureEvent));
        surface().pressed = 1;
        [surface() releaseAt:fixturePoint([surface() rowRect:1])];
        CHECK(testCount == 8 && testAction == ECQuickPanelConfirm && testSession == 54 && testIndex == 1);
        CHECK(ec_quick_panel_show(55, testModel.bytes, testModel.length, true, true, fixtureEvent));
        surface().pressed = 1;
        [surface() releaseAt:fixturePoint([surface() rowRect:1])];
        CHECK(testCount == 9 && testSession == 55 && testAction == ECQuickPanelConfirm && testIndex == 1);
        [surface() wheel:-1 precise:NO point:p];
        CHECK(testCount == 10 && testSession == 55 && testAction == ECQuickPanelChanged && testIndex == 2);
        ec_quick_panel_close(55);
        CHECK(!activePanel && testCount == 10 && NSApp.keyWindow == key);
        CHECK(ec_quick_panel_show(56, testModel.bytes, testModel.length, false, true, fixtureEvent));
        ECQuickSurface *pinView = surface();
        NSPoint pinPoint = fixturePoint(pinView.pinRect);
        CHECK([pinView hit:pinPoint] != pinHit && ec_quick_panel_select(56, 1));
        CHECK([pinView hit:pinPoint] != pinHit);
        NSData *still = testPNG(3);
        ec_quick_panel_image(56, 1, still.bytes, still.length);
        CHECK(!pinView.imagePainted && [pinView hit:pinPoint] == noHit);
        CHECK(waitForPreview());
        CHECK(pinView.canPin);
        CHECK([pinView hit:pinPoint] == (pinView.imagePainted ? pinHit : noHit));
        NSImage *decoded = pinView.preview;
        uint64_t revision = pinView.imageRevision;
        ec_quick_panel_language(56, true);
        CHECK(pinView.english && pinView.preview == decoded && pinView.imageRevision == revision &&
              pinView.selected == 1 && pinView.canPin && testCount == 10 && NSApp.keyWindow == key);
        [pinView pointerMoved:pinPoint];
        CHECK(paintFixture(pinView, NSAppearanceNameAqua));
        CHECK([pinView hit:pinPoint] == pinHit);
        [pinView pressAt:pinPoint];
        [pinView releaseAt:pinPoint];
        CHECK(!activePanel && testCount == 11 && testAction == ECQuickPanelPin &&
              testSession == 56 && testIndex == 1 && NSApp.keyWindow == key);
        NSDictionary *queue = @{@"selected":@0, @"queueNext":@2, @"actionKeys":@[@0,@0,@74,@75], @"items":@[
            @{@"kind":@"text", @"pinned":@NO, @"title":@"City", @"preview":@"Hangzhou"},
            @{@"kind":@"image", @"pinned":@NO, @"title":@"", @"preview":@""},
            @{@"kind":@"masked", @"pinned":@NO, @"title":@"", @"preview":@""},
            @{@"kind":@"text", @"pinned":@YES, @"title":@"Location", @"preview":@"West Lake"}]};
        NSData *queued = [NSJSONSerialization dataWithJSONObject:queue options:0 error:NULL];
        CHECK(!ec_quick_panel_show(57,queued.bytes,queued.length,true,false,fixtureEvent));
        CHECK(ec_quick_panel_show(57,queued.bytes,queued.length,true,true,fixtureEvent));
        ECQuickSurface *step = surface();
        CHECK(step.queueNext == 2 && step.items.count == 4 && step.selected == 0 && !activePanel.visible);
        CHECK([step.primaryHint containsString:@"next"] && [[step footerKeys:NO] containsString:@"Cancel queue"]);
        CHECK(paintFixture(step,NSAppearanceNameAqua));
        CHECK(ec_quick_panel_select(57,1) && paintFixture(step,NSAppearanceNameAqua));
        [step pressAt:fixturePoint(step.pinRect)];
        CHECK(testCount == 11 && [step.primaryHint containsString:@"once"]);
        ec_quick_panel_language(57,false);
        CHECK([step.primaryHint containsString:@"仅粘贴"] && [[step footerKeys:NO] containsString:@"队列不前进"]);
        CHECK(!step.canArm && !step.canDelete && !step.canPin && testCount == 11);
        CHECK(ec_quick_panel_select(57,2) && [rowTitle(step.items[2],step.english) isEqual:@"已隐藏内容"]);
        CHECK(paintFixture(step,NSAppearanceNameDarkAqua));
        ec_quick_panel_close(57);
        for (NSDictionary *patch in @[@{@"queueNext":@0},@{@"queueNext":@48},@{@"canArm":@YES},
            @{@"canDelete":@YES},@{@"canPin":@YES},@{@"selected":@1},@{@"actionKeys":@[@68,@70,@74,@75]},
            @{@"items":@[@{@"kind":@"link",@"title":@"URL",@"preview":@"https://example.org/",
                            @"pinned":@NO,@"canOpen":@YES}]}]) {
            NSMutableDictionary *invalid = [queue mutableCopy];
            [invalid addEntriesFromDictionary:patch];
            NSData *bad = [NSJSONSerialization dataWithJSONObject:invalid options:0 error:NULL];
            CHECK(!readModel(bad.bytes,bad.length));
        }
        // The panel only emits an action index. Never call NSWorkspace.
        NSString *web = @"https://example.org/";
        NSString *longLink = [web stringByAppendingString:[@"x" stringByPaddingToLength:1800
            withString:@"x" startingAtIndex:0]];
        NSArray *addresses = @[
            @{@"kind":@"link", @"title":@"caption", @"preview":web, @"pinned":@NO, @"canOpen":@YES},
            @{@"kind":@"text", @"title":web, @"preview":@"ordinary", @"pinned":@NO, @"canOpen":@NO},
            @{@"kind":@"text", @"title":@"long", @"preview":longLink, @"pinned":@NO, @"canOpen":@YES},
            @{@"kind":@"html", @"title":web, @"preview":web, @"pinned":@NO, @"canOpen":@YES},
            @{@"kind":@"masked", @"title":@"", @"preview":@"", @"pinned":@NO, @"canOpen":@NO},
            @{@"kind":@"text", @"title":@"unsafe", @"preview":@"https://user:pwd@example.org/",
              @"pinned":@NO, @"canOpen":@YES}];
        NSData *links = [NSJSONSerialization dataWithJSONObject:@{@"selected":@0, @"items":addresses}
            options:0 error:NULL];
        for (int mode = 0; mode < 2; ++mode) {
            uint64_t session = 58 + mode;
            uint32_t calls = testCount;
            CHECK(ec_quick_panel_show(session, links.bytes, links.length, mode == 0, mode != 0, fixtureEvent));
            ECQuickSurface *linkView = surface();
            NSPoint openPoint = fixturePoint(linkView.pinRect);
            CHECK([linkView hit:openPoint] != linkHit);
            for (uint32_t i = 1; i < addresses.count; ++i) {
                CHECK(ec_quick_panel_select(session,i) && paintFixture(linkView,NSAppearanceNameAqua));
                CHECK([linkView hit:openPoint] != linkHit && !linkView.canPin && testCount == calls);
            }
            CHECK(ec_quick_panel_select(session,0) && paintFixture(linkView,NSAppearanceNameDarkAqua));
            CHECK([linkView hit:openPoint] == linkHit && testCount == calls);
            [linkView pressAt:openPoint];
            [linkView releaseAt:openPoint];
            CHECK(!activePanel && testCount == calls+1 && testAction == ECQuickPanelOpenLink &&
                  testSession == session && testIndex == 0 && NSApp.keyWindow == key);
        }
        CHECK(ec_quick_panel_show(60, links.bytes, links.length, true, true, fixtureEvent));
        ECQuickSurface *stale = surface();
        CHECK(paintFixture(stale,NSAppearanceNameAqua) && ec_quick_panel_select(60,1));
        [stale pressAt:fixturePoint(stale.pinRect)];
        CHECK(!activePanel && testCount == 14 && testAction == ECQuickPanelCancel);
        CHECK(ec_quick_panel_show(908,queued.bytes,queued.length,true,true,fixtureEvent));
        step = surface();
        [step wheel:-1 precise:NO point:fixturePoint([step rowRect:0])];
        CHECK(step.selected == 1 && testCount == 15 && testAction == ECQuickPanelChanged);
        NSPoint lastRow = fixturePoint([step rowRect:3]);
        [step pressAt:lastRow];
        CHECK(step.selected == 3 && testCount == 16 && testIndex == 3 && testAction == ECQuickPanelChanged);
        [step releaseAt:lastRow];
        CHECK(testCount == 16);
        [step pressAt:fixturePoint(step.closeRect)];
        CHECK(!activePanel && testCount == 17 && testAction == ECQuickPanelCancel && NSApp.keyWindow == key);
        [step releaseAt:fixturePoint(step.closeRect)];
        CHECK(testCount == 17);
        puts("Quick Paste queue rendered remaining rows, protected masked choices and cancelled on press.");
        CHECK(checkPreviewScrolling() == 0);
        CHECK(checkAnimatedPreview() == 0);
        CHECK(checkPinPaintGate() == 0);
        puts("Quick panel GIF previews passed timing, pin policy and lifecycle checks.");
        CHECK(checkPagedTextAndSwatches() == 0);
        puts("Quick Copy and Paste passed long text and color swatch checks.");
        CHECK(checkTablePreviews() == 0);
        puts("Quick Copy and Paste table previews preserved cells, scrolling and masked fallbacks.");
        CHECK(checkFilePreviews() == 0);
        CHECK(checkFinderPages() == 0);
        puts("Quick Copy and Paste paged mixed Finder images by original position and rejected stale frames.");
        puts("Quick Copy and Paste file thumbnails required an explicit click and expired on selection changes.");
        CHECK(checkRowImages() == 0);
        CHECK(checkRowActions() == 0);
        puts("Quick Paste row action labels followed painted buttons and Finder selection without exposing paths.");
        puts("Quick Copy and Paste painted visible managed thumbnails and rejected stale or masked rows.");
        puts("Quick Copy and Paste scrolled text and rich previews without switching or confirming rows.");
        puts("Quick Paste web links required a complete painted address and one explicit click.");
        puts("Quick Paste custom key labels followed language changes without affecting Quick Copy.");
        puts("Quick Paste panel interactions passed");
        puts("Quick Paste panel language changes preserved masked content, thumbnails and focus.");
        puts("Quick Paste rich text passed style, session, masking and read-only checks.");
        return 0;
    }
}
#endif
