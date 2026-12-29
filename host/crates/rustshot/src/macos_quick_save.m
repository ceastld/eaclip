// All automatic screenshot outputs use one frozen, per-profile configuration.
// The private JSON file never contains image bytes or the last output name.
#import "macos_quick_save.h"
#import "macos_local_file.h"
#import <ImageIO/ImageIO.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>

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
@property(copy) NSString *directory, *pattern;
@property BOOL jpeg, history;
@property NSInteger quality;
@end
@implementation RSQOptions
@end

@class RSQPanel;
static NSString *const rsqConfig = @"RustShotQuickSave.json";
static NSString *rsqRoot, *rsqDefault;
static RSQOptions *rsqSettings;
static RSQPanel *rsqPanel;
static BOOL rsqChoosing, rsqUpdating;
static NSInteger rsqRevision;

static NSString *rsqText(NSString *zh, NSString *en) {
    return [NSLocale.preferredLanguages.firstObject hasPrefix:@"zh"] ? zh : en;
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
    return rsqMake(folder,original.pattern,original.jpeg,original.quality,original.history);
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
        if ([version isEqual:@1]) return rsqDefaults(folder);
        NSNumber *quality = json[@"jpegQuality"], *history = json[@"keepHistory"];
        NSString *format = json[@"format"];
        if (![version isEqual:@2] || ![format isKindOfClass:NSString.class] ||
            ![@[@"png",@"jpeg"] containsObject:format] ||
            ![quality isKindOfClass:NSNumber.class] || CFGetTypeID((__bridge CFTypeRef)quality) == CFBooleanGetTypeID() ||
            quality.doubleValue != quality.integerValue || ![history isKindOfClass:NSNumber.class] ||
            CFGetTypeID((__bridge CFTypeRef)history) != CFBooleanGetTypeID()) return nil;
        return rsqMake(folder,json[@"template"],[format isEqual:@"jpeg"],quality.integerValue,history.boolValue);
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

static BOOL rsqStore(NSString *root, RSQOptions *o, BOOL createDefault) {
    if (!o) return NO;
    int dir = gLocal(root,YES);
    if (dir < 0) return NO;
    @try {
        const char *leaf = rsqConfig.fileSystemRepresentation;
        struct stat info;
        if (fstatat(dir,leaf,&info,AT_SYMLINK_NOFOLLOW) ? errno != ENOENT : !rsqConfigFile(&info)) return NO;
        int folder = rsqOpenFolder(o.directory,createDefault);
        if (folder < 0) return NO;
        BOOL writable = !faccessat(folder,".",W_OK|X_OK,0);
        close(folder);
        if (!writable) return NO;
        NSDictionary *json = @{@"version":@2,@"directory":o.directory,@"template":o.pattern,
            @"format":o.jpeg ? @"jpeg" : @"png",@"jpegQuality":@(o.quality),@"keepHistory":o.history ? @YES : @NO};
        NSData *bytes = [NSJSONSerialization dataWithJSONObject:json options:0 error:NULL];
        if (bytes.length > 32768) return NO;
        NSString *temp = rsqStage(dir,bytes,NULL);
        if (!temp) return NO;
        if (!renameat(dir,temp.fileSystemRepresentation,dir,leaf)) return YES;
        unlinkat(dir,temp.fileSystemRepresentation,0);
        return NO;
    } @finally { close(dir); }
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

static NSData *rsqEncode(NSData *png, RSQOptions *o, RSQMoment moment, NSString **name) {
    if (!png.length || !o.directory) return nil;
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
        if (o.jpeg && [props[(__bridge NSString *)kCGImagePropertyDepth] unsignedIntegerValue] <= 8) {
            __attribute__((objc_precise_lifetime)) id pixels = CFBridgingRelease(CGImageSourceCreateImageAtIndex(src,0,NULL));
            CGImageRef image = (__bridge CGImageRef)pixels;
            if (!image || CGImageGetWidth(image) != w || CGImageGetHeight(image) != h) return nil;
            if (rsqOpaque(image)) {
                *name = rsqName(o.pattern,w,h,moment,YES,NULL);
                if (!*name) return nil;
                NSMutableData *jpeg = [NSMutableData data];
                CGImageDestinationRef dest = CGImageDestinationCreateWithData(
                    (__bridge CFMutableDataRef)jpeg,CFSTR("public.jpeg"),1,NULL);
                if (!dest) return nil;
                @try {
                    NSDictionary *options = @{
                        (__bridge NSString *)kCGImageDestinationLossyCompressionQuality:@(o.quality/100.0)
                    };
                    CGImageDestinationAddImage(dest,image,(__bridge CFDictionaryRef)options);
                    return CGImageDestinationFinalize(dest) && jpeg.length ? jpeg : nil;
                } @finally { CFRelease(dest); }
            }
        }
        *name = rsqName(o.pattern,w,h,moment,NO,NULL);
        return *name ? png : nil;
    } @finally { CFRelease(src); }
}

static BOOL rsqSame(int fd, struct stat expected) {
    struct stat current;
    BOOL ok = fd >= 0 && !fstat(fd,&current) && current.st_dev == expected.st_dev &&
        current.st_ino == expected.st_ino;
    if (fd >= 0) close(fd);
    return ok;
}

// NSData's atomic Save As does not expose its temporary file descriptor.
// Verify the bytes once off the main thread, then let the gallery validate
// the device and inode again when its catalog queue reaches this file.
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

void rsqIndexSaved(NSURL *url, NSData *expected) {
    struct stat info;
    if (!rsqMatchSaved(url,expected,&info)) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (rsqKeepHistory()) rustshot_gallery_saved_if_current(url,info.st_dev,info.st_ino);
    });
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

