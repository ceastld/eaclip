#pragma once

// Shared by the `Find on Image` sheet and the pin's Find panel. Keep
// geometry in native pixels. The editor flips Y only at the final vertex.
typedef NS_ENUM(NSInteger, RSFindStyle) {
    RSFindHighlight, RSFindUnderline, RSFindWave, RSFindStrike
};
typedef struct { RSFindStyle style; uint32_t selected; } RSFindInk;
typedef NSString *(*RSMarkText)(NSString *, NSString *);
static const uint32_t rsMarkColors[] = {0,0xff4b5c,0xffd54f,0x30b884,0x378de5,0x20252b};
enum { RSMarkColorCount = sizeof(rsMarkColors)/sizeof(*rsMarkColors), RSColorTag = 101 };
static inline uint32_t rsMarkRGB(RSFindInk ink, uint32_t yellow) {
    return ink.selected ?: (ink.style == RSFindHighlight ? yellow : rsMarkColors[1]);
}
static NSArray<NSString *> *rsMarkNames(RSMarkText tr) {
    return @[tr(@"高亮",@"Highlight"),tr(@"下划线",@"Underline"),
             tr(@"波浪线",@"Wavy Underline"),tr(@"删除线",@"Strikethrough")];
}
static NSArray<NSString *> *rsMarkColorNames(RSMarkText tr) {
    return @[tr(@"默认（黄底、红线）",@"Default (yellow fill, red lines)"),
        tr(@"红色",@"Red"),tr(@"黄色",@"Yellow"),tr(@"绿色",@"Green"),
        tr(@"蓝色",@"Blue"),tr(@"黑色",@"Black")];
}
static NSImage *rsMarkSwatch(uint32_t rgb) {
    return [NSImage imageWithSize:NSMakeSize(14,14) flipped:NO drawingHandler:^BOOL(NSRect bounds) {
        NSBezierPath *chip = [NSBezierPath bezierPathWithOvalInRect:NSInsetRect(bounds,1,1)];
        [[NSColor colorWithSRGBRed:((rgb>>16)&255)/255. green:((rgb>>8)&255)/255.
                               blue:(rgb&255)/255. alpha:1] setFill];
        [chip fill];
        [NSColor.separatorColor setStroke];
        [chip stroke];
        return YES;
    }];
}

// A palette item never applies the marks. The separate, labelled action
// button commits the entire batch. Hits keep only measured ranges and boxes.
static NSMenu *rsFindMarkMenu(id target, SEL action, RSPinHits *hits, RSFindInk ink,
                              uint32_t yellow, RSMarkText tr) {
    NSMenu *menu = [[NSMenu alloc] initWithTitle:tr(@"标记样式和颜色",@"Mark Style and Color")];
    menu.autoenablesItems = NO;
    NSArray *names = rsMarkNames(tr);
    for (NSInteger i=RSFindHighlight; i<=RSFindStrike; ++i) {
        NSMenuItem *item = [menu addItemWithTitle:names[i] action:action keyEquivalent:@""];
        item.target = target;
        item.tag = i;
        item.image = rsMarkSwatch(rsMarkRGB((RSFindInk){i,ink.selected},yellow));
        item.state = ink.style == i ? NSControlStateValueOn : NSControlStateValueOff;
        item.representedObject = hits;
    }
    [menu addItem:NSMenuItem.separatorItem];
    NSArray *colors = rsMarkColorNames(tr);
    for (NSInteger i=0; i<RSMarkColorCount; ++i) {
        NSMenuItem *item = [menu addItemWithTitle:colors[i] action:action keyEquivalent:@""];
        item.target = target;
        item.tag = RSColorTag+i;
        if (i) item.image = rsMarkSwatch(rsMarkColors[i]);
        item.state = ink.selected == rsMarkColors[i] ? NSControlStateValueOn : NSControlStateValueOff;
        item.representedObject = hits;
    }
    return menu;
}
static BOOL rsFindChooseMark(NSMenuItem *item, RSPinHits *hits, RSFindInk *ink) {
    if (!item.enabled || !hits.count || hits.truncated || item.representedObject != hits) return NO;
    if (item.tag >= RSFindHighlight && item.tag <= RSFindStrike) ink->style = item.tag;
    else if (item.tag >= RSColorTag && item.tag < RSColorTag+RSMarkColorCount)
        ink->selected = rsMarkColors[item.tag-RSColorTag];
    else return NO;
    return YES;
}
static void rsFindShowMark(NSButton *apply, NSButton *options, RSFindInk ink, uint32_t yellow, RSMarkText tr) {
    apply.title = @[tr(@"高亮全部",@"Highlight All"),tr(@"全部加下划线",@"Underline All"),
        tr(@"全部加波浪线",@"Wavy Underline"),tr(@"全部加删除线",@"Strike All")][ink.style];
    apply.toolTip = tr(@"标记所有匹配项，部分识别框包含整词或整行。⌘Z 整批撤销。",
        @"Mark all matches. Some boxes cover an entire word or line. Undo the batch with ⌘Z.");
    options.title = @"▾";
    options.image = rsMarkSwatch(rsMarkRGB(ink,yellow));
    options.imagePosition = NSImageLeading;
    options.toolTip = tr(@"选择标记样式和颜色",@"Choose mark style and color");
    [options setAccessibilityLabel:options.toolTip];
}

