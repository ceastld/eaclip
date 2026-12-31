// Included once from macos_editor.m. Vision and line detection always consume
// the same opaque raster; transparent cutouts must never leak source colors.
#pragma once
// A grid, or [text before, grid, text after] from the same rendered selection.
extern bool rustshot_macos_table_preview(NSWindow *owner, NSArray *document);
extern int rustshot_macos_table_data(const uint8_t *, size_t, const uint8_t *, size_t,
                                     uint32_t, uint32_t, void *, RSEByteSink);

static CGContextRef rseTableBitmap(CGImageRef image) {
    if (!image) return NULL;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    if (w < 8 || h < 8 || w > 16384 || h > 16384 || w*h > 32000000) return NULL;
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!rgb) return NULL;
    CGContextRef bitmap = CGBitmapContextCreate(NULL,w,h,8,w*4,rgb,
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
    CGColorSpaceRelease(rgb);
    if (!bitmap) return NULL;
    CGContextSetRGBFillColor(bitmap,1,1,1,1);
    CGContextFillRect(bitmap,CGRectMake(0,0,w,h));
    CGContextDrawImage(bitmap,CGRectMake(0,0,w,h),image);
    CGContextFlush(bitmap);
    return bitmap;
}

static CGRect rseTableBox(CGRect box, size_t w, size_t h) {
    // Vision's origin is the lower left. Clamp tiny roundoff at the crop,
    // then round outward so narrow glyphs survive conversion to pixels.
    if (!isfinite(box.origin.x) || !isfinite(box.origin.y) ||
        !isfinite(box.size.width) || !isfinite(box.size.height) ||
        box.size.width <= 0 || box.size.height <= 0 || box.origin.x < -.01 ||
        box.origin.y < -.01 || CGRectGetMaxX(box) > 1.01 || CGRectGetMaxY(box) > 1.01)
        return CGRectZero;
    CGFloat x = MAX(0,floor(CGRectGetMinX(box)*w));
    CGFloat y = MAX(0,floor((1-CGRectGetMaxY(box))*h));
    CGFloat right = MIN(w,ceil(CGRectGetMaxX(box)*w));
    CGFloat bottom = MIN(h,ceil((1-CGRectGetMinY(box))*h));
    if (right <= x || bottom <= y) return CGRectZero;
    return CGRectMake(x,y,right-x,bottom-y);
}

static NSArray<NSNumber *> *rseTableRect(CGRect rect) {
    return @[@((uint32_t)rect.origin.x),@((uint32_t)rect.origin.y),
             @((uint32_t)rect.size.width),@((uint32_t)rect.size.height)];
}

static NSArray *rseTableWords(VNRecognizedText *line, CGRect box, size_t w, size_t h,
                               NSUInteger *remaining) {
    // A single Vision line can cover multiple columns. Keep measured gaps.
    // If the recognizer provides only the same full box for every substring,
    // use the original line, never manufacture column boundaries from offsets.
    NSString *s = line.string;
    NSCharacterSet *space = NSCharacterSet.whitespaceCharacterSet;
    if ([s rangeOfCharacterFromSet:space].location == NSNotFound) return @[];
    NSCharacterSet *ink = space.invertedSet;
    NSMutableArray *words = [NSMutableArray array];
    NSUInteger i = 0;
    CGFloat previous = 0;
    while (i < s.length) {
        NSUInteger start = [s rangeOfCharacterFromSet:ink options:0 range:NSMakeRange(i,s.length-i)].location;
        if (start == NSNotFound) break;
        if (!*remaining) return nil;
        --*remaining;
        i = [s rangeOfCharacterFromSet:space options:0 range:NSMakeRange(start,s.length-start)].location;
        if (i == NSNotFound) i = s.length;
        NSRange range = NSMakeRange(start,i-start);
        VNRectangleObservation *part = [line boundingBoxForRange:range error:NULL];
        if (!part) return @[];
        CGRect measured = CGRectIntersection(rseTableBox(part.boundingBox,w,h),box);
        if (CGRectIsEmpty(measured) || CGRectGetMinX(measured) < previous) return @[];
        [words addObject:@[[s substringWithRange:range],rseTableRect(measured)]];
        previous = CGRectGetMaxX(measured);
    }
    return words.count > 1 ? words : @[];
}

