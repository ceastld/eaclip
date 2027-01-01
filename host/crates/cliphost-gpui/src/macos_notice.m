// Main-thread AppKit notices. Only a token and an explicit user command go
// back to the host. No panel reads the pasteboard, loads a file or takes focus.
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import <dispatch/dispatch.h>
#import "macos_swatch.h"
#ifndef EACLIP_NOTICE_SMOKE
#import <ApplicationServices/ApplicationServices.h>
extern void *eaclip_notice_snapshot(int32_t pid);
#endif
#include <stdatomic.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

typedef void (*ECNoticeEvent)(uint64_t, uint32_t);
enum { ECDismiss, ECCopy, ECFavorite, ECPin, ECAnnotate, ECHistory, ECEditItem, ECOpenLink,
       ECPaste, ECOpenFolder };
typedef enum { ECTopRight, ECBottomRight, ECBottomCenter } ECPlacement;

void ec_notice_close(uint64_t token);
void ec_notice_close_all(void);

// Only the main thread may change this value. The worker reads it right
// before writing or invoking Paste. Odd epochs identify enabled sessions.
static _Atomic(uint64_t) pasteEpoch;
uint64_t ec_notice_paste_epoch(void) { return atomic_load(&pasteEpoch); }

#ifdef EACLIP_NOTICE_SMOKE
static BOOL fixtureTrusted;
static unsigned fixtureSnapshots;
static NSTimeInterval fixtureTime;
static NSRect fixtureScreen;
static NSPoint fixtureMouse;
static NSTimeInterval clockNow(void) { return fixtureTime; }
static NSPoint pointer(void) { return fixtureMouse; }
static NSRect screenBounds(void) { return fixtureScreen; }
#else
static NSTimeInterval clockNow(void) { return NSProcessInfo.processInfo.systemUptime; }
static NSPoint pointer(void) { return NSEvent.mouseLocation; }

static NSRect screenBounds(void) {
    NSPoint point = pointer();
    NSScreen *screen = NSScreen.mainScreen ?: NSScreen.screens.firstObject;
    for (NSScreen *candidate in NSScreen.screens) {
        if (NSPointInRect(point, candidate.frame)) { screen = candidate; break; }
    }
    if (!screen) return NSZeroRect;
    NSRect bounds = screen.visibleFrame;
    if (@available(macOS 12.0, *)) {
        NSEdgeInsets inset = screen.safeAreaInsets;
        NSRect safe = screen.frame;
        safe.origin.x += inset.left;
        safe.origin.y += inset.bottom;
        safe.size.width -= inset.left + inset.right;
        safe.size.height -= inset.top + inset.bottom;
        bounds = NSIntersectionRect(bounds, safe);
    }
    return bounds;
}
#endif

static BOOL isFlag(id value) {
    return [value isKindOfClass:NSNumber.class] &&
        CFGetTypeID((__bridge CFTypeRef)value) == CFBooleanGetTypeID();
}

static BOOL validSwatch(NSArray *rgba) {
    if (![rgba isKindOfClass:NSArray.class] || rgba.count != 4) return NO;
    for (NSNumber *n in rgba)
        if (![n isKindOfClass:NSNumber.class] || isFlag(n) || !isfinite(n.doubleValue) ||
            n.doubleValue < 0 || n.doubleValue > 255 || n.doubleValue != floor(n.doubleValue)) return NO;
    return YES;
}

static NSString *displayText(NSString *text, NSUInteger limit) {
    if (![text isKindOfClass:NSString.class]) return @"";
    if (text.length > limit) {
        NSRange prefix = [text rangeOfComposedCharacterSequencesForRange:NSMakeRange(0,limit)];
        text = [[text substringWithRange:prefix] stringByAppendingString:@"…"];
    }
    NSString *line = [[text componentsSeparatedByCharactersInSet:NSCharacterSet.controlCharacterSet]
        componentsJoinedByString:@" "];
    return [line stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
}

static NSDictionary *readNotice(const uint8_t *bytes, size_t len) {
    if (!bytes || !len || len > 64 * 1024) return nil;
    NSData *data = [NSData dataWithBytes:bytes length:len];
    NSDictionary *model = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
    if (![model isKindOfClass:NSDictionary.class]) return nil;
    for (NSString *key in @[@"english", @"copy", @"image", @"annotate", @"pinnable", @"masked"])
        if (!isFlag(model[key])) return nil;
    if (model[@"link"] && !isFlag(model[@"link"])) return nil;
    if (model[@"paste"] && !isFlag(model[@"paste"])) return nil;
    if (model[@"folder"] && !isFlag(model[@"folder"])) return nil;
    if (model[@"swatch"] && !validSwatch(model[@"swatch"])) return nil;
    NSNumber *duration = model[@"durationMs"];
    if (duration && (![duration isKindOfClass:NSNumber.class] || isFlag(duration) ||
                     !isfinite(duration.doubleValue))) return nil;
    if (![model[@"copy"] boolValue] && ![model[@"masked"] boolValue] &&
        !displayText(model[@"title"],160).length && !displayText(model[@"summary"],600).length) return nil;
    return model;
}

// Native controls remain discoverable with VoiceOver and honor the system
// appearance. Neither a click nor the panel's first mouse promotes it to key.
@interface ECNoticeButton : NSButton
@end
@implementation ECNoticeButton
- (BOOL)acceptsFirstResponder { return NO; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)needsPanelToBecomeKey { return NO; }
- (BOOL)mouseDownCanMoveWindow { return NO; }
- (void)drawRect:(NSRect)dirty {
    BOOL down = [self.cell isHighlighted];
    if (self.tag != ECDismiss || down) {
        NSColor *base = self.tag == ECCopy && self.enabled ? NSColor.controlAccentColor : NSColor.labelColor;
        [[base colorWithAlphaComponent:down ? .20 : (self.enabled ? .09 : .035)] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:self.bounds xRadius:7 yRadius:7] fill];
    }
    [super drawRect:dirty];
}
@end

