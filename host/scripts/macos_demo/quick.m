// Render the actual Quick Paste panel offscreen. All actions terminate here.
#define EACLIP_QUICK_PANEL_SMOKE 1
#define main ecQuickPanelSmokeMain
#import "../../crates/cliphost-gpui/src/macos_quick_panel.m"
#undef main
#import "frames.h"

static NSData *brief, *schedule, *poster;
static NSData *handbookPage;
static BOOL unexpected;
static NSUInteger confirmations;

static NSData *wireData(id value) {
    return [NSJSONSerialization dataWithJSONObject:value options:0 error:NULL];
}

static NSColor *ink(unsigned rgb) {
    return [NSColor colorWithSRGBRed:((rgb>>16)&255)/255.0 green:((rgb>>8)&255)/255.0
                               blue:(rgb&255)/255.0 alpha:1];
}

// A small original poster. This goes through the product PNG decoder.
static NSData *makePoster(void) {
    NSBitmapImageRep *bitmap = testBitmap(620, 490);
    NSGraphicsContext *context = [NSGraphicsContext graphicsContextWithBitmapImageRep:bitmap];
    if (!context) return nil;
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext = context;
    [ink(0xfff4da) setFill];
    NSRectFill(NSMakeRect(0,0,620,490));
    [ink(0xff6844) setFill];
    [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(374,174,176,176)] fill];
    for (int layer = 0; layer < 3; ++layer) {
        unsigned colors[] = {0x54c1b2,0x008c91,0x093f51};
        [ink(colors[layer]) setFill];
        NSBezierPath *wave = [NSBezierPath bezierPath];
        [wave moveToPoint:NSZeroPoint];
        for (int x = 0; x <= 620; x += 2) {
            CGFloat y = 208 - layer*59 + 44*sin(x/112.0 + 1.8*layer) + 12*cos(x/53.0 + layer);
            [wave lineToPoint:NSMakePoint(x,y)];
        }
        [wave lineToPoint:NSMakePoint(620,0)];
        [wave closePath];
        [wave fill];
    }
    void (^label)(NSString *, CGFloat, CGFloat, CGFloat, unsigned) =
        ^(NSString *value, CGFloat x, CGFloat y, CGFloat size, unsigned color) {
            [value drawAtPoint:NSMakePoint(x,y) withAttributes:@{
                NSFontAttributeName:[NSFont systemFontOfSize:size weight:NSFontWeightBold],
                NSForegroundColorAttributeName:ink(color)}];
        };
    label(@"青屿设计周",34,372,60,0x093f51);
    label(@"QINGYU    DESIGN    WEEK",38,338,21,0x093f51);
    label(@"06 / 12 — 06 / 16",38,294,25,0x093f51);
    label(@"海岸艺术中心",40,22,20,0xfff4da);
    label(@"QY   /   07",474,22,20,0xfff4da);
    [NSGraphicsContext restoreGraphicsState];
    return [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
}

static NSDictionary *item(NSString *kind, NSString *title, NSString *body, BOOL pinned) {
    return @{@"kind":kind, @"title":title, @"preview":body, @"pinned":pinned ? @YES : @NO,
             @"canOpen":[kind isEqual:@"link"] ? @YES : @NO};
}

