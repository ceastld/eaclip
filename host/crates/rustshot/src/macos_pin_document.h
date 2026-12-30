#pragma once
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>

// An optional, immutable in-memory editing companion to one flattened PNG.
// The pin renders, copies, saves and restores only its flattened image. The
// private document never enters the pasteboard, session store or export.
enum { RSEPinDocumentLimit = 32 * 1024 * 1024 };
@interface RSEPinDocument : NSObject
@property(nonatomic,readonly) NSUInteger cost;
@end

// One editor session, no retained window or pixel data. The pin can revoke
// further pinning even after its own panel has closed or been redacted.
@interface RSEPinAccess : NSObject
@property(nonatomic) BOOL revoked;
@end

// Both entry points and the apply callback run on the AppKit main thread.
// A nil document is an ordinary raster. Sensitive operations also invalidate
// retained editable backgrounds, even if no new document could be produced.
typedef NSString *(^RSEDocumentApply)(CGImageRef, NSData *, RSEPinDocument *, BOOL sensitive);
extern int rustshot_macos_pin_document(CGImageRef pixels, NSData *png, RSEPinDocument *document, BOOL sensitive);
extern int rustshot_macos_edit_document(CGImageRef pixels, RSEPinDocument *document,
                                        RSEPinAccess *access, RSEDocumentApply apply);