// An actionable destination must fit completely in the existing summary
// area. Draw measured ASCII lines directly so a field editor, tail ellipsis
// or automatic link detector cannot change what the user is asked to open.
static NSArray<NSAttributedString *> *addressLines(NSString *address, NSRect area) {
    if (!address.length || address.length > 120 ||
        ![address canBeConvertedToEncoding:NSASCIIStringEncoding] ||
        [address rangeOfCharacterFromSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].location != NSNotFound ||
        [address rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location != NSNotFound ||
        !([address hasPrefix:@"https://"] || [address hasPrefix:@"http://"])) return nil;
    NSURL *url = [NSURL URLWithString:address];
    if (!url.host.length || url.user || url.password || ![url.absoluteString isEqual:address]) return nil;
    NSDictionary *attributes = @{
        NSFontAttributeName:[NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular],
        NSForegroundColorAttributeName:NSColor.labelColor, NSLigatureAttributeName:@0,
    };
    CGFloat advance = ceil([@"M" sizeWithAttributes:attributes].width);
    if (advance <= 0 || NSWidth(area) <= advance + 2) return nil;
    NSUInteger columns = (NSUInteger)floor((NSWidth(area)-2)/advance);
    if (address.length > columns*2) return nil;
    NSMutableArray *lines = [NSMutableArray array];
    for (NSUInteger start = 0; start < address.length; start += columns) {
        NSRange part = NSMakeRange(start,MIN(columns,address.length-start));
        NSAttributedString *line = [[NSAttributedString alloc] initWithString:
            [address substringWithRange:part] attributes:attributes];
        if (ceil(line.size.width)+2 > NSWidth(area) || ceil(line.size.height) > NSHeight(area)/2) return nil;
        [lines addObject:line];
    }
    return lines;
}

@interface ECNoticeSurface : NSView
@property(nonatomic,copy) NSArray<NSAttributedString *> *lines;
@property(nonatomic,copy) NSArray<NSNumber *> *swatch;
@property(nonatomic) NSRect addressFrame;
@property(nonatomic) BOOL painted;
- (NSString *)destination;
@end
@implementation ECNoticeSurface
- (NSString *)destination {
    NSMutableString *address = [NSMutableString string];
    for (NSAttributedString *line in _lines) [address appendString:line.string];
    return address;
}
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return NO; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)needsPanelToBecomeKey { return NO; }
- (BOOL)mouseDownCanMoveWindow { return NO; }
- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    self.needsDisplay = YES;
}
- (void)drawRect:(NSRect)dirty {
    NSBezierPath *outline = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,.5,.5)
        xRadius:14 yRadius:14];
    [NSColor.windowBackgroundColor setFill];
    [outline fill];
    [NSColor.separatorColor setStroke];
    [outline stroke];
    if (_swatch) drawSwatch(_swatch, NSMakeRect(13,13,21,21),5);
    if (_lines.count && NSContainsRect(self.bounds,_addressFrame)) {
        CGFloat y = NSMinY(_addressFrame);
        for (NSAttributedString *line in _lines) {
            [line drawAtPoint:NSMakePoint(NSMinX(_addressFrame)+1,y)];
            y += NSHeight(_addressFrame)/2;
        }
        if (NSContainsRect(dirty,_addressFrame)) _painted = YES;
    }
}
@end

@interface ECNoticePanel : NSPanel
@property(nonatomic) uint64_t token, pasteEpoch;
@property(nonatomic) BOOL takingTarget;
@property(nonatomic) ECNoticeEvent notify;
@property(nonatomic) ECPlacement placement;
@property(nonatomic) NSRect work, position;
@property(nonatomic) NSTimeInterval lastTick, remaining, deadline;
@property(nonatomic) BOOL english, busy, succeeded, allowPreview, opening;
@property(nonatomic,strong) NSTextField *heading, *summary;
@property(nonatomic,strong) NSImageView *icon;
@property(nonatomic,strong) NSArray<ECNoticeButton *> *actions;
- (void)build:(NSDictionary *)model width:(CGFloat)width;
- (void)retire;
- (void)selectCommand:(ECNoticeButton *)sender;
@end

// Oldest first. Each panel keeps its original monitor even if the pointer
// moves before the next notice. Display and Space changes retire all notices.
static NSMutableArray<ECNoticePanel *> *stack;
static NSTimer *ticker;

static ECNoticePanel *findNotice(uint64_t token) {
    if (token) for (ECNoticePanel *card in stack) if (card.token == token) return card;
    return nil;
}

static BOOL expired(ECNoticePanel *card, NSTimeInterval time, NSPoint mouse) {
    if (time >= card.deadline) return YES;
    if (!card.busy && !NSPointInRect(mouse, card.position))
        card.remaining -= MAX(0.,time-card.lastTick);
    card.lastTick = time;
    return card.remaining <= 0.;
}

static ECNoticePanel *liveNotice(uint64_t token) {
    ECNoticePanel *card = findNotice(token);
    if (card && expired(card,clockNow(),pointer())) {
        ec_notice_close(token);
        return nil;
    }
    return card;
}

