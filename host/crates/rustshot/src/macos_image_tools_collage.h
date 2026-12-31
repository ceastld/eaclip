// A preview owns a frozen, orientation-correct result. A successful save
// encodes those exact pixels without re-opening any source for decoding.
static dispatch_queue_t collageQueue(void) {
    static dispatch_queue_t queue;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        queue = dispatch_queue_create("cc.alinko.eaclip.collage",
            dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL,QOS_CLASS_USER_INITIATED,0));
    });
    return queue;
}

static int planImages(NSArray *sources, ToolOptions options, Planner planner, ToolLimits limits,
                      atomic_bool *cancel, NSMutableArray *images, ToolPlacement *cells,
                      ToolSize *canvas, struct stat *stamps) {
    if (!planner || sources.count < 2 || sources.count > limits.items || !cells) return ToolCount;
    NSMutableData *sizes = [NSMutableData dataWithLength:sources.count * sizeof(ToolSize)];
    ToolSize *input = sizes.mutableBytes;
    if (!input) return ToolSizeError;
    uint64_t remaining = limits.pixels;
    for (NSUInteger i=0; i<sources.count; ++i) @autoreleasepool {
        if (atomic_load(cancel)) return ToolCancel;
        int status = readStampedImage(sources[i],limits,&remaining,images,&input[i],
                                      stamps ? &stamps[i] : NULL);
        if (status) return status;
    }
    if (atomic_load(cancel)) return ToolCancel;
    if (!planner(sizes.bytes,sources.count,options.mode,options.columns,options.gap,options.sizing,
                 options.alignment,cells,canvas) || !canvas->width || !canvas->height ||
        canvas->width > limits.side || canvas->height > limits.side ||
        (uint64_t)canvas->width*canvas->height > limits.pixels) return ToolSizeError;
    return ToolOK;
}

static id collageRaster(NSArray *images, ToolSize canvas, const ToolPlacement *cells,
                        ToolOptions options, atomic_bool *cancel) {
    if (options.background > 2 || options.filter > 1 || !images.count || !cells || atomic_load(cancel) ||
        !canvas.width || !canvas.height || canvas.width > 65535 || canvas.height > 65535 ||
        (uint64_t)canvas.width*canvas.height > 32000000)
        return nil;
    CGContextRef context = newBitmap(canvas);
    if (!context) return nil;
    @try {
        CGRect bounds = CGRectMake(0,0,canvas.width,canvas.height);
        if (options.background) {
            CGFloat gray = options.background == 1 ? 1. : 32./255.;
            CGContextSetRGBFillColor(context,gray,gray,gray,1);
            CGContextFillRect(context,bounds);
        } else CGContextClearRect(context,bounds);
        CGContextSetInterpolationQuality(context,options.filter ? kCGInterpolationNone : kCGInterpolationHigh);
        for (NSUInteger i=0; i<images.count; ++i) {
            if (atomic_load(cancel)) return nil;
            ToolPlacement p = cells[i];
            if (!p.width || !p.height || (uint64_t)p.x+p.width > canvas.width ||
                (uint64_t)p.y+p.height > canvas.height) return nil;
            // Rust places from the top left. Quartz starts at the bottom.
            CGRect rect = CGRectMake(p.x,canvas.height-p.y-p.height,p.width,p.height);
            CGContextDrawImage(context,rect,(__bridge CGImageRef)images[i]);
        }
        return atomic_load(cancel) ? nil : CFBridgingRelease(CGBitmapContextCreateImage(context));
    } @finally { CGContextRelease(context); }
}

static id collageThumbnail(CGImageRef source) {
    if (!source) return nil;
    size_t w = CGImageGetWidth(source), h = CGImageGetHeight(source);
    if (!w || !h) return nil;
    CGFloat scale = MIN(1.,MIN(480./w,300./h));
    ToolSize size = {(uint32_t)MAX(1,round(w*scale)),(uint32_t)MAX(1,round(h*scale))};
    CGContextRef context = newBitmap(size);
    if (!context) return nil;
    @try {
        CGContextSetBlendMode(context,kCGBlendModeCopy);
        CGContextSetInterpolationQuality(context,kCGInterpolationHigh);
        CGContextDrawImage(context,CGRectMake(0,0,size.width,size.height),source);
        return CFBridgingRelease(CGBitmapContextCreateImage(context));
    } @finally { CGContextRelease(context); }
}