static NSData *makeModel(void) {
    NSArray *runs = @[
        @{@"text":@"青屿设计周  ·  开幕邀请\n\n", @"flags":@1, @"colors":@[@0x007c76,@0x67dccc]},
        @{@"text":@"六月，一起去海边看展。\n\n", @"flags":@1},
        @{@"text":@"从旧码头的路牌到渔船上的手绘字，十二组设计师把小岛上的日常搬进了艺术中心。\n\n", @"flags":@0},
        @{@"text":@"开幕导览\n", @"flags":@1, @"colors":@[@0x007c76,@0x67dccc]},
        @{@"text":@"6 月 12 日  10:00\n海岸艺术中心  ·  一层中庭\n\n欢迎带一本速写本来。", @"flags":@0}];
    brief = wireData(runs);
    NSString *notes = @"开幕日  /  现场执行手册\n\n"
        @"08:00   场地交接\n检查入口雨棚和无障碍通道，预留推车空间。\n\n"
        @"08:30   展品复核\n沿蓝色动线检查展签，核对作品名及作者。\n\n"
        @"09:00   志愿者集合\n领取胸卡和地图，熟悉各自负责的展区。\n\n"
        @"09:30   开放入场\n岛民通道在左侧，预约观众从右侧进场。\n\n"
        @"10:00   开幕导览\n中庭集合，第一站是旧码头的招牌。\n\n"
        @"11:00   版画体验\n每桌准备两套滚筒和三种颜色的油墨。\n\n"
        @"12:00   午间轮班\n前台保留两人值守，补充饮用水和地图。\n\n"
        @"14:00   设计对谈\n检查投影与字幕，第一排留给分享嘉宾。";
    NSArray *agenda = @[
        @[@"时间",@"活动",@"地点"], @[@"09:30",@"入场签到",@"主入口"],
        @[@"10:00",@"开幕导览",@"中庭"], @[@"10:30",@"海岛字体展",@"一号厅"],
        @[@"11:00",@"版画体验",@"工作室"], @[@"11:30",@"海岸摄影",@"二号厅"],
        @[@"12:00",@"午间市集",@"草坪"], @[@"13:00",@"海报交换",@"书店"],
        @[@"13:30",@"材料实验",@"工作室"], @[@"14:00",@"设计对谈",@"报告厅"],
        @[@"14:40",@"自由交流",@"中庭"], @[@"15:00",@"手工装帧",@"书店"],
        @[@"15:30",@"沿岸速写",@"西码头"], @[@"16:00",@"落日放映",@"三号厅"],
        @[@"17:00",@"作品分享",@"中庭"], @[@"17:30",@"合影留念",@"草坪"],
        @[@"18:00",@"闭馆",@"主入口"]];
    NSMutableArray *rows = [NSMutableArray array], *lines = [NSMutableArray array];
    for (NSArray *line in agenda) {
        NSMutableArray *cells = [NSMutableArray array];
        for (NSString *text in line)
            [cells addObject:@{@"text":text, @"header":rows.count == 0 ? @YES : @NO}];
        [rows addObject:cells];
        [lines addObject:[line componentsJoinedByString:@"\t"]];
    }
    schedule = wireData(@{@"rows":rows});
    NSString *page = [notes stringByPaddingToLength:8192 withString:@"\n\n活动安排\n\n" startingAtIndex:0];
    handbookPage = [page dataUsingEncoding:NSUTF8StringEncoding];
    NSMutableDictionary *longRow = [item(@"text",@"设计周完整手册",
        [[page substringToIndex:4094] stringByAppendingString:@"…"],NO) mutableCopy];
    longRow[@"previewTruncated"] = @YES;
    NSMutableDictionary *colorRow = [item(@"text",@"#088B79B3",@"#088B79B3",NO) mutableCopy];
    colorRow[@"swatch"] = @[@8,@139,@121,@179];
    NSArray *items = @[
        item(@"html",@"青屿设计周 · 开幕邀请",[[runs valueForKey:@"text"] componentsJoinedByString:@""],NO),
        item(@"text",@"开幕日现场执行手册",notes,NO),
        item(@"html",@"活动日程表 · 6 月 12 日",[lines componentsJoinedByString:@"\n"],NO),
        item(@"link",@"展览预约入口",@"https://example.org/qingyu",NO),
        item(@"image",@"设计周主海报",@"",NO),
        longRow, colorRow,
        item(@"text",@"场馆开放时间",@"09:30 — 18:00",YES),
        item(@"text",@"观众服务台",@"一层东侧入口，蓝色旗帜下。",YES)];
    // The demo exercises the capture-enabled image row. Real menus send the
    // same explicit capability, and a missing flag leaves Pin unavailable.
    return wireData(@{@"selected":@0, @"items":items, @"canArm":@YES, @"canDelete":@YES,
                      @"canPin":@YES});
}

static void showSelection(uint64_t session, uint32_t action, uint32_t index) {
    if (action == ECQuickPanelConfirm) { ++confirmations; return; }
    if (action != ECQuickPanelChanged || index != surface().selected) { unexpected = YES; return; }
    if (index == 0 || index == 2) {
        NSData *payload = index == 0 ? brief : schedule;
        ec_quick_panel_rich(session, index, payload.bytes, payload.length);
    } else if (index == 4) {
        ec_quick_panel_image(session, index, poster.bytes, poster.length);
    }
}

