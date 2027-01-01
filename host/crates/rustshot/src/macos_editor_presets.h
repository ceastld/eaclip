#pragma once
// Private to macos_editor.m. Stable names, independent of toolbar order.
// No annotation object, sampled pixel, text, file name or geometry belongs here.
extern NSData *rseReadToolFile(NSString *, int, id *);
extern BOOL rseWriteToolFile(id, NSData *);

static NSDictionary<NSNumber *,NSString *> *rsepKeys(void) {
    static NSDictionary *names;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        names = @{@(RSEPen):@"pen", @(RSEHighlight):@"highlighter", @(RSELine):@"line",
            @(RSEArrow):@"arrow", @(RSEBox):@"rectangle", @(RSEOval):@"ellipse", @(RSEText):@"text",
            @(RSENumber):@"serial", @(RSEMosaic):@"mosaic", @(RSECover):@"cover",
            @(RSESpotlight):@"spotlight", @(RSELens):@"lens", @(RSEMosaicBrush):@"mosaicBrush",
            @(RSEBlur):@"blur", @(RSEBlurBrush):@"blurBrush", @(RSEEraser):@"eraser",
            @(RSEPixelEraser):@"pixelEraser", @(RSEFillBrush):@"fillBrush", @(RSETriangle):@"triangle",
            @(RSEDiamond):@"diamond", @(RSEStar):@"star", @(RSEHighlightBox):@"highlighterRect",
            @(RSEPolyline):@"polyline"};
    });
    return names;
}

static BOOL rsepInk(RSETool tool) {
    return rsepKeys()[@(tool)] && !rseEraser(tool) && !rseFilter(tool) && tool != RSEFillBrush;
}
static BOOL rsepInteger(id value) {
    return [value isKindOfClass:NSNumber.class] &&
        CFGetTypeID((__bridge CFTypeRef)value) == CFNumberGetTypeID() &&
        !CFNumberIsFloatType((__bridge CFNumberRef)value) &&
        [value unsignedLongLongValue] <= 0xffffff;
}
// Integer-only presets. The five fields form one optional block. Older
// rectangle styles without this block retain their square linked corners.
static RSEBoxCorners rsepCorners(NSDictionary *s) {
    return (RSEBoxCorners){{[s[@"cornerTL"] unsignedIntValue]/100000.f,
                            [s[@"cornerTR"] unsignedIntValue]/100000.f,
                            [s[@"cornerBR"] unsignedIntValue]/100000.f,
                            [s[@"cornerBL"] unsignedIntValue]/100000.f},
                            [s[@"separate"] unsignedIntValue]};
}
static NSDictionary *rsepCornerFields(RSEBoxCorners c) {
    return @{@"cornerTL":@(lround(c.values[0]*100000.)),@"cornerTR":@(lround(c.values[1]*100000.)),
             @"cornerBR":@(lround(c.values[2]*100000.)),@"cornerBL":@(lround(c.values[3]*100000.)),
             @"separate":@(c.independent)};
}
// Preserve integer fields used by existing profiles. Fractional widths and
// font sizes use the same bounded fixed-point precision as corner radii.
static CGFloat rsepSize(NSDictionary *style, BOOL font) {
    NSNumber *fine = style[font ? @"fontE5" : @"widthE5"];
    return fine ? fine.doubleValue/100000. : [style[font ? @"font" : @"widthPx"] doubleValue];
}
static NSDictionary *rsepSizeFields(BOOL font, CGFloat value) {
    NSUInteger fixed = (NSUInteger)lround(value*100000);
    return fixed%100000 ? @{(font ? @"fontE5" : @"widthE5"):@(fixed)} :
        @{(font ? @"font" : @"widthPx"):@(fixed/100000)};
}
// Old files use whole percentages. Keep them readable and add fixed-point
// fields for fractional darkness and per-hole radii.
static CGFloat rsepDimming(NSDictionary *style) {
    if (style[@"levelE5"]) return [style[@"levelE5"] doubleValue]/100000.;
    return style[@"level"] ? [style[@"level"] doubleValue] : 50;
}

