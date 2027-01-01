// Native controls forward actions to the existing canvas. Layout, palette,
// hover timing and popup placement all come from the GPUI toolbar model.
typedef struct { uint32_t kind, index; float x, y, width, height; } RSEBarItem;
extern size_t rustshot_toolbar_layout(size_t,float,RSEBarItem *,size_t);
extern uint32_t rustshot_toolbar_color(bool,size_t);
extern bool rustshot_toolbar_popup(float,float,const float *,const float *,float,float,size_t,float *);
enum { RSEPopupAngle, RSEPopupNumber, RSEPopupColour, RSEPopupChoice, RSEPopupColourOpacity, RSEPopupArrow, RSEPopupSize };
extern bool rustshot_property_choice_row(uint32_t,uint32_t,float *);
extern int32_t rustshot_arrow_segment(uint32_t,uint32_t);
typedef struct { float width,height,padding,gap,outer,pair,triple; } RSESegmentMetrics;
extern RSESegmentMetrics rustshot_segment_metrics(void);
static BOOL rseArrowSegment(NSInteger tag) { return tag >= RSEBarEndNone && tag <= RSEBarDashedLine; }
extern bool rustshot_property_popup(uint32_t,float,float,bool,const float *,const float *,float,float,float *);
extern uint32_t rustshot_property_colour(uint32_t);
extern uint32_t rustshot_property_swatch(uint32_t);
// FlyoutHover<NonZeroU32> in toolbar_popup.rs. Zero means no button. The
// entire state travels by value; only AppKit knows about the views.
typedef struct {
    uint32_t open, pending, overRoot;
    bool overPanel;
    uint64_t generation;
} RSEHoverState;
typedef struct { RSEHoverState state; uint32_t delayMS, changed; } RSEHoverReply;
_Static_assert(sizeof(RSEHoverState) == 24 && sizeof(RSEHoverReply) == 32, "Rust flyout ABI mismatch");
enum { RSEHoverEnter = 1, RSEHoverExit, RSEHoverPanelIn, RSEHoverPanelOut,
       RSEHoverShow, RSEHoverClose, RSEHoverTimer };
extern RSEHoverReply rustshot_popup_hover(RSEHoverState,uint32_t,uint32_t,uint64_t);
static uint32_t rseHoverKey(NSButton *button) {
    return button && button.tag >= 0 && button.tag < UINT32_MAX ? (uint32_t)button.tag+1 : 0;
}
extern size_t rustshot_image_toolbar_layout(size_t,float,float,bool,const float *,const float *,RSEBarItem *,size_t);
extern bool rustshot_image_toolbar_viewport(float,float,float,float *);
extern bool rustshot_image_commands(float,bool,RSEBarItem *,size_t);

