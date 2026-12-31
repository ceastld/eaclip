// One explicit paste. The list can return to the original app via AppKit,
// but AX never restores a field, reads its contents or synthesizes keystrokes.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <limits.h>
#include <stdbool.h>
#include <unistd.h>

enum { ECReady, ECTrust, ECNoTarget, ECChanged, ECUnavailable, ECBoardChanged, ECUncertain, ECRetired };

@interface ECQueueReceiver : NSObject
@property(nonatomic) pid_t pid;
@property(nonatomic) BOOL notice;
@property(nonatomic) CFRange selection;
@property(nonatomic,strong) id application, window, field, paste;
@property(nonatomic) int status;
@end
@implementation ECQueueReceiver
@end

static AXUIElementRef ecElement(id object) {
    return object && CFGetTypeID((__bridge CFTypeRef)object) == AXUIElementGetTypeID()
        ? (__bridge AXUIElementRef)object : NULL;
}

static id ecRead(id object, CFStringRef attribute) {
    AXUIElementRef element = ecElement(object);
    if (!element) return nil;
    CFTypeRef value = NULL;
    AXError e = AXUIElementCopyAttributeValue(element,attribute,&value);
    return e == kAXErrorSuccess ? CFBridgingRelease(value) : nil;
}

static BOOL ecMatches(id a, id b) {
    return a && b && CFEqual((__bridge CFTypeRef)a,(__bridge CFTypeRef)b);
}

// For an AX menu item, zero modifiers means the regular Command shortcut.
// Reject Option, Shift, Control, no-Command and non-menu elements.
static BOOL ecCommand(id role, id character, id modifiers) {
    return [role isEqual:(__bridge NSString *)kAXMenuItemRole] &&
        [character isKindOfClass:NSString.class] && [character length] == 1 &&
        [[character uppercaseString] isEqual:@"V"] &&
        [modifiers isKindOfClass:NSNumber.class] && [modifiers integerValue] == 0;
}

// A reassigned shortcut must not invoke an unrelated command.
static BOOL ecPasteTitle(id title) {
    if (![title isKindOfClass:NSString.class]) return NO;
    return [@[@"paste",@"粘贴",@"貼上",@"粘貼",@"ペースト",@"붙여넣기",@"einfügen",@"coller",
              @"pegar",@"incolla",@"colar",@"вставить",@"plakken",@"wklej",@"yapıştır"]
        containsObject:[title lowercaseString]];
}

static BOOL ecPasteCommand(id item) {
    id key = ecRead(item,kAXMenuItemCmdCharAttribute);
    if (![key isKindOfClass:NSString.class] || ![[key uppercaseString] isEqual:@"V"]) return NO;
    return ecCommand(ecRead(item,kAXRoleAttribute),key,ecRead(item,kAXMenuItemCmdModifiersAttribute)) &&
        ecPasteTitle(ecRead(item,kAXTitleAttribute));
}

static NSArray *ecChildren(id parent) {
    id values = ecRead(parent,kAXChildrenAttribute);
    return [values isKindOfClass:NSArray.class] ? values : nil;
}

static id ecFindPaste(id app) {
    // Limit the search to the top level of each application menu. Avoid
    // descending into submenus containing documents, services or history.
    NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 2.;
    NSArray *bar = ecChildren(ecRead(app,kAXMenuBarAttribute));
    if (bar.count > 32) return nil;
    for (id section in bar) {
        if (NSProcessInfo.processInfo.systemUptime >= deadline) return nil;
        NSArray *entries = ecChildren(ecChildren(section).firstObject);
        if (entries.count > 256) continue;
        for (id item in entries) {
            if (NSProcessInfo.processInfo.systemUptime >= deadline) return nil;
            if (ecPasteCommand(item)) return item;
        }
    }
    return nil;
}

static BOOL ecHasPid(id object,pid_t expected) {
    pid_t pid = 0;
    AXUIElementRef element = ecElement(object);
    return element && AXUIElementGetPid(element,&pid) == kAXErrorSuccess && pid == expected;
}

static BOOL ecSafeRole(id role, id subrole) {
    return [role isKindOfClass:NSString.class] &&
        ![role isEqual:(__bridge NSString *)kAXSecureTextFieldSubrole] &&
        ![subrole isEqual:(__bridge NSString *)kAXSecureTextFieldSubrole];
}

// Take the window and focused control from the same AX request, both at
// key-down and immediately before the worker hands off to Paste.
static NSArray *ecFocusPair(ECQueueReceiver *r) {
    AXUIElementRef app = ecElement(r.application);
    if (!app) return nil;
    NSArray *keys = @[(__bridge NSString *)kAXFocusedWindowAttribute,
                      (__bridge NSString *)kAXFocusedUIElementAttribute];
    CFArrayRef result = NULL;
    AXError status = AXUIElementCopyMultipleAttributeValues(app, (__bridge CFArrayRef)keys,
        kAXCopyMultipleAttributeOptionStopOnError, &result);
    NSArray *values = CFBridgingRelease(result);
    if (status != kAXErrorSuccess || values.count != 2 ||
        !ecHasPid(values[0],r.pid) || !ecHasPid(values[1],r.pid)) return nil;
    return values;
}

