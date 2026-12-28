#pragma once

#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>

// Only the numeric ID crosses to the recording worker. All AppKit operations
// (including hiding, disabling and releasing the overlay) run on the main queue.
@interface EaClipRecordOverlay : NSObject
@property(nonatomic, readonly) CGWindowID windowID;
- (BOOL)prepareOnDisplay:(uint32_t)display pixels:(CGRect)selection imageSize:(CGSize)imageSize;
- (BOOL)matchesDisplay;
- (void)showControls;
- (void)deactivate;
- (void)close;
@end

SCContentFilter *rustshotMovieOverlayFilter(SCShareableContent *content, SCDisplay *display,
                                             CGWindowID windowID) API_AVAILABLE(macos(15.0));
