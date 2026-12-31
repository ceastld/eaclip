#pragma once

// Private to macos_editor.m. Keep the flat paint stack intact, including when
// members have intervening marks. Undo snapshots share only immutable paths.
enum { RSEGroupDepth = 16 };

static BOOL rseInGroup(RSEMark *m, NSArray<NSNumber *> *scope) {
    if (!m || m.groupPath.count < scope.count) return NO;
    for (NSUInteger i = 0; i < scope.count; ++i)
        if (![scope[i] isEqual:m.groupPath[i]]) return NO;
    return YES;
}

static NSNumber *rseGroupChild(RSEMark *m, NSArray *scope) {
    return m.groupPath.count > scope.count && rseInGroup(m,scope) ? m.groupPath[scope.count] : nil;
}

// Reject malformed ancestry before copying or reopening an attachment. A
// group has exactly one parent (0 denotes the root). Cycles fail this too.
static BOOL rseGroupTree(NSArray<RSEMark *> *marks, NSUInteger *high) {
    NSMutableDictionary<NSNumber *, NSNumber *> *parents = [NSMutableDictionary dictionary];
    NSUInteger maximum = 0;
    for (RSEMark *m in marks) {
        if (!m.groupPath.count) continue;
        if (m.groupPath.count > RSEGroupDepth || rseProtected(m) || rseLayer(m) != 2) return NO;
        NSNumber *parent = @0;
        for (NSNumber *node in m.groupPath) {
            if (![node isKindOfClass:NSNumber.class] || node.integerValue <= 0 ||
                ![node isEqual:@(node.integerValue)] || (parents[node] && ![parent isEqual:parents[node]])) return NO;
            maximum = MAX(maximum,node.unsignedIntegerValue);
            parents[node] = parent;
            parent = node;
        }
    }
    if (high) *high = maximum;
    return YES;
}

static BOOL rseGroupSafe(RSECanvas *v, NSArray<RSEMark *> *items) {
    if (!rseCanTransfer(items,v.marks)) return NO;
    for (RSEMark *m in items) {
        if (rseLayer(m) != 2 || !rseSampleInside(CGRectIntegral(rseInkBounds(m)),v.selection,v.shape)) return NO;
    }
    return YES;
}

static BOOL rseGroupedPositions(RSECanvas *v, NSArray<RSEMark *> *items) {
    NSMutableArray *members = nil;
    for (RSEMark *m in items) if (m.groupPath.count) {
        if (!members) members = [NSMutableArray array];
        [members addObject:m];
    }
    return !members || rseGroupSafe(v,members);
}

// Scope is transient navigation. Never keep the group alive by retaining a
// child pointer, or let a selection restored by undo address a hidden sibling.
static NSArray<RSEMark *> *rseGroupSelection(RSECanvas *v, NSArray<RSEMark *> *seeds) {
    if (!seeds.count) return nil;
    NSMutableSet *groups = [NSMutableSet set];
    NSMutableArray *expanded = [NSMutableArray array];
    for (RSEMark *m in seeds) {
        if (!rseInGroup(m,v.groupScope) || ![v.marks containsObject:m]) continue;
        NSNumber *child = rseGroupChild(m,v.groupScope);
        if (child && ![groups containsObject:child]) {
            [groups addObject:child];
            for (RSEMark *member in v.marks)
                if ([child isEqual:rseGroupChild(member,v.groupScope)] && ![seeds containsObject:member])
                    [expanded addObject:member];
        }
        [expanded addObject:m];
    }
    if ((groups.count || v.groupScope.count) && !rseGroupSafe(v,expanded)) return nil;
    return expanded.count ? expanded : nil;
}

static void rseRepairGroupScope(RSECanvas *v) {
    if (!v.groupScope.count) return;
    // A newly added cover or an undo can conceal a sibling in an outer
    // group. Retire the scope rather than allowing that sibling to move.
    NSMutableArray *members = [NSMutableArray array];
    for (RSEMark *m in v.marks)
        if ([m.groupPath.firstObject isEqual:v.groupScope.firstObject]) [members addObject:m];
    if (!rseGroupSafe(v,members)) { v.groupScope = nil; return; }
    while (v.groupScope.count) {
        BOOL exists = NO;
        for (RSEMark *m in members) {
            if (rseInGroup(m,v.groupScope)) { exists = YES; break; }
        }
        if (exists) break;
        v.groupScope = [v.groupScope subarrayWithRange:NSMakeRange(0,v.groupScope.count-1)];
    }
}

