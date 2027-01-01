#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <fcntl.h>
#include <errno.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <unistd.h>

// NSLocale also respects the app-specific language preference. The caller can
// run before NSApplication starts or from a worker without an autorelease pool.
bool eaclip_macos_first_language(char *tag, size_t capacity) {
    @autoreleasepool {
        @try {
            NSString *first = NSLocale.preferredLanguages.firstObject;
            return first.length && [first getCString:tag maxLength:capacity encoding:NSUTF8StringEncoding];
        } @catch (NSException *exception) {
            return false;
        }
    }
}

static bool availableLocalEntry(const struct stat *entry, bool file) {
    if (file ? !S_ISREG(entry->st_mode) || entry->st_nlink != 1 : !S_ISDIR(entry->st_mode)) return false;
#ifdef SF_DATALESS
    if (entry->st_flags & SF_DATALESS) return false;
#endif
#ifdef UF_OFFLINE
    if (entry->st_flags & UF_OFFLINE) return false;
#endif
    return true;
}

// Walk a component at a time with the parent descriptor pinned. Explicitly
// selected favorite paths need only metadata. OCR needs a readable file.
int eaclip_open_local_child(int parent, const char *name, bool file, bool metadataOnly) {
    struct stat before, opened;
    struct statfs volume;
    int dir = parent < 0 ? AT_FDCWD : parent;
    if (fstatat(dir, name, &before, AT_SYMLINK_NOFOLLOW) != 0 ||
        !availableLocalEntry(&before, file)) return -1;
    int mode = metadataOnly ? O_EVTONLY : O_RDONLY;
    int fd = openat(dir, name, mode | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK | (file ? 0 : O_DIRECTORY));
    if (fd < 0) return -1;
    if (fstat(fd, &opened) != 0 || !availableLocalEntry(&opened, file) ||
        opened.st_dev != before.st_dev || opened.st_ino != before.st_ino ||
        fstatfs(fd, &volume) != 0 || !(volume.f_flags & MNT_LOCAL)) {
        close(fd);
        return -1;
    }
    return fd;
}

// A list chip names a local object, never a URL supplied by the clipboard.
// Keep the file reference (not a path URL) so a replacement at that path
// cannot become the document sent to the user's chosen application.
static bool ecInlineMatches(NSURL *reference, int fd, const char *name, bool directory) {
    struct stat held, current, resolved;
    if (!reference.isFileReferenceURL || fd < 0 || !name || *name != '/' ||
        fstat(fd, &held) || !availableLocalEntry(&held, !directory) ||
        (!directory && (held.st_mode & 0111)) ||
        lstat(name, &current) || current.st_dev != held.st_dev || current.st_ino != held.st_ino)
        return false;
    NSURL *url = reference.filePathURL;
    NSString *spelling = [NSString stringWithUTF8String:name];
    if (!url.isFileURL || !url.fileSystemRepresentation ||
        ![url.path.precomposedStringWithCanonicalMapping
             isEqual:spelling.precomposedStringWithCanonicalMapping] ||
        lstat(url.fileSystemRepresentation, &resolved) ||
        resolved.st_dev != held.st_dev || resolved.st_ino != held.st_ino) return false;
    return true;
}

void *eaclip_inline_file_reference(int fd, const char *name, bool directory) {
    @autoreleasepool {
        @try {
            if (!name || *name != '/' || fd < 0) return NULL;
            NSString *path = [NSString stringWithUTF8String:name];
            if (!path.length) return NULL;
            NSURL *url = [NSURL fileURLWithPath:path isDirectory:directory];
            NSURL *reference = url.fileReferenceURL;
            if (!ecInlineMatches(reference, fd, name, directory)) return NULL;
            // Finder aliases and packages can be ordinary files/directories at
            // the POSIX layer. Reject them before involving Launch Services.
            NSArray *keys = @[NSURLIsAliasFileKey, NSURLIsSymbolicLinkKey,
                              NSURLIsPackageKey, NSURLIsApplicationKey, NSURLIsHiddenKey];
            NSDictionary *values = [url resourceValuesForKeys:keys error:nil];
            for (NSString *key in keys) {
                if (![values[key] isEqual:@NO]) return NULL;
            }
            return (void *)CFBridgingRetain(reference);
        } @catch (NSException *exception) {
            return NULL;
        }
    }
}

void eaclip_inline_file_release(void *reference) {
    if (reference) CFRelease(reference);
}

