#pragma once
// Explicit opt-in, scoped to the active local data directory. The user's
// manual snapshot is never an input to, or a destination of, automatic resume.
static const char resumeMarker[] = "Resume.enabled";
static const char resumeFile[] = "Resume.eapins";
static const char resumeStage[] = "Resume.pending";
static const char resumeConsent[] = "EaClip resume pins v1\n";

@interface RSPinResume : NSObject
@property(nonatomic,copy) NSString *root;
@property(nonatomic) int directory, consent;
- (BOOL)current;
@end

@implementation RSPinResume
- (instancetype)init {
    if ((self = [super init])) { _directory = -1; _consent = -1; }
    return self;
}
- (BOOL)current {
    return _directory >= 0 && _consent >= 0 && sessionSameDir(_root, _directory) &&
           sessionMatches(_directory, resumeMarker, _consent);
}
- (void)dealloc {
    if (_consent >= 0) close(_consent);
    if (_directory >= 0) close(_directory);
}
@end

// A missing opt-in must not even create the PinSession folder. Keep both
// descriptors for the launch so switching directories cannot grant consent.
static RSPinResume *resumeOpen(NSString *root, BOOL enable) {
    RSPinResume *profile = [RSPinResume new];
    profile.root = root;
    int dir = sessionDirectory(root, enable);
    if (dir < 0) return nil;
    profile.directory = dir;
    const size_t length = sizeof(resumeConsent)-1;
    if (enable) {
        struct stat prior;
        if (!fstatat(dir,resumeMarker,&prior,AT_SYMLINK_NOFOLLOW) || errno != ENOENT) return nil;
        if (!sessionCheck(dir, resumeFile, YES) || !sessionCheck(dir, resumeStage, YES)) return nil;
        int fd = openat(dir,resumeMarker,O_RDWR|O_CREAT|O_EXCL|O_NOFOLLOW|O_CLOEXEC,0600);
        if (fd < 0) return nil;
        profile.consent = fd;
        if (![profile current] || !sessionWrite(fd,resumeConsent,length,NULL) || fsync(fd) ||
            ![profile current]) {
            if (sessionMatches(dir,resumeMarker,fd)) unlinkat(dir,resumeMarker,0);
            return nil;
        }
        fsync(dir);
    } else {
        profile.consent = gChild(dir,resumeMarker,NO);
        char actual[sizeof(resumeConsent)] = {0};
        if (![profile current] || pread(profile.consent,actual,sizeof(actual),0) != (ssize_t)length ||
            memcmp(actual,resumeConsent,length)) return nil;
    }
    return profile;
}

static BOOL resumeDisable(RSPinResume *profile) {
    if (![profile current]) return NO;
    int dir = profile.directory;
    if (unlinkat(dir,resumeMarker,0)) return NO;
    BOOL cleared = sessionCheck(dir,resumeFile,YES);
    if (!sessionCheck(dir,resumeStage,YES)) cleared = NO;
    fsync(dir);
    return cleared;
}

// Access these fields only on the main queue. A failed or empty launch
// cannot be retried by a second install callback during the same process.
static NSString *resumeRoot;
static RSPinResume *resumeProfile;
static uint64_t resumeSerial;
@class RSPinExit;
static RSPinExit *resumePending;

static NSString *resumePath(const uint8_t *bytes, size_t length) {
    if (!bytes || !length || length > 4096 || memchr(bytes,0,length)) return nil;
    NSString *path = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
    return gPathOK(path) ? path : nil;
}