static inline BOOL rsMarkValidBox(CGRect rect) {
    return isfinite(rect.origin.x) && isfinite(rect.origin.y) && isfinite(rect.size.width) &&
        isfinite(rect.size.height) && rect.size.width > 0 && rect.size.height > 0 &&
        CGRectContainsRect(CGRectMake(0,0,1,1),rect);
}
static inline CGFloat rsMarkWidth(CGRect rect) {
    return MAX(1,MIN(4,round(rect.size.height*.1)));
}
static inline CGFloat rsMarkLineOffset(CGRect rect, CGFloat width, BOOL strike) {
    return strike ? round((rect.size.height-width)*.45) : 0;
}
static inline NSUInteger rsMarkWaveSteps(CGRect rect) {
    CGFloat wavelength = MAX(5,MIN(12,rect.size.height*.45));
    return 8*(NSUInteger)MAX(1,round(rect.size.width/wavelength));
}
static inline CGFloat rsMarkWaveHeight(CGRect rect, CGFloat width, NSUInteger i) {
    CGFloat amplitude = MIN((rect.size.height-width)/2,MIN(rect.size.width*.12,
        MAX(1,MIN(1.8,rect.size.height*.065))));
    return width/2 + amplitude*(1+sin((i%8)*(M_PI/4)));
}

#ifdef RUSTSHOT_SMOKE
static BOOL rsFindMenuSmoke(NSMenu *menu, NSInteger tag, id target) {
    NSMenuItem *item = [menu itemWithTag:tag];
    return menu.numberOfItems == 5+RSMarkColorCount && item.enabled && item.target == target &&
        item.action && [NSApp sendAction:item.action to:item.target from:item];
}

// The same three hits for "a" in rsDirectReadingFixture(), from two
// independent renderers. Check actual blue pixels and their vertical span.
static BOOL rsFindBlueMatches(NSData *rgba, NSUInteger w, NSUInteger h, RSFindStyle style) {
    if (!w || !h || rgba.length != 4*w*h) return NO;
    NSUInteger count[3] = {0}, min = h, max = 0;
    const uint8_t *p = rgba.bytes;
    for (NSUInteger y=0; y<h; ++y) for (NSUInteger x=0; x<w; ++x, p+=4) {
        if (p[0]+8 >= p[2]) continue; // white source, neutral cover or antialias fringe
        if (p[0] >= p[1] || p[1] >= p[2] || p[3] != 255) return NO;
        BOOL top = y < h/2;
        CGFloat u = (x+.5)/w, v = (y+.5)/h;
        if (top && u >= .14 && u <= .36 && v >= .25 && v <= .39) ++count[0];
        else if (!top && u >= .09 && u <= .36 && v >= .67 && v <= .81) ++count[1];
        else if (!top && u >= .39 && u <= .61 && v >= .67 && v <= .81) ++count[2];
        else return NO;
        if (top) { min = MIN(min,y); max = MAX(max,y); }
    }
    if (!count[0] || !count[1] || !count[2]) return NO;
    if (style == RSFindHighlight) return max-min >= 10;
    if (style == RSFindWave) return max-min >= 1 && min > .31*h;
    if (style == RSFindStrike) return max-min <= 1 && min >= .29*h && max < .35*h;
    return style == RSFindUnderline && max-min <= 1 && min >= .36*h;
}
#endif
