// All automatic screenshot outputs use one frozen, per-profile configuration.
// The private JSON file never contains image bytes or the last output name.
#import "macos_quick_save.h"
#import "macos_language.h"
#import "macos_local_file.h"
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern void rustshot_gallery_saved_if_current(NSURL *, uint64_t, uint64_t);

// Layout of save_options::SaveMoment. NSStrings never cross the Rust boundary.
typedef struct {
    uint16_t year;
    uint8_t month, day, hour, minute, second;
    uint16_t millisecond;
} RSQMoment;
extern bool rustshot_quick_save_name(const uint8_t *, size_t, uint32_t, uint32_t,
                                    RSQMoment, bool, uint8_t *, size_t);

@interface RSQOptions : NSObject
@property(copy) NSString *directory, *pattern, *recent;
@property RSQFinish onFinish;
@property BOOL jpeg, history;
@property NSInteger quality, revision;
@property NSUInteger historyEpoch;
// A workspace draft must not replace a file that disappeared or was
// substituted while the user edited the in-memory profile.
@property dev_t profileDevice;
@property ino_t profileInode;
@property BOOL legacyDirectoryOnly;
@end
@implementation RSQOptions
@end

@class RSQPanel, RSQSaveAs;
static NSString *const rsqConfig = @"RustShotQuickSave.json";
static NSString *rsqRoot, *rsqDefault;
static RSQOptions *rsqSettings;
static RSQPanel *rsqPanel;
static RSQSaveAs *rsqActiveSave;
static BOOL rsqChoosing, rsqUpdating;
static NSInteger rsqRevision;
static NSUInteger rsqPending;

static NSString *rsqText(NSString *zh, NSString *en) {
    return rsUIIsChinese() ? zh : en;
}

// Stable action IDs, independent of editor button tags and UI language.
static NSArray<NSString *> *rsqFinishKeys(void) {
    return @[@"copy",@"copy-save",@"quick-save",@"pin",@"copy-pin"];
}

RSQFinish rsqCurrentFinish(void) {
    // An installed but unreadable profile must not turn a private save
    // or pin into an unexpected clipboard write.
    return rsqRoot && !rsqSettings ? RSQFinishUnavailable : rsqSettings.onFinish;
}

static RSQMoment rsqMoment(NSDate *date) {
    NSCalendar *calendar = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
    NSDateComponents *c = [calendar components:NSCalendarUnitYear | NSCalendarUnitMonth |
        NSCalendarUnitDay | NSCalendarUnitHour | NSCalendarUnitMinute | NSCalendarUnitSecond |
        NSCalendarUnitNanosecond fromDate:date];
    return (RSQMoment){c.year,c.month,c.day,c.hour,c.minute,c.second,c.nanosecond/1000000};
}

static NSString *rsqName(NSString *pattern, NSUInteger w, NSUInteger h, RSQMoment moment,
                         BOOL jpeg, NSString **failure) {
    if (failure) *failure = rsqText(@"请输入不超过 1024 字节的文件名模板。",
                                   @"Enter a file name template of up to 1024 bytes.");
    if (![pattern isKindOfClass:NSString.class] || !pattern.length || pattern.length > 1024) return nil;
    NSData *input = [pattern dataUsingEncoding:NSUTF8StringEncoding];
    uint8_t output[1024] = {0};
    bool ok = rustshot_quick_save_name(input.bytes,input.length,(uint32_t)w,(uint32_t)h,
                                       moment,jpeg,output,sizeof output);
    NSString *result = [NSString stringWithUTF8String:(const char *)output];
    if (!ok) {
        if (failure && result.length) *failure = result;
        return nil;
    }
    if (!result.length || ![result isEqual:result.lastPathComponent] ||
        !gPathOK([@"/" stringByAppendingString:result])) {
        if (failure) *failure = rsqText(@"请更换文件名，避免隐藏文件、云盘名称和特殊字符。",
                                      @"Avoid hidden files, cloud folder names and special characters.");
        return nil;
    }
    return result;
}

static RSQOptions *rsqMake(NSString *folder, NSString *pattern, BOOL jpeg, NSInteger quality, BOOL history) {
    if (!gPathOK(folder) || quality < 1 || quality > 100 ||
        !rsqName(pattern,32768,32768,(RSQMoment){2026,12,28,15,30,22,123},jpeg,NULL)) return nil;
    RSQOptions *o = [RSQOptions new];
    o.directory = folder;
    o.pattern = pattern;
    o.jpeg = jpeg;
    o.quality = quality;
    o.history = history;
    return o;
}

static NSString *rsqDefaultPattern(void) {
    return rsqText(@"截图_{date}_{time}_{width}x{height}",@"Screenshot_{date}_{time}_{width}x{height}");
}

static RSQOptions *rsqDefaults(NSString *folder) {
    return rsqMake(folder,rsqDefaultPattern(),NO,90,YES);
}

static RSQOptions *rsqWithFolder(RSQOptions *original, NSString *folder) {
    RSQOptions *next = rsqMake(folder,original.pattern,original.jpeg,original.quality,original.history);
    next.onFinish = original.onFinish;
    next.recent = original.history ? original.recent : nil;
    return next;
}

// Do not resolve symlinks, enumerate volumes, or touch a remembered directory
// at startup. A user selecting the shortcut must pass the live folder checks.
static NSString *rsqAlternate(RSQOptions *o) {
    if (!o.history || !gPathOK(o.recent)) return nil;
    // Only suppress duplicate hints. Keep the original spelling for writes.
    NSCharacterSet *separators = [NSCharacterSet characterSetWithCharactersInString:@"/"];
    NSString *last = [o.recent stringByTrimmingCharactersInSet:separators];
    NSString *active = [o.directory stringByTrimmingCharactersInSet:separators];
    if ([last caseInsensitiveCompare:active] == NSOrderedSame) return nil;
    return o.recent;
}

static BOOL rsqSameOutput(RSQOptions *a, RSQOptions *b) {
    return [a.directory isEqual:b.directory] && [a.pattern isEqual:b.pattern] &&
        a.jpeg == b.jpeg && a.quality == b.quality;
}

static BOOL rsqSameRules(RSQOptions *a, RSQOptions *b) {
    return rsqSameOutput(a,b) && a.history == b.history && a.onFinish == b.onFinish;
}

// Only explicit changes relative to the panel's baseline may replace newer
// settings. A folder change never commits a template or privacy draft.
static RSQOptions *rsqMerge(RSQOptions *latest, RSQOptions *base, RSQOptions *draft) {
    if (!latest || !base || !draft) return nil;
    RSQOptions *merged = rsqMake(
        [base.directory isEqual:draft.directory] ? latest.directory : draft.directory,
        [base.pattern isEqual:draft.pattern] ? latest.pattern : draft.pattern,
        base.jpeg == draft.jpeg ? latest.jpeg : draft.jpeg,
        base.quality == draft.quality ? latest.quality : draft.quality,
        base.history == draft.history ? latest.history : draft.history);
    merged.onFinish = base.onFinish == draft.onFinish ? latest.onFinish : draft.onFinish;
    merged.recent = merged.history ? latest.recent : nil;
    return merged;
}

