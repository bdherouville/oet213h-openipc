/* OET-213H speaker amplifier only, physically qualified in S292. */
#include <sys/mman.h>
static int speaker_owned,speaker_output;
static int speaker_attribute(const char *path,const char *write_value,const char *expected);
static int speaker_register(off_t address,unsigned *value);
#ifndef OET_SPEAKER_TEST_IO
static int speaker_attribute(const char *path,const char *write_value,const char *expected) {
    int fd=open(path,(write_value?O_WRONLY:O_RDONLY)|O_CLOEXEC|O_NOFOLLOW);
    if(fd<0)return 1;
    int bad;
    if(write_value) {
        size_t len=strlen(write_value);ssize_t n;
        do {n=write(fd,write_value,len);} while(n<0 && errno==EINTR);
        bad=n!=(ssize_t)len;
    } else {
        char value[96];ssize_t n;
        do {n=read(fd,value,sizeof(value)-1);} while(n<0 && errno==EINTR);
        bad=n<0;
        if(!bad) {value[n]=0;bad=strcmp(value,expected)!=0;}
    }
    if(close(fd))bad=1;
    return bad;
}
static int speaker_register(off_t address,unsigned *value) {
    int fd=open("/dev/mem",O_RDONLY|O_CLOEXEC|O_NOFOLLOW);
    if(fd<0)return 1;
    void *map=mmap(NULL,4096,PROT_READ,MAP_SHARED,fd,address&~(off_t)4095);
    int bad=map==MAP_FAILED;
    if(!bad) {
        *value=*(volatile unsigned *)((unsigned char *)map+(address&4095));
        bad=munmap(map,4096)!=0;
    }
    if(close(fd))bad=1;
    return bad;
}
#endif
#define SPEAKER_GPIO "/sys/class/gpio/gpio50/"
static int speaker_close(void) {
    if(!speaker_owned)return 0;
    int bad=0;
    if(speaker_output) {
        bad|=speaker_attribute(SPEAKER_GPIO "value","0",NULL);
        bad|=speaker_attribute(SPEAKER_GPIO "direction","in",NULL);
        bad|=speaker_attribute(SPEAKER_GPIO "direction",NULL,"in\n");
    }
    if(speaker_attribute("/sys/class/gpio/unexport","50",NULL))bad=1;
    else {speaker_owned=0;speaker_output=0;}
    printf("OET_SPEAKER_RESTORED gpio=50 input=1 result=%s\n",bad?"ERROR":"OK");
    return bad;
}
static int speaker_open(void) {
    unsigned mux,direction;
    if(speaker_owned || speaker_attribute("/sys/class/gpio/gpiochip48/base",NULL,"48\n") ||
       speaker_attribute("/sys/class/gpio/gpiochip48/ngpio",NULL,"8\n") ||
       speaker_attribute("/sys/class/gpio/gpiochip48/label",NULL,"120d6000.gpio_chip\n") ||
       speaker_register(0x112f0010,&mux) || mux!=0x500 ||
       speaker_register(0x120d6400,&direction) || (direction&4))return 1;
    /* Export requests exclusive gpiolib ownership; never adopt an existing line. */
    if(speaker_attribute("/sys/class/gpio/export","50",NULL))return 1;
    speaker_owned=1;
    if(speaker_attribute(SPEAKER_GPIO "direction",NULL,"in\n"))goto fail;
    speaker_output=1; /* Cleanup must cover a partially failed output request. */
    if(speaker_attribute(SPEAKER_GPIO "direction","low",NULL))goto fail;
    struct timespec delay={0,25100000};
    while(nanosleep(&delay,&delay))if(errno!=EINTR)goto fail;
    if(speaker_attribute(SPEAKER_GPIO "value","1",NULL) ||
       speaker_attribute(SPEAKER_GPIO "value",NULL,"1\n"))goto fail;
    puts("OET_SPEAKER_ENABLED gpio=50 mode=1");return 0;
fail:
    (void)speaker_close();return 1;
}
