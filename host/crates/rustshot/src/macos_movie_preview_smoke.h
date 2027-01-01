#pragma once
// Only the optional offscreen playback fixture uses this short synthetic
// movie. GIF tests continue to use the same 160 x 96 solid-colour samples.
static BOOL movieProbeScene(CVPixelBufferRef buffer, int index) {
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return NO;
    CGContextRef c = CGBitmapContextCreate(CVPixelBufferGetBaseAddress(buffer),960,576,8,
        CVPixelBufferGetBytesPerRow(buffer),space,kCGBitmapByteOrder32Little|kCGImageAlphaPremultipliedFirst);
    if (!c) { CGColorSpaceRelease(space); return NO; }
    CGContextTranslateCTM(c,0,576);
    CGContextScaleCTM(c,1,-1);
    void (^fill)(unsigned) = ^(unsigned rgb) {
        CGContextSetRGBFillColor(c,(rgb>>16)/255.,((rgb>>8)&255)/255.,(rgb&255)/255.,1);
    };
    void (^shape)(unsigned,CGPoint *,size_t) = ^(unsigned rgb, CGPoint *points, size_t count) {
        fill(rgb);
        CGContextBeginPath(c);
        CGContextAddLines(c,points,count);
        CGContextClosePath(c);
        CGContextFillPath(c);
    };
    void (^fade)(int,int,const CGFloat *) = ^(int top,int bottom,const CGFloat *stops) {
        CGGradientRef gradient = CGGradientCreateWithColorComponents(space,stops,NULL,2);
        CGContextDrawLinearGradient(c,gradient,CGPointMake(0,top),CGPointMake(0,bottom),0);
        CGGradientRelease(gradient);
    };
    fade(0,337,(CGFloat[]){.37,.74,.87,1, 1,.86,.64,1});
    fill(0xfff4c9);
    CGContextFillEllipseInRect(c,CGRectMake(546,83,174,174));
    shape(0x91b8bd,(CGPoint[]){{0,244},{88,210},{180,218},{308,290},{412,249},{472,262},
        {570,298},{701,207},{769,220},{960,135},{960,340},{0,340}},12);
    shape(0x478a9e,(CGPoint[]){{0,200},{124,245},{147,262},{262,276},{336,307},
        {460,320},{540,336},{0,340}},8);
    shape(0x25617a,(CGPoint[]){{502,336},{599,303},{678,285},{787,211},{852,230},
        {960,190},{960,340},{502,340}},8);
    fade(336,576,(CGFloat[]){.34,.8,.81,1, .03,.36,.54,1});
    for (int i=0;i<120;i++) {
        fill(i%2 ? 0x57b8c4 : 0x9ce1d9);
        CGContextFillRect(c,CGRectMake((i*73+index*2)%960,342+(i*47)%226,9+(i*7)%55,1.8));
    }
    for (int i=0;i<22;i++) {
        fill(i%3 ? 0xffdb9a : 0xfff5cc);
        CGContextFillRect(c,CGRectMake(570+(i*39+index*4)%75,342+i*6,27+(i*59)%54,3));
    }
    shape(0x174157,(CGPoint[]){{0,300},{82,287},{146,305},{203,337},{244,354},{0,354}},6);
    shape(0xfff7dd,(CGPoint[]){{79,285},{105,285},{100,215},{84,215}},4);
    fill(0xe96444);
    CGContextFillRect(c,CGRectMake(78,209,28,10));
    CGContextFillRect(c,CGRectMake(82,238,20,12));
    shape(0x14354e,(CGPoint[]){{74,196},{92,183},{110,196}},3);
    fill(0xffe593);
    CGContextFillRect(c,CGRectMake(84,196,16,13));
    CGContextSaveGState(c);
    CGContextTranslateCTM(c,296+index*9,394);
    shape(0xfff5d3,(CGPoint[]){{-88,-9},{-9,-9},{-9,-175}},3);
    shape(0xff865c,(CGPoint[]){{0,-175},{0,-9},{93,-9}},3);
    shape(0x143c55,(CGPoint[]){{-102,0},{101,0},{74,21},{-83,21}},4);
    fill(0xe4f8ea);
    CGContextFillRect(c,CGRectMake(-3,-184,3,184));
    CGContextFillRect(c,CGRectMake(-131,24,207,4));
    CGContextRestoreGState(c);
    shape(0x0f3648,(CGPoint[]){{960,372},{859,412},{814,451},{779,466},{712,528},{631,576},{960,576}},7);
    CGContextRelease(c);
    CGColorSpaceRelease(space);
    return YES;
}

// A hidden window has no compositor surface for AVPlayerLayer. Render just
// that layer's paused sample via the existing decoder. The actual AppKit
// controls, title labels, subtitle and timeline draw from the production view.
@interface RSGMovieSampleView : NSView
@property(nonatomic,strong) NSImage *sample;
@end
@implementation RSGMovieSampleView
- (void)drawRect:(NSRect)dirty {
    [NSColor.blackColor setFill];
    NSRectFill(self.bounds);
    NSSize size = self.sample.size;
    CGFloat scale = MIN(self.bounds.size.width/size.width,self.bounds.size.height/size.height);
    CGFloat w = size.width*scale, h = size.height*scale;
    [self.sample drawInRect:NSMakeRect((self.bounds.size.width-w)/2,(self.bounds.size.height-h)/2,w,h)];
}
@end

