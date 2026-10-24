#ifndef OET_METERING_H
#define OET_METERING_H
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>

/* Volatile UI selection, in unrotated sensor coordinates (0..999).
 * One camera owner; atomic replacement also preserves the point across the
 * welcome -> capture process transition. Never stored on the guest USB. */
#ifndef OET_METERING_PATH
#define OET_METERING_PATH "/tmp/oet-ae-point"
#endif
struct oet_metering_point { int x, y; };
static inline int oet_metering_screen(int x,int y,int guest,struct oet_metering_point *p)
{
    int left=guest?50:12, width=guest?500:576, height=guest?888:1024;
    if(x<left || x>=left+width || y<0 || y>=height)return 0;
    p->x=999-y*1000/height; p->y=(x-left)*1000/width;
    return 1;
}
static inline int oet_metering_parse(const char *s,size_t n,struct oet_metering_point *p)
{
    if(n!=8 || s[3]!=' ' || s[7]!='\n')return 0;
    for(unsigned i=0;i<7;i++)if(i!=3 && (s[i]<'0' || s[i]>'9'))return 0;
    p->x=(s[0]-'0')*100+(s[1]-'0')*10+s[2]-'0';
    p->y=(s[4]-'0')*100+(s[5]-'0')*10+s[6]-'0';
    return 1;
}
static inline int oet_metering_read(struct oet_metering_point *p)
{
    int fd=open(OET_METERING_PATH,O_RDONLY|O_CLOEXEC|O_NOFOLLOW|O_NONBLOCK);
    if(fd<0)return 0;
    struct stat st; char text[9]; ssize_t n=-1;
    if(!fstat(fd,&st) && S_ISREG(st.st_mode) && st.st_uid==geteuid() &&
       !(st.st_mode&0077))n=read(fd,text,sizeof(text));
    close(fd);
    return n>=0 && oet_metering_parse(text,(size_t)n,p);
}
static inline int oet_metering_write(struct oet_metering_point p)
{
    if(p.x<0 || p.x>999 || p.y<0 || p.y>999)return 0;
    char temporary[]=OET_METERING_PATH ".XXXXXX", text[9];
    int fd=mkstemp(temporary); if(fd<0)return 0;
    snprintf(text,sizeof(text),"%03d %03d\n",p.x,p.y);
    int good=write(fd,text,8)==8;
    if(close(fd))good=0;
    if(good && rename(temporary,OET_METERING_PATH))good=0;
    unlink(temporary);return good;
}
#endif