static void resumeLaunch(RSPinShelf *owner, RSPinResume *profile) {
    struct stat st;
    int dir = profile.directory;
    if (!sessionCheck(dir,resumeStage,YES))
        [owner report:label(@"无法清除上次退出留下的贴图临时文件，请检查 PinSession。",
                            @"Could not remove a temporary file left by the last exit. Check PinSession.")];
    if (fstatat(dir,resumeFile,&st,AT_SYMLINK_NOFOLLOW) && errno == ENOENT) return;
    NSUInteger ticket = ++owner.latestTicket, generation = owner.generation;
    owner.batchActive = YES;
    ++owner.pending;
    ++pendingPinEdits;
    dispatch_async(pinDecoder(), ^{
        @autoreleasepool {
            NSArray<RSSessionPin *> *ready = nil;
            @try {
                if ([profile current])
                    ready = sessionLoadNamed(profile.root,resumeFile,YES,MaxPins,MaxResident);
            } @catch (NSException *exception) {}
            dispatch_async(dispatch_get_main_queue(), ^{
                @try {
                    if (generation != owner.generation || owner.recent.terminating ||
                        profile != resumeProfile || owner.confirming) return;
                    if (![profile current] || !sessionPublish(owner,ready,ticket,generation))
                        [owner report:label(@"未能恢复上次退出时的贴图。手动快照不受影响。",
                                            @"Could not restore pins from the last exit. The manual snapshot is unchanged.")];
                } @catch (NSException *exception) {
                    [owner report:label(@"贴图恢复中断。",@"Pin restore was interrupted.")];
                } @finally {
                    --owner.pending;
                    --pendingPinEdits;
                    owner.batchActive = NO;
                    [owner refresh];
                }
            });
        }
    });
}

// The settings action never triggers a restore. Newly enabled sessions start
// empty, and disabling invalidates consent before retiring any saved bytes.
static void resumeAsk(RSPinShelf *owner, NSString *root) {
    [owner showManager:nil];
    NSAlert *alert = [NSAlert new];
    BOOL disable = resumeProfile != nil;
    alert.messageText = disable
        ? label(@"关闭启动时恢复贴图？",@"Turn off pin restore at startup?")
        : label(@"退出时保存贴图，下次启动恢复？",@"Save pins when quitting and restore them on next launch?");
    alert.informativeText = disable
        ? label(@"将删除本机自动恢复文件。当前贴图和手动快照不变。",
                @"Deletes the automatic recovery file. Open pins and manual snapshots are unchanged.")
        : label(@"每次正常退出时，所有打开的贴图（包括隐藏贴图）、标题及布局会以未加密文件保存在本机。下次启动读取一次后删除。请先完成隐私打码。手动快照独立保存。",
                @"Each normal quit saves every open pin, including hidden pins, its title and layout in an unencrypted local file. The next launch consumes the file once. Finish redactions first. Manual snapshots are separate.");
    [alert addButtonWithTitle:label(@"取消",@"Cancel")];
    [alert addButtonWithTitle:disable ? label(@"关闭并清除",@"Turn Off and Clear") : label(@"开启",@"Turn On")];
    owner.confirming = YES;
    ++pendingPinEdits;
    [alert beginSheetModalForWindow:owner.manager completionHandler:^(NSModalResponse result) {
        owner.confirming = NO;
        --pendingPinEdits;
        if (result != NSAlertSecondButtonReturn || owner.recent.terminating) return;
        @try {
            BOOL ok;
            if (disable) {
                ok = resumeDisable(resumeProfile);
                if (![resumeProfile current]) resumeProfile = nil;
            } else {
                resumeProfile = resumeOpen(root,YES);
                ok = resumeProfile != nil;
            }
            NSString *message = ok ? (disable
                ? label(@"启动时恢复已关闭，自动恢复文件已清除。",@"Startup restore disabled. Automatic recovery cleared.")
                : label(@"启动时恢复已开启。退出前请完成所有贴图操作。",@"Startup restore enabled. Finish pin edits before quitting."))
                : label(@"无法完成更改。请检查本机 PinSession 文件夹及其权限，里面可能仍有未加密的贴图。",
                        @"Could not complete the change. Check permissions on PinSession. It may still contain unencrypted pins.");
            sessionNotice(owner,message,ok);
        } @catch (NSException *exception) {
            [owner report:label(@"无法更改贴图恢复设置。",@"Could not change startup restore settings.")];
        }
    }];
}

int rustshot_macos_pin_resume(bool configure, const uint8_t *bytes, size_t length) {
    if (!NSThread.isMainThread) return PinMainThread;
    @autoreleasepool {
        NSString *root = resumePath(bytes,length);
        if (!root) return PinUnavailable;
        if (resumeRoot && ![root isEqual:resumeRoot]) return PinUnavailable;
        if (!configure && resumeRoot) return PinOK;
        RSPinShelf *owner = shelf();
        if (owner.recent.terminating) return PinUnavailable;
        if (configure && (!resumeRoot || owner.confirming || owner.pending || pendingPinEdits || resumePending ||
                          owner.manager.attachedSheet)) return PinLimit;
        @try {
            if (configure) {
                resumeAsk(owner,root);
            } else {
                resumeRoot = root;
                resumeProfile = resumeOpen(root,NO);
                if (resumeProfile) resumeLaunch(owner,resumeProfile);
            }
            return PinOK;
        } @catch (NSException *exception) {
            if (configure && owner.confirming) { owner.confirming = NO; --pendingPinEdits; }
            return PinUnavailable;
        }
    }
}

