/* Throwaway: write MB megabytes of numbered lines in 4096-byte writes to argv[1]; report every failed or short write. */
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
int main(int c, char **v) {
    int fd = open(v[1], O_WRONLY | O_CREAT | O_TRUNC, 0600);
    if (fd < 0) { perror("open"); return 2; }
    long total = atol(v[2]) << 20, sent = 0, n = 0, bad = 0, partial = 0;
    char buf[8192]; int len = 0;
    while (sent < total) {
        while (len < 4096) len += sprintf(buf + len, "%015ld abcdefghijklmnopqrstuvwxyz\n", n++);
        int off = 0;
        while (off < 4096) {
            ssize_t w = write(fd, buf + off, 4096 - off);
            if (w < 0) { if (bad++ < 5) fprintf(stderr, "write failed at %ld: errno %d %s\n", sent + off, errno, strerror(errno)); usleep(100); continue; }
            if (w < 4096 - off) partial++;
            off += (int)w;
        }
        sent += 4096; memmove(buf, buf + 4096, len - 4096); len -= 4096;
    }
    close(fd);
    fprintf(stderr, "sent %ld bytes, %ld failed writes (retried), %ld short writes\n", sent, bad, partial);
    return 0;
}
