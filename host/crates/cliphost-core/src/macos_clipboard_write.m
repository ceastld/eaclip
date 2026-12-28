// The host orders write jobs. Use immediate data only, with no lazy provider
// or synchronous dispatch back to a UI thread that may be waiting on the job.
#import <AppKit/AppKit.h>
#include <stdbool.h>

static NSPasteboard *writeBoard(uint64_t scope) {
    if (!scope) return [NSPasteboard generalPasteboard];
    NSString *name = [NSString stringWithFormat:@"cc.alinko.eaclip.write-test.%llu",
                      (unsigned long long)scope];
    return [NSPasteboard pasteboardWithName:name];
}

int64_t eaclip_write_version(uint64_t scope) {
    @autoreleasepool {
        @try {
            NSPasteboard *board = writeBoard(scope);
            return board ? board.changeCount : -1;
        } @catch (NSException *exception) {
            return -1;
        }
    }
}

int64_t eaclip_write_data(uint64_t scope, int64_t expected, bool png,
                          const uint8_t *bytes, size_t length) {
    @autoreleasepool {
        if (!bytes || !length || expected < 0) return -1;
        @try {
            NSPasteboard *board = writeBoard(scope);
            if (!board) return -1;
            NSPasteboardType type = png ? NSPasteboardTypePNG : NSPasteboardTypeString;
            NSData *data = [NSData dataWithBytes:bytes length:length];
            if (!data) return -1;
            NSArray *types = @[type];
            // declareTypes creates one item and returns its ownership count.
            // setData fails if another app took ownership in the meantime.
            if (board.changeCount != expected) return -2;
            NSInteger owner = [board declareTypes:types owner:nil];
            if (owner < 0 || owner == expected) return -1;
            if (board.changeCount != owner) return -2;
            if (![board setData:data forType:type]) return -2;
            return board.changeCount == owner ? owner : -2;
        } @catch (NSException *exception) {
            return -1;
        }
    }
}

// Test-only readers never accept the general pasteboard, even by mistake.
bool eaclip_write_test_matches(uint64_t scope, bool png, const uint8_t *bytes, size_t length) {
    if (!scope) return false;
    @autoreleasepool {
        @try {
            NSArray<NSPasteboardItem *> *items = writeBoard(scope).pasteboardItems;
            if (items.count != 1) return false;
            NSPasteboardItem *item = items.firstObject;
            NSData *data = [NSData dataWithBytes:bytes length:length];
            if (png) return [[item dataForType:NSPasteboardTypePNG] isEqualToData:data];
            NSString *text = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
            return [[item stringForType:NSPasteboardTypeString] isEqualToString:text];
        } @catch (NSException *exception) {
            return false;
        }
    }
}

void eaclip_write_test_release(uint64_t scope) {
    if (!scope) return;
    @autoreleasepool {
        @try {
            [writeBoard(scope) releaseGlobally];
        } @catch (NSException *exception) {
            // The pasteboard server may already have gone away during teardown.
        }
    }
}