static NSString *rsqStage(int dir, NSData *data, struct stat *published) {
    if (!data.length) return nil;
    NSString *name = [@".eaclip-" stringByAppendingString:NSUUID.UUID.UUIDString];
    const char *leaf = name.fileSystemRepresentation;
    int fd = openat(dir, leaf, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
    if (fd < 0) return nil;
    NSUInteger done = 0;
    while (done < data.length) {
        ssize_t n = write(fd,(const uint8_t *)data.bytes+done,data.length-done);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        done += n;
    }
    BOOL ok = done == data.length && fsync(fd) == 0 && (!published || !fstat(fd,published));
    if (close(fd)) ok = NO;
    if (ok) return name;
    unlinkat(dir,leaf,0);
    return nil;
}

static BOOL rsqConfigFile(const struct stat *info) {
#ifdef UF_HIDDEN
    if (info->st_flags & UF_HIDDEN) return NO;
#endif
    return S_ISREG(info->st_mode) && info->st_uid == geteuid() && info->st_nlink == 1 && gResident(info);
}

// A broken preference must not silently redirect a capture to another folder.
static RSQOptions *rsqRead(int root, NSString *fallback) {
    const char *name = rsqConfig.fileSystemRepresentation;
    struct stat info;
    if (fstatat(root,name,&info,AT_SYMLINK_NOFOLLOW)) return errno == ENOENT ? rsqDefaults(fallback) : nil;
    if (!rsqConfigFile(&info)) return nil;
    int fd = gChild(root,name,NO);
    if (fd < 0) return nil;
    @try {
        if (fstat(fd,&info) || !rsqConfigFile(&info) || info.st_size <= 0 || info.st_size > 32768) return nil;
        NSMutableData *data = [NSMutableData dataWithLength:(NSUInteger)info.st_size];
        if (read(fd,data.mutableBytes,data.length) != info.st_size) return nil;
        NSDictionary *json = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
        if (![json isKindOfClass:NSDictionary.class]) return nil;
        NSString *folder = json[@"directory"];
        NSNumber *version = json[@"version"];
        if (![version isKindOfClass:NSNumber.class] ||
            CFGetTypeID((__bridge CFTypeRef)version) == CFBooleanGetTypeID()) return nil;
        if ([version isEqual:@1]) {
            RSQOptions *o = rsqDefaults(folder);
            o.legacyDirectoryOnly = YES;
            o.profileDevice = info.st_dev;
            o.profileInode = info.st_ino;
            return o;
        }
        NSNumber *quality = json[@"jpegQuality"], *history = json[@"keepHistory"];
        NSString *format = json[@"format"];
        if (![version isEqual:@2] || ![format isKindOfClass:NSString.class] ||
            ![@[@"png",@"jpeg"] containsObject:format] ||
            ![quality isKindOfClass:NSNumber.class] || CFGetTypeID((__bridge CFTypeRef)quality) == CFBooleanGetTypeID() ||
            quality.doubleValue != quality.integerValue || ![history isKindOfClass:NSNumber.class] ||
            CFGetTypeID((__bridge CFTypeRef)history) != CFBooleanGetTypeID()) return nil;
        RSQOptions *o = rsqMake(folder,json[@"template"],[format isEqual:@"jpeg"],
                                quality.integerValue,history.boolValue);
        if (json[@"onFinish"]) {
            if (![json[@"onFinish"] isKindOfClass:NSString.class]) return nil;
            NSUInteger index = [rsqFinishKeys() indexOfObject:json[@"onFinish"]];
            if (index == NSNotFound) return nil;
            o.onFinish = (RSQFinish)index;
        }
        // Older v2 profiles have no recentDirectory. Never let an invalid
        // optional hint redirect output or invalidate the explicit rules.
        if (o.history && gPathOK(json[@"recentDirectory"])) o.recent = json[@"recentDirectory"];
        o.profileDevice = info.st_dev;
        o.profileInode = info.st_ino;
        return o;
    } @finally { close(fd); }
}

static int rsqOpenFolder(NSString *directory, BOOL createDefault) {
    if (!createDefault) return gLocal(directory,YES);
    if (!gPathOK(directory)) return -1;
    int parent = gLocal(directory.stringByDeletingLastPathComponent,YES);
    if (parent < 0) return -1;
    NSString *name = directory.lastPathComponent;
    int dir = -1;
    if (!mkdirat(parent,name.fileSystemRepresentation,0700) || errno == EEXIST)
        dir = gChild(parent,name.fileSystemRepresentation,YES);
    close(parent);
    return dir;
}

static BOOL rsqSame(int fd, struct stat expected);
typedef NS_ENUM(NSInteger, RSQChange) {
    RSQRules, RSQFolder, RSQLastFolder, RSQImage,
    RSQWorkspaceRules, RSQWorkspaceFolder, RSQWorkspaceLastFolder
};

static BOOL rsqWritable(NSString *path, BOOL create) {
    int fd = rsqOpenFolder(path,create);
    if (fd < 0) return NO;
    BOOL ok = !faccessat(fd,".",W_OK|X_OK,0);
    close(fd);
    return ok;
}

static BOOL rsqUnchanged(int dir, const char *name, const struct stat *before) {
    struct stat now;
    if (fstatat(dir,name,&now,AT_SYMLINK_NOFOLLOW)) return !before && errno == ENOENT;
    return before && rsqConfigFile(&now) && now.st_dev == before->st_dev && now.st_ino == before->st_ino &&
        now.st_size == before->st_size && now.st_ctimespec.tv_sec == before->st_ctimespec.tv_sec &&
        now.st_ctimespec.tv_nsec == before->st_ctimespec.tv_nsec;
}

// Every live transaction runs on rsqOutputQueue. Read the latest profile
// before merging, then reject a replaced profile, staged file or output.
static RSQOptions *rsqUpdate(NSString *root, NSString *defaultFolder, RSQChange change,
                             RSQOptions *base, RSQOptions *draft, NSURL *saved, struct stat output) {
    if (!gPathOK(root) || (change != RSQImage && !draft)) return nil;
    int dir = gLocal(root,YES);
    if (dir < 0) return nil;
    NSString *temp = nil;
    @try {
        const char *leaf = rsqConfig.fileSystemRepresentation;
        struct stat parent, previous, staged;
        if (fstat(dir,&parent)) return nil;
        BOOL exists = !fstatat(dir,leaf,&previous,AT_SYMLINK_NOFOLLOW);
        if (exists ? !rsqConfigFile(&previous) : errno != ENOENT) return nil;
        RSQOptions *latest = exists ? rsqRead(dir,defaultFolder) : base;
        if (change == RSQWorkspaceRules || change == RSQWorkspaceFolder || change == RSQWorkspaceLastFolder) {
            // A legacy file contains only a directory. Its invented default
            // pattern may have been localized in a different language at launch.
            if (exists && latest.legacyDirectoryOnly && base.legacyDirectoryOnly)
                latest.pattern = base.pattern;
            if (!base || !latest || exists != (base.profileInode != 0) ||
                (exists && (previous.st_dev != base.profileDevice || previous.st_ino != base.profileInode)) ||
                !rsqSameRules(latest,base) ||
                !(latest.recent == base.recent || [latest.recent isEqual:base.recent])) return nil;
            change = change == RSQWorkspaceRules ? RSQRules :
                (change == RSQWorkspaceFolder ? RSQFolder : RSQLastFolder);
        }
        // Only the settings form explicitly repairing an unreadable profile
        // can replace it. An image or a folder choice must never do so.
        if ((!latest || !base) && !(change == RSQRules && !base)) return nil;
        RSQOptions *o = nil;
        if (change == RSQFolder || change == RSQLastFolder) {
            if (change == RSQLastFolder && ![draft.directory isEqual:rsqAlternate(latest)]) return nil;
            o = rsqWithFolder(latest,draft.directory);
        } else if (change == RSQImage) {
            if (!draft && (!base.history || !latest.history)) return nil;
            if (!saved.isFileURL || !rsqSame(gLocal(saved.path,NO),output)) return nil;
            NSString *recent = saved.URLByDeletingLastPathComponent.path;
            if (!gPathOK(recent)) return nil;
            o = draft ? rsqMerge(latest,base,draft) : rsqWithFolder(latest,latest.directory);
            if (base.history && latest.history && o.history) o.recent = recent;
        } else {
            o = base ? rsqMerge(latest,base,draft) : draft;
        }
        if (!o || (NSUInteger)o.onFinish >= rsqFinishKeys().count) return nil;
        // Remembering an output alone must never access a different, possibly
        // unmounted Quick Save folder. A missing recent folder is never created.
        // Revoking history and clearing the last folder must work even when
        // the unchanged output directory is disconnected. Do not recreate it.
        BOOL privacyOnly = change == RSQRules && base.history && !draft.history && !o.history &&
            rsqSameOutput(base,draft) && [base.directory isEqual:latest.directory] && rsqSameOutput(latest,o);
        // Switching away from saving should work even if the previous
        // destination is no longer mounted. Do not touch it in that case.
        BOOL finishOnly = change == RSQRules && base && base.onFinish != draft.onFinish &&
            o.onFinish != RSQFinishCopySave && o.onFinish != RSQFinishSave &&
            rsqSameOutput(base,draft) && rsqSameOutput(latest,o) && draft.history == base.history;
        if (!privacyOnly && !finishOnly && (change != RSQImage || (draft && ![o.directory isEqual:latest.directory]))) {
            BOOL create = change != RSQLastFolder && [o.directory isEqual:defaultFolder];
            if (!rsqWritable(o.directory,create)) return nil;
        }
        if (exists && base && o.history && rsqSameRules(latest,o) &&
            (latest.recent == o.recent || [latest.recent isEqual:o.recent])) {
            return rsqUnchanged(dir,leaf,&previous) && rsqSame(gLocal(root,YES),parent) ? latest : nil;
        }
        NSMutableDictionary *json = [@{@"version":@2,@"directory":o.directory,@"template":o.pattern,
            @"format":o.jpeg ? @"jpeg" : @"png",@"jpegQuality":@(o.quality),
            @"keepHistory":o.history ? @YES : @NO,@"onFinish":rsqFinishKeys()[o.onFinish]} mutableCopy];
        if (o.history && gPathOK(o.recent)) json[@"recentDirectory"] = o.recent;
        NSData *bytes = [NSJSONSerialization dataWithJSONObject:json options:0 error:NULL];
        if (bytes.length > 32768) return nil;
        temp = rsqStage(dir,bytes,&staged);
        if (!temp || !rsqSame(gLocal(root,YES),parent) ||
            !rsqUnchanged(dir,temp.fileSystemRepresentation,&staged) ||
            (saved && !rsqSame(gLocal(saved.path,NO),output)) ||
            !rsqUnchanged(dir,leaf,exists ? &previous : NULL)) return nil;
        if (exists ? renameat(dir,temp.fileSystemRepresentation,dir,leaf) :
            renameatx_np(dir,temp.fileSystemRepresentation,dir,leaf,RENAME_EXCL)) return nil;
        temp = nil;
        o.profileDevice = staged.st_dev;
        o.profileInode = staged.st_ino;
        return o;
    } @finally {
        if (temp) unlinkat(dir,temp.fileSystemRepresentation,0);
        close(dir);
    }
}

static BOOL rsqStore(NSString *root, RSQOptions *o, BOOL createDefault) {
    return rsqUpdate(root,createDefault ? o.directory : nil,RSQRules,nil,o,nil,(struct stat){0}) != nil;
}

// A PNG can carry a fully opaque alpha plane. Test actual pixels before
// converting it to JPEG. Retain the original PNG if opacity cannot be proven.
static BOOL rsqOpaque(CGImageRef image) {
    switch (CGImageGetAlphaInfo(image)) {
        case kCGImageAlphaNone: case kCGImageAlphaNoneSkipFirst: case kCGImageAlphaNoneSkipLast:
            return YES;
        default: break;
    }
    if (CGImageGetBitsPerComponent(image) > 8) return NO;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    CGContextRef mask = CGBitmapContextCreate(NULL,w,h,8,0,NULL,kCGImageAlphaOnly);
    if (!mask) return NO;
    @try {
        CGContextClearRect(mask,CGRectMake(0,0,w,h));
        CGContextSetBlendMode(mask,kCGBlendModeCopy);
        CGContextSetInterpolationQuality(mask,kCGInterpolationNone);
        CGContextDrawImage(mask,CGRectMake(0,0,w,h),image);
        const uint8_t *alpha = CGBitmapContextGetData(mask);
        size_t row = CGBitmapContextGetBytesPerRow(mask);
        if (!alpha || row < w) return NO;
        for (size_t y=0; y<h; ++y)
            for (size_t x=0; x<w; ++x)
                if (alpha[y*row+x] != 255) return NO;
        return YES;
    } @finally { CGContextRelease(mask); }
}

// A save panel keeps at most one verified source and one output. PNG uses
// its original bytes. Only a proven opaque 8-bit raster can be re-encoded.
@interface RSQSource : NSObject
@property(strong) NSData *png;
@property(strong) id opaqueImage;
@property NSUInteger width, height;
@end
@implementation RSQSource
@end

static uint32_t rsqExifNumber(const uint8_t *bytes, size_t count, BOOL little) {
    uint32_t result = 0;
    for (size_t i = 0; i < count; ++i)
        result = (result << 8) | bytes[little ? count - 1 - i : i];
    return result;
}

// A PNG eXIf chunk can contain only resolution or color metadata. When
// ImageIO reports no orientation, check just the primary TIFF directory.
// Do not follow offsets to other images or guess a missing transform.
static BOOL rsqExifIsUpright(const uint8_t *data, size_t length) {
    if (length >= 6 && !memcmp(data,"Exif\0\0",6)) { data += 6; length -= 6; }
    if (length < 8) return NO;
    BOOL little = !memcmp(data,"II",2);
    if ((!little && memcmp(data,"MM",2)) || rsqExifNumber(data+2,2,little) != 42) return NO;
    size_t start = rsqExifNumber(data+4,4,little);
    if (start < 8 || start > length - 2) return NO;
    size_t count = rsqExifNumber(data+start,2,little);
    if (count > (length - start - 2) / 12) return NO;
    for (size_t i = 0; i < count; ++i) {
        const uint8_t *entry = data + start + 2 + i * 12;
        if (rsqExifNumber(entry,2,little) != 0x0112) continue;
        if (rsqExifNumber(entry+2,2,little) != 3 || rsqExifNumber(entry+4,4,little) != 1 ||
            rsqExifNumber(entry+8,2,little) != 1) return NO;
    }
    return YES;
}

static NSUInteger rsqPNGOrientation(NSData *png, NSDictionary *props) {
    NSNumber *tag = props[(__bridge NSString *)kCGImagePropertyOrientation];
    if (tag) {
        if (![tag isKindOfClass:NSNumber.class] || CFGetTypeID((__bridge CFTypeRef)tag) == CFBooleanGetTypeID() ||
            tag.integerValue < 1 || tag.integerValue > 8 || tag.doubleValue != tag.integerValue) return 0;
        return tag.unsignedIntegerValue;
    }
    const uint8_t *bytes = png.bytes;
    for (NSUInteger offset = 8; offset + 12 <= png.length;) {
        const uint8_t *chunk = bytes + offset;
        NSUInteger length = rsqExifNumber(chunk,4,NO);
        if (length > png.length - offset - 12) return 0;
        if (!memcmp(chunk + 4,"eXIf",4) && !rsqExifIsUpright(chunk+8,length)) return 0;
        if (!memcmp(chunk + 4,"IEND",4)) return 1;
        offset += length + 12;
    }
    return 0;
}

// ImageIO's metadata dictionary need not report a depth for a PNG. The
// mandatory IHDR has the original bit depth even for a downsampled decode.
static BOOL rsqSupportedDepth(NSData *png) {
    if (png.length < 33) return NO;
    const uint8_t *header = png.bytes;
    if (memcmp(header,"\x89PNG\r\n\x1a\n",8) || memcmp(header+12,"IHDR",4)) return NO;
    switch (header[24]) {
        case 1: case 2: case 4: case 8: return YES;
        default: return NO;
    }
}

static RSQSource *rsqSource(NSData *png, BOOL checkOpacity) {
    if (!png.length) return nil;
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)png,NULL);
    if (!src) return nil;
    @try {
        CFStringRef type = CGImageSourceGetType(src);
        if (!type || !CFEqual(type,CFSTR("public.png")) || CGImageSourceGetCount(src) != 1 ||
            CGImageSourceGetStatus(src) != kCGImageStatusComplete) return nil;
        NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src,0,NULL));
        NSUInteger w = [props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntegerValue];
        NSUInteger h = [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntegerValue];
        if (!w || !h || w > 32768 || h > 32768 || w > 40000000 / h) return nil;
        RSQSource *source = [RSQSource new];
        source.png = png;
        NSUInteger orientation = rsqPNGOrientation(png,props);
        source.width = orientation >= 5 ? h : w;
        source.height = orientation >= 5 ? w : h;
        if (checkOpacity && orientation && rsqSupportedDepth(png)) {
            // Match the pin's full-size display transform, including mirrors.
            // JPEG gets already-oriented pixels and no orientation metadata.
            NSDictionary *options = @{
                (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways:@YES,
                (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform:@YES,
                (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize:@(MAX(w,h)),
                (__bridge NSString *)kCGImageSourceShouldCacheImmediately:@YES
            };
            CGImageRef image = orientation == 1 ? CGImageSourceCreateImageAtIndex(src,0,(__bridge CFDictionaryRef)options) :
                CGImageSourceCreateThumbnailAtIndex(src,0,(__bridge CFDictionaryRef)options);
            if (image) {
                @try {
                    CGImageAlphaInfo alpha = CGImageGetAlphaInfo(image);
                    BOOL missingAlpha = [props[(__bridge NSString *)kCGImagePropertyHasAlpha] boolValue] &&
                        (alpha == kCGImageAlphaNone || alpha == kCGImageAlphaNoneSkipFirst ||
                         alpha == kCGImageAlphaNoneSkipLast);
                    if (!missingAlpha && CGImageGetWidth(image) == source.width &&
                        CGImageGetHeight(image) == source.height &&
                        CGImageGetBitsPerComponent(image) <= 8 && rsqOpaque(image) &&
                        CGImageSourceGetStatus(src) == kCGImageStatusComplete)
                        source.opaqueImage = (__bridge id)image;
                } @finally { CGImageRelease(image); }
            }
        }
        return source;
    } @finally { CFRelease(src); }
}

static NSData *rsqJPEG(RSQSource *source, NSInteger quality) {
    if (!source.opaqueImage || quality < 1 || quality > 100) return nil;
    NSMutableData *jpeg = [NSMutableData data];
    CGImageDestinationRef dest = CGImageDestinationCreateWithData(
        (__bridge CFMutableDataRef)jpeg,CFSTR("public.jpeg"),1,NULL);
    if (!dest) return nil;
    @try {
        NSDictionary *options = @{
            (__bridge NSString *)kCGImageDestinationLossyCompressionQuality:@(quality/100.0)
        };
        CGImageDestinationAddImage(dest,(__bridge CGImageRef)source.opaqueImage,(__bridge CFDictionaryRef)options);
        return CGImageDestinationFinalize(dest) && jpeg.length ? jpeg : nil;
    } @finally { CFRelease(dest); }
}

static NSData *rsqEncode(NSData *png, RSQOptions *o, RSQMoment moment, NSString **name) {
    if (!o.directory) return nil;
    RSQSource *source = rsqSource(png,o.jpeg);
    if (!source) return nil;
    BOOL jpeg = o.jpeg && source.opaqueImage;
    *name = rsqName(o.pattern,source.width,source.height,moment,jpeg,NULL);
    if (!*name) return nil;
    return jpeg ? rsqJPEG(source,o.quality) : png;
}

static BOOL rsqSame(int fd, struct stat expected) {
    struct stat current;
    BOOL ok = fd >= 0 && !fstat(fd,&current) && current.st_dev == expected.st_dev &&
        current.st_ino == expected.st_ino;
    if (fd >= 0) close(fd);
    return ok;
}

// Verify the bytes off the main thread. The gallery checks device and inode
// again when its catalog queue reaches this file.
static BOOL rsqMatchSaved(NSURL *url, NSData *data, struct stat *output) {
    if (!url.isFileURL || !data.length) return NO;
    int fd = gLocal(url.path,NO);
    if (fd < 0) return NO;
    @try {
        struct stat info, after;
        if (fstat(fd,&info) || info.st_size != (off_t)data.length) return NO;
        uint8_t buffer[16384];
        const uint8_t *bytes = data.bytes;
        for (NSUInteger offset = 0; offset < data.length;) {
            ssize_t count = read(fd,buffer,MIN(sizeof buffer,data.length-offset));
            if (count < 0 && errno == EINTR) continue;
            if (count <= 0 || memcmp(buffer,bytes+offset,(size_t)count)) return NO;
            offset += (NSUInteger)count;
        }
        if (fstat(fd,&after) || info.st_size != after.st_size ||
            info.st_ctimespec.tv_sec != after.st_ctimespec.tv_sec ||
            info.st_ctimespec.tv_nsec != after.st_ctimespec.tv_nsec) return NO;
        *output = info;
        return YES;
    } @finally { close(fd); }
}

static NSURL *rsqWrite(NSData *png, RSQOptions *o, BOOL createDefault, RSQMoment moment, struct stat *output) {
    NSString *original = nil;
    NSData *encoded = rsqEncode(png,o,moment,&original);
    if (!encoded) return nil;
    NSString *directory = o.directory;
    int dir = rsqOpenFolder(directory,createDefault);
    if (dir < 0) return nil;
    NSString *temp = nil;
    @try {
        struct stat parent, published;
        if (fstat(dir,&parent)) return nil;
        temp = rsqStage(dir,encoded,&published);
        if (!temp) return nil;
        // Retry only collisions, including a competing save or a dangling link.
        NSString *stem = original.stringByDeletingPathExtension;
        for (int i=0; i<10000; ++i) {
            @autoreleasepool {
                NSString *name = i ? [NSString stringWithFormat:@"%@ (%d).%@",stem,i,original.pathExtension] : original;
                NSString *path = [directory stringByAppendingPathComponent:name];
                if (!gPathOK(path) || !rsqSame(gLocal(directory,YES),parent)) return nil;
                NSURL *url = [NSURL fileURLWithPath:path isDirectory:NO];
                if (!renameatx_np(dir,temp.fileSystemRepresentation,dir,name.fileSystemRepresentation,RENAME_EXCL)) {
                    temp = nil;
                    if (output) *output = published;
                    if (!rsqSame(gLocal(path,NO),published)) return nil;
                    return url;
                }
                if (errno != EEXIST) return nil;
            }
        }
        return nil;
    } @finally {
        if (temp) unlinkat(dir,temp.fileSystemRepresentation,0);
        close(dir);
    }
}

static BOOL rsqPreferencesBusy(void) { return rsqChoosing || rsqUpdating || rsqPanel != nil; }
BOOL rsqBusy(void) { return rsqPreferencesBusy() || rsqActiveSave != nil || rsqPending; }
// A non-nil sentinel keeps the drag-to-save interaction recoverable even with
// broken preferences. rsqEncode won't write until the user repairs the folder.
RSQOptions *rsqCurrent(void) { return rsqSettings ?: [RSQOptions new]; }
RSQOptions *rsqWithoutHistory(RSQOptions *options) {
    if (!options.history) return options;
    // Strip only this capture's automatic registration and recent directory.
    // Never change the user's global history preference.
    RSQOptions *copy = rsqWithFolder(options,options.directory);
    copy.history = NO;
    copy.recent = nil;
    copy.revision = options.revision;
    copy.historyEpoch = options.historyEpoch;
    return copy ?: [RSQOptions new];
}
static BOOL rsqKeepHistory(void) { return !rsqRoot || rsqSettings.history; }

// Only successfully applied privacy changes retire pending gallery work.
// A change to the output name, format or folder still allows registration.
static void rsqInheritHistory(RSQOptions *next, RSQOptions *previous) {
    next.historyEpoch = previous.historyEpoch + (previous.history != next.history);
}

static BOOL rsqMayRegister(RSQOptions *snapshot, RSQOptions *current, BOOL installed) {
    // Standalone Save As can operate without any installed preferences.
    if (!installed) return YES;
    return snapshot.history && current.history && snapshot.historyEpoch == current.historyEpoch;
}

NSString *rsqQuickTitle(RSQOptions *o, BOOL showPath) {
    NSString *format = o.jpeg ? rsqText(@"JPEG（透明图用 PNG）",@"JPEG (PNG for transparency)") : @"PNG";
    NSString *title = [NSString stringWithFormat:@"%@ %@  ⌃⌘S",rsqText(@"快速保存",@"Quick Save"),format];
    return showPath && o.directory ? [title stringByAppendingFormat:@"\n%@",o.directory] : title;
}

// Bound simultaneous decodes and JPEG encodes across pins and the editor.
static dispatch_queue_t rsqOutputQueue(void) {
    static dispatch_queue_t queue;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ queue = dispatch_queue_create("cc.alinko.rustshot.quick-save",DISPATCH_QUEUE_SERIAL); });
    return queue;
}