static int rseBuildTable(CGContextRef bitmap, NSArray *lines, void *ctx, RSEByteSink sink) {
    if (!bitmap || !ctx || !sink) return 4;
    if (lines.count < 2) return 2;
    if (lines.count > 4096) return 3;
    size_t w = CGBitmapContextGetWidth(bitmap), h = CGBitmapContextGetHeight(bitmap);
    if (CGBitmapContextGetBytesPerRow(bitmap) != w*4) return 4;
    NSData *wire = [NSJSONSerialization dataWithJSONObject:lines options:0 error:NULL];
    if (!wire.length) return 4;
    if (wire.length > 4*1024*1024) return 3;
    return rustshot_macos_table_data(wire.bytes,wire.length,CGBitmapContextGetData(bitmap),w*h*4,
                                     (uint32_t)w,(uint32_t)h,ctx,sink);
}

// Worker only. Keep a single request and a finite number of substring queries.
static int rseReadTable(id pixels, void *ctx, RSEByteSink sink) {
    CGContextRef bitmap = rseTableBitmap((__bridge CGImageRef)pixels);
    if (!bitmap) return 1;
    @try {
        id opaque = CFBridgingRelease(CGBitmapContextCreateImage(bitmap));
        if (!opaque) return 4;
        VNImageRequestHandler *handler = [[VNImageRequestHandler alloc]
            initWithCGImage:(__bridge CGImageRef)opaque options:@{}];
        VNRecognizeTextRequest *request = [VNRecognizeTextRequest new];
        request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
        request.recognitionLanguages = @[@"zh-Hans", @"en-US"];
        request.usesLanguageCorrection = NO;
        if (![handler performRequests:@[request] error:NULL]) return 4;
        if (request.results.count > 4096) return 3;
        size_t w = CGBitmapContextGetWidth(bitmap), h = CGBitmapContextGetHeight(bitmap);
        NSMutableArray *lines = [NSMutableArray array];
        NSUInteger remaining = 1024*1024, measurements = 32768;
        for (VNRecognizedTextObservation *item in request.results) {
            @autoreleasepool {
                VNRecognizedText *line = [item topCandidates:1].firstObject;
                NSString *text = line.string;
                if (![text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length) continue;
                NSUInteger size = [text lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
                if (!size || size > 65536 || size > remaining) return 3;
                remaining -= size;
                CGRect box = rseTableBox(item.boundingBox,w,h);
                if (CGRectIsEmpty(box)) return 2;
                NSArray *words = rseTableWords(line,box,w,h,&measurements);
                if (!words) return 3;
                [lines addObject:@[text,rseTableRect(box),words]];
            }
        }
        return rseBuildTable(bitmap,lines,ctx,sink);
    } @catch (NSException *error) {
        return 4;
    } @finally {
        CGContextRelease(bitmap);
    }
}

int rustshot_macos_recognize_table(const uint8_t *bytes, size_t length, void *ctx, RSEByteSink sink) {
    if (NSThread.isMainThread || !ctx || !sink) return 4;
    if (!bytes || !length || length > rseLimit) return 1;
    @autoreleasepool {
        @try {
            id image = rseDecode([NSData dataWithBytes:bytes length:length]);
            return image ? rseReadTable(image,ctx,sink) : 1;
        } @catch (NSException *error) { return 4; }
    }
}

static void rseTableCollect(void *context, const uint8_t *data, size_t length) {
    if (!data || !length || length > 4*1024*1024) return;
    @try { [(__bridge NSMutableData *)context appendBytes:data length:length]; }
    @catch (NSException *exception) {}
}

static NSString *rseTableError(int status) {
    if (status == 1) return rseBarText(@"请框选不超过 3200 万像素、单边不超过 16384 像素的表格",
        @"Select a table up to 32 megapixels and 16,384 pixels per side");
    if (status == 2) return rseBarText(@"未找到可靠的行列。请只框选表格，或改用识字",
        @"No reliable rows and columns. Select just the table or use text recognition");
    if (status == 3) return rseBarText(@"表格过大，请缩小选区", @"The table is too large. Select a smaller area");
    return rseBarText(@"无法打开表格预览，请稍后重试", @"Could not open the table preview. Try again");
}