// Hold the exact deck across a background encode and any remaining host
// shutdown barriers. Only the final, synchronous quit callback can publish.
@interface RSPinExit : NSObject {
    struct stat written;
}
@property(nonatomic,strong) RSPinResume *profile;
@property(nonatomic,copy) NSArray<RSPinPanel *> *panels;
@property(nonatomic,copy) NSArray<NSNumber *> *epochs;
@property(nonatomic,copy) NSArray<RSSessionPin *> *pins;
@property(nonatomic) NSUInteger generation;
@property(nonatomic) uint64_t token;
@property(nonatomic) int fd;
- (BOOL)write;
- (BOOL)matches:(RSPinShelf *)owner;
- (BOOL)publish;
- (void)discard;
@end

static BOOL resumeIdle(RSPinShelf *owner) {
    return !owner.confirming && !owner.pending && !owner.batchActive && !pendingPinEdits &&
           !owner.recent.terminating && !owner.recent.restoring && !owner.manager.attachedSheet;
}

@implementation RSPinExit
- (instancetype)init {
    if ((self = [super init])) _fd = -1;
    return self;
}
- (BOOL)write {
    if (![_profile current]) return NO;
    int dir = _profile.directory;
    if (!sessionCheck(dir,resumeFile,YES) || !sessionCheck(dir,resumeStage,YES)) return NO;
    if (!_pins.count) return YES;
    _fd = openat(dir,resumeStage,O_CREAT|O_EXCL|O_WRONLY|O_CLOEXEC|O_NOFOLLOW,0600);
    return _fd >= 0 && sessionMatches(dir,resumeStage,_fd) && sessionEncode(_fd,_pins,ResumeMagic) &&
           !fsync(_fd) && [_profile current] && sessionMatches(dir,resumeStage,_fd) && !fstat(_fd,&written);
}
- (BOOL)matches:(RSPinShelf *)owner {
    if (!resumeIdle(owner) || owner.generation != _generation ||
        ![owner.pins isEqualToArray:_panels] || (_pins && _panels.count != _pins.count)) return NO;
    for (NSUInteger i=0; i<_panels.count; ++i) {
        RSPinPanel *panel = _panels[i];
        if (_epochs[i].unsignedIntegerValue != panel.contentEpoch) return NO;
        if (!_pins) continue;
        RSSessionPin *pin = sessionCaptureOne(panel);
        if (!pin || (pin.text && ![pin.text isEqual:_pins[i].text])) return NO;
        if (pin.titleAbove != _pins[i].titleAbove || ![(pin.pinTitle ?: @"") isEqual:(_pins[i].pinTitle ?: @"")])
            return NO;
        RSSessionLayout a = pin.layout, b = _pins[i].layout;
        if (memcmp(&a,&b,sizeof(a))) return NO;
    }
    return YES;
}
- (BOOL)publish {
    if (!_pins) {
        // Explicit "quit without saving": refuse to publish anything. The
        // launch file has already been consumed, even after a failed decode.
        if ([_profile current]) {
            sessionCheck(_profile.directory,resumeFile,YES);
            sessionCheck(_profile.directory,resumeStage,YES);
            fsync(_profile.directory);
        }
        return YES;
    }
    if (![_profile current]) return NO;
    int dir = _profile.directory;
    if (!_pins.count) return sessionCheck(dir,resumeFile,YES);
    struct stat now;
    if (_fd < 0 || !sessionMatches(dir,resumeStage,_fd) || fstat(_fd,&now) ||
        now.st_size != written.st_size || now.st_mtimespec.tv_sec != written.st_mtimespec.tv_sec ||
        now.st_mtimespec.tv_nsec != written.st_mtimespec.tv_nsec ||
        now.st_ctimespec.tv_sec != written.st_ctimespec.tv_sec ||
        now.st_ctimespec.tv_nsec != written.st_ctimespec.tv_nsec ||
        renameatx_np(dir,resumeStage,dir,resumeFile,RENAME_EXCL)) return NO;
    fsync(dir);
    close(_fd);
    _fd = -1;
    return YES;
}
- (void)discard {
    if (_fd < 0) return;
    int dir = _profile.directory;
    if (sessionMatches(dir,resumeStage,_fd)) unlinkat(dir,resumeStage,0);
    close(_fd);
    _fd = -1;
}
- (void)dealloc { [self discard]; }
@end