static NSData *movieProbeRender(RSGMovieProbe *s, CGImageRef frame) {
    if (!frame || s.window.visible || s.player.rate || s.seeking || s.subtitles.overlay.hidden) return nil;
    NSView *content = s.window.contentView;
    RSGMovieSampleView *sample = [[RSGMovieSampleView alloc] initWithFrame:s.movieCanvas.frame];
    sample.sample = [[NSImage alloc] initWithCGImage:frame size:NSZeroSize];
    NSRect bounds = content.bounds;
    if (bounds.size.width < 720 || bounds.size.width > 1200 ||
        bounds.size.height < 460 || bounds.size.height > 900) return nil;
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return nil;
    CGContextRef cg = CGBitmapContextCreate(NULL,bounds.size.width*2,bounds.size.height*2,8,0,space,
        kCGImageAlphaPremultipliedLast|kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(space);
    if (!cg) return nil;
    [NSGraphicsContext saveGraphicsState];
    @try {
        s.movieCanvas.hidden = YES;
        [content addSubview:sample positioned:NSWindowBelow relativeTo:s.subtitles.overlay];
        [content layoutSubtreeIfNeeded];
        CGContextScaleCTM(cg,2,2);
        NSGraphicsContext *graphics = [NSGraphicsContext graphicsContextWithCGContext:cg flipped:NO];
        [NSGraphicsContext setCurrentContext:graphics];
        [NSColor.windowBackgroundColor setFill];
        NSRectFill(bounds);
        [content displayRectIgnoringOpacity:bounds inContext:graphics];
        CGImageRef raster = CGBitmapContextCreateImage(cg);
        if (!raster) return nil;
        NSBitmapImageRep *result = [[NSBitmapImageRep alloc] initWithCGImage:raster];
        CGImageRelease(raster);
        return [result representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    } @finally {
        [NSGraphicsContext restoreGraphicsState];
        [sample removeFromSuperview];
        s.movieCanvas.hidden = NO;
        CGContextRelease(cg);
    }
}

static BOOL movieProbeWrite(NSString *path, NSData *png) {
    if (![path.pathExtension.lowercaseString isEqual:@"png"] || !gPathOK(path) ||
        png.length < 12000 || png.length > 16*1024*1024) return NO;
    int folder = gLocal(path.stringByDeletingLastPathComponent,YES);
    if (folder < 0) return NO;
    int fd = openat(folder,path.lastPathComponent.fileSystemRepresentation,
        O_WRONLY|O_CREAT|O_EXCL|O_CLOEXEC|O_NOFOLLOW,0600);
    close(folder);
    if (fd < 0) return NO;
    size_t count = 0;
    while (count < png.length) {
        ssize_t n = write(fd,(const uint8_t *)png.bytes+count,png.length-count);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        count += n;
    }
    BOOL ok = count == png.length && !fsync(fd);
    return !close(fd) && ok;
}

static int movieProbePNG(RSGMovieProbe *s, NSURL *root, int dir, NSString *path) {
    if (!movieProbeSubtitleFile(dir,"bay.vtt",gifText(
        @"WEBVTT\n\n00:00.000 --> 00:02.000\n风从青屿湾吹来。\n",
        @"WEBVTT\n\n00:00.000 --> 00:02.000\nA breeze from the bay.\n"))) return 90;
    [s.subtitles start:[RSGSubtitleFile hold:[root URLByAppendingPathComponent:@"bay.vtt"]]];
    if (!movieProbeWait(s,^BOOL{ return !rsgSubtitleWorking; }) ||
        ![s.subtitles.overlay.stringValue containsString:gifText(@"青屿湾",@"bay")]) return 91;
    [s seekTick:GIFClock*55/100 resume:NO looping:NO];
    if (!movieProbeWait(s,^BOOL{ return !s.seeking; }) || s.player.rate || s.window.visible) return 92;
    int64_t tick = gifTicks(s.player.currentTime);
    NSDictionary *entry = s.entry;
    NSFileHandle *file = s.file;
    __block id pixels = nil;
    __block BOOL done = NO;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        @autoreleasepool {
            id sample = nil;
            @try {
                RSGifJob *job = [RSGifJob new];
                RSGifFrames *frames = rsgMovieStepTimes(entry,file,tick,job);
                if (frames) {
                    frames.generator = gifGenerator(frames.movie,0).generator;
                    int64_t displayed = -1;
                    if (gifFrame(frames,tick,job,&sample,&displayed) ||
                        displayed != gifTicks(gifFixtureTime(2))) sample = nil;
                }
            } @catch (NSException *error) { sample = nil; }
            dispatch_async(dispatch_get_main_queue(), ^{ pixels = sample; done = YES; });
        }
    });
    if (!movieProbeWait(s,^BOOL{ return done; }) || !pixels || ![s available] ||
        gifTicks(s.player.currentTime) != tick) return 93;
    NSData *png = movieProbeRender(s,(__bridge CGImageRef)pixels);
    if (!movieProbeWrite(path,png)) return 94;
    [s seekTick:0 resume:NO looping:NO];
    if (!movieProbeWait(s,^BOOL{ return !s.seeking; })) return 95;
    puts("Movie preview PNG captured from the offscreen controls and decoded synthetic frame.");
    return 0;
}
