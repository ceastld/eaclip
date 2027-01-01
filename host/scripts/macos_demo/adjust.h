#pragma once

// Included by the offscreen RSAdjustmentWindow implementation. Use the same
// generated source as the two-image inspector. No disk image or live panel.
+ (int)recordAdjustment:(id)source {
    if (!NSThread.isMainThread || !source || !NSApp) return 91;
    RSAdjustmentWindow *owner = [self new];
    owner->_offscreen = YES;
    owner->_queue = dispatch_queue_create("cc.alinko.eaclip.adjust-demo", DISPATCH_QUEUE_SERIAL);
    owner->_finished = ^{};
    owner->_limits = (ToolLimits){1, 32000000, 65535};
    @try {
        [owner buildWindow];
        owner->_source = source;
        CGImageRef input = (__bridge CGImageRef)source;
        ToolSize original = {(uint32_t)CGImageGetWidth(input), (uint32_t)CGImageGetHeight(input)};
        owner->_original = original;
        owner->_sourceLabel.stringValue = [NSString stringWithFormat:
            adjustText(@"输出预览    ·    原图 %u × %u px", @"Output preview    ·    Source %u × %u px"),
            original.width, original.height];
        [owner reset:nil];
        ToolSize half = {original.width / 2, original.height / 2};
        owner->_width.stringValue = @(half.width).stringValue;
        owner->_height.stringValue = @(half.height).stringValue;
        [owner->_format selectItemAtIndex:RSStillJPEG];
        [owner changed:owner->_format];
        [owner->_delay invalidate];
        owner->_delay = nil;
        RSAdjustment p = {.size=half, .format=RSStillJPEG, .quality=owner->_sliders[3].intValue};
        RSAdjustResult *output = [RSAdjustResult new];
        if (adjustRender(input,p,owner->_limits,[RSAdjustJob new],output) || !output.preview) return 92;
        owner->_ready = output;
        owner->_image.image = [[NSImage alloc] initWithCGImage:(__bridge CGImageRef)output.preview
                                                           size:NSZeroSize];
        owner->_image.alphaValue = 1;
        [owner showOutputStatus];
        [owner controls];
        NSMenuItem *item = [[owner outputMenu] itemWithTag:RSOutputMeasure];
        if (!owner->_next.enabled || !item || !output.menuToken ||
            item.representedObject != output.menuToken) return 93;
        NSRect button = owner->_next.frame;
        ecDemoFrame(owner->_window.contentView,@"adjust",0,
                    NSMakePoint(NSMaxX(button)-28,NSMidY(button)),NO);

        // Use the production tool action and decode the current JPEG again.
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block dispatch_block_t reply = nil;
        owner->_handoff = ^(dispatch_block_t present) {
            reply = [present copy];
            dispatch_semaphore_signal(done);
        };
        if (![NSApp sendAction:item.action to:item.target from:item] ||
            dispatch_semaphore_wait(done,dispatch_time(DISPATCH_TIME_NOW,10*NSEC_PER_SEC)) ||
            !reply) return 94;
        reply();
        NSWindow *child = owner->_comparison;
        if (!child || child.visible || owner->_childTool != RSOutputMeasure ||
            owner->_ready != output || ![child.title containsString:rsStillName(p.format)]) return 95;
        ecDemoFrame(child.contentView,@"adjust",1,NSMakePoint(-1,-1),NO);
        return 0;
    } @finally {
        [owner finish];
        owner->_window.delegate = nil;
        [owner->_window close];
    }
}
