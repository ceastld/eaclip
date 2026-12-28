#pragma once
// Shared by the gallery and PNG quick save. Never follow links or hydrate
// dataless items while opening local preferences and media directories.
#import <Foundation/Foundation.h>
#include <fcntl.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <unistd.h>

static BOOL gPathOK(NSString *path) {
    if (![path isKindOfClass:NSString.class] || ![path hasPrefix:@"/"] ||
        path.length < 2 || path.length > 4096 || !path.fileSystemRepresentation ||
        [path rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location != NSNotFound) return NO;
    for (NSString *component in path.pathComponents) {
        NSString *name = component.lowercaseString;
        if ([name isEqual:@"."] || [name isEqual:@".."] || [name isEqual:@"mobile documents"] ||
            [name isEqual:@"cloudstorage"] || [name isEqual:@"dropbox"] ||
            [name hasPrefix:@"onedrive"] || [name hasPrefix:@"icloud"]) return NO;
    }
    return YES;
}

static BOOL gResident(const struct stat *s) {
    if (S_ISLNK(s->st_mode)) return NO;
#ifdef SF_DATALESS
    if (s->st_flags & SF_DATALESS) return NO;
#endif
#ifdef UF_OFFLINE
    if (s->st_flags & UF_OFFLINE) return NO;
#endif
    return YES;
}

// Walk through directory descriptors. Reject links and dataless placeholders
// before opening each component, and check the handle we actually received.
static int gChild(int parent, const char *name, BOOL directory) {
    struct stat before, after;
    if (!name || !*name || strchr(name, '/') || !strcmp(name, ".") || !strcmp(name, "..") ||
        fstatat(parent, name, &before, AT_SYMLINK_NOFOLLOW) != 0 ||
        !gResident(&before) || (directory ? !S_ISDIR(before.st_mode) : !S_ISREG(before.st_mode)))
        return -1;
    int fd = openat(parent, name, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC |
                    (directory ? O_DIRECTORY : 0));
    if (fd < 0) return -1;
    struct statfs fs;
    if (fstat(fd, &after) || !gResident(&after) || before.st_dev != after.st_dev ||
        before.st_ino != after.st_ino || fstatfs(fd, &fs) || !(fs.f_flags & MNT_LOCAL)) {
        close(fd);
        return -1;
    }
    return fd;
}

static int gLocal(NSString *path, BOOL directory) {
    if (!gPathOK(path)) return -1;
    NSArray<NSString *> *parts = path.pathComponents;
    if (parts.count < 2) return -1;
    int fd = open("/", O_RDONLY | O_DIRECTORY | O_CLOEXEC);
    for (NSUInteger i = 1; fd >= 0 && i < parts.count; ++i) {
        int child = gChild(fd, parts[i].fileSystemRepresentation, directory || i + 1 < parts.count);
        close(fd);
        fd = child;
    }
    return fd;
}
