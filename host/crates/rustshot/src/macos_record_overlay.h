#pragma once

#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>

// Routed only by the current recording window's responder chain.
typedef NS_ENUM(NSInteger, EaClipRecordKey) { RSRecordF9, RSRecordF10 };
@protocol EaClipRecordKeyTarget <NSObject>
- (BOOL)recordKey:(EaClipRecordKey)key inWindow:(NSWindow *)window;
@end

@interface EaClipRecordAccessory : NSView
@property(nonatomic, weak) id<EaClipRecordKeyTarget> recordTarget;
- (void)focusOptions:(id)sender;
@end

@interface EaClipRecordPanel : NSPanel
@property(nonatomic, weak) id<EaClipRecordKeyTarget> recordTarget;
@end

@interface EaClipRecordBar : EaClipRecordPanel
- (instancetype)initForRecording:(id<EaClipRecordKeyTarget>)target;
- (void)showOnDisplay:(uint32_t)display pixels:(CGRect)selection imageSize:(CGSize)size;
- (void)updatePaused:(BOOL)paused pauseEnabled:(BOOL)canPause stopEnabled:(BOOL)canStop;
#ifdef RUSTSHOT_SMOKE
- (BOOL)checkOffscreenPaused:(BOOL)paused enabled:(BOOL)enabled;
#endif
@end

// A separate, nonactivating countdown panel. It never shares the annotation
// surface, which is the only app window allowed in the recording filter.
@interface EaClipRecordCountdown : NSObject
@property(nonatomic, readonly) NSWindow *window;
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
@property(nonatomic, weak) id<EaClipRecordKeyTarget> recordTarget;
- (BOOL)acceptsRecordKeyInWindow:(NSWindow *)window;
#ifdef RUSTSHOT_SMOKE
- (NSWindow *)offscreenInputWithDraft:(BOOL)draft;
#endif
- (BOOL)prepareOnDisplay:(uint32_t)display pixels:(CGRect)selection imageSize:(CGSize)imageSize;
- (BOOL)matchesDisplay;
- (void)showControls;
- (void)deactivate;
- (void)close;
@end

#ifdef RUSTSHOT_SMOKE
@interface EaClipOffscreenRecordOverlay : EaClipRecordOverlay
@property(nonatomic) BOOL changedScale;
@property(nonatomic, readonly) NSUInteger displayReads;
@end

BOOL rustshotTestRecordKey(NSWindow *window, unsigned short code, NSEventModifierFlags flags,
                           BOOL repeat, BOOL focused, NSResponder *responder);
#endif

SCContentFilter *rustshotMovieOverlayFilter(SCShareableContent *content, SCDisplay *display,
                                             CGWindowID windowID) API_AVAILABLE(macos(15.0));
