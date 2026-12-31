#pragma once
#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <stdint.h>

int rustshot_quick_save_install(const uint8_t *root, size_t len);
int rustshot_quick_save_choose(void);
int rustshot_save_settings(void);

// Main-thread UI. Snapshot the entire profile before asynchronous rendering.
@class RSQOptions;
// A screenshot takes one action at opening. The individual output commands
// still use the latest folder, format and history policy at execution time.
typedef NS_ENUM(NSInteger, RSQFinish) {
    RSQFinishUnavailable = -1, RSQFinishCopy, RSQFinishCopySave, RSQFinishSave,
    RSQFinishPin, RSQFinishCopyPin
};
RSQFinish rsqCurrentFinish(void);
BOOL rsqBusy(void);
RSQOptions *rsqCurrent(void);
RSQOptions *rsqWithoutHistory(RSQOptions *options);
NSString *rsqQuickTitle(RSQOptions *options, BOOL showPath);
// Editor: supply a sheet parent. Pin: pass nil for a separate save panel.
// The owner is checked again before starting the write. (nil,nil) = cancelled.
void rsqSaveImageAs(NSData *png, NSWindow *parent, BOOL (^current)(void),
                    void (^completion)(NSURL *, NSString *));
void rsqSaveImageAsPolicy(NSData *png, NSWindow *parent, BOOL allowHistory, BOOL (^current)(void),
                          void (^completion)(NSURL *, NSString *));
void rsqSavePNG(NSData *png, RSQOptions *options, void (^completion)(NSURL *, NSString *));
// A rename can succeed before the destination fails its identity recheck.
// A published but unverified file must not be written a second time on retry.
void rsqSaveReport(NSData *png, RSQOptions *options, void (^completion)(NSURL *, NSString *, BOOL published));

#ifdef RUSTSHOT_SMOKE
RSQOptions *rsqCopySaveFixture(NSString *folder);
BOOL rsqSettingsSmoke(void);
BOOL rsqSaveAsSmoke(void);
#endif
