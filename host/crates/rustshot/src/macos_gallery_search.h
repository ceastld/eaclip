#pragma once

// Private to macos_gallery.m. Search the explicit catalog, never the filesystem.
// Only unresolved size terms need media metadata. No thumbnails or video frames
// are decoded, and no filenames are passed to ImageIO or AVFoundation.
enum { GMetadataBudget = 8 * 1024 * 1024 };

static size_t gReadMetadata(void *info, void *buffer, off_t position, size_t count) {
    RSGMediaSource *source = (__bridge RSGMediaSource *)info;
    @synchronized (source) {
        if (position < 0 || position >= source.size || !count) return 0;
        count = MIN(count,(size_t)(source.size - position));
        if (count > source.remaining || ![gIdentity(source.handle) isEqual:source.identity]) return 0;
        source.remaining -= count;
        ssize_t n;
        do { n = pread(source.handle,buffer,count,position); } while (n < 0 && errno == EINTR);
        return n > 0 ? (size_t)n : 0;
    }
}

static void gReleaseMetadata(void *info) {
    (void)CFBridgingRelease(info);
}

static NSString *gRasterSize(int fd, GalleryEntry row) {
    if ([row[@"size"] longLongValue] > MaxImage) return nil;
    RSGMediaSource *source = gMediaSource(fd,row,GMetadataBudget);
    if (!source) return nil;
    static const CGDataProviderDirectCallbacks callbacks = {0,NULL,NULL,gReadMetadata,gReleaseMetadata};
    void *info = (__bridge_retained void *)source;
    CGDataProviderRef reader = CGDataProviderCreateDirect(info,source.size,&callbacks);
    if (!reader) { gReleaseMetadata(info); return nil; }
    NSDictionary *opts = @{(__bridge NSString *)kCGImageSourceShouldCache:@NO};
    CGImageSourceRef src = CGImageSourceCreateWithDataProvider(reader,(__bridge CFDictionaryRef)opts);
    CGDataProviderRelease(reader);
    NSString *size = nil;
    gConsumeRaster(src,[row[@"kind"] isEqual:@"GIF"],NO,&size);
    return size;
}

static NSString *gMovieDimensions(CGSize native, CGAffineTransform transform) {
    if (!(native.width > 0 && native.height > 0 && native.width <= 65536 && native.height <= 65536 &&
          native.width*native.height <= 80000000)) return nil;
    CGRect bounds = CGRectApplyAffineTransform((CGRect){CGPointZero,native},transform);
    double w = round(bounds.size.width), h = round(bounds.size.height);
    if (!(w >= 1 && h >= 1 && w <= 65536 && h <= 65536 && w*h <= 80000000)) return nil;
    return gImageDimensions((NSUInteger)w,(NSUInteger)h,nil);
}

static BOOL gLoadMetadata(id<AVAsynchronousKeyValueLoading> item, NSArray<NSString *> *keys,
                          NSOperation *job) {
    dispatch_semaphore_t ready = dispatch_semaphore_create(0);
    [item loadValuesAsynchronouslyForKeys:keys completionHandler:^{ dispatch_semaphore_signal(ready); }];
    for (int i=0; i<40 && !job.cancelled; ++i) {
        if (dispatch_semaphore_wait(ready,dispatch_time(DISPATCH_TIME_NOW,25*NSEC_PER_MSEC))) continue;
        for (NSString *key in keys)
            if ([item statusOfValueForKey:key error:NULL] != AVKeyValueStatusLoaded) return NO;
        return !job.cancelled;
    }
    return NO;
}

static NSString *gMovieSize(int fd, GalleryEntry row, NSOperation *job) {
    __attribute__((objc_precise_lifetime)) id lease = nil;
    AVURLAsset *asset = gMovieAsset(fd,row,GMetadataBudget,&lease);
    if (!asset) return nil;
    @try {
        if (!gLoadMetadata(asset,@[@"tracks",@"hasProtectedContent"],job) || asset.hasProtectedContent) return nil;
        NSArray<AVAssetTrack *> *tracks = [asset tracksWithMediaType:AVMediaTypeVideo];
        if (tracks.count != 1) return nil;
        AVAssetTrack *track = tracks.firstObject;
        if (!gLoadMetadata(track,@[@"naturalSize",@"preferredTransform"],job)) return nil;
        return gMovieDimensions(track.naturalSize,track.preferredTransform);
    } @finally {
        [asset cancelLoading];
        [asset.resourceLoader setDelegate:nil queue:NULL];
    }
}

// A cache hit never grants permission to use a replaced or non-resident path.
// Include the path as well as the revision, since hard links can differ in type.
static NSString *gPixelSize(GalleryEntry row, NSOperation *job, NSCache *sizes) {
    if (job.cancelled) return nil;
    int fd = gCurrent(row);
    if (fd < 0) return nil;
    @try {
        struct stat s;
        if (fstat(fd,&s) || s.st_size != [row[@"size"] longLongValue]) return nil;
        NSArray *key = @[row[@"path"],row[@"identity"]];
        NSString *size = [sizes objectForKey:key];
        if (size) return size;
        size = gVideo(row) ? gMovieSize(fd,row,job) : gRasterSize(fd,row);
        if (!size || job.cancelled || ![gIdentity(fd) isEqual:row[@"identity"]] || !gStillCurrent(row)) return nil;
        [sizes setObject:size forKey:key];
        return size;
    } @catch (NSException *error) { return nil; }
    @finally { close(fd); }
}