// Called only on the output queue after a rejected workspace transaction.
// Rebind a stable, equivalent replacement without accepting new output rules
// or writing the rejected draft. A missing profile must not invent defaults.
static RSQOptions *rsqEquivalentReplacement(NSString *root, RSQOptions *base) {
    if (!base) return nil;
    int dir = gLocal(root,YES);
    if (dir < 0) return nil;
    @try {
        struct stat parent, file;
        const char *leaf = rsqConfig.fileSystemRepresentation;
        if (fstat(dir,&parent) || fstatat(dir,leaf,&file,AT_SYMLINK_NOFOLLOW) ||
            !rsqConfigFile(&file) || !file.st_ino ||
            (file.st_dev == base.profileDevice && file.st_ino == base.profileInode)) return nil;
        RSQOptions *latest = rsqRead(dir,nil);
        if (!latest || latest.profileDevice != file.st_dev || latest.profileInode != file.st_ino ||
            latest.legacyDirectoryOnly != base.legacyDirectoryOnly) return nil;
        // A legacy profile stores only the folder. Its generated template
        // should not change merely because the UI language changed.
        if (latest.legacyDirectoryOnly) latest.pattern = base.pattern;
        if (!rsqSameRules(latest,base) ||
            !(latest.recent == base.recent || [latest.recent isEqual:base.recent]) ||
            !rsqUnchanged(dir,leaf,&file) || !rsqSame(gLocal(root,YES),parent)) return nil;
        return latest;
    } @finally { close(dir); }
}

static void rsqRefreshPanel(RSQOptions *latest);
static void rsqCommit(RSQChange change, RSQOptions *base, RSQOptions *draft,
                      NSURL *saved, struct stat output, void (^finish)(BOOL)) {
    BOOL writesRules = draft != nil;
    if (!rsqRoot || (writesRules && rsqUpdating)) { finish(NO); return; }
    if (writesRules) rsqUpdating = YES;
    ++rsqPending;
    NSString *root = rsqRoot, *fallback = rsqDefault;
    dispatch_async(rsqOutputQueue(), ^{
        @autoreleasepool {
            RSQOptions *next = nil, *replacement = nil;
            @try {
                next = rsqUpdate(root,fallback,change,base,draft,saved,output);
                if (!next && (change == RSQWorkspaceRules || change == RSQWorkspaceFolder ||
                              change == RSQWorkspaceLastFolder))
                    replacement = rsqEquivalentReplacement(root,base);
            }
            @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                --rsqPending;
                if (writesRules) rsqUpdating = NO;
                // A refreshed identity retires old workspace forms, even if
                // every visible value is unchanged. It is never a successful save.
                RSQOptions *accepted = next ?: (rsqSettings == base && rsqRoot == root ? replacement : nil);
                if (accepted) {
                    if (!next || !rsqSameRules(rsqSettings,accepted)) ++rsqRevision;
                    rsqInheritHistory(accepted,rsqSettings);
                    accepted.revision = rsqRevision;
                    rsqSettings = accepted;
                    rsqRefreshPanel(accepted);
                }
                finish(next != nil);
            });
        }
    });
}

// A queued render may have captured rules that were subsequently changed,
// including a history off/on cycle. Recent-only updates do not age the rules.
static BOOL rsqMayRemember(RSQOptions *snapshot, RSQOptions *current, NSInteger revision) {
    return snapshot && current && snapshot.revision == revision &&
        current.revision == revision && rsqSameRules(snapshot,current);
}

static void rsqSaved(NSURL *url, struct stat output, RSQOptions *base, RSQOptions *draft) {
    if (!rsqRoot || rsqUpdating || !url || !rsqMayRemember(base,rsqSettings,rsqRevision)) return;
    if (!draft && !base.history) return;
    rsqCommit(RSQImage,base,draft,url,output,^(BOOL ok) {
        if (ok || !draft) return;
        NSAlert *alert = [NSAlert new];
        alert.messageText = rsqText(@"已保存图片，未能更新快速保存设置",
            @"Image saved. Quick Save settings could not be updated.");
        [alert runModal];
    });
}

void rsqSavePNG(NSData *png, RSQOptions *options, void (^completion)(NSURL *, NSString *)) {
    rsqSaveReport(png,options,^(NSURL *url, NSString *error, BOOL published) {
        completion(url,error);
    });
}

void rsqSaveReport(NSData *png, RSQOptions *options, void (^completion)(NSURL *, NSString *, BOOL)) {
    BOOL create = [options.directory isEqual:rsqDefault];
    RSQMoment now = rsqMoment(NSDate.date);
    ++rsqPending;
    dispatch_async(rsqOutputQueue(), ^{
        @autoreleasepool {
            NSURL *url = nil;
            struct stat output = {0};
            @try { url = rsqWrite(png,options,create,now,&output); } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                --rsqPending;
                if (url) rsqSaved(url,output,options,nil);
                if (url && options.history && rsqMayRegister(options,rsqSettings,rsqRoot != nil))
                    rustshot_gallery_saved_if_current(url,output.st_dev,output.st_ino);
                NSString *failure = output.st_ino ?
                    rsqText(@"图片已写入，但无法再确认文件位置。请先检查保存目录。未添加到图库。",
                            @"Image written, but its location could not be verified. Check the folder before retrying. No gallery entry was added.") :
                    rsqText(@"快速保存失败，请在“保存与输出”检查目录和文件名，或使用“另存为”。",
                            @"Quick save failed. Check the folder and name in Save & Output, or use Save As.");
                completion(url,url ? nil : failure,url != nil || output.st_ino != 0);
            });
        }
    });
}

#import "macos_editor_preset_store.h"
#import "macos_record_store.h"

int rustshot_quick_save_install(const uint8_t *root, size_t len) {
    if (!NSThread.isMainThread) return 1;
    if (!root || !len || len > 16384) return 2;
    @autoreleasepool {
        @try {
            NSString *path = [[NSString alloc] initWithBytes:root length:len encoding:NSUTF8StringEncoding];
            if (rsqRoot) return [rsqRoot isEqual:path] ? 0 : 3;
            int dir = gLocal(path,YES);
            if (dir < 0) return 2;
            @try {
                NSURL *pictures = [NSFileManager.defaultManager URLsForDirectory:NSPicturesDirectory
                                                                      inDomains:NSUserDomainMask].firstObject;
                rsqDefault = [pictures.path stringByAppendingPathComponent:@"RaiShot"];
                rsqSettings = rsqRead(dir,rsqDefault);
                rsqRoot = [path copy];
                rustshot_editor_presets_install(path,dir);
                rsrInstallRecordingDefaults(path,dir);
                return 0;
            } @finally { close(dir); }
        } @catch (NSException *error) { return 2; }
    }
}

static void rsqRemember(NSString *path, void (^reply)(int)) {
    if (!rsqRoot || rsqPreferencesBusy() || !path.length || (reply && rsqBusy())) {
        if (reply) reply(3);
        return;
    }
    // Folder-only changes must preserve the user's format and privacy choices.
    RSQOptions *base = rsqSettings;
    RSQOptions *draft = rsqWithFolder(base,path);
    rsqCommit(reply ? RSQWorkspaceFolder : RSQFolder,base,draft,nil,(struct stat){0},^(BOOL ok) {
        if (reply) { reply(ok ? 0 : (base != rsqSettings ? 5 : 6)); return; }
        if (ok) return;
        NSAlert *alert = [NSAlert new];
        alert.messageText = rsqText(@"快速保存目录未更改", @"Quick save folder unchanged");
        alert.informativeText = rsqText(@"请在“保存与输出”检查设置和本地目录。已保存的图片不受影响。",
            @"Check Save & Output and choose a writable local folder. Already saved images are unaffected.");
        [alert runModal];
    });
}

static NSOpenPanel *rsqPicker(void) {
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.canChooseDirectories = YES;
    panel.canChooseFiles = NO;
    panel.canCreateDirectories = YES;
    panel.allowsMultipleSelection = NO;
    panel.resolvesAliases = NO;
    panel.message = rsqText(@"选择快速保存图片的本地文件夹", @"Choose a local folder for quick saves");
    return panel;
}

static int rsqChooseFolder(void (^reply)(int)) {
    if (!NSThread.isMainThread) return 1;
    if (!rsqRoot || (reply && (!rsqSettings || !NSApp))) return 2;
    if (rsqBusy()) return 3;
    @autoreleasepool {
        @try {
            NSOpenPanel *panel = rsqPicker();
            if (!panel) return 2;
            RSQOptions *base = rsqSettings;
            rsqChoosing = YES;
            [NSApp activateIgnoringOtherApps:YES];
            [panel beginWithCompletionHandler:^(NSModalResponse result) {
                rsqChoosing = NO;
                if (result != NSModalResponseOK) {
                    if (reply) reply(0);
                } else if (reply && base != rsqSettings) {
                    reply(5);
                } else if (!panel.URL.isFileURL || panel.URL.host.length) {
                    if (reply) reply(6);
                } else {
                    rsqRemember(panel.URL.path,reply);
                }
            }];
            return 0;
        } @catch (NSException *error) { rsqChoosing = NO; return 2; }
    }
}

int rustshot_quick_save_choose(void) { return rsqChooseFolder(nil); }

// SaveProfile in macos_editor.rs. Strings are borrowed only during a
// synchronous sink call. Only the pattern can flow back from the workspace.
typedef struct {
    uint64_t revision;
    uint8_t quality, finish;
    bool jpeg, history;
} RSQValues;
typedef void (*RSQSink)(void *, const uint8_t *, size_t);
typedef void (*RSQReply)(uint64_t, int);

static BOOL rsqSend(NSString *value, void *target, RSQSink sink) {
    NSData *bytes = [value dataUsingEncoding:NSUTF8StringEncoding];
    if (!bytes.length || !target || !sink) return NO;
    sink(target,bytes.bytes,bytes.length);
    return YES;
}

int rustshot_save_profile_get(RSQValues *fields, void *folder, void *recent, void *pattern, RSQSink sink) {
    if (!NSThread.isMainThread) return 1;
    RSQOptions *o = rsqSettings;
    if (!fields || !rsqRoot || !o) return 2;
    @autoreleasepool {
        @try {
            NSString *last = rsqAlternate(o);
            if (!rsqSend(o.directory,folder,sink) || !rsqSend(o.pattern,pattern,sink) ||
                (last && !rsqSend(last,recent,sink))) return 2;
            *fields = (RSQValues){(uint64_t)o.revision,(uint8_t)o.quality,(uint8_t)o.onFinish,o.jpeg,o.history};
            return 0;
        } @catch (NSException *error) { return 2; }
    }
}

static NSString *rsqPattern(const uint8_t *bytes, size_t len) {
    if (!bytes || !len || len > 1024 || memchr(bytes,0,len)) return nil;
    return [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
}

// Match the AppKit form's size example and its maximum-dimension check.
int rustshot_save_profile_name(const uint8_t *bytes, size_t len, bool jpeg, void *ctx, RSQSink sink) {
    @autoreleasepool {
        @try {
            if (!bytes) return rsqSend(rsqDefaultPattern(),ctx,sink) ? 0 : 2;
            NSString *pattern = rsqPattern(bytes,len), *problem = nil;
            RSQMoment now = rsqMoment(NSDate.date);
            NSString *example = rsqName(pattern,1920,1080,now,jpeg,&problem);
            if (!example || !rsqName(pattern,32768,32768,now,jpeg,&problem)) {
                rsqSend(problem,ctx,sink);
                return 4;
            }
            return rsqSend(example,ctx,sink) ? 0 : 2;
        } @catch (NSException *error) { return 4; }
    }
}

int rustshot_save_profile_choose(uint64_t token, RSQReply reply) {
    if (!token || !reply) return 2;
    return rsqChooseFolder(^(int code) { reply(token,code); });
}

int rustshot_save_profile_apply(RSQValues fields, const uint8_t *bytes, size_t len, bool recent,
                                uint64_t token, RSQReply reply) {
    if (!NSThread.isMainThread) return 1;
    RSQOptions *base = rsqSettings;
    if (!rsqRoot || !base || !token || !reply) return 2;
    if (rsqBusy()) return 3;
    if (fields.revision != (uint64_t)base.revision) return 5;
    @autoreleasepool {
        @try {
            RSQOptions *draft = nil;
            if (recent) {
                NSString *path = rsqAlternate(base);
                if (!path) return 5;
                draft = rsqWithFolder(base,path);
            } else {
                if (fields.finish >= rsqFinishKeys().count) return 4;
                draft = rsqMake(base.directory,rsqPattern(bytes,len),fields.jpeg,fields.quality,fields.history);
                draft.onFinish = (RSQFinish)fields.finish;
            }
            if (!draft) return 4;
            rsqCommit(recent ? RSQWorkspaceLastFolder : RSQWorkspaceRules,base,draft,nil,(struct stat){0},
                       ^(BOOL ok) { reply(token,ok ? 0 : (base != rsqSettings ? 5 : 6)); });
            return 0;
        } @catch (NSException *error) { return 2; }
    }
}

// One-off saves use the selected leaf verbatim. Never silently overwrite an
// existing entry, even if Finder or another save races the confirmation.
static BOOL rsqImageExtension(NSString *extension, BOOL jpeg) {
    NSString *ext = extension.lowercaseString;
    return jpeg ? [ext isEqual:@"jpg"] || [ext isEqual:@"jpeg"] : [ext isEqual:@"png"];
}

static NSString *rsqChangeExtension(NSString *name, BOOL jpeg) {
    NSString *stem = name;
    while (rsqImageExtension(stem.pathExtension,YES) || rsqImageExtension(stem.pathExtension,NO))
        stem = stem.stringByDeletingPathExtension;
    if (!stem.length) return @"";
    return [stem stringByAppendingPathExtension:jpeg ? @"jpg" : @"png"];
}

static NSString *rsqAsError(void) {
    return rsqText(@"无法保存，请选择可写的本地文件夹和新文件名。",
                   @"Choose a writable local folder and a new file name.");
}

static NSString *rsqExists(void) {
    return rsqText(@"文件已存在，请改用新文件名。",@"The file already exists. Choose a new name.");
}

static NSString *rsqTarget(NSURL *url, BOOL jpeg, struct stat *parent) {
    if (!url.isFileURL || url.host.length || !gPathOK(url.path)) return rsqAsError();
    NSString *name = url.lastPathComponent;
    NSString *prior = name.stringByDeletingPathExtension.pathExtension;
    if (!rsqImageExtension(name.pathExtension,jpeg) || rsqImageExtension(prior,!jpeg))
        return jpeg ? rsqText(@"请使用 .jpg 或 .jpeg 扩展名。",@"Use a .jpg or .jpeg extension.") :
                      rsqText(@"请使用 .png 扩展名。",@"Use a .png extension.");
    int dir = gLocal(url.URLByDeletingLastPathComponent.path,YES);
    if (dir < 0) return rsqAsError();
    @try {
        struct stat found;
        if (fstat(dir,parent)) return rsqAsError();
        if (!fstatat(dir,name.fileSystemRepresentation,&found,AT_SYMLINK_NOFOLLOW)) return rsqExists();
        return errno == ENOENT ? nil : rsqAsError();
    } @finally { close(dir); }
}

static NSString *rsqWriteAs(NSData *data, NSURL *url, BOOL jpeg, struct stat expected, struct stat *output) {
    if (!data.length) return rsqAsError();
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data,NULL);
    if (!src) return rsqAsError();
    CFStringRef type = CGImageSourceGetType(src);
    BOOL matches = type && CFEqual(type,jpeg ? CFSTR("public.jpeg") : CFSTR("public.png")) &&
        CGImageSourceGetCount(src) == 1 && CGImageSourceGetStatus(src) == kCGImageStatusComplete;
    CFRelease(src);
    if (!matches) return rsqAsError();
    struct stat checked;
    NSString *error = rsqTarget(url,jpeg,&checked);
    if (error) return error;
    if (checked.st_dev != expected.st_dev || checked.st_ino != expected.st_ino) return rsqAsError();
    NSString *folder = url.URLByDeletingLastPathComponent.path;
    int dir = gLocal(folder,YES);
    if (dir < 0) return rsqAsError();
    NSString *temp = nil;
    struct stat staged = {0};
    @try {
        struct stat parent, actual;
        if (fstat(dir,&parent) || parent.st_dev != expected.st_dev || parent.st_ino != expected.st_ino)
            return rsqAsError();
        temp = rsqStage(dir,data,&staged);
        if (!temp || !rsqSame(gLocal(folder,YES),expected) ||
            fstatat(dir,temp.fileSystemRepresentation,&actual,AT_SYMLINK_NOFOLLOW) ||
            actual.st_dev != staged.st_dev || actual.st_ino != staged.st_ino) return rsqAsError();
        if (renameatx_np(dir,temp.fileSystemRepresentation,dir,url.lastPathComponent.fileSystemRepresentation,
                         RENAME_EXCL)) return errno == EEXIST ? rsqExists() : rsqAsError();
        temp = nil;
        if (!rsqMatchSaved(url,data,&actual) || actual.st_dev != staged.st_dev || actual.st_ino != staged.st_ino)
            return rsqText(@"图片已写入，但文件已变化。请检查目标位置，未更新图库或偏好。",
                           @"Image written, but the file changed. Check the destination. Gallery and settings unchanged.");
        *output = actual;
        return nil;
    } @finally {
        struct stat remaining;
        if (temp && !fstatat(dir,temp.fileSystemRepresentation,&remaining,AT_SYMLINK_NOFOLLOW) &&
            remaining.st_dev == staged.st_dev && remaining.st_ino == staged.st_ino)
            unlinkat(dir,temp.fileSystemRepresentation,0);
        close(dir);
    }
}

