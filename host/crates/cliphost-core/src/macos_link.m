// Only the canonical web address crosses this boundary. No pasteboard,
// paths, process arguments or app-specific URL schemes are consulted.
#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <stdint.h>

#ifdef EACLIP_LINK_SMOKE
static NSUInteger linkCalls;
static NSString *linkOpened;
static bool linkSucceeded;
#endif

bool eaclip_open_web_address(const uint8_t *data, size_t length) {
    if (!NSThread.isMainThread || !data || !length || length > 2048) return false;
    @autoreleasepool {
        @try {
            NSString *address = [[NSString alloc] initWithBytes:data length:length
                                                      encoding:NSASCIIStringEncoding];
            if (![address hasPrefix:@"https://"] && ![address hasPrefix:@"http://"]) return false;
            NSURL *url = [NSURL URLWithString:address];
            if (!url.host.length || url.user || url.password || ![url.absoluteString isEqual:address]) return false;
#ifdef EACLIP_LINK_SMOKE
            ++linkCalls;
            linkOpened = url.absoluteString;
            return linkSucceeded;
#else
            return [NSWorkspace.sharedWorkspace openURL:url];
#endif
        } @catch (NSException *error) {
            return false;
        }
    }
}

#ifdef EACLIP_LINK_SMOKE
#include <stdio.h>
static bool attempt(NSString *address) {
    NSData *bytes = [address dataUsingEncoding:NSUTF8StringEncoding];
    return eaclip_open_web_address(bytes.bytes,bytes.length);
}

int main(void) {
    @autoreleasepool {
        for (NSString *bad in @[@"", @"file:///tmp/demo", @"quicker://demo", @"mailto:test",
                                 @"https:///missing", @"https://id:pw@example.invalid/",
                                 @"https://example.invalid/space here"]) {
            if (attempt(bad)) return 1;
        }
        if (linkCalls || eaclip_open_web_address(NULL,4)) return 2;
        NSString *expected = @"https://example.invalid/read/%E6%96%87?a=b&n=2#section";
        linkSucceeded = true;
        if (!attempt(expected) || linkCalls != 1 || ![linkOpened isEqual:expected]) return 3;
        linkSucceeded = false;
        if (attempt(@"http://example.invalid/") || linkCalls != 2) return 4;
        puts("Validated web addresses reached the mock opener without launching an app");
        return 0;
    }
}
#endif