static NSString *gSearchText(NSString *text) {
    return [[text.lowercaseString stringByReplacingOccurrencesOfString:@"×" withString:@"x"]
        stringByReplacingOccurrencesOfString:@"/" withString:@"-"];
}

// The date shown in the gallery is the date added. Use calendar days so that
// yesterday also works across a daylight saving transition or the new year.
static NSString *gDateTerms(NSNumber *added, NSCalendar *calendar, NSDate *today) {
    NSTimeInterval stamp = added.doubleValue;
    if (!added || !calendar || !today || !(stamp >= 0 && stamp < 253402214400.0)) return @"";
    NSDate *date = [NSDate dateWithTimeIntervalSince1970:stamp];
    NSDateComponents *parts = [calendar components:NSCalendarUnitYear|NSCalendarUnitMonth|
        NSCalendarUnitDay|NSCalendarUnitWeekday fromDate:date];
    NSInteger days = [calendar components:NSCalendarUnitDay fromDate:[calendar startOfDayForDate:date]
                                   toDate:today options:0].day;
    long y = parts.year, m = parts.month, d = parts.day;
    NSString *label;
    if (days == 0) label = @"今天 today";
    else if (days == 1) label = @"昨天 yesterday";
    else if (days >= 2 && days <= 6) {
        label = @[@"周日 sunday",@"周一 monday",@"周二 tuesday",@"周三 wednesday",
                  @"周四 thursday",@"周五 friday",@"周六 saturday"][parts.weekday-1];
    } else {
        NSString *month = @[@"jan",@"feb",@"mar",@"apr",@"may",@"jun",
                            @"jul",@"aug",@"sep",@"oct",@"nov",@"dec"][m-1];
        label = [NSString stringWithFormat:@"%ld年%ld月%ld日 %@ %ld, %ld",y,m,d,month,d,y];
    }
    return [NSString stringWithFormat:@"%04ld-%02ld-%02ld %@",y,m,d,label];
}

typedef NSString *(^GSizeReader)(GalleryEntry row);
// A partial dimension such as 1920x or x1080 is useful while typing. A
// literal x in a file name must not match every size or start media reads.
static BOOL gDimensionWord(NSString *word) {
    if (word.length > 11) return NO;
    BOOL separator = NO, digit = NO;
    for (NSUInteger i = 0; i < word.length; ++i) {
        unichar ch = [word characterAtIndex:i];
        if (ch >= '0' && ch <= '9') digit = YES;
        else if (ch == 'x' && !separator) separator = YES;
        else return NO;
    }
    return digit;
}

static NSArray<GalleryEntry> *gSearchRows(NSArray<GalleryEntry> *all, NSInteger filter, NSString *query,
    NSCalendar *calendar, NSDate *now, NSOperation *job, GSizeReader readSize,
    NSMutableDictionary<NSString *,NSString *> *labels) {
    if (query.length > 4096) return @[];
    NSMutableArray<NSString *> *words = [NSMutableArray array];
    for (NSString *word in [gSearchText(query) componentsSeparatedByCharactersInSet:
                            NSCharacterSet.whitespaceAndNewlineCharacterSet]) {
        if (word.length) [words addObject:word];
        if (words.count > 64) return @[];
    }
    NSDate *today = [calendar startOfDayForDate:now];
    NSMutableArray *results = [NSMutableArray array];
    for (GalleryEntry row in all) @autoreleasepool {
        if (job.cancelled) return nil;
        if (!gInFilter(row,filter)) continue;
        if (!words.count) { [results addObject:row]; continue; }
        NSString *kind = [row[@"kind"] isEqual:@"Movie"] ? @"视频 录屏 movie video recording" :
            [row[@"kind"] isEqual:@"GIF"] ? @"gif 动图" : @"图片 image";
        NSString *fields = [NSString stringWithFormat:@"%@ %@ %@ %@",gSearchText(row[@"path"]),kind,
            [row[@"star"] boolValue] ? @"星标 starred" : @"",gDateTerms(row[@"added"],calendar,today)];
        NSMutableArray<NSString *> *missing = nil;
        BOOL matches = YES;
        for (NSString *word in words) {
            if ([fields localizedStandardContainsString:word]) continue;
            if (!gDimensionWord(word)) {
                matches = NO;
                break;
            }
            if (!missing) missing = [NSMutableArray array];
            [missing addObject:word];
        }
        if (!matches) continue;
        if (missing.count) {
            NSString *size = readSize ? readSize(row) : nil;
            if (!size) continue;
            for (NSString *word in missing) {
                if (![size containsString:word]) { matches = NO; break; }
            }
            if (!matches) continue;
            labels[row[@"path"]] = [size stringByReplacingOccurrencesOfString:@"x" withString:@"×"];
        }
        [results addObject:row];
    }
    return job.cancelled ? nil : [results copy];
}

// Loading a later movie's tracks can take seconds. Recheck earlier size hits
// immediately before publishing, even if they came from the in-memory cache.
static NSArray<GalleryEntry> *gCurrentSizeHits(NSArray<GalleryEntry> *hits, NSMutableDictionary *labels,
                                             NSOperation *job) {
    if (!labels.count) return hits;
    NSMutableArray *verified = [NSMutableArray array];
    for (GalleryEntry row in hits) @autoreleasepool {
        if (job.cancelled) return nil;
        NSString *path = row[@"path"];
        if (labels[path] && !gStillCurrent(row)) [labels removeObjectForKey:path];
        else [verified addObject:row];
    }
    return [verified copy];
}
