#pragma once
// Included after RSPinShelf. This is a single local snapshot, not a log.
// No NSKeyedArchiver graphs, external paths, source PNG chunks or undo buffers.
#import "macos_local_file.h"
#import <CommonCrypto/CommonDigest.h>
#include <errno.h>
#include <stdio.h>

enum { SessionSave, SessionRestore, SessionClear };
enum { SessionText = 1, SessionHidden = 2, SessionLocked = 4, SessionThrough = 8 };
enum { SessionMagic = 0x4E495045, ResumeMagic = 0x52495045, SessionVersion = 1, SessionLimit = 256 * 1024 * 1024 };
// Untitled snapshots retain v1. In v2 the payload of each pin is followed
// by a little-endian byte count (high bit = above) and canonical UTF-8.
enum { SessionTitles = 2, SessionAbove = 0x8000 };
static const char sessionFolder[] = "PinSession";
static const char sessionFile[] = "Current.eapins";
static const char sessionStage[] = "Pending.eapins";

// Version 1 on little-endian macOS. All fields are initialized, no padding.
// Coordinates are AppKit points. Remember the original image backing scale
// because a panel may have been dragged between a Retina and a 1x display.
typedef struct {
    uint32_t flags, group, display, length;
    double x, y, zoom, opacity, backing;
} RSSessionLayout;
_Static_assert(sizeof(RSSessionLayout) == 56, "Unexpected pin layout");

@interface RSSessionPin : RSPreparedPin
@property(nonatomic, copy) NSString *text;
@property(nonatomic, copy) NSString *pinTitle;
@property(nonatomic) BOOL titleAbove;
@property(nonatomic) RSSessionLayout layout;
@property(nonatomic) NSUInteger residentCost;
// In-memory history only. Neither field is part of RSSessionLayout on disk.
@property(nonatomic) NSInteger recordID;
@property(nonatomic,strong) NSDate *closedAt;
@end
@implementation RSSessionPin
@end

static BOOL sessionLayoutOK(RSSessionLayout m) {
    return m.flags < 16 && m.group <= 3 && m.length &&
        m.length <= (m.flags & SessionText ? MaxText : MaxEncoded) &&
        isfinite(m.x) && fabs(m.x) <= 1000000 && isfinite(m.y) && fabs(m.y) <= 1000000 &&
        isfinite(m.zoom) && m.zoom > 0 && m.zoom <= 5 &&
        isfinite(m.opacity) && m.opacity >= .20 && m.opacity <= 1 &&
        isfinite(m.backing) && m.backing >= 1 && m.backing <= 8;
}

// Read the committed pixels and placement, never the preview painted over
// them. Window objects and undo history stay outside the snapshot.
static RSSessionPin *sessionCaptureOne(RSPinPanel *panel) {
    // Cancelled or undone privacy masks must not leak into either kind of
    // recovery. A disk round-trip would otherwise discard the privacy flag.
    if (!panel || panel.privacy.current) return nil;
    RSPinCanvas *canvas = (RSPinCanvas *)panel.contentView;
    if (panel.working || panel.redacting || panel.titleUI.field || canvas.tool != RSNone ||
        canvas.reading.reviewing || canvas.readingRequest) return nil;
    RSSessionPin *pin = [RSSessionPin new];
    pin.pinTitle = panel.titleUI.value;
    pin.titleAbove = pin.pinTitle.length && panel.titleUI.above;
    RSSessionLayout layout = {
        .group = (uint32_t)panel.pinGroup,
        .display = [panel.screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue],
        .x = NSMidX(panel.frame), .y = NSMidY(panel.frame), .zoom = panel.zoom,
        .opacity = panel.alphaValue, .backing = 1
    };
    if (!panel.visible) layout.flags |= SessionHidden;
    if (panel.locked) layout.flags |= SessionLocked;
    if (panel.ignoresMouseEvents) layout.flags |= SessionThrough;
    if (panel.picture) {
        CGImageRef current = [panel.picture CGImageForProposedRect:NULL context:nil hints:nil];
        if (!current || panel.natural.width <= 0) return nil;
        pin.pixels = CFBridgingRelease(CGImageRetain(current));
        layout.backing = CGImageGetWidth(current) / panel.natural.width;
    } else {
        if (!validPinText(panel.text)) return nil;
        pin.text = panel.text;
        layout.flags |= SessionText;
    }
    pin.layout = layout;
    return pin;
}

static NSArray<RSSessionPin *> *sessionCapture(RSPinShelf *owner) {
    NSMutableArray *pins = [NSMutableArray array];
    for (RSPinPanel *panel in owner.pins) {
        RSSessionPin *pin = sessionCaptureOne(panel);
        if (!pin) return nil;
        [pins addObject:pin];
    }
    return pins.copy;
}

