#pragma once
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <unistd.h>

// A menu-bar application may only appear as the owner of a window. Never
// rely on a list of individual windows: more can appear after capture starts.
static inline SCRunningApplication *rustshotCaptureOwner(NSArray<SCRunningApplication *> *apps,
                                                        NSArray<SCWindow *> *windows)
    API_AVAILABLE(macos(14.0)) {
    for (SCRunningApplication *app in apps) {
        if (app.processID == getpid()) return app;
    }
    for (SCWindow *window in windows) {
        SCRunningApplication *owner = window.owningApplication;
        if (owner.processID == getpid()) return owner;
    }
    return nil;
}

static inline SCContentFilter *rustshotDisplayFilter(SCShareableContent *content, SCDisplay *screen)
    API_AVAILABLE(macos(14.0)) {
    SCRunningApplication *app = rustshotCaptureOwner(content.applications,content.windows);
    if (!app) return nil;
    return [[SCContentFilter alloc] initWithDisplay:screen
        excludingApplications:@[app] exceptingWindows:@[]];
}