static RSPinExit *resumeCapture(RSPinShelf *owner, RSPinResume *profile, BOOL skip) {
    if (!resumeIdle(owner)) return nil;
    RSPinExit *job = [RSPinExit new];
    job.profile = profile;
    job.generation = owner.generation;
    job.panels = owner.pins.copy;
    NSMutableArray *epochs = [NSMutableArray arrayWithCapacity:job.panels.count];
    for (RSPinPanel *panel in job.panels) [epochs addObject:@(panel.contentEpoch)];
    job.epochs = epochs;
    if (skip) return job;
    job.pins = sessionCapture(owner);
    if (!job.pins || ![job matches:owner]) return nil;
    return job;
}

typedef void (*RSPinExitReply)(void *, int, uint64_t);

// Never surface the pin manager and its hidden thumbnails just to ask
// whether to quit. Present outside GPUI's update borrow; Cancel is default.
static void resumeOfferSkip(RSPinShelf *owner, void *context, RSPinExitReply reply) {
    if (!resumeIdle(owner)) { reply(context,PinLimit,0); return; }
    owner.confirming = YES;
    ++pendingPinEdits;
    dispatch_async(dispatch_get_main_queue(), ^{
        BOOL skip = NO;
        @try {
            NSAlert *alert = [NSAlert new];
            alert.messageText = label(@"无法自动保存贴图，仍要退出吗？",
                                      @"Pins could not be saved. Quit anyway?");
            alert.informativeText = label(@"请检查贴图编辑、隐私打码或磁盘空间。本次不保存将丢失所有打开的贴图，包括隐藏贴图。手动快照和启动恢复设置不变。",
                @"Check pin tools, redactions or disk space. Quitting without saving loses all open pins, including hidden ones. The manual snapshot and startup setting stay unchanged.");
            [alert addButtonWithTitle:label(@"取消",@"Cancel")];
            [alert addButtonWithTitle:label(@"本次不保存并退出",@"Quit Without Saving This Time")];
            if (!owner.recent.terminating) skip = [alert runModal] == NSAlertSecondButtonReturn;
        } @catch (NSException *exception) {}
        @finally { --pendingPinEdits; owner.confirming = NO; }
        if (skip) {
            @try {
                resumePending = resumeCapture(owner,resumeProfile,YES);
                resumePending.token = ++resumeSerial;
            } @catch (NSException *exception) { resumePending = nil; }
        }
        reply(context,resumePending ? PinOK : PinLimit,resumePending.token);
    });
}

// Zero means opt-out or a non-interactive run with no installed profile.
// A successful queue submission hands off exactly one reply to the main queue.
int rustshot_macos_pin_prepare_exit(void *context, RSPinExitReply reply) {
    if (!NSThread.isMainThread) return PinMainThread;
    if (!reply) return PinInvalid;
    if (!resumeProfile) { reply(context,PinOK,0); return PinOK; }
    if (resumePending) return PinLimit;
    @autoreleasepool {
        RSPinShelf *owner = shelf();
        RSPinExit *job = nil;
        @try { job = resumeCapture(owner,resumeProfile,NO); }
        @catch (NSException *exception) { return PinUnavailable; }
        if (!job) { resumeOfferSkip(owner,context,reply); return PinOK; }
        job.token = ++resumeSerial;
        resumePending = job;
        ++pendingPinEdits;
        dispatch_async(pinDecoder(), ^{
            @autoreleasepool {
                BOOL saved = NO;
                @try { saved = [job write]; } @catch (NSException *exception) {}
                dispatch_async(dispatch_get_main_queue(), ^{
                    --pendingPinEdits;
                    if (!saved) {
                        [job discard];
                        resumePending = nil;
                        resumeOfferSkip(owner,context,reply);
                        return;
                    }
                    reply(context,PinOK,job.token);
                });
            }
        });
        return PinOK;
    }
}