static BOOL ecMatchesFocus(id window, id field, NSArray *pair) {
    return pair.count == 2 && ecMatches(window,pair[0]) && ecMatches(field,pair[1]);
}

static BOOL ecNoticeRole(id role) {
    return [role isEqual:(__bridge NSString *)kAXTextFieldRole] ||
        [role isEqual:(__bridge NSString *)kAXTextAreaRole] ||
        [role isEqual:(__bridge NSString *)kAXComboBoxRole];
}

// Capture only the offsets, never the selection contents. Controls which
// cannot supply a caret/selection are ineligible for a notice paste.
static BOOL ecSelection(id value, CFRange *range) {
    if (!value || CFGetTypeID((__bridge CFTypeRef)value) != AXValueGetTypeID()) return NO;
    AXValueRef ax = (__bridge AXValueRef)value;
    return AXValueGetType(ax) == kAXValueTypeCFRange && AXValueGetValue(ax,kAXValueTypeCFRange,range) &&
        range->location >= 0 && range->length >= 0 && range->length <= LONG_MAX - range->location;
}

static BOOL ecSameSelection(CFRange expected,id value) {
    CFRange range;
    return ecSelection(value,&range) && expected.location == range.location && expected.length == range.length;
}

static BOOL ecSafeField(ECQueueReceiver *r) {
    if (!AXIsProcessTrusted() || !ecHasPid(r.application,r.pid)) return NO;
    // Inspect the captured field first. A Tab during these potentially slow
    // role queries must invalidate the final pair, even in the same window.
    id field = r.field;
    if (!ecHasPid(field,r.pid)) return NO;
    CFTypeRef subrole = NULL;
    AXError status = AXUIElementCopyAttributeValue(ecElement(field),kAXSubroleAttribute,&subrole);
    id detail = CFBridgingRelease(subrole);
    if (status != kAXErrorSuccess && status != kAXErrorAttributeUnsupported && status != kAXErrorNoValue)
        return NO;
    id role = ecRead(field,kAXRoleAttribute);
    return ecSafeRole(role,detail) && (!r.notice || ecNoticeRole(role));
}

static BOOL ecSameFocus(ECQueueReceiver *r) {
    if (!ecSafeField(r)) return NO;
    id system = CFBridgingRelease(AXUIElementCreateSystemWide());
    if (!ecHasPid(ecRead(system,kAXFocusedApplicationAttribute),r.pid)) return NO;
    if (r.notice && !ecSameSelection(r.selection,ecRead(r.field,kAXSelectedTextRangeAttribute))) return NO;
    return ecMatchesFocus(r.window,r.field,ecFocusPair(r)) &&
        NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier == r.pid;
}

// The event handler takes a short, read-only snapshot before dispatch. Never
// substitute whatever happens to be focused when the worker eventually runs.
static int ecSnapshotFocus(ECQueueReceiver *r) {
    if (!AXIsProcessTrusted()) return ECTrust;
    r.application = CFBridgingRelease(AXUIElementCreateApplication(r.pid));
    AXUIElementRef app = ecElement(r.application);
    if (!app || AXUIElementSetMessagingTimeout(app, .060f) != kAXErrorSuccess) return ECUnavailable;
    NSArray *values = ecFocusPair(r);
    if (!values) return ECNoTarget;
    r.window = values[0];
    r.field = values[1];
    return ECReady;
}

void *eaclip_queue_snapshot(int32_t pid) {
    if (!NSThread.isMainThread || pid <= 0 || pid == getpid()) return NULL;
    @autoreleasepool {
        @try {
            ECQueueReceiver *r = [ECQueueReceiver new];
            r.pid = pid;
            r.status = ecSnapshotFocus(r);
            return (__bridge_retained void *)r;
        } @catch (NSException *e) { return NULL; }
    }
}

// A list destination is optional and is advertised only for a trusted, safe
// snapshot. Never ask for AX access just because the user opened history.
void *eaclip_list_snapshot(int32_t pid) {
    @autoreleasepool {
        @try {
            ECQueueReceiver *r = CFBridgingRelease(eaclip_queue_snapshot(pid));
            if (!r || r.status != ECReady || !ecSafeField(r)) return NULL;
            return (__bridge_retained void *)r;
        } @catch (NSException *e) { return NULL; }
    }
}

// A non-activating panel must bind the current external target at click time.
// Unlike a list, this path never activates or restores another application.
void *eaclip_notice_snapshot(int32_t pid) {
    if (!NSThread.isMainThread || pid <= 0 || pid == getpid()) return NULL;
    @autoreleasepool {
        @try {
            ECQueueReceiver *r = CFBridgingRelease(eaclip_queue_snapshot(pid));
            if (!r || r.status != ECReady ||
                AXUIElementSetMessagingTimeout(ecElement(r.field),.060f) != kAXErrorSuccess) return NULL;
            r.notice = YES;
            CFRange selection;
            if (!ecSafeField(r) || !ecSelection(ecRead(r.field,kAXSelectedTextRangeAttribute),&selection) ||
                !ecMatchesFocus(r.window,r.field,ecFocusPair(r)) ||
                NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier != pid) return NULL;
            r.selection = selection;
            return (__bridge_retained void *)r;
        } @catch (NSException *e) { return NULL; }
    }
}