static NSImage *symbol(NSString *name, CGFloat size) {
    NSImage *image = [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
    return [image imageWithSymbolConfiguration:
        [NSImageSymbolConfiguration configurationWithPointSize:size weight:NSFontWeightMedium]] ?: image;
}

static NSTextField *label(NSRect frame, NSString *text, BOOL heading) {
    NSTextField *field = heading ? [NSTextField labelWithString:text] : [NSTextField wrappingLabelWithString:text];
    field.frame = frame;
    field.font = [NSFont systemFontOfSize:heading ? 13 : 12
        weight:heading ? NSFontWeightSemibold : NSFontWeightRegular];
    field.textColor = heading ? NSColor.labelColor : NSColor.secondaryLabelColor;
    field.maximumNumberOfLines = heading ? 1 : 2;
    field.lineBreakMode = NSLineBreakByTruncatingTail;
    field.editable = NO;
    field.selectable = NO;
    return field;
}

@implementation ECNoticePanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
- (void)close {
    if (self.notify) ec_notice_close(self.token);
    else [super close];
}

- (ECNoticeButton *)button:(NSInteger)tag icon:(NSString *)name title:(NSString *)title help:(NSString *)help {
    ECNoticeButton *button = [[ECNoticeButton alloc] initWithFrame:NSZeroRect];
    button.tag = tag;
    button.target = self;
    button.action = @selector(selectCommand:);
    [button setButtonType:NSButtonTypeMomentaryPushIn];
    button.bordered = NO;
    button.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
    button.title = title;
    button.image = symbol(name,12);
    button.imagePosition = !button.image ? NSNoImage : title.length ? NSImageLeft : NSImageOnly;
    button.contentTintColor = tag == ECCopy ? NSColor.controlAccentColor : NSColor.labelColor;
    button.toolTip = help;
    [button setAccessibilityLabel:help];
    [button setAccessibilityHelp:help];
    [self.contentView addSubview:button];
    return button;
}

- (void)build:(NSDictionary *)model width:(CGFloat)width {
    self.releasedWhenClosed = NO;
    self.restorable = NO;
    self.opaque = NO;
    self.backgroundColor = NSColor.clearColor;
    self.hasShadow = YES;
    self.movable = NO;
    self.hidesOnDeactivate = NO;
    self.becomesKeyOnlyIfNeeded = YES;
    self.excludedFromWindowsMenu = YES;
    self.level = NSStatusWindowLevel;
    self.animationBehavior = NSWindowAnimationBehaviorNone;
    self.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    self.title = @"EaClip";
    self.contentView = [[ECNoticeSurface alloc] initWithFrame:self.contentView.bounds];
    self.contentView.autoresizesSubviews = NO;

    NSString *placement = model[@"placement"];
    self.placement = [placement isEqual:@"bottom-center"] ? ECBottomCenter :
        [placement isEqual:@"bottom-right"] ? ECBottomRight : ECTopRight;
    NSTimeInterval duration = [model[@"durationMs"] doubleValue] / 1000.;
    self.remaining = duration > 0 ? MIN(60.,duration) : 3.2;
    self.lastTick = clockNow();
    self.deadline = self.lastTick + 60.;
    BOOL en = self.english = [model[@"english"] boolValue];
    BOOL copyCard = [model[@"copy"] boolValue], masked = [model[@"masked"] boolValue];
    self.allowPreview = copyCard && !masked && [model[@"image"] boolValue];
    NSString *title = masked ? @"" : displayText(model[@"title"],160);
    if (!title.length) title = copyCard ? (en ? @"Copied" : @"已复制") : @"EaClip";
    NSString *detail = masked ? (en ? @"Content hidden" : @"内容已隐藏") :
        displayText(model[@"summary"],600);
    ECNoticeSurface *body = (ECNoticeSurface *)self.contentView;
    if (copyCard && !masked && !self.allowPreview && [model[@"link"] boolValue] &&
        [detail isEqual:model[@"summary"]]) {
        body.addressFrame = NSMakeRect(43,34,width-55,34);
        body.lines = addressLines(detail,body.addressFrame);
    }
    if (copyCard && !masked && !self.allowPreview && ![model[@"link"] boolValue] &&
        detail.length && [detail isEqual:model[@"summary"]]) body.swatch = model[@"swatch"];
    NSString *kind = model[@"kind"];
    BOOL warning = [kind isEqual:@"warning"], error = [kind isEqual:@"error"];
    NSString *glyph = masked ? @"lock.fill" : copyCard ? (self.allowPreview ? @"photo" : @"doc.on.doc") :
        error ? @"xmark.circle.fill" : warning ? @"exclamationmark.triangle.fill" :
        [kind isEqual:@"success"] ? @"checkmark.circle.fill" : @"info.circle.fill";

    NSMutableArray<ECNoticeButton *> *buttons = [NSMutableArray array];
    if (copyCard) {
        [buttons addObject:[self button:ECCopy icon:@"doc.on.doc" title:en ? @"Copy" : @"复制"
            help:en ? @"Copy this item again" : @"再次复制此条内容"]];
        uint64_t epoch = ec_notice_paste_epoch();
        if (!masked && [model[@"paste"] boolValue] && (epoch & 1)) {
            self.pasteEpoch = epoch;
            [buttons addObject:[self button:ECPaste icon:@"doc.on.clipboard" title:en ? @"Paste" : @"粘贴"
                help:en ? @"Paste into the focused text field of another app" : @"粘贴到其他应用的当前文本框"]];
        }
        [buttons addObject:[self button:ECFavorite icon:@"star" title:en ? @"Favorite" : @"收藏"
            help:en ? @"Save to the root of Favorites" : @"收藏到总目录"]];
        if (!masked)
            [buttons addObject:[self button:ECEditItem icon:@"square.and.pencil" title:en ? @"Edit" : @"编辑"
                help:en ? @"Edit this history item" : @"编辑这条历史记录"]];
        if (!masked && [model[@"pinnable"] boolValue])
            [buttons addObject:[self button:ECPin icon:@"pin" title:en ? @"Pin" : @"贴图"
                help:en ? @"Pin to the desktop" : @"贴到桌面"]];
        if (self.allowPreview && [model[@"annotate"] boolValue])
            [buttons addObject:[self button:ECAnnotate icon:@"pencil.tip" title:en ? @"Annotate" : @"标注"
                help:en ? @"Annotate this image" : @"标注图片"]];
        if (!masked && [model[@"folder"] boolValue] && ![model[@"link"] boolValue] && !body.swatch) {
            NSString *folderTitle = width < 270 ? (en ? @"Folder" : @"所在文件夹")
                                               : (en ? @"Open folder" : @"打开所在文件夹");
            [buttons addObject:[self button:ECOpenFolder icon:@"folder" title:folderTitle
                help:en ? @"Open the first item's containing folder in Finder" : @"在访达中打开首项所在文件夹"]];
        }
        if (body.lines.count) {
            ECNoticeButton *link = [self button:ECOpenLink icon:@"arrow.up.right" title:en ? @"Open" : @"打开"
                help:en ? @"Open this web address" : @"打开这个网址"];
            [link setAccessibilityHelp:detail];
            [buttons addObject:link];
        }
        [buttons addObject:[self button:ECHistory icon:@"clock.arrow.circlepath" title:en ? @"History" : @"历史"
            help:en ? @"Open clipboard history" : @"打开剪贴板历史"]];
    }
    self.actions = buttons;
    CGFloat widest = 55;
    for (ECNoticeButton *button in buttons) {
        CGFloat textWidth = [button.title sizeWithAttributes:@{NSFontAttributeName:button.font}].width;
        widest = MAX(widest,ceil(textWidth)+32);
    }
    // Balance wrapped actions, including the English eight-button image card.
    NSUInteger capacity = MAX(1,(NSUInteger)floor((width-16)/(widest+6)));
    NSUInteger rows = MAX(1,(buttons.count+capacity-1)/capacity);
    NSUInteger columns = MAX(1,(buttons.count+rows-1)/rows);
    CGFloat y = 70;
    for (NSUInteger i=0; i<buttons.count; ++i) {
        NSUInteger column = i%columns;
        NSUInteger count = MIN(columns,buttons.count-i+column);
        CGFloat w = floor((width-16)/count)-6;
        y = 70+(i/columns)*31;
        buttons[i].frame = NSMakeRect(11+column*(w+6),y,w,26);
    }
    CGFloat height = copyCard ? y+37 : 70;
    [self setContentSize:NSMakeSize(width,height)];
    self.icon = [[NSImageView alloc] initWithFrame:
        self.allowPreview ? NSMakeRect(12,11,48,48) : NSMakeRect(13,13,21,21)];
    self.icon.image = body.swatch ? nil : symbol(glyph,17);
    self.icon.imageScaling = NSImageScaleProportionallyDown;
    self.icon.contentTintColor = error ? NSColor.systemRedColor :
        warning ? NSColor.systemOrangeColor : [kind isEqual:@"success"] ? NSColor.systemGreenColor : NSColor.controlAccentColor;
    [self.icon setAccessibilityElement:NO];
    [self.contentView addSubview:self.icon];
    CGFloat left = self.allowPreview ? 70 : 43;
    self.heading = label(NSMakeRect(left,10,width-left-38,19),title,YES);
    self.summary = label(NSMakeRect(left,31,width-left-12,34),detail,NO);
    self.summary.hidden = body.lines.count > 0;
    [self.contentView addSubview:self.heading];
    [self.contentView addSubview:self.summary];
    ECNoticeButton *close = [self button:ECDismiss icon:@"xmark" title:@"" help:en ? @"Dismiss" : @"关闭"];
    if (!close.image) close.title = @"×";
    close.frame = NSMakeRect(width-34,5,28,28);
}

- (void)selectCommand:(ECNoticeButton *)sender {
    // The callback can close this panel and present another before returning.
    __attribute__((objc_precise_lifetime)) ECNoticePanel *owner = self;
    if (!owner.notify || liveNotice(owner.token) != owner || sender.target != owner) return;
    NSInteger command = sender.tag;
    if (command == ECDismiss) { ec_notice_close(owner.token); return; }
    if (owner.busy || owner.succeeded || !sender.enabled || ![owner.actions containsObject:sender] ||
        sender.hidden || command < ECCopy || command > ECOpenFolder) return;
    if (command == ECPaste && (!owner.pasteEpoch || owner.pasteEpoch != ec_notice_paste_epoch())) return;
    owner.takingTarget = command == ECPaste;
    ECNoticeSurface *body = (ECNoticeSurface *)owner.contentView;
    if (command == ECOpenLink && (!body.painted || !body.lines.count)) return;
    owner.opening = command == ECOpenLink;
    owner.busy = YES;
    for (NSButton *button in owner.actions) button.enabled = NO;
    // A failed command re-enables the actions. Never replace a destination
    // with a result message while the Open button can still be used.
    NSTextField *feedback = body.lines.count || owner.pasteEpoch ? owner.heading : owner.summary;
    feedback.toolTip = nil;
    feedback.textColor = NSColor.secondaryLabelColor;
    feedback.stringValue = owner.english ? @"Working…" : @"正在处理…";
    owner.notify(owner.token,(uint32_t)command);
}

- (void)retire {
    self.notify = NULL;
    self.token = 0;
    self.heading.stringValue = @"";
    self.summary.stringValue = @"";
    ECNoticeSurface *body = (ECNoticeSurface *)self.contentView;
    if ([body isKindOfClass:ECNoticeSurface.class]) {
        body.swatch = nil;
        body.lines = nil;
        body.painted = NO;
    }
    self.opening = self.takingTarget = NO;
    self.pasteEpoch = 0;
    self.heading.toolTip = self.summary.toolTip = nil;
    self.icon.image = nil;
    self.icon.layer.contents = nil;
    for (NSView *view in self.contentView.subviews) {
        if ([view isKindOfClass:NSButton.class]) {
            NSButton *button = (NSButton *)view;
            button.target = nil;
            button.action = NULL;
            if (button.tag == ECOpenLink) [button setAccessibilityHelp:nil];
            button.enabled = NO;
        }
    }
    self.actions = nil;
    [self orderOut:nil];
    [super close];
}
@end

// Place the newest first, walking away from the chosen edge. Cards using
// different placements may meet on small displays, so test both axes.
static NSRect nextFrame(ECNoticePanel *card, NSArray<ECNoticePanel *> *placed) {
    NSRect area = card.work;
    NSSize size = card.contentView.bounds.size;
    BOOL top = card.placement == ECTopRight;
    CGFloat x = card.placement == ECBottomCenter ? NSMidX(area)-size.width/2 : NSMaxX(area)-size.width;
    NSRect frame = NSMakeRect(x,top ? NSMaxY(area)-size.height : NSMinY(area),size.width,size.height);
    for (NSUInteger pass = 0; pass <= placed.count; ++pass) {
        if (!NSContainsRect(area,frame)) return NSZeroRect;
        BOOL overlap = NO;
        for (ECNoticePanel *other in placed) {
            if (!NSIntersectsRect(frame,NSInsetRect(other.position,-6,-7))) continue;
            frame.origin.y = top ? NSMinY(other.position)-8-size.height : NSMaxY(other.position)+8;
            overlap = YES;
            break;
        }
        if (!overlap) return frame;
    }
    return NSZeroRect;
}

static void reflow(NSArray<ECNoticePanel *> *removed) {
    NSMutableArray<ECNoticePanel *> *retired = [removed mutableCopy];
    [stack removeObjectsInArray:removed];
    if (stack.count > 4) {
        [retired addObject:stack.firstObject];
        [stack removeObjectAtIndex:0];
    }
    NSMutableArray<ECNoticePanel *> *placed = [NSMutableArray array];
    for (ECNoticePanel *card in stack.reverseObjectEnumerator) {
        NSRect frame = nextFrame(card,placed);
        if (NSIsEmptyRect(frame)) { [retired addObject:card]; continue; }
        card.position = frame;
        [placed addObject:card];
    }
    [stack removeObjectsInArray:retired];

    // Detach every capability before any callback. Rust may synchronously
    // close another notice, drain the stack, or present a new notice here.
    NSMutableArray<dispatch_block_t> *callbacks = [NSMutableArray array];
    for (ECNoticePanel *card in retired) {
        ECNoticeEvent notify = card.notify;
        uint64_t token = card.token;
        [card retire];
        if (notify) [callbacks addObject:[^{ notify(token,ECDismiss); } copy]];
    }
    if (!stack.count) {
        [ticker invalidate];
        ticker = nil;
    }
#ifndef EACLIP_NOTICE_SMOKE
    for (ECNoticePanel *card in placed) {
        if (!card.notify) continue;
        [card setFrame:card.position display:NO];
        if (!card.visible) [card orderFrontRegardless];
    }
#endif
    for (dispatch_block_t send in callbacks) send();
}

void ec_notice_close(uint64_t token) {
    if (!NSThread.isMainThread) return;
    ECNoticePanel *card = findNotice(token);
    if (card) reflow(@[card]);
}

void ec_notice_close_all(void) {
    if (NSThread.isMainThread && stack.count) reflow([stack copy]);
}

static void tick(void) {
    NSPoint mouse = pointer();
    NSTimeInterval time = clockNow();
    NSMutableArray *done = [NSMutableArray array];
    for (ECNoticePanel *card in stack) {
        if (expired(card,time,mouse)) [done addObject:card];
    }
    if (done.count) reflow(done);
}

#ifndef EACLIP_NOTICE_SMOKE
static void observe(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        void (^clear)(NSNotification *) = ^(NSNotification *note) { ec_notice_close_all(); };
        NSNotificationCenter *workspace = NSWorkspace.sharedWorkspace.notificationCenter;
        for (NSString *name in @[NSWorkspaceWillSleepNotification, NSWorkspaceScreensDidSleepNotification,
                                 NSWorkspaceSessionDidResignActiveNotification, NSWorkspaceActiveSpaceDidChangeNotification]) {
            [workspace addObserverForName:name object:nil queue:NSOperationQueue.mainQueue usingBlock:clear];
        }
        for (NSString *name in @[NSApplicationDidChangeScreenParametersNotification, NSApplicationWillTerminateNotification]) {
            [NSNotificationCenter.defaultCenter addObserverForName:name object:nil
                queue:NSOperationQueue.mainQueue usingBlock:clear];
        }
    });
    if (!ticker) {
        ticker = [NSTimer timerWithTimeInterval:.1 repeats:YES block:^(NSTimer *timer) { tick(); }];
        ticker.tolerance = .025;
        [NSRunLoop.mainRunLoop addTimer:ticker forMode:NSRunLoopCommonModes];
    }
}
#endif