static RSQOptions *rsqChosenDefaults(RSQOptions *previous, NSString *folder, BOOL useFolder,
                                     BOOL useFormat, BOOL jpeg, NSInteger quality) {
    if (!previous || (!useFolder && !useFormat)) return nil;
    RSQOptions *next = rsqMake(useFolder ? folder : previous.directory,previous.pattern,
        useFormat ? jpeg : previous.jpeg,useFormat && jpeg ? quality : previous.quality,previous.history);
    next.onFinish = previous.onFinish;
    return next;
}

@interface RSQSaveAs : NSObject <NSOpenSavePanelDelegate> {
    struct stat _parent;
}
@property(strong) NSSavePanel *panel;
@property(strong) RSQSource *source;
@property(strong) RSQOptions *profile;
@property(strong) NSData *ready;
@property(strong) NSPopUpButton *format;
@property(strong) NSSlider *quality;
@property(strong) NSTextField *percent, *summary;
@property(strong) NSButton *folderOption, *formatOption;
@property(copy) BOOL (^current)(void);
@property(copy) void (^completion)(NSURL *, NSString *);
@property(strong) NSURL *validated;
@property NSInteger revision, generation, encodedQuality;
@property BOOL history, encoding, accepted, closed;
- (BOOL)jpeg;
- (BOOL)prepared;
- (NSView *)accessory;
- (void)update:(id)sender;
- (BOOL)acceptPreview:(NSData *)bytes quality:(NSInteger)quality ticket:(NSInteger)ticket;
- (void)respond:(NSModalResponse)response;
- (void)present:(NSWindow *)window;
- (void)finish:(NSURL *)url error:(NSString *)failure;
@end

@implementation RSQSaveAs
- (BOOL)jpeg { return _format.indexOfSelectedItem == 1; }
- (NSView *)accessory {
    NSView *view = [[NSView alloc] initWithFrame:NSMakeRect(0,0,455,125)];
    _format = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(0,92,104,28) pullsDown:NO];
    [_format addItemWithTitle:@"PNG"];
    if (_source.opaqueImage) [_format addItemWithTitle:@"JPEG"];
    [_format selectItemAtIndex:0];
    _format.enabled = _source.opaqueImage != nil;
    _format.target = self;
    _format.action = @selector(update:);
    [view addSubview:_format];
    NSTextField *label = [NSTextField labelWithString:rsqText(@"JPEG 质量",@"JPEG quality")];
    label.frame = NSMakeRect(115,94,99,21);
    [view addSubview:label];
    _quality = [NSSlider sliderWithValue:_profile ? _profile.quality : 90
        minValue:1 maxValue:100 target:self action:@selector(update:)];
    _quality.frame = NSMakeRect(214,94,170,22);
    _quality.continuous = YES;
    [view addSubview:_quality];
    _percent = [NSTextField labelWithString:@""];
    _percent.frame = NSMakeRect(397,94,58,21);
    [view addSubview:_percent];
    _summary = [NSTextField labelWithString:@""];
    _summary.frame = NSMakeRect(4,69,446,20);
    [view addSubview:_summary];
    NSTextField *note = [NSTextField labelWithString:_source.opaqueImage ?
        rsqText(@"JPEG 为有损压缩。请使用新文件名，不会覆盖同名文件。",
                @"JPEG uses lossy compression. Choose a new file name.") :
        rsqText(@"图片透明或无法确认完全不透明，仅提供无损 PNG。",
                @"Transparency is present or uncertain. Only lossless PNG is available.")];
    note.frame = NSMakeRect(4,47,449,20);
    note.font = [NSFont systemFontOfSize:12];
    note.textColor = NSColor.secondaryLabelColor;
    [view addSubview:note];
    _folderOption = [NSButton checkboxWithTitle:rsqText(@"设为快速保存目录",@"Use as Quick Save folder")
        target:nil action:nil];
    _formatOption = [NSButton checkboxWithTitle:rsqText(@"将格式和质量用于快速保存",
        @"Use format and quality for Quick Save") target:nil action:nil];
    _folderOption.frame = NSMakeRect(2,25,450,20);
    _formatOption.frame = NSMakeRect(2,2,450,20);
    // Do not remember a one-off folder by default when history is off.
    // Changing format and quality always requires an explicit opt-in.
    BOOL preferences = _profile && _revision == rsqRevision && !rsqPreferencesBusy();
    _folderOption.enabled = _formatOption.enabled = preferences;
    _folderOption.state = preferences && _profile.history ? NSControlStateValueOn : NSControlStateValueOff;
    _formatOption.state = NSControlStateValueOff;
    [view addSubview:_folderOption];
    [view addSubview:_formatOption];
    [self update:nil];
    return view;
}
- (void)sizeLabel:(NSString *)size {
    _summary.stringValue = [NSString stringWithFormat:@"%lu × %lu px    ·    %@    ·    %@",
        (unsigned long)_source.width,(unsigned long)_source.height,self.jpeg ? @"JPEG" : @"PNG",size];
}
- (void)readyData:(NSData *)bytes quality:(NSInteger)q {
    _ready = bytes;
    _encodedQuality = q;
    if (!bytes.length) {
        [self sizeLabel:rsqText(@"编码失败，请切换到 PNG。",@"Encoding failed. Choose PNG.")];
        return;
    }
    [self sizeLabel:[NSByteCountFormatter stringFromByteCount:(int64_t)bytes.length
                                                  countStyle:NSByteCountFormatterCountStyleFile]];
    _summary.toolTip = [NSString stringWithFormat:@"%lu B",(unsigned long)bytes.length];
}
- (BOOL)acceptPreview:(NSData *)bytes quality:(NSInteger)quality ticket:(NSInteger)ticket {
    if (_closed || _accepted || ticket != _generation || !self.jpeg || quality != _quality.integerValue)
        return NO;
    [self readyData:bytes quality:quality];
    return YES;
}
- (void)preview:(NSInteger)ticket {
    if (_closed || _accepted || _encoding || ticket != _generation || !self.jpeg || self.prepared) return;
    _encoding = YES;
    NSInteger quality = _quality.integerValue;
    RSQSource *source = _source;
    __weak RSQSaveAs *weak = self;
    dispatch_async(rsqOutputQueue(), ^{
        @autoreleasepool {
            NSData *bytes = nil;
            @try { bytes = rsqJPEG(source,quality); } @catch (NSException *e) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                RSQSaveAs *owner = weak;
                if (!owner || owner.closed || owner.accepted) return;
                owner.encoding = NO;
                if (![owner acceptPreview:bytes quality:quality ticket:ticket])
                    [owner preview:owner.generation];
            });
        }
    });
}
- (void)update:(id)sender {
    if (_closed || _accepted) return;
    NSInteger ticket = ++_generation;
    _validated = nil;
    _quality.enabled = self.jpeg;
    _percent.textColor = self.jpeg ? NSColor.labelColor : NSColor.disabledControlTextColor;
    _percent.stringValue = [NSString stringWithFormat:@"%ld%%",(long)_quality.integerValue];
    if (sender == _format && _panel) {
        NSString *next = rsqChangeExtension(_panel.nameFieldStringValue,self.jpeg);
        _panel.allowedContentTypes = @[self.jpeg ? UTTypeJPEG : UTTypePNG];
        _panel.nameFieldStringValue = next;
    }
    if (!self.jpeg) { [self readyData:_source.png quality:0]; return; }
    _ready = nil;
    _summary.toolTip = nil;
    [self sizeLabel:rsqText(@"正在计算文件大小…",@"Calculating size…")];
    __weak RSQSaveAs *weak = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,150*NSEC_PER_MSEC),dispatch_get_main_queue(), ^{
        [weak preview:ticket];
    });
}
- (BOOL)prepared {
    return _ready.length && (self.jpeg ? _source.opaqueImage && _encodedQuality == _quality.integerValue :
        !_encodedQuality && _ready == _source.png);
}
- (BOOL)panel:(id)sender validateURL:(NSURL *)url error:(NSError **)error {
    _validated = nil;
    NSString *problem = self.prepared ? rsqTarget(url,self.jpeg,&_parent) :
        rsqText(@"请等待文件大小显示后再保存，或切换到 PNG。",
                @"Wait for the file size to appear or switch to PNG.");
    if (!problem) { _validated = url; return YES; }
    if (error) *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteUnknownError
        userInfo:@{NSLocalizedDescriptionKey:problem}];
    return NO;
}
- (void)finish:(NSURL *)url error:(NSString *)failure {
    if (_closed) return;
    _closed = YES;
    _panel.delegate = nil;
    _panel = nil;
    _source = nil;
    _ready = nil;
    _current = nil;
    void (^completion)(NSURL *, NSString *) = _completion;
    _completion = nil;
    if (rsqActiveSave == self) rsqActiveSave = nil;
    if (completion) completion(url,failure);
}
- (void)published:(NSURL *)url identity:(struct stat)info defaults:(RSQOptions *)draft {
    if (!rsqSame(gLocal(url.path,NO),info)) {
        [self finish:nil error:rsqText(@"文件位置已变化，未更新图库和偏好，请检查保存目录。",
            @"The saved file moved. Check the folder. Gallery and settings unchanged.")];
        return;
    }
    if (_history && rsqMayRegister(_profile,rsqSettings,rsqRoot != nil))
        rustshot_gallery_saved_if_current(url,info.st_dev,info.st_ino);
    if (_revision == rsqRevision) rsqSaved(url,info,_profile,rsqPreferencesBusy() ? nil : draft);
    [self finish:url error:nil];
}
- (void)respond:(NSModalResponse)response {
    if (_closed || _accepted) return;
    if (response != NSModalResponseOK || !_current || !_current()) { [self finish:nil error:nil]; return; }
    NSURL *target = _panel.URL;
    BOOL jpeg = self.jpeg;
    if (!self.prepared || !_validated || ![_validated.path isEqual:target.path]) {
        [self finish:nil error:rsqAsError()];
        return;
    }
    _accepted = YES;
    RSQOptions *draft = rsqChosenDefaults(_profile,target.URLByDeletingLastPathComponent.path,
        _folderOption.state == NSControlStateValueOn,_formatOption.state == NSControlStateValueOn,
        jpeg,_encodedQuality);
    NSData *data = _ready;
    struct stat parent = _parent;
    _source = nil;
    _panel.delegate = nil;
    _panel = nil;
    dispatch_async(rsqOutputQueue(), ^{
        @autoreleasepool {
            struct stat output = {0};
            NSString *problem = nil;
            @try { problem = rsqWriteAs(data,target,jpeg,parent,&output); }
            @catch (NSException *error) { problem = rsqAsError(); }
            dispatch_async(dispatch_get_main_queue(), ^{
                if (problem) [self finish:nil error:problem];
                else [self published:target identity:output defaults:draft];
            });
        }
    });
}
- (void)present:(NSWindow *)window {
    if (!_current() || window.attachedSheet) { [self finish:nil error:nil]; return; }
    _panel = [NSSavePanel savePanel];
    if (!_panel) { [self finish:nil error:rsqAsError()]; return; }
    _panel.allowedContentTypes = @[UTTypePNG];
    _panel.allowsOtherFileTypes = NO;
    _panel.extensionHidden = NO;
    _panel.canSelectHiddenExtension = NO;
    _panel.canCreateDirectories = YES;
    _panel.nameFieldStringValue = @"EaClip.png";
    _panel.accessoryView = [self accessory];
    _panel.delegate = self;
    __weak RSQSaveAs *weak = self;
    void (^done)(NSModalResponse) = ^(NSModalResponse result) {
        RSQSaveAs *owner = weak;
        @try { [owner respond:result]; }
        @catch (NSException *error) { [owner finish:nil error:rsqAsError()]; }
    };
    if (window) [_panel beginSheetModalForWindow:window completionHandler:done];
    else [_panel beginWithCompletionHandler:done];
}
@end

void rsqSaveImageAs(NSData *png, NSWindow *parent, BOOL (^current)(void),
                    void (^completion)(NSURL *, NSString *)) {
    rsqSaveImageAsPolicy(png,parent,YES,current,completion);
}

void rsqSaveImageAsPolicy(NSData *png, NSWindow *parent, BOOL allowHistory, BOOL (^current)(void),
                          void (^completion)(NSURL *, NSString *)) {
    if (rsqActiveSave || rsqChoosing) {
        completion(nil,rsqText(@"请先完成当前的图片另存操作。",@"Finish the current Save As first."));
        return;
    }
    RSQSaveAs *session = [RSQSaveAs new];
    rsqActiveSave = session;
    session.current = current;
    session.completion = completion;
    // Standalone mode: no folder defaults, recent location or gallery writes.
    session.profile = allowHistory ? rsqSettings : nil;
    session.revision = rsqRevision;
    session.history = allowHistory && rsqKeepHistory();
    dispatch_async(rsqOutputQueue(), ^{
        @autoreleasepool {
            RSQSource *source = nil;
            @try { source = rsqSource(png,YES); } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                @try {
                    if (!source) {
                        [session finish:nil error:rsqText(@"无法准备图片，请检查尺寸或缩小选区。",
                            @"Could not prepare the image. Check its dimensions or reduce the selection.")];
                        return;
                    }
                    session.source = source;
                    [session present:parent];
                } @catch (NSException *error) { [session finish:nil error:rsqAsError()]; }
            });
        }
    });
}

// Folder changes take effect immediately. Other controls stay local until Save.
@interface RSQPanel : NSWindowController <NSWindowDelegate, NSTextFieldDelegate>
@property(strong) RSQOptions *baseline;
@property(strong) NSTextField *folder, *pattern, *sample, *qualityLabel, *status;
@property(strong) NSTextField *heading, *folderLabel, *patternLabel, *sampleLabel, *formatLabel;
@property(strong) NSTextField *folderHint, *recentLabel, *recentPath;
@property(strong) NSTextField *jpegLabel, *formatHint, *historyHint;
@property(strong) NSButton *chooseButton, *recentButton, *resetButton, *cancelButton;
@property(copy) NSString *validationMessage;
@property(strong) NSPopUpButton *format, *onFinish;
@property(strong) NSTextField *finishLabel;
@property(strong) NSSlider *quality;
@property(strong) NSButton *history, *save;
@property BOOL committing;
- (instancetype)initWithOptions:(RSQOptions *)o defaultFolder:(NSString *)path;
- (RSQOptions *)draft;
- (void)changed:(id)sender;
- (void)refreshCommitted:(RSQOptions *)latest;
@end

