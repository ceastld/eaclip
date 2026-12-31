// Included by macos_status.m. All access stays on the AppKit main thread.
// Rust owns recipe validation. The menu receives only labels and key slots.
#pragma once

static NSString *const ecFlowPreference = @"EaClip.CaptureActions.v1";
static uint64_t ecFlowRevision;
static EventTime ecFlowEffective;
static NSArray<NSArray *> *ecFlowRows;
static ECShortcut ecFlowKeys[ECFlowLimit];
static NSData *ecFlowPrevious;
#ifdef EACLIP_STATUS_SMOKE
static BOOL ecFlowWriteFails;
static NSData *ecFlowMemory;
#endif

static id ecFlowRead(void) {
#ifdef EACLIP_STATUS_SMOKE
    return ecFlowMemory;
#else
    return [NSUserDefaults.standardUserDefaults objectForKey:ecFlowPreference];
#endif
}

static BOOL ecFlowWrite(NSData *data) {
    @try {
        id current = ecFlowRead();
        if (current != ecFlowPrevious && ![current isEqual:ecFlowPrevious]) return NO;
#ifdef EACLIP_STATUS_SMOKE
        if (ecFlowWriteFails) return NO;
        ecFlowMemory = data;
#else
        NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
        if ([defaults objectIsForcedForKey:ecFlowPreference]) return NO;
        [defaults setObject:data forKey:ecFlowPreference];
#endif
        ecFlowPrevious = data;
        return YES;
    } @catch (NSException *e) { return NO; }
}

intptr_t eaclip_capture_flows_read(uint8_t *out, size_t cap) {
    if (!NSThread.isMainThread || !out || ecFlowRevision) return -1;
    @autoreleasepool {
        @try {
            id data = ecFlowRead();
            if (!data) return 0;
            if (![data isKindOfClass:NSData.class] || ![data length] || [data length] > cap) return -1;
            ecFlowPrevious = [data copy];
            memcpy(out,ecFlowPrevious.bytes,ecFlowPrevious.length);
            return (intptr_t)ecFlowPrevious.length;
        } @catch (NSException *e) { return -1; }
    }
}

static BOOL ecFlowUses(UInt32 chord) {
    if (!ecCaptureEnabled) return NO;
    for (NSUInteger i=0; i<ecFlowRows.count; ++i)
        if (!ecFlowKeys[i].disabled && ecChordID(ecFlowKeys[i]) == chord) return YES;
    return NO;
}

static BOOL ecFlowCollides(ECShortcut key) {
    for (int i=0; i<ECKeyCount; ++i) {
        if (!ecKeys[i].disabled && ecChordID(ecKeys[i]) == ecChordID(key)) return YES;
    }
    return NO;
}

static BOOL ecFlowWanted(void) {
    if (!ecCaptureEnabled) return NO;
    for (NSUInteger i=0; i<ecFlowRows.count; ++i)
        if (!ecFlowKeys[i].disabled) return YES;
    return NO;
}

static BOOL ecFlowRegister(BOOL on) {
    BOOL any = NO;
    for (NSUInteger i=0; i<ecFlowRows.count; ++i) {
        ECShortcut *key = &ecFlowKeys[i];
        if (!on || !ecHandler || !ecShortcutWanted(*key) || ecFlowCollides(*key)) {
            ecReleaseBinding(key);
        } else if (!key->registration) {
            ecAcquireBinding(key,ecKeys,ecReserveShortcut);
        }
        if (key->registration) any = YES;
    }
    return any;
}

static void ecFlowSend(NSUInteger slot, uint64_t revision) {
    if (!ecSend || !ecCaptureEnabled || ecEditingKeys || !revision ||
        revision != ecFlowRevision || slot >= ecFlowRows.count) return;
    ec_quick_interrupt();
    ec_return_clear();
    ecSend((UInt32)(ECFlowFirst + slot),revision,NULL);
}

static OSStatus ecFlowDispatch(UInt32 identifier, BOOL pressed, EventTime when) {
    if (!ecHandler || !ecCaptureEnabled || when < ecFlowEffective) return eventNotHandledErr;
    for (NSUInteger i=0; i<ecFlowRows.count; ++i) {
        ECShortcut key = ecFlowKeys[i];
        if (key.registration && key.eventID == identifier && ecShortcutWanted(key)) {
            if (pressed) ecFlowSend(i,ecFlowRevision);
            return noErr;
        }
    }
    return eventNotHandledErr;
}

static void ecFlowMenu(NSMenu *parent, BOOL chinese) {
    NSMenuItem *root = [parent itemWithTag:ECFlows];
    if (!root) return;
    NSMenu *menu = [[NSMenu alloc] initWithTitle:root.title];
    menu.autoenablesItems = NO;
    for (NSUInteger i=0; i<ecFlowRows.count; ++i) {
        NSArray *row = ecFlowRows[i];
        if (![row[2] boolValue]) continue;
        NSString *title = row[chinese ? 0 : 1];
        ECShortcut key = ecFlowKeys[i];
        if (!key.disabled && ecHandler) {
            NSString *note = key.registration ? ecChord(key) :
                (chinese ? @"快捷键不可用" : @"Shortcut unavailable");
            title = [NSString stringWithFormat:@"%@    %@",title,note];
        }
        NSMenuItem *item = [menu addItemWithTitle:title action:@selector(performItem:) keyEquivalent:@""];
        item.target = root.target;
        item.tag = ECFlowFirst + i;
        item.representedObject = @(ecFlowRevision);
        item.enabled = ecCaptureEnabled;
    }
    root.submenu = menu;
    root.hidden = !ecCaptureEnabled || !menu.numberOfItems;
    root.enabled = !root.hidden;
}

