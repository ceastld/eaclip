#pragma once
// Private to macos_quick_save.m. Reuse the same verified local profile and
// atomic publication helpers, but never read or modify the save preferences.
static const char *rsepLeaf = "RustShotToolPresets.json";
enum { RSEPMaxBytes = 64 * 1024 };

@interface RSEPresetFile : NSObject
@property(nonatomic,copy) NSString *root;
@property(nonatomic,strong) NSFileHandle *directory;
@property(nonatomic) struct stat previous;
@property(nonatomic) BOOL exists;
@end
@implementation RSEPresetFile
@end

static BOOL rsepDirectory(RSEPresetFile *file) {
    struct stat info;
    return file.directory && !fstat(file.directory.fileDescriptor,&info) &&
        info.st_uid == geteuid() && !(info.st_mode & 0002) && (info.st_mode & 0200) &&
        rsqSame(gLocal(file.root,YES),info);
}

// An absent file is a valid empty profile. Anything malformed, replaced,
// nonlocal or read-only puts this feature into memory-only mode.
NSData *rseReadToolFile(NSString *root, int dir, id *token) {
    *token = nil;
    RSEPresetFile *file = [RSEPresetFile new];
    file.root = root;
    int held = fcntl(dir,F_DUPFD_CLOEXEC,0);
    if (held < 0) return nil;
    file.directory = [[NSFileHandle alloc] initWithFileDescriptor:held closeOnDealloc:YES];
    if (!file.directory) { close(held); return nil; }
    struct stat parent, info;
    if (fstat(dir,&parent) || parent.st_uid != geteuid() || (parent.st_mode & 0002) ||
        !rsqSame(gLocal(root,YES),parent)) return nil;
    if (fstatat(dir,rsepLeaf,&info,AT_SYMLINK_NOFOLLOW)) {
        if (errno != ENOENT) return nil;
        if (rsepDirectory(file)) *token = file;
        return [NSData data];
    }
    if (!rsqConfigFile(&info) || (info.st_mode & 0022) ||
        info.st_size < 1 || info.st_size > RSEPMaxBytes) return nil;
    int fd = gChild(dir,rsepLeaf,NO);
    if (fd < 0) return nil;
    @try {
        struct stat current;
        if (fstat(fd,&current) || current.st_dev != info.st_dev || current.st_ino != info.st_ino ||
            !rsqUnchanged(dir,rsepLeaf,&info)) return nil;
        NSMutableData *bytes = [NSMutableData dataWithLength:(NSUInteger)info.st_size];
        if (read(fd,bytes.mutableBytes,bytes.length) != info.st_size ||
            !rsqUnchanged(dir,rsepLeaf,&info) || !rsqSame(gLocal(root,YES),parent)) return nil;
        file.exists = YES;
        file.previous = info;
        if ((info.st_mode & 0200) && rsepDirectory(file)) *token = file;
        return bytes;
    } @finally { close(fd); }
}

// Serialized by the editor. No fallback paths, implicit creation of folders,
// or overwriting a file changed independently after the last read/write.
BOOL rseWriteToolFile(id token, NSData *bytes) {
    RSEPresetFile *file = token;
    if (!bytes.length || bytes.length > RSEPMaxBytes || !rsepDirectory(file)) return NO;
    int dir = file.directory.fileDescriptor;
    struct stat previous = file.previous, staged, now;
    if (!rsqUnchanged(dir,rsepLeaf,file.exists ? &previous : NULL)) return NO;
    __attribute__((objc_precise_lifetime)) NSString *temp = rsqStage(dir,bytes,&staged);
    if (!temp) return NO;
    const char *name = temp.fileSystemRepresentation;
    @try {
        if (!rsepDirectory(file) || !rsqUnchanged(dir,name,&staged) ||
            !rsqUnchanged(dir,rsepLeaf,file.exists ? &previous : NULL)) return NO;
        if (file.exists ? renameat(dir,name,dir,rsepLeaf) :
            renameatx_np(dir,name,dir,rsepLeaf,RENAME_EXCL)) return NO;
        name = NULL;
        if (fstatat(dir,rsepLeaf,&now,AT_SYMLINK_NOFOLLOW) || !rsqConfigFile(&now) ||
            now.st_dev != staged.st_dev || now.st_ino != staged.st_ino || !rsepDirectory(file)) return NO;
        file.previous = now;
        file.exists = YES;
        return YES;
    } @finally {
        if (name && rsqUnchanged(dir,name,&staged)) unlinkat(dir,name,0);
    }
}

extern void rustshot_editor_presets_install(NSString *, int);