BOOL rsqBusy(void) { return rsqChoosing || rsqUpdating || rsqPanel != nil; }
// A non-nil sentinel keeps the drag-to-save interaction recoverable even with
// broken preferences. rsqEncode won't write until the user repairs the folder.
RSQOptions *rsqCurrent(void) { return rsqSettings ?: [RSQOptions new]; }
BOOL rsqKeepHistory(void) { return !rsqRoot || rsqSettings.history; }

NSString *rsqQuickTitle(RSQOptions *o, BOOL showPath) {
    NSString *format = o.jpeg ? rsqText(@"JPEG（透明图用 PNG）",@"JPEG (PNG for transparency)") : @"PNG";
    NSString *title = [NSString stringWithFormat:@"%@ %@  ⌃⌘S",rsqText(@"快速保存",@"Quick Save"),format];
    return showPath && o.directory ? [title stringByAppendingFormat:@"\n%@",o.directory] : title;
}

void rsqSavePNG(NSData *png, RSQOptions *options, void (^completion)(NSURL *, NSString *)) {
    BOOL create = [options.directory isEqual:rsqDefault];
    RSQMoment now = rsqMoment(NSDate.date);
    // Bound simultaneous JPEG decodes across independent pins and the editor.
    static dispatch_queue_t queue;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ queue = dispatch_queue_create("cc.alinko.rustshot.quick-save",DISPATCH_QUEUE_SERIAL); });
    dispatch_async(queue, ^{
        @autoreleasepool {
            NSURL *url = nil;
            struct stat output = {0};
            @try { url = rsqWrite(png,options,create,now,&output); } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                if (url && options.history && rsqKeepHistory())
                    rustshot_gallery_saved_if_current(url,output.st_dev,output.st_ino);
                NSString *failure = output.st_ino ?
                    rsqText(@"图片已写入，但无法再确认文件位置。请先检查保存目录。未添加到图库。",
                            @"Image written, but its location could not be verified. Check the folder before retrying. No gallery entry was added.") :
                    rsqText(@"快速保存失败，请在“保存与输出”检查目录和文件名，或使用“另存为”。",
                            @"Quick save failed. Check the folder and name in Save & Output, or use Save As.");
                completion(url,url ? nil : failure);
            });
        }
    });
}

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
                return 0;
            } @finally { close(dir); }
        } @catch (NSException *error) { return 2; }
    }
}

static void rsqCommit(RSQOptions *draft, void (^finish)(BOOL)) {
    rsqUpdating = YES;
    ++rsqRevision;
    NSString *root = rsqRoot;
    BOOL create = [draft.directory isEqual:rsqDefault];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            BOOL ok = NO;
            @try { ok = rsqStore(root,draft,create); } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                if (ok) rsqSettings = draft;
                rsqUpdating = NO;
                finish(ok);
            });
        }
    });
}

