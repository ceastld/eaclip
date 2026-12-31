// Standalone AppKit reader and writer. The parent supplies only private
// board numbers. Do not link EaClip or exchange payloads over arguments.
#import <AppKit/AppKit.h>
#include <stdlib.h>
#include <unistd.h>

static NSPasteboard *privateBoard(const char *argument) {
    char *end = NULL;
    unsigned long long scope = strtoull(argument, &end, 10);
    if (!scope || *end) return nil;
    NSString *name = [NSString stringWithFormat:@"cc.alinko.eaclip.write-test.%llu", scope];
    NSPasteboard *board = [NSPasteboard pasteboardWithName:name];
    if (![[board stringForType:@"cc.alinko.eaclip.internal"] isEqualToString:@"1"]) return nil;
    return board;
}

int main(int argc, const char *argv[]) {
    if (argc != 5) return 1;
    alarm(30);
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        NSPasteboard *rich = privateBoard(argv[1]), *image = privateBoard(argv[2]);
        NSPasteboard *files = privateBoard(argv[3]), *hidden = privateBoard(argv[4]);
        if (!rich || !image || !files || !hidden) return 2;

        if (![[rich stringForType:NSPasteboardTypeString] isEqualToString:@"EaClip 中文"]) return 3;
        if (![rich dataForType:NSPasteboardTypeHTML].length) return 4;
        NSTextView *view = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, 320, 120)];
        view.richText = YES;
        if (![view readSelectionFromPasteboard:rich type:NSPasteboardTypeRTF] ||
            ![view.string isEqualToString:@"EaClip 中文"]) return 5;
        NSFont *font = [view.textStorage attribute:NSFontAttributeName atIndex:0 effectiveRange:NULL];
        if (!font || !([[NSFontManager sharedFontManager] traitsOfFont:font] & NSBoldFontMask)) return 6;

        NSBitmapImageRep *rep = [NSBitmapImageRep imageRepWithData:[image dataForType:NSPasteboardTypePNG]];
        if (rep.pixelsWide != 7 || rep.pixelsHigh != 5) return 7;
        // Compare the PNG sample values before AppKit applies a device
        // profile to untagged data. The Rust reader also checks every RGBA
        // component after AppKit's TIFF representation crosses back.
        if (rep.bitsPerSample != 8 || rep.samplesPerPixel != 4) return 14;
        NSUInteger pixel[4] = {0};
        [rep getPixel:pixel atX:2 y:1];
        if (pixel[0] != 0 || pixel[1] != 0 || pixel[2] != 255 || pixel[3] != 255) {
            fprintf(stderr, "PNG fixture components: %lu %lu %lu %lu\n",
                    pixel[0], pixel[1], pixel[2], pixel[3]);
            return 8;
        }

        NSArray<NSURL *> *urls = [files readObjectsForClasses:@[NSURL.class]
            options:@{NSPasteboardURLReadingFileURLsOnlyKey: @YES}];
        if (urls.count != 2 || ![urls[0].lastPathComponent isEqualToString:@"附件 #1%.txt"] ||
            ![urls[1].lastPathComponent isEqualToString:@"第二 个.txt"]) return 9;

        // Return native RTF only, a TIFF and two file URLs in reverse order.
        NSAttributedString *reply = [[NSAttributedString alloc] initWithString:@"回传 🦀"
            attributes:@{NSFontAttributeName: [NSFont boldSystemFontOfSize:14]}];
        NSData *rtf = [reply RTFFromRange:NSMakeRange(0, reply.length) documentAttributes:@{}];
        [rich clearContents];
        if (!rtf || ![rich setData:rtf forType:NSPasteboardTypeRTF]) return 10;
        [image clearContents];
        if (![image setData:rep.TIFFRepresentation forType:NSPasteboardTypeTIFF]) return 11;
        [files clearContents];
        if (![files writeObjects:@[urls[1], urls[0]]]) return 12;
        NSPasteboardItem *item = [NSPasteboardItem new];
        [hidden clearContents];
        if (![item setString:@"private fixture" forType:NSPasteboardTypeString] ||
            ![item setString:@"1" forType:@"org.nspasteboard.ConcealedType"] ||
            ![hidden writeObjects:@[item]]) return 13;
    }
    return 0;
}
