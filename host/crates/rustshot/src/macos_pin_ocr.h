#pragma once
#import <AppKit/AppKit.h>
#import <Vision/Vision.h>

// All boxes use Vision's normalized, bottom-left coordinate system.
// A reading belongs to one immutable image. No input file or pasteboard.
enum { RSMaxFindHits = 512, RSMaxFindBoxes = 4096, RSMaxFindQuery = 256 };
@class RSPinHits;
@interface RSPinReading : NSObject
@property(nonatomic, readonly) NSString *selectedText;
@property(nonatomic, readonly) NSString *selectedParagraphs;
@property(nonatomic, readonly) NSRange selectionRange;
- (NSArray<NSValue *> *)selectionBoxes;
@property(nonatomic, readonly) BOOL reviewing;
@property(nonatomic, readonly) BOOL canReview;
@property(nonatomic, readonly) BOOL incomplete;
@property(nonatomic, readonly) NSUInteger matchCount;
@property(nonatomic, readonly) NSUInteger checkedCount;
- (void)beginReview;
- (void)endReview;
- (NSUInteger)kindAt:(NSUInteger)index;
- (CGRect)boxAt:(NSUInteger)index;
- (BOOL)isChecked:(NSUInteger)index;
- (void)toggleAt:(NSUInteger)index;
- (void)selectAll;
- (void)clearSelection;
- (BOOL)hasTextAt:(NSPoint)point frame:(NSRect)frame;
- (BOOL)beginSelectionAt:(NSPoint)point frame:(NSRect)frame clicks:(NSInteger)clicks;
- (void)endSelectionDrag;
- (void)startAt:(NSPoint)point frame:(NSRect)frame;
- (void)extendTo:(NSPoint)point frame:(NSRect)frame;
- (void)drawInFrame:(NSRect)frame;
- (void)drawSelectionInFrame:(NSRect)frame;
- (NSArray<NSValue *> *)checkedBoxes;
- (RSPinHits *)findLiteral:(NSString *)query;
// Editor projections keep the original character boxes but get new UTF-16
// offsets. Only the original Vision pass can authorize a fill on its render.
- (NSString *)editorText;
- (RSPinReading *)editorVisible:(NSData *)hidden;
- (NSArray<NSValue *> *)editorLineRectsForPixels:(id)pixels;
- (NSData *)editorSuggestions;
@end

// Contains only ranges and measured geometry. Do not retain the reading
// through a search result once its pin has changed.
@interface RSPinHits : NSObject
@property(nonatomic,readonly) NSUInteger count;
@property(nonatomic,readonly) BOOL truncated;
@property(nonatomic,readonly) NSArray<NSValue *> *boxes;
- (BOOL)selectIndex:(NSUInteger)index inReading:(RSPinReading *)reading;
- (void)drawInFrame:(NSRect)frame current:(NSUInteger)current;
@end

extern RSPinReading *rsPinRead(CGImageRef image, VNRecognizeTextRequest *request);
extern RSPinReading *rsEditorRead(CGImageRef image, VNRecognizeTextRequest *request);
extern RSPinReading *rsEditorTextOnly(NSString *text);
// Decisions only, indexed by the original NSString. These must never
// replace Vision's selection, find or sensitive-data coordinates.
extern NSData *rsParagraphPlan(VNRecognizeTextRequest *request, NSString *text, CGSize pixels);
extern NSString *rsParagraphCopy(NSString *text, NSData *plan, NSRange range);
// The screenshot editor needs only measured candidate boxes. Retain neither
// OCR text nor character geometry while the user reviews them.
extern RSPinReading *rsReadSensitive(CGImageRef image, VNRecognizeTextRequest *request);
#ifdef RUSTSHOT_SMOKE
extern RSPinReading *rsDirectReadingFixture(void);
extern RSPinReading *rsEditorReadingFixture(NSString *text, id pixels, NSArray<NSValue *> *rects);
extern RSPinReading *rsSensitiveFixture(NSString *text, CGSize size, NSDictionary<NSValue *, NSValue *> *boxes);
#endif
extern CGImageRef rsPinRedact(CGImageRef image, NSArray<NSValue *> *boxes) CF_RETURNS_RETAINED;