static void rsqRefreshPanel(RSQOptions *latest) {
    if (!rsqPanel.committing) [rsqPanel refreshCommitted:latest];
}

@implementation RSQPanel
- (void)add:(NSView *)v x:(CGFloat)x y:(CGFloat)y width:(CGFloat)w height:(CGFloat)h {
    v.frame = NSMakeRect(x,y,w,h);
    [self.window.contentView addSubview:v];
}
- (NSTextField *)label:(NSString *)title x:(CGFloat)x y:(CGFloat)y width:(CGFloat)w {
    NSTextField *label = [NSTextField labelWithString:title];
    label.lineBreakMode = NSLineBreakByTruncatingTail;
    [self add:label x:x y:y width:w height:20];
    return label;
}
- (NSButton *)button:(NSString *)title action:(SEL)action x:(CGFloat)x y:(CGFloat)y width:(CGFloat)w {
    NSButton *b = [NSButton buttonWithTitle:title target:self action:action];
    [self add:b x:x y:y width:w height:32];
    return b;
}
- (instancetype)initWithOptions:(RSQOptions *)o defaultFolder:(NSString *)path {
    NSPanel *panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,620,476)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable backing:NSBackingStoreBuffered defer:NO];
    if (!(self = [super initWithWindow:panel])) return nil;
    panel.releasedWhenClosed = NO;
    panel.hidesOnDeactivate = NO;
    panel.delegate = self;
    _baseline = o;
    _heading = [self label:@"" x:22 y:434 width:220];
    _heading.font = [NSFont boldSystemFontOfSize:14];
    _folderHint = [self label:@"" x:246 y:434 width:350];
    _folderHint.alignment = NSTextAlignmentRight;
    _folderHint.textColor = NSColor.secondaryLabelColor;
    _folderLabel = [self label:@"" x:22 y:394 width:110];
    _folder = [self label:o.directory ?: path ?: @"" x:138 y:394 width:308];
    _folder.lineBreakMode = NSLineBreakByTruncatingMiddle;
    _folder.selectable = YES;
    _chooseButton = [self button:@"" action:@selector(choose:) x:454 y:388 width:148];
    _recentLabel = [self label:@"" x:22 y:354 width:110];
    _recentPath = [self label:@"" x:138 y:354 width:308];
    _recentPath.lineBreakMode = NSLineBreakByTruncatingMiddle;
    _recentPath.textColor = NSColor.secondaryLabelColor;
    _recentButton = [self button:@"" action:@selector(useRecent:) x:454 y:348 width:148];
    _patternLabel = [self label:@"" x:22 y:308 width:116];
    _pattern = [NSTextField textFieldWithString:o.pattern ?: rsqDefaultPattern()];
    _pattern.usesSingleLineMode = YES;
    _pattern.delegate = self;
    [self add:_pattern x:138 y:308 width:350 height:24];
    _resetButton = [self button:@"" action:@selector(reset:) x:494 y:303 width:108];
    [self label:@"{date}   {date:yyyy-MM-dd}   {time}   {width}   {height}" x:138 y:283 width:455].textColor =
        NSColor.secondaryLabelColor;
    _sampleLabel = [self label:@"" x:22 y:257 width:110];
    _sample = [self label:@"" x:138 y:257 width:460];
    _sample.lineBreakMode = NSLineBreakByTruncatingMiddle;
    _formatLabel = [self label:@"" x:22 y:213 width:110];
    _format = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_format addItemsWithTitles:@[@"PNG",@"JPEG"]];
    [_format selectItemAtIndex:o.jpeg ? 1 : 0];
    _format.target = self;
    _format.action = @selector(changed:);
    [self add:_format x:134 y:209 width:103 height:28];
    _jpegLabel = [self label:@"" x:252 y:213 width:105];
    _quality = [NSSlider sliderWithValue:o ? o.quality : 90 minValue:1 maxValue:100
                                target:self action:@selector(changed:)];
    _quality.continuous = YES;
    [self add:_quality x:358 y:211 width:176 height:24];
    _qualityLabel = [self label:@"" x:546 y:213 width:55];
    _formatHint = [self label:@"" x:22 y:182 width:580];
    _formatHint.textColor = NSColor.secondaryLabelColor;
    _history = [NSButton checkboxWithTitle:@"" target:self action:@selector(changed:)];
    _history.state = o.history ? NSControlStateValueOn : NSControlStateValueOff;
    [self add:_history x:20 y:142 width:570 height:24];
    _historyHint = [NSTextField wrappingLabelWithString:@""];
    _historyHint.font = [NSFont systemFontOfSize:12];
    [self add:_historyHint x:22 y:102 width:576 height:38];
    _historyHint.textColor = NSColor.secondaryLabelColor;
    _status = [NSTextField wrappingLabelWithString:@""];
    _status.textColor = NSColor.systemRedColor;
    [self add:_status x:22 y:52 width:576 height:44];
    _finishLabel = [self label:@"" x:22 y:19 width:116];
    _onFinish = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    _onFinish.target = self;
    _onFinish.action = @selector(changed:);
    [self add:_onFinish x:134 y:15 width:246 height:30];
    _cancelButton = [self button:@"" action:@selector(cancel:) x:408 y:14 width:94];
    _cancelButton.keyEquivalent = @"\033";
    _save = [self button:@"" action:@selector(commit:) x:505 y:14 width:97];
    _save.keyEquivalent = @"\r";
    panel.initialFirstResponder = _pattern;
    [self languageChanged:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(languageChanged:)
        name:RSUILanguageDidChange object:nil];
    [self changed:nil];
    if (!o) _status.stringValue = rsqText(@"无法载入原设置。请核对并保存，重新启用完成动作、快速保存和自动登记。",
        @"Could not load settings. Review and save to re-enable finish actions, Quick Save and automatic history.");
    return self;
}
- (void)updateRecent {
    BOOL history = _history.state == NSControlStateValueOn;
    NSString *path = history ? rsqAlternate(_baseline) : nil;
    _recentPath.stringValue = path ?: (history ? rsqText(@"暂无其他位置",@"No other folder") :
                                                  rsqText(@"未启用历史记录",@"History off"));
    _recentPath.toolTip = _recentButton.toolTip = path;
    _recentButton.hidden = !path;
    _recentButton.enabled = path && !_committing;
}
- (void)languageChanged:(NSNotification *)note {
    // Even an unchanged default pattern is a file name, not a translated label.
    // Never end the field editor, reset a draft, touch the profile or re-enable a commit.
    self.window.title = rsqText(@"保存与输出",@"Save & Output");
    _heading.stringValue = rsqText(@"快速保存  ⌃⌘S",@"Quick Save  ⌃⌘S");
    _folderLabel.stringValue = rsqText(@"本地目录",@"Local folder");
    _folderHint.stringValue = _baseline ? rsqText(@"更改目录立即生效，取消不会撤销。",@"Folder changes apply immediately, even on Cancel.") :
                                         rsqText(@"修复配置后请点保存。",@"Save to repair the settings.");
    _chooseButton.title = rsqText(@"选择…",@"Choose…");
    _recentLabel.stringValue = rsqText(@"上次保存",@"Last saved in");
    _recentButton.title = rsqText(@"使用上次位置",@"Use last folder");
    [self updateRecent];
    _patternLabel.stringValue = rsqText(@"文件名模板",@"Name template");
    _resetButton.title = rsqText(@"恢复默认",@"Reset name");
    _resetButton.toolTip = rsqText(@"只恢复默认文件名模板",@"Restore only the default file name template");
    _sampleLabel.stringValue = rsqText(@"示例",@"Example");
    _formatLabel.stringValue = rsqText(@"快存格式",@"Save format");
    _jpegLabel.stringValue = rsqText(@"JPEG 质量",@"JPEG quality");
    _formatHint.stringValue = rsqText(@"含透明像素时自动保留 PNG。同名文件追加编号，不覆盖原文件。",
        @"Transparent images stay PNG. A number is added if the name is taken.");
    _history.title = rsqText(@"保留截图历史",@"Keep screenshot history");
    _historyHint.stringValue = rsqText(@"保存截图和贴图时加入图库，并记住上次保存目录。关闭并保存后会清除上次位置，已有图库记录和录屏不变。",
        @"Add saved images to the gallery and remember the last folder. Turn off and save to clear the last folder. Existing entries and recordings stay.");
    _finishLabel.stringValue = rsqText(@"完成动作  ↩ / ✓",@"On finish  ↩ / ✓");
    _finishLabel.toolTip = _onFinish.toolTip = rsqText(
        @"下次截图时，按回车、双击选区或点 ✓ 执行。⌘C 始终只复制。",
        @"For the next screenshot, press Return, double-click the selection or click ✓. ⌘C always copies only.");
    _onFinish.accessibilityLabel = _finishLabel.stringValue;
    NSInteger selected = _onFinish.numberOfItems ? _onFinish.indexOfSelectedItem : _baseline.onFinish;
    [_onFinish removeAllItems];
    [_onFinish addItemsWithTitles:@[rsqText(@"复制",@"Copy"),rsqText(@"复制并快速保存",@"Copy and Quick Save"),
        rsqText(@"快速保存",@"Quick Save"),rsqText(@"贴图",@"Pin"),rsqText(@"复制并贴图",@"Copy and Pin")]];
    [_onFinish selectItemAtIndex:selected];
    _cancelButton.title = rsqText(@"取消",@"Cancel");
    _save.title = rsqText(@"保存",@"Save");
    if (!_committing && _validationMessage.length && [_status.stringValue isEqual:_validationMessage])
        [self changed:nil];
}
- (NSString *)input { return _pattern.currentEditor.string ?: _pattern.stringValue; }
- (RSQOptions *)draft {
    NSInteger index = _onFinish.indexOfSelectedItem;
    if ((NSUInteger)index >= rsqFinishKeys().count) return nil;
    RSQOptions *draft = rsqMake(_folder.stringValue,self.input,_format.indexOfSelectedItem == 1,
                                _quality.integerValue,_history.state == NSControlStateValueOn);
    draft.onFinish = (RSQFinish)index;
    return draft;
}
- (void)changed:(id)sender {
    BOOL jpeg = _format.indexOfSelectedItem == 1;
    _quality.enabled = jpeg && !_committing;
    [self updateRecent];
    _qualityLabel.stringValue = [NSString stringWithFormat:@"%ld%%",(long)_quality.integerValue];
    _qualityLabel.textColor = jpeg ? NSColor.labelColor : NSColor.disabledControlTextColor;
    _folder.toolTip = _folder.stringValue;
    NSString *problem = nil;
    NSString *pattern = self.input;
    RSQMoment now = rsqMoment(NSDate.date);
    NSString *example = rsqName(pattern,1920,1080,now,jpeg,&problem);
    BOOL valid = example && rsqName(pattern,32768,32768,now,jpeg,&problem);
    _sample.stringValue = example ?: @"—";
    _sample.toolTip = example;
    if (valid && !gPathOK(_folder.stringValue)) {
        valid = NO;
        problem = rsqText(@"请选择本地文件夹，避开云盘和别名。",@"Choose a local folder outside cloud storage.");
    }
    self.validationMessage = valid ? @"" : problem;
    _status.textColor = NSColor.systemRedColor;
    _status.stringValue = self.validationMessage;
    _save.enabled = valid && !_committing;
}
- (void)controlTextDidChange:(NSNotification *)notification { [self changed:nil]; }
- (void)refreshCommitted:(RSQOptions *)latest {
    if (!latest || _committing) return;
    RSQOptions *before = _baseline;
    // A partially typed (even invalid) template belongs to the field editor.
    // Leave it untouched during a directory-only update or IME composition.
    if (before && ![latest.pattern isEqual:before.pattern] &&
        !_pattern.currentEditor && [self.input isEqual:before.pattern])
        _pattern.stringValue = latest.pattern;
    if (before && (_format.indexOfSelectedItem == 1) == before.jpeg)
        [_format selectItemAtIndex:latest.jpeg ? 1 : 0];
    if (before && _quality.integerValue == before.quality) _quality.integerValue = latest.quality;
    if (before && _onFinish.indexOfSelectedItem == before.onFinish)
        [_onFinish selectItemAtIndex:latest.onFinish];
    if (before && (_history.state == NSControlStateValueOn) == before.history)
        _history.state = latest.history ? NSControlStateValueOn : NSControlStateValueOff;
    _baseline = latest;
    _folder.stringValue = latest.directory;
    [self changed:nil];
}
- (void)reset:(id)sender {
    if (_committing) return;
    [self.window makeFirstResponder:nil];
    _pattern.stringValue = rsqDefaultPattern();
    [self changed:nil];
}
- (void)applyFolder:(NSString *)path recent:(BOOL)recent {
    if (_committing) return;
    if (!gPathOK(path)) {
        _status.textColor = NSColor.systemRedColor;
        _status.stringValue = rsqText(@"请选择本地文件夹，避开云盘和别名。",
            @"Choose a local folder outside cloud storage.");
        return;
    }
    if (!_baseline) {
        // Repair mode requires explicit confirmation of all rules.
        if (!recent) { _folder.stringValue = path; [self changed:nil]; }
        return;
    }
    _committing = YES;
    _chooseButton.enabled = _recentButton.enabled = _save.enabled = _cancelButton.enabled = NO;
    _status.textColor = NSColor.secondaryLabelColor;
    _status.stringValue = rsqText(@"正在更改快速保存目录…",@"Updating Quick Save folder…");
    RSQOptions *directoryOnly = rsqWithFolder(_baseline,path);
    rsqCommit(recent ? RSQLastFolder : RSQFolder,_baseline,directoryOnly,nil,(struct stat){0},^(BOOL ok) {
        self.committing = NO;
        self.chooseButton.enabled = self.cancelButton.enabled = YES;
        [self refreshCommitted:rsqSettings ?: self.baseline];
        if (!ok) {
            self.status.textColor = NSColor.systemRedColor;
            self.status.stringValue = rsqText(@"快速保存目录未更改。请确认位置仍可用，并检查本地目录的写入权限。",
                @"Quick Save folder unchanged. Check that the folder still exists and is writable.");
        } else if (!self.validationMessage.length) {
            self.status.textColor = NSColor.secondaryLabelColor;
            self.status.stringValue = rsqText(@"快速保存目录已更新，其他设置尚未保存。",
                @"Quick Save folder updated. Other edits still need to be saved.");
        }
    });
}
- (void)useRecent:(id)sender {
    if (_committing || self.window.attachedSheet || !_recentButton.enabled || _recentButton.hidden) return;
    NSString *path = rsqAlternate(_baseline);
    if (path && [path isEqual:_recentPath.stringValue]) [self applyFolder:path recent:YES];
}
- (void)choose:(id)sender {
    if (_committing || self.window.attachedSheet) return;
    NSOpenPanel *picker = rsqPicker();
    [picker beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result) {
        if (rsqPanel != self || result != NSModalResponseOK || !picker.URL.isFileURL || picker.URL.host.length) return;
        [self applyFolder:picker.URL.path recent:NO];
    }];
}
- (void)commit:(id)sender {
    if (_committing || self.window.attachedSheet || ![self.window makeFirstResponder:nil]) return;
    [self changed:nil];
    if (!_save.enabled) return;
    RSQOptions *draft = [self draft];
    if (!draft) {
        _status.stringValue = rsqText(@"请缩短或修改文件名模板。",@"Shorten or revise the file name template.");
        return;
    }
    _committing = YES;
    for (NSControl *c in self.window.contentView.subviews)
        if ([c isKindOfClass:NSControl.class]) c.enabled = NO;
    _status.stringValue = @"";
    rsqCommit(RSQRules,_baseline,draft,nil,(struct stat){0},^(BOOL ok) {
        self.committing = NO;
        if (ok) { [self close]; return; }
        for (NSControl *c in self.window.contentView.subviews)
            if ([c isKindOfClass:NSControl.class]) c.enabled = YES;
        [self changed:nil];
        self.status.stringValue = rsqText(@"未更改设置。请检查本地文件夹和配置目录的写入权限。",
            @"Settings unchanged. Check write access to the local folder and the profile.");
    });
}
- (void)cancel:(id)sender { if (!_committing && !self.window.attachedSheet) [self close]; }
- (BOOL)windowShouldClose:(NSWindow *)sender { return !_committing && !sender.attachedSheet; }
- (void)windowWillClose:(NSNotification *)notification {
    if (rsqPanel == self) rsqPanel = nil;
}
@end