static BOOL rsepValidField(RSETool t, NSString *key, NSUInteger n) {
    if (t == RSESpotlight && [key isEqual:@"radiusE5"]) return n <= 5000000;
    if (t == RSESpotlight && [key isEqual:@"levelE5"]) return n <= 10000000;
    if (t == RSEBox && [key isEqual:@"separate"]) return n <= 1;
    if (t == RSEBox && [@[@"cornerTL",@"cornerTR",@"cornerBR",@"cornerBL"] containsObject:key])
        return n <= 5000000;
    if ([key isEqual:@"diameter"]) return t == RSEEraser ? n >= 12 && n <= 200 :
        (t == RSEPixelEraser || t == RSEFillBrush) && n >= 4 && n <= 80;
    if ([key isEqual:@"weight"]) return t != RSEHighlightBox && !rseEraser(t) && t != RSEFillBrush &&
        n < RSEWeightCount;
    // Weight remains the legacy four-position button index. The optional
    // physical width is the precise wheel override, including a highlighter's
    // 5x stroke. Old highlighter presets can start at 70 px.
    if ([key isEqual:@"filterPx"]) {
        if (t == RSEMosaicBrush || t == RSEBlurBrush) return n >= 16 && n <= 200;
        return (t == RSEMosaic || t == RSEBlur) && n >= (t == RSEMosaic ? 8 : 2) && n <= 64;
    }
    if ([key isEqual:@"widthPx"] || [key isEqual:@"widthE5"]) {
        NSUInteger scale = [key isEqual:@"widthE5"] ? 100000 : 1;
        if (t == RSESpotlight) return n <= 20*scale;
        if (t == RSEHighlight) return n >= 4*scale && n <= 70*scale;
        return (t == RSEPen || rseArrowTool(t) || (rseFigure(t) && t != RSEHighlightBox)) &&
            n >= scale && n <= 50*scale;
    }
    if (!rsepInk(t)) return NO;
    if ([key isEqual:@"palette"]) return n < 8;
    if ([key isEqual:@"rgb"]) return YES;
    if ([key isEqual:@"opacity"]) return t != RSECover && n <= 100;
    if ([key isEqual:@"blend"]) return rseHighlighter(t) && (n == RSEBlendMultiply || n == RSEBlendAlpha);
    if ([key isEqual:@"stroke"]) return t == RSEHighlight && n <= RSEStrokeLine;
    if ([key isEqual:@"filled"]) return rseFigure(t) && t != RSEHighlightBox && n <= 1;
    if ([key isEqual:@"smooth"]) return (t == RSEPen || t == RSEPolyline) && n <= 1;
    if ([key isEqual:@"arrow"]) return t == RSEArrow && n <= RSEADart && n != RSEALine;
    if ([key isEqual:@"dashed"]) return rseArrowTool(t) && n <= 1;
    if ([key isEqual:@"level"]) return t == RSELens ? (n == 2 || n == 3 || n == 4 || n == 6) :
        t == RSESpotlight && n <= 100;
    if ([key isEqual:@"font"]) return (t == RSEText || t == RSENumber) && n >= RSEFontMin && n <= RSEFontMax;
    if ([key isEqual:@"fontE5"]) return (t == RSEText || t == RSENumber) &&
        n >= RSEFontMin*100000 && n <= RSEFontMax*100000;
    if (t == RSENumber) return [key isEqual:@"regular"] && n <= 1;
    if (t != RSEText) return NO;
    if ([key isEqual:@"alignment"]) return n == NSTextAlignmentLeft ||
        n == NSTextAlignmentCenter || n == NSTextAlignmentRight;
    if ([key isEqual:@"strokeWidth"]) return n >= 1 && n <= RSEOutlineMax;
    if ([key isEqual:@"radius"]) return n <= RSEBackgroundRadiusMax;
    if ([key isEqual:@"alpha"]) return n <= 100;
    if ([key isEqual:@"strokeRGB"] || [key isEqual:@"backRGB"]) return YES;
    return n <= 1 && ([@[@"regular",@"italic",@"underline",@"strike",@"outline",@"background"] containsObject:key]);
}

