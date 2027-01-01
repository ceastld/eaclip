#pragma once
#import <AppKit/AppKit.h>

// One draft for both the anchored selection strip and the fallback sheet.
// All four values are physical pixels in the original top-left image grid.
@interface RSESizeFields : NSView <NSTextFieldDelegate>
@property(nonatomic,strong,readonly) NSArray<NSTextField *> *fields;
@property(nonatomic,strong,readonly) NSTextField *feedback;
@property(nonatomic,strong,readonly) NSButton *apply, *cancel;
@property(nonatomic,readonly) NSRect validatedCrop;
@property(nonatomic,copy) void (^completion)(RSESizeFields *, BOOL apply, NSRect crop);
- (instancetype)initWithExtent:(NSSize)extent initial:(NSRect)initial chinese:(BOOL)chinese;
- (void)focusFirst;
- (void)confirm:(id)sender;
- (void)cancelOperation:(id)sender;
@end

extern void rustshot_edit_selection_size(NSWindow *window, NSSize extent, NSRect initial,
                                         void (^apply)(NSRect));
