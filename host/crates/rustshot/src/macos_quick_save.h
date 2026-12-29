#pragma once
#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <stdint.h>

int rustshot_quick_save_install(const uint8_t *root, size_t len);
int rustshot_quick_save_choose(void);
int rustshot_save_settings(void);

// Main-thread UI. Snapshot the entire profile before asynchronous rendering.
@class RSQOptions;
BOOL rsqBusy(void);
RSQOptions *rsqCurrent(void);
NSString *rsqQuickTitle(RSQOptions *options, BOOL showPath);
// Editor: supply a sheet parent. Pin: pass nil for a separate save panel.
// The owner is checked again before starting the write. (nil,nil) = cancelled.
void rsqSaveImageAs(NSData *png, NSWindow *parent, BOOL (^current)(void),
                    void (^completion)(NSURL *, NSString *));
void rsqSavePNG(NSData *png, RSQOptions *options, void (^completion)(NSURL *, NSString *));

#ifdef RUSTSHOT_SMOKE
BOOL rsqSettingsSmoke(void);
BOOL rsqSaveAsSmoke(void);
#endif
