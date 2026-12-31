// The Rust state owns the preference, the QA override, and "follow system".
#pragma once
#import <Foundation/Foundation.h>
#include <stdbool.h>

extern bool rustshot_macos_ui_is_chinese(void);
static inline BOOL rsUIIsChinese(void) {
    return rustshot_macos_ui_is_chinese();
}

// Posted on the main thread to existing controls only.
#define RSUILanguageDidChange @"cc.alinko.rustshot.uiLanguageDidChange"

#ifdef RUSTSHOT_SMOKE
// The workspace runner changes the real Rust language while controls stay alive.
typedef bool (*RSUITestSwitch)(bool chinese);
#endif
