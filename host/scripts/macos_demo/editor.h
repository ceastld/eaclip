#import "frames.h"

// Only the source poster is drawn here. All selection, tools, preview and
// committed ink are drawn by the editor through the normal responder path.
static NSColor *ecPosterInk(unsigned rgb) {
    return [NSColor colorWithSRGBRed:(rgb>>16)/255.0 green:((rgb>>8)&255)/255.0 blue:(rgb&255)/255.0 alpha:1];
}

static void ecPosterText(NSString *text, CGFloat x, CGFloat y, CGFloat size, CGFloat weight,
                         CGFloat tracking, unsigned rgb) {
    [text drawAtPoint:NSMakePoint(x,y) withAttributes:@{
        NSFontAttributeName:[NSFont systemFontOfSize:size weight:weight],
        NSForegroundColorAttributeName:ecPosterInk(rgb), NSKernAttributeName:@(tracking)
    }];
}

static id ecEditorPoster(void) {
    CGContextRef g = rseBitmap(1200,750);
    if (!g) return nil;
    [NSGraphicsContext saveGraphicsState];
    @try {
        CGContextTranslateCTM(g,0,750);
        CGContextScaleCTM(g,1,-1);
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:g flipped:YES];
        const unsigned navy = 0x103454, paper = 0xfff9e9, coral = 0xff663a;
        [ecPosterInk(0x294b59) setFill];
        NSRectFill(NSMakeRect(0,0,1200,750));
        [ecPosterInk(paper) setFill];
        NSRectFill(NSMakeRect(76,42,1048,568));
        // Letterpress-style identity, event details and a fictitious ticket.
        for (int i=0;i<3;++i) {
            [ecPosterInk(i==2 ? coral : navy) setFill];
            [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(126+10*i,96-i*4,7,17+i*4)
                                             xRadius:3.5 yRadius:3.5] fill];
        }
        ecPosterText(@"QINGYU   /   DESIGN WEEK",172,92,16,NSFontWeightBold,1.3,navy);
        ecPosterText(@"2026",539,91,17,NSFontWeightBold,1.2,navy);
        [ecPosterInk(0xa6bcb9) setFill];
        NSRectFill(NSMakeRect(126,135,466,1));
        NSRectFill(NSMakeRect(126,494,466,1));
        ecPosterText(@"青屿设计周",120,156,85,NSFontWeightHeavy,1,navy);
        ecPosterText(@"让创意随潮汐生长",129,272,25,NSFontWeightMedium,4.5,0x19736e);
        ecPosterText(@"06.12 – 06.16",126,348,43,NSFontWeightBold,0,navy);
        ecPosterText(@"海岸艺术中心   /   一号展厅",129,416,22,NSFontWeightMedium,1.2,navy);
        ecPosterText(@"入场码",128,527,20,NSFontWeightSemibold,2,navy);
        [ecPosterInk(navy) setFill];
        [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(225,516,269,51) xRadius:8 yRadius:8] fill];
        ecPosterText(@"QY  7824  6316",246,523,27,NSFontWeightBold,2,paper);

        // A two-tone headland, setting sun, layered waves and glints on the sea.
        CGContextSaveGState(g);
        CGContextClipToRect(g,CGRectMake(650,42,474,568));
        [ecPosterInk(0x93dbd3) setFill];
        NSRectFill(NSMakeRect(650,42,474,568));
        [ecPosterInk(coral) setFill];
        [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(808,124,241,241)] fill];
        [ecPosterInk(0x087876) setFill];
        [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(492,242,384,376)] fill];
        [ecPosterInk(0x135977) setFill];
        [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(961,280,330,355)] fill];
        unsigned layers[] = {0xffe4ac,0x38bcb1,0x116e88,0x113957};
        for (int i=0;i<4;++i) {
            CGFloat y = 362+i*56, d = (i%2 ? -1 : 1)*67;
            NSBezierPath *wave = [NSBezierPath bezierPath];
            [wave moveToPoint:NSMakePoint(647,y)];
            [wave curveToPoint:NSMakePoint(1127,y-16)
                 controlPoint1:NSMakePoint(788,y+d) controlPoint2:NSMakePoint(959,y-d)];
            [wave lineToPoint:NSMakePoint(1127,612)];
            [wave lineToPoint:NSMakePoint(647,612)];
            [wave closePath];
            [ecPosterInk(layers[i]) setFill];
            [wave fill];
        }
        [ecPosterInk(paper) setFill];
        for (int i=0;i<10;++i) {
            CGFloat w = 96-7*i;
            NSRectFill(NSMakeRect(928-w/2+17*sin(i*1.8),370+i*12,w,3));
        }
        [ecPosterInk(navy) setStroke];
        for (int i=0;i<3;++i) {
            CGFloat x = 705+i*41, y = i==1 ? 143 : 164+i*6;
            NSBezierPath *wing = [NSBezierPath bezierPath];
            [wing moveToPoint:NSMakePoint(x,y)];
            [wing curveToPoint:NSMakePoint(x+19,y+9) controlPoint1:NSMakePoint(x+9,y) controlPoint2:NSMakePoint(x+13,y+3)];
            [wing curveToPoint:NSMakePoint(x+38,y-3) controlPoint1:NSMakePoint(x+22,y+2) controlPoint2:NSMakePoint(x+30,y-3)];
            wing.lineWidth = 3;
            [wing stroke];
        }
        ecPosterText(@"QY     26",686,556,15,NSFontWeightSemibold,2,paper);
        ecPosterText(@"FIRST LIGHT",936,556,15,NSFontWeightSemibold,2,paper);
        CGContextRestoreGState(g);
        return CFBridgingRelease(CGBitmapContextCreateImage(g));
    } @finally {
        [NSGraphicsContext restoreGraphicsState];
        CGContextRelease(g);
    }
}

// This demo owns a hidden window. Model its focus for guide placement
// without activating the test runner or sampling its desktop.
@interface ECDemoGuideCanvas : RSECanvas
@end
@implementation ECDemoGuideCanvas
- (BOOL)helpFocused { return YES; }
@end

#import "rotation.h"