// A member outside the current group cannot steal a hit. Keep all protection
// layers in the hit test, even when they do not belong to this scope.
static RSEMark *rseGroupHit(RSECanvas *v, CGPoint p) {
    if (![v containsSelectedPoint:p]) return nil;
    if (!v.groupScope.count) return rsePick(v.marks,p,4/v.scale);
    NSMutableArray *local = [NSMutableArray array];
    for (RSEMark *m in v.marks)
        if (rseProtected(m) || rseInGroup(m,v.groupScope)) [local addObject:m];
    return rsePick(local,p,4/v.scale);
}

static BOOL rseGroupSingle(RSECanvas *v) {
    NSNumber *child = rseGroupChild(v.picked,v.groupScope);
    if (!child) return NO;
    for (RSEMark *m in v.picks) if (![child isEqual:rseGroupChild(m,v.groupScope)]) return NO;
    return YES;
}

static BOOL rseGroupAllows(RSECanvas *v, RSEObjectAction action) {
    if (action == RSEObjectExit || action == RSEObjectRoot) return v.groupScope.count > 0;
    if (!v.picks.count || !rseGroupSafe(v,v.picks) ||
        rseGroupSelection(v,v.picks).count != v.picks.count) return NO;
    if (action == RSEObjectEnter) return rseGroupSingle(v);
    if (action == RSEObjectUngroup) {
        for (RSEMark *m in v.picks) if (rseGroupChild(m,v.groupScope)) return YES;
        return NO;
    }
    if (action != RSEObjectGroup || v.picks.count < 2 || rseGroupSingle(v)) return NO;
    for (RSEMark *m in v.picks) if (m.groupPath.count >= RSEGroupDepth) return NO;
    return YES;
}

static void rseEditGroup(RSECanvas *v, RSEObjectAction action) {
    if (!rseGroupAllows(v,action)) {
        v.hint.stringValue = action == RSEObjectGroup ?
            rseBarText(@"请选择至少两个选区内未被遮挡的普通对象或组合，最多嵌套 16 层",
                       @"Select two or more uncovered annotations or groups inside the selection. Up to 16 levels.") :
            rseBarText(@"请先选择组合",@"Select a group first.");
        return;
    }
    NSUInteger depth = v.groupScope.count;
    if (action == RSEObjectEnter || action == RSEObjectExit || action == RSEObjectRoot) {
        RSEMark *anchor = rseInGroup(v.picked,v.groupScope) ? v.picked : nil;
        if (!anchor) for (RSEMark *m in v.marks) if (rseInGroup(m,v.groupScope)) { anchor = m; break; }
        NSUInteger target = action == RSEObjectEnter ? depth+1 : (action == RSEObjectExit ? depth-1 : 0);
        v.groupScope = [anchor.groupPath subarrayWithRange:NSMakeRange(0,target)];
        v.picks = anchor ? rseGroupSelection(v,@[anchor]) : nil;
        [v refresh];
        return;
    }
    NSNumber *parent = nil;
    if (action == RSEObjectGroup) {
        if (v.groupSerial >= NSIntegerMax) return;
        v.groupSerial += 1;
        parent = @(v.groupSerial);
    }
    NSMutableArray *next = [NSMutableArray arrayWithCapacity:v.picks.count];
    for (RSEMark *m in v.picks) {
        if (!parent && m.groupPath.count == depth) { [next addObject:m]; continue; }
        RSEMark *copy = [m copy];
        NSMutableArray *path = [m.groupPath mutableCopy] ?: [NSMutableArray array];
        if (parent) [path insertObject:parent atIndex:depth];
        else [path removeObjectAtIndex:depth];
        copy.groupPath = path.count ? path : nil;
        [next addObject:copy];
    }
    [v updateMarks:rseReplacing(v.marks,v.picks,next) picks:next];
}

// Each paste strips the source editing scope, then consistently remaps the
// remaining hierarchy. Mutate only the fresh copies produced by rseMoved.
static BOOL rseReparentCopies(RSECanvas *v, NSArray<RSEMark *> *copies, NSArray *origin) {
    NSMutableDictionary<NSNumber *, NSNumber *> *remap = [NSMutableDictionary dictionary];
    NSUInteger high = v.groupSerial;
    for (RSEMark *m in copies) {
        if (!rseInGroup(m,origin) || m.groupPath.count-origin.count+v.groupScope.count > RSEGroupDepth)
            return NO;
        NSMutableArray *path = [v.groupScope mutableCopy] ?: [NSMutableArray array];
        for (NSUInteger i=origin.count; i<m.groupPath.count; ++i) {
            NSNumber *idBefore = m.groupPath[i];
            if (!remap[idBefore]) {
                if (high >= NSIntegerMax) return NO;
                remap[idBefore] = @(++high);
            }
            [path addObject:remap[idBefore]];
        }
        m.groupPath = path.count ? path : nil;
    }
    v.groupSerial = high;
    return YES;
}
