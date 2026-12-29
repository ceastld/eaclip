// One native popup per request. Rust owns selection, commands and all writes.
// Only display labels cross the FFI boundary, never file contents or callbacks
// that borrow the GPUI application.
#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>
#include <stdbool.h>
#include <stdint.h>

@interface ECFavoriteChoice : NSObject
@property(nonatomic) NSInteger tag;
@property(nonatomic) int64_t version;
@end

@implementation ECFavoriteChoice
- (void)selectRow:(NSMenuItem *)item {
    self.tag = item.tag;
    self.version = -1;
    // Freeze the counter at the actual click. NSMenu's nested tracking loop
    // may finish after another app has already changed the pasteboard.
    if ([item.representedObject boolValue]) {
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        if (board) self.version = board.changeCount;
    }
}
@end

typedef void (*ECFavoriteReply)(void *, int32_t, int64_t);

bool eaclip_macos_favorite_menu(const uint8_t *json, size_t length,
                               int32_t textIndex, int32_t mediaIndex, void *context, ECFavoriteReply reply) {
    if (![NSThread isMainThread] || !NSApp || !json || !length || !reply) return false;
    @autoreleasepool {
        @try {
            NSData *data = [NSData dataWithBytes:json length:length];
            NSArray *labels = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
            if (![labels isKindOfClass:NSArray.class] || !labels.count || labels.count > INT32_MAX) return false;
            NSPoint point = NSEvent.mouseLocation;
            // NSMenu tracks events in a nested loop. Return control to GPUI
            // before entering it, and answer exactly once even on dismissal.
            dispatch_async(dispatch_get_main_queue(), ^{
                int32_t index = -1;
                int64_t version = -1;
                @try {
                    ECFavoriteChoice *choice = [ECFavoriteChoice new];
                    NSMenu *menu = [[NSMenu alloc] initWithTitle:@""];
                    menu.autoenablesItems = NO;
                    for (NSUInteger i = 0; i < labels.count; ++i) {
                        NSString *title = labels[i];
                        if (![title isKindOfClass:NSString.class] || !title.length) {
                            [menu addItem:NSMenuItem.separatorItem];
                            continue;
                        }
                        NSMenuItem *item = [menu addItemWithTitle:title action:@selector(selectRow:) keyEquivalent:@""];
                        item.target = choice;
                        item.tag = i + 1;
                        if ((int32_t)i == textIndex || (int32_t)i == mediaIndex) item.representedObject = @YES;
                    }
                    [menu popUpMenuPositioningItem:nil atLocation:point inView:nil];
                    index = (int32_t)choice.tag - 1;
                    if (index >= 0) version = choice.version;
                } @catch (NSException *error) {}
                reply(context, index, version);
            });
            return true;
        } @catch (NSException *error) { return false; }
    }
}
