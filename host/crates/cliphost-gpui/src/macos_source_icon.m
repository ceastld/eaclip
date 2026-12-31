// Resolve history source labels by identity, never as paths. Run on the
// bounded source-icon worker queue; no NSApplication activation or file picker.
#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <stdint.h>
#include <sys/mount.h>
#include <sys/stat.h>

static bool ecIconAllowedPath(NSURL *url) {
    if (!url.isFileURL || url.host.length || ![url.pathExtension.lowercaseString isEqualToString:@"app"]) return false;
    NSString *path = url.path;
    if (!([path hasPrefix:@"/Applications/"] || [path hasPrefix:@"/System/Applications/"] ||
          [path hasPrefix:@"/System/Library/CoreServices/"])) return false;
    NSArray<NSString *> *parts = path.pathComponents;
    if (parts.count > 16) return false;
    for (NSString *part in parts) {
        NSString *name = part.lowercaseString;
        if ([name isEqualToString:@".."] || [name isEqualToString:@"."] ||
            [name hasPrefix:@"onedrive"] || [name hasPrefix:@"dropbox"] ||
            [name hasPrefix:@"icloud"] || [name isEqualToString:@"cloudstorage"]) return false;
    }
    return true;
}

static bool ecIconLocalNode(NSString *path, bool folder) {
    const char *fs = path.fileSystemRepresentation;
    struct stat st;
    struct statfs volume;
    if (!fs || lstat(fs, &st) || !(folder ? S_ISDIR(st.st_mode) : S_ISREG(st.st_mode))) return false;
#ifdef SF_DATALESS
    if (st.st_flags & SF_DATALESS) return false;
#endif
#ifdef UF_OFFLINE
    if (st.st_flags & UF_OFFLINE) return false;
#endif
    return !statfs(fs, &volume) && (volume.f_flags & MNT_LOCAL);
}

static bool ecIconLocalBundle(NSURL *url) {
    if (!ecIconAllowedPath(url)) return false;
    // Refuse redirected parents, unhydrated entries and mounted remote
    // directories even when Launch Services knows the app.
    NSString *path = @"/";
    for (NSString *part in url.path.pathComponents) {
        if ([part isEqualToString:@"/"]) continue;
        path = [path stringByAppendingPathComponent:part];
        if (!ecIconLocalNode(path, true)) return false;
    }
    NSString *contents = [path stringByAppendingPathComponent:@"Contents"];
    return ecIconLocalNode(contents, true) &&
        ecIconLocalNode([contents stringByAppendingPathComponent:@"Info.plist"], false) &&
        ecIconLocalNode([contents stringByAppendingPathComponent:@"Resources"], true);
}

static NSImage *ecIconForApp(NSString *source, bool bundle) {
    NSWorkspace *workspace = NSWorkspace.sharedWorkspace;
    NSRunningApplication *match = nil;
    for (NSRunningApplication *app in workspace.runningApplications) {
        if (app.terminated || app.activationPolicy == NSApplicationActivationPolicyProhibited) continue;
        BOOL matches = bundle
            ? [app.bundleIdentifier isEqualToString:source]
            : ([app.localizedName isEqualToString:source] ||
               [app.bundleURL.lastPathComponent.stringByDeletingPathExtension isEqualToString:source] ||
               [app.executableURL.lastPathComponent isEqualToString:source]);
        if (!matches || !app.bundleURL) continue;
        // Multiple instances of the same application are fine. Two unrelated
        // bundles sharing a display name must not impersonate one another.
        if (match && ![app.bundleURL isEqual:match.bundleURL]) return nil;
        match = app;
    }
    if (match) {
        if (!ecIconLocalBundle(match.bundleURL)) return nil;
        return [match.icon copy];
    }
    if (!bundle) return nil;
    NSURL *url = [workspace URLForApplicationWithBundleIdentifier:source];
    if (!ecIconLocalBundle(url)) return nil;
    if (![[NSBundle bundleWithURL:url].bundleIdentifier isEqualToString:source]) return nil;
    return [[workspace iconForFile:url.path] copy];
}

static size_t ecIconPixels(NSImage *image, uint32_t edge, uint8_t *bytes, size_t capacity) {
    if (!image || edge < 16 || edge > 64 || !bytes || !capacity) return 0;
    NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc]
        initWithBitmapDataPlanes:NULL pixelsWide:edge pixelsHigh:edge bitsPerSample:8
        samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
        bytesPerRow:0 bitsPerPixel:0];
    if (!bitmap) return 0;
    NSGraphicsContext *graphics = [NSGraphicsContext graphicsContextWithBitmapImageRep:bitmap];
    if (!graphics) return 0;
    [NSGraphicsContext saveGraphicsState];
    @try {
        NSGraphicsContext.currentContext = graphics;
        graphics.imageInterpolation = NSImageInterpolationHigh;
        NSRect frame = NSMakeRect(0, 0, edge, edge);
        CGContextClearRect(graphics.CGContext, frame);
        [image drawInRect:frame fromRect:NSZeroRect operation:NSCompositingOperationCopy fraction:1];
    } @finally {
        [NSGraphicsContext restoreGraphicsState];
    }
    NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    if (!png.length || png.length > capacity) return 0;
    [png getBytes:bytes length:png.length];
    return png.length;
}

size_t eaclip_macos_source_icon(const uint8_t *name, size_t length, bool bundle, uint32_t edge,
                               uint8_t *bytes, size_t capacity) {
    if (!name || !length || length > 1024 || NSThread.isMainThread) return 0;
    @autoreleasepool {
        @try {
            NSString *source = [[NSString alloc] initWithBytes:name length:length encoding:NSUTF8StringEncoding];
            if (!source.length || [source rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location != NSNotFound ||
                [source rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"/\\:"]].location != NSNotFound)
                return 0;
            return ecIconPixels(ecIconForApp(source, bundle), edge, bytes, capacity);
        } @catch (NSException *exception) {
            return 0;
        }
    }
}

// The Metal test uses only a generated icon and lexical URL checks. No app
// lookup, scan of running processes or user-accessible filesystem operation.
size_t eaclip_macos_fixture_source_icon(uint32_t edge, uint8_t *bytes, size_t capacity) {
    @autoreleasepool {
        @try {
            if (!ecIconAllowedPath([NSURL URLWithString:@"file:///Applications/Demo.app"])) return 0;
            for (NSString *bad in @[@"file:///Volumes/Share/Demo.app", @"file:///Applications/../Demo.app",
                                    @"file:///Applications/OneDrive/Demo.app", @"file://host/Applications/App.app",
                                    @"file:///Applications/Test.png", @"https://example.org/Applications/Test.app"]) {
                if (ecIconAllowedPath([NSURL URLWithString:bad])) return 0;
            }
            NSImage *icon = [NSImage imageWithSize:NSMakeSize(32, 32) flipped:NO drawingHandler:^BOOL(NSRect rect) {
                [[NSColor colorWithSRGBRed:0.1 green:0.55 blue:0.85 alpha:1] setFill];
                NSRectFill(rect);
                return YES;
            }];
            return ecIconPixels(icon, edge, bytes, capacity);
        } @catch (NSException *exception) {
            return 0;
        }
    }
}