// Exercise the live responder chain with an offscreen NSWindow. A detached
// view can check validation but cannot test the shared field editor.
static BOOL ecDemoSizePanel(RSECanvas *view, int index) {
    NSWindow *window = view.window;
    [view refresh];
    [view layoutSubtreeIfNeeded];
    NSRect crop = view.selection;
    NSButton *size = [view visibleCommand:view.overlay ? RSEBarSize : RSEBarDimensions];
    if (!size.enabled || ![size sendAction:size.action to:size.target]) return NO;
    [view layoutSubtreeIfNeeded];
    RSEStrip *popup = view.captureBar.flyout;
    if (window.visible || window.attachedSheet || popup.propertyKind != RSEPopupSize ||
        ![view currentPropertyPopup:popup]) return NO;
    if (!view.overlay && (NSIntersectsRect(popup.frame,view.captureBar.frame) ||
        NSIntersectsRect(popup.frame,view.captureBar.properties.frame))) return NO;
    RSESizeFields *form = (RSESizeFields *)popup.subviews.firstObject;
    if (![form isKindOfClass:RSESizeFields.class] || form.window != window ||
        !NSEqualRects(form.validatedCrop,crop)) return NO;
    BOOL first = YES;
    for (NSNumber *n in @[@0,@3,@0,@1]) {
        NSUInteger i = n.unsignedIntegerValue;
        NSTextField *field = form.fields[i];
        NSTextView *editor = (NSTextView *)field.currentEditor;
        if (!editor || window.firstResponder != editor) return NO;
        SEL key = first ? @selector(insertBacktab:) : @selector(insertTab:);
        first = NO;
        if (![form control:field textView:editor doCommandBySelector:key]) return NO;
    }
    NSTextField *width = form.fields[2];
    if (!width.currentEditor) return NO;
    ecDemoFrame(view,@"parameter",index,[width convertPoint:NSMakePoint(12,12) toView:view],NO);
    [form cancelOperation:nil];
    return !view.captureBar.flyout && NSEqualRects(view.selection,crop) &&
        !window.visible && !window.attachedSheet && window.firstResponder == view;
}