bool ec_notice_present(uint64_t token, const uint8_t *json, size_t len, ECNoticeEvent event) {
    if (!NSThread.isMainThread || !token || !event || findNotice(token)) return false;
    @autoreleasepool {
        ECNoticePanel *card = nil;
        @try {
            NSDictionary *model = readNotice(json,len);
            if (!model) return false;
            NSRect work = NSInsetRect(screenBounds(),12,12);
            if (NSWidth(work) < 220 || NSHeight(work) < 70) return false;
            CGFloat width = MIN(floor(NSWidth(work)),[model[@"copy"] boolValue] ? 404 : 342);
            card = [[ECNoticePanel alloc] initWithContentRect:NSMakeRect(0,0,width,70)
                styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                backing:NSBackingStoreBuffered defer:NO];
            if (!card) return false;
            [card build:model width:width];
            if (NSHeight(card.contentView.bounds) > NSHeight(work)) {
                [card retire];
                return false;
            }
            card.work = work;
            card.token = token;
            card.notify = event;
            if (!stack) stack = [NSMutableArray array];
            [stack addObject:card];
#ifndef EACLIP_NOTICE_SMOKE
            observe();
#endif
            reflow(@[]);
            return true;
        } @catch (NSException *error) {
            if (card) {
                [stack removeObjectIdenticalTo:card];
                [card retire];
            }
            if (!stack.count) {
                [ticker invalidate];
                ticker = nil;
            }
            return false;
        }
    }
}

