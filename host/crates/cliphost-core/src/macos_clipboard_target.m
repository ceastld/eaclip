// One explicit Paste Next command. No keyboard monitoring, event injection,
// reading the focused text or activating another app on the user's behalf.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <stdbool.h>
#include <unistd.h>

enum { ECReady, ECTrust, ECNoTarget, ECChanged, ECUnavailable, ECBoardChanged, ECUncertain, ECRetired };

@interface ECQueueReceiver : NSObject
@property(nonatomic) pid_t pid;
@property(nonatomic,strong) id application, window, field, paste;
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

static BOOL ecSameFocus(ECQueueReceiver *r) {
    if (!AXIsProcessTrusted() || !ecHasPid(r.application,r.pid)) return NO;
    id system = CFBridgingRelease(AXUIElementCreateSystemWide());
    if (!ecHasPid(ecRead(system,kAXFocusedApplicationAttribute),r.pid)) return NO;
    id field = ecRead(r.application,kAXFocusedUIElementAttribute);
    if (!ecHasPid(field,r.pid) || !ecMatches(field,r.field)) return NO;
    CFTypeRef subrole = NULL;
    AXError status = AXUIElementCopyAttributeValue(ecElement(field),kAXSubroleAttribute,&subrole);
    id detail = CFBridgingRelease(subrole);
    if (status != kAXErrorSuccess && status != kAXErrorAttributeUnsupported && status != kAXErrorNoValue)
        return NO;
    if (!ecSafeRole(ecRead(field,kAXRoleAttribute),detail)) return NO;
    return ecMatches(ecRead(r.application,kAXFocusedWindowAttribute),r.window) &&
        NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier == r.pid;
}

// Worker only. pid is captured in the menu/hotkey callback, before any
// asynchronous hop. Only this user-selected direct paste may request trust.
int eaclip_queue_begin(int32_t pid,void **output) {
    if (!output || NSThread.isMainThread || pid <= 0 || pid == getpid()) return ECNoTarget;
    *output = NULL;
    @autoreleasepool {
        @try {
            if (!AXIsProcessTrusted()) {
                NSDictionary *ask = @{(__bridge NSString *)kAXTrustedCheckOptionPrompt:@YES};
                AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)ask);
                return ECTrust;
            }
            ECQueueReceiver *r = [ECQueueReceiver new];
            NSTimeInterval began = NSProcessInfo.processInfo.systemUptime;
            r.pid = pid;
            r.application = CFBridgingRelease(AXUIElementCreateApplication(pid));
            if (!ecElement(r.application)) return ECNoTarget;
            AXUIElementSetMessagingTimeout(ecElement(r.application),.40f);
            r.window = ecRead(r.application,kAXFocusedWindowAttribute);
            r.field = ecRead(r.application,kAXFocusedUIElementAttribute);
            if (NSProcessInfo.processInfo.systemUptime - began > .35) return ECChanged;
            if (!ecHasPid(r.window,pid) || !ecSameFocus(r)) return ECNoTarget;
            r.paste = ecFindPaste(r.application);
            if (!ecHasPid(r.paste,pid)) return ECUnavailable;
            if (!ecSameFocus(r)) return ECChanged;
            *output = (__bridge_retained void *)r;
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
        return ecPasteTitle(@"粘贴") && ecPasteTitle(@"Paste") && !ecPasteTitle(@"Delete") &&
            ecCommand(menu,@"V",@0) && ecCommand(menu,@"v",@0) &&
            !ecCommand(menu,@"v",nil) && !ecCommand(menu,@"v",@1) &&
            !ecCommand(menu,@"v",@8) && !ecCommand(menu,@"c",@0) &&
            !ecCommand(role,@"V",@0) && ecSafeRole(role,nil) &&
            !ecSafeRole(role,secure) && !ecSafeRole(secure,nil) && !ecSafeRole(nil,nil);
    }
}
