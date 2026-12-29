#pragma once
#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#include <stdbool.h>

// The gallery owns path validation. A retained lease keeps the private,
// descriptor-backed resource loader alive for an AVURLAsset.
NSDictionary *rsgMP4Entry(NSURL *url);
AVURLAsset *rsgMP4Asset(NSDictionary *entry, id *lease);
BOOL rsgMP4Current(NSDictionary *entry);
BOOL rsgOpenGIF(NSDictionary *entry);
BOOL rsgGIFBusy(void);
extern void rustshot_gallery_saved(NSURL *url);
extern void rustshot_gallery_saved_if_current(NSURL *url, uint64_t device, uint64_t inode);