void ec_notice_hide_capture(uint64_t token) {
    if (!NSThread.isMainThread) return;
    @autoreleasepool {
        ECNoticePanel *card = liveNotice(token);
        if (!card) return;
        // Don't slide History under the pointer while a tool is being retired.
        NSMutableArray<ECNoticeButton *> *remaining = [card.actions mutableCopy];
        for (ECNoticeButton *button in card.actions) {
            if (button.tag != ECPin && button.tag != ECAnnotate) continue;
            button.enabled = NO;
            button.target = nil;
            [button removeFromSuperview];
            [remaining removeObjectIdenticalTo:button];
        }
        card.actions = remaining;
    }
}

void ec_notice_hide_paste(uint64_t token) {
    if (!NSThread.isMainThread) return;
    ECNoticePanel *card = findNotice(token);
    if (!card.pasteEpoch) return;
    card.takingTarget = NO;
    for (ECNoticeButton *button in card.actions) {
        if (button.tag != ECPaste) continue;
        button.enabled = NO;
        button.target = nil;
        [button removeFromSuperview];
        NSMutableArray *remaining = [card.actions mutableCopy];
        [remaining removeObjectIdenticalTo:button];
        card.actions = remaining;
        break;
    }
}

bool ec_notice_paste_enable(bool enabled) {
    if (!NSThread.isMainThread) return false;
    if ((ec_notice_paste_epoch() & 1) == enabled) return true;
    if (enabled) {
#ifdef EACLIP_NOTICE_SMOKE
        if (!fixtureTrusted) return false;
#else
        // This explicit menu or workspace toggle is the only permission prompt.
        NSDictionary *options = @{(__bridge NSString *)kAXTrustedCheckOptionPrompt:@YES};
        if (!AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options)) return false;
#endif
    }
    atomic_fetch_add(&pasteEpoch,1);
    if (!enabled) for (ECNoticePanel *card in [stack copy]) ec_notice_hide_paste(card.token);
    return true;
}

void *ec_notice_paste_target(uint64_t token, uint64_t epoch) {
    if (!NSThread.isMainThread || !(epoch & 1) || epoch != ec_notice_paste_epoch()) return NULL;
    @autoreleasepool {
        ECNoticePanel *card = liveNotice(token);
        if (!card.notify || !card.busy || !card.takingTarget || card.pasteEpoch != epoch) return NULL;
        card.takingTarget = NO;
#ifdef EACLIP_NOTICE_SMOKE
        ++fixtureSnapshots;
        return fixtureTrusted ? &fixtureSnapshots : NULL;
#else
        pid_t pid = NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
        return eaclip_notice_snapshot(pid);
#endif
    }
}

bool ec_notice_opening(uint64_t token, const uint8_t *address, size_t len) {
    if (!NSThread.isMainThread || !address || !len || len > 120) return false;
    @autoreleasepool {
        ECNoticePanel *card = liveNotice(token);
        if (!card.notify || !card.busy || !card.opening || card.succeeded) return false;
        ECNoticeSurface *body = (ECNoticeSurface *)card.contentView;
        NSString *value = [[NSString alloc] initWithBytes:address length:len encoding:NSASCIIStringEncoding];
        return body.painted && body.lines.count && [body.destination isEqual:value];
    }
}

void ec_notice_result(uint64_t token, bool success, const uint8_t *text, size_t len) {
    if (!NSThread.isMainThread) return;
    @autoreleasepool {
        ECNoticePanel *card = liveNotice(token);
        if (!card.busy) return;
        card.busy = NO;
        card.opening = card.takingTarget = NO;
        card.succeeded = success;
        card.remaining = success ? 2. : 5.;
        for (NSButton *button in card.actions) button.enabled = !success;
        NSString *line = text && len && len <= 16384
            ? [[NSString alloc] initWithBytes:text length:len encoding:NSUTF8StringEncoding] : nil;
        NSString *message = displayText(line,600);
        if (!message.length) message = success ? (card.english ? @"Done" : @"操作成功") :
            (card.english ? @"Try again" : @"操作失败，请重试");
        NSTextField *feedback = card.summary.hidden || card.pasteEpoch ? card.heading : card.summary;
        feedback.toolTip = message;
        feedback.stringValue = message;
        feedback.textColor = success ? NSColor.secondaryLabelColor : NSColor.systemRedColor;
    }
}

static NSImage *previewImage(const uint8_t *png, size_t len) {
    if (!png || len < 24 || len > 512 * 1024 || memcmp(png,"\x89PNG\r\n\x1a\n",8)) return nil;
    NSData *data = [NSData dataWithBytes:png length:len];
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data,NULL);
    if (!src) return nil;
    CGImageRef pixels = NULL;
    CFStringRef type = CGImageSourceGetType(src);
    if (type && CFEqual(type,CFSTR("public.png")) && CGImageSourceGetCount(src) == 1 &&
        CGImageSourceGetStatus(src) == kCGImageStatusComplete) {
        NSDictionary *info = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src,0,NULL));
        NSUInteger w = [info[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntegerValue];
        NSUInteger h = [info[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntegerValue];
        if (w && h && w <= 256 && h <= 256) {
            NSDictionary *options = @{(__bridge NSString *)kCGImageSourceShouldCacheImmediately:@YES};
            pixels = CGImageSourceCreateImageAtIndex(src,0,(__bridge CFDictionaryRef)options);
            if (pixels && (CGImageGetWidth(pixels) != w || CGImageGetHeight(pixels) != h ||
                           CGImageSourceGetStatusAtIndex(src,0) != kCGImageStatusComplete)) {
                CGImageRelease(pixels);
                pixels = NULL;
            }
        }
    }
    CFRelease(src);
    if (!pixels) return nil;
    NSImage *image = [[NSImage alloc] initWithCGImage:pixels size:NSZeroSize];
    CGImageRelease(pixels);
    return image;
}

void ec_notice_preview(uint64_t token, const uint8_t *png, size_t len) {
    if (!NSThread.isMainThread) return;
    @autoreleasepool {
        ECNoticePanel *card = liveNotice(token);
        if (!card.allowPreview || card.succeeded) return;
        NSImage *preview = previewImage(png,len);
        if (!preview || findNotice(token) != card) return;
        card.icon.contentTintColor = nil;
        card.icon.wantsLayer = YES;
        card.icon.layer.cornerRadius = 7;
        card.icon.layer.masksToBounds = YES;
        card.icon.image = preview;
    }
}

#ifdef EACLIP_NOTICE_SMOKE
// A synthetic clock, pointer and displays drive the same controls and expiry
// paths. No panel is ordered in. All bytes are produced in memory.
#include <stdio.h>
#include <stdlib.h>
#define CHECK(x) do { if (!(x)) { fprintf(stderr,"Notice check failed on line %d\n",__LINE__); return 1; } } while (0)
static unsigned fired[40][ECOpenFolder+1];

static void fixtureEvent(uint64_t token, uint32_t command) {
    if (token >= 40 || command > ECOpenFolder) abort();
    ++fired[token][command];
    if (command == ECDismiss) {
        if (findNotice(token) || fired[token][0] > 1) abort();
        ec_notice_close(token); // synchronous duplicate must not be echoed
    } else if (token == 5) {
        ec_notice_close(token);
    } else if (token == 6) {
        ec_notice_result(token,true,(const uint8_t *)"Saved",5);
    }
}

