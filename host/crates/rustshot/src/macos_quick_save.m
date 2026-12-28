// Shared PNG output for captures, image documents and image pins. Preferences
// are private to the live host profile and never contain media or typed names.
#import "macos_quick_save.h"
#import "macos_local_file.h"
#import <ImageIO/ImageIO.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>

extern void rustshot_gallery_saved(NSURL *);

static NSString *const rsqConfig = @"RustShotQuickSave.json";
static NSString *rsqRoot, *rsqDefault, *rsqFolder;
static BOOL rsqChoosing, rsqUpdating;
static NSInteger rsqRevision;

static NSString *rsqText(NSString *zh, NSString *en) {
    return [NSLocale.preferredLanguages.firstObject hasPrefix:@"zh"] ? zh : en;
}

static NSString *rsqStage(int dir, NSData *data) {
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
    BOOL ok = done == data.length && fsync(fd) == 0;
    if (close(fd)) ok = NO;
    if (ok) return name;
    unlinkat(dir,leaf,0);
    return nil;
}

static BOOL rsqConfigFile(const struct stat *info) {
    return S_ISREG(info->st_mode) && info->st_uid == geteuid() && info->st_nlink == 1 && gResident(info);
}

// A broken preference must not silently redirect a capture to another folder.
static NSString *rsqRead(int root, NSString *fallback) {
    const char *name = rsqConfig.fileSystemRepresentation;
    struct stat info;
    if (fstatat(root,name,&info,AT_SYMLINK_NOFOLLOW)) return errno == ENOENT ? fallback : nil;
    if (!rsqConfigFile(&info)) return nil;
    int fd = gChild(root,name,NO);
    if (fd < 0) return nil;
    @try {
        if (fstat(fd,&info) || !rsqConfigFile(&info) || info.st_size <= 0 || info.st_size > 32768) return nil;
        NSMutableData *data = [NSMutableData dataWithLength:(NSUInteger)info.st_size];
        if (read(fd,data.mutableBytes,data.length) != info.st_size) return nil;
        NSDictionary *json = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
        if (![json isKindOfClass:NSDictionary.class] || ![json[@"version"] isEqual:@1] ||
            !gPathOK(json[@"directory"])) return nil;
        return json[@"directory"];
    } @finally { close(fd); }
}

static BOOL rsqStore(NSString *root, NSString *path) {
    int folder = gLocal(path,YES);
    if (folder < 0) return NO;
    BOOL writable = !faccessat(folder,".",W_OK|X_OK,0);
    close(folder);
    if (!writable) return NO;
    int dir = gLocal(root,YES);
    if (dir < 0) return NO;
    @try {
        const char *leaf = rsqConfig.fileSystemRepresentation;
        struct stat info;
        if (fstatat(dir,leaf,&info,AT_SYMLINK_NOFOLLOW) ? errno != ENOENT : !rsqConfigFile(&info)) return NO;
        NSData *bytes = [NSJSONSerialization dataWithJSONObject:@{@"version":@1,@"directory":path}
                                                         options:0 error:NULL];
        NSString *temp = rsqStage(dir,bytes);
        if (!temp) return NO;
        if (!renameat(dir,temp.fileSystemRepresentation,dir,leaf)) return YES;
        unlinkat(dir,temp.fileSystemRepresentation,0);
        return NO;
    } @finally { close(dir); }
}