static CGFloat progress(int frame, int begin, int end) {
    CGFloat t = MAX(0., MIN(1., (frame-begin)/(double)(end-begin)));
    return t*t*(3-2*t);
}

static NSPoint cursor(ECQuickSurface *view, int frame) {
    CGFloat right = NSMaxX(view.previewRect)-22;
    NSPoint open = fixturePoint(view.pinRect);
    struct Stop { int at; CGFloat x,y; };
    struct Stop stops[] = {
        {0,208,70},{7,208,70},{15,238,110},{17,238,110},
        {27,right,110},{32,right,222},{46,right,222},{52,right,150},
        {60,245,150},{62,245,150},{70,right,150},{75,right,210},
        {90,right,210},{94,right,190},{103,245,190},{105,245,190},
        {111,right,190},{116,open.x,open.y},{119,open.x,open.y},
        {124,right,230},{131,246,230},{143,246,230}};
    for (size_t i = 1; i < sizeof(stops)/sizeof(stops[0]); ++i) {
        struct Stop a = stops[i-1], b = stops[i];
        if (frame > b.at) continue;
        CGFloat t = progress(frame,a.at,b.at);
        return NSMakePoint(a.x + (b.x-a.x)*t, a.y + (b.y-a.y)*t);
    }
    return NSMakePoint(-1,-1);
}