static BOOL fixtureWithTools(uint64_t token, NSString *placement, BOOL copyCard, BOOL masked,
                             BOOL english, BOOL tools) {
    // Deliberately include a title, detail and image flag even on private cards.
    NSData *data = [NSJSONSerialization dataWithJSONObject:@{
        @"title":@"Private title", @"summary":@"Private summary", @"kind":@"success",
        @"placement":placement, @"durationMs":@3200, @"english":@(english),
        @"copy":@(copyCard), @"image":@YES, @"annotate":@(tools),
        @"pinnable":@(tools), @"masked":@(masked)
    } options:0 error:NULL];
    return ec_notice_present(token,data.bytes,data.length,fixtureEvent);
}

static BOOL fixture(uint64_t token, NSString *placement, BOOL copyCard, BOOL masked, BOOL english) {
    return fixtureWithTools(token,placement,copyCard,masked,english,YES);
}

static ECNoticeButton *control(ECNoticePanel *card, NSInteger tag) {
    for (NSView *view in card.contentView.subviews)
        if ([view isKindOfClass:ECNoticeButton.class] && view.tag == tag) return (ECNoticeButton *)view;
    return nil;
}

static BOOL click(ECNoticePanel *card, NSInteger tag) {
    ECNoticeButton *button = control(card,tag);
    return button.enabled && [button sendAction:button.action to:button.target];
}

static NSBitmapImageRep *bitmap(NSInteger w, NSInteger h) {
    return [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:w pixelsHigh:h
        bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
        bytesPerRow:w*4 bitsPerPixel:32];
}

static NSData *fixturePNG(NSInteger w) {
    NSBitmapImageRep *pixels = bitmap(w,3);
    if (!pixels.bitmapData) return nil;
    memset(pixels.bitmapData,0xff,pixels.bytesPerRow*pixels.pixelsHigh);
    return [pixels representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
}

static BOOL paint(ECNoticePanel *card, NSAppearanceName name) {
    NSView *view = card.contentView;
    NSBitmapImageRep *pixels = bitmap((NSInteger)NSWidth(view.bounds),(NSInteger)NSHeight(view.bounds));
    NSGraphicsContext *context = [NSGraphicsContext graphicsContextWithBitmapImageRep:pixels];
    if (!context) return NO;
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext = context;
    [[NSAppearance appearanceNamed:name] performAsCurrentDrawingAppearance:^{ [view drawRect:view.bounds]; }];
    [NSGraphicsContext restoreGraphicsState];
    return YES;
}

static BOOL fits(ECNoticePanel *card) {
    if (!NSContainsRect(card.work,card.position)) return NO;
    for (NSButton *button in card.actions) {
        if (!NSContainsRect(card.contentView.bounds,button.frame) || !button.toolTip.length ||
            !button.accessibilityLabel.length || !button.title.length) return NO;
        for (NSButton *other in card.actions)
            if (button != other && NSIntersectsRect(button.frame,other.frame)) return NO;
    }
    for (ECNoticePanel *other in stack)
        if (other != card && NSIntersectsRect(other.position,card.position)) return NO;
    return YES;
}

static BOOL fixtureAddress(uint64_t token, NSString *address, BOOL en, BOOL copy, BOOL masked, BOOL image) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:@{
        @"title":en ? @"Text copied" : @"已复制文字", @"summary":address, @"link":@YES,
        @"english":@(en), @"copy":@(copy), @"masked":@(masked), @"image":@(image),
        @"annotate":@(image), @"pinnable":@YES, @"placement":@"bottom-right"
    } options:0 error:NULL];
    return ec_notice_present(token,data.bytes,data.length,fixtureEvent);
}

static int checkNoticeLinks(void) {
    for (uint64_t token = 17; token <= 20; ++token) @autoreleasepool {
        BOOL en = token % 2 == 0, small = token > 18;
        fixtureScreen = small ? NSMakeRect(0,0,276,208) : NSMakeRect(-960,0,960,600);
        NSString *address = small ? @"https://example.org/project/brief" :
            @"https://example.org/project/schedule?day=friday&room=central&view=all";
        NSData *bytes = [address dataUsingEncoding:NSASCIIStringEncoding];
        CHECK(fixtureAddress(token,address,en,YES,NO,NO));
        ECNoticePanel *card = findNotice(token);
        ECNoticeSurface *body = (ECNoticeSurface *)card.contentView;
        ECNoticeButton *link = control(card,ECOpenLink);
        CHECK(!card.visible && fits(card) && card.actions.count == 6);
        CHECK([link.title isEqual:(en ? @"Open" : @"打开")] && [link.accessibilityHelp isEqual:address]);
        CHECK(control(card,ECEditItem) && control(card,ECPin) && !control(card,ECAnnotate));
        CHECK(body.lines.count == 2 && [body.destination isEqual:address] && card.summary.hidden);
        CHECK(NSContainsRect(body.bounds,body.addressFrame));
        for (NSButton *button in card.actions) CHECK(!NSIntersectsRect(body.addressFrame,button.frame));
        [card selectCommand:link];
        CHECK(!body.painted && !card.busy && !fired[token][ECOpenLink]);
        CHECK(paint(card,NSAppearanceNameAqua) && paint(card,NSAppearanceNameDarkAqua) && body.painted);
        CHECK(!ec_notice_opening(token,bytes.bytes,bytes.length));
        if (small) {
            ec_notice_hide_capture(token);
            CHECK(!control(card,ECPin) && control(card,ECEditItem) && fits(card));
        }
        CHECK(click(card,ECOpenLink) && fired[token][ECOpenLink] == 1);
        CHECK(ec_notice_opening(token,bytes.bytes,bytes.length));
        CHECK(!ec_notice_opening(token,bytes.bytes,bytes.length-1));
        CHECK(!ec_notice_opening(token+1,bytes.bytes,bytes.length));
        [card selectCommand:link];
        CHECK(fired[token][ECOpenLink] == 1);
        ec_notice_result(token,false,NULL,0);
        CHECK(link.enabled && !ec_notice_opening(token,bytes.bytes,bytes.length));
        CHECK([body.destination isEqual:address] && click(card,ECOpenLink));
        CHECK(ec_notice_opening(token,bytes.bytes,bytes.length));
        if (en) {
            ec_notice_result(token,true,NULL,0);
            CHECK(card.succeeded && !link.enabled);
            ec_notice_close(token);
        } else {
            fixtureTime += 61;
            CHECK(!ec_notice_opening(token,bytes.bytes,bytes.length));
        }
        CHECK(!findNotice(token) && !body.lines.count && !body.painted && !link.target);
        CHECK(fired[token][ECDismiss] == 1 && fired[token][ECOpenLink] == 2);
    }
    NSString *url = @"https://example.org/";
    NSString *longURL = [url stringByPaddingToLength:120 withString:@"a" startingAtIndex:0];
    fixtureScreen = NSMakeRect(0,0,276,208);
    for (uint64_t token = 21; token <= 26; ++token) {
        NSString *address = token == 24 ? longURL : token == 25 ? @"file:///tmp/example" :
            token == 26 ? @"https://user@example.org/" : url;
        CHECK(fixtureAddress(token,address,YES,token != 21,token == 22,token == 23));
        ECNoticePanel *card = findNotice(token);
        ECNoticeSurface *body = (ECNoticeSurface *)card.contentView;
        CHECK(fits(card) && paint(card,NSAppearanceNameAqua));
        CHECK(!body.lines.count && !body.painted && !control(card,ECOpenLink));
        CHECK(!click(card,ECOpenLink) && !fired[token][ECOpenLink]);
        if (token == 22) CHECK(![card.summary.stringValue containsString:@"example.org"]);
        if (token == 24) CHECK(control(card,ECEditItem) && control(card,ECPin) && !card.summary.hidden);
        ec_notice_close(token);
    }
    return 0;
}