static BOOL rsepValid(RSETool tool, NSDictionary *style) {
    if (!rsepKeys()[@(tool)] || ![style isKindOfClass:NSDictionary.class] || !style.count ||
        (style[@"rgb"] && style[@"palette"]) || (style[@"fontE5"] && style[@"font"]) ||
        (style[@"widthE5"] && style[@"widthPx"])) return NO;
    for (NSString *field in style) {
        if ([field isEqual:@"family"]) {
            if ((tool != RSEText && tool != RSENumber) || !rseFontNameValid(style[field])) return NO;
            continue;
        }
        NSNumber *value = style[field];
        if (!rsepInteger(value) || !rsepValidField(tool,field,value.unsignedIntegerValue)) return NO;
    }
    if (tool == RSESpotlight && style[@"level"] && style[@"levelE5"]) return NO;
    if (tool == RSEBox) {
        NSUInteger fields = 0;
        for (NSString *key in @[@"cornerTL",@"cornerTR",@"cornerBR",@"cornerBL",@"separate"])
            fields += style[key] != nil;
        if (fields && (fields != 5 || !rseValidCorners(rsepCorners(style)))) return NO;
    }
    return !([style[@"arrow"] integerValue] == RSEADart && [style[@"dashed"] boolValue]);
}

static NSDictionary *rsepDecode(NSData *data) {
    if (!data) return nil;
    if (!data.length) return @{};
    NSDictionary *json = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
    if (![json isKindOfClass:NSDictionary.class] || json.count != 2 ||
        !rsepInteger(json[@"version"]) || ![json[@"version"] isEqual:@1]) return nil;
    NSDictionary *values = json[@"tools"];
    if (![values isKindOfClass:NSDictionary.class] || values.count > rsepKeys().count) return nil;
    for (NSString *name in values) {
        NSNumber *tool = [rsepKeys() allKeysForObject:name].firstObject;
        if (!tool || !rsepValid(tool.integerValue,values[name])) return nil;
    }
    return values;
}

@interface RSEToolPresets : NSObject
@property(nonatomic,strong) id storage;
@property(nonatomic,strong) NSMutableDictionary<NSString *,NSDictionary *> *styles;
@property(nonatomic) BOOL dirty;
- (NSDictionary *)style:(RSETool)tool;
- (void)remember:(RSETool)tool changes:(NSDictionary *)changes;
- (void)flush;
@end

// The editor and the stitched canvas share one profile on the main thread.
// Only an immutable snapshot is submitted when closing, never per slider tick.
static dispatch_queue_t rsepQueue(void) {
    static dispatch_queue_t queue;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        queue = dispatch_queue_create("cc.alinko.rustshot.tool-styles",DISPATCH_QUEUE_SERIAL);
    });
    return queue;
}

@implementation RSEToolPresets
- (instancetype)init {
    if ((self = [super init])) _styles = [NSMutableDictionary dictionary];
    return self;
}
- (NSDictionary *)style:(RSETool)tool {
    NSString *name = rsepKeys()[@(tool)];
    return name ? _styles[name] : nil;
}
- (void)remember:(RSETool)tool changes:(NSDictionary *)changes {
    NSString *name = rsepKeys()[@(tool)];
    if (!name || !changes.count) return;
    if (changes[@"family"] && ![changes[@"family"] isEqual:@""] &&
        (!rseFontNameValid(changes[@"family"]) || !NSThread.isMainThread ||
         ![NSFontManager.sharedFontManager.availableFontFamilies containsObject:changes[@"family"]])) return;
    NSMutableDictionary *style = [_styles[name] mutableCopy] ?: [NSMutableDictionary dictionary];
    // Only a tool with no previous section gets the new default. Remember
    // it even on a width-only edit, without persisting sampled canvas ink.
    if (rseHighlighter(tool) && !_styles[name]) {
        RSEBlendStyle fresh = rustshot_highlighter_style(RSEBlendInitial);
        style[@"blend"] = @(rseBlendMode(nil));
        style[@"rgb"] = @(fresh.rgb);
    }
    if (tool == RSESpotlight && !_styles[name]) {
        style[@"weight"] = @0;
        style[@"rgb"] = @0xffffff;
    }
    if (changes[@"level"]) [style removeObjectForKey:@"levelE5"];
    if (changes[@"levelE5"]) [style removeObjectForKey:@"level"];
    if (changes[@"rgb"]) [style removeObjectForKey:@"palette"];
    if (changes[@"palette"]) [style removeObjectForKey:@"rgb"];
    if (changes[@"weight"]) {
        [style removeObjectsForKeys:@[@"widthE5",@"fontE5",@"filterPx"]];
        [style removeObjectForKey:@"widthPx"];
        if (tool == RSEText || tool == RSENumber) [style removeObjectForKey:@"font"];
    }
    if (changes[@"font"]) [style removeObjectForKey:@"fontE5"];
    if (changes[@"fontE5"]) [style removeObjectForKey:@"font"];
    if (changes[@"widthPx"]) [style removeObjectForKey:@"widthE5"];
    if (changes[@"widthE5"]) [style removeObjectForKey:@"widthPx"];
    [style addEntriesFromDictionary:changes];
    // An explicit reset removes the optional family field, so old profiles
    // without a family still mean the system font. No label or file is saved.
    if ((tool == RSEText || tool == RSENumber) && [changes[@"family"] isEqual:@""]) {
        [style removeObjectForKey:@"family"];
        if (!style.count) {
            if (_styles[name]) { [_styles removeObjectForKey:name]; _dirty = YES; }
            return;
        }
    }
    if (!rsepValid(tool,style) || [style isEqual:_styles[name]]) return;
    _styles[name] = style.copy;
    _dirty = YES;
}
- (void)flush {
    if (!_dirty || !_storage) return;
    id token = _storage;
    NSDictionary *snapshot = @{@"version":@1,@"tools":_styles.copy};
    _dirty = NO;
    dispatch_async(rsepQueue(), ^{
        @autoreleasepool {
            @try {
                NSData *data = [NSJSONSerialization dataWithJSONObject:snapshot options:0 error:NULL];
                if (data.length && rsepDecode(data)) rseWriteToolFile(token,data);
            } @catch (NSException *error) {}
        }
    });
}
@end