static bool demoHandbookRequest(uint64_t session, uint32_t index, size_t page) {
    return session == 701 && index == 5 && page == 1;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSData *model = makeModel();
        poster = makePoster();
        CHECK(poster.length && brief.length && schedule.length);
        CHECK(ec_quick_panel_show(701, model.bytes, model.length, false, true, showSelection));
        ECQuickSurface *view = surface();
        CHECK(view && !activePanel.visible && view.visibleRows == 9);
        showSelection(701, ECQuickPanelChanged, 0);
        CHECK(view.richText);
        for (int i = 0; i < 144; ++i) @autoreleasepool {
            NSPoint mouse = cursor(view,i);
            [view pointerMoved:mouse];
            BOOL down = i == 15 || i == 60 || i == 103 || i == 131;
            if (down) [view pressAt:mouse];
            if (i == 16 || i == 61 || i == 104 || i == 132) [view releaseAt:mouse];
            int begin = i < 60 ? 32 : 75, end = i < 60 ? 46 : 90;
            if (i >= begin && i <= end) {
                CGFloat dy = (progress(i-1,begin,end)-progress(i,begin,end))*view.previewMaximum;
                [view scrollBy:dy precise:YES point:mouse
                         phase:i == begin ? NSEventPhaseBegan : NSEventPhaseChanged momentum:NSEventPhaseNone];
                if (i == end) {
                    [view scrollBy:0 precise:YES point:mouse phase:NSEventPhaseEnded momentum:NSEventPhaseNone];
                    CHECK(view.previewOffset > 20 && view.selected == (i < 60 ? 1 : 2));
                }
            }
            if (view.selected == 4 && !view.preview) CHECK(waitForPreview() && view.canPin);
            ecDemoFrame(view, @"quick", i, mouse, down);
            if (i == 60) CHECK(view.tableFits && view.previewOffset == 0);
            if (i == 118) CHECK(view.linkPainted && view.pinHovered);
            CHECK(!unexpected && !activePanel.visible);
        }
        CHECK(confirmations == 4 && view.selected == 4 && view.canPin);
        NSPoint outside = NSMakePoint(-1,-1);
        CHECK(ec_quick_panel_select(701,5));
        ec_quick_panel_text(701,5,0,2,handbookPage.bytes,handbookPage.length,demoHandbookRequest);
        CHECK(paintFixture(view,NSAppearanceNameAqua) && view.pagerPainted);
        [view pressAt:fixturePoint([view pageButton:3])];
        CHECK(view.loadingPage && view.requestedPage == 1);
        NSData *tail = [@"闭幕日  /  归还与交接\n\n16:00   归还工作室钥匙\n在一层服务台交还钥匙和胸卡。\n\n17:00   展品装箱\n请核对展品签收单，按展位号封箱。\n\n18:00   末班接驳车\n从艺术中心东门出发，直达南码头。"
            dataUsingEncoding:NSUTF8StringEncoding];
        ec_quick_panel_text(701,5,1,2,tail.bytes,tail.length,demoHandbookRequest);
        CHECK(view.page == 1 && !view.loadingPage && view.selected == 5);
        ecDemoFrame(view,@"preview",0,outside,NO);
        CHECK(ec_quick_panel_select(701,6));
        ecDemoFrame(view,@"preview",1,outside,NO);
        CHECK(confirmations == 4 && !unexpected);
        ec_quick_panel_close(701);
        // The same remaining rows are shown for a head and a non-head
        // choice. The panel receives synthetic display data and no target.
        NSDictionary *source = [NSJSONSerialization JSONObjectWithData:model options:0 error:NULL];
        NSMutableArray *rest = [source[@"items"] mutableCopy];
        rest[3] = item(@"text",@"主会场地址",@"海岸艺术中心  ·  青屿路 12 号",NO);
        rest[4] = @{@"kind":@"image",@"pinned":@NO,@"title":@"",@"preview":@"",@"rowImage":@YES};
        [rest removeLastObject];
        NSData *queue = wireData(@{@"items":rest,@"selected":@0,@"queueNext":@3,@"actionKeys":@[@0,@0,@81,@40]});
        CHECK(ec_quick_panel_show(702,queue.bytes,queue.length,false,true,showSelection));
        ECQuickSurface *list = surface();
        CHECK(list && !list.allowPin && list.queueNext == 3 && !activePanel.visible);
        NSBitmapImageRep *small = testBitmap(60,48);
        [NSGraphicsContext saveGraphicsState];
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithBitmapImageRep:small];
        [[[NSImage alloc] initWithData:poster] drawInRect:NSMakeRect(0,0,60,48)];
        [NSGraphicsContext restoreGraphicsState];
        uint32_t first;
        uint16_t visible, loaded;
        uint64_t revision = ec_quick_panel_rows(702,&first,&visible,&loaded);
        CHECK(revision && !first && (visible & 16) && !loaded);
        CHECK(ec_quick_panel_row(702,revision,4,60,48,small.bitmapData,60*48*4));
        showSelection(702,ECQuickPanelChanged,0);
        CHECK(list.richText);
        ecDemoFrame(list,@"queue",0,outside,NO);
        [list changeTo:4];
        CHECK(waitForPreview() && list.preview && !list.canPin && list.selected == 4);
        ecDemoFrame(list,@"queue",1,fixturePoint([list rowRect:4]),NO);
        CHECK(!unexpected && confirmations == 4 && !activePanel.visible);
        ec_quick_panel_close(702);

        rest[3] = @{@"kind":@"file", @"title":@"青屿设计周主海报.png", @"preview":@"青屿设计周主海报.png",
            @"pinned":@NO, @"fileCount":@1, @"canReveal":@YES, @"canPreviewFile":@YES, @"rowActions":@[@3,@0]};
        rest[4] = @{@"kind":@"image", @"pinned":@NO, @"title":@"", @"preview":@"",
            @"rowImage":@YES, @"rowActions":@[@1,@0]};
        NSData *actions = wireData(@{@"items":rest, @"selected":@3, @"canPin":@YES, @"canDelete":@YES,
            @"canArm":@YES, @"actionKeys":@[@68,@70,@81,@40,@80,@79]});
        CHECK(ec_quick_panel_show(703,actions.bytes,actions.length,false,true,showSelection));
        list = surface();
        revision = ec_quick_panel_rows(703,&first,&visible,&loaded);
        CHECK(revision && ec_quick_panel_row(703,revision,4,60,48,small.bitmapData,60*48*4));
        CHECK(paintFixture(list, NSAppearanceNameAqua) && [list rowAction:1] == ECQuickRowReveal);
        ecDemoFrame(list,@"action",0,fixturePoint(list.revealRect),NO);
        [list changeTo:4];
        CHECK(waitForPreview() && list.canPin && paintFixture(list, NSAppearanceNameAqua));
        CHECK(ec_quick_panel_action(703,4,1,true) == ECQuickRowPin);
        ecDemoFrame(list,@"action",1,outside,NO);
        CHECK(!unexpected && confirmations == 4 && !activePanel.visible);
        ec_quick_panel_close(703);
        return 0;
    }
}