static void resumeDiscard(uint64_t token) {
    if (resumePending && resumePending.token == token) {
        [resumePending discard];
        resumePending = nil;
    }
}

void rustshot_macos_pin_abort_exit(uint64_t token) {
    if (!token) return;
    if (NSThread.isMainThread) resumeDiscard(token);
    else dispatch_async(dispatch_get_main_queue(), ^{ resumeDiscard(token); });
}

int rustshot_macos_pin_finish_exit(uint64_t token, const uint8_t *bytes, size_t length) {
    if (!NSThread.isMainThread) return PinMainThread;
    if (!token) return resumeProfile ? PinLimit : PinOK;
    RSPinExit *job = resumePending;
    if (!job || token != job.token) return PinUnavailable;
    @try {
        if (job.profile != resumeProfile || ![resumeRoot isEqual:resumePath(bytes,length)] ||
            ![job matches:shelf()]) return PinLimit;
        return [job publish] ? PinOK : PinUnavailable;
    } @catch (NSException *exception) { return PinUnavailable; }
    @finally { resumeDiscard(token); }
}

// Private, disposable storage only. No main-thread dependency, defaults,
// system pasteboard, actual app data root or live pin shelf in this fixture.
int rustshot_macos_pin_test_resume(bool guardrails) {
    @autoreleasepool {
        char path[] = "/private/tmp/eaclip-resume-XXXXXX";
        if (!mkdtemp(path)) return 1;
        NSString *root = [NSString stringWithUTF8String:path];
        int parent = gLocal(root,YES), dir = -1;
        @try {
            if (parent < 0 || resumeOpen(root,NO) || !faccessat(parent,sessionFolder,F_OK,0)) return 2;
            RSSessionPin *text = [RSSessionPin new];
            text.text = @"manual";
            text.layout = (RSSessionLayout){SessionText|SessionHidden,2,0,0,-45,55,1,.8,1};
            if (!sessionSave(root,@[text]) || resumeOpen(root,NO)) return 3;
            dir = sessionDirectory(root,NO);
            RSPinResume *profile = resumeOpen(root,YES);
            if (dir < 0 || !profile || !resumeOpen(root,NO) || resumeOpen(root,YES)) return 4;
            RSPinExit *job = [RSPinExit new];
            job.profile = profile;
            text.text = @"next launch";
            text.pinTitle = @"待办";
            job.pins = @[text];
            if (![job write] || !faccessat(dir,resumeFile,F_OK,0)) return 5;
            [job discard];
            if (!faccessat(dir,resumeStage,F_OK,0) || ![job write] || ![job publish]) return 6;
            if (!guardrails) {
                NSArray<RSSessionPin *> *restored = sessionLoadNamed(root,resumeFile,YES,MaxPins,MaxResident);
                if (restored.count != 1 || ![restored[0].text isEqual:@"next launch"] ||
                    ![restored[0].pinTitle isEqual:@"待办"] || restored[0].titleAbove ||
                    restored[0].layout.flags != (SessionText|SessionHidden) ||
                    sessionLoadNamed(root,resumeFile,YES,MaxPins,MaxResident)) return 7;
                if (![job write] || ![job publish]) return 8;
                job.pins = @[];
                if (![job write] || ![job publish] || !faccessat(dir,resumeFile,F_OK,0)) return 9;
                job.pins = @[text];
                if (![job write] || ![job publish]) return 10;
                job.pins = nil; // the user explicitly chose to skip this exit
                if (![job publish] || !faccessat(dir,resumeFile,F_OK,0) || !resumeOpen(root,NO)) return 11;
                job.pins = @[text];
                if (![job write] || ![job publish] || !resumeDisable(profile) || resumeOpen(root,NO) ||
                    !faccessat(dir,resumeFile,F_OK,0)) return 12;
            } else {
                int fd = openat(dir,resumeFile,O_WRONLY|O_TRUNC|O_CLOEXEC|O_NOFOLLOW);
                if (fd < 0) return 13;
                close(fd);
                if (sessionLoadNamed(root,resumeFile,YES,MaxPins,MaxResident) ||
                    !faccessat(dir,resumeFile,F_OK,0)) return 14;
                if (![job write] || ftruncate(job.fd,0) || [job publish]) return 22;
                [job discard];
                if (symlinkat(sessionFile,dir,resumeStage) || [job write] || unlinkat(dir,resumeStage,0)) return 15;
                if (![job write] || unlinkat(dir,resumeStage,0) ||
                    symlinkat(sessionFile,dir,resumeStage) || [job publish]) return 16;
                [job discard];
                if (unlinkat(dir,resumeStage,0) || ![job write] || !resumeDisable(profile) ||
                    [job publish] || [profile current]) return 17;
                [job discard];
                if (!resumeOpen(root,YES) || [profile current] || [job write]) return 18;
                if (symlinkat(sessionFile,dir,resumeFile) ||
                    sessionLoadNamed(root,resumeFile,YES,MaxPins,MaxResident)) return 19;
            }
            NSArray<RSSessionPin *> *manual = sessionLoad(root,MaxPins,MaxResident);
            return manual.count == 1 && [manual[0].text isEqual:@"manual"] ? 0 : 20;
        } @catch (NSException *exception) { return 21; }
        @finally {
            if (dir >= 0) {
                unlinkat(dir,resumeMarker,0);
                unlinkat(dir,resumeStage,0);
                unlinkat(dir,resumeFile,0);
                unlinkat(dir,sessionStage,0);
                unlinkat(dir,sessionFile,0);
                close(dir);
            }
            if (parent >= 0) {
                unlinkat(parent,sessionFolder,AT_REMOVEDIR);
                close(parent);
            }
            rmdir(path);
        }
    }
}

