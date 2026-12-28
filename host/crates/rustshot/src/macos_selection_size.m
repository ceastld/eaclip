// Work in the same top-left physical pixel grid as the crop renderer. The
// screen's backing scale and the editor zoom never enter these fields.
#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <stdint.h>

extern bool rustshot_image_rect(const uint8_t *, size_t, uint32_t, uint32_t, uint32_t *);

@interface RSESizeFields : NSView <NSTextFieldDelegate>
@property(nonatomic,strong) NSArray<NSTextField *> *fields;
@property(nonatomic,strong) NSTextField *feedback;
@property(nonatomic,weak) NSButton *apply;
@property(nonatomic) NSSize extent;
@end

@implementation RSESizeFields
- (NSRect)validatedCrop {
    NSMutableArray<NSString *> *values = [NSMutableArray arrayWithCapacity:4];
    for (NSTextField *field in self.fields) {
        NSString *value = field.currentEditor.string ?: field.stringValue;
        if (value.length > 64) return NSZeroRect;
        [values addObject:value];
    }
    NSData *data = [[values componentsJoinedByString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding];
    uint32_t result[4];
    if (!rustshot_image_rect(data.bytes, data.length, (uint32_t)self.extent.width,
                             (uint32_t)self.extent.height, result)) return NSZeroRect;
    return NSMakeRect(result[0],result[1],result[2],result[3]);
}
- (void)controlTextDidChange:(NSNotification *)note {
    BOOL valid = !NSIsEmptyRect(self.validatedCrop);
    self.apply.enabled = valid;
    self.feedback.stringValue = valid ? @"" : @"请输入整数，宽高须大于 0，选区不能超出原图。";
}
@end

void rustshot_edit_selection_size(NSWindow *window, NSSize extent, NSRect initial,
                                  void (^apply)(NSRect)) {
    NSAlert *alert = [NSAlert new];
    alert.messageText = @"精确选区";
    alert.informativeText = [NSString stringWithFormat:
        @"原图 %.0f × %.0f 像素。左上角为 (0, 0)，X 向右、Y 向下。", extent.width, extent.height];
    RSESizeFields *view = [[RSESizeFields alloc] initWithFrame:NSMakeRect(0,0,344,98)];
    view.extent = extent;
    view.apply = [alert addButtonWithTitle:@"应用"];
    [alert addButtonWithTitle:@"取消"];
    NSArray *names = @[@"X", @"Y", @"宽", @"高"];
    CGFloat values[] = {NSMinX(initial), NSMinY(initial), NSWidth(initial), NSHeight(initial)};
    NSMutableArray<NSTextField *> *inputs = [NSMutableArray arrayWithCapacity:4];
    for (int i = 0; i < 4; ++i) {
        CGFloat x = (i%2)*178, y = 66-(i/2)*32;
        NSTextField *label = [NSTextField labelWithString:names[i]];
        label.frame = NSMakeRect(x,y+3,28,20);
        [view addSubview:label];
        NSTextField *field = [[NSTextField alloc] initWithFrame:NSMakeRect(x+28,y,130,24)];
        field.accessibilityLabel = names[i];
        field.stringValue = [NSString stringWithFormat:@"%.0f",values[i]];
        field.delegate = view;
        field.usesSingleLineMode = YES;
        [view addSubview:field];
        [inputs addObject:field];
    }
    view.fields = inputs;
    view.feedback = [NSTextField labelWithString:@""];
    view.feedback.textColor = NSColor.systemRedColor;
    view.feedback.font = [NSFont systemFontOfSize:12];
    view.feedback.frame = NSMakeRect(0,4,344,20);
    [view addSubview:view.feedback];
    alert.accessoryView = view;
    alert.window.initialFirstResponder = inputs[2];
    [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse response) {
        if (response != NSAlertFirstButtonReturn) return;
        NSRect crop = view.validatedCrop;
        if (!NSIsEmptyRect(crop)) apply(crop);
    }];
}
