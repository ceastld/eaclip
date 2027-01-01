#pragma once

// Real responders on a private shelf. Only window ordering is simulated.
// No screen image, system pasteboard, user defaults or file system access.
static NSMenuItem *pinTitleItem(RSPinPanel *pin, NSInteger tag) {
    for (NSMenuItem *item in pin.pinMenu.itemArray)
        if (item.target == pin.titleUI && item.action == @selector(command:) && item.tag == tag) return item;
    return nil;
}
static BOOL pinTitleKey(RSPinPanel *pin, NSString *draft, SEL command) {
    NSTextField *field = pin.titleUI.field;
    if (!field) return NO;
    NSTextView *editor = (NSTextView *)field.currentEditor;
    if (editor) editor.string = draft;
    else field.stringValue = draft;
    return [pin.titleUI control:field textView:editor doCommandBySelector:command];
}
static int pinTitleSmoke(void) {
    RSPinShelf *saved = pinShelf;
    RSPinDuplicateShelf *owner = [RSPinDuplicateShelf new];
    pinShelf = owner;
    NSUInteger pending = pendingPinEdits;
    @try {
        CGContextRef ctx = pinBitmap(180,90,NULL);
        if (!ctx) return 860;
        CGContextSetRGBFillColor(ctx,1,1,1,1);
        CGContextFillRect(ctx,CGRectMake(0,0,180,90));
        id pixels = CFBridgingRelease(CGBitmapContextCreateImage(ctx));
        CGContextRelease(ctx);
        CGImageRef source = (__bridge CGImageRef)pixels;
        RSPinPanel *pin = nil;
        if (!source || [owner buildPanel:&pin text:nil image:source png:pngData(source) backing:1]) return 861;
        [owner.pins addObject:pin];
        pin.zoom = 1;
        [pin refit];
        [pin orderFrontRegardless];
        NSData *png = pin.png;
        NSImage *image = pin.picture;
        NSRect original = pin.frame;
        RSPinCanvas *view = (RSPinCanvas *)pin.contentView;
        NSMenuItem *old = pinTitleItem(pin,RSTitleEdit);
        RSPinTitle *ui = pin.titleUI;
        if (!old.enabled || ![old.title containsString:@"F2"] || ui.strip || ui.field) return 862;
        unichar key = NSF2FunctionKey;
        NSString *f2 = [NSString stringWithCharacters:&key length:1];
        void (^press)(BOOL) = ^(BOOL repeat) {
            [view keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                modifierFlags:NSEventModifierFlagFunction timestamp:1 windowNumber:0 context:nil
                characters:f2 charactersIgnoringModifiers:f2 isARepeat:repeat keyCode:120]];
        };
        press(YES);
        if (ui.field) return 863;
        press(NO);
        if (!ui.field || !pin.working || pendingPinEdits != pending+1 || sessionCaptureOne(pin) ||
            !NSContainsRect(view.bounds,ui.field.frame) || !ui.field.usesSingleLineMode) return 864;
        NSTextView *ime = [[NSTextView alloc] initWithFrame:NSMakeRect(0,0,120,26)];
        [ime setMarkedText:@"pin" selectedRange:NSMakeRange(3,0) replacementRange:NSMakeRange(0,0)];
        if (!ime.hasMarkedText || [ui control:ui.field textView:ime doCommandBySelector:@selector(insertNewline:)] ||
            [ui control:ui.field textView:ime doCommandBySelector:@selector(cancelOperation:)] || !ui.field) return 865;
        [ime unmarkText];
        if (!pinTitleKey(pin,@"  标记 🎨  ",@selector(insertNewline:)) || ui.field ||
            ![ui.value isEqual:@"标记 🎨"] || !ui.strip || ui.strip.visible || !ui.strip.ignoresMouseEvents ||
            ui.strip.canBecomeKeyWindow || ui.strip.restorable ||
            pendingPinEdits != pending || !NSEqualRects(original,pin.frame) || pin.png != png ||
            pin.picture != image || pin.history || NSMaxY(ui.strip.frame) > NSMinY(pin.frame)-4) return 866;
        NSView *card = ui.strip.contentView;
        NSSize size = card.bounds.size;
        if (size.width < 16 || size.height < 12 || size.width > 360 || size.height > 128) return 884;
        ctx = pinBitmap((size_t)size.width,(size_t)size.height,NULL);
        if (!ctx) return 885;
        BOOL painted = NO;
        [NSGraphicsContext saveGraphicsState];
        @try {
            NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:NO];
            CGContextClearRect(ctx,card.bounds);
            [card drawRect:card.bounds];
            CGContextFlush(ctx);
            const uint8_t *rgba = CGBitmapContextGetData(ctx);
            NSUInteger center = (NSUInteger)size.width*((NSUInteger)size.height/2)+(NSUInteger)size.width/2;
            painted = rgba[center*4+3] > 0 && !rgba[3];
        } @finally { [NSGraphicsContext restoreGraphicsState]; CGContextRelease(ctx); }
        if (!painted) return 886;
        [ui command:old];
        if (ui.field) return 867;
        [ui command:pinTitleItem(pin,RSTitleAbove)];
        if (!ui.above || NSMinY(ui.strip.frame) < NSMaxY(pin.frame)+4) return 868;
        pin.alphaValue = .6;
        if (fabs(ui.strip.alphaValue-.6) > .01) return 869;
        NSMenuItem *edit = pinTitleItem(pin,RSTitleEdit);
        if (!edit.enabled || ![NSApp sendAction:edit.action to:edit.target from:edit] || ui.strip ||
            !pinTitleKey(pin,@"cancel",@selector(cancelOperation:)) || ![ui.value isEqual:@"标记 🎨"]) return 870;
        press(NO);
        ++pin.contentEpoch;
        if (!pinTitleKey(pin,@"stale",@selector(insertNewline:)) || ![ui.value isEqual:@"标记 🎨"]) return 871;
        pin.compact = YES;
        press(NO);
        if (ui.field || ui.strip || pinTitleItem(pin,RSTitleEdit).enabled) return 872;
        pin.compact = NO;
        if (!ui.strip) return 873;
        RSSessionPin *record = sessionCaptureOne(pin);
        RSSessionPin *plain = [RSSessionPin new];
        plain.pixels = record.pixels;
        if (!record.titleAbove || ![record.pinTitle isEqual:ui.value] || record.text ||
            ![pinHex((__bridge CGImageRef)record.pixels,10,10) isEqual:@"#FFFFFF"] || pin.png != png ||
            ![sessionPayload(record) isEqual:sessionPayload(plain)]) return 874;
        [owner.recent remember:pin];
        NSInteger ref = owner.recent.shortcutID;
        if (!ref || [closedCaption([owner.recent entryWithID:ref]) containsString:ui.value]) return 875;
        if (NSScreen.screens.count) {
            if (reopenClosedPin(owner,ref) != PinOK || owner.pins.count != 2 ||
                ![owner.pins.lastObject.titleUI.value isEqual:ui.value] ||
                !owner.pins.lastObject.titleUI.above || owner.recent.count) return 876;
        }
        [ui command:pinTitleItem(pin,RSTitleClear)];
        if (ui.value || ui.strip || ui.above) return 877;
        press(NO);
        if (!pinTitleKey(pin,@"贴图",@selector(insertNewline:)) || ui.value || ui.strip) return 878;
        press(NO);
        if (!pinTitleKey(pin,@"Private",@selector(insertNewline:))) return 879;
        pin.history = pinProtectHistory(pin.history);
        [ui sync];
        press(NO);
        if (ui.strip || ui.field || sessionCaptureOne(pin) || pinTitleItem(pin,RSTitleEdit).enabled) return 880;
        RSPinPanel *text = nil;
        if ([owner buildPanel:&text text:@"body" image:NULL png:nil backing:1]) return 881;
        [owner.pins addObject:text];
        text.zoom = 1;
        [text refit];
        [text orderFrontRegardless];
        [pinTitles(text) begin];
        if (!pinTitleKey(text,@"资料",@selector(insertNewline:)) || ![text.text isEqual:@"body"] ||
            ![text.titleUI.value isEqual:@"资料"] || text.history) return 882;
        [text.titleUI begin];
        [text orderOut:nil];
        if (text.titleUI.field || text.titleUI.strip || ![text.titleUI.value isEqual:@"资料"] ||
            pendingPinEdits != pending || owner.errors) return 883;
        puts("Pin titles checked F2, editing, placement, privacy and recovery without changing pixels.");
        return 0;
    } @finally {
        for (RSPinPanel *panel in owner.pins.copy) {
            [panel orderOut:nil];
            [panel close];
        }
        [owner.pins removeAllObjects];
        pinShelf = saved;
    }
}