static BOOL fixturePaste(uint64_t token, BOOL copy, BOOL masked, BOOL image) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:@{
        @"title":@"Copied", @"summary":@"#11223380", @"english":@((BOOL)(token % 2 == 0)),
        @"copy":@(copy), @"masked":@(masked), @"image":@(image),
        @"annotate":@YES, @"pinnable":@YES, @"paste":@YES, @"swatch":@[@17,@34,@51,@128]
    } options:0 error:NULL];
    return ec_notice_present(token,data.bytes,data.length,fixtureEvent);
}

static int checkNoticePaste(void) {
    fixtureScreen = NSMakeRect(0,0,276,600);
    CHECK(!(ec_notice_paste_epoch() & 1) && !ec_notice_paste_enable(true));
    CHECK(fixturePaste(27,YES,NO,NO));
    ECNoticePanel *card = findNotice(27);
    ECNoticeSurface *body = (ECNoticeSurface *)card.contentView;
    CHECK(!control(card,ECPaste) && body.swatch.count == 4 && !card.icon.image);
    CHECK(!validSwatch(@[]) && !validSwatch((id)@"red"));
    for (id n in @[@-1,@256,@0.5,@YES,@"1",NSNull.null])
        CHECK((!validSwatch(@[n,@0,@0,@0])));
    CHECK(fits(card) && paint(card,NSAppearanceNameDarkAqua) && paint(card,NSAppearanceNameAqua));
    fixtureTrusted = YES;
    CHECK(ec_notice_paste_enable(true) && !control(card,ECPaste));
    ec_notice_close(27);
    CHECK(!body.swatch);
    uint64_t epoch = ec_notice_paste_epoch();
    CHECK((epoch & 1) && ec_notice_paste_enable(true) && epoch == ec_notice_paste_epoch());
    for (uint64_t token = 28; token <= 29; ++token) {
        CHECK(fixturePaste(token,token != 28,token == 29,NO));
        card = findNotice(token);
        CHECK(!control(card,ECPaste) && !((ECNoticeSurface *)card.contentView).swatch);
        CHECK(!ec_notice_paste_target(token,epoch));
        ec_notice_close(token);
    }
    CHECK(fixturePaste(30,YES,NO,YES));
    card = findNotice(30);
    ECNoticeButton *paste = control(card,ECPaste);
    CHECK(card.actions.count == 7 && fits(card) && !((ECNoticeSurface *)card.contentView).swatch);
    CHECK([paste.title isEqual:@"Paste"] && !card.canBecomeKeyWindow && !fixtureSnapshots);
    CHECK(!ec_notice_paste_target(30,epoch) && click(card,ECPaste) && !click(card,ECPaste));
    CHECK(!ec_notice_paste_target(30,epoch+2) && ec_notice_paste_target(30,epoch));
    CHECK(!ec_notice_paste_target(30,epoch) && fixtureSnapshots == 1);
    CHECK(ec_notice_paste_enable(false) && !control(card,ECPaste) && !paste.target);
    ec_notice_result(30,false,NULL,0);
    CHECK(ec_notice_paste_enable(true) && ec_notice_paste_epoch() != epoch);
    [card selectCommand:paste];
    CHECK(!card.busy && !control(card,ECPaste) && click(card,ECCopy));
    CHECK(!ec_notice_paste_target(30,epoch) && !ec_notice_paste_target(30,ec_notice_paste_epoch()));
    ec_notice_close(30);
    CHECK(fixturePaste(31,YES,NO,NO));
    card = findNotice(31);
    CHECK([control(card,ECPaste).title isEqual:@"粘贴"] && click(card,ECPaste));
    fixtureTrusted = NO;
    CHECK(!ec_notice_paste_target(31,ec_notice_paste_epoch()) && fixtureSnapshots == 2);
    ec_notice_result(31,false,NULL,0);
    CHECK([card.summary.stringValue isEqual:@"#11223380"] && click(card,ECPaste));
    ec_notice_hide_paste(31);
    ec_notice_result(31,false,NULL,0);
    CHECK(!control(card,ECPaste) && click(card,ECEditItem) && fired[31][ECPaste] == 2);
    ec_notice_close(31);
    CHECK(ec_notice_paste_enable(false) && !(ec_notice_paste_epoch() & 1));
    return 0;
}

