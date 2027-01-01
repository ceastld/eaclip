// The comparison demo feeds generated artwork directly to the regular viewer.
#import "frames.h"

static NSColor *ecPosterInk(unsigned rgb) {
    return [NSColor colorWithSRGBRed:((rgb>>16)&255)/255.0 green:((rgb>>8)&255)/255.0
        blue:(rgb&255)/255.0 alpha:1];
}

static void ecPosterText(NSString *text, CGFloat x, CGFloat y, CGFloat size,
                         NSFontWeight weight, CGFloat kern, NSColor *ink) {
    [text drawAtPoint:NSMakePoint(x,y) withAttributes:@{
        NSFontAttributeName:[NSFont systemFontOfSize:size weight:weight],
        NSKernAttributeName:@(kern), NSForegroundColorAttributeName:ink
    }];
}

static void ecPosterSun(CGFloat x, CGFloat y, CGFloat r, NSInteger rays, NSColor *ink) {
    [ink setFill];
    if (!rays) {
        [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(x-r,y-r,2*r,2*r)] fill];
        return;
    }
    NSBezierPath *path = [NSBezierPath bezierPath];
    for (NSInteger i=0; i<2*rays; ++i) {
        CGFloat angle = i*M_PI/rays;
        CGFloat radius = i%2 ? r*(rays == 4 ? .26 : .79) : r;
        NSPoint p = NSMakePoint(x+cos(angle)*radius,y+sin(angle)*radius);
        if (i) [path lineToPoint:p]; else [path moveToPoint:p];
    }
    [path closePath];
    [path fill];
}

static CGFloat ecPosterTide(CGFloat x, BOOL dusk, int layer) {
    CGFloat phase = dusk ? -.85 : 1.1;
    return 363 - layer*66 + (60-layer*8)*sin(x*.0064+phase+layer*1.25)
        + 26*cos(x*.011-phase-layer*.4);
}

static id ecIslandPoster(BOOL dusk) {
    CGContextRef ctx = bitmap(NULL,1200,960);
    if (!ctx) return nil;
    [NSGraphicsContext saveGraphicsState];
    @try {
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:NO];
        NSColor *paper = ecPosterInk(dusk ? 0x171748 : 0xfff2ce);
        NSColor *ink = ecPosterInk(dusk ? 0xfff2cf : 0x12356b);
        NSColor *sun = ecPosterInk(dusk ? 0xffcf38 : 0xff5836);
        NSColor *white = ecPosterInk(0xfff8dd);
        [paper setFill];
        NSRectFill(NSMakeRect(0,0,1200,960));
        ecPosterText(@"QINGYU   DESIGN   WEEK",58,875,32,NSFontWeightBold,4,ink);
        ecPosterText(@"06.12 — 06.16",896,876,32,NSFontWeightBold,1,ink);
        [ink setFill];
        NSRectFill(NSMakeRect(60,852,1080,3));
        ecPosterText(@"青屿设计周",46,650,160,NSFontWeightHeavy,3,ink);
        ecPosterText(@"2027",916,740,78,NSFontWeightHeavy,-3,ink);
        ecPosterText(dusk ? @"海 岛 夜 游" : @"海 岛 日 游",927,694,28,NSFontWeightSemibold,2,ink);
        ecPosterSun(600,426,dusk ? 214 : 192,dusk ? 20 : 0,sun);
        if (dusk) {
            for (int n=0; n<17; ++n) {
                CGFloat x = 70+(n*137)%1060, y = 449+(n*53)%178;
                if (fabs(x-600)>223) ecPosterSun(x,y,7+(n*11)%19,4,n%3 ? white : sun);
            }
        } else {
            for (int n=0; n<4; ++n) {
                CGFloat x = n < 2 ? 130+100*n : 660+105*n;
                CGFloat y = 535+48*sin(n*2.4);
                NSBezierPath *bird = [NSBezierPath bezierPath];
                [bird moveToPoint:NSMakePoint(x-42,y+10)];
                [bird curveToPoint:NSMakePoint(x,y-10) controlPoint1:NSMakePoint(x-25,y+12)
                     controlPoint2:NSMakePoint(x-8,y+5)];
                [bird curveToPoint:NSMakePoint(x+39,y+22) controlPoint1:NSMakePoint(x+4,y+8)
                     controlPoint2:NSMakePoint(x+20,y+20)];
                bird.lineWidth = 7;
                bird.lineCapStyle = NSLineCapStyleRound;
                [ink setStroke];
                [bird stroke];
            }
        }
        const unsigned colors[][4] = {{0x27c6bd,0x0399bd,0x1256d7,0x102e72},
                                      {0xe361a8,0xa84be3,0x6735d3,0x361e89}};
        for (int layer=0; layer<4; ++layer) {
            NSBezierPath *wave = [NSBezierPath bezierPath];
            [wave moveToPoint:NSMakePoint(0,0)];
            for (int x=0; x<=1200; x+=3)
                [wave lineToPoint:NSMakePoint(x,ecPosterTide(x,dusk,layer))];
            [wave lineToPoint:NSMakePoint(1200,0)];
            [wave closePath];
            [ecPosterInk(colors[dusk ? 1 : 0][layer]) setFill];
            [wave fill];
            if (layer == 3) break;
            for (int stripe=1; stripe<=3; ++stripe) {
                NSBezierPath *trace = [NSBezierPath bezierPath];
                CGFloat start = (layer%2 == dusk) ? 750 : 0;
                for (int i=0; i<=450; i+=3) {
                    CGFloat x = start+i;
                    NSPoint p = NSMakePoint(x,ecPosterTide(x,dusk,layer)-stripe*10);
                    if (i) [trace lineToPoint:p]; else [trace moveToPoint:p];
                }
                [[white colorWithAlphaComponent:.68] setStroke];
                trace.lineWidth = 3;
                [trace stroke];
            }
        }
        CGFloat mast = dusk ? 786 : 380;
        NSBezierPath *sail = [NSBezierPath bezierPath];
        [sail moveToPoint:NSMakePoint(mast,474)];
        [sail lineToPoint:NSMakePoint(mast,258)];
        [sail lineToPoint:NSMakePoint(mast-135,258)];
        [sail closePath];
        [sail moveToPoint:NSMakePoint(mast+12,420)];
        [sail lineToPoint:NSMakePoint(mast+12,258)];
        [sail lineToPoint:NSMakePoint(mast+109,258)];
        [sail closePath];
        [white setFill];
        [sail fill];
        NSBezierPath *boat = [NSBezierPath bezierPath];
        [boat moveToPoint:NSMakePoint(mast-155,246)];
        [boat lineToPoint:NSMakePoint(mast+128,246)];
        [boat lineToPoint:NSMakePoint(mast+88,211)];
        [boat lineToPoint:NSMakePoint(mast-115,211)];
        [boat closePath];
        [sun setFill];
        [boat fill];
        [white setFill];
        NSRectFill(NSMakeRect(60,97,1080,3));
        ecPosterText(@"潮汐之间",58,29,40,NSFontWeightBold,4,white);
        ecPosterText(@"BETWEEN TIDES",290,35,27,NSFontWeightMedium,3,white);
        ecPosterText(@"青屿海岸艺术中心",870,31,31,NSFontWeightSemibold,3,white);
        return CFBridgingRelease(CGBitmapContextCreateImage(ctx));
    } @finally {
        [NSGraphicsContext restoreGraphicsState];
        CGContextRelease(ctx);
    }
}

