// Native controls forward actions to the existing canvas. Layout, palette,
// hover timing and popup placement all come from the GPUI toolbar model.
typedef struct { uint32_t kind, index; float x, y, width, height; } RSEBarItem;
extern size_t rustshot_toolbar_layout(size_t,float,RSEBarItem *,size_t);
extern uint32_t rustshot_toolbar_color(bool,size_t);
extern bool rustshot_toolbar_popup(float,float,const float *,const float *,float,float,size_t,float *);
extern uint32_t rustshot_popup_delay(bool);

enum { RSEBackground, RSEForeground, RSEMuted, RSEBorder, RSEHover, RSESelected, RSEAccent };

static NSColor *rseBarColour(NSView *host, NSUInteger index) {
    BOOL light = ![[host.effectiveAppearance bestMatchFromAppearancesWithNames:
        @[NSAppearanceNameAqua,NSAppearanceNameDarkAqua]] isEqual:NSAppearanceNameDarkAqua];
    unsigned rgb = rustshot_toolbar_color(light,index);
    return [NSColor colorWithSRGBRed:(rgb>>16)/255. green:((rgb>>8)&255)/255. blue:(rgb&255)/255. alpha:1];
}

// Scope the alpha mask to this image, not the entire transparent overlay.
static void rseDrawIcon(NSImage *mask, NSRect frame, NSColor *ink) {
    if (!mask) return;
    NSImage *icon = [NSImage imageWithSize:frame.size flipped:NO drawingHandler:^BOOL(NSRect area) {
        [mask drawInRect:area];
        [ink setFill];
        NSRectFillUsingOperation(area,NSCompositingOperationSourceIn);
        return YES;
    }];
    [icon drawInRect:frame fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
            fraction:1 respectFlipped:YES hints:nil];
}

@interface RSEBarButton : NSButton
@property BOOL compact, selectedTool, hovered;
@property(copy) NSString *keyBadge;
@property(copy) void (^over)(NSButton *,BOOL);
@property(strong) NSTrackingArea *tracking;
@property(strong) NSColor *swatch;
@property CGFloat glyphSize;
@property(copy) void (^secondaryClick)(void);
@end
@implementation RSEBarButton
- (void)rightMouseDown:(NSEvent *)event {
    if (self.enabled && self.secondaryClick) self.secondaryClick();
    else [super rightMouseDown:event];
}
- (void)updateTrackingAreas {
    if (self.tracking) [self removeTrackingArea:self.tracking];
    self.tracking = [[NSTrackingArea alloc] initWithRect:NSZeroRect
        options:NSTrackingInVisibleRect|NSTrackingActiveInKeyWindow|NSTrackingMouseEnteredAndExited
        owner:self userInfo:nil];
    [self addTrackingArea:self.tracking];
    [super updateTrackingAreas];
}
- (void)mouseEntered:(NSEvent *)event {
    self.hovered = YES;
    self.needsDisplay = YES;
    if (self.enabled && self.over) self.over(self,YES);
}
- (void)mouseExited:(NSEvent *)event {
    self.hovered = NO;
    self.needsDisplay = YES;
    if (self.over) self.over(self,NO);
}
- (void)setHidden:(BOOL)hidden {
    if (hidden) self.hovered = NO;
    [super setHidden:hidden];
}
- (void)resetCursorRects {
    if (self.compact && self.enabled) [self addCursorRect:self.bounds cursor:NSCursor.pointingHandCursor];
    else [super resetCursorRects];
}
- (void)drawRect:(NSRect)dirty {
    if (!self.compact) { [super drawRect:dirty]; return; }
    NSRect b = self.bounds;
    if (self.tag == RSEBarSeparator) {
        [rseBarColour(self,RSEBorder) setFill];
        NSRectFill(NSMakeRect(floor(NSMidX(b)),5,1,NSHeight(b)-10));
        return;
    }
    if (self.selectedTool || (self.enabled && (self.hovered || [self.cell isHighlighted]))) {
        [rseBarColour(self,self.selectedTool ? RSESelected : RSEHover) setFill];
        [[NSBezierPath bezierPathWithRoundedRect:b xRadius:6 yRadius:6] fill];
    }
    NSColor *ink = rseBarColour(self,self.selectedTool ? RSEAccent : RSEForeground);
    if (!self.enabled) ink = [ink colorWithAlphaComponent:.3];
    if (self.swatch) {
        NSRect disk = NSInsetRect(b,5,5);
        NSBezierPath *circle = [NSBezierPath bezierPathWithOvalInRect:disk];
        [self.swatch setFill]; [circle fill];
        [[ink colorWithAlphaComponent:.35] setStroke]; [circle stroke];
        if (self.selectedTool) {
            [ink setStroke];
            [[NSBezierPath bezierPathWithOvalInRect:NSInsetRect(disk,-2,-2)] stroke];
        }
    } else if (self.image) {
        CGFloat size = self.glyphSize ?: 20;
        rseDrawIcon(self.image,NSMakeRect(NSMidX(b)-size/2,NSMidY(b)-size/2,size,size),ink);
    } else {
        NSDictionary *a = @{NSFontAttributeName:[NSFont systemFontOfSize:12], NSForegroundColorAttributeName:ink};
        NSSize size = [self.title sizeWithAttributes:a];
        [self.title drawAtPoint:NSMakePoint(floor(NSMidX(b)-size.width/2),floor(NSMidY(b)-size.height/2)) withAttributes:a];
    }
    if (self.enabled && self.hovered && self.keyBadge.length) {
        NSDictionary *a = @{NSFontAttributeName:[NSFont systemFontOfSize:9 weight:NSFontWeightSemibold],
                             NSForegroundColorAttributeName:rseBarColour(self,RSEMuted)};
        NSSize size = [self.keyBadge sizeWithAttributes:a];
        [self.keyBadge drawAtPoint:NSMakePoint(NSWidth(b)-size.width-1,self.isFlipped ? NSHeight(b)-size.height : 0)
                   withAttributes:a];
    }
}
@end