static int checkNoticeFolders(void) {
    fixtureScreen = NSMakeRect(0,0,276,600);
    fixtureTrusted = YES;
    CHECK(ec_notice_paste_enable(true));
    for (uint64_t token=32; token<=38; ++token) {
        if (token == 38) fixtureScreen = NSMakeRect(0,0,960,600);
        BOOL image = token == 32 || token == 34;
        NSData *data = [NSJSONSerialization dataWithJSONObject:@{
            @"title":@"Copied", @"summary":@"2 items", @"english":@((BOOL)(token == 32)),
            @"copy":@((BOOL)(token != 35)), @"masked":@((BOOL)(token == 34)), @"image":@(image),
            @"annotate":@(image), @"pinnable":@(image), @"paste":@YES,
            @"folder":@((BOOL)(token != 36)), @"link":@((BOOL)(token == 37))
        } options:0 error:NULL];
        CHECK(ec_notice_present(token,data.bytes,data.length,fixtureEvent));
        ECNoticePanel *card = findNotice(token);
        ECNoticeButton *folder = control(card,ECOpenFolder);
        CHECK(fits(card) && !card.canBecomeKeyWindow && !card.canBecomeMainWindow &&
            !card.visible && !fired[token][ECOpenFolder]);
        if (token == 38) {
            CHECK([folder.title isEqual:@"打开所在文件夹"]);
            card.deadline = clockNow();
            [card selectCommand:folder];
            CHECK(!findNotice(token) && !fired[token][ECOpenFolder]);
        } else if (token >= 34) {
            CHECK(!folder && !click(card,ECOpenFolder));
        } else {
            CHECK([folder.title isEqual:(image ? @"Folder" : @"所在文件夹")]);
            CHECK(card.actions.count == (image ? 8 : 6));
            CHECK(paint(card,NSAppearanceNameAqua) && paint(card,NSAppearanceNameDarkAqua));
            NSRect frame = folder.frame;
            ec_notice_hide_capture(token);
            CHECK(NSEqualRects(frame,folder.frame) && click(card,ECOpenFolder));
            CHECK(card.busy && fired[token][ECOpenFolder] == 1 && !click(card,ECOpenFolder));
            ec_notice_result(token,false,NULL,0);
            CHECK(!card.busy && click(card,ECOpenFolder));
            ec_notice_result(token,true,NULL,0);
            CHECK(card.succeeded && fired[token][ECOpenFolder] == 2 && !click(card,ECOpenFolder));
        }
        ec_notice_close(token);
        if (folder) [card selectCommand:folder];
        CHECK(!folder.target && fired[token][ECDismiss] == 1 &&
            fired[token][ECOpenFolder] == (token < 34 ? 2 : 0));
    }
    fixtureTrusted = NO;
    CHECK(ec_notice_paste_enable(false));
    puts("Copy notices kept folder actions nonactivating, explicit and hidden under masking.");
    return 0;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSWindow *key = NSApp.keyWindow;
        fixtureScreen = NSMakeRect(-1280,-720,1280,720);
        fixtureTime = 1.;
        CHECK(!ec_notice_present(1,NULL,1,fixtureEvent));
        CHECK(!ec_notice_present(1,(const uint8_t *)"[]",2,fixtureEvent));
        CHECK(!fixture(0,@"top-right",YES,NO,NO));
        CHECK(fixture(1,@"top-right",YES,NO,YES));
        CHECK(!fixture(1,@"bottom-right",YES,NO,NO));
        ECNoticePanel *card = findNotice(1);
        CHECK(card.actions.count == 6 && fits(card) && !card.visible);
        CHECK([control(card,ECEditItem).title isEqual:@"Edit"] &&
              [control(card,ECAnnotate).title isEqual:@"Annotate"]);
        CHECK(!card.canBecomeKeyWindow && !card.canBecomeMainWindow && !card.hidesOnDeactivate);
        CHECK((card.styleMask & NSWindowStyleMaskNonactivatingPanel) && !card.restorable);
        CHECK(NSMaxY(card.position) == NSMaxY(card.work) && NSMaxX(card.position) == NSMaxX(card.work));
        CHECK(paint(card,NSAppearanceNameAqua) && paint(card,NSAppearanceNameDarkAqua));
        NSData *png = fixturePNG(256), *large = fixturePNG(257);
        CHECK(png.length && large.length);
        NSImage *symbolOnly = card.icon.image;
        ec_notice_preview(1,large.bytes,large.length);
        ec_notice_preview(1,png.bytes,512*1024+1);
        ec_notice_preview(2,png.bytes,png.length);
        CHECK(card.icon.image == symbolOnly);
        ec_notice_preview(1,png.bytes,png.length);
        CHECK(card.icon.image && card.icon.image != symbolOnly);
        ec_notice_result(1,true,NULL,0);
        CHECK(!card.succeeded);
        for (NSInteger command = ECCopy; command <= ECEditItem; command++) {
            CHECK(click(card,command) && card.busy && fired[1][command] == 1);
            [card selectCommand:control(card,command)];
            CHECK(fired[1][command] == 1 && !click(card,ECCopy) && control(card,0).enabled);
            ec_notice_result(1,command == ECEditItem,NULL,0);
            CHECK(!card.busy);
        }
        CHECK(card.succeeded && !click(card,ECFavorite));
        fixtureTime += 2.1;
        tick();
        CHECK(fired[1][0] == 1 && !card.icon.image && !card.heading.stringValue.length &&
            !card.summary.stringValue.length && !card.notify && !card.token);
        ec_notice_preview(1,png.bytes,png.length);
        CHECK(!card.icon.image);

        CHECK(fixture(2,@"bottom-center",YES,YES,NO));
        card = findNotice(2);
        CHECK([card.heading.stringValue isEqual:@"已复制"] && [card.summary.stringValue isEqual:@"内容已隐藏"]);
        CHECK(card.actions.count == 3 && !control(card,ECPin) && !control(card,ECAnnotate));
        CHECK(!control(card,ECEditItem) && !click(card,ECEditItem));
        CHECK(NSMidX(card.position) == NSMidX(card.work) && NSMinY(card.position) == NSMinY(card.work));
        symbolOnly = card.icon.image;
        ec_notice_preview(2,png.bytes,png.length);
        CHECK(card.icon.image == symbolOnly && click(card,ECFavorite) && click(card,ECDismiss));
        ec_notice_result(2,false,NULL,0);
        CHECK(fired[2][0] == 1 && !findNotice(2) && !card.summary.stringValue.length);

        CHECK(fixture(3,@"bottom-right",NO,NO,YES));
        card = findNotice(3);
        CHECK(!card.actions.count && !click(card,ECCopy));
        CHECK(NSMinY(card.position) == NSMinY(card.work) && NSMaxX(card.position) == NSMaxX(card.work));
        fixtureMouse = NSMakePoint(NSMidX(card.position),NSMidY(card.position));
        fixtureTime += 10.;
        tick();
        CHECK(findNotice(3));
        fixtureMouse = NSZeroPoint;
        fixtureTime += 3.;
        tick();
        CHECK(findNotice(3));
        fixtureTime += .3;
        tick();
        CHECK(fired[3][0] == 1);

        CHECK(fixture(4,@"top-right",YES,NO,NO) && click(findNotice(4),ECCopy));
        fixtureTime += 4.;
        tick();
        CHECK(findNotice(4).busy);
        fixtureTime += 57.;
        tick();
        CHECK(fired[4][0] == 1);
        CHECK(fixture(5,@"top-right",YES,NO,NO) && click(findNotice(5),ECAnnotate));
        CHECK(!findNotice(5) && fired[5][0] == 1);
        CHECK(fixture(6,@"top-right",YES,NO,YES) && click(findNotice(6),ECFavorite));
        CHECK(findNotice(6).succeeded && [findNotice(6).summary.stringValue isEqual:@"Saved"]);
        ec_notice_close_all();

        CHECK(fixture(7,@"top-right",YES,NO,NO));
        card = findNotice(7);
        ECNoticeButton *retired = control(card,ECAnnotate);
        CHECK(retired && control(card,ECPin));
        ec_notice_hide_capture(7);
        [card selectCommand:retired];
        CHECK(!card.busy && !retired.target && !fired[7][ECAnnotate]);
        CHECK(fixtureWithTools(8,@"top-right",YES,NO,YES,NO));
        for (uint64_t token = 7; token <= 8; ++token) {
            card = findNotice(token);
            CHECK(card.allowPreview && card.actions.count == 4 && fits(card));
            CHECK(!control(card,ECPin) && !control(card,ECAnnotate));
        CHECK([control(card,ECEditItem).title isEqual:(token == 7 ? @"编辑" : @"Edit")]);
            symbolOnly = card.icon.image;
            ec_notice_preview(token,png.bytes,png.length);
            CHECK(card.icon.image && card.icon.image != symbolOnly && click(card,ECCopy));
        }
        ec_notice_close_all();

        for (uint64_t token = 10; token <= 14; ++token) CHECK(fixture(token,@"top-right",YES,NO,YES));
        CHECK(stack.count == 4 && fired[10][0] == 1);
        for (ECNoticePanel *panel in stack) CHECK(fits(panel));
        NSRect previous = findNotice(14).position;
        ec_notice_close(14);
        CHECK(NSEqualRects(findNotice(13).position,previous));
        fixtureScreen = NSMakeRect(10,10,276,208);
        CHECK(fixture(15,@"bottom-center",YES,NO,YES) && fits(findNotice(15)));
        CHECK(fixture(16,@"top-right",NO,NO,NO) && fits(findNotice(16)));
        CHECK(fired[15][0] == 1 && findNotice(13));
        ec_notice_close_all();
        ec_notice_close_all();
        for (unsigned i = 10; i <= 16; ++i) CHECK(fired[i][0] == 1);
        CHECK(checkNoticeLinks() == 0);
        CHECK(checkNoticePaste() == 0);
        CHECK(checkNoticeFolders() == 0);
        puts("Nonactivating notices gated paste on a fresh click and drew validated color swatches.");
        CHECK(!stack.count && !ticker && NSApp.keyWindow == key);
        puts("Copy notices opened only a complete painted web address after an explicit click.");
        puts("Copy notices kept edit distinct from annotation and withheld edit for masked items.");
        puts("EaClip notice view and lifetime checks passed");
        return 0;
    }
}
#endif
