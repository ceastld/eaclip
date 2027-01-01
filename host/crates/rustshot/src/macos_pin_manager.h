// Private to macos_pin.m. No action stores a thumbnail, a copy of the text,
// or an index into a list that can change while AppKit tracks a menu.
#pragma once

static NSInteger pinOpenGroup(RSPinShelf *owner) {
    NSInteger index = owner.openGroup.indexOfSelectedItem;
    return index > 0 && index <= 4 ? index-1 : AllPinGroups;
}

static void pinManagerNotice(RSPinShelf *owner, NSString *message) {
    owner.message.stringValue = message;
    owner.message.toolTip = message;
    owner.message.textColor = NSColor.secondaryLabelColor;
    owner.managerHint = message;
}

// The outline is an independent, click-through window. Never order the real
// pin front, recover its layout or ask AppKit to snapshot the desktop.
@interface RSPinOutline : NSView
@end
@implementation RSPinOutline
- (void)drawRect:(NSRect)dirty {
    NSBezierPath *outline = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,4,4)
                                                            xRadius:5 yRadius:5];
    [NSColor.blackColor setStroke];
    outline.lineWidth = 8;
    [outline stroke];
    [NSColor.whiteColor setStroke];
    outline.lineWidth = 6;
    [outline stroke];
    [NSColor.systemBlueColor setStroke];
    outline.lineWidth = 4;
    [outline stroke];
}
@end

static void pinEndLocation(RSPinShelf *owner) {
    [owner.locationMarker close];
    owner.locationMarker = nil;
}

static NSRect pinLocationFrame(NSRect frame, NSRect work) {
    if (!isfinite(NSMinX(frame)) || !isfinite(NSMinY(frame)) || !isfinite(NSMaxX(frame)) ||
        !isfinite(NSMaxY(frame)) || !isfinite(NSMinX(work)) || !isfinite(NSMinY(work)) ||
        !isfinite(NSMaxX(work)) || !isfinite(NSMaxY(work)) ||
        NSIsEmptyRect(frame) || NSIsEmptyRect(work)) return NSZeroRect;
    NSRect visible = NSIntersectionRect(frame,work);
    return NSWidth(visible) >= 16 && NSHeight(visible) >= 16 ? visible : NSZeroRect;
}

static BOOL pinCanLocate(RSPinPanel *pin) {
    return pin.visible && !pin.miniaturized && !pin.privacy.current && !pin.redacting &&
        !((RSPinCanvas *)pin.contentView).reading.reviewing;
}

static BOOL pinShowLocation(RSPinShelf *owner, RSPinPanel *pin) {
    pinEndLocation(owner);
    if (!pinCanLocate(pin)) return NO;
    NSRect work;
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) work = NSMakeRect(0,0,1000,700);
    else
#endif
    {
        if (![pin isOnActiveSpace] || !pin.screen) return NO;
        work = pin.screen.visibleFrame;
    }
    NSRect frame = pinLocationFrame(pin.frame,work);
    if (NSIsEmptyRect(frame)) return NO;
    NSPanel *marker = [[NSPanel alloc] initWithContentRect:frame
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    if (!marker) return NO;
    marker.releasedWhenClosed = NO;
    marker.opaque = NO;
    marker.backgroundColor = NSColor.clearColor;
    marker.hasShadow = NO;
    marker.ignoresMouseEvents = YES;
    marker.restorable = NO;
    marker.hidesOnDeactivate = NO;
    marker.level = owner.manager.level + 1;
    marker.collectionBehavior = NSWindowCollectionBehaviorTransient |
        NSWindowCollectionBehaviorIgnoresCycle | NSWindowCollectionBehaviorFullScreenAuxiliary;
    marker.contentView = [[RSPinOutline alloc] initWithFrame:marker.contentView.bounds];
    owner.locationMarker = marker;
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) return YES;
#endif
    [marker orderFrontRegardless];
    __weak NSPanel *shown = marker;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC * 5 / 4), dispatch_get_main_queue(), ^{
        if (shown && owner.locationMarker == shown) pinEndLocation(owner);
    });
    return marker.visible;
}

