#pragma once
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <unistd.h>

// Exclude the whole process, including history, pins and future overlays that
// may appear during recording. Identify this instance by PID, so development
// and installed copies cannot accidentally impersonate each other by name.
static inline SCContentFilter *rustshotDisplayFilter(SCShareableContent *content, SCDisplay *screen)
    API_AVAILABLE(macos(14.0)) {
    for (SCRunningApplication *app in content.applications) {
        if (app.processID == getpid()) {
            return [[SCContentFilter alloc] initWithDisplay:screen
                excludingApplications:@[app] exceptingWindows:@[]];
        }
    }
    // A menu bar app can be absent from the application list. Check individual
    // window owners as well before using that display.
    NSMutableArray<SCWindow *> *ours = [NSMutableArray array];
    for (SCWindow *window in content.windows) {
        if (window.owningApplication.processID == getpid()) [ours addObject:window];
    }
    return [[SCContentFilter alloc] initWithDisplay:screen excludingWindows:ours];
}