static RSEToolPresets *rsepProfile;
static RSEToolPresets *rsepLoad(NSString *root, int dir) {
    RSEToolPresets *profile = [RSEToolPresets new];
    @try {
        id token = nil;
        NSDictionary *styles = rsepDecode(rseReadToolFile(root,dir,&token));
        if (styles) {
            profile.styles = styles.mutableCopy;
            profile.storage = token;
        }
    } @catch (NSException *error) {}
    return profile;
}

void rustshot_editor_presets_install(NSString *root, int dir) {
    if (!rsepProfile && NSThread.isMainThread) rsepProfile = rsepLoad(root,dir);
}

static void rsepApplyText(RSEMark *m, NSDictionary *style) {
    m.fontSize = rsepSize(style,YES);
    m.regular = [style[@"regular"] boolValue];
    if (!rseSetFamily(m,style[@"family"])) rseSetFamily(m,nil);
    if (m.tool == RSENumber) return;
    m.italic = [style[@"italic"] boolValue];
    m.underline = [style[@"underline"] boolValue];
    m.strike = [style[@"strike"] boolValue];
    m.alignment = [style[@"alignment"] integerValue];
    RSETextDecoration d = rseDecoration(m);
    d.outline = [style[@"outline"] boolValue];
    d.background = [style[@"background"] boolValue];
    if (style[@"strokeWidth"]) d.width = [style[@"strokeWidth"] unsignedIntegerValue];
    if (style[@"alpha"]) d.alpha = [style[@"alpha"] unsignedIntegerValue];
    if (style[@"radius"]) d.radius = [style[@"radius"] unsignedIntegerValue];
    if (style[@"strokeRGB"]) d.outlineRGB = [style[@"strokeRGB"] unsignedIntValue];
    if (style[@"backRGB"]) d.backgroundRGB = [style[@"backRGB"] unsignedIntValue];
    m.decoration = d;
}

static NSDictionary *rsepTextFields(RSEMark *m) {
    RSETextDecoration d = rseDecoration(m);
    NSMutableDictionary *fields = [@{@"regular":@((int)m.regular),@"italic":@((int)m.italic),
        @"underline":@((int)m.underline),@"strike":@((int)m.strike),@"family":m.fontFamily ?: @"",
        @"alignment":@(m.alignment),@"opacity":@(rseMarkOpacity(m)),@"outline":@((int)d.outline),
        @"background":@((int)d.background),@"strokeWidth":@(d.width),@"alpha":@(d.alpha),
        @"radius":@(d.radius),@"strokeRGB":@(d.outlineRGB),@"backRGB":@(d.backgroundRGB)} mutableCopy];
    [fields addEntriesFromDictionary:rsepSizeFields(YES,rseFontSize(m))];
    return fields;
}
