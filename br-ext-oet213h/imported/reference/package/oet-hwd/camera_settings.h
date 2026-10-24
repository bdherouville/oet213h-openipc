#ifndef OET_CAMERA_SETTINGS_H
#define OET_CAMERA_SETTINGS_H
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
struct oet_camera_settings { unsigned ae_auto, exposure_us, isp_gain, wb_auto, red, blue, sharpen_percent, temporal_nr; };
static struct oet_camera_settings camera_settings={1,8882,1024,1,392,529,25,0};
static int camera_settings_parse(const char *line, struct oet_camera_settings *out)
{
    unsigned values[8]={0,0,0,0,0,0,25,0};
    unsigned count=!strncmp(line,"OETC3 ",6)?8:!strncmp(line,"OETC2 ",6)?7:6;
    if(count==6 && strncmp(line,"OETC1 ",6)) return -1;
    line+=6;
    for(unsigned i=0;i<count;++i) {
        char *end;
        if(*line<'0' || *line>'9') return -1;
        errno=0;unsigned long n=strtoul(line,&end,10);
        if(errno || n>65535 || *end!=(i==count-1?'\n':' ')) return -1;
        values[i]=(unsigned)n;line=end+1;
    }
    if(*line || values[0]>1 || values[1]<4770 || values[1]>37890 ||
       values[2]<1024 || values[2]>16384 || values[3]>1 ||
        values[4]<128 || values[4]>1024 || values[5]<128 || values[5]>1024 || values[6]>100 || values[7]>1) return -1;
    *out=(struct oet_camera_settings){values[0],values[1],values[2],values[3],values[4],values[5],values[6],values[7]};
    return 0;
}
static int camera_settings_load(void)
{
    const char *root=getenv("OET_SETTINGS_ROOT");
    char path[4096],line[256];
    if(!root) root="/run/oet-settings";
    if(root[0]!='/' || snprintf(path,sizeof(path),"%s/current/camera.conf",root)>=(int)sizeof(path)) return -1;
    FILE *file=fopen(path,"r");
    if(!file) return errno==ENOENT?0:-1;
    int bad=!fgets(line,sizeof(line),file) || fgetc(file)!=EOF || camera_settings_parse(line,&camera_settings);
    if(fclose(file)) bad=1;
    return bad?-1:0;
}
#ifdef OET_CAMERA_SETTINGS_TEST
#include <assert.h>
int main(void)
{
    struct oet_camera_settings s;
    assert(!camera_settings_parse("OETC1 1 8882 1024 1 392 529\n",&s));
    assert(s.ae_auto && s.exposure_us==8882 && s.blue==529 && s.sharpen_percent==25 && !s.temporal_nr);
    assert(!camera_settings_parse("OETC3 1 8882 1024 1 392 529 25 1\n",&s) && s.temporal_nr==1);
    assert(!camera_settings_parse("OETC3 1 8882 1024 1 392 529 25 0\n",&s) && !s.temporal_nr);
    assert(camera_settings_parse("OETC3 1 8882 1024 1 392 529 25 2\n",&s));
    assert(camera_settings_parse("OETC3 1 8882 1024 1 392 529 25\n",&s));
    for(unsigned percent=0;percent<=100;percent++) {
        char line[128];snprintf(line,sizeof(line),"OETC2 1 8882 1024 1 392 529 %u\n",percent);
        assert(!camera_settings_parse(line,&s) && s.sharpen_percent==percent && !s.temporal_nr);
    }
    assert(camera_settings_parse("OETC2 1 8882 1024 1 392 529 101\n",&s));
    assert(camera_settings_parse("OETC2 1 8882 1024 1 392 529\n",&s));
    assert(camera_settings_parse("OETC2 1 8882 1024 1 392 529 -1\n",&s));
    assert(camera_settings_parse("OETC2 1 8882 1024 1 392 529 25\nx",&s));
    assert(!camera_settings_parse("OETC1 0 37890 16384 0 128 1024\n",&s));
    const char *bad[]={"OETC1 0 1 1024 0 392 529\n","OETC1 0 4770 16385 0 392 529\n",
      "OETC1 2 4770 1024 0 392 529\n","OETC1 0 4770 1024 0 127 529\n",
      "OETC1 0 4770 1024 0 392 529\nx","OETC1 0 4294976178 1024 0 392 529\n",
      "OETC1 -1 8882 1024 1 392 529\n","OETC1 1 8882 1024 1 392 529"};
    for(unsigned i=0;i<sizeof(bad)/sizeof(*bad);++i) assert(camera_settings_parse(bad[i],&s));
    (void)camera_settings_load;
    puts("OET_CAMERA_SETTINGS_TEST_PASS");return 0;
}
#endif
#endif
