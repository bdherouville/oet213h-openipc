#define _POSIX_C_SOURCE 200809L
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <limits.h>
#include "aacenc.h"

static uint32_t le32(const unsigned char *p) {
    return p[0]|((uint32_t)p[1]<<8)|((uint32_t)p[2]<<16)|((uint32_t)p[3]<<24);
}
/* Only the canonical PCM WAV emitted by oet-audio; not an arbitrary upload parser. */
int main(int argc,char **argv) {
    if (argc!=3 || argv[1][0]!='/' || argv[2][0]!='/') return 2;
    FILE *in=fopen(argv[1],"rb");if (!in) return 1;
    unsigned char h[44];
    int bad=fread(h,1,sizeof(h),in)!=sizeof(h);
    if (bad || memcmp(h,"RIFF",4) || memcmp(h+8,"WAVEfmt ",8) ||
        le32(h+16)!=16 || h[20]!=1 || h[21] || h[22]!=1 || h[23] ||
        le32(h+24)!=48000 || le32(h+28)!=96000 || h[32]!=2 || h[33] ||
        h[34]!=16 || h[35] || memcmp(h+36,"data",4)) {fclose(in);return 2;}
    uint32_t bytes=le32(h+40);
    if (!bytes || bytes>15*96000 || bytes%2 || le32(h+4)!=bytes+36 ||
        fseek(in,0,SEEK_END) || ftell(in)!=(long)(44+bytes) || fseek(in,44,SEEK_SET)) {
        fclose(in);return 2;
    }
    char part[PATH_MAX];
    if (snprintf(part,sizeof(part),"%s.part",argv[2])>=(int)sizeof(part)) {fclose(in);return 2;}
    FILE *out=fopen(part,"wx");if (!out) {fclose(in);return 1;}
    AACENC_CONFIG config;AAC_ENCODER_S *encoder=NULL;
    bad=AACInitDefaultConfig(&config)!=0;
    if (!bad) {
        config.coderFormat=AACLC;config.quality=AU_QualityHigh;config.bitsPerSample=16;
        config.sampleRate=48000;config.bitRate=64000;config.nChannelsIn=1;config.nChannelsOut=1;
        config.bandWidth=0;config.transtype=AACENC_ADTS;
        bad=AACEncoderOpen(&encoder,&config)!=0;
    }
    unsigned frames=0,total=0,drain=2,input_samples=bytes/2;
    /* S102 measured 2048 samples of delay: feed two silent blocks to retain
     * the final input samples. MP4 must trim priming and final frame padding. */
    while (!bad && (bytes || drain)) {
        unsigned char pcm[AACENC_BLOCKSIZE*2]={0},encoded[768*MAX_CHANNELS];
        HI_S16 samples[AACENC_BLOCKSIZE];HI_S32 count=0;
        unsigned n=bytes<sizeof(pcm)?bytes:sizeof(pcm);
        if (!bytes) drain--;
        if (fread(pcm,1,n,in)!=n) {bad=1;break;}
        for (unsigned i=0;i<AACENC_BLOCKSIZE;i++) samples[i]=(int16_t)(pcm[2*i]|(pcm[2*i+1]<<8));
        int rc=AACEncoderFrame(encoder,samples,encoded,&count);
        if (rc || count<0 || count>(int)sizeof(encoded)) {fprintf(stderr,"AAC frame rc=%d count=%d\n",rc,count);bad=1;break;}
        bad=fwrite(encoded,1,(unsigned)count,out)!=(unsigned)count;
        bytes-=n;frames++;total+=(unsigned)count;
    }
    if (encoder) AACEncoderClose(encoder);
    if (fclose(in)) bad=1;
    if (!total || fflush(out) || fsync(fileno(out))) bad=1;
    if (fclose(out)) bad=1;
    if (!bad && link(part,argv[2])) bad=1;
    if (unlink(part)) bad=1;
    printf("OET_AUDIO_AAC frames=%u bytes=%u result=%s\n",frames,total,bad?"failed":"complete");
    if (!bad) printf("OET_AUDIO_AAC_TIMING rate=48000 input_samples=%u priming_samples=2048 padding_samples=%u\n",
                     input_samples,frames*AACENC_BLOCKSIZE-2048-input_samples);
    return bad?1:0;
}