enum { RSEBackground, RSEForeground, RSEMuted, RSEBorder, RSEHover, RSESelected, RSEAccent,
       RSETrack, RSETrackHover };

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
@property BOOL primaryAction, imageTile;
@property(copy) NSString *caption;
@property(copy) void (^expand)(NSButton *);
@property(copy) void (^secondaryClick)(void);
@end
@implementation RSEBarButton
- (void)mouseDown:(NSEvent *)event {
    if (self.expand && self.enabled && self.compact) {
        NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
        CGFloat edge = self.caption.length ? 17 : 13;
        if (p.x >= NSWidth(self.bounds)-edge && (self.isFlipped ? p.y : NSHeight(self.bounds)-p.y) <= edge) {
            self.expand(self);
            return;
        }
    }
    [super mouseDown:event];
}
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
    BOOL strong = self.primaryAction && self.enabled;
    BOOL segment = rseArrowSegment(self.tag);
    if (strong || self.selectedTool || (self.enabled && (self.hovered || [self.cell isHighlighted]))) {
        [rseBarColour(self,strong ? RSEAccent : self.selectedTool ? RSESelected : segment ? RSETrackHover : RSEHover) setFill];
        [[NSBezierPath bezierPathWithRoundedRect:b xRadius:6 yRadius:6] fill];
    }
    NSColor *ink = rseBarColour(self,self.selectedTool ? RSEAccent : segment && !self.hovered ? RSEMuted : RSEForeground);
    if (strong) ink = rseBarColour(self,RSEBackground);
    if (!self.enabled && self.tag != RSEBarScale && self.tag != RSEBarDimensions)
        ink = [ink colorWithAlphaComponent:.3];
    if (self.swatch) {
        NSRect disk = NSInsetRect(b,5,5);
        NSBezierPath *circle = [NSBezierPath bezierPathWithOvalInRect:disk];
        [self.swatch setFill]; [circle fill];
        [[ink colorWithAlphaComponent:.35] setStroke]; [circle stroke];
        if (self.selectedTool) {
            [ink setStroke];
            [[NSBezierPath bezierPathWithOvalInRect:NSInsetRect(disk,-2,-2)] stroke];
        }
    } else if (self.tag == RSEBarArrowPreset) {
        rseDrawIcon(self.image,NSMakeRect(7,NSMidY(b)-8,30,16),ink);
        rseDrawIcon(rseSharedIcon(@(RSEBarAngleCaret)),NSMakeRect(NSWidth(b)-15,NSMidY(b)-4,9,9),ink);
    } else if (self.image) {
        CGFloat size = self.glyphSize ?: 20;
        CGFloat x = NSMidX(b)-size/2, y = NSMidY(b)-size/2;
        if (self.caption.length) {
            BOOL stacked = self.imageTile;
            NSFont *font = [NSFont systemFontOfSize:stacked ? (NSWidth(b) > 60 ? 11 : 12) : 13
                                            weight:strong ? NSFontWeightSemibold : NSFontWeightRegular];
            NSDictionary *attrs = @{ NSFontAttributeName:font, NSForegroundColorAttributeName:ink };
            NSSize label = [self.caption sizeWithAttributes:attrs];
            CGFloat tx = NSMidX(b)-label.width/2, ty = NSMidY(b)-label.height/2;
            if (stacked) {
                y += self.isFlipped ? -9 : 9;
                ty += self.isFlipped ? 11 : -11;
            } else {
                x -= (label.width+6)/2;
                tx = x+size+6;
            }
            [self.caption drawAtPoint:NSMakePoint(floor(tx),floor(ty)) withAttributes:attrs];
        }
        rseDrawIcon(self.image,NSMakeRect(x,y,size,size),ink);
        if (self.expand) {
            rseDrawIcon(rseSharedIcon(@(RSEBarChevron)),
                NSMakeRect(NSWidth(b)-13,self.isFlipped ? 2 : NSHeight(b)-13,11,11),rseBarColour(self,RSEMuted));
        }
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

// Property fields and angle presets follow toolbar_widgets::value_field and
// capture_property_popups::preset_button, including their 28 pt hit area.
@interface RSEValueButton : RSEBarButton
@end
@implementation RSEValueButton
- (void)scrollWheel:(NSEvent *)event {}
- (void)drawRect:(NSRect)dirty {
    BOOL field = self.tag == RSEBarAngle || self.tag == RSEBarOpacity;
    BOOL active = self.selectedTool && !field;
    BOOL hover = self.enabled && (self.hovered || [self.cell isHighlighted]);
    NSRect b = self.bounds;
    [rseBarColour(self,active ? RSESelected : hover ? RSETrackHover : RSETrack) setFill];
    [[NSBezierPath bezierPathWithRoundedRect:b xRadius:6 yRadius:6] fill];
    if (field && self.selectedTool) {
        [rseBarColour(self,RSEAccent) setStroke];
        [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(b,.5,.5) xRadius:5.5 yRadius:5.5] stroke];
    }
    NSColor *ink = rseBarColour(self,active ? RSEAccent : RSEForeground);
    NSColor *muted = rseBarColour(self,RSEMuted);
    if (!self.enabled) {
        ink = [ink colorWithAlphaComponent:.4];
        muted = [muted colorWithAlphaComponent:.4];
    }
    NSDictionary *attrs = @{NSFontAttributeName:[NSFont systemFontOfSize:12], NSForegroundColorAttributeName:ink};
    NSSize label = [self.title sizeWithAttributes:attrs];
    CGFloat x = (NSWidth(b)-label.width)/2;
    if (field) {
        if (NSWidth(b) >= 80) rseDrawIcon(self.image,NSMakeRect(7,6,16,16),muted);
        x = NSWidth(b)-20-label.width;
        rseDrawIcon(rseSharedIcon(@(RSEBarAngleCaret)),NSMakeRect(NSWidth(b)-15,9,9,9),muted);
    } else if (self.image) {
        rseDrawIcon(self.image,NSMakeRect(floor(x-10),6,16,16),ink);
        x += 10;
    }
    [self.title drawAtPoint:NSMakePoint(floor(x),floor((NSHeight(b)-label.height)/2)) withAttributes:attrs];
}
@end

