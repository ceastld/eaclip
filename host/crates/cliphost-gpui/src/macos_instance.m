// The application never accepts a PID, a path, or arguments from a client.
// Only kernel-provided peer credentials and process images are compared.
#include <libproc.h>
#include <stdbool.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

static bool sameHost(pid_t pid) {
    char peer[PROC_PIDPATHINFO_MAXSIZE], own[PROC_PIDPATHINFO_MAXSIZE];
    return pid > 1 &&
        proc_pidpath(pid, peer, sizeof(peer)) > 0 &&
        proc_pidpath(getpid(), own, sizeof(own)) > 0 &&
        strcmp(peer, own) == 0;
}

bool ec_instance_parent_is_host(void) {
    return sameHost(getppid());
}

bool ec_instance_peer(int fd) {
    uid_t uid;
    gid_t gid;
    pid_t pid = -1;
    socklen_t n = sizeof(pid);
    return getpeereid(fd, &uid, &gid) == 0 && uid == geteuid() &&
        getsockopt(fd, SOL_LOCAL, LOCAL_PEERPID, &pid, &n) == 0 &&
        n == sizeof(pid) && sameHost(pid);
}

// Finder and the shell may have different TMPDIR environment variables.
size_t ec_instance_temp_dir(char *path, size_t capacity) {
    return confstr(_CS_DARWIN_USER_TEMP_DIR, path, capacity);
}
