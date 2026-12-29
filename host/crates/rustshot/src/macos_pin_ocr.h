#pragma once
#import <AppKit/AppKit.h>
#import <Vision/Vision.h>

// All boxes use Vision's normalized, bottom-left coordinate system.
// A reading belongs to one immutable pin image. No input file or pasteboard.
@interface RSPinReading : NSObject
@property(nonatomic, readonly) NSString *selectedText;
@property(nonatomic, readonly) BOOL reviewing;
@property(nonatomic, readonly) BOOL canReview;
@property(nonatomic, readonly) NSUInteger matchCount;
@property(nonatomic, readonly) NSUInteger checkedCount;
- (void)beginReview;
- (void)endReview;
- (NSUInteger)kindAt:(NSUInteger)index;
- (BOOL)isChecked:(NSUInteger)index;
- (void)toggleAt:(NSUInteger)index;
- (void)selectAll;
- (void)startAt:(NSPoint)point frame:(NSRect)frame;
- (void)extendTo:(NSPoint)point frame:(NSRect)frame;
- (void)drawInFrame:(NSRect)frame;
- (NSArray<NSValue *> *)checkedBoxes;
@end

extern RSPinReading *rsPinRead(CGImageRef image, VNRecognizeTextRequest *request);
extern CGImageRef rsPinRedact(CGImageRef image, NSArray<NSValue *> *boxes) CF_RETURNS_RETAINED;