int rustshot_save_settings(void) {
    if (!NSThread.isMainThread) return 1;
    if (!rsqRoot || !NSApp) return 2;
    if (rsqChoosing || rsqUpdating || rsqActiveSave) return 3;
    @autoreleasepool {
        @try {
            if (!rsqPanel) {
                rsqPanel = [[RSQPanel alloc] initWithOptions:rsqSettings defaultFolder:rsqDefault];
                if (!rsqPanel) return 2;
                [rsqPanel.window center];
            }
            [NSApp activateIgnoringOtherApps:YES];
            [rsqPanel showWindow:nil];
            [rsqPanel.window makeKeyAndOrderFront:nil];
            return 0;
        } @catch (NSException *error) { rsqPanel = nil; return 2; }
    }
}

#ifdef RUSTSHOT_SMOKE
#import "../../../scripts/macos_demo/save.h"

int rustshot_quick_save_language_smoke(RSUITestSwitch choose) {
    @autoreleasepool {
        RSQOptions *current = rsqSettings;
        NSInteger revision = rsqRevision;
        RSQPanel *panel = nil;
        @try {
            RSQOptions *start = rsqDefaults(@"/synthetic");
            start.recent = @"/synthetic-last";
            panel = [[RSQPanel alloc] initWithOptions:start defaultFolder:@"/other"];
            panel.pattern.stringValue = @"草稿_Draft_{width}";
            [panel.format selectItemAtIndex:1];
            [panel.onFinish selectItemAtIndex:RSQFinishCopyPin];
            panel.quality.integerValue = 71;
            panel.history.state = NSControlStateValueOff;
            [panel changed:nil];
            for (int i = 0; i < 3; ++i) {
                BOOL zh = choose(i != 1);
                if (panel.window.visible || ![panel.window.title isEqual:(zh ? @"保存与输出" : @"Save & Output")] ||
                    ![panel.save.title isEqual:(zh ? @"保存" : @"Save")] ||
                    ![panel.recentButton.title isEqual:(zh ? @"使用上次位置" : @"Use last folder")] ||
                    !panel.recentButton.hidden || panel.recentPath.toolTip || panel.recentButton.toolTip ||
                    ![panel.history.title isEqual:(zh ? @"保留截图历史" : @"Keep screenshot history")]) return 1;
                RSQOptions *draft = panel.draft;
                if (!draft.jpeg || draft.quality != 71 || draft.history || !panel.save.enabled ||
                    draft.onFinish != RSQFinishCopyPin ||
                    ![panel.onFinish.titleOfSelectedItem isEqual:(zh ? @"复制并贴图" : @"Copy and Pin")] ||
                    ![draft.directory isEqual:@"/synthetic"] || ![draft.pattern isEqual:@"草稿_Draft_{width}"] ||
                    ![panel.sample.stringValue isEqual:@"草稿_Draft_1920.jpg"]) return 2;
            }
            panel.history.state = NSControlStateValueOn;
            [panel changed:nil];
            if (panel.recentButton.hidden || !panel.recentButton.enabled ||
                ![panel.recentPath.stringValue isEqual:start.recent] ||
                ![panel.recentButton.toolTip isEqual:start.recent]) return 5;
            [panel refreshCommitted:rsqWithFolder(start,start.recent)];
            if (!panel.recentButton.hidden || panel.recentButton.toolTip ||
                ![panel.folder.stringValue isEqual:start.recent] ||
                ![panel.draft.pattern isEqual:@"草稿_Draft_{width}"] ||
                !panel.draft.jpeg || panel.draft.quality != 71 || !panel.draft.history ||
                panel.draft.onFinish != RSQFinishCopyPin) return 6;
            [panel cancel:nil];
            return current == rsqSettings && revision == rsqRevision ? 0 : 3;
        } @catch (NSException *error) { return 4; }
        @finally { [panel close]; }
    }
}

RSQOptions *rsqCopySaveFixture(NSString *folder) {
    return rsqMake(folder,@"Pair_{width}x{height}",NO,90,NO);
}

// Exercise the real view controls and Cancel without ordering a window front,
// installing a profile or touching a user's saved settings.
BOOL rsqSettingsSmoke(void) {
    RSQOptions *current = rsqSettings;
    NSInteger revision = rsqRevision;
    RSQOptions *start = rsqMake(@"/synthetic",@"Test_{width}x{height}",NO,68,NO);
    start.onFinish = RSQFinishPin;
    RSQPanel *panel = [[RSQPanel alloc] initWithOptions:start defaultFolder:@"/other"];
    @try {
        if (![panel.sample.stringValue isEqual:@"Test_1920x1080.png"] ||
            panel.onFinish.numberOfItems != 5 || panel.onFinish.indexOfSelectedItem != RSQFinishPin ||
            NSIntersectsRect(panel.onFinish.frame,panel.cancelButton.frame) ||
            !NSContainsRect(panel.window.contentView.bounds,panel.onFinish.frame) ||
            panel.quality.enabled || !panel.save.enabled || panel.history.state != NSControlStateValueOff)
            return NO;
        [panel.onFinish selectItemAtIndex:RSQFinishCopySave];
        [panel changed:panel.onFinish];
        [panel.format selectItemAtIndex:1];
        panel.quality.integerValue = 74;
        [panel changed:panel.format];
        if (!panel.quality.enabled || ![panel.sample.stringValue isEqual:@"Test_1920x1080.jpg"] ||
            ![panel.qualityLabel.stringValue isEqual:@"74%"]) return NO;
        panel.pattern.stringValue = @"../{time}";
        [panel controlTextDidChange:nil];
        if (panel.save.enabled || !panel.status.stringValue.length || panel.draft) return NO;
        [panel reset:nil];
        RSQOptions *reset = panel.draft;
        if (!panel.save.enabled || !reset.jpeg || reset.quality != 74 || reset.history ||
            reset.onFinish != RSQFinishCopySave ||
            ![reset.directory isEqual:start.directory] || ![reset.pattern isEqual:rsqDefaultPattern()]) return NO;
        panel.history.state = NSControlStateValueOn;
        panel.pattern.stringValue = @"../unfinished";
        [panel refreshCommitted:rsqWithFolder(start,@"/other")];
        if (panel.save.enabled || panel.draft || ![panel.input isEqual:@"../unfinished"] ||
            ![panel.folder.stringValue isEqual:@"/other"] || !panel.quality.enabled ||
            panel.quality.integerValue != 74 || panel.history.state != NSControlStateValueOn) return NO;
        panel.pattern.stringValue = @"Draft_{width}";
        [panel changed:nil];
        if (![panel.draft.directory isEqual:@"/other"] || ![panel.draft.pattern isEqual:@"Draft_{width}"] ||
            !panel.draft.history || !panel.draft.jpeg || panel.draft.quality != 74 ||
            panel.draft.onFinish != RSQFinishCopySave) return NO;
        [panel cancel:nil];
        if (rsqSettings != current || revision != rsqRevision || start.history || start.jpeg ||
            start.onFinish != RSQFinishPin ||
            start.quality != 68 || ![start.pattern isEqual:@"Test_{width}x{height}"]) return NO;
        puts("Quick Save folder changes preserved unsaved drafts and recent-folder privacy");
        return YES;
    } @finally { [panel close]; }
}

// Run the Rust workspace API against a disposable profile only. Keep the
// normal serial queue and main-thread completions in the test path.
bool rustshot_save_profile_wait(void) {
    if (!NSThread.isMainThread) return false;
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:10];
    while (rsqBusy() && deadline.timeIntervalSinceNow > 0)
        CFRunLoopRunInMode(kCFRunLoopDefaultMode,0.01,true);
    return !rsqBusy();
}

int rustshot_save_profile_smoke(int (*exercise)(int)) {
    if (!NSThread.isMainThread || !exercise || rsqRoot || rsqDefault || rsqSettings || rsqBusy()) return 1610;
    @autoreleasepool {
        char path[] = "/private/tmp/eaclip-workspace-save-XXXXXX";
        if (!mkdtemp(path)) return 1611;
        NSString *root = [NSString stringWithUTF8String:path];
        NSString *last = [root stringByAppendingPathComponent:@"last"];
        NSInteger revision = rsqRevision;
        int dir = gLocal(root,YES);
        @try {
            if (dir < 0 || mkdirat(dir,"last",0700)) return 1612;
            RSQOptions *start = rsqDefaults(root);
            start.recent = last;
            if (!rsqStore(root,start,NO)) return 1613;
            rsqSettings = rsqRead(dir,root);
            rsqSettings.revision = revision;
            rsqRoot = rsqDefault = root;
            int code = exercise(0);
            if (code) return code;
            RSQOptions *stored = rsqRead(dir,root);
            if (rsqBusy() || !stored || !rsqSameRules(stored,rsqSettings) ||
                ![stored.directory isEqual:last] || stored.recent || stored.history ||
                !stored.jpeg || stored.quality != 73 || stored.onFinish != RSQFinishCopyPin ||
                ![stored.pattern isEqual:@"工作台_{width}x{height}"] ||
                rsqSettings.historyEpoch != 1 || rsqRevision != revision + 3) return 1614;
            // A same-content replacement between opening and applying the
            // workspace invalidates its baseline, even with an unchanged path.
            if (!rsqStore(root,stored,NO) ||
                rsqUpdate(root,root,RSQWorkspaceRules,rsqSettings,start,nil,(struct stat){0}) ||
                !rsqSameRules(rsqRead(dir,root),stored)) return 1615;
            if ((code = exercise(1))) return code;
            stored = rsqRead(dir,root);
            if (!stored || stored.quality != 72 || stored.profileInode != rsqSettings.profileInode ||
                !rsqSameRules(stored,rsqSettings) || rsqSettings.historyEpoch != 1) return 1617;
            // A replacement that changed output policy must not become live.
            RSQOptions *before = rsqSettings;
            if (!rsqStore(root,start,NO)) return 1618;
            if ((code = exercise(2))) return code;
            if (rsqSettings != before || !rsqSameRules(rsqRead(dir,root),start)) return 1619;
            // A matching profile with a second hard link is not a valid baseline.
            if (!rsqStore(root,stored,NO) ||
                linkat(dir,rsqConfig.fileSystemRepresentation,dir,"other",0)) return 1638;
            if ((code = exercise(2))) return code;
            if (rsqSettings != before || unlinkat(dir,"other",0) ||
                !rsqSameRules(rsqRead(dir,root),stored)) return 1639;
#ifdef UF_HIDDEN
            struct stat hidden;
            if (fstatat(dir,rsqConfig.fileSystemRepresentation,&hidden,AT_SYMLINK_NOFOLLOW)) return 1640;
            hidden.st_flags |= UF_HIDDEN;
            if (rsqConfigFile(&hidden)) return 1641;
#endif
            NSString *broken = rsqStage(dir,[@"{}" dataUsingEncoding:NSUTF8StringEncoding],NULL);
            if (!broken) return 1642;
            if (renameat(dir,broken.fileSystemRepresentation,dir,rsqConfig.fileSystemRepresentation)) {
                unlinkat(dir,broken.fileSystemRepresentation,0);
                return 1643;
            }
            if ((code = exercise(2))) return code;
            if (rsqSettings != before || rsqRead(dir,nil)) return 1644;
            puts("Workspace profile reload rejected changed or linked files and recovered equivalent replacements.");
            puts("Workspace Save & Output checked atomic edits, recent folders, privacy and stale drafts");
            return 0;
        } @catch (NSException *error) { return 1616; }
        @finally {
            if (rsqBusy()) rustshot_save_profile_wait();
            rsqSettings = nil;
            rsqRoot = rsqDefault = nil;
            rsqRevision = revision;
            if (dir >= 0) {
                unlinkat(dir,"other",0);
                unlinkat(dir,rsqConfig.fileSystemRepresentation,0);
                unlinkat(dir,"last",AT_REMOVEDIR);
                close(dir);
            }
            rmdir(path);
        }
    }
}
#endif

static NSData *rsqFixture(BOOL transparent) {
    CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = CGBitmapContextCreate(NULL,3,2,8,12,rgb,kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(rgb);
    if (!ctx) return nil;
    CGContextSetRGBFillColor(ctx,.2,.4,.6,1);
    CGContextFillRect(ctx,CGRectMake(0,0,3,2));
    CGContextSetRGBFillColor(ctx,1,0,.2,1);
    CGContextFillRect(ctx,CGRectMake(0,0,1,1));
    if (transparent) {
        CGContextSetBlendMode(ctx,kCGBlendModeCopy);
        CGContextSetRGBFillColor(ctx,.5,0,.25,.5);
        CGContextFillRect(ctx,CGRectMake(2,1,1,1));
    }
    CGImageRef image = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!image) return nil;
    NSMutableData *png = [NSMutableData data];
    CGImageDestinationRef dest = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)png,
        CFSTR("public.png"),1,NULL);
    if (dest) CGImageDestinationAddImage(dest,image,NULL);
    BOOL ok = dest && CGImageDestinationFinalize(dest);
    if (dest) CFRelease(dest);
    CGImageRelease(image);
    return ok ? png : nil;
}

// Insert a real PNG eXIf chunk after IHDR, without relying on whether the
// platform's PNG encoder writes EXIF. The little-endian TIFF contains only
// tag 0x0112. The two CRCs include the chunk type and the 26-byte payload.
static NSData *rsqTaggedFixture(BOOL transparent, BOOL mirror) {
    NSData *original = rsqFixture(transparent);
    if (original.length < 33) return nil;
    const uint8_t header[] = {
        0,0,0,26,'e','X','I','f','I','I',42,0,8,0,0,0,1,0,0x12,1,3,0,1,0,0,0,
        (uint8_t)(mirror ? 2 : 6),0,0,0,0,0,0,0
    };
    uint32_t crc = CFSwapInt32HostToBig(mirror ? 0x33021fd3u : 0xb7481129u);
    NSMutableData *chunk = [NSMutableData dataWithBytes:header length:sizeof header];
    [chunk appendBytes:&crc length:sizeof crc];
    NSMutableData *png = [original mutableCopy];
    [png replaceBytesInRange:NSMakeRange(33,0) withBytes:chunk.bytes length:chunk.length];
    return png;
}

