#pragma once
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>

// An optional, immutable in-memory editing companion to one flattened PNG.
// The independently cropped CGImage may be drawn in the pin's temporary
// comparison view. Only the flattened image may be copied, saved or restored.
enum { RSEPinDocumentLimit = 32 * 1024 * 1024 };
@interface RSEPinDocument : NSObject
@property(nonatomic,readonly) NSUInteger cost;
@property(nonatomic,strong,readonly) id basePixels;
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