// Reopening transfers the existing immutable raster and current Copy bytes
// to a fresh panel. No decoding, disk access or extra bitmap allocation.
static RSSessionPin *closedRecord(RSSessionPin *pin, NSData *currentPNG,
                                  BOOL privatePixels, NSUInteger budget) {
    if (!pin || privatePixels || budget > MaxResident) return nil;
    RSSessionLayout m = pin.layout;
    if (m.flags & SessionText) {
        if (pin.pixels || currentPNG || !validPinText(pin.text)) return nil;
        m.length = (uint32_t)[pin.text lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
        pin.residentCost = pin.text.length * 2;
    } else {
        CGImageRef image = (__bridge CGImageRef)pin.pixels;
        if (!image || !currentPNG.length || currentPNG.length > MaxEncoded ||
            currentPNG.length > budget) return nil;
        size_t rows = CGImageGetHeight(image), stride = CGImageGetBytesPerRow(image);
        if (!rows || !stride || stride > (budget - currentPNG.length) / rows) return nil;
        pin.png = currentPNG;
        pin.residentCost = currentPNG.length + rows * stride;
        m.length = (uint32_t)currentPNG.length;
    }
    pin.layout = m;
    return pin.residentCost <= budget && sessionLayoutOK(m) ? pin : nil;
}

@interface RSClosedPins ()
@property(nonatomic,strong) NSMutableArray<RSSessionPin *> *entries;
@property(nonatomic,strong) RSSessionPin *transfer;
@property(nonatomic) NSInteger lastID, blockedThrough;
@property(nonatomic) NSUInteger revision;
@property(nonatomic) BOOL terminating;
@end

@implementation RSClosedPins
- (instancetype)init {
    if ((self = [super init])) _entries = [NSMutableArray array];
    return self;
}
- (BOOL)restoring { return self.transfer != nil; }
- (NSUInteger)count { return self.entries.count; }
- (NSUInteger)cost {
    // buildPanel charges the transferring object. Keep every other entry
    // reserved, including when reopening a record in the middle of the list.
    NSUInteger total = 0;
    for (RSSessionPin *pin in self.entries) if (pin != self.transfer) total += pin.residentCost;
    return total;
}
- (NSInteger)shortcutID {
    NSInteger latest = self.entries.firstObject.recordID;
    return latest > self.blockedThrough ? latest : 0;
}
- (NSArray<RSSessionPin *> *)entriesForGroup:(NSInteger)group {
    if (group == AllPinGroups) return self.entries.copy;
    NSMutableArray *matches = [NSMutableArray array];
    for (RSSessionPin *pin in self.entries)
        if ((NSInteger)pin.layout.group == group) [matches addObject:pin];
    return matches;
}
- (RSSessionPin *)entryWithID:(NSInteger)recordID {
    if (recordID > 0)
        for (RSSessionPin *pin in self.entries) if (pin.recordID == recordID) return pin;
    return nil;
}
- (BOOL)forget:(NSInteger)recordID {
    RSSessionPin *pin = [self entryWithID:recordID];
    if (!pin) return NO;
    ++self.revision;
    [self.entries removeObjectIdenticalTo:pin];
    return YES;
}
- (void)forgetGroup:(NSInteger)group {
    ++self.revision;
    if (group == AllPinGroups) [self.entries removeAllObjects];
    else [self.entries removeObjectsInArray:[self entriesForGroup:group]];
}
- (BOOL)insert:(RSSessionPin *)pin budget:(NSUInteger)limit {
    if (self.terminating || self.restoring || !pin.residentCost || pin.recordID ||
        self.lastID == NSIntegerMax || pin.residentCost > limit || limit > MaxClosedBytes) return NO;
    pin.closedAt = NSDate.date;
    pin.recordID = ++self.lastID;
    ++self.revision;
    while (self.count >= MaxClosedPins || self.cost > limit - pin.residentCost)
        [self.entries removeLastObject];
    [self.entries insertObject:pin atIndex:0];
    return YES;
}
- (void)remember:(RSPinPanel *)panel {
    // An ineligible / private close must never make the shortcut unexpectedly
    // display an earlier pin. Older entries remain individually selectable.
    NSInteger previousBarrier = self.blockedThrough;
    self.blockedThrough = self.lastID;
    if (self.terminating || self.restoring) return;
    // A nested clear or another close during AppKit access takes precedence.
    NSUInteger revision = ++self.revision;
    @try {
        RSSessionPin *pin = sessionCaptureOne(panel);
        if (!pin) return;
        pin = closedRecord(pin, panel.png, panel.privacy.current, panel.cost);
        if (self.revision == revision && [self insert:pin budget:MaxClosedBytes])
            self.blockedThrough = previousBarrier;
    } @catch (NSException *e) {}
}
- (BOOL)consume:(NSInteger)recordID publish:(BOOL (^)(RSSessionPin *))publish {
    RSSessionPin *pin = [self entryWithID:recordID];
    if (!pin || self.restoring || self.terminating) return NO;
    self.transfer = pin;
    @try {
        return publish(pin) && [self forget:recordID];
    } @finally { self.transfer = nil; }
}
- (void)terminate {
    self.terminating = YES;
    [self forgetGroup:AllPinGroups];
}
@end

// Display metadata only. No text, thumbnails or retained snapshot objects in
// row controls, accessibility values or tooltips, even after a record expires.
static NSString *closedCaption(RSSessionPin *pin) {
    NSString *kind = pin.layout.flags & SessionText ? label(@"文字贴图", @"Text pin")
                                                   : label(@"图片贴图", @"Image pin");
    if (!(pin.layout.flags & SessionHidden) && pin.pixels) {
        CGImageRef pixels = (__bridge CGImageRef)pin.pixels;
        kind = [NSString stringWithFormat:@"%@  %zu × %zu",kind,CGImageGetWidth(pixels),CGImageGetHeight(pixels)];
    }
    return [NSString stringWithFormat:@"#%ld  %@  ·  %@",(long)pin.recordID,kind,groupTitle(pin.layout.group)];
}

static void renderClosedPins(RSPinShelf *owner, NSView *doc, NSInteger group) {
    NSArray<RSSessionPin *> *pins = [owner.recent entriesForGroup:group];
    owner.latestButton.tag = pins.firstObject.recordID;
    owner.latestButton.enabled = owner.clearGroupButton.enabled = pins.count != 0;
    owner.clearGroupButton.title = group == AllPinGroups ? label(@"清空最近关闭…", @"Clear All…")
                                                         : label(@"清空当前组…", @"Clear Group…");
    doc.frame = NSMakeRect(0, 0, 558, MAX(305, 62 * pins.count));
    if (!pins.count) {
        NSTextField *empty = caption(doc, NSMakeRect(15,134,530,24),
            label(@"暂无最近关闭记录", @"No recently closed pins"), 15);
        empty.alignment = NSTextAlignmentCenter;
        empty.textColor = NSColor.secondaryLabelColor;
        return;
    }
    CGFloat y = 0;
    for (RSSessionPin *pin in pins) {
        caption(doc, NSMakeRect(18,y+12,334,19), closedCaption(pin), 13);
        NSMutableArray *info = [NSMutableArray arrayWithObject:
            [NSDateFormatter localizedStringFromDate:pin.closedAt dateStyle:NSDateFormatterShortStyle
                                            timeStyle:NSDateFormatterMediumStyle]];
        if (pin.layout.flags & SessionHidden) [info addObject:label(@"已隐藏", @"Hidden")];
        if (pin.layout.flags & SessionThrough) [info addObject:label(@"穿透", @"Click-through")];
        if (pin.layout.flags & SessionLocked) [info addObject:label(@"已锁定", @"Locked")];
        caption(doc, NSMakeRect(18,y+32,334,18), [info componentsJoinedByString:@" · "], 11)
            .textColor = NSColor.secondaryLabelColor;
        button(doc, NSMakeRect(354,y+16,98,30), label(@"恢复", @"Reopen"),
               owner, @selector(reopenRecord:)).tag = pin.recordID;
        button(doc, NSMakeRect(455,y+16,98,30), label(@"忘记", @"Forget"),
               owner, @selector(forgetRecord:)).tag = pin.recordID;
        NSBox *rule = [[NSBox alloc] initWithFrame:NSMakeRect(17,y+60,534,1)];
        rule.boxType = NSBoxSeparator;
        [doc addSubview:rule];
        y += 62;
    }
}

static int sessionDirectory(NSString *root, BOOL create) {
    for (NSString *part in root.pathComponents) {
        if ([part.lowercaseString hasSuffix:@".icloud"] ||
            [part.lowercaseString hasPrefix:@"dropbox"]) return -1;
    }
    int parent = gLocal(root, YES);
    if (parent < 0) return -1;
    struct stat info;
    int dir = -1;
    if (!fstat(parent, &info) && info.st_uid == geteuid() &&
        (!create || !mkdirat(parent, sessionFolder, 0700) || errno == EEXIST)) {
        dir = gChild(parent, sessionFolder, YES);
    }
    close(parent);
    if (dir >= 0 && (fstat(dir, &info) || info.st_uid != geteuid() || (info.st_mode & 077))) {
        close(dir);
        return -1;
    }
    return dir;
}

static BOOL sessionSameDir(NSString *root, int dir) {
    int current = sessionDirectory(root, NO);
    if (current < 0) return NO;
    struct stat a, b;
    BOOL same = !fstat(dir, &a) && !fstat(current, &b) &&
        a.st_dev == b.st_dev && a.st_ino == b.st_ino;
    close(current);
    return same;
}

static BOOL sessionPrivateFile(const struct stat *st) {
    return gResident(st) && S_ISREG(st->st_mode) && st->st_uid == geteuid() &&
           st->st_nlink == 1 && !(st->st_mode & 077);
}

// Only names in our private directory may be replaced or cleared. If a
// previous process died mid-write, explicit Save/Clear also retires its stage.
static BOOL sessionCheck(int dir, const char *name, BOOL remove) {
    struct stat st;
    if (fstatat(dir, name, &st, AT_SYMLINK_NOFOLLOW)) return errno == ENOENT;
    return sessionPrivateFile(&st) && (!remove || !unlinkat(dir, name, 0));
}

static BOOL sessionMatches(int dir, const char *name, int fd) {
    struct stat opened, current;
    return !fstat(fd, &opened) && sessionPrivateFile(&opened) &&
        !fstatat(dir, name, &current, AT_SYMLINK_NOFOLLOW) && sessionPrivateFile(&current) &&
        opened.st_dev == current.st_dev && opened.st_ino == current.st_ino;
}

static BOOL sessionClear(NSString *root) {
    int dir = sessionDirectory(root, NO);
    if (dir < 0) return NO;
    BOOL ok = sessionCheck(dir, sessionStage, YES) && sessionCheck(dir, sessionFile, YES);
    if (ok) fsync(dir);
    close(dir);
    return ok;
}

static BOOL sessionWrite(int fd, const void *bytes, size_t len, CC_SHA256_CTX *digest) {
    if (digest) CC_SHA256_Update(digest, bytes, (CC_LONG)len);
    const uint8_t *p = bytes;
    while (len) {
        ssize_t n = write(fd, p, len);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return NO;
        p += n;
        len -= n;
    }
    return YES;
}

// Render one image at a time into fresh sRGB pixels, discarding even embedded
// metadata from a source PNG. Crop at full extent makes an independent raster.
static NSData *sessionPayload(RSSessionPin *pin) {
    if (pin.layout.flags & SessionText) {
        return validPinText(pin.text) ? [pin.text dataUsingEncoding:NSUTF8StringEncoding] : nil;
    }
    CGImageRef pixels = (__bridge CGImageRef)pin.pixels;
    if (!pixels) return nil;
    CGRect full = CGRectMake(0, 0, CGImageGetWidth(pixels), CGImageGetHeight(pixels));
    CGImageRef clean = transformPin(pixels, RSCrop, full);
    if (!clean) return nil;
    @try { return pngData(clean); } @finally { CGImageRelease(clean); }
}

static BOOL sessionEncode(int fd, NSArray<RSSessionPin *> *pins, uint32_t magic) {
    if (!pins.count || pins.count > MaxPins) return NO;
    CC_SHA256_CTX digest;
    CC_SHA256_Init(&digest);
    uint32_t header[] = {magic, SessionVersion, (uint32_t)pins.count};
    for (RSSessionPin *pin in pins) if (pin.pinTitle.length) header[1] = SessionTitles;
    if (!sessionWrite(fd, header, sizeof(header), &digest)) return NO;
    size_t remaining = SessionLimit - sizeof(header) - CC_SHA256_DIGEST_LENGTH;
    NSUInteger budget = MaxResident;
    for (RSSessionPin *pin in pins) {
        @autoreleasepool {
            NSData *data = sessionPayload(pin);
            RSSessionLayout m = pin.layout;
            m.length = (uint32_t)data.length;
            if (!sessionLayoutOK(m) || sizeof(m) + data.length > remaining || m.length > budget) return NO;
            // The cleaned PNG can cost more than the original. Do not replace
            // a working snapshot with one that cannot fit even an empty shelf.
            if (m.flags & SessionText) {
                if (pin.text.length * 2 > budget) return NO;
                budget -= pin.text.length * 2;
            } else {
                NSData *png = nil;
                CGImageRef image = decodeBounded(data, NO, &png, budget);
                if (!image) return NO;
                budget -= png.length + CGImageGetHeight(image) * CGImageGetBytesPerRow(image);
                CGImageRelease(image);
            }
            if (!sessionWrite(fd, &m, sizeof(m), &digest) ||
                !sessionWrite(fd, data.bytes, data.length, &digest)) return NO;
            remaining -= sizeof(m) + data.length;
            if (header[1] == SessionTitles) {
                NSData *title = [pin.pinTitle dataUsingEncoding:NSUTF8StringEncoding];
                if (title.length > RSPinTitleMaxBytes || sizeof(uint16_t)+title.length > remaining ||
                    (pin.pinTitle.length && (!title.length || ![pinTitleNormalized(pin.pinTitle) isEqual:pin.pinTitle])))
                    return NO;
                uint16_t tag = (uint16_t)title.length | (title.length && pin.titleAbove ? SessionAbove : 0);
                if (!sessionWrite(fd,&tag,sizeof(tag),&digest) ||
                    (title.length && !sessionWrite(fd,title.bytes,title.length,&digest))) return NO;
                remaining -= sizeof(tag)+title.length;
            }
        }
    }
    uint8_t sum[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256_Final(sum, &digest);
    return sessionWrite(fd, sum, sizeof(sum), NULL);
}

static BOOL sessionSaveChecked(NSString *root, NSArray<RSSessionPin *> *pins, BOOL *unconfirmed) {
    if (!pins.count || pins.count > MaxPins) return NO;
    int dir = sessionDirectory(root, YES), fd = -1;
    if (dir < 0) return NO;
    BOOL committed = NO;
    @try {
        if (!sessionCheck(dir, sessionFile, NO)) return NO;
        if (!sessionCheck(dir, sessionStage, YES)) {
            if (unconfirmed) *unconfirmed = YES;
            return NO;
        }
        fd = openat(dir, sessionStage, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
        if (fd < 0 || !sessionMatches(dir, sessionStage, fd) || !sessionEncode(fd, pins, SessionMagic) ||
            fsync(fd) || !sessionSameDir(root, dir) || !sessionMatches(dir, sessionStage, fd) ||
            !sessionCheck(dir, sessionFile, NO)) return NO;
        committed = !renameat(dir, sessionStage, dir, sessionFile);
        if (committed) fsync(dir);
        return committed;
    } @finally {
        if (fd >= 0) {
            if (!committed && (!sessionMatches(dir, sessionStage, fd) || unlinkat(dir, sessionStage, 0))) {
                if (unconfirmed) *unconfirmed = YES;
            }
            close(fd);
        }
        close(dir);
    }
}

static BOOL sessionRead(int fd, void *bytes, size_t len, CC_SHA256_CTX *digest) {
    uint8_t *p = bytes;
    size_t remaining = len;
    while (remaining) {
        ssize_t n = read(fd, p, remaining);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return NO;
        p += n;
        remaining -= n;
    }
    if (digest) CC_SHA256_Update(digest, bytes, (CC_LONG)len);
    return YES;
}

static NSArray<RSSessionPin *> *sessionLoadNamed(NSString *root, const char *name, BOOL consume,
                                                NSUInteger slots, NSUInteger budget) {
    int dir = sessionDirectory(root, NO), fd = -1;
    if (dir < 0) return nil;
    @try {
        if (!sessionCheck(dir, name, NO)) return nil;
        fd = gChild(dir, name, NO);
        // A launch snapshot is single use. Claim it before decoding so that
        // a crash or rejected batch cannot resurrect an earlier desktop.
        if (fd < 0 || !sessionMatches(dir, name, fd) || !sessionSameDir(root, dir) ||
            (consume && unlinkat(dir, name, 0))) return nil;
        if (consume) fsync(dir);
        CC_SHA256_CTX digest;
        CC_SHA256_Init(&digest);
        uint32_t header[3];
        struct stat before, after;
        if (fstat(fd, &before) || (consume && before.st_nlink) ||
            before.st_size <= (off_t)(sizeof(header) + CC_SHA256_DIGEST_LENGTH) ||
            before.st_size > SessionLimit || !sessionRead(fd, header, sizeof(header), &digest) ||
            header[0] != (consume ? ResumeMagic : SessionMagic) ||
            (header[1] != SessionVersion && header[1] != SessionTitles) || !header[2] ||
            header[2] > MIN(MaxPins, slots)) return nil;
        size_t remaining = (size_t)before.st_size - sizeof(header) - CC_SHA256_DIGEST_LENGTH;
        NSMutableArray *ready = [NSMutableArray arrayWithCapacity:header[2]];
        for (uint32_t i = 0; i < header[2]; ++i) {
            @autoreleasepool {
                RSSessionLayout m;
                if (remaining < sizeof(m) || !sessionRead(fd, &m, sizeof(m), &digest) ||
                    !sessionLayoutOK(m) || sizeof(m) + m.length > remaining || m.length > budget) return nil;
                remaining -= sizeof(m) + m.length;
                NSMutableData *data = [NSMutableData dataWithLength:m.length];
                if (!data || !sessionRead(fd, data.mutableBytes, m.length, &digest)) return nil;
                RSSessionPin *pin = [RSSessionPin new];
                pin.layout = m;
                if (m.flags & SessionText) {
                    pin.text = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
                    if (!validPinText(pin.text) || pin.text.length * 2 > budget) return nil;
                    budget -= pin.text.length * 2;
                } else {
                    NSData *png = nil;
                    CGImageRef image = decodeBounded(data, NO, &png, budget);
                    if (!image) return nil;
                    pin.pixels = CFBridgingRelease(image);
                    pin.png = png;
                    budget -= png.length + CGImageGetHeight(image) * CGImageGetBytesPerRow(image);
                }
                if (header[1] == SessionTitles) {
                    uint16_t tag;
                    if (remaining < sizeof(tag) || !sessionRead(fd,&tag,sizeof(tag),&digest)) return nil;
                    NSUInteger n = tag & ~SessionAbove;
                    if (n > RSPinTitleMaxBytes || sizeof(tag)+n > remaining || (!n && tag)) return nil;
                    remaining -= sizeof(tag)+n;
                    if (n) {
                        uint8_t bytes[RSPinTitleMaxBytes];
                        if (!sessionRead(fd,bytes,n,&digest)) return nil;
                        NSString *value = [[NSString alloc] initWithBytes:bytes length:n encoding:NSUTF8StringEncoding];
                        NSData *canonical = [pinTitleNormalized(value) dataUsingEncoding:NSUTF8StringEncoding];
                        if (canonical.length != n || memcmp(canonical.bytes,bytes,n)) return nil;
                        pin.pinTitle = value;
                        pin.titleAbove = (tag & SessionAbove) != 0;
                    }
                }
                [ready addObject:pin];
            }
        }
        uint8_t expected[CC_SHA256_DIGEST_LENGTH], actual[CC_SHA256_DIGEST_LENGTH];
        CC_SHA256_Final(actual, &digest);
        if (remaining || !sessionRead(fd, expected, sizeof(expected), NULL) ||
            memcmp(actual, expected, sizeof(actual)) || !sessionSameDir(root, dir) ||
            (!consume && !sessionMatches(dir, name, fd)) || fstat(fd, &after) ||
            (consume && after.st_nlink) ||
            before.st_size != after.st_size || before.st_mtimespec.tv_sec != after.st_mtimespec.tv_sec ||
            before.st_mtimespec.tv_nsec != after.st_mtimespec.tv_nsec) return nil;
        return ready.copy;
    } @finally {
        if (fd >= 0) close(fd);
        close(dir);
    }
}

static NSArray<RSSessionPin *> *sessionLoad(NSString *root, NSUInteger slots, NSUInteger budget) {
    return sessionLoadNamed(root, sessionFile, NO, slots, budget);
}

// Only the main thread touches screens, panels or the live shelf.
static NSScreen *sessionScreen(RSSessionLayout m) {
    NSScreen *containing = nil;
    for (NSScreen *screen in NSScreen.screens) {
        if (m.display && [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue] == m.display)
            return screen;
        if (NSPointInRect(NSMakePoint(m.x, m.y), screen.frame)) containing = screen;
    }
    return containing ?: pointerScreen();
}

static BOOL sessionStillCurrent(RSPinShelf *owner, NSArray *pins, NSUInteger generation) {
    RSSessionPin *transfer = owner.recent.transfer;
    return owner.generation == generation && !owner.recent.terminating &&
        (!transfer || (pins.count == 1 && transfer == pins.firstObject &&
                       [owner.recent entryWithID:transfer.recordID] == transfer));
}

static BOOL sessionPublish(RSPinShelf *owner, NSArray<RSSessionPin *> *pins,
                           NSUInteger ticket, NSUInteger generation) {
    if (!pins.count || owner.pins.count + pins.count > MaxPins ||
        !sessionStillCurrent(owner, pins, generation)) return NO;
    NSMutableArray<RSPinPanel *> *staged = [NSMutableArray arrayWithCapacity:pins.count];
    BOOL committed = NO;
    @try {
        NSUInteger total = 0;
        for (RSSessionPin *pin in pins) {
            RSSessionLayout m = pin.layout;
            NSScreen *screen = sessionScreen(m);
            if (!screen || NSIsEmptyRect(screen.visibleFrame)) return NO;
            RSPinPanel *panel = nil;
            if ([owner buildPanel:&panel text:pin.text image:(__bridge CGImageRef)pin.pixels
                              png:pin.png screen:screen] != PinOK) return NO;
            [staged addObject:panel];
            total += panel.cost;
            if (panel.picture)
                panel.natural = NSMakeSize(panel.picture.size.width / m.backing, panel.picture.size.height / m.backing);
            NSRect work = screen.visibleFrame;
            panel.zoom = MIN(m.zoom, MIN(NSWidth(work) / panel.natural.width, NSHeight(work) / panel.natural.height));
            [panel setFrame:fittedFrame(panel.natural, panel.zoom, NSMakePoint(m.x, m.y), work) display:NO];
            panel.alphaValue = m.opacity;
            panel.pinGroup = m.group;
            panel.locked = (m.flags & SessionLocked) != 0;
            panel.ignoresMouseEvents = (m.flags & SessionThrough) != 0;
            if (pin.pinTitle.length) {
                RSPinTitle *title = pinTitles(panel);
                title.value = pin.pinTitle;
                title.above = pin.titleAbove;
            }
        }
        if (!sessionStillCurrent(owner, pins, generation) || owner.pins.count + staged.count > MaxPins ||
            ![owner canReplace:nil cost:total]) return NO;
        [owner.pins addObjectsFromArray:staged];
        for (NSUInteger i = 0; i < staged.count; i++) {
            if (ticket > owner.hiddenThrough && !(pins[i].layout.flags & SessionHidden))
                [staged[i] orderFrontRegardless];
        }
        if (!sessionStillCurrent(owner, pins, generation)) return NO;
        committed = YES;
        return YES;
    } @finally {
        if (!committed) {
            [owner.pins removeObjectsInArray:staged];
            for (RSPinPanel *panel in staged) {
                @try { [panel orderOut:nil]; [panel close]; } @catch (NSException *e) {}
            }
        }
    }
}

static int reopenClosedPin(RSPinShelf *owner, NSInteger recordID) {
    RSClosedPins *recent = owner.recent;
    RSSessionPin *record = [recent entryWithID:recordID];
    if (!record || recent.terminating) return PinNoClosedPin;
    if (recent.restoring || owner.confirming || owner.pending || owner.batchActive ||
        pendingPinEdits || owner.manager.attachedSheet || owner.pins.count >= MaxPins) return PinLimit;
    if (!NSScreen.screens.count) return PinNoScreen;
    BOOL needsManager = (record.layout.flags & (SessionHidden | SessionThrough)) != 0;
    NSUInteger ticket = ++owner.latestTicket, generation = owner.generation;
    owner.batchActive = YES;
    ++owner.pending;
    ++pendingPinEdits;
    @try {
        BOOL ok = [recent consume:recordID publish:^BOOL(RSSessionPin *pin) {
            return sessionPublish(owner, @[pin], ticket, generation);
        }];
        if (!ok) return PinUnavailable;
        // Keep hidden pins hidden. The manager offers a reachable Show or
        // Restore control even when the reopened panel ignores all clicks.
        if (needsManager) [owner showOpenPins];
        return PinOK;
    } @catch (NSException *e) {
        return PinUnavailable;
    } @finally {
        --pendingPinEdits;
        --owner.pending;
        owner.batchActive = NO;
        [owner refresh];
    }
}

static void sessionNotice(RSPinShelf *owner, NSString *text, BOOL ok) {
    [owner showManager:nil];
    owner.message.textColor = ok ? NSColor.secondaryLabelColor : NSColor.systemRedColor;
    owner.message.stringValue = text;
    owner.message.toolTip = text;
}

static void sessionQueue(RSPinShelf *owner, NSString *root, int command) {
    NSArray<RSSessionPin *> *snapshot = nil;
    if (command == SessionSave) {
        snapshot = sessionCapture(owner);
        if (!snapshot.count) {
            sessionNotice(owner, label(@"没有保存贴图。请确认所有贴图都已退出工具，取消或撤销打码的贴图需重新打码或关闭。",
                @"No pins saved. Exit all pin tools. Finish or redo cancelled or undone redactions, or close those pins."), NO);
            return;
        }
    }
    NSUInteger slots = MaxPins - owner.pins.count, remaining = MaxResident - owner.recent.cost;
    for (RSPinPanel *panel in owner.pins) remaining -= MIN(remaining, panel.cost);
    NSUInteger generation = owner.generation, ticket = ++owner.latestTicket;
    owner.batchActive = YES;
    ++owner.pending;
    ++pendingPinEdits;
    dispatch_async(pinDecoder(), ^{
        @autoreleasepool {
            NSArray<RSSessionPin *> *ready = nil;
            BOOL success = NO;
            BOOL unconfirmed = NO;
            @try {
                if (command == SessionRestore) ready = sessionLoad(root, slots, remaining);
                else if (command == SessionSave) success = sessionSaveChecked(root, snapshot, &unconfirmed);
                else success = sessionClear(root);
            } @catch (NSException *e) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                @try {
                    BOOL ok = success;
                    NSString *message;
                    if (command == SessionRestore) {
                        if (generation != owner.generation) return;
                        ok = sessionPublish(owner, ready, ticket, generation);
                        message = ok ? label(@"快照已追加。隐藏和鼠标穿透状态已保留。",
                                             @"Pins restored, including hidden and click-through states.")
                                     : label(@"未恢复。请检查快照、贴图数量和可用内存。",
                                             @"Nothing restored. Check snapshot, pin count and memory.");
                    } else if (unconfirmed) {
                        message = [label(@"无法确认临时快照已删除。请检查以下位置，文件可能含未加密的贴图。\n",
                            @"A temporary snapshot may still contain unencrypted pins. Check this location.\n")
                            stringByAppendingString:[root stringByAppendingPathComponent:@"PinSession/Pending.eapins"]];
                    } else if (command == SessionSave) {
                        message = ok ? label(@"贴图快照已保存到本机。", @"Pin snapshot saved locally.")
                                     : label(@"未保存。请检查本机目录、图片大小和可用空间。",
                                             @"Not saved. Check the local folder, image sizes and disk space.");
                    } else {
                        message = ok ? label(@"本机贴图快照已清除。", @"Local snapshot cleared.")
                                     : label(@"未找到可清除的本机快照或没有访问权限。",
                                             @"Snapshot missing or unavailable.");
                    }
                    sessionNotice(owner, message, ok);
                } @catch (NSException *e) {
                    [owner report:label(@"无法完成贴图操作。", @"Could not complete the pin operation.")];
                } @finally {
                    --owner.pending;
                    --pendingPinEdits;
                    owner.batchActive = NO;
                    [owner refresh];
                }
            });
        }
    });
    [owner refresh];
}

int rustshot_macos_pin_session(int command, const uint8_t *bytes, size_t length) {
    if (!NSThread.isMainThread) return PinMainThread;
    if (!bytes || !length || length > 4096 || command < SessionSave || command > SessionClear)
        return PinUnavailable;
    @autoreleasepool {
        RSPinShelf *owner = shelf();
        if (owner.confirming || owner.pending || pendingPinEdits || owner.manager.attachedSheet) return PinLimit;
        @try {
            NSString *root = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
            if (!gPathOK(root)) return PinUnavailable;
            if (command == SessionRestore) {
                sessionQueue(owner, root, command);
                return PinOK;
            }
            BOOL save = command == SessionSave;
            if (save && !owner.pins.count) {
                sessionNotice(owner, label(@"暂无贴图，未覆盖快照。", @"No pins. Snapshot unchanged."), NO);
                return PinOK;
            }
            [owner showManager:nil];
            NSAlert *alert = [NSAlert new];
            alert.messageText = save ? label(@"保存本机贴图快照？", @"Save a local pin snapshot?")
                                     : label(@"清除本机贴图快照？", @"Clear the local pin snapshot?");
            alert.informativeText = save
                ? label(@"所有贴图（包括隐藏贴图）的当前内容、标题与布局将保存到本机，覆盖旧快照。文件未加密。请先确认隐私打码已应用。",
                        @"Save all pins, including hidden pins, their titles and layout on this Mac. This replaces the previous snapshot. The file is not encrypted. Apply any redactions first.")
                : label(@"删除已保存的快照并清除最近关闭记录，当前贴图不变。",
                        @"Delete the saved snapshot and clear all recently closed pins. Open pins will not change.");
            [alert addButtonWithTitle:label(@"取消", @"Cancel")];
            [alert addButtonWithTitle:save ? label(@"保存", @"Save") : label(@"清除", @"Clear")];
            owner.confirming = YES;
            ++pendingPinEdits;
            [alert beginSheetModalForWindow:owner.manager completionHandler:^(NSModalResponse result) {
                owner.confirming = NO;
                --pendingPinEdits;
                if (result != NSAlertSecondButtonReturn) return;
                if (!save) [owner forgetClosed:nil];
                @try { sessionQueue(owner, root, command); }
                @catch (NSException *e) {
                    [owner report:label(@"无法完成快照操作。", @"Could not complete the snapshot operation.")];
                }
            }];
            return PinOK;
        } @catch (NSException *e) {
            if (owner.confirming) { owner.confirming = NO; --pendingPinEdits; }
            return PinUnavailable;
        }
    }
}

static RSSessionPin *sampleClosedText(NSString *value, uint32_t group) {
    RSSessionPin *pin = [RSSessionPin new];
    pin.text = value;
    pin.layout = (RSSessionLayout){SessionText, group, 1, 0, 100, 100, 1, 1, 1};
    return closedRecord(pin,nil,NO,MaxClosedBytes);
}

// Exercise transfer, failed publication and privacy with no panels or storage.
int rustshot_macos_pin_test_reopen(bool privacy) {
    @autoreleasepool {
        RSClosedPins *slot = [RSClosedPins new];
        RSSessionPin *text = [RSSessionPin new];
        text.text = @"多行文字 🎨\nSecond line";
        uint32_t flags = SessionText | SessionHidden | SessionThrough | SessionLocked;
        text.layout = (RSSessionLayout){flags, 2, 7, 0, -322.5, 520, 1.25, .6, 1};
        NSUInteger cost = text.text.length * 2;
        if (closedRecord(text, nil, NO, cost-1) || closedRecord(text, nil, YES, cost)) return 1;
        if (![slot insert:closedRecord(text,nil,NO,cost) budget:MaxClosedBytes] ||
            slot.cost != cost || !slot.shortcutID) return 2;
        if (!privacy) {
            __block BOOL verified = NO;
            NSInteger original = slot.shortcutID;
            BOOL consumed = [slot consume:original publish:^BOOL(RSSessionPin *p) {
                RSSessionLayout m = p.layout;
                verified = p == text && m.flags == flags && m.group == 2 && m.display == 7 &&
                    m.x == -322.5 && m.y == 520 && m.zoom == 1.25 && m.opacity == .6 &&
                    !slot.cost && ![slot consume:original publish:^BOOL(RSSessionPin *nested) { return YES; }];
                return NO;
            }];
            if (consumed || !verified || slot.restoring || [slot entryWithID:original] != text || slot.cost != cost) return 3;
            if (![slot consume:original publish:^BOOL(RSSessionPin *p) { return p == text; }] ||
                slot.count || slot.cost || [slot consume:original publish:^BOOL(RSSessionPin *p) { return YES; }]) return 4;
            if (![slot insert:sampleClosedText(text.text,2) budget:MaxClosedBytes] ||
                [slot consume:slot.shortcutID publish:^BOOL(RSSessionPin *p) {
                    [slot forgetGroup:AllPinGroups]; return YES;
                }] || slot.count) return 5;
            if (![slot insert:sampleClosedText(text.text,2) budget:MaxClosedBytes]) return 6;
            [slot terminate];
            return slot.count || slot.cost || !slot.terminating ? 6 : 0;
        }

        [slot remember:nil]; // No shortcut may resurrect an earlier pin.
        if (slot.shortcutID || slot.cost != cost || [closedCaption(text) containsString:@"Second line"]) return 16;
        [slot forgetGroup:AllPinGroups];
        if (slot.count || slot.cost) return 17;
        RSPinPrivacy review = {YES, YES};
        RSPinPrivacy applied = pinPrivacyAfter(review, NO, YES);
        RSPinPrivacy undone = pinPrivacyAfter(applied, YES, NO);
        RSPinPrivacy redone = pinPrivacyAfter(undone, YES, NO);
        if (applied.current || !applied.undo || !undone.current || redone.current ||
            !pinPrivacyAfter(undone, NO, NO).current) return 7;
        CGContextRef ctx = pinBitmap(8, 8, NULL);
        if (!ctx) return 8;
        CGContextSetRGBFillColor(ctx, 1, 0, 0, 1);
        CGContextFillRect(ctx, CGRectMake(0, 0, 8, 8));
        CGImageRef input = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (!input) return 9;
        NSData *previous = pngData(input);
        RSSessionPin *image = [RSSessionPin new];
        image.pixels = CFBridgingRelease(rsPinRedact(input,
            @[[NSValue valueWithRect:NSMakeRect(.25, .25, .5, .5)]]));
        CGImageRelease(input);
        CGImageRef masked = (__bridge CGImageRef)image.pixels;
        if (!masked || !previous) return 10;
        NSData *png = pngData(masked);
        image.layout = (RSSessionLayout){SessionLocked, 3, 7, 0, 50, -7.5, .5, .8, 2};
        cost = png.length + CGImageGetBytesPerRow(masked) * CGImageGetHeight(masked);
        if (!png || [png isEqual:previous] || closedRecord(image, png, NO, cost-1) ||
            closedRecord(image, previous, undone.current, MaxResident)) return 11;
        if (![slot insert:closedRecord(image,png,applied.current,cost+previous.length) budget:MaxClosedBytes]) return 12;
        RSSessionPin *saved = [slot entryWithID:slot.shortcutID];
        if (saved != image || slot.cost != cost || saved.text || ![saved.png isEqual:png]) return 12;
        NSData *encoded = nil;
        CGImageRef copy = decodeImage(saved.png, NO, &encoded);
        if (!copy) return 13;
        BOOL ok = [pinHex(copy, 4, 4) isEqual:@"#000000"] && [pinHex(copy, 0, 0) isEqual:@"#FF0000"];
        CGImageRelease(copy);
        return ok ? 0 : 14;
    }
}

int rustshot_macos_pin_test_closed_queue(bool limits) {
    @autoreleasepool {
        RSClosedPins *queue = [RSClosedPins new];
        if (limits) {
            for (NSUInteger i = 0; i <= MaxClosedPins; ++i) {
                if (![queue insert:sampleClosedText(@"A",i%4) budget:MaxClosedBytes]) return 1;
            }
            if (queue.count != 20 || queue.cost != 40 || [queue entryWithID:1] ||
                queue.shortcutID != 21 || [queue entriesForGroup:AllPinGroups].lastObject.recordID != 2) return 2;
            // A smaller synthetic byte limit exercises the same eviction loop
            // without allocating hundreds of megabytes in the test process.
            if (![queue insert:sampleClosedText(@"BC",1) budget:8] ||
                queue.count != 3 || queue.cost != 8 || [queue entryWithID:19]) return 3;
            if ([queue insert:sampleClosedText(@"oversize",2) budget:8] || queue.count != 3 ||
                queue.cost != 8 || [queue insert:sampleClosedText(@"A",2) budget:MaxClosedBytes+1]) return 4;
            if (![queue insert:sampleClosedText(@"DEFG",0) budget:8] || queue.count != 1 ||
                queue.cost != 8 || queue.shortcutID != 23) return 5;
            [queue terminate];
            if (queue.cost || queue.count || [queue insert:sampleClosedText(@"X",3) budget:8]) return 6;
            return 0;
        }
        RSSessionPin *a = sampleClosedText(@"synthetic secret",1);
        RSSessionPin *b = sampleClosedText(@"BB",0);
        RSSessionPin *c = sampleClosedText(@"CCC",1);
        if (![queue insert:a budget:MaxClosedBytes] || ![queue insert:b budget:MaxClosedBytes] ||
            ![queue insert:c budget:MaxClosedBytes] || queue.shortcutID != c.recordID ||
            ![[queue entriesForGroup:1] isEqual:@[c,a]] || ![[queue entriesForGroup:0] isEqual:@[b]] ||
            [closedCaption(a) containsString:a.text]) return 11;
        NSUInteger total = a.residentCost + b.residentCost + c.residentCost;
        __block BOOL checked = NO;
        if ([queue consume:b.recordID publish:^BOOL(RSSessionPin *p) {
            checked = p == b && queue.cost == total - b.residentCost &&
                ![queue consume:c.recordID publish:^BOOL(RSSessionPin *nested) { return YES; }];
            return NO;
        }] || !checked || queue.cost != total || queue.count != 3 || queue.restoring) return 12;
        if (![queue consume:b.recordID publish:^BOOL(RSSessionPin *p) { return p == b; }] ||
            queue.shortcutID != c.recordID || queue.cost != total - b.residentCost ||
            [queue forget:b.recordID] || [queue entriesForGroup:0].count) return 13;
        if (![queue forget:c.recordID] || queue.shortcutID != a.recordID ||
            [queue consume:c.recordID publish:^BOOL(RSSessionPin *p) { return YES; }]) return 14;
        [queue remember:nil];
        if (queue.shortcutID || [queue entryWithID:a.recordID] != a) return 15;
        RSSessionPin *next = sampleClosedText(@"synthetic secret",2);
        if (![queue insert:next budget:MaxClosedBytes] || [queue forget:c.recordID] ||
            queue.shortcutID != next.recordID || next.recordID <= c.recordID) return 16;
        [queue forgetGroup:2];
        if (queue.shortcutID || queue.count != 1 || queue.cost != a.residentCost) return 17;
        [queue forgetGroup:AllPinGroups];
        if (queue.count || queue.cost || ![queue insert:sampleClosedText(@"X",3) budget:MaxClosedBytes] ||
            queue.shortcutID <= next.recordID || [queue forget:a.recordID]) return 18;
        return 0;
    }
}

// Synthetic files in a private disposable directory. No shelf, display,
// Vision request, real data root, or pasteboard is touched by these fixtures.
static BOOL sessionSave(NSString *root, NSArray<RSSessionPin *> *pins) {
    return sessionSaveChecked(root,pins,NULL);
}

int rustshot_macos_pin_test_session(bool guardrails) {
    @autoreleasepool {
        char path[] = "/private/tmp/eaclip-pin-XXXXXX";
        if (!mkdtemp(path)) return 1;
        NSString *root = [NSString stringWithUTF8String:path];
        int parent = gLocal(root, YES), dir = -1;
        @try {
            if (parent < 0 || sessionLoad(root, MaxPins, MaxResident) ||
                !faccessat(parent, sessionFolder, F_OK, 0)) return 2;
            RSSessionPin *text = [RSSessionPin new];
            text.text = @"多行文字 🎨\nSecond line";
            text.layout = (RSSessionLayout){SessionText | SessionHidden | SessionThrough,
                2, 7, 0, -322.5, 520, 1.25, .6, 1};
            RSSessionPin *picture = [RSSessionPin new];
            picture.layout = (RSSessionLayout){SessionLocked, 3, 9, 0, -404, -5.5, .125, .8, 2};
            CGContextRef ctx = pinBitmap(8, 8, NULL);
            if (!ctx) return 3;
            CGContextSetRGBFillColor(ctx, 1, 0, 0, 1);
            CGContextFillRect(ctx, CGRectMake(0, 0, 8, 8));
            CGImageRef input = CGBitmapContextCreateImage(ctx);
            CGContextRelease(ctx);
            if (!input) return 4;
            picture.png = pngData(input); // deliberately stale: serializer must ignore it
            picture.pixels = CFBridgingRelease(rsPinRedact(input,
                @[[NSValue valueWithRect:NSMakeRect(.25, .25, .5, .5)]]));
            CGImageRelease(input);
            NSArray *pair = @[text, picture];
            if (!picture.png || !picture.pixels || !sessionSave(root, pair)) return 5;
            dir = sessionDirectory(root, NO);
            if (dir < 0) return 6;
            NSArray<RSSessionPin *> *readback = sessionLoad(root, MaxPins, MaxResident);
            if (readback.count != 2 || ![readback[0].text isEqual:text.text] ||
                readback[0].layout.flags != text.layout.flags || readback[0].layout.group != 2 ||
                readback[0].layout.x != -322.5 || readback[0].layout.zoom != 1.25 ||
                readback[0].layout.opacity != .6 || readback[1].layout.backing != 2 ||
                readback[1].layout.flags != SessionLocked || readback[1].layout.y != -5.5) return 7;
            CGImageRef restored = (__bridge CGImageRef)readback[1].pixels;
            if (![pinHex(restored, 4, 4) isEqual:@"#000000"] ||
                ![pinHex(restored, 0, 0) isEqual:@"#FF0000"] ||
                [readback[1].png isEqual:picture.png]) return 8;
            uint8_t rgba[8*8*4] = {0};
            ctx = pinBitmap(8, 8, rgba);
            if (!ctx) return 20;
            CGContextDrawImage(ctx, CGRectMake(0, 0, 8, 8), restored);
            CGContextRelease(ctx);
            for (int i = 0; i < 64; ++i) {
                BOOL masked = i%8 >= 2 && i%8 < 6 && i/8 >= 2 && i/8 < 6;
                if (rgba[4*i] != (masked ? 0 : 255) || rgba[4*i+1] != 0 ||
                    rgba[4*i+2] != 0 || rgba[4*i+3] != 255) return 21;
            }
            if (!guardrails) {
                picture.pinTitle = @"对照图 📍";
                picture.titleAbove = YES;
                if (!sessionSave(root,pair)) return 22;
                readback = sessionLoad(root,MaxPins,MaxResident);
                if (readback.count != 2 || readback[0].pinTitle || !readback[1].titleAbove ||
                    ![readback[1].pinTitle isEqual:picture.pinTitle] ||
                    ![pinHex((__bridge CGImageRef)readback[1].pixels,4,4) isEqual:@"#000000"]) return 23;
                picture.pinTitle = [@"字" stringByPaddingToLength:257 withString:@"字" startingAtIndex:0];
                if (sessionSave(root,pair) || sessionLoad(root,MaxPins,MaxResident).count != 2) return 24;
                text.text = @"replacement";
                if (!sessionSave(root, @[text]) || sessionLoad(root, MaxPins, MaxResident).count != 1 ||
                    !sessionClear(root) || sessionLoad(root, MaxPins, MaxResident)) return 9;
                return 0;
            }
            if (sessionLoad(root, 1, MaxResident) || sessionLoad(root, MaxPins, 3)) return 10;
            RSSessionLayout invalid = picture.layout;
            invalid.zoom = NAN;
            picture.layout = invalid;
            if (sessionSave(root, pair) || sessionLoad(root, MaxPins, MaxResident).count != 2 ||
                !faccessat(dir, sessionStage, F_OK, 0)) return 11;
            if (linkat(dir, sessionFile, dir, "link", 0) || sessionLoad(root, MaxPins, MaxResident) ||
                sessionSave(root, @[text]) || sessionClear(root) || unlinkat(dir, "link", 0)) return 12;
            BOOL unconfirmed = NO;
            if (symlinkat(sessionFile, dir, sessionStage) || sessionSaveChecked(root, @[text], &unconfirmed) || !unconfirmed ||
                sessionClear(root) || unlinkat(dir, sessionStage, 0)) return 13;
            if (symlinkat(".", parent, "alias") || sessionLoad([root stringByAppendingString:@"/alias"], MaxPins, MaxResident) ||
                sessionSave([root stringByAppendingString:@"/alias"], @[text])) return 14;
            if (mkdirat(parent, "CloudStorage", 0700) ||
                sessionSave([root stringByAppendingString:@"/CloudStorage"], @[text])) return 15;
            int fd = openat(dir, sessionFile, O_RDWR | O_NOFOLLOW | O_CLOEXEC);
            if (fd < 0) return 16;
            uint8_t last;
            off_t end = lseek(fd, -1, SEEK_END);
            BOOL altered = end > 0 && pread(fd, &last, 1, end) == 1;
            if (altered) {
                last ^= 1;
                altered = pwrite(fd, &last, 1, end) == 1;
            }
            close(fd);
            if (!altered || sessionLoad(root, MaxPins, MaxResident) || !sessionClear(root)) return 17;
            if (symlinkat("missing", dir, sessionFile) || sessionLoad(root, MaxPins, MaxResident) ||
                sessionSave(root, @[text]) || sessionClear(root)) return 18;
            return 0;
        } @catch (NSException *e) { return 19; }
        @finally {
            if (dir >= 0) {
                unlinkat(dir, sessionFile, 0);
                unlinkat(dir, sessionStage, 0);
                unlinkat(dir, "link", 0);
                close(dir);
            }
            if (parent >= 0) {
                unlinkat(parent, sessionFolder, AT_REMOVEDIR);
                unlinkat(parent, "alias", 0);
                unlinkat(parent, "CloudStorage", AT_REMOVEDIR);
                close(parent);
            }
            rmdir(path);
        }
    }
}
