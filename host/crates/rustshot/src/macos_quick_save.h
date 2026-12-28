#pragma once
#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <stdint.h>

int rustshot_quick_save_install(const uint8_t *root, size_t len);
int rustshot_quick_save_choose(void);

// UI calls run on the main thread. Capture the folder before any asynchronous
// rendering so a later preferences change cannot redirect this request.
BOOL rsqBusy(void);
NSString *rsqDirectory(void);
NSButton *rsqRememberOption(NSSavePanel *panel);
void rsqRememberIfChecked(NSButton *option, NSURL *saved);
void rsqSavePNG(NSData *png, NSString *directory, void (^completion)(NSURL *, NSString *));
