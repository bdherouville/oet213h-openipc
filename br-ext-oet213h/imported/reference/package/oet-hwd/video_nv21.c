/* Integer/pointer AAPCS interface; this object uses NEON, never the hard-float ABI. */
#include <arm_neon.h>
#include <stdint.h>
static uint8x8_t limited(uint8x8_t v,uint8_t span) {
    uint16x8_t q=vaddq_u16(vmull_u8(v,vdup_n_u8(span)),vdupq_n_u16(127));
    q=vaddq_u16(q,vaddq_u16(vshrq_n_u16(q,8),vdupq_n_u16(1)));
    return vadd_u8(vshrn_n_u16(q,8),vdup_n_u8(16));
}
void oet_replay_nv21(uint8_t *destination,const uint8_t *const planes[3],const int strides[3],unsigned width,unsigned height,int full) {
    for(unsigned y=0;y<height;y++)
        for(unsigned x=0;x<width;x+=8) {
            uint8x8_t v=vld1_u8(planes[0]+y*strides[0]+x);
            vst1_u8(destination+y*width+x,full?limited(v,219):v);
        }
    uint8_t *vu=destination+width*height;
    for(unsigned y=0;y<height/2;y++)
        for(unsigned x=0;x<width/2;x+=8) {
            uint8x8x2_t v;
            v.val[0]=vld1_u8(planes[2]+y*strides[2]+x);
            v.val[1]=vld1_u8(planes[1]+y*strides[1]+x);
            if(full) {v.val[0]=limited(v.val[0],224);v.val[1]=limited(v.val[1],224);}
            vst2_u8(vu+y*width+2*x,v);
        }
}
/* Transpose four rows at a time; 1024x600 landscape becomes 600x1024 CCW. */
void oet_replay_rotate(const uint16_t *source,uint16_t *destination) {
    for(unsigned row=0;row<600;row+=4)for(unsigned col=0;col<1024;col+=4) {
        uint16x4x2_t a=vtrn_u16(vld1_u16(source+row*1024+col),vld1_u16(source+(row+1)*1024+col));
        uint16x4x2_t b=vtrn_u16(vld1_u16(source+(row+2)*1024+col),vld1_u16(source+(row+3)*1024+col));
        uint32x2x2_t even=vtrn_u32(vreinterpret_u32_u16(a.val[0]),vreinterpret_u32_u16(b.val[0]));
        uint32x2x2_t odd=vtrn_u32(vreinterpret_u32_u16(a.val[1]),vreinterpret_u32_u16(b.val[1]));
        vst1_u16(destination+(1023-col)*600+row,vreinterpret_u16_u32(even.val[0]));
        vst1_u16(destination+(1022-col)*600+row,vreinterpret_u16_u32(odd.val[0]));
        vst1_u16(destination+(1021-col)*600+row,vreinterpret_u16_u32(even.val[1]));
        vst1_u16(destination+(1020-col)*600+row,vreinterpret_u16_u32(odd.val[1]));
    }
}
#ifdef OET_NV21_SELFTEST
#include <stdio.h>
#include <string.h>
static uint8_t y[1936*1080],u[984*540],v[992*540],out[1920*1080*3/2+32];
static uint16_t rotate_source[600*1024+16],rotate_out[600*1024+16];
int main(void) {
    const uint8_t *planes[]={y,u,v};int strides[]={1936,984,992};
    for(unsigned i=0;i<sizeof(y);i++)y[i]=(uint8_t)i;
    for(unsigned i=0;i<sizeof(u);i++)u[i]=(uint8_t)(i*7);
    for(unsigned i=0;i<sizeof(v);i++)v[i]=(uint8_t)(i*3+19);
    for(int small=0;small<=1;small++)for(int full=0;full<=1;full++) {
        unsigned width=small?1024:1920,height=small?576:1080,bytes=width*height*3/2;
        memset(out,0xa5,sizeof(out));oet_replay_nv21(out+16,planes,strides,width,height,full);
        for(unsigned i=0;i<16;i++)if(out[i]!=0xa5 || out[16+bytes+i]!=0xa5)return 1;
        for(unsigned row=0;row<height;row++)for(unsigned x=0;x<width;x++) {
            unsigned n=y[row*1936+x],expected=full?16+(219*n+127)/255:n;
            if(out[16+row*width+x]!=expected)return 1;
        }
        for(unsigned row=0;row<height/2;row++)for(unsigned x=0;x<width/2;x++)for(unsigned p=0;p<2;p++) {
            unsigned n=planes[2-p][row*strides[2-p]+x],expected=full?16+(224*n+127)/255:n;
            if(out[16+width*height+row*width+2*x+p]!=expected)return 1;
        }
    }
    puts("PASS NV21 NEON equals scalar: full/limited, all byte values, unequal strides, VU order, boundary guards");
    for(unsigned i=0;i<600*1024+16;i++) {rotate_source[i]=(uint16_t)(i*73U+(i>>16));rotate_out[i]=0xdead;}
    /* Deliberately offset pointers: no vector alignment requirement. */
    oet_replay_rotate(rotate_source+1,rotate_out+1);
    for(unsigned row=0;row<1024;row++)for(unsigned col=0;col<600;col++)
        if(rotate_out[1+row*600+col]!=rotate_source[1+col*1024+1023-row])return 1;
    if(rotate_out[0]!=0xdead)return 1;
    for(unsigned i=600*1024+1;i<600*1024+16;i++)if(rotate_out[i]!=0xdead)return 1;
    puts("PASS NEON rotation matches every scalar pixel, orientation and unaligned output guards");
    return 0;
}
#endif