// The direction matches pin_workspace.rs. A button is issued for the exact
// filtered list it labels. Don't retain windows, content or OCR across refreshes.
extern int32_t rustshot_pin_group_visibility(size_t members, size_t visible);

@interface RSPinGroupMember : NSObject
@property(nonatomic,weak) RSPinPanel *pin;
@property(nonatomic) NSUInteger epoch;
@property(nonatomic) BOOL visible;
@end
@implementation RSPinGroupMember
@end

@interface RSPinGroupButton : NSButton
@property(nonatomic,weak) RSPinShelf *owner;
@property(nonatomic) NSUInteger generation;
@property(nonatomic) NSInteger group;
@property(nonatomic) BOOL hidePins;
@property(nonatomic,copy) NSArray<RSPinGroupMember *> *members;
- (void)toggleGroup:(NSButton *)sender;
@end

static void pinUpdateGroupButton(RSPinShelf *owner) {
    [owner.groupButton removeFromSuperview];
    owner.groupButton = nil;
    NSInteger group = pinOpenGroup(owner);
    if (owner.pages.selectedSegment != 0 || group == AllPinGroups) return;
    NSMutableArray<RSPinGroupMember *> *members = [NSMutableArray array];
    NSUInteger visible = 0;
    for (RSPinPanel *pin in owner.pins) {
        if (pin.pinGroup != group) continue;
        RSPinGroupMember *member = [RSPinGroupMember new];
        member.pin = pin;
        member.epoch = pin.contentEpoch;
        member.visible = pin.visible;
        if (member.visible) ++visible;
        [members addObject:member];
    }
    int32_t direction = rustshot_pin_group_visibility(members.count,visible);
    RSPinGroupButton *toggle = [[RSPinGroupButton alloc] initWithFrame:NSMakeRect(272,4,116,30)];
    toggle.bezelStyle = NSBezelStyleRounded;
    toggle.owner = owner;
    toggle.group = group;
    toggle.generation = owner.generation;
    toggle.members = members;
    toggle.hidePins = direction == 1;
    toggle.title = toggle.hidePins ? label(@"隐藏本组",@"Hide Group") : label(@"原位显示本组",@"Show Group");
    toggle.toolTip = label(@"只切换所选分组。只要还有可见贴图就先整组隐藏，再按原位置和缩放显示。",
                           @"Hide the selected group if any pin is visible. Show the group in place with its original zoom.");
    toggle.target = toggle;
    toggle.action = @selector(toggleGroup:);
    toggle.enabled = direction >= 0;
    owner.groupButton = toggle;
    [owner.manager.contentView addSubview:toggle];
}