static void ecFlowRenderCurrent(void);

static BOOL ecFlowDecode(NSArray *rows, ECShortcut *keys) {
    if (![rows isKindOfClass:NSArray.class] || !rows.count || rows.count > ECFlowLimit) return NO;
    NSUInteger count = 0;
    for (NSUInteger i=0; i<rows.count; ++i) {
        NSArray *r = rows[i];
        if (![r isKindOfClass:NSArray.class] || r.count != 4 ||
            ![r[0] isKindOfClass:NSString.class] || ![r[1] isKindOfClass:NSString.class] ||
            ![r[0] length] || ![r[1] length] || [r[0] length] > 256 || [r[1] length] > 256 ||
            ![r[2] isKindOfClass:NSNumber.class] || ![r[3] isKindOfClass:NSNumber.class]) return NO;
        NSUInteger k = [r[3] unsignedIntegerValue];
        if (k > ECMaskCount * ECCodeCount) return NO;
        keys[i].action = (UInt32)(ECFlowFirst+i);
        keys[i].disabled = !k;
        if (!k) continue;
        if (++count > 16) return NO;
        keys[i].key = ecCodes[(k-1) % ECCodeCount];
        keys[i].modifiers = ecMasks[(k-1) / ECCodeCount];
        for (NSUInteger j=0; j<i; ++j)
            if (!keys[j].disabled && ecChordID(keys[j]) == ecChordID(keys[i])) return NO;
    }
    return YES;
}

// Reserve new hotkeys before committing. Key swaps reuse the reservation;
// queued events from the previous assignment have an earlier Carbon time.
static int ecFlowCommit(NSArray *rows, NSData *saved, uint64_t revision) {
    ECShortcut next[ECFlowLimit] = {0};
    BOOL acquired[ECFlowLimit] = {0}, keep[ECFlowLimit] = {0};
    if (!ecFlowDecode(rows,next)) return 1;
    int failed = 0;
    for (NSUInteger i=0; i<rows.count; ++i) {
        if (next[i].disabled) continue;
        if (ecFlowCollides(next[i])) {
            // More than one clipboard shortcut can have been reassigned
            // while capture was off. Permit fixing one collision at a time,
            // without reserving an unavailable chord or adding a new one.
            if (saved && !ecFlowUses(ecChordID(next[i]))) { failed = 2; break; }
            continue;
        }
        if (!ecHandler || !ecCaptureEnabled) continue;
        BOOL unchanged = NO;
        for (NSUInteger j=0; j<ecFlowRows.count; ++j) {
            if (!ecFlowKeys[j].disabled && ecChordID(next[i]) == ecChordID(ecFlowKeys[j])) {
                unchanged = YES;
                keep[j] = YES;
                next[i].registration = ecFlowKeys[j].registration;
                next[i].eventID = ecFlowKeys[j].eventID;
                break;
            }
        }
        if (next[i].registration) continue;
        ecAcquireBinding(&next[i],ecKeys,ecReserveShortcut);
        acquired[i] = next[i].registration != NULL;
        if (!acquired[i] && !unchanged && saved) { failed = 2; break; }
    }
    if (!failed && saved && !ecFlowWrite(saved)) failed = 3;
    if (failed) {
        for (NSUInteger i=0; i<rows.count; ++i) if (acquired[i]) ecReleaseBinding(&next[i]);
        return failed;
    }
    for (NSUInteger j=0; j<ecFlowRows.count; ++j) if (!keep[j]) ecReleaseBinding(&ecFlowKeys[j]);
    memcpy(ecFlowKeys,next,sizeof(next));
    ecFlowEffective = GetCurrentEventTime();
    ecFlowRevision = revision;
    ecFlowRows = rows;
    ecFlowRenderCurrent();
    return 0;
}

int32_t eaclip_capture_flows_set(const uint8_t *bytes, size_t len, const uint8_t *data,
                                size_t size, uint64_t previous, uint64_t next) {
    if (!NSThread.isMainThread || ecEditingKeys || !bytes || !len || len > 65536 ||
        size > 65536 || (size && !data) || previous != ecFlowRevision ||
        !next || previous+1 != next || (!!previous != !!size) || (size && !ecCaptureEnabled)) return 1;
    @autoreleasepool {
        @try {
            NSArray *rows = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:bytes length:len]
                options:0 error:NULL];
            NSData *saved = size ? [NSData dataWithBytes:data length:size] : nil;
            return ecFlowCommit(rows,saved,next);
        } @catch (NSException *e) { return 1; }
    }
}