int rustshot_editor_demo(void) {
    if (!NSThread.isMainThread || ![NSApplication sharedApplication]) return 1;
    NSDictionary *profile = rseTestToolbarSettings;
    NSNumber *language = rseTestToolbarChinese;
    RSEWindow *window = [[RSEWindow alloc] initWithContentRect:NSMakeRect(0,0,1200,750)
        styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    window.restorable = NO;
    @try {
        rseTestToolbarSettings = nil;
        rseTestToolbarChinese = @YES;
        RSECanvas *v = [[RSECanvas alloc] initWithFrame:NSMakeRect(0,0,1200,750)];
        v.overlay = YES;
        v.source = ecEditorPoster();
        if (!v.source) return 2;
        // The selection completion handler queries the editor window for a
        // parked stitching canvas, even when the panel stays offscreen.
        window.contentView = v;
        [v configure];
        // Match the live editor's responder chain without showing the window.
        if (![window makeFirstResponder:v] || window.firstResponder != v || window.visible) return 23;
        [v layoutSubtreeIfNeeded];
        if (!NSEqualRects(v.frameForImage,v.bounds)) return 3;
        __block NSPoint pointer = NSMakePoint(366,245);
        NSPoint sunset = NSMakePoint(812,215);
        if (![v showLoupeAt:sunset] || !v.loupe.tile) return 31;
        ecDemoFrame(v,@"loupe",0,sunset,NO);
        [v hideLoupe];
        __block int frame = 0;
        void (^take)(BOOL) = ^(BOOL down) {
            @autoreleasepool {
                [v layoutSubtreeIfNeeded];
                ecDemoFrame(v,@"editor",frame++,pointer,down);
            }
        };
        void (^hold)(int) = ^(int count) {
            for (int i=0;i<count;++i) take(NO);
        };
        void (^move)(NSPoint,int,BOOL) = ^(NSPoint end,int count,BOOL drag) {
            NSPoint start = pointer;
            for (int i=1;i<=count;++i) {
                CGFloat t = (CGFloat)i/count;
                t = t*t*(3-2*t);
                pointer = NSMakePoint(start.x+(end.x-start.x)*t,start.y+(end.y-start.y)*t);
                if (drag) [v mouseDragged:rseLassoEvent(v,NSEventTypeLeftMouseDragged,pointer.x,pointer.y)];
                take(drag);
            }
        };
        void (^drag)(CGFloat,CGFloat,int) = ^(CGFloat x,CGFloat y,int count) {
            [v mouseDown:rseLassoEvent(v,NSEventTypeLeftMouseDown,pointer.x,pointer.y)];
            take(YES);
            move(NSMakePoint(x,y),count,YES);
            [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,x,y)];
            take(NO);
        };
        BOOL (^click)(RSETool,int) = ^BOOL(RSETool tool,int travel) {
            NSButton *button = [v visibleCommand:tool];
            if (!button.enabled || button.hidden || v.bar.hidden) return NO;
            NSPoint center = NSMakePoint(NSMidX(button.bounds),NSMidY(button.bounds));
            move([button convertPoint:center toView:v],travel,NO);
            [button highlight:YES];
            take(YES);
            [button highlight:NO];
            [v press:button];
            take(NO);
            return YES;
        };

        move(NSMakePoint(76,42),9,NO);
        drag(1124,610,18);
        hold(3);
        if (!NSEqualRects(v.selection,NSMakeRect(76,42,1048,568)) || !click(RSEArrow,8)) return 4;
        move(NSMakePoint(597,294),6,NO);
        drag(437,370,12);
        hold(4);
        // Select the visible Markup slot, then use its actual cycle key to
        // choose Highlighter. Hidden alternatives are not clickable controls.
        if (v.marks.lastObject.tool != RSEArrow || !click(RSEPen,7) || v.tool != RSEPen) return 5;
        [v showStripOptions:[v commandForTag:RSEPen]];
        if (![v.captureBar.flyout viewWithTag:RSEHighlight]) return 26;
        ecDemoFrame(v,@"flyout",0,pointer,NO);
        [v keyDown:rseSmokeDigit(@"3",0,NO)];
        [v layoutSubtreeIfNeeded];
        if (v.tool != RSEHighlight || [v.bar viewWithTag:RSEHighlight].hidden ||
            ![v.bar viewWithTag:RSEPen].hidden) return 24;
        if (!click(RSEColour,5) || !click(RSEColour,0)) return 25;
        move(NSMakePoint(135,380),6,NO);
        drag(407,380,12);
        hold(4);
        if (v.marks.lastObject.tool != RSEHighlight || !click(RSEMosaic,7)) return 6;
        move(NSMakePoint(234,520),6,NO);
        drag(485,562,10);
        hold(5);
        RSEMark *mask = v.marks.lastObject;
        if (mask.tool != RSEMosaic || !mask.mosaic || v.marks.count != 3 ||
            !click(RSEUndo,6) || v.marks.count != 2) return 7;
        hold(4);
        if (!click(RSERedo,3) || v.marks.lastObject != mask) return 8;
        hold(3);

        // Select the arrow, then Shift-click the marker stroke. Keep the
        // protected admission code outside both the selection and the form.
        void (^pick)(NSPoint,int,BOOL) = ^(NSPoint p,int travel,BOOL shift) {
            move(p,travel,NO);
            NSEvent *event = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown
                location:[v convertPoint:p toView:nil] modifierFlags:shift ? NSEventModifierFlagShift : 0
                timestamp:0 windowNumber:0 context:nil eventNumber:1 clickCount:1 pressure:1];
            [v mouseDown:event];
            take(YES);
            [v mouseUp:rseLassoEvent(v,NSEventTypeLeftMouseUp,p.x,p.y)];
            take(NO);
        };
        if (!click(RSEEdit,5)) return 11;
        pick(NSMakePoint(545,319),5,NO);
        pick(NSMakePoint(322,380),4,YES);
        if (v.picks.count != 2 || v.picks.firstObject.tool != RSEArrow ||
            v.picked.tool != RSEHighlight || !v.allowsCustomColour) return 12;
        NSUInteger history = v.history.count;
        NSButton *button = [v visibleCommand:RSEColour];
        if (!button.enabled || button.hidden) return 13;
        move([button convertPoint:NSMakePoint(NSWidth(button.bounds)-6,NSMidY(button.bounds)) toView:v],5,NO);
        [button highlight:YES];
        take(YES);
        [button highlight:NO];

        // Use the editor's form, control actions and guarded commit. Hosting
        // it inline in the hidden native view tree avoids presenting a sheet.
        RSEColourForm *form = [[RSEColourForm alloc] initWithColour:v.picked.colour
            opacity:v.currentOpacity cover:NO];
        BOOL (^commit)(RSEColourForm *) = v.colourCommit;
        NSBox *host = [[NSBox alloc] initWithFrame:NSMakeRect(697,114,NSWidth(form.frame)+4,NSHeight(form.frame)+4)];
        host.boxType = NSBoxCustom;
        host.titlePosition = NSNoTitle;
        host.contentViewMargins = NSZeroSize;
        host.cornerRadius = 10;
        host.fillColor = NSColor.windowBackgroundColor;
        host.borderColor = NSColor.separatorColor;
        host.borderWidth = 1;
        [v addSubview:host];
        NSView *body = host.contentView;
        [body addSubview:form];
        [form setFrameOrigin:NSMakePoint(NSMidX(body.bounds)-NSWidth(form.frame)/2,
                                         NSMidY(body.bounds)-NSHeight(form.frame)/2)];
        if (!body || form.window != window || window.visible || window.attachedSheet) return 14;
        hold(3);
        NSPoint (^knob)(NSSlider *) = ^NSPoint(NSSlider *slider) {
            NSRect rect = [(NSSliderCell *)slider.cell knobRectFlipped:slider.isFlipped];
            return [slider convertPoint:NSMakePoint(NSMidX(rect),NSMidY(rect)) toView:v];
        };
        void (^slide)(NSSlider *,CGFloat,int,int) = ^(NSSlider *slider,CGFloat value,int travel,int steps) {
            move(knob(slider),travel,NO);
            CGFloat start = slider.doubleValue;
            for (int i=1; i<=steps; ++i) {
                slider.doubleValue = start + (value-start)*i/steps;
                [slider sendAction:slider.action to:slider.target];
                pointer = knob(slider);
                take(YES);
            }
        };
        slide(form.hue,171,5,7);
        slide(form.opacity,50,4,4);
        if (!form.applyButton.enabled || !form.colourEdited || !form.opacityEdited || form.rgb == form.originalRGB)
            return 15;
        NSRect bounds = form.applyButton.bounds;
        move([form.applyButton convertPoint:NSMakePoint(NSMidX(bounds),NSMidY(bounds)) toView:v],4,NO);
        [form.applyButton highlight:YES];
        take(YES);
        [form.applyButton highlight:NO];
        [host removeFromSuperview];
        if (!commit(form) || v.history.count != history+1 || v.picks.count != 2 || v.marks.lastObject != mask)
            return 16;
        for (RSEMark *mark in v.picks)
            if (rseColourRGB(mark.colour) != form.rgb || rseMarkOpacity(mark) != 50) return 17;
        take(NO);
        pick(NSMakePoint(873,445),3,NO);
        if (v.picks.count || window.visible || window.attachedSheet) return 18;
        pointer = NSMakePoint(-1,-1);
        hold(8);

        // Keep the original timeline stable. Capture the live text controls,
        // the group selection and the finished canvas as separate previews.
        NSPoint anchor = NSMakePoint(731,423);
        RSEMark *note = rseEffectFixture(RSEText,anchor,anchor);
        note.label = @"开幕导览  10:00";
        note.fontSize = 30;
        note.colour = ecPosterInk(0xfff9e9);
        RSETextForm *style = [v textFormFor:note replacing:NO];
        if (!style) return 19;
        style.outline.hex.stringValue = @"#103454";
        [style.outline controlTextDidChange:nil];
        style.outline.slider.integerValue = 2;
        style.background.hex.stringValue = @"#116E88";
        [style.background controlTextDidChange:nil];
        style.background.slider.integerValue = 92;
        style.radius.integerValue = 9;
        if ([style.family itemWithTitle:@"Menlo"]) [style.family selectItemWithTitle:@"Menlo"];
        style.underline.state = NSControlStateValueOn;
        [style refreshDraft:style.radius];
        [form removeFromSuperview];
        host.frame = NSMakeRect(128,95,NSWidth(style.frame)+4,NSHeight(style.frame)+4);
        [v addSubview:host];
        [host.contentView addSubview:style];
        [style setFrameOrigin:NSMakePoint(1,1)];
        if (style.window != window || !style.applyButton.enabled) return 20;
        ecDemoFrame(host,@"style",0,pointer,NO);
        [host removeFromSuperview];
        [v applyText:[style result:NSModalResponseOK] replacing:nil];
        if (v.marks.count != 4 || v.marks.lastObject.tool != RSEText || !v.marks.lastObject.underline)
            return 21;
        v.tool = RSEEdit;
        v.picks = @[v.marks[0],v.marks[1]];
        rseEditGroup(v,RSEObjectGroup);
        if (!rseGroupSingle(v)) return 22;
        ecDemoFrame(v,@"style",1,pointer,NO);
        v.picks = nil;
        [v refresh];
        ecDemoFrame(v,@"style",2,pointer,NO);
        // Drive the live selection row. The first frame is transient,
        // the second uses the same look committed via the actual tile.
        [v layoutSubtreeIfNeeded];
        RSFLookButton *appearance = (RSFLookButton *)[v.captureBar.selectionStrip viewWithTag:RSEFinish];
        [v pressStripButton:appearance];
        RSFLookStrip *looks = v.currentFinishPicker;
        if (looks.subviews.count != RSFCount) return 80;
        RSFLookButton *windowLook = (RSFLookButton *)looks.subviews[4];
        windowLook.over(windowLook,YES);
        if (rsfEnabled(v.finishStyle) || !rsfEnabled(v.shownFinishStyle)) return 81;
        NSPoint samplePoint = [windowLook convertPoint:NSMakePoint(20,22) toView:v];
        ecDemoFrame(v,@"style",3,samplePoint,NO);
        [v chooseFinishTile:windowLook];
        if (v.finishLook != 4 || !rsfEnabled(v.finishStyle) || v.captureBar.flyout) return 82;
        [v layoutSubtreeIfNeeded];
        ecDemoFrame(v,@"style",4,pointer,NO);
        [v invoke:RSEUndo];
        if (v.finishLook || rsfEnabled(v.finishStyle)) return 83;
        if (!ecDemoSizePanel(v,2)) return 84;
        // Render the actual standalone and pin editors using the same
        // synthetic poster and ink. Never open a file or create a real pin.
        [window setContentSize:NSMakeSize(1120,800)];
        for (int pin=0; pin<2; ++pin) {
            if (pin) [window setContentSize:NSMakeSize(540,540)];
            RSECanvas *image = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
            image.source = v.source;
            if (pin) image.applyToPin = ^NSString *(CGImageRef pixels, NSData *png,
                RSEPinDocument *doc, BOOL sensitive) { return @"fixture"; };
            window.contentView = image;
            [image configure];
            image.marks = v.marks;
            [image refresh];
            [image layoutSubtreeIfNeeded];
            if (!image.imageControls || window.visible || ![image visibleCommand:pin ? RSEApplyPin : RSEBarOpen])
                return 27;
            if (!ecDemoSizePanel(image,3+pin)) return 85+pin;
            if (!pin) {
                ecDemoFrame(image,@"image",0,pointer,NO);
                RSEBarButton *tool = (RSEBarButton *)[image visibleCommand:RSEBox];
                if (!tool.expand) return 28;
                tool.expand(tool);
                if (![image.captureBar.flyout viewWithTag:RSEOval]) return 29;
                ecDemoFrame(image,@"image",1,pointer,NO);
            } else {
                [image commitRectangle:NSMakeRect(76,42,1048,568)];
                [image refresh];
                ecDemoFrame(image,@"image",2,pointer,NO);
            }
        }
        // Use the same local corner sheet and commit as the visible property
        // strip. Keep this separate from the established movie timeline.
        [window setContentSize:NSMakeSize(1200,750)];
        RSECanvas *rect = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
        rect.overlay = YES;
        rect.source = v.source;
        window.contentView = rect;
        [rect configure];
        rect.selection = NSMakeRect(76,42,1048,568);
        rect.tool = RSEEdit;
        RSEMark *outline = rseEffectFixture(RSEBox,NSMakePoint(608,321),NSMakePoint(101,147));
        outline.colour = ecPosterInk(0xe6563c);
        outline.weight = 5;
        [rect commit:outline];
        [rect layoutSubtreeIfNeeded];
        RSECornerForm *radii = rect.cornerForm;
        if (!radii || ![rect visibleCommand:RSEBoxRadius].enabled) return 32;
        BOOL (^roundCorners)(RSECornerForm *) = rect.cornerCommit;
        [radii toggle:nil];
        rseCornerInput(radii,1,@"8");
        rseCornerInput(radii,2,@"44");
        rseCornerInput(radii,3,@"8");
        rseCornerInput(radii,0,@"44");
        [style removeFromSuperview];
        host.frame = NSMakeRect(678,110,NSWidth(radii.frame)+4,NSHeight(radii.frame)+4);
        [rect addSubview:host];
        [host.contentView addSubview:radii];
        [radii setFrameOrigin:NSMakePoint(1,1)];
        if (radii.window != window || !radii.applyButton.enabled || window.visible) return 33;
        ecDemoFrame(rect,@"corner",0,[radii.applyButton convertPoint:NSMakePoint(46,16) toView:rect],NO);
        [host removeFromSuperview];
        if (!roundCorners(radii) || !rseSameCorners(rect.picked.corners,(RSEBoxCorners){{44,8,44,8},1})) return 34;
        [rect layoutSubtreeIfNeeded];
        CGPoint handles[4];
        if (![rect cornerHandles:handles marks:rect.picks]) return 35;
        ecDemoFrame(rect,@"corner",1,handles[0],NO);

        // Open through the real button. Do not place a detached copy of
        // the form on top of the canvas, even for this offscreen fixture.
        [radii removeFromSuperview];
        // Record frames from the actual controls after each layout pass.
        __block int propertyFrame = 0;
        __block NSPoint at = NSMakePoint(608,321);
        void (^recordProperty)(BOOL) = ^(BOOL down) {
            @autoreleasepool {
                [rect layoutSubtreeIfNeeded];
                ecDemoFrame(rect,@"property",propertyFrame++,at,down);
            }
        };
        void (^until)(int) = ^(int stop) {
            while (propertyFrame < stop) recordProperty(NO);
        };
        void (^flyTo)(NSView *,int) = ^(NSView *view,int stop) {
            NSPoint start = at;
            NSPoint aim = [view convertPoint:NSMakePoint(NSMidX(view.bounds),NSMidY(view.bounds)) toView:rect];
            int count = stop-propertyFrame;
            for (int i=1;i<=count;i++) {
                CGFloat t = (CGFloat)i/count;
                t = t*t*(3-2*t);
                at = NSMakePoint(start.x+(aim.x-start.x)*t,start.y+(aim.y-start.y)*t);
                recordProperty(NO);
            }
        };
        BOOL (^hitProperty)(NSButton *,int) = ^BOOL(NSButton *button,int stop) {
            if (!button.enabled || button.hidden || button.window != window) return NO;
            flyTo(button,stop);
            [button highlight:YES];
            recordProperty(YES);
            [button highlight:NO];
            return [button sendAction:button.action to:button.target];
        };
        if (!hitProperty([rect visibleCommand:RSEWeight],16)) return 64;
        RSEParameterForm *widthForm = (RSEParameterForm *)rect.captureBar.flyout.subviews.firstObject;
        if (![widthForm isKindOfClass:RSEParameterForm.class] || rect.picked.weight != 5 ||
            ![rect currentPropertyPopup:rect.captureBar.flyout]) return 36;
        until(25);
        flyTo(widthForm.value,36);
        widthForm.value.stringValue = @"1";
        [widthForm refreshDraft:nil];
        until(41);
        widthForm.value.stringValue = @"17";
        [widthForm refreshDraft:nil];
        [rect layoutSubtreeIfNeeded];
        if (widthForm.window != window || window.visible || rect.picked.weight != 5) return 37;
        NSPoint input = [widthForm.value convertPoint:NSMakePoint(NSMidX(widthForm.value.bounds),
                                                                 NSMidY(widthForm.value.bounds)) toView:rect];
        ecDemoFrame(rect,@"parameter",0,input,NO);
        until(51);
        if (!hitProperty(widthForm.applyButton,62)) return 65;
        if (rect.captureBar.flyout || rect.picked.weight != 17 ||
            !rseSameCorners(rect.picked.corners,(RSEBoxCorners){{44,8,44,8},1})) return 38;
        [rect layoutSubtreeIfNeeded];
        ecDemoFrame(rect,@"parameter",1,NSMakePoint(671,232),NO);
        RSEBarButton *paletteButton = (RSEBarButton *)[rect visibleCommand:RSEColour];
        until(78);
        if (!hitProperty(paletteButton,90)) return 66;
        RSEStrip *palettePanel = rect.captureBar.flyout;
        if (![rect currentPropertyPopup:palettePanel] || palettePanel.propertyKind != RSEPopupColour) return 62;
        ecDemoFrame(rect,@"palette",0,[palettePanel convertPoint:NSMakePoint(106,63) toView:rect],NO);
        RSEBarButton *teal = nil;
        for (NSView *child in palettePanel.subviews) {
            if (child.tag == RSEBarSwatch && [child isKindOfClass:RSEBarButton.class] &&
                rseColourRGB(((RSEBarButton *)child).swatch) == 0x2bb8c8) teal = (RSEBarButton *)child;
        }
        until(104);
        if (!hitProperty(teal,118) || rect.captureBar.flyout || rect.picked.weight != 17 ||
            rseColourRGB(rect.picked.colour) != 0x2bb8c8) return 63;
        until(132);
        [rect invoke:RSEUndo];
        [rect layoutSubtreeIfNeeded];
        if (rect.picked.weight != 17 || rseColourRGB(rect.picked.colour) != 0xe6563c) return 67;
        until(144);
        if (propertyFrame != 144 || window.visible) return 68;

        // Trace the wave with the same selected mark and property button as
        // the live editor. The saved samples are still editable after smoothing.
        RSECanvas *curve = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
        curve.overlay = YES;
        curve.source = v.source;
        window.contentView = curve;
        [curve configure];
        curve.selection = NSMakeRect(76,42,1048,568);
        curve.tool = RSEEdit;
        RSEMark *wave = rseEffectFixture(RSEPolyline, NSMakePoint(680,238), NSMakePoint(1060,176));
        wave.path = [@[[NSValue valueWithPoint:NSMakePoint(774,157)],
                       [NSValue valueWithPoint:NSMakePoint(896,229)],
                       [NSValue valueWithPoint:NSMakePoint(981,134)],
                       [NSValue valueWithPoint:wave.end]] mutableCopy];
        wave.colour = ecPosterInk(0x103454);
        wave.smooth = NO;
        wave.weight = 7;
        [curve commit:wave];
        [curve refresh];
        [curve layoutSubtreeIfNeeded];
        RSEBarButton *smoothButton = (RSEBarButton *)[curve visibleCommand:RSEBarSmooth];
        if (!smoothButton.enabled || curve.picked.tool != RSEPolyline || curve.picked.smooth) return 39;
        NSPoint smoothPointer = [smoothButton convertPoint:NSMakePoint(NSMidX(smoothButton.bounds),
                                                                NSMidY(smoothButton.bounds)) toView:curve];
        ecDemoFrame(curve,@"smooth",0,smoothPointer,NO);
        [curve pressStripButton:smoothButton];
        [curve layoutSubtreeIfNeeded];
        if (!curve.picked.smooth || curve.picked.path.count != 4) return 40;
        ecDemoFrame(curve,@"smooth",1,smoothPointer,NO);

        // Render both blend modes on the same synthetic date label. Only
        // the real property-strip action changes the selected highlight.
        RSECanvas *ink = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
        ink.overlay = YES;
        ink.source = v.source;
        window.contentView = ink;
        [ink configure];
        ink.selection = NSMakeRect(76,42,1048,568);
        ink.tool = RSEEdit;
        RSEMark *dateBox = rseEffectFixture(RSEHighlightBox,NSMakePoint(115,339),NSMakePoint(431,408));
        dateBox.colour = ecPosterInk(0xffd43b);
        dateBox.blend = RSEBlendMultiply;
        dateBox.opacity = @100;
        [ink commit:dateBox];
        [ink refresh];
        for (int mode=0;mode<2;++mode) {
            [ink layoutSubtreeIfNeeded];
            RSEBarButton *active = (RSEBarButton *)[ink visibleCommand:mode ? RSEBarAlpha : RSEBarMultiply];
            if (!active.enabled || !active.selectedTool || !active.image ||
                ink.picked.blend != (mode ? RSEBlendAlpha : RSEBlendMultiply)) return 41;
            NSPoint center = NSMakePoint(NSMidX(active.bounds),NSMidY(active.bounds));
            ecDemoFrame(ink,@"blend",mode,[active convertPoint:center toView:ink],NO);
            if (!mode) [ink pressStripButton:(RSEBarButton *)[ink visibleCommand:RSEBarAlpha]];
        }
        // Change only the radius of the selected highlighter. The first
        // frame shows an uncommitted draft on the original square mark.
        [ink pressStripButton:(RSEBarButton *)[ink visibleCommand:RSEBarMultiply]];
        [ink layoutSubtreeIfNeeded];
        [ink pressStripButton:(RSEBarButton *)[ink visibleCommand:RSEUniformRadius]];
        RSEParameterForm *radiusForm = (RSEParameterForm *)ink.captureBar.flyout.subviews.firstObject;
        if (![radiusForm isKindOfClass:RSEParameterForm.class] || ![ink currentPropertyPopup:ink.captureBar.flyout] ||
            ink.picked.corners.values[0]) return 59;
        radiusForm.value.stringValue = @"28";
        [radiusForm refreshDraft:nil];
        [ink layoutSubtreeIfNeeded];
        if (radiusForm.window != window || window.visible || !radiusForm.applyButton.enabled) return 60;
        NSPoint radiusPoint = [radiusForm.applyButton convertPoint:NSMakePoint(32,12) toView:ink];
        ecDemoFrame(ink,@"radius",0,radiusPoint,NO);
        [radiusForm confirm:nil];
        if (ink.captureBar.flyout || !rseSameCorners(ink.picked.corners,rseLinkedCorners(28)) ||
            ink.picked.blend != RSEBlendMultiply || rseMarkOpacity(ink.picked) != 100) return 61;
        [ink layoutSubtreeIfNeeded];
        ecDemoFrame(ink,@"radius",1,NSMakePoint(446,388),NO);
        // Use a fresh, in-memory profile so neither the old highlight nor
        // user preferences can affect the line-mode and numbering controls.
        RSECanvas *stroke = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
        stroke.overlay = YES;
        stroke.source = v.source;
        stroke.toolPresets = [RSEToolPresets new];
        [stroke.toolPresets remember:RSENumber changes:@{@"font":@28, @"family":@"Menlo", @"regular":@1}];
        window.contentView = stroke;
        [stroke configure];
        stroke.selection = NSMakeRect(76,42,1048,568);
        stroke.tool = RSEHighlight;
        [stroke refresh];
        [stroke layoutSubtreeIfNeeded];
        [stroke pressStripButton:(RSEBarButton *)[stroke visibleCommand:RSEBarStraight]];
        [stroke mouseDown:rseLassoEvent(stroke,NSEventTypeLeftMouseDown,123,384)];
        [stroke mouseDragged:rseLassoEvent(stroke,NSEventTypeLeftMouseDragged,420,371)];
        [stroke mouseUp:rseLassoEvent(stroke,NSEventTypeLeftMouseUp,420,371)];
        [stroke layoutSubtreeIfNeeded];
        RSEBarButton *straight = (RSEBarButton *)[stroke visibleCommand:RSEBarStraight];
        if (!straight.selectedTool || !straight.image || stroke.marks.count != 1 ||
            stroke.marks.firstObject.path) return 42;
        NSPoint tip = NSMakePoint(NSMidX(straight.bounds),NSMidY(straight.bounds));
        ecDemoFrame(stroke,@"stroke",0,[straight convertPoint:tip toView:stroke],NO);
        [stroke invoke:RSENumber];
        [stroke mouseDown:rseLassoEvent(stroke,NSEventTypeLeftMouseDown,471,376)];
        [stroke mouseUp:rseLassoEvent(stroke,NSEventTypeLeftMouseUp,471,376)];
        [stroke layoutSubtreeIfNeeded];
        RSEBarButton *family = (RSEBarButton *)[stroke visibleCommand:RSEBarFamily];
        if (!family || stroke.marks.lastObject.tool != RSENumber) return 43;
        tip = NSMakePoint(NSMidX(family.bounds),NSMidY(family.bounds));
        ecDemoFrame(stroke,@"stroke",1,[family convertPoint:tip toView:stroke],NO);
        RSECanvas *guide = [[ECDemoGuideCanvas alloc] initWithFrame:window.contentView.bounds];
        guide.overlay = YES;
        guide.source = v.source;
        window.contentView = guide;
        [guide configure];
        [window makeFirstResponder:guide];
        [guide layoutSubtreeIfNeeded];
        guide.guides = YES;
        NSPoint target = NSMakePoint(824,213);
        [guide moveGuides:target];
        if (!guide.guideX || !guide.guideY || guide.guideX.hidden || guide.guideY.hidden) return 44;
        ecDemoFrame(guide,@"help",0,target,NO);
        [guide showShortcutHelp];
        [guide layoutSubtreeIfNeeded];
        if (!guide.shortcutHelp || !guide.guideX.hidden || !guide.guideY.hidden) return 45;
        ecDemoFrame(guide,@"help",1,NSMakePoint(980,82),NO);
        // Composite over the poster. A copy fill would punch a hole through
        // the capture window instead of dimming the frozen screenshot.
        NSString *frames = NSProcessInfo.processInfo.environment[@"EACLIP_DEMO_FRAMES"];
        NSData *output = [NSData dataWithContentsOfFile:[frames stringByAppendingPathComponent:@"help-0001.png"]];
        NSBitmapImageRep *rendered = [NSBitmapImageRep imageRepWithData:output];
        if (!rendered || [rendered colorAtX:1000 y:300].alphaComponent < .99) return 47;
        [guide closeShortcutHelp:nil];
        if (guide.shortcutHelp || window.visible) return 46;

        // A reverse drag sets the width in poster pixels. The input has no
        // manual line breaks, so the visible rows all come from text layout.
        RSEWrapProbe *wrap = [[RSEWrapProbe alloc] initWithFrame:window.contentView.bounds];
        wrap.overlay = YES;
        wrap.source = v.source;
        wrap.toolPresets = [RSEToolPresets new];
        window.contentView = wrap;
        [wrap configure];
        wrap.selection = NSMakeRect(76,42,1048,568);
        [wrap invoke:RSEText];
        wrap.sample = ecPosterInk(0xfff9e9);
        [wrap layoutSubtreeIfNeeded];
        [wrap mouseDown:rseLassoEvent(wrap,NSEventTypeLeftMouseDown,1072,391)];
        [wrap mouseDragged:rseLassoEvent(wrap,NSEventTypeLeftMouseDragged,702,460)];
        [wrap mouseUp:rseLassoEvent(wrap,NSEventTypeLeftMouseUp,702,460)];
        RSETextForm *caption = wrap.wrapForm;
        if (!caption || fabs(caption.draft.wrapWidth-370)>.01) return 48;
        caption.input.string = @"海岸漫步导览从一号展厅出发，沿潮汐步道抵达灯塔。请于 10:00 前到入口集合。";
        caption.sizeSlider.integerValue = 25;
        caption.alignment.selectedSegment = 1;
        caption.background.hex.stringValue = @"#103454";
        [caption.background controlTextDidChange:nil];
        caption.background.slider.integerValue = 93;
        caption.radius.integerValue = 10;
        [caption refreshDraft:caption.radius];
        [wrap applyText:[caption result:NSModalResponseOK] replacing:nil];
        if (wrap.marks.count != 1 || rseTextLayout(wrap.marks.firstObject,nil).height < 60) return 49;
        [wrap invoke:RSEEdit];
        wrap.picks = wrap.marks;
        [wrap refresh];
        [wrap layoutSubtreeIfNeeded];
        ecDemoFrame(wrap,@"wrap",0,NSMakePoint(1058,493),NO);
        // Overlapping rounded openings use the same dim layer. Verify the
        // real border and radius controls before capturing the comparison.
        RSECanvas *spots = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
        spots.overlay = YES;
        spots.source = v.source;
        spots.toolPresets = [RSEToolPresets new];
        window.contentView = spots;
        [spots configure];
        spots.selection = NSMakeRect(76,42,1048,568);
        [spots invoke:RSESpotlight];
        if (![spots changeSpotlight:RSEWheelOpacity value:68 steps:0 wheel:nil] ||
            ![spots changeSpotlight:RSEWheelWidth value:3 steps:0 wheel:nil] ||
            ![spots changeSpotlight:RSEWheelRadius value:28 steps:0 wheel:nil]) return 51;
        for (NSValue *region in @[[NSValue valueWithRect:NSMakeRect(106,145,484,118)],
                                  [NSValue valueWithRect:NSMakeRect(106,234,322,93)],
                                  [NSValue valueWithRect:NSMakeRect(786,124,252,252)]]) {
            NSRect area = region.rectValue;
            RSEMark *light = [RSEMark new];
            light.tool = RSESpotlight;
            light.weight = spots.weight;
            [spots applyInkToMark:light];
            light.start = area.origin;
            light.end = NSMakePoint(NSMaxX(area),NSMaxY(area));
            [spots beginMark:light shift:NO];
            [spots commit:light];
        }
        [spots refresh];
        [spots layoutSubtreeIfNeeded];
        if (spots.marks.count != 3 || ![spots visibleCommand:RSEUniformRadius] ||
            ![spots visibleCommand:RSEEffect]) return 52;
        ecDemoFrame(spots,@"spot",0,NSMakePoint(674,380),NO);
        RSEParameterForm *border = spots.parameterForm;
        if (!border || border.spec.kind != RSEWheelWidth) return 53;
        border.value.stringValue = @"0";
        if (!spots.parameterCommit(border) || spots.marks[0].weight || spots.marks[2].weight) return 54;
        [spots layoutSubtreeIfNeeded];
        ecDemoFrame(spots,@"spot",1,NSMakePoint(674,380),NO);
        for (NSUInteger mode=0; mode<2; mode++) {
            RSECanvas *stamp = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
            stamp.overlay = mode == 0;
            stamp.source = v.source;
            window.contentView = stamp;
            [stamp configure];
            if (stamp.overlay) stamp.selection = NSMakeRect(76,42,1048,568);
            [stamp refresh];
            [stamp layoutSubtreeIfNeeded];
            [stamp invoke:RSEWatermark];
            RSEWatermarkRow *row = stamp.watermarkRow;
            if (!row.ready || window.visible) return 55;
            NSString *line = mode ? @"EaClip  ·  仅供预览" : @"内部预览";
            [row input:line marked:NO at:1];
            [row finish];
            [stamp layoutSubtreeIfNeeded];
            if (stamp.watermarkRow != row || ![row.field.stringValue isEqual:line] ||
                ![stamp.watermark.text isEqual:line] || stamp.history.count != 1) return 56;
            NSPoint caret = [row.field convertPoint:NSMakePoint(NSWidth(row.field.bounds)-12,13) toView:stamp];
            ecDemoFrame(stamp,@"watermark",mode,caret,NO);
        }
        RSECanvas *dash = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
        dash.overlay = YES;
        dash.source = v.source;
        dash.toolPresets = [RSEToolPresets new];
        window.contentView = dash;
        [dash configure];
        dash.selection = NSMakeRect(76,42,1048,568);
        RSEMark *date = rseEffectFixture(RSEBox,NSMakePoint(110,334),NSMakePoint(432,406));
        date.weight = 4;
        date.colour = ecPosterInk(0xdc4e33);
        date.corners = (RSEBoxCorners){{14,14,14,14},1};
        RSEMark *sun = rseEffectFixture(RSEOval,NSMakePoint(794,110),NSMakePoint(1063,379));
        sun.colour = NSColor.whiteColor;
        sun.weight = 4;
        RSEMark *underline = rseEffectFixture(RSEPen,NSMakePoint(128,455),NSMakePoint(442,453));
        underline.colour = date.colour;
        underline.weight = 3;
        underline.smooth = YES;
        underline.path = [@[[NSValue valueWithPoint:NSMakePoint(222,448)],
                            [NSValue valueWithPoint:NSMakePoint(341,458)],
                            [NSValue valueWithPoint:underline.end]] mutableCopy];
        for (RSEMark *mark in @[date,sun,underline]) [dash commit:mark];
        [dash invoke:RSEEdit];
        dash.picks = dash.marks;
        [dash refresh];
        [dash layoutSubtreeIfNeeded];
        NSButton *pattern = [dash visibleCommand:RSEArrowStyle];
        if (!pattern.enabled || dash.marks.count != 3 || window.visible) return 57;
        NSPoint action = [pattern convertPoint:NSMakePoint(NSMidX(pattern.bounds),NSMidY(pattern.bounds)) toView:dash];
        ecDemoFrame(dash,@"dash",0,action,NO);
        [dash chooseArrow:[dash.arrowMenu itemWithTag:RSEADashed]];
        for (RSEMark *mark in dash.marks) if (!mark.dashed) return 58;
        [dash invoke:RSEBox];
        [dash chooseArrow:[dash.arrowMenu itemWithTag:RSEADashed]];
        [dash layoutSubtreeIfNeeded];
        ecDemoFrame(dash,@"dash",1,NSMakePoint(468,389),NO);
        int rotation = ecRotationDemo(window,v.source);
        if (rotation) return rotation;
        // At a narrow width the same editor keeps the fill and ink
        // controls accessible through a choice panel and the palette.
        [window setContentSize:NSMakeSize(480,760)];
        RSECanvas *compact = [[RSECanvas alloc] initWithFrame:window.contentView.bounds];
        compact.source = v.source;
        compact.toolPresets = [RSEToolPresets new];
        window.contentView = compact;
        [compact configure];
        compact.selection = compact.full;
        compact.tool = RSEEdit;
        RSEMark *sample = rseEffectFixture(RSEBox,NSMakePoint(98,135),NSMakePoint(590,314));
        sample.weight = 10;
        sample.opacity = @65;
        sample.colour = ecPosterInk(0xff4b5c);
        compact.marks = compact.picks = @[sample];
        for (int i=0;i<4;i++) {
            if (i == 3) {
                compact.picks = nil;
                compact.tool = RSEHighlight;
            }
            [compact refresh];
            [compact layoutSubtreeIfNeeded];
            NSInteger tag = i==0 ? RSEArrowStyle : i==1 ? RSEBarFillChoice : i==2 ? RSEColour : RSEBarBlend;
            RSEBarButton *entry = (RSEBarButton *)[compact visibleCommand:tag];
            [compact pressStripButton:entry];
            RSEStrip *card = compact.captureBar.flyout;
            if (![compact currentPropertyPopup:card] || card.propertyKind !=
                (i==2 ? RSEPopupColourOpacity : RSEPopupChoice)) return 70+i;
            NSView *row = i==2 ? [card viewWithTag:RSEBarOpacity] : card.subviews.lastObject;
            if (!row || window.visible || window.attachedSheet) return 74+i;
            NSPoint tip = [row convertPoint:NSMakePoint(NSMidX(row.bounds),NSMidY(row.bounds)) toView:compact];
            ecDemoFrame(compact,@"choice",i,tip,NO);
            [compact.captureBar dismiss];
        }
        RSEMark *arrow = rseEffectFixture(RSEArrow,NSMakePoint(138,334),NSMakePoint(515,163));
        arrow.weight = 6;
        arrow.bend = CGPointMake(0,-62);
        arrow.colour = ecPosterInk(0xff4b5c);
        arrow.arrowKind = RSEAFilledDouble;
        compact.tool = RSEEdit;
        compact.marks = compact.picks = @[arrow];
        [compact refresh];
        [compact layoutSubtreeIfNeeded];
        [compact pressStripButton:(RSEBarButton *)[compact visibleCommand:RSEBarArrowPreset]];
        RSEStrip *arrows = compact.captureBar.flyout;
        if (![compact currentPropertyPopup:arrows] || arrows.propertyKind != RSEPopupArrow ||
            arrows.subviews.count != 6) return 78;
        NSView *current = arrows.subviews[4];
        ecDemoFrame(compact,@"choice",4,[current convertPoint:NSMakePoint(22,16) toView:compact],NO);
        [compact.captureBar dismiss];
        [window setContentSize:NSMakeSize(1100,760)];
        [compact setFrameSize:window.contentView.bounds.size];
        [compact refresh];
        [compact layoutSubtreeIfNeeded];
        RSEBarButton *solid = (RSEBarButton *)[compact visibleCommand:RSEBarHeadSolid];
        if (!solid.selectedTool || ![compact visibleCommand:RSEBarStraighten] || window.visible) return 79;
        ecDemoFrame(compact,@"choice",5,[solid convertPoint:NSMakePoint(14,14) toView:compact],NO);
        return frame == 228 ? 0 : 9;
    } @catch (NSException *error) {
        NSLog(@"Synthetic editor exception: %@ %@",error.name,error.reason);
        return 10;
    } @finally {
        [window close];
        rseTestToolbarChinese = language;
        rseTestToolbarSettings = profile;
    }
}