#ifdef RUSTSHOT_SMOKE
// Real AppKit shelf, always hidden. No files, user defaults or permissions.
static int pinResumeSmoke(void) {
    RSPinShelf *owner = [RSPinShelf new];
    RSSessionPin *item = [RSSessionPin new];
    item.text = @"offscreen";
    item.pinTitle = @"隐藏标题";
    item.titleAbove = YES;
    item.layout = (RSSessionLayout){SessionText|SessionHidden|SessionLocked|SessionThrough,
        3,UINT32_MAX,0,-100000,100000,1,.7,1};
    @try {
        if (sessionPublish(owner,@[item],1,owner.generation+1) || owner.pins.count) return 81;
        NSScreen *screen = sessionScreen(item.layout);
        BOOL restored = sessionPublish(owner,@[item],1,owner.generation);
        if (!screen || NSIsEmptyRect(screen.visibleFrame)) return restored || owner.pins.count ? 82 : 0;
        RSPinPanel *panel = owner.pins.firstObject;
        if (!restored || owner.pins.count != 1 || panel.visible || !panel.locked ||
            !panel.ignoresMouseEvents || panel.pinGroup != 3 || panel.titleUI.strip ||
            !panel.titleUI.above || ![panel.titleUI.value isEqual:item.pinTitle] ||
            !NSContainsRect(screen.visibleFrame,panel.frame)) return 83;
        RSPinExit *job = resumeCapture(owner,nil,NO);
        if (!job || ![job matches:owner]) return 84;
        panel.titleUI.value = @"new";
        if ([job matches:owner]) return 92;
        panel.titleUI.value = item.pinTitle;
        panel.alphaValue = .6;
        if ([job matches:owner]) return 85;
        job = resumeCapture(owner,nil,NO);
        ++panel.contentEpoch;
        if (!job || [job matches:owner]) return 86;
        panel.working = YES;
        if (resumeCapture(owner,nil,NO)) return 87;
        panel.working = NO;
        panel.history = pinProtectHistory(nil);
        if (resumeCapture(owner,nil,NO) || !resumeCapture(owner,nil,YES)) return 88;
        panel.history = nil;
        ++owner.pending;
        if (resumeCapture(owner,nil,NO)) return 89;
        --owner.pending;
        job = resumeCapture(owner,nil,NO);
        [owner.pins removeAllObjects];
        [panel close];
        if (!job || [job matches:owner]) return 90;
        job = resumeCapture(owner,nil,NO);
        if (!job || !job.pins || job.pins.count || ![job matches:owner]) return 91;
        return 0;
    } @finally {
        for (RSPinPanel *panel in owner.pins.copy) [panel close];
        [owner.pins removeAllObjects];
    }
}
#endif
