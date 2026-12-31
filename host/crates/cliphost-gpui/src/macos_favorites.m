// One native popup per request. Rust owns selection, commands and all writes.
// Sheets receive only display text and re-encoded thumbnail pixels.
#import <AppKit/AppKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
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

// Disable known cloud folders in the picker as well as checking every
// component, link, mount and dataless flag again when opening in Rust.
@interface ECFavoriteLocalImage : NSObject <NSOpenSavePanelDelegate>
@end

@implementation ECFavoriteLocalImage
- (BOOL)panel:(id)sender shouldEnableURL:(NSURL *)url {
    if (!url.isFileURL || (url.host.length && ![url.host.lowercaseString isEqualToString:@"localhost"])) return NO;
    for (NSString *component in url.pathComponents) {
        NSString *part = component.lowercaseString;
        if ([part isEqualToString:@"cloudstorage"] || [part isEqualToString:@"mobile documents"]
            || [part hasPrefix:@"onedrive"] || [part hasPrefix:@"icloud"]
            || [part hasPrefix:@"dropbox"] || [part hasSuffix:@".icloud"]) return NO;
    }
    return YES;
}
@end

typedef void (*ECImageReply)(void *, int32_t, const uint8_t *, size_t);

// Only one History confirmation may be pending. Never dismiss another
// operation's sheet when a stale list retires its own confirmation.
static uint64_t historyRequest;
static __weak NSWindow *historySheet;
void eaclip_cancel_history_image(uint64_t token) {
    if (!NSThread.isMainThread || !token || token != historyRequest) return;
    historyRequest = 0;
    NSWindow *sheet = historySheet;
    historySheet = nil;
    if (sheet.sheetParent) [sheet.sheetParent endSheet:sheet returnCode:NSModalResponseCancel];
}

bool eaclip_macos_favorite_image_sheet(void *view, bool english, uint64_t history,
                                      const uint8_t *png, size_t size,
                                      const uint8_t *detail, size_t length,
                                      void *context, ECImageReply reply) {
    if (!NSThread.isMainThread || !view || !reply || !context || size > 2 * 1024 * 1024
        || length > 4096 || (history && (!size || historyRequest)) || ((size == 0) != (length == 0)) || (size && (!png || !detail))) return false;
    @autoreleasepool {
        @try {
            NSWindow *owner = [(__bridge NSView *)view window];
            if (!owner || !owner.isVisible || owner.attachedSheet || !owner.isKeyWindow) return false;
            NSData *thumbnail = size ? [NSData dataWithBytes:png length:size] : nil;
            NSString *message = length ? [[NSString alloc] initWithBytes:detail length:length
                                                                encoding:NSUTF8StringEncoding] : nil;
            if (size && (!thumbnail || !message)) return false;
            __block BOOL delivered = NO;
            void (^finish)(int32_t, NSData *) = ^(int32_t result, NSData *path) {
                if (delivered) return;
                delivered = YES;
                if (history && historyRequest == history) {
                    historyRequest = 0;
                    historySheet = nil;
                }
                reply(context, result, path.bytes, path.length);
            };
            dispatch_async(dispatch_get_main_queue(), ^{
                @try {
                    if ((history && history != historyRequest) || !owner.isVisible ||
                        owner.isMiniaturized || !owner.isKeyWindow || owner.attachedSheet) {
                        finish(-1, nil);
                        return;
                    }
                    if (!thumbnail) {
                        NSOpenPanel *picker = NSOpenPanel.openPanel;
                        ECFavoriteLocalImage *gate = [ECFavoriteLocalImage new];
                        picker.delegate = gate;
                        picker.allowedContentTypes = @[UTTypePNG, UTTypeJPEG, UTTypeGIF];
                        picker.canChooseFiles = YES;
                        picker.canChooseDirectories = NO;
                        picker.allowsMultipleSelection = NO;
                        picker.resolvesAliases = NO;
                        picker.message = english ? @"Choose one local PNG, JPEG or GIF (up to 32 MiB)."
                                                 : @"选择一张本机 PNG、JPEG 或 GIF 图片，不超过 32 MiB。";
                        picker.prompt = english ? @"Preview" : @"预览";
                        [picker beginSheetModalForWindow:owner completionHandler:^(NSModalResponse result) {
                            @try {
                                if (result != NSModalResponseOK) { finish(0, nil); return; }
                                NSURL *file = picker.URLs.count == 1 ? picker.URL : nil;
                                NSData *path = [gate panel:picker shouldEnableURL:file]
                                    ? [file.path dataUsingEncoding:NSUTF8StringEncoding] : nil;
                                finish(path.length ? 1 : -1, path);
                            } @catch (NSException *error) { finish(-1, nil); }
                        }];
                        return;
                    }
                    NSImage *image = [[NSImage alloc] initWithData:thumbnail];
                    if (!image.isValid) { finish(-1, nil); return; }
                    NSImageView *preview = [[NSImageView alloc] initWithFrame:NSMakeRect(0, 0, 320, 210)];
                    preview.imageScaling = NSImageScaleProportionallyUpOrDown;
                    preview.image = image;
                    NSAlert *alert = [NSAlert new];
                    alert.messageText = history
                        ? (english ? @"Save an image copy to History?" : @"将图片副本保存到历史？")
                        : (english ? @"Import a copy into Favorites?" : @"将图片副本导入收藏？");
                    alert.informativeText = message;
                    alert.accessoryView = preview;
                    [alert addButtonWithTitle:english ? @"Cancel" : @"取消"];
                    [alert addButtonWithTitle:history
                        ? (english ? @"Save Copy" : @"保存副本")
                        : (english ? @"Import Copy" : @"导入副本")];
                    if (history) historySheet = alert.window;
                    [alert beginSheetModalForWindow:owner completionHandler:^(NSModalResponse result) {
                        if (history && (history != historyRequest || !owner.isVisible || owner.isMiniaturized || !NSApp.isActive)) {
                            finish(0, nil);
                            return;
                        }
                        finish(result == NSAlertSecondButtonReturn ? 2 : 0, nil);
                    }];
                } @catch (NSException *error) { finish(-1, nil); }
            });
            if (history) historyRequest = history;
            return true;
        } @catch (NSException *error) { return false; }
    }
}