@implementation RSPinGroupButton
- (BOOL)current {
    RSPinShelf *owner = self.owner;
    if (!owner || owner != pinShelf || owner.groupButton != self || !owner.managerOpen ||
        self.window != owner.manager || self.superview != owner.manager.contentView || self.hidden ||
        owner.manager.miniaturized || owner.pages.selectedSegment != 0 ||
        owner.openGroup.hidden || pinOpenGroup(owner) != self.group ||
        owner.generation != self.generation) return NO;
#ifdef RUSTSHOT_SMOKE
    if (pinDirectFixture) return YES;
#endif
    return owner.manager.visible;
}
- (BOOL)ready {
    RSPinShelf *owner = self.owner;
    return self.current && !owner.confirming && !owner.batchActive && !owner.pending &&
        !owner.recent.restoring && !owner.recent.terminating && !owner.manager.attachedSheet;
}
- (BOOL)validMember:(RSPinGroupMember *)member {
    RSPinPanel *pin = member.pin;
    if (!pin || pin.pinGroup != self.group || pin.contentEpoch != member.epoch ||
        pin.visible != member.visible || pin.miniaturized || pin.finishingPin || pin.working ||
        pin.input || pin.titleUI.field || pin.scan || pin.editingAccess || pin.attachedSheet ||
        pin.comparison || pin.redacting || pin.privacy.current ||
        ![pin.contentView isKindOfClass:RSPinCanvas.class]) return NO;
    RSPinCanvas *view = (RSPinCanvas *)pin.contentView;
    return !view.tool && !view.find && !view.readingRequest && !view.reading && !view.draggingCrop && !view.textTracking;
}
- (BOOL)preflight {
    if (!self.ready || !self.members.count) return NO;
    NSUInteger i = 0;
    for (RSPinPanel *pin in self.owner.pins) {
        if (pin.pinGroup != self.group) continue;
        if (i >= self.members.count || self.members[i].pin != pin || ![self validMember:self.members[i]]) return NO;
        ++i;
    }
    return i == self.members.count;
}
- (void)toggleGroup:(NSButton *)sender {
    if (sender != self || !self.enabled || !self.current) return;
    RSPinShelf *owner = self.owner;
    self.enabled = NO;
    if (![self preflight]) {
        [owner renderList];
        pinManagerNotice(owner,label(@"贴图已变化或正在操作、受保护，请检查本组。",
                                     @"Group changed, busy or protected. Check the pins first."));
        return;
    }
    pinEndLocation(owner);
    // AppKit may deliver window callbacks during ordering. Check each
    // remaining target and undo partial reveals, never re-show a hidden pin
    // to roll back a failed hide. Neither path tiles, refits or unlocks pins.
    BOOL complete = YES;
    NSMutableArray<RSPinGroupMember *> *revealed = [NSMutableArray array];
    @try {
        for (RSPinGroupMember *member in self.members) {
            RSPinPanel *pin = member.pin;
            if (!self.ready || ![self validMember:member] || ![owner.pins containsObject:pin]) {
                complete = NO;
                break;
            }
            if (member.visible != self.hidePins) continue;
            if (self.hidePins) [pin orderOut:nil];
            else {
                [revealed addObject:member];
                [pin orderFrontRegardless];
            }
            if (pin.visible == self.hidePins) { complete = NO; break; }
        }
    } @catch (NSException *exception) { complete = NO; }
    if (!complete) for (RSPinGroupMember *member in revealed) {
        RSPinPanel *pin = member.pin;
        if (pin.visible && pin.contentEpoch == member.epoch && pin.pinGroup == self.group &&
            [owner.pins containsObject:pin]) [pin orderOut:nil];
    }
    if (!self.current) return;
    [owner renderList];
    if (!complete) pinManagerNotice(owner,label(@"未能切换整组，请检查贴图。",@"Could not switch every pin. Check the group."));
}
@end

enum { RSPinRowLocate = 1, RSPinRowLock, RSPinRowThrough, RSPinRowGroup = 10 };

@interface RSPinRowButton : NSButton
@property(nonatomic,weak) RSPinShelf *owner;
@property(nonatomic,weak) RSPinPanel *pin;
@property(nonatomic,strong) NSMenu *trackingMenu;
@property(nonatomic) NSUInteger generation, epoch;
@property(nonatomic) NSInteger group;
@property(nonatomic) BOOL wasVisible, wasLocked, wasThrough, wasPrivate;
- (NSMenu *)commands;
- (void)openPinCommands:(id)sender;
- (void)applyPinCommand:(NSMenuItem *)item;
@end