static BOOL rsqOrientationSmoke(void) {
    // An eXIf block without an orientation is not evidence of rotation.
    const uint8_t units[] = { 'I','I',42,0,8,0,0,0,1,0,0x28,1,3,0,1,0,0,0,2,0,0,0,0,0,0,0 };
    const uint8_t rotated[] = { 'M','M',0,42,0,0,0,8,0,1,1,0x12,0,3,0,0,0,1,0,6,0,0,0,0,0,0 };
    if (!rsqExifIsUpright(units,sizeof units) || rsqExifIsUpright(units,15) ||
        rsqExifIsUpright(rotated,sizeof rotated)) return NO;
    for (NSUInteger i = 0; i < 2; ++i) {
        BOOL mirror = i == 1;
        NSData *png = rsqTaggedFixture(NO,mirror);
        RSQSource *source = rsqSource(png,YES);
        NSData *alpha = rsqTaggedFixture(YES,mirror);
        RSQSource *transparent = rsqSource(alpha,YES);
        if (!source || source.png != png || !transparent || transparent.png != alpha ||
            transparent.opaqueImage || rsqJPEG(transparent,90)) return NO;
        CGImageSourceRef input = CGImageSourceCreateWithData((__bridge CFDataRef)png,NULL);
        if (!input) return NO;
        NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(input,0,NULL));
        CFRelease(input);
        NSNumber *tag = props[(__bridge NSString *)kCGImagePropertyOrientation];
        if (!tag) {
            // A decoder without PNG EXIF support must never flatten this PNG.
            if (source.opaqueImage || rsqJPEG(source,90)) return NO;
            continue;
        }
        if (tag.integerValue != (mirror ? 2 : 6) || !source.opaqueImage ||
            source.width != (mirror ? 3 : 2) || source.height != (mirror ? 2 : 3)) return NO;
        if (mirror) {
            // The original has a red pixel on the left. Mirroring must move
            // that pixel to the right even though the dimensions stay equal.
            uint8_t pixels[24] = {0};
            CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
            CGContextRef ctx = CGBitmapContextCreate(pixels,3,2,8,12,rgb,
                kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
            CGColorSpaceRelease(rgb);
            if (!ctx) return NO;
            CGContextDrawImage(ctx,CGRectMake(0,0,3,2),(__bridge CGImageRef)source.opaqueImage);
            CGContextRelease(ctx);
            if (MAX(pixels[8],pixels[20]) < 180 || MAX(pixels[0],pixels[12]) >= 180) return NO;
        }
        NSData *jpeg = rsqJPEG(source,90);
        if (!jpeg.length) return NO;
        CGImageSourceRef output = CGImageSourceCreateWithData((__bridge CFDataRef)jpeg,NULL);
        if (!output) return NO;
        NSDictionary *info = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(output,0,NULL));
        CFRelease(output);
        if ([info[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntegerValue] != source.width ||
            [info[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntegerValue] != source.height ||
            [info[(__bridge NSString *)kCGImagePropertyOrientation] integerValue] > 1) return NO;
    }
    return YES;
}

// No installation, home directory, window, live gallery, screen or clipboard.
bool rustshot_quick_save_test(void) {
    @autoreleasepool {
        char path[] = "/private/tmp/eaclip-quick-XXXXXX";
        if (!mkdtemp(path)) return false;
        NSString *root = [NSString stringWithUTF8String:path];
        NSString *folder = [root stringByAppendingPathComponent:@"pictures"];
        NSString *alias = [root stringByAppendingPathComponent:@"alias"];
        int dir = gLocal(root,YES), pictures = -1;
        NSData *png = rsqFixture(NO);
        RSQMoment now = rsqMoment([NSDate dateWithTimeIntervalSince1970:123456789]);
        RSQOptions *o = rsqDefaults(folder), *linked = rsqWithFolder(o,alias);
        NSString *first = rsqName(o.pattern,3,2,now,NO,NULL);
        NSString *stem = first.stringByDeletingPathExtension;
        NSString *link = [stem stringByAppendingString:@" (1).png"];
        NSString *last = [stem stringByAppendingString:@" (2).png"];
        @try {
            if (dir < 0 || ![stem hasSuffix:@"_3x2"] || ![rsqRead(dir,folder).directory isEqual:folder]) return false;
            if (rsqWrite(png,o,NO,now,NULL) || rsqWrite(NSData.data,o,YES,now,NULL)) return false;
            NSURL *a = rsqWrite(png,o,YES,now,NULL);
            if (![a.lastPathComponent isEqual:first]) return false;
            pictures = gLocal(folder,YES);
            if (pictures < 0 || symlinkat("pictures",dir,"alias") ||
                symlinkat("absent.png",pictures,link.fileSystemRepresentation)) return false;
            if (!rsqStore(root,o,NO) || rsqStore(root,linked,NO) || rsqWrite(png,linked,NO,now,NULL) ||
                ![rsqRead(dir,nil).directory isEqual:folder]) return false;
            struct stat before, after, symbolic;
            if (fstatat(pictures,first.fileSystemRepresentation,&before,AT_SYMLINK_NOFOLLOW)) return false;
            NSURL *b = rsqWrite(png,o,NO,now,NULL);
            if (![b.lastPathComponent isEqual:last] ||
                fstatat(pictures,first.fileSystemRepresentation,&after,AT_SYMLINK_NOFOLLOW) ||
                before.st_ino != after.st_ino ||
                fstatat(pictures,link.fileSystemRepresentation,&symbolic,AT_SYMLINK_NOFOLLOW) ||
                !S_ISLNK(symbolic.st_mode) || ![[NSData dataWithContentsOfURL:b] isEqualToData:png]) return false;
            if (unlinkat(dir,rsqConfig.fileSystemRepresentation,0) ||
                symlinkat("pictures",dir,rsqConfig.fileSystemRepresentation)) return false;
            return !rsqRead(dir,folder) && !rsqStore(root,o,NO) &&
                [NSFileManager.defaultManager contentsOfDirectoryAtPath:folder error:NULL].count == 3;
        } @catch (NSException *error) { return false; }
        @finally {
            if (pictures >= 0) {
                unlinkat(pictures,first.fileSystemRepresentation,0);
                unlinkat(pictures,link.fileSystemRepresentation,0);
                unlinkat(pictures,last.fileSystemRepresentation,0);
                close(pictures);
            }
            if (dir >= 0) {
                unlinkat(dir,rsqConfig.fileSystemRepresentation,0);
                unlinkat(dir,"alias",0);
                unlinkat(dir,"pictures",AT_REMOVEDIR);
                close(dir);
            }
            rmdir(path);
        }
    }
}

static BOOL rsqCheckFile(NSURL *url, CFStringRef type, BOOL opaque) {
    NSData *bytes = [NSData dataWithContentsOfURL:url];
    if (!bytes.length) return NO;
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)bytes,NULL);
    if (!src) return NO;
    @try {
        if (!CGImageSourceGetType(src) || !CFEqual(CGImageSourceGetType(src),type) ||
            CGImageSourceGetCount(src) != 1 || CGImageSourceGetStatus(src) != kCGImageStatusComplete) return NO;
        CGImageRef image = CGImageSourceCreateImageAtIndex(src,0,NULL);
        if (!image) return NO;
        BOOL ok = CGImageGetWidth(image) == 3 && CGImageGetHeight(image) == 2 && rsqOpaque(image) == opaque;
        CGImageRelease(image);
        return ok;
    } @finally { CFRelease(src); }
}

#ifdef RUSTSHOT_SMOKE
// Drive the actual accessory without creating an NSSavePanel, consulting
// Finder, opening a window or writing a real user's settings.
BOOL rsqSaveAsSmoke(void) {
    if (!rsqOrientationSmoke()) return NO;
    NSInteger revision = rsqRevision;
    RSQOptions *profile = rsqMake(@"/synthetic",@"Test_{width}",YES,78,YES);
    RSQSaveAs *form = [RSQSaveAs new];
    form.profile = profile;
    form.revision = revision;
    form.source = rsqSource(rsqFixture(NO),YES);
    __block NSInteger cancelled = 0;
    form.completion = ^(NSURL *url, NSString *error) { cancelled += !url && !error ? 1 : 10; };
    if (![form accessory] || !form.prepared || form.jpeg || form.quality.enabled ||
        form.quality.integerValue != 78 || form.folderOption.state != NSControlStateValueOn ||
        form.formatOption.state != NSControlStateValueOff || form.format.numberOfItems != 2 ||
        ![form.summary.stringValue containsString:@"3 × 2 px"] ||
        ![form.summary.stringValue containsString:@"PNG"]) return NO;
    [form.format selectItemAtIndex:1];
    [form update:form.format];
    NSInteger old = form.generation;
    NSError *pending = nil;
    if (!form.jpeg || !form.quality.enabled || form.prepared || form.ready ||
        [form panel:form validateURL:[NSURL fileURLWithPath:@"/synthetic/unused.jpg" isDirectory:NO]
              error:&pending] || !pending) return NO;
    form.quality.integerValue = 57;
    [form update:form.quality];
    NSData *jpg = rsqJPEG(form.source,57);
    if (!jpg.length || [form acceptPreview:jpg quality:78 ticket:old] || form.prepared ||
        ![form acceptPreview:jpg quality:57 ticket:form.generation] || !form.prepared ||
        form.ready != jpg || ![form.percent.stringValue isEqual:@"57%"] ||
        ![form.summary.stringValue containsString:@"JPEG"] ||
        ![form.summary.toolTip isEqual:[NSString stringWithFormat:@"%lu B",(unsigned long)jpg.length]])
        return NO;
    NSInteger late = form.generation;
    [form.format selectItemAtIndex:0];
    [form update:form.format];
    if ([form acceptPreview:jpg quality:57 ticket:late] || !form.prepared || form.ready != form.source.png)
        return NO;
    form.formatOption.state = NSControlStateValueOn;
    [form respond:NSModalResponseCancel];
    [form respond:NSModalResponseCancel];
    if (cancelled != 1 || !form.closed || form.ready || form.source || rsqRevision != revision ||
        !profile.jpeg || profile.quality != 78 || [form acceptPreview:jpg quality:57 ticket:late]) return NO;
    RSQSaveAs *privateSave = [RSQSaveAs new];
    privateSave.profile = rsqMake(@"/synthetic",@"Private_{width}",NO,90,NO);
    privateSave.revision = revision;
    privateSave.source = rsqSource(rsqFixture(NO),YES);
    if (![privateSave accessory] || !privateSave.folderOption.enabled ||
        privateSave.folderOption.state != NSControlStateValueOff) return NO;
    [privateSave respond:NSModalResponseCancel];
    RSQSaveAs *alpha = [RSQSaveAs new];
    alpha.source = rsqSource(rsqFixture(YES),YES);
    if (![alpha accessory] || !alpha.prepared || alpha.format.numberOfItems != 1 ||
        alpha.format.enabled || alpha.quality.enabled || alpha.folderOption.enabled) return NO;
    alpha.current = ^BOOL { return NO; };
    [alpha respond:NSModalResponseOK];
    return alpha.closed && !alpha.accepted && rsqRevision == revision;
}
#endif

int rustshot_save_as_test(void) {
    @autoreleasepool {
        if (!rsqOrientationSmoke()) return 14;
        char path[] = "/private/tmp/eaclip-save-as-XXXXXX";
        if (!mkdtemp(path)) return 1;
        NSString *root = [NSString stringWithUTF8String:path];
        NSURL *folder = [NSURL fileURLWithPath:root isDirectory:YES];
        int dir = gLocal(root,YES);
        @try {
            if (dir < 0) return 2;
            if (![rsqChangeExtension(@"Edited.Page.PNG",YES) isEqual:@"Edited.Page.jpg"] ||
                ![rsqChangeExtension(@"报告.jpeg",NO) isEqual:@"报告.png"] ||
                ![rsqChangeExtension(@"Test.jpg.png",YES) isEqual:@"Test.jpg"] ||
                ![rsqChangeExtension(@"New",NO) isEqual:@"New.png"]) return 3;
            RSQSource *opaque = rsqSource(rsqFixture(NO),YES), *alpha = rsqSource(rsqFixture(YES),YES);
            if (!opaque.png || !alpha.png) return 40;
            if (!rsqSupportedDepth(opaque.png)) return 41;
            if (!opaque.opaqueImage) {
                CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)opaque.png,NULL);
                if (!src) return 42;
                NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src,0,NULL));
                CGImageRef image = CGImageSourceCreateImageAtIndex(src,0,NULL);
                NSLog(@"Synthetic PNG orientation=%lu tag=%@ depth=%@ alpha=%@ status=%d decoded=%d opaque=%d",
                    (unsigned long)rsqPNGOrientation(opaque.png,props),props[(__bridge NSString *)kCGImagePropertyOrientation],
                    props[(__bridge NSString *)kCGImagePropertyDepth],
                    props[(__bridge NSString *)kCGImagePropertyHasAlpha],(int)CGImageSourceGetStatus(src),
                    image != NULL,image && rsqOpaque(image));
                NSLog(@"Synthetic PNG headers: %@", [opaque.png subdataWithRange:NSMakeRange(0,MIN(opaque.png.length,256))]);
                if (image) CGImageRelease(image);
                CFRelease(src);
                return 43;
            }
            if (alpha.opaqueImage || rsqJPEG(alpha,90) ||
                rsqJPEG(opaque,0) || rsqJPEG(opaque,101) || rsqSource(NSData.data,YES)) return 4;
            NSURL *photo = [folder URLByAppendingPathComponent:@"Edited.JPG"];
            NSURL *graphic = [folder URLByAppendingPathComponent:@"Edited.png"];
            struct stat parent, actual;
            if (!rsqTarget(photo,NO,&parent) || !rsqTarget(graphic,YES,&parent) ||
                !rsqTarget([folder URLByAppendingPathComponent:@"Edited.jpg.png"],NO,&parent) ||
                rsqTarget(photo,YES,&parent)) return 5;
            NSData *jpeg = rsqJPEG(opaque,83);
            if (!jpeg.length || !rsqWriteAs(alpha.png,photo,YES,parent,&actual) ||
                rsqWriteAs(jpeg,photo,YES,parent,&actual) || !rsqSame(gLocal(photo.path,NO),actual) ||
                !rsqCheckFile(photo,CFSTR("public.jpeg"),YES) ||
                ![[NSData dataWithContentsOfURL:photo] isEqualToData:jpeg]) return 6;
            if (!rsqWriteAs(rsqJPEG(opaque,5),photo,YES,parent,&actual) ||
                ![[NSData dataWithContentsOfURL:photo] isEqualToData:jpeg]) return 7;
            if (rsqTarget(graphic,NO,&parent) || rsqWriteAs(alpha.png,graphic,NO,parent,&actual) ||
                !rsqCheckFile(graphic,CFSTR("public.png"),NO) ||
                ![[NSData dataWithContentsOfURL:graphic] isEqualToData:alpha.png]) return 8;
            NSURL *link = [folder URLByAppendingPathComponent:@"link.png"];
            if (symlinkat("Edited.png",dir,"link.png") || !rsqWriteAs(opaque.png,link,NO,parent,&actual) ||
                ![[NSData dataWithContentsOfURL:graphic] isEqualToData:alpha.png]) return 9;
            NSURL *sub = [folder URLByAppendingPathComponent:@"out" isDirectory:YES];
            NSURL *other = [sub URLByAppendingPathComponent:@"Test.png"];
            if (mkdirat(dir,"out",0700) || rsqTarget(other,NO,&parent) || renameat(dir,"out",dir,"old") ||
                mkdirat(dir,"out",0700) || !rsqWriteAs(opaque.png,other,NO,parent,&actual) ||
                rsqTarget(other,NO,&parent)) return 10;
            RSQOptions *previous = rsqMake(root,@"Original_{date}",YES,74,NO);
            RSQOptions *folderOnly = rsqChosenDefaults(previous,sub.path,YES,NO,NO,0);
            RSQOptions *formatOnly = rsqChosenDefaults(previous,sub.path,NO,YES,NO,0);
            RSQOptions *both = rsqChosenDefaults(previous,sub.path,YES,YES,YES,61);
            if (rsqChosenDefaults(previous,sub.path,NO,NO,YES,95) || !folderOnly.jpeg ||
                ![folderOnly.directory isEqual:sub.path] || folderOnly.quality != 74 ||
                formatOnly.jpeg || formatOnly.quality != 74 || ![formatOnly.directory isEqual:root] ||
                !rsqStore(root,both,NO)) return 11;
            RSQOptions *loaded = rsqRead(dir,nil);
            if (![loaded.directory isEqual:sub.path] || !loaded.jpeg || loaded.quality != 61 ||
                loaded.history || ![loaded.pattern isEqual:previous.pattern] ||
                ![previous.directory isEqual:root] || previous.quality != 74) return 12;
            return 0;
        } @catch (NSException *error) { return 13; }
        @finally {
            if (dir >= 0) {
                unlinkat(dir,"Edited.JPG",0);
                unlinkat(dir,"Edited.png",0);
                unlinkat(dir,"link.png",0);
                unlinkat(dir,"out/Test.png",0);
                unlinkat(dir,"old/Test.png",0);
                unlinkat(dir,"out",AT_REMOVEDIR);
                unlinkat(dir,"old",AT_REMOVEDIR);
                unlinkat(dir,rsqConfig.fileSystemRepresentation,0);
                close(dir);
            }
            rmdir(path);
        }
    }
}

