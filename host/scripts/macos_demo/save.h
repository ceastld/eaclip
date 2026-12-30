#pragma once
#import "frames.h"

// Render the real preferences view without opening a picker or touching a
// directory. Only synthetic paths enter the isolated window used by CI.
@interface ECDemoSavePaper : NSView
@end
@implementation ECDemoSavePaper
- (void)drawRect:(NSRect)dirty {
    [NSColor.windowBackgroundColor setFill];
    NSRectFill(dirty);
}
@end

int rustshot_save_demo(void) {
    @autoreleasepool {
        if (!NSThread.isMainThread || !NSApp || rsqRoot || rsqPanel || rsqSettings) return 1;
        RSQOptions *options = rsqMake(@"/示例/截图", @"截图_{width}x{height}", NO, 90, YES);
        options.recent = @"/示例/青屿设计周/展览手册";
        if (!rsqAlternate(options)) return 2;
        RSQPanel *panel = [[RSQPanel alloc] initWithOptions:options defaultFolder:options.directory];
        @try {
            NSView *view = panel.window.contentView;
            if (!view || panel.window.visible) return 3;
            [view addSubview:[[ECDemoSavePaper alloc] initWithFrame:view.bounds]
                  positioned:NSWindowBelow relativeTo:nil];
            [panel.format selectItemAtIndex:1];
            panel.quality.integerValue = 84;
            panel.pattern.stringValue = @"海报_{width}x{height}";
            [panel changed:panel.format];
            if (panel.recentButton.hidden || !panel.recentButton.enabled ||
                ![panel.recentPath.stringValue isEqual:options.recent] || !panel.save.enabled) return 4;
            NSPoint outside = NSMakePoint(-1,-1);
            ecDemoFrame(view,@"save",0,outside,NO);
            // Deliver a synthetic folder-only update. The production controller
            // must keep the unsaved file name, JPEG and quality edits.
            [panel refreshCommitted:rsqWithFolder(options,options.recent)];
            if (!panel.recentButton.hidden || ![panel.folder.stringValue isEqual:options.recent] ||
                panel.quality.integerValue != 84 || !panel.draft.jpeg ||
                ![panel.sample.stringValue isEqual:@"海报_1920x1080.jpg"] || rsqSettings) return 5;
            ecDemoFrame(view,@"save",1,outside,NO);
            return 0;
        } @finally { [panel close]; }
    }
}
