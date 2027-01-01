#pragma once
typedef struct { float x,y,width,height; } RSFRect;
typedef struct { RSFRect primary,properties; } RSFCaptureBars;
_Static_assert(sizeof(RSFCaptureBars) == 32, "capture bars ABI");
extern RSFCaptureBars rustshot_capture_bars(RSFRect,RSFRect,RSFRect,bool,RSFRect,float);
typedef struct { RSFRect row,panel; float trigger,tipX; uint32_t above; } RSFBarLayout;
_Static_assert(sizeof(RSFBarLayout) == 44, "selection toolbar ABI");
extern RSFBarLayout rustshot_selection_bar(float,float,RSFRect,RSFRect,RSFRect,float,float);
extern RSFRect rustshot_selection_size_popup(RSFRect,RSFRect,RSFRect,RSFRect,RSFRect,RSFRect,float,float);
static RSFRect rsfRect(NSRect box) {
    return (RSFRect){box.origin.x,box.origin.y,box.size.width,box.size.height};
}

// The flyout owns only a tentative style. The canvas remains the sole
// owner of the committed appearance and undo history.
typedef struct {
    float width,height,radius,stroke,offset,blur,opacity;
    uint32_t face,border,shadow;
} RSFThumbnail;
extern RSFThumbnail rustshot_finish_thumbnail(RSFStyle);
extern uint32_t rustshot_finish_wheel(uint32_t,float *,float);

static RSFStyle rsfSavedLook(uint32_t look) {
    if (look >= RSFCount) look = 0;
    return rsfProfile ? rsfProfile->slots[look] : rustshot_finish_preset(look);
}

static NSColor *rsfInk(uint32_t rgb, CGFloat alpha) {
    return [NSColor colorWithSRGBRed:((rgb>>16)&255)/255. green:((rgb>>8)&255)/255.
                               blue:(rgb&255)/255. alpha:alpha];
}

@interface RSFLookButton : RSEBarButton
@property RSFStyle sample;
@property BOOL tile, inspecting;
@property uint32_t look;
@end
@implementation RSFLookButton
- (void)drawRect:(NSRect)dirty {
    NSRect b = self.bounds;
    BOOL hot = self.hovered || self.inspecting || [self.cell isHighlighted];
    if (self.selectedTool || (hot && self.enabled)) {
        [rseBarColour(self,self.selectedTool ? RSESelected : RSEHover) setFill];
        [[NSBezierPath bezierPathWithRoundedRect:b xRadius:6 yRadius:6] fill];
    }
    if (self.tile && self.selectedTool) {
        [rseBarColour(self,RSEAccent) setStroke];
        [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(b,.5,.5) xRadius:6 yRadius:6] stroke];
    }
    CGFloat x = self.tile ? NSMidX(b)-12 : 5;
    NSRect track = NSMakeRect(x,NSMidY(b)-9,24,18);
    [rseBarColour(self,RSETrack) setFill];
    [[NSBezierPath bezierPathWithRoundedRect:track xRadius:4 yRadius:4] fill];
    RSFThumbnail icon = rustshot_finish_thumbnail(self.sample);
    NSRect face = NSMakeRect(NSMidX(track)-icon.width/2,NSMidY(track)-icon.height/2,icon.width,icon.height);
    NSBezierPath *card = [NSBezierPath bezierPathWithRoundedRect:face xRadius:icon.radius yRadius:icon.radius];
    [NSGraphicsContext saveGraphicsState];
    if (icon.opacity > 0) {
        NSShadow *shadow = [NSShadow new];
        shadow.shadowColor = rsfInk(icon.shadow,icon.opacity);
        shadow.shadowBlurRadius = icon.blur;
        shadow.shadowOffset = NSMakeSize(0,-icon.offset);
        [shadow set];
    }
    [rsfInk(icon.face,self.enabled ? 1 : .4) setFill];
    [card fill];
    [NSGraphicsContext restoreGraphicsState];
    if (icon.stroke > 0) {
        [rsfInk(icon.border,self.enabled ? 1 : .4) setStroke];
        card.lineWidth = icon.stroke;
        [card stroke];
    }
    if (self.tile) return;
    NSColor *ink = rseBarColour(self,self.enabled ? RSEForeground : RSEMuted);
    if (NSWidth(b) >= 80) {
        NSDictionary *attrs = @{ NSFontAttributeName:[NSFont systemFontOfSize:12],
                                  NSForegroundColorAttributeName:ink };
        CGFloat h = [self.title sizeWithAttributes:attrs].height;
        [self.title drawAtPoint:NSMakePoint(33,floor(NSMidY(b)-h/2)) withAttributes:attrs];
    }
    if (NSWidth(b) >= 48)
        rseDrawIcon(rseSharedIcon(@(RSEBarAngleCaret)),NSMakeRect(NSWidth(b)-15,NSMidY(b)-5,10,10),ink);
}
@end

@interface RSFLookStrip : RSEStrip
@property(copy) NSArray *context;
@property NSRect rootFrame;
@property(weak) RSFLookButton *inspected;
@end
@implementation RSFLookStrip
- (void)removeFromSuperview {
    self.superview.needsDisplay = YES;
    self.inspected = nil;
    [super removeFromSuperview];
}
@end
