#pragma once
// Private to macos_quick_save.m. The application installs exactly one
// verified profile root. Recording preferences never share the editor token.
static const char rsrLeaf[] = "RustShotRecording.json";
enum { RSRMaxBytes = 4096 };
static id rsrRecordFile;
static BOOL rsrInstalled;

extern bool rustshot_record_defaults_install(const uint8_t *, size_t, bool);

static void rsrInstallRecordingDefaults(NSString *root, int dir) {
    if (rsrInstalled || !NSThread.isMainThread) return;
    rsrInstalled = YES;
    @try {
        id token = nil;
        NSData *bytes = rsqReadPrivateFile(root,dir,rsrLeaf,RSRMaxBytes,&token);
        if (!bytes) return;
        // The Rust OnceLock publishes this token with the initial snapshot.
        // Malformed and future schemas can never replace an existing file.
        rsrRecordFile = token;
        if (!rustshot_record_defaults_install(bytes.bytes,bytes.length,token != nil)) rsrRecordFile = nil;
    } @catch (NSException *error) { rsrRecordFile = nil; }
}

// The Rust writer lock serializes this token independently of tool presets
// and the quick-save queue. Never block the AppKit event loop on a write.
bool rustshot_record_defaults_write(const uint8_t *bytes, size_t len) {
    if (NSThread.isMainThread || !bytes || !len || len > RSRMaxBytes) return false;
    @autoreleasepool {
        @try {
            return rsqWritePrivateFile(rsrRecordFile,rsrLeaf,[NSData dataWithBytes:bytes length:len]);
        } @catch (NSException *error) { return false; }
    }
}

// Exercise the same storage primitives in a private temporary directory,
// without installing a profile or touching the live app's preferences.
int rustshot_record_defaults_storage_test(const uint8_t *bytes, size_t len) {
    if (!bytes || !len || len > RSRMaxBytes) return 1;
    @autoreleasepool {
        char folder[] = "/private/tmp/eaclip-record-options-XXXXXX";
        if (!mkdtemp(folder)) return 2;
        NSString *root = [NSString stringWithUTF8String:folder];
        int dir = gLocal(root,YES);
        @try {
            if (dir < 0) return 3;
            NSData *data = [NSData dataWithBytes:bytes length:len];
            NSData *tool = [@"{\"version\":1,\"tools\":{}}" dataUsingEncoding:NSUTF8StringEncoding];
            id record = nil, editor = nil, latest = nil;
            NSData *empty = rsqReadPrivateFile(root,dir,rsrLeaf,RSRMaxBytes,&record);
            if (!empty || empty.length || !record || !rseReadToolFile(root,dir,&editor) || !editor) return 4;
            struct stat info;
            if (!fstatat(dir,rsrLeaf,&info,AT_SYMLINK_NOFOLLOW) || errno != ENOENT ||
                rseWriteToolFile(record,tool) || rsqWritePrivateFile(editor,rsrLeaf,data)) return 5;
            if (!rseWriteToolFile(editor,tool) || !rsqWritePrivateFile(record,rsrLeaf,data) ||
                fstatat(dir,rsrLeaf,&info,AT_SYMLINK_NOFOLLOW) || (info.st_mode & 0077) ||
                ![rsqReadPrivateFile(root,dir,rsrLeaf,RSRMaxBytes,&latest) isEqual:data] || !latest) return 6;
            // An equivalent replacement also retires the old descriptor token.
            if (!rsqWritePrivateFile(latest,rsrLeaf,data) || rsqWritePrivateFile(record,rsrLeaf,data) ||
                !rseWriteToolFile(editor,tool) || ![rseReadToolFile(root,dir,&editor) isEqual:tool]) return 7;
            if (rsqWritePrivateFile(latest,rsrLeaf,[NSMutableData dataWithLength:RSRMaxBytes+1]) ||
                ![rsqReadPrivateFile(root,dir,rsrLeaf,RSRMaxBytes,&record) isEqual:data]) return 8;
            if (fchmodat(dir,rsrLeaf,0400,0) ||
                ![rsqReadPrivateFile(root,dir,rsrLeaf,RSRMaxBytes,&latest) isEqual:data] ||
                latest || rsqWritePrivateFile(record,rsrLeaf,data)) return 9;
            if (unlinkat(dir,rsrLeaf,0) || symlinkat(rsepLeaf,dir,rsrLeaf) ||
                rsqReadPrivateFile(root,dir,rsrLeaf,RSRMaxBytes,&latest) || latest ||
                rsqWritePrivateFile(record,rsrLeaf,data) ||
                ![rseReadToolFile(root,dir,&editor) isEqual:tool]) return 10;
            if (unlinkat(dir,rsrLeaf,0) || linkat(dir,rsepLeaf,dir,rsrLeaf,0) ||
                rsqReadPrivateFile(root,dir,rsrLeaf,RSRMaxBytes,&latest) || latest) return 11;
            return 0;
        } @catch (NSException *error) { return 12; }
        @finally {
            if (dir >= 0) {
                unlinkat(dir,rsrLeaf,0);
                unlinkat(dir,rsepLeaf,0);
                close(dir);
            }
            rmdir(folder);
        }
    }
}
