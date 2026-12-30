#pragma once
#import "frames.h"

// Exercise the real Close action with the keyboard fixture's virtual visibility.
@interface ECDemoPin : RSPinKeyFixture
@end
@implementation ECDemoPin
- (void)closePin:(id)sender {
    [self finishCloseRemembering:YES];
    self.simulatedVisible = NO;
}
@end

// cacheDisplayInRect omits the window's own backing color.
@interface ECManagerPaper : NSView
@end
@implementation ECManagerPaper
- (void)drawRect:(NSRect)dirty {
    [NSColor.windowBackgroundColor setFill];
    NSRectFill(dirty);
}
@end

static ECDemoPin *ecPinSample(NSString *text, NSInteger group) {
    ECDemoPin *pin = [[ECDemoPin alloc] initWithContentRect:NSMakeRect(80,80,280,220)
        styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    pin.releasedWhenClosed = NO;
    pin.restorable = NO;
    pin.contentView = [[RSPinCanvas alloc] initWithFrame:pin.contentView.bounds];
    pin.pinGroup = group;
    pin.zoom = 1;
    if (text) {
        [pin setPlainText:text];
        pin.cost = text.length * 2;
    } else {
        // A sun and sail for the Qingyu design week poster thumbnail.
        CGContextRef c = pinBitmap(320,320,NULL);
        if (!c) return nil;
        CGContextSetRGBFillColor(c,1,.92,.73,1);
        CGContextFillRect(c,CGRectMake(0,0,320,320));
        CGContextSetRGBFillColor(c,.99,.32,.14,1);
        CGContextFillEllipseInRect(c,CGRectMake(54,66,212,212));
        CGContextSetRGBFillColor(c,.02,.65,.68,1);
        CGContextFillRect(c,CGRectMake(0,0,320,115));
        CGContextSetRGBFillColor(c,.05,.16,.43,1);
        CGContextMoveToPoint(c,0,92);
        CGContextAddCurveToPoint(c,110,8,236,142,320,70);
        CGContextAddLineToPoint(c,320,0);
        CGContextAddLineToPoint(c,0,0);
        CGContextFillPath(c);
        CGContextSetRGBFillColor(c,1,1,.97,1);
        CGContextMoveToPoint(c,88,131);
        CGContextAddLineToPoint(c,171,258);
        CGContextAddLineToPoint(c,171,131);
        CGContextFillPath(c);
        CGContextMoveToPoint(c,184,208);
        CGContextAddLineToPoint(c,246,131);
        CGContextAddLineToPoint(c,184,131);
        CGContextFillPath(c);
        CGImageRef raster = CGBitmapContextCreateImage(c);
        CGContextRelease(c);
        if (!raster) return nil;
        @try {
            pin.png = pngData(raster);
            pin.natural = NSMakeSize(320,320);
            pin.picture = [[NSImage alloc] initWithCGImage:raster size:pin.natural];
            pin.cost = pinReplacementCost(raster,pin.png.length);
            if (!pin.picture || !pin.png) return nil;
        } @finally { CGImageRelease(raster); }
    }
    // Populate open-pin previews without ordering any actual panel front.
    pin.simulatedVisible = YES;
    return pin;
}

static NSButton *ecPinButton(RSPinShelf *owner, SEL action, id target, NSInteger recordID) {
    NSView *doc = owner.list.documentView;
    for (NSView *row in doc.subviews) {
        if (![row isKindOfClass:NSButton.class]) continue;
        NSButton *button = (NSButton *)row;
        if (button.action == action && button.target == target && (!recordID || button.tag == recordID))
            return button;
    }
    return nil;
}

int rustshot_pins_demo(void) {
    @autoreleasepool {
        if (!NSThread.isMainThread || !NSApp) return 1;
        RSPinShelf *owner = shelf();
        if (owner.manager || owner.pins.count || owner.recent.count || owner.pending ||
            pendingPinEdits || owner.recent.terminating) return 2;
        BOOL previous = pinDirectFixture;
        NSUInteger hiddenThrough = owner.hiddenThrough;
        pinDirectFixture = YES;
        // sessionPublish checks this cutoff before ordering a restored pin.
        owner.hiddenThrough = NSUIntegerMax;
        @try {
            [owner makeManager];
            NSView *root = owner.manager.contentView;
            if (owner.manager.visible || !NSEqualSizes(root.bounds.size,NSMakeSize(580,434))) return 3;
            [root addSubview:[[ECManagerPaper alloc] initWithFrame:root.bounds]
                positioned:NSWindowBelow relativeTo:nil];
            ECDemoPin *brief = ecPinSample(@"青屿设计周 · 开幕致辞",1);
            ECDemoPin *boat = ecPinSample(@"南码头集合  09:30",2);
            ECDemoPin *poster = ecPinSample(nil,1);
            if (!brief || !boat || !poster) return 4;
            [owner.pins addObjectsFromArray:@[brief,boat,poster]];
            [owner renderList];
            __block int frame = 0;
            __block NSPoint pointer = NSMakePoint(284,162);
            void (^hold)(int,BOOL) = ^(int n,BOOL down) {
                for (int i=0; i<n; ++i) ecDemoFrame(root,@"pins",frame++,pointer,down);
            };
            BOOL (^press)(NSControl *,CGFloat,int) = ^BOOL(NSControl *control,CGFloat x,int travel) {
                if (!control || !control.enabled || control.hidden || control.window != owner.manager) return NO;
                NSPoint center = NSMakePoint(x*NSWidth(control.bounds),NSMidY(control.bounds));
                NSPoint goal = [control convertPoint:center toView:root], start = pointer;
                if (!NSPointInRect(goal,root.bounds)) return NO;
                for (int i=1; i<=travel; ++i) {
                    CGFloat f = (CGFloat)i/travel;
                    f = f*f*(3-2*f);
                    pointer = NSMakePoint(start.x+f*(goal.x-start.x),start.y+f*(goal.y-start.y));
                    hold(1,NO);
                }
                NSButton *button = [control isKindOfClass:NSButton.class] ? (NSButton *)control : nil;
                [button highlight:YES];
                hold(2,YES);
                [button highlight:NO];
                return YES;
            };
            hold(12,NO);
            NSInteger ids[3] = {0};
            for (NSUInteger i=0; i<3; ++i) {
                RSPinPanel *pin = owner.pins.firstObject;
                NSButton *close = ecPinButton(owner,@selector(closePin:),pin,0);
                if (!press(close,.5,i ? 8 : 11)) return 5;
                [pin closePin:close];
                ids[i] = owner.recent.shortcutID;
                RSSessionPin *item = [owner.recent entryWithID:ids[i]];
                if (!item || owner.recent.count != i+1 || owner.pins.count != 2-i) return 6;
                // Keep the dates synthetic as well as the underlying content.
                item.closedAt = [NSDate dateWithTimeIntervalSince1970:1812763800 + 60*i];
                [owner renderList];
                hold(5,NO);
            }
            if (frame != 60 || !press(owner.pages,.75,10)) return 7;
            owner.pages.selectedSegment = 1;
            [owner changePage:owner.pages];
            hold(11,NO);
            if (!press(owner.closedGroup,.86,10)) return 8;
            // Do not open a separate native menu window during recording.
            [owner.closedGroup selectItemAtIndex:2];
            [owner changePage:owner.closedGroup];
            hold(7,NO);
            NSButton *restore = ecPinButton(owner,@selector(reopenRecord:),owner,ids[2]);
            RSSessionPin *record = [owner.recent entryWithID:ids[2]];
            if (frame != 102 || !record.pixels || (record.layout.flags & (SessionThrough|SessionHidden)) ||
                ecPinButton(owner,@selector(reopenRecord:),owner,ids[1]) || !press(restore,.5,10)) return 9;
            // Invoke the native operation directly: the button's UI error
            // reporter would bring a real manager window forward on failure.
            if (owner.hiddenThrough != NSUIntegerMax || reopenClosedPin(owner,restore.tag) != PinOK ||
                owner.pins.count != 1 || owner.pins.firstObject.visible ||
                ![owner.pins.firstObject.png isEqual:poster.png] || owner.recent.count != 2) return 10;
            [owner renderList];
            hold(9,NO);
            if (!press(owner.closedGroup,.86,10)) return 11;
            [owner.closedGroup selectItemAtIndex:0];
            [owner changePage:owner.closedGroup];
            hold(5,NO);
            NSButton *forget = ecPinButton(owner,@selector(forgetRecord:),owner,ids[1]);
            if (frame != 140 || !press(forget,.5,10)) return 12;
            [owner forgetRecord:forget];
            hold(6,NO);
            pointer = NSMakePoint(-1,-1);
            hold(10,NO);
            return frame == 168 && !owner.manager.visible && owner.recent.count == 1 &&
                owner.recent.shortcutID == ids[0] && owner.pins.count == 1 ? 0 : 13;
        } @catch (NSException *exception) {
            NSLog(@"Pin recording failed: %@",exception.name);
            return 14;
        } @finally {
            for (RSPinPanel *panel in owner.pins.copy) [panel finishCloseRemembering:NO];
            [owner.recent forgetGroup:AllPinGroups];
            [owner.manager close];
            owner.hiddenThrough = hiddenThrough;
            pinDirectFixture = previous;
        }
    }
}
