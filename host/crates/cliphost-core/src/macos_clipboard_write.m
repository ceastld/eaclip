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

// Each item may advertise multiple representations. All buffers are copied
// before returning to Rust to verify the source and destination one last time.
typedef struct {
    size_t index;
    const char *type;
    const uint8_t *bytes;
    size_t length;
} WritePart;

void *eaclip_write_build(const WritePart *parts, size_t count) {
    @autoreleasepool {
        @try {
            NSMutableArray<NSPasteboardItem *> *items = [NSMutableArray array];
            for (size_t i = 0; i < count; i++) {
                WritePart part = parts[i];
                if (part.index > items.count || !part.length) return NULL;
                if (part.index == items.count) [items addObject:[NSPasteboardItem new]];
                NSString *type = [NSString stringWithUTF8String:part.type];
                NSData *data = [NSData dataWithBytes:part.bytes length:part.length];
                if (![items[part.index] setData:data forType:type]) return NULL;
            }
            // The monitor ignores this entire batch even if it polls before
            // Rust has recorded the final change count.
            if (![items.firstObject setString:@"1" forType:@"cc.alinko.eaclip.internal"]) return NULL;
            return (__bridge_retained void *)items;
        } @catch (NSException *exception) {
            return NULL;
        }
    }
}

void eaclip_write_free(void *handle) {
    @autoreleasepool {
        (void)CFBridgingRelease(handle);
    }
}

int64_t eaclip_write_commit(uint64_t scope, int64_t expected, void *handle) {
    @autoreleasepool {
        @try {
            NSArray *items = (__bridge NSArray *)handle;
            NSPasteboard *board = writeBoard(scope);
            if (!board || !items.count || expected < 0) return -1;
            // There is no compare-and-replace API. Never retry if a new copy
            // wins, and never clear until every representation is ready.
            if (board.changeCount != expected) return -2;
            NSInteger owner = [board clearContents];
            if (owner < 0 || owner == expected) return -1;
            if (board.changeCount != owner) return -2;
            if (![board writeObjects:items]) return -1;
            return board.changeCount == owner ? owner : -2;
        } @catch (NSException *exception) {
            return -1;
        }
    }
}

// Test-only readers cannot address the general pasteboard.
bool eaclip_write_test_matches(uint64_t scope, size_t expectedCount, const WritePart *part) {
    if (!scope) return false;
    @autoreleasepool {
        @try {
            NSArray<NSPasteboardItem *> *items = writeBoard(scope).pasteboardItems;
            if (items.count != expectedCount || part->index >= items.count) return false;
            NSPasteboardItem *item = items[part->index];
            NSString *type = [NSString stringWithUTF8String:part->type];
            if (!part->length) return ![item.types containsObject:type];
            NSData *data = [NSData dataWithBytes:part->bytes length:part->length];
            if ([type isEqualToString:NSPasteboardTypeFileURL]) {
                NSURL *url = [NSURL URLWithString:[item stringForType:type]];
                NSString *path = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
                return url.isFileURL && [url.path isEqualToString:path];
            }
            if ([type isEqualToString:NSPasteboardTypeString]) {
                NSString *text = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
                return [[item stringForType:type] isEqualToString:text];
            }
            return [[item dataForType:type] isEqualToData:data];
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
