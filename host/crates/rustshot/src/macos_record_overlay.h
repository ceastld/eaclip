#pragma once

#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>

// A separate, nonactivating countdown panel. It never shares the annotation
// surface, which is the only app window allowed in the recording filter.
@interface EaClipRecordCountdown : NSObject
- (BOOL)showOnDisplay:(uint32_t)display pixels:(CGRect)selection imageSize:(CGSize)size
              seconds:(int)seconds target:(id)target cancel:(SEL)action;
- (void)updateSeconds:(int)seconds;
- (BOOL)matchesDisplay;
- (void)close;
#ifdef RUSTSHOT_SMOKE
- (BOOL)checkOffscreenSeconds:(int)seconds;
- (BOOL)pressCancelForTest;
#endif
@end

#ifdef RUSTSHOT_SMOKE
@interface EaClipOffscreenCountdown : EaClipRecordCountdown
@property(nonatomic) BOOL displayGone;
@end
#endif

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
