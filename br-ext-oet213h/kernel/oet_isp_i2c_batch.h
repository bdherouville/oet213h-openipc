#ifndef OET_ISP_I2C_BATCH_H
#define OET_ISP_I2C_BATCH_H
#ifdef OET_ISP_I2C_BATCH_TEST
#include <stdint.h>
typedef uint8_t u8;
#endif
static const unsigned oet_sensor_regs[9]={0x3e00,0x3e01,0x3e02,0x3e06,0x3e07,0x3e08,0x3e09,0x320e,0x320f};
struct oet_sensor_batch { unsigned count; u8 data[9]; };
/* Exposure 161..1280 lines; low-DCG analog gain 1..2x, digital unity, fixed VTS. */
static int oet_sensor_push(struct oet_sensor_batch *b, unsigned bus, unsigned address,
                          unsigned reg, unsigned reg_bytes, unsigned value, unsigned data_bytes)
{
    static const unsigned fixed[6]={0,0x80,3,0x40,5,0x47};
    unsigned raw;
    if (bus || address!=0x60 || reg_bytes!=2 || data_bytes!=1 || value>255 ||
        b->count>=9 || reg!=oet_sensor_regs[b->count] ||
        (b->count>=3 && b->count!=5 && b->count!=6 && value!=fixed[b->count-3]) ||
        (b->count==5 && value!=3 && value!=7) ||
        (b->count==6 && !((b->data[5]==3 && value>=64 && value<=127) ||
                          (b->data[5]==7 && value==64)))) return -1;
    b->data[b->count++]=value;
    if (b->count<9) return 0;
    raw=(b->data[0]<<12)|(b->data[1]<<4)|(b->data[2]>>4);
    if (b->data[0]>15 || (b->data[2]&15) || (raw&1) || raw<322 || raw>2560) return -1;
    b->count=0;
    return 1;
}
#ifdef OET_ISP_I2C_BATCH_TEST
#include <assert.h>
int main(void)
{
    unsigned n,i;
    for(n=0;n<2000;++n) {
        struct oet_sensor_batch b={0};
        unsigned raw=n*2, values[9]={raw>>12,(raw>>4)&255,(raw&15)<<4,0,0x80,3,0x40,5,0x47};
        for(i=0;i<9;++i) {
            int r=oet_sensor_push(&b,0,0x60,oet_sensor_regs[i],2,values[i],1);
            assert(r==(i<8?0:(n>=161 && n<=1280?1:-1)));
        }
    }
    struct oet_sensor_batch b={0};
    assert(oet_sensor_push(&b,1,0x60,0x3e00,2,0,1)<0);
    assert(oet_sensor_push(&b,0,0x62,0x3e00,2,0,1)<0);
    assert(oet_sensor_push(&b,0,0x60,0x0100,2,0,1)<0);
    assert(oet_sensor_push(&b,0,0x60,0x3e00,1,0,1)<0);
    assert(oet_sensor_push(&b,0,0x60,0x3e00,2,256,1)<0);
    b.count=3; assert(oet_sensor_push(&b,0,0x60,0x3e06,2,1,1)<0);
    b.count=8; assert(oet_sensor_push(&b,0,0x60,0x320f,2,0x48,1)<0);
    for(unsigned high=0;high<256;++high) for(unsigned low=0;low<256;++low) {
        b=(struct oet_sensor_batch){.count=5};
        int result=oet_sensor_push(&b,0,0x60,0x3e08,2,high,1);
        if(result==0) result=oet_sensor_push(&b,0,0x60,0x3e09,2,low,1);
        assert((result==0)==((high==3 && low>=64 && low<=127) || (high==7 && low==64)));
    }
    return 0;
}
#endif
#endif