// Use only the parent test's disposable profile. Exercise both actual writers
// and the same merge and publication checks used by their main-queue callbacks.
static int rsqRecentSmoke(int dir, NSString *root, NSData *png) {
    NSString *other = [root stringByAppendingPathComponent:@"last"];
    NSURL *url = [NSURL fileURLWithPath:[other stringByAppendingPathComponent:@"manual.png"] isDirectory:NO];
    RSQMoment moment = {2026,9,4,15,30,22,123};
    struct stat parent, manual, quick, none = {0};
    RSQOptions *base = rsqMake(root,@"Quick_{width}",NO,78,YES);
    if (mkdirat(dir,"last",0700)) return 20;
    @try {
        if (!rsqStore(root,base,NO) || rsqRead(dir,nil).recent || rsqAlternate(base)) return 21;
        if (rsqTarget(url,NO,&parent) || rsqWriteAs(png,url,NO,parent,&manual)) return 22;
        RSQOptions *first = rsqUpdate(root,root,RSQImage,base,nil,url,manual);
        if (![rsqAlternate(first) isEqual:other] || ![rsqAlternate(rsqRead(dir,nil)) isEqual:other] ||
            !rsqMayRemember(base,first,0)) return 23;
        RSQOptions *restricted = rsqWithoutHistory(first);
        if (!restricted || restricted == first || restricted.history || restricted.recent || !first.history ||
            !rsqSameOutput(first,restricted) || rsqMayRemember(restricted,first,0) ||
            rsqMayRegister(restricted,first,YES) || rsqUpdate(root,root,RSQImage,restricted,nil,url,manual) ||
            ![rsqRead(dir,nil).recent isEqual:other]) return 57;
        struct stat wrong = manual;
        wrong.st_ino ^= 1;
        if (rsqUpdate(root,root,RSQImage,first,nil,url,wrong)) return 24;
        // An inaccessible or linked last location never falls back or changes
        // the applied folder. The original bytes remain untouched.
        RSQOptions *pick = rsqWithFolder(first,other);
        if (renameat(dir,"last",dir,"held")) return 25;
        BOOL missing = rsqUpdate(root,root,RSQLastFolder,first,pick,nil,none) == nil;
        if (symlinkat("held",dir,"last")) return 26;
        BOOL linked = rsqUpdate(root,root,RSQLastFolder,first,pick,nil,none) == nil;
        if (unlinkat(dir,"last",0) || renameat(dir,"held",dir,"last") || !missing || !linked ||
            ![rsqRead(dir,nil).directory isEqual:root] || !rsqSame(gLocal(url.path,NO),manual)) return 27;
        // A later format edit survives the old panel's folder-only operation.
        RSQOptions *changed = rsqMake(root,@"Live_{width}",YES,67,YES);
        changed.onFinish = RSQFinishCopyPin;
        if (!rsqUpdate(root,root,RSQRules,first,changed,nil,none)) return 28;
        RSQOptions *selected = rsqUpdate(root,root,RSQLastFolder,first,pick,nil,none);
        if (![selected.directory isEqual:other] || rsqAlternate(selected) ||
            !selected.jpeg || selected.quality != 67 || !selected.history || selected.onFinish != RSQFinishCopyPin ||
            ![selected.pattern isEqual:changed.pattern] || rsqMayRemember(base,selected,0)) return 29;
        RSQOptions *moved = rsqUpdate(root,root,RSQFolder,selected,base,nil,none);
        if (![rsqAlternate(moved) isEqual:other] || !rsqSameRules(changed,moved)) return 30;
        NSURL *image = rsqWrite(png,moved,NO,moment,&quick);
        if (![image.lastPathComponent isEqual:@"Live_3.jpg"]) return 31;
        RSQOptions *last = rsqUpdate(root,root,RSQImage,moved,nil,image,quick);
        if (![last.recent isEqual:root] || rsqAlternate(last) || rsqAlternate(rsqRead(dir,nil)) ||
            last.onFinish != RSQFinishCopyPin || rsqRead(dir,nil).onFinish != RSQFinishCopyPin ||
            rsqUpdate(root,root,RSQLastFolder,first,pick,nil,none)) return 32;
        RSQOptions *off = rsqMake(root,last.pattern,YES,67,NO);
        RSQOptions *cleared = rsqUpdate(root,root,RSQRules,last,off,nil,none);
        if (!cleared || cleared.history || cleared.recent || rsqRead(dir,nil).recent ||
            rsqUpdate(root,root,RSQImage,last,nil,url,manual)) return 33;
        RSQOptions *restored = rsqUpdate(root,root,RSQRules,cleared,changed,nil,none);
        restored.revision = 2;
        if (!rsqSameRules(restored,last) || restored.recent || rsqMayRemember(last,restored,2)) return 34;
        if (rsqWithFolder(base,@"/OneDrive-test/unavailable") ||
            rsqWithFolder(base,@"/Library/CloudStorage/placeholder")) return 35;
        RSQOptions *spelling = rsqDefaults(@"/synthetic/Quick");
        spelling.recent = @"/synthetic/quick/";
        if (rsqAlternate(spelling)) return 36;
        rsqInheritHistory(cleared,last);
        rsqInheritHistory(restored,cleared);
        if (rsqMayRegister(last,cleared,YES) || rsqMayRegister(last,restored,YES) ||
            rsqMayRegister(cleared,restored,YES) || !rsqMayRegister(restored,restored,YES) ||
            !rsqMayRegister(nil,nil,NO) || rsqMayRegister(nil,nil,YES)) return 37;
        // New format, template, destination and a recent-only write all keep
        // the same history permission, even after an earlier off/on cycle.
        RSQOptions *rules = rsqMake(other,@"Later_{height}",NO,79,YES);
        RSQOptions *renamed = rsqUpdate(root,root,RSQRules,restored,rules,nil,none);
        rsqInheritHistory(renamed,restored);
        RSQOptions *active = rsqUpdate(root,root,RSQImage,renamed,nil,image,quick);
        rsqInheritHistory(active,renamed);
        if (!rsqSameRules(active,rules) || ![rsqAlternate(active) isEqual:root] ||
            !rsqMayRegister(restored,active,YES) || rsqMayRegister(last,active,YES)) return 38;
        // Simulate a disconnected output disk while the profile is writable.
        // A mixed edit still requires the folder. Revocation must not create it.
        if (renameat(dir,"last",dir,"held")) return 39;
        RSQOptions *mixed = rsqMake(other,@"Changed_{width}",NO,79,NO);
        if (rsqUpdate(root,root,RSQRules,active,mixed,nil,none) ||
            ![rsqRead(dir,nil).recent isEqual:root]) return 40;
        RSQOptions *revoke = rsqMake(other,active.pattern,NO,79,NO);
        RSQOptions *disabled = rsqUpdate(root,other,RSQRules,active,revoke,nil,none);
        RSQOptions *disk = rsqRead(dir,nil);
        struct stat absent;
        if (!rsqSameRules(disabled,revoke) || !rsqSameRules(disk,revoke) || disk.recent ||
            rsqUpdate(root,root,RSQRules,disabled,active,nil,none) ||
            !fstatat(dir,"last",&absent,AT_SYMLINK_NOFOLLOW) || errno != ENOENT) return 41;
        RSQOptions *pin = rsqWithFolder(disabled,other);
        pin.onFinish = RSQFinishPin;
        RSQOptions *noDisk = rsqUpdate(root,other,RSQRules,disabled,pin,nil,none);
        RSQOptions *save = rsqWithFolder(noDisk,other);
        save.onFinish = RSQFinishCopySave;
        if (!rsqSameRules(noDisk,pin) || rsqUpdate(root,root,RSQRules,noDisk,save,nil,none) ||
            rsqRead(dir,nil).onFinish != RSQFinishPin ||
            !fstatat(dir,"last",&absent,AT_SYMLINK_NOFOLLOW) || errno != ENOENT) return 56;
        return 0;
    } @finally {
        unlinkat(dir,"Live_3.jpg",0);
        unlinkat(dir,"last",0); // removes only a temporary symlink
        unlinkat(dir,"last/manual.png",0);
        unlinkat(dir,"held/manual.png",0);
        unlinkat(dir,"last",AT_REMOVEDIR);
        unlinkat(dir,"held",AT_REMOVEDIR);
    }
}

int rustshot_save_settings_test(void) {
    @autoreleasepool {
        char path[] = "/private/tmp/eaclip-output-XXXXXX";
        if (!mkdtemp(path)) return 1;
        NSString *root = [NSString stringWithUTF8String:path];
        int dir = gLocal(root,YES);
        @try {
            if (dir < 0) return 2;
            NSDictionary *legacy = @{@"version":@1,@"directory":root};
            NSData *bytes = [NSJSONSerialization dataWithJSONObject:legacy options:0 error:NULL];
            NSURL *config = [NSURL fileURLWithPath:[root stringByAppendingPathComponent:rsqConfig] isDirectory:NO];
            if (![bytes writeToURL:config options:NSDataWritingWithoutOverwriting error:NULL]) return 3;
            RSQOptions *old = rsqRead(dir,nil);
            if (![old.directory isEqual:root] || !old.history || old.jpeg || old.quality != 90 ||
                old.onFinish != RSQFinishCopy) return 4;
            RSQMoment moment = {2026,9,4,15,30,22,123};
            if (![rsqName(old.pattern,3,2,moment,NO,NULL) hasSuffix:@"_20260904_153022123_3x2.png"]) return 5;
            for (NSString *bad in @[@"",@"../x",@"sub\\x",@"{date:YYYY}",@"{unknown}",@"{{width}}",
                 @"{time",@"a\nb",@"NUL",@".hidden",@"iCloud-share",@"OneDrive-test",
                 [@"图" stringByPaddingToLength:85 withString:@"图" startingAtIndex:0]])
                if (rsqMake(root,bad,NO,90,YES)) return 6;
            NSString *pattern = @"T_{date:yyyy-MM-dd}_{TIME}_{width}x{height}.png";
            if (rsqMake(root,pattern,YES,0,NO) || rsqMake(root,pattern,NO,101,YES)) return 7;
            RSQOptions *chosen = rsqMake(root,pattern,YES,93,NO);
            if (!rsqStore(root,chosen,NO)) return 8;
            // This isolated v2 file predates finish actions. Reject unknown
            // IDs rather than silently falling back to a clipboard write.
            NSMutableDictionary *json = [NSJSONSerialization JSONObjectWithData:[NSData dataWithContentsOfURL:config]
                options:NSJSONReadingMutableContainers error:NULL];
            [json removeObjectForKey:@"onFinish"];
            if (![[NSJSONSerialization dataWithJSONObject:json options:0 error:NULL]
                   writeToURL:config options:0 error:NULL]) return 51;
            RSQOptions *loaded = rsqRead(dir,nil);
            if (![loaded.pattern isEqual:pattern] || !loaded.jpeg || loaded.quality != 93 || loaded.history ||
                ![loaded.directory isEqual:root] || loaded.onFinish != RSQFinishCopy) return 9;
            NSArray *ids = @[@"copy",@"copy-save",@"quick-save",@"pin",@"copy-pin"];
            RSQOptions *base = loaded;
            for (NSUInteger i=0; i<ids.count; ++i) {
                RSQOptions *draft = rsqWithFolder(base,root);
                draft.onFinish = (RSQFinish)i;
                if (!rsqUpdate(root,root,RSQRules,base,draft,nil,(struct stat){0})) return 52;
                base = rsqRead(dir,nil);
                NSDictionary *written = [NSJSONSerialization JSONObjectWithData:[NSData dataWithContentsOfURL:config]
                    options:0 error:NULL];
                RSQOptions *defaults = rsqChosenDefaults(base,root,YES,YES,NO,90);
                if (![written[@"onFinish"] isEqual:ids[i]] || !rsqSameRules(base,draft) ||
                    !defaults || defaults.onFinish != draft.onFinish) return 53;
            }
            for (id bad in @[@"unknown",@1,@YES,NSNull.null]) {
                json[@"onFinish"] = bad;
                if (![[NSJSONSerialization dataWithJSONObject:json options:0 error:NULL]
                       writeToURL:config options:0 error:NULL] || rsqRead(dir,root) ||
                    rsqUpdate(root,root,RSQFolder,base,loaded,nil,(struct stat){0})) return 54;
            }
            if (!rsqStore(root,loaded,NO)) return 55;
            RSQOptions *moved = rsqWithFolder(loaded,[root stringByAppendingPathComponent:@"missing"]);
            if (!moved.jpeg || moved.history || moved.quality != 93 || ![moved.pattern isEqual:pattern] ||
                rsqStore(root,moved,NO) || ![rsqRead(dir,nil).directory isEqual:root]) return 10;
            NSData *png = rsqFixture(NO), *alpha = rsqFixture(YES);
            struct stat output;
            NSURL *a = rsqWrite(png,loaded,NO,moment,&output);
            if (![a.lastPathComponent isEqual:@"T_2026-09-04_153022123_3x2.jpg"] ||
                !rsqSame(gLocal(a.path,NO),output) || !rsqCheckFile(a,CFSTR("public.jpeg"),YES)) return 11;
            RSQOptions *small = rsqMake(root,pattern,YES,1,NO);
            NSURL *b = rsqWrite(png,small,NO,moment,NULL);
            if (![b.lastPathComponent isEqual:@"T_2026-09-04_153022123_3x2 (1).jpg"] ||
                !rsqCheckFile(b,CFSTR("public.jpeg"),YES) ||
                [[NSData dataWithContentsOfURL:a] isEqualToData:[NSData dataWithContentsOfURL:b]]) return 12;
            NSURL *c = rsqWrite(alpha,loaded,NO,moment,NULL);
            if (![c.lastPathComponent isEqual:@"T_2026-09-04_153022123_3x2.png"] ||
                !rsqCheckFile(c,CFSTR("public.png"),NO) ||
                ![[NSData dataWithContentsOfURL:c] isEqualToData:alpha]) return 13;
            struct stat saved;
            if (!rsqMatchSaved(c,alpha,&saved) || !rsqSame(gLocal(c.path,NO),saved)) return 16;
            NSMutableData *different = [alpha mutableCopy];
            ((uint8_t *)different.mutableBytes)[different.length-1] ^= 1;
            if (rsqMatchSaved(c,different,&saved)) return 17;
            if (![png writeToURL:c options:NSDataWritingAtomic error:NULL] ||
                rsqSame(gLocal(c.path,NO),saved) || rsqMatchSaved(c,alpha,&saved)) return 18;
            int recent = rsqRecentSmoke(dir,root,png);
            if (recent) return recent;
            if (![[@"{}" dataUsingEncoding:NSUTF8StringEncoding] writeToURL:config options:0 error:NULL] ||
                rsqRead(dir,root) || rsqUpdate(root,root,RSQFolder,loaded,chosen,nil,(struct stat){0})) return 14;
            return 0;
        } @catch (NSException *e) { return 15; }
        @finally {
            if (dir >= 0) {
                unlinkat(dir,"T_2026-09-04_153022123_3x2.jpg",0);
                unlinkat(dir,"T_2026-09-04_153022123_3x2 (1).jpg",0);
                unlinkat(dir,"T_2026-09-04_153022123_3x2.png",0);
                unlinkat(dir,rsqConfig.fileSystemRepresentation,0);
                close(dir);
            }
            rmdir(path);
        }
    }
}