static NSPoint ecCompareMove(NSPoint a, NSPoint b, CGFloat t) {
    t = clamp(t,0,1);
    t = t*t*(3-2*t);
    return NSMakePoint(a.x+(b.x-a.x)*t,a.y+(b.y-a.y)*t);
}

static void ecCompareMouse(RSInspectView *view, int frame, NSPoint p, int start, int end) {
    NSEventType type = frame == start ? NSEventTypeLeftMouseDown :
        frame == end ? NSEventTypeLeftMouseUp : NSEventTypeLeftMouseDragged;
    NSEvent *e = [NSEvent mouseEventWithType:type location:[view convertPoint:p toView:nil]
        modifierFlags:0 timestamp:1+frame/12.0 windowNumber:view.window.windowNumber
        context:nil eventNumber:frame clickCount:1 pressure:frame == end ? 0 : 1];
    if (frame == start) [view mouseDown:e];
    else if (frame == end) [view mouseUp:e];
    else [view mouseDragged:e];
}

extern int rsAdjustmentDemo(id source);

int rustshot_compare_demo(void) {
    @autoreleasepool {
        if (!NSThread.isMainThread || !NSApp) return 1;
        id day = ecIslandPoster(NO), night = ecIslandPoster(YES);
        if (!day || !night) return 2;
        int status = rsAdjustmentDemo(day);
        if (status) return status;
        NSRect frame = NSMakeRect(0,0,1200,750);
        NSWindow *window = [[NSWindow alloc] initWithContentRect:frame styleMask:NSWindowStyleMaskBorderless
            backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        window.restorable = NO;
        RSInspectView *view = [[RSInspectView alloc] initWithFrame:frame];
        window.contentView = view;
        @try {
            [view prepareForPair:YES pick:NO];
            [view showImages:@[day,night] startPicking:NO];
            NSSegmentedControl *modes = nil, *tools = nil;
            NSButton *swap = nil, *fit = nil;
            for (NSView *child in view.subviews) {
                if (![child isKindOfClass:NSControl.class]) continue;
                SEL action = [(NSControl *)child action];
                if (action == @selector(changeMode:)) modes = (NSSegmentedControl *)child;
                if (action == @selector(changeTool:)) tools = (NSSegmentedControl *)child;
                if (action == @selector(swap:)) swap = (NSButton *)child;
                if (action == @selector(fit:)) fit = (NSButton *)child;
            }
            if (!modes || !tools || !swap || !fit || view.mode != InspectSplit) return 3;
            NSPoint handle = NSMakePoint(view.divider,NSMidY(view.stage));
            NSPoint right = NSMakePoint(932,handle.y), left = NSMakePoint(268,handle.y);
            NSPoint pair = NSMakePoint(NSMinX(modes.frame)+55,NSMidY(modes.frame));
            NSPoint flip = NSMakePoint(NSMidX(swap.frame),NSMidY(swap.frame));
            NSPoint reset = NSMakePoint(NSMidX(fit.frame),NSMidY(fit.frame));
            NSPoint pick = NSMakePoint(NSMinX(tools.frame)+86,NSMidY(tools.frame));
            NSPoint anchor = NSMakePoint(315,368), drag = NSMakePoint(367,297);
            CGFloat previous = 1;
            NSPoint mouse = handle;
            NSPoint gold = NSZeroPoint, coral = NSZeroPoint;
            for (int i=0; i<144; ++i) @autoreleasepool {
                BOOL down = NO;
                if (i >= 6 && i <= 35) {
                    mouse = i <= 14 ? ecCompareMove(handle,right,(i-6)/8.) :
                        i <= 27 ? ecCompareMove(right,left,(i-14)/13.) :
                                  ecCompareMove(left,handle,(i-27)/8.);
                    ecCompareMouse(view,i,mouse,6,35);
                    down = i < 35;
                    if (i == 14 && fabs(view.divider-right.x) > 1) return 4;
                } else if (i >= 36 && i <= 49) {
                    mouse = ecCompareMove(handle,pair,(i-35)/8.);
                    down = i == 44 || i == 45;
                    if (i == 45) {
                        modes.selectedSegment = InspectSideBySide;
                        [modes sendAction:modes.action to:view];
                        if (view.mode != InspectSideBySide) return 5;
                    }
                } else if (i >= 50 && i <= 60) {
                    mouse = ecCompareMove(pair,flip,(i-49)/5.);
                    down = i == 55 || i == 56;
                    if (i == 56) {
                        [swap sendAction:swap.action to:view];
                        if ([view mapForSide:1].stage.origin.x != 0) return 6;
                    }
                } else if (i >= 61 && i <= 78) {
                    mouse = ecCompareMove(flip,anchor,(i-60)/7.);
                    if (i >= 68) {
                        CGFloat zoom = 1+.62*(1-cos(M_PI*(i-67)/11.))/2;
                        [view zoom:zoom/previous at:mouse];
                        previous = zoom;
                    }
                } else if (i >= 79 && i <= 90) {
                    mouse = ecCompareMove(anchor,drag,(i-79)/11.);
                    ecCompareMouse(view,i,mouse,79,90);
                    down = i < 90;
                } else if (i >= 91 && i <= 100) {
                    mouse = ecCompareMove(drag,reset,(i-90)/7.);
                    down = i == 98 || i == 99;
                    if (i == 99) {
                        [fit sendAction:fit.action to:view];
                    }
                } else if (i >= 101 && i <= 107) {
                    mouse = ecCompareMove(reset,pick,(i-100)/5.);
                    down = i >= 106;
                    if (i == 107) {
                        tools.selectedSegment = InspectPick;
                        [tools sendAction:tools.action to:view];
                        [view layoutSubtreeIfNeeded];
                        gold = position([view mapForSide:1],CGPointMake(600,432));
                        coral = position([view mapForSide:0],CGPointMake(600,432));
                    }
                } else if (i >= 108 && i <= 127) {
                    mouse = ecCompareMove(pick,gold,(i-107)/8.);
                    if (i >= 116 && i <= 118) {
                        ecCompareMouse(view,i,mouse,116,118);
                        down = i < 118;
                    }
                } else if (i >= 128) {
                    mouse = ecCompareMove(gold,coral,(i-127)/8.);
                    if (i >= 136 && i <= 138) {
                        ecCompareMouse(view,i,mouse,136,138);
                        down = i < 138;
                    }
                }
                ecDemoFrame(view,@"compare",i,mouse,down);
            }
            return 0;
        } @catch (NSException *error) {
            NSLog(@"Synthetic comparison exception: %@ %@",error.name,error.reason);
            return 20;
        } @finally { [window close]; }
    }
}