// Use the same row, icon, label and check positions as the GPUI menu.
@interface RSEChoiceRow : RSEBarButton
@property CGFloat iconX, iconWidth, labelX, checkX;
@property BOOL keyboardFocus;
@end
@implementation RSEChoiceRow
- (void)drawRect:(NSRect)dirty {
    BOOL active = self.selectedTool || self.state == NSControlStateValueMixed;
    BOOL hover = self.enabled && (self.hovered || self.keyboardFocus || [self.cell isHighlighted]);
    if (hover || active) {
        [rseBarColour(self,hover ? RSEHover : RSESelected) setFill];
        [[NSBezierPath bezierPathWithRoundedRect:self.bounds xRadius:6 yRadius:6] fill];
    }
    NSColor *ink = rseBarColour(self,active ? RSEAccent : RSEForeground);
    if (!self.enabled) ink = [ink colorWithAlphaComponent:.4];
    CGFloat y = (NSHeight(self.bounds)-self.glyphSize)/2;
    rseDrawIcon(self.image,NSMakeRect(self.iconX,y,self.iconWidth,self.glyphSize),ink);
    NSDictionary *attrs = @{ NSFontAttributeName:[NSFont systemFontOfSize:12.5], NSForegroundColorAttributeName:ink };
    NSSize label = [self.title sizeWithAttributes:attrs];
    [self.title drawAtPoint:NSMakePoint(self.labelX,floor((NSHeight(self.bounds)-label.height)/2)) withAttributes:attrs];
    if (self.selectedTool) rseDrawIcon(rseSharedIcon(@(RSEBarCheck)),NSMakeRect(self.checkX,y,16,16),ink);
    else if (self.state == NSControlStateValueMixed) {
        [ink setFill];
        NSRectFill(NSMakeRect(self.checkX+3,NSMidY(self.bounds)-1,10,2));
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
@property(copy) NSArray<NSValue *> *segmentTracks;
@property(copy) void (^moveBar)(NSPoint);
@property(copy) void (^overPanel)(BOOL);
@property(copy) void (^lookWheel)(NSEvent *);
@property(strong) NSTrackingArea *tracking;
@property NSPoint anchor;
@property BOOL moving;
@property(strong) RSEStrip *selectionStrip, *properties, *flyout, *footer;
@property BOOL band, legacy;
@property RSEHoverState hover;
@property(weak) NSButton *flyoutOwner;
@property(copy) NSArray *propertyContext;
@property uint32_t propertyKind;
@property NSPoint sizeTrigger;
@property CGFloat tipX;
@property BOOL above;
- (void)syncPropertiesVisibility;
- (void)detachFlyout;
- (void)dismiss;
@end
@implementation RSEStrip
- (BOOL)isFlipped { return YES; }
- (void)setHidden:(BOOL)value {
    [super setHidden:value];
    if (self.selectionStrip) self.selectionStrip.hidden = value || NSIsEmptyRect(self.selectionStrip.frame);
    [self syncPropertiesVisibility];
    if (self.footer) self.footer.hidden = value || NSIsEmptyRect(self.footer.frame);
    if (value) [self dismiss];
}
// If only one side fits, the flyout temporarily takes the property's
// place. Keep the geometry so dismiss and relayout restore it immediately.
- (void)syncPropertiesVisibility {
    if (!self.properties) return;
    NSRect frame = self.properties.frame;
    BOOL hide = self.hidden || NSIsEmptyRect(frame) ||
        (self.flyout && NSIntersectsRect(self.flyout.frame, frame));
    if (self.properties.hidden != hide) self.properties.hidden = hide;
}
- (void)dismiss {
    self.hover = rustshot_popup_hover(self.hover,RSEHoverClose,0,0).state;
    [self detachFlyout];
}
- (void)detachFlyout {
    if (self.flyoutOwner.tag == RSEFinish) {
        ((RSEBarButton *)self.flyoutOwner).selectedTool = NO;
        self.flyoutOwner.needsDisplay = YES;
    }
    if (self.flyout.propertyContext) {
        // The window's field editor is shared. Only restore the canvas if
        // the focus is still in this popup, never steal it from a new view.
        NSResponder *focus = self.window.firstResponder;
        if ([focus isKindOfClass:NSView.class] && [(NSView *)focus isDescendantOf:self.flyout])
            [self.window makeFirstResponder:self.superview];
        ((RSEBarButton *)self.flyoutOwner).selectedTool = NO;
        self.flyoutOwner.needsDisplay = YES;
    }
    self.flyout.overPanel = nil;
    [self.flyout removeFromSuperview];
    self.flyout = nil;
    self.flyoutOwner = nil;
    [self syncPropertiesVisibility];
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
- (void)scrollWheel:(NSEvent *)event {
    if (self.lookWheel) self.lookWheel(event);
}
- (void)drawRect:(NSRect)dirty {
    NSRect body = self.bounds;
    if (self.band) {
        [rseBarColour(self,RSEBackground) setFill];
        NSRectFill(body);
        [rseBarColour(self,RSEBorder) setFill];
        NSRectFill(NSMakeRect(0,NSHeight(body) == 32 ? 0 : NSHeight(body)-1,NSWidth(body),1));
        return;
    }
    if (self.tipX) {
        body.size.height -= 8;
        if (!self.above) body.origin.y += 8;
    }
    NSBezierPath *panel = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(body,.5,.5) xRadius:10 yRadius:10];
    [(self.legacy ? [NSColor colorWithWhite:.12 alpha:.97] : rseBarColour(self,RSEBackground)) setFill];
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
    if (self.segmentTracks.count) {
        [rseBarColour(self,RSETrack) setFill];
        for (NSValue *v in self.segmentTracks)
            [[NSBezierPath bezierPathWithRoundedRect:v.rectValue xRadius:8 yRadius:8] fill];
    }
    if (!NSIsEmptyRect(self.grip)) {
        rseDrawIcon(rseSharedIcon(@(RSEBarGrip)),NSInsetRect(self.grip,2,6),rseBarColour(self,RSEMuted));
    }
}
@end