bool eaclip_inline_file_open(const void *reference, int fd, const char *name) {
    @autoreleasepool {
        @try {
            NSURL *document = (__bridge NSURL *)reference;
            if (!ecInlineMatches(document, fd, name, false)) return false;
            return [NSWorkspace.sharedWorkspace openURL:document];
        } @catch (NSException *exception) {
            return false;
        }
    }
}

// History retention is stricter than an explicit Finder action. Only ENOENT
// for the final name on the startup disk counts as a missing local file.
int eaclip_history_leaf_presence(int parent, const char *leaf) {
    struct statfs volume;
    struct stat entry;
    if (parent < 0 || !leaf || !*leaf || strchr(leaf, '/') ||
        fstatfs(parent, &volume) != 0 || !(volume.f_flags & MNT_LOCAL) ||
        (strcmp(volume.f_mntonname, "/") && strcmp(volume.f_mntonname, "/System/Volumes/Data"))) return -1;
    if (fstatat(parent, leaf, &entry, AT_SYMLINK_NOFOLLOW) != 0)
        return errno == ENOENT ? 0 : -1;
    return availableLocalEntry(&entry, !S_ISDIR(entry.st_mode)) ? 1 : -1;
}

int eaclip_outbox_child(int parent, const char *leaf, bool exclusive) {
    if (parent < 0 || !leaf || !*leaf || strchr(leaf, '/') || leaf[0] == '.') return -1;
    if (mkdirat(parent, leaf, 0700) && (exclusive || errno != EEXIST)) return -1;
    return eaclip_open_local_child(parent, leaf, false, false);
}

void eaclip_discard_empty_outbox(int parent, const char *leaf, int directory) {
    struct stat current, original;
    if (parent >= 0 && leaf && !strchr(leaf, '/') &&
        fstat(directory, &original) == 0 &&
        fstatat(parent, leaf, &current, AT_SYMLINK_NOFOLLOW) == 0 &&
        current.st_dev == original.st_dev && current.st_ino == original.st_ino) {
        unlinkat(parent, leaf, AT_REMOVEDIR);
    }
}

bool eaclip_clipboard_is_main(void) {
    return [NSThread isMainThread];
}

