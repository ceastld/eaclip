// The standalone table fixture links AppKit only. In EaClip, the Rust state
// owns the preference, the QA override, and resolution of "follow system".
#pragma once
#import <Foundation/Foundation.h>
#include <stdbool.h>

#ifdef RUSTSHOT_TABLE_PREVIEW_SMOKE
static BOOL rsTableSmokeChinese = NO;
static inline BOOL rsUIIsChinese(void) {
    return rsTableSmokeChinese;
}
#else
extern bool rustshot_macos_ui_is_chinese(void);
static inline BOOL rsUIIsChinese(void) {
    return rustshot_macos_ui_is_chinese();
}
#endif

// Posted on the main thread to existing controls only.
#define RSUILanguageDidChange @"cc.alinko.rustshot.uiLanguageDidChange"

#ifdef RUSTSHOT_SMOKE
// The workspace runner changes the real Rust language while controls stay alive.
typedef bool (*RSUITestSwitch)(bool chinese);
#endif