@interface RSEOverlayHint : NSTextField
@end
@implementation RSEOverlayHint
- (void)setStringValue:(NSString *)value {
    [super setStringValue:value];
    self.alphaValue = 1;
}
@end

// Only the grip accepts a drag. A click in a gap never starts a new selection.
@interface RSEStrip : NSView
@property NSRect grip;
@property(strong) NSArray<NSValue *> *lines;
@property(copy) void (^moveBar)(NSPoint);
@property(copy) void (^overPanel)(BOOL);
@property(strong) NSTrackingArea *tracking;
@property NSPoint anchor;
@property BOOL moving;
@property(strong) RSEStrip *selectionStrip, *properties, *flyout;
@property NSUInteger hoverEpoch;
@property(weak) NSButton *flyoutOwner;
@property CGFloat tipX;
@property BOOL above;
- (void)dismiss;
@end
@implementation RSEStrip
- (BOOL)isFlipped { return YES; }
- (void)setHidden:(BOOL)value {
    [super setHidden:value];
    if (self.selectionStrip) self.selectionStrip.hidden = value || NSIsEmptyRect(self.selectionStrip.frame);
    if (self.properties) self.properties.hidden = value || NSIsEmptyRect(self.properties.frame);
    if (value) [self dismiss];
}
- (void)dismiss {
    self.hoverEpoch++;
    [self.flyout removeFromSuperview];
    self.flyout = nil;
    self.flyoutOwner = nil;
}
- (void)updateTrackingAreas {
    if (self.tracking) [self removeTrackingArea:self.tracking];
    if (self.overPanel) {
        self.tracking = [[NSTrackingArea alloc] initWithRect:NSZeroRect
            options:NSTrackingInVisibleRect|NSTrackingActiveInKeyWindow|NSTrackingMouseEnteredAndExited
            owner:self userInfo:nil];
        [self addTrackingArea:self.tracking];
    }
    [super updateTrackingAreas];
}
- (void)mouseEntered:(NSEvent *)event { if (self.overPanel) self.overPanel(YES); }
- (void)mouseExited:(NSEvent *)event { if (self.overPanel) self.overPanel(NO); }
- (void)resetCursorRects {
    [self addCursorRect:self.bounds cursor:NSCursor.arrowCursor];
    if (!NSIsEmptyRect(self.grip)) [self addCursorRect:self.grip cursor:NSCursor.openHandCursor];
}
- (void)mouseDown:(NSEvent *)event {
    self.anchor = [self convertPoint:event.locationInWindow fromView:nil];
    self.moving = self.moveBar && NSPointInRect(self.anchor,self.grip);
    [self dismiss];
}
- (void)mouseDragged:(NSEvent *)event {
    if (!self.moving || !self.moveBar) return;
    NSPoint p = [self.superview convertPoint:event.locationInWindow fromView:nil];
    self.moveBar(NSMakePoint(p.x-self.anchor.x,p.y-self.anchor.y));
}
- (void)mouseUp:(NSEvent *)event { self.moving = NO; }
- (void)rightMouseDown:(NSEvent *)event {}
- (void)scrollWheel:(NSEvent *)event {}
- (void)drawRect:(NSRect)dirty {
    NSRect body = self.bounds;
    if (self.tipX) {
        body.size.height -= 8;
        if (!self.above) body.origin.y += 8;
    }
    NSBezierPath *panel = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(body,.5,.5) xRadius:8 yRadius:8];
    [rseBarColour(self,RSEBackground) setFill];
    [panel fill];
    [rseBarColour(self,RSEBorder) setStroke];
    [panel stroke];
    if (self.tipX) {
        CGFloat y = self.above ? NSMaxY(body)-1 : NSMinY(body)+1;
        NSBezierPath *tip = [NSBezierPath bezierPath];
        [tip moveToPoint:NSMakePoint(self.tipX-7,y)];
        [tip lineToPoint:NSMakePoint(self.tipX,self.above ? NSHeight(self.bounds) : 0)];
        [tip lineToPoint:NSMakePoint(self.tipX+7,y)];
        [tip fill]; [tip stroke];
    }
    [rseBarColour(self,RSEBorder) setFill];
    for (NSValue *line in self.lines) NSRectFill(line.rectValue);
    if (!NSIsEmptyRect(self.grip)) {
        rseDrawIcon(rseSharedIcon(@(RSEBarGrip)),NSInsetRect(self.grip,2,6),rseBarColour(self,RSEMuted));
    }
}
@end
