// Private to macos_editor.m. Resolve only names from the installed family
// list, on demand on the main thread. No descriptors or paths are persisted.
#pragma once
extern bool rustshot_text_font_allowed(const uint8_t *,size_t);

static BOOL rseFontNameValid(NSString *name) {
    return [name isKindOfClass:NSString.class] && name.length && name.length <= 256 &&
        rustshot_text_font_allowed((const uint8_t *)name.UTF8String,
                                    [name lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
}
static NSString *rseSystemFontTitle(void) {
    return rseBarText(@"系统字体",@"System font");
}
static NSArray<NSString *> *rseLocalFamilies(void) {
    if (!NSThread.isMainThread) return @[];
    NSMutableArray *names = [NSMutableArray array];
    for (NSString *family in NSFontManager.sharedFontManager.availableFontFamilies)
        if (rseFontNameValid(family) && ![family isEqual:rseSystemFontTitle()]) [names addObject:family];
    [names sortUsingSelector:@selector(localizedCaseInsensitiveCompare:)];
    return names;
}
static BOOL rseSetFamily(RSEMark *mark, NSString *family) {
    if (family && ![family isKindOfClass:NSString.class]) return NO;
    if (!family.length) {
        mark.fontFamily = mark.plainFace = mark.boldFace = nil;
        return YES;
    }
    if ([family isEqual:mark.fontFamily] && mark.plainFace && mark.boldFace) return YES;
    if (!NSThread.isMainThread || !rseFontNameValid(family)) return NO;
    NSFontManager *manager = NSFontManager.sharedFontManager;
    if (![manager.availableFontFamilies containsObject:family]) return NO;
    NSFont *plain = [manager fontWithFamily:family traits:0 weight:5 size:14];
    NSFont *bold = [manager fontWithFamily:family traits:NSBoldFontMask weight:9 size:14];
    if (![plain.familyName isEqual:family]) plain = nil;
    if (![bold.familyName isEqual:family]) bold = nil;
    // Some families provide a single usable face. Do not substitute an
    // unrelated family when toggling weight.
    if (!plain && !bold) return NO;
    mark.fontFamily = family;
    mark.plainFace = (plain ?: bold).fontName;
    mark.boldFace = (bold ?: plain).fontName;
    return YES;
}
static BOOL rseSameTypography(RSEMark *a, RSEMark *b) {
    return a.regular == b.regular && a.italic == b.italic && a.underline == b.underline &&
        a.strike == b.strike && [(a.fontFamily ?: @"") isEqual:(b.fontFamily ?: @"")];
}
static BOOL rseGlyphOn(RSEMark *m, NSInteger tag) {
    switch (tag) {
        case RSEBarBold: return !m.regular;
        case RSEBarItalic: return m.italic;
        case RSEBarUnderline: return m.underline;
        case RSEBarStrike: return m.strike;
        default: return NO;
    }
}
static NSString *rseGlyphField(NSInteger tag) {
    return tag == RSEBarBold ? @"regular" : rseGlyphName(tag,NO);
}
static void rseSetGlyph(RSEMark *m, NSInteger tag, BOOL on) {
    switch (tag) {
        case RSEBarBold: m.regular = !on; break;
        case RSEBarItalic: m.italic = on; break;
        case RSEBarUnderline: m.underline = on; break;
        case RSEBarStrike: m.strike = on; break;
    }
}

// The action keeps a single guarded snapshot for as long as the menu is open.
// Do not install a global NSFontPanel, responder hook or shared selection.
typedef BOOL (^RSETypographyCommit)(NSInteger tag, NSString *family);
@interface RSEFontMenu : NSMenu
@property(nonatomic,copy) RSETypographyCommit commit;
@end
@implementation RSEFontMenu
- (void)choose:(NSMenuItem *)item {
    if (self.commit && (item.menu == self || item.menu.supermenu == self))
        self.commit(item.tag,item.representedObject);
}
@end

static NSString *rseShortFamily(NSString *title) {
    NSDictionary *style = @{NSFontAttributeName:[NSFont systemFontOfSize:12]};
    if ([title sizeWithAttributes:style].width <= 92) return title;
    NSMutableString *compact = [NSMutableString string];
    [title enumerateSubstringsInRange:NSMakeRange(0,title.length)
        options:NSStringEnumerationByComposedCharacterSequences
        usingBlock:^(NSString *part, NSRange range, NSRange enclosing, BOOL *stop) {
            NSString *trial = [compact stringByAppendingString:part];
            if ([trial sizeWithAttributes:style].width > 77) *stop = YES;
            else [compact appendString:part];
        }];
    return [compact stringByAppendingString:@"…"];
}