@implementation RSPinRowButton
- (BOOL)canChange {
    RSPinShelf *owner = self.owner;
    RSPinPanel *pin = self.pin;
    if (!owner || !pin || !owner.managerOpen || owner.manager.miniaturized ||
        owner.pages.selectedSegment != 0 || self.window != owner.manager ||
        self.superview != owner.list.documentView || ![owner.pins containsObject:pin] ||
        owner.confirming || owner.batchActive || owner.recent.terminating || owner.recent.restoring ||
        owner.manager.attachedSheet || pin.working || pin.input || pin.scan || pin.attachedSheet ||
        pin.finishingPin || pin.redacting || ![pin.contentView isKindOfClass:RSPinCanvas.class]) return NO;
    NSInteger filter = pinOpenGroup(owner);
    RSPinCanvas *canvas = (RSPinCanvas *)pin.contentView;
    return (filter == AllPinGroups || filter == pin.pinGroup) && !canvas.tool &&
        !canvas.find && !canvas.readingRequest && !canvas.reading.reviewing && !canvas.draggingCrop;
}
- (NSMenu *)commands {
    RSPinPanel *pin = self.pin;
    RSPinShelf *owner = self.owner;
    BOOL ready = self.canChange;
    self.generation = owner.generation;
    self.epoch = pin.contentEpoch;
    self.group = pin.pinGroup;
    self.wasVisible = pin.visible;
    self.wasLocked = pin.locked;
    self.wasThrough = pin.ignoresMouseEvents;
    self.wasPrivate = pin.privacy.current;
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    self.trackingMenu = menu;
    SEL action = @selector(applyPinCommand:);
    if (!ready)
        menuAction(menu,label(@"请先完成贴图操作", @"Finish the current pin operation first"),nil,NULL).enabled = NO;
    NSString *title = label(@"在屏幕上标出", @"Show on Screen");
    if (!pin.visible || pin.miniaturized) title = label(@"请先显示贴图", @"Show the pin first");
    else if (pin.privacy.current || pin.redacting)
        title = label(@"隐私保护中，无法定位", @"Location unavailable for protected pins");
    NSMenuItem *locate = menuAction(menu,title,self,action);
    locate.tag = RSPinRowLocate;
    locate.enabled = ready && pinCanLocate(pin);
    NSMenuItem *lock = menuAction(menu,label(@"锁定位置和大小", @"Lock Position and Size"),self,action);
    lock.tag = RSPinRowLock;
    lock.state = pin.locked ? NSControlStateValueOn : NSControlStateValueOff;
    lock.enabled = ready;
    NSMenuItem *through = menuAction(menu,label(@"鼠标穿透", @"Click Through"),self,action);
    through.tag = RSPinRowThrough;
    through.state = pin.ignoresMouseEvents ? NSControlStateValueOn : NSControlStateValueOff;
    through.enabled = ready;
    [menu addItem:NSMenuItem.separatorItem];
    menuAction(menu,label(@"移到分组", @"Move to Group"),nil,NULL).enabled = NO;
    for (NSInteger group = 0; group <= 3; ++group) {
        NSMenuItem *item = menuAction(menu,groupTitle(group),self,action);
        item.tag = RSPinRowGroup + group;
        item.state = pin.pinGroup == group ? NSControlStateValueOn : NSControlStateValueOff;
        item.enabled = ready && pin.pinGroup != group;
    }
    return menu;
}
- (void)openPinCommands:(id)sender {
    NSMenu *menu = self.commands;
    if (![menu popUpMenuPositioningItem:nil atLocation:NSZeroPoint inView:self]) self.trackingMenu = nil;
}
- (void)applyPinCommand:(NSMenuItem *)item {
    if (!item.enabled || item.target != self || !item.menu || item.menu != self.trackingMenu) return;
    NSInteger command = item.tag;
    self.trackingMenu = nil;
    RSPinShelf *owner = self.owner;
    RSPinPanel *pin = self.pin;
    if (!self.canChange || owner.generation != self.generation || pin.contentEpoch != self.epoch ||
        pin.pinGroup != self.group || pin.visible != self.wasVisible || pin.locked != self.wasLocked ||
        pin.ignoresMouseEvents != self.wasThrough || pin.privacy.current != self.wasPrivate) {
        if (owner.managerOpen)
            pinManagerNotice(owner,label(@"贴图已变化，请重新选择。", @"The pin changed. Select it again."));
        return;
    }
    if (command == RSPinRowLocate) {
        if (!pinShowLocation(owner,pin))
            pinManagerNotice(owner,label(@"当前屏幕无法定位，可尝试“恢复”。",
                                        @"Pin out of view. Try Restore."));
        return;
    }
    if (command == RSPinRowLock) [pin toggleLock:self];
    else if (command == RSPinRowThrough) [pin setPinThrough:!self.wasThrough revealManager:NO];
    else if (command >= RSPinRowGroup && command <= RSPinRowGroup+3)
        pin.pinGroup = command - RSPinRowGroup;
    else return;
    [owner refresh];
}
@end