static NSString *rsqStem(NSData *png, NSDate *date) {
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
        NSDateFormatter *stamp = [NSDateFormatter new];
        stamp.locale = [NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"];
        stamp.dateFormat = @"yyyyMMdd_HHmmssSSS";
        return [NSString stringWithFormat:@"%@_%@_%lux%lu",rsqText(@"截图",@"Screenshot"),
                [stamp stringFromDate:date],(unsigned long)w,(unsigned long)h];
    } @finally { CFRelease(src); }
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

static NSURL *rsqWrite(NSData *png, NSString *directory, BOOL createDefault, NSDate *date) {
    NSString *stem = rsqStem(png,date);
    if (!stem) return nil;
    int dir = rsqOpenFolder(directory,createDefault);
    if (dir < 0) return nil;
    NSString *temp = nil;
    @try {
        temp = rsqStage(dir,png);
        if (!temp) return nil;
        // The directory handle pins the checked destination through publication.
        // Retry only collisions, including a competing save or a dangling link.
        for (int i=0; i<10000; ++i) {
            @autoreleasepool {
                NSString *name = i ? [NSString stringWithFormat:@"%@ (%d).png",stem,i] :
                    [stem stringByAppendingString:@".png"];
                NSString *path = [directory stringByAppendingPathComponent:name];
                if (!gPathOK(path)) return nil;
                NSURL *url = [NSURL fileURLWithPath:path isDirectory:NO];
                if (!renameatx_np(dir,temp.fileSystemRepresentation,dir,name.fileSystemRepresentation,RENAME_EXCL)) {
                    temp = nil;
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

BOOL rsqBusy(void) { return rsqChoosing || rsqUpdating; }
NSString *rsqDirectory(void) { return rsqFolder; }

void rsqSavePNG(NSData *png, NSString *directory, void (^completion)(NSURL *, NSString *)) {
    BOOL create = [directory isEqual:rsqDefault];
    NSDate *now = NSDate.date;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            NSURL *url = nil;
            @try { url = rsqWrite(png,directory,create,now); } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                if (url) rustshot_gallery_saved(url);
                completion(url,url ? nil : rsqText(@"快速保存失败，请检查本地保存目录或使用“另存为”。",
                    @"Quick save failed. Check the local folder or use Save As."));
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
                rsqFolder = rsqRead(dir,rsqDefault);
                rsqRoot = [path copy];
                return 0;
            } @finally { close(dir); }
        } @catch (NSException *error) { return 2; }
    }
}

static void rsqRemember(NSString *path) {
    if (!rsqRoot || rsqBusy() || !path.length) return;
    rsqUpdating = YES;
    ++rsqRevision;
    NSString *root = rsqRoot;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            BOOL ok = NO;
            @try { ok = rsqStore(root,path); } @catch (NSException *error) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                rsqUpdating = NO;
                if (ok) { rsqFolder = path; return; }
                NSAlert *alert = [NSAlert new];
                alert.messageText = rsqText(@"快速保存目录未更改", @"Quick save folder unchanged");
                alert.informativeText = rsqText(@"请选择可写的本地文件夹。已保存的图片不受影响。",
                    @"Choose a writable local folder. Already saved images are unaffected.");
                [alert runModal];
            });
        }
    });
}

int rustshot_quick_save_choose(void) {
    if (!NSThread.isMainThread) return 1;
    if (!rsqRoot) return 2;
    if (rsqBusy()) return 3;
    @autoreleasepool {
        @try {
            NSOpenPanel *panel = [NSOpenPanel openPanel];
            panel.canChooseDirectories = YES;
            panel.canChooseFiles = NO;
            panel.canCreateDirectories = YES;
            panel.allowsMultipleSelection = NO;
            panel.resolvesAliases = NO;
            panel.message = rsqText(@"选择快速保存图片的本地文件夹", @"Choose a local folder for quick saves");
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
    if (!rsqRoot || rsqBusy()) return nil;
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

static NSData *rsqFixture(void) {
    CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = CGBitmapContextCreate(NULL,3,2,8,12,rgb,kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(rgb);
    if (!ctx) return nil;
    CGContextSetRGBFillColor(ctx,.2,.4,.6,1);
    CGContextFillRect(ctx,CGRectMake(0,0,3,2));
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
        NSData *png = rsqFixture();
        NSDate *now = [NSDate dateWithTimeIntervalSince1970:123456789];
        NSString *stem = rsqStem(png,now);
        NSString *first = [stem stringByAppendingString:@".png"];
        NSString *link = [stem stringByAppendingString:@" (1).png"];
        NSString *last = [stem stringByAppendingString:@" (2).png"];
        @try {
            if (dir < 0 || ![stem hasSuffix:@"_3x2"] || ![rsqRead(dir,folder) isEqual:folder]) return false;
            if (rsqWrite(png,folder,NO,now) || rsqWrite(NSData.data,folder,YES,now)) return false;
            NSURL *a = rsqWrite(png,folder,YES,now);
            if (![a.lastPathComponent isEqual:first]) return false;
            pictures = gLocal(folder,YES);
            if (pictures < 0 || symlinkat("pictures",dir,"alias") ||
                symlinkat("absent.png",pictures,link.fileSystemRepresentation)) return false;
            if (!rsqStore(root,folder) || rsqStore(root,alias) || rsqWrite(png,alias,NO,now) ||
                ![rsqRead(dir,nil) isEqual:folder]) return false;
            struct stat before, after, symbolic;
            if (fstatat(pictures,first.fileSystemRepresentation,&before,AT_SYMLINK_NOFOLLOW)) return false;
            NSURL *b = rsqWrite(png,folder,NO,now);
            if (![b.lastPathComponent isEqual:last] ||
                fstatat(pictures,first.fileSystemRepresentation,&after,AT_SYMLINK_NOFOLLOW) ||
                before.st_ino != after.st_ino ||
                fstatat(pictures,link.fileSystemRepresentation,&symbolic,AT_SYMLINK_NOFOLLOW) ||
                !S_ISLNK(symbolic.st_mode) || ![[NSData dataWithContentsOfURL:b] isEqualToData:png]) return false;
            if (unlinkat(dir,rsqConfig.fileSystemRepresentation,0) ||
                symlinkat("pictures",dir,rsqConfig.fileSystemRepresentation)) return false;
            return !rsqRead(dir,folder) && !rsqStore(root,folder) &&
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
