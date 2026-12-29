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
BOOL rsqKeepHistory(void);
// Worker only, after the Save As panel's atomic write has succeeded.
void rsqIndexSaved(NSURL *url, NSData *expected);
NSButton *rsqRememberOption(NSSavePanel *panel);
void rsqRememberIfChecked(NSButton *option, NSURL *saved);
void rsqSavePNG(NSData *png, RSQOptions *options, void (^completion)(NSURL *, NSString *));

#ifdef RUSTSHOT_SMOKE
BOOL rsqSettingsSmoke(void);
#endif