// Worker only. Only an explicit paste (after key-up) can request permission.
int eaclip_queue_begin(void *handle) {
    if (!handle || NSThread.isMainThread) return ECNoTarget;
    @autoreleasepool {
        @try {
            ECQueueReceiver *r = (__bridge ECQueueReceiver *)handle;
            if (r.status == ECTrust && !AXIsProcessTrusted()) {
                NSDictionary *ask = @{(__bridge NSString *)kAXTrustedCheckOptionPrompt:@YES};
                AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)ask);
                return ECTrust;
            }
            if (r.status != ECReady) return r.status;
            if (AXUIElementSetMessagingTimeout(ecElement(r.application),.40f) != kAXErrorSuccess)
                return ECUnavailable;
            if (!ecSameFocus(r)) return ECChanged;
            r.paste = ecFindPaste(r.application);
            if (!ecHasPid(r.paste,r.pid)) return ECUnavailable;
            if (!ecSameFocus(r)) return ECChanged;
            return ECReady;
        } @catch (NSException *e) { return ECUnavailable; }
    }
}

int eaclip_queue_execute(void *target,int64_t version,bool press,
                         bool (*current)(const void *),const void *context) {
    if (!target || NSThread.isMainThread) return ECNoTarget;
    @autoreleasepool {
        @try {
            ECQueueReceiver *r = (__bridge ECQueueReceiver *)target;
            if (!ecHasPid(r.paste,r.pid) || !ecPasteCommand(r.paste)) return ECUnavailable;
            if (press && ![ecRead(r.paste,kAXEnabledAttribute) isEqual:@YES]) return ECUnavailable;
            if (!ecSameFocus(r)) return ECChanged;
            NSPasteboard *board = NSPasteboard.generalPasteboard;
            if (!board || board.changeCount != version) return ECBoardChanged;
            if (!current || !current(context)) return ECRetired;
            if (!press) return ECReady;
            // Never retry an uncertain result. The other app may have handled it.
            return AXUIElementPerformAction(ecElement(r.paste),kAXPressAction) == kAXErrorSuccess
                ? ECReady : ECUncertain;
        } @catch (NSException *e) { return ECUncertain; }
    }
}

void eaclip_queue_release(void *handle) {
    @autoreleasepool {
        if (handle) (void)CFBridgingRelease(handle);
    }
}

// Pure admission checks. Never query a running application or request access.
bool eaclip_queue_test_command(void) {
    @autoreleasepool {
        id menu = (__bridge NSString *)kAXMenuItemRole;
        id role = (__bridge NSString *)kAXTextFieldRole;
        id secure = (__bridge NSString *)kAXSecureTextFieldSubrole;
        CFRange caret = CFRangeMake(4,0), overflow = CFRangeMake(LONG_MAX,1);
        id spot = CFBridgingRelease(AXValueCreate(kAXValueTypeCFRange,&caret));
        id invalid = CFBridgingRelease(AXValueCreate(kAXValueTypeCFRange,&overflow));
        return !eaclip_notice_snapshot(0) && !eaclip_notice_snapshot(getpid()) &&
            ecNoticeRole(role) && ecNoticeRole((__bridge NSString *)kAXTextAreaRole) &&
            !ecNoticeRole(menu) && !ecNoticeRole(secure) && !ecNoticeRole(nil) &&
            ecSameSelection(caret,spot) && !ecSameSelection(CFRangeMake(5,0),spot) &&
            !ecSameSelection(CFRangeMake(4,1),spot) && !ecSameSelection(overflow,invalid) &&
            !ecSameSelection(caret,@"") && !ecSameSelection(caret,nil) &&
            !eaclip_queue_snapshot(0) && !eaclip_list_snapshot(0) && eaclip_queue_begin(NULL) == ECNoTarget &&
            ecMatchesFocus(@"window", @"field", @[@"window", @"field"]) &&
            !ecMatchesFocus(@"window", @"field", @[@"window", @"another field"]) &&
            !ecMatchesFocus(@"window", @"field", @[@"other window", @"field"]) &&
            !ecMatchesFocus(@"window", @"field", @[@"window"]) &&
            !ecMatchesFocus(@"window", @"field", nil) &&
            ecPasteTitle(@"粘贴") && ecPasteTitle(@"Paste") && !ecPasteTitle(@"Delete") &&
            ecCommand(menu,@"V",@0) && ecCommand(menu,@"v",@0) &&
            !ecCommand(menu,@"v",nil) && !ecCommand(menu,@"v",@1) &&
            !ecCommand(menu,@"v",@8) && !ecCommand(menu,@"c",@0) &&
            !ecCommand(role,@"V",@0) && ecSafeRole(role,nil) &&
            !ecSafeRole(role,secure) && !ecSafeRole(secure,nil) && !ecSafeRole(nil,nil);
    }
}
