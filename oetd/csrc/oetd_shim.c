/* Small libc helpers for oetd that Rust std does not cover. */
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <fcntl.h>
#include <ifaddrs.h>
#include <net/if.h>
#include <netinet/in.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

/* One 32-bit register through /dev/mem: temp sensor, light pads. 0 on success. */
int oet_mem_access(uint32_t addr, uint32_t *value, int write)
{
    long page = sysconf(_SC_PAGESIZE);
    int fd = open("/dev/mem", (write ? O_RDWR : O_RDONLY) | O_SYNC | O_CLOEXEC);
    if (fd < 0) return -1;
    void *map = mmap(NULL, page, write ? PROT_READ | PROT_WRITE : PROT_READ, MAP_SHARED, fd, addr & ~(page - 1));
    close(fd);
    if (map == MAP_FAILED) return -1;
    volatile uint32_t *r = (volatile uint32_t *)((char *)map + (addr & (page - 1)));
    if (write) *r = *value;
    else *value = *r;
    munmap(map, page);
    return 0;
}

/* "a.b.c.d/nn" of the first IPv4 address of `name`; 0 on success, -1 when it has none. */
int oet_ipv4(const char *name, char *out, unsigned len)
{
    struct ifaddrs *list, *a;
    int rc = -1;
    if (getifaddrs(&list)) return -1;
    for (a = list; a; a = a->ifa_next) {
        if (!a->ifa_addr || a->ifa_addr->sa_family != AF_INET || strcmp(a->ifa_name, name)) continue;
        char ip[INET_ADDRSTRLEN];
        uint32_t mask = ntohl(((struct sockaddr_in *)a->ifa_netmask)->sin_addr.s_addr);
        inet_ntop(AF_INET, &((struct sockaddr_in *)a->ifa_addr)->sin_addr, ip, sizeof ip);
        snprintf(out, len, "%s/%d", ip, __builtin_popcount(mask));
        rc = 0;
        break;
    }
    freeifaddrs(list);
    return rc;
}