@interface RSCollage : NSObject {
    @public atomic_bool cancelled;
}
@property(nonatomic,copy) NSArray *sources;
@property(nonatomic) ToolOptions options;
@property(nonatomic,strong) NSData *stamps;
@property(nonatomic,strong) id pixels, thumbnail;
@property(nonatomic) ToolSize canvas;
- (instancetype)initWithSources:(NSArray *)sources options:(ToolOptions)options;
- (int)prepare:(Planner)planner limits:(ToolLimits)limits;
- (BOOL)matches:(NSArray *)sources options:(ToolOptions)options;
- (BOOL)unchanged:(atomic_bool *)cancel;
@end

@implementation RSCollage
- (instancetype)initWithSources:(NSArray *)sources options:(ToolOptions)options {
    if (!(self = [super init])) return nil;
    atomic_init(&cancelled,false);
    _sources = [sources copy];
    _options = options;
    return self;
}
- (int)prepare:(Planner)planner limits:(ToolLimits)limits {
    if (_options.mode > RSLongImage || _sources.count < 2 || _sources.count > limits.items) return ToolCount;
    if (atomic_load(&cancelled)) return ToolCancel;
    @autoreleasepool {
        NSMutableArray *images = [NSMutableArray arrayWithCapacity:_sources.count];
        NSMutableData *cells = [NSMutableData dataWithLength:_sources.count*sizeof(ToolPlacement)];
        NSMutableData *stamps = [NSMutableData dataWithLength:_sources.count*sizeof(struct stat)];
        if (!stamps.mutableBytes) return ToolSizeError;
        int status = planImages(_sources,_options,planner,limits,&cancelled,images,
                                cells.mutableBytes,&_canvas,stamps.mutableBytes);
        if (status) return status;
        _stamps = stamps;
        _pixels = collageRaster(images,_canvas,cells.bytes,_options,&cancelled);
    }
    if (atomic_load(&cancelled)) return ToolCancel;
    _thumbnail = collageThumbnail((__bridge CGImageRef)_pixels);
    if (atomic_load(&cancelled)) return ToolCancel;
    return _thumbnail ? ToolOK : ToolSizeError;
}
- (BOOL)matches:(NSArray *)sources options:(ToolOptions)o {
    return !atomic_load(&cancelled) && _pixels && _thumbnail && _options.mode == o.mode &&
        _options.columns == o.columns && _options.gap == o.gap && _options.sizing == o.sizing &&
        _options.alignment == o.alignment && _options.background == o.background &&
        _options.filter == o.filter && [_sources isEqualToArray:sources];
}
- (BOOL)unchanged:(atomic_bool *)cancel {
    if (_stamps.length != _sources.count*sizeof(struct stat)) return NO;
    const struct stat *stamps = _stamps.bytes;
    for (NSUInteger i=0; i<_sources.count; i++) @autoreleasepool {
        if (atomic_load(cancel) || atomic_load(&cancelled)) return NO;
        id input = _sources[i];
        if ([input isKindOfClass:RSHistoryImage.class]) continue; // Owned immutable snapshot
        NSURL *url = input;
        int fd = gLocal(url.path,NO);
        if (fd < 0) return NO;
        struct stat st;
        BOOL ok = !fstat(fd,&st) && sameCollageFile(&st,&stamps[i]);
        close(fd);
        if (!ok) return NO;
    }
    return YES;
}
@end

@interface RSCollageView : NSView
@property(nonatomic,strong) NSImage *image;
@end

@implementation RSCollageView
- (void)drawRect:(NSRect)dirty {
    NSRect area = self.bounds;
    [NSColor.controlBackgroundColor setFill];
    NSRectFill(area);
    if (_image) {
        NSSize s = _image.size;
        CGFloat scale = MIN(NSWidth(area)/s.width,NSHeight(area)/s.height);
        NSRect rect = NSMakeRect(NSMidX(area)-s.width*scale/2,NSMidY(area)-s.height*scale/2,
                                 s.width*scale,s.height*scale);
        // Checkerboard is preview chrome only. Transparent PNGs stay transparent.
        [NSGraphicsContext saveGraphicsState];
        NSRectClip(rect);
        [[NSColor colorWithWhite:.80 alpha:1] setFill];
        NSRectFill(rect);
        [[NSColor colorWithWhite:.94 alpha:1] setFill];
        for (int y=0; y<NSHeight(rect); y+=7)
            for (int x=(y/7%2)*7; x<NSWidth(rect); x+=14)
                NSRectFill(NSMakeRect(NSMinX(rect)+x,NSMinY(rect)+y,7,7));
        [_image drawInRect:rect];
        [NSGraphicsContext restoreGraphicsState];
    }
    [NSColor.separatorColor setStroke];
    [NSBezierPath strokeRect:NSInsetRect(area,.5,.5)];
}
@end