static void rsqRemember(NSString *path) {
    if (!rsqRoot || rsqBusy() || !path.length) return;
    // Folder-only changes must preserve the user's format and privacy choices.
    RSQOptions *draft = rsqWithFolder(rsqSettings,path);
    rsqCommit(draft,^(BOOL ok) {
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

int rustshot_quick_save_choose(void) {
    if (!NSThread.isMainThread) return 1;
    if (!rsqRoot) return 2;
    if (rsqBusy()) return 3;
    @autoreleasepool {
        @try {
            NSOpenPanel *panel = rsqPicker();
            rsqChoosing = YES;
            [NSApp activateIgnoringOtherApps:YES];
            [panel beginWithCompletionHandler:^(NSModalResponse result) {
                rsqChoosing = NO;
                if (result == NSModalResponseOK && panel.URL.isFileURL) rsqRemember(panel.URL.path);
            }];
            return 0;
        } @catch (NSException *error) { rsqChoosing = NO; return 2; }
    }
}

NSButton *rsqRememberOption(NSSavePanel *panel) {
    if (!rsqSettings || rsqBusy()) return nil;
    NSButton *box = [NSButton checkboxWithTitle:rsqText(@"设为快速保存目录", @"Use as quick save folder")
                                        target:nil action:nil];
    box.state = NSControlStateValueOn;
    box.tag = rsqRevision;
    [box sizeToFit];
    panel.accessoryView = box;
    return box;
}

void rsqRememberIfChecked(NSButton *option, NSURL *saved) {
    // An older panel must not override a newer explicit folder choice.
    if (option.state == NSControlStateValueOn && option.tag == rsqRevision && saved.isFileURL)
        rsqRemember(saved.URLByDeletingLastPathComponent.path);
}

// Draft controls stay local until Save succeeds. A failed write leaves the
// panel open, the active profile unchanged and all entered values intact.
@interface RSQPanel : NSWindowController <NSWindowDelegate, NSTextFieldDelegate>
@property(strong) NSTextField *folder, *pattern, *sample, *qualityLabel, *status;
@property(strong) NSPopUpButton *format;
@property(strong) NSSlider *quality;
@property(strong) NSButton *history, *save;
@property BOOL committing;
- (instancetype)initWithOptions:(RSQOptions *)o defaultFolder:(NSString *)path;
- (RSQOptions *)draft;
- (void)changed:(id)sender;
@end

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
    NSPanel *panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,620,430)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable backing:NSBackingStoreBuffered defer:NO];
    if (!(self = [super initWithWindow:panel])) return nil;
    panel.releasedWhenClosed = NO;
    panel.hidesOnDeactivate = NO;
    panel.delegate = self;
    panel.title = rsqText(@"保存与输出",@"Save & Output");
    [self label:rsqText(@"快速保存  ⌃⌘S",@"Quick Save  ⌃⌘S") x:22 y:388 width:350].font =
        [NSFont boldSystemFontOfSize:14];
    [self label:rsqText(@"本地目录",@"Local folder") x:22 y:348 width:110];
    _folder = [self label:o.directory ?: path ?: @"" x:138 y:348 width:350];
    _folder.lineBreakMode = NSLineBreakByTruncatingMiddle;
    _folder.selectable = YES;
    [self button:rsqText(@"选择…",@"Choose…") action:@selector(choose:) x:494 y:342 width:108];
    [self label:rsqText(@"文件名模板",@"Name template") x:22 y:308 width:116];
    _pattern = [NSTextField textFieldWithString:o.pattern ?: rsqDefaultPattern()];
    _pattern.usesSingleLineMode = YES;
    _pattern.delegate = self;
    [self add:_pattern x:138 y:308 width:350 height:24];
    NSButton *reset = [self button:rsqText(@"恢复默认",@"Reset name") action:@selector(reset:)
        x:494 y:303 width:108];
    reset.toolTip = rsqText(@"只恢复默认文件名模板",@"Restore only the default file name template");
    [self label:@"{date}   {date:yyyy-MM-dd}   {time}   {width}   {height}" x:138 y:283 width:455].textColor =
        NSColor.secondaryLabelColor;
    [self label:rsqText(@"示例",@"Example") x:22 y:257 width:110];
    _sample = [self label:@"" x:138 y:257 width:460];
    _sample.lineBreakMode = NSLineBreakByTruncatingMiddle;
    [self label:rsqText(@"快存格式",@"Save format") x:22 y:213 width:110];
    _format = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_format addItemsWithTitles:@[@"PNG",@"JPEG"]];
    [_format selectItemAtIndex:o.jpeg ? 1 : 0];
    _format.target = self;
    _format.action = @selector(changed:);
    [self add:_format x:134 y:209 width:103 height:28];
    [self label:rsqText(@"JPEG 质量",@"JPEG quality") x:252 y:213 width:105];
    _quality = [NSSlider sliderWithValue:o ? o.quality : 90 minValue:1 maxValue:100
                                target:self action:@selector(changed:)];
    _quality.continuous = YES;
    [self add:_quality x:358 y:211 width:176 height:24];
    _qualityLabel = [self label:@"" x:546 y:213 width:55];
    [self label:rsqText(@"含透明像素时自动保留 PNG。同名文件追加编号，不覆盖原文件。",
        @"Transparent images stay PNG. A number is added if the name is taken.")
        x:22 y:182 width:580].textColor = NSColor.secondaryLabelColor;
    _history = [NSButton checkboxWithTitle:rsqText(@"保留截图历史",@"Keep screenshot history")
        target:nil action:nil];
    _history.state = o.history ? NSControlStateValueOn : NSControlStateValueOff;
    [self add:_history x:20 y:142 width:570 height:24];
    [self label:rsqText(@"自动将截图或贴图保存的图片加入本地图库。已有记录和录屏不受影响。",
        @"Add saved screenshots and pins to the gallery. Existing items and recordings stay.")
        x:22 y:117 width:580].textColor = NSColor.secondaryLabelColor;
    _status = [NSTextField wrappingLabelWithString:@""];
    _status.textColor = NSColor.systemRedColor;
    [self add:_status x:22 y:60 width:576 height:46];
    NSButton *cancel = [self button:rsqText(@"取消",@"Cancel") action:@selector(cancel:)
        x:408 y:14 width:94];
    cancel.keyEquivalent = @"\033";
    _save = [self button:rsqText(@"保存",@"Save") action:@selector(commit:) x:505 y:14 width:97];
    _save.keyEquivalent = @"\r";
    panel.initialFirstResponder = _pattern;
    [self changed:nil];
    if (!o) _status.stringValue = rsqText(@"无法载入原设置，请核对后保存。保存前快速保存与自动登记已停用。",
        @"Could not load settings. Review and save to re-enable Quick Save and automatic history.");
    return self;
}
- (NSString *)input { return _pattern.currentEditor.string ?: _pattern.stringValue; }
- (RSQOptions *)draft {
    return rsqMake(_folder.stringValue,self.input,_format.indexOfSelectedItem == 1,
                   _quality.integerValue,_history.state == NSControlStateValueOn);
}
- (void)changed:(id)sender {
    BOOL jpeg = _format.indexOfSelectedItem == 1;
    _quality.enabled = jpeg;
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
    _status.stringValue = valid ? @"" : problem;
    _save.enabled = valid && !_committing;
}
- (void)controlTextDidChange:(NSNotification *)notification { [self changed:nil]; }
- (void)reset:(id)sender {
    if (_committing) return;
    [self.window makeFirstResponder:nil];
    _pattern.stringValue = rsqDefaultPattern();
    [self changed:nil];
}
- (void)choose:(id)sender {
    if (_committing || self.window.attachedSheet) return;
    NSOpenPanel *picker = rsqPicker();
    [picker beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result) {
        if (result != NSModalResponseOK || !picker.URL.isFileURL) return;
        self.folder.stringValue = picker.URL.path;
        [self changed:nil];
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
    rsqCommit(draft,^(BOOL ok) {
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
    if (rsqChoosing || rsqUpdating) return 3;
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
// Exercise the real view controls and Cancel without ordering a window front,
// installing a profile or touching a user's saved settings.
BOOL rsqSettingsSmoke(void) {
    RSQOptions *current = rsqSettings;
    NSInteger revision = rsqRevision;
    RSQOptions *start = rsqMake(@"/synthetic",@"Test_{width}x{height}",NO,68,NO);
    RSQPanel *panel = [[RSQPanel alloc] initWithOptions:start defaultFolder:@"/other"];
    @try {
        if (![panel.sample.stringValue isEqual:@"Test_1920x1080.png"] ||
            panel.quality.enabled || !panel.save.enabled || panel.history.state != NSControlStateValueOff)
            return NO;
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
            ![reset.directory isEqual:start.directory] || ![reset.pattern isEqual:rsqDefaultPattern()]) return NO;
        panel.history.state = NSControlStateValueOn;
        [panel cancel:nil];
        return rsqSettings == current && revision == rsqRevision && !start.history && !start.jpeg &&
            start.quality == 68 && [start.pattern isEqual:@"Test_{width}x{height}"];
    } @finally { [panel close]; }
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
            if (![old.directory isEqual:root] || !old.history || old.jpeg || old.quality != 90) return 4;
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
            RSQOptions *loaded = rsqRead(dir,nil);
            if (![loaded.pattern isEqual:pattern] || !loaded.jpeg || loaded.quality != 93 || loaded.history ||
                ![loaded.directory isEqual:root]) return 9;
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
            if (![[@"{}" dataUsingEncoding:NSUTF8StringEncoding] writeToURL:config options:0 error:NULL] ||
                rsqRead(dir,root)) return 14;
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
