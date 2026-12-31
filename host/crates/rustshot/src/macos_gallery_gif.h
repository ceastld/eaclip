#pragma once
#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <sys/stat.h>

// The gallery owns path validation. A retained lease keeps the private,
// descriptor-backed resource loader alive for an AVURLAsset.
NSDictionary *rsgVideoEntry(NSURL *url);
NSDictionary *rsgPinnedVideo(const uint8_t *path, size_t len, int pinned);
AVURLAsset *rsgVideoAsset(NSDictionary *entry, id *lease);
BOOL rsgVideoCurrent(NSDictionary *entry);
NSFileHandle *rsgHoldMovie(NSDictionary *entry);
BOOL rsgHeldMovieCurrent(NSDictionary *entry, NSFileHandle *file);
AVURLAsset *rsgPlaybackAsset(NSDictionary *entry, NSFileHandle *file, id *lease);
BOOL rsgOpenMovie(NSDictionary *entry, BOOL saveCopy);
// A gallery worker opened these assets from a verified local file handle.
BOOL rsgOpenHeldMovie(NSDictionary *entry, NSFileHandle *file, AVURLAsset *asset, id lease, BOOL saveCopy);
BOOL rsgOpenHeldGIF(NSDictionary *entry, AVURLAsset *asset, id lease);
// A recording recipe lives only in the preview opened by a successful save.
// The recorder rechecks the preview's file lease after the user confirms.
typedef BOOL (^RSGRecordingCurrent)(void);
typedef NSString *(^RSGRecordAgain)(RSGRecordingCurrent current);
void rsgPreviewRecording(NSURL *url, struct stat published, RSGRecordAgain again);
void rsgRetireRecordAgain(void);
void rsgPauseMovie(void);
BOOL rsgMovieBusy(void);
BOOL rsgOpenGIF(NSDictionary *entry);
BOOL rsgGIFBusy(void);
// One full opaque sRGB canvas at a time. All callbacks are synchronous on
// the exporting worker. A zero progress value is a cancellation check.
typedef struct { uint32_t width, height, frames, colors, step, duration; } RSGifSpec;
typedef bool (^RSGifReader)(uint32_t index, uint8_t *rgba);
typedef bool (^RSGifCheck)(uint32_t completed);
bool rsgWriteGIF(int fd, RSGifSpec spec, RSGifReader readFrame, RSGifCheck check);
bool rsgDrawGIF(RSGifSpec spec, uint8_t *rgba, CGImageRef frame, CGRect rect);
NSPopUpButton *rsgGIFColorPicker(NSRect frame, NSString *label);
// The recorder owns a separate, cancellable export. No gallery browser,
// playback window or catalog entry is needed for its private input.
enum { RSGRecordSeconds = 30, RSGRecordFPS = 10, RSGRecordSide = 960 };
@interface RSGifJob : NSObject
@property(atomic, readonly) BOOL cancelled;
- (void)cancel;
@end
NSString *rsgExportRecordingGIF(RSGifJob *job, NSURL *source, struct stat expected,
                                NSURL *target, struct stat folder, uint32_t colors, struct stat *published,
                                void (^progress)(uint32_t, uint32_t));
typedef NS_ENUM(NSInteger, GalleryCopyResult) { GCopyDone, GCopyChanged, GCopyFailed };
GalleryCopyResult rsgCopyData(NSPasteboard *board, NSData *bytes, NSString *type, int64_t expected);
GalleryCopyResult rsgCopyMovie(NSPasteboard *board, NSDictionary *entry, NSFileHandle *file, int64_t expected);
extern int rustshot_macos_pin_image(const uint8_t *, size_t);
extern int rustshot_macos_edit_image(const uint8_t *, size_t);
extern int rustshot_macos_clipboard_version(int64_t *);
extern void rustshot_gallery_saved(NSURL *url);
extern void rustshot_gallery_saved_if_current(NSURL *url, uint64_t device, uint64_t inode);