// The root descriptor is held across publication and rollback. Never reopen
// a replacement directory by its path and never remove someone else's file.
int eaclip_favorite_image_create(int directory, const char *name) {
    if (directory < 0 || !name || !*name || strchr(name, '/')) return -1;
    return openat(directory, name, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
}

void eaclip_favorite_image_discard(int directory, const char *name, int file) {
    struct stat current, original;
    if (directory >= 0 && name && !strchr(name, '/') &&
        fstat(file, &original) == 0 &&
        fstatat(directory, name, &current, AT_SYMLINK_NOFOLLOW) == 0 &&
        current.st_dev == original.st_dev && current.st_ino == original.st_ino) {
        unlinkat(directory, name, 0);
    }
}

bool eaclip_favorite_publish_file(int directory, const char *name, int file, const char *destination) {
    struct stat current, original;
    if (directory < 0 || !name || !*name || strchr(name, '/') ||
        !destination || !*destination || strchr(destination, '/') ||
        fstat(file, &original) != 0 || !availableLocalEntry(&original, true) ||
        fstatat(directory, name, &current, AT_SYMLINK_NOFOLLOW) != 0 ||
        current.st_dev != original.st_dev || current.st_ino != original.st_ino) return false;
    return renameatx_np(directory, name, directory, destination, RENAME_EXCL) == 0;
}

void eaclip_clipboard_queue(void *context, dispatch_function_t task) {
    dispatch_async_f(dispatch_get_main_queue(), context, task);
}

typedef bool (*EaSink)(void *, uint32_t, const uint8_t *, size_t);
enum EaField {
    EaApp = 1, EaSource, EaText, EaHTML, EaPath, EaPNG, EaTIFF, EaJPEG, EaGIF, EaRTF
};

static bool sendString(void *context, EaSink emit, uint32_t field, NSString *value) {
    if (!value.length || value.length > 4 * 1024 * 1024) return false;
    NSData *data = [value dataUsingEncoding:NSUTF8StringEncoding];
    return data && emit(context, field, data.bytes, data.length);
}

void eaclip_clipboard_frontmost(void *context, EaSink emit) {
    @autoreleasepool {
        @try {
            NSRunningApplication *app = NSWorkspace.sharedWorkspace.frontmostApplication;
            sendString(context, emit, EaApp, app.localizedName);
            sendString(context, emit, EaApp, app.bundleURL.lastPathComponent.stringByDeletingPathExtension);
            sendString(context, emit, EaApp, app.executableURL.lastPathComponent);
            sendString(context, emit, EaApp, app.bundleIdentifier);
        } @catch (NSException *exception) {}
    }
}

static bool excludedTypes(NSArray<NSPasteboardType> *types, bool manual) {
    // Our own marker suppresses the automatic monitor only. The remaining
    // privacy markers apply to every item, even on an explicit user request.
    if (!manual && [types containsObject:@"cc.alinko.eaclip.internal"]) return true;
    // Shared and legacy markers documented at https://nspasteboard.org/
    for (NSString *excluded in @[
        @"org.nspasteboard.ConcealedType", @"org.nspasteboard.TransientType",
        @"org.nspasteboard.AutoGeneratedType", @"com.apple.is-remote-clipboard",
        @"de.petermaurer.TransientPasteboardType", @"com.typeit4me.clipping",
        @"Pasteboard generator type", @"com.agilebits.onepassword"
    ]) {
        if ([types containsObject:excluded]) return true;
    }
    return false;
}

static NSArray<NSPasteboardItem *> *eligibleItems(NSPasteboard *board, bool manual) {
    if (excludedTypes(board.types, manual)) return nil;
    NSArray<NSPasteboardItem *> *items = board.pasteboardItems;
    if (!items.count || items.count > 4096) return nil;
    for (NSPasteboardItem *item in items) {
        if (excludedTypes(item.types, manual)) return nil;
    }
    return items;
}

static bool includeSources(NSArray<NSPasteboardItem *> *items, void *context, EaSink emit) {
    for (NSPasteboardItem *item in items) {
        if (![item.types containsObject:@"org.nspasteboard.source"]) continue;
        NSData *source = [item dataForType:@"org.nspasteboard.source"];
        if (source.length && !emit(context, EaSource, source.bytes, source.length)) return false;
    }
    return true;
}

static bool allowed(NSPasteboard *board, void *request, EaSink emit) {
    // The Rust Release linker does not supply Clang's availability-check
    // runtime. Use Foundation and verify selector support before touching
    // the 15.4 policy. On newer systems an old SDK must fail closed.
    NSOperatingSystemVersion firstPolicyVersion = {15, 4, 0};
    if (![NSProcessInfo.processInfo isOperatingSystemAtLeastVersion:firstPolicyVersion]) return true;
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 150400
    if (![board respondsToSelector:@selector(accessBehavior)]) return false;
    // Clang does not infer availability from NSProcessInfo.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunguarded-availability-new"
    NSPasteboardAccessBehavior policy = board.accessBehavior;
    if (policy == NSPasteboardAccessBehaviorAlwaysAllow) return true;
    if (!request || (policy != NSPasteboardAccessBehaviorDefault &&
                     policy != NSPasteboardAccessBehaviorAsk)) return false;
    // Only a direct enable action may prompt. Discard this initial value;
    // temporary permission is insufficient for unattended monitoring.
    NSInteger version = board.changeCount;
    NSArray<NSPasteboardItem *> *items = eligibleItems(board, false);
    if (!includeSources(items, request, emit)) return false;
    NSPasteboardItem *item = items.firstObject;
    for (NSString *type in @[NSPasteboardTypeString, NSPasteboardTypeHTML, NSPasteboardTypeRTF]) {
        if (![item.types containsObject:type]) continue;
        if (board.changeCount == version && board.accessBehavior == policy) (void)[item dataForType:type];
        break;
    }
    return board.accessBehavior == NSPasteboardAccessBehaviorAlwaysAllow;
#pragma clang diagnostic pop
#else
    return false;
#endif
}

int64_t eaclip_clipboard_version(void *request, EaSink emit) {
    @autoreleasepool {
        @try {
            if (![NSThread isMainThread]) return -1;
            NSPasteboard *board = NSPasteboard.generalPasteboard;
            return board && allowed(board, request, emit) ? board.changeCount : -1;
        } @catch (NSException *exception) {
            return -1;
        }
    }
}

static NSString *imageType(NSPasteboardItem *item, uint32_t *field) {
    // Pick just one representation per item. GIF must not be flattened.
    NSArray *types = item.types;
    NSArray *formats = @[@"com.compuserve.gif", NSPasteboardTypePNG, NSPasteboardTypeTIFF, @"public.jpeg"];
    const uint32_t fields[] = { EaGIF, EaPNG, EaTIFF, EaJPEG };
    for (NSUInteger i = 0; i < formats.count; ++i) {
        if ([types containsObject:formats[i]]) {
            *field = fields[i];
            return formats[i];
        }
    }
    return nil;
}

// 1 = complete, 0 = skip the whole copy, -1 = pause, -2 = retry newer version.
static int32_t readItems(NSPasteboard *board, int64_t expected, void *context, EaSink emit, bool manualMedia) {
    if (board.changeCount != expected) return -2;
    NSArray<NSPasteboardItem *> *items = eligibleItems(board, manualMedia);
    if (board.changeCount != expected) return -2;
    if (!items.count || !includeSources(items, context, emit)) return 0;
    NSUInteger files = 0;
    for (NSPasteboardItem *item in items) {
        if ([item.types containsObject:NSPasteboardTypeFileURL]) ++files;
    }
    if (board.changeCount != expected) return -2;
    if (files) {
        // Finder offers image previews alongside URLs. Never fetch previews
        // or silently drop independent non-file items from a mixed batch.
        if (files != items.count || (manualMedia && files > 50)) return 0;
        for (NSPasteboardItem *item in items) {
            if (board.changeCount != expected) return -2;
            NSString *raw = [item stringForType:NSPasteboardTypeFileURL];
            if (!raw.length || raw.length > 32768) return 0;
            NSURL *url = [NSURL URLWithString:raw];
            if (!url.isFileURL || (url.host.length && ![url.host.lowercaseString isEqualToString:@"localhost"])
                || url.user || url.password || url.port || url.query || url.fragment) return 0;
            if (!sendString(context, emit, EaPath, url.path)) return 0;
        }
        return 1;
    }
    NSPasteboardItem *item = items.firstObject;
    NSArray<NSPasteboardType> *types = item.types;
    BOOL text = [types containsObject:NSPasteboardTypeString];
    BOOL html = [types containsObject:NSPasteboardTypeHTML];
    BOOL rtf = [types containsObject:NSPasteboardTypeRTF];
    // A copied image can also advertise an HTML <img> with no text.
    uint32_t field = 0;
    if (manualMedia || items.count > 1 || ((!text || (!html && !rtf)) && imageType(item, &field))) {
        if (items.count > 20) return 0;
        for (NSPasteboardItem *image in items) {
            if (!imageType(image, &field)) return 0;
        }
        for (NSPasteboardItem *image in items) {
            @autoreleasepool {
                if (board.changeCount != expected) return -2;
                NSString *type = imageType(image, &field);
                NSData *bytes = type ? [image dataForType:type] : nil;
                if (!bytes.length || !emit(context, field, bytes.bytes, bytes.length)) return 0;
            }
        }
        return 1;
    }
    bool receivedText = false, receivedHTML = false, receivedRTF = false;
    if (text) {
        NSString *body = [item stringForType:NSPasteboardTypeString];
        if (!body && !html && !rtf) return -1;
        if (body.length > 100 * 1024) return 0;
        if (body.length) receivedText = sendString(context, emit, EaText, body);
    }
    // Copy bytes only. Never load HTML or instantiate attributed strings here.
    if (board.changeCount != expected) return -2;
    if (html) {
        NSData *markup = [item dataForType:NSPasteboardTypeHTML];
        if (markup.length && markup.length <= 4 * 1024 * 1024) {
            const uint8_t *p = markup.bytes;
            BOOL utf16 = markup.length >= 2 && ((p[0] == 0xff && p[1] == 0xfe) ||
                                               (p[0] == 0xfe && p[1] == 0xff));
            if (utf16) receivedHTML = sendString(context, emit, EaHTML,
                                                 [[NSString alloc] initWithData:markup encoding:NSUTF16StringEncoding]);
            else receivedHTML = emit(context, EaHTML, markup.bytes, markup.length);
        }
    }
    if (board.changeCount != expected) return -2;
    if (rtf && (!receivedHTML || !receivedText)) {
        NSData *data = [item dataForType:NSPasteboardTypeRTF];
        if (data.length && data.length <= 4 * 1024 * 1024)
            receivedRTF = emit(context, EaRTF, data.bytes, data.length);
    }
    return receivedText || receivedHTML || receivedRTF ? 1 : 0;
}

int32_t eaclip_clipboard_read(int64_t version, void *context, EaSink emit) {
    @autoreleasepool {
        @try {
            if (![NSThread isMainThread]) return -1;
            NSPasteboard *board = NSPasteboard.generalPasteboard;
            if (!board || !allowed(board, NULL, NULL)) return -1;
            int32_t result = readItems(board, version, context, emit, false);
            if (board.changeCount != version) return -2;
            return allowed(board, NULL, NULL) ? result : -1;
        } @catch (NSException *exception) {
            return -1;
        }
    }
}

// A single foreground menu action can use a one-off grant. Neither that
// grant nor this function authorizes subsequent automatic monitoring.
static bool explicitAccess(NSPasteboard *board) {
    NSOperatingSystemVersion firstPolicyVersion = {15, 4, 0};
    if (![NSProcessInfo.processInfo isOperatingSystemAtLeastVersion:firstPolicyVersion]) return true;
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 150400
    if (![board respondsToSelector:@selector(accessBehavior)]) return false;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunguarded-availability-new"
    NSPasteboardAccessBehavior policy = board.accessBehavior;
    return policy == NSPasteboardAccessBehaviorDefault || policy == NSPasteboardAccessBehaviorAsk
        || policy == NSPasteboardAccessBehaviorAlwaysAllow;
#pragma clang diagnostic pop
#else
    return false;
#endif
}

static NSPasteboard *favoriteBoard(uint64_t scope) {
    if (!scope) return NSPasteboard.generalPasteboard;
    NSString *name = [NSString stringWithFormat:@"cc.alinko.eaclip.favorite-test.%llu",
                      (unsigned long long)scope];
    return [NSPasteboard pasteboardWithName:name];
}

int32_t eaclip_favorite_read(uint64_t scope, int64_t expected, void *context, EaSink emit) {
    @autoreleasepool {
        @try {
            if (!scope && ![NSThread isMainThread]) return -1;
            NSPasteboard *board = favoriteBoard(scope);
            if (!board || (!scope && !explicitAccess(board))) return -1;
            int32_t result = readItems(board, expected, context, emit, true);
            if (board.changeCount != expected) return -2;
            return (scope || explicitAccess(board)) ? result : -1;
        } @catch (NSException *exception) { return -1; }
    }
}

// Metadata only. A worker must not trigger a second permission prompt or
// dispatch synchronously to AppKit while holding the transaction.
bool eaclip_favorite_current(uint64_t scope, int64_t expected) {
    @autoreleasepool {
        @try {
            NSPasteboard *board = favoriteBoard(scope);
            return board && (scope || explicitAccess(board)) && board.changeCount == expected;
        } @catch (NSException *exception) { return false; }
    }
}

// An isolated board survives until the test has actually committed or rolled
// back its SQL transaction. Neither setup nor teardown can touch the user copy.
int64_t eaclip_favorite_fixture(uint64_t scope, const uint8_t *first, size_t firstSize,
                               const uint8_t *second, size_t secondSize, bool files, const char *marker) {
    if (!scope) return -1;
    @autoreleasepool {
        @try {
            NSPasteboard *board = favoriteBoard(scope);
            if (!first) { [board releaseGlobally]; return -1; }
            NSMutableArray<NSPasteboardItem *> *items = [NSMutableArray array];
            for (NSData *data in @[[NSData dataWithBytes:first length:firstSize],
                                    [NSData dataWithBytes:second length:secondSize]]) {
                if (!data.length) continue;
                NSPasteboardItem *item = [NSPasteboardItem new];
                if (![item setData:data forType:(files ? NSPasteboardTypeFileURL : NSPasteboardTypePNG)]) return -1;
                if (files && ![item setString:@"not image data" forType:NSPasteboardTypePNG]) return -1;
                [items addObject:item];
            }
            if (![items.firstObject setString:@"1" forType:@"cc.alinko.eaclip.internal"]) return -1;
            if (marker && ![items.lastObject setString:@"org.example.Source"
                                          forType:[NSString stringWithUTF8String:marker]]) return -1;
            [board clearContents];
            return [board writeObjects:items] ? board.changeCount : -1;
        } @catch (NSException *exception) { return -1; }
    }
}

// Reuse the writer fixture's private board across processes. A missing
// scope must never select the system pasteboard.
int32_t eaclip_clipboard_peer_fixture(uint64_t scope, int64_t expected, void *context, EaSink emit) {
    if (!scope || !context || !emit) return -1;
    @autoreleasepool {
        @try {
            NSString *name = [NSString stringWithFormat:@"cc.alinko.eaclip.write-test.%llu",
                              (unsigned long long)scope];
            NSPasteboard *board = [NSPasteboard pasteboardWithName:name];
            if (!board) return -1;
            int32_t result = readItems(board, expected, context, emit, false);
            return board.changeCount == expected ? result : -2;
        } @catch (NSException *exception) { return -1; }
    }
}

// Test a private, short-lived pasteboard. No general-pasteboard fallback.
int32_t eaclip_clipboard_fixture(const char *marker, bool stale, uint32_t mode,
                                 const uint8_t *bytes, size_t size, const uint8_t *secondBytes, size_t secondSize,
                                 void *context, EaSink emit) {
    @autoreleasepool {
        NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
        @try {
            NSPasteboardItem *item = [NSPasteboardItem new];
            NSMutableArray<NSPasteboardItem *> *items = [NSMutableArray arrayWithObject:item];
            if (mode == EaPath || mode == 10) {
                NSData *file = [@"file:///tmp/first%20file.txt" dataUsingEncoding:NSUTF8StringEncoding];
                if (![item setData:file forType:NSPasteboardTypeFileURL]) return -1;
                NSPasteboardItem *second = [NSPasteboardItem new];
                NSString *url = mode == 10 ? @"file://remote/path" : @"file:///tmp/%E4%B8%AD%E6%96%87.txt";
                if (![second setString:url forType:NSPasteboardTypeFileURL]) return -1;
                [items addObject:second];
            } else if (mode == 12 || mode == 13) {
                NSPasteboardType type = mode == 12 ? NSPasteboardTypeHTML : NSPasteboardTypeRTF;
                if (![item setData:[NSData dataWithBytes:bytes length:size] forType:type]) return -1;
            } else if (mode >= 14 && mode <= 16) {
                NSPasteboardItem *second = [NSPasteboardItem new];
                if (![item setData:[NSData dataWithBytes:bytes length:size] forType:NSPasteboardTypePNG] ||
                    ![second setData:[NSData dataWithBytes:secondBytes length:secondSize] forType:@"com.compuserve.gif"] ||
                    ![second setData:[NSData dataWithBytes:bytes length:size] forType:NSPasteboardTypePNG]) return -1;
                if (mode >= 15 && ![item setString:@"file:///tmp/a.png" forType:NSPasteboardTypeFileURL]) return -1;
                if (mode == 15 && ![second setString:@"file:///tmp/b.gif" forType:NSPasteboardTypeFileURL]) return -1;
                [items addObject:second];
            } else if (mode >= EaPNG && mode <= EaGIF) {
                NSArray *types = @[NSPasteboardTypePNG, NSPasteboardTypeTIFF, @"public.jpeg", @"com.compuserve.gif"];
                if (![item setData:[NSData dataWithBytes:bytes length:size] forType:types[mode - EaPNG]]) return -1;
            } else {
                NSString *body = mode == 11 ? [@"a" stringByPaddingToLength:102401 withString:@"a" startingAtIndex:0]
                                            : @"中文 🦀\nsecond line";
                if (![item setData:[body dataUsingEncoding:NSUTF8StringEncoding] forType:NSPasteboardTypeString]) return -1;
                if (mode == EaHTML && ![item setData:[@"<b>中文 🦀</b><br>second line" dataUsingEncoding:NSUTF8StringEncoding]
                                             forType:NSPasteboardTypeHTML]) return -1;
                if (mode == EaSource && ![item setString:@"org.example.Editor" forType:@"org.nspasteboard.source"]) return -1;
            }
            if (marker && ![items.lastObject setData:[NSData data] forType:[NSString stringWithUTF8String:marker]]) return -1;
            [board clearContents];
            if (![board writeObjects:items]) return -1;
            int64_t expected = board.changeCount;
            if (stale) [board clearContents];
            int32_t result = readItems(board, expected, context, emit, false);
            return board.changeCount == expected ? result : -2;
        } @catch (NSException *exception) {
            return -1;
        } @finally {
            [board releaseGlobally];
        }
    }
}
